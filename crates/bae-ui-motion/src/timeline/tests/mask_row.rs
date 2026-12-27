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
