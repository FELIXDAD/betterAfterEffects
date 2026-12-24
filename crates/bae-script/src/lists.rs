//! What scripts count in: the layers of a comp (`comp.layer(3)`, `numLayers`) and the items of
//! the project (`app.project.item(3)`). A list is made when a script first asks for a member and
//! follows the run's edits from then on; the script gets the members it asks for. (With 5000
//! layers, `comp.layer(1)` after an edit took 25 ms when it was all made anew.)

use std::cell::RefCell;
use std::hash::Hash;

use bae_model::{Change, PrimPath, PrimType, Stage, Transaction, Value};
use bae_motion::query;
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{Value as Json, json};

use crate::host::{RunMark, bool_attr, item_kind, item_type, parent_folder, view};

/// A list with more changes than this is made anew.
const FEW: usize = 8;

/// A list of no more members than this is told whole: asking twice costs a script more.
/// (The tests' lists are short; they are to be told in parts, too.)
const SMALL: usize = if cfg!(test) { 3 } else { 16 };

/// What a list's indexes are made of.
const INDEXED: [&str; 6] = [
    "name",
    "kind",
    "solo",
    "source",
    "track_matte",
    "track_matte_layer",
];

/// The lists of a run.
#[derive(Default)]
pub(crate) struct Lists {
    /// Goes up when a member that a script may have is another one, or has another name or kind
    /// (`__lists()`): it keeps what it has until then.
    pub version: u32,
    /// The transaction's changes they are of.
    run: u64,
    seen: usize,
    /// By the folder of a comp's layers.
    layers: FxHashMap<PrimPath, List>,
    items: Option<List>,
    /// The paths that items and layers left since the script began, oldest first (`__gone()`: how
    /// many).
    pub gone: Vec<Left>,
}

/// A path that an item or a layer left.
#[derive(serde::Serialize)]
pub(crate) struct Left {
    at: PrimPath,
    /// Where an item went: the script's object of it goes along. None: it was removed, or it is a
    /// layer that is in another comp now. What comes to its path has another object.
    to: Option<PrimPath>,
    /// It was in a comp that is still there, so no items or layers were in it.
    in_comp: bool,
}

/// Which members a script asks for.
pub(crate) struct Asked {
    pub at: usize,
    pub count: usize,
}

impl Lists {
    /// Follows what the transaction changed since.
    pub fn follow(&mut self, tx: &mut Transaction<'_>) {
        let run = tx.memo::<RunMark>().0;
        let (stage, changes) = (tx.stage(), tx.changes());
        if (self.run, self.seen) == (run, changes.len()) {
            return;
        }
        // (Those of a new run are all new.)
        let since = if run == self.run { self.seen } else { 0 };
        let newest = changes.get(since..).unwrap_or_default();
        let left = (0..newest.len()).filter_map(|i| left(stage, &newest[i..]));
        self.gone.extend(left);
        // What a prim refers to shows in it, too, without a change of its own.
        let newer = changes
            .get(self.seen..)
            .filter(|_| run == self.run && !stage.may_refer());
        match newer {
            Some(newer) => newer.iter().for_each(|change| self.note(stage, change)),
            // (Before the first there was nothing to keep.)
            None if self.run == 0 => {}
            None => self.start_over(),
        }
        (self.run, self.seen) = (run, changes.len());
    }

    /// Everything may be another.
    fn start_over(&mut self) {
        self.layers.clear();
        self.items = None;
        self.version = self.version.wrapping_add(1);
    }

    fn note(&mut self, stage: &Stage, change: &Change) {
        match change {
            Change::AttrChanged { path, attr, .. } => {
                if INDEXED.contains(&attr.as_str()) {
                    self.touched(stage, path, attr == "name" || attr == "kind");
                }
            }
            Change::PrimMoved { from, to } => {
                self.moved(stage, from);
                self.moved(stage, to);
            }
            _ => self.moved(stage, change.path()),
        }
    }

