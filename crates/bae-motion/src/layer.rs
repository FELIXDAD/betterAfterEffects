//! Layer commands: `layer.create`, `layer.reorder`, `layer.duplicate`, `layer.split`,
//! `layer.trim`, `layer.set_parent`, `layer.set_attr`.

use bae_model::ColdSort as _;
use std::collections::{BTreeSet, HashMap, HashSet};

use bae_anim::glam::DVec3;
use bae_model::{
    AttrSpec, Command, CommandError, Keyframe, LayerKind, ModelError, Op, Place, PrimPath,
    PrimType, Stage, Time, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::comp::{CompSwitch, SetCompSwitch, SetCompSwitchParams};
use crate::query::{self, SOLIDS_FOLDER};
use crate::reparent::{ParentSpace, keep_in_place};
use crate::util::{
    child, composed_tree, create, ensure_folder, ensure_unlocked, fail, insert, map_refs,
    retarget_refs, set, write_attr,
};

/// Output of commands that create one layer.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LayerOutput {
    pub path: PrimPath,
}

/// Output of commands that create several layers.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LayersOutput {
    pub paths: Vec<PrimPath>,
}

/// A parametric shape added to a new shape layer (like drawing with AE's shape tools).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShapePreset {
    Rect,
    Ellipse,
    Star,
}

/// AE default label colors per layer kind (index into the label palette).
fn default_label(kind: LayerKind) -> i64 {
    match kind {
        LayerKind::Shape => 8,
        LayerKind::Text | LayerKind::Solid | LayerKind::Null => 1,
        LayerKind::Camera => 4,
        LayerKind::Light => 6,
        LayerKind::Adjustment => 5,
        LayerKind::PreComp => 15,
        LayerKind::Footage => 3,
        LayerKind::Audio => 7,
        // AE 26.2: new 3D shape layers get label 9.
        LayerKind::Mesh => 9,
    }
}

fn default_base_name(kind: LayerKind) -> &'static str {
    match kind {
        LayerKind::Shape => "Shape Layer",
        LayerKind::Text => "Text",
        LayerKind::Solid => "Solid",
        LayerKind::Null => "Null",
        LayerKind::Camera => "Camera",
        LayerKind::Light => "Light",
        LayerKind::Adjustment => "Adjustment Layer",
        LayerKind::PreComp => "Pre-comp",
        LayerKind::Footage => "Footage",
        LayerKind::Audio => "Audio",
        LayerKind::Mesh => "Mesh Layer",
    }
}

/// A solid item in the project's Solids folder (made on first use).
fn add_solid(
    tx: &mut Transaction<'_>,
    (folder_name, folder_label): (Option<&str>, Option<i64>),
    name: &str,
    [w, h]: [u32; 2],
    color: [f64; 4],
    pixel_aspect: f64,
) -> Result<PrimPath, CommandError> {
    let solids = PrimPath::new(SOLIDS_FOLDER).expect("valid");
    if !tx.stage().has_prim(&solids) {
        ensure_folder(tx, &solids)?;
        if let Some(name) = folder_name.filter(|n| !n.trim().is_empty()) {
            set(tx, &solids, "name", Value::String(name.to_owned()))?;
        }
        if let Some(label) = folder_label.filter(|l| (0..=16).contains(l)) {
            set(tx, &solids, "label", Value::Int(label))?;
        }
    }
    let asset = child(
        &solids,
        &query::unique_child_name(tx.stage(), &solids, name),
    )?;
    create(tx, &asset, PrimType::ASSET, None)?;
    set(tx, &asset, "name", Value::String(name.to_owned()))?;
    set(tx, &asset, "kind", Value::Enum("solid".into()))?;
    set(tx, &asset, "solid_color", Value::Color(color))?;
    set(tx, &asset, "width", Value::Int(i64::from(w)))?;
    set(tx, &asset, "height", Value::Int(i64::from(h)))?;
    if pixel_aspect != 1.0 {
        set(tx, &asset, "pixel_aspect", Value::Float(pixel_aspect))?;
    }
    Ok(asset)
}

// ---------------------------------------------------------------------------

pub struct CreateLayer;

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
pub struct NewLayerDefaults {
    /// Comp time (flicks) where the layer starts: its start time and in point (default 0).
    #[serde(default)]
    pub start: Option<Time>,
    /// Label color index (default AE's per kind; the UI passes the
    /// Preferences > Labels default).
    #[serde(default)]
    pub label: Option<i64>,
    /// Initial duration of synthetic layers in flicks.
    #[serde(default)]
    pub duration: Option<Time>,
    /// Separate the final initial position into its component properties.
    #[serde(default)]
    pub separate_position: bool,
    /// A footage layer copies its file's markers (default on: AE's Create
    /// Layer Markers from Footage XMP Metadata).
    #[serde(default)]
    pub footage_markers: Option<bool>,
}

