//! The AEGP Layer Mask and Mask Outline suites, every version: the masks
//! of the effect's layer as BAE sent them with the frame.
//!
//! A mask handle is the mask's place in the layer (boxed); an outline is
//! a copy owned by the stream value that gave it (a mask stream's), so
//! the outline functions that change it change that copy, as in AE until
//! the value is set back. Changing the layer's masks themselves is not
//! done while a frame renders (AE refuses project changes then).

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::MaskPath;

use super::{STUB_SLOTS, Stub, bad, by_name, ok};
use crate::host::{FrameCall, When, running, unsupported};

/// The running frame.
///
/// # Safety
/// Called while the plug-in runs a command.
unsafe fn frame<'a>() -> Option<&'a mut FrameCall> {
    // SAFETY: as the caller accepts.
    unsafe { running() }?.frame.as_mut()
}

/// Whether `layer` is the effect's own layer (whose masks BAE sends).
///
/// # Safety
/// `layer` is null or a layer handle the runner gave out.
unsafe fn own(frame: &FrameCall, layer: ae::AEGP_LayerH) -> bool {
    // SAFETY: as the caller accepts: layer handles are `When`s.
    unsafe { layer.cast::<When>().as_ref() }.is_some_and(|w| w.layer.id == frame.when.layer.id)
}

/// A mask handle: the mask's place among the layer's.
pub(super) fn new_mask(index: usize) -> ae::AEGP_MaskRefH {
    Box::into_raw(Box::new(index)).cast()
}

/// The mask a handle is, in the running frame.
///
/// # Safety
/// `mask` is null or from [`new_mask`], not disposed.
pub(super) unsafe fn mask<'a>(mask: ae::AEGP_MaskRefH) -> Option<(usize, &'a MaskPath)> {
    // SAFETY: as the caller accepts.
    let index = *unsafe { mask.cast::<usize>().as_ref() }?;
    // SAFETY: called in a command.
    let frame = unsafe { frame() }?;
    Some((index, frame.masks.get(index)?))
}

/// An outline handle owning a copy of `m`.
pub(super) fn new_outline(m: &MaskPath) -> ae::AEGP_MaskOutlineValH {
    Box::into_raw(Box::new(m.clone())).cast()
}

/// Frees an outline from [`new_outline`].
///
/// # Safety
/// `outline` is from [`new_outline`], freed once.
pub(super) unsafe fn free_outline(outline: ae::AEGP_MaskOutlineValH) {
    if !outline.is_null() {
        // SAFETY: as the caller accepts.
        drop(unsafe { Box::from_raw(outline.cast::<MaskPath>()) });
    }
}

/// # Safety
/// `outline` is null or from [`new_outline`], not freed.
unsafe fn outline<'a>(outline: ae::AEGP_MaskOutlineValH) -> Option<&'a mut MaskPath> {
    // SAFETY: as the caller accepts.
    unsafe { outline.cast::<MaskPath>().as_mut() }
}

/// Changing a layer's masks: AE refuses it while a frame renders (and BAE
/// sends masks only with frames).
fn no_project_change() -> ae::A_Err {
    // SAFETY: called in a command or an idle hook.
    match unsafe { running() } {
        Some(_) => crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
        None => bad(),
    }
}

// ---------------------------------------------------------------- layer masks

/// AEGP_GetLayerNumMasks.
unsafe extern "C" fn num_masks(layer: ae::AEGP_LayerH, count: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: called in a command; `count` the plug-in's out value.
    let (Some(frame), Some(out)) = (unsafe { frame() }, unsafe { count.as_mut() }) else {
        return bad();
    };
    // SAFETY: the plug-in's layer handle.
    if !unsafe { own(frame, layer) } {
        // SAFETY: layer handles are `When`s first.
        let id = unsafe { layer.cast::<When>().as_ref() }.map(|w| w.layer.id);
        return match id.and_then(|id| of(frame, id)) {
            Some(n) => {
                *out = n as ae::A_long;
                ok()
            }
            None => crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
        };
    }
    *out = frame.masks.len() as ae::A_long;
    ok()
}

