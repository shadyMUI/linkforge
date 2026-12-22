//! Mirroring session glue between the QUIC video stream and the native
//! window.
//!
//! The phone opens one video uni-stream per display session. This module
//! accepts it, forwards `VIDEO_CONFIG`/`VIDEO_NAL` events to the window thread,
//! and sends pointer, scroll and key events back. Touch and scroll use
//! unreliable datagrams; keys and text use the reliable control plane.

use core_net::input_channel::{key_envelope, send_input, text_envelope};
use core_net::video_channel::{VideoMessage, VideoReceiver};
use core_net::Session;
use core_proto::{
    envelope, DisplaySessionEnd, DisplaySessionRequest, Envelope, ErrorCode, KeyAction, VideoCodec,
};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Duration;
use video_player::{
    DropSink, InputEvent, InputSink, PlayerConfig, PlayerStats, VideoEvent, VideoFrame,
    WindowNotice,
};

/// How long the window waits for the phone to open the video stream.
const VIDEO_ACCEPT_TIMEOUT: Duration = Duration::from_secs(20);

/// How long the phone may take to answer a display request. In Base Mode the
/// user must accept Android's screen-capture dialog first.
const DISPLAY_REPLY_TIMEOUT: Duration = Duration::from_secs(60);

/// Latency estimate for one second of mirroring, in milliseconds.
///
/// The phone and the desktop have different clocks, so the network part is
/// half the QUIC round trip. Display scan-out after present is not included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatencyEstimate {
    /// Phone: screen composition to encoded output.
    pub encode_ms: u32,
    /// Half the QUIC round trip.
    pub network_ms: u32,
    /// Desktop: frame received to frame presented.
    pub desktop_ms: u32,
    /// Sum of the three parts.
    pub total_ms: u32,
    /// Frames the phone sent in the last second.
    pub fps: u32,
    /// Encoded bitrate in kbit/s.
    pub bitrate_kbps: u32,
    /// Frames the phone dropped in the last second.
    pub dropped_frames: u32,
}

/// One running mirror window and its stream pump.
pub struct MirrorSession {
    session_id: String,
    app_package: String,
    label: String,
    stop: Arc<AtomicBool>,
    player: std::thread::JoinHandle<()>,
    control: tokio::task::JoinHandle<()>,
    video: tokio::task::JoinHandle<()>,
    stats: tokio::task::JoinHandle<()>,
    latency: Arc<std::sync::Mutex<Option<LatencyEstimate>>>,
}

impl MirrorSession {
    /// Ask the window to close and stop both pumps.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// True once the window closed, for example when the user closed it.
    pub fn is_finished(&self) -> bool {
        self.player.is_finished() || self.video.is_finished()
    }

    /// True while the phone screen window is still on screen.
    pub fn window_open(&self) -> bool {
        !self.player.is_finished()
    }

    /// Display session id chosen by the phone.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// App shown in this window; empty for the full-screen mirror.
    pub fn app_package(&self) -> &str {
        &self.app_package
    }

    /// App name shown in the title bar; empty for the full-screen mirror.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The most recent latency estimate, once the phone sent its first report.
    pub fn latency(&self) -> Option<LatencyEstimate> {
        self.latency.lock().ok().and_then(|latest| *latest)
    }
}

/// Tell the phone to stop capturing.
pub async fn send_end(session: &Session, session_id: &str, reason: &str) {
    let envelope = Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::DisplaySessionEnd(DisplaySessionEnd {
            session_id: session_id.to_owned(),
            reason: reason.to_owned(),
        })),
    };
    if let Err(error) = session.control.send(envelope).await {
        tracing::debug!(%error, "display end was not sent");
    }
}

impl Drop for MirrorSession {
    fn drop(&mut self) {
        self.stop();
        self.control.abort();
        self.video.abort();
        self.stats.abort();
        let _ = &self.player;
    }
}

struct WireInput {
    session: Arc<Session>,
    tag: u16,
    seq: AtomicU32,
    control: tokio::sync::mpsc::UnboundedSender<core_proto::Envelope>,
    notice: Arc<WindowNotice>,
    runtime: tokio::runtime::Handle,
}

