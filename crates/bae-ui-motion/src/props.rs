//! The property tree of a layer as AE's timeline shows it: Text, Contents (shape
//! groups and their items), Masks, Effects, Transform; and the U / UU / P S R T A
//! reveal filters.

use bae_model::schema;
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_motion::query;
use bae_ui::tr;

use crate::common::{self, attr_label};
use crate::session::Reveal;

#[derive(Clone, Debug)]
pub(crate) enum Node {
    Group {
        /// Expansion key (unique per layer).
        id: String,
        label: String,
        children: Vec<Node>,
    },
    Prop {
        path: PrimPath,
        attr: String,
        label: String,
    },
}

/// A mesh layer's Mesh Options, by its shape (AE 26's order).
fn mesh_shape(stage: &Stage, layer: &PrimPath) -> String {
    stage
        .prim(layer)
        .and_then(|v| bae_motion::query::static_value(&v, "mesh:shape"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// A mesh layer's Mesh Options, by its shape (AE 26's order).
fn mesh_options(stage: &Stage, layer: &PrimPath) -> Vec<&'static str> {
    const SLICE: [&str; 4] = [
        "mesh:slice_start",
        "mesh:slice_end",
        "mesh:invert_slice",
        "mesh:smoothing_angle",
    ];
    let sizes: &[&'static str] = match mesh_shape(stage, layer).as_str() {
        "sphere" => &["mesh:radius", "mesh:sides", "mesh:slice_caps"],
        "plane" => {
            return vec![
                "mesh:width",
                "mesh:length",
                "mesh:corner_radius",
                "mesh:corner_sides",
            ];
        }
        "torus" => &[
            "mesh:ring_radius",
            "mesh:pipe_radius",
            "mesh:ring_sides",
            "mesh:pipe_sides",
            "mesh:caps",
        ],
        "cone" => &[
            "mesh:top_radius",
            "mesh:bottom_radius",
            "mesh:height",
            "mesh:sides",
            "mesh:top_cap",
            "mesh:bottom_cap",
            "mesh:slice_caps",
        ],
        "cylinder" => &[
            "mesh:radius",
            "mesh:height",
            "mesh:sides",
            "mesh:top_cap",
            "mesh:bottom_cap",
            "mesh:slice_caps",
        ],
        _ => {
            return vec![
                "mesh:width",
                "mesh:height",
                "mesh:depth",
                "mesh:smoothing_angle",
            ];
        }
    };
    sizes.iter().copied().chain(SLICE).collect()
}

/// A mesh layer's Bevel Options (cube, cone, cylinder; AE 26's order).
fn mesh_bevel_options(stage: &Stage, layer: &PrimPath) -> Vec<&'static str> {
    match mesh_shape(stage, layer).as_str() {
        "cube" | "cylinder" | "" => vec!["mesh:bevel_radius", "mesh:bevel_sides"],
        "cone" => vec![
            "mesh:bevel_top_radius",
            "mesh:bevel_top_sides",
            "mesh:bevel_bottom_radius",
            "mesh:bevel_bottom_sides",
        ],
        _ => Vec::new(),
    }
}

fn prop(stage: &Stage, path: &PrimPath, attr: &str, three_d: bool) -> Node {
    let ty = stage.prim(path).and_then(|v| v.prim_type().cloned());
    Node::Prop {
        path: path.clone(),
        attr: attr.to_owned(),
        label: attr_label(ty.as_ref(), attr, three_d),
    }
}

/// Text > Path Options: Path, and once a mask is chosen the options of text on
/// a path (AE shows them only then).
fn path_options(stage: &Stage, layer: &PrimPath, three_d: bool) -> Node {
    let mut children = vec![prop(stage, layer, "text:path", three_d)];
    if common::text_path_mask(stage, layer).is_some() {
        for attr in [
            "text:reverse_path",
            "text:perpendicular_to_path",
            "text:force_alignment",
            "text:first_margin",
            "text:last_margin",
        ] {
            children.push(prop(stage, layer, attr, three_d));
        }
    }
    Node::Group {
        id: format!("{layer}#path_options"),
        label: tr("Path Options").to_owned(),
        children,
    }
}

/// Transform properties of a layer (AE order).
pub(crate) fn transform_attrs(stage: &Stage, layer: &PrimPath) -> Vec<&'static str> {
    let mut attrs = transform_attrs_combined(stage, layer);
    // Separate Dimensions: X / Y (/ Z) Position in place of Position.
    if bae_motion::dimensions::is_separated(stage, layer)
        && let Some(i) = attrs.iter().position(|a| *a == "transform:position")
    {
        let n = if common::is_3d(stage, layer) { 3 } else { 2 };
        attrs.splice(
            i..=i,
            bae_motion::dimensions::COMPONENTS[..n].iter().copied(),
        );
    }
    attrs
}

fn transform_attrs_combined(stage: &Stage, layer: &PrimPath) -> Vec<&'static str> {
    let kind = query::layer_kind(stage, layer).unwrap_or_default();
    let three_d = common::is_3d(stage, layer);
    match kind.as_str() {
        "camera" | "light" => vec![
            "transform:point_of_interest",
            "transform:position",
            "transform:orientation",
            "transform:rotation_x",
            "transform:rotation_y",
            "transform:rotation",
        ],
        _ if three_d => vec![
            "transform:anchor_point",
            "transform:position",
            "transform:scale",
            "transform:orientation",
            "transform:rotation_x",
            "transform:rotation_y",
            "transform:rotation",
            "transform:opacity",
        ],
        _ => vec![
            "transform:anchor_point",
            "transform:position",
            "transform:scale",
            "transform:rotation",
            "transform:opacity",
        ],
    }
}

fn group_label(stage: &Stage, path: &PrimPath) -> String {
    query::display_name_of(stage, path)
}

