//! Certificate fingerprints: SHA-256 over the DER, lowercase hex.

use crate::CryptoError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::fmt;

/// Length of a fingerprint as lowercase hex.
pub const FINGERPRINT_HEX_LEN: usize = 64;

/// A pinned peer identity.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    /// Compute the fingerprint of a DER-encoded certificate.
    #[must_use]
    pub fn of_cert_der(cert_der: &[u8]) -> Self {
        let digest = Sha256::digest(cert_der);
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&digest);
        Self(bytes)
    }

    /// Raw digest bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Lowercase hex form, as it appears in QR payloads and mDNS TXT records.
    #[must_use]
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    /// Prefix used in mDNS TXT records (16 hex characters).
    #[must_use]
    pub fn short_hex(&self) -> String {
        hex::encode(&self.0[..8])
    }

    /// Parse lowercase or uppercase hex.
    pub fn from_hex(value: &str) -> Result<Self, CryptoError> {
        if value.len() != FINGERPRINT_HEX_LEN {
            return Err(CryptoError::InvalidFingerprint);
        }
        let bytes = hex::decode(value).map_err(|_| CryptoError::InvalidFingerprint)?;
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        Ok(Self(out))
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({})", self.to_hex())
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::from_hex(&value).map_err(|_| serde::de::Error::custom("invalid fingerprint"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cert_fingerprint_is_64_hex() {
        let fp = Fingerprint::of_cert_der(b"certificate bytes");
        assert_eq!(fp.to_hex().len(), FINGERPRINT_HEX_LEN);
        assert_eq!(fp.short_hex().len(), 16);
        assert_eq!(Fingerprint::from_hex(&fp.to_hex()).unwrap(), fp);
    }

    #[test]
    fn rejects_wrong_length_and_bad_chars() {
        assert!(Fingerprint::from_hex("00").is_err());
        let bad = "z".repeat(64);
        assert!(Fingerprint::from_hex(&bad).is_err());
    }

    #[test]
    fn serde_round_trip() {
        let fp = Fingerprint::of_cert_der(b"x");
        let json = serde_json::to_string(&fp).unwrap();
        assert_eq!(json, format!("\"{}\"", fp.to_hex()));
        let back: Fingerprint = serde_json::from_str(&json).unwrap();
        assert_eq!(back, fp);
    }
}
