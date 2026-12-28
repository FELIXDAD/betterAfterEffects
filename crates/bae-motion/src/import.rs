//! `item.import`: AE's File > Import > File (Cmd/Ctrl+I), Import Multiple
//! Files and files dragged from Finder / Explorer onto the Project panel.
//!
//! The importer (the UI, a script or an agent) probes the files with
//! `bae-media` (`MediaInfo::asset_attributes`) and passes the attributes; this
//! command creates the footage items (one `Asset` prim each, with the file's
//! path and fingerprint) in one undo step. It reads only file metadata (size,
//! modification time), never pixels, so it stays free of media and GPU code.

use std::collections::BTreeMap;
use std::path::Path;

use bae_model::asset::AssetFile;
use bae_model::{Command, CommandError, LayerKind, PrimPath, PrimType, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::layer::{CreateLayer, CreateLayerParams};
use crate::query::{self, ASSETS_FOLDER};
use crate::util::{child, create, ensure_folder, fail, set};

pub struct ImportItems;

/// One file to import.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct ImportFile {
    /// The file (for an image sequence: one of its frames).
    pub path: String,
    /// Display name (default: the file name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Asset attributes from probing the file: `kind` (footage, sequence),
    /// `width`, `height`, `frame_rate`, `duration`, `pixel_aspect`,
    /// `alpha_mode`, `has_video`, `has_audio`, `sequence:first_frame`,
    /// `sequence:pattern` (bae-media `MediaInfo::asset_attributes`).
    #[serde(default)]
    pub attrs: BTreeMap<String, Value>,
    /// Folder inside `parent` to put the item in, `/`-separated (a dropped
    /// folder keeps its structure); created when missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Markers the file carries (its XMP metadata: AE's and Premiere's
    /// markers), kept on the item; new layers of it copy them (AE's
    /// Create Layer Markers from Footage XMP Metadata).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<FootageMarker>,
}

/// A marker of a file, at file time.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
pub struct FootageMarker {
    /// From the file's first frame, in flicks.
    pub time: Time,
    #[serde(flatten)]
    pub fields: crate::markers::MarkerFields,
}

#[derive(Deserialize, JsonSchema)]
pub struct ImportParams {
    pub files: Vec<ImportFile>,
    /// Label of newly created folders in a directory import.
    #[serde(default)]
    pub folder_label: Option<i64>,
    /// Project folder to import into (default the assets folder).
    #[serde(default)]
    pub parent: Option<PrimPath>,
    /// Also add the files (not those inside a dropped folder) to this comp as
    /// layers, the first on top: files dropped on the Composition or
    /// Timeline panel (AE), in the same undo step.
    #[serde(default)]
    pub comp: Option<PrimPath>,
    /// Put multiple dropped footage layers into one nested composition.
    #[serde(default)]
    pub precompose: bool,
    /// Create a composition matching the first imported source.
    #[serde(default)]
    pub create_comp: bool,
    /// The layers added to `comp` copy their files' markers (default on:
    /// AE's Create Layer Markers from Footage XMP Metadata).
    #[serde(default)]
    pub footage_markers: Option<bool>,
}

/// Output of `item.import`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ImportOutput {
    /// The new footage items, in the order of `files`.
    pub items: Vec<PrimPath>,
    /// The layers added to `comp`, top first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<PrimPath>,
}

/// The Asset attributes an importer may set.
const ATTRS: &[&str] = &[
    bae_model::psd::LayerImage::KEY,
    bae_model::psd::LayerImage::CANVAS,
    "psd:ignore_styles",
    "psd:layer_name",
    crate::text_convert::PSD_TEXT,
    crate::text_convert::PSD_TEXT_ORIGIN,
    bae_model::data::SOURCE,
    bae_model::data::FORMAT,
    "kind",
    "width",
    "height",
    "frame_rate",
    "duration",
    "pixel_aspect",
    "alpha_mode",
    "premultiply_color",
    "invert_alpha",
    "linear_light",
    "has_video",
    "has_audio",
    "sequence:first_frame",
    "sequence:pattern",
    "sequence:part",
    "loop",
    "label",
    "color_space",
    "timecode:start_frame",
    "timecode:drop_frame",
    "model:anchor",
    "model:clips",
    "model:pictures",
    "model:position",
    "model:scale",
    "model:orientation",
    TOP_IN_LAYER,
];

