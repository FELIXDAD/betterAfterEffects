//! The Effect menu: which of its lines work, what their dialogs are to `art.add_effect`, and an
//! effect that is there opened again.
// Covers in part: `ai:effect/Live Adobe Round Corners`, `ai:menu/Live Adobe Round Corners`, `ai:effect/Live Pucker & Bloat`, `ai:menu/Live Pucker & Bloat`: not compared in a window yet
// Covers in part: `ai:effect/Live Zig Zag`, `ai:menu/Live Zig Zag`, `ai:effect/Live Offset Path`, `ai:menu/Live Offset Path`: not compared in a window yet
// Covers in part: `ai:effect/Live Roughen`, `ai:menu/Live Roughen`: other random numbers
// Covers in part: `ai:effect/Live Twist`, `ai:menu/Live Twist`: not compared in a window yet
// Covers in part: `ai:effect/Live Transform`, `ai:menu/Live Transform`: about the middle only, patterns go along, no random
// Covers in part: `ai:effect/Live Scribble and Tweak`, `ai:menu/Live Scribble and Tweak`: other random numbers
// Covers in part: `ai:effect/Live Scribble Fill`, `ai:menu/Live Scribble Fill`: other random numbers, no small picture in its dialog
// Covers in part: `ai:effect/Live Free Distort`, `ai:menu/Live Free Distort`: its dialog shows a box and not the object
// Covers in part: `ai:effect/Live Outline Stroke`, `ai:menu/Live Outline Stroke`: not compared in a window yet
// Covers in part: `ai:effect/Live Pathfinder Add`, `ai:menu/Live Pathfinder Add`, `ai:effect/Live Pathfinder Intersect`, `ai:menu/Live Pathfinder Intersect`: not in .ai files yet
// Covers in part: `ai:effect/Live Pathfinder Exclude`, `ai:menu/Live Pathfinder Exclude`, `ai:effect/Live Pathfinder Subtract`, `ai:menu/Live Pathfinder Subtract`: not in .ai files yet
// Covers in part: `ai:effect/Live Pathfinder Minus Back`, `ai:menu/Live Pathfinder Minus Back`, `ai:effect/Live Pathfinder Divide`, `ai:menu/Live Pathfinder Divide`: not in .ai files yet
// Covers in part: `ai:effect/Live Pathfinder Trim`, `ai:menu/Live Pathfinder Trim`, `ai:effect/Live Pathfinder Merge`, `ai:menu/Live Pathfinder Merge`: not in .ai files yet
// Covers in part: `ai:effect/Live Pathfinder Crop`, `ai:menu/Live Pathfinder Crop`, `ai:effect/Live Pathfinder Outline`, `ai:menu/Live Pathfinder Outline`: not in .ai files yet
// Covers in part: `ai:effect/Live Pathfinder Hard Mix`, `ai:menu/Live Pathfinder Hard Mix`, `ai:effect/Live Pathfinder Soft Mix`, `ai:menu/Live Pathfinder Soft Mix`: mixes light and not inks, not in .ai files yet
// Covers in part: `ai:effect/Live Rectangle`, `ai:menu/Live Rectangle`, `ai:effect/Live Rounded Rectangle`, `ai:menu/Live Rounded Rectangle`, `ai:effect/Live Ellipse`, `ai:menu/Live Ellipse`: not in .ai files yet
// Covers in part: `ai:effect/Live Adobe Drop Shadow`, `ai:menu/Live Adobe Drop Shadow`: not compared in a window yet
// Covers in part: `ai:effect/Live Outer Glow`, `ai:menu/Live Outer Glow`, `ai:effect/Live Feather`, `ai:menu/Live Feather`: not compared in a window yet
// Covers in part: `ai:effect/Live Inner Glow`, `ai:menu/Live Inner Glow`: not compared in a window yet
// Covers in part: `ai:effect/Live Adobe PSL Gaussian Blur`, `ai:menu/Live Adobe PSL Gaussian Blur`: its dialog has no picture
// Covers in part: `ai:effect/Live Deform Arc`, `ai:menu/Live Deform Arc`, `ai:effect/Live Deform Arc Lower`, `ai:menu/Live Deform Arc Lower`, `ai:effect/Live Deform Arc Upper`, `ai:menu/Live Deform Arc Upper`: a bend with a distortion is a little off, not compared in a window yet
// Covers in part: `ai:effect/Live Deform Arch`, `ai:menu/Live Deform Arch`, `ai:effect/Live Deform Bulge`, `ai:menu/Live Deform Bulge`, `ai:effect/Live Deform Shell Lower`, `ai:menu/Live Deform Shell Lower`: a bend with a distortion is a little off, not compared in a window yet
// Covers in part: `ai:effect/Live Deform Shell Upper`, `ai:menu/Live Deform Shell Upper`, `ai:effect/Live Deform Flag`, `ai:menu/Live Deform Flag`, `ai:effect/Live Deform Wave`, `ai:menu/Live Deform Wave`: a bend with a distortion is a little off, not compared in a window yet
// Covers in part: `ai:effect/Live Deform Fish`, `ai:menu/Live Deform Fish`, `ai:effect/Live Deform Rise`, `ai:menu/Live Deform Rise`, `ai:effect/Live Deform Fisheye`, `ai:menu/Live Deform Fisheye`: a bend with a distortion is a little off, not compared in a window yet
// Covers in part: `ai:effect/Live Deform Inflate`, `ai:menu/Live Deform Inflate`, `ai:effect/Live Deform Squeeze`, `ai:menu/Live Deform Squeeze`, `ai:effect/Live Deform Twist`, `ai:menu/Live Deform Twist`: a bend with a distortion is a little off, not compared in a window yet
use bae_draw::effects::{self, Def, Set};
use bae_model::{PrimPath, Stage, Value};
use bae_ui::{Accessible as _, Invocation, PanelContext};
use bae_ui_panels::table::{Part, Value as Shown, Values, Window};
use egui::{Pos2, Rect, Sense, Stroke, StrokeKind, Ui, WidgetType, vec2};
use serde_json::{Map, Value as Json, json};

