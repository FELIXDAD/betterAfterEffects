//! Hundreds of megabytes packed by all processors at once: pieces of a zlib stream (RFC 1950),
//! each packed on its own up to a whole byte, one after the other. Whoever reads it sees one stream.

use flate2::{Compress, Compression, FlushCompress, Status};

/// Bytes that one processor packs at a time.
const PART: usize = 4 << 20;

/// Gives what `data` are packed to `out`, piece by piece.
pub(super) fn all(data: &[u8], mut out: impl FnMut(Vec<u8>)) {
    // (Deflate with a window of 32 KB; the fastest way.)
    out(vec![0x78, 0x01]);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(16));
    let parts: Vec<&[u8]> = data.chunks(PART).collect();
    let mut sum = 1;
    let mut left = parts.len();
    for some in parts.chunks(threads) {
        let last = left == some.len();
        left -= some.len();
        let packed: Vec<(Vec<u8>, u32)> = std::thread::scope(|scope| {
            let all: Vec<_> = some
                .iter()
                .enumerate()
                .map(|(i, part)| {
                    let ends = last && i + 1 == some.len();
                    scope.spawn(move || (pack(part, ends), adler(part)))
                })
                .collect();
            let done = all.into_iter().map(|one| one.join());
            // (A thread that fails has failed for this one, too.)
            done.map(|one| one.unwrap_or_else(|e| std::panic::resume_unwind(e)))
                .collect()
        });
        for ((packed, own), part) in packed.into_iter().zip(some) {
            out(packed);
            sum = both(sum, own, part.len());
        }
    }
    if parts.is_empty() {
        out(pack(&[], true));
    }
    out(sum.to_be_bytes().to_vec());
}

/// `ends`: nothing comes after it.
fn pack(part: &[u8], ends: bool) -> Vec<u8> {
    let mut packer = Compress::new(Compression::fast(), false);
    let mut out = Vec::with_capacity(part.len() / 2 + 1024);
    let how = if ends {
        FlushCompress::Finish
    } else {
        FlushCompress::Sync
    };
    loop {
        let read = packer.total_in() as usize;
        let done = packer.compress_vec(&part[read..], &mut out, how);
        let all = packer.total_in() as usize == part.len();
        // (With room left all of it is out.)
        let ended = match ends {
            true => done.is_ok_and(|status| status == Status::StreamEnd),
            false => all && out.len() < out.capacity(),
        };
        if ended {
            break;
        }
        out.reserve(part.len() / 4 + 1024);
    }
    out
}

const BASE: u32 = 65_521;

fn adler(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    // (As many as there can be before the sums are too large.)
    for some in data.chunks(5552) {
        for byte in some {
            a += u32::from(*byte);
            b += a;
        }
        (a, b) = (a % BASE, b % BASE);
    }
    b << 16 | a
}

/// The checksum of two pieces, of which the second is `long` bytes.
fn both(first: u32, second: u32, long: usize) -> u32 {
    let base = u64::from(BASE);
    let [a1, b1] = [first & 0xffff, first >> 16].map(u64::from);
    let [a2, b2] = [second & 0xffff, second >> 16].map(u64::from);
    let long = long as u64 % base;
    let a = (a1 + a2 + base - 1) % base;
    let b = (b1 + b2 + long * a1 + base - long) % base;
    (b << 16 | a) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    #[test]
    fn it_is_one_stream_for_whoever_reads_it() {
        let mut seed = 7_u32;
        let mut data = Vec::new();
        for i in 0..3 * PART + 12_345 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // (Some of it cannot be packed at all.)
            let any = i / 100_000 % 3 == 0;
            data.push(if any {
                (seed >> 24) as u8
            } else {
                (i / 7 % 60) as u8
            });
        }
        for long in [0, 1, 5000, PART, PART + 1, data.len()] {
            let mut packed = Vec::new();
            all(&data[..long], |more| packed.extend(more));
            let mut again = Vec::new();
            let mut reader = flate2::read::ZlibDecoder::new(packed.as_slice());
            reader.read_to_end(&mut again).unwrap();
            assert!(again == data[..long], "{long}");
            // (Nothing is left behind it.)
            assert_eq!(reader.total_in(), packed.len() as u64);
        }
    }
}
