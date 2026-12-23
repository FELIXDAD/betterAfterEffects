//! Clip trimming for project packaging (workstream 21, ARCHITECTURE §16):
//! copy only the part of a source that the timeline uses.
//!
//! * [`TrimRequest`] names a **source time range** (what the timeline samples,
//!   after time remapping, nested comps and merging overlaps — 21 computes it),
//!   handles, and a [`TrimMode`].
//! * [`plan_trim`] turns it into whole frames and, for passthrough, widens the
//!   range to whole GOPs using the source's keyframes
//!   ([`MediaSource::sync_frames`](crate::MediaSource::sync_frames)):
//!   lossless copies must start on a keyframe and should end right before the
//!   next one.
//! * A [`Trimmer`] does the work. [`SequenceTrimmer`] copies the used files of
//!   an image sequence (every frame is a keyframe); movie trimmers (AVFoundation
//!   passthrough, re-encode) live in the platform modules.
//!
//! Trimming never modifies the source; the result tells 21 where output frame
//! 0 sits in the source ([`TrimResult::source_range`]).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::meta::{MediaInfo, MediaKind};
use crate::sequence::detect_sequence;
use crate::source::MediaError;
use crate::time::{FrameRate, Time};

pub use bae_model::TimeRange;

/// How a trimmed clip is produced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrimMode {
    /// Copy compressed samples on GOP boundaries when keyframes are known,
    /// otherwise re-encode.
    #[default]
    PreferPassthrough,
    /// Always copy compressed samples (error when impossible).
    Passthrough,
    /// Re-encode exactly the requested frames into an intermediate codec.
    Reencode,
}

/// One clip to cut out of a source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrimRequest {
    /// Source file (for sequences: any frame of it).
    pub source: PathBuf,
    /// Output file; for image sequences the output directory.
    pub output: PathBuf,
    /// Source time needed, half-open `[start, end)`, measured from the source's
    /// first frame.
    pub range: TimeRange,
    /// Extra source time kept before and after the range.
    pub handles: Time,
    /// Passthrough or re-encode.
    pub mode: TrimMode,
    /// Codec when re-encoding; `None` = an intermediate codec chosen by the
    /// trimmer (ProRes 422 HQ, or 4444 for sources with alpha).
    #[serde(default)]
    pub reencode_codec: Option<crate::export::VideoCodec>,
}

/// Frames a trim will write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrimPlan {
    /// First source frame written.
    pub first_frame: i64,
    /// Last source frame written (inclusive).
    pub last_frame: i64,
    /// Copy compressed samples (`true`) or re-encode.
    pub passthrough: bool,
}

impl TrimPlan {
    /// Frames written.
    pub fn frame_count(&self) -> u64 {
        (self.last_frame - self.first_frame + 1).max(0) as u64
    }

    /// The source time the output covers.
    pub fn source_range(&self, rate: FrameRate) -> TimeRange {
        TimeRange::new(
            rate.frame_to_time(self.first_frame),
            rate.frame_to_time(self.last_frame + 1),
        )
    }
}

/// Result of a trim.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrimResult {
    /// Written files (one movie, or the sequence's frames).
    pub files: Vec<PathBuf>,
    /// Source time covered by the output: output time 0 is
    /// `source_range.start` in the source (the offset for the project
    /// reference).
    pub source_range: TimeRange,
    /// First source frame in the output.
    pub first_frame: i64,
    /// Frames in the output.
    pub frame_count: u64,
    /// Whether samples were copied (`true`) or re-encoded.
    pub passthrough: bool,
}

/// Cuts clips out of media files.
pub trait Trimmer: Send + Sync {
    /// Stable id.
    fn id(&self) -> &str;

    /// Whether this trimmer handles the source.
    fn supports(&self, info: &MediaInfo) -> bool;

    /// Produces the clip.
    fn trim(&self, request: &TrimRequest) -> Result<TrimResult, MediaError>;
}

/// The keyframe at or before `frame` (start of its GOP). `sync_frames` must be
/// ascending; frames before the first keyframe map to it.
pub fn gop_start(sync_frames: &[i64], frame: i64) -> Option<i64> {
    match sync_frames.binary_search(&frame) {
        Ok(i) => Some(sync_frames[i]),
        Err(0) => sync_frames.first().copied(),
        Err(i) => Some(sync_frames[i - 1]),
    }
}

/// The first keyframe after `frame` (start of the next GOP), if any.
pub fn next_gop_start(sync_frames: &[i64], frame: i64) -> Option<i64> {
    let i = sync_frames.partition_point(|&k| k <= frame);
    sync_frames.get(i).copied()
}

