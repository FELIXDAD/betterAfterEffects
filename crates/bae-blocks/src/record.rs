//! A block: the pixels of one tile, how it was before, and how much of it the last stroke covers.

use bae_model::{BlockName, TileFormat};

/// What is in a block. It is never changed: other pixels are another block.
#[derive(Clone, PartialEq, Eq)]
pub struct Record {
    pub format: TileFormat,
    /// The block that was painted on. (Of two who paint on the same one at the same time both
    /// strokes are to be seen: `docs/spec/photo-model.md` §5.)
    pub was: Option<BlockName>,
    /// Row by row, the channels of a pixel together, numbers with the low byte first.
    pub pixels: Vec<u8>,
    /// How much of each pixel is new, 0–255; `None`: all of all of them.
    pub cover: Option<Vec<u8>>,
}

impl std::fmt::Debug for Record {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Record")
            .field("format", &self.format)
            .field("was", &self.was)
            .field("cover", &self.cover.is_some())
            .finish_non_exhaustive()
    }
}

/// How long the bytes before the pixels are.
const HEAD: usize = 24;
const VERSION: u8 = 1;
const HAS_WAS: u8 = 1;
const HAS_COVER: u8 = 2;
/// The largest side of a tile that is believed.
const MAX_SIDE: u16 = 4096;

fn pixels_len(format: TileFormat) -> usize {
    let side = usize::from(format.side);
    side * side * usize::from(format.channels) * usize::from(format.bytes)
}

fn cover_len(format: TileFormat) -> usize {
    let side = usize::from(format.side);
    side * side
}

impl Record {
    /// `None`: there is not as much as the format says.
    pub fn new(format: TileFormat, pixels: Vec<u8>) -> Option<Self> {
        (is_known(format) && pixels.len() == pixels_len(format)).then_some(Record {
            format,
            was: None,
            pixels,
            cover: None,
        })
    }

    /// Bytes in memory.
    pub fn size(&self) -> usize {
        self.pixels.len() + self.cover.as_ref().map_or(0, Vec::len)
    }

    fn head(&self) -> [u8; HEAD] {
        let mut head = [0; HEAD];
        head[0] = VERSION;
        head[1..3].copy_from_slice(&self.format.side.to_le_bytes());
        head[3] = self.format.channels;
        head[4] = self.format.bytes;
        head[5] = if self.was.is_some() { HAS_WAS } else { 0 }
            | if self.cover.is_some() { HAS_COVER } else { 0 };
        if let Some(was) = self.was {
            head[8..].copy_from_slice(&was.0);
        }
        head
    }

    pub fn name(&self) -> BlockName {
        let mut hash = blake3::Hasher::new();
        hash.update(&self.head());
        hash.update(&self.pixels);
        if let Some(cover) = &self.cover {
            hash.update(cover);
        }
        let mut name = [0; 16];
        name.copy_from_slice(&hash.finalize().as_bytes()[..16]);
        BlockName(name)
    }

    /// As it is kept on disk.
    pub fn pack(&self) -> Vec<u8> {
        let mut out = self.head().to_vec();
        let mut add = |bytes: &[u8]| {
            let from = out.len();
            out.resize(
                from + 4 + lz4_flex::block::get_maximum_output_size(bytes.len()),
                0,
            );
            let len = lz4_flex::block::compress_into(bytes, &mut out[from + 4..]);
            // (There is room for whatever comes out.)
            let len = len.unwrap_or(0);
            out[from..from + 4].copy_from_slice(&(len as u32).to_le_bytes());
            out.truncate(from + 4 + len);
        };
        add(&sort_out(&self.pixels, self.format));
        if let Some(cover) = &self.cover {
            let format = TileFormat {
                channels: 1,
                bytes: 1,
                ..self.format
            };
            add(&sort_out(cover, format));
        }
        out
    }

    /// [`Record::pack`] the other way; `None`: it is damaged, or of a later version.
    pub fn unpack(packed: &[u8]) -> Option<Self> {
        let (head, mut rest) = packed.split_first_chunk::<HEAD>()?;
        let format = TileFormat {
            side: u16::from_le_bytes([head[1], head[2]]),
            channels: head[3],
            bytes: head[4],
        };
        let known = head[5] & !(HAS_WAS | HAS_COVER) == 0 && head[6..8] == [0; 2];
        if head[0] != VERSION || !known || !is_known(format) {
            return None;
        }
        let mut part = |len: usize| {
            let (size, more) = rest.split_first_chunk::<4>()?;
            let (part, more) = more.split_at_checked(u32::from_le_bytes(*size) as usize)?;
            rest = more;
            let out = lz4_flex::block::decompress(part, len).ok()?;
            (out.len() == len).then_some(out)
        };
        let pixels = put_back(&part(pixels_len(format))?, format);
        let cover = match head[5] & HAS_COVER {
            0 => None,
            _ => Some(put_back(
                &part(cover_len(format))?,
                TileFormat {
                    channels: 1,
                    bytes: 1,
                    ..format
                },
            )),
        };
        let was = (head[5] & HAS_WAS != 0).then(|| {
            let mut was = [0; 16];
            was.copy_from_slice(&head[8..]);
            BlockName(was)
        });
        Some(Record {
            format,
            was,
            pixels,
            cover,
        })
    }
}

