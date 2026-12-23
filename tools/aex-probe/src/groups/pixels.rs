//! Worlds, pixel suites, and what a frame's data say of time, size and place.
//!
//! What a frame's `in_data` and worlds are depends on the scene (depth,
//! resolution, stretch, masks, …): they are written down as they came. Every
//! pixel function is called with small worlds of the effect's own, once.

use std::ffi::{CString, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

use after_effects_sys as ae;

use crate::{Moment, log};

macro_rules! say {
    ($say:expr, $key:expr, $($value:tt)*) => {
        $say($key.to_string(), format!($($value)*))
    };
}

type World = ae::PF_EffectWorld;

/// Checkouts of the effect's own layer: their ids, and the part asked for, from
/// the request's corner, in halves of its size.
const PARTS: [(i32, &str, [i32; 4]); 6] = [
    (401, "all", [0, 0, 2, 2]),
    (402, "corner", [0, 0, 1, 1]),
    (403, "middle", [1, 1, 2, 2]),
    (404, "wider", [-1, -1, 3, 3]),
    (405, "beside", [5, 5, 6, 6]),
    (406, "empty", [0, 0, 0, 0]),
];

pub fn ask(m: &mut Moment<'_>) {
    // Written at once: where a host stops is after the last answer.
    let condition = m.condition();
    let mut say = |key: String, value: String| {
        let (name, situation) = key.split_once('|').unwrap_or((&key, ""));
        let under = match situation {
            "" => condition.clone(),
            s => format!("{s} | {condition}"),
        };
        log::note(name, &under, "", &value);
    };
    // SAFETY: the host's structs of this command.
    unsafe {
        let i: *mut ae::PF_InData = &mut *m.i;
        let mut seen: Vec<(String, *const World)> = Vec::new();
        if m.is(ae::PF_Cmd_SMART_PRE_RENDER as u32) {
            pre_render(m, &mut say);
        } else if m.is(ae::PF_Cmd_SMART_RENDER as u32) {
            let x = &*m.extra.cast::<ae::PF_SmartRenderExtra>();
            let pixels = (*x.cb).checkout_layer_pixels.unwrap();
            for (id, name, _) in PARTS {
                if matches!(name, "beside" | "empty") && !matches!(m.case, Some(1 | 5)) {
                    continue;
                }
                let mut w = std::ptr::null_mut();
                let err = pixels((*i).effect_ref, id, &mut w);
                say!(
                    say,
                    format!("PF_SmartRenderExtra.checkout_layer_pixels|{name}"),
                    "{err}"
                );
                seen.push((name.to_string(), w));
            }
            for _ in 0..2 {
                let mut w = std::ptr::null_mut();
                let err = (*x.cb).checkout_output.unwrap()((*i).effect_ref, &mut w);
                say!(say, "PF_SmartRenderExtra.checkout_output", "{err}");
                seen.push(("output".into(), w));
            }
        } else if m.is(ae::PF_Cmd_RENDER as u32) || m.is(ae::PF_Cmd_FRAME_SETUP as u32) {
            seen.push(("input".into(), &raw const (**m.params).u.ld));
            seen.push(("output".into(), m.output));
        }
        let seen: Vec<_> = seen.iter().map(|(n, w)| (n.as_str(), *w)).collect();
        frame(i, &seen, &mut say);
        if m.is(ae::PF_Cmd_SMART_RENDER as u32) {
            // After its world was looked at: it is gone with this.
            let x = &*m.extra.cast::<ae::PF_SmartRenderExtra>();
            let err = (*x.cb).checkin_layer_pixels.unwrap()((*i).effect_ref, 401);
            let key = "PF_SmartRenderExtra.checkin_layer_pixels|401";
            say!(say, key, "{err}");
        }
        // The functions do the same in every frame, but for the quality.
        let once =
            m.is(ae::PF_Cmd_SMART_RENDER as u32) && m.depth == Some(32) && m.i.current_time == 0;
        match m.case {
            Some(86) if once => functions(i, &mut say),
            Some(40) if m.is(ae::PF_Cmd_SMART_RENDER as u32) && m.depth == Some(8) => {
                sample(i, &mut say)
            }
            _ => {}
        }
    }
}

unsafe fn pre_render(m: &mut Moment<'_>, say: Say<'_>) {
    // SAFETY: the command's struct.
    unsafe {
        let x = &*m.extra.cast::<ae::PF_PreRenderExtra>();
        let (i, input) = (&*m.i, &*x.input);
        let asked = &input.output_request;
        let r = &asked.rect;
        say!(
            say,
            "PF_PreRenderInput",
            "{},{},{},{} field={} channels={:#x} rgb={} depth={} gpu={} device={}",
            r.left,
            r.top,
            r.right,
            r.bottom,
            asked.field,
            asked.channel_mask,
            asked.preserve_rgb_of_zero_alpha,
            input.bitdepth,
            input.what_gpu,
            input.device_index
        );
        let checkout_layer = (*x.cb).checkout_layer.unwrap();
        let half = [(r.right - r.left) / 2, (r.bottom - r.top) / 2];
        for (id, name, [x0, y0, x1, y1]) in PARTS {
            // (BAE's runner, built for debugging, stops at one without pixels
            // of a layer that does not begin at 0.)
            if matches!(name, "beside" | "empty") && !matches!(m.case, Some(1 | 5)) {
                continue;
            }
            let mut request = *asked;
            request.rect = ae::PF_LRect {
                left: r.left + x0 * half[0],
                top: r.top + y0 * half[1],
                right: r.left + x1 * half[0],
                bottom: r.top + y1 * half[1],
            };
            let mut result = zero();
            let err = checkout_layer(
                i.effect_ref,
                0,
                id,
                &request,
                i.current_time,
                i.time_step,
                i.time_scale,
                &mut result,
            );
            checkout(name, err as i32, &result, say);
        }
        // (An id again, a parameter there is not, one that is no layer: AE 26.2.1
        // does not come back from one of them.)
        for (name, index, id) in [("layer_parameter", 2, 496)] {
            let mut result = zero();
            let err = checkout_layer(
                i.effect_ref,
                index,
                id,
                asked,
                i.current_time,
                i.time_step,
                i.time_scale,
                &mut result,
            );
            checkout(name, err as i32, &result, say);
        }
    }
}

/// Where the answers go: what was asked, what came back.
type Say<'a> = &'a mut dyn FnMut(String, String);

/// The pixel formats of the CPU: name, bytes a pixel, AE's number.
const FORMATS: [(&str, usize, i64); 3] = [
    ("8", 4, ae::PF_PixelFormat_ARGB32 as i64),
    ("16", 8, ae::PF_PixelFormat_ARGB64 as i64),
    ("32", 16, ae::PF_PixelFormat_ARGB128 as i64),
];

/// Suite `name`, or AE's error.
///
/// # Safety
/// `T` is that suite's table; `in_data` the host's.
unsafe fn suite<T>(
    in_data: *const ae::PF_InData,
    name: &str,
    version: i32,
) -> Result<&'static T, i32> {
    let name = CString::new(name).unwrap();
    let mut table: *const c_void = std::ptr::null();
    // SAFETY: the host's basic suite.
    let err = unsafe {
        let basic = &*(*in_data).pica_basicP;
        (basic.AcquireSuite.unwrap())(name.as_ptr(), version, &mut table)
    };
    if err != 0 || table.is_null() {
        return Err(err);
    }
    // SAFETY: as the caller says. (Never released: it is a probe.)
    Ok(unsafe { &*table.cast() })
}

fn zero<T>() -> T {
    // SAFETY: only used for C structs of numbers and pointers.
    unsafe { std::mem::zeroed() }
}

/// A world, without its addresses.
fn world_line(w: *const World) -> String {
    // SAFETY: null or the host's world.
    let Some(w) = (unsafe { w.as_ref() }) else {
        return "null".into();
    };
    let e = &w.extent_hint;
    let at = w.data as usize;
    format!(
        "flags={:#x} {}x{} row={} extent={},{},{},{} par={}/{} origin={},{} dephault={} platform_ref={} data={} align={}",
        w.world_flags,
        w.width,
        w.height,
        w.rowbytes,
        e.left,
        e.top,
        e.right,
        e.bottom,
        w.pix_aspect_ratio.num,
        w.pix_aspect_ratio.den,
        w.origin_x,
        w.origin_y,
        w.dephault,
        if w.platform_ref.is_null() {
            "null"
        } else {
            "set"
        },
        if at == 0 { "null" } else { "set" },
        if at == 0 {
            0
        } else {
            1usize << at.trailing_zeros().min(12)
        },
    )
}

