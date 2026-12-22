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
            Backend::Keyring => read_value(&Keyring(SERVICE), slot),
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
            Backend::Keyring => write_value(&Keyring(SERVICE), slot, value),
            Backend::Directory(dir) => {
                let path = dir.join(file);
                std::fs::write(&path, value)?;
                restrict(&path)?;
                Ok(())
            }
        }
    }
}

/// Longest value of one keyring entry, in UTF-16 units. The Windows Credential
/// Manager stops at 2560 bytes: about five paired phones.
const ENTRY_UNITS: usize = 1200;

/// Start of an entry whose value is split over several others.
const PARTS_PREFIX: &str = "parts:";

/// Named secrets, as the operating system stores them.
trait Entries {
    fn get(&self, name: &str) -> Result<Option<String>, StoreError>;
    fn set(&self, name: &str, value: &str) -> Result<(), StoreError>;
    fn remove(&self, name: &str) -> Result<(), StoreError>;
}

/// The OS keyring, with the service name of the entries.
struct Keyring(&'static str);

impl Entries for Keyring {
    fn get(&self, name: &str) -> Result<Option<String>, StoreError> {
        match keyring::Entry::new(self.0, name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(StoreError::Keyring(err)),
        }
    }

    fn set(&self, name: &str, value: &str) -> Result<(), StoreError> {
        Ok(keyring::Entry::new(self.0, name)?.set_password(value)?)
    }

    fn remove(&self, name: &str) -> Result<(), StoreError> {
        match keyring::Entry::new(self.0, name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(StoreError::Keyring(err)),
        }
    }
}

/// Where the parts of a long value are: which of the two sets, and how many.
#[derive(Clone, Copy)]
struct Parts {
    set: u8,
    count: usize,
}

impl Parts {
    fn parse(value: &str) -> Option<Self> {
        let (set, count) = value.strip_prefix(PARTS_PREFIX)?.split_once(':')?;
        Some(Self {
            set: set.parse().ok()?,
            count: count.parse().ok()?,
        })
    }

    fn names(self, slot: &str) -> impl Iterator<Item = String> + '_ {
        (0..self.count).map(move |index| format!("{slot}.{}.{index}", self.set))
    }
}

fn read_value(entries: &impl Entries, slot: &str) -> Result<Option<String>, StoreError> {
    let Some(value) = entries.get(slot)? else {
        return Ok(None);
    };
    let Some(parts) = Parts::parse(&value) else {
        return Ok(Some(value));
    };
    let mut joined = String::new();
    for name in parts.names(slot) {
        let part = entries
            .get(&name)?
            .ok_or_else(|| StoreError::Corrupt(format!("{name} is missing")))?;
        joined.push_str(&part);
    }
    Ok(Some(joined))
}

/// Store a value of any length.
///
/// A long value goes to the set of parts that is not in use, and the main entry
/// changes last. A crash in the middle therefore leaves the old value readable.
fn write_value(entries: &impl Entries, slot: &str, value: &str) -> Result<(), StoreError> {
    let old = entries.get(slot)?.as_deref().and_then(Parts::parse);
    if value.encode_utf16().count() <= ENTRY_UNITS {
        entries.set(slot, value)?;
    } else {
        let pieces = split_units(value, ENTRY_UNITS);
        let parts = Parts {
            set: u8::from(old.is_some_and(|old| old.set == 0)),
            count: pieces.len(),
        };
        for (name, piece) in parts.names(slot).zip(pieces) {
            entries.set(&name, piece)?;
        }
        entries.set(
            slot,
            &format!("{PARTS_PREFIX}{}:{}", parts.set, parts.count),
        )?;
    }
    if let Some(old) = old {
        for name in old.names(slot) {
            // The new value is already in place; a leftover part does no harm.
            if let Err(err) = entries.remove(&name) {
                tracing::debug!(%err, name, "cannot remove an old keyring part");
            }
        }
    }
    Ok(())
}

/// Cut `value` into pieces of at most `limit` UTF-16 units.
fn split_units(value: &str, limit: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut units = 0;
    for (index, ch) in value.char_indices() {
        if units + ch.len_utf16() > limit {
            pieces.push(&value[start..index]);
            start = index;
            units = 0;
        }
        units += ch.len_utf16();
    }
    pieces.push(&value[start..]);
    pieces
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
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    /// Entries with the size limit of the Windows Credential Manager.
    #[derive(Default)]
    struct Limited {
        values: RefCell<BTreeMap<String, String>>,
        fail_on: RefCell<Option<String>>,
    }

    impl Entries for Limited {
        fn get(&self, name: &str) -> Result<Option<String>, StoreError> {
            Ok(self.values.borrow().get(name).cloned())
        }

        fn set(&self, name: &str, value: &str) -> Result<(), StoreError> {
            let full = value.encode_utf16().count() * 2 > 2560;
            if full || self.fail_on.borrow().as_deref() == Some(name) {
                return Err(StoreError::Corrupt("too long".to_owned()));
            }
            self.values
                .borrow_mut()
                .insert(name.to_owned(), value.to_owned());
            Ok(())
        }

        fn remove(&self, name: &str) -> Result<(), StoreError> {
            self.values.borrow_mut().remove(name);
            Ok(())
        }
    }

    #[test]
    fn a_long_value_is_split_and_a_short_one_removes_the_parts() {
        let entries = Limited::default();
        let long = "phone \u{1F4F1} ".repeat(700);
        let longer = "tablet ".repeat(900);
        write_value(&entries, "pins", "short").unwrap();
        assert_eq!(read_value(&entries, "pins").unwrap().unwrap(), "short");
        write_value(&entries, "pins", &long).unwrap();
        assert_eq!(read_value(&entries, "pins").unwrap().unwrap(), long);
        write_value(&entries, "pins", &longer).unwrap();
        assert_eq!(read_value(&entries, "pins").unwrap().unwrap(), longer);
        write_value(&entries, "pins", "short").unwrap();
        assert_eq!(read_value(&entries, "pins").unwrap().unwrap(), "short");
        assert_eq!(entries.values.borrow().len(), 1);
    }

    #[test]
    fn a_write_that_fails_half_way_keeps_the_old_value() {
        let entries = Limited::default();
        let old = "old ".repeat(1000);
        write_value(&entries, "pins", &old).unwrap();
        *entries.fail_on.borrow_mut() = Some("pins.1.1".to_owned());
        assert!(write_value(&entries, "pins", &"new ".repeat(1000)).is_err());
        assert_eq!(read_value(&entries, "pins").unwrap().unwrap(), old);
    }

    #[test]
    #[ignore = "writes test entries to the keyring of this computer"]
    fn the_real_keyring_stores_a_long_value() {
        let entries = Keyring("linkforge-daemon-test");
        let long = "phone \u{1F4F1} ".repeat(700);
        write_value(&entries, "pins", &long).unwrap();
        let read = read_value(&entries, "pins").unwrap();
        write_value(&entries, "pins", "short").unwrap();
        entries.remove("pins").unwrap();
        assert_eq!(read.unwrap(), long);
        assert!(entries.get("pins.0.0").unwrap().is_none());
    }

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
