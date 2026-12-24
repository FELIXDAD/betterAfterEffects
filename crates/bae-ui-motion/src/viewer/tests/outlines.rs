//! AE 26's layer outlines in the viewer (measured in AE 26.2): the corners
//! of the layer a click would pick, dotted nulls and the parts of layers on
//! the pasteboard.

use super::*;

/// The shapes of the last frame not clipped away entirely.
fn shown(h: &H) -> impl Iterator<Item = &egui::Shape> {
    h.shapes
        .iter()
        .filter(|s| s.clip_rect.is_positive())
        .map(|s| &s.shape)
}

/// The dotted segments in the last frame: quads of the dots mesh.
fn dotted(h: &H) -> usize {
    fn count(shape: &egui::Shape, dots: egui::TextureId) -> usize {
        match shape {
            egui::Shape::Vec(v) => v.iter().map(|s| count(s, dots)).sum(),
            egui::Shape::Mesh(m) if m.texture_id == dots => m.vertices.len() / 4,
            _ => 0,
        }
    }
    let Some(dots) = h.ctx.data(|d| {
        d.get_temp::<egui::TextureHandle>(egui::Id::new("bae.viewer.dots"))
            .map(|t| t.id())
    }) else {
        return 0;
    };
    shown(h).map(|s| count(s, dots)).sum()
}

/// The corner lines of the last frame (`[end, corner, end]`).
fn marks(h: &H) -> Vec<[Pos2; 3]> {
    fn walk(shape: &egui::Shape, out: &mut Vec<[Pos2; 3]>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            egui::Shape::Path(p) if !p.closed && p.points.len() == 3 => {
                out.push([p.points[0], p.points[1], p.points[2]]);
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    shown(h).for_each(|s| walk(s, &mut out));
    out
}

/// Solid lines inside screen rect `r` (the corners of a selected layer on
/// the pasteboard).
fn lines_in(h: &H, r: Rect) -> usize {
    fn count(shape: &egui::Shape, r: Rect) -> usize {
        match shape {
            egui::Shape::Vec(v) => v.iter().map(|s| count(s, r)).sum(),
            egui::Shape::LineSegment { points, .. } => {
                usize::from(points.iter().all(|p| r.contains(*p)))
            }
            _ => 0,
        }
    }
    shown(h).map(|s| count(s, r)).sum()
}

fn hover(h: &mut H, at: Pos2, m: Modifiers) -> usize {
    h.move_to(at + vec2(1.0, 0.0), m, Vec::new());
    h.move_to(at, m, Vec::new());
    corner_marks(h)
}

#[test]
fn the_layer_a_click_would_pick_shows_its_corners() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [200.0, 180.0]);
    h.solid([100.0, 100.0], [480.0, 180.0]);
    let at = h.screen(200.0, 180.0);
    let revision = h.stage.revision();
    h.tools().lock().set(Tool::Selection);
    assert_eq!(hover(&mut h, at, Modifiers::NONE), 1);
    // At a's corners, along both edges for 17.5 % of its longer side.
    let reach = 0.175 * (h.screen(300.0, 0.0).x - h.screen(100.0, 0.0).x);
    let top_left = h.screen(100.0, 130.0);
    let m = marks(&h);
    let corner = m
        .iter()
        .find(|m| m[1].distance(top_left) < 0.01)
        .expect("a mark at the top left corner");
    assert!(
        (corner[0].y - top_left.y - reach).abs() < 0.01,
        "{corner:?}"
    );
    assert!(
        (corner[2].x - top_left.x - reach).abs() < 0.01,
        "{corner:?}"
    );
    // Shift and Cmd/Ctrl keep it, Alt hides it.
    assert_eq!(hover(&mut h, at, Modifiers::SHIFT), 1);
    assert_eq!(hover(&mut h, at, Modifiers::COMMAND), 1);
    assert_eq!(hover(&mut h, at, Modifiers::ALT), 0);
    // The Rotation tool shows it too; the others do not.
    h.tools().lock().set(Tool::Rotation);
    assert_eq!(hover(&mut h, at, Modifiers::NONE), 1);
    for tool in [Tool::Hand, Tool::Zoom, Tool::PanBehind, Tool::Pen] {
        h.tools().lock().set(tool);
        assert_eq!(hover(&mut h, at, Modifiers::NONE), 0, "{tool:?}");
    }
    h.tools().lock().set(Tool::Selection);
    // Not on a selected layer, nor on nothing.
    h.select(&[&a]);
    assert_eq!(hover(&mut h, at, Modifiers::NONE), 0, "selected");
    h.select(&[]);
    let empty = h.screen(600.0, 330.0);
    assert_eq!(
        hover(&mut h, empty, Modifiers::NONE),
        0,
        "nothing under the pointer"
    );
    // Only shown: no edit, no undo step.
    assert_eq!(h.stage.revision(), revision);
    // A locked layer is not picked.
    h.run(
        "attr.set",
        json!({"path": a, "attr": "locked", "value": Value::Bool(true)}),
    );
    assert_eq!(hover(&mut h, at, Modifiers::NONE), 0, "locked");
}

