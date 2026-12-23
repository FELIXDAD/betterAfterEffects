//! Menus that open as system menus in small floating panel windows
//! (`bae_ui::native_menu`) list their system menu lines by hand: they must be
//! the drawn ones, with the same titles, order, greying and check marks.

use super::*;
use crate::timeline::columns::{Column, Columns};
use crate::timeline::menus;
use bae_ui::native_menu::top_lines;
use bae_ui::testing::{ctx_with_fonts, drawn_menu_lines};

/// The Parent & Link column's right-click list: None, then the layers, the
/// current parent checked and the layer itself greyed.
#[test]
fn parent_list_system_lines_are_the_drawn_ones() {
    let items = ["None", "1. Solid 1", "2. Solid 2", "3. Solid 3"];
    for (current, own) in [(0, 1), (2, 3), (3, 2)] {
        let ctx = ctx_with_fonts();
        let drawn = drawn_menu_lines(&ctx, |ui| {
            menus::parent_menu(ui, &items, current, own);
        });
        assert_eq!(drawn.len(), items.len());
        assert_eq!(
            top_lines(&menus::parent_menu_lines(&items, current, own)),
            drawn,
            "current {current}, own {own}"
        );
    }
}

/// A keyframe's right-click menu, for a keyframe that can rove and the only
/// one selected, then for the first of two selected (Previous / Following
/// and Rove greyed); and its Label submenu.
#[test]
fn keyframe_menu_system_lines_are_the_drawn_ones() {
    let mut h = H::new();
    h.keys(
        POS,
        &[
            (0.0, vec3(0.0, 0.0)),
            (1.0, vec3(300.0, 0.0)),
            (2.0, vec3(600.0, 0.0)),
        ],
    );
    let session = h.session();
    for (clicked, selected) in [
        (h.key(POS, 1.0), vec![h.key(POS, 1.0)]),
        (h.key(POS, 0.0), vec![h.key(POS, 0.0), h.key(POS, 2.0)]),
    ] {
        session.lock().selected_keys = selected;
        let mut requests = PanelRequests::default();
        let id = PanelId::new("timeline");
        let mut cx = PanelContext::new(
            &id,
            "timeline",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        let state = menus::KeyMenu::of(&h.stage, &session, &clicked);
        let lines = top_lines(&menus::key_menu_lines(&cx, &state));
        let ctx = ctx_with_fonts();
        let drawn = drawn_menu_lines(&ctx, |ui| {
            menus::key_menu(ui, &mut cx, &session, &clicked);
        });
        assert!(lines.iter().any(|l| l.label == "Rove Across Time"));
        assert_eq!(lines, drawn, "{clicked:?}");
    }
    for current in [0, 3] {
        let ctx = ctx_with_fonts();
        let drawn = drawn_menu_lines(&ctx, |ui| {
            menus::label_menu(ui, current, &mut None);
        });
        assert_eq!(top_lines(&menus::label_lines(current)), drawn);
    }
}

/// The column titles' right-click menu (Hide This for the column under the
/// pointer, greyed for Source Name and outside the titles) and its Columns
/// submenu (every column checked as shown, Source Name greyed).
#[test]
fn column_header_menu_system_lines_are_the_drawn_ones() {
    let mut cols = Columns::default();
    cols.toggle(Column::Comment);
    for target in [None, Some(Column::Name), Some(Column::Parent)] {
        let ctx = ctx_with_fonts();
        let lines = top_lines(&cols.header_menu_lines(target));
        let drawn = drawn_menu_lines(&ctx, |ui| cols.header_menu(ui, target));
        assert_eq!(lines, drawn, "{target:?}");
    }
    let ctx = ctx_with_fonts();
    let lines = top_lines(&cols.columns_lines());
    let drawn = drawn_menu_lines(&ctx, |ui| cols.columns_list(ui));
    assert_eq!(drawn.len(), Column::ALL.len());
    assert_eq!(lines, drawn);
}
