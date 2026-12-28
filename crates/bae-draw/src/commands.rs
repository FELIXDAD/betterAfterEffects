//! The commands of drawings (`docs/spec/draw-model.md` §12). None reads what is selected or which
//! color is set: whoever calls one says so. A command is one step to undo.

mod align;
mod arrows;
mod art;
mod artboard;
mod blend;
mod brush;
mod builder;
mod by_hand;
mod colors;
mod corners;
mod cut;
mod distort;
mod drawing;
mod drawn;
mod effect;
mod envelope;
mod expand;
mod expand_made;
mod find;
mod guides;
mod join_tool;
mod layers;
mod liquify;
mod live;
mod live_paint;
mod look;
mod mask;
mod order;
mod outlines;
mod paste;
mod path;
mod pathfinder;
mod paths;
mod pattern;
mod points;
mod repeat;
mod reshape;
mod simplify;
mod style;
mod swatch;
mod symbol;
mod text;
mod text_box;
mod tidy;
mod trace;

use std::collections::BTreeMap;
use std::sync::Arc;

use bae_app::{AppBuilder, AppModule};
use bae_model::{
    Command, CommandError, CommandRegistry, DynCommand, ModelError, Op, Place, PrimPath, PrimType,
    PrimView, Stage, Transaction, Value,
};
use schemars::JsonSchema;
use serde::Serialize;

pub use bae_model::making::new_name;
use bae_model::making::{child, create, ensure_folder, fail, outermost, set};

pub use align::AlignHow;
pub use art::{ArtChanges, NewArt, NewKind, NewMask, TransformArtParams};
pub use artboard::{ArtboardLayout, NewArtboard};
pub use blend::{BlendOptions, BlendOrientation, BlendSpacing};
pub use brush::{BrushOutput, BrushesOutput, Heading, NewBrush};
pub use builder::faces;
pub use by_hand::{knifed, loose};
pub use drawing::{ColorMode, DrawingOutput};
pub use effect::NewEffect;
pub use envelope::{WarpAxis, WarpOptions, WarpStyle};
pub use join_tool::joins;
pub use look::NewItem;
pub use order::{To, in_order};
pub use paste::{Copied, copied};
pub use path::AnchorChange;
pub(crate) use pathfinder::{NOTHING, area, merged, parts, pieces};
pub use pathfinder::{OffsetJoins, PathfinderHow, new_outline};
pub use paths::AverageAxis;
pub use pattern::{PatternOutput, TileKind, plain_pattern};
pub use points::{DeletePoints, PointsOf, split};
pub use repeat::{GridFlip, GridKind, RepeatKind, RepeatOptions, expand_made};
pub use simplify::FewerOutput;
pub use style::{StyleOutput, StylesOutput};
pub use swatch::{NewSwatch, NewSwatches, name_of as swatch_name};
pub use symbol::{LastInstances, SymbolOutput, SymbolsOutput};
pub use text::{LineForText, along, line_for_text};
pub use trace::put_traced;

