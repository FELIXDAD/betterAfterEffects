//! Built-in model commands: create/delete/move/rename prims, attributes, keyframes,
//! expressions, references, sublayers and the edit target.
//!
//! Attribute edits write to the transaction's target sublayer, creating `over` specs
//! as needed. Namespace edits (delete, move, rename) apply to *every* sublayer in the
//! stack that has a spec at the path, so overrides follow their prim.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::asset::AssetFile;
use crate::attr::{Expression, Keyframe};
use crate::command::{Command, CommandError, CommandRegistry};
use crate::error::ModelError;
use crate::ids::SublayerId;
use crate::op::Op;
use crate::path::PrimPath;
use crate::prim::{PrimType, Reference, Specifier};
use crate::proposal_meta;
use crate::stage::Transaction;
use crate::time::Time;
use crate::value::Value;

/// Register every built-in command.
pub fn register_builtins(r: &mut CommandRegistry) {
    let results = [
        r.register(CreatePrim),
        r.register(CreateTextAnimator),
        r.register(DeletePrim),
        r.register(MovePrim),
        r.register(RenamePrim),
        r.register(SetAttr),
        r.register(ClearAttr),
        r.register(SetKey),
        r.register(RemoveKey),
        r.register(SetExpression),
        r.register(SetReferences),
        r.register(CreateSublayer),
        r.register(SetEditTarget),
        r.register(MoveOpinions),
        r.register(MoveOpinionsUp),
        r.register(FlattenSublayer),
        r.register(SetAssetFile),
    ];
    for res in results {
        res.expect("built-in command IDs are unique");
    }
}

/// Output of commands that produce a prim path.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PathOutput {
    pub path: PrimPath,
}

fn sublayers_with_spec(tx: &Transaction<'_>, path: &PrimPath) -> Vec<SublayerId> {
    tx.stage()
        .layer_stack()
        .iter()
        .filter(|id| tx.stage().sublayer(id).is_some_and(|s| s.has_spec(path)))
        .cloned()
        .collect()
}

fn require_prim(tx: &Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    tx.stage().require_prim(path)?;
    if path.is_root() {
        return Err(ModelError::RootNotEditable.into());
    }
    Ok(())
}

/// Validate an attribute edit against the prim schema (type, enum token, animatable).
fn check_attr(
    tx: &Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    value: Option<&Value>,
    animated: bool,
) -> Result<(), CommandError> {
    let prim_type = tx.stage().prim(path).and_then(|p| p.prim_type().cloned());
    if let Some(v) = value {
        crate::schema::check_value(path, prim_type.as_ref(), attr, v)?;
    }
    if animated && !crate::schema::is_animatable(prim_type.as_ref(), attr) {
        return Err(ModelError::NotAnimatable {
            path: path.clone(),
            attr: attr.to_owned(),
        }
        .into());
    }
    Ok(())
}

