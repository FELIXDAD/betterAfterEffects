//! Expressions: add, pick whip, multi-line edit, the language menu, editor preferences, expression commands.

use super::*;

#[test]
fn expression_fields_use_the_expression_editor_preferences() {
    let mut resources = Resources::new();
    let (font, text, bg) = crate::common::expression_style(&resources);
    assert_eq!(font.size, 12.0, "AE default without preferences");
    assert_eq!(bg, egui::Color32::from_rgb(0x1d, 0x1d, 0x1d));
    let mut prefs = bae_prefs::Preferences::default();
    prefs.set(bae_prefs::keys::EXPR_FONT_SIZE, 20);
    prefs.set("scripting_expressions.expr_color_default", "#ff0000");
    resources.insert(std::sync::Arc::new(bae_prefs::PrefsStore::new(prefs)));
    let (font, text2, _) = crate::common::expression_style(&resources);
    assert_eq!(font.size, 20.0);
    assert_ne!(text, text2);
    assert_eq!(text2, egui::Color32::from_rgb(0xff, 0, 0));
}

#[test]
fn expressions_add_pick_whip_switch_and_multiline_edit() {
    use crate::actions::ids;
    let mut h = H::new();
    h.keys(ROT, &[(0.0, float(0.0)), (1.0, float(90.0))]);
    let layer = h.layer.clone();
    let expr = |h: &H| {
        query::attr_spec(&h.stage, &layer, POS)
            .and_then(|s| s.expression.clone())
            .map(|e| (e.source, e.enabled))
    };
    // Animation > Add Expression on the selected Position: AE's default text.
    h.session().lock().selected_props = vec![(layer.clone(), POS.to_owned())];
    let mut tl = h.bars();
    let r = h.action(&mut tl, Invocation::new(ids::ADD_EXPRESSION));
    h.apply(&r);
    assert_eq!(expr(&h), Some(("transform.position".into(), true)));
    // Pick whip onto Rotation (one value into two): AE's temp spread.
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let row = |tl: &TimelinePanel| tl.last_expr.iter().find(|e| e.1 == POS).cloned().unwrap();
    let (_, _, _, whip) = row(&tl);
    let rot = bar_key(&tl, &h.key(ROT, 1.0));
    let r = h.drag(&mut tl, whip, rot, Modifiers::NONE);
    h.apply(&r);
    assert_eq!(
        expr(&h),
        Some(("temp = transform.rotation;\n[temp, temp]".into(), true))
    );
    // Two lines: the expression takes two rows, Rotation moves down one.
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let rot2 = bar_key(&tl, &h.key(ROT, 1.0));
    assert!(rot2.y > rot.y + 10.0, "{rot:?} {rot2:?}");
    let mut prefs = bae_prefs::Preferences::default();
    prefs.set(
        "scripting_expressions.write_expression_pick_whip_in_plain_english",
        false,
    );
    h.resources
        .insert(std::sync::Arc::new(bae_prefs::PrefsStore::new(prefs)));
    let edit_y = row(&tl).2.y;
    let field = pos2(tl.last_axis.unwrap().left + 50.0, edit_y);
    h.click(&mut tl, field, Modifiers::NONE);
    h.frame(
        &mut tl,
        vec![Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: cmd(),
        }],
        cmd(),
    );
    let (_, _, _, whip) = row(&tl);
    let r = h.drag(&mut tl, whip, rot2, Modifiers::NONE);
    h.apply(&r);
    let expected = format!(
        "temp = thisLayer(\"{}\")(\"{}\");\n[temp, temp]",
        bae_ui::tr("Transform"),
        bae_ui::tr("Rotation")
    );
    assert_eq!(expr(&h), Some((expected, true)));
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    // The = switch disables it.
    let (_, _, eq, _) = row(&tl);
    let r = h.click(&mut tl, eq, Modifiers::NONE);
    h.apply(&r);
    assert_eq!(expr(&h).map(|e| e.1), Some(false));
    // Edit: Return adds a line, keypad Enter ends editing (one step).
    let field = pos2(tl.last_axis.unwrap().left + 60.0, eq.y);
    h.click(&mut tl, field, Modifiers::NONE);
    h.frame(
        &mut tl,
        vec![
            Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: cmd(),
            },
            Event::Text("30".into()),
        ],
        Modifiers::NONE,
    );
    h.frame(
        &mut tl,
        vec![press(egui::Key::Enter), Event::Text("+ 1".into())],
        Modifiers::NONE,
    );
    let r = h.frame(&mut tl, vec![pad_enter()], Modifiers::NONE);
    h.apply(&r);
    assert_eq!(expr(&h), Some(("30\n+ 1".into(), false)));
    // Alt+Shift+= again removes it; undo brings it back.
    let r = h.action(&mut tl, Invocation::new(ids::ADD_EXPRESSION));
    h.apply(&r);
    assert_eq!(expr(&h), None);
    h.undo();
    assert_eq!(expr(&h), Some(("30\n+ 1".into(), false)));
}

