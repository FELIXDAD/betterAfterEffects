//! The other effects on the layer that a plug-in calls (AEGP_EffectCallGeneric).
//!
//! In AE all plug-ins are in one process, so one hands another a pointer and the other fills
//! in what it is set to: Stardust's effect asks each of its nodes that way, which are effects
//! of their own beside it. BAE has a process for each effect. So the plug-in that is called is
//! loaded in the caller's too, with what BAE sent of that effect
//! ([`bae_aex_host::ipc::FrameContext::beside`]): the same values, and the same data of its
//! own.

use std::cell::RefCell;
use std::path::PathBuf;

use after_effects_sys as ae;
use bae_aex_host::ipc::{Animation, BesideEffect, FrameContext, LayerDetail};

use super::{Around, Call, FrameCall, Instance, Module, World};

/// A plug-in the one of this process called, and its uses, which stay from frame to frame.
struct Called {
    plugin: (PathBuf, u32),
    /// `None`: it does not start here.
    module: Option<&'static Module>,
    instances: Vec<Instance>,
}

thread_local! {
    /// (Commands run on one thread.)
    static CALLED: RefCell<Vec<Called>> = const { RefCell::new(Vec::new()) };
}

/// The plug-in of `plugin`, started when it is called for the first time.
fn module(all: &mut Vec<Called>, plugin: &(PathBuf, u32)) -> usize {
    if let Some(i) = all.iter().position(|c| c.plugin == *plugin) {
        return i;
    }
    let (path, effect) = plugin;
    let module = match Module::load(path, *effect as usize) {
        Ok(module) => Some(&*Box::leak(Box::new(module))),
        Err(e) => {
            eprintln!(
                "bae-aex-runner: {} does not start here: {e}",
                path.display()
            );
            None
        }
    };
    all.push(Called {
        plugin: plugin.clone(),
        module,
        instances: Vec::new(),
    });
    all.len() - 1
}

/// What of `caller`'s frame another effect on its layer is told, and that effect.
fn told(caller: &FrameCall, place: u32) -> Option<(&BesideEffect, FrameContext)> {
    let effect = caller.beside.get(place as usize)?;
    let context = FrameContext {
        animation: Animation {
            document: caller.animation.document,
            params: effect.params.clone(),
        },
        comp: caller.comp_info.clone(),
        kept: effect.kept.clone(),
        place: Some(place),
        beside: caller.beside.clone(),
        ..FrameContext::default()
    };
    Some((effect, context))
}

/// Runs command `cmd` of effect `place` of the caller's layer, at `time` (the frame's when
/// `None`), with `extra`. An error is the plug-in's, or AE's for one that is not there.
///
/// # Safety
/// `caller` is the running call; `extra` is what the effect called expects.
pub(crate) unsafe fn call(
    caller: *mut Call,
    place: u32,
    time: Option<ae::A_Time>,
    cmd: ae::PF_Cmd,
    extra: *mut std::ffi::c_void,
) -> ae::A_Err {
    // SAFETY: as the caller accepts; the frame stays where it is while the other runs.
    let Some(frame) = (unsafe { (*caller).frame.as_mut() }) else {
        return crate::aegp::bad();
    };
    if frame.beside.is_empty() {
        frame.want_layers(LayerDetail::Effects);
        return crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err);
    }
    let Some((effect, context)) = told(frame, place) else {
        return crate::aegp::bad();
    };
    let Some(plugin) = effect.plugin.clone() else {
        // One of BAE's own.
        return crate::aegp::bad();
    };
    let when = frame.when;
    let size = [frame.input.width, frame.input.height];
    let depth = frame.depth();
    let (id, values) = (effect.instance, effect.values.clone());
    // SAFETY: BAE's layers of the frame, which outlive it.
    let comp = unsafe { frame.layers.as_ref() }.unwrap_or(&[]);

    let made = CALLED.with_borrow_mut(|all| {
        let i = module(all, &plugin);
        let called = &mut all[i];
        let module = called.module?;
        let known = called.instances.iter().position(|n| n.id == id);
        let at = match known {
            Some(at) if called.instances[at].kept == context.kept.id => at,
            _ => {
                if let Some(old) = known {
                    // An earlier frame's: the plug-in keeps something else of it now.
                    module.forget(called.instances.swap_remove(old));
                }
                let around = Around {
                    values: &values,
                    comp,
                    context: &context,
                    depth,
                };
                match module.render_instance_in(id, &when, size, &context.kept, Some(around)) {
                    Ok(instance) => {
                        called.instances.push(instance);
                        called.instances.len() - 1
                    }
                    Err(e) => {
                        eprintln!("bae-aex-runner: {}: {e}", plugin.0.display());
                        return None;
                    }
                }
            }
        };
        let empty = |pixels| World {
            width: size[0].max(0) as u32,
            height: size[1].max(0) as u32,
            depth,
            origin: [0, 0],
            pixels,
        };
        let (mut a, mut b) = ([], []);
        let call = module.frame_call(
            &called.instances[at],
            when,
            &values,
            &mut empty(&mut a),
            &mut [],
            &mut [],
            comp,
            &context,
            &mut empty(&mut b),
        );
        match call {
            Ok(call) => Some((module, Box::new(call))),
            Err(e) => {
                eprintln!("bae-aex-runner: {}: {e}", plugin.0.display());
                None
            }
        }
    });
    let Some((module, mut call)) = made else {
        return crate::aegp::bad();
    };
    if let Some(other) = call.frame.as_mut() {
        other.rendering = frame.rendering;
    }
    let mut in_data = module.frame_in_data(&raw mut *call, when);
    if let Some(t) = time.filter(|t| t.scale > 0) {
        let seconds = f64::from(t.value) / f64::from(t.scale);
        in_data.current_time = (seconds * f64::from(when.at.scale)).round() as ae::A_long;
    }
    let mut defs: Vec<*mut ae::PF_ParamDef> = match call.frame.as_mut() {
        Some(f) => f.defs.iter_mut().map(|d| d as *mut _).collect(),
        None => Vec::new(),
    };
    defs.push(std::ptr::null_mut());
    let none = std::ptr::null_mut();
    let list = defs.as_mut_ptr();
    let ran = module.run(
        cmd as u32,
        "a call of another",
        &mut in_data,
        list,
        none,
        extra,
    );
    // SAFETY: as above.
    let Some(frame) = (unsafe { (*caller).frame.as_mut() }) else {
        return crate::aegp::bad();
    };
    if let Some(other) = &call.frame {
        // What it lacks the frame lacks.
        if let Some(what) = other.layers_wanted {
            frame.want_layers(what);
        }
        frame.told_old |= other.told_old;
    }
    frame.called.push((module, call));
    match ran {
        Ok(_) => crate::aegp::ok(),
        Err(super::Error::Plugin { code, .. }) => code as ae::A_Err,
        Err(_) => crate::aegp::bad(),
    }
}