/// Attributes shown for a shape item.
fn shape_item_attrs(ty: &PrimType) -> &'static [&'static str] {
    if *ty == PrimType::RECT {
        &["size", "position", "roundness"]
    } else if *ty == PrimType::ELLIPSE {
        &["size", "position"]
    } else if *ty == PrimType::STAR {
        &[
            "points",
            "position",
            "rotation",
            "inner_radius",
            "outer_radius",
            "inner_roundness",
            "outer_roundness",
        ]
    } else if *ty == PrimType::PATH {
        &["path"]
    } else if *ty == PrimType::FILL {
        &["composite", "fill_rule", "color", "opacity"]
    } else if *ty == PrimType::STROKE {
        &[
            "composite",
            "color",
            "opacity",
            "width",
            "line_cap",
            "line_join",
            "miter_limit",
        ]
    } else if *ty == PrimType::GRADIENT_FILL {
        &[
            "composite",
            "fill_rule",
            "gradient_type",
            "start_point",
            "end_point",
            "highlight_length",
            "highlight_angle",
            "gradient_scale",
            "gradient_rotation",
            "colors",
            "opacity",
        ]
    } else if *ty == PrimType::GRADIENT_STROKE {
        &[
            "composite",
            "gradient_type",
            "start_point",
            "end_point",
            "highlight_length",
            "highlight_angle",
            "gradient_scale",
            "gradient_rotation",
            "colors",
            "opacity",
            "width",
            "line_cap",
            "line_join",
            "miter_limit",
        ]
    } else {
        &[]
    }
}

/// A stroke's Dashes (the ones added, then the Offset), Taper and Wave
/// groups; `id` is the stroke's own row.
fn stroke_groups(stage: &Stage, stroke: &PrimPath, id: &str) -> Vec<Node> {
    let token = |attr: &str| {
        stage
            .prim(stroke)
            .and_then(|v| query::static_value(&v, attr))
            .and_then(|v| v.as_str().map(str::to_owned))
    };
    let mut dashes = bae_motion::shape_dash::dashes(stage, stroke);
    if !dashes.is_empty() {
        dashes.push("dash_offset");
    }
    let taper: &[&str] = if token("taper:units").as_deref() == Some("pixels") {
        &[
            "taper:units",
            "taper:start_length_px",
            "taper:end_length_px",
        ]
    } else {
        &["taper:units", "taper:start_length", "taper:end_length"]
    };
    let widths = [
        "taper:start_width",
        "taper:end_width",
        "taper:start_ease",
        "taper:end_ease",
    ];
    let wave = [
        "wave:amount",
        "wave:units",
        if token("wave:units").as_deref() == Some("cycles") {
            "wave:cycles"
        } else {
            "wave:wavelength"
        },
        "wave:phase",
    ];
    let group = |key: &str, label: &str, attrs: Vec<&str>| Node::Group {
        id: format!("{id}#{key}"),
        label: tr(label).to_owned(),
        children: attrs
            .into_iter()
            .map(|a| prop(stage, stroke, a, false))
            .collect(),
    };
    vec![
        group("dashes", "Dashes", dashes),
        group("taper", "Taper", [taper, &widths].concat()),
        group("wave", "Wave", wave.to_vec()),
    ]
}

const SHAPE_TRANSFORM: &[&str] = &[
    "transform:anchor_point",
    "transform:position",
    "transform:scale",
    "transform:skew",
    "transform:skew_axis",
    "transform:rotation",
    "transform:opacity",
];

fn shape_nodes(stage: &Stage, parent: &PrimPath, layer: &PrimPath, out: &mut Vec<Node>) {
    for c in stage.children(parent) {
        let Some(view) = stage.prim(&c) else {
            continue;
        };
        let Some(ty) = view.prim_type().cloned() else {
            continue;
        };
        if ty == PrimType::FOLDER {
            shape_nodes(stage, &c, layer, out);
            continue;
        }
        let id = format!("{}#{}", layer, c);
        let mut children = Vec::new();
        if ty == PrimType::SHAPE_GROUP {
            // (Only the layer has a row Contents, AE 26.2.1.)
            shape_nodes(stage, &c, layer, &mut children);
            children.push(Node::Group {
                id: format!("{id}#transform"),
                label: format!("{}: {}", tr("Transform"), group_label(stage, &c)),
                children: SHAPE_TRANSFORM
                    .iter()
                    .map(|a| prop(stage, &c, a, false))
                    .collect(),
            });
        } else if ty == PrimType::SHAPE_OPERATOR {
            let op = query::static_value(&view, "operator")
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            for d in schema::attr_defs(&ty) {
                if d.animatable && d.name.starts_with(&format!("{op}:")) {
                    children.push(prop(stage, &c, d.name, false));
                }
            }
        } else {
            // AE shows a gradient's Highlight Length and Angle only when it is
            // radial.
            let linear = query::static_value(&view, "gradient_type")
                .is_some_and(|v| v.as_str() == Some("linear"));
            // And a stroke's Miter Limit only with miter joins.
            let mitred =
                query::static_value(&view, "line_join").is_none_or(|v| v.as_str() == Some("miter"));
            for a in shape_item_attrs(&ty) {
                if linear && a.starts_with("highlight_") || !mitred && *a == "miter_limit" {
                    continue;
                }
                children.push(prop(stage, &c, a, false));
            }
            if ty == PrimType::STROKE || ty == PrimType::GRADIENT_STROKE {
                children.extend(stroke_groups(stage, &c, &id));
            }
        }
        out.push(Node::Group {
            id,
            label: group_label(stage, &c),
            children,
        });
    }
}

/// Audio > Waveform: open, it is followed by the drawing
/// ([`is_waveform`]), which is no property.
pub(crate) fn waveform(layer: &PrimPath) -> Node {
    Node::Group {
        id: format!("{layer}#waveform"),
        label: tr("Waveform").to_owned(),
        children: Vec::new(),
    }
}

/// Whether the group `id` is a layer's [`waveform`].
pub(crate) fn is_waveform(id: &str) -> bool {
    id.ends_with("#waveform")
}

