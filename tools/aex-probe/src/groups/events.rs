//! `PF_Cmd_EVENT`, what a plug-in asks and draws with during one (the event's
//! own callbacks, Drawbot, the overlay theme, the app suite), and the
//! functions of arbitrary data the host has a plug-in run.
//!
//! The effect has two parameters for it: a control it draws itself, and
//! arbitrary data that has one too ([`DATA`]).

// All of it is calls through the host's pointers.
#![allow(
    unsafe_op_in_unsafe_fn,
    clippy::missing_safety_doc,
    clippy::too_many_arguments
)]

use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};

use after_effects_sys as ae;

use crate::Moment;

const OK: i32 = 0;

/// The id of the arbitrary data's kind, given back with every function.
pub const DATA_ID: i16 = 0x2B7;

/// What the arbitrary data holds. (Plain numbers: it is its own flat form.)
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Data {
    mark: u32,
    /// Which function made it (see [`MADE`]).
    made: u32,
    value: f64,
}

const MARK: u32 = 0x4441_5441;
const MADE: [&str; 7] = [
    "default",
    "new",
    "copy",
    "interp",
    "unflatten",
    "scan",
    "set",
];

pub fn ask(m: &mut Moment<'_>) {
    // SAFETY: the host's pointers, during its command.
    unsafe {
        drawing_context(m);
        if m.is(ae::PF_Cmd_PARAMS_SETUP as u32) {
            register(m);
        } else if m.is(ae::PF_Cmd_EVENT as u32) && !m.extra.is_null() {
            event(m);
        } else if m.is(ae::PF_Cmd_ARBITRARY_CALLBACK as u32) && !m.extra.is_null() {
            arbitrary(m);
        } else if m.renders() && matches!(m.case, Some(18..=20)) {
            data_now(m);
        }
    }
}

/// What a panel with a picture says of where things are, by the size of the layer
/// (each layout has one of its own).
pub fn handles(m: &mut Moment<'_>) {
    // SAFETY: the host's pointers, during its command.
    unsafe {
        if m.is(ae::PF_Cmd_PARAMS_SETUP as u32) {
            register(m);
        } else if m.is(ae::PF_Cmd_EVENT as u32) && !m.extra.is_null() {
            let extra = &mut *m.extra.cast::<ae::PF_EventExtra>();
            let context = (!extra.contextH.is_null()).then(|| (*extra.contextH).as_mut());
            let window = context.flatten().map_or(-1, |c| c.w_type as i32);
            let place = match window {
                w if w == ae::PF_Window_COMP as i32 => "comp",
                w if w == ae::PF_Window_LAYER as i32 => "layer",
                _ => return,
            };
            if extra.e_type as i32 != ae::PF_Event_DRAW as i32 {
                return;
            }
            let win = &extra.effect_win;
            let port = [win.index as i32, win.area as i32, win.current_frame.left as i32, win.current_frame.top as i32];
            let on = format!("{place}, layer {}x{}", m.i.width, m.i.height);
            m.note("PF_ItemWindowInfo.port_rect", &on, OK, format!("{port:?}"));
            geometry(m, extra, &on);
        }
    }
}

/// Whether an OpenGL context is current in this command (plug-ins make and delete
/// what they draw with in it).
unsafe fn drawing_context(m: &mut Moment<'_>) {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        }
        // (RTLD_DEFAULT: only where the host has it loaded.)
        let everywhere = std::ptr::without_provenance_mut(-2isize as usize);
        let f = dlsym(everywhere, c"CGLGetCurrentContext".as_ptr());
        let now = if f.is_null() {
            "OpenGL is not loaded"
        } else if std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> *mut c_void>(f)()
            .is_null()
        {
            "none"
        } else {
            "one is current"
        };
        let which = if m.is(ae::PF_Cmd_EVENT as u32) && !m.extra.is_null() {
            format!("event {}", (*m.extra.cast::<ae::PF_EventExtra>()).e_type)
        } else {
            String::from("a command")
        };
        m.note("CGLGetCurrentContext", &which, OK, now);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = m;
}

// -------------------------------------------------- the two parameters

/// The definitions of the drawn control and of the arbitrary data. `new`:
/// makes a handle of the host's.
pub unsafe fn definitions(i: &ae::PF_InData) -> [ae::PF_ParamDef; 2] {
    let mut control: ae::PF_ParamDef = std::mem::zeroed();
    control.param_type = ae::PF_Param_NO_DATA as _;
    control.ui_flags = ae::PF_PUI_CONTROL as _;
    (control.ui_width, control.ui_height) = (180, 42);
    name(&mut control, b"Drawn");
    let mut data: ae::PF_ParamDef = std::mem::zeroed();
    data.param_type = ae::PF_Param_ARBITRARY_DATA as _;
    data.ui_flags = ae::PF_PUI_CONTROL as _;
    (data.ui_width, data.ui_height) = (120, 24);
    data.flags = 0;
    name(&mut data, b"Data");
    data.u.arb_d.id = DATA_ID;
    data.u.arb_d.dephault = make(i, 0, 10.0);
    data.u.arb_d.value = null_mut();
    data.u.arb_d.refconPV = std::ptr::without_provenance_mut(0x5150);
    [control, data]
}

unsafe fn name(def: &mut ae::PF_ParamDef, text: &[u8]) {
    for (to, from) in def.name_do_not_use_directly.iter_mut().zip(text) {
        *to = *from as c_char;
    }
}

