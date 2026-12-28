//! Which is above which, and in what: order, groups.

use std::collections::HashMap;

use super::*;
use crate::place::{self, Placed};
use crate::{LAYERS, query};
use bae_model::commands::move_everywhere;
use bae_vector::kurbo::{Point, Rect};
use serde::Deserialize;

/// Where to.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum To {
    /// Of what each is in.
    Front,
    Back,
    /// Past the next one above it that does not go itself.
    Forward,
    Backward,
    /// Directly above this one, and into what it is in.
    Above(PrimPath),
    Below(PrimPath),
    /// On top of what is in this layer or group. A drawing: a layer of its own.
    Into(PrimPath),
}

pub struct ReorderArt;

#[derive(Deserialize, JsonSchema)]
pub struct ReorderArtParams {
    /// Objects or layers. They keep their order among each other.
    pub objects: Vec<PrimPath>,
    pub to: To,
    /// Copies go there; what is, stays.
    #[serde(default)]
    pub copy: bool,
    /// Last segments of the copies' paths, for the topmost first (default random ones).
    #[serde(default)]
    pub prims: Vec<String>,
}

impl Command for ReorderArt {
    type Params = ReorderArtParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.reorder";
    const TITLE: &'static str = "Arrange Objects";
    const DESCRIPTION: &'static str = "Bring objects or layers of a drawing to the front or back, one step forward or backward, above or below another, or into a layer or group, or copies of them. They stay where they are seen. Returns where they are now, topmost first: what goes into something else has another path.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let objects = outermost(&p.objects);
        objects
            .iter()
            .try_for_each(|o| require_art(tx.stage(), o))?;
        let objects = in_order(tx.stage(), objects);
        let objects = match p.copy {
            true => art::copies(tx, &objects, p.prims)?,
            false => objects,
        };
        let into = match &p.to {
            To::Into(within) => {
                let view = tx.stage().require_prim(within)?;
                match view.is_a(&PrimType::DRAWING) {
                    true => child(within, LAYERS)?,
                    false => within.clone(),
                }
            }
            To::Above(by) | To::Below(by) => {
                if objects.contains(by) {
                    return Err(fail(format!("{by} cannot go beside itself")));
                }
                tx.stage().require_prim(by)?;
                by.parent().ok_or(ModelError::RootNotEditable)?
            }
            // Each stays in what it is in.
            _ => {
                let mut within: Vec<(PrimPath, Vec<PrimPath>)> = Vec::new();
                for object in objects {
                    let (home, _) = home(tx.stage(), &object);
                    match within.iter_mut().find(|(w, _)| *w == home) {
                        Some((_, all)) => all.push(object),
                        None => within.push((home, vec![object])),
                    }
                }
                let mut paths = Vec::new();
                for (home, objects) in within {
                    paths.extend(arrange(tx, &home, objects, &p.to)?);
                }
                return Ok(ArtOutput { paths });
            }
        };
        for object in &objects {
            check_into(tx.stage(), object, &into)?;
        }
        let mut order = Order::of(tx.stage(), &into);
        let mut at = match &p.to {
            To::Above(by) => order.above(by),
            To::Below(by) => order.above(by).map(|i| i + 1),
            _ => Some(0),
        };
        let mut paths = Vec::with_capacity(objects.len());
        for object in objects {
            // (It counts no more where it was.)
            if let (Some(was), Some(at)) = (order.take(&object), at.as_mut()) {
                *at -= usize::from(was < *at);
            }
            let index = at.unwrap_or(0);
            let now = relocate(tx, &object, &into, index)?;
            order.put(&now, index);
            at = Some(index + 1);
            paths.push(now);
        }
        Ok(ArtOutput { paths })
    }
}

/// What `path` is seen in, and what it is there: itself, or a group that was ungrouped.
pub(super) fn home(stage: &Stage, path: &PrimPath) -> (PrimPath, PrimPath) {
    let mut own = path.clone();
    loop {
        let within = own.parent().unwrap_or_else(PrimPath::root);
        if !is_dissolved(stage, &within) {
            return (within, own);
        }
        own = within;
    }
}

fn is_dissolved(stage: &Stage, path: &PrimPath) -> bool {
    let view = stage.prim(path);
    view.is_some_and(|v| v.value("dissolved") == Some(&Value::Bool(true)))
}

