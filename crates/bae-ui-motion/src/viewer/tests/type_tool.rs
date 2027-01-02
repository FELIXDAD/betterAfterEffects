//! Type tool: point and paragraph text, input methods, editing existing text.

use super::*;

mod deletion;
mod entry;

#[test]
fn type_tool_click_and_type_makes_point_text() {
    let mut h = H::new();
    h.tools().lock().set(Tool::TypeHorizontal);
    let r = h.click(100.0, 200.0, Modifiers::NONE);
    assert!(r.invocations.is_empty());
    assert!(h.viewer.type_tool.editing.is_some());
    let r = h.type_text(vec![Event::Text("Hi".into())]);
    assert!(r.invocations.is_empty(), "nothing until committed");
    // Typing keys go to the field, not to tool shortcuts (V, H …).
    h.type_text(vec![Event::Text("V".into())]);
    assert_eq!(h.tools().lock().current(), Tool::TypeHorizontal);
    let r = h.commit_text();
    let p = one(&r, "text.create");
    assert_eq!(p["text"], "HiV");
    assert_eq!(p["position"], json!([100.0, 200.0]));
    assert!(p.get("box_size").is_none());
    h.apply(&r);
    let layer = query::comp_layers(&h.stage, &h.comp)[0].clone();
    assert_eq!(h.name(&layer), "HiV");
    assert_eq!(
        h.session().lock().selected_layers,
        std::slice::from_ref(&layer)
    );
    assert_eq!(h.doc(&layer).text, "HiV");
    assert!(close3(
        h.v3(&layer, "transform:position"),
        [100.0, 200.0, 0.0]
    ));
    assert!(close3(
        h.v3(&layer, "transform:anchor_point"),
        [0.0, 0.0, 0.0]
    ));
    // One undo step.
    h.stage.undo(&h.author).unwrap();
    assert!(query::comp_layers(&h.stage, &h.comp).is_empty());
    // Esc cancels (AE, #573): no new text layer.
    h.click(300.0, 200.0, Modifiers::NONE);
    h.type_text(vec![Event::Text("Gone".into())]);
    let r = h.escape();
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    assert!(h.viewer.type_tool.editing.is_none());
    // Committing without typing still makes an (empty) text layer (AE 26).
    h.click(300.0, 200.0, Modifiers::NONE);
    let r = h.commit_text();
    let p = one(&r, "text.create");
    assert_eq!(p["text"], "");
    assert_eq!(p["name"], "<empty text layer>");
    // While editing, clicking elsewhere in the viewer keeps editing; Cmd/Ctrl+
    // Enter commits.
    h.click(100.0, 300.0, Modifiers::NONE);
    h.type_text(vec![Event::Text("A".into())]);
    let r = h.click(500.0, 100.0, Modifiers::NONE);
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    assert!(h.viewer.type_tool.editing.is_some());
    h.type_text(vec![Event::Text("B".into())]);
    let enter = |pressed| Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    let r = h.frame(vec![enter(true)], Modifiers::COMMAND);
    h.frame(vec![enter(false)], Modifiers::COMMAND);
    assert_eq!(one(&r, "text.create")["text"], "AB");
    // So does the numpad Enter alone (AE: TextCommit = Enter / Cmd+Return).
    h.click(150.0, 250.0, Modifiers::NONE);
    h.type_text(vec![Event::Text("C".into())]);
    let pad = |pressed| Event::Key {
        key: Key::Enter,
        physical_key: Some(bae_ui::keymap::PAD_ENTER),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let r = h.frame(vec![pad(true)], Modifiers::NONE);
    h.frame(vec![pad(false)], Modifiers::NONE);
    assert_eq!(one(&r, "text.create")["text"], "C");
}

#[cfg(target_os = "linux")]
#[test]
fn wayland_enables_the_input_method_before_the_first_keystroke() {
    let mut h = H::new();
    h.tools().lock().set(Tool::TypeHorizontal);
    assert!(h.ime_cursor.is_none());
    h.click(100.0, 200.0, Modifiers::NONE);
    let caret = h.ime_cursor.expect("the first letter must go to the IME");
    assert!(caret.height() > 0.0);
    h.type_text(vec![Event::Ime(egui::ImeEvent::Commit("你好".into()))]);
    let r = h.commit_text();
    assert_eq!(one(&r, "text.create")["text"], "你好");
}

#[test]
fn type_tool_takes_input_method_composition() {
    let mut h = H::new();
    h.tools().lock().set(Tool::TypeHorizontal);
    h.click(100.0, 200.0, Modifiers::NONE);
    use egui::ImeEvent;
    let preedit = |t: &str| {
        Event::Ime(ImeEvent::Preedit {
            text: t.into(),
            active_range_chars: None,
        })
    };
    h.type_text(vec![preedit("ni")]);
    h.type_text(vec![preedit("ni'hao")]);
    assert_eq!(h.tools().lock().current(), Tool::TypeHorizontal);
    h.type_text(vec![
        preedit(""),
        Event::Ime(ImeEvent::Commit("你好".into())),
    ]);
    let r = h.commit_text();
    assert_eq!(one(&r, "text.create")["text"], "你好");
}

#[test]
fn type_tool_drag_makes_paragraph_text() {
    let mut h = H::new();
    h.tools().lock().set(Tool::TypeHorizontal);
    let r = h.drag((100.0, 50.0), (300.0, 150.0), Modifiers::NONE);
    assert!(r.invocations.is_empty());
    h.type_text(vec![Event::Text("Box".into())]);
    // AE: Shift+Return breaks the line inside the paragraph (a soft return).
    h.type_text(vec![Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    }]);
    h.type_text(vec![Event::Text("es".into())]);
    // Switching tools commits too.
    h.tools().lock().set(Tool::Selection);
    let r = h.frame(Vec::new(), Modifiers::NONE);
    let p = one(&r, "text.create");
    assert_eq!(p["box_size"], json!([200.0, 100.0]));
    assert_eq!(p["position"], json!([100.0, 50.0]));
    h.apply(&r);
    let layer = query::comp_layers(&h.stage, &h.comp)[0].clone();
    let d = h.doc(&layer);
    assert_eq!(d.text, "Box\u{3}es");
    assert_eq!(d.box_size, Some([200.0, 100.0]));
    // AE 26: the layer sits at the box's center, the box offset by half.
    assert_eq!(d.box_position, Some([-100.0, -50.0]));
    assert!(close3(
        h.v3(&layer, "transform:position"),
        [200.0, 100.0, 0.0]
    ));
}

