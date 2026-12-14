//! Persistent identity and pin store for the desktop daemon.
//!
//! The default backend is the OS keyring (Windows Credential Manager, Secret
//! Service, macOS Keychain). Setting `LINKFORGE_STATE_DIR` selects a portable
//! directory instead: it is useful for a USB install and for tests. Both backends
//! store the same JSON values.

use core_crypto::{CryptoError, DeviceIdentity};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const SERVICE: &str = "linkforge-daemon";
const IDENTITY_SLOT: &str = "identity";
const PINS_SLOT: &str = "pins";
const SETTINGS_SLOT: &str = "settings";

/// One paired phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinRecord {
    /// Peer short device id.
    pub peer_id: String,
    /// Full certificate fingerprint (64 hex characters).
    pub peer_fingerprint: String,
    /// Peer display name at pairing time.
    pub peer_name: String,
    /// Tier at pairing time (`base` or `pro`).
    pub tier: String,
    /// Unix seconds when the pin was created.
    pub paired_at_unix: i64,
    /// Last successful address.
    pub last_address: String,
    /// Last successful UDP port.
    pub last_port: u16,
}

/// One app whose notifications stay hidden on this desktop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutedApp {
    /// Package name.
    pub package: String,
    /// App name, for the list in the settings.
    pub name: String,
}

/// Choices the user made on this desktop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Send text copied here to the phone, and accept text from it.
    pub clipboard: bool,
    /// Apps whose notifications stay hidden.
    pub muted_apps: Vec<MutedApp>,
    /// Language code picked by the user; empty follows the system.
    pub language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            clipboard: true,
            muted_apps: Vec::new(),
            language: String::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// OS keyring failure.
    #[error("keyring: {0}")]
    Keyring(#[from] keyring::Error),
    /// Filesystem failure.
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// JSON encode/decode failure.
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    /// Identity could not be rebuilt.
    #[error("identity: {0}")]
    Identity(#[from] CryptoError),
    /// Portable directory is not usable.
    #[error("state directory: {0}")]
    StateDir(String),
    /// Stored value is not valid hex or JSON.
    #[error("corrupt store: {0}")]
    Corrupt(String),
}

enum Backend {
    Keyring,
    Directory(PathBuf),
}

/// Identity and pin persistence.
pub struct Store {
    backend: Backend,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mode = match self.backend {
            Backend::Keyring => "keyring",
            Backend::Directory(_) => "directory",
        };
        f.debug_struct("Store").field("backend", &mode).finish()
    }
}

#[derive(Serialize, Deserialize)]
struct IdentityJson {
    pkcs8: String,
    cert: String,
}

impl Store {
    /// Open the default backend, or the portable directory named by
    /// `LINKFORGE_STATE_DIR`.
    pub fn open() -> Result<Self, StoreError> {
        match std::env::var_os("LINKFORGE_STATE_DIR") {
            Some(dir) => Self::at(PathBuf::from(dir)),
            None => Ok(Self {
                backend: Backend::Keyring,
            }),
        }
    }

    /// Open a portable store in `directory`.
    pub fn at(directory: PathBuf) -> Result<Self, StoreError> {
        std::fs::create_dir_all(&directory)?;
        if !directory.is_dir() {
            return Err(StoreError::StateDir(directory.display().to_string()));
        }
        restrict(&directory)?;
        Ok(Self {
            backend: Backend::Directory(directory),
        })
    }

    /// Load the desktop identity, if one was stored.
    pub fn load_identity(&self) -> Result<Option<DeviceIdentity>, StoreError> {
        let Some(raw) = self.get(IDENTITY_SLOT, "identity.json")? else {
            return Ok(None);
        };
        let json: IdentityJson =
            serde_json::from_str(&raw).map_err(|err| StoreError::Corrupt(err.to_string()))?;
        let pkcs8 = hex::decode(&json.pkcs8).map_err(|err| StoreError::Corrupt(err.to_string()))?;
        let cert = hex::decode(&json.cert).map_err(|err| StoreError::Corrupt(err.to_string()))?;
        Ok(Some(DeviceIdentity::from_stored(&pkcs8, &cert)?))
    }