fn arrange(
    tx: &mut Transaction<'_>,
    within: &PrimPath,
    objects: Vec<PrimPath>,
    to: &To,
) -> Result<Vec<PrimPath>, CommandError> {
    let mut order = Order::of(tx.stage(), within);
    let mut paths = vec![PrimPath::root(); objects.len()];
    let up = matches!(to, To::Front | To::Forward);
    let step = matches!(to, To::Forward | To::Backward);
    let last = objects.len().saturating_sub(1);
    // (The farthest one first: those behind it do not pass it.)
    let mut before: Option<PrimPath> = None;
    for k in 0..objects.len() {
        let k = if up { k } else { last - k };
        let object = &objects[k];
        let own = home(tx.stage(), object).1;
        let was = order.take(object).or_else(|| order.above(&own));
        let end = match (&before, up) {
            // (It is there: it went first.)
            (Some(b), true) => order.above(b).map_or(0, |i| i + 1),
            (Some(b), false) => order.above(b).unwrap_or(0),
            (None, true) => 0,
            (None, false) => order.now.len(),
        };
        let index = match was.filter(|_| step) {
            Some(was) => {
                // Past one that is seen.
                let seen = |i: usize| {
                    let path = &order.all[order.now[i] as usize];
                    let view = tx.stage().prim(path);
                    let art = view.is_some_and(|v| v.prim_type().is_some_and(query::is_artwork));
                    art && (!is_dissolved(tx.stage(), path)
                        || !query::artwork(tx.stage(), path).is_empty())
                };
                match up {
                    true => (end..was).rev().find(|i| seen(*i)).unwrap_or(was),
                    false => (was..end).find(|i| seen(*i)).map_or(was, |i| i + 1),
                }
            }
            None => end,
        };
        let now = match was == Some(index) {
            true => object.clone(),
            false => relocate(tx, object, within, index)?,
        };
        order.put(&now, index);
        before = Some(now.clone());
        paths[k] = now;
    }
    Ok(paths)
}

/// The children of something, for many moves among them.
struct Order {
    all: Vec<PrimPath>,
    numbers: HashMap<PrimPath, u32>,
    now: Vec<u32>,
}

impl Order {
    fn of(stage: &Stage, within: &PrimPath) -> Self {
        let mut out = Order {
            all: Vec::new(),
            numbers: HashMap::new(),
            now: Vec::new(),
        };
        for (i, path) in stage.children(within).into_iter().enumerate() {
            out.put(&path, i);
        }
        out
    }

    fn above(&self, path: &PrimPath) -> Option<usize> {
        let number = self.numbers.get(path)?;
        self.now.iter().position(|n| n == number)
    }

    fn take(&mut self, path: &PrimPath) -> Option<usize> {
        let at = self.above(path)?;
        self.now.remove(at);
        Some(at)
    }

    fn put(&mut self, path: &PrimPath, at: usize) {
        let next = self.all.len() as u32;
        let number = *self.numbers.entry(path.clone()).or_insert(next);
        if number == next {
            self.all.push(path.clone());
        }
        self.now.insert(at.min(self.now.len()), number);
    }
}

/// Topmost first, as they are drawn.
pub fn in_order(stage: &Stage, objects: Vec<PrimPath>) -> Vec<PrimPath> {
    let mut within: HashMap<PrimPath, HashMap<PrimPath, usize>> = HashMap::new();
    let mut key = |path: &PrimPath| {
        let mut key = Vec::new();
        for path in path.self_and_ancestors() {
            let Ok(path) = PrimPath::new(path) else {
                continue;
            };
            let Some(parent) = path.parent() else { break };
            let of = within.entry(parent.clone()).or_insert_with(|| {
                let all = stage.children(&parent).into_iter();
                all.enumerate().map(|(i, p)| (p, i)).collect()
            });
            key.push(of.get(&path).copied().unwrap_or(usize::MAX));
        }
        key.reverse();
        key
    };
    let mut all: Vec<_> = objects.into_iter().map(|o| (key(&o), o)).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all.into_iter().map(|(_, o)| o).collect()
}

/// Whether `object` can be in `into`.
fn check_into(stage: &Stage, object: &PrimPath, into: &PrimPath) -> Result<(), CommandError> {
    let is = |path: &PrimPath, t: &PrimType| stage.prim(path).is_some_and(|v| v.is_a(t));
    let layer = is(object, &PrimType::ART_LAYER);
    let drawing = query::drawing_of(stage, into);
    if drawing.is_none() || drawing != query::drawing_of(stage, object) {
        return Err(fail(format!("{object} is of another drawing than {into}")));
    }
    let top = into.name() == LAYERS && into.parent() == drawing;
    let fits = match layer {
        true => top || is(into, &PrimType::ART_LAYER),
        false => {
            let own = [PrimType::ART_LAYER, PrimType::ART_GROUP];
            own.iter().any(|t| is(into, t))
                || query::is_apart(stage, into)
                || query::is_mask(stage, into)
        }
    };
    if !fits {
        return Err(fail(format!("{object} cannot be in {into}")));
    }
    if into.self_and_ancestors().any(|p| p == object.as_str()) {
        return Err(fail(format!("{object} cannot be in itself")));
    }
    match into.parent().filter(|_| query::is_mask(stage, into)) {
        _ if top || query::is_apart(stage, into) => Ok(()),
        Some(of) => require_art(stage, &of),
        None => require_art(stage, into),
    }
}

