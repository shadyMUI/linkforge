//! Errors returned by the ADB client.

/// Everything that can go wrong while talking to a phone over ADB.
#[derive(Debug, thiserror::Error)]
pub enum AdbError {
    /// The transport (USB or TCP) failed.
    #[error("ADB transport error: {0}")]
    Io(#[from] std::io::Error),
    /// The USB layer failed.
    #[error("USB error: {0}")]
    Usb(String),
    /// The peer sent bytes that do not follow the ADB protocol.
    #[error("ADB protocol error: {0}")]
    Protocol(String),
    /// The phone rejected the RSA key.
    #[error("ADB authentication failed; accept the RSA prompt on the phone")]
    Unauthorized,
    /// The phone closed a stream before the request completed.
    #[error("ADB request rejected: {0}")]
    Rejected(String),
    /// The RSA key could not be created, loaded or used.
    #[error("RSA error: {0}")]
    Rsa(String),
    /// No phone with an ADB interface is attached.
    #[error("no ADB device found")]
    NoDevice,
    /// The phone did not answer in time.
    #[error("ADB request timed out")]
    Timeout,
}
