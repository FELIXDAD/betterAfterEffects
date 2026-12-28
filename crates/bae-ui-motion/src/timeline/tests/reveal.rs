//! U, UU, the Animation menu's Reveal commands and the arrow of an expression,
//! as measured in AE 26.2 (docs/reference/ae/interaction/reveal-keys.md).

use super::*;
use crate::actions::ids;

const SCALE: &str = "transform:scale";
const OPACITY: &str = "transform:opacity";

/// A solid with keyframes only (Position), an expression only (Scale), both
/// (Rotation) and a changed value (Opacity), keyframes on one of two effects and
/// an expression on a mask.
fn scene() -> (H, TimelinePanel, PrimPath, PrimPath) {
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    bae_motion::effect::register_effect_commands(
        &mut h.reg,
        app.build().registry::<bae_model::EffectDef>(),
    );
    let layer = h.layer.clone();
    h.keys(POS, &[(0.0, vec3(1.0, 1.0)), (1.0, vec3(9.0, 9.0))]);
    h.keys(ROT, &[(0.0, float(0.0)), (1.0, float(90.0))]);
    let blur = path(
        &h.run(
            "effect.apply",
            json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
        )["effects"][0],
    );
    h.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Fill"}),
    );
    let mask = path(
        &h.run(
            "mask.create",
            json!({"layer": layer, "kind": "rect", "position": [10.0, 10.0], "size": [20.0, 20.0]}),
        )["mask"],
    );
    let long = "a = 1;\nb = 2;\nc = 3;\nd = 4;\nvalue";
    for (prim, attr) in [(&layer, SCALE), (&layer, ROT), (&mask, "opacity")] {
        h.run(
            "attr.set_expression",
            json!({"path": prim, "attr": attr, "source": long}),
        );
    }
    h.run(
        "attr.set",
        json!({"path": layer, "attr": OPACITY, "value": float(50.0)}),
    );
    h.run(
        "attr.set_animated",
        json!({"path": blur, "attr": "param:0001", "animated": true, "time": 0}),
    );
    h.session().lock().selected_layers = vec![layer];
    (h, TimelinePanel::default(), blur, mask)
}

/// The rows under the layers: `Masks/`, `Position`, `= Rotation` (an open
/// expression), indented by depth.
fn rows(h: &H, tl: &mut TimelinePanel) -> Vec<String> {
    let s = h.session();
    tl.outline_rows(&h.stage, &h.comp, &s.lock())
}

/// Presses the key, long after the one before.
fn slowly(h: &H, tl: &mut TimelinePanel, what: &str) {
    h.session().lock().last_u = None;
    let r = h.action(tl, reveal(what));
    assert!(r.invocations.is_empty(), "looking changes nothing");
}

fn reveal(what: &str) -> Invocation {
    Invocation::with_params(ids::REVEAL, json!({ "what": what }))
}

/// Clicks the arrow of a property's expression.
fn arrow(h: &mut H, tl: &mut TimelinePanel, attr: &str) {
    h.frame(tl, Vec::new(), Modifiers::NONE);
    let at = tl.last_arrows.iter().find(|(_, a, _)| a == attr).unwrap().2;
    h.click(tl, at, Modifiers::NONE);
}

#[test]
fn u_lists_what_has_keyframes_with_the_expressions_closed() {
    let (mut h, mut tl, ..) = scene();
    let keyframed = [
        "  Gaussian Blur/",
        "    Blurriness",
        "  Position",
        "  Rotation",
    ];
    slowly(&h, &mut tl, "animated");
    assert_eq!(rows(&h, &mut tl), keyframed);
    // The arrow of the expression opens its text, and closes it.
    arrow(&mut h, &mut tl, ROT);
    assert_eq!(
        rows(&h, &mut tl)[3..],
        ["  Rotation", "    = transform:rotation"]
    );
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert_eq!(tl.last_expr.len(), 1, "its field is drawn");
    arrow(&mut h, &mut tl, ROT);
    assert_eq!(rows(&h, &mut tl), keyframed);
    // Again: closed.
    slowly(&h, &mut tl, "animated");
    assert!(rows(&h, &mut tl).is_empty());
    // Animation ▸ Reveal Properties with Animation: the expressions as well,
    // open; U closes them again.
    slowly(&h, &mut tl, "animation");
    assert_eq!(
        rows(&h, &mut tl),
        [
            "  Mask 1/",
            "    Mask Opacity",
            "      = opacity",
            "  Gaussian Blur/",
            "    Blurriness",
            "  Position",
            "  Scale",
            "    = transform:scale",
            "  Rotation",
            "    = transform:rotation",
        ]
    );
    slowly(&h, &mut tl, "animated");
    assert_eq!(rows(&h, &mut tl), keyframed);
}

#[test]
fn uu_lists_what_was_changed_in_its_groups_and_u_closes_it() {
    let (h, mut tl, ..) = scene();
    slowly(&h, &mut tl, "animated");
    h.action(&mut tl, reveal("animated"));
    assert_eq!(
        rows(&h, &mut tl),
        [
            "  Masks/",
            "    Mask 1/",
            "      Mask Path",
            "      Mask Opacity",
            "        = opacity",
            "  Effects/",
            "    Gaussian Blur/",
            "      Blurriness",
            "  Transform/",
            "    Position",
            "    Scale",
            "      = transform:scale",
            "    Rotation",
            "      = transform:rotation",
            "    Opacity",
        ]
    );
    slowly(&h, &mut tl, "animated");
    assert!(rows(&h, &mut tl).is_empty());
    // EE: the expressions alone, open.
    h.session().lock().last_e = Some(std::time::Instant::now());
    h.action(&mut tl, reveal("effects"));
    assert_eq!(
        rows(&h, &mut tl),
        [
            "  Mask 1/",
            "    Mask Opacity",
            "      = opacity",
            "  Scale",
            "    = transform:scale",
            "  Rotation",
            "    = transform:rotation",
        ]
    );
}

