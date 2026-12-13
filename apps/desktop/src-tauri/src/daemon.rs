//! Starts `linkforge-daemon` from the folder of this program.
//!
//! The installer puts both programs side by side. The daemon is a console
//! program, so it starts without a console window, and it keeps running when
//! the LinkForge window closes.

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

#[cfg(not(windows))]
pub fn ensure_running() {}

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

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn a_missing_pipe_means_no_daemon() {
        let name = format!(r"\\.\pipe\linkforge-missing-{}", std::process::id());
        assert!(!super::is_running(&name));
    }
}
