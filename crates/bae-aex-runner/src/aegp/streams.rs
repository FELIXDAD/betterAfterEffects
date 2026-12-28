//! The AEGP Stream suite, every version: streams of the effect's
//! parameters, of its comp's layers (their properties now, as BAE sends
//! them, before expressions) and of its layer's masks.
//!
//! A parameter's value at another time is given where it is known from
//! what BAE sends: a parameter that is not animated, a keyframe's time, a
//! hold keyframe's span. Streams are not changed while a frame renders
//! (AE refuses project changes then).

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::borrow::Cow;
use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::{LayerDetail, LayerInfo, LayerKind, LayerStream, Marker, StreamKind};

use super::dynamic;
use super::masks::{free_outline, mask, new_outline};
use super::script::utf16_handle;
use super::{STUB_SLOTS, Stub, bad, by_name, fresh, is_now, layer_seconds, locked, ok, own_effect};
use crate::host::tree::TreeEntry;
use crate::host::{FrameCall, When, running};

/// What a stream handle reads.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum StreamRef {
    /// Parameter `index` of the effect (0 the input layer).
    Param(usize),
    /// Node `index` of layer `layer`'s property tree (the Dynamic Stream
    /// suite).
    Tree { layer: u32, index: u32 },
    /// AEGP_LayerStream `which` of the layer with id `layer`.
    Layer { layer: u32, which: i32 },
    /// AEGP_MaskStream `which` of the effect's layer's mask `index`.
    Mask { index: usize, which: i32 },
    /// The markers of the comp whose item is `comp`.
    CompMarkers { comp: u32 },
}

/// The stream handles given out and not disposed of: a plug-in passes others
/// too (what it left in a value a call did not fill), and AE goes on.
static LIVE: Mutex<Vec<usize>> = Mutex::new(Vec::new());

pub(super) fn new_stream(s: StreamRef) -> ae::AEGP_StreamRefH {
    let h: ae::AEGP_StreamRefH = Box::into_raw(Box::new(s)).cast();
    LIVE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(h as usize);
    h
}

fn live(h: ae::AEGP_StreamRefH) -> bool {
    !h.is_null()
        && LIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&(h as usize))
}

/// What stream handle `h` reads; `None` for one that is not a live handle.
///
/// # Safety
/// Called on the plug-in's handles only.
pub(super) unsafe fn stream(h: ae::AEGP_StreamRefH) -> Option<StreamRef> {
    // SAFETY: a live handle is a box from `new_stream`.
    live(h).then(|| unsafe { *h.cast::<StreamRef>() })
}

/// # Safety
/// Called while the plug-in runs a command.
unsafe fn frame<'a>() -> Option<&'a mut FrameCall> {
    // SAFETY: as the caller accepts.
    unsafe { running() }?.frame.as_mut()
}

/// A layer stream and its layer's keyframes.
pub(super) struct Keyed<'a> {
    pub frame: &'a FrameCall,
    pub layer: u32,
    pub which: i32,
    /// None of one that is not keyframed.
    pub keys: Option<&'a [(bae_model::Time, bae_model::Keyframe)]>,
}

/// The keyframes of layer stream `h`; `Err`: BAE did not send them, and is asked for
/// them. `None` for another stream.
///
/// # Safety
/// `h` is a stream the plug-in has, in a command.
pub(super) unsafe fn keyed<'a>(h: ae::AEGP_StreamRefH) -> Option<Result<Keyed<'a>, ae::A_Err>> {
    // SAFETY: as the caller accepts.
    let (Some(StreamRef::Layer { layer, which }), Some(frame)) =
        (unsafe { stream(h) }, unsafe { frame() })
    else {
        return None;
    };
    if !layer_has(frame, layer, which) {
        return None;
    }
    let slot = frame.slot(layer)?;
    let known = slot.keys.is_some()
        // It does not move at all.
        || which != MARKER && !slot.streams.iter().any(|s| s.which == which && s.animated);
    if !known {
        frame.want_layers(LayerDetail::Keys);
        return Some(Err(crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err)));
    }
    // SAFETY: the frame outlives the command, and its layers do not change in it.
    let frame: &'a FrameCall = unsafe { &*std::ptr::from_ref(frame) };
    let keys = frame.slot(layer)?.keys.as_ref();
    let keys = keys.and_then(|k| k.of(which)).map(|s| s.keys.as_slice());
    Some(Ok(Keyed {
        frame,
        layer,
        which,
        keys,
    }))
}

/// The markers of a marker stream.
pub(super) struct Marks {
    pub markers: Vec<Marker>,
    /// The layer whose they are, for its times; none: a comp's.
    layer: Option<LayerInfo>,
    /// Units of time to a second.
    scale: u32,
}

impl Marks {
    /// When `marker` is, in `mode`.
    pub fn time(&self, marker: &Marker, mode: ae::AEGP_LTimeMode) -> ae::A_Time {
        let t = marker.time.as_seconds();
        let t = match &self.layer {
            Some(layer) if super::in_comp(mode) => layer.to_comp(t),
            _ => t,
        };
        ae::A_Time {
            value: (t * f64::from(self.scale)).round() as ae::A_long,
            scale: self.scale as ae::A_u_long,
        }
    }
}

/// The markers of stream `h`; `None`: it is none of markers. `Err`: BAE is asked for them.
///
/// # Safety
/// `h` is a stream the plug-in has, in a command or the idle hook.
pub(super) unsafe fn marks(h: ae::AEGP_StreamRefH) -> Option<Result<Marks, ae::A_Err>> {
    // SAFETY: as the caller accepts.
    let (s, frame) = unsafe { (stream(h)?, frame()) };
    match (s, frame) {
        (
            StreamRef::Layer {
                which: MARKER,
                layer,
            },
            Some(_),
        ) => {
            // SAFETY: as the caller accepts.
            let keyed = match unsafe { keyed(h) }? {
                Ok(keyed) => keyed,
                Err(e) => return Some(Err(e)),
            };
            let markers = keyed.keys.unwrap_or_default().iter();
            let markers = markers.filter_map(|(_, k)| super::markers::of_key(&k.value));
            Some(Ok(Marks {
                markers: markers.collect(),
                layer: Some(keyed.frame.slot(layer)?.when.layer),
                scale: keyed.frame.when.at.scale,
            }))
        }
        (
            StreamRef::Layer {
                which: MARKER,
                layer,
            },
            None,
        ) => {
            let of = format!("app.project.layerByID({layer}).property('ADBE Marker')");
            let when = super::idle::when_of(layer)?;
            Some(super::idle::markers(&of).map(|markers| Marks {
                markers,
                layer: Some(when.layer),
                scale: when.at.scale,
            }))
        }
        (StreamRef::CompMarkers { comp }, Some(frame)) => {
            let own = frame.comp_info.as_ref().filter(|c| c.id == comp);
            let info = own.or_else(|| frame.nested_item(comp).map(|n| &n.info))?;
            Some(Ok(Marks {
                markers: info.markers.clone(),
                layer: None,
                scale: info.frame_rate[0].max(1),
            }))
        }
        (StreamRef::CompMarkers { comp }, None) => {
            let info = super::idle::comp(comp)?;
            let of = format!("{}.markerProperty", super::idle::comp_expr(comp));
            Some(super::idle::markers(&of).map(|markers| Marks {
                markers,
                layer: None,
                scale: info.frame_rate[0].max(1),
            }))
        }
        _ => None,
    }
}

/// AEGP_GetNewCompMarkerStream.
pub(super) unsafe extern "C" fn comp_markers(
    _: ae::AEGP_PluginID,
    comp: ae::AEGP_CompH,
    out: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and out value.
    match unsafe { (super::comp::info(comp), fresh(out)) } {
        (Some(info), Some(out)) => {
            *out = new_stream(StreamRef::CompMarkers { comp: info.id });
            ok()
        }
        _ => bad(),
    }
}

/// Layer seconds of layer `id` at `seconds` in `mode`.
fn slot_seconds(frame: &FrameCall, id: u32, mode: ae::AEGP_LTimeMode, seconds: f64) -> f64 {
    match frame.slot(id) {
        Some(slot) if super::in_comp(mode) => slot.when.layer.to_layer(seconds),
        _ => seconds,
    }
}

/// Comp seconds of the effect's comp when layer `id` of it is at `seconds` of its own;
/// `None` for a layer of a comp in it.
fn comp_seconds(frame: &FrameCall, id: u32, seconds: f64) -> Option<f64> {
    let slot = frame.slot(id)?;
    let outside = frame.nested_around(id).is_none();
    outside.then(|| slot.when.layer.to_comp(seconds))
}

/// Layer `id` when it is at `seconds` of its own, if BAE sent that; `what` is as now else.
fn slot_then<'a>(
    frame: &'a mut FrameCall,
    id: u32,
    seconds: f64,
    what: &'static str,
) -> Option<&'a crate::host::CompSlot> {
    match comp_seconds(frame, id, seconds) {
        Some(t) => frame.then_at(t, what)?.slot(id),
        None => {
            crate::gaps::as_now(what);
            None
        }
    }
}

/// [`has_stream`] of layer `id`.
fn layer_has(frame: &FrameCall, id: u32, which: i32) -> bool {
    (frame.slot(id)).is_some_and(|s| has_stream(s.when.layer.kind, which))
}

/// The streams of layer `id` (the effect's own among the comp's).
fn layer_streams(frame: &FrameCall, id: u32) -> Option<&[LayerStream]> {
    frame.slot(id).map(|s| s.streams.as_slice())
}

/// A text layer's Source Text, which is in its property tree; none for another
/// layer. `Err`: BAE sent no tree, and is asked for it.
pub(super) fn source_text(frame: &mut FrameCall, id: u32) -> Result<Option<StreamRef>, ae::A_Err> {
    let Some(slot) = frame
        .slot(id)
        .filter(|s| s.when.layer.kind == LayerKind::Text)
    else {
        return Ok(None);
    };
    if !slot.tree.is_sent() {
        frame.want_layers(LayerDetail::Trees);
        return Err(crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err));
    }
    let node = (slot.entries().iter()).position(|e| matches!(e.kind, StreamKind::Text));
    Ok(node.map(|index| StreamRef::Tree {
        layer: id,
        index: index as u32,
    }))
}

/// # Safety
/// `layer` is null or a layer handle the runner gave out (a `When`).
unsafe fn layer_id(layer: ae::AEGP_LayerH) -> Option<u32> {
    // SAFETY: as the caller accepts.
    unsafe { layer.cast::<When>().as_ref() }.map(|w| w.layer.id)
}

const OUTLINE: i32 = ae::AEGP_MaskStream_OUTLINE as i32;
const MASK_OPACITY: i32 = ae::AEGP_MaskStream_OPACITY as i32;
const MASK_FEATHER: i32 = ae::AEGP_MaskStream_FEATHER as i32;
const MASK_EXPANSION: i32 = ae::AEGP_MaskStream_EXPANSION as i32;

