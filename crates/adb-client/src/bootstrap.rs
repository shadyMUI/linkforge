//! Pro Mode bootstrap: push the shell dex and start it as UID 2000.

use crate::error::AdbError;
use crate::shell::{self, ShellOutput};
use crate::sync;
use crate::AdbConnection;

/// Where the dex is pushed on the phone.
pub const REMOTE_DEX: &str = "/data/local/tmp/linkforge-shell.dex";

/// Main class inside the dex.
pub const MAIN_CLASS: &str = "com.linkforge.shell.Main";

/// Build the `app_process` command line.
///
/// `env` sets `CLASSPATH` for the child. A bare `CLASSPATH=...` prefix does
/// not work once the command sits behind `nohup`, which would try to execute
/// the assignment as a program.
pub fn launch_command(token: &str) -> String {
    format!("env CLASSPATH={REMOTE_DEX} app_process /system/bin {MAIN_CLASS} --token {token}")
}

/// Command line that detaches `app_process` from the ADB shell and prints its
/// PID.
///
/// adbd kills the shell's process group when the stream closes, so `nohup`
/// alone is not enough: `setsid` puts the server in its own session and the
/// two redirections stop it from touching the closed stream.
pub fn detached_command(token: &str) -> String {
    format!(
        "setsid nohup {} </dev/null >/dev/null 2>&1 & echo $!",
        launch_command(token)
    )
}

/// Parse the PID printed by [`detached_command`].
pub fn parse_pid(output: &str) -> Option<u32> {
    output
        .lines()
        .find_map(|line| line.trim().parse::<u32>().ok())
}

/// Push the dex and start the shell server, leaving it running after the ADB
/// shell closes. Returns the server PID on the phone.
pub async fn elevate_detached(
    connection: &mut AdbConnection,
    dex: &[u8],
    token: &str,
) -> Result<u32, AdbError> {
    if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(AdbError::Protocol(
            "shell token must be 64 hex characters".into(),
        ));
    }
    sync::push(connection, REMOTE_DEX, dex, 0).await?;
    let chmod = format!("chmod 644 {REMOTE_DEX}");
    let result = shell::exec(connection, &chmod).await?;
    if result.exit_code != 0 {
        return Err(AdbError::Rejected(
            "could not make the pushed dex readable".into(),
        ));
    }
    let launched = shell::exec(connection, &detached_command(token)).await?;
    let stdout = String::from_utf8_lossy(&launched.stdout);
    parse_pid(&stdout).ok_or_else(|| {
        AdbError::Protocol("the phone did not report the shell server PID".into())
    })
}

/// Push the dex and start the shell server in the foreground.
///
/// The token must be 64 lowercase hex characters (256 bits). The shell server
/// checks it before it accepts any frame. This call returns only when the
/// server exits; use [`elevate_detached`] for a long-lived server.
pub async fn elevate(
    connection: &mut AdbConnection,
    dex: &[u8],
    token: &str,
) -> Result<ShellOutput, AdbError> {
    if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(AdbError::Protocol(
            "shell token must be 64 hex characters".into(),
        ));
    }
    sync::push(connection, REMOTE_DEX, dex, 0).await?;
    let chmod = format!("chmod 644 {REMOTE_DEX}");
    let result = shell::exec(connection, &chmod).await?;
    if result.exit_code != 0 {
        return Err(AdbError::Rejected(
            "could not make the pushed dex readable".into(),
        ));
    }
    shell::exec(connection, &launch_command(token)).await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn command_line_has_classpath_and_token() {
        let token = "a".repeat(64);
        let command = launch_command(&token);
        assert!(command.starts_with("env CLASSPATH=/data/local/tmp/linkforge-shell.dex"));
        assert!(command.contains("app_process /system/bin com.linkforge.shell.Main"));
        assert!(command.ends_with(&token));
    }

    #[test]
    fn detached_command_backgrounds_and_prints_the_pid() {
        let token = "b".repeat(64);
        let command = detached_command(&token);
        assert!(command.starts_with("setsid nohup env CLASSPATH="));
        assert!(command.contains("</dev/null >/dev/null 2>&1"));
        assert!(command.ends_with("& echo $!"));
    }

    #[test]
    fn pid_is_read_from_shell_output() {
        assert_eq!(parse_pid("4321\n"), Some(4321));
        assert_eq!(parse_pid("warning: x\n99\n"), Some(99));
        assert_eq!(parse_pid("not a pid"), None);
    }
}
