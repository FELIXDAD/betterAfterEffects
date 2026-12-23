//! Pasting artwork another program drew: layers, and the pictures some of them show. A large
//! drawing comes in several commands of one undo group, a few milliseconds each: its layers
//! without most of what is in them, hidden, then the rest, then they are shown.

use bae_model::{AttrSpec, Command, CommandError, Place, PrimPath, PrimTree, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::import::{ImportFile, ImportItems, ImportParams};
use crate::layer::{CopiedLayer, LayersOutput, PasteLayers, PasteLayersParams};
use crate::util::{fail, insert};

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
        let paste = PasteLayersParams {
            comp: p.comp,
            layers: p.layers,
            above: p.above,
            time: None,
        };
        PasteLayers.run(tx, paste)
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
