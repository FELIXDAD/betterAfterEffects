//! AE's own blur, which effects get by asking `get_callback_addr` for number -2.
//! It has no public name: CC Cross Blur, which comes with AE, calls it
//! `FX_AEBlur`. What it does was asked of AE 26.2.1 with a plug-in of our own
//! (`tools/aex-probe`, group `blur`): impulses, edges and transparent pictures.

use std::ffi::c_void;

use after_effects_sys as ae;

use super::{ARGB64, ARGB128, pixel_bytes, world_format};

/// What the plug-in passes: the world is blurred where it is.
pub(super) type Blur = unsafe extern "C" fn(
    *mut ae::PF_InData,
    *mut ae::PF_OutData,
    f64,
    *mut c_void,
    i32,
    *mut ae::PF_EffectWorld,
) -> ae::PF_Err;

/// The flags: one for each channel (alpha, red, green, blue), then these.
const REPEAT_EDGES: i32 = 0x10;
const DOWN: i32 = 0x20;
const ACROSS: i32 = 0x40;

/// The boxes of a radius reach this part of it to each side.
const BOX: f64 = 1.0 / 2.71;

/// Where the boxes would not reach a pixel the weights have 8 bits: how much the
/// first, second and third neighbour count when the pixel itself counts 255, for
/// each tenth of a pixel of radius (AE's; between them, BAE's guess).
#[rustfmt::skip]
const SMALL: [[u8; 3]; 28] = [
    [0, 0, 0], [13, 0, 0], [27, 0, 0], [42, 0, 0], [57, 0, 0], [71, 0, 0], [84, 0, 0],
    [97, 0, 0], [108, 0, 0], [119, 0, 0], [129, 0, 0], [137, 6, 0], [145, 13, 0], [153, 20, 0],
    [159, 27, 0], [166, 35, 0], [171, 42, 0], [176, 50, 0], [181, 57, 0], [185, 64, 0], [189, 71, 0],
    [193, 78, 4], [196, 84, 8], [199, 91, 13], [202, 97, 18], [205, 103, 22], [207, 108, 27], [210, 114, 32],
];

/// Half of the kernel, the middle first, all of it adding up to one: three boxes
/// over each other, each 1 + 2 radius / 2.71 pixels wide with a part of a pixel at
/// its ends ([`SMALL`] below that).
fn kernel(radius: f64) -> Vec<f32> {
    let reach = radius.max(0.0) * BOX;
    let half: Vec<f64> = if reach < 1.0 {
        let at = radius.max(0.0) * 10.0;
        let (low, part) = (at.floor() as usize, at.fract());
        let last = SMALL.len() - 1;
        let weight = |i: usize| {
            let [a, b] = [low, low + 1].map(|at| f64::from(SMALL[at.min(last)][i]));
            (a + (b - a) * part) / 255.0
        };
        vec![1.0, weight(0), weight(1), weight(2)]
    } else {
        let whole = reach.floor() as usize;
        let mut one = vec![1.0; 2 * whole + 1];
        one.insert(0, reach.fract());
        one.push(reach.fract());
        let mut all = vec![1.0];
        for _ in 0..3 {
            let mut next = vec![0.0; all.len() + one.len() - 1];
            for (i, a) in all.iter().enumerate() {
                for (j, b) in one.iter().enumerate() {
                    next[i + j] += a * b;
                }
            }
            all = next;
        }
        all.split_off(all.len() / 2)
    };
    let sum = half[0] + 2.0 * half[1..].iter().sum::<f64>();
    let reach = half.iter().rposition(|w| *w > 0.0).unwrap_or(0);
    half[..=reach].iter().map(|w| (w / sum) as f32).collect()
}

/// A world's pixels as premultiplied floats, 0 to 1.
struct Picture {
    size: [usize; 2],
    pixels: Vec<[f32; 4]>,
}

/// The world's address, to share between threads that each have rows of their own.
#[derive(Clone, Copy)]
struct Rows {
    data: usize,
    stride: isize,
    bytes: usize,
    format: u32,
}

impl Rows {
    /// # Safety
    /// Inside the world.
    unsafe fn read(self, x: usize, y: usize) -> [f32; 4] {
        // SAFETY: as the caller accepts.
        unsafe {
            let at = (self.data as *const u8)
                .offset(y as isize * self.stride)
                .add(x * self.bytes);
            match self.format {
                ARGB128 => at.cast::<[f32; 4]>().read_unaligned(),
                ARGB64 => at
                    .cast::<[u16; 4]>()
                    .read_unaligned()
                    .map(|v| f32::from(v) / 32768.0),
                _ => at.cast::<[u8; 4]>().read().map(|v| f32::from(v) / 255.0),
            }
        }
    }

