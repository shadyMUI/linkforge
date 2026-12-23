//! LinkForge desktop daemon.
//!
//! The daemon owns the desktop identity, the QUIC server, mDNS advertisement,
//! pairing windows and the pin store. The Tauri shell is only a view: it talks
//! to this process over a per-user named pipe / Unix socket and receives full
//! snapshots.
//!
//! ```text
//! linkforge-daemon            start the daemon
//! linkforge-daemon pair       start and open a pairing window (prints a QR)
//! linkforge-daemon status     print the current snapshot as JSON
//! linkforge-daemon enable-pro [--dex PATH]  one-click USB elevation
//! ```

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod caret;
mod clipboard;
mod ipc;
mod mirror;
mod notices;
mod pcscreen;
mod phone;
mod pro;
mod projection;
mod store;
mod transfers;

use anyhow::{anyhow, Context, Result};
use core_crypto::verifier::PairingAwareClientVerifier;
use core_crypto::{DeviceIdentity, Fingerprint, PairSecret, PairingPayload, QR_TTL};
use core_net::discovery::Advertiser;
use core_net::endpoint::server_endpoint;
use core_net::session::{
    tls_peer_fingerprint, HandshakeOptions, PeerProfile, Session, HANDSHAKE_TIMEOUT,
};
use core_proto::{envelope, Envelope};
use projection::{
    ConversationView, DeviceView, FileView, MirrorView, NotificationView, PairingView, PhotoView,
    WindowView,
    SessionView, SmsView, Snapshot, APP_VERSION,
};
use rustls::server::danger::ClientCertVerifier;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use store::{PinRecord, Settings, Store};
use tokio::sync::Mutex;
use tracing::{debug, info, warn};
use transfers::{TransferJob, TransferQueue};
use video_player::language::Language;

/// QUIC port the daemon prefers. A phone keeps this address between runs.
const DEFAULT_QUIC_PORT: u16 = 62658;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Run,
    Pair,
    Status,
    EnablePro,
    Mirror,
    StopMirror,
    Help,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Args {
    command: Command,
    dex: Option<std::path::PathBuf>,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut command = Command::Run;
    let mut dex = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        command = match arg.as_str() {
            "run" => Command::Run,
            "pair" => Command::Pair,
            "status" => Command::Status,
            "enable-pro" => Command::EnablePro,
            "mirror" => Command::Mirror,
            "stop-mirror" => Command::StopMirror,
            "--dex" => {
                let path = iter.next().ok_or_else(|| "--dex needs a path".to_owned())?;
                dex = Some(std::path::PathBuf::from(path));
                Command::EnablePro
            }
            "help" | "--help" | "-h" => Command::Help,
            "version" | "--version" | "-V" => Command::Version,
            other => return Err(format!("unknown command: {other}")),
        };
    }
    Ok(Args { command, dex })
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    init_tracing();
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            print_help();
            return std::process::ExitCode::from(2);
        }
    };
    match args.command {
        Command::Help => {
            print_help();
            std::process::ExitCode::SUCCESS
        }
        Command::Version => {
            println!("linkforge-daemon {APP_VERSION}");
            std::process::ExitCode::SUCCESS
        }
        Command::Status => match status().await {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err:#}");
                std::process::ExitCode::FAILURE
            }
        },
        Command::Mirror | Command::StopMirror => {
            let request = if args.command == Command::Mirror {
                ipc::Request::StartMirror
            } else {
                ipc::Request::StopMirror
            };
            match control(&request).await {
                Ok(()) => std::process::ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("{err:#}");
                    std::process::ExitCode::FAILURE
                }
            }
        }
        Command::EnablePro => match enable_pro(args.dex).await {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err:#}");
                std::process::ExitCode::FAILURE
            }
        },
        Command::Run | Command::Pair => {
            if let Err(err) = run(args.command == Command::Pair).await {
                eprintln!("{err:#}");
                std::process::ExitCode::FAILURE
            } else {
                std::process::ExitCode::SUCCESS
            }
        }
    }
}

async fn enable_pro(dex: Option<std::path::PathBuf>) -> Result<()> {
    let path = dex.unwrap_or_else(pro::default_dex_path);
    println!("Elevating over USB with {}.", path.display());
    let report = pro::elevate(&path).await?;
    println!("The shell server is running as UID 2000.");
    println!("  device: {}", report.banner);
    println!("  pid   : {}", report.pid);
    println!();
    println!("Connect the phone, then start a mirror from the LinkForge window.");
    println!("The token stays in the daemon state directory and never enters a log.");
    Ok(())
}

