//! The commands and what comes with them: their order, every field of `in_data`, of
//! `out_data` as a command finds it, of the parameters' definitions, and what SmartFX
//! asks and answers.

use std::cell::Cell;
use std::ffi::{CStr, c_char};

use after_effects_sys as ae;

use crate::moment::null;
use crate::{Kind, Moment, log, params};

pub fn ask(m: &mut Moment<'_>) {
    order(m);
    if m.kind == Kind::Legacy && m.is(ae::PF_Cmd_FRAME_SETUP as u32) {
        frame_setup(m);
    }
    if m.kind == Kind::Legacy
        && m.is(ae::PF_Cmd_RENDER as u32)
        && m.case.is_some_and(|n| (61..=67).contains(&n))
    {
        draw(m);
    }
    in_data(m);
    out_data(m);
    given(m);
    if m.is(ae::PF_Cmd_SMART_PRE_RENDER as u32) {
        pre_render(m);
    }
    if m.is(ae::PF_Cmd_SMART_RENDER as u32) {
        smart_render(m);
    }
    if m.is(ae::PF_Cmd_FRAME_SETUP as u32)
        || m.is(ae::PF_Cmd_RENDER as u32)
        || m.is(ae::PF_Cmd_SMART_PRE_RENDER as u32)
        || m.is(ae::PF_Cmd_SMART_RENDER as u32)
        || m.is(ae::PF_Cmd_UPDATE_PARAMS_UI as u32)
        || m.is(ae::PF_Cmd_USER_CHANGED_PARAM as u32)
    {
        checked_out(m);
    }
}

/// Scenes whose Legacy effect makes a larger picture (more on every side, not alike), a
/// smaller one, or says it need not draw.
const LARGER: std::ops::RangeInclusive<i32> = 61..=65;
const SMALLER: i32 = 66;
const NOTHING: i32 = 67;

fn frame_setup(m: &mut Moment<'_>) {
    let (w, h) = (m.i.width, m.i.height);
    match m.case {
        Some(n) if LARGER.contains(&n) => {
            (m.o.width, m.o.height) = (w + 60, h + 50);
            (m.o.origin.h, m.o.origin.v) = (20, 10);
        }
        Some(SMALLER) => {
            (m.o.width, m.o.height) = (w / 2, h / 2);
            (m.o.origin.h, m.o.origin.v) = (-10, -20);
        }
        Some(NOTHING) => m.o.out_flags |= ae::PF_OutFlag_NOP_RENDER as ae::PF_OutFlags,
        _ => {}
    }
}

/// The whole output magenta, and the input on it where the host says its corner is.
fn draw(m: &mut Moment<'_>) {
    // SAFETY: the host's worlds of RENDER, 8 or 16 bits a channel.
    unsafe {
        let (from, to) = (&(**m.params).u.ld, &*m.output);
        if from.data.is_null() || to.data.is_null() {
            return;
        }
        let deep = to.world_flags & ae::PF_WorldFlag_DEEP as i32 != 0;
        let size = if deep { 8 } else { 4 };
        let at = |w: &ae::PF_LayerDef, x: i32, y: i32| {
            w.data
                .cast::<u8>()
                .offset(y as isize * w.rowbytes as isize + (x * size) as isize)
        };
        for y in 0..to.height {
            for x in 0..to.width {
                if deep {
                    at(to, x, y)
                        .cast::<[u16; 4]>()
                        .write_unaligned([32768, 32768, 0, 32768]);
                } else {
                    at(to, x, y)
                        .cast::<[u8; 4]>()
                        .write_unaligned([255, 255, 0, 255]);
                }
            }
        }
        let (ox, oy) = (m.i.output_origin_x, m.i.output_origin_y);
        for y in 0..from.height {
            for x in 0..from.width {
                if (0..to.width).contains(&(x + ox)) && (0..to.height).contains(&(y + oy)) {
                    std::ptr::copy_nonoverlapping(
                        at(from, x, y),
                        at(to, x + ox, y + oy),
                        size as usize,
                    );
                }
            }
        }
    }
}