    /// # Safety
    /// As [`Self::read`], in a row no other thread writes.
    unsafe fn write(self, x: usize, y: usize, v: [f32; 4]) {
        let whole = |v: f32, top: f32| (v.clamp(0.0, 1.0) * top + 0.5) as u16;
        // SAFETY: as the caller accepts.
        unsafe {
            let at = (self.data as *mut u8)
                .offset(y as isize * self.stride)
                .add(x * self.bytes);
            match self.format {
                ARGB128 => at.cast::<[f32; 4]>().write_unaligned(v),
                ARGB64 => at
                    .cast::<[u16; 4]>()
                    .write_unaligned(v.map(|v| whole(v, 32768.0))),
                _ => at.cast::<[u8; 4]>().write(v.map(|v| whole(v, 255.0) as u8)),
            }
        }
    }
}

/// `work` for parts of `0..n`, each on a thread of its own.
fn share(n: usize, work: impl Fn(std::ops::Range<usize>) + Sync) {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let part = n.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for first in (0..n).step_by(part) {
            let work = &work;
            scope.spawn(move || work(first..(first + part).min(n)));
        }
    });
}

impl Picture {
    /// Blurred along rows (`down`: columns).
    fn along(&self, kernel: &[f32], down: bool, repeat: bool) -> Picture {
        let [width, height] = self.size;
        let mut out = Picture {
            size: self.size,
            pixels: vec![[0.0; 4]; self.pixels.len()],
        };
        let to = out.pixels.as_mut_ptr() as usize;
        share(height, |rows| {
            for y in rows {
                // SAFETY: each thread has rows of its own.
                let row = unsafe {
                    std::slice::from_raw_parts_mut((to as *mut [f32; 4]).add(y * width), width)
                };
                for (x, sum) in row.iter_mut().enumerate() {
                    let mut add = |by: isize, weight: f32| {
                        let (at, n) = if down { (y, height) } else { (x, width) };
                        let at = at as isize + by;
                        let last = n as isize - 1;
                        if !repeat && !(0..=last).contains(&at) {
                            return;
                        }
                        let at = at.clamp(0, last) as usize;
                        let from = if down { at * width + x } else { y * width + at };
                        for (sum, v) in sum.iter_mut().zip(self.pixels[from]) {
                            *sum += weight * v;
                        }
                    };
                    add(0, kernel[0]);
                    for (by, weight) in kernel.iter().enumerate().skip(1) {
                        add(by as isize, *weight);
                        add(-(by as isize), *weight);
                    }
                }
            }
        });
        out
    }
}

/// The blur. (Its progress bar is AE's: BAE has none of a frame.)
pub(super) unsafe extern "C" fn blur(
    _: *mut ae::PF_InData,
    _: *mut ae::PF_OutData,
    radius: f64,
    _progress: *mut c_void,
    flags: i32,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: as the plug-in says.
    unsafe { through(&kernel(radius), flags, true, world) }
}

/// The world's picture through `kernel`. `weighted`: its colours count as much as their
/// alpha.
///
/// # Safety
/// `world` is null or a live world.
unsafe fn through(
    kernel: &[f32],
    flags: i32,
    weighted: bool,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: as the caller accepts.
    let Some(w) = (unsafe { world.as_ref() }).filter(|w| !w.data.is_null()) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    let channels: [bool; 4] = std::array::from_fn(|i| flags & (1 << i) != 0);
    if w.width <= 0 || w.height <= 0 || kernel.len() == 1 || flags & (ACROSS | DOWN) == 0 {
        return ae::PF_Err_NONE as ae::PF_Err;
    }
    let size = [w.width as usize, w.height as usize];
    let rows = Rows {
        data: w.data as usize,
        stride: w.rowbytes as isize,
        bytes: pixel_bytes(world_format(w)),
        format: world_format(w),
    };
    let mut picture = Picture {
        size,
        pixels: Vec::with_capacity(size[0] * size[1]),
    };
    for y in 0..size[1] {
        for x in 0..size[0] {
            // SAFETY: inside the plug-in's world.
            let [a, r, g, b] = unsafe { rows.read(x, y) };
            let by = if weighted { a } else { 1.0 };
            picture.pixels.push([a, r * by, g * by, b * by]);
        }
    }
    let repeat = flags & REPEAT_EDGES != 0;
    for (flag, down) in [(ACROSS, false), (DOWN, true)] {
        if flags & flag != 0 {
            picture = picture.along(kernel, down, repeat);
        }
    }
    share(size[1], |mine| {
        for y in mine {
            for x in 0..size[0] {
                let v = picture.pixels[y * size[0] + x];
                // SAFETY: inside the plug-in's world, in a row of this thread's.
                unsafe {
                    let was = rows.read(x, y);
                    // (Colours blurred without alpha go by the alpha that was.)
                    let alpha = if channels[0] { v[0] } else { was[0] };
                    let new = std::array::from_fn(|i| match (channels[i], i) {
                        (false, _) => was[i],
                        (true, 0) => v[0],
                        (true, _) if !weighted => v[i],
                        (true, _) if alpha > 0.0 => v[i] / alpha,
                        _ => 0.0,
                    });
                    rows.write(x, y, new);
                }
            }
        }
    });
    ae::PF_Err_NONE as ae::PF_Err
}