fn is_known(format: TileFormat) -> bool {
    (1..=MAX_SIDE).contains(&format.side)
        && (1..=64).contains(&format.channels)
        && matches!(format.bytes, 1 | 2 | 4)
}

// ---------------------------------------------------------------- so that more of it is alike

/// A number of a channel.
trait Sample: Copy + Default {
    const BYTES: usize;
    fn read(from: &[u8]) -> Self;
    fn write(self, to: &mut [u8]);
    fn less(self, other: Self) -> Self;
    fn plus(self, other: Self) -> Self;
    /// Byte `i`, the high one first.
    fn byte(self, i: usize) -> u8;
    fn with(self, i: usize, byte: u8) -> Self;
}

macro_rules! sample {
    ($t:ty) => {
        impl Sample for $t {
            const BYTES: usize = size_of::<$t>();
            #[inline(always)]
            fn read(from: &[u8]) -> Self {
                let mut bytes = [0; size_of::<$t>()];
                bytes.copy_from_slice(from);
                <$t>::from_le_bytes(bytes)
            }
            #[inline(always)]
            fn write(self, to: &mut [u8]) {
                to.copy_from_slice(&self.to_le_bytes());
            }
            #[inline(always)]
            fn less(self, other: Self) -> Self {
                self.wrapping_sub(other)
            }
            #[inline(always)]
            fn plus(self, other: Self) -> Self {
                self.wrapping_add(other)
            }
            #[inline(always)]
            fn byte(self, i: usize) -> u8 {
                (self >> (8 * (Self::BYTES - 1 - i))) as u8
            }
            #[inline(always)]
            fn with(self, i: usize, byte: u8) -> Self {
                self | <$t>::from(byte) << (8 * (Self::BYTES - 1 - i))
            }
        }
    };
}

sample!(u16);
sample!(u32);

impl Sample for u8 {
    const BYTES: usize = 1;
    #[inline(always)]
    fn read(from: &[u8]) -> Self {
        from[0]
    }
    #[inline(always)]
    fn write(self, to: &mut [u8]) {
        to[0] = self;
    }
    #[inline(always)]
    fn less(self, other: Self) -> Self {
        self.wrapping_sub(other)
    }
    #[inline(always)]
    fn plus(self, other: Self) -> Self {
        self.wrapping_add(other)
    }
    #[inline(always)]
    fn byte(self, _: usize) -> u8 {
        self
    }
    #[inline(always)]
    fn with(self, _: usize, byte: u8) -> Self {
        byte
    }
}

/// One channel after the other, of each the high bytes before the low ones, and every line less
/// the one above it.
fn sort_out(pixels: &[u8], format: TileFormat) -> Vec<u8> {
    match format.bytes {
        1 => sort_out_::<u8>(pixels, format),
        2 => sort_out_::<u16>(pixels, format),
        _ => sort_out_::<u32>(pixels, format),
    }
}

fn put_back(from: &[u8], format: TileFormat) -> Vec<u8> {
    match format.bytes {
        1 => put_back_::<u8>(from, format),
        2 => put_back_::<u16>(from, format),
        _ => put_back_::<u32>(from, format),
    }
}

fn sort_out_<S: Sample>(pixels: &[u8], format: TileFormat) -> Vec<u8> {
    let (side, channels) = (usize::from(format.side), usize::from(format.channels));
    let mut out = vec![0; pixels.len()];
    let (plane, line) = (side * side, side * channels * S::BYTES);
    let none = vec![0; line];
    let mut differences = vec![S::default(); side];
    for (c, out) in out.chunks_exact_mut(plane * S::BYTES).enumerate() {
        for y in 0..side {
            let this = &pixels[y * line..][..line];
            let above = match y {
                0 => &none[..],
                _ => &pixels[(y - 1) * line..][..line],
            };
            difference::<S>(this, above, channels, c, &mut differences);
            for (i, plane) in out.chunks_exact_mut(plane).enumerate() {
                let to = &mut plane[y * side..][..side];
                for (to, d) in to.iter_mut().zip(&differences) {
                    *to = d.byte(i);
                }
            }
        }
    }
    out
}

