//! A layer's effects as AE keeps them: per effect its parameter list
//! (`parT`: `tdmn` + `pard` per parameter, in Effect Controls order) and
//! the streams of the parameters that are set (`tdgp`).
//!
//! AE checks each parameter's kind against the plug-in's own: one written
//! as another kind (a popup as a float slider, say) comes back at its
//! default. The kinds of AE's built-in effects are measured
//! ([`super::ae_params`]); BAE's definitions give their names, ranges and
//! defaults. Like AE, only the parameters that are set get a stream (and
//! the group and button rows, always); AE takes the others' defaults.

use super::super::{
    Fields, arbitrary_map, lumetri, mesh_warp, old_text, paint, profiles, puppet, shown,
};
use super::ae_params::{AE_PARAMS, KINDS};
use super::definitions::{Definition, Definitions};
use super::streams::mask_id;
use super::*;
use bae_model::EffectDef;
use bae_model::effect::{
    EffectParamDef, OWN_LAYER, ParamKind, PointDefaultSpace, ae_name, layer_stage_id, param_id,
};
use std::borrow::Cow;

// `PF_Param_*`.
pub(super) const LAYER: u8 = 0;
pub(super) const SLIDER: u8 = 1;
pub(super) const FIX_SLIDER: u8 = 2;
pub(super) const ANGLE: u8 = 3;
pub(super) const CHECKBOX: u8 = 4;
pub(super) const COLOR: u8 = 5;
pub(super) const POINT: u8 = 6;
pub(super) const POPUP: u8 = 7;
pub(super) const NO_DATA: u8 = 9;
pub(super) const FLOAT_SLIDER: u8 = 10;
pub(super) const ARBITRARY: u8 = 11;
pub(super) const PATH: u8 = 12;
pub(super) const GROUP_START: u8 = 13;
pub(super) const GROUP_END: u8 = 14;
pub(super) const BUTTON: u8 = 15;
pub(super) const POINT_3D: u8 = 18;

/// What "Save as AE project" knows about effects: the app's definitions
/// (built-in effects and plug-ins), and the names AE shows for an effect
/// that is not renamed (in each of AE's languages; its definition's name
/// counts too). Any `Fn(&str) -> Option<EffectDef>` is one, without other
/// names.
pub trait EffectDefs {
    fn def(&self, match_name: &str) -> Option<EffectDef>;
    fn default_names(&self, _match_name: &str) -> Vec<String> {
        Vec::new()
    }
    /// What the plug-in of an effect keeps of a new one besides its
    /// parameters.
    fn new_state(&self, _match_name: &str) -> Option<Vec<u8>> {
        None
    }
    /// Parameters of an effect as AE keeps what BAE keeps another way (a
    /// palette BAE has the number of, AE the colours): written instead of its
    /// own.
    fn as_ae_keeps(&self, _match_name: &str, _effect: &bae_model::PrimSpec) -> Vec<(u32, Value)> {
        Vec::new()
    }
}

impl<F: Fn(&str) -> Option<EffectDef>> EffectDefs for F {
    fn def(&self, match_name: &str) -> Option<EffectDef> {
        self(match_name)
    }
}

/// AE's own parameters of its built-in effect `mn` (id, kind), in Effect
/// Controls order; `None` for effects AE does not ship.
pub(super) fn ae_params(mn: &str) -> Option<Vec<(u32, u8)>> {
    let mut rest = AE_PARAMS;
    while let Some(end) = rest.iter().position(|&b| b == 0) {
        let n = usize::from(*rest.get(end + 1)?);
        let params = rest.get(end + 2..end + 2 + 2 * n)?;
        if &rest[..end] == mn.as_bytes() {
            return Some(
                params
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&p| {
                        let p = u16::from_be_bytes(p);
                        (u32::from(p & 0xfff), KINDS[usize::from(p >> 12)])
                    })
                    .collect(),
            );
        }
        rest = &rest[end + 2 + 2 * n..];
    }
    None
}

/// The kind AE gives a parameter of definition `p`, for effects AE does
/// not ship (plug-ins, pseudo effects); none for what AE has no parameter
/// for.
pub(super) fn kind_of(p: &EffectParamDef) -> Option<u8> {
    // As the plug-in declared it (or the .aep it came from said).
    if let Some(t) = p.flags.ae_type {
        return Some(t);
    }
    Some(match &p.kind {
        ParamKind::Slider { integer: true, .. } => SLIDER,
        ParamKind::Slider { display, .. } if display == "fraction" => FIX_SLIDER,
        ParamKind::Slider { .. } => FLOAT_SLIDER,
        ParamKind::Angle => ANGLE,
        ParamKind::Checkbox => CHECKBOX,
        ParamKind::Color => COLOR,
        ParamKind::Point => POINT,
        ParamKind::Point3d => POINT_3D,
        ParamKind::Popup { .. } => POPUP,
        ParamKind::Layer => LAYER,
        ParamKind::Path => PATH,
        ParamKind::CurvePoints | ParamKind::ArbitraryData => ARBITRARY,
        ParamKind::GroupStart => GROUP_START,
        ParamKind::GroupEnd => GROUP_END,
        ParamKind::Button => BUTTON,
        ParamKind::Text | ParamKind::Display => return None,
    })
}

/// The kind of a value by what it looks like, whatever defines the effect.
pub(super) fn kind_of_value(mn: &str, a: &AttrSpec) -> Option<u8> {
    let v = a
        .value
        .as_ref()
        .or_else(|| a.keyframes.values().next().map(|k| &k.value))?;
    Some(match v {
        Value::Bool(_) => CHECKBOX,
        _ if mn == "ADBE Checkbox Control" => CHECKBOX,
        _ if mn == "ADBE Angle Control" => ANGLE,
        Value::Color(_) => COLOR,
        Value::Vec2(_) => POINT,
        Value::Vec3(_) => POINT_3D,
        Value::Float(_) | Value::Int(_) => FLOAT_SLIDER,
        Value::PrimRef(p) if p.parent().is_some_and(|q| q.name() == "masks") => PATH,
        Value::PrimRef(_) => LAYER,
        Value::FloatList(_) | Value::Bytes(_) => ARBITRARY,
        _ => return None,
    })
}

/// One parameter to write: its id, AE's kind, BAE's definition and the
/// value BAE holds.
pub(super) struct Param<'a> {
    pub(super) id: u32,
    pub(super) kind: u8,
    pub(super) def: Option<&'a EffectParamDef>,
    pub(super) attr: Option<&'a AttrSpec>,
}

/// Why an effect cannot be written.
#[derive(Debug, PartialEq)]
pub(super) enum Problem {
    /// One of AE's own effects BAE has no definition of.
    NoDefinition,
    /// One of [`UNKNOWN_LAYOUT`].
    Layout,
    /// A parameter AE has that the definition lacks, a value of a kind AE
    /// has no parameter for, or a value set on a parameter only BAE has.
    Parameter(u32),
}

/// Whether `id` is no parameter but how much of a layer parameter of `def` is
/// read ([`layer_stage_id`]): that is written with the layer.
fn is_stage(id: u32, def: &EffectDef) -> bool {
    let layer = id.checked_sub(layer_stage_id(0));
    let kind = layer.and_then(|id| def.param(id)).and_then(kind_of);
    kind == Some(LAYER)
}

/// A parameter `effect` has a value of that `def` lacks, or has of a kind the
/// value cannot be of: `def` is another version's of the plug-in.
pub(super) fn misfit(effect: &PrimTree, mn: &str, def: &EffectDef) -> Option<u32> {
    let number = |kind| {
        matches!(
            kind,
            SLIDER | FIX_SLIDER | FLOAT_SLIDER | ANGLE | CHECKBOX | POPUP
        )
    };
    let mut values = effect.spec.attrs.iter();
    values.find_map(|(name, a)| {
        let id = param_id(name)?;
        if is_stage(id, def) {
            return None;
        }
        let Some(kind) = def.param(id).and_then(kind_of) else {
            return Some(id);
        };
        let fits = match kind_of_value(mn, a) {
            Some(value @ (COLOR | POINT | POINT_3D)) => value == kind,
            Some(value) if number(value) => number(kind),
            _ => !number(kind) && !matches!(kind, COLOR | POINT | POINT_3D),
        };
        (!fits).then_some(id)
    })
}