/// The full property tree under a layer.
pub(crate) fn layer_tree(stage: &Stage, layer: &PrimPath) -> Vec<Node> {
    let kind = query::layer_kind(stage, layer).unwrap_or_default();
    let three_d = common::is_3d(stage, layer);
    let mut out = Vec::new();
    if kind == "text" {
        let mut children = vec![
            prop(stage, layer, "text:source", three_d),
            path_options(stage, layer, three_d),
            Node::Group {
                id: format!("{layer}#more_options"),
                label: tr("More Options").to_owned(),
                children: [
                    "text:anchor_grouping",
                    "text:grouping_alignment",
                    "text:fill_and_stroke",
                    "text:character_blend",
                ]
                .map(|attr| prop(stage, layer, attr, three_d))
                .into(),
            },
        ];
        for (i, a) in bae_motion::text_animators::animators_of(stage, layer)
            .iter()
            .enumerate()
        {
            children.push(animator_node(stage, a, i + 1));
        }
        out.push(Node::Group {
            id: format!("{layer}#text"),
            label: tr("Text").to_owned(),
            children,
        });
    }
    if let Ok(contents) = layer.child(query::CONTENTS)
        && stage.has_prim(&contents)
    {
        let mut children = Vec::new();
        shape_nodes(stage, &contents, layer, &mut children);
        out.push(Node::Group {
            id: format!("{layer}#contents"),
            label: tr("Contents").to_owned(),
            children,
        });
    }
    // Time Remap, once enabled: a property of its own above the trackers and
    // masks (AE's property order).
    if stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, "time_remap_enabled"))
        .and_then(|v| v.as_bool())
        == Some(true)
    {
        out.push(prop(stage, layer, "time_remap", three_d));
    }
    if let Ok(masks) = layer.child("masks") {
        let children: Vec<Node> = stage
            .children(&masks)
            .into_iter()
            .filter(|m| stage.prim(m).is_some_and(|v| v.is_a(&PrimType::MASK)))
            .map(|m| Node::Group {
                id: format!("{layer}#{m}"),
                label: group_label(stage, &m),
                children: ["path", "feather", "opacity", "expansion"]
                    .iter()
                    .map(|a| prop(stage, &m, a, false))
                    .collect(),
            })
            .collect();
        if !children.is_empty() {
            out.push(Node::Group {
                id: format!("{layer}#masks"),
                label: tr("Masks").to_owned(),
                children,
            });
        }
    }
    let trackers = bae_motion::tracker::trackers(stage, layer);
    if !trackers.is_empty() {
        let children = trackers
            .into_iter()
            .map(|tracker| {
                let children = bae_motion::tracker::points(stage, &tracker)
                    .into_iter()
                    .map(|point| Node::Group {
                        id: point.to_string(),
                        label: group_label(stage, &point),
                        children: bae_motion::tracker::PROPERTIES
                            .iter()
                            .map(|(key, name)| Node::Prop {
                                path: point.clone(),
                                attr: (*key).into(),
                                label: tr(name).into(),
                            })
                            .collect(),
                    })
                    .collect();
                Node::Group {
                    id: tracker.to_string(),
                    label: group_label(stage, &tracker),
                    children,
                }
            })
            .collect();
        out.push(Node::Group {
            id: format!("{layer}#trackers"),
            label: tr("Motion Trackers").into(),
            children,
        });
    }
    let effects = effect_nodes(stage, layer);
    if !effects.is_empty() {
        out.push(Node::Group {
            id: format!("{layer}#effects"),
            label: tr("Effects").to_owned(),
            children: effects,
        });
    }
    // A pre-comp layer: the properties its comp publishes (AE 26: after
    // Effects), in the Essential Graphics list's order and groups.
    let essential = essential_nodes(stage, layer);
    if !essential.is_empty() {
        out.push(Node::Group {
            id: format!("{layer}#essential"),
            label: tr("Essential Properties").to_owned(),
            children: essential,
        });
    }
    if bae_media::audio::layer_footage(stage, layer).is_some() {
        out.push(Node::Group {
            id: format!("{layer}#audio"),
            label: tr("Audio").to_owned(),
            children: vec![prop(stage, layer, "audio:levels", false), waveform(layer)],
        });
    }
    // A data layer (JSON, CSV, TSV, mgJSON footage): its values (AE: after
    // Audio).
    out.extend(data_node(stage, layer));
    // Sound alone has no place in the picture (AE). What a project set there
    // before stays in it.
    if kind == "audio" {
        return out;
    }
    out.push(Node::Group {
        id: format!("{layer}#transform"),
        label: tr("Transform").to_owned(),
        children: transform_attrs(stage, layer)
            .into_iter()
            .map(|a| prop(stage, layer, a, three_d))
            .collect(),
    });
    out.extend(crate::layer_styles::node(stage, layer));
    // Camera Options / Light Options / a 3D layer's Material Options (AE
    // shows them after Transform).
    let options = match kind.as_str() {
        "camera" => Some(("camera_options", "Camera Options", CAMERA_OPTIONS.to_vec())),
        "light" => Some((
            "light_options",
            "Light Options",
            light_options(stage, layer),
        )),
        _ if three_d => Some((
            "material_options",
            "Material Options",
            material_options(stage, layer),
        )),
        _ => None,
    };
    // AE 26's parametric meshes: their Mesh Options (the properties of the
    // layer's shape).
    if kind == "mesh" {
        out.push(Node::Group {
            id: format!("{layer}#mesh_options"),
            label: tr("Mesh Options").to_owned(),
            children: mesh_options(stage, layer)
                .into_iter()
                .map(|a| prop(stage, layer, a, three_d))
                .collect(),
        });
        let bevel = mesh_bevel_options(stage, layer);
        if !bevel.is_empty() {
            out.push(Node::Group {
                id: format!("{layer}#bevel_options"),
                label: tr("Bevel Options").to_owned(),
                children: bevel
                    .into_iter()
                    .map(|a| prop(stage, layer, a, three_d))
                    .collect(),
            });
        }
        // Material Assignment > Material (AE 26's order).
        let material = [
            "mesh:base_color",
            "mesh:roughness",
            "mesh:metallic",
            "mesh:emission_color",
            "mesh:emission_intensity",
        ];
        out.push(Node::Group {
            id: format!("{layer}#material_assignment"),
            label: tr("Material Assignment").to_owned(),
            children: vec![Node::Group {
                id: format!("{layer}#material_assignment/material"),
                label: tr("Material").to_owned(),
                children: material
                    .into_iter()
                    .map(|a| prop(stage, layer, a, three_d))
                    .collect(),
            }],
        });
    }
    // Advanced 3D and Cinema 4D: text and shape layers' Geometry Options,
    // before their Material Options.
    if three_d
        && matches!(kind.as_str(), "text" | "shape")
        && matches!(renderer(stage, layer).as_str(), "advanced_3d" | "cinema_4d")
    {
        out.push(Node::Group {
            id: format!("{layer}#geometry_options"),
            label: tr("Geometry Options").to_owned(),
            children: GEOMETRY_OPTIONS
                .into_iter()
                .map(|a| prop(stage, layer, a, three_d))
                .collect(),
        });
    }
    if let Some((id, label, attrs)) = options {
        out.push(Node::Group {
            id: format!("{layer}#{id}"),
            label: tr(label).to_owned(),
            children: attrs
                .into_iter()
                .map(|a| prop(stage, layer, a, three_d))
                .collect(),
        });
    }
    // A 3D model with animations: which one plays (AE: the last group).
    if crate::model_layers::clips(stage, layer).is_some() {
        out.push(Node::Group {
            id: format!("{layer}#animation_options"),
            label: tr("Animation Options").to_owned(),
            children: ["model:clip", "model:after_end"]
                .map(|a| prop(stage, layer, a, three_d))
                .into(),
        });
    }
    out
}

