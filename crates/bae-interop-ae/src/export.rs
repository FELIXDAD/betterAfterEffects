//! BAE project → interchange document: the reverse of the importer, for
//! `bridges/ae/bae-import.jsx` to rebuild the project in After Effects
//! (File ▸ Export ▸ AE Script, [`crate::jsx`]).
//!
//! - Folders, assets and comps go flat under `/folders`, `/assets`, `/comps`
//!   (BAE nests them in folder prims; the file says the folder with
//!   `ae:parentFolder`), and every reference follows them.
//! - Attributes go back to AE's words through [`crate::mapping`]: property
//!   values to `ae:` matchName paths, AE-only settings to `ae:<scripting
//!   name>`; the settings both sides share keep their names (§6); `ae:`
//!   attributes an import kept go back as they are.
//! - Key times (layer time in BAE) become comp time; NTSC comps count AE's
//!   decimal frames ([`crate::time`]).
//! - What AE has no place for is left out and listed in the report.

use bae_model::ColdSort as _;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use bae_model::{
    AttrSpec, FrameRate, PrimPath, PrimSpec, PrimTree, PrimType, Specifier, Stage, Time, Value,
};

use crate::format::{AssetEntry, Generator, Interchange, ReportItem};
use crate::mapping::{self, Conv, Layout};
use crate::names::{self, Segment};
use crate::time;

/// AE's gradient colors property: `[pos, r, g, b]` per color stop, then
/// `[pos, alpha]` per opacity stop (BAE's `colors`, Lottie's `g.k`).
pub const GRAD_COLORS: &str = "ADBE Vector Grad Colors";
/// How many of [`GRAD_COLORS`]' stops are color stops (BAE's `color_stops`).
pub const GRAD_STOPS: &str = "ae:gradientColorStops";
/// How many opacity stops follow them when the gaps' midpoints come after
/// (BAE's `opacity_stops`, see `bae_model::gradient`); 0 or missing: all
/// the rest, no midpoints.
pub const GRAD_OPACITY_STOPS: &str = "ae:gradientOpacityStops";

/// Where the exported file goes and where the project's relative paths start.
#[derive(Clone, Debug, Default)]
pub struct ExportOptions {
    /// Folder of the exported file: footage `file:relative` paths start there
    /// (bae-import.jsx looks next to the .jsx first).
    pub output_dir: Option<PathBuf>,
    /// The project folder: the start of the project's own `file:relative`.
    pub project_dir: Option<PathBuf>,
}

/// The interchange document of the whole project on `stage`.
/// The group a text animator's selectors are in, in the file (AE's "Text
/// Selectors"; the .aep reader and the AE export script write the same).
const SELECTORS: &str = "selectors";

pub fn export(stage: &Stage, options: &ExportOptions) -> Interchange {
    export_mapped(stage, options).0
}

/// [`export`], and where each BAE folder, asset and comp went in the file
/// (BAE path, file path: `/Comps/Main` → `/comps/Main`).
pub fn export_mapped(
    stage: &Stage,
    options: &ExportOptions,
) -> (Interchange, Vec<(String, String)>) {
    let mut trees = stage.flatten();
    let mut ex = Exporter {
        options: options.clone(),
        ..Exporter::default()
    };
    // Essential Graphics: what the published properties are, for their
    // attributes in AE's words and the pre-comp layers' values.
    fn index(trees: &[PrimTree], parent: &str, ex: &mut Exporter) {
        for t in trees {
            let path = format!("{parent}/{}", t.name);
            if let Some(ty) = &t.spec.prim_type {
                ex.types.insert(path.clone(), ty.as_str().to_owned());
            }
            ex.layouts.insert(path.clone(), layout_of(t));
            if t.spec
                .prim_type
                .as_ref()
                .is_some_and(|p| p.as_str() == "Asset")
                && let Some(styles) = t
                    .children
                    .iter()
                    .find(|c| c.name == bae_model::layer_styles::PRIM)
            {
                ex.source_styles.insert(path.clone(), styles.clone());
            }
            let clips = static_value(t, bae_model::asset::MODEL_CLIPS);
            if let Some(clips) = clips.and_then(Value::as_str) {
                let clips = bae_model::asset::parse_model_clips(clips);
                ex.model_clips.insert(path.clone(), clips);
            }
            index(&t.children, &path, ex);
        }
    }
    index(&trees, "", &mut ex);
    drop_unpublished(&mut trees, &ex.types);
    for comp in stage.traverse() {
        if stage.prim(&comp).is_some_and(|v| v.is_a(&PrimType::COMP)) {
            let props: HashMap<String, (String, String)> =
                bae_model::essential::properties(stage, &comp)
                    .into_iter()
                    .filter(|p| is_published(p.target.as_str(), &ex.types))
                    .map(|p| {
                        (
                            p.path.name().to_owned(),
                            (p.target.as_str().to_owned(), p.attr),
                        )
                    })
                    .collect();
            if !props.is_empty() {
                ex.essential.insert(comp.as_str().to_owned(), props);
            }
        }
    }
    ex.assign(&trees, "", None);
    ex.links.cold_sort_by_key(|a| std::cmp::Reverse(a.0.len()));

    let mut doc = Interchange::new(Generator {
        name: "bae".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    });
    if let Some(project) = ex.project.take() {
        let converted = ex.prim(&project, "Project", "/project", &Ctx::default());
        doc.prims.push(converted);
    }
    let items = std::mem::take(&mut ex.items);
    let mut groups: [(&str, Vec<PrimTree>); 3] = [
        ("folders", Vec::new()),
        ("assets", Vec::new()),
        ("comps", Vec::new()),
    ];
    for item in &items {
        let ty = item
            .tree
            .spec
            .prim_type
            .as_ref()
            .map_or("", PrimType::as_str)
            .to_owned();
        let mut ctx = Ctx::default();
        if ty == "Comp" {
            let rate = rate_of(&item.tree).unwrap_or(FrameRate::FPS_30);
            ctx.bae_rate = Some(rate);
            ctx.ae_rate = Some(time::ae_rate(rate));
        }
        let mut out = ex.prim(&item.tree, &ty, &item.path, &ctx);
        out.name = item.path.rsplit('/').next().unwrap_or_default().to_owned();
        if ty != "Comp" {
            out.children.clear();
        }
        if let Some(folder) = &item.folder {
            out.spec.attrs.insert(
                "ae:parentFolder".into(),
                AttrSpec::with_value(Value::PrimRef(prim_path(folder))),
            );
        }
        if ty == "Asset" {
            ex.asset_file(&mut out, &item.path);
        }
        let slot = match ty.as_str() {
            "Folder" => 0,
            "Asset" => 1,
            _ => 2,
        };
        groups[slot].1.push(out);
    }
    for (name, children) in groups {
        if !children.is_empty() {
            doc.prims.push(PrimTree {
                name: name.into(),
                spec: PrimSpec {
                    specifier: Specifier::Def,
                    ..PrimSpec::default()
                },
                children,
            });
        }
    }
    doc.assets = ex.manifest;
    doc.report.unsupported = ex.unsupported;
    doc.report.warnings = ex.warnings;
    doc.report.stats = Some(serde_json::json!({
        "comps": ex.stats[0], "layers": ex.stats[1], "keyframes": ex.stats[2], "properties": ex.stats[3],
    }));
    (doc, ex.links)
}

