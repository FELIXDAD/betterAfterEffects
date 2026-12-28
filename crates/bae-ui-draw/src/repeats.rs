//! Object ▸ Repeat and its options.
// Covers in part: `ai:menu/Make Radial Repeat`, `ai:menu/Make Grid Repeat`, `ai:menu/Make Symmetry Repeat`, `ai:menu/Release Repeat Art`, `ai:menu/Repeat Art Options`: how large a new one is, and what is on top, is not compared with Illustrator yet; no handles for how many and for the gaps; saved in .ai files as a group of its pieces

use bae_draw::commands::new_name;
use bae_draw::repeat::{Cells, Flip, Repeat};
use bae_draw::{letters, query, scene};
use bae_model::{PrimPath, Stage};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::table::{Value as Shown, Values, Window};
use serde_json::{Map, Value as Json, json};

use crate::i18n::tr;
use crate::state::{self, DrawState};

pub const OPTIONS: &str = "ai.repeat_options";
const SET: &str = "repeat.set";
const MAKE: &str = "repeat.make";

pub const ZH: &[(&str, &str)] = &[("Select a repeat first", "请先选中一个重复")];

fn of(stage: &Stage, art: &PrimPath) -> Option<Repeat> {
    Repeat::of(&stage.prim(art)?)
}

fn repeats(stage: &Stage, objects: &[PrimPath]) -> Vec<PrimPath> {
    let all = objects.iter().filter(|o| of(stage, o).is_some());
    all.cloned().collect()
}

/// A line of the menu was chosen.
pub fn act(
    id: &str,
    stage: &Stage,
    state: &mut DrawState,
    selection: &[PrimPath],
    run: &mut dyn FnMut(&str, Json),
) {
    let kind = match id {
        "draw.repeat_radial" => "radial",
        "draw.repeat_grid" => "grid",
        "draw.repeat_mirror" => "mirror",
        _ => {
            let all = repeats(stage, selection);
            if all.is_empty() {
                let text = tr("Select a repeat first");
                return run(bae_ui::action::ids::NOTICE, json!({"text": text}));
            }
            let inside = all.iter().flat_map(|r| query::artwork(stage, r));
            let names = inside.map(|o| o.name().to_owned()).collect();
            state.select_after(stage, names);
            return run("repeat.release", json!({"objects": all}));
        }
    };
    let mut params = params(kind, &|id| state.tool_options.get(OPTIONS, id));
    let name = new_name("repeat");
    params["objects"] = json!(selection);
    params["prim"] = json!(name);
    state.select_after(stage, vec![name]);
    run(MAKE, params);
}

/// It shows what the repeat that is selected has.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id != OPTIONS {
        return;
    }
    let selection = state::of(cx.resources).lock().selection(cx.stage);
    let found = selection.iter().find_map(|o| Some((o, of(cx.stage, o)?)));
    let mut say = |id: &'static str, value: Shown| {
        values.insert(id, value);
    };
    let word = |word: &str| Shown::Text(word.to_owned());
    let flip = |flip: Flip| {
        word(match flip {
            Flip::None => "none",
            Flip::Across => "horizontal",
            Flip::Down => "vertical",
        })
    };
    match found {
        Some((
            art,
            Repeat::Radial {
                count,
                middle,
                reverse,
            },
        )) => {
            say("kind", word("radial"));
            say("instances", Shown::Number(count as f64));
            say("reverse_overlap", Shown::On(reverse));
            if let Some(inside) = inside(cx.stage, art) {
                say("radius", Shown::Number((middle - inside.center()).hypot()));
            }
        }
        Some((
            _,
            Repeat::Grid {
                spacing,
                cells,
                flips,
                ..
            },
        )) => {
            say("kind", word("grid"));
            say("horizontal", Shown::Number(spacing[0]));
            say("vertical", Shown::Number(spacing[1]));
            say(
                "type",
                word(match cells {
                    Cells::Even => "grid",
                    Cells::Rows => "brick_row",
                    Cells::Columns => "brick_column",
                }),
            );
            say("flip_row", flip(flips[0]));
            say("flip_column", flip(flips[1]));
        }
        Some((_, Repeat::Mirror { angle, .. })) => {
            say("kind", word("mirror"));
            say("axis", Shown::Number(angle));
        }
        None => {}
    }
}