/// A camera's Camera Options, in AE's order.
pub(crate) const CAMERA_OPTIONS: [&str; 13] = [
    "camera:zoom",
    "camera:depth_of_field",
    "camera:focus_distance",
    "camera:aperture",
    "camera:blur_level",
    "camera:iris_shape",
    "camera:iris_rotation",
    "camera:iris_roundness",
    "camera:iris_aspect_ratio",
    "camera:iris_diffraction_fringe",
    "camera:highlight_gain",
    "camera:highlight_threshold",
    "camera:highlight_saturation",
];

/// A 3D layer's Material Options (Classic 3D), in AE's order.
const MATERIAL_OPTIONS: [&str; 9] = [
    "material:casts_shadows",
    "material:light_transmission",
    "material:accepts_shadows",
    "material:accepts_lights",
    "material:ambient",
    "material:diffuse",
    "material:specular_intensity",
    "material:specular_shininess",
    "material:metal",
];

/// The Advanced 3D renderer's Material Options, in AE 26's order: Shadow
/// Color in place of Light Transmission. (AE hides the legacy transparency,
/// refraction and reflection options with it; their values stay in the
/// project.)
const ADVANCED_3D_MATERIAL_OPTIONS: [&str; 9] = [
    "material:casts_shadows",
    "material:accepts_shadows",
    "material:accepts_lights",
    "material:shadow_color",
    "material:ambient",
    "material:diffuse",
    "material:specular_intensity",
    "material:specular_shininess",
    "material:metal",
];

/// The Cinema 4D renderer's Material Options, in AE 26's order.
const CINEMA_4D_MATERIAL_OPTIONS: [&str; 12] = [
    "material:casts_shadows",
    "material:accepts_shadows",
    "material:accepts_lights",
    "material:appears_in_reflections",
    "material:ambient",
    "material:diffuse",
    "material:specular_intensity",
    "material:specular_shininess",
    "material:metal",
    "material:reflection_intensity",
    "material:reflection_sharpness",
    "material:reflection_rolloff",
];

/// Advanced 3D Geometry Options of text and shape layers, in AE's order.
const GEOMETRY_OPTIONS: [&str; 5] = [
    "geometry:bevel_style",
    "geometry:bevel_direction",
    "geometry:bevel_depth",
    "geometry:hole_bevel_depth",
    "geometry:extrusion_depth",
];

/// `layer`'s comp's 3D renderer token (`classic_3d` when unset).
fn renderer(stage: &Stage, layer: &PrimPath) -> String {
    query::owning_comp(stage, layer)
        .and_then(|c| stage.prim(&c))
        .and_then(|v| query::static_value(&v, "renderer"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "classic_3d".into())
}

fn material_options(stage: &Stage, layer: &PrimPath) -> Vec<&'static str> {
    match renderer(stage, layer).as_str() {
        "advanced_3d" => ADVANCED_3D_MATERIAL_OPTIONS.to_vec(),
        "cinema_4d" => CINEMA_4D_MATERIAL_OPTIONS.to_vec(),
        _ => MATERIAL_OPTIONS.to_vec(),
    }
}

/// A light's Light Options for its type, in AE's order: ambient lights have
/// only intensity and colour, parallel lights no falloff, spots a cone.
pub(crate) fn light_options(stage: &Stage, layer: &PrimPath) -> Vec<&'static str> {
    let ty = stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, "light:type"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "spot".into());
    if ty == "environment" {
        // AE's order: the picture and how it shows, then its light.
        return vec![
            "light:source",
            "light:background_visible",
            "light:background_opacity",
            "light:background_blur",
            "light:intensity",
            "light:color",
        ];
    }
    let mut attrs = vec!["light:intensity", "light:color"];
    if ty == "ambient" {
        return attrs;
    }
    if ty == "spot" {
        attrs.extend(["light:cone_angle", "light:cone_feather"]);
    }
    if ty != "parallel" {
        attrs.extend(["light:falloff", "light:radius", "light:falloff_distance"]);
    }
    attrs.extend([
        "light:casts_shadows",
        "light:shadow_darkness",
        "light:shadow_diffusion",
    ]);
    attrs
}

/// Animator properties in AE's order.
const ANIMATOR_ATTRS: [&str; 29] = [
    "animator:anchor_point",
    "animator:position",
    "animator:scale",
    "animator:skew",
    "animator:skew_axis",
    "animator:rotation_x",
    "animator:rotation_y",
    "animator:rotation",
    "animator:opacity",
    "animator:fill_color",
    "animator:fill_hue",
    "animator:fill_saturation",
    "animator:fill_brightness",
    "animator:fill_opacity",
    "animator:stroke_color",
    "animator:stroke_hue",
    "animator:stroke_saturation",
    "animator:stroke_brightness",
    "animator:stroke_opacity",
    "animator:stroke_width",
    "animator:tracking_type",
    "animator:tracking",
    "animator:line_anchor",
    "animator:line_spacing",
    "animator:character_alignment",
    "animator:character_range",
    "animator:character_value",
    "animator:character_offset",
    "animator:blur",
];

