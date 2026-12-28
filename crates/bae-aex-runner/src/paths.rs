//! The PF Path Query and Path Data suites (the masks of the effect's layer,
//! as BAE sent them with the frame) and the PF Batch Sampling suite.
//!
//! A path outline handle points to the mask in the running frame; a
//! segment's length table (`PF_PathSegPrepPtr`) is a box the plug-in hands
//! back to free.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use after_effects_sys as ae;
use bae_aex_host::ipc::MaskPath;

use crate::host::{FrameCall, call, unsupported};

pub(crate) fn ok() -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

pub(crate) fn bad() -> ae::PF_Err {
    crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err)
}

/// The frame the command of `effect_ref` renders.
///
/// # Safety
/// `effect_ref` is null or the running command's call.
pub(crate) unsafe fn frame<'a>(effect_ref: ae::PF_ProgPtr) -> Option<&'a mut FrameCall> {
    if effect_ref.is_null() {
        return None;
    }
    // SAFETY: as the caller accepts.
    unsafe { call(effect_ref) }.frame.as_mut()
}

/// The mask with PF_PathID `id` in the running frame.
///
/// # Safety
/// As [`frame`].
unsafe fn mask<'a>(effect_ref: ae::PF_ProgPtr, id: ae::PF_PathID) -> Option<&'a MaskPath> {
    // SAFETY: as the caller accepts.
    let frame = unsafe { frame(effect_ref) }?;
    frame.masks.iter().find(|m| m.id == id as u32)
}

/// The mask a path outline handle is.
///
/// # Safety
/// `path` is null or a handle [`checkout_path`] gave, while its frame runs.
pub(crate) unsafe fn outline<'a>(path: ae::PF_PathOutlinePtr) -> Option<&'a MaskPath> {
    // SAFETY: as the caller accepts.
    unsafe { path.cast::<MaskPath>().as_ref() }
}

// ---------------------------------------------------------------- query

/// PF_NumPaths.
unsafe extern "C" fn num_paths(effect_ref: ae::PF_ProgPtr, count: *mut ae::A_long) -> ae::PF_Err {
    // SAFETY: the plug-in's call and out value.
    match unsafe { (frame(effect_ref), count.as_mut()) } {
        (Some(frame), Some(out)) => {
            *out = frame.masks.len() as ae::A_long;
            ok()
        }
        _ => bad(),
    }
}

/// PF_PathInfo: the id of path `index` (top first).
unsafe extern "C" fn path_info(
    effect_ref: ae::PF_ProgPtr,
    index: ae::A_long,
    id: *mut ae::PF_PathID,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call and out value.
    let (Some(frame), Some(out)) = (unsafe { frame(effect_ref) }, unsafe { id.as_mut() }) else {
        return bad();
    };
    match usize::try_from(index).ok().and_then(|i| frame.masks.get(i)) {
        Some(m) => {
            *out = m.id as ae::PF_PathID;
            ok()
        }
        None => bad(),
    }
}

/// PF_CheckoutPath: the path at that time; a deleted path gives null.
unsafe extern "C" fn checkout_path(
    effect_ref: ae::PF_ProgPtr,
    id: ae::PF_PathID,
    time: ae::A_long,
    _: ae::A_long,
    scale: ae::A_u_long,
    path: *mut ae::PF_PathOutlinePtr,
) -> ae::PF_Err {
    if effect_ref.is_null() {
        return bad();
    }
    // SAFETY: the plug-in's call and out value.
    let (call, Some(out)) = (unsafe { call(effect_ref) }, unsafe { path.as_mut() }) else {
        return bad();
    };
    let Some(frame) = call.frame.as_mut() else {
        return bad();
    };
    let mut masks = &raw const frame.masks;
    if !frame.is_now(time, scale) && frame.masks_move && scale > 0 {
        let seconds = f64::from(time) / f64::from(scale);
        let comp = frame.when.layer.to_comp(seconds);
        if let Some(then) = frame.then_at(comp, "a mask path") {
            masks = &raw const then.masks;
        }
    }
    // SAFETY: the frame's, which stay until it ends.
    *out = unsafe { &*masks }
        .iter()
        .find(|m| m.id == id as u32)
        .map_or(std::ptr::null_mut(), |m| {
            std::ptr::from_ref(m).cast_mut().cast()
        });
    ok()
}

/// PF_CheckinPath: paths are read only here.
unsafe extern "C" fn checkin_path(
    _: ae::PF_ProgPtr,
    _: ae::PF_PathID,
    _: ae::PF_Boolean,
    _: ae::PF_PathOutlinePtr,
) -> ae::PF_Err {
    ok()
}

