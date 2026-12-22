//! Update LinkForge from its GitHub releases.
//!
//! The window checks automatically when it starts and every hour. A newer
//! release shows a bar with one button: download, verify the SHA-256 that
//! GitHub reports for the asset, install, and start the new version.
//!
//! Windows runs the NSIS installer silently; its pre-install hook stops both
//! LinkForge processes, and a hidden `cmd` that waits for the installer opens
//! LinkForge again. Linux gets the file that fits the installed one: the
//! running AppImage is replaced, a .deb package asks for the system password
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
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);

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
                crate::daemon::resume();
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

/// Check once when the window starts, then every hour.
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
            Package::installed()
                .and_then(|package| newest_release(&releases, CURRENT, package))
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

/// File names the updater accepts: plain names that stay inside its folder.
fn safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
}

/// The kind of file that can update this LinkForge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Package {
    /// The NSIS installer of Windows.
    Setup,
    /// One file that runs by itself on Linux.
    AppImage,
    /// The package of Debian and Ubuntu.
    Deb,
}

impl Package {
    /// How this LinkForge was installed; `None` where updates do not work.
    fn installed() -> Option<Self> {
        Self::of(std::env::consts::OS, running_appimage().is_some())
    }

    fn of(os: &str, in_appimage: bool) -> Option<Self> {
        match (os, in_appimage) {
            ("windows", _) => Some(Self::Setup),
            ("linux", true) => Some(Self::AppImage),
            ("linux", false) => Some(Self::Deb),
            _ => None,
        }
    }

    fn matches(self, name: &str) -> bool {
        match self {
            Self::Setup => name.ends_with("_x64-setup.exe"),
            Self::AppImage => name.contains("amd64") && name.ends_with(".AppImage"),
            Self::Deb => name.contains("amd64") && name.ends_with(".deb"),
        }
    }
}

/// The AppImage file this program runs from. An AppImage sets `APPIMAGE` and
/// `APPDIR` for the program inside it, and every program started from there
/// inherits them: only a program inside that folder belongs to the file.
fn running_appimage() -> Option<PathBuf> {
    let file = std::env::var_os("APPIMAGE")?;
    let folder = std::env::var_os("APPDIR")?;
    let program = std::env::current_exe().ok()?;
    is_inside(&program, Path::new(&folder)).then(|| PathBuf::from(file))
}

/// Folder for the downloaded file. On Linux it belongs to the user: anyone can
/// write in `/tmp`, and could swap the package before the system installs it.
#[cfg(not(target_os = "linux"))]
fn update_folder() -> Result<PathBuf, String> {
    let folder = std::env::temp_dir().join("linkforge-update");
    std::fs::create_dir_all(&folder)
        .map_err(|error| format!("Cannot write the update folder: {error}"))?;
    Ok(folder)
}

#[cfg(target_os = "linux")]
fn update_folder() -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let folder = absolute("XDG_CACHE_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".cache")))
        .ok_or_else(|| "Cannot write the update folder: no home folder".to_owned())?
        .join("linkforge/update");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .and_then(|()| {
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))
        })
        .map_err(|error| format!("Cannot write the update folder: {error}"))?;
    Ok(folder)
}

/// The system reports the program without symbolic links, so the folder needs
/// the same treatment.
fn is_inside(program: &Path, folder: &Path) -> bool {
    if folder.as_os_str().is_empty() {
        return false;
    }
    let real = std::fs::canonicalize(folder);
    program.starts_with(folder) || real.is_ok_and(|real| program.starts_with(real))
}

fn pick_asset(assets: &[GhAsset], package: Package) -> Option<&GhAsset> {
    assets.iter().find(|asset| {
        package.matches(&asset.name)
            && safe_asset_name(&asset.name)
            && !asset.browser_download_url.is_empty()
    })
}