    /// An [`INDEXED`] attribute of `path` is another; `told`: one that scripts are told with the
    /// member.
    fn touched(&mut self, stage: &Stage, path: &PrimPath, told: bool) {
        let Some(parent) = path.parent() else { return };
        let shown = match self.layers.get_mut(&parent) {
            Some(layers) => {
                layers.touched.push(path.clone());
                true
            }
            None => told && self.items.is_some() && query::owning_comp(stage, &parent).is_none(),
        };
        self.version = self.version.wrapping_add((told && shown).into());
    }

    /// `path` came, went, moved or became something else.
    fn moved(&mut self, stage: &Stage, path: &PrimPath) {
        let parent = path.parent().unwrap_or_else(PrimPath::root);
        let shown = if let Some(layers) = self.layers.get_mut(&parent) {
            layers.changed.push(path.clone());
            true
        } else if let Some(comp) = query::owning_comp(stage, &parent) {
            // (In a layer, or something else of a comp.)
            query::layers_folder(&comp) == *path && self.layers.remove(path).is_some()
        } else {
            let known = self.layers.len();
            self.layers.retain(|folder, _| !path.is_prefix_of(folder));
            if let Some(items) = &mut self.items {
                items.changed.push(path.clone());
            }
            self.items.is_some() || self.layers.len() < known
        };
        self.version = self.version.wrapping_add(shown.into());
    }

    /// The layers of `comp`, in the stack's order.
    fn layers_of(&mut self, stage: &Stage, comp: &PrimPath) -> Result<&mut List, String> {
        let folder = query::layers_folder(comp);
        if !self.layers.contains_key(&folder) {
            view(stage, comp)?;
            if item_type(stage, comp) != Some("comp") {
                return Err(format!("{comp} is not a project item"));
            }
        }
        let list = self
            .layers
            .entry(folder)
            .or_insert_with_key(|folder| List::new(stage, Of::Layers(folder.clone())));
        list.catch_up(stage);
        Ok(list)
    }

    /// Layers of `comp` by their places.
    pub fn layers(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        asked: &Asked,
    ) -> Result<Json, String> {
        let list = self.layers_of(stage, comp)?;
        Ok(some(&list.all, asked, |layer| layer_row(stage, layer)))
    }

    /// The first layer of `comp` named `name`.
    pub fn layer_named(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        name: &str,
    ) -> Result<Json, String> {
        let list = self.layers_of(stage, comp)?;
        let at = list.first_named(stage, name).unwrap_or(list.all.len());
        Ok(some(&list.all, &Asked { at, count: 1 }, |layer| {
            layer_row(stage, layer)
        }))
    }

    /// `layer`, with its place and the comp it is in, and the layers after it.
    pub fn layers_from(
        &mut self,
        stage: &Stage,
        layer: &PrimPath,
        count: usize,
    ) -> Result<Json, String> {
        if !view(stage, layer)?.is_a(&PrimType::LAYER) {
            return Err(format!("{layer} is not a layer"));
        }
        let comp = query::owning_comp(stage, layer).ok_or("the layer is not in a comp")?;
        let list = self.layers_of(stage, &comp)?;
        let at = list.all.iter().position(|l| l == layer);
        let at = at.ok_or("the layer is not in a comp")?;
        let mut out = some(&list.all, &Asked { at, count }, |layer| {
            layer_row(stage, layer)
        });
        (out["of"], out["place"]) = (json!(comp), json!(at));
        Ok(out)
    }

    fn items_of(&mut self, stage: &Stage) -> &mut List {
        let list = self
            .items
            .get_or_insert_with(|| List::new(stage, Of::Items));
        list.catch_up(stage);
        list
    }