fn print_help() {
    println!("LinkForge desktop daemon {APP_VERSION}");
    println!();
    println!("  linkforge-daemon            run the daemon");
    println!("  linkforge-daemon pair       run and open a pairing window");
    println!("  linkforge-daemon status     print the current state as JSON");
    println!("  linkforge-daemon enable-pro [--dex PATH]  one-click USB elevation");
    println!("  linkforge-daemon mirror     open the phone screen in a window");
    println!("  linkforge-daemon stop-mirror  close the phone screen window");
    println!("  linkforge-daemon --version  print the version");
    println!();
    println!("Portable mode: set LINKFORGE_STATE_DIR to a directory to keep the");
    println!("identity and pins in files instead of the OS keyring.");
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("linkforge_daemon=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

async fn status() -> Result<()> {
    let response = ipc::call(&ipc::Request::Snapshot)
        .await
        .context("cannot reach the daemon; start `linkforge-daemon run` first")?;
    match response {
        ipc::Response::Snapshot { snapshot } => {
            println!("{}", serde_json::to_string_pretty(&snapshot)?);
            Ok(())
        }
        ipc::Response::Error { message } => Err(anyhow!(message)),
        _ => Err(anyhow!("unexpected reply")),
    }
}

async fn control(request: &ipc::Request) -> Result<()> {
    let response = ipc::call(request)
        .await
        .context("cannot reach the daemon; start `linkforge-daemon run` first")?;
    match response {
        ipc::Response::Snapshot { .. } => {
            println!("OK");
            Ok(())
        }
        ipc::Response::Error { message } => Err(anyhow!(message)),
        _ => Err(anyhow!("unexpected reply")),
    }
}

struct PairingState {
    secret: PairSecret,
    uri: String,
    qr: projection::QrMatrix,
    expires_at: Instant,
}

struct ActiveSession {
    session: Arc<Session>,
    clipboard: Option<clipboard::ClipboardWatcher>,
    peer_name: String,
    peer_id: String,
    peer_fingerprint: String,
    session_id: String,
    tier: String,
    connected_at: Instant,
}

/// Shared daemon state.
pub(crate) struct Daemon {
    store: Store,
    profile: Arc<PeerProfile>,
    endpoint: quinn::Endpoint,
    verifier: Arc<PairingAwareClientVerifier>,
    port: u16,
    /// Current LAN address. At sign-in Wi-Fi may come up after the daemon.
    lan_ip: std::sync::Mutex<Option<IpAddr>>,
    pins: tokio::sync::RwLock<Vec<PinRecord>>,
    pairing: Mutex<Option<PairingState>>,
    session: Mutex<Option<Arc<ActiveSession>>>,
    notifications: tokio::sync::RwLock<Vec<NotificationView>>,
    history: tokio::sync::RwLock<Vec<NotificationView>>,
    conversations: tokio::sync::RwLock<Vec<ConversationView>>,
    messages: tokio::sync::RwLock<Vec<SmsView>>,
    thread_id: tokio::sync::RwLock<Option<i64>>,
    sms_error: tokio::sync::RwLock<Option<String>>,
    photos: tokio::sync::RwLock<Vec<PhotoView>>,
    photos_next: tokio::sync::RwLock<Option<String>>,
    files: tokio::sync::RwLock<Vec<FileView>>,
    files_path: tokio::sync::RwLock<String>,
    files_writable: tokio::sync::RwLock<bool>,
    files_more: AtomicBool,
    files_error: tokio::sync::RwLock<Option<String>>,
    phone: tokio::sync::RwLock<phone::PhoneState>,
    settings: tokio::sync::RwLock<Settings>,
    /// Copy of the clipboard setting for the watcher thread.
    clipboard_enabled: Arc<AtomicBool>,
    /// Open full-screen and app windows.
    mirrors: Mutex<Vec<mirror::MirrorSession>>,
    /// Screen stream for the phone that controls this PC.
    pc_remote: pcscreen::PcRemote,
    /// Waiting, running and recent file transfers.
    transfer_queue: Arc<std::sync::Mutex<TransferQueue>>,
    /// True while the single transfer worker runs.
    transfer_worker: AtomicBool,
    connect_gate: Mutex<()>,
    advertiser: Mutex<Option<Advertiser>>,
    /// Wakes [`run`] when the user quits LinkForge.
    quit: tokio::sync::Notify,
}

impl std::fmt::Debug for Daemon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Daemon")
            .field("device_id", &self.profile.info.device_id)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl Daemon {
    async fn start(store: Store) -> Result<Arc<Self>> {
        let daemon = Self::build(store, SocketAddr::from(([0, 0, 0, 0], DEFAULT_QUIC_PORT)))?;

        // mDNS needs a few hundred milliseconds to start. Do it after the
        // daemon is useful so IPC answers immediately.
        let advertise_daemon = Arc::clone(&daemon);
        tokio::spawn(async move {
            advertise_daemon.advertise_loop().await;
        });

        let accept_daemon = Arc::clone(&daemon);
        tokio::spawn(async move {
            accept_daemon.accept_loop().await;
        });

        // A window the user closed ends its phone session; tell the phone and
        // drop the slot so the next window starts cleanly.
        let reap_daemon = Arc::clone(&daemon);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                reap_daemon.reap_mirrors().await;
            }
        });
        Ok(daemon)
    }

    /// Load the stored state and open the endpoint, without any task.
    fn build(store: Store, address: SocketAddr) -> Result<Arc<Self>> {
        let name = device_name();
        let identity = match store.load_identity()? {
            Some(identity) => identity,
            None => {
                let identity = DeviceIdentity::generate(&name)?;
                store.save_identity(&identity)?;
                info!("created a new desktop identity");
                identity
            }
        };
        let pins = store.load_pins()?;
        let settings = store.load_settings().unwrap_or_else(|err| {
            warn!(%err, "cannot read the settings; using the defaults");
            Settings::default()
        });
        Language::choose(Language::from_code(&settings.language));
        let fingerprints = pins
            .iter()
            .filter_map(|pin| Fingerprint::from_hex(&pin.peer_fingerprint).ok())
            .collect::<Vec<_>>();
        let verifier = Arc::new(PairingAwareClientVerifier::new(fingerprints));
        let capabilities = base_capabilities();
        let profile = Arc::new(PeerProfile::new(
            identity,
            &name,
            core_proto::DeviceKind::Desktop,
            0,
            APP_VERSION,
            capabilities,
        ));
        // A stable port keeps the phone's stored address valid across
        // restarts. Only a busy port falls back to an ephemeral one.
        let endpoint = match server_endpoint(
            &profile.identity,
            Arc::clone(&verifier) as Arc<dyn ClientCertVerifier>,
            address,
        ) {
            Ok(endpoint) => endpoint,
            Err(error) => {
                warn!(%error, port = address.port(), "default QUIC port is busy");
                server_endpoint(
                    &profile.identity,
                    Arc::clone(&verifier) as Arc<dyn ClientCertVerifier>,
                    SocketAddr::new(address.ip(), 0),
                )?
            }
        };
        let port = endpoint.local_addr()?.port();
        let lan_ip = detect_lan_ip();

        if lan_ip.is_none() {
            warn!("no LAN address yet; waiting for the network");
        }

        Ok(Arc::new(Self {
            store,
            profile,
            endpoint,
            verifier,
            port,
            lan_ip: std::sync::Mutex::new(lan_ip),
            pins: tokio::sync::RwLock::new(pins),
            pairing: Mutex::new(None),
            session: Mutex::new(None),
            notifications: tokio::sync::RwLock::new(Vec::new()),
            history: tokio::sync::RwLock::new(Vec::new()),
            conversations: tokio::sync::RwLock::new(Vec::new()),
            messages: tokio::sync::RwLock::new(Vec::new()),
            thread_id: tokio::sync::RwLock::new(None),
            sms_error: tokio::sync::RwLock::new(None),
            photos: tokio::sync::RwLock::new(Vec::new()),
            photos_next: tokio::sync::RwLock::new(None),
            files: tokio::sync::RwLock::new(Vec::new()),
            files_path: tokio::sync::RwLock::new(String::new()),
            files_writable: tokio::sync::RwLock::new(false),
            files_more: AtomicBool::new(false),
            files_error: tokio::sync::RwLock::new(None),
            phone: tokio::sync::RwLock::new(phone::PhoneState::default()),
            clipboard_enabled: Arc::new(AtomicBool::new(settings.clipboard)),
            settings: tokio::sync::RwLock::new(settings),
            mirrors: Mutex::new(Vec::new()),
            pc_remote: pcscreen::PcRemote::new(),
            transfer_queue: Arc::new(std::sync::Mutex::new(TransferQueue::default())),
            transfer_worker: AtomicBool::new(false),
            connect_gate: Mutex::new(()),
            advertiser: Mutex::new(None),
            quit: tokio::sync::Notify::new(),
        }))
    }

    fn lan_ip(&self) -> Option<IpAddr> {
        self.lan_ip.lock().ok().and_then(|ip| *ip)
    }

    /// Advertise on the current address and follow it when the network changes.
    async fn advertise_loop(&self) {
        let mut advertised = None;
        loop {
            let current = detect_lan_ip();
            if let Ok(mut slot) = self.lan_ip.lock() {
                *slot = current;
            }
            if current != advertised {
                self.advertiser.lock().await.take();
                if let Some(ip) = current {
                    self.start_advertisement(ip).await;
                }
                advertised = current;
            }
            tokio::time::sleep(LAN_CHECK_INTERVAL).await;
        }
    }

    async fn start_advertisement(&self, ip: IpAddr) {
        match Advertiser::start(
            &self.profile.info.device_id,
            &self.profile.info.name,
            "base",
            &self.profile.identity.fingerprint().short_hex(),
            self.port,
            &[ip],
        ) {
            Ok(advertiser) => {
                *self.advertiser.lock().await = Some(advertiser);
                info!(%ip, port = self.port, "mDNS advertisement is up");
            }
            Err(err) => warn!(%err, "mDNS advertisement failed"),
        }
    }

    async fn accept_loop(self: Arc<Self>) {
        while let Some(incoming) = self.endpoint.accept().await {
            let daemon = Arc::clone(&self);
            tokio::spawn(async move {
                daemon.handle_incoming(incoming).await;
            });
        }
    }

    async fn handle_incoming(self: Arc<Self>, incoming: quinn::Incoming) {
        // One TLS + application handshake at a time: only one phone may own the
        // session. The timeout keeps a stalled client from holding the gate.
        let _gate = self.connect_gate.lock().await;
        let connection = match tokio::time::timeout(HANDSHAKE_TIMEOUT, incoming).await {
            Ok(Ok(connection)) => connection,
            Ok(Err(err)) => {
                debug!(%err, "QUIC handshake failed");
                return;
            }
            Err(_) => {
                debug!("QUIC handshake timed out");
                return;
            }
        };
        let fingerprint = match tls_peer_fingerprint(&connection) {
            Ok(fingerprint) => fingerprint,
            Err(err) => {
                warn!(%err, "peer has no usable certificate");
                connection.close(0u32.into(), b"not paired");
                return;
            }
        };
        let existing = self.session.lock().await.clone();
        if let Some(existing) = existing {
            // The same phone reconnecting (app restart, network change) has
            // proven its pinned key in the TLS handshake: its old session is
            // dead, so replace it instead of waiting for the idle timeout.
            let same_phone = fingerprint.to_hex() == existing.peer_fingerprint;
            let gone = existing.session.connection.close_reason().is_some();
            if !same_phone && !gone {
                connection.close(0u32.into(), b"a phone is already connected");
                return;
            }
            info!(peer = %existing.peer_name, "replacing the previous session");
            existing
                .session
                .connection
                .close(0u32.into(), b"replaced by a new connection");
        }

        // A known phone can still connect while a pairing window is open: it
        // does not have the fresh secret, so it uses the pinned path.
        let wanted = fingerprint.to_hex();
        let known_phone = self
            .pins
            .read()
            .await
            .iter()
            .any(|pin| pin.peer_fingerprint == wanted);
        let secret = self
            .pairing
            .lock()
            .await
            .as_ref()
            .filter(|state| state.expires_at > Instant::now())
            .map(|state| state.secret.clone());
        let Some(options) = handshake_options(fingerprint, known_phone, secret) else {
            // The TLS check ran while a pairing window was open, but the
            // window closed before the handshake ended.
            warn!("refused an unpaired phone: no pairing window is open");
            connection.close(0u32.into(), b"not paired");
            return;
        };
        let was_pairing = options.secret.is_some();
        let session = match Session::accept(connection, Arc::clone(&self.profile), options).await {
            Ok(session) => session,
            Err(err) => {
                warn!(%err, "application handshake failed");
                return;
            }
        };

        // This session replaces the old one. Stop its windows and PC stream
        // now; the old handler skips cleanup when it sees the new session.
        self.stop_all_mirrors().await;
        self.pc_remote.stop();

        let address = session.remote_address();
        let peer_fingerprint = session.peer.cert_fp_sha256.clone();
        let record = PinRecord {
            peer_id: session.peer.device_id.clone(),
            peer_fingerprint: peer_fingerprint.clone(),
            peer_name: session.peer.name.clone(),
            tier: tier_name(session.tier),
            paired_at_unix: unix_now(),
            last_address: address.ip().to_string(),
            last_port: address.port(),
        };
        if was_pairing {
            let mut pairing = self.pairing.lock().await;
            *pairing = None;
            self.verifier.set_pairing_open(false);
        }
        if let Ok(fingerprint) = Fingerprint::from_hex(&peer_fingerprint) {
            self.verifier.add(fingerprint);
        }
        if let Err(err) = self.remember_pin(record).await {
            warn!(%err, "could not save the pin; it lasts until the daemon restarts");
        }

        let session = Arc::new(session);
        let clipboard = clipboard::ClipboardWatcher::start(
            Arc::clone(&session),
            tokio::runtime::Handle::current(),
            Arc::clone(&self.clipboard_enabled),
        );
        let active = Arc::new(ActiveSession {
            peer_name: session.peer.name.clone(),
            clipboard,
            peer_id: session.peer.device_id.clone(),
            peer_fingerprint: peer_fingerprint.clone(),
            session_id: session.session_id.clone(),
            tier: tier_name(session.tier),
            connected_at: Instant::now(),
            session,
        });
        // Listen before the session is visible: the phone pushes its state at
        // once, and a later subscription would miss it.
        let mut events = active.session.control.subscribe();
        self.install_session(&active).await;
        // The phone answers with its conversations, so the Messages panel can
        // fill without a second round trip from the window.
        if let Err(err) = active
            .session
            .control
            .send(conversation_request(MAX_CONVERSATIONS))
            .await
        {
            warn!(%err, "cannot ask the phone for its conversations");
        }
        drop(_gate);
        info!(
            peer = %active.peer_name,
            pairing = was_pairing,
            "session connected"
        );

        let connection = active.session.connection.clone();
        loop {
            // The broadcast sender lives as long as the session object, so
            // only the connection itself tells us that the phone is gone.
            let next = tokio::select! {
                next = events.recv() => next,
                reason = connection.closed() => {
                    info!(%reason, "phone disconnected");
                    break;
                }
            };
            // A newer session may already own the shared state. Stop this
            // handler early; every write below checks again with `own_state`.
            if next.is_ok() && !self.is_current_session(&active).await {
                break;
            }
            match next {
                Ok(envelope) => match envelope.body {
                    Some(envelope::Body::Ping(ping)) => {
                        let reply = Envelope {
                            msg_id: 0,
                            reply_to: envelope.msg_id,
                            status: None,
                            body: Some(envelope::Body::Pong(core_proto::Pong {
                                sent_at_unix_ms: unix_now_ms(),
                                echoed_unix_ms: ping.sent_at_unix_ms,
                            })),
                        };
                        if let Err(err) = active.session.control.send(reply).await {
                            warn!(%err, "cannot send Pong");
                            break;
                        }
                    }
                    Some(envelope::Body::SessionEnd(end)) => {
                        info!(reason = %end.reason, "peer ended the session");
                        break;
                    }
                    Some(envelope::Body::ClipboardContent(content))
                        if content.kind == core_proto::ClipboardKind::Text as i32 =>
                    {
                        if content.text.is_empty()
                            || !self.clipboard_enabled.load(Ordering::Relaxed)
                        {
                            continue;
                        }
                        match active.clipboard.as_ref() {
                            Some(watcher) => match watcher.set_text(&content.text, content.sensitive) {
                                Ok(()) => info!("phone clipboard copied to the desktop"),
                                Err(err) => warn!(%err, "cannot write the desktop clipboard"),
                            },
                            None => warn!("desktop clipboard unavailable"),
                        }
                    }
                    Some(envelope::Body::ClipboardContent(content))
                        if content.kind == core_proto::ClipboardKind::Image as i32 =>
                    {
                        let length = content.byte_length as usize;
                        if length == 0 || length > core_proto::MAX_CLIPBOARD_IMAGE_BYTES {
                            warn!(length, "phone clipboard image has an invalid size");
                            continue;
                        }
                        let Some(blob_id) =
                            core_net::file_channel::blob_id_from_root(&content.blob_hash)
                        else {
                            warn!("phone clipboard image has an invalid hash");
                            continue;
                        };
                        // Drain the stream even when sharing is off, so the
                        // phone does not stay blocked on the transfer.
                        let connection = active.session.connection.clone();
                        let received = tokio::time::timeout(
                            std::time::Duration::from_secs(10),
                            core_net::file_channel::accept_blob(&connection, blob_id, length),
                        )
                        .await;
                        let bytes = match received {
                            Ok(Ok(bytes)) => bytes,
                            Ok(Err(err)) => {
                                warn!(%err, "cannot receive the phone clipboard image");
                                continue;
                            }
                            Err(_) => {
                                warn!("the phone clipboard image did not arrive in time");
                                continue;
                            }
                        };
                        if !self.clipboard_enabled.load(Ordering::Relaxed) {
                            continue;
                        }
                        // The transfer can take seconds.
                        if !self.is_current_session(&active).await {
                            break;
                        }
                        let mut hasher = core_crypto::IntegrityHasher::new();
                        hasher.update(&bytes);
                        if !hasher.finalize().matches(&content.blob_hash) {
                            warn!("the phone clipboard image failed the integrity check");
                            continue;
                        }
                        match active.clipboard.as_ref() {
                            Some(watcher) => match watcher.set_image(&bytes, content.sensitive) {
                                Ok(()) => info!("phone clipboard image copied to the desktop"),
                                Err(err) => warn!(%err, "cannot write the desktop clipboard"),
                            },
                            None => warn!("desktop clipboard unavailable"),
                        }
                    }
                    Some(envelope::Body::NotificationSnapshot(snapshot)) => {
                        let views = notification_views(snapshot);
                        debug!(count = views.len(), "phone notification snapshot");
                        if !self.commit_notifications(&active, views).await {
                            break;
                        }
                    }
                    Some(envelope::Body::ConversationListResponse(list)) => {
                        let views = conversation_views(list);
                        debug!(count = views.len(), "phone conversation list");
                        let thread = {
                            let Some(_owner) = self.own_state(&active).await else {
                                break;
                            };
                            *self.conversations.write().await = views;
                            *self.thread_id.read().await
                        };
                        // A new message changes the open thread too. Ask for it
                        // again; the reply replaces the list in place.
                        if let Some(thread) = thread {
                            if let Err(err) =
                                active.session.control.send(thread_request(thread)).await
                            {
                                warn!(%err, "cannot refresh the open SMS thread");
                            }
                        }
                    }
                    Some(envelope::Body::ThreadResponse(thread)) => {
                        let Some(_owner) = self.own_state(&active).await else {
                            break;
                        };
                        // The user may have closed the conversation, or opened
                        // another one, while the phone was answering.
                        if *self.thread_id.read().await == Some(thread.thread_id) {
                            *self.messages.write().await = sms_views(thread);
                        }
                    }
                    Some(envelope::Body::SendMessageResponse(result)) => {
                        let Some(_owner) = self.own_state(&active).await else {
                            break;
                        };
                        match result.error {
                            Some(error) => {
                                warn!(
                                    thread = result.thread_id,
                                    "SMS send failed: {}", error.message
                                );
                                *self.sms_error.write().await = Some(error.message);
                            }
                            None => {
                                debug!(thread = result.thread_id, "SMS sent");
                                *self.sms_error.write().await = None;
                            }
                        }
                    }
                    Some(envelope::Body::ProShellToken(message)) => {
                        let Some(_owner) = self.own_state(&active).await else {
                            break;
                        };
                        let token = message.token.trim();
                        if token.is_empty() {
                            if let Err(err) = pro::clear_phone_token() {
                                warn!(%err, "cannot clear the phone shell token");
                            } else {
                                info!("phone cleared the Pro Mode shell token");
                            }
                        } else if token.len() == 64
                            && token.bytes().all(|byte| byte.is_ascii_hexdigit())
                        {
                            match pro::save_phone_token(token) {
                                Ok(()) => info!("phone shared the Pro Mode shell token"),
                                Err(err) => warn!(%err, "cannot save the phone shell token"),
                            }
                        } else {
                            warn!("phone sent an invalid shell token");
                        }
                    }
                    Some(envelope::Body::PcScreenRequest(request)) => {
                        {
                            let Some(_owner) = self.own_state(&active).await else {
                                break;
                            };
                            self.pc_remote.stop();
                        }
                        let response = if request.stop {
                            info!("phone stopped the PC screen stream");
                            core_proto::PcScreenResponse {
                                status: Some(core_proto::Status {
                                    code: core_proto::ErrorCode::Ok as i32,
                                    message: String::new(),
                                }),
                                ..Default::default()
                            }
                        } else {
                            // Opening the stream waits for the phone, so the
                            // state is not locked during that time.
                            match pcscreen::prepare(&active.session, &request).await {
                                Ok(prepared) => {
                                    let Some(_owner) = self.own_state(&active).await else {
                                        break;
                                    };
                                    prepared.launch(&self.pc_remote, &active.session)
                                }
                                Err(refusal) => refusal,
                            }
                        };
                        let reply = Envelope {
                            msg_id: 0,
                            reply_to: envelope.msg_id,
                            status: None,
                            body: Some(envelope::Body::PcScreenResponse(response)),
                        };
                        if let Err(err) = active.session.control.send(reply).await {
                            warn!(%err, "cannot answer the PC screen request");
                        }
                    }
                    Some(envelope::Body::PcScreenAck(ack)) => {
                        // The stream id tells the phone and the stream apart.
                        self.pc_remote.confirm(&ack);
                    }
                    Some(envelope::Body::PcInput(input)) => {
                        // A replaced phone must not move the mouse of the new one.
                        let Some(_owner) = self.own_state(&active).await else {
                            break;
                        };
                        if let Err(err) = self.pc_remote.apply(&input) {
                            debug!(%err, kind = input.kind, "PC input refused");
                        }
                    }
                    Some(body) => {
                        let Some(_owner) = self.own_state(&active).await else {
                            break;
                        };
                        self.phone.write().await.apply(&body);
                    }
                    None => {}
                },
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    warn!(skipped, "control events lagged");
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }

        let gate = self.connect_gate.lock().await;
        self.finish_session(&active).await;
        drop(gate);
        active
            .session
            .connection
            .close(0u32.into(), b"session ended");
        info!(peer = %active.peer_name, "session closed");
    }

    async fn is_current_session(&self, active: &Arc<ActiveSession>) -> bool {
        self.session
            .lock()
            .await
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, active))
    }

    /// Lock the session slot for one write to the shared state.
    ///
    /// `None` means a newer session or a disconnect took over while the caller
    /// waited, so its result must be dropped. The slot stays locked while the
    /// guard lives: a replacement cannot slip in between the check and the
    /// write. Never hold the guard while waiting for the phone, and drop it
    /// before `snapshot`, which locks the same slot.
    async fn own_state(
        &self,
        active: &Arc<ActiveSession>,
    ) -> Option<tokio::sync::MutexGuard<'_, Option<Arc<ActiveSession>>>> {
        let slot = self.session.lock().await;
        slot.as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, active))
            .then_some(slot)
    }

    /// Like [`Self::own_state`], for requests that come from the window.
    async fn own_reply(
        &self,
        active: &Arc<ActiveSession>,
    ) -> Result<tokio::sync::MutexGuard<'_, Option<Arc<ActiveSession>>>, String> {
        self.own_state(active)
            .await
            .ok_or_else(|| "No phone is connected.".to_owned())
    }

    /// Store one notification snapshot. False when `active` was replaced.
    async fn commit_notifications(
        &self,
        active: &Arc<ActiveSession>,
        views: Vec<NotificationView>,
    ) -> bool {
        let Some(_owner) = self.own_state(active).await else {
            return false;
        };
        let mut shown = self.notifications.write().await;
        let mut history = self.history.write().await;
        push_history(&mut history, &shown, &views);
        *shown = views;
        true
    }

    /// Make `active` the owner of the shared state and start it empty.
    async fn install_session(&self, active: &Arc<ActiveSession>) {
        let mut slot = self.session.lock().await;
        *slot = Some(Arc::clone(active));
        self.clear_session_state().await;
    }

    /// Clear shared session state and stop its windows and PC stream.
    ///
    /// A newer session that already replaced this one is left untouched. The
    /// caller holds `connect_gate`, so a new session cannot start in the
    /// middle of the cleanup.
    async fn finish_session(&self, active: &Arc<ActiveSession>) {
        let replaced = |slot: &Option<Arc<ActiveSession>>| {
            slot.as_ref()
                .is_some_and(|current| !Arc::ptr_eq(current, active))
        };
        if replaced(&*self.session.lock().await) {
            return;
        }
        self.stop_all_mirrors().await;
        self.pc_remote.stop();
        let mut slot = self.session.lock().await;
        if replaced(&slot) {
            return;
        }
        *slot = None;
        self.clear_session_state().await;
    }

    /// Forget everything the last phone sent. The caller locks `session`.
    async fn clear_session_state(&self) {
        self.notifications.write().await.clear();
        self.history.write().await.clear();
        self.conversations.write().await.clear();
        self.messages.write().await.clear();
        *self.thread_id.write().await = None;
        *self.sms_error.write().await = None;
        self.photos.write().await.clear();
        *self.photos_next.write().await = None;
        self.files.write().await.clear();
        *self.files_path.write().await = String::new();
        *self.files_writable.write().await = false;
        self.files_more.store(false, Ordering::Relaxed);
        *self.files_error.write().await = None;
        *self.phone.write().await = phone::PhoneState::default();
    }

    async fn remember_pin(&self, record: PinRecord) -> Result<()> {
        let mut pins = self.pins.write().await;
        if let Some(existing) = pins
            .iter_mut()
            .find(|pin| pin.peer_fingerprint == record.peer_fingerprint)
        {
            *existing = record;
        } else {
            pins.push(record);
        }
        self.store.save_pins(&pins).context("save pins")?;
        Ok(())
    }

    /// Complete state for the UI.
    pub(crate) async fn snapshot(&self) -> Snapshot {
        let pairing = self.pairing.lock().await.as_ref().map(|state| PairingView {
            qr: state.qr.clone(),
            expires_in_secs: state
                .expires_at
                .saturating_duration_since(Instant::now())
                .as_secs(),
        });
        let session = self.session.lock().await.clone().map(|active| SessionView {
            peer_name: active.peer_name.clone(),
            peer_id: active.peer_id.clone(),
            peer_fingerprint: active.peer_fingerprint.clone(),
            session_id: active.session_id.clone(),
            rtt_ms: active.session.rtt_ms(),
            connected_secs: active.connected_at.elapsed().as_secs(),
            tier: if pro::load_token().is_some() {
                "pro".to_owned()
            } else {
                active.tier.clone()
            },
        });
        // While a display request waits for the phone's consent the slot is
        // held; report no mirror instead of blocking the status call.
        let (mirror, windows) = match self.mirrors.try_lock() {
            Ok(slot) => {
                let mirror = slot
                    .iter()
                    .find(|mirror| mirror.app_package().is_empty() && mirror.window_open())
                    .map(|mirror| MirrorView {
                        session_id: mirror.session_id().to_owned(),
                        latency: mirror.latency(),
                    });
                let windows = slot
                    .iter()
                    .filter(|mirror| !mirror.app_package().is_empty() && mirror.window_open())
                    .map(|mirror| WindowView {
                        package: mirror.app_package().to_owned(),
                        label: mirror.label().to_owned(),
                        session_id: mirror.session_id().to_owned(),
                    })
                    .collect();
                (mirror, windows)
            }
            Err(_) => (None, Vec::new()),
        };
        let settings = self.settings.read().await.clone();
        let shown = |item: &&NotificationView| {
            !settings
                .muted_apps
                .iter()
                .any(|app| app.package == item.package)
        };
        let notifications = self
            .notifications
            .read()
            .await
            .iter()
            .filter(shown)
            .cloned()
            .collect();
        let history = self
            .history
            .read()
            .await
            .iter()
            .filter(shown)
            .cloned()
            .collect();
        let (status, media, call, finding) = {
            let phone = self.phone.read().await;
            (
                phone.status.clone(),
                phone.media.clone(),
                phone.visible_call(),
                phone.finding(),
            )
        };
        let conversations = self.conversations.read().await.clone();
        let messages = self.messages.read().await.clone();
        let thread_id = *self.thread_id.read().await;
        let sms_error = self.sms_error.read().await.clone();
        let photos = self.photos.read().await.clone();
        let photos_next = self.photos_next.read().await.clone();
        let files = self.files.read().await.clone();
        let files_path = self.files_path.read().await.clone();
        let files_writable = *self.files_writable.read().await;
        let files_error = self.files_error.read().await.clone();
        let transfers = self
            .transfer_queue
            .lock()
            .map(|queue| queue.views())
            .unwrap_or_default();
        Snapshot {
            device: DeviceView {
                id: self.profile.info.device_id.clone(),
                name: self.profile.info.name.clone(),
                fingerprint: self.profile.identity.fingerprint().to_hex(),
                port: self.port,
                version: APP_VERSION.to_owned(),
                lan_address: self.lan_ip().map(|ip| ip.to_string()),
            },
            pins: self.pins.read().await.len(),
            pairing,
            session,
            mirror,
            windows,
            notifications,
            history,
            conversations,
            thread_id,
            messages,
            sms_error,
            photos,
            photos_next,
            files,
            files_path,
            files_writable,
            files_more: self.files_more.load(Ordering::Relaxed),
            files_error,
            transfers,
            status,
            media,
            call,
            finding,
            settings,
        }
    }

    /// Open a pairing window (idempotent while one is open).
    pub(crate) async fn start_pairing(self: &Arc<Self>) -> Result<Snapshot, String> {
        if self.session.lock().await.is_some() {
            return Err("A phone is already connected.".to_owned());
        }
        let lan = self.lan_ip().ok_or_else(|| {
            "No local network address. Connect the desktop to Wi-Fi or Ethernet.".to_owned()
        })?;
        {
            let mut pairing = self.pairing.lock().await;
            if pairing.is_none() {
                let secret = PairSecret::generate();
                let payload = PairingPayload::new(
                    lan,
                    self.port,
                    self.profile.identity.fingerprint(),
                    secret.clone(),
                    self.profile.info.device_id.clone(),
                    self.profile.info.name.clone(),
                )
                .map_err(|err| err.to_string())?;
                let uri = payload.encode_uri().map_err(|err| err.to_string())?;
                let qr = projection::qr_matrix(&uri)?;
                *pairing = Some(PairingState {
                    secret,
                    uri,
                    qr,
                    expires_at: Instant::now() + QR_TTL,
                });
                self.verifier.set_pairing_open(true);
            }
        }
        let daemon = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(QR_TTL).await;
            daemon.expire_pairing().await;
        });
        Ok(self.snapshot().await)
    }

    async fn expire_pairing(&self) {
        let mut pairing = self.pairing.lock().await;
        let expired = pairing
            .as_ref()
            .is_some_and(|state| state.expires_at <= Instant::now());
        if expired {
            *pairing = None;
            self.verifier.set_pairing_open(false);
            info!("pairing window expired");
        }
    }

    /// Close the pairing window.
    pub(crate) async fn cancel_pairing(&self) {
        let mut pairing = self.pairing.lock().await;
        *pairing = None;
        self.verifier.set_pairing_open(false);
    }

    /// Close the live session.
    pub(crate) async fn disconnect(&self, reason: &str) {
        self.pc_remote.stop();
        let active = self.session.lock().await.take();
        if let Some(active) = active {
            active.session.close(reason).await;
            active
                .session
                .connection
                .close(0u32.into(), b"desktop disconnected");
        }
    }

    /// Ask the phone to dismiss one notification.
    pub(crate) async fn dismiss_notification(&self, key: String) -> Result<Snapshot, String> {
        self.dismiss_notifications(vec![key]).await
    }

    /// Ask the phone to dismiss several notifications.
    pub(crate) async fn dismiss_notifications(
        &self,
        keys: Vec<String>,
    ) -> Result<Snapshot, String> {
        let active = self
            .session
            .lock()
            .await
            .clone()
            .ok_or_else(|| "No phone is connected.".to_owned())?;
        let envelope = Envelope {
            msg_id: 0,
            reply_to: 0,
            status: None,
            body: Some(envelope::Body::NotificationDismiss(
                core_proto::NotificationDismissRequest { keys },
            )),
        };
        active
            .session
            .control
            .send(envelope)
            .await
            .map_err(|err| err.to_string())?;
        Ok(self.snapshot().await)
    }

    /// Send reply text to one notification on the phone.
    pub(crate) async fn reply_notification(
        &self,
        key: String,
        action_index: u32,
        text: String,
    ) -> Result<Snapshot, String> {
        if text.is_empty() {
            return Err("The reply is empty.".to_owned());
        }
        let active = self
            .session
            .lock()
            .await
            .clone()
            .ok_or_else(|| "No phone is connected.".to_owned())?;
        let envelope = Envelope {
            msg_id: 0,
            reply_to: 0,
            status: None,
            body: Some(envelope::Body::NotificationReply(
                core_proto::NotificationReplyRequest {
                    key,
                    action_index,
                    result_key: String::new(),
                    text,
                },
            )),
        };
        active
            .session
            .control
            .send(envelope)
            .await
            .map_err(|err| err.to_string())?;
        Ok(self.snapshot().await)
    }

    /// Live session or a message for the window.
    async fn active_session(&self) -> Result<Arc<ActiveSession>, String> {
        self.session
            .lock()
            .await
            .clone()
            .ok_or_else(|| "No phone is connected.".to_owned())
    }

    /// Ask the phone for its conversation list again.
    pub(crate) async fn request_conversations(&self) -> Result<Snapshot, String> {
        let active = self.active_session().await?;
        active
            .session
            .control
            .send(conversation_request(MAX_CONVERSATIONS))
            .await
            .map_err(|err| err.to_string())?;
        Ok(self.snapshot().await)
    }

    /// Open one conversation and ask the phone for its newest messages.
    pub(crate) async fn open_thread(&self, thread_id: i64) -> Result<Snapshot, String> {
        let active = self.active_session().await?;
        {
            let _owner = self.own_reply(&active).await?;
            *self.thread_id.write().await = Some(thread_id);
            self.messages.write().await.clear();
        }
        active
            .session
            .control
            .send(thread_request(thread_id))
            .await
            .map_err(|err| err.to_string())?;
        Ok(self.snapshot().await)
    }

    /// Load one page of photos from the phone.
    pub(crate) async fn fetch_photos(&self, page_token: String) -> Result<Snapshot, String> {
        let active = self.active_session().await?;
        let first_page = page_token.is_empty();
        let response = active
            .session
            .control
            .request(Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(envelope::Body::MediaPageRequest(
                    core_proto::MediaPageRequest {
                        limit: MAX_PHOTOS_PAGE,
                        page_token,
                        kind_filter: core_proto::MediaKind::Photo as i32,
                        bucket: String::new(),
                    },
                )),
            })
            .await
            .map_err(|err| err.to_string())?;
        match response.body {
            Some(envelope::Body::MediaPageResponse(page)) => {
                let (views, next) = photo_views(page);
                // Release the guards before `snapshot`, which takes the same
                // locks: holding them here would block forever.
                {
                    let _owner = self.own_reply(&active).await?;
                    let mut slot = self.photos.write().await;
                    if first_page {
                        *slot = views;
                    } else {
                        slot.extend(views);
                    }
                    *self.photos_next.write().await = (!next.is_empty()).then_some(next);
                }
                Ok(self.snapshot().await)
            }
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }

    /// Load one thumbnail or preview from the phone.
    pub(crate) async fn fetch_thumbnail(
        &self,
        media_id: i64,
        max_dim: u32,
    ) -> Result<(String, Vec<u8>), String> {
        let active = self.active_session().await?;
        let response = active
            .session
            .control
            .request(Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(envelope::Body::ThumbnailRequest(
                    core_proto::ThumbnailRequest { media_id, max_dim },
                )),
            })
            .await
            .map_err(|err| err.to_string())?;
        match response.body {
            Some(envelope::Body::ThumbnailResponse(thumb)) => {
                if thumb.inline_data.is_empty() {
                    return Err("The phone has no thumbnail for this photo.".to_owned());
                }
                let mime = if thumb.mime.is_empty() {
                    "image/webp".to_owned()
                } else {
                    thumb.mime
                };
                Ok((mime, thumb.inline_data))
            }
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }

    /// Load a large preview of one photo for the viewer.
    pub(crate) async fn fetch_photo_preview(
        &self,
        media_id: i64,
    ) -> Result<(String, Vec<u8>), String> {
        self.fetch_thumbnail(media_id, PHOTO_PREVIEW_DIM).await
    }

    /// Load the original bytes of one photo for the zoomable viewer.
    pub(crate) async fn fetch_photo_full(
        &self,
        media_id: i64,
    ) -> Result<(String, Vec<u8>), String> {
        let active = self.active_session().await?;
        let transfer = client_token();
        let mut offset = 0u64;
        let mut data = Vec::new();
        let mut mime = String::new();
        loop {
            let response = active
                .session
                .control
                .request(Envelope {
                    msg_id: 0,
                    reply_to: 0,
                    status: None,
                    body: Some(envelope::Body::MediaChunkRequest(
                        core_proto::MediaChunkRequest {
                            transfer_id: transfer.clone(),
                            media_id,
                            offset,
                            max_bytes: FILE_CHUNK as u32,
                        },
                    )),
                })
                .await
                .map_err(|err| err.to_string())?;
            if let Some(message) = reply_error(&response) {
                return Err(message);
            }
            match response.body {
                Some(envelope::Body::MediaChunk(chunk)) => {
                    if mime.is_empty() && !chunk.mime.is_empty() {
                        mime = chunk.mime;
                    }
                    if data.len() + chunk.data.len() > MAX_PHOTO_FULL_BYTES {
                        return Err("This photo is too large.".to_owned());
                    }
                    data.extend_from_slice(&chunk.data);
                    offset += chunk.data.len() as u64;
                    if chunk.last {
                        break;
                    }
                    if chunk.data.is_empty() {
                        return Err("The phone stopped sending the photo.".to_owned());
                    }
                }
                _ => return Err("phone sent an unexpected reply".to_owned()),
            }
        }
        if data.is_empty() {
            return Err("The phone has no thumbnail for this photo.".to_owned());
        }
        Ok((mime, data))
    }

    /// Remove one photo from the phone gallery and from the loaded page.
    pub(crate) async fn delete_photo(&self, media_id: i64) -> Result<Snapshot, String> {
        let active = self.active_session().await?;
        let response = active
            .session
            .control
            .request(Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(envelope::Body::MediaDeleteRequest(
                    core_proto::MediaDeleteRequest { media_id },
                )),
            })
            .await
            .map_err(|err| err.to_string())?;
        if let Some(message) = reply_error(&response) {
            return Err(message);
        }
        match response.body {
            Some(envelope::Body::MediaDeleteResponse(deleted)) if deleted.media_id == media_id => {
                {
                    let _owner = self.own_reply(&active).await?;
                    self.photos
                        .write()
                        .await
                        .retain(|photo| photo.media_id != media_id);
                }
                Ok(self.snapshot().await)
            }
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }

    /// Copy the original photo file to the desktop; `save_to` is empty for
    /// the Downloads folder, else the chosen file path. Runs as one queued
    /// transfer.
    async fn save_photo(
        &self,
        media_id: i64,
        name: &str,
        save_to: &str,
        progress: &(dyn Fn(u64) + Sync),
        cancel: &AtomicBool,
    ) -> Result<String, String> {
        let name = photo_name(name)?;
        self.receive(&Source::Photo(media_id), &name, save_to, progress, cancel)
            .await
    }

    /// Copy one file or photo from the phone, chunk by chunk.
    ///
    /// The phone sends the size and the time of the original with each chunk.
    /// They choose the part file, so a copy continues only from bytes of the
    /// same version, and a change during the copy stops it.
    async fn receive(
        &self,
        source: &Source<'_>,
        name: &str,
        save_to: &str,
        progress: &(dyn Fn(u64) + Sync),
        cancel: &AtomicBool,
    ) -> Result<String, String> {
        let active = self.active_session().await?;
        let transfer = client_token();
        let mut piece = source.read(&active, &transfer, 0).await?;
        let version = piece.version;
        if version.bytes > source.limit() {
            return Err(source.too_large());
        }
        let mut file = IncomingFile::create(
            save_to,
            &desktop_name(name),
            &format!("{}\n{}", active.peer_fingerprint, source.key()),
            version,
        )?;
        let mut offset = file.existing();
        if offset > piece.data.len() as u64 {
            progress(offset);
            piece = source.read(&active, &transfer, offset).await?;
        } else if offset > 0 {
            // The first chunk already holds these bytes.
            file.restart()?;
            offset = 0;
        }
        // Bytes of a version that is gone are useless for the next try.
        let mut resumable = version.known();
        let outcome = async {
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Transfer cancelled.".to_owned());
                }
                let next = offset.saturating_add(piece.data.len() as u64);
                if piece.version != version || (version.known() && next > version.bytes) {
                    resumable = false;
                    return Err(CHANGED_ON_PHONE.to_owned());
                }
                if next > source.limit() || (!version.known() && next > MAX_UNSIZED_BYTES) {
                    resumable = false;
                    return Err(source.too_large());
                }
                file.write(&piece.data)?;
                offset = next;
                progress(offset);
                if piece.last {
                    break;
                }
                if piece.data.is_empty() {
                    return Err(source.stopped());
                }
                piece = source.read(&active, &transfer, offset).await?;
            }
            if version.known() && offset != version.bytes {
                resumable = false;
                return Err(CHANGED_ON_PHONE.to_owned());
            }
            Ok(())
        }
        .await;
        match outcome {
            Ok(()) => Ok(file.finish()?.display().to_string()),
            Err(error) => {
                if resumable && offset > 0 && !cancel.load(Ordering::Relaxed) {
                    file.keep();
                }
                Err(error)
            }
        }
    }

    /// List one phone folder in the Files panel.
    pub(crate) async fn list_files(&self, path: String) -> Result<Snapshot, String> {
        let active = self.active_session().await?;
        let response = active
            .session
            .control
            .request(Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(envelope::Body::FileListRequest(
                    core_proto::FileListRequest {
                        path,
                        page_token: String::new(),
                    },
                )),
            })
            .await
            .map_err(|err| err.to_string())?;
        if let Some(message) = reply_error(&response) {
            self.set_files_error(&active, message).await?;
            return Ok(self.snapshot().await);
        }
        match response.body {
            Some(envelope::Body::FileListResponse(list)) => {
                // The phone cuts a very large folder and says so with a token.
                let more = !list.next_page_token.is_empty() || list.entries.len() > MAX_FILE_VIEWS;
                let views = file_views(list.entries);
                {
                    let _owner = self.own_reply(&active).await?;
                    *self.files.write().await = views;
                    *self.files_path.write().await = list.path;
                    *self.files_writable.write().await = list.writable;
                    self.files_more.store(more, Ordering::Relaxed);
                    *self.files_error.write().await = None;
                }
                Ok(self.snapshot().await)
            }
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }

    /// Show one message in the Files panel.
    async fn set_files_error(
        &self,
        active: &Arc<ActiveSession>,
        message: String,
    ) -> Result<(), String> {
        let _owner = self.own_reply(active).await?;
        *self.files_error.write().await = Some(message);
        Ok(())
    }

    /// Copy one phone file to the desktop; `save_to` is empty for the
    /// Downloads folder, else the chosen file path. Runs as one queued
    /// transfer.
    async fn download_file(
        &self,
        path: &str,
        save_to: &str,
        progress: &(dyn Fn(u64) + Sync),
        cancel: &AtomicBool,
    ) -> Result<String, String> {
        let name = file_name(path)?;
        self.receive(&Source::File(path), &name, save_to, progress, cancel)
            .await
    }

    /// Copy one desktop file to a phone folder. Runs as one queued transfer.
    async fn upload_file(
        &self,
        local_path: &str,
        target_dir: &str,
        progress: &(dyn Fn(u64) + Sync),
        cancel: &AtomicBool,
    ) -> Result<String, String> {
        let active = self.active_session().await?;
        let name = file_name(local_path)?;
        let mut file = std::fs::File::open(local_path)
            .map_err(|err| format!("cannot open {local_path}: {err}"))?;
        let size = file.metadata().map_err(|err| err.to_string())?.len();
        let transfer = client_token();
        let mut offset = 0u64;
        let mut seq = 0u32;
        let mut buffer = vec![0u8; FILE_CHUNK];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Transfer cancelled.".to_owned());
            }
            let read = file.read(&mut buffer).map_err(|err| err.to_string())?;
            // An empty file still needs one last chunk, or the phone never
            // creates it.
            let last = read == 0 || offset + read as u64 >= size;
            let response = active
                .session
                .control
                .request(Envelope {
                    msg_id: 0,
                    reply_to: 0,
                    status: None,
                    body: Some(envelope::Body::FileChunk(core_proto::FileChunk {
                        transfer_id: transfer.clone(),
                        seq,
                        offset,
                        data: buffer[..read].to_vec(),
                        last,
                        file_name: name.clone(),
                        target_dir: target_dir.to_owned(),
                        ..Default::default()
                    })),
                })
                .await
                .map_err(|err| err.to_string())?;
            if let Some(message) = reply_error(&response) {
                return Err(message);
            }
            match response.body {
                Some(envelope::Body::FileChunkAck(ack)) => {
                    if let Some(message) = status_error(ack.status.as_ref()) {
                        return Err(message);
                    }
                    if ack.written != offset + read as u64 {
                        return Err("The phone stored a different number of bytes.".to_owned());
                    }
                }
                _ => return Err("phone sent an unexpected reply".to_owned()),
            }
            offset += read as u64;
            progress(offset);
            seq = seq.saturating_add(1);
            if last {
                break;
            }
        }
        Ok(format!("{}/{name}", target_dir.trim_end_matches('/')))
    }

    /// Add one desktop file to the transfer queue.
    pub(crate) async fn enqueue_upload(
        self: &Arc<Self>,
        local_path: String,
        target_dir: String,
    ) -> Result<Snapshot, String> {
        self.active_session().await?;
        let meta = std::fs::metadata(&local_path)
            .map_err(|err| format!("Cannot open {local_path}: {err}"))?;
        if !meta.is_file() {
            return Err("Choose a file, not a folder.".to_owned());
        }
        let name = file_name(&local_path)?;
        let detail = target_dir.clone();
        let job = TransferJob::Upload {
            local_path,
            target_dir,
        };
        self.start_transfer(job, "upload", name, detail, meta.len())?;
        Ok(self.snapshot().await)
    }

    /// Add one phone file to the transfer queue.
    pub(crate) async fn enqueue_download(
        self: &Arc<Self>,
        path: String,
        save_to: String,
    ) -> Result<Snapshot, String> {
        self.active_session().await?;
        let name = file_name(&path)?;
        let total_bytes = self
            .files
            .read()
            .await
            .iter()
            .find(|file| file.path == path)
            .map_or(0, |file| file.size_bytes);
        let detail = destination_folder(&save_to);
        let job = TransferJob::Download { path, save_to };
        self.start_transfer(job, "download", name, detail, total_bytes)?;
        Ok(self.snapshot().await)
    }

    /// Add one original photo to the transfer queue.
    pub(crate) async fn enqueue_photo(
        self: &Arc<Self>,
        media_id: i64,
        name: String,
        save_to: String,
    ) -> Result<Snapshot, String> {
        self.active_session().await?;
        let name = photo_name(&name)?;
        let total_bytes = self
            .photos
            .read()
            .await
            .iter()
            .find(|photo| photo.media_id == media_id)
            .map_or(0, |photo| photo.size_bytes);
        let detail = destination_folder(&save_to);
        let job = TransferJob::Photo {
            media_id,
            name: name.clone(),
            save_to,
        };
        self.start_transfer(job, "photo", name, detail, total_bytes)?;
        Ok(self.snapshot().await)
    }

    /// Stop one waiting or running transfer.
    pub(crate) async fn cancel_transfer(&self, id: String) -> Result<Snapshot, String> {
        if let Ok(mut queue) = self.transfer_queue.lock() {
            queue.cancel(&id);
        }
        Ok(self.snapshot().await)
    }

    /// Put a failed or cancelled transfer back at the end of the queue.
    pub(crate) async fn retry_transfer(self: &Arc<Self>, id: String) -> Result<Snapshot, String> {
        self.active_session().await?;
        let retried = {
            let mut queue = self
                .transfer_queue
                .lock()
                .map_err(|_| "The transfer list is unavailable.".to_owned())?;
            queue.retry(&id, unix_now_ms())
        };
        if retried.is_none() {
            return Err("This transfer cannot be tried again.".to_owned());
        }
        self.ensure_transfer_worker();
        Ok(self.snapshot().await)
    }

    /// Remove the finished transfers from the list.
    pub(crate) async fn clear_transfers(&self) -> Result<Snapshot, String> {
        if let Ok(mut queue) = self.transfer_queue.lock() {
            queue.clear_finished();
        }
        Ok(self.snapshot().await)
    }

    fn start_transfer(
        self: &Arc<Self>,
        job: TransferJob,
        kind: &str,
        name: String,
        detail: String,
        total_bytes: u64,
    ) -> Result<(), String> {
        {
            let mut queue = self
                .transfer_queue
                .lock()
                .map_err(|_| "The transfer list is unavailable.".to_owned())?;
            queue.push(job, kind, name, detail, total_bytes, unix_now_ms());
        }
        self.ensure_transfer_worker();
        Ok(())
    }

    /// Start the single worker unless it is already running.
    fn ensure_transfer_worker(self: &Arc<Self>) {
        if self.transfer_worker.swap(true, Ordering::AcqRel) {
            return;
        }
        let daemon = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let next = daemon
                    .transfer_queue
                    .lock()
                    .ok()
                    .and_then(|mut queue| queue.next());
                let Some((id, job, cancel)) = next else {
                    daemon.transfer_worker.store(false, Ordering::Release);
                    let waiting = daemon
                        .transfer_queue
                        .lock()
                        .map(|queue| queue.has_queued())
                        .unwrap_or(false);
                    if waiting {
                        daemon.ensure_transfer_worker();
                    }
                    break;
                };
                let queue = Arc::clone(&daemon.transfer_queue);
                let progress = {
                    let queue = Arc::clone(&queue);
                    let id = id.clone();
                    move |done: u64| {
                        if let Ok(mut queue) = queue.lock() {
                            queue.set_progress(&id, done);
                        }
                    }
                };
                let outcome = match &job {
                    TransferJob::Upload {
                        local_path,
                        target_dir,
                    } => {
                        daemon
                            .upload_file(local_path, target_dir, &progress, &cancel)
                            .await
                    }
                    TransferJob::Download { path, save_to } => {
                        daemon
                            .download_file(path, save_to, &progress, &cancel)
                            .await
                    }
                    TransferJob::Photo {
                        media_id,
                        name,
                        save_to,
                    } => {
                        daemon
                            .save_photo(*media_id, name, save_to, &progress, &cancel)
                            .await
                    }
                };
                if let Ok(mut queue) = queue.lock() {
                    match outcome {
                        Ok(path) => queue.finish_done(&id, path),
                        Err(error) => {
                            if cancel.load(Ordering::Relaxed) {
                                queue.finish_cancelled(&id);
                            } else {
                                queue.finish_failed(&id, error);
                            }
                        }
                    }
                };
            }
        });
    }

    /// Rename one file or folder on the phone.
    pub(crate) async fn rename_file(
        &self,
        path: String,
        new_name: String,
    ) -> Result<Snapshot, String> {
        let name = new_name.trim().to_owned();
        if name.is_empty() {
            return Err("Type a new name.".to_owned());
        }
        if name.contains(['/', '\\']) {
            return Err("Use a name without a folder.".to_owned());
        }
        if name.chars().count() > MAX_FILE_NAME_CHARS {
            return Err(format!(
                "A file name can hold at most {MAX_FILE_NAME_CHARS} characters."
            ));
        }
        self.file_op(core_proto::FileOpKind::Rename, path, name, false)
            .await
    }

    /// Delete one file or folder, with its content, on the phone.
    pub(crate) async fn delete_file(&self, path: String) -> Result<Snapshot, String> {
        self.file_op(core_proto::FileOpKind::Delete, path, String::new(), true)
            .await
    }

    /// Ask the phone to change one entry, then show the folder again.
    async fn file_op(
        &self,
        kind: core_proto::FileOpKind,
        path: String,
        new_name: String,
        recursive: bool,
    ) -> Result<Snapshot, String> {
        let active = self.active_session().await?;
        let op_id = client_token();
        let response = active
            .session
            .control
            .request(Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(envelope::Body::FileOpRequest(core_proto::FileOpRequest {
                    op_id: op_id.clone(),
                    kind: kind as i32,
                    path,
                    new_name,
                    recursive,
                })),
            })
            .await
            .map_err(|err| err.to_string())?;
        let folder = self.files_path.read().await.clone();
        let snapshot = self.list_files(folder).await?;
        if let Some(message) = reply_error(&response) {
            self.set_files_error(&active, message).await?;
            return Ok(self.snapshot().await);
        }
        match response.body {
            Some(envelope::Body::FileOpResult(result)) if result.op_id == op_id => {
                if result.ok {
                    Ok(snapshot)
                } else {
                    let message = if result.message.is_empty() {
                        "The phone could not do that.".to_owned()
                    } else {
                        result.message
                    };
                    self.set_files_error(&active, message).await?;
                    Ok(self.snapshot().await)
                }
            }
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }

    /// Close the open conversation.
    pub(crate) async fn close_thread(&self) {
        *self.thread_id.write().await = None;
        self.messages.write().await.clear();
    }

    /// Send one SMS from the phone to one conversation.
    pub(crate) async fn send_sms(
        &self,
        thread_id: i64,
        recipients: Vec<String>,
        body: String,
    ) -> Result<Snapshot, String> {
        let body = body.trim().to_owned();
        if body.is_empty() {
            return Err("The message is empty.".to_owned());
        }
        if body.chars().count() > MAX_SMS_CHARS {
            return Err(format!(
                "A message can hold at most {MAX_SMS_CHARS} characters."
            ));
        }
        if recipients.is_empty() {
            return Err("This conversation has no phone number.".to_owned());
        }
        let active = self.active_session().await?;
        {
            let _owner = self.own_reply(&active).await?;
            *self.sms_error.write().await = None;
        }
        let client_token = client_token();
        active
            .session
            .control
            .send(Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(envelope::Body::SendMessageRequest(
                    core_proto::SendMessageRequest {
                        thread_id,
                        recipients,
                        body,
                        attachments: Vec::new(),
                        client_token,
                    },
                )),
            })
            .await
            .map_err(|err| err.to_string())?;
        Ok(self.snapshot().await)
    }

    /// Measure one control-plane round trip.
    pub(crate) async fn probe(&self) -> Result<u64, String> {
        let active = self
            .session
            .lock()
            .await
            .clone()
            .ok_or_else(|| "No phone is connected.".to_owned())?;
        let started = Instant::now();
        let response = active
            .session
            .control
            .request(Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(envelope::Body::Ping(core_proto::Ping {
                    sent_at_unix_ms: unix_now_ms(),
                })),
            })
            .await
            .map_err(|err| err.to_string())?;
        match response.body {
            Some(envelope::Body::Pong(_)) => {
                Ok(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX))
            }
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }

    /// Open the full-screen mirror window and start the video stream.
    pub(crate) async fn start_mirror(self: &Arc<Self>) -> Result<Snapshot, String> {
        let active = self
            .session
            .lock()
            .await
            .clone()
            .ok_or_else(|| "No phone is connected.".to_owned())?;
        let token = pro::load_token();
        self.open_window(active, String::new(), String::new(), token)
            .await?;
        Ok(self.snapshot().await)
    }

    /// Open one app in its own Pro Mode window.
    pub(crate) async fn start_app_window(
        self: &Arc<Self>,
        package: String,
        label: String,
    ) -> Result<Snapshot, String> {
        let package = package.trim().to_owned();
        if package.is_empty()
            || package.len() > 255
            || !package.bytes().all(|byte| byte.is_ascii_graphic())
        {
            return Err("This app name is not valid.".to_owned());
        }
        let token = pro::load_token().ok_or_else(|| {
            "App windows need Pro Mode. Start Pro Mode on the phone with Shizuku, or connect the phone over USB and start Pro Mode on the PC."
                .to_owned()
        })?;
        let active = self
            .session
            .lock()
            .await
            .clone()
            .ok_or_else(|| "No phone is connected.".to_owned())?;
        self.open_window(active, package, label, Some(token))
            .await?;
        Ok(self.snapshot().await)
    }

    /// Start one window unless the same display already has an open window.
    async fn open_window(
        self: &Arc<Self>,
        active: Arc<ActiveSession>,
        app_package: String,
        label: String,
        pro_token: Option<String>,
    ) -> Result<(), String> {
        let mut mirrors = self.mirrors.lock().await;
        let ended = Self::take_finished(&mut mirrors);
        if mirrors
            .iter()
            .any(|mirror| mirror.app_package() == app_package && !mirror.is_finished())
        {
            drop(mirrors);
            for session in ended {
                mirror::send_end(&active.session, session.session_id(), "window closed").await;
            }
            return Ok(());
        }
        for session in ended {
            mirror::send_end(&active.session, session.session_id(), "window closed").await;
        }
        let token = match app_package.is_empty() {
            true => pro_token,
            false => pro_token.or_else(pro::load_token),
        };
        let label = label.trim().to_owned();
        let shown_label = if label.is_empty() {
            app_package.clone()
        } else {
            label.clone()
        };
        let title = if app_package.is_empty() {
            active.peer_name.clone()
        } else if label.is_empty() {
            format!("{} · {}", app_package, active.peer_name)
        } else {
            format!("{} · {}", label, active.peer_name)
        };
        let notice = Arc::new(video_player::WindowNotice::default());
        let drops = Arc::new(DropUploader {
            daemon: Arc::downgrade(self),
            runtime: tokio::runtime::Handle::current(),
            notice: Arc::clone(&notice),
        });
        let session = mirror::start(
            Arc::clone(&active.session),
            mirror::WindowSpec {
                title,
                app_package,
                label: shown_label,
            },
            Arc::new(AtomicBool::new(false)),
            token,
            drops,
            notice,
        )
        .await?;
        mirrors.push(session);
        Ok(())
    }

    fn take_finished(mirrors: &mut Vec<mirror::MirrorSession>) -> Vec<mirror::MirrorSession> {
        let mut kept = Vec::with_capacity(mirrors.len());
        let mut ended = Vec::new();
        for session in mirrors.drain(..) {
            if session.is_finished() {
                ended.push(session);
            } else {
                kept.push(session);
            }
        }
        *mirrors = kept;
        ended
    }

    /// Close the windows whose session ended and tell the phone.
    pub(crate) async fn reap_mirrors(self: &Arc<Self>) {
        let active = self.session.lock().await.clone();
        let (ended, now_empty) = {
            let mut mirrors = self.mirrors.lock().await;
            let ended = Self::take_finished(&mut mirrors);
            (ended, mirrors.is_empty())
        };
        if ended.is_empty() {
            return;
        }
        if let Some(active) = &active {
            for session in &ended {
                mirror::send_end(&active.session, session.session_id(), "window closed").await;
            }
        }
        drop(ended);
        if now_empty {
            schedule_trim();
        }
    }

    /// Close one app window. Other app windows and the phone screen stay open.
    pub(crate) async fn close_app_window(&self, package: &str) {
        let package = package.trim();
        if package.is_empty() {
            return;
        }
        let removed: Vec<mirror::MirrorSession> = {
            let mut mirrors = self.mirrors.lock().await;
            let (matching, rest): (Vec<_>, Vec<_>) = mirrors
                .drain(..)
                .partition(|mirror| mirror.app_package() == package);
            *mirrors = rest;
            matching
        };
        if removed.is_empty() {
            return;
        }
        let active = self.session.lock().await.clone();
        for session in removed {
            session.stop();
            if let Some(active) = &active {
                mirror::send_end(&active.session, session.session_id(), "window closed").await;
            }
        }
        let empty = self.mirrors.lock().await.is_empty();
        if empty {
            schedule_trim();
        }
    }

    /// Close the full-screen mirror window, if one is open.
    pub(crate) async fn stop_mirror(&self) {
        let removed: Vec<mirror::MirrorSession> = {
            let mut mirrors = self.mirrors.lock().await;
            let (main, rest): (Vec<_>, Vec<_>) = mirrors
                .drain(..)
                .partition(|mirror| mirror.app_package().is_empty());
            *mirrors = rest;
            main
        };
        if removed.is_empty() {
            return;
        }
        let active = self.session.lock().await.clone();
        for session in removed {
            session.stop();
            if let Some(active) = &active {
                mirror::send_end(&active.session, session.session_id(), "mirror stopped").await;
            }
        }
        let empty = self.mirrors.lock().await.is_empty();
        if empty {
            schedule_trim();
        }
    }

    /// Close every mirror and app window.
    pub(crate) async fn stop_all_mirrors(&self) {
        let removed: Vec<mirror::MirrorSession> = {
            let mut mirrors = self.mirrors.lock().await;
            mirrors.drain(..).collect()
        };
        if removed.is_empty() {
            return;
        }
        let active = self.session.lock().await.clone();
        for session in removed {
            session.stop();
            if let Some(active) = &active {
                mirror::send_end(&active.session, session.session_id(), "mirror stopped").await;
            }
        }
        schedule_trim();
    }

    /// URI of the open pairing window, for the CLI.
    async fn pairing_uri(&self) -> Option<String> {
        self.pairing
            .lock()
            .await
            .as_ref()
            .map(|state| state.uri.clone())
    }

    async fn shutdown(&self) {
        self.stop_all_mirrors().await;
        self.disconnect("daemon stopped").await;
        self.endpoint.close(0u32.into(), b"daemon stopped");
    }
}

