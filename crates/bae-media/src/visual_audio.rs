//! Sample the chosen layer for the two audio-driven Generate effects.
use crate::audio::sample_to_time;
use crate::item_sound::ItemSound;
use crate::{AudioSource, FileAudio, MediaError};
use bae_anim::LayerTiming;
use bae_model::Time;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use symphonia::core::dsp::{complex::Complex, fft::Fft};

pub const RATE: u32 = 44_100;
/// The largest FFT the spectrum uses (symphonia's own limit, 65536, breaks
/// its table-driven transform).
const LARGEST_FFT: usize = 1 << 15;
#[derive(Default)]
pub struct AudioWindows(HashMap<PathBuf, FileAudio>);
impl std::fmt::Debug for AudioWindows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioWindows")
            .field("sources", &self.0.len())
            .finish()
    }
}
impl AudioWindows {
    /// A window on the composition clock. Muting a layer's speakers leaves its source available.
    pub fn read(
        &mut self,
        path: &Path,
        sound: ItemSound,
        timing: LayerTiming,
        start: Time,
        count: usize,
        channel: i64,
    ) -> Result<Vec<f32>, MediaError> {
        let source = match self.0.entry(path.to_owned()) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(FileAudio::open(path)?),
        };
        Self::read_source(source, sound, timing, start, count, channel)
    }

    /// What footage `sound` of `path` sounds like from its second `from` on: `count`
    /// pairs (left, right), `rate` a second, whatever layers make of it. Between the
    /// file's samples it is a straight line, as AE gives it to plug-ins.
    pub fn stereo(
        &mut self,
        path: &Path,
        sound: ItemSound,
        from: f64,
        count: usize,
        rate: u32,
    ) -> Result<Vec<f32>, MediaError> {
        // Few files are open at a time.
        if self.0.len() >= 8 && !self.0.contains_key(path) {
            self.0.clear();
        }
        let source = match self.0.entry(path.to_owned()) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(FileAudio::open(path)?),
        };
        let mut out = vec![0.0; count * 2];
        let (own, ch) = (
            source.info().sample_rate,
            usize::from(source.info().channels),
        );
        let (start, step) = (from * f64::from(own), f64::from(own) / f64::from(rate));
        // The first sample that is not before the file.
        let skip = (-start / step).ceil().max(0.0) as usize;
        if skip >= count || rate == 0 || ch == 0 {
            return Ok(out);
        }
        let at = |i: usize| start + i as f64 * step;
        let first = at(skip).max(0.0).floor() as u64;
        let needed = at(count - 1).floor() as u64 - first + 2;
        let mut joined = Vec::new();
        let pcm = sound.read(source, &mut joined, first, needed)?;
        let frames = pcm.len() / ch;
        for (i, pair) in out.as_chunks_mut::<2>().0.iter_mut().enumerate().skip(skip) {
            let p = (at(i) - first as f64).max(0.0);
            let row = p as usize;
            if row >= frames {
                break;
            }
            for (side, v) in pair.iter_mut().enumerate() {
                let read = |row: usize| pcm[row.min(frames - 1) * ch + side.min(ch - 1)];
                let here = read(row);
                *v = here + (read(row + 1) - here) * p.fract() as f32;
            }
        }
        Ok(out)
    }

    /// Sample an already prepared source, including its decoder's PCM read-ahead.
    /// `sound`: what its footage item makes of it.
    pub fn read_source(
        source: &mut FileAudio,
        sound: ItemSound,
        timing: LayerTiming,
        start: Time,
        count: usize,
        channel: i64,
    ) -> Result<Vec<f32>, MediaError> {
        let sr = f64::from(source.info().sample_rate);
        let mut joined = Vec::new();
        let time = |i: usize| start + sample_to_time(i as i64, RATE);
        let pos = |i| timing.layer_time(time(i)).as_seconds() * sr;
        let mut out = vec![0.0; count];
        for (chunk, window) in out.chunks_mut(1024).enumerate() {
            let i = chunk * 1024;
            let Some(a) = (i..i + window.len()).find(|&j| timing.is_active(time(j))) else {
                continue;
            };
            let b = (a..i + window.len())
                .take_while(|&j| timing.is_active(time(j)))
                .last()
                .unwrap_or(a);
            let x = pos(a);
            let y = pos(b);
            if x.max(y) < 0.0 {
                continue;
            }
            let first = x.min(y).max(0.0).floor() as u64;
            let ch = usize::from(source.info().channels);
            let count = x.max(y).floor() as u64 - first + 2;
            let pcm = sound.read(source, &mut joined, first, count)?;
            let frames = pcm.len() / ch;
            for j in a..=b {
                let p = pos(j) - first as f64;
                if !(0.0..frames as f64).contains(&p) {
                    continue;
                }
                let ix = p.floor() as usize;
                let read = |row: usize| {
                    let left = pcm[row * ch];
                    let right = pcm[row * ch + 1.min(ch - 1)];
                    match channel {
                        2 => left,
                        3 => right,
                        _ => (left + right) * 0.5,
                    }
                };
                let l = read(ix);
                window[j - i] = l + (read((ix + 1).min(frames - 1)) - l) * p.fract() as f32;
            }
        }
        Ok(out)
    }
}