/// AE's effects that keep data of their own nobody has seen AE write: most open
/// a dialog when a script adds them. With BAE's parameters in its place AE
/// 26.2.1 ends, or calls the effect damaged and draws nothing of the project.
/// (All other effects of BAE's were opened and drawn there.)
const UNKNOWN_LAYOUT: &[&str] = &[
    "ADBE Apply Color LUT",
    "ADBE Apply Color LUT2",
    "ADBE Numbers2",
    "ADBE Samurai",
];

/// Whether effect `mn` cannot be written as `definition` has it. One from an
/// AE project can: that has AE's own list of its parameters.
pub(super) fn unknown_layout(mn: &str, definition: &Definition<'_>) -> bool {
    definition.part.is_none() && UNKNOWN_LAYOUT.contains(&mn)
}

/// AE's obsolete effects (its Effect menu does not have them, nor does
/// [`super::ae_params`]) whose sliders are not what BAE's definitions make of
/// them: all are fixed-point (`FIX_SLIDER`) but the ones named, whole numbers.
/// Of another kind AE 26.2.1 sets every control of the effect back to its
/// default ("effect controls conversion"). Found by drawing projects with each
/// kind in AE and reading the values it has there.
const FIXED_POINT: &[(&str, &[u32])] = &[
    ("ADBE Alpha Levels2", &[1, 2, 4, 5]),
    ("ADBE Alpha Levels3", &[]),
    ("ADBE Basic Text2", &[]),
    ("ADBE Box Blur", &[2]),
    ("ADBE Brightness & Contrast", &[]),
    ("ADBE Cineon Converter", &[2, 4, 7]),
    ("ADBE Color Balance", &[]),
    ("ADBE Fast Blur", &[]),
    ("ADBE Geometry", &[]),
    ("ADBE Noise Alpha", &[8]),
    ("ADBE Noise HLS", &[]),
    ("ADBE Noise HLS Auto", &[]),
    ("ADBE PSL Bevel Emboss", &[]),
    ("ADBE PSL Drop Shadow", &[]),
    ("ADBE PSL Inner Glow", &[]),
    ("ADBE PSL Inner Shadow", &[]),
    ("ADBE PSL Outer Glow", &[]),
    ("ADBE Path Text", &[]),
    ("ADBE RefineMatte", &[9]),
    ("ADBE Unsharp Mask", &[]),
    ("CC PS Classic", &[]),
    ("CC PS LE Classic", &[]),
    ("CC Rain", &[]),
    ("CC Snow", &[]),
];

/// Menus of what is on a computer (colour spaces, profiles, LUTs): AE knows a
/// choice by numbers of its own, and starts at the default with BAE's.
const MENUS_OF_FILES: &[(&str, &[u32])] = &[
    ("ADBE Lumetri", &[5, 25, 130]),
    ("ADBE OCIO Color Space Transform", &[1, 2]),
    ("ADBE OCIO Display Transform", &[1, 2, 3]),
    ("ADBE OCIO Look Transform", &[1, 2, 3]),
    ("ADBE ProfileToProfile", &[1, 3]),
];

/// Whether `a` is an item of BAE's list of such a menu, another than the
/// default. (A number of AE's own, from an AE project, is none of them.)
pub(super) fn own_choice(mn: &str, p: &EffectParamDef, a: &AttrSpec) -> bool {
    let menu = |(m, ids): &&(&str, &[u32])| *m == mn && ids.contains(&p.id);
    let ParamKind::Popup { options } = &p.kind else {
        return false;
    };
    MENUS_OF_FILES.iter().any(|m| menu(&m))
        && !at_default(a, Some(p), [0.; 2])
        && (a.value.iter().chain(a.keyframes.values().map(|k| &k.value)))
            .filter_map(Value::as_f64)
            .any(|v| (1.0..=options.len() as f64).contains(&v))
}

/// [`kind_of`] parameter `p` of effect `mn`, one that is not in AE's table.
fn kind_in(mn: &str, p: &EffectParamDef) -> Option<u8> {
    // (AE's own list says what they are.)
    let whole = FIXED_POINT.iter().find(|(m, _)| *m == mn).map(|(_, w)| *w);
    let whole = whole.filter(|_| p.flags.ae_type.is_none());
    match (&p.kind, whole) {
        (ParamKind::Slider { .. }, Some(whole)) if whole.contains(&p.id) => Some(SLIDER),
        (ParamKind::Slider { .. }, Some(_)) => Some(FIX_SLIDER),
        _ => kind_of(p),
    }
}

/// `effect` with what BAE keeps in a form of its own as AE's data.
pub(super) fn as_ae_keeps<'a>(effect: &'a PrimTree, def: Option<&EffectDef>) -> Cow<'a, PrimTree> {
    match string(effect, "match_name") {
        Some(lumetri::EFFECT) => lumetri::as_ae_keeps(effect, def),
        Some(mesh_warp::EFFECT) => mesh_warp::as_ae_keeps(effect),
        Some(profiles::EFFECT) => profiles::as_ae_keeps(effect, def),
        Some(kind @ (old_text::BASIC | old_text::PATH)) => old_text::as_ae_keeps(effect, kind),
        _ => Cow::Borrowed(effect),
    }
}

/// The parameters of `effect` (matchName `mn`, definition `def`) to write,
/// in AE's order. AE's built-in effects take their parameters and kinds
/// from AE's table; BAE's own parameters (the layer menus' "Input Stage",
/// Lumetri's internals) are not written, and must be at their defaults.
pub(super) fn plan<'a>(
    effect: &'a PrimTree,
    mn: &str,
    def: Option<&'a EffectDef>,
) -> std::result::Result<Vec<Param<'a>>, Problem> {
    let mut held: BTreeMap<u32, &AttrSpec> = effect
        .spec
        .attrs
        .iter()
        .filter_map(|(k, a)| Some((param_id(k)?, a)))
        .filter(|(id, _)| !arbitrary_map::is_own(mn, *id))
        .collect();
    let mut out = Vec::new();
    if mn == puppet::EFFECT {
        // The rest is in its group (`super::puppet`).
        for def in super::puppet::PARAMS.iter() {
            out.push(Param {
                id: def.id,
                kind: kind_of(def).expect("a kind of AE's"),
                def: Some(def),
                attr: held.remove(&def.id),
            });
        }
        return Ok(out);
    }
    if let Some(ae) = ae_params(mn) {
        let def = def.ok_or(Problem::NoDefinition)?;
        for (id, kind) in ae {
            let p = def.param(id);
            let valued = matches!(
                kind,
                SLIDER
                    | FIX_SLIDER
                    | FLOAT_SLIDER
                    | ANGLE
                    | CHECKBOX
                    | COLOR
                    | POINT
                    | POINT_3D
                    | POPUP
            );
            if valued && !p.is_some_and(|p| fits(kind, &p.kind)) {
                return Err(Problem::Parameter(id));
            }
            out.push(Param {
                id,
                kind,
                def: p,
                attr: held.remove(&id),
            });
        }
    } else {
        // Its values alone do not make the list of parameters AE has of the
        // plug-in: AE 26.2.1 resets controls then ("effect controls
        // conversion"), and L3tt3rM4pp3r2 ends it.
        let def = def.ok_or(Problem::NoDefinition)?;
        if let Some(id) = misfit(effect, mn, def) {
            return Err(Problem::Parameter(id));
        }
        let own = |id: u32| old_text::is_own(mn, id) || is_stage(id, def);
        for p in def.params.iter().filter(|p| !own(p.id)) {
            if let Some(kind) = kind_in(mn, p) {
                out.push(Param {
                    id: p.id,
                    kind,
                    def: Some(p),
                    attr: held.remove(&p.id),
                });
            }
        }
    }
    // Written with their layer (`tdps`).
    let stages = out.iter().filter(|p| p.kind == LAYER);
    for id in stages.map(|p| layer_stage_id(p.id)).collect::<Vec<_>>() {
        held.remove(&id);
    }
    for (id, a) in held {
        if !at_default(a, def.and_then(|d| d.param(id)), [0.; 2]) {
            return Err(Problem::Parameter(id));
        }
    }
    Ok(out)
}