impl NewLayerDefaults {
    pub(crate) fn split_position(
        self,
        tx: &mut Transaction<'_>,
        layer: &PrimPath,
    ) -> Result<(), CommandError> {
        if self.separate_position {
            crate::dimensions::SeparateDimensions.run(
                tx,
                crate::dimensions::SeparateDimensionsParams {
                    layers: vec![layer.clone()],
                    separated: Some(true),
                },
            )?;
        }
        Ok(())
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct CreateLayerParams {
    /// The comp to add the layer to.
    pub comp: PrimPath,
    /// shape, text, solid, null, camera, light, adjustment, pre_comp, footage or audio.
    pub kind: LayerKind,
    /// Display name (default AE-style: "Shape Layer 1", "Solid 1", the text, the source name …).
    #[serde(default)]
    pub name: Option<String>,
    /// Comp (pre_comp) or Asset (footage, audio) providing the content; required for those kinds.
    #[serde(default)]
    pub source: Option<PrimPath>,
    /// Position in the layer stack, 0 = top (default 0, like AE).
    #[serde(default)]
    pub index: Option<usize>,
    /// Solid color, shape fill or text fill, straight RGBA 0–1; a null's is
    /// its solid's.
    #[serde(default)]
    pub color: Option<[f64; 4]>,
    /// Solid size in pixels (default the comp size; a null's 100 x 100).
    #[serde(default)]
    pub size: Option<[u32; 2]>,
    /// Display name assigned only when this layer creates the solids folder.
    #[serde(default)]
    pub solids_folder_name: Option<String>,
    /// Label assigned when creating that folder.
    #[serde(default)]
    pub solids_folder_label: Option<i64>,
    /// Solid pixel aspect ratio (default the comp's).
    #[serde(default)]
    pub pixel_aspect: Option<f64>,
    /// Text layers: the text (default "Text").
    #[serde(default)]
    pub text: Option<String>,
    /// Text layers: font size in pixels (default 72).
    #[serde(default)]
    pub font_size: Option<f64>,
    /// Shape layers: add a rectangle, ellipse or star with a fill.
    #[serde(default)]
    pub shape: Option<ShapePreset>,
    /// Position in comp pixels (default the comp center).
    #[serde(default)]
    pub position: Option<[f64; 2]>,
    #[serde(flatten)]
    pub defaults: NewLayerDefaults,
    /// Camera layers: Camera Settings (type, zoom, depth of field …).
    #[serde(default)]
    pub camera: Option<crate::camera::CameraSettings>,
    /// Light layers: Light Settings (type, color, intensity …).
    #[serde(default)]
    pub light: Option<crate::camera::LightSettings>,
    /// Camera and light layers: position in comp space (default `zoom` in
    /// front of `position`, or the light's AE place).
    #[serde(default)]
    pub position_3d: Option<[f64; 3]>,
    /// Camera and light layers: point of interest (default `position` at z = 0).
    #[serde(default)]
    pub point_of_interest: Option<[f64; 3]>,
}

impl CreateLayerParams {
    /// A layer of `kind` in `comp` showing `source` (a comp or an asset),
    /// starting at comp time `start`; everything else default.
    pub fn with_source(comp: &PrimPath, kind: LayerKind, source: &PrimPath, start: Time) -> Self {
        CreateLayerParams {
            comp: comp.clone(),
            kind,
            name: None,
            source: Some(source.clone()),
            index: None,
            color: None,
            size: None,
            solids_folder_name: None,
            solids_folder_label: None,
            pixel_aspect: None,
            text: None,
            font_size: None,
            shape: None,
            position: None,
            defaults: NewLayerDefaults {
                start: Some(start),
                ..Default::default()
            },
            camera: None,
            light: None,
            position_3d: None,
            point_of_interest: None,
        }
    }
}

pub(crate) fn source_size_and_duration(
    stage: &Stage,
    source: &PrimPath,
) -> Option<([f64; 2], Option<Time>)> {
    if let Some(info) = query::comp_info(stage, source) {
        return Some((
            [f64::from(info.width), f64::from(info.height)],
            Some(info.duration),
        ));
    }
    // (A still, as large as its artboard.)
    if let Some(shown) = bae_model::document::shown(stage, source, None) {
        return Some((shown.size, None));
    }
    let view = stage.prim(source)?;
    if !view.is_a(&PrimType::ASSET) {
        return None;
    }
    let num = |a: &str| query::static_value(&view, a).and_then(|v| v.as_f64());
    let size = [num("width").unwrap_or(0.0), num("height").unwrap_or(0.0)];
    let duration = bae_model::asset::item_duration(&view).filter(|d| d.0 > 0);
    Some((size, duration))
}

impl Command for CreateLayer {
    type Params = CreateLayerParams;
    type Output = LayerOutput;
    const ID: &'static str = "layer.create";
    const TITLE: &'static str = "New Layer";
    const DESCRIPTION: &'static str = "Add a layer to a comp (shape, text, solid, null, camera, light, adjustment, pre-comp, footage) with AE defaults: on top, anchored at its center and centered in the comp.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayerOutput, CommandError> {
        let info = query::comp_info(tx.stage(), &p.comp)
            .ok_or_else(|| fail(format!("{} is not a comp", p.comp)))?;
        let folder = query::layers_folder(&p.comp);
        if !tx.stage().has_prim(&folder) {
            create(tx, &folder, PrimType::FOLDER, None)?;
        }
        // Footage without a picture is an audio layer (AE): as footage it
        // would show colour bars.
        let kind = match (p.kind, &p.source) {
            (LayerKind::Footage, Some(source))
                if crate::replace_source::kind_for_item(tx.stage(), source)
                    == Some(LayerKind::Audio) =>
            {
                LayerKind::Audio
            }
            (kind, _) => kind,
        };
        let needs_source = matches!(
            kind,
            LayerKind::PreComp | LayerKind::Footage | LayerKind::Audio
        );
        let source_info = match &p.source {
            Some(src) => Some(
                source_size_and_duration(tx.stage(), src)
                    .ok_or_else(|| fail(format!("{src} is not a comp or an asset")))?,
            ),
            None if needs_source => {
                return Err(fail(format!("{} layers need a source", kind.as_str())));
            }
            None => None,
        };
        if let (LayerKind::PreComp, Some(src)) = (kind, &p.source) {
            if query::comp_info(tx.stage(), src).is_none() {
                return Err(fail("a pre-comp layer's source must be another comp"));
            }
            if query::would_nest_recursively(tx.stage(), &p.comp, src) {
                return Err(fail("a composition cannot contain itself"));
            }
        }
        let name = match p.name.filter(|n| !n.trim().is_empty()) {
            Some(n) => n,
            None => match (kind, &p.source, &p.text) {
                (LayerKind::Text, _, Some(t)) if !t.trim().is_empty() => t
                    .lines()
                    .next()
                    .unwrap_or(crate::names::localized("Text"))
                    .chars()
                    .take(64)
                    .collect(),
                (_, Some(src), _) => query::display_name_of(tx.stage(), src),
                _ => crate::names::next_numbered(
                    tx,
                    &folder,
                    crate::names::localized(default_base_name(kind)),
                ),
            },
        };
        let path = child(
            &folder,
            &query::unique_child_name(tx.stage(), &folder, &name),
        )?;
        let index = p.index.unwrap_or(0);
        let count = query::comp_layers(tx.stage(), &p.comp).len();
        tx.within(&p.comp, "index", index as f64, [0.0, count as f64]);
        let siblings = tx
            .stage()
            .sublayer(tx.target())
            .map_or(0, |s| s.children(&folder).len());
        let solo = query::soloed_groups(tx.stage(), &p.comp).contains(&kind.solo_group());
        create(tx, &path, PrimType::LAYER, Some(index.min(siblings)))?;
        tx.place_child(&path, Place::At(index));
        set(tx, &path, "kind", Value::Enum(kind.as_str().to_owned()))?;
        // (AE 26.2.1: else it would not be seen.)
        if solo {
            set(tx, &path, "solo", Value::Bool(true))?;
        }
        set(tx, &path, "name", Value::String(name.clone()))?;
        // A layer has its item's color (AE 26.2.1), where the item was given one.
        let items = || {
            let label = tx.stage().prim(p.source.as_ref()?)?.value("label").cloned();
            label?.as_f64().map(|l| l as i64)
        };
        let label = items()
            .or(p.defaults.label)
            .filter(|l| (0..=16).contains(l))
            .unwrap_or(default_label(kind));
        set(tx, &path, "label", Value::Int(label))?;
        let start = p.defaults.start.unwrap_or(Time::ZERO);
        if start != Time::ZERO {
            set(tx, &path, "start_time", Value::Time(start))?;
            set(tx, &path, "in_point", Value::Time(start))?;
        }

        let (w, h) = (f64::from(info.width), f64::from(info.height));
        let pos = p.position.unwrap_or([w / 2.0, h / 2.0]);
        let mut anchor = [0.0, 0.0];
        let mut position = [pos[0], pos[1], 0.0];

        match kind {
            // AE 26's parametric meshes are always 3D (the shape is set by
            // `layer.create_mesh`).
            LayerKind::Mesh => {
                set(tx, &path, "three_d", Value::Bool(true))?;
            }
            LayerKind::Solid | LayerKind::Adjustment if p.source.is_some() => {
                // An existing solid item (dragged from the project panel).
                let (size, _) = source_info.expect("checked above");
                set(
                    tx,
                    &path,
                    "source",
                    Value::PrimRef(p.source.clone().expect("some")),
                )?;
                anchor = [size[0] / 2.0, size[1] / 2.0];
                if kind == LayerKind::Adjustment {
                    set(tx, &path, "adjustment_layer", Value::Bool(true))?;
                }
            }
            LayerKind::Solid | LayerKind::Adjustment => {
                let [sw, sh] = p.size.unwrap_or([info.width, info.height]);
                if sw == 0 || sh == 0 {
                    return Err(fail("solid size must be positive"));
                }
                let color = p.color.unwrap_or(if kind == LayerKind::Adjustment {
                    [1.0, 1.0, 1.0, 1.0]
                } else {
                    [0.5, 0.5, 0.5, 1.0]
                });
                let par = p.pixel_aspect.unwrap_or(info.pixel_aspect);
                if !(par.is_finite() && (0.01..=100.0).contains(&par)) {
                    return Err(fail("pixel aspect ratio must be between 0.01 and 100"));
                }
                let folder = (p.solids_folder_name.as_deref(), p.solids_folder_label);
                let asset = add_solid(tx, folder, &name, [sw, sh], color, par)?;
                set(tx, &asset, "label", Value::Int(label))?;
                set(tx, &path, "source", Value::PrimRef(asset))?;
                anchor = [f64::from(sw) / 2.0, f64::from(sh) / 2.0];
                if kind == LayerKind::Adjustment {
                    set(tx, &path, "adjustment_layer", Value::Bool(true))?;
                }
            }
            LayerKind::PreComp | LayerKind::Footage | LayerKind::Audio => {
                let src = p.source.as_ref().expect("checked above");
                let (size, duration) = source_info.expect("checked above");
                // A 3D model (AE's model layers): 3D, the model's origin at the
                // comp centre and the Anchor Point on its box centre (AE 26).
                let model = matches!(
                    tx.stage().prim(src).and_then(|v| query::static_value(&v, "kind")),
                    Some(Value::Enum(k)) if k == "model"
                );
                set(tx, &path, "source", Value::PrimRef(src.clone()))?;
                // Data footage: a data layer with the file's values (AE).
                crate::data::add_streams(tx, &path, src)?;
                // The file's markers (a footage item's, not a comp's: AE).
                if p.defaults.footage_markers != Some(false)
                    && tx
                        .stage()
                        .prim(src)
                        .is_some_and(|v| v.is_a(&PrimType::ASSET))
                {
                    crate::markers::copy_source_markers(tx, &path, src)?;
                }
                anchor = if model {
                    [0.0, 0.0]
                } else {
                    [size[0] / 2.0, size[1] / 2.0]
                };
                if model {
                    set(tx, &path, "three_d", Value::Bool(true))?;
                    if let Some(Value::Vec3(a)) = tx
                        .stage()
                        .prim(src)
                        .and_then(|v| query::static_value(&v, "model:anchor"))
                    {
                        set(tx, &path, "transform:anchor_point", Value::Vec3(a))?;
                        position = [pos[0] + a[0], pos[1] + a[1], a[2]];
                    }
                    // The file's only top node is the layer's own transform.
                    let node = |tx: &Transaction<'_>, name: &str| {
                        let item = tx.stage().prim(src)?;
                        match query::static_value(&item, name) {
                            Some(Value::Vec3(v)) => Some(v),
                            _ => None,
                        }
                    };
                    if let Some(p) = node(tx, "model:position") {
                        position = [pos[0] + p[0], pos[1] + p[1], p[2]];
                    }
                    if let Some(s) = node(tx, "model:scale") {
                        set(tx, &path, "transform:scale", Value::Vec3(s))?;
                    }
                    if let Some(o) = node(tx, "model:orientation") {
                        set(tx, &path, "transform:orientation", Value::Vec3(o))?;
                    }
                }
                if let Some(d) = duration {
                    let (first, end) = if matches!(kind, LayerKind::Footage | LayerKind::Audio) {
                        query::footage_range(tx.stage(), src, d)
                    } else {
                        (Time::ZERO, d)
                    };
                    if first != Time::ZERO {
                        set(tx, &path, "start_time", Value::Time(start - first))?;
                        set(tx, &path, "in_point", Value::Time(start))?;
                    }
                    set(tx, &path, "out_point", Value::Time(start + (end - first)))?;
                }
            }
            LayerKind::Null => {
                // AE 26: a 100x100 null anchored at its top-left corner, at 0%
                // opacity (docs/reference/ae/interaction/layers-timeline-dnd),
                // backed by a white 100x100 solid named like it in Solids
                // (its `source` in expressions: "Null 1" after a rename too).
                set(tx, &path, "transform:opacity", Value::Float(0.0))?;
                let asset = add_solid(
                    tx,
                    (p.solids_folder_name.as_deref(), p.solids_folder_label),
                    &name,
                    p.size.unwrap_or([100, 100]),
                    p.color.unwrap_or([1.0; 4]),
                    info.pixel_aspect,
                )?;
                set(tx, &asset, "label", Value::Int(label))?;
                set(tx, &path, "source", Value::PrimRef(asset))?;
            }
            LayerKind::Text => {
                let text = p.text.clone().filter(|t| !t.is_empty()).unwrap_or(name);
                let mut doc = crate::text::new_document(text, p.font_size.unwrap_or(72.0));
                if let Some(c) = p.color {
                    doc.style.fill_color = c;
                }
                set(tx, &path, "text:source", Value::TextDocument(Box::new(doc)))?;
            }
            LayerKind::Shape => {
                if let Some(preset) = p.shape {
                    let color = p.color.unwrap_or([0.85, 0.2, 0.2, 1.0]);
                    let side = (w.min(h) / 3.0).round().max(1.0);
                    add_shape(tx, &path, preset, side, color)?;
                }
            }
            LayerKind::Camera | LayerKind::Light => {
                set(tx, &path, "three_d", Value::Bool(true))?;
                let zoom = bae_anim::default_camera_zoom(info.width, info.pixel_aspect);
                position = [pos[0], pos[1], -zoom];
                if kind == LayerKind::Camera {
                    set(tx, &path, "camera:zoom", Value::Float(zoom))?;
                    set(tx, &path, "camera:focus_distance", Value::Float(zoom))?;
                    if let Some(c) = &p.camera {
                        for (attr, value) in c.attrs()? {
                            set(tx, &path, attr, value)?;
                        }
                        // The camera stands `zoom` in front of the comp (AE).
                        if let Some(z) = c.zoom {
                            position = [pos[0], pos[1], -z];
                        }
                    }
                } else {
                    if let Some(l) = &p.light {
                        for (attr, value) in l.attrs()? {
                            set(tx, &path, attr, value)?;
                        }
                    }
                    // AE 26 puts a new light up and to the right of the comp
                    // center, aiming at it: [cx + 80, cy - 80, -666.67].
                    if p.position.is_none() {
                        position = [pos[0] + 80.0, pos[1] - 80.0, -2000.0 / 3.0];
                    }
                }
                if let Some(p3) = p.position_3d {
                    position = p3;
                }
                let poi = p.point_of_interest.unwrap_or([pos[0], pos[1], 0.0]);
                set(tx, &path, "transform:point_of_interest", Value::Vec3(poi))?;
            }
        }
        if anchor != [0.0, 0.0] {
            set(
                tx,
                &path,
                "transform:anchor_point",
                Value::Vec3([anchor[0], anchor[1], 0.0]),
            )?;
        }
        set(tx, &path, "transform:position", Value::Vec3(position))?;
        if !needs_source && let Some(duration) = p.defaults.duration {
            if duration <= Time::ZERO {
                return Err(fail("duration must be positive"));
            }
            set(
                tx,
                &path,
                "out_point",
                Value::Time(start.saturating_add(duration)),
            )?;
        }
        p.defaults.split_position(tx, &path)?;
        Ok(LayerOutput { path })
    }
}

