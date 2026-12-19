//! Seeks without `AVAssetReader` (issue #1079): the compressed samples a
//! frame needs are read straight from the file and decoded by one
//! `VTDecompressionSession` that lives as long as the source.
//!
//! A new `AVAssetReader` per seek costs 35–45 ms at 4K (starting it and its
//! own decoder session), and repositioning a running one corrupts
//! AVFoundation's heap ([`super::REPOSITION_ON_SEEK`]). Here a ProRes seek
//! decodes one sample; an H.264 / HEVC seek decodes from the preceding sync
//! sample to the target in decode order, skipping pictures nothing depends on
//! (non-reference B-frames), and a later seek in the same run
//! (same sync sample, later in decode order) continues where the last one
//! stopped instead of starting over.
//!
//! [`AVSampleCursor`] provides the sample table: timing, sync flags and where
//! each sample's bytes are stored. Movies this cannot read exactly (more than
//! one edit, a time-scaled edit, several sample descriptions, fragments,
//! samples stored in another file, codecs other than H.264 / HEVC / ProRes)
//! never get a direct decoder; a seek it cannot serve (outside the edit)
//! falls back to a new reader, as before. When any frame of a seek's run fails
//! to decode, that seek and every later one of the source use new readers.
//!
//! **Threads and lifetimes.** A seek submits its samples with
//! `EnableAsynchronousDecompression` (the decoder pipelines a GOP's frames)
//! and then waits for all of them
//! ([`VTDecompressionSession::wait_for_asynchronous_frames`]) before it reads
//! its result, also when it returns early ([`Drain`]). The output callback
//! runs on a VideoToolbox thread (measured: never the seeking thread); it only
//! retains the target's pixel buffer into the seek's [`Slot`], which lives
//! until after that wait. The session retains each sample buffer while it
//! decodes it. Pixel buffers come from the session's pool and are reference
//! counted, so they may outlive the session: a GPU frame's `KeepAlive` holds
//! its buffer, its Metal texture and the texture cache (#1074), and the
//! pool's IOSurfaces stay alive until the last buffer is released. Dropping
//! the decoder waits for outstanding frames, then invalidates the session;
//! buffers handed out before stay valid.

use std::ffi::c_void;
use std::fs::File;
use std::os::unix::fs::FileExt as _;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};

use objc2::rc::Retained;
use objc2_av_foundation::{AVAssetTrack, AVSampleCursor, AVURLAsset};
use objc2_core_foundation::{CFDictionary, CFRetained};
use objc2_core_media::{
    CMBlockBuffer, CMFormatDescription, CMSampleBuffer, CMSampleTimingInfo, CMTime,
    kCMBlockBufferAssureMemoryNowFlag,
};
use objc2_core_video::{CVImageBuffer, CVPixelBuffer};
use objc2_foundation::{NSComparisonResult, NSCopying as _, NSDictionary, NSString};
use objc2_video_toolbox::{
    VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionOutputCallbackRecord,
    VTDecompressionSession,
};
use parking_lot::Mutex;

use super::{FLICKS_TIMESCALE, cmtime_to_flicks, platform_error};
use crate::meta::VideoInfo;
use crate::source::MediaError;
use crate::time::Time;

/// Most samples one seek feeds: a sync sample more than this many samples
/// before the target (long GOPs, a sync sample missing from the table) is
/// left to a new reader.
const MAX_RUN: usize = 600;

/// Decodes the frames seeks ask for (see the module documentation).
pub(super) struct DirectDecoder {
    file: File,
    path: PathBuf,
    /// The storage path AVFoundation reports for this movie's samples.
    chunk_path: String,
    format: CFRetained<CMFormatDescription>,
    session: CFRetained<VTDecompressionSession>,
    /// Track time minus media time of the movie's one edit, in flicks.
    edit_offset: i64,
    /// The track times the edit shows, in flicks (`start..end`).
    edit_range: std::ops::Range<i64>,
    /// The run the session decoded last: the sync sample it started at and
    /// the last sample fed. `None` after an error (the next seek starts a new
    /// run).
    run: Option<(Retained<AVSampleCursor>, Retained<AVSampleCursor>)>,
    /// Tests: report every reference frame fed as broken.
    #[cfg(test)]
    fail_references: bool,
}

/// What the frames of one seek reported, written by the output callback.
#[derive(Default)]
struct Slot {
    /// The first error any frame of the run reported.
    failed: Option<i32>,
    /// The target's callback ran.
    called: bool,
    image: Option<CFRetained<CVPixelBuffer>>,
}

