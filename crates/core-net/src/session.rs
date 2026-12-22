//! Session handshake: `ClientHello` → `ServerHello` → optional `AuthProof`
//! (ARCHITECTURE §4.4, §5.3, §8).
//!
//! The handshake runs on the first bidirectional stream, which stays open as
//! the control channel for the whole session. The pairing proof is bound to the
//! QUIC TLS exporter, so a captured handshake cannot be replayed.

use crate::control_channel::ControlChannel;
use crate::endpoint::SERVER_NAME;
use crate::error::NetError;
use core_crypto::{
    DeviceIdentity, Fingerprint, PairSecret, PairingBinding, DEVICE_ID_LEN,
};
use core_proto::control::{read_envelope, write_envelope};
use core_proto::dataplane::crc16;
use core_proto::{envelope, AuthProof, ClientHello, DeviceCapabilities, DeviceInfo, DeviceKind, Envelope, ServerHello, Tier, PROTOCOL_VERSION};
use quinn::{Connection, Endpoint};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

/// Default timeout covering the whole application handshake.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Everything this device presents to a peer.
#[derive(Debug)]
pub struct PeerProfile {
    /// Long-term identity.
    pub identity: Arc<DeviceIdentity>,
    /// Public description sent in the hello message.
    pub info: DeviceInfo,
    /// Advertised capabilities.
    pub capabilities: DeviceCapabilities,
}

impl PeerProfile {
    /// Build a profile and fill the certificate fingerprint and device id.
    pub fn new(
        identity: DeviceIdentity,
        name: &str,
        kind: DeviceKind,
        android_api: u32,
        app_version: &str,
        capabilities: DeviceCapabilities,
    ) -> Self {
        let device_id = identity.device_id().to_owned();
        let fingerprint = identity.fingerprint().to_hex();
        let info = DeviceInfo {
            device_id,
            name: name.to_owned(),
            model: if kind == DeviceKind::Android {
                "Android device".to_owned()
            } else {
                std::env::consts::OS.to_owned()
            },
            manufacturer: if kind == DeviceKind::Android {
                "Android".to_owned()
            } else {
                "LinkForge".to_owned()
            },
            kind: kind as i32,
            android_api,
            app_version: app_version.to_owned(),
            cert_fp_sha256: fingerprint,
            os_version: std::env::consts::OS.to_owned(),
        };
        Self {
            identity: Arc::new(identity),
            info,
            capabilities,
        }
    }

    /// Verify the internal consistency of the profile before use.
    pub fn validate(&self) -> Result<(), NetError> {
        if self.info.device_id.len() != DEVICE_ID_LEN {
            return Err(NetError::InvalidField("device_id"));
        }
        if self.info.cert_fp_sha256 != self.identity.fingerprint().to_hex() {
            return Err(NetError::InvalidField("cert_fp_sha256"));
        }
        Ok(())
    }
}

/// Options for one handshake attempt.
#[derive(Debug, Default, Clone)]
pub struct HandshakeOptions {
    /// Pairing secret, present only on the very first connection.
    pub secret: Option<PairSecret>,
    /// Fingerprint the peer must present; `None` only during first pairing.
    /// [`Session::accept`] refuses options that carry neither this nor a secret.
    pub expected_peer: Option<Fingerprint>,
    /// Override of [`HANDSHAKE_TIMEOUT`].
    pub timeout: Option<Duration>,
}

impl HandshakeOptions {
    /// Pinned session (no pairing proof).
    #[must_use]
    pub fn pinned(peer: Fingerprint) -> Self {
        Self {
            secret: None,
            expected_peer: Some(peer),
            timeout: None,
        }
    }

    /// First pairing using a QR secret.
    #[must_use]
    pub fn pairing(peer: Fingerprint, secret: PairSecret) -> Self {
        Self {
            secret: Some(secret),
            expected_peer: Some(peer),
            timeout: None,
        }
    }

    /// First pairing where the phone's fingerprint is not known yet.
    #[must_use]
    pub fn pairing_unpinned(secret: PairSecret) -> Self {
        Self {
            secret: Some(secret),
            expected_peer: None,
            timeout: None,
        }
    }
}

