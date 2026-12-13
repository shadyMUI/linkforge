//! Transport errors.

use core_proto::dataplane::DataError;
use core_proto::control::FrameError;

/// Everything that can fail in the transport layer.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    /// QUIC connection error.
    #[error("QUIC connection failed: {0}")]
    Connection(#[from] quinn::ConnectionError),
    /// QUIC handshake error.
    #[error("QUIC handshake failed: {0}")]
    Connect(#[from] quinn::ConnectError),
    /// Stream read/write error.
    #[error("QUIC stream failed: {0}")]
    Write(#[from] quinn::WriteError),
    /// Stream read error.
    #[error("QUIC read failed: {0}")]
    Read(#[from] quinn::ReadError),
    /// `read_chunk` could not fill a buffer.
    #[error("QUIC stream ended in the middle of a frame")]
    ReadExact,
    /// TLS configuration error.
    #[error("TLS configuration failed: {0}")]
    Rustls(#[from] rustls::Error),
    /// rustls rejected the quinn crypto configuration.
    #[error("QUIC crypto setup failed: {0}")]
    Crypto(String),
    /// Control frame codec error.
    #[error("control framing failed: {0}")]
    Frame(#[from] FrameError),
    /// Data-plane codec error.
    #[error("data-plane framing failed: {0}")]
    Data(#[from] DataError),
    /// Crypto layer error (identity, pairing proof, integrity).
    #[error("crypto operation failed: {0}")]
    CryptoLayer(#[from] core_crypto::CryptoError),
    /// The peer sent a protocol version this build does not speak.
    #[error("peer speaks protocol version {0}, this build speaks {1}")]
    UnsupportedVersion(i32, i32),
    /// The peer sent a message out of order.
    #[error("unexpected control message: {0}")]
    UnexpectedMessage(&'static str),
    /// The peer's tier/capability set cannot be used.
    #[error("peer does not offer the required capability")]
    MissingCapability,
    /// The control channel closed.
    #[error("control channel is closed")]
    ChannelClosed,
    /// A request timed out.
    #[error("request timed out after {0:?}")]
    Timeout(std::time::Duration),
    /// A transfer failed its integrity check.
    #[error("transfer integrity check failed: {0}")]
    Integrity(String),
    /// A journal or cache path failed.
    #[error("storage error: {0}")]
    Storage(String),
    /// mDNS discovery error.
    #[error("discovery failed: {0}")]
    Discovery(String),
    /// I/O error from the OS.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// UTF-8 or field validation failed.
    #[error("invalid field: {0}")]
    InvalidField(&'static str),
}