/// AE's Audio Waveform samples: the window's sample intervals cut into
/// `points` equal blocks, each block's lowest and highest value (`[min, max]`
/// per block, its last sample shared with the next block).
pub fn waveform(pcm: &[f32], points: usize) -> Vec<f64> {
    let last = pcm.len().saturating_sub(1);
    (0..points)
        .flat_map(|j| {
            if pcm.is_empty() {
                return [0.0; 2];
            }
            let a = j * last / points;
            let b = ((j + 1) * last / points).max(a);
            let block = &pcm[a..=b];
            let lo = block.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = block.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            [f64::from(lo), f64::from(hi)]
        })
        .collect()
}

/// FFT plans are private to the evaluator, so an export cannot hold up a preview.
#[derive(Default)]
pub struct SpectrumPlans {
    plans: HashMap<usize, Fft>,
    /// FFT work buffer, reused across calls.
    bins: Vec<Complex<f32>>,
    /// The chirp filter's spectrum for the last (FFT size, bands, band step).
    filter: (usize, usize, u64, Vec<Complex<f32>>),
}

impl SpectrumPlans {
    fn startup_plans() -> &'static parking_lot::Mutex<Option<Self>> {
        static PLANS: std::sync::OnceLock<parking_lot::Mutex<Option<SpectrumPlans>>> =
            std::sync::OnceLock::new();
        PLANS.get_or_init(|| parking_lot::Mutex::new(Some(Self::build(true))))
    }

    /// Called from the effects warm-up registry, once across devices and pixel formats.
    pub fn prewarm() {
        Self::startup_plans();
    }

    /// The first viewer takes the startup plans. Other viewers share the warm twiddle tables.
    pub fn for_preview() -> Self {
        let ready = Self::startup_plans().lock().take();
        ready.unwrap_or_else(|| Self::build(false))
    }

    fn build(warm_tables: bool) -> Self {
        let mut plans = Self::default();
        for size in (6..=14).map(|power| 1 << power) {
            let mut plan = Fft::new(size);
            if warm_tables {
                plan.fft_inplace(&mut vec![Complex::new(0.0, 0.0); size]);
            }
            plans.plans.insert(size, plan);
        }
        plans
    }

    /// AE's Audio Spectrum analysis of `pcm` at `RATE` (AE also resamples to
    /// 44.1 kHz linearly): band `k` is the Hamming-windowed spectrum at
    /// `start + k * (end - start) / bands` Hz, scaled so a sine of amplitude 1
    /// reads 0.54 (the window's mean). Evaluated exactly at those frequencies
    /// with a chirp-z transform, in blocks of at most `LARGEST_FFT`.
    pub fn spectrum(&mut self, pcm: &[f32], bands: usize, start: f64, end: f64) -> Vec<f64> {
        let n = pcm.len();
        if n == 0 || bands == 0 {
            return vec![0.0; bands];
        }
        let tau = std::f64::consts::TAU;
        let w0 = tau * start / f64::from(RATE);
        let dw = tau * (end - start) / bands as f64 / f64::from(RATE);
        let size = (n + bands - 1).next_power_of_two().clamp(64, LARGEST_FFT);
        let block = size - bands + 1;
        let chirp = |j: usize, sign: f64| {
            let phase = sign * dw * 0.5 * (j as f64) * (j as f64);
            Complex::new(phase.cos() as f32, phase.sin() as f32)
        };
        let fft = self.plans.entry(size).or_insert_with(|| Fft::new(size));
        let key = (size, bands, dw.to_bits());
        if (self.filter.0, self.filter.1, self.filter.2) != key {
            let mut h = vec![Complex::new(0.0, 0.0); size];
            for (j, v) in h.iter_mut().enumerate().take(bands) {
                *v = chirp(j, 1.0);
            }
            for j in 1..block {
                h[size - j] = chirp(j, 1.0);
            }
            fft.fft_inplace(&mut h);
            self.filter = (size, bands, dw.to_bits(), h);
        }
        let filter = &self.filter.3;
        let bins = &mut self.bins;
        bins.resize(size, Complex::new(0.0, 0.0));
        let last = (n - 1).max(1) as f64;
        let mut sums = vec![(0.0_f64, 0.0_f64); bands];
        for first in (0..n).step_by(block) {
            bins.fill(Complex::new(0.0, 0.0));
            for (j, (z, &x)) in bins.iter_mut().zip(&pcm[first..]).take(block).enumerate() {
                let i = first + j;
                let weight = 0.54 - 0.46 * (tau * i as f64 / last).cos();
                let phase = -(w0 * j as f64 + dw * 0.5 * (j as f64) * (j as f64));
                let a = weight * f64::from(x);
                *z = Complex::new((a * phase.cos()) as f32, (a * phase.sin()) as f32);
            }
            fft.fft_inplace(bins);
            // The inverse transform as the conjugate of a forward one.
            for (z, h) in bins.iter_mut().zip(filter) {
                *z = (*z * *h).conj();
            }
            fft.fft_inplace(bins);
            for (k, sum) in sums.iter_mut().enumerate() {
                let c = bins[k].conj() * chirp(k, -1.0);
                // This block starts `first` samples into the window.
                let shift = -(w0 + dw * k as f64) * first as f64;
                let (s, co) = shift.sin_cos();
                let (re, im) = (f64::from(c.re), f64::from(c.im));
                sum.0 += re * co - im * s;
                sum.1 += re * s + im * co;
            }
        }
        let scale = 2.0 / (n as f64 * size as f64);
        sums.iter().map(|(re, im)| re.hypot(*im) * scale).collect()
    }
}