pub(crate) static PATH_QUERY_SUITE: ae::PF_PathQuerySuite1 = ae::PF_PathQuerySuite1 {
    PF_NumPaths: Some(num_paths),
    PF_PathInfo: Some(path_info),
    PF_CheckoutPath: Some(checkout_path),
    PF_CheckinPath: Some(checkin_path),
};

// ---------------------------------------------------------------- data

/// Segments of `m`: from each vertex to the next, and back to the first
/// when closed.
pub(crate) fn segments(m: &MaskPath) -> usize {
    match m.vertices.len() {
        0 => 0,
        n if m.closed => n,
        n => n - 1,
    }
}

/// Segment `seg`'s Bézier control points.
pub(crate) fn bezier(m: &MaskPath, seg: ae::A_long) -> Option<[[f64; 2]; 4]> {
    let seg = usize::try_from(seg).ok().filter(|s| *s < segments(m))?;
    let a = m.vertices[seg];
    let b = m.vertices[(seg + 1) % m.vertices.len()];
    Some([
        [a[0], a[1]],
        [a[0] + a[4], a[1] + a[5]],
        [b[0] + b[2], b[1] + b[3]],
        [b[0], b[1]],
    ])
}

pub(crate) fn point(p: &[[f64; 2]; 4], t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    [0, 1].map(|k| (0..4).map(|i| w[i] * p[i][k]).sum())
}

fn derivative(p: &[[f64; 2]; 4], t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    let w = [3.0 * u * u, 6.0 * u * t, 3.0 * t * t];
    [0, 1].map(|k| (0..3).map(|i| w[i] * (p[i + 1][k] - p[i][k])).sum())
}

/// A segment's arc length sampled at even steps of its parameter.
struct SegLength {
    seg: ae::A_long,
    /// Length from the segment's start at each step (the first is 0).
    lengths: Vec<f64>,
}

impl SegLength {
    fn new(p: &[[f64; 2]; 4], seg: ae::A_long, frequency: usize) -> SegLength {
        let steps = frequency.max(2);
        let mut lengths = Vec::with_capacity(steps + 1);
        let mut last = point(p, 0.0);
        let mut total = 0.0;
        lengths.push(0.0);
        for i in 1..=steps {
            let q = point(p, i as f64 / steps as f64);
            total += (q[0] - last[0]).hypot(q[1] - last[1]);
            lengths.push(total);
            last = q;
        }
        SegLength { seg, lengths }
    }

    fn total(&self) -> f64 {
        *self.lengths.last().unwrap_or(&0.0)
    }

    /// The parameter at arc length `length` (clamped to the segment).
    fn t_at(&self, length: f64) -> f64 {
        let steps = self.lengths.len() - 1;
        let length = length.clamp(0.0, self.total());
        let i = self
            .lengths
            .partition_point(|l| *l < length)
            .clamp(1, steps);
        let (a, b) = (self.lengths[i - 1], self.lengths[i]);
        let f = if b > a { (length - a) / (b - a) } else { 0.0 };
        (i as f64 - 1.0 + f) / steps as f64
    }
}

/// The plug-in's prepared table for `seg`, or one made now.
///
/// # Safety
/// `prep` is null or points to null or to a table [`prepare_seg_length`] made.
unsafe fn table(prep: *mut ae::PF_PathSegPrepPtr, p: &[[f64; 2]; 4], seg: ae::A_long) -> SegLength {
    // SAFETY: as the caller accepts.
    match unsafe { prep.as_ref() }.and_then(|t| unsafe { t.cast::<SegLength>().as_ref() }) {
        Some(t) if t.seg == seg => SegLength {
            seg,
            lengths: t.lengths.clone(),
        },
        _ => SegLength::new(p, seg, 100),
    }
}

/// PF_PathIsOpen.
unsafe extern "C" fn is_open(
    _: ae::PF_ProgPtr,
    path: ae::PF_PathOutlinePtr,
    open: *mut ae::PF_Boolean,
) -> ae::PF_Err {
    // SAFETY: the plug-in's handle and out value.
    match unsafe { (outline(path), open.as_mut()) } {
        (Some(m), Some(out)) => {
            *out = ae::PF_Boolean::from(!m.closed);
            ok()
        }
        _ => bad(),
    }
}

/// PF_PathNumSegments.
unsafe extern "C" fn num_segments(
    _: ae::PF_ProgPtr,
    path: ae::PF_PathOutlinePtr,
    count: *mut ae::A_long,
) -> ae::PF_Err {
    // SAFETY: the plug-in's handle and out value.
    match unsafe { (outline(path), count.as_mut()) } {
        (Some(m), Some(out)) => {
            *out = segments(m) as ae::A_long;
            ok()
        }
        _ => bad(),
    }
}

