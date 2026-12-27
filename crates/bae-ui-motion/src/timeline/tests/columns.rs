//! Columns.

use super::*;

#[test]
fn saved_pane_switches_survive_column_layout_upgrade() {
    use crate::timeline::Column::{Modes, Parent, Switches};
    let old = json!({"switches": false, "modes": true, "parent": false, "zoom": 0.75});
    let upgraded = TimelinePanel::from_state(Some(&old));
    let visibility = |tl: &TimelinePanel| [Switches, Modes, Parent].map(|c| tl.column_visible(c));
    assert_eq!(visibility(&upgraded), [false, true, false]);
    let saved = upgraded.save_state().unwrap();
    assert_eq!(saved["zoom"], 0.75);
    assert!(saved.get("switches").is_none());
    let mut mixed = json!({"switches": true, "modes": false, "parent": true, "zoom": 0.75});
    mixed["columns"] = saved["columns"].clone();
    let restored = TimelinePanel::from_state(Some(&mixed));
    assert_eq!(visibility(&restored), visibility(&upgraded));
    assert_eq!(restored.save_state(), Some(saved));
}

#[test]
fn resizing_the_outline_preserves_rename_focus_and_only_requests_visible_timings() {
    use crate::timeline::Column;
    let mut h = H::new();
    let layer = h.layer.clone();
    let name = query::display_name_of(&h.stage, &layer);
    let mut state = TimelinePanel::default().save_state().unwrap();
    state["columns"]["layer_names"] = json!(true);
    for column in [Column::Stretch, Column::RenderTime] {
        state["columns"]["shown"][column as usize] = json!(true);
    }
    let mut tl = TimelinePanel::from_state(Some(&state));
    h.painted_text = Some(Vec::new());
    h.session()
        .lock()
        .layer_times
        .insert(layer.clone(), std::time::Duration::from_micros(1250));
    h.frame(&mut tl, vec![], Modifiers::NONE);
    let painted = |h: &H, text: &str| {
        h.painted_text
            .as_ref()
            .unwrap()
            .iter()
            .any(|(s, _)| s == text)
    };
    assert!(painted(&h, &format!("[{name}]")));
    assert!(painted(&h, "100.0%"));
    assert!(painted(&h, &format!("1.25 {}", bae_ui::tr("ms"))));
    assert!(h.session().lock().timing_column_frame.is_some());

    tl.start_rename(layer.clone(), &name);
    h.frame(&mut tl, vec![], Modifiers::NONE);
    let focus = h.ctx.memory(|m| m.focused()).expect("rename field");
    h.width = 540.0;
    h.frame(&mut tl, vec![], Modifiers::NONE);
    assert_eq!(h.ctx.memory(|m| m.focused()), Some(focus));
    assert!(h.session().lock().timing_column_frame.is_none());
    h.width = 1280.0;
    h.frame(&mut tl, vec![Event::Text("Title".into())], Modifiers::NONE);
    let r = h.frame(&mut tl, vec![press(egui::Key::Enter)], Modifiers::NONE);
    h.apply(&r);
    h.frame(&mut tl, vec![], Modifiers::NONE);
    assert!(painted(&h, "Title"));
    assert_eq!(query::display_name_of(&h.stage, &layer), "Title");
}