/// Namespace edits need a prim the local layer stack defines.
fn require_local_prim(tx: &Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    require_prim(tx, path)?;
    if !tx.stage().has_local_def(path) {
        return Err(ModelError::ProvidedByReference(path.clone()).into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------

pub struct CreatePrim;

#[derive(Deserialize, JsonSchema)]
pub struct CreatePrimParams {
    /// Path of the new prim. Its parent must exist.
    pub path: PrimPath,
    /// Prim type, e.g. Comp, Layer, ShapeGroup, Folder, Asset.
    pub prim_type: PrimType,
    /// Position among siblings (0 = first); omitted appends.
    #[serde(default)]
    pub index: Option<usize>,
}

impl Command for CreatePrim {
    type Params = CreatePrimParams;
    type Output = PathOutput;
    const ID: &'static str = "prim.create";
    const TITLE: &'static str = "Create Prim";
    const DESCRIPTION: &'static str =
        "Create a prim (comp, layer, shape item, folder …) under an existing parent.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<PathOutput, CommandError> {
        let parent = p.path.parent().ok_or(ModelError::RootNotEditable)?;
        tx.stage().require_prim(&parent)?;
        if tx.stage().has_prim(&p.path) {
            return Err(ModelError::PrimExists {
                sublayer: tx.target().clone(),
                path: p.path,
            }
            .into());
        }
        tx.ensure_spec(&parent)?;
        tx.apply(Op::CreatePrim {
            path: p.path.clone(),
            specifier: Specifier::Def,
            prim_type: Some(p.prim_type),
            index: p.index,
        })?;
        Ok(PathOutput { path: p.path })
    }
}

pub struct CreateTextAnimator;

#[derive(Deserialize, JsonSchema)]
pub struct CreateTextAnimatorParams {
    /// Existing text layer.
    pub layer: PrimPath,
    /// Unique prim name under the layer's animators folder.
    pub name: String,
}

impl Command for CreateTextAnimator {
    type Params = CreateTextAnimatorParams;
    type Output = PathOutput;
    const ID: &'static str = "text.create_animator";
    const TITLE: &'static str = "Create Text Animator";
    const DESCRIPTION: &'static str = "Create an animator with a full range selector named range. Add animator properties with attr.set and additional TextSelector children with prim.create.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<PathOutput, CommandError> {
        let layer = tx.stage().require_prim(&p.layer)?;
        if !layer.is_a(&PrimType::LAYER)
            || layer.value("kind").and_then(Value::as_str) != Some("text")
        {
            return Err(CommandError::Failed(format!(
                "{} must be a text layer",
                p.layer
            )));
        }
        let folder = p.layer.child("animators").map_err(ModelError::from)?;
        let path = folder.child(&p.name).map_err(ModelError::from)?;
        let selector = path.child("range").map_err(ModelError::from)?;
        let has_folder = match tx.stage().prim(&folder) {
            Some(v) if v.is_a(&PrimType::FOLDER) => true,
            Some(_) => return Err(CommandError::Failed(format!("{folder} must be a folder"))),
            None => false,
        };
        let mut create = |path, prim_type| {
            CreatePrim.run(
                tx,
                CreatePrimParams {
                    path,
                    prim_type,
                    index: None,
                },
            )
        };
        if !has_folder {
            create(folder, PrimType::FOLDER)?;
        }
        create(path.clone(), PrimType::TEXT_ANIMATOR)?;
        create(selector, PrimType::TEXT_SELECTOR)?;
        Ok(PathOutput { path })
    }
}

pub struct DeletePrim;

#[derive(Deserialize, JsonSchema)]
pub struct DeletePrimParams {
    /// Prim to delete, with all its descendants, from every sublayer that has it.
    pub path: PrimPath,
}

impl Command for DeletePrim {
    type Params = DeletePrimParams;
    type Output = ();
    const ID: &'static str = "prim.delete";
    const TITLE: &'static str = "Delete Prim";
    const DESCRIPTION: &'static str = "Delete a prim and its descendants.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_local_prim(tx, &p.path)?;
        for id in sublayers_with_spec(tx, &p.path) {
            tx.apply_to(
                &id,
                Op::DeletePrim {
                    path: p.path.clone(),
                },
            )?;
        }
        Ok(())
    }
}

pub struct MovePrim;

#[derive(Deserialize, JsonSchema)]
pub struct MovePrimParams {
    pub from: PrimPath,
    /// New path. The new parent must exist; a different last segment renames.
    pub to: PrimPath,
    /// Position among the new siblings; omitted keeps the position (same parent) or appends.
    #[serde(default)]
    pub index: Option<usize>,
}