#[test]
fn typing_and_accepting_an_expression_completion_edits_the_draft() {
    let mut h = H::new();
    let layer = h.layer.clone();
    h.session().lock().selected_props = vec![(layer.clone(), POS.to_owned())];
    let mut tl = h.bars();
    let action = h.action(
        &mut tl,
        Invocation::new(crate::actions::ids::ADD_EXPRESSION),
    );
    h.apply(&action);
    h.frame(&mut tl, vec![], Modifiers::NONE);
    let eq = tl.last_expr.iter().find(|e| e.1 == POS).unwrap().2;
    let field = pos2(tl.last_axis.unwrap().left + 50.0, eq.y);
    h.click(&mut tl, field, Modifiers::NONE);
    h.frame(
        &mut tl,
        vec![
            Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: cmd(),
            },
            Event::Text("wig".into()),
        ],
        Modifiers::NONE,
    );
    assert_eq!(tl.expr_edit.as_ref().map(|e| e.2.as_str()), Some("wig"));
    h.frame(&mut tl, vec![press(egui::Key::Tab)], Modifiers::NONE);
    assert_eq!(
        tl.expr_edit.as_ref().map(|e| e.2.as_str()),
        Some("wiggle()")
    );
    h.frame(&mut tl, vec![Event::Text("2, 10".into())], Modifiers::NONE);
    assert_eq!(
        tl.expr_edit.as_ref().map(|e| e.2.as_str()),
        Some("wiggle(2, 10)")
    );
    // The first Escape dismisses the signature, the second cancels the draft.
    let r = h.frame(&mut tl, vec![press(egui::Key::Escape)], Modifiers::NONE);
    assert!(r.invocations.is_empty());
    assert_eq!(
        tl.expr_edit.as_ref().map(|e| e.2.as_str()),
        Some("wiggle(2, 10)")
    );
    let r = h.frame(&mut tl, vec![press(egui::Key::Escape)], Modifiers::NONE);
    assert!(tl.expr_edit.is_none());
    assert!(r.invocations.is_empty());
    assert_eq!(
        query::attr_spec(&h.stage, &layer, POS)
            .unwrap()
            .expression
            .as_ref()
            .unwrap()
            .source,
        "transform.position"
    );
}

/// The keys alone, as in AE: the list opens with its first line chosen, Enter
/// writes it, the arrows choose another, Escape closes the list and not the
/// field, and without a list Enter is a new line.
#[test]
fn the_completion_of_an_expression_needs_no_mouse() {
    use egui::Key;
    let mut h = H::new();
    let layer = h.layer.clone();
    h.session().lock().selected_props = vec![(layer.clone(), POS.to_owned())];
    let mut tl = h.bars();
    let action = h.action(
        &mut tl,
        Invocation::new(crate::actions::ids::ADD_EXPRESSION),
    );
    h.apply(&action);
    h.frame(&mut tl, vec![], Modifiers::NONE);
    h.frame(&mut tl, vec![], Modifiers::NONE);
    let all = || Event::Key {
        key: Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: cmd(),
    };
    let draft = |tl: &TimelinePanel| tl.expr_edit.as_ref().unwrap().2.clone();
    // Each step a frame of its own, as a hand is slower than a frame.
    let mut write = |tl: &mut TimelinePanel, steps: Vec<Event>| {
        h.frame(tl, vec![all()], Modifiers::NONE);
        for step in steps {
            let r = h.frame(tl, vec![step], Modifiers::NONE);
            assert!(r.invocations.is_empty(), "still writing");
            h.time += 0.05;
        }
        h.frame(tl, vec![], Modifiers::NONE);
        draft(tl)
    };
    let text = |t: &str| Event::Text(t.into());
    let undo = || Event::Key {
        key: Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: cmd(),
    };
    let enter = || press(Key::Enter);
    assert_eq!(
        write(&mut tl, vec![text("wig"), enter(), text("2, 10")]),
        "wiggle(2, 10)"
    );
    assert_eq!(
        write(&mut tl, vec![text("loop"), press(Key::ArrowDown), enter()]),
        "loopInDuration()"
    );
    assert_eq!(
        write(&mut tl, vec![text("thisC"), enter(), text(".width")]),
        "thisComp.width"
    );
    // One Ctrl+Z takes back what the list wrote, and only that.
    assert_eq!(
        write(&mut tl, vec![text("loopO"), enter(), undo()]),
        "loopO"
    );
    // Escape: the list is gone, the field is not.
    assert_eq!(
        write(
            &mut tl,
            vec![text("wig"), press(Key::Escape), enter(), text("1")]
        ),
        "wig\n1"
    );
    // A cursor that was moved finds no list.
    assert_eq!(
        write(
            &mut tl,
            vec![
                text("wig"),
                press(Key::ArrowLeft),
                press(Key::ArrowRight),
                enter(),
                text("1")
            ]
        ),
        "wig\n1"
    );
    // The whole word: Enter closes the list, the next is a new line.
    assert_eq!(
        write(&mut tl, vec![text("time"), enter(), enter(), text("1")]),
        "time\n1"
    );
    // The keypad's Enter is the list's while there is one.
    assert_eq!(write(&mut tl, vec![text("wig"), pad_enter()]), "wiggle()");
    // No list after a number, nor in a comment.
    assert_eq!(
        write(&mut tl, vec![text("1 +"), enter(), text("2")]),
        "1 +\n2"
    );
    assert_eq!(
        write(&mut tl, vec![text("// wig"), enter(), text("2")]),
        "// wig\n2"
    );
    // An input method at work has the keys to itself.
    let preedit = |t: &str| {
        Event::Ime(egui::ImeEvent::Preedit {
            text: t.into(),
            active_range_chars: None,
        })
    };
    let commit = Event::Ime(egui::ImeEvent::Commit("wig".into()));
    assert_eq!(
        write(
            &mut tl,
            vec![preedit("wi"), preedit("wig"), commit, enter()]
        ),
        "wiggle()"
    );
}

