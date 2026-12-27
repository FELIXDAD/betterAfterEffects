//! Files on the disk: `photo.open`, which is one step to undo, and a copy of a document written as
//! a file, which is none.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use bae_app::{AppBuilder, AppModule};
use bae_blocks::{Blocks, OpenBlocks};
use bae_model::making::fail;
use bae_model::{
    BlockName, Command, CommandError, CommandRegistry, DynCommand, PrimPath, Stage, Transaction,
};
use bae_photo::compose::Plan;
use rust_motion_psd::PsdFile;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::file::Written;
use crate::original::EditOriginal;
use crate::{Doc, Note, What, file, stage};

/// What the store calls the kind of file.
const KIND: &str = "psd";

pub fn register_commands(
    to: &mut CommandRegistry,
    blocks: &OpenBlocks,
) -> Result<(), CommandError> {
    to.register(OpenPhoto(blocks.clone()))?;
    to.register(EditOriginal(blocks.clone()))
}

/// Publishes the commands to the app. (After `bae_photo::PhotoModule`, whose store it uses.)
#[derive(Debug, Default)]
pub struct PhotoFilesModule;

impl AppModule for PhotoFilesModule {
    fn name(&self) -> &str {
        "bae-interop-photo"
    }

    fn build(&self, app: &mut AppBuilder) {
        let blocks = app.resource::<OpenBlocks>().cloned().unwrap_or_default();
        let mut own = CommandRegistry::new();
        register_commands(&mut own, &blocks).expect("their ids are different");
        for id in [OpenPhoto::ID, EditOriginal::ID] {
            let command = own.get(id).expect("just registered").clone();
            let done = app.register_arc::<dyn DynCommand>(id, command);
            debug_assert!(done.is_ok(), "{done:?}");
        }
    }
}

/// A file that is read; its pixels are in the store, and a copy of it as well.
#[derive(Clone, Debug)]
pub struct Opened {
    pub doc: Doc,
    pub notes: Vec<Note>,
    /// Its fingerprint.
    pub of: String,
}