/// One folder, asset or comp of the project.
struct Item {
    /// Its path in the file (`/comps/Main`).
    path: String,
    /// Its `/folders/...` folder.
    folder: Option<String>,
    tree: PrimTree,
}

#[derive(Default)]
struct Exporter {
    options: ExportOptions,
    project: Option<PrimTree>,
    items: Vec<Item>,
    /// BAE path → file path, longest first (references follow).
    links: Vec<(String, String)>,
    taken: [HashSet<String>; 3],
    manifest: Vec<AssetEntry>,
    unsupported: Vec<ReportItem>,
    warnings: Vec<ReportItem>,
    /// comps, layers, keyframes, properties.
    stats: [u64; 4],
    /// BAE path → prim type.
    types: HashMap<String, String>,
    /// Where AE keeps the properties of text selectors and mesh layers (BAE
    /// paths).
    layouts: HashMap<String, Layout>,
    /// Comp (BAE path) → its published properties by entry name: target
    /// (BAE path) and attribute.
    essential: HashMap<String, HashMap<String, (String, String)>>,
    /// Footage (BAE path) → its layer styles, which the layers showing it
    /// show unless they have their own (a PSD layer's,
    /// `bae_model::layer_styles::source_styles`).
    source_styles: HashMap<String, PrimTree>,
    /// 3D models (BAE path) → the animations in their files.
    model_clips: HashMap<String, Vec<(String, f64)>>,
}

/// What a prim's times are relative to.
#[derive(Clone, Copy, Debug, Default)]
struct Ctx {
    bae_rate: Option<FrameRate>,
    ae_rate: Option<FrameRate>,
    /// The layer the prim belongs to: start time and stretch (key times are
    /// layer time in BAE).
    layer: Option<(Time, f64)>,
    /// The number of the animation the layer plays, of a 3D model (1 is the
    /// first).
    model_animation: Option<i64>,
}

impl Ctx {
    /// A comp time in the file.
    fn comp_time(&self, t: Time) -> Time {
        match (self.bae_rate, self.ae_rate) {
            (Some(b), Some(a)) => time::export_time(t, b, a),
            _ => t,
        }
    }

    /// A key time (layer time under a layer) in the file.
    fn key_time(&self, t: Time) -> Time {
        let t = match self.layer {
            Some((start, stretch)) => time::layer_to_comp(t, start, stretch),
            None => t,
        };
        self.comp_time(t)
    }
}

fn prim_path(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap_or_else(|_| PrimPath::root())
}

fn rate_of(tree: &PrimTree) -> Option<FrameRate> {
    match tree.spec.attrs.get("frame_rate")?.value.as_ref()? {
        Value::FrameRate(r) => Some(*r),
        _ => None,
    }
}

/// Where AE keeps a text selector's or mesh layer's properties.
fn layout_of(tree: &PrimTree) -> Layout {
    let token = |a| static_value(tree, a).and_then(Value::as_str);
    if token("kind") == Some("mesh") {
        return Layout::Mesh(mapping::mesh::number(token("mesh:shape")));
    }
    Layout::of(token("selector_type"), token("units"))
}

fn static_value<'a>(tree: &'a PrimTree, attr: &str) -> Option<&'a Value> {
    tree.spec.attrs.get(attr)?.value.as_ref()
}

/// The settings both BAE and the file call the same (interchange §6).
/// A layer's unset attributes that AE has a property or setting for, at
/// their schema default (for the layer's kind).
fn unset_layer_defaults(tree: &PrimTree, layout: Layout) -> Vec<(bae_model::AttrName, AttrSpec)> {
    let kind = static_value(tree, "kind")
        .and_then(Value::as_str)
        .unwrap_or("solid");
    bae_model::schema::attr_defs(&PrimType::LAYER)
        .into_iter()
        .filter(|d| d.kinds.is_empty() || d.kinds.contains(&kind))
        .filter(|d| !tree.spec.attrs.contains_key(d.name))
        .filter(|d| {
            property_of_attr("Layer", d.name, layout).is_some()
                || mapping::setting_of_attr("Layer", d.name).is_some()
                || shared_setting("Layer", d.name)
                // Written as the anchor point (`Exporter::prim`): AE's own
                // default is the comp's center.
                || d.name == "transform:point_of_interest"
        })
        .filter_map(|d| Some((d.name.into(), AttrSpec::with_value(d.default.to_value()?))))
        .collect()
}

/// What BAE keeps for its own viewers and panels that has no place in an
/// AE file: the comp's and a layer's marker lock, the comp's poster frame, a
/// layer's Hide Locked Masks, notes on a PSD's layer, which Illustrator file artwork is from. Left out without a report, which would stop
/// "Save as AE project".
fn kept_out_of_ae(prim_type: &str, attr: &str) -> bool {
    if attr.starts_with(bae_model::artwork::PREFIX) {
        return true;
    }
    matches!(
        (prim_type, attr),
        ("Comp", "markers_locked" | "poster_time")
            // (A layer showing its footage's styles gets a copy, `prim_in`.)
            | ("Layer", "markers_locked" | "hide_locked_masks" | bae_model::layer_styles::USE_SOURCE)
            // What a layer shows of a document: AE has none, and the user is told of that.
            | (
                "Layer",
                bae_model::document::BOARD
                    | bae_model::document::TAKE
                    | bae_model::document::CORNER
                    | bae_model::document::SIZE
            )
            // What BAE read of a PSD's layer, which AE reads from the file:
            // whether to show its styles, and a type layer's text.
            | ("Asset", "psd:ignore_styles" | "psd:text" | "psd:text_origin")
            // Where the middle of a 3D model is: a layer of it has it as its
            // Anchor Point. Where its only top node is: the layers have it. Its
            // animations, which AE finds in the file, and where BAE looks for
            // its pictures.
            | (
                "Asset",
                "model:anchor"
                    | "model:position"
                    | "model:scale"
                    | "model:orientation"
                    | "model:top_in_layer"
                    | "model:clips"
                    | "model:pictures"
            )
            // The plug-in providing an effect: AE finds it by the effect's
            // matchName. And which controls it shows, which AE asks it.
            | (
                "Effect",
                "plugin:id" | "plugin:version" | bae_model::effect::AEX_CONTROLS_ATTR
            )
    )
}

