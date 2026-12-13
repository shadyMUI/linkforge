//! QR pairing payload (ARCHITECTURE §4.2).
//!
//! Canonical form is the `linkforge://pair?...` URI. The same fields are also
//! encodable as CBOR for future transports.

use crate::{CryptoError, Fingerprint, FINGERPRINT_HEX_LEN};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::net::IpAddr;
use std::time::Duration;
use url::Url;
use zeroize::Zeroizing;

/// Length of the one-time pairing secret in bytes (128 bits).
pub const PAIRING_SECRET_LEN: usize = 16;

/// Lifetime of a pairing secret.
pub const QR_TTL: Duration = Duration::from_secs(120);

/// Scheme of the pairing URI.
pub const PAIRING_SCHEME: &str = "linkforge";

/// Host component of the pairing URI.
pub const PAIRING_HOST: &str = "pair";

/// The one-time 128-bit pairing token.
///
/// Wiped on drop and never included in `Debug` output.
pub struct PairSecret(Zeroizing<[u8; PAIRING_SECRET_LEN]>);

impl PairSecret {
    /// Generate a fresh secret from the OS-backed thread RNG.
    #[must_use]
    pub fn generate() -> Self {
        Self(Zeroizing::new(rand::random::<[u8; PAIRING_SECRET_LEN]>()))
    }

    /// Wrap raw secret bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; PAIRING_SECRET_LEN]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// Parse the base64url form used in the QR payload.
    pub fn from_base64url(value: &str) -> Result<Self, CryptoError> {
        let decoded = URL_SAFE_NO_PAD
            .decode(value)
            .map_err(|_| CryptoError::InvalidSecret)?;
        let bytes: [u8; PAIRING_SECRET_LEN] = decoded
            .try_into()
            .map_err(|_| CryptoError::InvalidSecret)?;
        Ok(Self::from_bytes(bytes))
    }

    /// Base64url form without padding.
    #[must_use]
    pub fn to_base64url(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0.as_ref())
    }

    /// Raw secret bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; PAIRING_SECRET_LEN] {
        &self.0
    }
}

impl Clone for PairSecret {
    fn clone(&self) -> Self {
        Self(Zeroizing::new(*self.0))
    }
}

impl fmt::Debug for PairSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairSecret(redacted)")
    }
}

/// The content of a pairing QR code.
#[derive(Clone)]
pub struct PairingPayload {
    /// Desktop LAN address the phone should dial.
    pub ip: IpAddr,
    /// Desktop QUIC UDP port.
    pub port: u16,
    /// Desktop certificate fingerprint.
    pub fingerprint: Fingerprint,
    /// One-time pairing secret.
    pub secret: PairSecret,
    /// Protocol major version, always 1 for this build.
    pub version: u8,
    /// Desktop short device id.
    pub device_id: String,
    /// Desktop display name.
    pub device_name: String,
}

impl PairingPayload {
    /// Build a payload, validating every field the parser will validate.
    pub fn new(
        ip: IpAddr,
        port: u16,
        fingerprint: Fingerprint,
        secret: PairSecret,
        device_id: String,
        device_name: String,
    ) -> Result<Self, CryptoError> {
        let payload = Self {
            ip,
            port,
            fingerprint,
            secret,
            version: 1,
            device_id,
            device_name,
        };
        payload.validate()?;
        Ok(payload)
    }

    /// Check the invariants of §4.2.
    pub fn validate(&self) -> Result<(), CryptoError> {
        if self.version != 1 {
            return Err(CryptoError::InvalidPairing(format!(
                "unsupported protocol version {}",
                self.version
            )));
        }
        if self.port == 0 {
            return Err(CryptoError::InvalidPairing("port must not be zero".into()));
        }
        if !is_lan_address(self.ip) {
            return Err(CryptoError::InvalidPairing(
                "address is not on the local network".into(),
            ));
        }
        if self.device_id.len() != 8 || hex::decode(&self.device_id).is_err() {
            return Err(CryptoError::InvalidPairing(
                "device id must be 8 hex characters".into(),
            ));
        }
        if self.device_name.is_empty() || self.device_name.len() > 64 {
            return Err(CryptoError::InvalidPairing(
                "device name must be 1..=64 bytes".into(),
            ));
        }
        Ok(())
    }