/// The list goes along with the choice, and leaves the line that is written free.
#[test]
fn the_list_of_a_completion_follows_the_choice_and_covers_no_line() {
    let mut h = H::new();
    let layer = h.layer.clone();
    h.session().lock().selected_props = vec![(layer.clone(), POS.to_owned())];
    let mut tl = h.bars();
    let action = h.action(
        &mut tl,
        Invocation::new(crate::actions::ids::ADD_EXPRESSION),
    );
    h.apply(&action);
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, vec![], Modifiers::NONE);
    h.frame(&mut tl, vec![], Modifiers::NONE);
    h.frame(&mut tl, vec![Event::Text("t".into())], Modifiers::NONE);
    for _ in 0..4 {
        h.frame(&mut tl, vec![], Modifiers::NONE);
    }
    let at = |h: &H, what: &str| {
        let text = h.painted_text.as_ref().unwrap();
        text.iter().find(|(t, _)| t == what).map(|(_, r)| *r)
    };
    let line = at(&h, "t").expect("what is written");
    let first = at(&h, "tan").expect("the first line of the list");
    assert!(!first.intersects(line), "{first:?} {line:?}");
    for _ in 0..12 {
        h.frame(&mut tl, vec![press(egui::Key::ArrowDown)], Modifiers::NONE);
    }
    for _ in 0..30 {
        h.frame(&mut tl, vec![], Modifiers::NONE);
    }
    let moved = at(&h, "tan").is_none_or(|r| r.top() < first.top() - 20.0);
    assert!(moved, "the list has scrolled");
}

#[test]
fn escape_cancels_graph_expression_but_clicking_away_commits() {
    let mut h = H::new();
    let layer = h.layer.clone();
    h.run(
        "attr.set_expression",
        json!({"path": layer, "attr": POS, "source": "value"}),
    );
    let mut tl = h.graph();
    h.session().lock().selected_props = vec![(layer.clone(), POS.to_owned())];
    tl.graph.settings.show_expression_editor = true;
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, vec![], Modifiers::NONE);
    let field = h
        .painted_text
        .as_ref()
        .unwrap()
        .iter()
        .find(|(s, _)| s == "value")
        .unwrap()
        .1
        .center();
    let edit = |h: &mut H, tl: &mut TimelinePanel| {
        h.click(tl, field, Modifiers::NONE);
        h.frame(tl, vec![Event::Text("1".into())], Modifiers::NONE);
        assert!(h.ctx.text_edit_focused());
    };
    edit(&mut h, &mut tl);
    let r = h.frame(&mut tl, vec![press(egui::Key::Escape)], Modifiers::NONE);
    assert!(r.invocations.is_empty());
    assert!(!h.ctx.text_edit_focused());
    edit(&mut h, &mut tl);
    let r = h.click(&mut tl, field - vec2(0.0, 60.0), Modifiers::NONE);
    assert!(r.invocations.iter().any(|i| i.id == "attr.set_expression"));
}

#[test]
fn pick_whip_references_follow_ae() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let a = h.layer.clone();
    let b = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let name = query::display_name_of(&h.stage, &b);
    let r = |from: &PrimPath, to: &PrimPath, attr: Option<&str>| {
        crate::expr::reference(&h.stage, from, to, attr).unwrap()
    };
    assert_eq!(r(&a, &a, Some(ROT)), "transform.rotation");
    assert_eq!(
        r(&a, &b, Some(POS)),
        format!("thisComp.layer(\"{name}\").transform.position")
    );
    assert_eq!(r(&a, &b, None), format!("thisComp.layer(\"{name}\")"));
    assert_eq!(r(&a, &a, None), "thisLayer");
    // Onto an effect's row: the effect as a whole.
    let folder = b.child("effects").unwrap();
    h.run(
        "prim.create",
        json!({"path": folder, "prim_type": "Folder"}),
    );
    let blur = folder.child("Gaussian_Blur").unwrap();
    h.run("prim.create", json!({"path": blur, "prim_type": "Effect"}));
    h.run(
        "attr.set",
        json!({"path": blur, "attr": "name", "value": {"type": "string", "value": "Gaussian Blur"}}),
    );
    let r = |from: &PrimPath, to: &PrimPath, attr: Option<&str>| {
        crate::expr::reference(&h.stage, from, to, attr).unwrap()
    };
    assert_eq!(
        r(&a, &blur, None),
        format!("thisComp.layer(\"{name}\").effect(\"Gaussian Blur\")")
    );
    assert_eq!(r(&b, &blur, None), "effect(\"Gaussian Blur\")");
    assert_eq!(
        crate::expr::default_expression(&h.stage, &a, "transform:opacity"),
        "transform.opacity"
    );
}

#[test]
fn expression_language_menu_groups_follow_ae() {
    let groups = crate::expr_menu::groups();
    let names: Vec<&str> = groups.iter().map(|(n, _)| *n).collect();
    assert_eq!(
        names,
        [
            "Global",
            "Vector Math",
            "Random Numbers",
            "Interpolation",
            "Color Conversion",
            "Other Math",
            "JavaScript Math",
            "Comp",
            "Footage",
            "Layer",
            "Camera",
            "Light",
            "Effect",
            "Path Property",
            "Property",
            "Key",
            "MarkerKey",
            "Project",
            "Text",
        ]
    );
    for done in [
        "Global",
        "Random Numbers",
        "Interpolation",
        "Comp",
        "Layer",
        "Property",
    ] {
        assert!(groups.iter().any(|(n, c)| *n == done && *c > 0), "{done}");
    }
    // Pressing the menu button while editing keeps the field's selection: the
    // item replaces it.
    let mut h = H::new();
    let layer = h.layer.clone();
    h.run(
        "attr.set_expression",
        json!({"path": layer, "attr": POS, "source": "value"}),
    );
    h.session()
        .lock()
        .open_expressions
        .insert((layer.clone(), POS.to_owned()));
    let mut tl = h.bars();
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let (_, _, eq, _) = tl.last_expr[0].clone();
    let field = pos2(tl.last_axis.unwrap().left + 60.0, eq.y);
    h.click(&mut tl, field, Modifiers::NONE);
    h.frame(
        &mut tl,
        vec![Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: cmd(),
        }],
        Modifiers::NONE,
    );
    let menu = tl.last_lang[0].2;
    h.click(&mut tl, menu, Modifiers::NONE);
    assert_eq!(tl.lang_insert(), Some(("value".to_owned(), 0..5)));
}

