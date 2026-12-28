//! The effect's camera while a frame renders (PF Interface suite's
//! GetEffectCamera / GetEffectCameraMatrix) and the AEGP Camera suite: the
//! comp's active camera as AE picks it (the top camera layer that is on and
//! active), or AE's default camera without one.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::{
    CompInfo, DefaultCamera, IDENTITY, LayerDetail, LayerFacts, LayerInfo, LayerKind, LayerStream,
};

use super::{STUB_SLOTS, Stub, bad, by_name, call, fresh, ok};
use crate::host::{CompSlot, FrameCall, When, unsupported};

/// The aperture of AE's default camera, in pixels whatever the comp's size.
const DEFAULT_APERTURE: f64 = 25.309_336_332_958_4;

/// AE's own default camera for the size of comp `c`: a 50 mm lens on 36 mm film, in front of the
/// comp's middle. That is what an effect on a 2D layer is told, and what the Camera suite says,
/// whatever default camera the comp keeps (AE 26.2.1).
fn own_default(c: &CompInfo) -> DefaultCamera {
    let zoom = f64::from(c.width) * c.pixel_aspect * 50.0 / 36.0;
    let [x, y] = [c.width, c.height].map(|n| f64::from(n) / 2.0);
    let mut to_world = IDENTITY;
    to_world[3] = [x, y, -zoom, 1.0];
    DefaultCamera {
        to_world,
        zoom,
        point_of_interest: [x, y, 0.0],
        two_node: true,
        depth_of_field: false,
        focus_distance: zoom,
        aperture: DEFAULT_APERTURE,
        blur_level: 100.0,
    }
}

/// The default camera of comp `c`, which its 3D layers and the effects on them are seen through.
fn default_of(c: &CompInfo) -> DefaultCamera {
    c.default_camera.unwrap_or_else(|| own_default(c))
}