/// PF_PathVertexInfo: points 0 to the segment count; a closed path's last
/// is its first. AE says where the ends of the tangents are, not how far from
/// the vertex as in the AEGP Mask Outline suite.
unsafe extern "C" fn vertex_info(
    _: ae::PF_ProgPtr,
    path: ae::PF_PathOutlinePtr,
    which: ae::A_long,
    vertex: *mut ae::PF_PathVertex,
) -> ae::PF_Err {
    // SAFETY: the plug-in's handle and out value.
    let (Some(m), Some(out)) = (unsafe { outline(path) }, unsafe { vertex.as_mut() }) else {
        return bad();
    };
    let n = m.vertices.len();
    match usize::try_from(which)
        .ok()
        .filter(|w| n > 0 && *w <= segments(m))
    {
        Some(w) => {
            let [x, y, in_x, in_y, out_x, out_y] = m.vertices[w % n];
            *out = ae::PF_PathVertex {
                x,
                y,
                tan_in_x: x + in_x,
                tan_in_y: y + in_y,
                tan_out_x: x + out_x,
                tan_out_y: y + out_y,
            };
            ok()
        }
        None => bad(),
    }
}

/// PF_PathPrepareSegLength: a length table sampled `frequency` times.
unsafe extern "C" fn prepare_seg_length(
    _: ae::PF_ProgPtr,
    path: ae::PF_PathOutlinePtr,
    seg: ae::A_long,
    frequency: ae::A_long,
    prep: *mut ae::PF_PathSegPrepPtr,
) -> ae::PF_Err {
    // SAFETY: the plug-in's handle and out value.
    let (Some(m), Some(out)) = (unsafe { outline(path) }, unsafe { prep.as_mut() }) else {
        return bad();
    };
    match bezier(m, seg) {
        Some(p) => {
            let steps = usize::try_from(frequency).unwrap_or(0);
            *out = Box::into_raw(Box::new(SegLength::new(&p, seg, steps))).cast();
            ok()
        }
        None => bad(),
    }
}

/// PF_PathGetSegLength.
unsafe extern "C" fn get_seg_length(
    _: ae::PF_ProgPtr,
    path: ae::PF_PathOutlinePtr,
    seg: ae::A_long,
    prep: *mut ae::PF_PathSegPrepPtr,
    length: *mut ae::PF_FpLong,
) -> ae::PF_Err {
    // SAFETY: the plug-in's handle, table and out value.
    unsafe {
        let (Some(m), Some(out)) = (outline(path), length.as_mut()) else {
            return bad();
        };
        match bezier(m, seg) {
            Some(p) => {
                *out = table(prep, &p, seg).total();
                ok()
            }
            None => bad(),
        }
    }
}

/// The point (and derivative) `length` along segment `seg`.
///
/// # Safety
/// As the suite's functions.
unsafe fn eval(
    path: ae::PF_PathOutlinePtr,
    prep: *mut ae::PF_PathSegPrepPtr,
    seg: ae::A_long,
    length: f64,
) -> Option<([f64; 2], [f64; 2])> {
    // SAFETY: as the caller accepts.
    let m = unsafe { outline(path) }?;
    let p = bezier(m, seg)?;
    // SAFETY: as the caller accepts.
    let t = unsafe { table(prep, &p, seg) }.t_at(length);
    Some((point(&p, t), derivative(&p, t)))
}

/// PF_PathEvalSegLength.
unsafe extern "C" fn eval_seg_length(
    _: ae::PF_ProgPtr,
    path: ae::PF_PathOutlinePtr,
    prep: *mut ae::PF_PathSegPrepPtr,
    seg: ae::A_long,
    length: ae::PF_FpLong,
    x: *mut ae::PF_FpLong,
    y: *mut ae::PF_FpLong,
) -> ae::PF_Err {
    // SAFETY: the plug-in's handle, table and out values.
    unsafe {
        match (eval(path, prep, seg, length), x.as_mut(), y.as_mut()) {
            (Some(([px, py], _)), Some(x), Some(y)) => {
                (*x, *y) = (px, py);
                ok()
            }
            _ => bad(),
        }
    }
}