thread_local! {
    static BEFORE: Cell<&'static str> = const { Cell::new("nothing") };
}

/// Which command came before this one on its thread.
fn order(m: &mut Moment<'_>) {
    let before = BEFORE.replace(m.name);
    m.note("PF_Cmd.order", "the command before", 0, before);
}

fn ratio(r: ae::PF_RationalScale) -> String {
    format!("{}/{}", r.num, r.den)
}

fn rect(r: ae::PF_LRect) -> String {
    format!("{} {} {} {}", r.left, r.top, r.right, r.bottom)
}

/// Characters up to the first NUL, or that there is none.
fn text(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .map(|&c| c as u8)
        .take_while(|&b| b != 0)
        .collect();
    format!("{:?}", String::from_utf8_lossy(&bytes))
}

fn in_data(m: &mut Moment<'_>) {
    let i = *m.i;
    macro_rules! say {
        ($($field:ident),*) => {$(m.note(concat!("PF_InData.", stringify!($field)), "", 0, i.$field);)*};
    }
    say!(
        quality,
        serial_num,
        num_params,
        what_cpu,
        what_fpu,
        current_time,
        time_step,
        total_time,
        local_time_step,
        time_scale,
        field,
        shutter_angle,
        shutter_phase,
        width,
        height,
        output_origin_x,
        output_origin_y,
        in_flags,
        start_sampL,
        dur_sampL,
        total_sampL,
        pre_effect_source_origin_x,
        pre_effect_source_origin_y
    );
    m.note("PF_InData.appl_id", "", 0, format!("{:#x}", i.appl_id));
    m.note(
        "PF_InData.version",
        "",
        0,
        format!("{}.{}", i.version.major, i.version.minor),
    );
    let e = i.extent_hint;
    m.note(
        "PF_InData.extent_hint",
        "",
        0,
        format!("{} {} {} {}", e.left, e.top, e.right, e.bottom),
    );
    m.note("PF_InData.downsample_x", "", 0, ratio(i.downsample_x));
    m.note("PF_InData.downsample_y", "", 0, ratio(i.downsample_y));
    m.note(
        "PF_InData.pixel_aspect_ratio",
        "",
        0,
        ratio(i.pixel_aspect_ratio),
    );
    m.note("PF_InData.global_data", "", 0, null(i.global_data));
    m.note("PF_InData.sequence_data", "", 0, null(i.sequence_data));
    m.note("PF_InData.frame_data", "", 0, null(i.frame_data));
    m.note(
        "PF_InData.src_snd",
        "",
        0,
        format!(
            "{} samples {}",
            i.src_snd.num_samples,
            null(i.src_snd.dataP)
        ),
    );
    m.note("PF_InData.utils", "", 0, null(i.utils));
    m.note("PF_InData.pica_basicP", "", 0, null(i.pica_basicP));
    m.note("PF_InData.effect_ref", "", 0, null(i.effect_ref));
}

/// `out_data` before the plug-in writes to it.
fn out_data(m: &mut Moment<'_>) {
    // (The skeleton has written to it at the set-up commands.)
    let o = *m.o;
    macro_rules! say {
        ($($field:ident),*) => {$(m.note(concat!("PF_OutData.", stringify!($field)), "on entry", 0, o.$field);)*};
    }
    say!(
        my_version,
        num_params,
        flat_sdata_size,
        width,
        height,
        start_sampL,
        dur_sampL,
        out_flags,
        out_flags2
    );
    m.note(
        "PF_OutData.origin",
        "on entry",
        0,
        format!("{} {}", o.origin.h, o.origin.v),
    );
    m.note("PF_OutData.name", "on entry", 0, text(&o.name));
    m.note("PF_OutData.return_msg", "on entry", 0, text(&o.return_msg));
    m.note("PF_OutData.global_data", "on entry", 0, null(o.global_data));
    m.note(
        "PF_OutData.sequence_data",
        "on entry",
        0,
        null(o.sequence_data),
    );
    m.note("PF_OutData.frame_data", "on entry", 0, null(o.frame_data));
}