/// Moves `from` in every sublayer that has something there, so overrides and
/// agents' proposals follow their prim, with what is noted about them.
pub fn move_everywhere(
    tx: &mut Transaction<'_>,
    from: &PrimPath,
    to: &PrimPath,
    index: Option<usize>,
) -> Result<(), CommandError> {
    require_local_prim(tx, from)?;
    let new_parent = to.parent().ok_or(ModelError::RootNotEditable)?;
    tx.stage().require_prim(&new_parent)?;
    if from != to && tx.stage().has_prim(to) {
        return Err(ModelError::PrimExists {
            sublayer: tx.target().clone(),
            path: to.clone(),
        }
        .into());
    }
    if let Some(index) = index
        && from.parent().as_ref() == Some(&new_parent)
    {
        let mut children = tx.stage().children(&new_parent);
        children.retain(|c| c != from);
        children.insert(index.min(children.len()), to.clone());
        tx.order_children(&new_parent, &children);
    }
    for id in sublayers_with_spec(tx, from) {
        tx.ensure_spec_in(&id, &new_parent)?;
        tx.apply_to(
            &id,
            Op::MovePrim {
                from: from.clone(),
                to: to.clone(),
                index,
            },
        )?;
        if from != to && id.is_agent_proposal() {
            move_notes(tx, &id, from, to)?;
        }
    }
    Ok(())
}

/// What `proposal` noted about the attributes of `from` and below is about those
/// of `to` now.
fn move_notes(
    tx: &mut Transaction<'_>,
    proposal: &SublayerId,
    from: &PrimPath,
    to: &PrimPath,
) -> Result<(), CommandError> {
    for prefix in [proposal_meta::COVER, proposal_meta::KEPT] {
        let layer = tx.stage().sublayer(proposal).expect("in the stack");
        let mut notes = Vec::new();
        for (key, path, attr) in proposal_meta::entries_under(layer, prefix, Some(from)) {
            let new = path.reparent(from, to).expect("below it");
            let value = layer.meta(&key).map(str::to_owned);
            notes.push((proposal_meta::key(prefix, &new, &attr), value));
            notes.push((key, None));
        }
        for (key, value) in notes {
            tx.apply_to(proposal, Op::SetMeta { key, value })?;
        }
    }
    Ok(())
}

impl Command for MovePrim {
    type Params = MovePrimParams;
    type Output = PathOutput;
    const ID: &'static str = "prim.move";
    const TITLE: &'static str = "Move Prim";
    const DESCRIPTION: &'static str =
        "Move, reorder or rename a prim (with its subtree) in every sublayer.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<PathOutput, CommandError> {
        move_everywhere(tx, &p.from, &p.to, p.index)?;
        Ok(PathOutput { path: p.to })
    }
}

pub struct RenamePrim;

#[derive(Deserialize, JsonSchema)]
pub struct RenamePrimParams {
    pub path: PrimPath,
    /// New prim name (letters, digits, '_' or '-'). Display names are attributes.
    pub name: String,
}

impl Command for RenamePrim {
    type Params = RenamePrimParams;
    type Output = PathOutput;
    const ID: &'static str = "prim.rename";
    const TITLE: &'static str = "Rename Prim";
    const DESCRIPTION: &'static str = "Change a prim's name (the last path segment).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<PathOutput, CommandError> {
        let parent = p.path.parent().ok_or(ModelError::RootNotEditable)?;
        let to = parent.child(&p.name).map_err(ModelError::from)?;
        move_everywhere(tx, &p.path, &to, None)?;
        Ok(PathOutput { path: to })
    }
}

/// What a rename made with `attr.set` brings along in the same command:
/// AE rewrites the expressions that named the old name. The model reads no
/// expressions, so the app installs it ([`set_rename_follower`]).
pub trait RenameFollower: Send + Sync {
    /// `path` was renamed from `old` to `new` in `tx`.
    fn renamed(
        &self,
        tx: &mut Transaction<'_>,
        path: &PrimPath,
        old: &str,
        new: &str,
    ) -> Result<(), CommandError>;
}

static RENAME_FOLLOWER: std::sync::RwLock<Option<std::sync::Arc<dyn RenameFollower>>> =
    std::sync::RwLock::new(None);

/// Installs what follows a rename made with `attr.set` (process-wide).
pub fn set_rename_follower(follower: std::sync::Arc<dyn RenameFollower>) {
    *RENAME_FOLLOWER.write().unwrap_or_else(|e| e.into_inner()) = Some(follower);
}

/// A prim's name as expressions see it: its `name`, else its path name.
fn shown_name(tx: &Transaction<'_>, path: &PrimPath) -> String {
    tx.stage()
        .prim(path)
        .and_then(|v| v.value("name").and_then(Value::as_str).map(str::to_owned))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path.name().to_owned())
}

