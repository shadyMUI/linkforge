//! ADB RSA-2048 authentication.
//!
//! Android accepts a host after one of two exchanges:
//!
//! 1. The phone sends a 20-byte token. The host signs it with RSA PKCS#1 v1.5,
//!    using the token as the SHA-1 digest (no extra hash), and sends the
//!    256-byte signature.
//! 2. If the phone does not know the key, the host sends its public key in the
//!    Android `RSAPublicKey` format. The phone shows a prompt and, after the
//!    user accepts, the key is stored in `/data/misc/adb/adb_keys`.
//!
//! The public key blob is little-endian lengths followed by the big-endian
//! modulus and exponent, base64 encoded, then ` user@host\0`.

use base64::Engine;
use rsa::pkcs1v15::Pkcs1v15Sign;
use rsa::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use rsa::traits::PublicKeyParts;
use rsa::{BoxedUint, PrivateKey, PublicKey};
use sha2::{Digest, Sha256};

use crate::error::AdbError;

/// An RSA-2048 key used for ADB authentication.
pub struct AdbKey {
    key: PrivateKey,
}

impl std::fmt::Debug for AdbKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("AdbKey").field(&self.fingerprint()).finish()
    }
}

impl AdbKey {
    /// Create a new 2048-bit key.
    pub fn generate() -> Result<Self, AdbError> {
        let mut rng = rand::rng();
        let key = PrivateKey::new(&mut rng, 2048).map_err(|err| AdbError::Rsa(err.to_string()))?;
        Ok(Self { key })
    }

    /// Load a key from PKCS#8 DER bytes.
    pub fn from_pkcs8_der(der: &[u8]) -> Result<Self, AdbError> {
        let key = PrivateKey::from_pkcs8_der(der).map_err(|err| AdbError::Rsa(err.to_string()))?;
        Ok(Self { key })
    }

    /// Store the key as PKCS#8 DER bytes.
    pub fn to_pkcs8_der(&self) -> Result<Vec<u8>, AdbError> {
        let document = self
            .key
            .to_pkcs8_der()
            .map_err(|err| AdbError::Rsa(err.to_string()))?;
        Ok(document.as_bytes().to_vec())
    }

    /// Android `RSAPublicKey` blob.
    ///
    /// Android stores a fixed 524-byte Montgomery-friendly structure:
    /// `len` (64 words), `n0inv`, the modulus in little-endian, `R^2 mod n`
    /// in little-endian, and the exponent. All fields are little-endian
    /// 32-bit values. Getting this wrong makes adbd reject every signature.
    pub fn public_key_blob(&self) -> Vec<u8> {
        const MODULUS_BYTES: usize = 256;
        let public = self.key.to_public_key();
        let n = public.n();
        let modulus = n.to_le_bytes();
        let mut n_le = vec![0u8; MODULUS_BYTES];
        let copy = modulus.len().min(MODULUS_BYTES);
        n_le[..copy].copy_from_slice(&modulus[..copy]);

        // rr = R^2 mod n with R = 2^2048. The Montgomery constant is part of
        // the format even though adbd only reads the modulus and exponent.
        let precision = n.bits_precision();
        let wide = BoxedUint::one_with_precision(precision.saturating_mul(2)).shl(precision);
        let r_mod = wide.rem(n);
        let rr = r_mod.square_mod(n);
        let rr_le = rr.to_le_bytes();
        let mut rr_padded = vec![0u8; MODULUS_BYTES];
        let copy = rr_le.len().min(MODULUS_BYTES);
        rr_padded[..copy].copy_from_slice(&rr_le[..copy]);

        let n0 = u32::from_le_bytes([n_le[0], n_le[1], n_le[2], n_le[3]]);
        let e_le = public.e().to_le_bytes();
        let exponent: u32 =
            if e_le.first() == Some(&3) && e_le.iter().skip(1).all(|byte| *byte == 0) {
                3
            } else {
                65_537
            };

        let mut blob = Vec::with_capacity(524);
        blob.extend_from_slice(&((MODULUS_BYTES / 4) as u32).to_le_bytes());
        blob.extend_from_slice(&n0_inv(n0).to_le_bytes());
        blob.extend_from_slice(&n_le);
        blob.extend_from_slice(&rr_padded);
        blob.extend_from_slice(&exponent.to_le_bytes());
        blob
    }

    /// Public key in the format the phone expects: `base64(blob) name\0`.
    pub fn android_public_key(&self, name: &str) -> String {
        let encoded = base64::engine::general_purpose::STANDARD.encode(self.public_key_blob());
        format!("{encoded} {name}\0")
    }