/// Whether the layers of a 3D model have the transform of its file's only top
/// node (AE), which the model then goes without.
const TOP_IN_LAYER: &str = "model:top_in_layer";

/// What a reload keeps of what the user set. (A folder of pictures given with
/// the reload is the user's newest.)
const KEPT: [&str; 5] = [
    "alpha_mode",
    "pixel_aspect",
    "loop",
    "color_space",
    "model:pictures",
];

/// Whether an importer (or File ▸ Set Proxy) may set `attr` on a footage item.
pub(crate) fn footage_attr_allowed(attr: &str) -> bool {
    ATTRS.contains(&attr) || crate::project_settings::is_metadata_field(attr)
}

/// The folder `rel` (`a/b`) under `parent`, created as needed (matched by
/// display name, like the Project panel shows it).
pub(crate) fn folder_path(
    tx: &mut Transaction<'_>,
    parent: &PrimPath,
    rel: &str,
    label: Option<i64>,
) -> Result<PrimPath, CommandError> {
    let mut cur = parent.clone();
    for part in rel.split('/').map(str::trim).filter(|p| !p.is_empty()) {
        let existing = tx.stage().children(&cur).into_iter().find(|c| {
            tx.stage()
                .prim(c)
                .is_some_and(|v| v.is_a(&PrimType::FOLDER))
                && query::display_name_of(tx.stage(), c) == part
        });
        cur = match existing {
            Some(c) => c,
            None => crate::comp::create_project_folder(tx, &cur, part.to_owned(), label)?,
        };
    }
    Ok(cur)
}