const AUDIO: i32 = ae::AEGP_LayerStream_AUDIO as i32;
const MARKER: i32 = ae::AEGP_LayerStream_MARKER as i32;
const TIME_REMAP: i32 = ae::AEGP_LayerStream_TIME_REMAP as i32;
const SOURCE_TEXT: i32 = ae::AEGP_LayerStream_SOURCE_TEXT as i32;

/// Whether a layer of `kind` has layer stream `which`: AE (26.2.1) says so of all that
/// such a layer may have, used or not. (Asked for another one, AE does not come back.)
fn has_stream(kind: LayerKind, which: i32) -> bool {
    let drawn = matches!(which, AUDIO | 22..=30 | 43..=48 | 59);
    matches!(which, 0..=4 | MARKER | 8..=10)
        || without_value(which)
        || match kind {
            LayerKind::Camera => matches!(which, 11..=15 | 32..=39),
            LayerKind::Light => matches!(which, 16..=21 | 28 | 40..=42 | 56..=58),
            LayerKind::Text => drawn || which == SOURCE_TEXT,
            LayerKind::Shape => drawn,
            LayerKind::Av | LayerKind::Model => drawn || which == TIME_REMAP,
        }
}

/// Those AE has no value of but in its ray tracer (bevels, extrusion, curvature), and
/// markers, whose value is not a number: it answers with error 3.
fn without_value(which: i32) -> bool {
    matches!(which, MARKER | 49..=55)
}

pub(super) fn layer_stream_type(which: i32) -> ae::AEGP_StreamType {
    (match which {
        0 | 1 | 10 => ae::AEGP_StreamType_ThreeD_SPATIAL,
        2 => ae::AEGP_StreamType_ThreeD,
        AUDIO => ae::AEGP_StreamType_TwoD,
        MARKER => ae::AEGP_StreamType_MARKER,
        SOURCE_TEXT => ae::AEGP_StreamType_TEXT_DOCUMENT,
        49..=55 => ae::AEGP_StreamType_NO_DATA,
        17 | 59 => ae::AEGP_StreamType_COLOR,
        _ => ae::AEGP_StreamType_OneD,
    }) as ae::AEGP_StreamType
}

/// AE's stream type of a property-tree node.
fn tree_stream_type(kind: StreamKind) -> ae::AEGP_StreamType {
    (match kind {
        StreamKind::NoData => ae::AEGP_StreamType_NO_DATA,
        StreamKind::OneD => ae::AEGP_StreamType_OneD,
        StreamKind::TwoD => ae::AEGP_StreamType_TwoD,
        StreamKind::TwoDSpatial => ae::AEGP_StreamType_TwoD_SPATIAL,
        StreamKind::ThreeD => ae::AEGP_StreamType_ThreeD,
        StreamKind::ThreeDSpatial => ae::AEGP_StreamType_ThreeD_SPATIAL,
        StreamKind::Color => ae::AEGP_StreamType_COLOR,
        StreamKind::Path => ae::AEGP_StreamType_MASK,
        StreamKind::Text => ae::AEGP_StreamType_TEXT_DOCUMENT,
        StreamKind::Marker => ae::AEGP_StreamType_MARKER,
        StreamKind::Mask => ae::AEGP_StreamType_MASK_ID,
        StreamKind::Layer => ae::AEGP_StreamType_LAYER_ID,
        StreamKind::Data => ae::AEGP_StreamType_ARB,
    }) as ae::AEGP_StreamType
}

/// A property-tree node's value, or why not.
fn tree_value(node: &TreeEntry) -> Result<ae::AEGP_StreamVal2, &'static str> {
    let v = node.value;
    Ok(match node.kind {
        StreamKind::OneD => ae::AEGP_StreamVal2 { one_d: v[0] },
        StreamKind::TwoD | StreamKind::TwoDSpatial => ae::AEGP_StreamVal2 {
            two_d: ae::AEGP_TwoDVal { x: v[0], y: v[1] },
        },
        StreamKind::ThreeD | StreamKind::ThreeDSpatial => ae::AEGP_StreamVal2 {
            three_d: ae::AEGP_ThreeDVal {
                x: v[0],
                y: v[1],
                z: v[2],
            },
        },
        StreamKind::Color => ae::AEGP_StreamVal2 {
            color: ae::AEGP_ColorVal {
                alphaF: v[0],
                redF: v[1],
                greenF: v[2],
                blueF: v[3],
            },
        },
        StreamKind::Path => ae::AEGP_StreamVal2 {
            mask: new_outline(node.path.as_ref().ok_or("that path")?),
        },
        StreamKind::Text => ae::AEGP_StreamVal2 {
            text_documentH: super::text::new_document(node.text.as_deref().unwrap_or("")),
        },
        // (No mask is number 0, and no layer.)
        StreamKind::Mask => ae::AEGP_StreamVal2 { mask_id: v[0] as _ },
        StreamKind::Layer => ae::AEGP_StreamVal2 {
            layer_id: v[0] as _,
        },
        // AE has nothing here either.
        StreamKind::Data => ae::AEGP_StreamVal2 {
            arbH: std::ptr::null_mut(),
        },
        StreamKind::NoData | StreamKind::Marker => {
            return Err("a value of a property without one");
        }
    })
}

/// The transform property layer stream `which` is, by AE match name: the
/// layer streams idle layers have (BAE's scripting reads and changes
/// transform properties).
fn idle_property(which: i32) -> Option<&'static str> {
    Some(match which {
        0 => "ADBE Anchor Point",
        1 => "ADBE Position",
        2 => "ADBE Scale",
        3 => "ADBE Rotate Z",
        4 => "ADBE Opacity",
        8 => "ADBE Rotate X",
        9 => "ADBE Rotate Y",
        10 => "ADBE Orientation",
        _ => return None,
    })
}

/// Whether idle layers have layer stream `which`.
fn has_idle(which: i32) -> bool {
    which == MARKER || idle_property(which).is_some()
}

/// Runs the ExtendScript `body` in idle time with `p` the property of
/// layer `layer`'s stream `which` (`l` the layer, `j` writing JSON): what
/// it returns.
fn on_property(layer: u32, which: i32, body: &str) -> Result<String, ae::A_Err> {
    let Some(name) = idle_property(which) else {
        return Err(not_given("that layer stream in idle time"));
    };
    super::idle::run(&format!(
        "(function () {{ {} var l = app.project.layerByID({layer}); \
         if (!l) throw new Error('the layer is gone'); \
         var p = l.property('ADBE Transform Group').property('{name}'); {body} }})()",
        super::idle::TO_JSON
    ))
}

/// Layer `layer`'s stream `which` at `t` (in `mode`), in idle time.
fn idle_value(
    layer: u32,
    which: i32,
    mode: ae::AEGP_LTimeMode,
    t: &ae::A_Time,
    pre_expression: ae::A_Boolean,
) -> Result<ae::AEGP_StreamVal2, ae::A_Err> {
    let seconds = f64::from(t.value) / f64::from(t.scale.max(1));
    let comp = if mode == ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode {
        format!("l.startTime + {seconds} * l.stretch / 100")
    } else {
        seconds.to_string()
    };
    let body = format!(
        "return j([].concat(p.valueAtTime({comp}, {})));",
        pre_expression != 0
    );
    let text = on_property(layer, which, &body)?;
    let v: Vec<f64> = serde_json::from_str(&text)
        .map_err(|_| crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err))?;
    let mut value = [0.0; 4];
    for (to, from) in value.iter_mut().zip(v) {
        *to = from;
    }
    Ok(layer_value(which, &value))
}

/// Units of layer stream `which`: % for percentages, ° for angles.
fn layer_units(which: i32) -> &'static str {
    match which {
        2 | 4 | 16 | 19 | 20 | 24..=27 | 29 | 30 | 43 | 46 => "%",
        3 | 8 | 9 | 10 | 18 | 33 => "°",
        _ => "",
    }
}

/// Layer stream `which` can only hold its value between keyframes.
fn layer_hold_only(which: i32) -> bool {
    [22, 23, 28, 32, 56].contains(&which)
}

pub(super) fn param_stream_type(def: &ae::PF_ParamDef) -> ae::AEGP_StreamType {
    let t = def.param_type;
    let one_d = [
        ae::PF_Param_SLIDER,
        ae::PF_Param_FIX_SLIDER,
        ae::PF_Param_FLOAT_SLIDER,
        ae::PF_Param_ANGLE,
        ae::PF_Param_CHECKBOX,
        ae::PF_Param_POPUP,
    ];
    (if one_d.contains(&t) {
        ae::AEGP_StreamType_OneD
    } else if t == ae::PF_Param_COLOR {
        ae::AEGP_StreamType_COLOR
    } else if t == ae::PF_Param_POINT {
        ae::AEGP_StreamType_TwoD_SPATIAL
    } else if t == ae::PF_Param_POINT_3D {
        ae::AEGP_StreamType_ThreeD_SPATIAL
    } else if t == ae::PF_Param_ARBITRARY_DATA {
        ae::AEGP_StreamType_ARB
    } else if t == ae::PF_Param_LAYER {
        ae::AEGP_StreamType_LAYER_ID
    } else if t == ae::PF_Param_PATH {
        ae::AEGP_StreamType_MASK_ID
    } else {
        ae::AEGP_StreamType_NO_DATA
    }) as ae::AEGP_StreamType
}

/// The stream's type.
fn stream_type_of(frame: &FrameCall, s: StreamRef) -> Option<ae::AEGP_StreamType> {
    Some(match s {
        StreamRef::Param(i) => param_stream_type(frame.defs.get(i)?),
        StreamRef::Tree { layer, index } => {
            tree_stream_type(super::dynamic::entry(frame, layer, index)?.kind)
        }
        StreamRef::Layer { which, .. } => layer_stream_type(which),
        StreamRef::Mask { which: OUTLINE, .. } => ae::AEGP_StreamType_MASK as ae::AEGP_StreamType,
        StreamRef::Mask {
            which: MASK_FEATHER,
            ..
        } => ae::AEGP_StreamType_TwoD as ae::AEGP_StreamType,
        StreamRef::Mask { .. } => ae::AEGP_StreamType_OneD as ae::AEGP_StreamType,
        StreamRef::CompMarkers { .. } => ae::AEGP_StreamType_MARKER as ae::AEGP_StreamType,
    })
}

