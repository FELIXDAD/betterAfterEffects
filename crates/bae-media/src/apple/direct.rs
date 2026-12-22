//! Seeks (issue #1079) and playback (issue #1099) without `AVAssetReader`:
//! the compressed samples a frame needs are read straight from the file and
//! decoded by one `VTDecompressionSession` that lives as long as the source.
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
//! Playback ([`DirectDecoder::play`]) is a play run: samples fed in decode
//! order from a sync sample, every picture from the first one asked for on
//! returned and kept by presentation time until asked for (the decoder
//! returns them in decode order: B-frames are reordered here), with
//! [`AHEAD`] frames decoding beyond the one delivered so decoding overlaps
//! rendering. A reader's `copyNextSampleBuffer` was seen to stall for good,
//! and new readers to deliver the next frame first, under heavy load
//! (#1099); these codecs no longer use one.
//!
//! [`AVSampleCursor`] provides the sample table: timing, sync flags and where
//! each sample's bytes are stored. Movies this cannot read exactly (more than
//! one edit, a time-scaled edit, several sample descriptions, fragments,
//! samples stored in another file, codecs other than H.264 / HEVC / ProRes)
//! never get a direct decoder; a seek it cannot serve (outside the edit)
//! falls back to a new reader, as before. When any frame of a seek's or a
//! play run fails to decode, that request and every later one of the source
//! use readers.
//!
//! **Threads and lifetimes.** A play run's frames report to its boxed
//! [`Playback`] (a condition variable wakes the playing thread); the run waits
//! for all of them before it ends (a seek, a jump back, an error, the
//! decoder dropped). A seek submits its samples with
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

/// Frames a play run keeps decoding ahead of the one delivered (in flight
/// or decoded and waiting), so decoding overlaps rendering like a reader's.
const AHEAD: usize = 4;

/// How long playback waits for the decoder before giving up on the frame.
const PLAY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Decodes the frames seeks ask for (see the module documentation).
pub(super) struct DirectDecoder {
    file: File,
    path: PathBuf,
    /// The storage path AVFoundation reports for this movie's samples.
    chunk_path: String,
    format: CFRetained<CMFormatDescription>,
    session: CFRetained<VTDecompressionSession>,
    lookahead: usize,
    /// Track time minus media time of the movie's one edit, in flicks.
    edit_offset: i64,
    /// The track times the edit shows, in flicks (`start..end`).
    edit_range: std::ops::Range<i64>,
    /// The run the session decoded last: the sync sample it started at and
    /// the last sample fed. `None` after an error (the next seek starts a new
    /// run).
    run: Option<(Retained<AVSampleCursor>, Retained<AVSampleCursor>)>,
    /// The play run, while frames are asked for one after another.
    play: Option<Play>,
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

/// What a fed frame's `sourceFrameRefCon` points to: both kinds start with
/// this tag.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Seek,
    Play,
}

/// The `sourceFrameRefCon` of a frame a seek fed: the seek's slot, and whether
/// the frame is the target (reference-only frames are decoded with
/// `DoNotOutputFrame`).
#[repr(C)]
struct Fed<'a> {
    kind: Kind,
    slot: &'a Mutex<Slot>,
    target: bool,
}

/// A play run's state shared with the output callback (the
/// `sourceFrameRefCon` of every frame it feeds; boxed so its address stays).
#[repr(C)]
struct Playback {
    kind: Kind,
    state: Mutex<Played>,
    ready: parking_lot::Condvar,
}

#[derive(Default)]
struct Played {
    /// Decoded pictures not delivered yet, by presentation time (media
    /// flicks): the decoder returns them in decode order.
    frames: std::collections::BTreeMap<i64, CFRetained<CVPixelBuffer>>,
    /// Frames submitted whose callback has not run.
    pending: usize,
    /// The first error any frame reported.
    failed: Option<i32>,
}

/// A play run: frames fed in decode order from a sync sample, every picture
/// from the first one asked for on kept until delivered.
struct Play {
    shared: Box<Playback>,
    /// The next sample to feed; `None` past the last one.
    next: Option<Retained<AVSampleCursor>>,
    /// Presentation time (media flicks) of the sync sample the run started
    /// at: pictures before it are its leading pictures, not fed.
    start_pts: i64,
    /// Pictures presented before this (media flicks) are decoded without
    /// output: the run started for a later one.
    from_pts: i64,
}