fn shared_setting(prim_type: &str, attr: &str) -> bool {
    const PROJECT: &[&str] = &[
        "bit_depth",
        "working_space",
        "linearize",
        "blend_colors_using_gamma_1",
        "time_display",
        "expression_engine",
    ];
    const FOLDER: &[&str] = &["name", "label"];
    const ASSET: &[&str] = &[
        "name",
        "label",
        "kind",
        "width",
        "height",
        "pixel_aspect",
        "frame_rate",
        "duration",
        "has_video",
        "has_audio",
        "alpha_mode",
        "premultiply_color",
        "linear_light",
        "color_space",
        "solid_color",
        "loop",
        "guides",
        "file:frame_rate",
        "sequence:first_frame",
        "sequence:pattern",
        "sequence:part",
        "file:original",
        "file:relative",
        "file:size",
        "file:mtime",
        "file:revision",
        // One layer of a PSD (`bae_model::psd`): the `.aep` writer gives AE
        // its index; a script can only import the whole file.
        "psd:layer",
        "psd:canvas",
        "psd:layer_name",
        // And one of an Illustrator or PDF file (`bae_model::art_layer`).
        "ai:layer",
        "ai:layer_name",
        "ai:layer_count",
        "ai:layer_area",
        "ai:page",
    ];
    const COMP: &[&str] = &[
        "name",
        "label",
        "width",
        "height",
        "pixel_aspect",
        "frame_rate",
        "duration",
        "display_start_time",
        "work_area_start",
        "work_area_duration",
        "bg_color",
        "motion_blur",
        "shutter_angle",
        "shutter_phase",
        "motion_blur_samples",
        "renderer",
        "preserve_frame_rate",
        "preserve_resolution",
        "guides",
    ];
    const LAYER: &[&str] = &[
        "kind",
        "name",
        "label",
        "source",
        "parent",
        "start_time",
        "in_point",
        "out_point",
        "stretch",
        "enabled",
        "audio_enabled",
        "solo",
        "shy",
        "locked",
        "guide",
        "three_d",
        "text:per_char_3d",
        "adjustment_layer",
        "collapse_transformation",
        "motion_blur",
        "time_remap_enabled",
        "blend_mode",
        "track_matte",
        "track_matte_layer",
        "auto_orient",
        "quality",
        "sampling",
        "transform:separate_dimensions",
        "environment_layer",
        "light:type",
        "light:source",
        "mesh:shape",
    ];
    const MASK: &[&str] = &[
        "name",
        "mode",
        "inverted",
        "locked",
        "color",
        "match_name",
        "enabled",
    ];
    const MARKER: &[&str] = &[
        "time",
        "duration",
        "comment",
        "chapter",
        "url",
        "frame_target",
        "cue_point_name",
        "label",
        "protected_region",
    ];
    // All of a tracker's settings: `aep::trackers` writes the ones AE has.
    const TRACKER: &[&str] = &[
        "name",
        "match_name",
        "track_type",
        "position",
        "rotation",
        "scale",
        "channel",
        "enhance",
        "enhance_radius",
        "track_fields",
        "subpixel",
        "adapt",
        "low_confidence",
        "threshold",
        "target",
        "target_property",
        "origin",
    ];
    // The rest of a stroke is AE's properties; these are the writer's to lay
    // out (`aep::paint`).
    const STROKE: &[&str] = &[
        "name",
        "enabled",
        "tool",
        "erase",
        "in_point",
        "out_point",
        "clone:lock_time",
        "timing",
        "pressure:diameter",
        "pressure:opacity",
        "pressure:flow",
        "pressure:angle",
        "pressure:roundness",
    ];
    // A pin's; its properties are kept with their keyframes.
    const PIN: &[&str] = &["match_name", "name", "pin_type", "rest"];
    const ITEM: &[&str] = &["match_name", "name", "enabled", "operator"];
    let list = match prim_type {
        "Project" => PROJECT,
        "Folder" => FOLDER,
        "Asset" => ASSET,
        "Comp" => COMP,
        "Layer" => LAYER,
        "Mask" => MASK,
        "Marker" => MARKER,
        "MotionTracker" => TRACKER,
        "PaintStroke" => STROKE,
        "PuppetPin" => PIN,
        _ => ITEM,
    };
    list.contains(&attr)
        // (The `.aep` writer has a place for it, a script has not.)
        || prim_type == "Comp" && attr.starts_with(bae_model::schema::DEFAULT_CAMERA)
}

/// The AE property of `attr` of a `prim_type` prim laid out as `layout`.
fn property_of_attr(
    prim_type: &str,
    attr: &str,
    layout: Layout,
) -> Option<&'static mapping::PropertyMap> {
    match (prim_type, layout) {
        ("TextSelector", _) => mapping::selector_property_of_attr(attr, layout),
        ("Layer", Layout::Mesh(shape)) => mapping::mesh::of(shape)
            .find(|m| m.attr == attr)
            .or_else(|| mapping::property_of_attr(prim_type, attr)),
        _ => mapping::property_of_attr(prim_type, attr),
    }
}

/// `attr` of the prim `path` in AE's words, as the file has it
/// (`ae:ADBE_Transform_Group:ADBE_Opacity`, a parameter by its own name);
/// `None` where AE has no property for it.
pub fn ae_attr(stage: &Stage, path: &PrimPath, attr: &str) -> Option<String> {
    let view = stage.prim(path)?;
    let ty = view.prim_type()?.as_str().to_owned();
    if attr.starts_with(names::PREFIX) || (ty == "Effect" && attr.starts_with("param:")) {
        return Some(attr.to_owned());
    }
    let mut own = PrimTree {
        name: String::new(),
        spec: PrimSpec::default(),
        children: Vec::new(),
    };
    for name in ["kind", "mesh:shape", "selector_type", "units"] {
        if let Some(a) = view.attr(name) {
            own.spec.attrs.insert(name.into(), a.clone());
        }
    }
    // (A camera's point of interest is its anchor point: `Exporter::prim`.)
    let attr = match attr {
        "transform:point_of_interest" => "transform:anchor_point",
        attr => attr,
    };
    let m = property_of_attr(&ty, attr, layout_of(&own))?;
    let segments: Vec<Segment> = m.ae.iter().map(|s| Segment::new(*s)).collect();
    Some(names::encode(&segments))
}

/// What a Clone Stamp stroke of an earlier version of BAE samples, relative
/// to its path: it kept where its first point does.
fn clone_offset(stroke: &PrimTree) -> Option<[f64; 2]> {
    let (Some(Value::Vec2(at)), Some(Value::Bezier(path))) = (
        static_value(stroke, "clone:position"),
        static_value(stroke, "path"),
    ) else {
        return None;
    };
    let first = path.vertices.first()?;
    Some([at[0] - first[0], at[1] - first[1]])
}

/// AE's matchName for a BAE prim that has none of its own (made in BAE).
fn match_name_of(prim_type: &str, tree: &PrimTree) -> Option<String> {
    ae_match_name(prim_type, |a| {
        static_value(tree, a)
            .and_then(Value::as_str)
            .map(str::to_owned)
    })
}

/// AE's matchName for a BAE prim type; `token` reads its enum attributes
/// (`operator`, `selector_type`).
pub fn ae_match_name(prim_type: &str, token: impl Fn(&str) -> Option<String>) -> Option<String> {
    Some(
        match prim_type {
            "Mask" => "ADBE Mask Atom",
            "MotionTracker" => "ADBE MTracker",
            "TrackPoint" => "ADBE MTracker Pt",
            "PaintStroke" => "ADBE Paint Atom",
            "PuppetPin" => match token("pin_type").as_deref() {
                Some("overlap") => "ADBE FreePin3 HghtPin Atom",
                _ => "ADBE FreePin3 PosPin Atom",
            },
            "ShapeGroup" => "ADBE Vector Group",
            "Path" => "ADBE Vector Shape - Group",
            "Rect" => "ADBE Vector Shape - Rect",
            "Ellipse" => "ADBE Vector Shape - Ellipse",
            "Star" => "ADBE Vector Shape - Star",
            "Fill" => "ADBE Vector Graphic - Fill",
            "Stroke" => "ADBE Vector Graphic - Stroke",
            "GradientFill" => "ADBE Vector Graphic - G-Fill",
            "GradientStroke" => "ADBE Vector Graphic - G-Stroke",
            "TextAnimator" => "ADBE Text Animator",
            "TextSelector" => match token("selector_type").as_deref() {
                Some("wiggly") => "ADBE Text Wiggly Selector",
                Some("expression") => "ADBE Text Expressible Selector",
                _ => "ADBE Text Selector",
            },
            "ShapeOperator" => {
                let op = token("operator")?;
                let ae = OPERATORS
                    .iter()
                    .find(|(_, t)| *t == op)
                    .map_or(op.as_str(), |(a, _)| a);
                return Some(format!("ADBE Vector Filter - {ae}"));
            }
            _ => return None,
        }
        .to_owned(),
    )
}