/// A live session.
pub struct Session {
    /// The QUIC connection.
    pub connection: Connection,
    /// Multiplexed control channel on bi-stream 0.
    pub control: ControlChannel,
    /// Peer description.
    pub peer: DeviceInfo,
    /// Peer capabilities.
    pub capabilities: DeviceCapabilities,
    /// Peer tier as advertised in its hello and updated by `CapabilityUpdate`.
    pub tier: Tier,
    /// Session id (uuid v7 string from the desktop).
    pub session_id: String,
    /// Tag embedded in input datagrams.
    pub session_tag: u16,
    /// Local profile, kept for reconnects.
    pub local: Arc<PeerProfile>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("peer", &self.peer.device_id)
            .field("session_id", &self.session_id)
            .field("tier", &self.tier)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Dial a desktop and complete the handshake.
    pub async fn connect(
        endpoint: &Endpoint,
        addr: SocketAddr,
        local: Arc<PeerProfile>,
        options: HandshakeOptions,
    ) -> Result<Self, NetError> {
        local.validate()?;
        if !core_crypto::pairing::is_lan_address(addr.ip().to_canonical()) {
            return Err(NetError::InvalidField(
                "the address is not on the local network",
            ));
        }
        let connecting = endpoint
            .connect(addr, SERVER_NAME)
            .map_err(NetError::Connect)?;
        let connection = connecting.await.map_err(NetError::Connection)?;
        let (send, recv) = connection.open_bi().await.map_err(NetError::Connection)?;

        let timeout = options.timeout.unwrap_or(HANDSHAKE_TIMEOUT);
        let handshake = client_handshake(&connection, send, recv, &local, options);
        tokio::time::timeout(timeout, handshake)
            .await
            .map_err(|_| NetError::Timeout(timeout))?
    }

    /// Accept a phone connection and complete the handshake.
    pub async fn accept(
        connection: Connection,
        local: Arc<PeerProfile>,
        options: HandshakeOptions,
    ) -> Result<Self, NetError> {
        local.validate()?;
        // The TLS verifier may have let this peer in only because a pairing
        // window was open. Without a pin or a secret nothing proves who it is.
        if options.secret.is_none() && options.expected_peer.is_none() {
            return Err(NetError::CryptoLayer(core_crypto::CryptoError::PinMismatch));
        }
        let timeout = options.timeout.unwrap_or(HANDSHAKE_TIMEOUT);
        let handshake = async {
            let (send, recv) = connection.accept_bi().await.map_err(NetError::Connection)?;
            server_handshake(&connection, send, recv, &local, options).await
        };
        tokio::time::timeout(timeout, handshake)
            .await
            .map_err(|_| NetError::Timeout(timeout))?
    }

    /// Send `SessionEnd` and close the connection.
    ///
    /// QUIC drops stream data that is still in flight when it closes, so the
    /// envelope often gets lost. The close frame carries the reason too.
    pub async fn close(&self, reason: &str) {
        let envelope = Envelope {
            msg_id: 0,
            reply_to: 0,
            status: None,
            body: Some(envelope::Body::SessionEnd(core_proto::SessionEnd {
                reason: reason.to_owned(),
                will_reconnect: false,
            })),
        };
        let _ = self.control.send(envelope).await;
        self.connection
            .close(quinn::VarInt::from_u32(0), reason.as_bytes());
    }

    /// Remote socket address.
    #[must_use]
    pub fn remote_address(&self) -> SocketAddr {
        self.connection.remote_address()
    }

    /// Current round-trip estimate in milliseconds.
    #[must_use]
    pub fn rtt_ms(&self) -> u64 {
        u64::try_from(self.connection.rtt().as_millis()).unwrap_or(u64::MAX)
    }
}

fn client_hello(local: &PeerProfile, nonce_p: [u8; 32]) -> Envelope {
    Envelope {
        msg_id: 0,
        reply_to: 0,
        status: None,
        body: Some(envelope::Body::ClientHello(ClientHello {
            version: PROTOCOL_VERSION,
            device: Some(local.info.clone()),
            capabilities: Some(local.capabilities.clone()),
            nonce: nonce_p.to_vec(),
            requested_tier_hint: String::new(),
        })),
    }
}