    /// Sign a 20-byte AUTH token with PKCS#1 v1.5 and the SHA-1 DigestInfo.
    ///
    /// adbd calls `RSA_verify(NID_sha1, token, ...)`: the token itself takes
    /// the place of the SHA-1 digest. Build the DigestInfo explicitly so no
    /// library hashes the token a second time.
    pub fn sign_token(&self, token: &[u8]) -> Result<Vec<u8>, AdbError> {
        let info = sha1_digest_info(token);
        self.key
            .sign(Pkcs1v15Sign::new_unprefixed(), &info)
            .map_err(|err| AdbError::Rsa(err.to_string()))
    }

    /// Stable fingerprint of the public key, used in logs and the UI.
    pub fn fingerprint(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.public_key_blob());
        hex::encode(hasher.finalize())
    }

    /// Verify a signature; used by tests and by the pairing self-check.
    pub fn verify_token(&self, token: &[u8], signature: &[u8]) -> Result<(), AdbError> {
        let public: PublicKey = self.key.to_public_key();
        public
            .verify(
                Pkcs1v15Sign::new_unprefixed(),
                &sha1_digest_info(token),
                signature,
            )
            .map_err(|err| AdbError::Rsa(err.to_string()))
    }
}

/// DER DigestInfo for SHA-1 with the token in the digest slot.
fn sha1_digest_info(token: &[u8]) -> Vec<u8> {
    const PREFIX: [u8; 15] = [
        0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14,
    ];
    let mut info = Vec::with_capacity(PREFIX.len() + token.len());
    info.extend_from_slice(&PREFIX);
    info.extend_from_slice(token);
    info
}

/// `-n0^-1 mod 2^32` for odd `n0`, by Newton iteration.
fn n0_inv(n0: u32) -> u32 {
    let mut inverse = 1u32;
    for _ in 0..5 {
        inverse = inverse.wrapping_mul(2u32.wrapping_sub(n0.wrapping_mul(inverse)));
    }
    inverse.wrapping_neg()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use sha1::Sha1;

    #[test]
    fn signs_and_verifies_a_token() {
        let key = AdbKey::generate().unwrap();
        let token = [0x42u8; 20];
        let signature = key.sign_token(&token).unwrap();
        assert_eq!(signature.len(), 256);
        key.verify_token(&token, &signature).unwrap();
        assert!(key.verify_token(&[0u8; 20], &signature).is_err());
    }

    #[test]
    fn signs_the_raw_token_as_the_digest() {
        let key = AdbKey::generate().unwrap();
        let token = [0x17u8; 20];
        let signature = key.sign_token(&token).unwrap();
        let public: PublicKey = key.key.to_public_key();
        assert!(public
            .verify(
                Pkcs1v15Sign::new_unprefixed(),
                &sha1_digest_info(&token),
                &signature,
            )
            .is_ok());
        let hashed = Sha1::digest(token);
        assert!(public
            .verify(
                Pkcs1v15Sign::new_unprefixed(),
                &sha1_digest_info(&hashed),
                &signature,
            )
            .is_err());
    }

    #[test]
    fn public_key_blob_has_android_layout() {
        let key = AdbKey::generate().unwrap();
        let blob = key.public_key_blob();
        assert_eq!(blob.len(), 524);
        assert_eq!(
            u32::from_le_bytes(blob[0..4].try_into().unwrap()),
            64,
            "modulus words"
        );
        assert_eq!(
            u32::from_le_bytes(blob[520..524].try_into().unwrap()),
            65_537,
            "exponent"
        );
        let encoded = key.android_public_key("linkforge@desktop");
        assert!(encoded.ends_with(" linkforge@desktop\0"));
        assert!(!encoded.contains('\n'));
    }

    #[test]
    fn n0inv_matches_the_montgomery_definition() {
        let key = AdbKey::generate().unwrap();
        let blob = key.public_key_blob();
        let n0 = u32::from_le_bytes(blob[8..12].try_into().unwrap());
        let n0inv = u32::from_le_bytes(blob[4..8].try_into().unwrap());
        assert_eq!(n0.wrapping_mul(n0inv), u32::MAX);
    }

    #[test]
    fn key_round_trips_through_pkcs8() {
        let key = AdbKey::generate().unwrap();
        let der = key.to_pkcs8_der().unwrap();
        let loaded = AdbKey::from_pkcs8_der(&der).unwrap();
        assert_eq!(key.fingerprint(), loaded.fingerprint());
    }
}
