//! Native preview and CTI scrubbing. One producer fills an SPSC ring. The device
//! callback copies those samples and publishes the DAC clock without taking locks.
mod clock;
#[cfg(test)]
mod measure;
mod producer;

use crate::audio::sample_to_time;
use crate::mix::AudioMix;
use bae_model::{Time, TimeRange};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use rtrb::{Consumer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};

const BLOCK_FRAMES: usize = 512;
struct Block {
    epoch: u64,
    len: usize,
    samples: [[f32; 2]; BLOCK_FRAMES],
}
impl Default for Block {
    fn default() -> Self {
        Self {
            epoch: 0,
            len: 0,
            samples: [[0.0; 2]; BLOCK_FRAMES],
        }
    }
}

#[derive(Default)]
struct Monitor {
    epoch: AtomicU64,
    repeat: AtomicBool,
    failed: AtomicBool,
    ended_epoch: AtomicU64,
    ended_at: AtomicU64,
    clock: clock::Clock,
    gain: AtomicU32,
    muted: AtomicBool,
    /// Silent, the sound kept at its place ([`AudioOutput::cue`]).
    held: AtomicBool,
    /// Silent while a picture is late ([`AudioOutput::hold_for_video`]).
    video_wait: AtomicBool,
    /// Another mix waits to be heard ([`AudioOutput::swap`]).
    coming: AtomicBool,
    /// How many blocks wait for the device where somebody mixes; 0: as many as fit.
    short: AtomicUsize,
    /// The epoch the producer has sound for.
    ready_epoch: AtomicU64,
    /// Stereo peaks (f32 bits; non-negative, so they order like integers) since
    /// the meter last read them: every block raises them, the meter takes them.
    peaks: [AtomicU32; 2],
    // Bit 0 routes L to output 2, bit 1 routes R to output 1. Zero is stereo.
    routing: AtomicU32,
    /// The last device buffer carried preview samples.
    audible: AtomicBool,
}

struct Sink {
    ring: Consumer<Block>,
    monitor: Arc<Monitor>,
    epoch: u64,
    offset: usize,
    consumed: u64,
}
impl Sink {
    fn pull<T: Sample + FromSample<f32>>(&mut self, data: &mut [T], channels: usize, nanos: u64) {
        data.fill(T::EQUILIBRIUM);
        let epoch = self.monitor.epoch.load(Ordering::Acquire);
        if epoch != self.epoch {
            self.epoch = epoch;
            self.offset = 0;
            self.consumed = 0;
        }
        if self.monitor.held.load(Ordering::Acquire) {
            // The sound from before the seek makes room for the new one.
            while self.ring.peek().is_ok_and(|block| block.epoch < epoch) {
                self.ring.pop().expect("peeked block");
            }
            self.monitor.audible.store(false, Ordering::Relaxed);
            return;
        }
        if self.monitor.video_wait.load(Ordering::Acquire) {
            self.monitor.audible.store(false, Ordering::Relaxed);
            return;
        }
        let gain = if self.monitor.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            f32::from_bits(self.monitor.gain.load(Ordering::Relaxed))
        };
        let routing = self.monitor.routing.load(Ordering::Relaxed);
        let mut peaks = [0.0_f32; 2];
        let first = self.consumed;
        let mut output = data.chunks_exact_mut(channels);
        while output.len() > 0 {
            let Ok(block) = self.ring.peek() else { break };
            if block.epoch > epoch {
                break;
            }
            if block.epoch != epoch {
                self.ring.pop().expect("peeked block");
                self.offset = 0;
                continue;
            }
            if block.len == 0 {
                self.monitor
                    .ended_at
                    .store(self.consumed, Ordering::Relaxed);
                self.monitor.ended_epoch.store(epoch, Ordering::Release);
                self.ring.pop().expect("end marker");
                break;
            }
            let count = (block.len - self.offset).min(output.len());
            for (frame, out) in block.samples[self.offset..self.offset + count]
                .iter()
                .zip(output.by_ref())
            {
                let frame = frame.map(|v| v * gain);
                for (peak, sample) in peaks.iter_mut().zip(frame) {
                    *peak = peak.max(sample.abs());
                }
                if channels == 1 {
                    out[0] = T::from_sample(((frame[0] + frame[1]) * 0.5).clamp(-1.0, 1.0));
                } else {
                    let mut mapped = [0.0; 2];
                    mapped[usize::from(routing & 1 != 0)] += frame[0];
                    mapped[usize::from(routing & 2 == 0)] += frame[1];
                    out[0] = T::from_sample(mapped[0].clamp(-1.0, 1.0));
                    out[1] = T::from_sample(mapped[1].clamp(-1.0, 1.0));
                }
            }
            self.consumed += count as u64;
            self.offset += count;
            if self.offset == block.len {
                self.ring.pop().expect("consumed block");
                self.offset = 0;
            }
        }
        for (held, peak) in self.monitor.peaks.iter().zip(peaks) {
            held.fetch_max(peak.to_bits(), Ordering::Relaxed);
        }
        if self.consumed != first {
            self.monitor
                .clock
                .publish(epoch, nanos, first, self.consumed - first);
        }
        self.monitor
            .audible
            .store(self.consumed != first, Ordering::Relaxed);
    }
}