unsafe fn make(i: &ae::PF_InData, made: u32, value: f64) -> ae::PF_ArbitraryH {
    let u = &*i.utils;
    let (Some(new), Some(lock), Some(unlock)) =
        (u.host_new_handle, u.host_lock_handle, u.host_unlock_handle)
    else {
        return null_mut();
    };
    let h = new(size_of::<Data>() as _);
    if h.is_null() {
        return null_mut();
    }
    lock(h).cast::<Data>().write(Data {
        mark: MARK,
        made,
        value,
    });
    unlock(h);
    h.cast()
}

unsafe fn read(i: &ae::PF_InData, h: ae::PF_ArbitraryH) -> Option<Data> {
    if h.is_null() {
        return None;
    }
    let u = &*i.utils;
    let at = u.host_lock_handle?(h.cast());
    let data = at.cast::<Data>().as_ref().copied();
    u.host_unlock_handle?(h.cast());
    data.filter(|d| d.mark == MARK)
}

fn told(data: Option<Data>) -> String {
    match data {
        Some(d) => format!(
            "{} {:.4}",
            MADE.get(d.made as usize).unwrap_or(&"?"),
            d.value
        ),
        None => "none".into(),
    }
}

// ------------------------------------------------------- arbitrary data

/// What the host says the data is in this frame, and a second on.
unsafe fn data_now(m: &mut Moment<'_>) {
    let i = *m.i;
    let (Some(out), Some(back)) = (i.inter.checkout_param, i.inter.checkin_param) else {
        return;
    };
    for later in [0, 1] {
        let time = i.current_time + later * i.time_scale as i32;
        let mut p: ae::PF_ParamDef = std::mem::zeroed();
        let index = crate::params::DATA as i32;
        let err = out(i.effect_ref, index, time, i.time_step, i.time_scale, &mut p);
        let said = format!(
            "{}, default {}",
            told(read(&i, p.u.arb_d.value)),
            told(read(&i, p.u.arb_d.dephault))
        );
        m.note("data in a frame", &format!("{later} s on"), err, said);
        back(i.effect_ref, &mut p);
    }
}

