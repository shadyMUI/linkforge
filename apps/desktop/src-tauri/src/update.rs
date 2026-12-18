//! Update LinkForge from its GitHub releases.
//!
//! The window checks automatically when it starts and every six hours. A newer
//! release shows a bar with one button: download, verify the SHA-256 that
//! GitHub reports for the asset, install, and start the new version.
//!
//! Windows runs the NSIS installer silently; its pre-install hook stops both
//! LinkForge processes and the installer starts the desktop again. Linux
//! replaces the running AppImage. A .deb package asks for the system password
//! through `pkexec`. The code keeps no signing key: it trusts the HTTPS
//! connection to GitHub and the digest of the asset from the API.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, State};

/// Releases endpoint; pre-releases are included because the test builds use them.
const RELEASES: &str = "https://api.github.com/repos/shadyMUI/linkforge/releases?per_page=20";
const USER_AGENT: &str = "LinkForge-Desktop";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const FIRST_CHECK: Duration = Duration::from_secs(5);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// What the window shows about updates.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// `idle`, `checking`, `available`, `downloading`, `installing`,
    /// `uptodate` or `error`.
    pub phase: String,
    /// Version of this build.
    pub current: String,
    /// Newest version found on GitHub.
    pub version: Option<String>,
    /// Release notes, plain text from GitHub.
    pub notes: String,
    /// Bytes downloaded of the update file.
    pub progress: u64,
    /// Size of the update file in bytes.
    pub total: u64,
    /// Last failure, when `phase` is `error`.
    pub error: Option<String>,
    /// Last successful check, Unix seconds.
    pub checked_at_unix: Option<u64>,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            phase: "idle".to_owned(),
            current: CURRENT.to_owned(),
            version: None,
            notes: String::new(),
            progress: 0,
            total: 0,
            error: None,
            checked_at_unix: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GhAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

/// One release that has a file for this computer.
#[derive(Debug, Clone)]
struct Release {
    version: String,
    notes: String,
    asset_name: String,
    url: String,
    size: u64,
    digest: Option<String>,
}

/// Shared state behind the Tauri commands.
#[derive(Clone)]
pub struct UpdateHandle(Arc<Inner>);

struct Inner {
    status: Mutex<Status>,
    release: Mutex<Option<Release>>,
    working: AtomicBool,
}

impl UpdateHandle {
    /// New state, with no check done yet.
    pub fn new() -> Self {
        Self(Arc::new(Inner {
            status: Mutex::new(Status::default()),
            release: Mutex::new(None),
            working: AtomicBool::new(false),
        }))
    }

    fn status(&self) -> Status {
        self.0
            .status
            .lock()
            .map_or_else(|error| error.into_inner().clone(), |status| status.clone())
    }

    fn update(&self, change: impl FnOnce(&mut Status)) -> Status {
        let mut status = self
            .0
            .status
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        change(&mut status);
        status.clone()
    }

    fn release(&self) -> Option<Release> {
        self.0
            .release
            .lock()
            .ok()
            .and_then(|release| release.clone())
    }
}

impl Default for UpdateHandle {
    fn default() -> Self {
        Self::new()
    }
}

/// Read the state without touching the network.
#[tauri::command]
pub fn update_status(handle: State<'_, UpdateHandle>) -> Status {
    handle.status()
}

/// Ask GitHub for the newest release now.
#[tauri::command]
pub async fn check_update(handle: State<'_, UpdateHandle>) -> Result<Status, String> {
    let inner = handle.0.clone();
    tauri::async_runtime::spawn_blocking(move || check_inner(&inner))
        .await
        .map_err(|error| error.to_string())?;
    Ok(handle.status())
}

