//! Essential Graphics commands (AE 26): `essential.add`,
//! `essential.add_group`, `essential.add_comment`, `essential.rename`,
//! `essential.move`, `essential.remove`.
//!
//! The list is described in [`bae_model::essential`]. A pre-comp layer's
//! Essential Properties are ordinary attributes (`essential:<name>`): the
//! generic `attr.set_at`, `key.set`, `attr.set_expression` and `attr.clear`
//! edit and reset them; media is replaced with `essential.replace_media`
//! ([`crate::essential_media`]).

use std::collections::BTreeMap;

use bae_model::commands::move_everywhere;
use bae_model::essential::{self, FOLDER};
use bae_model::{
    Command, CommandError, ModelError, PrimPath, PrimType, Stage, Transaction, Value, ValueType,
    schema,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::effect::delete_everywhere;
use crate::util::{child, create, ensure_folder, fail, set, write_attr};

/// The comp holding `path` (the nearest comp among its ancestors).
pub fn comp_of(stage: &Stage, path: &PrimPath) -> Option<PrimPath> {
    let mut p = path.parent();
    while let Some(q) = p {
        if stage.prim(&q).is_some_and(|v| v.is_a(&PrimType::COMP)) {
            return Some(q);
        }
        p = q.parent();
    }
    None
}

/// Whether `attr` of `path` can be published: a number, switch, color,
/// point, menu or text (not paths or references, as in AE), or a layer's
/// media.
pub fn can_publish(stage: &Stage, path: &PrimPath, attr: &str) -> bool {
    let Some(view) = stage.prim(path) else {
        return false;
    };
    if attr == essential::MEDIA {
        return crate::essential_media::is_media(stage, path);
    }
    let ty = view
        .attr(attr)
        .and_then(|a| {
            a.value
                .as_ref()
                .or_else(|| a.keyframes.values().next().map(|k| &k.value))
        })
        .map(Value::value_type)
        .or_else(|| {
            view.prim_type()
                .and_then(|t| schema::attr_def(t, attr))
                .map(|d| d.value_type)
        });
    matches!(
        ty,
        Some(
            ValueType::Float
                | ValueType::Int
                | ValueType::Bool
                | ValueType::Color
                | ValueType::Vec2
                | ValueType::Vec3
                | ValueType::Enum
                | ValueType::TextDocument
        )
    )
}

/// Every entry name in the comp's list (groups included, at any depth).
fn entry_names(stage: &Stage, parent: &PrimPath, out: &mut Vec<String>) {
    for p in stage.children(parent) {
        out.push(p.name().to_owned());
        entry_names(stage, &p, out);
    }
}

/// A name for a new entry, unique in the whole list (property names name
/// the layers' override attributes).
fn unique_entry(stage: &Stage, folder: &PrimPath, base: &str) -> String {
    let mut taken = Vec::new();
    entry_names(stage, folder, &mut taken);
    (1..)
        .map(|n| format!("{base}_{n}"))
        .find(|n| !taken.contains(n))
        .expect("a free name")
}

/// Where a new entry goes: the list itself or a group in it.
fn entry_parent(
    tx: &mut Transaction<'_>,
    comp: &PrimPath,
    parent: Option<PrimPath>,
) -> Result<(PrimPath, PrimPath), CommandError> {
    tx.stage().require_prim(comp)?;
    if !tx
        .stage()
        .prim(comp)
        .is_some_and(|v| v.is_a(&PrimType::COMP))
    {
        return Err(fail(format!("{comp} is not a comp")));
    }
    let folder = child(comp, FOLDER)?;
    ensure_folder(tx, &folder)?;
    let parent = parent.unwrap_or_else(|| folder.clone());
    let in_group = parent.parent().as_ref() == Some(&folder)
        && tx
            .stage()
            .prim(&parent)
            .is_some_and(|v| v.is_a(&PrimType::ESSENTIAL_GROUP));
    if parent != folder && !in_group {
        return Err(fail(format!(
            "{parent} is not {comp}'s Essential Graphics list or a group in it"
        )));
    }
    Ok((folder, parent))
}

/// The pre-comp layers showing `comp`.
fn layers_showing(stage: &Stage, comp: &PrimPath) -> Vec<PrimPath> {
    stage
        .traverse()
        .into_iter()
        .filter(|p| essential::layer_comp(stage, p).as_ref() == Some(comp))
        .collect()
}

/// `attr`'s label for a default name: the last part, words capitalised
/// ("transform:opacity" → "Opacity").
fn attr_label(attr: &str) -> String {
    let last = attr.rsplit(':').next().unwrap_or(attr);
    last.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Output of the commands that add an entry.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct EntryOutput {
    /// The new entry.
    pub path: PrimPath,
}

pub struct AddProperty;

#[derive(Deserialize, JsonSchema)]
pub struct AddPropertyParams {
    /// The prim whose property is published (a layer, effect, mask…).
    pub path: PrimPath,
    /// Its attribute (e.g. `transform:opacity`, `text:source`, `param:0002`;
    /// a footage or pre-comp layer's `source`: replaceable media).
    pub attr: String,
    /// The comp whose list gets it (default: the comp holding `path`).
    #[serde(default)]
    pub comp: Option<PrimPath>,
    /// Its name in the list (default: layer name and property name).
    #[serde(default)]
    pub name: Option<String>,
    /// A group of the list to put it in (default: the list itself).
    #[serde(default)]
    pub parent: Option<PrimPath>,
    /// Position among its siblings (default: last).
    #[serde(default)]
    pub index: Option<usize>,
}

impl Command for AddProperty {
    type Params = AddPropertyParams;
    type Output = EntryOutput;
    const ID: &'static str = "essential.add";
    const TITLE: &'static str = "Add Property to Essential Graphics";
    const DESCRIPTION: &'static str = "Publish a property of a prim inside a comp in the comp's Essential Graphics list (Animation > Add Property to Essential Graphics), optionally with a name, in a group, at a position.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<EntryOutput, CommandError> {
        let stage = tx.stage();
        stage.require_prim(&p.path)?;
        let comp = match p.comp {
            Some(c) => c,
            None => comp_of(stage, &p.path)
                .ok_or_else(|| fail(format!("{} is not inside a comp", p.path)))?,
        };
        let inside = p.path.as_str().starts_with(&format!("{comp}/layers/"));
        if !inside {
            return Err(fail(format!(
                "{} is not a layer's property of {comp}",
                p.path
            )));
        }
        if !can_publish(stage, &p.path, &p.attr) {
            return Err(fail(format!(
                "{} of {} cannot be added to Essential Graphics",
                p.attr, p.path
            )));
        }
        if essential::properties(stage, &comp)
            .iter()
            .any(|e| e.target == p.path && e.attr == p.attr)
        {
            return Err(fail(format!(
                "{} of {} is already in Essential Graphics",
                p.attr, p.path
            )));
        }
        let name = p.name.unwrap_or_else(|| {
            let layer = p.path.layer();
            let label = attr_label(&p.attr);
            match layer {
                Some(l) if p.attr == essential::MEDIA => crate::query::display_name_of(stage, &l),
                Some(l) => format!("{} {label}", crate::query::display_name_of(stage, &l)),
                None => label,
            }
        });
        let (folder, parent) = entry_parent(tx, &comp, p.parent)?;
        let prim = unique_entry(tx.stage(), &folder, "Property");
        let path = child(&parent, &prim)?;
        create(tx, &path, PrimType::ESSENTIAL_PROPERTY, p.index)?;
        set(tx, &path, "target", Value::PrimRef(p.path))?;
        set(tx, &path, "target_attr", Value::String(p.attr))?;
        set(tx, &path, "name", Value::String(name))?;
        Ok(EntryOutput { path })
    }
}

pub struct AddGroup;

#[derive(Deserialize, JsonSchema)]
pub struct AddGroupParams {
    pub comp: PrimPath,
    /// Default "Group".
    #[serde(default)]
    pub name: Option<String>,
    /// Position in the list (default: last).
    #[serde(default)]
    pub index: Option<usize>,
}

impl Command for AddGroup {
    type Params = AddGroupParams;
    type Output = EntryOutput;
    const ID: &'static str = "essential.add_group";
    const TITLE: &'static str = "Add Group";
    const DESCRIPTION: &'static str =
        "Add a group to a comp's Essential Graphics list (Add Formatting > Add Group).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<EntryOutput, CommandError> {
        let (folder, parent) = entry_parent(tx, &p.comp, None)?;
        let prim = unique_entry(tx.stage(), &folder, "Group");
        let path = child(&parent, &prim)?;
        create(tx, &path, PrimType::ESSENTIAL_GROUP, p.index)?;
        let name = p.name.unwrap_or_else(|| "Group".into());
        set(tx, &path, "name", Value::String(name))?;
        Ok(EntryOutput { path })
    }
}

pub struct AddComment;

#[derive(Deserialize, JsonSchema)]
pub struct AddCommentParams {
    pub comp: PrimPath,
    /// Default "Comment".
    #[serde(default)]
    pub text: Option<String>,
    /// A group of the list to put it in (default: the list itself).
    #[serde(default)]
    pub parent: Option<PrimPath>,
    #[serde(default)]
    pub index: Option<usize>,
}

impl Command for AddComment {
    type Params = AddCommentParams;
    type Output = EntryOutput;
    const ID: &'static str = "essential.add_comment";
    const TITLE: &'static str = "Add Comment";
    const DESCRIPTION: &'static str =
        "Add a comment to a comp's Essential Graphics list (Add Formatting > Add Comment).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<EntryOutput, CommandError> {
        let (folder, parent) = entry_parent(tx, &p.comp, p.parent)?;
        let prim = unique_entry(tx.stage(), &folder, "Comment");
        let path = child(&parent, &prim)?;
        create(tx, &path, PrimType::ESSENTIAL_COMMENT, p.index)?;
        let text = p.text.unwrap_or_else(|| "Comment".into());
        set(tx, &path, "name", Value::String(text))?;
        Ok(EntryOutput { path })
    }
}