pub fn register_commands(to: &mut CommandRegistry) -> Result<(), CommandError> {
    // Covers in part: `ai:menu/new`: the command only, no dialog and no presets
    to.register(drawing::CreateDrawing)?;
    to.register(drawing::UpdateDrawing)?;
    to.register(artboard::CreateArtboard)?;
    to.register(artboard::UpdateArtboard)?;
    to.register(artboard::DeleteArtboards)?;
    // Covers in part: `ai:menu/ReArrange Artboards`: the command only, no menu item and dialog
    to.register(artboard::RearrangeArtboards)?;
    to.register(art::CreateLayer)?;
    to.register(art::CreateArt)?;
    // Covers in part: `ai:menu/lock`, `ai:menu/hide`: the command only, no menu item
    to.register(art::UpdateArt)?;
    to.register(art::DeleteArt)?;
    // Covers in part: `ai:menu/paste`, `ai:menu/pasteFront`, `ai:menu/pasteBack`, `ai:menu/pasteInPlace`: within the project, not from other programs
    to.register(paste::PasteArt)?;
    // Covers in part: `ai:menu/transformmove`, `ai:menu/transformrotate`: the command only, no dialog
    // Covers in part: `ai:menu/transformreflect`, `ai:menu/transformscale`: the command only, no dialog
    // Covers in part: `ai:menu/transformshear`, `ai:menu/Transform3`: the command only, no dialog
    to.register(art::TransformArt)?;
    to.register(distort::DistortArt)?;
    to.register(align::AlignArt)?;
    to.register(look::SetLook)?;
    to.register(colors::EditColors)?;
    to.register(effect::AddEffect)?;
    to.register(effect::SetEffect)?;
    to.register(effect::RemoveEffects)?;
    to.register(effect::PlaceEffects)?;
    to.register(live::SetShape)?;
    to.register(path::SetPath)?;
    to.register(corners::RoundCorners)?;
    to.register(points::DeletePoints)?;
    to.register(points::CutPath)?;
    to.register(guides::ClearGuides)?;
    to.register(tidy::CleanUp)?;
    to.register(tidy::SplitGrid)?;
    to.register(text::SetArtText)?;
    to.register(text::SetArtTextStyle)?;
    to.register(text::TypeOnPath)?;
    to.register(text_box::SetTextBox)?;
    to.register(text_box::ConvertText)?;
    to.register(find::ReplaceText)?;
    to.register(find::ReplaceFont)?;
    to.register(find::SmartPunctuation)?;
    to.register(outlines::CreateOutlines)?;
    to.register(expand::ExpandAppearance)?;
    to.register(expand::ExpandArt)?;
    to.register(reshape::ConvertToShape)?;
    to.register(reshape::ExpandShape)?;
    to.register(reshape::ResetBox)?;
    to.register(reshape::TrimMarks)?;
    to.register(simplify::SimplifyPaths)?;
    to.register(simplify::SmoothPaths)?;
    to.register(paths::JoinPaths)?;
    to.register(join_tool::JoinEnds)?;
    to.register(paths::AddAnchors)?;
    to.register(paths::ReversePaths)?;
    // Covers in part: `ai:menu/average`: not compared in a window yet
    to.register(paths::AveragePoints)?;
    to.register(paths::RemoveAnchors)?;
    to.register(paths::MakeCompound)?;
    to.register(paths::ReleaseCompound)?;
    to.register(cut::DivideBelow)?;
    to.register(by_hand::EraseArt)?;
    to.register(by_hand::KnifeArt)?;
    to.register(by_hand::ErasePath)?;
    to.register(by_hand::SmoothPath)?;
    to.register(liquify::PushArt)?;
    to.register(liquify::BlobArt)?;
    to.register(cut::OutlineStroke)?;
    // Covers in part: `ai:menu/OffsetPath v23`: not of open paths as Illustrator, not compared with it yet
    to.register(pathfinder::OffsetPath)?;
    to.register(pathfinder::Pathfinder)?;
    // Covers in part: `ai:menu/Path Blend Make`: outlines of unlike shapes are not compared yet
    to.register(blend::MakeBlend)?;
    to.register(blend::SetBlend)?;
    to.register(blend::ReleaseBlend)?;
    to.register(blend::ExpandBlend)?;
    to.register(blend::ReplaceSpine)?;
    to.register(blend::ReverseBlend)?;
    to.register(repeat::MakeRepeat)?;
    to.register(repeat::SetRepeat)?;
    to.register(repeat::ReleaseRepeat)?;
    to.register(repeat::ExpandRepeat)?;
    to.register(envelope::MakeEnvelope)?;
    to.register(envelope::SetEnvelope)?;
    to.register(envelope::ReleaseEnvelope)?;
    to.register(envelope::ExpandEnvelope)?;
    to.register(builder::BuildShape)?;
    to.register(live_paint::MakeLivePaint)?;
    to.register(live_paint::PaintFaces)?;
    to.register(live_paint::SetGaps)?;
    to.register(live_paint::MergeLivePaint)?;
    to.register(live_paint::ReleaseLivePaint)?;
    to.register(live_paint::ExpandLivePaint)?;
    // Covers in part: `ai:menu/sendToFront`, `ai:menu/sendForward`: the command only, no menu item
    // Covers in part: `ai:menu/sendBackward`, `ai:menu/sendToBack`: the command only, no menu item
    to.register(order::ReorderArt)?;
    to.register(layers::ReleaseToLayers)?;
    to.register(layers::MergeLayers)?;
    to.register(layers::CollectInLayer)?;
    to.register(layers::ReverseOrder)?;
    to.register(layers::ClipLayer)?;
    // Covers in part: `ai:menu/group`, `ai:menu/makeMask`: the command only, no menu item
    to.register(order::GroupArt)?;
    to.register(mask::MakeOpacityMask)?;
    to.register(mask::ReleaseOpacityMask)?;
    to.register(mask::SetOpacityMask)?;
    // Covers in part: `ai:menu/ungroup`, `ai:menu/releaseMask`: the command only, no menu item
    to.register(order::UngroupArt)?;
    to.register(symbol::CreateSymbol)?;
    to.register(symbol::RedefineSymbol)?;
    to.register(symbol::UpdateSymbol)?;
    to.register(symbol::DuplicateSymbols)?;
    to.register(symbol::MoveSymbols)?;
    to.register(symbol::DeleteSymbols)?;
    to.register(symbol::BreakSymbol)?;
    to.register(symbol::ReplaceSymbol)?;
    to.register(symbol::ResetSymbol)?;
    to.register(arrows::SetArrows)?;
    to.register(brush::CreateBrush)?;
    to.register(brush::UpdateBrush)?;
    to.register(brush::DuplicateBrushes)?;
    to.register(brush::MoveBrushes)?;
    to.register(brush::DeleteBrushes)?;
    to.register(style::CreateStyle)?;
    to.register(style::UpdateStyle)?;
    to.register(style::ApplyStyle)?;
    to.register(style::BreakStyle)?;
    to.register(style::DuplicateStyles)?;
    to.register(style::MoveStyles)?;
    to.register(style::DeleteStyles)?;
    to.register(pattern::CreatePattern)?;
    to.register(pattern::UpdatePattern)?;
    to.register(swatch::CreateSwatches)?;
    to.register(swatch::UpdateSwatch)?;
    to.register(swatch::DeleteSwatches)?;
    to.register(swatch::MoveSwatches)?;
    to.register(swatch::UngroupSwatches)
}

