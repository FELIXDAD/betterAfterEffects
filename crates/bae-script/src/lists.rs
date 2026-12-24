//! What scripts count in: the layers of a comp (`comp.layer(3)`, `numLayers`) and the items of
//! the project (`app.project.item(3)`). A list is made when a script first asks for a member and
//! follows the run's edits from then on; the script gets the members it asks for. (With 5000
//! layers, `comp.layer(1)` after an edit took 25 ms when it was all made anew.)

use std::borrow::Borrow;
use std::cell::RefCell;

use bae_model::{Change, PrimPath, PrimType, Stage, Transaction};
use bae_motion::query;
use rustc_hash::FxHashMap;
use serde_json::{Value as Json, json};

use crate::host::{RunMark, item_kind, item_type, parent_folder, view};

/// A list with more changes than this is made anew.
const FEW: usize = 8;

/// A list of no more members than this is told whole: asking twice costs a script more.
/// (The tests' lists are short; they are to be told in parts, too.)
const SMALL: usize = if cfg!(test) { 3 } else { 16 };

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
                if attr == "name" || attr == "kind" {
                    self.renamed(stage, path);
                }
            }
            Change::PrimMoved { from, to } => {
                self.moved(stage, from);
                self.moved(stage, to);
            }
            _ => self.moved(stage, change.path()),
        }
    }

    /// `path` has another name, or is of another kind.
    fn renamed(&mut self, stage: &Stage, path: &PrimPath) {
        let Some(parent) = path.parent() else { return };
        let shown = match self.layers.get_mut(&parent) {
            Some(layers) => {
                layers.renamed.push(path.clone());
                true
            }
            None => self.items.is_some() && query::owning_comp(stage, &parent).is_none(),
        };
        self.version = self.version.wrapping_add(shown.into());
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

    /// Items of the project by their places in the Project panel's order; with `folder` (`/`:
    /// those in none) the items right in it.
    pub fn items(&mut self, stage: &Stage, folder: Option<&PrimPath>, asked: &Asked) -> Json {
        let list = self
            .items
            .get_or_insert_with(|| List::new(stage, Of::Items));
        list.catch_up(stage);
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
        some(&inside, asked, row)
    }
}

/// The members `asked` for of `all` (or all of them), and how many there are.
fn some<P: Borrow<PrimPath>>(all: &[P], asked: &Asked, row: impl Fn(&PrimPath) -> Json) -> Json {
    let (at, end) = if all.len() <= SMALL {
        (0, all.len())
    } else {
        let at = asked.at.min(all.len());
        (at, at.saturating_add(asked.count).min(all.len()))
    };
    let rows: Vec<Json> = all[at..end].iter().map(|p| row(p.borrow())).collect();
    // (`json!` would copy the rows.)
    let mut out = json!({ "length": all.len(), "at": at });
    out["rows"] = rows.into();
    out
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
    names: Option<Names>,
    /// They have other names since `names` was right.
    renamed: Vec<PrimPath>,
}

impl List {
    fn new(stage: &Stage, of: Of) -> Self {
        Self {
            all: of.members(stage),
            of,
            changed: Vec::new(),
            names: None,
            renamed: Vec::new(),
        }
    }

    fn catch_up(&mut self, stage: &Stage) {
        let mut changed = std::mem::take(&mut self.changed);
        changed.sort_unstable();
        changed.dedup();
        if changed.len() > FEW || !self.put_right(stage, &changed) {
            self.all = self.of.members(stage);
        }
        let renamed = std::mem::take(&mut self.renamed);
        if let Some(names) = &mut self.names {
            for path in changed.iter().chain(&renamed) {
                names.read(stage, path);
            }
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
        let names = self.names.get_or_insert_with(|| {
            let mut names = Names::default();
            self.all.iter().for_each(|path| names.read(stage, path));
            names
        });
        match names.with.get(name)?.as_slice() {
            [] => None,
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

/// The names of a list's members.
#[derive(Default)]
struct Names {
    of: FxHashMap<PrimPath, String>,
    with: FxHashMap<String, Vec<PrimPath>>,
}

impl Names {
    /// The name `path` has now, if it is there.
    fn read(&mut self, stage: &Stage, path: &PrimPath) {
        let name = stage.prim(path).map(|v| query::display_name(&v));
        if self.of.get(path) == name.as_ref() {
            return;
        }
        let was = match &name {
            Some(name) => self.of.insert(path.clone(), name.clone()),
            None => self.of.remove(path),
        };
        if let Some(with) = was.and_then(|was| self.with.get_mut(&was)) {
            with.retain(|p| p != path);
        }
        if let Some(name) = name {
            self.with.entry(name).or_default().push(path.clone());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