/// `layer.create_mesh`: AE 26's Layer > New > 3D Shape (Cube, Sphere, Plane,
/// Torus, Cone, Cylinder): a parametric mesh layer named "<Shape> Mesh Layer
/// N", centred in the comp, with AE's default Mesh Options.
pub struct CreateMesh;

/// AE 26's 3D shapes and their layer names.
pub const MESH_SHAPES: [(&str, &str); 6] = [
    ("cube", "Cube Mesh Layer"),
    ("sphere", "Sphere Mesh Layer"),
    ("plane", "Plane Mesh Layer"),
    ("torus", "Torus Mesh Layer"),
    ("cone", "Cone Mesh Layer"),
    ("cylinder", "Cylinder Mesh Layer"),
];

#[derive(Deserialize, JsonSchema)]
pub struct CreateMeshParams {
    pub comp: PrimPath,
    /// cube, sphere, plane, torus, cone or cylinder.
    pub shape: String,
    /// Position in the layer stack, 0 = top (default 0).
    #[serde(default)]
    pub index: Option<usize>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(flatten)]
    pub defaults: NewLayerDefaults,
}

impl Command for CreateMesh {
    type Params = CreateMeshParams;
    type Output = LayerOutput;
    const ID: &'static str = "layer.create_mesh";
    const TITLE: &'static str = "New 3D Shape";
    const DESCRIPTION: &'static str = "AE 26 Layer > New > 3D Shape: a parametric mesh layer (cube, sphere, plane, torus, cone or cylinder) at the comp centre with AE's default Mesh Options (mesh:width, mesh:radius … attributes); the comp switches to the Advanced 3D renderer, as in AE.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayerOutput, CommandError> {
        let Some((shape, base)) = MESH_SHAPES.iter().find(|(s, _)| *s == p.shape) else {
            return Err(fail(format!("{}: not a 3D shape", p.shape)));
        };
        let name = match p.name.filter(|n| !n.trim().is_empty()) {
            Some(n) => n,
            None => crate::names::next_numbered(
                tx,
                &query::layers_folder(&p.comp),
                crate::names::localized(base),
            ),
        };
        let mut params: CreateLayerParams = serde_json::from_value(serde_json::json!({
            "comp": p.comp, "kind": "mesh", "name": name, "index": p.index,
        }))
        .map_err(|e| fail(e.to_string()))?;
        params.defaults = p.defaults;
        let out = CreateLayer.run(tx, params)?;
        set(
            tx,
            &out.path,
            "mesh:shape",
            Value::Enum((*shape).to_owned()),
        )?;
        // AE switches the comp to the Advanced 3D renderer: only it draws
        // 3D shapes.
        let advanced = tx
            .stage()
            .prim(&p.comp)
            .and_then(|v| query::static_value(&v, "renderer"))
            .is_some_and(|v| v.as_str() == Some("advanced_3d"));
        if !advanced {
            set(tx, &p.comp, "renderer", Value::Enum("advanced_3d".into()))?;
        }
        Ok(out)
    }
}

/// `layer.create_many`: several new layers in one undo step (AE's Create
/// Cameras / Lights from 3D Model make one layer per camera or light).
pub struct CreateLayers;

#[derive(Deserialize, JsonSchema)]
pub struct CreateLayersParams {
    /// Each as `layer.create` takes it, created in order.
    pub layers: Vec<CreateLayerParams>,
}

impl Command for CreateLayers {
    type Params = CreateLayersParams;
    type Output = LayersOutput;
    const ID: &'static str = "layer.create_many";
    const TITLE: &'static str = "New Layers";
    const DESCRIPTION: &'static str = "Add several layers in one step; each item takes the parameters of `layer.create` (comp, kind, name, index …) and is created in order.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        if p.layers.is_empty() {
            return Err(fail("no layers to create"));
        }
        let mut paths = Vec::new();
        for layer in p.layers {
            paths.push(CreateLayer.run(tx, layer)?.path);
        }
        Ok(LayersOutput { paths })
    }
}

fn add_shape(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    preset: ShapePreset,
    side: f64,
    color: [f64; 4],
) -> Result<(), CommandError> {
    let (group_base, path_base, ty) = match preset {
        ShapePreset::Rect => ("Rectangle", "Rectangle Path", PrimType::RECT),
        ShapePreset::Ellipse => ("Ellipse", "Ellipse Path", PrimType::ELLIPSE),
        ShapePreset::Star => ("Polystar", "Polystar Path", PrimType::STAR),
    };
    // Paths keep the English names; the names follow the UI language (AE).
    let named = |base: &'static str| format!("{} 1", crate::names::localized(base));
    let contents = child(layer, query::CONTENTS)?;
    create(tx, &contents, PrimType::FOLDER, None)?;
    let group = child(&contents, &query::sanitize_name(&format!("{group_base} 1")))?;
    create(tx, &group, PrimType::SHAPE_GROUP, None)?;
    set(tx, &group, "name", Value::String(named(group_base)))?;
    let inner = child(&group, query::CONTENTS)?;
    create(tx, &inner, PrimType::FOLDER, None)?;
    let shape = child(&inner, &query::sanitize_name(&format!("{path_base} 1")))?;
    create(tx, &shape, ty.clone(), None)?;
    set(tx, &shape, "name", Value::String(named(path_base)))?;
    if ty == PrimType::STAR {
        set(tx, &shape, "outer_radius", Value::Float(side / 2.0))?;
        set(tx, &shape, "inner_radius", Value::Float(side / 4.0))?;
    } else {
        set(tx, &shape, "size", Value::Vec2([side, side]))?;
    }
    let fill = child(&inner, "Fill_1")?;
    create(tx, &fill, PrimType::FILL, None)?;
    set(tx, &fill, "name", Value::String(named("Fill")))?;
    set(tx, &fill, "color", Value::Color(color))?;
    Ok(())
}

// ---------------------------------------------------------------------------

/// Check that every path is a layer of one comp; returns the comp.
fn same_comp(stage: &Stage, layers: &[PrimPath]) -> Result<PrimPath, CommandError> {
    let mut comp: Option<PrimPath> = None;
    for l in layers {
        if !query::is_layer(stage, l) {
            return Err(fail(format!("{l} is not a layer")));
        }
        let c =
            query::owning_comp(stage, l).ok_or_else(|| fail(format!("{l} is not in a comp")))?;
        match &comp {
            Some(prev) if prev != &c => return Err(fail("layers must belong to the same comp")),
            _ => comp = Some(c),
        }
    }
    comp.ok_or_else(|| fail("no layers given"))
}

/// Reorder the specs under `folder` in every local sublayer so that the composed
/// order follows `order` (paths not in `order` keep their relative order at the end).
pub(crate) fn apply_order(
    tx: &mut Transaction<'_>,
    folder: &PrimPath,
    order: &[PrimPath],
) -> Result<(), CommandError> {
    tx.order_children(folder, order);
    let stack: Vec<_> = tx.stage().layer_stack().to_vec();
    for id in stack {
        let Some(layer) = tx.stage().sublayer(&id) else {
            continue;
        };
        if !layer.has_spec(folder) {
            continue;
        }
        let kids = layer.children(folder);
        let mut desired: Vec<(usize, usize, PrimPath)> = kids
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let rank = order.iter().position(|o| o == &p).unwrap_or(usize::MAX);
                (rank, i, p)
            })
            .collect();
        desired.cold_sort();
        for (target, (_, _, p)) in desired.into_iter().enumerate() {
            let current = tx.stage().sublayer(&id).and_then(|s| s.child_index(&p));
            if current != Some(target) {
                tx.apply_to(
                    &id,
                    Op::MovePrim {
                        from: p.clone(),
                        to: p,
                        index: Some(target),
                    },
                )?;
            }
        }
    }
    Ok(())
}

pub struct ReorderLayers;

