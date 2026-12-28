//! The AEGP Layer suite, every version, by function name. The layers of a
//! frame are answered from what BAE sent (timing, kind, compositing,
//! switches, names, parents, sources: [`bae_aex_host::ipc::LayerFacts`]),
//! idle layers from what BAE's scripting says; the selection and every
//! change are idle time's, through BAE's scripting, as AE runs them on its
//! main thread and refuses changes while it renders.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::ffi::{c_char, c_void};
use std::sync::Mutex;

use after_effects_sys as ae;

use bae_aex_host::ipc::{LayerDetail, LayerFacts, SourceItem};

use super::idle::{self, IdleLayer, give, layer_handle, quoted};
use super::script::{item_id, source_handle, utf16_handle};
use super::{STUB_SLOTS, Stub, bad, by_name, draws, fresh, locked, ok};
use crate::host::{CompSlot, FrameCall, When, running, unsupported};

/// What a frame's layer handle cannot answer (BAE sends a frame's layers'
/// timing and kind only), reported; a bad handle otherwise.
fn not_while_rendering(what: &str) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command or an idle hook.
    match unsafe { running() } {
        Some(call) => unsupported(call, what),
        None => bad(),
    }
}

/// What BAE sent about frame layer `layer` besides its pixels: its id and
/// facts (`None` for an idle layer, or when BAE sent the comp without them:
/// asked for, they come with the frame rendered again).
pub(super) fn sent(layer: ae::AEGP_LayerH) -> Option<(u32, LayerFacts)> {
    if idle::layer(layer).is_some() {
        return None;
    }
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let frame = unsafe { running() }?.frame.as_mut()?;
    // SAFETY: frame layer handles are `When`s.
    let id = unsafe { layer.cast::<When>().as_ref() }?.layer.id;
    let facts = frame.slot(id)?.facts.clone();
    if facts.is_none() {
        frame.want_layers(LayerDetail::Facts);
    }
    Some((id, facts?))
}

/// Whether `layer`, whose facts BAE sent, is a camera: it has no picture, so AE
/// (26.2.1) has its own answers about it.
fn is_camera(layer: ae::AEGP_LayerH) -> bool {
    // SAFETY: layer handles are `When`s first.
    let when = unsafe { layer.cast::<When>().as_ref() };
    when.is_some_and(|w| w.layer.kind == bae_aex_host::ipc::LayerKind::Camera)
}

/// Whether `layer` is a camera or a light: AE (26.2.1) has no blending mode and no quality of
/// them.
fn has_no_picture(layer: ae::AEGP_LayerH) -> bool {
    use bae_aex_host::ipc::LayerKind;
    // SAFETY: layer handles are `When`s first.
    let when = unsafe { layer.cast::<When>().as_ref() };
    when.is_some_and(|w| matches!(w.layer.kind, LayerKind::Camera | LayerKind::Light))
}

/// AE's layer flags of a frame's layer from what BAE sent (`when`: its
/// kind, adjustment and 3D switches).
pub(super) fn flags_of(f: &LayerFacts, when: &When) -> ae::AEGP_LayerFlags {
    use bae_aex_host::ipc::LayerKind;
    let points = matches!(when.layer.kind, LayerKind::Camera | LayerKind::Light);
    let all = [
        (f.enabled, ae::AEGP_LayerFlag_VIDEO_ACTIVE),
        // (Also for a layer without audio: AE 26.2.1 has it on for a solid, but
        // for no camera.)
        (f.audio && !points, ae::AEGP_LayerFlag_AUDIO_ACTIVE),
        (f.effects && !points, ae::AEGP_LayerFlag_EFFECTS_ACTIVE),
        (f.motion_blur, ae::AEGP_LayerFlag_MOTION_BLUR),
        (f.frame_blending != "off", ae::AEGP_LayerFlag_FRAME_BLENDING),
        (
            f.frame_blending == "pixel_motion",
            ae::AEGP_LayerFlag_ADVANCED_FRAME_BLENDING,
        ),
        (f.locked, ae::AEGP_LayerFlag_LOCKED),
        (f.shy, ae::AEGP_LayerFlag_SHY),
        // Text and shapes are drawn in the comp: AE says they are collapsed.
        (
            f.collapse || matches!(when.layer.kind, LayerKind::Text | LayerKind::Shape),
            ae::AEGP_LayerFlag_COLLAPSE,
        ),
        (
            f.auto_orient == "along_path",
            ae::AEGP_LayerFlag_AUTO_ORIENT_ROTATION,
        ),
        (
            f.auto_orient == "towards_point_of_interest" && !points,
            ae::AEGP_LayerFlag_LOOK_AT_CAMERA,
        ),
        (
            f.auto_orient == "towards_point_of_interest" && points,
            ae::AEGP_LayerFlag_LOOK_AT_POI,
        ),
        (when.layer.adjustment, ae::AEGP_LayerFlag_ADJUSTMENT_LAYER),
        (f.time_remap, ae::AEGP_LayerFlag_TIME_REMAPPING),
        (when.layer.three_d || points, ae::AEGP_LayerFlag_LAYER_IS_3D),
        (f.solo, ae::AEGP_LayerFlag_SOLO),
        (f.markers_locked, ae::AEGP_LayerFlag_MARKERS_LOCKED),
        (f.null, ae::AEGP_LayerFlag_NULL_LAYER),
        (f.hide_locked_masks, ae::AEGP_LayerFlag_HIDE_LOCKED_MASKS),
        (f.guide, ae::AEGP_LayerFlag_GUIDE_LAYER),
        (f.environment, ae::AEGP_LayerFlag_ENVIRONMENT_LAYER),
    ];
    all.into_iter()
        .filter(|(on, _)| *on)
        .fold(0u32, |acc, (_, flag)| acc | flag as u32) as ae::AEGP_LayerFlags
}

/// The handle of the frame's layer `id`.
pub(super) fn frame_layer(id: u32) -> Option<ae::AEGP_LayerH> {
    // SAFETY: called while the plug-in runs a command.
    unsafe { running() }?.frame.as_mut()?.layer_handle(id)
}

/// Writes `v` to the plug-in's out value `out`.
///
/// # Safety
/// `out` is null or the plug-in's out value.
unsafe fn put<T>(out: *mut T, v: T) -> ae::A_Err {
    // SAFETY: as the caller accepts.
    match unsafe { fresh(out) } {
        Some(out) => {
            *out = v;
            ok()
        }
        None => bad(),
    }
}

/// Idle layer `layer`, for what only idle time answers (`what`).
pub(super) fn idle_layer(
    layer: ae::AEGP_LayerH,
    what: &str,
) -> Result<&'static IdleLayer, ae::A_Err> {
    idle::layer(layer).ok_or_else(|| not_while_rendering(what))
}

/// Writes what `get` makes of the script result `body` gives on idle layer
/// `layer` to `out`.
///
/// # Safety
/// `out` is null or the plug-in's out value.
unsafe fn answer<T>(
    layer: ae::AEGP_LayerH,
    what: &str,
    body: &str,
    out: *mut T,
    get: impl FnOnce(&str) -> Option<T>,
) -> ae::A_Err {
    // SAFETY: as the caller accepts.
    let Some(out) = (unsafe { fresh(out) }) else {
        return bad();
    };
    let text = match idle_layer(layer, what).and_then(|l| idle::ask_layer(l, body)) {
        Ok(text) => text,
        Err(e) => return e,
    };
    match get(text.trim()) {
        Some(v) => {
            *out = v;
            ok()
        }
        None => crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
    }
}

/// Changes idle layer `layer` with the ExtendScript `body` (`l` the layer,
/// `c` its comp).
pub(super) fn change(layer: ae::AEGP_LayerH, body: &str) -> ae::A_Err {
    match idle::change_layer(layer, body) {
        Ok(_) => ok(),
        Err(e) => e,
    }
}

/// A handle to the layer the ExtendScript expression `of` gives about idle
/// layer `layer` (`l` in it), null for none.
pub(super) fn related(
    layer: ae::AEGP_LayerH,
    what: &str,
    of: &str,
) -> Result<ae::AEGP_LayerH, ae::A_Err> {
    let l = idle_layer(layer, what)?;
    let expr = format!("(function (l) {{ return {of}; }})({})", idle::layer_expr(l));
    layer_handle(Some(l.comp), &expr)
}

/// AEGP_GetActiveLayer: the active comp's selected layer when exactly one
/// is selected, otherwise null. A command answers null: its output must
/// not depend on the selection (AE's answer with no single layer selected,
/// as in aerender).
unsafe extern "C" fn active_layer(out: *mut ae::AEGP_LayerH) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
    // SAFETY: called in a command or idle hook.
    if let Some(call) = unsafe { running() } {
        // While the user works at an effect's controls they are at its layer (AE
        // 26.2.1 gives it then); while frames render nobody is at one.
        let at_controls = call.dialog.is_some();
        let own = call.frame.as_mut().filter(|_| at_controls);
        let own = own.map_or(std::ptr::null_mut(), |f| (&raw mut f.when).cast());
        // SAFETY: the plug-in's out value.
        return unsafe { give(Ok(own), out) };
    }
    let expr = "(function (c) { if (!(c instanceof CompItem)) return null; \
                var s = c.selectedLayers; return s.length === 1 ? s[0] : null; })\
                (app.project.activeItem)";
    // SAFETY: the plug-in's out value.
    unsafe { give(layer_handle(None, expr), out) }
}

/// AEGP_GetLayerSourceItemID: 0 for layers without a source.
unsafe extern "C" fn source_item_id(layer: ae::AEGP_LayerH, id: *mut ae::A_long) -> ae::A_Err {
    if let Some((_, f)) = sent(layer) {
        // SAFETY: the plug-in's out value.
        return unsafe { put(id, f.source.map_or(0, |s| s.id as ae::A_long)) };
    }
    let body = "return l.source ? l.source.id : 0;";
    // SAFETY: the plug-in's out value.
    unsafe { answer(layer, "a layer's source", body, id, |t| t.parse().ok()) }
}

