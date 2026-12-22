//! Phone status, music, apps, calls, contacts and the desktop's own settings.
//!
//! The phone pushes its status, the current track and the current call; the
//! daemon keeps the newest one of each for the window. Lists are asked for when
//! the window opens a section and are not part of the polled snapshot.

use crate::projection::Snapshot;
use crate::store::Settings;
use crate::{reply_error, status_error, unix_now_ms, Daemon};
use core_proto::{envelope::Body, Envelope};
use serde::{Deserialize, Serialize};
use video_player::language::Language;

/// Apps kept in one list.
const MAX_APPS: usize = 1000;

/// Calls asked for at once.
const CALL_LOG_LIMIT: u32 = 100;

/// Contacts asked for at once.
const CONTACT_LIMIT: u32 = 40;

/// How long the phone rings before it stops by itself.
const RING_MS: u32 = 30_000;

/// A call that ended stays visible this long.
const ENDED_CALL_MS: u64 = 4_000;

/// Battery, network and sound state of the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusView {
    /// 0 to 100.
    pub battery_percent: u32,
    /// True while the phone charges.
    pub charging: bool,
    /// Android's own low battery state.
    pub battery_low: bool,
    /// Wi-Fi label; empty when the phone is not on Wi-Fi.
    pub wifi: String,
    /// 0 to 4 bars; 0 also means unknown.
    pub wifi_bars: u32,
    /// Mobile operator; empty without a SIM.
    pub operator: String,
    /// `silent`, `vibrate` or `normal`.
    pub ringer: String,
    /// True while Do not disturb is on.
    pub dnd: bool,
    /// Current media volume step.
    pub volume: u32,
    /// Highest media volume step.
    pub volume_max: u32,
    /// Free bytes in the phone storage.
    pub storage_free_bytes: u64,
    /// Changes with each new wallpaper; empty when the phone cannot read it.
    pub wallpaper: String,
}

/// The track that plays on the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaView {
    /// Track title.
    pub title: String,
    /// Artist.
    pub artist: String,
    /// Track length; 0 when unknown.
    pub duration_ms: u64,
    /// Position when the phone sent this state.
    pub position_ms: u64,
    /// Desktop time when this state arrived, Unix milliseconds. The window
    /// moves the progress bar from here, so clock differences do not matter.
    pub received_at_unix_ms: u64,
    /// True while it plays.
    pub playing: bool,
}

/// The current call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallView {
    /// Id chosen by the phone.
    pub id: String,
    /// `ringing`, `active` or `ended`.
    pub state: String,
    /// True when somebody called the phone.
    pub incoming: bool,
    /// Phone number; empty when hidden.
    pub number: String,
    /// Contact name; empty when unknown.
    pub name: String,
    /// Desktop time of the last change, Unix milliseconds.
    pub changed_at_unix_ms: u64,
}

/// One app on the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppView {
    /// Package name.
    pub package: String,
    /// Name under the icon.
    pub label: String,
    /// WebP icon as base64; may be empty.
    pub icon: String,
}

/// Home and lock screen pictures as base64 WebP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpapersView {
    /// Home screen; empty when the phone cannot read it.
    pub home: String,
    /// Lock screen; empty when it shows the home picture.
    pub lock: String,
}

/// One row of the call log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallLogView {
    /// Call log id.
    pub id: String,
    /// Phone number; empty when hidden.
    pub number: String,
    /// Contact name; empty when unknown.
    pub name: String,
    /// True when somebody called the phone.
    pub incoming: bool,
    /// True when nobody answered.
    pub missed: bool,
    /// Start time, Unix milliseconds.
    pub started_at_unix_ms: u64,
    /// Talk time in seconds.
    pub duration_secs: u64,
}

/// One phone number in the address book.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactView {
    /// Contact name.
    pub name: String,
    /// Phone number.
    pub number: String,
    /// "Mobile", "Work" and so on.
    pub label: String,
}

/// Newest state the phone pushed.
#[derive(Debug, Default)]
pub struct PhoneState {
    /// Battery, network and sound.
    pub status: Option<StatusView>,
    /// Current track.
    pub media: Option<MediaView>,
    /// Current call.
    pub call: Option<CallView>,
    /// The phone rings until this time, Unix milliseconds.
    ringing_until: u64,
}