/// (AE's places for an answer are not aligned: a keyframe's is in the middle of
/// its stream's bytes.)
unsafe fn arbitrary(m: &mut Moment<'_>) {
    let extra = &mut *m.extra.cast::<ae::PF_ArbParamsExtra>();
    let i = *m.i;
    let u = &mut extra.u;
    let has = |p: bool| if p { "null" } else { "set" };
    // What is there besides, the same for all.
    let around = format!(
        "id {} params {} output {} in_data time {} step {} scale {} size {}x{}",
        extra.id == DATA_ID,
        has(m.params.is_null()),
        has(m.output.is_null()),
        i.current_time,
        i.time_step,
        i.time_scale,
        i.width,
        i.height,
    );
    let which = extra.which_function as i32;
    let refcon = |p: *mut c_void| {
        if p.addr() == 0x5150 {
            "refcon"
        } else {
            "no refcon"
        }
    };
    const NONE: i32 = ae::PF_Err_NONE as i32;
    let (function, case, value) = match which {
        w if w == ae::PF_Arbitrary_NEW_FUNC as i32 => {
            let p = &mut u.new_func_params;
            p.arbPH.write_unaligned(make(&i, 1, 20.0));
            ("NEW_FUNC", String::new(), refcon(p.refconPV).to_owned())
        }
        w if w == ae::PF_Arbitrary_DISPOSE_FUNC as i32 => {
            let p = &mut u.dispose_func_params;
            let had = told(read(&i, p.arbH));
            if !p.arbH.is_null()
                && let Some(f) = (*i.utils).host_dispose_handle
            {
                f(p.arbH.cast());
            }
            ("DISPOSE_FUNC", had, refcon(p.refconPV).to_owned())
        }
        w if w == ae::PF_Arbitrary_COPY_FUNC as i32 => {
            let p = &mut u.copy_func_params;
            let from = read(&i, p.src_arbH);
            let to = has(p.dst_arbPH.read_unaligned().is_null());
            let value = crate::log::told_data().or(from.map(|d| d.value));
            p.dst_arbPH
                .write_unaligned(make(&i, 2, value.unwrap_or(-1.0)));
            (
                "COPY_FUNC",
                told(from),
                format!("{} to {to}", refcon(p.refconPV)),
            )
        }
        w if w == ae::PF_Arbitrary_FLAT_SIZE_FUNC as i32 => {
            let p = &mut u.flat_size_func_params;
            p.flat_data_sizePLu.write_unaligned(size_of::<Data>() as _);
            (
                "FLAT_SIZE_FUNC",
                told(read(&i, p.arbH)),
                refcon(p.refconPV).to_owned(),
            )
        }
        w if w == ae::PF_Arbitrary_FLATTEN_FUNC as i32 => {
            let p = &mut u.flatten_func_params;
            let data = read(&i, p.arbH);
            if let Some(d) = data
                && p.buf_sizeLu as usize >= size_of::<Data>()
            {
                p.flat_dataPV.cast::<Data>().write_unaligned(d);
            }
            (
                "FLATTEN_FUNC",
                told(data),
                format!("{} room {}", refcon(p.refconPV), p.buf_sizeLu),
            )
        }
        w if w == ae::PF_Arbitrary_UNFLATTEN_FUNC as i32 => {
            let p = &mut u.unflatten_func_params;
            let flat = p.flat_dataPV.cast::<Data>();
            let fits = !flat.is_null() && p.buf_sizeLu as usize >= size_of::<Data>();
            let data = fits
                .then(|| flat.read_unaligned())
                .filter(|d| d.mark == MARK);
            p.arbPH
                .write_unaligned(make(&i, 4, data.map_or(-1.0, |d| d.value)));
            (
                "UNFLATTEN_FUNC",
                told(data),
                format!("{} length {}", refcon(p.refconPV), p.buf_sizeLu),
            )
        }
        w if w == ae::PF_Arbitrary_INTERP_FUNC as i32 => {
            let p = &mut u.interp_func_params;
            let (a, b) = (read(&i, p.left_arbH), read(&i, p.right_arbH));
            let to = has(p.interpPH.read_unaligned().is_null());
            let (x, y) = (a.map_or(-1.0, |d| d.value), b.map_or(-1.0, |d| d.value));
            p.interpPH.write_unaligned(make(&i, 3, x + (y - x) * p.tF));
            let case = format!("{} and {} at {:.4}", told(a), told(b), p.tF);
            (
                "INTERP_FUNC",
                case,
                format!("{} to {to}", refcon(p.refconPV)),
            )
        }
        w if w == ae::PF_Arbitrary_COMPARE_FUNC as i32 => {
            let p = &mut u.compare_func_params;
            let (a, b) = (read(&i, p.a_arbH), read(&i, p.b_arbH));
            let (x, y) = (a.map(|d| d.value), b.map(|d| d.value));
            let compared = match x.partial_cmp(&y) {
                Some(std::cmp::Ordering::Equal) => ae::PF_ArbCompare_EQUAL,
                Some(std::cmp::Ordering::Less) => ae::PF_ArbCompare_LESS,
                Some(std::cmp::Ordering::Greater) => ae::PF_ArbCompare_MORE,
                None => ae::PF_ArbCompare_NOT_EQUAL,
            } as _;
            p.compareP.write_unaligned(compared);
            (
                "COMPARE_FUNC",
                format!("{} and {}", told(a), told(b)),
                refcon(p.refconPV).to_owned(),
            )
        }
        w if w == ae::PF_Arbitrary_PRINT_SIZE_FUNC as i32 => {
            let p = &mut u.print_size_func_params;
            p.print_sizePLu.write_unaligned(32);
            (
                "PRINT_SIZE_FUNC",
                told(read(&i, p.arbH)),
                refcon(p.refconPV).to_owned(),
            )
        }
        w if w == ae::PF_Arbitrary_PRINT_FUNC as i32 => {
            let p = &mut u.print_func_params;
            let data = read(&i, p.arbH);
            let text = format!("data {:.3}\0", data.map_or(-1.0, |d| d.value));
            let room = p.print_sizeLu as usize;
            if !p.print_bufferPC.is_null() && room >= text.len() {
                std::ptr::copy_nonoverlapping(text.as_ptr(), p.print_bufferPC.cast(), text.len());
            }
            let value = format!("{} flags {} room {room}", refcon(p.refconPV), p.print_flags);
            ("PRINT_FUNC", told(data), value)
        }
        w if w == ae::PF_Arbitrary_SCAN_FUNC as i32 => {
            let p = &mut u.scan_func_params;
            let n = (p.bytes_to_scanLu as usize).min(64);
            let text = std::slice::from_raw_parts(p.bufPC.cast::<u8>(), n);
            let text = String::from_utf8_lossy(text).into_owned();
            p.arbPH.write_unaligned(make(&i, 5, 50.0));
            ("SCAN_FUNC", text, refcon(p.refconPV).to_owned())
        }
        _ => ("unknown", format!("{which}"), String::new()),
    };
    let name = format!("PF_Arbitrary.PF_Arbitrary_{function}");
    m.note(&name, &case, NONE, value);
    m.note(&name, "around it", NONE, around);
}

// --------------------------------------------------------------- events

unsafe fn register(m: &mut Moment<'_>) {
    let Some(f) = m.i.inter.register_ui else {
        m.note("inter.register_ui", "slot", OK, "null");
        return;
    };
    let me = m.i.effect_ref;
    let mut info: ae::_PF_CustomUIInfo = std::mem::zeroed();
    info.events =
        (ae::PF_CustomEFlag_COMP | ae::PF_CustomEFlag_LAYER | ae::PF_CustomEFlag_EFFECT) as _;
    info.comp_ui_alignment = ae::PF_UIAlignment_NONE as _;
    info.layer_ui_alignment = ae::PF_UIAlignment_NONE as _;
    info.preview_ui_alignment = ae::PF_UIAlignment_NONE as _;
    let err = f(me, &mut info);
    m.note("inter.register_ui", "comp, layer, effect", err as i32, "");
}

fn frame(r: &ae::PF_UnionableRect) -> String {
    format!("{},{},{},{}", r.left, r.top, r.right, r.bottom)
}