/// The list entry at `path`, checked.
fn entry(stage: &Stage, path: &PrimPath) -> Result<(), CommandError> {
    let view = stage.require_prim(path)?;
    let is_entry = [
        PrimType::ESSENTIAL_PROPERTY,
        PrimType::ESSENTIAL_GROUP,
        PrimType::ESSENTIAL_COMMENT,
    ]
    .iter()
    .any(|t| view.is_a(t));
    if is_entry {
        Ok(())
    } else {
        Err(fail(format!("{path} is not in an Essential Graphics list")))
    }
}

/// The comp whose list holds `entry`.
fn entry_comp(entry: &PrimPath) -> Option<PrimPath> {
    let mut p = entry.parent();
    while let Some(q) = p {
        if q.name() == FOLDER {
            return q.parent();
        }
        p = q.parent();
    }
    None
}

pub struct Rename;

#[derive(Deserialize, JsonSchema)]
pub struct RenameParams {
    pub path: PrimPath,
    /// The new name (a comment's text).
    pub name: String,
}

impl Command for Rename {
    type Params = RenameParams;
    type Output = ();
    const ID: &'static str = "essential.rename";
    const TITLE: &'static str = "Rename Essential Property";
    const DESCRIPTION: &'static str =
        "Rename a property or group of an Essential Graphics list, or change a comment's text.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        entry(tx.stage(), &p.path)?;
        set(tx, &p.path, "name", Value::String(p.name))
    }
}