/// The kernel of a draft layer: one box, wide enough to blur as much.
fn draft_kernel(radius: f64) -> Vec<f32> {
    let reach = radius.max(0.0) * BOX * 1.4;
    if reach < 1.0 {
        return kernel(radius);
    }
    let mut half = vec![1.0; reach.floor() as usize + 1];
    half.push(reach.fract());
    let sum = 1.0 + 2.0 * reach;
    half.iter().map(|w| (w / sum) as f32).collect()
}

/// AEGP_FastBlur: [`blur`] of every channel both ways; beyond the edges is nothing.
///
/// # Safety
/// `world` is null or a live world.
pub(crate) unsafe fn blur_all(
    radius: f64,
    straight: bool,
    draft: bool,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    let kernel = if draft {
        draft_kernel(radius)
    } else {
        kernel(radius)
    };
    // (AE 26.2.1: the colours of a straight picture are not weighted.)
    // SAFETY: as the caller accepts.
    unsafe { through(&kernel, 0xf | DOWN | ACROSS, !straight, world) }
}

/// What a kernel is `distance` pixels off its middle, of `wide`: a bell that ends there at
/// nothing.
fn bell(distance: f64, wide: f64) -> f64 {
    const STEEP: f64 = 2.377;
    let end = (-STEEP).exp();
    let at = distance / wide;
    ((-STEEP * at * at).exp() - end).max(0.0) / (1.0 - end)
}

/// The kernel of `radius`, 255 in the middle times `times`: a row of it (`one`), or all of
/// a square. (`even`: a value is 255 in the middle of all of them.)
fn bells(radius: f64, times: f64, one: bool, even: bool) -> (usize, Vec<i32>) {
    let reach = radius.max(0.0).ceil();
    let across = -reach as i64..=reach as i64;
    let down = if one { 0..=0 } else { across.clone() };
    let at = |x: i64, y: i64| bell((x as f64).hypot(y as f64), radius.max(0.0) + 1.0);
    let all: Vec<f64> = down
        .flat_map(|y| across.clone().map(move |x| (x, y)))
        .map(|(x, y)| at(x, y) * 255.0 * times)
        .collect();
    let scale = 255.0 * all.len() as f64 / all.iter().sum::<f64>();
    let whole = |v: &f64| {
        // (AE cuts them at 255, whatever the flags say.)
        let v = (v + 0.5).floor().clamp(0.0, 255.0);
        (if even { v * scale + 1e-9 } else { v }) as i32
    };
    (across.count(), all.iter().map(whole).collect())
}