impl PhoneState {
    /// Keep one pushed message. False when it belongs to another part.
    pub fn apply(&mut self, body: &Body) -> bool {
        match body {
            Body::Telemetry(state) => self.status = Some(status_view(state)),
            Body::MediaSessionState(state) => self.media = media_view(state, unix_now_ms()),
            Body::CallEvent(event) => self.call = call_view(event, unix_now_ms()),
            _ => return false,
        }
        true
    }

    /// True while "find my phone" rings.
    pub fn finding(&self) -> bool {
        self.ringing_until > unix_now_ms()
    }

    /// The current call; an ended one disappears after a moment.
    pub fn visible_call(&self) -> Option<CallView> {
        self.call
            .as_ref()
            .filter(|call| {
                call.state != "ended" || call.changed_at_unix_ms + ENDED_CALL_MS > unix_now_ms()
            })
            .cloned()
    }
}

fn status_view(state: &core_proto::TelemetrySnapshot) -> StatusView {
    StatusView {
        battery_percent: state.battery_percent.min(100),
        charging: state.charging,
        battery_low: state.battery_low,
        wifi: state.wifi_ssid.clone(),
        wifi_bars: wifi_bars(state.wifi_rssi_dbm),
        operator: state.cellular_operator.clone(),
        ringer: match state.ringer_mode() {
            core_proto::RingerMode::Silent => "silent",
            core_proto::RingerMode::Vibrate => "vibrate",
            core_proto::RingerMode::Normal | core_proto::RingerMode::Unspecified => "normal",
        }
        .to_owned(),
        dnd: state.dnd_enabled,
        volume: state.media_volume,
        volume_max: state.media_volume_max,
        storage_free_bytes: state.storage_free_bytes,
        wallpaper: state.wallpaper_hash.clone(),
    }
}

/// Signal bars for a Wi-Fi level in dBm; 0 dBm means the phone did not say.
fn wifi_bars(dbm: i32) -> u32 {
    match dbm {
        0.. => 0,
        -55..=-1 => 4,
        -67..=-56 => 3,
        -78..=-68 => 2,
        _ => 1,
    }
}

fn media_view(state: &core_proto::MediaSessionState, now: u64) -> Option<MediaView> {
    if state.package.is_empty() || (state.title.is_empty() && state.artist.is_empty()) {
        return None;
    }
    Some(MediaView {
        title: state.title.clone(),
        artist: state.artist.clone(),
        duration_ms: state.duration_ms,
        position_ms: state.position_ms,
        received_at_unix_ms: now,
        playing: state.playing,
    })
}

fn call_view(event: &core_proto::CallEvent, now: u64) -> Option<CallView> {
    use core_proto::CallState;
    let state = match event.state() {
        CallState::Incoming | CallState::Ringing => "ringing",
        CallState::Active | CallState::Held => "active",
        CallState::Ended | CallState::Missed | CallState::Declined => "ended",
        CallState::Unspecified => return None,
    };
    Some(CallView {
        id: event.call_id.clone(),
        state: state.to_owned(),
        incoming: event.direction == core_proto::CallDirection::Incoming as i32,
        number: event.number.clone(),
        name: event.contact_name.clone(),
        changed_at_unix_ms: now,
    })
}