    /// Items of the project by their places in the Project panel's order; with `folder` (`/`:
    /// those in none) the items right in it.
    pub fn items(&mut self, stage: &Stage, folder: Option<&PrimPath>, asked: &Asked) -> Json {
        let list = self.items_of(stage);
        // (Most are in the same folder as the one before.)
        let last = RefCell::new((String::new(), Json::Null));
        let row = |item: &PrimPath| {
            let place = item.self_and_ancestors().nth(1).unwrap_or("/");
            let mut last = last.borrow_mut();
            if last.0 != place {
                *last = (place.to_owned(), json!(parent_folder(stage, item)));
            }
            item_row(stage, item, last.1.clone())
        };
        let Some(folder) = folder else {
            return some(&list.all, asked, row);
        };
        let inside: Vec<&PrimPath> = if folder.is_root() {
            // (Asked once for all those in the same place.)
            let mut last = ("", true);
            let in_none = list.all.iter().filter(|item| {
                let parent = item.self_and_ancestors().nth(1).unwrap_or("/");
                if last.0 != parent {
                    last = (parent, parent_folder(stage, item).is_none());
                }
                last.1
            });
            in_none.collect()
        } else if item_type(stage, folder) == Some("folder") {
            let at = list.all.iter().position(|item| item == folder);
            let within = list.all.iter().skip(at.map_or(list.all.len(), |at| at + 1));
            let depth = folder.depth() + 1;
            within
                .take_while(|item| folder.is_prefix_of(item))
                .filter(|item| item.depth() == depth)
                .collect()
        } else {
            Vec::new()
        };
        some(&inside, asked, |item| row(item))
    }

    /// Whether a layer of `comp` is on solo.
    pub fn soloed(&mut self, stage: &Stage, comp: &PrimPath) -> Result<bool, String> {
        let list = self.layers_of(stage, comp)?;
        let solo = index(&mut list.solo, stage, &list.all, is_solo);
        Ok(!solo.of.is_empty())
    }

    /// The cameras of `comp`, topmost first.
    pub fn cameras(&mut self, stage: &Stage, comp: &PrimPath) -> Result<Json, String> {
        let list = self.layers_of(stage, comp)?;
        let cameras = index(&mut list.picked, stage, &list.all, is_camera);
        let rows = cameras.members(&list.all).map(|l| layer_row(stage, l));
        Ok(rows.collect())
    }

    /// The comps with a layer of `item`, in the project's order.
    pub fn used_in(&mut self, stage: &Stage, item: &PrimPath) -> Result<Json, String> {
        let items = self.items_of(stage);
        let comps = index(&mut items.picked, stage, &items.all, is_comp);
        let comps: Vec<PrimPath> = comps.members(&items.all).cloned().collect();
        let mut rows = Vec::new();
        for comp in comps {
            let list = self.layers_of(stage, &comp)?;
            let sources = index(&mut list.sources, stage, &list.all, source);
            if sources.with.contains_key(item) {
                rows.push(item_row(stage, &comp, json!(parent_folder(stage, &comp))));
            }
        }
        Ok(rows.into())
    }

