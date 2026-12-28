//! The empty places of the Timeline, clicked one by one as in After Effects 26
//! (Windows, `docs/reference/ae/interaction/empty-places.md`).

use super::*;
use crate::timeline::{Column, ROW_H, SW};

/// A solid from 2 to 7 s, all of it open, under another one. Its rows from the
/// top: the layer, Masks, Mask 1, Effects, Tint, Transform, then the properties,
/// the second line of Opacity its expression.
struct Scene {
    h: H,
    tl: TimelinePanel,
    /// What each row is called (`Position`, `Expression: Opacity` …).
    rows: Vec<String>,
}

const BASE: &str = "Base";
const OTHER: &str = "Other";
const BELOW: &str = "below the rows";

impl Scene {
    fn new() -> Self {
        let mut h = H::new();
        let (comp, layer) = (h.comp.clone(), h.layer.clone());
        let second = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
        h.run("layer.set_name", json!({"layer": second, "name": OTHER}));
        let span = json!({"layers": [layer, second], "in_point": Time::from_seconds(2.0), "out_point": Time::from_seconds(7.0)});
        h.run("layer.trim", span);
        h.keys(POS, &[(3.0, vec3(10.0, 0.0)), (5.0, vec3(90.0, 0.0))]);
        let expression = json!({"path": layer, "attr": "transform:opacity", "source": "50 + 1"});
        h.run("attr.set_expression", expression);
        let mask =
            json!({"layer": layer, "kind": "rect", "position": [10.0, 10.0], "size": [20.0, 20.0]});
        h.run("mask.create", mask);
        let mut builder = bae_app::AppBuilder::new();
        builder.add_module(bae_effects::EffectsModule);
        let effects = builder.build().get_registry::<bae_model::EffectDef>();
        bae_motion::effect::register_effect_commands(&mut h.reg, effects.unwrap());
        h.run(
            "effect.apply",
            json!({"layers": [layer], "match_name": "ADBE Tint"}),
        );
        h.run("layer.set_name", json!({"layer": layer, "name": BASE}));
        let mut tl = TimelinePanel::default();
        tl.columns.layer_names = true;
        for c in [Column::Modes, Column::Parent] {
            if !tl.column_visible(c) {
                tl.columns.toggle(c);
            }
        }
        tl.expanded.insert(layer.to_string());
        for group in ["masks", "effects", "transform"] {
            tl.expanded.insert(format!("{layer}#{group}"));
        }
        h.width = 1500.0;
        h.painted_text = Some(Vec::new());
        {
            let session = h.session();
            let mut s = session.lock();
            s.selected_layers.clear();
            s.open_expressions
                .insert((layer.clone(), "transform:opacity".to_owned()));
        }
        for _ in 0..3 {
            h.frame(&mut tl, Vec::new(), Modifiers::NONE);
        }
        let (cols, at) = tl.last_cols.clone().unwrap();
        let names = at.x + cols.x(Column::Name)..at.x + cols.right(Column::Name);
        let mut rows: Vec<(f32, String)> = (h.painted_text.iter().flatten())
            .filter(|(_, r)| r.center().y > at.y && names.contains(&(r.left() + 1.0)))
            .map(|(t, r)| (r.center().y, t.clone()))
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let rows = rows.into_iter().map(|(_, t)| t).collect();
        Self { h, tl, rows }
    }

    fn y(&self, row: &str) -> f32 {
        let i = if row == BELOW {
            self.rows.len() + 1
        } else {
            let found = self.rows.iter().position(|r| r.contains(row));
            found.unwrap_or_else(|| panic!("no {row} in {:?}", self.rows))
        };
        self.tl.last_cols.as_ref().unwrap().1.y + (i as f32 + 0.5) * ROW_H
    }

    /// A bit of everything.
    fn select(&self) {
        let (h, layer) = (&self.h, &self.h.layer);
        let s = h.session();
        let mut s = s.lock();
        s.deselect_all();
        s.selected_layers = vec![layer.clone()];
        s.selected_props = vec![(layer.clone(), POS.to_owned())];
        s.selected_keys = vec![h.key(POS, 3.0)];
        s.selected_groups = vec![format!("{layer}#transform")];
        s.selected_items = vec![h.comp.clone()];
    }

    fn selected(&self) -> [usize; 5] {
        let s = self.h.session();
        let s = s.lock();
        [
            s.selected_layers.len(),
            s.selected_props.len(),
            s.selected_keys.len(),
            s.selected_groups.len(),
            s.selected_items.len(),
        ]
    }