impl Command for ImportItems {
    type Params = ImportParams;
    type Output = ImportOutput;
    const ID: &'static str = "item.import";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Import";
    const DESCRIPTION: &'static str = "Import files as footage items (AE File > Import > File, Cmd/Ctrl+I; files dropped on the Project panel). Pass each file's path and the asset attributes from probing it (kind, width, height, frame_rate, duration, pixel_aspect, alpha_mode, has_video, has_audio, sequence:first_frame, sequence:pattern); `folder` keeps a dropped folder's structure. One undo step.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ImportOutput, CommandError> {
        if p.files.is_empty() {
            return Err(fail("no files given"));
        }
        let comp = if p.create_comp {
            if p.comp.is_some() {
                return Err(fail("choose a new or an existing composition"));
            }
            let first = &p.files[0];
            let mut settings = serde_json::json!({"name": first.name, "parent": p.parent});
            for key in ["width", "height", "duration", "pixel_aspect", "frame_rate"] {
                match first.attrs.get(key) {
                    Some(Value::Int(value)) => settings[key] = (*value).into(),
                    Some(Value::Float(value)) => settings[key] = (*value).into(),
                    Some(Value::Time(value)) => settings[key] = value.0.into(),
                    Some(Value::FrameRate(rate)) => settings["fps"] = rate.as_f64().into(),
                    _ => {}
                }
            }
            let params = serde_json::from_value(settings).map_err(|e| fail(e.to_string()))?;
            Some(crate::comp::CreateComp.run(tx, params)?.path)
        } else {
            p.comp
        };
        let parent = match p.parent {
            Some(parent) => {
                tx.stage().require_prim(&parent)?;
                parent
            }
            None => {
                let assets = PrimPath::new(ASSETS_FOLDER).expect("valid");
                ensure_folder(tx, &assets)?;
                assets
            }
        };
        let mut items = Vec::with_capacity(p.files.len());
        let mut add = Vec::new();
        for f in p.files {
            let path = Path::new(&f.path);
            let file = AssetFile::from_path(path, None, false)
                .map_err(|e| fail(format!("cannot import {}: {e}", f.path)))?;
            if let Some((bad, _)) = f.attrs.iter().find(|(k, v)| {
                !(ATTRS.contains(&k.as_str())
                    || (crate::project_settings::is_metadata_field(k)
                        && matches!(v, Value::String(_))))
            }) {
                return Err(fail(format!("{bad} is not a footage attribute")));
            }
            let folder = match f.folder.as_deref() {
                Some(rel) => folder_path(tx, &parent, rel, p.folder_label)?,
                None => parent.clone(),
            };
            let name = f
                .name
                .filter(|n| !n.trim().is_empty())
                .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| "Footage".to_owned());
            let flag = |k: &str| f.attrs.get(k).and_then(Value::as_bool);
            let audio_only = flag("has_audio") == Some(true) && flag("has_video") == Some(false);
            let item = child(
                &folder,
                &query::unique_child_name(tx.stage(), &folder, &name),
            )?;
            create(tx, &item, PrimType::ASSET, None)?;
            set(tx, &item, "name", Value::String(name))?;
            if !f.attrs.contains_key("kind") {
                set(tx, &item, "kind", Value::Enum("footage".into()))?;
            }
            for (attr, value) in f.attrs {
                set(tx, &item, &attr, value)?;
            }
            if !f.markers.is_empty() {
                let markers = child(&item, query::MARKERS)?;
                ensure_folder(tx, &markers)?;
                for m in &f.markers {
                    let name = query::unique_child_name(tx.stage(), &markers, "Marker");
                    let path = child(&markers, &name)?;
                    create(tx, &path, PrimType::MARKER, None)?;
                    set(tx, &path, "time", Value::Time(m.time))?;
                    m.fields.write(tx, &path)?;
                }
            }
            for op in file.to_ops(&item) {
                tx.apply(op)?;
            }
            if f.folder.is_none() || p.create_comp {
                add.push((item.clone(), audio_only));
            }
            items.push(item);
        }
        let mut layers = Vec::new();
        if let Some(comp) = comp {
            // Added bottom-up at the top of the stack: the first file ends on top.
            for (item, audio_only) in add.into_iter().rev() {
                let kind = if audio_only {
                    LayerKind::Audio
                } else {
                    LayerKind::Footage
                };
                layers.insert(
                    0,
                    add_imported_layer(tx, &comp, kind, &item, p.footage_markers)?,
                );
            }
            if p.precompose && layers.len() > 1 {
                let result = crate::precompose::Precompose.run(
                    tx,
                    crate::precompose::PrecomposeParams {
                        layers,
                        name: None,
                        mode: Default::default(),
                        adjust_duration: false,
                        time: None,
                    },
                )?;
                layers = vec![result.layer];
            }
        }
        Ok(ImportOutput { items, layers })
    }
}

/// A new solid or placeholder item of the Project panel, no layer
/// (File ▸ Import ▸ Solid… / Placeholder…).
pub struct NewItem;

/// What [`NewItem`] makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NewItemKind {
    Solid,
    Placeholder,
    /// What its clip has done to it is done to all that is below that.
    Adjustment,
}

#[derive(Deserialize, JsonSchema)]
pub struct NewItemParams {
    pub kind: NewItemKind,
    pub name: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub pixel_aspect: Option<f64>,
    /// Solid color (solids).
    #[serde(default)]
    pub color: Option<[f64; 4]>,
    /// Frames per second (placeholders).
    #[serde(default)]
    pub frame_rate: Option<f64>,
    /// Length (placeholders).
    #[serde(default)]
    pub duration: Option<bae_model::Time>,
    /// The folder to put it in (default: Solids for a solid, the items folder
    /// for a placeholder; with `replace`, that item's folder).
    #[serde(default)]
    pub parent: Option<PrimPath>,
    /// File ▸ Replace Footage ▸ Solid… / Placeholder…: this item's layers use
    /// the new item, and this item goes.
    #[serde(default)]
    pub replace: Option<PrimPath>,
}

#[derive(Serialize, JsonSchema)]
pub struct NewItemOutput {
    pub item: PrimPath,
}

