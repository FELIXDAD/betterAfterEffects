//! Pasting artwork another program drew: layers, and the pictures some of them show. A large
//! drawing comes in several commands of one undo group, a few milliseconds each: its layers
//! without most of what is in them, hidden, then the rest, then they are shown.

use std::collections::HashSet;
use std::path::Path;

use bae_model::{
    AssetFile, AttrSpec, Command, CommandError, Place, PrimPath, PrimTree, PrimType, Time,
    Transaction, Value, artwork,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::import::{ImportFile, ImportItems, ImportParams};
use crate::layer::{CopiedLayer, LayersOutput, PasteLayers, PasteLayersParams};
use crate::util::{child, create, fail, insert, set};

pub struct PasteArtwork;

#[derive(Deserialize, JsonSchema)]
pub struct PasteArtworkParams {
    /// Comp to paste into.
    pub comp: PrimPath,
    /// The layers, top first, as for `layer.paste`.
    pub layers: Vec<CopiedLayer>,
    /// Paste directly above this layer; default the top of the comp.
    #[serde(default)]
    pub above: Option<PrimPath>,
    /// Without `above`: paste directly below this layer.
    #[serde(default)]
    pub below: Option<PrimPath>,
    /// The pictures the layers show, as for `item.import`.
    #[serde(default)]
    pub pictures: Vec<ImportFile>,
    /// Which layer shows which picture: pairs of places in `layers` and `pictures`.
    #[serde(default)]
    pub shown: Vec<[usize; 2]>,
}

impl Command for PasteArtwork {
    type Params = PasteArtworkParams;
    type Output = LayersOutput;
    const ID: &'static str = "layer.paste_artwork";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Paste";
    const DESCRIPTION: &'static str = "Paste layers made of another program's artwork (Illustrator's), with the pictures they show: imports the pictures as footage items, sets them as the layers' sources and pastes the layers. One undo step.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        mut p: Self::Params,
    ) -> Result<LayersOutput, CommandError> {
        if !p.pictures.is_empty() {
            let import = ImportParams {
                files: std::mem::take(&mut p.pictures),
                folder_label: None,
                parent: None,
                comp: None,
                precompose: false,
                create_comp: false,
                footage_markers: None,
            };
            let items = ImportItems.run(tx, import)?.items;
            for [layer, picture] in p.shown {
                let (Some(layer), Some(item)) = (p.layers.get_mut(layer), items.get(picture))
                else {
                    return Err(fail("no such layer or picture"));
                };
                let source = AttrSpec {
                    value: Some(Value::PrimRef(item.clone())),
                    ..AttrSpec::default()
                };
                layer.tree.spec.attrs.insert("source".into(), source);
            }
        }
        let folder = crate::query::layers_folder(&p.comp);
        let below = p.below.filter(|_| p.above.is_none());
        let paste = PasteLayersParams {
            comp: p.comp,
            layers: p.layers,
            above: p.above,
            time: None,
        };
        let pasted = PasteLayers.run(tx, paste)?;
        if let Some(below) = below {
            let new: HashSet<&PrimPath> = pasted.paths.iter().collect();
            let mut order = tx.stage().children(&folder);
            order.retain(|l| !new.contains(l));
            if let Some(at) = order.iter().position(|l| *l == below) {
                order.splice(at + 1..at + 1, pasted.paths.iter().cloned());
                crate::layer::apply_order(tx, &folder, &order)?;
            }
        }
        Ok(pasted)
    }
}

/// Adds to the contents of layers that [`PasteArtwork`] made.
pub struct AddArtwork;

#[derive(Deserialize, JsonSchema)]
pub struct AddArtworkParams {
    #[serde(default)]
    pub parts: Vec<ArtworkPart>,
    /// Layers that are whole now: they are shown.
    #[serde(default)]
    pub show: Vec<PrimPath>,
}

/// Prims that go to the end of what is in a folder.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct ArtworkPart {
    pub into: PrimPath,
    pub prims: Vec<PrimTree>,
}