/// Devices visible on the native audio host when the output was negotiated.
#[derive(Debug, Default)]
pub struct OutputDevices {
    pub default_name: String,
    /// Stable backend ID and user-visible name.
    pub outputs: Arc<[(String, String)]>,
}

impl OutputDevices {
    /// Enumerate on the device worker. Some drivers block while enumerating.
    pub fn enumerate() -> Self {
        let host = cpal::default_host();
        let default_name = host
            .default_output_device()
            .and_then(|device| device.description().ok())
            .map(|description| description.name().to_owned())
            .unwrap_or_default();
        let outputs = host
            .output_devices()
            .into_iter()
            .flatten()
            .filter_map(|device| {
                Some((
                    device.id().ok()?.to_string(),
                    device.description().ok()?.name().to_owned(),
                ))
            })
            .collect();
        Self {
            default_name,
            outputs,
        }
    }
}

/// Native output selection and requested device buffer duration.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct OutputConfig {
    pub device_id: String,
    pub latency_ms: u32,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            device_id: "system_default".into(),
            latency_ms: 200,
        }
    }
}

/// Device with a reusable decoding/mixing thread.
pub struct AudioOutput {
    stream: cpal::Stream,
    commands: Sender<producer::Command>,
    monitor: Arc<Monitor>,
    rate: u32,
    device_name: String,
    channels: u16,
    buffer_frames: Option<u32>,
}
impl std::fmt::Debug for AudioOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioOutput")
            .field("rate", &self.rate)
            .finish_non_exhaustive()
    }
}

impl AudioOutput {
    /// Negotiate the device's native sample format and start the producer.
    pub fn open() -> Result<Self, String> {
        Self::open_with(&OutputConfig::default())
    }