#[test]
fn type_tool_edits_an_existing_text_layer() {
    let mut h = H::new();
    h.fonts();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp": h.comp, "text": "Hello", "position": [100.0, 200.0]}),
        )["path"],
    );
    h.tools().lock().set(Tool::TypeHorizontal);
    // A click at the start of the text (its first line sits above the
    // baseline): the caret goes there (AE).
    h.click(101.0, 180.0, Modifiers::NONE);
    assert_eq!(
        h.viewer.type_tool.edited_layer(),
        Some(&layer),
        "editing the layer"
    );
    assert_eq!(
        h.session().lock().selected_layers,
        std::slice::from_ref(&layer)
    );
    h.type_text(vec![Event::Text("!".into())]);
    // The renderer draws the typed text in the layer's own formatting (the
    // same font and layout before, while and after editing).
    let shown = |h: &H| {
        h.session()
            .lock()
            .live_overrides(&h.stage)
            .into_iter()
            .find(|o| o.prim == layer && o.attr == "text:source")
            .and_then(|o| match o.spec.value {
                Some(Value::TextDocument(d)) => Some(*d),
                _ => None,
            })
    };
    let typed = shown(&h).expect("the edit renders");
    let stored = h.doc(&layer);
    assert_eq!(typed.text, "!Hello");
    assert_eq!(
        (&typed.style, &typed.paragraph),
        (&stored.style, &stored.paragraph)
    );
    let r = h.commit_text();
    assert!(shown(&h).is_some(), "until the commit has run");
    let p = one(&r, "text.set_text");
    assert_eq!(p["layer"], json!(layer));
    let text = p["text"].as_str().unwrap().to_owned();
    assert_eq!(text, "!Hello");
    h.apply(&r);
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(shown(&h).is_none());
    assert_eq!(h.doc(&layer).text, text);
    assert_eq!(h.doc(&layer).style.font_size, 72.0, "style kept");
    h.stage.undo(&h.author).unwrap();
    assert_eq!(h.doc(&layer).text, "Hello");
    // On the right half of the last character: the caret goes to the end. (A
    // click half an em past it starts new text, AE 26.2.1.)
    let layout = h.layout(&h.doc(&layer));
    let last = layout.chars.last().unwrap();
    h.click(
        100.0 + last.origin.x + last.advance * 0.8,
        180.0,
        Modifiers::NONE,
    );
    h.type_text(vec![Event::Text("?".into())]);
    let r = h.commit_text();
    assert_eq!(one(&r, "text.set_text")["text"], "Hello?");
    // Layer > New > Text (E) asks the viewer to edit a layer.
    h.tools().lock().set(Tool::Selection);
    h.tools().lock().edit_text_request = Some(layer.clone());
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.tools().lock().current(), Tool::TypeHorizontal);
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&layer));
}

/// The Timeline's double-click on a text layer: editing starts with all the
/// text selected.
#[test]
fn an_edit_request_can_select_all_the_text() {
    let mut h = H::new();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp":h.comp,"text":"Hello","position":[100.0,200.0]}),
        )["path"],
    );
    {
        let tools = h.tools();
        let mut t = tools.lock();
        t.edit_text_request = Some(layer.clone());
        t.edit_text_select_all = true;
    }
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&layer));
    assert_eq!(h.session().lock().text_range(Some(&layer)), Some(0..5));
    let r = h.type_text(vec![Event::Text("Bye".into())]);
    assert!(r.invocations.is_empty());
    assert_eq!(one(&h.commit_text(), "text.set_text")["text"], "Bye");
}

#[test]
fn type_selection_drags_and_extends_by_character_then_styles_once() {
    let mut h = H::new();
    h.fonts();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp":h.comp,"text":"Hello","position":[100.0,200.0]}),
        )["path"],
    );
    h.tools().lock().set(Tool::TypeHorizontal);
    h.drag((101., 180.), (150., 180.), Modifiers::NONE);
    let selected = h.session().lock().text_range(Some(&layer)).unwrap();
    assert_eq!(selected.start, 0);
    assert!((1..5).contains(&selected.end));
    let key = |pressed| Event::Key {
        key: Key::ArrowRight,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    };
    h.frame(vec![key(true)], Modifiers::SHIFT);
    h.frame(vec![key(false)], Modifiers::SHIFT);
    let extended = h.session().lock().text_range(Some(&layer)).unwrap();
    assert_eq!(extended, 0..selected.end + 1);
    h.run(
        "text.set_style",
        json!({"layers":[layer],"range":extended,"style":{"font_size":33,"faux_bold":true}}),
    );
    let doc = h.doc(&layer);
    assert!(doc.style_at(selected.end).faux_bold);
    assert_eq!(doc.style_at(extended.end).font_size, 72.);
    h.stage.undo(&h.author).unwrap();
    assert!(h.doc(&layer).runs.is_empty());
}

#[test]
fn vertical_box_and_selected_range_survive_editing() {
    let mut h = H::new();
    h.tools().lock().set(Tool::TypeVertical);
    h.drag((100., 50.), (300., 250.), Modifiers::NONE);
    h.type_text(vec![Event::Text("中12A".into())]);
    let r = h.commit_text();
    h.apply(&r);
    let layer = query::comp_layers(&h.stage, &h.comp)[0].clone();
    let d = h.doc(&layer);
    assert_eq!(d.line_orientation, bae_model::LineOrientation::Vertical);
    assert_eq!(d.box_size, Some([200., 200.]));
    let layout = h.layout(&d);
    let pos = h.v3(&layer, "transform:position");
    let at = |i: usize, t: f64| {
        let c = &layout.chars[i];
        (pos[0] + c.origin.x, pos[1] + c.origin.y + c.advance * t)
    };
    h.drag(at(1, 0.05), at(2, 0.95), Modifiers::NONE);
    let selected = h.session().lock().text_range(Some(&layer)).unwrap();
    assert_eq!(selected, 1..3);
    h.run(
        "text.set_style",
        json!({"layers":[layer],"range":selected,"style":{"baseline_direction":"tate_chu_yoko"}}),
    );
    // Set while editing: the editor's glyphs follow at once (the two digits share a cell).
    h.frame(Vec::new(), Modifiers::NONE);
    let e = h.viewer.type_tool.editing.as_ref().expect("still editing");
    let chars = &e.preview_layout().expect("vertical preview").chars;
    assert_eq!(chars[1].origin.y, chars[2].origin.y);
    h.escape();
    h.tools().lock().edit_text_request = Some(layer.clone());
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.tools().lock().current(), Tool::TypeVertical);
    h.type_text(vec![Event::Text("尾".into())]);
    let r = h.commit_text();
    h.apply(&r);
    let d = h.doc(&layer);
    assert_eq!(d.text, "中12A尾");
    assert_eq!(
        d.style_at(2).baseline_direction,
        bae_model::BaselineDirection::TateChuYoko
    );
    assert_eq!(
        d.style_at(3).baseline_direction,
        bae_model::BaselineDirection::UprightRoman,
        "as new text"
    );
}

/// With a Type tool, right-clicking a text layer shows AE's text menu; its
/// Vertical runs the writing direction action, and the Layer menu has no
/// such item (AE 26).
#[test]
fn the_text_menu_sets_the_writing_direction() {
    let mut h = H::new();
    let text = path(
        &h.run(
            "layer.create",
            json!({"comp": h.comp, "kind": "text", "text": "Hello World"}),
        )["path"],
    );
    h.tools().lock().set(Tool::TypeHorizontal);
    h.frame(Vec::new(), Modifiers::NONE);
    let c = {
        let comp = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
        let l = comp.layer(&text).unwrap();
        let (a, b) = crate::render::layer_bounds(l).unwrap();
        let c = l.world_matrix.transform_point3(((a + b) / 2.0).extend(0.0));
        (c.x, c.y)
    };
    h.right_click(c.0, c.1);
    assert!(h.labeled("Edit Text...").is_some(), "the text menu");
    assert!(h.labeled("Horizontal").is_some());
    let r = h.choose("Vertical");
    let inv = r
        .invocations
        .iter()
        .find(|i| i.id == crate::actions::ids::TEXT_ORIENTATION)
        .expect("writing direction");
    assert_eq!(inv.params["orientation"], json!("vertical"));
    assert!(
        crate::menus::items()
            .iter()
            .all(|(id, _)| !id.contains("convert_to_vertical")),
        "not in the Layer menu"
    );
}