pub struct Move;

#[derive(Deserialize, JsonSchema)]
pub struct MoveParams {
    pub path: PrimPath,
    /// The list or a group in it (default: where it is).
    #[serde(default)]
    pub parent: Option<PrimPath>,
    /// The new position among its new siblings.
    pub index: usize,
}

impl Command for Move {
    type Params = MoveParams;
    type Output = EntryOutput;
    const ID: &'static str = "essential.move";
    const TITLE: &'static str = "Reorder Essential Properties";
    const DESCRIPTION: &'static str = "Reorder an Essential Graphics entry, or move a property or comment into or out of a group.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<EntryOutput, CommandError> {
        entry(tx.stage(), &p.path)?;
        let comp = entry_comp(&p.path).ok_or_else(|| fail("not in a list"))?;
        let current = p.path.parent().ok_or(ModelError::RootNotEditable)?;
        let (_, parent) = entry_parent(tx, &comp, Some(p.parent.unwrap_or(current)))?;
        let group = tx
            .stage()
            .prim(&p.path)
            .is_some_and(|v| v.is_a(&PrimType::ESSENTIAL_GROUP));
        if group && parent.name() != FOLDER {
            return Err(fail("groups cannot go into groups"));
        }
        let to = child(&parent, p.path.name())?;
        move_everywhere(tx, &p.path, &to, Some(p.index))?;
        Ok(EntryOutput { path: to })
    }
}