/// Reads a file. It takes as long as it is large: not on the interface's thread. `went`: how many
/// bytes were copied of how many; `false` stops it.
pub fn open_file(
    path: &Path,
    blocks: &Blocks,
    went: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<Opened, String> {
    blocks.room()?;
    let name = blocks
        .originals()
        .put_file(path, KIND, went)
        .map_err(|e| e.to_string())?;
    let of = name.split('.').next().unwrap_or_default().to_owned();
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let psd = PsdFile::from_bytes(&bytes).map_err(|e| e.to_string())?;
    drop(bytes);
    let (doc, notes) = file::read(&psd, blocks).map_err(|e| e.to_string())?;
    Ok(Opened { doc, notes, of })
}

/// The document as a file at `to`: what nobody changed is copied from the file it was opened from.
/// It is there whole or not at all. What cannot be written is returned.
pub fn save_file(
    stage: &Stage,
    photo: &PrimPath,
    blocks: &Blocks,
    to: &Path,
) -> Result<Vec<Note>, String> {
    let doc = stage::see(stage, photo, blocks).map_err(|e| e.to_string())?;
    let of = stage
        .prim(photo)
        .and_then(|v| Some(v.value("psd:of")?.as_str()?.to_owned()));
    let mut notes = Vec::new();
    let original = match of {
        Some(of) => match blocks.originals().read_all(&format!("{of}.{KIND}")) {
            Ok(bytes) => Some(bytes),
            Err(why) => {
                // (It is written of what the project has.)
                notes.push(Note {
                    layer: None,
                    what: What::NotWritten("original"),
                });
                tracing::warn!("the file a document was opened from is not there: {why:?}");
                None
            }
        },
        None => None,
    };
    let psd = original
        .as_deref()
        .map(PsdFile::from_bytes)
        .transpose()
        .map_err(|e| e.to_string())?;
    let plan = Plan::of(stage, photo).ok_or("there is no such document")?;
    let merged = |at: [i32; 2]| {
        let mut read = |name: BlockName| blocks.read(name).ok();
        // (The file's canvas begins at 0, 0.)
        plan.tile_from([0, 1].map(|i| at[i] * 256 + plan.info.origin[i]), &mut read)
            .rgba
    };
    let written = file::write(&doc, psd.as_ref(), blocks, &merged).map_err(|e| e.to_string())?;
    let bytes = match (written, original) {
        (Written::AsItWas, Some(original)) => original,
        (Written::AsItWas, None) => return Err("there is no file it was".to_owned()),
        (Written::File(psd, more), _) => {
            notes.extend(more);
            psd.to_bytes().map_err(|e| e.to_string())?
        }
    };
    whole(to, &bytes).map_err(|e| e.to_string())?;
    Ok(notes)
}

/// Beside it first: whatever happens, what was there is whole or what is new.
fn whole(to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut beside = to.file_name().unwrap_or_default().to_owned();
    beside.push(format!(".{}.part", std::process::id()));
    let beside = to.with_file_name(beside);
    let write = || {
        let mut file = std::fs::File::create(&beside)?;
        std::io::Write::write_all(&mut file, bytes)?;
        file.sync_all()?;
        // (Windows does not rename a file that is open.)
        drop(file);
        std::fs::rename(&beside, to)
    };
    let done = write();
    if done.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    done
}

// ---------------------------------------------------------------- the command

/// Files that were read on another thread, until they become documents.
static READ: Mutex<BTreeMap<u64, Opened>> = Mutex::new(BTreeMap::new());

/// Keeps a file that was read for `photo.open`, which is given this number.
pub fn read_ahead(opened: Opened) -> u64 {
    let mut all = READ.lock().unwrap_or_else(|e| e.into_inner());
    let number = all.keys().next_back().map_or(1, |last| last + 1);
    all.insert(number, opened);
    number
}

/// The file, or what was read of it by then.
pub(crate) fn opened(
    read: Option<u64>,
    file: &str,
    blocks: &OpenBlocks,
) -> Result<Opened, CommandError> {
    let ready = read.and_then(|n| READ.lock().unwrap_or_else(|e| e.into_inner()).remove(&n));
    if let Some(opened) = ready {
        return Ok(opened);
    }
    let blocks = (blocks.get()).ok_or_else(|| fail("there is no place for pixels"))?;
    open_file(Path::new(file), &blocks, &mut |_, _| true).map_err(fail)
}

/// What a document of `file` is called.
pub(crate) fn name_of(file: &str) -> String {
    let name = Path::new(file).file_stem().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

pub struct OpenPhoto(pub OpenBlocks);

#[derive(Deserialize, JsonSchema)]
pub struct OpenPhotoParams {
    /// The .psd or .psb file.
    pub file: String,
    /// The number of a file that was read already, by the program itself.
    #[serde(default)]
    pub read: Option<u64>,
    /// Shown name (default the file's).
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct OpenedOutput {
    pub path: PrimPath,
    /// What is only seen as the file has it, or not seen yet; all of it is written back.
    pub kept: Vec<KeptOutput>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct KeptOutput {
    /// The key of a block in the file.
    pub what: String,
    pub layer: Option<String>,
    pub seen: bool,
}

impl Command for OpenPhoto {
    type Params = OpenPhotoParams;
    type Output = OpenedOutput;
    const ID: &'static str = "photo.open";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Open Photoshop File";
    const DESCRIPTION: &'static str = "Open a Photoshop file (.psd, .psb) as a photo document: layers, groups, masks and blending can be changed. Returns the document and what is only shown as the file has it (texts, shapes, smart objects) or not shown yet (styles, adjustments); all of that is kept and written back.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<OpenedOutput, CommandError> {
        let opened = opened(p.read, &p.file, &self.0)?;
        let name = p.name.filter(|n| !n.trim().is_empty());
        let name = name.unwrap_or_else(|| name_of(&p.file));
        let made = stage::put(tx, &opened.doc, &name, Some(&opened.of))?;
        let kept = opened.notes.into_iter().filter_map(|note| {
            let (what, seen) = match note.what {
                What::AsItWas(key) => (key, true),
                What::Hidden(key) => (key, false),
                What::NotWritten(_) => return None,
            };
            Some(KeptOutput {
                what,
                layer: note.layer,
                seen,
            })
        });
        Ok(OpenedOutput {
            path: made,
            kept: kept.collect(),
        })
    }
}
