//! Edit > Duplicate, Copy and Paste on Project panel items (comps, footage, solids, folders), as
//! AE 26.2 does them (`docs/reference/ae/interaction/project-panel-keys-1224.md`).

use std::collections::HashSet;

use bae_model::{
    Command, CommandError, Place, PrimPath, PrimTree, PrimType, Stage, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::query;
use crate::util::{child, composed_tree, fail, insert, map_refs, set};

/// Whether `path` is an item of the Project panel.
pub fn is_item(stage: &Stage, path: &PrimPath) -> bool {
    stage.prim(path).is_some_and(|v| {
        v.is_a(&PrimType::FOLDER) || v.is_a(&PrimType::COMP) || v.is_a(&PrimType::ASSET)
    })
}

/// What can be copied: the items, and the sequences of the edit workspace.
fn can_be_copied(stage: &Stage, path: &PrimPath) -> bool {
    is_item(stage, path) || bae_edit::query::is_sequence(stage, path)
}

/// Every item of the project, each folder before what is in it.
pub fn items(stage: &Stage) -> Vec<PrimPath> {
    fn add(stage: &Stage, folder: &PrimPath, out: &mut Vec<PrimPath>) {
        for item in stage.children(folder) {
            if is_item(stage, &item) {
                // (The model's own two are no folders to the user: their items are at the top.)
                let own = [query::COMPS_FOLDER, query::ASSETS_FOLDER].contains(&item.as_str());
                if !own {
                    out.push(item.clone());
                }
                if is_folder(stage, &item) {
                    add(stage, &item, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    add(stage, &PrimPath::root(), &mut out);
    out
}

fn is_folder(stage: &Stage, path: &PrimPath) -> bool {
    (stage.prim(path)).is_some_and(|v| v.is_a(&PrimType::FOLDER))
}

/// `items` without those in a folder that is one of them, too: they go with it.
fn outermost(items: &[PrimPath]) -> Vec<PrimPath> {
    let with_its_folder = |i: &PrimPath| i.ancestors().any(|a| a != *i && items.contains(&a));
    let mut out: Vec<PrimPath> = Vec::new();
    for i in items {
        if !with_its_folder(i) && !out.contains(i) {
            out.push(i.clone());
        }
    }
    out
}

/// An item on the clipboard: where it was and everything it holds, composed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CopiedItem {
    pub path: PrimPath,
    pub tree: PrimTree,
}

/// The clipboard form of `items` for [`PasteItems`]; a folder has its items with it.
pub fn copy_items(stage: &Stage, items: &[PrimPath]) -> Vec<CopiedItem> {
    let copy = |path: PrimPath| CopiedItem {
        tree: composed_tree(stage, &path),
        path,
    };
    let items = outermost(items);
    (items.into_iter().filter(|i| can_be_copied(stage, i)))
        .map(copy)
        .collect()
}

/// The names of copies: the number at the end counts on, as wide as it was ("Shot 09" →
/// "Shot 10"), or is 2 ("Main" → "Main 2"), to the first name no item of the project has.
struct Names(HashSet<String>);

impl Names {
    fn of(stage: &Stage) -> Self {
        let sequences = stage.prims_of(&PrimType::SEQUENCE);
        let sequences = sequences.iter().cloned();
        let names = items(stage).into_iter().chain(sequences);
        Names(names.map(|i| query::display_name_of(stage, &i)).collect())
    }

    fn next(&mut self, name: &str) -> String {
        let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let (base, number) = name.split_at(name.len() - digits);
        let (base, mut number) = match number.parse::<u64>() {
            Ok(n) if n < u64::MAX / 2 => (base.to_owned(), n),
            _ => (format!("{name} "), 1),
        };
        let digits = if base.starts_with(name) { 1 } else { digits };
        loop {
            number += 1;
            let name = format!("{base}{number:0digits$}");
            if self.0.insert(name.clone()) {
                return name;
            }
        }
    }
}

/// Puts copies into the project. What is in a copied comp and points into that comp points into
/// the copy; other comps and footage stay what it uses, those copied with it, too (AE). Only
/// what is not in the project any more (it was cut) is the copy of it.
fn put(
    tx: &mut Transaction<'_>,
    copied: Vec<(CopiedItem, PrimPath, bool)>,
) -> Result<Vec<PrimPath>, CommandError> {
    let mut names = Names::of(tx.stage());
    let mut out = Vec::new();
    let mut moved: Vec<(PrimPath, PrimPath)> = Vec::new();
    let mut new = Vec::new();
    for (item, folder, beside) in copied {
        let name = match item
            .tree
            .spec
            .attrs
            .get("name")
            .and_then(|a| a.value.as_ref())
        {
            Some(Value::String(name)) => names.next(name),
            _ => names.next(item.path.name()),
        };
        let free = query::unique_child_name(tx.stage(), &folder, &name);
        // (Copies of this step are not in the project yet.)
        let (mut path, mut n) = (child(&folder, &free)?, 1);
        while moved.iter().any(|(_, to)| *to == path) {
            n += 1;
            let free = query::unique_child_name(tx.stage(), &folder, &format!("{free}_{n}"));
            path = child(&folder, &free)?;
        }
        moved.push((item.path.clone(), path.clone()));
        new.push((item, path, name, beside));
    }
    for (item, path, name, beside) in new {
        let mut tree = item.tree;
        let stage = tx.stage();
        let cut = |p: &PrimPath| {
            let to = moved.iter().find_map(|(from, to)| p.reparent(from, to));
            to.filter(|_| !stage.has_prim(p))
        };
        point_into_itself(&mut tree, &item.path, &path, &cut);
        let layer = stage.sublayer(tx.target()).filter(|_| beside);
        let index = layer.and_then(|s| s.child_index(&item.path)).map(|i| i + 1);
        let place = if beside {
            Place::Below(&item.path)
        } else {
            Place::Last
        };
        insert(tx, &path, tree, index, place)?;
        set(tx, &path, "name", Value::String(name))?;
        out.push(path);
    }
    Ok(out)
}

/// References in the item `tree`, copied from `from` to `to`, follow what is copied: in a folder
/// each item for itself.
fn point_into_itself(
    tree: &mut PrimTree,
    from: &PrimPath,
    to: &PrimPath,
    cut: &impl Fn(&PrimPath) -> Option<PrimPath>,
) {
    if tree.spec.prim_type.as_ref() != Some(&PrimType::FOLDER) {
        map_refs(tree, &|p| p.reparent(from, to).or_else(|| cut(p)));
        return;
    }
    for item in &mut tree.children {
        if let (Ok(from), Ok(to)) = (from.child(&item.name), to.child(&item.name)) {
            point_into_itself(item, &from, &to, cut);
        }
    }
}

/// Edit > Duplicate on project items.
pub struct DuplicateItems;

#[derive(Deserialize, JsonSchema)]
pub struct DuplicateItemsParams {
    pub items: Vec<PrimPath>,
}

#[derive(Serialize, JsonSchema)]
pub struct ItemsOutput {
    /// The copies, in the order of `items`.
    pub items: Vec<PrimPath>,
}

impl Command for DuplicateItems {
    type Params = DuplicateItemsParams;
    type Output = ItemsOutput;
    const ID: &'static str = "item.duplicate";
    const TITLE: &'static str = "Duplicate";
    const DESCRIPTION: &'static str = "Duplicate comps, footage items and folders as AE's Edit > Duplicate does in the Project panel: each copy right after its item, a folder with all that is in it, numbered like AE (Comp 1 → Comp 2, Main → Main 2, Shot 09 → Shot 10).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ItemsOutput, CommandError> {
        let stage = tx.stage();
        for item in &p.items {
            stage.require_prim(item)?;
            if !can_be_copied(stage, item) {
                return Err(fail(format!(
                    "{item} is not a comp, a sequence, a footage item or a folder"
                )));
            }
        }
        let beside = |c: CopiedItem| {
            let folder = c.path.parent().unwrap_or_else(PrimPath::root);
            (c, folder, true)
        };
        let copied = copy_items(stage, &p.items);
        let items = put(tx, copied.into_iter().map(beside).collect())?;
        Ok(ItemsOutput { items })
    }
}

/// Edit > Paste of project items.
pub struct PasteItems;

#[derive(Deserialize, JsonSchema)]
pub struct PasteItemsParams {
    /// The copied items (`copy_items`).
    pub items: Vec<CopiedItem>,
    /// The folder they go into (default: the top of the project).
    #[serde(default)]
    pub folder: Option<PrimPath>,
}

impl Command for PasteItems {
    type Params = PasteItemsParams;
    type Output = ItemsOutput;
    const ID: &'static str = "item.paste";
    const TITLE: &'static str = "Paste";
    const DESCRIPTION: &'static str = "Paste copied project items into a folder, or at the top of the project, named like Duplicate.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ItemsOutput, CommandError> {
        let folder = p.folder.unwrap_or_else(PrimPath::root);
        if !folder.is_root() && !is_folder(tx.stage(), &folder) {
            return Err(fail(format!("{folder} is not a folder")));
        }
        let into = |c: CopiedItem| (c, folder.clone(), false);
        let items = put(tx, p.items.into_iter().map(into).collect())?;
        Ok(ItemsOutput { items })
    }
}
