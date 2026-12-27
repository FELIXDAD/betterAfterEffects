//! Which layer is above which, in what, and clipped to what.

use super::*;
use bae_model::commands::move_everywhere;
use bae_model::making::follow;

/// Where to.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum To {
    /// Of what each is in.
    Front,
    /// Nothing goes below the Background.
    Back,
    /// Past the next one above it that does not go itself.
    Forward,
    Backward,
    /// Directly above this one, and into what it is in.
    Above(PrimPath),
    Below(PrimPath),
    /// On top of what is in this group, artboard or document.
    Into(PrimPath),
}

pub struct ReorderLayers;

#[derive(Deserialize, JsonSchema)]
pub struct ReorderLayersParams {
    /// They keep their order among each other.
    pub layers: Vec<PrimPath>,
    pub to: To,
}

impl Command for ReorderLayers {
    type Params = ReorderLayersParams;
    type Output = LayersOutput;
    const ID: &'static str = "photo.reorder";
    const TITLE: &'static str = "Arrange Layers";
    const DESCRIPTION: &'static str = "Bring layers of a photo document to the front or back, one step forward or backward, above or below another, or into a group. A layer that leaves its clipping group is not clipped any more; one that comes between is. Returns where they are now, topmost first: what goes into something else has another path.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        let layers = in_order(tx.stage(), &outermost(&p.layers));
        let mut going = Vec::with_capacity(layers.len());
        for path in &layers {
            going.push(require_free(tx.stage(), path)?);
        }
        let (into, first) = match &p.to {
            To::Into(within) => (inside(tx.stage(), within)?, Next::Top),
            To::Above(by) | To::Below(by) => {
                if layers.contains(by) {
                    return Err(fail(format!("{by} cannot go beside itself")));
                }
                let by_ = known_layer(tx.stage(), by)?;
                let (home, own) = query::home(tx.stage(), by);
                match p.to {
                    To::Below(_) if by_.background => {
                        return Err(fail("nothing goes below the Background"));
                    }
                    To::Below(_) => (home, Next::Below(own)),
                    _ => (home, Next::Above(own)),
                }
            }
            _ => {
                return Ok(LayersOutput {
                    paths: step(tx, layers, &p.to)?,
                });
            }
        };
        for layer in &going {
            check_into(tx.stage(), layer, &into)?;
        }
        let paths = arrange(tx, &layers, &into, first)?;
        Ok(LayersOutput { paths })
    }
}

/// Where the next one goes.
enum Next {
    Top,
    Above(PrimPath),
    Below(PrimPath),
    /// The lowest, but above the Background.
    Bottom,
}

/// Where in `within` something directly above `above` is; `None`: on top.
pub(super) fn index_above(stage: &Stage, within: &PrimPath, above: Option<&PrimPath>) -> usize {
    let own = above.map(|above| query::home(stage, above).1);
    let at = own.and_then(|own| stage.children(within).iter().position(|c| *c == own));
    at.unwrap_or(0)
}

/// A layer that can go elsewhere.
fn require_free(stage: &Stage, path: &PrimPath) -> Result<Layer, CommandError> {
    let layer = require_layer(stage, path)?;
    if layer.background {
        return Err(fail("the Background stays below all others"));
    }
    Ok(layer)
}

fn check_into(stage: &Stage, layer: &Layer, into: &PrimPath) -> Result<(), CommandError> {
    let path = &layer.path;
    let photo = query::photo_of(stage, into);
    if photo.is_none() || photo != query::photo_of(stage, path) {
        return Err(fail(format!("{path} is of another document than {into}")));
    }
    let top = into.parent() == photo;
    if layer.kind == LayerKind::Artboard && !top {
        return Err(fail("an artboard is in nothing else"));
    }
    if into.self_and_ancestors().any(|p| p == path.as_str()) {
        return Err(fail(format!("{path} cannot be in itself")));
    }
    if !top {
        require_layer(stage, into)?;
    }
    Ok(())
}

