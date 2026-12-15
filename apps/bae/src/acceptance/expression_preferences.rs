use super::*;

#[test]
fn escape_discards_the_expression_draft_after_ime_input() {
    let mut h = gui();
    new_comp(&mut h);
    new_solid(&mut h);
    let path = h.state().layers()[0].clone();
    h.state_mut().workspace.focus_panel("timeline");
    key(&mut h, Modifiers::NONE, Key::P);
    h.state_mut().dispatch(Invocation::with_params(
        "attr.set_expressions",
        serde_json::json!({"items":[{"path":path,"attr":"transform:position","source":"transform.position"}]}),
    ));
    settle(&mut h);
    let field = find_text(&h, "transform.position").unwrap();
    click_at(&mut h, field.center());
    key(&mut h, Modifiers::COMMAND, Key::A);
    ime_compose(&mut h, &["ni", "ni hao"], "你好");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(find_text(&h, "你好\n").is_some());
    key(&mut h, Modifiers::NONE, Key::Escape);
    let expr = bae_motion::query::attr_spec(h.state().stage(), &path, "transform:position")
        .unwrap()
        .expression
        .as_ref()
        .unwrap();
    assert_eq!(expr.source, "transform.position");
    assert!(find_text(&h, "transform.position").is_some());
}

#[test]
fn expression_typing_honours_pairing_and_indentation_in_the_workbench() {
    let mut h = gui();
    new_comp(&mut h);
    new_solid(&mut h);
    let mut prefs = (*h.state().prefs.current()).clone();
    prefs.set("scripting_expressions.expr_auto_complete", false);
    prefs.set("scripting_expressions.expr_use_tabs", false);
    prefs.set("scripting_expressions.expr_tab_width", 3);
    h.state().prefs.set(prefs.clone()).unwrap();
    let path = h.state().layers()[0].clone();
    h.state_mut().workspace.focus_panel("timeline");
    key(&mut h, Modifiers::NONE, Key::P);
    h.state_mut().dispatch(Invocation::with_params(
        "attr.set_expressions",
        serde_json::json!({"items":[{"path":path,"attr":"transform:position","source":"value"}]}),
    ));
    settle(&mut h);
    let field = find_text(&h, "value").unwrap();
    click_at(&mut h, field.center());
    let (mods, a) = cmd(Key::A);
    key(&mut h, mods, a);
    type_text(&mut h, "{");
    assert!(find_text(&h, "{}").is_some());
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(find_text(&h, "{\n   \n}").is_some());
    key(&mut h, Modifiers::NONE, Key::Backspace);
    assert!(find_text(&h, "{\n\n}").is_some());
    key(&mut h, Modifiers::NONE, Key::Tab);
    send(&mut h, Event::Paste("[".into()));
    settle(&mut h);
    assert!(find_text(&h, "{\n   [\n}").is_some());
    key(&mut h, mods, a);
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(find_text(&h, "   {\n      [\n   }").is_some());
    key(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(find_text(&h, "{\n   [\n}").is_some());
    prefs.set("scripting_expressions.expr_use_tabs", true);
    prefs.set("scripting_expressions.expr_auto_insert_braces", false);
    h.state().prefs.set(prefs).unwrap();
    settle(&mut h);
    key(&mut h, mods, a);
    type_text(&mut h, "[");
    key(&mut h, Modifiers::NONE, Key::Tab);
    type_text(&mut h, "值");
    assert!(find_text(&h, "[\t值").is_some());
}

#[test]
fn timeline_shows_the_evaluated_expression_error_inline() {
    let mut h = gui();
    new_comp(&mut h);
    new_solid(&mut h);
    let path = h.state().layers()[0].clone();
    h.state_mut().workspace.focus_panel("timeline");
    key(&mut h, Modifiers::NONE, Key::P);
    h.state_mut().dispatch(Invocation::with_params(
        "attr.set_expressions",
        serde_json::json!({"items":[{"path":path,"attr":"transform:position","source":"missingInlineValue + 1"}]}),
    ));
    for enabled in [true, false, true] {
        let mut p = (*h.state().prefs.current()).clone();
        p.set(
            "scripting_expressions.show_expression_error_warning_banner",
            false,
        );
        p.set("scripting_expressions.expr_inline_errors", enabled);
        h.state().prefs.set(p).unwrap();
        settle(&mut h);
        let msg = h
            .state()
            .session()
            .lock()
            .expr_errors
            .iter()
            .find(|e| e.prim == path && e.attr == "transform:position")
            .expect("the viewer evaluated the invalid expression")
            .message
            .clone();
        assert_eq!(
            find_text(&h, msg.lines().next().unwrap()).is_some(),
            enabled,
            "{msg}"
        );
    }
}

#[test]
fn expression_gutter_and_guides_follow_preferences_in_the_timeline() {
    let mut h = gui();
    new_comp(&mut h);
    new_solid(&mut h);
    let path = h.state().layers()[0].clone();
    h.state_mut().workspace.focus_panel("timeline");
    key(&mut h, Modifiers::NONE, Key::P);
    h.state_mut().dispatch(Invocation::with_params(
        "attr.set_expressions",
        serde_json::json!({
            "items":[{"path":path,"attr":"transform:position","source":"var x = 1;\n    [x, x]"}]
        }),
    ));
    let numbers = egui::Color32::from_rgb(0xc7, 0x14, 0xad);
    let guides = egui::Color32::from_rgb(0x11, 0xa6, 0xb2);
    for on in [true, false] {
        let mut prefs = (*h.state().prefs.current()).clone();
        prefs.set("scripting_expressions.expr_color_line_numbers", "#c714ad");
        prefs.set("scripting_expressions.expr_color_indent_guides", "#11a6b2");
        prefs.set("scripting_expressions.expr_show_line_numbers", on);
        prefs.set("scripting_expressions.expr_show_indent_guides", on);
        h.state().prefs.set(prefs).unwrap();
        settle(&mut h);
        for number in ["1", "2"] {
            assert_eq!(h.output().shapes.iter().any(|s| matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text() == number && t.galley.job.sections.iter().any(|s| s.format.color == numbers)
            )), on, "line {number}");
        }
        assert_eq!(
            h.output().shapes.iter().any(|s| matches!(&s.shape,
                egui::Shape::LineSegment { stroke, .. } if stroke.color == guides
            )),
            on,
            "indent guide"
        );
    }
}