/// AE's text shortcuts while editing (TextLayerUI): the viewer's shortcut
/// scope is text editing, and All Caps, font size and alignment change the
/// selected characters (alignment: their paragraph) in one step each.
#[test]
fn text_shortcuts_format_the_selection_while_editing() {
    let mut h = H::new();
    h.fonts();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp":h.comp,"text":"Hello","position":[100.0,200.0]}),
        )["path"],
    );
    assert_eq!(bae_ui::Panel::key_scope(&h.viewer), None);
    h.tools().lock().set(Tool::TypeHorizontal);
    h.drag((101., 180.), (150., 180.), Modifiers::NONE);
    let selected = h.session().lock().text_range(Some(&layer)).unwrap();
    assert_eq!(bae_ui::Panel::key_scope(&h.viewer), Some("text_editing"));
    let run = |h: &mut H, id: &str| {
        let mut requests = PanelRequests::default();
        let pid = PanelId::new("composition");
        let mut cx = PanelContext::new(
            &pid,
            "Composition",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        cx.focused = true;
        assert!(h.viewer.on_action(&Invocation::new(id), &mut cx), "{id}");
        requests
    };
    let r = run(&mut h, "motion.tool.text_all_caps");
    let p = one(&r, "text.set_style");
    assert_eq!(p["style"]["all_caps"], true);
    assert_eq!(p["range"], json!(selected));
    h.apply(&r);
    assert!(h.doc(&layer).style_at(selected.start).all_caps);
    assert!(
        !h.doc(&layer).style_at(selected.end).all_caps,
        "only the selection"
    );
    let r = run(&mut h, "motion.tool.text_increase_font_size_a_lot");
    assert_eq!(one(&r, "text.set_style")["style"]["font_size"], 82.0);
    let r = run(&mut h, "motion.tool.text_align_center");
    assert_eq!(
        one(&r, "text.set_style")["style"]["justification"],
        "center"
    );
    // Shift+Ctrl+X / Shift+Ctrl+Alt+X: the scales back to 100 %.
    h.run(
        "text.set_style",
        json!({"layers": [layer], "style": {"horizontal_scale": 150.0, "vertical_scale": 80.0},
            "range": selected}),
    );
    for id in [
        "motion.tool.text_reset_horizontal_scale",
        "motion.tool.text_reset_vertical_scale",
    ] {
        let r = run(&mut h, id);
        h.apply(&r);
    }
    let style = h.doc(&layer).style_at(selected.start).clone();
    assert_eq!(
        (style.horizontal_scale, style.vertical_scale),
        (100.0, 100.0)
    );
    h.escape();
    assert_eq!(bae_ui::Panel::key_scope(&h.viewer), None);
}

/// AE: with the insertion point between two characters, Alt+Left / Right change
/// their kerning by 20 (100 with Cmd / Ctrl), from what the font has for them;
/// it is kept with the first. With characters selected they change the tracking.
/// The Character panel's kerning is about the same two.
#[test]
fn kerning_is_set_between_two_characters() {
    let mut h = H::new();
    h.fonts();
    h.side = Some(Box::new(
        crate::ae_panels::character::CharacterPanel::default(),
    ));
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp":h.comp,"text":"AVAV","position":[100.0,200.0]}),
        )["path"],
    );
    h.tools().lock().set(Tool::TypeHorizontal);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(101.0, 180.0, Modifiers::NONE);
    let key = |key, modifiers| {
        [true, false].map(|pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
    };
    for k in [Key::Home, Key::ArrowRight] {
        h.frame(key(k, Modifiers::NONE).to_vec(), Modifiers::NONE);
    }
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.session().lock().caret(Some(&layer)), Some(1));
    let run = |h: &mut H, id: &str| {
        let mut requests = PanelRequests::default();
        let pid = PanelId::new("composition");
        let mut cx = PanelContext::new(
            &pid,
            "Composition",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        cx.focused = true;
        assert!(h.viewer.on_action(&Invocation::new(id), &mut cx), "{id}");
        requests
    };
    let own = shared_fonts(|| {
        crate::ae_panels::character::with_fonts(|fonts| {
            bae_text::pair_kerning(fonts, &h.doc(&layer), 0)
        })
    });
    for (id, by) in [
        ("motion.tool.text_increase_kerning", 20.0),
        ("motion.tool.text_increase_kerning_a_lot", 120.0),
        ("motion.tool.text_decrease_kerning", 100.0),
    ] {
        let r = run(&mut h, id);
        let p = one(&r, "text.set_style");
        assert_eq!(p["style"], json!({"kerning": own + by}), "{id}");
        assert_eq!(p["range"], json!({"start": 0, "end": 1}));
        h.apply(&r);
    }
    let doc = h.doc(&layer);
    let auto = |i| doc.style_at(i).auto_kern;
    assert_eq!(doc.style_at(0).kerning, own + 100.0);
    assert_eq!(auto(0), bae_model::AutoKern::None);
    assert_eq!(auto(1), bae_model::AutoKern::Metrics, "only that pair");
    // Its value in the panel, typed over.
    let label = bae_ui::tr("Set the kerning between two characters");
    let p = h.labeled(label).expect("the kerning");
    h.move_to(p, Modifiers::NONE, Vec::new());
    let mut all = vec![
        h.pointer_button(p, true, Modifiers::NONE),
        h.pointer_button(p, false, Modifiers::NONE),
        h.frame(Vec::new(), Modifiers::NONE),
        h.frame(vec![Event::Text("-33".into())], Modifiers::NONE),
        h.frame(key(Key::Enter, Modifiers::NONE).to_vec(), Modifiers::NONE),
    ];
    all.push(h.frame(Vec::new(), Modifiers::NONE));
    for r in &all {
        h.apply(r);
    }
    let doc = h.doc(&layer);
    assert_eq!(
        (doc.text.as_str(), doc.style_at(0).kerning),
        ("AVAV", -33.0)
    );
    assert_eq!(doc.style_at(1).kerning, 0.0);
}

/// AE: over selected characters the kerning can only be 0 or the font's; for any
/// other number it points to the tracking and changes nothing.
#[test]
fn kerning_of_a_selection_is_only_zero_or_automatic() {
    let mut h = H::new();
    h.fonts();
    h.side = Some(Box::new(
        crate::ae_panels::character::CharacterPanel::default(),
    ));
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp":h.comp,"text":"AVAV","position":[100.0,200.0]}),
        )["path"],
    );
    h.tools().lock().set(Tool::TypeHorizontal);
    h.frame(Vec::new(), Modifiers::NONE);
    h.click(101.0, 180.0, Modifiers::NONE);
    let key = |key, modifiers| {
        [true, false].map(|pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
    };
    h.frame(key(Key::Home, Modifiers::NONE).to_vec(), Modifiers::NONE);
    for _ in 0..2 {
        let right = key(Key::ArrowRight, Modifiers::SHIFT);
        h.frame(right.to_vec(), Modifiers::SHIFT);
    }
    h.frame(Vec::new(), Modifiers::NONE);
    let mut typed = |number: &str| {
        let p = h
            .labeled(bae_ui::tr("Set the kerning between two characters"))
            .expect("the kerning");
        h.move_to(p, Modifiers::NONE, Vec::new());
        let mut all = vec![
            h.pointer_button(p, true, Modifiers::NONE),
            h.pointer_button(p, false, Modifiers::NONE),
            h.frame(Vec::new(), Modifiers::NONE),
            h.frame(vec![Event::Text(number.into())], Modifiers::NONE),
            h.frame(key(Key::Enter, Modifiers::NONE).to_vec(), Modifiers::NONE),
        ];
        all.push(h.frame(Vec::new(), Modifiers::NONE));
        for r in &all {
            h.apply(r);
        }
        let told = crate::dialogs::shared(&h.resources).lock().open.take();
        let doc = h.doc(&layer);
        let of = |i| (doc.style_at(i).kerning, doc.style_at(i).auto_kern);
        (told.is_some(), of(0), of(2))
    };
    let own = (0.0, bae_model::AutoKern::Metrics);
    assert_eq!(typed("50"), (true, own, own));
    let zero = (0.0, bae_model::AutoKern::None);
    assert_eq!(typed("0"), (false, zero, own));
}

