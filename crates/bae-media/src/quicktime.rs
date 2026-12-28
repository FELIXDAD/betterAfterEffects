//! QuickTime movie headers, sample tables and sound tracks shared by movie writers.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::movie_file::renamed;
use crate::pcm::Pcm;
use crate::time::{Timecode, timecode_base};
use crate::{
    AlphaMode, AudioBuffer, CpuFrame, EncodeOutput, EncodeSettings, Encoder, EncoderFormat,
    FrameRate, MediaError, PixelFormat, VideoCodec, mp4,
};

pub(crate) fn file_type(header: &mut Vec<u8>) {
    atom(header, b"ftyp", |b| {
        b.extend_from_slice(b"qt  ");
        put32(b, 0x0000_0200);
        b.extend_from_slice(b"qt  ");
    });
}

/// Reserve sixteen bytes in both cases, so crossing 4 GiB never moves samples.
pub(crate) fn data_header(header: &mut Vec<u8>, bytes: u64) {
    if let Ok(size) = u32::try_from(bytes + 8) {
        atom(header, b"wide", |_| {});
        put32(header, size);
        header.extend_from_slice(b"mdat");
    } else {
        put32(header, 1);
        header.extend_from_slice(b"mdat");
        header.extend_from_slice(&(bytes + 16).to_be_bytes());
    }
}

pub(crate) fn media_info(d: &mut Vec<u8>, video: bool, table: impl FnOnce(&mut Vec<u8>)) {
    if video {
        handler(d, b"mhlr", b"vide", "VideoHandler");
    } else {
        handler(d, b"mhlr", b"soun", "SoundHandler");
    }
    atom(d, b"minf", |i| {
        if video {
            atom(i, b"vmhd", |b| {
                put32(b, 1);
                put16(b, 0x40);
                for _ in 0..3 {
                    put16(b, 0x8000);
                }
            });
        } else {
            atom(i, b"smhd", |b| b.extend_from_slice(&[0; 8]));
        }
        handler(i, b"dhlr", b"alis", "DataHandler");
        data_info(i);
        atom(i, b"stbl", table);
    });
}

pub(crate) struct SoundTrack {
    pub(crate) rate: u32,
    pub(crate) channels: u16,
    pub(crate) pcm: Pcm,
    /// `(offset, sample frames)` of each chunk.
    pub(crate) chunks: Vec<(u64, u32)>,
}

impl SoundTrack {
    pub(crate) fn encode(&self, audio: &AudioBuffer) -> Result<(Vec<u8>, u32), MediaError> {
        if audio.sample_rate != self.rate
            || audio.channels != self.channels
            || !audio
                .samples
                .len()
                .is_multiple_of(usize::from(self.channels.max(1)))
        {
            return Err(MediaError::Unsupported(
                "audio buffer does not match the movie".into(),
            ));
        }
        let frames = u32::try_from(audio.frames())
            .map_err(|_| MediaError::Unsupported("audio buffer too long".into()))?;
        let mut bytes = Vec::new();
        self.pcm.write(&audio.samples, &mut bytes);
        Ok((bytes, frames))
    }

    fn bytes_per_frame(&self) -> u32 {
        u32::from(self.pcm.bytes()) * u32::from(self.channels)
    }

    pub(crate) fn frames(&self) -> u64 {
        self.chunks.iter().map(|&(_, n)| u64::from(n)).sum()
    }
}

/// The timecode track of a movie: one sample, the number of its first frame.
pub(crate) struct TimecodeTrack {
    pub start: Timecode,
    pub rate: FrameRate,
    /// Where the sample is in the file.
    pub at: u64,
}

impl TimecodeTrack {
    /// The sample.
    pub fn sample(&self) -> [u8; 4] {
        u32::try_from(self.start.to_frame_number(self.rate))
            .unwrap_or(0)
            .to_be_bytes()
    }

