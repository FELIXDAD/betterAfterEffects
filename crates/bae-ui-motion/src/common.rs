//! Helpers shared by the motion panels: the session resource, a cached evaluator,
//! time formatting, property labels and value editors that turn edits into commands.

use std::sync::Arc;

use bae_anim::Evaluator;
use bae_app::Resources;
use bae_model::{LayerKind, PrimPath, PrimType, Stage, StageEvent, Time, Value};
use bae_motion::query::{self, CompInfo};
use bae_ui::Accessible as _;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::theme::{self, color};
use bae_ui::widgets::{self, HotNumber};
use bae_ui::{PanelContext, tr};
use egui::{Color32, Id, Ui};
use serde_json::json;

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

pub(crate) fn attr_label(prim_type: Option<&PrimType>, attr: &str, three_d: bool) -> String {
    // A variable font axis: AE's "Font Axis @0" with the axis's name.
    if let Some(tag) = attr.strip_prefix(bae_model::schema::TEXT_AXIS_PREFIX) {
        return bae_ui::tr("Font Axis @0").replace("@0", bae_ui::tr(font_axis_name(tag)));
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
        "wiggle_transform:scale" => {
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

/// Unit drawn after a value.
fn suffix(attr: &str) -> &'static str {
    match attr {
        "transform:scale"
        | "transform:opacity"
        | "opacity"
        | "roundness"
        | "inner_roundness"
        | "outer_roundness"
        | "text:grouping_alignment"
        | "gradient_scale"
        | "wiggle_transform:scale"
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
        | "wave:phase" => "°",
        _ => "",
    }
}

fn decimals(attr: &str) -> usize {
    match attr {
        "transform:opacity" | "opacity" | "points" => 0,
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

enum Num {
    None,
    Typing,
    Live(f64),
    Commit(f64),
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
    bae_anim::value_range(&stage.prim(path)?, attr)
}

/// How a value editor draws its numbers.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NumStyle {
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
}

#[allow(clippy::too_many_arguments)]
fn number(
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
    let mut v = ui.data(|d| d.get_temp::<f64>(key)).unwrap_or(model);
    let places = decimals(attr);
    // AE's Properties panel drops a whole value's decimals ("960", "100%").
    let mixed = style.mixed & 1 != 0;
    let display = |x: f64| {
        if mixed {
            "–".to_owned()
        } else {
            crate::ae_panels::character::trimmed(x, places)
        }
    };
    let parse = |t: &str| widgets::eval(t);
    let resp = ui
        .push_id(id, |ui| {
            let mut hot = HotNumber::new(&mut v)
                .tint(tint)
                .decimals(places)
                .speed(if attr.ends_with("opacity") { 1.0 } else { 0.5 })
                .suffix(suffix)
                .label(name);
            if style.trim || mixed {
                hot = hot.text(&display, &parse);
            }
            if let Some((min, max)) = style.range {
                hot = hot.range(min..=max);
            }
            if let Some((width, _)) = style.field {
                hot = hot.field_width(width);
            }
            ui.add(hot)
        })
        .inner;
    if resp.drag_stopped_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.remove::<f64>(key));
        return Num::Commit(v);
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.insert_temp(key, v));
        return Num::Live(v);
    }
    if resp.changed() {
        return Num::Commit(v);
    }
    if resp.has_focus() {
        return Num::Typing;
    }
    Num::None
}

/// `style` for component `i` of a vector: its own mixed bit.
fn component(style: NumStyle, i: usize) -> NumStyle {
    NumStyle {
        mixed: (style.mixed >> i) & 1,
        ..style
    }
}

/// Values an enabled expression drives are red (AE).
pub(crate) const EXPRESSION_VALUE: Color32 = Color32::from_rgb(0xe0, 0x5a, 0x5a);