unsafe fn event(m: &mut Moment<'_>) {
    let extra = &mut *m.extra.cast::<ae::PF_EventExtra>();
    let null_or_set = |p: bool| if p { "null" } else { "set" };
    let context = (!extra.contextH.is_null())
        .then(|| (*extra.contextH).as_mut())
        .flatten();
    let window = context.as_ref().map_or(-1, |c| c.w_type as i32);
    let kinds = [
        (ae::PF_Event_NEW_CONTEXT as i32, "NEW_CONTEXT"),
        (ae::PF_Event_ACTIVATE as i32, "ACTIVATE"),
        (ae::PF_Event_DO_CLICK as i32, "DO_CLICK"),
        (ae::PF_Event_DRAG as i32, "DRAG"),
        (ae::PF_Event_DRAW as i32, "DRAW"),
        (ae::PF_Event_DEACTIVATE as i32, "DEACTIVATE"),
        (ae::PF_Event_CLOSE_CONTEXT as i32, "CLOSE_CONTEXT"),
        (ae::PF_Event_IDLE as i32, "IDLE"),
        (ae::PF_Event_ADJUST_CURSOR as i32, "ADJUST_CURSOR"),
        (ae::PF_Event_KEYDOWN as i32, "KEYDOWN"),
        (ae::PF_Event_MOUSE_EXITED as i32, "MOUSE_EXITED"),
    ];
    let kind = extra.e_type as i32;
    let kind = kinds
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("another", |(_, n)| n);
    let place = match window {
        w if w == ae::PF_Window_COMP as i32 => "comp",
        w if w == ae::PF_Window_LAYER as i32 => "layer",
        w if w == ae::PF_Window_EFFECT as i32 => "effect",
        _ => "?",
    };
    let win = &extra.effect_win;
    let on = format!("{kind} in {place} index {} area {}", win.index, win.area);
    let event = format!("PF_Event.PF_Event_{kind}");
    if let Some(c) = context {
        m.note(
            &event,
            &format!("{on} context"),
            OK,
            format!(
                "magic {} state {:?} pane {} jobs {} draw {}",
                c.magic == ae::PF_CONTEXT_MAGIC as _,
                c.plugin_state,
                null_or_set(c.reserved_paneP.is_null()),
                null_or_set(c.reserved_job_manageP.is_null()),
                null_or_set(c.reserved_drawref.is_null()),
            ),
        );
        // Whether it is there again with the next event.
        c.plugin_state[0] = 41;
    } else {
        m.note(&event, &format!("{on} context"), OK, "null");
    }
    m.note(
        &event,
        &format!("{on} frame"),
        OK,
        format!(
            "current {} title {} offset {} in flags {:#x} out flags {:#x}",
            frame(&win.current_frame),
            frame(&win.param_title_frame),
            win.horiz_offset,
            extra.evt_in_flags,
            extra.evt_out_flags,
        ),
    );
    let i = *m.i;
    m.note(
        &event,
        &format!("{on} in_data"),
        OK,
        format!(
            "time {} step {} scale {} size {}x{} extent {},{},{},{} down {}/{} {}/{} quality {} params {} output {} sequence {}",
            i.current_time,
            i.time_step,
            i.time_scale,
            i.width,
            i.height,
            i.extent_hint.left,
            i.extent_hint.top,
            i.extent_hint.right,
            i.extent_hint.bottom,
            i.downsample_x.num,
            i.downsample_x.den,
            i.downsample_y.num,
            i.downsample_y.den,
            i.quality,
            null_or_set(m.params.is_null()),
            null_or_set(m.output.is_null()),
            null_or_set(i.sequence_data.is_null()),
        ),
    );
    match kind {
        "DRAW" => {
            let d = extra.u.draw;
            let value = format!("update {} depth {}", frame(&d.update_rect), d.depth);
            m.note(&event, &format!("{on} draw"), OK, value);
            geometry(m, extra, &on);
            draw(m, extra, &on);
        }
        "DO_CLICK" | "DRAG" => {
            let c = &mut extra.u.do_click;
            let value = format!(
                "clicks {} modifiers {:#x} refcon {:?} send_drag {} last {}",
                c.num_clicks, c.modifiers, c.continue_refcon, c.send_drag, c.last_time
            );
            c.continue_refcon[0] = 17;
            c.send_drag = 1;
            m.note(&event, &format!("{on} click"), OK, value);
            geometry(m, extra, &on);
        }
        "KEYDOWN" => {
            let k = extra.u.key_down;
            let value = format!("code {:#x} modifiers {:#x}", k.keycode, k.modifiers);
            m.note(&event, &format!("{on} key"), OK, value);
        }
        "ADJUST_CURSOR" => {
            let c = extra.u.adjust_cursor;
            let value = format!("cursor {} modifiers {:#x}", c.set_cursor, c.modifiers);
            m.note(&event, &format!("{on} cursor"), OK, value);
        }
        _ => {}
    }
    application(m, extra, &on);
}

