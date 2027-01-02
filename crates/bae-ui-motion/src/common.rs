//! Helpers shared by the motion panels: the session resource, a cached evaluator,
//! time formatting, property labels and value editors that turn edits into commands.

use std::borrow::Cow;
use std::sync::Arc;

use bae_anim::Evaluator;
use bae_app::Resources;
use bae_model::{LayerKind, PrimPath, PrimType, Stage, StageEvent, Time, Value};
use bae_motion::KeyRef;
use bae_motion::query::{self, CompInfo};
use bae_ui::Accessible as _;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::theme::{self, color};
use bae_ui::widgets::{self, HotNumber};
use bae_ui::{PanelContext, tr};

mod time_style;
use egui::{Color32, Id, Ui};
use serde_json::json;
pub(crate) use time_style::TimeStyle;

use crate::args;
use crate::session::{Pending, Scrub, SharedSession};

/// The session resource (inserted by [`crate::MotionUiModule`]); a private one when
/// the app did not insert it (tests, other hosts).
/// Preferences the motion commands read (Default Spatial Interpolation to Linear),
/// pushed to them when they change. Every motion panel calls this once a frame
/// through [`session`]; it is an atomic compare when nothing changed.
fn sync_prefs(resources: &Resources) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEEN: AtomicU64 = AtomicU64::new(u64::MAX);
    let Some(store) = resources.get::<Arc<bae_prefs::PrefsStore>>() else {
        return;
    };
    let generation = store.generation();
    if SEEN.swap(generation, Ordering::Relaxed) != generation {
        bae_motion::set_default_spatial_linear(
            store
                .current()
                .bool(bae_prefs::keys::DEFAULT_SPATIAL_LINEAR),
        );
    }
}

/// Where the open project is saved: a worker that draws it finds its footage
/// from there ([`bae_render::AssetFiles::open`], also what is inside a
/// `.baez`).
pub(crate) fn project_place(resources: &Resources) -> Option<std::path::PathBuf> {
    resources.get::<bae_ui::files::ProjectFile>()?.get()
}

/// Expression fields (timeline rows, Graph Editor): font size and colours from
/// Preferences > Scripting & Expressions > Expression Editor (AE defaults without a
/// preferences store). Returns (font, text colour, background).
pub(crate) fn expression_style(
    resources: &Resources,
) -> (egui::FontId, egui::Color32, egui::Color32) {
    let rgb = |c: [u8; 3]| egui::Color32::from_rgb(c[0], c[1], c[2]);
    match resources.get::<Arc<bae_prefs::PrefsStore>>() {
        Some(store) => {
            let p = store.display();
            (
                egui::FontId::monospace(p.int(bae_prefs::keys::EXPR_FONT_SIZE).clamp(6, 72) as f32),
                rgb(p.color("scripting_expressions.expr_color_default")),
                rgb(p.color("scripting_expressions.expr_color_background")),
            )
        }
        None => (
            egui::FontId::monospace(12.0),
            egui::Color32::from_rgb(0xcc, 0xcc, 0xcc),
            egui::Color32::from_rgb(0x1d, 0x1d, 0x1d),
        ),
    }
}

pub(crate) fn session(resources: &Resources) -> SharedSession {
    sync_prefs(resources);
    resources
        .get::<SharedSession>()
        .cloned()
        .unwrap_or_else(|| {
            thread_local! {
                static LOCAL: SharedSession = SharedSession::default();
            }
            LOCAL.with(Clone::clone)
        })
}

/// [`crate::session::Session::sync`] with what the preferences say of the comps' times.
pub(crate) fn sync_session(cx: &PanelContext<'_>, session: &SharedSession) {
    let prefs = crate::prefs::current(cx.resources);
    let mut s = session.lock();
    s.go_together(prefs.bool("composition.synchronize_time_all_related_items"));
    s.sync(cx.stage);
}

/// A panel evaluator that invalidates only the compositions touched by an edit.
#[derive(Default)]
pub(crate) struct EvalCache {
    eval: Evaluator,
    changes: StageChanges,
}

#[derive(Default)]
pub(crate) struct StageChanges {
    revision: Option<u64>,
}

impl StageChanges {
    /// Visit new edits once. A missing event means the project was replaced or
    /// the consumer fell behind the stage's retained history.
    pub(crate) fn sync(
        &mut self,
        stage: &Stage,
        mut apply: impl FnMut(Option<&StageEvent>),
    ) -> bool {
        let revision = stage.revision();
        if self.revision == Some(revision) {
            return false;
        }
        let previous = self.revision.replace(revision).unwrap_or(revision);
        if let Some(events) = stage.changes_since(previous) {
            for event in events {
                apply(Some(event));
            }
        } else {
            apply(None);
        }
        true
    }
}

impl EvalCache {
    pub(crate) fn get(&mut self, stage: &Stage) -> &mut Evaluator {
        self.changes.sync(stage, |event| match event {
            Some(event) => self.eval.invalidate(event),
            None => self.eval.clear(),
        });
        &mut self.eval
    }
}

/// The layers of `comp` that came, went or moved since `revision`, and those
/// something was changed in that an attribute `read` says so of may show;
/// `None` when all of them may be others. What looks at every layer looks at
/// these alone when somebody pastes a thousand, which come in over many frames.
pub(crate) fn changed_layers(
    stage: &Stage,
    comp: &PrimPath,
    revision: u64,
    read: impl Fn(&str) -> bool,
) -> Option<std::collections::HashSet<PrimPath>> {
    use bae_model::Change;
    let mut changed = std::collections::HashSet::new();
    if revision == stage.revision() {
        return Some(changed);
    }
    let folder = query::layers_folder(comp);
    let matters = |change: &&Change| match change {
        Change::AttrChanged { attr, .. } => read(attr),
        _ => true,
    };
    let events = stage.changes_since(revision)?;
    for change in events.flat_map(|e| &e.changes).filter(matters) {
        let from = match change {
            Change::PrimMoved { from, .. } => Some(from),
            _ => None,
        };
        for path in from.into_iter().chain([change.path()]) {
            match path.child_of_holding(&folder) {
                Some(layer) => _ = changed.insert(layer),
                None if path.is_prefix_of(&folder) => return None,
                None => {}
            }
        }
    }
    Some(changed)
}

/// Paths to look paths up in from a loop over a comp's layers: a set when
/// there are many (a list lookup per layer, with every layer of a
/// 1000-layer comp selected, was a million path comparisons a frame).
pub(crate) enum PathSet<'a> {
    List(&'a [PrimPath]),
    Set(std::collections::HashSet<&'a PrimPath>),
}

impl<'a> PathSet<'a> {
    pub(crate) fn new(paths: &'a [PrimPath]) -> Self {
        if paths.len() > 16 {
            Self::Set(paths.iter().collect())
        } else {
            Self::List(paths)
        }
    }

    pub(crate) fn contains(&self, path: &PrimPath) -> bool {
        match self {
            Self::List(list) => list.contains(path),
            Self::Set(set) => set.contains(path),
        }
    }
}

/// The layers of `comp` that are in `paths`, in the comp's order.
pub(crate) fn layers_in<'a>(
    comp: &'a bae_anim::EvaluatedComp,
    paths: &'a [PrimPath],
) -> impl Iterator<Item = &'a bae_anim::EvaluatedLayer> + 'a {
    let set = PathSet::new(paths);
    comp.layers.iter().filter(move |l| set.contains(&l.path))
}

/// The layers of `comp` at `paths`, in the order of `paths` (those it has).
pub(crate) fn layers_at<'a>(
    comp: &'a bae_anim::EvaluatedComp,
    paths: &'a [PrimPath],
) -> impl Iterator<Item = &'a bae_anim::EvaluatedLayer> + 'a {
    // The first layer of a path wins, as with `EvaluatedComp::layer`.
    let index: Option<std::collections::HashMap<&PrimPath, &bae_anim::EvaluatedLayer>> =
        (paths.len() > 16).then(|| comp.layers.iter().rev().map(|l| (&l.path, l)).collect());
    paths.iter().filter_map(move |p| match &index {
        Some(index) => index.get(p).copied(),
        None => comp.layer(p),
    })
}

/// The [`EvalCache`] actions share when they need a comp evaluated (an
/// arrow-key nudge needs the selected layers' current transforms): compiled
/// comps survive between calls and an edit recompiles only the layers it
/// touched, instead of compiling the whole comp on every key press, and
/// evaluates only those again ([`Evaluator::evaluate_comp_shared`]). Nothing
/// sets overrides or image samples on it, so it gives the values a throwaway
/// [`Evaluator`] gives.
#[derive(Clone, Default)]
pub(crate) struct ActionEval(Arc<std::sync::Mutex<EvalCache>>);

impl ActionEval {
    /// `comp` at comp time `time`.
    pub(crate) fn evaluate_comp(
        &self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
    ) -> Result<Arc<bae_anim::EvaluatedComp>, bae_anim::EvalError> {
        let mut cache = self.0.lock().unwrap_or_else(|e| e.into_inner());
        cache.get(stage).evaluate_comp_shared(stage, comp, time)
    }

    /// [`current_value`] of `attr` of `path` at comp time `time`.
    pub(crate) fn value(
        &self,
        stage: &Stage,
        path: &PrimPath,
        attr: &str,
        time: Time,
    ) -> Option<Value> {
        let mut cache = self.0.lock().unwrap_or_else(|e| e.into_inner());
        current_value(cache.get(stage), stage, path, attr, time)
    }
}

/// The app's [`ActionEval`] (a thread's own without one, as in panel tests).
pub(crate) fn action_eval(resources: &Resources) -> ActionEval {
    resources.get::<ActionEval>().cloned().unwrap_or_else(|| {
        thread_local! {
            static LOCAL: ActionEval = ActionEval::default();
        }
        LOCAL.with(Clone::clone)
    })
}

/// `0:00:01:00` timecode of a comp time (AE's default display).
pub(crate) fn timecode(info: &CompInfo, t: Time) -> String {
    let frame = info.frame_rate.time_to_frame(t + info.display_start);
    widgets::timecode(frame, info.frame_rate.as_f64())
}

/// A duration as timecode (from 0, ignoring the comp's start timecode).
pub(crate) fn duration_code(info: &CompInfo, d: Time) -> String {
    widgets::timecode(info.frame_rate.time_to_frame(d), info.frame_rate.as_f64())
}

/// Frame number of a comp time.
pub(crate) fn frame_of(info: &CompInfo, t: Time) -> i64 {
    info.frame_rate.time_to_frame(t)
}

/// English label of a property (displayed through `tr`).
/// Integer properties AE shows as a dropdown: their values and names.
pub(crate) fn int_choices(attr: &str) -> Option<&'static [(i64, &'static str)]> {
    match attr {
        "material:casts_shadows"
        | "material:accepts_shadows"
        | "material:appears_in_reflections" => Some(&[(0, "Off"), (1, "On"), (2, "Only")]),
        "geometry:bevel_style" => {
            Some(&[(1, "None"), (2, "Angular"), (3, "Concave"), (4, "Convex")])
        }
        "geometry:bevel_direction" => Some(&[(1, "Outward"), (2, "Inward")]),
        "camera:iris_shape" => Some(&[
            (1, "Fast Rectangle"),
            (3, "Triangle"),
            (4, "Square"),
            (5, "Pentagon"),
            (6, "Hexagon"),
            (7, "Heptagon"),
            (8, "Octagon"),
            (9, "Nonagon"),
            (10, "Decagon"),
        ]),
        _ => None,
    }
}