/// `gaussian_kernel` of the utility callbacks: numbers of 32 bits, whatever kind the flags
/// say (AE 26.2.1).
pub(super) unsafe extern "C" fn gaussian_kernel(
    _: ae::PF_ProgPtr,
    radius: f64,
    flags: ae::PF_KernelFlags,
    times: f64,
    diameter: *mut ae::A_long,
    kernel: *mut c_void,
) -> ae::PF_Err {
    let is = |flag: u32| flags as u32 & flag != 0;
    if diameter.is_null() || !radius.is_finite() || radius > 10_000.0 {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    }
    let (one, even) = (
        is(ae::PF_KernelFlag_1D as u32),
        is(ae::PF_KernelFlag_NORMALIZED as u32),
    );
    let (wide, values) = bells(radius, times, one, even);
    // SAFETY: the plug-in's out value, and its room for a kernel of that radius.
    unsafe {
        diameter.write(wide as ae::A_long);
        if !kernel.is_null() {
            std::ptr::copy_nonoverlapping(values.as_ptr(), kernel.cast(), values.len());
        }
    }
    ae::PF_Err_NONE as ae::PF_Err
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AE 26.2.1's: rows, and the first row of squares.
    #[test]
    fn kernels_are_aes() {
        let ae: [(f64, f64, bool, bool, &[i32]); 9] = [
            (0.0, 1.0, false, false, &[255]),
            (0.0, 2.0, false, true, &[127]),
            (0.3, 2.0, false, true, &[0, 231, 0]),
            (1.0, 1.0, true, false, &[129, 255, 129]),
            (1.0, 1.0, false, true, &[136, 293, 136]),
            (1.0, 2.0, false, true, &[135, 289, 135]),
            (2.5, 1.0, true, false, &[23, 103, 205, 255, 205, 103, 23]),
            (2.5, 1.0, false, true, &[0, 0, 55, 91, 55, 0, 0]),
            (
                5.0,
                2.0,
                false,
                true,
                &[0, 0, 11, 52, 82, 94, 82, 52, 11, 0, 0],
            ),
        ];
        for (radius, times, one, even, want) in ae {
            let (wide, all) = bells(radius, times, one, even);
            assert_eq!((wide, &all[..wide]), (want.len(), want), "{radius} {times}");
            assert_eq!(all.len(), if one { wide } else { wide * wide });
        }
    }

    /// AE 26.2.1's weights, the middle first.
    #[test]
    fn weights_are_aes() {
        let ae: [(f64, &[f32]); 5] = [
            (0.3, &[0.752212, 0.123894, 0.000000]),
            (1.5, &[0.388128, 0.252664, 0.053272, 0.000000]),
            (2.7, &[0.263702, 0.217166, 0.117890, 0.033092, 0.000000]),
            (
                2.8,
                &[
                    0.249915, 0.215233, 0.114416, 0.041708, 0.003570, 0.000115, 0.000001,
                ],
            ),
            (
                12.5,
                &[
                    0.072917, 0.071981, 0.069175, 0.064498, 0.057950, 0.049790, 0.040996, 0.032729,
                    0.025398, 0.019002, 0.013541, 0.009016, 0.005426, 0.002772, 0.001053, 0.000215,
                ],
            ),
        ];
        for (radius, want) in ae {
            let mut ours = kernel(radius);
            ours.resize(want.len(), 0.0);
            for (ours, want) in ours.iter().zip(want) {
                assert!((ours - want).abs() < 2e-6, "{radius}: {ours} {want}");
            }
        }
        assert_eq!(kernel(0.0), [1.0]);
        // A draft layer's, along a row.
        for (radius, want) in [
            (1.0, vec![0.49707, 0.251465]),
            (2.0, vec![0.326113, 0.326113, 0.010824]),
            (5.0, vec![0.162173, 0.162173, 0.162173, 0.094529]),
        ] {
            let ours = draft_kernel(radius);
            assert_eq!(ours.len(), want.len());
            for (ours, want) in ours.iter().zip(&want) {
                assert!((ours - want).abs() < 3e-5, "{radius}: {ours} {want}");
            }
        }
    }

    /// Rows of 97 pixels, 8 bits, radius 5: an opaque part beside nothing, and a
    /// full picture whose edges are not repeated. (Alpha; its colour stays.)
    #[test]
    fn rows_are_aes() {
        let beside: [u8; 14] = [
            1, 7, 18, 39, 69, 107, 148, 186, 216, 237, 248, 254, 255, 255,
        ];
        let edge: [u8; 8] = [148, 186, 216, 237, 248, 254, 255, 255];
        for (flags, from, want, opaque) in
            [(0x5f, 34, &beside[..], 40..60), (0x4f, 0, &edge[..], 0..97)]
        {
            let mut pixels = vec![[0u8, 0, 0, 255]; 97 * 2];
            for y in 0..2 {
                for x in opaque.clone() {
                    pixels[y * 97 + x] = [255, 255, 128, 64];
                }
            }
            // SAFETY: all-zero is a valid world.
            let mut w: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
            (w.width, w.height, w.rowbytes) = (97, 2, 97 * 4);
            w.data = pixels.as_mut_ptr().cast();
            let none = std::ptr::null_mut();
            // SAFETY: a live world.
            let err = unsafe { blur(none, none.cast(), 5.0, none.cast(), flags, &mut w) };
            assert_eq!(err, 0);
            for (i, want) in want.iter().enumerate() {
                let [a, r, ..] = pixels[97 + from + i];
                assert!(a.abs_diff(*want) <= 1, "{flags:#x} {i}: {a} {want}");
                assert!(a == 0 || r == 255, "{flags:#x} {i}: {r}");
            }
        }
    }
}
