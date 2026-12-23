//! A path drawn into a world (`PF_MaskWorldWithPath`), and what a parameter that
//! chooses a path says.

// All of it is calls through the host's pointers.
#![allow(unsafe_op_in_unsafe_fn, clippy::missing_safety_doc)]

use std::ptr::null_mut;

use after_effects_sys as ae;

use crate::Moment;

const W: i32 = 160;
const H: i32 = 130;

/// What is asked with a path: its name, feather, inverted, opacity, quality, the
/// box, the world's origin.
type Case = (
    &'static str,
    [f64; 2],
    bool,
    f64,
    i32,
    Option<[i32; 4]>,
    [i32; 2],
);
const HI: i32 = 1;
const CASES: &[Case] = &[
    ("plain", [0.0; 2], false, 1.0, HI, None, [0; 2]),
    ("opacity 0.5", [0.0; 2], false, 0.5, HI, None, [0; 2]),
    ("opacity 50", [0.0; 2], false, 50.0, HI, None, [0; 2]),
    ("opacity 100", [0.0; 2], false, 100.0, HI, None, [0; 2]),
    ("opacity 0", [0.0; 2], false, 0.0, HI, None, [0; 2]),
    ("inverted", [0.0; 2], true, 1.0, HI, None, [0; 2]),
    (
        "inverted, opacity 0.5",
        [0.0; 2],
        true,
        0.5,
        HI,
        None,
        [0; 2],
    ),
    ("feather 10", [10.0; 2], false, 1.0, HI, None, [0; 2]),
    ("feather 2.5", [2.5; 2], false, 1.0, HI, None, [0; 2]),
    (
        "feather 12 across",
        [12.0, 0.0],
        false,
        1.0,
        HI,
        None,
        [0; 2],
    ),
    ("feather 12 down", [0.0, 12.0], false, 1.0, HI, None, [0; 2]),
    (
        "feather 10, inverted",
        [10.0; 2],
        true,
        1.0,
        HI,
        None,
        [0; 2],
    ),
    ("draft", [0.0; 2], false, 1.0, 0, None, [0; 2]),
    ("draft, feather 10", [10.0; 2], false, 1.0, 0, None, [0; 2]),
    (
        "box",
        [0.0; 2],
        false,
        1.0,
        HI,
        Some([40, 30, 90, 80]),
        [0; 2],
    ),
    (
        "box, inverted",
        [0.0; 2],
        true,
        1.0,
        HI,
        Some([40, 30, 90, 80]),
        [0; 2],
    ),
    (
        "box, feather 10",
        [10.0; 2],
        false,
        1.0,
        HI,
        Some([40, 30, 90, 80]),
        [0; 2],
    ),
    ("origin 10,5", [0.0; 2], false, 1.0, HI, None, [10, 5]),
];

pub fn ask(m: &mut Moment<'_>) {
    if !m.renders() || !matches!(m.case, Some(8 | 118 | 120 | 136..=138)) {
        return;
    }
    // SAFETY: the host's pointers, during its command.
    unsafe {
        chosen(m);
        paths(m);
    }
}

/// The parameter "Path": the path it says, now.
unsafe fn chosen(m: &mut Moment<'_>) {
    let i = *m.i;
    let (Some(out), Some(back)) = (i.inter.checkout_param, i.inter.checkin_param) else {
        return;
    };
    let mut p: ae::PF_ParamDef = std::mem::zeroed();
    let index = crate::params::PATH as i32;
    let (time, step, scale) = (i.current_time, i.time_step, i.time_scale);
    let err = out(i.effect_ref, index, time, step, scale, &mut p);
    let said = format!(
        "path_id {} default {}",
        p.u.path_d.path_id, p.u.path_d.dephault
    );
    m.note("PF_PathDef.path_id", "of the parameter", err, said);
    back(i.effect_ref, &mut p);
}