#[test]
fn a_group_u_opened_closes_with_its_arrow() {
    let (mut h, mut tl, blur, _) = scene();
    slowly(&h, &mut tl, "animated");
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let id = format!("{}#{blur}", h.layer);
    let at = |tl: &TimelinePanel| tl.last_groups.iter().find(|g| g.0 == id).unwrap().1;
    let p = at(&tl);
    h.click(&mut tl, p, Modifiers::NONE);
    assert_eq!(
        rows(&h, &mut tl),
        ["  Gaussian Blur/", "  Position", "  Rotation"]
    );
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let p = at(&tl);
    h.click(&mut tl, p, Modifiers::NONE);
    assert_eq!(rows(&h, &mut tl)[1], "    Blurriness");
}

/// A layer twirled open: U leaves the keyframes, and U again closes it.
#[test]
fn u_on_an_open_layer_lists_the_keyframes_and_then_closes_it() {
    let (mut h, mut tl, ..) = scene();
    let explode = json!({"explode": true, "preserve_solo": false});
    h.action(&mut tl, Invocation::with_params(ids::TWIRL, explode));
    let all = rows(&h, &mut tl);
    assert!(all.len() > 15, "{all:?}");
    // (Every group is open, no expression is: AE.)
    assert!(all.iter().all(|r| !r.contains("= ")), "{all:?}");
    slowly(&h, &mut tl, "animated");
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert_eq!(rows(&h, &mut tl).len(), 4);
    slowly(&h, &mut tl, "animated");
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert!(rows(&h, &mut tl).is_empty());
}

/// A layer without keyframes stays closed, and its arrow opens all of it.
#[test]
fn u_leaves_a_layer_without_keyframes_closed() {
    let mut h = H::new();
    h.run(
        "attr.set_expression",
        json!({"path": h.layer, "attr": OPACITY, "source": "50"}),
    );
    h.session().lock().selected_layers = vec![h.layer.clone()];
    let mut tl = TimelinePanel::default();
    slowly(&h, &mut tl, "animated");
    assert!(rows(&h, &mut tl).is_empty());
    h.ctx.enable_accesskit();
    let name = query::display_name_of(&h.stage, &h.layer);
    let labels = h.labels(&mut tl);
    let has = |labels: &[String], what: &str| {
        labels
            .iter()
            .any(|l| l.contains(&name) && l.ends_with(what))
    };
    assert!(has(&labels, "Expand") && !has(&labels, "Collapse"));
}

/// Alt+click, Add Expression and Edit Expression show the text to write in;
/// one that comes otherwise (pasted, from a file) waits under its arrow.
#[test]
fn a_new_expression_is_open_and_one_from_elsewhere_is_closed() {
    let mut h = H::new();
    let layer = h.layer.clone();
    h.run(
        "attr.set_expression",
        json!({"path": layer, "attr": SCALE, "source": "value"}),
    );
    h.session().lock().selected_props = vec![(layer.clone(), ROT.to_owned())];
    let mut tl = h.bars();
    let r = h.action(&mut tl, Invocation::new(ids::ADD_EXPRESSION));
    h.apply(&r);
    assert_eq!(
        rows(&h, &mut tl),
        ["  Scale", "  Rotation", "    = transform:rotation"]
    );
}

/// The arrow, the stopwatch, the Graph Editor Set switch and the name lie side
/// by side: wherever one clicks before the name it is one of them, and what is
/// selected stays (an empty place would deselect it).
#[test]
fn there_is_no_empty_place_between_the_marks_before_a_name() {
    let (mut h, mut tl, ..) = scene();
    slowly(&h, &mut tl, "animated");
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let layer = h.layer.clone();
    let rotation = (layer.clone(), ROT.to_owned());
    // (The middle of the arrow is 8 points left of where the row begins.)
    let arrow = tl.last_arrows.iter().find(|a| a.1 == ROT).unwrap().2;
    for dy in [-7.0, 0.0, 7.0] {
        for dx in -16..30 {
            let what = match dx {
                ..-2 => "arrow",
                -2..14 => "stopwatch",
                _ => "graph",
            };
            // (At a seam either of its neighbours may answer.)
            if matches!(dx, -3..=-1 | 13..=15) {
                continue;
            }
            {
                let s = h.session();
                let mut s = s.lock();
                s.selected_layers = vec![layer.clone()];
                s.open_expressions.clear();
                s.graph_set.clear();
            }
            let at = arrow + vec2(8.0 + dx as f32, dy);
            let r = h.click(&mut tl, at, Modifiers::NONE);
            let s = h.session();
            let s = s.lock();
            let hit = [
                ("arrow", s.open_expressions.contains(&rotation)),
                (
                    "stopwatch",
                    r.invocations.iter().any(|i| i.id == "attr.set_animated"),
                ),
                ("graph", s.graph_set.contains(&rotation)),
            ];
            let hit: Vec<&str> = hit.iter().filter(|h| h.1).map(|h| h.0).collect();
            assert_eq!(hit, [what], "{dx}, {dy}");
            assert_eq!(
                s.selected_layers.as_slice(),
                std::slice::from_ref(&layer),
                "{dx}, {dy}"
            );
        }
    }
    // Then the name.
    h.click(&mut tl, arrow + vec2(8.0 + 32.0, 0.0), Modifiers::NONE);
    assert_eq!(h.session().lock().selected_props, [rotation]);
}
