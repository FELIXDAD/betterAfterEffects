//! A movie with some of its frames replaced. The others are copied as they
//! are, without being decoded: for movies whose every frame stands alone
//! (ProRes, Animation), which are what BAE renders for other applications.

use std::fs::File;
use std::io::{self, BufWriter, Read as _, Seek as _, SeekFrom, Write as _};
use std::ops::Range;
use std::path::Path;

use crate::quicktime::{atom, chunk_offsets, data_header, file_type, put32, sat32};
use crate::{MediaError, mp4};

/// Writes to `output` the movie `old`, with its frames `changed` (ascending)
/// from the movie `new`, which has just those. `Ok(false)`, and no file, when
/// the two do not fit together: not the same size, codec, rate or color, or
/// frames that need others.
pub fn splice(
    old: &Path,
    new: &Path,
    changed: &[usize],
    output: &Path,
) -> Result<bool, MediaError> {
    let read = |path: &Path| -> Result<(File, Option<Vec<u8>>), MediaError> {
        let file = File::open(path).map_err(|e| MediaError::io(path, e))?;
        Ok((file, mp4::read_moov(path)))
    };
    let ((mut old_file, old_moov), (mut new_file, new_moov)) = (read(old)?, read(new)?);
    let (Some(old_moov), Some(new_moov)) = (old_moov, new_moov) else {
        return Ok(false);
    };
    let Some(plan) = plan(&old_moov, &new_moov, changed) else {
        return Ok(false);
    };
    let written = write(&mut old_file, &mut new_file, &old_moov, &plan, output);
    if let Err(e) = written {
        let _ = std::fs::remove_file(output);
        return Err(MediaError::write(output, e));
    }
    Ok(true)
}

/// Bytes of one of the two files.
struct Piece {
    new: bool,
    bytes: Range<u64>,
}

struct Plan {
    /// What `mdat` consists of, in order.
    pieces: Vec<Piece>,
    /// The sizes of the frames.
    sizes: Vec<u32>,
    /// Of the other tracks, in the order they come: how many chunks each has.
    /// (Theirs follow the frames.)
    others: Vec<usize>,
}