/// Nulls are outlined dotted; other layers only where they leave the comp.
#[test]
fn nulls_and_layer_parts_on_the_pasteboard_are_dotted() {
    let mut h = H::new();
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(dotted(&h), 0, "an empty comp");
    let inside = h.solid([100.0, 100.0], [320.0, 180.0]);
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(dotted(&h), 0, "inside the comp");
    // A null: its four edges.
    h.layer("null");
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(dotted(&h), 4);
    // Half off the left edge: its top, left and bottom edges out there.
    let out = h.solid([100.0, 100.0], [0.0, 180.0]);
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(dotted(&h), 4 + 3);
    // Selected, it also shows its corners there (and its handles).
    // Left of the comp (and of the anchor point's cross), beside the layer.
    let left = Rect::from_min_max(h.screen(-60.0, 125.0), h.screen(-10.0, 235.0));
    assert_eq!(lines_in(&h, left), 0);
    h.select(&[&out]);
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(dotted(&h), 4 + 3);
    // Two at each corner off the comp (top left, bottom left).
    assert_eq!(lines_in(&h, left), 4);
    h.select(&[&inside]);
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(lines_in(&h, left), 0);
    // View ▸ Show Layer Controls off: none.
    h.session().lock().view_options.layer_controls = false;
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(dotted(&h), 0);
}

