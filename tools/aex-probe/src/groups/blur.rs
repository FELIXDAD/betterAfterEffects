//! The callback AE gives for number -2 and has no public name for. CC Cross Blur,
//! which comes with AE, calls it `FX_AEBlur`: it blurs a world where it is, by a
//! radius, along the ways its flags say.

// All of it is calls through the host's pointers.
#![allow(unsafe_op_in_unsafe_fn)]

use std::ptr::null_mut;

use after_effects_sys as ae;

use crate::Moment;

const W: i32 = 97;
const H: i32 = 61;

/// What the plug-in passes: how much of its progress bar this call is.
#[repr(C)]
struct Progress {
    start: i32,
    end: i32,
    total: i32,
    more: [i32; 13],
}

type Blur = unsafe extern "C" fn(
    *mut ae::PF_InData,
    *mut ae::PF_OutData,
    f64,
    *mut Progress,
    i32,
    *mut ae::PF_EffectWorld,
) -> i32;

pub fn ask(m: &mut Moment<'_>) {
    if m.case != Some(86) || !m.is(ae::PF_Cmd_SMART_RENDER as u32) {
        return;
    }
    // SAFETY: the host's callbacks and suites; the worlds are made here.
    unsafe { all(m) }
}

unsafe fn all(m: &mut Moment<'_>) {
    let me = m.i.effect_ref;
    let (Some(utils), Ok(worlds)) = (
        m.i.utils.as_ref(),
        m.suite::<ae::PF_WorldSuite2>(ae::kPFWorldSuite, 2),
    ) else {
        return;
    };
    let mut f: ae::PF_CallbackFunc = null_mut();
    let err = utils.get_callback_addr.unwrap()(me, 1, 1, -2, &mut f);
    m.note("blur.address", "", err, !f.is_null());
    if f.is_null() {
        return;
    }
    let blur = std::mem::transmute::<ae::PF_CallbackFunc, Blur>(f);
    // Small radii have a table of their own: every tenth of a pixel.
    for tenths in 0..=45 {
        let radius = f64::from(tenths) / 10.0;
        let mut w: ae::PF_EffectWorld = std::mem::zeroed();
        let format = ae::PF_PixelFormat_ARGB128;
        if worlds.PF_NewWorld.unwrap()(me, W, H, 1, format as _, &mut w) != 0 {
            break;
        }
        paint(&w, 32, "point");
        let mut progress = Progress {
            start: 0,
            end: 33,
            total: 100,
            more: [0; 13],
        };
        let err = blur(m.i, m.o, radius, &mut progress, 0x5f, &mut w);
        m.note("blur.small", &format!("{radius}"), err, line(&w, 32, true));
        worlds.PF_DisposeWorld.unwrap()(me, &mut w);
    }
    for (bits, format) in [
        (8, ae::PF_PixelFormat_ARGB32),
        (16, ae::PF_PixelFormat_ARGB64),
        (32, ae::PF_PixelFormat_ARGB128),
    ] {
        for flags in [0x5f, 0x3f, 0x7f, 0x4f, 0x5e, 0x51, 0x1f] {
            for radius in [0.0, 0.3, 0.5, 1.0, 1.5, 2.0, 3.0, 5.0, 8.0, 12.5, 20.0] {
                if flags != 0x5f && radius != 5.0 && radius != 1.5 {
                    continue;
                }
                for picture in ["point", "edge", "all", "beside"] {
                    let at = format!("{bits} bit flags {flags:#x} radius {radius} {picture}");
                    crate::log::at(&format!("blur {at}"));
                    let mut w: ae::PF_EffectWorld = std::mem::zeroed();
                    let made = worlds.PF_NewWorld.unwrap()(me, W, H, 1, format as _, &mut w);
                    if made != 0 || w.data.is_null() {
                        m.note("blur.world", &at, made, "none");
                        continue;
                    }
                    paint(&w, bits, picture);
                    let mut progress = Progress {
                        start: 0,
                        end: 33,
                        total: 100,
                        more: [0; 13],
                    };
                    let err = blur(m.i, m.o, radius, &mut progress, flags, &mut w);
                    m.note("blur.across", &at, err, line(&w, bits, true));
                    if picture == "point" {
                        m.note("blur.down", &at, err, line(&w, bits, false));
                    }
                    worlds.PF_DisposeWorld.unwrap()(me, &mut w);
                }
            }
        }
    }
}

/// The four numbers of a pixel, as they are kept.
unsafe fn put(w: &ae::PF_EffectWorld, bits: i32, x: i32, y: i32, v: [f64; 4]) {
    let row = w.data.cast::<u8>().offset(y as isize * w.rowbytes as isize);
    match bits {
        8 => row
            .offset(x as isize * 4)
            .cast::<[u8; 4]>()
            .write_unaligned(v.map(|v| (v * 255.0).round() as u8)),
        16 => row
            .offset(x as isize * 8)
            .cast::<[u16; 4]>()
            .write_unaligned(v.map(|v| (v * 32768.0).round() as u16)),
        _ => row
            .offset(x as isize * 16)
            .cast::<[f32; 4]>()
            .write_unaligned(v.map(|v| v as f32)),
    }
}

/// "point": one bright pixel in the middle of black; "edge": the right half; "all":
/// everything; "beside": transparent but for an opaque part with another colour.
unsafe fn paint(w: &ae::PF_EffectWorld, bits: i32, picture: &str) {
    for y in 0..H {
        for x in 0..W {
            let v = match picture {
                "point" if (x, y) == (W / 2, H / 2) => [1.0, 1.0, 0.5, 0.25],
                "point" => [1.0, 0.0, 0.0, 0.0],
                "edge" if x >= W / 2 => [1.0, 1.0, 0.5, 0.25],
                "edge" => [1.0, 0.0, 0.0, 0.0],
                "all" => [1.0, 1.0, 0.5, 0.25],
                _ if (40..60).contains(&x) => [1.0, 1.0, 0.5, 0.25],
                _ => [0.0, 0.0, 0.0, 1.0],
            };
            put(w, bits, x, y, v);
        }
    }
}

/// The middle row (or column): alpha, red and blue of every pixel.
unsafe fn line(w: &ae::PF_EffectWorld, bits: i32, across: bool) -> String {
    let mut out = String::new();
    for i in 0..if across { W } else { H } {
        let (x, y) = if across { (i, H / 2) } else { (W / 2, i) };
        let row = w.data.cast::<u8>().offset(y as isize * w.rowbytes as isize);
        let v = match bits {
            8 => row
                .offset(x as isize * 4)
                .cast::<[u8; 4]>()
                .read_unaligned()
                .map(f64::from),
            16 => row
                .offset(x as isize * 8)
                .cast::<[u16; 4]>()
                .read_unaligned()
                .map(f64::from),
            _ => row
                .offset(x as isize * 16)
                .cast::<[f32; 4]>()
                .read_unaligned()
                .map(f64::from),
        };
        if bits == 32 {
            out += &format!("{:.6},{:.6},{:.6} ", v[0], v[1], v[3]);
        } else {
            out += &format!("{},{},{} ", v[0], v[1], v[3]);
        }
    }
    out
}
