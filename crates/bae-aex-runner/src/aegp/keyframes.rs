//! The AEGP Keyframe suite for the effect's own parameters while a frame
//! renders: how many keyframes, when, their values and interpolations, from the
//! keyframes BAE sent. Keyframes are changed in idle time only, through scripts.

use std::ffi::c_void;
use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::ParamKeys;
use bae_model::Interpolation;

use super::streams::{self, StreamRef};
use super::{STUB_SLOTS, Stub, bad, by_name, fresh, in_comp, ok};
use crate::host::{FrameCall, running, unsupported};

type Stream = ae::AEGP_StreamRefH;
type Index = ae::AEGP_KeyframeIndex;

/// The frame and parameter whose stream `h` is.
///
/// # Safety
/// `h` is a live stream of the plug-in's, in a command.
unsafe fn parameter<'a>(h: Stream) -> Option<(&'a FrameCall, usize)> {
    // SAFETY: as the caller accepts.
    match unsafe { (streams::stream(h)?, running()?.frame.as_ref()?) } {
        (StreamRef::Param(i), frame) => Some((frame, i)),
        _ => None,
    }
}

fn keys(frame: &FrameCall, index: usize) -> Option<&ParamKeys> {
    let param = u32::try_from(index.checked_sub(1)?).ok()?;
    frame.animation.params.iter().find(|k| k.param == param)
}

/// AEGP_GetStreamNumKFs: -1 for one that can have none (AE 26.2.1: groups,
/// layers).
unsafe extern "C" fn count(h: Stream, out: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let Some(out) = (unsafe { fresh(out) }) else {
        return bad();
    };
    // SAFETY: the plug-in's stream, in a command or idle hook.
    if let Some(marks) = unsafe { streams::marks(h) } {
        return match marks {
            Ok(m) => {
                *out = m.markers.len() as ae::A_long;
                ok()
            }
            Err(e) => e,
        };
    }
    // SAFETY: the plug-in's stream, in a command.
    if let Some((frame, index)) = unsafe { parameter(h) } {
        let none = [
            ae::AEGP_StreamType_NO_DATA,
            ae::AEGP_StreamType_LAYER_ID,
            ae::AEGP_StreamType_MASK_ID,
        ];
        let kind = streams::param_stream_type(&frame.defs[index]);
        *out = if none.map(|t| t as ae::AEGP_StreamType).contains(&kind) {
            ae::AEGP_NumKF_NO_DATA as ae::A_long
        } else {
            keys(frame, index).map_or(0, |k| k.keys.len() as ae::A_long)
        };
        return ok();
    }
    // SAFETY: as above.
    if let Some(keyed) = unsafe { streams::keyed(h) } {
        return match keyed {
            Ok(k) => {
                *out = k.keys.map_or(0, |k| k.len() as ae::A_long);
                ok()
            }
            Err(e) => e,
        };
    }
    // SAFETY: as above.
    match unsafe { super::dynamic::leaf(h) } {
        Some((_, false)) => {
            *out = 0;
            ok()
        }
        Some((true, _)) => {
            *out = ae::AEGP_NumKF_NO_DATA as ae::A_long;
            ok()
        }
        // SAFETY: called in a command.
        _ => unsafe { running() }.map_or_else(bad, |c| unsupported(c, "a layer's keyframes")),
    }
}

/// Key `at` of parameter stream `h`: the frame, the parameter, its keys and when
/// the key is, layer seconds.
///
/// # Safety
/// As [`parameter`].
unsafe fn key<'a>(h: Stream, at: Index) -> Option<(&'a FrameCall, usize, &'a ParamKeys, f64)> {
    // SAFETY: as the caller accepts.
    let (frame, index) = unsafe { parameter(h) }?;
    let keys = keys(frame, index)?;
    let time = keys.keys.get(usize::try_from(at).ok()?)?.time;
    Some((frame, index, keys, time))
}

