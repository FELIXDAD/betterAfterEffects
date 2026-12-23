//! `essential.replace_media`: another picture in one pre-comp layer (AE's
//! drop of a Project item on a media Essential Property, or
//! `setAlternateSource`). AE 26.2.1 never shows the item itself: it makes a
//! comp of the replaced media's size, length and frame rate in the folder
//! "Media Replacement Comps", with the item scaled to cover it, so the
//! picture keeps its place. Media is footage and comps, never solids.

use std::collections::{HashMap, HashSet};

use bae_model::essential::{self, MEDIA};
use bae_model::{
    Command, CommandError, FrameRate, LayerKind, PrimPath, PrimType, Stage, Time, Transaction,
    Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::comp::{CompOutput, CreateComp};
use crate::comp_from_items::{Item, item};
use crate::layer::{CreateLayer, CreateLayerParams};
use crate::query;
use crate::util::{child, create, ensure_unlocked, fail, set};

/// The folder's name; also in the UI language ([`crate::names`]).
const FOLDER: &str = "Media Replacement Comps";
const FOLDER_ZH: &str = "媒体替换合成";
const FOLDER_PATH: &str = "/Media_Replacement_Comps";

/// Whether `layer`'s `source` can be published as media: a footage or
/// pre-comp layer with a picture.
pub(crate) fn is_media(stage: &Stage, layer: &PrimPath) -> bool {
    let kind = query::layer_kind(stage, layer);
    matches!(kind.as_deref(), Some("footage" | "pre_comp"))
        && own_media(stage, layer).is_some_and(|m| has_picture(&m))
}

fn has_picture(item: &Item) -> bool {
    matches!(item.kind, LayerKind::Footage | LayerKind::PreComp) && item.size.iter().all(|v| *v > 1)
}

fn own_media(stage: &Stage, layer: &PrimPath) -> Option<Item> {
    let view = stage.prim(layer)?;
    item(stage, view.value(MEDIA)?.as_prim_ref()?).ok()
}

/// The Project items `layer` can show for the published media: everything
/// with a picture (no solids, as in AE) that is not, and does not hold, the
/// comp `layer` is in or the one it shows.
pub fn choices(stage: &Stage, layer: &PrimPath) -> Vec<PrimPath> {
    // Every comp that holds one of the two, in one walk over the project.
    let mut parents: HashMap<PrimPath, Vec<PrimPath>> = HashMap::new();
    for comp in query::comps(stage) {
        for child in query::child_comps(stage, &comp) {
            parents.entry(child).or_default().push(comp.clone());
        }
    }
    let mut holding: HashSet<PrimPath> = HashSet::new();
    let mut todo = around(stage, layer);
    while let Some(comp) = todo.pop() {
        if holding.insert(comp.clone()) {
            todo.extend(parents.get(&comp).into_iter().flatten().cloned());
        }
    }
    crate::cleanup::items(stage)
        .into_iter()
        .filter(|i| !holding.contains(i) && item(stage, i).is_ok_and(|i| has_picture(&i)))
        .collect()
}

/// Whether `layer` can show `media` for the published media.
pub fn accepts(stage: &Stage, layer: &PrimPath, media: &PrimPath) -> bool {
    check(stage, layer, media).is_ok()
}

/// The comp `layer` is in and the one it shows.
fn around(stage: &Stage, layer: &PrimPath) -> Vec<PrimPath> {
    let outer = query::owning_comp(stage, layer);
    let inner = essential::layer_comp(stage, layer);
    outer.into_iter().chain(inner).collect()
}

/// `media` as `layer` can show it, or why it cannot.
fn check(stage: &Stage, layer: &PrimPath, media: &PrimPath) -> Result<Item, CommandError> {
    let new = item(stage, media)?;
    if !has_picture(&new) {
        return Err(fail(format!(
            "{media} is not a comp or footage with a picture"
        )));
    }
    if new.kind == LayerKind::PreComp
        && around(stage, layer)
            .iter()
            .any(|comp| query::would_nest_recursively(stage, comp, media))
    {
        return Err(fail("a composition cannot contain itself"));
    }
    Ok(new)
}

/// The item a replacement comp shows, or `media` itself when it is none.
pub fn shown_item(stage: &Stage, media: &PrimPath) -> PrimPath {
    let generated = media
        .parent()
        .is_some_and(|f| is_folder(stage, &f) && query::comp_info(stage, media).is_some());
    let layers = if generated {
        query::comp_layers(stage, media)
    } else {
        Vec::new()
    };
    match layers.as_slice() {
        [only] => stage
            .prim(only)
            .and_then(|v| v.value(MEDIA)?.as_prim_ref().cloned())
            .unwrap_or_else(|| media.clone()),
        _ => media.clone(),
    }
}

fn is_folder(stage: &Stage, path: &PrimPath) -> bool {
    stage.prim(path).is_some_and(|v| v.is_a(&PrimType::FOLDER))
        && [FOLDER, FOLDER_ZH].contains(&query::display_name_of(stage, path).as_str())
}

pub struct ReplaceMedia;

#[derive(Deserialize, JsonSchema)]
pub struct ReplaceMediaParams {
    /// The pre-comp layer.
    pub layer: PrimPath,
    /// Its Essential Property (`essential:<entry>`) for a layer's media.
    pub attr: String,
    /// The comp or footage to show there.
    pub item: PrimPath,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReplaceMediaOutput {
    /// The comp the layer shows there now: of the replaced media's size,
    /// with `item` covering it.
    pub comp: PrimPath,
}

impl Command for ReplaceMedia {
    type Params = ReplaceMediaParams;
    type Output = ReplaceMediaOutput;
    const ID: &'static str = "essential.replace_media";
    const TITLE: &'static str = "Replace Media";
    const DESCRIPTION: &'static str = "Show another Project item in one pre-comp layer for media its comp publishes (an Essential Property of a layer's `source`): as in AE, a comp of the media's size, length and frame rate with the item covering it goes into the folder Media Replacement Comps. Other layers showing the comp keep theirs; attr.clear brings the comp's own media back.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<ReplaceMediaOutput, CommandError> {
        let stage = tx.stage();
        stage.require_prim(&p.layer)?;
        ensure_unlocked(stage, [&p.layer])?;
        let property = essential::media_property(stage, &p.layer, &p.attr)
            .ok_or_else(|| fail(format!("{} of {} is not media", p.attr, p.layer)))?;
        let slot = own_media(stage, &property.target)
            .ok_or_else(|| fail(format!("{} has no media", property.target)))?;
        let new = check(stage, &p.layer, &p.item)?;
        let comp = match existing(stage, &slot, &property.name, &p.item) {
            Some(comp) => comp,
            None => {
                // A still has no length: as long as its comp.
                let inner = essential::layer_comp(stage, &p.layer);
                let inner = inner.and_then(|c| query::comp_info(stage, &c));
                let length = slot.duration.or(inner.as_ref().map(|i| i.duration));
                let fps = slot.fps.or(inner.map(|i| i.frame_rate.as_f64()));
                let time = (length, fps);
                fitted(tx, &slot, time, &property.name, &p.item, &new)?
            }
        };
        set(tx, &p.layer, &p.attr, Value::PrimRef(comp.clone()))?;
        Ok(ReplaceMediaOutput { comp })
    }
}

fn comp_name(property: &str, new: &str) -> String {
    format!("{property}_{new}")
}

/// A replacement comp this command made before for the same media: the same
/// item again adds none.
fn existing(stage: &Stage, slot: &Item, property: &str, media: &PrimPath) -> Option<PrimPath> {
    let name = comp_name(property, &query::display_name_of(stage, media));
    query::comps(stage).into_iter().find(|c| {
        query::comp_info(stage, c)
            .is_some_and(|i| i.name == name && [i.width, i.height] == slot.size)
            && shown_item(stage, c) == *media
    })
}

/// A comp of `slot`'s size with `media` centered in it, scaled to cover it.
fn fitted(
    tx: &mut Transaction<'_>,
    slot: &Item,
    (duration, fps): (Option<Time>, Option<f64>),
    property: &str,
    media: &PrimPath,
    new: &Item,
) -> Result<PrimPath, CommandError> {
    let stage = tx.stage();
    let folder = stage
        .children(&PrimPath::root())
        .into_iter()
        .find(|p| is_folder(stage, p));
    let folder = match folder {
        Some(folder) => folder,
        None => {
            let name = query::unique_child_name(stage, &PrimPath::root(), &FOLDER_PATH[1..]);
            let path = child(&PrimPath::root(), &name)?;
            create(tx, &path, PrimType::FOLDER, None)?;
            let name = crate::names::localized(FOLDER);
            set(tx, &path, "name", Value::String(name.into()))?;
            path
        }
    };
    let params = serde_json::from_value(json!({
        "name": comp_name(property, &new.name),
        "parent": folder,
        "width": slot.size[0],
        "height": slot.size[1],
        "pixel_aspect": new.pixel_aspect,
        "fps": FrameRate::from_fps(fps.unwrap_or(30.0)).as_f64(),
        "duration": duration.unwrap_or(Time::from_seconds(10.0)),
    }))
    .map_err(|e| fail(e.to_string()))?;
    let CompOutput { path: comp, .. } = CreateComp.run(tx, params)?;
    let params = CreateLayerParams::with_source(&comp, new.kind, media, Time::ZERO);
    let layer = CreateLayer.run(tx, params)?.path;
    let by = |i: usize| f64::from(slot.size[i]) / f64::from(new.size[i]);
    let cover = by(0).max(by(1)) * 100.0;
    set(
        tx,
        &layer,
        "transform:scale",
        Value::Vec3([cover, cover, 100.0]),
    )?;
    Ok(comp)
}
