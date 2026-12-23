//! Essential Graphics (AE 26): a comp publishes properties of the prims
//! inside it under its own names, in groups and with comments, and every
//! pre-comp layer showing the comp can give them other values (its
//! Essential Properties) without changing the comp.
//!
//! Layout: `<comp>/essential` holds the list in order:
//! [`PrimType::ESSENTIAL_PROPERTY`] (`target` prim, `target_attr`, `name`),
//! [`PrimType::ESSENTIAL_GROUP`] (`name`; holds properties and comments) and
//! [`PrimType::ESSENTIAL_COMMENT`] (`name` is the text). Property prim names
//! are unique in the whole list. A pre-comp layer overrides a property with
//! the attribute `essential:<property prim name>` (value, keys and
//! expression in the layer's time); without an opinion the comp's own value
//! applies. A property can be a footage or pre-comp layer's `source` (AE's
//! replaceable media): the override names other footage or another comp.

use crate::path::PrimPath;
use crate::prim::PrimType;
use crate::stage::Stage;
use crate::value::Value;

/// The comp's child holding its list.
pub const FOLDER: &str = "essential";
/// Prefix of a pre-comp layer's override attributes.
pub const OVERRIDE_PREFIX: &str = "essential:";
/// The property of a layer that is its media.
pub const MEDIA: &str = "source";

/// One published property.
#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    /// The `EssentialProperty` prim.
    pub path: PrimPath,
    /// Its name in the list.
    pub name: String,
    /// The property it publishes.
    pub target: PrimPath,
    pub attr: String,
}

impl Property {
    /// The attribute a pre-comp layer overrides this property with.
    pub fn override_attr(&self) -> String {
        override_attr(&self.path)
    }
}

/// The override attribute for the `EssentialProperty` prim at `entry`.
pub fn override_attr(entry: &PrimPath) -> String {
    format!("{OVERRIDE_PREFIX}{}", entry.name())
}

/// `<comp>/essential`.
pub fn folder(comp: &PrimPath) -> Option<PrimPath> {
    comp.child(FOLDER).ok()
}

/// The comp's published properties, in list order (groups opened).
pub fn properties(stage: &Stage, comp: &PrimPath) -> Vec<Property> {
    let mut out = Vec::new();
    if let Some(folder) = folder(comp) {
        collect(stage, &folder, &mut out);
    }
    out
}

fn collect(stage: &Stage, parent: &PrimPath, out: &mut Vec<Property>) {
    for path in stage.children(parent) {
        let Some(view) = stage.prim(&path) else {
            continue;
        };
        if view.is_a(&PrimType::ESSENTIAL_GROUP) {
            collect(stage, &path, out);
        } else if view.is_a(&PrimType::ESSENTIAL_PROPERTY)
            && let (Some(Value::PrimRef(target)), Some(Value::String(attr))) =
                (view.value("target"), view.value("target_attr"))
        {
            let name = match view.value("name") {
                Some(Value::String(n)) => n.clone(),
                _ => path.name().to_owned(),
            };
            out.push(Property {
                path: path.clone(),
                name,
                target: target.clone(),
                attr: attr.clone(),
            });
        }
    }
}

/// The items a pre-comp layer shows in its comp instead of the comp's own
/// media: the override attribute and the item, for each one.
pub fn replaced_media(stage: &Stage, layer: &PrimPath) -> Vec<(String, PrimPath)> {
    let Some(view) = stage.prim(layer) else {
        return Vec::new();
    };
    view.attr_names()
        .into_iter()
        .filter(|a| a.starts_with(OVERRIDE_PREFIX))
        .filter_map(|a| Some((a.to_owned(), view.value(a)?.as_prim_ref()?.clone())))
        .collect()
}

/// The published property that is media (a layer's `source`) and that
/// `layer` overrides with `attr`.
pub fn media_property(stage: &Stage, layer: &PrimPath, attr: &str) -> Option<Property> {
    if !attr.starts_with(OVERRIDE_PREFIX) {
        return None;
    }
    let comp = layer_comp(stage, layer)?;
    properties(stage, &comp)
        .into_iter()
        .find(|p| p.attr == MEDIA && p.override_attr() == attr)
}

/// The layers of the comp a pre-comp layer shows that show other media in
/// it, with that media.
pub fn media_shown(stage: &Stage, layer: &PrimPath) -> Vec<(PrimPath, PrimPath)> {
    let replaced = replaced_media(stage, layer);
    if replaced.is_empty() {
        return Vec::new();
    }
    let published = layer_comp(stage, layer)
        .map(|comp| properties(stage, &comp))
        .unwrap_or_default();
    published
        .into_iter()
        .filter(|p| p.attr == MEDIA)
        .filter_map(|p| {
            let attr = p.override_attr();
            let (_, item) = replaced.iter().find(|(a, _)| *a == attr)?;
            Some((p.target, item.clone()))
        })
        .collect()
}

/// The comp a pre-comp layer shows, if it is one.
pub fn layer_comp(stage: &Stage, layer: &PrimPath) -> Option<PrimPath> {
    let view = stage.prim(layer)?;
    let Some(Value::PrimRef(source)) = view.value("source") else {
        return None;
    };
    stage
        .prim(source)
        .is_some_and(|s| s.is_a(&PrimType::COMP))
        .then(|| source.clone())
}