use crate::state;

pub const COMMAND: &str = "art.add_effect";

/// Lines of the menu that do nothing but open a dialog, by the effect that dialog is of.
const DIALOGS: &[(&str, &str, &str)] = &[
    (
        "draw.fx_round_corners",
        "ai.fx.round_corners",
        effects::ROUND_CORNERS,
    ),
    (
        "draw.fx_pucker",
        "ai.fx.pucker_bloat",
        effects::PUCKER_BLOAT,
    ),
    ("draw.fx_zig_zag", "ai.fx.zig_zag", effects::ZIG_ZAG),
    ("draw.fx_roughen", "ai.fx.roughen", effects::ROUGHEN),
    ("draw.fx_twist", "ai.fx.twist", effects::TWIST),
    ("draw.fx_offset", "ai.fx.offset_path", effects::OFFSET_PATH),
    ("draw.fx_transform", "ai.fx.transform", effects::TRANSFORM),
    ("draw.fx_tweak", "ai.fx.tweak", effects::TWEAK),
    (
        "draw.fx_free_distort",
        "ai.fx.free_distort",
        effects::FREE_DISTORT,
    ),
    ("draw.fx_scribble", SCRIBBLE, effects::SCRIBBLE),
    ("draw.fx_soft_mix", PATHFINDER, effects::PATHFINDER),
    ("draw.fx_rectangle", "ai.fx.shape", effects::SHAPE),
    ("draw.warp_arc", WARP, effects::WARP),
    ("draw.fx_drop_shadow", "ai.fx.drop_shadow", effects::SHADOW),
    (
        "draw.fx_outer_glow",
        "ai.fx.outer_glow",
        effects::OUTER_GLOW,
    ),
    (
        "draw.fx_inner_glow",
        "ai.fx.inner_glow",
        effects::INNER_GLOW,
    ),
    ("draw.fx_feather", "ai.fx.feather", effects::FEATHER),
    (
        "draw.ps_gaussian_blur",
        "ai.fx.gaussian_blur",
        effects::GAUSSIAN_BLUR,
    ),
];

const WARP: &str = "ai.fx.warp";
const SCRIBBLE: &str = "ai.fx.scribble";
const PATHFINDER: &str = "ai.fx.pathfinder";

/// What the Pathfinder effect does, as the menu (`draw.fx_…`) and the dialog have it.
const HOW: &[&str] = &[
    "add",
    "intersect",
    "exclude",
    "subtract",
    "minus_back",
    "divide",
    "trim",
    "merge",
    "crop",
    "outline",
    "hard_mix",
    "soft_mix",
];

/// The shapes of Convert to Shape as the dialog has them.
const SHAPES: &[&str] = &["rectangle", "rounded", "ellipse"];

/// The line of the menu that is the effect without any numbers.
const OUTLINE: &str = "draw.fx_outline_stroke";

/// Lines that do their effect at once; and which of the Pathfinder's it is.
const AT_ONCE: &[(&str, Option<usize>)] = &[
    (OUTLINE, None),
    ("draw.fx_add", Some(0)),
    ("draw.fx_intersect", Some(1)),
    ("draw.fx_exclude", Some(2)),
    ("draw.fx_subtract", Some(3)),
    ("draw.fx_minus_back", Some(4)),
    ("draw.fx_divide", Some(5)),
    ("draw.fx_trim", Some(6)),
    ("draw.fx_merge", Some(7)),
    ("draw.fx_crop", Some(8)),
    ("draw.fx_outline", Some(9)),
    ("draw.fx_hard_mix", Some(10)),
];

/// The styles of a warp as the menu (`draw.warp_…`) and the dialog have them.
const WARPS: &[&str] = &[
    "arc",
    "arc_lower",
    "arc_upper",
    "arch",
    "bulge",
    "shell_lower",
    "shell_upper",
    "flag",
    "wave",
    "fish",
    "rise",
    "fisheye",
    "inflate",
    "squeeze",
    "twist",
];

/// The choice in its dialog that a line of the menu asks for, and which: the style of a warp.
pub fn asked_of(line: &str) -> Option<(&'static str, &'static str)> {
    let find = |all: &'static [&'static str], name: &str| {
        let mut all = all.iter().copied();
        all.find(|known| *known == name)
    };
    if let Some(style) = line.strip_prefix("draw.warp_") {
        return Some(("style", find(WARPS, style)?));
    }
    match line.strip_prefix("draw.fx_")? {
        "soft_mix" => Some(("operation", "soft_mix")),
        shape => Some(("shape", find(SHAPES, shape)?)),
    }
}