impl std::fmt::Debug for SpectrumPlans {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpectrumPlans")
            .field("plans", &self.plans.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// AE 26.2 drew a 440 Hz sine of amplitude 0.5 over 90 ms, bands 1.875 Hz
    /// apart from 380 Hz, with Maximum Height 480 as these bar lengths.
    #[test]
    fn a_sine_reads_like_ae() {
        let n = (0.09 * f64::from(RATE)).round() as usize;
        let pcm: Vec<f32> = (0..n)
            .map(|i| (0.5 * (TAU * 440.0 * i as f64 / f64::from(RATE)).sin()) as f32)
            .collect();
        let bands = SpectrumPlans::default().spectrum(&pcm, 64, 380.0, 500.0);
        for (band, ae) in [
            (32, 129.57),
            (25, 37.81),
            (39, 37.78),
            (22, 6.43),
            (12, 0.72),
        ] {
            let height = bands[band] * 480.0;
            assert!((height - ae).abs() < 0.4, "band {band}: {height} (AE {ae})");
        }
    }

    /// What AE 26.2.1 gave a plug-in of three seconds whose left channel counts its
    /// samples and the right one their hundreds: two frames before the start on, and
    /// at a higher rate.
    #[test]
    fn a_layer_sounds_to_plug_ins_as_in_ae() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ramp.wav");
        let (create, int) = (crate::wav::WavWriter::create_with, crate::pcm::Pcm::Int16);
        let mut wav = create(&path, RATE, 2, int).unwrap();
        let v = |n: i32| n as f32 / 32768.0;
        let frames: Vec<_> = (0..3 * 44_100)
            .map(|i| [v(i % 30_000 - 15_000), v(i / 100)])
            .collect();
        wav.write(&frames).unwrap();
        wav.finish().unwrap();
        let mut open = AudioWindows::default();
        let mut hear = |from, count, rate| -> Vec<f32> {
            let heard = open.stereo(&path, ItemSound::default(), from, count, rate);
            heard.unwrap().iter().map(|v| v * 32768.0).collect()
        };
        let early = hear(-0.08, 8820, RATE);
        assert_eq!(early[..2 * 3528], vec![0.0; 2 * 3528]);
        assert_eq!(
            early[2 * 3528..2 * 3528 + 4],
            [-15000.0, 0.0, -14999.0, 0.0]
        );
        assert_eq!(
            early[2 * 8817..],
            [-9711.0, 52.0, -9710.0, 52.0, -9709.0, 52.0]
        );
        let faster = hear(0.0, 4800, 48_000);
        for (i, ae) in [(1, -14999.08), (2, -14998.16), (4797, -10592.76)] {
            assert!((faster[i * 2] - ae).abs() < 0.01, "sample {i}");
        }
        // The end, and long after it.
        let last = hear(2.9, 22_050, RATE);
        assert_eq!(last[..2], [-7110.0, 1278.0]);
        assert_eq!(last[2 * 4410..], vec![0.0; 2 * (22_050 - 4410)]);
        assert_eq!(hear(1000.0, 100, RATE), vec![0.0; 200]);
    }