pub struct SetAttr;

#[derive(Deserialize, JsonSchema)]
pub struct SetAttrParams {
    pub path: PrimPath,
    /// Attribute name, e.g. opacity, transform:position.
    pub attr: String,
    /// New static value. On an animated attribute use key.set instead.
    pub value: Value,
}

impl Command for SetAttr {
    type Params = SetAttrParams;
    type Output = ();
    const ID: &'static str = "attr.set";
    const TITLE: &'static str = "Set Value";
    const DESCRIPTION: &'static str =
        "Set the static value of an attribute in the edit target sublayer.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_prim(tx, &p.path)?;
        check_attr(tx, &p.path, &p.attr, Some(&p.value), false)?;
        let rename = match (&p.value, p.attr == "name") {
            (Value::String(new), true) => Some((shown_name(tx, &p.path), new.clone())),
            _ => None,
        };
        tx.ensure_spec(&p.path)?;
        tx.apply(Op::SetValue {
            path: p.path.clone(),
            attr: p.attr,
            value: Some(p.value),
        })?;
        let follower = RENAME_FOLLOWER
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let (Some((old, new)), Some(follower)) = (rename, follower)
            && old != new
        {
            follower.renamed(tx, &p.path, &old, &new)?;
        }
        Ok(())
    }
}

pub struct ClearAttr;

#[derive(Deserialize, JsonSchema)]
pub struct ClearAttrParams {
    pub path: PrimPath,
    pub attr: String,
}

impl Command for ClearAttr {
    type Params = ClearAttrParams;
    type Output = ();
    const ID: &'static str = "attr.clear";
    const TITLE: &'static str = "Clear Attribute";
    const DESCRIPTION: &'static str = "Remove the edit target's opinion (value, keyframes, expression) about an attribute, revealing weaker sublayers. For a person without one: what an agent proposes there.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_prim(tx, &p.path)?;
        let has = tx
            .stage()
            .sublayer(tx.target())
            .and_then(|s| s.attr(&p.path, &p.attr))
            .is_some();
        if has {
            tx.apply(Op::SetAttr {
                path: p.path,
                attr: p.attr,
                spec: None,
            })?;
        } else {
            // A person can only mean what an agent proposes.
            tx.clear_attr(&p.path, &p.attr)?;
        }
        Ok(())
    }
}

pub struct SetKey;

#[derive(Deserialize, JsonSchema)]
pub struct SetKeyParams {
    pub path: PrimPath,
    pub attr: String,
    /// Keyframe time in flicks (705600000 per second).
    pub time: Time,
    pub keyframe: Keyframe,
}

impl Command for SetKey {
    type Params = SetKeyParams;
    type Output = ();
    const ID: &'static str = "key.set";
    const TITLE: &'static str = "Set Keyframe";
    const DESCRIPTION: &'static str = "Add or replace a keyframe in the edit target sublayer.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_prim(tx, &p.path)?;
        check_attr(tx, &p.path, &p.attr, Some(&p.keyframe.value), true)?;
        tx.ensure_spec(&p.path)?;
        tx.apply(Op::SetKeyframe {
            path: p.path,
            attr: p.attr,
            time: p.time,
            keyframe: p.keyframe,
        })?;
        Ok(())
    }
}

pub struct RemoveKey;

#[derive(Deserialize, JsonSchema)]
pub struct RemoveKeyParams {
    pub path: PrimPath,
    pub attr: String,
    /// Keyframe time in flicks.
    pub time: Time,
}

impl Command for RemoveKey {
    type Params = RemoveKeyParams;
    type Output = ();
    const ID: &'static str = "key.remove";
    const TITLE: &'static str = "Remove Keyframe";
    const DESCRIPTION: &'static str = "Remove a keyframe from the edit target sublayer.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_prim(tx, &p.path)?;
        tx.apply(Op::RemoveKeyframe {
            path: p.path,
            attr: p.attr,
            time: p.time,
        })?;
        Ok(())
    }
}

pub struct SetExpression;

