//! The effect's camera while a frame renders (PF Interface suite's
//! GetEffectCamera / GetEffectCameraMatrix) and the AEGP Camera suite: the
//! comp's active camera as AE picks it (the top camera layer that is on and
//! active), or AE's default camera without one.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::{CompInfo, LayerKind};

use super::{STUB_SLOTS, Stub, bad, by_name, call, ok};
use crate::host::{FrameCall, When, unsupported};

/// The zoom of AE's default comp camera (a 50 mm lens on 36 mm film).
fn default_zoom(c: &CompInfo) -> f64 {
    f64::from(c.width) * c.pixel_aspect * 50.0 / 36.0
}

/// The id of the comp's active camera layer.
fn active_camera(frame: &FrameCall) -> Option<u32> {
    frame
        .comp
        .iter()
        .find(|s| {
            s.when.layer.kind == LayerKind::Camera
                && s.facts.as_ref().is_some_and(|f| f.enabled && f.active)
        })
        .map(|s| s.when.layer.id)
}

/// The comp the frame is of.
fn frame_comp(frame: &FrameCall) -> CompInfo {
    frame
        .comp_info
        .clone()
        .unwrap_or_else(|| super::comp::alone(&frame.when))
}

/// Whether `t` is the frame's comp time (BAE sends the comp at that time
/// only).
fn at_frame(when: &When, t: &ae::A_Time) -> bool {
    super::is_now(when, ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode, t)
}

/// The camera at another time than the frame's is the frame's.
fn note_other_time(frame: &FrameCall) {
    if active_camera(frame).is_some_and(|id| super::may_move(frame, id)) {
        crate::gaps::as_now("a moving camera");
    }
}

/// AEGP_GetEffectCamera: the comp's active camera layer, null for AE's
/// default camera.
pub(super) unsafe extern "C" fn effect_camera(
    effect_ref: ae::PF_ProgPtr,
    comp_time: *const ae::A_Time,
    camera: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: `effect_ref` is this command's `Call`; the time and out value
    // are the plug-in's.
    let (call, t, out) = unsafe { (call(effect_ref), comp_time.as_ref(), camera.as_mut()) };
    let (Some(t), Some(out)) = (t, out) else {
        return bad();
    };
    let Some(frame) = call.frame.as_mut() else {
        return unsupported(call, "the camera outside a frame");
    };
    if !at_frame(&frame.when, t) {
        note_other_time(frame);
    }
    *out = match active_camera(frame) {
        Some(id) => frame.layer_handle(id).unwrap_or(std::ptr::null_mut()),
        None => std::ptr::null_mut(),
    };
    ok()
}

/// AEGP_GetEffectCameraMatrix: the active camera's matrix (AE's layout:
/// row vectors, translation last), its zoom and the comp's size.
pub(super) unsafe extern "C" fn effect_camera_matrix(
    effect_ref: ae::PF_ProgPtr,
    comp_time: *const ae::A_Time,
    matrix: *mut ae::A_Matrix4,
    distance: *mut ae::A_FpLong,
    width: *mut ae::A_short,
    height: *mut ae::A_short,
) -> ae::A_Err {
    // SAFETY: as in `effect_camera`; every out value is the plug-in's.
    let (call, t, outs) = unsafe {
        (
            call(effect_ref),
            comp_time.as_ref(),
            (
                matrix.as_mut(),
                distance.as_mut(),
                width.as_mut(),
                height.as_mut(),
            ),
        )
    };
    let (Some(t), (Some(m), Some(d), Some(w), Some(h))) = (t, outs) else {
        return bad();
    };
    let Some(frame) = call.frame.as_ref() else {
        return unsupported(call, "the camera outside a frame");
    };
    if !at_frame(&frame.when, t) {
        note_other_time(frame);
    }
    let comp = frame_comp(frame);
    let layer =
        active_camera(frame).and_then(|id| frame.comp.iter().find(|s| s.when.layer.id == id));
    match layer {
        Some(slot) => {
            let zoom = slot
                .streams
                .iter()
                .find(|s| s.which == ae::AEGP_LayerStream_ZOOM as i32)
                .map(|s| s.value[0]);
            let (Some(world), Some(zoom)) = (slot.when.layer.to_world, zoom) else {
                return unsupported(call, "the camera's placement ahead of time");
            };
            m.mat = world;
            *d = zoom;
        }
        None => {
            let zoom = default_zoom(&comp);
            let mut mat = [[0.0; 4]; 4];
            for (i, row) in mat.iter_mut().enumerate() {
                row[i] = 1.0;
            }
            mat[3] = [
                f64::from(comp.width) / 2.0,
                f64::from(comp.height) / 2.0,
                -zoom,
                1.0,
            ];
            m.mat = mat;
            *d = zoom;
        }
    }
    (*w, *h) = (comp.width as ae::A_short, comp.height as ae::A_short);
    ok()
}

