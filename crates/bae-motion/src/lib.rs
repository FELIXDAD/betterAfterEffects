//! BAE motion domain commands (workstream 12): the After Effects operations of the
//! motion workspace, as `bae-model` [`Command`](bae_model::Command)s.
//!
//! The motion UI (`bae-ui-motion`), shortcuts, menus, scripts and agents all run these
//! commands, so every operation is one undo step with an author and is available to
//! agents through MCP (ARCHITECTURE §2, rules 1 and 2). This crate has no GPU, window
//! or platform dependencies.
//!
//! | Command id | AE equivalent |
//! |---|---|
//! | `comp.create` | Composition > New Composition (Cmd/Ctrl+N) |
//! | `comp.set_settings` | Composition > Composition Settings (Cmd/Ctrl+K) |
//! | `comp.set_switch` | the Timeline panel's Motion Blur, Frame Blending, Shy and Draft 3D buttons |
//! | `comp.set_work_area` | B / N (work area start / end) |
//! | `comp.trim_to_work_area` | Composition > Trim Comp to Work Area |
//! | `item.import` | File > Import > File (Cmd/Ctrl+I); files dropped on the Project panel |
//! | `folder.create` | Project panel > New Folder |
//! | `layer.create` | Layer > New > Shape / Text / Solid / Null / Camera / Light / Adjustment; drag an item into a comp |
//! | `camera.set_settings` | Layer > Camera Settings (Layer Settings, Cmd/Ctrl+Shift+Y, on a camera) |
//! | `light.set_settings` | Layer > Light Settings (Layer Settings on a light) |
//! | `solid.set_settings` | Layer > Solid Settings (Cmd/Ctrl+Shift+Y); Solid Settings of a solid item |
//! | `layer.precompose` | Layer > Pre-compose (Cmd/Ctrl+Shift+C) |
//! | `layer.reorder` | drag layers; Bring Forward / Send Backward (Cmd/Ctrl+] / [) |
//! | `layer.duplicate` | Edit > Duplicate (Cmd/Ctrl+D) |
//! | `layer.split` | Edit > Split Layer (Cmd/Ctrl+Shift+D) |
//! | `layer.trim` | Alt+[ / Alt+] (trim in / out point) |
//! | `layer.shift_time` | dragging a layer bar; [ / ] (move in / out point to the current time) |
//! | `layer.set_parent` | Parent & Link column, pick whip |
//! | `layer.delete`, `item.delete` | Delete (layers; project items) |
//! | `attr.set_animated` | the stopwatch |
//! | `attr.set_at` | editing a value in the timeline at the current time |
//! | `attr.set_many` | several such edits at once (moving several layers in the viewer) |
//! | `attr.reset_many` | taking values back (Reset of what is fixed on a clip) |
//! | `key.ease` | Keyframe Assistant > Easy Ease (F9), Ease In (Shift+F9), Ease Out (Cmd/Ctrl+Shift+F9) |
//! | `key.set_interpolation` | Keyframe Interpolation (Cmd/Ctrl+Alt+K), Toggle Hold Keyframe |
//! | `key.move` | dragging keyframes |
//! | `key.delete` | deleting keyframes |
//! | `key.reverse` | Keyframe Assistant > Time-Reverse Keyframes |
//! | `key.exponential_scale` | Keyframe Assistant > Exponential Scale |
//! | `layer.sequence` | Keyframe Assistant > Sequence Layers |
//! | `key.paste` | pasting keyframes |
//! | `key.edit` | Graph Editor drags (key time / value, Bezier handles, transform box), keyframe dialogs |
//! | `transform.separate_dimensions` | Animation > Separate Dimensions (Position → X / Y / Z Position) |
//! | `shape.add` | drawing with a shape tool or the Pen tool in (or into a new) shape layer |
//! | `mask.create` | drawing with a shape tool or the Pen tool on a layer that gets a mask |
//! | `path.set_vertices` | Pen tool clicks, Convert Vertex tool, dragging path vertices and handles |
//! | `path.insert_vertex` | Add Vertex tool (every keyframe) |
//! | `path.delete_vertex` | Delete Vertex tool (every keyframe) |
//! | `text.create` | typing new point or paragraph text with the Type tool |
//! | `text.set_text` | editing a text layer's characters with the Type tool |
//! | `text.set_style` | Character / Paragraph panel settings on text layers |
//! | `text.create_shapes` | Layer > Create > Create Shapes from Text |
//! | `text.create_masks` | Layer > Create > Create Masks from Text |
//! | `text.per_character_3d` | Animation > Animate Text > Enable Per-character 3D |
//! | `text.paste_formatting` | Edit > Paste Text Formatting Only |
//! | `layer.convert_to_editable_text` | Layer > Create > Convert to Editable Text (Photoshop type) |
//! | `layer.create_shapes_from_vector` | Layer > Create > Create Shapes from Vector Layer (Illustrator / PDF footage) |
//! | `mask.auto_trace` | Layer > Auto-trace (masks from outlines the UI traced) |
//! | `data.create_keyframes` | Animation > Keyframe Assistant > Create Keyframes from Data |
//! | `effect.apply` | Effect menu; double-click or drag in Effects & Presets |
//! | `effect.remove`, `effect.remove_all` | Delete with effects selected; Effect > Remove All |
//! | `effect.reorder` | dragging effects in Effect Controls or the timeline |
//! | `effect.set_enabled` | an effect's fx switch |
//! | `effect.reset` | Reset in Effect Controls |
//! | `effect.duplicate` | Edit > Duplicate with effects selected |
//! | `effect.renumber_params` | by itself, for an old project ([`renumber`]) |
//! | `layer.time_remap` | Layer > Time > Enable Time Remapping (Cmd/Ctrl+Alt+T) |
//! | `layer.time_stretch` | Layer > Time > Time Stretch (stretch or new duration, hold in point / current frame / out point) |
//! | `layer.time_reverse` | Layer > Time > Time-Reverse Layer (Cmd/Ctrl+Alt+R) |
//! | `layer.freeze_frame` | Layer > Time > Freeze Frame |
//! | `layer.freeze_on_last_frame` | Layer > Time > Freeze On Last Frame |
//!
//! **Times** are flicks (705,600,000 per second). Layer in/out points, split and work
//! area times are comp times. Keyframe times are the stored keyframe times — layer
//! time for layer attributes (`docs/spec/data-model.md` §10); [`query::to_key_time`]
//! converts.
//!
//! Register the commands into a [`CommandRegistry`] with [`register_commands`], or add
//! [`MotionModule`] to the app: it publishes them in `bae_app::Registry<dyn DynCommand>`
//! (id = command id), from which the application builds its command registry.

