//! The AEGP Layer suite, every version, by function name. Timing, kind and
//! flags are answered for the layers of a frame from what BAE sent (the
//! functions in the parent module) and for idle layers from what BAE's
//! scripting said; names, parents, labels, track mattes, the selection and
//! every change are idle time's, through BAE's scripting, as AE runs them
//! on its main thread and refuses changes while it renders.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::ffi::{c_char, c_void};
use std::sync::Mutex;

use after_effects_sys as ae;

use super::idle::{self, IdleLayer, give, layer_handle, quoted};
use super::script::{item_id, utf16_handle};
use super::{STUB_SLOTS, Stub, bad, by_name, ok};
use crate::host::{When, running, unsupported};

/// What a frame's layer handle cannot answer (BAE sends a frame's layers'
/// timing and kind only), reported; a bad handle otherwise.
fn not_while_rendering(what: &str) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command or an idle hook.
    match unsafe { running() } {
        Some(call) => unsupported(call, what),
        None => bad(),
    }
}

/// Idle layer `layer`, for what only idle time answers (`what`).
fn idle_layer(layer: ae::AEGP_LayerH, what: &str) -> Result<&'static IdleLayer, ae::A_Err> {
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
    let Some(out) = (unsafe { out.as_mut() }) else {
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
        None => ae::A_Err_GENERIC as ae::A_Err,
    }
}

/// Changes idle layer `layer` with the ExtendScript `body` (`l` the layer,
/// `c` its comp).
fn change(layer: ae::AEGP_LayerH, body: &str) -> ae::A_Err {
    match idle::change_layer(layer, body) {
        Ok(_) => ok(),
        Err(e) => e,
    }
}

/// A handle to the layer the ExtendScript expression `of` gives about idle
/// layer `layer` (`l` in it), null for none.
fn related(layer: ae::AEGP_LayerH, what: &str, of: &str) -> Result<ae::AEGP_LayerH, ae::A_Err> {
    let l = idle_layer(layer, what)?;
    let expr = format!("(function (l) {{ return {of}; }})({})", idle::layer_expr(l));
    layer_handle(Some(l.comp), &expr)
}

/// AEGP_GetActiveLayer: the active comp's selected layer when exactly one
/// is selected, otherwise null.
unsafe extern "C" fn active_layer(out: *mut ae::AEGP_LayerH) -> ae::A_Err {
    // SAFETY: called in a command or idle hook.
    if unsafe { running() }.is_some() {
        return not_while_rendering("the active layer while rendering");
    }
    let expr = "(function (c) { if (!(c instanceof CompItem)) return null; \
                var s = c.selectedLayers; return s.length === 1 ? s[0] : null; })\
                (app.project.activeItem)";
    // SAFETY: the plug-in's out value.
    unsafe { give(layer_handle(None, expr), out) }
}

/// AEGP_GetLayerSourceItemID: 0 for layers without a source.
unsafe extern "C" fn source_item_id(layer: ae::AEGP_LayerH, id: *mut ae::A_long) -> ae::A_Err {
    let body = "return l.source ? l.source.id : 0;";
    // SAFETY: the plug-in's out value.
    unsafe { answer(layer, "a layer's source", body, id, |t| t.parse().ok()) }
}

/// The layer's and its source's names (empty without a source).
fn names(layer: ae::AEGP_LayerH) -> Result<(String, String), ae::A_Err> {
    let l = idle_layer(layer, "a layer's name")?;
    let body = format!(
        "{} return j([l.name, l.source ? l.source.name : '']);",
        idle::TO_JSON
    );
    let text = idle::ask_layer(l, &body)?;
    let [name, source]: [String; 2] =
        serde_json::from_str(&text).map_err(|_| ae::A_Err_GENERIC as ae::A_Err)?;
    Ok((name, source))
}

/// AEGP_GetLayerName (AEGP_LayerSuite6 on): UTF-16 handles.
unsafe extern "C" fn layer_name(
    _: ae::AEGP_PluginID,
    layer: ae::AEGP_LayerH,
    name: *mut ae::AEGP_MemHandle,
    source: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    let (n, s) = match names(layer) {
        Ok(both) => both,
        Err(e) => return e,
    };
    // SAFETY: the plug-in's optional out values.
    unsafe {
        if let Some(out) = name.as_mut() {
            *out = utf16_handle(&n);
        }
        if let Some(out) = source.as_mut() {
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
    let bytes = crate::host::to_platform_text(text);
    let n = bytes.len().min(size - 1);
    // SAFETY: `n + 1 <= size` bytes, as the caller accepts.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr().cast(), out, n);
        *out.add(n) = 0;
    }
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
            ae::A_Err_GENERIC as ae::A_Err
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
    match unsafe { (layer.cast::<When>().as_ref(), time.as_mut()) } {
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
            when.layer.start + s * when.layer.stretch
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
            let local = (seconds - when.layer.start) / when.layer.stretch;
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
    unsafe { give(related(layer, "a layer's parent", "l.parent"), out) }
}

/// AEGP_SetLayerParent: null for none.
unsafe extern "C" fn set_parent(layer: ae::AEGP_LayerH, parent: ae::AEGP_LayerH) -> ae::A_Err {
    let to = if parent.is_null() {
        "null".to_owned()
    } else {
        match idle::layer(parent) {
            Some(p) => idle::layer_expr(p),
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
    // SAFETY: called in a command or idle hook.
    if unsafe { running() }.is_some() {
        return ae::A_Err_GENERIC as ae::A_Err;
    }
    // SAFETY: the plug-in's out value.
    unsafe { give(related(layer, "copying a layer", "l.duplicate()"), out) }
}

/// AEGP_GetLayerLabel.
unsafe extern "C" fn label(layer: ae::AEGP_LayerH, out: *mut ae::AEGP_LabelID) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match (idle_layer(layer, "a layer's label"), unsafe {
        out.as_mut()
    }) {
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
        (item_id(item), comp_id(comp), unsafe { valid.as_mut() })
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
    // SAFETY: called in a command or idle hook.
    if unsafe { running() }.is_some() {
        return ae::A_Err_GENERIC as ae::A_Err;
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

/// AEGP_IsLayerVideoReallyOn: on, and not hidden by another layer's solo.
unsafe extern "C" fn video_really_on(layer: ae::AEGP_LayerH, on: *mut ae::A_Boolean) -> ae::A_Err {
    let body = "var solo = false; for (var i = 1; i <= c.numLayers; i++) \
                if (c.layer(i).solo) solo = true; \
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
    match idle::layer(matte) {
        Some(m) => change(
            layer,
            &format!("l.setTrackMatte({}, {ty});", idle::layer_expr(m)),
        ),
        None => bad(),
    }
}

/// AEGP_RemoveTrackMatte.
unsafe extern "C" fn remove_matte(layer: ae::AEGP_LayerH) -> ae::A_Err {
    change(layer, "l.removeTrackMatte();")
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
mod tests {
    use super::*;
    use crate::aegp::function;
    use crate::aegp::script::{item_handle, with_idle};
    use bae_aex_host::ipc::CompInfo;

    fn comp() -> CompInfo {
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
            downsample: 1,
        }
    }

    /// BAE's scripting as the tests see it: a null layer 5 at the top of
    /// comp 9, starting at 1 s, the comp at 2 s.
    fn bae(source: &str) -> Result<String, String> {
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
        Ok(String::new())
    }

    fn wide(text: &str) -> Vec<u16> {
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
                assert_eq!((now.value, now.scale), (25, 25));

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