/// The two lines above the others: the last one with its numbers, and its dialog.
pub const AGAIN: &str = "draw.effect_again";
pub const LAST: &str = "draw.effect_last";
pub const LASTS: &[&str] = &[AGAIN, LAST];

/// What this does by itself.
pub fn actions() -> impl Iterator<Item = &'static str> {
    let at_once = AT_ONCE.iter().map(|(line, _)| *line);
    LASTS.iter().copied().chain(at_once)
}

/// Whether a line of the menu does something.
pub fn works(line: &str) -> bool {
    DIALOGS.iter().any(|(id, ..)| *id == line)
        || asked_of(line).is_some()
        || AT_ONCE.iter().any(|(id, _)| *id == line)
}

fn of_window(window: &str) -> Option<&'static str> {
    let found = DIALOGS.iter().find(|(_, id, _)| *id == window)?;
    Some(found.2)
}

fn window_of(effect: &str) -> Option<&'static str> {
    let found = DIALOGS.iter().find(|(.., name)| *name == effect)?;
    Some(found.1)
}

/// What is not made yet of these dialogs.
pub fn is_missing(window: &str, control: &str) -> bool {
    let missing: &[&str] = match window {
        "ai.fx.transform" => &["random", "origin", "objects", "patterns"],
        PATHFINDER => &["precision", "redundant", "unpainted"],
        _ => &[],
    };
    missing.contains(&control)
}

pub fn has_choice(window: &str, choice: &str) -> bool {
    window != PATHFINDER || choice != "trap"
}

/// A control of a dialog and the parameter it is; `as_is`: a number, else a switch between two
/// names, the second of which is 1.
const NUMBERS: &[(&str, &str, &str)] = &[
    (effects::ROUND_CORNERS, "radius", "radius"),
    (effects::PUCKER_BLOAT, "amount", "d_factor"),
    (effects::ZIG_ZAG, "ridges", "ridges"),
    (effects::ROUGHEN, "detail", "detail"),
    (effects::TWIST, "angle", "angle"),
    (effects::OFFSET_PATH, "offset", "ofst"),
    (effects::OFFSET_PATH, "miter_limit", "mlim"),
    (effects::TRANSFORM, "scale_x", "scaleH_Percent"),
    (effects::TRANSFORM, "scale_y", "scaleV_Percent"),
    (effects::TRANSFORM, "move_x", "moveH_Pts"),
    (effects::TRANSFORM, "move_y", "moveV_Pts"),
    (effects::TRANSFORM, "angle", "rotate_Degrees"),
    (effects::TRANSFORM, "copies", "numCopies"),
    (effects::TRANSFORM, "scale_strokes", "scaleLines"),
    (effects::TRANSFORM, "reflect_x", "reflectX"),
    (effects::TRANSFORM, "reflect_y", "reflectY"),
    (effects::TWEAK, "anchors", "anch"),
    (effects::TWEAK, "handles_in", "in"),
    (effects::TWEAK, "handles_out", "out"),
    (effects::SCRIBBLE, "angle", "Angle"),
    (effects::SCRIBBLE, "overlap", "EdgeOverlap"),
    (
        effects::SCRIBBLE,
        "overlap_variation",
        "EdgeOverlapVariation",
    ),
    (effects::SCRIBBLE, "stroke", "StrokeWidth"),
    (effects::SCRIBBLE, "curviness", "Scribbliness"),
    (
        effects::SCRIBBLE,
        "curviness_variation",
        "ScribbleVariation",
    ),
    (effects::SCRIBBLE, "spacing", "Spacing"),
    (effects::SCRIBBLE, "spacing_variation", "SpacingVariation"),
    (effects::PATHFINDER, "rate", "Mix"),
    (effects::SHAPE, "width", "AbsWidth"),
    (effects::SHAPE, "height", "AbsHeight"),
    (effects::SHAPE, "extra_width", "RelWidth"),
    (effects::SHAPE, "extra_height", "RelHeight"),
    (effects::SHAPE, "radius", "CornerRadius"),
    (effects::WARP, "bend", "DeformValue"),
    (effects::WARP, "horizontal", "DeformHoriz"),
    (effects::WARP, "vertical", "DeformVert"),
    (effects::SHADOW, "opacity", "opac"),
    (effects::SHADOW, "x", "horz"),
    (effects::SHADOW, "y", "vert"),
    (effects::SHADOW, "blur", "blur"),
    (effects::SHADOW, "darkness", "dark"),
    (effects::OUTER_GLOW, "opacity", "opac"),
    (effects::OUTER_GLOW, "blur", "blur"),
    (effects::INNER_GLOW, "opacity", "opac"),
    (effects::INNER_GLOW, "blur", "blur"),
    (effects::FEATHER, "radius", "Radius"),
    (effects::GAUSSIAN_BLUR, "radius", "blur"),
];

/// [`effects::BLENDS`] as the dialogs have them.
const BLENDS: &[&str] = &[
    "normal",
    "multiply",
    "screen",
    "overlay",
    "soft_light",
    "hard_light",
    "color_dodge",
    "color_burn",
    "darken",
    "lighten",
    "difference",
    "exclusion",
    "hue",
    "saturation",
    "color",
    "luminosity",
];

/// The parameters the color of a dialog is.
const SHADES: [&str; 3] = ["red", "green", "blue"];

