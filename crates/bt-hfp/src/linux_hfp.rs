//! Linux call audio through BlueZ and PipeWire.
//!
//! BlueZ owns the HFP link. PipeWire (through the bluez5 monitor) exposes the
//! phone as audio nodes. This backend creates two streams in the
//! `Communication` role: an input stream for the phone microphone and an
//! output stream for the phone speaker. PipeWire's session manager routes
//! them to the configured default communication device, which the user sets
//! to the paired phone in the desktop sound settings.
//!
//! BlueZ is used only to find a connected phone that advertises the
//! hands-free profile and to report a clear error when there is none.
//!
//! This file is written against the documented `zbus` 6 and `pipewire` 0.10
//! APIs. CI compiles it on Linux; it has not yet been run with a real phone.

use crate::audio::{SampleRing, StreamFormat};
use crate::{CallAudio, HfpError, HfpRoute};
use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use pipewire as pw;
use pw::properties::properties;
use pw::spa;
use spa::param::audio::{AudioFormat, AudioInfoRaw};
use spa::pod::serialize::PodSerializer;
use spa::pod::Pod;
use zbus::{OwnedObjectPath, OwnedVariant};

/// Reply of `GetManagedObjects`: object path, interface name, property name.
type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedVariant>>>;

/// How long `start` waits for both PipeWire streams to connect.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// PipeWire duplex backend.
pub struct PipeWireHfp {
    speaker: Arc<Mutex<SampleRing>>,
    microphone: Arc<Mutex<SampleRing>>,
    stop: Option<pw::channel::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    format: StreamFormat,
    running: bool,
}

impl std::fmt::Debug for PipeWireHfp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PipeWireHfp")
            .field("format", &self.format)
            .field("running", &self.running)
            .finish_non_exhaustive()
    }
}

impl PipeWireHfp {
    /// Create an idle backend. Fails when no connected phone offers HFP.
    pub fn new() -> Result<Self, HfpError> {
        let (name, address) = find_hfp_device()?;
        tracing::info!(%name, %address, "found a hands-free phone");
        Ok(Self {
            speaker: Arc::new(Mutex::new(SampleRing::new(1))),
            microphone: Arc::new(Mutex::new(SampleRing::new(1))),
            stop: None,
            thread: None,
            format: StreamFormat::mono16k(),
            running: false,
        })
    }

    fn shutdown(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.running = false;
    }
}

impl Drop for PipeWireHfp {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl CallAudio for PipeWireHfp {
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
        self.format = format;

        let (stop_tx, stop_rx) = pw::channel::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let speaker = Arc::clone(&self.speaker);
        let microphone = Arc::clone(&self.microphone);
        let device = route.device_name.clone();
        let thread = thread::Builder::new()
            .name("lf-hfp-pipewire".to_owned())
            .spawn(move || {
                tracing::info!(device = %device, "starting PipeWire communication streams");
                audio_thread(format, speaker, microphone, stop_rx, ready_tx);
            })
            .map_err(|error| HfpError::Device(error.to_string()))?;
        self.thread = Some(thread);
        // `shutdown` needs the sender when the start fails, or it would wait for
        // a thread that nobody told to stop.
        self.stop = Some(stop_tx);

