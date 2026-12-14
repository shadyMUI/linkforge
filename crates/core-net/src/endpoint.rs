//! QUIC endpoint and TLS configuration (ARCHITECTURE §5.1).
//!
//! Both sides present their self-signed Ed25519 certificate and verify the
//! peer against a pinned fingerprint. TLS 1.2, 0-RTT and session tickets are
//! disabled on purpose.

use crate::error::NetError;
use core_crypto::{crypto_provider, DeviceIdentity};
use core_proto::ALPN;
use quinn::crypto::{CryptoError, HmacKey};
use quinn::{
    ClientConfig, ConnectionId, ConnectionIdGenerator, Endpoint, EndpointConfig, ServerConfig,
    TransportConfig,
};
use rustls::client::danger::ServerCertVerifier;
use rustls::server::danger::ClientCertVerifier;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

/// Name presented in SNI and in the client's certificate check. The pinned
/// fingerprint is the real identity; the name exists because QUIC requires one.
pub const SERVER_NAME: &str = "linkforge";

/// Transport tuning shared by desktop and Android.
pub fn transport_config() -> Result<Arc<TransportConfig>, NetError> {
    let mut transport = TransportConfig::default();
    transport.max_concurrent_bidi_streams(64u32.into());
    transport.max_concurrent_uni_streams(8u32.into());
    transport.stream_receive_window(quinn::VarInt::from_u32(8 * 1024 * 1024));
    transport.receive_window(quinn::VarInt::from_u32(128 * 1024 * 1024));
    transport.send_window(128 * 1024 * 1024);
    transport.datagram_receive_buffer_size(Some(1024 * 1024));
    transport.datagram_send_buffer_size(1024 * 1024);
    transport.keep_alive_interval(Some(Duration::from_secs(20)));
    // LAN paths are Ethernet/Wi-Fi with a 1500 byte MTU; start at the usual
    // QUIC payload size and let MTU discovery probe upwards.
    transport.initial_mtu(1472);
    transport.min_mtu(1200);
    transport.max_idle_timeout(Some(quinn::IdleTimeout::from(quinn::VarInt::from_u32(
        30_000,
    ))));
    Ok(Arc::new(transport))
}

/// Build the rustls server configuration (desktop side).
pub fn build_server_tls(
    identity: &DeviceIdentity,
    verifier: Arc<dyn ClientCertVerifier>,
) -> Result<rustls::ServerConfig, NetError> {
    let mut tls = rustls::ServerConfig::builder_with_provider(crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(verifier)
        .with_single_cert(
            vec![identity.cert_der().clone()],
            identity.private_key_der(),
        )?;
    tls.alpn_protocols = vec![ALPN.to_vec()];
    tls.max_early_data_size = 0;
    tls.send_half_rtt_data = false;
    Ok(tls)
}

/// Build the rustls client configuration (phone side).
pub fn build_client_tls(
    identity: &DeviceIdentity,
    verifier: Arc<dyn ServerCertVerifier>,
) -> Result<rustls::ClientConfig, NetError> {
    let mut tls = rustls::ClientConfig::builder_with_provider(crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(
            vec![identity.cert_der().clone()],
            identity.private_key_der(),
        )?;
    tls.alpn_protocols = vec![ALPN.to_vec()];
    tls.enable_early_data = false;
    Ok(tls)
}

/// Server endpoint (desktop): accepts the phone's connection.
pub fn server_endpoint(
    identity: &DeviceIdentity,
    verifier: Arc<dyn ClientCertVerifier>,
    bind: SocketAddr,
) -> Result<Endpoint, NetError> {
    let tls = build_server_tls(identity, verifier)?;
    let quic = quinn::crypto::rustls::QuicServerConfig::try_from(tls)
        .map_err(|err| NetError::Crypto(err.to_string()))?;
    let mut config = ServerConfig::with_crypto(Arc::new(quic));
    config.transport_config(transport_config()?);
    let runtime = quinn::default_runtime()
        .ok_or_else(|| NetError::from(std::io::Error::other("no async runtime found")))?;
    let socket = std::net::UdpSocket::bind(bind)?;
    Endpoint::new(restart_aware(identity), Some(config), socket, runtime).map_err(NetError::from)
}

/// Endpoint settings that stay the same after a restart.
///
/// A desktop that was killed cannot say goodbye. When it starts again on the
/// same port, the phone still sends packets for the old connection. The new
/// process answers them with a QUIC stateless reset, and the key that comes
/// from the identity makes the phone accept it: it learns at once that the
/// link is gone. With quinn's random keys it would wait for a timeout.
fn restart_aware(identity: &DeviceIdentity) -> EndpointConfig {
    let private_key = identity.pkcs8_der();
    let reset_key = blake3::derive_key("linkforge quic stateless reset v1", &private_key);
    let mut config = EndpointConfig::new(Arc::new(ResetKey(reset_key)));
    config.cid_generator(|| Box::new(RandomConnectionIds));
    config
}

/// Plain random connection IDs.
///
/// quinn's default signs them with a key that changes at every start, and then
/// drops packets from before a restart without any answer.
struct RandomConnectionIds;

impl RandomConnectionIds {
    const LEN: usize = 8;
}

impl ConnectionIdGenerator for RandomConnectionIds {
    fn generate_cid(&mut self) -> ConnectionId {
        ConnectionId::new(&rand::random::<[u8; Self::LEN]>())
    }

    fn cid_len(&self) -> usize {
        Self::LEN
    }

    fn cid_lifetime(&self) -> Option<Duration> {
        None
    }
}

/// Keyed BLAKE3 as the MAC behind the stateless reset tokens.
struct ResetKey([u8; 32]);

impl HmacKey for ResetKey {
    fn sign(&self, data: &[u8], signature_out: &mut [u8]) {
        let mac = blake3::keyed_hash(&self.0, data);
        signature_out.copy_from_slice(mac.as_bytes());
    }

    fn signature_len(&self) -> usize {
        blake3::OUT_LEN
    }

    fn verify(&self, data: &[u8], signature: &[u8]) -> Result<(), CryptoError> {
        // Comparing with a `Hash` takes constant time.
        match <[u8; blake3::OUT_LEN]>::try_from(signature) {
            Ok(expected) if blake3::keyed_hash(&self.0, data) == expected => Ok(()),
            _ => Err(CryptoError),
        }
    }
}

/// Client endpoint (phone): dials the desktop.
pub fn client_endpoint(
    identity: &DeviceIdentity,
    verifier: Arc<dyn ServerCertVerifier>,
    bind: SocketAddr,
) -> Result<Endpoint, NetError> {
    let tls = build_client_tls(identity, verifier)?;
    let quic = quinn::crypto::rustls::QuicClientConfig::try_from(tls)
        .map_err(|err| NetError::Crypto(err.to_string()))?;
    let mut config = ClientConfig::new(Arc::new(quic));
    config.transport_config(transport_config()?);

    let mut endpoint = Endpoint::client(bind).map_err(NetError::from)?;
    endpoint.set_default_client_config(config);
    Ok(endpoint)
}

/// Uppercase hex fingerprint helper used by discovery TXT records.
#[must_use]
pub fn fingerprint_prefix(identity: &DeviceIdentity) -> String {
    identity.fingerprint().short_hex()
}