/// The `sourceFrameRefCon` of a fed frame: the seek's slot, and whether the
/// frame is the target (reference-only frames are decoded with
/// `DoNotOutputFrame`).
struct Fed<'a> {
    slot: &'a Mutex<Slot>,
    target: bool,
}

/// `VTDecompressionOutputCallback`: records the run's first error and keeps
/// the target frame.
unsafe extern "C-unwind" fn on_frame(
    _session: *mut c_void,
    frame: *mut c_void,
    status: i32,
    _flags: VTDecodeInfoFlags,
    image: *mut CVImageBuffer,
    _pts: CMTime,
    _duration: CMTime,
) {
    // SAFETY: `frame` is a `Fed` of the seek that fed this sample; the seek's
    // `Drain` waits for this callback before it and its slot go away.
    let fed = unsafe { &*frame.cast::<Fed<'_>>() };
    let mut slot = fed.slot.lock();
    if status != 0 && slot.failed.is_none() {
        slot.failed = Some(status);
    }
    if fed.target {
        slot.called = true;
        // SAFETY: a CVImageBuffer from the decoder, retained for the seek (+0 here).
        slot.image = NonNull::new(image).map(|image| unsafe { CFRetained::retain(image) });
    }
}

fn same(a: &AVSampleCursor, b: &AVSampleCursor) -> bool {
    // SAFETY: both cursors come from the same track.
    unsafe { a.comparePositionInDecodeOrderWithPositionOfCursor(b) == NSComparisonResult::Same }
}

/// `a` comes after `b` in decode order.
fn after(a: &AVSampleCursor, b: &AVSampleCursor) -> bool {
    // SAFETY: both cursors come from the same track.
    unsafe {
        a.comparePositionInDecodeOrderWithPositionOfCursor(b) == NSComparisonResult::Descending
    }
}

fn pts_flicks(cursor: &AVSampleCursor) -> Option<i64> {
    // SAFETY: cursor query.
    cmtime_to_flicks(unsafe { cursor.presentationTimeStamp() })
}

fn status_error(what: &str, status: i32) -> MediaError {
    platform_error(format!("{what} failed ({status})"))
}

impl DirectDecoder {
    /// A decoder for `track`, or why its seeks are left to new readers.
    /// `settings` are the reader output's pixel buffer attributes, so both
    /// paths deliver the same pixel format.
    pub(super) fn new(
        asset: &AVURLAsset,
        track: &AVAssetTrack,
        path: &Path,
        video: &VideoInfo,
        settings: &NSDictionary<NSString, objc2::runtime::AnyObject>,
    ) -> Result<Self, String> {
        let codec = video.codec.as_str();
        if !(codec == "h264" || codec == "hevc" || codec.starts_with("prores")) {
            return Err(format!("codec {codec}"));
        }
        // SAFETY: AVAsset / AVAssetTrack property queries.
        let (precise, fragments, cursors, descriptions, segments) = unsafe {
            (
                asset.providesPreciseDurationAndTiming(),
                asset.canContainFragments(),
                track.canProvideSampleCursors(),
                track.formatDescriptions(),
                track.segments(),
            )
        };
        if !precise {
            return Err("no precise timing".into());
        }
        if fragments {
            return Err("fragmented movie".into());
        }
        if !cursors {
            return Err("no sample cursors".into());
        }
        if descriptions.count() != 1 {
            return Err(format!("{} sample descriptions", descriptions.count()));
        }
        // Exactly one edit showing media at its own speed; empty edits around
        // it only shift it.
        let mut edits = segments.iter().filter(|segment| {
            // SAFETY: segment property.
            !unsafe { segment.isEmpty() }
        });
        let (Some(edit), None) = (edits.next(), edits.next()) else {
            return Err("not exactly one edit".into());
        };
        // SAFETY: segment property.
        let mapping = unsafe { edit.timeMapping() };
        let flicks = |t| cmtime_to_flicks(t).ok_or_else(|| "edit with an invalid time".to_string());
        let (source_start, source_duration) = (
            flicks(mapping.source.start)?,
            flicks(mapping.source.duration)?,
        );
        let (target_start, target_duration) = (
            flicks(mapping.target.start)?,
            flicks(mapping.target.duration)?,
        );
        // Movie and media time scales round differently: allow a millisecond.
        if (source_duration - target_duration).abs() > Time::FLICKS_PER_SECOND / 1000 {
            return Err("time-scaled edit".into());
        }
        let description: Retained<objc2::runtime::AnyObject> =
            descriptions.firstObject().ok_or("no sample description")?;
        // SAFETY: formatDescriptions holds CMFormatDescriptionRefs (toll-free
        // CF objects), kept alive by `descriptions` while retained here.
        let format: CFRetained<CMFormatDescription> = unsafe {
            CFRetained::retain(NonNull::from(
                &*Retained::as_ptr(&description).cast::<CMFormatDescription>(),
            ))
        };
        let file = File::open(path).map_err(|e| format!("open: {e}"))?;
        let canonical = path.canonicalize().map_err(|e| format!("path: {e}"))?;
        // SAFETY: AVAssetTrack / AVSampleCursor queries.
        let chunk_path = unsafe {
            track
                .makeSampleCursorAtFirstSampleInDecodeOrder()
                .and_then(|cursor| cursor.currentChunkStorageURL())
                .and_then(|url| url.path())
        }
        .map(|p| p.to_string())
        .filter(|p| Path::new(p).canonicalize().ok().as_deref() == Some(&*canonical))
        .ok_or("samples stored in another file")?;
        let callback = VTDecompressionOutputCallbackRecord {
            decompressionOutputCallback: Some(on_frame),
            decompressionOutputRefCon: ptr::null_mut(),
        };
        let mut out: *mut VTDecompressionSession = ptr::null_mut();
        // SAFETY: valid video format description; the attributes dictionary is
        // an NSDictionary (toll-free bridged); VideoToolbox copies the callback
        // record. `out` receives a +1 reference.
        let status = unsafe {
            let attributes = &*std::ptr::from_ref(settings).cast::<CFDictionary>();
            VTDecompressionSession::create(
                None,
                &format,
                None,
                Some(attributes),
                &callback,
                NonNull::from(&mut out),
            )
        };
        let session = NonNull::new(out)
            .filter(|_| status == 0)
            // SAFETY: created with a +1 retain count.
            .map(|ptr| unsafe { CFRetained::from_raw(ptr) })
            .ok_or_else(|| format!("VTDecompressionSessionCreate failed ({status})"))?;
        Ok(DirectDecoder {
            file,
            path: canonical,
            chunk_path,
            format,
            session,
            edit_offset: target_start - source_start,
            edit_range: target_start..target_start + target_duration,
            run: None,
            #[cfg(test)]
            fail_references: false,
        })
    }

    /// The decoded frame on screen at track time `time` (flicks): the last
    /// sample presented at or before it. `Ok(None)` when this decoder cannot
    /// serve it (the caller starts a reader instead).
    pub(super) fn decode(
        &mut self,
        track: &AVAssetTrack,
        time: i64,
    ) -> Result<Option<CFRetained<CVPixelBuffer>>, MediaError> {
        if !self.edit_range.contains(&time) {
            return Ok(None);
        }
        // SAFETY: CMTime construction.
        let media = unsafe { CMTime::new(time - self.edit_offset, FLICKS_TIMESCALE) };
        // SAFETY: AVAssetTrack query; with precise timing the cursor sits on
        // the last sample presented at or before `media` (the first one when
        // none is).
        let Some(target) = (unsafe { track.makeSampleCursorWithPresentationTimeStamp(media) })
        else {
            return Ok(None);
        };
        let Some(start) = sync_start(&target) else {
            return Ok(None);
        };
        let start_pts = pts_flicks(&start).unwrap_or(i64::MIN);
        // Continue the last run when it started at the same sync sample and
        // has not passed the target yet; otherwise start at the sync sample.
        let next = match &self.run {
            Some((run_start, fed)) if same(run_start, &start) && after(&target, fed) => {
                let next = fed.copy();
                // SAFETY: cursor step; `fed` is before `target`, so there is a next sample.
                unsafe { next.stepInDecodeOrderByCount(1) };
                next
            }
            _ => start.copy(),
        };
        self.run = None;
        let slot = Mutex::new(Slot::default());
        let (reference, wanted) = (
            Fed {
                slot: &slot,
                target: false,
            },
            Fed {
                slot: &slot,
                target: true,
            },
        );
        // Declared after the slot and its `Fed`s, so dropped (waiting for the
        // callbacks) first.
        let drain = Drain(&self.session);
        for _ in 0..MAX_RUN {
            let is_target = same(&next, &target);
            // Skipped on the way: pictures presented before the sync sample
            // (open-GOP leading pictures, which reference the previous run;
            // later pictures never do, and the target is never one of them),
            // and pictures no other picture depends on (non-reference
            // B-frames).
            // SAFETY: cursor query.
            let droppable = unsafe { next.currentSampleSyncInfo() }
                .sampleIsDroppable
                .as_bool();
            let skip =
                !is_target && (droppable || pts_flicks(&next).is_some_and(|pts| pts < start_pts));
            let fed = if is_target { &wanted } else { &reference };
            if !skip && !self.feed(&next, fed)? {
                return Ok(None);
            }
            if is_target {
                let status = drain.wait();
                drop(drain);
                if status != 0 {
                    return Err(status_error(
                        "VTDecompressionSessionWaitForAsynchronousFrames",
                        status,
                    ));
                }
                let slot = slot.into_inner();
                // Any frame of the run failing fails the seek: a reference the
                // decoder could not decode may have left the target wrong.
                if let Some(status) = slot.failed {
                    return Err(status_error("decoding the run to the frame", status));
                }
                if !slot.called {
                    return Err(platform_error("the decoder did not return the frame"));
                }
                let image = slot
                    .image
                    .ok_or_else(|| platform_error("the decoder dropped the frame"))?;
                self.run = Some((start, target));
                return Ok(Some(image));
            }
            // SAFETY: cursor step; the target comes later in decode order.
            if unsafe { next.stepInDecodeOrderByCount(1) } != 1 {
                return Ok(None);
            }
        }
        Ok(None)
    }

    /// Reads the sample at `cursor` and submits it for decoding (with output
    /// only for the target). `Ok(false)` when the sample is not in this file.
    fn feed(&self, cursor: &AVSampleCursor, fed: &Fed<'_>) -> Result<bool, MediaError> {
        // SAFETY: cursor queries.
        let (url, range, timing) = unsafe {
            (
                cursor.currentChunkStorageURL(),
                cursor.currentSampleStorageRange(),
                CMSampleTimingInfo {
                    duration: cursor.currentSampleDuration(),
                    presentationTimeStamp: cursor.presentationTimeStamp(),
                    decodeTimeStamp: cursor.decodeTimeStamp(),
                },
            )
        };
        let in_file = url
            .and_then(|url| url.path())
            .is_some_and(|p| p.to_string() == self.chunk_path);
        let (Ok(offset), Ok(len)) = (u64::try_from(range.offset), usize::try_from(range.length))
        else {
            return Ok(false);
        };
        if !in_file || len == 0 {
            return Ok(false);
        }
        // SAFETY: CoreMedia allocates one contiguous block of `len` bytes,
        // which is filled from the file before the sample buffer is made;
        // the sample buffer retains the block and the format description.
        let sample = unsafe {
            let mut block = ptr::null_mut();
            let status = CMBlockBuffer::create_with_memory_block(
                None,
                ptr::null_mut(),
                len,
                None,
                ptr::null(),
                0,
                len,
                kCMBlockBufferAssureMemoryNowFlag,
                NonNull::from(&mut block),
            );
            let block: CFRetained<CMBlockBuffer> = NonNull::new(block)
                .filter(|_| status == 0)
                .map(|ptr| CFRetained::from_raw(ptr))
                .ok_or_else(|| status_error("CMBlockBufferCreateWithMemoryBlock", status))?;
            let mut data: *mut std::ffi::c_char = ptr::null_mut();
            let mut contiguous = 0usize;
            let status = block.data_pointer(0, &mut contiguous, ptr::null_mut(), &mut data);
            if status != 0 || data.is_null() || contiguous < len {
                return Err(status_error("CMBlockBufferGetDataPointer", status));
            }
            let bytes = std::slice::from_raw_parts_mut(data.cast::<u8>(), len);
            self.file
                .read_exact_at(bytes, offset)
                .map_err(|e| MediaError::io(&self.path, e))?;
            let mut sample = ptr::null_mut();
            let status = CMSampleBuffer::create_ready(
                None,
                Some(&block),
                Some(&self.format),
                1,
                1,
                &timing,
                1,
                &len,
                NonNull::from(&mut sample),
            );
            NonNull::new(sample)
                .filter(|_| status == 0)
                .map(|ptr| CFRetained::<CMSampleBuffer>::from_raw(ptr))
                .ok_or_else(|| status_error("CMSampleBufferCreateReady", status))?
        };
        let mut flags = VTDecodeFrameFlags::Frame_EnableAsynchronousDecompression;
        if !fed.target {
            flags |= VTDecodeFrameFlags::Frame_DoNotOutputFrame;
        }
        let frame = ptr::from_ref(fed).cast_mut().cast::<c_void>();
        let mut info = VTDecodeInfoFlags(0);
        // SAFETY: valid session and sample (retained by the session while it
        // decodes); `frame` stays valid until the seek's `Drain` waited for
        // the callbacks.
        let status = unsafe { self.session.decode_frame(&sample, flags, frame, &mut info) };
        if status != 0 {
            return Err(status_error("VTDecompressionSessionDecodeFrame", status));
        }
        #[cfg(test)]
        if !fed.target && self.fail_references {
            // As if the decoder had reported this reference frame broken.
            fed.slot.lock().failed.get_or_insert(-12909);
        }
        Ok(true)
    }
}

/// Waits for the frames a seek submitted when dropped (or asked), so no
/// callback can still reach the seek's [`Slot`] afterwards.
struct Drain<'a>(&'a VTDecompressionSession);