/// Standard base64 with padding, for `data:` URLs in the window.
pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk
            .iter()
            .fold(0u32, |group, byte| group << 8 | u32::from(*byte))
            << (8 * (3 - chunk.len()));
        for index in 0..4 {
            if index <= chunk.len() {
                let value = (group >> (18 - 6 * index)) & 63;
                out.push(char::from(ALPHABET[value as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Number the phone may dial: digits with an optional plus.
fn dialable(number: &str) -> Result<String, String> {
    let clean: String = number
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '(' | ')' | '.'))
        .collect();
    let digits = clean.strip_prefix('+').unwrap_or(&clean);
    if (2..=20).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(clean)
    } else {
        Err("This is not a phone number.".to_owned())
    }
}

impl Daemon {
    async fn ask(&self, body: Body) -> Result<Envelope, String> {
        let active = self.active_session().await?;
        self.ask_session(&active, body).await
    }

    async fn ask_session(
        &self,
        active: &std::sync::Arc<crate::ActiveSession>,
        body: Body,
    ) -> Result<Envelope, String> {
        let reply = active
            .session
            .control
            .request(Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(body),
            })
            .await
            .map_err(|err| match err {
                core_net::NetError::Timeout(_) => {
                    "The phone did not answer. Check that its LinkForge app is up to date."
                        .to_owned()
                }
                other => other.to_string(),
            })?;
        match reply_error(&reply) {
            Some(message) => Err(message),
            None => Ok(reply),
        }
    }

    /// Change one phone setting, or make the phone ring.
    pub(crate) async fn quick_control(
        &self,
        action: &str,
        volume: u32,
    ) -> Result<Snapshot, String> {
        use core_proto::QuickControl as Control;
        let control = match action {
            "dnd_on" => Control::DndOn,
            "dnd_off" => Control::DndOff,
            "ringer_silent" => Control::RingerSilent,
            "ringer_vibrate" => Control::RingerVibrate,
            "ringer_normal" => Control::RingerNormal,
            "ring_start" => Control::FindPhoneRing,
            "ring_stop" => Control::FindPhoneStop,
            "volume" => Control::SetMediaVolume,
            other => return Err(format!("unknown phone setting: {other}")),
        };
        let active = self.active_session().await?;
        let request = Body::QuickControlRequest(core_proto::QuickControlRequest {
            control: control as i32,
            volume,
            ring_duration_ms: RING_MS,
        });
        let reply = self.ask_session(&active, request).await?;
        let Some(Body::QuickControlResponse(response)) = reply.body else {
            return Err("phone sent an unexpected reply".to_owned());
        };
        {
            let _owner = self.own_reply(&active).await?;
            let mut phone = self.phone.write().await;
            if let Some(state) = &response.telemetry {
                phone.status = Some(status_view(state));
            }
            match control {
                Control::FindPhoneRing => {
                    phone.ringing_until = unix_now_ms() + u64::from(RING_MS);
                }
                Control::FindPhoneStop => phone.ringing_until = 0,
                _ => {}
            }
        }
        Ok(self.snapshot().await)
    }

    /// Press one music button on the phone.
    pub(crate) async fn media_control(
        &self,
        action: &str,
        position_ms: u64,
    ) -> Result<Snapshot, String> {
        use core_proto::MediaControl as Control;
        let control = match action {
            "play" => Control::Play,
            "pause" => Control::Pause,
            "next" => Control::Next,
            "previous" => Control::Previous,
            "seek" => Control::Seek,
            other => return Err(format!("unknown music button: {other}")),
        };
        // The phone answers with its new track state, not with a reply.
        self.active_session()
            .await?
            .session
            .control
            .send(Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(Body::MediaControlRequest(core_proto::MediaControlRequest {
                    action: control as i32,
                    seek_position_ms: position_ms,
                    volume: 0,
                })),
            })
            .await
            .map_err(|err| err.to_string())?;
        Ok(self.snapshot().await)
    }

    /// Apps the phone can open.
    pub(crate) async fn list_apps(&self) -> Result<Vec<AppView>, String> {
        let reply = self
            .ask(Body::AppCatalogRequest(core_proto::AppCatalogRequest {
                query: String::new(),
                page_token: String::new(),
                launchable_only: true,
            }))
            .await?;
        match reply.body {
            Some(Body::AppCatalogResponse(list)) => Ok(list
                .apps
                .into_iter()
                .take(MAX_APPS)
                .map(|app| AppView {
                    icon: base64(&app.icon),
                    package: app.package,
                    label: app.label,
                })
                .collect()),
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }

    /// Home and lock screen pictures.
    pub(crate) async fn wallpapers(&self) -> Result<WallpapersView, String> {
        let reply = self
            .ask(Body::WallpaperRequest(core_proto::WallpaperRequest {}))
            .await?;
        match reply.body {
            Some(Body::WallpaperResponse(pictures)) => Ok(WallpapersView {
                home: base64(&pictures.home),
                lock: base64(&pictures.lock),
            }),
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }

    /// Open one app on the phone.
    pub(crate) async fn launch_app(&self, package: String) -> Result<Snapshot, String> {
        self.ask(Body::LaunchAppRequest(core_proto::LaunchAppRequest {
            package,
            ..Default::default()
        }))
        .await?;
        Ok(self.snapshot().await)
    }

    /// Newest calls first.
    pub(crate) async fn call_log(&self) -> Result<Vec<CallLogView>, String> {
        let reply = self
            .ask(Body::CallLogRequest(core_proto::CallLogRequest {
                limit: CALL_LOG_LIMIT,
                page_token: String::new(),
            }))
            .await?;
        match reply.body {
            Some(Body::CallLogResponse(log)) => Ok(log
                .entries
                .into_iter()
                .map(|call| CallLogView {
                    incoming: call.direction == core_proto::CallDirection::Incoming as i32,
                    missed: call.outcome == core_proto::CallState::Missed as i32,
                    id: call.call_id,
                    number: call.number,
                    name: call.contact_name,
                    started_at_unix_ms: call.started_at_unix_ms,
                    duration_secs: call.duration_ms / 1000,
                })
                .collect()),
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }

    /// Start a call on the phone.
    pub(crate) async fn dial(&self, number: &str) -> Result<Snapshot, String> {
        let number = dialable(number)?;
        self.call_request(Body::DialRequest(core_proto::DialRequest {
            number,
            video: false,
            sim_slot: 0,
        }))
        .await
    }

    /// Answer, refuse or end the current call.
    pub(crate) async fn call_action(&self, action: &str) -> Result<Snapshot, String> {
        use core_proto::CallAction as Action;
        let action = match action {
            "answer" => Action::Answer,
            "reject" => Action::Reject,
            "hang_up" => Action::Hangup,
            other => return Err(format!("unknown call button: {other}")),
        };
        let call_id = self
            .phone
            .read()
            .await
            .call
            .as_ref()
            .map(|call| call.id.clone())
            .unwrap_or_default();
        self.call_request(Body::CallActionRequest(core_proto::CallActionRequest {
            call_id,
            action: action as i32,
            dtmf_digits: String::new(),
        }))
        .await
    }

    async fn call_request(&self, body: Body) -> Result<Snapshot, String> {
        let reply = self.ask(body).await?;
        if let Some(Body::CallActionResponse(response)) = &reply.body {
            if let Some(message) = status_error(response.status.as_ref()) {
                return Err(message);
            }
        }
        Ok(self.snapshot().await)
    }

    /// Contacts whose name or number matches.
    pub(crate) async fn search_contacts(&self, query: String) -> Result<Vec<ContactView>, String> {
        let reply = self
            .ask(Body::ContactSearchRequest(
                core_proto::ContactSearchRequest {
                    query,
                    limit: CONTACT_LIMIT,
                },
            ))
            .await?;
        match reply.body {
            Some(Body::ContactSearchResponse(list)) => Ok(list
                .contacts
                .into_iter()
                .map(|contact| ContactView {
                    name: contact.name,
                    number: contact.number,
                    label: contact.label,
                })
                .collect()),
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }

    /// Send a message to a number that may have no conversation yet.
    pub(crate) async fn send_new_sms(
        &self,
        number: &str,
        body: String,
    ) -> Result<Snapshot, String> {
        let number = dialable(number)?;
        self.send_sms(0, vec![number], body).await
    }

    /// Dismiss every notification the phone can remove.
    pub(crate) async fn clear_notifications(&self) -> Result<Snapshot, String> {
        let keys = self
            .notifications
            .read()
            .await
            .iter()
            .filter(|item| !item.ongoing)
            .map(|item| item.key.clone())
            .collect::<Vec<_>>();
        if keys.is_empty() {
            return Ok(self.snapshot().await);
        }
        self.dismiss_notifications(keys).await
    }

    /// Change one desktop setting and store it.
    async fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut settings = self.settings.write().await;
        change(&mut settings);
        self.store
            .save_settings(&settings)
            .map_err(|err| format!("cannot save the setting: {err}"))
    }

    /// Hide or show the notifications of one app on this desktop.
    pub(crate) async fn mute_app(
        &self,
        package: String,
        name: String,
        muted: bool,
    ) -> Result<Snapshot, String> {
        self.change_settings(|settings| {
            settings.muted_apps.retain(|app| app.package != package);
            if muted {
                settings
                    .muted_apps
                    .push(crate::store::MutedApp { package, name });
            }
        })
        .await?;
        Ok(self.snapshot().await)
    }

    /// Turn clipboard sharing on or off.
    pub(crate) async fn set_clipboard(&self, enabled: bool) -> Result<Snapshot, String> {
        self.change_settings(|settings| settings.clipboard = enabled)
            .await?;
        self.clipboard_enabled
            .store(enabled, std::sync::atomic::Ordering::Relaxed);
        Ok(self.snapshot().await)
    }

    /// Use another language in the mirror window; an empty code follows the
    /// system.
    pub(crate) async fn set_language(&self, code: String) -> Result<Snapshot, String> {
        let language = Language::from_code(&code);
        if language.is_none() && !code.is_empty() {
            return Err("This language is not available.".to_owned());
        }
        self.change_settings(|settings| settings.language = code)
            .await?;
        Language::choose(language);
        Ok(self.snapshot().await)
    }

    /// Forget every paired phone. Each one needs a new QR code afterwards.
    pub(crate) async fn forget_phones(&self) -> Result<Snapshot, String> {
        self.disconnect("desktop removed this phone").await;
        {
            let mut pins = self.pins.write().await;
            for pin in pins.iter() {
                if let Ok(fingerprint) = core_crypto::Fingerprint::from_hex(&pin.peer_fingerprint) {
                    self.verifier.remove(&fingerprint);
                }
            }
            pins.clear();
            self.store
                .save_pins(&pins)
                .map_err(|err| format!("cannot save the list of phones: {err}"))?;
        }
        Ok(self.snapshot().await)
    }

    /// Tell the mirrored phone to press one navigation key.
    pub(crate) async fn phone_key(&self, key: &str) -> Result<Snapshot, String> {
        let keycode = match key {
            "home" => 3,
            "back" => 4,
            "recents" => 187,
            other => return Err(format!("unknown phone key: {other}")),
        };
        let active = self.active_session().await?;
        for action in [core_proto::KeyAction::Down, core_proto::KeyAction::Up] {
            active
                .session
                .control
                .send(Envelope {
                    msg_id: 0,
                    reply_to: 0,
                    status: None,
                    body: Some(Body::ReliableInput(core_proto::ReliableInput {
                        kind: Some(core_proto::reliable_input::Kind::Key(
                            core_proto::KeyInput {
                                keycode,
                                action: action as i32,
                                meta_state: 0,
                                repeat: 0,
                            },
                        )),
                        seq: 0,
                        session_tag: 0,
                    })),
                })
                .await
                .map_err(|err| err.to_string())?;
        }
        Ok(self.snapshot().await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_rfc_4648_examples() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }

    #[test]
    fn only_plain_numbers_can_be_dialled() {
        assert_eq!(dialable("+39 333 123-4567").unwrap(), "+393331234567");
        assert_eq!(dialable("112").unwrap(), "112");
        assert!(dialable("*21*123#").is_err());
        assert!(dialable("").is_err());
        assert!(dialable("12+34").is_err());
        assert!(dialable("ciao").is_err());
    }

    #[test]
    fn wifi_level_becomes_bars() {
        assert_eq!(wifi_bars(0), 0);
        assert_eq!(wifi_bars(-50), 4);
        assert_eq!(wifi_bars(-70), 2);
        assert_eq!(wifi_bars(-90), 1);
    }

    #[test]
    fn an_empty_player_hides_the_music_card() {
        assert!(media_view(&core_proto::MediaSessionState::default(), 1).is_none());
        let state = core_proto::MediaSessionState {
            package: "com.example".to_owned(),
            title: "Song".to_owned(),
            playing: true,
            ..Default::default()
        };
        assert_eq!(media_view(&state, 9).unwrap().received_at_unix_ms, 9);
    }

    #[test]
    fn an_ended_call_disappears() {
        let mut state = PhoneState::default();
        let event = |call_state: core_proto::CallState| {
            Body::CallEvent(core_proto::CallEvent {
                call_id: "1".to_owned(),
                state: call_state as i32,
                direction: core_proto::CallDirection::Incoming as i32,
                ..Default::default()
            })
        };
        assert!(state.apply(&event(core_proto::CallState::Ringing)));
        assert_eq!(state.visible_call().unwrap().state, "ringing");
        assert!(state.apply(&event(core_proto::CallState::Ended)));
        assert_eq!(state.visible_call().unwrap().state, "ended");
        if let Some(call) = state.call.as_mut() {
            call.changed_at_unix_ms = 0;
        }
        assert!(state.visible_call().is_none());
    }
}