/// The comp's active camera layer at comp second `t` (`None`: the frame's).
fn active_camera(frame: &FrameCall, t: Option<f64>) -> Option<&CompSlot> {
    frame.comp.iter().find(|s| {
        let on = s.facts.as_ref().is_some_and(|f| f.enabled);
        s.when.layer.kind == LayerKind::Camera && on && super::layers::shows(frame, s, t)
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

/// The camera layer AE (26.2.1) gives an effect on a 3D layer of a comp without a
/// camera: a hidden one with an id of its own, where the default camera is.
fn default_camera(frame: &FrameCall) -> CompSlot {
    let comp = frame_comp(frame);
    let camera = default_of(&comp);
    let ids = frame.comp.iter().map(|s| s.when.layer.id);
    let id = ids.chain([frame.when.layer.id]).max().unwrap_or(0) + 1;
    let one = |v: f64| [v, 0.0, 0.0, 0.0];
    let point = |[x, y, z]: [f64; 3]| [x, y, z, 0.0];
    let [x, y, z, _] = camera.to_world[3];
    let streams = [
        // What it looks at.
        (
            ae::AEGP_LayerStream_ANCHORPOINT,
            point(camera.point_of_interest),
        ),
        (ae::AEGP_LayerStream_POSITION, point([x, y, z])),
        (ae::AEGP_LayerStream_SCALE, [100.0, 100.0, 100.0, 0.0]),
        (ae::AEGP_LayerStream_ROTATION, one(0.0)),
        (ae::AEGP_LayerStream_OPACITY, one(100.0)),
        (ae::AEGP_LayerStream_ROTATE_X, one(0.0)),
        (ae::AEGP_LayerStream_ROTATE_Y, one(0.0)),
        (ae::AEGP_LayerStream_ORIENTATION, one(0.0)),
        (ae::AEGP_LayerStream_ZOOM, one(camera.zoom)),
        (
            ae::AEGP_LayerStream_DEPTH_OF_FIELD,
            one(f64::from(u8::from(camera.depth_of_field))),
        ),
        (
            ae::AEGP_LayerStream_FOCUS_DISTANCE,
            one(camera.focus_distance),
        ),
        (ae::AEGP_LayerStream_APERTURE, one(camera.aperture)),
        (ae::AEGP_LayerStream_BLUR_LEVEL, one(camera.blur_level)),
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
                to_world: Some(camera.to_world),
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
            auto_orient: match camera.two_node {
                true => "towards_point_of_interest".into(),
                false => "off".into(),
            },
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
    let (call, t, out) = unsafe { (call(effect_ref), comp_time.as_ref(), fresh(camera)) };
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
        found => {
            frame.tells_of_now();
            found
        }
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
            (fresh(matrix), fresh(distance), fresh(width), fresh(height)),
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
    if id.is_some() {
        frame.tells_of_now();
    }
    let then = at.zip(id);
    let then = then.and_then(|(t, id)| super::places::matrix_at(frame, id, t));
    let mut wants_keys = false;
    match id.and_then(|id| frame.slot(id)) {
        Some(slot) => {
            let zoom = super::places::ZOOM;
            let now = slot.streams.iter().find(|s| s.which == zoom);
            let mut then_zoom = at.and_then(|t| super::places::stream_at(slot, zoom, t));
            // (What an expression gives comes with the keyframes.)
            let expression = now.and_then(|s| s.expression.as_ref());
            let untold = expression.is_some_and(|e| e.value.is_none());
            let now = now.map(|s| {
                s.expression
                    .as_ref()
                    .and_then(|e| e.value)
                    .unwrap_or(s.value)
            });
            let (world, id) = (slot.when.layer.to_world, slot.when.layer.id);
            wants_keys = slot.keys.is_none() && (untold || at.is_some() && then_zoom.is_none());
            if let (Some(t), None, false) = (at, then_zoom, wants_keys) {
                let then = frame.then_at(t, "a camera's zoom with an expression");
                then_zoom = then.and_then(|m| {
                    let streams = &m.slot(id)?.streams;
                    let stream = streams.iter().find(|s| s.which == zoom)?;
                    stream
                        .expression
                        .as_ref()
                        .map_or(Some(stream.value), |e| e.value)
                });
            }
            let zoom = then_zoom.or(now).map(|v| v[0]);
            let (Some(world), Some(zoom)) = (world, zoom) else {
                return unsupported(call, "the camera's placement ahead of time");
            };
            m.mat = then.unwrap_or(world);
            *d = zoom;
        }
        None => {
            let camera = match frame.when.layer.three_d {
                true => default_of(&comp),
                false => own_default(&comp),
            };
            m.mat = camera.to_world;
            *d = camera.zoom;
        }
    }
    // Its pixels are square, the comp's may not be (AE 26.2.1).
    if id.is_some() || frame.when.layer.three_d {
        m.mat[0] = m.mat[0].map(|v| v / comp.pixel_aspect);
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
    match unsafe { (layer.cast::<When>().as_ref(), fresh(ty)) } {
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
    let (when, units, size) = unsafe { (layer.cast::<When>().as_ref(), fresh(units), fresh(size)) };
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
    match unsafe { (super::comp::info(comp), fresh(distance)) } {
        (Some(c), Some(out)) => {
            *out = own_default(&c).zoom;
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

    /// A comp that keeps a default camera of its own, as AE 26.2.1 tells effects of it: on a 3D
    /// layer that one, on a 2D layer AE's own for the comp's size.
    #[test]
    fn the_default_camera_the_comp_keeps() {
        let turned = [
            [0.5858 * 1.5, 0.4258 * 1.5, 0.2157 * 1.5, 0.0],
            [-0.2738, 0.9048, -0.1129, 0.0],
            [-0.1622, 0.0106, 0.9699, 0.0],
            [700.0, 200.0, -1100.0, 1.0],
        ];
        let kept = DefaultCamera {
            to_world: turned,
            zoom: 900.0,
            point_of_interest: [450.0, 420.0, 50.0],
            two_node: true,
            depth_of_field: false,
            focus_distance: 900.0,
            aperture: DEFAULT_APERTURE,
            blur_level: 100.0,
        };
        for three_d in [false, true] {
            let mut pixels = [0u8; 64];
            let mut input = World {
                width: 4,
                height: 4,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels: &mut pixels,
            };
            let mut when = when();
            when.layer.three_d = three_d;
            let info = CompInfo {
                width: 1000,
                height: 800,
                pixel_aspect: 1.5,
                default_camera: Some(kept),
                ..super::super::comp::alone(&when)
            };
            Call::running_frame(when, &mut input, &mut [], &comp(false), true, |call| {
                call.frame.as_mut().unwrap().comp_info = Some(info);
                let effect_ref: ae::PF_ProgPtr = std::ptr::from_mut(call).cast();
                let t = ae::A_Time {
                    value: 15,
                    scale: 30,
                };
                // SAFETY: the running frame's call; out values are locals.
                unsafe {
                    let mut m: ae::A_Matrix4 = std::mem::zeroed();
                    let (mut d, mut w, mut h) = (0.0, 0, 0);
                    let err = effect_camera_matrix(effect_ref, &t, &mut m, &mut d, &mut w, &mut h);
                    assert_eq!((err, w, h), (ok(), 1000, 800));
                    let near = |got: [f64; 4], want: [f64; 4]| {
                        let mut both = got.iter().zip(want);
                        assert!(both.all(|(a, b)| (a - b).abs() < 1e-3), "{got:?} {want:?}");
                    };
                    let (row, place, zoom) = match three_d {
                        true => ([0.5858, 0.4258, 0.2157, 0.0], turned[3], 900.0),
                        false => (IDENTITY[0], [500.0, 400.0, -2083.3333, 1.0], 2083.3333),
                    };
                    near(m.mat[0], row);
                    near(m.mat[3], place);
                    assert!((d - zoom).abs() < 1e-3);
                    let mut camera = std::ptr::null_mut();
                    assert_eq!(effect_camera(effect_ref, &t, &mut camera), ok());
                    assert_eq!(camera.is_null(), !three_d);
                }
                if three_d {
                    let slot = call.frame.as_ref().unwrap().slot(6).unwrap();
                    let of = |n: i32| slot.streams.iter().find(|s| s.which == n).unwrap().value;
                    assert_eq!(of(0), [450.0, 420.0, 50.0, 0.0]);
                    assert_eq!(of(1), [700.0, 200.0, -1100.0, 0.0]);
                    assert_eq!(of(11)[0], 900.0);
                }
            });
        }
    }
}