    /// Waveform blocks split the sample intervals; neighbours share their
    /// boundary sample.
    #[test]
    fn waveform_blocks_keep_their_extremes() {
        let pcm = [0.0, 0.5, -0.5, 0.25, 1.0];
        assert_eq!(waveform(&pcm, 2), vec![-0.5, 0.5, -0.5, 1.0]);
    }

    /// Windows longer than one FFT are added up block by block.
    #[test]
    fn long_windows_match_the_direct_transform() {
        let n = 70_000;
        let pcm: Vec<f32> = (0..n)
            .map(|i| ((i * 7919 % 1013) as f32 / 1013.0 - 0.5) * (i as f32 * 0.003).sin())
            .collect();
        let bands = SpectrumPlans::default().spectrum(&pcm, 16, 50.0, 4000.0);
        for (k, value) in bands.iter().enumerate() {
            let w = TAU * (50.0 + k as f64 * (4000.0 - 50.0) / 16.0) / f64::from(RATE);
            let (mut re, mut im) = (0.0, 0.0);
            for (i, x) in pcm.iter().enumerate() {
                let weight = 0.54 - 0.46 * (TAU * i as f64 / (n - 1) as f64).cos();
                re += weight * f64::from(*x) * (w * i as f64).cos();
                im -= weight * f64::from(*x) * (w * i as f64).sin();
            }
            let direct = 2.0 * re.hypot(im) / n as f64;
            assert!(
                (value - direct).abs() < 1e-4,
                "band {k}: {value} vs {direct}"
            );
        }
    }
}