impl Drain<'_> {
    fn wait(&self) -> i32 {
        // SAFETY: valid session.
        unsafe { self.0.wait_for_asynchronous_frames() }
    }
}

impl Drop for Drain<'_> {
    fn drop(&mut self) {
        self.wait();
    }
}

/// The sync sample a run to `target` starts at: the closest one before it in
/// decode order that is not presented after it (an open GOP's leading
/// pictures need the previous sync sample).
fn sync_start(target: &AVSampleCursor) -> Option<Retained<AVSampleCursor>> {
    let target_pts = pts_flicks(target)?;
    let cursor = target.copy();
    for _ in 0..MAX_RUN {
        // SAFETY: cursor queries.
        let full = unsafe { cursor.currentSampleSyncInfo() }
            .sampleIsFullSync
            .as_bool();
        if full && pts_flicks(&cursor).is_some_and(|pts| pts <= target_pts) {
            return Some(cursor);
        }
        // SAFETY: cursor step.
        if unsafe { cursor.stepInDecodeOrderByCount(-1) } != -1 {
            return None;
        }
    }
    None
}

impl Drop for DirectDecoder {
    fn drop(&mut self) {
        // SAFETY: no decode is in progress (`&mut self`); after this no
        // callback runs. Pixel buffers already handed out stay valid.
        unsafe {
            self.session.wait_for_asynchronous_frames();
            self.session.invalidate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{AvSource, Direct};
    use crate::{
        AlphaMode, ColorInfo, CpuFrame, EncodeSettings, FrameRate, FrameRequest, MediaEncoders,
        MediaSource as _, PixelAspect, PixelFormat, VideoCodec,
    };

    fn gray(index: i64) -> f32 {
        (16 + 7 * index) as f32
    }

    fn level(frame: &CpuFrame) -> f32 {
        let [r, g, b, _] = frame.pixel_f32(8, 8);
        (r + g + b) / 3.0 * 255.0
    }

    /// A reference frame of a seek's run failing (here reported broken while
    /// the target still decodes) fails that seek over to a reader, which
    /// returns the frame, and later seeks of the source use readers too.
    #[test]
    fn a_failed_reference_frame_turns_direct_seeks_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gray.mov");
        let settings = EncodeSettings::new(&path, VideoCodec::H264, 64, 48, FrameRate::FPS_30);
        let mut encoder = MediaEncoders::builtin().create(&settings).unwrap();
        for index in 0..30 {
            let level = gray(index) as u8;
            encoder
                .push_frame_owned(CpuFrame {
                    width: 64,
                    height: 48,
                    format: PixelFormat::Rgba8,
                    data: [level, level, level, 255].repeat(64 * 48),
                    alpha: AlphaMode::Opaque,
                    color: ColorInfo::srgb(),
                    pixel_aspect: PixelAspect::SQUARE,
                })
                .unwrap();
        }
        encoder.finish().unwrap();

        let mut source = AvSource::open(&path).unwrap();
        let frame = source.decode_cpu(&FrameRequest::new(29)).unwrap();
        assert!((level(&frame) - gray(29)).abs() < 4.0, "{}", level(&frame));
        assert!(source.seeks_decode_directly());
        let Direct::Ready(decoder) = &mut source.direct else {
            unreachable!("checked above");
        };
        decoder.fail_references = true;
        // Backwards: a direct seek from the sync sample at 0 through references.
        let frame = source.decode_cpu(&FrameRequest::new(10)).unwrap();
        assert!((level(&frame) - gray(10)).abs() < 4.0, "{}", level(&frame));
        assert!(!source.seeks_decode_directly());
        let frame = source.decode_cpu(&FrameRequest::new(3)).unwrap();
        assert!((level(&frame) - gray(3)).abs() < 4.0, "{}", level(&frame));
    }
}