/// PF_PathEvalSegLengthDeriv1: the point and the curve's derivative there.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn eval_seg_length_deriv1(
    _: ae::PF_ProgPtr,
    path: ae::PF_PathOutlinePtr,
    prep: *mut ae::PF_PathSegPrepPtr,
    seg: ae::A_long,
    length: ae::PF_FpLong,
    x: *mut ae::PF_FpLong,
    y: *mut ae::PF_FpLong,
    dx: *mut ae::PF_FpLong,
    dy: *mut ae::PF_FpLong,
) -> ae::PF_Err {
    // SAFETY: the plug-in's handle, table and out values.
    unsafe {
        match (
            eval(path, prep, seg, length),
            x.as_mut(),
            y.as_mut(),
            dx.as_mut(),
            dy.as_mut(),
        ) {
            (Some(([px, py], [ddx, ddy])), Some(x), Some(y), Some(dx), Some(dy)) => {
                (*x, *y, *dx, *dy) = (px, py, ddx, ddy);
                ok()
            }
            _ => bad(),
        }
    }
}

/// PF_PathCleanupSegLength: frees the table.
unsafe extern "C" fn cleanup_seg_length(
    _: ae::PF_ProgPtr,
    _: ae::PF_PathOutlinePtr,
    _: ae::A_long,
    prep: *mut ae::PF_PathSegPrepPtr,
) -> ae::PF_Err {
    // SAFETY: the plug-in's table pointer, made by `prepare_seg_length`.
    let Some(table) = (unsafe { prep.as_mut() }) else {
        return bad();
    };
    if !table.is_null() {
        // SAFETY: as above; freed once, then cleared.
        drop(unsafe { Box::from_raw(table.cast::<SegLength>()) });
        *table = std::ptr::null_mut();
    }
    ok()
}

/// PF_PathIsInverted.
unsafe extern "C" fn is_inverted(
    effect_ref: ae::PF_ProgPtr,
    id: ae::PF_PathID,
    inverted: *mut ae::PF_Boolean,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call and out value.
    match unsafe { (mask(effect_ref, id), inverted.as_mut()) } {
        (Some(m), Some(out)) => {
            *out = ae::PF_Boolean::from(m.inverted);
            ok()
        }
        _ => bad(),
    }
}

/// PF_PathGetMaskMode.
unsafe extern "C" fn mask_mode(
    effect_ref: ae::PF_ProgPtr,
    id: ae::PF_PathID,
    mode: *mut ae::PF_MaskMode,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call and out value.
    match unsafe { (mask(effect_ref, id), mode.as_mut()) } {
        (Some(m), Some(out)) => {
            *out = ae::PF_MaskMode::from(m.mode);
            ok()
        }
        _ => bad(),
    }
}

/// PF_PathGetName: at most PF_MAX_PATH_NAME_LEN bytes of the system's text, and a NUL.
unsafe extern "C" fn path_name(
    effect_ref: ae::PF_ProgPtr,
    id: ae::PF_PathID,
    name: *mut ae::A_char,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call.
    let Some(m) = (unsafe { mask(effect_ref, id) }) else {
        return bad();
    };
    if name.is_null() {
        return bad();
    }
    let room = ae::PF_MAX_PATH_NAME_LEN as usize + 1;
    let bytes = crate::host::platform_text_in(&m.name, room);
    // SAFETY: the plug-in's buffer holds PF_MAX_PATH_NAME_LEN + 1 bytes.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), name.cast(), bytes.len()) };
    ok()
}

pub(crate) static PATH_DATA_SUITE: ae::PF_PathDataSuite1 = ae::PF_PathDataSuite1 {
    PF_PathIsOpen: Some(is_open),
    PF_PathNumSegments: Some(num_segments),
    PF_PathVertexInfo: Some(vertex_info),
    PF_PathPrepareSegLength: Some(prepare_seg_length),
    PF_PathGetSegLength: Some(get_seg_length),
    PF_PathEvalSegLength: Some(eval_seg_length),
    PF_PathEvalSegLengthDeriv1: Some(eval_seg_length_deriv1),
    PF_PathCleanupSegLength: Some(cleanup_seg_length),
    PF_PathIsInverted: Some(is_inverted),
    PF_PathGetMaskMode: Some(mask_mode),
    PF_PathGetName: Some(path_name),
};

// ---------------------------------------------------------------- batch sampling

/// begin_sampling / end_sampling: nothing to set up.
unsafe extern "C" fn sampling_bracket(
    _: ae::PF_ProgPtr,
    _: ae::PF_Quality,
    _: ae::PF_ModeFlags,
    _: *mut ae::PF_SampPB,
) -> ae::PF_Err {
    ok()
}