/// "Animator N" (AE: 动画制作工具 N): its Range Selectors, then the properties it
/// was given. The group id ends in `#animator` (the Timeline's Add menu reads it).
fn animator_node(stage: &Stage, animator: &PrimPath, n: usize) -> Node {
    use bae_motion::text_animators::selector_kind;
    use bae_motion::text_animators::selectors_of;
    let selectors = selectors_of(stage, animator);
    let mut children: Vec<Node> = selectors
        .iter()
        .enumerate()
        .map(|(j, sel)| {
            let kind = selector_kind(stage, sel);
            // AE numbers each kind on its own: Range Selector 1, Wiggly Selector 1.
            let n = selectors[..j]
                .iter()
                .filter(|s| selector_kind(stage, s) == kind)
                .count()
                + 1;
            let props = |attrs: &[&str]| -> Vec<Node> {
                attrs.iter().map(|a| prop(stage, sel, a, false)).collect()
            };
            let (title, children) = match kind.as_str() {
                // AE-TXT-075's order.
                "wiggly" => (
                    "Wiggly Selector",
                    props(&[
                        "mode",
                        "max_amount",
                        "min_amount",
                        "based_on",
                        "wiggles_per_second",
                        "correlation",
                        "temporal_phase",
                        "spatial_phase",
                        "lock_dimensions",
                        "random_seed",
                    ]),
                ),
                "expression" => (
                    "Expression Selector",
                    props(&["based_on", "expression_amount"]),
                ),
                _ => (
                    "Range Selector",
                    vec![
                        prop(stage, sel, "start", false),
                        prop(stage, sel, "end", false),
                        prop(stage, sel, "offset", false),
                        Node::Group {
                            id: format!("{sel}#advanced"),
                            label: tr("Advanced").to_owned(),
                            children: props(&[
                                "units",
                                "based_on",
                                "mode",
                                "amount",
                                "shape",
                                "smoothness",
                                "ease_high",
                                "ease_low",
                                "randomize_order",
                                "random_seed",
                            ]),
                        },
                    ],
                ),
            };
            Node::Group {
                id: format!("{sel}#selector"),
                label: format!("{} {n}", tr(title)),
                children,
            }
        })
        .collect();
    // Per-character 3D: Rotation is Z Rotation (AE).
    let per_char_3d = query::owning_layer(stage, animator)
        .is_some_and(|l| bae_motion::text_outlines::per_character_3d(stage, &l));
    children.extend(
        ANIMATOR_ATTRS
            .iter()
            .filter(|a| query::attr_spec(stage, animator, a).is_some())
            .map(|a| prop(stage, animator, a, per_char_3d)),
    );
    // Variable Font Axes come last (AE's Font Axis properties).
    if let Some(view) = stage.prim(animator) {
        children.extend(
            view.attr_names()
                .into_iter()
                .filter(|a| a.starts_with(bae_model::schema::TEXT_AXIS_PREFIX))
                .map(|a| prop(stage, animator, a, false)),
        );
    }
    let name = stage
        .prim(animator)
        .and_then(|v| query::static_value(&v, "name"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| format!("{} {n}", tr("Animator")));
    Node::Group {
        id: format!("{animator}#animator"),
        label: name,
        children,
    }
}

/// One group per effect with its parameters (`param:NNNN`).
pub(crate) fn effect_nodes(stage: &Stage, layer: &PrimPath) -> Vec<Node> {
    let Ok(folder) = layer.child("effects") else {
        return Vec::new();
    };
    stage
        .children(&folder)
        .into_iter()
        .filter_map(|e| {
            let v = stage.prim(&e)?;
            if !v.is_a(&PrimType::EFFECT) {
                return None;
            }
            let match_name_of = query::static_value(&v, "match_name")
                .and_then(|m| m.as_str().map(str::to_owned))
                .unwrap_or_default();
            let mut params: Vec<&str> = v
                .attr_names()
                .into_iter()
                .filter(|n| n.starts_with("param:"))
                // The Puppet effect's traced outline and AE's meshes are data,
                // its Expansion and Density are in its Mesh group.
                .filter(|n| {
                    let data = ("param:0004"..="param:0007").contains(n);
                    !(match_name_of == bae_motion::puppet::PUPPET && data)
                })
                // Nor is how much of a layer parameter's layer is read.
                .filter(|n| !crate::effects::is_layer_stage(stage, &e, n))
                .collect();
            params.sort_unstable();
            let match_name = query::static_value(&v, "match_name")
                .and_then(|m| m.as_str().map(str::to_owned))
                .unwrap_or_default();
            let controls = crate::effects::instance_controls(stage, &e);
            let control = |id: u32| controls.as_ref()?.get(&id);
            let mut children: Vec<Node> = params
                .into_iter()
                .filter(|a| {
                    !bae_model::effect::param_id(a)
                        .and_then(control)
                        .is_some_and(|u| u.hidden)
                })
                .map(|a| Node::Prop {
                    path: e.clone(),
                    attr: a.to_owned(),
                    label: bae_model::effect::param_id(a)
                        .and_then(|id| {
                            control(id)
                                .map(|u| u.name.clone())
                                .filter(|name| !name.trim().is_empty())
                                .or_else(|| crate::effects::param_label_of(&match_name, id))
                        })
                        .unwrap_or_else(|| {
                            format!("{} {}", tr("Param"), a.trim_start_matches("param:"))
                        }),
                })
                .collect();
            if match_name == bae_motion::puppet::PUPPET {
                children.extend(puppet_meshes(stage, layer, &e));
            }
            if match_name == bae_motion::paint::PAINT {
                children.extend(paint_strokes(stage, layer, &e));
            }
            Some(Node::Group {
                id: format!("{layer}#{e}"),
                label: crate::effects::shown_name(stage, &e),
                children,
            })
        })
        .collect()
}

/// A pin's name as AE shows it in the UI language ("Puppet Pin 1" → "操控点 1").
fn pin_label(stage: &Stage, pin: &PrimPath) -> String {
    let name = query::display_name_of(stage, pin);
    ["Puppet Pin", "Overlap", "Starch"]
        .into_iter()
        .find_map(|base| {
            let n = name.strip_prefix(base)?.strip_prefix(' ')?;
            n.parse::<u32>().ok().map(|n| format!("{} {n}", tr(base)))
        })
        .unwrap_or(name)
}

/// A stroke's name as AE shows it in the UI language ("Brush 1" → "画笔 1").
fn stroke_label(stage: &Stage, stroke: &PrimPath) -> String {
    let name = query::display_name_of(stage, stroke);
    ["Brush", "Clone", "Eraser"]
        .into_iter()
        .find_map(|base| {
            let n = name.strip_prefix(base)?.strip_prefix(' ')?;
            n.parse::<u32>().ok().map(|n| format!("{} {n}", tr(base)))
        })
        .unwrap_or(name)
}

/// The Puppet effect's meshes (AE), Mesh 1 unless it is from a project of AE's
/// with more of them.
fn puppet_meshes(stage: &Stage, layer: &PrimPath, effect: &PrimPath) -> Vec<Node> {
    let mut meshes: Vec<(String, Vec<PrimPath>)> = Vec::new();
    for pin in bae_motion::puppet::pins_of(stage, effect) {
        let name = stage
            .prim(&pin)
            .and_then(|v| query::static_value(&v, "mesh"))
            .and_then(|v| v.as_str().filter(|m| !m.is_empty()).map(str::to_owned))
            .unwrap_or_else(|| "Mesh 1".to_owned());
        match meshes.iter_mut().find(|(m, _)| *m == name) {
            Some((_, pins)) => pins.push(pin),
            None => meshes.push((name, vec![pin])),
        }
    }
    let meshes = meshes.iter().enumerate();
    meshes
        .map(|(i, (name, pins))| puppet_mesh(stage, layer, effect, i, name, pins))
        .collect()
}

/// A mesh: Density and Expansion (BAE has one of each: with the first), Deform
/// with the pins that hold it, then Overlap and, with the Legacy engine, Starch
/// with theirs.
fn puppet_mesh(
    stage: &Stage,
    layer: &PrimPath,
    effect: &PrimPath,
    index: usize,
    name: &str,
    pins: &[PrimPath],
) -> Node {
    let id = |group: &str| match index {
        0 => format!("{layer}#{effect}#{group}"),
        i => format!("{layer}#{effect}#{group}_{}", i + 1),
    };
    let number = |id: u32| Node::Prop {
        path: effect.clone(),
        attr: bae_model::effect::param_attr(id),
        label: crate::effects::param_label_of(bae_motion::puppet::PUPPET, id)
            .unwrap_or_else(|| tr(["Expansion", "Density"][id as usize - 4]).to_owned()),
    };
    let legacy = bae_motion::puppet::is_legacy(stage, effect);
    let kind = |p: &PrimPath| {
        stage
            .prim(p)
            .and_then(|v| query::static_value(&v, "pin_type"))
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "position".to_owned())
    };
    let pin_node = |p: &PrimPath, attrs: &[(&str, &str)]| Node::Group {
        id: format!("{layer}#{p}"),
        label: pin_label(stage, p),
        children: attrs
            .iter()
            .map(|(attr, label)| Node::Prop {
                path: p.clone(),
                attr: (*attr).to_owned(),
                label: tr(label).to_owned(),
            })
            .collect(),
    };
    const HELD: &[(&str, &str)] = &[("pin_type", "Pin Type"), ("position", "Position")];
    // Bend and Advanced pins also turn and scale.
    const TURNED: &[(&str, &str)] = &[
        ("pin_type", "Pin Type"),
        ("position", "Position"),
        ("scale", "Scale"),
        ("rotation", "Rotation"),
    ];
    let group = |at: &str, label: &str, kinds: &[&str], attrs: &[(&str, &str)]| {
        let children: Vec<Node> = pins
            .iter()
            .filter(|p| kinds.contains(&kind(p).as_str()))
            .map(|p| match kind(p).as_str() {
                "bend" | "advanced" => pin_node(p, TURNED),
                _ => pin_node(p, attrs),
            })
            .collect();
        (!children.is_empty()).then(|| Node::Group {
            id: id(at),
            label: tr(label).to_owned(),
            children,
        })
    };
    let shared = match index {
        0 => vec![number(5), number(4)],
        _ => Vec::new(),
    };
    let children = shared.into_iter().chain(
        [
            group(
                "deform",
                "Deform",
                match legacy {
                    true => &["position", "bend", "advanced"][..],
                    false => &["position", "starch", "bend", "advanced"][..],
                },
                HELD,
            ),
            group(
                "overlap",
                "Overlap",
                &["overlap"],
                &[
                    ("position", "Position"),
                    ("in_front", "In Front"),
                    ("extent", "Extent"),
                ],
            ),
            group(
                "starch",
                "Starch",
                match legacy {
                    true => &["starch"][..],
                    false => &[],
                },
                &[
                    ("position", "Position"),
                    ("amount", "Amount"),
                    ("extent", "Extent"),
                ],
            ),
        ]
        .into_iter()
        .flatten(),
    );
    Node::Group {
        id: id("mesh"),
        label: match name.strip_prefix("Mesh ") {
            Some(n) => format!("{} {n}", tr("Mesh")),
            None => name.to_owned(),
        },
        children: children.collect(),
    }
}

