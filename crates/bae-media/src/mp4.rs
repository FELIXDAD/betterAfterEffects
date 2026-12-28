//! Minimal ISO-BMFF / QuickTime box reading: just enough to find the encoder
//! delay ("priming") and valid length of the first audio track, which the
//! symphonia MP4 reader does not apply. Without it AAC audio starts ~44 ms late
//! (2112 samples at 48 kHz) against the picture.
//!
//! Two signals are understood:
//! * the audio track's edit list (`moov/trak/edts/elst`): the first edit's
//!   media time is the priming, its duration the valid length (cameras,
//!   AVAssetWriter, AE);
//! * iTunes gapless info (`iTunSMPB` in `moov/udta/meta/ilst`): priming,
//!   padding and the original sample count (afconvert, iTunes, many encoders).
//!
//! On Windows it also reads the video track's sample tables (keyframes and
//! decode / presentation times, for trimming) and adds the edit list that
//! Media Foundation's MPEG-4 sink leaves out.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Gapless trimming of an audio track, in sample frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AudioTrim {
    /// Decoded frames to drop at the start.
    pub priming: u64,
    /// Valid frames after the priming, if known.
    pub valid: Option<u64>,
    /// Frames of silence before them: the sound begins later than the picture.
    pub delay: u64,
}

impl AudioTrim {
    /// The sound begins `late` frames after the picture (before it: negative; what is heard
    /// before the first picture is not in the movie, as in After Effects).
    fn after_the_picture(mut self, late: i64) -> Self {
        let early = late.min(0).unsigned_abs();
        self.delay = late.max(0) as u64;
        self.priming += early;
        self.valid = self.valid.map(|n| n.saturating_sub(early));
        self
    }

    /// How long the sound is, silence and all, of a track with `decoded` frames.
    pub fn frames(&self, decoded: Option<u64>) -> Option<u64> {
        let heard = self
            .valid
            .or_else(|| decoded.map(|n| n.saturating_sub(self.priming)));
        heard.map(|n| n + self.delay)
    }
}

/// Reads the trim of the first audio track of an MP4 / QuickTime file.
/// `None` when the file has neither signal or cannot be parsed.
pub(crate) fn audio_trim(path: &Path, sample_rate: u32) -> Option<AudioTrim> {
    let moov = read_moov(path)?;
    let movie_timescale = find(&moov, b"mvhd").and_then(mvhd_timescale)?;
    let track = children(&moov)
        .filter(|(kind, _)| kind == b"trak")
        .map(|(_, body)| body)
        .find(|trak| is_sound(trak))?;
    let mut trim = elst_trim(track, movie_timescale, sample_rate)
        .or_else(|| itunsmpb(&moov))
        .or_else(|| fragment_trim(&moov, track));
    // The header of a movie in fragments has the length of the first alone, or none.
    if find(&moov, b"mvex").is_some() {
        let trim = trim.get_or_insert_default();
        let all = fragments_of(path, &moov, track).map(|sound| {
            let samples = u128::from(sound.shown) * u128::from(sample_rate);
            (samples / u128::from(sound.scale)) as u64
        });
        trim.valid = all.map(|n| n.saturating_sub(trim.priming));
    }
    let late = i128::from(sound_after_picture(&moov, track)) * i128::from(sample_rate)
        / i128::from(movie_timescale.max(1));
    if trim.is_none() && late == 0 {
        return None;
    }
    Some(trim.unwrap_or_default().after_the_picture(late as i64))
}

/// How much later the sound begins than the picture, in movie time (before it: negative).
/// A file of sound alone begins with it.
fn sound_after_picture(moov: &[u8], sound: &[u8]) -> i64 {
    let start = |trak| first_edit(trak).map_or(0, |(start, _, _)| start as i64);
    video_track(moov).map_or(0, |picture| start(sound) - start(picture))
}

/// AAC in fragments without an edit list: the encoder's first packet is no sound (After
/// Effects 26.2.1 leaves out these 1024 frames).
fn fragment_trim(moov: &[u8], sound: &[u8]) -> Option<AudioTrim> {
    find(moov, b"mvex")?;
    let described = find_path(sound, &[b"mdia", b"minf", b"stbl", b"stsd"])?;
    let (kind, _) = children(described.get(8..)?).next()?;
    (&kind == b"mp4a").then_some(AudioTrim {
        priming: 1024,
        ..AudioTrim::default()
    })
}

pub(crate) fn read_moov(path: &Path) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    locate_moov(&mut file).map(|(_, _, body)| body)
}

/// Feed only sound tracks to the audio demuxer. Some cameras put a large
/// HEVC parameter set in the video track, exceeding the audio parser's
/// hvcC limit. Mark non-audio tracks as free space in the reader, never on
/// disk. Keeping their sizes leaves every chunk offset and seek unchanged.
/// A movie in fragments names each track once more (`trex`), and is refused
/// with more of these than tracks: those are hidden too.
pub(crate) struct AudioTracks {
    file: std::fs::File,
    position: u64,
    hidden: Vec<u64>,
}

impl AudioTracks {
    pub(crate) fn open(mut file: std::fs::File) -> std::io::Result<Self> {
        let mut hidden = Vec::new();
        if let Some((_, _, moov)) = locate_moov(&mut file) {
            let base = file.stream_position()? - moov.len() as u64;
            let mut tracks = Vec::new();
            for (at, kind, body) in child_offsets(&moov) {
                if &kind == b"trak" && !is_sound(body) {
                    hidden.push(base + at as u64 + 4);
                    tracks.extend(track_id(body));
                }
            }
            for (_, _, extends) in child_offsets(&moov).filter(|(_, kind, _)| kind == b"mvex") {
                let inside = extends.as_ptr() as usize - moov.as_ptr() as usize;
                for (at, kind, body) in child_offsets(extends) {
                    if &kind == b"trex" && be_u32(body, 4).is_some_and(|id| tracks.contains(&id)) {
                        hidden.push(base + (inside + at) as u64 + 4);
                    }
                }
            }
        }
        file.rewind()?;
        Ok(Self {
            file,
            position: 0,
            hidden,
        })
    }
}

impl Read for AudioTracks {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(buf)?;
        let end = self.position + n as u64;
        for &at in &self.hidden {
            let lo = self.position.max(at);
            let hi = end.min(at + 4);
            if lo < hi {
                buf[(lo - self.position) as usize..(hi - self.position) as usize]
                    .copy_from_slice(&b"free"[(lo - at) as usize..(hi - at) as usize]);
            }
        }
        self.position = end;
        Ok(n)
    }
}
impl Seek for AudioTracks {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.position = self.file.seek(to)?;
        Ok(self.position)
    }
}
impl symphonia::core::io::MediaSource for AudioTracks {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        self.file.metadata().ok().map(|m| m.len())
    }
}

/// The top-level `moov` box: file offset, box size and body (at most 64 MB).
fn locate_moov(file: &mut std::fs::File) -> Option<(u64, u64, Vec<u8>)> {
    let (offset, size, header_len) = locate_box(file, b"moov")?;
    let body_len = usize::try_from(size - header_len).ok()?.min(64 << 20);
    let mut body = vec![0; body_len];
    file.read_exact(&mut body).ok()?;
    Some((offset, size, body))
}

/// Offset, size and header length. Leaves the cursor at the first payload byte.
pub(crate) fn locate_box(file: &mut std::fs::File, kind: &[u8; 4]) -> Option<(u64, u64, u64)> {
    let len = file.metadata().ok()?.len();
    let mut offset = 0_u64;
    while offset + 8 <= len {
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut header = [0_u8; 16];
        file.read_exact(&mut header[..8]).ok()?;
        let mut size = u64::from(u32::from_be_bytes(header[..4].try_into().ok()?));
        let mut header_len = 8;
        if size == 1 {
            file.read_exact(&mut header[8..16]).ok()?;
            size = u64::from_be_bytes(header[8..16].try_into().ok()?);
            header_len = 16;
        } else if size == 0 {
            size = len - offset;
        }
        if size < header_len || size > len - offset {
            return None;
        }
        if &header[4..8] == kind {
            return Some((offset, size, header_len));
        }
        offset += size;
    }
    None
}

/// Iterates the child boxes of a container body: (type, body).
pub(crate) fn children(body: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> + '_ {
    child_offsets(body).map(|(_, kind, child)| (kind, child))
}

