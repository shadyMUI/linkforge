//! Windows call audio through WASAPI.
//!
//! Windows owns the Bluetooth HFP link and exposes the phone as the default
//! *communication* endpoint. The daemon opens that endpoint as a shared-mode
//! full-duplex stream. `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM` lets the audio
//! engine accept the crate's 16 kHz mono `f32` format, so the same buffers
//! travel through both directions with no resampler in this process.

use crate::audio::{SampleRing, StreamFormat};
use crate::{CallAudio, HfpError, HfpRoute};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eRender, IAudioCaptureClient, IAudioClient, IAudioRenderClient,
    IMMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    MMDeviceEnumerator, WAVEFORMATEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};

/// `WAVE_FORMAT_IEEE_FLOAT` from mmreg.h.
const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;

/// Shared-mode buffer duration: 200 ms in 100 ns units.
const BUFFER_DURATION: i64 = 2_000_000;

/// How long `start` waits for both audio threads to initialize.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// Idle sleep while a WASAPI stream has no free frames.
const IDLE_SLEEP: Duration = Duration::from_millis(4);

/// WASAPI full-duplex backend.
pub struct WasapiDuplex {
    speaker: Arc<Mutex<SampleRing>>,
    microphone: Arc<Mutex<SampleRing>>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    format: StreamFormat,
    running: bool,
}

impl std::fmt::Debug for WasapiDuplex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasapiDuplex")
            .field("format", &self.format)
            .field("running", &self.running)
            .finish_non_exhaustive()
    }
}

impl WasapiDuplex {
    /// Create an idle backend. No device is opened until `start`.
    pub fn new() -> Result<Self, HfpError> {
        Ok(Self {
            speaker: Arc::new(Mutex::new(SampleRing::new(1))),
            microphone: Arc::new(Mutex::new(SampleRing::new(1))),
            stop: Arc::new(AtomicBool::new(false)),
            threads: Vec::new(),
            format: StreamFormat::mono16k(),
            running: false,
        })
    }

    /// Both audio threads end by themselves only when Windows loses the
    /// device, for example because the phone went away.
    fn check(&self) -> Result<(), HfpError> {
        if !self.running {
            return Err(HfpError::NotRunning);
        }
        if self.threads.iter().any(JoinHandle::is_finished) {
            return Err(HfpError::Device("the call audio device is gone".to_owned()));
        }
        Ok(())
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        self.running = false;
    }
}

impl Drop for WasapiDuplex {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl CallAudio for WasapiDuplex {
    fn start(&mut self, route: &HfpRoute) -> Result<(), HfpError> {
        if self.running {
            return Err(HfpError::AlreadyRunning);
        }
        let format = route.format;
        if format.channels == 0
            || format.channels > 8
            || format.sample_rate < 8_000
            || format.sample_rate > 192_000
        {
            return Err(HfpError::Format(format!(
                "{} Hz / {} channels",
                format.sample_rate, format.channels
            )));
        }
        let capacity = (format.sample_rate as usize).saturating_mul(2);
        self.speaker = Arc::new(Mutex::new(SampleRing::new(capacity)));
        self.microphone = Arc::new(Mutex::new(SampleRing::new(capacity)));
        self.stop.store(false, Ordering::Relaxed);
        self.format = format;
        tracing::info!(
            device = %route.device_name,
            rate = format.sample_rate,
            channels = format.channels,
            "opening Windows communication audio endpoint"
        );

        let (ready_tx, ready_rx) = mpsc::channel();
        let speaker = Arc::clone(&self.speaker);
        let stop = Arc::clone(&self.stop);
        let render_ready = ready_tx.clone();
        self.threads.push(
            thread::Builder::new()
                .name("lf-hfp-render".to_owned())
                .spawn(move || render_thread(format, speaker, stop, render_ready))
                .map_err(|error| HfpError::Device(error.to_string()))?,
        );
        let microphone = Arc::clone(&self.microphone);
        let stop = Arc::clone(&self.stop);
        let capture_ready = ready_tx.clone();
        self.threads.push(
            thread::Builder::new()
                .name("lf-hfp-capture".to_owned())
                .spawn(move || capture_thread(format, microphone, stop, capture_ready))
                .map_err(|error| HfpError::Device(error.to_string()))?,
        );

        let mut failure = None;
        for _ in 0..2 {
            match ready_rx.recv_timeout(START_TIMEOUT) {
                Ok(Ok(())) => {}
                Ok(Err(message)) => failure = Some(message),
                Err(RecvTimeoutError::Timeout) => {
                    failure = Some("the audio endpoint did not start".to_owned());
                }
                Err(RecvTimeoutError::Disconnected) => {
                    failure = Some("the audio thread stopped early".to_owned());
                }
            }
        }
        if let Some(message) = failure {
            self.shutdown();
            return Err(HfpError::NoEndpoint(message));
        }
        self.running = true;
        Ok(())
    }