    /// Store the desktop identity.
    pub fn save_identity(&self, identity: &DeviceIdentity) -> Result<(), StoreError> {
        let json = IdentityJson {
            pkcs8: hex::encode(identity.pkcs8_der()),
            cert: hex::encode(identity.cert_der().as_ref()),
        };
        self.put(
            IDENTITY_SLOT,
            "identity.json",
            &serde_json::to_string(&json)?,
        )
    }

    /// Load all pins. A missing value means no phones are paired.
    pub fn load_pins(&self) -> Result<Vec<PinRecord>, StoreError> {
        match self.get(PINS_SLOT, "pins.json")? {
            None => Ok(Vec::new()),
            Some(raw) => {
                serde_json::from_str(&raw).map_err(|err| StoreError::Corrupt(err.to_string()))
            }
        }
    }

    /// Replace the pin list.
    pub fn save_pins(&self, pins: &[PinRecord]) -> Result<(), StoreError> {
        self.put(PINS_SLOT, "pins.json", &serde_json::to_string(pins)?)
    }

    /// Load the desktop settings; a missing value means the defaults.
    pub fn load_settings(&self) -> Result<Settings, StoreError> {
        match self.get(SETTINGS_SLOT, "settings.json")? {
            None => Ok(Settings::default()),
            Some(raw) => {
                serde_json::from_str(&raw).map_err(|err| StoreError::Corrupt(err.to_string()))
            }
        }
    }

    /// Replace the desktop settings.
    pub fn save_settings(&self, settings: &Settings) -> Result<(), StoreError> {
        self.put(
            SETTINGS_SLOT,
            "settings.json",
            &serde_json::to_string(settings)?,
        )
    }

    fn get(&self, slot: &str, file: &str) -> Result<Option<String>, StoreError> {
        match &self.backend {
            Backend::Keyring => {
                let entry = keyring::Entry::new(SERVICE, slot)?;
                match entry.get_password() {
                    Ok(value) => Ok(Some(value)),
                    Err(keyring::Error::NoEntry) => Ok(None),
                    Err(err) => Err(StoreError::Keyring(err)),
                }
            }
            Backend::Directory(dir) => {
                let path = dir.join(file);
                match std::fs::read_to_string(path) {
                    Ok(value) => Ok(Some(value)),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(err) => Err(StoreError::Io(err)),
                }
            }
        }
    }

    fn put(&self, slot: &str, file: &str, value: &str) -> Result<(), StoreError> {
        match &self.backend {
            Backend::Keyring => {
                let entry = keyring::Entry::new(SERVICE, slot)?;
                entry.set_password(value)?;
                Ok(())
            }
            Backend::Directory(dir) => {
                let path = dir.join(file);
                std::fs::write(&path, value)?;
                restrict(&path)?;
                Ok(())
            }
        }
    }
}

#[cfg(unix)]
fn restrict(path: &Path) -> Result<(), StoreError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if path.is_dir() { 0o700 } else { 0o600 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict(path: &Path) -> Result<(), StoreError> {
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_pins_round_trip_in_portable_mode() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf()).unwrap();
        assert!(store.load_identity().unwrap().is_none());

        let identity = DeviceIdentity::generate("Desktop").unwrap();
        store.save_identity(&identity).unwrap();
        let loaded = store.load_identity().unwrap().unwrap();
        assert_eq!(loaded.fingerprint(), identity.fingerprint());
        assert_eq!(loaded.device_id(), identity.device_id());

        let pin = PinRecord {
            peer_id: "00ff11aa".to_owned(),
            peer_fingerprint: "a".repeat(64),
            peer_name: "Phone".to_owned(),
            tier: "base".to_owned(),
            paired_at_unix: 1_700_000_000,
            last_address: "192.168.1.7".to_owned(),
            last_port: 51_234,
        };
        store.save_pins(std::slice::from_ref(&pin)).unwrap();
        assert_eq!(store.load_pins().unwrap(), vec![pin]);
    }

    #[test]
    fn settings_start_with_defaults_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf()).unwrap();
        assert_eq!(store.load_settings().unwrap(), Settings::default());
        let settings = Settings {
            clipboard: false,
            language: "de".to_owned(),
            muted_apps: vec![MutedApp {
                package: "com.example".to_owned(),
                name: "Example".to_owned(),
            }],
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings().unwrap(), settings);
    }
}