async fn run(pair: bool) -> Result<()> {
    let store = Store::open()?;
    let daemon = Daemon::start(store).await?;
    let mut ipc_server = tokio::spawn(ipc::serve(Arc::clone(&daemon)));

    let snapshot = daemon.snapshot().await;
    println!(
        "LinkForge daemon {APP_VERSION} — {} ({})",
        snapshot.device.name, snapshot.device.id
    );
    println!(
        "QUIC UDP port {} · fingerprint {}",
        snapshot.device.port, snapshot.device.fingerprint
    );
    if snapshot.device.lan_address.is_none() {
        println!("No LAN address found. Pairing is disabled until the network is up.");
    }

    if pair {
        daemon.start_pairing().await.map_err(|err| anyhow!(err))?;
        if let Some(uri) = daemon.pairing_uri().await {
            let code = qrcode::QrCode::new(uri.as_bytes())?;
            println!();
            println!("Scan this code with the LinkForge app. It expires in 120 s.");
            println!(
                "{}",
                code.render::<qrcode::render::unicode::Dense1x2>()
                    .quiet_zone(true)
                    .build()
            );
        }
    }

    println!();
    println!("Press Ctrl+C to stop. The Tauri shell connects over local IPC.");
    // Without IPC no window can reach this daemon, so stop instead of holding
    // the phone in a second, invisible process.
    let result = tokio::select! {
        signal = tokio::signal::ctrl_c() => signal.context("wait for Ctrl+C"),
        () = daemon.quit.notified() => {
            // Let the answer reach the window before the pipe closes.
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            Ok(())
        }
        stopped = &mut ipc_server => match stopped {
            Ok(Ok(())) => Ok(()),
            Ok(Err(err)) => Err(err).context("local IPC stopped"),
            Err(err) => Err(err).context("local IPC stopped"),
        },
    };
    daemon.shutdown().await;
    result
}