/// AE's shape operator suffixes and BAE's tokens (interchange §6.10).
const OPERATORS: &[(&str, &str)] = &[
    ("Merge", "merge"),
    ("Offset", "offset"),
    ("PB", "pucker_bloat"),
    ("Repeater", "repeater"),
    ("RC", "round_corners"),
    ("Trim", "trim"),
    ("Twist", "twist"),
    ("Roughen", "wiggle_paths"),
    ("Wiggler", "wiggle_transform"),
    ("Zigzag", "zig_zag"),
];

/// Whether an entry of an Essential Graphics list has something to publish:
/// `target` is there, in a layer of the comp or of another (AE lets a comp
/// publish what is in the comps in it).
fn is_published(target: &str, types: &HashMap<String, String>) -> bool {
    let is_comp = |path: &str| types.get(path).is_some_and(|t| t == "Comp");
    let mut layers = target.match_indices("/layers/");
    types.contains_key(target) && layers.any(|(at, _)| is_comp(&target[..at]))
}

/// Takes out the Essential Graphics entries whose layer, effect … was deleted
/// (AE removes them with it).
fn drop_unpublished(trees: &mut Vec<PrimTree>, types: &HashMap<String, String>) {
    trees.retain(|t| {
        let ty = t.spec.prim_type.as_ref().map(PrimType::as_str);
        match (ty, static_value(t, "target")) {
            (Some("EssentialProperty"), Some(Value::PrimRef(target))) => {
                is_published(target.as_str(), types)
            }
            (Some("EssentialProperty"), _) => false,
            _ => true,
        }
    });
    for t in trees {
        // Nothing else in a comp holds a list.
        if t.name != "layers" {
            drop_unpublished(&mut t.children, types);
        }
    }
}

/// Prim types the file has (interchange §5); others stay in BAE.
fn exportable(prim_type: &str) -> bool {
    matches!(
        prim_type,
        "Layer"
            | "Mask"
            | "Effect"
            | "Marker"
            | "ShapeGroup"
            | "Path"
            | "Rect"
            | "Ellipse"
            | "Star"
            | "Fill"
            | "Stroke"
            | "GradientFill"
            | "GradientStroke"
            | "ShapeOperator"
            | "TextAnimator"
            | "TextSelector"
            | "MotionTracker"
            | "TrackPoint"
            | "PaintStroke"
            | "PuppetPin"
            | "EssentialProperty"
            | "EssentialGroup"
            | "EssentialComment"
    )
}

impl Exporter {
    /// Pass 1: the file path of every folder, asset and comp.
    fn assign(&mut self, trees: &[PrimTree], parent: &str, folder: Option<String>) {
        for t in trees {
            let bae = format!("{parent}/{}", t.name);
            let ty = t.spec.prim_type.as_ref().map_or("", PrimType::as_str);
            let slot = match ty {
                "Project" if parent.is_empty() => {
                    self.project = Some(t.clone());
                    continue;
                }
                "Folder" => 0,
                "Asset" => 1,
                "Comp" => 2,
                _ => {
                    self.assign(&t.children, &bae, folder.clone());
                    continue;
                }
            };
            let group = ["folders", "assets", "comps"][slot];
            let name = unique(&mut self.taken[slot], &t.name);
            let path = format!("/{group}/{name}");
            self.links.push((bae.clone(), path.clone()));
            self.items.push(Item {
                path: path.clone(),
                folder: folder.clone(),
                tree: t.clone(),
            });
            if ty == "Folder" {
                self.assign(&t.children, &bae, Some(path));
            }
        }
    }

    /// The file path of a BAE path (references follow folders, assets and comps).
    fn link(&self, path: &PrimPath) -> PrimPath {
        let p = path.as_str();
        for (bae, file) in &self.links {
            if p == bae {
                return prim_path(file);
            }
            if let Some(rest) = p.strip_prefix(bae.as_str())
                && rest.starts_with('/')
            {
                return prim_path(&format!("{file}{rest}"));
            }
        }
        path.clone()
    }

    fn unsupported(&mut self, code: &str, path: &str, attr: Option<&str>, message: &str) {
        self.unsupported.push(ReportItem {
            code: code.into(),
            path: Some(path.into()),
            attr: attr.map(str::to_owned),
            message: Some(message.into()),
            ..ReportItem::default()
        });
    }

    /// One prim and (inside a comp) its descendants.
    fn prim(&mut self, tree: &PrimTree, prim_type: &str, path: &str, ctx: &Ctx) -> PrimTree {
        self.prim_in(tree, prim_type, path, ctx, false)
    }