/// What `params`, `output` and `extra` are, and the definitions `params` has.
fn given(m: &mut Moment<'_>) {
    m.note("command.params", "", 0, null(m.params));
    m.note("command.output", "", 0, null(m.output));
    m.note("command.extra", "", 0, null(m.extra));
    if !m.params.is_null() {
        for k in 0..count() as usize {
            // SAFETY: the host gives as many as it says.
            let p = unsafe { *m.params.add(k) };
            if p.is_null() {
                m.note("params.definition", &format!("[{k}]"), 0, "null");
                continue;
            }
            // SAFETY: not null, the host's for this command.
            let def = unsafe { *p };
            definition(m, "params", k, &def);
        }
    }
    if !m.output.is_null() {
        // SAFETY: as above.
        let w = unsafe { *m.output };
        world(m, "output", &w);
    }
}

fn world(m: &mut Moment<'_>, whose: &str, w: &ae::PF_LayerDef) {
    macro_rules! say {
        ($($field:ident),*) => {$(m.note(concat!("PF_LayerDef.", stringify!($field)), whose, 0, w.$field);)*};
    }
    say!(world_flags, width, height, origin_x, origin_y);
    let e = w.extent_hint;
    m.note(
        "PF_LayerDef.extent_hint",
        whose,
        0,
        format!("{} {} {} {}", e.left, e.top, e.right, e.bottom),
    );
    m.note(
        "PF_LayerDef.pix_aspect_ratio",
        whose,
        0,
        ratio(w.pix_aspect_ratio),
    );
    m.note("PF_LayerDef.platform_ref", whose, 0, null(w.platform_ref));
    m.note("PF_LayerDef.data", whose, 0, null(w.data));
    let bytes = i32::from(m.depth.unwrap_or(8)) / 2;
    m.note(
        "PF_LayerDef.rowbytes",
        whose,
        0,
        match (w.data.is_null(), w.rowbytes - w.width * bytes) {
            (true, _) => "no pixels".to_owned(),
            (_, 0) => "just the pixels".to_owned(),
            (_, more) if more > 0 => format!(
                "more than the pixels, a multiple of {}",
                1 << w.rowbytes.trailing_zeros().min(6)
            ),
            (_, less) => format!("{less}"),
        },
    );
}

/// The colour in the middle of a world.
fn middle(w: &ae::PF_LayerDef, depth: i16) -> String {
    if w.data.is_null() || w.width <= 0 || w.height <= 0 {
        return "none".into();
    }
    let size = depth as isize / 2;
    let at = w.height as isize / 2 * w.rowbytes as isize + w.width as isize / 2 * size;
    // SAFETY: a pixel of the world.
    unsafe {
        let p = w.data.cast::<u8>().offset(at);
        match depth {
            8 => format!("{:?}", p.cast::<[u8; 4]>().read_unaligned()),
            16 => format!("{:?}", p.cast::<[u16; 4]>().read_unaligned()),
            _ => format!("{:.3?}", p.cast::<[f32; 4]>().read_unaligned()),
        }
    }
}