/// The topmost first, as they are seen.
fn in_order(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    let mut out = Vec::with_capacity(layers.len());
    let mut photos: Vec<PrimPath> = Vec::new();
    for path in layers {
        photos.extend(query::photo_of(stage, path).filter(|p| !photos.contains(p)));
    }
    let wanted: std::collections::HashSet<&PrimPath> = layers.iter().collect();
    for photo in &photos {
        let all = query::all_layers(stage, photo).into_iter().map(|l| l.path);
        out.extend(all.filter(|path| wanted.contains(path)));
    }
    // (Those that are no layers: the caller finds out.)
    let known: std::collections::HashSet<PrimPath> = out.iter().cloned().collect();
    out.extend(layers.iter().filter(|p| !known.contains(*p)).cloned());
    out
}

/// Front, back, forward or backward: each in what it is in.
fn step(
    tx: &mut Transaction<'_>,
    layers: Vec<PrimPath>,
    to: &To,
) -> Result<Vec<PrimPath>, CommandError> {
    let mut homes: Vec<(PrimPath, Vec<PrimPath>)> = Vec::new();
    for path in layers {
        let home = query::home(tx.stage(), &path).0;
        match homes.iter_mut().find(|(h, _)| *h == home) {
            Some((_, all)) => all.push(path),
            None => homes.push((home, vec![path])),
        }
    }
    let mut out = Vec::new();
    for (home, going) in homes {
        match to {
            To::Front => out.extend(arrange(tx, &going, &home, Next::Top)?),
            To::Back => out.extend(arrange(tx, &going, &home, Next::Bottom)?),
            _ => {
                let up = *to == To::Forward;
                let mut now = Vec::with_capacity(going.len());
                // (The farthest first: those behind it do not pass it.)
                let mut order: Vec<&PrimPath> = going.iter().collect();
                if !up {
                    order.reverse();
                }
                for path in order {
                    let beside = query::layers_in(tx.stage(), &home);
                    let at = beside.iter().position(|l| l.path == *path);
                    let at = at.ok_or_else(|| fail(format!("{path} is not there")))?;
                    let stays = |l: &&Layer| !going.contains(&l.path);
                    let by = match up {
                        true => beside[..at].iter().rev().find(stays),
                        false => beside[at + 1..].iter().find(stays),
                    };
                    match by.filter(|by| !by.background) {
                        None => now.push(path.clone()),
                        Some(by) => {
                            let by = query::home(tx.stage(), &by.path).1;
                            let next = if up { Next::Above(by) } else { Next::Below(by) };
                            now.extend(arrange(tx, std::slice::from_ref(path), &home, next)?);
                        }
                    }
                }
                if !up {
                    now.reverse();
                }
                out.extend(now);
            }
        }
    }
    Ok(out)
}

/// Puts `layers`, the topmost first, into `into` one below the other; what is clipped to what goes
/// by where they are then. Returns where they are.
fn arrange(
    tx: &mut Transaction<'_>,
    layers: &[PrimPath],
    into: &PrimPath,
    first: Next,
) -> Result<Vec<PrimPath>, CommandError> {
    leave_clipping(tx, layers)?;
    let mut now: Vec<PrimPath> = Vec::with_capacity(layers.len());
    let mut moved = Vec::new();
    for path in layers {
        let (parent, own) = (path.parent().ok_or(ModelError::RootNotEditable)?, path);
        let mut children = tx.stage().children(into);
        children.retain(|c| c != own);
        let of = |by: &PrimPath| children.iter().position(|c| c == by);
        let index = match (now.last(), &first) {
            (Some(last), _) => of(last).map(|i| i + 1),
            (None, Next::Top) => Some(0),
            (None, Next::Above(by)) => of(by),
            (None, Next::Below(by)) => of(by).map(|i| i + 1),
            (None, Next::Bottom) => {
                let ground = query::layers_in(tx.stage(), into).pop();
                ground.filter(|l| l.background).and_then(|l| of(&l.path))
            }
        };
        let index = index.unwrap_or(children.len());
        let mut to = child(into, path.name())?;
        if parent != *into && tx.stage().has_prim(&to) {
            let prefix = path.name().split('_').next().unwrap_or("layer");
            to = child(into, &new_name(prefix))?;
        }
        move_everywhere(tx, path, &to, Some(index))?;
        moved.push((path.clone(), to.clone()));
        now.push(to);
    }
    follow(tx, &moved)?;
    enter_clipping(tx, &now)?;
    Ok(now)
}

