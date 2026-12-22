//! End-to-end loopback tests: real QUIC, real TLS, real Ed25519 certificates.
//!
//! Each test starts a desktop endpoint on 127.0.0.1:0, connects a phone
//! endpoint to it, and exercises one part of the protocol.

// Tests are allowed to panic with unwrap/expect; library code is not.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use core_crypto::{DeviceIdentity, Fingerprint, PairSecret};
use core_net::endpoint::{client_endpoint, server_endpoint};
use core_net::file_channel::{accept_blob, accept_file, blob_id_from_root, FileSender};
use core_net::input_channel::{recv_input, send_input};
use core_net::session::{HandshakeOptions, PeerProfile, Session};
use core_net::video_channel::{VideoMessage, VideoReceiver, VideoSender};
use core_proto::dataplane::{input_flags, InputKind, InputPacket, Pointer, VideoCodec, VideoConfig};
use core_proto::{
    envelope, Capability, DeviceCapabilities, DeviceKind, Envelope, Ping, Tier,
};
use core_crypto::verifier::{
    CapturingClientVerifier, PinnedClientVerifier, PinnedServerVerifier,
};
use std::sync::Arc;
use std::time::Duration;

const CAPABILITIES: i32 = Capability::Notifications as i32;

fn capabilities() -> DeviceCapabilities {
    DeviceCapabilities {
        mask: Capability::Notifications as u64,
        tier: Tier::Base as i32,
        capabilities: vec![Capability::Notifications as i32],
        max_video_dimension: 1920,
        max_video_fps: 60,
        max_file_streams: 4,
        max_datagram_payload: 1200,
    }
}

fn desktop_profile(identity: DeviceIdentity) -> Arc<PeerProfile> {
    Arc::new(PeerProfile::new(
        identity,
        "Battlestation",
        DeviceKind::Desktop,
        0,
        "0.1.0",
        capabilities(),
    ))
}

fn phone_profile(identity: DeviceIdentity) -> Arc<PeerProfile> {
    Arc::new(PeerProfile::new(
        identity,
        "Pixel",
        DeviceKind::Android,
        35,
        "0.1.0",
        capabilities(),
    ))
}

struct Fixture {
    desktop: Arc<PeerProfile>,
    phone: Arc<PeerProfile>,
    desktop_endpoint: quinn::Endpoint,
    phone_endpoint: quinn::Endpoint,
    desktop_addr: std::net::SocketAddr,
    secret: PairSecret,
}

impl Fixture {
    fn new() -> Self {
        let desktop = desktop_profile(DeviceIdentity::generate("Desktop").unwrap());
        let phone = phone_profile(DeviceIdentity::generate("Phone").unwrap());
        let secret = PairSecret::generate();

        let server_verifier = Arc::new(CapturingClientVerifier::new(None));
        let desktop_endpoint =
            server_endpoint(&desktop.identity, server_verifier, "127.0.0.1:0".parse().unwrap())
                .unwrap();
        let desktop_addr = desktop_endpoint.local_addr().unwrap();

        let phone_verifier = Arc::new(PinnedServerVerifier::new(desktop.identity.fingerprint()));
        let phone_endpoint =
            client_endpoint(&phone.identity, phone_verifier, "127.0.0.1:0".parse().unwrap())
                .unwrap();

        Self {
            desktop,
            phone,
            desktop_endpoint,
            phone_endpoint,
            desktop_addr,
            secret,
        }
    }

    async fn pair(self) -> (Session, Session) {
        let server = tokio::spawn({
            let endpoint = self.desktop_endpoint.clone();
            let profile = Arc::clone(&self.desktop);
            let secret = self.secret.clone();
            async move {
                let incoming = endpoint.accept().await.expect("incoming connection");
                let connection = incoming.await.expect("handshake");
                Session::accept(
                    connection,
                    profile,
                    HandshakeOptions::pairing_unpinned(secret),
                )
                .await
                .expect("server session")
            }
        });

        let client = Session::connect(
            &self.phone_endpoint,
            self.desktop_addr,
            Arc::clone(&self.phone),
            HandshakeOptions::pairing(self.desktop.identity.fingerprint(), self.secret.clone()),
        )
        .await
        .expect("client session");

        (server.await.unwrap(), client)
    }
}

