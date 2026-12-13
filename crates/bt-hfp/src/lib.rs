//! Optional Bluetooth HFP call audio.
//!
//! LinkForge never implements the Bluetooth profile itself: the operating
//! system owns the HFP link and exposes the phone as an audio endpoint. This
//! crate opens that endpoint as a full-duplex stream and exchanges 16 kHz mono
//! `f32` samples with the daemon.
//!
//! The whole crate is behind the `bt-hfp` feature. With the feature off,
//! [`is_available`] returns `false` and [`open`] returns
//! [`HfpError::NotBuilt`]; nothing is a silent no-op.
//!
//! ```no_run
//! # fn main() -> Result<(), bt_hfp::HfpError> {
//! if !bt_hfp::is_available() {
//!     return Ok(());
//! }
//! let mut audio = bt_hfp::open()?;
//! let route = bt_hfp::HfpRoute::new("Pixel");
//! audio.start(&route)?;
//! let mut mic = [0.0f32; 160];
//! let read = audio.read(&mut mic)?;
//! println!("read {read} mic samples");
//! audio.stop();
//! # Ok(())
//! # }
//! ```

pub mod audio;

#[cfg(all(feature = "bt-hfp", target_os = "linux"))]
mod linux_hfp;
#[cfg(all(feature = "bt-hfp", windows))]
mod windows_ag;

pub use audio::{Converter, SampleRing, StreamFormat, SAMPLE_RATE, SAMPLES_PER_MS};

/// `CAPABILITY_HFP_AUDIO` from the protocol schema.
pub const CAPABILITY_HFP_AUDIO: u64 = 4_194_304;

/// The endpoint to open and the sample format exchanged with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HfpRoute {
    /// Name shown to the user, for example the paired phone name.
    pub device_name: String,
    /// Format between the crate and the caller. The platform format is
    /// converted internally.
    pub format: StreamFormat,
}

impl HfpRoute {
    /// Route with the default 16 kHz mono format.
    #[must_use]
    pub fn new(device_name: impl Into<String>) -> Self {
        Self {
            device_name: device_name.into(),
            format: StreamFormat::mono16k(),
        }
    }

    /// Route with an explicit caller format.
    #[must_use]
    pub fn with_format(device_name: impl Into<String>, format: StreamFormat) -> Self {
        Self {
            device_name: device_name.into(),
            format,
        }
    }
}

/// Call audio failures.
#[derive(Debug, thiserror::Error)]
pub enum HfpError {
    /// The `bt-hfp` feature was not compiled into this binary.
    #[error("Bluetooth HFP audio is not built into this binary")]
    NotBuilt,
    /// The operating system has no endpoint for the route.
    #[error("no call audio endpoint: {0}")]
    NoEndpoint(String),
    /// A platform audio call failed.
    #[error("audio device error: {0}")]
    Device(String),
    /// The route format is not usable.
    #[error("invalid audio format: {0}")]
    Format(String),
    /// A stream is already running.
    #[error("call audio is already running")]
    AlreadyRunning,
    /// No stream is running.
    #[error("call audio is not running")]
    NotRunning,
}

/// Full-duplex call audio.
///
/// `read` returns microphone samples and `write` queues speaker samples. Both
/// use the [`HfpRoute::format`] given to [`CallAudio::start`].
pub trait CallAudio: Send {
    /// Open the endpoint and start both directions.
    fn start(&mut self, route: &HfpRoute) -> Result<(), HfpError>;

    /// Stop both directions and release the endpoint.
    fn stop(&mut self);

    /// Copy microphone samples into `output`. Returns the number copied.
    fn read(&mut self, output: &mut [f32]) -> Result<usize, HfpError>;

    /// Queue speaker samples. Returns the number accepted.
    fn write(&mut self, samples: &[f32]) -> Result<usize, HfpError>;

    /// True between a successful `start` and `stop`.
    fn is_running(&self) -> bool;

    /// Speaker buffer delay in milliseconds.
    fn latency_ms(&self) -> u32;
}

/// True when this build contains a platform backend.
#[must_use]
pub fn is_available() -> bool {
    cfg!(all(
        feature = "bt-hfp",
        any(windows, target_os = "linux")
    ))
}

/// Open the platform backend. The stream is idle until [`CallAudio::start`].
pub fn open() -> Result<Box<dyn CallAudio>, HfpError> {
    #[cfg(all(feature = "bt-hfp", windows))]
    {
        Ok(Box::new(windows_ag::WasapiDuplex::new()?))
    }
    #[cfg(all(feature = "bt-hfp", target_os = "linux"))]
    {
        Ok(Box::new(linux_hfp::PipeWireHfp::new()?))
    }
    #[cfg(not(all(feature = "bt-hfp", any(windows, target_os = "linux"))))]
    {
        Err(HfpError::NotBuilt)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn route_uses_the_wideband_rate() {
        let route = HfpRoute::new("Pixel");
        assert_eq!(route.device_name, "Pixel");
        assert_eq!(route.format, StreamFormat::mono16k());
        assert_eq!(route.format.sample_rate, 16_000);
        assert_eq!(route.format.channels, 1);
    }

    #[test]
    fn capability_bit_matches_the_protocol() {
        assert_eq!(CAPABILITY_HFP_AUDIO, 1 << 22);
    }

    #[cfg(not(feature = "bt-hfp"))]
    #[test]
    fn feature_off_is_reported_honestly() {
        assert!(!is_available());
        assert!(matches!(open(), Err(HfpError::NotBuilt)));
    }
}