async fn client_handshake(
    connection: &Connection,
    mut send: quinn::SendStream,
    mut recv: quinn::RecvStream,
    local: &Arc<PeerProfile>,
    options: HandshakeOptions,
) -> Result<Session, NetError> {
    let nonce_p: [u8; 32] = rand::random();
    write_envelope(&mut send, &client_hello(local, nonce_p)).await?;

    let hello = match read_envelope(&mut recv).await? {
        Some(Envelope {
            body: Some(envelope::Body::ServerHello(hello)),
            ..
        }) => hello,
        _ => return Err(NetError::UnexpectedMessage("expected ServerHello")),
    };
    if hello.version != PROTOCOL_VERSION {
        return Err(NetError::UnsupportedVersion(
            hello.version,
            PROTOCOL_VERSION,
        ));
    }
    let nonce_d = extract_nonce(&hello.nonce)?;
    let peer = hello
        .device
        .clone()
        .ok_or(NetError::UnexpectedMessage("ServerHello without device"))?;
    let capabilities = hello
        .capabilities
        .clone()
        .ok_or(NetError::UnexpectedMessage("ServerHello without capabilities"))?;

    let peer_fp = verified_fingerprint(connection, &peer)?;
    if let Some(expected) = options.expected_peer {
        if expected != peer_fp {
            return Err(NetError::CryptoLayer(core_crypto::CryptoError::PinMismatch));
        }
    }

    if let Some(secret) = options.secret.as_ref() {
        let exporter = export_pairing_material(connection, &nonce_d, &nonce_p)?;
        let binding = PairingBinding::derive(
            secret,
            &exporter,
            peer_fp,
            local.identity.fingerprint(),
            &nonce_d,
            &nonce_p,
        )?;
        let proof = binding.proof(&nonce_d, &nonce_p)?;
        write_envelope(
            &mut send,
            &Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(envelope::Body::AuthProof(AuthProof {
                    proof: proof.to_vec(),
                    peer_id: local.info.device_id.clone(),
                })),
            },
        )
        .await?;

        let server_proof = match read_envelope(&mut recv).await? {
            Some(Envelope {
                body: Some(envelope::Body::AuthProof(proof)),
                ..
            }) => proof,
            _ => return Err(NetError::UnexpectedMessage("expected server AuthProof")),
        };
        binding.verify(&nonce_d, &nonce_p, &server_proof.proof)?;
    }

    let session_id = hello.session_id;
    let session_tag = crc16(session_id.as_bytes());
    let control = ControlChannel::start(connection.clone(), send, recv);
    Ok(Session {
        connection: connection.clone(),
        control,
        tier: Tier::try_from(capabilities.tier).unwrap_or(Tier::Unspecified),
        peer,
        capabilities,
        session_id,
        session_tag,
        local: Arc::clone(local),
    })
}