fn property_click(h: &mut H, p: Pos2) {
    h.move_to(p, Modifiers::NONE, Vec::new());
    for pressed in [true, false] {
        let r = h.pointer_button(p, pressed, Modifiers::NONE);
        h.apply(&r);
    }
    h.frame(Vec::new(), Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
}

fn property_number(h: &mut H, row: &str, number: &str) {
    let p = h.labeled(row).expect(row);
    property_click(h, p);
    let enter = [true, false].map(|pressed| Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    for events in [vec![Event::Text(number.into())], enter.to_vec(), Vec::new()] {
        let r = h.frame(events, Modifiers::NONE);
        h.apply(&r);
    }
}

#[test]
fn text_stroke_in_properties_keeps_color_and_edits_width_and_order() {
    let mut h = H::new();
    h.fonts();
    h.side = Some(Box::new(crate::PropertiesPanel::default()));
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp":h.comp, "text":"Hello", "position":[100.0,200.0]}),
        )["path"],
    );
    let blue = [0.0, 0.0, 1.0, 1.0];
    h.run(
        "text.set_style",
        json!({"layers":[layer], "style":{
            "stroke_color":blue, "stroke_width":3.0, "stroke_over_fill":false
        }}),
    );
    h.select(&[&layer]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    let click = |h: &mut H, label: &str| {
        let p = h.labeled(bae_ui::tr(label)).expect(label);
        property_click(h, p);
    };
    property_number(&mut h, bae_ui::tr("Set the stroke width"), "7.5");
    assert_eq!(h.doc(&layer).style.stroke_width, 7.5);
    click(&mut h, "Round Join");
    assert_eq!(h.doc(&layer).style.line_join, bae_model::TextJoin::Round);
    click(&mut h, "Fill & Stroke");
    click(&mut h, "Stroke Over Fill");
    assert!(h.doc(&layer).style.stroke_over_fill);
    h.stage.undo(&h.author).unwrap();
    let style = h.doc(&layer).style;
    assert!(!style.stroke_over_fill);
    assert_eq!(style.stroke_width, 7.5);
    click(&mut h, "Stroke");
    assert_eq!(h.doc(&layer).style.stroke_color, None);
    assert!(h.labeled(bae_ui::tr("Set the stroke width")).is_none());
    assert!(h.labeled(bae_ui::tr("Fill & Stroke")).is_none());
    click(&mut h, "Stroke");
    assert_eq!(h.doc(&layer).style.stroke_color, Some(blue));
    assert_eq!(h.doc(&layer).style.stroke_width, 7.5);
}

/// A text box's own settings are at the end of Properties ▸ Paragraph ▸ More, for
/// text in a box only.
#[test]
fn a_text_box_has_its_settings_in_properties() {
    let mut h = H::new();
    h.fonts();
    let mut layers = Vec::new();
    for size in [None, Some([200.0, 120.0])] {
        let mut params = json!({"comp":h.comp,"text":"Hello","position":[100.0,200.0]});
        if let Some(size) = size {
            params["box_size"] = json!(size);
        }
        layers.push(path(&h.run("text.create", params)["path"]));
    }
    h.side = Some(Box::new(crate::PropertiesPanel::default()));
    h.select(&[&layers[0]]);
    h.frame(Vec::new(), Modifiers::NONE);
    while let Some(p) = h.labeled(bae_ui::tr("More")) {
        property_click(&mut h, p);
    }
    assert!(h.labeled(bae_ui::tr("Less")).is_some());
    let inset = bae_ui::tr("Inset Spacing");
    assert!(h.labeled(inset).is_none(), "no box");
    h.select(&[&layers[1]]);
    h.frame(Vec::new(), Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    for (row, choice) in [
        ("Vertical Alignment", "Center"),
        ("First Baseline", "Leading"),
    ] {
        let p = h.labeled(bae_ui::tr(row)).expect(row);
        property_click(&mut h, p);
        let p = h.labeled(choice).expect(choice);
        property_click(&mut h, p);
    }
    for (row, number) in [
        (inset, "12.5"),
        (bae_ui::tr("First Baseline Minimum"), "30"),
    ] {
        property_number(&mut h, row, number);
    }
    let want = bae_model::TextBox {
        inset: 12.5,
        align: bae_model::BoxAlign::Center,
        first_baseline: bae_model::FirstBaseline::Leading,
        first_baseline_min: 30.0,
    };
    assert_eq!(h.doc(&layers[1]).text_box, want);
    assert_eq!(h.doc(&layers[0]).text_box, Default::default());
}

/// AE: Shift-click with a Type tool makes new text even over a text layer;
/// Alt-drag draws the paragraph box around the press.
#[test]
fn shift_click_makes_new_text_and_alt_drag_centers_the_box() {
    let mut h = H::new();
    h.fonts();
    h.run(
        "text.create",
        json!({"comp": h.comp, "text": "Hello", "position": [100.0, 200.0]}),
    );
    h.tools().lock().set(Tool::TypeHorizontal);
    h.click(101.0, 180.0, Modifiers::SHIFT);
    assert!(h.viewer.type_tool.edited_layer().is_none());
    h.type_text(vec![Event::Text("New".into())]);
    let r = h.commit_text();
    let p = one(&r, "text.create");
    assert_eq!(p["text"], "New");
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.drag((300.0, 150.0), (400.0, 200.0), Modifiers::ALT);
    h.type_text(vec![Event::Text("Box".into())]);
    let r = h.commit_text();
    let p = one(&r, "text.create");
    assert_eq!(p["box_size"], json!([200.0, 100.0]));
    assert_eq!(p["position"], json!([200.0, 100.0]));
}

/// AE: in text being edited a double-click selects the word, a triple-click
/// the line, four clicks the paragraph, five all of the text; Shift-click
/// extends the selection; Cmd+Left / Right moves by words (macOS).
#[test]
fn multiple_clicks_select_words_lines_paragraphs_and_all() {
    let mut h = H::new();
    h.fonts();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp": h.comp, "text": "Hello world\rNext", "position": [100.0, 200.0]}),
        )["path"],
    );
    let layout = h.layout(&h.doc(&layer));
    let x = |i: usize| {
        let c = layout.chars.iter().find(|c| c.source.contains(&i)).unwrap();
        100.0 + c.origin.x + c.advance / 2.0
    };
    h.tools().lock().set(Tool::TypeHorizontal);
    let range = |h: &H| h.session().lock().text_range(Some(&layer));
    let at = (x(8), 180.0);
    h.click(at.0, at.1, Modifiers::NONE);
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&layer));
    for want in [6..11, 0..11, 0..11, 0..16] {
        h.click(at.0, at.1, Modifiers::NONE);
        assert_eq!(range(&h), Some(want.clone()));
    }
    // A pause, a click at "e" of Hello, a Shift-click at "r": the range.
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.click(x(1), 180.0, Modifiers::NONE);
    assert_eq!(range(&h), None);
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.click(x(8), 180.0, Modifiers::SHIFT);
    let r = range(&h).unwrap();
    assert!(r.start <= 2 && (8..=9).contains(&r.end), "{r:?}");
    // Cmd+Left: to the start of "world".
    let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
    let key = |pressed| Event::Key {
        key: Key::ArrowLeft,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: cmd,
    };
    h.frame(vec![key(true)], cmd);
    h.frame(vec![key(false)], cmd);
    h.frame(Vec::new(), Modifiers::NONE);
    h.type_text(vec![Event::Text("X".into())]);
    let r = h.commit_text();
    let text = one(&r, "text.set_text")["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(text.starts_with("Hello Xworld"), "{text:?}");
}