impl Command for NewItem {
    type Params = NewItemParams;
    type Output = NewItemOutput;
    const ID: &'static str = "item.new";
    const TITLE: &'static str = "New Item";
    const DESCRIPTION: &'static str = "A solid (color, size, pixel aspect), placeholder (size, frame rate, duration) or adjustment item (for clips of a sequence) in the Project panel without a layer: AE File > Import > Solid... and Placeholder.... One undo step.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<NewItemOutput, CommandError> {
        if !(1..=30000).contains(&p.width) || !(1..=30000).contains(&p.height) {
            return Err(fail("size must be 1–30000 pixels"));
        }
        let name = p.name.trim().to_owned();
        if name.is_empty() {
            return Err(fail("the item needs a name"));
        }
        if let Some(old) = &p.replace {
            tx.stage().require_prim(old)?;
        }
        let parent = match p
            .parent
            .or_else(|| p.replace.as_ref().and_then(PrimPath::parent))
        {
            // (The folder of everything that is imported is made where it is missing.)
            Some(parent) if parent.as_str() == ASSETS_FOLDER => {
                ensure_folder(tx, &parent)?;
                parent
            }
            Some(parent) => {
                tx.stage().require_prim(&parent)?;
                parent
            }
            None => {
                let folder = match p.kind {
                    NewItemKind::Solid => query::SOLIDS_FOLDER,
                    NewItemKind::Placeholder | NewItemKind::Adjustment => ASSETS_FOLDER,
                };
                let folder = PrimPath::new(folder).expect("valid");
                ensure_folder(tx, &folder)?;
                folder
            }
        };
        let item = child(
            &parent,
            &query::unique_child_name(tx.stage(), &parent, &name),
        )?;
        create(tx, &item, PrimType::ASSET, None)?;
        set(tx, &item, "name", Value::String(name))?;
        set(tx, &item, "width", Value::Int(i64::from(p.width)))?;
        set(tx, &item, "height", Value::Int(i64::from(p.height)))?;
        if let Some(par) = p.pixel_aspect {
            if !(par.is_finite() && (0.01..=100.0).contains(&par)) {
                return Err(fail("pixel aspect ratio must be between 0.01 and 100"));
            }
            if par != 1.0 {
                set(tx, &item, "pixel_aspect", Value::Float(par))?;
            }
        }
        match p.kind {
            NewItemKind::Solid => {
                set(tx, &item, "kind", Value::Enum("solid".into()))?;
                let color = p.color.unwrap_or([0.5, 0.5, 0.5, 1.0]);
                set(tx, &item, "solid_color", Value::Color(color))?;
            }
            NewItemKind::Adjustment => {
                set(tx, &item, "kind", Value::Enum("adjustment".into()))?;
            }
            NewItemKind::Placeholder => {
                set(tx, &item, "kind", Value::Enum("placeholder".into()))?;
                let fps = p.frame_rate.unwrap_or(30.0);
                if !(1.0..=999.0).contains(&fps) {
                    return Err(fail("frame rate must be 1–999"));
                }
                set(
                    tx,
                    &item,
                    "frame_rate",
                    Value::FrameRate(bae_model::FrameRate::from_fps(fps)),
                )?;
                let duration = p.duration.unwrap_or(bae_model::Time::from_seconds(60.0));
                if duration <= bae_model::Time::ZERO {
                    return Err(fail("duration must be positive"));
                }
                set(tx, &item, "duration", Value::Time(duration))?;
            }
        }
        if let Some(old) = p.replace {
            // Every layer showing the old item shows the new one (AE keeps
            // the layers, locked ones too), then the old item goes.
            let users: Vec<PrimPath> = query::comps(tx.stage())
                .into_iter()
                .flat_map(|c| query::comp_layers(tx.stage(), &c))
                .filter(|l| {
                    tx.stage()
                        .prim(l)
                        .and_then(|v| query::static_value(&v, "source"))
                        == Some(Value::PrimRef(old.clone()))
                })
                .collect();
            let old_size = crate::source_size::size_of(tx.stage(), &old);
            let old_name = query::display_name_of(tx.stage(), &old);
            let new_name = query::display_name_of(tx.stage(), &item);
            follow_name(tx, &users, &old_name, &new_name)?;
            tx.allow_locked(|tx| -> Result<(), CommandError> {
                for layer in &users {
                    set(tx, layer, "source", Value::PrimRef(item.clone()))?;
                    crate::source_size::replaced(tx, layer, old_size)?;
                }
                Ok(())
            })?;
            crate::layer::DeleteItems
                .run(tx, crate::layer::DeleteItemsParams { paths: vec![old] })?;
        }
        Ok(NewItemOutput { item })
    }
}