/// Choices: the names of the values 0, 1, 2.
const CHOICES: &[(&str, &str, &str, &[&str])] = &[
    (
        effects::ZIG_ZAG,
        "measure",
        "absoluteness",
        &["relative", "absolute"],
    ),
    (
        effects::ZIG_ZAG,
        "points",
        "roundness",
        &["corner", "smooth"],
    ),
    (
        effects::ROUGHEN,
        "measure",
        "absoluteness",
        &["relative", "absolute"],
    ),
    (
        effects::ROUGHEN,
        "points",
        "roundness",
        &["corner", "smooth"],
    ),
    (
        effects::OFFSET_PATH,
        "joins",
        "jntp",
        &["round", "bevel", "miter"],
    ),
    (
        effects::TWEAK,
        "measure",
        "absoluteness",
        &["relative", "absolute"],
    ),
    (effects::PATHFINDER, "operation", "Command", HOW),
    (effects::SHAPE, "shape", "Shape", SHAPES),
    (
        effects::SHAPE,
        "size",
        "Absolute",
        &["relative", "absolute"],
    ),
    (effects::WARP, "axis", "Rotate", &["horizontal", "vertical"]),
    (effects::SHADOW, "blend", "blnd", BLENDS),
    (effects::SHADOW, "paint", "csrc", &["color", "darkness"]),
    (effects::INNER_GLOW, "from", "gtyp", &["center", "edge"]),
    (effects::OUTER_GLOW, "blend", "blnd", BLENDS),
    (effects::INNER_GLOW, "blend", "blnd", BLENDS),
];

/// Controls that are percent of the object or points, and the parameter each is then.
fn sizes(effect: &str, relative: bool) -> &'static [(&'static str, &'static str)] {
    match (effect, relative) {
        (effects::ZIG_ZAG, true) => &[("size", "relAmount")],
        (effects::ZIG_ZAG, false) => &[("size", "amount")],
        (effects::ROUGHEN, true) => &[("size", "size")],
        (effects::ROUGHEN, false) => &[("size", "asiz")],
        (effects::TWEAK, true) => &[("horizontal", "horz"), ("vertical", "vert")],
        (effects::TWEAK, false) => &[("horizontal", "ahor"), ("vertical", "aver")],
        _ => &[],
    }
}

/// Ways to scribble: angle, overlap and its variation, stroke, curviness and its variation, spacing
/// and its variation, as the dialog says them.
const SCRIBBLES: &[(&str, [f64; 8])] = &[
    ("default", [30.0, 0.0, 5.0, 3.0, 5.0, 1.0, 5.0, 0.5]),
    ("childlike", [10.0, 4.0, 10.0, 2.0, 40.0, 25.0, 10.0, 6.0]),
    ("dense", [45.0, 1.0, 2.0, 1.5, 8.0, 4.0, 1.6, 0.4]),
    ("loose", [20.0, 5.0, 9.0, 2.0, 55.0, 15.0, 11.0, 4.0]),
    ("moire", [35.0, 0.0, 0.0, 0.5, 0.0, 0.0, 1.5, 0.0]),
    ("sharp", [50.0, 0.0, 4.0, 1.0, 0.0, 0.0, 4.0, 1.0]),
    ("sketch", [40.0, -1.0, 3.0, 0.8, 15.0, 10.0, 3.0, 1.0]),
    ("snarl", [60.0, 0.0, 6.0, 0.8, 90.0, 10.0, 6.0, 3.0]),
    ("swash", [5.0, -3.0, 8.0, 4.0, 20.0, 15.0, 9.0, 3.0]),
    ("tight", [30.0, 0.0, 1.0, 2.0, 15.0, 5.0, 3.0, 0.5]),
    ("zig_zag", [90.0, 0.0, 1.0, 2.5, 0.0, 0.0, 8.0, 0.0]),
];
const SCRIBBLED: [&str; 8] = [
    "angle",
    "overlap",
    "overlap_variation",
    "stroke",
    "curviness",
    "curviness_variation",
    "spacing",
    "spacing_variation",
];

/// A control of a dialog was changed: the others that follow.
pub fn changed(window: &str, control: &str, values: &mut Values) {
    if window != SCRIBBLE {
        return;
    }
    if control != "settings" {
        values.insert("settings", Shown::Text("custom".to_owned()));
        return;
    }
    let of = values.get("settings").and_then(Shown::text);
    let of = SCRIBBLES.iter().find(|(name, _)| Some(*name) == of);
    for (control, value) in of.iter().flat_map(|(_, own)| SCRIBBLED.iter().zip(own)) {
        values.insert(control, Shown::Number(*value));
    }
}

/// How much of what the dialog says one is.
fn times(key: &str) -> f64 {
    match key {
        // (Down is above 0 there.)
        "moveV_Pts" => -1.0,
        // Percent.
        "DeformValue" | "DeformHoriz" | "DeformVert" | "opac" | "Scribbliness"
        | "ScribbleVariation" | "Mix" => 0.01,
        _ => 1.0,
    }
}