/// Notifications kept for the desktop window.
const MAX_NOTIFICATIONS: usize = 100;

/// Removed notifications kept as history for the desktop window.
const MAX_HISTORY: usize = 50;

/// Longest text kept per field.
const MAX_NOTIFICATION_CHARS: usize = 500;

/// Conversations kept for the Messages panel.
const MAX_CONVERSATIONS: usize = 200;

/// Messages kept per open conversation.
const MAX_THREAD_VIEWS: usize = 200;

/// Longest message text kept or sent.
const MAX_SMS_CHARS: usize = 4000;

/// Photos asked for in one page.
const MAX_PHOTOS_PAGE: u32 = 60;

/// Photos kept in the panel.
const MAX_PHOTOS: usize = 400;

/// Longest edge of a thumbnail, in pixels.
pub(crate) const THUMBNAIL_DIM: u32 = 320;

/// Longest edge of the photo viewer preview, in pixels. The phone does not make
/// larger ones.
const PHOTO_PREVIEW_DIM: u32 = 1024;

/// Largest photo the daemon copies to the desktop.
const MAX_PHOTO_BYTES: u64 = 64 * 1024 * 1024;

/// Largest photo the daemon loads into the full-size viewer. The bytes travel
/// as base64 through the local IPC pipe, which accepts 80 MiB per line.
const MAX_PHOTO_FULL_BYTES: usize = 16 * 1024 * 1024;