/// AE: while text is edited, a drag away from it (or with Cmd/Ctrl) moves the
/// layer and editing goes on.
#[test]
fn dragging_away_from_edited_text_moves_the_layer() {
    let mut h = H::new();
    h.fonts();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp": h.comp, "text": "Hello", "position": [100.0, 200.0]}),
        )["path"],
    );
    h.tools().lock().set(Tool::TypeHorizontal);
    h.click(101.0, 180.0, Modifiers::NONE);
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&layer));
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    let r = h.drag((400.0, 300.0), (450.0, 320.0), Modifiers::NONE);
    h.apply(&r);
    assert!(close3(
        h.v3(&layer, "transform:position"),
        [150.0, 220.0, 0.0]
    ));
    assert_eq!(
        h.viewer.type_tool.edited_layer(),
        Some(&layer),
        "still editing"
    );
    // Cmd/Ctrl: over the text too.
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    let cmd = Modifiers::COMMAND;
    let (a, b) = (h.screen(160.0, 200.0), h.screen(170.0, 200.0));
    h.move_to(a, cmd, Vec::new());
    h.pointer_button(a, true, cmd);
    for i in 1..=4 {
        h.move_to(a + (b - a) * (i as f32 / 4.0), cmd, Vec::new());
    }
    let r = h.pointer_button(b, false, cmd);
    h.apply(&r);
    assert!(close3(
        h.v3(&layer, "transform:position"),
        [160.0, 220.0, 0.0]
    ));
    h.type_text(vec![Event::Text("!".into())]);
    let r = h.commit_text();
    assert!(
        one(&r, "text.set_text")["text"]
            .as_str()
            .unwrap()
            .contains('!')
    );
}

/// AE: a paragraph text's box has handles while it is edited: a drag
/// resizes the box from the opposite side (the text reflows), with Cmd/Ctrl
/// about its middle; one `text.set_box` per drag.
#[test]
fn paragraph_box_handles_resize_the_box() {
    let mut h = H::new();
    h.fonts();
    h.tools().lock().set(Tool::TypeHorizontal);
    h.drag((100.0, 50.0), (300.0, 150.0), Modifiers::NONE);
    h.type_text(vec![Event::Text("Box".into())]);
    let r = h.commit_text();
    h.apply(&r);
    let layer = query::comp_layers(&h.stage, &h.comp)[0].clone();
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.click(110.0, 70.0, Modifiers::NONE);
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&layer));
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    // The right edge's handle, 50 px to the right.
    let r = h.drag((300.0, 100.0), (350.0, 100.0), Modifiers::NONE);
    let p = one(&r, "text.set_box");
    assert_eq!(p["position"], json!([-100.0, -50.0]));
    assert_eq!(p["size"], json!([250.0, 100.0]));
    h.apply(&r);
    let d = h.doc(&layer);
    assert_eq!(d.box_size, Some([250.0, 100.0]));
    assert_eq!(
        h.viewer.type_tool.edited_layer(),
        Some(&layer),
        "still editing"
    );
    // Cmd/Ctrl on the left edge: about the middle.
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    let cmd = Modifiers::COMMAND;
    let (a, b) = (h.screen(100.0, 100.0), h.screen(90.0, 100.0));
    h.move_to(a, cmd, Vec::new());
    h.pointer_button(a, true, cmd);
    for i in 1..=4 {
        h.move_to(a + (b - a) * (i as f32 / 4.0), cmd, Vec::new());
    }
    let r = h.pointer_button(b, false, cmd);
    let p = one(&r, "text.set_box");
    assert_eq!(p["position"], json!([-110.0, -50.0]));
    assert_eq!(p["size"], json!([270.0, 100.0]));
}

/// AE 26.2's text menu (Type tool, right-click on a text layer): Convert to
/// Paragraph Text keeps Position and Anchor Point and boxes the text (the
/// longest line + 21.5 px, its lines + 1.35 em, the top at the first line's
/// ascent); Convert to Point Text ends every wrapped line with a return,
/// drops what did not fit and moves the Anchor Point so nothing moves.
#[test]
fn the_text_menu_converts_point_and_paragraph_text() {
    let mut h = H::new();
    h.fonts();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp": h.comp, "text": "Hello world\rSecond", "position": [100.0, 200.0]}),
        )["path"],
    );
    let doc = h.doc(&layer);
    let layout = h.layout(&doc);
    let size = doc.style.font_size;
    h.tools().lock().set(Tool::TypeHorizontal);
    h.select(&[&layer]);
    h.right_click(110.0, 180.0);
    assert!(h.labeled("Convert to Point Text").is_none());
    let r = h.choose("Convert to Paragraph Text");
    let p = one(&r, "text.convert_kind");
    let longest = layout.lines.iter().map(|l| l.width).fold(0.0, f64::max);
    let w = (longest + 21.5).ceil();
    let span = layout.lines[1].baseline - layout.lines[0].baseline;
    assert_eq!(
        p["text_box"],
        json!([
            [0.0, -layout.lines[0].ascent],
            [w, (span + 1.35 * size).ceil()]
        ])
    );
    h.apply(&r);
    let d = h.doc(&layer);
    assert!(d.box_size.is_some());
    assert!(close3(h.v3(&layer, "transform:anchor_point"), [0.0; 3]));
    assert!(close3(
        h.v3(&layer, "transform:position"),
        [100.0, 200.0, 0.0]
    ));
    // A narrow box: the text wraps and part of it does not fit.
    let narrow = path(
        &h.run(
            "text.create",
            json!({"comp": h.comp, "text": "aa bb cc dd ee ff gg hh ii jj kk ll mm nn",
                   "position": [400.0, 200.0], "box_size": [200.0, 300.0]}),
        )["path"],
    );
    let doc = h.doc(&narrow);
    let layout = h.layout(&doc);
    let lines: Vec<String> = layout
        .lines
        .iter()
        .map(|l| {
            let cs = &layout.chars[l.chars.clone()];
            let (a, b) = (cs[0].source.start, cs.last().unwrap().source.end);
            doc.text
                .chars()
                .skip(a)
                .take(b - a)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    assert!(lines.len() > 1, "{lines:?}");
    let (edits, origin) = super::super::text_convert::point_text(&doc, &layout);
    let mut converted = doc.clone();
    for e in &edits {
        converted.replace_range(e.range.clone(), &e.text);
    }
    assert_eq!(converted.text, format!("{}\r", lines.join("\r")));
    let b = doc.box_position.unwrap();
    assert_eq!(origin, [b[0], layout.lines[0].baseline]);
}

/// Centers of the selected layers' handles in the last frame (AE 26: eight
/// solid squares a layer, [`super::super::CompositionViewer`]).
fn handle_centers(h: &H) -> Vec<Pos2> {
    fn walk(shape: &egui::Shape, size: f32, out: &mut Vec<Pos2>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, size, out)),
            egui::Shape::Rect(r)
                if r.fill.a() == 255
                    && (r.rect.width() - size).abs() < 0.01
                    && (r.rect.height() - size).abs() < 0.01 =>
            {
                out.push(r.rect.center());
            }
            _ => {}
        }
    }
    let size = h.viewer.last_view.expect("a frame ran").point + 3.0;
    let mut out = Vec::new();
    for s in &h.shapes {
        walk(&s.shape, size, &mut out);
    }
    out
}