/// The parameters a dialog says.
fn params(effect: &str, values: &Map<String, Json>) -> Json {
    let mut out = Map::new();
    for (_, control, key) in NUMBERS.iter().filter(|(of, ..)| *of == effect) {
        let value = match values.get(*control) {
            Some(Json::Bool(on)) => f64::from(u8::from(*on)),
            Some(value) => value.as_f64().unwrap_or(0.0) * times(key),
            None => continue,
        };
        // (0 and not -0.)
        out.insert((*key).to_owned(), json!(value + 0.0));
    }
    for (_, control, key, names) in CHOICES.iter().filter(|(of, ..)| *of == effect) {
        let is = values.get(*control).and_then(Json::as_str);
        if let Some(at) = names.iter().position(|name| Some(*name) == is) {
            out.insert((*key).to_owned(), json!(at as f64));
        }
    }
    let relative = values.get("measure").and_then(Json::as_str) == Some("relative");
    for (control, key) in sizes(effect, relative) {
        // (The other one follows from it, for each object.)
        let size = values.get(*control).cloned();
        out.extend(size.map(|size| ((*key).to_owned(), size)));
    }
    if let Some(def) = effects::def(effect).filter(|_| effect == effects::FREE_DISTORT) {
        let all = def.params.iter().map(|p| p.key);
        out.extend(all.filter_map(|key| Some((key.to_owned(), values.get(key)?.clone()))));
    }
    if effect == effects::WARP {
        let style = values.get("style").and_then(Json::as_str);
        let style = WARPS.iter().position(|w| Some(*w) == style).unwrap_or(0);
        out.insert("DeformStyle".to_owned(), json!(style as f64 + 1.0));
    }
    if let Some(Json::Array(color)) = values.get("color") {
        let shades = SHADES.map(str::to_owned).into_iter();
        out.extend(shades.zip(color.iter().cloned()));
    }
    Json::Object(out)
}

/// 0.29 of a hundred is 29. (And 0 is not -0.)
fn near(v: f64) -> f64 {
    (v * 1e9).round() / 1e9 + 0.0
}

/// The controls of a dialog as `set` has them.
fn show(set: &Set, values: &mut Values) {
    let Some(def) = effects::def(set.name) else {
        return;
    };
    let of = |key: &str| {
        let at = def.params.iter().position(|p| p.key == key)?;
        Some((def.params[at].kind, *set.values.get(at)?))
    };
    for (_, control, key) in NUMBERS.iter().filter(|(of, ..)| *of == set.name) {
        match of(key) {
            Some((effects::Kind::Flag, v)) => values.insert(control, Shown::On(v != 0.0)),
            Some((_, v)) => values.insert(control, Shown::Number(near(v / times(key)))),
            None => None,
        };
    }
    for (_, control, key, names) in CHOICES.iter().filter(|(of, ..)| *of == set.name) {
        if let Some(name) = of(key).and_then(|(_, v)| names.get(v as usize)) {
            values.insert(control, Shown::Text((*name).to_owned()));
        }
    }
    let relative = of("absoluteness").is_some_and(|(_, v)| v == 0.0);
    for (control, key) in sizes(set.name, relative) {
        values.extend(of(key).map(|(_, size)| (*control, Shown::Number(near(size)))));
    }
    if set.name == effects::FREE_DISTORT {
        values.extend(set.params().map(|(key, v)| (key, Shown::Number(v))));
    }
    if set.name == effects::SCRIBBLE {
        let now = SCRIBBLED.map(|control| values.get(control).and_then(Shown::number));
        let is = SCRIBBLES.iter().find(|(_, own)| own.map(Some) == now);
        let is = is.map_or("custom", |(name, _)| name);
        values.insert("settings", Shown::Text(is.to_owned()));
    }
    if let Some((_, style)) = of("DeformStyle") {
        let style = WARPS.get((style as usize).saturating_sub(1));
        values.insert(
            "style",
            Shown::Text((*style.unwrap_or(&WARPS[0])).to_owned()),
        );
    }
    if let [Some(r), Some(g), Some(b)] = SHADES.map(|key| of(key).map(|(_, v)| v)) {
        values.insert("color", Shown::Color([r, g, b, 1.0]));
    }
}

/// A dialog opens with the effect it is asked for, or as the effect was last used.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    let Some(effect) = of_window(window.id) else {
        return;
    };
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let edited = state
        .edited
        .take_if(|(_, begun)| !*begun)
        .map(|(path, _)| path);
    let set = edited
        .as_ref()
        .and_then(|path| Set::read_any(cx.stage, path));
    if let Some(set) = set.filter(|set| set.name == effect) {
        show(&set, values);
        state.edited = edited.map(|path| (path, true));
        return;
    }
    state.edited = None;
    if let Some(last) = state
        .last_effect
        .as_ref()
        .filter(|last| last.name == effect)
    {
        show(last, values);
    }
    if let Some((control, is)) = state.asked_effect.take()
        && window.part(control).is_some()
    {
        values.insert(control, Shown::Text(is.to_owned()));
    }
}

/// Has the effect that `params` add be done to the fill or stroke that is chosen in the Appearance
/// panel, if one is.
fn on_item(state: &state::DrawState, objects: &[PrimPath], params: &mut Json) {
    if let Some((_, item)) = state.item.as_ref().filter(|(of, _)| of == objects) {
        params["on"] = json!(item);
    }
}

/// What OK of a dialog runs. `None`: it is no effect's.
pub fn runs(
    cx: &PanelContext<'_>,
    window: &str,
    values: &Map<String, Json>,
    objects: &[PrimPath],
) -> Option<Invocation> {
    let effect = of_window(window)?;
    let params = params(effect, values);
    let shared = state::of(cx.resources);
    let state = shared.lock();
    if let Some((path, true)) = &state.edited {
        let params = json!({"effects": [path], "params": params});
        return Some(Invocation::with_params("art.set_effect", params));
    }
    let mut params = json!({"objects": objects, "effect": effect, "params": params});
    on_item(&state, objects, &mut params);
    (!objects.is_empty()).then(|| Invocation::with_params(COMMAND, params))
}