/// Plans a trim of a source with `info` and (if known) its keyframes.
pub fn plan_trim(
    info: &MediaInfo,
    sync_frames: Option<&[i64]>,
    request: &TrimRequest,
) -> Result<TrimPlan, MediaError> {
    let video = info
        .video
        .as_ref()
        .ok_or_else(|| MediaError::Unsupported("trimming a source without a picture".into()))?;
    if info.kind == MediaKind::Still {
        return Ok(TrimPlan {
            first_frame: 0,
            last_frame: 0,
            passthrough: true,
        });
    }
    let rate = video
        .frame_rate
        .ok_or_else(|| MediaError::Unsupported("trimming a source without a frame rate".into()))?;
    let count = video.frame_count.unwrap_or(u64::MAX).min(i64::MAX as u64) as i64;
    if request.range.is_empty() {
        return Err(MediaError::Unsupported("empty trim range".into()));
    }
    let start = request.range.start.saturating_sub(request.handles);
    let end = request.range.end.saturating_add(request.handles);
    let mut first = rate.time_to_frame(start).max(0);
    // `end` is exclusive: the last frame is the one containing `end - 1 flick`.
    let mut last = rate
        .time_to_frame(end.saturating_sub(Time::from_flicks(1)))
        .min(count - 1);
    if first > last {
        return Err(MediaError::Unsupported(format!(
            "trim range outside the source ({count} frames)"
        )));
    }
    let passthrough = match (request.mode, sync_frames) {
        (TrimMode::Reencode, _) => false,
        (_, Some(sync)) if !sync.is_empty() => {
            first = gop_start(sync, first).unwrap_or(0);
            last = next_gop_start(sync, last).map_or(count - 1, |next| (next - 1).min(count - 1));
            true
        }
        (TrimMode::Passthrough, _) => {
            return Err(MediaError::Unsupported(
                "passthrough trim needs the source's keyframes".into(),
            ));
        }
        (TrimMode::PreferPassthrough, _) => false,
    };
    Ok(TrimPlan {
        first_frame: first,
        last_frame: last,
        passthrough,
    })
}

/// The sound of a part of a movie, for the encoder that writes its frames again.
#[cfg(any(windows, target_vendor = "apple"))]
pub(crate) struct PartSound {
    mix: crate::mix::AudioMix,
    settings: crate::export::AudioEncodeSettings,
    rate: FrameRate,
    first_frame: i64,
    /// The next sample frame and the one after the last.
    at: i64,
    end: i64,
}

#[cfg(any(windows, target_vendor = "apple"))]
impl PartSound {
    /// How far the sound goes ahead of the picture: a writer that interleaves
    /// them takes no more frames before it has it.
    const AHEAD: Time = Time(2 * Time::FLICKS_PER_SECOND);

    /// That of the frames of `plan`; `None`: a movie without sound. In a
    /// QuickTime file as it is, else as AAC.
    pub fn of(info: &MediaInfo, plan: &TrimPlan, rate: FrameRate, output: &Path) -> Option<Self> {
        let sound = info.audio.first()?;
        let quicktime = output
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mov"));
        let mut settings = crate::export::AudioEncodeSettings::aac_stereo();
        if quicktime {
            settings.codec = crate::pcm::Pcm::Int24.codec().into();
            settings.sample_rate = sound.sample_rate;
        } else if crate::export::AAC_SAMPLE_RATES.contains(&sound.sample_rate) {
            settings.sample_rate = sound.sample_rate;
        }
        let sample = |frame: i64| {
            let at = rate.frame_to_time(frame);
            crate::item_sound::sample_at(at, settings.sample_rate) as i64
        };
        Some(PartSound {
            mix: crate::mix::AudioMix::of_file(info.path.clone()),
            rate,
            first_frame: plan.first_frame,
            at: sample(plan.first_frame),
            end: sample(plan.last_frame + 1),
            settings,
        })
    }

    /// An error when the copied sound of `clip`, those frames, is not where it
    /// was: containers say in different ways where a track starts.
    pub fn check(
        info: &MediaInfo,
        plan: &TrimPlan,
        rate: FrameRate,
        clip: &Path,
    ) -> Result<(), MediaError> {
        const LENGTH: usize = 2048;
        let Some(sound) = info.audio.first() else {
            return Ok(());
        };
        let hz = sound.sample_rate;
        let at = |frame: i64| {
            let at = rate.frame_to_time(frame);
            crate::item_sound::sample_at(at, hz) as i64
        };
        let (start, end) = (at(plan.first_frame), at(plan.last_frame + 1));
        let mut whole = crate::mix::AudioMix::of_file(info.path.clone());
        let mut part = crate::mix::AudioMix::of_file(clip.to_owned());
        let length = end - start;
        let (mut was, mut is) = ([[0.0; 2]; LENGTH], [[0.0; 2]; LENGTH]);
        for from in [length / 10, length / 2, length * 9 / 10 - LENGTH as i64] {
            // (What cannot be read is not heard of the whole file either.)
            if from < 0 || whole.render(start + from, hz, &mut was).is_err() {
                continue;
            }
            part.render(from, hz, &mut is)?;
            let off = was.iter().zip(&is).map(|(a, b)| (a[0] - b[0]).abs());
            if off.fold(0.0, f32::max) > 0.01 {
                return Err(MediaError::Unsupported(
                    "the clip's sound would not be where it was".into(),
                ));
            }
        }
        Ok(())
    }

