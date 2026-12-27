//! Peak envelopes for visible sound layers. A single worker checks and decodes their sources.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use super::*;
use bae_media::{ItemSound, Waveform, conform::ConformedAudio, source_id_for};
use std::sync::Arc;

const CHECK_INTERVAL: Duration = Duration::from_secs(2);
const RETRY_INTERVAL: Duration = Duration::from_secs(5);

struct Cached {
    peaks: Option<(u64, Vec<Waveform>)>,
    // None while a check is queued or running.
    next_check: Option<Instant>,
}

enum PeakUpdate {
    Unchanged,
    Decoded(u64, Vec<Waveform>),
    Unavailable,
}

/// How far above its line a sample is drawn, of the most there is room for: AE
/// draws the square root (26.2.1: a peak of 0.1 is 12 pixels of 38 high, one of
/// 0.5 is 27), so that quiet sound is seen too.
fn drawn(sample: f32) -> f32 {
    sample.abs().min(1.0).sqrt().copysign(sample)
}

/// The waveform row's color: the layer's label, a fifth of the way to white (AE).
pub(super) fn tint(stage: &Stage, layer: &PrimPath) -> egui::Color32 {
    let label = stage
        .prim(layer)
        .and_then(|l| query::static_value(&l, "label"))
        .and_then(|v| v.as_f64());
    let color = theme::label_color(label.unwrap_or_default() as usize);
    color.lerp_to_gamma(egui::Color32::WHITE, 0.2)
}

fn check_file(path: &Path, previous: Option<u64>, cache: Option<&ConformedAudio>) -> PeakUpdate {
    let id = source_id_for(path);
    if previous == Some(id) {
        return PeakUpdate::Unchanged;
    }
    let Ok(mut audio) = ConformedAudio::open_source(cache, path) else {
        return PeakUpdate::Unavailable;
    };
    let Ok(wave) = Waveform::from_source(&mut audio, 128) else {
        return PeakUpdate::Unavailable;
    };
    let mut levels = vec![wave];
    while levels.last().unwrap().buckets() > 2 {
        levels.push(levels.last().unwrap().downsample(2));
    }
    PeakUpdate::Decoded(id, levels)
}

struct Worker {
    requests: Sender<(PathBuf, Option<u64>)>,
    results: Receiver<(PathBuf, PeakUpdate)>,
}

