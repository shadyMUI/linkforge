//! A phone that reconnects takes over the shared state. These tests run a real
//! daemon and real QUIC phones on the loopback interface.

use super::*;
use core_crypto::verifier::PinnedServerVerifier;
use core_net::endpoint::client_endpoint;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(10);

struct Phone {
    profile: Arc<PeerProfile>,
    endpoint: quinn::Endpoint,
    desktop: Fingerprint,
    address: SocketAddr,
}

impl Phone {
    fn new(daemon: &Daemon) -> Self {
        let identity = DeviceIdentity::generate("Phone").unwrap();
        let desktop = daemon.profile.identity.fingerprint();
        let endpoint = client_endpoint(
            &identity,
            Arc::new(PinnedServerVerifier::new(desktop)),
            "127.0.0.1:0".parse().unwrap(),
        )
        .unwrap();
        Self {
            profile: Arc::new(PeerProfile::new(
                identity,
                "Phone",
                core_proto::DeviceKind::Android,
                35,
                APP_VERSION,
                core_proto::default_base_capabilities(),
            )),
            endpoint,
            desktop,
            address: SocketAddr::from(([127, 0, 0, 1], daemon.port)),
        }
    }

    async fn connect(&self, options: HandshakeOptions) -> Session {
        Session::connect(
            &self.endpoint,
            self.address,
            Arc::clone(&self.profile),
            options,
        )
        .await
        .unwrap()
    }

    async fn reconnect(&self) -> Session {
        self.connect(HandshakeOptions::pinned(self.desktop)).await
    }
}

/// A daemon that listens on loopback only, without mDNS, IPC or the keyring,
/// and one phone that has just been paired.
async fn paired() -> (tempfile::TempDir, Arc<Daemon>, Phone, Session) {
    let state = tempfile::tempdir().unwrap();
    let store = Store::at(state.path().to_path_buf()).unwrap();
    let daemon = Daemon::build(store, "127.0.0.1:0".parse().unwrap()).unwrap();
    // The tests must not push the clipboard of this computer anywhere.
    daemon.clipboard_enabled.store(false, Ordering::Relaxed);
    tokio::spawn(Arc::clone(&daemon).accept_loop());

    let secret = PairSecret::generate();
    *daemon.pairing.lock().await = Some(PairingState {
        secret: secret.clone(),
        uri: String::new(),
        qr: projection::qr_matrix("test").unwrap(),
        expires_at: Instant::now() + QR_TTL,
    });
    daemon.verifier.set_pairing_open(true);
    let phone = Phone::new(&daemon);
    let session = phone
        .connect(HandshakeOptions::pairing(phone.desktop, secret))
        .await;
    (state, daemon, phone, session)
}