/// Those of `going` that leave what they are clipped to behind are not clipped any more, nor is
/// what stays and is clipped to one that goes. (PS-CLIP-004, 007.)
fn leave_clipping(tx: &mut Transaction<'_>, going: &[PrimPath]) -> Result<(), CommandError> {
    let mut free = Vec::new();
    let mut homes: Vec<PrimPath> = Vec::new();
    for path in going {
        let home = query::home(tx.stage(), path).0;
        if homes.contains(&home) {
            continue;
        }
        for layer in query::layers_in(tx.stage(), &home) {
            let goes = going.contains(&layer.path);
            let with = layer.clipped.as_ref().map(|to| going.contains(to) == goes);
            if with == Some(false) {
                free.push(layer.path);
            } else if let (true, Some(to)) = (goes, layer.clipped) {
                // (By its own word, not only by where it is.)
                set(tx, &layer.path, "clip_to", Value::PrimRef(to))?;
            }
        }
        homes.push(home);
    }
    free.iter().try_for_each(|path| unclip(tx, path))
}

/// Those that are now between a layer and what is clipped to it are, too. (PS-CLIP-008, 009.)
fn enter_clipping(tx: &mut Transaction<'_>, now: &[PrimPath]) -> Result<(), CommandError> {
    let mut to = Vec::new();
    let mut homes: Vec<PrimPath> = Vec::new();
    for path in now {
        let home = query::home(tx.stage(), path).0;
        if homes.contains(&home) {
            continue;
        }
        let layers = query::layers_in(tx.stage(), &home).into_iter();
        let new = layers.filter(|l| now.contains(&l.path));
        to.extend(new.filter_map(|l| Some((l.path, l.clipped?))));
        homes.push(home);
    }
    for (path, base) in to {
        set(tx, &path, "clip_to", Value::PrimRef(base))?;
    }
    Ok(())
}

fn unclip(tx: &mut Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    let has = tx
        .stage()
        .prim(path)
        .is_some_and(|v| v.value("clip_to").is_some());
    match has {
        true => Ok(tx.clear_attr(path, "clip_to")?),
        false => Ok(()),
    }
}

// ----------------------------------------------------------------

pub struct GroupLayers;

#[derive(Deserialize, JsonSchema)]
pub struct GroupLayersParams {
    pub layers: Vec<PrimPath>,
    /// Shown name (default the next free "Group N").
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct GroupOutput {
    pub path: PrimPath,
    /// What is in it now, topmost first.
    pub layers: Vec<PrimPath>,
}

impl Command for GroupLayers {
    type Params = GroupLayersParams;
    type Output = GroupOutput;
    const ID: &'static str = "photo.group";
    const TITLE: &'static str = "Group Layers";
    const DESCRIPTION: &'static str = "Group layers of a photo document. The group is where the topmost of them was; their paths change. The Background becomes a layer like others.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<GroupOutput, CommandError> {
        let layers = in_order(tx.stage(), &outermost(&p.layers));
        let Some(first) = layers.first().cloned() else {
            return Err(fail("there is nothing to group"));
        };
        let mut going = Vec::with_capacity(layers.len());
        for path in &layers {
            let layer = require_layer(tx.stage(), path)?;
            if layer.kind == LayerKind::Artboard {
                return Err(fail("an artboard is in nothing else"));
            }
            going.push(layer);
        }
        let (within, own) = query::home(tx.stage(), &first);
        for layer in &going {
            check_into(tx.stage(), layer, &within)?;
            free_background(tx, layer, None)?;
        }
        let index = tx.stage().children(&within).iter().position(|c| *c == own);
        let name = p.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
            let photo = query::photo_of(tx.stage(), &within);
            let all = photo.iter().flat_map(|p| query::all_layers(tx.stage(), p));
            let taken: Vec<String> = all.map(|l| l.name).collect();
            free_name("Group", &taken)
        });
        let path = child(&within, &new_name("group"))?;
        create(tx, &path, PrimType::PHOTO_LAYER, index)?;
        set(
            tx,
            &path,
            "kind",
            Value::Enum(LayerKind::Group.token().into()),
        )?;
        set(tx, &path, "blend_mode", Value::Enum("pass_through".into()))?;
        set(tx, &path, "name", Value::String(name))?;
        let layers = arrange(tx, &layers, &path, Next::Top)?;
        Ok(GroupOutput { path, layers })
    }
}

