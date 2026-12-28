//! `ai.import`: the import as a `bae-model` command, so the UI (File > Import),
//! scripts and agents (MCP) run it as one undo step.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bae_model::{
    Command, CommandError, CommandRegistry, ModelError, Op, PrimPath, PrimType, Specifier,
    Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::doc::AiImage;
use crate::import::{ImportOptions, ImportReport, apply_all, plan_writes};
use crate::native::drawing::OpenedDrawing;

/// Register the Illustrator interchange commands.
pub fn register_commands(r: &mut CommandRegistry) -> Result<(), CommandError> {
    r.register(ImportAi)?;
    r.register(OpenDrawing::default())?;
    r.register(crate::artwork::PlaceArtwork)?;
    r.register(crate::color_mode::SetColorMode)?;
    r.register(crate::place::RelinkArt)?;
    #[cfg(feature = "render")]
    r.register(crate::trace::TraceArt)?;
    r.register(crate::place::PlaceArt)
}

/// `ai.import`.
pub struct ImportAi;

#[derive(Deserialize, JsonSchema)]
pub struct ImportAiParams {
    /// The file to import: an Illustrator file saved with PDF compatibility
    /// (.ai, the default), a PDF, or JSON written by the BAE Illustrator bridge
    /// script (bridges/ai).
    pub file: String,
    #[serde(flatten)]
    pub options: ImportOptions,
}

impl Command for ImportAi {
    type Params = ImportAiParams;
    type Output = ImportReport;
    const ID: &'static str = "ai.import";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Import Illustrator File";
    const DESCRIPTION: &'static str = "Import an Illustrator (.ai), PDF or Illustrator bridge file: one comp per artboard, one editable shape layer per Illustrator layer (groups, compound paths, fills, strokes, gradients), point text as text layers. Returns the created comps and what was approximated.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ImportReport, CommandError> {
        let doc = crate::read_document(Path::new(&p.file))?;
        let (writes, report) = plan_writes(&doc, tx.stage(), &p.options)?;
        apply_all(writes, tx)?;
        Ok(report)
    }
}

// ---------------------------------------------------------------- as a drawing

/// Files that were read on another thread, until they become drawings.
static READ: Mutex<BTreeMap<u64, OpenedDrawing>> = Mutex::new(BTreeMap::new());

/// Keeps a file that was read for `drawing.open`, which is given this number.
pub fn read_ahead(opened: OpenedDrawing) -> u64 {
    let mut all = READ.lock().unwrap_or_else(|e| e.into_inner());
    let number = all.keys().next_back().map_or(1, |last| last + 1);
    all.insert(number, opened);
    number
}

/// What [`read_ahead`] kept under `number`: for one command.
pub(crate) fn read_before(number: u64) -> Option<OpenedDrawing> {
    READ.lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&number)
}

/// Nobody will ask for it.
pub fn forget_ahead(number: u64) {
    drop(read_before(number));
}

/// Keeps Illustrator's own data of a file that was opened, by their fingerprint: what nobody
/// changes is saved from there.
pub type KeepData = std::sync::Arc<dyn Fn(&str, &[u8]) + Send + Sync>;

/// `drawing.open`.
#[derive(Default)]
pub struct OpenDrawing(pub Option<KeepData>);