    /// The `trak`, `duration` in the movie's (and this track's) `timescale`,
    /// of which a frame takes `delta`.
    pub fn track(
        &self,
        m: &mut Vec<u8>,
        id: u32,
        (timescale, delta): (u32, u32),
        duration: u64,
        now: u32,
    ) {
        atom(m, b"trak", |t| {
            track_header(t, id, duration, now, false, 0.0, 0.0);
            atom(t, b"mdia", |d| {
                media_header(d, timescale, duration, now);
                handler(d, b"mhlr", b"tmcd", "TimeCodeHandler");
                atom(d, b"minf", |i| {
                    atom(i, b"gmhd", |g| {
                        atom(g, b"gmin", |b| {
                            put32(b, 0);
                            put16(b, 0x40);
                            for _ in 0..3 {
                                put16(b, 0x8000);
                            }
                            put32(b, 0);
                        });
                        // How players would draw it: 12 pt System, black on
                        // white.
                        atom(g, b"tmcd", |b| {
                            atom(b, b"tcmi", |c| {
                                put32(c, 0);
                                put32(c, 0);
                                put16(c, 12);
                                put16(c, 0);
                                c.extend_from_slice(&[0; 6]);
                                c.extend_from_slice(&[0xFF; 6]);
                                c.push(6);
                                c.extend_from_slice(b"System");
                            });
                        });
                    });
                    handler(i, b"dhlr", b"alis", "DataHandler");
                    data_info(i);
                    atom(i, b"stbl", |b| {
                        atom(b, b"stsd", |d| {
                            put32(d, 0);
                            put32(d, 1);
                            atom(d, b"tmcd", |e| {
                                e.extend_from_slice(&[0; 6]);
                                put16(e, 1);
                                put32(e, 0);
                                put32(e, u32::from(self.start.drop_frame));
                                put32(e, timescale);
                                put32(e, delta);
                                e.push(timecode_base(self.rate) as u8);
                                e.push(0);
                            });
                        });
                        for (kind, values) in [
                            (b"stts", &[1, 1, sat32(duration)][..]),
                            (b"stsc", &[1, 1, 1, 1]),
                            (b"stsz", &[4, 1]),
                        ] {
                            atom(b, kind, |d| {
                                put32(d, 0);
                                values.iter().for_each(|v| put32(d, *v));
                            });
                        }
                        chunk_offsets(b, std::iter::once(self.at));
                    });
                });
            });
        });
    }
}

pub(crate) fn sound_track(m: &mut Vec<u8>, sound: &SoundTrack, duration: u64, now: u32) {
    let frames = sound.frames();
    atom(m, b"trak", |t| {
        track_header(t, 2, duration, now, true, 0.0, 0.0);
        atom(t, b"mdia", |d| {
            media_header(d, sound.rate, frames, now);
            media_info(d, false, |b| {
                atom(b, b"stsd", |d| {
                    put32(d, 0);
                    put32(d, 1);
                    lpcm_entry(d, sound);
                });
                atom(b, b"stts", |d| {
                    put32(d, 0);
                    put32(d, u32::from(frames > 0));
                    if frames > 0 {
                        put32(d, sat32(frames));
                        put32(d, 1);
                    }
                });
                // Runs of chunks with the same frame count.
                let mut runs: Vec<(u32, u32)> = Vec::new();
                for (i, &(_, n)) in sound.chunks.iter().enumerate() {
                    if runs.last().is_none_or(|&(_, last)| last != n) {
                        runs.push((i as u32 + 1, n));
                    }
                }
                atom(b, b"stsc", |d| {
                    put32(d, 0);
                    put32(d, runs.len() as u32);
                    for &(first, n) in &runs {
                        put32(d, first);
                        put32(d, n);
                        put32(d, 1);
                    }
                });
                atom(b, b"stsz", |d| {
                    put32(d, 0);
                    put32(d, sound.bytes_per_frame());
                    put32(d, sat32(frames));
                });
                chunk_offsets(b, sound.chunks.iter().map(|&(at, _)| at));
            });
        });
    });
}