/// The registered name of OpenType variation axis `tag` (Weight for
/// `wght`); other axes go by their tag.
pub(crate) fn font_axis_name(tag: &str) -> &str {
    match tag {
        "wght" => "Weight",
        "wdth" => "Width",
        "slnt" => "Slant",
        "ital" => "Italic",
        "opsz" => "Optical Size",
        _ => tag,
    }
}

/// What a font axis of BAE up to 0.2.11 is, said over its name.
pub(crate) const OFFSET_AXIS: &str = "Added to where the font is on this axis. A font axis added now is the axis' own number, as in After Effects.";

pub(crate) fn attr_label(prim_type: Option<&PrimType>, attr: &str, three_d: bool) -> String {
    // A variable font axis: AE's "Font Axis @0" with the axis's name.
    let axis = |title: &str, tag| bae_ui::tr(title).replace("@0", bae_ui::tr(font_axis_name(tag)));
    if let Some(tag) = attr.strip_prefix(bae_model::font_axis::PREFIX) {
        return axis("Font Axis @0", tag);
    }
    // One of BAE up to 0.2.11 ([`OFFSET_AXIS`]).
    if let Some(tag) = attr.strip_prefix(bae_model::schema::TEXT_AXIS_PREFIX) {
        return axis("Font Axis @0 (offset)", tag);
    }
    let fixed = match attr {
        "audio:levels" => "Audio Levels",
        "time_remap" => "Time Remap",
        "model:clip" => "Animation Name",
        "model:after_end" => "At the End",
        "transform:anchor_point" => "Anchor Point",
        "transform:position" => "Position",
        "transform:position_x" => "X Position",
        "transform:position_y" => "Y Position",
        "transform:position_z" => "Z Position",
        "transform:scale" => "Scale",
        "transform:rotation" if three_d => "Z Rotation",
        "transform:rotation" => "Rotation",
        "transform:rotation_x" => "X Rotation",
        "transform:rotation_y" => "Y Rotation",
        "transform:orientation" => "Orientation",
        "transform:opacity" => "Opacity",
        "transform:point_of_interest" => "Point of Interest",
        "transform:skew" => "Skew",
        "transform:skew_axis" => "Skew Axis",
        "text:source" => "Source Text",
        "text:path" => "Path",
        "text:reverse_path" => "Reverse Path",
        "text:perpendicular_to_path" => "Perpendicular To Path",
        "text:force_alignment" => "Force Alignment",
        "text:first_margin" => "First Margin",
        "text:last_margin" => "Last Margin",
        "text:fill_and_stroke" => "Fill & Stroke",
        "text:character_blend" => "Inter-Character Blending",
        "text:anchor_grouping" => "Anchor Point Grouping",
        "text:grouping_alignment" => "Grouping Alignment",
        // Text animators (AE: Animator N > Range Selector N, properties).
        "animator:anchor_point" => "Anchor Point",
        "animator:position" => "Position",
        "animator:scale" => "Scale",
        "animator:skew" => "Skew",
        "animator:skew_axis" => "Skew Axis",
        "animator:rotation" if three_d => "Z Rotation",
        "animator:rotation" => "Rotation",
        "animator:rotation_x" => "X Rotation",
        "animator:rotation_y" => "Y Rotation",
        "animator:opacity" => "Opacity",
        "animator:fill_color" => "Fill Color",
        "animator:fill_hue" => "Fill Hue",
        "animator:fill_saturation" => "Fill Saturation",
        "animator:fill_brightness" => "Fill Brightness",
        "animator:fill_opacity" => "Fill Opacity",
        "animator:stroke_color" => "Stroke Color",
        "animator:stroke_hue" => "Stroke Hue",
        "animator:stroke_saturation" => "Stroke Saturation",
        "animator:stroke_brightness" => "Stroke Brightness",
        "animator:stroke_opacity" => "Stroke Opacity",
        "animator:stroke_width" => "Stroke Width",
        "animator:tracking_type" => "Tracking Type",
        "animator:tracking" => "Tracking Amount",
        "animator:line_anchor" => "Line Anchor",
        "animator:line_spacing" => "Line Spacing",
        "animator:character_alignment" => "Character Alignment",
        "animator:character_range" => "Character Range",
        "animator:character_value" => "Character Value",
        "animator:character_offset" => "Character Offset",
        "animator:blur" => "Blur",
        // AE's Chinese UI says 起始 here but 开始 for Trim Paths.
        "start" if prim_type == Some(&PrimType::TEXT_SELECTOR) => {
            return match bae_ui::i18n::lang() {
                bae_ui::i18n::Lang::Zh => "起始".into(),
                _ => "Start".into(),
            };
        }
        "end" if prim_type == Some(&PrimType::TEXT_SELECTOR) => "End",
        "offset" if prim_type == Some(&PrimType::TEXT_SELECTOR) => "Offset",
        "units" => "Units",
        "based_on" => "Based On",
        "mode" if prim_type == Some(&PrimType::TEXT_SELECTOR) => "Mode",
        "amount" | "expression_amount" => "Amount",
        "shape" if prim_type == Some(&PrimType::TEXT_SELECTOR) => "Shape",
        "smoothness" => "Smoothness",
        "ease_high" => "Ease High",
        "ease_low" => "Ease Low",
        "randomize_order" => "Randomize Order",
        "random_seed" => "Random Seed",
        "max_amount" => "Max Amount",
        "min_amount" => "Min Amount",
        "wiggles_per_second" => "Wiggles/Second",
        "correlation" => "Correlation",
        "temporal_phase" => "Temporal Phase",
        "spatial_phase" => "Spatial Phase",
        "lock_dimensions" => "Lock Dimensions",
        // Trim Paths, Repeater, Offset Paths, Round Corners, Twist, Pucker & Bloat, Zig Zag.
        "trim:start" => "Start",
        "trim:end" => "End",
        "trim:offset" | "repeater:offset" => "Offset",
        "trim:mode" => "Trim Multiple Shapes",
        "repeater:copies" | "offset:copies" => "Copies",
        "repeater:composite" => "Composite",
        "repeater:anchor_point" => "Anchor Point",
        "repeater:position" => "Position",
        "repeater:rotation" => "Rotation",
        "repeater:start_opacity" => "Start Opacity",
        "repeater:end_opacity" => "End Opacity",
        "offset:amount" | "pucker_bloat:amount" => "Amount",
        "offset:line_join" => "Line Join",
        "offset:miter_limit" => "Miter Limit",
        "offset:copy_offset" => "Copy Offset",
        "round_corners:radius" => "Radius",
        "twist:angle" => "Angle",
        // (“Center” is 居中 elsewhere.)
        "twist:center" => {
            return match bae_ui::i18n::lang() {
                bae_ui::i18n::Lang::Zh => "中心".into(),
                _ => "Center".into(),
            };
        }
        "zig_zag:size" => "Size",
        "zig_zag:detail" => "Ridges per segment",
        "zig_zag:points" => "Points",
        // Wiggle Paths and Wiggle Transform.
        "wiggle_paths:size" => "Size",
        "wiggle_paths:detail" => "Detail",
        "wiggle_paths:points" => "Points",
        "wiggle_paths:frequency" | "wiggle_transform:frequency" => "Wiggles/Second",
        "wiggle_paths:correlation" | "wiggle_transform:correlation" => "Correlation",
        "wiggle_paths:temporal_phase" | "wiggle_transform:temporal_phase" => "Temporal Phase",
        "wiggle_paths:spatial_phase" | "wiggle_transform:spatial_phase" => "Spatial Phase",
        "wiggle_paths:seed" | "wiggle_transform:seed" => "Random Seed",
        "wiggle_transform:anchor_point" => "Anchor Point",
        "wiggle_transform:position" => "Position",
        "wiggle_transform:rotation" => "Rotation",
        // AE's Chinese UI says 比例 here, not 缩放.
        "wiggle_transform:scale" | "repeater:scale" => {
            return match bae_ui::i18n::lang() {
                bae_ui::i18n::Lang::Zh => "比例".into(),
                _ => "Scale".into(),
            };
        }
        "size" => "Size",
        "position" => "Position",
        "roundness" => "Roundness",
        "points" => "Points",
        "rotation" => "Rotation",
        "inner_radius" => "Inner Radius",
        "outer_radius" => "Outer Radius",
        "inner_roundness" => "Inner Roundness",
        "outer_roundness" => "Outer Roundness",
        "color" => "Color",
        // Gradient Fill / Gradient Stroke.
        "gradient_type" => "Type",
        "start_point" => "Start Point",
        "end_point" => "End Point",
        // AE's Chinese UI says 比例 here, not 缩放.
        "gradient_scale" => {
            return match bae_ui::i18n::lang() {
                bae_ui::i18n::Lang::Zh => "比例".into(),
                _ => "Scale".into(),
            };
        }
        "gradient_rotation" => "Rotation",
        "composite" => "Composite",
        "fill_rule" => "Fill Rule",
        "line_cap" => "Line Cap",
        "line_join" => "Line Join",
        "miter_limit" => "Miter Limit",
        // A stroke's Dashes, Taper and Wave.
        "dash_1" => "Dash",
        "gap_1" => "Gap",
        "dash_2" => "Dash 2",
        "gap_2" => "Gap 2",
        "dash_3" => "Dash 3",
        "gap_3" => "Gap 3",
        "dash_offset" => "Offset",
        "taper:units" => "Length Units",
        "taper:start_length" | "taper:start_length_px" => "Start Length",
        "taper:end_length" | "taper:end_length_px" => "End Length",
        "taper:start_width" => "Start Width",
        "taper:end_width" => "End Width",
        "taper:start_ease" => "Start Ease",
        "taper:end_ease" => "End Ease",
        "wave:amount" => "Amount",
        "wave:units" => "Units",
        "wave:wavelength" => "Wavelength",
        // AE's Chinese UI: 环形 for the property, 周期 in the Units menu.
        "wave:cycles" => {
            return match bae_ui::i18n::lang() {
                bae_ui::i18n::Lang::Zh => "环形".into(),
                _ => "Cycles".into(),
            };
        }
        "wave:phase" => "Phase",
        "highlight_length" => "Highlight Length",
        "highlight_angle" => "Highlight Angle",
        "colors" => "Colors",
        "opacity" if prim_type == Some(&PrimType::MASK) => "Mask Opacity",
        "opacity" => "Opacity",
        bae_model::effect::OPACITY_ATTR => "Effect Opacity",
        "width" => "Stroke Width",
        "path" if prim_type == Some(&PrimType::MASK) => "Mask Path",
        "path" => "Path",
        "feather" => "Mask Feather",
        "expansion" => "Mask Expansion",
        "camera:zoom" => "Zoom",
        "camera:depth_of_field" => "Depth of Field",
        "camera:focus_distance" => "Focus Distance",
        "camera:aperture" => "Aperture",
        "camera:blur_level" => "Blur Level",
        "camera:iris_shape" => "Iris Shape",
        "camera:iris_rotation" => "Iris Rotation",
        "camera:iris_roundness" => "Iris Roundness",
        "camera:iris_aspect_ratio" => "Iris Aspect Ratio",
        "camera:iris_diffraction_fringe" => "Iris Diffraction Fringe",
        "camera:highlight_gain" => "Highlight Gain",
        "camera:highlight_threshold" => "Highlight Threshold",
        "camera:highlight_saturation" => "Highlight Saturation",
        // AE 26 parametric meshes' Mesh Options.
        "mesh:width" => "Width",
        "mesh:height" => "Height",
        "mesh:depth" => "Depth",
        "mesh:length" => "Length",
        "mesh:radius" => "Radius",
        "mesh:sides" => "Sides",
        "mesh:ring_radius" => "Ring Radius",
        "mesh:pipe_radius" => "Pipe Radius",
        "mesh:ring_sides" => "Ring Sides",
        "mesh:pipe_sides" => "Pipe Sides",
        "mesh:top_radius" => "Top Radius",
        "mesh:bottom_radius" => "Bottom Radius",
        "mesh:slice_start" => "Slice Start",
        "mesh:slice_end" => "Slice End",
        "mesh:invert_slice" => "Invert Slice",
        "mesh:smoothing_angle" => "Smoothing Angle",
        "mesh:corner_radius" => "Corner Radius",
        "mesh:corner_sides" => "Corner Sides",
        "mesh:top_cap" => "Top Cap",
        "mesh:bottom_cap" => "Bottom Cap",
        "mesh:slice_caps" => "Slice Caps",
        "mesh:caps" => "Caps",
        "mesh:bevel_radius" => "Radius",
        "mesh:bevel_sides" => "Sides",
        "mesh:bevel_top_radius" => "Top Radius",
        "mesh:bevel_top_sides" => "Top Sides",
        "mesh:bevel_bottom_radius" => "Bottom Radius",
        "mesh:bevel_bottom_sides" => "Bottom Sides",
        "mesh:base_color" => "Base Color",
        "mesh:roughness" => "Roughness",
        "mesh:metallic" => "Metallic",
        "mesh:emission_color" => "Emission Color",
        "mesh:emission_intensity" => "Emission Intensity",
        "light:intensity" => "Intensity",
        "light:color" => "Color",
        "light:cone_angle" => "Cone Angle",
        "light:cone_feather" => "Cone Feather",
        "light:falloff" => "Falloff",
        "light:radius" => "Radius",
        "light:falloff_distance" => "Falloff Distance",
        "light:casts_shadows" | "material:casts_shadows" => "Casts Shadows",
        "light:shadow_darkness" => "Shadow Darkness",
        "light:shadow_diffusion" => "Shadow Diffusion",
        "light:source" => "Source",
        "light:background_visible" => "Background Visible",
        "light:background_opacity" => "Background Opacity",
        "light:background_blur" => "Background Blur",
        "material:light_transmission" => "Light Transmission",
        "material:accepts_shadows" => "Accepts Shadows",
        "material:accepts_lights" => "Accepts Lights",
        "material:shadow_color" => "Shadow Color",
        "material:appears_in_reflections" => "Appears in Reflections",
        "material:reflection_intensity" => "Reflection Intensity",
        "material:reflection_sharpness" => "Reflection Sharpness",
        "material:reflection_rolloff" => "Reflection Rolloff",
        "material:transparency" => "Transparency",
        "material:transparency_rolloff" => "Transparency Rolloff",
        "material:index_of_refraction" => "Index of Refraction",
        "geometry:bevel_style" => "Bevel Style",
        "geometry:bevel_direction" => "Bevel Direction",
        "geometry:bevel_depth" => "Bevel Depth",
        "geometry:hole_bevel_depth" => "Hole Bevel Depth",
        "geometry:extrusion_depth" => "Extrusion Depth",
        // AE's Chinese UI calls the material's Ambient 周围 (the light type is 环境).
        "material:ambient" => {
            return match bae_ui::i18n::lang() {
                bae_ui::i18n::Lang::Zh => "周围".into(),
                _ => "Ambient".into(),
            };
        }
        "material:diffuse" => "Diffuse",
        "material:specular_intensity" => "Specular Intensity",
        "material:specular_shininess" => "Specular Shininess",
        "material:metal" => "Metal",
        other => {
            // Effect parameters and unknown attributes: a readable form of the name.
            let s = other.rsplit(':').next().unwrap_or(other).replace('_', " ");
            let mut c = s.chars();
            return match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => s,
            };
        }
    };
    tr(fixed).to_owned()
}

