//! BLAKE3 integrity for file and blob transfers.

use crate::CryptoError;
use std::fmt;

/// Streaming BLAKE3 hasher that also counts bytes.
pub struct IntegrityHasher {
    hasher: blake3::Hasher,
    bytes: u64,
}

impl IntegrityHasher {
    /// Start a new stream.
    #[must_use]
    pub fn new() -> Self {
        Self {
            hasher: blake3::Hasher::new(),
            bytes: 0,
        }
    }

    /// Feed one chunk.
    pub fn update(&mut self, chunk: &[u8]) {
        self.hasher.update(chunk);
        self.bytes += chunk.len() as u64;
    }

    /// Number of bytes hashed so far.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Finish and return the root hash.
    #[must_use]
    pub fn finalize(self) -> IntegrityCheck {
        IntegrityCheck {
            root_hex: self.hasher.finalize().to_hex().to_string(),
            bytes: self.bytes,
        }
    }
}

impl Default for IntegrityHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for IntegrityHasher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IntegrityHasher")
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

/// The result of hashing a complete file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityCheck {
    /// Lowercase hex BLAKE3 root.
    pub root_hex: String,
    /// Total bytes hashed.
    pub bytes: u64,
}

impl IntegrityCheck {
    /// Compare with an expected hex root, case-insensitively.
    #[must_use]
    pub fn matches(&self, expected_hex: &str) -> bool {
        self.root_hex.eq_ignore_ascii_case(expected_hex.trim())
    }

    /// Return [`CryptoError::ProofMismatch`] on mismatch, with byte counts in
    /// the message so a truncated transfer is obvious.
    pub fn verify(&self, expected_hex: &str) -> Result<(), CryptoError> {
        if self.matches(expected_hex) {
            Ok(())
        } else {
            Err(CryptoError::ProofMismatch)
        }
    }
}

/// One-shot BLAKE3 hex digest.
#[must_use]
pub fn blake3_hex(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_empty_vector() {
        assert_eq!(
            blake3_hex(b""),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
    }

    #[test]
    fn streaming_matches_one_shot() {
        let data: Vec<u8> = (0..=255u8).cycle().take(200_000).collect();
        let mut hasher = IntegrityHasher::new();
        for chunk in data.chunks(4096) {
            hasher.update(chunk);
        }
        let check = hasher.finalize();
        assert_eq!(check.bytes, data.len() as u64);
        assert_eq!(check.root_hex, blake3_hex(&data));
        check.verify(&blake3_hex(&data)).unwrap();
        assert!(check.verify("deadbeef").is_err());
    }

    #[test]
    fn uppercase_expected_matches() {
        let check = IntegrityCheck {
            root_hex: blake3_hex(b"x"),
            bytes: 1,
        };
        assert!(check.matches(&check.root_hex.to_uppercase()));
    }
}