/// Every field of a definition the host hands out.
fn definition(m: &mut Moment<'_>, whose: &str, k: usize, d: &ae::PF_ParamDef) {
    let how = format!("{whose} [{k}]");
    // SAFETY: `uu` is a number either way; `u` is read as the definition's type says.
    let id = unsafe { d.uu.id };
    m.note("PF_ParamDef.uu", &how, 0, id);
    m.note("PF_ParamDef.param_type", &how, 0, d.param_type);
    m.note("PF_ParamDef.flags", &how, 0, format!("{:#x}", d.flags));
    m.note(
        "PF_ParamDef.ui_flags",
        &how,
        0,
        format!("{:#x}", d.ui_flags),
    );
    m.note("PF_ParamDef.ui_width", &how, 0, d.ui_width);
    m.note("PF_ParamDef.ui_height", &how, 0, d.ui_height);
    m.note(
        "PF_ParamDef.name_do_not_use_directly",
        &how,
        0,
        text(&d.name_do_not_use_directly),
    );
    // SAFETY: the member of the definition's own type.
    unsafe {
        let u = &d.u;
        match d.param_type {
            t if t == ae::PF_Param_LAYER => {
                world(m, &how, &u.ld);
                m.note("PF_LayerDef.dephault", &how, 0, u.ld.dephault);
            }
            t if t == ae::PF_Param_SLIDER => {
                let s = &u.sd;
                m.note("PF_SliderDef.value", &how, 0, s.value);
                m.note(
                    "PF_SliderDef.valid_min",
                    &how,
                    0,
                    format!(
                        "{}..{} {}..{} {}",
                        s.valid_min, s.valid_max, s.slider_min, s.slider_max, s.dephault
                    ),
                );
                m.note("PF_SliderDef.value_str", &how, 0, text(&s.value_str));
                m.note("PF_SliderDef.value_desc", &how, 0, text(&s.value_desc));
            }
            t if t == ae::PF_Param_FIX_SLIDER => {
                let s = &u.fd;
                m.note("PF_FixedSliderDef.value", &how, 0, s.value);
                m.note(
                    "PF_FixedSliderDef.valid_min",
                    &how,
                    0,
                    format!(
                        "{}..{} {}..{} {}",
                        s.valid_min, s.valid_max, s.slider_min, s.slider_max, s.dephault
                    ),
                );
                m.note(
                    "PF_FixedSliderDef.precision",
                    &how,
                    0,
                    format!("{} {}", s.precision, s.display_flags),
                );
                m.note("PF_FixedSliderDef.value_str", &how, 0, text(&s.value_str));
            }
            t if t == ae::PF_Param_FLOAT_SLIDER => {
                let s = &u.fs_d;
                let ends = [
                    s.valid_min,
                    s.valid_max,
                    s.slider_min,
                    s.slider_max,
                    s.dephault,
                ];
                m.note("PF_FloatSliderDef.value", &how, 0, s.value);
                m.note("PF_FloatSliderDef.phase", &how, 0, s.phase);
                m.note("PF_FloatSliderDef.valid_min", &how, 0, format!("{ends:?}"));
                m.note(
                    "PF_FloatSliderDef.precision",
                    &how,
                    0,
                    format!("{} {}", s.precision, s.display_flags),
                );
                m.note("PF_FloatSliderDef.fs_flags", &how, 0, s.fs_flags);
                m.note(
                    "PF_FloatSliderDef.curve_tolerance",
                    &how,
                    0,
                    s.curve_tolerance,
                );
                m.note(
                    "PF_FloatSliderDef.useExponent",
                    &how,
                    0,
                    format!("{} {}", s.useExponent, s.exponent),
                );
                m.note("PF_FloatSliderDef.value_desc", &how, 0, text(&s.value_desc));
            }
            t if t == ae::PF_Param_ANGLE => {
                let a = &u.ad;
                m.note("PF_AngleDef.value", &how, 0, a.value);
                m.note(
                    "PF_AngleDef.dephault",
                    &how,
                    0,
                    format!("{} {}..{}", a.dephault, a.valid_min, a.valid_max),
                );
            }
            t if t == ae::PF_Param_CHECKBOX => {
                m.note("PF_CheckBoxDef.value", &how, 0, u.bd.value);
                m.note("PF_CheckBoxDef.dephault", &how, 0, u.bd.dephault);
                m.note("PF_CheckBoxDef.u", &how, 0, words(u.bd.u.nameptr));
            }
            t if t == ae::PF_Param_COLOR => {
                let p =
                    |p: ae::PF_Pixel| format!("a{} r{} g{} b{}", p.alpha, p.red, p.green, p.blue);
                m.note("PF_ColorDef.value", &how, 0, p(u.cd.value));
                m.note("PF_ColorDef.dephault", &how, 0, p(u.cd.dephault));
            }
            t if t == ae::PF_Param_POINT => {
                let t = &u.td;
                m.note("PF_PointDef.x_value", &how, 0, t.x_value);
                m.note("PF_PointDef.y_value", &how, 0, t.y_value);
                m.note(
                    "PF_PointDef.x_dephault",
                    &how,
                    0,
                    format!("{} {}", t.x_dephault, t.y_dephault),
                );
                m.note("PF_PointDef.restrict_bounds", &how, 0, t.restrict_bounds);
            }
            t if t == ae::PF_Param_POINT_3D => {
                let t = &u.point3d_d;
                m.note(
                    "PF_Point3DDef.x_value",
                    &how,
                    0,
                    format!("{:.4} {:.4} {:.4}", t.x_value, t.y_value, t.z_value),
                );
                m.note(
                    "PF_Point3DDef.x_dephault",
                    &how,
                    0,
                    format!(
                        "{:.4} {:.4} {:.4}",
                        t.x_dephault, t.y_dephault, t.z_dephault
                    ),
                );
            }
            t if t == ae::PF_Param_POPUP => {
                m.note("PF_PopupDef.value", &how, 0, u.pd.value);
                m.note(
                    "PF_PopupDef.num_choices",
                    &how,
                    0,
                    format!("{} {}", u.pd.num_choices, u.pd.dephault),
                );
                m.note("PF_PopupDef.u", &how, 0, words(u.pd.u.namesptr));
            }
            t if t == ae::PF_Param_PATH => {
                m.note("PF_PathDef.path_id", &how, 0, u.path_d.path_id);
                m.note("PF_PathDef.dephault", &how, 0, u.path_d.dephault);
            }
            t if t == ae::PF_Param_BUTTON => {
                m.note("PF_ButtonDef.value", &how, 0, u.button_d.value);
                m.note("PF_ButtonDef.u", &how, 0, words(u.button_d.u.namesptr));
            }
            _ => {}
        }
    }
}