/// The layer's and its source's names (empty without a source). A layer that
/// has its source's name has none of its own (AE).
fn names(layer: ae::AEGP_LayerH) -> Result<(String, String), ae::A_Err> {
    if let Some((_, f)) = sent(layer) {
        let source = f.source.map(|s| s.name).unwrap_or_default();
        let own = if f.name == source {
            String::new()
        } else {
            f.name
        };
        return Ok((own, source));
    }
    let l = idle_layer(layer, "a layer's name")?;
    let body = format!(
        "{} return j([l.name, l.source ? l.source.name : '']);",
        idle::TO_JSON
    );
    let text = idle::ask_layer(l, &body)?;
    let [name, source]: [String; 2] = serde_json::from_str(&text)
        .map_err(|_| crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err))?;
    Ok((name, source))
}

/// AEGP_GetLayerName (AEGP_LayerSuite6 on): UTF-16 handles.
unsafe extern "C" fn layer_name(
    _: ae::AEGP_PluginID,
    layer: ae::AEGP_LayerH,
    name: *mut ae::AEGP_MemHandle,
    source: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { (fresh(name), fresh(source)) };
    let (n, s) = match names(layer) {
        Ok(both) => both,
        Err(e) => return e,
    };
    // SAFETY: the plug-in's optional out values.
    unsafe {
        if let Some(out) = fresh(name) {
            *out = utf16_handle(&n);
        }
        if let Some(out) = fresh(source) {
            *out = utf16_handle(&s);
        }
    }
    ok()
}

/// Copies `text` into the plug-in's `size`-byte buffer `out` (null: not
/// asked), in the system's code page, cut to fit.
///
/// # Safety
/// `out` is null or `size` writable bytes.
unsafe fn copy_name(text: &str, out: *mut c_char, size: usize) {
    if out.is_null() {
        return;
    }
    let bytes = crate::host::platform_text_in(text, size);
    // SAFETY: no more than `size` bytes, as the caller accepts.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr().cast(), out, bytes.len()) };
}

/// AEGP_GetLayerName (AEGP_LayerSuite1 to 5): fixed-size buffers.
unsafe extern "C" fn layer_name_old(
    layer: ae::AEGP_LayerH,
    name: *mut c_char,
    source: *mut c_char,
) -> ae::A_Err {
    let (n, s) = match names(layer) {
        Ok(both) => both,
        Err(e) => return e,
    };
    // SAFETY: the plug-in's buffers of the SDK's sizes.
    unsafe {
        copy_name(&n, name, ae::AEGP_MAX_LAYER_NAME_SIZE as usize);
        copy_name(&s, source, ae::AEGP_MAX_ITEM_NAME_SIZE as usize);
    }
    ok()
}

/// AEGP_SetLayerName: UTF-16 (`WIDE`, AEGP_LayerSuite6 on) or the system's
/// code page.
unsafe extern "C" fn set_layer_name<const WIDE: bool>(
    layer: ae::AEGP_LayerH,
    name: *const c_void,
) -> ae::A_Err {
    // SAFETY: the plug-in's NUL-terminated name.
    match unsafe { idle::name(name, WIDE) } {
        Some(n) => change(layer, &format!("l.name = {};", quoted(&n))),
        None => bad(),
    }
}

/// The scripting property AE's layer flag `flag` is, for the flags BAE
/// has.
fn flag_property(flag: ae::AEGP_LayerFlags) -> Option<&'static str> {
    Some(match flag as u32 {
        f if f == ae::AEGP_LayerFlag_VIDEO_ACTIVE as u32 => "enabled",
        f if f == ae::AEGP_LayerFlag_SOLO as u32 => "solo",
        f if f == ae::AEGP_LayerFlag_SHY as u32 => "shy",
        f if f == ae::AEGP_LayerFlag_LOCKED as u32 => "locked",
        f if f == ae::AEGP_LayerFlag_MOTION_BLUR as u32 => "motionBlur",
        f if f == ae::AEGP_LayerFlag_ADJUSTMENT_LAYER as u32 => "adjustmentLayer",
        f if f == ae::AEGP_LayerFlag_LAYER_IS_3D as u32 => "threeDLayer",
        _ => return None,
    })
}

/// AEGP_SetLayerFlag: one flag.
unsafe extern "C" fn set_layer_flag(
    layer: ae::AEGP_LayerH,
    flag: ae::AEGP_LayerFlags,
    on: ae::A_Boolean,
) -> ae::A_Err {
    match flag_property(flag) {
        Some(p) => change(layer, &format!("l.{p} = {};", on != 0)),
        None => {
            eprintln!("bae-aex-runner: BAE does not give layer flag {flag} yet");
            crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err)
        }
    }
}

/// AEGP_GetLayerCurrentTime: the frame's time, or the comp's current time
/// in idle time.
unsafe extern "C" fn current_time(
    layer: ae::AEGP_LayerH,
    mode: ae::AEGP_LTimeMode,
    time: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: layer handles are `When`s first; `time` is the plug-in's.
    match unsafe { (layer.cast::<When>().as_ref(), fresh(time)) } {
        (Some(when), Some(out)) => {
            *out = when.time(super::layer_seconds(when, mode, when.comp_seconds()));
            ok()
        }
        _ => bad(),
    }
}

/// Comp seconds of `t` (in `mode`) on `when`'s layer.
fn comp_seconds(when: &When, mode: ae::AEGP_LTimeMode, t: &ae::A_Time) -> Option<f64> {
    let s = (t.scale != 0).then(|| f64::from(t.value) / f64::from(t.scale))?;
    Some(
        if mode == ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode {
            when.layer.to_comp(s)
        } else {
            s
        },
    )
}

/// AEGP_SetLayerInPointAndDuration.
unsafe extern "C" fn set_in_and_duration(
    layer: ae::AEGP_LayerH,
    mode: ae::AEGP_LTimeMode,
    in_point: *const ae::A_Time,
    duration: *const ae::A_Time,
) -> ae::A_Err {
    // SAFETY: layer handles are `When`s first; the times are the plug-in's.
    let (when, t, d) = unsafe {
        (
            layer.cast::<When>().as_ref(),
            in_point.as_ref(),
            duration.as_ref(),
        )
    };
    let (Some(when), Some(t), Some(d)) = (when, t, d) else {
        return bad();
    };
    let span = (d.scale != 0).then(|| f64::from(d.value) / f64::from(d.scale));
    let (Some(start), Some(span)) = (comp_seconds(when, mode, t), span) else {
        return bad();
    };
    let span = if mode == ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode {
        span * when.layer.stretch.abs()
    } else {
        span
    };
    let end = start + span;
    // Moved past its out point, the out point goes first.
    change(
        layer,
        &format!(
            "if ({start} >= l.outPoint) {{ l.outPoint = {end}; l.inPoint = {start}; }} \
             else {{ l.inPoint = {start}; l.outPoint = {end}; }}"
        ),
    )
}

/// AEGP_SetLayerOffset: the comp time of the layer's time 0.
unsafe extern "C" fn set_offset(layer: ae::AEGP_LayerH, t: *const ae::A_Time) -> ae::A_Err {
    // SAFETY: the plug-in's time.
    match unsafe { t.as_ref() }.filter(|t| t.scale != 0) {
        Some(t) => change(
            layer,
            &format!("l.startTime = {};", f64::from(t.value) / f64::from(t.scale)),
        ),
        None => bad(),
    }
}

/// AEGP_SetLayerStretch: comp time per layer time.
unsafe extern "C" fn set_stretch(layer: ae::AEGP_LayerH, r: *const ae::A_Ratio) -> ae::A_Err {
    // SAFETY: the plug-in's ratio.
    match unsafe { r.as_ref() }.filter(|r| r.den != 0) {
        Some(r) => change(
            layer,
            &format!(
                "l.stretch = {};",
                f64::from(r.num) / f64::from(r.den) * 100.0
            ),
        ),
        None => bad(),
    }
}