/// Version 2 `lpcm` sound description: packed, little-endian, signed integer
/// or float samples.
fn lpcm_entry(d: &mut Vec<u8>, sound: &SoundTrack) {
    atom(d, b"lpcm", |e| {
        e.extend_from_slice(&[0; 6]);
        put16(e, 1);
        put16(e, 2);
        put16(e, 0);
        put32(e, 0);
        put16(e, 3);
        put16(e, 16);
        put16(e, 0xFFFE);
        put16(e, 0);
        put32(e, 0x0001_0000);
        put32(e, 72);
        e.extend_from_slice(&f64::from(sound.rate).to_bits().to_be_bytes());
        put32(e, u32::from(sound.channels));
        put32(e, 0x7F00_0000);
        put32(e, u32::from(sound.pcm.bits()));
        // kAudioFormatFlagIsFloat or kAudioFormatFlagIsSignedInteger, with
        // kAudioFormatFlagIsPacked.
        put32(e, if sound.pcm.is_float() { 0x1 } else { 0x4 } | 0x8);
        put32(e, sound.bytes_per_frame());
        put32(e, 1);
        atom(e, b"chan", |c| {
            put32(c, 0);
            // kAudioChannelLayoutTag_Mono / _Stereo.
            put32(
                c,
                if sound.channels == 1 {
                    (100 << 16) | 1
                } else {
                    (101 << 16) | 2
                },
            );
            put32(c, 0);
            put32(c, 0);
        });
    });
}

pub(crate) fn track_header(
    t: &mut Vec<u8>,
    id: u32,
    duration: u64,
    now: u32,
    sound: bool,
    width: f64,
    height: f64,
) {
    atom(t, b"tkhd", |b| {
        // Enabled, in movie.
        put32(b, 0x3);
        put32(b, now);
        put32(b, now);
        put32(b, id);
        put32(b, 0);
        put32(b, sat32(duration));
        b.extend_from_slice(&[0; 8]);
        put16(b, 0);
        put16(b, 0);
        put16(b, if sound { 0x0100 } else { 0 });
        put16(b, 0);
        matrix(b);
        put32(b, (width * 65536.0).round() as u32);
        put32(b, (height * 65536.0).round() as u32);
    });
}

pub(crate) fn media_header(d: &mut Vec<u8>, timescale: u32, duration: u64, now: u32) {
    atom(d, b"mdhd", |b| {
        put32(b, 0);
        put32(b, now);
        put32(b, now);
        put32(b, timescale);
        put32(b, sat32(duration));
        // Macintosh language code 0 (English), normal quality.
        put16(b, 0);
        put16(b, 0);
    });
}

fn handler(d: &mut Vec<u8>, kind: &[u8; 4], subtype: &[u8; 4], name: &str) {
    atom(d, b"hdlr", |b| {
        put32(b, 0);
        b.extend_from_slice(kind);
        b.extend_from_slice(subtype);
        b.extend_from_slice(&[0; 12]);
        // A Pascal string.
        b.push(name.len() as u8);
        b.extend_from_slice(name.as_bytes());
    });
}

/// The samples are in this file.
fn data_info(i: &mut Vec<u8>) {
    atom(i, b"dinf", |d| {
        atom(d, b"dref", |r| {
            put32(r, 0);
            put32(r, 1);
            atom(r, b"alis", |a| put32(a, 1));
        });
    });
}

/// `stco`, or `co64` once an offset passes 4 GiB.
pub(crate) fn chunk_offsets(b: &mut Vec<u8>, offsets: impl Iterator<Item = u64> + Clone) {
    let wide = offsets.clone().any(|at| at > u64::from(u32::MAX));
    let count = offsets.clone().count();
    atom(b, if wide { b"co64" } else { b"stco" }, |d| {
        put32(d, 0);
        put32(d, sat32(count as u64));
        for at in offsets {
            if wide {
                d.extend_from_slice(&at.to_be_bytes());
            } else {
                put32(d, at as u32);
            }
        }
    });
}