impl Command for AddArtwork {
    type Params = AddArtworkParams;
    type Output = ();
    const ID: &'static str = "layer.add_artwork";
    const TITLE: &'static str = "Paste";
    const DESCRIPTION: &'static str = "Add shape contents to layers made by layer.paste_artwork, and show those that are whole: how a large drawing is pasted without stopping playback. Used with its undo_group.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for part in p.parts {
            for tree in part.prims {
                let path = part
                    .into
                    .child(&tree.name)
                    .map_err(|e| fail(e.to_string()))?;
                insert(tx, &path, tree, None, Place::Last)?;
            }
        }
        for layer in p.show {
            tx.stage().require_prim(&layer)?;
            tx.clear_attr(&layer, "enabled")?;
        }
        Ok(())
    }
}

/// Makes the prim that layers follow, before they are there.
pub struct LinkArtwork;

#[derive(Deserialize, JsonSchema)]
pub struct LinkArtworkParams {
    /// The new prim, in `/artwork_links`.
    pub link: PrimPath,
    /// How the artwork is put into the comp, as BAE reads it again.
    pub how: String,
}

impl Command for LinkArtwork {
    type Params = LinkArtworkParams;
    type Output = ();
    const ID: &'static str = "layer.link_artwork";
    const TITLE: &'static str = "Paste";
    const DESCRIPTION: &'static str = "Make the link that pasted Illustrator layers follow their file by. Run by BAE as the first step of a paste.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let folder = PrimPath::new(artwork::LINKS).map_err(|e| fail(e.to_string()))?;
        if p.link.parent().as_ref() != Some(&folder) {
            return Err(fail(format!("{} is not in {folder}", p.link)));
        }
        // (No folder of the project's: nobody is to see it.)
        if !tx.stage().has_prim(&folder) {
            create(tx, &folder, PrimType::new(artwork::LINKS_TYPE), None)?;
        }
        create(tx, &p.link, PrimType::new(artwork::LINK_TYPE), None)?;
        set(tx, &p.link, artwork::HOW, Value::String(p.how))
    }
}

/// Says which file layers follow, or how they do from now on.
pub struct ConnectArtwork;

#[derive(Deserialize, JsonSchema)]
pub struct ConnectArtworkParams {
    pub link: PrimPath,
    /// The .ai file.
    #[serde(default)]
    pub file: Option<String>,
    /// What of it is in the comp, as BAE reads it again: from now on they follow.
    #[serde(default)]
    pub how: Option<String>,
}

impl Command for ConnectArtwork {
    type Params = ConnectArtworkParams;
    type Output = ();
    const ID: &'static str = "layer.connect_artwork";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Connect to Illustrator File";
    const DESCRIPTION: &'static str = "Say which Illustrator file layers pasted from it follow: when that is saved, they are updated.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        tx.stage().require_prim(&p.link)?;
        if let Some(file) = p.file {
            let file = AssetFile::from_path(Path::new(&file), None, false);
            let file = file.map_err(|e| fail(e.to_string()))?;
            tx.ensure_spec(&p.link)?;
            for op in file.to_ops(&p.link) {
                tx.apply(op)?;
            }
            tx.clear_attr(&p.link, artwork::BEGUN)?;
        }
        if let Some(how) = p.how {
            set(tx, &p.link, artwork::HOW, Value::String(how))?;
            set(tx, &p.link, artwork::BEGUN, Value::Bool(true))?;
        }
        Ok(())
    }
}

/// Layers stop following their file: they are layers like any other.
pub struct UnlinkArtwork;

#[derive(Deserialize, JsonSchema)]
pub struct UnlinkArtworkParams {
    pub layers: Vec<PrimPath>,
}