/// Key `at` of layer stream `h`: whose stream it is, when the key is (layer seconds) and
/// the key. `None`: `h` is another stream; `Err`: there is no such key, or BAE is asked
/// for them.
///
/// # Safety
/// As [`parameter`].
unsafe fn layer_key<'a>(h: Stream, at: Index) -> Option<Result<LayerKey<'a>, ae::A_Err>> {
    // SAFETY: as the caller accepts.
    let keyed = match unsafe { streams::keyed(h) }? {
        Ok(k) => k,
        Err(e) => return Some(Err(e)),
    };
    let key = usize::try_from(at).ok().and_then(|i| keyed.keys?.get(i));
    Some(key.map(|(t, k)| (keyed, t.as_seconds(), k)).ok_or_else(bad))
}

type LayerKey<'a> = (streams::Keyed<'a>, f64, &'a bae_model::Keyframe);

/// Marker `at` of marker stream `h`, and when it is in `mode`. `None`: another stream.
///
/// # Safety
/// `h` is a live stream of the plug-in's, in a command or idle hook.
unsafe fn mark(
    h: Stream,
    at: Index,
    mode: ae::AEGP_LTimeMode,
) -> Option<Result<(ae::A_Time, bae_aex_host::ipc::Marker), ae::A_Err>> {
    // SAFETY: as the caller accepts.
    let mut marks = match unsafe { streams::marks(h) }? {
        Ok(marks) => marks,
        Err(e) => return Some(Err(e)),
    };
    let at = usize::try_from(at)
        .ok()
        .filter(|i| *i < marks.markers.len());
    Some(
        at.map(|i| {
            (
                marks.time(&marks.markers[i], mode),
                marks.markers.swap_remove(i),
            )
        })
        .ok_or_else(bad),
    )
}

