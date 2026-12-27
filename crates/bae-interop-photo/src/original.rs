//! `photo.edit_original`: layers that show a .psd file, or layers of it, show a document of the
//! project instead, which can be painted on. The comp looks as it did.

use bae_blocks::OpenBlocks;
use bae_model::document::{CORNER, SIZE, TAKE};
use bae_model::making::{child, ensure_folder, fail, new_name, set};
use bae_model::psd::{LayerImage, LayerKey};
use bae_model::{
    Command, CommandError, Op, PrimPath, PrimTree, PrimType, Stage, Transaction, Value,
    layer_styles,
};
use bae_photo::query;
use rustc_hash::FxHashMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::{name_of, opened};
use crate::stage;

pub struct EditOriginal(pub OpenBlocks);

#[derive(Deserialize, JsonSchema)]
pub struct EditOriginalParams {
    /// The .psd or .psb file, where it is now.
    pub file: String,
    /// The footage items that are the file or one of its layers.
    pub items: Vec<PrimPath>,
    /// The number of a file that was read already, by the program itself.
    #[serde(default)]
    pub read: Option<u64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct EditOriginalOutput {
    /// The document.
    pub path: PrimPath,
    /// Layers and clips that show it now.
    pub layers: Vec<PrimPath>,
    /// Items that are as they were: the file does not say which layer they are, or they have a
    /// color space of their own.
    pub left: Vec<PrimPath>,
}

impl Command for EditOriginal {
    type Params = EditOriginalParams;
    type Output = EditOriginalOutput;
    const ID: &'static str = "photo.edit_original";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Edit Original";
    const DESCRIPTION: &'static str = "Take a Photoshop file that layers of comps show into the project as a photo document, and have them show that: what is painted there is seen in the comp at once. Opacity, blending, styles, masks and effects of the layers stay as they are. The file itself is not changed. One undo step.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<EditOriginalOutput, CommandError> {
        if p.items.is_empty() {
            return Err(fail("no item is named"));
        }
        let file = opened(p.read, &p.file, &self.0)?;
        let photo = stage::put(tx, &file.doc, &name_of(&p.file), Some(&file.of))?;
        let layers = by_number(tx.stage(), &photo, &file.of);
        let mut out = EditOriginalOutput {
            path: photo.clone(),
            layers: Vec::new(),
            left: Vec::new(),
        };
        for item in p.items {
            let view = tx.stage().require_prim(&item)?;
            let image = LayerImage::from_asset(&view);
            let own_color = view.value("color_space").and_then(Value::as_str);
            let source = match image.map(|i| i.key) {
                _ if own_color.is_some_and(|c| !c.is_empty()) => None,
                None => Some(photo.clone()),
                Some(LayerKey::Id(id)) => layers.get(&id).cloned(),
                // (A place among the layers, of a file without numbers.)
                Some(LayerKey::Index(_)) => None,
            };
            let Some(source) = source else {
                out.left.push(item);
                continue;
            };
            // As large as the layer was: what is on it counts from there.
            let part = image.filter(|i| !i.canvas).map(|_| {
                let side = |attr: &str| match view.value(attr) {
                    Some(Value::Int(v)) => *v as f64,
                    _ => 1.0,
                };
                let at = tx.stage().prim(&source);
                let at = at.and_then(|v| match v.value("position") {
                    Some(Value::Vec2(at)) => Some(*at),
                    _ => None,
                });
                (at.unwrap_or_default(), [side("width"), side("height")])
            });
            for layer in showing(tx.stage(), &item) {
                own(tx, &layer, &item)?;
                set(tx, &layer, "source", Value::PrimRef(source.clone()))?;
                if image.is_some() {
                    set(tx, &layer, TAKE, Value::Enum("content".into()))?;
                }
                if let Some((corner, size)) = part {
                    set(tx, &layer, CORNER, Value::Vec2(corner))?;
                    set(tx, &layer, SIZE, Value::Vec2(size))?;
                }
                out.layers.push(layer);
            }
        }
        Ok(out)
    }
}

/// The layers of `photo` by their numbers in the file `of`.
fn by_number(stage: &Stage, photo: &PrimPath, of: &str) -> FxHashMap<u32, PrimPath> {
    let all = query::all_layers(stage, photo).into_iter();
    all.filter_map(|layer| {
        let is = stage.prim(&layer.path)?;
        let is = is.value("psd:of")?.as_str()?;
        let number = is.strip_prefix(of)?.strip_prefix(':')?;
        Some((number.parse().ok()?, layer.path))
    })
    .collect()
}

/// The layers of comps and the clips whose source is `item`.
fn showing(stage: &Stage, item: &PrimPath) -> Vec<PrimPath> {
    let all = [PrimType::LAYER, PrimType::CLIP];
    let all = all.iter().flat_map(|t| stage.prims_of(t).to_vec());
    all.filter(|path| {
        let source = stage.prim(path);
        source.is_some_and(|v| v.value("source") == Some(&Value::PrimRef(item.clone())))
    })
    .collect()
}

/// `layer` has the styles and the masks itself that it had from `item`.
fn own(tx: &mut Transaction<'_>, layer: &PrimPath, item: &PrimPath) -> Result<(), CommandError> {
    let own_styles = child(layer, layer_styles::PRIM)?;
    if !tx.stage().has_prim(&own_styles)
        && let Some(styles) = layer_styles::effective_styles(tx.stage(), layer)
    {
        copy(tx, &styles, own_styles)?;
        set(tx, layer, layer_styles::USE_SOURCE, Value::Bool(false))?;
    }
    let view = tx.stage().require_prim(layer)?;
    let separate = view.value("psd:separate_vectors") == Some(&Value::Bool(true));
    let masks = tx.stage().children(&child(item, "masks")?);
    if separate || masks.is_empty() {
        return Ok(());
    }
    let folder = child(layer, "masks")?;
    ensure_folder(tx, &folder)?;
    for mask in masks {
        let to = child(&folder, &new_name("mask"))?;
        copy(tx, &mask, to)?;
    }
    set(tx, layer, "psd:separate_vectors", Value::Bool(true))
}

fn copy(tx: &mut Transaction<'_>, from: &PrimPath, to: PrimPath) -> Result<(), CommandError> {
    let tree = PrimTree::of(tx.stage(), from);
    tx.apply(Op::RestorePrim {
        path: to,
        tree,
        index: None,
    })?;
    Ok(())
}