#[derive(Deserialize, JsonSchema)]
pub struct SetExpressionParams {
    pub path: PrimPath,
    pub attr: String,
    /// JavaScript expression source (AE expression syntax); null removes the expression.
    pub source: Option<String>,
    /// Whether the expression is enabled (default true).
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl Command for SetExpression {
    type Params = SetExpressionParams;
    type Output = ();
    const ID: &'static str = "attr.set_expression";
    const TITLE: &'static str = "Set Expression";
    const DESCRIPTION: &'static str = "Set, disable or remove an attribute's expression.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_prim(tx, &p.path)?;
        check_attr(tx, &p.path, &p.attr, None, p.source.is_some())?;
        tx.ensure_spec(&p.path)?;
        tx.apply(Op::SetExpression {
            path: p.path,
            attr: p.attr,
            expression: p.source.map(|source| Expression {
                source,
                enabled: p.enabled,
            }),
        })?;
        Ok(())
    }
}

pub struct SetReferences;

#[derive(Deserialize, JsonSchema)]
pub struct SetReferencesParams {
    pub path: PrimPath,
    /// Prims whose subtrees are composed under this prim (empty list clears).
    pub references: Vec<Reference>,
}

impl Command for SetReferences {
    type Params = SetReferencesParams;
    type Output = ();
    const ID: &'static str = "prim.set_references";
    const TITLE: &'static str = "Set References";
    const DESCRIPTION: &'static str =
        "Set the prims (possibly in other projects) that a prim references.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_prim(tx, &p.path)?;
        tx.ensure_spec(&p.path)?;
        tx.apply(Op::SetReferences {
            path: p.path,
            references: p.references,
        })?;
        Ok(())
    }
}

pub struct CreateSublayer;

#[derive(Deserialize, JsonSchema)]
pub struct CreateSublayerParams {
    /// New sublayer ID, e.g. anim/shot010 or agent/claude-01.
    pub id: SublayerId,
    /// Position in the layer stack, 0 = strongest (default).
    #[serde(default)]
    pub index: usize,
}

impl Command for CreateSublayer {
    type Params = CreateSublayerParams;
    type Output = ();
    const ID: &'static str = "sublayer.create";
    const TITLE: &'static str = "New Sublayer";
    const DESCRIPTION: &'static str = "Add an empty sublayer to the layer stack (not undoable).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        tx.create_sublayer(p.id, p.index)?;
        Ok(())
    }
}

pub struct SetEditTarget;

#[derive(Deserialize, JsonSchema)]
pub struct SetEditTargetParams {
    /// Sublayer that subsequent edits write to.
    pub id: SublayerId,
}

impl Command for SetEditTarget {
    type Params = SetEditTargetParams;
    type Output = ();
    const ID: &'static str = "sublayer.set_edit_target";
    const TITLE: &'static str = "Set Edit Target";
    const DESCRIPTION: &'static str =
        "Choose which sublayer edits are written to (session state, not undoable).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        tx.set_edit_target(&p.id)?;
        Ok(())
    }
}