/// AE 26: the layer whose Timeline row the pointer is on shows its corners
/// in the viewer, unless it is selected, locked or hidden; Alt keeps them.
#[test]
fn the_layer_hovered_in_the_timeline_shows_its_corners() {
    let mut h = H::new();
    let a = h.solid([200.0, 100.0], [200.0, 180.0]);
    let away = h.screen(560.0, 330.0);
    let shown = |h: &mut H, m| hover(h, away, m);
    assert_eq!(shown(&mut h, Modifiers::NONE), 0, "nothing hovered");
    h.session().lock().timeline_hover = Some(a.clone());
    assert_eq!(shown(&mut h, Modifiers::NONE), 1);
    assert_eq!(shown(&mut h, Modifiers::ALT), 1, "Alt keeps them");
    h.select(&[&a]);
    assert_eq!(shown(&mut h, Modifiers::NONE), 0, "selected");
    h.select(&[]);
    h.run(
        "attr.set",
        json!({"path": a, "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    assert_eq!(shown(&mut h, Modifiers::NONE), 0, "locked");
    h.run(
        "attr.set",
        json!({"path": a, "attr": "locked", "value": {"type": "bool", "value": false}}),
    );
    h.run(
        "attr.set",
        json!({"path": a, "attr": "enabled", "value": {"type": "bool", "value": false}}),
    );
    assert_eq!(shown(&mut h, Modifiers::NONE), 0, "hidden");
}

/// Only layers that changed are looked at again (that the others are as they would be from the
/// start, `Outlines::paint` compares in every test).
#[test]
fn only_layers_that_changed_are_outlined_again() {
    let mut h = H::new();
    let layers: Vec<PrimPath> = (0..12)
        .map(|i| h.solid([100.0, 100.0], [60.0 * f64::from(i), 0.0]))
        .collect();
    // The layers of a frame after `what`, and the dotted lines there are then.
    fn frame(h: &mut H, what: &str, params: serde_json::Value) -> (usize, usize) {
        if !what.is_empty() {
            h.run(what, params);
        }
        h.viewer.outlines.worked_out = 0;
        h.frame(Vec::new(), Modifiers::NONE);
        (h.viewer.outlines.worked_out, dotted(h))
    }
    let set = |i: usize, attr: &str, v: serde_json::Value| json!({"path": layers[i], "attr": attr, "value": v});
    // Each sticks out at the top; the first and the last at a side, too.
    let all = frame(&mut h, "", json!({}));
    assert!(all.0 <= 12 && all.1 >= 36, "{all:?}");
    assert_eq!(frame(&mut h, "", json!({})), (0, all.1), "nothing changed");
    let at = |x: f64, y: f64| json!({"type": "vec3", "value": [x, y, 0.0]});
    let into = set(5, "transform:position", at(300.0, 180.0));
    assert_eq!(
        frame(&mut h, "attr.set", into),
        (1, all.1 - 3),
        "moved into the comp"
    );
    let label = set(6, "label", json!({"type": "int", "value": 3}));
    assert_eq!(
        frame(&mut h, "attr.set", label),
        (1, all.1 - 3),
        "another color"
    );
    let off = set(7, "enabled", json!({"type": "bool", "value": false}));
    assert_eq!(frame(&mut h, "attr.set", off), (1, all.1 - 6), "hidden");
    let gone = json!({"layers": [layers[3]]});
    assert_eq!(
        frame(&mut h, "layer.delete", gone),
        (0, all.1 - 9),
        "deleted"
    );
    let null = json!({"comp": h.comp, "kind": "null"});
    assert_eq!(
        frame(&mut h, "layer.create", null),
        (1, all.1 - 5),
        "a null"
    );
    h.viewer.zoom = Some(0.4);
    assert_eq!(
        frame(&mut h, "", json!({})),
        (12, all.1 - 5),
        "seen from further"
    );
}

/// Edits of many kinds one after the other, each compared with outlines made from the start.
#[test]
fn outlines_that_follow_edits_are_those_from_the_start() {
    let mut h = H::new();
    let mut seed = 7u64;
    let mut below = move |n: usize| {
        seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
        (seed >> 33) as usize % n
    };
    let mut drawn = 0;
    for step in 0..150 {
        let layers = query::comp_layers(&h.stage, &h.comp);
        let one = (!layers.is_empty()).then(|| layers[below(layers.len().max(1))].clone());
        let place = [below(900) as f64 - 130.0, below(620) as f64 - 130.0];
        match (below(13), one) {
            (0..=2, _) | (_, None) => {
                h.solid([20.0 + below(200) as f64, 60.0], place);
            }
            (3, _) => drop(h.layer(["null", "text", "camera"][below(3)])),
            (4, Some(l)) => drop(h.run("layer.delete", json!({"layers": [l]}))),
            (5, Some(l)) => drop(h.run("layer.duplicate", json!({"layers": [l]}))),
            (6, Some(l)) => {
                let label = json!({"type": "int", "value": below(17)});
                h.run(
                    "attr.set",
                    json!({"path": l, "attr": "label", "value": label}),
                );
            }
            (7, Some(l)) => {
                let on = json!({"type": "bool", "value": below(2) == 0});
                let attr = ["enabled", "three_d"][below(2)];
                h.run("attr.set", json!({"path": l, "attr": attr, "value": on}));
            }
            (8, _) => drop(h.stage.undo(&h.author.clone())),
            (9, _) => h.viewer.zoom = Some(0.3 + below(4) as f32 * 0.3),
            (10, Some(l)) => h.select(&[&l]),
            (_, Some(l)) => {
                let to = json!({"type": "vec3", "value": [place[0], place[1], 0.0]});
                let attr = "transform:position";
                h.run("attr.set", json!({"path": l, "attr": attr, "value": to}));
            }
        }
        h.frame(Vec::new(), Modifiers::NONE);
        drawn += usize::from(dotted(&h) > 0);
        assert!(step < 100 || drawn > 50, "nearly nothing to compare");
    }
}