/// A frame's `in_data`, input and output, and what SMART_PRE_RENDER was asked
/// for is the caller's.
///
/// # Safety
/// The host's pointers of the running command; the worlds may be null.
unsafe fn frame(in_data: *const ae::PF_InData, worlds: &[(&str, *const World)], say: Say<'_>) {
    // SAFETY: the host's.
    let d = unsafe { &*in_data };
    say!(say, "in_data.quality", "{}", d.quality);
    say!(
        say,
        "in_data.version",
        "{}.{}",
        d.version.major,
        d.version.minor
    );
    say!(say, "in_data.serial_num", "{}", d.serial_num != 0);
    say!(say, "in_data.appl_id", "{:#x}", d.appl_id);
    say!(say, "in_data.num_params", "{}", d.num_params);
    say!(say, "in_data.what_cpu", "{}", d.what_cpu);
    say!(say, "in_data.what_fpu", "{}", d.what_fpu);
    say!(
        say,
        "in_data.current_time",
        "{}/{}",
        d.current_time,
        d.time_scale
    );
    say!(say, "in_data.time_step", "{}", d.time_step);
    say!(say, "in_data.local_time_step", "{}", d.local_time_step);
    say!(say, "in_data.total_time", "{}", d.total_time);
    say!(say, "in_data.field", "{}", d.field);
    say!(
        say,
        "in_data.shutter",
        "{} {}",
        d.shutter_angle,
        d.shutter_phase
    );
    say!(say, "in_data.size", "{}x{}", d.width, d.height);
    let e = &d.extent_hint;
    say!(
        say,
        "in_data.extent_hint",
        "{},{},{},{}",
        e.left,
        e.top,
        e.right,
        e.bottom
    );
    say!(
        say,
        "in_data.output_origin",
        "{},{}",
        d.output_origin_x,
        d.output_origin_y
    );
    let ratio = |r: &ae::PF_RationalScale| format!("{}/{}", r.num, r.den);
    say!(
        say,
        "in_data.downsample",
        "{} {}",
        ratio(&d.downsample_x),
        ratio(&d.downsample_y)
    );
    say!(
        say,
        "in_data.pixel_aspect_ratio",
        "{}",
        ratio(&d.pixel_aspect_ratio)
    );
    say!(say, "in_data.in_flags", "{:#x}", d.in_flags);
    say!(
        say,
        "in_data.samples",
        "{} {} {}",
        d.start_sampL,
        d.dur_sampL,
        d.total_sampL
    );
    say!(
        say,
        "in_data.pre_effect_source_origin",
        "{},{}",
        d.pre_effect_source_origin_x,
        d.pre_effect_source_origin_y
    );
    let set = |p: *const c_void| if p.is_null() { "null" } else { "set" };
    say!(
        say,
        "in_data.handles",
        "global={} sequence={} frame={}",
        set(d.global_data.cast()),
        set(d.sequence_data.cast()),
        set(d.frame_data.cast())
    );
    // SAFETY: the host's worlds.
    let format = unsafe { suite::<ae::PF_WorldSuite2>(in_data, "PF World Suite", 2) };
    for (name, w) in worlds {
        say!(say, format!("PF_LayerDef|{name}"), "{}", world_line(*w));
        if let (Ok(s), false) = (&format, w.is_null()) {
            let mut f: ae::PF_PixelFormat = zero();
            // SAFETY: as above.
            let err = unsafe { (s.PF_GetPixelFormat.unwrap())(*w, &mut f) };
            say!(
                say,
                format!("PF World Suite.PF_GetPixelFormat|{name}"),
                "{err} {:#x}",
                f as u32
            );
        }
    }
}

/// A checkout's result (SMART_PRE_RENDER).
fn checkout(name: &str, err: i32, r: &ae::PF_CheckoutResult, say: Say<'_>) {
    let rect = |r: &ae::PF_LRect| format!("{},{},{},{}", r.left, r.top, r.right, r.bottom);
    say!(
        say,
        format!("PF_PreRenderExtra.checkout_layer|{name}"),
        "{err} result={} max={} par={}/{} solid={} ref={}x{}",
        rect(&r.result_rect),
        rect(&r.max_result_rect),
        r.par.num,
        r.par.den,
        r.solid,
        r.ref_width,
        r.ref_height
    );
}

/// A world of the host's, as plug-ins make them.
struct Made {
    world: Box<World>,
    format: usize,
    effect_ref: ae::PF_ProgPtr,
    suite: &'static ae::PF_WorldSuite2,
}

impl Made {
    unsafe fn new(i: *const ae::PF_InData, w: i32, h: i32, format: usize) -> Option<Self> {
        // SAFETY: the host's.
        unsafe {
            let suite = suite::<ae::PF_WorldSuite2>(i, "PF World Suite", 2).ok()?;
            let mut world: Box<World> = Box::new(zero());
            let effect_ref = (*i).effect_ref;
            let f = FORMATS[format].2 as ae::PF_PixelFormat;
            let err = (suite.PF_NewWorld.unwrap())(effect_ref, w, h, 1, f, &mut *world);
            (err == 0).then_some(Made {
                world,
                format,
                effect_ref,
                suite,
            })
        }
    }

    fn at(&self, x: i32, y: i32) -> *mut u8 {
        let bytes = FORMATS[self.format].1 as isize;
        // SAFETY: inside the world, as the callers go through its pixels.
        unsafe {
            self.world
                .data
                .cast::<u8>()
                .offset(y as isize * self.world.rowbytes as isize + x as isize * bytes)
        }
    }

    fn set(&self, x: i32, y: i32, v: [f64; 4]) {
        let p = self.at(x, y);
        for (k, v) in v.into_iter().enumerate() {
            // SAFETY: a pixel of the world.
            unsafe {
                match self.format {
                    0 => *p.add(k) = (v.clamp(0.0, 1.0) * 255.0).round() as u8,
                    1 => *p.cast::<u16>().add(k) = (v.clamp(0.0, 1.0) * 32768.0).round() as u16,
                    _ => *p.cast::<f32>().add(k) = v as f32,
                }
            }
        }
    }

    fn get(&self, x: i32, y: i32) -> String {
        // SAFETY: a pixel of the world.
        unsafe { pixel_text(self.at(x, y), self.format) }
    }

    /// Every pixel, row by row.
    fn all(&self) -> String {
        let row = |y: i32| {
            let row: Vec<_> = (0..self.world.width).map(|x| self.get(x, y)).collect();
            row.join(" ")
        };
        let rows: Vec<_> = (0..self.world.height).map(row).collect();
        rows.join(" | ")
    }

    fn fill(&self, v: impl Fn(i32, i32) -> [f64; 4]) {
        for y in 0..self.world.height {
            for x in 0..self.world.width {
                self.set(x, y, v(x, y));
            }
        }
    }

    fn ptr(&mut self) -> *mut World {
        &mut *self.world
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // SAFETY: made by the same suite, disposed once.
        unsafe { (self.suite.PF_DisposeWorld.unwrap())(self.effect_ref, &mut *self.world) };
    }
}

/// A pixel's channels: A, R, G, B.
///
/// # Safety
/// `p` is a pixel of that format.
unsafe fn pixel_text(p: *const u8, format: usize) -> String {
    let one = |k: usize| {
        // SAFETY: as the caller says.
        unsafe {
            match format {
                0 => (*p.add(k)).to_string(),
                1 => (*p.cast::<u16>().add(k)).to_string(),
                _ => format!("{:.5}", *p.cast::<f32>().add(k)),
            }
        }
    };
    format!("{},{},{},{}", one(0), one(1), one(2), one(3))
}

/// Straight colours of every alpha, the same at every depth.
fn pattern(x: i32, y: i32) -> [f64; 4] {
    let part = |v: i32| f64::from(v.rem_euclid(256)) / 255.0;
    let alpha = [1.0, 0.4, 1.0, 0.0, 0.8][(x + 2 * y).rem_euclid(5) as usize];
    [
        alpha,
        part(x * 61 + 20),
        part(y * 53 + x * 7 + 90),
        part(200 - x * 31 - y * 17),
    ]
}

