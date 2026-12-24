//! `cost <program> <symdump.tsv> <out.tsv>`: how many bytes each function takes once the
//! code is packed by a context-mixing model (the strongest kind of packer; close to what
//! any packer can reach). Code that repeats itself costs little however large it is, so
//! this, not the size in memory, says where the packed program's bytes are.
//!
//! Output: `packed bytes<TAB>bytes<TAB>name`, and the totals on standard error.

use std::io::Write;

const N: usize = 12;
/// How fast the mixers learn.
const RATE: i32 = 4;
/// Buckets per context (powers of two): 64 bytes each, for half a byte.
const BITS: [usize; N] = [20, 22, 21, 22, 22, 22, 22, 22, 22, 22, 22, 22];

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Slot {
    /// A probability of its own (16 bit).
    p: u16,
    /// The last seven bits seen here after a leading one; 0: none yet.
    history: u8,
    check: u8,
}

struct Model {
    squash: Vec<i32>,
    stretch: Vec<i32>,
    t: Vec<Vec<[Slot; 16]>>,
    /// What followed each history, per context.
    follow: Vec<[u16; 256]>,
    apm: Vec<u16>,
    w: Vec<[i32; 2 * N + 2]>,
}

impl Model {
    fn new(bits: &[usize; N]) -> Self {
        let squash: Vec<i32> = (-2048..2048)
            .map(|x| (4096.0 / (1.0 + (-f64::from(x) / 256.0).exp())) as i32)
            .collect();
        let stretch = (0..4096)
            .map(|p| {
                let p = (f64::from(p) + 0.5) / 4096.0;
                ((p / (1.0 - p)).ln() * 256.0).round().clamp(-2047.0, 2047.0) as i32
            })
            .collect();
        Self {
            squash,
            stretch,
            t: bits.iter().map(|b| vec![[Slot::default(); 16]; 1 << b]).collect(),
            follow: vec![[32768; 256]; N],
            apm: (0..65537).map(|i| ((1.0 / (1.0 + (-(f64::from(i % 33) * 128.0 - 2048.0) / 256.0).exp())) * 65535.0) as u16).collect(),
            w: vec![[1 << 13; 2 * N + 2]; 1024 + 16 * 4 * 4],
        }
    }
}