fn newest_release(
    releases: &[GhRelease],
    current: &str,
    package: Package,
) -> Option<Release> {
    let mut best: Option<((u64, u64, u64), Release)> = None;
    for release in releases {
        if release.draft || !is_newer(&release.tag_name, current) {
            continue;
        }
        let Some(version) = parse_version(&release.tag_name) else {
            continue;
        };
        let Some(asset) = pick_asset(&release.assets, package) else {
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
    if !safe_asset_name(&release.asset_name) {
        return Err("GitHub reported an unsafe update file name.".to_owned());
    }
    let Some(expected) = release.digest.as_deref() else {
        return Err("GitHub did not report a SHA-256 digest for the update.".to_owned());
    };
    let expected = expected.strip_prefix("sha256:").unwrap_or(expected);
    if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("GitHub reported an invalid update digest.".to_owned());
    }
    let folder = update_folder()?;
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
        if release.size > 0 && done > release.size {
            drop(file);
            let _ = std::fs::remove_file(&partial);
            return Err("The downloaded file is larger than GitHub reports.".to_owned());
        }
        handle.update(|status| {
            status.progress = done;
            status.total = total;
        });
    }
    file.flush()
        .map_err(|error| format!("Cannot save the update: {error}"))?;
    drop(file);
    let got = hex::encode(hasher.finalize());
    if release.size > 0 && done != release.size {
        let _ = std::fs::remove_file(&partial);
        return Err("The downloaded file size does not match GitHub.".to_owned());
    }
    if !expected.eq_ignore_ascii_case(&got) {
        let _ = std::fs::remove_file(&partial);
        return Err("The downloaded file is not the one GitHub published.".to_owned());
    }
    if target.exists() {
        let _ = std::fs::remove_file(&target);
    }
    std::fs::rename(&partial, &target)
        .map_err(|error| format!("Cannot keep the update: {error}"))?;
    Ok(target)
}

fn download_and_install(inner: &Arc<Inner>, release: &Release, app: &AppHandle) -> Result<(), String> {
    check_installer()?;
    let file = download(inner, release)?;
    let handle = UpdateHandle(Arc::clone(inner));
    handle.update(|status| {
        status.phase = "installing".to_owned();
        status.progress = status.total;
    });
    apply_update(&file, app)
}

/// Stop the daemon, so the new files can replace the old ones and the new
/// window starts the new daemon. This ends the phone session: call it only
/// when nothing else can refuse the update.
#[cfg(any(windows, target_os = "linux"))]
fn stop_daemon() {
    crate::daemon::pause();
    let _ = tauri::async_runtime::block_on(crate::bridge::request(
        serde_json::json!({ "cmd": "quit" }),
    ));
}

/// Paths placed inside a `cmd /C` line must not contain characters that
/// change how `cmd` reads the quotes or expands variables.
#[cfg(windows)]
fn command_path(path: &Path) -> Result<String, String> {
    let text = path.to_string_lossy();
    if text.contains(['"', '%', '\r', '\n', '\0']) {
        return Err("The update path has characters that cannot be used safely.".to_owned());
    }
    Ok(text.into_owned())
}

/// Refuse before the download what cannot be installed afterwards.
#[cfg(windows)]
fn check_installer() -> Result<(), String> {
    command_path(&std::env::temp_dir())?;
    command_path(&this_program()?).map(|_| ())
}

#[cfg(any(windows, target_os = "linux"))]
fn this_program() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|error| format!("Cannot find this program: {error}"))
}

/// A hidden `cmd` that runs the installer, waits for it and opens LinkForge.
///
/// The hook of the installer ends every LinkForge process, so another program
/// has to wait. LinkForge opens again after a failed installation too: the old
/// version is better than none. When the installer ends at once, the old
/// LinkForge may still be closing and a second one would only call its window:
/// `ping` is the pause that `cmd` can do without a console. `/UPDATE` keeps the
/// shortcuts as they are.
#[cfg(windows)]
fn install_command(installer: &Path, program: &Path) -> Result<std::process::Command, String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let installer = command_path(installer)?;
    let program = command_path(program)?;
    let mut command = std::process::Command::new("cmd");
    // `raw_arg`, because `cmd` does not understand the \" that `arg` writes.
    // `/S` removes only the outer quotes; `/D`, `/E:ON` and `/V:OFF` ignore
    // the settings of the user.
    command
        .args(["/D", "/E:ON", "/V:OFF", "/S", "/C"])
        .raw_arg(format!(
            "\"start \"\" /wait \"{installer}\" /S /UPDATE & ping -n 4 127.0.0.1 >nul & start \"\" \"{program}\"\""
        ))
        .creation_flags(CREATE_NO_WINDOW);
    Ok(command)
}