impl InputSink for WireInput {
    fn send(&self, event: InputEvent) {
        match event {
            InputEvent::Packet(packet) => match send_input(&self.session.connection, &packet) {
                Ok(()) => tracing::debug!(
                    tag = self.tag,
                    kind = ?packet.kind,
                    action = packet.action,
                    pointers = packet.pointers.len(),
                    "input datagram sent"
                ),
                Err(error) => tracing::debug!(%error, "input datagram was not sent"),
            },
            InputEvent::Key(key) => {
                let action = if key.pressed {
                    KeyAction::Down
                } else {
                    KeyAction::Up
                };
                let seq = self.seq.fetch_add(1, Ordering::Relaxed);
                let _ = self.control.send(key_envelope(
                    self.tag,
                    key.keycode,
                    action,
                    key.meta_state,
                    seq,
                ));
            }
            InputEvent::Text(text) => {
                let seq = self.seq.fetch_add(1, Ordering::Relaxed);
                let _ = self
                    .control
                    .send(text_envelope(self.tag, &text, seq));
            }
            InputEvent::ScreenPower(off) => {
                let session = Arc::clone(&self.session);
                let notice = Arc::clone(&self.notice);
                self.runtime.spawn(async move {
                    let envelope = Envelope {
                        msg_id: 0,
                        reply_to: 0,
                        status: None,
                        body: Some(envelope::Body::ScreenPowerRequest(
                            core_proto::ScreenPowerRequest { off },
                        )),
                    };
                    let error = match session
                        .control
                        .request_with_timeout(envelope, Duration::from_secs(5))
                        .await
                    {
                        Ok(reply) => match reply.body {
                            Some(envelope::Body::ScreenPowerResponse(response)) => response
                                .status
                                .and_then(|status| {
                                    (status.code != ErrorCode::Ok as i32).then_some(status.message)
                                })
                                .map(|message| {
                                    if message.is_empty() {
                                        "The phone refused to change the screen.".to_owned()
                                    } else {
                                        message
                                    }
                                }),
                            _ => Some("The phone sent an unexpected screen reply.".to_owned()),
                        },
                        Err(error) => Some(format!("The phone did not answer: {error}")),
                    };
                    if let Some(message) = error {
                        tracing::warn!(%message, "screen power request failed");
                        notice.set(Some(message));
                        let clear = Arc::clone(&notice);
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_secs(8)).await;
                            clear.set(None);
                        });
                    } else {
                        notice.set(None);
                    }
                });
            }
        }
    }
}

/// Title and app of one mirror window. A full-screen mirror has an empty package.
pub struct WindowSpec {
    pub title: String,
    pub app_package: String,
    pub label: String,
}