impl Command for UnlinkArtwork {
    type Params = UnlinkArtworkParams;
    type Output = ();
    const ID: &'static str = "layer.unlink_artwork";
    const TITLE: &'static str = "Disconnect from Illustrator";
    const DESCRIPTION: &'static str = "Stop updating layers from the Illustrator file they were pasted from. They stay as they are.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        tx.allow_locked(|tx| {
            let mut links: Vec<PrimPath> = Vec::new();
            for layer in &p.layers {
                let view = tx.stage().require_prim(layer)?;
                let link = view.value(artwork::LINK).and_then(|v| v.as_prim_ref());
                links.extend(link.cloned());
                tx.clear_attr(layer, artwork::LINK)?;
                tx.clear_attr(layer, artwork::OBJECT)?;
            }
            // What nothing follows any more goes.
            for link in links {
                let follows = |l: &PrimPath| {
                    let view = tx.stage().prim(l);
                    view.is_some_and(|v| {
                        v.value(artwork::LINK).and_then(|v| v.as_prim_ref()) == Some(&link)
                    })
                };
                let there = tx.stage().prim(&link).is_some();
                if there && !tx.stage().prims_of(&PrimType::LAYER).iter().any(follows) {
                    crate::layer::delete_prims(tx, &[link], Time::ZERO)?;
                }
            }
            Ok(())
        })
    }
}

/// Has layers made of artwork follow the file it is from, which was saved: some values, what is
/// in them, the layers that are gone. What was changed on them in BAE is not in the params.
pub struct FollowArtwork;

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct FollowArtworkParams {
    pub set: Vec<ArtworkValue>,
    pub insert: Vec<ArtworkPrim>,
    /// Prims within layers that go.
    pub remove: Vec<PrimPath>,
    /// Layers that go. Children keep their place.
    pub layers: Vec<PrimPath>,
    /// Comps and footage items that go when no layer shows them any more.
    pub items: Vec<PrimPath>,
    pub order: Vec<ArtworkOrder>,
}

/// A value of a prim; `None` takes it away.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct ArtworkValue {
    pub path: PrimPath,
    pub attr: String,
    pub value: Option<Value>,
}

/// A prim for a folder within a layer.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct ArtworkPrim {
    pub into: PrimPath,
    pub tree: PrimTree,
    /// The name of the one it is right below; none: it is the first.
    pub below: Option<String>,
}

/// Children of a prim in their new order: they change places with each other.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct ArtworkOrder {
    pub of: PrimPath,
    pub children: Vec<PrimPath>,
}

impl Command for FollowArtwork {
    type Params = FollowArtworkParams;
    type Output = ();
    const ID: &'static str = "layer.follow_artwork";
    const TITLE: &'static str = "Update from Illustrator";
    const DESCRIPTION: &'static str = "Update layers made of an Illustrator file's artwork after the file was saved: set values, add and remove shape contents, delete layers whose object is gone, reorder. BAE works out what changed and leaves out whatever the user changed.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        // (A layer can be locked in Illustrator, too, and nobody moves it by hand here.)
        tx.allow_locked(|tx| {
            for v in p.set {
                if tx.stage().prim(&v.path).is_none() {
                    continue;
                }
                match v.value {
                    Some(value) => set(tx, &v.path, &v.attr, value)?,
                    None => tx.clear_attr(&v.path, &v.attr)?,
                }
            }
            for path in p.remove {
                if tx.stage().prim(&path).is_some() {
                    crate::layer::delete_prims(tx, &[path], Time::ZERO)?;
                }
            }
            for new in p.insert {
                if tx.stage().prim(&new.into).is_none() {
                    continue;
                }
                let path = child(&new.into, &new.tree.name)?;
                let above = new.below.map(|n| child(&new.into, &n)).transpose()?;
                let own = tx.stage().sublayer(tx.target());
                let own = own.and_then(|s| s.child_index(above.as_ref()?));
                let (index, place) = match &above {
                    Some(above) => (own.map(|i| i + 1), Place::Below(above)),
                    None => (Some(0), Place::At(0)),
                };
                insert(tx, &path, new.tree, index, place)?;
            }
            let layers: Vec<PrimPath> = (p.layers.into_iter())
                .filter(|l| tx.stage().prim(l).is_some())
                .collect();
            if !layers.is_empty() {
                let comps = crate::essential::comps_around(tx.stage(), &layers);
                crate::layer::delete_prims(tx, &layers, Time::ZERO)?;
                crate::essential::forget_deleted(tx, &comps)?;
            }
            for item in p.items {
                let one = std::slice::from_ref(&item);
                let there = tx.stage().prim(&item).is_some();
                if there && crate::layer::layers_showing(tx.stage(), one).is_empty() {
                    let paths = vec![item];
                    crate::layer::DeleteItems.run(tx, crate::layer::DeleteItemsParams { paths })?;
                }
            }
            for ArtworkOrder { of, children } in p.order {
                // The places they have now, whatever is between them.
                let mut next = children.iter();
                let now = tx.stage().children(&of);
                let there: HashSet<&PrimPath> = now.iter().collect();
                let ordered: HashSet<&PrimPath> = children.iter().collect();
                let order = now.iter().map(|c| match ordered.contains(c) {
                    true => next.by_ref().find(|c| there.contains(c)).unwrap_or(c),
                    false => c,
                });
                let order: Vec<PrimPath> = order.cloned().collect();
                if order != now {
                    crate::layer::apply_order(tx, &of, &order)?;
                }
            }
            Ok(())
        })
    }
}

