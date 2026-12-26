//! The commands of drawings (`docs/spec/draw-model.md` §12). None reads what is selected or which
//! color is set: whoever calls one says so. A command is one step to undo.

mod align;
mod art;
mod artboard;
mod drawing;
mod look;
mod order;
mod path;

use std::sync::Arc;

use bae_app::{AppBuilder, AppModule};
use bae_model::{
    Command, CommandError, CommandRegistry, DynCommand, ModelError, Op, Place, PrimPath, PrimType,
    Specifier, Stage, Transaction, Value, schema,
};
use schemars::JsonSchema;
use serde::Serialize;

pub use align::AlignHow;
pub use art::{ArtChanges, NewArt, NewKind, NewMask};
pub use artboard::{ArtboardLayout, NewArtboard};
pub use drawing::{ColorMode, DrawingOutput};
pub use look::NewItem;
pub use order::To;
pub use path::AnchorChange;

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
    // Covers in part: `ai:menu/transformmove`, `ai:menu/transformrotate`: the command only, no dialog
    // Covers in part: `ai:menu/transformreflect`, `ai:menu/transformscale`: the command only, no dialog
    // Covers in part: `ai:menu/transformshear`, `ai:menu/Transform3`: the command only, no dialog
    to.register(art::TransformArt)?;
    to.register(align::AlignArt)?;
    to.register(look::SetLook)?;
    to.register(path::SetPath)?;
    // Covers in part: `ai:menu/sendToFront`, `ai:menu/sendForward`: the command only, no menu item
    // Covers in part: `ai:menu/sendBackward`, `ai:menu/sendToBack`: the command only, no menu item
    to.register(order::ReorderArt)?;
    // Covers in part: `ai:menu/group`, `ai:menu/makeMask`: the command only, no menu item
    to.register(order::GroupArt)?;
    // Covers in part: `ai:menu/ungroup`, `ai:menu/releaseMask`: the command only, no menu item
    to.register(order::UngroupArt)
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

fn fail(why: impl Into<String>) -> CommandError {
    CommandError::Failed(why.into())
}

fn child(parent: &PrimPath, name: &str) -> Result<PrimPath, CommandError> {
    let child = parent.child(name).map_err(ModelError::from);
    Ok(child?)
}

/// A name for a prim that nobody else makes at the same time, also on another computer.
pub fn new_name(prefix: &str) -> String {
    use std::hash::{BuildHasher as _, RandomState};
    let mut n = RandomState::new().hash_one(std::time::SystemTime::now());
    let mut out = format!("{prefix}_");
    for _ in 0..8 {
        out.push(char::from(
            b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize],
        ));
        n /= 36;
    }
    out
}

/// Makes a prim at `index` among its siblings, the topmost first; `None`: the last.
fn create(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    prim_type: PrimType,
    index: Option<usize>,
) -> Result<(), CommandError> {
    let parent = path.parent().ok_or(ModelError::RootNotEditable)?;
    tx.stage().require_prim(&parent)?;
    if tx.stage().has_prim(path) {
        return Err(fail(format!("{path} is there already")));
    }
    tx.ensure_spec(&parent)?;
    tx.apply(Op::CreatePrim {
        path: path.clone(),
        specifier: Specifier::Def,
        prim_type: Some(prim_type),
        index,
    })?;
    tx.place_child(path, index.map_or(Place::Last, Place::At));
    Ok(())
}

fn ensure_folder(tx: &mut Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    if path.is_root() || tx.stage().has_prim(path) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        ensure_folder(tx, &parent)?;
    }
    create(tx, path, PrimType::FOLDER, None)
}

/// Sets a value if it is another one than now.
fn set(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    value: Value,
) -> Result<(), CommandError> {
    let view = tx.stage().require_prim(path)?;
    if view.value(attr) == Some(&value) {
        return Ok(());
    }
    schema::check_value(path, view.prim_type(), attr, &value)?;
    tx.ensure_spec(path)?;
    tx.apply(Op::SetValue {
        path: path.clone(),
        attr: attr.to_owned(),
        value: Some(value),
    })?;
    Ok(())
}

fn finite(what: &str, all: &[f64]) -> Result<(), CommandError> {
    match all.iter().all(|v| v.is_finite()) {
        true => Ok(()),
        false => Err(fail(format!("{what}: not a number"))),
    }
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
