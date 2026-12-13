//! Token binding to the TLS exporter (ARCHITECTURE §4.4).
//!
//! ```text
//! exporter = TLS-Exporter("EXPORTER-linkforge-pair-v1", nonce_d || nonce_p, 32)
//! prk      = HKDF-Extract(salt = exporter, ikm = secret)
//! bind_key = HKDF-Expand(prk, "linkforge/bind" || fp_d || fp_p, 32)
//! proof    = HMAC-SHA256(bind_key, "handshake" || nonce_d || nonce_p)
//! ```
//!
//! A photographed QR code plus a different TLS session produces a different
//! exporter, so the proof cannot be replayed.

use crate::{constant_time_eq, CryptoError, Fingerprint, PairSecret};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::fmt;
use zeroize::Zeroizing;

/// Length of a pairing proof.
pub const PROOF_LEN: usize = 32;

/// Label used for the exporter on both sides.
pub const EXPORTER_LABEL: &[u8] = b"EXPORTER-linkforge-pair-v1";

/// Derived key material for one pairing attempt.
pub struct PairingBinding {
    key: Zeroizing<[u8; PROOF_LEN]>,
}

impl PairingBinding {
    /// Derive the binding key from the secret, the exporter and both
    /// fingerprints.
    pub fn derive(
        secret: &PairSecret,
        exporter: &[u8],
        desktop: Fingerprint,
        phone: Fingerprint,
        nonce_d: &[u8; 32],
        nonce_p: &[u8; 32],
    ) -> Result<Self, CryptoError> {
        if exporter.is_empty() {
            return Err(CryptoError::Derivation);
        }
        let hkdf = Hkdf::<Sha256>::new(Some(exporter), secret.as_bytes());

        let mut info = Vec::with_capacity(14 + 64 + 64);
        info.extend_from_slice(b"linkforge/bind");
        info.extend_from_slice(desktop.as_bytes());
        info.extend_from_slice(phone.as_bytes());
        info.extend_from_slice(nonce_d);
        info.extend_from_slice(nonce_p);

        let mut key = Zeroizing::new([0u8; PROOF_LEN]);
        hkdf.expand(&info, key.as_mut())
            .map_err(|_| CryptoError::Derivation)?;
        Ok(Self { key })
    }

    /// Compute the proof for this handshake.
    pub fn proof(
        &self,
        nonce_d: &[u8; 32],
        nonce_p: &[u8; 32],
    ) -> Result<[u8; PROOF_LEN], CryptoError> {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.key.as_ref())
            .map_err(|_| CryptoError::Proof)?;
        mac.update(b"handshake");
        mac.update(nonce_d);
        mac.update(nonce_p);
        Ok(mac.finalize().into_bytes().into())
    }

    /// Verify a peer proof in constant time.
    pub fn verify(
        &self,
        nonce_d: &[u8; 32],
        nonce_p: &[u8; 32],
        proof: &[u8],
    ) -> Result<(), CryptoError> {
        let expected = self.proof(nonce_d, nonce_p)?;
        if proof.len() != PROOF_LEN || !constant_time_eq(&expected, proof) {
            return Err(CryptoError::ProofMismatch);
        }
        Ok(())
    }
}

impl fmt::Debug for PairingBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingBinding(redacted)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (PairSecret, Fingerprint, Fingerprint, [u8; 32], [u8; 32]) {
        (
            PairSecret::from_bytes([3u8; 16]),
            Fingerprint::of_cert_der(b"desktop"),
            Fingerprint::of_cert_der(b"phone"),
            [1u8; 32],
            [2u8; 32],
        )
    }

    #[test]
    fn proofs_match_for_both_sides() {
        let (secret, desktop, phone, nonce_d, nonce_p) = fixture();
        let exporter = [9u8; 32];
        let desktop_binding =
            PairingBinding::derive(&secret, &exporter, desktop, phone, &nonce_d, &nonce_p).unwrap();
        let phone_binding =
            PairingBinding::derive(&secret, &exporter, desktop, phone, &nonce_d, &nonce_p).unwrap();
        let proof = desktop_binding.proof(&nonce_d, &nonce_p).unwrap();
        phone_binding.verify(&nonce_d, &nonce_p, &proof).unwrap();
    }

    #[test]
    fn different_exporter_breaks_binding() {
        let (secret, desktop, phone, nonce_d, nonce_p) = fixture();
        let desktop_binding = PairingBinding::derive(
            &secret,
            &[9u8; 32],
            desktop,
            phone,
            &nonce_d,
            &nonce_p,
        )
        .unwrap();
        let other = PairingBinding::derive(
            &secret,
            &[8u8; 32],
            desktop,
            phone,
            &nonce_d,
            &nonce_p,
        )
        .unwrap();
        let proof = desktop_binding.proof(&nonce_d, &nonce_p).unwrap();
        assert!(other.verify(&nonce_d, &nonce_p, &proof).is_err());
    }

    #[test]
    fn different_nonce_or_peer_breaks_proof() {
        let (secret, desktop, phone, nonce_d, nonce_p) = fixture();
        let binding =
            PairingBinding::derive(&secret, &[9u8; 32], desktop, phone, &nonce_d, &nonce_p)
                .unwrap();
        let proof = binding.proof(&nonce_d, &nonce_p).unwrap();
        assert!(binding.verify(&[0u8; 32], &nonce_p, &proof).is_err());
        assert!(binding.verify(&nonce_d, &[0u8; 32], &proof).is_err());
        assert!(binding.verify(&nonce_d, &nonce_p, &[0u8; 31]).is_err());

        let other_phone = Fingerprint::of_cert_der(b"other phone");
        let other_binding =
            PairingBinding::derive(&secret, &[9u8; 32], desktop, other_phone, &nonce_d, &nonce_p)
                .unwrap();
        assert!(other_binding.verify(&nonce_d, &nonce_p, &proof).is_err());
    }

    #[test]
    fn empty_exporter_is_rejected() {
        let (secret, desktop, phone, nonce_d, nonce_p) = fixture();
        assert!(PairingBinding::derive(&secret, &[], desktop, phone, &nonce_d, &nonce_p).is_err());
    }

    #[test]
    fn debug_hides_key() {
        let (secret, desktop, phone, nonce_d, nonce_p) = fixture();
        let binding =
            PairingBinding::derive(&secret, &[9u8; 32], desktop, phone, &nonce_d, &nonce_p)
                .unwrap();
        assert_eq!(format!("{binding:?}"), "PairingBinding(redacted)");
    }
}