/// Of channel `c` of every pixel of a line, less that of the line above.
fn difference<S: Sample>(this: &[u8], above: &[u8], channels: usize, c: usize, out: &mut [S]) {
    // (With the number of channels known the compiler does many at once.)
    match channels {
        1 => difference_::<S, 1>(this, above, c, out),
        2 => difference_::<S, 2>(this, above, c, out),
        4 => difference_::<S, 4>(this, above, c, out),
        5 => difference_::<S, 5>(this, above, c, out),
        _ => {
            let at =
                |line: &[u8], x: usize| S::read(&line[(x * channels + c) * S::BYTES..][..S::BYTES]);
            for (x, out) in out.iter_mut().enumerate() {
                *out = at(this, x).less(at(above, x));
            }
        }
    }
}

fn difference_<S: Sample, const C: usize>(this: &[u8], above: &[u8], c: usize, out: &mut [S]) {
    let pixel = C * S::BYTES;
    let from = c * S::BYTES;
    let pairs = this.chunks_exact(pixel).zip(above.chunks_exact(pixel));
    for (out, (this, above)) in out.iter_mut().zip(pairs) {
        *out = S::read(&this[from..from + S::BYTES]).less(S::read(&above[from..from + S::BYTES]));
    }
}

fn put_back_<S: Sample>(from: &[u8], format: TileFormat) -> Vec<u8> {
    let (side, channels) = (usize::from(format.side), usize::from(format.channels));
    let mut out = vec![0; from.len()];
    let (plane, pixel) = (side * side, channels * S::BYTES);
    let mut sums = vec![S::default(); side];
    let mut differences = vec![S::default(); side];
    for (c, from) in from.chunks_exact(plane * S::BYTES).enumerate() {
        sums.fill(S::default());
        for y in 0..side {
            differences.fill(S::default());
            for (i, plane) in from.chunks_exact(plane).enumerate() {
                let line = &plane[y * side..][..side];
                for (d, byte) in differences.iter_mut().zip(line) {
                    *d = d.with(i, *byte);
                }
            }
            for (sum, d) in sums.iter_mut().zip(&differences) {
                *sum = sum.plus(*d);
            }
            let line = &mut out[y * side * pixel..][..side * pixel];
            for (pixel, sum) in line.chunks_exact_mut(pixel).zip(&sums) {
                sum.write(&mut pixel[c * S::BYTES..][..S::BYTES]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(channels: u8, bytes: u8, cover: bool) -> Record {
        let format = TileFormat {
            side: 32,
            channels,
            bytes,
        };
        let mut n = 7u32;
        let mut noise = |len: usize| -> Vec<u8> {
            let next = |i: usize| {
                n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (i / 97) as u8 ^ (n >> 24) as u8 & 1
            };
            (0..len).map(next).collect()
        };
        let mut record = Record::new(format, noise(pixels_len(format))).unwrap();
        if cover {
            record.cover = Some(noise(cover_len(format)));
            record.was = Some(record.name());
        }
        record
    }

    #[test]
    fn what_is_packed_comes_back() {
        for channels in [1, 2, 3, 4, 5] {
            for bytes in [1, 2, 4] {
                for cover in [false, true] {
                    let record = record(channels, bytes, cover);
                    let packed = record.pack();
                    let back = Record::unpack(&packed).unwrap();
                    assert!(back == record, "{channels} {bytes} {cover}");
                    assert_eq!(back.name(), record.name());
                }
            }
        }
    }

    #[test]
    fn everything_in_it_makes_its_name() {
        let one = record(4, 1, true);
        let mut others = vec![one.clone(); 4];
        others[0].pixels[100] ^= 1;
        others[1].cover.as_mut().unwrap()[100] ^= 1;
        others[2].was = None;
        others[3].cover = None;
        let mut names: Vec<_> = others.iter().map(Record::name).collect();
        names.push(one.name());
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 5);
    }

    #[test]
    fn what_is_damaged_is_not_read_or_has_another_name() {
        let record = record(4, 2, true);
        let packed = record.pack();
        for end in 0..packed.len() {
            assert!(Record::unpack(&packed[..end]).is_none(), "{end}");
        }
        for at in 0..packed.len() {
            let mut bad = packed.clone();
            bad[at] ^= 0x10;
            // (Or it says the same in another way.)
            let good = |r: Record| r.name() != record.name() || r == record;
            assert!(Record::unpack(&bad).is_none_or(good), "{at}");
        }
    }

    #[test]
    fn a_format_nobody_writes_is_not_believed() {
        let format = TileFormat {
            side: 32,
            channels: 4,
            bytes: 3,
        };
        assert!(Record::new(format, vec![0; 32 * 32 * 12]).is_none());
        let mut packed = record(1, 1, false).pack();
        packed[1..3].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(Record::unpack(&packed).is_none());
    }
}
