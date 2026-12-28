//! What the menu of the Layers panel does with layers and all that is in them: each object gets a
//! layer of its own, layers become one, what is chosen goes into a new one.

use serde::Deserialize;

use super::art::{add_layer, copies, delete};
use super::order::{home, in_order, relocate};
use super::*;
use crate::query;

fn is_layer(stage: &Stage, path: &PrimPath) -> bool {
    let view = stage.prim(path);
    view.is_some_and(|v| v.is_a(&PrimType::ART_LAYER))
}

/// A new layer in `within` at `index`; `named`: how it is called, with `{n}` for its number.
fn new_layer(
    tx: &mut Transaction<'_>,
    within: &PrimPath,
    index: usize,
    named: Option<&str>,
) -> Result<PrimPath, CommandError> {
    let taken = |name: &str| {
        let siblings = tx.stage().children(within).into_iter();
        siblings
            .filter_map(|l| {
                tx.stage()
                    .prim(&l)?
                    .value("name")?
                    .as_str()
                    .map(str::to_owned)
            })
            .any(|known| known == name)
    };
    let name = named.filter(|named| !named.trim().is_empty()).map(|named| {
        let mut names = (1..).map(|n: usize| named.replace("{n}", &n.to_string()));
        match named.contains("{n}") {
            true => names.find(|name| !taken(name)).unwrap_or_default(),
            false => named.to_owned(),
        }
    });
    let path = add_layer(tx, within, name, None)?;
    match index {
        0 => Ok(path),
        _ => relocate(tx, &path, within, index),
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LayersOutput {
    /// Topmost first.
    pub layers: Vec<PrimPath>,
}

pub struct ReleaseToLayers;

#[derive(Deserialize, JsonSchema)]
pub struct ReleaseToLayersParams {
    /// A layer, or a group, blend, repeat or envelope in one, which is gone then.
    pub within: PrimPath,
    /// Each new layer has copies of all that is below its own object, too.
    #[serde(default)]
    pub build: bool,
    /// What the new layers are called, with `{n}` for a number (default "Layer {n}").
    #[serde(default)]
    pub named: Option<String>,
}

impl Command for ReleaseToLayers {
    type Params = ReleaseToLayersParams;
    type Output = LayersOutput;
    const ID: &'static str = "art.release_to_layers";
    const TITLE: &'static str = "Release to Layers";
    const DESCRIPTION: &'static str = "Give each object in a layer or group of a drawing a layer of its own, all in the place of what they were in, and in the same order; of a blend each step. Or have each layer hold all up to its object, for a picture that is built up. What was done to a group as a whole is gone with it. Returns the new layers.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        require_art(tx.stage(), &p.within)?;
        let layer = is_layer(tx.stage(), &p.within);
        if !layer {
            let view = tx.stage().require_prim(&p.within)?;
            if !view.is_a(&PrimType::ART_GROUP) || query::is_only_shown(&view) {
                return Err(fail(format!("{} is neither a layer nor a group", p.within)));
            }
            super::repeat::expand_made(tx, &p.within)?;
        }
        // (Topmost first; sublayers stay what they are.)
        let mut objects = query::artwork(tx.stage(), &p.within);
        objects.retain(|o| !is_layer(tx.stage(), o));
        if objects.is_empty() {
            return Err(fail(format!("there is no object in {}", p.within)));
        }
        let (into, index) = match layer {
            true => (p.within.clone(), 0),
            // Where the group is; in what it is in there can be groups, too.
            false => {
                let mut at = home(tx.stage(), &p.within);
                while !is_layer(tx.stage(), &at.0) {
                    let up = at.0.parent().ok_or(ModelError::RootNotEditable)?;
                    if tx.stage().prim(&at.0).is_none() || query::is_apart(tx.stage(), &at.0) {
                        return Err(fail("there are no layers in a symbol or a pattern"));
                    }
                    at = (up, at.0);
                }
                let all = tx.stage().children(&at.0);
                let own = all.iter().position(|c| *c == at.1).unwrap_or(0);
                (at.0, own)
            }
        };
        let named = p.named.as_deref();
        let count = objects.len();
        let mut layers = Vec::with_capacity(count);
        // (They are counted from the lowest.)
        for _ in 0..count {
            layers.push(new_layer(tx, &into, index, named)?);
        }
        layers.reverse();
        for (i, object) in objects.iter().enumerate() {
            if p.build {
                // What is below it, in the same order, goes into the layers above.
                for layer in &layers[..i] {
                    let copy = copies(tx, std::slice::from_ref(object), Vec::new())?;
                    let last = tx.stage().children(layer).len();
                    relocate(tx, &copy[0], layer, last)?;
                }
            }
            // (Its own object is on top: those of the layers above came first.)
            relocate(tx, object, &layers[i], 0)?;
        }
        if !layer {
            delete(tx, &p.within)?;
        }
        Ok(LayersOutput { layers })
    }
}

pub struct MergeLayers;

#[derive(Deserialize, JsonSchema)]
pub struct MergeLayersParams {
    /// Layers of a drawing.
    pub layers: Vec<PrimPath>,
    /// Which of them stays (default the topmost).
    #[serde(default)]
    pub into: Option<PrimPath>,
}

impl Command for MergeLayers {
    type Params = MergeLayersParams;
    type Output = LayersOutput;
    const ID: &'static str = "art.merge_layers";
    const TITLE: &'static str = "Merge Layers";
    const DESCRIPTION: &'static str = "Put all that is in some layers of a drawing into one of them, in the order in which it is seen; the others are gone. What was hidden or locked with its layer is so itself then. Returns the layer that is left.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        let layers = in_order(tx.stage(), outermost(&p.layers));
        if let Some(other) = layers.iter().find(|l| !is_layer(tx.stage(), l)) {
            return Err(fail(format!("{other} is not a layer")));
        }
        let into = p.into.or(layers.first().cloned());
        let Some(into) = into.filter(|into| layers.contains(into)) else {
            return Err(fail("one of the layers is what the others go into"));
        };
        require_art(tx.stage(), &into)?;
        let at = layers.iter().position(|l| *l == into).unwrap_or(0);
        let on = |stage: &Stage, layer: &PrimPath, attr: &str| match stage.prim(layer) {
            Some(view) => view.value(attr).cloned(),
            None => None,
        };
        let mut top = 0;
        for (i, layer) in layers.iter().enumerate().filter(|(i, _)| *i != at) {
            let was: Vec<(&str, Value)> = [("visible", false), ("locked", true)]
                .into_iter()
                .map(|(attr, v)| (attr, Value::Bool(v)))
                .filter(|(attr, v)| on(tx.stage(), layer, attr).as_ref() == Some(v))
                .collect();
            if on(tx.stage(), layer, "locked") == Some(Value::Bool(true)) {
                set(tx, layer, "locked", Value::Bool(false))?;
            }
            for object in query::artwork(tx.stage(), layer) {
                // Above what is there already, or below.
                let index = match i < at {
                    true => top,
                    false => tx.stage().children(&into).len(),
                };
                top += usize::from(i < at);
                let now = relocate(tx, &object, &into, index)?;
                for (attr, value) in &was {
                    set(tx, &now, attr, value.clone())?;
                }
            }
            delete(tx, layer)?;
        }
        Ok(LayersOutput { layers: vec![into] })
    }
}