/// Artwork made by other code than a command, in one that is running: a file that is opened.
pub mod build {
    use super::*;

    pub use super::drawing::CreateDrawingParams as NewDrawing;

    pub fn drawing(
        tx: &mut Transaction<'_>,
        new: NewDrawing,
    ) -> Result<DrawingOutput, CommandError> {
        drawing::CreateDrawing.run(tx, new)
    }

    /// `objects` in `within`, a layer or the layers of a drawing: the topmost first, above what is
    /// there.
    pub fn artwork(
        tx: &mut Transaction<'_>,
        within: &PrimPath,
        objects: Vec<NewArt>,
    ) -> Result<Vec<PrimPath>, CommandError> {
        let all = objects.into_iter().enumerate();
        all.map(|(i, new)| art::add(tx, within, i, new)).collect()
    }

    /// [`artwork`] whose places are in the drawing, wherever `within` is in that.
    pub fn artwork_in_drawing(
        tx: &mut Transaction<'_>,
        within: &PrimPath,
        objects: Vec<NewArt>,
    ) -> Result<Vec<PrimPath>, CommandError> {
        artwork_above(tx, within, None, objects)
    }

    /// The same directly above `above`, one of those that are in `within`.
    pub fn artwork_above(
        tx: &mut Transaction<'_>,
        within: &PrimPath,
        above: Option<&PrimPath>,
        objects: Vec<NewArt>,
    ) -> Result<Vec<PrimPath>, CommandError> {
        require_home(tx.stage(), within)?;
        let back = crate::place::in_drawing(tx.stage(), within).inverse();
        let index = art::index_above(tx.stage(), within, above)?;
        let all = objects.into_iter().enumerate();
        let paths: Result<Vec<_>, _> = all
            .map(|(i, new)| art::add(tx, within, index + i, new))
            .collect();
        let paths = paths?;
        paths.iter().try_for_each(|path| shift(tx, path, back))?;
        Ok(paths)
    }