/// The `layers` still named `old`, after their source, take its `new` name,
/// and the expressions that name them with them.
fn follow_name(
    tx: &mut Transaction<'_>,
    layers: &[PrimPath],
    old: &str,
    new: &str,
) -> Result<(), CommandError> {
    tx.allow_locked(|tx| {
        for layer in layers {
            if query::display_name_of(tx.stage(), layer) == old {
                let name = bae_model::commands::SetAttrParams {
                    path: layer.clone(),
                    attr: "name".into(),
                    value: Value::String(new.to_owned()),
                };
                bae_model::commands::SetAttr.run(tx, name)?;
            }
        }
        Ok(())
    })
}

pub(crate) fn add_imported_layer(
    tx: &mut Transaction<'_>,
    comp: &PrimPath,
    kind: LayerKind,
    item: &PrimPath,
    footage_markers: Option<bool>,
) -> Result<PrimPath, CommandError> {
    let mut params = CreateLayerParams::with_source(comp, kind, item, Time::ZERO);
    params.name = Some(query::display_name_of(tx.stage(), item));
    params.index = Some(0);
    params.defaults.footage_markers = footage_markers;
    Ok(CreateLayer.run(tx, params)?.path)
}

/// File ▸ Reload Footage, or files changed while the app was in the background:
/// several items read their files again as one undo step.
pub struct ReloadFiles;

#[derive(Deserialize, JsonSchema)]
pub struct ReloadFilesParams {
    pub items: Vec<ReloadItem>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct ReloadItem {
    pub item: PrimPath,
    /// The file probed again (as for `item.replace_file`).
    pub file: ImportFile,
}

impl Command for ReloadFiles {
    type Params = ReloadFilesParams;
    type Output = ();
    const ID: &'static str = "item.reload_files";
    const TITLE: &'static str = "Reload Footage";
    const DESCRIPTION: &'static str = "Read footage items' files again (AE File > Reload Footage; also run when files changed while BAE was in the background): each item keeps its name and interpretation. One undo step for all items.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for ReloadItem { item, file } in p.items {
            ReplaceFile.run(
                tx,
                ReplaceFileParams {
                    item,
                    file,
                    keep_name: true,
                    keep_interpretation: true,
                },
            )?;
        }
        Ok(())
    }
}

/// File ▸ Replace Footage ▸ File… (Cmd/Ctrl+H): a footage or placeholder item
/// takes another file; its layers keep their place and now show the new file.
pub struct ReplaceFile;

#[derive(Deserialize, JsonSchema)]
pub struct ReplaceFileParams {
    pub item: PrimPath,
    /// The new file and the asset attributes from probing it (as for
    /// `item.import`; `folder` is ignored).
    pub file: ImportFile,
    /// Keep the item's name (File > Reload Footage reads the same file again).
    #[serde(default)]
    pub keep_name: bool,
    /// Reapply the current interpretation to the replacement file.
    #[serde(default)]
    pub keep_interpretation: bool,
}