/// Parameter `id` of effect `mn` as AE names it.
pub(super) fn param_name(mn: &str, id: u32) -> String {
    let own: &[(&str, i32)] = match mn {
        paint::EFFECT => &paint::PARAMS,
        puppet::EFFECT => &puppet::PARAMS,
        _ => &[],
    };
    match own.iter().find(|(_, n)| *n as u32 == id) {
        Some((name, _)) => (*name).to_owned(),
        None => format!("{mn}-{id:04}"),
    }
}

/// A value at its definition's default, unkeyed and without expression
/// (AE writes no stream for it, and counts one it finds as set). A point
/// is in layer pixels (`size`: the layer's), as BAE sets a new effect's.
fn at_default(a: &AttrSpec, p: Option<&EffectParamDef>, size: [f64; 2]) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    a.keyframes.is_empty()
        && a.expression.is_none()
        && match (a.value.as_ref(), p.and_then(|p| p.default.as_ref())) {
            (None, _) => true,
            (Some(v), Some(d)) => {
                same(v, d) || {
                    let [x, y, z] = point_default(p, size);
                    match v {
                        Value::Vec2([vx, vy]) => near(*vx, x * size[0]) && near(*vy, y * size[1]),
                        Value::Vec3([vx, vy, vz]) => {
                            near(*vx, x * size[0]) && near(*vy, y * size[1]) && near(*vz, z)
                        }
                        _ => false,
                    }
                }
            }
            (Some(_), None) => false,
        }
}

/// Whether `a` is an effect's data as it is in a new effect, in a form AE has
/// not: none at all (AE 26.2.1 ends at an empty one of Colorama's), or BAE's
/// own of a curve without points or a mesh nobody pushed. AE has a new
/// effect's without being told, so nothing is written for it.
pub(super) fn no_data_yet(param: &str, a: &AttrSpec, p: Option<&EffectParamDef>) -> bool {
    match &a.value {
        Some(Value::Bytes(b)) => b.is_empty() && a.keyframes.is_empty(),
        Some(v @ Value::FloatList(_)) => {
            at_default(a, p, [0.; 2])
                && (param.starts_with(lumetri::EFFECT)
                    || super::streams::custom_data(param, v).is_err())
        }
        _ => false,
    }
}

/// Whether BAE's kind `p` can stand for AE's `kind`: popups (or a whole number:
/// which of the items), colors and points need their own; any number does for
/// the rest.
fn fits(kind: u8, p: &ParamKind) -> bool {
    match kind {
        POPUP => matches!(
            p,
            ParamKind::Popup { .. } | ParamKind::Slider { integer: true, .. }
        ),
        COLOR => matches!(p, ParamKind::Color),
        POINT => matches!(p, ParamKind::Point),
        POINT_3D => matches!(p, ParamKind::Point3d),
        _ => matches!(
            p,
            ParamKind::Slider { .. }
                | ParamKind::Angle
                | ParamKind::Checkbox
                | ParamKind::Popup { .. }
        ),
    }
}

/// The parameters of AE's own effect `match_name` that `def` (BAE's
/// definition) lacks or defines as a kind that cannot carry AE's: with
/// any, the effect is not written. None for effects AE does not ship.
pub fn missing_ae_params(match_name: &str, def: &EffectDef) -> Vec<u32> {
    let effect = PrimTree {
        name: String::new(),
        spec: Default::default(),
        children: Vec::new(),
    };
    let mut def = def.clone();
    let mut missing = Vec::new();
    while let Err(Problem::Parameter(id)) = plan(&effect, match_name, Some(&def)) {
        missing.push(id);
        def.params.push(EffectParamDef {
            id,
            name: String::new(),
            match_name: None,
            kind: match ae_params(match_name)
                .and_then(|ps| ps.into_iter().find(|p| p.0 == id))
                .map(|p| p.1)
            {
                Some(POPUP) => ParamKind::Popup { options: vec![] },
                Some(COLOR) => ParamKind::Color,
                Some(POINT) => ParamKind::Point,
                Some(POINT_3D) => ParamKind::Point3d,
                _ => ParamKind::Angle,
            },
            default: None,
            flags: Default::default(),
        });
        def.params.retain(|p| p.id != id || p.name.is_empty());
    }
    missing
}