fn opaque(x: i32, y: i32) -> [f64; 4] {
    let [_, r, g, b] = pattern(x, y);
    [1.0, r, g, b]
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> ae::PF_Rect {
    ae::PF_Rect {
        left,
        top,
        right,
        bottom,
    }
}

fn fixed(v: f64) -> ae::PF_Fixed {
    (v * 65536.0).round() as ae::PF_Fixed
}

/// Every pixel function, with worlds of its own.
///
/// # Safety
/// The host's `in_data` of a render command.
unsafe fn functions(in_data: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: as the caller says; every part keeps to its own worlds.
    unsafe {
        log::at("pixels: worlds");
        worlds(in_data, say);
        log::at("pixels: pixel_data");
        pixel_data(in_data, say);
        log::at("pixels: iterate");
        iterate(in_data, say);
        log::at("pixels: generic");
        generic(in_data, say);
        log::at("pixels: sample");
        sample(in_data, say);
        log::at("pixels: fill");
        fill(in_data, say);
        log::at("pixels: copy");
        copy(in_data, say);
        log::at("pixels: blend");
        blend(in_data, say);
        log::at("pixels: color");
        color(in_data, say);
        log::at("pixels: handles");
        handles(in_data, say);
        log::at("pixels: gpu");
        gpu(in_data, say);
        // Last: what a host may not live through.
        log::at("pixels: transfer");
        transfer(in_data, say);
        log::at("pixels: callbacks");
        callbacks(in_data, say);
        log::at("pixels: transform");
        transform(in_data, say);
        log::at("pixels: convolve");
        convolve(in_data, say);
    }
}

unsafe fn worlds(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's suites, worlds of our own.
    unsafe {
        let effect_ref = (*i).effect_ref;
        let suite2 = suite::<ae::PF_WorldSuite2>(i, "PF World Suite", 2);
        if let Ok(s) = suite2 {
            let others = [
                ("bgra", ae::PF_PixelFormat_BGRA32 as i64),
                ("gpu", ae::PF_PixelFormat_GPU_BGRA128 as i64),
                ("invalid", ae::PF_PixelFormat_INVALID as i64),
                ("0", 0),
            ];
            let all = FORMATS.iter().map(|(n, _, f)| (*n, *f)).chain(others);
            for (name, format) in all {
                let known = FORMATS.iter().any(|f| f.0 == name);
                let sizes: &[(i32, i32)] = match known {
                    true => &[
                        (1, 1),
                        (3, 5),
                        (5, 3),
                        (17, 9),
                        (33, 2),
                        (100, 50),
                        (1921, 3),
                        (0, 0),
                        (5, 0),
                        (0, 5),
                        (-1, 5),
                        (5, -1),
                        (30001, 1),
                    ],
                    false => &[(5, 3)],
                };
                for &(w, h) in sizes {
                    for clear in [1, 0] {
                        if clear == 0 && (w, h) != (17, 9) {
                            continue;
                        }
                        let mut world: World = zero();
                        let err = (s.PF_NewWorld.unwrap())(
                            effect_ref,
                            w,
                            h,
                            clear,
                            format as ae::PF_PixelFormat,
                            &mut world,
                        );
                        let key = format!("PF World Suite.PF_NewWorld|{name} {w}x{h} clear{clear}");
                        say!(say, key, "{err} {}", world_line(&world));
                        if err == 0 {
                            let mut f: ae::PF_PixelFormat = zero();
                            let e = (s.PF_GetPixelFormat.unwrap())(&world, &mut f);
                            say!(
                                say,
                                format!("{key}").replace("PF_NewWorld", "PF_GetPixelFormat"),
                                "{e} {:#x}",
                                f as u32
                            );
                            let e = (s.PF_DisposeWorld.unwrap())(effect_ref, &mut world);
                            say!(
                                say,
                                format!("{key}").replace("PF_NewWorld", "PF_DisposeWorld"),
                                "{e} {}",
                                world_line(&world)
                            );
                        }
                    }
                }
            }
        } else if let Err(e) = suite2 {
            say!(say, "PF World Suite 2", "{e}");
        }
        let utils = &*(*i).utils;
        let suite1 = suite::<ae::PF_WorldSuite1>(i, "PF World Suite", 1);
        let news = [
            ("utils.new_world", utils.new_world, utils.dispose_world),
            (
                "PF World Suite.new_world",
                suite1.as_ref().ok().and_then(|s| s.new_world),
                suite1.as_ref().ok().and_then(|s| s.dispose_world),
            ),
        ];
        for (name, new, dispose) in news {
            let (Some(new), Some(dispose)) = (new, dispose) else {
                say!(say, name, "none");
                continue;
            };
            for flags in 0..16 {
                let mut world: World = zero();
                let err = new(effect_ref, 17, 9, flags as _, &mut world);
                say!(
                    say,
                    format!("{name}|flags{flags}"),
                    "{err} {}",
                    world_line(&world)
                );
                if err == 0 {
                    let e = dispose(effect_ref, &mut world);
                    say!(
                        say,
                        format!("{name}|flags{flags}").replace("new_world", "dispose_world"),
                        "{e}"
                    );
                }
            }
        }
    }
}

unsafe fn pixel_data(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's suites, worlds of our own.
    unsafe {
        let utils = &*(*i).utils;
        let suite1 = suite::<ae::PF_PixelDataSuite1>(i, "PF Pixel Data Suite", 1);
        for (format, (name, ..)) in FORMATS.iter().enumerate() {
            let Some(mut w) = Made::new(i, 3, 2, format) else {
                continue;
            };
            let data = w.world.data as usize;
            let mut other = [0u64; 4];
            for given in [false, true] {
                let pixels: ae::PF_PixelPtr = if given {
                    other.as_mut_ptr().cast()
                } else {
                    std::ptr::null_mut()
                };
                let what = |p: usize| match p {
                    0 => "null",
                    p if p == data => "world",
                    p if p == pixels as usize => "given",
                    _ => "other",
                };
                macro_rules! ask {
                    ($label:expr, $f:expr) => {
                        if let Some(f) = $f {
                            let mut out = std::ptr::null_mut();
                            let err = f(w.ptr(), pixels, &mut out);
                            say!(
                                say,
                                format!("{}|{name} given {given}", $label),
                                "{err} {}",
                                what(out as usize)
                            );
                        } else {
                            say!(say, format!("{}|{name}", $label), "none");
                        }
                    };
                }
                ask!("utils.get_pixel_data8", utils.get_pixel_data8);
                ask!("utils.get_pixel_data16", utils.get_pixel_data16);
                if let Ok(s) = suite1 {
                    ask!("PF Pixel Data Suite.get_pixel_data8", s.get_pixel_data8);
                    ask!("PF Pixel Data Suite.get_pixel_data16", s.get_pixel_data16);
                    ask!(
                        "PF Pixel Data Suite.get_pixel_data_float",
                        s.get_pixel_data_float
                    );
                }
            }
        }
    }
}

/// What an iteration's pixel function saw.
#[derive(Default)]
struct Seen {
    calls: AtomicI32,
    /// Fails at this pixel with this error.
    fail: Option<(i32, i32, i32)>,
    /// `x, y: in -> out` of every call.
    pixels: Mutex<Vec<(i32, i32, String, String, bool)>>,
    format: usize,
}

unsafe extern "C" fn look<P>(
    refcon: *mut c_void,
    x: i32,
    y: i32,
    from: *mut P,
    to: *mut P,
) -> ae::PF_Err {
    // SAFETY: our `Seen`, the host's pixels.
    unsafe {
        let seen = &*refcon.cast::<Seen>();
        seen.calls.fetch_add(1, Ordering::Relaxed);
        let text = |p: *mut P| match p.is_null() {
            true => "null".into(),
            false => pixel_text(p.cast(), seen.format),
        };
        let line = (x, y, text(from), text(to), from == to);
        seen.pixels.lock().unwrap().push(line);
        match seen.fail {
            Some((fx, fy, err)) if (x, y) == (fx, fy) => err as ae::PF_Err,
            _ => 0,
        }
    }
}

fn seen_line(err: i32, seen: Seen) -> String {
    let calls = seen.calls.load(Ordering::Relaxed);
    let mut all = seen.pixels.into_inner().unwrap();
    all.sort_by_key(|p| (p.1, p.0));
    let list: Vec<_> = (all.iter())
        .map(|(x, y, from, to, same)| match same {
            true => format!("{x},{y}:same {from}"),
            false => format!("{x},{y}:{from}>{to}"),
        })
        .collect();
    format!("{err} calls={calls} {}", list.join(" "))
}

unsafe fn iterate(i: *mut ae::PF_InData, say: Say<'_>) {
    macro_rules! each {
        ($name:expr, $format:expr, $suite:ty, $suite_name:expr, $pixel:ty) => {
            // SAFETY: the host's suite, worlds of our own.
            unsafe {
                let format: usize = $format;
                let s = match suite::<$suite>(i, $suite_name, 1) {
                    Ok(s) => s,
                    Err(e) => {
                        say!(say, $suite_name, "{e}");
                        return;
                    }
                };
                let (Some(mut small), Some(mut large)) =
                    (Made::new(i, 3, 2, format), Made::new(i, 5, 4, format))
                else {
                    return;
                };
                small.fill(pattern);
                large.fill(|x, y| pattern(x + 7, y + 3));
                let (small, large) = (small.ptr(), large.ptr());
                let null = std::ptr::null_mut();
                let areas = [
                    ("none", None),
                    ("inside", Some(rect(1, 1, 3, 2))),
                    ("past", Some(rect(-2, -1, 9, 9))),
                    ("empty", Some(rect(2, 2, 2, 4))),
                    ("turned", Some(rect(3, 3, 1, 1))),
                ];
                for (from, src) in [("small", small), ("large", large), ("null", null)] {
                    for (to, dst) in [("large", large), ("small", small)] {
                        for (area_name, area) in &areas {
                            if from == to && *area_name != "none" {
                                continue;
                            }
                            let area = area.as_ref().map_or(std::ptr::null(), |a| a as *const _);
                            let seen = Seen {
                                format,
                                ..Seen::default()
                            };
                            let refcon = std::ptr::from_ref(&seen).cast_mut().cast();
                            let err = (s.iterate.unwrap())(
                                i,
                                0,
                                1,
                                src,
                                area,
                                refcon,
                                Some(look::<$pixel>),
                                dst,
                            );
                            say!(
                                say,
                                format!("{}.iterate|{from} to {to} area {area_name}", $suite_name),
                                "{}",
                                seen_line(err as i32, seen)
                            );
                            for (h, v) in [(0, 0), (1, 1), (-1, 0), (9, 9)] {
                                if *area_name == "turned" || *area_name == "empty" || src.is_null()
                                {
                                    continue;
                                }
                                let origin = ae::PF_Point { h, v };
                                let mut calls = [
                                    ("iterate_origin", s.iterate_origin),
                                    ("iterate_origin_non_clip_src", s.iterate_origin_non_clip_src),
                                ];
                                for (call, f) in calls.iter_mut() {
                                    let seen = Seen {
                                        format,
                                        ..Seen::default()
                                    };
                                    let refcon = std::ptr::from_ref(&seen).cast_mut().cast();
                                    let err = (f.unwrap())(
                                        i,
                                        0,
                                        1,
                                        src,
                                        area,
                                        &origin,
                                        refcon,
                                        Some(look::<$pixel>),
                                        dst,
                                    );
                                    let key = format!(
                                        "{}.{call}|{from} to {to} area {area_name} at {h},{v}",
                                        $suite_name
                                    );
                                    say!(say, key, "{}", seen_line(err as i32, seen));
                                }
                            }
                        }
                    }
                }
                // An error stops it, and comes back.
                for err in [ae::PF_Err_OUT_OF_MEMORY as i32, 1234, -7] {
                    let seen = Seen {
                        format,
                        fail: Some((1, 0, err)),
                        ..Seen::default()
                    };
                    let refcon = std::ptr::from_ref(&seen).cast_mut().cast();
                    let got = (s.iterate.unwrap())(
                        i,
                        0,
                        1,
                        large,
                        std::ptr::null(),
                        refcon,
                        Some(look::<$pixel>),
                        large,
                    );
                    say!(say, format!("{}.iterate|fails {err}", $suite_name), "{got}");
                }
            }
        };
    }
    each!(
        "8",
        0,
        ae::PF_Iterate8Suite1,
        "PF Iterate8 Suite",
        ae::PF_Pixel
    );
    each!(
        "16",
        1,
        ae::PF_iterate16Suite1,
        "PF iterate16 Suite",
        ae::PF_Pixel16
    );
    each!(
        "32",
        2,
        ae::PF_iterateFloatSuite1,
        "PF iterateFloat Suite",
        ae::PF_PixelFloat
    );
}

static GENERIC: Mutex<Vec<(i32, i32, i32)>> = Mutex::new(Vec::new());

unsafe extern "C" fn count(refcon: *mut c_void, thread: i32, i: i32, n: i32) -> ae::PF_Err {
    GENERIC.lock().unwrap().push((thread, i, n));
    match refcon as usize {
        0 => 0,
        err if i == 1 => err as ae::PF_Err,
        _ => 0,
    }
}

unsafe fn generic(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's suite.
    unsafe {
        let Ok(s) = suite::<ae::PF_Iterate8Suite1>(i, "PF Iterate8 Suite", 1) else {
            return;
        };
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get()) as i32;
        for n in [0, 1, 2, 7, 200, -1, -2] {
            GENERIC.lock().unwrap().clear();
            let err = (s.iterate_generic.unwrap())(n, std::ptr::null_mut(), Some(count));
            let mut all = std::mem::take(&mut *GENERIC.lock().unwrap());
            all.sort_by_key(|c| c.1);
            let own = all.iter().map(|c| c.1).eq(0..all.len() as i32);
            let ns: std::collections::BTreeSet<_> = all.iter().map(|c| c.2).collect();
            let past = all.iter().any(|c| c.0 < 0 || c.0 >= cpus);
            let calls = match all.len() as i32 {
                c if n < 0 && c == cpus => "cpus".to_string(),
                c => c.to_string(),
            };
            let ns: Vec<_> = (ns.into_iter())
                .map(|v| {
                    if n < 0 && v == cpus {
                        "cpus".into()
                    } else {
                        v.to_string()
                    }
                })
                .collect();
            say!(
                say,
                format!("PF Iterate8 Suite.iterate_generic|{n}"),
                "{err} calls={calls} each_once={own} of={ns:?} thread_past_cpus={past}"
            );
        }
        GENERIC.lock().unwrap().clear();
        let err = (s.iterate_generic.unwrap())(5, 77usize as *mut c_void, Some(count));
        say!(say, "PF Iterate8 Suite.iterate_generic|fails", "{err}");
        // A table for some channels only.
        let (Some(mut from), Some(mut to)) = (Made::new(i, 3, 2, 0), Made::new(i, 5, 4, 0)) else {
            return;
        };
        from.fill(pattern);
        let mut table: Vec<u8> = (0..=255).rev().collect();
        let none = std::ptr::null_mut();
        for (name, luts) in [
            ("none", [none; 4]),
            ("red", [none, table.as_mut_ptr(), none, none]),
            ("all", [table.as_mut_ptr(); 4]),
        ] {
            to.fill(|_, _| [0.2, 0.2, 0.2, 0.2]);
            let [a, r, g, b] = luts;
            let err = (s.iterate_lut.unwrap())(
                i,
                0,
                1,
                from.ptr(),
                std::ptr::null(),
                a,
                r,
                g,
                b,
                to.ptr(),
            );
            say!(
                say,
                format!("PF Iterate8 Suite.iterate_lut|{name}"),
                "{err} {}",
                to.all()
            );
        }
    }
}

