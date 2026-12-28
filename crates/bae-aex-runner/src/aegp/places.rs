//! Where a layer is at another time than the frame's: worked out from the keyframes BAE
//! sent of its transform and its parents', as BAE works out the frame's.

use after_effects_sys as ae;
use bae_aex_host::ipc::{LayerDetail, LayerKind};
use bae_anim::glam::{DMat4, DVec3};
use bae_anim::{AutoOrientRotation, Transform, look_along};

use crate::host::{CompSlot, FrameCall};

const ANCHOR: i32 = ae::AEGP_LayerStream_ANCHORPOINT as i32;
const POSITION: i32 = ae::AEGP_LayerStream_POSITION as i32;
const SCALE: i32 = ae::AEGP_LayerStream_SCALE as i32;
const ROTATION: i32 = ae::AEGP_LayerStream_ROTATION as i32;
const ROTATE_X: i32 = ae::AEGP_LayerStream_ROTATE_X as i32;
const ROTATE_Y: i32 = ae::AEGP_LayerStream_ROTATE_Y as i32;
pub(super) const ZOOM: i32 = ae::AEGP_LayerStream_ZOOM as i32;
const ORIENTATION: i32 = ae::AEGP_LayerStream_ORIENTATION as i32;

/// Layer `id`'s matrix in its comp at comp second `t`. `None`: the frame's is all there
/// is, and [`crate::gaps`] or BAE has been told why.
pub(super) fn matrix_at(frame: &mut FrameCall, id: u32, t: f64) -> Option<[[f64; 4]; 4]> {
    if !super::may_move(frame, id) {
        return None;
    }
    let layers = frame
        .nested_around(id)
        .map_or(&frame.comp[..], |n| &n.layers);
    if let Some(found) = place(layers, id, t) {
        return Some(found);
    }
    const WHAT: &str = "a moving layer's transform";
    if layers.iter().any(|l| l.keys.is_none()) {
        // The frame is drawn again with the keyframes.
        frame.want_layers(LayerDetail::Keys);
    } else if frame.nested_around(id).is_none() {
        // An expression, a layer that turns along its path, pixels that are not square: as
        // BAE has it then.
        return frame.then_at(t, WHAT)?.slot(id)?.when.layer.to_world;
    } else {
        crate::gaps::as_now(WHAT);
    }
    None
}

/// Layer stream `which` of `slot` at comp second `t`, if BAE sent what it takes.
pub(super) fn stream_at(slot: &CompSlot, which: i32, t: f64) -> Option<[f64; 4]> {
    let stream = slot.streams.iter().find(|s| s.which == which)?;
    match (&stream.expression, stream.animated) {
        (Some(_), _) => None,
        (None, false) => Some(stream.value),
        (None, true) => slot.keys.as_ref()?.at(which, slot.when.layer.to_layer(t)),
    }
}

fn place(layers: &[CompSlot], id: u32, t: f64) -> Option<[[f64; 4]; 4]> {
    let slot = layers.iter().find(|l| l.when.layer.id == id)?;
    // What this makes of the frame's time has to be what BAE made of it.
    let now = DMat4::from_cols_array_2d(&slot.when.layer.to_world?);
    let same = world(layers, id, None, layers.len())?.0;
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-6 * (1.0 + b.abs());
    let numbers = same.to_cols_array().into_iter().zip(now.to_cols_array());
    if !{ numbers }.all(|(a, b)| near(a, b)) {
        return None;
    }
    Some(
        world(layers, id, Some(t), layers.len())?
            .0
            .to_cols_array_2d(),
    )
}

/// The matrix of layer `id` of the comp of `layers` if it and its parents were 2D layers, if
/// BAE sent what it takes.
pub(super) fn flat(layers: &[CompSlot], id: u32) -> Option<[[f64; 4]; 4]> {
    Some(world(layers, id, None, layers.len())?.1.to_cols_array_2d())
}

