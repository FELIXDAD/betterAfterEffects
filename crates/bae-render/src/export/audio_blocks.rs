//! Mix once per requested audio block; deliver the samples in video timestamp order.
use super::{CompEvaluator, ExportJob, RenderError, media_error};
use std::sync::Arc;

use bae_media::{audio::time_to_sample, level::Level, mix::AudioMix};
use bae_model::Time;

pub(super) struct ExportAudio {
    mix: AudioMix,
    level: Option<Arc<Level>>,
    times: Vec<Time>,
    frame_duration: Time,
    block_samples: i64,
    next_movie_frame: usize,
    first: i64,
    pcm: Vec<[f32; 2]>,
    /// Output sample rate and channels (mono mixes left and right down).
    rate: u32,
    channels: u16,
    /// Samples handed to the writer, interleaved by `channels`.
    out: Vec<f32>,
}

impl ExportAudio {
    pub(super) fn new(job: &ExportJob<'_>, evaluator: &dyn CompEvaluator) -> Self {
        // Bound working memory for exceptionally long user-entered durations.
        const MAX_SAMPLES: i64 = (32 << 20) / 8;
        let duration = if job.settings.audio_block > Time::ZERO {
            job.settings.audio_block
        } else {
            job.rate.frame_duration()
        };
        let rate = job.settings.audio.rate.max(1);
        Self {
            mix: AudioMix::with_solo(
                job.stage,
                job.comp,
                &|a| evaluator.footage_file(a),
                evaluator.solo_counts(),
            ),
            level: job.settings.level.clone(),
            times: job.times.iter().map(|&(_, t)| t).collect(),
            frame_duration: job.rate.frame_duration(),
            block_samples: time_to_sample(duration, rate).clamp(1, MAX_SAMPLES),
            first: 0,
            next_movie_frame: 0,
            pcm: Vec::new(),
            rate,
            channels: job.settings.audio.channels.clamp(1, 2),
            out: Vec::new(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.mix.is_empty()
    }

    /// Feed audio one second ahead of video so interleaved PCM movie writers
    /// can accept the next video frame (#793).
    pub(super) fn push_ahead_of(
        &mut self,
        index: usize,
        encoder: &mut dyn bae_media::Encoder,
    ) -> Result<(), RenderError> {
        let lead = (1.0 / self.frame_duration.as_seconds().max(1e-6)).ceil() as usize;
        let end = index.saturating_add(lead.max(1)).min(self.times.len());
        if self.next_movie_frame >= end {
            return Ok(());
        }
        let (sample_rate, channels) = (self.rate, self.channels);
        while self.next_movie_frame < end {
            self.frame(self.next_movie_frame, |samples| {
                encoder
                    .push_audio(&bae_media::AudioBuffer {
                        sample_rate,
                        channels,
                        samples: samples.to_vec(),
                    })
                    .map_err(media_error)
            })?;
            self.next_movie_frame += 1;
        }
        if self.next_movie_frame == self.times.len() {
            encoder.end_audio().map_err(media_error)?;
        }
        Ok(())
    }

    pub(super) fn frame(
        &mut self,
        index: usize,
        mut write: impl FnMut(&[f32]) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        let rate = self.rate;
        let time = self.times[index];
        let mut offset = time_to_sample(time, rate);
        let end = time_to_sample(time + self.frame_duration, rate);
        while offset < end {
            if !(self.first..self.first + self.pcm.len() as i64).contains(&offset) {
                // Stop mixing at a cut or at the end of the selected work area.
                let limit = offset + self.block_samples;
                let mut until = time + self.frame_duration;
                for &next in &self.times[index + 1..] {
                    if time_to_sample(until, rate) >= limit || next != until {
                        break;
                    }
                    until += self.frame_duration;
                }
                let count = time_to_sample(until, rate).min(limit) - offset;
                self.pcm.resize(count as usize, [0.0; 2]);
                self.mix
                    .render(offset, rate, &mut self.pcm)
                    .map_err(media_error)?;
                if let Some(level) = &self.level {
                    level.apply(offset, &mut self.pcm);
                }
                self.first = offset;
            }
            let start = (offset - self.first) as usize;
            let count = (self.pcm.len() - start).min((end - offset) as usize);
            let block = &self.pcm[start..start + count];
            self.out.clear();
            if self.channels == 1 {
                self.out.extend(block.iter().map(|[l, r]| (l + r) * 0.5));
            } else {
                self.out.extend_from_slice(block.as_flattened());
            }
            write(&self.out)?;
            offset += count as i64;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::FrameRate;

    const RATE: u32 = 48_000;

    #[test]
    fn fractional_frames_share_blocks_and_stop_at_a_cut() {
        let rate = FrameRate::from_fps(29.97);
        let d = rate.frame_duration();
        let times = vec![Time::ZERO, d, d + d, Time::ONE_SECOND];
        let mut audio = ExportAudio {
            mix: AudioMix::default(),
            level: None,
            times,
            frame_duration: d,
            block_samples: 3000,
            first: 0,
            next_movie_frame: 0,
            pcm: Vec::new(),
            rate: RATE,
            channels: 2,
            out: Vec::new(),
        };
        let mut written = 0;
        for i in 0..4 {
            audio
                .frame(i, |samples| {
                    written += samples.len() / 2;
                    Ok(())
                })
                .unwrap();
            if i == 0 {
                assert_eq!(audio.pcm.len(), 3000);
            }
            if i == 2 {
                assert_eq!(
                    audio.first + audio.pcm.len() as i64,
                    time_to_sample(d + d + d, RATE)
                );
            }
        }
        let last = time_to_sample(Time::ONE_SECOND + d, RATE) - i64::from(RATE);
        assert_eq!(written as i64, time_to_sample(d + d + d, RATE) + last);
    }
}