#[test]
fn layer_expression_commands_disable_convert_and_reveal_errors() {
    use crate::actions::ids;
    let mut h = H::new();
    let layer = h.layer.clone();
    h.run(
        "attr.set_expression",
        json!({"path": layer, "attr": ROT, "source": "time * 30"}),
    );
    let mut tl = h.bars();
    let spec = |h: &H| query::attr_spec(&h.stage, &layer, ROT).cloned().unwrap();
    // Layer > Switches > Disable / Enable Expressions.
    h.session().lock().selected_layers = vec![layer.clone()];
    let r = h.action(&mut tl, Invocation::new(ids::DISABLE_EXPRESSIONS));
    h.apply(&r);
    assert!(!spec(&h).expression.unwrap().enabled);
    let r = h.action(&mut tl, Invocation::new(ids::ENABLE_EXPRESSIONS));
    h.apply(&r);
    assert!(spec(&h).expression.unwrap().enabled);
    // Convert Expression to Keyframes: a key per frame, the expression off;
    // every selected property in one undo step.
    h.run(
        "attr.set_expression",
        json!({"path": layer, "attr": "transform:opacity", "source": "50"}),
    );
    h.session().lock().selected_props = vec![
        (layer.clone(), ROT.to_owned()),
        (layer.clone(), "transform:opacity".to_owned()),
    ];
    let r = h.action(&mut tl, Invocation::new(ids::CONVERT_EXPRESSION));
    assert_eq!(r.invocations.len(), 1);
    h.apply(&r);
    let s = spec(&h);
    assert!(!s.expression.as_ref().unwrap().enabled);
    let k = s.keyframes.get(&Time::from_seconds(1.0)).unwrap();
    assert_eq!(k.value, Value::Float(30.0));
    assert!(s.keyframes.len() > 30, "{}", s.keyframes.len());
    let opacity = query::attr_spec(&h.stage, &layer, "transform:opacity").unwrap();
    assert_eq!(
        opacity.keyframes.values().next().unwrap().value,
        Value::Float(50.0)
    );
    h.undo();
    assert!(spec(&h).keyframes.is_empty());
    // Reveal Expression Errors: exactly the failing properties of the
    // selected layers.
    let other = path(&h.run("layer.create", json!({"comp": h.comp, "kind": "null"}))["path"]);
    h.session().lock().expr_errors = vec![
        bae_anim::AttrError {
            prim: layer.clone(),
            attr: "transform:opacity".into(),
            message: "ReferenceError".into(),
            line: None,
        },
        bae_anim::AttrError {
            prim: other.clone(),
            attr: ROT.into(),
            message: "ReferenceError".into(),
            line: None,
        },
    ];
    h.action(&mut tl, Invocation::new(ids::REVEAL_EXPRESSION_ERRORS));
    assert!(matches!(
        h.session().lock().reveal.get(&layer),
        Some(crate::session::Reveal::Props(p)) if p == &[(layer.clone(), "transform:opacity".to_owned())]
    ));
    assert!(!h.session().lock().reveal.contains_key(&other));
}

/// Animation ▸ Set Keyframe: AE's "Add “Position” Keyframe" adds a key at the
/// current time with the current value, then reads "Remove …" and removes it.
#[test]
fn set_keyframe_adds_and_removes_the_key_at_the_current_time() {
    use crate::actions::ids;
    let mut h = H::new();
    let layer = h.layer.clone();
    h.session().lock().selected_props = vec![(layer.clone(), POS.to_owned())];
    let label = |h: &H| {
        let items = crate::menus::items();
        let (_, spec) = items
            .iter()
            .find(|(_, s)| s.action == ids::SET_KEYFRAME)
            .unwrap();
        spec.label(&bae_ui::menu::MenuContext::new(
            &h.stage,
            &h.resources,
            "motion",
        ))
    };
    assert_eq!(label(&h).as_deref(), Some("Add “Position” Keyframe"));
    let mut tl = h.bars();
    let before = query::sample_attr(&h.stage, &layer, POS, Time::ZERO).unwrap();
    let r = h.action(&mut tl, Invocation::new(ids::SET_KEYFRAME));
    h.apply(&r);
    let keys = h.spec(POS).keyframes;
    assert_eq!(keys.len(), 1);
    assert_eq!(keys.get(&Time::ZERO).map(|k| &k.value), Some(&before));
    assert_eq!(label(&h).as_deref(), Some("Remove “Position” Keyframe"));
    let r = h.action(&mut tl, Invocation::new(ids::SET_KEYFRAME));
    h.apply(&r);
    assert!(h.spec(POS).keyframes.is_empty());
}