#[derive(Deserialize, JsonSchema)]
pub struct ReorderLayersParams {
    /// Layers to move (same comp); they keep their relative order.
    pub layers: Vec<PrimPath>,
    /// Where the first moved layer ends up in the stack, 0 = top. Larger values move to the bottom.
    pub index: usize,
}

impl Command for ReorderLayers {
    type Params = ReorderLayersParams;
    type Output = ();
    const ID: &'static str = "layer.reorder";
    const TITLE: &'static str = "Reorder Layers";
    const DESCRIPTION: &'static str = "Move layers up or down in their comp's layer stack (AE: drag in the timeline, Bring Forward / Send Backward).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), &p.layers)?;
        let comp = same_comp(tx.stage(), &p.layers)?;
        let current = query::comp_layers(tx.stage(), &comp);
        let moved: Vec<PrimPath> = current
            .iter()
            .filter(|l| p.layers.contains(l))
            .cloned()
            .collect();
        let mut order: Vec<PrimPath> = current
            .iter()
            .filter(|l| !p.layers.contains(l))
            .cloned()
            .collect();
        let at = p.index.min(order.len());
        order.splice(at..at, moved);
        if order == current {
            return Ok(());
        }
        apply_order(tx, &query::layers_folder(&comp), &order)
    }
}

// ---------------------------------------------------------------------------

/// Names for the copies one command puts into a comp's folder of layers: each as
/// if those before it were there, without looking through all layers for each.
pub(crate) struct CopyNames {
    folder: PrimPath,
    /// The names given that are not in the project yet when `taken` is made.
    given: Vec<String>,
    /// The names of all layers, once one is asked for.
    taken: Option<HashSet<String>>,
    /// The last number given to copies of a name.
    numbers: HashMap<String, u32>,
    /// The prim names given, and the last number given to one.
    prims: HashSet<String>,
    prim_numbers: HashMap<String, u32>,
}

impl CopyNames {
    pub(crate) fn new(folder: &PrimPath) -> Self {
        CopyNames {
            folder: folder.clone(),
            given: Vec::new(),
            taken: None,
            numbers: HashMap::new(),
            prims: HashSet::new(),
            prim_numbers: HashMap::new(),
        }
    }

    /// The name of a duplicated or pasted copy of a layer named `name` whose
    /// source (footage, solid, comp) is `source` (AE 26.2): a layer still named
    /// after its source keeps the name; any other gets the next number.
    fn copy(&mut self, stage: &Stage, name: &str, source: Option<&PrimPath>) -> String {
        match self.keeps_its_source_name(stage, name, source) {
            true => name.to_owned(),
            false => self.numbered(stage, name),
        }
    }

    /// Like [`Self::copy`] for a pasted layer: a name that is free in this comp
    /// stays (AE).
    fn pasted(&mut self, stage: &Stage, name: &str, source: Option<&PrimPath>) -> String {
        if self.keeps_its_source_name(stage, name, source)
            || self.taken(stage).insert(name.to_owned())
        {
            return name.to_owned();
        }
        self.numbered(stage, name)
    }

    /// Whether `source` has that name: the copy gets it, too.
    fn keeps_its_source_name(
        &mut self,
        stage: &Stage,
        name: &str,
        source: Option<&PrimPath>,
    ) -> bool {
        let is =
            source.is_some_and(|s| stage.has_prim(s) && query::display_name_of(stage, s) == name);
        match &mut self.taken {
            _ if !is => {}
            Some(taken) => _ = taken.insert(name.to_owned()),
            None => self.given.push(name.to_owned()),
        }
        is
    }

    /// The names of all layers and those given.
    fn taken(&mut self, stage: &Stage) -> &mut HashSet<String> {
        self.taken.get_or_insert_with(|| {
            (stage.children(&self.folder).iter())
                .map(|p| query::display_name_of(stage, p))
                .chain(self.given.drain(..))
                .collect()
        })
    }

    /// AE duplicate naming: a trailing number is incremented, else " 2" is appended.
    fn numbered(&mut self, stage: &Stage, name: &str) -> String {
        let base = match name.rsplit_once(' ') {
            Some((base, n)) if n.parse::<u32>().is_ok() => base,
            _ => name,
        };
        self.taken(stage);
        let taken = self.taken.get_or_insert_default();
        let last = self.numbers.entry(base.to_owned()).or_insert(1);
        loop {
            *last += 1;
            let name = format!("{base} {last}");
            if taken.insert(name.clone()) {
                return name;
            }
        }
    }

    /// The path of the new layer called `name`.
    fn path(&mut self, stage: &Stage, name: &str) -> Result<PrimPath, CommandError> {
        let base = query::own_name(stage, name);
        let last = self.prim_numbers.entry(base.clone()).or_default();
        let name = query::next_child_name(&base, last, |name| {
            !self.prims.contains(name) && query::child_name_is_free(stage, &self.folder, name)
        });
        self.prims.insert(name.clone());
        child(&self.folder, &name)
    }
}

/// Puts `layer` at these comp times. (One that was never trimmed ends with its comp or its
/// source: its end is written where that is not `to`.)
pub(crate) fn place(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    start: Time,
    from: Time,
    to: Time,
) -> Result<(), CommandError> {
    let now = query::layer_timing(tx.stage(), layer);
    if now.start_time != start {
        set(tx, layer, "start_time", Value::Time(start))?;
    }
    if now.in_point != from {
        set(tx, layer, "in_point", Value::Time(from))?;
    }
    if query::layer_timing(tx.stage(), layer).out_point != to {
        set(tx, layer, "out_point", Value::Time(to))?;
    }
    Ok(())
}

fn source_of(stage: &Stage, layer: &PrimPath) -> Option<PrimPath> {
    stage
        .prim(layer)
        .and_then(|v| v.value("source").and_then(Value::as_prim_ref).cloned())
}

/// Duplicates `layer` directly above it, or directly below it (`below`); returns
/// the new path. `names`: of the copies the command makes in this comp.
pub(crate) fn duplicate_layer_at(
    tx: &mut Transaction<'_>,
    names: &mut Option<CopyNames>,
    layer: &PrimPath,
    below: bool,
) -> Result<PrimPath, CommandError> {
    let stage = tx.stage();
    let folder = layer.parent().ok_or(ModelError::RootNotEditable)?;
    let names = names.get_or_insert_with(|| CopyNames::new(&folder));
    let name = query::display_name_of(stage, layer);
    let new_name = names.copy(stage, &name, source_of(stage, layer).as_ref());
    let new_path = names.path(stage, &new_name)?;
    let mut tree = composed_tree(stage, layer);
    retarget_refs(&mut tree, layer, &new_path);
    let index = stage
        .sublayer(tx.target())
        .and_then(|s| s.child_index(layer))
        .map(|i| i + usize::from(below));
    let place = match below {
        true => Place::Below(layer),
        false => Place::Above(layer),
    };
    insert(tx, &new_path, tree, index, place)?;
    set(tx, &new_path, "name", Value::String(new_name))?;
    Ok(new_path)
}

/// Layers copied together: a copy whose parent or track matte was copied, too,
/// gets that one's copy (AE; layers that effects name stay the originals).
fn link_copies(
    tx: &mut Transaction<'_>,
    originals: &[PrimPath],
    copies: &[PrimPath],
) -> Result<(), CommandError> {
    let of: HashMap<&PrimPath, &PrimPath> = originals.iter().zip(copies).collect();
    for copy in copies {
        for attr in ["parent", "track_matte_layer"] {
            let new = (tx.stage().prim(copy)).and_then(|v| of.get(v.value(attr)?.as_prim_ref()?));
            if let Some(&new) = new {
                set(tx, copy, attr, Value::PrimRef(new.clone()))?;
            }
        }
    }
    Ok(())
}

/// A layer on the clipboard (Edit > Copy): where it was and everything it holds
/// (properties, keyframes, effects, masks, contents), composed.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CopiedLayer {
    pub path: PrimPath,
    pub tree: bae_model::PrimTree,
    /// Its parent's space when it was copied: pasted without the parent it
    /// stays where it was.
    #[serde(default)]
    pub parent: Option<ParentSpace>,
}

/// The clipboard form of `layers` for [`PasteLayers`], in the given order:
/// AE pastes layers in the order they were selected, the first on top.
/// `time`: the comp's, at which one pasted without its parent stays in place.
pub fn copy_layers(stage: &Stage, layers: &[PrimPath], time: Time) -> Vec<CopiedLayer> {
    let parents: Vec<Option<PrimPath>> = layers.iter().map(|l| parent_of(stage, l)).collect();
    let comp = layers.first().and_then(|l| query::owning_comp(stage, l));
    let comp = comp.filter(|_| parents.iter().any(Option::is_some));
    let comp = comp.and_then(|c| bae_anim::evaluate_comp(stage, &c, time).ok());
    let space = |parent: &PrimPath| Some(ParentSpace::of(comp.as_ref()?.layer(parent)?));
    let copied = layers.iter().zip(&parents);
    copied
        .map(|(l, parent)| CopiedLayer {
            path: l.clone(),
            tree: composed_tree(stage, l),
            parent: parent.as_ref().and_then(space),
        })
        .collect()
}

pub struct PasteLayers;

#[derive(Deserialize, JsonSchema)]
pub struct PasteLayersParams {
    /// Comp to paste into (any comp, not only the one the layers came from).
    pub comp: PrimPath,
    /// The copied layers, top first (`copy_layers`).
    pub layers: Vec<CopiedLayer>,
    /// Paste directly above this layer of `comp`; default the top of the comp.
    #[serde(default)]
    pub above: Option<PrimPath>,
    /// Move the pasted layers in time so the earliest in point is here (comp
    /// flicks; AE: Paste at Current Time, Ctrl+Alt+V).
    #[serde(default)]
    pub time: Option<Time>,
}

