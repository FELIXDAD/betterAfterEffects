//! Layer > Scene Edit Detection… applies what the analysis found
//! (`layer.apply_scene_edits`, AE's undo name "Apply Detections"), one undo
//! step: at each detected cut a layer marker, and/or the layer split there,
//! each piece optionally pre-composed into a "Scene Edit Detection" folder.

use bae_model::ColdSort as _;
use bae_model::{Command, CommandError, PrimPath, Time, Transaction};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::comp::{CreateFolder, CreateFolderParams, MoveItems, MoveItemsParams};
use crate::layer::{LayersOutput, SplitLayers, SplitLayersParams};
use crate::markers::{AddMarker, AddMarkerParams};
use crate::precompose::{Precompose, PrecomposeMode, PrecomposeParams};
use crate::query;
use crate::util::{ensure_unlocked, fail};

pub struct ApplySceneEdits;

#[derive(Deserialize, JsonSchema)]
pub struct ApplySceneEditsParams {
    /// The analysed footage layer.
    pub layer: PrimPath,
    /// Comp times (flicks) where a new shot starts.
    pub times: Vec<Time>,
    /// A layer marker at each cut (AE: Create Layer Markers).
    #[serde(default)]
    pub markers: bool,
    /// Split the layer at each cut (AE: Split Layer at Scene Edit).
    #[serde(default)]
    pub split: bool,
    /// With `split`: each piece pre-composed (AE: Create Precomps).
    #[serde(default)]
    pub precomps: bool,
    /// The project folder the pre-comps go into (default "Scene Edit Detection").
    #[serde(default)]
    pub folder_name: Option<String>,
}

impl Command for ApplySceneEdits {
    type Params = ApplySceneEditsParams;
    type Output = LayersOutput;
    const ID: &'static str = "layer.apply_scene_edits";
    const TITLE: &'static str = "Apply Detections";
    const DESCRIPTION: &'static str = "AE Layer > Scene Edit Detection: at each detected cut (comp times) a layer marker and/or a split of the layer; with `precomps` each piece is pre-composed into a 'Scene Edit Detection' folder. Returns the pieces (pre-comp layers with `precomps`), first shot first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        let layer = p.layer;
        if query::layer_kind(tx.stage(), &layer).is_none() {
            return Err(fail(format!("{layer} is not a layer")));
        }
        ensure_unlocked(tx.stage(), [&layer])?;
        let timing = query::layer_timing(tx.stage(), &layer);
        let (a, b) = (
            timing.in_point.min(timing.out_point),
            timing.in_point.max(timing.out_point),
        );
        let mut times: Vec<Time> = p.times.into_iter().filter(|t| a < *t && *t < b).collect();
        times.cold_sort();
        times.dedup();
        let mut pieces = vec![layer.clone()];
        if p.split {
            for &t in &times {
                let last = pieces.last().cloned().expect("not empty");
                let out = SplitLayers.run(
                    tx,
                    SplitLayersParams {
                        layers: vec![last],
                        time: t,
                        above: true,
                    },
                )?;
                pieces.extend(out.paths.into_iter().take(1));
            }
        }
        if p.markers {
            // After the split each cut marks the start of its own piece.
            for (i, &t) in times.iter().enumerate() {
                let owner = pieces.get(i + 1).unwrap_or(&layer).clone();
                AddMarker.run(
                    tx,
                    AddMarkerParams {
                        owner: Some(owner),
                        owners: Vec::new(),
                        time: None,
                        comp_time: Some(t),
                        fields: Default::default(),
                    },
                )?;
            }
        }
        if p.split && p.precomps {
            let name = p
                .folder_name
                .unwrap_or_else(|| "Scene Edit Detection".to_owned());
            let folder = CreateFolder
                .run(
                    tx,
                    CreateFolderParams {
                        name: Some(name),
                        parent: None,
                        label: None,
                        items: Vec::new(),
                    },
                )?
                .path;
            let mut layers = Vec::new();
            for piece in pieces {
                let out = Precompose.run(
                    tx,
                    PrecomposeParams {
                        layers: vec![piece],
                        name: None,
                        mode: PrecomposeMode::Move,
                        adjust_duration: true,
                        time: None,
                    },
                )?;
                MoveItems.run(
                    tx,
                    MoveItemsParams {
                        items: vec![out.comp],
                        folder: Some(folder.clone()),
                    },
                )?;
                layers.push(out.layer);
            }
            pieces = layers;
        }
        Ok(LayersOutput { paths: pieces })
    }
}