    pub fn settings(&self) -> &crate::export::AudioEncodeSettings {
        &self.settings
    }

    /// Sends what goes with the picture up to frame `frame` of the source, and
    /// some more.
    pub fn send(&mut self, encoder: &mut dyn crate::Encoder, frame: i64) -> Result<(), MediaError> {
        let hz = self.settings.sample_rate;
        let until = self.rate.frame_to_time(frame.max(self.first_frame)) + Self::AHEAD;
        let until = (crate::item_sound::sample_at(until, hz) as i64).min(self.end);
        while self.at < until {
            let mut block = vec![[0.0; 2]; (until - self.at).min(i64::from(hz) / 4) as usize];
            self.mix.render(self.at, hz, &mut block)?;
            encoder.push_audio(&crate::AudioBuffer {
                sample_rate: hz,
                channels: 2,
                samples: block.concat(),
            })?;
            self.at += block.len() as i64;
            if self.at == self.end {
                encoder.end_audio()?;
            }
        }
        Ok(())
    }
}

/// Trims image sequences by copying the used frame files (names kept, so the
/// sequence's numbering — and the project reference — stays valid). Missing
/// frames in the range are skipped.
#[derive(Debug, Default, Clone, Copy)]
pub struct SequenceTrimmer {
    /// Frame rate used to turn the request's times into frames.
    pub frame_rate: Option<FrameRate>,
}

impl SequenceTrimmer {
    /// Trims with the AE default sequence rate unless the request's source info
    /// says otherwise.
    pub fn new(frame_rate: FrameRate) -> Self {
        SequenceTrimmer {
            frame_rate: Some(frame_rate),
        }
    }
}

impl Trimmer for SequenceTrimmer {
    fn id(&self) -> &str {
        "image-sequence"
    }

    fn supports(&self, info: &MediaInfo) -> bool {
        info.kind == MediaKind::ImageSequence
    }

    fn trim(&self, request: &TrimRequest) -> Result<TrimResult, MediaError> {
        let sequence = detect_sequence(&request.source)?.ok_or_else(|| {
            MediaError::Unsupported(format!(
                "{} is not part of an image sequence",
                request.source.display()
            ))
        })?;
        let rate = self
            .frame_rate
            .unwrap_or(crate::time::DEFAULT_SEQUENCE_RATE);
        let info = sequence_info(&request.source, &sequence, rate);
        // Every frame of a sequence is a keyframe: passthrough is exact.
        let plan = plan_trim(
            &info,
            None,
            &TrimRequest {
                mode: TrimMode::Reencode,
                ..request.clone()
            },
        )?;
        std::fs::create_dir_all(&request.output).map_err(|e| MediaError::io(&request.output, e))?;
        let mut files = Vec::new();
        for index in plan.first_frame..=plan.last_frame {
            let number = sequence.first() + index;
            if !sequence.contains(number) {
                continue;
            }
            let from = sequence.path_for(number);
            let to = request
                .output
                .join(from.file_name().expect("sequence paths have names"));
            std::fs::copy(&from, &to).map_err(|e| MediaError::io(&from, e))?;
            files.push(to);
        }
        Ok(TrimResult {
            files,
            source_range: plan.source_range(rate),
            first_frame: plan.first_frame,
            frame_count: plan.frame_count(),
            passthrough: true,
        })
    }
}