/// Edit ▸ Copy Expression Only on a layer, Paste on another: the same
/// properties get the expressions, keyframes and values stay (AE).
#[test]
fn copy_expression_only_pastes_onto_the_same_properties() {
    use crate::actions::ids;
    let mut h = H::new();
    let a = h.layer.clone();
    let b = path(&h.run("layer.create", json!({"comp": h.comp, "kind": "solid"}))["path"]);
    h.run(
        "attr.set_expression",
        json!({"path": a, "attr": ROT, "source": "time * 30"}),
    );
    h.run(
        "attr.set_expression",
        json!({"path": a, "attr": "transform:opacity", "source": "50"}),
    );
    let mut tl = h.bars();
    h.session().lock().selected_layers = vec![a.clone()];
    h.action(&mut tl, Invocation::new(ids::COPY_EXPRESSION_ONLY));
    let note = |h: &H| h.session().lock().info.note.clone().map(|(_, n)| n);
    assert_eq!(note(&h).as_deref(), Some("Copied 2 Expressions"));
    h.session().lock().selected_layers = vec![b.clone()];
    let r = h.action(&mut tl, Invocation::new(ids::PASTE));
    assert_eq!(r.invocations.len(), 1, "one undo step");
    h.apply(&r);
    let source = |attr: &str| {
        query::attr_spec(&h.stage, &b, attr)
            .and_then(|s| s.expression.clone())
            .map(|e| e.source)
    };
    assert_eq!(source(ROT).as_deref(), Some("time * 30"));
    assert_eq!(source("transform:opacity").as_deref(), Some("50"));
    assert_eq!(note(&h).as_deref(), Some("Pasted 2 Expressions"));
}

/// Edit ▸ Copy with Property Links (absolute: `comp("…")`) and Copy with
/// Relative Property Links (`thisComp`): pasted properties, and whole pasted
/// layers, are linked to the originals by expressions.
#[test]
fn copy_with_property_links_links_properties_and_layers() {
    use crate::actions::ids;
    let mut h = H::new();
    let a = h.layer.clone();
    let b = path(&h.run("layer.create", json!({"comp": h.comp, "kind": "solid"}))["path"]);
    let comp = query::comp_info(&h.stage, &h.comp).unwrap().name;
    let name = query::display_name_of(&h.stage, &a);
    let expr = |h: &H, l: &PrimPath, attr: &str| {
        query::attr_spec(&h.stage, l, attr)
            .and_then(|s| s.expression.clone())
            .map(|e| e.source)
    };
    let mut tl = h.bars();
    for (id, owner) in [
        (ids::COPY_WITH_LINKS, format!("comp({comp:?})")),
        (ids::COPY_WITH_RELATIVE_LINKS, "thisComp".to_owned()),
    ] {
        {
            let session = h.session();
            let mut s = session.lock();
            s.selected_layers = vec![a.clone()];
            s.selected_props = vec![(a.clone(), POS.to_owned())];
        }
        h.action(&mut tl, Invocation::new(id));
        {
            let session = h.session();
            let mut s = session.lock();
            s.selected_props.clear();
            s.selected_layers = vec![b.clone()];
        }
        let r = h.action(&mut tl, Invocation::new(ids::PASTE));
        h.apply(&r);
        assert_eq!(
            expr(&h, &b, POS),
            Some(format!("{owner}.layer({name:?}).transform.position"))
        );
    }
    // The whole layer: Paste makes a copy whose properties follow A.
    h.session().lock().selected_layers = vec![a.clone()];
    h.action(&mut tl, Invocation::new(ids::COPY_WITH_LINKS));
    let before = query::comp_layers(&h.stage, &h.comp);
    let r = h.action(&mut tl, Invocation::new(ids::PASTE));
    assert_eq!(r.invocations.len(), 1, "one undo step");
    h.apply(&r);
    let new = query::comp_layers(&h.stage, &h.comp)
        .into_iter()
        .find(|l| !before.contains(l))
        .expect("a pasted layer");
    assert_eq!(
        expr(&h, &new, "transform:opacity"),
        Some(format!("comp({comp:?}).layer({name:?}).transform.opacity"))
    );
    assert_eq!(
        expr(&h, &new, ROT),
        Some(format!("comp({comp:?}).layer({name:?}).transform.rotation"))
    );
}

/// #592: an expression just added takes the focus with its text selected, so
/// typing replaces the default (AE).
#[test]
fn added_expression_is_focused_with_its_text_selected() {
    use crate::actions::ids;
    let mut h = H::new();
    let layer = h.layer.clone();
    h.session().lock().selected_props = vec![(layer.clone(), POS.to_owned())];
    let mut tl = h.bars();
    let r = h.action(&mut tl, Invocation::new(ids::ADD_EXPRESSION));
    h.apply(&r);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(
        &mut tl,
        vec![Event::Text("wiggle(2, 50)".into())],
        Modifiers::NONE,
    );
    let r = h.frame(&mut tl, vec![pad_enter()], Modifiers::NONE);
    h.apply(&r);
    let source = query::attr_spec(&h.stage, &layer, POS)
        .and_then(|s| s.expression.clone())
        .map(|e| e.source);
    assert_eq!(source.as_deref(), Some("wiggle(2, 50)"));
}

/// Animation ▸ Keyframe Assistant ▸ Null Controllers for Path Points, Nulls
/// Following Path Points, Null Tracing Along Path: the Create Nulls From Paths
/// binds on the selected mask path, greyed without one.
#[test]
fn path_null_assistants_bind_the_selected_path() {
    let mut h = H::new();
    let solid = h.layer.clone();
    let mask = path(
        &h.run(
            "mask.create",
            json!({"layer": solid, "kind": "rect", "position": [10.0, 10.0], "size": [20.0, 20.0]}),
        )["mask"],
    );
    let items = crate::menus::items();
    let enabled = |h: &H, action: &str| {
        let (_, spec) = items
            .iter()
            .find(|(_, s)| s.action == action && s.path[0] == "Animation")
            .unwrap();
        spec.is_enabled(&bae_ui::menu::MenuContext::new(
            &h.stage,
            &h.resources,
            "motion",
        ))
    };
    let mut tl = h.bars();
    h.session().lock().selected_layers = vec![solid.clone()];
    assert!(!enabled(&h, "motion.anim.null_tracing_along_path"));
    h.session().lock().selected_props = vec![(mask.clone(), "path".to_owned())];
    for (action, mode) in crate::path_nulls::ACTIONS {
        assert!(enabled(&h, action), "{action}");
        let r = h.action(&mut tl, Invocation::new(*action));
        assert_eq!(r.invocations.len(), 1);
        assert_eq!(r.invocations[0].id, "plugin.org.bae.path-nulls.bind");
        assert_eq!(
            r.invocations[0].params,
            json!({"mode": mode, "paths": [mask]})
        );
    }
}