    fn x(&self, column: Column, from_left: f32) -> f32 {
        let (cols, at) = self.tl.last_cols.as_ref().unwrap();
        at.x + cols.x(column) + from_left
    }

    /// `from_right` of the column's end.
    fn end(&self, column: Column, from_right: f32) -> f32 {
        let (cols, at) = self.tl.last_cols.as_ref().unwrap();
        at.x + cols.right(column) - from_right
    }
}

/// The empty places After Effects has in each row, by what they are.
fn places(s: &Scene) -> Vec<(&'static str, &'static str, f32)> {
    let cell = |i: f32| s.x(Column::Av, SW * (i + 0.5));
    let (before, inside, after) = (x_of(&s.tl, 0.8), x_of(&s.tl, 4.0), x_of(&s.tl, 8.5));
    let label = s.x(Column::Label, 8.0);
    let number = s.x(Column::Index, 12.0);
    let switches = s.end(Column::Switches, 5.0);
    let modes = s.x(Column::Modes, 100.0);
    let whip = s.x(Column::Parent, 13.0);
    let parent = s.x(Column::Parent, 60.0);
    let last = s.end(Column::Parent, -8.0);
    let mut out = Vec::new();
    // Nothing of a property's or a group's row is left of its name but the key
    // arrows of one with keyframes, and nothing right of its value.
    for row in [
        "Anchor Point",
        "Scale",
        "Rotation",
        "Transform",
        "Masks",
        "Effects",
        "Expression",
    ] {
        for (what, x) in [
            ("the eye's column", cell(0.0)),
            ("the lock's column", cell(3.0)),
            ("the label's column", label),
            ("the number's column", number),
        ] {
            out.push((row, what, x));
        }
    }
    for row in [
        "Anchor Point",
        "Position",
        "Scale",
        "Rotation",
        "Transform",
        "Masks",
        "Mask 1",
        "Effects",
        "Tint",
        "Expression",
    ] {
        let after_name = [
            ("behind the switches", switches),
            ("the modes' column", modes),
            ("the parent's column, left", whip),
            ("the parent's column", parent),
            ("the end of the outline", last),
        ];
        // (The mask's Mode and Inverted are wider than the switches.)
        out.extend(
            after_name
                .into_iter()
                .skip(usize::from(row == "Mask 1"))
                .map(|(what, x)| (row, what, x)),
        );
        if row != "Expression" {
            for (what, x) in [
                ("the graph, left", before),
                ("the graph", inside),
                ("the graph, right", after),
            ] {
                out.push((row, what, x));
            }
        }
    }
    for row in [BASE, OTHER] {
        for (what, x) in [
            ("no speaker", cell(1.0)),
            ("the number", number),
            ("behind the switches", switches),
            ("the end of the outline", last),
            ("before the bar", before),
            ("after the bar", after),
        ] {
            out.push((row, what, x));
        }
    }
    for (what, x) in [
        ("left", 3.0),
        ("the names", s.x(Column::Name, 40.0)),
        ("the switches", s.x(Column::Switches, 40.0)),
        ("the parents", parent),
        ("the end of the outline", last),
        ("the graph, left", before),
        ("the graph", inside),
    ] {
        out.push((BELOW, what, x));
    }
    out
}