/// A double-click at comp `(x, y)`: the requests of all its frames.
fn double_click(h: &mut H, x: f64, y: f64) -> PanelRequests {
    let p = h.screen(x, y);
    h.move_to(p, Modifiers::NONE, Vec::new());
    let mut all = PanelRequests::default();
    for pressed in [true, false, true, false] {
        let r = h.pointer_button(p, pressed, Modifiers::NONE);
        all.invocations.extend(r.invocations);
        all.open.extend(r.open);
    }
    let r = h.frame(Vec::new(), Modifiers::NONE);
    all.invocations.extend(r.invocations);
    all.open.extend(r.open);
    all
}

fn preedit(text: &str) -> Event {
    Event::Ime(egui::ImeEvent::Preedit {
        text: text.into(),
        active_range_chars: None,
    })
}

/// The user's report: Chinese typed into a text layer, its box (the selection
/// handles) went round only the first half of it, the estimated 0.55 em a
/// character. The handles go round the characters as laid out (wide CJK ones
/// too) after the edit, and the double-click that started it ran nothing else.
#[test]
fn the_box_follows_the_edited_text() {
    let mut h = H::new();
    h.fonts();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp": h.comp, "text": "Hi", "position": [100.0, 200.0]}),
        )["path"],
    );
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    let r = double_click(&mut h, 110.0, 180.0);
    assert!(
        r.is_empty(),
        "the double-click only edits: {:?}",
        r.invocations
    );
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&layer));
    // Pinyin: "asdasd", then the first candidate, over all of the text (the
    // double-click selected it, AE 26.2).
    h.type_text(vec![preedit("a")]);
    h.type_text(vec![preedit("a s d a s d")]);
    let r = h.type_text(vec![
        preedit(""),
        Event::Ime(egui::ImeEvent::Commit("啊实打实的".into())),
    ]);
    assert!(r.is_empty(), "{:?}", r.invocations);
    let r = h.commit_text();
    assert_eq!(one(&r, "text.set_text")["text"], "啊实打实的");
    h.apply(&r);
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(
        h.session().lock().selected_layers,
        std::slice::from_ref(&layer)
    );
    let ink = h.layout(&h.doc(&layer)).bounds(false).expect("drawn");
    let handles = handle_centers(&h);
    assert_eq!(handles.len(), 8, "{handles:?}");
    let (lo, hi) = handles.iter().fold(
        (Pos2::new(f32::MAX, f32::MAX), Pos2::new(f32::MIN, f32::MIN)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    let (a, b) = (
        h.screen(100.0 + ink.x0, 200.0 + ink.y0),
        h.screen(100.0 + ink.x1, 200.0 + ink.y1),
    );
    for (got, want) in [(lo, a), (hi, b)] {
        assert!(
            (got.x - want.x).abs() <= 1.0 && (got.y - want.y).abs() <= 1.0,
            "handles {lo:?}–{hi:?}, characters {a:?}–{b:?}"
        );
    }
}

/// Text the user could not edit: a click on the second half of Chinese text
/// (past the 0.55 em a character it was estimated at) started new text, and
/// a commit then made an empty text layer. Every character of a text layer
/// takes the Type tool's click and the Selection tool's double-click.
#[test]
fn every_character_of_wide_text_is_editable() {
    let mut h = H::new();
    h.fonts();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp": h.comp, "text": "啊实打实的WWWW", "position": [100.0, 200.0]}),
        )["path"],
    );
    let layout = h.layout(&h.doc(&layer));
    let last = layout.chars.last().unwrap();
    let at = (100.0 + last.origin.x + last.advance / 2.0, 180.0);
    h.tools().lock().set(Tool::TypeHorizontal);
    h.click(at.0, at.1, Modifiers::NONE);
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&layer));
    h.type_text(vec![Event::Text("!".into())]);
    let r = h.commit_text();
    assert!(
        one(&r, "text.set_text")["text"]
            .as_str()
            .unwrap()
            .contains('!')
    );
    h.apply(&r);
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.session().lock().selected_layers.clear();
    h.tools().lock().set(Tool::Selection);
    h.frame(Vec::new(), Modifiers::NONE);
    double_click(&mut h, at.0, at.1);
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&layer));
    assert_eq!(h.tools().lock().current(), Tool::TypeHorizontal);
    let r = h.commit_text();
    assert!(
        r.invocations.iter().all(|i| i.id != "text.create"),
        "{:?}",
        r.invocations
    );
}

/// Where the Type tool edits a text layer and where it starts new text, as
/// measured in AE 26.2.1 around 72 px "Hello": 0.11 em past the last
/// character edits, 0.26 em does not; above the ascent and 0.35 em below the
/// baseline start new text, 0.28 em below edits. In a paragraph box, only its
/// lines edit.
#[test]
fn the_type_tool_edits_text_near_its_lines_as_ae_does() {
    let mut h = H::new();
    h.fonts();
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp": h.comp, "text": "Hello", "position": [100.0, 200.0]}),
        )["path"],
    );
    let layout = h.layout(&h.doc(&layer));
    let line = &layout.lines[0];
    let (end, em) = (100.0 + line.x + line.width, 72.0);
    h.tools().lock().set(Tool::TypeHorizontal);
    let edits = |h: &mut H, x: f64, y: f64| {
        for _ in 0..40 {
            h.frame(Vec::new(), Modifiers::NONE);
        }
        h.click(x, y, Modifiers::NONE);
        assert!(h.viewer.type_tool.editing.is_some(), "({x}, {y})");
        let edited = h.viewer.type_tool.edited_layer() == Some(&layer);
        h.escape();
        edited
    };
    assert!(edits(&mut h, end + 0.11 * em, 180.0));
    assert!(!edits(&mut h, end + 0.3 * em, 180.0));
    assert!(!edits(&mut h, 150.0, 200.0 - line.ascent - 0.07 * em));
    assert!(edits(&mut h, 150.0, 200.0 + 0.28 * em));
    assert!(!edits(&mut h, 150.0, 200.0 + 0.36 * em));
    // A paragraph box: below its only line, new text.
    let para = path(
        &h.run(
            "text.create",
            json!({"comp": h.comp, "text": "Box", "position": [400.0, 100.0], "box_size": [200.0, 200.0]}),
        )["path"],
    );
    let doc = h.doc(&para);
    let (corner, top) = (h.v3(&para, "transform:position"), doc.box_position.unwrap());
    let (x, y) = (corner[0] + top[0] + 20.0, corner[1] + top[1]);
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    h.click(x, y + 30.0, Modifiers::NONE);
    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&para), "its line");
    h.escape();
    for _ in 0..40 {
        h.frame(Vec::new(), Modifiers::NONE);
    }
    // Blank paragraph space starts a new layer only when unselected.
    h.select(&[]);
    h.click(x, y + 170.0, Modifiers::NONE);
    assert!(h.viewer.type_tool.editing.is_some());
    assert_eq!(h.viewer.type_tool.edited_layer(), None, "inside the box");
}