/// Most bytes copied from a phone that does not tell the size of the file.
const MAX_UNSIZED_BYTES: u64 = 16 * 1024 * 1024 * 1024;

/// Error for a copy whose source is no longer the one that was started.
const CHANGED_ON_PHONE: &str = "The file on the phone changed. Try again.";

/// Bytes sent in one file chunk.
const FILE_CHUNK: usize = 256 * 1024;

/// Entries kept for the Files panel.
const MAX_FILE_VIEWS: usize = 2000;

/// Longest accepted file name sent to the phone.
const MAX_FILE_NAME_CHARS: usize = 200;

/// How a phone must prove itself: a pinned phone by its certificate, a new one
/// by the QR secret. `None` means it has neither and must be refused.
fn handshake_options(
    peer: Fingerprint,
    known_phone: bool,
    secret: Option<PairSecret>,
) -> Option<HandshakeOptions> {
    if known_phone {
        return Some(HandshakeOptions::pinned(peer));
    }
    secret.map(|secret| HandshakeOptions::pairing(peer, secret))
}

/// First error message in a reply, if any.
fn reply_error(reply: &Envelope) -> Option<String> {
    status_error(reply.status.as_ref())
}

/// Message of one failed status, if it is a failure.
fn status_error(status: Option<&core_proto::Status>) -> Option<String> {
    status
        .filter(|status| status.code != core_proto::ErrorCode::Ok as i32)
        .map(|status| {
            if status.message.is_empty() {
                "The phone could not do that.".to_owned()
            } else {
                status.message.clone()
            }
        })
}

