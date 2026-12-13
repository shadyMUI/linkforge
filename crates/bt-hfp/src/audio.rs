//! Portable audio helpers: the 16 kHz mono format, a streaming resampler and
//! the sample rings shared with the platform backend.
//!
//! The whole crate exchanges `f32` samples at 16 kHz mono, the HFP wideband
//! rate (`mSBC`). A platform endpoint may run at 48 kHz stereo; the converter
//! bridges the two formats without allocating inside the audio callback.

use std::collections::VecDeque;

/// Sample rate of the LinkForge call audio path.
pub const SAMPLE_RATE: u32 = 16_000;

/// Number of samples in one millisecond at [`SAMPLE_RATE`].
pub const SAMPLES_PER_MS: usize = (SAMPLE_RATE / 1000) as usize;

/// Interleaved PCM layout of one endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFormat {
    /// Frames per second.
    pub sample_rate: u32,
    /// Interleaved channels.
    pub channels: u16,
}

impl StreamFormat {
    /// The format used between the crate and the rest of LinkForge.
    #[must_use]
    pub const fn mono16k() -> Self {
        Self {
            sample_rate: SAMPLE_RATE,
            channels: 1,
        }
    }

    /// Build a format after checking for zero values.
    pub fn new(sample_rate: u32, channels: u16) -> Option<Self> {
        if sample_rate == 0 || channels == 0 {
            None
        } else {
            Some(Self {
                sample_rate,
                channels,
            })
        }
    }

    /// Samples per frame (channels).
    #[must_use]
    pub const fn frame_samples(&self) -> usize {
        self.channels as usize
    }

    /// Number of frames in `samples` interleaved values.
    #[must_use]
    pub const fn frames(&self, samples: usize) -> usize {
        samples / self.frame_samples()
    }

    /// Milliseconds covered by `frames`.
    #[must_use]
    pub fn duration_ms(&self, frames: usize) -> u32 {
        let millis = (frames as u64 * 1000) / u64::from(self.sample_rate.max(1));
        u32::try_from(millis).unwrap_or(u32::MAX)
    }
}

impl Default for StreamFormat {
    fn default() -> Self {
        Self::mono16k()
    }
}

/// Streaming sample-rate and channel converter.
///
/// `convert` keeps its fractional source position between calls, so a stream
/// split into arbitrary packet sizes has no clicks at the packet boundaries.
#[derive(Debug, Clone)]
pub struct Converter {
    from: StreamFormat,
    to: StreamFormat,
    position: f64,
    mono: Vec<f32>,
}

impl Converter {
    /// Create a converter between two valid formats.
    pub fn new(from: StreamFormat, to: StreamFormat) -> Option<Self> {
        if !from.is_usable() || !to.is_usable() {
            return None;
        }
        Some(Self {
            from,
            to,
            position: 0.0,
            mono: Vec::new(),
        })
    }

    /// Source format.
    #[must_use]
    pub fn from(&self) -> StreamFormat {
        self.from
    }

    /// Destination format.
    #[must_use]
    pub fn to(&self) -> StreamFormat {
        self.to
    }

    /// Forget the fractional position, for example after a stream restart.
    pub fn reset(&mut self) {
        self.position = 0.0;
    }

    /// Convert `input` into `output`, appending interleaved `to` samples.
    pub fn convert(&mut self, input: &[f32], output: &mut Vec<f32>) {
        let channels = self.from.frame_samples();
        if channels == 0 || input.is_empty() {
            return;
        }
        let frames = input.len() / channels;
        if frames == 0 {
            return;
        }
        self.mono.clear();
        self.mono.reserve(frames);
        for frame in 0..frames {
            let start = frame * channels;
            let mut sum = 0.0f32;
            for channel in 0..channels {
                sum += input[start + channel];
            }
            self.mono.push(sum / channels as f32);
        }

        let step = f64::from(self.from.sample_rate) / f64::from(self.to.sample_rate.max(1));
        let destination_channels = self.to.frame_samples();
        let last = frames - 1;
        while self.position < frames as f64 {
            let index = self.position.floor();
            let index = if index < 0.0 { 0 } else { index as usize };
            let fraction = (self.position - index as f64) as f32;
            let first = self.mono.get(index).copied().unwrap_or(0.0);
            let second = self.mono.get(index + 1).copied().unwrap_or_else(|| {
                self.mono.get(last).copied().unwrap_or(first)
            });
            let sample = first + (second - first) * fraction;
            for _ in 0..destination_channels {
                output.push(sample);
            }
            self.position += step;
        }
        self.position -= frames as f64;
        if self.position < 0.0 {
            self.position = 0.0;
        }
    }
}

impl StreamFormat {
    fn is_usable(&self) -> bool {
        self.sample_rate > 0 && self.channels > 0 && self.channels <= 8
    }
}