    fn stop(&mut self) {
        self.shutdown();
    }

    fn read(&mut self, output: &mut [f32]) -> Result<usize, HfpError> {
        self.check()?;
        Ok(lock(&self.microphone).pop(output))
    }

    fn write(&mut self, samples: &[f32]) -> Result<usize, HfpError> {
        self.check()?;
        Ok(lock(&self.speaker).push(samples))
    }

    fn is_running(&self) -> bool {
        self.check().is_ok()
    }

    fn latency_ms(&self) -> u32 {
        let per_ms = (self.format.sample_rate / 1000).max(1) as usize;
        let samples = lock(&self.speaker).len();
        u32::try_from(samples / per_ms).unwrap_or(u32::MAX)
    }
}

fn lock(ring: &Arc<Mutex<SampleRing>>) -> MutexGuard<'_, SampleRing> {
    ring.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn render_thread(
    format: StreamFormat,
    speaker: Arc<Mutex<SampleRing>>,
    stop: Arc<AtomicBool>,
    ready: mpsc::Sender<Result<(), String>>,
) {
    // SAFETY: each audio thread initializes COM for itself. The call is
    // reference counted, so a second initialization in the same thread is
    // harmless.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let client = match open_client(eRender, format) {
        Ok(client) => client,
        Err(message) => {
            let _ = ready.send(Err(message));
            return;
        }
    };
    // SAFETY: `client` is a live shared-mode render client for `eRender`.
    let render: IAudioRenderClient = match unsafe { client.GetService() } {
        Ok(render) => render,
        Err(error) => {
            let _ = ready.send(Err(describe(error)));
            return;
        }
    };
    // SAFETY: the client is initialized and not started yet.
    if let Err(error) = unsafe { client.Start() } {
        let _ = ready.send(Err(describe(error)));
        return;
    }
    let _ = ready.send(Ok(()));

    // SAFETY: `GetBufferSize` is valid after a successful `Initialize`.
    let buffer_size = unsafe { client.GetBufferSize() }.unwrap_or(0);
    let channels = format.channels as usize;
    while !stop.load(Ordering::Relaxed) {
        // SAFETY: the client is started and lives in this thread.
        let Ok(padding) = (unsafe { client.GetCurrentPadding() }) else {
            break;
        };
        let available = buffer_size.saturating_sub(padding);
        if available == 0 {
            thread::sleep(IDLE_SLEEP);
            continue;
        }
        let samples = available as usize * channels;
        let mut block = vec![0.0f32; samples];
        lock(&speaker).pop_padded(&mut block);
        // SAFETY: the buffer holds `available` frames in the stream format
        // (32-bit float, `channels` interleaved). The copy writes exactly
        // `samples` floats, which is the buffer size WASAPI returned.
        unsafe {
            let data = match render.GetBuffer(available) {
                Ok(data) => data,
                Err(_) => break,
            };
            ptr::copy_nonoverlapping(
                block.as_ptr(),
                data.cast::<f32>(),
                samples,
            );
            if render.ReleaseBuffer(available, 0).is_err() {
                break;
            }
        }
    }
    // SAFETY: the client is still alive in this scope.
    unsafe {
        let _ = client.Stop();
    }
}

fn capture_thread(
    format: StreamFormat,
    microphone: Arc<Mutex<SampleRing>>,
    stop: Arc<AtomicBool>,
    ready: mpsc::Sender<Result<(), String>>,
) {
    // SAFETY: each audio thread initializes COM for itself.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let client = match open_client(eCapture, format) {
        Ok(client) => client,
        Err(message) => {
            let _ = ready.send(Err(message));
            return;
        }
    };
    // SAFETY: `client` is a live shared-mode capture client for `eCapture`.
    let capture: IAudioCaptureClient = match unsafe { client.GetService() } {
        Ok(capture) => capture,
        Err(error) => {
            let _ = ready.send(Err(describe(error)));
            return;
        }
    };
    // SAFETY: the client is initialized and not started yet.
    if let Err(error) = unsafe { client.Start() } {
        let _ = ready.send(Err(describe(error)));
        return;
    }
    let _ = ready.send(Ok(()));

    let channels = format.channels as usize;
    while !stop.load(Ordering::Relaxed) {
        // SAFETY: the client is started and lives in this thread.
        let Ok(packet) = (unsafe { capture.GetNextPacketSize() }) else {
            break;
        };
        if packet == 0 {
            thread::sleep(IDLE_SLEEP);
            continue;
        }
        let mut data: *mut u8 = ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        // SAFETY: the three out-pointers refer to live local variables. The
        // client fills them and owns the data until `ReleaseBuffer`.
        let read = unsafe {
            capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)
        };
        if read.is_err() {
            break;
        }
        let samples = frames as usize * channels;
        let mut block = vec![0.0f32; samples];
        if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && !data.is_null() {
            // SAFETY: WASAPI guarantees `frames * channels` float samples in
            // the buffer for the requested stream format.
            unsafe {
                ptr::copy_nonoverlapping(data.cast::<f32>(), block.as_mut_ptr(), samples);
            }
        }
        lock(&microphone).push(&block);
        // SAFETY: `frames` came from the buffer that is being released.
        unsafe {
            if capture.ReleaseBuffer(frames).is_err() {
                break;
            }
        }
    }
    // SAFETY: the client is still alive in this scope.
    unsafe {
        let _ = client.Stop();
    }
}

