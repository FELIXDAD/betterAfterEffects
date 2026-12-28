//! Commit the import dialog's choice in one transaction, including groups and source styles.
use crate::{
    comp::{CreateComp, CreateFolder, CreateFolderParams},
    import::{ImportFile, ImportItems, ImportParams, ReplaceFile, ReplaceFileParams},
    layer::{CreateLayer, CreateLayerParams, DeleteItems, DeleteItemsParams},
    layer_styles::{EditStyles, Operation},
    query,
    shape::CreateMask,
    util::{child, create, ensure_folder, fail, set},
};
use bae_interop_psd::import::{Before, Document, Layer, Was};
use bae_model::{
    AssetFile, Command, CommandError, LayerKind, PrimPath, PrimType, PrimView, Time, Transaction,
    Value, layer_styles as styles,
    psd::{LayerImage, LayerKey, NO_LAYER},
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

pub use bae_model::psd::ImportKind;

const LAYER_NAME: &str = "psd:layer_name";
const IGNORE_STYLES: &str = "psd:ignore_styles";

#[derive(Deserialize, JsonSchema)]
pub struct Params {
    pub file: String,
    pub document: Document,
    pub kind: ImportKind,
    pub selection: Option<LayerImage>,
    pub parent: Option<PrimPath>,
    /// Composition or Timeline drop destination.
    pub comp: Option<PrimPath>,
    pub folder: Option<String>,
    /// The footage item that becomes this footage, or gives way to this composition: the
    /// layers that show it show the composition (AE's Replace Footage ▸ With Layered Comp).
    pub replace: Option<PrimPath>,
    #[serde(default)]
    pub keep_name: bool,
    #[serde(default)]
    pub keep_interpretation: bool,
    /// In compositions copy the source style onto each instance; otherwise let the
    /// instance inherit the source style (AE's merged-styles footage).
    pub editable: bool,
    /// Single-layer footage can discard the recorded style.
    pub ignore_styles: bool,
    pub fps: f64,
    pub duration: Option<Time>,
    pub label: Option<i64>,
    pub folder_label: Option<i64>,
}
pub struct ImportPhotoshop;
impl Command for ImportPhotoshop {
    type Params = Params;
    type Output = PrimPath;
    const ID: &'static str = "item.import_photoshop";
    const TITLE: &'static str = "Import Photoshop File";
    const DESCRIPTION: &'static str = "Import a PSD/PSB as footage or a layered composition. The file-reading worker supplies the layer metadata.";
    const FILESYSTEM: bool = true;
    fn run(&self, tx: &mut Transaction<'_>, mut p: Params) -> Result<PrimPath, CommandError> {
        // A composition's own footage is new.
        let replaced = match p.kind {
            ImportKind::Footage => None,
            _ => p.replace.take(),
        };
        let stem = std::path::Path::new(&p.file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Photoshop");
        let mut parent = if let Some(parent) = &p.parent {
            tx.stage().require_prim(parent)?;
            parent.clone()
        } else {
            let assets = PrimPath::new(query::ASSETS_FOLDER).expect("valid assets path");
            ensure_folder(tx, &assets)?;
            assets
        };
        if let Some(rel) = &p.folder {
            parent = crate::import::folder_path(tx, &parent, rel, p.folder_label)?;
        }
        let (item, kind) = if p.kind == ImportKind::Footage {
            let layer = if let Some(sel) = p.selection {
                Some(
                    p.document
                        .find(sel.key)
                        .ok_or_else(|| fail("selected Photoshop layer is missing"))?,
                )
            } else {
                None
            };
            if layer.is_none() && !p.document.merged {
                return Err(fail("document has no saved composite"));
            }
            (
                footage(tx, &p, &parent, layer, p.selection, false)?,
                LayerKind::Footage,
            )
        } else {
            // The file again: "art 2" (AE).
            let items = crate::cleanup::items(tx.stage()).into_iter();
            let taken: Vec<_> = items
                .map(|i| query::display_name_of(tx.stage(), &i))
                .collect();
            let numbered = (2..).map(|n| format!("{stem} {n}"));
            let stem = std::iter::once(stem.to_owned())
                .chain(numbered)
                .find(|name| !taken.contains(name))
                .expect("a free name");
            let root = comp(tx, &p, &parent, &stem, p.document.size)?;
            let folder = CreateFolder
                .run(
                    tx,
                    CreateFolderParams {
                        name: Some(format!("{stem} {}", crate::names::localized("Layers"))),
                        parent: Some(parent),
                        label: p.folder_label,
                    },
                )?
                .path;
            stack(tx, &p, &root, &folder, &p.document.layers)?;
            (root, LayerKind::PreComp)
        };
        if let Some(replaced) = &replaced {
            crate::replace_source::replace_usages(tx, replaced, &item)?;
            let paths = vec![replaced.clone()];
            DeleteItems.run(tx, DeleteItemsParams { paths })?;
        }
        if p.folder.is_none()
            && p.replace.is_none()
            && let Some(target) = &p.comp
        {
            crate::import::add_imported_layer(tx, target, kind, &item, None)?;
        }
        Ok(item)
    }
}

/// What the footage item `item` shows of its file, read again as `document`:
/// one of the layers (known by Photoshop's id, else by its name and place), or
/// `Some(None)`, the merged picture. `None`: the file does not have it now.
/// `in_place`: [`in_place`] of all the file's items.
pub fn shown(
    document: &Document,
    item: &PrimView<'_>,
    in_place: bool,
) -> Option<Option<LayerImage>> {
    let Some(was) = LayerImage::from_asset(item) else {
        return document.merged.then_some(None);
    };
    let name = item.value(LAYER_NAME).and_then(Value::as_str);
    let int = |attr| match item.value(attr) {
        Some(Value::Int(v)) => Some(*v),
        _ => None,
    };
    let size = ["width", "height"].map(|attr| u32::try_from(int(attr)?).ok());
    let size = match size {
        [Some(width), Some(height)] if !was.canvas => Some([width, height]),
        _ => None,
    };
    // (An After Effects project has whole seconds.)
    let of = |before: &&Before| bae_model::asset::same_second(int("file:mtime"), Some(before.time));
    let before = document.before.as_ref().filter(of);
    let key = document.replacement(&Was {
        size,
        before: before.map_or(&[], |before| &before.ids),
        in_place,
        ..Was::new(was.key, name)
    })?;
    Some(Some(LayerImage { key, ..was }))
}

/// Whether `items` are where they were in their file, read again as `document`
/// ([`Document::in_place`]).
pub fn in_place(document: &Document, stage: &bae_model::Stage, items: &[PrimPath]) -> bool {
    let views: Vec<_> = items.iter().filter_map(|item| stage.prim(item)).collect();
    document.in_place(views.iter().filter_map(|item| {
        let name = item.value(LAYER_NAME).and_then(Value::as_str);
        Some((LayerImage::from_asset(item)?.key, name))
    }))
}

#[derive(Deserialize, JsonSchema)]
pub struct ReloadParams {
    pub file: String,
    /// The file as it is now, read once for all its items.
    pub document: Document,
    /// The footage items that are the file or one of its layers.
    pub items: Vec<PrimPath>,
}

/// File ▸ Reload Footage of a Photoshop file, and what BAE does itself when the
/// file changed.
pub struct ReloadPhotoshop;
impl Command for ReloadPhotoshop {
    type Params = ReloadParams;
    type Output = ();
    const ID: &'static str = "item.reload_photoshop";
    const TITLE: &'static str = "Reload Footage";
    const DESCRIPTION: &'static str = "Read a Photoshop file's footage items again (AE File > Reload Footage; also run when the file changed while BAE was in the background): each finds its layer in the file as it is now and keeps its name and interpretation. An item whose layer is gone is missing until the file has it again. One undo step for all items.";
    const FILESYSTEM: bool = true;
    fn run(&self, tx: &mut Transaction<'_>, p: ReloadParams) -> Result<(), CommandError> {
        let mut one = Params {
            file: p.file,
            document: p.document,
            kind: ImportKind::Footage,
            selection: None,
            parent: None,
            comp: None,
            folder: None,
            replace: None,
            keep_name: true,
            keep_interpretation: true,
            editable: false,
            ignore_styles: false,
            fps: 0.0,
            duration: None,
            label: None,
            folder_label: None,
        };
        let now = AssetFile::from_path(std::path::Path::new(&one.file), None, false)
            .map_err(|e| fail(format!("cannot use {}: {e}", one.file)))?;
        let in_place = in_place(&one.document, tx.stage(), &p.items);
        for item in p.items {
            let view = tx.stage().require_prim(&item)?;
            let Some(selection) = shown(&one.document, &view, in_place) else {
                // Looked for again when the file changes again. Its place in the file
                // is another layer's now.
                let by_place = LayerImage::from_asset(&view)
                    .is_some_and(|was| matches!(was.key, LayerKey::Index(_)));
                let mut values = vec![("file:size", Value::Int(now.size as i64))];
                values.extend(now.mtime_ms.map(|t| ("file:mtime", Value::Int(t))));
                if by_place {
                    values.push((LayerImage::KEY, Value::Int(!i64::from(NO_LAYER))));
                }
                let revision = Value::Int(tx.stage().revision() as i64 + 1);
                values.push((bae_model::asset::FILE_REVISION, revision));
                for (attr, value) in values {
                    set(tx, &item, attr, value)?;
                }
                continue;
            };
            // BAE says of every layer it imported whether its styles count. One of an AE
            // project has its styles and masks on the layers showing it, as AE left them.
            let ignored = view.value(IGNORE_STYLES).and_then(Value::as_bool);
            one.ignore_styles = ignored.unwrap_or(false);
            one.duration = view.value("duration").and_then(Value::as_time);
            one.replace = Some(item.clone());
            let layer = selection.and_then(|s| one.document.find(s.key));
            footage(tx, &one, &item, layer, selection, ignored.is_none())?;
        }
        Ok(())
    }
}

fn comp(
    tx: &mut Transaction<'_>,
    p: &Params,
    parent: &PrimPath,
    name: &str,
    [w, h]: [u32; 2],
) -> Result<PrimPath, CommandError> {
    let args = serde_json::from_value(
        json!({"name":name,"width":w,"height":h,"parent":parent,"fps":p.fps,"duration":p.duration}),
    )
    .map_err(|e| fail(e.to_string()))?;
    Ok(CreateComp.run(tx, args)?.path)
}
/// A footage item of the file or of one `layer` of it, new or `p.replace`.
/// `bare`: its picture alone, without the layer's styles and vector masks.
fn footage(
    tx: &mut Transaction<'_>,
    p: &Params,
    parent: &PrimPath,
    layer: Option<&Layer>,
    selection: Option<LayerImage>,
    bare: bool,
) -> Result<PrimPath, CommandError> {
    let [w, h] = if selection.is_some_and(|s| !s.canvas) {
        layer.map_or(p.document.size, |l| l.size)
    } else {
        p.document.size
    };
    let mut attrs = BTreeMap::from([
        ("width".into(), Value::Int(w.into())),
        ("height".into(), Value::Int(h.into())),
        ("has_video".into(), Value::Bool(true)),
        ("has_audio".into(), Value::Bool(false)),
        ("alpha_mode".into(), Value::Enum("straight".into())),
    ]);
    if let Some(label) = p.label {
        attrs.insert("label".into(), Value::Int(label));
    }
    if let Some(duration) = p.duration {
        attrs.insert("duration".into(), Value::Time(duration));
    }
    if let Some(l) = layer {
        attrs.insert(LAYER_NAME.into(), Value::String(l.name.clone()));
        // Type layers come in as their pixels, like AE; Layer ▸ Create ▸
        // Convert to Editable Text turns them into text from this.
        if let Some((doc, [x, y])) = &l.text {
            let [ox, oy] = if selection.is_some_and(|s| !s.canvas) {
                [f64::from(l.origin[0]), f64::from(l.origin[1])]
            } else {
                [0.0, 0.0]
            };
            attrs.insert(
                crate::text_convert::PSD_TEXT.into(),
                Value::TextDocument(Box::new(doc.clone())),
            );
            attrs.insert(
                crate::text_convert::PSD_TEXT_ORIGIN.into(),
                Value::Vec2([x - ox, y - oy]),
            );
        }
    }
    if let Some(s) = selection {
        attrs.extend(s.attributes().into_iter().map(|(k, v)| (k.into(), v)));
    }
    let file = ImportFile {
        path: p.file.clone(),
        name: layer.map(|l| l.name.clone()),
        attrs,
        folder: None,
        markers: Vec::new(),
    };
    let item = if let Some(item) = &p.replace {
        ReplaceFile.run(
            tx,
            ReplaceFileParams {
                item: item.clone(),
                file,
                keep_name: p.keep_name,
                keep_interpretation: p.keep_interpretation,
            },
        )?;
        item.clone()
    } else {
        ImportItems
            .run(
                tx,
                ImportParams {
                    precompose: false,
                    folder_label: p.folder_label,
                    parent: Some(parent.clone()),
                    comp: None,
                    create_comp: false,
                    footage_markers: None,
                    files: vec![file],
                },
            )?
            .items
            .remove(0)
    };
    if bare {
        return Ok(item);
    }
    if let (Some(layer), Some(sel)) = (layer, selection) {
        let parent = child(&item, "masks")?;
        let origin = if sel.canvas { [0, 0] } else { layer.origin };
        for (i, mask) in layer.masks.iter().enumerate() {
            ensure_folder(tx, &parent)?;
            let path = child(&parent, &format!("VectorMask{}", i + 1))?;
            create(tx, &path, PrimType::MASK, None)?;
            let mut shape = mask.shape.clone();
            for v in &mut shape.vertices {
                v[0] -= f64::from(origin[0]);
                v[1] -= f64::from(origin[1]);
            }
            set(tx, &path, "path", Value::Bezier(shape.into()))?;
            set(tx, &path, "mode", Value::Enum(mask.mode.clone()))?;
            set(tx, &path, "inverted", Value::Bool(mask.inverted))?;
        }
    }
    if selection.is_some() {
        set(tx, &item, IGNORE_STYLES, Value::Bool(p.ignore_styles))?;
    }
    if let Some(l) = layer
        && !p.ignore_styles
    {
        write_styles(tx, &item, &l.styles)?;
    }
    Ok(item)
}
fn write_styles(
    tx: &mut Transaction<'_>,
    target: &PrimPath,
    params: &BTreeMap<u32, Value>,
) -> Result<(), CommandError> {
    if params.is_empty() {
        return Ok(());
    }
    let path = child(target, styles::PRIM)?;
    create(tx, &path, PrimType::EFFECT, None)?;
    set(
        tx,
        &path,
        "match_name",
        Value::String(styles::RENDER_ID.into()),
    )?;
    set(tx, &path, "name", Value::String("Layer Styles".into()))?;
    for (&id, v) in params {
        set(tx, &path, &bae_model::effect::param_attr(id), v.clone())?;
    }
    Ok(())
}
fn stack(
    tx: &mut Transaction<'_>,
    p: &Params,
    comp_path: &PrimPath,
    folder: &PrimPath,
    layers: &[Layer],
) -> Result<(), CommandError> {
    let mut base: Option<PrimPath> = None;
    for l in layers {
        let (source, kind, origin, size) = if let Some(children) = &l.children {
            // A group's composition is as large as the document, whatever size the layers
            // keep (AE 26.2.1).
            let (origin, size) = ([0, 0], p.document.size);
            let nested = comp(tx, p, folder, &l.name, size)?;
            stack(tx, p, &nested, folder, children)?;
            (nested, LayerKind::PreComp, origin, size)
        } else {
            let canvas = p.kind == ImportKind::Composition;
            let source = footage(
                tx,
                p,
                folder,
                Some(l),
                Some(LayerImage {
                    key: l.key,
                    canvas,
                    mask: Default::default(),
                }),
                false,
            )?;
            (
                source,
                LayerKind::Footage,
                if canvas { [0, 0] } else { l.origin },
                if canvas { p.document.size } else { l.size },
            )
        };
        let mut args = CreateLayerParams::with_source(comp_path, kind, &source, Time::ZERO);
        args.name = Some(l.name.clone());
        args.position = Some([
            f64::from(origin[0]) + f64::from(size[0]) / 2.,
            f64::from(origin[1]) + f64::from(size[1]) / 2.,
        ]);
        let path = CreateLayer.run(tx, args)?.path;
        set(tx, &path, "enabled", Value::Bool(l.visible))?;
        set(tx, &path, "blend_mode", Value::Enum(l.blend.clone()))?;
        set(tx, &path, "transform:opacity", Value::Float(l.opacity))?;
        if l.clipped {
            if let Some(base) = &base {
                set(tx, &path, "psd:clip_base", Value::PrimRef(base.clone()))?;
                set(tx, &path, "track_matte", Value::Enum("alpha".into()))?;
                set(tx, &path, "track_matte_layer", Value::PrimRef(base.clone()))?;
            }
        } else {
            base = Some(path.clone());
        }
        if let Some((enabled, inverted, opacity)) = l.pixel_mask {
            let masks = child(&path, "masks")?;
            ensure_folder(tx, &masks)?;
            let pixel = child(&masks, "PhotoshopPixelMask")?;
            create(tx, &pixel, PrimType::MASK, None)?;
            set(
                tx,
                &pixel,
                "name",
                Value::String(format!("{} {}", l.name, crate::names::localized("Mask"))),
            )?;
            set(tx, &pixel, "psd:channel_mask", Value::Bool(true))?;
            if l.children.is_some() {
                let file = AssetFile::from_path(std::path::Path::new(&p.file), None, false)
                    .map_err(|e| fail(e.to_string()))?;
                for op in file.to_ops(&pixel) {
                    tx.apply(op)?;
                }
                for (k, v) in (LayerImage {
                    key: l.key,
                    canvas: false,
                    mask: Default::default(),
                })
                .attributes()
                {
                    set(tx, &pixel, k, v)?;
                }
                set(tx, &pixel, "psd:origin", Value::Vec2(origin.map(f64::from)))?;
            }
            set(
                tx,
                &pixel,
                "mode",
                Value::Enum(if enabled { "add" } else { "none" }.into()),
            )?;
            set(tx, &pixel, "inverted", Value::Bool(inverted))?;
            set(tx, &pixel, "opacity", Value::Float(opacity))?;
            set(tx, &pixel, "path", Value::Bezier(Default::default()))?;
            set(tx, &path, "psd:separate_mask", Value::Bool(true))?;
        }
        if !l.masks.is_empty() {
            set(tx, &path, "psd:separate_vectors", Value::Bool(true))?;
        }
        for m in &l.masks {
            let mut shape = m.shape.clone();
            for v in &mut shape.vertices {
                v[0] -= f64::from(origin[0]);
                v[1] -= f64::from(origin[1]);
            }
            let args = serde_json::from_value(json!({
                "layer": path, "kind": "path", "path": shape,
                "mode": m.mode, "inverted": m.inverted
            }))
            .map_err(|e| fail(e.to_string()))?;
            CreateMask.run(tx, args)?;
        }
        if !l.styles.is_empty() {
            if l.children.is_some() {
                write_styles(tx, &path, &l.styles)?;
            } else if p.editable {
                EditStyles.run(
                    tx,
                    crate::layer_styles::Params {
                        layers: vec![path],
                        operation: Operation::Convert,
                    },
                )?;
            }
        }
    }
    Ok(())
}