unsafe fn paths(m: &mut Moment<'_>) {
    let query = m.suite::<ae::PF_PathQuerySuite1>(b"PF Path Query Suite\0", 1);
    let mask = m.suite::<ae::PF_MaskSuite1>(b"AEGP Mask Suite\0", 1);
    let worlds = m.suite::<ae::PF_WorldSuite2>(b"PF World Suite\0", 2);
    let (Ok(query), Ok(mask), Ok(worlds)) = (query, mask, worlds) else {
        let has = format!("{} {} {}", query.is_ok(), mask.is_ok(), worlds.is_ok());
        m.note("PF_MaskSuite1", "suites", 0, has);
        return;
    };
    let i = *m.i;
    let me = i.effect_ref;
    let format = match m.depth {
        Some(16) => ae::PF_PixelFormat_ARGB64,
        Some(32) => ae::PF_PixelFormat_ARGB128,
        _ => ae::PF_PixelFormat_ARGB32,
    };
    let mut count = 0;
    query.PF_NumPaths.unwrap()(me, &mut count);
    for n in 0..count {
        let mut id = 0;
        let err = query.PF_PathInfo.unwrap()(me, n, &mut id);
        m.note("PF_PathInfo", &format!("path {n} of {count}"), err, id);
        let mut path = null_mut();
        let (time, step, scale) = (i.current_time, i.time_step, i.time_scale);
        let err = query.PF_CheckoutPath.unwrap()(me, id, time, step, scale, &mut path);
        if err != 0 || path.is_null() {
            m.note("PF_CheckoutPath", &format!("path {n}"), err, "null");
            continue;
        }
        for (name, feather, inverted, opacity, quality, area, origin) in CASES {
            // The other kinds of paths: only what they are.
            if m.case != Some(8) && !matches!(*name, "plain" | "inverted" | "feather 10") {
                continue;
            }
            let mut world: ae::PF_EffectWorld = std::mem::zeroed();
            let made = worlds.PF_NewWorld.unwrap()(me, W, H, 1, format as _, &mut world);
            if made != 0 || world.data.is_null() {
                m.note("PF_NewWorld", "for a mask", made, "null");
                return;
            }
            paint(&world, m.depth);
            (world.origin_x, world.origin_y) = (origin[0], origin[1]);
            let mut area = area.map(|[left, top, right, bottom]| {
                let mut r: ae::PF_Rect = std::mem::zeroed();
                (r.left, r.top, r.right, r.bottom) = (left as _, top as _, right as _, bottom as _);
                r
            });
            let mut which = path;
            let err = mask.PF_MaskWorldWithPath.unwrap()(
                me,
                &mut which,
                feather[0],
                feather[1],
                u8::from(*inverted) as _,
                *opacity,
                *quality as _,
                &mut world,
                area.as_mut().map_or(null_mut(), |r| r),
            );
            let said = |what: &str| format!("path {n}, {name}: {what}");
            let key = "PF_MaskWorldWithPath";
            let at = [[5, 5], [70, 60], [70, 30], [100, 60]];
            let at = at.map(|[x, y]| format!("{x},{y} {}", pixel(&world, m.depth, x, y)));
            m.note(key, &said("pixels"), err, at.join(" | "));
            for y in [20, 60, 90] {
                let row: Vec<_> = (0..W).map(|x| alpha(&world, m.depth, x, y)).collect();
                m.note(key, &said(&format!("alpha of row {y}")), err, row.join(" "));
            }
            for x in [40, 70] {
                let column: Vec<_> = (0..H).map(|y| alpha(&world, m.depth, x, y)).collect();
                m.note(
                    key,
                    &said(&format!("alpha of column {x}")),
                    err,
                    column.join(" "),
                );
            }
            worlds.PF_DisposeWorld.unwrap()(me, &mut world);
        }
        query.PF_CheckinPath.unwrap()(me, id, 0, path);
    }
}

unsafe fn at(w: &ae::PF_EffectWorld, size: usize, x: i32, y: i32) -> *mut u8 {
    let row = w.data.cast::<u8>().offset(y as isize * w.rowbytes as isize);
    row.add(x as usize * size)
}

/// Every pixel the same: alpha 200, red 180, green 100, blue 20 (of 255).
unsafe fn paint(w: &ae::PF_EffectWorld, depth: Option<i16>) {
    let color = [200.0f32, 180.0, 100.0, 20.0].map(|v| v / 255.0);
    for y in 0..w.height {
        for x in 0..w.width {
            match depth {
                Some(16) => at(w, 8, x, y)
                    .cast::<[u16; 4]>()
                    .write(color.map(|v| (v * 32768.0).round() as u16)),
                Some(32) => at(w, 16, x, y).cast::<[f32; 4]>().write(color),
                _ => at(w, 4, x, y).cast::<[u8; 4]>().write([200, 180, 100, 20]),
            }
        }
    }
}

unsafe fn pixel(w: &ae::PF_EffectWorld, depth: Option<i16>, x: i32, y: i32) -> String {
    match depth {
        Some(16) => format!("{:?}", at(w, 8, x, y).cast::<[u16; 4]>().read()),
        Some(32) => format!("{:.5?}", at(w, 16, x, y).cast::<[f32; 4]>().read()),
        _ => format!("{:?}", at(w, 4, x, y).cast::<[u8; 4]>().read()),
    }
}

unsafe fn alpha(w: &ae::PF_EffectWorld, depth: Option<i16>, x: i32, y: i32) -> String {
    match depth {
        Some(16) => at(w, 8, x, y).cast::<u16>().read().to_string(),
        Some(32) => format!("{:.5}", at(w, 16, x, y).cast::<f32>().read()),
        _ => at(w, 4, x, y).read().to_string(),
    }
}