    /// Encode the canonical QR URI.
    pub fn encode_uri(&self) -> Result<String, CryptoError> {
        self.validate()?;
        let mut url = Url::parse(&format!("{PAIRING_SCHEME}://{PAIRING_HOST}"))
            .map_err(|err| CryptoError::InvalidPairing(err.to_string()))?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("ip", &self.ip.to_string());
            query.append_pair("port", &self.port.to_string());
            query.append_pair("fp", &self.fingerprint.to_hex());
            query.append_pair("secret", &self.secret.to_base64url());
            query.append_pair("v", &self.version.to_string());
            query.append_pair("id", &self.device_id);
            query.append_pair("name", &self.device_name);
        }
        Ok(url.into())
    }

    /// Parse and validate a QR URI.
    pub fn parse_uri(value: &str) -> Result<Self, CryptoError> {
        let url = Url::parse(value).map_err(|err| CryptoError::InvalidPairing(err.to_string()))?;
        if url.scheme() != PAIRING_SCHEME || !url.host_str().is_some_and(|h| h == PAIRING_HOST) {
            return Err(CryptoError::InvalidPairing(
                "expected linkforge://pair".into(),
            ));
        }

        let mut ip = None;
        let mut port = None;
        let mut fp = None;
        let mut secret = None;
        let mut version = None;
        let mut device_id = None;
        let mut device_name = None;

        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "ip" => {
                    ip = Some(
                        value
                            .parse::<IpAddr>()
                            .map_err(|_| CryptoError::InvalidPairing("bad ip".into()))?,
                    );
                }
                "port" => {
                    port = Some(
                        value
                            .parse::<u16>()
                            .map_err(|_| CryptoError::InvalidPairing("bad port".into()))?,
                    );
                }
                "fp" => {
                    if value.len() != FINGERPRINT_HEX_LEN {
                        return Err(CryptoError::InvalidPairing("bad fingerprint".into()));
                    }
                    fp = Some(Fingerprint::from_hex(&value)?);
                }
                "secret" => secret = Some(PairSecret::from_base64url(&value)?),
                "v" => {
                    version = Some(
                        value
                            .parse::<u8>()
                            .map_err(|_| CryptoError::InvalidPairing("bad version".into()))?,
                    );
                }
                "id" => device_id = Some(value.into_owned()),
                "name" => device_name = Some(value.into_owned()),
                _ => {}
            }
        }

        let payload = Self {
            ip: ip.ok_or_else(|| CryptoError::InvalidPairing("missing ip".into()))?,
            port: port.ok_or_else(|| CryptoError::InvalidPairing("missing port".into()))?,
            fingerprint: fp.ok_or_else(|| CryptoError::InvalidPairing("missing fp".into()))?,
            secret: secret.ok_or_else(|| CryptoError::InvalidPairing("missing secret".into()))?,
            version: version.ok_or_else(|| CryptoError::InvalidPairing("missing v".into()))?,
            device_id: device_id
                .ok_or_else(|| CryptoError::InvalidPairing("missing id".into()))?,
            device_name: device_name
                .ok_or_else(|| CryptoError::InvalidPairing("missing name".into()))?,
        };
        payload.validate()?;
        Ok(payload)
    }

    /// Encode as CBOR (same fields, byte-for-byte semantics).
    pub fn to_cbor(&self) -> Result<Vec<u8>, CryptoError> {
        self.validate()?;
        let wire = PairingWire {
            ip: self.ip.to_string(),
            port: self.port,
            fp: self.fingerprint.to_hex(),
            secret: self.secret.to_base64url(),
            v: self.version,
            id: self.device_id.clone(),
            name: self.device_name.clone(),
        };
        let mut out = Vec::new();
        ciborium::into_writer(&wire, &mut out)
            .map_err(|err| CryptoError::Cbor(err.to_string()))?;
        Ok(out)
    }

    /// Decode a CBOR pairing payload.
    pub fn from_cbor(bytes: &[u8]) -> Result<Self, CryptoError> {
        let wire: PairingWire = ciborium::from_reader(bytes)
            .map_err(|err| CryptoError::Cbor(err.to_string()))?;
        let payload = Self {
            ip: wire
                .ip
                .parse()
                .map_err(|_| CryptoError::InvalidPairing("bad ip".into()))?,
            port: wire.port,
            fingerprint: Fingerprint::from_hex(&wire.fp)?,
            secret: PairSecret::from_base64url(&wire.secret)?,
            version: wire.v,
            device_id: wire.id,
            device_name: wire.name,
        };
        payload.validate()?;
        Ok(payload)
    }
}