/// Move (or copy) one sublayer's opinions about one prim into another sublayer:
/// a single attribute, or with `attr == None` every attribute plus type, references
/// and `def`. Opinions already in `to` are replaced. With `remove`, the source
/// opinions are cleared and specs left empty (over, no opinions, no children) are
/// deleted, walking up the ancestors.
pub fn move_opinions(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    attr: Option<&str>,
    from: &SublayerId,
    to: &SublayerId,
    remove: bool,
) -> Result<(), CommandError> {
    if from == to {
        return Ok(());
    }
    let layer = tx
        .stage()
        .sublayer(from)
        .ok_or_else(|| ModelError::UnknownSublayer(from.clone()))?;
    let spec = layer
        .spec(path)
        .ok_or_else(|| ModelError::PrimNotFound {
            sublayer: from.clone(),
            path: path.clone(),
        })?
        .clone();
    if remove && tx.stage().sublayer(to).is_some_and(|s| s.has_spec(path)) {
        tx.preserve_position(to, path);
    }
    tx.ensure_spec_in(to, path)?;
    let names: Vec<String> = match attr {
        Some(a) if spec.attrs.contains_key(a) => vec![a.to_owned()],
        Some(_) => Vec::new(),
        None => spec.attrs.keys().cloned().collect(),
    };
    for name in names {
        let a = spec.attrs[&name].clone();
        tx.apply_to(
            to,
            Op::SetAttr {
                path: path.clone(),
                attr: name.clone(),
                spec: Some(a),
            },
        )?;
        if remove {
            tx.apply_to(
                from,
                Op::SetAttr {
                    path: path.clone(),
                    attr: name,
                    spec: None,
                },
            )?;
        }
    }
    if attr.is_none() {
        let dest = tx
            .stage()
            .sublayer(to)
            .and_then(|s| s.spec(path))
            .cloned()
            .unwrap_or_default();
        if spec.prim_type.is_some() && dest.prim_type != spec.prim_type {
            tx.apply_to(
                to,
                Op::SetPrimType {
                    path: path.clone(),
                    prim_type: spec.prim_type.clone(),
                },
            )?;
        }
        if !spec.references.is_empty() {
            tx.apply_to(
                to,
                Op::SetReferences {
                    path: path.clone(),
                    references: spec.references.clone(),
                },
            )?;
        }
        if spec.specifier == Specifier::Def && dest.specifier != Specifier::Def {
            tx.apply_to(
                to,
                Op::SetSpecifier {
                    path: path.clone(),
                    specifier: Specifier::Def,
                },
            )?;
        }
        if remove {
            if spec.prim_type.is_some() {
                tx.apply_to(
                    from,
                    Op::SetPrimType {
                        path: path.clone(),
                        prim_type: None,
                    },
                )?;
            }
            if !spec.references.is_empty() {
                tx.apply_to(
                    from,
                    Op::SetReferences {
                        path: path.clone(),
                        references: Vec::new(),
                    },
                )?;
            }
            if spec.specifier == Specifier::Def {
                tx.apply_to(
                    from,
                    Op::SetSpecifier {
                        path: path.clone(),
                        specifier: Specifier::Over,
                    },
                )?;
            }
        }
    }
    if remove {
        prune_empty_specs(tx, from, path)?;
    }
    Ok(())
}

/// [`Transaction::prune_empty_specs`].
fn prune_empty_specs(
    tx: &mut Transaction<'_>,
    sublayer: &SublayerId,
    path: &PrimPath,
) -> Result<(), CommandError> {
    Ok(tx.prune_empty_specs(sublayer, path)?)
}

pub struct MoveOpinions;

#[derive(Deserialize, JsonSchema)]
pub struct MoveOpinionsParams {
    pub path: PrimPath,
    /// One attribute to move; omitted moves every attribute plus type, references and def.
    #[serde(default)]
    pub attr: Option<String>,
    /// Sublayer the opinions are taken from (usually a stronger one).
    pub from: SublayerId,
    /// Sublayer they are written into (usually a weaker one, e.g. root).
    pub to: SublayerId,
    /// Keep the opinions in `from` too (copy instead of move). Default false.
    #[serde(default)]
    pub keep: bool,
}

impl Command for MoveOpinions {
    type Params = MoveOpinionsParams;
    type Output = ();
    const ID: &'static str = "opinion.move";
    const TITLE: &'static str = "Push Down Overrides";
    const DESCRIPTION: &'static str = "Move a prim's overrides (one attribute or all) from one sublayer into another, e.g. push an animator's override down into the root sublayer.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        move_opinions(tx, &p.path, p.attr.as_deref(), &p.from, &p.to, !p.keep)
    }
}

pub struct MoveOpinionsUp;

#[derive(Deserialize, JsonSchema)]
pub struct MoveOpinionsUpParams {
    /// The opinions to move, each into the sublayer that hides it.
    pub moves: Vec<MoveUp>,
}

/// One attribute's opinion to move up.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MoveUp {
    pub path: PrimPath,
    pub attr: String,
    /// Sublayer the opinion is in (where the edit went, hidden).
    pub from: SublayerId,
    /// The stronger sublayer that hides it.
    pub to: SublayerId,
}