/// # Safety
/// `p` is null or a string.
unsafe fn words(p: *const c_char) -> String {
    if p.is_null() {
        return "null".into();
    }
    // SAFETY: the caller's word.
    format!("{:?}", unsafe { CStr::from_ptr(p) }.to_string_lossy())
}

/// How many parameters the probe has, its input layer too.
fn count() -> i32 {
    params::COUNT.load(std::sync::atomic::Ordering::Relaxed)
}

/// Parameters asked for with `checkout_param`: now, at other times, what is not there.
fn checked_out(m: &mut Moment<'_>) {
    let (Some(out), Some(back)) = (m.i.inter.checkout_param, m.i.inter.checkin_param) else {
        return m.note("inter.checkout_param", "", 0, "null");
    };
    let (now, step, scale, count) = (m.i.current_time, m.i.time_step, m.i.time_scale, count());
    let effect = m.i.effect_ref;
    let get = |k: i32, time: i32, scale: u32| {
        log::at(&format!("frames: checkout_param {k} at {time}/{scale}"));
        // SAFETY: all-zero is a valid definition; the call of the protocol.
        unsafe {
            let mut d: ae::PF_ParamDef = std::mem::zeroed();
            d.param_type = -77;
            let err = out(effect, k, time, step, scale, &mut d);
            (err, d)
        }
    };
    let mut seen = Vec::new();
    for k in 0..count.clamp(0, 64) {
        let (err, d) = get(k, now, scale);
        seen.push(("now".to_owned(), k, err, d));
    }
    for (what, time, scale) in [
        ("a step later", now + step, scale),
        ("long before", -7 * scale as i32, scale),
        ("long after", 1000 * scale as i32, scale),
        ("now in another scale", now * 3, scale * 3),
    ] {
        for k in [
            params::FLOAT as i32,
            params::POINT as i32,
            0,
            params::LAYER as i32,
        ] {
            let (err, d) = get(k, time, scale);
            seen.push((what.to_owned(), k, err, d));
        }
    }
    for (what, k, err, mut d) in seen {
        let how = format!(
            "{what} [{}]",
            if k < count {
                k.to_string()
            } else {
                format!("count + {}", k - count)
            }
        );
        m.note("inter.checkout_param", &how, err, d.param_type);
        if err == 0 && d.param_type != -77 {
            definition(m, &format!("checkout_param {what}"), k.max(0) as usize, &d);
            // SAFETY: checked out above.
            let err = unsafe { back(effect, &mut d) };
            m.note("inter.checkin_param", &how, err, "");
        }
    }
}