/// The box around what is in `art`, in its coordinates.
pub fn inside(stage: &Stage, art: &PrimPath) -> Option<bae_vector::kurbo::Rect> {
    let drawing = query::drawing_of(stage, art)?;
    scene::Painter::new(stage, &drawing, &letters::Installed).inside(art)
}

/// What the commands take of the values of the dialog, for a repeat of `kind`. A radius of 0 is one
/// nobody typed.
fn params(kind: &str, of: &dyn Fn(&str) -> Option<Json>) -> Json {
    let own: &[&str] = match kind {
        "radial" => &["instances", "radius", "reverse_overlap"],
        "grid" => &["horizontal", "vertical", "type", "flip_row", "flip_column"],
        _ => &["axis"],
    };
    let mut out = json!({"kind": kind});
    for id in own {
        let value = of(id).unwrap_or_default();
        if !value.is_null() && !(*id == "radius" && value.as_f64() == Some(0.0)) {
            out[*id] = value;
        }
    }
    out
}

/// Without a repeat among what is selected it is for the next one.
pub fn runs(
    cx: &PanelContext<'_>,
    values: Map<String, Json>,
    selection: &[PrimPath],
) -> Option<Invocation> {
    let all = repeats(cx.stage, selection);
    if all.is_empty() {
        return crate::tool_options::runs(OPTIONS, values);
    }
    let kind = values.get("kind")?.as_str()?;
    let mut params = params(kind, &|id| values.get(id).cloned());
    params["objects"] = json!(all);
    Some(Invocation::with_params(SET, params))
}

#[cfg(test)]
mod tests {
    use bae_model::Value;

    use super::*;
    use crate::testing::{Desk, rectangle};

    /// The menu makes one as the options say; these are then those of what is selected.
    #[test]
    fn a_repeat_is_made_set_and_taken_apart() {
        let red = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([1.0, 0.0, 0.0, 1.0])),
        ];
        let mut desk = Desk::new(vec![rectangle([100.0, 100.0, 20.0, 20.0], &red)]);
        let art = desk.objects.clone();
        let mut values = Map::new();
        values.insert("kind".into(), "radial".into());
        values.insert("instances".into(), 5.into());
        let ok = |desk: &mut Desk, values: &Map<String, Json>| {
            let selection = desk.state.lock().selection(&desk.stage);
            desk.go(|cx| {
                let does = runs(cx, values.clone(), &selection).unwrap();
                if !crate::tool_options::act(&does.id, &does.params, cx) {
                    cx.invoke_with(&does.id, does.params);
                }
            });
        };
        ok(&mut desk, &values);
        desk.state.lock().select(art);
        assert!(desk.go(|cx| crate::objects::act("draw.repeat_radial", cx)));
        let all = desk.state.lock().selection(&desk.stage);
        assert_eq!(all.len(), 1);
        let is = |desk: &Desk| of(&desk.stage, &all[0]);
        assert!(matches!(is(&desk), Some(Repeat::Radial { count: 5, .. })));
        // Another kind.
        values.insert("kind".into(), "mirror".into());
        values.insert("axis".into(), 0.into());
        ok(&mut desk, &values);
        assert!(matches!(is(&desk), Some(Repeat::Mirror { angle, .. }) if angle == 0.0));
        assert!(desk.go(|cx| crate::objects::act("draw.repeat_release", cx)));
        assert_eq!(desk.state.lock().selection(&desk.stage), desk.objects);
    }
}