/// A parameter's value as a stream's, points in full-resolution layer
/// pixels, a layer parameter's the id of `layer` (or of the effect's own
/// when it defaults to it, else 0); `None` for kinds whose values are not
/// given yet.
pub(super) fn param_value(
    def: &ae::PF_ParamDef,
    when: &When,
    layer: Option<u32>,
) -> Option<ae::AEGP_StreamVal2> {
    let t = def.param_type;
    let fixed = |v: ae::PF_Fixed| f64::from(v) / 65536.0;
    let one = |v: f64| ae::AEGP_StreamVal2 { one_d: v };
    let u = &def.u;
    // SAFETY: each arm reads the union member of the definition's type.
    unsafe {
        Some(match t {
            x if x == ae::PF_Param_SLIDER => one(f64::from(u.sd.value)),
            x if x == ae::PF_Param_FIX_SLIDER => one(fixed(u.fd.value)),
            x if x == ae::PF_Param_FLOAT_SLIDER => one(u.fs_d.value),
            x if x == ae::PF_Param_ANGLE => one(fixed(u.ad.value)),
            x if x == ae::PF_Param_CHECKBOX => one(f64::from(u.bd.value)),
            x if x == ae::PF_Param_POPUP => one(f64::from(u.pd.value)),
            x if x == ae::PF_Param_COLOR => {
                let c = u.cd.value;
                let f = |v: u8| f64::from(v) / 255.0;
                ae::AEGP_StreamVal2 {
                    color: ae::AEGP_ColorVal {
                        alphaF: f(c.alpha),
                        redF: f(c.red),
                        greenF: f(c.green),
                        blueF: f(c.blue),
                    },
                }
            }
            x if x == ae::PF_Param_POINT => ae::AEGP_StreamVal2 {
                two_d: ae::AEGP_TwoDVal {
                    x: fixed(u.td.x_value) / when.scale,
                    y: fixed(u.td.y_value) / when.scale,
                },
            },
            x if x == ae::PF_Param_LAYER => ae::AEGP_StreamVal2 {
                layer_id: match layer {
                    Some(id) => id as ae::AEGP_LayerIDVal,
                    None if u.ld.dephault == ae::PF_LayerDefault_MYSELF as ae::A_long => {
                        when.layer.id as ae::AEGP_LayerIDVal
                    }
                    None => 0,
                },
            },
            x if x == ae::PF_Param_PATH => ae::AEGP_StreamVal2 {
                mask_id: u.path_d.path_id as ae::AEGP_MaskIDVal,
            },
            x if x == ae::PF_Param_POINT_3D => ae::AEGP_StreamVal2 {
                three_d: ae::AEGP_ThreeDVal {
                    x: u.point3d_d.x_value / when.scale,
                    y: u.point3d_d.y_value / when.scale,
                    z: u.point3d_d.z_value / when.scale,
                },
            },
            _ => return None,
        })
    }
}

/// Parameter `index`'s value at layer seconds `t` (`None`: not known).
pub(super) fn param_value_at(
    frame: &FrameCall,
    index: usize,
    t: f64,
) -> Option<ae::AEGP_StreamVal2> {
    let eps = 0.5 * f64::from(frame.when.at.step.abs()) / f64::from(frame.when.at.scale.max(1));
    let def = frame.def_at(index, t, eps)?;
    param_value(&def, &frame.when, frame.layer_id(index))
}

pub(super) fn layer_value(which: i32, v: &[f64; 4]) -> ae::AEGP_StreamVal2 {
    match layer_stream_type(which) as u32 {
        t if t == ae::AEGP_StreamType_ThreeD_SPATIAL as u32
            || t == ae::AEGP_StreamType_ThreeD as u32 =>
        {
            ae::AEGP_StreamVal2 {
                three_d: ae::AEGP_ThreeDVal {
                    x: v[0],
                    y: v[1],
                    z: v[2],
                },
            }
        }
        t if t == ae::AEGP_StreamType_TwoD as u32 => ae::AEGP_StreamVal2 {
            two_d: ae::AEGP_TwoDVal { x: v[0], y: v[1] },
        },
        t if t == ae::AEGP_StreamType_COLOR as u32 => ae::AEGP_StreamVal2 {
            color: ae::AEGP_ColorVal {
                alphaF: v[0],
                redF: v[1],
                greenF: v[2],
                blueF: v[3],
            },
        },
        // (Nothing else in the rest of it, as in AE.)
        _ => ae::AEGP_StreamVal2 {
            three_d: ae::AEGP_ThreeDVal {
                x: v[0],
                y: 0.0,
                z: 0.0,
            },
        },
    }
}

/// What BAE did not say of layer `id`, for people.
fn missing(id: u32, which: i32) -> Cow<'static, str> {
    let name = layer_stream_name(which);
    format!("stream {which} ({name}) of layer {id}").into()
}

/// A stream's value at `t` (in `mode`), or why not.
fn value_at(
    frame: &mut FrameCall,
    s: StreamRef,
    mode: ae::AEGP_LTimeMode,
    t: &ae::A_Time,
    pre_expression: bool,
) -> Result<ae::AEGP_StreamVal2, Cow<'static, str>> {
    let now = is_now(&frame.when, mode, t);
    match s {
        StreamRef::Param(i) => {
            let seconds = f64::from(t.value) / f64::from(t.scale.max(1));
            let layer_t = if mode == ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode {
                seconds
            } else {
                layer_seconds(
                    &frame.when,
                    ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode,
                    seconds,
                )
            };
            let value = if now {
                frame
                    .defs
                    .get(i)
                    .and_then(|d| param_value(d, &frame.when, frame.layer_id(i)))
            } else {
                param_value_at(frame, i, layer_t)
            };
            Ok(value.ok_or("a parameter's value at another time")?)
        }
        StreamRef::Layer { layer, which } => {
            let moves = |s: &LayerStream| s.which == which && s.animated;
            if layer_streams(frame, layer).is_some_and(|s| s.iter().any(moves)) {
                frame.tells_of_now();
            }
            let streams =
                layer_streams(frame, layer).ok_or("streams of a layer BAE did not send")?;
            let Some(st) = streams.iter().find(|x| x.which == which) else {
                // A layer whose time is not remapped has a value all the same.
                if which == TIME_REMAP && !streams.is_empty() {
                    return Ok(layer_value(which, &[0.0; 4]));
                }
                return Err(missing(layer, which));
            };
            // (In layer time: of that layer, not of the effect's.)
            let seconds = f64::from(t.value) / f64::from(t.scale.max(1));
            let asked = slot_seconds(frame, layer, mode, seconds);
            let comp = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
            let current = slot_seconds(frame, layer, comp, frame.when.comp_seconds());
            let now = (asked - current).abs() <= 0.5 / f64::from(t.scale.max(1));
            let sent = frame.slot(layer).is_some_and(|s| s.keys.is_some());
            if let Some(e) = st.expression.as_ref().filter(|_| !pre_expression) {
                // (Before BAE says it, and when it fails: what it starts from.)
                let mut value = e.value.unwrap_or(st.value);
                if !now {
                    // It is known for the frame's time only: as far from what it starts
                    // from at another time as now.
                    let keys = frame.slot(layer).and_then(|s| s.keys.as_ref());
                    if let Some(then) = keys.and_then(|k| k.at(which, asked)) {
                        for (v, (then, now)) in value.iter_mut().zip(then.iter().zip(&st.value)) {
                            *v += then - now;
                        }
                    }
                }
                if !sent {
                    // The frame is drawn again with what it gives.
                    frame.want_layers(LayerDetail::Keys);
                } else if !now {
                    let then = slot_then(frame, layer, asked, "an expression of a layer's");
                    let then = then.and_then(|s| s.streams.iter().find(|x| x.which == which));
                    if let Some(v) = then.and_then(|x| x.expression.as_ref()?.value) {
                        return Ok(layer_value(which, &v));
                    }
                }
                return Ok(layer_value(which, &value));
            }
            if !now
                && let Some(keys) = &frame.slot(layer).and_then(|s| s.keys.clone())
                && let Some(value) = keys.at(which, asked)
            {
                return Ok(layer_value(which, &value));
            }
            let value = layer_value(which, &st.value);
            if !now && st.animated {
                // The frame is drawn again with its keyframes. (With an expression on what
                // does not move they say nothing.)
                if !sent {
                    frame.want_layers(LayerDetail::Keys);
                }
            }
            Ok(value)
        }
        StreamRef::Tree { layer, index } => {
            if super::dynamic::entry(frame, layer, index).is_some_and(|e| e.animated) {
                frame.tells_of_now();
            }
            let e = super::dynamic::entry(frame, layer, index).ok_or("that property")?;
            let value = tree_value(e)?;
            if e.animated {
                // (In layer time: of that layer, not of the effect's.)
                let seconds = f64::from(t.value) / f64::from(t.scale.max(1));
                let asked = slot_seconds(frame, layer, mode, seconds);
                let comp = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
                let current = slot_seconds(frame, layer, comp, frame.when.comp_seconds());
                if (asked - current).abs() > 0.5 / f64::from(t.scale.max(1))
                    && let Some(then) = slot_then(frame, layer, asked, "an animated property")
                    && let Some(e) = then.entries().get(index as usize)
                {
                    return Ok(tree_value(e)?);
                }
            }
            Ok(value)
        }
        StreamRef::Mask { index, which } => {
            let mut then = None;
            if !now && frame.masks_move {
                let seconds = f64::from(t.value) / f64::from(t.scale.max(1));
                let t = match super::in_comp(mode) {
                    true => seconds,
                    false => frame.when.layer.to_comp(seconds),
                };
                let at = frame.then_at(t, "a mask");
                then = at.and_then(|m| m.masks.get(index)).cloned();
            }
            let m = then.as_ref().or(frame.masks.get(index));
            let m = m.ok_or("that mask")?;
            Ok(match which {
                OUTLINE => ae::AEGP_StreamVal2 {
                    mask: new_outline(m),
                },
                MASK_OPACITY => ae::AEGP_StreamVal2 { one_d: m.opacity },
                MASK_FEATHER => ae::AEGP_StreamVal2 {
                    two_d: ae::AEGP_TwoDVal {
                        x: m.feather[0],
                        y: m.feather[1],
                    },
                },
                _ => ae::AEGP_StreamVal2 { one_d: m.expansion },
            })
        }
        StreamRef::CompMarkers { .. } => Err("a marker".into()),
    }
}

/// Fails as unsupported (BAE does not give it yet), reported.
fn not_given(what: &str) -> ae::A_Err {
    // SAFETY: called in a command or idle hook.
    match unsafe { running() } {
        Some(call) => crate::host::unsupported(call, what),
        None => {
            eprintln!("bae-aex-runner: BAE does not give {what} in idle time yet");
            crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err)
        }
    }
}

/// Changes to streams: AE refuses them while a frame renders, and BAE has
/// no streams outside renders.
fn no_change() -> ae::A_Err {
    // SAFETY: called in a command or idle hook.
    match unsafe { running() } {
        Some(_) => locked(),
        None => bad(),
    }
}

// ---------------------------------------------------------------- functions