impl fmt::Debug for PairingPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingPayload")
            .field("ip", &self.ip)
            .field("port", &self.port)
            .field("fingerprint", &self.fingerprint)
            .field("secret", &"redacted")
            .field("version", &self.version)
            .field("device_id", &self.device_id)
            .field("device_name", &self.device_name)
            .finish()
    }
}

#[derive(Serialize, Deserialize)]
struct PairingWire {
    ip: String,
    port: u16,
    fp: String,
    secret: String,
    v: u8,
    id: String,
    name: String,
}

/// True for addresses a LinkForge peer may dial: private, link-local or
/// loopback (USB loopback and local development). Public addresses are refused.
#[must_use]
pub fn is_lan_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_unique_local() || v6.is_unicast_link_local() || v6.is_loopback()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload() -> PairingPayload {
        PairingPayload::new(
            "192.168.1.20".parse().unwrap(),
            51_234,
            Fingerprint::of_cert_der(b"desktop cert"),
            PairSecret::from_bytes([7u8; PAIRING_SECRET_LEN]),
            "00ff11aa".to_owned(),
            "Battlestation".to_owned(),
        )
        .unwrap()
    }

    #[test]
    fn uri_round_trip() {
        let original = payload();
        let uri = original.encode_uri().unwrap();
        assert!(uri.starts_with("linkforge://pair?"));
        let parsed = PairingPayload::parse_uri(&uri).unwrap();
        assert_eq!(parsed.ip, original.ip);
        assert_eq!(parsed.port, original.port);
        assert_eq!(parsed.fingerprint, original.fingerprint);
        assert_eq!(parsed.secret.as_bytes(), original.secret.as_bytes());
        assert_eq!(parsed.device_id, original.device_id);
        assert_eq!(parsed.device_name, original.device_name);
        assert!(uri.contains(&format!("secret={}", original.secret.to_base64url())));
    }

    #[test]
    fn cbor_round_trip() {
        let original = payload();
        let bytes = original.to_cbor().unwrap();
        let parsed = PairingPayload::from_cbor(&bytes).unwrap();
        assert_eq!(parsed.port, original.port);
        assert_eq!(parsed.fingerprint, original.fingerprint);
        assert_eq!(parsed.secret.as_bytes(), original.secret.as_bytes());
    }

    #[test]
    fn rejects_public_address() {
        let err = PairingPayload::new(
            "8.8.8.8".parse().unwrap(),
            5000,
            Fingerprint::of_cert_der(b"x"),
            PairSecret::generate(),
            "00ff11aa".to_owned(),
            "x".to_owned(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("local network"));
    }

    #[test]
    fn rejects_wrong_scheme_and_missing_fields() {
        assert!(PairingPayload::parse_uri("https://pair?ip=1.2.3.4").is_err());
        assert!(PairingPayload::parse_uri("linkforge://pair?ip=192.168.1.2").is_err());
    }

    #[test]
    fn rejects_bad_secret_length() {
        assert!(PairSecret::from_base64url("AAAA").is_err());
    }

    #[test]
    fn lan_classification() {
        assert!(is_lan_address("192.168.0.10".parse().unwrap()));
        assert!(is_lan_address("10.1.2.3".parse().unwrap()));
        assert!(is_lan_address("169.254.10.10".parse().unwrap()));
        assert!(is_lan_address("127.0.0.1".parse().unwrap()));
        assert!(is_lan_address("fd00::1".parse().unwrap()));
        assert!(!is_lan_address("1.1.1.1".parse().unwrap()));
        assert!(!is_lan_address("2001:4860:4860::8888".parse().unwrap()));
    }

    #[test]
    fn debug_hides_secret() {
        let text = format!("{:?}", payload());
        assert!(text.contains("redacted"));
        assert!(!text.contains(&payload().secret.to_base64url()));
    }
}
