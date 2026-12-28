//! GIF, still and animated, as After Effects 26.2 imports it (measured on 2026-12-27 with
//! some 80 files; `docs/spec/ae/project-comp-layers.md`, AE-PRJ-058).
//!
//! All pictures of one file are shown equally long, whatever their own times are: at a
//! hundred divided by the mean of the times, in whole hundredths of a second. The item is
//! as long as the times together, and its last picture stays for what is left of that.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;

use weezl::{BitOrder, LzwStatus, decode::Decoder};

use crate::source::check_index;
use crate::still::check_dimensions;
use crate::{
    AlphaMode, ColorInfo, CpuFrame, FrameRate, FrameRequest, MediaError, MediaFormat, MediaInfo,
    MediaKind, MediaSource, PixelAspect, PixelFormat, SampleType, VideoInfo,
};

#[derive(Debug, Default, Clone, Copy)]
pub struct GifFormat;

impl MediaFormat for GifFormat {
    fn id(&self) -> &str {
        "gif"
    }

    fn extensions(&self) -> &[&str] {
        &["gif"]
    }

    fn sniff(&self, header: &[u8]) -> bool {
        header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a")
    }

    fn is_image(&self) -> bool {
        false
    }

    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let bytes = std::fs::read(path).map_err(|e| MediaError::io(path, e))?;
        let file = Pictures::read(&bytes)
            .ok_or_else(|| MediaError::decode(path, "no picture in this GIF"))?;
        check_dimensions(path, file.width.into(), file.height.into())?;
        let moves = file.list.len() > 1;
        let (hundredths, frames) = shown(file.list.iter().map(|p| p.delay));
        let video = VideoInfo {
            width: file.width,
            height: file.height,
            pixel_aspect: PixelAspect::SQUARE,
            frame_rate: moves.then(|| FrameRate::new(100, hundredths)),
            frame_count: moves.then_some(frames),
            bit_depth: 8,
            sample_type: SampleType::UInt,
            color: ColorInfo::default(),
            // (After Effects says so of every GIF.)
            alpha: AlphaMode::Straight,
            alpha_unlabeled: false,
            matte: [0; 3],
            codec: "gif".into(),
        };
        let kind = match moves {
            true => MediaKind::Movie,
            false => MediaKind::Still,
        };
        Ok(Box::new(Gif {
            info: MediaInfo {
                path: path.to_owned(),
                kind,
                format: "gif".into(),
                video: Some(video),
                audio: Vec::new(),
                timecode: None,
                sequence: None,
            },
            canvas: Canvas::new(&file),
            kept: BTreeMap::new(),
            file,
            bytes,
        }))
    }
}

/// How long each picture is shown, in hundredths of a second, and how many of these the
/// item has. After Effects adds the times up as seconds: what that lacks to a whole number
/// is lost, and 50 pictures of 0.05 s play at 25 a second and not at 20.
fn shown(delays: impl ExactSizeIterator<Item = u16>) -> (u32, u64) {
    let count = delays.len() as u64;
    let seconds = delays.fold(0.0, |sum, delay| sum + f64::from(delay) * 0.01);
    let all = (seconds * 100.0) as u64;
    match all / count {
        // Files without times.
        0 => (33, count),
        each => (each as u32, all / each),
    }
}

#[derive(Debug, Default)]
struct Picture {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    /// Its colours in the file, three bytes each.
    palette: Range<usize>,
    transparent: Option<u8>,
    interlaced: bool,
    /// What becomes of it before the next one: 2: its place is cleared, 3: what was there
    /// before is there again.
    disposal: u8,
    delay: u16,
    /// Bits of the smallest code, and where the blocks of codes begin.
    code_size: u8,
    data: usize,
}

/// What the file says of its pictures.
#[derive(Debug)]
struct Pictures {
    width: u32,
    height: u32,
    list: Vec<Picture>,
}

/// Skips the blocks at `at`; where they end.
fn after_blocks(bytes: &[u8], mut at: usize) -> usize {
    while let Some(&length @ 1..) = bytes.get(at) {
        at += 1 + usize::from(length);
    }
    at + 1
}