/// Download and install the newest release, then restart LinkForge.
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    handle: State<'_, UpdateHandle>,
) -> Result<Status, String> {
    let inner = UpdateHandle(handle.0.clone());
    let status = handle.status();
    if matches!(status.phase.as_str(), "downloading" | "installing") {
        return Ok(status);
    }
    let Some(release) = inner.release() else {
        return Err("No update is ready. Check for updates first.".to_owned());
    };
    if inner.0.working.swap(true, Ordering::SeqCst) {
        return Ok(handle.status());
    }
    inner.update(|status| {
        *status = Status {
            phase: "downloading".to_owned(),
            current: CURRENT.to_owned(),
            version: Some(release.version.clone()),
            notes: release.notes.clone(),
            progress: 0,
            total: release.size,
            error: None,
            checked_at_unix: status.checked_at_unix,
        };
    });
    let worker = inner.clone();
    let spawned = std::thread::Builder::new()
        .name("linkforge-update".to_owned())
        .spawn(move || {
            if let Err(error) = download_and_install(&worker.0, &release, &app) {
                worker.0.working.store(false, Ordering::SeqCst);
                worker.update(|status| {
                    status.phase = "error".to_owned();
                    status.error = Some(error);
                });
            }
        });
    if let Err(error) = spawned {
        inner.0.working.store(false, Ordering::SeqCst);
        inner.update(|status| {
            status.phase = "error".to_owned();
            status.error = Some(error.to_string());
        });
        return Err(error.to_string());
    }
    Ok(inner.status())
}

/// Check once when the window starts, then every six hours.
pub fn start_checker(handle: UpdateHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            let inner = handle.0.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || check_inner(&inner)).await;
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

fn check_inner(inner: &Arc<Inner>) {
    let handle = UpdateHandle(Arc::clone(inner));
    if inner.working.swap(true, Ordering::SeqCst) {
        return;
    }
    handle.update(|status| {
        status.phase = "checking".to_owned();
        status.error = None;
    });
    let result = fetch_releases()
        .and_then(|releases| {
            newest_release(&releases, CURRENT, std::env::consts::OS)
                .ok_or_else(|| "No newer release is available.".to_owned())
        });
    match result {
        Ok(release) => {
            if let Ok(mut slot) = inner.release.lock() {
                *slot = Some(release.clone());
            }
            handle.update(|status| {
                status.phase = "available".to_owned();
                status.version = Some(release.version.clone());
                status.notes = release.notes.clone();
                status.progress = 0;
                status.total = release.size;
                status.error = None;
                status.checked_at_unix = Some(unix_now());
            });
        }
        Err(message) => {
            if let Ok(mut slot) = inner.release.lock() {
                *slot = None;
            }
            let up_to_date = message == "No newer release is available.";
            handle.update(|status| {
                status.phase = if up_to_date { "uptodate" } else { "error" }.to_owned();
                status.version = None;
                status.notes.clear();
                status.error = (!up_to_date).then_some(message);
                status.checked_at_unix = Some(unix_now());
            });
        }
    }
    inner.working.store(false, Ordering::SeqCst);
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into()
}

fn fetch_releases() -> Result<Vec<GhRelease>, String> {
    let mut response = agent(Duration::from_secs(30))
        .get(RELEASES)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|error| format!("GitHub did not answer: {error}"))?;
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("GitHub sent an unreadable answer: {error}"))?;
    serde_json::from_str(&body).map_err(|error| format!("GitHub sent a bad answer: {error}"))
}

/// `v0.1.8` and `0.1.8` both become `(0, 1, 8)`.
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let clean = text.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

fn version_text(version: (u64, u64, u64)) -> String {
    format!("{}.{}.{}", version.0, version.1, version.2)
}

fn pick_asset<'a>(assets: &'a [GhAsset], os: &str) -> Option<&'a GhAsset> {
    match os {
        "windows" => assets
            .iter()
            .find(|asset| asset.name.ends_with("_x64-setup.exe") && !asset.browser_download_url.is_empty()),
        "linux" => assets
            .iter()
            .find(|asset| asset.name.contains("amd64") && asset.name.ends_with(".AppImage") && !asset.browser_download_url.is_empty())
            .or_else(|| {
                assets.iter().find(|asset| {
                    asset.name.contains("amd64")
                        && asset.name.ends_with(".deb")
                        && !asset.browser_download_url.is_empty()
                })
            }),
        _ => None,
    }
}