#[derive(Deserialize, JsonSchema)]
pub struct OpenDrawingParams {
    /// The .ai, PDF or SVG file.
    pub file: String,
    /// The number of a file that was read already, by the program itself.
    #[serde(default)]
    pub read: Option<u64>,
    /// Shown name (default the file's).
    #[serde(default)]
    pub name: Option<String>,
    /// Folder of the project it goes to (default /drawings).
    #[serde(default)]
    pub parent: Option<PrimPath>,
    /// Files of the pictures in it, in their order, if they were written somewhere. A picture
    /// without one is there, but not seen.
    #[serde(default)]
    pub pictures: Vec<Option<String>>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct OpenedOutput {
    pub path: PrimPath,
    pub artboards: Vec<PrimPath>,
    /// What of it is shown but cannot be edited, or is shown in another way.
    pub kept: Vec<KeptOutput>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct KeptOutput {
    pub what: String,
    pub object: Option<String>,
}

impl Command for OpenDrawing {
    type Params = OpenDrawingParams;
    type Output = OpenedOutput;
    const ID: &'static str = "drawing.open";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Open Illustrator File";
    const DESCRIPTION: &'static str = "Open an Illustrator (.ai), PDF or SVG file as a drawing: artboards, layers, groups, paths, live appearance, gradients, texts, symbols and masks are objects that can be edited. Returns the drawing and what is only shown as it looks (effects, blends, meshes …).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<OpenedOutput, CommandError> {
        let ready = p.read.and_then(read_before);
        let path = Path::new(&p.file);
        let opened = match ready {
            Some(opened) => opened,
            None => {
                let (opened, own) = crate::open_drawing_file(path)?;
                if let (Some(keep), false) = (&self.0, own.is_empty()) {
                    keep(&opened.fingerprint, &own);
                }
                opened
            }
        };
        let name = p
            .name
            .or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()));
        let mut pictures = Vec::with_capacity(opened.pictures.len());
        for (i, picture) in opened.pictures.iter().enumerate() {
            let file = p.pictures.get(i).cloned().flatten().map(PathBuf::from);
            pictures.push(asset(tx, picture, file.or_else(|| picture.file.clone()))?);
        }
        let kept = opened.notes.iter().map(|n| KeptOutput {
            what: format!("{:?}", n.what),
            object: n.object.clone(),
        });
        let kept = kept.collect();
        let made = opened.create(tx, name, p.parent, &pictures)?;
        Ok(OpenedOutput {
            path: made.path,
            artboards: made.artboards,
            kept,
        })
    }
}

/// A picture as footage of the project.
pub(crate) fn asset(
    tx: &mut Transaction<'_>,
    picture: &AiImage,
    file: Option<PathBuf>,
) -> Result<PrimPath, CommandError> {
    let folder = PrimPath::new("/assets").map_err(ModelError::from)?;
    let create = |path: &PrimPath, prim_type| Op::CreatePrim {
        path: path.clone(),
        specifier: Specifier::Def,
        prim_type: Some(prim_type),
        index: None,
    };
    if !tx.stage().has_prim(&folder) {
        tx.apply(create(&folder, PrimType::FOLDER))?;
    }
    let base = file
        .as_ref()
        .and_then(|f| f.file_name())
        .map(|n| n.to_string_lossy().into_owned());
    let name = base
        .or_else(|| picture.name.clone())
        .unwrap_or_else(|| "Picture".into());
    let safe: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    let mut paths = (1..).map(|n| match n {
        1 => folder.child(&safe),
        n => folder.child(&format!("{safe}_{n}")),
    });
    let path = paths
        .find(|p| p.as_ref().is_ok_and(|p| !tx.stage().has_prim(p)))
        .ok_or_else(|| CommandError::Failed("no name for a picture".into()))?
        .map_err(ModelError::from)?;
    tx.apply(create(&path, PrimType::ASSET))?;
    let [width, height] = picture.size.map(i64::from);
    let mut set = vec![
        ("name", Value::String(name)),
        ("kind", Value::Enum("footage".into())),
        ("width", Value::Int(width)),
        ("height", Value::Int(height)),
        ("has_video", Value::Bool(true)),
    ];
    if let Some(file) = file {
        match bae_model::AssetFile::from_path(&file, None, false) {
            Ok(known) => {
                for op in known.to_ops(&path) {
                    tx.apply(op)?;
                }
            }
            Err(_) => {
                let original = file.to_string_lossy().into_owned();
                set.push((bae_model::asset::attrs::ORIGINAL, Value::String(original)));
            }
        }
    }
    for (attr, value) in set {
        tx.apply(Op::SetValue {
            path: path.clone(),
            attr: attr.to_owned(),
            value: Some(value),
        })?;
    }
    Ok(path)
}