/// The matrix of layer `id` at comp second `t` (`None`: the frame's), and the one a 2D
/// child is under. `deep`: how many parents there can be.
fn world(layers: &[CompSlot], id: u32, t: Option<f64>, deep: usize) -> Option<(DMat4, DMat4)> {
    let slot = layers.iter().find(|l| l.when.layer.id == id)?;
    let facts = slot.facts.as_ref()?;
    let looks = matches!(slot.when.layer.kind, LayerKind::Camera | LayerKind::Light);
    let three_d = slot.when.layer.three_d || looks;
    let stream = |which: i32, usual: f64| -> Option<DVec3> {
        let Some(s) = slot.streams.iter().find(|s| s.which == which) else {
            return Some(DVec3::splat(usual));
        };
        let v = match t {
            Some(t) => stream_at(slot, which, t)?,
            None => match &s.expression {
                Some(e) => e.value?,
                None => s.value,
            },
        };
        Some(DVec3::new(v[0], v[1], v[2]))
    };
    let position = stream(POSITION, 0.0)?;
    let at = stream(ANCHOR, 0.0)?;
    let transform = Transform {
        anchor_point: at,
        position,
        scale: stream(SCALE, 100.0)?,
        orientation: stream(ORIENTATION, 0.0)?,
        rotation: DVec3::new(
            stream(ROTATE_X, 0.0)?.x,
            stream(ROTATE_Y, 0.0)?.x,
            stream(ROTATION, 0.0)?.x,
        ),
        opacity: 100.0,
        auto_orient: match facts.auto_orient.as_str() {
            "off" => AutoOrientRotation::None,
            "towards_point_of_interest" if looks => look_along(at - position),
            _ => return None,
        },
    };
    let flat = transform.matrix(false);
    let own = match (looks, three_d) {
        (true, _) => transform.camera_matrix(),
        (_, true) => transform.matrix(true),
        _ => flat,
    };
    let Some(parent) = facts.parent else {
        return Some((own, flat));
    };
    let (space, flat_space) = world(layers, parent, t, deep.checked_sub(1)?)?;
    let flat = flat_space * flat;
    Some((if three_d { space * own } else { flat }, flat))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Call, When, World};
    use bae_aex_host::ipc::{
        CompLayer, Depth, FrameTime, IDENTITY, LayerFacts, LayerInfo, LayerStream,
        StreamExpression, stream_numbers,
    };
    use bae_aex_host::keys::{KeySet, StreamKeys};
    use bae_model::{Keyframe, Time, Value};

    /// A 3D layer in its comp from 0 to 10 s, now at `place` and otherwise where `streams`
    /// say: from the first value at 0 s to the second at 1 s.
    fn layer(
        id: u32,
        kind: LayerKind,
        place: [f64; 3],
        streams: &[(i32, [f64; 3], [f64; 3])],
    ) -> CompLayer {
        let single = |which: i32| [ROTATION, ROTATE_X, ROTATE_Y, ZOOM].contains(&which);
        let value = |which, v: [f64; 3]| match single(which) {
            true => Value::Float(v[0]),
            false => Value::Vec3(v),
        };
        let key = |which, t: f64, v| (Time::from_seconds(t), Keyframe::linear(value(which, v)));
        let moving = streams.iter().filter(|(_, from, to)| from != to);
        let keys: Vec<_> = moving
            .map(|&(which, from, to)| StreamKeys {
                which,
                keys: vec![key(which, 0.0, from), key(which, 1.0, to)],
                spatial: false,
            })
            .collect();
        let mut world = IDENTITY;
        world[3] = [place[0], place[1], place[2], 1.0];
        CompLayer {
            id,
            start: 0.0,
            in_point: 0.0,
            out_point: 10.0,
            stretch: 1.0,
            adjustment: false,
            three_d: true,
            kind,
            to_world: Some(world),
            effects: Vec::new(),
            streams: (streams.iter())
                .map(|&(which, from, to)| LayerStream {
                    which,
                    value: stream_numbers(&value(which, from)).unwrap(),
                    animated: from != to,
                    expression: None,
                })
                .collect(),
            facts: Some(LayerFacts {
                enabled: true,
                active: true,
                auto_orient: "off".into(),
                ..LayerFacts::default()
            }),
            tree: None,
            text_outlines: Vec::new(),
            nested: None,
            definitions: Vec::new(),
            keys: Some(KeySet {
                id: 70_000 + u64::from(id),
                streams: Some(keys.into()),
            }),
        }
    }

    /// Runs `f` in a frame at 0 s of the comp's `layers`, the effect on layer 1.
    fn in_frame(layers: &[CompLayer], f: impl FnOnce(&mut Call)) {
        let when = When {
            at: FrameTime {
                time: 0,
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
                three_d: true,
                solid: true,
                bounds: [0.0, 0.0, 320.0, 180.0],
                comp_background: [0.0; 3],
                to_world: layers[0].to_world,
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
        Call::running_frame(when, &mut input, &mut [], layers, true, f);
    }

    /// Where the plug-in finds layer `id` at `value`/100 s.
    fn found(call: &mut Call, id: u32, value: i32) -> [[f64; 4]; 4] {
        let handle = call.frame.as_mut().unwrap().layer_handle(id).unwrap();
        let t = ae::A_Time { value, scale: 100 };
        // SAFETY: all-zero is a valid matrix; the handle is the frame's.
        unsafe {
            let mut m: ae::A_Matrix4 = std::mem::zeroed();
            assert_eq!(
                super::super::layer_to_world(handle, &t, &mut m),
                super::super::ok()
            );
            m.mat
        }
    }

    fn near(m: [[f64; 4]; 4], to: [[f64; 4]; 4], by: f64) {
        let all = m.iter().flatten().zip(to.iter().flatten());
        assert!(
            { all }.all(|(a, b)| (a - b).abs() <= by),
            "{m:?}, not {to:?}"
        );
    }

    /// Where a 3D text's outlines are (AE 26.2.1): its X and Y rotation, orientation
    /// and distance do not count, nor its parent's; its Z rotation and scale do.
    #[test]
    fn a_3d_layer_is_also_somewhere_in_2d() {
        let still = |which: i32, v: [f64; 3]| (which, v, v);
        let mut child = layer(
            1,
            LayerKind::Text,
            [0.0; 3],
            &[
                still(POSITION, [30.0, 0.0, 500.0]),
                still(ROTATE_Y, [40.0, 0.0, 0.0]),
                still(ORIENTATION, [0.0, 0.0, 25.0]),
                still(SCALE, [50.0, 200.0, 100.0]),
            ],
        );
        child.facts.as_mut().unwrap().parent = Some(2);
        let parent = layer(
            2,
            LayerKind::Av,
            [0.0; 3],
            &[
                still(POSITION, [100.0, 60.0, 0.0]),
                still(ROTATE_X, [70.0, 0.0, 0.0]),
                still(ROTATION, [90.0, 0.0, 0.0]),
            ],
        );
        in_frame(&[child, parent], |call| {
            let m = flat(&call.frame.as_ref().unwrap().comp, 1).unwrap();
            let expected = [[0.0, 0.5], [-2.0, 0.0], [100.0, 90.0]];
            for (row, want) in [m[0], m[1], m[3]].iter().zip(expected) {
                let near = |k: usize| (row[k] - want[k]).abs() < 1e-9;
                assert!(near(0) && near(1), "{m:?}");
            }
        });
    }

    /// Its parent turns a quarter in a second while the layer goes 40 pixels away from it.
    #[test]
    fn a_layer_is_where_its_parent_has_turned_it() {
        let mut child = layer(
            1,
            LayerKind::Av,
            [100.0, 50.0, 0.0],
            &[(POSITION, [0.0; 3], [40.0, 0.0, 0.0])],
        );
        child.facts.as_mut().unwrap().parent = Some(2);
        let turns = [
            (POSITION, [100.0, 50.0, 0.0], [100.0, 50.0, 0.0]),
            (ROTATION, [0.0; 3], [90.0, 0.0, 0.0]),
        ];
        let parent = layer(2, LayerKind::Av, [100.0, 50.0, 0.0], &turns);
        in_frame(&[child.clone(), parent.clone()], |call| {
            for (value, turned, away) in [(0, 0.0f64, 0.0), (50, 45.0, 20.0), (100, 90.0, 40.0)] {
                let (sin, cos) = turned.to_radians().sin_cos();
                let mut place = IDENTITY;
                (place[0][0], place[0][1]) = (cos, sin);
                (place[1][0], place[1][1]) = (-sin, cos);
                (place[3][0], place[3][1]) = (100.0 + away * cos, 50.0 + away * sin);
                near(found(call, 1, value), place, 1e-9);
            }
            assert!(call.frame.as_ref().unwrap().layers_wanted.is_none());
        });
        // Without the keyframes: the frame's, and they are asked for.
        child.keys = None;
        in_frame(&[child.clone(), parent], |call| {
            near(found(call, 1, 100), child.to_world.unwrap(), 0.0);
            let wanted = call.frame.as_ref().unwrap().layers_wanted;
            assert_eq!(wanted, Some(LayerDetail::Keys));
        });
        // With an expression nobody knows it: the frame's.
        let mut driven = layer(
            1,
            LayerKind::Av,
            [0.0; 3],
            &[(POSITION, [0.0; 3], [40.0, 0.0, 0.0])],
        );
        driven.streams[0].expression = Some(StreamExpression {
            source: "wiggle(2, 30)".into(),
            value: Some([0.0; 4]),
        });
        in_frame(&[driven], |call| near(found(call, 1, 100), IDENTITY, 0.0));
    }

    /// An orientation takes the shortest turn, not each of its angles its own way.
    #[test]
    fn an_orientation_turns_as_a_whole() {
        let (from, to) = ([350.0, 0.0, 0.0], [10.0, 0.0, 40.0]);
        let mut turned = layer(1, LayerKind::Av, [0.0; 3], &[(ORIENTATION, from, to)]);
        let world = |angles: Value| {
            let v = stream_numbers(&angles).unwrap();
            let transform = Transform {
                orientation: DVec3::new(v[0], v[1], v[2]),
                ..Transform::default()
            };
            transform.matrix(true).to_cols_array_2d()
        };
        turned.to_world = Some(world(Value::Vec3(from)));
        let keys = turned.keys.as_ref().unwrap().streams.as_ref().unwrap();
        let keys = keys[0].keys.iter().cloned().collect();
        let curve = bae_anim::Curve::new(&keys, bae_anim::CurveKind::Turn).unwrap();
        let half = world(curve.sample(Time::from_seconds(0.5)));
        in_frame(&[turned], |call| near(found(call, 1, 50), half, 1e-9));
    }

    /// A frame rendered ahead has the layers of an earlier one: it is no frame when the
    /// plug-in asks for the camera or for what moves, and one when it asks for what stays.
    #[test]
    fn a_frame_rendered_ahead_says_nothing_old() {
        let moves = [
            (POSITION, [0.0; 3], [40.0, 0.0, 0.0]),
            (SCALE, [100.0; 3], [100.0; 3]),
        ];
        let solid = layer(1, LayerKind::Av, [0.0; 3], &moves);
        let camera = layer(
            5,
            LayerKind::Camera,
            [0.0; 3],
            &[(ZOOM, [500.0; 3], [500.0; 3])],
        );
        let asks = |ask: &dyn Fn(&mut Call), layers: &[CompLayer]| {
            let mut told_old = false;
            in_frame(layers, |call| {
                call.frame.as_mut().unwrap().ahead = true;
                ask(call);
                told_old = call.frame.as_ref().unwrap().told_old;
            });
            told_old
        };
        let stream = |which: i32| {
            move |_: &mut Call| {
                let mode = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
                super::super::streams::tests::value_of(which, mode, 0.0);
            }
        };
        let effect_camera = |call: &mut Call| {
            let t = ae::A_Time { value: 0, scale: 1 };
            let mut camera = std::ptr::null_mut();
            let effect = std::ptr::from_mut(call).cast();
            // SAFETY: the running frame's call; the out value is a local.
            unsafe { super::super::camera::effect_camera(effect, &t, &mut camera) };
        };
        let both = [solid.clone(), camera];
        assert!(asks(&stream(POSITION), &both));
        assert!(!asks(&stream(SCALE), &both));
        assert!(asks(&effect_camera, &both));
        assert!(!asks(&effect_camera, &[solid]));
    }

    /// A camera that looks at (160, 90, 0) goes from in front of it to (0, 0, -444.4444):
    /// there AE 26.2.1 has this matrix of one.
    #[test]
    fn a_camera_keeps_looking_at_its_point_of_interest() {
        let zoom = 320.0 * 50.0 / 36.0;
        let streams = [
            (ANCHOR, [160.0, 90.0, 0.0], [160.0, 90.0, 0.0]),
            (POSITION, [160.0, 90.0, -zoom], [0.0, 0.0, -zoom]),
            (ZOOM, [zoom, 0.0, 0.0], [2.0 * zoom, 0.0, 0.0]),
        ];
        let mut camera = layer(5, LayerKind::Camera, [160.0, 90.0, -zoom], &streams);
        camera.facts.as_mut().unwrap().auto_orient = "towards_point_of_interest".into();
        let solid = layer(1, LayerKind::Av, [0.0; 3], &[]);
        let there = [
            [0.9409, 0.0, -0.3387, 0.0],
            [-0.0634, 0.9823, -0.1761, 0.0],
            [0.3327, 0.1872, 0.9243, 0.0],
            [0.0, 0.0, -444.4444, 1.0],
        ];
        in_frame(&[solid, camera], |call| {
            near(found(call, 5, 100), there, 6e-5);
            let t = ae::A_Time { value: 1, scale: 1 };
            // SAFETY: the running frame's call; out values are locals.
            unsafe {
                let mut m: ae::A_Matrix4 = std::mem::zeroed();
                let (mut d, mut w, mut h) = (0.0, 0, 0);
                let effect = std::ptr::from_mut(call).cast();
                let matrix = super::super::camera::effect_camera_matrix;
                let err = matrix(effect, &t, &mut m, &mut d, &mut w, &mut h);
                assert_eq!(err, super::super::ok());
                near(m.mat, there, 6e-5);
                assert!((d - 2.0 * zoom).abs() < 1e-9);
            }
        });
    }
}
