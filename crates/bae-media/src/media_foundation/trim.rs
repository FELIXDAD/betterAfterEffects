//! Movie trimming on Windows for packaging (workstream 21), with the contract
//! of the macOS AVFoundation trimmer.
//!
//! * **Passthrough:** a Source Reader without decoders returns the compressed
//!   samples of the video stream and the first audio stream; a Sink Writer
//!   whose input types equal its output types (no encoder) writes them
//!   unchanged. The range is whole GOPs ([`plan_trim`]) with the keyframes of
//!   the movie's sample table, which also gives every video sample its decode
//!   time: the MPEG-4 sink drops B-frames without one. It writes no edit
//!   lists, so the reorder delay is removed afterwards
//!   (`mp4::add_reorder_edit`).
//! * **Re-encode:** exact frames, decoded with `Source` and written with the
//!   Media Foundation encoder (H.264 unless the request names HEVC; Windows
//!   has no ProRes encoder) at a bit rate high enough to stay visually
//!   lossless, with the sound of those frames as AAC.

use std::path::Path;

use windows::Win32::Media::MediaFoundation::*;
use windows::core::GUID;

use super::Source;
use super::encode::{VideoInput, Writer};
use super::platform::{Platform, frame_index, timestamp};
use crate::trim::{PartSound, TrimMode, TrimPlan, TrimRequest, TrimResult, Trimmer, plan_trim};
use crate::{
    EncodeSettings, Encoder, FrameRequest, MediaError, MediaInfo, MediaKind, MediaSource,
    VideoCodec,
};

/// Trims QuickTime / MPEG-4 movies through Media Foundation.
#[derive(Debug, Default, Clone, Copy)]
pub struct MfTrimmer;

impl Trimmer for MfTrimmer {
    fn id(&self) -> &str {
        "mediafoundation"
    }

    fn supports(&self, info: &MediaInfo) -> bool {
        info.kind == MediaKind::Movie && info.format == "mediafoundation"
    }

    fn trim(&self, request: &TrimRequest) -> Result<TrimResult, MediaError> {
        // Packaging also runs without a usable GPU (remote sessions, CI).
        let mut source = Source::open(&request.source)
            .or_else(|_| Source::open_with_hardware(&request.source, false))?;
        // A private trim reader feeds the encoder in coded coordinates on
        // both native YUV and RGB paths. The output keeps the track matrix.
        let display = std::mem::take(&mut source.display);
        let info = source.info().clone();
        let rate = source.rate;
        let sync = source.sync_frames();
        let mut plan = plan_trim(&info, sync.as_deref(), request)?;
        prepare_output(&request.source, &request.output)?;
        if plan.passthrough
            && let Err(error) = source.copy_range(&request.output, &plan)
        {
            let _ = std::fs::remove_file(&request.output);
            if request.mode == TrimMode::Passthrough {
                return Err(error);
            }
            tracing::warn!(
                %error,
                source = %request.source.display(),
                "passthrough trim failed; re-encoding"
            );
            let exact = TrimRequest {
                mode: TrimMode::Reencode,
                ..request.clone()
            };
            plan = plan_trim(&info, None, &exact)?;
        }
        if !plan.passthrough {
            reencode(&mut source, request, &plan)?;
        }
        if display.orientation != crate::Orientation::default() {
            crate::mp4::preserve_matrix(&request.source, &request.output)?;
        }
        Ok(TrimResult {
            files: vec![request.output.clone()],
            source_range: plan.source_range(rate),
            first_frame: plan.first_frame,
            frame_count: plan.frame_count(),
            passthrough: plan.passthrough,
        })
    }
}

fn prepare_output(source: &Path, output: &Path) -> Result<(), MediaError> {
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| MediaError::write(dir, e))?;
    }
    if output.exists() {
        if std::fs::canonicalize(output).ok() == std::fs::canonicalize(source).ok() {
            return Err(MediaError::Unsupported(format!(
                "trimming {} would overwrite it",
                source.display()
            )));
        }
        std::fs::remove_file(output).map_err(|e| MediaError::write(output, e))?;
    }
    Ok(())
}

/// How much of the sound before the picture is copied, in 100 ns units.
const SOUND_LEAD: i64 = 1_000_000;