unsafe fn geometry(m: &mut Moment<'_>, extra: &mut ae::PF_EventExtra, on: &str) {
    let (cbs, context) = (extra.cbs, extra.contextH);
    let i = *m.i;
    m.note(
        "PF_EventExtra.cbs.refcon",
        on,
        OK,
        if cbs.refcon.is_null() { "null" } else { "set" },
    );
    let fixed = |v: f64| (v * 65536.0) as ae::PF_Fixed;
    let shown = |p: ae::PF_FixedPoint| {
        format!(
            "{:.4} {:.4}",
            f64::from(p.x) / 65536.0,
            f64::from(p.y) / 65536.0
        )
    };
    for (x, y) in [(0.0, 0.0), (10.0, 20.0), (100.5, 50.25)] {
        let case = format!("{on} at {x} {y}");
        for (name, f) in [
            ("layer_to_comp", cbs.layer_to_comp),
            ("comp_to_layer", cbs.comp_to_layer),
        ] {
            let mut p = ae::PF_FixedPoint {
                x: fixed(x),
                y: fixed(y),
            };
            if let Some(f) = f {
                let err = f(
                    cbs.refcon,
                    context,
                    i.current_time,
                    i.time_scale as _,
                    &mut p,
                );
                m.note(
                    &format!("PF_EventExtra.cbs.{name}"),
                    &case,
                    err as i32,
                    shown(p),
                );
            }
        }
        for (name, f) in [
            ("source_to_frame", cbs.source_to_frame),
            ("frame_to_source", cbs.frame_to_source),
        ] {
            let mut p = ae::PF_FixedPoint {
                x: fixed(x),
                y: fixed(y),
            };
            if let Some(f) = f {
                let err = f(cbs.refcon, context, &mut p);
                m.note(
                    &format!("PF_EventExtra.cbs.{name}"),
                    &case,
                    err as i32,
                    shown(p),
                );
            }
        }
    }
    let table = |t: &ae::PF_FloatMatrix| {
        let rows = t.mat.iter().flatten().map(|v| format!("{v:.4}"));
        rows.collect::<Vec<_>>().join(" ")
    };
    let mut t: ae::PF_FloatMatrix = std::mem::zeroed();
    if let Some(f) = cbs.get_layer2comp_xform {
        let err = f(
            cbs.refcon,
            context,
            i.current_time,
            i.time_scale as _,
            &mut t,
        );
        m.note(
            "PF_EventExtra.cbs.get_layer2comp_xform",
            on,
            err as i32,
            table(&t),
        );
    }
    if let Some(f) = cbs.get_comp2layer_xform {
        let mut exists = -7;
        let err = f(
            cbs.refcon,
            context,
            i.current_time,
            i.time_scale as _,
            &mut exists,
            &mut t,
        );
        let value = format!("exists {exists} {}", table(&t));
        m.note(
            "PF_EventExtra.cbs.get_comp2layer_xform",
            on,
            err as i32,
            value,
        );
    }
    if let Some(f) = cbs.info_draw_text {
        let err = f(cbs.refcon, c"one".as_ptr(), null());
        m.note("PF_EventExtra.cbs.info_draw_text", on, err as i32, "");
    }
    if let Some(f) = cbs.info_draw_color {
        let c = ae::PF_Pixel {
            alpha: 255,
            red: 1,
            green: 2,
            blue: 3,
        };
        m.note(
            "PF_EventExtra.cbs.info_draw_color",
            on,
            f(cbs.refcon, c) as i32,
            "",
        );
    }
}

// -------------------------------------------------------------- drawbot