        match ready_rx.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => {
                self.running = true;
                Ok(())
            }
            Ok(Err(message)) => {
                self.shutdown();
                Err(HfpError::NoEndpoint(message))
            }
            Err(RecvTimeoutError::Timeout) => {
                self.shutdown();
                Err(HfpError::NoEndpoint(
                    "PipeWire did not connect the call streams in time".to_owned(),
                ))
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.shutdown();
                Err(HfpError::NoEndpoint(
                    "the PipeWire audio thread stopped early".to_owned(),
                ))
            }
        }
    }

    fn stop(&mut self) {
        self.shutdown();
    }

    fn read(&mut self, output: &mut [f32]) -> Result<usize, HfpError> {
        if !self.running {
            return Err(HfpError::NotRunning);
        }
        Ok(lock(&self.microphone).pop(output))
    }

    fn write(&mut self, samples: &[f32]) -> Result<usize, HfpError> {
        if !self.running {
            return Err(HfpError::NotRunning);
        }
        Ok(lock(&self.speaker).push(samples))
    }

    fn is_running(&self) -> bool {
        self.running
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

struct CaptureState {
    ring: Arc<Mutex<SampleRing>>,
}

struct PlaybackState {
    ring: Arc<Mutex<SampleRing>>,
    channels: usize,
}

fn audio_thread(
    format: StreamFormat,
    speaker: Arc<Mutex<SampleRing>>,
    microphone: Arc<Mutex<SampleRing>>,
    quit: pw::channel::Receiver<()>,
    ready: mpsc::Sender<Result<(), String>>,
) {
    let mainloop = match pw::main_loop::MainLoopRc::new(None) {
        Ok(mainloop) => mainloop,
        Err(error) => {
            let _ = ready.send(Err(format!("PipeWire main loop failed: {error}")));
            return;
        }
    };
    let context = match pw::context::ContextRc::new(&mainloop, None) {
        Ok(context) => context,
        Err(error) => {
            let _ = ready.send(Err(format!("PipeWire context failed: {error}")));
            return;
        }
    };
    let core = match context.connect_rc(None) {
        Ok(core) => core,
        Err(error) => {
            let _ = ready.send(Err(format!("PipeWire daemon is not reachable: {error}")));
            return;
        }
    };

    let weak = mainloop.downgrade();
    let _quit = quit.attach(mainloop.loop_(), move |()| {
        if let Some(mainloop) = weak.upgrade() {
            mainloop.quit();
        }
    });

    let capture_props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::MEDIA_ROLE => "Communication",
    };
    let capture = match pw::stream::StreamRc::new(core.clone(), "linkforge-hfp-mic", capture_props) {
        Ok(stream) => stream,
        Err(error) => {
            let _ = ready.send(Err(format!("capture stream failed: {error}")));
            return;
        }
    };
    let capture_state = CaptureState {
        ring: microphone,
    };
    let _capture_listener = match capture
        .add_local_listener_with_user_data(capture_state)
        .process(|stream, state: &mut CaptureState| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else {
                return;
            };
            let size = data.chunk().size() as usize;
            let Some(bytes) = data.data() else {
                return;
            };
            let limit = size.min(bytes.len()) & !3;
            let mut block = Vec::with_capacity(limit / 4);
            for sample in bytes[..limit].chunks_exact(4) {
                block.push(f32::from_le_bytes([
                    sample[0], sample[1], sample[2], sample[3],
                ]));
            }
            if !block.is_empty() {
                lock(&state.ring).push(&block);
            }
        })
        .register()
    {
        Ok(listener) => listener,
        Err(error) => {
            let _ = ready.send(Err(format!("capture listener failed: {error}")));
            return;
        }
    };
    if let Err(message) = connect_stream(&capture, spa::utils::Direction::Input, format) {
        let _ = ready.send(Err(message));
        return;
    }

    let playback_props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Playback",
        *pw::keys::MEDIA_ROLE => "Communication",
    };
    let playback = match pw::stream::StreamRc::new(core, "linkforge-hfp-speaker", playback_props) {
        Ok(stream) => stream,
        Err(error) => {
            let _ = ready.send(Err(format!("playback stream failed: {error}")));
            return;
        }
    };
    let playback_state = PlaybackState {
        ring: speaker,
        channels: format.channels as usize,
    };
    let _playback_listener = match playback
        .add_local_listener_with_user_data(playback_state)
        .process(|stream, state: &mut PlaybackState| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else {
                return;
            };
            let stride = state.channels * 4;
            let Some(slice) = data.data() else {
                return;
            };
            let frames = slice.len() / stride.max(1);
            if frames == 0 {
                return;
            }
            let mut block = vec![0.0f32; frames * state.channels];
            lock(&state.ring).pop_padded(&mut block);
            for (index, sample) in block.iter().enumerate() {
                let offset = index * 4;
                slice[offset..offset + 4].copy_from_slice(&sample.to_le_bytes());
            }
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = stride as _;
            *chunk.size_mut() = (stride * frames) as _;
        })
        .register()
    {
        Ok(listener) => listener,
        Err(error) => {
            let _ = ready.send(Err(format!("playback listener failed: {error}")));
            return;
        }
    };
    if let Err(message) = connect_stream(&playback, spa::utils::Direction::Output, format) {
        let _ = ready.send(Err(message));
        return;
    }

    let _ = ready.send(Ok(()));
    mainloop.run();
}