/// AEGP_ConvertCompToLayerTime: through the layer's start and stretch.
unsafe extern "C" fn comp_to_layer_time(
    layer: ae::AEGP_LayerH,
    comp_time: *const ae::A_Time,
    layer_time: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: layer handles are `When`s first; the times are the plug-in's.
    match unsafe {
        (
            layer.cast::<When>().as_ref(),
            comp_time.as_ref(),
            layer_time.as_mut(),
        )
    } {
        (Some(when), Some(t), Some(out)) if t.scale > 0 => {
            let seconds = f64::from(t.value) / f64::from(t.scale);
            let local = when.layer.to_layer(seconds);
            *out = ae::A_Time {
                value: (local * f64::from(t.scale)).round() as ae::A_long,
                scale: t.scale,
            };
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_ReorderLayer: to index `index` (0 the top).
unsafe extern "C" fn reorder(layer: ae::AEGP_LayerH, index: ae::A_long) -> ae::A_Err {
    change(
        layer,
        &format!(
            "var to = c.layer({}); if (!to) throw new Error('no layer at that index'); \
             if (to.id !== l.id) {{ if (l.index < to.index) l.moveAfter(to); else l.moveBefore(to); }}",
            i64::from(index) + 1
        ),
    )
}

/// AEGP_GetLayerParent: null without one.
unsafe extern "C" fn parent(layer: ae::AEGP_LayerH, out: *mut ae::AEGP_LayerH) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
    if let Some((_, f)) = sent(layer) {
        let to = f
            .parent
            .and_then(frame_layer)
            .unwrap_or(std::ptr::null_mut());
        // SAFETY: the plug-in's out value.
        return unsafe { put(out, to) };
    }
    // SAFETY: the plug-in's out value.
    unsafe { give(related(layer, "a layer's parent", "l.parent"), out) }
}

/// AEGP_SetLayerParent: null for none.
unsafe extern "C" fn set_parent(layer: ae::AEGP_LayerH, parent: ae::AEGP_LayerH) -> ae::A_Err {
    let to = if parent.is_null() {
        "null".to_owned()
    } else {
        match idle::expr_of(parent) {
            Some(p) => p,
            None => return bad(),
        }
    };
    change(layer, &format!("l.parent = {to};"))
}

/// AEGP_DeleteLayer.
unsafe extern "C" fn delete(layer: ae::AEGP_LayerH) -> ae::A_Err {
    change(layer, "l.remove();")
}

/// AEGP_DuplicateLayer: the copy above it, as in AE.
unsafe extern "C" fn duplicate(layer: ae::AEGP_LayerH, out: *mut ae::AEGP_LayerH) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
    if draws() {
        return locked();
    }
    // SAFETY: the plug-in's out value.
    unsafe { give(related(layer, "copying a layer", "l.duplicate()"), out) }
}

/// AEGP_GetLayerLabel.
unsafe extern "C" fn label(layer: ae::AEGP_LayerH, out: *mut ae::AEGP_LabelID) -> ae::A_Err {
    if let Some((_, f)) = sent(layer) {
        // SAFETY: the plug-in's out value.
        return unsafe { put(out, f.label as ae::AEGP_LabelID) };
    }
    // SAFETY: the plug-in's out value.
    match (idle_layer(layer, "a layer's label"), unsafe { fresh(out) }) {
        (Ok(l), Some(out)) => {
            *out = l.label as ae::AEGP_LabelID;
            ok()
        }
        (Err(e), _) => e,
        (_, None) => bad(),
    }
}

/// AEGP_SetLayerLabel.
unsafe extern "C" fn set_label(layer: ae::AEGP_LayerH, label: ae::AEGP_LabelID) -> ae::A_Err {
    change(layer, &format!("l.label = {label};"))
}

/// The comp an idle comp handle is (an item handle).
fn comp_id(comp: ae::AEGP_CompH) -> Option<u32> {
    item_id(comp.cast())
}

/// The ExtendScript `uses(x, target)`: whether item `x` is `target` or
/// holds it, nested at any depth.
const USES: &str = "function uses(x, target) { if (x.id === target.id) return true; \
    if (!(x instanceof CompItem)) return false; \
    for (var i = 1; i <= x.numLayers; i++) { var s = x.layer(i).source; \
    if (s && uses(s, target)) return true; } return false; }";

/// AEGP_IsAddLayerValid: not into itself, nor into a comp it holds.
unsafe extern "C" fn can_add(
    item: ae::AEGP_ItemH,
    comp: ae::AEGP_CompH,
    valid: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let (Some(item), Some(comp), Some(out)) =
        (item_id(item), comp_id(comp), unsafe { fresh(valid) })
    else {
        return bad();
    };
    let source = format!(
        "(function () {{ {USES} var c = {}; return !uses({}, c); }})()",
        idle::comp_expr(comp),
        idle::comp_expr(item)
    );
    match idle::run(&source) {
        Ok(text) => {
            *out = ae::A_Boolean::from(text.trim() == "true");
            ok()
        }
        Err(e) => e,
    }
}

/// AEGP_AddLayer: item `item` as a new layer of comp `comp`.
unsafe extern "C" fn add_layer(
    item: ae::AEGP_ItemH,
    comp: ae::AEGP_CompH,
    out: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
    if draws() {
        return locked();
    }
    let (Some(item), Some(comp)) = (item_id(item), comp_id(comp)) else {
        return bad();
    };
    let made = layer_handle(
        Some(comp),
        &format!("c.layers.add({})", idle::comp_expr(item)),
    );
    match (made, out.is_null()) {
        (Ok(_), true) => ok(),
        // SAFETY: the plug-in's out value.
        (made, false) => unsafe { give(made, out) },
        (Err(e), true) => e,
    }
}

/// Whether `slot`, a layer of the effect's comp or of a nested one, is within its in and
/// out points at comp second `t` (`None`: the frame's) and not hidden by others' solo
/// (a camera or light by those of its kind only, a picture layer by no camera or light).
pub(super) fn shows(frame: &FrameCall, slot: &CompSlot, t: Option<f64>) -> bool {
    let facts = |s: &CompSlot, is: fn(&LayerFacts) -> bool| s.facts.as_ref().is_some_and(is);
    let t = match t {
        // (Of an earlier frame, what BAE said is of that one's time.)
        None if !frame.ahead => return facts(slot, |f| f.active),
        t => t.unwrap_or_else(|| frame.when.comp_seconds()),
    };
    let layer = &slot.when.layer;
    let layers = frame
        .nested_around(layer.id)
        .map_or(&frame.comp, |n| &n.layers);
    let solo = |s: &CompSlot| facts(s, |f| f.solo);
    let points = |s: &CompSlot| {
        use bae_aex_host::ipc::LayerKind;
        let kind = s.when.layer.kind;
        matches!(kind, LayerKind::Camera | LayerKind::Light).then_some(kind)
    };
    let hidden = !solo(slot) && layers.iter().any(|s| solo(s) && points(s) == points(slot));
    (layer.in_point..layer.out_point).contains(&t) && !hidden
}

/// [`shows`] of layer `id`, whose facts are `f`, at the frame's time.
fn active(id: u32, f: &LayerFacts) -> bool {
    // SAFETY: called while the plug-in runs a command.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
    let slot = frame.and_then(|frame| Some((frame, frame.slot(id)?)));
    slot.map_or(f.active, |(frame, slot)| shows(frame, slot, None))
}

/// Whether another layer's solo leaves layer `id`, whose facts are `f`, out.
fn left_out(id: u32, f: &LayerFacts) -> bool {
    // SAFETY: called while the plug-in runs a command.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
    let solo = |s: &CompSlot| s.facts.as_ref().is_some_and(|f| f.solo);
    let around = |frame: &FrameCall| {
        let nested = frame.nested_around(id);
        nested.map_or(&frame.comp, |n| &n.layers).iter().any(solo)
    };
    !f.solo && frame.is_some_and(around)
}

/// AEGP_IsLayerAudioReallyOn: its switch is on, and it has something to hear, at whatever time.
unsafe extern "C" fn audio_really_on(layer: ae::AEGP_LayerH, on: *mut ae::A_Boolean) -> ae::A_Err {
    let Some((id, f)) = sent(layer) else {
        let body = "var solo = false; for (var i = 1; i <= c.numLayers; i++) \
                    if (c.layer(i).solo && c.layer(i).hasAudio) solo = true; \
                    return !!l.hasAudio && l.audioEnabled && (!solo || l.solo);";
        // SAFETY: the plug-in's out value.
        return unsafe {
            answer(layer, "whether a layer is heard", body, on, |t| {
                Some(ae::A_Boolean::from(t == "true"))
            })
        };
    };
    let heard = f.audio && !left_out(id, &f) && f.source.is_some_and(|s| s.has_audio);
    // SAFETY: the plug-in's out value.
    unsafe { put(on, ae::A_Boolean::from(heard)) }
}

/// AEGP_GetLayerToWorldXformFromView: as AEGP_GetLayerToWorldXform (AE 26.2.1
/// gives the same for every layer, cameras too).
unsafe extern "C" fn to_world_from_view(
    layer: ae::AEGP_LayerH,
    _view_time: *const ae::A_Time,
    comp_time: *const ae::A_Time,
    transform: *mut ae::A_Matrix4,
) -> ae::A_Err {
    // SAFETY: as the plug-in's call of the other.
    unsafe { super::layer_to_world(layer, comp_time, transform) }
}

/// AEGP_IsLayerVideoReallyOn: on, and not hidden by another layer's solo.
unsafe extern "C" fn video_really_on(layer: ae::AEGP_LayerH, on: *mut ae::A_Boolean) -> ae::A_Err {
    if let Some((id, f)) = sent(layer) {
        // SAFETY: the plug-in's out value.
        return unsafe { put(on, ae::A_Boolean::from(f.enabled && active(id, &f))) };
    }
    let body = "var solo = false; for (var i = 1; i <= c.numLayers; i++) \
                if (c.layer(i).solo && c.layer(i).hasVideo) solo = true; \
                return l.enabled && l.hasVideo && (!solo || l.solo);";
    // SAFETY: the plug-in's out value.
    unsafe {
        answer(layer, "whether a layer shows", body, on, |t| {
            Some(ae::A_Boolean::from(t == "true"))
        })
    }
}

/// AEGP_IsLayerUsedAsTrackMatte: another layer uses it as its matte (that
/// layer on, if `fill_active`).
unsafe extern "C" fn used_as_matte(
    layer: ae::AEGP_LayerH,
    fill_active: ae::A_Boolean,
    used: *mut ae::A_Boolean,
) -> ae::A_Err {
    if let Some((id, _)) = sent(layer) {
        // SAFETY: called while the plug-in runs a command.
        let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
        let is = frame.is_some_and(|frame| {
            let layers = frame.nested_around(id).map_or(&frame.comp, |n| &n.layers);
            layers.iter().any(|s| {
                s.facts.as_ref().is_some_and(|f| {
                    f.matte.as_ref().is_some_and(|(m, _)| *m == id)
                        && (fill_active == 0 || f.enabled && shows(frame, s, None))
                })
            })
        });
        // SAFETY: the plug-in's out value.
        return unsafe { put(used, ae::A_Boolean::from(is)) };
    }
    let body = format!(
        "for (var i = 1; i <= c.numLayers; i++) {{ var f = c.layer(i); \
         var m = f.hasTrackMatte ? f.trackMatteLayer : null; \
         if (m && m.id === l.id && ({} || f.enabled)) return true; }} return false;",
        fill_active == 0
    );
    // SAFETY: the plug-in's out value.
    unsafe {
        answer(layer, "track mattes", &body, used, |t| {
            Some(ae::A_Boolean::from(t == "true"))
        })
    }
}

/// AEGP_DoesLayerHaveTrackMatte.
unsafe extern "C" fn has_matte(layer: ae::AEGP_LayerH, has: *mut ae::A_Boolean) -> ae::A_Err {
    if let Some((_, f)) = sent(layer) {
        // SAFETY: the plug-in's out value.
        return unsafe { put(has, ae::A_Boolean::from(f.matte.is_some())) };
    }
    // SAFETY: the plug-in's out value.
    unsafe {
        answer(
            layer,
            "track mattes",
            "return !!l.hasTrackMatte;",
            has,
            |t| Some(ae::A_Boolean::from(t == "true")),
        )
    }
}

/// AEGP_GetTrackMatteLayer: null without one.
unsafe extern "C" fn matte_layer(layer: ae::AEGP_LayerH, out: *mut ae::AEGP_LayerH) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
    if let Some((_, f)) = sent(layer) {
        if is_camera(layer) {
            return crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err);
        }
        let to = f
            .matte
            .and_then(|(id, _)| frame_layer(id))
            .unwrap_or(std::ptr::null_mut());
        // SAFETY: the plug-in's out value.
        return unsafe { put(out, to) };
    }
    let of = "l.hasTrackMatte ? l.trackMatteLayer : null";
    // SAFETY: the plug-in's out value.
    unsafe { give(related(layer, "track mattes", of), out) }
}

