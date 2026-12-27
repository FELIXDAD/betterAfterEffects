//! What the dialogs do that have a command behind them: a document, its canvas, a fill, a layer, a
//! group, a selection that is kept. The table says what is in them, this what OK means.

use bae_photo::query::{self, ColorMode, PhotoInfo};
use bae_ui::i18n::tr;
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Invocation, PanelContext};
use bae_ui_panels::table::{Part, Value, Values, Window};
use egui::{Rect, Sense, Stroke, StrokeKind, Ui, WidgetType, vec2};
use serde_json::{Map, Value as Json, json};

use crate::state::{self, PhotoState};

const DOCUMENT: &str = "ps.new_document";
const CANVAS: &str = "ps.canvas_size";
const FILL: &str = "ps.fill";
const LAYER: &str = "ps.new_layer";
const GROUP: &str = "ps.new_group";
const SAVE: &str = "ps.save_selection";

/// The dialogs whose OK is done here, by what the table says they run.
pub const COMMANDS: &[&str] = &[
    "photo.new_document",
    "photo.canvas_size",
    "photo.fill",
    "photo.new_layer",
    "photo.new_group",
    "photo.save_selection",
];

/// Colors in the panel, by their numbers.
const LABELS: [&str; 8] = [
    "none", "red", "orange", "yellow", "green", "blue", "violet", "gray",
];

/// Controls that nobody does anything with yet.
pub fn is_missing(window: &str, control: &str) -> bool {
    let missing: &[&str] = match window {
        DOCUMENT => &[
            "search",
            "recent",
            "saved",
            "photo",
            "print",
            "art",
            "web",
            "mobile",
            "film",
            "save_preset",
            "artboards",
        ],
        FILL => &["adapt", "pattern", "script"],
        LAYER => &["fill_neutral", "neutral"],
        SAVE => &["document", "channel", "way"],
        _ => &[],
    };
    missing.contains(&control)
}

/// Choices that nobody does anything with yet.
pub fn is_choice_missing(window: &str, control: &str, choice: &str) -> bool {
    let missing: &[&str] = match (window, control) {
        // (One bit a pixel: there are no layers in it.)
        (DOCUMENT, "mode") => &["bitmap"],
        (FILL, "contents") => &["color", "content_aware", "pattern", "history"],
        (FILL, "mode") => &["dissolve", "behind"],
        _ => &[],
    };
    missing.contains(&choice)
}

fn text(values: &Values, id: &str) -> String {
    let text = values.get(id).and_then(Value::text);
    text.unwrap_or_default().to_owned()
}

fn front(cx: &PanelContext<'_>, state: &mut PhotoState) -> Option<PhotoInfo> {
    let photo = state.photo(cx.stage)?;
    query::photo_info(cx.stage, &photo)
}

/// `values`: what it had last, or the table's.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    let state = state::of(cx.resources);
    let info = front(cx, &mut state.lock());
    let mut say = |id: &'static str, text: String| _ = values.insert(id, Value::Text(text));
    match (window.id, info) {
        (DOCUMENT, _) => {
            let name = crate::names::new_photo(cx.stage);
            say("name", name["name"].as_str().unwrap_or_default().to_owned());
        }
        (CANVAS, Some(info)) => {
            let [wide, high] = info.size;
            say("width_now", format!("{} {wide} px", tr("Width:")));
            say("height_now", format!("{} {high} px", tr("Height:")));
            say("width_unit", "px".to_owned());
            say("height_unit", "px".to_owned());
            values.insert("width", Value::Number(wide.into()));
            values.insert("height", Value::Number(high.into()));
            values.insert("relative", Value::On(false));
            values.insert("anchor", Value::Number(4.0));
        }
        (LAYER, Some(info)) => say("name", crate::names::new_layer(cx.stage, &info.path)),
        (GROUP, Some(info)) => say("name", crate::names::new_group(cx.stage, &info.path)),
        (SAVE, Some(_)) => say("name", String::new()),
        _ => {}
    }
}