async fn server_handshake(
    connection: &Connection,
    mut send: quinn::SendStream,
    mut recv: quinn::RecvStream,
    local: &Arc<PeerProfile>,
    options: HandshakeOptions,
) -> Result<Session, NetError> {
    let hello = match read_envelope(&mut recv).await? {
        Some(Envelope {
            body: Some(envelope::Body::ClientHello(hello)),
            ..
        }) => hello,
        _ => return Err(NetError::UnexpectedMessage("expected ClientHello")),
    };
    if hello.version != PROTOCOL_VERSION {
        return Err(NetError::UnsupportedVersion(
            hello.version,
            PROTOCOL_VERSION,
        ));
    }
    let nonce_p = extract_nonce(&hello.nonce)?;
    let peer = hello
        .device
        .clone()
        .ok_or(NetError::UnexpectedMessage("ClientHello without device"))?;
    let capabilities = hello
        .capabilities
        .clone()
        .ok_or(NetError::UnexpectedMessage("ClientHello without capabilities"))?;
    let peer_fp = verified_fingerprint(connection, &peer)?;
    if let Some(expected) = options.expected_peer {
        if expected != peer_fp {
            return Err(NetError::CryptoLayer(core_crypto::CryptoError::PinMismatch));
        }
    }

    let nonce_d: [u8; 32] = rand::random();
    let session_id = uuid::Uuid::now_v7().to_string();
    let response = ServerHello {
        version: PROTOCOL_VERSION,
        device: Some(local.info.clone()),
        capabilities: Some(local.capabilities.clone()),
        nonce: nonce_d.to_vec(),
        session_id: session_id.clone(),
    };
    write_envelope(
        &mut send,
        &Envelope {
            msg_id: 0,
            reply_to: 0,
            status: None,
            body: Some(envelope::Body::ServerHello(response)),
        },
    )
    .await?;

    if let Some(secret) = options.secret.as_ref() {
        let exporter = export_pairing_material(connection, &nonce_d, &nonce_p)?;
        let binding = PairingBinding::derive(
            secret,
            &exporter,
            local.identity.fingerprint(),
            peer_fp,
            &nonce_d,
            &nonce_p,
        )?;

        let client_proof = match read_envelope(&mut recv).await? {
            Some(Envelope {
                body: Some(envelope::Body::AuthProof(proof)),
                ..
            }) => proof,
            _ => return Err(NetError::UnexpectedMessage("expected client AuthProof")),
        };
        binding.verify(&nonce_d, &nonce_p, &client_proof.proof)?;

        let proof = binding.proof(&nonce_d, &nonce_p)?;
        write_envelope(
            &mut send,
            &Envelope {
                msg_id: 0,
                reply_to: 0,
                status: None,
                body: Some(envelope::Body::AuthProof(AuthProof {
                    proof: proof.to_vec(),
                    peer_id: local.info.device_id.clone(),
                })),
            },
        )
        .await?;
    }

    let session_tag = crc16(session_id.as_bytes());
    let control = ControlChannel::start(connection.clone(), send, recv);
    Ok(Session {
        connection: connection.clone(),
        control,
        tier: Tier::try_from(capabilities.tier).unwrap_or(Tier::Unspecified),
        peer,
        capabilities,
        session_id,
        session_tag,
        local: Arc::clone(local),
    })
}

fn extract_nonce(bytes: &[u8]) -> Result<[u8; 32], NetError> {
    let mut nonce = [0u8; 32];
    if bytes.len() != nonce.len() {
        return Err(NetError::UnexpectedMessage("nonce must be 32 bytes"));
    }
    nonce.copy_from_slice(bytes);
    Ok(nonce)
}

fn peer_fingerprint(peer: &DeviceInfo) -> Result<Fingerprint, NetError> {
    Fingerprint::from_hex(&peer.cert_fp_sha256)
        .map_err(|_| NetError::UnexpectedMessage("peer fingerprint is not hex"))
}

/// Fingerprint of the certificate the peer proved it owns in the TLS handshake.
pub fn tls_peer_fingerprint(connection: &Connection) -> Result<Fingerprint, NetError> {
    let identity = connection
        .peer_identity()
        .ok_or(NetError::InvalidField("peer certificate"))?;
    let chain = identity
        .downcast::<Vec<rustls_pki_types::CertificateDer<'static>>>()
        .map_err(|_| NetError::InvalidField("peer certificate"))?;
    let leaf = chain
        .first()
        .ok_or(NetError::InvalidField("peer certificate"))?;
    Ok(Fingerprint::of_cert_der(leaf.as_ref()))
}

/// The hello message only claims a fingerprint. Accept the claim only when it
/// matches the TLS certificate, because callers pin this value.
fn verified_fingerprint(
    connection: &Connection,
    peer: &DeviceInfo,
) -> Result<Fingerprint, NetError> {
    let actual = tls_peer_fingerprint(connection)?;
    if peer_fingerprint(peer)? != actual {
        return Err(NetError::CryptoLayer(core_crypto::CryptoError::PinMismatch));
    }
    Ok(actual)
}

fn export_pairing_material(
    connection: &Connection,
    nonce_d: &[u8; 32],
    nonce_p: &[u8; 32],
) -> Result<[u8; 32], NetError> {
    let mut context = [0u8; 64];
    context[..32].copy_from_slice(nonce_d);
    context[32..].copy_from_slice(nonce_p);
    let mut out = [0u8; 32];
    connection
        .export_keying_material(&mut out, core_crypto::exporter::EXPORTER_LABEL, &context)
        .map_err(|err| NetError::Crypto(format!("TLS exporter failed: {err:?}")))?;
    Ok(out)
}