#[tokio::test]
async fn pc_screen_frames_cross_the_loopback() {
    use core_net::pc_channel::{PcFrame, PcScreenReceiver, PcScreenSender, PcStreamMessage};

    let fixture = Fixture::new();
    let (server, client) = fixture.pair().await;
    let reader = tokio::spawn(async move {
        let mut receiver = PcScreenReceiver::accept(&client.connection, 2).await.unwrap();
        let mut frames = Vec::new();
        let mut ended = false;
        while let Some(message) = receiver.next_message().await.unwrap() {
            match message {
                PcStreamMessage::Frame(frame) => frames.push(frame),
                PcStreamMessage::End { .. } => {
                    ended = true;
                    break;
                }
            }
        }
        (frames, ended)
    });
    // Two streams of earlier requests are still in the queue: one ended before
    // its first picture, the other did not.
    drop(PcScreenSender::open(&server.connection, 1).await.unwrap());
    let mut stale = PcScreenSender::open(&server.connection, 1).await.unwrap();
    let mut sender = PcScreenSender::open(&server.connection, 2).await.unwrap();
    let first = PcFrame {
        seq: 1,
        width: 1280,
        height: 720,
        jpeg: vec![0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9],
    };
    let second = PcFrame {
        seq: 2,
        width: 1280,
        height: 720,
        jpeg: vec![0xAB; 300_000],
    };
    stale
        .send_frame(&PcFrame {
            seq: 9,
            ..first.clone()
        })
        .await
        .unwrap();
    sender.send_frame(&first).await.unwrap();
    sender.send_frame(&second).await.unwrap();
    sender.finish().await.unwrap();
    let (frames, ended) = tokio::time::timeout(Duration::from_secs(10), reader)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(frames, vec![first, second]);
    assert!(ended);
}

#[tokio::test]
async fn pairing_handshake_exchanges_identities() {
    let fixture = Fixture::new();
    let desktop_fp = fixture.desktop.identity.fingerprint();
    let phone_fp = fixture.phone.identity.fingerprint();
    let (server, client) = fixture.pair().await;

    assert_eq!(client.peer.device_id, server.local.info.device_id);
    assert_eq!(server.peer.device_id, client.local.info.device_id);
    assert_eq!(client.peer.cert_fp_sha256, desktop_fp.to_hex());
    assert_eq!(server.peer.cert_fp_sha256, phone_fp.to_hex());
    assert_eq!(client.tier, Tier::Base);
    assert_eq!(client.session_id, server.session_id);
    assert_eq!(client.session_tag, server.session_tag);
    assert!(!client.session_id.is_empty());
}

#[tokio::test]
async fn wrong_pairing_secret_is_rejected() {
    let fixture = Fixture::new();
    let desktop_endpoint = fixture.desktop_endpoint.clone();
    let desktop = Arc::clone(&fixture.desktop);
    let good_secret = fixture.secret.clone();
    let bad_secret = PairSecret::generate();

    let server = tokio::spawn(async move {
        let incoming = desktop_endpoint.accept().await.expect("incoming connection");
        let connection = incoming.await.expect("handshake");
        Session::accept(
            connection,
            desktop,
            HandshakeOptions::pairing_unpinned(good_secret),
        )
        .await
    });

    let client = Session::connect(
        &fixture.phone_endpoint,
        fixture.desktop_addr,
        Arc::clone(&fixture.phone),
        HandshakeOptions::pairing(fixture.desktop.identity.fingerprint(), bad_secret),
    )
    .await;

    let server_result = server.await.unwrap();
    assert!(server_result.is_err(), "server must reject a wrong secret");
    assert!(client.is_err(), "client must not complete the handshake");
}

