//! Clip-local grade commands. All topology changes share the caller's transaction.
use super::*;
use bae_model::effect::grade as graph;

pub(super) struct Mix(pub Arc<Registry<EffectDef>>);

pub(super) struct Layout;

#[derive(Deserialize, JsonSchema)]
pub(super) struct LayoutParams {
    clip: PrimPath,
    node: PrimPath,
    /// Offset in logical points. Omitting it reconnects the program output.
    #[serde(default)]
    offset: Option<[f64; 2]>,
}

impl bae_model::Command for Layout {
    type Params = LayoutParams;
    type Output = ();
    const ID: &'static str = "grade.layout";
    const TITLE: &'static str = "Move or connect a grade node";
    const DESCRIPTION: &'static str =
        "Move a node in the graph or replace the connection to the clip output.";
    fn run(&self, tx: &mut Transaction<'_>, p: LayoutParams) -> Result<(), CommandError> {
        if !is_clip(tx.stage(), &p.clip)? {
            return Err(fail("Expected a sequence clip"));
        }
        ensure_unlocked(tx.stage(), [&p.clip])?;
        let root = child(&p.clip, "grade")?;
        let is_mixer =
            p.node.parent().as_ref() == Some(&root) && graph::mode(tx.stage(), &p.node).is_some();
        let main = if is_mixer {
            child(&child(&p.clip, "effects")?, p.node.name())?
        } else {
            graph::anchor(&p.clip, &p.node).ok_or_else(|| fail("Not a node of this clip"))?
        };
        if !is_mixer && !graph::nodes(tx.stage(), &p.clip).contains(&p.node) {
            return Err(fail("Missing node"));
        }
        if let Some(offset) = p.offset {
            if !offset.iter().all(|v| v.is_finite() && v.abs() <= 1.0e6) {
                return Err(fail("Invalid position"));
            }
            return set(tx, &p.node, "grade:offset", Value::Vec2(offset));
        }
        if !graph::is_grade(tx.stage(), &main) {
            return Err(fail("Expected a color node"));
        }
        folder(tx, &root)?;
        let name = if is_mixer {
            format!("{}/", main.name())
        } else if main != p.node {
            format!("{}/{}", main.name(), p.node.name())
        } else {
            main.name().to_owned()
        };
        set(tx, &root, "grade:output", Value::String(name))
    }
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct Params {
    clip: PrimPath,
    node: PrimPath,
    /// Add a branch, change the layer mode or dissolve the fork.
    action: String,
    #[serde(default)]
    mode: String,
}

fn folder(tx: &mut Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    if !tx.stage().has_prim(path) {
        create(tx, path, PrimType::FOLDER, None)?;
    }
    Ok(())
}

/// A later branch may reuse a deleted path. It must not inherit that cable.
fn disconnect(
    tx: &mut Transaction<'_>,
    clip: &PrimPath,
    removed: &PrimPath,
) -> Result<(), CommandError> {
    if graph::output(tx.stage(), clip).is_some_and(|p| p == *removed || removed.is_ancestor_of(&p))
    {
        set(
            tx,
            &child(clip, "grade")?,
            "grade:output",
            Value::String(String::new()),
        )?;
    }
    Ok(())
}

pub(super) fn remove(tx: &mut Transaction<'_>, paths: &[PrimPath]) -> Result<(), CommandError> {
    let mut extra = Vec::new();
    for path in paths {
        let Some(parent) = layer_of_effect(path) else {
            continue;
        };
        if tx
            .stage()
            .prim(&parent)
            .is_some_and(|p| p.is_a(&PrimType::CLIP))
        {
            is_clip(tx.stage(), &parent)?;
            if let Some(group) = graph::mixer(path)
                && graph::mode(tx.stage(), &group).is_some()
            {
                disconnect(tx, &parent, &group)?;
                if !extra.contains(&group) {
                    extra.push(group);
                }
            }
            disconnect(tx, &parent, path)?;
        } else if let Some(root) = parent.parent()
            && root.name() == "grade"
            && let Some(clip) = root.parent()
            && is_clip(tx.stage(), &clip)?
            && graph::mode(tx.stage(), &parent).is_some()
        {
            disconnect(tx, &clip, path)?;
            if effects_of(tx.stage(), &parent)
                .iter()
                .all(|n| paths.contains(n))
                && !extra.contains(&parent)
            {
                disconnect(tx, &clip, &parent)?;
                extra.push(parent);
            }
        }
    }
    delete_all(tx, paths)?;
    delete_all(tx, &extra)
}

impl bae_model::Command for Mix {
    type Params = Params;
    type Output = EffectsOutput;
    const ID: &'static str = "grade.mix";
    const TITLE: &'static str = "Edit grade mixer";
    const DESCRIPTION: &'static str =
        "Add a parallel or layer branch, change the mixer mode or remove a mixer from a clip.";
    fn run(&self, tx: &mut Transaction<'_>, p: Params) -> Result<EffectsOutput, CommandError> {
        if !is_clip(tx.stage(), &p.clip)? {
            return Err(fail("Expected a sequence clip"));
        }
        ensure_unlocked(tx.stage(), [&p.clip])?;
        let main =
            graph::anchor(&p.clip, &p.node).ok_or_else(|| fail("Not a node of this clip"))?;
        if !graph::is_grade(tx.stage(), &main) || !graph::is_grade(tx.stage(), &p.node) {
            return Err(fail("Expected a Lumetri node"));
        }
        let root = child(&p.clip, "grade")?;
        let group = child(&root, main.name())?;
        let current = graph::mode(tx.stage(), &group);
        let mut effects = vec![];
        match p.action.as_str() {
            "remove" if current.is_some() => {
                disconnect(tx, &p.clip, &group)?;
                delete_all(tx, &[group])?;
            }
            "mode" if current.is_some() && graph::MODES.contains(&p.mode.as_str()) => {
                set(tx, &group, graph::MODE, Value::String(p.mode))?;
            }
            "add" if graph::MODES.contains(&p.mode.as_str()) => {
                let def = find_def(&self.0, graph::LUMETRI)
                    .ok_or_else(|| fail("Missing Lumetri definition"))?;
                if tx.stage().has_prim(&group) && current.is_none() {
                    return Err(fail("Unsupported grade mixer"));
                }
                folder(tx, &root)?;
                folder(tx, &group)?;
                let preserve = current.is_some_and(|i| i > 0) && p.mode == "normal";
                if !preserve {
                    set(tx, &group, graph::MODE, Value::String(p.mode))?;
                }
                effects.push(add_instance(tx, &group, &def, None)?);
            }
            _ => return Err(fail("Invalid grade mixer operation")),
        }
        Ok(EffectsOutput { effects })
    }
}