/// AEGP_IsStreamLegal: the layer has that stream.
unsafe extern "C" fn is_legal(
    layer: ae::AEGP_LayerH,
    which: ae::AEGP_LayerStream,
    legal: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and
    // out value.
    let (frame, Some(id), Some(out)) = (unsafe { frame() }, unsafe { layer_id(layer) }, unsafe {
        fresh(legal)
    }) else {
        return bad();
    };
    let which = which as i32;
    let has = match frame {
        Some(frame) => layer_has(frame, id, which),
        None => super::idle::layer(layer).is_some() && has_idle(which),
    };
    *out = ae::A_Boolean::from(has);
    ok()
}

/// AEGP_CanVaryOverTime.
unsafe extern "C" fn can_vary(h: ae::AEGP_StreamRefH, out: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and
    // out value.
    let (frame, Some(s), Some(out)) = (unsafe { frame() }, unsafe { stream(h) }, unsafe {
        fresh(out)
    }) else {
        return bad();
    };
    let vary = match (s, frame) {
        (StreamRef::Param(i), Some(frame)) => frame
            .defs
            .get(i)
            .is_some_and(|d| ![ae::PF_Param_LAYER, ae::PF_Param_NO_DATA].contains(&d.param_type)),
        (StreamRef::Param(_), None) => return bad(),
        (StreamRef::Layer { which, .. }, _) => !matches!(which, 22 | 23 | 28 | 49..=56),
        (StreamRef::Tree { layer, index }, Some(frame)) => {
            super::dynamic::entry(frame, layer, index).is_some_and(|e| e.varies)
        }
        _ => true,
    };
    *out = ae::A_Boolean::from(vary);
    ok()
}

/// AEGP_GetValidInterpolations.
unsafe extern "C" fn interpolations(
    h: ae::AEGP_StreamRefH,
    out: *mut ae::AEGP_KeyInterpolationMask,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and
    // out value.
    let (frame, Some(s), Some(out)) = (unsafe { frame() }, unsafe { stream(h) }, unsafe {
        fresh(out)
    }) else {
        return bad();
    };
    let hold_only = match s {
        StreamRef::Param(i) => frame.is_some_and(|frame| {
            frame.defs.get(i).is_some_and(|d| {
                [
                    ae::PF_Param_CHECKBOX,
                    ae::PF_Param_POPUP,
                    ae::PF_Param_LAYER,
                    ae::PF_Param_ARBITRARY_DATA,
                ]
                .contains(&d.param_type)
            })
        }),
        StreamRef::Layer { which, .. } => layer_hold_only(which),
        StreamRef::Tree { layer, index } => {
            let entry = frame.and_then(|f| super::dynamic::entry(f, layer, index));
            let Some(entry) = entry else {
                return bad();
            };
            *out = entry.interpolations as ae::AEGP_KeyInterpolationMask;
            return ok();
        }
        StreamRef::Mask { .. } | StreamRef::CompMarkers { .. } => false,
    };
    let all =
        ae::AEGP_KeyInterpMask_LINEAR | ae::AEGP_KeyInterpMask_BEZIER | ae::AEGP_KeyInterpMask_HOLD;
    *out = (if hold_only {
        ae::AEGP_KeyInterpMask_HOLD
    } else {
        all
    }) as ae::AEGP_KeyInterpolationMask;
    ok()
}

/// AEGP_GetNewLayerStream.
unsafe extern "C" fn new_layer_stream(
    _: ae::AEGP_PluginID,
    layer: ae::AEGP_LayerH,
    which: ae::AEGP_LayerStream,
    out: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and
    // out value.
    let (frame, Some(id), Some(out)) = (unsafe { frame() }, unsafe { layer_id(layer) }, unsafe {
        fresh(out)
    }) else {
        return bad();
    };
    let which = which as i32;
    let has = match frame {
        Some(frame) if which == SOURCE_TEXT => match source_text(frame, id) {
            Ok(Some(text)) => {
                *out = new_stream(text);
                return ok();
            }
            Ok(None) => false,
            Err(e) => return e,
        },
        Some(frame) => layer_has(frame, id, which),
        None => super::idle::layer(layer).is_some() && has_idle(which),
    };
    if !has {
        return not_given(&missing(id, which));
    }
    *out = new_stream(StreamRef::Layer { layer: id, which });
    ok()
}

/// Effect `place` of `layer` in the tree BAE sent; BAE is to send it otherwise.
fn of_effect(frame: &mut FrameCall, layer: u32, place: u32) -> Option<&TreeEntry> {
    if dynamic::tree(frame, layer).is_none_or(<[TreeEntry]>::is_empty) {
        frame.want_layers(LayerDetail::Trees);
        return None;
    }
    dynamic::effect_node(frame, layer, place)
}