fn child_offsets(body: &[u8]) -> impl Iterator<Item = (usize, [u8; 4], &[u8])> + '_ {
    let mut offset = 0_usize;
    std::iter::from_fn(move || {
        if offset + 8 > body.len() {
            return None;
        }
        let size32 = u32::from_be_bytes(body[offset..offset + 4].try_into().ok()?) as usize;
        let kind: [u8; 4] = body[offset + 4..offset + 8].try_into().ok()?;
        let (size, header) = match size32 {
            1 => (
                usize::try_from(u64::from_be_bytes(
                    body.get(offset + 8..offset + 16)?.try_into().ok()?,
                ))
                .ok()?,
                16,
            ),
            0 => (body.len() - offset, 8),
            n => (n, 8),
        };
        if size < header || offset + size > body.len() {
            return None;
        }
        let child = &body[offset + header..offset + size];
        let start = offset;
        offset += size;
        Some((start, kind, child))
    })
}

/// The first box of `kind` among the children of `body`.
pub(crate) fn find<'a>(body: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    children(body).find(|(k, _)| k == kind).map(|(_, b)| b)
}

/// Follows a path of box types.
pub(crate) fn find_path<'a>(body: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(body, |body, kind| find(body, kind))
}

/// Adobe's alpha label of a QuickTime movie (`moov/udta/ALFA`, written by AE
/// with alpha): AE 26 reads such a movie as premultiplied with the matte
/// colour it names, without asking. Measured 2026-12-15: bytes 2–5 a
/// big-endian 1 (premultiplied; zeros read as straight), bytes 6–8 the
/// matte's RGB (AE premultiplies with the comp's background colour).
pub(crate) fn adobe_alpha(moov: &[u8]) -> Option<(crate::AlphaMode, [u8; 3])> {
    let alfa = find_path(moov, &[b"udta", b"ALFA"])?;
    let matte = alfa.get(6..9)?;
    Some(match be_u32(alfa, 2)? {
        1 => (
            crate::AlphaMode::Premultiplied,
            [matte[0], matte[1], matte[2]],
        ),
        _ => (crate::AlphaMode::Straight, [0; 3]),
    })
}

pub(crate) fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

pub(crate) fn be_u64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// `mvhd` / `mdhd` timescale (full box: version byte + flags first).
pub(crate) fn mvhd_timescale(body: &[u8]) -> Option<u32> {
    let version = *body.first()?;
    be_u32(body, if version == 1 { 20 } else { 12 })
}

/// The number of a track.
fn track_id(trak: &[u8]) -> Option<u32> {
    let header = find(trak, b"tkhd")?;
    be_u32(header, if *header.first()? == 1 { 20 } else { 12 })
}

fn is_sound(trak: &[u8]) -> bool {
    // hdlr: version/flags (4), pre_defined (4), handler_type (4).
    find_path(trak, &[b"mdia", b"hdlr"]).is_some_and(|hdlr| hdlr.get(8..12) == Some(b"soun"))
}

/// Presentation start and duration of the first video track, in MF's 100 ns units. The
/// presentation descriptor describes the whole movie, including longer audio.
#[cfg(windows)]
pub(crate) fn video_range(moov: &[u8]) -> Option<(i64, i64)> {
    let scale = mvhd_timescale(find(moov, b"mvhd")?)?;
    let track = video_track(moov)?;
    let header = find(track, b"tkhd")?;
    let duration = if *header.first()? == 1 {
        be_u64(header, 28)?
    } else {
        u64::from(be_u32(header, 20)?)
    };
    if duration == 0 || scale == 0 {
        return None;
    } // Fragmented movie.
    let start = first_edit(track).map_or(0, |(start, _, _)| start);
    let ticks = |t| i64::try_from(u128::from(t) * 10_000_000 / u128::from(scale)).ok();
    Some((ticks(start)?, ticks(duration.checked_sub(start)?)?))
}

/// The samples of a track of a movie in fragments, whose header has the length of the first
/// fragment alone, or none.
#[cfg_attr(target_os = "linux", allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fragments {
    pub samples: u64,
    /// How long they are shown, and how much longer the first is than the others: writers
    /// put the sound encoder's delay there. In `scale` a second.
    pub shown: u64,
    pub held: u64,
    pub scale: u32,
}

#[cfg(any(windows, target_vendor = "apple", test))]
impl Fragments {
    /// Pictures in a second, without the wait on the first (After Effects 26.2.1).
    pub fn rate(&self) -> f64 {
        let shown = (self.shown - self.held).max(1);
        self.samples as f64 * f64::from(self.scale) / shown as f64
    }

    /// The wait on the first picture, in units of which a second has `scale`.
    pub fn wait(&self, scale: i64) -> i64 {
        (i128::from(self.held) * i128::from(scale) / i128::from(self.scale.max(1))) as i64
    }
}

/// [`Fragments`] of the first video track; `None` for a movie that is not in any.
#[cfg(any(windows, target_vendor = "apple", test))]
pub(crate) fn fragments(path: &Path, moov: &[u8]) -> Option<Fragments> {
    find(moov, b"mvex")?;
    fragments_of(path, moov, video_track(moov)?)
}

fn fragments_of(path: &Path, moov: &[u8], track: &[u8]) -> Option<Fragments> {
    let extends = find(moov, b"mvex")?;
    let id = track_id(track)?;
    let scale = find_path(track, &[b"mdia", b"mdhd"]).and_then(mvhd_timescale)?;
    let usual = children(extends)
        .find(|(kind, body)| kind == b"trex" && be_u32(body, 4) == Some(id))
        .and_then(|(_, body)| be_u32(body, 12))
        .unwrap_or(0);
    let (mut samples, mut shown, mut first) = (0_u64, 0_u64, None);
    // The shortest and the longest after the first.
    let (mut short, mut long) = (u32::MAX, 0);
    let mut add = |count: u32, each: u32| {
        let mut count = u64::from(count);
        samples = samples.saturating_add(count);
        shown = shown.saturating_add(count * u64::from(each));
        if count > 0 && first.is_none() {
            first = Some(each);
            count -= 1;
        }
        if count > 0 {
            (short, long) = (short.min(each), long.max(each));
        }
    };
    if let Some(table) = find_path(track, &[b"mdia", b"minf", b"stbl", b"stts"]) {
        for entry in table.get(8..)?.as_chunks::<8>().0 {
            add(be_u32(entry, 0)?, be_u32(entry, 4)?);
        }
    }
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut at = 0;
    // What a recording that broke off has is what it has.
    while let Some((kind, size, header)) = box_at(&mut file, at, len) {
        if &kind == b"moof" && size < 64 << 20 {
            let mut body = vec![0; (size - header) as usize];
            if file.read_exact(&mut body).is_err() {
                break;
            }
            for (_, part) in children(&body).filter(|(kind, _)| kind == b"traf") {
                fragment_durations(part, id, usual, &mut add);
            }
        }
        // (Of a broken file the size may be anything.)
        let Some(next) = at.checked_add(size) else {
            break;
        };
        at = next;
    }
    let held = match first.map(u64::from) {
        Some(first) if samples > 2 && long - short <= 2 => {
            first.saturating_sub((shown - first) / (samples - 1))
        }
        _ => 0,
    };
    (samples > 0 && shown > 0 && scale > 0).then_some(Fragments {
        samples,
        shown,
        held: if held > 2 { held } else { 0 },
        scale,
    })
}

/// Kind, size and header length of the box at `at`, with the cursor after its header.
fn box_at(file: &mut std::fs::File, at: u64, len: u64) -> Option<([u8; 4], u64, u64)> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut head = [0_u8; 16];
    file.read_exact(&mut head[..8]).ok()?;
    let (size, header) = match be_u32(&head, 0)? {
        0 => (len - at, 8),
        1 => {
            file.read_exact(&mut head[8..]).ok()?;
            (be_u64(&head, 8)?, 16)
        }
        size => (u64::from(size), 8),
    };
    (size >= header).then_some((head[4..8].try_into().ok()?, size, header))
}

/// How many samples of the track `id` are how long in a `traf`.
fn fragment_durations(
    part: &[u8],
    id: u32,
    usual: u32,
    add: &mut impl FnMut(u32, u32),
) -> Option<()> {
    let header = find(part, b"tfhd").filter(|header| be_u32(header, 4) == Some(id))?;
    let flags = be_u32(header, 0)?;
    let at = 8 + if flags & 1 != 0 { 8 } else { 0 } + if flags & 2 != 0 { 4 } else { 0 };
    let usual = match flags & 8 {
        0 => usual,
        _ => be_u32(header, at)?,
    };
    for (_, run) in children(part).filter(|(kind, _)| kind == b"trun") {
        let (flags, count) = (be_u32(run, 0)?, be_u32(run, 4)?);
        if flags & 0x100 == 0 {
            add(count, usual);
            continue;
        }
        let first = 8 + 4 * (flags & 5).count_ones() as usize;
        let size = 4 * (flags & 0xf00).count_ones() as usize;
        for sample in run.get(first..)?.chunks_exact(size).take(count as usize) {
            add(1, be_u32(sample, 0)?);
        }
    }
    Some(())
}

