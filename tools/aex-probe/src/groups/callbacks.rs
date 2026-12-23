//! `in_data->inter`, `in_data->utils` with `ansi` and `colorCB`, and the
//! suites that give the same functions: every function, with ordinary, edge
//! and wrong arguments. Nothing noted depends on where memory is.
//!
//! Called in a render (there are pixels then), with the frame's `in_data`.

// All of it is calls through the host's pointers.
#![allow(
    unsafe_op_in_unsafe_fn,
    clippy::missing_safety_doc,
    clippy::too_many_arguments
)]

use std::ffi::{CStr, c_char, c_void};
use std::ptr::{null, null_mut};

use after_effects_sys as ae;

use crate::Moment;

/// A callback the host may have left out: noted, and not called.
macro_rules! have {
    ($cx:expr, $name:expr, $slot:expr) => {
        match $slot {
            Some(f) => f,
            None => {
                $cx.note($name, "slot", 0, "null");
                return;
            }
        }
    };
}

const JUNK: i32 = -77_777;

pub fn ask(m: &mut Moment<'_>) {
    // (A SmartFX render has no list of parameters.)
    if m.renders() {
        // SAFETY: the host's callbacks, during its command.
        unsafe { run(m) }
    }
}

unsafe fn run(cx: &Moment<'_>) {
    crate::log::at(&format!("callbacks inter: {}", cx.condition()));
    inter(cx);
    // What does not depend on the frame is asked in the first scene only.
    if cx.case == Some(1) || cx.kind == crate::Kind::Legacy {
        always(cx);
    }
}

unsafe fn always(cx: &Moment<'_>) {
    type Part = (&'static str, unsafe fn(&Moment<'_>));
    // Last what a host might stop at.
    const PARTS: [Part; 16] = [
        ("ansi", ansi),
        ("color", color),
        ("handles", handles),
        ("small suites", small_suites),
        ("addresses", addresses),
        ("platform", platform),
        ("fills", fills),
        ("copies", copies),
        ("premultiplies", premultiplies),
        ("sampling", sampling),
        ("iterates", iterates),
        ("worlds", worlds),
        ("transfers", transfers),
        ("wrong", wrong),
        ("transforms", transforms),
        ("kernels", kernels),
    ];
    for (name, part) in PARTS {
        crate::log::at(&format!("callbacks {name}: {}", cx.condition()));
        part(cx);
    }
}