/// Equal values, numbers of either type alike.
fn same(a: &Value, b: &Value) -> bool {
    // A checkbox travels as AE's number.
    let number = |v: &Value| match v {
        Value::Bool(on) => Some(f64::from(u8::from(*on))),
        v => v.as_f64(),
    };
    match (number(a), number(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

/// A slider's ranges, decimals and unit flags (`PF_ValueDisplayFlag_*`).
pub(super) fn slider(p: Option<&EffectParamDef>) -> Option<([f64; 4], u16, u16)> {
    match &p?.kind {
        ParamKind::Slider {
            valid_min,
            valid_max,
            slider_min,
            slider_max,
            precision,
            display,
            ..
        } => Some((
            [*valid_min, *valid_max, *slider_min, *slider_max],
            u16::from(*precision),
            match display.as_str() {
                "percent" | "fraction" => 1,
                "pixels" => 2,
                _ => 0,
            },
        )),
        _ => None,
    }
}

/// A parameter's default as the file has it; a point in the layer's pixels
/// (`size`).
pub(super) fn default_value(p: Option<&EffectParamDef>, kind: u8, size: [f64; 3]) -> Option<Value> {
    let at = |v: [f64; 3]| [v[0] * size[0], v[1] * size[1], v[2] * size[2]];
    match kind {
        POINT | POINT_3D => {
            let [x, y, z] = at(point_default(p, [size[0], size[1]]));
            Some(match kind {
                POINT => Value::Vec2([x, y]),
                _ => Value::Vec3([x, y, z]),
            })
        }
        COLOR => p?.default.clone(),
        _ => Some(Value::Float(default_number(p))),
    }
}

/// The definition's default as a number (popups and checkboxes too).
fn default_number(p: Option<&EffectParamDef>) -> f64 {
    match p.and_then(|p| p.default.as_ref()) {
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(v) => v.as_f64().unwrap_or(0.),
        None => 0.,
    }
}

/// A point parameter's default as a fraction of the layer (`size`).
fn point_default(p: Option<&EffectParamDef>, size: [f64; 2]) -> [f64; 3] {
    let Some(p) = p else {
        return [0.; 3];
    };
    let (xy, z) = match &p.default {
        Some(Value::Vec2(v)) => (*v, 0.),
        Some(Value::Vec3(v)) => ([v[0], v[1]], v[2]),
        _ => return [0.; 3],
    };
    let [x, y] = match p.flags.point_default_space() {
        PointDefaultSpace::LayerFraction => xy,
        PointDefaultSpace::AeReference => [xy[0] / 640., xy[1] / 360.],
        PointDefaultSpace::Pixels => [xy[0] / size[0].max(1.), xy[1] / size[1].max(1.)],
    };
    [x, y, z]
}

/// 16.16 fixed point.
fn fix(v: f64) -> u32 {
    (v * 65536.).round() as i32 as u32
}

/// A slider's default, ranges (valid, then the slider's), decimals and unit in
/// its definition (`pard`), of `kind`.
fn put_slider(d: &mut [u8; 148], kind: u8, dflt: f64, range: [f64; 4], decimals: u16, unit: u16) {
    d[15] = kind;
    if kind == FLOAT_SLIDER {
        double(d, 56, dflt);
        for (at, v) in (104..).step_by(4).zip(range.into_iter().chain([dflt])) {
            put(d, at, (v as f32).to_be_bytes());
        }
        put(d, 124, decimals.to_be_bytes());
        put(d, 126, unit.to_be_bytes());
        return;
    }
    let number = |v| match kind {
        SLIDER => v as i32 as u32,
        _ => fix(v),
    };
    word(d, 56, number(dflt));
    for (at, v) in (124..).step_by(4).zip(range.into_iter().chain([dflt])) {
        word(d, at, number(v));
    }
    if kind == FIX_SLIDER {
        put(d, 144, decimals.to_be_bytes());
        put(d, 146, unit.to_be_bytes());
    }
}

/// The definition (`pard`) of parameter `name` (`tdmn`) with the kind of slider
/// AE has, where BAE up to 0.2.2 wrote a floating-point one for an obsolete
/// effect's ([`FIXED_POINT`]).
pub(in crate::aep) fn with_aes_kind(name: &str, pard: &[u8]) -> Option<[u8; 148]> {
    let (mn, id) = name.rsplit_once('-')?;
    let (_, whole) = FIXED_POINT.iter().find(|(m, _)| *m == mn)?;
    let mut d: [u8; 148] = pard.try_into().ok()?;
    if d[15] != FLOAT_SLIDER {
        return None;
    }
    let whole = whole.contains(&id.parse().ok()?);
    let f = Fields(pard);
    let range = [104, 108, 112, 116].map(|at| f.f32(at).map_or(0., f64::from));
    let short = |at: usize| u16::from_be_bytes([pard[at], pard[at + 1]]);
    let (dflt, decimals, unit) = (f.f64(56)?, short(124), short(126));
    d[56..].fill(0);
    let kind = if whole { SLIDER } else { FIX_SLIDER };
    put_slider(&mut d, kind, dflt, range, decimals, unit);
    Some(d)
}

/// Whether effect `mn` is one of AE's obsolete ones [`FIXED_POINT`] lists.
pub(super) fn is_obsolete(mn: &str) -> bool {
    FIXED_POINT.iter().any(|(m, _)| *m == mn)
}

/// A parameter's definition as AE writes it (`pard`, the SDK's
/// `PF_ParamDef`; read back by `super::super::pard`), and the string after
/// it (`pdnm`: a popup's items, a checkbox's caption). `size`: the layer's,
/// for point defaults.
fn pard(kind: u8, p: Option<&EffectParamDef>, size: [f64; 2]) -> ([u8; 148], Option<String>) {
    let mut d = [0; 148];
    d[15] = kind;
    if let Some(p) = p {
        fixed(&mut d[16..48], &p.name);
        let f = p.flags;
        // `PF_PUI_*`, `PF_ParamFlag_*`.
        word(
            &mut d,
            4,
            u32::from(f.hidden) << 9 | u32::from(f.disabled) << 5,
        );
        word(
            &mut d,
            48,
            u32::from(f.cannot_time_vary) << 1
                | u32::from(f.collapsed) << 5
                | u32::from(f.supervise) << 6,
        );
    }
    let dflt = default_number(p);
    let mut text = None;
    match kind {
        SLIDER | FIX_SLIDER | FLOAT_SLIDER => {
            let (range, decimals, unit) = slider(p).unwrap_or(([0.; 4], 0, 0));
            put_slider(&mut d, kind, dflt, range, decimals, unit);
        }
        ANGLE => {
            word(&mut d, 56, fix(dflt));
            word(&mut d, 60, fix(dflt));
        }
        CHECKBOX => {
            word(&mut d, 56, dflt as u32);
            d[60] = dflt as u8;
            text = Some(String::new());
            if let Some(p) = p.filter(|p| p.flags.nameless) {
                d[16..48].fill(0);
                text = Some(p.name.clone());
            }
        }
        COLOR => {
            if let Some(Value::Color([r, g, b, a])) = p.and_then(|p| p.default.as_ref()) {
                let c = |v: f64| (v.clamp(0., 1.) * 255.).round() as u8;
                put(&mut d, 56, [c(*a), c(*r), c(*g), c(*b)]);
                put(&mut d, 60, [c(*a), c(*r), c(*g), c(*b)]);
            }
        }
        POINT => {
            let [x, y, _] = point_default(p, size);
            word(&mut d, 56, fix(x));
            word(&mut d, 60, fix(y));
            word(&mut d, 68, fix(x * 100.));
            word(&mut d, 72, fix(y * 100.));
        }
        POINT_3D => {
            let v = point_default(p, size);
            for (i, c) in v.into_iter().enumerate() {
                double(&mut d, 56 + 8 * i, c);
                double(&mut d, 80 + 8 * i, c * 100.);
            }
        }
        POPUP => {
            let options = match p.map(|p| &p.kind) {
                Some(ParamKind::Popup { options }) => options.as_slice(),
                _ => &[],
            };
            let n = options.len() as u16;
            let chosen = (dflt as u16).clamp(1, n.max(1));
            word(&mut d, 56, u32::from(chosen));
            put(&mut d, 60, n.to_be_bytes());
            put(&mut d, 62, chosen.to_be_bytes());
            text = Some(options.join("|"));
        }
        LAYER => word(&mut d, 128, p.map_or(0, |p| p.flags.default_ref) as u32),
        PATH => {
            let mask = p.map_or(0, |p| p.flags.default_ref) as u32;
            word(&mut d, 56, mask);
            word(&mut d, 64, mask);
        }
        GROUP_END => d[7] = 8,
        // A button's caption follows it; without it AE reports the
        // project's data as missing. Those of AE's own effects have no name.
        BUTTON => {
            if p.is_none_or(|p| p.flags.ae_type.is_none()) {
                d[16..48].fill(0);
            }
            d[58] = 100;
            text = Some(p.map(|p| p.name.clone()).unwrap_or_default());
        }
        _ => {}
    }
    (d, text)
}

/// `a` with its values as AE's kind keeps them: checkboxes and popups as
/// numbers; an expression alone gets the default as its value.
pub(super) fn as_kind(a: &AttrSpec, kind: u8, p: Option<&EffectParamDef>) -> AttrSpec {
    let mut a = a.clone();
    let number = |v: &mut Value| {
        if matches!(
            kind,
            SLIDER | FIX_SLIDER | FLOAT_SLIDER | ANGLE | CHECKBOX | POPUP
        ) {
            match v {
                Value::Bool(b) => *v = Value::Float(f64::from(u8::from(*b))),
                Value::Int(n) => *v = Value::Float(*n as f64),
                _ => {}
            }
        }
    };
    if a.value.is_none() && a.keyframes.is_empty() {
        a.value = p.and_then(|p| p.default.clone());
    }
    if let Some(v) = a.value.as_mut() {
        number(v);
    }
    for k in a.keyframes.values_mut() {
        number(&mut k.value);
    }
    a
}

impl Chunks {
    /// A parameter row without a value (group start and end, a button,
    /// AE's own controls): AE writes it whatever is set.
    fn row(&mut self, mn: &str, timing: Timing) {
        let mut prop = Self::group("-_0_/-");
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, 1]);
        info[5] = 1;
        info[9] = 1;
        word(&mut info, 12, timing.base);
        double(&mut info, 16, 0.0001);
        for at in [24, 32, 40, 48] {
            double(&mut info, at, 1.);
        }
        info[59] = 8;
        info[60] = 9;
        info[72] = 0x80;
        prop.leaf(b"tdb4", &info);
        prop.leaf(b"cdat", &[0; 40]);
        self.match_name(mn);
        self.list(b"tdbs", prop);
    }

    /// One effect of layer `t` (its matchName and `sspc`), for
    /// [`Self::effects`]; `defaults`: what is at its default too.
    #[expect(clippy::too_many_arguments, reason = "what an effect is written from")]
    pub(super) fn effect<'e>(
        effect: &'e PrimTree,
        t: &PrimTree,
        timing: Timing,
        layer: u32,
        (size, sourced): ([f64; 3], bool),
        layer_id: &dyn Fn(&str) -> Option<u32>,
        defs: &Definitions<'_>,
        defaults: bool,
    ) -> Result<(&'e str, Self)> {
        let mn = string(effect, "match_name")
            .map(ae_name)
            .ok_or_else(|| format_error("missing effect match name"))?;
        let kept = defs.as_ae_keeps(mn, &effect.spec);
        let mut own = std::borrow::Cow::Borrowed(effect);
        for (id, value) in kept {
            let attr = bae_model::effect::param_attr(id);
            let value = AttrSpec::with_value(value);
            own.to_mut().spec.attrs.insert(attr.into(), value);
        }
        let definition = defs.of(&own);
        let own = as_ae_keeps(&own, definition.def.as_deref());
        let effect = &*own;
        if unknown_layout(mn, &definition) {
            return Err(format_error(format!("effect {mn}: {:?}", Problem::Layout)));
        }
        let Definition { def, part } = definition;
        // Its data has the chosen profiles; its menus say nothing.
        let chosen = def.as_deref().map_or(&[][..], |d| &d.params);
        let chosen = (chosen.iter())
            .filter(|p| profiles::choice(&effect.spec.attrs, mn, p).is_some())
            .map(|p| p.id);
        let mut plain = std::borrow::Cow::Borrowed(effect);
        for id in chosen.collect::<Vec<_>>() {
            let nothing = AttrSpec::with_value(Value::Int(0));
            let attrs = &mut plain.to_mut().spec.attrs;
            attrs.insert(bae_model::effect::param_attr(id).into(), nothing);
        }
        let state = (def.as_deref()).and_then(|d| profiles::data(mn, &effect.spec.attrs, d));
        let effect = &*plain;
        let mut params = plan(effect, mn, def.as_deref())
            .map_err(|e| format_error(format!("effect {mn}: {e:?}")))?;
        let data = (def.as_deref()).and_then(|def| shown::data(mn, &effect.spec, def));
        if let (Some(data), Some(c)) = (&data, shown::controls(mn))
            && let Some(p) = params.iter_mut().find(|p| p.id == c.data)
        {
            p.attr = Some(data);
        }
        // Not renamed: AE shows the effect's name in its own language; AE
        // keeps the name it showed in `fnam`. One an expression names is
        // written as a name of its own: AE 26.2.1 in Chinese turns off
        // `effect("Slider Control")(1)` when it shows 滑块控制.
        let name = name(effect);
        let renamed = defs.is_quoted(name)
            || def.as_ref().is_none_or(|d| d.name != name)
                && !defs.default_names(mn).iter().any(|n| n == name);
        let mut stream = Self::default();
        let mut display = Self::default();
        display.text(match (&def, renamed) {
            (_, false) => name,
            (Some(d), true) => &d.name,
            (None, true) => mn,
        });
        stream.leaf(b"fnam", &display.0);
        let mut table = Self::default();
        let mut props = Self::group(if renamed { name } else { "-_0_/-" });
        if !flag(effect, "enabled", true) {
            props.0[11] = 0;
        }
        // The effect's layer, the parameters, a Paint effect's strokes or
        // Puppet's pins, and Compositing Options.
        let group = u32::from(mn == paint::EFFECT || mn == puppet::EFFECT);
        table.number(b"parn", params.len() as u32 + 2 + group);
        let source = format!("{mn}-0000");
        table.match_name(&source);
        let mut input = [0; 148];
        input[51] = 2;
        word(&mut input, 128, u32::MAX);
        table.leaf(b"pard", &input);
        let mut src = Self::group("");
        src.0[11] = 3;
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, 1]);
        info[5] = 1;
        info[9] = 1;
        word(&mut info, 12, timing.base);
        double(&mut info, 16, 0.0001);
        for at in [24, 32, 40, 48] {
            double(&mut info, at, 1.);
        }
        src.leaf(b"tdb4", &info);
        src.leaf(b"cdat", &[0; 40]);
        src.number(b"tdpi", layer);
        src.number(b"tdps", 0);
        props.match_name(&source);
        props.list(b"tdbs", src);
        // How much of layer parameter `id` is read (`super::super::STAGES`).
        let stage = |id: u32| {
            let attr = bae_model::effect::param_attr(layer_stage_id(id));
            let said = effect.spec.attrs.get(attr.as_str());
            // (An exported parameter is a float.)
            let menu = said.and_then(|a| a.value.as_ref()?.as_f64());
            let first = || super::super::first_stage(mn, id);
            let menu = menu.map_or_else(first, |n| n.round() as i64);
            let mut known = super::super::STAGES.iter();
            known.find(|(n, _)| *n == menu).map_or(0, |(_, ae)| *ae)
        };
        for p in &params {
            let param = param_name(mn, p.id);
            table.match_name(&param);
            let (definition, text) = pard(p.kind, p.def, [size[0], size[1]]);
            table.leaf(b"pard", &definition);
            // Custom data's default, as AE lists it: Levels' and Curves',
            // and what a plug-in says its own is.
            let own = match p.def.and_then(|p| p.default.as_ref()) {
                Some(v @ Value::Bytes(b)) if p.kind == ARBITRARY && !b.is_empty() => Some(v),
                _ => None,
            };
            if let Some(default) = super::streams::custom_default(&param)
                .or_else(|| own.and_then(|v| super::streams::custom_data(&param, v).ok()))
            {
                table.leaf(b"aRbp", &default);
            }
            if let Some(text) = text {
                let mut s = Self::default();
                s.text(&text);
                table.leaf(b"pdnm", &s.0);
            }
            let value = p.attr.and_then(|a| {
                a.value
                    .as_ref()
                    .or_else(|| a.keyframes.values().next().map(|k| &k.value))
            });
            match p.kind {
                NO_DATA | GROUP_START | GROUP_END | BUTTON => props.row(&param, timing),
                // A layer is always there, the one it starts on too: without, AE has
                // none (and Displacement Map moves nothing). A path with no value is
                // written as none where AE would start it on a mask (Stroke's Path:
                // the first).
                LAYER | PATH
                    if p.kind == LAYER
                        || p.attr.is_some()
                        || p.def.is_some_and(|p| p.flags.default_ref != 0) =>
                {
                    let starts = p.def.map_or(0, |p| p.flags.default_ref);
                    let (tag, id) = match (p.kind, value) {
                        (LAYER, Some(Value::PrimRef(r))) => (b"tdpi", layer_id(r.as_str())),
                        (LAYER, _) if p.attr.is_none() && starts == OWN_LAYER => {
                            (b"tdpi", Some(layer))
                        }
                        (_, Some(Value::PrimRef(r))) => (b"tdli", mask_id(t, r.as_str())),
                        (LAYER, _) => (b"tdpi", None),
                        _ => (b"tdli", None),
                    };
                    let id = id.unwrap_or(0);
                    props.reference_at(&param, timing, tag, id, stage(p.id));
                }
                ARBITRARY => {
                    // A plug-in's always has a stream, at its default too:
                    // AE does not open a file without.
                    let said = p.attr.filter(|a| !no_data_yet(&param, a, p.def));
                    if let Some(a) = said {
                        props.custom(&param, a, timing)?;
                    } else if let Some(v) = own {
                        props.custom(&param, &AttrSpec::with_value(v.clone()), timing)?;
                    }
                }
                PATH => {}
                kind => {
                    // Like AE: no stream for a value at its default,
                    // nor for one shown from the effect's data
                    // (`shown::data` has it).
                    if let Some(a) = p
                        .attr
                        .filter(|a| defaults || !at_default(a, p.def, [size[0], size[1]]))
                        .filter(|_| !shown::is_shown(mn, p.id))
                    {
                        let a = as_kind(a, kind, p.def);
                        // The slider's, not the valid one.
                        let range = slider(p.def).map(|(r, _, _)| (r[2], r[3]));
                        props.effect_value(&param, &a, timing, kind, range, size)?;
                    }
                }
            }
        }
        if mn == paint::EFFECT {
            let mut strokes = [0; 148];
            strokes[15] = NO_DATA;
            table.match_name(paint::GROUP);
            table.leaf(b"pard", &strokes);
            props.strokes(effect, timing, size, layer, layer_id)?;
        }
        if mn == puppet::EFFECT {
            table.match_name(puppet::GROUP);
            let mut row = [0; 148];
            row[15] = NO_DATA;
            table.leaf(b"pard", &row);
            let group = super::puppet::group(effect, timing, size, sourced)?;
            props.subgroup(puppet::GROUP, group);
        }
        let builtin = "ADBE Effect Built In Params";
        table.match_name(builtin);
        let mut end = [0; 148];
        end[15] = NO_DATA;
        table.leaf(b"pard", &end);
        // Compositing Options: Effect Opacity, the GPU switch;
        // before them the mask the effect keeps to.
        let mut compositing = Self::group("Compositing Options");
        let limit = match value(effect, bae_model::effect::MASK_ATTR) {
            Some(Value::PrimRef(mask)) => mask_id(t, mask.as_str()),
            _ => None,
        };
        if let Some(id) = limit {
            let mut mask = Self::group("-_0_/-");
            mask.reference("ADBE Effect Path Stream Ref", timing, b"tdli", id);
            let mut parade = Self::group("-_0_/-");
            parade.subgroup("ADBE Effect Mask", mask);
            compositing.subgroup("ADBE Effect Mask Parade", parade);
        }
        compositing.attributes(effect, timing, &[builtin])?;
        props.subgroup(builtin, compositing);
        stream.list(b"parT", part.map_or(table, |p| Chunks(p.to_vec())));
        stream.list(b"tdgp", props.end());
        let state = arbitrary_map::data(mn, &effect.spec.attrs).or(state);
        match value(effect, bae_model::effect::STATE_ATTR) {
            Some(Value::Bytes(kept)) => stream.leaf(b"sdat", state.as_deref().unwrap_or(kept)),
            _ => {
                if let Some(state) = state.or_else(|| defs.new_state(mn)) {
                    stream.leaf(b"sdat", &state);
                }
            }
        }
        stream.leaf(b"pgui", &[0; 16]);
        Ok((mn, stream))
    }

    /// The layer's effects; `size`: what point parameters are a fraction
    /// of (the source's size, or the comp's for text and shape layers, which
    /// are not `sourced`);
    /// `layer_id`: a layer's id by its path (for layer parameters).
    #[expect(clippy::too_many_arguments, reason = "what an effect is written from")]
    pub(super) fn effects(
        &mut self,
        t: &PrimTree,
        timing: Timing,
        layer: u32,
        (size, sourced): ([f64; 3], bool),
        layer_id: &dyn Fn(&str) -> Option<u32>,
        defs: &Definitions<'_>,
        (marks, defaults): (bool, bool),
    ) -> Result<()> {
        let effects = children(&t.children, "effects");
        if effects.is_empty() {
            return Ok(());
        }
        let mut parade = Self::group("-_0_/-");
        for effect in effects {
            let written = Self::effect(
                effect,
                t,
                timing,
                layer,
                (size, sourced),
                layer_id,
                defs,
                defaults,
            );
            let name = string(effect, "match_name").map(ae_name);
            let (mn, stream) = match (written, name) {
                (Err(_), Some(mn)) if marks => {
                    parade.mark(mn, b"sspc", effect);
                    continue;
                }
                (written, _) => written?,
            };
            parade.match_name(mn);
            if mn == puppet::EFFECT {
                // From before this mark AE takes it for the Legacy engine's.
                parade.number(b"engv", 2);
            }
            parade.list(b"sspc", stream);
        }
        self.subgroup("ADBE Effect Parade", parade);
        Ok(())
    }
}

