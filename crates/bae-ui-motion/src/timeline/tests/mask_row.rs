//! The controls of a mask's row (AE 26.2.1: `docs/reference/ae/interaction/mask-row.md`).

use super::*;
use crate::masks::{self, ids};
use bae_model::Value;

/// A layer with three masks, all rows shown.
struct Masks {
    h: H,
    tl: TimelinePanel,
    masks: Vec<PrimPath>,
}

impl Masks {
    fn new() -> Self {
        let mut h = H::new();
        let layer = h.layer.clone();
        for x in [10.0, 40.0, 70.0] {
            let mask = json!({"layer": layer, "kind": "rect", "position": [x, 10.0], "size": [20.0, 20.0]});
            h.run("mask.create", mask);
        }
        let masks = masks::masks_of(&h.stage, &layer);
        let mut tl = TimelinePanel::default();
        h.session().lock().reveal.clear();
        tl.expanded.insert(layer.to_string());
        tl.expanded.insert(format!("{layer}#masks"));
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
        Self { h, tl, masks }
    }

    fn select(&self, which: &[usize]) {
        let row = |i: &usize| format!("{}#{}", self.h.layer, self.masks[*i]);
        let rows = which.iter().map(row).collect();
        let session = self.h.session();
        let mut s = session.lock();
        s.selected_layers = vec![self.h.layer.clone()];
        s.selected_props.clear();
        s.selected_groups = rows;
    }

    /// The mode menu and the Inverted box of a mask's row.
    fn controls(&self, i: usize) -> (Pos2, Pos2) {
        let row = self.tl.last_mask_controls.iter();
        let (_, menu, inverted) = row.clone().find(|(m, ..)| *m == self.masks[i]).unwrap();
        (*menu, *inverted)
    }

    fn click(&mut self, at: Pos2) -> PanelRequests {
        let r = self.h.click(&mut self.tl, at, Modifiers::NONE);
        self.h.apply(&r);
        self.h.frame(&mut self.tl, Vec::new(), Modifiers::NONE);
        r
    }

    fn click_inverted(&mut self, i: usize) -> PanelRequests {
        self.click(self.controls(i).1)
    }

    fn undo(&mut self) {
        self.h.undo();
        self.h.frame(&mut self.tl, Vec::new(), Modifiers::NONE);
    }

    fn inverted(&self) -> [bool; 3] {
        [0, 1, 2].map(|i| masks::inverted(&self.h.stage, &self.masks[i]))
    }

    fn command(&mut self, id: &str) {
        let r = self.h.action(&mut self.tl, Invocation::new(id));
        self.h.apply(&r);
    }
}

/// A click on Inverted turns the mask over at once; one undo takes it back.
#[test]
fn inverted_is_a_click_and_one_undo() {
    let mut m = Masks::new();
    m.click_inverted(1);
    assert_eq!(m.inverted(), [false, true, false]);
    m.undo();
    assert_eq!(m.inverted(), [false; 3]);
    // Again, and off.
    m.click_inverted(1);
    m.click_inverted(1);
    assert_eq!(m.inverted(), [false; 3]);
}

/// On one of several selected masks it is for all of them, on another for that alone.
#[test]
fn inverted_is_for_all_selected_masks() {
    let mut m = Masks::new();
    m.select(&[0, 2]);
    m.click_inverted(0);
    assert_eq!(m.inverted(), [true, false, true]);
    m.click_inverted(1);
    assert_eq!(m.inverted(), [true; 3]);
    m.undo();
    m.undo();
    assert_eq!(m.inverted(), [false; 3], "a step for each click");
}

/// A locked mask stays as it is, and the status bar says why.
#[test]
fn a_locked_mask_says_why() {
    let mut m = Masks::new();
    let lock = json!({"path": m.masks[1], "attr": "locked", "value": Value::Bool(true)});
    m.h.run("attr.set", lock);
    m.h.frame(&mut m.tl, Vec::new(), Modifiers::NONE);
    let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let heard = said.clone();
    let hear = move |i: Invocation| heard.lock().unwrap().push(i.params["text"].to_string());
    m.h.resources.insert(bae_ui::Actions::new(hear));
    let r = m.click_inverted(1);
    assert!(r.invocations.is_empty());
    let said = said.lock().unwrap();
    assert!(said.len() == 1 && said[0].contains("locked"), "{said:?}");
}

