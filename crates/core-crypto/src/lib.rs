//! Identity, pairing and integrity primitives for LinkForge.
//!
//! Responsibilities (ARCHITECTURE §4):
//!
//! * [`identity`] — a persistent Ed25519 keypair plus a self-signed X.509
//!   certificate, used for TLS 1.3 mutual authentication.
//! * [`fingerprint`] — SHA-256 over the certificate DER, the only identity a
//!   peer trusts.
//! * [`pairing`] — the `linkforge://pair?...` QR payload and its CBOR twin.
//! * [`exporter`] — HKDF-SHA256 binding of the one-time pairing secret to the
//!   TLS exporter key material.
//! * [`verifier`] — rustls certificate verifiers that accept exactly one pinned
//!   fingerprint and never consult web PKI.
//! * [`integrity`] — BLAKE3 streaming hashing for transfers.
//!
//! No secret is logged. [`PairSecret`] and [`PairingBinding`] wipe themselves on
//! drop.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod exporter;
pub mod fingerprint;
pub mod identity;
pub mod integrity;
pub mod pairing;
pub mod verifier;

pub use exporter::{PairingBinding, PROOF_LEN};
pub use fingerprint::{Fingerprint, FINGERPRINT_HEX_LEN};
pub use identity::{DeviceIdentity, DEVICE_ID_LEN};
pub use integrity::{blake3_hex, IntegrityCheck, IntegrityHasher};
pub use pairing::{PairSecret, PairingPayload, PAIRING_SECRET_LEN, QR_TTL};
pub use verifier::{
    CapturingClientVerifier, PairingAwareClientVerifier, PinnedClientVerifier, PinnedServerVerifier,
};

use std::sync::Arc;

/// Errors produced by the crypto layer.
#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    /// Certificate or key generation failed.
    #[error("identity generation failed: {0}")]
    Rcgen(#[from] rcgen::Error),
    /// A key or certificate blob could not be loaded.
    #[error("invalid stored identity: {0}")]
    InvalidIdentity(String),
    /// rustls rejected a configuration or key.
    #[error("TLS configuration failed: {0}")]
    Rustls(#[from] rustls::Error),
    /// A fingerprint is not 64 lowercase hex characters.
    #[error("invalid certificate fingerprint")]
    InvalidFingerprint,
    /// A QR payload is malformed or violates a pairing rule.
    #[error("invalid pairing payload: {0}")]
    InvalidPairing(String),
    /// The pairing secret is not a valid 128-bit base64url value.
    #[error("invalid pairing secret")]
    InvalidSecret,
    /// HKDF could not produce the requested length.
    #[error("key derivation failed")]
    Derivation,
    /// HMAC setup failed.
    #[error("proof computation failed")]
    Proof,
    /// The peer's pairing proof did not match.
    #[error("pairing proof mismatch")]
    ProofMismatch,
    /// The peer presented a certificate with a different fingerprint.
    #[error("certificate pin mismatch")]
    PinMismatch,
    /// The peer sent intermediates; LinkForge certificates are always self-signed.
    #[error("unexpected certificate chain length")]
    UnexpectedChain,
    /// CBOR encode/decode failed.
    #[error("CBOR codec failed: {0}")]
    Cbor(String),
}

/// The rustls crypto provider used everywhere (ring).
///
/// Building it once and cloning the `Arc` keeps the process to one provider.
/// rustls deprecates the ring provider in favour of aws-lc-rs because ring has
/// no post-quantum support; LinkForge pins ring in Phase 0 (§3.2) for its
/// cross-platform build, so the deprecation is acknowledged here only.
#[must_use]
#[allow(deprecated)]
pub fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Constant-time byte comparison for MACs.
pub(crate) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        difference |= a ^ b;
    }
    difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_works() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