/// The Paint effect's strokes, newest first (AE): each with its Path, Stroke
/// Options and Transform: <stroke> (previewed live). Its eye, blend mode and
/// duration bar are on its own row (`timeline::stroke_row`).
fn paint_strokes(stage: &Stage, layer: &PrimPath, effect: &PrimPath) -> Vec<Node> {
    const OPTIONS: &[(&str, &str)] = &[
        ("start", "Start"),
        ("end", "End"),
        ("color", "Color"),
        ("diameter", "Diameter"),
        ("angle", "Angle"),
        ("hardness", "Hardness"),
        ("roundness", "Roundness"),
        ("spacing", "Spacing"),
        ("channels", "Channels"),
        ("opacity", "Opacity"),
        ("flow", "Flow"),
        ("clone:source", "Clone Source"),
        ("clone:offset", "Clone Position"),
        ("clone:time", "Clone Time"),
        ("clone:time_shift", "Clone Time Shift"),
    ];
    const TRANSFORM: &[(&str, &str)] = &[
        ("transform:anchor_point", "Anchor Point"),
        ("transform:position", "Position"),
        ("transform:scale", "Scale"),
        ("transform:rotation", "Rotation"),
    ];
    bae_motion::paint::strokes_of(stage, effect)
        .into_iter()
        .rev()
        .map(|s| {
            let view = stage.prim(&s);
            let value = |attr: &str| {
                let view = view.as_ref()?;
                query::static_value(view, attr)
            };
            let tool = value("tool").and_then(|v| v.as_str().map(str::to_owned));
            let tool = tool.as_deref().unwrap_or("brush");
            let locked = value("clone:lock_time").and_then(|v| v.as_bool()) == Some(true);
            // What each tool has (AE): only the Brush a color; the Clone
            // Stamp its source, at the shift or at the locked time.
            let has = |attr: &str| match attr {
                "color" => tool == "brush",
                "clone:time" => tool == "clone" && locked,
                "clone:time_shift" => tool == "clone" && !locked,
                a => !a.starts_with("clone:") || tool == "clone",
            };
            let props = |attrs: &[(&str, &str)]| -> Vec<Node> {
                let shown = attrs.iter().filter(|(attr, _)| has(attr));
                shown
                    .map(|(attr, label)| Node::Prop {
                        path: s.clone(),
                        attr: (*attr).to_owned(),
                        label: tr(label).to_owned(),
                    })
                    .collect()
            };
            let label = stroke_label(stage, &s);
            Node::Group {
                id: format!("{layer}#{s}"),
                label: label.clone(),
                children: vec![
                    Node::Prop {
                        path: s.clone(),
                        attr: "path".to_owned(),
                        label: tr("Path").to_owned(),
                    },
                    Node::Group {
                        id: format!("{layer}#{s}#options"),
                        label: tr("Stroke Options").to_owned(),
                        children: props(OPTIONS),
                    },
                    Node::Group {
                        id: format!("{layer}#{s}#transform"),
                        label: format!("{} {label}", tr("Transform:")),
                        children: props(TRANSFORM),
                    },
                ],
            }
        })
        .collect()
}