/// OK was pressed: the next one of its kind begins like this.
pub fn ran(cx: &PanelContext<'_>, does: &Invocation) {
    if does.id == COMMAND || does.id == "art.set_effect" {
        let shared = state::of(cx.resources);
        let mut state = shared.lock();
        state.edited = None;
        let effect = does.params.get("effect").and_then(Json::as_str);
        if let Some(def) = effect.and_then(effects::def) {
            let of = |key: &str| does.params["params"].get(key).and_then(Json::as_f64);
            let values = def.params.iter().map(|p| of(p.key).unwrap_or(p.default));
            state.last_effect = Some(Set::new(def, values.collect()));
        }
    }
}

/// Opens the dialog of an effect that is there. `false`: nobody made one.
pub fn edit(cx: &mut PanelContext<'_>, effect: &PrimPath) -> bool {
    let window = Set::read_any(cx.stage, effect).and_then(|set| window_of(set.name));
    let Some(window) = window else {
        return false;
    };
    state::of(cx.resources).lock().edited = Some((effect.clone(), false));
    cx.invoke(window);
    true
}

/// `false`: it is none of [`actions`].
pub fn act(id: &str, cx: &mut PanelContext<'_>) -> bool {
    if let Some((_, which)) = AT_ONCE.iter().find(|(line, _)| *line == id) {
        let selection = state::of(cx.resources).lock().selection(cx.stage);
        if !selection.is_empty() {
            let (effect, params) = match which {
                Some(which) => (effects::PATHFINDER, json!({"Command": *which as f64})),
                None => (effects::OUTLINE_STROKE, json!({})),
            };
            let mut params = json!({"objects": selection, "effect": effect, "params": params});
            on_item(&state::of(cx.resources).lock(), &selection, &mut params);
            let does = Invocation::with_params(COMMAND, params);
            ran(cx, &does);
            cx.invoke_with(COMMAND, does.params);
        }
        return true;
    }
    if !LASTS.contains(&id) {
        return false;
    }
    let (last, selection) = {
        let shared = state::of(cx.resources);
        let mut state = shared.lock();
        (state.last_effect.clone(), state.selection(cx.stage))
    };
    let Some(last) = last.filter(|_| !selection.is_empty()) else {
        return true;
    };
    if id == LAST {
        if let Some(window) = window_of(last.name) {
            cx.invoke(window);
        }
        return true;
    }
    let mut params: Map<String, Json> = last
        .params()
        .map(|(key, v)| (key.to_owned(), json!(v)))
        .collect();
    // (What followed from the size of another object.)
    let relative = params.get("absoluteness").and_then(Json::as_f64) == Some(0.0);
    for (_, key) in sizes(last.name, !relative) {
        params.remove(*key);
    }
    let mut params = json!({"objects": selection, "effect": last.name, "params": params});
    on_item(&state::of(cx.resources).lock(), &selection, &mut params);
    cx.invoke_with(COMMAND, params);
    true
}

/// The button of Free Distort that puts the corners back.
pub const STRAIGHT: &str = "straight";

pub fn press(button: &str, values: &mut Values) {
    if button == STRAIGHT {
        values.retain(|key, _| !key.starts_with("src") && !key.starts_with("dst"));
    }
}

/// A corner of the box of Free Distort: across and down, 0 to 1 in the box.
type Corner = [f64; 2];

/// The names of where corner `i` was and went.
fn names(def: &Def, i: usize) -> [&'static str; 4] {
    // (Eight of where they were, then eight of where they went.)
    [2 * i, 2 * i + 1, 8 + 2 * i, 9 + 2 * i].map(|at| def.params[at].key)
}