    /// Open the selected endpoint with a buffer supported by the device.
    pub fn open_with(request: &OutputConfig) -> Result<Self, String> {
        let host = cpal::default_host();
        // A saved device that is gone (unplugged, renamed) plays on the
        // system's default output instead of going silent.
        let device = (request.device_id != "system_default")
            .then(|| request.device_id.parse().ok())
            .flatten()
            .and_then(|id| host.device_by_id(&id))
            .or_else(|| host.default_output_device())
            .ok_or("Audio output device unavailable")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let rate = config.sample_rate();
        let channels = config.channels();
        let device_name = device
            .description()
            .map(|d| d.name().to_owned())
            .unwrap_or_default();
        let requested_frames =
            (u64::from(rate) * u64::from(request.latency_ms.clamp(1, 500))).div_ceil(1000) as u32;
        let mut stream_config = config.config();
        // Audio Hardware > Latency caps the device buffer (AE): the device's
        // own buffer unless the setting asks for less, so the default never
        // plays later than the device would by itself.
        let device_frames = default_buffer_frames(&device, &stream_config, config.sample_format());
        let mut frames = device_frames.unwrap_or(requested_frames);
        if let cpal::SupportedBufferSize::Range { min, max } = *config.buffer_size()
            && device_frames.is_none_or(|d| requested_frames < d)
        {
            frames = requested_frames.clamp(min, max);
            stream_config.buffer_size = cpal::BufferSize::Fixed(frames);
        }
        let (writer, reader) = RingBuffer::new(queued(frames, rate));
        let monitor = Arc::new(Monitor {
            gain: AtomicU32::new(1.0_f32.to_bits()),
            short: AtomicUsize::new(at_least(frames)),
            ..Monitor::default()
        });
        let sink = Sink {
            ring: reader,
            monitor: monitor.clone(),
            epoch: 0,
            consumed: 0,
            offset: 0,
        };
        macro_rules! build {
            ($t:ty) => {
                stream::<$t>(&device, stream_config, sink)
            };
        }
        let stream = match config.sample_format() {
            SampleFormat::F32 => build!(f32),
            SampleFormat::I16 => build!(i16),
            SampleFormat::I24 => build!(cpal::I24),
            SampleFormat::U16 => build!(u16),
            SampleFormat::I32 => build!(i32),
            SampleFormat::F64 => build!(f64),
            format => return Err(format!("Unsupported output format: {format}")),
        }
        .map_err(|e| e.to_string())?;
        let buffer_frames = stream.buffer_size().ok().filter(|size| *size > 0);
        stream.play().map_err(|e| e.to_string())?;
        let (commands, messages) = mpsc::channel();
        let worker_monitor = monitor.clone();
        std::thread::Builder::new()
            .name("bae-audio-mix".into())
            .spawn(move || producer::run(&messages, writer, &worker_monitor, rate))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stream,
            commands,
            monitor,
            rate,
            device_name,
            channels,
            buffer_frames,
        })
    }

    /// Install a snapshot on the producer. Media probing happens there.
    pub fn prepare(&self, mix: AudioMix) {
        self.monitor.epoch.fetch_add(1, Ordering::AcqRel);
        let _ = self.commands.send(producer::Command::Prepare(mix));
    }
    /// Go on with another mix of the same while this one is heard: without a gap, and the clock
    /// runs on. The new one is heard once all of it can be read, a few blocks later.
    pub fn swap(&self, mix: AudioMix) {
        self.monitor.coming.store(true, Ordering::Release);
        let _ = self.commands.send(producer::Command::Swap(mix));
    }

    /// The mix that is made ready to be heard is the last one it was given.
    pub fn settled(&self) -> bool {
        !self.monitor.coming.load(Ordering::Acquire)
    }

    /// Start or seek within the prepared mix; retain its decoders.
    pub fn seek(&self, from: Time, range: TimeRange, repeat: bool) {
        self.hold(false);
        self.start(from, range, repeat);
    }

    /// Get the sound from `from` on ready ([`AudioOutput::ready`]) without
    /// playing it: opening a file and reading its first samples takes a
    /// while, on a network drive seconds. [`AudioOutput::release`] plays it.
    pub fn cue(&self, from: Time, range: TimeRange, repeat: bool) {
        self.hold(true);
        self.start(from, range, repeat);
    }

    /// The sound asked for last can be heard at once.
    pub fn ready(&self) -> bool {
        self.monitor.ready_epoch.load(Ordering::Acquire)
            == self.monitor.epoch.load(Ordering::Acquire)
    }

    /// Play what was [cued](AudioOutput::cue), from its first sample.
    pub fn release(&self) {
        self.hold(false);
    }

    fn start(&self, from: Time, range: TimeRange, repeat: bool) {
        self.hold_for_video(false);
        self.set_loop(repeat);
        let epoch = self.monitor.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.commands.send(producer::Command::Seek {
            epoch,
            at: from,
            range,
        });
    }
    fn heard(&self) -> u64 {
        let now = self.stream.now().as_nanos() as u64;
        self.monitor
            .clock
            .heard(self.monitor.epoch.load(Ordering::Acquire), now, self.rate)
    }
    /// Samples heard since the latest seek, measured against DAC presentation time.
    pub fn elapsed(&self) -> Time {
        sample_to_time(self.heard() as i64, self.rate)
    }
    /// The negotiated device sample rate, in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Name and channel count of the stream negotiated during device warm-up.
    pub fn device_info(&self) -> (&str, u16) {
        (&self.device_name, self.channels)
    }
    /// Buffer length actually negotiated by the driver, when provided.
    pub fn buffer_frames(&self) -> Option<u32> {
        self.buffer_frames
    }

    /// Route the left and right program channels on the running output stream.
    pub fn set_channel_mapping(&self, left_to_second: bool, right_to_first: bool) {
        let routing = u32::from(left_to_second) | (u32::from(right_to_first) << 1);
        self.monitor.routing.store(routing, Ordering::Relaxed);
    }
    /// The operating system invalidated the audio stream.
    pub fn device_lost(&self) -> bool {
        self.monitor.failed.load(Ordering::Relaxed)
    }
    /// The last queued sample has reached the speakers, or the device was lost.
    pub fn finished(&self) -> bool {
        let epoch = self.monitor.epoch.load(Ordering::Acquire);
        self.device_lost()
            || (epoch != 0
                && self.monitor.ended_epoch.load(Ordering::Acquire) == epoch
                && self.heard() >= self.monitor.ended_at.load(Ordering::Relaxed))
    }
    /// Change the active work area's repeat mode.
    pub fn set_loop(&self, repeat: bool) {
        self.monitor.repeat.store(repeat, Ordering::Relaxed);
    }
    /// Mute monitoring while the device clock and producer continue advancing.
    pub fn set_muted(&self, muted: bool) {
        self.monitor.muted.store(muted, Ordering::Relaxed);
    }

    /// Pause the sound while the picture due is late: the callback outputs
    /// silence and keeps its exact position in the ring.
    pub fn hold_for_video(&self, hold: bool) {
        self.monitor.video_wait.store(hold, Ordering::Release);
    }

    /// The callback outputs silence and keeps its exact position in the ring.
    fn hold(&self, hold: bool) {
        self.monitor.held.store(hold, Ordering::Release);
    }

    /// Change the monitor gain in linear amplitude.
    pub fn set_gain(&self, gain: f32) {
        self.monitor.gain.store(gain.to_bits(), Ordering::Relaxed);
    }

    /// Stereo peaks after monitor gain and before device clipping, since the
    /// last call (the meter reads once per frame and sees every block's peak).
    pub fn peaks(&self) -> [f32; 2] {
        self.monitor
            .peaks
            .each_ref()
            .map(|p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
    }

    /// The device's last buffer carried preview samples: false from the first
    /// buffer after [`Self::stop`] (or the end of the range) on.
    pub fn audible(&self) -> bool {
        self.monitor.audible.load(Ordering::Relaxed)
    }

    /// Silence queued audio while retaining the device and the prepared sources.
    pub fn stop(&self) {
        self.hold(false);
        self.hold_for_video(false);
        self.monitor.epoch.fetch_add(1, Ordering::AcqRel);
        let _ = self.commands.send(producer::Command::Stop);
    }
}

