//! Persistent Ed25519 identity and self-signed X.509 certificate.
//!
//! The certificate is only ever presented to a LinkForge peer, and the peer
//! accepts it only if `sha256(cert_der)` matches a pinned fingerprint. No CA,
//! no hostname validation, no web PKI.

use crate::{CryptoError, Fingerprint};
use rcgen::{
    CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    PKCS_ED25519,
};
use rustls::sign::CertifiedKey;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use std::fmt;
use std::sync::Arc;

/// Length of a device id in hex characters.
pub const DEVICE_ID_LEN: usize = 8;

/// A device's long-term identity.
///
/// The private key stays in memory and is wiped when the identity is dropped;
/// persistence is the caller's job (OS keyring on desktop, Keystore-backed file
/// on Android).
pub struct DeviceIdentity {
    key_pair: KeyPair,
    cert_der: CertificateDer<'static>,
    fingerprint: Fingerprint,
    device_id: String,
}

impl DeviceIdentity {
    /// Generate a fresh Ed25519 identity with a new self-signed certificate.
    pub fn generate(display_name: &str) -> Result<Self, CryptoError> {
        let key_pair = KeyPair::generate_for(&PKCS_ED25519)?;
        let device_id = derive_device_id(key_pair.public_key_raw());

        let mut params = CertificateParams::new(Vec::<String>::new())?;
        params
            .distinguished_name
            .push(DnType::CommonName, format!("linkforge-{device_id}"));
        let organization = if display_name.trim().is_empty() {
            "LinkForge".to_owned()
        } else {
            display_name.trim().chars().take(64).collect()
        };
        params
            .distinguished_name
            .push(DnType::OrganizationName, organization);
        params.is_ca = IsCa::NoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![
            ExtendedKeyUsagePurpose::ServerAuth,
            ExtendedKeyUsagePurpose::ClientAuth,
        ];
        params.not_before = rcgen::date_time_ymd(2024, 1, 1);
        params.not_after = rcgen::date_time_ymd(2044, 1, 1);

        let certificate = params.self_signed(&key_pair)?;
        let cert_der = certificate.der().clone();
        let fingerprint = Fingerprint::of_cert_der(cert_der.as_ref());

        Ok(Self {
            key_pair,
            cert_der,
            fingerprint,
            device_id,
        })
    }

    /// Rebuild an identity from stored PKCS#8 DER and certificate DER.
    pub fn from_stored(pkcs8_der: &[u8], cert_der: &[u8]) -> Result<Self, CryptoError> {
        if pkcs8_der.is_empty() || cert_der.is_empty() {
            return Err(CryptoError::InvalidIdentity("empty key or certificate".into()));
        }
        let key_der = PrivatePkcs8KeyDer::from(pkcs8_der.to_vec());
        let key_pair = KeyPair::from_pkcs8_der_and_sign_algo(&key_der, &PKCS_ED25519)
            .map_err(|err| CryptoError::InvalidIdentity(err.to_string()))?;

        let cert = CertificateDer::from(cert_der.to_vec());
        let fingerprint = Fingerprint::of_cert_der(cert.as_ref());
        let device_id = derive_device_id(key_pair.public_key_raw());

        Ok(Self {
            key_pair,
            cert_der: cert,
            fingerprint,
            device_id,
        })
    }

    /// PKCS#8 DER of the private key, for the platform key store.
    #[must_use]
    pub fn pkcs8_der(&self) -> Vec<u8> {
        self.key_pair.serialize_der()
    }

    /// Certificate DER, for the platform key store and for pinning.
    #[must_use]
    pub fn cert_der(&self) -> &CertificateDer<'static> {
        &self.cert_der
    }

    /// SHA-256 fingerprint of the certificate.
    #[must_use]
    pub const fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    /// Eight hex character device id derived from the public key.
    #[must_use]
    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    /// Raw 32-byte Ed25519 public key.
    #[must_use]
    pub fn public_key_raw(&self) -> &[u8] {
        self.key_pair.public_key_raw()
    }

    /// Private key in the form rustls expects.
    #[must_use]
    pub fn private_key_der(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_pair.serialize_der()))
    }

    /// Build the rustls `CertifiedKey` for a TLS handshake.
    pub fn certified_key(&self) -> Result<CertifiedKey, CryptoError> {
        let provider = crate::crypto_provider();
        let signing_key = provider
            .key_provider
            .load_private_key(self.private_key_der())?;
        Ok(CertifiedKey::new(
            vec![self.cert_der.clone()],
            Arc::clone(&signing_key),
        ))
    }
}

impl fmt::Debug for DeviceIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceIdentity")
            .field("device_id", &self.device_id)
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

fn derive_device_id(public_key: &[u8]) -> String {
    let digest = Sha256::digest(public_key);
    hex::encode(&digest[..DEVICE_ID_LEN / 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_distinct_identities() {
        let first = DeviceIdentity::generate("Desktop").unwrap();
        let second = DeviceIdentity::generate("Phone").unwrap();
        assert_ne!(first.device_id(), second.device_id());
        assert_ne!(first.fingerprint(), second.fingerprint());
        assert_eq!(first.device_id().len(), DEVICE_ID_LEN);
        assert_eq!(first.public_key_raw().len(), 32);
        assert!(!first.cert_der().as_ref().is_empty());
        assert_eq!(
            first.fingerprint(),
            Fingerprint::of_cert_der(first.cert_der().as_ref())
        );
    }

    #[test]
    fn reload_from_stored_key_and_cert() {
        let identity = DeviceIdentity::generate("Desktop").unwrap();
        let pkcs8 = identity.pkcs8_der();
        let cert = identity.cert_der().as_ref().to_vec();
        let reloaded = DeviceIdentity::from_stored(&pkcs8, &cert).unwrap();
        assert_eq!(reloaded.fingerprint(), identity.fingerprint());
        assert_eq!(reloaded.device_id(), identity.device_id());
        assert_eq!(reloaded.public_key_raw(), identity.public_key_raw());
    }

    #[test]
    fn rejects_empty_stored_identity() {
        assert!(DeviceIdentity::from_stored(&[], &[]).is_err());
    }

    #[test]
    fn certified_key_is_built() {
        let identity = DeviceIdentity::generate("Desktop").unwrap();
        let key = identity.certified_key().unwrap();
        assert_eq!(key.cert.len(), 1);
        assert_eq!(key.cert[0], *identity.cert_der());
    }
}