    /// Whether footage has sound, or a layer of a comp that is on. `now`: where something is that
    /// a command moved away; `seen`: items not to look at again (two people may put two comps into
    /// each other).
    pub fn has_audio(
        &mut self,
        stage: &Stage,
        item: &PrimPath,
        now: &dyn Fn(&PrimPath) -> Option<PrimPath>,
        seen: &mut FxHashSet<PrimPath>,
    ) -> Result<bool, String> {
        let moved = now(item);
        let item = moved.as_ref().unwrap_or(item);
        let prim = view(stage, item)?;
        if item_type(stage, item) == Some("footage") {
            return Ok(bool_attr(&prim, "has_audio", false));
        }
        seen.insert(item.clone());
        let mut of = Vec::new();
        {
            let list = self.layers_of(stage, item)?;
            let sources = index(&mut list.sources, stage, &list.all, source);
            let mut asked = FxHashSet::default();
            for layer in &list.all {
                if let Some(source) = sources.of.get(layer)
                    && !asked.contains(source)
                    && !seen.contains(source)
                    && (stage.prim(layer)).is_some_and(|v| bool_attr(&v, "audio_enabled", true))
                {
                    asked.insert(source);
                    of.push(source.clone());
                }
            }
        }
        for source in of {
            if !seen.contains(&source) && self.has_audio(stage, &source, now, seen)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The layer that is the track matte of `layer` in `comp`, and whether `layer` is one.
    pub fn mattes(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        layer: &PrimPath,
    ) -> Result<(Option<PrimPath>, bool), String> {
        let list = self.layers_of(stage, comp)?;
        let mattes = index(&mut list.mattes, stage, &list.all, matte);
        let place = list.all.iter().position(|l| l == layer);
        let above = || list.all.get(place?.checked_sub(1)?).cloned();
        let own = matte(stage, layer).and_then(|chosen| chosen.or_else(above));
        let below = place.and_then(|place| list.all.get(place + 1));
        let is_one = mattes.with.contains_key(&Some(layer.clone()))
            || below.is_some_and(|below| mattes.of.get(below) == Some(&None));
        Ok((own, is_one))
    }
}

/// The members `asked` for of `all` (or all of them), and how many there are.
pub(crate) fn some<T>(all: &[T], asked: &Asked, row: impl Fn(&T) -> Json) -> Json {
    let (at, end) = if all.len() <= SMALL {
        (0, all.len())
    } else {
        let at = asked.at.min(all.len());
        (at, at.saturating_add(asked.count).min(all.len()))
    };
    let rows: Vec<Json> = all[at..end].iter().map(row).collect();
    // (`json!` would copy the rows.)
    let mut out = json!({ "length": all.len(), "at": at });
    out["rows"] = rows.into();
    out
}

/// The path that an item or a layer left with the first of `changes`.
fn left(stage: &Stage, changes: &[Change]) -> Option<Left> {
    let (at, to) = match changes.first()? {
        Change::PrimRemoved { path } => (path, None),
        Change::PrimMoved { from, to } if from != to => (from, Some(to)),
        _ => return None,
    };
    // Another sublayer may still have it, if nothing else came there.
    let comes = |c: &Change| matches!(c, Change::PrimCreated { path } | Change::PrimMoved { to: path, .. } if path == at);
    if stage.has_prim(at) && !changes.iter().any(comes) {
        return None;
    }
    // (What is in a layer, and what is in a comp and is none, has no object that is kept.)
    let above = at.parent()?;
    let in_comp = query::owning_comp(stage, &above).is_some();
    let to = to.filter(|to| !query::is_layer(stage, to));
    if query::owning_layer(stage, &above).is_some() || in_comp && to.is_some() {
        return None;
    }
    Some(Left {
        at: at.clone(),
        to: to.cloned(),
        in_comp,
    })
}

fn layer_row(stage: &Stage, path: &PrimPath) -> Json {
    json!({
        "path": path,
        "kind": query::layer_kind(stage, path),
        "name": query::display_name_of(stage, path),
    })
}

fn item_row(stage: &Stage, path: &PrimPath, parent: Json) -> Json {
    json!({
        "path": path,
        "type": stage.prim(path).as_ref().and_then(item_kind),
        "name": query::display_name_of(stage, path),
        "parent": parent,
    })
}

enum Of {
    /// The layers in this folder of a comp.
    Layers(PrimPath),
    Items,
}

/// Prims in the project's order.
struct List {
    of: Of,
    all: Vec<PrimPath>,
    /// They, or something they are in, came, went or moved since `all` was right.
    changed: Vec<PrimPath>,
    /// Something [`INDEXED`] of them is another since the indexes were right.
    touched: Vec<PrimPath>,
    names: Option<Index<String>>,
    solo: Option<Index<()>>,
    /// The cameras of a comp, the comps of the project.
    picked: Option<Index<()>>,
    /// What the layers are of.
    sources: Option<Index<PrimPath>>,
    /// The layers with a track matte: a chosen one, or the layer above.
    mattes: Option<Index<Option<PrimPath>>>,
}

impl List {
    fn new(stage: &Stage, of: Of) -> Self {
        Self {
            all: of.members(stage),
            of,
            changed: Vec::new(),
            touched: Vec::new(),
            names: None,
            solo: None,
            picked: None,
            sources: None,
            mattes: None,
        }
    }

    fn catch_up(&mut self, stage: &Stage) {
        let mut changed = std::mem::take(&mut self.changed);
        changed.sort_unstable();
        changed.dedup();
        if changed.len() > FEW || !self.put_right(stage, &changed) {
            self.all = self.of.members(stage);
        }
        if matches!(self.of, Of::Items) && !changed.is_empty() {
            // (Of a folder that moved only the folder is in `changed`.)
            self.picked = None;
        }
        changed.append(&mut self.touched);
        for path in &changed {
            read(&mut self.names, stage, path);
            read(&mut self.solo, stage, path);
            read(&mut self.picked, stage, path);
            read(&mut self.sources, stage, path);
            read(&mut self.mattes, stage, path);
        }
    }

    /// Takes out what is at or below `changed` and puts in what is there now. `false` when only
    /// making the list anew tells the places.
    fn put_right(&mut self, stage: &Stage, changed: &[PrimPath]) -> bool {
        let mut there = Vec::new();
        for path in changed {
            if let Some(first) = self.all.iter().position(|p| path.is_prefix_of(p)) {
                let within = self.all[first..].iter();
                let count = within.take_while(|p| path.is_prefix_of(p)).count();
                self.all.drain(first..first + count);
            }
            if changed.iter().any(|p| p.is_ancestor_of(path)) || !stage.has_prim(path) {
                continue;
            }
            let Some(place) = stage.child_place(path) else {
                return false;
            };
            there.push((path.depth(), place, path));
        }
        // (What they come after is in the list then.)
        there.sort_unstable();
        for (.., path) in there {
            let members = self.of.members_at(stage, path);
            if members.is_empty() {
                continue;
            }
            let Some(place) = self.place(stage, path) else {
                return false;
            };
            self.all.splice(place..place, members);
        }
        true
    }

    /// Where what is at or below `path` belongs: after the last one before it.
    fn place(&self, stage: &Stage, path: &PrimPath) -> Option<usize> {
        let mut path = path.clone();
        loop {
            let parent = path.parent()?;
            for before in (0..stage.child_place(&path)?).rev() {
                let before = stage.child_at(&parent, before)?;
                if let Some(last) = self.all.iter().rposition(|p| before.is_prefix_of(p)) {
                    return Some(last + 1);
                }
            }
            if let Some(own) = self.all.iter().position(|p| *p == parent) {
                return Some(own + 1);
            }
            if parent.is_root() || matches!(self.of, Of::Layers(_)) {
                return Some(0);
            }
            path = parent;
        }
    }

    fn first_named(&mut self, stage: &Stage, name: &str) -> Option<usize> {
        let names = index(&mut self.names, stage, &self.all, |stage, path| {
            stage.prim(path).map(|v| query::display_name(&v))
        });
        match names.with.get(name)?.as_slice() {
            [only] => self.all.iter().position(|path| path == only),
            _ => (self.all.iter()).position(|path| names.of.get(path).is_some_and(|of| of == name)),
        }
    }
}

impl Of {
    fn members(&self, stage: &Stage) -> Vec<PrimPath> {
        match self {
            Self::Layers(folder) => stage.children_of_type(folder, &PrimType::LAYER),
            Self::Items => items_in(stage, stage.children(&PrimPath::root())),
        }
    }

    /// Those at or below `path`, one that was in the list or could be.
    fn members_at(&self, stage: &Stage, path: &PrimPath) -> Vec<PrimPath> {
        match self {
            Self::Layers(_) if query::is_layer(stage, path) => vec![path.clone()],
            Self::Layers(_) => Vec::new(),
            Self::Items => items_in(stage, vec![path.clone()]),
        }
    }
}

/// The project items at or below `paths`.
fn items_in(stage: &Stage, mut paths: Vec<PrimPath>) -> Vec<PrimPath> {
    let mut items = Vec::new();
    paths.reverse();
    while let Some(path) = paths.pop() {
        let Some(v) = stage.prim(&path) else { continue };
        let kind = item_kind(&v);
        if !(kind == Some("comp") || v.is_a(&PrimType::LAYER)) {
            paths.extend(stage.children(&path).into_iter().rev());
        }
        if kind.is_some() && !crate::host::is_container(&path) {
            items.push(path);
        }
    }
    items
}

fn is_solo(stage: &Stage, layer: &PrimPath) -> Option<()> {
    bool_attr(&stage.prim(layer)?, "solo", false).then_some(())
}

fn is_camera(stage: &Stage, layer: &PrimPath) -> Option<()> {
    (query::layer_kind(stage, layer)? == "camera").then_some(())
}

fn is_comp(stage: &Stage, item: &PrimPath) -> Option<()> {
    (item_kind(&stage.prim(item)?)? == "comp").then_some(())
}

fn source(stage: &Stage, layer: &PrimPath) -> Option<PrimPath> {
    stage.prim(layer)?.value("source")?.as_prim_ref().cloned()
}

/// The layer chosen as `layer`'s track matte (`None`: the one above it), if it has one.
#[allow(clippy::option_option)]
fn matte(stage: &Stage, layer: &PrimPath) -> Option<Option<PrimPath>> {
    let v = stage.prim(layer)?;
    let kind = query::static_value(&v, "track_matte")?;
    if kind.as_str()? == "none" {
        return None;
    }
    let chosen = v.value("track_matte_layer").and_then(Value::as_prim_ref);
    Some(chosen.cloned())
}

/// What members have (those that have it), and who has it.
struct Index<K> {
    of: FxHashMap<PrimPath, K>,
    with: FxHashMap<K, Vec<PrimPath>>,
    key: fn(&Stage, &PrimPath) -> Option<K>,
}

/// The index `kept`; made of `all` the first time.
fn index<'a, K: Hash + Eq + Clone>(
    kept: &'a mut Option<Index<K>>,
    stage: &Stage,
    all: &[PrimPath],
    key: fn(&Stage, &PrimPath) -> Option<K>,
) -> &'a Index<K> {
    kept.get_or_insert_with(|| {
        let (of, with) = Default::default();
        let mut index = Index { of, with, key };
        all.iter().for_each(|path| index.read(stage, path));
        index
    })
}

fn read<K: Hash + Eq + Clone>(kept: &mut Option<Index<K>>, stage: &Stage, path: &PrimPath) {
    if let Some(index) = kept {
        index.read(stage, path);
    }
}

impl<K: Hash + Eq + Clone> Index<K> {
    /// What `path` has now.
    fn read(&mut self, stage: &Stage, path: &PrimPath) {
        let has = (self.key)(stage, path);
        if self.of.get(path) == has.as_ref() {
            return;
        }
        if let Some(had) = self.of.remove(path)
            && let Some(with) = self.with.get_mut(&had)
        {
            with.retain(|p| p != path);
            if with.is_empty() {
                self.with.remove(&had);
            }
        }
        if let Some(has) = has {
            self.of.insert(path.clone(), has.clone());
            self.with.entry(has).or_default().push(path.clone());
        }
    }

    /// Those of `all` that have it.
    fn members<'a>(&'a self, all: &'a [PrimPath]) -> impl Iterator<Item = &'a PrimPath> {
        let some = !self.of.is_empty();
        let all = all.iter().filter(move |_| some);
        all.filter(|path| self.of.contains_key(*path))
    }
}

#[cfg(test)]
pub(crate) mod tests;