/// AEGP_SetTrackMatte: `matte` (null: the layer above) as matte `kind`.
unsafe extern "C" fn set_matte(
    layer: ae::AEGP_LayerH,
    matte: ae::AEGP_LayerH,
    kind: ae::AEGP_TrackMatte,
) -> ae::A_Err {
    if !(ae::AEGP_TrackMatte_NO_TRACK_MATTE as i64..=ae::AEGP_TrackMatte_NOT_LUMA as i64)
        .contains(&i64::from(kind))
    {
        return bad();
    }
    // TrackMatteType.NO_TRACK_MATTE … LUMA_INVERTED, in the same order.
    let ty = 5012 + i64::from(kind);
    if matte.is_null() {
        return change(layer, &format!("l.trackMatteType = {ty};"));
    }
    match idle::expr_of(matte) {
        Some(m) => change(layer, &format!("l.setTrackMatte({m}, {ty});")),
        None => bad(),
    }
}

/// AEGP_RemoveTrackMatte.
unsafe extern "C" fn remove_matte(layer: ae::AEGP_LayerH) -> ae::A_Err {
    change(layer, "l.removeTrackMatte();")
}

/// BAE's blending modes: AE's transfer mode, and whether it is Dancing Dissolve (Dissolve with
/// a random seed per frame).
#[rustfmt::skip]
static MODES: [(&str, u32, bool); 38] = [
    ("normal", ae::PF_Xfer_IN_FRONT as u32, false),
    ("dissolve", ae::PF_Xfer_DISSOLVE as u32, false),
    ("dancing_dissolve", ae::PF_Xfer_DISSOLVE as u32, true),
    ("darken", ae::PF_Xfer_DARKEN as u32, false),
    ("multiply", ae::PF_Xfer_MULTIPLY as u32, false),
    ("color_burn", ae::PF_Xfer_COLOR_BURN2 as u32, false),
    ("classic_color_burn", ae::PF_Xfer_COLOR_BURN as u32, false),
    ("linear_burn", ae::PF_Xfer_LINEAR_BURN as u32, false),
    ("darker_color", ae::PF_Xfer_DARKER_COLOR as u32, false),
    ("add", ae::PF_Xfer_ADD as u32, false),
    ("lighten", ae::PF_Xfer_LIGHTEN as u32, false),
    ("screen", ae::PF_Xfer_SCREEN as u32, false),
    ("color_dodge", ae::PF_Xfer_COLOR_DODGE2 as u32, false),
    ("classic_color_dodge", ae::PF_Xfer_COLOR_DODGE as u32, false),
    ("linear_dodge", ae::PF_Xfer_LINEAR_DODGE as u32, false),
    ("lighter_color", ae::PF_Xfer_LIGHTER_COLOR as u32, false),
    ("overlay", ae::PF_Xfer_OVERLAY as u32, false),
    ("soft_light", ae::PF_Xfer_SOFT_LIGHT as u32, false),
    ("hard_light", ae::PF_Xfer_HARD_LIGHT as u32, false),
    ("linear_light", ae::PF_Xfer_LINEAR_LIGHT as u32, false),
    ("vivid_light", ae::PF_Xfer_VIVID_LIGHT as u32, false),
    ("pin_light", ae::PF_Xfer_PIN_LIGHT as u32, false),
    ("hard_mix", ae::PF_Xfer_HARD_MIX as u32, false),
    ("difference", ae::PF_Xfer_DIFFERENCE2 as u32, false),
    ("classic_difference", ae::PF_Xfer_DIFFERENCE as u32, false),
    ("exclusion", ae::PF_Xfer_EXCLUSION as u32, false),
    ("subtract", ae::PF_Xfer_SUBTRACT as u32, false),
    ("divide", ae::PF_Xfer_DIVIDE as u32, false),
    ("hue", ae::PF_Xfer_HUE as u32, false),
    ("saturation", ae::PF_Xfer_SATURATION as u32, false),
    ("color", ae::PF_Xfer_COLOR as u32, false),
    ("luminosity", ae::PF_Xfer_LUMINOSITY as u32, false),
    ("stencil_alpha", ae::PF_Xfer_MULTIPLY_ALPHA as u32, false),
    ("stencil_luma", ae::PF_Xfer_MULTIPLY_ALPHA_LUMA as u32, false),
    ("silhouette_alpha", ae::PF_Xfer_MULTIPLY_NOT_ALPHA as u32, false),
    ("silhouette_luma", ae::PF_Xfer_MULTIPLY_NOT_ALPHA_LUMA as u32, false),
    ("alpha_add", ae::PF_Xfer_ALPHA_ADD as u32, false),
    ("luminescent_premul", ae::PF_Xfer_ADDITIVE_PREMUL as u32, false),
];

/// AE's transfer mode for blending mode token `blend`, and whether it is Dancing Dissolve.
fn xfer(blend: &str) -> Option<(u32, bool)> {
    let (_, mode, random) = MODES.iter().find(|m| m.0 == blend)?;
    Some((*mode, *random))
}

/// AE's track matte for matte mode token `mode` (`None`: no matte).
fn matte_kind(mode: Option<&str>) -> ae::AEGP_TrackMatte {
    (match mode {
        Some("alpha") => ae::AEGP_TrackMatte_ALPHA,
        Some("alpha_inverted") => ae::AEGP_TrackMatte_NOT_ALPHA,
        Some("luma") => ae::AEGP_TrackMatte_LUMA,
        Some("luma_inverted") => ae::AEGP_TrackMatte_NOT_LUMA,
        _ => ae::AEGP_TrackMatte_NO_TRACK_MATTE,
    }) as ae::AEGP_TrackMatte
}

/// A layer's transfer mode from its blending mode, Preserve Underlying
/// Transparency and matte mode.
fn transfer(
    blend: &str,
    preserve: bool,
    matte: Option<&str>,
) -> Option<ae::AEGP_LayerTransferMode> {
    let (mode, random) = xfer(blend)?;
    let mut flags = 0;
    if preserve {
        flags |= ae::AEGP_TransferFlag_PRESERVE_ALPHA as u32;
    }
    if random {
        flags |= ae::AEGP_TransferFlag_RANDOMIZE_DISSOLVE as u32;
    }
    Some(ae::AEGP_LayerTransferMode {
        mode: mode as ae::PF_TransferMode,
        flags: flags as ae::AEGP_TransferFlags,
        track_matte: matte_kind(matte),
    })
}

/// AEGP_GetLayerTransferMode: blending mode, Preserve Underlying
/// Transparency and the track matte's mode.
unsafe extern "C" fn transfer_mode(
    layer: ae::AEGP_LayerH,
    out: *mut ae::AEGP_LayerTransferMode,
) -> ae::A_Err {
    if has_no_picture(layer) {
        // SAFETY: the plug-in's out value; all-zero is a mode.
        return unsafe { put(out, std::mem::zeroed()) };
    }
    let mode = match sent(layer) {
        Some((_, f)) => transfer(
            &f.blend,
            f.preserve_transparency,
            f.matte.as_ref().map(|(_, m)| m.as_str()),
        ),
        None => {
            let l = match idle_layer(layer, "a layer's blending mode") {
                Ok(l) => l,
                Err(e) => return e,
            };
            // TrackMatteType.NO_TRACK_MATTE … LUMA_INVERTED (BAE's
            // BlendingMode values are its tokens).
            let body = format!(
                "{} return j([String(l.blendingMode), !!l.preserveTransparency, \
                 l.trackMatteType || 5012]);",
                idle::TO_JSON
            );
            let read =
                idle::ask_layer(l, &body).map(|t| serde_json::from_str::<(String, bool, i64)>(&t));
            match read {
                Ok(Ok((blend, preserve, matte))) => {
                    let mode = ["alpha", "alpha_inverted", "luma", "luma_inverted"]
                        .get(usize::try_from(matte - 5013).unwrap_or(usize::MAX))
                        .copied();
                    transfer(&blend, preserve, mode)
                }
                Ok(Err(_)) => None,
                Err(e) => return e,
            }
        }
    };
    match mode {
        // SAFETY: the plug-in's out value.
        Some(m) => unsafe { put(out, m) },
        None => crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
    }
}