impl Command for PasteLayers {
    type Params = PasteLayersParams;
    type Output = LayersOutput;
    const ID: &'static str = "layer.paste";
    const TITLE: &'static str = "Paste";
    const DESCRIPTION: &'static str = "Paste copied layers into a comp (above a layer, or on top), named like Duplicate; links between the pasted layers follow them, links to layers of another comp are dropped.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        tx.stage().require_prim(&p.comp)?;
        let folder = query::layers_folder(&p.comp);
        let start = p.above.as_ref().and_then(|above| {
            let layer = tx.stage().sublayer(tx.target())?;
            layer.child_index(above)
        });
        let start = start.unwrap_or(0);
        // New paths first, so links between the pasted layers can follow them.
        let stage = tx.stage();
        let mut names = CopyNames::new(&folder);
        let mut new = Vec::with_capacity(p.layers.len());
        for c in &p.layers {
            let value = |attr: &str| c.tree.spec.attrs.get(attr)?.value.as_ref();
            let name = match value("name") {
                Some(Value::String(name)) => name,
                _ => c.path.name(),
            };
            let name = names.pasted(stage, name, value("source").and_then(Value::as_prim_ref));
            new.push((names.path(stage, &name)?, name));
        }
        let moved: HashMap<&str, (&PrimPath, &PrimPath)> = (p.layers.iter().zip(&new))
            .map(|(c, (path, _))| (c.path.as_str(), (&c.path, path)))
            .collect();
        let follow = |target: &PrimPath| {
            let (from, to) = target.self_and_ancestors().find_map(|up| moved.get(up))?;
            target.reparent(from, to)
        };
        let soloed = query::soloed_groups(stage, &p.comp);
        let mut paths = Vec::<PrimPath>::new();
        for (i, (c, (new_path, new_name))) in p.layers.iter().zip(&new).enumerate() {
            let mut tree = c.tree.clone();
            tree.name = new_path.name().to_owned();
            map_refs(&mut tree, &follow);
            if c.path.parent().as_ref() != Some(&folder) {
                drop_refs_into(&mut tree, c.path.parent().as_ref());
            }
            let place = match (paths.last(), &p.above) {
                (Some(last), _) => Place::Below(last),
                (None, Some(above)) => Place::Above(above),
                (None, None) => Place::At(0),
            };
            insert(tx, new_path, tree, Some(start + i), place)?;
            set(tx, new_path, "name", Value::String(new_name.clone()))?;
            // As a new layer has it.
            if soloed.contains(&query::solo_group(tx.stage(), new_path))
                && query::is_on(tx.stage(), new_path)
            {
                set(tx, new_path, "solo", Value::Bool(true))?;
            }
            paths.push(new_path.clone());
        }
        // Pasted without its parent a layer has none, in the same comp either,
        // and stays where it was (AE).
        let alone = |c: &CopiedLayer| {
            let parent = c.tree.spec.attrs.get("parent");
            let parent = parent.and_then(|a| a.value.as_ref()?.as_prim_ref());
            parent.is_some_and(|parent| !moved.contains_key(parent.as_str()))
        };
        let alone: Vec<(&CopiedLayer, &PrimPath)> = p
            .layers
            .iter()
            .zip(&paths)
            .filter(|(c, _)| alone(c))
            .collect();
        for (_, l) in &alone {
            write_attr(tx, l, "parent", AttrSpec::default())?;
        }
        if alone.iter().any(|(c, _)| c.parent.is_some()) {
            let comp = bae_anim::evaluate_comp(tx.stage(), &p.comp, Time::ZERO)
                .map_err(|e| fail(e.to_string()))?;
            for (c, l) in &alone {
                if let (Some(space), Some(l)) = (&c.parent, comp.layer(l)) {
                    keep_in_place(tx, l, Some(space), None, Time::ZERO)?;
                }
            }
        }
        if let Some(at) = p.time
            && let Some(first) = paths
                .iter()
                .map(|l| {
                    let t = query::layer_timing(tx.stage(), l);
                    t.in_point.min(t.out_point)
                })
                .min()
            && at != first
        {
            let delta = at - first;
            for l in &paths {
                let t = query::layer_timing(tx.stage(), l);
                let has_out = tx
                    .stage()
                    .prim(l)
                    .is_some_and(|v| v.value("out_point").is_some());
                set(tx, l, "start_time", Value::Time(t.start_time + delta))?;
                set(tx, l, "in_point", Value::Time(t.in_point + delta))?;
                if has_out {
                    set(tx, l, "out_point", Value::Time(t.out_point + delta))?;
                }
            }
        }
        Ok(LayersOutput { paths })
    }
}

/// Clears links into `folder` (the source comp's layers) that pasting into
/// another comp would leave dangling (parent, track matte).
fn drop_refs_into(tree: &mut bae_model::PrimTree, folder: Option<&PrimPath>) {
    let Some(folder) = folder else {
        return;
    };
    let inside = |v: &Value| matches!(v, Value::PrimRef(r) if r.reparent(folder, folder).is_some());
    for a in tree.spec.attrs.values_mut() {
        if a.value.as_ref().is_some_and(inside) {
            a.value = None;
        }
    }
    for c in &mut tree.children {
        drop_refs_into(c, Some(folder));
    }
}

// ---------------------------------------------------------------------------

pub struct DuplicateLayers;

#[derive(Deserialize, JsonSchema)]
pub struct LayersParams {
    /// Layers of one comp.
    pub layers: Vec<PrimPath>,
}

impl Command for DuplicateLayers {
    type Params = LayersParams;
    type Output = LayersOutput;
    const ID: &'static str = "layer.duplicate";
    const TITLE: &'static str = "Duplicate";
    const DESCRIPTION: &'static str = "Duplicate layers (with keyframes, masks, effects and contents); each copy goes directly above its original.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        same_comp(tx.stage(), &p.layers)?;
        let (mut paths, mut names) = (Vec::new(), None);
        for l in &p.layers {
            paths.push(duplicate_layer_at(tx, &mut names, l, false)?);
        }
        link_copies(tx, &p.layers, &paths)?;
        Ok(LayersOutput { paths })
    }
}

// ---------------------------------------------------------------------------

pub struct SplitLayers;

#[derive(Deserialize, JsonSchema)]
pub struct SplitLayersParams {
    /// Layers of one comp.
    pub layers: Vec<PrimPath>,
    /// Comp time (flicks) to split at; layers not active at that time are skipped.
    pub time: Time,
    /// Put each new layer above its original (default, AE's Preferences >
    /// Composition > Create Split Layers Above Original Layer) or below it.
    #[serde(default = "default_true")]
    pub above: bool,
}

fn default_true() -> bool {
    true
}

impl Command for SplitLayers {
    type Params = SplitLayersParams;
    type Output = LayersOutput;
    const ID: &'static str = "layer.split";
    const TITLE: &'static str = "Split Layer";
    const DESCRIPTION: &'static str = "Split layers at a comp time: the original ends there and a duplicate above it (or below it, `above: false`) starts there.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayersOutput, CommandError> {
        ensure_unlocked(tx.stage(), &p.layers)?;
        same_comp(tx.stage(), &p.layers)?;
        let (mut paths, mut split, mut names) = (Vec::new(), Vec::new(), None);
        for l in &p.layers {
            let timing = query::layer_timing(tx.stage(), l);
            let (a, b) = (
                timing.in_point.min(timing.out_point),
                timing.in_point.max(timing.out_point),
            );
            if !(a < p.time && p.time < b) {
                continue;
            }
            let new = duplicate_layer_at(tx, &mut names, l, !p.above)?;
            set(tx, l, "out_point", Value::Time(p.time))?;
            set(tx, &new, "in_point", Value::Time(p.time))?;
            paths.push(new);
            split.push(l.clone());
        }
        link_copies(tx, &split, &paths)?;
        if paths.is_empty() {
            return Err(fail("no layer is active at the split time"));
        }
        Ok(LayersOutput { paths })
    }
}

// ---------------------------------------------------------------------------

pub struct TrimLayers;

#[derive(Deserialize, JsonSchema)]
pub struct TrimLayersParams {
    /// Layers of one comp.
    pub layers: Vec<PrimPath>,
    /// New in point (comp time, flicks); omitted keeps it. Not before the source
    /// of a movie, a sound or a pre-comp starts.
    #[serde(default)]
    pub in_point: Option<Time>,
    /// New out point (comp time, flicks, exclusive); omitted keeps it. Not after
    /// the source ends.
    #[serde(default)]
    pub out_point: Option<Time>,
}