/// AEGP_GetCameraType: camera layers are perspective cameras.
unsafe extern "C" fn camera_type(
    layer: ae::AEGP_LayerH,
    ty: *mut ae::AEGP_CameraType,
) -> ae::A_Err {
    // SAFETY: layer handles are `When`s first; `ty` is the plug-in's.
    match unsafe { (layer.cast::<When>().as_ref(), ty.as_mut()) } {
        (Some(when), Some(out)) => {
            *out = if when.layer.kind == LayerKind::Camera {
                ae::AEGP_CameraType_PERSPECTIVE
            } else {
                ae::AEGP_CameraType_NONE
            } as ae::AEGP_CameraType;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetDefaultCameraDistanceToImagePlane: the default camera's zoom.
unsafe extern "C" fn default_distance(
    comp: ae::AEGP_CompH,
    distance: *mut ae::A_FpLong,
) -> ae::A_Err {
    // SAFETY: the plug-in's comp handle and out value.
    match unsafe { (super::comp::info(comp), distance.as_mut()) } {
        (Some(c), Some(out)) => {
            *out = default_zoom(&c);
            ok()
        }
        _ => bad(),
    }
}

fn implemented() -> Vec<(&'static str, Stub)> {
    vec![
        (
            "AEGP_GetCameraType",
            slot!(
                camera_type,
                unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::AEGP_CameraType) -> ae::A_Err
            ),
        ),
        (
            "AEGP_GetDefaultCameraDistanceToImagePlane",
            slot!(
                default_distance,
                unsafe extern "C" fn(ae::AEGP_CompH, *mut ae::A_FpLong) -> ae::A_Err
            ),
        ),
    ]
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`: each slot by its function's name in that
/// version (from the SDK's struct; `None` for a version AE never had).
pub(super) fn suite(version: i32) -> Option<*const std::ffi::c_void> {
    by_name(ae::kAEGPCameraSuite, version, &implemented(), &TABLES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Call, World};
    use bae_aex_host::ipc::{
        CompLayer, Depth, FrameTime, IDENTITY, LayerFacts, LayerInfo, LayerStream,
    };

    fn when() -> When {
        When {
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
                adjustment: true,
                three_d: true,
                solid: false,
                bounds: [0.0, 0.0, 320.0, 180.0],
                comp_background: [0.0; 3],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
            asked: None,
        }
    }

    /// A camera layer 5 (on or off) at (160, 90, -500) with zoom 500 above
    /// the effect's layer 1.
    fn comp(camera_on: bool) -> [CompLayer; 2] {
        let mut placed = IDENTITY;
        placed[3] = [160.0, 90.0, -500.0, 1.0];
        let layer = |id, kind, to_world, enabled, streams| CompLayer {
            id,
            start: 0.0,
            in_point: 0.0,
            out_point: 10.0,
            stretch: 1.0,
            adjustment: false,
            three_d: true,
            kind,
            to_world: Some(to_world),
            effects: Vec::new(),
            streams,
            facts: Some(LayerFacts {
                enabled,
                active: true,
                ..LayerFacts::default()
            }),
            tree: None,
            text_outlines: Vec::new(),
            nested: None,
        };
        let zoom = LayerStream {
            which: ae::AEGP_LayerStream_ZOOM as i32,
            value: [500.0, 0.0, 0.0, 0.0],
            animated: false,
        };
        [
            layer(5, LayerKind::Camera, placed, camera_on, vec![zoom]),
            layer(1, LayerKind::Av, IDENTITY, true, Vec::new()),
        ]
    }

    /// The effect sees the comp's camera layer, or AE's default camera
    /// (50 mm on 36 mm film) when it is off.
    #[test]
    fn the_effect_sees_the_active_camera() {
        // The frame's comp time, and another: the same camera.
        for (camera_on, value) in [(true, 15), (false, 15), (true, 40), (false, 40)] {
            let mut pixels = [0u8; 64];
            let mut input = World {
                width: 4,
                height: 4,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels: &mut pixels,
            };
            let layers = comp(camera_on);
            Call::running_frame(when(), &mut input, &mut [], &layers, true, |call| {
                let camera_handle = call.frame.as_mut().unwrap().layer_handle(5).unwrap();
                let effect_ref: ae::PF_ProgPtr = std::ptr::from_mut(call).cast();
                let t = ae::A_Time { value, scale: 30 };
                // SAFETY: the running frame's call; out values are locals.
                unsafe {
                    let mut camera = std::ptr::null_mut();
                    assert_eq!(effect_camera(effect_ref, &t, &mut camera), ok());
                    let want = if camera_on {
                        camera_handle
                    } else {
                        std::ptr::null_mut()
                    };
                    assert_eq!(camera, want);
                    let mut m: ae::A_Matrix4 = std::mem::zeroed();
                    let (mut d, mut w, mut h) = (0.0, 0, 0);
                    let err = effect_camera_matrix(effect_ref, &t, &mut m, &mut d, &mut w, &mut h);
                    assert_eq!(err, ok());
                    assert_eq!((w, h), (320, 180));
                    if camera_on {
                        assert_eq!(m.mat[3], [160.0, 90.0, -500.0, 1.0]);
                        assert_eq!(d, 500.0);
                    } else {
                        let zoom = 320.0 * 50.0 / 36.0;
                        assert_eq!(m.mat[3], [160.0, 90.0, -zoom, 1.0]);
                        assert_eq!(d, zoom);
                    }
                }
            });
        }
    }
}