unsafe fn sample(i: *mut ae::PF_InData, say: Say<'_>) {
    macro_rules! each {
        ($name:expr, $format:expr, $suite:ty, $suite_name:expr, $pixel:ty, $nn:ident, $sub:ident, $area:ident) => {
            // SAFETY: the host's suite, worlds of our own.
            unsafe {
                let format: usize = $format;
                let s = match suite::<$suite>(i, $suite_name, 1) {
                    Ok(s) => s,
                    Err(e) => {
                        say!(say, $suite_name, "{e}");
                        return;
                    }
                };
                let Some(mut w) = Made::new(i, 5, 4, format) else {
                    return;
                };
                for (kind, colours) in [
                    ("opaque", opaque as fn(i32, i32) -> [f64; 4]),
                    ("alpha", pattern),
                ] {
                    w.fill(colours);
                    let mut params: ae::PF_SampPB = zero();
                    params.src = w.ptr();
                    let places = [
                        (0.0, 0.0),
                        (1.0, 2.0),
                        (0.5, 0.0),
                        (0.5, 0.5),
                        (1.25, 2.75),
                        (0.49, 0.51),
                        (2.999, 1.001),
                        (-0.25, 0.0),
                        (-0.5, -0.5),
                        (-0.75, 1.0),
                        (-1.0, 0.0),
                        (4.0, 3.0),
                        (4.25, 3.0),
                        (4.5, 3.5),
                        (4.75, 3.0),
                        (5.0, 4.0),
                        (90.0, 1.0),
                        (-90.0, 1.0),
                    ];
                    for (x, y) in places {
                        for (what, f) in [("nn_sample", s.$nn), ("subpixel_sample", s.$sub)] {
                            let mut out: $pixel = zero();
                            let err = (f.unwrap())(
                                (*i).effect_ref,
                                fixed(x),
                                fixed(y),
                                &params,
                                &mut out,
                            );
                            say!(
                                say,
                                format!("{}.{what}|{kind} {x},{y}", $suite_name),
                                "{err} {}",
                                pixel_text(std::ptr::from_ref(&out).cast(), format)
                            );
                        }
                    }
                    for (rx, ry) in [
                        (1.0, 1.0),
                        (1.5, 1.0),
                        (2.0, 1.25),
                        (0.5, 0.5),
                        (0.25, 0.25),
                        (0.0, 0.0),
                        (1.0, 3.0),
                    ] {
                        (params.x_radius, params.y_radius) = (fixed(rx), fixed(ry));
                        for area in [0.0, 4.0 * rx * ry] {
                            params.area = fixed(area);
                            for (x, y) in [
                                (2.0, 2.0),
                                (1.5, 1.5),
                                (2.25, 1.0),
                                (0.0, 0.0),
                                (-0.5, 1.0),
                                (4.5, 3.5),
                                (7.0, 1.0),
                            ] {
                                let mut out: $pixel = zero();
                                let err = (s.$area.unwrap())(
                                    (*i).effect_ref,
                                    fixed(x),
                                    fixed(y),
                                    &params,
                                    &mut out,
                                );
                                let key = format!(
                                    "{}.area_sample|{kind} radius {rx},{ry} area {area} {x},{y}",
                                    $suite_name
                                );
                                say!(
                                    say,
                                    key,
                                    "{err} {}",
                                    pixel_text(std::ptr::from_ref(&out).cast(), format)
                                );
                            }
                        }
                    }
                }
            }
        };
    }
    each!(
        "8",
        0,
        ae::PF_Sampling8Suite1,
        "PF Sampling8 Suite",
        ae::PF_Pixel,
        nn_sample,
        subpixel_sample,
        area_sample
    );
    each!(
        "16",
        1,
        ae::PF_Sampling16Suite1,
        "PF Sampling16 Suite",
        ae::PF_Pixel16,
        nn_sample16,
        subpixel_sample16,
        area_sample16
    );
    each!(
        "32",
        2,
        ae::PF_SamplingFloatSuite1,
        "PF SamplingFloat Suite",
        ae::PF_PixelFloat,
        nn_sample_float,
        subpixel_sample_float,
        area_sample_float
    );
    // The callbacks, which go by the quality.
    // SAFETY: the host's callbacks, a world of our own.
    unsafe {
        let Some(mut w) = Made::new(i, 5, 4, 0) else {
            return;
        };
        w.fill(pattern);
        let mut params: ae::PF_SampPB = zero();
        params.src = w.ptr();
        (params.x_radius, params.y_radius) = (fixed(1.0), fixed(1.0));
        let utils = &*(*i).utils;
        for quality in [ae::PF_Quality_LO as i32, ae::PF_Quality_HI as i32] {
            for (what, id, own) in [
                (
                    "subpixel_sample",
                    ae::PF_Callback_SUBPIXEL_SAMPLE as i32,
                    utils.subpixel_sample,
                ),
                (
                    "area_sample",
                    ae::PF_Callback_AREA_SAMPLE as i32,
                    utils.area_sample,
                ),
            ] {
                if let Some(f) = utils.begin_sampling {
                    let e = f((*i).effect_ref, quality as _, 0, &mut params);
                    say!(
                        say,
                        format!("utils.begin_sampling|quality {quality}"),
                        "{e}"
                    );
                }
                log::at(&format!("utils.get_callback_addr|{id} quality {quality}"));
                let mut f: ae::PF_CallbackFunc = zero();
                let err = (utils.get_callback_addr.unwrap())(
                    (*i).effect_ref,
                    quality as _,
                    0,
                    id as _,
                    &mut f,
                );
                let mut line = format!("{err}");
                if err == 0 {
                    type Sample = unsafe extern "C" fn(
                        ae::PF_ProgPtr,
                        ae::PF_Fixed,
                        ae::PF_Fixed,
                        *const ae::PF_SampPB,
                        *mut ae::PF_Pixel,
                    ) -> ae::PF_Err;
                    let given: Option<Sample> = std::mem::transmute_copy(&f);
                    for f in [given, own].into_iter().flatten() {
                        for (x, y) in [(0.5, 0.5), (1.25, 2.75)] {
                            let mut out: ae::PF_Pixel = zero();
                            let e = f((*i).effect_ref, fixed(x), fixed(y), &params, &mut out);
                            line +=
                                &format!(" {e}:{}", pixel_text(std::ptr::from_ref(&out).cast(), 0));
                        }
                    }
                }
                say!(
                    say,
                    format!("utils.{what}|by number, quality {quality}"),
                    "{line}"
                );
                if let Some(f) = utils.end_sampling {
                    let e = f((*i).effect_ref, quality as _, 0, &mut params);
                    say!(say, format!("utils.end_sampling|quality {quality}"), "{e}");
                }
            }
        }
    }
}