    /// [`Exporter::prim`]; `container`: a grouping prim (`layers`, `masks` …),
    /// untyped in the file.
    fn prim_in(
        &mut self,
        tree: &PrimTree,
        prim_type: &str,
        path: &str,
        ctx: &Ctx,
        container: bool,
    ) -> PrimTree {
        let mut ctx = *ctx;
        if prim_type == "Layer" {
            let start = static_value(tree, "start_time")
                .and_then(Value::as_time)
                .unwrap_or(Time::ZERO);
            let stretch = static_value(tree, "stretch")
                .and_then(Value::as_f64)
                .unwrap_or(100.0);
            ctx.layer = Some((start, stretch));
            let source = static_value(tree, "source").and_then(Value::as_prim_ref);
            let clips = source.and_then(|s| self.model_clips.get(s.as_str()));
            let chosen = static_value(tree, "model:clip").and_then(Value::as_str);
            ctx.model_animation = clips
                .zip(chosen)
                .and_then(|(clips, chosen)| bae_model::asset::model_clip(clips, chosen))
                .map(|i| i as i64 + 1);
            self.stats[1] += 1;
        } else if prim_type == "Comp" {
            self.stats[0] += 1;
        }
        let mut attrs = bae_model::AttrMap::new();
        let aims = prim_type == "Layer"
            && matches!(
                static_value(tree, "kind").and_then(Value::as_str),
                Some("camera" | "light")
            );
        let layout = layout_of(tree);
        // A layer's unset attributes are at their default (see
        // `bae_model::schema`): AE gets them written out, as AE wrote them.
        let defaults = if prim_type == "Layer" {
            unset_layer_defaults(tree, layout)
        } else {
            Vec::new()
        };
        for (name, spec) in tree
            .spec
            .attrs
            .iter()
            .chain(defaults.iter().map(|(n, a)| (n, a)))
        {
            // A pre-comp layer's value for a published property: in AE's
            // units of that property.
            if let Some(entry) = name.strip_prefix(bae_model::essential::OVERRIDE_PREFIX) {
                // Left over from a property or a comp that is gone: AE drops
                // the value with it.
                if !self.publishes(tree, entry) {
                    continue;
                }
                match self.essential_override(tree, entry, spec, &ctx) {
                    Some(out) => {
                        attrs.insert(name.clone(), out);
                    }
                    None => self.unsupported(
                        "no_ae_equivalent",
                        path,
                        Some(name),
                        "AE has no property for this Essential Graphics entry",
                    ),
                }
                continue;
            }
            // A published property's attribute, in AE's words.
            if prim_type == "EssentialProperty" && name == "target_attr" {
                let target = match static_value(tree, "target") {
                    Some(Value::PrimRef(t)) => t.as_str().to_owned(),
                    _ => String::new(),
                };
                let attr = spec
                    .value
                    .as_ref()
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                match self.ae_attr(&target, attr) {
                    Some(ae) => {
                        attrs.insert(name.clone(), AttrSpec::with_value(Value::String(ae)));
                    }
                    None => self.unsupported(
                        "no_ae_equivalent",
                        path,
                        Some(attr),
                        "AE has no property for this Essential Graphics entry",
                    ),
                }
                continue;
            }
            // AE keeps a camera's or light's Point of Interest where other
            // layers keep the anchor point (they have none).
            let name = match (aims, name.as_str()) {
                (true, "transform:anchor_point") => continue,
                (true, "transform:point_of_interest") => "transform:anchor_point",
                // AE has the auto-orient for it (below).
                (true, "camera:type") => continue,
                _ => name,
            };
            if let Some((name, spec)) = self.attr(prim_type, name, spec, path, layout, &ctx) {
                attrs.insert(name.into(), spec);
            }
        }
        // How it is drawn, whether it says so or not.
        if aims {
            let said = |a: &str| static_value(tree, a).and_then(Value::as_str);
            let orient = bae_model::schema::auto_orient(said).to_owned();
            let orient = AttrSpec::with_value(Value::Enum(orient));
            attrs.insert("auto_orient".into(), orient);
        }
        if container {
            attrs.clear();
        }
        if !attrs.contains_key("name") && matches!(prim_type, "Folder" | "Asset" | "Comp" | "Layer")
        {
            attrs.insert(
                "name".into(),
                AttrSpec::with_value(Value::String(tree.name.replace('_', " "))),
            );
        }
        if prim_type == "PaintStroke"
            && let Some(offset) = clone_offset(tree)
        {
            let key = names::encode_names(&["ADBE Paint Properties", "ADBE Paint Clone Position"]);
            attrs.insert(key.into(), AttrSpec::with_value(Value::Vec2(offset)));
        }
        if !attrs.contains_key("match_name")
            && let Some(mn) = match_name_of(prim_type, tree)
        {
            attrs.insert("match_name".into(), AttrSpec::with_value(Value::String(mn)));
        }
        let mut children = Vec::new();
        // A text animator's selectors: in its `selectors` group, as AE has
        // them (in BAE they are the animator's own children).
        let mut selectors = Vec::new();
        // Folders and assets are flat items; a comp's prims follow it.
        if !matches!(prim_type, "Folder" | "Asset" | "Project") || container {
            for c in &tree.children {
                let cty = c.spec.prim_type.as_ref().map_or("", PrimType::as_str);
                let cpath = format!("{path}/{}", c.name);
                if cty.is_empty() || cty == "Folder" {
                    // BAE's layers / masks / effects … folders: the file's untyped containers.
                    children.push(self.prim_in(c, "", &cpath, &ctx, true));
                } else if prim_type == "TextAnimator" && cty == "TextSelector" {
                    selectors.push(self.prim(c, cty, &cpath, &ctx));
                } else if exportable(cty) {
                    children.push(self.prim(c, cty, &cpath, &ctx));
                } else {
                    self.unsupported(
                        "no_ae_equivalent",
                        &cpath,
                        None,
                        &format!("{cty} is not exported to AE"),
                    );
                }
            }
        }
        if !selectors.is_empty() {
            children.push(PrimTree {
                name: SELECTORS.to_owned(),
                spec: PrimSpec::default(),
                children: selectors,
            });
        }
        // A layer showing its footage's layer styles (a PSD layer's): a copy
        // of them, as its own.
        if prim_type == "Layer"
            && !tree
                .children
                .iter()
                .any(|c| c.name == bae_model::layer_styles::PRIM)
            && static_value(tree, bae_model::layer_styles::USE_SOURCE).and_then(Value::as_bool)
                != Some(false)
            && let Some(styles) = static_value(tree, "source")
                .and_then(Value::as_prim_ref)
                .and_then(|source| self.source_styles.get(source.as_str()))
                .cloned()
        {
            let cpath = format!("{path}/{}", styles.name);
            let ty = styles
                .spec
                .prim_type
                .as_ref()
                .map_or("Effect", PrimType::as_str)
                .to_owned();
            children.push(self.prim(&styles, &ty, &cpath, &ctx));
        }
        PrimTree {
            name: tree.name.clone(),
            spec: PrimSpec {
                specifier: Specifier::Def,
                prim_type: if container {
                    None
                } else {
                    tree.spec.prim_type.clone()
                },
                attrs,
                references: Vec::new(),
            },
            children,
        }
    }

    /// `attr` of the prim at `target` (BAE path) in AE's words.
    fn ae_attr(&self, target: &str, attr: &str) -> Option<String> {
        let ty = self.types.get(target)?;
        // A parameter, and what a media layer shows, go by the same name.
        if attr.starts_with(names::PREFIX)
            || (ty == "Effect" && attr.starts_with("param:"))
            || (ty == "Layer" && attr == "source")
        {
            return Some(attr.to_owned());
        }
        let m = property_of_attr(ty, attr, self.layout(target))?;
        let segments: Vec<Segment> = m.ae.iter().map(|s| Segment::new(*s)).collect();
        Some(names::encode(&segments))
    }

    /// Whether the comp `layer` shows publishes `entry`.
    fn publishes(&self, layer: &PrimTree, entry: &str) -> bool {
        let Some(Value::PrimRef(comp)) = static_value(layer, "source") else {
            return false;
        };
        let list = self.essential.get(comp.as_str());
        list.is_some_and(|l| l.contains_key(entry))
    }

    /// A pre-comp layer's value for its comp's published property `entry`,
    /// converted as that property is.
    fn essential_override(
        &mut self,
        layer: &PrimTree,
        entry: &str,
        spec: &AttrSpec,
        ctx: &Ctx,
    ) -> Option<AttrSpec> {
        let Some(Value::PrimRef(comp)) = static_value(layer, "source") else {
            return None;
        };
        let (target, attr) = self.essential.get(comp.as_str())?.get(entry)?.clone();
        let ty = self.types.get(&target)?.clone();
        // Stand-in names give the target's conversion.
        let layout = self.layout(&target);
        self.attr(&ty, &attr, spec, &target, layout, ctx)
            .map(|(_, out)| out)
    }

    /// The layout of the prim at `target` (BAE path).
    fn layout(&self, target: &str) -> Layout {
        self.layouts.get(target).copied().unwrap_or(Layout::Range)
    }

