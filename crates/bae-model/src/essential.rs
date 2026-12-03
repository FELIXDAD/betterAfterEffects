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
//! applies.

use crate::path::PrimPath;
use crate::prim::PrimType;
use crate::stage::Stage;
use crate::value::Value;

/// The comp's child holding its list.
pub const FOLDER: &str = "essential";
/// Prefix of a pre-comp layer's override attributes.
pub const OVERRIDE_PREFIX: &str = "essential:";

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

/// The layer's overridden properties: each published property of its comp
/// that the layer has an `essential:` opinion for.
pub fn overrides(stage: &Stage, layer: &PrimPath) -> Vec<Property> {
    let Some(view) = stage.prim(layer) else {
        return Vec::new();
    };
    if !view
        .attr_names()
        .iter()
        .any(|a| a.starts_with(OVERRIDE_PREFIX))
    {
        return Vec::new();
    }
    let Some(comp) = layer_comp(stage, layer) else {
        return Vec::new();
    };
    properties(stage, &comp)
        .into_iter()
        .filter(|p| view.attr(&p.override_attr()).is_some())
        .collect()
}