pub struct Remove;

#[derive(Deserialize, JsonSchema)]
pub struct RemoveParams {
    /// Properties, groups (with what they hold) and comments.
    pub paths: Vec<PrimPath>,
}

impl Command for Remove {
    type Params = RemoveParams;
    type Output = ();
    const ID: &'static str = "essential.remove";
    const TITLE: &'static str = "Remove Essential Property";
    const DESCRIPTION: &'static str = "Remove entries from an Essential Graphics list; the pre-comp layers showing the comp lose their values for the removed properties.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for path in &p.paths {
            entry(tx.stage(), path)?;
        }
        for path in &p.paths {
            if !tx.stage().has_prim(path) {
                continue;
            }
            let comp = entry_comp(path).ok_or_else(|| fail("not in a list"))?;
            // The overrides of the properties going away.
            let mut attrs = Vec::new();
            let mut stack = vec![path.clone()];
            while let Some(e) = stack.pop() {
                if tx
                    .stage()
                    .prim(&e)
                    .is_some_and(|v| v.is_a(&PrimType::ESSENTIAL_PROPERTY))
                {
                    attrs.push(essential::override_attr(&e));
                }
                stack.extend(tx.stage().children(&e));
            }
            for layer in layers_showing(tx.stage(), &comp) {
                for attr in &attrs {
                    tx.clear_attr(&layer, attr)?;
                }
            }
            delete_everywhere(tx, std::slice::from_ref(path))?;
        }
        Ok(())
    }
}

/// The comps with a layer among `paths`, or something in one, and those that
/// publish something of it from further out: whose lists [`forget_deleted`]
/// looks at after `paths` are deleted.
pub(crate) fn comps_around(stage: &Stage, paths: &[PrimPath]) -> Vec<PrimPath> {
    let mut out: Vec<PrimPath> = Vec::new();
    for comp in paths.iter().filter_map(|p| comp_of(stage, p)) {
        if !out.contains(&comp) {
            out.push(comp);
        }
    }
    let of_these = |e: &essential::Property| paths.iter().any(|p| p.is_prefix_of(&e.target));
    for comp in crate::query::comps(stage) {
        if !out.contains(&comp) && essential::properties(stage, &comp).iter().any(of_these) {
            out.push(comp);
        }
    }
    out
}