/// A layer's Audio Levels: decibels, the left side first.
pub(crate) const LEVELS: &str = "audio:levels";

/// The loudest a level is dragged to; typed ones go up to 24 (AE 26.2.1).
pub(crate) const LEVEL_DRAGGED: f64 = 12.0;

/// Unit drawn after a value.
fn suffix(attr: &str) -> &'static str {
    match attr {
        "transform:scale"
        | "transform:opacity"
        | "opacity"
        | bae_model::effect::OPACITY_ATTR
        | "roundness"
        | "inner_roundness"
        | "outer_roundness"
        | "text:grouping_alignment"
        | "gradient_scale"
        | "wiggle_transform:scale"
        | "trim:start"
        | "trim:end"
        | "repeater:scale"
        | "repeater:start_opacity"
        | "repeater:end_opacity"
        | "taper:start_length"
        | "taper:end_length"
        | "taper:start_width"
        | "taper:end_width"
        | "taper:start_ease"
        | "taper:end_ease"
        | "wave:amount" => "%",
        "transform:rotation"
        | "transform:rotation_x"
        | "transform:rotation_y"
        | "transform:orientation"
        | "rotation"
        | "transform:skew"
        | "transform:skew_axis"
        | "gradient_rotation"
        | "wiggle_transform:rotation"
        | "trim:offset"
        | "repeater:rotation"
        | "twist:angle"
        | "wave:phase" => "°",
        LEVELS => "dB",
        // (Of a mask.)
        "feather" | "expansion" => tr(" pixels"),
        _ => "",
    }
}

fn decimals(attr: &str) -> usize {
    match attr {
        "transform:opacity" | "opacity" | bae_model::effect::OPACITY_ATTR | "points" => 0,
        LEVELS => 2,
        _ => 1,
    }
}

/// What a value editor did this frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Edit {
    None,
    /// A value is being typed: nothing changes yet, but the user is editing
    /// it (others on a shared project see so).
    Typing,
    /// Being dragged: preview only.
    Live(Value),
    /// Finished: run the command.
    Commit(Value),
    /// Given up: what was previewed is gone.
    Cancel,
}

/// The color swatch of a property in the Timeline and in Effect Controls.
const SWATCH: egui::Vec2 = egui::Vec2::new(32.0, 14.0);

pub(crate) enum Num {
    None,
    Typing,
    Live(f64),
    /// A drag has ended.
    Commit(f64),
    /// A number was typed.
    Typed(f64),
}

/// A hot number whose scrubbed value is kept until the drag ends (one command per drag).
/// Moves the cursor of a left-to-right row to `x` (no-op when past it).
pub(crate) fn goto(ui: &mut Ui, x: f32) {
    let gap = x - ui.cursor().left();
    if gap > 0.0 {
        ui.add_space(gap);
    }
}

/// The least and greatest number of `attr` of the prim at `path`.
pub(crate) fn value_range(stage: &Stage, path: &PrimPath, attr: &str) -> Option<(f64, f64)> {
    match attr.strip_prefix(bae_model::schema::TEXT_AXIS_PREFIX) {
        Some(tag) => offset_range(stage, path, tag),
        None => bae_anim::value_range(&stage.prim(path)?, attr),
    }
}

/// How far down and up the offset of a font axis of BAE up to 0.2.11 takes the text's font: what is
/// beyond is drawn as that. `None`: its characters are not in one font, or that is not known.
fn offset_range(stage: &Stage, animator: &PrimPath, tag: &str) -> Option<(f64, f64)> {
    let layer = query::owning_layer(stage, animator)?;
    let doc = bae_motion::text_paste::document_at(stage, &layer, Time::ZERO)?;
    let font = &doc.style.font;
    if doc.runs.iter().any(|run| run.style.font != *font) {
        return None;
    }
    let axes = crate::ae_panels::character::font_axes(font);
    let at = axes.iter().position(|axis| axis.tag == tag)?;
    let (axis, own) = (
        &axes[at],
        *crate::ae_panels::character::font_place(font)?.get(at)?,
    );
    Some((f64::from(axis.min - own), f64::from(axis.max - own)))
}

/// `value` as it is shown: an offset an older project has beyond the font's end is that end, as it
/// is drawn. The project is not written for that.
pub(crate) fn within_font<'a>(
    attr: &str,
    value: &'a Value,
    range: Option<(f64, f64)>,
) -> Cow<'a, Value> {
    match (value, range) {
        (Value::Float(v), Some((least, most)))
            if attr.starts_with(bae_model::schema::TEXT_AXIS_PREFIX) && least <= most =>
        {
            Cow::Owned(Value::Float(v.clamp(least, most)))
        }
        _ => Cow::Borrowed(value),
    }
}

/// The decimals of a font axis that is only a few long (Skia's Weight, 0.48 to 3.2); `None`: as any.
pub(crate) fn axis_places(attr: &str, range: Option<(f64, f64)>) -> Option<usize> {
    let axis = attr.starts_with(bae_model::font_axis::PREFIX)
        || attr.starts_with(bae_model::schema::TEXT_AXIS_PREFIX);
    (axis && range.is_some_and(|(least, most)| most - least < 5.0)).then_some(2)
}

/// A pick whip frames only the name and the number under the pointer.
pub(crate) fn whip_border(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_stroke(
        rect,
        3.,
        egui::Stroke::new(2., egui::Color32::from_gray(115)),
        egui::StrokeKind::Inside,
    );
}

/// How a value editor draws its numbers.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NumStyle {
    pub whip_target: Option<egui::Pos2>,
    /// Each number in a field this wide with the gray underline, the next
    /// one `step` on from the first (AE 26's Properties panel).
    pub field: Option<(f32, f32)>,
    /// Whole values without decimals ("960", "100%", "0x+0°").
    pub trim: bool,
    /// Components (bit 0 = X …) that differ across the edited properties:
    /// shown as "–" (AE 26's Properties panel with several layers or
    /// shapes selected).
    pub mixed: u8,
    /// Scale's or Size's Constrain Proportions chain is off: the components
    /// change on their own.
    pub unlinked: bool,
    /// The least and greatest number that can be entered
    /// ([`bae_anim::value_range`]).
    pub range: Option<(f64, f64)>,
    /// A plus before what is not negative ("+4.40").
    pub plus: bool,
    /// One half of an angle: show the normalized preview, keep the full drag distance.
    pub angle_part: bool,
    /// As many decimals, not what the property has.
    pub places: Option<usize>,
    /// Decibels written and typed as the share of the loudness they leave, in percent.
    pub share: bool,
    /// The number typing begins with, where it is not the one that is shown: the value
    /// under an expression (AE).
    pub own: Option<f64>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn number(
    ui: &mut Ui,
    id: Id,
    model: f64,
    attr: &str,
    suffix: &str,
    name: &str,
    tint: Color32,
    style: NumStyle,
) -> Num {
    let key = id.with("scrub");
    let held = ui.data(|d| d.get_temp::<f64>(key));
    let mut v = held.unwrap_or(model);
    let places = style.places.unwrap_or_else(|| decimals(attr));
    // AE's Properties panel drops a whole value's decimals ("960", "100%").
    let mixed = style.mixed & 1 != 0;
    let display = |x: f64| {
        if mixed {
            "–".to_owned()
        } else {
            let x = if style.angle_part && held == Some(x) {
                model
            } else if style.share {
                100.0 * 10.0_f64.powf(x / 20.0)
            } else {
                x
            };
            let text = if style.trim {
                crate::ae_panels::character::trimmed(x, places)
            } else {
                format!("{x:.places$}")
            };
            if style.plus && !text.starts_with('-') {
                format!("+{text}")
            } else {
                text
            }
        }
    };
    let levels = attr == LEVELS;
    let parse = |t: &str| {
        let t = t.trim_end().trim_end_matches(suffix);
        if style.angle_part {
            return widgets::eval_angle(t);
        }
        if style.share {
            let share = widgets::eval(t.trim_end_matches('%'))?;
            return (share >= 0.0).then(|| 20.0 * (share / 100.0).log10());
        }
        widgets::eval(t)
    };
    let resp = ui
        .push_id(id, |ui| {
            let mut hot = HotNumber::new(&mut v)
                .tint(tint)
                .decimals(places)
                .suffix(suffix)
                .label(name);
            if style.trim || style.plus || style.angle_part || mixed || levels {
                hot = hot.text(&display, &parse);
            }
            if let Some((min, max)) = style.range {
                hot = hot.range(min..=max);
            }
            if let Some((width, _)) = style.field {
                hot = hot.field_width(width);
            }
            ui.add(hot.typed_from(style.own))
        })
        .inner;
    if style.whip_target.is_some_and(|p| resp.rect.contains(p)) {
        whip_border(ui, resp.rect);
    }
    if levels
        && (resp.dragged_by(egui::PointerButton::Primary)
            || resp.drag_stopped_by(egui::PointerButton::Primary))
    {
        v = v.min(LEVEL_DRAGGED);
    }
    if resp.drag_stopped_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.remove::<f64>(key));
        return Num::Commit(v);
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.insert_temp(key, v));
        return Num::Live(v);
    }
    if resp.changed() {
        return Num::Typed(v);
    }
    if resp.has_focus() {
        return Num::Typing;
    }
    Num::None
}