fn number(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

/// The palette of `flags` at `at`, and what follows it.
fn palette(flags: u8, at: usize) -> (Range<usize>, usize) {
    match flags & 0x80 {
        0 => (0..0, at),
        _ => {
            let end = at + (3 << ((flags & 7) + 1));
            (at..end, end)
        }
    }
}

impl Pictures {
    /// `None`: no picture. One of a file that breaks off keeps the pictures it has.
    fn read(bytes: &[u8]) -> Option<Self> {
        let (width, height) = (number(bytes, 6)?, number(bytes, 8)?);
        let (shared, mut at) = palette(*bytes.get(10)?, 13);
        let mut list = Vec::new();
        let mut next = Picture::default();
        loop {
            match bytes.get(at) {
                // About the picture that follows.
                Some(0x21) if bytes.get(at + 1) == Some(&0xf9) => {
                    let Some(about) = bytes.get(at + 3..at + 7) else {
                        break;
                    };
                    next.disposal = about[0] >> 2 & 7;
                    next.delay = u16::from_le_bytes([about[1], about[2]]);
                    next.transparent = (about[0] & 1 == 1).then_some(about[3]);
                    at = after_blocks(bytes, at + 2);
                }
                Some(0x21) => at = after_blocks(bytes, at + 2),
                Some(0x2c) => {
                    let Some(about) = bytes.get(at + 1..at + 10) else {
                        break;
                    };
                    let side = |i: usize| usize::from(u16::from_le_bytes([about[i], about[i + 1]]));
                    let (own, codes) = palette(about[8], at + 10);
                    let Some(&code_size) = bytes.get(codes) else {
                        break;
                    };
                    list.push(Picture {
                        x: side(0),
                        y: side(2),
                        width: side(4),
                        height: side(6),
                        palette: if own.is_empty() { shared.clone() } else { own },
                        interlaced: about[8] & 0x40 != 0,
                        code_size,
                        data: codes + 1,
                        ..std::mem::take(&mut next)
                    });
                    at = after_blocks(bytes, codes + 1);
                }
                // Some programs leave zeros between the parts.
                Some(0) => at += 1,
                _ => break,
            }
        }
        let first = list.first()?;
        let size = |of: u16, own: usize| if of == 0 { own as u32 } else { of.into() };
        Some(Self {
            width: size(width, first.width),
            height: size(height, first.height),
            list,
        })
    }
}

impl Picture {
    /// Its pixels as numbers of colours, row by row as they are in the file: as many as
    /// the codes give, at most all.
    fn pixels(&self, bytes: &[u8]) -> Vec<u8> {
        // (No picture larger than the largest item: a header is not to ask for memory.)
        if self.width * self.height > 1 << 28 {
            return Vec::new();
        }
        let mut codes = Vec::new();
        let mut at = self.data;
        while let Some(&length @ 1..) = bytes.get(at) {
            let end = (at + 1 + usize::from(length)).min(bytes.len());
            codes.extend_from_slice(&bytes[at + 1..end]);
            at = end;
        }
        let mut pixels = vec![0; self.width * self.height];
        let (mut read, mut made) = (0, 0);
        if (1..=8).contains(&self.code_size) {
            let mut decoder = Decoder::new(BitOrder::Lsb, self.code_size);
            while made < pixels.len() {
                let step = decoder.decode_bytes(&codes[read..], &mut pixels[made..]);
                read += step.consumed_in;
                made += step.consumed_out;
                if !matches!(step.status, Ok(LzwStatus::Ok)) {
                    break;
                }
            }
        }
        pixels.truncate(made);
        pixels
    }

    /// The rows in the order they are in the file.
    fn rows(&self) -> Vec<usize> {
        match self.interlaced {
            false => (0..self.height).collect(),
            true => [(0, 8), (4, 8), (2, 4), (1, 2)]
                .into_iter()
                .flat_map(|(from, step)| (from..self.height).step_by(step))
                .collect(),
        }
    }
}

/// What has been drawn, up to a picture.
#[derive(Clone, Debug)]
struct Canvas {
    width: usize,
    /// Straight RGBA; zeros where nothing was drawn.
    pixels: Vec<[u8; 4]>,
    /// How many pictures were drawn.
    drawn: usize,
    /// What was there before the last one, if that is to come back.
    before: Option<Vec<[u8; 4]>>,
}

impl Canvas {
    fn new(file: &Pictures) -> Self {
        let width = file.width as usize;
        Self {
            width,
            pixels: vec![[0; 4]; width * file.height as usize],
            drawn: 0,
            before: None,
        }
    }

    /// Draws the next of `list`.
    fn draw(&mut self, list: &[Picture], bytes: &[u8]) {
        let height = self.pixels.len() / self.width;
        if let Some(last) = self.drawn.checked_sub(1).map(|i| &list[i]) {
            if let Some(before) = self.before.take() {
                self.pixels = before;
            } else if last.disposal == 2 {
                let across = last.x.min(self.width)..(last.x + last.width).min(self.width);
                for y in last.y..(last.y + last.height).min(height) {
                    let row = &mut self.pixels[y * self.width..][..self.width];
                    row[across.clone()].fill([0; 4]);
                }
            }
        }
        let picture = &list[self.drawn];
        self.drawn += 1;
        if picture.disposal == 3 {
            self.before = Some(self.pixels.clone());
        }
        let colors = bytes.get(picture.palette.clone()).unwrap_or_default();
        let colors = colors.as_chunks::<3>().0;
        let pixels = picture.pixels(bytes);
        let rows = pixels.chunks(picture.width.max(1));
        for (y, row) in picture.rows().into_iter().zip(rows) {
            let y = y + picture.y;
            if y >= height || picture.x >= self.width {
                continue;
            }
            let to = &mut self.pixels[y * self.width + picture.x..(y + 1) * self.width];
            for (to, &color) in to.iter_mut().zip(row) {
                if picture.transparent != Some(color) {
                    let [r, g, b] = colors.get(usize::from(color)).copied().unwrap_or_default();
                    *to = [r, g, b, 255];
                }
            }
        }
    }
}

/// Between two canvases that are kept, for a picture that is asked for out of turn.
const KEEP_EVERY: usize = 16;
/// The most they take together, in bytes.
const KEEP_AT_MOST: usize = 64 << 20;

struct Gif {
    info: MediaInfo,
    bytes: Vec<u8>,
    file: Pictures,
    canvas: Canvas,
    /// By how many pictures were drawn.
    kept: BTreeMap<usize, Canvas>,
}

impl Gif {
    /// Draws up to picture `index`, from the nearest place before it.
    fn up_to(&mut self, index: usize) {
        let list = &self.file.list;
        let kept = self.kept.range(..=index + 1).next_back();
        let kept_drawn = kept.map_or(0, |(drawn, _)| *drawn);
        if self.canvas.drawn > index + 1 || self.canvas.drawn < kept_drawn {
            self.canvas = match kept {
                Some((_, canvas)) => canvas.clone(),
                None => Canvas::new(&self.file),
            };
        }
        while self.canvas.drawn <= index {
            self.canvas.draw(list, &self.bytes);
            let drawn = self.canvas.drawn;
            let size = self.canvas.pixels.len() * 4;
            if drawn.is_multiple_of(KEEP_EVERY)
                && (self.kept.len() + 1) * size <= KEEP_AT_MOST
                && !self.kept.contains_key(&drawn)
            {
                self.kept.insert(drawn, self.canvas.clone());
            }
        }
    }
}

impl MediaSource for Gif {
    fn info(&self) -> &MediaInfo {
        &self.info
    }

    fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
        if self.info.kind == MediaKind::Movie {
            check_index(&self.info, request.index)?;
        }
        let last = self.file.list.len() - 1;
        let index = usize::try_from(request.index).map_or(0, |i| i.min(last));
        self.up_to(index);
        // Until a picture with a transparent colour comes, black is where nothing is.
        let see_through = self.file.list[..=index]
            .iter()
            .any(|p| p.transparent.is_some());
        let mut data = self.canvas.pixels.as_flattened().to_vec();
        if !see_through {
            data.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        }
        let video = self.info.video.as_ref().expect("made with one");
        Ok(CpuFrame {
            width: video.width,
            height: video.height,
            format: PixelFormat::Rgba8,
            data,
            alpha: video.alpha,
            color: video.color.clone(),
            pixel_aspect: video.pixel_aspect,
        })
    }
}

#[cfg(test)]
mod tests;