fn hash(a: u64, b: u64) -> u64 {
    (a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b)
        .wrapping_mul(0xD6E8_FEB8_6659_FD93)
        .rotate_left(29)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// The part of an ARM64 instruction that says what it does, without registers and immediates.
fn op(w: u32) -> u32 {
    match w >> 25 & 15 {
        8 | 9 => w & 0xFF80_0000,         // data, immediate
        10 | 11 => w & 0xFC00_0000,       // branches
        4 | 6 | 12 | 14 => w & 0xFFC0_0000, // loads and stores
        _ => w & 0xFFE0_FC00,
    }
}

/// Registers and constants of the instructions so far, for the contexts below.
#[derive(Default)]
struct Past {
    /// The instructions before, the last first: whole, and only what they do.
    words: [u32; 6],
    ops: [u32; 6],
    /// Per register: the instruction that wrote it last.
    wrote: [u32; 32],
    /// Per register: the constant it was last used with as a base.
    offset: [u32; 32],
}

impl Past {
    fn add(&mut self, w: u32) {
        self.words.rotate_right(1);
        self.ops.rotate_right(1);
        self.words[0] = w;
        self.ops[0] = op(w);
        let (d, n) = ((w & 31) as usize, (w >> 5 & 31) as usize);
        self.wrote[d] = op(w) ^ (w >> 5 & 31);
        self.offset[n] = w >> 10 & 0xFFF;
    }
}

/// Bits of cost for every byte of `d`, given in the order to code them: ARM64 instructions
/// from their highest byte, which says what they do.
fn costs(d: &[u8], arm: bool) -> Vec<f32> {
    // `COST_BITS=18`: no table with more buckets than that, as a real packer would have.
    let most = std::env::var("COST_BITS").map_or(64, |b| b.parse().unwrap());
    let sizes = BITS.map(|b| b.min(most));
    let mut m = Model::new(&sizes);
    let mut out = Vec::with_capacity(d.len());
    let mut mat = vec![0u32; 1 << 22];
    let (mut ptr, mut len) = (0usize, 0usize);
    let mut match_p = vec![32768u16; 64 * 8];
    let ln: Vec<f32> = (0..4097).map(|p| -((p.max(1) as f32) / 4096.0).log2()).collect();
    let mut past = Past::default();
    for i in 0..d.len() {
        let at = |k: usize| if i >= k { u64::from(d[i - k]) } else { 0 };
        let pos = i & 3;
        // The last eight bytes, the newest lowest.
        let last8 = (1..=8).rev().fold(0u64, |a, k| a << 8 | at(k));
        let low = |k: u32| last8 & ((1u64 << (8 * k)) - 1);
        if arm && pos == 0 && i >= 4 {
            past.add(low(4) as u32);
        }
        // The bytes of this instruction so far, and where in it this one is.
        let part = low(pos as u32) << 2 | pos as u64;
        let w = past.words;
        let ctx: [u64; N] = if arm {
            let so_far = (low(pos as u32) as u32).checked_shl(32 - 8 * pos as u32).unwrap_or(0);
            let base = (so_far >> 5 & 31) as usize;
            // What there is to know about the base register, once its number is known.
            let about = if pos == 3 { u64::from(past.offset[base & 24]) } else { u64::from(past.wrote[(w[0] & 31) as usize]) };
            let o = |k: usize| past.ops[..k].iter().fold(0u64, |a, x| hash(a, u64::from(*x)));
            [
                hash(1, part),
                hash(hash(2, part), u64::from(w[0])),
                hash(hash(3, part), o(1)),
                hash(hash(4, part), o(2)),
                hash(hash(5, part), o(3)),
                hash(hash(6, part), o(5)),
                hash(hash(7, part), u64::from(w[0]) << 32 | u64::from(w[1])),
                hash(hash(8, part), u64::from(w[0] & 0x1F) << 32 | u64::from(past.ops[0])),
                hash(hash(9, part), u64::from(w[0] & 0x3FF) << 10 | u64::from(w[1] & 0x3FF)),
                hash(hash(10, part), hash(u64::from(w[0]), u64::from(w[1])) ^ u64::from(w[2]) << 7),
                hash(hash(11, part), about),
                hash(hash(12, part), u64::from(w[1])),
            ]
        } else {
            [
                hash(1, low(1)),
                hash(2, low(2)),
                hash(3, low(3)),
                hash(4, low(4)),
                hash(5, low(5)),
                hash(6, low(6)),
                hash(7, last8),
                hash(8, low(4) >> 8),
                hash(9, low(6) >> 24),
                hash(10, low(4) & 0xFFFF_0000),
                hash(11, low(3) & 0xFF_0000),
                hash(12, low(7)),
            ]
        };
        if len > 0 {
            len += 1;
            ptr += 1;
        }
        let key = (hash(99, low(6) << 2 | pos as u64) >> 42) as usize;
        if len == 0 && i > 8 {
            ptr = mat[key] as usize;
            if ptr > 0 {
                while len < 40 && len < ptr && d[ptr - 1 - len] == d[i - 1 - len] {
                    len += 1;
                }
            }
        }
        if i > 8 {
            mat[key] = i as u32;
        }
        let expect = if len > 0 { Some(d[ptr]) } else { None };
        let mut c0 = 1usize;
        let mut bits = 0f32;
        let mut alive = expect.is_some();
        let mut bucket = [0usize; N];
        let mut node = 1usize;
        for b in (0..8).rev() {
            if b == 7 || b == 3 {
                node = 1;
                for k in 0..N {
                    let h = hash(ctx[k], c0 as u64);
                    let check = (h & 255) as u8 | 1;
                    // The place itself or its neighbour; the one seen less gives way.
                    let i = (h >> (64 - sizes[k])) as usize;
                    let t = &mut m.t[k];
                    bucket[k] = if t[i][0].check == check {
                        i
                    } else if t[i ^ 1][0].check == check {
                        i ^ 1
                    } else {
                        let i = if t[i][1].history > t[i ^ 1][1].history { i ^ 1 } else { i };
                        t[i] = [Slot { p: 32768, history: 0, check }; 16];
                        i
                    };
                }
            }
            let y = (d[i] >> b & 1) as i32;
            let mut st = [0i32; 2 * N + 2];
            let mut known = 0;
            for k in 0..N {
                let s = m.t[k][bucket[k]][node];
                if s.history > 0 {
                    known += 1;
                    st[2 * k] = m.stretch[(m.follow[k][s.history as usize] >> 4) as usize];
                    st[2 * k + 1] = m.stretch[(s.p >> 4) as usize];
                }
            }
            let ms = len.min(63) * 8 + (7 - b);
            let bit = expect.map_or(0, |e| (e >> b & 1) as usize);
            if alive {
                let s = m.stretch[(match_p[ms] >> 4) as usize];
                st[2 * N] = if bit == 1 { s } else { -s };
            }
            st[2 * N + 1] = 256;
            // Two mixers: by what is being coded, and by how much is known about it.
            let one = pos * 256 + c0;
            let two = 1024 + (known * 4 + if alive { 1 + usize::from(len > 8) + usize::from(len > 24) } else { 0 }) * 4 + pos;
            let dot = |w: &[i32; 2 * N + 2]| {
                let v: i64 = st.iter().zip(w).map(|(a, b)| i64::from(*a) * i64::from(*b)).sum();
                ((v >> 16) as i32).clamp(-2047, 2047)
            };
            let (x1, x2) = (dot(&m.w[one]), dot(&m.w[two]));
            let (p1, p2) = (m.squash[(x1 + 2048) as usize], m.squash[(x2 + 2048) as usize]);
            let x = (x1 + x2) / 2;
            let p = m.squash[(x + 2048) as usize].clamp(1, 4095);
            // The last word: what really followed such a prediction in this place.
            let a = (one * 33 + ((x + 2048) >> 7) as usize) & 0xFFFF;
            let part = (x + 2048) & 127;
            let q = (i32::from(m.apm[a]) * (128 - part) + i32::from(m.apm[a + 1]) * part) >> 11;
            let p = ((p + q) / 2).clamp(1, 4095);
            m.apm[a] = (i32::from(m.apm[a]) + ((y * 65535 - i32::from(m.apm[a])) >> 6)) as u16;
            m.apm[a + 1] = (i32::from(m.apm[a + 1]) + ((y * 65535 - i32::from(m.apm[a + 1])) >> 6)) as u16;
            bits += ln[if y == 1 { p } else { 4096 - p } as usize];
            for (set, p) in [(one, p1), (two, p2)] {
                let err = (y * 4096 - p) * RATE;
                for (s, w) in st.iter().zip(m.w[set].iter_mut()) {
                    *w += (s * err + 0x8000) >> 16;
                }
            }
            for k in 0..N {
                let s = &mut m.t[k][bucket[k]][node];
                let f = &mut m.follow[k][s.history as usize];
                *f = (i32::from(*f) + ((y * 65535 - i32::from(*f)) >> 7)) as u16;
                let r = match s.history { 0 => 1, 1..4 => 2, 4..16 => 3, 16..128 => 4, _ => 5 };
                s.p = (i32::from(s.p) + ((y * 65535 - i32::from(s.p)) >> r)) as u16;
                let h = u32::from(s.history.max(1)) << 1 | y as u32;
                s.history = if h > 255 { h as u8 & 127 | 128 } else { h as u8 };
            }
            if alive {
                let hit = i32::from(bit as i32 == y);
                let v = &mut match_p[ms];
                *v = (i32::from(*v) + ((hit * 65535 - i32::from(*v)) >> 6)) as u16;
                alive = hit == 1;
            }
            c0 = c0 << 1 | y as usize;
            node = node << 1 | y as usize;
        }
        if !alive {
            len = 0;
        }
        out.push(bits);
    }
    out
}

/// Calls and page addresses made absolute, as every packer does first.
fn absolute(d: &mut [u8], base: u64) {
    for i in (0..d.len() & !3).step_by(4) {
        let w = u32::from_le_bytes(d[i..i + 4].try_into().unwrap());
        let pc = (base + i as u64) as u32;
        let w = if w >> 26 == 0x25 {
            0x9400_0000 | (w.wrapping_add(pc >> 2) & 0x3FF_FFFF)
        } else if w & 0x9F00_0000 == 0x9000_0000 {
            let page = (w >> 29 & 3 | w >> 3 & 0x1F_FFFC).wrapping_add(pc >> 12);
            w & 0x9000_001F | (page & 3) << 29 | (page & 0x1F_FFFC) << 3
        } else {
            continue;
        };
        d[i..i + 4].copy_from_slice(&w.to_le_bytes());
    }
}

/// (address, bytes, whether ARM64) of the code section.
fn code(d: &[u8]) -> (u64, Vec<u8>, bool) {
    let u32at = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    let u64at = |o: usize| u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
    if d[..4] == [0xCF, 0xFA, 0xED, 0xFE] {
        let mut o = 32;
        loop {
            if u32at(o) == 0x19 && d[o + 8..].starts_with(b"__TEXT\0") {
                let p = o + 72;
                let (a, s, f) = (u64at(p + 32), u64at(p + 40) as usize, u32at(p + 48) as usize);
                return (a, d[f..f + s].to_vec(), true);
            }
            o += u32at(o + 4) as usize;
        }
    }
    let pe = u32at(60) as usize;
    let p = pe + 24 + usize::from(d[pe + 20]) + (usize::from(d[pe + 21]) << 8);
    let (vs, va, f) = (u32at(p + 8) as usize, u64::from(u32at(p + 12)), u32at(p + 20) as usize);
    (va, d[f..f + vs].to_vec(), false)
}

/// What the packed bytes are spent on, by kind of instruction.
fn kinds(text: &[u8], cost: &[f32]) {
    let mut sum = std::collections::BTreeMap::<&str, (f64, u64)>::new();
    for (i, w) in text.chunks_exact(4).enumerate() {
        let w = u32::from_be_bytes(w.try_into().unwrap());
        let sp = w >> 5 & 31 == 31;
        let kind = match w {
            _ if w >> 26 == 0x25 => "call (bl)",
            _ if w >> 26 == 0x05 => "jump (b)",
            _ if w & 0xFF00_0010 == 0x5400_0000 => "branch on flags (b.cond)",
            _ if w & 0x7E00_0000 == 0x3400_0000 => "branch on register (cbz, cbnz)",
            _ if w & 0x7E00_0000 == 0x3600_0000 => "branch on bit (tbz, tbnz)",
            _ if w & 0xFE00_0000 == 0xD600_0000 => "call or jump by register, return",
            _ if w & 0x9F00_0000 == 0x9000_0000 => "address of a page (adrp)",
            _ if w & 0x9F00_0000 == 0x1000_0000 => "address nearby (adr)",
            _ if w & 0x7FE0_FFE0 == 0x2A00_03E0 => "move between registers",
            _ if w & 0x1F80_0000 == 0x1280_0000 => "constant (movz, movk, movn)",
            _ if w & 0x1F00_0000 == 0x1100_0000 && sp => "address on the stack (add, sub sp)",
            _ if w & 0x1F00_0000 == 0x1100_0000 => "add, sub, cmp with a constant",
            _ if w & 0x3A00_0000 == 0x2800_0000 && sp => "stack, pairs (ldp, stp)",
            _ if w & 0x3A00_0000 == 0x2800_0000 => "memory, pairs (ldp, stp)",
            _ if w & 0x3A00_0000 == 0x3800_0000 && sp => "stack, one (ldr, str)",
            _ if w & 0x3A00_0000 == 0x3800_0000 => "memory, one (ldr, str)",
            _ if w & 0x0E00_0000 == 0x0E00_0000 => "floating point and vectors",
            _ if w >> 16 == 0 => "udf",
            _ => "other",
        };
        let e = sum.entry(kind).or_default();
        e.0 += cost[4 * i..4 * i + 4].iter().map(|c| f64::from(*c)).sum::<f64>() / 8.0;
        e.1 += 1;
    }
    let mut rows: Vec<_> = sum.into_iter().collect();
    rows.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
    let all: f64 = rows.iter().map(|r| r.1.0).sum();
    for (k, (c, n)) in rows {
        eprintln!("| {k} | {c:.0} | {:.1} | {n} | {:.1} |", c * 100.0 / all, c * 8.0 / n as f64);
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (base, mut text, arm) = code(&std::fs::read(&a[1]).unwrap());
    let raw = text.len();
    if arm {
        absolute(&mut text, base);
        text.chunks_exact_mut(4).for_each(<[u8]>::reverse);
    } else {
        for i in 0..text.len().saturating_sub(5) {
            if text[i] & 0xFE == 0xE8 && matches!(text[i + 4], 0 | 0xFF) {
                let v = u32::from_le_bytes(text[i + 1..i + 5].try_into().unwrap()).wrapping_add(i as u32);
                text[i + 1..i + 5].copy_from_slice(&v.to_be_bytes());
            }
        }
    }
    let c = costs(&text, arm);
    let total: f64 = c.iter().map(|x| f64::from(*x)).sum::<f64>() / 8.0;
    eprintln!("code {raw} bytes, packed {total:.0} ({:.1}%)", total * 100.0 / raw as f64);
    if arm {
        kinds(&text, &c);
    }
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[3]).unwrap());
    for line in String::from_utf8_lossy(&std::fs::read(&a[2]).unwrap()).lines() {
        let mut f = line.splitn(4, '\t');
        let (addr, size, sect, name) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
        if !matches!(sect, "__text" | ".text") {
            continue;
        }
        let (addr, size) = (u64::from_str_radix(addr, 16).unwrap(), size.parse::<usize>().unwrap());
        let s = (addr - base) as usize;
        let cost: f32 = c[s.min(raw)..(s + size).min(raw)].iter().sum::<f32>() / 8.0;
        writeln!(out, "{cost:.1}\t{size}\t{name}").unwrap();
    }
}
