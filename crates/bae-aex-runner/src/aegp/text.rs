//! The AEGP Text Layer and Text Document suites: a text layer's character
//! outlines as BAE draws them at the frame (paths the PF Path Data suite
//! reads), and the text of text document values (read only: AE refuses
//! project changes while rendering).

use after_effects_sys as ae;
use bae_aex_host::ipc::{IDENTITY, LayerDetail, LayerKind, MaskPath};

use super::{bad, fresh, is_now, ok};
use crate::host::{When, running, unsupported};

/// A text document value's handle: its text.
pub(super) fn new_document(text: &str) -> ae::AEGP_TextDocumentH {
    Box::into_raw(Box::new(text.to_owned())).cast()
}

/// # Safety
/// `h` is null or a handle from [`new_document`], not used after.
pub(super) unsafe fn free_document(h: ae::AEGP_TextDocumentH) {
    if !h.is_null() {
        // SAFETY: as the caller accepts.
        drop(unsafe { Box::from_raw(h.cast::<String>()) });
    }
}

/// AEGP_GetNewText: the document's text as a UTF-16 handle.
unsafe extern "C" fn new_text(
    _: ae::AEGP_PluginID,
    doc: ae::AEGP_TextDocumentH,
    out: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: a handle from `new_document`; the plug-in's out value.
    match unsafe { (doc.cast::<String>().as_ref(), fresh(out)) } {
        (Some(text), Some(out)) => {
            *out = super::script::utf16_handle(text);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_SetText: reported (AE refuses project changes while rendering).
unsafe extern "C" fn set_text(
    _: ae::AEGP_TextDocumentH,
    _: *const ae::A_u_short,
    _: ae::A_long,
) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command, or outside one.
    match unsafe { running() } {
        Some(call) => unsupported(call, "changing a text layer's text"),
        None => bad(),
    }
}

pub(super) static TEXT_DOCUMENT_SUITE1: ae::AEGP_TextDocumentSuite1 = ae::AEGP_TextDocumentSuite1 {
    AEGP_GetNewText: Some(new_text),
    AEGP_SetText: Some(set_text),
};

/// What AEGP_GetNewTextOutlines finds for a layer.
enum Found {
    Outlines(Vec<MaskPath>),
    NotText,
    /// BAE sent the layer without its tree and outlines.
    NotSent,
}

/// AEGP_GetNewTextOutlines: the text layer's character contours at that time. A layer BAE
/// sent without them makes the frame render again with them, as walking its tree does.
unsafe extern "C" fn new_outlines(
    layer: ae::AEGP_LayerH,
    time: *const ae::A_Time,
    out: *mut ae::AEGP_TextOutlinesH,
) -> ae::A_Err {
    // SAFETY: called in a command; layer handles are `When`s first; the
    // plug-in's time and out value.
    let (Some(call), Some(when), Some(t), Some(out)) = (unsafe {
        (
            running(),
            layer.cast::<When>().as_ref(),
            time.as_ref(),
            fresh(out),
        )
    }) else {
        return bad();
    };
    let Some(frame) = call.frame.as_mut() else {
        return unsupported(call, "text outlines outside a render");
    };
    frame.tells_of_now();
    let layer_time = ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode;
    let found = match frame.slot(when.layer.id) {
        None => return bad(),
        Some(s) if s.when.layer.kind != LayerKind::Text => Found::NotText,
        Some(s) if !s.tree.is_sent() => Found::NotSent,
        Some(s) => {
            let id = when.layer.id;
            let nested = frame.nested_around(id);
            let layers = nested.map_or(&frame.comp[..], |n| &n.layers);
            let now = contours(s, layers);
            let changes = || s.entries().iter().any(|e| e.animated) || super::may_move(frame, id);
            let then = (!is_now(&s.when, layer_time, t) && t.scale > 0 && changes())
                .then(|| f64::from(t.value) / f64::from(t.scale));
            match (then, nested.is_some()) {
                (None, _) => Found::Outlines(now),
                (Some(_), true) => {
                    crate::gaps::as_now(WHAT);
                    Found::Outlines(now)
                }
                (Some(seconds), false) => {
                    let comp = s.when.layer.to_comp(seconds);
                    let then = frame.then_at(comp, WHAT);
                    let then = then.and_then(|m| Some(contours(m.slot(id)?, m.layers_around(id))));
                    Found::Outlines(then.unwrap_or(now))
                }
            }
        }
    };
    match found {
        Found::Outlines(paths) => {
            *out = Box::into_raw(Box::new(paths)).cast();
            ok()
        }
        Found::NotText => bad(),
        Found::NotSent => {
            frame.want_layers(LayerDetail::Trees);
            crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err)
        }
    }
}

const WHAT: &str = "a text's outlines";

/// The contours of text layer `s`, one of `layers`, where AE has them.
fn contours(s: &crate::host::CompSlot, layers: &[crate::host::CompSlot]) -> Vec<MaskPath> {
    let place = match s.when.layer.three_d {
        true => super::places::flat(layers, s.when.layer.id),
        false => None,
    };
    let place = place.or(s.when.layer.to_world).unwrap_or(IDENTITY);
    placed(&s.text_outlines, &place)
}

/// Contours in a layer's pixels where `place` puts them in the comp: AE has
/// a text's outlines there, those of a 3D layer where it were in 2D (its X and Y
/// rotation, its orientation and the camera do not count, nor its parents').
fn placed(paths: &[MaskPath], place: &[[f64; 4]; 4]) -> Vec<MaskPath> {
    let turn = |[x, y]: [f64; 2]| [0, 1].map(|k| place[0][k] * x + place[1][k] * y);
    let mut paths = paths.to_vec();
    for v in paths.iter_mut().flat_map(|p| &mut p.vertices) {
        let [at, before, after] = [[v[0], v[1]], [v[2], v[3]], [v[4], v[5]]].map(turn);
        *v = [
            at[0] + place[3][0],
            at[1] + place[3][1],
            before[0],
            before[1],
            after[0],
            after[1],
        ];
    }
    paths
}

/// The contours an outlines handle holds.
///
/// # Safety
/// `h` is null or a handle from [`new_outlines`].
unsafe fn outlines<'a>(h: ae::AEGP_TextOutlinesH) -> Option<&'a Vec<MaskPath>> {
    // SAFETY: as the caller accepts.
    unsafe { h.cast::<Vec<MaskPath>>().as_ref() }
}

/// AEGP_DisposeTextOutlines.
unsafe extern "C" fn dispose_outlines(h: ae::AEGP_TextOutlinesH) -> ae::A_Err {
    if h.is_null() {
        return bad();
    }
    // SAFETY: a handle from `new_outlines`, disposed once.
    drop(unsafe { Box::from_raw(h.cast::<Vec<MaskPath>>()) });
    ok()
}

/// AEGP_GetNumTextOutlines.
unsafe extern "C" fn num_outlines(h: ae::AEGP_TextOutlinesH, out: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    match unsafe { (outlines(h), fresh(out)) } {
        (Some(paths), Some(out)) => {
            *out = paths.len() as ae::A_long;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetIndexedTextOutline: a contour as a path outline (valid while
/// the handle is).
unsafe extern "C" fn indexed_outline(
    h: ae::AEGP_TextOutlinesH,
    index: ae::A_long,
    out: *mut ae::PF_PathOutlinePtr,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    match unsafe { (outlines(h), fresh(out)) } {
        (Some(paths), Some(out)) => match usize::try_from(index).ok().and_then(|i| paths.get(i)) {
            Some(path) => {
                *out = (&raw const *path).cast_mut().cast();
                ok()
            }
            None => bad(),
        },
        _ => bad(),
    }
}

pub(super) static TEXT_LAYER_SUITE1: ae::AEGP_TextLayerSuite1 = ae::AEGP_TextLayerSuite1 {
    AEGP_GetNewTextOutlines: Some(new_outlines),
    AEGP_DisposeTextOutlines: Some(dispose_outlines),
    AEGP_GetNumTextOutlines: Some(num_outlines),
    AEGP_GetIndexedTextOutline: Some(indexed_outline),
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Call, World};
    use bae_aex_host::ipc::{
        CompLayer, Depth, FrameTime, IDENTITY, LayerInfo, StreamGroup, StreamKind, StreamNode,
    };

    fn layer(id: u32, sent: bool) -> CompLayer {
        let triangle = MaskPath {
            id: 0,
            name: String::new(),
            closed: true,
            inverted: false,
            mode: 0,
            vertices: vec![
                [0.0; 6],
                [10.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                [0.0, 10.0, 0.0, 0.0, 0.0, 0.0],
            ],
            opacity: 100.0,
            feather: [0.0; 2],
            expansion: 0.0,
            linear_falloff: false,
            feathers: Vec::new(),
        };
        CompLayer {
            id,
            start: 0.0,
            in_point: 0.0,
            out_point: 10.0,
            stretch: 1.0,
            adjustment: false,
            three_d: false,
            kind: LayerKind::Text,
            to_world: Some([
                [0.5, 0.0, 0.0, 0.0],
                [0.0, 0.5, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [20.0, 30.0, 0.0, 1.0],
            ]),
            effects: Vec::new(),
            streams: Vec::new(),
            facts: None,
            tree: sent.then(|| {
                std::sync::Arc::new(StreamNode {
                    match_name: "ADBE Text Layer".into(),
                    group: StreamGroup::Named,
                    kind: StreamKind::NoData,
                    children: vec![StreamNode {
                        match_name: "ADBE Text Document".into(),
                        kind: StreamKind::Text,
                        text: Some("Hi".into()),
                        ..StreamNode::default()
                    }],
                    ..StreamNode::default()
                })
            }),
            text_outlines: if sent { vec![triangle] } else { Vec::new() },
            nested: None,
            definitions: Vec::new(),
            keys: None,
        }
    }

    /// A text layer's contours are path outlines while their handle lives;
    /// a text layer sent without them asks for the trees.
    #[test]
    fn text_outlines_are_paths_and_missing_ones_asked_for() {
        let comp = [layer(1, true), layer(2, false)];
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
                three_d: false,
                solid: false,
                bounds: [0.0, 0.0, 4.0, 4.0],
                comp_background: [0.0; 3],
                to_world: Some(IDENTITY),
                kind: LayerKind::Text,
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
        Call::running_frame(when, &mut input, &mut [], &comp, true, |call| {
            let frame = call.frame.as_mut().unwrap();
            let (one, two) = (
                frame.layer_handle(1).unwrap(),
                frame.layer_handle(2).unwrap(),
            );
            let now = ae::A_Time {
                value: 0,
                scale: 30,
            };
            // SAFETY: handles of the running frame; out values are locals.
            unsafe {
                let mut h = std::ptr::null_mut();
                assert_eq!(new_outlines(one, &now, &mut h), ok());
                let mut n = 0;
                assert_eq!(num_outlines(h, &mut n), ok());
                assert_eq!(n, 1);
                let mut path = std::ptr::null_mut();
                assert_eq!(indexed_outline(h, 0, &mut path), ok());
                let path = path.cast::<MaskPath>().as_ref().unwrap();
                assert_eq!((path.closed, path.vertices.len()), (true, 3));
                // Where the layer is in the comp, half as big.
                assert_eq!(path.vertices[1], [25.0, 30.0, 0.0, 0.0, 0.0, 0.0]);
                let mut none = std::ptr::null_mut();
                assert_ne!(indexed_outline(h, 1, &mut none), ok());
                assert_eq!(dispose_outlines(h), ok());
                // Nothing is left there for a plug-in that does not look at the error.
                let mut missing = std::ptr::dangling_mut();
                assert_ne!(new_outlines(two, &now, &mut missing), ok());
                assert!(missing.is_null());
                let mut none = 5;
                assert_ne!(num_outlines(missing, &mut none), ok());
                assert_eq!(none, 0);
            }
            let frame = call.frame.as_mut().unwrap();
            assert_eq!(frame.layers_wanted, Some(LayerDetail::Trees));
            // Its Source Text is that property of the tree.
            use super::super::streams::{StreamRef, source_text};
            assert!(matches!(
                source_text(frame, 1),
                Ok(Some(StreamRef::Tree { layer: 1, index: 3 }))
            ));
            assert!(source_text(frame, 2).is_err());
        });
    }

    /// A text document value reads as its text (UTF-16, NUL-terminated).
    #[test]
    fn a_text_document_reads_as_its_text() {
        type Lock =
            unsafe extern "C" fn(ae::AEGP_MemHandle, *mut *mut std::ffi::c_void) -> ae::A_Err;
        // SAFETY: the slot holds the function of that name, with the SDK's
        // signature.
        let lock: Lock = unsafe {
            std::mem::transmute::<super::super::Stub, Lock>(super::super::function(
                ae::kAEGPMemorySuite,
                ae::kAEGPMemorySuiteVersion1 as i32,
                "AEGP_LockMemHandle",
            ))
        };
        let doc = new_document("Hé");
        let mut mem = std::ptr::null_mut();
        // SAFETY: a document from `new_document`; out values are locals.
        unsafe {
            assert_eq!(new_text(0, doc, &mut mem), ok());
            let mut at = std::ptr::null_mut();
            assert_eq!(lock(mem, &mut at), ok());
            let units = std::slice::from_raw_parts(at.cast::<u16>(), 3);
            assert_eq!(units, [u16::from(b'H'), 0xe9, 0]);
            free_document(doc);
        }
    }
}