pub struct CollectInLayer;

#[derive(Deserialize, JsonSchema)]
pub struct CollectInLayerParams {
    /// Layers, or objects.
    pub objects: Vec<PrimPath>,
    /// What the new layer is called, with `{n}` for a number (default "Layer {n}").
    #[serde(default)]
    pub named: Option<String>,
}

impl Command for CollectInLayer {
    type Params = CollectInLayerParams;
    type Output = LayersOutput;
    const ID: &'static str = "art.collect_in_layer";
    const TITLE: &'static str = "Collect in New Layer";
    const DESCRIPTION: &'static str = "Put layers or objects of a drawing into a new layer where the topmost of them was, in their order. Returns the layer.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        let objects = in_order(tx.stage(), outermost(&p.objects));
        objects
            .iter()
            .try_for_each(|o| require_art(tx.stage(), o))?;
        let Some(first) = objects.first() else {
            return Err(fail("there is nothing to collect"));
        };
        // In the layer that the topmost is in, or beside it if it is one.
        let mut at = home(tx.stage(), first);
        while !is_layer(tx.stage(), &at.0) && at.0.name() != crate::LAYERS {
            let up = at.0.parent().ok_or(ModelError::RootNotEditable)?;
            at = (up, at.0);
        }
        let all = tx.stage().children(&at.0);
        let index = all.iter().position(|c| *c == at.1).unwrap_or(0);
        if objects.contains(&at.0) {
            return Err(fail("a layer cannot be in itself"));
        }
        let layer = new_layer(tx, &at.0, index, p.named.as_deref())?;
        for (i, object) in objects.iter().enumerate() {
            relocate(tx, object, &layer, i)?;
        }
        Ok(LayersOutput {
            layers: vec![layer],
        })
    }
}