/// Between two numbers of one value: AE leaves no space there.
fn comma(ui: &mut Ui) {
    let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.0);
    ui.add_space(-gap - 1.0);
    ui.label(",");
    ui.add_space(-1.0);
    ui.spacing_mut().item_spacing.x = gap;
}

/// `style` for component `i` of a vector: its own mixed bit, and what is under an expression.
fn component(style: NumStyle, i: usize, own: Option<[f64; 3]>) -> NumStyle {
    NumStyle {
        mixed: (style.mixed >> i) & 1,
        own: own.map(|own| own[i]),
        ..style
    }
}

/// The numbers of a value.
fn numbers(value: &Value) -> Option<[f64; 3]> {
    Some(match value {
        Value::Float(v) => [*v, 0.0, 0.0],
        Value::Int(v) => [*v as f64, 0.0, 0.0],
        Value::Vec2(v) => [v[0], v[1], 0.0],
        Value::Vec3(v) => *v,
        _ => return None,
    })
}

/// Values an enabled expression drives are red (AE).
pub(crate) const EXPRESSION_VALUE: Color32 = Color32::from_rgb(0xe0, 0x5a, 0x5a);

/// Editor for one property value (hot numbers, color swatch, checkbox, text).
/// `dims` limits vector components (2 for 2D layers). `name` is what screen
/// readers call the property ("Layer “Solid 1” · Position"); components get
/// X / Y / Z after it (issue #128). `under`: with an expression, the value under
/// it, which is what is typed over (AE); `value` is what the expression gives.
#[allow(clippy::too_many_arguments)]
pub(crate) fn value_editor(
    ui: &mut Ui,
    id: Id,
    attr: &str,
    value: &Value,
    dims: usize,
    name: &str,
    under: Option<&Value>,
    range: Option<(f64, f64)>,
) -> Edit {
    value_editor_styled(
        ui,
        id,
        attr,
        value,
        dims,
        name,
        under,
        NumStyle {
            range,
            ..NumStyle::default()
        },
    )
}

/// The numbers `v` with number `i` at `x`. `linked` (Constrain Proportions): the others in
/// proportion, and what was the same stays the same, from 0 as well.
fn with_number(mut v: [f64; 3], i: usize, x: f64, linked: bool) -> [f64; 3] {
    let from = v[i];
    for (j, v) in v.iter_mut().enumerate() {
        if j == i || linked && *v == from {
            *v = x;
        } else if linked && from != 0.0 {
            *v *= x / from;
        }
    }
    v
}

/// [`value_editor`] drawing its numbers in `style`; in fields, the
/// components start at the cursor, each `step` on from the last, and
/// rotation's "0x+0°" shares one field.
#[allow(clippy::too_many_arguments)]
pub(crate) fn value_editor_styled(
    ui: &mut Ui,
    id: Id,
    attr: &str,
    value: &Value,
    dims: usize,
    name: &str,
    under: Option<&Value>,
    style: NumStyle,
) -> Edit {
    let value = &*within_font(attr, value, style.range);
    let start = ui.cursor().left();
    let column = |ui: &mut Ui, i: usize| {
        if let Some((_, step)) = style.field {
            let gap = start + step * i as f32 - ui.cursor().left();
            if gap > 0.0 {
                ui.add_space(gap);
            }
        }
    };
    let fields = style.field.is_some();
    let shown = numbers(value).unwrap_or_default();
    let own = under.and_then(numbers);
    // Numbers of a proportion keep the one they have as the drag of one of them begins: of
    // each other's last values there is none left once they come to 0.
    let chained = attr.ends_with("scale") || matches!(attr, "size" | "feather");
    let linked = chained && !style.unlinked;
    // The degrees under the pointer already include every turn crossed since
    // the press. Adding the turns of the last preview counts them again.
    let angle = matches!(value, Value::Float(_))
        && (attr.ends_with("rotation")
            || attr.ends_with("rotation_x")
            || attr.ends_with("rotation_y")
            || attr.ends_with("skew_axis"));
    let keep_start = linked || angle;
    let begun = id.with("begun");
    let start = ui
        .data(|d| d.get_temp::<[f64; 3]>(begun))
        .filter(|_| keep_start);
    let start = start.unwrap_or(shown);
    let tint = if under.is_some() {
        EXPRESSION_VALUE
    } else {
        color::ACCENT
    };
    let axis = |i: usize| bae_ui::a11y::context(&[name, ["X", "Y", "Z"][i.min(2)]]);
    let mut out = Edit::None;
    // `f` puts the number into the others: those shown, or those under the expression.
    let mut apply = |n: Num, f: &dyn Fn([f64; 3], f64) -> Value| match n {
        Num::None => {}
        Num::Typing => {
            if out == Edit::None {
                out = Edit::Typing;
            }
        }
        Num::Live(v) => out = Edit::Live(f(start, v)),
        Num::Commit(v) => out = Edit::Commit(f(start, v)),
        Num::Typed(v) => out = Edit::Commit(f(own.unwrap_or(shown), v)),
    };
    ui.spacing_mut().item_spacing.x = 4.0;
    match value {
        Value::Float(v) if angle => {
            // AE shows rotation as revolutions and degrees: 1x+30.0°, 0x-30.0°. (Without the
            // minus of a zero: −30° is not −0 revolutions.)
            let turns = |v: f64| {
                let revs = (v / 360.0).trunc() + 0.0;
                (revs, v - revs * 360.0 + 0.0)
            };
            let (revs, deg) = turns(*v);
            let under = own.map(|own| turns(own[0]));
            // In fields: "0x+0°" over one underline (AE's Properties panel).
            let plain = NumStyle {
                field: None,
                angle_part: true,
                mixed: style.mixed & 1,
                ..style
            };
            let x0 = ui.cursor().left();
            ui.spacing_mut().item_spacing.x = 0.0;
            let n = number(
                ui,
                id.with(0),
                revs,
                "points",
                "x",
                &bae_ui::a11y::context(&[name, tr("Revolutions")]),
                tint,
                NumStyle {
                    own: under.map(|(revs, _)| revs),
                    ..plain
                },
            );
            apply(n, &|v, r| Value::Float(r.trunc() * 360.0 + turns(v[0]).1));
            // The numbers' insets would read as a space: "0x+0°" (AE).
            ui.add_space(-3.0);
            let n = number(
                ui,
                id.with(1),
                deg,
                attr,
                "°",
                &bae_ui::a11y::context(&[name, tr("Degrees")]),
                tint,
                NumStyle {
                    plus: true,
                    own: under.map(|(_, deg)| deg),
                    ..plain
                },
            );
            apply(n, &|v, d| Value::Float(turns(v[0]).0 * 360.0 + d));
            if let Some((width, _)) = style.field {
                let r = ui.min_rect();
                let right = (x0 + width + 14.0).max(ui.cursor().left());
                ui.painter().hline(
                    x0..=right,
                    r.center().y + 8.5,
                    egui::Stroke::new(1.0, color::UNDERLINE),
                );
                ui.add_space((right - ui.cursor().left()).max(0.0));
            }
        }
        Value::Float(v) => {
            let style = component(style, 0, own);
            let n = number(ui, id, *v, attr, suffix(attr), name, tint, style);
            apply(n, &|_, x| Value::Float(x));
        }
        Value::Int(v) => {
            let style = component(style, 0, own);
            let n = number(ui, id, *v as f64, "points", "", name, tint, style);
            apply(n, &|_, x| Value::Int(x.round() as i64));
        }
        Value::Vec2(v) if attr == LEVELS => {
            // AE 26.2.1: one number where both sides are as loud, "+0.00dB", and it sets
            // both; else the left, then the right, "+4.40,6.80dB". What is being dragged or
            // typed stays what it is until it is let go.
            let kept = id.with("sides");
            let was = ui.data(|d| d.get_temp::<bool>(kept));
            let shown = v.map(|x| (x * 100.0).round());
            let apart = was.unwrap_or(shown[0] != shown[1]);
            for i in 0..=usize::from(apart) {
                column(ui, i);
                let side = [name, tr(["Left", "Right"][i])];
                let n = number(
                    ui,
                    id.with(i),
                    v[i],
                    attr,
                    if i == 1 || fields || !apart {
                        suffix(attr)
                    } else {
                        ""
                    },
                    &bae_ui::a11y::context(if apart { &side } else { &side[..1] }),
                    tint,
                    NumStyle {
                        plus: i == 0,
                        ..component(style, i, own)
                    },
                );
                apply(n, &|v, x| {
                    let mut w = if apart { [v[0], v[1]] } else { [x; 2] };
                    w[i] = x;
                    Value::Vec2(w)
                });
                if i == 0 && apart && !fields {
                    comma(ui);
                }
            }
            if out != Edit::None {
                ui.data_mut(|d| d.insert_temp(kept, apart));
            } else if was.is_some() {
                ui.data_mut(|d| d.remove::<bool>(kept));
                ui.ctx().request_repaint();
            }
        }
        Value::Vec2(v) | Value::Vec3([v @ .., _])
            if matches!(value, Value::Vec2(_)) || dims == 2 =>
        {
            let v = [v[0], v[1]];
            let deep = matches!(value, Value::Vec3(_));
            for i in 0..2 {
                column(ui, i);
                let n = number(
                    ui,
                    id.with(i),
                    v[i],
                    attr,
                    if i == 1 || fields { suffix(attr) } else { "" },
                    &axis(i),
                    tint,
                    component(style, i, own),
                );
                apply(n, &|v, x| match with_number(v, i, x, linked) {
                    w if deep => Value::Vec3(w),
                    w => Value::Vec2([w[0], w[1]]),
                });
                if i == 0 && !fields {
                    comma(ui);
                }
            }
        }
        Value::Vec3(v) => {
            let v = *v;
            // Orientation: each angle with its degree sign, 0.0°,0.0°,0.0° (AE).
            let each = attr.ends_with("orientation");
            for i in 0..3 {
                column(ui, i);
                let n = number(
                    ui,
                    id.with(i),
                    v[i],
                    attr,
                    if i == 2 || fields || each {
                        suffix(attr)
                    } else {
                        ""
                    },
                    &axis(i),
                    tint,
                    component(style, i, own),
                );
                apply(n, &|v, x| Value::Vec3(with_number(v, i, x, linked)));
                if i < 2 && !fields {
                    comma(ui);
                }
            }
        }
        Value::Color(c) => {
            // AE: the swatch opens the Color Picker, the eyedropper beside it
            // takes a color from the window.
            let edit = color_picker::color_button(ui, id, &mut c.clone(), SWATCH, name, name);
            match edit {
                ColorEdit::Live(c) => out = Edit::Live(Value::Color(c)),
                ColorEdit::Commit(c) => out = Edit::Commit(Value::Color(c)),
                ColorEdit::Cancel => out = Edit::Cancel,
                ColorEdit::None => {}
            }
            if let Some([r, g, b]) = color_picker::eyedropper_button(ui, id.with("dropper")) {
                out = Edit::Commit(Value::Color([r, g, b, c[3]]));
            }
        }
        Value::Bool(b) => {
            let mut b2 = *b;
            if widgets::checkbox(ui, &mut b2, "")
                .labeled_toggle(egui::WidgetType::Checkbox, name, b2)
                .changed()
            {
                out = Edit::Commit(Value::Bool(b2));
            }
        }
        Value::TextDocument(doc) => {
            let key = id.with("text");
            let mut text = ui
                .data(|d| d.get_temp::<String>(key))
                .unwrap_or_else(|| doc.text.clone());
            let resp = ui
                .add(
                    egui::TextEdit::singleline(&mut text)
                        .desired_width(160.0)
                        .text_color(color::TEXT_STRONG),
                )
                .labeled(egui::WidgetType::TextEdit, name);
            bae_ui::dialog::select_on_entry(&resp, &text);
            if resp.changed() {
                ui.data_mut(|d| d.insert_temp(key, text.clone()));
            }
            if resp.lost_focus() {
                ui.data_mut(|d| d.remove::<String>(key));
                if text != doc.text {
                    let mut d = (**doc).clone();
                    d.set_text(&text);
                    out = Edit::Commit(Value::TextDocument(Box::new(d)));
                }
            }
        }
        Value::Enum(s) | Value::String(s) => {
            ui.label(egui::RichText::new(s).color(color::TEXT_DIM));
        }
        _ => {}
    }
    ui.data_mut(|d| match &out {
        Edit::Live(_) if keep_start => {
            d.insert_temp(begun, start);
        }
        _ => d.remove::<[f64; 3]>(begun),
    });
    out
}