/// AEGP_GetEffectNumParamStreams: the effect's parameters, the input layer
/// included.
unsafe extern "C" fn effect_streams(
    effect: ae::AEGP_EffectRefH,
    count: *mut ae::A_long,
) -> ae::A_Err {
    // SAFETY: a handle the runner gave out, in a command; the out value.
    if let Some((layer, place)) = unsafe { super::another_effect(effect) } {
        // SAFETY: as above.
        let frame = unsafe { frame() };
        let node = frame.and_then(|f| of_effect(f, layer, place));
        let n = node.map(dynamic::parameter_count);
        // SAFETY: the plug-in's out value.
        return match (n, unsafe { fresh(count) }) {
            (Some(n), Some(out)) => {
                *out = n as ae::A_long;
                ok()
            }
            _ => bad(),
        };
    }
    // SAFETY: as above.
    match unsafe {
        (
            own_effect(effect).and_then(|c| c.frame.as_ref()),
            fresh(count),
        )
    } {
        (Some(frame), Some(out)) => {
            *out = frame.defs.len() as ae::A_long;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetNewEffectStreamByIndex.
unsafe extern "C" fn effect_stream(
    _: ae::AEGP_PluginID,
    effect: ae::AEGP_EffectRefH,
    index: ae::PF_ParamIndex,
    out: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: as in `effect_streams`.
    if let Some((layer, place)) = unsafe { super::another_effect(effect) } {
        // SAFETY: as above.
        let (Some(frame), Some(out)) = (unsafe { frame() }, unsafe { fresh(out) }) else {
            return bad();
        };
        if of_effect(frame, layer, place).is_none() {
            return bad();
        }
        let i = usize::try_from(index).ok().filter(|i| *i > 0);
        let node = i.and_then(|i| dynamic::parameter_node(frame, layer, place, i));
        return match node {
            Some(index) => {
                *out = new_stream(StreamRef::Tree { layer, index });
                ok()
            }
            None => crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err),
        };
    }
    // SAFETY: as above.
    match unsafe {
        (
            own_effect(effect).and_then(|c| c.frame.as_ref()),
            fresh(out),
        )
    } {
        (Some(frame), Some(out)) if (1..frame.defs.len() as ae::PF_ParamIndex).contains(&index) => {
            *out = new_stream(StreamRef::Param(index as usize));
            ok()
        }
        // (AE has no stream for parameter 0, the layer itself.)
        (Some(_), Some(_)) => crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err),
        _ => bad(),
    }
}

/// AEGP_GetNewMaskStream.
unsafe extern "C" fn new_mask_stream(
    _: ae::AEGP_PluginID,
    m: ae::AEGP_MaskRefH,
    which: ae::AEGP_MaskStream,
    out: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: the plug-in's mask handle and out value, in a command.
    match unsafe { (mask(m), fresh(out)) } {
        (Some((index, _)), Some(out)) if (OUTLINE..=MASK_EXPANSION).contains(&(which as i32)) => {
            *out = new_stream(StreamRef::Mask {
                index,
                which: which as i32,
            });
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_DisposeStream.
unsafe extern "C" fn dispose_stream(h: ae::AEGP_StreamRefH) -> ae::A_Err {
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(at) = live.iter().position(|l| *l == h as usize) else {
        return bad();
    };
    live.swap_remove(at);
    // SAFETY: a live handle is a box from `new_stream`, disposed of once.
    drop(unsafe { Box::from_raw(h.cast::<StreamRef>()) });
    ok()
}

/// A layer stream's English name.
fn layer_stream_name(which: i32) -> &'static str {
    match which {
        0 => "Anchor Point",
        1 => "Position",
        2 => "Scale",
        3 => "Z Rotation",
        4 => "Opacity",
        AUDIO => "Audio Levels",
        MARKER => "Marker",
        7 => "Time Remap",
        8 => "X Rotation",
        9 => "Y Rotation",
        10 => "Orientation",
        11 => "Zoom",
        12 => "Depth of Field",
        13 => "Focus Distance",
        14 => "Aperture",
        15 => "Blur Level",
        16 => "Intensity",
        17 => "Color",
        18 => "Cone Angle",
        19 => "Cone Feather",
        20 => "Shadow Darkness",
        21 => "Shadow Diffusion",
        22 => "Accepts Shadows",
        23 => "Accepts Lights",
        24 => "Ambient",
        25 => "Diffuse",
        26 => "Specular Intensity",
        27 => "Specular Shininess",
        28 => "Casts Shadows",
        29 => "Light Transmission",
        30 => "Metal",
        32 => "Iris Shape",
        33 => "Iris Rotation",
        34 => "Iris Roundness",
        35 => "Iris Aspect Ratio",
        36 => "Iris Diffraction Fringe",
        37 => "Highlight Gain",
        38 => "Highlight Threshold",
        39 => "Highlight Saturation",
        40 => "Falloff",
        41 => "Radius",
        42 => "Falloff Distance",
        43 => "Reflection Intensity",
        44 => "Reflection Sharpness",
        45 => "Reflection Rolloff",
        46 => "Transparency",
        47 => "Transparency Rolloff",
        48 => "Index of Refraction",
        56 => "Background Visible",
        57 => "Background Opacity",
        58 => "Background Blur",
        59 => "Shadow Color",
        _ => "",
    }
}

/// AEGP_GetStreamName: as a UTF-16 memory handle.
unsafe extern "C" fn stream_name(
    _: ae::AEGP_PluginID,
    h: ae::AEGP_StreamRefH,
    _: ae::A_Boolean,
    out: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and
    // out value.
    let (frame, Some(s), Some(out)) = (unsafe { frame() }, unsafe { stream(h) }, unsafe {
        fresh(out)
    }) else {
        return bad();
    };
    let name = match s {
        StreamRef::Param(i) => match frame.and_then(|f| f.defs.get(i)) {
            Some(d) => crate::host::c_text(&d.name_do_not_use_directly),
            None => return bad(),
        },
        StreamRef::Tree { layer, index } => {
            match frame.and_then(|f| super::dynamic::entry(f, layer, index)) {
                Some(e) => e.name.to_string(),
                None => return bad(),
            }
        }
        StreamRef::Layer { which, .. } => layer_stream_name(which).to_owned(),
        StreamRef::Mask { which, .. } => match which {
            OUTLINE => "Mask Path",
            MASK_OPACITY => "Mask Opacity",
            MASK_FEATHER => "Mask Feather",
            _ => "Mask Expansion",
        }
        .to_owned(),
        StreamRef::CompMarkers { .. } => layer_stream_name(MARKER).to_owned(),
    };
    *out = utf16_handle(&name);
    ok()
}

/// AEGP_GetStreamUnitsText: % for percentages, ° for angles.
unsafe extern "C" fn units_text(
    h: ae::AEGP_StreamRefH,
    _: ae::A_Boolean,
    units: *mut ae::A_char,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle.
    let (frame, Some(s)) = (unsafe { frame() }, unsafe { stream(h) }) else {
        return bad();
    };
    if units.is_null() {
        return bad();
    }
    let text = match s {
        StreamRef::Param(i) => match frame.and_then(|f| f.defs.get(i)) {
            Some(d) if d.param_type == ae::PF_Param_ANGLE => "°",
            _ => "",
        },
        StreamRef::Layer { which, .. } => layer_units(which),
        StreamRef::Tree { layer, index } => frame
            .and_then(|f| super::dynamic::entry(f, layer, index))
            .map_or("", |e| e.units),
        StreamRef::Mask {
            which: MASK_OPACITY,
            ..
        } => "%",
        StreamRef::Mask { .. } | StreamRef::CompMarkers { .. } => "",
    };
    let room = ae::AEGP_MAX_STREAM_UNITS_SIZE as usize;
    let bytes = crate::host::platform_text_in(text, room);
    // SAFETY: the plug-in's buffer holds AEGP_MAX_STREAM_UNITS_SIZE + 1 bytes.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), units.cast(), bytes.len()) };
    ok()
}

/// AEGP_GetStreamProperties: spatial streams, and the ranges sliders and
/// percentages have.
unsafe extern "C" fn properties(
    h: ae::AEGP_StreamRefH,
    flags: *mut ae::AEGP_StreamFlags,
    min: *mut ae::A_FpLong,
    max: *mut ae::A_FpLong,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and
    // out values.
    let (frame, Some(s), Some(out)) = (unsafe { frame() }, unsafe { stream(h) }, unsafe {
        flags.as_mut()
    }) else {
        return bad();
    };
    let spatial = ae::AEGP_StreamFlag_IS_SPATIAL as ae::AEGP_StreamFlags;
    let (f, range): (ae::AEGP_StreamFlags, Option<(f64, f64)>) = match s {
        StreamRef::Param(i) => {
            let Some(d) = frame.and_then(|f| f.defs.get(i)) else {
                return bad();
            };
            let t = d.param_type;
            // SAFETY: each arm reads the union member of the definition's type.
            unsafe {
                if t == ae::PF_Param_SLIDER {
                    (
                        0,
                        Some((f64::from(d.u.sd.valid_min), f64::from(d.u.sd.valid_max))),
                    )
                } else if t == ae::PF_Param_FLOAT_SLIDER {
                    (
                        0,
                        Some((f64::from(d.u.fs_d.valid_min), f64::from(d.u.fs_d.valid_max))),
                    )
                } else if t == ae::PF_Param_FIX_SLIDER {
                    let fx = |v: ae::PF_Fixed| f64::from(v) / 65536.0;
                    (0, Some((fx(d.u.fd.valid_min), fx(d.u.fd.valid_max))))
                } else if t == ae::PF_Param_POINT || t == ae::PF_Param_POINT_3D {
                    (spatial, None)
                } else {
                    (0, None)
                }
            }
        }
        StreamRef::Tree { layer, index } => {
            match frame.and_then(|f| super::dynamic::entry(f, layer, index)) {
                Some(TreeEntry {
                    range: Some((f, least, most)),
                    ..
                }) => {
                    let limits = ae::AEGP_StreamFlag_HAS_MIN | ae::AEGP_StreamFlag_HAS_MAX;
                    let limited = f & limits as u32 != 0;
                    let limits = limited.then_some((*least, *most));
                    (*f as ae::AEGP_StreamFlags, limits)
                }
                Some(e)
                    if matches!(e.kind, StreamKind::TwoDSpatial | StreamKind::ThreeDSpatial) =>
                {
                    (spatial, None)
                }
                Some(_) => (0, None),
                None => return bad(),
            }
        }
        StreamRef::Layer { which: 0 | 1, .. } => (spatial, None),
        StreamRef::Layer { which: 4, .. } => (0, Some((0.0, 100.0))),
        StreamRef::Layer { .. } => (0, None),
        StreamRef::Mask {
            which: MASK_OPACITY,
            ..
        } => (0, Some((0.0, 100.0))),
        StreamRef::Mask { .. } | StreamRef::CompMarkers { .. } => (0, None),
    };
    let has = (ae::AEGP_StreamFlag_HAS_MIN | ae::AEGP_StreamFlag_HAS_MAX) as ae::AEGP_StreamFlags;
    *out = f | if range.is_some() { has } else { 0 };
    if let Some((lo, hi)) = range {
        // SAFETY: the plug-in's optional out values.
        unsafe {
            if let Some(m) = min.as_mut() {
                *m = lo;
            }
            if let Some(m) = max.as_mut() {
                *m = hi;
            }
        }
    }
    ok()
}

/// AEGP_IsStreamTimevarying.
unsafe extern "C" fn is_timevarying(h: ae::AEGP_StreamRefH, out: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and
    // out value.
    let (frame, Some(s), Some(out)) = (unsafe { frame() }, unsafe { stream(h) }, unsafe {
        fresh(out)
    }) else {
        return bad();
    };
    let varying = match (s, frame) {
        (StreamRef::Param(i), Some(frame)) => i
            .checked_sub(1)
            .is_some_and(|p| frame.animation.params.iter().any(|k| k.param as usize == p)),
        (StreamRef::Layer { which: MARKER, .. } | StreamRef::CompMarkers { .. }, _) => {
            // SAFETY: a stream of the plug-in's, in a command or idle hook.
            match unsafe { marks(h) } {
                Some(Ok(m)) => !m.markers.is_empty(),
                Some(Err(e)) => return e,
                None => false,
            }
        }
        (StreamRef::Layer { layer, which }, Some(frame)) => layer_streams(frame, layer)
            .and_then(|st| st.iter().find(|x| x.which == which))
            .is_some_and(|x| x.animated),
        (StreamRef::Layer { layer, which }, None) => {
            let body = "return p.numKeys > 0 || (p.expressionEnabled && p.expression !== '');";
            match on_property(layer, which, body) {
                Ok(t) => t.trim() == "true",
                Err(e) => return e,
            }
        }
        (StreamRef::Tree { layer, index }, Some(frame)) => {
            let Some(tree) = super::dynamic::tree(frame, layer) else {
                return bad();
            };
            // A group varies when anything in it does.
            let mut stack = vec![index];
            let mut any = false;
            while let Some(i) = stack.pop() {
                let Some(e) = tree.get(i as usize) else {
                    return bad();
                };
                any |= e.animated;
                stack.extend(&e.children);
            }
            any
        }
        (StreamRef::Mask { .. }, _) => false,
        (StreamRef::Param(_) | StreamRef::Tree { .. }, None) => return bad(),
    };
    *out = ae::A_Boolean::from(varying);
    ok()
}

/// AEGP_GetStreamType.
unsafe extern "C" fn stream_type(
    h: ae::AEGP_StreamRefH,
    out: *mut ae::AEGP_StreamType,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and
    // out value.
    let (frame, Some(s), Some(out)) = (unsafe { frame() }, unsafe { stream(h) }, unsafe {
        fresh(out)
    }) else {
        return bad();
    };
    let ty = match (s, frame) {
        (StreamRef::Layer { which, .. }, None) => Some(layer_stream_type(which)),
        (StreamRef::CompMarkers { .. }, _) => Some(layer_stream_type(MARKER)),
        (_, None) => None,
        (s, Some(frame)) => stream_type_of(frame, s),
    };
    match ty {
        Some(t) => {
            *out = t;
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetNewStreamValue.
unsafe extern "C" fn new_value(
    _: ae::AEGP_PluginID,
    h: ae::AEGP_StreamRefH,
    mode: ae::AEGP_LTimeMode,
    time: *const ae::A_Time,
    pre_expression: ae::A_Boolean,
    value: *mut ae::AEGP_StreamValue2,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle, time
    // and out value.
    let (frame, Some(s), Some(t), Some(out)) = (
        unsafe { frame() },
        unsafe { stream(h) },
        unsafe { time.as_ref() },
        unsafe { value.as_mut() },
    ) else {
        return bad();
    };
    // Markers have a value at their keyframes only.
    if matches!(
        s,
        StreamRef::Layer { which: MARKER, .. } | StreamRef::CompMarkers { .. }
    ) {
        return crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err);
    }
    let Some(frame) = frame else {
        let StreamRef::Layer { layer, which } = s else {
            return bad();
        };
        return match idle_value(layer, which, mode, t, pre_expression) {
            Ok(val) => {
                *out = ae::AEGP_StreamValue2 { streamH: h, val };
                ok()
            }
            Err(e) => e,
        };
    };
    // Arbitrary data: AE 26.2.1 answers with an empty value (no handle), at
    // any time, keyframed or not; disposing of it does nothing.
    if let StreamRef::Param(i) = s
        && frame
            .defs
            .get(i)
            .is_some_and(|d| d.param_type == ae::PF_Param_ARBITRARY_DATA)
    {
        *out = ae::AEGP_StreamValue2 {
            streamH: h,
            // SAFETY: all-zero is a valid AEGP_StreamVal2 (a null handle).
            val: unsafe { std::mem::zeroed() },
        };
        return ok();
    }
    // Markers, gradients: a value that is no number. AE says error 3 for a layer's.
    if let StreamRef::Tree { layer, index } = s
        && let Some(e) = super::dynamic::entry(frame, layer, index)
        && matches!(e.kind, StreamKind::NoData | StreamKind::Marker)
    {
        return crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err);
    }
    match value_at(frame, s, mode, t, pre_expression != 0) {
        Ok(val) => {
            *out = ae::AEGP_StreamValue2 { streamH: h, val };
            ok()
        }
        Err(what) => not_given(&what),
    }
}

/// AEGP_DisposeStreamValue: frees a mask outline the value owns.
unsafe extern "C" fn dispose_value(value: *mut ae::AEGP_StreamValue2) -> ae::A_Err {
    // SAFETY: the plug-in's value, from `new_value`.
    let Some(v) = (unsafe { value.as_mut() }) else {
        return bad();
    };
    // SAFETY: as above: its stream is still a live handle.
    let s = unsafe { stream(v.streamH) };
    // SAFETY: called while the plug-in runs a command.
    let arbitrary = match (s, unsafe { frame() }) {
        (Some(StreamRef::Param(i)), Some(f)) => f
            .defs
            .get(i)
            .is_some_and(|d| d.param_type == ae::PF_Param_ARBITRARY_DATA),
        _ => false,
    };
    if arbitrary {
        // (Empty, as `new_value` gives it.)
        return ok();
    }
    if matches!(
        s,
        Some(StreamRef::Layer { which: MARKER, .. } | StreamRef::CompMarkers { .. })
    ) {
        // SAFETY: a marker value's member is `markerP`; one that is none is left alone.
        unsafe {
            super::markers::free(v.val.markerP);
            v.val.markerP = std::ptr::null_mut();
        }
        return ok();
    }
    let kind = match s {
        Some(StreamRef::Mask { which: OUTLINE, .. }) => Some(StreamKind::Path),
        // SAFETY: called while the plug-in runs a command.
        Some(StreamRef::Tree { layer, index }) => unsafe { frame() }
            .and_then(|f| super::dynamic::entry(f, layer, index))
            .map(|e| e.kind),
        _ => None,
    };
    if kind == Some(StreamKind::Text) {
        // SAFETY: a text value's member is `text_documentH`, from
        // `new_document`.
        unsafe {
            super::text::free_document(v.val.text_documentH);
            v.val.text_documentH = std::ptr::null_mut();
        }
    }
    let outline = kind == Some(StreamKind::Path);
    if outline {
        // SAFETY: an outline value's member is `mask`, from `new_outline`.
        unsafe {
            free_outline(v.val.mask);
            v.val.mask = std::ptr::null_mut();
        }
    }
    ok()
}

/// AEGP_GetLayerStreamValue.
unsafe extern "C" fn layer_stream_value(
    layer: ae::AEGP_LayerH,
    which: ae::AEGP_LayerStream,
    mode: ae::AEGP_LTimeMode,
    time: *const ae::A_Time,
    pre_expression: ae::A_Boolean,
    value: *mut ae::AEGP_StreamVal2,
    ty: *mut ae::AEGP_StreamType,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle, time
    // and out values.
    let (frame, Some(id), Some(t), Some(out)) = (
        unsafe { frame() },
        unsafe { layer_id(layer) },
        unsafe { time.as_ref() },
        unsafe { value.as_mut() },
    ) else {
        return bad();
    };
    let mut s = StreamRef::Layer {
        layer: id,
        which: which as i32,
    };
    if let Some(frame) = &frame
        && without_value(which as i32)
        && layer_has(frame, id, which as i32)
    {
        // SAFETY: the plug-in's optional out value.
        if let Some(ty) = unsafe { ty.as_mut() } {
            *ty = layer_stream_type(which as i32);
        }
        return crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err);
    }
    let mut frame = frame;
    if let Some(frame) = &mut frame
        && which as i32 == SOURCE_TEXT
    {
        match source_text(frame, id) {
            Ok(Some(text)) => s = text,
            Ok(None) => {}
            Err(e) => return e,
        }
    }
    let value = match frame {
        Some(frame) => {
            value_at(frame, s, mode, t, pre_expression != 0).map_err(|what| not_given(&what))
        }
        None if super::idle::layer(layer).is_some() => {
            idle_value(id, which as i32, mode, t, pre_expression)
        }
        None => Err(bad()),
    };
    match value {
        Ok(val) => {
            *out = val;
            // SAFETY: the plug-in's optional out value.
            if let Some(ty) = unsafe { ty.as_mut() } {
                *ty = layer_stream_type(which as i32);
            }
            ok()
        }
        Err(e) => e,
    }
}

/// AEGP_GetExpressionState.
unsafe extern "C" fn expression_state(
    _: ae::AEGP_PluginID,
    h: ae::AEGP_StreamRefH,
    enabled: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and
    // out value.
    let (frame, Some(s), Some(out)) = (unsafe { frame() }, unsafe { stream(h) }, unsafe {
        fresh(enabled)
    }) else {
        return bad();
    };
    let on = match (frame, s) {
        (Some(frame), s) => expression(frame, s).is_some(),
        (None, StreamRef::Layer { layer, which }) => {
            let body = "return p.expressionEnabled && p.expression !== '';";
            match on_property(layer, which, body) {
                Ok(t) => t.trim() == "true",
                Err(e) => return e,
            }
        }
        (None, _) => return bad(),
    };
    *out = ae::A_Boolean::from(on);
    ok()
}

/// A parameter or layer stream's expression (masks' are not sent).
fn expression(frame: &FrameCall, s: StreamRef) -> Option<&str> {
    if let StreamRef::Layer { layer, which } = s {
        let stream = layer_streams(frame, layer)?
            .iter()
            .find(|x| x.which == which);
        return Some(stream?.expression.as_ref()?.source.as_str());
    }
    let StreamRef::Param(i) = s else {
        return None;
    };
    let p = i.checked_sub(1)?;
    frame
        .animation
        .params
        .iter()
        .find(|k| k.param as usize == p)?
        .expression
        .as_deref()
}

/// AEGP_GetExpression: as a UTF-16 memory handle (empty without one).
unsafe extern "C" fn get_expression(
    _: ae::AEGP_PluginID,
    h: ae::AEGP_StreamRefH,
    out: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: called in a command or idle hook; the plug-in's handle and
    // out value.
    let (frame, Some(s), Some(out)) = (unsafe { frame() }, unsafe { stream(h) }, unsafe {
        fresh(out)
    }) else {
        return bad();
    };
    let text = match (frame, s) {
        (Some(frame), s) => expression(frame, s).unwrap_or("").to_owned(),
        (None, StreamRef::Layer { layer, which }) => {
            let body = format!("{} return j(p.expression);", super::idle::TO_JSON);
            match on_property(layer, which, &body).map(|t| serde_json::from_str::<String>(&t)) {
                Ok(Ok(text)) => text,
                Ok(Err(_)) => return crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
                Err(e) => return e,
            }
        }
        (None, _) => return bad(),
    };
    *out = utf16_handle(&text);
    ok()
}

/// Changes layer stream `s` with the ExtendScript `body` (`p` the
/// property): in idle time; AE refuses changes while a frame renders.
///
/// # Safety
/// Called while the plug-in runs a command or an idle hook.
unsafe fn change(s: Option<StreamRef>, body: &str) -> ae::A_Err {
    // SAFETY: as the caller accepts.
    if unsafe { frame() }.is_some() {
        return no_change();
    }
    match s {
        Some(StreamRef::Layer { layer, which }) => match on_property(layer, which, body) {
            Ok(_) => ok(),
            Err(e) => e,
        },
        _ => bad(),
    }
}

/// AEGP_SetStreamValue (AEGP_StreamSuite3 on).
unsafe extern "C" fn set_stream_value(
    _: ae::AEGP_PluginID,
    h: ae::AEGP_StreamRefH,
    value: *mut ae::AEGP_StreamValue2,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and value.
    let (s, v) = unsafe { (stream(h), value.as_ref()) };
    if let (Some(StreamRef::Param(index)),Some(value)) = (s,v)
        // SAFETY: running() is scoped to this selector.
        && let Some(call) = unsafe {running()}
        && crate::host::dialog::set_stream(call,index,&value.val).is_some()
    {
        return ok();
    }
    let (Some(StreamRef::Layer { which, .. }), Some(v)) = (s, v) else {
        // SAFETY: called in a command or idle hook.
        return unsafe { change(s, "") };
    };
    // SAFETY: the union member of the stream's type.
    let js = unsafe {
        match layer_stream_type(which) as u32 {
            t if t == ae::AEGP_StreamType_ThreeD_SPATIAL as u32
                || t == ae::AEGP_StreamType_ThreeD as u32 =>
            {
                let d = v.val.three_d;
                format!("[{}, {}, {}]", d.x, d.y, d.z)
            }
            t if t == ae::AEGP_StreamType_COLOR as u32 => {
                let c = v.val.color;
                format!("[{}, {}, {}, {}]", c.redF, c.greenF, c.blueF, c.alphaF)
            }
            _ => v.val.one_d.to_string(),
        }
    };
    // SAFETY: called in a command or idle hook.
    unsafe { change(s, &format!("p.setValue({js});")) }
}

/// AEGP_SetExpressionState.
unsafe extern "C" fn set_expression_state(
    _: ae::AEGP_PluginID,
    h: ae::AEGP_StreamRefH,
    on: ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle; called in a command or idle hook.
    unsafe { change(stream(h), &format!("p.expressionEnabled = {};", on != 0)) }
}

/// AEGP_SetExpression: UTF-16 (`WIDE`, AEGP_StreamSuite5 on) or the
/// system's code page.
unsafe extern "C" fn set_expression<const WIDE: bool>(
    _: ae::AEGP_PluginID,
    h: ae::AEGP_StreamRefH,
    text: *const std::ffi::c_void,
) -> ae::A_Err {
    // SAFETY: the plug-in's NUL-terminated text.
    let Some(text) = (unsafe { super::idle::name(text, WIDE) }) else {
        return bad();
    };
    let quoted = super::idle::quoted(&text);
    // SAFETY: the plug-in's handle; called in a command or idle hook.
    unsafe { change(stream(h), &format!("p.expression = {quoted};")) }
}

/// AEGP_DuplicateStreamRef.
unsafe extern "C" fn duplicate(
    _: ae::AEGP_PluginID,
    h: ae::AEGP_StreamRefH,
    out: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    match unsafe { (stream(h), fresh(out)) } {
        (Some(s), Some(out)) => {
            *out = new_stream(s);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetUniqueStreamID: the same for the same stream.
unsafe extern "C" fn unique_id(h: ae::AEGP_StreamRefH, id: *mut i32) -> ae::A_Err {
    // SAFETY: the plug-in's handle and out value.
    match unsafe { (stream(h), fresh(id)) } {
        (Some(s), Some(out)) => {
            *out = match s {
                StreamRef::Param(i) => i as i32,
                StreamRef::Layer { layer, which } => {
                    (1 << 20) + ((layer as i64 * 64 + i64::from(which)) % (1 << 30)) as i32
                }
                StreamRef::Mask { index, which } => {
                    (1 << 30) + (index as i32) * 8 + (which - OUTLINE)
                }
                StreamRef::Tree { layer, index } => {
                    (1 << 29) + ((i64::from(layer) * 4096 + i64::from(index)) % (1 << 28)) as i32
                }
                StreamRef::CompMarkers { comp } => (1 << 28) + (comp % (1 << 28)) as i32,
            };
            ok()
        }
        _ => bad(),
    }
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The Stream suite at `version`.
pub(super) fn suite(version: i32) -> Option<*const std::ffi::c_void> {
    type S = ae::AEGP_StreamRefH;
    type E = ae::A_Err;
    type P = ae::AEGP_PluginID;
    let wide = version >= ae::kAEGPStreamSuiteVersion5 as i32;
    let set_expression = if wide {
        slot!(
            set_expression::<true>,
            unsafe extern "C" fn(P, S, *const std::ffi::c_void) -> E
        )
    } else {
        slot!(
            set_expression::<false>,
            unsafe extern "C" fn(P, S, *const std::ffi::c_void) -> E
        )
    };
    let given = [
        (
            "AEGP_IsStreamLegal",
            slot!(
                is_legal,
                unsafe extern "C" fn(
                    ae::AEGP_LayerH,
                    ae::AEGP_LayerStream,
                    *mut ae::A_Boolean,
                ) -> E
            ),
        ),
        (
            "AEGP_CanVaryOverTime",
            slot!(can_vary, unsafe extern "C" fn(S, *mut ae::A_Boolean) -> E),
        ),
        (
            "AEGP_GetValidInterpolations",
            slot!(
                interpolations,
                unsafe extern "C" fn(S, *mut ae::AEGP_KeyInterpolationMask) -> E
            ),
        ),
        (
            "AEGP_GetNewLayerStream",
            slot!(
                new_layer_stream,
                unsafe extern "C" fn(P, ae::AEGP_LayerH, ae::AEGP_LayerStream, *mut S) -> E
            ),
        ),
        (
            "AEGP_GetEffectNumParamStreams",
            slot!(
                effect_streams,
                unsafe extern "C" fn(ae::AEGP_EffectRefH, *mut ae::A_long) -> E
            ),
        ),
        (
            "AEGP_GetNewEffectStreamByIndex",
            slot!(
                effect_stream,
                unsafe extern "C" fn(P, ae::AEGP_EffectRefH, ae::PF_ParamIndex, *mut S) -> E
            ),
        ),
        (
            "AEGP_GetNewMaskStream",
            slot!(
                new_mask_stream,
                unsafe extern "C" fn(P, ae::AEGP_MaskRefH, ae::AEGP_MaskStream, *mut S) -> E
            ),
        ),
        (
            "AEGP_DisposeStream",
            slot!(dispose_stream, unsafe extern "C" fn(S) -> E),
        ),
        (
            "AEGP_GetStreamName",
            slot!(
                stream_name,
                unsafe extern "C" fn(P, S, ae::A_Boolean, *mut ae::AEGP_MemHandle) -> E
            ),
        ),
        (
            "AEGP_GetStreamUnitsText",
            slot!(
                units_text,
                unsafe extern "C" fn(S, ae::A_Boolean, *mut ae::A_char) -> E
            ),
        ),
        (
            "AEGP_GetStreamProperties",
            slot!(
                properties,
                unsafe extern "C" fn(
                    S,
                    *mut ae::AEGP_StreamFlags,
                    *mut ae::A_FpLong,
                    *mut ae::A_FpLong,
                ) -> E
            ),
        ),
        (
            "AEGP_IsStreamTimevarying",
            slot!(
                is_timevarying,
                unsafe extern "C" fn(S, *mut ae::A_Boolean) -> E
            ),
        ),
        (
            "AEGP_GetStreamType",
            slot!(
                stream_type,
                unsafe extern "C" fn(S, *mut ae::AEGP_StreamType) -> E
            ),
        ),
        (
            "AEGP_GetNewStreamValue",
            slot!(
                new_value,
                unsafe extern "C" fn(
                    P,
                    S,
                    ae::AEGP_LTimeMode,
                    *const ae::A_Time,
                    ae::A_Boolean,
                    *mut ae::AEGP_StreamValue2,
                ) -> E
            ),
        ),
        (
            "AEGP_DisposeStreamValue",
            slot!(
                dispose_value,
                unsafe extern "C" fn(*mut ae::AEGP_StreamValue2) -> E
            ),
        ),
        (
            "AEGP_SetStreamValue",
            slot!(
                set_stream_value,
                unsafe extern "C" fn(P, S, *mut ae::AEGP_StreamValue2) -> E
            ),
        ),
        (
            "AEGP_GetLayerStreamValue",
            slot!(
                layer_stream_value,
                unsafe extern "C" fn(
                    ae::AEGP_LayerH,
                    ae::AEGP_LayerStream,
                    ae::AEGP_LTimeMode,
                    *const ae::A_Time,
                    ae::A_Boolean,
                    *mut ae::AEGP_StreamVal2,
                    *mut ae::AEGP_StreamType,
                ) -> E
            ),
        ),
        (
            "AEGP_GetExpressionState",
            slot!(
                expression_state,
                unsafe extern "C" fn(P, S, *mut ae::A_Boolean) -> E
            ),
        ),
        (
            "AEGP_SetExpressionState",
            slot!(
                set_expression_state,
                unsafe extern "C" fn(P, S, ae::A_Boolean) -> E
            ),
        ),
        (
            "AEGP_GetExpression",
            slot!(
                get_expression,
                unsafe extern "C" fn(P, S, *mut ae::AEGP_MemHandle) -> E
            ),
        ),
        ("AEGP_SetExpression", set_expression),
        (
            "AEGP_DuplicateStreamRef",
            slot!(duplicate, unsafe extern "C" fn(P, S, *mut S) -> E),
        ),
        (
            "AEGP_GetUniqueStreamID",
            slot!(unique_id, unsafe extern "C" fn(S, *mut i32) -> E),
        ),
    ];
    by_name(ae::kAEGPStreamSuite, version, &given, &TABLES)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::host::{Call, World};
    use bae_aex_host::ipc::{
        Animation, CompLayer, Depth, FrameTime, IDENTITY, LayerInfo, LayerKind, MaskPath, ParamKey,
        ParamKeys,
    };
    use bae_aex_host::params::ParamValue;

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
        }
    }

    pub(in crate::aegp) fn varies(h: ae::AEGP_StreamRefH) -> bool {
        let mut out = 7;
        // SAFETY: a live stream and an out value, in a command.
        assert_eq!(unsafe { is_timevarying(h, &mut out) }, ok());
        out == 1
    }

    /// Layer 1's stream `which`, three numbers, at `seconds`.
    pub(in crate::aegp) fn value_of(
        which: i32,
        mode: ae::AEGP_LTimeMode,
        seconds: f64,
    ) -> ae::AEGP_ThreeDVal {
        let t = ae::A_Time {
            value: (seconds * 1000.0) as i32,
            scale: 1000,
        };
        let h = new_stream(StreamRef::Layer { layer: 1, which });
        // SAFETY: all-zero is a value; a live stream and an out value, in a command.
        unsafe {
            let mut v: ae::AEGP_StreamValue2 = std::mem::zeroed();
            assert_eq!(new_value(0, h, mode, &t, 0, &mut v), ok());
            v.val.three_d
        }
    }

    /// A frame of an effect on layer 1 (whose position is (10, 20), keyed)
    /// with a slider keyed at 0 s (hold) and 1 s, and one closed mask.
    pub(in crate::aegp) fn with_frame<T>(f: impl FnOnce(&mut FrameCall) -> T) -> T {
        let comp = [CompLayer {
            id: 1,
            start: 0.0,
            in_point: 0.0,
            out_point: 10.0,
            stretch: 1.0,
            adjustment: false,
            three_d: false,
            kind: LayerKind::Av,
            to_world: Some(IDENTITY),
            effects: Vec::new(),
            streams: vec![
                LayerStream {
                    which: 1,
                    value: [10.0, 20.0, 0.0, 0.0],
                    animated: true,
                    expression: None,
                },
                LayerStream {
                    which: 4,
                    value: [50.0, 0.0, 0.0, 0.0],
                    animated: false,
                    expression: None,
                },
            ],
            facts: None,
            tree: None,
            text_outlines: Vec::new(),
            nested: None,
            definitions: Vec::new(),
            keys: None,
        }];
        let mut pixels = [0u8; 64];
        let mut input = World {
            width: 4,
            height: 4,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels,
        };
        Call::running_frame(when(), &mut input, &mut [], &comp, true, |call| {
            let frame = call.frame.as_mut().unwrap();
            // SAFETY: all-zero is a valid PF_ParamDef.
            let mut slider: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
            slider.param_type = ae::PF_Param_FLOAT_SLIDER;
            slider.u.fs_d.valid_max = 10.0;
            // SAFETY: as above.
            let layer = unsafe { std::mem::zeroed() };
            frame.defs = vec![layer, slider];
            frame.defs[0].param_type = ae::PF_Param_LAYER;
            frame.animation = Animation {
                document: 1,
                params: vec![ParamKeys {
                    param: 0,
                    keys: vec![
                        ParamKey {
                            time: 0.0,
                            value: ParamValue::Float(1.0),
                            hold: true,
                        },
                        ParamKey {
                            time: 1.0,
                            value: ParamValue::Float(2.0),
                            hold: false,
                        },
                    ],
                    expression: None,
                    samples: Vec::new(),
                    curve: Some(crate::host::float_curve(&[
                        (0.0, 1.0, true),
                        (1.0, 2.0, false),
                    ])),
                }],
            };
            frame.masks = vec![MaskPath {
                id: 5,
                name: "Mask 1".into(),
                closed: true,
                inverted: false,
                mode: 1,
                vertices: vec![
                    [0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                    [4.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                    [4.0, 4.0, 0.0, 0.0, 0.0, 0.0],
                ],
                opacity: 80.0,
                feather: [2.0, 3.0],
                expansion: -1.0,
                linear_falloff: false,
                feathers: Vec::new(),
            }];
            f(frame)
        })
    }

    /// As AE 26.2.1 answers (the probe's arbitrary data, 8 to 32 bits, keyframed
    /// or not): arbitrary data is an empty value of the stream, and disposing of
    /// it does nothing. A call that fails leaves the value as it was, and a
    /// value with a handle that was never given out is passed over (Trapcode
    /// Particular disposes of what a failed call left).
    #[test]
    fn arbitrary_data_and_values_left_unfilled() {
        with_frame(|frame| {
            let data = crate::host::handle_with(&[1, 2, 3, 4]);
            // SAFETY: all-zero is a valid PF_ParamDef.
            let mut arb: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
            arb.param_type = ae::PF_Param_ARBITRARY_DATA;
            arb.u.arb_d.value = data;
            frame.defs.push(arb);
            let now = ae::A_Time {
                value: 0,
                scale: 30,
            };
            let layer_time = ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode;
            let h = new_stream(StreamRef::Param(2));
            let stale = 0x7274_5320_5047_4541_usize;
            // SAFETY: a stream of the running frame; out values are locals.
            unsafe {
                let mut v: ae::AEGP_StreamValue2 = std::mem::zeroed();
                v.val.arbH = stale as _;
                assert_eq!(new_value(0, h, layer_time, &now, 0, &mut v), ok());
                assert_eq!(v.streamH, h);
                assert!(v.val.arbH.is_null());
                assert_eq!(dispose_value(&mut v), ok());
                assert!(v.val.arbH.is_null());
                // What a failed call leaves is what was there.
                let mut left: ae::AEGP_StreamValue2 = std::mem::zeroed();
                left.streamH = stale as ae::AEGP_StreamRefH;
                assert_ne!(
                    new_value(0, left.streamH, layer_time, &now, 0, &mut left),
                    ok()
                );
                assert_eq!(left.streamH as usize, stale);
                assert_eq!(dispose_value(&mut left), ok());
                assert_ne!(dispose_stream(left.streamH), ok());
                assert_eq!(dispose_stream(h), ok());
                assert_ne!(dispose_stream(h), ok(), "once");
                crate::host::dispose_handle(data);
            }
        });
    }

    #[test]
    fn layer_streams_read_what_bae_sent() {
        with_frame(|frame| {
            let layer: ae::AEGP_LayerH = (&raw mut frame.when).cast();
            let now = ae::A_Time {
                value: 15,
                scale: 30,
            };
            let later = ae::A_Time {
                value: 40,
                scale: 30,
            };
            let comp_time = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
            // SAFETY: the running frame's layer; out values are locals.
            unsafe {
                let mut legal = 0;
                assert_eq!(is_legal(layer, 1, &mut legal), ok());
                assert_eq!(legal, 1);
                assert_eq!(is_legal(layer, 11, &mut legal), ok());
                assert_eq!(legal, 0);
                let mut h = std::ptr::null_mut();
                assert_eq!(new_layer_stream(0, layer, 1, &mut h), ok());
                let mut ty = 0;
                assert_eq!(stream_type(h, &mut ty), ok());
                assert_eq!(
                    ty,
                    ae::AEGP_StreamType_ThreeD_SPATIAL as ae::AEGP_StreamType
                );
                let mut v: ae::AEGP_StreamValue2 = std::mem::zeroed();
                assert_eq!(new_value(0, h, comp_time, &now, 0, &mut v), ok());
                assert_eq!((v.val.three_d.x, v.val.three_d.y), (10.0, 20.0));
                // Animated: at another time it is the one of the frame.
                v.val.three_d.x = 0.0;
                assert_eq!(new_value(0, h, comp_time, &later, 0, &mut v), ok());
                assert_eq!((v.val.three_d.x, v.val.three_d.y), (10.0, 20.0));
                let mut val: ae::AEGP_StreamVal2 = std::mem::zeroed();
                assert_eq!(
                    layer_stream_value(
                        layer,
                        4,
                        comp_time,
                        &later,
                        0,
                        &mut val,
                        std::ptr::null_mut()
                    ),
                    ok()
                );
                assert_eq!(val.one_d, 50.0);
                let mut name = std::ptr::null_mut();
                assert_eq!(stream_name(0, h, 1, &mut name), ok());
                assert!(!name.is_null());
                dispose_stream(h);
            }
        });
    }

    /// At half resolution a point is told in its pixels, and a stream says it in the
    /// layer's: how deep it is, too.
    #[test]
    fn a_points_depth_is_in_full_pixels() {
        with_frame(|frame| {
            // SAFETY: all-zero is a valid PF_ParamDef.
            let mut def: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
            def.param_type = ae::PF_Param_POINT_3D;
            (def.u.point3d_d.x_value, def.u.point3d_d.y_value) = (80.0, 22.5);
            def.u.point3d_d.z_value = 9.0;
            frame.when.scale = 0.5;
            let v = param_value(&def, &frame.when, None).unwrap();
            // SAFETY: a point's value has three numbers.
            let p = unsafe { v.three_d };
            assert_eq!((p.x, p.y, p.z), (160.0, 45.0, 18.0));
        });
    }

    /// The lists AE 26.2.1 gave (AEGP_IsStreamLegal of all 60).
    #[test]
    fn layers_have_the_streams_of_ae() {
        let list = |kind| -> Vec<i32> { (0..60).filter(|w| has_stream(kind, *w)).collect() };
        let of = |ranges: &[std::ops::RangeInclusive<i32>]| -> Vec<i32> {
            ranges.iter().cloned().flatten().collect()
        };
        let drawn = [22..=30, 43..=55, 59..=59];
        let with = |first: &[std::ops::RangeInclusive<i32>]| of(&[first, &drawn[..]].concat());
        assert_eq!(list(LayerKind::Av), with(&[0..=6, 7..=10]));
        assert_eq!(list(LayerKind::Shape), with(&[0..=6, 8..=10]));
        let mut text = with(&[0..=6, 8..=10, 31..=31]);
        text.sort_unstable();
        assert_eq!(list(LayerKind::Text), text);
        assert_eq!(
            list(LayerKind::Camera),
            of(&[0..=4, 6..=6, 8..=15, 32..=39, 49..=55])
        );
        let light = [0..=4, 6..=6, 8..=10, 16..=21, 28..=28, 40..=42, 49..=58];
        assert_eq!(list(LayerKind::Light), of(&light));
    }

    /// A layer has more than BAE sends: AE's error for markers and what only its ray
    /// tracer has, 0 for time that is not remapped; the frame goes on.
    #[test]
    fn streams_bae_does_not_send_are_answered() {
        with_frame(|frame| {
            let layer: ae::AEGP_LayerH = (&raw mut frame.when).cast();
            let now = ae::A_Time {
                value: 15,
                scale: 30,
            };
            let ask = |which| {
                let mode = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
                // SAFETY: all-zero is a valid AEGP_StreamVal2.
                let mut val: ae::AEGP_StreamVal2 = unsafe { std::mem::zeroed() };
                let mut ty = 99;
                // SAFETY: the running frame's layer and out values.
                let err =
                    unsafe { layer_stream_value(layer, which, mode, &now, 0, &mut val, &mut ty) };
                (err, ty as i32)
            };
            assert_eq!(ask(6), (3, ae::AEGP_StreamType_MARKER as i32));
            assert_eq!(ask(49), (3, ae::AEGP_StreamType_NO_DATA as i32));
            assert_eq!(ask(7), (0, ae::AEGP_StreamType_OneD as i32));
            // SAFETY: the running call.
            assert_eq!(unsafe { running() }.unwrap().unsupported(), None);
        });
    }

    #[test]
    fn parameters_at_other_times() {
        with_frame(|frame| {
            let layer_time = ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode;
            let at = |v| ae::A_Time {
                value: v,
                scale: 30,
            };
            let h = new_stream(StreamRef::Param(1));
            // SAFETY: a stream of the running frame; out values are locals.
            unsafe {
                let mut v: ae::AEGP_StreamValue2 = std::mem::zeroed();
                // 0.4 s: after the hold key, so its value; 2 s: the last.
                assert_eq!(new_value(0, h, layer_time, &at(12), 0, &mut v), ok());
                assert_eq!(v.val.one_d, 1.0);
                assert_eq!(new_value(0, h, layer_time, &at(60), 0, &mut v), ok());
                assert_eq!(v.val.one_d, 2.0);
                // Between keyframes that interpolate: BAE's curve there.
                frame.animation.params[0].curve = Some(crate::host::float_curve(&[
                    (0.0, 1.0, false),
                    (1.0, 2.0, false),
                ]));
                frame.curves = std::sync::OnceLock::new();
                assert_eq!(new_value(0, h, layer_time, &at(12), 0, &mut v), ok());
                assert!((v.val.one_d - 1.4).abs() < 1e-9);
                let mut varying = 0;
                assert_eq!(is_timevarying(h, &mut varying), ok());
                assert_eq!(varying, 1);
                let mut on = 1;
                assert_eq!(expression_state(0, h, &mut on), ok());
                assert_eq!(on, 0);
                // With an expression: the nearest value BAE sent, and it is
                // asked for next time.
                frame.animation.params[0].expression = Some("value * 2".into());
                assert_eq!(expression_state(0, h, &mut on), ok());
                assert_eq!(on, 1);
                frame.animation.params[0].samples = vec![(1.0, ParamValue::Float(5.0))];
                assert_eq!(new_value(0, h, layer_time, &at(60), 0, &mut v), ok());
                assert_eq!(v.val.one_d, 5.0);
                assert_eq!(frame.take_asked_values(), [2.0]);
                dispose_stream(h);
            }
        });
    }

    /// A layer that is not animated is in the same place at all times.
    #[test]
    fn a_layer_moves_with_its_transform_animated() {
        with_frame(|frame| {
            let moves = |frame: &FrameCall| super::super::may_move(frame, 1);
            assert!(moves(frame));
            assert!(super::super::may_move(frame, 2), "not known");
            let [position, opacity] = &mut frame.comp[0].streams[..] else {
                panic!();
            };
            (position.animated, opacity.animated) = (false, true);
            assert!(!moves(frame));
        });
    }

    #[test]
    fn masks_and_outlines() {
        with_frame(|frame| {
            let layer: ae::AEGP_LayerH = (&raw mut frame.when).cast();
            let now = ae::A_Time {
                value: 15,
                scale: 30,
            };
            let comp_time = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
            // SAFETY: the running frame's handles; out values are locals.
            unsafe {
                let suite = super::super::masks::mask_suite(7)
                    .unwrap()
                    .cast::<ae::AEGP_MaskSuite6>();
                let suite = &*suite;
                let mut count = 0;
                assert_eq!(
                    suite.AEGP_GetLayerNumMasks.unwrap()(layer, &mut count),
                    ok()
                );
                assert_eq!(count, 1);
                let mut m = std::ptr::null_mut();
                assert_eq!(
                    suite.AEGP_GetLayerMaskByIndex.unwrap()(layer, 0, &mut m),
                    ok()
                );
                let mut h = std::ptr::null_mut();
                assert_eq!(
                    new_mask_stream(
                        0,
                        m,
                        ae::AEGP_MaskStream_OUTLINE as ae::AEGP_MaskStream,
                        &mut h
                    ),
                    ok()
                );
                let mut v: ae::AEGP_StreamValue2 = std::mem::zeroed();
                assert_eq!(new_value(0, h, comp_time, &now, 0, &mut v), ok());
                let outlines = super::super::masks::outline_suite(5)
                    .unwrap()
                    .cast::<ae::AEGP_MaskOutlineSuite3>();
                let outlines = &*outlines;
                let mut segs = 0;
                assert_eq!(
                    outlines.AEGP_GetMaskOutlineNumSegments.unwrap()(v.val.mask, &mut segs),
                    ok()
                );
                assert_eq!(segs, 3);
                let mut vx: ae::AEGP_MaskVertex = std::mem::zeroed();
                assert_eq!(
                    outlines.AEGP_GetMaskOutlineVertexInfo.unwrap()(v.val.mask, 3, &mut vx),
                    ok()
                );
                assert_eq!((vx.x, vx.tan_out_x), (0.0, 1.0));
                assert_eq!(outlines.AEGP_DeleteVertex.unwrap()(v.val.mask, 1), ok());
                assert_eq!(
                    outlines.AEGP_GetMaskOutlineNumSegments.unwrap()(v.val.mask, &mut segs),
                    ok()
                );
                assert_eq!(segs, 2);
                assert_eq!(dispose_value(&mut v), ok());
                assert!(v.val.mask.is_null());
                dispose_stream(h);
                suite.AEGP_DisposeMask.unwrap()(m);
            }
        });
    }
}