/// The menu has AE's modes in AE's order, in the interface's language.
#[test]
fn the_mode_is_picked_in_the_row() {
    let mut m = Masks::new();
    m.click(m.controls(2).0);
    m.h.painted_text = Some(Vec::new());
    m.h.frame(&mut m.tl, Vec::new(), Modifiers::NONE);
    let menu = m.h.painted_text.take().unwrap();
    // (The menu is painted over the rows, after them.)
    let at = |t: &str| menu.iter().rfind(|(s, _)| s == t).map(|(_, r)| r.center());
    let names = [
        "None",
        "Add",
        "Subtract",
        "Intersect",
        "Lighten",
        "Darken",
        "Difference",
    ];
    let y: Vec<f32> = names
        .map(|n| at(n).unwrap_or_else(|| panic!("{n}: {menu:?}")).y)
        .into();
    assert!(y.windows(2).all(|w| w[0] < w[1]), "{y:?}");
    m.click(at("Subtract").unwrap());
    let modes = [0, 1, 2].map(|i| masks::mode(&m.h.stage, &m.masks[i]));
    assert_eq!(modes, ["add", "add", "subtract"]);
    // (AE's own words come with the menus: no test before this one has to add them.)
    bae_ui::i18n::register(crate::catalog::menu_zh());
    let zh = names.map(|n| bae_ui::i18n::translation(n).unwrap());
    assert_eq!(zh, ["无", "相加", "相减", "交集", "变亮", "变暗", "差值"]);
    assert_eq!(bae_ui::i18n::translation("Inverted"), Some("反转"));
}

/// Layer ▸ Mask ▸ Inverted (Cmd/Ctrl+Shift+I) is for the mask whose row is selected, and
/// for none where only the layer is.
#[test]
fn the_command_is_for_the_selected_row() {
    let mut m = Masks::new();
    m.select(&[1]);
    m.command(ids::MASK_INVERTED);
    assert_eq!(m.inverted(), [false, true, false]);
    m.select(&[]);
    m.command(ids::MASK_INVERTED);
    m.command(ids::REMOVE_MASK);
    assert_eq!(
        m.inverted(),
        [false, true, false],
        "and all three are there"
    );
}

/// Reset Mask takes back everything but the mode, in one step (AE 26.2.1).
#[test]
fn reset_leaves_only_the_mode() {
    let mut m = Masks::new();
    let mask = m.masks[1].clone();
    let values = |m: &Masks| {
        let view = m.h.stage.prim(&mask).unwrap();
        ["feather", "opacity", "expansion", "inverted", "mode"]
            .map(|attr| bae_motion::query::static_value(&view, attr))
    };
    for (attr, value) in [
        ("feather", Value::Vec2([10.0, 4.0])),
        ("opacity", Value::Float(50.0)),
        ("expansion", Value::Float(5.0)),
        ("inverted", Value::Bool(true)),
        ("mode", Value::Enum("subtract".into())),
    ] {
        let set = json!({"path": mask, "attr": attr, "value": value});
        m.h.run("attr.set", set);
    }
    let before = values(&m);
    m.select(&[1]);
    m.command(ids::RESET_MASK);
    let expected = [
        Value::Vec2([0.0; 2]),
        Value::Float(100.0),
        Value::Float(0.0),
        Value::Bool(false),
        Value::Enum("subtract".into()),
    ];
    assert_eq!(values(&m), expected.map(Some));
    m.undo();
    assert_eq!(values(&m), before);
}

/// So are the ones that come by Duplicate and Paste, for the next command to be theirs.
#[test]
fn a_copied_mask_is_selected() {
    use crate::actions::ids as edit;
    let mut m = Masks::new();
    let selected = |m: &Masks| m.h.session().lock().selected_groups.clone();
    let row = |m: &Masks, i: usize| {
        let all = masks::masks_of(&m.h.stage, &m.h.layer);
        format!("{}#{}", m.h.layer, all[i])
    };
    m.select(&[0]);
    m.command(edit::DUPLICATE);
    m.h.frame(&mut m.tl, Vec::new(), Modifiers::NONE);
    assert_eq!(selected(&m), [row(&m, 1)], "the second of four");
    m.select(&[2]);
    m.command(edit::COPY);
    m.select(&[]);
    m.command(edit::PASTE);
    m.h.frame(&mut m.tl, Vec::new(), Modifiers::NONE);
    assert_eq!(masks::masks_of(&m.h.stage, &m.h.layer).len(), 5);
    assert_eq!(selected(&m), [row(&m, 4)], "the last of five");
}