impl Command for TrimLayers {
    type Params = TrimLayersParams;
    type Output = ();
    const ID: &'static str = "layer.trim";
    const TITLE: &'static str = "Trim Layer";
    const DESCRIPTION: &'static str = "Set the in and/or out point of layers (AE: Alt+[ and Alt+]). The in point must stay before the out point. A layer of a movie, a sound or a pre-comp goes no further than its source, unless Time Remap is on.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), &p.layers)?;
        same_comp(tx.stage(), &p.layers)?;
        for l in &p.layers {
            let t = query::layer_timing(tx.stage(), l);
            // As in AE. (What a layer has past its source already stays: older
            // projects show its last frame there.)
            let source =
                query::source_span(tx.stage(), l).filter(|_| !query::is_remapped(tx.stage(), l));
            let within = |time: Time| source.map_or(time, |(start, end)| time.clamp(start, end));
            let in_point = p.in_point.map_or(t.in_point, within);
            let out_point = p.out_point.map_or(t.out_point, within);
            if in_point >= out_point {
                return Err(fail(format!(
                    "{l}: the in point must be before the out point"
                )));
            }
            if p.in_point.is_some() {
                set(tx, l, "in_point", Value::Time(in_point))?;
            }
            if p.out_point.is_some() {
                set(tx, l, "out_point", Value::Time(out_point))?;
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

pub struct SetParent;

fn yes() -> bool {
    true
}

#[derive(Deserialize, JsonSchema)]
pub struct SetParentParams {
    /// Layers to parent (same comp).
    pub layers: Vec<PrimPath>,
    /// New parent layer in the same comp; null removes the parent.
    #[serde(default)]
    pub parent: Option<PrimPath>,
    /// Keep the layers where they are on screen by adjusting their position, rotation
    /// and scale (AE default; AE's Shift+pick whip jumps instead). Default true.
    #[serde(default = "yes")]
    pub keep_transform: bool,
    /// Comp time (flicks) whose transforms are matched when keep_transform is on (default 0).
    #[serde(default)]
    pub time: Time,
    /// Move the layers to the parent's location: their Position becomes the
    /// parent's Anchor Point (AE: Shift while parenting). Keyframes shift with it.
    #[serde(default)]
    pub move_to_parent: bool,
}

fn parent_of(stage: &Stage, layer: &PrimPath) -> Option<PrimPath> {
    stage
        .prim(layer)?
        .value("parent")?
        .as_prim_ref()
        .cloned()
        .filter(|p| query::is_layer(stage, p))
}

fn map_values(spec: &mut AttrSpec, mut f: impl FnMut(&Value) -> Option<Value>) {
    if let Some(v) = spec.value.as_ref().and_then(&mut f) {
        spec.value = Some(v);
    }
    for k in spec.keyframes.values_mut() {
        if let Some(v) = f(&k.value) {
            k.value = v;
        }
    }
}

impl Command for SetParent {
    type Params = SetParentParams;
    type Output = ();
    const ID: &'static str = "layer.set_parent";
    const TITLE: &'static str = "Set Parent";
    const DESCRIPTION: &'static str = "Parent layers to another layer of the same comp, or remove the parent (AE pick whip). By default the layers keep their on-screen transform.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        if !tx.locks_allowed() {
            ensure_unlocked(tx.stage(), &p.layers)?;
        }
        let comp = same_comp(tx.stage(), &p.layers)?;
        if let Some(parent) = &p.parent {
            if query::owning_comp(tx.stage(), parent).as_ref() != Some(&comp)
                || !query::is_layer(tx.stage(), parent)
            {
                return Err(fail("the parent must be a layer of the same comp"));
            }
            // No cycles: walk up from the new parent.
            let mut cur = Some(parent.clone());
            let mut guard = 0;
            while let Some(c) = cur {
                if p.layers.contains(&c) {
                    return Err(fail("a layer cannot be parented to itself or its child"));
                }
                guard += 1;
                if guard > 10_000 {
                    break;
                }
                cur = parent_of(tx.stage(), &c);
            }
        }
        let evaluated = if p.keep_transform {
            bae_anim::evaluate_comp(tx.stage(), &comp, p.time).ok()
        } else {
            None
        };
        for layer in &p.layers {
            let old_parent = parent_of(tx.stage(), layer);
            if old_parent == p.parent {
                continue;
            }
            if let Some(e) = &evaluated
                && let Some(l) = e.layer(layer)
            {
                let at = |parent: &Option<PrimPath>| {
                    let parent = e.layer(parent.as_ref()?);
                    parent.map(ParentSpace::of)
                };
                let (old, new) = (at(&old_parent), at(&p.parent));
                keep_in_place(tx, l, old.as_ref(), new.as_ref(), p.time)?;
            }
            if let (true, Some(parent)) = (p.move_to_parent, &p.parent) {
                move_to(tx, layer, parent, p.time)?;
            }
            match &p.parent {
                Some(parent) => set(tx, layer, "parent", Value::PrimRef(parent.clone()))?,
                None => {
                    tx.ensure_spec(layer)?;
                    tx.apply(Op::SetValue {
                        path: layer.clone(),
                        attr: "parent".into(),
                        value: None,
                    })?;
                    if parent_of(tx.stage(), layer).is_some() {
                        return Err(fail(format!(
                            "{layer}: the parent is set in a stronger or weaker sublayer and cannot be removed from the edit target"
                        )));
                    }
                }
            }
        }
        Ok(())
    }
}

/// Shift `layer`'s Position (value and keyframes) so that at comp time `time`
/// it equals `parent`'s Anchor Point: once parented it sits on the parent.
fn move_to(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    parent: &PrimPath,
    time: Time,
) -> Result<(), CommandError> {
    const POSITION: &str = "transform:position";
    let stage = tx.stage();
    let xyz = |v: Option<Value>| match v {
        Some(Value::Vec3(p)) => DVec3::from_array(p),
        Some(Value::Vec2(p)) => DVec3::new(p[0], p[1], 0.0),
        _ => DVec3::ZERO,
    };
    let anchor =
        xyz(bae_anim::evaluate_attribute(stage, parent, "transform:anchor_point", time).ok());
    let at = xyz(bae_anim::evaluate_attribute(stage, layer, POSITION, time).ok());
    let d = anchor - at;
    let view = stage
        .prim(layer)
        .ok_or_else(|| ModelError::NoSuchPrim(layer.clone()))?;
    let mut position = view.attr(POSITION).cloned().unwrap_or_else(|| AttrSpec {
        value: query::static_value(&view, POSITION),
        ..Default::default()
    });
    map_values(&mut position, |v| match v {
        Value::Vec3(p) => Some(Value::Vec3((DVec3::from_array(*p) + d).to_array())),
        Value::Vec2(p) => Some(Value::Vec2([p[0] + d.x, p[1] + d.y])),
        _ => None,
    });
    write_attr(tx, layer, POSITION, position)
}

// ---------------------------------------------------------------------------

pub struct ShiftLayers;

#[derive(Deserialize, JsonSchema)]
pub struct ShiftLayersParams {
    /// Layers of one comp.
    pub layers: Vec<PrimPath>,
    /// Offset in flicks added to the start time, in point and out point (may be negative).
    pub delta: Time,
}

impl Command for ShiftLayers {
    type Params = ShiftLayersParams;
    type Output = ();
    const ID: &'static str = "layer.shift_time";
    const TITLE: &'static str = "Move Layer in Time";
    const DESCRIPTION: &'static str = "Move layers earlier or later in their comp (dragging the layer bar; AE [ and ] move the in or out point to the current time). Keyframes move with the layer.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), &p.layers)?;
        same_comp(tx.stage(), &p.layers)?;
        if p.delta == Time::ZERO {
            return Ok(());
        }
        // The out point moves too, past the comp's end if need be (AE); a
        // layer that ended with the comp gets an out point of its own.
        for l in &p.layers {
            let t = query::layer_timing(tx.stage(), l);
            set(tx, l, "start_time", Value::Time(t.start_time + p.delta))?;
            set(tx, l, "in_point", Value::Time(t.in_point + p.delta))?;
            set(tx, l, "out_point", Value::Time(t.out_point + p.delta))?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

/// How Sequence Layers blends overlapping layers (AE's Transition menu).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SequenceTransition {
    /// 关
    #[default]
    Off,
    /// 溶解前景图层: the upper layer of each overlapping pair fades.
    DissolveFront,
    /// 交叉溶解前景与背景图层: the ending layer fades out, the next fades in.
    CrossDissolve,
}

pub struct SequenceLayers;

#[derive(Deserialize, JsonSchema)]
pub struct SequenceLayersParams {
    /// Layers of one comp in playing order (AE: the selection order); the
    /// first stays where it is.
    pub layers: Vec<PrimPath>,
    /// How long each layer overlaps the one before (flicks; 0 butts them).
    #[serde(default)]
    pub overlap: Time,
    /// Opacity keyframes over each overlap.
    #[serde(default)]
    pub transition: SequenceTransition,
}

impl Command for SequenceLayers {
    type Params = SequenceLayersParams;
    type Output = ();
    const ID: &'static str = "layer.sequence";
    const TITLE: &'static str = "Sequence Layers";
    const DESCRIPTION: &'static str = "Keyframe assistant: move layers in time so each starts where the previous ends, optionally overlapping by a duration with opacity dissolves (AE: Animation > Keyframe Assistant > Sequence Layers). Keyframes move with the layers. One undo step.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), &p.layers)?;
        same_comp(tx.stage(), &p.layers)?;
        let overlap = p.overlap.max(Time::ZERO);
        if let Some(first) = p.layers.first() {
            let given = p.overlap.as_seconds();
            tx.within(first, "overlap (seconds)", given, [0.0, f64::INFINITY]);
        }
        let stack = p
            .layers
            .first()
            .and_then(|l| query::owning_comp(tx.stage(), l))
            .map(|c| query::comp_layers(tx.stage(), &c))
            .unwrap_or_default();
        let depth = |l: &PrimPath| stack.iter().position(|x| x == l).unwrap_or(usize::MAX);
        let span = |tx: &Transaction<'_>, l: &PrimPath| {
            let t = query::layer_timing(tx.stage(), l);
            (t.in_point.min(t.out_point), t.in_point.max(t.out_point))
        };
        for pair in p.layers.windows(2) {
            let (prev, next) = (&pair[0], &pair[1]);
            let (_, end) = span(tx, prev);
            let (start, _) = span(tx, next);
            let delta = end - overlap - start;
            if delta != Time::ZERO {
                let t = query::layer_timing(tx.stage(), next);
                let has_out = tx
                    .stage()
                    .prim(next)
                    .is_some_and(|v| v.value("out_point").is_some());
                set(tx, next, "start_time", Value::Time(t.start_time + delta))?;
                set(tx, next, "in_point", Value::Time(t.in_point + delta))?;
                if has_out {
                    set(tx, next, "out_point", Value::Time(t.out_point + delta))?;
                }
            }
            if overlap == Time::ZERO || p.transition == SequenceTransition::Off {
                continue;
            }
            let (s, e) = (end - overlap, end);
            let front_is_prev = depth(prev) < depth(next);
            let fades: Vec<(&PrimPath, bool)> = match p.transition {
                SequenceTransition::DissolveFront => {
                    vec![(if front_is_prev { prev } else { next }, front_is_prev)]
                }
                _ => vec![(prev, true), (next, false)],
            };
            for (layer, out) in fades {
                fade(tx, layer, s, e, out)?;
            }
        }
        Ok(())
    }
}

