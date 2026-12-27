//! The commands of photo documents (`docs/spec/photo-model.md` §11). None reads what is selected
//! or which color is set: whoever calls one says so. A command is one step to undo.

mod area;
mod document;
mod layer;
mod mask;
mod order;
mod paint;

use bae_app::{AppBuilder, AppModule};
use bae_blocks::OpenBlocks;
use bae_model::making::{child, create, ensure_folder, fail, free_name, new_name, outermost, set};
use bae_model::{
    Command, CommandError, CommandRegistry, DynCommand, ModelError, PrimPath, PrimType, Stage,
    Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::query::{self, Layer, LayerKind};

pub use document::{Background, NewPhoto, PhotoOutput};
pub use layer::LayerChanges;
pub use mask::MaskChanges;
pub use order::To;
pub use paint::{PaintOutput, Painter, Prints, PutPixelsParams, PutTile, StrokeParams};

/// `blocks`: where the pixels of the open project go.
pub fn register_commands(
    to: &mut CommandRegistry,
    blocks: &OpenBlocks,
) -> Result<(), CommandError> {
    // Covers in part: `ps:menu/file-10`: the command only, no dialog and no presets
    to.register(document::CreatePhoto(blocks.clone()))?;
    to.register(document::UpdatePhoto)?;
    // Covers in part: `ps:menu/layer-1099`, `ps:menu/layer-2976`: the command only, no dialog
    // Covers in part: `ps:menu/layer-9220`: the command only, no dialog
    to.register(layer::CreateLayer)?;
    // Covers in part: `ps:menu/layer-2983`, `ps:menu/layer-1114`: the command only, no menu item
    // Covers in part: `ps:menu/layer-2957`: the command only, no menu item
    to.register(layer::UpdateLayers)?;
    // Covers in part: `ps:menu/layer-1100`: the command only, no menu item
    to.register(layer::DeleteLayers)?;
    // Covers in part: `ps:menu/layer-1942`: the command only, no dialog
    to.register(layer::LayerFromBackground)?;
    // Covers in part: `ps:menu/layer-2711`, `ps:menu/layer-2712`: the command only, no menu item
    // Covers in part: `ps:menu/layer-2713`, `ps:menu/layer-2714`: the command only, no menu item
    to.register(order::ReorderLayers)?;
    // Covers in part: `ps:menu/layer-2958`, `ps:menu/layer-2956`: the command only, no menu item
    to.register(order::GroupLayers)?;
    // Covers in part: `ps:menu/layer-2959`: the command only, no menu item
    to.register(order::UngroupLayers)?;
    // Covers in part: `ps:menu/layer-2972`: the command only, no menu item
    to.register(order::ClipLayers)?;
    // Covers in part: `ps:menu/layer-1157`, `ps:menu/layer-1156`: the command only, no menu item
    to.register(mask::CreateMask)?;
    // Covers in part: `ps:menu/layer-1159`, `ps:menu/layer-5085`: the command only, no menu item
    to.register(mask::UpdateMask)?;
    // Covers in part: `ps:menu/layer-5059`: the command only, no menu item
    to.register(mask::DeleteMask)?;
    // Covers in part: `ps:tool/paintbrushTool`, `ps:tool/eraserTool`: the command only, no tool
    to.register(paint::PaintStroke(blocks.clone()))?;
    to.register(paint::PutPixels(blocks.clone()))?;
    // Covers in part: `ps:menu/edit-1042`: the command only, no dialog; colors only
    to.register(area::Fill(blocks.clone()))?;
    // Covers in part: `ps:menu/edit-106`: the command only, no menu item
    to.register(area::Clear(blocks.clone()))?;
    // Covers in part: `ps:tool/moveTool`: the command only, no tool; not what is selected of a layer
    to.register(area::MoveLayers)?;
    // Covers in part: `ps:menu/image-1031`: the command only, no dialog
    to.register(area::SetCanvas(blocks.clone()))?;
    // Covers in part: `ps:menu/select-1281`: the command only, no dialog
    to.register(area::SaveSelection(blocks.clone()))
}

/// Publishes the commands to the app. The pixels go where its [`OpenBlocks`] says; without one, it
/// gets one here.
#[derive(Debug, Default)]
pub struct PhotoModule;

impl AppModule for PhotoModule {
    fn name(&self) -> &str {
        "bae-photo"
    }

    fn build(&self, app: &mut AppBuilder) {
        let blocks = match app.resource::<OpenBlocks>() {
            Some(open) => open.clone(),
            None => {
                let open = OpenBlocks::default();
                app.insert_resource(open.clone());
                open
            }
        };
        let owner = app.current_owner();
        let registry = app.registry::<dyn DynCommand>();
        let mut own = CommandRegistry::new();
        register_commands(&mut own, &blocks).expect("their ids are different");
        let ids: Vec<String> = own.infos().map(|i| i.id.clone()).collect();
        registry.batch(|tx| {
            for (id, command) in ids
                .into_iter()
                .filter_map(|id| Some((id.clone(), own.get(&id)?)))
            {
                let _ = tx.register_arc(owner.clone(), id, command.clone());
            }
        });
    }
}

/// The layers a command made or worked on, topmost first.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LayersOutput {
    pub paths: Vec<PrimPath>,
}

// ----------------------------------------------------------------

fn is_locked(stage: &Stage, path: &PrimPath, lock: &str) -> bool {
    let view = stage.prim(path);
    view.is_some_and(|v| v.value(lock) == Some(&Value::Bool(true)))
}

/// The layer at `path`, which nobody locked, nor what it is in.
fn require_layer(stage: &Stage, path: &PrimPath) -> Result<Layer, CommandError> {
    let layer = known_layer(stage, path)?;
    for path in path.self_and_ancestors() {
        let path = PrimPath::new(path).map_err(ModelError::from)?;
        if is_locked(stage, &path, "locked") {
            return Err(fail(format!("{path} is locked")));
        }
        if stage.prim(&path).is_some_and(|v| v.is_a(&PrimType::PHOTO)) {
            break;
        }
    }
    Ok(layer)
}

fn known_layer(stage: &Stage, path: &PrimPath) -> Result<Layer, CommandError> {
    let layer = query::layer(stage, path);
    layer.ok_or_else(|| fail(format!("{path} is not a layer of a photo document")))
}

/// Where layers in `within`, a document, a group or an artboard, are.
fn inside(stage: &Stage, within: &PrimPath) -> Result<PrimPath, CommandError> {
    let view = stage.require_prim(within)?;
    if view.is_a(&PrimType::PHOTO) {
        return child(within, crate::LAYERS);
    }
    match known_layer(stage, within)?.kind.is_group() {
        true => Ok(within.clone()),
        false => Err(fail(format!("there can be no layers in {within}"))),
    }
}

/// The layers beside `path`, and itself: the topmost first.
fn beside(stage: &Stage, path: &PrimPath) -> Vec<Layer> {
    let home = query::home(stage, path).0;
    query::layers_in(stage, &home)
}

/// The Background becomes a layer like others.
fn free_background(
    tx: &mut Transaction<'_>,
    layer: &Layer,
    name: Option<String>,
) -> Result<(), CommandError> {
    if layer.background {
        set(tx, &layer.path, "background", Value::Bool(false))?;
        let name = name.unwrap_or_else(|| "Layer 0".to_owned());
        set(tx, &layer.path, "name", Value::String(name))?;
    }
    Ok(())
}
