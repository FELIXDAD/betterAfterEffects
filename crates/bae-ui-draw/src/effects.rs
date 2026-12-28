//! The Effect menu: which of its lines work, what their dialogs are to `art.add_effect`, and an
//! effect that is there opened again.
// Covers in part: `ai:effect/Live Adobe Round Corners`, `ai:menu/Live Adobe Round Corners`, `ai:effect/Live Pucker & Bloat`, `ai:menu/Live Pucker & Bloat`: not compared in a window yet
// Covers in part: `ai:effect/Live Zig Zag`, `ai:menu/Live Zig Zag`, `ai:effect/Live Offset Path`, `ai:menu/Live Offset Path`: not compared in a window yet
// Covers in part: `ai:effect/Live Roughen`, `ai:menu/Live Roughen`: other random numbers
// Covers in part: `ai:effect/Live Twist`, `ai:menu/Live Twist`: not compared in a window yet
// Covers in part: `ai:effect/Live Transform`, `ai:menu/Live Transform`: about the middle only, patterns go along, no random
// Covers in part: `ai:effect/Live Adobe Drop Shadow`, `ai:menu/Live Adobe Drop Shadow`: not compared in a window yet
// Covers in part: `ai:effect/Live Outer Glow`, `ai:menu/Live Outer Glow`, `ai:effect/Live Feather`, `ai:menu/Live Feather`: not compared in a window yet
// Covers in part: `ai:effect/Live Inner Glow`, `ai:menu/Live Inner Glow`: not compared in a window yet
// Covers in part: `ai:effect/Live Adobe PSL Gaussian Blur`, `ai:menu/Live Adobe PSL Gaussian Blur`: its dialog has no picture
// Covers in part: `ai:effect/Live Deform Arc`, `ai:menu/Live Deform Arc`, `ai:effect/Live Deform Arc Lower`, `ai:menu/Live Deform Arc Lower`, `ai:effect/Live Deform Arc Upper`, `ai:menu/Live Deform Arc Upper`: a bend with a distortion is a little off, not compared in a window yet
// Covers in part: `ai:effect/Live Deform Arch`, `ai:menu/Live Deform Arch`, `ai:effect/Live Deform Bulge`, `ai:menu/Live Deform Bulge`, `ai:effect/Live Deform Shell Lower`, `ai:menu/Live Deform Shell Lower`: a bend with a distortion is a little off, not compared in a window yet
// Covers in part: `ai:effect/Live Deform Shell Upper`, `ai:menu/Live Deform Shell Upper`, `ai:effect/Live Deform Flag`, `ai:menu/Live Deform Flag`, `ai:effect/Live Deform Wave`, `ai:menu/Live Deform Wave`: a bend with a distortion is a little off, not compared in a window yet
// Covers in part: `ai:effect/Live Deform Fish`, `ai:menu/Live Deform Fish`, `ai:effect/Live Deform Rise`, `ai:menu/Live Deform Rise`, `ai:effect/Live Deform Fisheye`, `ai:menu/Live Deform Fisheye`: a bend with a distortion is a little off, not compared in a window yet
// Covers in part: `ai:effect/Live Deform Inflate`, `ai:menu/Live Deform Inflate`, `ai:effect/Live Deform Squeeze`, `ai:menu/Live Deform Squeeze`, `ai:effect/Live Deform Twist`, `ai:menu/Live Deform Twist`: a bend with a distortion is a little off, not compared in a window yet
use bae_draw::effects::{self, Set};
use bae_model::{PrimPath, Stage, Value};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::table::{Value as Shown, Values, Window};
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

/// The style a line of the menu is.
pub fn warp_of(line: &str) -> Option<&'static str> {
    let style = line.strip_prefix("draw.warp_")?;
    WARPS.iter().find(|known| **known == style).copied()
}

/// The two lines above the others: the last one with its numbers, and its dialog.
pub const AGAIN: &str = "draw.effect_again";
pub const LAST: &str = "draw.effect_last";
pub const ACTIONS: &[&str] = &[AGAIN, LAST];

/// Whether a line of the menu does something.
pub fn works(line: &str) -> bool {
    DIALOGS.iter().any(|(id, ..)| *id == line) || warp_of(line).is_some()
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
        _ => &[],
    };
    missing.contains(&control)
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
    (effects::WARP, "axis", "Rotate", &["horizontal", "vertical"]),
    (effects::SHADOW, "blend", "blnd", BLENDS),
    (effects::SHADOW, "paint", "csrc", &["color", "darkness"]),
    (effects::INNER_GLOW, "from", "gtyp", &["center", "edge"]),
    (effects::OUTER_GLOW, "blend", "blnd", BLENDS),
    (effects::INNER_GLOW, "blend", "blnd", BLENDS),
];

/// What the size of these is: percent of the object, or points.
fn size_key(effect: &str, relative: bool) -> Option<&'static str> {
    Some(match (effect, relative) {
        (effects::ZIG_ZAG, true) => "relAmount",
        (effects::ZIG_ZAG, false) => "amount",
        (effects::ROUGHEN, true) => "size",
        (effects::ROUGHEN, false) => "asiz",
        _ => return None,
    })
}

/// How much of what the dialog says one is.
fn times(key: &str) -> f64 {
    match key {
        // (Down is above 0 there.)
        "moveV_Pts" => -1.0,
        // Percent.
        "DeformValue" | "DeformHoriz" | "DeformVert" | "opac" => 0.01,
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
    if let Some((key, size)) = size_key(effect, relative).zip(values.get("size")) {
        // (The other one follows from it, for each object.)
        out.insert(key.to_owned(), size.clone());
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
    if let Some((_, size)) = size_key(set.name, relative).and_then(of) {
        values.insert("size", Shown::Number(near(size)));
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
    if let Some(style) = state.warp.take().filter(|_| effect == effects::WARP) {
        values.insert("style", Shown::Text(style.to_owned()));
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
    let params = json!({"objects": objects, "effect": effect, "params": params});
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

/// `false`: it is none of [`ACTIONS`].
pub fn act(id: &str, cx: &mut PanelContext<'_>) -> bool {
    if !ACTIONS.contains(&id) {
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
    if let Some(key) = size_key(last.name, !relative) {
        params.remove(key);
    }
    let params = json!({"objects": selection, "effect": last.name, "params": params});
    cx.invoke_with(COMMAND, params);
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
                "jntp" | "roundness" | "absoluteness" | "csrc" | "gtyp" => 1.0,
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
                if !missing.contains(&key) {
                    assert_eq!(said[key].as_f64(), Some(value), "{effect}: {key}");
                }
            }
        }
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