mod artwork;
pub mod auto_trace;
pub mod camera;
pub mod camera_rig;
pub mod camera_track;
pub mod cleanup;
pub mod comp;
pub mod comp_from_items;
pub mod content;
pub mod data;
pub mod dimensions;
pub mod effect;
pub mod essential;
pub mod essential_media;
pub mod expressions;
pub mod fill;
pub mod from_clips;
pub mod graphics;
pub mod import;
pub mod interpret;
pub mod items;
pub mod keys;
pub mod layer;
pub mod layer_instance;
pub mod layer_styles;
pub mod light_background;
pub mod markers;
pub mod matte;
pub mod names;
pub mod offline;
pub mod orient;
pub mod paint;
pub mod path;
pub mod photoshop;
pub mod point_nulls;
pub mod precompose;
pub mod preset;
pub mod project_settings;
pub mod proxy;
pub mod puppet;
pub mod query;
pub mod reframe;
pub mod rendered;
pub mod renumber;
mod reparent;
pub mod replace_source;
pub mod roto;
pub mod scene_edit;
pub mod shape;
pub mod shape_dash;
pub mod shape_paint;
pub mod shots;
pub mod solid;
pub mod sound_parts;
mod source_size;
pub mod stereo_rig;
pub mod text;
pub mod text_animators;
pub mod text_convert;
pub mod text_outlines;
pub mod text_paste;
pub mod text_path;
pub mod time;
pub mod tracker;
mod util;
pub mod vector_outlines;
pub mod work_area;