impl Command for MoveOpinionsUp {
    type Params = MoveOpinionsUpParams;
    type Output = ();
    const ID: &'static str = "opinion.move_up";
    const TITLE: &'static str = "Edit in That Layer";
    const DESCRIPTION: &'static str = "Move attribute opinions that a stronger sublayer hides up into that sublayer, as edits made there: agents' proposals above it are taken over as when editing (docs/spec/data-model.md section 5). All in one undo step.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for m in p.moves {
            let spec = tx
                .stage()
                .sublayer(&m.from)
                .ok_or_else(|| ModelError::UnknownSublayer(m.from.clone()))?
                .attr(&m.path, &m.attr)
                .cloned()
                .ok_or_else(|| {
                    CommandError::Failed(format!(
                        "{} has no opinion on {} {}",
                        m.from, m.path, m.attr
                    ))
                })?;
            tx.stage()
                .sublayer(&m.to)
                .ok_or_else(|| ModelError::UnknownSublayer(m.to.clone()))?;
            tx.ensure_spec_in(&m.to, &m.path)?;
            tx.apply_edit_to(
                &m.to,
                Op::SetAttr {
                    path: m.path.clone(),
                    attr: m.attr.clone(),
                    spec: Some(spec),
                },
            )?;
            tx.apply_to(
                &m.from,
                Op::SetAttr {
                    path: m.path.clone(),
                    attr: m.attr,
                    spec: None,
                },
            )?;
            prune_empty_specs(tx, &m.from, &m.path)?;
        }
        Ok(())
    }
}

pub struct FlattenSublayer;

#[derive(Deserialize, JsonSchema)]
pub struct FlattenSublayerParams {
    /// Sublayer whose opinions are merged (e.g. agent/claude-01 after review).
    pub from: SublayerId,
    /// Sublayer they are merged into; its conflicting opinions are replaced.
    pub into: SublayerId,
    /// Keep the opinions in `from` (copy). Default false: `from` ends up empty.
    #[serde(default)]
    pub keep: bool,
}

impl Command for FlattenSublayer {
    type Params = FlattenSublayerParams;
    type Output = ();
    const ID: &'static str = "sublayer.merge";
    const TITLE: &'static str = "Merge Sublayer";
    const DESCRIPTION: &'static str = "Merge every opinion of one sublayer into another (accept an agent's proposal layer, flatten a department layer into root).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let layer = tx
            .stage()
            .sublayer(&p.from)
            .ok_or_else(|| ModelError::UnknownSublayer(p.from.clone()))?;
        // Parents before children so `def`s land before their descendants.
        let paths = layer.ordered_paths(None);
        tx.stage()
            .sublayer(&p.into)
            .ok_or_else(|| ModelError::UnknownSublayer(p.into.clone()))?;
        for path in &paths {
            move_opinions(tx, path, None, &p.from, &p.into, false)?;
        }
        if !p.keep {
            let top: Vec<PrimPath> = tx
                .stage()
                .sublayer(&p.from)
                .map(|s| s.children(&PrimPath::root()))
                .unwrap_or_default();
            for path in top {
                tx.apply_to(&p.from, Op::DeletePrim { path })?;
            }
        }
        Ok(())
    }
}

pub struct SetAssetFile;

#[derive(Deserialize, JsonSchema)]
pub struct SetAssetFileParams {
    /// An existing Asset prim.
    pub path: PrimPath,
    /// File reference: relative path, original absolute path and fingerprint
    /// (use `AssetFile::from_path` to fill it from disk).
    pub file: AssetFile,
}

impl Command for SetAssetFile {
    type Params = SetAssetFileParams;
    type Output = ();
    const ID: &'static str = "asset.set_file";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Relink Asset";
    const DESCRIPTION: &'static str = "Set or relink the file an Asset prim points to.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_prim(tx, &p.path)?;
        tx.ensure_spec(&p.path)?;
        for op in p.file.to_ops(&p.path) {
            tx.apply(op)?;
        }
        Ok(())
    }
}