/// Turn an edit into a command (or a live preview) for `attr` of `path` at comp
/// time `t`.
pub(crate) fn apply_edit(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    path: &PrimPath,
    attr: &str,
    t: Time,
    edit: Edit,
) {
    apply_edit_with(cx, session, path, attr, t, edit, &[]);
}

/// [`apply_edit`] that also changes `attr` of `also` (the same property of
/// the other shapes selected in the Properties panel), in the same step.
pub(crate) fn apply_edit_with(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    path: &PrimPath,
    attr: &str,
    t: Time,
    edit: Edit,
    also: &[PrimPath],
) {
    edit_all(cx, session, path, attr, t, edit, also, None);
}

/// [`apply_edit`] whose command also gives another attribute of `path` its value.
pub(crate) fn apply_edit_beside(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    path: &PrimPath,
    attr: &str,
    t: Time,
    edit: Edit,
    beside: (&str, Value),
) {
    edit_all(cx, session, path, attr, t, edit, &[], Some(beside));
}

#[allow(clippy::too_many_arguments)]
fn edit_all(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    path: &PrimPath,
    attr: &str,
    t: Time,
    edit: Edit,
    also: &[PrimPath],
    beside: Option<(&str, Value)>,
) {
    let peers_of = |stage: &Stage| {
        let mut peers = edit_peers(stage, session, path, attr);
        for p in also {
            if p != path && !peers.contains(p) {
                peers.push(p.clone());
            }
        }
        peers
    };
    // What is dragged is the number that is shown.
    let live = matches!(edit, Edit::Live(_));
    let dragged = live || {
        let s = session.lock();
        let scrub = s.scrub.as_ref();
        scrub.is_some_and(|s| s.path == *path && s.attr == attr && s.committed.is_none())
    };
    let edit = match edit {
        Edit::Live(to) | Edit::Commit(to) if dragged => {
            let own = own_value(cx, path, attr, t, to);
            if live {
                Edit::Live(own)
            } else {
                Edit::Commit(own)
            }
        }
        edit => edit,
    };
    // What others on a shared project see this user editing.
    if edit != Edit::None {
        let mut props: Vec<(PrimPath, String)> = peers_of(cx.stage)
            .into_iter()
            .map(|p| (p, attr.to_owned()))
            .collect();
        props.insert(0, (path.clone(), attr.to_owned()));
        session.lock().note_editing(props);
    }
    match edit {
        Edit::None | Edit::Typing => {}
        Edit::Cancel => {
            let mut s = session.lock();
            if s.scrub
                .as_ref()
                .is_some_and(|s| s.path == *path && s.attr == attr)
            {
                s.scrub = None;
            }
        }
        Edit::Live(value) => {
            let peers = peers_of(cx.stage);
            let peers = peer_values(cx.stage, path, attr, t, &value, &peers, true);
            let auto_key = session.lock().auto_key;
            session.lock().scrub = Some(Scrub {
                auto_key,
                path: path.clone(),
                attr: attr.to_owned(),
                value,
                peers,
                time: t,
                committed: None,
            });
        }
        Edit::Commit(value) => {
            // A drag moves the others by as much; a typed value sets them all.
            let peers = peers_of(cx.stage);
            let peers = peer_values(cx.stage, path, attr, t, &value, &peers, dragged);
            // Shown as committed until the command has run.
            let auto_key = session.lock().auto_key;
            session.lock().scrub = Some(Scrub {
                auto_key,
                path: path.clone(),
                attr: attr.to_owned(),
                value: value.clone(),
                peers: peers.clone(),
                time: t,
                committed: Some((cx.stage.revision(), std::time::Instant::now())),
            });
            // AE: with the current time on one of several selected keyframes
            // of the property, the others change as well (a typed value is
            // set on all; a drag moves each by as much).
            let kt = query::to_key_time(cx.stage, path, t);
            let selected: Vec<Time> = session
                .lock()
                .selected_keys
                .iter()
                .filter(|k| k.path == *path && k.attr == attr)
                .map(|k| k.time)
                .collect();
            let mut also_keys = Vec::new();
            let here = key_here(cx.stage, path, attr, t).unwrap_or(kt);
            if selected.contains(&here) {
                let from = query::sample_attr(cx.stage, path, attr, kt);
                let range = value_range(cx.stage, path, attr);
                for k in selected.into_iter().filter(|k| *k != here) {
                    let v = match (&from, query::sample_attr(cx.stage, path, attr, k)) {
                        (Some(from), Some(base)) if dragged => offset(&base, from, &value, range),
                        _ => value.clone(),
                    };
                    also_keys.push(args!({"path": path, "attr": attr, "time": k, "value": v}));
                }
            }
            let edits: Vec<serde_json::Value> = std::iter::once((path.clone(), value))
                .chain(peers)
                .flat_map(|(p, v)| {
                    let time = query::to_key_time(cx.stage, &p, t);
                    let edit = args!({"path": p, "attr": attr, "time": time, "value": v});
                    // Only a menu change follows the default matte level.
                    // Keep explicit levels and direct command writes independent.
                    let level = if attr == "param:0030"
                        && let Some(prim) = cx.stage.prim(&p)
                        && let Some((from, level)) = bae_model::effect::static_unmult_matte(&prim)
                        && matches!((from, &v), (1, Value::Int(2)) | (2, Value::Int(1)))
                        && level == (from - 1) as f64
                    {
                        Some(args!({"path": p, "attr": "param:0031", "time": time,
                                   "value": Value::Float(1. - level)}))
                    } else {
                        None
                    };
                    std::iter::once(edit).chain(level)
                })
                .chain(also_keys)
                .chain(beside.map(
                    |(attr, value)| args!({"path": path, "attr": attr, "time": kt, "value": value}),
                ))
                .collect();
            keep_selected(cx.stage, session, &edits);
            // Timeline ▸ Enable Auto-keyframe keys numbers, vectors and
            // colors; menus, checkboxes and Source Text are not (AE).
            let auto_key = auto_key
                && matches!(
                    edits[0]["value"]["type"].as_str(),
                    Some("float" | "vec2" | "vec3" | "color")
                );
            if let [one] = &edits[..] {
                let mut one = one.clone();
                one["auto_key"] = json!(auto_key);
                cx.invoke_with("attr.set_at", one);
            } else {
                // One undo step for all of them.
                cx.invoke_with(
                    "attr.set_many",
                    args!({ "edits": edits, "auto_key": auto_key }),
                );
            }
        }
    }
}

/// The viewer, timeline and graph all submit one key edit per gesture.
/// Keep the command and its serialization in one place.
#[inline(never)]
pub(crate) fn edit_keys(cx: &mut PanelContext<'_>, edits: &[bae_motion::KeyEdit]) {
    cx.invoke_with("key.edit", args!({"edits": edits}));
}

/// The keyframe of `attr` of `path` the window takes to be at comp time `now`
/// ([`query::key_near`]), by its own time.
pub(crate) fn key_here(stage: &Stage, path: &PrimPath, attr: &str, now: Time) -> Option<Time> {
    let keys = &query::attr_spec(stage, path, attr)?.keyframes;
    query::key_near(stage, path, keys, query::to_key_time(stage, path, now))
}

/// The keyframes beside the frame that `edits` of `attr.set_many` bring to it stay
/// selected there.
pub(crate) fn keep_selected(stage: &Stage, session: &SharedSession, edits: &[serde_json::Value]) {
    let mut s = session.lock();
    if s.selected_keys.is_empty() {
        return;
    }
    for e in edits {
        let Ok(e) = serde_json::from_value::<bae_motion::keys::ValueEdit>(e.clone()) else {
            continue;
        };
        let keys = query::attr_spec(stage, &e.path, &e.attr).map(|a| &a.keyframes);
        let here = keys.and_then(|keys| query::key_near(stage, &e.path, keys, e.time));
        let moved = |k: &&mut KeyRef| {
            k.path == e.path && k.attr == e.attr && Some(k.time) == here && k.time != e.time
        };
        if let Some(k) = s.selected_keys.iter_mut().find(moved) {
            k.time = e.time;
        }
    }
}

/// What a drag in the picture ends with, `edits` of `attr.set_many`: with the current
/// time on one of several selected keyframes of a property, the others go along by as
/// much, as they do under its number.
pub(crate) fn with_selected_keys(
    stage: &Stage,
    selected: &[KeyRef],
    mut edits: Vec<serde_json::Value>,
) -> Vec<serde_json::Value> {
    if selected.len() < 2 {
        return edits;
    }
    let mut also = Vec::new();
    for e in &edits {
        let Ok(e) = serde_json::from_value::<bae_motion::keys::ValueEdit>(e.clone()) else {
            continue;
        };
        let same = |k: &&KeyRef| k.path == e.path && k.attr == e.attr;
        let mut times: Vec<Time> = selected.iter().filter(same).map(|k| k.time).collect();
        let Some(spec) = query::attr_spec(stage, &e.path, &e.attr) else {
            continue;
        };
        let here = query::key_near(stage, &e.path, &spec.keyframes, e.time);
        let Some(at) = times.iter().position(|t| Some(*t) == here) else {
            continue;
        };
        times.remove(at);
        let value = |t: Time| query::sample_attr(stage, &e.path, &e.attr, t);
        let (from, range) = (value(e.time), value_range(stage, &e.path, &e.attr));
        for t in times {
            if let (Some(from), Some(base)) = (&from, value(t)) {
                let v = offset(&base, from, &e.value, range);
                also.push(args!({"path": e.path, "attr": e.attr, "time": t, "value": v}));
            }
        }
    }
    edits.extend(also);
    edits
}