/// Send one hand-made `ClientHello`, the way a hostile client would. The caller
/// keeps the streams, so only the server's own checks can end the handshake.
async fn send_raw_hello(
    fixture: &Fixture,
    claimed_fingerprint: String,
) -> (quinn::Connection, quinn::SendStream, quinn::RecvStream) {
    let connection = fixture
        .phone_endpoint
        .connect(fixture.desktop_addr, core_net::endpoint::SERVER_NAME)
        .unwrap()
        .await
        .unwrap();
    let (mut send, recv) = connection.open_bi().await.unwrap();
    let mut device = fixture.phone.info.clone();
    device.cert_fp_sha256 = claimed_fingerprint;
    core_proto::control::write_envelope(
        &mut send,
        &Envelope {
            msg_id: 0,
            reply_to: 0,
            status: None,
            body: Some(envelope::Body::ClientHello(core_proto::ClientHello {
                version: core_proto::PROTOCOL_VERSION,
                device: Some(device),
                capabilities: Some(capabilities()),
                nonce: vec![7u8; 32],
                requested_tier_hint: String::new(),
            })),
        },
    )
    .await
    .unwrap();
    (connection, send, recv)
}

fn accept_once(
    fixture: &Fixture,
    options: HandshakeOptions,
) -> tokio::task::JoinHandle<Result<Session, core_net::NetError>> {
    let endpoint = fixture.desktop_endpoint.clone();
    let desktop = Arc::clone(&fixture.desktop);
    tokio::spawn(async move {
        let incoming = endpoint.accept().await.expect("incoming connection");
        let connection = incoming.await.expect("handshake");
        Session::accept(connection, desktop, options).await
    })
}

/// The pairing window can close between the TLS certificate check and the
/// application handshake. Without a pin or a secret nobody may get in.
#[tokio::test]
async fn server_rejects_a_peer_without_pin_or_secret() {
    let fixture = Fixture::new();
    let server = accept_once(&fixture, HandshakeOptions::default());
    let claimed = fixture.phone.identity.fingerprint().to_hex();
    let _client = send_raw_hello(&fixture, claimed).await;
    assert!(server.await.unwrap().is_err());
}

/// The hello message is only a claim; the TLS certificate is the identity.
#[tokio::test]
async fn server_rejects_a_fingerprint_that_is_not_the_tls_certificate() {
    let fixture = Fixture::new();
    let victim = Fingerprint::of_cert_der(b"the real phone");
    let server = accept_once(&fixture, HandshakeOptions::pinned(victim));
    let _client = send_raw_hello(&fixture, victim.to_hex()).await;
    assert!(server.await.unwrap().is_err());
}