unsafe fn fill(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's suite, worlds of our own.
    unsafe {
        let s = match suite::<ae::PF_FillMatteSuite2>(i, "PF Fill Matte Suite", 2) {
            Ok(s) => s,
            Err(e) => {
                say!(say, "PF Fill Matte Suite", "{e}");
                return;
            }
        };
        let r = (*i).effect_ref;
        let (c8, c16, c32) = (
            ae::PF_Pixel {
                alpha: 200,
                red: 10,
                green: 100,
                blue: 250,
            },
            ae::PF_Pixel16 {
                alpha: 20000,
                red: 1000,
                green: 32768,
                blue: 7,
            },
            ae::PF_PixelFloat {
                alpha: 0.5,
                red: -0.5,
                green: 1.75,
                blue: 0.1,
            },
        );
        for (format, (name, ..)) in FORMATS.iter().enumerate() {
            let (Some(mut w), Some(mut to)) =
                (Made::new(i, 4, 3, format), Made::new(i, 4, 3, format))
            else {
                continue;
            };
            for (what, area) in [
                ("all", None),
                ("part", Some(rect(1, 1, 3, 2))),
                ("past", Some(rect(-3, 2, 2, 9))),
                ("turned", Some(rect(3, 2, 1, 1))),
            ] {
                let area = area.as_ref().map_or(std::ptr::null(), |a| a as *const _);
                w.fill(pattern);
                let err = match format {
                    0 => (s.fill.unwrap())(r, &c8, area, w.ptr()),
                    1 => (s.fill16.unwrap())(r, &c16, area, w.ptr()),
                    _ => (s.fill_float.unwrap())(r, &c32, area, w.ptr()),
                };
                say!(
                    say,
                    format!("PF Fill Matte Suite.fill|{name} {what}"),
                    "{err} {}",
                    w.all()
                );
            }
            let err = match format {
                0 => (s.fill.unwrap())(r, std::ptr::null(), std::ptr::null(), w.ptr()),
                1 => (s.fill16.unwrap())(r, std::ptr::null(), std::ptr::null(), w.ptr()),
                _ => (s.fill_float.unwrap())(r, std::ptr::null(), std::ptr::null(), w.ptr()),
            };
            say!(
                say,
                format!("PF Fill Matte Suite.fill|{name} null"),
                "{err} {}",
                w.all()
            );
            for forward in [1, 0, 2, -1] {
                w.fill(pattern);
                let err = (s.premultiply.unwrap())(r, forward, w.ptr());
                say!(
                    say,
                    format!("PF Fill Matte Suite.premultiply|{name} {forward}"),
                    "{err} {}",
                    w.all()
                );
            }
            for forward in [1, 0] {
                w.fill(pattern);
                to.fill(|_, _| [0.2; 4]);
                let err = match format {
                    0 => (s.premultiply_color.unwrap())(r, w.ptr(), &c8, forward, to.ptr()),
                    1 => (s.premultiply_color16.unwrap())(r, w.ptr(), &c16, forward, to.ptr()),
                    _ => (s.premultiply_color_float.unwrap())(r, w.ptr(), &c32, forward, to.ptr()),
                };
                say!(
                    say,
                    format!("PF Fill Matte Suite.premultiply_color|{name} {forward}"),
                    "{err} {}",
                    to.all()
                );
            }
        }
        // A colour of another depth than the world.
        if let Some(mut w) = Made::new(i, 2, 1, 1) {
            w.fill(pattern);
            let err = (s.fill.unwrap())(r, &c8, std::ptr::null(), w.ptr());
            say!(
                say,
                "PF Fill Matte Suite.fill|8 into 16",
                "{err} {}",
                w.all()
            );
        }
    }
}

unsafe fn transforms(i: *mut ae::PF_InData) -> Option<&'static ae::PF_WorldTransformSuite1> {
    // SAFETY: the host's suite.
    unsafe { suite(i, "PF World Transform Suite", 1).ok() }
}

unsafe fn copy(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's suite, worlds of our own.
    unsafe {
        let Some(s) = transforms(i) else {
            say!(say, "PF World Transform Suite", "none");
            return;
        };
        for (format, (name, ..)) in FORMATS.iter().enumerate() {
            let (Some(mut from), Some(mut to)) =
                (Made::new(i, 5, 4, format), Made::new(i, 6, 5, format))
            else {
                continue;
            };
            from.fill(pattern);
            let all = None;
            let cases = [
                ("all", all, all),
                ("same", Some(rect(1, 1, 4, 3)), Some(rect(2, 2, 5, 4))),
                ("twice", Some(rect(1, 1, 4, 3)), Some(rect(0, 0, 6, 4))),
                ("half", Some(rect(0, 0, 4, 4)), Some(rect(1, 1, 3, 3))),
                ("third", Some(rect(0, 0, 5, 3)), Some(rect(0, 0, 2, 1))),
                (
                    "from_past",
                    Some(rect(-1, -1, 3, 2)),
                    Some(rect(0, 0, 4, 3)),
                ),
                ("to_past", Some(rect(0, 0, 3, 3)), Some(rect(-1, 3, 2, 6))),
                (
                    "to_past_scaled",
                    Some(rect(0, 0, 3, 2)),
                    Some(rect(-2, 2, 4, 6)),
                ),
                ("empty", Some(rect(1, 1, 1, 3)), Some(rect(0, 0, 3, 2))),
                ("only_from", Some(rect(1, 0, 3, 2)), all),
                ("only_to", all, Some(rect(1, 1, 4, 3))),
            ];
            for (what, a, b) in cases {
                let (mut a, mut b) = (a, b);
                let ptr = |r: &mut Option<ae::PF_Rect>| {
                    r.as_mut().map_or(std::ptr::null_mut(), |r| r as *mut _)
                };
                for (call, f) in [("copy", s.copy), ("copy_hq", s.copy_hq)] {
                    to.fill(|_, _| [0.2; 4]);
                    let err = (f.unwrap())(
                        (*i).effect_ref,
                        from.ptr(),
                        to.ptr(),
                        ptr(&mut a),
                        ptr(&mut b),
                    );
                    say!(
                        say,
                        format!("PF World Transform Suite.{call}|{name} {what}"),
                        "{err} {}",
                        to.all()
                    );
                }
            }
        }
        // Between depths.
        for (a, b) in [(0, 1), (1, 0), (2, 0), (0, 2)] {
            let (Some(mut from), Some(mut to)) = (Made::new(i, 2, 1, a), Made::new(i, 2, 1, b))
            else {
                continue;
            };
            from.fill(pattern);
            let null = std::ptr::null_mut();
            let err = (s.copy.unwrap())((*i).effect_ref, from.ptr(), to.ptr(), null, null);
            say!(
                say,
                format!(
                    "PF World Transform Suite.copy|{} to {}",
                    FORMATS[a].0, FORMATS[b].0
                ),
                "{err} {}",
                to.all()
            );
        }
    }
}