#[test]
fn expression_syntax_and_brace_colors_reach_the_timeline_text() {
    let mut h = gui();
    new_comp(&mut h);
    new_solid(&mut h);
    let layer = h.state().layers()[0].clone();
    h.state_mut().workspace.focus_panel("timeline");
    key(&mut h, Modifiers::NONE, Key::P);
    let source = "var 字 = 'x'; // ]\nvalue + [2,2]";
    h.state_mut().dispatch(Invocation::with_params(
        "attr.set_expressions",
        serde_json::json!({"items":[{"path":layer,"attr":"transform:position","source":source}]}),
    ));
    let mut prefs = (*h.state().prefs.current()).clone();
    prefs.set("scripting_expressions.expr_color_correct_braces", "#010203");
    h.state().prefs.set(prefs.clone()).unwrap();
    settle(&mut h);
    let field = find_text(&h, source).unwrap();
    click_at(&mut h, field.center());
    key(&mut h, Modifiers::CTRL, Key::End);
    settle(&mut h);
    let sections = |h: &Ui| {
        h.output()
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == source => Some(
                    t.galley
                        .job
                        .sections
                        .iter()
                        .map(|s| {
                            (
                                source[usize::from(s.byte_range.start)
                                    ..usize::from(s.byte_range.end)]
                                    .to_owned(),
                                s.format.color,
                            )
                        })
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .expect("timeline expression text")
    };
    let runs = sections(&h);
    for (token, key) in [
        ("var", "keywords"),
        ("字", "identifiers"),
        ("=", "operators"),
        ("'x'", "strings"),
        ("// ]", "comments"),
        ("2", "numbers"),
    ] {
        let [r, g, b] = prefs.color(&format!("scripting_expressions.expr_color_{key}"));
        assert!(
            runs.contains(&(token.to_owned(), egui::Color32::from_rgb(r, g, b))),
            "{token}: {runs:?}"
        );
    }
    let matched = egui::Color32::from_rgb(1, 2, 3);
    for token in ["[", "]"] {
        assert!(runs.contains(&(token.into(), matched)), "{runs:?}");
    }
    prefs.set(
        "scripting_expressions.expr_highlight_matching_braces",
        false,
    );
    h.state().prefs.set(prefs.clone()).unwrap();
    settle(&mut h);
    assert!(sections(&h).iter().all(|(_, c)| *c != matched));
    prefs.set("scripting_expressions.expr_syntax_highlighting", false);
    h.state().prefs.set(prefs).unwrap();
    settle(&mut h);
    assert_eq!(sections(&h).len(), 1);
}

#[test]
fn settings_sample_folds_and_restores_its_expression() {
    use egui_kittest::kittest::Queryable as _;
    let mut h = gui();
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui::settings::ACTION,
        serde_json::json!({"page":"scripting_expressions"}),
    ));
    settle(&mut h);
    let sample = |h: &Ui| {
        h.output().shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().starts_with("function offset()") => {
                Some(t.galley.text().to_owned())
            }
            _ => None,
        })
    };
    let full = sample(&h).expect("visible expression sample");
    assert!(full.contains("wiggle("));
    h.get_by_label("Collapse").click_accesskit();
    settle(&mut h);
    assert!(sample(&h).unwrap().contains("…"));
    h.get_by_label("Expand").click_accesskit();
    settle(&mut h);
    assert_eq!(sample(&h), Some(full));
}

#[test]
fn expression_themes_save_and_delete_through_preferences() {
    use egui_kittest::kittest::Queryable as _;

    let mut h = gui();
    let open = |h: &mut Ui| {
        h.state_mut()
            .workspace
            .show_settings(Some("scripting_expressions"));
        settle(h);
    };
    open(&mut h);
    h.get_by_label("Save Theme").click_accesskit();
    settle(&mut h);
    h.get_by_label("Theme name").click();
    type_text(&mut h, "Studio");
    h.get_by_label("Save").click();
    settle(&mut h);
    h.get_by_label("OK").click();
    settle(&mut h);
    assert_eq!(
        h.state().prefs.current().selected_expression_theme(),
        Some("Studio")
    );
    for commit in [false, true] {
        open(&mut h);
        h.get_by_label("Delete Theme").click_accesskit();
        settle(&mut h);
        h.get_by_label(if commit { "OK" } else { "Cancel" }).click();
        settle(&mut h);
        assert_eq!(
            h.state().prefs.current().saved_expression_themes().count(),
            usize::from(!commit)
        );
    }
}