/// The four corners of Free Distort in the dialog: two at the top, two at the bottom, each dragged
/// by itself.
pub fn own(ui: &mut Ui, part: &Part, values: &mut Values) -> bool {
    let Some(def) = effects::def(effects::FREE_DISTORT).filter(|_| part.id == "corners") else {
        return false;
    };
    let size = vec2(part.wide.max(120.0), 200.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let response = response.labeled(WidgetType::Other, part.name.get());
    let of = |values: &Values, i: usize| {
        let key = def.params[i].key;
        let own = values.get(key).and_then(Shown::number);
        own.unwrap_or(def.params[i].default)
    };
    let from = [of(values, 0), of(values, 1)];
    let far = [of(values, 6) - from[0], of(values, 7) - from[1]];
    if far.contains(&0.0) {
        return true;
    }
    let corner = |values: &Values, i: usize| -> Corner {
        let at = [of(values, 8 + 2 * i), of(values, 9 + 2 * i)];
        std::array::from_fn(|k| (at[k] - from[k]) / far[k])
    };
    // The box is the middle half of what there is.
    let inner = Rect::from_center_size(rect.center(), rect.size() * 0.5);
    let to = |at: Corner| {
        let by = vec2(at[0] as f32, at[1] as f32) * inner.size();
        (inner.min + by).clamp(rect.min, rect.max)
    };
    let id = response.id.with("held");
    if let Some(pointer) = response.interact_pointer_pos() {
        if response.drag_started() {
            let away = |i: &usize| (to(corner(values, *i)) - pointer).length();
            let nearest = (0..4).min_by(|a, b| away(a).total_cmp(&away(b)));
            let held = nearest.filter(|i| away(i) < 14.0);
            ui.data_mut(|d| d.insert_temp(id, held));
        }
        let held = ui.data(|d| d.get_temp::<Option<usize>>(id)).flatten();
        if let Some(i) = held.filter(|_| response.dragged()) {
            let by = (pointer.clamp(rect.min, rect.max) - inner.min) / inner.size();
            let by = [f64::from(by.x), f64::from(by.y)];
            let [.., h, v] = names(def, i);
            for (key, k) in [(h, 0), (v, 1)] {
                values.insert(key, Shown::Number(from[k] + by[k] * far[k]));
            }
        }
    }
    let visuals = ui.visuals();
    let (line, spot) = (visuals.text_color(), visuals.selection.bg_fill);
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, visuals.extreme_bg_color);
    let faint = Stroke::new(1.0, visuals.weak_text_color());
    p.rect_stroke(inner, 0.0, faint, StrokeKind::Middle);
    let at: [Pos2; 4] = std::array::from_fn(|i| to(corner(values, i)));
    // What it does within: a few lines across and down.
    for k in 0..=4_u8 {
        let part = f32::from(k) / 4.0;
        let ends = [
            [at[0].lerp(at[1], part), at[2].lerp(at[3], part)],
            [at[0].lerp(at[2], part), at[1].lerp(at[3], part)],
        ];
        let strong = Stroke::new(if part % 1.0 == 0.0 { 1.5 } else { 0.5 }, line);
        ends.iter()
            .for_each(|ends| _ = p.line_segment(*ends, strong));
    }
    for spot_at in at {
        p.rect_filled(Rect::from_center_size(spot_at, vec2(8.0, 8.0)), 0.0, spot);
    }
    true
}

/// An effect as the Appearance panel lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub path: PrimPath,
    /// (Illustrator's name where nobody here knows it.)
    pub title: String,
    pub on: bool,
    /// It has a dialog.
    pub opens: bool,
    /// The fill or stroke it is done to; `None`: all of it.
    pub item: Option<String>,
}

pub fn rows(stage: &Stage, object: &PrimPath) -> Vec<Row> {
    let row = |path: PrimPath| {
        let view = stage.prim(&path)?;
        let name = view.value("match_name")?.as_str()?.to_owned();
        let def = effects::def(&name);
        Some(Row {
            title: def.map_or(name, |def| crate::i18n::tr(def.title).to_owned()),
            on: view.value("enabled") != Some(&Value::Bool(false)),
            opens: def.is_some_and(|def| window_of(def.name).is_some()),
            item: effects::item(stage, &path),
            path,
        })
    };
    effects::of(stage, object)
        .into_iter()
        .filter_map(row)
        .collect()
}