/// AEGP_GetLayerQuality (what BAE sent for a frame's layer).
unsafe extern "C" fn quality(layer: ae::AEGP_LayerH, out: *mut ae::AEGP_LayerQuality) -> ae::A_Err {
    if has_no_picture(layer) {
        // SAFETY: the plug-in's out value.
        return unsafe { put(out, ae::AEGP_LayerQual_WIREFRAME as ae::AEGP_LayerQuality) };
    }
    let Some((_, f)) = sent(layer) else {
        let body = "return l.quality === LayerQuality.WIREFRAME ? 0 : l.quality === LayerQuality.DRAFT ? 1 : 2;";
        // SAFETY: the plug-in's out value.
        return unsafe { answer(layer, "a layer's quality", body, out, |t| t.parse().ok()) };
    };
    let q = match f.quality.as_str() {
        "wireframe" => ae::AEGP_LayerQual_WIREFRAME,
        "draft" => ae::AEGP_LayerQual_DRAFT,
        _ => ae::AEGP_LayerQual_BEST,
    };
    // SAFETY: the plug-in's out value.
    unsafe { put(out, q as ae::AEGP_LayerQuality) }
}

/// AEGP_SetLayerQuality.
unsafe extern "C" fn set_quality(layer: ae::AEGP_LayerH, to: ae::AEGP_LayerQuality) -> ae::A_Err {
    if draws() {
        return locked();
    }
    let name = match to as i32 {
        // (No error in AE, which has the layer without a quality then.)
        q if q == ae::AEGP_LayerQual_NONE as i32 => return ok(),
        q if q == ae::AEGP_LayerQual_WIREFRAME as i32 => "WIREFRAME",
        q if q == ae::AEGP_LayerQual_DRAFT as i32 => "DRAFT",
        q if q == ae::AEGP_LayerQual_BEST as i32 => "BEST",
        _ => return crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
    };
    change(layer, &format!("l.quality = LayerQuality.{name};"))
}

/// AEGP_SetLayerSamplingQuality.
unsafe extern "C" fn set_sampling_quality(
    layer: ae::AEGP_LayerH,
    to: ae::AEGP_LayerSamplingQuality,
) -> ae::A_Err {
    if draws() {
        return locked();
    }
    let name = match to as i32 {
        q if q == ae::AEGP_LayerSamplingQual_BILINEAR as i32 => "BILINEAR",
        q if q == ae::AEGP_LayerSamplingQual_BICUBIC as i32 => "BICUBIC",
        _ => return crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
    };
    change(
        layer,
        &format!("l.samplingQuality = LayerSamplingQuality.{name};"),
    )
}

/// AEGP_GetLayerDancingRandValue: a number of the layer's, the same whenever it is asked for;
/// of one that is blended with Dancing Dissolve another at each time (AE 26.2.1).
unsafe extern "C" fn dancing_number(
    layer: ae::AEGP_LayerH,
    time: *const ae::A_Time,
    out: *mut ae::A_long,
) -> ae::A_Err {
    use std::hash::{Hash as _, Hasher as _};
    // SAFETY: the plug-in's handle, time and out value.
    let (Some(when), Some(t), Some(out)) =
        (unsafe { (layer.cast::<When>().as_ref(), time.as_ref(), fresh(out)) })
    else {
        return bad();
    };
    // SAFETY: all-zero is a mode; the handle is the plug-in's.
    let mut mode: ae::AEGP_LayerTransferMode = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    let known = unsafe { transfer_mode(layer, &mut mode) } == ok();
    let dances = known && mode.flags as u32 & ae::AEGP_TransferFlag_RANDOMIZE_DISSOLVE as u32 != 0;
    let mut h = std::hash::DefaultHasher::new();
    let seconds = f64::from(t.value) / f64::from(t.scale.max(1));
    let at = if dances {
        (seconds * 1e6).round() as i64
    } else {
        0
    };
    (when.layer.id, at).hash(&mut h);
    *out = (h.finish() >> 33) as ae::A_long;
    ok()
}

/// AEGP_SetLayerTransferMode: its blending mode, Preserve Underlying Transparency and what
/// its track matte does.
unsafe extern "C" fn set_transfer_mode(
    layer: ae::AEGP_LayerH,
    to: *const ae::AEGP_LayerTransferMode,
) -> ae::A_Err {
    // SAFETY: the plug-in's value.
    let Some(to) = (unsafe { to.as_ref() }) else {
        return bad();
    };
    if draws() {
        return locked();
    }
    let random = to.flags as u32 & ae::AEGP_TransferFlag_RANDOMIZE_DISSOLVE as u32 != 0;
    let mut modes = MODES.iter().filter(|m| m.1 == to.mode as u32);
    // (Only Dissolve has a random kind.)
    let exact = modes.clone().find(|m| m.2 == random);
    let Some((name, ..)) = exact.or_else(|| modes.next()) else {
        return crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err);
    };
    let kept = to.flags as u32 & ae::AEGP_TransferFlag_PRESERVE_ALPHA as u32 != 0;
    let matte = 5012 + i64::from(to.track_matte);
    change(
        layer,
        &format!(
            "l.blendingMode = '{name}'; l.preserveTransparency = {kept}; \
             if (l.trackMatteType !== {matte}) l.trackMatteType = {matte};"
        ),
    )
}

/// AEGP_GetLayerSamplingQuality (what BAE sent for a frame's layer).
unsafe extern "C" fn sampling_quality(
    layer: ae::AEGP_LayerH,
    out: *mut ae::AEGP_LayerSamplingQuality,
) -> ae::A_Err {
    if has_no_picture(layer) {
        return crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err);
    }
    let Some((_, f)) = sent(layer) else {
        let body = "return l.samplingQuality === LayerSamplingQuality.BICUBIC ? 1 : 0;";
        // SAFETY: the plug-in's out value.
        return unsafe { answer(layer, "a layer's quality", body, out, |t| t.parse().ok()) };
    };
    let q = if f.bicubic {
        ae::AEGP_LayerSamplingQual_BICUBIC
    } else {
        ae::AEGP_LayerSamplingQual_BILINEAR
    };
    // SAFETY: the plug-in's out value.
    unsafe { put(out, q as ae::AEGP_LayerSamplingQuality) }
}

/// AEGP_GetLayerSourceItem: null for a layer without a source.
unsafe extern "C" fn source_item(layer: ae::AEGP_LayerH, out: *mut ae::AEGP_ItemH) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
    let source = match sent(layer) {
        Some((_, f)) => f.source,
        None => match idle_layer(layer, "a layer's source").and_then(idle::source_of) {
            Ok(s) => s,
            Err(e) => return e,
        },
    };
    let item = source
        .as_ref()
        .map_or(std::ptr::null_mut(), |s: &SourceItem| source_handle(s));
    // SAFETY: the plug-in's out value.
    unsafe { put(out, item) }
}