unsafe fn blend(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's suite, worlds of our own.
    unsafe {
        let Some(s) = transforms(i) else {
            return;
        };
        for (format, (name, ..)) in FORMATS.iter().enumerate() {
            let (Some(mut a), Some(mut b), Some(mut to)) = (
                Made::new(i, 5, 2, format),
                Made::new(i, 5, 2, format),
                Made::new(i, 5, 2, format),
            ) else {
                continue;
            };
            a.fill(pattern);
            b.fill(|x, y| pattern(x * 3 + 2, y + 1));
            for ratio in [0.0, 0.25, 0.5, 1.0, 1.5, -0.5] {
                to.fill(|_, _| [0.2; 4]);
                let err =
                    (s.blend.unwrap())((*i).effect_ref, a.ptr(), b.ptr(), fixed(ratio), to.ptr());
                say!(
                    say,
                    format!("PF World Transform Suite.blend|{name} {ratio}"),
                    "{err} {}",
                    to.all()
                );
            }
            let err = (s.blend.unwrap())((*i).effect_ref, a.ptr(), b.ptr(), fixed(0.5), a.ptr());
            say!(
                say,
                format!("PF World Transform Suite.blend|{name} in_place"),
                "{err} {}",
                a.all()
            );
        }
    }
}

unsafe fn transfer(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's suite, worlds of our own.
    unsafe {
        let Some(s) = transforms(i) else {
            return;
        };
        let r = (*i).effect_ref;
        // (All of it: a host need not take a null rect.)
        let whole = rect(0, 0, 5, 2);
        let null = &raw const whole;
        for (format, (name, ..)) in FORMATS.iter().enumerate() {
            let (Some(mut from), Some(mut to), Some(matte)) = (
                Made::new(i, 5, 2, format),
                Made::new(i, 5, 2, format),
                Made::new(i, 5, 2, format),
            ) else {
                continue;
            };
            from.fill(|x, y| pattern(x * 2 + 1, y));
            matte.fill(|x, y| pattern(y + x * 3, x));
            let below = |x: i32, y: i32| pattern(x + 1, y * 3 + 1);
            let mode = |xfer: i32, opacity: f64, rgb_only: u8| ae::PF_CompositeMode {
                xfer: xfer as _,
                rand_seed: 5,
                opacity: (opacity * 255.0).round() as u8,
                rgb_only: rgb_only as _,
                opacitySu: (opacity * 32768.0).round() as u16,
            };
            for xfer in 0..=ae::PF_Xfer_DIVIDE as i32 {
                for (what, opacity, rgb_only, flags) in [
                    ("full", 1.0, 0, 0),
                    ("half", 0.5, 0, 0),
                    ("rgb", 1.0, 1, 0),
                    ("straight", 0.6, 0, ae::PF_MF_Alpha_STRAIGHT as i32),
                ] {
                    to.fill(below);
                    let m = mode(xfer, opacity, rgb_only);
                    log::at(&format!(
                        "PF World Transform Suite.transfer_rect|{name} mode{xfer}.{what}"
                    ));
                    let err = (s.transfer_rect.unwrap())(
                        r,
                        ae::PF_Quality_HI as _,
                        flags as _,
                        ae::PF_Field_FRAME as _,
                        null,
                        from.ptr(),
                        &m,
                        std::ptr::null(),
                        0,
                        0,
                        to.ptr(),
                    );
                    say!(
                        say,
                        format!("PF World Transform Suite.transfer_rect|{name} mode{xfer}.{what}"),
                        "{err} {}",
                        to.all()
                    );
                }
            }
            // The two opacities apart.
            let mut m = mode(ae::PF_Xfer_IN_FRONT as i32, 1.0, 0);
            for (what, o8, o16) in [
                ("8_only", 128, 0),
                ("16_only", 0, 16384),
                ("both", 255, 16384),
            ] {
                (m.opacity, m.opacitySu) = (o8, o16);
                to.fill(below);
                log::at(&format!(
                    "PF World Transform Suite.transfer_rect|{name} opacity_{what}"
                ));
                let err = (s.transfer_rect.unwrap())(
                    r,
                    ae::PF_Quality_HI as _,
                    0,
                    ae::PF_Field_FRAME as _,
                    null,
                    from.ptr(),
                    &m,
                    std::ptr::null(),
                    0,
                    0,
                    to.ptr(),
                );
                say!(
                    say,
                    format!("PF World Transform Suite.transfer_rect|{name} opacity_{what}"),
                    "{err} {}",
                    to.all()
                );
            }
            // With a matte, of every kind and place.
            for flags in 0..4 {
                for (h, v) in [(0, 0), (1, 0), (-1, 1)] {
                    let mask = ae::PF_MaskWorld {
                        mask: *matte.world,
                        offset: ae::PF_Point { h, v },
                        what_is_mask: flags as _,
                    };
                    to.fill(below);
                    let m = mode(ae::PF_Xfer_IN_FRONT as i32, 1.0, 0);
                    log::at(&format!(
                        "PF World Transform Suite.transfer_rect|{name} matte{flags}.at{h},{v}"
                    ));
                    let err = (s.transfer_rect.unwrap())(
                        r,
                        ae::PF_Quality_HI as _,
                        0,
                        ae::PF_Field_FRAME as _,
                        null,
                        from.ptr(),
                        &m,
                        &mask,
                        0,
                        0,
                        to.ptr(),
                    );
                    say!(
                        say,
                        format!(
                            "PF World Transform Suite.transfer_rect|{name} matte{flags}.at{h},{v}"
                        ),
                        "{err} {}",
                        to.all()
                    );
                }
            }
            // Parts and places; fields; low quality.
            let part = rect(1, 0, 4, 2);
            for (what, area, x, y, field, quality) in [
                (
                    "part",
                    &raw const part,
                    0,
                    0,
                    ae::PF_Field_FRAME as i32,
                    ae::PF_Quality_HI as i32,
                ),
                (
                    "moved",
                    null,
                    2,
                    1,
                    ae::PF_Field_FRAME as i32,
                    ae::PF_Quality_HI as i32,
                ),
                (
                    "moved_back",
                    null,
                    -1,
                    -1,
                    ae::PF_Field_FRAME as i32,
                    ae::PF_Quality_HI as i32,
                ),
                (
                    "upper",
                    null,
                    0,
                    0,
                    ae::PF_Field_UPPER as i32,
                    ae::PF_Quality_HI as i32,
                ),
                (
                    "lower",
                    null,
                    0,
                    0,
                    ae::PF_Field_LOWER as i32,
                    ae::PF_Quality_HI as i32,
                ),
                (
                    "low",
                    null,
                    0,
                    0,
                    ae::PF_Field_FRAME as i32,
                    ae::PF_Quality_LO as i32,
                ),
            ] {
                to.fill(below);
                let m = mode(ae::PF_Xfer_IN_FRONT as i32, 1.0, 0);
                log::at(&format!(
                    "PF World Transform Suite.transfer_rect|{name} {what}"
                ));
                let err = (s.transfer_rect.unwrap())(
                    r,
                    quality as _,
                    0,
                    field as _,
                    area,
                    from.ptr(),
                    &m,
                    std::ptr::null(),
                    x,
                    y,
                    to.ptr(),
                );
                say!(
                    say,
                    format!("PF World Transform Suite.transfer_rect|{name} {what}"),
                    "{err} {}",
                    to.all()
                );
            }
            for xfer in 0..3 {
                for opacity in [255, 128, 0, 300, -5] {
                    to.fill(below);
                    log::at(&format!(
                        "PF World Transform Suite.composite_rect|{name} mode{xfer}.{opacity}"
                    ));
                    let err = (s.composite_rect.unwrap())(
                        r,
                        std::ptr::null_mut(),
                        opacity,
                        from.ptr(),
                        0,
                        0,
                        ae::PF_Field_FRAME as _,
                        xfer as _,
                        to.ptr(),
                    );
                    say!(
                        say,
                        format!(
                            "PF World Transform Suite.composite_rect|{name} mode{xfer}.{opacity}"
                        ),
                        "{err} {}",
                        to.all()
                    );
                }
            }
        }
    }
}

