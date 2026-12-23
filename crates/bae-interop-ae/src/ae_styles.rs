//! AE's layer styles as the interchange carries them → BAE's own layer
//! styles (`bae_model::layer_styles`), which BAE renders and edits.
//!
//! The interchange keeps AE's properties under `ADBE Layer Styles` on the
//! layer, as the `.aep` reader and the script bridge read them, and whether
//! the group and each style added are on as the values of the groups
//! themselves (`ae:ADBE_Layer_Styles`, `ae:ADBE_Layer_Styles:dropShadow-2Fenabled`
//! …): AE keeps no property for that, and a style at its defaults has
//! nothing else to show it is there.
use crate::names::{self, Segment};
use bae_model::effect::param_attr;
use bae_model::layer_styles::{self as styles, Control, Field, GROUPS};
use bae_model::{AttrSpec, PrimSpec, PrimTree, PrimType, Value};
use std::collections::BTreeMap;

use crate::aep::LAYER_STYLES;

/// BAE has no Pattern Overlay: its properties stay on the layer as AE's.
const PATTERN: &str = "patternFill/enabled";

/// What [`take_over`] did.
pub(crate) struct TakenOver {
    /// The layer's styles, as BAE's prim.
    pub styles: PrimTree,
    /// A Pattern Overlay, kept as AE's properties.
    pub pattern: bool,
}

/// The style property AE's words `attr` name on a layer.
pub(crate) fn field_of(attr: &str) -> Option<&'static Field> {
    let path = names::decode(attr)?;
    let [root, group, .., property] = &path[..] else {
        return None;
    };
    if root.match_name != LAYER_STYLES {
        return None;
    }
    let group = match group.match_name.as_str() {
        "ADBE Blend Options Group" => &GROUPS[0],
        g => styles::group(g.strip_suffix("/enabled")?)?,
    };
    let mut fields = group.fields.iter();
    fields.find(|f| f.match_name == property.match_name)
}

/// AE's values in `a` as BAE's field `f` keeps them.
pub(crate) fn retype(f: &Field, a: &mut AttrSpec) {
    if let Some(v) = &mut a.value {
        *v = typed(f.kind, v);
    }
    for k in a.keyframes.values_mut() {
        k.value = typed(f.kind, &k.value);
    }
}

/// Takes a layer's AE layer styles (in `attrs`) over as BAE's own styles
/// prim; what BAE has no place for (Pattern Overlay's properties) stays in
/// `attrs`. `None` when `attrs` do not say whether the group is on: an
/// interchange from before that was carried, whose AE properties stay as
/// they were (a script export lists every style's, added or not).
pub(crate) fn take_over(attrs: &mut BTreeMap<String, AttrSpec>) -> Option<TakenOver> {
    let root = names::encode_names(&[LAYER_STYLES]);
    let on = attrs.get(&root)?.value.as_ref().and_then(switch)?;
    attrs.remove(&root);
    let mut params = BTreeMap::new();
    let mut set = |id: u32, a: AttrSpec| {
        params.insert(param_attr(id), a);
    };
    let initial = |f: &Field| AttrSpec::with_value(f.initial());
    // Blending Options are always there.
    set(GROUPS[0].enabled, AttrSpec::with_value(Value::Bool(true)));
    for f in GROUPS[0].fields {
        set(f.id, initial(f));
    }
    for g in &GROUPS[1..] {
        let key = names::encode_names(&[LAYER_STYLES, &format!("{}/enabled", g.token)]);
        let Some(state) = attrs
            .get(&key)
            .and_then(|a| a.value.as_ref())
            .and_then(switch)
        else {
            continue;
        };
        attrs.remove(&key);
        set(g.enabled, AttrSpec::with_value(Value::Bool(state)));
        for f in g.fields {
            set(f.id, initial(f));
        }
    }
    let mut pattern = false;
    let ours: Vec<(String, Vec<Segment>)> = attrs
        .keys()
        .filter_map(|k| Some((k.clone(), names::decode(k)?)))
        .filter(|(_, p)| p.first().is_some_and(|s| s.match_name == LAYER_STYLES))
        .collect();
    for (key, path) in ours {
        let group = path.get(1).map(|s| s.match_name.as_str());
        if group == Some(PATTERN) {
            pattern = true;
            continue;
        }
        let mn = path.last().map_or("", |s| s.match_name.as_str());
        let field = match group {
            Some("ADBE Blend Options Group") => {
                GROUPS[0].fields.iter().find(|f| f.match_name == mn)
            }
            Some(g) => g
                .strip_suffix("/enabled")
                .and_then(styles::group)
                .and_then(|g| {
                    // A style not added has no properties to keep.
                    params.contains_key(&param_attr(g.enabled)).then_some(())?;
                    g.fields.iter().find(|f| f.match_name == mn)
                }),
            None => None,
        };
        match field {
            Some(f) => {
                let mut a = attrs.remove(&key).expect("listed above");
                retype(f, &mut a);
                params.insert(param_attr(f.id), a);
            }
            // A property of a style not added (a script export lists them
            // all), or one BAE's styles do not have: left as AE's.
            None if group.is_some_and(|g| {
                g.strip_suffix("/enabled")
                    .and_then(styles::group)
                    .is_some_and(|g| !params.contains_key(&param_attr(g.enabled)))
            }) =>
            {
                attrs.remove(&key);
            }
            None => {}
        }
    }
    let mut spec = PrimSpec {
        prim_type: Some(PrimType::EFFECT),
        ..Default::default()
    };
    let text = |s: &str| AttrSpec::with_value(Value::String(s.into()));
    spec.attrs
        .insert("match_name".into(), text(styles::RENDER_ID));
    spec.attrs.insert("name".into(), text("Layer Styles"));
    spec.attrs
        .insert("enabled".into(), AttrSpec::with_value(Value::Bool(on)));
    spec.attrs.extend(params);
    Some(TakenOver {
        styles: PrimTree {
            name: styles::PRIM.into(),
            spec,
            children: Vec::new(),
        },
        pattern,
    })
}

/// A group's on/off value: a boolean, or AE's number.
fn switch(v: &Value) -> Option<bool> {
    v.as_bool().or_else(|| v.as_f64().map(|n| n != 0.))
}

/// AE's value of a property as BAE's field of `kind` keeps it: switches as
/// booleans, menus as integers, a point in two dimensions.
fn typed(kind: Control, v: &Value) -> Value {
    match (kind, v) {
        (Control::Switch(_), v) => switch(v).map_or_else(|| v.clone(), Value::Bool),
        (Control::Menu(..), v) => v
            .as_f64()
            .map_or_else(|| v.clone(), |n| Value::Int(n.round() as i64)),
        (Control::Point, Value::Vec3(p)) => Value::Vec2([p[0], p[1]]),
        _ => v.clone(),
    }
}
