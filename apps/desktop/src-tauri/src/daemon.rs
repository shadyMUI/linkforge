//! Starts `linkforge-daemon` from the folder of this program.
//!
//! The installer puts both programs side by side. The daemon is a console
//! program, so on Windows it starts without a console window, and it keeps
//! running when the LinkForge window closes.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Start the daemon unless one already answers. Failures only reach stderr:
/// the window reports an unreachable daemon by itself.
#[cfg(windows)]
pub fn ensure_running() {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if is_running(crate::bridge::PIPE) {
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let daemon = program.with_file_name("linkforge-daemon.exe");
    if !daemon.is_file() {
        return;
    }
    let started = Command::new(&daemon)
        .arg("run")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(error) = started {
        eprintln!("cannot start {}: {error}", daemon.display());
    }
}

/// Start the daemon unless one already answers on its socket.
#[cfg(unix)]
pub fn ensure_running() {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    if std::os::unix::net::UnixStream::connect(crate::bridge::socket_path()).is_ok() {
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let daemon = program.with_file_name("linkforge-daemon");
    if !daemon.is_file() {
        return;
    }
    // A group of its own: Ctrl+C in the terminal that opened the window must
    // not end the daemon too.
    let started = Command::new(&daemon)
        .arg("run")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    if let Err(error) = started {
        eprintln!("cannot start {}: {error}", daemon.display());
    }
}

#[cfg(not(any(windows, unix)))]
pub fn ensure_running() {}

/// When the daemon may start again after it went away.
struct Revival {
    last: Option<Instant>,
    paused: bool,
}

static REVIVAL: Mutex<Revival> = Mutex::new(Revival {
    last: None,
    paused: false,
});

impl Revival {
    /// The window asks for the state all the time, so wait between two starts:
    /// a new daemon needs a moment before it answers.
    const PAUSE: Duration = Duration::from_secs(5);

    fn due(&mut self, now: Instant) -> bool {
        if self.paused
            || self
                .last
                .is_some_and(|at| now.saturating_duration_since(at) < Self::PAUSE)
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

fn revival() -> MutexGuard<'static, Revival> {
    REVIVAL.lock().unwrap_or_else(|error| error.into_inner())
}

/// Start the daemon again after it went away while this window is open, for
/// example because the user ended it in Task Manager.
pub fn revive() {
    // Keep the lock during the start: `pause` then waits for it.
    let mut revival = revival();
    if revival.due(Instant::now()) {
        ensure_running();
    }
}

/// Keep the daemon stopped while an update replaces its file. Without this the
/// next look at the state would start the old daemon again.
pub fn pause() {
    revival().paused = true;
}

/// The update did not happen: the daemon may start again at once.
pub fn resume() {
    let mut revival = revival();
    revival.paused = false;
    revival.last = None;
}

/// A missing pipe means no daemon; any other answer, such as "busy", means one.
#[cfg(windows)]
fn is_running(pipe: &str) -> bool {
    match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe)
    {
        Ok(_) => true,
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_daemon_stays_stopped_during_an_update() {
        let start = Instant::now();
        let mut revival = Revival {
            last: None,
            paused: false,
        };
        assert!(revival.due(start));
        assert!(!revival.due(start + Duration::from_secs(1)));
        assert!(revival.due(start + Revival::PAUSE));
        revival.paused = true;
        assert!(!revival.due(start + Revival::PAUSE * 10));
        revival.paused = false;
        assert!(revival.due(start + Revival::PAUSE * 10));
    }

    #[cfg(windows)]
    #[test]
    fn a_missing_pipe_means_no_daemon() {
        let name = format!(r"\\.\pipe\linkforge-missing-{}", std::process::id());
        assert!(!super::is_running(&name));
    }
}