fn newest_release(releases: &[GhRelease], current: &str, os: &str) -> Option<Release> {
    let mut best: Option<((u64, u64, u64), Release)> = None;
    for release in releases {
        if release.draft || !is_newer(&release.tag_name, current) {
            continue;
        }
        let Some(version) = parse_version(&release.tag_name) else {
            continue;
        };
        let Some(asset) = pick_asset(&release.assets, os) else {
            continue;
        };
        let candidate = Release {
            version: version_text(version),
            notes: release.body.trim().to_owned(),
            asset_name: asset.name.clone(),
            url: asset.browser_download_url.clone(),
            size: asset.size,
            digest: asset.digest.clone(),
        };
        if best.as_ref().is_none_or(|(best_version, _)| version > *best_version) {
            best = Some((version, candidate));
        }
    }
    best.map(|(_, release)| release)
}

fn download(inner: &Arc<Inner>, release: &Release) -> Result<PathBuf, String> {
    let folder = std::env::temp_dir().join("linkforge-update");
    std::fs::create_dir_all(&folder)
        .map_err(|error| format!("Cannot write the update folder: {error}"))?;
    let target = folder.join(&release.asset_name);
    let partial = folder.join(format!("{}.part", release.asset_name));
    let mut response = agent(Duration::from_secs(600))
        .get(&release.url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|error| format!("The download did not start: {error}"))?;
    let total = response
        .body()
        .content_length()
        .unwrap_or(release.size);
    let mut reader = response.body_mut().as_reader();
    let mut file = std::fs::File::create(&partial)
        .map_err(|error| format!("Cannot save the update: {error}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    let handle = UpdateHandle(Arc::clone(inner));
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| format!("The download stopped: {error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .map_err(|error| format!("Cannot save the update: {error}"))?;
        done += read as u64;
        handle.update(|status| {
            status.progress = done;
            status.total = total;
        });
    }
    file.flush()
        .map_err(|error| format!("Cannot save the update: {error}"))?;
    drop(file);
    let got = hex::encode(hasher.finalize());
    if let Some(expected) = &release.digest {
        let expected = expected.strip_prefix("sha256:").unwrap_or(expected);
        if !expected.eq_ignore_ascii_case(&got) {
            let _ = std::fs::remove_file(&partial);
            return Err("The downloaded file is not the one GitHub published.".to_owned());
        }
    }
    if target.exists() {
        let _ = std::fs::remove_file(&target);
    }
    std::fs::rename(&partial, &target)
        .map_err(|error| format!("Cannot keep the update: {error}"))?;
    Ok(target)
}

fn download_and_install(inner: &Arc<Inner>, release: &Release, app: &AppHandle) -> Result<(), String> {
    let file = download(inner, release)?;
    let handle = UpdateHandle(Arc::clone(inner));
    handle.update(|status| {
        status.phase = "installing".to_owned();
        status.progress = status.total;
    });
    // Stop the daemon first, so the new files can replace the old ones and the
    // new window starts the new daemon.
    let _ = tauri::async_runtime::block_on(crate::bridge::request(
        serde_json::json!({ "cmd": "quit" }),
    ));
    apply_update(&file, app)
}

#[cfg(windows)]
fn apply_update(installer: &Path, app: &AppHandle) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().map_err(|error| format!("Cannot find this program: {error}"))?;
    // The NSIS hook kills both LinkForge processes before it touches their
    // files, so this command only waits for the installer and opens the new
    // window afterwards.
    let script = format!(
        "start \"\" /wait \"{}\" /S && start \"\" \"{}\"",
        installer.display(),
        exe.display()
    );
    Command::new("cmd")
        .arg("/C")
        .arg(script)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| format!("Cannot start the installer: {error}"))?;
    std::thread::sleep(Duration::from_millis(700));
    app.exit(0);
    Ok(())
}

