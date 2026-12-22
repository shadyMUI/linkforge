//! Phone status, music, apps, calls and contacts.
//!
//! These calls carry small state messages. The phone pushes telemetry, the
//! current track and the call state; everything else answers one request.

use crate::{on_runtime, LinkError, SessionEvent, SessionHandle};
use core_proto::envelope::Body;
use core_proto::{Envelope, ErrorCode, Status};

/// Apps accepted in one catalog.
const MAX_APPS: usize = 1000;

/// Largest app icon accepted.
const MAX_ICON_BYTES: usize = 32 * 1024;

/// Payload of one reply, a little below the control message limit.
const MAX_REPLY_BYTES: usize = core_proto::MAX_CONTROL_MESSAGE - 16 * 1024;

/// Calls accepted in one log.
const MAX_CALLS: usize = 200;

/// Contacts accepted in one answer.
const MAX_CONTACTS: usize = 100;

/// Phone sound mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RingerState {
    /// No sound, no vibration.
    Silent,
    /// Vibration only.
    Vibrate,
    /// Sound.
    Normal,
}

/// Battery, network and sound state.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PhoneTelemetry {
    /// 0 to 100.
    pub battery_percent: u32,
    /// True while the phone charges.
    pub charging: bool,
    /// Android's own "battery low" state.
    pub battery_low: bool,
    /// Wi-Fi name, or a generic label when Android hides it. Empty when off.
    pub wifi_name: String,
    /// Wi-Fi signal in dBm; 0 when unknown.
    pub wifi_rssi_dbm: i32,
    /// Mobile operator; empty without a SIM.
    pub operator_name: String,
    /// Sound mode.
    pub ringer: RingerState,
    /// True while Do not disturb is on.
    pub dnd_enabled: bool,
    /// Current media volume step.
    pub media_volume: u32,
    /// Highest media volume step.
    pub media_volume_max: u32,
    /// Free bytes in the shared storage.
    pub storage_free_bytes: u64,
    /// Changes with each new wallpaper; empty when it cannot be read.
    pub wallpaper_id: String,
}

/// The track that plays on the phone.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PhoneMedia {
    /// Package of the player; empty when nothing plays.
    pub package: String,
    /// Track title.
    pub title: String,
    /// Artist.
    pub artist: String,
    /// Album.
    pub album: String,
    /// Track length; 0 when unknown.
    pub duration_ms: u64,
    /// Position when this state was captured.
    pub position_ms: u64,
    /// True while it plays.
    pub playing: bool,
}

/// One app the user can open.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PhoneApp {
    /// Package name.
    pub package: String,
    /// Name under the icon.
    pub label: String,
    /// Small WebP icon; may be empty.
    pub icon: Vec<u8>,
}

/// One row of the call log.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PhoneCall {
    /// Call log id.
    pub call_id: String,
    /// Phone number; empty when hidden.
    pub number: String,
    /// Contact name; empty when unknown.
    pub contact_name: String,
    /// True when somebody called this phone.
    pub incoming: bool,
    /// True when nobody answered an incoming call.
    pub missed: bool,
    /// Start time, Unix milliseconds.
    pub started_at_unix_ms: u64,
    /// Talk time.
    pub duration_ms: u64,
}

/// State of the current call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LiveCallState {
    /// Somebody is calling this phone.
    Ringing,
    /// The line is open.
    Active,
    /// The call is over.
    Ended,
}

/// The current call.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LiveCall {
    /// Id chosen by the phone, stable for one call.
    pub call_id: String,
    /// What happens now.
    pub state: LiveCallState,
    /// True when somebody called this phone.
    pub incoming: bool,
    /// Phone number; empty when hidden or not permitted.
    pub number: String,
    /// Contact name; empty when unknown.
    pub contact_name: String,
    /// Start time, Unix milliseconds.
    pub started_at_unix_ms: u64,
}

/// One phone number in the address book.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PhoneContact {
    /// Contact name.
    pub name: String,
    /// Phone number.
    pub number: String,
    /// "Mobile", "Work" and so on.
    pub label: String,
}

