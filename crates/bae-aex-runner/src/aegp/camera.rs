//! The effect's camera while a frame renders (PF Interface suite's
//! GetEffectCamera / GetEffectCameraMatrix) and the AEGP Camera suite: the
//! comp's active camera as AE picks it (the top camera layer that is on and
//! active), or AE's default camera without one.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::{CompInfo, LayerDetail, LayerFacts, LayerInfo, LayerKind, LayerStream};

use super::{STUB_SLOTS, Stub, bad, by_name, call, ok};
use crate::host::{CompSlot, FrameCall, When, unsupported};

/// The aperture of AE's default camera, in pixels whatever the comp's size.
const DEFAULT_APERTURE: f64 = 25.309_336_332_958_4;

/// The zoom of AE's default comp camera (a 50 mm lens on 36 mm film).
fn default_zoom(c: &CompInfo) -> f64 {
    f64::from(c.width) * c.pixel_aspect * 50.0 / 36.0
}

/// The comp's active camera layer at comp second `t` (`None`: the frame's).
fn active_camera(frame: &FrameCall, t: Option<f64>) -> Option<&CompSlot> {
    let solo = |s: &CompSlot| s.facts.as_ref().is_some_and(|f| f.solo);
    let solos = frame.comp.iter().any(solo);
    frame.comp.iter().find(|s| {
        let l = &s.when.layer;
        let there = |active: bool| match t {
            Some(t) => (l.in_point..l.out_point).contains(&t) && (!solos || solo(s)),
            None => active,
        };
        let facts = s.facts.as_ref();
        l.kind == LayerKind::Camera && facts.is_some_and(|f| f.enabled && there(f.active))
    })
}

/// Which layers are cameras, and on, BAE says with what else it says of layers: when it
/// did not, the frame is drawn again with that.
fn know_cameras(frame: &mut FrameCall) {
    if frame.comp.iter().any(|s| s.facts.is_none()) {
        frame.want_layers(LayerDetail::Facts);
    }
}

/// The comp the frame is of.
fn frame_comp(frame: &FrameCall) -> CompInfo {
    frame
        .comp_info
        .clone()
        .unwrap_or_else(|| super::comp::alone(&frame.when))
}

/// The comp second `t` is; `None`: the frame's.
fn other_time(when: &When, t: &ae::A_Time) -> Option<f64> {
    let comp = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
    (!super::is_now(when, comp, t)).then(|| f64::from(t.value) / f64::from(t.scale.max(1)))
}

/// Where AE's default camera is: in front of the comp's middle, `zoom` away.
fn default_place(comp: &CompInfo, zoom: f64) -> [[f64; 4]; 4] {
    let mut mat = [[0.0; 4]; 4];
    for (i, row) in mat.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    let [x, y] = [comp.width, comp.height].map(|n| f64::from(n) / 2.0);
    mat[3] = [x, y, -zoom, 1.0];
    mat
}

/// The camera layer AE (26.2.1) gives an effect on a 3D layer of a comp without a
/// camera: a hidden one with an id of its own, where the default camera is.
fn default_camera(frame: &FrameCall) -> CompSlot {
    let comp = frame_comp(frame);
    let zoom = default_zoom(&comp);
    let ids = frame.comp.iter().map(|s| s.when.layer.id);
    let id = ids.chain([frame.when.layer.id]).max().unwrap_or(0) + 1;
    let [x, y] = [comp.width, comp.height].map(|n| f64::from(n) / 2.0);
    let one = |v: f64| [v, 0.0, 0.0, 0.0];
    let streams = [
        // What it looks at.
        (ae::AEGP_LayerStream_ANCHORPOINT, [x, y, 0.0, 0.0]),
        (ae::AEGP_LayerStream_POSITION, [x, y, -zoom, 0.0]),
        (ae::AEGP_LayerStream_SCALE, [100.0, 100.0, 100.0, 0.0]),
        (ae::AEGP_LayerStream_ROTATION, one(0.0)),
        (ae::AEGP_LayerStream_OPACITY, one(100.0)),
        (ae::AEGP_LayerStream_ROTATE_X, one(0.0)),
        (ae::AEGP_LayerStream_ROTATE_Y, one(0.0)),
        (ae::AEGP_LayerStream_ORIENTATION, one(0.0)),
        (ae::AEGP_LayerStream_ZOOM, one(zoom)),
        (ae::AEGP_LayerStream_DEPTH_OF_FIELD, one(0.0)),
        (ae::AEGP_LayerStream_FOCUS_DISTANCE, one(zoom)),
        (ae::AEGP_LayerStream_APERTURE, one(DEFAULT_APERTURE)),
        (ae::AEGP_LayerStream_BLUR_LEVEL, one(100.0)),
        (ae::AEGP_LayerStream_IRIS_SHAPE, one(1.0)),
        (ae::AEGP_LayerStream_IRIS_ROTATION, one(0.0)),
        (ae::AEGP_LayerStream_IRIS_ROUNDNESS, one(0.0)),
        (ae::AEGP_LayerStream_IRIS_ASPECT_RATIO, one(1.0)),
        (ae::AEGP_LayerStream_IRIS_DIFFRACTION_FRINGE, one(0.0)),
        (ae::AEGP_LayerStream_IRIS_HIGHLIGHT_GAIN, one(0.0)),
        (ae::AEGP_LayerStream_IRIS_HIGHLIGHT_THRESHOLD, one(1.0)),
        (ae::AEGP_LayerStream_IRIS_HIGHLIGHT_SATURATION, one(0.0)),
    ];
    CompSlot {
        when: When {
            layer: LayerInfo {
                start: 0.0,
                in_point: 0.0,
                out_point: comp.duration,
                stretch: 1.0,
                duration: comp.duration,
                adjustment: false,
                three_d: true,
                bounds: [f64::NAN; 4],
                to_world: Some(default_place(&comp, zoom)),
                kind: LayerKind::Camera,
                id,
                ..frame.when.layer
            },
            ..frame.when
        },
        effects: Vec::new(),
        streams: (streams.into_iter())
            .map(|(which, value)| LayerStream {
                which: which as i32,
                value,
                animated: false,
                expression: None,
            })
            .collect(),
        // (It does not move.)
        keys: Some(Default::default()),
        facts: Some(LayerFacts {
            enabled: true,
            active: true,
            auto_orient: "towards_point_of_interest".into(),
            frame_blending: "off".into(),
            quality: "best".into(),
            ..LayerFacts::default()
        }),
        tree: crate::host::tree::Tree::untouched(),
        text_outlines: Vec::new(),
        nested: None,
    }
}