/// `control` got another value: what goes with it.
pub fn changed(cx: &PanelContext<'_>, window: &Window, control: &Part, values: &mut Values) {
    if window.id == DOCUMENT && control.id == "orientation" {
        let size = ["width", "height"].map(|id| values.get(id).and_then(Value::number));
        if let [Some(wide), Some(high)] = size {
            let turn = (text(values, "orientation") == "portrait") == (wide > high) && wide != high;
            if turn {
                values.insert("width", Value::Number(high));
                values.insert("height", Value::Number(wide));
            }
        }
    }
    if window.id == CANVAS && control.id == "relative" {
        // (As much more as was more, or as large as that makes it.)
        let state = state::of(cx.resources);
        let info = front(cx, &mut state.lock());
        let Some(info) = info else { return };
        let on = values.get("relative") == Some(&Value::On(true));
        for (id, unit, now) in [
            ("width", "width_unit", info.size[0]),
            ("height", "height_unit", info.size[1]),
        ] {
            let unit = text(values, unit);
            let is = pixels(values.get(id), &unit, info.resolution, now);
            let to = if on {
                is - f64::from(now)
            } else {
                is + f64::from(now)
            };
            values.insert(id, Value::Number(written(to, &unit, info.resolution, now)));
        }
    }
}

/// So many pixels `unit` has.
fn pixels_of(unit: &str, resolution: f64, whole: u32) -> f64 {
    match unit {
        "percent" => f64::from(whole) / 100.0,
        "in" => resolution,
        "cm" => resolution / 2.54,
        "mm" => resolution / 25.4,
        "pt" => resolution / 72.0,
        "pc" => resolution / 6.0,
        _ => 1.0,
    }
}

fn pixels(value: Option<&Value>, unit: &str, resolution: f64, whole: u32) -> f64 {
    let value = value.and_then(Value::number).unwrap_or(0.0);
    value * pixels_of(unit, resolution, whole)
}

fn written(pixels: f64, unit: &str, resolution: f64, whole: u32) -> f64 {
    let v = pixels / pixels_of(unit, resolution, whole);
    (v * 1000.0).round() / 1000.0
}

/// What OK runs. `None`: there is nothing to do it to.
pub fn runs(cx: &PanelContext<'_>, window: &str, values: &Map<String, Json>) -> Option<Invocation> {
    let state = state::of(cx.resources);
    let mut state = state.lock();
    if window == DOCUMENT {
        let colors = [state.foreground, state.background];
        let new = document(values, colors)?;
        return Some(Invocation::with_params("photo.create", new));
    }
    let info = front(cx, &mut state)?;
    let get = |id: &str| values.get(id).cloned().unwrap_or(Json::Null);
    let word = |id: &str| values.get(id).and_then(Json::as_str).unwrap_or_default();
    let chosen = state.chosen(&info.path).map(|c| c.parts());
    Some(match window {
        CANVAS => {
            let colors = [state.foreground, state.background];
            Invocation::with_params("photo.set_canvas", canvas(values, &info, colors))
        }
        FILL => {
            let to = state.active(cx.stage)?;
            let color = match word("contents") {
                "background" => state.background,
                "black" => [0.0; 3],
                "white" => [1.0; 3],
                "gray" => [0.5; 3],
                "" | "foreground" => state.foreground,
                _ => return None,
            };
            let mode = word("mode");
            let fill = json!({
                "to": to,
                "color": bae_photo::paint::ink(info.mode, color),
                "selection": chosen,
                "opacity": get("opacity"),
                "blend_mode": (!mode.is_empty()).then_some(mode),
                "keep_transparency": get("keep").as_bool().unwrap_or(false),
            });
            match mode {
                "clear" => {
                    let clear = json!({"layers": [to], "selection": chosen});
                    Invocation::with_params("photo.clear", clear)
                }
                "behind" | "dissolve" => return None,
                _ => Invocation::with_params("photo.fill", fill),
            }
        }
        LAYER | GROUP => {
            let active = state.active(cx.stage);
            let within = active.as_ref().and_then(|l| l.parent());
            let within = within.filter(|p| query::layer(cx.stage, p).is_some());
            let label = LABELS.iter().position(|l| *l == word("color")).unwrap_or(0);
            let mode = word("mode");
            let mut new = json!({
                "within": within.unwrap_or(info.path),
                "above": active,
                "name": word("name"),
                "opacity": get("opacity"),
                "blend_mode": (!mode.is_empty()).then_some(mode),
            });
            if label > 0 {
                new["label"] = label.into();
            }
            match window {
                GROUP => new["kind"] = "group".into(),
                _ => new["clipped"] = get("clip").as_bool().unwrap_or(false).into(),
            }
            Invocation::with_params("photo.create_layer", new)
        }
        SAVE => {
            let save = json!({"photo": info.path, "selection": chosen?, "name": word("name")});
            Invocation::with_params("photo.save_selection", save)
        }
        _ => return None,
    })
}