/// AEGP_GetKeyframeTime.
unsafe extern "C" fn time(
    h: Stream,
    at: Index,
    mode: ae::AEGP_LTimeMode,
    out: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: the plug-in's stream, in a command or idle hook.
    if let Some(found) = unsafe { mark(h, at, mode) } {
        // SAFETY: the plug-in's out value.
        return match (found, unsafe { fresh(out) }) {
            (Ok((t, _)), Some(out)) => {
                *out = t;
                ok()
            }
            (Err(e), _) => e,
            _ => bad(),
        };
    }
    // SAFETY: the plug-in's stream, in a command.
    if let Some(found) = unsafe { layer_key(h, at) } {
        // SAFETY: the plug-in's out value.
        return match (found, unsafe { fresh(out) }) {
            (Ok((of, t, _)), Some(out)) => {
                let Some(slot) = of.frame.slot(of.layer) else {
                    return bad();
                };
                let layer = &slot.when.layer;
                let t = if in_comp(mode) { layer.to_comp(t) } else { t };
                *out = of.frame.when.time(t);
                ok()
            }
            (Err(e), _) => e,
            _ => bad(),
        };
    }
    // SAFETY: the plug-in's stream and out value, in a command.
    match unsafe { (key(h, at), fresh(out)) } {
        (Some((frame, .., t)), Some(out)) => {
            let layer = &frame.when.layer;
            let t = if in_comp(mode) { layer.to_comp(t) } else { t };
            *out = frame.when.time(t);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetNewKeyframeValue.
unsafe extern "C" fn value(
    _: ae::AEGP_PluginID,
    h: Stream,
    at: Index,
    out: *mut ae::AEGP_StreamValue2,
) -> ae::A_Err {
    // SAFETY: the plug-in's stream, in a command or idle hook.
    if let Some(found) = unsafe { mark(h, at, ae::AEGP_LTimeMode_CompTime as _) } {
        // SAFETY: the plug-in's out value.
        return match (found, unsafe { out.as_mut() }) {
            (Ok((_, m)), Some(out)) => {
                *out = ae::AEGP_StreamValue2 {
                    streamH: h,
                    val: ae::AEGP_StreamVal2 {
                        markerP: super::markers::new_marker(m),
                    },
                };
                ok()
            }
            (Err(e), _) => e,
            _ => bad(),
        };
    }
    // SAFETY: the plug-in's stream, in a command.
    if let Some(found) = unsafe { layer_key(h, at) } {
        // SAFETY: the plug-in's out value.
        return match (found, unsafe { out.as_mut() }) {
            (Ok((of, _, k)), Some(out)) => match bae_aex_host::ipc::stream_numbers(&k.value) {
                Some(v) => {
                    *out = ae::AEGP_StreamValue2 {
                        streamH: h,
                        val: streams::layer_value(of.which, &v),
                    };
                    ok()
                }
                // SAFETY: called in a command.
                None => unsafe { running() }.map_or_else(bad, |c| unsupported(c, "that value")),
            },
            (Err(e), _) => e,
            _ => bad(),
        };
    }
    // SAFETY: the plug-in's stream and out value, in a command.
    let (Some((frame, index, _, t)), Some(out)) = (unsafe { (key(h, at), out.as_mut()) }) else {
        return bad();
    };
    match streams::param_value_at(frame, index, t) {
        Some(val) => {
            *out = ae::AEGP_StreamValue2 { streamH: h, val };
            ok()
        }
        None => bad(),
    }
}

/// The type of parameter or layer stream `h`.
///
/// # Safety
/// As [`parameter`].
unsafe fn kind_of(h: Stream) -> Option<ae::AEGP_StreamType> {
    // SAFETY: as the caller accepts.
    match unsafe { streams::stream(h) }? {
        StreamRef::Layer { which, .. } => Some(streams::layer_stream_type(which)),
        StreamRef::CompMarkers { .. } => Some(ae::AEGP_StreamType_MARKER as _),
        // SAFETY: as above.
        _ => unsafe { parameter(h) }.map(|(f, i)| streams::param_stream_type(&f.defs[i])),
    }
}

/// AEGP_GetStreamValueDimensionality (`TEMPORAL` false: how many numbers) and
/// AEGP_GetStreamTemporalDimensionality (how many eases: one for a position).
unsafe extern "C" fn dimensions<const TEMPORAL: bool>(
    h: Stream,
    out: *mut ae::A_short,
) -> ae::A_Err {
    // SAFETY: the plug-in's stream and out value, in a command.
    let (kind, Some(out)) = (unsafe { (kind_of(h), fresh(out)) }) else {
        return bad();
    };
    let Some(kind) = kind else {
        return bad();
    };
    let is = |t: i64| kind as i64 == t;
    let spatial = is(ae::AEGP_StreamType_TwoD_SPATIAL as i64)
        || is(ae::AEGP_StreamType_ThreeD_SPATIAL as i64)
        || is(ae::AEGP_StreamType_COLOR as i64);
    *out = if spatial && TEMPORAL {
        1
    } else if is(ae::AEGP_StreamType_COLOR as i64) {
        4
    } else if is(ae::AEGP_StreamType_ThreeD as i64) || is(ae::AEGP_StreamType_ThreeD_SPATIAL as i64)
    {
        3
    } else if is(ae::AEGP_StreamType_TwoD as i64) || is(ae::AEGP_StreamType_TwoD_SPATIAL as i64) {
        2
    } else {
        1
    };
    ok()
}

/// AEGP_GetKeyframeInterpolation.
unsafe extern "C" fn interpolation(
    h: Stream,
    at: Index,
    into: *mut ae::AEGP_KeyframeInterpolationType,
    out: *mut ae::AEGP_KeyframeInterpolationType,
) -> ae::A_Err {
    let kind = |i: Interpolation| match i {
        Interpolation::Linear => ae::AEGP_KeyInterp_LINEAR,
        Interpolation::Bezier => ae::AEGP_KeyInterp_BEZIER,
        Interpolation::Hold => ae::AEGP_KeyInterp_HOLD,
    } as ae::AEGP_KeyframeInterpolationType;
    // SAFETY: the plug-in's stream, in a command.
    let key = match unsafe { layer_key(h, at) } {
        Some(Ok((_, _, k))) => Some(k),
        Some(Err(e)) => return e,
        None => {
            // SAFETY: as above.
            let Some((_, _, keys, _)) = (unsafe { key(h, at) }) else {
                return bad();
            };
            let curve = keys.curve.as_ref();
            curve.and_then(|c| Some(&c.keys.get(at as usize)?.1))
        }
    };
    let sides = match key {
        Some(k) => [kind(k.interp_in), kind(k.interp_out)],
        // (A layer: held.)
        None => [kind(Interpolation::Hold); 2],
    };
    // SAFETY: the plug-in's out values, or null.
    unsafe {
        if let Some(v) = fresh(into) {
            *v = sides[0];
        }
        if let Some(v) = fresh(out) {
            *v = sides[1];
        }
    }
    ok()
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`. (The values of versions 1 and 2 have another shape:
/// those say that they are missing.)
pub(super) fn suite(version: i32) -> Option<*const c_void> {
    type E = ae::A_Err;
    let mut fns = vec![
        (
            "AEGP_GetStreamNumKFs",
            slot!(count, unsafe extern "C" fn(Stream, *mut ae::A_long) -> E),
        ),
        (
            "AEGP_GetKeyframeTime",
            slot!(
                time,
                unsafe extern "C" fn(Stream, Index, ae::AEGP_LTimeMode, *mut ae::A_Time) -> E
            ),
        ),
        (
            "AEGP_GetStreamValueDimensionality",
            slot!(
                dimensions::<false>,
                unsafe extern "C" fn(Stream, *mut ae::A_short) -> E
            ),
        ),
        (
            "AEGP_GetStreamTemporalDimensionality",
            slot!(
                dimensions::<true>,
                unsafe extern "C" fn(Stream, *mut ae::A_short) -> E
            ),
        ),
        (
            "AEGP_GetKeyframeInterpolation",
            slot!(
                interpolation,
                unsafe extern "C" fn(
                    Stream,
                    Index,
                    *mut ae::AEGP_KeyframeInterpolationType,
                    *mut ae::AEGP_KeyframeInterpolationType,
                ) -> E
            ),
        ),
    ];
    if version >= ae::kAEGPKeyframeSuiteVersion3 as i32 {
        fns.push((
            "AEGP_GetNewKeyframeValue",
            slot!(
                value,
                unsafe extern "C" fn(
                    ae::AEGP_PluginID,
                    Stream,
                    Index,
                    *mut ae::AEGP_StreamValue2,
                ) -> E
            ),
        ));
    }
    by_name(ae::kAEGPKeyframeSuite, version, &fns, &TABLES)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::streams::tests::with_frame;
    use super::*;

    /// As AE 26.2.1 answered our own plug-in: a slider with two keyframes, one
    /// without, a layer and a group that can have none.
    #[test]
    fn a_parameters_keyframes_are_told() {
        with_frame(|frame| {
            let kinds = [
                ae::PF_Param_SLIDER,
                ae::PF_Param_LAYER,
                ae::PF_Param_GROUP_START,
            ];
            for kind in kinds {
                // SAFETY: all-zero is a valid PF_ParamDef.
                let mut def: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
                def.param_type = kind;
                frame.defs.push(def);
            }
            let count_of = |i| {
                let mut n = 7;
                // SAFETY: a live stream and an out value.
                let err = unsafe { count(streams::new_stream(StreamRef::Param(i)), &mut n) };
                (err, n)
            };
            let counts = [1, 2, 3, 4].map(count_of);
            assert_eq!(counts, [(0, 2), (0, 0), (0, -1), (0, -1)]);
            let h = streams::new_stream(StreamRef::Param(1));
            let layer = ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode;
            let mut t = ae::A_Time { value: 0, scale: 1 };
            // SAFETY: a live stream and out values.
            unsafe {
                assert_eq!(time(h, 1, layer, &mut t), ok());
                assert_eq!((t.value, t.scale), (30, 30));
                assert_ne!(time(h, 2, layer, &mut t), ok());
                let mut v: ae::AEGP_StreamValue2 = std::mem::zeroed();
                assert_eq!(value(0, h, 1, &mut v), ok());
                assert_eq!(v.val.one_d, 2.0);
                let (mut a, mut b) = (0, 0);
                assert_eq!(interpolation(h, 0, &mut a, &mut b), ok());
                assert_eq!(b as u32, ae::AEGP_KeyInterp_HOLD as u32);
            }
        });
    }

    /// A layer's own keyframes and markers, which BAE sends once the plug-in asks for
    /// them, and its place at another time by them.
    #[test]
    fn a_layers_keyframes_are_told() {
        use bae_aex_host::ipc::LayerDetail;
        use bae_aex_host::keys::StreamKeys;
        use bae_model::{Keyframe, Time, Value};
        with_frame(|frame| {
            let (comp, layer) = (
                ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode,
                ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode,
            );
            let stream = |which| streams::new_stream(StreamRef::Layer { layer: 1, which });
            let (place, marks) = (stream(1), stream(6));
            let count_of = |h| {
                let mut n = 7;
                // SAFETY: a live stream and an out value.
                (unsafe { count(h, &mut n) } == ok(), n)
            };
            assert_eq!(count_of(stream(4)), (true, 0));
            assert_eq!(frame.layers_wanted, None);
            for h in [place, marks] {
                assert!(!count_of(h).0);
                assert_eq!(frame.layers_wanted.take(), Some(LayerDetail::Keys));
            }
            let at = |t, v: [f64; 3]| (Time::from_seconds(t), Keyframe::linear(Value::Vec3(v)));
            let mark = |t| {
                let marker = bae_aex_host::ipc::Marker {
                    time: Time::from_seconds(t),
                    ..Default::default()
                };
                let text = serde_json::to_string(&marker).unwrap();
                (marker.time, Keyframe::linear(Value::String(text)))
            };
            let layer_starts = 2.0;
            let slot = &mut frame.comp[0];
            slot.when.layer.start = layer_starts;
            let place_keys = StreamKeys {
                which: 1,
                keys: vec![at(0.0, [0.0; 3]), at(1.0, [60.0, 20.0, 0.0])],
                spatial: true,
            };
            let markers = StreamKeys {
                which: 6,
                keys: [0.3, 0.8, 1.3].map(mark).to_vec(),
                spatial: false,
            };
            let keys = Arc::from([place_keys, markers]);
            slot.keys = Some(Arc::new(crate::host::keys::Keyed::new(keys)));
            assert_eq!([place, marks].map(count_of), [(true, 2), (true, 3)]);
            assert_eq!([place, marks].map(streams::tests::varies), [true; 2]);
            // SAFETY: live streams and out values.
            unsafe {
                let mut t = ae::A_Time { value: 0, scale: 1 };
                let mut seconds = |h, i, mode| {
                    assert_eq!(time(h, i, mode, &mut t), ok());
                    f64::from(t.value) / f64::from(t.scale)
                };
                assert_eq!(seconds(place, 1, layer), 1.0);
                assert_eq!(seconds(place, 1, comp), layer_starts + 1.0);
                assert_eq!(seconds(marks, 1, layer), 0.8);
                assert_ne!(time(place, 2, layer, &mut t), ok());
                let mut v: ae::AEGP_StreamValue2 = std::mem::zeroed();
                assert_eq!(value(0, place, 1, &mut v), ok());
                assert_eq!((v.val.three_d.x, v.val.three_d.y), (60.0, 20.0));
                let (mut n, mut eases) = (0, 0);
                assert_eq!(dimensions::<false>(place, &mut n), ok());
                assert_eq!(dimensions::<true>(place, &mut eases), ok());
                assert_eq!((n, eases), (3, 1));
                let (mut a, mut b) = (0, 0);
                assert_eq!(interpolation(place, 0, &mut a, &mut b), ok());
                assert_eq!(a as u32, ae::AEGP_KeyInterp_LINEAR as u32);
            }
            // Halfway between them, in comp time.
            let halfway = streams::tests::value_of(1, comp, 2.5);
            assert_eq!([halfway.x, halfway.y].map(f64::round), [30.0, 10.0]);
        });
    }

    /// A layer's own data with an expression: what that gives, once BAE says it.
    #[test]
    fn a_layers_expression_is_told() {
        use bae_aex_host::ipc::{LayerDetail, StreamExpression};
        with_frame(|frame| {
            let comp = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
            let now = frame.when.comp_seconds();
            frame.comp[0].streams[0].expression = Some(StreamExpression {
                source: String::from("value + [5, 7]"),
                value: None,
            });
            let before = streams::tests::value_of(1, comp, now);
            assert_eq!((before.x, before.y), (10.0, 20.0));
            assert_eq!(frame.layers_wanted.take(), Some(LayerDetail::Keys));
            let slot = &mut frame.comp[0];
            slot.streams[0].expression.as_mut().unwrap().value = Some([15.0, 27.0, 0.0, 0.0]);
            slot.keys = Some(Arc::default());
            let after = streams::tests::value_of(1, comp, now);
            assert_eq!((after.x, after.y), (15.0, 27.0));
            // At another time its keyframes have moved on, and it with them.
            let at = |t, v: [f64; 3]| {
                let value = bae_model::Value::Vec3(v);
                (
                    bae_model::Time::from_seconds(t),
                    bae_model::Keyframe::linear(value),
                )
            };
            let moves = bae_aex_host::keys::StreamKeys {
                which: 1,
                keys: vec![at(now, [10.0, 20.0, 0.0]), at(now + 1.0, [40.0, 20.0, 0.0])],
                spatial: false,
            };
            let keys = crate::host::keys::Keyed::new(Arc::from([moves]));
            frame.comp[0].keys = Some(Arc::new(keys));
            let later = streams::tests::value_of(1, comp, now + 1.0);
            assert_eq!((later.x, later.y), (45.0, 27.0));
            assert_eq!(frame.layers_wanted, None);
        });
    }

    /// What a tracked camera costs a frame: 600 keyframes of its place and its
    /// direction, ten layers with 100, and a plug-in that asks for the camera at 32
    /// times. Prints it: `cargo test -p bae-aex-runner --lib keys_cost -- --ignored
    /// --nocapture`, optimized (CARGO_PROFILE_TEST_OPT_LEVEL=3).
    #[test]
    #[ignore = "a measurement"]
    fn keys_cost() {
        use bae_aex_host::ipc::{CompLayer, LayerKind, LayerStream};
        use bae_aex_host::keys::{KeySet, KeysHeld, StreamKeys};
        use bae_model::{Keyframe, Time, Value};
        let keyed = |which, n: u32| StreamKeys {
            which,
            keys: (0..n)
                .map(|i| {
                    let t = f64::from(i) / 25.0;
                    let v = Value::Vec3([t.sin() * 400.0, t.cos() * 300.0, t * 17.3]);
                    (Time::from_seconds(t), Keyframe::linear(v))
                })
                .collect(),
            spatial: which == 1,
        };
        let layer = |id: u32, kind, keys: Vec<StreamKeys>| CompLayer {
            id,
            start: 0.0,
            in_point: 0.0,
            out_point: 30.0,
            stretch: 1.0,
            adjustment: false,
            three_d: true,
            kind,
            to_world: None,
            effects: Vec::new(),
            streams: (keys.iter())
                .map(|k| LayerStream {
                    which: k.which,
                    value: [1.0; 4],
                    animated: true,
                    expression: None,
                })
                .collect(),
            facts: None,
            tree: None,
            text_outlines: Vec::new(),
            nested: None,
            definitions: Vec::new(),
            keys: Some(KeySet {
                id: 90_000 + u64::from(id),
                streams: Some(keys.into()),
            }),
        };
        let camera = layer(1, LayerKind::Camera, vec![keyed(1, 600), keyed(10, 600)]);
        let others = (2..12).map(|id| layer(id, LayerKind::Av, vec![keyed(1, 100)]));
        let comp: Vec<_> = [camera].into_iter().chain(others).collect();
        let took = |name: &str, f: &mut dyn FnMut()| {
            f();
            let began = std::time::Instant::now();
            for _ in 0..50 {
                f();
            }
            println!("{name}: {:.3} ms", began.elapsed().as_secs_f64() * 20.0);
        };
        let mut held = KeysHeld::default();
        let mut size = 0;
        let mut there = || {
            let mut comp = comp.clone();
            held.leave_out(&mut comp);
            let bytes = serde_json::to_vec(&comp).unwrap();
            let mut read: Vec<CompLayer> = serde_json::from_slice(&bytes).unwrap();
            crate::host::receive_keys(&mut read);
            assert_eq!(read.len(), 11);
            size = bytes.len();
        };
        let began = std::time::Instant::now();
        there();
        let first = began.elapsed().as_secs_f64() * 1000.0;
        took("there and read", &mut there);
        println!("{size} bytes, the first time {first:.3} ms");
        with_frame(|frame| {
            frame.comp[0].streams = comp[0].streams.clone();
            frame.comp[0].keys = crate::host::keys::keyed(comp[0].keys.as_ref().unwrap());
            frame.comp[0].when.layer.kind = LayerKind::Camera;
            let mode = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
            took("the camera at 32 times", &mut || {
                for i in 0..32 {
                    let t = 3.0 + f64::from(i) / 800.0;
                    let v = [1, 10].map(|which| streams::tests::value_of(which, mode, t));
                    assert!(v[0].x.is_finite() && v[1].x.is_finite());
                }
            });
        });
    }
}