/// AEGP_GetEffectCamera: the comp's active camera layer. Without one: AE's
/// default camera for a 3D layer, null for a 2D one.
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
    know_cameras(frame);
    let at = other_time(&frame.when, t);
    let id = match active_camera(frame, at).map(|s| s.when.layer.id) {
        None if frame.when.layer.three_d => {
            if frame.default_camera.is_none() {
                frame.default_camera = Some(Box::new(default_camera(frame)));
            }
            frame.default_camera.as_ref().map(|c| c.when.layer.id)
        }
        found => found,
    };
    let handle = id.and_then(|id| frame.layer_handle(id));
    *out = handle.unwrap_or(std::ptr::null_mut());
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
    let Some(frame) = call.frame.as_mut() else {
        return unsupported(call, "the camera outside a frame");
    };
    know_cameras(frame);
    let at = other_time(&frame.when, t);
    let comp = frame_comp(frame);
    let id = active_camera(frame, at).map(|s| s.when.layer.id);
    let then = at.zip(id);
    let then = then.and_then(|(t, id)| super::places::matrix_at(frame, id, t));
    let mut wants_keys = false;
    match id.and_then(|id| frame.slot(id)) {
        Some(slot) => {
            let zoom = super::places::ZOOM;
            let now = slot.streams.iter().find(|s| s.which == zoom);
            let then_zoom = at.and_then(|t| super::places::stream_at(slot, zoom, t));
            if at.is_some() && then_zoom.is_none() {
                wants_keys = slot.keys.is_none();
                if !wants_keys {
                    crate::gaps::as_now("a camera's zoom with an expression");
                }
            }
            let zoom = then_zoom.or(now.map(|s| s.value)).map(|v| v[0]);
            let (Some(world), Some(zoom)) = (slot.when.layer.to_world, zoom) else {
                return unsupported(call, "the camera's placement ahead of time");
            };
            m.mat = then.unwrap_or(world);
            *d = zoom;
        }
        None => {
            let zoom = default_zoom(&comp);
            m.mat = default_place(&comp, zoom);
            *d = zoom;
        }
    }
    if wants_keys {
        // The frame is drawn again with the keyframes.
        frame.want_layers(LayerDetail::Keys);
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

/// AEGP_GetCameraFilmSize: across, 36 mm in points, whatever the camera (AE 26.2.1).
unsafe extern "C" fn film_size(
    layer: ae::AEGP_LayerH,
    units: *mut ae::AEGP_FilmSizeUnits,
    size: *mut ae::A_FpLong,
) -> ae::A_Err {
    // SAFETY: layer handles are `When`s first; the out values are the plug-in's.
    let (when, units, size) =
        unsafe { (layer.cast::<When>().as_ref(), units.as_mut(), size.as_mut()) };
    match (when, units, size) {
        (Some(when), Some(units), Some(size)) if when.layer.kind == LayerKind::Camera => {
            *units = ae::AEGP_FilmSizeUnits_HORIZONTAL as ae::AEGP_FilmSizeUnits;
            *size = 36.0 / 25.4 * 72.0;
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
            "AEGP_GetCameraFilmSize",
            slot!(
                film_size,
                unsafe extern "C" fn(
                    ae::AEGP_LayerH,
                    *mut ae::AEGP_FilmSizeUnits,
                    *mut ae::A_FpLong,
                ) -> ae::A_Err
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
    use bae_aex_host::ipc::{CompLayer, Depth, FrameTime, IDENTITY};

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
            definitions: Vec::new(),
            keys: None,
        };
        let zoom = LayerStream {
            which: ae::AEGP_LayerStream_ZOOM as i32,
            value: [500.0, 0.0, 0.0, 0.0],
            animated: false,
            expression: None,
        };
        [
            layer(5, LayerKind::Camera, placed, camera_on, vec![zoom]),
            layer(1, LayerKind::Av, IDENTITY, true, Vec::new()),
        ]
    }

    /// AE's hidden camera, as AE 26.2.1 says of it: on, 3D, looking at its point of
    /// interest, with an id of no layer.
    ///
    /// # Safety
    /// In a command.
    unsafe fn is_the_default(camera: ae::AEGP_LayerH) {
        assert!(!camera.is_null());
        // SAFETY: a handle of the frame's.
        let when = unsafe { &*camera.cast::<When>() };
        assert_eq!((when.layer.kind, when.layer.id), (LayerKind::Camera, 6));
        let (id, facts) = super::super::layers::sent(camera).unwrap();
        assert_eq!(id, 6);
        let flags = super::super::layers::flags_of(&facts, when);
        assert_eq!(flags as u32, 0x2801);
        assert_eq!(when.layer.to_world.unwrap()[3][2], -320.0 * 50.0 / 36.0);
        let (mut units, mut size) = (0, 0.0);
        // SAFETY: as above; out values.
        assert_eq!(unsafe { film_size(camera, &mut units, &mut size) }, ok());
        assert_eq!((units as i32, (size * 1e4).round()), (1, 1_020_472.0));
    }

    /// Everything of it that AE 26.2.1 gives a value of, a comp 320 wide.
    fn its_streams(frame: &FrameCall) {
        assert!(frame.is_default_camera(6));
        let streams = &frame.slot(6).unwrap().streams;
        let which: Vec<i32> = streams.iter().map(|s| s.which).collect();
        let camera = (8..=15).chain(32..=39);
        assert_eq!(which, (0..=4).chain(camera).collect::<Vec<_>>());
        let of = |n: i32| streams.iter().find(|s| s.which == n).unwrap().value;
        assert_eq!(of(0), [160.0, 90.0, 0.0, 0.0]);
        assert_eq!(of(2), [100.0, 100.0, 100.0, 0.0]);
        for (n, v) in [(4, 100.0), (11, 444.4444), (13, 444.4444), (14, 25.3093)] {
            assert!((of(n)[0] - v).abs() < 1e-4, "stream {n}");
        }
        assert_eq!([15, 32, 35, 38].map(|n| of(n)[0]), [100.0, 1.0, 1.0, 1.0]);
    }

    /// A 2D layer of a comp without a camera has none.
    #[test]
    fn a_2d_layer_has_no_default_camera() {
        let mut pixels = [0u8; 64];
        let mut input = World {
            width: 4,
            height: 4,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels,
        };
        let mut flat = when();
        flat.layer.three_d = false;
        Call::running_frame(flat, &mut input, &mut [], &comp(false), true, |call| {
            let effect_ref: ae::PF_ProgPtr = std::ptr::from_mut(call).cast();
            let t = ae::A_Time {
                value: 15,
                scale: 30,
            };
            let mut camera = effect_ref.cast();
            // SAFETY: the running frame's call; the out value is a local.
            let err = unsafe { effect_camera(effect_ref, &t, &mut camera) };
            assert_eq!((err, camera.is_null()), (ok(), true));
        });
    }

    /// A plug-in that asks about nothing but the camera is not told that there is none (and
    /// draws as without one) only because BAE did not say what the layers are.
    #[test]
    fn a_camera_bae_did_not_speak_of() {
        let mut layers = comp(true);
        for said in [false, true] {
            if !said {
                layers.iter_mut().for_each(|l| l.facts = None);
            } else {
                layers = comp(true);
            }
            let mut pixels = [0u8; 64];
            let mut input = World {
                width: 4,
                height: 4,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels: &mut pixels,
            };
            Call::running_frame(when(), &mut input, &mut [], &layers, true, |call| {
                let effect_ref: ae::PF_ProgPtr = std::ptr::from_mut(call).cast();
                let t = ae::A_Time {
                    value: 15,
                    scale: 30,
                };
                let mut camera = std::ptr::null_mut();
                // SAFETY: the running frame's call; the out value is a local.
                assert_eq!(unsafe { effect_camera(effect_ref, &t, &mut camera) }, ok());
                let wanted = call.frame.as_ref().unwrap().layers_wanted;
                assert_eq!(wanted, (!said).then_some(LayerDetail::Facts));
            });
        }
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
                    if camera_on {
                        assert_eq!(camera, camera_handle);
                    } else {
                        is_the_default(camera);
                        let mut again = std::ptr::null_mut();
                        assert_eq!(effect_camera(effect_ref, &t, &mut again), ok());
                        assert_eq!(again, camera);
                        its_streams(call.frame.as_ref().unwrap());
                    }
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