/// The navigator's diamond for every one of `props` that has keyframes: off, the ones
/// at `now` go; on, those without one there get one with the value they have. One undo
/// step, called as AE calls it.
pub(crate) fn set_keys_here<'p>(
    cx: &mut PanelContext<'_>,
    props: impl IntoIterator<Item = (&'p PrimPath, &'p str)>,
    on: bool,
    now: Time,
) {
    let stage = cx.stage;
    let (mut keys, mut edits) = (Vec::new(), Vec::new());
    for (path, attr) in props {
        if !query::attr_spec(stage, path, attr).is_some_and(|s| s.is_animated()) {
            continue;
        }
        let time = query::to_key_time(stage, path, now);
        match key_here(stage, path, attr, now) {
            Some(key) if !on => keys.push(KeyRef::new(path.clone(), attr, key)),
            None if on => {
                if let Some(v) = query::sample_attr(stage, path, attr, time) {
                    edits.push(args!({"path": path, "attr": attr, "time": time, "value": v}));
                }
            }
            _ => {}
        }
    }
    cx.one_step_named("Toggle Keyframes", |cx| {
        if !keys.is_empty() {
            cx.invoke_with("key.delete", args!({ "keys": keys }));
        }
        if !edits.is_empty() {
            cx.invoke_with("attr.set_many", args!({ "edits": edits }));
        }
    });
}

/// A click on the stopwatch of every one of `props`: on, a first
/// keyframe now; off, no keyframes. One undo step, called as AE calls it.
pub(crate) fn set_stopwatches<'p>(
    cx: &mut PanelContext<'_>,
    props: impl IntoIterator<Item = (&'p PrimPath, &'p str)>,
    on: bool,
    now: Time,
) {
    let stage = cx.stage;
    cx.one_step_named(stopwatch_step(on), |cx| {
        for (p, attr) in props {
            let time = query::to_key_time(stage, p, now);
            cx.invoke_with(
                "attr.set_animated",
                args!({"path": p, "attr": attr, "animated": on, "time": time}),
            );
        }
    });
}

/// What AE calls the step a stopwatch makes (26.2.1).
pub(crate) fn stopwatch_step(on: bool) -> &'static str {
    match on {
        true => "Enable Stop Watch(es)",
        false => "Disable Stop Watch(es)",
    }
}

/// The same property as `attr` of `path` elsewhere in the selection, which an
/// edit of it changes too (AE): on the other selected layers when `path`'s
/// layer is one of several selected, and the same property selected on other
/// layers or effects. Locked layers are left alone.
pub(crate) fn edit_peers(
    stage: &Stage,
    session: &SharedSession,
    path: &PrimPath,
    attr: &str,
) -> Vec<PrimPath> {
    let Some(layer) = query::owning_layer(stage, path) else {
        return Vec::new();
    };
    let mut out: Vec<PrimPath> = Vec::new();
    {
        let s = session.lock();
        if s.selected_layers.len() > 1 && s.selected_layers.contains(&layer) {
            out.extend(
                s.selected_layers
                    .iter()
                    .filter(|l| **l != layer)
                    .filter_map(|l| counterpart(stage, &layer, path, l)),
            );
        }
        if s.selected_props.iter().any(|(p, a)| p == path && a == attr) {
            out.extend(
                s.selected_props
                    .iter()
                    .filter(|(p, a)| a == attr && p != path && same_owner(stage, path, p))
                    .map(|(p, _)| p.clone()),
            );
        }
    }
    let mut seen = std::collections::HashSet::new();
    // Text properties only on text layers.
    let text = |p: &PrimPath| query::layer_kind(stage, p).as_deref() == Some("text");
    out.retain(|p| {
        p != path
            && query::locked_layer_of(stage, p).is_none()
            && (!attr.starts_with("text:") || text(p))
            && seen.insert(p.clone())
    });
    out
}

/// The properties the stopwatch and the diamond of `attr` of `path` answer for: itself,
/// its [`edit_peers`] and, when it is selected, every other selected property that can have
/// keyframes, of whatever kind (AE 26.2.1).
pub(crate) fn keyed_together(
    stage: &Stage,
    session: &SharedSession,
    path: &PrimPath,
    attr: &str,
) -> Vec<(PrimPath, String)> {
    let peers = edit_peers(stage, session, path, attr);
    let mut out = vec![(path.clone(), attr.to_owned())];
    out.extend(peers.into_iter().map(|p| (p, attr.to_owned())));
    let selected = session.lock().selected_props.clone();
    if selected.contains(&out[0]) {
        for prop in selected {
            let (p, a) = &prop;
            if !out.contains(&prop)
                && query::locked_layer_of(stage, p).is_none()
                && has_stopwatch(stage, p, a)
            {
                out.push(prop);
            }
        }
    }
    out
}

/// Whether `attr` of `path` can have keyframes. (Another item in one pre-comp layer only has no
/// stopwatch in AE, nor has an effect's layer.)
pub(crate) fn has_stopwatch(stage: &Stage, path: &PrimPath, attr: &str) -> bool {
    let animated = || query::attr_spec(stage, path, attr).is_some_and(|s| s.is_animated());
    bae_model::essential::media_property(stage, path, attr).is_none()
        && (crate::effects::layer_stage(stage, path, attr).is_none() || animated())
        && stage
            .prim(path)
            .is_some_and(|v| bae_model::schema::is_animatable(v.prim_type(), attr))
}

fn match_name(stage: &Stage, path: &PrimPath) -> Option<String> {
    let view = stage.prim(path)?;
    query::static_value(&view, "match_name").and_then(|v| v.as_str().map(str::to_owned))
}

/// Whether `a` and `b` hold the same properties: the same prim type and the
/// same effect.
fn same_owner(stage: &Stage, a: &PrimPath, b: &PrimPath) -> bool {
    let ty = |p: &PrimPath| stage.prim(p).and_then(|v| v.prim_type().cloned());
    ty(a).is_some() && ty(a) == ty(b) && match_name(stage, a) == match_name(stage, b)
}

/// `path` (of `layer`) on `other`: the same prim below it, else (effects) the
/// same instance of the same effect (the second Gaussian Blur → the second).
fn counterpart(
    stage: &Stage,
    layer: &PrimPath,
    path: &PrimPath,
    other: &PrimPath,
) -> Option<PrimPath> {
    let rel = path.as_str().strip_prefix(layer.as_str())?;
    if let Ok(p) = PrimPath::new(&format!("{other}{rel}"))
        && stage.has_prim(&p)
        && same_owner(stage, path, &p)
    {
        return Some(p);
    }
    let m = match_name(stage, path)?;
    let same = |l: &PrimPath| {
        bae_motion::effect::effects_of(stage, l)
            .into_iter()
            .filter(|e| match_name(stage, e).as_deref() == Some(m.as_str()))
            .collect::<Vec<_>>()
    };
    let nth = same(layer).iter().position(|e| e == path)?;
    same(other).into_iter().nth(nth)
}

/// The peers' new values for `value` of `path`: offset by the same amount
/// (`relative`, a drag) or the same value; peers whose value has another type
/// are left out.
fn peer_values(
    stage: &Stage,
    path: &PrimPath,
    attr: &str,
    t: Time,
    value: &Value,
    peers: &[PrimPath],
    relative: bool,
) -> Vec<(PrimPath, Value)> {
    let at = |p: &PrimPath| query::sample_attr(stage, p, attr, query::to_key_time(stage, p, t));
    let from = at(path);
    peers
        .iter()
        .filter_map(|p| {
            let base = at(p)?;
            if std::mem::discriminant(&base) != std::mem::discriminant(value) {
                return None;
            }
            let v = match (relative, &from) {
                (true, Some(from)) => offset(&base, from, value, value_range(stage, p, attr)),
                _ => value.clone(),
            };
            Some((p.clone(), v))
        })
        .collect()
}

/// The value under the expression of `attr` of `path` at comp time `now`; `None`
/// without one. `shown`: what the expression gives, for a property that stores nothing.
pub(crate) fn under_expression(
    stage: &Stage,
    path: &PrimPath,
    attr: &str,
    now: Time,
    shown: &Value,
) -> Option<Value> {
    let time = query::to_key_time(stage, path, now);
    let under = || query::sample_attr(stage, path, attr, time).unwrap_or_else(|| shown.clone());
    has_expression(stage, path, attr).then(under)
}

/// The value a keyframe of `attr` of `path` gets that is made at comp time `now` and is to
/// change nothing: the one there is, under the expression if it has one.
pub(crate) fn value_to_key(
    eval: &mut Evaluator,
    stage: &Stage,
    path: &PrimPath,
    attr: &str,
    now: Time,
) -> Option<Value> {
    let shown = current_value(eval, stage, path, attr, now)?;
    Some(under_expression(stage, path, attr, now, &shown).unwrap_or(shown))
}

/// Whether an expression decides what `attr` of `path` is.
pub(crate) fn has_expression(stage: &Stage, path: &PrimPath, attr: &str) -> bool {
    let expression = query::attr_spec(stage, path, attr).and_then(|s| s.expression.as_ref());
    expression.is_some_and(|e| e.enabled)
}

/// What `attr` of `path` becomes when a drag took what is shown of it from
/// `from` to `to`. With an expression, what is shown is the expression's, and
/// the drag changes the value under it by as much: by the distance, a scale in
/// proportion (AE 26.2.1, whatever the expression makes of it then). `time`: of
/// its keyframes.
pub(crate) fn dragged_value(
    stage: &Stage,
    path: &PrimPath,
    attr: &str,
    time: Time,
    from: &Value,
    to: Value,
) -> Value {
    if !has_expression(stage, path, attr) {
        return to;
    }
    let Some(own) = query::sample_attr(stage, path, attr, time) else {
        return to;
    };
    if !attr.ends_with("transform:scale") {
        return offset(&own, from, &to, value_range(stage, path, attr));
    }
    let scaled = |own: f64, from: f64, to: f64| match from.abs() > 1e-9 {
        true => own * to / from,
        false => own + to - from,
    };
    match (&own, from, &to) {
        (Value::Vec2(o), Value::Vec2(f), Value::Vec2(t)) => {
            Value::Vec2(std::array::from_fn(|i| scaled(o[i], f[i], t[i])))
        }
        (Value::Vec3(o), Value::Vec3(f), Value::Vec3(t)) => {
            Value::Vec3(std::array::from_fn(|i| scaled(o[i], f[i], t[i])))
        }
        _ => to,
    }
}

/// [`dragged_value`] of what was shown at comp time `t` and dragged to `to`.
fn own_value(cx: &PanelContext<'_>, path: &PrimPath, attr: &str, t: Time, to: Value) -> Value {
    if !has_expression(cx.stage, path, attr) {
        return to;
    }
    let Some(from) = action_eval(cx.resources).value(cx.stage, path, attr, t) else {
        return to;
    };
    let time = query::to_key_time(cx.stage, path, t);
    dragged_value(cx.stage, path, attr, time, &from, to)
}

/// `base` moved by `to - from`, as far as `range` goes (numbers and vectors;
/// other values become `to`).
fn offset(base: &Value, from: &Value, to: &Value, range: Option<(f64, f64)>) -> Value {
    let (min, max) = range.unwrap_or((f64::MIN, f64::MAX));
    let moved = |b: f64, f: f64, t: f64| (b + (t - f)).clamp(min, max);
    match (base, from, to) {
        (Value::Float(b), Value::Float(f), Value::Float(t)) => Value::Float(moved(*b, *f, *t)),
        (Value::Int(b), Value::Int(f), Value::Int(t)) => {
            Value::Int(moved(*b as f64, *f as f64, *t as f64).round() as i64)
        }
        (Value::Vec2(b), Value::Vec2(f), Value::Vec2(t)) => {
            Value::Vec2(std::array::from_fn(|i| moved(b[i], f[i], t[i])))
        }
        (Value::Vec3(b), Value::Vec3(f), Value::Vec3(t)) => {
            Value::Vec3(std::array::from_fn(|i| moved(b[i], f[i], t[i])))
        }
        _ => to.clone(),
    }
}