pub(crate) fn matrix(b: &mut Vec<u8>) {
    for v in [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000u32] {
        put32(b, v);
    }
}

pub(crate) fn atom(out: &mut Vec<u8>, kind: &[u8; 4], body: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(kind);
    body(out);
    let size = (out.len() - start) as u32;
    out[start..start + 4].copy_from_slice(&size.to_be_bytes());
}

pub(crate) fn put16(b: &mut Vec<u8>, v: u16) {
    b.extend_from_slice(&v.to_be_bytes());
}

pub(crate) fn put32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_be_bytes());
}

pub(crate) fn sat32(v: u64) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// Seconds since 1904 (QuickTime's epoch).
pub(crate) fn mac_time() -> u32 {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    (unix + 2_082_844_800) as u32
}

/// Encode a QuickTime movie with an H.264/HEVC MP4 sink. The sink supplies
/// length-prefixed access units, decoder configuration, timing and sync tables.
/// Finalize in place so the video payload never needs copying or re-encoding.
pub fn encode(
    settings: &EncodeSettings,
    sink: &dyn EncoderFormat,
) -> Result<Box<dyn Encoder>, MediaError> {
    settings.validate()?;
    if !matches!(settings.codec, VideoCodec::H264 | VideoCodec::Hevc) {
        return Err(MediaError::Unsupported(format!(
            "QuickTime MP4 sink cannot encode {:?}",
            settings.codec
        )));
    }
    let path = &settings.path;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| MediaError::write(dir, e))?;
    let stage = tempfile::Builder::new()
        .suffix(".mp4")
        .tempfile_in(dir)
        .map_err(|e| MediaError::write(dir, e))?
        .into_temp_path();
    let mut mp4 = settings.clone();
    mp4.path = stage.to_path_buf();
    let pcm = if let Some(a) = &settings.audio
        && let Some(pcm) = Pcm::from_codec(&a.codec)
    {
        mp4.audio = None;
        let file = tempfile::tempfile_in(dir).map_err(|e| MediaError::write(dir, e))?;
        Some((
            SoundTrack {
                rate: a.sample_rate,
                channels: a.channels,
                pcm,
                chunks: vec![],
            },
            file,
        ))
    } else {
        None
    };
    let inner = sink.create(&mp4)?;
    Ok(Box::new(Movie {
        settings: EncodeSettings {
            // What the encoder took.
            constant_bit_rate: inner.settings().constant_bit_rate,
            ..settings.clone()
        },
        inner,
        stage,
        pcm,
    }))
}

struct Movie {
    settings: EncodeSettings,
    inner: Box<dyn Encoder>,
    stage: tempfile::TempPath,
    pcm: Option<(SoundTrack, File)>,
}

impl Encoder for Movie {
    fn settings(&self) -> &EncodeSettings {
        &self.settings
    }
    fn frames_written(&self) -> u64 {
        self.inner.frames_written()
    }
    fn bytes_written(&self) -> u64 {
        self.inner.bytes_written()
    }
    fn input_format(&self) -> Option<(PixelFormat, AlphaMode)> {
        self.inner.input_format()
    }
    fn push_frame(&mut self, frame: &CpuFrame) -> Result<(), MediaError> {
        self.inner
            .push_frame(frame)
            .map_err(|e| renamed(e, &self.stage, &self.settings.path))
    }
    fn push_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
        let Some((track, file)) = &mut self.pcm else {
            return self
                .inner
                .push_audio(audio)
                .map_err(|e| renamed(e, &self.stage, &self.settings.path));
        };
        let (bytes, count) = track.encode(audio)?;
        if count > 0 {
            file.write_all(&bytes)
                .map_err(|e| MediaError::write(&self.settings.path, e))?;
            track.chunks.push((0, count));
        }
        Ok(())
    }
    fn end_audio(&mut self) -> Result<(), MediaError> {
        if self.pcm.is_some() {
            Ok(())
        } else {
            self.inner.end_audio()
        }
    }
    fn finish(self: Box<Self>) -> Result<EncodeOutput, MediaError> {
        let path = self.settings.path;
        let mut out = self
            .inner
            .finish()
            .map_err(|e| renamed(e, &self.stage, &path))?;
        out.stats.bytes = mux(&self.stage, self.settings.codec, out.frames, self.pcm)
            .map_err(|e| MediaError::write(&path, e))?;
        self.stage
            .persist(&path)
            .map_err(|e| MediaError::write(&path, e.error))?;
        out.files = vec![path];
        Ok(out)
    }
    fn abort(self: Box<Self>) {
        self.inner.abort();
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "unexpected MP4 sample layout from the movie encoder",
    )
}

