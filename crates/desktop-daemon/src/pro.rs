//! Pro Mode elevation over USB.
//!
//! The daemon opens the phone's ADB interface, authenticates with a local
//! RSA key, pushes the shell dex and starts it as UID 2000. Nothing leaves the
//! USB cable: no ADB server, no network.
//!
//! The key is generated once and stored next to the daemon state. The shell
//! token is fresh for every launch.

use adb_client::{AdbConnection, AdbKey, UsbTransport};
use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Name of the dex next to the daemon binary.
pub const DEX_FILE: &str = "linkforge-shell.dex";

/// File that holds the token of the running shell server.
pub const TOKEN_FILE: &str = "shell-token";

/// Marker for a token that the phone started itself through Shizuku.
const PHONE_TOKEN_FILE: &str = "shell-token-phone";

/// How long the phone may take to store the dex and start the shell server.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(60);

/// One successful elevation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elevation {
    /// Phone banner from the ADB handshake.
    pub banner: String,
    /// PID of the shell server on the phone.
    pub pid: u32,
    /// Token the shell server requires from the companion.
    pub token: String,
}

/// Push the dex and start the shell server.
pub async fn elevate(dex_path: &Path) -> Result<Elevation> {
    let dex = std::fs::read(dex_path).with_context(|| format!("read {}", dex_path.display()))?;
    if dex.is_empty() {
        return Err(anyhow!("{} is empty", dex_path.display()));
    }
    let key = load_or_create_key(&key_path()?)?;
    let transport = Box::new(
        UsbTransport::open()
            .await
            .map_err(|error| anyhow!("no USB ADB device: {error}"))?,
    );
    let mut connection = AdbConnection::connect(transport, &key, "linkforge@desktop")
        .await
        .map_err(|error| anyhow!("ADB handshake failed: {error}"))?;
    let banner = connection.banner().to_owned();
    let token = fresh_token();
    let launch = adb_client::bootstrap::elevate_detached(&mut connection, &dex, &token);
    let pid = tokio::time::timeout(LAUNCH_TIMEOUT, launch)
        .await
        .map_err(|_| anyhow!("shell server launch failed: the phone stopped answering"))?
        .map_err(|error| anyhow!("shell server launch failed: {error}"))?;
    save_token(&token)?;
    Ok(Elevation { banner, pid, token })
}

/// Store the shell token for the daemon process that starts the display.
pub fn save_token(token: &str) -> Result<()> {
    let dir = state_dir()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let path = dir.join(TOKEN_FILE);
    std::fs::write(&path, token).with_context(|| format!("write {}", path.display()))?;
    restrict(&path)?;
    remove_if_present(&dir.join(PHONE_TOKEN_FILE))?;
    Ok(())
}

/// Store a token that the phone started itself through Shizuku.
pub fn save_phone_token(token: &str) -> Result<()> {
    save_token(token)?;
    let marker = state_dir()?.join(PHONE_TOKEN_FILE);
    std::fs::write(&marker, b"1").with_context(|| format!("write {}", marker.display()))?;
    Ok(())
}

/// Clear a phone-started token, but keep a token started over USB.
pub fn clear_phone_token() -> Result<()> {
    let dir = state_dir()?;
    let marker = dir.join(PHONE_TOKEN_FILE);
    if !marker.exists() {
        return Ok(());
    }
    remove_if_present(&dir.join(TOKEN_FILE))?;
    remove_if_present(&marker)?;
    Ok(())
}

fn remove_if_present(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("remove {}", path.display())),
    }
}

/// Read the token of the running shell server, if one was started.
pub fn load_token() -> Option<String> {
    let path = state_dir().ok()?.join(TOKEN_FILE);
    let token = std::fs::read_to_string(path).ok()?;
    let token = token.trim().to_owned();
    if token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Some(token)
    } else {
        None
    }
}

/// Where the user should put the dex when no path is given.
pub fn default_dex_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|dir| dir.join(DEX_FILE)))
        .unwrap_or_else(|| PathBuf::from(DEX_FILE))
}

fn key_path() -> Result<PathBuf> {
    let dir = state_dir()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    Ok(dir.join("adb-key.pkcs8"))
}

fn state_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("LINKFORGE_STATE_DIR") {
        return Ok(PathBuf::from(dir));
    }
    #[cfg(windows)]
    {
        if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
            return Ok(PathBuf::from(dir).join("LinkForge"));
        }
    }
    #[cfg(unix)]
    {
        if let Some(dir) = std::env::var_os("XDG_DATA_HOME") {
            return Ok(PathBuf::from(dir).join("linkforge"));
        }
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home).join(".local/share/linkforge"));
        }
    }
    Err(anyhow!("no state directory; set LINKFORGE_STATE_DIR"))
}

fn load_or_create_key(path: &Path) -> Result<AdbKey> {
    match std::fs::read(path) {
        Ok(der) => AdbKey::from_pkcs8_der(&der)
            .map_err(|error| anyhow!("read ADB key {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let key = AdbKey::generate().map_err(|error| anyhow!("generate ADB key: {error}"))?;
            let der = key
                .to_pkcs8_der()
                .map_err(|error| anyhow!("encode ADB key: {error}"))?;
            std::fs::write(path, der)
                .with_context(|| format!("write ADB key {}", path.display()))?;
            restrict(path)?;
            Ok(key)
        }
        Err(error) => Err(anyhow!("read ADB key {}: {error}", path.display())),
    }
}

fn restrict(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// 256-bit token, 64 lowercase hex characters.
fn fresh_token() -> String {
    let bytes: [u8; 32] = rand::random();
    hex::encode(bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn token_is_64_hex_characters() {
        let token = fresh_token();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(token, fresh_token());
    }

    #[test]
    fn key_is_created_once_and_reused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("adb-key.pkcs8");
        let first = load_or_create_key(&path).unwrap();
        let second = load_or_create_key(&path).unwrap();
        assert_eq!(first.fingerprint(), second.fingerprint());
    }

    #[test]
    fn default_dex_path_is_next_to_the_binary() {
        assert!(default_dex_path().ends_with(DEX_FILE));
    }

    #[test]
    fn token_is_stored_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("LINKFORGE_STATE_DIR", dir.path());
        let token = fresh_token();
        save_token(&token).unwrap();
        assert_eq!(load_token().as_deref(), Some(token.as_str()));
        let phone = fresh_token();
        save_phone_token(&phone).unwrap();
        assert_eq!(load_token().as_deref(), Some(phone.as_str()));
        clear_phone_token().unwrap();
        assert!(load_token().is_none());
        // An empty phone message must not clear a token started over USB.
        save_token(&token).unwrap();
        clear_phone_token().unwrap();
        assert_eq!(load_token().as_deref(), Some(token.as_str()));
        std::fs::remove_file(dir.path().join(TOKEN_FILE)).unwrap();
        assert!(load_token().is_none());
        std::env::remove_var("LINKFORGE_STATE_DIR");
    }
}