/// The Timeline name of property `attr` of `path` ("Position", an effect
/// parameter's name).
pub(crate) fn prop_label(stage: &Stage, path: &PrimPath, attr: &str) -> Option<String> {
    let layer = query::owning_layer(stage, path)?;
    let mut all = Vec::new();
    flatten_props(&layer_tree(stage, &layer), &mut all);
    all.into_iter().find_map(|n| match n {
        Node::Prop {
            path: p,
            attr: a,
            label,
        } if p == *path && a == attr => Some(label),
        _ => None,
    })
}

/// Every property of `layer` (`path`, `attr`), in the Timeline's order.
pub(crate) fn all_props(stage: &Stage, layer: &PrimPath) -> Vec<(PrimPath, String)> {
    let mut all = Vec::new();
    flatten_props(&layer_tree(stage, layer), &mut all);
    all.into_iter()
        .filter_map(|n| match n {
            Node::Prop { path, attr, .. } => Some((path, attr)),
            Node::Group { .. } => None,
        })
        .collect()
}

fn flatten_props(nodes: &[Node], out: &mut Vec<Node>) {
    for n in nodes {
        match n {
            Node::Group { children, .. } => flatten_props(children, out),
            p @ Node::Prop { .. } => out.push(p.clone()),
        }
    }
}

/// The masks of `layer`, in order.
pub(crate) fn masks_of(stage: &Stage, layer: &PrimPath) -> Vec<PrimPath> {
    layer.child("masks").map_or_else(
        |_| Vec::new(),
        |masks| {
            stage
                .children(&masks)
                .into_iter()
                .filter(|m| stage.prim(m).is_some_and(|v| v.is_a(&PrimType::MASK)))
                .collect()
        },
    )
}

/// The mask attributes a reveal list asks for (M: Mask Path, F: Mask Feather,
/// MM: all), as the masks' own attribute names (`*` = all).
pub(crate) fn revealed_mask_attrs(list: &[String]) -> Vec<&'static str> {
    list.iter()
        .filter_map(|a| match a.as_str() {
            "mask_path" => Some("path"),
            "mask_feather" => Some("feather"),
            "masks" => Some("*"),
            _ => None,
        })
        .collect()
}

/// The properties `reveal` shows of `layer`, one after the other.
pub(crate) fn revealed(stage: &Stage, layer: &PrimPath, reveal: &Reveal) -> Vec<Node> {
    let mut all = Vec::new();
    flatten_props(&revealed_tree(stage, layer, reveal), &mut all);
    all
}

/// What `reveal` shows of `layer`: UU keeps every group on the way to a
/// property, the others only those AE names there ([`named_when_revealed`]).
pub(crate) fn revealed_tree(stage: &Stage, layer: &PrimPath, reveal: &Reveal) -> Vec<Node> {
    // Groups the timeline opens itself (E, M, MM, F, LL): no layer property.
    if let Reveal::Attrs(list) = reveal
        && list.iter().all(|a| {
            matches!(
                a.as_str(),
                "effects"
                    | "missing_effects"
                    | "masks"
                    | "mask_path"
                    | "mask_feather"
                    | "audio:waveform"
            )
        })
    {
        return Vec::new();
    }
    // R on a 3D layer, camera or light: Orientation and X / Y / Z Rotation;
    // A on a camera or light: Point of Interest (AE keeps it where other
    // layers keep the anchor point).
    let kind = query::layer_kind(stage, layer).unwrap_or_default();
    let aims = matches!(kind.as_str(), "camera" | "light");
    let three_d = aims || common::is_3d(stage, layer);
    let shown_by = |a: &str, attr: &str| match a {
        "transform:position" => bae_motion::dimensions::COMPONENTS.contains(&attr),
        "transform:rotation" if three_d => matches!(
            attr,
            "transform:orientation" | "transform:rotation_x" | "transform:rotation_y"
        ),
        "transform:anchor_point" if aims => attr == "transform:point_of_interest",
        _ => false,
    };
    let shows = |path: &PrimPath, attr: &str| {
        let spec = || query::attr_spec(stage, path, attr);
        match reveal {
            Reveal::Keyframed => spec().is_some_and(|s| s.is_animated()),
            Reveal::Animated => spec().is_some_and(|s| s.is_animated() || s.expression.is_some()),
            Reveal::Modified => is_modified(stage, layer, path, attr),
            Reveal::Props(list) => list.iter().any(|(p, a)| p == path && a == attr),
            Reveal::Attrs(list) => {
                path == layer && list.iter().any(|a| a == attr || shown_by(a, attr))
            }
        }
    };
    let mut out = Vec::new();
    keep_shown(
        layer_tree(stage, layer),
        &shows,
        &|id| *reveal == Reveal::Modified || named_when_revealed(layer, id),
        &mut out,
    );
    out
}

/// UU: keyframes, an expression, or another value than it starts with (AE).
fn is_modified(stage: &Stage, layer: &PrimPath, path: &PrimPath, attr: &str) -> bool {
    let Some(spec) = query::attr_spec(stage, path, attr) else {
        return false;
    };
    if spec.is_animated() || spec.expression.is_some() {
        return true;
    }
    spec.value.as_ref().is_some_and(|value| {
        starting_value(stage, layer, path, attr).is_none_or(|start| !same_value(value, &start))
    })
}