use std::sync::Arc;

use bae_app::{AppBuilder, AppModule};
use bae_model::{CommandRegistry, DynCommand};

pub use artwork::{
    AddArtwork, ArtworkOrder, ArtworkPart, ArtworkPrim, ArtworkValue, ConnectArtwork,
    FollowArtwork, LinkArtwork, Part, PasteArtwork, UnlinkArtwork, split_tree,
};
pub use camera::{CameraSettings, LightSettings, SetCameraSettings, SetLightSettings};
pub use comp::{
    CompOutput, CompSwitch, CreateComp, CreateFolder, CropComp, MoveItems, ResizeAnchor,
    SetCompSettings, SetCompSwitch, SetPosterTime, SetWorkArea, TrimCompToWorkArea,
};
pub use content::{
    CopiedContent, DeleteContent, DuplicateContent, GroupShapes, PasteContent, ReorderContent,
    UngroupShapes, copy_content,
};
pub use dimensions::SeparateDimensions;
pub use expressions::{BakeExpression, ExpressionEdit, SetExpressions};
pub use import::{
    FootageMarker, ImportFile, ImportItems, ImportOutput, NewItem, NewItemKind, ReloadFiles,
    ReloadItem, ReplaceFile,
};
pub use interpret::InterpretFootage;
pub use keys::{
    Constrain, CopiedKey, DeleteKeys, EaseKeys, EaseMode, EditKeys, ExponentialScale, KeyEdit,
    KeyRef, KeysOutput, MoveKeys, PasteKeys, PasteKeysItem, PasteKeysMany, ResetMany, ReverseKeys,
    SetAnimated, SetAt, SetInterpolation, SetMany, ValueEdit, apply_key_edits,
    set_default_spatial_linear,
};
pub use layer::{
    CopiedLayer, CreateLayer, DeleteItems, DeleteLayers, DuplicateLayers, LAYER_SWITCH_ATTRS,
    LayerOutput, LayersOutput, PasteLayers, ReorderLayers, SequenceLayers, SequenceTransition,
    SetLayerAttr, SetParent, ShapePreset, ShiftLayers, SlipLayers, SoloOnly, SplitLayers,
    TrimLayers, copy_layers,
};
pub use markers::{
    AddMarker, DeleteMarkers, EditMarker, LockMarkers, MarkerFields, MarkerOutput, MoveMarkers,
    UpdateMarkersFromSource,
};
pub use matte::SetTrackMatte;
pub use orient::AutoOrient;
pub use path::{DeleteVertex, EditWhole, InsertVertex, SetVertices};
pub use precompose::{Precompose, PrecomposeMode, PrecomposeOutput};
pub use project_settings::SetProjectSettings;
pub use reparent::ParentSpace;
pub use shape::{AddShape, AddShapeItem, CreateMask, Geometry, ShapeKind};
pub use shape_dash::{AddDash, RemoveDash};
pub use shape_paint::{Paint, SetShapePaint};
pub use solid::{SetSolidSettings, SolidInfo, SolidOutput};
pub use text::{
    ConvertTextKind, ConvertTextOrientation, CreateText, SetText, SetTextBox, SetTextStyle,
    TextStyleChange,
};
pub use text_animators::{AddTextSelector, AnimateText, RemoveTextAnimators};
pub use text_path::SetTextPath;
pub use time::{
    FreezeFrame, FreezeOnLastFrame, SetModelClip, SetTimeRemap, StretchHold, TimeReverse,
    TimeStretch,
};

