//! A menu that lies over another panel than the one it was opened in: the menu of a layer reaches
//! up from the Timeline over the Project panel. What is chosen there is for the layers all the
//! same; the press does not bring the panel under the menu to the front, where the commands of
//! layers do nothing.

use super::*;
use bae_ui::i18n::tr;
use egui_kittest::kittest::Queryable as _;

const GUIDE: &str = "menu.layer.guide_layer";

/// Runs the test `name` in a process of each language; true in those.
fn in_both_languages(name: &str) -> bool {
    let name = format!("acceptance::menus_over_panels::{name}");
    if in_child(&name, &[("BAE_LANG", "en")]) {
        crate::i18n::init_from_env();
        return true;
    }
    in_child(&name, &[("BAE_LANG", "zh")]);
    false
}

/// Three layers, the first two selected by clicks; where the rows are.
fn two_of_three_layers() -> (Ui, Vec<Pos2>) {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.null"; 3]);
    let names = h.state().layer_names();
    let row = |name: &String| {
        // (The Project panel, above, lists them too.)
        let all = find_texts(&h, |t| t == name.as_str()).into_iter();
        all.filter(|r| r.left() < 500.0)
            .max_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap_or_else(|| panic!("no row of {name}"))
            .center()
    };
    let rows: Vec<Pos2> = names.iter().map(row).collect();
    click_at(&mut h, rows[0]);
    click_at_mods(&mut h, rows[1], Modifiers::COMMAND);
    assert_eq!(h.state().selected_layers(), h.state().layers()[..2]);
    (h, rows)
}

fn right_click(h: &mut Ui, at: Pos2) {
    pause(h);
    send(h, Event::PointerMoved(at));
    for pressed in [true, false] {
        let button = PointerButton::Secondary;
        let modifiers = Modifiers::NONE;
        send(
            h,
            Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers,
            },
        );
    }
    settle(h);
}

/// Where the open menu has the line `title`.
fn line(h: &Ui, title: &str) -> Pos2 {
    find_text(h, tr(title))
        .unwrap_or_else(|| panic!("no {title} in {:?}", painted_texts(h)))
        .center()
}

/// Which layers have the switch `attr` on.
fn on(h: &Ui, attr: &str) -> Vec<bool> {
    let stage = h.state().stage();
    let is_on = |l: &PrimPath| {
        let v = stage.prim(l)?;
        bae_motion::query::static_value(&v, attr)?.as_bool()
    };
    let layers = h.state().layers();
    layers.iter().map(|l| is_on(l) == Some(true)).collect()
}

fn front(h: &Ui) -> String {
    h.state().workspace.focused_kind().unwrap_or_default()
}

fn bring(h: &mut Ui, panel: &str) {
    h.state_mut().workspace.focus_panel(panel);
    settle(h);
    assert_eq!(front(h), panel);
}

fn said(h: &Ui) -> &str {
    &h.state().status.notice
}

#[test]
fn the_menu_of_a_layer_is_the_timelines_over_the_project_panel_too() {
    if !in_both_languages("the_menu_of_a_layer_is_the_timelines_over_the_project_panel_too") {
        return;
    }
    let (mut h, rows) = two_of_three_layers();
    // Where the menu has the line is the Project panel without it.
    right_click(&mut h, rows[0]);
    let at = line(&h, "Guide Layer");
    key(&mut h, Modifiers::NONE, Key::Escape);
    click_at(&mut h, at);
    assert_eq!(front(&h), "project", "{at:?}");

    for (n, attr, title) in [
        (0, "guide", "Guide Layer"),
        (1, "guide", "Guide Layer"),
        (0, "three_d", "3D Layer"),
    ] {
        right_click(&mut h, rows[0]);
        assert_eq!(front(&h), "timeline");
        let at = line(&h, title);
        click_at(&mut h, at);
        assert_eq!(said(&h), "", "{title}");
        assert_eq!(on(&h, attr), [n == 0, n == 0, false], "{title}");
        assert_eq!(front(&h), "timeline", "{title}");
    }
    // A submenu, and one step for both layers each time.
    right_click(&mut h, rows[1]);
    let switches = line(&h, "Switches");
    click_at(&mut h, switches);
    let shy = line(&h, "Shy");
    click_at(&mut h, shy);
    assert_eq!((said(&h), on(&h, "shy")), ("", vec![true, true, false]));
    for (attr, was) in [
        ("shy", false),
        ("three_d", false),
        ("guide", true),
        ("guide", false),
    ] {
        key(&mut h, Modifiers::COMMAND, Key::Z);
        assert_eq!(on(&h, attr), [was, was, false], "{attr}");
    }

    // Pressed by a screen reader.
    bring(&mut h, "timeline");
    right_click(&mut h, rows[0]);
    let guide = h.root().query_all_by_label(tr("Guide Layer")).next();
    guide.expect("the menu's line").click_accesskit();
    settle(&mut h);
    assert_eq!((said(&h), on(&h, "guide")), ("", vec![true, true, false]));
    assert_eq!(front(&h), "timeline");

    // A dialog over the Composition panel.
    assert!(h.state_mut().menu("menu.layer.time.time_stretch"));
    settle(&mut h);
    assert!(dialog_open(&h));
    let ok = line(&h, "OK");
    click_at(&mut h, ok);
    assert!(!dialog_open(&h));
    assert_eq!(front(&h), "timeline");
}

/// AE 26.2.1: Layer ▸ Guide Layer works with the comp's panels in front, and is greyed with the
/// Project panel in front, although the layers are still selected.
#[test]
fn the_layer_menu_with_each_panel_in_front() {
    if !in_both_languages("the_layer_menu_with_each_panel_in_front") {
        return;
    }
    let (mut h, rows) = two_of_three_layers();
    let mut guides = false;
    for panel in ["timeline", "composition", "effect_controls", "effects"] {
        bring(&mut h, panel);
        assert!(native_menu(&mut h, GUIDE, ""), "greyed over {panel}");
        settle(&mut h);
        guides = !guides;
        assert_eq!(on(&h, "guide"), [guides, guides, false], "{panel}");
        assert_eq!(said(&h), "", "{panel}");
    }
    bring(&mut h, "project");
    assert!(!native_menu(&mut h, GUIDE, ""));
    // A key given to it says where it works; a click there, and it does.
    let inv = h.state().menu_item(GUIDE).invocation;
    h.state_mut().invoke(inv.clone());
    settle(&mut h);
    assert_eq!(on(&h, "guide"), [guides, guides, false]);
    let why = "This works on layers. Click the Timeline first.";
    assert_eq!(said(&h), tr(why));
    click_at(&mut h, rows[2]);
    h.state_mut().invoke(inv);
    settle(&mut h);
    assert_eq!(on(&h, "guide"), [guides, guides, true]);
}