// The sink writes one mdat followed by moov. Keep the first sample at exactly
// the same byte offset, including when appending PCM requires a 64-bit size.
fn mux(
    path: &Path,
    codec: VideoCodec,
    frames: u64,
    mut pcm: Option<(SoundTrack, File)>,
) -> io::Result<u64> {
    let mut file = File::options().read(true).write(true).open(path)?;
    let (start, size, header) = mp4::locate_box(&mut file, b"mdat").ok_or_else(invalid)?;
    let (end, len, prefix) = mp4::locate_box(&mut file, b"moov").ok_or_else(invalid)?;
    if start + size != end || end + len != file.metadata()?.len() || len > 64 << 20 {
        return Err(invalid());
    }
    let mut source = vec![0; (len - prefix) as usize];
    file.read_exact(&mut source)?;
    file.seek(SeekFrom::Start(end))?;
    if let Some((track, sound)) = &mut pcm {
        let stride = u64::from(track.bytes_per_frame());
        let mut offset = end;
        for (at, n) in &mut track.chunks {
            *at = offset;
            offset += stride * u64::from(*n);
        }
        sound.rewind()?;
        if io::copy(sound, &mut file)? != offset - end {
            return Err(invalid());
        }
    }
    let payload = start + header;
    let bytes = file.stream_position()? - payload;
    let movie =
        movie_atom(&source, codec, frames, pcm.as_ref().map(|(t, _)| t)).ok_or_else(invalid)?;
    file.write_all(&movie)?;
    let length = file.stream_position()?;
    file.set_len(length)?;
    file.rewind()?;
    let mut head = Vec::new();
    file_type(&mut head);
    let gap = payload
        .checked_sub(head.len() as u64 + 16)
        .ok_or_else(invalid)?;
    if gap != 0 {
        if gap < 8 {
            return Err(invalid());
        }
        put32(&mut head, u32::try_from(gap).map_err(|_| invalid())?);
        head.extend_from_slice(b"free");
        file.write_all(&head)?;
        file.seek(SeekFrom::Start(payload - 16))?;
        head.clear();
    }
    data_header(&mut head, bytes);
    file.write_all(&head)?;
    file.flush()?;
    Ok(length)
}