pub struct ReverseOrder;

#[derive(Deserialize, JsonSchema)]
pub struct ReverseOrderParams {
    /// Layers or objects that are in the same layer or group.
    pub objects: Vec<PrimPath>,
}

impl Command for ReverseOrder {
    type Params = ReverseOrderParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.reverse_order";
    const TITLE: &'static str = "Reverse Order";
    const DESCRIPTION: &'static str = "Have layers or objects of a drawing change places: the topmost is where the lowest was. Others between them stay where they are. Returns them, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut objects = in_order(tx.stage(), outermost(&p.objects));
        let parent = |o: &PrimPath| o.parent();
        let Some(within) = objects.first().and_then(parent) else {
            return Err(fail("there is nothing to turn round"));
        };
        if objects.iter().any(|o| parent(o).as_ref() != Some(&within)) {
            return Err(fail(
                "only what is in the same layer or group can change places",
            ));
        }
        objects
            .iter()
            .try_for_each(|o| require_art(tx.stage(), o))?;
        let all = tx.stage().children(&within);
        let mut places: Vec<usize> = (objects.iter())
            .filter_map(|o| all.iter().position(|c| c == o))
            .collect();
        places.sort_unstable();
        objects.reverse();
        // (From the top down: what is above a place is right already.)
        for (object, index) in objects.iter().zip(places) {
            relocate(tx, object, &within, index)?;
        }
        Ok(ArtOutput { paths: objects })
    }
}

pub struct ClipLayer;

#[derive(Deserialize, JsonSchema)]
pub struct ClipLayerParams {
    /// A layer or a group: what is topmost in it cuts the rest of it.
    pub within: PrimPath,
    /// Without it nothing in it cuts any more.
    pub clip: bool,
}

impl Command for ClipLayer {
    type Params = ClipLayerParams;
    type Output = ();
    const ID: &'static str = "art.clip_layer";
    const TITLE: &'static str = "Clip Layer";
    const DESCRIPTION: &'static str = "Have the topmost path or text in a layer or group of a drawing be the clipping path of all that is in it, without its own fill and stroke; or have nothing in it clip.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_art(tx.stage(), &p.within)?;
        let inside = query::artwork(tx.stage(), &p.within);
        let clips = |stage: &Stage, o: &PrimPath| {
            let view = stage.prim(o);
            view.is_some_and(|v| v.value("clips") == Some(&Value::Bool(true)))
        };
        for object in &inside {
            if clips(tx.stage(), object) {
                tx.clear_attr(object, "clips")?;
            }
        }
        if !p.clip {
            return Ok(());
        }
        let first = inside.first().filter(|o| {
            let view = tx.stage().prim(o);
            view.is_some_and(|v| v.is_a(&PrimType::ART_PATH) || v.is_a(&PrimType::ART_TEXT))
        });
        let Some(first) = first.filter(|_| inside.len() > 1).cloned() else {
            return Err(fail(
                "a clipping mask needs a path or text above something else",
            ));
        };
        look::clear(tx, &first)?;
        set(tx, &first, "clips", Value::Bool(true))?;
        Ok(())
    }
}