fn open_client(
    dataflow: windows::Win32::Media::Audio::EDataFlow,
    format: StreamFormat,
) -> Result<IAudioClient, String> {
    // SAFETY: the enumerator is created by COM, the device is the default
    // communication endpoint for `dataflow`, and `WAVEFORMATEX` is a plain
    // value passed by pointer for the duration of the call.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(describe)?;
        let device = enumerator
            .GetDefaultAudioEndpoint(dataflow, eCommunications)
            .map_err(describe)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(describe)?;
        let wave = wave_format(format);
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER_DURATION,
                0,
                &wave,
                None,
            )
            .map_err(describe)?;
        Ok(client)
    }
}

fn wave_format(format: StreamFormat) -> WAVEFORMATEX {
    let channels = u32::from(format.channels);
    let block_align = channels.saturating_mul(4) as u16;
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
        nChannels: format.channels,
        nSamplesPerSec: format.sample_rate,
        nAvgBytesPerSec: format.sample_rate.saturating_mul(channels).saturating_mul(4),
        nBlockAlign: block_align,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

fn describe(error: windows::core::Error) -> String {
    format!("{} (0x{:08X})", error.message(), error.code().0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn wave_format_is_float32_interleaved() {
        let wave = wave_format(StreamFormat::mono16k());
        let rate = wave.nSamplesPerSec;
        let block_align = wave.nBlockAlign;
        let average = wave.nAvgBytesPerSec;
        let tag = wave.wFormatTag;
        let channels = wave.nChannels;
        let bits = wave.wBitsPerSample;
        assert_eq!(tag, WAVE_FORMAT_IEEE_FLOAT);
        assert_eq!(channels, 1);
        assert_eq!(rate, 16_000);
        assert_eq!(bits, 32);
        assert_eq!(block_align, std::mem::size_of::<f32>() as u16);
        assert_eq!(average, 64_000);
    }

    #[test]
    fn wave_format_scales_with_channels() {
        let wave = wave_format(StreamFormat::new(48_000, 2).unwrap());
        let block_align = wave.nBlockAlign;
        let average = wave.nAvgBytesPerSec;
        assert_eq!(block_align, 8);
        assert_eq!(average, 384_000);
    }

    #[test]
    fn invalid_route_is_rejected_before_any_device_is_opened() {
        let mut backend = WasapiDuplex::new().unwrap();
        let route = HfpRoute::with_format("Phone", StreamFormat { sample_rate: 0, channels: 1 });
        assert!(matches!(backend.start(&route), Err(HfpError::Format(_))));
        assert!(!backend.is_running());
    }

    #[test]
    fn reads_and_writes_fail_when_idle() {
        let mut backend = WasapiDuplex::new().unwrap();
        let mut output = [0.0f32; 4];
        assert!(matches!(backend.read(&mut output), Err(HfpError::NotRunning)));
        assert!(matches!(backend.write(&[0.0]), Err(HfpError::NotRunning)));
    }

    #[test]
    fn a_lost_device_is_an_error_and_not_silence() {
        let mut backend = WasapiDuplex::new().unwrap();
        backend.running = true;
        let thread = thread::spawn(|| {});
        while !thread.is_finished() {
            thread::yield_now();
        }
        backend.threads.push(thread);
        assert!(!backend.is_running());
        assert!(matches!(backend.read(&mut [0.0]), Err(HfpError::Device(_))));
        assert!(matches!(backend.write(&[0.0]), Err(HfpError::Device(_))));
        backend.stop();
        assert!(matches!(backend.write(&[0.0]), Err(HfpError::NotRunning)));
    }
}