/// Movie start, duration and media start for the first nonempty edit.
fn first_edit(trak: &[u8]) -> Option<(u64, u64, u64)> {
    let elst = find_path(trak, &[b"edts", b"elst"])?;
    let version = *elst.first()?;
    let count = be_u32(elst, 4)?;
    let mut at = 8;
    let mut start = 0u64;
    for _ in 0..count {
        let (duration, media_time) = if version == 1 {
            let d = be_u64(elst, at)?;
            let m = be_u64(elst, at + 8)? as i64;
            at += 20;
            (d, m)
        } else {
            let d = u64::from(be_u32(elst, at)?);
            let m = i64::from(be_u32(elst, at + 4)? as i32);
            at += 12;
            (d, m)
        };
        if media_time < 0 {
            start = start.checked_add(duration)?;
            continue;
        }
        return Some((start, duration, media_time as u64));
    }
    None
}

fn is_video(trak: &[u8]) -> bool {
    find_path(trak, &[b"mdia", b"hdlr"]).is_some_and(|hdlr| hdlr.get(8..12) == Some(b"vide"))
}

/// The first video `trak` body.
fn video_track(moov: &[u8]) -> Option<&[u8]> {
    children(moov)
        .find(|(kind, trak)| kind == b"trak" && is_video(trak))
        .map(|(_, trak)| trak)
}

/// The bytes of every sample of the first video track, in decode order
/// (`stsz`).
#[cfg(any(windows, all(test, target_vendor = "apple")))]
pub(crate) fn video_sample_sizes(moov: &[u8]) -> Option<Vec<u32>> {
    let stsz = find_path(video_track(moov)?, &[b"mdia", b"minf", b"stbl", b"stsz"])?;
    // Version and flags, one size for all samples (or 0), the count, then
    // a size each.
    let (same, count) = (be_u32(stsz, 4)?, be_u32(stsz, 8)? as usize);
    if same != 0 {
        return Some(vec![same; count]);
    }
    (0..count).map(|i| be_u32(stsz, 12 + 4 * i)).collect()
}

/// The size of the coded pictures of a QuickTime / MPEG-4 movie, from its
/// header alone (no decoder is opened).
pub fn picture_size(path: &Path) -> Option<[u32; 2]> {
    let moov = read_moov(path)?;
    let stsd = find_path(video_track(&moov)?, &[b"mdia", b"minf", b"stbl", b"stsd"])?;
    // Version and flags, the entry count, then the first sample entry: its
    // length and format, 24 bytes, the width and the height.
    let side = |at: usize| {
        Some(u32::from(u16::from_be_bytes(
            stsd.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    Some([side(40)?, side(42)?]).filter(|size| size.iter().all(|v| *v > 0))
}

fn track_matrix(moov: &[u8]) -> Option<&[u8]> {
    let tkhd = find(video_track(moov)?, b"tkhd")?;
    let start = match tkhd.first()? {
        0 => 40,
        1 => 52,
        _ => return None,
    };
    tkhd.get(start..start + 36)
}

pub(crate) fn orientation(moov: &[u8]) -> Option<crate::Orientation> {
    let m = track_matrix(moov)?;
    // Reject perspective and shear; never guess a turn for an arbitrary transform.
    if be_u32(m, 8)? != 0 || be_u32(m, 20)? != 0 || be_u32(m, 32)? != 1 << 30 {
        return None;
    }
    crate::Orientation::matrix([
        be_u32(m, 0)? as i32,
        be_u32(m, 4)? as i32,
        be_u32(m, 12)? as i32,
        be_u32(m, 16)? as i32,
    ])
}

/// Both trimmers keep the coded picture. Copy the video matrix (including
/// translation and reflection) only after the muxer has finished writing.
/// The fixed-size patch leaves sample offsets, audio and timecode untouched.
#[cfg(any(windows, target_vendor = "apple"))]
pub(crate) fn preserve_matrix(source: &Path, output: &Path) -> Result<(), crate::MediaError> {
    use crate::MediaError;
    use std::io::Write;
    let input =
        read_moov(source).ok_or_else(|| MediaError::decode(source, "missing movie header"))?;
    let matrix = track_matrix(&input)
        .ok_or_else(|| MediaError::decode(source, "missing video track matrix"))?;
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(output)
        .map_err(|e| MediaError::write(output, e))?;
    let (_, _, dest) =
        locate_moov(&mut file).ok_or_else(|| MediaError::decode(output, "missing movie header"))?;
    let end = file
        .stream_position()
        .map_err(|e| MediaError::write(output, e))?;
    let current = track_matrix(&dest)
        .ok_or_else(|| MediaError::decode(output, "missing video track matrix"))?;
    if current == matrix {
        return Ok(());
    }
    let offset = current.as_ptr() as usize - dest.as_ptr() as usize;
    file.seek(SeekFrom::Start(end - dest.len() as u64 + offset as u64))
        .and_then(|_| file.write_all(matrix))
        .map_err(|e| MediaError::write(output, e))
}

pub(crate) fn raw_codec(moov: &[u8]) -> Option<&'static str> {
    let stsd = find_path(video_track(moov)?, &[b"mdia", b"minf", b"stbl", b"stsd"])?;
    match stsd.get(12..16)? {
        b"aprn" => Some("Apple ProRes RAW"),
        b"aprh" => Some("Apple ProRes RAW HQ"),
        _ => None,
    }
}

/// H.264 section 7.3.2.1.1. Read the chroma format and actual sample
/// depth from an SPS NAL unit, with neither a length nor a start code.
#[cfg(any(windows, target_vendor = "apple", test))]
pub(crate) fn h264_sps(nal: &[u8]) -> Option<(u8, u8)> {
    use symphonia::core::io::{BitReaderLtr, ReadBitsLtr};

    fn ue(bits: &mut BitReaderLtr<'_>) -> Option<u32> {
        let zeros = bits.read_unary_zeros_capped(6).ok()?;
        if zeros > 5 {
            return None;
        }
        Some((1 << zeros) - 1 + bits.read_bits_leq32(zeros).ok()?)
    }

    let [header, profile, _, _, data @ ..] = nal else {
        return None;
    };
    if header & 0x9f != 7 {
        return None;
    }
    // None of the bounded codes in this prefix can contain a run of
    // sixteen zero bits, so we can read it before removing EPBs.
    let mut bits = BitReaderLtr::new(data);
    if ue(&mut bits)? > 31 {
        return None;
    }
    match *profile {
        66 | 77 | 88 => return Some((1, 8)),
        44 | 83 | 86 | 100 | 110 | 118 | 122 | 128 | 134 | 135 | 138 | 139 | 144 | 244 => {}
        _ => return None,
    }
    let chroma = ue(&mut bits)?;
    if chroma > 3 {
        return None;
    }
    if chroma == 3 {
        bits.read_bits_leq32(1).ok()?; // separate_colour_plane_flag
    }
    let luma = ue(&mut bits)?;
    let chroma_depth = ue(&mut bits)?;
    (luma <= 6 && luma == chroma_depth).then_some((chroma as u8, 8 + luma as u8))
}

/// The first AVC sequence parameter set in a video sample description.
#[cfg(any(windows, target_vendor = "apple", test))]
pub(crate) fn avc_layout(moov: &[u8]) -> Option<(u8, u8)> {
    let stsd = find_path(video_track(moov)?, &[b"mdia", b"minf", b"stbl", b"stsd"])?;
    let (kind, entry) = children(stsd.get(8..)?).next()?;
    if !matches!(&kind, b"avc1" | b"avc3") {
        return None;
    }
    let config = find(entry.get(78..)?, b"avcC")?;
    if *config.first()? != 1 || config.get(5)? & 31 == 0 {
        return None;
    }
    let len = u16::from_be_bytes(config.get(6..8)?.try_into().ok()?);
    h264_sps(config.get(8..8 + usize::from(len))?)
}

/// Range Extensions is a family of HEVC profiles, not a bit depth.
/// Read chromaFormat and bitDepthLumaMinus8 from the configuration record in the visual sample entry.
#[cfg(any(windows, target_vendor = "apple"))]
pub(crate) fn hevc_layout(moov: &[u8]) -> Option<(u8, u8)> {
    let stsd = find_path(video_track(moov)?, &[b"mdia", b"minf", b"stbl", b"stsd"])?;
    let entry = stsd.get(8..)?;
    if !matches!(entry.get(4..8)?, b"hvc1" | b"hev1") {
        return None;
    }
    let config = find(entry.get(86..be_u32(entry, 0)? as usize)?, b"hvcC")?;
    Some((*config.get(16)? & 3, 8 + (*config.get(17)? & 7)))
}

/// The media time shown first: that of the track's only non-empty edit (0
/// without an edit list). `None` when the edit list cuts the media into
/// several pieces or changes its rate (no single offset maps media time to
/// presentation time).
#[cfg(any(windows, test))]
fn media_start(trak: &[u8]) -> Option<i64> {
    let Some(elst) = find_path(trak, &[b"edts", b"elst"]) else {
        return Some(0);
    };
    let entry = if *elst.first()? == 1 { 20 } else { 12 };
    let mut start = None;
    for i in 0..be_u32(elst, 4)? as usize {
        let at = i.checked_mul(entry)? + 8;
        let (media_time, rate) = if entry == 20 {
            (be_u64(elst, at + 8)? as i64, be_u32(elst, at + 16)?)
        } else {
            (
                i64::from(be_u32(elst, at + 4)? as i32),
                be_u32(elst, at + 8)?,
            )
        };
        if media_time == -1 {
            continue; // Empty edit.
        }
        if start.is_some() || media_time < 0 || rate != 0x0001_0000 {
            return None;
        }
        start = Some(media_time);
    }
    start
}

/// Per-sample values of a run-length table (`stts`, `ctts`: entry count,
/// then sample count / value pairs) and the number of samples it covers.
#[cfg(any(windows, test))]
fn runs(table: &[u8]) -> Option<(u64, impl Iterator<Item = u32> + '_)> {
    let count = be_u32(table, 4)? as usize;
    let entries = table.get(8..count.checked_mul(8)?.checked_add(8)?)?;
    let entries = entries
        .as_chunks::<8>()
        .0
        .iter()
        .map(|&[a, b, c, d, e, f, g, h]| {
            (
                u32::from_be_bytes([a, b, c, d]),
                u32::from_be_bytes([e, f, g, h]),
            )
        });
    let total = entries.clone().map(|(n, _)| u64::from(n)).sum();
    Some((
        total,
        entries.flat_map(|(n, value)| std::iter::repeat_n(value, n as usize)),
    ))
}

/// One sample of a track, in the track's media timescale.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TableSample {
    decode: i64,
    composition: i64,
    duration: i64,
    sync: bool,
}

/// The samples of a sample table (`stbl`) in decode order, from `stts`
/// (durations), `ctts` (composition offsets, read as signed like every
/// muxer writes them) and `stss` (sync samples; all samples are sync
/// samples without one). `None` when the tables disagree.
#[cfg(any(windows, test))]
fn sample_table(stbl: &[u8]) -> Option<impl Iterator<Item = TableSample> + '_> {
    let (count, durations) = runs(find(stbl, b"stts")?)?;
    let offsets = match find(stbl, b"ctts") {
        Some(ctts) => {
            let (covered, offsets) = runs(ctts)?;
            (covered >= count).then_some(Some(offsets))?
        }
        None => None,
    };
    let mut sync = match find(stbl, b"stss") {
        Some(stss) => {
            let entries = be_u32(stss, 4)? as usize;
            let numbers = stss.get(8..entries.checked_mul(4)?.checked_add(8)?)?;
            let numbers = numbers
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&n| u64::from(u32::from_be_bytes(n)));
            // Sample numbers are 1-based and ascending.
            let mut previous = 0;
            for n in numbers.clone() {
                if n <= previous || n > count {
                    return None;
                }
                previous = n;
            }
            (previous > 0).then_some(Some(numbers.peekable()))?
        }
        None => None,
    };
    let offsets = offsets.into_iter().flatten().chain(std::iter::repeat(0));
    let mut decode = 0_i64;
    Some(
        durations
            .zip(offsets)
            .zip(1_u64..)
            .map(move |((duration, offset), number)| {
                let sample = TableSample {
                    decode,
                    composition: decode + i64::from(offset as i32),
                    duration: i64::from(duration),
                    sync: sync
                        .as_mut()
                        .is_none_or(|s| s.next_if_eq(&number).is_some()),
                };
                decode += i64::from(duration);
                sample
            }),
    )
}