    /// One attribute in the file's words, or `None` when AE has no place for
    /// it; `layout`: where AE keeps the prim's.
    fn attr(
        &mut self,
        prim_type: &str,
        name: &str,
        spec: &AttrSpec,
        path: &str,
        layout: Layout,
        ctx: &Ctx,
    ) -> Option<(String, AttrSpec)> {
        // Only an expression (BAE keeps only what was set): AE's file needs
        // the value under it, the default.
        let mut under = None;
        if spec.expression.is_some() && spec.value.is_none() && spec.keyframes.is_empty() {
            under = bae_model::schema::attr_def(&PrimType::parse(prim_type), name)
                .and_then(|def| def.default.to_value())
                .map(|value| AttrSpec {
                    value: Some(value),
                    ..spec.clone()
                });
        }
        let spec = under.as_ref().unwrap_or(spec);
        // Essential Graphics: names and the template's name as they are.
        if (matches!(
            prim_type,
            "EssentialProperty" | "EssentialGroup" | "EssentialComment"
        ) && name == "name")
            || (prim_type == "Comp" && name == "essential_name")
        {
            return Some((name.to_owned(), spec.clone()));
        }
        if prim_type == "EssentialProperty" && name == "target" {
            return Some((name.to_owned(), self.property(spec, Conv::Same, ctx)));
        }
        if name == bae_model::AE_ID {
            return Some(("ae:id".to_owned(), spec.clone()));
        }
        // Where a Clone Stamp stroke of an earlier version samples: AE's is
        // relative to the path (`clone_offset`).
        if prim_type == "PaintStroke" && name == "clone:position" {
            return None;
        }
        if kept_out_of_ae(prim_type, name) {
            return None;
        }
        // The animation a 3D model plays: AE has its number.
        if prim_type == "Layer" && name == "model:clip" {
            let chosen = spec.value.as_ref().and_then(Value::as_str).unwrap_or("");
            if chosen.is_empty() {
                return None;
            }
            if let Some(number) = ctx.model_animation {
                let number = AttrSpec::with_value(Value::Int(number));
                return Some((crate::aep::MODEL_ANIMATION.to_owned(), number));
            }
        }
        if prim_type == "Layer" && name == "model:after_end" {
            // Nothing to say of the last frame that stays: AE's layer ends.
            if spec.value.as_ref().and_then(Value::as_str) != Some("loop") {
                return None;
            }
        }
        // The mask an effect keeps to (its Compositing Options).
        if prim_type == "Effect" && name == bae_model::effect::MASK_ATTR {
            return Some((name.to_owned(), self.property(spec, Conv::Same, ctx)));
        }
        // A pseudo effect's definition: written as its parameters' `pard`. What
        // a plug-in keeps besides its parameters: as it is.
        if prim_type == "Effect" && ["definition", bae_model::effect::STATE_ATTR].contains(&name) {
            return Some((name.to_owned(), spec.clone()));
        }
        // A text selector's kind is its matchName (`ae_match_name`).
        if prim_type == "TextSelector" && name == "selector_type" {
            return None;
        }
        // Constrain Proportions off: a flag on AE's property (`tdsb` bit 13,
        // read back as `<property>#unlinked`).
        if let Some(base) = name.strip_suffix("_unlinked")
            && let Some(m) = property_of_attr(prim_type, base, layout)
        {
            let on = spec.value.as_ref().and_then(Value::as_bool) == Some(true);
            return on.then(|| {
                (
                    format!("{}{}", names::encode_names(m.ae), crate::aep::UNLINKED),
                    AttrSpec::with_value(Value::Bool(true)),
                )
            });
        }
        // Kept from an AE import, or an effect parameter (param:NNNN is AE's number).
        if name.starts_with(names::PREFIX) {
            return Some((name.to_owned(), self.property(spec, Conv::Same, ctx)));
        }
        // A puppet pin's properties go by BAE's names (`aep::write::puppet`).
        if prim_type == "PuppetPin" && !matches!(name, "name" | "pin_type" | "rest") {
            return Some((name.to_owned(), self.property(spec, Conv::Same, ctx)));
        }
        // Effect parameters: BAE's checkboxes and popups are bool / int, AE's floats.
        if prim_type == "Effect" && name.starts_with("param:") {
            let mut out = self.property(spec, Conv::Same, ctx);
            let float = |v: &mut Value| match v {
                Value::Bool(b) => *v = Value::Float(if *b { 1.0 } else { 0.0 }),
                Value::Int(i) => *v = Value::Float(*i as f64),
                _ => {}
            };
            if let Some(v) = &mut out.value {
                float(v);
            }
            for k in out.keyframes.values_mut() {
                float(&mut k.value);
            }
            return Some((name.to_owned(), out));
        }
        if let Some(m) = property_of_attr(prim_type, name, layout) {
            let segments: Vec<Segment> = m.ae.iter().map(|s| Segment::new(*s)).collect();
            let mut out = self.property(spec, m.conv, ctx);
            if !crate::import::keeps_keyframes(m) && !out.keyframes.is_empty() {
                // A discrete BAE attribute keeps one value in AE.
                out.keyframes.clear();
            }
            return Some((names::encode(&segments), out));
        }
        // Gradient colors: AE scripts can neither read nor set them, but they
        // travel under AE's name (§7 `gradient_colors`) for Lottie and for a
        // later importer that reads them.
        if matches!(prim_type, "GradientFill" | "GradientStroke") {
            match name {
                "colors" => {
                    let out = self.property(spec, Conv::Same, ctx);
                    return Some((names::encode_names(&[GRAD_COLORS]), out));
                }
                "color_stops" => {
                    let v = spec.value.clone()?;
                    return Some((GRAD_STOPS.to_owned(), AttrSpec::with_value(v)));
                }
                _ => {}
            }
        }
        if let Some(s) = mapping::setting_of_attr(prim_type, name) {
            let v = spec.value.as_ref().and_then(|v| s.export(v))?;
            return Some((s.ae.to_owned(), AttrSpec::with_value(v)));
        }
        if shared_setting(prim_type, name) {
            let value = spec
                .value
                .as_ref()
                .map(|v| self.setting(prim_type, name, v, ctx));
            return Some((
                name.to_owned(),
                AttrSpec {
                    value,
                    ..AttrSpec::default()
                },
            ));
        }
        // An option of another shape than the mesh layer's: it shows none.
        if name.starts_with("mesh:") && matches!(layout, Layout::Mesh(_)) {
            return None;
        }
        self.unsupported(
            "no_ae_equivalent",
            path,
            Some(name),
            "AE has no property or setting for this attribute",
        );
        None
    }

    /// A property value: converted values, key times in comp time, references followed.
    fn property(&mut self, spec: &AttrSpec, conv: Conv, ctx: &Ctx) -> AttrSpec {
        self.stats[3] += 1;
        let value = |ex: &Self, v: &Value| -> Value {
            let v = conv.export(v).unwrap_or_else(|| v.clone());
            ex.follow(v)
        };
        let mut out = AttrSpec {
            value: spec.value.as_ref().map(|v| value(self, v)),
            keyframes: BTreeMap::new(),
            expression: spec.expression.clone(),
        };
        for (t, k) in &spec.keyframes {
            let mut k = k.clone();
            k.value = value(self, &k.value);
            out.keyframes.insert(ctx.key_time(*t), k);
            self.stats[2] += 1;
        }
        // Animated: keyframes only (interchange §4.4).
        if !out.keyframes.is_empty() {
            out.value = None;
        }
        out
    }

    fn follow(&self, v: Value) -> Value {
        match v {
            Value::PrimRef(p) => Value::PrimRef(self.reference(&p)),
            other => other,
        }
    }