pub const ZH: &[(&str, &str)] = &[
    ("Apply Effect", "应用效果"),
    ("Edit Effect", "编辑效果"),
    ("Remove Effects", "移去效果"),
    ("Round Corners", "圆角"),
    ("Pucker & Bloat", "收缩和膨胀"),
    ("Zig Zag", "波纹效果"),
    ("Roughen", "粗糙化"),
    ("Twist", "扭转"),
    ("Warp", "变形"),
    ("Tweak", "扭拧"),
    ("Free Distort", "自由扭曲"),
    ("Scribble", "涂抹"),
    ("Convert to Shape", "转换为形状"),
    ("Drop Shadow", "投影"),
    ("Outer Glow", "外发光"),
    ("Inner Glow", "内发光"),
    ("Feather", "羽化"),
    ("Gaussian Blur", "高斯模糊"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use crate::windows::tables;

    /// Every control and every parameter of these dialogs has its counterpart, and what a dialog
    /// shows of an effect is what it says again.
    #[test]
    fn dialogs_and_effects_say_the_same() {
        let bar = tables().get("ai.menus").unwrap();
        for (line, window, effect) in DIALOGS {
            let table = tables().get(window).unwrap();
            let id = line.strip_prefix("draw.").unwrap();
            let mut opened = None;
            bar.each(&mut |p| opened = opened.or(p.runs.opens.filter(|_| p.id == id)));
            assert_eq!(opened, Some(*window));
            let def = effects::def(effect).unwrap();
            let own = NUMBERS
                .iter()
                .map(|(of, control, key)| (*of, *control, *key));
            let own = own.chain(
                CHOICES
                    .iter()
                    .map(|(of, control, key, _)| (*of, *control, *key)),
            );
            for (_, control, key) in own.filter(|(of, ..)| of == effect) {
                assert!(table.part(control).is_some(), "{window}: {control}");
                assert!(def.params.iter().any(|p| p.key == key), "{effect}: {key}");
            }
            // (Not the defaults: 1 for a switch, else a number of its own.)
            let values = (def.params.iter().enumerate()).map(|(i, p)| match p.key {
                "jntp" | "roundness" | "absoluteness" | "csrc" | "gtyp" | "Shape" => 1.0,
                "DeformValue" | "DeformHoriz" | "DeformVert" => -0.29,
                "opac" | "red" => 0.29,
                _ if p.kind == effects::Kind::Flag => 1.0,
                _ => i as f64 + 3.0,
            });
            let set = Set::new(def, values.collect());
            let mut values = Values::new();
            show(&set, &mut values);
            let json: Map<String, Json> = (values.iter())
                .map(|(id, v)| {
                    let v = match v {
                        Shown::On(on) => json!(on),
                        Shown::Number(n) => json!(n),
                        Shown::Text(t) => json!(t),
                        Shown::Color(c) => json!(c),
                    };
                    ((*id).to_owned(), v)
                })
                .collect();
            let said = params(effect, &json);
            for (key, value) in set.params() {
                // (Of the two ways to say a size the dialog says one.)
                let missing = [
                    "pinPoint",
                    "transformObjects",
                    "transformPatterns",
                    "relAmount",
                    "size",
                ];
                let percent = *effect == effects::TWEAK && ["horz", "vert"].contains(&key);
                if !missing.contains(&key) && !percent {
                    assert_eq!(said[key].as_f64(), Some(value), "{effect}: {key}");
                }
            }
        }
    }

    /// Lines of the menu without a dialog, and lines that share one.
    #[test]
    fn lines_do_their_effect_at_once_or_ask_for_it() {
        for (i, how) in HOW.iter().enumerate().take(11) {
            let line = format!("draw.fx_{how}");
            let own = AT_ONCE.iter().find(|(id, _)| *id == line).unwrap();
            assert_eq!(own.1, Some(i), "{how}");
        }
        assert_eq!(asked_of("draw.fx_soft_mix"), Some(("operation", HOW[11])));
        assert_eq!(asked_of("draw.fx_ellipse"), Some(("shape", "ellipse")));
        assert_eq!(asked_of("draw.warp_flag"), Some(("style", "flag")));
        assert!(works("draw.fx_rounded") && !works("draw.fx_trap"));

        let mut desk = Desk::new(vec![rectangle([0.0, 0.0, 10.0, 10.0], &[])]);
        let objects = desk.objects.clone();
        desk.state.lock().select(objects.clone());
        desk.go(|cx| act("draw.fx_divide", cx));
        desk.go(|cx| act(AGAIN, cx));
        let all = effects::sets(&desk.stage, &objects[0]);
        assert_eq!(all.len(), 2);
        assert!(
            all.iter()
                .all(|s| s.name == effects::PATHFINDER && s.values[0] == 5.0)
        );
        // The dialog of a shape opens with the line's.
        desk.state.lock().asked_effect = asked_of("draw.fx_ellipse");
        let mut shown = Values::new();
        let window = tables().get("ai.fx.shape").unwrap();
        desk.go(|cx| opens(cx, window, &mut shown));
        assert_eq!(shown.get("shape").and_then(Shown::text), Some("ellipse"));
    }

    #[test]
    fn a_way_to_scribble_is_all_its_numbers() {
        let mut values = Values::new();
        values.insert("settings", Shown::Text("snarl".into()));
        changed(SCRIBBLE, "settings", &mut values);
        assert_eq!(values.get("curviness"), Some(&Shown::Number(90.0)));
        values.insert("spacing", Shown::Number(7.0));
        changed(SCRIBBLE, "spacing", &mut values);
        assert_eq!(values.get("settings").and_then(Shown::text), Some("custom"));
        let def = effects::def(effects::SCRIBBLE).unwrap();
        let set = Set::new(def, def.params.iter().map(|p| p.default).collect());
        show(&set, &mut values);
        assert_eq!(
            values.get("settings").and_then(Shown::text),
            Some("default")
        );
    }

    #[test]
    fn the_last_effect_is_done_again() {
        let mut desk = Desk::new(vec![
            rectangle([0.0, 0.0, 10.0, 10.0], &[]),
            rectangle([20.0, 0.0, 10.0, 10.0], &[]),
        ]);
        let objects = desk.objects.clone();
        desk.state.lock().select(objects[..1].to_vec());
        assert!(desk.go(|cx| act(AGAIN, cx)));
        assert!(rows(&desk.stage, &objects[0]).is_empty());
        let values = json!({"radius": 3.0});
        let values = values.as_object().unwrap();
        desk.go(|cx| {
            let does = runs(cx, "ai.fx.round_corners", values, &objects[..1]).unwrap();
            ran(cx, &does);
            cx.invoke_with(&does.id, does.params);
        });
        desk.state.lock().select(objects[1..].to_vec());
        desk.go(|cx| act(AGAIN, cx));
        let all = [0, 1].map(|i| effects::sets(&desk.stage, &objects[i]));
        assert_eq!(all[0], all[1]);
        assert_eq!(all[0][0].values, [3.0]);
        // One that is there gets other numbers.
        let own = rows(&desk.stage, &objects[1]);
        assert!(own[0].on && own[0].opens);
        // (As a double click on it does, but for the window.)
        desk.state.lock().edited = Some((own[0].path.clone(), false));
        let mut shown = Values::new();
        let window = tables().get("ai.fx.round_corners").unwrap();
        desk.go(|cx| opens(cx, window, &mut shown));
        assert_eq!(shown.get("radius"), Some(&Shown::Number(3.0)));
        let values = json!({"radius": 5.0});
        desk.go(|cx| {
            let does = runs(cx, window.id, values.as_object().unwrap(), &objects[1..]).unwrap();
            assert_eq!(does.id, "art.set_effect");
            ran(cx, &does);
            cx.invoke_with(&does.id, does.params);
        });
        assert_eq!(effects::sets(&desk.stage, &objects[1])[0].values, [5.0]);
        assert_eq!(rows(&desk.stage, &objects[1]).len(), 1);
    }
}