#[tokio::test]
async fn wrong_server_fingerprint_is_rejected_at_tls() {
    let fixture = Fixture::new();
    let other_fingerprint = Fingerprint::of_cert_der(b"not the desktop");
    let bad_verifier = Arc::new(PinnedServerVerifier::new(other_fingerprint));
    let endpoint =
        client_endpoint(&fixture.phone.identity, bad_verifier, "127.0.0.1:0".parse().unwrap())
            .unwrap();

    let result = Session::connect(
        &endpoint,
        fixture.desktop_addr,
        Arc::clone(&fixture.phone),
        HandshakeOptions::pinned(fixture.desktop.identity.fingerprint()),
    )
    .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn pinned_reconnect_needs_no_secret() {
    let desktop = desktop_profile(DeviceIdentity::generate("Desktop").unwrap());
    let phone = phone_profile(DeviceIdentity::generate("Phone").unwrap());

    let server_verifier = Arc::new(PinnedClientVerifier::new(phone.identity.fingerprint()));
    let desktop_endpoint =
        server_endpoint(&desktop.identity, server_verifier, "127.0.0.1:0".parse().unwrap())
            .unwrap();
    let desktop_addr = desktop_endpoint.local_addr().unwrap();
    let phone_verifier = Arc::new(PinnedServerVerifier::new(desktop.identity.fingerprint()));
    let phone_endpoint =
        client_endpoint(&phone.identity, phone_verifier, "127.0.0.1:0".parse().unwrap()).unwrap();

    let server = tokio::spawn({
        let endpoint = desktop_endpoint.clone();
        let profile = Arc::clone(&desktop);
        let pinned = phone.identity.fingerprint();
        async move {
            let incoming = endpoint.accept().await.expect("incoming connection");
            let connection = incoming.await.expect("handshake");
            Session::accept(connection, profile, HandshakeOptions::pinned(pinned)).await
        }
    });

    let client = Session::connect(
        &phone_endpoint,
        desktop_addr,
        Arc::clone(&phone),
        HandshakeOptions::pinned(desktop.identity.fingerprint()),
    )
    .await
    .expect("pinned client session");
    let server = server.await.unwrap().expect("pinned server session");
    assert_eq!(client.session_id, server.session_id);
}

#[tokio::test]
async fn control_request_response() {
    let (server, client) = Fixture::new().pair().await;

    let mut events = server.control.subscribe();
    let control = server.control;
    let echo = tokio::spawn(async move {
        while let Ok(request) = events.recv().await {
            if let Some(envelope::Body::Ping(ping)) = request.body {
                let reply = Envelope {
                    msg_id: 0,
                    reply_to: request.msg_id,
                    status: None,
                    body: Some(envelope::Body::Pong(core_proto::Pong {
                        sent_at_unix_ms: ping.sent_at_unix_ms,
                        echoed_unix_ms: 42,
                    })),
                };
                control.send(reply).await.expect("send pong");
            }
        }
    });

    let response = client
        .control
        .request(Envelope {
            msg_id: 0,
            reply_to: 0,
            status: None,
            body: Some(envelope::Body::Ping(Ping {
                sent_at_unix_ms: 7,
            })),
        })
        .await
        .expect("pong");

    match response.body {
        Some(envelope::Body::Pong(pong)) => {
            assert_eq!(pong.sent_at_unix_ms, 7);
            assert_eq!(pong.echoed_unix_ms, 42);
        }
        other => panic!("unexpected reply: {other:?}"),
    }
    assert_ne!(response.reply_to, 0);
    echo.abort();
}

#[tokio::test]
async fn concurrent_file_transfers_verify_integrity() {
    let (server, client) = Fixture::new().pair().await;

    let first: Vec<u8> = (0..3 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    let second: Vec<u8> = (0..2 * 1024 * 1024u32).map(|i| (i % 199) as u8).collect();
    let first_expected = first.clone();
    let second_expected = second.clone();

    let sender = FileSender::new(client.connection.clone(), 0x1234_5678_9abc_def0);
    let accept = server.connection.clone();
    let receiver = tokio::spawn(async move {
        let (a, b) = tokio::join!(accept_file(&accept), accept_file(&accept));
        (a.expect("first file"), b.expect("second file"))
    });

    let (a, b) = tokio::join!(
        sender.send_file(0, "first.bin", &first),
        sender.send_file(1, "second.bin", &second)
    );
    let root_a = a.expect("send first");
    let root_b = b.expect("send second");
    let (received_a, received_b) = receiver.await.unwrap();

    let mut files = [received_a, received_b];
    files.sort_by_key(|file| file.file_index);

    assert_eq!(files[0].relative_path, "first.bin");
    assert_eq!(files[1].relative_path, "second.bin");
    assert_eq!(files[0].data, first_expected);
    assert_eq!(files[1].data, second_expected);
    assert!(files[0].integrity.matches(&root_a.root_hex));
    assert!(files[1].integrity.matches(&root_b.root_hex));
}

#[tokio::test]
async fn five_mebibyte_blob_round_trip() {
    let (server, client) = Fixture::new().pair().await;
    let data: Vec<u8> = (0..5 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    let expected = data.clone();
    let root = core_crypto::blake3_hex(&data);
    let blob_id = blob_id_from_root(&root).expect("blob id");
    let sender = FileSender::new(client.connection.clone(), 0);
    let accept = server.connection.clone();
    let length = data.len();
    // An image that the other side gave up on must not take the place of this one.
    sender.send_blob(7, &[1, 2, 3]).await.expect("send stale blob");
    let receiver = tokio::spawn(async move { accept_blob(&accept, blob_id, length).await });
    let sent = sender.send_blob(blob_id, &data).await.expect("send blob");
    let received = receiver.await.unwrap().expect("accept blob");
    assert_eq!(received, expected);
    assert_eq!(sent.root_hex, root);
    assert!(sent.matches(&root));
}

#[tokio::test]
async fn an_oversize_message_is_refused_and_the_session_goes_on() {
    use core_proto::{envelope, Envelope};

    let (server, client) = Fixture::new().pair().await;
    let message = |size: usize| Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::WallpaperResponse(
            core_proto::WallpaperResponse {
                home: vec![1; size],
                lock: Vec::new(),
            },
        )),
    };
    let mut events = server.control.subscribe();
    let too_large = message(core_proto::MAX_CONTROL_MESSAGE);
    assert!(client.control.send(too_large.clone()).await.is_err());
    assert!(client.control.request(too_large).await.is_err());
    client.control.send(message(1000)).await.expect("send");
    let received = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("the session must still work")
        .unwrap();
    assert_eq!(received.body, message(1000).body);
}

#[tokio::test]
async fn a_public_address_is_never_dialled() {
    let fixture = Fixture::new();
    let error = core_net::Session::connect(
        &fixture.phone_endpoint,
        "8.8.8.8:443".parse().unwrap(),
        Arc::clone(&fixture.phone),
        core_net::session::HandshakeOptions::default(),
    )
    .await
    .unwrap_err();
    assert!(matches!(error, core_net::NetError::InvalidField(_)), "{error}");
}

#[tokio::test]
async fn waiting_video_streams_are_discarded_before_a_new_request() {
    let (server, client) = Fixture::new().pair().await;
    let stale = VideoSender::open(&client.connection).await.unwrap();
    stale.finish(0).await.unwrap();
    let mut discarded = 0;
    for _ in 0..100 {
        discarded = VideoReceiver::discard_waiting(&server.connection);
        if discarded > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(discarded, 1);
    assert_eq!(VideoReceiver::discard_waiting(&server.connection), 0);
}

#[tokio::test]
async fn video_stream_preserves_order_and_config() {
    let (server, client) = Fixture::new().pair().await;

    let config = VideoConfig {
        codec: VideoCodec::H264,
        profile_idc: 100,
        width: 1280,
        height: 720,
        fps: 60,
        rotation_quarter_turns: 0,
        bitrate_kbps: 8000,
        csd: VideoConfig::h264_csd(&[1, 2, 3], &[4, 5]).unwrap(),
    };
    let expected_config = config.clone();

    let receiver = tokio::spawn(async move {
        let mut receiver = VideoReceiver::accept(&server.connection).await.expect("accept video");
        let first = receiver.next_message().await.expect("config").expect("some");
        let second = receiver.next_message().await.expect("frame 1").expect("some");
        let third = receiver.next_message().await.expect("frame 2").expect("some");
        let end = receiver.next_message().await.expect("eos").expect("some");
        (first, second, third, end)
    });

    let mut sender = VideoSender::open(&client.connection).await.expect("open video");
    sender.send_config(&config).await.expect("config");
    sender
        .send_frame(1_000, 1, &[0, 0, 0, 1, 0x65])
        .await
        .expect("frame 1");
    sender
        .send_frame(2_000, 0, &[0, 0, 0, 1, 0x41])
        .await
        .expect("frame 2");
    sender.finish(1).await.expect("eos");

    let (first, second, third, end) = receiver.await.unwrap();
    assert_eq!(first, VideoMessage::Config(expected_config));
    match second {
        VideoMessage::Frame { pts_us, flags, nal } => {
            assert_eq!(pts_us, 1_000);
            assert_eq!(flags, 1);
            assert_eq!(nal, vec![0, 0, 0, 1, 0x65]);
        }
        other => panic!("expected frame, got {other:?}"),
    }
    assert!(matches!(third, VideoMessage::Frame { pts_us: 2_000, .. }));
    assert!(matches!(end, VideoMessage::End { .. }));
}

#[tokio::test]
async fn input_datagrams_round_trip() {
    let (server, client) = Fixture::new().pair().await;

    let sender = server.connection.clone();
    let packet = InputPacket {
        seq: 1,
        session_tag: server.session_tag,
        kind: InputKind::Touch,
        action: 0,
        flags: input_flags::PRESSURE_VALID,
        down_time_ms: 10,
        event_time_ms: 10,
        pointers: vec![Pointer {
            id: 0,
            x: 640.0,
            y: 360.0,
            a: 0.5,
            b: 8.0,
        }],
    };

    // Datagrams need the receive buffer on the peer; retry briefly because the
    // first packet can race with the handshake completing on the other side.
    let received = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            send_input(&sender, &packet).expect("send datagram");
            if let Ok(received) = tokio::time::timeout(
                Duration::from_millis(100),
                recv_input(&client.connection),
            )
            .await
            {
                break received.expect("receive datagram");
            }
        }
    })
    .await
    .expect("input datagram timeout");

    assert_eq!(received.seq, 1);
    assert_eq!(received.session_tag, client.session_tag);
    assert_eq!(received.kind, InputKind::Touch);
    assert_eq!(received.pointers.len(), 1);
    assert!((received.pointers[0].x - 640.0).abs() < f32::EPSILON);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measures throughput; run with --ignored --nocapture"]