/// A click on any of them deselects everything but the Project panel's items,
/// and changes nothing in the project: there is no step to undo.
#[test]
fn a_click_on_an_empty_place_deselects_everything() {
    let mut s = Scene::new();
    let mut wrong = Vec::new();
    for (row, what, x) in places(&s) {
        // The middle of the row and near both of its edges: nothing of the rows
        // beside it is hit there.
        for dy in [0.0, 2.5 - ROW_H / 2.0, ROW_H / 2.0 - 2.5] {
            s.select();
            let at = pos2(x, s.y(row) + dy);
            let r = s.h.click(&mut s.tl, at, Modifiers::NONE);
            s.h.frame(&mut s.tl, Vec::new(), Modifiers::NONE);
            if s.selected() != [0, 0, 0, 0, 1] || !r.invocations.is_empty() {
                wrong.push(format!(
                    "{row}, {what} ({dy}): {:?} {:?}",
                    s.selected(),
                    r.invocations
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} are not empty:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Beside and between the controls there is nothing empty: a click a little off
/// one of them is not a click that deselects.
#[test]
fn a_click_just_beside_a_control_deselects_nothing() {
    let mut s = Scene::new();
    let name = Column::Name;
    // A property's switches begin two steps in.
    let property = s.x(name, 28.0);
    let spans = [
        (BASE, s.end(Column::Av, 0.0), s.end(Column::Label, 0.5)),
        (BASE, s.x(name, 2.5), s.end(name, 3.0)),
        (
            BASE,
            s.x(Column::Switches, 2.5),
            s.x(Column::Switches, 17.0),
        ),
        (BASE, s.x(Column::Parent, 5.0), s.end(Column::Parent, 5.0)),
        // (Left of the stopwatch only where there is an expression: its arrow.)
        ("Opacity", property - 17.0, s.end(name, 3.0)),
        ("Position", property - 1.0, s.end(name, 3.0)),
        ("Scale", property - 1.0, s.end(name, 3.0)),
        ("Transform", s.x(name, 12.0), s.end(name, 3.0)),
        (
            "Expression",
            s.x(Column::Switches, 0.5),
            s.x(Column::Switches, 49.0),
        ),
    ];
    let open = s.tl.expanded.clone();
    let texts = s.h.session().lock().open_expressions.clone();
    let mut wrong = Vec::new();
    for (row, from, to) in spans {
        for dy in [0.0, 1.5 - ROW_H / 2.0, ROW_H / 2.0 - 1.5] {
            let mut x = from;
            while x < to {
                s.select();
                let at = pos2(x, s.y(row) + dy);
                s.h.click(&mut s.tl, at, Modifiers::NONE);
                // (A menu it opened would take the next click, an arrow moves the rows.)
                egui::Popup::close_all(&s.h.ctx);
                s.tl.expanded.clone_from(&open);
                s.h.session().lock().open_expressions.clone_from(&texts);
                s.h.frame(&mut s.tl, Vec::new(), Modifiers::NONE);
                if s.selected()[0] == 0 {
                    let from_name = x - s.x(name, 0.0);
                    wrong.push(format!("{row} at {from_name} from the names ({dy})"));
                }
                x += 2.0;
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "deselected {} times:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

fn with(shift: bool) -> Modifiers {
    match shift {
        true => Modifiers::SHIFT,
        false => cmd(),
    }
}

/// The press deselects, not the release (AE).
#[test]
fn an_empty_place_deselects_on_the_press() {
    let mut s = Scene::new();
    for at in [
        pos2(s.x(Column::Parent, 60.0), s.y("Scale")),
        pos2(x_of(&s.tl, 4.0), s.y("Scale")),
    ] {
        s.select();
        let none = Modifiers::NONE;
        s.h.frame(&mut s.tl, vec![Event::PointerMoved(at)], none);
        assert_eq!(s.selected(), [1, 1, 1, 1, 1], "moved there");
        s.h.frame(&mut s.tl, vec![button(at, true, none)], none);
        assert_eq!(s.selected(), [0, 0, 0, 0, 1], "pressed");
        s.h.frame(&mut s.tl, vec![button(at, false, none)], none);
        assert_eq!(s.selected(), [0, 0, 0, 0, 1], "let go");
    }
}

/// AE 26.0 on Windows, clicked with a layer, another one's properties, keyframes
/// and a group selected. The outline: Shift leaves the layers they are in,
/// Cmd/Ctrl all but the group. The time graph: Shift changes nothing, Cmd/Ctrl
/// deselects the keyframes.
#[test]
fn shift_and_ctrl_on_an_empty_place() {
    let mut s = Scene::new();
    let other = query::comp_layers(&s.h.stage, &s.h.comp);
    let other = other.into_iter().find(|l| *l != s.h.layer).unwrap();
    let outline = s.x(Column::Parent, 60.0);
    let graph = x_of(&s.tl, 8.5);
    for row in ["Scale", "Transform", BASE, OTHER, BELOW] {
        // (Over the parent menu of a layer's row: the end of the outline.)
        let layer = [BASE, OTHER].contains(&row);
        let outline = [outline, s.end(Column::Parent, -8.0)][usize::from(layer)];
        for (x, shift, want) in [
            (outline, true, [1, 0, 0, 0, 1]),
            (outline, false, [2, 1, 1, 0, 1]),
            (graph, true, [2, 1, 1, 1, 1]),
            (graph, false, [2, 1, 0, 1, 1]),
        ] {
            s.select();
            s.h.session().lock().selected_layers.push(other.clone());
            let at = pos2(x, s.y(row));
            s.h.click(&mut s.tl, at, with(shift));
            s.h.frame(&mut s.tl, Vec::new(), Modifiers::NONE);
            assert_eq!(s.selected(), want, "{row} at {x}, shift {shift}");
            if want[0] == 1 {
                let kept = s.h.session().lock().selected_layers.clone();
                assert_eq!(kept, vec![s.h.layer.clone()]);
            }
        }
    }
}

/// A box drawn from an empty place of a row selects the rows it covers, that one
/// too: properties with their keyframes, and groups. An expression's row has
/// nothing to select (AE 26.0, Windows).
#[test]
fn a_drag_from_an_empty_place_of_a_row_draws_a_box() {
    let mut s = Scene::new();
    let layer = s.h.layer.clone();
    let from = |s: &Scene, row: &str| pos2(s.x(Column::Parent, 60.0), s.y(row));
    let drag = |s: &mut Scene, a: Pos2, b: Pos2| {
        s.select();
        let r = s.h.drag(&mut s.tl, a, b, Modifiers::NONE);
        assert!(r.invocations.is_empty(), "{:?}", r.invocations);
        s.h.frame(&mut s.tl, Vec::new(), Modifiers::NONE);
    };
    let (a, b) = (
        from(&s, "Transform"),
        pos2(s.x(Column::Switches, 60.0), s.y("Position")),
    );
    drag(&mut s, a, b);
    {
        let session = s.h.session();
        let now = session.lock();
        assert_eq!(now.selected_layers, vec![layer.clone()]);
        assert_eq!(now.selected_groups, vec![format!("{layer}#transform")]);
        let props: Vec<&str> = now.selected_props.iter().map(|(_, a)| a.as_str()).collect();
        assert_eq!(props, ["transform:anchor_point", POS]);
        assert_eq!(
            now.selected_keys,
            vec![s.h.key(POS, 3.0), s.h.key(POS, 5.0)]
        );
    }
    let a = from(&s, "Expression");
    drag(&mut s, a, a + vec2(30.0, 3.0));
    assert_eq!(s.selected(), [0, 0, 0, 0, 1], "an expression's row");
}

/// Pressed on a control that only takes clicks and moved on, there is no box and
/// nothing is deselected; held on an empty place without moving, the row under
/// the pointer is not selected.
#[test]
fn a_box_begins_where_nothing_is_and_with_a_move() {
    let mut s = Scene::new();
    let property = s.x(Column::Name, 28.0);
    let none = Modifiers::NONE;
    for x in [
        property + 6.0,
        property + 22.0,
        s.x(Column::Switches, 8.0),
        s.end(Column::Parent, 30.0),
    ] {
        let row = match x {
            x if x > s.x(Column::Parent, 0.0) => BASE,
            x if x > s.x(Column::Switches, 0.0) => "Expression",
            _ => "Position",
        };
        s.select();
        let at = pos2(x, s.y(row));
        s.h.frame(&mut s.tl, vec![Event::PointerMoved(at)], none);
        s.h.frame(&mut s.tl, vec![button(at, true, none)], none);
        for i in 1..=4 {
            let to = at + vec2(0.0, 8.0 * i as f32);
            s.h.frame(&mut s.tl, vec![Event::PointerMoved(to)], none);
            assert_eq!(s.tl.last_marquee, None, "{row} at {x}");
        }
        let to = at + vec2(0.0, 32.0);
        s.h.frame(&mut s.tl, vec![button(to, false, none)], none);
        egui::Popup::close_all(&s.h.ctx);
        s.h.frame(&mut s.tl, Vec::new(), none);
        assert_eq!(s.selected(), [1, 1, 1, 1, 1], "{row} at {x}");
    }
    s.select();
    let at = pos2(s.x(Column::Parent, 60.0), s.y("Scale"));
    s.h.frame(&mut s.tl, vec![Event::PointerMoved(at)], none);
    s.h.frame(&mut s.tl, vec![button(at, true, none)], none);
    s.h.time += 2.0;
    for _ in 0..3 {
        s.h.frame(&mut s.tl, Vec::new(), none);
    }
    s.h.frame(&mut s.tl, vec![button(at, false, none)], none);
    assert_eq!(s.selected(), [0, 0, 0, 0, 1], "held");
}