/// Layer ▸ Create ▸ Null Controllers for Positional Points on a layer's
/// Position: a null "<layer>: Transform > Position" above the layer where the
/// position is, a Layer Control "Transform > Position", and an expression that
/// keeps the layer where it was and then follows the null; one undo step.
#[test]
fn null_controllers_for_positional_points_link_the_point_to_a_null() {
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    bae_motion::effect::register_effect_commands(
        &mut h.reg,
        app.registry::<bae_model::EffectDef>(),
    );
    let solid = h.layer.clone();
    h.run(
        "attr.set",
        json!({"path": solid, "attr": POS, "value": {"type": "vec3", "value": [100.0, 80.0, 0.0]}}),
    );
    let mut tl = h.bars();
    h.session().lock().selected_props = vec![(solid.clone(), POS.to_owned())];
    let r = h.action(&mut tl, Invocation::new(crate::path_nulls::POSITIONAL));
    assert_eq!(r.invocations.len(), 1, "one undo step");
    h.apply(&r);
    let name = query::display_name_of(&h.stage, &solid);
    let layers = query::comp_layers(&h.stage, &h.comp);
    let controller = layers[0].clone();
    assert_eq!(layers[1], solid, "the null is just above");
    assert_eq!(
        query::display_name_of(&h.stage, &controller),
        format!("{name}: Transform > Position")
    );
    let control = bae_motion::effect::effects_of(&h.stage, &solid)[0].clone();
    assert_eq!(
        query::display_name_of(&h.stage, &control),
        "Transform > Position"
    );
    let at = |h: &H, l: &PrimPath| {
        let c = bae_anim::evaluate_comp(&h.stage, &h.comp, Time::ZERO).unwrap();
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        c.layer(l).unwrap().transform.position
    };
    let p = at(&h, &solid);
    assert!(
        (p.x - 100.0).abs() < 1e-6 && (p.y - 80.0).abs() < 1e-6,
        "{p}"
    );
    // Moving the null moves the point.
    h.run(
        "attr.set",
        json!({"path": controller, "attr": POS, "value": {"type": "vec3", "value": [130.0, 90.0, 0.0]}}),
    );
    let p = at(&h, &solid);
    assert!(
        (p.x - 130.0).abs() < 1e-6 && (p.y - 90.0).abs() < 1e-6,
        "{p}"
    );
    h.undo();
    h.undo();
    assert_eq!(query::comp_layers(&h.stage, &h.comp), vec![solid]);
}