async fn until<T>(mut check: impl AsyncFnMut() -> Option<T>) -> T {
    tokio::time::timeout(WAIT, async {
        loop {
            if let Some(value) = check().await {
                return value;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the daemon did not get there in time")
}

async fn owner(daemon: &Daemon, other_than: Option<&Arc<ActiveSession>>) -> Arc<ActiveSession> {
    until(async || {
        daemon
            .session
            .lock()
            .await
            .clone()
            .filter(|active| other_than.is_none_or(|old| !Arc::ptr_eq(active, old)))
    })
    .await
}

fn view(key: &str) -> NotificationView {
    NotificationView {
        key: key.to_owned(),
        package: "com.example".to_owned(),
        app: "Example".to_owned(),
        title: key.to_owned(),
        text: String::new(),
        posted_at_unix_ms: 1,
        ongoing: false,
        reply_action_index: -1,
    }
}

fn snapshot_event(key: &str) -> Envelope {
    Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::NotificationSnapshot(
            core_proto::NotificationSnapshot {
                active: vec![core_proto::NotificationPosted {
                    notification: Some(core_proto::Notification {
                        key: key.to_owned(),
                        package_name: "com.example".to_owned(),
                        ..Default::default()
                    }),
                    rank: 0,
                }],
                captured_at_unix_ms: 0,
            },
        )),
    }
}

async fn shown_keys(daemon: &Daemon) -> Vec<String> {
    let views = daemon.notifications.read().await;
    views.iter().map(|view| view.key.clone()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_that_already_started_ends_before_the_new_session_begins() {
    let (_state, daemon, phone, first) = paired().await;
    let phone = Arc::new(phone);
    let old = owner(&daemon, None).await;
    first.control.send(snapshot_event("first")).await.unwrap();
    until(async || (shown_keys(&daemon).await == ["first"]).then_some(())).await;

    // Stop the old handler where the race was: after its ownership check and
    // before its write.
    let guard = daemon.own_state(&old).await.unwrap();
    let reconnect = tokio::spawn({
        let phone = Arc::clone(&phone);
        async move { phone.reconnect().await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        shown_keys(&daemon).await,
        ["first"],
        "the new session must wait for the write"
    );
    daemon.notifications.write().await.push(view("late"));
    *daemon.thread_id.write().await = Some(7);
    drop(guard);

    let new = owner(&daemon, Some(&old)).await;
    assert_eq!(new.peer_fingerprint, old.peer_fingerprint);
    let second = tokio::time::timeout(WAIT, reconnect)
        .await
        .unwrap()
        .unwrap();
    // `own_state` waits for the installation to end.
    drop(daemon.own_state(&new).await.unwrap());
    assert!(shown_keys(&daemon).await.is_empty());
    assert_eq!(*daemon.thread_id.read().await, None);

    second.control.send(snapshot_event("second")).await.unwrap();
    until(async || (shown_keys(&daemon).await == ["second"]).then_some(())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replaced_session_can_neither_write_nor_clean_up() {
    let (_state, daemon, phone, _first) = paired().await;
    let old = owner(&daemon, None).await;
    let second = phone.reconnect().await;
    let new = owner(&daemon, Some(&old)).await;
    second.control.send(snapshot_event("second")).await.unwrap();
    until(async || (shown_keys(&daemon).await == ["second"]).then_some(())).await;

    assert!(!daemon.commit_notifications(&old, vec![view("stale")]).await);
    assert!(daemon
        .set_files_error(&old, "stale".to_owned())
        .await
        .is_err());
    daemon.finish_session(&old).await;
    assert_eq!(shown_keys(&daemon).await, ["second"]);
    assert_eq!(*daemon.files_error.read().await, None);
    assert!(daemon.is_current_session(&new).await);

    daemon.finish_session(&new).await;
    assert!(shown_keys(&daemon).await.is_empty());
    assert!(daemon.session.lock().await.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disconnect_drops_answers_that_arrive_late() {
    let (_state, daemon, _phone, _first) = paired().await;
    let old = owner(&daemon, None).await;
    daemon.disconnect("test").await;
    assert!(!daemon.commit_notifications(&old, vec![view("late")]).await);
    assert!(shown_keys(&daemon).await.is_empty());
}

/// Answers file requests like the phone does, with whatever `file` holds, and
/// stops for good after `chunks` answers.
fn serve_file(session: Session, file: (Vec<u8>, u64), chunks: usize) -> tokio::task::JoinHandle<Session> {
    let mut events = session.control.subscribe();
    tokio::spawn(async move {
        let (data, mtime_unix_ms) = file;
        for _ in 0..chunks {
            let (msg_id, request) = loop {
                let Ok(event) = events.recv().await else {
                    return session;
                };
                if let Some(envelope::Body::FileChunkRequest(request)) = event.body {
                    break (event.msg_id, request);
                }
            };
            let start = (request.offset as usize).min(data.len());
            let end = (start + request.max_bytes as usize).min(data.len());
            let reply = Envelope {
                msg_id: 0,
                reply_to: msg_id,
                status: None,
                body: Some(envelope::Body::FileChunk(core_proto::FileChunk {
                    offset: request.offset,
                    data: data[start..end].to_vec(),
                    last: end == data.len(),
                    total_bytes: data.len() as u64,
                    mtime_unix_ms,
                    ..Default::default()
                })),
            };
            session.control.send(reply).await.unwrap();
        }
        session
    })
}

async fn download(daemon: &Daemon, save_to: &str) -> Result<Vec<u64>, String> {
    let steps = std::sync::Mutex::new(Vec::new());
    let progress = |done: u64| steps.lock().unwrap().push(done);
    let cancel = AtomicBool::new(false);
    let path = daemon
        .download_file("/phone/a.db", save_to, &progress, &cancel)
        .await?;
    assert_eq!(path, save_to);
    Ok(steps.into_inner().unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_download_resumes_only_the_same_version_of_the_file() {
    let (_state, daemon, phone, first) = paired().await;
    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().join("a.db").display().to_string();
    let chunk = FILE_CHUNK as u64;
    let monday = vec![1u8; 4 * FILE_CHUNK + 10];
    let tuesday = vec![2u8; 3 * FILE_CHUNK];

    // The phone goes away after two chunks.
    let old = owner(&daemon, None).await;
    let served = serve_file(first, (monday.clone(), 1), 2);
    let (result, ()) = tokio::join!(download(&daemon, &target), async {
        let session = served.await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        session.close("gone").await;
    });
    assert!(result.is_err());

    // The same version continues after the two chunks that are already here.
    let second = phone.reconnect().await;
    let new = owner(&daemon, Some(&old)).await;
    let served = serve_file(second, (monday.clone(), 1), 4);
    let steps = download(&daemon, &target).await.unwrap();
    assert_eq!(steps[0], 2 * chunk);
    assert_eq!(std::fs::read(&target).unwrap(), monday);
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);

    // It stops again, and now the phone rewrites the file before the retry.
    let session = served.await.unwrap();
    let served = serve_file(session, (monday, 1), 2);
    let (result, ()) = tokio::join!(download(&daemon, &target), async {
        let session = served.await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        session.close("gone").await;
    });
    assert!(result.is_err());
    let third = phone.reconnect().await;
    owner(&daemon, Some(&new)).await;
    let served = serve_file(third, (tuesday.clone(), 2), 3);
    let steps = download(&daemon, &target).await.unwrap();
    assert_eq!(steps[0], chunk, "the copy must start again");
    assert_eq!(std::fs::read(&target).unwrap(), tuesday);
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);

    // A file that changes in the middle of a copy is refused.
    let session = served.await.unwrap();
    let served = serve_file(session, (tuesday.clone(), 2), 1);
    let (result, _session) = tokio::join!(download(&daemon, &target), async {
        let session = served.await.unwrap();
        serve_file(session, (vec![3u8; 3 * FILE_CHUNK], 3), 1)
            .await
            .unwrap()
    });
    assert_eq!(result.unwrap_err(), CHANGED_ON_PHONE);
    assert_eq!(std::fs::read(&target).unwrap(), tuesday);
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
}