/// Decode and presentation time of a video sample, in Media Foundation's
/// 100 ns units from the first frame shown (as [`video_range`]'s start).
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SampleTime {
    pub decode: i64,
    pub presentation: i64,
    /// A sync sample (keyframe).
    pub sync: bool,
}

/// The samples of the first video track in decode order. `None` for
/// fragmented movies, edit lists that are not a plain offset
/// ([`media_start`]) and inconsistent tables.
#[cfg(any(windows, test))]
pub(crate) fn video_samples(moov: &[u8]) -> Option<impl Iterator<Item = SampleTime> + '_> {
    if find(moov, b"mvex").is_some() {
        return None;
    }
    let track = video_track(moov)?;
    let mdia = find(track, b"mdia")?;
    let scale = find(mdia, b"mdhd")
        .and_then(mvhd_timescale)
        .filter(|&s| s > 0)?;
    let start = media_start(track)?;
    let ticks =
        move |t: i64| (i128::from(t - start) * 10_000_000).div_euclid(i128::from(scale)) as i64;
    let samples = sample_table(find_path(mdia, &[b"minf", b"stbl"])?)?;
    Some(samples.map(move |s| SampleTime {
        decode: ticks(s.decode),
        presentation: ticks(s.composition),
        sync: s.sync,
    }))
}

/// Media Foundation's MPEG-4 sink writes no edit lists, so a video track with
/// B-frames (decode times ahead of presentation times) shows its first frame
/// late by the reorder delay. Adds the edit other muxers write — start
/// presentation at the earliest composition time — to the first video track
/// of `path`, whose `moov` must be the last box. Returns whether the file
/// changed (`false`: no reordering, or the track has an edit list already).
#[cfg(any(windows, test))]
pub(crate) fn add_reorder_edit(path: &Path) -> std::io::Result<bool> {
    edit_moov(path, with_reorder_edit)
}

/// Makes the sound of `path` start `lead` (100 ns units) into its first audio
/// track, whose packets begin before the picture: an edit, as above.
#[cfg(windows)]
pub(crate) fn add_sound_edit(path: &Path, lead: i64) -> std::io::Result<bool> {
    edit_moov(path, |moov| with_sound_edit(moov, lead))
}

/// How many descriptions the pictures of a movie have.
#[cfg(any(target_vendor = "apple", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Descriptions {
    One,
    /// Several that only differed in whether there is an alpha channel: one now.
    Merged,
    /// Several that differ in something else, or that cannot be put together:
    /// left as they are.
    Differ,
}

/// Apple's ProRes 4444 encoder leaves the alpha channel out of a frame that is
/// opaque everywhere and then describes it as 24 bits deep instead of 32. A
/// movie with both kinds of frames gets two descriptions, and Premiere and
/// After Effects do not open those ("media offline"). Each frame says itself
/// whether it has alpha, so the description with alpha is right for all of
/// them. The frames stay as they are; the `moov` of `path` must be the last box.
#[cfg(any(target_vendor = "apple", test))]
pub(crate) fn one_description(path: &Path) -> std::io::Result<Descriptions> {
    let found = std::cell::Cell::new(Descriptions::One);
    edit_moov(path, |moov| {
        let (state, moov) = with_one_description(moov)?;
        found.set(state);
        moov
    })?;
    Ok(found.get())
}

#[cfg(any(target_vendor = "apple", test))]
fn with_one_description(moov: &[u8]) -> Option<(Descriptions, Option<Vec<u8>>)> {
    const TABLES: [&[u8; 4]; 4] = [b"trak", b"mdia", b"minf", b"stbl"];
    let tables = find_path(video_track(moov)?, &TABLES[1..])?;
    let stsd = find(tables, b"stsd")?;
    if be_u32(stsd, 4)? < 2 {
        return None;
    }
    let merge = || {
        let one = deepest_of(stsd)?;
        // Runs of chunks: the first one, how many samples each has, the
        // description.
        let mut runs = find(tables, b"stsc")?.to_vec();
        for run in runs.get_mut(8..)?.as_chunks_mut::<12>().0 {
            run[8..].copy_from_slice(&1_u32.to_be_bytes());
        }
        let to = |name| [&TABLES[..], &[name]].concat();
        let moov = replaced(moov, &to(b"stsd"), &one)?;
        replaced(&moov, &to(b"stsc"), &runs)
    };
    Some(match merge() {
        Some(moov) => (Descriptions::Merged, Some(moov)),
        None => (Descriptions::Differ, None),
    })
}