unsafe fn transform(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's suite, worlds of our own.
    unsafe {
        let Some(s) = transforms(i) else {
            return;
        };
        let (sin, cos) = 0.5f64.sin_cos();
        let to_dst = [
            ("same", [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
            ("moved", [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 1.0]]),
            ("part", [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.5, 0.25, 1.0]]),
            ("twice", [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]]),
            ("half", [[0.5, 0.0, 0.0], [0.0, 0.5, 0.0], [1.0, 1.0, 1.0]]),
            (
                "quarter",
                [[0.25, 0.0, 0.0], [0.0, 0.25, 0.0], [2.0, 2.0, 1.0]],
            ),
            (
                "turned",
                [[cos, sin, 0.0], [-sin, cos, 0.0], [2.0, 0.5, 1.0]],
            ),
            (
                "perspective",
                [[1.0, 0.0, 0.1], [0.0, 1.0, 0.05], [0.5, 0.5, 1.0]],
            ),
            ("flat", [[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]]),
        ];
        for (format, (name, ..)) in FORMATS.iter().enumerate() {
            let (Some(mut from), Some(mut to)) =
                (Made::new(i, 5, 4, format), Made::new(i, 6, 5, format))
            else {
                continue;
            };
            let mut run = |key: String,
                           colours: fn(i32, i32) -> [f64; 4],
                           m: &[ae::PF_FloatMatrix],
                           quality: i32,
                           flags: i32,
                           src2dst: u8,
                           area: Option<ae::PF_Rect>,
                           xfer: i32,
                           opacity: f64,
                           say: &mut dyn FnMut(String, String)| {
                from.fill(colours);
                to.fill(|x, y| pattern(x + 1, y * 3 + 1));
                let mode = ae::PF_CompositeMode {
                    xfer: xfer as _,
                    rand_seed: 0,
                    opacity: (opacity * 255.0).round() as u8,
                    rgb_only: 0,
                    opacitySu: (opacity * 32768.0).round() as u16,
                };
                let area = area.as_ref().map_or(std::ptr::null(), |a| a as *const _);
                log::at(&format!(
                    "PF World Transform Suite.transform_world|{name} {key}"
                ));
                let err = (s.transform_world.unwrap())(
                    (*i).effect_ref,
                    quality as _,
                    flags as _,
                    ae::PF_Field_FRAME as _,
                    from.ptr(),
                    &mode,
                    std::ptr::null(),
                    m.as_ptr(),
                    m.len() as _,
                    src2dst as _,
                    area,
                    to.ptr(),
                );
                say!(
                    say,
                    format!("PF World Transform Suite.transform_world|{name} {key}"),
                    "{err} {}",
                    to.all()
                );
            };
            let (hi, lo) = (ae::PF_Quality_HI as i32, ae::PF_Quality_LO as i32);
            let (copy, front) = (ae::PF_Xfer_COPY as i32, ae::PF_Xfer_IN_FRONT as i32);
            for (what, mat) in to_dst {
                let m = [ae::PF_FloatMatrix { mat }];
                for (kind, colours) in [
                    ("opaque", opaque as fn(i32, i32) -> [f64; 4]),
                    ("alpha", pattern),
                ] {
                    run(
                        format!("{what}.{kind}.copy"),
                        colours,
                        &m,
                        hi,
                        0,
                        1,
                        None,
                        copy,
                        1.0,
                        say,
                    );
                    run(
                        format!("{what}.{kind}.front"),
                        colours,
                        &m,
                        hi,
                        0,
                        1,
                        None,
                        front,
                        1.0,
                        say,
                    );
                }
                run(
                    format!("{what}.low"),
                    pattern,
                    &m,
                    lo,
                    0,
                    1,
                    None,
                    copy,
                    1.0,
                    say,
                );
                run(
                    format!("{what}.from_dst"),
                    opaque,
                    &m,
                    hi,
                    0,
                    0,
                    None,
                    copy,
                    1.0,
                    say,
                );
                run(
                    format!("{what}.straight"),
                    pattern,
                    &m,
                    hi,
                    ae::PF_MF_Alpha_STRAIGHT as i32,
                    1,
                    None,
                    front,
                    1.0,
                    say,
                );
            }
            let m = |x: f64| ae::PF_FloatMatrix {
                mat: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [x, 0.0, 1.0]],
            };
            run(
                "area".into(),
                opaque,
                &[m(0.0)],
                hi,
                0,
                1,
                Some(rect(1, 1, 3, 3)),
                copy,
                1.0,
                say,
            );
            run(
                "area_past".into(),
                opaque,
                &[m(0.0)],
                hi,
                0,
                1,
                Some(rect(-4, -4, 30, 30)),
                copy,
                1.0,
                say,
            );
            run(
                "half_opacity".into(),
                opaque,
                &[m(0.0)],
                hi,
                0,
                1,
                None,
                front,
                0.5,
                say,
            );
            for n in [2, 3, 8] {
                let steps: Vec<_> = (0..n).map(|k| m(f64::from(k) * 0.5)).collect();
                run(
                    format!("blur{n}"),
                    opaque,
                    &steps,
                    hi,
                    0,
                    1,
                    None,
                    copy,
                    1.0,
                    say,
                );
            }
        }
    }
}

unsafe fn convolve(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's suite and callbacks, worlds of our own.
    unsafe {
        let Some(s) = transforms(i) else {
            return;
        };
        let r = (*i).effect_ref;
        for (format, (name, ..)) in FORMATS.iter().enumerate() {
            let (Some(mut from), Some(mut to)) =
                (Made::new(i, 5, 4, format), Made::new(i, 5, 4, format))
            else {
                continue;
            };
            // Longs: one unit in the middle, a box, an uneven one.
            let mut one = [0i32, 0, 0, 0, 255, 0, 0, 0, 0];
            let mut boxed = [28i32; 9];
            let mut uneven = [1i32, 2, 3, 4, 5, 6, 7, 8, 9];
            let mut fixed = [0i32, 0, 0, 0, 65536, 0, 0, 0, 0];
            let mut bytes = [0u8, 0, 0, 0, 255, 0, 0, 0, 0];
            let mut line = [64i32, 128, 63, 0, 0, 0, 0, 0, 0];
            let [f1, fn_, fc, fx, fv, fr, fa, fu] = [
                ae::PF_KernelFlag_1D,
                ae::PF_KernelFlag_NORMALIZED,
                ae::PF_KernelFlag_USE_CHAR,
                ae::PF_KernelFlag_USE_FIXED,
                ae::PF_KernelFlag_VERTICAL,
                ae::PF_KernelFlag_REPLICATE_BORDERS,
                ae::PF_KernelFlag_ALPHA_WEIGHT_CONVOLVE,
                ae::PF_KernelFlag_NO_CLAMP,
            ];
            let cases: Vec<(&str, *mut c_void, i32, u32)> = vec![
                ("one", one.as_mut_ptr().cast(), 3, 0),
                ("one.normalized", one.as_mut_ptr().cast(), 3, fn_),
                ("box", boxed.as_mut_ptr().cast(), 3, 0),
                ("box.normalized", boxed.as_mut_ptr().cast(), 3, fn_),
                ("uneven", uneven.as_mut_ptr().cast(), 3, 0),
                ("uneven.normalized", uneven.as_mut_ptr().cast(), 3, fn_),
                ("uneven.no_clamp", uneven.as_mut_ptr().cast(), 3, fu),
                ("fixed", fixed.as_mut_ptr().cast(), 3, fx),
                ("fixed.normalized", fixed.as_mut_ptr().cast(), 3, fx | fn_),
                ("bytes", bytes.as_mut_ptr().cast(), 3, fc),
                ("bytes.normalized", bytes.as_mut_ptr().cast(), 3, fc | fn_),
                ("across", line.as_mut_ptr().cast(), 3, f1),
                ("across.normalized", line.as_mut_ptr().cast(), 3, f1 | fn_),
                ("down", line.as_mut_ptr().cast(), 3, f1 | fv),
                (
                    "down.normalized",
                    line.as_mut_ptr().cast(),
                    3,
                    f1 | fv | fn_,
                ),
                ("box.replicate", boxed.as_mut_ptr().cast(), 3, fr | fn_),
                ("box.weighed", boxed.as_mut_ptr().cast(), 3, fa | fn_),
                ("across.two", line.as_mut_ptr().cast(), 2, f1 | fn_),
            ];
            for (kind, colours) in [
                ("opaque", opaque as fn(i32, i32) -> [f64; 4]),
                ("alpha", pattern),
            ] {
                from.fill(colours);
                for (what, k, size, flags) in &cases {
                    to.fill(|_, _| [0.2; 4]);
                    log::at(&format!(
                        "PF World Transform Suite.convolve|{name} {kind}.{what}"
                    ));
                    let err = (s.convolve.unwrap())(
                        r,
                        from.ptr(),
                        std::ptr::null(),
                        *flags as _,
                        *size,
                        *k,
                        *k,
                        *k,
                        *k,
                        to.ptr(),
                    );
                    say!(
                        say,
                        format!("PF World Transform Suite.convolve|{name} {kind}.{what}"),
                        "{err} {}",
                        to.all()
                    );
                }
                let part = rect(1, 1, 3, 3);
                to.fill(|_, _| [0.2; 4]);
                let k = boxed.as_mut_ptr().cast();
                log::at(&format!(
                    "PF World Transform Suite.convolve|{name} {kind}.part"
                ));
                let err =
                    (s.convolve.unwrap())(r, from.ptr(), &part, fn_ as _, 3, k, k, k, k, to.ptr());
                say!(
                    say,
                    format!("PF World Transform Suite.convolve|{name} {kind}.part"),
                    "{err} {}",
                    to.all()
                );
            }
        }
        let utils = &*(*i).utils;
        let Some(gaussian) = utils.gaussian_kernel else {
            say!(say, "utils.gaussian_kernel", "none");
            return;
        };
        for radius in [0.0, 0.5, 1.0, 2.5] {
            for (what, flags) in [
                ("2d", 0),
                ("1d", ae::PF_KernelFlag_1D),
                (
                    "1d.normalized",
                    ae::PF_KernelFlag_1D | ae::PF_KernelFlag_NORMALIZED,
                ),
                (
                    "1d.fixed",
                    ae::PF_KernelFlag_1D | ae::PF_KernelFlag_USE_FIXED,
                ),
            ] {
                let mut kernel = [0i32; 256];
                let mut diameter = 0;
                let err = gaussian(
                    r,
                    radius,
                    flags as _,
                    1.0,
                    &mut diameter,
                    kernel.as_mut_ptr().cast(),
                );
                let n = match flags & ae::PF_KernelFlag_1D {
                    0 => diameter * diameter,
                    _ => diameter,
                };
                say!(
                    say,
                    format!("utils.gaussian_kernel|{radius} {what}"),
                    "{err} {diameter} {:?}",
                    &kernel[..n.clamp(0, 256) as usize]
                );
            }
        }
    }
}