fn reencode(source: &mut Source, request: &TrimRequest, plan: &TrimPlan) -> Result<(), MediaError> {
    let video = source.info.video.clone().expect("movies have a picture");
    let codec = request.reencode_codec.unwrap_or(VideoCodec::H264);
    let mut settings = EncodeSettings::new(
        request.output.clone(),
        codec,
        video.width,
        video.height,
        source.rate,
    );
    settings.color = video.color;
    settings.pixel_aspect = video.pixel_aspect;
    // Half a bit per pixel, about four times a delivery encode (31 Mbit/s for
    // 1080p30), capped at H.264 level 5.2.
    let pixel_rate = f64::from(video.width) * f64::from(video.height) * source.rate.as_f64();
    settings.bit_rate = Some((0.5 * pixel_rate).clamp(20e6, 240e6) as u64);
    // Preserve the decoder's chroma when the source already matches the
    // encoder's 8-bit video range. Passing it through RGB rounds it twice.
    let input = if source.layout.bits == 8
        && settings.color.range == crate::ColorRange::Limited
        && video.width.is_multiple_of(2)
        && video.height.is_multiple_of(2)
    {
        VideoInput::LimitedNv12
    } else {
        VideoInput::Bgra
    };
    let mut sound = PartSound::of(&source.info, plan, source.rate, &request.output);
    settings.audio = sound.as_ref().map(|s| s.settings().clone());
    let mut encoder = Box::new(Writer::new(&settings, input)?);
    for index in plan.first_frame..=plan.last_frame {
        let sent = sound
            .as_mut()
            .map_or(Ok(()), |s| s.send(&mut *encoder, index));
        let result = sent.and_then(|()| match input {
            VideoInput::LimitedNv12 => source
                .visible_nv12(index, video.width, video.height)
                .and_then(|bytes| encoder.write_video(&bytes)),
            VideoInput::Bgra | VideoInput::P010 => source
                .decode_cpu(&FrameRequest::new(index))
                .and_then(|frame| encoder.push_frame(&frame)),
        });
        if let Err(error) = result {
            encoder.abort();
            return Err(error);
        }
    }
    encoder.finish().map(|_| ())
}

impl Source {
    /// The encoder takes packed planes at the display size. Decoders can
    /// return larger coded planes, with padding after each row or plane.
    fn visible_nv12(&mut self, index: i64, width: u32, height: u32) -> Result<Vec<u8>, MediaError> {
        let sample = self.sample(index)?;
        let layout = self.layout;
        let data = self.pixels(&sample)?;
        if (width, height) == (layout.width, layout.height) {
            return Ok(data);
        }
        let (y, uv) = data.split_at(layout.luma_len());
        let mut picture = Vec::with_capacity(width as usize * height as usize * 3 / 2);
        for (plane, stride, rows) in [
            (y, layout.width, height),
            (uv, 2 * layout.chroma_size().0, height / 2),
        ] {
            for row in plane.chunks_exact(stride as usize).take(rows as usize) {
                picture.extend_from_slice(&row[..width as usize]);
            }
        }
        Ok(picture)
    }