/// A table of descriptions with only the deepest one; `None` where they differ
/// in anything but how deep they are.
#[cfg(any(target_vendor = "apple", test))]
fn deepest_of(stsd: &[u8]) -> Option<Vec<u8>> {
    const DEPTH: std::ops::Range<usize> = 82..84;
    let mut rest = stsd.get(8..)?;
    let mut entries = Vec::new();
    for _ in 0..be_u32(stsd, 4)? {
        let (entry, after) = rest.split_at_checked(be_u32(rest, 0)? as usize)?;
        entries.push((entry.get(DEPTH)?, entry));
        rest = after;
    }
    let all_but_depth = |e: &[u8]| [&e[..DEPTH.start], &e[DEPTH.end..]].concat();
    let (_, deepest) = *entries.iter().max_by_key(|e| e.0)?;
    let same = |e: &(&[u8], &[u8])| all_but_depth(e.1) == all_but_depth(deepest);
    let one = [&stsd[..4], &1_u32.to_be_bytes(), deepest].concat();
    entries.iter().all(same).then_some(one)
}

/// `body` with the box at `path` (in the video track) replaced. `None` where
/// putting it together again would change something else.
#[cfg(any(target_vendor = "apple", test))]
fn replaced(body: &[u8], path: &[&[u8; 4]], new: &[u8]) -> Option<Vec<u8>> {
    let (name, inner) = path.split_first()?;
    let mut out = Vec::with_capacity(body.len());
    let (mut seen, mut done) = (0, false);
    for (kind, child) in children(body) {
        seen += child.len() + 8;
        let here = !done && kind == **name && (kind != *b"trak" || is_video(child));
        done |= here;
        if !here {
            out.extend(boxed(&kind, child));
        } else if inner.is_empty() {
            out.extend(boxed(&kind, new));
        } else {
            out.extend(boxed(&kind, &replaced(child, inner, new)?));
        }
    }
    (done && seen == body.len()).then_some(out)
}

/// Replaces the movie box of `path` by what `change` makes of it.
#[cfg(any(windows, target_vendor = "apple", test))]
fn edit_moov(path: &Path, change: impl Fn(&[u8]) -> Option<Vec<u8>>) -> std::io::Result<bool> {
    use std::io::Write;
    let invalid = |what: &str| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{}: {what}", path.display()),
        )
    };
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?;
    let len = file.metadata()?.len();
    let (offset, size, moov) = locate_moov(&mut file).ok_or_else(|| invalid("no movie box"))?;
    if moov.len() as u64 + 8 != size {
        return Err(invalid("movie box too large or with a 64-bit size"));
    }
    let Some(patched) = change(&moov) else {
        return Ok(false);
    };
    if offset + size != len {
        return Err(invalid("the movie box is not the last box"));
    }
    file.set_len(offset)?;
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(&boxed(b"moov", &patched))?;
    Ok(true)
}

/// The `moov` body with an edit list in the first video track that starts at
/// its earliest composition time, if that is after 0 and the track has no
/// edit list. Every box on the way must use a 32-bit size.
#[cfg(any(windows, test))]
fn with_reorder_edit(moov: &[u8]) -> Option<Vec<u8>> {
    let mdia = find(video_track(moov)?, b"mdia")?;
    let (first, duration) = sample_table(find_path(mdia, &[b"minf", b"stbl"])?)?
        .fold((i64::MAX, 0_i64), |(first, duration), s| {
            (first.min(s.composition), duration + s.duration)
        });
    if first == i64::MAX {
        return None;
    }
    with_edit(moov, is_video, first, duration)
}

#[cfg(any(windows, test))]
fn with_sound_edit(moov: &[u8], lead: i64) -> Option<Vec<u8>> {
    let mut tracks = children(moov).filter(|(kind, body)| kind == b"trak" && is_sound(body));
    let mdia = find(tracks.next()?.1, b"mdia")?;
    let scale = find(mdia, b"mdhd").and_then(mvhd_timescale)?;
    let duration: i64 = sample_table(find_path(mdia, &[b"minf", b"stbl"])?)?
        .map(|s| s.duration)
        .sum();
    let first = (i128::from(lead) * i128::from(scale) + 5_000_000) / 10_000_000;
    let first = i64::try_from(first).ok()?;
    with_edit(moov, is_sound, first, duration - first)
}

/// The `moov` body with an edit in the first track that `is` one: `duration` of
/// its time from `first` on.
#[cfg(any(windows, test))]
fn with_edit(
    moov: &[u8],
    is: impl Fn(&[u8]) -> bool,
    first: i64,
    duration: i64,
) -> Option<Vec<u8>> {
    let movie_scale = u128::from(find(moov, b"mvhd").and_then(mvhd_timescale)?);
    let (_, track) = children(moov).find(|(kind, body)| kind == b"trak" && is(body))?;
    if first <= 0 || find(track, b"edts").is_some() {
        return None;
    }
    let media_scale = find_path(track, &[b"mdia", b"mdhd"])
        .and_then(mvhd_timescale)
        .filter(|&s| s > 0)?;
    let segment = u128::try_from(duration).ok()? * movie_scale / u128::from(media_scale);
    let mut elst = Vec::with_capacity(28);
    match (u32::try_from(segment), i32::try_from(first)) {
        (Ok(segment), Ok(first)) => {
            elst.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
            elst.extend_from_slice(&segment.to_be_bytes());
            elst.extend_from_slice(&first.to_be_bytes());
        }
        _ => {
            elst.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 1]);
            elst.extend_from_slice(&u64::try_from(segment).ok()?.to_be_bytes());
            elst.extend_from_slice(&first.to_be_bytes());
        }
    }
    elst.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    let edts = boxed(b"edts", &boxed(b"elst", &elst));
    // Re-box every child; the length checks reject 64-bit / to-the-end sizes
    // and trailing bytes, which re-boxing would change.
    let mut out = Vec::with_capacity(moov.len() + edts.len());
    let mut patched = false;
    for (kind, body) in children(moov) {
        if !patched && &kind == b"trak" && is(body) {
            patched = true;
            let mut trak = Vec::with_capacity(body.len() + edts.len());
            for (kind, child) in children(body) {
                trak.extend(boxed(&kind, child));
                if &kind == b"tkhd" {
                    trak.extend_from_slice(&edts);
                }
            }
            if trak.len() != body.len() + edts.len() {
                return None;
            }
            out.extend(boxed(b"trak", &trak));
        } else {
            out.extend(boxed(&kind, body));
        }
    }
    (out.len() == moov.len() + edts.len()).then_some(out)
}

/// A box with a 32-bit size.
#[cfg(any(windows, target_vendor = "apple", test))]
fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fn elst_trim(trak: &[u8], movie_timescale: u32, sample_rate: u32) -> Option<AudioTrim> {
    let media_timescale = find_path(trak, &[b"mdia", b"mdhd"]).and_then(mvhd_timescale)?;
    let (_, duration, media_time) = first_edit(trak)?;
    let to_frames = |value: u64, timescale: u32| {
        (u128::from(value) * u128::from(sample_rate) / u128::from(timescale.max(1))) as u64
    };
    Some(AudioTrim {
        priming: to_frames(media_time, media_timescale),
        valid: (duration > 0).then(|| to_frames(duration, movie_timescale)),
        delay: 0,
    })
}