unsafe fn draw(m: &mut Moment<'_>, extra: &mut ae::PF_EventExtra, on: &str) {
    let ui =
        m.suite::<ae::PF_EffectCustomUISuite2>(c"PF Effect Custom UI Suite".to_bytes_with_nul(), 2);
    let tables = (
        m.suite::<ae::DRAWBOT_DrawbotSuite1>(c"DRAWBOT Draw Suite".to_bytes_with_nul(), 1),
        m.suite::<ae::DRAWBOT_SupplierSuite1>(c"DRAWBOT Supplier Suite".to_bytes_with_nul(), 1),
        m.suite::<ae::DRAWBOT_SurfaceSuite1>(c"DRAWBOT Surface Suite".to_bytes_with_nul(), 1),
        m.suite::<ae::DRAWBOT_PathSuite1>(c"DRAWBOT Path Suite".to_bytes_with_nul(), 1),
        m.suite::<ae::DRAWBOT_PenSuite1>(c"DRAWBOT Pen Suite".to_bytes_with_nul(), 1),
        m.suite::<ae::DRAWBOT_ImageSuite1>(c"DRAWBOT Image Suite".to_bytes_with_nul(), 1),
    );
    let (Ok(ui), (Ok(bot), Ok(supplier), Ok(surface), Ok(paths), Ok(pens), Ok(images))) =
        (ui, tables)
    else {
        m.note("DRAWBOT Draw Suite", on, -1, "a suite is missing");
        return;
    };
    let has = |p: bool| if p { "null" } else { "set" };
    /// Calls slot `$f` of `$t`, its name after the owner's.
    macro_rules! call {
        ($t:expr, $owner:literal, $f:ident, $case:expr, ($($a:expr),*), $value:expr) => {{
            let err = $t.$f.map_or(-99_999, |f| f($($a),*) as i32);
            let value = $value;
            m.note(concat!($owner, ".", stringify!($f)), &format!("{on} {}", $case), err, value);
            err
        }};
    }
    let mut drawing: ae::DRAWBOT_DrawRef = null_mut();
    call!(
        ui,
        "PF Effect Custom UI Suite",
        PF_GetDrawingReference,
        "context",
        (extra.contextH, &mut drawing),
        has(drawing.is_null())
    );
    if drawing.is_null() {
        return;
    }
    let (mut make, mut to) = (null_mut(), null_mut());
    call!(
        bot,
        "DRAWBOT Draw Suite",
        GetSupplier,
        "",
        (drawing, &mut make),
        has(make.is_null())
    );
    call!(
        bot,
        "DRAWBOT Draw Suite",
        GetSurface,
        "",
        (drawing, &mut to),
        has(to.is_null())
    );
    if make.is_null() || to.is_null() {
        return;
    }
    macro_rules! asks {
        ($($f:ident),*) => {$(
            let mut yes: ae::DRAWBOT_Boolean = 9;
            call!(supplier, "DRAWBOT Supplier Suite", $f, "", (make, &mut yes), yes);
        )*};
    }
    asks!(
        SupportsText,
        SupportsPixelLayoutBGRA,
        PrefersPixelLayoutBGRA,
        SupportsPixelLayoutARGB,
        PrefersPixelLayoutARGB
    );
    let mut size = -1.0f32;
    call!(
        supplier,
        "DRAWBOT Supplier Suite",
        GetDefaultFontSize,
        "",
        (make, &mut size),
        size
    );
    let mut scale = -1.0f32;
    call!(
        surface,
        "DRAWBOT Surface Suite",
        GetTransformToScreenScale,
        "",
        (to, &mut scale),
        scale
    );

    let color = ae::DRAWBOT_ColorRGBA {
        red: 0.8,
        green: 0.2,
        blue: 0.1,
        alpha: 1.0,
    };
    let (mut pen, mut brush, mut path): (ae::DRAWBOT_PenRef, ae::DRAWBOT_BrushRef, _) =
        (null_mut(), null_mut(), null_mut());
    let (mut font, mut image): (ae::DRAWBOT_FontRef, ae::DRAWBOT_ImageRef) =
        (null_mut(), null_mut());
    call!(
        supplier,
        "DRAWBOT Supplier Suite",
        NewPen,
        "2",
        (make, &color, 2.0, &mut pen),
        has(pen.is_null())
    );
    call!(
        supplier,
        "DRAWBOT Supplier Suite",
        NewBrush,
        "",
        (make, &color, &mut brush),
        has(brush.is_null())
    );
    call!(
        supplier,
        "DRAWBOT Supplier Suite",
        NewPath,
        "",
        (make, &mut path),
        has(path.is_null())
    );
    for s in [0.0f32, 12.0] {
        let mut f = null_mut();
        call!(
            supplier,
            "DRAWBOT Supplier Suite",
            NewDefaultFont,
            format!("{s}"),
            (make, s, &mut f),
            has(f.is_null())
        );
        if !f.is_null() {
            font = f;
        }
    }
    let pixels = [0x40u8; 4 * 4 * 4];
    for layout in 0..10 {
        for (w, h, row) in [(4, 4, 16), (4, 4, 8), (0, 4, 16)] {
            // (Too short a row is not read past: the picture is 64 bytes.)
            let mut i = null_mut();
            let case = format!("layout {layout} {w}x{h} row {row}");
            call!(
                supplier,
                "DRAWBOT Supplier Suite",
                NewImageFromBuffer,
                case,
                (make, w, h, row, layout, pixels.as_ptr().cast(), &mut i),
                has(i.is_null())
            );
            if !i.is_null() {
                if image.is_null() {
                    image = i;
                } else if let Some(f) = supplier.ReleaseObject {
                    f(i.cast());
                }
            }
        }
    }
    if !image.is_null() {
        for s in [2.0f32, 0.0, -1.0] {
            call!(
                images,
                "DRAWBOT Image Suite",
                SetScaleFactor,
                format!("{s}"),
                (image, s),
                ""
            );
        }
    }
    if pen.is_null() || brush.is_null() || path.is_null() {
        return;
    }
    let dashes = [3.0f32, 2.0];
    call!(
        pens,
        "DRAWBOT Pen Suite",
        SetDashPattern,
        "two",
        (pen, dashes.as_ptr(), 2),
        ""
    );
    call!(
        pens,
        "DRAWBOT Pen Suite",
        SetDashPattern,
        "none",
        (pen, dashes.as_ptr(), 0),
        ""
    );
    let point = |x, y| ae::DRAWBOT_PointF32 { x, y };
    let r = ae::DRAWBOT_RectF32 {
        left: 4.0,
        top: 4.0,
        width: 20.0,
        height: 10.0,
    };
    call!(
        paths,
        "DRAWBOT Path Suite",
        LineTo,
        "first",
        (path, 1.0, 1.0),
        ""
    );
    call!(
        paths,
        "DRAWBOT Path Suite",
        MoveTo,
        "",
        (path, 2.0, 2.0),
        ""
    );
    call!(
        paths,
        "DRAWBOT Path Suite",
        BezierTo,
        "",
        (path, &point(3.0, 9.0), &point(12.0, 9.0), &point(15.0, 2.0)),
        ""
    );
    call!(paths, "DRAWBOT Path Suite", AddRect, "", (path, &r), "");
    call!(
        paths,
        "DRAWBOT Path Suite",
        AddArc,
        "",
        (path, &point(30.0, 10.0), 6.0, 0.0, 270.0),
        ""
    );
    call!(paths, "DRAWBOT Path Suite", Close, "", (path), "");
    call!(paths, "DRAWBOT Path Suite", Close, "twice", (path), "");

    let bounds = |b: &ae::DRAWBOT_Rect32| format!("{},{} {}x{}", b.left, b.top, b.width, b.height);
    macro_rules! clip_now {
        ($case:expr) => {{
            let mut b: ae::DRAWBOT_Rect32 = std::mem::zeroed();
            call!(
                surface,
                "DRAWBOT Surface Suite",
                GetClipBounds,
                $case,
                (to, &mut b),
                bounds(&b)
            );
        }};
    }
    clip_now!("at first");
    call!(
        surface,
        "DRAWBOT Surface Suite",
        PushStateStack,
        "",
        (to),
        ""
    );
    for (name, c) in [
        (
            "inside",
            ae::DRAWBOT_Rect32 {
                left: 5,
                top: 5,
                width: 40,
                height: 20,
            },
        ),
        (
            "smaller",
            ae::DRAWBOT_Rect32 {
                left: 10,
                top: 0,
                width: 10,
                height: 100,
            },
        ),
        (
            "empty",
            ae::DRAWBOT_Rect32 {
                left: 10,
                top: 10,
                width: 0,
                height: 0,
            },
        ),
    ] {
        call!(
            surface,
            "DRAWBOT Surface Suite",
            Clip,
            name,
            (to, make, &c),
            ""
        );
        clip_now!(name);
        let mut within: ae::DRAWBOT_Boolean = 9;
        let q = ae::DRAWBOT_Rect32 {
            left: 12,
            top: 6,
            width: 4,
            height: 4,
        };
        call!(
            surface,
            "DRAWBOT Surface Suite",
            IsWithinClipBounds,
            name,
            (to, &q, &mut within),
            within
        );
    }
    call!(
        surface,
        "DRAWBOT Surface Suite",
        PopStateStack,
        "",
        (to),
        ""
    );
    clip_now!("after pop");
    let moved = ae::DRAWBOT_MatrixF32 {
        mat: [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [5.0, 3.0, 1.0]],
    };
    call!(
        surface,
        "DRAWBOT Surface Suite",
        PushStateStack,
        "for a transform",
        (to),
        ""
    );
    call!(
        surface,
        "DRAWBOT Surface Suite",
        Transform,
        "twice, moved",
        (to, &moved),
        ""
    );
    clip_now!("transformed");
    call!(
        surface,
        "DRAWBOT Surface Suite",
        GetTransformToScreenScale,
        "transformed",
        (to, &mut scale),
        scale
    );
    call!(
        surface,
        "DRAWBOT Surface Suite",
        PopStateStack,
        "after a transform",
        (to),
        ""
    );
    call!(
        surface,
        "DRAWBOT Surface Suite",
        PaintRect,
        "",
        (to, &color, &r),
        ""
    );
    call!(
        surface,
        "DRAWBOT Surface Suite",
        FillPath,
        "winding",
        (to, brush, path, ae::kDRAWBOT_FillType_Winding as _),
        ""
    );
    call!(
        surface,
        "DRAWBOT Surface Suite",
        FillPath,
        "even odd",
        (to, brush, path, ae::kDRAWBOT_FillType_EvenOdd as _),
        ""
    );
    call!(
        surface,
        "DRAWBOT Surface Suite",
        StrokePath,
        "",
        (to, pen, path),
        ""
    );
    if !font.is_null() {
        let text: Vec<u16> = "Drawn 文字\0".encode_utf16().collect();
        for align in 0..3 {
            for cut in 0..4 {
                let case = format!("align {align} cut {cut}");
                call!(
                    surface,
                    "DRAWBOT Surface Suite",
                    DrawString,
                    case,
                    (
                        to,
                        brush,
                        font,
                        text.as_ptr().cast(),
                        &point(5.0, 30.0),
                        align,
                        cut,
                        30.0
                    ),
                    ""
                );
            }
        }
    }
    if !image.is_null() {
        for alpha in [0.0f32, 0.5, 1.0, 2.0] {
            call!(
                surface,
                "DRAWBOT Surface Suite",
                DrawImage,
                format!("{alpha}"),
                (to, image, &point(50.0, 5.0), alpha),
                ""
            );
        }
    }
    let mut policy = -1;
    call!(
        surface,
        "DRAWBOT Surface Suite",
        GetInterpolationPolicy,
        "at first",
        (to, &mut policy),
        policy
    );
    for p in 0..4 {
        call!(
            surface,
            "DRAWBOT Surface Suite",
            SetInterpolationPolicy,
            format!("{p}"),
            (to, p),
            ""
        );
        call!(
            surface,
            "DRAWBOT Surface Suite",
            GetInterpolationPolicy,
            format!("after {p}"),
            (to, &mut policy),
            policy
        );
    }
    call!(
        surface,
        "DRAWBOT Surface Suite",
        GetAntiAliasPolicy,
        "at first",
        (to, &mut policy),
        policy
    );
    for p in 0..4 {
        call!(
            surface,
            "DRAWBOT Surface Suite",
            SetAntiAliasPolicy,
            format!("{p}"),
            (to, p),
            ""
        );
        call!(
            surface,
            "DRAWBOT Surface Suite",
            GetAntiAliasPolicy,
            format!("after {p}"),
            (to, &mut policy),
            policy
        );
    }
    call!(surface, "DRAWBOT Surface Suite", Flush, "", (to), "");
    for (name, object) in [
        ("pen", pen.cast::<c_void>()),
        ("brush", brush.cast()),
        ("path", path.cast()),
        ("font", font.cast()),
        ("image", image.cast()),
    ] {
        if !object.is_null() {
            call!(
                supplier,
                "DRAWBOT Supplier Suite",
                RetainObject,
                name,
                (object.cast()),
                ""
            );
            call!(
                supplier,
                "DRAWBOT Supplier Suite",
                ReleaseObject,
                format!("{name}, once more"),
                (object.cast()),
                ""
            );
            call!(
                supplier,
                "DRAWBOT Supplier Suite",
                ReleaseObject,
                name,
                (object.cast()),
                ""
            );
        }
    }
    theme(m, on);
}