/// A phone setting the desktop can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum QuickAction {
    /// Turn Do not disturb on.
    DndOn,
    /// Turn Do not disturb off.
    DndOff,
    /// No sound.
    RingerSilent,
    /// Vibration only.
    RingerVibrate,
    /// Sound.
    RingerNormal,
    /// Ring loudly so the user can find the phone.
    RingStart,
    /// Stop ringing.
    RingStop,
    /// Set the media volume.
    SetMediaVolume,
}

/// A music button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MediaAction {
    /// Play.
    Play,
    /// Pause.
    Pause,
    /// Next track.
    Next,
    /// Previous track.
    Previous,
    /// Stop.
    Stop,
    /// Jump to a position.
    Seek,
}

/// A call button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallCommand {
    /// Answer the incoming call.
    Answer,
    /// Refuse the incoming call.
    Reject,
    /// End the current call.
    HangUp,
}

/// Map the requests of this module; every other envelope comes back.
#[allow(clippy::result_large_err)]
pub(crate) fn phone_event(envelope: Envelope) -> Result<SessionEvent, Envelope> {
    let msg_id = envelope.msg_id;
    match envelope.body {
        Some(Body::QuickControlRequest(request)) => match quick_action(request.control()) {
            Some(action) => Ok(SessionEvent::QuickControlRequested {
                msg_id,
                action,
                volume: request.volume,
                ring_duration_ms: request.ring_duration_ms,
            }),
            None => Ok(unsupported(msg_id, "QuickControlRequest")),
        },
        Some(Body::MediaControlRequest(request)) => match media_action(request.action()) {
            Some(action) => Ok(SessionEvent::MediaControlRequested {
                action,
                seek_position_ms: request.seek_position_ms,
            }),
            None => Ok(unsupported(msg_id, "MediaControlRequest")),
        },
        Some(Body::AppCatalogRequest(_)) => Ok(SessionEvent::AppListRequested { msg_id }),
        Some(Body::WallpaperRequest(_)) => Ok(SessionEvent::WallpaperRequested { msg_id }),
        Some(Body::LaunchAppRequest(request)) => Ok(SessionEvent::AppLaunchRequested {
            msg_id,
            package: request.package,
        }),
        Some(Body::CallLogRequest(request)) => Ok(SessionEvent::CallLogRequested {
            msg_id,
            limit: request.limit,
        }),
        Some(Body::DialRequest(request)) => Ok(SessionEvent::DialRequested {
            msg_id,
            number: request.number,
        }),
        Some(Body::CallActionRequest(request)) => match call_command(request.action()) {
            Some(action) => Ok(SessionEvent::CallActionRequested {
                msg_id,
                call_id: request.call_id,
                action,
            }),
            None => Ok(unsupported(msg_id, "CallActionRequest")),
        },
        Some(Body::ContactSearchRequest(request)) => Ok(SessionEvent::ContactSearchRequested {
            msg_id,
            query: request.query,
            limit: request.limit,
        }),
        body => Err(Envelope { body, ..envelope }),
    }
}

fn unsupported(msg_id: u32, kind: &str) -> SessionEvent {
    SessionEvent::ControlMessage {
        msg_id,
        kind: kind.to_owned(),
    }
}

fn quick_action(control: core_proto::QuickControl) -> Option<QuickAction> {
    use core_proto::QuickControl as Wire;
    Some(match control {
        Wire::DndOn => QuickAction::DndOn,
        Wire::DndOff => QuickAction::DndOff,
        Wire::RingerSilent => QuickAction::RingerSilent,
        Wire::RingerVibrate => QuickAction::RingerVibrate,
        Wire::RingerNormal => QuickAction::RingerNormal,
        Wire::FindPhoneRing => QuickAction::RingStart,
        Wire::FindPhoneStop => QuickAction::RingStop,
        Wire::SetMediaVolume => QuickAction::SetMediaVolume,
        Wire::RequestWallpaper | Wire::Unspecified => return None,
    })
}