/// iTunes gapless info: `" 00000000 PRIMING PADDING SAMPLECOUNT ..."` (hex).
fn itunsmpb(moov: &[u8]) -> Option<AudioTrim> {
    let meta = find_path(moov, &[b"udta", b"meta"])?;
    // `meta` is a full box: skip version and flags.
    let ilst = find(meta.get(4..)?, b"ilst")?;
    for (kind, item) in children(ilst) {
        if &kind != b"----" {
            continue;
        }
        let name = find(item, b"name").and_then(|n| n.get(4..));
        if name != Some(b"iTunSMPB".as_slice()) {
            continue;
        }
        // data: version/flags (4), locale (4), then the text.
        let text = find(item, b"data").and_then(|d| d.get(8..))?;
        let text = std::str::from_utf8(text).ok()?;
        let fields: Vec<u64> = text
            .split_whitespace()
            .filter_map(|f| u64::from_str_radix(f, 16).ok())
            .collect();
        let priming = *fields.get(1)?;
        let valid = fields.get(3).copied().filter(|&n| n > 0);
        return Some(AudioTrim {
            priming,
            valid,
            delay: 0,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The size comes from the header, without a decoder.
    #[test]
    fn a_movies_picture_size_is_in_its_header() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for (file, size) in [
            ("h264-192x128.mp4", Some([192, 128])),
            ("hevc-192x128.mp4", Some([192, 128])),
            ("generate_mf.py", None),
        ] {
            assert_eq!(picture_size(&fixtures.join(file)), size, "{file}");
        }
    }

    #[test]
    fn orientation_uses_video_matrix_in_both_track_header_versions() {
        let mut hdlr = [0u8; 24];
        hdlr[8..12].copy_from_slice(b"vide");
        let media = boxed(b"mdia", &boxed(b"hdlr", &hdlr));
        for (version, offset) in [(0, 40), (1, 52)] {
            let mut header = vec![0; offset];
            header[0] = version;
            for n in [0i32, -65536, 0, 65536, 0, 0, 0, 192 << 16, 1 << 30] {
                header.extend(n.to_be_bytes());
            }
            let movie = |h: &[u8]| {
                [
                    sound_trak(None, 48000),
                    boxed(b"trak", &[boxed(b"tkhd", h), media.clone()].concat()),
                ]
                .concat()
            };
            assert_eq!(
                orientation(&movie(&header)),
                crate::Orientation::matrix([0, -1, 1, 0])
            );
            assert_eq!(orientation(&movie(&header[..offset + 20])), None);
            header[offset + 8] = 1;
            assert_eq!(orientation(&movie(&header)), None);
        }
    }

    #[test]
    fn audio_tracks_skip_unrelated_video_even_across_small_reads() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("audio.mov");
        let video = boxed(b"trak", &boxed(b"hvcC", &[42; 2048]));
        let sound = sound_trak(None, 48000);
        let original = boxed(b"moov", &[video.clone(), sound].concat());
        std::fs::write(&file, &original).unwrap();
        let mut reader = AudioTracks::open(std::fs::File::open(&file).unwrap()).unwrap();
        let mut bytes = vec![0; original.len()];
        for part in bytes.chunks_mut(7) {
            reader.read_exact(part).unwrap();
        }
        assert_eq!(&bytes[12..16], b"free");
        assert_eq!(&bytes[8 + video.len()..], &original[8 + video.len()..]);
        reader.seek(SeekFrom::Start(13)).unwrap();
        let mut tail = [0; 3];
        reader.read_exact(&mut tail).unwrap();
        assert_eq!(&tail, b"ree");
        assert_eq!(std::fs::read(&file).unwrap(), original);
    }

    /// All fragments count, whatever the header has, and the first picture's wait for the
    /// sound's encoder (1024 samples) is not in the rate.
    #[test]
    fn fragments_are_added_up() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let of = |file: &str| {
            let path = fixtures.join(file);
            fragments(&path, &read_moov(&path).unwrap())
        };
        for file in ["fragmented.mp4", "pieces.mp4"] {
            let found = of(file).unwrap();
            assert_eq!(found.samples, 40, "{file}");
            assert!(
                (found.rate() - 25.0).abs() < 1e-6,
                "{file}: {}",
                found.rate()
            );
            assert_eq!(found.wait(1000), 21, "{file}");
        }
        assert_eq!(of("late-sound.mp4"), None);
    }

    /// A box that says it goes beyond the end of the file, and beyond what a number holds, ends
    /// the search: what was found before it counts.
    #[test]
    fn a_broken_movie_in_fragments_comes_to_an_end() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let whole = std::fs::read(fixtures.join("fragmented.mp4")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.mp4");
        let endless = [
            &1_u32.to_be_bytes()[..],
            b"free",
            &(u64::MAX - 4).to_be_bytes(),
        ]
        .concat();
        let cut = |n: usize| whole[..whole.len() - n].to_vec();
        for (what, bytes) in [
            ("an endless box", [&whole[..], &endless].concat()),
            (
                "a box that says it has no size",
                [&whole[..], &[0, 0, 0, 2], b"free"].concat(),
            ),
            ("a recording that broke off", cut(1000)),
        ] {
            std::fs::write(&path, bytes).unwrap();
            let found = fragments(&path, &read_moov(&path).unwrap());
            assert_eq!(found.map(|f| f.samples), Some(40), "{what}");
        }
        // The same box before the fragments: nothing is found, and that at once.
        let at = whole.windows(4).position(|w| w == b"moof").unwrap() - 4;
        let bytes = [&whole[..at], &endless, &whole[at..]].concat();
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(fragments(&path, &read_moov(&path).unwrap()), None);
    }

    /// A movie in fragments has as many `trex` as tracks for the audio demuxer.
    #[test]
    fn hidden_tracks_are_not_extended_either() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let file = std::fs::File::open(fixtures.join("fragmented.mp4")).unwrap();
        let mut bytes = Vec::new();
        AudioTracks::open(file)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        let moov = find(&bytes, b"moov").unwrap();
        let count = |body: &[u8], kind| children(body).filter(|(k, _)| k == kind).count();
        assert_eq!(count(moov, b"trak"), 1);
        assert_eq!(count(find(moov, b"mvex").unwrap(), b"trex"), 1);
    }

    fn mvhd(timescale: u32) -> Vec<u8> {
        let mut body = vec![0_u8; 100];
        body[12..16].copy_from_slice(&timescale.to_be_bytes());
        boxed(b"mvhd", &body)
    }

    fn sound_trak(edit: Option<(u32, i32)>, media_timescale: u32) -> Vec<u8> {
        let mut hdlr = vec![0_u8; 24];
        hdlr[8..12].copy_from_slice(b"soun");
        let mut mdhd = vec![0_u8; 24];
        mdhd[12..16].copy_from_slice(&media_timescale.to_be_bytes());
        let mdia = boxed(
            b"mdia",
            &[boxed(b"mdhd", &mdhd), boxed(b"hdlr", &hdlr)].concat(),
        );
        let mut body = Vec::new();
        if let Some((duration, media_time)) = edit {
            let mut elst = vec![0, 0, 0, 0];
            elst.extend_from_slice(&2_u32.to_be_bytes());
            // An empty edit first, then the real one.
            elst.extend_from_slice(&100_u32.to_be_bytes());
            elst.extend_from_slice(&(-1_i32).to_be_bytes());
            elst.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
            elst.extend_from_slice(&duration.to_be_bytes());
            elst.extend_from_slice(&media_time.to_be_bytes());
            elst.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
            body.extend(boxed(b"edts", &boxed(b"elst", &elst)));
        }
        body.extend(mdia);
        boxed(b"trak", &body)
    }

    /// A movie as Apple's ProRes 4444 encoder writes it: each run of chunks
    /// with its own description, `(chunk, samples, description)`.
    fn described(entries: &[&[u8]], runs: &[[u32; 3]]) -> Vec<u8> {
        let table = |count: usize, rest: Vec<u8>| {
            [&[0; 4][..], &(count as u32).to_be_bytes(), &rest].concat()
        };
        let runs_of: Vec<u8> = runs
            .as_flattened()
            .iter()
            .flat_map(|n| n.to_be_bytes())
            .collect();
        let sizes: Vec<u8> = [0, 2, 700, 900_u32]
            .iter()
            .flat_map(|n| n.to_be_bytes())
            .collect();
        let stbl = [
            boxed(b"stsd", &table(entries.len(), entries.concat())),
            boxed(b"stsc", &table(runs.len(), runs_of)),
            boxed(b"stsz", &[&[0; 4][..], &sizes].concat()),
            boxed(
                b"stco",
                &table(
                    2,
                    [16_u32, 716].iter().flat_map(|n| n.to_be_bytes()).collect(),
                ),
            ),
        ];
        let mut hdlr = [0; 24];
        hdlr[8..12].copy_from_slice(b"vide");
        let media = [
            boxed(b"hdlr", &hdlr),
            boxed(b"minf", &boxed(b"stbl", &stbl.concat())),
        ];
        let video = boxed(b"trak", &boxed(b"mdia", &media.concat()));
        let moov = [mvhd(600), sound_trak(None, 48_000), video].concat();
        let picture: Vec<u8> = (0..1600_u32).map(|i| (i * 7) as u8).collect();
        [
            boxed(b"wide", &[]),
            boxed(b"mdat", &picture),
            boxed(b"moov", &moov),
        ]
        .concat()
    }

    fn entry(depth: u16, width: u16) -> Vec<u8> {
        let mut e = vec![0; 118];
        e[..8].copy_from_slice(b"\0\0\0\x76ap4h");
        e[32..34].copy_from_slice(&width.to_be_bytes());
        e[82..84].copy_from_slice(&depth.to_be_bytes());
        e
    }

    #[test]
    fn opaque_frames_and_others_share_one_description() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mov");
        let (opaque, clear, wide) = (entry(24, 1920), entry(32, 1920), entry(32, 1280));
        let mixed = described(&[&opaque, &clear], &[[1, 1, 1], [2, 1, 2]]);
        std::fs::write(&path, &mixed).unwrap();
        assert_eq!(one_description(&path).unwrap(), Descriptions::Merged);
        // As if it had been written so: the pictures, their places and the
        // other tracks too.
        let wanted = described(&[&clear], &[[1, 1, 1], [2, 1, 1]]);
        assert_eq!(std::fs::read(&path).unwrap(), wanted);
        assert_eq!(one_description(&path).unwrap(), Descriptions::One);
        // Not without a word where the pictures are different.
        let sizes = described(&[&opaque, &wide], &[[1, 1, 1], [2, 1, 2]]);
        std::fs::write(&path, &sizes).unwrap();
        assert_eq!(one_description(&path).unwrap(), Descriptions::Differ);
        assert_eq!(std::fs::read(&path).unwrap(), sizes);
        let mut cut = mixed.clone();
        let entries = cut.windows(4).position(|w| w == b"ap4h").unwrap();
        cut[entries - 1] = 0xff;
        std::fs::write(&path, &cut).unwrap();
        assert_eq!(one_description(&path).unwrap(), Descriptions::Differ);
    }

    #[test]
    fn edit_list_priming() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mov");
        // Movie timescale 600, audio media timescale 48 kHz: 2112 priming
        // samples, 1 s of valid audio.
        let moov = boxed(
            b"moov",
            &[mvhd(600), sound_trak(Some((600, 2112)), 48_000)].concat(),
        );
        let file = [
            boxed(b"ftyp", b"qt  \0\0\0\0"),
            boxed(b"mdat", &[0; 32]),
            moov,
        ]
        .concat();
        std::fs::write(&path, file).unwrap();
        assert_eq!(
            audio_trim(&path, 48_000),
            Some(AudioTrim {
                priming: 2112,
                valid: Some(48_000),
                delay: 0
            })
        );
    }

    #[test]
    fn itunes_gapless_info() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.m4a");
        let text = b" 00000000 00000840 000003C0 000000000000BB80 00000000";
        let mut data = vec![0_u8; 8];
        data.extend_from_slice(text);
        let mut name = vec![0_u8; 4];
        name.extend_from_slice(b"iTunSMPB");
        let item = boxed(
            b"----",
            &[
                boxed(b"mean", b"\0\0\0\0com.apple.iTunes"),
                boxed(b"name", &name),
                boxed(b"data", &data),
            ]
            .concat(),
        );
        let mut meta = vec![0_u8; 4];
        meta.extend(boxed(b"ilst", &item));
        let udta = boxed(b"udta", &boxed(b"meta", &meta));
        let moov = boxed(
            b"moov",
            &[mvhd(48_000), sound_trak(None, 48_000), udta].concat(),
        );
        std::fs::write(&path, [boxed(b"ftyp", b"M4A \0\0\0\0"), moov].concat()).unwrap();
        assert_eq!(
            audio_trim(&path, 48_000),
            Some(AudioTrim {
                priming: 0x840,
                valid: Some(0xBB80),
                delay: 0
            })
        );
    }

    #[test]
    fn no_signal_or_garbage() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain.mp4");
        let moov = boxed(b"moov", &[mvhd(1000), sound_trak(None, 44_100)].concat());
        std::fs::write(&plain, moov).unwrap();
        assert_eq!(audio_trim(&plain, 44_100), None);
        let junk = dir.path().join("junk.mp4");
        std::fs::write(&junk, [0xFF_u8; 64]).unwrap();
        assert_eq!(audio_trim(&junk, 44_100), None);
    }

    fn full(version: u8, body: &[u8]) -> Vec<u8> {
        [&[version, 0, 0, 0], body].concat()
    }

    fn table(kind: &[u8; 4], entries: &[(u32, u32)]) -> Vec<u8> {
        let mut body = (entries.len() as u32).to_be_bytes().to_vec();
        for (count, value) in entries {
            body.extend_from_slice(&count.to_be_bytes());
            body.extend_from_slice(&value.to_be_bytes());
        }
        boxed(kind, &full(0, &body))
    }

    /// Six frames at 25 fps, B-frame order (presentation 0 3 1 2 | 4 5), one
    /// frame of reorder delay, keyframes at samples 1 and 5.
    fn video_trak(edits: &[(u32, i32)], ctts: bool, stss: Option<&[u32]>) -> Vec<u8> {
        let mut hdlr = vec![0_u8; 24];
        hdlr[8..12].copy_from_slice(b"vide");
        let mut mdhd = vec![0_u8; 24];
        mdhd[12..16].copy_from_slice(&25_u32.to_be_bytes());
        let mut stbl = table(b"stts", &[(6, 1)]);
        if ctts {
            stbl.extend(table(b"ctts", &[(1, 1), (1, 3), (2, 0), (2, 1)]));
        }
        if let Some(numbers) = stss {
            let mut body = (numbers.len() as u32).to_be_bytes().to_vec();
            numbers
                .iter()
                .for_each(|n| body.extend_from_slice(&n.to_be_bytes()));
            stbl.extend(boxed(b"stss", &full(0, &body)));
        }
        let minf = boxed(b"minf", &boxed(b"stbl", &stbl));
        let mdia = [boxed(b"mdhd", &mdhd), boxed(b"hdlr", &hdlr), minf].concat();
        let mut trak = boxed(b"tkhd", &[0; 84]);
        if !edits.is_empty() {
            let mut elst = (edits.len() as u32).to_be_bytes().to_vec();
            for (duration, media_time) in edits {
                elst.extend_from_slice(&duration.to_be_bytes());
                elst.extend_from_slice(&media_time.to_be_bytes());
                elst.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
            }
            trak.extend(boxed(b"edts", &boxed(b"elst", &full(0, &elst))));
        }
        trak.extend(boxed(b"mdia", &mdia));
        boxed(b"trak", &trak)
    }

    fn moov(traks: &[Vec<u8>]) -> Vec<u8> {
        [mvhd(1000), traks.concat()].concat()
    }

    const FRAME: i64 = 400_000; // 100 ns units at 25 fps.

    #[test]
    fn video_sample_times_follow_ctts_and_edit() {
        // An empty edit (MF reports it as the video start) and a media edit
        // that skips the one frame of reorder delay.
        let body = moov(&[
            sound_trak(None, 48_000),
            video_trak(&[(200, -1), (240, 1)], true, Some(&[1, 5])),
        ]);
        let samples: Vec<_> = video_samples(&body).unwrap().collect();
        let frames: Vec<_> = samples.iter().map(|s| s.presentation / FRAME).collect();
        assert_eq!(frames, [0, 3, 1, 2, 4, 5]);
        assert!(samples.iter().all(|s| s.presentation % FRAME == 0));
        let decode: Vec<_> = samples.iter().map(|s| s.decode / FRAME).collect();
        assert_eq!(decode, [-1, 0, 1, 2, 3, 4]);
        let sync: Vec<_> = samples.iter().map(|s| s.sync).collect();
        assert_eq!(sync, [true, false, false, false, true, false]);

        // No stss: every sample is a sync sample; no ctts / elst: in order.
        let body = moov(&[video_trak(&[], false, None)]);
        let samples: Vec<_> = video_samples(&body).unwrap().collect();
        assert!(samples.iter().all(|s| s.sync && s.decode == s.presentation));
        assert_eq!(samples[5].presentation, 5 * FRAME);
    }

    #[test]
    fn unclear_sample_tables_have_no_times() {
        let none = |trak: Vec<u8>| video_samples(&moov(&[trak])).is_none();
        // Two pieces of media, a retimed edit, out-of-range and empty stss.
        assert!(none(video_trak(&[(80, 1), (80, 4)], true, None)));
        let mut retimed = video_trak(&[(240, 1)], true, None);
        // elst: type, version/flags, count, then duration, media time, rate.
        let rate = retimed.windows(4).position(|w| w == b"elst").unwrap() + 20;
        retimed[rate..rate + 4].copy_from_slice(&0x0002_0000_u32.to_be_bytes());
        assert!(none(retimed));
        assert!(none(video_trak(&[], true, Some(&[1, 7]))));
        assert!(none(video_trak(&[], true, Some(&[5, 1]))));
        assert!(none(video_trak(&[], true, Some(&[]))));
        // ctts shorter than stts.
        let mut short = moov(&[video_trak(&[], true, None)]);
        let at = short.windows(4).position(|w| w == b"ctts").unwrap() + 8;
        short[at..at + 4].copy_from_slice(&1_u32.to_be_bytes());
        assert!(video_samples(&short).is_none());
        // Fragmented movie.
        let fragmented = [moov(&[video_trak(&[], false, None)]), boxed(b"mvex", &[])].concat();
        assert!(video_samples(&fragmented).is_none());
    }

    #[test]
    fn h264_sps_depth_and_chroma() {
        let read = |file: &str| {
            let body = read_moov(
                &Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures")
                    .join(file),
            )
            .unwrap();
            avc_layout(&body)
        };
        assert_eq!(read("h264-192x128.mp4"), Some((1, 8)));
        assert_eq!(read("h264-422-10.mp4"), Some((2, 10)));
        assert_eq!(h264_sps(&[0x67, 110, 0, 51, 0xa6, 0xc0]), Some((1, 10)));
        // chroma_format_idc 3 adds a bit before the two depth fields.
        assert_eq!(h264_sps(&[0x67, 244, 0, 51, 0x90, 0xd8]), Some((3, 10)));
        assert_eq!(h264_sps(&[0x67, 244, 0, 51, 0x92, 0xd8]), Some((3, 10)));
        assert_eq!(h264_sps(&[0x67, 122, 0, 51, 0xb6]), None);
        assert_eq!(h264_sps(&[0x67, 122, 0, 51, 0xb7, 0x00]), None);
        assert_eq!(h264_sps(&[0x68, 122, 0, 51, 0xb6, 0xc0]), None);
    }

    #[test]
    fn raw_codec_checks_the_video_entry_not_the_file_name() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/h264-192x128.mp4");
        let mut body = read_moov(&path).unwrap();
        let stsd = find_path(
            video_track(&body).unwrap(),
            &[b"mdia", b"minf", b"stbl", b"stsd"],
        )
        .unwrap();
        let at = stsd.as_ptr() as usize - body.as_ptr() as usize + 12;
        assert_eq!(raw_codec(&body), None);
        body[at..at + 4].copy_from_slice(b"aprn");
        assert_eq!(raw_codec(&body), Some("Apple ProRes RAW"));
        body[at..at + 4].copy_from_slice(b"aprh");
        assert_eq!(raw_codec(&body), Some("Apple ProRes RAW HQ"));
    }

    #[test]
    fn fixture_keyframes() {
        // 48 frames at 29.97 fps, GOP 12, two B-frames, video starting 0.5 s
        // into the movie (tests/fixtures/generate_mf.py).
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/h264-192x128.mp4");
        let body = read_moov(&path).unwrap();
        let frame = |t: i64| (t * 30_000 + 1001 * 5_000_000).div_euclid(1001 * 10_000_000);
        let samples: Vec<_> = video_samples(&body).unwrap().collect();
        let sync: Vec<_> = samples
            .iter()
            .filter(|s| s.sync)
            .map(|s| frame(s.presentation))
            .collect();
        assert_eq!(sync, [0, 12, 24, 36]);
        let mut frames: Vec<_> = samples.iter().map(|s| frame(s.presentation)).collect();
        frames.sort_unstable();
        assert_eq!(frames, (0..48).collect::<Vec<_>>());
        assert!(samples.iter().all(|s| s.decode <= s.presentation));
    }

    #[test]
    fn a_sound_edit_starts_where_the_picture_does() {
        // Four packets of 1024 frames, the first one 16 ms before the picture.
        let mut sound = sound_trak(None, 48_000)[8..].to_vec();
        let mdia = find(&sound, b"mdia").unwrap();
        let stbl = boxed(b"stbl", &table(b"stts", &[(4, 1024)]));
        let mdia = [mdia, &boxed(b"minf", &stbl)].concat();
        let tkhd = boxed(b"tkhd", &[0; 84]);
        sound = boxed(b"trak", &[tkhd, boxed(b"mdia", &mdia)].concat());
        let video = video_trak(&[], false, None);
        let body = moov(&[video.clone(), sound]);
        let edited = with_sound_edit(&body, 160_000).unwrap();
        let (_, track) = children(&edited)
            .find(|(kind, body)| kind == b"trak" && is_sound(body))
            .unwrap();
        assert_eq!(first_edit(track).map(|e| e.2), Some(768));
        let trim = elst_trim(track, 1000, 48_000).unwrap();
        assert_eq!(trim.priming, 768);
        assert!(trim.valid.unwrap().abs_diff(4096 - 768) <= 48);
        assert_eq!(find(&edited, b"trak"), Some(&video[8..]));
        assert_eq!(with_sound_edit(&body, 0), None);
        assert_eq!(with_sound_edit(&edited, 160_000), None);
    }

    #[test]
    fn reorder_edit_starts_at_the_first_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        let sound = sound_trak(None, 48_000);
        let file = |video: Vec<u8>| {
            [
                boxed(b"ftyp", b"mp42\0\0\0\0"),
                boxed(b"mdat", &[0; 16]),
                boxed(b"moov", &moov(&[sound.clone(), video])),
            ]
            .concat()
        };
        let original = file(video_trak(&[], true, Some(&[1, 5])));
        std::fs::write(&path, &original).unwrap();
        assert!(add_reorder_edit(&path).unwrap());
        let body = read_moov(&path).unwrap();
        let video = video_track(&body).unwrap();
        let elst = find_path(video, &[b"edts", b"elst"]).unwrap();
        // 6 frames = 240 ms in the 1 kHz movie timescale, from media time 1.
        assert_eq!(
            elst,
            full(0, &[0, 0, 0, 1, 0, 0, 0, 240, 0, 0, 0, 1, 0, 1, 0, 0]).as_slice()
        );
        let frames: Vec<_> = video_samples(&body)
            .unwrap()
            .map(|s| s.presentation / FRAME)
            .collect();
        assert_eq!(frames, [0, 3, 1, 2, 4, 5]);
        // Everything else is kept.
        let len = std::fs::metadata(&path).unwrap().len() as usize;
        assert_eq!(len, original.len() + 8 + 8 + 4 + 4 + 12);
        assert_eq!(std::fs::read(&path).unwrap()[..40], original[..40]);
        assert_eq!(find(&body, b"trak"), Some(&sound[8..]));
        // Already edited, or nothing to reorder: unchanged.
        assert!(!add_reorder_edit(&path).unwrap());
        std::fs::write(&path, file(video_trak(&[], false, None))).unwrap();
        assert!(!add_reorder_edit(&path).unwrap());
        // The movie box must be last to grow in place.
        let mut trailing = original.clone();
        trailing.extend(boxed(b"free", &[]));
        std::fs::write(&path, &trailing).unwrap();
        assert!(add_reorder_edit(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), trailing);
    }

    /// AE 26's `ALFA` labels (bytes copied from its ProRes 4444 renders of
    /// comps with black and white backgrounds), and a label of zeros.
    #[test]
    fn adobe_alpha_labels() {
        let moov = |alfa: &[u8]| boxed(b"udta", &boxed(b"ALFA", alfa));
        let black = [1, 1, 0, 0, 0, 1, 0, 0, 0, 1];
        let white = [1, 1, 0, 0, 0, 1, 0xff, 0xff, 0xff, 1];
        assert_eq!(
            adobe_alpha(&moov(&black)),
            Some((crate::AlphaMode::Premultiplied, [0; 3]))
        );
        assert_eq!(
            adobe_alpha(&moov(&white)),
            Some((crate::AlphaMode::Premultiplied, [255; 3]))
        );
        assert_eq!(
            adobe_alpha(&moov(&[1, 1, 0, 0, 0, 0, 0, 0, 0, 0])),
            Some((crate::AlphaMode::Straight, [0; 3]))
        );
        assert_eq!(adobe_alpha(&boxed(b"udta", &[])), None);
    }
}