/// The colours and sizes of handles in a panel.
unsafe fn theme(m: &mut Moment<'_>, on: &str) {
    const OWNER: &str = "PF Effect Custom UI Overlay Theme Suite";
    let Ok(t) = m.suite::<ae::PF_EffectCustomUIOverlayThemeSuite1>(
        c"PF Effect Custom UI Overlay Theme Suite".to_bytes_with_nul(),
        1,
    ) else {
        m.note(OWNER, on, -1, "missing");
        return;
    };
    for (name, f) in [
        (
            "PF_GetPreferredForegroundColor",
            t.PF_GetPreferredForegroundColor,
        ),
        ("PF_GetPreferredShadowColor", t.PF_GetPreferredShadowColor),
    ] {
        let mut c = ae::DRAWBOT_ColorRGBA {
            red: -1.0,
            green: -1.0,
            blue: -1.0,
            alpha: -1.0,
        };
        if let Some(f) = f {
            let err = f(&mut c);
            let value = format!("{:.4} {:.4} {:.4} {:.4}", c.red, c.green, c.blue, c.alpha);
            m.note(&format!("{OWNER}.{name}"), on, err as i32, value);
        }
    }
    for (name, f) in [
        ("PF_GetPreferredStrokeWidth", t.PF_GetPreferredStrokeWidth),
        ("PF_GetPreferredVertexSize", t.PF_GetPreferredVertexSize),
    ] {
        let mut v = -1.0f32;
        if let Some(f) = f {
            let err = f(&mut v);
            m.note(&format!("{OWNER}.{name}"), on, err as i32, v);
        }
    }
    if let Some(f) = t.PF_GetPreferredShadowOffset {
        let mut p: ae::A_LPoint = std::mem::zeroed();
        let err = f(&mut p);
        m.note(
            &format!("{OWNER}.PF_GetPreferredShadowOffset"),
            on,
            err as i32,
            format!("{} {}", p.x, p.y),
        );
    }
}

