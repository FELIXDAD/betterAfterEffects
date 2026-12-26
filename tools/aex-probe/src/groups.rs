//! The questions, a file for each group. Add yours to [`GROUPS`]: every one is
//! asked at every command and picks the ones it is about.

use after_effects_sys as ae;

use crate::{Kind, Moment, log, params};

mod aegp;
mod audio;
mod blur;
mod callbacks;
pub mod events;
mod frames;
mod masks;
mod older;
mod pixels;
mod suites;

type Group = (&'static str, fn(&mut Moment<'_>));

const GROUPS: &[Group] = &[
    ("frames", frames::ask),
    ("suites", suites::ask),
    ("callbacks", callbacks::ask),
    ("events", events::ask),
    ("handles", events::handles),
    ("pixels", pixels::ask),
    ("aegp", aegp::ask),
    ("older", older::ask),
    ("blur", blur::ask),
    ("audio", audio::ask),
    ("camera", older::camera),
    ("hours", audio::hours),
    ("streams", older::streams),
    ("keys", older::keys),
    ("places", older::places),
    ("masks", masks::ask),
];

/// Does what an effect must at this command, then asks every group.
pub fn ask(m: &mut Moment<'_>) {
    let condition = m.condition();
    must(m);
    for (name, group) in GROUPS {
        if !log::asked(name) {
            continue;
        }
        log::at(&format!("{name}: {condition}"));
        group(m);
    }
    log::at(&format!("done: {condition}"));
}

fn must(m: &mut Moment<'_>) {
    match m.cmd {
        c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
            m.o.my_version = 1 << 19;
            let flags = match m.kind {
                Kind::Smart => crate::flags::SMART,
                Kind::Legacy => crate::flags::LEGACY,
            };
            (m.o.out_flags, m.o.out_flags2) = (flags[0] as _, flags[1] as _);
        }
        c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => params::add(m),
        c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => pre_render(m),
        c if c == ae::PF_Cmd_SMART_RENDER as u32 => render(m),
        c if c == ae::PF_Cmd_RENDER as u32 => {
            // SAFETY: the input layer and the output are the host's worlds.
            unsafe { copy(&(**m.params).u.ld, &*m.output) };
        }
        _ => {}
    }
}

fn pre_render(m: &mut Moment<'_>) {
    // SAFETY: the command's struct.
    unsafe {
        let x = &mut *m.extra.cast::<ae::PF_PreRenderExtra>();
        let checkout = (*x.cb).checkout_layer.expect("a host has it");
        let mut result = std::mem::zeroed();
        let i = &*m.i;
        let request = &(*x.input).output_request;
        let (time, step, scale) = (i.current_time, i.time_step, i.time_scale);
        let err = checkout(i.effect_ref, 0, 0, request, time, step, scale, &mut result);
        (*x.output).result_rect = result.result_rect;
        (*x.output).max_result_rect = result.max_result_rect;
        m.fail(err);
    }
}

fn render(m: &mut Moment<'_>) {
    // SAFETY: the command's struct; both worlds are the host's.
    unsafe {
        let x = &mut *m.extra.cast::<ae::PF_SmartRenderExtra>();
        let (mut input, mut output) = (std::ptr::null_mut(), std::ptr::null_mut());
        let pixels = (*x.cb).checkout_layer_pixels.expect("a host has it");
        let err = pixels(m.i.effect_ref, 0, &mut input);
        let made = (*x.cb).checkout_output.expect("a host has it")(m.i.effect_ref, &mut output);
        if let (Some(input), Some(output)) = (input.as_ref(), output.as_ref()) {
            copy(input, output);
        }
        m.fail(if err != 0 { err } else { made });
    }
}

/// The input's pixels where the output is: the picture stays as it was.
///
/// # Safety
///
/// Two worlds of the host's, of one depth.
unsafe fn copy(from: &ae::PF_LayerDef, to: &ae::PF_LayerDef) {
    if from.data.is_null() || to.data.is_null() || from.width <= 0 {
        return;
    }
    let (dx, dy) = (to.origin_x - from.origin_x, to.origin_y - from.origin_y);
    let size = if from.world_flags & ae::PF_WorldFlag_DEEP as i32 != 0 {
        8
    } else {
        4
    };
    // (A float world says so nowhere but in its row bytes.)
    let size = if from.rowbytes >= from.width * 16 {
        16
    } else {
        size
    };
    for y in 0..to.height {
        let Some(row) = (0..from.height).contains(&(y + dy)).then_some(y + dy) else {
            continue;
        };
        let left = (-dx).max(0);
        let right = to.width.min(from.width - dx);
        if right > left {
            // SAFETY: inside both.
            unsafe {
                let s = from
                    .data
                    .cast::<u8>()
                    .offset(row as isize * from.rowbytes as isize + ((left + dx) * size) as isize);
                let d = to
                    .data
                    .cast::<u8>()
                    .offset(y as isize * to.rowbytes as isize + (left * size) as isize);
                std::ptr::copy_nonoverlapping(s, d, ((right - left) * size) as usize);
            }
        }
    }
}