/// get_batch_func / get_batch_func16: AE hands out its own sampler, whose
/// signature the SDK does not publish; plug-ins without it sample through
/// the Sampling suites.
unsafe fn no_batch_sampler(
    effect_ref: ae::PF_ProgPtr,
    batch: *mut *mut std::ffi::c_void,
) -> ae::PF_Err {
    // SAFETY: the plug-in's out value.
    if let Some(out) = unsafe { batch.as_mut() } {
        *out = std::ptr::null_mut();
    }
    if effect_ref.is_null() {
        return bad();
    }
    // SAFETY: the running command's call.
    unsafe {
        unsupported(
            call(effect_ref),
            "AE's batch sampler (its form is not public)",
        )
    }
}

unsafe extern "C" fn batch_func(
    effect_ref: ae::PF_ProgPtr,
    _: ae::PF_Quality,
    _: ae::PF_ModeFlags,
    _: *const ae::PF_SampPB,
    batch: *mut ae::PF_BatchSampleFunc,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call and out value.
    unsafe { no_batch_sampler(effect_ref, batch) }
}

unsafe extern "C" fn batch_func16(
    effect_ref: ae::PF_ProgPtr,
    _: ae::PF_Quality,
    _: ae::PF_ModeFlags,
    _: *const ae::PF_SampPB,
    batch: *mut ae::PF_BatchSample16Func,
) -> ae::PF_Err {
    // SAFETY: the plug-in's call and out value.
    unsafe { no_batch_sampler(effect_ref, batch) }
}

pub(crate) static BATCH_SAMPLING_SUITE: ae::PF_BatchSamplingSuite1 = ae::PF_BatchSamplingSuite1 {
    begin_sampling: Some(sampling_bracket),
    end_sampling: Some(sampling_bracket),
    get_batch_func: Some(batch_func),
    get_batch_func16: Some(batch_func16),
};

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed square path with one curved side: segments, vertices
    /// (the last is the first), and lengths along the straight side.
    #[test]
    fn path_data_walks_a_mask() {
        let m = MaskPath {
            id: 3,
            name: "Mask 1".into(),
            closed: true,
            inverted: false,
            mode: ae::PF_MaskMode_ADD as u8,
            vertices: vec![
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0, 0.0, 5.0, 0.0],
                [10.0, 10.0, 5.0, 0.0, 0.0, 0.0],
                [0.0, 10.0, 0.0, 0.0, 0.0, 0.0],
            ],
            opacity: 100.0,
            feather: [0.0; 2],
            expansion: 0.0,
            linear_falloff: false,
            feathers: Vec::new(),
        };
        let path: ae::PF_PathOutlinePtr = std::ptr::from_ref(&m).cast_mut().cast();
        let fx = std::ptr::null_mut();
        // SAFETY: the handle points to `m`; out values are locals.
        unsafe {
            let (mut open, mut count) = (1, 0);
            assert_eq!(is_open(fx, path, &mut open), ok());
            assert_eq!(num_segments(fx, path, &mut count), ok());
            assert_eq!((open, count), (0, 4));
            let mut v: ae::PF_PathVertex = std::mem::zeroed();
            assert_eq!(vertex_info(fx, path, 4, &mut v), ok());
            assert_eq!((v.x, v.y), (0.0, 0.0));
            // Tangents end where they are in the layer.
            assert_eq!(vertex_info(fx, path, 1, &mut v), ok());
            assert_eq!((v.tan_in_x, v.tan_in_y), (10.0, 0.0));
            assert_eq!((v.tan_out_x, v.tan_out_y), (15.0, 0.0));
            assert_eq!(vertex_info(fx, path, 5, &mut v), bad());
            let mut prep: ae::PF_PathSegPrepPtr = std::ptr::null_mut();
            assert_eq!(prepare_seg_length(fx, path, 0, 50, &mut prep), ok());
            let mut length = 0.0;
            assert_eq!(get_seg_length(fx, path, 0, &mut prep, &mut length), ok());
            assert!((length - 10.0).abs() < 1e-9, "{length}");
            let (mut x, mut y, mut dx, mut dy) = (0.0, 0.0, 0.0, 0.0);
            let err = eval_seg_length_deriv1(
                fx, path, &mut prep, 0, 2.5, &mut x, &mut y, &mut dx, &mut dy,
            );
            assert_eq!(err, ok());
            assert!(
                (x - 2.5).abs() < 1e-2 && y == 0.0 && dx > 0.0 && dy == 0.0,
                "{x}"
            );
            assert_eq!(cleanup_seg_length(fx, path, 0, &mut prep), ok());
            assert!(prep.is_null());
            // The curved side bulges: longer than its chord.
            get_seg_length(fx, path, 1, std::ptr::null_mut(), &mut length);
            assert!(length > 10.0, "{length}");
        }
    }
}