/// The mask a text layer's characters follow (Path Options > Path), if it
/// still exists.
pub(crate) fn text_path_mask(stage: &Stage, layer: &PrimPath) -> Option<PrimPath> {
    let view = stage.prim(layer)?;
    let mask = view.value("text:path")?.as_prim_ref()?.clone();
    stage.has_prim(&mask).then_some(mask)
}

/// The Path popup of Path Options: None or one of the layer's masks.
pub(crate) fn text_path_picker(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    layer: &PrimPath,
    id: egui::Id,
) {
    let stage = cx.stage;
    let current = text_path_mask(stage, layer);
    let masks: Vec<PrimPath> = layer
        .child("masks")
        .ok()
        .map(|m| {
            stage
                .children(&m)
                .into_iter()
                .filter(|m| stage.prim(m).is_some_and(|v| v.is_a(&PrimType::MASK)))
                .collect()
        })
        .unwrap_or_default();
    let name = |m: &PrimPath| query::display_name_of(stage, m);
    let shown = current.as_ref().map_or_else(|| tr("None").to_owned(), name);
    let mut chosen = None;
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(140.0)
        .show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), tr("None")).clicked() {
                chosen = Some(None);
            }
            for m in &masks {
                if ui
                    .selectable_label(current.as_ref() == Some(m), name(m))
                    .clicked()
                {
                    chosen = Some(Some(m.clone()));
                }
            }
        });
    if let Some(mask) = chosen.filter(|m| *m != current) {
        cx.invoke_with("text.set_path", args!({"layer": layer, "mask": mask}));
    }
}

/// A Clone Stamp stroke's Clone Source: this layer or another of the comp.
pub(crate) fn clone_source_picker(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    stroke: &PrimPath,
    id: egui::Id,
) {
    let stage = cx.stage;
    let own = query::owning_layer(stage, stroke);
    let current = stage
        .prim(stroke)
        .and_then(|v| query::static_value(&v, "clone:source"))
        .and_then(|v| v.as_prim_ref().cloned());
    let layers: Vec<PrimPath> = query::owning_comp(stage, stroke)
        .map(|comp| query::comp_layers(stage, &comp))
        .unwrap_or_default()
        .into_iter()
        .filter(|l| {
            !matches!(
                query::layer_kind(stage, l).as_deref(),
                Some("camera" | "light" | "null" | "audio")
            )
        })
        .collect();
    let name = |l: &PrimPath| query::display_name_of(stage, l);
    let shown = match &current {
        Some(l) if Some(l) != own.as_ref() => name(l),
        _ => tr("Current Layer").to_owned(),
    };
    let mut chosen = None;
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(140.0)
        .show_ui(ui, |ui| {
            for l in &layers {
                let on = current.as_ref().or(own.as_ref()) == Some(l);
                if ui.selectable_label(on, name(l)).clicked() {
                    chosen = Some(l.clone());
                }
            }
        });
    if let Some(layer) = chosen.filter(|l| Some(l) != current.as_ref()) {
        cx.invoke_with(
            "attr.set",
            args!({"path": stroke, "attr": "clone:source", "value": bae_model::Value::PrimRef(layer)}),
        );
    }
}

/// A media Essential Property of a pre-comp layer: its comp's own media (the
/// first entry, which resets it) or another Project item shown instead.
pub(crate) fn media_picker(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    layer: &PrimPath,
    media: &bae_model::essential::Property,
    id: egui::Id,
) {
    use bae_motion::essential_media::{choices, shown_item};
    let stage = cx.stage;
    let attr = media.override_attr();
    let at = |prim: &PrimPath, attr: &str| {
        stage
            .prim(prim)
            .and_then(|v| query::static_value(&v, attr))
            .and_then(|v| v.as_prim_ref().cloned())
    };
    let own = at(&media.target, &media.attr);
    let current = at(layer, &attr).map(|item| shown_item(stage, &item));
    let name = |item: &PrimPath| query::display_name_of(stage, item);
    let shown = current.as_ref().or(own.as_ref()).map(name);
    // `Some(None)`: the comp's own media again.
    let mut chosen: Option<Option<PrimPath>> = None;
    let locked = query::locked_layer_of(stage, layer).is_some();
    ui.add_enabled_ui(!locked, |ui| {
        egui::ComboBox::from_id_salt(id)
            .selected_text(shown.unwrap_or_default())
            .width(140.0)
            .show_ui(ui, |ui| {
                if let Some(own) = &own
                    && ui
                        .selectable_label(current.is_none(), name(own))
                        .on_hover_text(tr("The composition's own media"))
                        .clicked()
                {
                    chosen = Some(None);
                }
                ui.separator();
                for item in choices(stage, layer) {
                    let on = current.as_ref() == Some(&item);
                    if ui.selectable_label(on, name(&item)).clicked() {
                        chosen = Some(Some(item));
                    }
                }
            });
    });
    match chosen {
        Some(None) if current.is_some() => {
            cx.invoke_with("attr.clear", args!({"path": layer, "attr": attr}));
        }
        Some(Some(item)) if current.as_ref() != Some(&item) => {
            replace_media(cx, layer, &attr, &item)
        }
        _ => {}
    }
}

/// Shows Project item `item` for `layer`'s media Essential Property `attr`.
pub(crate) fn replace_media(
    cx: &mut PanelContext<'_>,
    layer: &PrimPath,
    attr: &str,
    item: &PrimPath,
) {
    cx.invoke_with(
        "essential.replace_media",
        args!({"layer": layer, "attr": attr, "item": item}),
    );
}

/// Light Options > Source of an environment light (AE's 源): a popup of the
/// comp's 2D layers whose picture lights the scene, or None.
pub(crate) fn light_source_picker(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    light: &PrimPath,
    id: egui::Id,
) {
    let stage = cx.stage;
    let current = stage
        .prim(light)
        .and_then(|v| query::static_value(&v, "light:source"))
        .and_then(|v| v.as_prim_ref().cloned());
    // AE takes 2D video, still and pre-comp layers of the same comp.
    let layers: Vec<PrimPath> = query::owning_comp(stage, light)
        .map(|comp| query::comp_layers(stage, &comp))
        .unwrap_or_default()
        .into_iter()
        .filter(|l| {
            l != light
                && !is_3d(stage, l)
                && !matches!(
                    query::layer_kind(stage, l).as_deref(),
                    Some("camera" | "light" | "null" | "adjustment" | "audio")
                )
        })
        .collect();
    let name = |l: &PrimPath| query::display_name_of(stage, l);
    let shown = current.as_ref().map_or_else(|| tr("None").to_owned(), name);
    let mut chosen = None;
    egui::ComboBox::from_id_salt(id)
        .selected_text(shown)
        .width(140.0)
        .show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), tr("None")).clicked() {
                chosen = Some(None);
            }
            for l in &layers {
                if ui
                    .selectable_label(current.as_ref() == Some(l), name(l))
                    .clicked()
                {
                    chosen = Some(Some(l.clone()));
                }
            }
        });
    match chosen.filter(|l| *l != current) {
        Some(Some(layer)) => cx.invoke_with(
            "attr.set",
            args!({"path": light, "attr": "light:source", "value": bae_model::Value::PrimRef(layer)}),
        ),
        Some(None) => cx.invoke_with("attr.clear", args!({"path": light, "attr": "light:source"})),
        None => {}
    }
}

/// The current value of an attribute at comp time `t` (keyframes and expressions
/// applied), or its static value / default.
pub(crate) fn current_value(
    eval: &mut Evaluator,
    stage: &Stage,
    path: &PrimPath,
    attr: &str,
    t: Time,
) -> Option<Value> {
    eval.evaluate_attribute(stage, path, attr, t)
        .ok()
        .or_else(|| query::static_value(&stage.prim(path)?, attr))
        .or_else(|| essential_value(eval, stage, path, attr, t))
}

/// [`current_value`] as the panels show it: with what is being dragged, and what an
/// expression makes of that.
pub(crate) fn shown_value(
    eval: &mut Evaluator,
    stage: &Stage,
    session: &SharedSession,
    path: &PrimPath,
    attr: &str,
    t: Time,
) -> Option<Value> {
    let (dragged, live) = {
        let s = session.lock();
        let dragged = s.preview_value(path, attr).cloned();
        // The graph previews a whole time mapping, not a single scrubbed
        // value. Sample that mapping at the playhead just as the viewer does.
        let remapping = attr == "time_remap"
            && s.key_preview
                .as_ref()
                .is_some_and(|k| k.specs.iter().any(|o| o.prim == *path && o.attr == attr));
        let follows = remapping || (dragged.is_some() && has_expression(stage, path, attr));
        (dragged, follows.then(|| s.live_overrides(stage)))
    };
    let Some(live) = live else {
        return dragged.or_else(|| current_value(eval, stage, path, attr, t));
    };
    eval.set_overrides(live);
    let shown = current_value(eval, stage, path, attr, t);
    eval.set_overrides(Vec::new());
    shown
}

/// A pre-comp layer's Essential Property without a value of its own: the
/// published property's value at the matching time in the pre-comp.
fn essential_value(
    eval: &mut Evaluator,
    stage: &Stage,
    layer: &PrimPath,
    attr: &str,
    t: Time,
) -> Option<Value> {
    use bae_model::essential;
    if !attr.starts_with(essential::OVERRIDE_PREFIX) {
        return None;
    }
    let comp = essential::layer_comp(stage, layer)?;
    let p = essential::properties(stage, &comp)
        .into_iter()
        .find(|p| p.override_attr() == attr)?;
    // The layer's time is the pre-comp's time.
    let inner = query::to_key_time(stage, layer, t);
    current_value(eval, stage, &p.target, &p.attr, inner)
}

/// Localized AE-style default name for a new item: `"<base> N"`, one more than
/// the highest N among the existing siblings and the items commands are about
/// to create (several Cmd+Y in one frame get Solid 1, Solid 2 …).
pub(crate) fn numbered(
    stage: &Stage,
    session: &SharedSession,
    parent: &PrimPath,
    base: &str,
) -> String {
    let base = tr(base);
    let existing = query::next_numbered_name(stage, parent, base);
    let next_existing = number_after(&existing, base).unwrap_or(1);
    let reserved = session
        .lock()
        .reserved_names(parent)
        .filter_map(|n| number_after(&n, base))
        .max()
        .map_or(0, |n| n + 1);
    format!("{base} {}", next_existing.max(reserved))
}

/// `N` of `"<base> N"`.
fn number_after(name: &str, base: &str) -> Option<u32> {
    name.strip_prefix(base)?.trim().parse().ok()
}

/// New Composition: open Composition Settings for a new comp in `folder`
/// (default /comps); OK creates it and opens it (AE).
pub(crate) fn new_comp(cx: &PanelContext<'_>, session: &SharedSession, folder: Option<&PrimPath>) {
    crate::dialogs::new_comp(cx, session, folder.cloned());
}

/// Create a layer in the active comp (above the selected layer, like AE) and select
/// it once it exists. `extra` adds `layer.create` parameters.
pub(crate) fn new_layer(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    kind: LayerKind,
    extra: serde_json::Value,
) {
    let Some(comp) = session.lock().active_comp.clone() else {
        return;
    };
    let index = above_selected(cx.stage, session, &comp);
    if let Some(layer) = new_layer_in(cx, session, comp, index, kind, extra) {
        session.lock().expect(Pending::Layer(layer));
    }
}