/// After layers, effects, masks or contents of `comps` were deleted: the
/// published properties of what is gone go too, with the values pre-comp
/// layers gave them, as in AE 26.2.1.
pub(crate) fn forget_deleted(
    tx: &mut Transaction<'_>,
    comps: &[PrimPath],
) -> Result<(), CommandError> {
    for comp in comps {
        let stage = tx.stage();
        let paths: Vec<PrimPath> = essential::properties(stage, comp)
            .into_iter()
            .filter(|p| !stage.has_prim(&p.target))
            .map(|p| p.path)
            .collect();
        if !paths.is_empty() {
            tx.allow_locked(|tx| Remove.run(tx, RemoveParams { paths }))?;
        }
    }
    Ok(())
}

/// Shape contents of a layer went to other places in it (`moved`: old and new
/// paths, one by one): what is published of them follows.
pub(crate) fn follow_within(
    tx: &mut Transaction<'_>,
    moved: &[(PrimPath, PrimPath)],
) -> Result<(), CommandError> {
    let from: Vec<PrimPath> = moved.iter().map(|(from, _)| from.clone()).collect();
    for comp in comps_around(tx.stage(), &from) {
        for p in essential::properties(tx.stage(), &comp) {
            let new = moved.iter().find_map(|(a, b)| p.target.reparent(a, b));
            if let Some(target) = new {
                set(tx, &p.path, "target", Value::PrimRef(target))?;
            }
        }
    }
    Ok(())
}

/// Layers of `from` moved into the new comp `to` (`moved`: their old and new
/// paths): `to` publishes their published properties, in the same order, and
/// so does `from` still, as every comp further out that did. The layers showing
/// those keep the values they gave them (AE 26.2.1).
pub(crate) fn follow_moved(
    tx: &mut Transaction<'_>,
    from: &PrimPath,
    to: &PrimPath,
    moved: &BTreeMap<PrimPath, PrimPath>,
) -> Result<(), CommandError> {
    let new = |p: &essential::Property| moved.iter().find_map(|(a, b)| p.target.reparent(a, b));
    for p in essential::properties(tx.stage(), from) {
        let Some(target) = new(&p) else {
            continue;
        };
        let (folder, parent) = entry_parent(tx, to, None)?;
        let path = child(&parent, &unique_entry(tx.stage(), &folder, "Property"))?;
        create(tx, &path, PrimType::ESSENTIAL_PROPERTY, None)?;
        set(tx, &path, "target", Value::PrimRef(target))?;
        set(tx, &path, "target_attr", Value::String(p.attr))?;
        set(tx, &path, "name", Value::String(p.name))?;
    }
    for comp in crate::query::comps(tx.stage()) {
        for p in essential::properties(tx.stage(), &comp) {
            if let Some(target) = new(&p) {
                set(tx, &p.path, "target", Value::PrimRef(target))?;
            }
        }
    }
    Ok(())
}

/// The values the pre-comp layer `from` gives the published properties of the
/// comp it shows, with their keys and expressions, are given by `to`, which
/// shows that comp from now on.
pub(crate) fn hand_over(
    tx: &mut Transaction<'_>,
    from: &PrimPath,
    to: &PrimPath,
) -> Result<(), CommandError> {
    let names: Vec<String> = tx.stage().prim(from).map_or_else(Vec::new, |v| {
        let names = v.attr_names().into_iter();
        let own = names.filter(|n| n.starts_with(essential::OVERRIDE_PREFIX));
        own.map(|n| n.to_owned()).collect()
    });
    for attr in names {
        if let Some(spec) = crate::query::attr_spec(tx.stage(), from, &attr).cloned() {
            write_attr(tx, to, &attr, spec)?;
        }
        tx.clear_attr(from, &attr)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_read_like_property_names() {
        assert_eq!(attr_label("transform:opacity"), "Opacity");
        assert_eq!(attr_label("text:source"), "Source");
        assert_eq!(attr_label("param:0002"), "0002");
        assert_eq!(attr_label("anchor_point"), "Anchor Point");
    }
}
