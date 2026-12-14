//! rustls certificate verifiers with a single pinned fingerprint.
//!
//! Standard web PKI is never used. `verify_server_cert` / `verify_client_cert`
//! compare `sha256(cert_der)` to the pinned value and reject any intermediate
//! certificate. Handshake signatures (Ed25519) are still verified by rustls so
//! a peer cannot prove possession of a certificate it merely copied.

use crate::{CryptoError, Fingerprint};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::WebPkiSupportedAlgorithms;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{CertificateError, DigitallySignedStruct, DistinguishedName, SignatureScheme};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use std::fmt;
use std::sync::{Arc, Mutex};

fn algorithms() -> WebPkiSupportedAlgorithms {
    crate::crypto_provider().signature_verification_algorithms
}

fn pin_error() -> rustls::Error {
    rustls::Error::InvalidCertificate(CertificateError::Other(rustls::OtherError(Arc::new(
        PinError,
    ))))
}

#[derive(Debug)]
struct PinError;

impl fmt::Display for PinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("certificate fingerprint is not pinned")
    }
}

impl std::error::Error for PinError {}

/// Verifies the desktop's certificate on the phone (and on any client).
#[derive(Clone)]
pub struct PinnedServerVerifier {
    expected: Fingerprint,
    algs: WebPkiSupportedAlgorithms,
}

impl PinnedServerVerifier {
    /// Pin one certificate fingerprint.
    #[must_use]
    pub fn new(expected: Fingerprint) -> Self {
        Self {
            expected,
            algs: algorithms(),
        }
    }

    /// The fingerprint this verifier accepts.
    #[must_use]
    pub const fn expected(&self) -> Fingerprint {
        self.expected
    }
}

impl fmt::Debug for PinnedServerVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedServerVerifier")
            .field("expected", &self.expected)
            .finish_non_exhaustive()
    }
}

impl ServerCertVerifier for PinnedServerVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if !intermediates.is_empty() {
            return Err(rustls::Error::General(
                "LinkForge certificates must be self-signed".into(),
            ));
        }
        if Fingerprint::of_cert_der(end_entity.as_ref()) != self.expected {
            return Err(pin_error());
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

/// Verifies the phone's certificate on the desktop when the fingerprint is
/// already pinned.
#[derive(Clone)]
pub struct PinnedClientVerifier {
    expected: Fingerprint,
    algs: WebPkiSupportedAlgorithms,
    hints: Vec<DistinguishedName>,
}

impl PinnedClientVerifier {
    /// Pin one certificate fingerprint.
    #[must_use]
    pub fn new(expected: Fingerprint) -> Self {
        Self {
            expected,
            algs: algorithms(),
            hints: Vec::new(),
        }
    }
}

impl fmt::Debug for PinnedClientVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedClientVerifier")
            .field("expected", &self.expected)
            .finish_non_exhaustive()
    }
}

impl ClientCertVerifier for PinnedClientVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &self.hints
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        if !intermediates.is_empty() {
            return Err(rustls::Error::General(
                "LinkForge certificates must be self-signed".into(),
            ));
        }
        if Fingerprint::of_cert_der(end_entity.as_ref()) != self.expected {
            return Err(pin_error());
        }
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }
}

/// Accepts pinned client certificates, and any certificate while a pairing
/// window is open (the QR secret is checked in the application handshake).
///
/// The daemon adds a fingerprint after a successful pairing and closes the
/// window, so later connections must match a pin.
#[derive(Clone)]
pub struct PairingAwareClientVerifier {
    pinned: Arc<Mutex<Vec<Fingerprint>>>,
    pairing_open: Arc<std::sync::atomic::AtomicBool>,
    seen: Arc<Mutex<Option<Fingerprint>>>,
    algs: WebPkiSupportedAlgorithms,
    hints: Vec<DistinguishedName>,
}

impl PairingAwareClientVerifier {
    /// Create a verifier with an initial set of pins.
    #[must_use]
    pub fn new(pinned: Vec<Fingerprint>) -> Self {
        Self {
            pinned: Arc::new(Mutex::new(pinned)),
            pairing_open: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            seen: Arc::new(Mutex::new(None)),
            algs: algorithms(),
            hints: Vec::new(),
        }
    }

    /// Allow any self-signed client certificate until the window closes.
    pub fn set_pairing_open(&self, open: bool) {
        self.pairing_open
            .store(open, std::sync::atomic::Ordering::SeqCst);
    }

    /// Add a pin after a successful pairing.
    pub fn add(&self, fingerprint: Fingerprint) {
        if let Ok(mut pins) = self.pinned.lock() {
            if !pins.contains(&fingerprint) {
                pins.push(fingerprint);
            }
        }
    }

    /// Forget a pin. The peer needs a new pairing window afterwards.
    pub fn remove(&self, fingerprint: &Fingerprint) {
        if let Ok(mut pins) = self.pinned.lock() {
            pins.retain(|pin| pin != fingerprint);
        }
    }

    /// Fingerprint offered by the last TLS client, if any.
    #[must_use]
    pub fn seen(&self) -> Option<Fingerprint> {
        self.seen.lock().ok().and_then(|guard| *guard)
    }
}