#[test]
fn column_menu_shows_the_actual_out_frame_and_header_drag_changes_layout() {
    let mut h = H::new();
    let layer = h.layer.clone();
    h.run(
        "layer.trim",
        json!({"layers":[layer],"out_point":Time::from_seconds(3.0)}),
    );
    let mut tl = h.bars();
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let locate = |h: &H, label: &str| {
        h.painted_text
            .as_ref()
            .unwrap()
            .iter()
            .rev()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("missing {label} in {:?}", h.painted_text))
            .1
            .center()
    };
    let header = locate(&h, bae_ui::tr("Source Name"));
    let right = |down| Event::PointerButton {
        pos: header,
        button: PointerButton::Secondary,
        pressed: down,
        modifiers: Modifiers::NONE,
    };
    h.frame(
        &mut tl,
        vec![Event::PointerMoved(header), right(true)],
        Modifiers::NONE,
    );
    h.frame(&mut tl, vec![right(false)], Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let menu = locate(&h, bae_ui::tr("Columns"));
    h.frame(&mut tl, vec![Event::PointerMoved(menu)], Modifiers::NONE);
    for _ in 0..22 {
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    }
    let out = locate(&h, bae_ui::tr("Out"));
    h.click(&mut tl, out, Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert!(tl.column_visible(crate::timeline::Column::Out));
    let cell = locate(&h, "0:00:02:29");
    let prev = tl.last_axis.unwrap().left;
    let divider = pos2(prev - 2.0, header.y);
    h.drag(&mut tl, divider, divider + vec2(36.0, 0.0), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert!((tl.last_axis.unwrap().left - prev - 36.0).abs() < 1.0);
    assert!((locate(&h, "0:00:02:29").x - cell.x).abs() < 1.0);
    // Narrow just the outline, then move its scrollbar: the ruler and bars stay put.
    let boundary = tl.last_axis.unwrap().left;
    let split = pos2(boundary - 1.0, 340.0);
    h.drag(&mut tl, split, split - vec2(190.0, 0.0), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let axis = tl.last_axis.unwrap();
    assert!((axis.left - boundary + 190.0).abs() < 1.0);
    let bar = tl.last_bars.clone();
    let before = locate(&h, bae_ui::tr("Source Name")).x;
    let thumb = pos2(36.0, 796.0);
    h.drag(&mut tl, thumb, thumb + vec2(52.0, 0.0), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert_eq!(tl.last_axis.unwrap().left, axis.left);
    assert_eq!(tl.last_bars, bar);
    assert!(locate(&h, bae_ui::tr("Source Name")).x < before - 40.0);
    let saved = tl.save_state().unwrap();
    let restored = TimelinePanel::from_state(Some(&saved));
    assert_eq!(restored.save_state(), Some(saved));
}

/// #459: the bottom-left buttons show and hide the Layer Switches, Transfer
/// Controls, In/Out/Duration/Stretch and Render Time panes (AE).
#[test]
fn bottom_left_pane_buttons_toggle_their_columns() {
    use crate::timeline::Column::{Duration, In, Modes, Out, RenderTime, Stretch, Switches};
    let mut h = H::new();
    let mut tl = h.bars();
    let panes: [&[crate::timeline::Column]; 4] = [
        &[Switches],
        &[Modes],
        &[In, Out, Duration, Stretch],
        &[RenderTime],
    ];
    for (i, cols) in panes.into_iter().enumerate() {
        let before: Vec<bool> = cols.iter().map(|c| tl.column_visible(*c)).collect();
        let at = tl.last_panes[i].expect("pane button drawn").center();
        h.click(&mut tl, at, Modifiers::NONE);
        let after: Vec<bool> = cols.iter().map(|c| tl.column_visible(*c)).collect();
        let shown = !before.iter().any(|v| *v);
        assert!(
            after.iter().all(|v| *v == shown),
            "pane {i}: {before:?} -> {after:?}"
        );
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
        let at = tl.last_panes[i].expect("pane button drawn").center();
        h.click(&mut tl, at, Modifiers::NONE);
        assert!(
            cols.iter().all(|c| tl.column_visible(*c) == !shown),
            "pane {i} toggles back"
        );
    }
}

/// AE: Alt-click the In or Out number moves the layer there; Cmd/Ctrl-click
/// stretches it so that point lands on the current time.
#[test]
fn alt_and_cmd_click_on_in_out_move_and_stretch_to_the_current_time() {
    let mut h = H::new();
    let mut tl = h.bars();
    let at = tl.last_panes[2].expect("In/Out pane button").center();
    h.click(&mut tl, at, Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let layer = h.layer.clone();
    let info = bae_motion::query::comp_info(&h.stage, &h.comp).unwrap();
    let frame = info.frame_duration();
    let timing = |h: &H| bae_motion::query::layer_timing(&h.stage, &layer);
    let before = timing(&h);
    h.session().lock().set_time(&info, Time::from_seconds(1.0));
    let cells = |tl: &TimelinePanel| {
        let (_, i, o) = tl
            .last_in_out
            .iter()
            .find(|(p, ..)| *p == layer)
            .cloned()
            .unwrap();
        (i.center(), o.center())
    };
    let (in_cell, _) = cells(&tl);
    let r = h.click(&mut tl, in_cell, Modifiers::ALT);
    h.apply(&r);
    let moved = timing(&h);
    assert_eq!(moved.in_point, Time::from_seconds(1.0));
    assert_eq!(moved.stretch, before.stretch);

    h.session().lock().set_time(&info, Time::from_seconds(2.0));
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let (_, out_cell) = cells(&tl);
    let r = h.click(&mut tl, out_cell, Modifiers::COMMAND);
    h.apply(&r);
    let stretched = timing(&h);
    assert_eq!(stretched.in_point, Time::from_seconds(1.0));
    assert_eq!(stretched.out_point, Time::from_seconds(2.0) + frame);
    assert_ne!(stretched.stretch, before.stretch);
}

/// AE: click the current time, type "+20" (frames on) or "300" (3:00), Enter.
#[test]
fn clicking_the_current_time_lets_you_type_a_time() {
    let mut h = H::new();
    let mut tl = h.bars();
    let info = query::comp_info(&h.stage, &h.comp).unwrap();
    let now = |h: &H| h.session().lock().time(&h.comp);
    let display = pos2(40.0, 12.0);
    for (typed, want) in [
        ("+20", info.frame_rate.frame_to_time(20)),
        ("300", Time::from_seconds(3.0)),
        ("-1", Time::from_seconds(3.0) - info.frame_duration()),
    ] {
        h.click(&mut tl, display, Modifiers::NONE);
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
        assert!(
            h.ctx.memory(|m| m.focused()).is_some(),
            "the time is a field"
        );
        h.frame(&mut tl, vec![Event::Text(typed.into())], Modifiers::NONE);
        h.frame(&mut tl, vec![press(egui::Key::Enter)], Modifiers::NONE);
        assert_eq!(now(&h), want, "{typed}");
    }
    // Esc leaves the time as it was.
    h.click(&mut tl, display, Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, vec![Event::Text("0".into())], Modifiers::NONE);
    h.frame(&mut tl, vec![press(egui::Key::Escape)], Modifiers::NONE);
    assert_eq!(now(&h), Time::from_seconds(3.0) - info.frame_duration());
}

/// AE: the values keep their place, a name that is too long for the room before them is cut
/// off: also of groups in groups, and with the name column as narrow as it gets.
#[test]
fn names_never_reach_into_the_values() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let shape = path(&h.run("layer.create", json!({"comp": comp, "kind": "shape"}))["path"]);
    let mut tl = TimelinePanel::default();
    let mut open = |id: String| tl.expanded.insert(id);
    open(shape.to_string());
    open(format!("{shape}#contents"));
    let mut target = shape;
    for item in ["group"; 8].into_iter().chain(["gradient_fill"]) {
        h.run("shape.add_item", json!({"targets": [target], "item": item}));
        let made = h.stage.children(&target.child("contents").unwrap());
        target = made[0].clone();
        open(crate::session::group_id(&target).unwrap());
    }
    h.width = 1600.0;
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let text = |h: &H, what: &str| {
        let all = h.painted_text.as_ref().unwrap().iter();
        let found = all.filter(|(s, _)| s == bae_ui::tr(what)).map(|(_, r)| *r);
        found.collect::<Vec<Rect>>()
    };
    // (The values of the fill, eight groups deep.)
    let end = text(&h, "Edit Gradient...")[0].left();
    let check = |h: &H, end: f32, when: &str| {
        let all = h.painted_text.as_ref().unwrap();
        let fill = text(h, "Edit Gradient...")[0].center().y;
        let footer = text(h, "Frame Render Time:")[0].top();
        let rows = (all.iter()).filter(|(_, r)| (fill - 200.0..footer).contains(&r.center().y));
        let names: Vec<_> = rows.filter(|(_, r)| r.left() < end - 4.0).collect();
        assert!(names.len() > 12, "{when}: {names:?}");
        for (name, r) in names {
            assert!(r.right() <= end, "{when}: {name:?} to {}, {end}", r.right());
        }
    };
    check(&h, end, "as wide as it comes");
    // As narrow as it gets: the divider after the name column.
    let header = text(&h, "Source Name")[0];
    let divider = pos2(end - 2.0, header.center().y);
    for x in [divider.x, divider.x - 1.0, divider.x + 1.0, divider.x + 2.0] {
        let from = pos2(x, divider.y);
        h.drag(&mut tl, from, from - vec2(300.0, 0.0), Modifiers::NONE);
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
        let now = text(&h, "Edit Gradient...")[0].left();
        if now < end - 50.0 {
            return check(&h, now, "as narrow as it gets");
        }
    }
    panic!("the name column did not get narrower");
}