fn media_action(control: core_proto::MediaControl) -> Option<MediaAction> {
    use core_proto::MediaControl as Wire;
    Some(match control {
        Wire::Play => MediaAction::Play,
        Wire::Pause => MediaAction::Pause,
        Wire::Next => MediaAction::Next,
        Wire::Previous => MediaAction::Previous,
        Wire::Stop => MediaAction::Stop,
        Wire::Seek => MediaAction::Seek,
        Wire::SetVolume | Wire::Unspecified => return None,
    })
}

fn call_command(action: core_proto::CallAction) -> Option<CallCommand> {
    use core_proto::CallAction as Wire;
    match action {
        Wire::Answer => Some(CallCommand::Answer),
        Wire::Reject => Some(CallCommand::Reject),
        Wire::Hangup => Some(CallCommand::HangUp),
        _ => None,
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

fn telemetry_message(state: PhoneTelemetry) -> core_proto::TelemetrySnapshot {
    let ringer = match state.ringer {
        RingerState::Silent => core_proto::RingerMode::Silent,
        RingerState::Vibrate => core_proto::RingerMode::Vibrate,
        RingerState::Normal => core_proto::RingerMode::Normal,
    };
    core_proto::TelemetrySnapshot {
        battery_percent: state.battery_percent.min(100),
        charging: state.charging,
        battery_low: state.battery_low,
        wifi_ssid: state.wifi_name,
        wifi_rssi_dbm: state.wifi_rssi_dbm,
        cellular_operator: state.operator_name,
        ringer_mode: ringer as i32,
        dnd_enabled: state.dnd_enabled,
        media_volume: state.media_volume,
        media_volume_max: state.media_volume_max,
        storage_free_bytes: state.storage_free_bytes,
        wallpaper_hash: state.wallpaper_id,
        captured_at_unix_ms: now_ms(),
        ..Default::default()
    }
}

/// Status of one answer: an empty text means success.
fn status(error: String) -> Status {
    Status {
        code: if error.is_empty() {
            ErrorCode::Ok as i32
        } else {
            ErrorCode::PermissionDenied as i32
        },
        message: error,
    }
}

impl SessionHandle {
    async fn send_body(
        &self,
        reply_to: u32,
        status: Option<Status>,
        body: Body,
    ) -> Result<(), LinkError> {
        on_runtime(async move {
            self.session
                .control
                .send(Envelope {
                    msg_id: 0,
                    reply_to,
                    status,
                    body: Some(body),
                })
                .await
                .map_err(LinkError::from)
        })
        .await
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SessionHandle {
    /// Send the battery, network and sound state after a change.
    pub async fn send_telemetry(&self, state: PhoneTelemetry) -> Result<(), LinkError> {
        self.send_body(0, None, Body::Telemetry(telemetry_message(state)))
            .await
    }

    /// Answer a [`SessionEvent::QuickControlRequested`] with the new state;
    /// `error` is empty on success.
    pub async fn reply_quick_control(
        &self,
        reply_to: u32,
        state: PhoneTelemetry,
        error: String,
    ) -> Result<(), LinkError> {
        let ok = error.is_empty();
        self.send_body(
            reply_to,
            Some(status(error)),
            Body::QuickControlResponse(core_proto::QuickControlResponse {
                ok,
                telemetry: Some(telemetry_message(state)),
                status: None,
            }),
        )
        .await
    }

    /// Send the current track after a change.
    pub async fn send_media_state(&self, media: PhoneMedia) -> Result<(), LinkError> {
        self.send_body(
            0,
            None,
            Body::MediaSessionState(core_proto::MediaSessionState {
                package: media.package,
                title: media.title,
                artist: media.artist,
                album: media.album,
                duration_ms: media.duration_ms,
                position_ms: media.position_ms,
                playing: media.playing,
                art_hash: String::new(),
                captured_at_unix_ms: now_ms(),
            }),
        )
        .await
    }

    /// Answer a [`SessionEvent::AppListRequested`].
    pub async fn reply_apps(&self, reply_to: u32, apps: Vec<PhoneApp>) -> Result<(), LinkError> {
        if apps.len() > MAX_APPS {
            return Err(LinkError::InvalidArgument("too many apps".to_owned()));
        }
        let mut apps = apps
            .into_iter()
            .map(|app| core_proto::AppInfo {
                package: app.package,
                label: app.label,
                is_launchable: true,
                icon: if app.icon.len() > MAX_ICON_BYTES {
                    Vec::new()
                } else {
                    app.icon
                },
                ..Default::default()
            })
            .collect::<Vec<_>>();
        fit_icons(&mut apps);
        self.send_body(
            reply_to,
            None,
            Body::AppCatalogResponse(core_proto::AppCatalogResponse {
                apps,
                next_page_token: String::new(),
            }),
        )
        .await
    }

    /// Answer a [`SessionEvent::WallpaperRequested`] with WebP pictures. `lock`
    /// is empty when the lock screen shows the home picture.
    pub async fn reply_wallpaper(
        &self,
        reply_to: u32,
        mut home: Vec<u8>,
        mut lock: Vec<u8>,
    ) -> Result<(), LinkError> {
        if home.len() + lock.len() > MAX_REPLY_BYTES {
            lock.clear();
        }
        if home.len() > MAX_REPLY_BYTES {
            home.clear();
        }
        self.send_body(
            reply_to,
            None,
            Body::WallpaperResponse(core_proto::WallpaperResponse { home, lock }),
        )
        .await
    }

    /// Answer a [`SessionEvent::AppLaunchRequested`]; `error` is empty on
    /// success.
    pub async fn reply_launch_app(&self, reply_to: u32, error: String) -> Result<(), LinkError> {
        self.send_body(
            reply_to,
            Some(status(error)),
            Body::LaunchAppResponse(core_proto::LaunchAppResponse::default()),
        )
        .await
    }

    /// Answer a [`SessionEvent::CallLogRequested`]; `error` is empty on success.
    pub async fn reply_call_log(
        &self,
        reply_to: u32,
        calls: Vec<PhoneCall>,
        error: String,
    ) -> Result<(), LinkError> {
        let entries = calls
            .into_iter()
            .take(MAX_CALLS)
            .map(|call| core_proto::CallLogEntry {
                call_id: call.call_id,
                number: call.number,
                contact_name: call.contact_name,
                direction: if call.incoming {
                    core_proto::CallDirection::Incoming as i32
                } else {
                    core_proto::CallDirection::Outgoing as i32
                },
                outcome: if call.missed {
                    core_proto::CallState::Missed as i32
                } else {
                    core_proto::CallState::Ended as i32
                },
                started_at_unix_ms: call.started_at_unix_ms,
                duration_ms: call.duration_ms,
                is_new: false,
            })
            .collect();
        self.send_body(
            reply_to,
            Some(status(error)),
            Body::CallLogResponse(core_proto::CallLogResponse {
                entries,
                next_page_token: String::new(),
            }),
        )
        .await
    }

    /// Answer a [`SessionEvent::DialRequested`] or
    /// [`SessionEvent::CallActionRequested`]; `error` is empty on success.
    pub async fn reply_call_action(&self, reply_to: u32, error: String) -> Result<(), LinkError> {
        let ok = error.is_empty();
        self.send_body(
            reply_to,
            Some(status(error)),
            Body::CallActionResponse(core_proto::CallActionResponse {
                ok,
                ..Default::default()
            }),
        )
        .await
    }

    /// Send the current call after a change.
    pub async fn send_call_event(&self, call: LiveCall) -> Result<(), LinkError> {
        let state = match call.state {
            LiveCallState::Ringing => core_proto::CallState::Ringing,
            LiveCallState::Active => core_proto::CallState::Active,
            LiveCallState::Ended => core_proto::CallState::Ended,
        };
        self.send_body(
            0,
            None,
            Body::CallEvent(core_proto::CallEvent {
                call_id: call.call_id,
                state: state as i32,
                direction: if call.incoming {
                    core_proto::CallDirection::Incoming as i32
                } else {
                    core_proto::CallDirection::Outgoing as i32
                },
                number: call.number,
                contact_name: call.contact_name,
                started_at_unix_ms: call.started_at_unix_ms,
                ..Default::default()
            }),
        )
        .await
    }

    /// Answer a [`SessionEvent::ContactSearchRequested`]; `error` is empty on
    /// success.
    pub async fn reply_contacts(
        &self,
        reply_to: u32,
        contacts: Vec<PhoneContact>,
        error: String,
    ) -> Result<(), LinkError> {
        let contacts = contacts
            .into_iter()
            .take(MAX_CONTACTS)
            .map(|contact| core_proto::Contact {
                name: contact.name,
                number: contact.number,
                label: contact.label,
            })
            .collect();
        self.send_body(
            reply_to,
            Some(status(error)),
            Body::ContactSearchResponse(core_proto::ContactSearchResponse { contacts }),
        )
        .await
    }
}

/// Remove icons from the end of the list until one reply can hold it. The
/// window shows a letter for an app without an icon.
fn fit_icons(apps: &mut [core_proto::AppInfo]) {
    // The tag and the length of each entry take a few bytes more.
    let mut bytes: usize = apps
        .iter()
        .map(|app| core_proto::encoded_len(app) + 8)
        .sum();
    for app in apps.iter_mut().rev() {
        if bytes <= MAX_REPLY_BYTES {
            break;
        }
        bytes = bytes.saturating_sub(app.icon.len());
        app.icon.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_app_list_keeps_every_app_and_fits_in_one_reply() {
        let mut apps: Vec<core_proto::AppInfo> = (0..600)
            .map(|index| core_proto::AppInfo {
                package: format!("com.example.app{index}"),
                label: format!("App {index}"),
                icon: vec![1; 4096],
                ..Default::default()
            })
            .collect();
        fit_icons(&mut apps);
        assert_eq!(apps.len(), 600);
        assert!(!apps[0].icon.is_empty());
        assert!(apps[599].icon.is_empty());
        let reply = envelope(Body::AppCatalogResponse(core_proto::AppCatalogResponse {
            apps,
            next_page_token: String::new(),
        }));
        core_proto::control::check_size(&reply).unwrap();
    }

    fn envelope(body: Body) -> Envelope {
        Envelope {
            msg_id: 7,
            reply_to: 0,
            status: None,
            body: Some(body),
        }
    }

    #[test]
    fn ring_request_keeps_its_id_and_duration() {
        let event = phone_event(envelope(Body::QuickControlRequest(
            core_proto::QuickControlRequest {
                control: core_proto::QuickControl::FindPhoneRing as i32,
                volume: 0,
                ring_duration_ms: 5000,
            },
        )))
        .unwrap();
        assert!(matches!(
            event,
            SessionEvent::QuickControlRequested {
                msg_id: 7,
                action: QuickAction::RingStart,
                ring_duration_ms: 5000,
                ..
            }
        ));
    }

    #[test]
    fn an_unknown_action_never_becomes_a_call() {
        let event = phone_event(envelope(Body::CallActionRequest(
            core_proto::CallActionRequest {
                call_id: "a".to_owned(),
                action: 99,
                dtmf_digits: String::new(),
            },
        )))
        .unwrap();
        assert!(matches!(event, SessionEvent::ControlMessage { .. }));
    }

    #[test]
    fn other_messages_come_back_unchanged() {
        let ping = envelope(Body::Ping(core_proto::Ping { sent_at_unix_ms: 1 }));
        assert_eq!(phone_event(ping.clone()).unwrap_err(), ping);
    }

    #[test]
    fn an_error_text_marks_the_answer_as_failed() {
        assert_eq!(status(String::new()).code, ErrorCode::Ok as i32);
        assert_ne!(status("no".to_owned()).code, ErrorCode::Ok as i32);
    }
}