unsafe fn color(i: *mut ae::PF_InData, say: Say<'_>) {
    macro_rules! each {
        ($name:expr, $suite:ty, $suite_name:expr, $pixel:ty, $unit:expr, $channel:ty) => {
            // SAFETY: the host's suite.
            unsafe {
                let s = match suite::<$suite>(i, $suite_name, 1) {
                    Ok(s) => s,
                    Err(e) => {
                        say!(say, $suite_name, "{e}");
                        return;
                    }
                };
                let r = (*i).effect_ref;
                for [a, red, g, b] in [
                    [1.0, 1.0, 0.0, 0.0],
                    [1.0, 0.0, 1.0, 0.0],
                    [1.0, 0.0, 0.0, 1.0],
                    [1.0, 0.2, 0.6, 0.4],
                    [0.5, 0.9, 0.8, 0.1],
                    [1.0, 0.5, 0.5, 0.5],
                    [0.0, 1.0, 1.0, 1.0],
                    [1.0, 0.0, 0.0, 0.0],
                ] {
                    let c = |v: f64| (v * $unit) as $channel;
                    let mut p: $pixel = zero();
                    (p.alpha, p.red, p.green, p.blue) = (c(a), c(red), c(g), c(b));
                    let key = format!("{}.", $suite_name);
                    let mut three = [zero(); 3];
                    let e = (s.RGBtoHLS.unwrap())(r, &mut p, three.as_mut_ptr());
                    let mut back = p;
                    let e2 = (s.HLStoRGB.unwrap())(r, three.as_mut_ptr(), &mut back);
                    say!(
                        say,
                        format!("{key}RGBtoHLS|{red},{g},{b}"),
                        "{e} {three:?} {e2} {:?},{:?},{:?},{:?}",
                        back.alpha,
                        back.red,
                        back.green,
                        back.blue
                    );
                    let e = (s.RGBtoYIQ.unwrap())(r, &mut p, three.as_mut_ptr());
                    let mut back = p;
                    let e2 = (s.YIQtoRGB.unwrap())(r, three.as_mut_ptr(), &mut back);
                    say!(
                        say,
                        format!("{key}RGBtoYIQ|{red},{g},{b}"),
                        "{e} {three:?} {e2} {:?},{:?},{:?},{:?}",
                        back.alpha,
                        back.red,
                        back.green,
                        back.blue
                    );
                    let mut one = [zero(); 4];
                    let e = [
                        (s.Luminance.unwrap())(r, &mut p, &mut one[0]),
                        (s.Hue.unwrap())(r, &mut p, &mut one[1]),
                        (s.Lightness.unwrap())(r, &mut p, &mut one[2]),
                        (s.Saturation.unwrap())(r, &mut p, &mut one[3]),
                    ];
                    say!(
                        say,
                        format!("{key}Luminance|{red},{g},{b}, hue, lightness, saturation"),
                        "{e:?} {one:?}"
                    );
                }
            }
        };
    }
    each!(
        "8",
        ae::PF_ColorCallbacksSuite1,
        "PF Color Suite",
        ae::PF_Pixel,
        255.0,
        u8
    );
    each!(
        "16",
        ae::PF_ColorCallbacks16Suite1,
        "PF Color16 Suite",
        ae::PF_Pixel16,
        32768.0,
        u16
    );
    each!(
        "32",
        ae::PF_ColorCallbacksFloatSuite1,
        "PF ColorFloat Suite",
        ae::PF_PixelFloat,
        1.0,
        f32
    );
}

unsafe fn handles(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's callbacks, handles of our own.
    unsafe {
        let utils = &*(*i).utils;
        for size in [0u64, 1, 16, 1000] {
            let h = (utils.host_new_handle.unwrap())(size);
            let p = (utils.host_lock_handle.unwrap())(h).cast::<u8>();
            let zeros = !p.is_null() && (0..size as usize).all(|k| *p.add(k) == 0);
            let align = if p.is_null() {
                0
            } else {
                1usize << (p as usize).trailing_zeros().min(6)
            };
            let got = (utils.host_get_handle_size.unwrap())(h);
            let key = format!("PF Handle Suite.host_new_handle|{size}");
            say!(
                say,
                key,
                "null={} locked={} zeros={zeros} align={align} size={got}",
                h.is_null(),
                !p.is_null()
            );
            if h.is_null() {
                continue;
            }
            for k in 0..size as usize {
                *p.add(k) = 7;
            }
            (utils.host_unlock_handle.unwrap())(h);
            let mut h = h;
            let before = h;
            let err = (utils.host_resize_handle.unwrap())(size * 2 + 5, &mut h);
            let p = (utils.host_lock_handle.unwrap())(h).cast::<u8>();
            let kept = !p.is_null() && (0..size as usize).all(|k| *p.add(k) == 7);
            say!(
                say,
                format!("PF Handle Suite.host_resize_handle|{size}"),
                "{err} same_handle={} size={} kept={kept}",
                h == before,
                (utils.host_get_handle_size.unwrap())(h)
            );
            (utils.host_dispose_handle.unwrap())(h);
        }
        let null = std::ptr::null_mut();
        say!(
            say,
            "PF Handle Suite.host_get_handle_size|null",
            "{}",
            (utils.host_get_handle_size.unwrap())(null)
        );
    }
}

/// Which callbacks there are, in the table and by number.
unsafe fn callbacks(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's callbacks.
    unsafe {
        let utils = &*(*i).utils;
        for id in 1..=44 {
            for quality in [ae::PF_Quality_LO as i32, ae::PF_Quality_HI as i32] {
                let mut f: ae::PF_CallbackFunc = zero();
                let err = (utils.get_callback_addr.unwrap())(
                    (*i).effect_ref,
                    quality as _,
                    0,
                    id as _,
                    &mut f,
                );
                let address: usize = std::mem::transmute_copy(&f);
                say!(
                    say,
                    format!("utils.get_callback_addr|{id} quality {quality}"),
                    "{err} {}",
                    if address == 0 { "null" } else { "set" }
                );
            }
        }
        // The table's slots, by place.
        let slots = std::slice::from_raw_parts(
            (*i).utils.cast::<usize>(),
            size_of::<ae::_PF_UtilCallbacks>() / size_of::<usize>(),
        );
        let empty: Vec<_> = slots
            .iter()
            .enumerate()
            .filter(|(_, s)| **s == 0)
            .map(|(k, _)| k)
            .collect();
        say!(say, "utils.empty places", "{empty:?} of {}", slots.len());
        let slots = std::slice::from_raw_parts(
            (&raw const (*i).inter).cast::<usize>(),
            size_of::<ae::PF_InteractCallbacks>() / size_of::<usize>(),
        );
        let empty: Vec<_> = slots
            .iter()
            .enumerate()
            .filter(|(_, s)| **s == 0)
            .map(|(k, _)| k)
            .collect();
        say!(say, "inter.empty places", "{empty:?} of {}", slots.len());
        say!(
            say,
            "inter.abort",
            "{}",
            ((*i).inter.abort.unwrap())((*i).effect_ref)
        );
        say!(
            say,
            "inter.progress",
            "{}",
            ((*i).inter.progress.unwrap())((*i).effect_ref, 1, 10)
        );
    }
}

unsafe fn gpu(i: *mut ae::PF_InData, say: Say<'_>) {
    // SAFETY: the host's suite.
    unsafe {
        let s = match suite::<ae::PF_GPUDeviceSuite1>(i, "PF GPU Device Suite", 1) {
            Ok(s) => s,
            Err(e) => {
                say!(say, "PF GPU Device Suite", "{e}");
                return;
            }
        };
        let r = (*i).effect_ref;
        let mut n = 0;
        let err = (s.GetDeviceCount.unwrap())(r, &mut n);
        say!(say, "PF GPU Device Suite.GetDeviceCount", "{err} {n}");
        for k in 0..n + 1 {
            let mut d: ae::PF_GPUDeviceInfo = zero();
            log::at(&format!("PF GPU Device Suite.GetDeviceInfo|{k}"));
            let err = (s.GetDeviceInfo.unwrap())(r, k, &mut d);
            let set = |p: *mut c_void| if p.is_null() { "null" } else { "set" };
            say!(
                say,
                format!("PF GPU Device Suite.GetDeviceInfo|{k}"),
                "{err} framework={} compatible={} platform={} device={} context={} queue={} gl={},{}",
                d.device_framework,
                d.compatibleB,
                set(d.platformPV),
                set(d.devicePV),
                set(d.contextPV),
                set(d.command_queuePV),
                set(d.offscreen_opengl_contextPV),
                set(d.offscreen_opengl_devicePV)
            );
        }
    }
}