/// Backspace deletes the character before the caret while typing new text,
/// also right after an input method committed, and while it is composing
/// it only takes back the composition (the input method's own key).
#[test]
fn backspace_deletes_while_typing_new_text() {
    let backspace = |pressed| Event::Key {
        key: Key::Backspace,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let mut h = H::new();
    h.tools().lock().set(Tool::TypeHorizontal);
    h.click(100.0, 200.0, Modifiers::NONE);
    h.type_text(vec![Event::Text("BAE 02x".into())]);
    h.type_text(vec![backspace(true), backspace(false)]);
    let r = h.commit_text();
    assert_eq!(one(&r, "text.create")["text"], "BAE 02");

    // After an input method's commit.
    let mut h = H::new();
    h.tools().lock().set(Tool::TypeHorizontal);
    h.click(100.0, 200.0, Modifiers::NONE);
    use egui::ImeEvent;
    h.type_text(vec![Event::Ime(ImeEvent::Preedit {
        text: "ni".into(),
        active_range_chars: None,
    })]);
    h.type_text(vec![
        Event::Ime(ImeEvent::Preedit {
            text: String::new(),
            active_range_chars: None,
        }),
        Event::Ime(ImeEvent::Commit("你x".into())),
    ]);
    h.type_text(vec![backspace(true), backspace(false)]);
    let r = h.commit_text();
    assert_eq!(one(&r, "text.create")["text"], "你");
}

/// The node of the last frame's accessibility tree labelled `label`.
fn access_node(h: &H, label: &str) -> egui::accesskit::NodeId {
    h.access
        .as_ref()
        .expect("accessibility on")
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("no node {label:?}"))
}

fn access_action(node: egui::accesskit::NodeId, action: egui::accesskit::Action) -> Event {
    Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action,
        target_tree: egui::accesskit::TreeId::ROOT,
        target_node: node,
        data: None,
    })
}