/// Parameter `name` on the layer its effect is on, as AE writes it, with its name
/// (`tdmn`); `own`: the stream (`tdbs`) of the effect's first parameter, that layer.
pub(in crate::aep) fn on_own_layer(name: &str, own: &[u8]) -> Option<Vec<u8>> {
    let chunks = crate::aep::parse_chunks(own, 0).ok()?;
    let field = |id: &[u8; 4], at| {
        let chunk = chunks.iter().find(|c| c.is(id))?;
        crate::aep::Fields(chunk.data).u32(at)
    };
    let timing = Timing {
        base: field(b"tdb4", 12)?,
        start: 0.,
        stretch: 1.,
        preset: false,
    };
    let mut out = Chunks(Vec::new());
    out.reference(name, timing, b"tdpi", field(b"tdpi", 0)?);
    Some(out.0)
}

/// What some of AE's own effects have besides their parameters when they are
/// new, and need in a project: without it AE 26.2 stops answering (Color Profile
/// Converter, Color Stabilizer, at times OCIO Look Transform), or renders nothing
/// when it renders without the GPU (the others). AE's other effects make do.
pub(in crate::aep) fn new_state(match_name: &str) -> Option<Vec<u8>> {
    let (len, start, flag): (_, &[u8], _) = match match_name {
        "ADBE Invert" => (9248, &[], None),
        "ADBE ProfileToProfile" => (548, &[], None),
        "ADBE Deflicker" => (16, &[0xde, 0xf1, 0x1c, 0xe4], Some(15)),
        "ADBE OCIO Look Transform" => (1324, b"TLCO", Some(40)),
        "ADBE OCIO Display Transform" => (300, b"TDCO", Some(40)),
        "ADBE OCIO Color Space Transform" => (300, b"TCCO", Some(40)),
        _ => return None,
    };
    let mut state = vec![0; len];
    state[..start.len()].copy_from_slice(start);
    if let Some(flag) = flag {
        state[flag] = 1;
    }
    Some(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::effect::ParamFlags;

    fn param(id: u32, name: &str, kind: ParamKind, default: Value) -> EffectParamDef {
        EffectParamDef {
            id,
            name: name.into(),
            match_name: None,
            kind,
            default: Some(default),
            flags: ParamFlags::default(),
        }
    }
    fn slider(lo: f64, hi: f64, integer: bool, display: &str) -> ParamKind {
        ParamKind::Slider {
            valid_min: lo,
            valid_max: hi,
            slider_min: lo / 2.,
            slider_max: hi / 2.,
            precision: if integer { 0 } else { 1 },
            integer,
            display: display.into(),
        }
    }

    /// The sliders of an obsolete effect are fixed-point, but the whole-number
    /// ones; as AE's own list has them where there is one.
    #[test]
    fn sliders_of_obsolete_effects_are_of_aes_kinds() {
        let slider = |id| {
            let kind = slider(0., 100., false, "none");
            param(id, "Slider", kind, Value::Float(0.))
        };
        assert_eq!(kind_in("ADBE Box Blur", &slider(1)), Some(FIX_SLIDER));
        assert_eq!(kind_in("ADBE Box Blur", &slider(2)), Some(SLIDER));
        assert_eq!(kind_in("ADBE Exposure", &slider(3)), Some(FLOAT_SLIDER));
        let mut known = slider(1);
        known.flags.ae_type = Some(FLOAT_SLIDER);
        assert_eq!(kind_in("ADBE Box Blur", &known), Some(FLOAT_SLIDER));
    }

    /// What the writer puts in `pard` reads back (`super::super::pard`) as
    /// the definition it came from.
    #[test]
    fn pard_reads_back_as_its_definition() {
        let cases = [
            (
                SLIDER,
                param(
                    1,
                    "Iterations",
                    slider(2., 50., true, "none"),
                    Value::Int(3),
                ),
            ),
            (
                FIX_SLIDER,
                param(
                    2,
                    "Opacity",
                    slider(0., 1., false, "fraction"),
                    Value::Float(0.5),
                ),
            ),
            (
                FLOAT_SLIDER,
                param(
                    3,
                    "Blurriness",
                    slider(0., 3000., false, "pixels"),
                    Value::Float(25.),
                ),
            ),
            (
                ANGLE,
                param(4, "Angle", ParamKind::Angle, Value::Float(90.)),
            ),
            (
                CHECKBOX,
                param(5, "Invert", ParamKind::Checkbox, Value::Bool(true)),
            ),
            (
                COLOR,
                param(
                    6,
                    "Color",
                    ParamKind::Color,
                    Value::Color([1., 0., 0.2, 1.]),
                ),
            ),
            (
                POPUP,
                param(
                    7,
                    "Dimensions",
                    ParamKind::Popup {
                        options: vec!["Both".into(), "Horizontal".into(), "Vertical".into()],
                    },
                    Value::Int(2),
                ),
            ),
        ];
        for (kind, def) in cases {
            let (bytes, text) = pard(kind, Some(&def), [640., 360.]);
            let mn = format!("X-{:04}", def.id);
            let back = super::super::super::pard::param(&mn, &bytes, text.as_deref()).unwrap();
            assert_eq!((back.id, &back.kind), (def.id, &def.kind), "{kind}");
            let near = match (&back.default, &def.default) {
                (Some(Value::Color(a)), Some(Value::Color(b))) => {
                    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
                }
                (Some(a), Some(b)) => same(a, b),
                _ => false,
            };
            assert!(near, "{kind}: {:?} {:?}", back.default, def.default);
        }
        // Points: AE keeps the default as a percentage of the layer.
        let mut center = param(8, "Center", ParamKind::Point, Value::Vec2([320., 90.]));
        center.flags.reference_point_default = true;
        let (bytes, _) = pard(POINT, Some(&center), [1280., 720.]);
        let back = super::super::super::pard::param("X-0008", &bytes, None).unwrap();
        assert_eq!(back.default, Some(Value::Vec2([0.5, 0.25])));
        // A button: its caption after it, none in the name.
        let (bytes, text) = pard(
            BUTTON,
            Some(&param(
                9,
                "Swap Colors",
                ParamKind::Button,
                Value::Bool(false),
            )),
            [1.; 2],
        );
        assert_eq!((bytes[16], text.as_deref()), (0, Some("Swap Colors")));
    }

    /// A plug-in's parameter is written with the type it declared (or the
    /// .aep it came from said): a fixed slider stays fixed, a parameter
    /// without data is not written as a button. Without one, the kind is
    /// told from the definition as before.
    #[test]
    fn a_plugins_declared_parameter_type_is_written() {
        let mut fixed = param(
            1,
            "Brightness",
            slider(0., 4., false, "none"),
            Value::Float(1.),
        );
        assert_eq!(kind_of(&fixed), Some(FLOAT_SLIDER));
        fixed.flags.ae_type = Some(FIX_SLIDER);
        assert_eq!(kind_of(&fixed), Some(FIX_SLIDER));
        let mut no_data = param(2, "Hidden", ParamKind::Button, Value::Bool(false));
        assert_eq!(kind_of(&no_data), Some(BUTTON));
        no_data.flags.ae_type = Some(NO_DATA);
        assert_eq!(kind_of(&no_data), Some(NO_DATA));
        // Read from an .aep: the type AE wrote comes back with it.
        for (kind, def) in [(FIX_SLIDER, &fixed), (FLOAT_SLIDER, &fixed)] {
            let (bytes, text) = pard(kind, Some(def), [640., 360.]);
            let back = super::super::super::pard::param("X-0001", &bytes, text.as_deref()).unwrap();
            assert_eq!(back.flags.ae_type, Some(kind));
            assert_eq!(kind_of(&back), Some(kind));
        }
    }

    /// Path and layer parameters say what they are on where AE would start
    /// them on something else: a path with no mask is written as none where
    /// AE starts it on one (Stroke's Path: the first); one that has a mask is
    /// written with that mask's id, one left at AE's start is left out. A layer
    /// is always written, as in AE's own files: the effect's own too, which a
    /// parameter nobody touched starts on.
    #[test]
    fn references_are_written_where_ae_would_start_elsewhere() {
        use crate::aep::{Chunk, Fields, parse_chunks};
        use bae_model::{PrimPath, PrimSpec};
        let on = |id, name, kind, default_ref| {
            let mut p = param(id, name, kind, Value::Bool(false));
            p.default = None;
            p.flags.default_ref = default_ref;
            p
        };
        let def = EffectDef {
            match_name: "X Along Path".into(),
            name: "Along Path".into(),
            category: String::new(),
            plugin: None,
            params: vec![
                on(1, "Path", ParamKind::Path, 1),
                on(2, "Other Path", ParamKind::Path, 1),
                on(3, "Third Path", ParamKind::Path, 0),
                on(4, "Map", ParamKind::Layer, OWN_LAYER),
                on(5, "Other Map", ParamKind::Layer, OWN_LAYER),
                on(6, "No Map", ParamKind::Layer, 0),
            ],
            thread_safe: true,
            gpu: false,
        };
        let tree = |name: &str, spec: PrimSpec, children: Vec<PrimTree>| PrimTree {
            name: name.into(),
            spec,
            children,
        };
        let mut effect = PrimSpec::def(bae_model::PrimType::EFFECT);
        effect.attrs.insert(
            "match_name".into(),
            AttrSpec::with_value(Value::String(def.match_name.clone())),
        );
        let second = PrimPath::new("/comps/C/layers/L/masks/B").unwrap();
        effect.attrs.insert(
            "param:0002".into(),
            AttrSpec::with_value(Value::PrimRef(second)),
        );
        // None, chosen in its menu.
        effect.attrs.insert(
            "param:0005".into(),
            AttrSpec::with_value(Value::String(String::new())),
        );
        let mask = || PrimSpec::def(bae_model::PrimType::MASK);
        let layer = tree(
            "L",
            PrimSpec::default(),
            vec![
                tree(
                    "masks",
                    PrimSpec::default(),
                    vec![tree("A", mask(), vec![]), tree("B", mask(), vec![])],
                ),
                tree(
                    "effects",
                    PrimSpec::default(),
                    vec![tree("Along_Path", effect, vec![])],
                ),
            ],
        );
        let mut out = Chunks(Vec::new());
        let timing = Timing {
            base: 24,
            start: 0.,
            stretch: 1.,
            preset: false,
        };
        let defs = |m: &str| (m == def.match_name).then(|| def.clone());
        let nothing = Interchange::new(crate::format::Generator {
            name: "test".into(),
            version: String::new(),
        });
        let defs = Definitions::new(&nothing, &defs);
        out.effects(
            &layer,
            timing,
            1,
            ([100.; 3], true),
            &|_| None,
            &defs,
            (false, false),
        )
        .unwrap();
        fn references(chunks: &[Chunk<'_>], out: &mut Vec<(String, Option<u32>)>) {
            let mut name = None;
            for c in chunks {
                if c.is(b"tdmn") {
                    name = Some(Fields(c.data).cstr(0, c.data.len()));
                } else if c.is_list(b"tdbs")
                    // Not the effect's own layer (`-0000`).
                    && let Some(n) = name
                        .take()
                        .filter(|n| n.starts_with("X Along Path-") && !n.ends_with("-0000"))
                {
                    let id = c.child(b"tdli").or_else(|| c.child(b"tdpi"));
                    out.push((n, id.and_then(|t| Fields(t.data).u32(0))));
                } else {
                    references(&c.children, out);
                }
            }
        }
        let mut found = Vec::new();
        references(&parse_chunks(&out.0, 0).unwrap(), &mut found);
        assert_eq!(
            found,
            [
                ("X Along Path-0001".to_owned(), Some(0)),
                ("X Along Path-0002".to_owned(), Some(2)),
                ("X Along Path-0004".to_owned(), Some(1)),
                ("X Along Path-0005".to_owned(), Some(0)),
                ("X Along Path-0006".to_owned(), Some(0)),
            ]
        );
    }

    /// An effect with its default name is written without one (AE shows it in
    /// its own language), unless an expression anywhere in the project has
    /// that name between quotes.
    #[test]
    fn an_effect_an_expression_names_keeps_that_name() {
        use crate::aep::{nested_utf8, parse_chunks};
        use bae_model::{Expression, PrimSpec};
        let defs = |m: &str| {
            (m == "X Knob").then(|| EffectDef {
                match_name: m.into(),
                name: "Knob Control".into(),
                category: String::new(),
                plugin: None,
                params: vec![],
                thread_safe: true,
                gpu: false,
            })
        };
        let tree = |name: &str, attrs: &[(&str, AttrSpec)], children| PrimTree {
            name: name.into(),
            spec: PrimSpec {
                attrs: attrs.iter().map(|(n, a)| (*n, a.clone())).collect(),
                ..PrimSpec::default()
            },
            children,
        };
        let text = |s: &str| AttrSpec::with_value(Value::String(s.into()));
        let knob = |name| {
            tree(
                "K",
                &[("match_name", text("X Knob")), ("name", text(name))],
                vec![],
            )
        };
        let written = |name, source: &str| {
            let mut doc = Interchange::new(crate::format::Generator {
                name: "test".into(),
                version: String::new(),
            });
            let mut opacity = AttrSpec::with_value(Value::Float(100.));
            opacity.expression = Some(Expression::new(source));
            let other = tree("Other", &[("opacity", opacity)], vec![]);
            doc.prims = vec![tree("comps", &[], vec![other])];
            let layer = tree("L", &[], vec![tree("effects", &[], vec![knob(name)])]);
            let timing = Timing {
                base: 24,
                start: 0.,
                stretch: 1.,
                preset: false,
            };
            let mut out = Chunks(Vec::new());
            let defs = Definitions::new(&doc, &defs);
            let size = ([100.; 3], true);
            out.effects(&layer, timing, 1, size, &|_| None, &defs, (false, false))
                .unwrap();
            fn names(chunks: &[crate::aep::Chunk<'_>], out: &mut Vec<String>) {
                for c in chunks {
                    if c.is_list(b"sspc") {
                        let group = c.list_child(b"tdgp").unwrap();
                        out.extend(nested_utf8(group.child(b"tdsn").unwrap().data));
                    } else {
                        names(&c.children, out);
                    }
                }
            }
            let mut found = Vec::new();
            names(&parse_chunks(&out.0, 0).unwrap(), &mut found);
            let [name] = found.try_into().unwrap();
            name
        };
        let mine = "Knob Control";
        for source in [
            r#"effect("Knob Control")(1)"#,
            r#"comp("A").layer("L").effect('Knob Control')(1)"#,
            "// it's\nthisComp.layer('L').effect('Knob Control')(1)",
        ] {
            assert_eq!(written(mine, source), mine, "{source}");
        }
        assert_eq!(written(mine, r#"effect("Knob Control 2")(1)"#), "-_0_/-");
        assert_eq!(written(mine, "effect(1)(1) // Knob Control"), "-_0_/-");
        assert_eq!(written("Knob Control 2", "1"), "Knob Control 2");
    }

    /// AE does not open a project with a longer match name than it has room for, so
    /// an effect and its parameters are written by what AE keeps of it.
    #[test]
    fn a_long_match_name_is_written_as_ae_knows_it() {
        use crate::aep::{Chunk, Fields, parse_chunks};
        use bae_model::PrimSpec;
        let whole = "Universe_Transitions_Inside_Cube";
        let known = "Universe_Transitions_Inside_Cub";
        let def = EffectDef {
            match_name: known.into(),
            name: "Inside Cube".into(),
            category: String::new(),
            plugin: None,
            params: vec![param(
                9_999_990,
                "Seed",
                ParamKind::Checkbox,
                Value::Bool(false),
            )],
            thread_safe: true,
            gpu: false,
        };
        let tree = |name: &str, children| PrimTree {
            name: name.into(),
            spec: PrimSpec::default(),
            children,
        };
        // As a project of an earlier BAE has it, and as one of today's.
        for name in [whole, known] {
            let mut effect = tree("Cube", vec![]);
            let attrs = &mut effect.spec.attrs;
            let set = |v| AttrSpec::with_value(v);
            attrs.insert("match_name".into(), set(Value::String(name.into())));
            attrs.insert("param:9999990".into(), set(Value::Bool(true)));
            let layer = tree("L", vec![tree("effects", vec![effect])]);
            let defs = |m: &str| (bae_model::effect::ae_name(m) == known).then(|| def.clone());
            let nothing = Interchange::new(crate::format::Generator {
                name: "test".into(),
                version: String::new(),
            });
            let timing = Timing {
                base: 24,
                start: 0.,
                stretch: 1.,
                preset: false,
            };
            let mut out = Chunks(Vec::new());
            let defs = Definitions::new(&nothing, &defs);
            let size = ([100.; 3], true);
            out.effects(&layer, timing, 1, size, &|_| None, &defs, (false, false))
                .unwrap();
            fn names(chunks: &[Chunk<'_>], out: &mut Vec<String>) {
                for c in chunks {
                    if c.is(b"tdmn") {
                        out.push(Fields(c.data).cstr(0, c.data.len()));
                    }
                    names(&c.children, out);
                }
            }
            let mut found = Vec::new();
            names(&parse_chunks(&out.0, 0).unwrap(), &mut found);
            assert!(found.iter().any(|n| n == known), "{found:?}");
            let seed = "Universe_Transitions_Inside_Cub-9999990";
            assert!(found.iter().any(|n| n == seed), "{found:?}");
            assert!(!found.iter().any(|n| n.starts_with(whole)), "{found:?}");
        }
    }

    /// AE's parameters in AE's order; BAE's own parameters are left out when
    /// at their defaults and make the effect unwritable when set.
    #[test]
    fn effects_are_planned_from_ae_kinds_and_bae_definitions() {
        let def = EffectDef {
            match_name: "ADBE Box Blur2".into(),
            name: "Fast Box Blur".into(),
            category: String::new(),
            plugin: None,
            params: vec![
                param(
                    1,
                    "Blur Radius",
                    slider(0., 3000., false, "none"),
                    Value::Float(0.),
                ),
                param(
                    2,
                    "Iterations",
                    slider(1., 50., true, "none"),
                    Value::Int(3),
                ),
                param(
                    3,
                    "Blur Dimensions",
                    ParamKind::Popup {
                        options: vec!["a".into(), "b".into(), "c".into()],
                    },
                    Value::Int(1),
                ),
                param(
                    4,
                    "Repeat Edge Pixels",
                    ParamKind::Checkbox,
                    Value::Bool(false),
                ),
                param(
                    65537,
                    "Input Stage",
                    ParamKind::Popup {
                        options: vec!["x".into()],
                    },
                    Value::Int(1),
                ),
            ],
            thread_safe: true,
            gpu: false,
        };
        let mut effect = PrimTree {
            name: "Fast_Box_Blur".into(),
            spec: Default::default(),
            children: vec![],
        };
        let set = |e: &mut PrimTree, k: &str, v: Value| {
            e.spec.attrs.insert(k.into(), AttrSpec::with_value(v));
        };
        set(&mut effect, "param:0003", Value::Int(2));
        set(&mut effect, "param:65537", Value::Int(1));
        let plan = plan(&effect, "ADBE Box Blur2", Some(&def)).unwrap();
        let kinds: Vec<_> = plan
            .iter()
            .map(|p| (p.id, p.kind, p.attr.is_some()))
            .collect();
        assert_eq!(
            kinds,
            [
                (1, FIX_SLIDER, false),
                (2, SLIDER, false),
                (3, POPUP, true),
                (4, CHECKBOX, false)
            ]
        );
        set(&mut effect, "param:65537", Value::Int(3));
        assert_eq!(plan_err(&effect, &def), Some(Problem::Parameter(65537)));
        assert_eq!(
            super::plan(&effect, "ADBE Box Blur2", None).err(),
            Some(Problem::NoDefinition)
        );
        let mut short = def.clone();
        short.params.remove(1);
        effect.spec.attrs.remove("param:65537");
        assert_eq!(plan_err(&effect, &short), Some(Problem::Parameter(2)));
    }

    fn plan_err(effect: &PrimTree, def: &EffectDef) -> Option<Problem> {
        super::plan(effect, &def.match_name, Some(def)).err()
    }

    #[test]
    fn ae_params_are_found_by_match_name() {
        let fill = ae_params("ADBE Fill").unwrap();
        assert_eq!(
            fill,
            [
                (1, PATH),
                (7, CHECKBOX),
                (2, COLOR),
                (6, CHECKBOX),
                (3, FIX_SLIDER),
                (4, FIX_SLIDER),
                (5, FIX_SLIDER)
            ]
        );
        let blur = ae_params("ADBE Box Blur2").unwrap();
        assert_eq!(
            blur,
            [(1, FIX_SLIDER), (2, SLIDER), (3, POPUP), (4, CHECKBOX)]
        );
        assert!(ae_params("ADBE Fil").is_none());
        assert!(ae_params("Pseudo/abc").is_none());
        // Every entry reads to the end of the table.
        let mut rest = AE_PARAMS;
        let mut n = 0;
        while let Some(end) = rest.iter().position(|&b| b == 0) {
            let name = std::str::from_utf8(&rest[..end]).unwrap();
            assert!(ae_params(name).is_some(), "{name}");
            rest = &rest[end + 2 + 2 * usize::from(rest[end + 1])..];
            n += 1;
        }
        assert_eq!(n, 293);
    }
}