/// Convert one phone folder into rows for the Files panel.
fn file_views(entries: Vec<core_proto::RemoteEntry>) -> Vec<FileView> {
    let mut views = entries
        .into_iter()
        .map(|item| FileView {
            path: item.path,
            name: item.name,
            is_dir: item.is_dir,
            size_bytes: item.size_bytes,
            mtime_unix_ms: item.mtime_unix_ms,
            hidden: item.is_hidden,
        })
        .collect::<Vec<_>>();
    views.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    views.truncate(MAX_FILE_VIEWS);
    views
}

/// Last path component, used as the file name on the other side.
fn file_name(path: &str) -> Result<String, String> {
    let name = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned();
    if name.is_empty() || name == "." || name == ".." {
        return Err("This path has no file name.".to_owned());
    }
    Ok(name)
}

/// File name for one photo; drops any folder.
fn photo_name(name: &str) -> Result<String, String> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err("This photo has no file name.".to_owned());
    }
    Ok(name.chars().take(MAX_FILE_NAME_CHARS).collect())
}

/// Phone file name in a form that this desktop can store.
fn desktop_name(name: &str) -> String {
    if cfg!(windows) {
        windows_name(name)
    } else {
        name.to_owned()
    }
}

/// Replace what Windows does not allow in a file name. `Report?.pdf` cannot be
/// created there, and `C:tool.exe` would leave the chosen folder.
fn windows_name(name: &str) -> String {
    let mut clean: String = name
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            ch if ch.is_control() => '_',
            ch => ch,
        })
        .collect();
    clean.truncate(clean.trim_end_matches(['.', ' ']).len());
    // Windows opens a device for these names, with any extension.
    let stem = clean.split('.').next().unwrap_or_default().trim_end();
    let upper = stem.to_uppercase();
    let port = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
        .is_some_and(|rest| {
            let mut chars = rest.chars();
            chars.next().is_some_and(|ch| "123456789¹²³".contains(ch)) && chars.next().is_none()
        });
    if clean.is_empty() || port || matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        clean.insert(0, '_');
    }
    clean
}

/// Size and time of a phone file, as the phone announced them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Version {
    bytes: u64,
    mtime_unix_ms: u64,
}

impl Version {
    /// False for a phone that does not send them.
    fn known(self) -> bool {
        self.bytes > 0 || self.mtime_unix_ms > 0
    }
}

/// One chunk of a phone file.
struct Piece {
    data: Vec<u8>,
    last: bool,
    version: Version,
}

/// What the phone has to send.
enum Source<'a> {
    File(&'a str),
    Photo(i64),
}

impl Source<'_> {
    fn key(&self) -> String {
        match self {
            Self::File(path) => format!("file:{path}"),
            Self::Photo(media_id) => format!("photo:{media_id}"),
        }
    }

    fn limit(&self) -> u64 {
        match self {
            Self::File(_) => u64::MAX,
            Self::Photo(_) => MAX_PHOTO_BYTES,
        }
    }

    fn too_large(&self) -> String {
        match self {
            Self::File(_) => "The file is too large to copy.",
            Self::Photo(_) => "This photo is too large to copy.",
        }
        .to_owned()
    }

    fn stopped(&self) -> String {
        match self {
            Self::File(_) => "The phone stopped sending the file.",
            Self::Photo(_) => "The phone stopped sending the photo.",
        }
        .to_owned()
    }

    async fn read(
        &self,
        active: &ActiveSession,
        transfer_id: &str,
        offset: u64,
    ) -> Result<Piece, String> {
        let transfer_id = transfer_id.to_owned();
        let max_bytes = FILE_CHUNK as u32;
        let body = match self {
            Self::File(path) => {
                envelope::Body::FileChunkRequest(core_proto::FileChunkRequest {
                    transfer_id,
                    path: (*path).to_owned(),
                    offset,
                    max_bytes,
                })
            }
            Self::Photo(media_id) => {
                envelope::Body::MediaChunkRequest(core_proto::MediaChunkRequest {
                    transfer_id,
                    media_id: *media_id,
                    offset,
                    max_bytes,
                })
            }
        };
        let response = active
            .session
            .control
            .request(Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(body),
            })
            .await
            .map_err(|err| err.to_string())?;
        if let Some(message) = reply_error(&response) {
            return Err(message);
        }
        match response.body {
            Some(envelope::Body::FileChunk(chunk)) => Ok(Piece {
                data: chunk.data,
                last: chunk.last,
                version: Version {
                    bytes: chunk.total_bytes,
                    mtime_unix_ms: chunk.mtime_unix_ms,
                },
            }),
            Some(envelope::Body::MediaChunk(chunk)) => Ok(Piece {
                data: chunk.data,
                last: chunk.last,
                version: Version {
                    bytes: chunk.total_bytes,
                    mtime_unix_ms: chunk.mtime_unix_ms,
                },
            }),
            _ => Err("phone sent an unexpected reply".to_owned()),
        }
    }
}