fn request(m: &mut Moment<'_>, r: &ae::PF_RenderRequest) {
    m.note("PF_RenderRequest.rect", "", 0, rect(r.rect));
    m.note("PF_RenderRequest.field", "", 0, r.field);
    m.note("PF_RenderRequest.channel_mask", "", 0, r.channel_mask);
    m.note(
        "PF_RenderRequest.preserve_rgb_of_zero_alpha",
        "",
        0,
        r.preserve_rgb_of_zero_alpha,
    );
}

/// Checkout ids of this group: the skeleton's own are below.
const MINE: i32 = 7100;
/// One that is asked for two areas.
const TWICE: i32 = MINE + 60;

fn pre_render(m: &mut Moment<'_>) {
    let x = m.extra.cast::<ae::PF_PreRenderExtra>();
    // SAFETY: the command's extra.
    let (input, output, cb) = unsafe { (*(*x).input, *(*x).output, *(*x).cb) };
    request(m, &input.output_request);
    m.note("PF_PreRenderInput.bitdepth", "", 0, input.bitdepth);
    m.note("PF_PreRenderInput.gpu_data", "", 0, null(input.gpu_data));
    m.note("PF_PreRenderInput.what_gpu", "", 0, input.what_gpu);
    m.note(
        "PF_PreRenderInput.device_index",
        "",
        0,
        input.device_index as i32,
    );
    m.note(
        "PF_PreRenderOutput.result_rect",
        "on entry",
        0,
        rect(output.result_rect),
    );
    m.note(
        "PF_PreRenderOutput.max_result_rect",
        "on entry",
        0,
        rect(output.max_result_rect),
    );
    m.note(
        "PF_PreRenderOutput.flags",
        "on entry",
        0,
        format!("{} {}", output.flags, output.solid),
    );
    m.note(
        "PF_PreRenderOutput.pre_render_data",
        "on entry",
        0,
        null(output.pre_render_data),
    );
    let Some(checkout) = cb.checkout_layer else {
        return m.note("pre_render.checkout_layer", "", 0, "null");
    };
    let whole = input.output_request;
    let of = |l, t, r, b| ae::PF_RenderRequest {
        rect: ae::PF_LRect {
            left: l,
            top: t,
            right: r,
            bottom: b,
        },
        ..whole
    };
    let r = whole.rect;
    let layer = params::LAYER as i32;
    let (now, step, scale) = (m.i.current_time, m.i.time_step, m.i.time_scale);
    let same = |time| (time, scale);
    let asks: [(&str, i32, ae::PF_RenderRequest, (i32, u32)); 15] = [
        ("as asked", 0, whole, same(now)),
        (
            "a part",
            0,
            of(r.left + 10, r.top + 5, r.left + 40, r.top + 25),
            same(now),
        ),
        ("far more", 0, of(-5000, -5000, 5000, 5000), same(now)),
        ("outside", 0, of(9000, 9000, 9100, 9100), same(now)),
        ("nothing", 0, of(0, 0, 0, 0), same(now)),
        ("inside out", 0, of(30, 30, 10, 10), same(now)),
        (
            "only alpha",
            0,
            ae::PF_RenderRequest {
                channel_mask: ae::PF_ChannelMask_ALPHA as _,
                ..whole
            },
            same(now),
        ),
        (
            "colour of clear pixels",
            0,
            ae::PF_RenderRequest {
                preserve_rgb_of_zero_alpha: 1,
                ..whole
            },
            same(now),
        ),
        ("a step later", 0, whole, same(now + step)),
        ("a step before", 0, whole, same(now - step)),
        ("long after", 0, whole, same(1000 * scale as i32)),
        ("now in another scale", 0, whole, (now * 3, scale * 3)),
        ("the layer parameter", layer, whole, same(now)),
        (
            "the layer parameter, far more",
            layer,
            of(-5000, -5000, 5000, 5000),
            same(now),
        ),
        ("not a layer", params::FLOAT as i32, whole, same(now)),
    ];
    for (n, (what, index, req, (time, scale))) in asks.into_iter().enumerate() {
        log::at(&format!("frames: checkout_layer {what}"));
        // SAFETY: all-zero is a valid result; the call of the protocol.
        let (err, res) = unsafe {
            let mut res: ae::PF_CheckoutResult = std::mem::zeroed();
            res.ref_width = -77;
            let err = checkout(
                m.i.effect_ref,
                index,
                MINE + n as i32,
                &req,
                time,
                step,
                scale,
                &mut res,
            );
            (err, res)
        };
        m.note(
            "PF_CheckoutResult.result_rect",
            what,
            err,
            rect(res.result_rect),
        );
        m.note(
            "PF_CheckoutResult.max_result_rect",
            what,
            err,
            rect(res.max_result_rect),
        );
        m.note("PF_CheckoutResult.par", what, err, ratio(res.par));
        m.note("PF_CheckoutResult.solid", what, err, res.solid);
        m.note(
            "PF_CheckoutResult.ref_width",
            what,
            err,
            format!("{} x {}", res.ref_width, res.ref_height),
        );
    }
    // The same id for two areas, one after the other (a scene of its own: AE may not
    // come back from it).
    if m.case == Some(139) {
        let part = of(r.left + 10, r.top + 5, r.left + 40, r.top + 25);
        for (what, req) in [("twice, a part", part), ("twice, all", whole)] {
            log::at(&format!("frames: checkout_layer {what}"));
            // SAFETY: all-zero is a valid result; the call of the protocol.
            let (err, res) = unsafe {
                let mut res: ae::PF_CheckoutResult = std::mem::zeroed();
                let err = checkout(m.i.effect_ref, 0, TWICE, &req, now, step, scale, &mut res);
                (err, res)
            };
            let got = format!("{} of {}", rect(res.result_rect), rect(res.max_result_rect));
            m.note("PF_CheckoutResult.result_rect", what, err, got);
        }
    }
    if let Some(mix) = cb.GuidMixInPtr {
        let bytes = [1u8; 16];
        // SAFETY: as many bytes as said.
        let err = unsafe { mix(m.i.effect_ref, 16, bytes.as_ptr().cast()) };
        m.note("pre_render.GuidMixInPtr", "16 bytes", err, "");
    } else {
        m.note("pre_render.GuidMixInPtr", "", 0, "null");
    }
}