/// Accept the phone's video stream and open the window.
pub async fn start(
    session: Arc<Session>,
    window: WindowSpec,
    stop: Arc<AtomicBool>,
    shell_token: Option<String>,
    drops: Arc<dyn DropSink>,
    notice: Arc<WindowNotice>,
) -> Result<MirrorSession, String> {
    let WindowSpec {
        title,
        app_package,
        label,
    } = window;
    let pro = shell_token.is_some();
    let request = Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::DisplaySessionRequest(
            DisplaySessionRequest {
                app_package: app_package.clone(),
                width: 0,
                height: 0,
                dpi: 0,
                max_fps: 60,
                codec: VideoCodec::H264 as i32,
                bitrate_kbps: 12_000,
                prefer_prompt_free: pro,
                shell_token: shell_token.unwrap_or_default(),
            },
        )),
    };
    let stale = VideoReceiver::discard_waiting(&session.connection);
    if stale > 0 {
        tracing::warn!(stale, "dropped video streams that nobody accepted");
    }
    let response = session
        .control
        .request_with_timeout(request, DISPLAY_REPLY_TIMEOUT)
        .await
        .map_err(|error| format!("display request failed: {error}"))?;
    let display = match response.body {
        Some(envelope::Body::DisplaySessionResponse(display)) => display,
        _ => return Err("the phone sent an unexpected display reply".to_owned()),
    };
    if let Some(status) = display.status {
        if status.code != ErrorCode::Ok as i32 {
            return Err(if status.message.is_empty() {
                "the phone refused the display session".to_owned()
            } else {
                status.message
            });
        }
    }
    let width = display.width.max(320);
    let height = display.height.max(240);

    let accepted = tokio::time::timeout(
        VIDEO_ACCEPT_TIMEOUT,
        VideoReceiver::accept(&session.connection),
    )
    .await;
    let mut receiver = match accepted {
        Ok(result) => result.map_err(|error| error.to_string())?,
        Err(_) => {
            // The phone already captures its screen for this session.
            send_end(&session, &display.session_id, "no video stream").await;
            return Err("the phone did not open a video stream".to_owned());
        }
    };

    let player_stats = Arc::new(PlayerStats::default());
    let latency = Arc::new(std::sync::Mutex::new(None));
    let stats = tokio::spawn(collect_stats(
        Arc::clone(&session),
        Arc::clone(&player_stats),
        Arc::clone(&latency),
    ));
    let (events, incoming) = channel();
    let (control_tx, mut control_rx) = tokio::sync::mpsc::unbounded_channel();
    let display_tag = core_net::input_channel::session_tag(&display.session_id);
    let input: Arc<dyn InputSink> = Arc::new(WireInput {
        session: Arc::clone(&session),
        tag: display_tag,
        seq: AtomicU32::new(0),
        control: control_tx,
        notice: Arc::clone(&notice),
        runtime: tokio::runtime::Handle::current(),
    });
    let config = PlayerConfig {
        title,
        width,
        height,
        session_tag: display_tag,
        events: incoming,
        input,
        drops: Some(drops),
        notice,
        stop: Arc::clone(&stop),
        stats: Some(Arc::clone(&player_stats)),
    };
    let player = std::thread::Builder::new()
        .name("linkforge-mirror".to_owned())
        .spawn(move || {
            if let Err(error) = video_player::run(config) {
                tracing::error!(%error, "mirror window stopped");
            }
        })
        .map_err(|error| format!("cannot start the mirror thread: {error}"))?;

    let control_session = Arc::clone(&session);
    let control = tokio::spawn(async move {
        while let Some(envelope) = control_rx.recv().await {
            if control_session.control.send(envelope).await.is_err() {
                break;
            }
        }
    });

    let video_events = events;
    let video = tokio::spawn(async move {
        loop {
            let event = match receiver.next_message().await {
                Ok(Some(VideoMessage::Config(config))) => VideoEvent::Config(config),
                Ok(Some(VideoMessage::Frame { pts_us, flags, nal })) => {
                    VideoEvent::Frame(VideoFrame {
                        pts_us,
                        flags,
                        data: nal.into(),
                        received_at: std::time::Instant::now(),
                    })
                }
                Ok(Some(VideoMessage::End { flags })) => {
                    let _ = video_events.send(VideoEvent::End(flags));
                    break;
                }
                Ok(None) => {
                    let _ = video_events.send(VideoEvent::End(0));
                    break;
                }
                Err(error) => {
                    tracing::warn!(%error, "video stream failed");
                    let _ = video_events.send(VideoEvent::End(0));
                    break;
                }
            };
            if video_events.send(event).is_err() {
                break;
            }
        }
    });

    Ok(MirrorSession {
        session_id: display.session_id,
        app_package,
        label,
        stop,
        player,
        control,
        video,
        stats,
        latency,
    })
}

/// Combine the phone's once-per-second `VideoStats` with the window's own
/// counters into a [`LatencyEstimate`].
async fn collect_stats(
    session: Arc<Session>,
    player: Arc<PlayerStats>,
    latest: Arc<std::sync::Mutex<Option<LatencyEstimate>>>,
) {
    let mut events = session.control.subscribe();
    loop {
        let envelope = match events.recv().await {
            Ok(envelope) => envelope,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        };
        let Some(envelope::Body::VideoStats(phone)) = envelope.body else {
            continue;
        };
        let desktop = player.take();
        let network_ms = u32::try_from(session.rtt_ms() / 2).unwrap_or(u32::MAX);
        let desktop_ms = u32::try_from(desktop.mean_latency_ms).unwrap_or(u32::MAX);
        let estimate = LatencyEstimate {
            encode_ms: phone.encode_latency_ms,
            network_ms,
            desktop_ms,
            total_ms: phone
                .encode_latency_ms
                .saturating_add(network_ms)
                .saturating_add(desktop_ms),
            fps: phone.fps,
            bitrate_kbps: phone.bitrate_kbps,
            dropped_frames: phone.dropped_frames,
        };
        tracing::info!(
            total_ms = estimate.total_ms,
            encode_ms = estimate.encode_ms,
            network_ms = estimate.network_ms,
            desktop_ms = estimate.desktop_ms,
            fps = estimate.fps,
            presented = desktop.presented,
            kbps = estimate.bitrate_kbps,
            dropped = estimate.dropped_frames,
            "mirror latency estimate"
        );
        if let Ok(mut slot) = latest.lock() {
            *slot = Some(estimate);
        }
    }
}