pub struct UngroupLayers;

#[derive(Deserialize, JsonSchema)]
pub struct UngroupLayersParams {
    pub groups: Vec<PrimPath>,
}

impl Command for UngroupLayers {
    type Params = UngroupLayersParams;
    type Output = LayersOutput;
    const ID: &'static str = "photo.ungroup";
    const TITLE: &'static str = "Ungroup Layers";
    const DESCRIPTION: &'static str = "Take the layers out of groups or artboards of a photo document. The group's own opacity, mask and styles are gone. Returns the layers, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        let mut paths = Vec::new();
        for group in &in_order(tx.stage(), &outermost(&p.groups)) {
            let layer = require_layer(tx.stage(), group)?;
            if !matches!(layer.kind, LayerKind::Group | LayerKind::Artboard) {
                return Err(fail(format!("{group} is not a group")));
            }
            let (within, own) = query::home(tx.stage(), group);
            let layers = query::layers(tx.stage(), group).into_iter().map(|l| l.path);
            let layers: Vec<PrimPath> = layers.collect();
            leave_clipping(tx, std::slice::from_ref(group))?;
            paths.extend(arrange(tx, &layers, &within, Next::Above(own))?);
            // What somebody else puts into it at the same time is seen where it was.
            set(tx, group, "dissolved", Value::Bool(true))?;
        }
        Ok(LayersOutput { paths })
    }
}

// ----------------------------------------------------------------

pub struct ClipLayers;

#[derive(Deserialize, JsonSchema)]
pub struct ClipLayersParams {
    pub layers: Vec<PrimPath>,
    /// `false`: Release Clipping Mask, of these and what is clipped above them.
    pub clip: bool,
}

impl Command for ClipLayers {
    type Params = ClipLayersParams;
    type Output = ();
    const ID: &'static str = "photo.clip";
    const TITLE: &'static str = "Create or Release Clipping Mask";
    const DESCRIPTION: &'static str =
        "Clip layers of a photo document to the outline of the layer below them, or release them.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let mut layers = in_order(tx.stage(), &p.layers);
        for path in &layers {
            require_free(tx.stage(), path)?;
        }
        // (The lowest first: the others are clipped to what it is clipped to.)
        layers.reverse();
        match p.clip {
            true => layers.iter().try_for_each(|path| clip(tx, path)),
            false => layers.iter().try_for_each(|path| release(tx, path)),
        }
    }
}

/// To what is below it, or what that is clipped to.
pub(super) fn clip(tx: &mut Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    let layers = beside(tx.stage(), path);
    let at = layers.iter().position(|l| l.path == *path);
    let below = at.and_then(|at| layers.get(at + 1));
    let below =
        below.ok_or_else(|| fail(format!("there is nothing below {path} to clip it to")))?;
    let base = below.clipped.as_ref().unwrap_or(&below.path).clone();
    // What is clipped to it goes along.
    let with = layers.iter().filter(|l| l.clipped.as_ref() == Some(path));
    for layer in with.map(|l| &l.path).chain([path]) {
        set(tx, layer, "clip_to", Value::PrimRef(base.clone()))?;
    }
    Ok(())
}

fn release(tx: &mut Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    let layers = beside(tx.stage(), path);
    let at = layers.iter().position(|l| l.path == *path);
    let at = at.ok_or_else(|| fail(format!("{path} is not there")))?;
    let base = layers[at].clipped.as_ref().unwrap_or(path);
    let above = layers[..=at]
        .iter()
        .filter(|l| l.clipped.as_ref() == Some(base));
    above.map(|l| &l.path).try_for_each(|path| unclip(tx, path))
}