/// Puts `object` into `into` at `index` among what is there without it. It stays where it is seen,
/// and what refers to it finds it.
pub(super) fn relocate(
    tx: &mut Transaction<'_>,
    object: &PrimPath,
    into: &PrimPath,
    index: usize,
) -> Result<PrimPath, CommandError> {
    let from = object.parent().ok_or(ModelError::RootNotEditable)?;
    if from == *into {
        move_everywhere(tx, object, object, Some(index))?;
        return Ok(object.clone());
    }
    let mut to = child(into, object.name())?;
    if tx.stage().has_prim(&to) {
        let prefix = object.name().split('_').next().unwrap_or("art");
        to = child(into, &new_name(prefix))?;
    }
    let (was, now) = (
        place::in_drawing(tx.stage(), &from),
        place::in_drawing(tx.stage(), into),
    );
    move_everywhere(tx, object, &to, Some(index))?;
    if was != now {
        let placed = Placed::of(&tx.stage().require_prim(&to)?);
        let after = placed.after(now.inverse() * was);
        for (attr, value) in after.changes(&placed) {
            set(tx, &to, attr, value)?;
        }
    }
    let layer = tx
        .stage()
        .prim(&to)
        .is_some_and(|v| v.is_a(&PrimType::ART_LAYER));
    if layer {
        // (Comps show layers. Nothing else is shown from elsewhere.)
        follow(tx, object, &to)?;
    }
    Ok(to)
}

/// What showed `from`, or something in it, shows it at `to`.
fn follow(tx: &mut Transaction<'_>, from: &PrimPath, to: &PrimPath) -> Result<(), CommandError> {
    let mut found = Vec::new();
    let mut open = vec![PrimPath::root()];
    while let Some(path) = open.pop() {
        if let Some(view) = tx.stage().prim(&path) {
            let source = view.value("source").and_then(Value::as_prim_ref);
            if let Some(now) = source.and_then(|s| s.reparent(from, to)) {
                found.push((path.clone(), now));
            }
            // (Nothing in a drawing shows a layer.)
            if view.is_a(&PrimType::DRAWING) {
                continue;
            }
        }
        open.extend(tx.stage().children(&path));
    }
    for (path, now) in found {
        tx.allow_locked(|tx| set(tx, &path, "source", Value::PrimRef(now)))?;
    }
    Ok(())
}

// ----------------------------------------------------------------

pub struct GroupArt;

#[derive(Deserialize, JsonSchema)]
pub struct GroupArtParams {
    /// Objects of a drawing; not layers.
    pub objects: Vec<PrimPath>,
    #[serde(default)]
    pub name: Option<String>,
    /// The topmost one is the clipping path of the others (Object > Clipping Mask > Make).
    #[serde(default)]
    pub clip: bool,
    /// Last segment of its path (default a random one): whoever asks knows where it will be.
    #[serde(default)]
    pub prim: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct GroupOutput {
    pub path: PrimPath,
    /// What is in it now, topmost first.
    pub objects: Vec<PrimPath>,
}

impl Command for GroupArt {
    type Params = GroupArtParams;
    type Output = GroupOutput;
    const ID: &'static str = "art.group";
    const TITLE: &'static str = "Group Objects";
    const DESCRIPTION: &'static str = "Group objects of a drawing, or make a clipping mask of them. The group is where the topmost of them was; their paths change.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<GroupOutput, CommandError> {
        let objects = outermost(&p.objects);
        for object in &objects {
            require_art(tx.stage(), object)?;
            if tx.stage().require_prim(object)?.is_a(&PrimType::ART_LAYER) {
                return Err(fail(format!(
                    "{object} is a layer: only objects can be grouped"
                )));
            }
        }
        let objects = in_order(tx.stage(), objects);
        let Some(first) = objects.first() else {
            return Err(fail("there is nothing to group"));
        };
        if p.clip && (objects.len() < 2 || !can_clip(tx.stage(), first)) {
            return Err(fail(
                "a clipping mask needs a path or text above something else",
            ));
        }
        let (within, first) = home(tx.stage(), first);
        for object in &objects {
            check_into(tx.stage(), object, &within)?;
        }
        let index = tx
            .stage()
            .children(&within)
            .iter()
            .position(|c| *c == first);
        let to_drawing = place::in_drawing(tx.stage(), &within);
        let mut all: Option<Rect> = None;
        for object in &objects {
            let from = object.parent().unwrap_or_else(PrimPath::root);
            let from = to_drawing.inverse() * place::in_drawing(tx.stage(), &from);
            if let Some(is) = place::bounds(tx.stage(), object, from) {
                all = Some(all.map_or(is, |all| all.union(is)));
            }
        }
        let path = child(&within, &p.prim.unwrap_or_else(|| new_name("group")))?;
        create(tx, &path, PrimType::ART_GROUP, index)?;
        if let Some(name) = p.name.filter(|n| !n.trim().is_empty()) {
            set(tx, &path, "name", Value::String(name))?;
        }
        let middle = all.map_or(Point::ZERO, |all| all.center());
        let middle = Value::Vec2([middle.x, middle.y]);
        set(tx, &path, "transform:anchor_point", middle.clone())?;
        set(tx, &path, place::POSITION, middle)?;
        let mut now = Vec::with_capacity(objects.len());
        for (i, object) in objects.iter().enumerate() {
            now.push(relocate(tx, object, &path, i)?);
        }
        if p.clip {
            // Its own colors are gone, as in Illustrator; it can be given others.
            look::clear(tx, &now[0])?;
            set(tx, &now[0], "clips", Value::Bool(true))?;
        }
        Ok(GroupOutput { path, objects: now })
    }
}