    pub fn delete(tx: &mut Transaction<'_>, art: &PrimPath) -> Result<(), CommandError> {
        art::delete(tx, art)
    }

    /// Has `art` be where it is after `by`, in the drawing; its strokes are as much wider.
    pub fn transform(
        tx: &mut Transaction<'_>,
        art: &PrimPath,
        by: bae_vector::kurbo::Affine,
    ) -> Result<(), CommandError> {
        let within = art.parent().ok_or(ModelError::RootNotEditable)?;
        let within = crate::place::in_drawing(tx.stage(), &within);
        shift(tx, art, within.inverse() * by * within)?;
        let larger = by.determinant().abs().sqrt();
        match (larger - 1.0).abs() > 1e-9 {
            true => art::scale_strokes(tx, art, larger),
            false => Ok(()),
        }
    }

    pub fn symbol(
        tx: &mut Transaction<'_>,
        drawing: &PrimPath,
        name: String,
        objects: Vec<NewArt>,
    ) -> Result<PrimPath, CommandError> {
        let folder = child(drawing, crate::SYMBOLS)?;
        ensure_folder(tx, &folder)?;
        let path = child(&folder, &new_name("symbol"))?;
        create(tx, &path, PrimType::SYMBOL, None)?;
        set(tx, &path, "name", Value::String(name))?;
        artwork(tx, &path, objects)?;
        Ok(path)
    }

    /// `size`: of the piece that is repeated; `objects` from its top left corner on.
    pub fn pattern(
        tx: &mut Transaction<'_>,
        drawing: &PrimPath,
        name: String,
        size: [f64; 2],
        objects: Vec<NewArt>,
    ) -> Result<PrimPath, CommandError> {
        let folder = child(drawing, crate::PATTERNS)?;
        ensure_folder(tx, &folder)?;
        let path = child(&folder, &new_name("pattern"))?;
        create(tx, &path, PrimType::PATTERN, None)?;
        set(tx, &path, "name", Value::String(name))?;
        set(tx, &path, "tile_size", Value::Vec2(size))?;
        artwork(tx, &path, objects)?;
        Ok(path)
    }

    /// An arrowhead that strokes can have by its name.
    pub fn arrow(
        tx: &mut Transaction<'_>,
        drawing: &PrimPath,
        name: String,
        objects: Vec<NewArt>,
    ) -> Result<PrimPath, CommandError> {
        let folder = child(drawing, crate::ARROWS)?;
        ensure_folder(tx, &folder)?;
        let path = child(&folder, &new_name("arrow"))?;
        create(tx, &path, PrimType::SYMBOL, None)?;
        set(tx, &path, "name", Value::String(name))?;
        artwork(tx, &path, objects)?;
        Ok(path)
    }

    /// `set`: attributes of a `Brush`; `objects`: the artwork of an art brush, from the top left
    /// corner of its box on.
    pub fn brush(
        tx: &mut Transaction<'_>,
        drawing: &PrimPath,
        name: String,
        attrs: BTreeMap<String, Value>,
        objects: Vec<NewArt>,
    ) -> Result<PrimPath, CommandError> {
        let path = super::brush::add(tx, drawing, None, name, attrs)?;
        artwork(tx, &path, objects)?;
        Ok(path)
    }