/// Animation ▸ Add Text Selector ▸ Expression / Wiggly: AE's Expression
/// Selector ("Expression Selector 1", Intersect, Amount
/// `selectorValue * textIndex/textTotal`) ramps the animator over the
/// characters; the Wiggly Selector's rows are AE's.
#[test]
fn expression_and_wiggly_text_selectors() {
    use crate::actions::ids;
    let mut h = H::new();
    let comp = h.comp.clone();
    let text = path(
        &h.run(
            "layer.create",
            json!({"comp": comp, "kind": "text", "text": "abcd"}),
        )["path"],
    );
    let mut tl = h.bars();
    h.session().lock().selected_layers = vec![text.clone()];
    h.apply(&h.action(
        &mut tl,
        Invocation::with_params(ids::ANIMATE_TEXT, json!({"property": "opacity"})),
    ));
    // Expression and Wiggly from the Animation menu.
    for kind in ["expression", "wiggly"] {
        h.apply(&h.action(
            &mut tl,
            Invocation::with_params(ids::ADD_TEXT_SELECTOR, json!({"selector": kind})),
        ));
    }
    let animator = bae_motion::text_animators::animators_of(&h.stage, &text)[0].clone();
    let selectors = bae_motion::text_animators::selectors_of(&h.stage, &animator);
    assert_eq!(selectors.len(), 3);
    let labels: Vec<String> = match crate::props::layer_tree(&h.stage, &text)
        .into_iter()
        .find_map(|n| match n {
            crate::props::Node::Group { children, .. } => Some(children),
            _ => None,
        })
        .unwrap()
        .into_iter()
        .find_map(|n| match n {
            crate::props::Node::Group { id, children, .. } if id.ends_with("#animator") => {
                Some(children)
            }
            _ => None,
        }) {
        Some(children) => children
            .iter()
            .filter_map(|n| match n {
                crate::props::Node::Group { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect(),
        None => panic!("no animator rows"),
    };
    assert_eq!(
        labels,
        [
            "Range Selector 1",
            "Expression Selector 1",
            "Wiggly Selector 1"
        ]
    );
    // Without the wiggle, the ramp: the Range selects all, the expression
    // takes textIndex/textTotal of it.
    h.run("item.delete", json!({"paths": [selectors[2]]}));
    let c = bae_anim::evaluate_comp(&h.stage, &h.comp, Time::ZERO).unwrap();
    assert!(c.errors.is_empty(), "{:?}", c.errors);
    let evaluated = &c.layer(&text).unwrap().text_animators[0].children[1];
    let Some(Value::FloatList(values)) = evaluated.get("values") else {
        panic!("{evaluated:?}");
    };
    let ramp: Vec<f64> = values.chunks(3).map(|v| v[0]).collect();
    assert_eq!(ramp, [0.25, 0.5, 0.75, 1.0]);
}

/// Null Controllers for Positional Points on a rectangle's Position inside a
/// moved, turned and scaled group: the null lands where the rectangle is in
/// the comp, and the rectangle then follows the null through the group.
#[test]
fn null_controllers_follow_shape_points_through_their_groups() {
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    bae_motion::effect::register_effect_commands(
        &mut h.reg,
        app.registry::<bae_model::EffectDef>(),
    );
    let comp = h.comp.clone();
    let shape = path(
        &h.run(
            "layer.create",
            json!({"comp": comp, "kind": "shape", "shape": "rect"}),
        )["path"],
    );
    let find = |h: &H, ty: &bae_model::PrimType| {
        let mut stack = vec![shape.clone()];
        while let Some(p) = stack.pop() {
            if h.stage.prim(&p).is_some_and(|v| v.is_a(ty)) {
                return p;
            }
            stack.extend(h.stage.children(&p));
        }
        panic!("no {ty:?}");
    };
    let group = find(&h, &bae_model::PrimType::SHAPE_GROUP);
    let rect = find(&h, &bae_model::PrimType::RECT);
    for (attr, value) in [
        (
            "transform:position",
            json!({"type": "vec2", "value": [20.0, 0.0]}),
        ),
        (
            "transform:rotation",
            json!({"type": "float", "value": 90.0}),
        ),
        (
            "transform:scale",
            json!({"type": "vec2", "value": [200.0, 200.0]}),
        ),
    ] {
        h.run(
            "attr.set",
            json!({"path": group, "attr": attr, "value": value}),
        );
    }
    h.run(
        "attr.set",
        json!({"path": rect, "attr": "position", "value": {"type": "vec2", "value": [10.0, 0.0]}}),
    );
    let mut tl = h.bars();
    h.session().lock().selected_props = vec![(rect.clone(), "position".to_owned())];
    let r = h.action(&mut tl, Invocation::new(crate::path_nulls::POSITIONAL));
    assert_eq!(r.invocations.len(), 1);
    h.apply(&r);
    let controller = query::comp_layers(&h.stage, &h.comp)[0].clone();
    let world = |h: &H, at: [f64; 2]| {
        let c = bae_anim::evaluate_comp(&h.stage, &h.comp, Time::ZERO).unwrap();
        let m = c.layer(&shape).unwrap().world_matrix;
        let p = m.transform_point3(bae_anim::glam::DVec3::new(at[0], at[1], 0.0));
        [p.x, p.y]
    };
    // In layer space: group position (20, 0) + rotate 90° of (10·2, 0).
    let expected = world(&h, [20.0, 20.0]);
    let c = bae_anim::evaluate_comp(&h.stage, &h.comp, Time::ZERO).unwrap();
    let n = c.layer(&controller).unwrap().transform.position;
    assert!(
        (n.x - expected[0]).abs() < 1e-6 && (n.y - expected[1]).abs() < 1e-6,
        "{n} vs {expected:?}"
    );
    // The rectangle stays put, then follows the null 4 px down the comp =
    // 2 px along the group's turned x (scale 200%).
    let rect_at = |h: &H| {
        let mut eval = bae_anim::Evaluator::new();
        crate::common::current_value(&mut eval, &h.stage, &rect, "position", Time::ZERO)
    };
    let close = |v: Option<Value>, want: [f64; 2]| match v {
        Some(Value::Vec2([x, y])) => (x - want[0]).abs() < 1e-6 && (y - want[1]).abs() < 1e-6,
        _ => false,
    };
    assert!(close(rect_at(&h), [10.0, 0.0]), "{:?}", rect_at(&h));
    h.run(
        "attr.set",
        json!({"path": controller, "attr": POS,
               "value": {"type": "vec3", "value": [n.x, n.y + 4.0, 0.0]}}),
    );
    assert!(close(rect_at(&h), [12.0, 0.0]), "{:?}", rect_at(&h));
}

/// A Puppet pin's Position takes a null controller too (AE's script does
/// Puppet pins): the pin follows the null in layer pixels.
#[test]
fn null_controllers_drive_puppet_pins() {
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    bae_motion::effect::register_effect_commands(
        &mut h.reg,
        app.registry::<bae_model::EffectDef>(),
    );
    let solid = h.layer.clone();
    let out = h.run(
        "puppet.add_pin",
        json!({"layer": solid, "pin_type": "position", "at": [50.0, 40.0], "time": 0}),
    );
    let pin = {
        let mut stack = vec![solid.clone()];
        let mut found = None;
        while let Some(p) = stack.pop() {
            if h.stage
                .prim(&p)
                .is_some_and(|v| v.is_a(&bae_model::PrimType::PUPPET_PIN))
            {
                found = Some(p);
                break;
            }
            stack.extend(h.stage.children(&p));
        }
        found.unwrap_or_else(|| panic!("no pin: {out}"))
    };
    let mut tl = h.bars();
    h.session().lock().selected_props = vec![(pin.clone(), "position".to_owned())];
    let r = h.action(&mut tl, Invocation::new(crate::path_nulls::POSITIONAL));
    assert_eq!(r.invocations.len(), 1, "a pin is a positional point");
    h.apply(&r);
    let controller = query::comp_layers(&h.stage, &h.comp)[0].clone();
    let pin_at = |h: &H| {
        let mut eval = bae_anim::Evaluator::new();
        crate::common::current_value(&mut eval, &h.stage, &pin, "position", Time::ZERO)
    };
    let before = pin_at(&h);
    assert_eq!(before, Some(Value::Vec2([50.0, 40.0])), "stays put");
    let c = bae_anim::evaluate_comp(&h.stage, &h.comp, Time::ZERO).unwrap();
    let n = c.layer(&controller).unwrap().transform.position;
    h.run(
        "attr.set",
        json!({"path": controller, "attr": POS,
               "value": {"type": "vec3", "value": [n.x + 5.0, n.y, 0.0]}}),
    );
    assert_eq!(pin_at(&h), Some(Value::Vec2([55.0, 40.0])));
}

/// A text animator's Position is AE's generic point: the null starts at its
/// value and the property takes the null's position.
#[test]
fn null_controllers_drive_text_animator_points() {
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    bae_motion::effect::register_effect_commands(
        &mut h.reg,
        app.registry::<bae_model::EffectDef>(),
    );
    let comp = h.comp.clone();
    let text = path(
        &h.run(
            "layer.create",
            json!({"comp": comp, "kind": "text", "text": "Hi"}),
        )["path"],
    );
    h.run(
        "text.animate",
        json!({"layers": [text], "property": "position"}),
    );
    let animator = bae_motion::text_animators::animators_of(&h.stage, &text)[0].clone();
    h.run(
        "attr.set",
        json!({"path": animator, "attr": "animator:position",
               "value": {"type": "vec3", "value": [7.0, 3.0, 0.0]}}),
    );
    let mut tl = h.bars();
    h.session().lock().selected_props = vec![(animator.clone(), "animator:position".to_owned())];
    let r = h.action(&mut tl, Invocation::new(crate::path_nulls::POSITIONAL));
    assert_eq!(r.invocations.len(), 1);
    h.apply(&r);
    let controller = query::comp_layers(&h.stage, &h.comp)[0].clone();
    let name = query::display_name_of(&h.stage, &controller);
    assert!(name.ends_with("> Position"), "{name}");
    let value = |h: &H| {
        let mut eval = bae_anim::Evaluator::new();
        crate::common::current_value(
            &mut eval,
            &h.stage,
            &animator,
            "animator:position",
            Time::ZERO,
        )
    };
    let near = |v: Option<Value>, want: [f64; 2]| match v {
        Some(Value::Vec3([x, y, _])) => (x - want[0]).abs() < 1e-6 && (y - want[1]).abs() < 1e-6,
        _ => false,
    };
    assert!(near(value(&h), [7.0, 3.0]), "{:?}", value(&h));
    h.run(
        "attr.set",
        json!({"path": controller, "attr": POS,
               "value": {"type": "vec3", "value": [20.0, 10.0, 0.0]}}),
    );
    assert!(near(value(&h), [20.0, 10.0]), "{:?}", value(&h));
}

/// AE: Copy on a selected property that has keyframes and an expression,
/// then Paste on another layer: both come along (one undo step).
#[test]
fn a_copied_property_brings_its_expression_with_its_keys() {
    use crate::actions::ids;
    let mut h = H::new();
    let comp = h.comp.clone();
    let a = h.layer.clone();
    let b = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    h.keys(ROT, &[(0.0, float(0.0)), (1.0, float(90.0))]);
    h.run(
        "attr.set_expression",
        json!({"path": a, "attr": ROT, "source": "value * 2"}),
    );
    let mut tl = h.bars();
    {
        let s = h.session();
        let mut s = s.lock();
        s.selected_layers = vec![a.clone()];
        s.selected_props = vec![(a.clone(), ROT.to_owned())];
        s.selected_keys = vec![h.key(ROT, 0.0), h.key(ROT, 1.0)];
    }
    h.action(&mut tl, Invocation::new(ids::COPY));
    {
        let s = h.session();
        let mut s = s.lock();
        s.selected_layers = vec![b.clone()];
        s.selected_props.clear();
        s.selected_keys.clear();
    }
    let r = h.action(&mut tl, Invocation::new(ids::PASTE));
    h.apply(&r);
    let spec = query::attr_spec(&h.stage, &b, ROT).cloned().unwrap();
    assert_eq!(spec.keyframes.len(), 2);
    assert_eq!(
        spec.expression.map(|e| e.source),
        Some("value * 2".to_owned())
    );
    h.undo();
    assert!(
        query::attr_spec(&h.stage, &b, ROT)
            .is_none_or(|s| s.expression.is_none() && s.keyframes.is_empty())
    );
}

#[test]
fn a_text_effect_point_follows_a_null_in_composition_space() {
    let mut h = H::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    bae_motion::effect::register_effect_commands(
        &mut h.reg,
        app.build().registry::<bae_model::EffectDef>(),
    );
    let text = path(
        &h.run(
            "text.create",
            json!({"comp":h.comp,"text":"Control","position":[105.,42.]}),
        )["path"],
    );
    h.run(
        "attr.set",
        json!({"path":text,"attr":"transform:rotation","value":Value::Float(32.)}),
    );
    let fx = path(
        &h.run(
            "effect.apply",
            json!({"layers":[text],"match_name":"ADBE Twirl"}),
        )["effects"][0],
    );
    let attr = "param:0003";
    h.run(
        "attr.set",
        json!({"path":fx,"attr":attr,"value":Value::Vec2([134.,72.])}),
    );
    let mut tl = h.bars();
    h.session().lock().selected_props = vec![(fx.clone(), attr.to_owned())];
    let request = h.action(&mut tl, Invocation::new(crate::path_nulls::POSITIONAL));
    assert_eq!(
        request.invocations[0].params["points"][0]["position"],
        json!([134., 72., 0.])
    );
    h.apply(&request);
    let controller = query::comp_layers(&h.stage, &h.comp)[0].clone();
    h.run(
        "attr.set",
        json!({"path":controller,"attr":POS,"value":Value::Vec3([213.,118.,0.])}),
    );
    let mut evaluator = bae_anim::Evaluator::new();
    let point = crate::common::current_value(&mut evaluator, &h.stage, &fx, attr, Time::ZERO);
    assert_eq!(point, Some(Value::Vec2([213., 118.])));
}