/// Register every motion command.
pub fn register_commands(r: &mut CommandRegistry) {
    // A rename through `attr.set` rewrites the expressions it breaks, as
    // AE does (bae_anim::fix_expressions).
    bae_anim::follow_renames();
    let results = [
        r.register(CreateComp),
        r.register(items::DuplicateItems),
        r.register(reframe::ReframeSequence),
        r.register(items::PasteItems),
        r.register(essential::AddProperty),
        r.register(essential::AddGroup),
        r.register(essential::AddComment),
        r.register(essential::Rename),
        r.register(essential::Move),
        r.register(essential::Remove),
        r.register(essential_media::ReplaceMedia),
        r.register(comp_from_items::CompFromItems),
        r.register(from_clips::CompFromClips),
        // Covers in part: `pr:PR-GFX-003`: no groups
        r.register(shots::ApplyShots),
        r.register(graphics::AddText),
        r.register(graphics::AddOutline),
        r.register(graphics::PlaceGraphic),
        r.register(paint::AddStroke),
        r.register(roto::Freeze),
        r.register(roto::EditSpan),
        r.register(fill::AddFillLayer),
        r.register(fill::AddReferenceFrame),
        r.register(fill::DeleteUnusedFills),
        r.register(puppet::AddPin),
        r.register(puppet::DeletePins),
        r.register(puppet::SetMesh),
        r.register(paint::ExtendStroke),
        r.register(paint::SetSpan),
        r.register(tracker::CreateTracker),
        r.register(camera_track::Record),
        r.register(camera_track::attach::Attach),
        r.register(tracker::AddPoint),
        r.register(tracker::ConfigureTracker),
        r.register(tracker::RecordTrack),
        r.register(tracker::RecordStabilization),
        r.register(tracker::ResetTracker),
        r.register(SetCompSettings),
        r.register(SetCompSwitch),
        r.register(CropComp),
        r.register(cleanup::RemoveUnusedFootage),
        r.register(offline::MakeOffline),
        r.register(cleanup::ConsolidateFootage),
        r.register(cleanup::ReduceProject),
        r.register(proxy::SetProxy),
        r.register(proxy::SetProxyEnabled),
        r.register(rendered::ReplaceRendered),
        r.register(rendered::RestoreRendered),
        r.register(SetWorkArea),
        r.register(SetPosterTime),
        r.register(TrimCompToWorkArea),
        r.register(CreateFolder),
        r.register(MoveItems),
        r.register(ImportItems),
        r.register(NewItem),
        r.register(photoshop::ImportPhotoshop),
        r.register(photoshop::ReloadPhotoshop),
        r.register(ReplaceFile),
        r.register(ReloadFiles),
        r.register(CreateLayer),
        r.register(layer::CreateLayers),
        r.register(layer::CreateMesh),
        r.register(Precompose),
        r.register(precompose::ReplaceWithPrecomp),
        r.register(SetSolidSettings),
        r.register(SetCameraSettings),
        r.register(SetLightSettings),
        r.register(camera_rig::CreateOrbitNull),
        r.register(camera_rig::ControlLightWithCamera),
        r.register(ReorderLayers),
        r.register(DuplicateLayers),
        r.register(PasteLayers),
        r.register(PasteArtwork),
        r.register(AddArtwork),
        r.register(FollowArtwork),
        r.register(LinkArtwork),
        r.register(ConnectArtwork),
        r.register(UnlinkArtwork),
        r.register(SplitLayers),
        r.register(TrimLayers),
        r.register(ShiftLayers),
        r.register(SlipLayers),
        r.register(SequenceLayers),
        r.register(SetTrackMatte),
        r.register(DeleteLayers),
        r.register(DeleteItems),
        r.register(SetParent),
        r.register(SetLayerAttr),
        r.register(SoloOnly),
        r.register(layer_styles::EditStyles),
        r.register(SetAnimated),
        r.register(SetAt),
        r.register(SetMany),
        r.register(ResetMany),
        r.register(Constrain),
        r.register(EaseKeys),
        r.register(SetInterpolation),
        r.register(MoveKeys),
        r.register(DeleteKeys),
        r.register(ReverseKeys),
        r.register(ExponentialScale),
        r.register(PasteKeys),
        r.register(PasteKeysMany),
        r.register(EditKeys),
        r.register(SeparateDimensions),
        r.register(AddMarker),
        r.register(EditMarker),
        r.register(MoveMarkers),
        r.register(DeleteMarkers),
        r.register(LockMarkers),
        r.register(UpdateMarkersFromSource),
        r.register(scene_edit::ApplySceneEdits),
        r.register(replace_source::ReplaceSource),
        r.register(replace_source::SetLayerName),
        r.register(replace_source::ImportReplaceUsage),
        r.register(AddShape),
        r.register(AddShapeItem),
        r.register(SetShapePaint),
        r.register(AddDash),
        r.register(RemoveDash),
        r.register(CreateMask),
        r.register(SetVertices),
        r.register(InsertVertex),
        r.register(DeleteVertex),
        r.register(EditWhole),
        r.register(CreateText),
        r.register(ConvertTextOrientation),
        r.register(InterpretFootage),
        r.register(AutoOrient),
        r.register(SetProjectSettings),
        r.register(project_settings::SetMetadata),
        r.register(SetText),
        r.register(SetTextBox),
        r.register(ConvertTextKind),
        r.register(SetTextStyle),
        r.register(SetExpressions),
        r.register(DuplicateContent),
        r.register(ReorderContent),
        r.register(PasteContent),
        r.register(DeleteContent),
        r.register(GroupShapes),
        r.register(UngroupShapes),
        r.register(shape::ConvertToPath),
        r.register(BakeExpression),
        r.register(work_area::LiftWorkArea),
        r.register(AnimateText),
        r.register(AddTextSelector),
        r.register(RemoveTextAnimators),
        r.register(SetTextPath),
        r.register(text_outlines::CreateShapesFromText),
        r.register(text_outlines::CreateMasksFromText),
        r.register(text_outlines::PerCharacter3d),
        r.register(text_paste::PasteTextFormatting),
        r.register(text_convert::ConvertToEditableText),
        r.register(vector_outlines::CreateShapesFromVectorLayer),
        r.register(auto_trace::AutoTrace),
        r.register(data::CreateKeyframesFromData),
        r.register(SetTimeRemap),
        r.register(SetModelClip),
        r.register(TimeStretch),
        r.register(TimeReverse),
        r.register(FreezeFrame),
        r.register(FreezeOnLastFrame),
    ];
    for res in results {
        res.expect("motion command IDs are unique");
    }
}

/// The motion commands as type-erased commands, in registration order.
pub fn commands() -> Vec<Arc<dyn DynCommand>> {
    let mut r = CommandRegistry::new();
    register_commands(&mut r);
    let ids: Vec<String> = r.infos().map(|i| i.id.clone()).collect();
    ids.iter().filter_map(|id| r.get(id).cloned()).collect()
}

/// App module: publishes the motion commands in `Registry<dyn DynCommand>`.
#[derive(Debug, Default)]
pub struct MotionModule;

impl AppModule for MotionModule {
    fn name(&self) -> &str {
        "bae-motion"
    }

    fn build(&self, app: &mut AppBuilder) {
        let owner = app.current_owner();
        let defs = app.registry::<bae_model::EffectDef>();
        let registry = app.registry::<dyn DynCommand>();
        registry.batch(|tx| {
            for cmd in commands().into_iter().chain(effect::effect_commands(defs)) {
                let id = cmd.info().id.clone();
                if !tx.contains(&id) {
                    let _ = tx.register_arc(owner.clone(), id, cmd);
                }
            }
        });
    }
}