fn connect_stream(
    stream: &pw::stream::StreamRc,
    direction: spa::utils::Direction,
    format: StreamFormat,
) -> Result<(), String> {
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(format.sample_rate);
    info.set_channels(u32::from(format.channels));
    let object = pw::spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    let values = PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &pw::spa::pod::Value::Object(object),
    )
    .map_err(|error| format!("audio format rejected: {error}"))?
    .0
    .into_inner();
    let pod = Pod::from_bytes(&values).ok_or_else(|| "audio format is not a pod".to_owned())?;
    let mut params = [pod];
    stream
        .connect(
            direction,
            None,
            pw::stream::StreamFlags::AUTOCONNECT
                | pw::stream::StreamFlags::MAP_BUFFERS
                | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )
        .map_err(|error| format!("PipeWire refused the stream: {error}"))
}

/// UUIDs of the audio gateway role: hands-free and the older headset profile.
/// Phones offer them; a headset offers the other side (111e and 1108).
const GATEWAY_UUIDS: [&str; 2] = [
    "0000111f-0000-1000-8000-00805f9b34fb",
    "00001112-0000-1000-8000-00805f9b34fb",
];

fn is_gateway_uuid(uuid: &str) -> bool {
    let lower = uuid.to_ascii_lowercase();
    GATEWAY_UUIDS.contains(&lower.as_str())
}

/// Ask BlueZ for every Bluetooth object it knows about.
async fn bluez_objects() -> Result<ManagedObjects, HfpError> {
    let connection = zbus::Connection::system()
        .await
        .map_err(|error| HfpError::NoEndpoint(format!("system bus is not reachable: {error}")))?;
    let reply = connection
        .call_method(
            Some("org.bluez"),
            "/",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )
        .await
        .map_err(|error| HfpError::NoEndpoint(format!("BlueZ is not reachable: {error}")))?;
    reply
        .body()
        .deserialize()
        .map_err(|error| HfpError::NoEndpoint(format!("BlueZ reply is not readable: {error}")))
}

/// Return the name and address of a connected phone that offers HFP.
fn find_hfp_device() -> Result<(String, String), HfpError> {
    // zbus 6 is async only. `block_on` runs the one call on this thread.
    let objects = zbus::block_on(bluez_objects())?;

    for interfaces in objects.values() {
        let Some(device) = interfaces.get("org.bluez.Device1") else {
            continue;
        };
        let connected = device
            .get("Connected")
            .and_then(|value| bool::try_from(value.clone()).ok())
            .unwrap_or(false);
        if !connected {
            continue;
        }
        let uuids = device
            .get("UUIDs")
            .and_then(|value| Vec::<String>::try_from(value.clone()).ok())
            .unwrap_or_default();
        if !uuids.iter().any(|uuid| is_gateway_uuid(uuid)) {
            continue;
        }
        let name = device
            .get("Alias")
            .or_else(|| device.get("Name"))
            .and_then(|value| String::try_from(value.clone()).ok())
            .unwrap_or_else(|| "Bluetooth phone".to_owned());
        let address = device
            .get("Address")
            .and_then(|value| String::try_from(value.clone()).ok())
            .unwrap_or_default();
        return Ok((name, address));
    }
    Err(HfpError::NoEndpoint(
        "no connected phone exposes the hands-free profile; pair the phone and enable phone audio in the Bluetooth settings"
            .to_owned(),
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_is_recognised_and_a_headset_is_not() {
        assert!(is_gateway_uuid("0000111F-0000-1000-8000-00805F9B34FB"));
        assert!(is_gateway_uuid("00001112-0000-1000-8000-00805f9b34fb"));
        assert!(!is_gateway_uuid("0000111e-0000-1000-8000-00805f9b34fb"));
        assert!(!is_gateway_uuid("0000110b-0000-1000-8000-00805f9b34fb"));
        assert!(!is_gateway_uuid(""));
    }

    #[test]
    fn invalid_route_is_rejected_before_pipewire_is_touched() {
        let mut backend = PipeWireHfp {
            speaker: Arc::new(Mutex::new(SampleRing::new(1))),
            microphone: Arc::new(Mutex::new(SampleRing::new(1))),
            stop: None,
            thread: None,
            format: StreamFormat::mono16k(),
            running: false,
        };
        let route = HfpRoute::with_format("Phone", StreamFormat { sample_rate: 0, channels: 1 });
        assert!(matches!(backend.start(&route), Err(HfpError::Format(_))));
        assert!(!backend.is_running());
    }
}