/// New Mask on a paragraph goes around its letters, not around its box (AE 26.2.1).
#[test]
fn a_new_mask_fits_the_letters_of_a_paragraph() {
    bae_anim::set_source_bounds(bae_text::render::TextProvider::shared());
    let mut m = Masks::new();
    let text = m.h.run(
        "text.create",
        json!({"comp": m.h.comp, "text": "Hi", "position": [100.0, 100.0], "box_size": [400.0, 300.0]}),
    );
    let text = PrimPath::new(text["path"].as_str().unwrap()).unwrap();
    m.h.session().lock().selected_layers = vec![text.clone()];
    m.command(ids::NEW_MASK);
    let made = masks::masks_of(&m.h.stage, &text);
    let view = m.h.stage.prim(&made[0]).unwrap();
    let Some(Value::Bezier(path)) = bae_motion::query::static_value(&view, "path") else {
        panic!("no path");
    };
    let wide = |i: usize| {
        let at = path.vertices.iter().map(|v| v[i]);
        at.clone().fold(f64::MIN, f64::max) - at.fold(f64::MAX, f64::min)
    };
    let (w, h) = (wide(0), wide(1));
    assert!(w > 5.0 && w < 200.0 && h > 5.0 && h < 150.0, "{w} by {h}");
}

/// A mask that was just made is the selected one.
#[test]
fn a_new_mask_is_selected() {
    let mut m = Masks::new();
    m.select(&[0]);
    m.command(ids::NEW_MASK);
    m.h.frame(&mut m.tl, Vec::new(), Modifiers::NONE);
    let all = masks::masks_of(&m.h.stage, &m.h.layer);
    assert_eq!(all.len(), 4);
    let row = format!("{}#{}", m.h.layer, all[3]);
    assert_eq!(m.h.session().lock().selected_groups, [row]);
}

impl Masks {
    /// The rows of the first mask's properties are shown, and what is written in them known.
    fn open_first(&mut self) {
        let row = crate::session::group_id(&self.masks[0]).unwrap();
        self.tl.expanded.insert(row);
        self.h.painted_text = Some(Vec::new());
        self.redraw();
        self.redraw();
    }

    fn redraw(&mut self) {
        self.h.frame(&mut self.tl, Vec::new(), Modifiers::NONE);
    }

    /// What is written in the row of `name`, right of it. (The name may be cut short.)
    fn beside(&self, name: &str) -> Vec<(String, egui::Rect)> {
        let all = self.h.painted_text.as_ref().unwrap();
        let is = |s: &str| s.len() > 5 && name.starts_with(s.trim_end_matches('…'));
        let (_, row) = all.iter().find(|(s, _)| is(s)).unwrap();
        let on = |r: &egui::Rect| (r.center().y - row.center().y).abs() < 4.0;
        let beside = all.iter().filter(|(_, r)| on(r) && r.left() > row.right());
        let mut beside: Vec<_> = beside.cloned().collect();
        beside.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
        beside
    }
}

/// Mask Feather has AE's chain, on from the start: one side dragged, the other goes with it,
/// also from 0. Off, each side is for itself (AE 26.2.1).
#[test]
fn the_feathers_sides_go_together_until_the_chain_is_off() {
    let mut m = Masks::new();
    m.open_first();
    let mask = m.masks[0].clone();
    let feather = |m: &Masks| {
        let view = m.h.stage.prim(&mask).unwrap();
        match bae_motion::query::static_value(&view, "feather") {
            Some(Value::Vec2(v)) => v,
            v => panic!("{v:?}"),
        }
    };
    let drag = |m: &mut Masks| {
        let at = m.beside("Mask Feather")[0].1.center();
        let r =
            m.h.drag(&mut m.tl, at, at + vec2(30.0, 0.0), Modifiers::NONE);
        m.h.apply(&r);
        m.redraw();
    };
    drag(&mut m);
    let [x, y] = feather(&m);
    assert!(x > 1.0 && x == y, "{x}, {y}");
    let chain = m.tl.last_chains.iter();
    let (.., chain) = chain
        .clone()
        .find(|(p, a, _)| *p == mask && a == "feather")
        .unwrap();
    m.click(chain.center());
    assert!(!bae_motion::query::constrained(
        &m.h.stage, &mask, "feather"
    ));
    drag(&mut m);
    let now = feather(&m);
    assert!(now[0] > x && now[1] == y, "{now:?}");
}