/// What a new layer, mask, shape or effect has there.
fn starting_value(stage: &Stage, layer: &PrimPath, path: &PrimPath, attr: &str) -> Option<Value> {
    let view = stage.prim(path)?;
    if let Some(id) = bae_model::effect::param_id(attr) {
        let name = query::static_value(&view, "match_name")?;
        let def = crate::effects::definition(name.as_str()?)?;
        return bae_motion::effect::instance_default(stage, layer, def.param(id)?);
    }
    let kind = query::layer_kind(stage, layer).unwrap_or_default();
    // (Where a camera or a light starts depends on more than its comp.)
    if path == layer && !matches!(kind.as_str(), "camera" | "light") {
        let middle = |[w, h]: [f64; 2]| Value::Vec3([w / 2.0, h / 2.0, 0.0]);
        match attr {
            "transform:position" => {
                let comp = query::comp_info(stage, &query::owning_comp(stage, layer)?)?;
                return Some(middle([f64::from(comp.width), f64::from(comp.height)]));
            }
            "transform:anchor_point" if !matches!(kind.as_str(), "null" | "shape" | "text") => {
                let source = view.value("source")?.as_prim_ref()?.clone();
                let (size, _) = bae_motion::layer::source_size_and_duration(stage, &source)?;
                return Some(middle(size));
            }
            "transform:opacity" if kind == "null" => return Some(Value::Float(0.0)),
            _ => {}
        }
    }
    schema::attr_def(view.prim_type()?, attr)?
        .default
        .to_value()
}

/// The same but for what is lost in calculating.
fn same_value(a: &Value, b: &Value) -> bool {
    let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
    match (a, b) {
        (Value::Float(a), Value::Float(b)) => near(&[*a], &[*b]),
        (Value::Vec2(a), Value::Vec2(b)) => near(a, b),
        (Value::Vec3(a), Value::Vec3(b)) => near(a, b),
        (Value::Color(a), Value::Color(b)) => near(a, b),
        _ => a == b,
    }
}

/// `nodes` without the properties not in `shows` and the groups left empty;
/// what is in a group not `named` takes its place.
fn keep_shown(
    nodes: Vec<Node>,
    shows: &dyn Fn(&PrimPath, &str) -> bool,
    named: &dyn Fn(&str) -> bool,
    out: &mut Vec<Node>,
) {
    for node in nodes {
        match node {
            Node::Group {
                id,
                label,
                children,
            } if named(&id) => {
                let mut kept = Vec::new();
                keep_shown(children, shows, named, &mut kept);
                if !kept.is_empty() {
                    out.push(Node::Group {
                        id,
                        label,
                        children: kept,
                    });
                }
            }
            Node::Group { children, .. } => keep_shown(children, shows, named, out),
            Node::Prop {
                ref path, ref attr, ..
            } if shows(path, attr) => out.push(node),
            Node::Prop { .. } => {}
        }
    }
}

/// The groups that keep their row above the properties U lists (AE 26.2): each
/// mask and effect, a text selector, the transform of a shape group, a light's
/// options. Masks, Effects, Transform, a shape or an animator have none: what
/// they hold is listed under the layer itself.
fn named_when_revealed(layer: &PrimPath, id: &str) -> bool {
    let Some((owner, rest)) = id.split_once('#') else {
        // A motion tracker and its points.
        return true;
    };
    if owner != layer.as_str() {
        return rest != "animator";
    }
    let inside = |folder: &str| rest.starts_with(&format!("{layer}/{folder}/"));
    rest == "light_options"
        || inside("masks")
        || inside("effects")
        || rest.starts_with('/') && rest.ends_with("#transform")
}

/// A data layer's Data group: Number of Rows (CSV / TSV), then Outline with
/// the file's values as AE names them (`bae_model::data`).
pub(crate) fn data_node(stage: &Stage, layer: &PrimPath) -> Option<Node> {
    use bae_model::data::{NodeKind, OutlineNode};
    let (_, data) = bae_motion::data::layer_data(stage, layer)?;
    fn walk(layer: &PrimPath, nodes: &[OutlineNode]) -> Vec<Node> {
        nodes
            .iter()
            .map(|n| match &n.kind {
                NodeKind::Group(children) => Node::Group {
                    id: format!("{layer}#{}", bae_motion::data::stream_attr(&n.path)),
                    label: n.name.clone(),
                    children: walk(layer, children),
                },
                _ => Node::Prop {
                    path: layer.clone(),
                    attr: bae_motion::data::stream_attr(&n.path),
                    label: n.name.clone(),
                },
            })
            .collect()
    }
    let mut children = Vec::new();
    if data.rows().is_some() {
        children.push(Node::Prop {
            path: layer.clone(),
            attr: bae_motion::data::ROWS.into(),
            label: tr("Number of Rows").into(),
        });
    }
    children.push(Node::Group {
        id: format!("{layer}#data/outline"),
        label: "Outline".into(),
        children: walk(layer, &data.outline()),
    });
    Some(Node::Group {
        id: format!("{layer}#data"),
        label: tr("Data").into(),
        children,
    })
}

/// A pre-comp layer's Essential Properties: one row per property its comp
/// publishes (the layer's `essential:` attribute), groups as groups.
pub(crate) fn essential_nodes(stage: &Stage, layer: &PrimPath) -> Vec<Node> {
    use bae_model::essential;
    let Some(comp) = essential::layer_comp(stage, layer) else {
        return Vec::new();
    };
    let Some(folder) = essential::folder(&comp) else {
        return Vec::new();
    };
    fn walk(stage: &Stage, layer: &PrimPath, parent: &PrimPath) -> Vec<Node> {
        let mut out = Vec::new();
        for entry in stage.children(parent) {
            let Some(view) = stage.prim(&entry) else {
                continue;
            };
            let name = bae_motion::query::static_value(&view, "name")
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| entry.name().to_owned());
            if view.is_a(&PrimType::ESSENTIAL_GROUP) {
                let children = walk(stage, layer, &entry);
                if !children.is_empty() {
                    out.push(Node::Group {
                        id: format!("{layer}#essential/{}", entry.name()),
                        label: name,
                        children,
                    });
                }
            } else if view.is_a(&PrimType::ESSENTIAL_PROPERTY) {
                out.push(Node::Prop {
                    path: layer.clone(),
                    attr: essential::override_attr(&entry),
                    label: name,
                });
            }
        }
        out
    }
    walk(stage, layer, &folder)
}