/// `VTDecompressionOutputCallback`: a seek's frame records the run's first
/// error and the target's picture; a play run's frame its picture by time.
unsafe extern "C-unwind" fn on_frame(
    _session: *mut c_void,
    frame: *mut c_void,
    status: i32,
    _flags: VTDecodeInfoFlags,
    image: *mut CVImageBuffer,
    pts: CMTime,
    _duration: CMTime,
) {
    // SAFETY: `frame` is a `Fed` or a `Playback`, both starting with the tag.
    match unsafe { *frame.cast::<Kind>() } {
        Kind::Seek => {
            // SAFETY: a `Fed` of the seek that fed this sample; the seek's
            // `Drain` waits for this callback before it and its slot go away.
            let fed = unsafe { &*frame.cast::<Fed<'_>>() };
            let mut slot = fed.slot.lock();
            if status != 0 && slot.failed.is_none() {
                slot.failed = Some(status);
            }
            if fed.target {
                slot.called = true;
                // SAFETY: a CVImageBuffer from the decoder, retained here (+0).
                slot.image = NonNull::new(image).map(|image| unsafe { CFRetained::retain(image) });
            }
        }
        Kind::Play => {
            // SAFETY: the `Playback` of the run that fed this sample; the run
            // waits for all its frames before the box goes away.
            let play = unsafe { &*frame.cast::<Playback>() };
            let mut played = play.state.lock();
            played.pending = played.pending.saturating_sub(1);
            if status != 0 {
                played.failed.get_or_insert(status);
            } else if let (Some(image), Some(pts)) = (NonNull::new(image), cmtime_to_flicks(pts)) {
                // SAFETY: a CVImageBuffer from the decoder, retained here (+0).
                played
                    .frames
                    .insert(pts, unsafe { CFRetained::retain(image) });
            }
            play.ready.notify_all();
        }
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
        compact: bool,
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
        let software = compact.then(|| {
            // SAFETY: the system exports this constant as a CFString.
            let key = unsafe { objc2_video_toolbox::kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder };
            CFDictionary::from_slices(&[key], &[objc2_core_foundation::CFBoolean::new(false)])
        });
        // SAFETY: valid video format description; the attributes dictionary is
        // an NSDictionary (toll-free bridged); VideoToolbox copies the callback
        // record. `out` receives a +1 reference.
        let status = unsafe {
            let attributes = &*std::ptr::from_ref(settings).cast::<CFDictionary>();
            VTDecompressionSession::create(
                None,
                &format,
                software.as_deref().map(|dict| dict.as_opaque()),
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
            lookahead: if compact { 1 } else { AHEAD },
            edit_offset: target_start - source_start,
            edit_range: target_start..target_start + target_duration,
            run: None,
            play: None,
            #[cfg(test)]
            fail_references: false,
        })
    }

    /// The sample on screen at track time `time` (flicks): the last one
    /// presented at or before it. `None` outside the edit.
    fn sample_at(&self, track: &AVAssetTrack, time: i64) -> Option<Retained<AVSampleCursor>> {
        if !self.edit_range.contains(&time) {
            return None;
        }
        // SAFETY: CMTime construction.
        let media = unsafe { CMTime::new(time - self.edit_offset, FLICKS_TIMESCALE) };
        // SAFETY: AVAssetTrack query; with precise timing the cursor sits on
        // the last sample presented at or before `media` (the first one when
        // none is).
        unsafe { track.makeSampleCursorWithPresentationTimeStamp(media) }
    }

    /// Ends the play run: waits for its frames, then drops it and its
    /// pictures (in that order: the callbacks point into it).
    fn end_play(&mut self) {
        let play = self.play.take();
        if play.is_some() {
            // SAFETY: valid session; afterwards no callback reaches the run.
            unsafe { self.session.wait_for_asynchronous_frames() };
        }
        drop(play);
    }

    /// The decoded frame on screen at track time `time` while frames are
    /// asked for in order (playback): continues the play run when `time` is
    /// not before its last frame, else starts one at the preceding sync
    /// sample, and keeps [`AHEAD`] frames decoding beyond the one returned.
    /// `Ok(None)` when this decoder cannot serve it.
    pub(super) fn play(
        &mut self,
        track: &AVAssetTrack,
        time: i64,
    ) -> Result<Option<CFRetained<CVPixelBuffer>>, MediaError> {
        let Some(target) = self.sample_at(track, time) else {
            self.end_play();
            return Ok(None);
        };
        let Some(target_pts) = pts_flicks(&target) else {
            self.end_play();
            return Ok(None);
        };
        let continues = self.play.as_ref().is_some_and(|play| {
            let played = play.shared.state.lock();
            // Not before what the run still holds or will decode.
            target_pts >= play.from_pts
                && played
                    .frames
                    .keys()
                    .next()
                    .is_none_or(|&first| target_pts >= first)
        });
        if !continues {
            self.end_play();
            // Seeks continue their own runs; this one replaces the decoder state.
            self.run = None;
            let Some(start) = sync_start(&target) else {
                return Ok(None);
            };
            self.play = Some(Play {
                shared: Box::new(Playback {
                    kind: Kind::Play,
                    state: Mutex::new(Played::default()),
                    ready: parking_lot::Condvar::new(),
                }),
                start_pts: pts_flicks(&start).unwrap_or(i64::MIN),
                next: Some(start),
                from_pts: target_pts,
            });
        }
        match self.play_to(target_pts, &target) {
            Ok(Some(image)) => Ok(Some(image)),
            other => {
                self.end_play();
                other
            }
        }
    }

    /// Feeds the play run until the picture presented at `target_pts` came
    /// back, then on until [`AHEAD`] frames are ahead of it.
    fn play_to(
        &mut self,
        target_pts: i64,
        target: &AVSampleCursor,
    ) -> Result<Option<CFRetained<CVPixelBuffer>>, MediaError> {
        let play = self.play.as_ref().expect("a play run");
        let refcon = ptr::from_ref(&*play.shared).cast_mut().cast::<c_void>();
        let (start_pts, from_pts) = (play.start_pts, play.from_pts);
        let mut next = play.next.clone();
        let mut fed_target = next.as_ref().is_none_or(|next| after(next, target));
        let mut image = None;
        let mut fed = 0;
        loop {
            {
                let mut played = play.shared.state.lock();
                if let Some(status) = played.failed {
                    return Err(status_error("decoding the played frames", status));
                }
                if image.is_none() {
                    // Pictures before the target are past (playback skipped them).
                    played.frames = played.frames.split_off(&target_pts);
                    image = played.frames.get(&target_pts).cloned();
                }
                let ahead = played.pending + played.frames.len();
                let done = image.is_some() && (ahead > self.lookahead || next.is_none());
                if done {
                    break;
                }
                if image.is_none() && (next.is_none() || ahead > self.lookahead + MAX_RUN) {
                    if played.pending == 0 {
                        if fed_target || next.is_none() {
                            // Fed, decoded, no picture: the decoder dropped it.
                            return Err(platform_error("the decoder dropped a played frame"));
                        }
                    } else if play
                        .shared
                        .ready
                        .wait_for(&mut played, PLAY_TIMEOUT)
                        .timed_out()
                    {
                        return Err(platform_error("the decoder stopped returning frames"));
                    }
                    continue;
                }
                if image.is_none() && played.pending >= self.lookahead && fed_target {
                    if play
                        .shared
                        .ready
                        .wait_for(&mut played, PLAY_TIMEOUT)
                        .timed_out()
                    {
                        return Err(platform_error("the decoder stopped returning frames"));
                    }
                    continue;
                }
            }
            let Some(cursor) = next.take() else {
                continue;
            };
            if fed > MAX_RUN {
                return Ok(None);
            }
            fed += 1;
            // SAFETY: cursor queries.
            let (pts, droppable) = unsafe {
                (
                    pts_flicks(&cursor),
                    cursor.currentSampleSyncInfo().sampleIsDroppable.as_bool(),
                )
            };
            let pts = pts.unwrap_or(i64::MIN);
            let is_target = same(&cursor, target);
            // The run's leading pictures, and pictures before the first one
            // asked for nothing depends on, are not needed.
            let early = pts < from_pts;
            let skip = !is_target && (pts < start_pts || (early && droppable));
            if !skip {
                play.shared.state.lock().pending += 1;
                if !self.feed(&cursor, refcon, !early || is_target)? {
                    play.shared.state.lock().pending -= 1;
                    return Ok(None);
                }
            }
            fed_target |= is_target;
            let following = cursor.copy();
            // SAFETY: cursor step.
            next = (unsafe { following.stepInDecodeOrderByCount(1) } == 1).then_some(following);
        }
        if let Some(play) = self.play.as_mut() {
            play.next = next;
        }
        Ok(image)
    }

    /// The decoded frame on screen at track time `time` (flicks): the last
    /// sample presented at or before it. `Ok(None)` when this decoder cannot
    /// serve it (the caller starts a reader instead).
    pub(super) fn decode(
        &mut self,
        track: &AVAssetTrack,
        time: i64,
    ) -> Result<Option<CFRetained<CVPixelBuffer>>, MediaError> {
        self.end_play();
        let Some(target) = self.sample_at(track, time) else {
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
                kind: Kind::Seek,
                slot: &slot,
                target: false,
            },
            Fed {
                kind: Kind::Seek,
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
            let refcon = ptr::from_ref(fed).cast_mut().cast::<c_void>();
            if !skip && !self.feed(&next, refcon, is_target)? {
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

    /// Reads the sample at `cursor` and submits it for decoding, reporting to
    /// `refcon` (a [`Fed`] or a [`Playback`]), with a picture only when
    /// `output`. `Ok(false)` when the sample is not in this file.
    fn feed(
        &self,
        cursor: &AVSampleCursor,
        refcon: *mut c_void,
        output: bool,
    ) -> Result<bool, MediaError> {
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
        if !output {
            flags |= VTDecodeFrameFlags::Frame_DoNotOutputFrame;
        }
        let mut info = VTDecodeInfoFlags(0);
        // SAFETY: valid session and sample (retained by the session while it
        // decodes); `refcon` stays valid until the seek's `Drain` or the play
        // run waited for the callbacks.
        let status = unsafe { self.session.decode_frame(&sample, flags, refcon, &mut info) };
        if status != 0 {
            return Err(status_error("VTDecompressionSessionDecodeFrame", status));
        }
        #[cfg(test)]
        if !output && self.fail_references {
            // As if the decoder had reported this reference frame broken.
            // SAFETY: as above; the tag tells which kind `refcon` is.
            unsafe {
                match *refcon.cast::<Kind>() {
                    Kind::Seek => {
                        (*refcon.cast::<Fed<'_>>())
                            .slot
                            .lock()
                            .failed
                            .get_or_insert(-12909);
                    }
                    Kind::Play => {
                        (*refcon.cast::<Playback>())
                            .state
                            .lock()
                            .failed
                            .get_or_insert(-12909);
                    }
                }
            }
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
        self.end_play();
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
    use super::super::tests::{gray, gray_movie, level};
    use super::super::{AvSource, Direct};
    use crate::{FrameRequest, MediaSource as _};

    /// A reference frame of a seek's run failing (here reported broken while
    /// the target still decodes) fails that seek over to a reader, which
    /// returns the frame, and later seeks of the source use readers too.
    #[test]
    fn a_failed_reference_frame_turns_direct_seeks_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gray.mov");
        gray_movie(&path);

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

    /// Playing on without a reader: every frame comes back in order, no
    /// reader runs; when a reference frame of the play run fails, that frame
    /// comes from a reader and the source uses readers from then on.
    #[test]
    fn playback_without_a_reader_and_its_failure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gray.mov");
        gray_movie(&path);

        let mut source = AvSource::open(&path).unwrap();
        for index in 0..12 {
            let frame = source.decode_cpu(&FrameRequest::new(index)).unwrap();
            assert!((level(&frame) - gray(index)).abs() < 4.0, "frame {index}");
        }
        assert!(source.seeks_decode_directly());
        assert!(!source.reader_running());

        // A new play run from a seek into the GOP: frames before the one
        // asked for are decoded without output, as references.
        let frame = source.decode_cpu(&FrameRequest::new(25)).unwrap();
        assert!((level(&frame) - gray(25)).abs() < 4.0);
        let Direct::Ready(decoder) = &mut source.direct else {
            unreachable!("checked above");
        };
        decoder.end_play();
        decoder.fail_references = true;
        let frame = source.decode_cpu(&FrameRequest::new(18)).unwrap();
        assert!((level(&frame) - gray(18)).abs() < 4.0);
        assert!(!source.seeks_decode_directly());
        let frame = source.decode_cpu(&FrameRequest::new(19)).unwrap();
        assert!((level(&frame) - gray(19)).abs() < 4.0);
    }
}