    /// `set`: what it looks like, as on artwork.
    pub fn style(
        tx: &mut Transaction<'_>,
        drawing: &PrimPath,
        name: String,
        attrs: BTreeMap<String, Value>,
        effects: &[NewEffect],
    ) -> Result<PrimPath, CommandError> {
        let path = super::style::add(tx, drawing, None, name)?;
        for (attr, value) in attrs {
            set(tx, &path, &attr, value)?;
        }
        for new in effects {
            effect::add(tx, &path, new)?;
        }
        Ok(path)
    }

    /// `group`: the name of a color group they are in.
    pub fn swatches(
        tx: &mut Transaction<'_>,
        drawing: &PrimPath,
        group: Option<String>,
        all: Vec<NewSwatch>,
    ) -> Result<Vec<PrimPath>, CommandError> {
        let mut within = child(drawing, crate::SWATCHES)?;
        ensure_folder(tx, &within)?;
        if let Some(name) = group {
            within = child(&within, &new_name("group"))?;
            create(tx, &within, PrimType::SWATCH_GROUP, None)?;
            set(tx, &within, "name", Value::String(name))?;
        }
        let all = all.into_iter();
        all.map(|new| swatch::add(tx, &within, new, None)).collect()
    }
}

/// Publishes the commands to the app.
#[derive(Debug, Default)]
pub struct DrawModule;

impl AppModule for DrawModule {
    fn name(&self) -> &str {
        "bae-draw"
    }

    fn build(&self, app: &mut AppBuilder) {
        let owner = app.current_owner();
        let registry = app.registry::<dyn DynCommand>();
        let mut own = CommandRegistry::new();
        register_commands(&mut own).expect("their ids are different");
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

/// The artwork a command made or worked on, topmost first.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ArtOutput {
    pub paths: Vec<PrimPath>,
}

// ---------------------------------------------------------------- writing

fn finite(what: &str, all: &[f64]) -> Result<(), CommandError> {
    match all.iter().all(|v| v.is_finite()) {
        true => Ok(()),
        false => Err(fail(format!("{what}: not a number"))),
    }
}

/// Objects can be put into `within`: a layer, a group or a symbol.
fn require_home(stage: &Stage, within: &PrimPath) -> Result<(), CommandError> {
    if crate::query::is_apart(stage, within) {
        return Ok(());
    }
    if let Some(of) = within
        .parent()
        .filter(|_| crate::query::is_mask(stage, within))
    {
        return require_art(stage, &of);
    }
    require_art(stage, within)?;
    let view = stage.require_prim(within)?;
    match view.is_a(&PrimType::ART_LAYER) || view.is_a(&PrimType::ART_GROUP) {
        true => Ok(()),
        false => Err(fail(format!(
            "{within} is no layer, no group and no symbol"
        ))),
    }
}

/// Has `art` be where it is after `by`, in the coordinates of what it is in.
fn shift(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    by: bae_vector::kurbo::Affine,
) -> Result<(), CommandError> {
    let was = crate::place::Placed::of(&tx.stage().require_prim(art)?);
    for (attr, value) in was.after(by).changes(&was) {
        set(tx, art, attr, value)?;
    }
    Ok(())
}

/// `path` is artwork, and neither it nor what it is in is locked.
fn require_art(stage: &Stage, path: &PrimPath) -> Result<(), CommandError> {
    let is_art = |p: &PrimPath| {
        let view = stage.prim(p)?;
        let is = view.prim_type().is_some_and(crate::query::is_artwork);
        is.then(|| view.value("locked") == Some(&Value::Bool(true)))
    };
    let Some(locked) = is_art(path) else {
        return Err(fail(format!("{path} is not artwork of a drawing")));
    };
    let mut at = path.parent();
    let mut locked = locked.then(|| path.clone());
    while let Some(path) = at.filter(|_| locked.is_none()) {
        locked = is_art(&path).unwrap_or(false).then(|| path.clone());
        at = path.parent();
    }
    match locked {
        None => Ok(()),
        Some(locked) => Err(fail(format!("{locked} is locked"))),
    }
}