/// How many masks the frame's layer `layer`, not the effect's own, has: from its
/// property tree (`None` until BAE has sent it: it comes with the frame drawn
/// again).
pub(super) fn of(frame: &mut crate::host::FrameCall, layer: u32) -> Option<usize> {
    let tree = &frame.slot(layer)?.tree;
    if tree.is_empty() {
        frame.want_layers(bae_aex_host::ipc::LayerDetail::Trees);
        return None;
    }
    let group = tree
        .iter()
        .find(|e| e.node.match_name == "ADBE Mask Parade");
    Some(group.map_or(0, |g| g.children.len()))
}

/// AEGP_GetLayerMaskByIndex.
unsafe extern "C" fn mask_by_index(
    layer: ae::AEGP_LayerH,
    index: ae::AEGP_MaskIndex,
    out: *mut ae::AEGP_MaskRefH,
) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle and out value.
    let (Some(frame), Some(out)) = (unsafe { frame() }, unsafe { out.as_mut() }) else {
        return bad();
    };
    // SAFETY: the plug-in's layer handle.
    let own = unsafe { own(frame, layer) };
    match usize::try_from(index)
        .ok()
        .filter(|i| own && *i < frame.masks.len())
    {
        Some(i) => {
            *out = new_mask(i);
            ok()
        }
        None => bad(),
    }
}

/// AEGP_DisposeMask.
unsafe extern "C" fn dispose_mask(mask: ae::AEGP_MaskRefH) -> ae::A_Err {
    if mask.is_null() {
        return bad();
    }
    // SAFETY: mask handles are boxes from `new_mask`, disposed once.
    drop(unsafe { Box::from_raw(mask.cast::<usize>()) });
    ok()
}

/// Writes what `get` makes of mask `handle` to `out`.
///
/// # Safety
/// `handle` is null or from [`new_mask`]; `out` null or the plug-in's.
unsafe fn answer<T>(
    handle: ae::AEGP_MaskRefH,
    out: *mut T,
    get: impl FnOnce(&MaskPath) -> T,
) -> ae::A_Err {
    // SAFETY: as the caller accepts.
    match unsafe { (mask(handle), out.as_mut()) } {
        (Some((_, m)), Some(out)) => {
            *out = get(m);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetMaskInvert.
unsafe extern "C" fn mask_invert(m: ae::AEGP_MaskRefH, out: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(m, out, |m| ae::A_Boolean::from(m.inverted)) }
}

/// AEGP_GetMaskMode.
unsafe extern "C" fn mask_mode(m: ae::AEGP_MaskRefH, out: *mut ae::PF_MaskMode) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(m, out, |m| ae::PF_MaskMode::from(m.mode)) }
}

/// AEGP_GetMaskMotionBlurState: same as the layer (BAE's masks have no
/// setting of their own yet).
unsafe extern "C" fn mask_blur(m: ae::AEGP_MaskRefH, out: *mut ae::AEGP_MaskMBlur) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe {
        answer(m, out, |_| {
            ae::AEGP_MaskMBlur_SAME_AS_LAYER as ae::AEGP_MaskMBlur
        })
    }
}

/// AEGP_GetMaskFeatherFalloff.
unsafe extern "C" fn mask_falloff(
    m: ae::AEGP_MaskRefH,
    out: *mut ae::AEGP_MaskFeatherFalloff,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe {
        answer(m, out, |m| {
            if m.linear_falloff {
                ae::AEGP_MaskFeatherFalloff_LINEAR as ae::AEGP_MaskFeatherFalloff
            } else {
                ae::AEGP_MaskFeatherFalloff_SMOOTH as ae::AEGP_MaskFeatherFalloff
            }
        })
    }
}

/// AEGP_GetMaskID.
unsafe extern "C" fn mask_id(m: ae::AEGP_MaskRefH, out: *mut ae::AEGP_MaskIDVal) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    unsafe { answer(m, out, |m| m.id as ae::AEGP_MaskIDVal) }
}

/// The mask setters and makers (SetMaskInvert … DuplicateMask): AE takes
/// them only outside renders, where BAE sends no masks.
unsafe extern "C" fn change_mask() -> ae::A_Err {
    no_project_change()
}