    /// Where a reference to the BAE prim at `path` points in the file:
    /// folders, assets and comps followed, a text selector in its animator's
    /// `selectors` group.
    fn reference(&self, path: &PrimPath) -> PrimPath {
        let grouped = (self.types.get(path.as_str()).map(String::as_str) == Some("TextSelector"))
            .then(|| {
                path.parent()?
                    .child(SELECTORS)
                    .ok()?
                    .child(path.name())
                    .ok()
            })
            .flatten();
        self.link(grouped.as_ref().unwrap_or(path))
    }

    /// A shared setting: references followed, times and rates as AE counts them.
    fn setting(&self, prim_type: &str, name: &str, v: &Value, ctx: &Ctx) -> Value {
        match v {
            Value::PrimRef(p) => Value::PrimRef(self.reference(p)),
            Value::FrameRate(r) => Value::FrameRate(time::ae_rate(*r)),
            Value::Time(t) if prim_type == "Marker" && name == "time" => {
                Value::Time(ctx.key_time(*t))
            }
            Value::Time(t) if prim_type == "Marker" && name == "duration" => {
                let stretch = ctx.layer.map_or(100.0, |(_, s)| s).abs();
                Value::Time(Time((t.0 as f64 * stretch / 100.0).round() as i64))
            }
            Value::Time(t) if matches!(prim_type, "Comp" | "Layer" | "PaintStroke") => {
                Value::Time(ctx.comp_time(*t))
            }
            other => other.clone(),
        }
    }