/// The app suite and the tool, what does not open a window.
unsafe fn application(m: &mut Moment<'_>, extra: &mut ae::PF_EventExtra, on: &str) {
    let kind = on.split(' ').next().unwrap_or_default().to_owned();
    if let Ok(t) = m.suite::<ae::PF_HelperSuite1>(c"AE Plugin Helper Suite".to_bytes_with_nul(), 1)
        && let Some(f) = t.PF_GetCurrentTool
    {
        let mut tool = -7;
        let err = f(&mut tool);
        m.note(
            "AE Plugin Helper Suite.PF_GetCurrentTool",
            &kind,
            err as i32,
            tool,
        );
    }
    let Ok(t) = m.suite::<ae::PFAppSuite4>(c"PF AE App Suite".to_bytes_with_nul(), 6) else {
        m.note("PF AE App Suite", &kind, -1, "missing");
        return;
    };
    let shown = |c: &ae::PF_App_Color| format!("{} {} {}", c.red, c.green, c.blue);
    let mut c: ae::PF_App_Color = std::mem::zeroed();
    if let Some(f) = t.PF_AppGetBgColor {
        let err = f(&mut c);
        m.note(
            "PF AE App Suite.PF_AppGetBgColor",
            &kind,
            err as i32,
            shown(&c),
        );
    }
    if let Some(f) = t.PF_AppGetColor {
        for which in -1..90 {
            c = std::mem::zeroed();
            let err = f(which as _, &mut c);
            m.note(
                "PF AE App Suite.PF_AppGetColor",
                &format!("{kind} {which}"),
                err as i32,
                shown(&c),
            );
        }
    }
    // (The versions passed and the bindings' numbers: 6 is their fourth, 7 the fifth,
    // which has the language too.)
    if let Ok(newer) = m.suite::<ae::PFAppSuite5>(c"PF AE App Suite".to_bytes_with_nul(), 7)
        && let Some(f) = newer.PF_AppGetLanguage
    {
        let mut tag = [0 as c_char; 64];
        let err = f(tag.as_mut_ptr());
        let tag = std::ffi::CStr::from_ptr(tag.as_ptr())
            .to_string_lossy()
            .into_owned();
        m.note("PF AE App Suite.PF_AppGetLanguage", &kind, err as i32, tag);
    }
    if let Some(f) = t.PF_IsRenderEngine {
        let mut engine = 9;
        let err = f(&mut engine);
        m.note(
            "PF AE App Suite.PF_IsRenderEngine",
            &kind,
            err as i32,
            engine,
        );
    }
    if let Some(f) = t.PF_SetCursor {
        let err = f(ae::PF_Cursor_ARROW as _);
        m.note(
            "PF AE App Suite.PF_SetCursor",
            &format!("{kind} arrow"),
            err as i32,
            "",
        );
    }
    // (Only what the pointer does is an event for it, in AE; and in DRAW it would
    // draw for ever.)
    if !matches!(kind.as_str(), "DO_CLICK" | "DRAG" | "ADJUST_CURSOR") {
        return;
    }
    if let Some(f) = t.PF_InvalidateRect {
        // (Not in DRAW: it would draw for ever.)
        let err = f(extra.contextH, null());
        m.note(
            "PF AE App Suite.PF_InvalidateRect",
            &format!("{kind} all"),
            err as i32,
            "",
        );
    }
    if let Some(f) = t.PF_ConvertLocalToGlobal {
        let from = ae::PF_Point { h: 0, v: 0 };
        let (mut a, mut b) = (from, from);
        let err = f(&from, &mut a);
        f(&ae::PF_Point { h: 10, v: 7 }, &mut b);
        // (Where the panel is differs; how it goes does not.)
        let value = format!("{} {}", b.h - a.h, b.v - a.v);
        m.note(
            "PF AE App Suite.PF_ConvertLocalToGlobal",
            &kind,
            err as i32,
            value,
        );
    }
}