/// How much sound waits for the device, in milliseconds: what the thread that mixes
/// can be held up by without anybody hearing it. A seek, and a stop, pass over it.
const QUEUED_MS: u64 = 250;

/// How many blocks wait for a device that takes `frames` at once.
fn queued(frames: u32, rate: u32) -> usize {
    let spare = u64::from(rate) * QUEUED_MS / 1000;
    at_least(frames).max(spare.div_ceil(BLOCK_FRAMES as u64) as usize)
}

/// How many it cannot do without.
fn at_least(frames: u32) -> usize {
    (frames as usize)
        .div_ceil(BLOCK_FRAMES)
        .saturating_mul(2)
        .max(4)
}

/// The buffer the device picks on its own (a silent probe stream).
fn default_buffer_frames(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: SampleFormat,
) -> Option<u32> {
    let probe = device
        .build_output_stream_raw(*config, format, |_, _| {}, |_| {}, None)
        .ok()?;
    probe.buffer_size().ok().filter(|n| *n > 0)
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut sink: Sink,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels);
    let monitor = sink.monitor.clone();
    device.build_output_stream(
        config,
        move |data: &mut [T], info| {
            sink.pull(data, channels, info.timestamp().playback.as_nanos() as u64)
        },
        move |error| {
            tracing::warn!(%error, "Audio device callback");
            if !matches!(
                error.kind(),
                cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied
            ) {
                monitor.failed.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another mix comes in while one plays: every sample is there, none jumps, and in the end it
    /// is the new one. One that cannot be read yet is waited for while the old one plays on.
    #[test]
    fn another_mix_comes_without_a_gap() {
        use crate::mix::opening::made;

        let folder = tempfile::tempdir().unwrap();
        let [old, new] = [("old", 0.25), ("new", 0.75)].map(|(name, value)| {
            let path = folder.path().join(format!("{name}.wav"));
            std::fs::write(&path, made::a_second_of(value)).unwrap();
            path
        });
        let (writer, mut ring) = RingBuffer::<Block>::new(4);
        let monitor = Arc::new(Monitor::default());
        let (commands, messages) = mpsc::channel();
        let of = monitor.clone();
        let producer = std::thread::spawn(move || producer::run(&messages, writer, &of, 48_000));
        let send = |command| commands.send(command).unwrap();
        send(producer::Command::Prepare(made::of(&[&old])));
        let range = TimeRange::new(Time::ZERO, Time::ONE_SECOND);
        let (epoch, at) = (7, Time::ZERO);
        send(producer::Command::Seek { epoch, at, range });
        let mut heard = Vec::new();
        let begun = std::time::Instant::now();
        while begun.elapsed().as_secs() < 20 {
            let Ok(block) = ring.pop() else {
                std::thread::yield_now();
                continue;
            };
            // (Not all at once: a file takes a moment to be opened.)
            std::thread::sleep(std::time::Duration::from_millis(3));
            assert_eq!(block.epoch, epoch);
            if block.len == 0 {
                break;
            }
            heard.extend(block.samples[..block.len].iter().map(|s| s[0]));
            if heard.len() == 10 * BLOCK_FRAMES {
                monitor.coming.store(true, Ordering::Release);
                send(producer::Command::Swap(made::of(&[&new])));
            }
        }
        assert_eq!(heard.len(), 48_000);
        assert!(!monitor.coming.load(Ordering::Acquire));
        let near = |i: usize, is: f32| assert!((heard[i] - is).abs() < 1e-3, "{i}: {}", heard[i]);
        near(0, 0.25);
        near(10 * BLOCK_FRAMES, 0.25);
        near(47_999, 0.75);
        let jumps = heard.windows(2).map(|w| (w[1] - w[0]).abs());
        let most = jumps.fold(0.0, f32::max);
        assert!(most < 0.002, "it jumps by {most}");
        drop(commands);
        producer.join().unwrap();
    }

    #[test]
    fn seek_discards_queued_audio_and_underruns_hold_the_dac_clock() {
        let (mut writer, ring) = RingBuffer::new(4);
        let monitor = Arc::new(Monitor {
            gain: AtomicU32::new(1.0_f32.to_bits()),
            ..Monitor::default()
        });
        let mut sink = Sink {
            ring,
            monitor: monitor.clone(),
            epoch: 0,
            offset: 0,
            consumed: 0,
        };
        for (epoch, value) in [(1, 0.25), (2, 0.75)] {
            let mut chunk = writer.write_chunk(1).unwrap();
            let block = &mut chunk.as_mut_slices().0[0];
            block.epoch = epoch;
            block.len = 3;
            block.samples[..3].fill([value; 2]);
            chunk.commit_all();
        }
        let mut mono = [0.0; 2];
        monitor.epoch.store(1, Ordering::Release);
        sink.pull(&mut mono, 1, 1_000_000);
        assert_eq!(mono, [0.25; 2]);
        monitor.epoch.store(2, Ordering::Release);
        sink.pull(&mut mono, 1, 3_000_000);
        assert_eq!(mono, [0.75; 2]);
        sink.pull(&mut mono, 1, 5_000_000);
        assert_eq!(mono, [0.75, 0.0]);
        assert_eq!(monitor.clock.heard(2, 2_500_000, 1000), 0);
        assert_eq!(monitor.clock.heard(2, 4_000_000, 1000), 1);
        assert_eq!(monitor.clock.heard(2, 8_000_000, 1000), 3);

        // The meter keeps the loudest block until it reads it.
        let peak = |i: usize| f32::from_bits(monitor.peaks[i].swap(0, Ordering::Relaxed));
        assert_eq!([peak(0), peak(1)], [0.75, 0.75]);
        // The master fader changes the actual samples. Meters see each peak before clipping.
        monitor.gain.store(2.0_f32.to_bits(), Ordering::Relaxed);
        let mut chunk = writer.write_chunk(1).unwrap();
        let block = &mut chunk.as_mut_slices().0[0];
        block.epoch = 2;
        block.len = 1;
        block.samples[0] = [-0.75, 0.25];
        chunk.commit_all();
        let mut stereo = [0.0; 2];
        sink.pull(&mut stereo, 2, 9_000_000);
        assert_eq!(stereo, [-1.0, 0.5]);
        assert_eq!([peak(0), peak(1)], [1.5, 0.5]);

        // Routing changes on the existing stream. The two sources may share an output.
        for (routing, expected) in [(3, [0.5, -1.0]), (1, [0.0, -1.0]), (2, [-1.0, 0.0])] {
            monitor.routing.store(routing, Ordering::Relaxed);
            let mut chunk = writer.write_chunk(1).unwrap();
            let block = &mut chunk.as_mut_slices().0[0];
            block.epoch = 2;
            block.len = 1;
            block.samples[0] = [-0.75, 0.25];
            chunk.commit_all();
            sink.pull(&mut stereo, 2, 10_000_000);
            assert_eq!(stereo, expected);
        }
    }

    /// Cued: silent, the sound from before the seek gives its place in the
    /// ring to the new one, which then plays from its first sample.
    #[test]
    fn a_held_output_keeps_the_new_sound_and_lets_go_of_the_old() {
        let (mut writer, ring) = RingBuffer::new(2);
        let monitor = Arc::new(Monitor {
            gain: AtomicU32::new(1.0_f32.to_bits()),
            ..Monitor::default()
        });
        let mut sink = Sink {
            ring,
            monitor: monitor.clone(),
            epoch: 0,
            offset: 0,
            consumed: 0,
        };
        let mut write = |epoch, value| {
            let mut chunk = writer.write_chunk(1).unwrap();
            let block = &mut chunk.as_mut_slices().0[0];
            block.epoch = epoch;
            block.len = 2;
            block.samples[..2].fill([value; 2]);
            chunk.commit_all();
        };
        // Full of the old sound.
        write(1, 0.25);
        write(1, 0.25);
        monitor.epoch.store(2, Ordering::Release);
        monitor.held.store(true, Ordering::Release);
        let mut mono = [1.0; 2];
        sink.pull(&mut mono, 1, 0);
        assert_eq!(mono, [0.0; 2]);
        write(2, 0.5);
        write(2, 0.75);
        sink.pull(&mut mono, 1, 1000);
        assert_eq!(mono, [0.0; 2]);
        assert_eq!(monitor.clock.heard(2, 1_000_000_000, 1000), 0);
        monitor.held.store(false, Ordering::Release);
        sink.pull(&mut mono, 1, 2000);
        assert_eq!(mono, [0.5; 2]);
        sink.pull(&mut mono, 1, 3000);
        assert_eq!(mono, [0.75; 2]);
    }

    #[test]
    fn muted_monitor_keeps_consuming_pcm_and_recovers_its_gain() {
        let (mut writer, ring) = RingBuffer::new(1);
        let monitor = Arc::new(Monitor {
            gain: AtomicU32::new(0.5_f32.to_bits()),
            ..Monitor::default()
        });
        let mut sink = Sink {
            ring,
            monitor: monitor.clone(),
            epoch: 0,
            offset: 0,
            consumed: 0,
        };
        let mut chunk = writer.write_chunk(1).unwrap();
        let block = &mut chunk.as_mut_slices().0[0];
        block.len = 4;
        block.samples[..4].fill([0.5, -0.5]);
        chunk.commit_all();
        let mut stereo = [1.; 4];
        monitor.muted.store(true, Ordering::Relaxed);
        sink.pull(&mut stereo, 2, 0);
        assert_eq!(stereo, [0.; 4]);
        assert_eq!(sink.consumed, 2);
        monitor.muted.store(false, Ordering::Relaxed);
        sink.pull(&mut stereo, 2, 1000);
        assert_eq!(stereo, [0.25, -0.25, 0.25, -0.25]);
        assert_eq!(sink.consumed, 4);
    }
}