unsafe fn utils(cx: &Moment<'_>) -> &'static ae::_PF_UtilCallbacks {
    &*cx.i.utils
}

unsafe fn suite<T>(cx: &Moment<'_>, name: &CStr, version: i32) -> Option<&'static T> {
    let found = cx.suite::<T>(name.to_bytes_with_nul(), version.into());
    let err = found.as_ref().err().map_or(0, |e| *e as i32);
    let case = format!("{} {version}", name.to_string_lossy());
    cx.note(
        "AcquireSuite",
        &case,
        err,
        if err == 0 { "set" } else { "null" },
    );
    found.ok()
}

// ------------------------------------------------------------------- ansi

unsafe fn ansi(cx: &Moment<'_>) {
    let u = utils(cx);
    let values = [-2.5, -1.0, -0.3, 0.0, 0.5, 1.0, 2.0, 100.0, 1e10];
    macro_rules! one {
        ($table:expr, $owner:literal, [$($f:ident),*]) => {$(
            let name = concat!($owner, ".", stringify!($f));
            match $table.$f {
                Some(f) => {
                    for v in values {
                        cx.note(name, &format!("{v}"), 0, format!("{:e}", f(v)));
                    }
                }
                None => cx.note(name, "slot", 0, "null"),
            }
        )*};
    }
    macro_rules! two {
        ($table:expr, $owner:literal, [$($f:ident),*]) => {$(
            let name = concat!($owner, ".", stringify!($f));
            match $table.$f {
                Some(f) => {
                    for (a, b) in [(1.0, 2.0), (-5.5, 2.0), (0.0, 0.0), (3.0, 0.0), (-1.0, 0.5)] {
                        cx.note(name, &format!("{a} {b}"), 0, format!("{:e}", f(a, b)));
                    }
                }
                None => cx.note(name, "slot", 0, "null"),
            }
        )*};
    }
    macro_rules! texts {
        ($table:expr, $owner:literal) => {{
            let mut out = [0 as c_char; 128];
            match $table.sprintf {
                Some(f) => {
                    let n = f(
                        out.as_mut_ptr(),
                        c"%d|%5.2f|%s|%c|%x|%05d|%%".as_ptr(),
                        -42i32,
                        3.14159f64,
                        c"text".as_ptr(),
                        i32::from(b'Q'),
                        255i32,
                        7i32,
                    );
                    let text = CStr::from_ptr(out.as_ptr()).to_string_lossy();
                    cx.note(concat!($owner, ".sprintf"), "mixed", n, text);
                }
                None => cx.note(concat!($owner, ".sprintf"), "slot", 0, "null"),
            }
            match $table.strcpy {
                Some(f) => {
                    let to = out.as_mut_ptr();
                    let back = f(to, c"copied".as_ptr()) == to;
                    let text = CStr::from_ptr(out.as_ptr()).to_string_lossy();
                    cx.note(
                        concat!($owner, ".strcpy"),
                        "six",
                        0,
                        format!("{text} {back}"),
                    );
                }
                None => cx.note(concat!($owner, ".strcpy"), "slot", 0, "null"),
            }
        }};
    }
    one!(
        u.ansi,
        "utils.ansi",
        [
            atan, ceil, cos, exp, fabs, floor, log, log10, sin, sqrt, tan, asin, acos
        ]
    );
    two!(u.ansi, "utils.ansi", [atan2, fmod, hypot, pow]);
    texts!(u.ansi, "utils.ansi");
    if let Some(s) = suite::<ae::PF_ANSICallbacksSuite1>(cx, c"PF ANSI Suite", 1) {
        one!(
            s,
            "PF ANSI Suite",
            [
                atan, ceil, cos, exp, fabs, floor, log, log10, sin, sqrt, tan, asin, acos
            ]
        );
        two!(s, "PF ANSI Suite", [atan2, fmod, hypot, pow]);
        texts!(s, "PF ANSI Suite");
    }
}

// ------------------------------------------------------------------ color

/// Red, green and blue in 8 bits; deeper pixels have the same colours.
const COLORS: [[u8; 3]; 16] = [
    [0, 0, 0],
    [255, 255, 255],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [0, 255, 255],
    [255, 0, 255],
    [127, 127, 127],
    [128, 128, 128],
    [1, 2, 3],
    [200, 100, 50],
    [10, 250, 130],
    [254, 0, 1],
    [17, 17, 18],
    [90, 200, 90],
];

/// HLS and YIQ to go back from, in fixed point, some past their range.
const BACK: [[i32; 3]; 9] = [
    [0, 32768, 65536],
    [21845, 32768, 65536],
    [43690, 16384, 32768],
    [65536, 32768, 65536],
    [-10000, 32768, 65536],
    [80000, 70000, 65536],
    [30000, 40000, 0],
    [30000, 40000, 90000],
    [30000, -500, -500],
];

unsafe fn color(cx: &Moment<'_>) {
    let me = cx.i.effect_ref;
    macro_rules! table {
        ($t:expr, $owner:literal, $pixel:expr, $show:expr, $answer:ty) => {{
            let t = $t;
            for c in COLORS {
                let case = format!("{} {} {}", c[0], c[1], c[2]);
                macro_rules! three {
                    ($f:ident) => {
                        if let Some(f) = t.$f {
                            let (mut p, mut out) = ($pixel(c), [JUNK; 3]);
                            let err = f(me, &mut p, out.as_mut_ptr());
                            cx.note(
                                concat!($owner, ".", stringify!($f)),
                                &case,
                                err,
                                format!("{out:?}"),
                            );
                        } else {
                            cx.note(concat!($owner, ".", stringify!($f)), "slot", 0, "null");
                        }
                    };
                }
                macro_rules! answer {
                    ($f:ident) => {
                        if let Some(f) = t.$f {
                            let (mut p, mut out) = ($pixel(c), JUNK as $answer);
                            let err = f(me, &mut p, &mut out);
                            cx.note(concat!($owner, ".", stringify!($f)), &case, err, out);
                        } else {
                            cx.note(concat!($owner, ".", stringify!($f)), "slot", 0, "null");
                        }
                    };
                }
                three!(RGBtoHLS);
                three!(RGBtoYIQ);
                answer!(Luminance);
                answer!(Hue);
                answer!(Lightness);
                answer!(Saturation);
            }
            for from in BACK {
                let case = format!("{from:?}");
                macro_rules! back {
                    ($f:ident) => {
                        if let Some(f) = t.$f {
                            let (mut v, mut p) = (from, $pixel([9, 9, 9]));
                            let err = f(me, v.as_mut_ptr(), &mut p);
                            let left = if v == from { "" } else { " input changed" };
                            let out = format!("{}{left}", $show(&p));
                            cx.note(concat!($owner, ".", stringify!($f)), &case, err, out);
                        }
                    };
                }
                back!(HLStoRGB);
                back!(YIQtoRGB);
            }
        }};
    }
    let u = utils(cx);
    let p8 = |c: [u8; 3]| ae::PF_Pixel {
        alpha: 128,
        red: c[0],
        green: c[1],
        blue: c[2],
    };
    let s8 = |p: &ae::PF_Pixel| format!("{} {} {} {}", p.alpha, p.red, p.green, p.blue);
    table!(u.colorCB, "utils.colorCB", p8, s8, i32);
    if let Some(s) = suite::<ae::PF_ColorCallbacksSuite1>(cx, c"PF Color Suite", 1) {
        table!(s, "PF Color Suite", p8, s8, i32);
    }
    let deep = |v: u8| ((u32::from(v) * 32768 + 127) / 255) as u16;
    let p16 = |c: [u8; 3]| ae::PF_Pixel16 {
        alpha: 16384,
        red: deep(c[0]),
        green: deep(c[1]),
        blue: deep(c[2]),
    };
    let s16 = |p: &ae::PF_Pixel16| format!("{} {} {} {}", p.alpha, p.red, p.green, p.blue);
    if let Some(s) = suite::<ae::PF_ColorCallbacks16Suite1>(cx, c"PF Color16 Suite", 1) {
        table!(s, "PF Color16 Suite", p16, s16, i32);
    }
    let pf = |c: [u8; 3]| ae::PF_PixelFloat {
        alpha: 0.5,
        red: f32::from(c[0]) / 255.0,
        green: f32::from(c[1]) / 255.0,
        blue: f32::from(c[2]) / 255.0,
    };
    let sf =
        |p: &ae::PF_PixelFloat| format!("{:.5} {:.5} {:.5} {:.5}", p.alpha, p.red, p.green, p.blue);
    if let Some(s) = suite::<ae::PF_ColorCallbacksFloatSuite1>(cx, c"PF ColorFloat Suite", 1) {
        table!(s, "PF ColorFloat Suite", pf, sf, f32);
    }
}

// ---------------------------------------------------------------- handles

unsafe fn handles(cx: &Moment<'_>) {
    let u = utils(cx);
    let new = have!(cx, "utils.host_new_handle", u.host_new_handle);
    let lock = have!(cx, "utils.host_lock_handle", u.host_lock_handle);
    let unlock = have!(cx, "utils.host_unlock_handle", u.host_unlock_handle);
    let dispose = have!(cx, "utils.host_dispose_handle", u.host_dispose_handle);
    let size = have!(cx, "utils.host_get_handle_size", u.host_get_handle_size);
    let resize = have!(cx, "utils.host_resize_handle", u.host_resize_handle);
    for bytes in [0u64, 1, 10, 16, 4097] {
        let mut h = new(bytes);
        if h.is_null() {
            cx.note("utils.host_new_handle", &format!("{bytes}"), 0, "null");
            continue;
        }
        let at = lock(h).cast::<u8>();
        let zero = !at.is_null()
            && bytes > 0
            && std::slice::from_raw_parts(at, bytes as usize)
                .iter()
                .all(|b| *b == 0);
        cx.note(
            "utils.host_new_handle",
            &format!("{bytes}"),
            0,
            format!(
                "size {} data {} zeroed {zero} aligned16 {} direct {}",
                size(h),
                if at.is_null() { "null" } else { "given" },
                at.addr() % 16 == 0,
                // The first field of what a handle points at is its data, as
                // `*(T**)handle` in many plug-ins expects.
                *h.cast::<*mut u8>() == at,
            ),
        );
        cx.note(
            "utils.host_lock_handle",
            &format!("{bytes} twice"),
            0,
            lock(h).cast::<u8>() == at,
        );
        unlock(h);
        unlock(h);
        if bytes >= 10 {
            for i in 0..10 {
                at.add(i).write(i as u8 + 1);
            }
        }
        for now in [bytes + 100, 5, 0] {
            let err = resize(now, &mut h);
            let at = lock(h).cast::<u8>();
            let keep = (bytes.min(now) as usize).min(10);
            let kept = (0..keep).all(|i| bytes < 10 || at.add(i).read() == i as u8 + 1);
            cx.note(
                "utils.host_resize_handle",
                &format!("{bytes} to {now}"),
                err,
                format!("size {} kept {kept}", size(h)),
            );
            unlock(h);
        }
        dispose(h);
    }
}

// ----------------------------------------------------------- small suites

/// Suites of a few functions that installed plug-ins use in a render.
unsafe fn small_suites(cx: &Moment<'_>) {
    let me = cx.i.effect_ref;
    if let Some(s) = suite::<ae::PF_HandleSuite1>(cx, c"PF Handle Suite", 2) {
        let u = utils(cx);
        let same = [
            (
                "host_new_handle",
                s.host_new_handle.map(|f| f as *const () as usize)
                    == u.host_new_handle.map(|f| f as *const () as usize),
            ),
            (
                "host_lock_handle",
                s.host_lock_handle.map(|f| f as *const () as usize)
                    == u.host_lock_handle.map(|f| f as *const () as usize),
            ),
            (
                "host_dispose_handle",
                s.host_dispose_handle.map(|f| f as *const () as usize)
                    == u.host_dispose_handle.map(|f| f as *const () as usize),
            ),
        ];
        for (name, same) in same {
            cx.note(
                &format!("PF Handle Suite.{name}"),
                "the function of utils",
                0,
                same,
            );
        }
        if let (Some(new), Some(lock), Some(unlock), Some(size), Some(dispose)) = (
            s.host_new_handle,
            s.host_lock_handle,
            s.host_unlock_handle,
            s.host_get_handle_size,
            s.host_dispose_handle,
        ) {
            for bytes in [0u64, 7, 5000] {
                let h = new(bytes);
                let case = format!("{bytes}");
                if h.is_null() {
                    cx.note("PF Handle Suite.host_new_handle", &case, 0, "null");
                    continue;
                }
                let at = lock(h);
                let value = format!("size {} data {}", size(h), crate::moment::null(at));
                cx.note("PF Handle Suite.host_new_handle", &case, 0, value);
                cx.note("PF Handle Suite.host_lock_handle", &case, 0, lock(h) == at);
                unlock(h);
                unlock(h);
                dispose(h);
            }
            cx.note(
                "PF Handle Suite.host_get_handle_size",
                "no handle",
                0,
                size(null_mut()),
            );
            cx.note(
                "PF Handle Suite.host_lock_handle",
                "no handle",
                0,
                crate::moment::null(lock(null_mut())),
            );
        }
    }
    // (Version 6 is the bindings' fourth.)
    if let Some(s) = suite::<ae::PFAppSuite4>(cx, c"PF AE App Suite", 6)
        && let Some(f) = s.PF_IsRenderEngine
    {
        let mut engine = 9;
        let err = f(&mut engine);
        cx.note("PF AE App Suite.PF_IsRenderEngine", "", err, engine);
    }
    if let Some(s) = suite::<ae::PF_ColorParamSuite1>(cx, c"PF ColorParamSuite", 1)
        && let Some(f) = s.PF_GetFloatingPointColorFromColorDef
    {
        for index in [crate::params::COLOR, crate::params::FLOAT] {
            let told = cx.param(index, |p| {
                let mut c = ae::PF_PixelFloat {
                    alpha: -1.0,
                    red: -1.0,
                    green: -1.0,
                    blue: -1.0,
                };
                let err = f(me, p, &mut c);
                (
                    err,
                    format!("{:.6} {:.6} {:.6} {:.6}", c.alpha, c.red, c.green, c.blue),
                )
            });
            if let Some((err, value)) = told {
                let case = if index == crate::params::COLOR {
                    "a color"
                } else {
                    "a number"
                };
                cx.note(
                    "PF ColorParamSuite.PF_GetFloatingPointColorFromColorDef",
                    case,
                    err,
                    value,
                );
            }
        }
    }
    if let Some(s) = suite::<ae::PF_AdvAppSuite1>(cx, c"PF AE Adv App Suite", 1)
        && let Some(f) = s.PF_InfoDrawText3Plus
    {
        let (a, b) = (c"one".as_ptr(), c"two".as_ptr());
        cx.note(
            "PF AE Adv App Suite.PF_InfoDrawText3Plus",
            "",
            f(a, b, a, b, a),
            "",
        );
        let none = f(null(), null(), null(), null(), null());
        cx.note(
            "PF AE Adv App Suite.PF_InfoDrawText3Plus",
            "nothing",
            none,
            "",
        );
    }
    if let Some(s) = suite::<ae::PF_EffectUISuite1>(cx, c"PF Effect UI Suite", 1)
        && let Some(f) = s.PF_SetOptionsButtonName
    {
        let err = f(me, c"Name".as_ptr());
        cx.note(
            "PF Effect UI Suite.PF_SetOptionsButtonName",
            "in a render",
            err,
            "",
        );
    }
    // The comp the color suite is asked about is the effect's.
    let mut comp: ae::AEGP_CompH = null_mut();
    if let (Some(i), Some(l)) = (
        suite::<ae::AEGP_PFInterfaceSuite1>(cx, c"AEGP PF Interface Suite", 1),
        suite::<ae::AEGP_LayerSuite7>(cx, c"AEGP Layer Suite", 13),
    ) && let (Some(layer), Some(parent)) = (i.AEGP_GetEffectLayer, l.AEGP_GetLayerParentComp)
    {
        let mut h: ae::AEGP_LayerH = null_mut();
        if layer(me, &mut h) == 0 && !h.is_null() {
            parent(h, &mut comp);
        }
    }
    // (Version 3 is the bindings' second.)
    if let Some(s) = suite::<ae::AEGP_ColorSettingsSuite2>(cx, c"PF Color Settings Suite", 3)
        && let (Some(new), Some(gamma), Some(dispose)) = (
            s.AEGP_GetNewWorkingSpaceColorProfile,
            s.AEGP_GetColorProfileApproximateGamma,
            s.AEGP_DisposeColorProfile,
        )
        && !comp.is_null()
    {
        const OWNER: &str = "PF Color Settings Suite";
        let mut profile: ae::AEGP_ColorProfileP = null_mut();
        let err = new(0, comp, &mut profile);
        let has = crate::moment::null(profile);
        cx.note(
            &format!("{OWNER}.AEGP_GetNewWorkingSpaceColorProfile"),
            "",
            err,
            has,
        );
        if !profile.is_null() {
            let mut g = -1.0;
            let err = gamma(profile, &mut g);
            cx.note(
                &format!("{OWNER}.AEGP_GetColorProfileApproximateGamma"),
                "",
                err,
                g,
            );
            let err = dispose(profile);
            cx.note(&format!("{OWNER}.AEGP_DisposeColorProfile"), "", err, "");
        }
    }
}

// ----------------------------------------------------------------- worlds

fn told(w: &ae::PF_EffectWorld) -> String {
    let e = &w.extent_hint;
    format!(
        "{}x{} row {} flags {:#x} extent {},{},{},{} aspect {}/{} origin {},{} data {} aligned16 {} dephault {} params {}",
        w.width,
        w.height,
        w.rowbytes,
        w.world_flags,
        e.left,
        e.top,
        e.right,
        e.bottom,
        w.pix_aspect_ratio.num,
        w.pix_aspect_ratio.den,
        w.origin_x,
        w.origin_y,
        if w.data.is_null() { "null" } else { "given" },
        w.data.addr() % 16 == 0,
        w.dephault,
        if w.platform_ref.is_null() {
            "no ref"
        } else {
            "ref"
        },
    )
}

unsafe fn worlds(cx: &Moment<'_>) {
    let u = utils(cx);
    let me = cx.i.effect_ref;
    let new = have!(cx, "utils.new_world", u.new_world);
    let dispose = have!(cx, "utils.dispose_world", u.dispose_world);
    let sizes = [(1, 1), (3, 2), (17, 5), (100, 100), (0, 5), (5, 0), (-3, 4)];
    let clear = ae::PF_NewWorldFlag_CLEAR_PIXELS as i32;
    let deep = ae::PF_NewWorldFlag_DEEP_PIXELS as i32;
    for flags in [0, clear, deep, clear | deep] {
        for (w, h) in sizes {
            let mut world: ae::PF_EffectWorld = std::mem::zeroed();
            let err = new(me, w, h, flags, &mut world);
            let case = format!("{w}x{h} flags {flags}");
            cx.note("utils.new_world", &case, err, told(&world));
            if err != 0 || world.data.is_null() {
                continue;
            }
            if flags & clear != 0 {
                let bytes = world.rowbytes as usize * world.height as usize;
                let all = std::slice::from_raw_parts(world.data.cast::<u8>(), bytes);
                let zero = all.iter().all(|b| *b == 0);
                cx.note("utils.new_world", &format!("{case} cleared"), 0, zero);
            }
            let (mut p8, mut p16) = (null_mut(), null_mut());
            if let Some(f) = u.get_pixel_data8 {
                let err = f(&mut world, null_mut(), &mut p8);
                let same = p8.addr() == world.data.addr();
                let what = format!("null {} same {same}", p8.is_null());
                cx.note("utils.get_pixel_data8", &case, err, what);
            }
            if let Some(f) = u.get_pixel_data16 {
                let err = f(&mut world, null_mut(), &mut p16);
                let same = p16.addr() == world.data.addr();
                let what = format!("null {} same {same}", p16.is_null());
                cx.note("utils.get_pixel_data16", &case, err, what);
            }
            let err = dispose(me, &mut world);
            cx.note("utils.dispose_world", &case, err, told(&world));
        }
    }
    let Some(s) = suite::<ae::PF_WorldSuite2>(cx, c"PF World Suite", 2) else {
        return;
    };
    let (Some(new), Some(dispose), Some(format)) =
        (s.PF_NewWorld, s.PF_DisposeWorld, s.PF_GetPixelFormat)
    else {
        return;
    };
    for (name, f) in [
        ("ARGB32", ae::PF_PixelFormat_ARGB32),
        ("ARGB64", ae::PF_PixelFormat_ARGB64),
        ("ARGB128", ae::PF_PixelFormat_ARGB128),
        ("invalid", ae::PF_PixelFormat_INVALID),
    ] {
        for (w, h) in sizes {
            let mut world: ae::PF_EffectWorld = std::mem::zeroed();
            let err = new(me, w, h, 1, f as _, &mut world);
            let case = format!("{w}x{h} {name}");
            cx.note("PF World Suite.PF_NewWorld", &case, err, told(&world));
            if err != 0 || world.data.is_null() {
                continue;
            }
            let mut is: ae::PF_PixelFormat = 0;
            let err = format(&world, &mut is);
            cx.note(
                "PF World Suite.PF_GetPixelFormat",
                &case,
                err,
                is == f as ae::PF_PixelFormat,
            );
            // One the plug-in copied and changed itself.
            let mut own = world;
            own.width /= 2;
            let err = format(&own, &mut is);
            let case = format!("{case} a part");
            cx.note(
                "PF World Suite.PF_GetPixelFormat",
                &case,
                err,
                is == f as ae::PF_PixelFormat,
            );
            let err = dispose(me, &mut world);
            cx.note("PF World Suite.PF_DisposeWorld", &case, err, told(&world));
        }
    }
    if !cx.params.is_null() {
        let input = told(&(**cx.params).u.ld);
        cx.note("PF_LayerDef", "input of this command", 0, input);
    }
}

// -------------------------------------------------------------- addresses

unsafe fn addresses(cx: &Moment<'_>) {
    let u = utils(cx);
    let me = cx.i.effect_ref;
    let get = have!(cx, "utils.get_callback_addr", u.get_callback_addr);
    let c = &u.colorCB;
    macro_rules! at {
        ($($name:literal: $f:expr),* $(,)?) => {
            [$(($name, $f.map_or(0, |f| f as *const () as usize))),*]
        };
    }
    let known = at![
        "begin_sampling": u.begin_sampling, "subpixel_sample": u.subpixel_sample,
        "area_sample": u.area_sample, "end_sampling": u.end_sampling,
        "composite_rect": u.composite_rect, "blend": u.blend, "convolve": u.convolve,
        "copy": u.copy, "fill": u.fill, "gaussian_kernel": u.gaussian_kernel,
        "iterate": u.iterate, "premultiply": u.premultiply,
        "premultiply_color": u.premultiply_color, "RGBtoHLS": c.RGBtoHLS,
        "HLStoRGB": c.HLStoRGB, "RGBtoYIQ": c.RGBtoYIQ, "YIQtoRGB": c.YIQtoRGB,
        "Luminance": c.Luminance, "Hue": c.Hue, "Lightness": c.Lightness,
        "Saturation": c.Saturation, "new_world": u.new_world,
        "dispose_world": u.dispose_world, "iterate_origin": u.iterate_origin,
        "iterate_lut": u.iterate_lut, "transfer_rect": u.transfer_rect,
        "transform_world": u.transform_world,
        "iterate_origin_non_clip_src": u.iterate_origin_non_clip_src,
        "iterate_generic": u.iterate_generic, "subpixel_sample16": u.subpixel_sample16,
        "area_sample16": u.area_sample16, "fill16": u.fill16,
        "premultiply_color16": u.premultiply_color16, "iterate16": u.iterate16,
        "iterate_origin16": u.iterate_origin16,
        "iterate_origin_non_clip_src16": u.iterate_origin_non_clip_src16,
    ];
    for (name, f) in &known {
        cx.note(
            &format!("utils.{name}"),
            "slot",
            0,
            if *f == 0 { "null" } else { "given" },
        );
    }
    for (name, null) in [
        ("app", u.app.is_none()),
        (
            "get_batch_func_is_deprecated",
            u.get_batch_func_is_deprecated.is_null(),
        ),
    ] {
        cx.note(
            &format!("utils.{name}"),
            "slot",
            0,
            if null { "null" } else { "given" },
        );
    }
    // Those of the suites, for the numbers the callbacks have no name for.
    let mut known: Vec<(String, usize)> = known.map(|(n, f)| (n.to_owned(), f)).into();
    for (name, version, functions) in [
        (&ae::kPFSampling8Suite[..], 1, 6),
        (ae::kPFSampling16Suite, 1, 6),
        (ae::kPFSamplingFloatSuite, 1, 6),
        (ae::kPFIterate8Suite, 1, 5),
        (ae::kPFIterate16Suite, 1, 5),
        (ae::kPFIterateFloatSuite, 1, 5),
        (ae::kPFWorldTransformSuite, 1, 7),
        (ae::kPFFillMatteSuite, 2, 6),
    ] {
        if let Ok(table) = cx.suite::<usize>(name, version) {
            let suite = String::from_utf8_lossy(&name[..name.len() - 1]).into_owned();
            for slot in 0..functions {
                let f = *std::ptr::from_ref(table).add(slot);
                known.push((format!("{suite} #{slot}"), f));
            }
        }
    }
    for quality in [ae::PF_Quality_LO as i32, ae::PF_Quality_HI as i32] {
        // (CC Cross Blur asks for -2.)
        for which in -8..64 {
            let mut f: ae::PF_CallbackFunc = std::mem::transmute(1usize);
            let err = get(me, quality as _, 0, which, &mut f);
            let f = std::mem::transmute::<ae::PF_CallbackFunc, usize>(f);
            let is = match f {
                0 => "null",
                1 => "untouched",
                f => known
                    .iter()
                    .find(|(_, k)| *k == f)
                    .map_or("another", |(n, _)| n.as_str()),
            };
            let case = format!("{which} quality {quality}");
            cx.note("utils.get_callback_addr", &case, err, is);
        }
    }
}

unsafe fn platform(cx: &Moment<'_>) {
    let u = utils(cx);
    let me = cx.i.effect_ref;
    let get = have!(cx, "utils.get_platform_data", u.get_platform_data);
    for which in 0..12 {
        // Room for the longest path there is, and more.
        let mut whole_words = [0xAAAA_AAAA_AAAA_AAAAu64; 1024];
        let err = get(me, which, whole_words.as_mut_ptr().cast());
        let room: Vec<u8> = whole_words.iter().flat_map(|w| w.to_ne_bytes()).collect();
        let whole = |v: &[u8]| v.iter().all(|b| *b == 0xAA);
        let units: Vec<u16> = room
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let wide =
            String::from_utf16_lossy(&units[..units.iter().position(|c| *c == 0).unwrap_or(0)]);
        let narrow = room.iter().position(|b| *b == 0).unwrap_or(0);
        let narrow = String::from_utf8_lossy(&room[..narrow]).into_owned();
        let end = |s: &str| {
            let name = s
                .rsplit(['/', '\\', ':'])
                .next()
                .unwrap_or_default()
                .to_owned();
            let kind = ["/", "\\", ":"]
                .iter()
                .find(|c| s.contains(**c))
                .unwrap_or(&"none");
            format!(
                "ends {name} separator {kind} begins with one {}",
                s.starts_with(kind)
            )
        };
        let what = if whole(&room) {
            "untouched".to_owned()
        } else if wide.chars().count() > 4 && wide.is_ascii() {
            format!("wide {}", end(&wide))
        } else if narrow.len() > 4 {
            format!("narrow {}", end(&narrow))
        } else {
            let pointer = usize::from_ne_bytes(room[..8].try_into().unwrap());
            format!("pointer {}", if pointer == 0 { "null" } else { "given" })
        };
        cx.note("utils.get_platform_data", &format!("{which}"), err, what);
    }
}

// ------------------------------------------------------ pixels to work on

/// An 8 by 6 picture with every channel different, and transparent, half and
/// opaque pixels.
struct Picture {
    world: ae::PF_EffectWorld,
    deep: bool,
}

impl Picture {
    unsafe fn new(cx: &Moment<'_>, w: i32, h: i32, deep: bool, fill: bool) -> Option<Picture> {
        let mut world: ae::PF_EffectWorld = std::mem::zeroed();
        let flags = if deep {
            ae::PF_NewWorldFlag_DEEP_PIXELS
        } else {
            0
        };
        let flags = flags | ae::PF_NewWorldFlag_CLEAR_PIXELS;
        let err = utils(cx).new_world?(cx.i.effect_ref, w, h, flags as _, &mut world);
        if err != 0 || world.data.is_null() {
            return None;
        }
        let mut made = Picture { world, deep };
        if fill {
            for y in 0..h {
                for x in 0..w {
                    let alpha = [255, 128, 64, 0][((x + y) % 4) as usize];
                    let c = [
                        alpha,
                        (x * 30) as u8,
                        (y * 40) as u8,
                        ((x * 7 + y * 13) % 256) as u8,
                    ];
                    // Premultiplied, as every world is.
                    let c = [c[0], c[1], c[2], c[3]].map(|v| v.min(alpha));
                    made.set(x, y, c);
                }
            }
        }
        Some(made)
    }

    unsafe fn set(&mut self, x: i32, y: i32, c: [u8; 4]) {
        let row = self
            .world
            .data
            .cast::<u8>()
            .offset(y as isize * self.world.rowbytes as isize);
        match self.deep {
            false => row.cast::<[u8; 4]>().offset(x as isize).write_unaligned(c),
            true => {
                let c = c.map(|v| ((u32::from(v) * 32768 + 127) / 255) as u16);
                row.cast::<[u16; 4]>().offset(x as isize).write_unaligned(c);
            }
        }
    }

    unsafe fn text(&self) -> String {
        let mut out = String::new();
        for y in 0..self.world.height {
            let row = self
                .world
                .data
                .cast::<u8>()
                .offset(y as isize * self.world.rowbytes as isize);
            for x in 0..self.world.width {
                match self.deep {
                    false => {
                        let c = row.cast::<[u8; 4]>().offset(x as isize).read_unaligned();
                        out += &format!("{:02x}{:02x}{:02x}{:02x} ", c[0], c[1], c[2], c[3]);
                    }
                    true => {
                        let c = row.cast::<[u16; 4]>().offset(x as isize).read_unaligned();
                        out += &format!("{:x},{:x},{:x},{:x} ", c[0], c[1], c[2], c[3]);
                    }
                }
            }
            out.push('/');
        }
        out
    }

    unsafe fn free(mut self, cx: &Moment<'_>) {
        if let Some(f) = utils(cx).dispose_world {
            f(cx.i.effect_ref, &mut self.world);
        }
    }
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> ae::PF_Rect {
    ae::PF_Rect {
        left,
        top,
        right,
        bottom,
    }
}

const ONE: i32 = 65536;

unsafe fn sampling(cx: &Moment<'_>) {
    let u = utils(cx);
    let me = cx.i.effect_ref;
    let mut params: ae::PF_SampPB = std::mem::zeroed();
    let begin = have!(cx, "utils.begin_sampling", u.begin_sampling);
    let end = have!(cx, "utils.end_sampling", u.end_sampling);
    let points = [
        (0, 0),
        (ONE, 2 * ONE),
        (ONE / 2, 0),
        (ONE / 2, ONE / 2),
        (3 * ONE + ONE / 4, 2 * ONE + ONE * 3 / 4),
        (7 * ONE, 5 * ONE),
        (7 * ONE + ONE / 2, 5 * ONE),
        (-ONE / 2, 0),
        (-ONE, 0),
        (8 * ONE, 0),
        (4 * ONE + 1, 3 * ONE),
        (4 * ONE + ONE / 2 - 1, 3 * ONE),
        (100 * ONE, 100 * ONE),
    ];
    for deep in [false, true] {
        let Some(mut picture) = Picture::new(cx, 8, 6, deep, true) else {
            continue;
        };
        params.src = &mut picture.world;
        let bits = if deep { 16 } else { 8 };
        for quality in [ae::PF_Quality_LO, ae::PF_Quality_HI] {
            let q = quality as i32;
            let err = begin(me, q as _, 0, &mut params);
            cx.note(
                "utils.begin_sampling",
                &format!("quality {q} {bits} bit"),
                err,
                "",
            );
            macro_rules! sample {
                ($f:ident, $pixel:ty, $x:expr, $y:expr, $case:expr) => {
                    if let Some(f) = u.$f {
                        let mut out: $pixel = std::mem::zeroed();
                        let err = f(me, $x, $y, &params, &mut out);
                        let v = format!("{} {} {} {}", out.alpha, out.red, out.green, out.blue);
                        cx.note(concat!("utils.", stringify!($f)), &$case, err, v);
                    }
                };
            }
            for (x, y) in points {
                let case = format!(
                    "{} {} quality {q}",
                    f64::from(x) / 65536.0,
                    f64::from(y) / 65536.0
                );
                if deep {
                    sample!(subpixel_sample16, ae::PF_Pixel16, x, y, case);
                } else {
                    sample!(subpixel_sample, ae::PF_Pixel, x, y, case);
                }
                for (rx, ry) in [(ONE / 2, ONE / 2), (ONE, ONE), (2 * ONE, ONE / 4), (0, 0)] {
                    params.x_radius = rx;
                    params.y_radius = ry;
                    params.area = ((i64::from(2 * rx) * i64::from(2 * ry)) >> 16) as i32;
                    let case = format!(
                        "{case} radius {} {}",
                        f64::from(rx) / 65536.0,
                        f64::from(ry) / 65536.0
                    );
                    if deep {
                        sample!(area_sample16, ae::PF_Pixel16, x, y, case);
                    } else {
                        sample!(area_sample, ae::PF_Pixel, x, y, case);
                    }
                }
            }
            let err = end(me, q as _, 0, &mut params);
            cx.note(
                "utils.end_sampling",
                &format!("quality {q} {bits} bit"),
                err,
                "",
            );
        }
        picture.free(cx);
    }
}

/// The areas a function that takes one is tried with.
fn areas() -> [(&'static str, Option<ae::PF_Rect>); 6] {
    [
        ("all", None),
        ("inside", Some(rect(2, 1, 5, 4))),
        ("past the edges", Some(rect(-3, -2, 20, 3))),
        ("outside", Some(rect(50, 50, 60, 60))),
        ("empty", Some(rect(3, 3, 3, 3))),
        ("inverted", Some(rect(5, 4, 2, 1))),
    ]
}

unsafe fn fills(cx: &Moment<'_>) {
    let u = utils(cx);
    let me = cx.i.effect_ref;
    for (area, r) in areas() {
        let r = r.as_ref().map_or(null(), |r| r as *const _);
        for color in [true, false] {
            let case = format!("{area} {}", if color { "color" } else { "no color" });
            if let (Some(f), Some(mut p)) = (u.fill, Picture::new(cx, 8, 6, false, true)) {
                let c = ae::PF_Pixel {
                    alpha: 100,
                    red: 200,
                    green: 30,
                    blue: 7,
                };
                let err = f(me, if color { &c } else { null() }, r, &mut p.world);
                cx.note("utils.fill", &case, err, p.text());
                p.free(cx);
            }
            if let (Some(f), Some(mut p)) = (u.fill16, Picture::new(cx, 8, 6, true, true)) {
                let c = ae::PF_Pixel16 {
                    alpha: 10000,
                    red: 20000,
                    green: 300,
                    blue: 70,
                };
                let err = f(me, if color { &c } else { null() }, r, &mut p.world);
                cx.note("utils.fill16", &case, err, p.text());
                p.free(cx);
            }
        }
    }
}

unsafe fn copies(cx: &Moment<'_>) {
    let u = utils(cx);
    let me = cx.i.effect_ref;
    let copy = have!(cx, "utils.copy", u.copy);
    let blend = have!(cx, "utils.blend", u.blend);
    let cases = [
        ("whole", None, None),
        ("a part", Some(rect(1, 1, 4, 3)), Some(rect(2, 2, 5, 4))),
        ("larger", Some(rect(0, 0, 4, 3)), Some(rect(0, 0, 8, 6))),
        ("smaller", Some(rect(0, 0, 8, 6)), Some(rect(1, 1, 5, 4))),
        (
            "past the source",
            Some(rect(-2, -1, 6, 5)),
            Some(rect(0, 0, 8, 6)),
        ),
        (
            "past the target",
            Some(rect(0, 0, 4, 4)),
            Some(rect(6, 4, 10, 8)),
        ),
        ("no target", Some(rect(1, 1, 4, 3)), None),
        ("no source", None, Some(rect(1, 1, 4, 3))),
    ];
    for deep in [false, true] {
        for (case, mut from, mut to) in cases {
            for (tw, th) in [(8, 6), (5, 4)] {
                let (Some(mut a), Some(mut b)) = (
                    Picture::new(cx, 8, 6, deep, true),
                    Picture::new(cx, tw, th, deep, false),
                ) else {
                    continue;
                };
                let ptr =
                    |r: &mut Option<ae::PF_Rect>| r.as_mut().map_or(null_mut(), |r| r as *mut _);
                let err = copy(me, &mut a.world, &mut b.world, ptr(&mut from), ptr(&mut to));
                let case = format!("{case} to {tw}x{th} deep {deep}");
                cx.note("utils.copy", &case, err, b.text());
                a.free(cx);
                b.free(cx);
            }
        }
        for ratio in [-ONE / 2, 0, ONE / 4, ONE / 2, ONE, ONE * 3 / 2] {
            for (sw, sh) in [(8, 6), (5, 4)] {
                let (Some(a), Some(mut b), Some(mut to)) = (
                    Picture::new(cx, 8, 6, deep, true),
                    Picture::new(cx, sw, sh, deep, false),
                    Picture::new(cx, 8, 6, deep, false),
                ) else {
                    continue;
                };
                for x in 0..sw {
                    b.set(x, 1, [255, 200, 100, 50]);
                }
                let err = blend(me, &a.world, &b.world, ratio, &mut to.world);
                let case = format!("{} with {sw}x{sh} deep {deep}", f64::from(ratio) / 65536.0);
                cx.note("utils.blend", &case, err, to.text());
                a.free(cx);
                b.free(cx);
                to.free(cx);
            }
        }
    }
}

unsafe fn premultiplies(cx: &Moment<'_>) {
    let u = utils(cx);
    let me = cx.i.effect_ref;
    for deep in [false, true] {
        for forward in [0, 1, 2] {
            let case = format!("forward {forward} deep {deep}");
            if let (Some(f), Some(mut p)) = (u.premultiply, Picture::new(cx, 8, 6, deep, true)) {
                let err = f(me, forward, &mut p.world);
                cx.note("utils.premultiply", &case, err, p.text());
                p.free(cx);
            }
            let (Some(mut a), Some(mut b)) = (
                Picture::new(cx, 8, 6, deep, true),
                Picture::new(cx, 8, 6, deep, false),
            ) else {
                continue;
            };
            if deep {
                if let Some(f) = u.premultiply_color16 {
                    let c = ae::PF_Pixel16 {
                        alpha: 32768,
                        red: 20000,
                        green: 300,
                        blue: 70,
                    };
                    let err = f(me, &mut a.world, &c, forward, &mut b.world);
                    cx.note("utils.premultiply_color16", &case, err, b.text());
                }
            } else if let Some(f) = u.premultiply_color {
                let c = ae::PF_Pixel {
                    alpha: 255,
                    red: 200,
                    green: 30,
                    blue: 7,
                };
                let err = f(me, &mut a.world, &c, forward, &mut b.world);
                cx.note("utils.premultiply_color", &case, err, b.text());
            }
            a.free(cx);
            b.free(cx);
        }
    }
}

unsafe fn mode(xfer: i32, opacity: u8, rgb_only: bool) -> ae::PF_CompositeMode {
    let mut m: ae::PF_CompositeMode = std::mem::zeroed();
    m.xfer = xfer as _;
    m.rand_seed = 7;
    m.opacity = opacity;
    m.opacitySu = ((u32::from(opacity) * 32768 + 127) / 255) as _;
    m.rgb_only = u8::from(rgb_only) as _;
    m
}

unsafe fn backdrop(b: &mut Picture) {
    for y in 0..b.world.height {
        for x in 0..b.world.width {
            let pixel = if y % 2 == 0 {
                [255, 180, 90, 20]
            } else {
                [120, 60, 100, 5]
            };
            b.set(x, y, pixel);
        }
    }
}

unsafe fn transfers(cx: &Moment<'_>) {
    let u = utils(cx);
    let me = cx.i.effect_ref;
    let frame = ae::PF_Field_FRAME as i32;
    if let Some(f) = u.composite_rect {
        for deep in [false, true] {
            for (mode, name) in [
                (ae::PF_Xfer_COPY as i32, "copy"),
                (ae::PF_Xfer_BEHIND as i32, "behind"),
                (ae::PF_Xfer_IN_FRONT as i32, "in front"),
            ] {
                for opacity in [0, 100, 255, 256, 300] {
                    for (field, x, y) in [
                        (frame, 0, 0),
                        (frame, 3, -1),
                        (ae::PF_Field_UPPER as i32, 0, 0),
                        (ae::PF_Field_LOWER as i32, 0, 0),
                    ] {
                        let (Some(mut a), Some(mut b)) = (
                            Picture::new(cx, 8, 6, deep, true),
                            Picture::new(cx, 8, 6, deep, false),
                        ) else {
                            continue;
                        };
                        for i in 0..8 {
                            b.set(i, i % 6, [200, 90, 60, 30]);
                        }
                        crate::log::at("utils.composite_rect");
                        let mut r = rect(0, 0, 8, 6);
                        let err = f(
                            me,
                            &mut r,
                            opacity,
                            &mut a.world,
                            x,
                            y,
                            field as _,
                            mode as _,
                            &mut b.world,
                        );
                        let case = format!(
                            "{name} opacity {opacity} field {field} at {x},{y} deep {deep}"
                        );
                        cx.note("utils.composite_rect", &case, err, b.text());
                        a.free(cx);
                        b.free(cx);
                    }
                }
            }
        }
    }
    for deep in [false, true] {
        // (AE goes down at a mode there is none of.)
        for xfer in ae::PF_Xfer_COPY as i32..=ae::PF_Xfer_DIVIDE as i32 {
            for (opacity, only, straight) in [
                (255, false, false),
                (128, false, false),
                (255, true, false),
                (255, false, true),
            ] {
                let (Some(mut a), Some(mut b)) = (
                    Picture::new(cx, 4, 4, deep, true),
                    Picture::new(cx, 4, 4, deep, false),
                ) else {
                    continue;
                };
                backdrop(&mut b);
                let m = mode(xfer, opacity, only);
                let flags = if straight {
                    ae::PF_MF_Alpha_STRAIGHT
                } else {
                    ae::PF_MF_Alpha_PREMUL
                };
                let case = format!(
                    "mode {xfer} opacity {opacity} rgb only {only} straight {straight} deep {deep}"
                );
                if let Some(f) = u.transfer_rect {
                    crate::log::at(&format!("utils.transfer_rect {case}"));
                    let r = rect(0, 0, 4, 4);
                    let err = f(
                        me,
                        ae::PF_Quality_HI as _,
                        flags as _,
                        frame as _,
                        &r,
                        &a.world,
                        &m,
                        null(),
                        0,
                        0,
                        &mut b.world,
                    );
                    cx.note("utils.transfer_rect", &case, err, b.text());
                }
                a.world.origin_x = 0;
                a.free(cx);
                b.free(cx);
            }
        }
    }
}

/// (AE is not asked for a matrix that has no inverse, nor for none.)
unsafe fn transforms(cx: &Moment<'_>) {
    let u = utils(cx);
    let me = cx.i.effect_ref;
    let frame = ae::PF_Field_FRAME as i32;
    for deep in [false, true] {
        let turn = |a: f64, b: f64, c: f64, d: f64, tx: f64, ty: f64| ae::PF_FloatMatrix {
            mat: [[a, b, 0.0], [c, d, 0.0], [tx, ty, 1.0]],
        };
        let copy = mode(ae::PF_Xfer_COPY as i32, 255, false);
        let front = mode(ae::PF_Xfer_IN_FRONT as i32, 128, false);
        for (name, m) in [
            ("as it is", turn(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)),
            ("moved 2 1", turn(1.0, 0.0, 0.0, 1.0, 2.0, 1.0)),
            ("moved half", turn(1.0, 0.0, 0.0, 1.0, 0.5, 0.5)),
            ("twice", turn(2.0, 0.0, 0.0, 2.0, 0.0, 0.0)),
            ("half", turn(0.5, 0.0, 0.0, 0.5, 0.0, 0.0)),
            ("turned", turn(0.0, 1.0, -1.0, 0.0, 6.0, 0.0)),
        ] {
            for (quality, comp, forward, count) in [
                (ae::PF_Quality_HI as i32, &copy, 1, 1),
                (ae::PF_Quality_LO as i32, &copy, 1, 1),
                (ae::PF_Quality_HI as i32, &front, 1, 1),
                (ae::PF_Quality_HI as i32, &copy, 0, 1),
                (ae::PF_Quality_HI as i32, &copy, 1, 2),
            ] {
                let (Some(a), Some(mut b), Some(f)) = (
                    Picture::new(cx, 8, 6, deep, true),
                    Picture::new(cx, 8, 6, deep, false),
                    u.transform_world,
                ) else {
                    continue;
                };
                backdrop(&mut b);
                let xfer = comp.xfer;
                let case = format!(
                    "{name} quality {quality} mode {xfer} forward {forward} matrices {count} deep {deep}"
                );
                crate::log::at(&format!("utils.transform_world {case}"));
                let r = rect(0, 0, 8, 6);
                let two = [m, turn(1.0, 0.0, 0.0, 1.0, 1.0, 0.0)];
                let err = f(
                    me,
                    quality as _,
                    ae::PF_MF_Alpha_PREMUL as _,
                    frame as _,
                    &a.world,
                    comp,
                    null(),
                    two.as_ptr(),
                    count,
                    forward as _,
                    &r,
                    &mut b.world,
                );
                cx.note("utils.transform_world", &case, err, b.text());
                a.free(cx);
                b.free(cx);
            }
        }
    }
}

unsafe fn kernels(cx: &Moment<'_>) {
    let u = utils(cx);
    let me = cx.i.effect_ref;
    if let Some(f) = u.gaussian_kernel {
        for radius in [0.0, 0.3, 1.0, 2.5, 5.0] {
            for flags in [0, 1, 2, 4, 8, 16, 32, 64] {
                for multiplier in [1.0, 2.0] {
                    crate::log::at(&format!(
                        "utils.gaussian_kernel {radius} {flags} {multiplier}"
                    ));
                    let (mut diameter, mut kernel) = (JUNK, vec![0u32; 4096]);
                    let err = f(
                        me,
                        radius,
                        flags as _,
                        multiplier,
                        &mut diameter,
                        kernel.as_mut_ptr().cast(),
                    );
                    let n = diameter.clamp(0, 12) as usize;
                    let values: Vec<String> =
                        kernel[..n].iter().map(|v| format!("{v:08x}")).collect();
                    let case = format!("{radius} flags {flags} times {multiplier}");
                    cx.note(
                        "utils.gaussian_kernel",
                        &case,
                        err,
                        format!("{diameter}: {}", values.join(" ")),
                    );
                }
            }
        }
    }
    let convolve = have!(cx, "utils.convolve", u.convolve);
    let mut box3 = [ONE / 9; 9];
    let mut line = [ONE / 4, ONE / 2, ONE / 4];
    for deep in [false, true] {
        for (name, kernel, size, one_d) in [
            ("box", box3.as_mut_ptr(), 3, false),
            ("line", line.as_mut_ptr(), 3, true),
        ] {
            for flags in [0, 1, 2, 3, 4, 5, 8, 9, 16, 17, 32, 33, 64, 65] {
                if one_d != (flags & 1 != 0) {
                    continue;
                }
                for (area, r) in areas() {
                    if area == "inverted" {
                        continue;
                    }
                    let (Some(mut a), Some(mut b)) = (
                        Picture::new(cx, 8, 6, deep, true),
                        Picture::new(cx, 8, 6, deep, false),
                    ) else {
                        continue;
                    };
                    let r = r.as_ref().map_or(null(), |r| r as *const _);
                    crate::log::at(&format!("utils.convolve {name} {flags} {area} {deep}"));
                    let k = kernel.cast();
                    let err = convolve(
                        me,
                        &mut a.world,
                        r,
                        flags as _,
                        size,
                        k,
                        k,
                        k,
                        k,
                        &mut b.world,
                    );
                    let case = format!("{name} flags {flags} {area} deep {deep}");
                    cx.note("utils.convolve", &case, err, b.text());
                    a.free(cx);
                    b.free(cx);
                }
            }
        }
    }
}

// --------------------------------------------------------------- iterates

struct Seen {
    calls: std::sync::atomic::AtomicI32,
    fail_at: i32,
}

unsafe extern "C" fn each8(
    refcon: *mut c_void,
    x: i32,
    y: i32,
    from: *mut ae::PF_Pixel,
    to: *mut ae::PF_Pixel,
) -> ae::PF_Err {
    let seen = &*refcon.cast::<Seen>();
    seen.calls
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let had = from.as_ref().copied().unwrap_or(ae::PF_Pixel {
        alpha: 1,
        red: 1,
        green: 1,
        blue: 1,
    });
    *to = ae::PF_Pixel {
        alpha: had.alpha,
        red: had.red ^ (x as u8).wrapping_mul(3),
        green: had.green ^ (y as u8).wrapping_mul(5),
        blue: had.blue,
    };
    if x == seen.fail_at {
        ae::PF_Err_BAD_CALLBACK_PARAM as _
    } else {
        0
    }
}

unsafe extern "C" fn each16(
    refcon: *mut c_void,
    x: i32,
    y: i32,
    from: *mut ae::PF_Pixel16,
    to: *mut ae::PF_Pixel16,
) -> ae::PF_Err {
    let seen = &*refcon.cast::<Seen>();
    seen.calls
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let had = from.as_ref().copied().unwrap_or(ae::PF_Pixel16 {
        alpha: 1,
        red: 1,
        green: 1,
        blue: 1,
    });
    *to = ae::PF_Pixel16 {
        alpha: had.alpha,
        red: had.red ^ (x as u16).wrapping_mul(3),
        green: had.green ^ (y as u16).wrapping_mul(5),
        blue: had.blue,
    };
    if x == seen.fail_at {
        ae::PF_Err_BAD_CALLBACK_PARAM as _
    } else {
        0
    }
}

unsafe extern "C" fn each_index(refcon: *mut c_void, thread: i32, i: i32, of: i32) -> ae::PF_Err {
    let seen = &*refcon.cast::<Seen>();
    seen.calls
        .fetch_add(1 + i * 1000 + of, std::sync::atomic::Ordering::Relaxed);
    if i == seen.fail_at || thread < 0 {
        ae::PF_Err_BAD_CALLBACK_PARAM as _
    } else {
        0
    }
}

unsafe fn iterates(cx: &Moment<'_>) {
    let u = utils(cx);
    let data: *mut ae::PF_InData = (&raw const *cx.i).cast_mut();
    let seen = |fail_at: i32| Seen {
        calls: 0.into(),
        fail_at,
    };
    let count = |s: &Seen| s.calls.load(std::sync::atomic::Ordering::Relaxed);
    macro_rules! family {
        ($deep:literal, $each:ident, $plain:ident, $origin:ident, $non_clip:ident) => {
            for (area, r) in areas() {
                let r = r.as_ref().map_or(null(), |r| r as *const _);
                for (source, w, h) in [("same size", 8, 6), ("smaller", 5, 4), ("none", 0, 0)] {
                    for fail_at in [-1, 3] {
                        let (Some(mut a), Some(mut b)) = (
                            Picture::new(cx, w.max(1), h.max(1), $deep, true),
                            Picture::new(cx, 8, 6, $deep, false),
                        ) else {
                            continue;
                        };
                        let src: *mut ae::PF_EffectWorld =
                            if w == 0 { null_mut() } else { &mut a.world };
                        let case = format!("{area} source {source} fails at {fail_at}");
                        // (What a failed one drew depends on its threads.)
                        let show = |b: &Picture, s: &Seen| match fail_at {
                            -1 => format!("{} calls {}", count(s), b.text()),
                            _ => String::new(),
                        };
                        if let Some(f) = u.$plain {
                            let s = seen(fail_at);
                            let err = f(
                                data,
                                0,
                                6,
                                src,
                                r,
                                (&raw const s).cast_mut().cast(),
                                Some($each),
                                &mut b.world,
                            );
                            cx.note(
                                concat!("utils.", stringify!($plain)),
                                &case,
                                err,
                                show(&b, &s),
                            );
                        }
                        for (h, v) in [(0, 0), (2, 1), (-1, -2)] {
                            let at = ae::PF_Point { h, v };
                            let case = format!("{case} origin {h},{v}");
                            if let Some(f) = u.$origin {
                                let s = seen(fail_at);
                                let err = f(
                                    data,
                                    0,
                                    6,
                                    src,
                                    r,
                                    &at,
                                    (&raw const s).cast_mut().cast(),
                                    Some($each),
                                    &mut b.world,
                                );
                                cx.note(
                                    concat!("utils.", stringify!($origin)),
                                    &case,
                                    err,
                                    show(&b, &s),
                                );
                            }
                            if let Some(f) = u.$non_clip {
                                let s = seen(fail_at);
                                let err = f(
                                    data,
                                    0,
                                    6,
                                    src,
                                    r,
                                    &at,
                                    (&raw const s).cast_mut().cast(),
                                    Some($each),
                                    &mut b.world,
                                );
                                cx.note(
                                    concat!("utils.", stringify!($non_clip)),
                                    &case,
                                    err,
                                    show(&b, &s),
                                );
                            }
                        }
                        a.free(cx);
                        b.free(cx);
                    }
                }
            }
        };
    }
    family!(
        false,
        each8,
        iterate,
        iterate_origin,
        iterate_origin_non_clip_src
    );
    family!(
        true,
        each16,
        iterate16,
        iterate_origin16,
        iterate_origin_non_clip_src16
    );
    if let Some(f) = u.iterate_lut {
        let mut up: Vec<u8> = (0..=255).map(|v: u8| v.wrapping_add(10)).collect();
        let mut down: Vec<u8> = (0..=255).map(|v: u8| 255 - v).collect();
        for deep in [false, true] {
            for (name, which) in [
                ("all", 15),
                ("none", 0),
                ("alpha", 1),
                ("red", 2),
                ("green and blue", 12),
            ] {
                for (area, r) in areas() {
                    let (Some(mut a), Some(mut b)) = (
                        Picture::new(cx, 8, 6, deep, true),
                        Picture::new(cx, 8, 6, deep, false),
                    ) else {
                        continue;
                    };
                    let r = r.as_ref().map_or(null(), |r| r as *const _);
                    let mut lut = |bit: i32, up_: bool| match (which & bit != 0, up_) {
                        (false, _) => null_mut(),
                        (true, true) => up.as_mut_ptr(),
                        (true, false) => down.as_mut_ptr(),
                    };
                    let (l0, l1, l2, l3) =
                        (lut(1, true), lut(2, false), lut(4, true), lut(8, false));
                    let err = f(data, 0, 6, &mut a.world, r, l0, l1, l2, l3, &mut b.world);
                    let case = format!("{name} {area} deep {deep}");
                    cx.note("utils.iterate_lut", &case, err, b.text());
                    a.free(cx);
                    b.free(cx);
                }
            }
        }
    }
    if let Some(f) = u.iterate_generic {
        for n in [-5, 0, 1, 7, 50, ae::PF_Iterations_ONCE_PER_PROCESSOR as i32] {
            for fail_at in [-1, 3] {
                let s = seen(fail_at);
                let err = f(n, (&raw const s).cast_mut().cast(), Some(each_index));
                let what = if n < -1 || fail_at >= 0 {
                    String::new()
                } else {
                    format!("{}", count(&s))
                };
                let what = if n == ae::PF_Iterations_ONCE_PER_PROCESSOR as i32 {
                    String::new()
                } else {
                    what
                };
                cx.note(
                    "utils.iterate_generic",
                    &format!("{n} fails at {fail_at}"),
                    err,
                    what,
                );
            }
        }
    }
}

// ------------------------------------------------------------------ inter

/// A parameter as it was checked out, its kind's value last.
/// The pixel in the middle of a layer: whether there is something in it.
unsafe fn middle(w: &ae::PF_LayerDef) -> String {
    if w.data.is_null() || w.width <= 0 || w.height <= 0 {
        return "none".into();
    }
    let (x, y) = (w.width / 2, w.height / 2);
    let row = w.data.cast::<u8>().offset((y * w.rowbytes) as isize);
    match w.rowbytes / w.width {
        0..8 => format!("{:?}", *row.cast::<[u8; 4]>().offset(x as isize)),
        8..16 => format!("{:?}", *row.cast::<[u16; 4]>().offset(x as isize)),
        _ => format!("{:.3?}", *row.cast::<[f32; 4]>().offset(x as isize)),
    }
}

unsafe fn shown(p: &ae::PF_ParamDef) -> String {
    let kind = p.param_type as i32;
    let value = match kind {
        k if k == ae::PF_Param_LAYER as i32 => {
            format!("{} middle {}", told(&p.u.ld), middle(&p.u.ld))
        }
        k if k == ae::PF_Param_SLIDER as i32 => format!("{}", p.u.sd.value),
        k if k == ae::PF_Param_FIX_SLIDER as i32 => format!("{}", p.u.fd.value),
        k if k == ae::PF_Param_ANGLE as i32 => format!("{}", p.u.ad.value),
        k if k == ae::PF_Param_CHECKBOX as i32 => format!("{}", p.u.bd.value),
        k if k == ae::PF_Param_FLOAT_SLIDER as i32 => format!("{}", p.u.fs_d.value),
        k if k == ae::PF_Param_POPUP as i32 => format!("{}", p.u.pd.value),
        k if k == ae::PF_Param_POINT as i32 => format!("{} {}", p.u.td.x_value, p.u.td.y_value),
        k if k == ae::PF_Param_COLOR as i32 => {
            let c = p.u.cd.value;
            format!("{} {} {} {}", c.alpha, c.red, c.green, c.blue)
        }
        k if k == ae::PF_Param_ARBITRARY_DATA as i32 => {
            format!(
                "value {}",
                if p.u.arb_d.value.is_null() {
                    "null"
                } else {
                    "given"
                }
            )
        }
        _ => String::new(),
    };
    format!(
        "type {kind} flags {:#x} ui {:#x} id {} {value}",
        p.flags, p.ui_flags, p.uu.id
    )
}

unsafe fn inter(cx: &Moment<'_>) {
    let data = *cx.i;
    let me = data.effect_ref;
    for (name, null) in [
        ("checkout_param", data.inter.checkout_param.is_none()),
        ("checkin_param", data.inter.checkin_param.is_none()),
        ("add_param", data.inter.add_param.is_none()),
        ("abort", data.inter.abort.is_none()),
        ("progress", data.inter.progress.is_none()),
        ("register_ui", data.inter.register_ui.is_none()),
        (
            "checkout_layer_audio",
            data.inter.checkout_layer_audio.is_none(),
        ),
        (
            "checkin_layer_audio",
            data.inter.checkin_layer_audio.is_none(),
        ),
        ("get_audio_data", data.inter.get_audio_data.is_none()),
    ] {
        cx.note(
            &format!("inter.{name}"),
            "slot",
            0,
            if null { "null" } else { "given" },
        );
    }
    // (AE says there are 0 parameters in a render.)
    checkouts(cx, &(0..count()).collect::<Vec<_>>());
    let checkin = have!(cx, "inter.checkin_param", data.inter.checkin_param);
    let mut empty: ae::PF_ParamDef = std::mem::zeroed();
    let err = checkin(me, &mut empty);
    cx.note("inter.checkin_param", "never checked out", err, "");
    if let Some(f) = data.inter.abort {
        cx.note("inter.abort", "in a render", f(me), "");
    }
    if let Some(f) = data.inter.progress {
        for (a, b) in [(0, 10), (5, 10), (10, 10), (20, 10), (3, 0), (-1, 10)] {
            cx.note("inter.progress", &format!("{a} of {b}"), f(me, a, b), "");
        }
    }
    if let Some(f) = data.inter.checkout_layer_audio {
        let mut audio: ae::PF_LayerAudio = null_mut();
        for index in [0, 1, 1000] {
            let err = f(me, index, 0, 1000, 1000, 48000 << 16, 2, 2, 1, &mut audio);
            let has = if audio.is_null() { "null" } else { "given" };
            cx.note("inter.checkout_layer_audio", &format!("{index}"), err, has);
            if err == 0
                && !audio.is_null()
                && let Some(f) = data.inter.checkin_layer_audio
            {
                cx.note(
                    "inter.checkin_layer_audio",
                    &format!("{index}"),
                    f(me, audio),
                    "",
                );
            }
        }
    }
}

/// Parameters checked out at the frame's time and at others.
/// How many parameters there are (AE says 0 of them in a render).
fn count() -> i32 {
    crate::params::COUNT.load(std::sync::atomic::Ordering::Relaxed)
}

unsafe fn checkouts(cx: &Moment<'_>, indices: &[i32]) {
    let data = *cx.i;
    let me = data.effect_ref;
    let checkout = have!(cx, "inter.checkout_param", data.inter.checkout_param);
    let checkin = have!(cx, "inter.checkin_param", data.inter.checkin_param);
    let (now, step, scale) = (data.current_time, data.time_step, data.time_scale);
    for &index in indices {
        for (when, t, st, sc) in [
            ("now", now, step, scale),
            ("a frame later", now + step, step, scale),
            ("a frame before", now - step, step, scale),
            ("before the layer", -10 * step, step, scale),
            ("far later", now + 1000 * step, step, scale),
            (
                "now in 600",
                (i64::from(now) * 600 / i64::from(scale.max(1))) as i32,
                25,
                600,
            ),
            ("now, no step", now, 0, scale),
        ] {
            let mut p: ae::PF_ParamDef = std::mem::zeroed();
            p.param_type = 99;
            let err = checkout(me, index, t, st, sc, &mut p);
            let case = format!("{index} {when}");
            let what = if err == 0 {
                shown(&p)
            } else {
                format!("type {}", p.param_type)
            };
            cx.note("inter.checkout_param", &case, err, what);
            if err == 0 {
                let back = checkin(me, &mut p);
                cx.note(
                    "inter.checkin_param",
                    &case,
                    back,
                    format!("type {}", p.param_type),
                );
            }
        }
    }
}

/// What a plug-in should not do.
unsafe fn wrong(cx: &Moment<'_>) {
    let data = *cx.i;
    let me = data.effect_ref;
    let n = count();
    checkouts(cx, &[-1, n, n + 1, 1000]);
    if let Some(f) = data.inter.add_param {
        let mut p: ae::PF_ParamDef = std::mem::zeroed();
        p.param_type = ae::PF_Param_SLIDER as _;
        cx.note("inter.add_param", "in a render", f(me, -1, &mut p), "");
    }
}