fn plan(old: &[u8], new: &[u8], changed: &[usize]) -> Option<Plan> {
    let (a, b) = (video(old)?, video(new)?);
    let of = |trak, name| mp4::find_path(trak, &[b"mdia", b"minf", b"stbl", name]);
    let scale = |trak| mp4::find_path(trak, &[b"mdia", b"mdhd"]).and_then(mp4::mvhd_timescale);
    // Each frame as long as the next, in both.
    let step = |trak| {
        let stts = of(trak, b"stts")?;
        (mp4::be_u32(stts, 4)? == 1).then(|| mp4::be_u32(stts, 12))?
    };
    let alone = |trak| of(trak, b"ctts").is_none() && of(trak, b"stss").is_none_or(all_of_them);
    let same = describes(of(a, b"stsd")?, of(b, b"stsd")?)
        && scale(a)? == scale(b)?
        && step(a)? == step(b)?
        && alone(a)
        && alone(b);
    let (kept, fresh) = (samples(a)?, samples(b)?);
    let ascending = changed.windows(2).all(|w| w[0] < w[1]);
    let inside = changed.last().is_none_or(|last| *last < kept.len());
    if !same || !ascending || !inside || fresh.len() != changed.len() {
        return None;
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let mut sizes = Vec::with_capacity(kept.len());
    let mut fresh = changed.iter().zip(fresh).peekable();
    for (i, own) in kept.into_iter().enumerate() {
        let other = fresh.next_if(|(at, _)| **at == i);
        let (new, bytes) = match other {
            Some((_, bytes)) => (true, bytes),
            None => (false, own),
        };
        sizes.push(u32::try_from(bytes.end - bytes.start).ok()?);
        join(&mut pieces, Piece { new, bytes });
    }
    let mut others = Vec::new();
    for (_, trak) in mp4::children(old).filter(|(k, t)| k == b"trak" && !mp4::is_video(t)) {
        let chunks = chunks(trak)?;
        others.push(chunks.len());
        pieces.extend(chunks.into_iter().map(|bytes| Piece { new: false, bytes }));
    }
    Some(Plan {
        pieces,
        sizes,
        others,
    })
}

/// Whether the description of the kept frames is right for the new ones too.
/// ProRes 4444 frames that are opaque everywhere come without the alpha
/// channel, described as less deep: each frame says so itself.
fn describes(kept: &[u8], fresh: &[u8]) -> bool {
    // After the table's own eight bytes: the entry's codec, and its depth.
    const CODEC: Range<usize> = 12..16;
    const DEPTH: Range<usize> = 90..92;
    if kept == fresh {
        return true;
    }
    let rest = |b: &[u8]| Some([b.get(..DEPTH.start)?, b.get(DEPTH.end..)?].concat());
    let own_alpha = matches!(kept.get(CODEC), Some(b"ap4h" | b"ap4x"));
    let one = mp4::be_u32(kept, 4) == Some(1);
    own_alpha
        && one
        && rest(kept).is_some_and(|r| Some(r) == rest(fresh))
        && kept.get(DEPTH) > fresh.get(DEPTH)
}

/// Pieces that follow each other in a file are one read.
fn join(pieces: &mut Vec<Piece>, next: Piece) {
    match pieces.last_mut() {
        Some(last) if last.new == next.new && last.bytes.end == next.bytes.start => {
            last.bytes.end = next.bytes.end;
        }
        _ => pieces.push(next),
    }
}

/// The only video track.
fn video(moov: &[u8]) -> Option<&[u8]> {
    let mut all = mp4::children(moov).filter(|(k, t)| k == b"trak" && mp4::is_video(t));
    let (_, track) = all.next()?;
    all.next().is_none().then_some(track)
}

/// A table of sync samples that has all of them.
fn all_of_them(stss: &[u8]) -> bool {
    let entries = stss.get(8..).unwrap_or_default().as_chunks::<4>().0;
    let mut numbers = entries.iter().map(|n| u32::from_be_bytes(*n));
    numbers.by_ref().zip(1..).all(|(n, i)| n == i)
}

/// Where each chunk of a track is, and the samples in it.
fn table(trak: &[u8]) -> Option<Vec<(u64, Vec<u32>)>> {
    let stbl = mp4::find_path(trak, &[b"mdia", b"minf", b"stbl"])?;
    let word = |b: &[u8], i: usize| mp4::be_u32(b, 4 * i);
    let offsets: Vec<u64> = match (mp4::find(stbl, b"stco"), mp4::find(stbl, b"co64")) {
        (Some(b), _) => (0..word(b, 1)? as usize)
            .map(|i| word(b, 2 + i).map(u64::from))
            .collect::<Option<_>>()?,
        (None, Some(b)) => (0..word(b, 1)? as usize)
            .map(|i| mp4::be_u64(b, 8 + 8 * i))
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let stsc = mp4::find(stbl, b"stsc")?;
    let runs: Vec<(usize, usize)> = (0..word(stsc, 1)? as usize)
        .map(|i| {
            Some((
                word(stsc, 2 + 3 * i)? as usize,
                word(stsc, 3 + 3 * i)? as usize,
            ))
        })
        .collect::<Option<_>>()?;
    let stsz = mp4::find(stbl, b"stsz")?;
    let (fixed, count) = (word(stsz, 1)?, word(stsz, 2)? as usize);
    let mut out = Vec::with_capacity(offsets.len());
    let (mut at, mut run) = (0, 0);
    for (i, offset) in offsets.into_iter().enumerate() {
        while runs.get(run + 1).is_some_and(|r| r.0 <= i + 1) {
            run += 1;
        }
        let end = (at + runs.get(run)?.1).min(count);
        let size = |s: usize| {
            if fixed > 0 {
                Some(fixed)
            } else {
                word(stsz, 3 + s)
            }
        };
        out.push((offset, (at..end).map(size).collect::<Option<_>>()?));
        at = end;
    }
    (at == count).then_some(out)
}

fn samples(trak: &[u8]) -> Option<Vec<Range<u64>>> {
    let mut out = Vec::new();
    for (mut at, sizes) in table(trak)? {
        for size in sizes {
            out.push(at..at + u64::from(size));
            at += u64::from(size);
        }
    }
    Some(out)
}

fn chunks(trak: &[u8]) -> Option<Vec<Range<u64>>> {
    let all = table(trak)?.into_iter();
    let long = |sizes: Vec<u32>| sizes.into_iter().map(u64::from).sum::<u64>();
    Some(all.map(|(at, sizes)| at..at + long(sizes)).collect())
}

fn write(
    old: &mut File,
    new: &mut File,
    moov: &[u8],
    plan: &Plan,
    output: &Path,
) -> io::Result<()> {
    let mut out = BufWriter::with_capacity(1 << 20, File::create(output)?);
    let mut head = Vec::new();
    file_type(&mut head);
    let long = |p: &Piece| p.bytes.end - p.bytes.start;
    data_header(&mut head, plan.pieces.iter().map(long).sum());
    out.write_all(&head)?;
    for p in &plan.pieces {
        let file = if p.new { &mut *new } else { &mut *old };
        file.seek(SeekFrom::Start(p.bytes.start))?;
        if io::copy(&mut file.take(long(p)), &mut out)? != long(p) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    let mut at = head.len() as u64;
    let mut next = |size: u64| {
        at += size;
        at - size
    };
    let frames: Vec<u64> = plan.sizes.iter().map(|s| next(u64::from(*s))).collect();
    let others = &plan.pieces[plan.pieces.len() - plan.others.iter().sum::<usize>()..];
    let mut others = others.iter().map(|p| next(long(p)));
    let mut tracks: Vec<Vec<u64>> = Vec::new();
    for n in &plan.others {
        tracks.push(others.by_ref().take(*n).collect());
    }
    let mut tracks = tracks.into_iter();
    let mut movie = Vec::new();
    atom(&mut movie, b"moov", |m| {
        for (kind, body) in mp4::children(moov) {
            atom(m, &kind, |b| match &kind {
                b"trak" if mp4::is_video(body) => {
                    tables(body, b, &frames, Some(&plan.sizes));
                }
                b"trak" => tables(body, b, &tracks.next().unwrap_or_default(), None),
                _ => b.extend_from_slice(body),
            });
        }
    });
    out.write_all(&movie)?;
    out.into_inner()?.sync_data()
}

/// A track with other places of its chunks. `sizes`: of its samples, each a
/// chunk of its own.
fn tables(body: &[u8], out: &mut Vec<u8>, places: &[u64], sizes: Option<&[u32]>) {
    for (kind, inner) in mp4::children(body) {
        match &kind {
            b"mdia" | b"minf" | b"stbl" => {
                atom(out, &kind, |b| tables(inner, b, places, sizes));
            }
            b"stco" | b"co64" => chunk_offsets(out, places.iter().copied()),
            b"stsc" if sizes.is_some() => atom(out, b"stsc", |b| {
                for v in [0, 1, 1, 1, 1] {
                    put32(b, v);
                }
            }),
            b"stsz" if let Some(sizes) = sizes => atom(out, b"stsz", |b| {
                for v in [0, 0, sat32(sizes.len() as u64)] {
                    put32(b, v);
                }
                for size in sizes {
                    put32(b, *size);
                }
            }),
            _ => atom(out, &kind, |b| b.extend_from_slice(inner)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::AudioEncodeSettings;
    use crate::mov_animation::{AnimationFormat, AnimationSource};
    use crate::{
        AlphaMode, AudioBuffer, CpuFrame, EncodeSettings, EncoderFormat as _, FrameRate,
        FrameRequest, MediaSource as _, PixelFormat, VideoCodec,
    };

    fn movie(path: &Path, reds: &[u8], size: (u32, u32), sound: bool) {
        let mut settings = EncodeSettings::new(
            path,
            VideoCodec::Animation,
            size.0,
            size.1,
            FrameRate::FPS_25,
        )
        .with_alpha(AlphaMode::Straight);
        settings.audio = sound.then(|| AudioEncodeSettings {
            codec: "pcm_s24le".into(),
            ..AudioEncodeSettings::aac_stereo()
        });
        let mut encoder = AnimationFormat.create(&settings).unwrap();
        for (i, red) in reds.iter().enumerate() {
            if sound {
                let samples = vec![i as f32 / 100.0; 2 * 1920];
                let audio = AudioBuffer {
                    sample_rate: 48_000,
                    channels: 2,
                    samples,
                };
                encoder.push_audio(&audio).unwrap();
            }
            // (Runs of other lengths: frames of other sizes.)
            let pixels = (0..size.0 * size.1).flat_map(|p| {
                let on = p % (2 + i as u32) == 0;
                [*red, if on { 200 } else { 0 }, 0, 128]
            });
            let frame = CpuFrame {
                width: size.0,
                height: size.1,
                format: PixelFormat::Rgba8,
                alpha: AlphaMode::Straight,
                color: crate::ColorInfo::srgb(),
                pixel_aspect: crate::PixelAspect::SQUARE,
                data: pixels.collect(),
            };
            encoder.push_frame(&frame).unwrap();
        }
        encoder.finish().unwrap();
    }

    fn reds(path: &Path) -> Vec<u8> {
        let mut source = AnimationSource::open(path).unwrap();
        let video = source.info().video.clone().unwrap();
        (0..video.frame_count.unwrap() as i64)
            .map(|f| source.decode_cpu(&FrameRequest::new(f)).unwrap().data[0])
            .collect()
    }

    #[test]
    fn frames_are_replaced_and_the_rest_copied() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        movie(&at("old.mov"), &[10, 20, 30, 40, 50, 60], (16, 8), true);
        movie(&at("new.mov"), &[222, 111], (16, 8), false);
        assert!(splice(&at("old.mov"), &at("new.mov"), &[1, 4], &at("out.mov")).unwrap());
        assert_eq!(reds(&at("out.mov")), [10, 222, 30, 40, 111, 60]);
        // The sound is where it was.
        let sound = |name: &str| {
            let mut file = crate::FileAudio::open(&at(name)).unwrap();
            crate::AudioSource::read(&mut file, 0, 6 * 1920).unwrap()
        };
        assert_eq!(sound("out.mov").samples, sound("old.mov").samples);
        // Once more, over the result.
        movie(&at("third.mov"), &[7], (16, 8), false);
        assert!(splice(&at("out.mov"), &at("third.mov"), &[5], &at("last.mov")).unwrap());
        assert_eq!(reds(&at("last.mov")), [10, 222, 30, 40, 111, 7]);
    }

    #[test]
    fn opaque_frames_fit_into_a_movie_with_alpha() {
        let table = |codec: &[u8; 4], depth: u8, width: u8| {
            let mut t = vec![0; 126];
            (t[7], t[11], t[41], t[91]) = (1, 118, width, depth);
            t[12..16].copy_from_slice(codec);
            t
        };
        let clear = table(b"ap4h", 32, 128);
        assert!(describes(&clear, &clear));
        assert!(describes(&clear, &table(b"ap4h", 24, 128)));
        // The other way round nothing says that there is alpha.
        assert!(!describes(&table(b"ap4h", 24, 128), &clear));
        assert!(!describes(&clear, &table(b"ap4h", 24, 64)));
        // How deep they are says how to read these.
        let animation = table(b"rle ", 32, 128);
        assert!(!describes(&animation, &table(b"rle ", 24, 128)));
    }

    #[test]
    fn movies_that_do_not_fit_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        movie(&at("old.mov"), &[10, 20, 30], (16, 8), false);
        movie(&at("wide.mov"), &[1], (24, 8), false);
        movie(&at("new.mov"), &[1], (16, 8), false);
        let out = at("out.mov");
        let fits = |new: &str, frames: &[usize]| splice(&at("old.mov"), &at(new), frames, &out);
        assert!(!fits("wide.mov", &[1]).unwrap());
        assert!(!fits("new.mov", &[1, 2]).unwrap());
        assert!(!fits("new.mov", &[3]).unwrap());
        std::fs::write(at("cut.mov"), &std::fs::read(at("new.mov")).unwrap()[..60]).unwrap();
        assert!(!fits("cut.mov", &[1]).unwrap());
        assert!(!out.exists());
        assert!(fits("missing.mov", &[1]).is_err());
    }
}