impl fmt::Debug for PairingAwareClientVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingAwareClientVerifier")
            .field("seen", &self.seen())
            .finish_non_exhaustive()
    }
}

impl ClientCertVerifier for PairingAwareClientVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &self.hints
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        if !intermediates.is_empty() {
            return Err(rustls::Error::General(
                "LinkForge certificates must be self-signed".into(),
            ));
        }
        let fingerprint = Fingerprint::of_cert_der(end_entity.as_ref());
        let pairing = self
            .pairing_open
            .load(std::sync::atomic::Ordering::SeqCst);
        if !pairing {
            let known = self
                .pinned
                .lock()
                .map_err(|_| rustls::Error::General("verifier lock poisoned".into()))?
                .contains(&fingerprint);
            if !known {
                return Err(pin_error());
            }
        }
        let mut guard = self
            .seen
            .lock()
            .map_err(|_| rustls::Error::General("verifier lock poisoned".into()))?;
        *guard = Some(fingerprint);
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }
}

/// Accepts the first certificate of a pairing attempt and records its
/// fingerprint, so the desktop can show "Phone X wants to pair".
///
/// When `required` is set, the verifier behaves like [`PinnedClientVerifier`].
#[derive(Clone)]
pub struct CapturingClientVerifier {
    required: Option<Fingerprint>,
    seen: Arc<Mutex<Option<Fingerprint>>>,
    algs: WebPkiSupportedAlgorithms,
    hints: Vec<DistinguishedName>,
}

impl CapturingClientVerifier {
    /// Create a verifier that records the presented fingerprint.
    #[must_use]
    pub fn new(required: Option<Fingerprint>) -> Self {
        Self {
            required,
            seen: Arc::new(Mutex::new(None)),
            algs: algorithms(),
            hints: Vec::new(),
        }
    }

    /// Fingerprint offered by the peer, if any.
    #[must_use]
    pub fn seen(&self) -> Option<Fingerprint> {
        self.seen.lock().ok().and_then(|guard| *guard)
    }

    /// Verify that the recorded fingerprint can be pinned.
    pub fn captured(&self) -> Result<Fingerprint, CryptoError> {
        self.seen()
            .ok_or_else(|| CryptoError::InvalidPairing("no client certificate presented".into()))
    }
}

impl fmt::Debug for CapturingClientVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CapturingClientVerifier")
            .field("required", &self.required)
            .field("seen", &self.seen())
            .finish_non_exhaustive()
    }
}

impl ClientCertVerifier for CapturingClientVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &self.hints
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        if !intermediates.is_empty() {
            return Err(rustls::Error::General(
                "LinkForge certificates must be self-signed".into(),
            ));
        }
        let fingerprint = Fingerprint::of_cert_der(end_entity.as_ref());
        if let Some(required) = self.required {
            if fingerprint != required {
                return Err(pin_error());
            }
        }
        let mut guard = self
            .seen
            .lock()
            .map_err(|_| rustls::Error::General("verifier lock poisoned".into()))?;
        *guard = Some(fingerprint);
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_server_verifier_exposes_pin() {
        let fp = Fingerprint::of_cert_der(b"cert");
        let verifier = PinnedServerVerifier::new(fp);
        assert_eq!(verifier.expected(), fp);
        assert!(format!("{verifier:?}").contains(&fp.to_hex()));
        assert!(!verifier.supported_verify_schemes().is_empty());
    }

    #[test]
    fn pairing_aware_verifier_gates_on_pins_and_window() {
        use crate::DeviceIdentity;
        use std::time::Duration;

        let phone = DeviceIdentity::generate("Phone").unwrap();
        let other = DeviceIdentity::generate("Other").unwrap();
        let now = UnixTime::since_unix_epoch(Duration::from_secs(1_700_000_000));
        let verifier = PairingAwareClientVerifier::new(Vec::new());

        assert!(verifier
            .verify_client_cert(phone.cert_der(), &[], now)
            .is_err());

        verifier.set_pairing_open(true);
        assert!(verifier
            .verify_client_cert(phone.cert_der(), &[], now)
            .is_ok());
        assert_eq!(verifier.seen(), Some(phone.fingerprint()));

        verifier.set_pairing_open(false);
        verifier.add(phone.fingerprint());
        assert!(verifier
            .verify_client_cert(phone.cert_der(), &[], now)
            .is_ok());
        assert!(verifier
            .verify_client_cert(other.cert_der(), &[], now)
            .is_err());
    }

    #[test]
    fn capturing_verifier_starts_empty() {
        let verifier = CapturingClientVerifier::new(None);
        assert!(verifier.seen().is_none());
        assert!(verifier.captured().is_err());
    }

    #[test]
    fn ed25519_scheme_is_supported_by_the_provider() {
        let verifier = PinnedClientVerifier::new(Fingerprint::of_cert_der(b"cert"));
        assert!(verifier
            .supported_verify_schemes()
            .contains(&SignatureScheme::ED25519));
    }
}