async fn loopback_file_throughput() {
    let (server, client) = Fixture::new().pair().await;
    let size = 256 * 1024 * 1024usize;
    let data = vec![0xABu8; size];

    let sender = FileSender::new(client.connection.clone(), 1);
    let accept = server.connection.clone();
    let receiver = tokio::spawn(async move { accept_file(&accept).await.expect("receive") });

    let started = std::time::Instant::now();
    sender.send_file(0, "large.bin", &data).await.expect("send");
    let received = receiver.await.unwrap();
    let elapsed = started.elapsed();

    let mb = size as f64 / (1024.0 * 1024.0);
    let mbps = mb / elapsed.as_secs_f64();
    println!("loopback throughput: {mbps:.1} MiB/s ({mb:.0} MiB in {elapsed:?})");
    assert_eq!(received.data.len(), size);
    assert!(mbps > 50.0, "loopback is unexpectedly slow: {mbps:.1} MiB/s");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "diagnostic: raw QUIC stream ceiling; run with --ignored --nocapture"]
async fn raw_stream_throughput() {
    let (server, client) = Fixture::new().pair().await;
    let total = 256 * 1024 * 1024usize;
    let chunk = vec![0x5Au8; 1024 * 1024];

    let receiver = tokio::spawn(async move {
        let (_send, mut recv) = server.connection.accept_bi().await.expect("accept raw");
        let mut received = 0usize;
        while received < total {
            match recv.read_chunk(1024 * 1024, true).await.expect("read raw") {
                Some(bytes) => received += bytes.bytes.len(),
                None => break,
            }
        }
        received
    });

    let started = std::time::Instant::now();
    let (mut send, _recv) = client.connection.open_bi().await.expect("open raw");
    for _ in 0..(total / chunk.len()) {
        send.write_all(&chunk).await.expect("write raw");
    }
    send.finish().expect("finish raw");
    let received = receiver.await.unwrap();
    let elapsed = started.elapsed();
    let mbps = (received as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64();
    println!("raw QUIC single stream: {mbps:.1} MiB/s in {elapsed:?}");
    assert_eq!(received, total);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "diagnostic: parallel raw streams; run with --ignored --nocapture"]
async fn raw_parallel_stream_throughput() {
    let (server, client) = Fixture::new().pair().await;
    let per_stream = 64 * 1024 * 1024usize;
    let chunk = vec![0x5Au8; 1024 * 1024];

    let accept = server.connection.clone();
    let receiver = tokio::spawn(async move {
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let conn = accept.clone();
            tasks.push(tokio::spawn(async move {
                let (_send, mut recv) = conn.accept_bi().await.expect("accept raw");
                let mut received = 0usize;
                while received < per_stream {
                    match recv.read_chunk(1024 * 1024, true).await.expect("read raw") {
                        Some(bytes) => received += bytes.bytes.len(),
                        None => break,
                    }
                }
                received
            }));
        }
        let mut total = 0usize;
        for task in tasks {
            total += task.await.unwrap();
        }
        total
    });

    let started = std::time::Instant::now();
    let mut senders = Vec::new();
    for _ in 0..4 {
        let conn = client.connection.clone();
        let chunk = chunk.clone();
        senders.push(tokio::spawn(async move {
            let (mut send, _recv) = conn.open_bi().await.expect("open raw");
            for _ in 0..(per_stream / chunk.len()) {
                send.write_all(&chunk).await.expect("write raw");
            }
            send.finish().expect("finish raw");
        }));
    }
    for sender in senders {
        sender.await.unwrap();
    }
    let received = receiver.await.unwrap();
    let elapsed = started.elapsed();
    let mbps = (received as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64();
    println!("raw QUIC 4 streams: {mbps:.1} MiB/s in {elapsed:?}");
    assert_eq!(received, per_stream * 4);
}

#[test]
fn capability_bits_match_contract() {
    assert_eq!(CAPABILITIES, 1);
    let caps = capabilities();
    assert_eq!(caps.mask, 1);
    assert_eq!(caps.tier, Tier::Base as i32);
}

/// Forward UDP between one client and whichever server `target` names now.
async fn relay(
    socket: Arc<tokio::net::UdpSocket>,
    target: Arc<std::sync::Mutex<std::net::SocketAddr>>,
    servers: [std::net::SocketAddr; 2],
) {
    let mut buffer = vec![0u8; 65_536];
    let mut client = None;
    loop {
        let Ok((size, from)) = socket.recv_from(&mut buffer).await else {
            continue;
        };
        let current = *target.lock().unwrap();
        let to = if from == current {
            client
        } else if servers.contains(&from) {
            // The killed desktop: nothing from it reaches the phone any more.
            None
        } else {
            client = Some(from);
            Some(current)
        };
        if let Some(to) = to {
            let _ = socket.send_to(&buffer[..size], to).await;
        }
    }
}

#[tokio::test]
async fn a_restarted_desktop_resets_the_old_link_at_once() {
    let fixture = Fixture::new();
    // The same desktop after a restart: a new process with the same identity.
    let restarted = server_endpoint(
        &fixture.desktop.identity,
        Arc::new(CapturingClientVerifier::new(None)),
        "127.0.0.1:0".parse().unwrap(),
    )
    .unwrap();
    let servers = [fixture.desktop_addr, restarted.local_addr().unwrap()];
    let target = Arc::new(std::sync::Mutex::new(servers[0]));
    let socket = Arc::new(tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let address = socket.local_addr().unwrap();
    tokio::spawn(relay(Arc::clone(&socket), Arc::clone(&target), servers));

    let accepting = tokio::spawn({
        let endpoint = fixture.desktop_endpoint.clone();
        async move { endpoint.accept().await.unwrap().await.unwrap() }
    });
    let phone = fixture
        .phone_endpoint
        .connect(address, "linkforge")
        .unwrap()
        .await
        .unwrap();
    let _desktop = accepting.await.unwrap();

    *target.lock().unwrap() = servers[1];
    phone.send_datagram(vec![0u8; 200].into()).unwrap();
    let cause = tokio::time::timeout(Duration::from_secs(2), phone.closed())
        .await
        .expect("the phone noticed the restart");
    assert!(matches!(cause, quinn::ConnectionError::Reset), "{cause}");
}