/// AEGP_GetMaskColor / GetMaskLockState / GetMaskIsRotoBezier: not sent
/// by BAE yet.
fn not_sent(what: &str) -> ae::A_Err {
    // SAFETY: called in a command.
    match unsafe { running() } {
        Some(call) => unsupported(call, what),
        None => bad(),
    }
}

unsafe extern "C" fn mask_color(_: ae::AEGP_MaskRefH, _: *mut ae::AEGP_ColorVal) -> ae::A_Err {
    not_sent("a mask's colour")
}

unsafe extern "C" fn mask_locked(_: ae::AEGP_MaskRefH, _: *mut ae::A_Boolean) -> ae::A_Err {
    not_sent("whether a mask is locked")
}

unsafe extern "C" fn mask_roto(_: ae::AEGP_MaskRefH, _: *mut ae::A_Boolean) -> ae::A_Err {
    not_sent("whether a mask is RotoBezier")
}

// ---------------------------------------------------------------- outlines

/// Segments of an outline: one per vertex when closed, else one fewer.
fn segments(m: &MaskPath) -> usize {
    match m.vertices.len() {
        0 => 0,
        n if m.closed => n,
        n => n - 1,
    }
}

/// AEGP_IsMaskOutlineOpen.
unsafe extern "C" fn is_open(o: ae::AEGP_MaskOutlineValH, open: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's outline and out value.
    match unsafe { (outline(o), open.as_mut()) } {
        (Some(m), Some(out)) => {
            *out = ae::A_Boolean::from(!m.closed);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_SetMaskOutlineOpen.
unsafe extern "C" fn set_open(o: ae::AEGP_MaskOutlineValH, open: ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's outline.
    match unsafe { outline(o) } {
        Some(m) => {
            m.closed = open == 0;
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetMaskOutlineNumSegments.
unsafe extern "C" fn num_segments(
    o: ae::AEGP_MaskOutlineValH,
    count: *mut ae::A_long,
) -> ae::A_Err {
    // SAFETY: the plug-in's outline and out value.
    match unsafe { (outline(o), count.as_mut()) } {
        (Some(m), Some(out)) => {
            *out = segments(m) as ae::A_long;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetMaskOutlineVertexInfo: points 0 to the segment count (a closed
/// outline's last is its first).
unsafe extern "C" fn vertex_info(
    o: ae::AEGP_MaskOutlineValH,
    which: ae::AEGP_VertexIndex,
    vertex: *mut ae::AEGP_MaskVertex,
) -> ae::A_Err {
    // SAFETY: the plug-in's outline and out value.
    let (Some(m), Some(out)) = (unsafe { outline(o) }, unsafe { vertex.as_mut() }) else {
        return bad();
    };
    let n = m.vertices.len();
    match usize::try_from(which)
        .ok()
        .filter(|w| n > 0 && *w <= segments(m))
    {
        Some(w) => {
            let [x, y, in_x, in_y, out_x, out_y] = m.vertices[w % n];
            *out = ae::AEGP_MaskVertex {
                x,
                y,
                tan_in_x: in_x,
                tan_in_y: in_y,
                tan_out_x: out_x,
                tan_out_y: out_y,
            };
            ok()
        }
        None => bad(),
    }
}

/// AEGP_SetMaskOutlineVertexInfo.
unsafe extern "C" fn set_vertex_info(
    o: ae::AEGP_MaskOutlineValH,
    which: ae::AEGP_VertexIndex,
    vertex: *const ae::AEGP_MaskVertex,
) -> ae::A_Err {
    // SAFETY: the plug-in's outline and value.
    let (Some(m), Some(v)) = (unsafe { outline(o) }, unsafe { vertex.as_ref() }) else {
        return bad();
    };
    match usize::try_from(which)
        .ok()
        .filter(|w| *w < m.vertices.len())
    {
        Some(w) => {
            m.vertices[w] = [v.x, v.y, v.tan_in_x, v.tan_in_y, v.tan_out_x, v.tan_out_y];
            ok()
        }
        None => bad(),
    }
}

/// AEGP_CreateVertex: a vertex at `at` (a copy of its neighbour, as AE
/// makes one the plug-in then places).
unsafe extern "C" fn create_vertex(
    o: ae::AEGP_MaskOutlineValH,
    at: ae::AEGP_VertexIndex,
) -> ae::A_Err {
    // SAFETY: the plug-in's outline.
    let Some(m) = (unsafe { outline(o) }) else {
        return bad();
    };
    match usize::try_from(at).ok().filter(|a| *a <= m.vertices.len()) {
        Some(a) => {
            let like = m.vertices.get(a).or(m.vertices.last()).copied();
            m.vertices.insert(
                a,
                like.map_or([0.0; 6], |v| [v[0], v[1], 0.0, 0.0, 0.0, 0.0]),
            );
            ok()
        }
        None => bad(),
    }
}

/// AEGP_DeleteVertex.
unsafe extern "C" fn delete_vertex(
    o: ae::AEGP_MaskOutlineValH,
    at: ae::AEGP_VertexIndex,
) -> ae::A_Err {
    // SAFETY: the plug-in's outline.
    let Some(m) = (unsafe { outline(o) }) else {
        return bad();
    };
    match usize::try_from(at).ok().filter(|a| *a < m.vertices.len()) {
        Some(a) => {
            m.vertices.remove(a);
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetMaskOutlineNumFeathers.
unsafe extern "C" fn num_feathers(
    o: ae::AEGP_MaskOutlineValH,
    count: *mut ae::A_long,
) -> ae::A_Err {
    // SAFETY: the plug-in's outline and out value.
    match unsafe { (outline(o), count.as_mut()) } {
        (Some(m), Some(out)) => {
            *out = m.feathers.len() as ae::A_long;
            ok()
        }
        _ => bad(),
    }
}

fn feather(f: &[f64; 7]) -> ae::AEGP_MaskFeather {
    ae::AEGP_MaskFeather {
        segment: f[0] as ae::A_long,
        segment_sF: f[1],
        radiusF: f[2],
        ui_corner_angleF: f[3] as ae::PF_FpShort,
        tensionF: f[4] as ae::PF_FpShort,
        interp: if f[5] != 0.0 {
            ae::AEGP_MaskFeatherInterp_HOLD_CW as ae::AEGP_MaskFeatherInterp
        } else {
            ae::AEGP_MaskFeatherInterp_NORMAL as ae::AEGP_MaskFeatherInterp
        },
        type_: if f[6] != 0.0 {
            ae::AEGP_MaskFeatherType_INNER as ae::AEGP_MaskFeatherType
        } else {
            ae::AEGP_MaskFeatherType_OUTER as ae::AEGP_MaskFeatherType
        },
    }
}

fn from_feather(f: &ae::AEGP_MaskFeather) -> [f64; 7] {
    [
        f64::from(f.segment),
        f.segment_sF,
        f.radiusF,
        f64::from(f.ui_corner_angleF),
        f64::from(f.tensionF),
        f64::from(u8::from(
            f.interp == ae::AEGP_MaskFeatherInterp_HOLD_CW as ae::AEGP_MaskFeatherInterp,
        )),
        f64::from(u8::from(
            f.type_ == ae::AEGP_MaskFeatherType_INNER as ae::AEGP_MaskFeatherType,
        )),
    ]
}

/// AEGP_GetMaskOutlineFeatherInfo.
unsafe extern "C" fn feather_info(
    o: ae::AEGP_MaskOutlineValH,
    which: ae::AEGP_FeatherIndex,
    out: *mut ae::AEGP_MaskFeather,
) -> ae::A_Err {
    // SAFETY: the plug-in's outline and out value.
    let (Some(m), Some(out)) = (unsafe { outline(o) }, unsafe { out.as_mut() }) else {
        return bad();
    };
    match usize::try_from(which).ok().and_then(|w| m.feathers.get(w)) {
        Some(f) => {
            *out = feather(f);
            ok()
        }
        None => bad(),
    }
}

/// AEGP_SetMaskOutlineFeatherInfo.
unsafe extern "C" fn set_feather_info(
    o: ae::AEGP_MaskOutlineValH,
    which: ae::AEGP_VertexIndex,
    f: *const ae::AEGP_MaskFeather,
) -> ae::A_Err {
    // SAFETY: the plug-in's outline and value.
    let (Some(m), Some(f)) = (unsafe { outline(o) }, unsafe { f.as_ref() }) else {
        return bad();
    };
    match usize::try_from(which)
        .ok()
        .and_then(|w| m.feathers.get_mut(w))
    {
        Some(slot) => {
            *slot = from_feather(f);
            ok()
        }
        None => bad(),
    }
}

/// AEGP_CreateMaskOutlineFeather: kept in path order; its index out.
unsafe extern "C" fn create_feather(
    o: ae::AEGP_MaskOutlineValH,
    f: *const ae::AEGP_MaskFeather,
    index: *mut ae::AEGP_FeatherIndex,
) -> ae::A_Err {
    // SAFETY: the plug-in's outline, value and out value.
    let (Some(m), Some(f), Some(out)) = (unsafe { outline(o) }, unsafe { f.as_ref() }, unsafe {
        index.as_mut()
    }) else {
        return bad();
    };
    let new = from_feather(f);
    let at = m
        .feathers
        .partition_point(|g| (g[0], g[1]) <= (new[0], new[1]));
    m.feathers.insert(at, new);
    *out = at as ae::AEGP_FeatherIndex;
    ok()
}

/// AEGP_DeleteMaskOutlineFeather.
unsafe extern "C" fn delete_feather(
    o: ae::AEGP_MaskOutlineValH,
    at: ae::AEGP_FeatherIndex,
) -> ae::A_Err {
    // SAFETY: the plug-in's outline.
    let Some(m) = (unsafe { outline(o) }) else {
        return bad();
    };
    match usize::try_from(at).ok().filter(|a| *a < m.feathers.len()) {
        Some(a) => {
            m.feathers.remove(a);
            ok()
        }
        None => bad(),
    }
}

// ---------------------------------------------------------------- tables

static MASK_TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());
static OUTLINE_TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The Layer Mask suite at `version`.
pub(super) fn mask_suite(version: i32) -> Option<*const std::ffi::c_void> {
    type M = ae::AEGP_MaskRefH;
    type E = ae::A_Err;
    type Change = unsafe extern "C" fn() -> E;
    let change = slot!(change_mask, Change);
    let given = [
        (
            "AEGP_GetLayerNumMasks",
            slot!(
                num_masks,
                unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::A_long) -> E
            ),
        ),
        (
            "AEGP_GetLayerMaskByIndex",
            slot!(
                mask_by_index,
                unsafe extern "C" fn(ae::AEGP_LayerH, ae::AEGP_MaskIndex, *mut M) -> E
            ),
        ),
        (
            "AEGP_DisposeMask",
            slot!(dispose_mask, unsafe extern "C" fn(M) -> E),
        ),
        (
            "AEGP_GetMaskInvert",
            slot!(
                mask_invert,
                unsafe extern "C" fn(M, *mut ae::A_Boolean) -> E
            ),
        ),
        (
            "AEGP_GetMaskMode",
            slot!(
                mask_mode,
                unsafe extern "C" fn(M, *mut ae::PF_MaskMode) -> E
            ),
        ),
        (
            "AEGP_GetMaskMotionBlurState",
            slot!(
                mask_blur,
                unsafe extern "C" fn(M, *mut ae::AEGP_MaskMBlur) -> E
            ),
        ),
        (
            "AEGP_GetMaskFeatherFalloff",
            slot!(
                mask_falloff,
                unsafe extern "C" fn(M, *mut ae::AEGP_MaskFeatherFalloff) -> E
            ),
        ),
        (
            "AEGP_GetMaskID",
            slot!(
                mask_id,
                unsafe extern "C" fn(M, *mut ae::AEGP_MaskIDVal) -> E
            ),
        ),
        (
            "AEGP_GetMaskColor",
            slot!(
                mask_color,
                unsafe extern "C" fn(M, *mut ae::AEGP_ColorVal) -> E
            ),
        ),
        (
            "AEGP_GetMaskLockState",
            slot!(
                mask_locked,
                unsafe extern "C" fn(M, *mut ae::A_Boolean) -> E
            ),
        ),
        (
            "AEGP_GetMaskIsRotoBezier",
            slot!(mask_roto, unsafe extern "C" fn(M, *mut ae::A_Boolean) -> E),
        ),
        ("AEGP_SetMaskInvert", change),
        ("AEGP_SetMaskMode", change),
        ("AEGP_SetMaskMotionBlurState", change),
        ("AEGP_SetMaskFeatherFalloff", change),
        ("AEGP_CreateNewMask", change),
        ("AEGP_DeleteMaskFromLayer", change),
        ("AEGP_SetMaskColor", change),
        ("AEGP_SetMaskLockState", change),
        ("AEGP_SetMaskIsRotoBezier", change),
        ("AEGP_DuplicateMask", change),
    ];
    by_name(ae::kAEGPMaskSuite, version, &given, &MASK_TABLES)
}

/// The Mask Outline suite at `version`.
pub(super) fn outline_suite(version: i32) -> Option<*const std::ffi::c_void> {
    type O = ae::AEGP_MaskOutlineValH;
    type E = ae::A_Err;
    let given = [
        (
            "AEGP_IsMaskOutlineOpen",
            slot!(is_open, unsafe extern "C" fn(O, *mut ae::A_Boolean) -> E),
        ),
        (
            "AEGP_SetMaskOutlineOpen",
            slot!(set_open, unsafe extern "C" fn(O, ae::A_Boolean) -> E),
        ),
        (
            "AEGP_GetMaskOutlineNumSegments",
            slot!(num_segments, unsafe extern "C" fn(O, *mut ae::A_long) -> E),
        ),
        (
            "AEGP_GetMaskOutlineVertexInfo",
            slot!(
                vertex_info,
                unsafe extern "C" fn(O, ae::AEGP_VertexIndex, *mut ae::AEGP_MaskVertex) -> E
            ),
        ),
        (
            "AEGP_SetMaskOutlineVertexInfo",
            slot!(
                set_vertex_info,
                unsafe extern "C" fn(O, ae::AEGP_VertexIndex, *const ae::AEGP_MaskVertex) -> E
            ),
        ),
        (
            "AEGP_CreateVertex",
            slot!(
                create_vertex,
                unsafe extern "C" fn(O, ae::AEGP_VertexIndex) -> E
            ),
        ),
        (
            "AEGP_DeleteVertex",
            slot!(
                delete_vertex,
                unsafe extern "C" fn(O, ae::AEGP_VertexIndex) -> E
            ),
        ),
        (
            "AEGP_GetMaskOutlineNumFeathers",
            slot!(num_feathers, unsafe extern "C" fn(O, *mut ae::A_long) -> E),
        ),
        (
            "AEGP_GetMaskOutlineFeatherInfo",
            slot!(
                feather_info,
                unsafe extern "C" fn(O, ae::AEGP_FeatherIndex, *mut ae::AEGP_MaskFeather) -> E
            ),
        ),
        (
            "AEGP_SetMaskOutlineFeatherInfo",
            slot!(
                set_feather_info,
                unsafe extern "C" fn(O, ae::AEGP_VertexIndex, *const ae::AEGP_MaskFeather) -> E
            ),
        ),
        (
            "AEGP_CreateMaskOutlineFeather",
            slot!(
                create_feather,
                unsafe extern "C" fn(
                    O,
                    *const ae::AEGP_MaskFeather,
                    *mut ae::AEGP_FeatherIndex,
                ) -> E
            ),
        ),
        (
            "AEGP_DeleteMaskOutlineFeather",
            slot!(
                delete_feather,
                unsafe extern "C" fn(O, ae::AEGP_FeatherIndex) -> E
            ),
        ),
    ];
    by_name(ae::kAEGPMaskOutlineSuite, version, &given, &OUTLINE_TABLES)
}