#[cfg(target_os = "linux")]
fn apply_update(package: &Path, app: &AppHandle) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    if let Ok(appimage) = std::env::var("APPIMAGE") {
        let target = PathBuf::from(&appimage);
        let folder = target
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let staged = folder.join(format!(".linkforge-update-{}", std::process::id()));
        std::fs::copy(package, &staged)
            .map_err(|error| format!("Cannot write the new AppImage: {error}"))?;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
        std::fs::rename(&staged, &target)
            .map_err(|error| format!("Cannot replace the AppImage: {error}"))?;
        Command::new(&target)
            .arg("--background")
            .spawn()
            .map_err(|error| format!("Cannot start the new AppImage: {error}"))?;
        app.exit(0);
        return Ok(());
    }
    if package.extension().and_then(|extension| extension.to_str()) == Some("deb") {
        let status = Command::new("pkexec")
            .args(["apt-get", "install", "-y"])
            .arg(package)
            .status()
            .map_err(|error| format!("Cannot start the package installer: {error}"))?;
        if !status.success() {
            return Err(format!(
                "The package was saved in {}. Install it by hand to finish the update.",
                package.display()
            ));
        }
        app.exit(0);
        return Ok(());
    }
    Err("This Linux package has no automatic installer. Download it from GitHub.".to_owned())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn apply_update(_package: &Path, _app: &AppHandle) -> Result<(), String> {
    Err("Automatic updates are not supported on this system.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn releases() -> Vec<GhRelease> {
        let json = r#"[
            {
                "tag_name": "v0.1.1",
                "draft": false,
                "body": "old",
                "assets": [
                    { "name": "LinkForge_0.1.1_x64-setup.exe", "browser_download_url": "https://example.test/old.exe", "size": 10, "digest": "sha256:aa" }
                ]
            },
            {
                "tag_name": "v0.1.8",
                "draft": false,
                "body": "new notes",
                "assets": [
                    { "name": "linkforge-shell.dex", "browser_download_url": "https://example.test/shell.dex", "size": 1 },
                    { "name": "LinkForge_0.1.8_x64-setup.exe", "browser_download_url": "https://example.test/new.exe", "size": 20, "digest": "sha256:bb" }
                ]
            },
            {
                "tag_name": "v9.9.9",
                "draft": true,
                "body": "draft",
                "assets": [
                    { "name": "LinkForge_9.9.9_x64-setup.exe", "browser_download_url": "https://example.test/draft.exe", "size": 30 }
                ]
            }
        ]"#;
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(is_newer("v0.1.8", "0.1.7"));
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("v0.1.7", "0.1.7"));
        assert!(!is_newer("v0.1.6", "0.1.7"));
        assert_eq!(parse_version("v0.1.8"), Some((0, 1, 8)));
        assert_eq!(parse_version("bad"), None);
    }

    #[test]
    fn the_newest_published_windows_release_wins() {
        let release = newest_release(&releases(), "0.1.7", "windows").unwrap();
        assert_eq!(release.version, "0.1.8");
        assert_eq!(release.asset_name, "LinkForge_0.1.8_x64-setup.exe");
        assert_eq!(release.url, "https://example.test/new.exe");
        assert_eq!(release.digest.as_deref(), Some("sha256:bb"));
        assert!(newest_release(&releases(), "0.1.8", "windows").is_none());
    }

    #[test]
    fn linux_prefers_the_appimage() {
        let releases = vec![GhRelease {
            tag_name: "v0.2.0".to_owned(),
            draft: false,
            body: String::new(),
            assets: vec![
                GhAsset {
                    name: "LinkForge_0.2.0_amd64.deb".to_owned(),
                    browser_download_url: "https://example.test/new.deb".to_owned(),
                    size: 10,
                    digest: None,
                },
                GhAsset {
                    name: "LinkForge_0.2.0_amd64.AppImage".to_owned(),
                    browser_download_url: "https://example.test/new.AppImage".to_owned(),
                    size: 20,
                    digest: None,
                },
            ],
        }];
        let release = newest_release(&releases, "0.1.7", "linux").unwrap();
        assert_eq!(release.asset_name, "LinkForge_0.2.0_amd64.AppImage");
    }
}