fn smart_render(m: &mut Moment<'_>) {
    let x = m.extra.cast::<ae::PF_SmartRenderExtra>();
    // SAFETY: the command's extra.
    let (input, cb) = unsafe { (*(*x).input, *(*x).cb) };
    request(m, &input.output_request);
    m.note("PF_SmartRenderInput.bitdepth", "", 0, input.bitdepth);
    m.note("PF_SmartRenderInput.gpu_data", "", 0, null(input.gpu_data));
    m.note("PF_SmartRenderInput.what_gpu", "", 0, input.what_gpu);
    m.note(
        "PF_SmartRenderInput.device_index",
        "",
        0,
        input.device_index as i32,
    );
    let (Some(pixels), Some(back), Some(output)) = (
        cb.checkout_layer_pixels,
        cb.checkin_layer_pixels,
        cb.checkout_output,
    ) else {
        return m.note("smart_render.callbacks", "", 0, "null");
    };
    let effect = m.i.effect_ref;
    let mark = std::ptr::without_provenance_mut::<ae::PF_EffectWorld>(16);
    let whats = [
        "as asked",
        "a part",
        "far more",
        "outside",
        "nothing",
        "inside out",
        "only alpha",
        "colour of clear pixels",
        "a step later",
        "a step before",
        "long after",
        "now in another scale",
        "the layer parameter",
        "the layer parameter, far more",
        "not a layer",
    ];
    for (n, what) in whats.iter().enumerate() {
        if *what == "not a layer" {
            // (AE refused it.)
            continue;
        }
        log::at(&format!("frames: checkout_layer_pixels {what}"));
        let id = MINE + n as i32;
        let mut w = mark;
        // SAFETY: the calls of the protocol.
        let err = unsafe { pixels(effect, id, &mut w) };
        let state = if w == mark { "untouched" } else { null(w) };
        m.note("smart_render.checkout_layer_pixels", what, err, state);
        if w != mark && !w.is_null() {
            // SAFETY: a world the host gave.
            let got = unsafe { *w };
            world(m, &format!("checked out {what}"), &got);
            m.note(
                "smart_render.checkout_layer_pixels",
                &format!("{what}, its middle"),
                err,
                middle(&got, m.depth.unwrap_or(8)),
            );
            if n == 0 {
                let mut again = mark;
                // SAFETY: as above.
                let err = unsafe { pixels(effect, id, &mut again) };
                let same = if again == w {
                    "the same world"
                } else if again == mark {
                    "untouched"
                } else {
                    null(again)
                };
                m.note("smart_render.checkout_layer_pixels", "twice", err, same);
            }
        }
        // SAFETY: as above.
        let err = unsafe { back(effect, id) };
        m.note("smart_render.checkin_layer_pixels", what, err, "");
    }
    // A layer that was given back, and one nobody asked for.
    for (what, id) in [
        ("given back, asked for again", MINE),
        ("clear pixels given back, asked for again", MINE + 7),
        ("an id nobody asked for", MINE + 900),
        ("an id asked for twice", TWICE),
    ] {
        if id == TWICE && m.case != Some(139) {
            continue;
        }
        log::at(&format!("frames: checkout_layer_pixels {what}"));
        let mut w = mark;
        // SAFETY: the calls of the protocol.
        let err = unsafe { pixels(effect, id, &mut w) };
        let state = if w == mark { "untouched" } else { null(w) };
        m.note("smart_render.checkout_layer_pixels", what, err, state);
        if w != mark && !w.is_null() {
            // SAFETY: a world the host gave.
            let got = unsafe { *w };
            world(m, &format!("checked out {what}"), &got);
        }
        // SAFETY: as above.
        let err = unsafe { back(effect, id) };
        m.note("smart_render.checkin_layer_pixels", what, err, "");
    }
    // SAFETY: as above.
    unsafe {
        log::at("frames: checkout_output");
        let mut o = mark;
        let err = output(effect, &mut o);
        m.note(
            "smart_render.checkout_output",
            "",
            err,
            if o == mark { "untouched" } else { null(o) },
        );
        if o != mark && !o.is_null() {
            let got = *o;
            world(m, "checkout_output", &got);
            let mut again = mark;
            let err = output(effect, &mut again);
            m.note(
                "smart_render.checkout_output",
                "twice",
                err,
                if again == o {
                    "the same world"
                } else {
                    "another"
                },
            );
        }
    }
    if let Some(abort) = m.i.inter.abort {
        // SAFETY: as above.
        let err = unsafe { abort(effect) };
        m.note("inter.abort", "", err, "");
    }
    if let Some(progress) = m.i.inter.progress {
        for (a, b) in [(0, 10), (10, 10), (20, 10), (0, 0)] {
            // SAFETY: as above.
            let err = unsafe { progress(effect, a, b) };
            m.note("inter.progress", &format!("{a} of {b}"), err, "");
        }
    }
}