/// "Shape..." in the row of Mask Path opens the Mask Shape dialog for that mask.
#[test]
fn the_path_row_opens_the_mask_shape_dialog() {
    let mut m = Masks::new();
    m.open_first();
    let beside = m.beside("Mask Path");
    let (_, link) = beside.iter().find(|(s, _)| s == "Shape...").unwrap();
    m.click(link.center());
    let dialogs = crate::dialogs::shared(&m.h.resources);
    let open = matches!(
        dialogs.lock().open,
        Some(crate::dialogs::Dialog::MaskValue(_))
    );
    assert!(open);
}

/// The last digit can arrive in the same pass as Tab. The layer or row
/// containing the editor can disappear as soon as the next input is handled.
#[test]
fn leaving_number_commits_only_the_middle_mask_once() {
    for how in ["Tab", "Shift+Tab", "wheel", "outside", "layer", "Esc"] {
        check_mask_commit(how);
    }
}

#[test]
fn rapid_tab_after_click_keeps_the_first_typed_value() {
    check_mask_commit("rapid Tab");
}

fn check_mask_commit(how: &str) {
    let none = Modifiers::NONE;
    let mut m = Masks::new();
    bae_ui::clicks::split_passes(&m.h.ctx);
    let other = m.h.layer("solid");
    m.select(&[]);
    m.h.run(
        "attr.set",
        json!({"path":m.masks[1], "attr":"opacity", "value":Value::Float(83.)}),
    );
    m.h.painted_text = Some(Vec::new());
    let layer = m.h.layer.clone();
    super::reveal_keys::press_keys(&mut m.h, &mut m.tl, &[layer], "TT");
    m.h.frame(&mut m.tl, Vec::new(), none);
    let text = m.h.painted_text.as_ref().unwrap();
    let at = text
        .iter()
        .find(|(t, _)| t.starts_with("83"))
        .unwrap_or_else(|| panic!("middle opacity: {text:?}"))
        .1
        .center();
    if how == "rapid Tab" {
        // No idle pass between releasing the mouse and typing.
        m.h.click(&mut m.tl, at, none);
    } else {
        m.click(at);
        assert!(m.h.ctx.memory(|m| m.focused().is_some()), "{how}");
    }
    let leave = match how {
        "Tab" | "rapid Tab" => press(egui::Key::Tab),
        "Shift+Tab" => Event::Key {
            key: egui::Key::Tab,
            pressed: true,
            physical_key: None,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        },
        "Esc" => press(egui::Key::Escape),
        "wheel" => Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0., -900.),
            modifiers: none,
            phase: egui::TouchPhase::Move,
        },
        "layer" => button(bar_rect(&m.tl, &other).center(), true, none),
        _ => button(pos2(40., 720.), true, none),
    };
    let mut events = vec![Event::Text("37".into())];
    if let Event::PointerButton { pos, .. } = &leave {
        events.extend([
            Event::PointerMoved(*pos),
            button(*pos, true, none),
            button(*pos, false, none),
        ]);
    } else {
        events.push(leave);
    }
    let mut edits = 0;
    for input in std::iter::once(events).chain(std::iter::repeat_n(Vec::new(), 4)) {
        let r = m.h.frame(&mut m.tl, input, none);
        edits += r.invocations.len();
        m.h.apply(&r);
    }
    let opacity = |m: &Masks| {
        [0, 1, 2].map(|i| {
            query::sample_attr(&m.h.stage, &m.masks[i], "opacity", Time::ZERO)
                .unwrap()
                .as_f64()
                .unwrap()
        })
    };
    if how == "layer" {
        assert_eq!(m.h.session().lock().selected_layers, [other]);
    }
    if how != "Esc" {
        assert_eq!(
            opacity(&m),
            [100., 37., 100.],
            "unfinished mask edit on {how}"
        );
        assert_eq!(edits, 1, "{how}");
        m.undo();
    } else {
        assert_eq!(edits, 0);
    }
    assert_eq!(opacity(&m), [100., 83., 100.], "{how}");
}