#[cfg(windows)]
fn apply_update(installer: &Path, app: &AppHandle) -> Result<(), String> {
    let mut command = install_command(installer, &this_program()?)?;
    stop_daemon();
    command
        .spawn()
        .map_err(|error| format!("Cannot start the installer: {error}"))?;
    app.exit(0);
    Ok(())
}

/// A .deb package needs both programs; an AppImage only replaces its own file.
#[cfg(target_os = "linux")]
fn check_installer() -> Result<(), String> {
    let found = |name: &str| {
        std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(name).is_file()))
    };
    if Package::installed() == Some(Package::Deb) && !(found("pkexec") && found("apt-get")) {
        return Err(
            "This Linux package has no automatic installer. Download it from GitHub.".to_owned(),
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn apply_update(package: &Path, app: &AppHandle) -> Result<(), String> {
    // Linux lets a running program be replaced, so the phone stays connected
    // until the new version is in place.
    let program = if let Some(target) = running_appimage() {
        replace_appimage(package, &target)?;
        target
    } else {
        // Read it now: afterwards the system marks the old file as deleted.
        let program = this_program()?;
        install_deb(package)?;
        program
    };
    stop_daemon();
    open_after_exit(&program)?;
    app.exit(0);
    Ok(())
}

#[cfg(target_os = "linux")]
fn replace_appimage(package: &Path, target: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let staged = target.with_file_name(format!(".linkforge-update-{}", std::process::id()));
    let replaced = std::fs::copy(package, &staged)
        .and_then(|_| {
            std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
        })
        .map_err(|error| format!("Cannot write the new AppImage: {error}"))
        .and_then(|()| {
            std::fs::rename(&staged, target)
                .map_err(|error| format!("Cannot replace the AppImage: {error}"))
        });
    if replaced.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    replaced
}

#[cfg(target_os = "linux")]
fn install_deb(package: &Path) -> Result<(), String> {
    let status = std::process::Command::new("pkexec")
        .args(["apt-get", "install", "-y"])
        .arg(package)
        .status()
        .map_err(|error| format!("Cannot start the package installer: {error}"))?;
    if status.success() {
        return Ok(());
    }
    Err(format!(
        "The package was saved in {}. Install it by hand to finish the update.",
        package.display()
    ))
}

/// Open the new version when this one is gone: a second LinkForge only shows
/// the window of the first one and ends. The wait has a limit of 10 seconds.
#[cfg(target_os = "linux")]
fn open_after_exit(program: &Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt;

    const WAIT_AND_OPEN: &str = "n=0; \
        while [ $n -lt 50 ] && kill -0 \"$1\" 2>/dev/null; do sleep 0.2; n=$((n+1)); done; \
        exec \"$2\"";
    std::process::Command::new("sh")
        .args(["-c", WAIT_AND_OPEN, "sh"])
        .arg(std::process::id().to_string())
        .arg(program)
        .process_group(0)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Cannot start the new version: {error}"))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn check_installer() -> Result<(), String> {
    Err("Automatic updates are not supported on this system.".to_owned())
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
        let release = newest_release(&releases(), "0.1.7", Package::Setup).unwrap();
        assert_eq!(release.version, "0.1.8");
        assert_eq!(release.asset_name, "LinkForge_0.1.8_x64-setup.exe");
        assert_eq!(release.url, "https://example.test/new.exe");
        assert_eq!(release.digest.as_deref(), Some("sha256:bb"));
        assert!(newest_release(&releases(), "0.1.8", Package::Setup).is_none());
    }

    #[test]
    fn linux_gets_the_file_that_fits_the_installed_one() {
        let mut releases = vec![GhRelease {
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
        let name = |releases: &[GhRelease], in_appimage| {
            let package = Package::of("linux", in_appimage).unwrap();
            newest_release(releases, "0.1.7", package).map(|release| release.asset_name)
        };
        assert_eq!(
            name(&releases, true).as_deref(),
            Some("LinkForge_0.2.0_amd64.AppImage")
        );
        assert_eq!(
            name(&releases, false).as_deref(),
            Some("LinkForge_0.2.0_amd64.deb")
        );
        // The other kind of file cannot update this one.
        releases[0].assets.pop();
        assert_eq!(name(&releases, true), None);
        assert_eq!(Package::of("macos", false), None);
    }

    #[test]
    fn the_appimage_of_another_program_is_left_alone() {
        let mount = Path::new("/tmp/.mount_LinkFoAb");
        assert!(is_inside(&mount.join("usr/bin/linkforge-desktop"), mount));
        assert!(!is_inside(Path::new("/usr/bin/linkforge-desktop"), mount));
        assert!(!is_inside(Path::new("/usr/bin/linkforge-desktop"), Path::new("")));
    }

    #[cfg(unix)]
    #[test]
    fn an_appimage_mounted_behind_a_link_is_recognised() {
        let base = std::env::temp_dir().join(format!("linkforge-link-{}", std::process::id()));
        std::fs::create_dir_all(base.join("real/usr/bin")).unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("link")).unwrap();
        let real = std::fs::canonicalize(base.join("real")).unwrap();
        let inside = is_inside(&real.join("usr/bin/linkforge-desktop"), &base.join("link"));
        std::fs::remove_dir_all(&base).unwrap();
        assert!(inside);
    }

    #[cfg(windows)]
    #[test]
    fn the_install_command_runs_the_installer_and_then_opens_linkforge() {
        // Stands for both programs: it writes its arguments beside itself, and
        // whether the installer was done. As an installer it is slow and fails.
        const RECORDER: &str = r#"
            #![windows_subsystem = "windows"]
            fn main() {
                let me = std::env::current_exe().unwrap();
                let arguments: Vec<String> = std::env::args().skip(1).collect();
                let installs = !arguments.is_empty();
                if installs {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                }
                let installed = me.with_file_name("setup.txt").exists();
                let part = me.with_extension("part");
                std::fs::write(&part, format!("{} {installed}", arguments.join(" "))).unwrap();
                std::fs::rename(&part, me.with_extension("txt")).unwrap();
                std::process::exit(i32::from(installs));
            }
        "#;

        let folder =
            std::env::temp_dir().join(format!("linkforge update & test {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let source = folder.join("recorder.rs");
        std::fs::write(&source, RECORDER).unwrap();
        let setup = folder.join("setup.exe");
        let program = folder.join("app.exe");
        let built = std::process::Command::new("rustc")
            .args(["--edition", "2021", "-o"])
            .arg(&setup)
            .arg(&source)
            .status()
            .unwrap();
        assert!(built.success());
        std::fs::copy(&setup, &program).unwrap();

        install_command(&setup, &program)
            .unwrap()
            .status()
            .unwrap();
        let opened = program.with_extension("txt");
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !opened.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let installer_saw = std::fs::read_to_string(setup.with_extension("txt")).unwrap();
        let program_saw = std::fs::read_to_string(&opened).unwrap();
        assert_eq!(installer_saw, "/S /UPDATE false");
        assert_eq!(program_saw, " true");
        // The last program may need a moment to end.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&folder).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[cfg(windows)]
    #[test]
    fn paths_that_cmd_would_change_are_refused() {
        let good = Path::new(r"C:\a b & c\setup.exe");
        assert!(install_command(good, good).is_ok());
        for bad in [r"C:\%TEMP%\setup.exe", "C:\\a\"b.exe"] {
            assert!(install_command(good, Path::new(bad)).is_err());
            assert!(install_command(Path::new(bad), good).is_err());
        }
    }
}