/// Editor for one property value (hot numbers, color swatch, checkbox, text).
/// `dims` limits vector components (2 for 2D layers). `name` is what screen
/// readers call the property ("Layer “Solid 1” · Position"); components get
/// X / Y / Z after it (issue #128).
#[allow(clippy::too_many_arguments)]
pub(crate) fn value_editor(
    ui: &mut Ui,
    id: Id,
    attr: &str,
    value: &Value,
    dims: usize,
    name: &str,
    expression: bool,
    range: Option<(f64, f64)>,
) -> Edit {
    value_editor_styled(
        ui,
        id,
        attr,
        value,
        dims,
        name,
        expression,
        NumStyle {
            range,
            ..NumStyle::default()
        },
    )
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
    expression: bool,
    style: NumStyle,
) -> Edit {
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
    let tint = if expression {
        EXPRESSION_VALUE
    } else {
        color::ACCENT
    };
    let axis = |i: usize| bae_ui::a11y::context(&[name, ["X", "Y", "Z"][i.min(2)]]);
    let mut out = Edit::None;
    let mut apply = |n: Num, f: &dyn Fn(f64) -> Value| match n {
        Num::None => {}
        Num::Typing => {
            if out == Edit::None {
                out = Edit::Typing;
            }
        }
        Num::Live(v) => out = Edit::Live(f(v)),
        Num::Commit(v) => out = Edit::Commit(f(v)),
    };
    ui.spacing_mut().item_spacing.x = 4.0;
    match value {
        Value::Float(v)
            if attr.ends_with("rotation")
                || attr.ends_with("rotation_x")
                || attr.ends_with("rotation_y")
                || attr.ends_with("skew_axis") =>
        {
            // AE shows rotation as revolutions + degrees: 1x+30.0°.
            let revs = (v / 360.0).trunc();
            let deg = v - revs * 360.0;
            // In fields: "0x+0°" over one underline (AE's Properties panel).
            let plain = NumStyle {
                field: None,
                mixed: style.mixed & 1,
                ..style
            };
            let x0 = ui.cursor().left();
            if fields {
                ui.spacing_mut().item_spacing.x = 0.0;
            }
            let n = number(
                ui,
                id.with(0),
                revs,
                "points",
                "x+",
                &bae_ui::a11y::context(&[name, tr("Revolutions")]),
                tint,
                plain,
            );
            apply(n, &|r| Value::Float(r.trunc() * 360.0 + deg));
            if fields {
                // The numbers' insets would read as a space: "0x+0°" (AE).
                ui.add_space(-3.0);
            }
            let n = number(
                ui,
                id.with(1),
                deg,
                attr,
                "°",
                &bae_ui::a11y::context(&[name, tr("Degrees")]),
                tint,
                plain,
            );
            apply(n, &|d| Value::Float(revs * 360.0 + d));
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
            let n = number(ui, id, *v, attr, suffix(attr), name, tint, style);
            apply(n, &|x| Value::Float(x));
        }
        Value::Int(v) => {
            let n = number(ui, id, *v as f64, "points", "", name, tint, style);
            apply(n, &|x| Value::Int(x.round() as i64));
        }
        Value::Vec2(v) | Value::Vec3([v @ .., _])
            if matches!(value, Value::Vec2(_)) || dims == 2 =>
        {
            let v = [v[0], v[1]];
            let z = match value {
                Value::Vec3(a) => Some(a[2]),
                _ => None,
            };
            let linked = (attr.ends_with("scale") || attr == "size") && !style.unlinked;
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
                    component(style, i),
                );
                apply(n, &|x| {
                    let mut w = v;
                    if linked && v[i] != 0.0 {
                        let f = x / v[i];
                        w = [v[0] * f, v[1] * f];
                    }
                    w[i] = x;
                    match z {
                        Some(z) => Value::Vec3([
                            w[0],
                            w[1],
                            if linked && v[i] != 0.0 {
                                z * x / v[i]
                            } else {
                                z
                            },
                        ]),
                        None => Value::Vec2(w),
                    }
                });
                if i == 0 && !fields {
                    ui.label(",");
                }
            }
        }
        Value::Vec3(v) => {
            let v = *v;
            let linked = attr.ends_with("scale") && !style.unlinked;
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
                    component(style, i),
                );
                apply(n, &|x| {
                    let mut w = v;
                    if linked && v[i] != 0.0 {
                        let f = x / v[i];
                        w = [v[0] * f, v[1] * f, v[2] * f];
                    }
                    w[i] = x;
                    Value::Vec3(w)
                });
                if i < 2 && !fields {
                    ui.label(",");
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
    let peers_of = |stage: &Stage| {
        let mut peers = edit_peers(stage, session, path, attr);
        for p in also {
            if p != path && !peers.contains(p) {
                peers.push(p.clone());
            }
        }
        peers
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
            let dragged = session
                .lock()
                .scrub
                .as_ref()
                .is_some_and(|s| s.path == *path && s.attr == attr && s.committed.is_none());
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
            if selected.contains(&kt) {
                let from = query::sample_attr(cx.stage, path, attr, kt);
                let range = value_range(cx.stage, path, attr);
                for k in selected.into_iter().filter(|k| *k != kt) {
                    let v = match (&from, query::sample_attr(cx.stage, path, attr, k)) {
                        (Some(from), Some(base)) if dragged => offset(&base, from, &value, range),
                        _ => value.clone(),
                    };
                    also_keys.push(json!({"path": path, "attr": attr, "time": k, "value": v}));
                }
            }
            let edits: Vec<serde_json::Value> = std::iter::once((path.clone(), value))
                .chain(peers)
                .map(|(p, v)| {
                    let time = query::to_key_time(cx.stage, &p, t);
                    json!({"path": p, "attr": attr, "time": time, "value": v})
                })
                .chain(also_keys)
                .collect();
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
                    json!({ "edits": edits, "auto_key": auto_key }),
                );
            }
        }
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
                    .filter(|(p, a)| a == attr && same_owner(stage, path, p))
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
        cx.invoke_with("text.set_path", json!({"layer": layer, "mask": mask}));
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
            json!({"path": stroke, "attr": "clone:source", "value": bae_model::Value::PrimRef(layer)}),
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
            cx.invoke_with("attr.clear", json!({"path": layer, "attr": attr}));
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
        json!({"layer": layer, "attr": attr, "item": item}),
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
            json!({"path": light, "attr": "light:source", "value": bae_model::Value::PrimRef(layer)}),
        ),
        Some(None) => cx.invoke_with("attr.clear", json!({"path": light, "attr": "light:source"})),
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
    let stage = cx.stage;
    let (comp, index) = {
        let s = session.lock();
        let Some(comp) = s.active_comp.clone() else {
            return;
        };
        let layers = query::comp_layers(stage, &comp);
        let index = s
            .selected_layers
            .iter()
            .filter_map(|l| layers.iter().position(|x| x == l))
            .min()
            .unwrap_or(0);
        (comp, index)
    };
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
    let Ok(path) = folder.child(&query::unique_child_name(stage, &folder, &name)) else {
        return;
    };
    let mut params = json!({"comp": comp, "kind": kind, "name": name, "index": index});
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
    let mut s = session.lock();
    s.expect(Pending::Layer(path.clone()));
    s.reserve_name(path, name);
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
        // AE selects the whole name: typing replaces it.
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), r.id) {
            let end = egui::text::CCursor::new(buf.chars().count());
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    end,
                )));
            state.store(ui.ctx(), r.id);
        }
        ui.data_mut(|d| d.insert_temp(id, true));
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

/// `resp.context_menu(add)`; scrolling in a floating panel window too small
/// for it (`bae_ui::native_menu::scroll_within_window`).
pub(crate) fn context_menu(resp: &egui::Response, add: &mut dyn FnMut(&mut Ui)) {
    resp.context_menu(|ui| bae_ui::native_menu::scroll_within_window(ui, |ui| add(ui)));
}

/// `egui::Popup::menu(resp).show(add)`; scrolling as [`context_menu`].
pub(crate) fn popup_menu(resp: &egui::Response, add: &mut dyn FnMut(&mut Ui)) {
    egui::Popup::menu(resp).show(|ui| bae_ui::native_menu::scroll_within_window(ui, |ui| add(ui)));
}

/// `widgets::menu_button(ui, title, add)` (a submenu inside a menu).
pub(crate) fn submenu(ui: &mut Ui, title: &str, add: &mut dyn FnMut(&mut Ui)) {
    widgets::menu_button(ui, title, |ui| add(ui));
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
            json!({
                "paths": paths,
                "attr": attr,
                "on": !on,
                "match_dimensions": alt && !on,
                "time": query::to_key_time(stage, &paths[0], now),
            }),
        );
    }
}