/// Where a new layer of `comp` goes: above its selected ones, else on top.
pub(crate) fn above_selected(stage: &Stage, session: &SharedSession, comp: &PrimPath) -> usize {
    let layers = query::comp_layers(stage, comp);
    let s = session.lock();
    let selected = s.selected_layers.iter();
    selected
        .filter_map(|l| layers.iter().position(|x| x == l))
        .min()
        .unwrap_or(0)
}

/// [`new_layer`] in any comp, at `index` of its layers unless `extra` says otherwise. What is
/// selected stays so.
pub(crate) fn new_layer_in(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    comp: PrimPath,
    index: usize,
    kind: LayerKind,
    extra: serde_json::Value,
) -> Option<PrimPath> {
    let stage = cx.stage;
    let folder = query::layers_folder(&comp);
    let base = match kind {
        LayerKind::Shape => "Shape Layer",
        LayerKind::Solid => "Solid",
        LayerKind::Null => "Null",
        LayerKind::Camera => "Camera",
        LayerKind::Light => "Light",
        LayerKind::Adjustment => "Adjustment Layer",
        LayerKind::Text => "Text",
        _ => "Layer",
    };
    let name = match (kind, extra.get("text").and_then(|t| t.as_str())) {
        // A name from a dialog (Solid Settings).
        _ if extra.get("name").and_then(|n| n.as_str()).is_some() => {
            extra["name"].as_str().unwrap_or_default().to_owned()
        }
        (LayerKind::Text, Some(t)) => t.to_owned(),
        _ => numbered(stage, session, &folder, base),
    };
    let path = query::unique_child_name(stage, &folder, &name);
    let path = folder.child(&path).ok()?;
    let mut params = args!({"comp": comp, "kind": kind, "name": name, "index": index});
    if let Some(info) = query::comp_info(stage, &comp) {
        crate::prefs::apply_layer_defaults(cx.resources, session, &info, kind, &mut params);
    }
    if matches!(kind, LayerKind::Solid | LayerKind::Adjustment) {
        let prefs = crate::prefs::current(cx.resources);
        let name = prefs.str("project.new_project_solids_folder");
        let name = if name == "Solids" || name.trim().is_empty() {
            bae_ui::tr("Solids")
        } else {
            name
        };
        params["solids_folder_name"] = json!(name);
        params["solids_folder_label"] = json!(prefs.int("labels.label_default_folder"));
    }
    if let (Some(p), serde_json::Value::Object(m)) = (params.as_object_mut(), extra) {
        p.extend(m);
    }
    cx.invoke_with("layer.create", params);
    session.lock().reserve_name(path.clone(), name);
    Some(path)
}

/// The comp info of the session's active comp.
pub(crate) fn active_comp(stage: &Stage, session: &SharedSession) -> Option<CompInfo> {
    let comp = session.lock().active_comp.clone()?;
    query::comp_info(stage, &comp)
}

/// A viewer tab uses the same swatch as its project item or layer.
pub(crate) fn related_tab(
    cx: &PanelContext<'_>,
    panel: &str,
    path: &PrimPath,
    name: &str,
) -> bae_ui::TabInfo {
    let tab = bae_ui::TabInfo::new(format!("{} {name}", tr(panel)));
    let prefs = crate::prefs::current(cx.resources);
    if !prefs.bool("appearance.use_label_color_for_related_tabs") {
        return tab;
    }
    let label = crate::actions::label_of(cx.stage, path);
    if (1..=16).contains(&label) {
        tab.label(bae_ui::settings::label_color(&prefs, label as usize))
    } else {
        tab
    }
}

/// Cache the composition's 3D eligibility independently of the selection.
#[derive(Debug, Default)]
pub(crate) struct Comp3d(Option<(PrimPath, u64, u64, bool)>);

impl Comp3d {
    pub(crate) fn active(&mut self, cx: &PanelContext<'_>) -> bool {
        let session = session(cx.resources);
        let path = session.lock().active_comp.clone();
        path.is_some_and(|path| self.check(cx.stage, &path))
    }

    pub(crate) fn check(&mut self, stage: &bae_model::Stage, path: &bae_model::PrimPath) -> bool {
        let revision = stage.revision();
        if let Some((comp, instance, rev, result)) = &mut self.0
            && *instance == stage.instance_id()
            && comp == path
        {
            if *rev == revision {
                return *result;
            }
            // Without one, only the layers that changed can be one.
            let layers = path.child("layers").ok();
            let mut looked = None;
            let mut may_differ = |change: &bae_model::Change| {
                use bae_model::Change;
                if matches!(change, Change::AttrChanged { attr, .. }
                    if !matches!(attr.as_str(), "three_d" | "kind"))
                {
                    return false;
                }
                let at = change.path();
                if *result || layers.as_ref().is_none_or(|l| at.is_prefix_of(l)) {
                    return true;
                }
                let layer = layers.as_ref().and_then(|l| at.child_of_holding(l));
                if layer.is_none() || looked == layer {
                    return false;
                }
                let is = layer.as_ref().is_some_and(|l| is_3d(stage, l));
                looked = layer;
                is
            };
            if stage.holds_since(*rev, &mut may_differ) {
                *rev = revision;
                return *result;
            }
        }
        let result = query::comp_layers(stage, path)
            .iter()
            .any(|layer| is_3d(stage, layer));
        self.0 = Some((path.clone(), stage.instance_id(), revision, result));
        result
    }
}

/// Whether a layer is 3D (`three_d` switch; cameras and lights always are).
pub(crate) fn is_3d(stage: &Stage, layer: &PrimPath) -> bool {
    let Some(v) = stage.prim(layer) else {
        return false;
    };
    query::static_value(&v, "three_d").and_then(|v| v.as_bool()) == Some(true)
        || matches!(
            query::layer_kind(stage, layer).as_deref(),
            Some("camera" | "light")
        )
}

/// An inline rename field (AE: Enter or clicking elsewhere commits, Esc cancels).
/// Returns `None` while editing, `Some(None)` when cancelled, `Some(Some(text))`
/// when committed. Focus is requested once, when the field first appears.
pub(crate) fn rename_field(
    ui: &mut Ui,
    rect: egui::Rect,
    buf: &mut String,
    id: Id,
) -> Option<Option<String>> {
    let started = ui.data(|d| d.get_temp::<bool>(id)).is_none();
    let r = ui
        .put(
            rect,
            egui::TextEdit::singleline(buf)
                .id(id.with("field"))
                .text_color(color::TEXT_STRONG),
        )
        .labeled(egui::WidgetType::TextEdit, tr("Name"));
    if started {
        r.request_focus();
        ui.data_mut(|d| d.insert_temp(id, true));
    }
    bae_ui::dialog::select_on_entry(&r, buf);
    if started {
        return None;
    }
    let (enter, escape) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    });
    let result = if escape {
        Some(None)
    } else if enter || r.lost_focus() || !r.has_focus() {
        Some(Some(buf.clone()))
    } else {
        None
    };
    if result.is_some() {
        ui.data_mut(|d| d.remove::<bool>(id));
    }
    result
}

/// A centered hint in an empty panel.
pub(crate) fn empty_hint(ui: &mut Ui, title: &str, body: &str) {
    ui.add_space((ui.available_height() / 2.0 - 30.0).max(8.0));
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new(title).color(color::TEXT_STRONG));
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(body)
                .color(color::TEXT_DIM)
                .font(theme::small()),
        );
    });
}

// Menus through non-generic entry points: egui's popup and menu code is generic over
// the closure and costs several KiB per closure type (about 14 KiB for a submenu), so
// the timeline and Graph Editor menus share one instantiation each.

pub(crate) use bae_ui::native_menu::context_menu;

/// `egui::Popup::menu(resp).show(add)`; scrolling as [`context_menu`].
pub(crate) fn popup_menu(resp: &egui::Response, add: &mut dyn FnMut(&mut Ui)) {
    use bae_ui::native_menu::{on_press, show_popup};
    show_popup(on_press(resp, egui::Popup::menu(resp)), add);
}

/// `widgets::menu_button(ui, title, add)` (a submenu inside a menu).
pub(crate) fn submenu(ui: &mut Ui, title: &str, add: &mut dyn FnMut(&mut Ui)) {
    // The lines begin as those of the menu it opens from, which can have room for marks.
    let room = ui.spacing().button_padding.x;
    widgets::menu_button(ui, title, |ui| {
        ui.spacing_mut().button_padding.x = room;
        add(ui);
    });
}

/// Values displayed by the three text panels over the viewer selection.
pub(crate) struct SelectedStyles<'a> {
    pub doc: &'a bae_model::TextDocument,
    pub range: std::ops::Range<usize>,
}

impl SelectedStyles<'_> {
    pub fn character<T: PartialEq>(&self, get: impl Fn(&bae_model::TextStyle) -> T) -> Option<T> {
        let first = get(self.doc.style_at(self.range.start));
        self.doc
            .runs
            .iter()
            .filter(|r| r.start > self.range.start && r.start < self.range.end)
            .all(|r| get(&r.style) == first)
            .then_some(first)
    }

    pub fn paragraph<T: PartialEq>(
        &self,
        get: impl Fn(&bae_model::ParagraphStyle) -> T,
    ) -> Option<T> {
        let first = get(self.doc.paragraph_at(self.range.start));
        self.doc
            .paragraphs
            .iter()
            .filter(|r| r.start > self.range.start && r.start < self.range.end)
            .all(|r| get(&r.style) == first)
            .then_some(first)
    }
}

/// AE's Constrain Proportions chain beside Scale or Size, in `rect`: lit when
/// on, an empty switch box when off (the chain shows dimly on hover). A click
/// turns it on or off for `paths`; Alt/Opt-click turning it on also gives
/// every dimension the first one's value (one undo step).
pub(crate) fn chain_switch(
    ui: &Ui,
    cx: &mut PanelContext<'_>,
    rect: egui::Rect,
    paths: &[PrimPath],
    attr: &str,
    now: Time,
    name: &str,
) {
    let stage = cx.stage;
    let on = paths.iter().all(|p| query::constrained(stage, p, attr));
    let tip = if cfg!(target_os = "macos") {
        "Constrain Proportions (Option+Click sets all dimensions to the same value.)"
    } else {
        "Constrain Proportions (Alt+Click sets all dimensions to the same value.)"
    };
    let resp = ui
        .interact(
            rect,
            ui.id().with(("chain", paths[0].as_str(), attr)),
            egui::Sense::click(),
        )
        .labeled_toggle(
            egui::WidgetType::Checkbox,
            &bae_ui::a11y::context(&[name, tr("Constrain Proportions")]),
            on,
        )
        .on_hover_text(tr(tip));
    let icon = egui::Rect::from_center_size(rect.center(), egui::vec2(12.0, 12.0));
    if on {
        bae_ui::icons::paint(ui.painter(), icon, bae_ui::icons::Icon::Link, color::TEXT);
    } else {
        ui.painter()
            .rect_filled(icon.expand(1.0), 1.0, color::SWITCH_BG);
        if resp.hovered() {
            bae_ui::icons::paint(
                ui.painter(),
                icon,
                bae_ui::icons::Icon::Link,
                color::ICON_DIM,
            );
        }
    }
    if resp.clicked()
        && paths
            .iter()
            .all(|p| query::locked_layer_of(stage, p).is_none())
    {
        let alt = ui.input(|i| i.modifiers.alt);
        cx.invoke_with(
            "attr.constrain",
            args!({
                "paths": paths,
                "attr": attr,
                "on": !on,
                "match_dimensions": alt && !on,
                "time": query::to_key_time(stage, &paths[0], now),
            }),
        );
    }
}