impl Command for ReplaceFile {
    type Params = ReplaceFileParams;
    type Output = ();
    const ID: &'static str = "item.replace_file";
    const TITLE: &'static str = "Replace Footage";
    const DESCRIPTION: &'static str = "Replace a footage or placeholder item's file (AE File > Replace Footage > File..., Cmd/Ctrl+H): the item takes the new file, its name and probed attributes; layers using it keep their timing and transform. One undo step.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let view = tx.stage().require_prim(&p.item)?;
        let kind = query::static_value(&view, "kind")
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        if !view.is_a(&PrimType::ASSET) || kind == "solid" {
            return Err(fail(format!("{} is not a footage item", p.item)));
        }
        let old_size = crate::source_size::size_of(tx.stage(), &p.item);
        let path = Path::new(&p.file.path);
        let mut file = AssetFile::from_path(path, None, false)
            .map_err(|e| fail(format!("cannot use {}: {e}", p.file.path)))?;
        if p.keep_name
            && let Some(old) = AssetFile::from_prim(&view)
            && old.file_name() == file.file_name()
        {
            // Not the copy in the project (`.baez`): that is of the file as it
            // was. The next save takes this one in.
            file.relative = old.relative.filter(|r| !r.starts_with("assets/"));
        }
        if let Some(bad) = p.file.attrs.keys().find(|k| !ATTRS.contains(&k.as_str())) {
            return Err(fail(format!("{bad} is not a footage attribute")));
        }
        let mut attrs = p.file.attrs;
        // An item's label belongs to the project. Imported labels only initialize new items.
        attrs.remove("label");
        // Its layers stay as they were made: with the transform of the file's
        // top node or without.
        if kind == "model" && view.value(TOP_IN_LAYER).is_none() {
            for new in [
                TOP_IN_LAYER,
                "model:position",
                "model:scale",
                "model:orientation",
            ] {
                attrs.remove(new);
            }
            match view.value("model:anchor").cloned() {
                Some(anchor) if p.keep_interpretation => {
                    attrs.insert("model:anchor".into(), anchor);
                }
                _ => {}
            }
        }
        let original_rate = attrs.get("frame_rate").cloned();
        let mut stored_file_rate = None;
        if p.keep_interpretation {
            for key in KEPT {
                if let Some(value) = view.value(key)
                    && !(key == "model:pictures" && attrs.contains_key(key))
                {
                    attrs.insert(key.to_owned(), value.clone());
                }
            }
            if view.value(crate::interpret::FILE_FRAME_RATE).is_some()
                && let (Some(rate), Some(assumed)) = (original_rate, view.value("frame_rate"))
            {
                attrs.insert("frame_rate".into(), assumed.clone());
                stored_file_rate = Some(rate);
            }
        }
        let name = p
            .file
            .name
            .filter(|n| !n.trim().is_empty())
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Footage".to_owned());
        let shown = query::display_name(&view);
        let named_after_frames = bae_model::asset::has_sequence_name(&view, &shown);
        if bae_model::psd::LayerImage::from_asset(&view).is_some() {
            let styles = child(&p.item, bae_model::layer_styles::PRIM)?;
            crate::effect::delete_all(tx, &[styles, child(&p.item, "masks")?])?;
        }
        let old = query::display_name_of(tx.stage(), &p.item);
        let renames = !p.keep_name || named_after_frames;
        if renames && old != name {
            let layers = crate::layer::layers_showing(tx.stage(), std::slice::from_ref(&p.item));
            set(tx, &p.item, "name", Value::String(name.clone()))?;
            follow_name(tx, &layers, &old, &name)?;
        }
        // What the old file had and the new one does not say goes back to its
        // default (a sequence pattern, a duration of a movie …); the label stays.
        for attr in ATTRS.iter().filter(|a| **a != "label" && **a != "kind") {
            if !attrs.contains_key(*attr) {
                tx.clear_attr(&p.item, attr)?;
            }
        }
        match stored_file_rate {
            Some(rate) => set(tx, &p.item, crate::interpret::FILE_FRAME_RATE, rate)?,
            None => tx.clear_attr(&p.item, crate::interpret::FILE_FRAME_RATE)?,
        }
        if !p.keep_interpretation {
            tx.clear_attr(&p.item, "premultiply_color")?;
        }
        if !attrs.contains_key("kind") {
            set(tx, &p.item, "kind", Value::Enum("footage".into()))?;
        }
        for (attr, value) in attrs {
            set(tx, &p.item, &attr, value)?;
        }
        set(
            tx,
            &p.item,
            bae_model::asset::FILE_REVISION,
            Value::Int(tx.stage().revision() as i64 + 1),
        )?;
        for op in file.to_ops(&p.item) {
            tx.apply(op)?;
        }
        crate::source_size::resized(tx, &p.item, old_size)
    }
}