/// Opacity keys on `layer` from comp time `s` to `e`: from its opacity to 0
/// (`out`) or from 0 up to it.
fn fade(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    s: Time,
    e: Time,
    out: bool,
) -> Result<(), CommandError> {
    const OPACITY: &str = "transform:opacity";
    let timing = query::key_timing(tx.stage(), layer);
    let full = tx
        .stage()
        .prim(layer)
        .and_then(|v| query::static_value(&v, OPACITY))
        .and_then(|v| v.as_f64())
        .unwrap_or(100.0);
    let (a, b) = if out { (full, 0.0) } else { (0.0, full) };
    let mut spec = query::attr_spec(tx.stage(), layer, OPACITY)
        .cloned()
        .unwrap_or_default();
    for (t, v) in [(s, a), (e, b)] {
        spec.keyframes
            .insert(timing.layer_time(t), Keyframe::linear(Value::Float(v)));
    }
    write_attr(tx, layer, OPACITY, spec)
}

// ---------------------------------------------------------------------------

pub struct SlipLayers;

#[derive(Deserialize, JsonSchema)]
pub struct SlipLayersParams {
    /// Layers of one comp with a time-based source (pre-comp, video or audio footage).
    pub layers: Vec<PrimPath>,
    /// Comp-time offset of the source (flicks; clamped so the In / Out span stays
    /// inside the source).
    pub delta: Time,
    /// Keyframes that move with the source (AE: the selected ones); every other
    /// keyframe of the layers keeps its comp time.
    #[serde(default)]
    pub keys: Vec<crate::keys::KeyRef>,
}

/// The slip offset `delta` clamped so `layer`'s In / Out span stays inside its source.
pub fn slip_limit(stage: &bae_model::Stage, layer: &PrimPath, delta: Time) -> Time {
    let Some((a, b)) = query::source_span(stage, layer) else {
        return Time::ZERO;
    };
    let t = query::layer_timing(stage, layer);
    let (lo, hi) = (t.in_point.min(t.out_point), t.in_point.max(t.out_point));
    // The source may move right until its start reaches In, left until its end
    // reaches Out.
    let min = (hi - b).min(Time::ZERO);
    let max = (lo - a).max(Time::ZERO);
    delta.clamp(min, max)
}

impl Command for SlipLayers {
    type Params = SlipLayersParams;
    type Output = ();
    const ID: &'static str = "layer.slip";
    const TITLE: &'static str = "Slip Edit";
    const DESCRIPTION: &'static str = "Slip edit: move which source frames play between a trimmed layer's fixed In and Out points (dragging the pale part of the layer bar). Listed keyframes move with the source, the others keep their comp time.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), &p.layers)?;
        same_comp(tx.stage(), &p.layers)?;
        for l in &p.layers {
            if query::source_duration(tx.stage(), l).is_none() {
                return Err(fail(format!("{l} has no time-based source to slip")));
            }
        }
        for l in &p.layers {
            let d = slip_limit(tx.stage(), l, p.delta);
            if d != p.delta {
                // (It reaches an end of its source.)
                let d = d.as_seconds();
                tx.within(
                    l,
                    "delta (seconds)",
                    p.delta.as_seconds(),
                    [d.min(0.0), d.max(0.0)],
                );
            }
            if d == Time::ZERO {
                continue;
            }
            let t = query::layer_timing(tx.stage(), l);
            let factor = if t.stretch.abs() < 1.0 {
                1.0
            } else {
                t.stretch / 100.0
            };
            // Layer-time shift that keeps a keyframe's comp time.
            let shift = Time(-(d.0 as f64 / factor).round() as i64);
            set(tx, l, "start_time", Value::Time(t.start_time + d))?;
            let mut stack = vec![l.clone()];
            while let Some(path) = stack.pop() {
                let names: Vec<String> = tx
                    .stage()
                    .prim(&path)
                    .map(|v| v.attr_names().into_iter().map(str::to_owned).collect())
                    .unwrap_or_default();
                for attr in names {
                    let Some(spec) = query::attr_spec(tx.stage(), &path, &attr).cloned() else {
                        continue;
                    };
                    if spec.keyframes.is_empty() {
                        continue;
                    }
                    let mut out = spec.clone();
                    out.keyframes = spec
                        .keyframes
                        .into_iter()
                        .map(|(kt, k)| {
                            let kept = p
                                .keys
                                .iter()
                                .any(|r| r.path == path && r.attr == attr && r.time == kt);
                            (if kept { kt } else { kt + shift }, k)
                        })
                        .collect();
                    write_attr(tx, &path, &attr, out)?;
                }
                if path.name() != query::MARKERS {
                    stack.extend(tx.stage().children(&path));
                }
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

/// Delete prims from every sublayer that has them. Layers parented to a deleted
/// layer get its parent first, the closest one that stays (AE), keeping their
/// on-screen transform (at `time`).
pub(crate) fn delete_prims(
    tx: &mut Transaction<'_>,
    paths: &[PrimPath],
    time: Time,
) -> Result<(), CommandError> {
    // Children of deleted layers, per comp.
    let mut orphans: Vec<PrimPath> = Vec::new();
    for p in paths {
        if !query::is_layer(tx.stage(), p) {
            continue;
        }
        if let Some(comp) = query::owning_comp(tx.stage(), p) {
            for l in query::comp_layers(tx.stage(), &comp) {
                if !paths.contains(&l)
                    && parent_of(tx.stage(), &l).as_ref() == Some(p)
                    && !orphans.contains(&l)
                {
                    orphans.push(l);
                }
            }
        }
    }
    // Locked ones, too: the parent is gone.
    for l in orphans {
        let mut parent = parent_of(tx.stage(), &l);
        // (Two people editing at once can leave a circle of parents.)
        for _ in 0..paths.len() {
            let Some(gone) = parent.as_ref().filter(|p| paths.contains(p)) else {
                break;
            };
            parent = parent_of(tx.stage(), gone);
        }
        parent = parent.filter(|p| !paths.contains(p));
        tx.allow_locked(|tx| {
            SetParent.run(
                tx,
                SetParentParams {
                    layers: vec![l],
                    parent,
                    keep_transform: true,
                    time,
                    move_to_parent: false,
                },
            )
        })?;
    }
    // Deepest first, so deleting a folder and its contents together works.
    let mut sorted: Vec<PrimPath> = paths.to_vec();
    sorted.cold_sort_by_key(|p| std::cmp::Reverse(p.depth()));
    for p in sorted {
        if !tx.stage().has_prim(&p) {
            continue;
        }
        if p.is_root() {
            return Err(ModelError::RootNotEditable.into());
        }
        if !tx.stage().has_local_def(&p) {
            return Err(ModelError::ProvidedByReference(p).into());
        }
        let layers: Vec<_> = tx
            .stage()
            .layer_stack()
            .iter()
            .filter(|id| tx.stage().sublayer(id).is_some_and(|s| s.has_spec(&p)))
            .cloned()
            .collect();
        for id in layers {
            tx.apply_to(&id, Op::DeletePrim { path: p.clone() })?;
        }
    }
    Ok(())
}

/// Attributes [`SetLayerAttr`] writes: the layer switches, quality,
/// sampling, label and blending mode.
pub const LAYER_SWITCH_ATTRS: &[&str] = &[
    "shy",
    "locked",
    "enabled",
    "effects_enabled",
    "audio_enabled",
    "solo",
    "collapse_transformation",
    "motion_blur",
    "frame_blending",
    "adjustment_layer",
    "three_d",
    "quality",
    "sampling",
    "label",
    "blend_mode",
    "preserve_transparency",
    "guide",
    "environment_layer",
];

pub struct SetLayerAttr;

#[derive(Deserialize, JsonSchema)]
pub struct SetLayerAttrParams {
    /// Layers (or project items, for `label`).
    pub layers: Vec<PrimPath>,
    /// One of the layer switches (`shy`, `locked`, `enabled` = Video,
    /// `effects_enabled` = Effect (fx), `audio_enabled`, `solo`, `collapse_transformation`, `motion_blur`,
    /// `adjustment_layer`, `three_d`, `preserve_transparency`, `guide`,
    /// `environment_layer`), `frame_blending` (`off` / `frame_mix` /
    /// `pixel_motion`; the comp's `frame_blending` switch is set with `attr.set`), `quality` (`best` / `draft` /
    /// `wireframe`), `sampling` (`bilinear` / `bicubic`), `label` (0 = none, 1–16 = AE's label colours) or `blend_mode`
    /// (AE's 38 modes, `multiply` …).
    pub attr: String,
    pub value: Value,
    /// With `quality`: the sampling to set in the same step.
    #[serde(default)]
    pub sampling: Option<String>,
    /// Motion blur and frame blending switch the owning composition's Enable switch as
    /// well: on with a layer's, off with the last layer's (the Previews preference).
    #[serde(default)]
    pub enable_comp_switch: bool,
    /// AE's preference Switches Affect Nested Comps: a pre-comp layer's `quality` is
    /// set on every layer in it, too, at any depth, and what `enable_comp_switch`
    /// switches in the comps nested in the composition.
    #[serde(default)]
    pub nested: bool,
}

impl Command for SetLayerAttr {
    type Params = SetLayerAttrParams;
    type Output = ();
    const ID: &'static str = "layer.set_attr";
    const TITLE: &'static str = "Change Layers";
    const DESCRIPTION: &'static str = "Set a layer switch, the quality or the label of several layers in one step (AE: Layer > Switches, Quality, 3D Layer; Edit > Label).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        if !LAYER_SWITCH_ATTRS.contains(&p.attr.as_str()) {
            return Err(fail(format!(
                "layer.set_attr sets switches, quality, sampling, label and blending mode, not `{}`",
                p.attr
            )));
        }
        let on = p.value.as_bool();
        let mut layers = p.layers;
        for l in &layers {
            tx.stage().require_prim(l)?;
        }
        if p.attr == "solo" && on == Some(true) {
            layers.retain(|l| query::is_on(tx.stage(), l));
            if layers.is_empty() {
                return Err(fail("a layer that is switched off cannot be soloed"));
            }
        }
        // Those asked for come first.
        let given = layers.len();
        if p.attr == "quality" && p.nested {
            layers = with_layers_inside(tx.stage(), layers);
        }
        for (i, l) in layers.iter().enumerate() {
            let in_comp = crate::effect::effects_in_comp_space(tx.stage(), l);
            if p.attr == "three_d" && p.value.as_bool() == Some(false) {
                flatten(tx, l)?;
            }
            // (Of the layers inside, few may differ.)
            let was = tx.stage().prim(l);
            let was = was.and_then(|v| query::static_value(&v, &p.attr));
            if i < given || was.as_ref() != Some(&p.value) {
                set(tx, l, &p.attr, p.value.clone())?;
            }
            if p.attr == "collapse_transformation" {
                crate::source_size::collapsed(tx, l, in_comp)?;
            }
            if matches!(p.attr.as_str(), "enabled" | "audio_enabled") && on == Some(false) {
                drop_solo(tx, l)?;
            }
            // (Those inside keep theirs: AE 26.2.1.)
            if p.attr == "quality"
                && let Some(sampling) = p.sampling.as_ref().filter(|_| i < given)
            {
                set(tx, l, "sampling", Value::Enum(sampling.clone()))?;
            }
        }
        let comp_switch = match p.attr.as_str() {
            "motion_blur" => Some(CompSwitch::MotionBlur),
            "frame_blending" => Some(CompSwitch::FrameBlending),
            _ => None,
        };
        if let Some(switch) = comp_switch.filter(|_| p.enable_comp_switch) {
            let comps: BTreeSet<PrimPath> = layers
                .iter()
                .filter_map(|l| query::owning_comp(tx.stage(), l))
                .collect();
            let turned_on = is_on(&p.value);
            for comp in comps {
                let on = query::comp_layers(tx.stage(), &comp)
                    .iter()
                    .any(|l| has_on(tx.stage(), l, &p.attr));
                // (Off with the last one: others say nothing new.)
                if on != turned_on {
                    continue;
                }
                let nested = p.nested;
                SetCompSwitch.run(
                    tx,
                    SetCompSwitchParams {
                        comp,
                        switch,
                        on,
                        nested,
                    },
                )?;
            }
        }
        Ok(())
    }
}