/// The functions given at `version`, by name: the rest are reporting stubs.
fn implemented(version: i32) -> Vec<(&'static str, Stub)> {
    macro_rules! f {
        ($name:literal, $f:expr, $ty:ty) => {
            ($name, slot!($f, $ty))
        };
    }
    type L = ae::AEGP_LayerH;
    type C = ae::AEGP_CompH;
    type T = ae::A_Time;
    type B = ae::A_Boolean;
    type E = ae::A_Err;
    type Mode = ae::AEGP_LTimeMode;
    // Names became UTF-16 in AEGP_LayerSuite6.
    let wide = version >= ae::kAEGPLayerSuiteVersion6 as i32;
    let mut fns = vec![
        f!(
            "AEGP_GetCompNumLayers",
            super::comp_num_layers,
            unsafe extern "C" fn(C, *mut ae::A_long) -> E
        ),
        f!(
            "AEGP_GetCompLayerByIndex",
            super::comp_layer_by_index,
            unsafe extern "C" fn(C, ae::A_long, *mut L) -> E
        ),
        f!(
            "AEGP_GetActiveLayer",
            active_layer,
            unsafe extern "C" fn(*mut L) -> E
        ),
        f!(
            "AEGP_GetLayerIndex",
            super::layer_index,
            unsafe extern "C" fn(L, *mut ae::A_long) -> E
        ),
        f!(
            "AEGP_GetLayerSourceItemID",
            source_item_id,
            unsafe extern "C" fn(L, *mut ae::A_long) -> E
        ),
        f!(
            "AEGP_GetLayerSourceItem",
            source_item,
            unsafe extern "C" fn(L, *mut ae::AEGP_ItemH) -> E
        ),
        f!(
            "AEGP_GetLayerTransferMode",
            transfer_mode,
            unsafe extern "C" fn(L, *mut ae::AEGP_LayerTransferMode) -> E
        ),
        f!(
            "AEGP_GetLayerQuality",
            quality,
            unsafe extern "C" fn(L, *mut ae::AEGP_LayerQuality) -> E
        ),
        f!(
            "AEGP_SetLayerQuality",
            set_quality,
            unsafe extern "C" fn(L, ae::AEGP_LayerQuality) -> E
        ),
        f!(
            "AEGP_SetLayerSamplingQuality",
            set_sampling_quality,
            unsafe extern "C" fn(L, ae::AEGP_LayerSamplingQuality) -> E
        ),
        f!(
            "AEGP_SetLayerTransferMode",
            set_transfer_mode,
            unsafe extern "C" fn(L, *const ae::AEGP_LayerTransferMode) -> E
        ),
        f!(
            "AEGP_GetLayerDancingRandValue",
            dancing_number,
            unsafe extern "C" fn(L, *const T, *mut ae::A_long) -> E
        ),
        f!(
            "AEGP_GetLayerSamplingQuality",
            sampling_quality,
            unsafe extern "C" fn(L, *mut ae::AEGP_LayerSamplingQuality) -> E
        ),
        f!(
            "AEGP_GetLayerParentComp",
            super::layer_parent_comp,
            unsafe extern "C" fn(L, *mut C) -> E
        ),
        f!(
            "AEGP_GetLayerFlags",
            super::layer_flags,
            unsafe extern "C" fn(L, *mut ae::AEGP_LayerFlags) -> E
        ),
        f!(
            "AEGP_SetLayerFlag",
            set_layer_flag,
            unsafe extern "C" fn(L, ae::AEGP_LayerFlags, B) -> E
        ),
        f!(
            "AEGP_IsLayerVideoReallyOn",
            video_really_on,
            unsafe extern "C" fn(L, *mut B) -> E
        ),
        f!(
            "AEGP_GetLayerCurrentTime",
            current_time,
            unsafe extern "C" fn(L, Mode, *mut T) -> E
        ),
        f!(
            "AEGP_GetLayerInPoint",
            super::layer_in_point,
            unsafe extern "C" fn(L, Mode, *mut T) -> E
        ),
        f!(
            "AEGP_GetLayerDuration",
            super::layer_duration,
            unsafe extern "C" fn(L, Mode, *mut T) -> E
        ),
        f!(
            "AEGP_SetLayerInPointAndDuration",
            set_in_and_duration,
            unsafe extern "C" fn(L, Mode, *const T, *const T) -> E
        ),
        f!(
            "AEGP_GetLayerOffset",
            super::layer_offset,
            unsafe extern "C" fn(L, *mut T) -> E
        ),
        f!(
            "AEGP_SetLayerOffset",
            set_offset,
            unsafe extern "C" fn(L, *const T) -> E
        ),
        f!(
            "AEGP_GetLayerStretch",
            super::layer_stretch,
            unsafe extern "C" fn(L, *mut ae::A_Ratio) -> E
        ),
        f!(
            "AEGP_SetLayerStretch",
            set_stretch,
            unsafe extern "C" fn(L, *const ae::A_Ratio) -> E
        ),
        f!(
            "AEGP_IsAddLayerValid",
            can_add,
            unsafe extern "C" fn(ae::AEGP_ItemH, C, *mut B) -> E
        ),
        f!(
            "AEGP_AddLayer",
            add_layer,
            unsafe extern "C" fn(ae::AEGP_ItemH, C, *mut L) -> E
        ),
        f!(
            "AEGP_ReorderLayer",
            reorder,
            unsafe extern "C" fn(L, ae::A_long) -> E
        ),
        f!(
            "AEGP_GetLayerMaskedBounds",
            super::layer_masked_bounds,
            unsafe extern "C" fn(L, Mode, *const T, *mut ae::A_FloatRect) -> E
        ),
        f!(
            "AEGP_GetLayerObjectType",
            super::layer_object_type,
            unsafe extern "C" fn(L, *mut ae::AEGP_ObjectType) -> E
        ),
        f!(
            "AEGP_IsLayer3D",
            super::layer_is_3d::<true>,
            unsafe extern "C" fn(L, *mut B) -> E
        ),
        f!(
            "AEGP_IsLayer2D",
            super::layer_is_3d::<false>,
            unsafe extern "C" fn(L, *mut B) -> E
        ),
        f!(
            "AEGP_IsVideoActive",
            super::layer_video_active,
            unsafe extern "C" fn(L, Mode, *const T, *mut B) -> E
        ),
        f!(
            "AEGP_IsLayerUsedAsTrackMatte",
            used_as_matte,
            unsafe extern "C" fn(L, B, *mut B) -> E
        ),
        f!(
            "AEGP_DoesLayerHaveTrackMatte",
            has_matte,
            unsafe extern "C" fn(L, *mut B) -> E
        ),
        f!(
            "AEGP_ConvertCompToLayerTime",
            comp_to_layer_time,
            unsafe extern "C" fn(L, *const T, *mut T) -> E
        ),
        f!(
            "AEGP_ConvertLayerToCompTime",
            super::layer_to_comp_time,
            unsafe extern "C" fn(L, *const T, *mut T) -> E
        ),
        f!(
            "AEGP_GetLayerID",
            super::layer_id,
            unsafe extern "C" fn(L, *mut ae::AEGP_LayerIDVal) -> E
        ),
        f!(
            "AEGP_GetLayerToWorldXform",
            super::layer_to_world,
            unsafe extern "C" fn(L, *const T, *mut ae::A_Matrix4) -> E
        ),
        f!(
            "AEGP_GetLayerToWorldXformFromView",
            to_world_from_view,
            unsafe extern "C" fn(L, *const T, *const T, *mut ae::A_Matrix4) -> E
        ),
        f!(
            "AEGP_IsLayerAudioReallyOn",
            audio_really_on,
            unsafe extern "C" fn(L, *mut B) -> E
        ),
        f!(
            "AEGP_GetLayerParent",
            parent,
            unsafe extern "C" fn(L, *mut L) -> E
        ),
        f!(
            "AEGP_SetLayerParent",
            set_parent,
            unsafe extern "C" fn(L, L) -> E
        ),
        f!("AEGP_DeleteLayer", delete, unsafe extern "C" fn(L) -> E),
        f!(
            "AEGP_DuplicateLayer",
            duplicate,
            unsafe extern "C" fn(L, *mut L) -> E
        ),
        f!(
            "AEGP_GetLayerFromLayerID",
            super::layer_from_id,
            unsafe extern "C" fn(C, ae::AEGP_LayerIDVal, *mut L) -> E
        ),
        f!(
            "AEGP_GetLayerLabel",
            label,
            unsafe extern "C" fn(L, *mut ae::AEGP_LabelID) -> E
        ),
        f!(
            "AEGP_SetLayerLabel",
            set_label,
            unsafe extern "C" fn(L, ae::AEGP_LabelID) -> E
        ),
        f!(
            "AEGP_GetTrackMatteLayer",
            matte_layer,
            unsafe extern "C" fn(L, *mut L) -> E
        ),
        f!(
            "AEGP_SetTrackMatte",
            set_matte,
            unsafe extern "C" fn(L, L, ae::AEGP_TrackMatte) -> E
        ),
        f!(
            "AEGP_RemoveTrackMatte",
            remove_matte,
            unsafe extern "C" fn(L) -> E
        ),
    ];
    if wide {
        fns.push(f!(
            "AEGP_GetLayerName",
            layer_name,
            unsafe extern "C" fn(
                ae::AEGP_PluginID,
                L,
                *mut ae::AEGP_MemHandle,
                *mut ae::AEGP_MemHandle,
            ) -> E
        ));
        fns.push(f!(
            "AEGP_SetLayerName",
            set_layer_name::<true>,
            unsafe extern "C" fn(L, *const c_void) -> E
        ));
    } else {
        fns.push(f!(
            "AEGP_GetLayerName",
            layer_name_old,
            unsafe extern "C" fn(L, *mut c_char, *mut c_char) -> E
        ));
        fns.push(f!(
            "AEGP_SetLayerName",
            set_layer_name::<false>,
            unsafe extern "C" fn(L, *const c_void) -> E
        ));
    }
    fns
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`: each slot by its function's name in that
/// version (from the SDK's struct; `None` for a version AE never had).
pub(super) fn suite(version: i32) -> Option<*const c_void> {
    by_name(ae::kAEGPLayerSuite, version, &implemented(version), &TABLES)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::host::{Call, World};
    use bae_aex_host::ipc::{CompLayer, Depth, FrameTime, IDENTITY, LayerInfo, LayerKind};

    /// The effect's layer 1 (Screen, preserving transparency, luma-matted
    /// by layer 2, parented to it, a still footage source) above layer 2
    /// (its eye off).
    fn comp_layers() -> [CompLayer; 2] {
        let layer = |id: u32, facts: LayerFacts| CompLayer {
            id,
            start: 0.0,
            in_point: 0.0,
            out_point: 10.0,
            stretch: 1.0,
            adjustment: false,
            three_d: false,
            kind: LayerKind::Av,
            to_world: Some(IDENTITY),
            effects: Vec::new(),
            streams: Vec::new(),
            facts: Some(facts),
            tree: None,
            text_outlines: Vec::new(),
            nested: None,
            definitions: Vec::new(),
            keys: None,
        };
        let base = LayerFacts {
            enabled: true,
            active: true,
            effects: true,
            blend: "normal".into(),
            frame_blending: "off".into(),
            auto_orient: "off".into(),
            quality: "best".into(),
            ..LayerFacts::default()
        };
        [
            layer(
                1,
                LayerFacts {
                    name: "Glass".into(),
                    blend: "screen".into(),
                    preserve_transparency: true,
                    matte: Some((2, "luma".into())),
                    parent: Some(2),
                    solo: true,
                    label: 5,
                    source: Some(SourceItem {
                        id: 14,
                        kind: "footage".into(),
                        name: "plate.png".into(),
                        size: [100, 50],
                        duration: 0.0,
                        frame_rate: [25, 1],
                        pixel_aspect: 1.0,
                        has_video: true,
                        has_audio: false,
                        ..SourceItem::default()
                    }),
                    ..base.clone()
                },
            ),
            layer(
                2,
                LayerFacts {
                    name: "Matte".into(),
                    enabled: false,
                    ..base
                },
            ),
        ]
    }

    /// A layer that shows a comp leads into it (Swarm Builder): the comp's size
    /// and layers, and from those back to it; the effect's comp stays its own.
    #[test]
    fn a_nested_comp_is_walked_into() {
        use crate::aegp::comp_layer_by_index as by_index;
        let mut comp = comp_layers();
        let mut inside = comp_layers();
        for (layer, id) in inside.iter_mut().zip([21, 22]) {
            layer.id = id;
        }
        let when = crate::host::tests::still_frame();
        let mut info = super::super::comp::alone(&when);
        (info.id, info.width) = (50, 64);
        comp[1].facts.as_mut().unwrap().source = Some(SourceItem {
            id: 50,
            kind: "comp".into(),
            ..SourceItem::default()
        });
        comp[1].tree = Some(Default::default());
        comp[1].nested = Some(bae_aex_host::ipc::NestedComp {
            info,
            time: 2.0,
            layers: inside.to_vec(),
        });
        let mut pixels = [0u8; 32];
        let mut input = World {
            width: 4,
            height: 2,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels,
        };
        Call::running_frame(when, &mut input, &mut [], &comp, true, |call| {
            let own = call.frame.as_mut().unwrap().layer_handle(1).unwrap();
            let shows = call.frame.as_mut().unwrap().layer_handle(2).unwrap();
            type FromItem = unsafe extern "C" fn(ae::AEGP_ItemH, *mut ae::AEGP_CompH) -> ae::A_Err;
            let version = ae::kAEGPCompSuiteVersion12 as i32;
            let from_item =
                crate::aegp::function(ae::kAEGPCompSuite, version, "AEGP_GetCompFromItem");
            // SAFETY: that function; handles of the running frame, out values
            // that are locals.
            unsafe {
                let from_item: FromItem = std::mem::transmute(from_item);
                let (mut item, mut nested) = (std::ptr::null_mut(), std::ptr::null_mut());
                assert_eq!(source_item(shows, &mut item), ok());
                assert_eq!(from_item(item, &mut nested), ok());
                assert_eq!(super::super::comp::info(nested).unwrap().width, 64);
                // The effect's comp, which BAE did not say here, is its layer's.
                type Size = unsafe extern "C" fn(
                    ae::AEGP_ItemH,
                    *mut ae::A_long,
                    *mut ae::A_long,
                ) -> ae::A_Err;
                let version = ae::kAEGPItemSuiteVersion9 as i32;
                let size =
                    crate::aegp::function(ae::kAEGPItemSuite, version, "AEGP_GetItemDimensions");
                let size: Size = std::mem::transmute(size);
                let comp_item = crate::aegp::script::item_handle(0);
                let (mut w, mut h) = (0, 0);
                assert_eq!(size(comp_item, &mut w, &mut h), ok());
                assert_eq!((w, h), (4, 2));
                let mut count = 0;
                assert_eq!(crate::aegp::comp_num_layers(nested, &mut count), ok());
                assert_eq!(count, 2);
                let mut layer = std::ptr::null_mut();
                assert_eq!(by_index(nested, 1, &mut layer), ok());
                assert_eq!(names(layer).unwrap().0, "Matte");
                let mut index = -1;
                assert_eq!(crate::aegp::layer_index(layer, &mut index), ok());
                assert_eq!(index, 1);
                let mut around = std::ptr::null_mut();
                assert_eq!(crate::aegp::layer_parent_comp(layer, &mut around), ok());
                assert_eq!(around, nested);
                // At the nested comp's time, not the effect's.
                assert_eq!((*layer.cast::<When>()).at.time, 60);
                assert_eq!(crate::aegp::layer_parent_comp(own, &mut around), ok());
                assert_ne!(around, nested);
                assert_eq!(crate::aegp::comp_num_layers(around, &mut count), ok());
                assert_eq!(count, 2);
                assert_eq!(by_index(around, 1, &mut layer), ok());
                assert_eq!(layer, shows);
            }
        });
    }

    /// While a frame renders, a plug-in reads the comp's layers' names,
    /// compositing, mattes, parents, flags and sources from what BAE sent;
    /// no layer is active.
    #[test]
    fn frame_layers_answer_from_what_bae_sent() {
        let when = When {
            at: FrameTime {
                time: 15,
                step: 1,
                scale: 30,
            },
            scale: 1.0,
            layer: LayerInfo {
                start: 0.0,
                in_point: 0.0,
                out_point: 10.0,
                stretch: 1.0,
                draft: false,
                pixel_aspect: 1.0,
                duration: 10.0,
                adjustment: false,
                three_d: false,
                solid: false,
                bounds: [0.0, 0.0, 4.0, 4.0],
                comp_background: [0.0; 3],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
            asked: None,
        };
        let mut pixels = [0u8; 64];
        let mut input = World {
            width: 4,
            height: 4,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels,
        };
        let comp = comp_layers();
        Call::running_frame(when, &mut input, &mut [], &comp, true, |call| {
            let frame = call.frame.as_mut().unwrap();
            let glass = frame.layer_handle(1).unwrap();
            let matte = frame.layer_handle(2).unwrap();
            // SAFETY: handles of the running frame; out values are locals.
            unsafe {
                let mut mode: ae::AEGP_LayerTransferMode = std::mem::zeroed();
                assert_eq!(transfer_mode(glass, &mut mode), ok());
                assert_eq!(mode.mode, ae::PF_Xfer_SCREEN as ae::PF_TransferMode);
                assert_eq!(
                    mode.flags,
                    ae::AEGP_TransferFlag_PRESERVE_ALPHA as ae::AEGP_TransferFlags
                );
                assert_eq!(
                    mode.track_matte,
                    ae::AEGP_TrackMatte_LUMA as ae::AEGP_TrackMatte
                );
                let mut h = std::ptr::null_mut();
                assert_eq!(matte_layer(glass, &mut h), ok());
                assert_eq!(h, matte);
                assert_eq!(parent(glass, &mut h), ok());
                assert_eq!(h, matte);
                assert_eq!(active_layer(&mut h), ok());
                assert!(h.is_null());
                let mut b = 0;
                assert_eq!(used_as_matte(matte, 0, &mut b), ok());
                assert_eq!(b, 1);
                assert_eq!(video_really_on(matte, &mut b), ok());
                assert_eq!(b, 0);
                let mut label_id = 0;
                assert_eq!(label(glass, &mut label_id), ok());
                assert_eq!(label_id, 5);
                assert_eq!(names(glass).unwrap(), ("Glass".into(), "plate.png".into()));
                let mut flags = 0;
                assert_eq!(super::super::layer_flags(glass, &mut flags), ok());
                let want = ae::AEGP_LayerFlag_VIDEO_ACTIVE
                    | ae::AEGP_LayerFlag_EFFECTS_ACTIVE
                    | ae::AEGP_LayerFlag_SOLO;
                assert_eq!(flags as u32, want as u32);
                let mut item = std::ptr::null_mut();
                assert_eq!(source_item(glass, &mut item), ok());
                type Kind =
                    unsafe extern "C" fn(ae::AEGP_ItemH, *mut ae::AEGP_ItemType) -> ae::A_Err;
                type Size = unsafe extern "C" fn(
                    ae::AEGP_ItemH,
                    *mut ae::A_long,
                    *mut ae::A_long,
                ) -> ae::A_Err;
                let version = ae::kAEGPItemSuiteVersion9 as i32;
                let kind: Kind = std::mem::transmute(crate::aegp::function(
                    ae::kAEGPItemSuite,
                    version,
                    "AEGP_GetItemType",
                ));
                let size: Size = std::mem::transmute(crate::aegp::function(
                    ae::kAEGPItemSuite,
                    version,
                    "AEGP_GetItemDimensions",
                ));
                let mut ty = 0;
                assert_eq!(kind(item, &mut ty), ok());
                assert_eq!(ty, ae::AEGP_ItemType_FOOTAGE as ae::AEGP_ItemType);
                let (mut w, mut hgt) = (0, 0);
                assert_eq!(size(item, &mut w, &mut hgt), ok());
                assert_eq!((w, hgt), (100, 50));
                // The comp the frame is of is the active item.
                type Active = unsafe extern "C" fn(*mut ae::AEGP_ItemH) -> ae::A_Err;
                let name = "AEGP_GetActiveItem";
                let active = crate::aegp::function(ae::kAEGPItemSuite, version, name);
                let active: Active = std::mem::transmute(active);
                assert_eq!(active(&mut item), ok());
                assert_eq!(kind(item, &mut ty), ok());
                assert_eq!(ty, ae::AEGP_ItemType_COMP as ae::AEGP_ItemType);
                assert_eq!(size(item, &mut w, &mut hgt), ok());
                assert!(w > 0 && hgt > 0);
            }
        });
    }
    use crate::aegp::function;
    use crate::aegp::script::{item_handle, with_idle};
    use bae_aex_host::ipc::CompInfo;

    pub(in crate::aegp) fn comp() -> CompInfo {
        CompInfo {
            id: 9,
            name: "Main".into(),
            width: 1920,
            height: 1080,
            pixel_aspect: 1.0,
            frame_rate: [25, 1],
            duration: 10.0,
            background: [0.0; 3],
            work_area: [0.0, 10.0],
            display_start: 0.0,
            shutter: [180.0, -90.0],
            motion_blur: false,
            motion_blur_samples: 16,
            motion_blur_adaptive_limit: 128,
            frame_blending: false,
            draft_3d: false,
            hide_shy_layers: false,
            preserve_resolution: false,
            preserve_frame_rate: false,
            downsample: 1,
            label: 15,
            comment: String::new(),
            ..CompInfo::default()
        }
    }

    /// BAE's scripting as the tests see it: a null layer 5 at the top of
    /// comp 9, starting at 1 s, the comp at 2 s.
    pub(in crate::aegp) fn bae(source: &str) -> Result<String, String> {
        const NULL: &str = "[5, 9, 1, 1, 1, 10, 100, false, false, 100, 100, \"av\", 2, 25, \
                            [0, 0, 0], true, false, false, false, false, true, 4212, 2]";
        if source.contains("return j([l.id") {
            return Ok(NULL.to_owned());
        }
        if source.contains("return j([l.name") {
            return Ok(r#"["Controller", ""]"#.to_owned());
        }
        if source.contains("c.selectedLayers") {
            return Ok("5".to_owned());
        }
        if source.contains("p.valueAtTime(") {
            return Ok("[10, 20]".to_owned());
        }
        Ok(String::new())
    }

    /// In idle time a plug-in reads and sets a new null's Position through
    /// the Stream suite, and gives it an expression: scripts on the
    /// layer's transform property.
    #[test]
    fn idle_layer_streams_go_through_bae() {
        type Create = unsafe extern "C" fn(
            *const u16,
            ae::AEGP_CompH,
            *const ae::A_Time,
            *mut ae::AEGP_LayerH,
        ) -> ae::A_Err;
        type NewStream = unsafe extern "C" fn(
            ae::AEGP_PluginID,
            ae::AEGP_LayerH,
            ae::AEGP_LayerStream,
            *mut ae::AEGP_StreamRefH,
        ) -> ae::A_Err;
        type Value = unsafe extern "C" fn(
            ae::AEGP_PluginID,
            ae::AEGP_StreamRefH,
            ae::AEGP_LTimeMode,
            *const ae::A_Time,
            ae::A_Boolean,
            *mut ae::AEGP_StreamValue2,
        ) -> ae::A_Err;
        type Set = unsafe extern "C" fn(
            ae::AEGP_PluginID,
            ae::AEGP_StreamRefH,
            *mut ae::AEGP_StreamValue2,
        ) -> ae::A_Err;
        type Expr =
            unsafe extern "C" fn(ae::AEGP_PluginID, ae::AEGP_StreamRefH, *const u16) -> ae::A_Err;
        let streams = ae::kAEGPStreamSuite;
        let version = ae::kAEGPStreamSuiteVersion6 as i32;
        let mut sent: Vec<String> = Vec::new();
        let mut script = |source: &str| {
            sent.push(source.to_owned());
            bae(source)
        };
        let _one = crate::host::ONE_CALL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        with_idle(Some(comp()), 1, &mut script, || {
            // SAFETY: each slot holds the function of that name, with the
            // SDK's signature; every pointer is a local.
            unsafe {
                let create: Create = std::mem::transmute(function(
                    ae::kAEGPCompSuite,
                    ae::kAEGPCompSuiteVersion12 as i32,
                    "AEGP_CreateNullInComp",
                ));
                let new_stream: NewStream =
                    std::mem::transmute(function(streams, version, "AEGP_GetNewLayerStream"));
                let value: Value =
                    std::mem::transmute(function(streams, version, "AEGP_GetNewStreamValue"));
                let set: Set =
                    std::mem::transmute(function(streams, version, "AEGP_SetStreamValue"));
                let expr: Expr =
                    std::mem::transmute(function(streams, version, "AEGP_SetExpression"));
                let mut layer = std::ptr::null_mut();
                let name = wide("Ctrl");
                assert_eq!(
                    create(
                        name.as_ptr(),
                        item_handle(9).cast(),
                        std::ptr::null(),
                        &mut layer
                    ),
                    ok()
                );
                let mut stream = std::ptr::null_mut();
                let position = ae::AEGP_LayerStream_POSITION as ae::AEGP_LayerStream;
                assert_eq!(new_stream(1, layer, position, &mut stream), ok());
                let t = ae::A_Time { value: 2, scale: 1 };
                let mut v: ae::AEGP_StreamValue2 = std::mem::zeroed();
                let comp_time = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
                assert_eq!(value(1, stream, comp_time, &t, 0, &mut v), ok());
                let d = v.val.three_d;
                assert_eq!((d.x, d.y, d.z), (10.0, 20.0, 0.0));
                v.val.three_d = ae::AEGP_ThreeDVal {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                };
                assert_eq!(set(1, stream, &mut v), ok());
                let text = wide("wiggle(2, 10)");
                assert_eq!(expr(1, stream, text.as_ptr()), ok());
                // Not a transform stream: not given in idle time yet.
                let zoom = ae::AEGP_LayerStream_ZOOM as ae::AEGP_LayerStream;
                assert_ne!(new_stream(1, layer, zoom, &mut stream), ok());
            }
        });
        let position = "property('ADBE Transform Group').property('ADBE Position')";
        assert!(
            sent.iter()
                .any(|s| s.contains(position) && s.contains("p.valueAtTime(2, false)")),
            "{sent:#?}"
        );
        assert!(
            sent.iter().any(|s| s.contains("p.setValue([1, 2, 3]);")),
            "{sent:#?}"
        );
        assert!(
            sent.iter()
                .any(|s| s.contains(r#"p.expression = "wiggle(2, 10)";"#)),
            "{sent:#?}"
        );
    }

    pub(in crate::aegp) fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// In idle time a plug-in makes a null in the active comp, reads it
    /// with the Layer suite and renames it, selects it: every step a
    /// script BAE runs, the handle the same layer throughout.
    #[test]
    fn idle_layers_are_made_read_and_changed_through_bae() {
        type Create = unsafe extern "C" fn(
            *const u16,
            ae::AEGP_CompH,
            *const ae::A_Time,
            *mut ae::AEGP_LayerH,
        ) -> ae::A_Err;
        type Name = unsafe extern "C" fn(
            ae::AEGP_PluginID,
            ae::AEGP_LayerH,
            *mut ae::AEGP_MemHandle,
            *mut ae::AEGP_MemHandle,
        ) -> ae::A_Err;
        type Rename = unsafe extern "C" fn(ae::AEGP_LayerH, *const u16) -> ae::A_Err;
        type Selection = unsafe extern "C" fn(
            ae::AEGP_PluginID,
            ae::AEGP_CompH,
            *mut ae::AEGP_Collection2H,
        ) -> ae::A_Err;
        type Select = unsafe extern "C" fn(ae::AEGP_CompH, ae::AEGP_Collection2H) -> ae::A_Err;
        let comp_suite = ae::kAEGPCompSuite;
        let layer_suite = ae::kAEGPLayerSuite;
        let mut sent: Vec<String> = Vec::new();
        let mut script = |source: &str| {
            sent.push(source.to_owned());
            bae(source)
        };
        // No frame of another test is running meanwhile.
        let _one = crate::host::ONE_CALL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        with_idle(Some(comp()), 1, &mut script, || {
            // SAFETY: each slot holds the function of that name, with the
            // SDK's signature; every pointer is a local.
            unsafe {
                let create: Create = std::mem::transmute(function(
                    comp_suite,
                    ae::kAEGPCompSuiteVersion12 as i32,
                    "AEGP_CreateNullInComp",
                ));
                let name: Name = std::mem::transmute(function(
                    layer_suite,
                    ae::kAEGPLayerSuiteVersion9 as i32,
                    "AEGP_GetLayerName",
                ));
                let rename: Rename = std::mem::transmute(function(
                    layer_suite,
                    ae::kAEGPLayerSuiteVersion9 as i32,
                    "AEGP_SetLayerName",
                ));
                let selection: Selection = std::mem::transmute(function(
                    comp_suite,
                    ae::kAEGPCompSuiteVersion12 as i32,
                    "AEGP_GetNewCollectionFromCompSelection",
                ));
                let select: Select = std::mem::transmute(function(
                    comp_suite,
                    ae::kAEGPCompSuiteVersion12 as i32,
                    "AEGP_SetSelection",
                ));

                let comp: ae::AEGP_CompH = item_handle(9).cast();
                let mut layer = std::ptr::null_mut();
                let ctrl = wide("Controller");
                assert_eq!(
                    create(ctrl.as_ptr(), comp, std::ptr::null(), &mut layer),
                    ok()
                );
                assert!(!layer.is_null());

                let mut id = 0;
                assert_eq!(super::super::layer_id(layer, &mut id), ok());
                assert_eq!(id, 5);
                let mut parent = std::ptr::null_mut();
                assert_eq!(super::super::layer_parent_comp(layer, &mut parent), ok());
                assert_eq!(parent, comp);
                let mut flags = 0;
                assert_eq!(super::super::layer_flags(layer, &mut flags), ok());
                let null = ae::AEGP_LayerFlag_NULL_LAYER | ae::AEGP_LayerFlag_VIDEO_ACTIVE;
                assert_eq!(flags as u32 & null as u32, null as u32);
                let mut index = -1;
                assert_eq!(super::super::layer_index(layer, &mut index), ok());
                assert_eq!(index, 0);
                // The comp at 2 s is the layer's 1 s.
                let mut now: ae::A_Time = std::mem::zeroed();
                let layer_time = ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode;
                assert_eq!(current_time(layer, layer_time, &mut now), ok());
                assert_eq!((now.value, now.scale), (25600, 25600));

                let (mut n, mut source) = (std::ptr::null_mut(), std::ptr::null_mut());
                assert_eq!(name(1, layer, &mut n, &mut source), ok());
                let mut text = std::ptr::null_mut();
                let memory = &*crate::aegp::script::MEMORY_SUITE1;
                type Lock = unsafe extern "C" fn(ae::AEGP_MemHandle, *mut *mut c_void) -> ae::A_Err;
                let lock: Lock = std::mem::transmute(memory[2]);
                lock(n, &mut text);
                assert_eq!(
                    std::slice::from_raw_parts(text.cast::<u16>(), 11),
                    wide("Controller").as_slice()
                );

                let renamed = wide("Renamed \"1\"");
                assert_eq!(rename(layer, renamed.as_ptr()), ok());

                let mut chosen = std::ptr::null_mut();
                assert_eq!(selection(1, comp, &mut chosen), ok());
                assert_eq!(crate::aegp::collections::layers(chosen), Some(vec![layer]));
                assert_eq!(select(comp, chosen), ok());
            }
        });
        let made = &sent[0];
        assert!(made.contains("app.project.itemByID(9)"), "{made}");
        assert!(made.contains("c.layers.addNull(c.duration)"), "{made}");
        assert!(made.contains(r#"l.name = "Controller""#), "{made}");
        assert!(
            sent.iter()
                .any(|s| s.contains(r#"l.name = "Renamed \"1\"";"#)),
            "{sent:#?}"
        );
        assert!(
            sent.iter().any(|s| s.contains("var ids = [5];")),
            "{sent:#?}"
        );
    }
}