/// Desktop path that receives one phone file.
fn local_target(save_to: &str, name: &str) -> Result<PathBuf, String> {
    if save_to.trim().is_empty() {
        return Ok(download_dir()?.join(name));
    }
    let target = PathBuf::from(save_to);
    if target.is_dir() {
        return Ok(target.join(name));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
    }
    Ok(target)
}

/// Folder shown in the transfer list where a file will land.
fn destination_folder(save_to: &str) -> String {
    if save_to.trim().is_empty() {
        return download_dir()
            .map(|dir| dir.display().to_string())
            .unwrap_or_default();
    }
    let path = std::path::Path::new(save_to);
    if path.is_dir() {
        return save_to.to_owned();
    }
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.display().to_string())
        .unwrap_or_else(|| save_to.to_owned())
}

/// One file on its way from the phone.
///
/// Bytes go to a hidden `.part` file in the target folder. Only a complete
/// transfer gets the real name. A failed transfer keeps the part so the next
/// try continues from the bytes already saved; a cancelled one removes it.
struct IncomingFile {
    file: Option<std::fs::File>,
    part: PathBuf,
    target: PathBuf,
    /// The user picked this exact path in the save dialog, which already asked
    /// about replacing a file.
    replace: bool,
    /// Bytes already in the part file before this attempt.
    existing: u64,
    /// Keep the part file when this value is dropped.
    keep: bool,
}

impl IncomingFile {
    fn create(
        save_to: &str,
        name: &str,
        source: &str,
        version: Version,
    ) -> Result<Self, String> {
        let target = local_target(save_to, name)?;
        let replace = !save_to.trim().is_empty() && !std::path::Path::new(save_to).is_dir();
        let key = part_key(&target, source);
        let part = target.with_file_name(format!(
            ".linkforge-{key}-{:x}-{:x}.part",
            version.bytes, version.mtime_unix_ms
        ));
        remove_other_parts(&part, &format!(".linkforge-{key}-"));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(!version.known())
            .open(&part)
            .map_err(|err| format!("cannot open {}: {err}", part.display()))?;
        let existing = file
            .metadata()
            .map_err(|err| format!("cannot read {}: {err}", part.display()))?
            .len();
        file.seek(SeekFrom::End(0))
            .map_err(|err| format!("cannot seek {}: {err}", part.display()))?;
        Ok(Self {
            file: Some(file),
            part,
            target,
            replace,
            existing,
            keep: false,
        })
    }

    fn existing(&self) -> u64 {
        self.existing
    }

    /// Forget the bytes of the last attempt.
    fn restart(&mut self) -> Result<(), String> {
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| "the file is already closed".to_owned())?;
        file.set_len(0)
            .and_then(|()| file.seek(SeekFrom::Start(0)))
            .map_err(|err| format!("cannot write {}: {err}", self.target.display()))?;
        self.existing = 0;
        Ok(())
    }

    /// Keep the part file when this attempt fails, so a retry can resume.
    fn keep(&mut self) {
        self.keep = true;
    }

    fn write(&mut self, data: &[u8]) -> Result<(), String> {
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| "the file is already closed".to_owned())?;
        file.write_all(data)
            .map_err(|err| format!("cannot write {}: {err}", self.target.display()))
    }

    /// Give the file its real name and return the path.
    ///
    /// All bytes are here, so the part stays when only this step fails, for
    /// example because another program holds the target open.
    fn finish(mut self) -> Result<PathBuf, String> {
        self.keep = true;
        if let Some(mut file) = self.file.take() {
            file.flush().map_err(|err| err.to_string())?;
        }
        let target = if self.replace {
            self.target.clone()
        } else {
            reserve_free_name(&self.target)?
        };
        if let Err(err) = std::fs::rename(&self.part, &target) {
            if !self.replace {
                // Remove the empty file that reserved the name.
                let _ = std::fs::remove_file(&target);
            }
            return Err(format!("cannot save {}: {err}", target.display()));
        }
        Ok(target)
    }
}

impl Drop for IncomingFile {
    fn drop(&mut self) {
        // Windows cannot remove an open file. After `finish` the part is gone
        // and the removal does nothing.
        drop(self.file.take());
        if !self.keep {
            let _ = std::fs::remove_file(&self.part);
        }
    }
}

/// Remove the parts of other versions of the same file: nobody will use them.
fn remove_other_parts(part: &std::path::Path, prefix: &str) {
    let Some(entries) = part.parent().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let other = Some(name.as_os_str()) != part.file_name();
        if other && name.to_string_lossy().starts_with(prefix) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Stable part-file name for one source file and one target path.
fn part_key(target: &std::path::Path, source: &str) -> String {
    let text = format!("{}\n{source}", target.display());
    core_crypto::blake3_hex(text.as_bytes())
        .chars()
        .take(16)
        .collect()
}

/// Create an empty file at `target`, or at `name (1).ext` and so on when the
/// name is taken.
fn reserve_free_name(target: &std::path::Path) -> Result<PathBuf, String> {
    let stem = target
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let extension = target
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    for number in 0..10_000u32 {
        let candidate = if number == 0 {
            target.to_path_buf()
        } else {
            target.with_file_name(format!("{stem} ({number}){extension}"))
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Ok(candidate),
            // Windows reports a folder with this name as "access denied".
            Err(_) if candidate.exists() => {}
            Err(err) => return Err(format!("cannot create {}: {err}", candidate.display())),
        }
    }
    Err(format!("too many files are named {}", target.display()))
}

/// Desktop folder that receives phone files.
fn download_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or_else(|| "Cannot find the user folder.".to_owned())?;
    let dir = PathBuf::from(home).join("Downloads").join("LinkForge");
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
    Ok(dir)
}

/// Convert one phone snapshot into the list the window reads.
fn notification_views(snapshot: core_proto::NotificationSnapshot) -> Vec<NotificationView> {
    snapshot
        .active
        .into_iter()
        .filter_map(|posted| {
            let item = posted.notification?;
            Some(NotificationView {
                key: item.key,
                package: item.package_name.clone(),
                app: if item.app_label.is_empty() {
                    item.package_name
                } else {
                    item.app_label
                },
                title: item.title.chars().take(MAX_NOTIFICATION_CHARS).collect(),
                text: item.text.chars().take(MAX_NOTIFICATION_CHARS).collect(),
                posted_at_unix_ms: item.posted_at_unix_ms,
                ongoing: item.is_ongoing,
                reply_action_index: item
                    .actions
                    .iter()
                    .find(|action| action.is_reply)
                    .map_or(-1, |action| {
                        i32::try_from(action.action_index).unwrap_or(-1)
                    }),
            })
        })
        .take(MAX_NOTIFICATIONS)
        .collect()
}

/// Move notifications that left the phone into the history, newest first.
fn push_history(
    history: &mut Vec<NotificationView>,
    previous: &[NotificationView],
    current: &[NotificationView],
) {
    // A notification that is active again is no longer history.
    history.retain(|view| !current.iter().any(|active| active.key == view.key));
    for gone in previous.iter().rev() {
        if current.iter().any(|view| view.key == gone.key) {
            continue;
        }
        history.retain(|view| view.key != gone.key);
        history.insert(0, gone.clone());
    }
    history.truncate(MAX_HISTORY);
}

/// Ask the phone for its conversation list.
fn conversation_request(limit: usize) -> Envelope {
    Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::ConversationListRequest(
            core_proto::ConversationListRequest {
                limit: u32::try_from(limit).unwrap_or(u32::MAX),
                page_token: String::new(),
                query: String::new(),
            },
        )),
    }
}

/// Ask the phone for the newest messages of one conversation.
fn thread_request(thread_id: i64) -> Envelope {
    Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::ThreadRequest(core_proto::ThreadRequest {
            thread_id,
            page_size: 50,
            page_token: String::new(),
        })),
    }
}

/// Idempotency key for one SMS send.
fn client_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}")
}

/// Convert one phone list into rows for the Messages panel.
fn conversation_views(list: core_proto::ConversationListResponse) -> Vec<ConversationView> {
    let mut views = list
        .conversations
        .into_iter()
        .map(|item| ConversationView {
            thread_id: item.thread_id,
            address: item.address,
            display_name: item.display_name,
            snippet: item.snippet.chars().take(MAX_NOTIFICATION_CHARS).collect(),
            last_message_unix_ms: item.last_message_unix_ms,
            unread_count: item.unread_count,
        })
        .collect::<Vec<_>>();
    views.sort_by_key(|view| std::cmp::Reverse(view.last_message_unix_ms));
    views.truncate(MAX_CONVERSATIONS);
    views
}

/// Convert one photo page into rows for the Photos panel.
fn photo_views(page: core_proto::MediaPageResponse) -> (Vec<PhotoView>, String) {
    let views = page
        .items
        .into_iter()
        .take(MAX_PHOTOS)
        .map(|item| PhotoView {
            media_id: item.media_id,
            display_name: item.display_name,
            mime: item.mime,
            width: item.width,
            height: item.height,
            size_bytes: item.size_bytes,
            date_taken_unix_ms: item.date_taken_unix_ms,
            bucket_name: item.bucket_name,
        })
        .collect();
    (views, page.next_page_token)
}

/// Convert one thread page into the rows the panel shows, oldest first.
fn sms_views(thread: core_proto::ThreadResponse) -> Vec<SmsView> {
    let incoming = core_proto::MessageDirection::Incoming as i32;
    let mut views = thread
        .messages
        .into_iter()
        .map(|item| SmsView {
            message_id: item.message_id,
            thread_id: item.thread_id,
            address: item.address,
            incoming: item.direction == incoming,
            body: item.body.chars().take(MAX_SMS_CHARS).collect(),
            timestamp_unix_ms: item.timestamp_unix_ms,
        })
        .collect::<Vec<_>>();
    views.sort_by_key(|view| view.timestamp_unix_ms);
    if views.len() > MAX_THREAD_VIEWS {
        views.drain(..views.len() - MAX_THREAD_VIEWS);
    }
    views
}

fn tier_name(tier: core_proto::Tier) -> String {
    match tier {
        core_proto::Tier::Pro => "pro",
        core_proto::Tier::Base | core_proto::Tier::Degraded => "base",
        core_proto::Tier::Unspecified => "unknown",
    }
    .to_owned()
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

fn device_name() -> String {
    std::env::var("LINKFORGE_DEVICE_NAME")
        .ok()
        .filter(|name| !name.trim().is_empty())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .map(|name| name.trim().chars().take(64).collect())
        .unwrap_or_else(|| "LinkForge Desktop".to_owned())
}

/// How often the daemon looks for a new LAN address.
const LAN_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(10);

/// Phone folder for files dropped on the mirror window.
const DROP_FOLDER: &str = "/storage/emulated/0/Download";

/// Copies files dropped on the mirror window to the phone, one at a time.
struct DropUploader {
    daemon: std::sync::Weak<Daemon>,
    runtime: tokio::runtime::Handle,
    notice: Arc<video_player::WindowNotice>,
}

impl video_player::DropSink for DropUploader {
    fn dropped(&self, files: Vec<PathBuf>) {
        let daemon = self.daemon.clone();
        let notice = Arc::clone(&self.notice);
        self.runtime.spawn(async move {
            let total = files.len();
            let mut queued = 0usize;
            let mut failure = None;
            for path in files {
                let Some(daemon) = daemon.upgrade() else {
                    return;
                };
                let local = path.to_string_lossy().into_owned();
                match daemon.enqueue_upload(local, DROP_FOLDER.to_owned()).await {
                    Ok(_) => queued += 1,
                    Err(err) => failure = Some(err),
                }
            }
            notice.set(Some(notices::queued(
                Language::current(),
                queued,
                total,
                failure.as_deref(),
            )));
            tokio::time::sleep(std::time::Duration::from_secs(8)).await;
            notice.set(None);
        });
    }
}

fn detect_lan_ip() -> Option<IpAddr> {
    let socket = std::net::UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], 0))).ok()?;
    // Connecting a UDP socket does not send a packet; it only selects a route.
    socket.connect(SocketAddr::from(([8, 8, 8, 8], 80))).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        None
    } else {
        Some(ip)
    }
}

#[cfg(windows)]
fn trim_working_set() {
    use windows::Win32::System::Memory::{
        SetProcessWorkingSetSizeEx, SETPROCESSWORKINGSETSIZEEX_FLAGS,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    // SAFETY: `GetCurrentProcess` returns a pseudo-handle that is always valid
    // for this process. `usize::MAX` is the documented `(SIZE_T)-1` value that
    // asks Windows to trim the working set; zero flags keep the default quota
    // behaviour. The call changes no memory content.
    unsafe {
        let _ = SetProcessWorkingSetSizeEx(
            GetCurrentProcess(),
            usize::MAX,
            usize::MAX,
            SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
        );
    }
}

#[cfg(not(windows))]
fn trim_working_set() {}

/// Trim the working set after the last window thread drops its GPU state.
fn schedule_trim() {
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        trim_working_set();
    });
}