/// What goes to the end of a folder in a tree: its path from the root, and the prims.
pub type Part = (Vec<String>, Vec<PrimTree>);

/// Leaves about `most` prims in `tree`. The rest is to be added to it in this order, in parts
/// of about as many.
pub fn split_tree(tree: &mut PrimTree, most: usize) -> Vec<Part> {
    fn size(tree: &PrimTree) -> usize {
        1 + tree.children.iter().map(size).sum::<usize>()
    }
    // One after the other: what is small enough whole, else a prim and then what is in it.
    fn list(
        children: Vec<PrimTree>,
        at: &mut Vec<String>,
        most: usize,
        out: &mut Vec<(Vec<String>, PrimTree)>,
    ) {
        for mut child in children {
            if size(&child) <= most {
                out.push((at.clone(), child));
                continue;
            }
            let inside = std::mem::take(&mut child.children);
            let name = child.name.clone();
            out.push((at.clone(), child));
            at.push(name);
            list(inside, at, most, out);
            at.pop();
        }
    }
    if size(tree) <= most {
        return Vec::new();
    }
    let mut all = Vec::new();
    list(
        std::mem::take(&mut tree.children),
        &mut Vec::new(),
        most,
        &mut all,
    );
    let mut all = all.into_iter().peekable();
    let mut room = most.saturating_sub(1);
    while let Some((at, prim)) = all.next_if(|(_, prim)| size(prim) <= room) {
        room -= size(&prim);
        let mut folder = &mut *tree;
        for name in &at {
            let inside = folder.children.iter_mut().find(|c| c.name == *name);
            folder = inside.expect("a folder comes before what is in it");
        }
        folder.children.push(prim);
    }
    let mut parts: Vec<Part> = Vec::new();
    let mut room = 0;
    for (at, prim) in all {
        let more = size(&prim);
        match parts.last_mut() {
            Some((to, prims)) if *to == at && more <= room => prims.push(prim),
            _ => {
                room = most;
                parts.push((at, vec![prim]));
            }
        }
        room = room.saturating_sub(more);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str, children: Vec<PrimTree>) -> PrimTree {
        PrimTree {
            name: name.into(),
            spec: bae_model::PrimSpec::default(),
            children,
        }
    }

    /// Adding the parts in their order gives the tree it was.
    #[test]
    fn a_tree_is_put_together_again() {
        let small = |n: usize, of: &str| {
            let one = |i| tree(&format!("{of}{i}"), vec![tree("path", vec![])]);
            (0..n).map(one).collect::<Vec<_>>()
        };
        let whole = tree(
            "layer",
            vec![
                tree("masks", small(2, "m")),
                tree(
                    "contents",
                    [
                        small(7, "a"),
                        vec![tree("big", small(20, "b"))],
                        small(3, "c"),
                    ]
                    .concat(),
                ),
                tree("effects", vec![]),
            ],
        );
        for most in [1, 2, 3, 5, 10, 30, 100] {
            let mut again = whole.clone();
            let parts = split_tree(&mut again, most);
            assert_eq!(parts.is_empty(), most == 100, "{most}");
            for (at, prims) in parts {
                let mut folder = &mut again;
                for name in &at {
                    folder = (folder.children.iter_mut().find(|c| c.name == *name)).unwrap();
                }
                folder.children.extend(prims);
            }
            assert_eq!(again, whole, "{most}");
        }
    }
}