impl Worker {
    fn start(ctx: egui::Context, cache: Option<Arc<ConformedAudio>>) -> Self {
        let (requests, jobs) = mpsc::channel::<(PathBuf, Option<u64>)>();
        let (complete, results) = mpsc::channel();
        std::thread::spawn(move || {
            for (path, previous) in jobs {
                let update = check_file(&path, previous, cache.as_deref());
                if complete.send((path, update)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { requests, results }
    }
}

impl Cached {
    fn finish(&mut self, update: PeakUpdate, now: Instant) {
        match update {
            PeakUpdate::Unchanged => {}
            PeakUpdate::Decoded(id, levels) => self.peaks = Some((id, levels)),
            PeakUpdate::Unavailable => self.peaks = None,
        }
        let delay = if self.peaks.is_some() {
            CHECK_INTERVAL
        } else {
            RETRY_INTERVAL
        };
        self.next_check = Some(now + delay);
    }
}

#[derive(Default)]
pub(crate) struct Waveforms {
    pub(super) cache: Option<Arc<ConformedAudio>>,
    files: HashMap<PathBuf, Cached>,
    worker: Option<Worker>,
}

impl Waveforms {
    fn levels(&mut self, ctx: &egui::Context, file: PathBuf, now: Instant) -> &[Waveform] {
        let worker = self
            .worker
            .get_or_insert_with(|| Worker::start(ctx.clone(), self.cache.clone()));
        for (path, result) in worker.results.try_iter() {
            if let Some(entry) = self.files.get_mut(&path) {
                entry.finish(result, now);
            }
        }
        let entry = self.files.entry(file.clone()).or_insert(Cached {
            peaks: None,
            next_check: Some(now),
        });
        if let Some(due) = entry.next_check {
            if now >= due {
                let previous = entry.peaks.as_ref().map(|(id, _)| *id);
                if worker.requests.send((file, previous)).is_ok() {
                    entry.next_check = None;
                }
            } else {
                ctx.request_repaint_after(due - now);
            }
        }
        entry.peaks.as_ref().map_or(&[], |(_, levels)| levels)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        ui: &Ui,
        stage: &Stage,
        layer: &PrimPath,
        axis: &TimeAxis,
        rect: Rect,
        tint: egui::Color32,
        rectified: bool,
    ) {
        let files = crate::footage_status::FootageStatus::shared(ui.ctx()).latest();
        let Some(asset) = bae_media::audio::layer_footage(stage, layer) else {
            return;
        };
        let file = files.file(&asset);
        let Some(file) = file.or_else(|| bae_media::audio::imported_from(&asset)) else {
            return;
        };
        let sound = ItemSound::of(&asset);
        let levels = self.levels(ui.ctx(), file, Instant::now());
        let Some(fine) = levels.first() else { return };
        let timing = query::layer_timing(stage, layer);
        let start = rect
            .left()
            .max(axis.x(timing.in_point.min(timing.out_point)))
            .ceil() as i32;
        let end = rect
            .right()
            .min(axis.x(timing.in_point.max(timing.out_point)))
            .ceil() as i32;
        let at = |x| timing.layer_time(axis.t(x));
        let seconds_per_point = (at(start as f32 + 1.0) - at(start as f32))
            .as_seconds()
            .abs();
        let samples = seconds_per_point * f64::from(fine.sample_rate);
        let wave = levels
            .iter()
            .rev()
            .find(|w| f64::from(w.frames_per_bucket) <= samples)
            .unwrap_or(fine);
        let painter = ui.painter().with_clip_rect(rect);
        let channels = usize::from(wave.channels);
        let height = rect.height() / channels as f32;
        // One mesh of one-pixel columns instead of a line shape per column
        // and channel (about 4000 shapes for 2000 px of stereo).
        let mut mesh = egui::epaint::Mesh::default();
        for x in start..end {
            let a = at(x as f32);
            let b = at(x as f32 + 1.0);
            let ranges = sound
                .times(a.min(b), a.max(b))
                .map(|(a, b)| wave.bucket_range(a, b));
            for ch in 0..channels {
                let (mut lo, mut hi) = (0.0_f32, 0.0_f32);
                for i in ranges.iter().flat_map(Clone::clone) {
                    let peak = wave.peaks[i * channels + ch];
                    lo = lo.min(peak[0]);
                    hi = hi.max(peak[1]);
                }
                let (lo, hi) = (drawn(lo), drawn(hi));
                // Two points stay free under each channel (AE).
                let (above, room) = (rect.top() + height * ch as f32, height - 2.0);
                let (top, bottom) = if rectified {
                    (above + room * (1.0 - hi.max(-lo)), above + room)
                } else {
                    let half = room * 0.5;
                    (above + half * (1.0 - hi), above + half * (1.0 - lo))
                };
                let x = x as f32;
                mesh.add_colored_rect(
                    // (Silence is a line.)
                    Rect::from_min_max(
                        egui::pos2(x, top.min(bottom - 1.0)),
                        egui::pos2(x + 1.0, bottom),
                    ),
                    tint,
                );
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_and_replaced_wav_refresh_after_the_check_interval() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("clip.wav");
        let write_wav = |sample: i16, seconds: u64| {
            let mut wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0".to_vec();
            wav.extend(sample.to_le_bytes());
            std::fs::write(&file, wav).unwrap();
            let modified = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
            std::fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(modified)
                .unwrap();
        };
        let ctx = egui::Context::default();
        let mut waveforms = Waveforms::default();
        let start = Instant::now();
        let complete = |cache: &mut Waveforms, now| {
            let (path, result) = cache
                .worker
                .as_ref()
                .unwrap()
                .results
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            cache.files.get_mut(&path).unwrap().finish(result, now);
        };
        assert!(waveforms.levels(&ctx, file.clone(), start).is_empty());
        complete(&mut waveforms, start);
        write_wav(8192, 100);
        assert!(waveforms.levels(&ctx, file.clone(), start).is_empty());
        assert!(waveforms.files[&file].next_check.is_some());
        let restored = start + RETRY_INTERVAL;
        waveforms.levels(&ctx, file.clone(), restored);
        complete(&mut waveforms, restored);
        assert_eq!(
            waveforms.levels(&ctx, file.clone(), restored)[0].peaks[0][1],
            0.25
        );
        write_wav(-16384, 200);
        let replaced = restored + CHECK_INTERVAL;
        waveforms.levels(&ctx, file.clone(), replaced);
        complete(&mut waveforms, replaced);
        assert_eq!(waveforms.levels(&ctx, file, replaced)[0].peaks[0][0], -0.5);
    }
}