fn base_capabilities() -> core_proto::DeviceCapabilities {
    let mut capabilities = core_proto::default_base_capabilities();
    // Only the Windows build can capture its screen and send input.
    if pcscreen::is_supported() {
        capabilities.mask |= core_proto::Capability::PcRemote as u64;
        capabilities
            .capabilities
            .push(core_proto::Capability::PcRemote as i32);
    }
    // A stored shell token means this desktop can start Pro sessions over
    // USB. The phone shows "Pro Mode" only when the peer advertises it.
    if pro::load_token().is_some() {
        capabilities.mask |= core_proto::Capability::MirrorPro as u64;
        capabilities
            .capabilities
            .push(core_proto::Capability::MirrorPro as i32);
        capabilities.tier = core_proto::Tier::Pro as i32;
    }
    capabilities
}

#[cfg(test)]
mod session_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_snapshot_maps_to_views() {
        let snapshot = core_proto::NotificationSnapshot {
            active: vec![core_proto::NotificationPosted {
                notification: Some(core_proto::Notification {
                    key: "0|com.example|1|null|10".to_owned(),
                    package_name: "com.example".to_owned(),
                    app_label: "Example".to_owned(),
                    title: "Hello".to_owned(),
                    text: "Body text".to_owned(),
                    posted_at_unix_ms: 42,
                    is_ongoing: true,
                    ..Default::default()
                }),
                rank: 0,
            }],
            captured_at_unix_ms: 43,
        };
        let views = notification_views(snapshot);
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].app, "Example");
        assert_eq!(views[0].title, "Hello");
        assert_eq!(views[0].text, "Body text");
        assert_eq!(views[0].posted_at_unix_ms, 42);
        assert!(views[0].ongoing);
    }

    #[test]
    fn notification_without_app_label_falls_back_to_package() {
        let snapshot = core_proto::NotificationSnapshot {
            active: vec![core_proto::NotificationPosted {
                notification: Some(core_proto::Notification {
                    package_name: "com.example".to_owned(),
                    ..Default::default()
                }),
                rank: 0,
            }],
            captured_at_unix_ms: 0,
        };
        let views = notification_views(snapshot);
        assert_eq!(views[0].app, "com.example");
    }

    #[test]
    fn removed_notifications_move_to_history_newest_first() {
        let view = |key: &str| NotificationView {
            key: key.to_owned(),
            app: "Example".to_owned(),
            package: "com.example".to_owned(),
            title: key.to_owned(),
            text: String::new(),
            posted_at_unix_ms: 0,
            ongoing: false,
            reply_action_index: -1,
        };
        let previous = vec![view("a"), view("b"), view("c")];
        let current = vec![view("b")];
        let mut history = Vec::new();
        push_history(&mut history, &previous, &current);
        let keys = history
            .iter()
            .map(|view| view.key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(keys, ["a", "c"]);
    }

    #[test]
    fn a_restored_notification_leaves_history() {
        let view = |key: &str| NotificationView {
            key: key.to_owned(),
            app: "Example".to_owned(),
            package: "com.example".to_owned(),
            title: key.to_owned(),
            text: String::new(),
            posted_at_unix_ms: 0,
            ongoing: false,
            reply_action_index: -1,
        };
        let mut history = vec![view("a")];
        push_history(&mut history, &[], &[view("a")]);
        assert!(history.is_empty());
    }

    #[test]
    fn history_drops_a_removed_key_it_already_kept() {
        let view = |key: &str| NotificationView {
            key: key.to_owned(),
            app: "Example".to_owned(),
            package: "com.example".to_owned(),
            title: key.to_owned(),
            text: String::new(),
            posted_at_unix_ms: 0,
            ongoing: false,
            reply_action_index: -1,
        };
        let mut history = vec![view("a")];
        push_history(&mut history, &[view("a")], &[]);
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].key, "a");
    }

    #[test]
    fn conversations_map_to_rows_newest_first() {
        let list = core_proto::ConversationListResponse {
            conversations: vec![
                core_proto::Conversation {
                    thread_id: 1,
                    address: "1000".to_owned(),
                    display_name: "Bank".to_owned(),
                    snippet: "older".to_owned(),
                    last_message_unix_ms: 10,
                    unread_count: 0,
                    ..Default::default()
                },
                core_proto::Conversation {
                    thread_id: 2,
                    address: "2000".to_owned(),
                    snippet: "newer".to_owned(),
                    last_message_unix_ms: 20,
                    unread_count: 3,
                    ..Default::default()
                },
            ],
            next_page_token: String::new(),
        };
        let views = conversation_views(list);
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].thread_id, 2);
        assert_eq!(views[0].address, "2000");
        assert_eq!(views[0].unread_count, 3);
        assert_eq!(views[1].thread_id, 1);
    }

    #[test]
    fn sms_thread_maps_oldest_first_and_marks_direction() {
        let message = |id: i64, at: u64, direction: core_proto::MessageDirection, body: &str| {
            core_proto::SmsMessage {
                message_id: id,
                thread_id: 7,
                address: "2000".to_owned(),
                direction: direction as i32,
                body: body.to_owned(),
                timestamp_unix_ms: at,
                ..Default::default()
            }
        };
        let thread = core_proto::ThreadResponse {
            thread_id: 7,
            messages: vec![
                message(2, 200, core_proto::MessageDirection::Outgoing, "later"),
                message(1, 100, core_proto::MessageDirection::Incoming, "first"),
            ],
            next_page_token: String::new(),
            has_more: false,
        };
        let views = sms_views(thread);
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].body, "first");
        assert!(views[0].incoming);
        assert!(!views[1].incoming);
        assert_eq!(views[1].body, "later");
    }

    #[test]
    fn photo_page_maps_to_rows_and_keeps_the_next_token() {
        let page = core_proto::MediaPageResponse {
            items: vec![core_proto::MediaItem {
                media_id: 300,
                kind: core_proto::MediaKind::Photo as i32,
                bucket_name: "Pictures".to_owned(),
                display_name: "a.png".to_owned(),
                mime: "image/png".to_owned(),
                width: 1080,
                height: 2400,
                size_bytes: 42,
                date_taken_unix_ms: 5,
                ..Default::default()
            }],
            next_page_token: "299".to_owned(),
            total_estimate: 0,
        };
        let (views, next) = photo_views(page);
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].media_id, 300);
        assert_eq!(views[0].bucket_name, "Pictures");
        assert_eq!(views[0].width, 1080);
        assert_eq!(next, "299");
    }

    #[test]
    fn a_chosen_save_path_is_kept_or_joined_to_a_folder() {
        let dir = std::env::temp_dir().join("linkforge-save-target-test");
        std::fs::create_dir_all(&dir).unwrap();
        let chosen = dir.join("chosen.txt");
        assert_eq!(
            local_target(&chosen.display().to_string(), "a.txt").unwrap(),
            chosen
        );
        assert_eq!(
            local_target(&dir.display().to_string(), "a.txt").unwrap(),
            dir.join("a.txt")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    const VERSION: Version = Version {
        bytes: 12,
        mtime_unix_ms: 1,
    };

    #[test]
    fn phone_names_become_valid_windows_names() {
        for (name, expected) in [
            ("Photo 1.jpg", "Photo 1.jpg"),
            ("Report?.pdf", "Report_.pdf"),
            ("Recording 12:30.m4a", "Recording 12_30.m4a"),
            ("C:tool.exe", "C_tool.exe"),
            ("a\u{7}b\\c", "a_b_c"),
            ("ends with dots...", "ends with dots"),
            ("???", "___"),
            ("...", "_"),
            ("con.txt", "_con.txt"),
            ("NUL", "_NUL"),
            ("com1.log", "_com1.log"),
            ("LPT².txt", "_LPT².txt"),
            ("com10.log", "com10.log"),
            ("console.txt", "console.txt"),
        ] {
            assert_eq!(windows_name(name), expected, "{name}");
        }
    }

    #[test]
    fn a_part_of_another_version_is_not_reused() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().display().to_string();
        let mut old = IncomingFile::create(&folder, "a.db", "file:/a.db", VERSION).unwrap();
        old.write(b"old").unwrap();
        old.keep();
        drop(old);
        let newer = Version {
            mtime_unix_ms: 2,
            ..VERSION
        };
        let file = IncomingFile::create(&folder, "a.db", "file:/a.db", newer).unwrap();
        assert_eq!(file.existing(), 0);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_complete_part_survives_a_target_that_cannot_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = dir.path().join("a.txt");
        let path = chosen.display().to_string();
        let mut file = IncomingFile::create(&path, "a.txt", "file:/a.txt", VERSION).unwrap();
        file.write(b"complete").unwrap();
        // A folder that appears under the chosen name makes the rename fail.
        std::fs::create_dir(&chosen).unwrap();
        std::fs::write(chosen.join("x"), b"x").unwrap();
        assert!(file.finish().is_err());
        std::fs::remove_dir_all(&chosen).unwrap();
        let again = IncomingFile::create(&path, "a.txt", "file:/a.txt", VERSION).unwrap();
        assert_eq!(again.existing(), 8);
        assert_eq!(again.finish().unwrap(), chosen);
    }

    #[test]
    fn a_second_file_with_the_same_name_keeps_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().display().to_string();
        std::fs::write(dir.path().join("a.jpg"), b"old").unwrap();

        let mut file = IncomingFile::create(&folder, "a.jpg", "file:/phone/a.jpg", VERSION).unwrap();
        file.write(b"new").unwrap();
        let saved = file.finish().unwrap();

        assert_eq!(saved, dir.path().join("a (1).jpg"));
        assert_eq!(std::fs::read(saved).unwrap(), b"new");
        assert_eq!(std::fs::read(dir.path().join("a.jpg")).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_failed_transfer_leaves_the_chosen_file_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = dir.path().join("a.txt");
        std::fs::write(&chosen, b"old").unwrap();
        let path = chosen.display().to_string();

        let mut failed = IncomingFile::create(&path, "a.txt", "file:/phone/a.txt", VERSION).unwrap();
        failed.write(b"half").unwrap();
        drop(failed);
        assert_eq!(std::fs::read(&chosen).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        let mut complete = IncomingFile::create(&path, "a.txt", "file:/phone/a.txt", VERSION).unwrap();
        complete.write(b"new").unwrap();
        assert_eq!(complete.finish().unwrap(), chosen);
        assert_eq!(std::fs::read(&chosen).unwrap(), b"new");
    }

    #[test]
    fn a_kept_part_file_resumes_from_its_size() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().display().to_string();
        let source = "file:/phone/big.bin";

        let mut first = IncomingFile::create(&folder, "big.bin", source, VERSION).unwrap();
        assert_eq!(first.existing(), 0);
        first.write(b"first-").unwrap();
        first.keep();
        drop(first);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        let mut second = IncomingFile::create(&folder, "big.bin", source, VERSION).unwrap();
        assert_eq!(second.existing(), 6);
        second.write(b"second").unwrap();
        let saved = second.finish().unwrap();
        assert_eq!(std::fs::read(saved).unwrap(), b"first-second");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn an_unknown_phone_needs_the_pairing_secret() {
        let peer = Fingerprint::of_cert_der(b"phone");
        assert!(handshake_options(peer, false, None).is_none());

        let pairing = handshake_options(peer, false, Some(PairSecret::generate())).unwrap();
        assert!(pairing.secret.is_some());
        assert_eq!(pairing.expected_peer, Some(peer));

        let pinned = handshake_options(peer, true, Some(PairSecret::generate())).unwrap();
        assert!(pinned.secret.is_none());
        assert_eq!(pinned.expected_peer, Some(peer));
    }

    #[test]
    fn parses_commands() {
        assert_eq!(parse_args(Vec::new()).unwrap().command, Command::Run);
        assert_eq!(
            parse_args(["pair".to_owned()]).unwrap().command,
            Command::Pair
        );
        assert_eq!(
            parse_args(["status".to_owned()]).unwrap().command,
            Command::Status
        );
        assert_eq!(
            parse_args(["--version".to_owned()]).unwrap().command,
            Command::Version
        );
        assert!(parse_args(["nope".to_owned()]).is_err());
    }

    #[test]
    fn parses_enable_pro_with_a_dex_path() {
        let args = parse_args([
            "enable-pro".to_owned(),
            "--dex".to_owned(),
            "shell.dex".to_owned(),
        ])
        .unwrap();
        assert_eq!(args.command, Command::EnablePro);
        assert_eq!(args.dex, Some(std::path::PathBuf::from("shell.dex")));
        assert_eq!(parse_args(["enable-pro".to_owned()]).unwrap().dex, None);
    }

    #[test]
    fn device_name_is_bounded() {
        std::env::set_var("LINKFORGE_DEVICE_NAME", "x".repeat(100));
        assert_eq!(device_name().chars().count(), 64);
        std::env::remove_var("LINKFORGE_DEVICE_NAME");
    }

    #[test]
    fn ipc_request_round_trips_as_tagged_json() {
        let json = serde_json::to_string(&ipc::Request::StartPairing).unwrap();
        assert_eq!(json, r#"{"cmd":"start_pairing"}"#);
        let request: ipc::Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(request, ipc::Request::StartPairing));
    }
}