fn sequence_info(path: &Path, sequence: &crate::ImageSequence, rate: FrameRate) -> MediaInfo {
    MediaInfo {
        path: path.to_owned(),
        kind: MediaKind::ImageSequence,
        format: String::new(),
        video: Some(crate::VideoInfo {
            width: 0,
            height: 0,
            pixel_aspect: crate::PixelAspect::SQUARE,
            frame_rate: Some(rate),
            frame_count: Some(sequence.len()),
            bit_depth: 8,
            sample_type: crate::SampleType::UInt,
            color: crate::ColorInfo::default(),
            alpha: crate::AlphaMode::Opaque,
            alpha_unlabeled: false,
            matte: [0; 3],
            codec: String::new(),
        }),
        audio: Vec::new(),
        timecode: None,
        sequence: Some(sequence.info()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie(frames: u64) -> MediaInfo {
        let mut info = sequence_info(
            Path::new("a.mov"),
            &crate::ImageSequence {
                ordered_paths: Vec::new(),
                dir: PathBuf::new(),
                prefix: String::new(),
                suffix: String::new(),
                padding: 0,
                frames: vec![0, frames as i64 - 1],
                range: None,
            },
            FrameRate::FPS_25,
        );
        info.kind = MediaKind::Movie;
        info
    }

    fn request(start: i64, end: i64, mode: TrimMode) -> TrimRequest {
        let rate = FrameRate::FPS_25;
        TrimRequest {
            source: "a.mov".into(),
            output: "b.mov".into(),
            range: TimeRange::new(rate.frame_to_time(start), rate.frame_to_time(end)),
            handles: Time::from_flicks(0),
            mode,
            reencode_codec: None,
        }
    }

    #[test]
    fn gop_lookup() {
        let sync = [0, 12, 24, 36];
        assert_eq!(gop_start(&sync, 0), Some(0));
        assert_eq!(gop_start(&sync, 13), Some(12));
        assert_eq!(gop_start(&sync, 24), Some(24));
        assert_eq!(gop_start(&sync, 99), Some(36));
        assert_eq!(next_gop_start(&sync, 12), Some(24));
        assert_eq!(next_gop_start(&sync, 23), Some(24));
        assert_eq!(next_gop_start(&sync, 36), None);
    }

    #[test]
    fn passthrough_widens_to_gops() {
        let info = movie(48);
        let sync = [0_i64, 12, 24, 36];
        // Frames 14..=29 → GOPs 12..=35.
        let plan = plan_trim(
            &info,
            Some(&sync),
            &request(14, 30, TrimMode::PreferPassthrough),
        )
        .unwrap();
        assert_eq!(
            (plan.first_frame, plan.last_frame, plan.passthrough),
            (12, 35, true)
        );
        assert_eq!(plan.frame_count(), 24);
        assert_eq!(
            plan.source_range(FrameRate::FPS_25),
            TimeRange::new(
                FrameRate::FPS_25.frame_to_time(12),
                FrameRate::FPS_25.frame_to_time(36)
            )
        );
        // Last GOP runs to the end of the source.
        let plan = plan_trim(&info, Some(&sync), &request(40, 41, TrimMode::Passthrough)).unwrap();
        assert_eq!((plan.first_frame, plan.last_frame), (36, 47));
    }

    #[test]
    fn reencode_is_exact_and_handles_clamp() {
        let info = movie(48);
        let plan = plan_trim(&info, Some(&[0, 12]), &request(14, 30, TrimMode::Reencode)).unwrap();
        assert_eq!(
            (plan.first_frame, plan.last_frame, plan.passthrough),
            (14, 29, false)
        );
        let mut req = request(2, 46, TrimMode::Reencode);
        req.handles = FrameRate::FPS_25.frame_to_time(5);
        let plan = plan_trim(&info, None, &req).unwrap();
        assert_eq!((plan.first_frame, plan.last_frame), (0, 47));
        // Unknown keyframes.
        assert!(plan_trim(&info, None, &request(1, 2, TrimMode::Passthrough)).is_err());
        assert!(
            !plan_trim(&info, None, &request(1, 2, TrimMode::PreferPassthrough))
                .unwrap()
                .passthrough
        );
        assert!(plan_trim(&info, None, &request(60, 70, TrimMode::Reencode)).is_err());
    }

    #[test]
    fn sequence_trim_copies_used_frames() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        for n in [100, 101, 102, 104, 105, 106] {
            std::fs::write(src.path().join(format!("f_{n:04}.png")), [n as u8]).unwrap();
        }
        let rate = FrameRate::FPS_25;
        let trimmer = SequenceTrimmer::new(rate);
        let result = trimmer
            .trim(&TrimRequest {
                source: src.path().join("f_0100.png"),
                output: out.path().join("clip"),
                // Indices 1..5 → files 101..=104 (103 missing).
                range: TimeRange::new(rate.frame_to_time(1), rate.frame_to_time(5)),
                handles: Time::from_flicks(0),
                mode: TrimMode::PreferPassthrough,
                reencode_codec: None,
            })
            .unwrap();
        let names: Vec<_> = result
            .files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["f_0101.png", "f_0102.png", "f_0104.png"]);
        assert_eq!((result.first_frame, result.frame_count), (1, 4));
        assert_eq!(
            std::fs::read(out.path().join("clip/f_0104.png")).unwrap(),
            [104]
        );
    }
}