/// Whether the switch `attr` of `layer` is on.
fn has_on(stage: &Stage, layer: &PrimPath, attr: &str) -> bool {
    let view = stage.prim(layer);
    let value = view.and_then(|v| query::static_value(&v, attr));
    value.as_ref().is_some_and(is_on)
}

/// Of a switch, or of a frame blending mode.
fn is_on(value: &Value) -> bool {
    match value {
        Value::Bool(on) => *on,
        Value::Enum(mode) => mode != "off",
        _ => false,
    }
}

/// `layers` and, of the pre-comp layers among them, every layer inside that has a
/// quality.
fn with_layers_inside(stage: &Stage, layers: Vec<PrimPath>) -> Vec<PrimPath> {
    let mut seen: HashSet<PrimPath> = layers.iter().cloned().collect();
    let mut all = layers;
    for i in 0..all.len() {
        let Some(comp) = query::precomp_source(stage, &all[i]) else {
            continue;
        };
        for comp in query::with_nested_comps(stage, &comp) {
            let inside = query::comp_layers(stage, &comp).into_iter();
            all.extend(inside.filter(|l| {
                let kind = query::layer_kind(stage, l);
                !matches!(kind.as_deref(), Some("camera" | "light")) && seen.insert(l.clone())
            }));
        }
    }
    all
}

/// Turns a layer's Video switch off, its solo with it.
pub(crate) fn hide(tx: &mut Transaction<'_>, layer: &PrimPath) -> Result<(), CommandError> {
    set(tx, layer, "enabled", Value::Bool(false))?;
    drop_solo(tx, layer)
}

/// Clears the solo of a layer that has nothing on any more; it stays off when the
/// layer is switched on again (AE 26.2.1).
fn drop_solo(tx: &mut Transaction<'_>, layer: &PrimPath) -> Result<(), CommandError> {
    if has_on(tx.stage(), layer, "solo") && !query::is_on(tx.stage(), layer) {
        set(tx, layer, "solo", Value::Bool(false))?;
    }
    Ok(())
}

/// What turning 3D off takes from a layer (AE 26.2.1): its depth, Orientation,
/// X and Y Rotation, Geometry and Material Options, keyframes and expressions
/// included, and a text's Per-character 3D. Turned on again it starts anew.
fn flatten(tx: &mut Transaction<'_>, layer: &PrimPath) -> Result<(), CommandError> {
    let view = tx.stage().require_prim(layer)?;
    let is_3d = query::static_value(&view, "three_d").and_then(|v| v.as_bool());
    if is_3d != Some(true) {
        return Ok(());
    }
    let own = |a: &&str| {
        a.starts_with("material:")
            || a.starts_with("geometry:")
            || matches!(
                *a,
                "transform:orientation"
                    | "transform:rotation_x"
                    | "transform:rotation_y"
                    | "transform:position_z"
            )
    };
    let gone: Vec<String> = view
        .attr_names()
        .into_iter()
        .filter(own)
        .map(str::to_owned)
        .collect();
    let depths = [
        ("transform:position", 0.0),
        ("transform:anchor_point", 0.0),
        ("transform:scale", 100.0),
    ];
    let mut edited = Vec::new();
    for (attr, depth) in depths {
        let Some(mut spec) = view.attr(attr).cloned() else {
            continue;
        };
        map_values(&mut spec, |v| match v {
            Value::Vec3([x, y, _]) => Some(Value::Vec3([*x, *y, depth])),
            _ => None,
        });
        for k in spec.keyframes.values_mut() {
            for t in [&mut k.spatial_in, &mut k.spatial_out]
                .into_iter()
                .flatten()
            {
                t[2] = 0.0;
            }
        }
        edited.push((attr, spec));
    }
    crate::text_outlines::PerCharacter3d.run(
        tx,
        crate::text_outlines::PerCharacter3dParams {
            layers: vec![layer.clone()],
            enabled: Some(false),
        },
    )?;
    for attr in gone {
        write_attr(tx, layer, &attr, AttrSpec::default())?;
    }
    for (attr, spec) in edited {
        write_attr(tx, layer, attr, spec)?;
    }
    Ok(())
}

pub struct SoloOnly;

#[derive(Deserialize, JsonSchema)]
pub struct SoloOnlyParams {
    pub layer: PrimPath,
}

impl Command for SoloOnly {
    type Params = SoloOnlyParams;
    type Output = ();
    const ID: &'static str = "layer.solo_only";
    const TITLE: &'static str = "Change Layers";
    const DESCRIPTION: &'static str = "Solo a layer and unsolo every other layer of its composition (AE: Alt/Opt-click the Solo switch).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        tx.stage().require_prim(&p.layer)?;
        let comp = query::owning_comp(tx.stage(), &p.layer)
            .ok_or_else(|| fail(format!("{} is not a layer", p.layer)))?;
        if !query::is_on(tx.stage(), &p.layer) {
            return Err(fail("a layer that is switched off cannot be soloed"));
        }
        for l in query::comp_layers(tx.stage(), &comp) {
            let solo = l == p.layer;
            let was = tx
                .stage()
                .prim(&l)
                .and_then(|v| query::static_value(&v, "solo"));
            if was.and_then(|v| v.as_bool()).unwrap_or(false) != solo {
                set(tx, &l, "solo", Value::Bool(solo))?;
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

pub struct DeleteLayers;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteLayersParams {
    /// Layers of one comp.
    pub layers: Vec<PrimPath>,
    /// Comp time (flicks) at which children of deleted layers keep their place (default 0).
    #[serde(default)]
    pub time: Time,
}

impl Command for DeleteLayers {
    type Params = DeleteLayersParams;
    type Output = ();
    const ID: &'static str = "layer.delete";
    const TITLE: &'static str = "Delete Layers";
    const DESCRIPTION: &'static str = "Delete layers (with their keyframes, masks, effects and contents). Layers parented to them are unparented and stay where they are.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), &p.layers)?;
        same_comp(tx.stage(), &p.layers)?;
        let comps = crate::essential::comps_around(tx.stage(), &p.layers);
        delete_prims(tx, &p.layers, p.time)?;
        crate::essential::forget_deleted(tx, &comps)
    }
}

pub struct DeleteItems;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteItemsParams {
    /// Project items (comps, folders, footage, solids) or layers.
    pub paths: Vec<PrimPath>,
}

/// The layers whose source is one of `items` or in one (a folder), but not
/// those that are in one themselves.
pub(crate) fn layers_showing(stage: &Stage, items: &[PrimPath]) -> Vec<PrimPath> {
    let gone = |p: &PrimPath| items.iter().any(|i| i.is_prefix_of(p));
    let layers = query::comps(stage)
        .into_iter()
        .filter(|c| !gone(c))
        .flat_map(|c| query::comp_layers(stage, &c));
    layers
        .filter(|l| {
            let source = stage.prim(l).and_then(|v| v.value("source"));
            !gone(l) && source.and_then(|v| v.as_prim_ref()).is_some_and(gone)
        })
        .collect()
}

impl Command for DeleteItems {
    type Params = DeleteItemsParams;
    type Output = ();
    const ID: &'static str = "item.delete";
    const TITLE: &'static str = "Delete";
    const DESCRIPTION: &'static str = "Delete project items (comps, folders with their contents, footage, solids) or layers in one step.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for path in &p.paths {
            tx.stage().require_prim(path)?;
        }
        // AE: the layers that show an item go with it, locked ones too.
        let showing = layers_showing(tx.stage(), &p.paths);
        let all: Vec<_> = p.paths.iter().chain(&showing).cloned().collect();
        let comps = crate::essential::comps_around(tx.stage(), &all);
        tx.allow_locked(|tx| delete_prims(tx, &showing, Time::ZERO))?;
        delete_prims(tx, &p.paths, Time::ZERO)?;
        crate::essential::forget_deleted(tx, &comps)
    }
}