/// `photo.create`'s parameters. `colors`: the foreground and the background.
fn document(values: &Map<String, Json>, colors: [[f64; 3]; 2]) -> Option<Json> {
    let word = |id: &str| values.get(id).and_then(Json::as_str).unwrap_or_default();
    let number = |id: &str| values.get(id).and_then(Json::as_f64);
    let mut resolution = number("resolution").unwrap_or(72.0);
    if word("resolution_unit") == "ppcm" {
        resolution *= 2.54;
    }
    let side = |id: &str| {
        let v = number(id)? * pixels_of(word("unit"), resolution, 0);
        (v >= 0.5 && v.is_finite()).then(|| v.round() as u32)
    };
    let mode = match word("mode") {
        "" => "rgb",
        "bitmap" => return None,
        mode => mode,
    };
    let kind = ColorMode::parse(mode)?;
    let custom = values.get("background_color").and_then(Json::as_array);
    let custom = custom.and_then(|c| {
        let all: Vec<f64> = c.iter().take(3).filter_map(Json::as_f64).collect();
        <[f64; 3]>::try_from(all).ok()
    });
    let ink = |color: [f64; 3]| json!({"color": bae_photo::paint::ink(kind, color)});
    let background = match word("background") {
        "black" => json!("black"),
        "transparent" => json!("transparent"),
        "background" => ink(colors[1]),
        "custom" => ink(custom.unwrap_or([1.0; 3])),
        _ => json!("white"),
    };
    let depth = word("depth").parse::<u8>().unwrap_or(8);
    let profile = word("profile");
    Some(json!({
        "name": word("name"),
        "size": [side("width")?, side("height")?],
        "resolution": resolution,
        "color_mode": mode,
        "depth": depth,
        "background": background,
        "profile": (!matches!(profile, "" | "none")).then_some(profile),
    }))
}

/// `photo.set_canvas`'s parameters.
fn canvas(values: &Map<String, Json>, info: &PhotoInfo, colors: [[f64; 3]; 2]) -> Json {
    let word = |id: &str| values.get(id).and_then(Json::as_str).unwrap_or_default();
    let number = |id: &str| values.get(id).and_then(Json::as_f64).unwrap_or(0.0);
    let relative = values.get("relative").and_then(Json::as_bool) == Some(true);
    let side = |i: usize, id: &str, unit: &str| {
        let by = pixels_of(word(unit), info.resolution, info.size[i]);
        let v = number(id) * by
            + if relative {
                f64::from(info.size[i])
            } else {
                0.0
            };
        v.round().clamp(1.0, f64::from(query::MAX_SIDE)) as u32
    };
    let size = [
        side(0, "width", "width_unit"),
        side(1, "height", "height_unit"),
    ];
    // Which of nine places of what is there stays at that place: from the top left, by rows.
    let anchor = values
        .get("anchor")
        .and_then(Json::as_u64)
        .unwrap_or(4)
        .min(8) as i64;
    let corner = |i: usize, at: i64| {
        let less = i64::from(info.size[i]) - i64::from(size[i]);
        (less * at).div_euclid(2) as i32
    };
    let color = match word("extension") {
        "foreground" => colors[0],
        "white" => [1.0; 3],
        "black" => [0.0; 3],
        "gray" => [0.5; 3],
        _ => colors[1],
    };
    json!({
        "photo": info.path,
        "size": size,
        "corner": [corner(0, anchor % 3), corner(1, anchor / 3)],
        "color": bae_photo::paint::ink(info.mode, color),
    })
}