/// A press in the viewer that keeps the text being edited (with Cmd, or
/// beside the text: the Type tool moves the layer) holds the keyboard only
/// until it is released. A click or an accessibility press (screen reader,
/// automation) on a panel's font size afterwards takes the keyboard: the
/// typed size changes the characters selected in the viewer, and the text
/// keeps what it had. Before, the held keyboard went back to the text, which
/// took "144". The Character and the Properties panel, drawn before or after
/// the viewer.
#[test]
fn the_font_size_takes_the_keyboard_from_text_being_edited() {
    let key = |key, pressed, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
    let mut failed = Vec::new();
    for panel in ["character", "properties"] {
        for side_first in [false, true] {
            for keep in ["cmd-click on the text", "click beside the text"] {
                for by in ["accessibility", "pointer"] {
                    let what = format!("{panel}, drawn first {side_first}, {keep}, {by}");
                    let mut h = H::new();
                    h.fonts();
                    h.side = Some(match panel {
                        "character" => {
                            Box::new(crate::ae_panels::character::CharacterPanel::default())
                        }
                        _ => Box::new(crate::PropertiesPanel::default()) as Box<dyn Panel>,
                    });
                    h.side_first = side_first;
                    let layer = path(
                        &h.run(
                            "text.create",
                            json!({"comp": h.comp, "text": "Hello", "position": [100.0, 200.0]}),
                        )["path"],
                    );
                    h.tools().lock().set(Tool::TypeHorizontal);
                    h.frame(Vec::new(), Modifiers::NONE);
                    h.click(101.0, 180.0, Modifiers::NONE);
                    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&layer), "{what}");
                    let mut all = Vec::new();
                    // Editing goes on (the layer does not move: no drag).
                    all.push(match keep {
                        "cmd-click on the text" => h.click(101.0, 180.0, cmd),
                        _ => h.click(400.0, 180.0, Modifiers::NONE),
                    });
                    assert_eq!(h.viewer.type_tool.edited_layer(), Some(&layer), "{what}");
                    // Select "ll": to the start, two steps right, two with Shift.
                    for (k, mods, n) in [
                        (Key::Home, Modifiers::NONE, 1),
                        (Key::ArrowRight, Modifiers::NONE, 2),
                        (Key::ArrowRight, Modifiers::SHIFT, 2),
                    ] {
                        for _ in 0..n {
                            all.push(h.frame(vec![key(k, true, mods), key(k, false, mods)], mods));
                        }
                    }
                    all.push(h.frame(Vec::new(), Modifiers::NONE));
                    let label = bae_ui::tr("Set the font size");
                    if by == "accessibility" {
                        let size = access_node(&h, label);
                        all.push(h.frame(
                            vec![access_action(size, egui::accesskit::Action::Click)],
                            Modifiers::NONE,
                        ));
                    } else {
                        let p = h.labeled(label).expect("font size");
                        h.move_to(p, Modifiers::NONE, Vec::new());
                        all.push(h.pointer_button(p, true, Modifiers::NONE));
                        all.push(h.pointer_button(p, false, Modifiers::NONE));
                    }
                    all.push(h.frame(Vec::new(), Modifiers::NONE));
                    all.push(h.frame(vec![Event::Text("144".into())], Modifiers::NONE));
                    all.push(h.frame(
                        vec![
                            key(Key::Enter, true, Modifiers::NONE),
                            key(Key::Enter, false, Modifiers::NONE),
                        ],
                        Modifiers::NONE,
                    ));
                    all.push(h.frame(Vec::new(), Modifiers::NONE));
                    let editing = h.viewer.type_tool.edited_layer().is_some();
                    if editing {
                        // Show what the text took.
                        all.push(h.commit_text());
                    }
                    for r in &all {
                        h.apply(r);
                    }
                    let doc = h.doc(&layer);
                    let got = (
                        editing,
                        doc.text.clone(),
                        doc.style_at(2).font_size,
                        doc.style_at(0).font_size,
                    );
                    let want = (false, "Hello".to_string(), 144.0, doc.style.font_size);
                    if got != want {
                        failed.push(format!(
                            "{what}: (editing, text, “ll” size, “He” size) {got:?}, want {want:?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Characters that are missing in the picture of a text are named under it, with the layer and
/// the font, until they are there.
#[test]
fn characters_missing_in_the_picture_are_told() {
    let mut h = H::new();
    let text = json!({"comp": h.comp, "text": "宋体", "name": "Title", "position": [100.0, 100.0]});
    let layer = path(&h.run("text.create", text)["path"]);
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.viewer.missing_text.said, None);
    let missing = vec![("SomeFont".to_owned(), "体".to_owned())];
    bae_render::testing::draw_text_without(&layer, missing);
    h.frame(Vec::new(), Modifiers::NONE);
    let said = h.viewer.missing_text.said.clone().expect("a line");
    for part in ["“体”", "SomeFont", "Title"] {
        assert!(said.contains(part), "{said}");
    }
    bae_render::testing::draw_text_without(&layer, Vec::new());
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.viewer.missing_text.said, None);
}

/// A variable font has a button beside its style: each axis is set there in numbers, for the
/// characters that are selected, one step each. (Where the system has such a font: macOS.)
#[test]
fn the_axes_of_a_variable_font_are_set_in_the_character_panel() {
    use crate::ae_panels::character;
    let mut h = H::new();
    h.fonts();
    let axes = shared_fonts(|| {
        Some(character::font_axes("Skia-Regular"))
            .filter(|a| !a.is_empty() || !cfg!(target_os = "macos"))
    });
    if axes.is_empty() {
        return;
    }
    let text = h.layer("text");
    let doc = bae_model::TextDocument::new("Axes", "Skia-Regular", 60.0);
    let source = json!({"path": text, "attr": "text:source", "value": serde_json::to_value(Value::TextDocument(Box::new(doc))).unwrap()});
    h.run("attr.set", source);
    h.select(&[&text]);
    h.side = Some(Box::new(character::CharacterPanel::default()));
    h.frame(Vec::new(), Modifiers::NONE);
    h.frame(Vec::new(), Modifiers::NONE);
    h.choose("Variable Font");
    // (Other tests lay out text too: where the font is on its axes can take a moment.)
    let start = std::time::Instant::now();
    h.frame(Vec::new(), Modifiers::NONE);
    while h.labeled("Weight").is_none() {
        assert!(start.elapsed() < std::time::Duration::from_secs(15));
        h.frame(Vec::new(), Modifiers::NONE);
    }
    let r = h.choose("Weight");
    assert!(r.invocations.is_empty(), "the number is open to be typed");
    // (Its field has the keyboard from the next frame on.)
    h.frame(Vec::new(), Modifiers::NONE);
    let typed = vec![Event::Text("2.5".into())];
    h.frame(typed, Modifiers::NONE);
    let r = h.frame(
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        Modifiers::NONE,
    );
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    h.apply(&r);
    let Some(Value::TextDocument(doc)) = h.value(&text, "text:source") else {
        panic!("no text");
    };
    let font = doc.style_at(0).font.clone();
    assert!(font.starts_with("Skia_2.500wght_"), "{font}");
}

#[test]
fn paragraph_selection_handles_follow_ink_inside_the_editable_box() {
    let mut h = H::new();
    h.fonts();
    let layer = path(
        &h.run(
            "text.create",
            json!({
                "comp": h.comp, "text": "Hi", "position": [100.0, 100.0], "box_size": [360.0, 230.0]
            }),
        )["path"],
    );
    h.tools().lock().set(Tool::Selection);
    h.select(&[&layer]);
    h.frame(Vec::new(), Modifiers::NONE);
    let doc = h.doc(&layer);
    let ink = h.layout(&doc).source_rect().expect("visible glyphs");
    assert_eq!(doc.box_size, Some([360.0, 230.0]));
    assert!(ink.width() < 200.0 && ink.height() < 160.0);
    let comp = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
    let m = comp.layer(&layer).unwrap().world_matrix;
    let handles = handle_centers(&h);
    assert_eq!(handles.len(), 8);
    for (x, y) in [(ink.x0, ink.y0), (ink.x1, ink.y1)] {
        let c = m.transform_point3(bae_anim::glam::DVec3::new(x, y, 0.0));
        let want = h.screen(c.x, c.y);
        assert!(
            handles.iter().any(|p| p.distance(want) < 1.5),
            "missing {want:?} in {handles:?}"
        );
    }
}

#[test]
fn hovering_a_style_in_a_floating_panel_previews_without_editing() {
    use crate::ae_panels::{character, text_menu::Selection};
    use egui::{Id, Popup, ViewportId};
    let mut h = H::new();
    h.ctx.set_embed_viewports(false);
    let layer = path(
        &h.run(
            "text.create",
            json!({"comp":h.comp,"text":"Preview","position":[100.,200.]}),
        )["path"],
    );
    h.session().lock().selected_layers = vec![layer.clone()];
    let original = h.doc(&layer).style.font;
    let face = bae_text::FontFace {
        family: "Test".into(),
        postscript_name: "Test-Bold".into(),
        weight: 700.,
        italic: false,
        width: 1.,
        instance: None,
    };
    let id = Id::new("styles");
    let float = ViewportId::from_hash_of("character");
    let menu = |h: &mut H, events, open: bool| {
        let input = RawInput {
            viewport_id: float,
            viewports: [
                (ViewportId::ROOT, Default::default()),
                (float, Default::default()),
            ]
            .into_iter()
            .collect(),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 360.))),
            events,
            ..Default::default()
        };
        let mut requests = PanelRequests::default();
        let panel = PanelId::new("character");
        let mut out = h.ctx.run_ui(input, |ui| {
            let mut cx = PanelContext::new(
                &panel,
                "Character",
                &h.stage,
                &h.author,
                &h.resources,
                &mut requests,
            );
            let button = character::combo(ui, "Regular", 120., "Style");
            if open {
                Popup::open_id(ui.ctx(), id);
            }
            let mut change = json!({});
            character::style_menu(
                &button,
                id,
                &mut cx,
                std::slice::from_ref(&face),
                "Regular",
                "Test",
                &mut change,
            );
            Selection::read(&cx).send(&mut cx, change, character::Gesture::None);
        });
        out.textures_delta.clear();
        let at = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "Bold" => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        });
        (at, requests)
    };
    menu(&mut h, vec![], true);
    let at = menu(&mut h, vec![], true).0.unwrap();
    let hover = vec![Event::PointerMoved(at)];
    for _ in 0..8 {
        assert!(menu(&mut h, hover.clone(), true).1.invocations.is_empty());
    }
    let rendered = |h: &mut H| {
        h.frame(vec![], Modifiers::NONE);
        h.viewer
            .last_comp
            .as_ref()
            .unwrap()
            .layer(&layer)
            .unwrap()
            .text
            .as_ref()
            .unwrap()
            .style
            .font
            .clone()
    };
    assert_eq!(rendered(&mut h), "Test-Bold");
    assert_eq!(h.doc(&layer).style.font, original);
    menu(&mut h, vec![Event::PointerGone], false);
    assert_eq!(rendered(&mut h), original);
    assert!(h.session().lock().scrub.is_none());
}

#[test]
fn leaving_number_commits_font_size_in_both_panels_once() {
    for character in [false, true] {
        let mut h = H::new();
        h.fonts();
        bae_ui::clicks::split_passes(&h.ctx);
        h.side = Some(if character {
            Box::new(crate::ae_panels::character::CharacterPanel::default()) as Box<dyn Panel>
        } else {
            Box::new(crate::PropertiesPanel::default())
        });
        let layer = path(
            &h.run(
                "text.create",
                json!({"comp":h.comp, "text":"Hello", "position":[100.0,200.0]}),
            )["path"],
        );
        h.select(&[&layer]);
        h.frame(Vec::new(), Modifiers::NONE);
        h.frame(Vec::new(), Modifiers::NONE);
        let before = h.doc(&layer).style.font_size;
        let p = h
            .labeled(bae_ui::tr("Set the font size"))
            .expect("font size");
        property_click(&mut h, p);
        let tab = Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let mut edits = 0;
        for input in [vec![Event::Text("123".into()), tab], Vec::new(), Vec::new()] {
            let r = h.frame(input, Modifiers::NONE);
            if !r.invocations.is_empty() {
                edits += r.invocations.len();
                h.apply(&r);
            }
        }
        assert_eq!(
            h.doc(&layer).style.font_size,
            123.,
            "character: {character}"
        );
        assert_eq!(edits, 1);
        h.stage.undo(&h.author).unwrap();
        assert_eq!(h.doc(&layer).style.font_size, before);
    }
}