    /// Copies the compressed samples of frames `plan.first_frame ..=
    /// plan.last_frame` (whole GOPs) and the first audio stream's samples of
    /// that time into `output`.
    fn copy_range(&self, output: &Path, plan: &TrimPlan) -> Result<(), MediaError> {
        let path = &self.info.path;
        let unsure = |what: &str| MediaError::decode(path, format!("cannot copy samples: {what}"));
        let moov = crate::mp4::read_moov(path).ok_or_else(|| unsure("no movie header"))?;
        // The sample table from the keyframe shown as output frame 0 on, in
        // decode order like the reader delivers the samples.
        let mut table = crate::mp4::video_samples(&moov)
            .ok_or_else(|| unsure("unsupported sample table"))?
            .skip_while(|s| !(s.sync && frame_index(s.presentation, self.rate) == plan.first_frame))
            .peekable();
        let anchor = *table
            .peek()
            .ok_or_else(|| unsure("no keyframe at the start"))?;
        // Reader times of output frame 0 and of the end of the range.
        let zero = self.start + anchor.presentation;
        let end = self.start + timestamp(plan.last_frame + 1, self.rate);

        let reader: IMFSourceReader =
            self.platform
                .open_url(&CLSID_MFSourceReader, path, &self.platform.attributes()?)?;
        let [video, audio] = first_streams(&reader)?;
        let (video_index, video_type) = video.ok_or_else(|| unsure("no video stream"))?;
        // (An audio format the MPEG-4 sink cannot store fails here, and the
        // movie is packed whole: a clip is all the project has of its sound.)
        let (writer, video_out, audio_out) =
            open_writer(&self.platform, output, &video_type, audio.as_ref())?;
        let audio_index = audio.map(|(index, _)| index);

        let mut frames = 0_u64;
        // How long before the picture the copied sound starts.
        let lead;
        // SAFETY: synchronous reads from this reader; every sample is a live
        // COM object handed to the writer, which retains it.
        unsafe {
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            for index in std::iter::once(video_index).chain(audio_index) {
                reader.SetStreamSelection(index, true)?;
            }
            // MF starts the video at the keyframe at or before the position. The
            // sound starts earlier: its first packets are not right by
            // themselves, and one rarely starts with the picture.
            let sound_from = (zero - SOUND_LEAD).max(self.start);
            let position = if audio_index.is_some() {
                sound_from
            } else {
                zero
            };
            reader.SetCurrentPosition(&GUID::zeroed(), &position.into())?;
            let mut first_sound = None;
            let mut video_done = false;
            let mut audio_done = audio_index.is_none();
            let mut anchored = false;
            while !(video_done && audio_done) {
                let (mut stream, mut flags, mut time, mut sample) = (0, 0, 0, None);
                reader.ReadSample(
                    MF_SOURCE_READER_ANY_STREAM.0 as u32,
                    0,
                    Some(&mut stream),
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )?;
                let failed = MF_SOURCE_READERF_ERROR.0
                    | MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED.0
                    | MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0;
                if flags & failed as u32 != 0 {
                    return Err(unsure("read error or format change"));
                }
                let ended = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
                let mut done = ended;
                if stream == video_index
                    && let Some(sample) = sample
                {
                    let index = frame_index(time - self.start, self.rate);
                    // The seek may land on an earlier keyframe; skip its GOP.
                    anchored |= index >= plan.first_frame;
                    if anchored {
                        let entry = table
                            .next()
                            .filter(|s| frame_index(s.presentation, self.rate) == index)
                            .ok_or_else(|| unsure("the sample table does not match the stream"))?;
                        if index > plan.last_frame {
                            done = true;
                        } else if index >= plan.first_frame {
                            // Rebase on the keyframe's decode time: decode
                            // times stay >= 0, presentation starts at the
                            // reorder delay that add_reorder_edit removes.
                            sample.SetSampleTime(entry.presentation - anchor.decode)?;
                            sample.SetUINT64(
                                &MFSampleExtension_DecodeTimestamp,
                                (entry.decode - anchor.decode) as u64,
                            )?;
                            sample
                                .SetUINT32(&MFSampleExtension_CleanPoint, u32::from(entry.sync))?;
                            writer.WriteSample(video_out, &sample)?;
                            frames += 1;
                        }
                        // Open-GOP leading frames before the keyframe are
                        // left out (they need the previous GOP).
                    }
                } else if Some(stream) == audio_index
                    && let Some(sample) = sample
                {
                    if time >= end {
                        done = true;
                    } else if time >= sound_from {
                        let first = *first_sound.get_or_insert(time);
                        sample.SetSampleTime(time - first)?;
                        writer.WriteSample(audio_out.expect("audio stream"), &sample)?;
                    }
                }
                if done {
                    if stream == video_index {
                        video_done = true;
                    } else if Some(stream) == audio_index {
                        audio_done = true;
                    }
                    if !ended {
                        reader.SetStreamSelection(stream, false)?;
                    }
                }
            }
            if frames != plan.frame_count() {
                return Err(unsure(&format!(
                    "copied {frames} of {} frames",
                    plan.frame_count()
                )));
            }
            writer.Finalize()?;
            lead = first_sound.map_or(0, |first| zero - first);
        }
        // Release the file before editing it.
        drop(writer);
        crate::mp4::add_reorder_edit(output)
            .and_then(|_| crate::mp4::add_sound_edit(output, lead))
            .map_err(|e| MediaError::write(output, e))?;
        PartSound::check(&self.info, plan, self.rate, output)?;
        Ok(())
    }
}

/// The first video and the first audio stream: reader index and native type.
fn first_streams(
    reader: &IMFSourceReader,
) -> windows::core::Result<[Option<(u32, IMFMediaType)>; 2]> {
    let mut found = [None, None];
    // SAFETY: query native types by stream index until MF reports the last stream.
    unsafe {
        for index in 0.. {
            let ty = match reader.GetNativeMediaType(index, 0) {
                Ok(ty) => ty,
                Err(e) if e.code() == MF_E_INVALIDSTREAMNUMBER => break,
                Err(e) => return Err(e),
            };
            let major = ty.GetMajorType()?;
            let slot = if major == MFMediaType_Video {
                0
            } else if major == MFMediaType_Audio {
                1
            } else {
                continue;
            };
            if found[slot].is_none() {
                found[slot] = Some((index, ty));
            }
        }
    }
    Ok(found)
}

/// An MPEG-4 Sink Writer storing the given compressed formats unchanged:
/// writer, video stream and audio stream.
fn open_writer(
    platform: &Platform,
    output: &Path,
    video: &IMFMediaType,
    audio: Option<&(u32, IMFMediaType)>,
) -> windows::core::Result<(IMFSinkWriter, u32, Option<u32>)> {
    let attrs = platform.attributes()?;
    // SAFETY: the writer copies the media types it is given; an input type
    // equal to the output type means no encoder.
    unsafe {
        // MPEG-4 whatever the extension: Media Foundation has no QuickTime
        // sink, and QuickTime readers open MPEG-4 files named .mov.
        attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        let writer: IMFSinkWriter = platform.open_url(&CLSID_MFSinkWriter, output, &attrs)?;
        let add = |native: &IMFMediaType| -> windows::core::Result<u32> {
            let ty = platform.copy_type(native)?;
            let stream = writer.AddStream(&ty)?;
            writer.SetInputMediaType(stream, &ty, None)?;
            Ok(stream)
        };
        let video = add(video)?;
        let audio = audio.map(|(_, ty)| add(ty)).transpose()?;
        writer.BeginWriting()?;
        Ok((writer, video, audio))
    }
}