/// Bounded FIFO of `f32` samples.
///
/// Producers never block. When the ring is full the oldest samples are
/// dropped, which keeps call audio close to real time instead of growing an
/// unbounded delay.
#[derive(Debug)]
pub struct SampleRing {
    capacity: usize,
    samples: VecDeque<f32>,
    dropped: u64,
}

impl SampleRing {
    /// Create a ring that holds `capacity` samples (minimum 1).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            samples: VecDeque::with_capacity(capacity),
            dropped: 0,
        }
    }

    /// Append samples and return how many were accepted.
    pub fn push(&mut self, data: &[f32]) -> usize {
        let mut accepted = 0usize;
        for &sample in data {
            if self.samples.len() >= self.capacity {
                self.samples.pop_front();
                self.dropped = self.dropped.saturating_add(1);
            }
            self.samples.push_back(sample);
            accepted += 1;
        }
        accepted
    }

    /// Copy up to `output.len()` samples and return how many were copied.
    pub fn pop(&mut self, output: &mut [f32]) -> usize {
        let count = output.len().min(self.samples.len());
        for slot in output.iter_mut().take(count) {
            *slot = self.samples.pop_front().unwrap_or(0.0);
        }
        count
    }

    /// Fill `output` with samples, padding with silence at the end.
    pub fn pop_padded(&mut self, output: &mut [f32]) -> usize {
        let copied = self.pop(output);
        for slot in output.iter_mut().skip(copied) {
            *slot = 0.0;
        }
        copied
    }

    /// Samples currently buffered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// True when no sample is buffered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Samples dropped because the ring was full.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Drop every buffered sample.
    pub fn clear(&mut self) {
        self.samples.clear();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn converted(from: StreamFormat, to: StreamFormat, input: &[f32]) -> Vec<f32> {
        let mut converter = Converter::new(from, to).unwrap();
        let mut output = Vec::new();
        converter.convert(input, &mut output);
        output
    }

    #[test]
    fn format_validates_zero_fields() {
        assert!(StreamFormat::new(48_000, 2).is_some());
        assert!(StreamFormat::new(0, 2).is_none());
        assert!(StreamFormat::new(48_000, 0).is_none());
        assert_eq!(StreamFormat::mono16k().frames(32), 32);
        assert_eq!(StreamFormat::mono16k().duration_ms(16), 1);
    }

    #[test]
    fn stereo_is_downmixed_to_mono() {
        let input = [1.0, 0.0, 0.5, 0.5];
        let output = converted(
            StreamFormat::new(16_000, 2).unwrap(),
            StreamFormat::mono16k(),
            &input,
        );
        assert_eq!(output, vec![0.5, 0.5]);
    }

    #[test]
    fn mono_is_upmixed_to_stereo() {
        let input = [0.25, -0.25];
        let output = converted(
            StreamFormat::mono16k(),
            StreamFormat::new(16_000, 2).unwrap(),
            &input,
        );
        assert_eq!(output, vec![0.25, 0.25, -0.25, -0.25]);
    }

    #[test]
    fn resampling_48k_to_16k_keeps_the_length_and_dc() {
        let input = vec![0.75f32; 48_000];
        let output = converted(
            StreamFormat::new(48_000, 1).unwrap(),
            StreamFormat::mono16k(),
            &input,
        );
        assert!((output.len() as i64 - 16_000).abs() <= 2);
        assert!(output.iter().all(|sample| (*sample - 0.75).abs() < 0.001));
    }

    #[test]
    fn resampling_continues_across_packets() {
        let from = StreamFormat::new(48_000, 1).unwrap();
        let to = StreamFormat::mono16k();
        let mut converter = Converter::new(from, to).unwrap();
        let mut first = Vec::new();
        let mut second = Vec::new();
        converter.convert(&vec![0.0; 480], &mut first);
        converter.convert(&vec![0.0; 480], &mut second);
        let total = first.len() + second.len();
        assert!((total as i64 - 320).abs() <= 2);
    }

    #[test]
    fn invalid_converter_is_rejected() {
        assert!(Converter::new(StreamFormat { sample_rate: 0, channels: 1 }, StreamFormat::mono16k()).is_none());
    }

    #[test]
    fn ring_drops_the_oldest_samples() {
        let mut ring = SampleRing::new(3);
        ring.push(&[1.0, 2.0, 3.0, 4.0]);
        let mut output = [0.0f32; 3];
        assert_eq!(ring.pop(&mut output), 3);
        assert_eq!(output, [2.0, 3.0, 4.0]);
        assert_eq!(ring.dropped(), 1);
        assert!(ring.is_empty());
    }

    #[test]
    fn ring_pads_with_silence() {
        let mut ring = SampleRing::new(4);
        ring.push(&[0.5]);
        let mut output = [1.0f32; 4];
        assert_eq!(ring.pop_padded(&mut output), 1);
        assert_eq!(output, [0.5, 0.0, 0.0, 0.0]);
    }
}