    /// Footage files: `file:relative` from the output folder, and the manifest.
    fn asset_file(&mut self, asset: &mut PrimTree, path: &str) {
        let attr = |a: &str| {
            static_value(asset, a)
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        // (Solids and placeholders have none.)
        let kind = attr("kind").unwrap_or_default();
        if !["footage", "sequence", "vector", "model", "data"].contains(&&*kind) {
            return;
        }
        // The project may only name it, or say where it is from itself.
        let original = attr("file:original").map(|o| bae_model::asset::shown(&o).into_owned());
        let known = original
            .clone()
            .filter(|o| bae_model::asset::is_absolute(o));
        let beside = || {
            let base = self.options.project_dir.as_ref()?;
            let path = bae_model::asset::join_relative(base, &attr("file:relative")?);
            path.is_file().then(|| slashes(&path))
        };
        let file = known.or_else(beside).or(original);
        if let Some(file) = &file {
            asset.spec.attrs.insert(
                "file:original".into(),
                AttrSpec::with_value(Value::String(file.clone())),
            );
        }
        let Some(absolute) = file.map(PathBuf::from) else {
            self.warnings.push(ReportItem {
                code: "missing_footage".into(),
                path: Some(path.into()),
                message: Some("the asset has no file".into()),
                ..ReportItem::default()
            });
            return;
        };
        let relative = self
            .options
            .output_dir
            .as_deref()
            .and_then(|dir| relative_path(dir, &absolute));
        match &relative {
            Some(rel) => {
                let rel = AttrSpec::with_value(Value::String(rel.clone()));
                asset.spec.attrs.insert("file:relative".into(), rel);
            }
            // Not the one from the project.
            None => {
                asset.spec.attrs.remove("file:relative");
            }
        }
        self.manifest.push(AssetEntry {
            prim: path.into(),
            path_absolute: Some(slashes(&absolute)),
            path_relative: relative,
            missing: !absolute.exists(),
            ..AssetEntry::default()
        });
    }
}

/// `name`, or `name_2`, `name_3` … when it is taken.
fn unique(taken: &mut HashSet<String>, name: &str) -> String {
    let mut n = 1;
    let mut out = name.to_owned();
    while !taken.insert(out.clone()) {
        n += 1;
        out = format!("{name}_{n}");
    }
    out
}

fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// `to` relative to the directory `from` (`/`-separated); `None` across
/// drives or when either is relative.
fn relative_path(from: &Path, to: &Path) -> Option<String> {
    if !from.is_absolute() || !to.is_absolute() {
        return None;
    }
    let a: Vec<Component<'_>> = from.components().collect();
    let b: Vec<Component<'_>> = to.components().collect();
    if a.first() != b.first() {
        return None;
    }
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..a.len() {
        parts.push("..".into());
    }
    for c in &b[common..] {
        parts.push(c.as_os_str().to_string_lossy().into_owned());
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {

    /// A plug-in effect names its plug-in (`plugin:id`, `plugin:version`):
    /// AE finds the plug-in by the effect's matchName, so they stay out of
    /// the project without making it unsavable.
    #[test]
    fn a_plugin_effects_provider_is_left_to_its_match_name() {
        assert!(kept_out_of_ae("Effect", "plugin:id"));
        assert!(kept_out_of_ae("Effect", "plugin:version"));
        assert!(kept_out_of_ae("Effect", "aex:controls"));
        assert!(kept_out_of_ae("Fill", bae_model::artwork::FROM));
        assert!(!kept_out_of_ae("Effect", "state"));
        assert!(!kept_out_of_ae("Effect", "param:0050"));
        assert!(!kept_out_of_ae("Layer", "plugin:id"));
    }

    use super::*;

    /// An absolute path on this platform ("/a" is not one on Windows).
    fn abs(path: &str) -> PathBuf {
        PathBuf::from(if cfg!(windows) {
            format!("C:{path}")
        } else {
            path.to_owned()
        })
    }

    #[test]
    fn relative_paths() {
        let r = relative_path(&abs("/a/b/out"), &abs("/a/b/media/clip.mov"));
        assert_eq!(r.as_deref(), Some("../media/clip.mov"));
        assert_eq!(
            relative_path(&abs("/a"), &abs("/a/x.png")).as_deref(),
            Some("x.png")
        );
        assert_eq!(relative_path(Path::new("rel"), &abs("/a")), None);
    }

    fn stage(json: serde_json::Value) -> Stage {
        let mut stage = Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        for tree in json.as_array().unwrap() {
            let tree: PrimTree = serde_json::from_value(tree.clone()).unwrap();
            let path = prim_path(&format!("/{}", tree.name));
            stage
                .transact::<_, bae_model::ModelError>(&author, "fixture", |tx| {
                    tx.apply(bae_model::Op::RestorePrim {
                        path,
                        tree,
                        index: None,
                    })
                })
                .unwrap();
        }
        stage
    }

    fn find<'a>(trees: &'a [PrimTree], path: &str) -> &'a PrimTree {
        let mut parts = path.trim_start_matches('/').split('/');
        let first = parts.next();
        let mut t = trees
            .iter()
            .find(|t| Some(t.name.as_str()) == first)
            .unwrap();
        for p in parts {
            t = t
                .children
                .iter()
                .find(|c| c.name == p)
                .unwrap_or_else(|| panic!("{p} in {path}"));
        }
        t
    }

    /// Text selectors in AE's places: a Range Selector's range in Index
    /// units, a Wiggly Selector's properties at its top level.
    #[test]
    fn text_selectors_in_ae_words() {
        let float = |v: f64| serde_json::json!({"value": {"type": "float", "value": v}});
        let token = |v: &str| serde_json::json!({"value": {"type": "enum", "value": v}});
        let st = stage(serde_json::json!([
            {"name": "comps", "prim_type": "Folder", "children": [
                {"name": "Main", "prim_type": "Comp", "children": [{"name": "layers", "children": [
                    {"name": "T", "prim_type": "Layer", "attrs": {"kind": token("text")},
                     "children": [{"name": "animators", "children": [
                        {"name": "a1", "prim_type": "TextAnimator", "children": [
                            {"name": "r", "prim_type": "TextSelector",
                             "attrs": {"units": token("index"), "end": float(3.0), "mode": token("subtract")}},
                            {"name": "w", "prim_type": "TextSelector",
                             "attrs": {"selector_type": token("wiggly"), "mode": token("subtract"),
                                       "max_amount": float(80.0)}}]}]}]}]}]}]}
        ]));
        let doc = export(&st, &ExportOptions::default());
        let attrs = |p: &str| -> Vec<String> {
            let t = find(
                &doc.prims,
                &format!("/comps/Main/layers/T/animators/a1/selectors/{p}"),
            );
            t.spec.attrs.keys().map(|n| n.to_string()).collect()
        };
        let ae = |path: &[&str]| names::encode_names(path);
        let advanced = "ADBE Text Range Advanced";
        let range = attrs("r");
        assert!(range.contains(&ae(&["ADBE Text Index End"])), "{range:?}");
        assert!(
            range.contains(&ae(&[advanced, "ADBE Text Selector Mode"])),
            "{range:?}"
        );
        let wiggly = attrs("w");
        assert!(
            wiggly.contains(&ae(&["ADBE Text Selector Mode"])),
            "{wiggly:?}"
        );
        assert!(
            wiggly.contains(&ae(&["ADBE Text Wiggly Max Amount"])),
            "{wiggly:?}"
        );
    }

    #[test]
    fn a_bae_project_in_ae_words() {
        let sec = Time::FLICKS_PER_SECOND;
        let st = stage(serde_json::json!([
            {"name": "assets", "prim_type": "Folder", "children": [
                {"name": "clip", "prim_type": "Asset", "attrs": {
                    "kind": {"value": {"type": "enum", "value": "footage"}},
                    "file:original": {"value": {"type": "string", "value": abs("/media/shots/clip.mov")}}}}]},
            {"name": "comps", "prim_type": "Folder", "children": [
                {"name": "Main", "prim_type": "Comp", "attrs": {
                    "frame_rate": {"value": {"type": "frame_rate", "value": {"num": 30000, "den": 1001}}},
                    "duration": {"value": {"type": "time", "value": 10 * sec}}},
                 "children": [{"name": "layers", "children": [
                    {"name": "Clip", "prim_type": "Layer", "attrs": {
                        "kind": {"value": {"type": "enum", "value": "footage"}},
                        "source": {"value": {"type": "prim_ref", "value": "/assets/clip"}},
                        "start_time": {"value": {"type": "time",
                            "value": FrameRate::FPS_29_97.frame_to_time(30).0}},
                        "transform:separate_dimensions": {"value": {"type": "bool", "value": false}},
                        "transform:position": {"keyframes": {
                            "0": {"value": {"type": "vec2", "value": [0.0, 0.0]}},
                            (FrameRate::FPS_29_97.frame_to_time(30).0).to_string():
                                {"value": {"type": "vec2", "value": [10.0, 0.0]}}}},
                        "bae:made_up": {"value": {"type": "float", "value": 1.0}}},
                     "children": [{"name": "contents", "children": [
                        {"name": "Rect_1", "prim_type": "Rect"}]}]}]}]}]}
        ]));
        let doc = export(
            &st,
            &ExportOptions {
                output_dir: Some(abs("/media/out")),
                project_dir: None,
            },
        );
        let comp = find(&doc.prims, "/comps/Main");
        assert_eq!(
            static_value(comp, "frame_rate"),
            Some(&Value::FrameRate(FrameRate::new(2997, 100))),
            "AE's decimal NTSC"
        );
        assert_eq!(
            static_value(comp, "ae:parentFolder"),
            Some(&Value::PrimRef(prim_path("/folders/comps")))
        );
        let layer = find(&doc.prims, "/comps/Main/layers/Clip");
        assert_eq!(
            static_value(layer, "source"),
            Some(&Value::PrimRef(prim_path("/assets/clip"))),
            "references follow the flat asset path"
        );
        let pos = &layer.spec.attrs["ae:ADBE_Transform_Group:ADBE_Position"];
        let times: Vec<i64> = pos.keyframes.keys().map(|t| t.0).collect();
        // Layer time → comp time (the layer starts at frame 30); NTSC frames at
        // AE's n / 29.97: frames 30 and 60.
        assert_eq!(times, [706_306_306, 1_412_612_613]);
        assert!(!layer.spec.attrs.contains_key("bae:made_up"));
        assert!(
            doc.report
                .unsupported
                .iter()
                .any(|u| u.attr.as_deref() == Some("bae:made_up"))
        );
        let rect = find(&doc.prims, "/comps/Main/layers/Clip/contents/Rect_1");
        assert_eq!(
            static_value(rect, "match_name").and_then(Value::as_str),
            Some("ADBE Vector Shape - Rect")
        );
        let clip = find(&doc.prims, "/assets/clip");
        assert_eq!(
            static_value(clip, "file:relative").and_then(Value::as_str),
            Some("../shots/clip.mov")
        );
        assert_eq!(doc.assets[0].prim, "/assets/clip");
    }

    /// The project names its footage `local:…` where it says how to get there from itself:
    /// AE is told the path, whatever the file is (an Illustrator file was missing in AE).
    #[test]
    fn ae_is_told_where_every_file_is() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("shot").join("Film.bae");
        let footage = tmp.path().join("shot").join("footage");
        std::fs::create_dir_all(&footage).unwrap();
        for (kind, name) in [
            ("footage", "clip.mov"),
            ("vector", "board.ai"),
            ("model", "box.glb"),
            ("data", "table.csv"),
        ] {
            let file = footage.join(name);
            std::fs::write(&file, name).unwrap();
            let text =
                |value: &str| serde_json::json!({"value": {"type": "string", "value": value}});
            let st = stage(serde_json::json!([
                {"name": "assets", "prim_type": "Folder", "children": [
                    {"name": "item", "prim_type": "Asset", "attrs": {
                        "kind": {"value": {"type": "enum", "value": kind}},
                        "file:relative": text(&format!("../footage/{name}")),
                        "file:original": text(&format!("local:0123456789abcdef/{name}"))}}]}
            ]));
            let doc = export(
                &st,
                &ExportOptions {
                    output_dir: Some(tmp.path().join("for_ae")),
                    project_dir: Some(project.clone()),
                },
            );
            let item = find(&doc.prims, "/assets/item");
            let says = |attr: &str| static_value(item, attr).and_then(Value::as_str);
            assert_eq!(says("file:original"), Some(&*slashes(&file)), "{kind}");
            let relative = format!("../shot/footage/{name}");
            assert_eq!(says("file:relative"), Some(&*relative), "{kind}");
            assert!(!doc.assets[0].missing, "{kind}");
        }
    }

    #[test]
    fn unique_names() {
        let mut taken = HashSet::new();
        assert_eq!(unique(&mut taken, "Comp_1"), "Comp_1");
        assert_eq!(unique(&mut taken, "Comp_1"), "Comp_1_2");
    }
}