/// The nine places a canvas can stay at. `false`: `control` is another one.
pub fn own(ui: &mut Ui, control: &Part, values: &mut Values) -> bool {
    if control.id != "anchor" {
        return false;
    }
    let now = values.get("anchor").and_then(Value::number).unwrap_or(4.0) as usize;
    // (PS-CANVASSIZE-001: 70 a side.)
    let (whole, _) = ui.allocate_exact_size(vec2(70.0, 70.0), Sense::hover());
    let side = whole.width() / 3.0;
    for (n, place) in PLACES.into_iter().enumerate() {
        let corner = whole.min + vec2((n % 3) as f32, (n / 3) as f32) * side;
        let at = Rect::from_min_size(corner, vec2(side, side));
        let button = ui.interact(at, ui.id().with(n), Sense::click());
        let button = button.labeled(WidgetType::RadioButton, tr(place));
        let fill = if button.hovered() {
            color::HOVER
        } else {
            color::FIELD
        };
        let edge = Stroke::new(1.0, color::FIELD_BORDER);
        ui.painter().rect(at, 0.0, fill, edge, StrokeKind::Inside);
        if n == now {
            ui.painter().circle_filled(at.center(), 4.0, color::TEXT);
        }
        // From there the others go outward.
        let way = [n % 3, n / 3].map(|v| v as f32);
        let from = [now % 3, now / 3].map(|v| v as f32);
        let by = vec2(way[0] - from[0], way[1] - from[1]);
        if n != now && by.x.abs() <= 1.0 && by.y.abs() <= 1.0 {
            let along = by.normalized() * 5.0;
            let line = Stroke::new(1.2, color::ICON_DIM);
            ui.painter().arrow(at.center() - along, along * 2.0, line);
        }
        if button.on_hover_text(tr(place)).clicked() {
            values.insert("anchor", Value::Number(n as f64));
        }
    }
    true
}

const PLACES: [&str; 9] = [
    "Top left",
    "Top",
    "Top right",
    "Left",
    "Middle",
    "Right",
    "Bottom left",
    "Bottom",
    "Bottom right",
];

pub const ZH: &[(&str, &str)] = &[
    ("Width:", "宽度："),
    ("Height:", "高度："),
    ("Top left", "左上"),
    ("Top", "上"),
    ("Top right", "右上"),
    ("Left", "左"),
    ("Middle", "中间"),
    ("Right", "右"),
    ("Bottom left", "左下"),
    ("Bottom", "下"),
    ("Bottom right", "右下"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::PrimPath;

    fn values(of: Json) -> Map<String, Json> {
        of.as_object().unwrap().clone()
    }

    #[test]
    fn a_new_document_is_as_large_as_its_paper() {
        let a4 = values(
            json!({"name": "a", "width": 21, "height": 29.7, "unit": "cm",
            "resolution": 300, "resolution_unit": "ppi", "mode": "cmyk", "depth": "8",
            "background": "white", "profile": "none"}),
        );
        let new = document(&a4, [[0.0; 3]; 2]).unwrap();
        assert_eq!(new["size"], json!([2480, 3508]));
        assert_eq!(
            (&new["color_mode"], &new["profile"]),
            (&json!("cmyk"), &Json::Null)
        );
        let screen = values(
            json!({"width": 1920, "height": 1080, "unit": "px", "resolution": 100,
            "resolution_unit": "ppcm", "background": "background"}),
        );
        let new = document(&screen, [[0.0; 3], [1.0, 0.5, 0.0]]).unwrap();
        assert_eq!(new["size"], json!([1920, 1080]));
        assert_eq!(
            (&new["resolution"], &new["depth"]),
            (&json!(254.0), &json!(8))
        );
        assert_eq!(new["background"], json!({"color": [1.0, 0.5, 0.0]}));
        let nothing = values(json!({"width": 0.1, "height": 5, "unit": "px"}));
        assert!(document(&nothing, [[0.0; 3]; 2]).is_none());
    }

    #[test]
    fn a_canvas_grows_away_from_what_stays() {
        let info = PhotoInfo {
            path: PrimPath::new("/photos/a").unwrap(),
            name: "a".into(),
            size: [1000, 500],
            origin: [0; 2],
            resolution: 72.0,
            mode: ColorMode::Rgb,
            depth: 8,
        };
        let of = |more: Json| {
            let mut all = values(json!({"width": 1200, "height": 500, "width_unit": "px",
                "height_unit": "px", "extension": "black"}));
            all.extend(values(more));
            canvas(&all, &info, [[0.0; 3]; 2])
        };
        assert_eq!(of(json!({"anchor": 4}))["corner"], json!([-100, 0]));
        assert_eq!(of(json!({"anchor": 0}))["corner"], json!([0, 0]));
        assert_eq!(of(json!({"anchor": 5}))["corner"], json!([-200, 0]));
        assert_eq!(of(json!({}))["color"], json!([0.0, 0.0, 0.0]));
        let more =
            of(json!({"width": 10, "height": -20, "width_unit": "percent", "relative": true}));
        assert_eq!(more["size"], json!([1100, 480]));
    }
}