// Preserve the sink's edit lists and complete sample tables (including ctts,
// stss, avcC/hvcC, pixel aspect and color). QuickTime uses its own media
// handlers and self-contained data references for both video and audio.
fn movie_atom(
    source: &[u8],
    codec: VideoCodec,
    frames: u64,
    pcm: Option<&SoundTrack>,
) -> Option<Vec<u8>> {
    let mut mvhd = mp4::find(source, b"mvhd")?.to_vec();
    let scale = mp4::mvhd_timescale(&mvhd)?;
    let mut tracks = Vec::new();
    let mut video = false;
    for (_, trak) in mp4::children(source).filter(|(k, _)| k == b"trak") {
        let tkhd = mp4::find(trak, b"tkhd")?;
        let mdia = mp4::find(trak, b"mdia")?;
        let mdhd = mp4::find(mdia, b"mdhd")?;
        let table = mp4::find_path(mdia, &[b"minf", b"stbl"])?;
        let entry = mp4::find(table, b"stsd")?.get(12..16)?;
        let is_video = match (entry, codec) {
            (b"avc1", VideoCodec::H264) | (b"hvc1", VideoCodec::Hevc) => {
                if video || u64::from(mp4::be_u32(mp4::find(table, b"stsz")?, 8)?) != frames {
                    return None;
                }
                video = true;
                true
            }
            (b"mp4a", _) if pcm.is_none() => false,
            _ => return None,
        };
        atom(&mut tracks, b"trak", |t| {
            atom(t, b"tkhd", |b| b.extend_from_slice(tkhd));
            if let Some(edts) = mp4::find(trak, b"edts") {
                atom(t, b"edts", |b| b.extend_from_slice(edts));
            }
            atom(t, b"mdia", |d| {
                atom(d, b"mdhd", |b| b.extend_from_slice(mdhd));
                media_info(d, is_video, |b| b.extend_from_slice(table));
            });
        });
    }
    if !video {
        return None;
    }
    if let Some(sound) = pcm {
        let duration = sound.frames() * u64::from(scale) / u64::from(sound.rate);
        if mvhd[0] == 1 {
            let movie_duration = mp4::be_u64(&mvhd, 24)?.max(duration);
            mvhd[24..32].copy_from_slice(&movie_duration.to_be_bytes());
        } else {
            let movie_duration = mp4::be_u32(&mvhd, 16)?.max(sat32(duration));
            mvhd[16..20].copy_from_slice(&movie_duration.to_be_bytes());
        }
        let last = mvhd.len() - 4;
        mvhd[last..].copy_from_slice(&3u32.to_be_bytes());
        sound_track(&mut tracks, sound, duration, mac_time());
    }
    let mut movie = Vec::new();
    atom(&mut movie, b"moov", |m| {
        atom(m, b"mvhd", |b| b.extend_from_slice(&mvhd));
        m.extend_from_slice(&tracks);
    });
    Some(movie)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_header_does_not_shift_large_movies() {
        let mut buf = Vec::new();
        data_header(&mut buf, u64::from(u32::MAX) - 8);
        assert_eq!(&buf[4..], b"wide\xff\xff\xff\xffmdat");
        buf.clear();
        data_header(&mut buf, u64::from(u32::MAX) - 7);
        assert_eq!(buf.len(), 16);
        assert_eq!(mp4::be_u32(&buf, 0), Some(1));
        assert_eq!(&buf[4..8], b"mdat");
        assert_eq!(mp4::be_u64(&buf, 8), Some(u64::from(u32::MAX) + 9));
    }

    #[test]
    fn mux_preserves_b_frames_edits_and_offsets() {
        for (name, codec) in [("h264", VideoCodec::H264), ("hevc", VideoCodec::Hevc)] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/fixtures/{name}-192x128.mp4"));
            let original = std::fs::read(path).unwrap();
            let tmp = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(tmp.path(), &original).unwrap();
            mux(tmp.path(), codec, 48, None).unwrap();
            let movie = std::fs::read(tmp.path()).unwrap();
            assert_eq!(&movie[8..12], b"qt  ");
            assert_eq!(
                mp4::find(&movie, b"mdat").unwrap(),
                mp4::find(&original, b"mdat").unwrap()
            );
            let before = mp4::find(&original, b"moov").unwrap();
            let after = mp4::find(&movie, b"moov").unwrap();
            for path in [
                &[b"trak", b"mdia", b"minf", b"stbl"][..],
                &[b"trak", b"edts"][..],
            ] {
                assert_eq!(mp4::find_path(after, path), mp4::find_path(before, path));
            }
            let hdlr = mp4::find_path(after, &[b"trak", b"mdia", b"hdlr"]).unwrap();
            assert_eq!(&hdlr[4..12], b"mhlrvide");
            assert!(movie_atom(before, codec, 47, None).is_none());
        }
    }
}
