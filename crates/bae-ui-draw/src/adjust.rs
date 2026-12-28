//! The dialogs of Edit ▸ Edit Colors that change every color of what is selected: Adjust Color
//! Balance and Saturate.
// Covers in part: `ai:menu/Adjust3`: colors of the document's kind only, no Global and no Convert; not compared with Illustrator yet
// Covers in part: `ai:menu/Saturate3`: by how light a color is, not compared with Illustrator yet

use bae_draw::query;
use bae_draw::tones::{self, Tone, Tones};
use bae_model::PrimPath;
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::table::{Value as Shown, Values, Window};
use serde_json::{Map, Value as Json, json};

use crate::paint::PRINT;
use crate::state;

const BALANCE: &str = "ai.color_balance";
const SATURATE: &str = "ai.saturate";

/// What is selected, and its colors before anything was shown.
#[derive(Clone, Debug, Default)]
pub struct Before(Vec<PrimPath>, Tones);

pub fn has_choice(window: &str, control: &str, choice: &str) -> bool {
    (window, control) != (BALANCE, "mode") || ["cmyk", "rgb"].contains(&choice)
}

fn is_cmyk(cx: &PanelContext<'_>) -> bool {
    let shared = state::of(cx.resources);
    let drawing = shared.lock().drawing(cx.stage);
    let info = drawing.and_then(|d| query::drawing_info(cx.stage, &d));
    info.is_some_and(|info| info.cmyk)
}

pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id == BALANCE {
        let mode = if is_cmyk(cx) { "cmyk" } else { "rgb" };
        values.insert("mode", Shown::Text(mode.to_owned()));
        for id in ["one", "two", "three", "four"] {
            values.insert(id, Shown::Number(0.0));
        }
    }
}

fn shifted(v: f64, by: f64) -> f64 {
    (v + by).clamp(0.0, 1.0)
}

/// `by`: red, green and blue, or cyan, magenta, yellow and black, -1 to 1.
fn balanced(tone: &Tone, by: [f64; 4], cmyk: bool) -> Tone {
    if cmyk {
        let was = tone.ink.unwrap_or_else(|| (PRINT.inks)(tone.color));
        let ink = std::array::from_fn(|i| shifted(was[i], by[i]));
        return Tone {
            color: (PRINT.rgb)(ink),
            ink: Some(ink),
        };
    }
    Tone {
        color: std::array::from_fn(|i| shifted(tone.color[i], by[i])),
        ink: None,
    }
}

/// Farther from the gray that is as light, or nearer to it: at -1 it is that.
fn saturated(tone: &Tone, much: f64, cmyk: bool) -> Tone {
    let [r, g, b] = tone.color;
    let gray = 0.3 * r + 0.59 * g + 0.11 * b;
    let color = tone
        .color
        .map(|v| (gray + (v - gray) * (1.0 + much)).clamp(0.0, 1.0));
    match cmyk {
        true => {
            let ink = (PRINT.inks)(color);
            Tone {
                color: (PRINT.rgb)(ink),
                ink: Some(ink),
            }
        }
        false => Tone { color, ink: None },
    }
}

/// `None`: OK was of another dialog, or nothing is selected.
pub fn runs(
    cx: &PanelContext<'_>,
    window: &str,
    values: &Map<String, Json>,
    selection: &[PrimPath],
) -> Option<Invocation> {
    if ![BALANCE, SATURATE].contains(&window) || selection.is_empty() {
        return None;
    }
    let part = |id: &str| values.get(id).and_then(Json::as_f64).unwrap_or(0.0) / 100.0;
    let on = |id: &str| values.get(id) != Some(&Json::Bool(false));
    let cmyk = is_cmyk(cx);
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    // (What is shown has other colors already.)
    if !cx.stage.has_preview() || state.colors_before.0 != selection {
        state.colors_before = Before(selection.to_vec(), tones::of(cx.stage, selection));
    }
    let by = ["one", "two", "three", "four"].map(part);
    let to = |tone: &Tone| match window {
        BALANCE => balanced(tone, by, cmyk),
        _ => saturated(tone, part("intensity"), cmyk),
    };
    let found = &state.colors_before.1;
    let colors: Vec<_> = found.colors.iter().map(|tone| (tone, to(tone))).collect();
    let params = json!({
        "objects": selection,
        "colors": colors,
        "fill": on("fill"),
        "stroke": on("stroke"),
    });
    Some(Invocation::with_params("art.edit_colors", params))
}

#[cfg(test)]
mod tests {
    use bae_model::Value;

    use super::*;
    use crate::testing::{Desk, rectangle};

    #[test]
    fn every_color_is_moved_and_only_where_it_is_wanted() {
        let red = Value::Color([0.5, 0.25, 0.0, 1.0]);
        let color = || Value::Enum("color".into());
        let set = [
            ("fill:kind", color()),
            ("fill:color", red.clone()),
            ("stroke:kind", color()),
            ("stroke:color", red.clone()),
        ];
        let mut desk = Desk::new(vec![rectangle([0.0, 0.0, 10.0, 10.0], &set)]);
        let art = desk.objects.clone();
        let mut values = Map::new();
        values.insert("one".into(), 25.into());
        values.insert("three".into(), (-10).into());
        values.insert("stroke".into(), false.into());
        desk.go(|cx| {
            let does = runs(cx, BALANCE, &values, &art).unwrap();
            cx.invoke_with(&does.id, does.params);
        });
        let of = |desk: &Desk, attr: &str| {
            let view = desk.stage.prim(&art[0]).unwrap();
            view.value(attr).cloned()
        };
        let now = Value::Color([0.75, 0.25, 0.0, 1.0]);
        assert_eq!(of(&desk, "fill:color"), Some(now));
        assert_eq!(of(&desk, "stroke:color"), Some(red));
        // Without any of its color it is as light as it was.
        let gray = saturated(
            &Tone::of(of(&desk, "fill:color").as_ref(), None),
            -1.0,
            false,
        );
        assert!(
            gray.color.iter().all(|v| (v - 0.3725).abs() < 1e-9),
            "{gray:?}"
        );
    }
}