fn can_clip(stage: &Stage, path: &PrimPath) -> bool {
    let view = stage.prim(path);
    view.is_some_and(|v| v.is_a(&PrimType::ART_PATH) || v.is_a(&PrimType::ART_TEXT))
}

pub struct UngroupArt;

#[derive(Deserialize, JsonSchema)]
pub struct UngroupArtParams {
    pub groups: Vec<PrimPath>,
    /// Ungroup All: also the groups in them, but not clipping groups, and nothing that is only
    /// drawn (an effect).
    #[serde(default)]
    pub all: bool,
}

impl Command for UngroupArt {
    type Params = UngroupArtParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.ungroup";
    const TITLE: &'static str = "Ungroup Objects";
    const DESCRIPTION: &'static str = "Take the objects out of groups of a drawing (also: release a clipping mask). They stay where they are seen; what was done to the group as a whole, its opacity and its own fills and strokes, goes with it. Returns the objects, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut paths = Vec::new();
        for group in &outermost(&p.groups) {
            require_art(tx.stage(), group)?;
            if !is_plain_group(tx.stage(), group) {
                return Err(fail(format!("{group} is not a group")));
            }
            ungroup(tx, group, p.all, &mut paths)?;
        }
        Ok(ArtOutput { paths })
    }
}

/// A group whose objects can be taken out of it.
fn is_plain_group(stage: &Stage, path: &PrimPath) -> bool {
    stage.prim(path).is_some_and(|view| {
        let live = view.value("live:kind").and_then(Value::as_str);
        view.is_a(&PrimType::ART_GROUP) && live.is_none_or(|kind| kind == "none")
    })
}

/// Takes the objects out of `group`; `all`: those of groups in it, too. Returns how many more there
/// are now where it is.
pub(super) fn ungroup(
    tx: &mut Transaction<'_>,
    group: &PrimPath,
    all: bool,
    paths: &mut Vec<PrimPath>,
) -> Result<usize, CommandError> {
    let within = group.parent().ok_or(ModelError::RootNotEditable)?;
    let at = tx.stage().children(&within).iter().position(|c| c == group);
    let at = at.unwrap_or(0);
    let mut more = 0;
    // (Of a group in it that was ungrouped, too.)
    for object in &query::artwork(tx.stage(), group) {
        let clips = |stage: &Stage, group: &PrimPath| {
            let inside = query::artwork(stage, group);
            inside.iter().any(|o| {
                let view = stage.prim(o);
                view.is_some_and(|v| v.value("clips") == Some(&Value::Bool(true)))
            })
        };
        let goes = all && is_plain_group(tx.stage(), object) && !clips(tx.stage(), object);
        let now = relocate(tx, object, &within, at + more)?;
        more += 1;
        if tx.stage().require_prim(&now)?.value("clips").is_some() {
            tx.clear_attr(&now, "clips")?;
        }
        match goes {
            true => more += ungroup(tx, &now, all, paths)?,
            false => paths.push(now),
        }
    }
    // What somebody else puts into it at the same time is seen where it was.
    set(tx, group, "dissolved", Value::Bool(true))?;
    Ok(more)
}
