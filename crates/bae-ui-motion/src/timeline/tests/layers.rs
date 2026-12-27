//! Layer commands from the timeline: Animate Text, blending modes, the layer menu, layer selection.

use super::*;

#[test]
fn layer_menu_entries_come_from_the_command_catalog() {
    for (top, title) in [
        ("Edit", "Select Keyframe Label Group"),
        ("Animation", "Track Camera"),
        ("Animation", "Track Mask"),
        ("Layer", "Open Layer Source"),
    ] {
        assert!(
            crate::timeline::catalog_entry(top, title).is_some(),
            "{top} ▸ {title}"
        );
    }
}

#[test]
fn invert_selection_and_select_children() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let a = h.layer.clone();
    let b = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let c = path(&h.run("layer.create", json!({"comp": comp, "kind": "null"}))["path"]);
    let d = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    // c is parented to a, d to c; b is locked.
    h.run(
        "layer.set_parent",
        json!({"layers": [c], "parent": a, "time": 0}),
    );
    h.run(
        "layer.set_parent",
        json!({"layers": [d], "parent": c, "time": 0}),
    );
    h.run(
        "attr.set",
        json!({"path": b, "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    let session = h.session();
    session.lock().selected_layers = vec![a.clone()];
    crate::timeline::select_children(&h.stage, &session);
    let mut sel = session.lock().selected_layers.clone();
    sel.sort();
    let mut want = vec![a.clone(), c.clone(), d.clone()];
    want.sort();
    assert_eq!(sel, want, "children and grandchildren");
    session.lock().selected_layers = vec![c.clone()];
    crate::timeline::invert_layer_selection(&h.stage, &session, &c);
    let mut sel = session.lock().selected_layers.clone();
    sel.sort();
    let mut want = vec![a, d];
    want.sort();
    assert_eq!(sel, want, "the others, without the locked one");
}

#[test]
fn animate_text_adds_an_animator_that_the_timeline_shows() {
    use crate::actions::ids;
    let mut h = H::new();
    let comp = h.comp.clone();
    let text = path(
        &h.run(
            "layer.create",
            json!({"comp": comp, "kind": "text", "text": "Hi"}),
        )["path"],
    );
    h.session().lock().selected_layers = vec![text.clone()];
    let mut tl = h.bars();
    h.session().lock().selected_layers = vec![text.clone()];
    // Animation > Animate Text > Position: one command, one undo step.
    let r = h.action(
        &mut tl,
        Invocation::with_params(ids::ANIMATE_TEXT, json!({"property": "position"})),
    );
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "text.animate");
    h.apply(&r);
    // Text > Animator 1 > Range Selector 1 (Start, End, Offset, Advanced), Position.
    fn labels(nodes: &[crate::props::Node], out: &mut Vec<String>) {
        for n in nodes {
            match n {
                crate::props::Node::Group {
                    label, children, ..
                } => {
                    out.push(label.clone());
                    labels(children, out);
                }
                crate::props::Node::Prop { label, .. } => out.push(label.clone()),
            }
        }
    }
    let mut got = Vec::new();
    labels(&crate::props::layer_tree(&h.stage, &text), &mut got);
    for want in [
        "Animator 1",
        "Range Selector 1",
        "Start",
        "Advanced",
        "Based On",
        "Ease Low",
        "Position",
    ] {
        assert!(got.iter().any(|g| g == want), "{want} in {got:?}");
    }
    assert!(
        !got.iter().any(|g| g == "Fill Color"),
        "only what was added"
    );
    // Add Text Selector and Remove All Text Animators act on the selected text layer.
    h.apply(&h.action(&mut tl, Invocation::new(ids::ADD_TEXT_SELECTOR)));
    let a = bae_motion::text_animators::animators_of(&h.stage, &text);
    assert_eq!(
        bae_motion::text_animators::selectors_of(&h.stage, &a[0]).len(),
        2
    );
    h.apply(&h.action(&mut tl, Invocation::new(ids::REMOVE_ALL_TEXT_ANIMATORS)));
    assert!(bae_motion::text_animators::animators_of(&h.stage, &text).is_empty());
    // The catalog greys what does not render yet.
    let animate = |p: &str| {
        crate::catalog::menu_items()
            .into_iter()
            .find(|(_, it)| it.action == ids::ANIMATE_TEXT && it.params.contains(p))
            .map(|(_, it)| it.status.works())
    };
    assert_eq!(animate("\"position\""), Some(true));
    assert_eq!(animate("\"skew\""), Some(true));
    assert_eq!(animate("\"blur\""), Some(true));
    // All Transform Properties: AE's seven in one new animator.
    h.session().lock().selected_layers = vec![text.clone()];
    h.apply(&h.action(
        &mut tl,
        Invocation::with_params(ids::ANIMATE_TEXT, json!({"property": "all_transform"})),
    ));
    let a = bae_motion::text_animators::animators_of(&h.stage, &text);
    let set: Vec<&str> = [
        "animator:anchor_point",
        "animator:position",
        "animator:scale",
        "animator:skew",
        "animator:skew_axis",
        "animator:rotation",
        "animator:opacity",
    ]
    .into_iter()
    .filter(|attr| query::attr_spec(&h.stage, &a[0], attr).is_some())
    .collect();
    assert_eq!(set.len(), 7, "{set:?}");
    // Per-character 3D: Rotation comes as X, Y and Z Rotation (AE).
    h.run(
        "text.per_character_3d",
        json!({"layers": [text], "enabled": true}),
    );
    h.apply(&h.action(
        &mut tl,
        Invocation::with_params(ids::ANIMATE_TEXT, json!({"property": "rotation"})),
    ));
    let mut got = Vec::new();
    labels(&crate::props::layer_tree(&h.stage, &text), &mut got);
    for want in ["X Rotation", "Y Rotation", "Z Rotation"] {
        assert!(got.iter().any(|g| g == want), "{want} in {got:?}");
    }
    // Variable Font Axes: AE's "Font Axis @0", named after the axis.
    h.run(
        "text.animate",
        json!({"layers": [text], "property": "font_axes", "axes": ["wght", "XOPQ"]}),
    );
    let mut got = Vec::new();
    labels(&crate::props::layer_tree(&h.stage, &text), &mut got);
    for want in ["Font Axis Weight", "Font Axis XOPQ"] {
        assert!(got.iter().any(|g| g == want), "{want} in {got:?}");
    }
}

#[test]
fn blending_mode_menu_sets_and_steps_the_selected_layers() {
    use crate::actions::ids;
    let mut h = H::new();
    let comp = h.comp.clone();
    let a = h.layer.clone();
    let b = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    h.session().lock().selected_layers = vec![a.clone(), b.clone()];
    let mut tl = h.bars();
    h.session().lock().selected_layers = vec![a.clone(), b.clone()];
    let mode = |h: &H, l: &PrimPath| query::static_value(&h.stage.prim(l).unwrap(), "blend_mode");
    // Every mode of the menu is one the model and renderer take.
    for (_, it) in crate::catalog::menu_items() {
        if it.action == ids::BLENDING_MODE {
            assert!(it.status.works(), "{}", it.title);
            let m: Json = serde_json::from_str(it.params).unwrap();
            let r = h.action(
                &mut tl,
                Invocation::with_params(ids::BLENDING_MODE, m.clone()),
            );
            assert_eq!(r.invocations.len(), 1, "one step for both layers");
            h.apply(&r);
            let want = Some(Value::Enum(m["mode"].as_str().unwrap().into()));
            assert_eq!(mode(&h, &a), want);
            assert_eq!(mode(&h, &b), want);
        }
    }
    // Next / Previous Blending Mode step through the menu order and wrap.
    h.apply(&h.action(
        &mut tl,
        Invocation::with_params(ids::BLENDING_MODE, json!({"mode": "normal"})),
    ));
    h.apply(&h.action(
        &mut tl,
        Invocation::with_params(ids::BLENDING_MODE_STEP, json!({"step": 1})),
    ));
    assert_eq!(mode(&h, &a), Some(Value::Enum("dissolve".into())));
    h.apply(&h.action(
        &mut tl,
        Invocation::with_params(ids::BLENDING_MODE_STEP, json!({"step": -1})),
    ));
    h.apply(&h.action(
        &mut tl,
        Invocation::with_params(ids::BLENDING_MODE_STEP, json!({"step": -1})),
    ));
    assert_eq!(mode(&h, &a), Some(Value::Enum("luminescent_premul".into())));
}

#[test]
fn group_names_select_contents_for_duplicate_copy_paste_and_delete() {
    use crate::actions::ids;
    let mut h = H::new();
    let comp = h.comp.clone();
    let out = h.run(
        "shape.add",
        json!({"comp": comp, "kind": "rect", "position": [0.0, 0.0], "size": [100.0, 50.0]}),
    );
    let (layer, group) = (path(&out["layer"]), path(&out["group"]));
    let contents = layer.child("contents").unwrap();
    let names = |h: &H| -> Vec<String> {
        h.stage
            .children(&contents)
            .iter()
            .map(|c| query::display_name_of(&h.stage, c))
            .collect()
    };
    let mut tl = TimelinePanel::default();
    tl.expanded.insert(layer.to_string());
    tl.expanded.insert(format!("{layer}#contents"));
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let id = format!("{layer}#{group}");
    let row = |tl: &TimelinePanel| {
        tl.last_groups
            .iter()
            .find(|(g, ..)| *g == id)
            .cloned()
            .unwrap_or_else(|| panic!("{id} not drawn: {:?}", tl.last_groups))
    };
    // The name selects the row and does not expand it; only the arrow does.
    let (_, twirl, name) = row(&tl);
    h.click(&mut tl, name, Modifiers::NONE);
    assert_eq!(h.session().lock().selected_groups, [id.as_str()]);
    assert!(!tl.expanded.contains(&id));
    h.click(&mut tl, twirl, Modifiers::NONE);
    assert!(tl.expanded.contains(&id));
    assert_eq!(h.session().lock().selected_groups, [id.as_str()]);

    // Cmd/Ctrl+D: "Rectangle 2" above the original, one undo step.
    let r = h.action(&mut tl, Invocation::new(ids::DUPLICATE));
    assert_eq!(r.invocations.len(), 1);
    h.apply(&r);
    assert_eq!(names(&h), ["Rectangle 2", "Rectangle 1"]);
    h.undo();
    assert_eq!(names(&h), ["Rectangle 1"]);

    // Copy, then Paste with the group selected: the next number, above it.
    h.action(&mut tl, Invocation::new(ids::COPY));
    let r = h.action(&mut tl, Invocation::new(ids::PASTE));
    h.apply(&r);
    assert_eq!(names(&h), ["Rectangle 2", "Rectangle 1"]);
    // Paste with only the layer selected: on top of its contents.
    h.session().lock().selected_groups.clear();
    h.apply(&h.action(&mut tl, Invocation::new(ids::PASTE)));
    assert_eq!(names(&h), ["Rectangle 3", "Rectangle 2", "Rectangle 1"]);

    // Delete removes the selected group, not the layer.
    h.session().lock().selected_groups = vec![id.clone()];
    h.apply(&h.action(&mut tl, Invocation::new(ids::DELETE)));
    assert_eq!(names(&h), ["Rectangle 3", "Rectangle 2"]);
    assert!(h.stage.has_prim(&layer));
    assert!(h.session().lock().selected_groups.is_empty());

    // Masks: Duplicate puts "Mask 2" below; Paste onto a layer without masks
    // makes its first one, keeping the name.
    let solid = h.layer.clone();
    let mask = path(
        &h.run(
            "mask.create",
            json!({"layer": solid, "kind": "rect", "position": [10.0, 10.0], "size": [20.0, 20.0]}),
        )["mask"],
    );
    let masks = |h: &H, l: &PrimPath| -> Vec<String> {
        h.stage
            .children(&l.child("masks").unwrap())
            .iter()
            .map(|c| query::display_name_of(&h.stage, c))
            .collect()
    };
    {
        let s = h.session();
        let mut s = s.lock();
        s.selected_groups = vec![format!("{solid}#{mask}")];
        s.selected_layers = vec![solid.clone()];
    }
    h.apply(&h.action(&mut tl, Invocation::new(ids::DUPLICATE)));
    assert_eq!(masks(&h, &solid), ["Mask 1", "Mask 2"]);
    h.action(&mut tl, Invocation::new(ids::COPY));
    {
        let s = h.session();
        let mut s = s.lock();
        s.selected_groups.clear();
        s.selected_layers = vec![layer.clone()];
    }
    h.apply(&h.action(&mut tl, Invocation::new(ids::PASTE)));
    assert_eq!(masks(&h, &layer), ["Mask 1"]);
}

#[test]
fn empty_outline_space_and_deselect_all_clear_the_selection() {
    let mut h = H::new();
    h.keys(ROT, &[(0.0, float(0.0)), (1.0, float(90.0))]);
    let layer = h.layer.clone();
    let mut tl = h.bars();
    let select = |h: &H| {
        let s = h.session();
        let mut s = s.lock();
        s.selected_layers = vec![layer.clone()];
        s.selected_props = vec![(layer.clone(), ROT.to_owned())];
    };
    // A click in the outline below the last row (AE: deselects everything).
    select(&h);
    h.click(&mut tl, pos2(40.0, 700.0), Modifiers::NONE);
    {
        let s = h.session();
        let s = s.lock();
        assert!(s.selected_layers.is_empty() && s.selected_props.is_empty());
    }
    // Edit > Deselect All (F2, Cmd/Ctrl+Shift+A) clears properties too.
    select(&h);
    h.action(&mut tl, Invocation::new(crate::actions::ids::DESELECT_ALL));
    let s = h.session();
    let s = s.lock();
    assert!(s.selected_layers.is_empty() && s.selected_props.is_empty());
}

#[test]
fn e_reveals_the_effects_group_with_its_effects() {
    use crate::actions::ids;
    let mut h = H::new();
    let layer = h.layer.clone();
    let folder = layer.child("effects").unwrap();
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
    let mut tl = h.bars();
    h.session().lock().reveal.clear();
    let groups = |h: &mut H, tl: &mut TimelinePanel| {
        let s = h.session();
        let s = s.lock();
        tl.group_rows(&h.stage, &h.comp, &s)
    };
    // E: Effects, open, with Gaussian Blur (collapsed) under it.
    let r = h.action(
        &mut tl,
        Invocation::with_params(ids::REVEAL, json!({"what": "effects", "add": false})),
    );
    assert!(r.invocations.is_empty());
    let shown = groups(&mut h, &mut tl);
    assert_eq!(
        shown,
        [format!("{layer}#effects"), format!("{layer}#{blur}")]
    );
    // E again hides it.
    h.action(
        &mut tl,
        Invocation::with_params(ids::REVEAL, json!({"what": "effects", "add": false})),
    );
    assert!(groups(&mut h, &mut tl).is_empty());
    // E and P keys are bound.
    let bound = |key: &str| {
        crate::actions::bindings()
            .bindings
            .iter()
            .any(|b| b.chord == bae_ui::Chord::parse(key).unwrap() && b.action == ids::REVEAL)
    };
    assert!(bound("E") && bound("Shift+E"));
}

/// #599: Rename on the Timeline's empty space renames the comp in the Project
/// panel (AE 26).
#[test]
fn timeline_blank_rename_asks_the_project_panel() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let mut requests = PanelRequests::default();
    let id = PanelId::new("timeline");
    let session = h.session();
    {
        let mut cx = PanelContext::new(
            &id,
            "timeline",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        super::super::rename_comp(&mut cx, &session, &comp);
    }
    assert!(
        requests.open.iter().any(|p| p.kind() == "project"),
        "{:?}",
        requests.open
    );
    let s = session.lock();
    assert_eq!(s.selected_items, vec![comp.clone()]);
    assert_eq!(s.rename_item.as_ref(), Some(&comp));
    drop(s);
    let _ = &mut h;
}

/// The Chinese of an English UI string, from the tables the app registers.
fn zh_of(en: &str) -> String {
    crate::i18n::all()
        .into_iter()
        .chain(crate::catalog::menu_zh().iter().copied())
        .find(|(e, _)| *e == en)
        .map(|(_, z)| z.to_owned())
        .unwrap_or_else(|| panic!("no Chinese for {en:?}"))
}

/// #596: a property name's right-click menu matches AE 26 zh_CN (Anchor Point
/// and Position, no keyframes): titles, separators and greying. Add Property
/// to Essential Graphics is enabled in AE; the panel is not built yet.
#[test]
fn property_name_menu_matches_ae() {
    let h = H::new();
    let ae: [(Option<&str>, bool); 15] = [
        (Some("编辑值..."), true),
        (Some("编辑属性..."), false),
        (Some("单独尺寸"), true),
        (None, true),
        (Some("添加关键帧"), true),
        (Some("移除所有关键帧"), false),
        (Some("上一关键帧"), false),
        (Some("下一关键帧"), false),
        (None, true),
        (Some("重置"), true),
        (Some("编辑表达式"), true),
        (Some("仅复制表达式"), true),
        (Some("在效果控件中显示"), false),
        (Some("关键帧辅助"), true),
        (Some("向基本图形添加属性"), true),
    ];
    for attr in ["transform:anchor_point", POS] {
        let ours = crate::timeline::menus::property_menu_entries(
            &h.stage,
            &h.layer,
            attr,
            Time::ZERO,
            crate::timeline::menus::MenuPlace::Timeline,
        );
        assert_eq!(ours.len(), ae.len(), "{attr}");
        for ((title, enabled), (ae_title, ae_enabled)) in ours.iter().zip(ae) {
            assert_eq!(title.map(zh_of).as_deref(), ae_title, "{attr}");
            if ae_title != Some("向基本图形添加属性") {
                assert_eq!(*enabled, ae_enabled, "{attr}: {ae_title:?}");
            }
        }
    }
}

/// #596: a right-click on a property's value shows the property name's menu;
/// one on the Parent & Link column pops the parent list, the layer itself
/// greyed (AE 26, #591 batches 14/15).
#[test]
fn value_and_parent_column_right_click_menus() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let first = h.layer.clone();
    let second = path(&h.run("layer.create", json!({"comp": comp, "kind": "null"}))["path"]);
    let mut tl = TimelinePanel::default();
    {
        let s = h.session();
        let mut s = s.lock();
        s.graph_editor = false;
        s.reveal.insert(
            first.clone(),
            crate::session::Reveal::Attrs(vec![POS.into()]),
        );
    }
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let find = |h: &H, text: &str| {
        h.painted_text
            .as_ref()
            .unwrap()
            .iter()
            .rev()
            .find(|(s, _)| s == text)
            .map(|(_, r)| r.center())
    };
    let right_click = |h: &mut H, tl: &mut TimelinePanel, p: Pos2| {
        let right = |down| Event::PointerButton {
            pos: p,
            button: PointerButton::Secondary,
            pressed: down,
            modifiers: Modifiers::NONE,
        };
        h.frame(
            tl,
            vec![Event::PointerMoved(p), right(true)],
            Modifiers::NONE,
        );
        h.frame(tl, vec![right(false)], Modifiers::NONE);
        h.frame(tl, Vec::new(), Modifiers::NONE);
    };
    // Position's value text (the solid sits at the comp centre).
    let value = h
        .painted_text
        .as_ref()
        .unwrap()
        .iter()
        .find(|(s, _)| s.starts_with("320"))
        .map(|(_, r)| r.center())
        .expect("position value");
    let edit_value = bae_ui::tr("Edit Value...");
    assert!(find(&h, edit_value).is_none());
    right_click(&mut h, &mut tl, value);
    assert!(find(&h, edit_value).is_some(), "property menu on the value");
    h.frame(&mut tl, vec![press(egui::Key::Escape)], Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);

    // The solid (layer 2 after the null) under its own Parent & Link "None".
    let none = bae_ui::tr("None");
    let nones: Vec<Pos2> = h
        .painted_text
        .as_ref()
        .unwrap()
        .iter()
        .filter(|(s, _)| s == none)
        .map(|(_, r)| r.center())
        .collect();
    assert_eq!(nones.len(), 2, "one dropdown per layer");
    let solid_row = *nones.iter().max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    right_click(&mut h, &mut tl, solid_row);
    let solid_name = query::display_name_of(&h.stage, &first);
    let null_name = query::display_name_of(&h.stage, &second);
    let own = find(&h, &format!("2. {solid_name}")).expect("own entry");
    // Greyed: picking the layer itself does nothing.
    h.click(&mut tl, own, Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let parent = |h: &H| {
        h.stage
            .prim(&first)
            .and_then(|p| p.value("parent").and_then(|v| v.as_prim_ref().cloned()))
    };
    assert_eq!(parent(&h), None);
    if find(&h, &format!("1. {null_name}")).is_none() {
        right_click(&mut h, &mut tl, solid_row);
    }
    let other = find(&h, &format!("1. {null_name}")).expect("other layer entry");
    let r = h.click(&mut tl, other, Modifiers::NONE);
    h.apply(&r);
    assert_eq!(parent(&h), Some(second));
}

/// #596: the Graph Editor's empty-space menu matches AE 26 zh_CN.
#[test]
fn graph_area_menu_matches_ae() {
    let ae = [
        Some("自动缩放高度以适合视图"),
        Some("显示选择的属性"),
        None,
        Some("显示动画属性"),
        Some("显示图表编辑器集"),
        Some("自动选择图表类型"),
        Some("编辑值图表"),
        None,
        Some("编辑速度图表"),
        Some("显示参考图表"),
        Some("对齐"),
        Some("显示音频波形"),
        Some("显示图层的入点/出点"),
        None,
        Some("显示图层标记"),
        Some("显示图表工具技巧"),
        Some("显示表达式编辑器"),
    ];
    let ours: Vec<Option<String>> = crate::graph::AREA_MENU
        .iter()
        .map(|t| t.map(zh_of))
        .collect();
    assert_eq!(ours, ae.map(|t| t.map(str::to_owned)));
}

/// = and - zoom the time with the Composition panel in front too, as ; does
/// (AE has them among the comp's keys, not the Timeline's alone).
#[test]
fn time_zooms_from_the_composition_panel() {
    use crate::actions::ids;
    let mut h = H::new();
    let mut tl = TimelinePanel::default();
    let mut viewer = crate::viewer::CompositionViewer::new(None);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    tl.zoom = 0.5;
    for (id, zoom) in [(ids::ZOOM_IN_TIME, 0.6), (ids::ZOOM_OUT_TIME, 0.5)] {
        let mut requests = PanelRequests::default();
        let panel = PanelId::new("viewer");
        let mut cx = PanelContext::new(
            &panel,
            "viewer",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        cx.focused = true;
        assert!(viewer.on_action(&Invocation::new(id), &mut cx), "{id}");
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
        assert!((tl.zoom - zoom).abs() < 1e-6, "{id}: {}", tl.zoom);
    }
}

/// ; zooms to frames and back, Shift+; to the whole comp and back, Ctrl+`
/// opens and closes every property of the selected layer, Ctrl+Alt+V pastes
/// layers at the CTI (AE).
#[test]
fn zoom_twirl_and_paste_at_time_shortcuts() {
    use crate::actions::ids;
    let mut h = H::new();
    let comp = h.comp.clone();
    let solid = h.layer.clone();
    let mut tl = TimelinePanel::default();
    h.session().lock().selected_layers = vec![solid.clone()];
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let run = |h: &mut H, tl: &mut TimelinePanel, id: &str| {
        let r = h.action(tl, Invocation::new(id));
        h.apply(&r);
    };
    run(&mut h, &mut tl, ids::ZOOM_FRAMES);
    assert_eq!(tl.zoom, 1.0);
    run(&mut h, &mut tl, ids::ZOOM_FRAMES);
    assert_eq!(tl.zoom, 0.0);
    tl.zoom = 0.5;
    run(&mut h, &mut tl, ids::ZOOM_TOGGLE);
    assert_eq!(tl.zoom, 0.0);
    run(&mut h, &mut tl, ids::ZOOM_TOGGLE);
    assert_eq!(tl.zoom, 0.5);
    // Ctrl+`: the layer and its Transform group open; again: closed.
    run(&mut h, &mut tl, ids::TWIRL);
    assert!(tl.expanded.contains(solid.as_str()));
    assert!(
        tl.expanded.iter().any(|id| id.ends_with("#transform")),
        "{:?}",
        tl.expanded
    );
    run(&mut h, &mut tl, ids::TWIRL);
    assert!(tl.expanded.is_empty(), "{:?}", tl.expanded);
    // Shift+` (Twirl and Preserve Visibility): P's Position folds away and
    // comes back; plain Twirl then shows the whole layer, the reveal gone.
    let twirl = |h: &mut H, tl: &mut TimelinePanel, explode: bool, preserve: bool| {
        let params = json!({"explode": explode, "preserve_solo": preserve});
        let r = h.action(tl, Invocation::with_params(ids::TWIRL, params));
        h.apply(&r);
    };
    let shown = |h: &H, tl: &mut TimelinePanel| {
        let s = h.session();
        let s = s.lock();
        tl.prop_rows(&h.stage, &h.comp, &s)
    };
    let position = vec![(solid.clone(), "transform:position".to_owned())];
    let reveal = json!({"what": "transform:position", "add": false});
    h.action(&mut tl, Invocation::with_params(ids::REVEAL, reveal));
    assert_eq!(shown(&h, &mut tl), position);
    twirl(&mut h, &mut tl, false, true);
    assert!(shown(&h, &mut tl).is_empty());
    twirl(&mut h, &mut tl, false, true);
    assert_eq!(shown(&h, &mut tl), position);
    twirl(&mut h, &mut tl, false, false);
    assert!(h.session().lock().reveal.is_empty());
    assert_eq!(
        tl.expanded,
        std::collections::HashSet::from([solid.to_string()])
    );
    // Copy, then Ctrl+Alt+V at 2 s: the copy starts at 2 s.
    run(&mut h, &mut tl, ids::COPY);
    let info = query::comp_info(&h.stage, &comp).unwrap();
    h.session().lock().set_time(&info, Time::from_seconds(2.0));
    let before = query::comp_layers(&h.stage, &comp);
    run(&mut h, &mut tl, ids::PASTE_AT_TIME);
    let pasted: Vec<PrimPath> = query::comp_layers(&h.stage, &comp)
        .into_iter()
        .filter(|l| !before.contains(l))
        .collect();
    assert_eq!(pasted.len(), 1);
    assert_eq!(
        query::layer_timing(&h.stage, &pasted[0]).in_point,
        Time::from_seconds(2.0)
    );
}

/// The parent pick whip with AE's modifiers: Shift moves the layer onto its
/// new parent; Cmd/Ctrl-click removes the parent.
#[test]
fn parent_pick_whip_shift_and_cmd_click() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let solid = h.layer.clone();
    let nul = path(&h.run("layer.create", json!({"comp": comp, "kind": "null"}))["path"]);
    h.run(
        "attr.set",
        json!({"path": nul, "attr": "transform:position", "value": {"type": "vec3", "value": [100.0, 50.0, 0.0]}}),
    );
    let mut tl = TimelinePanel::default();
    h.session().lock().graph_editor = false;
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let nones = |h: &H| -> Vec<Rect> {
        let mut v: Vec<Rect> = h
            .painted_text
            .as_ref()
            .unwrap()
            .iter()
            .filter(|(s, _)| s == bae_ui::tr("None"))
            .map(|(_, r)| *r)
            .collect();
        v.sort_by(|a, b| a.center().y.total_cmp(&b.center().y));
        v
    };
    let rows = nones(&h);
    assert_eq!(rows.len(), 2);
    // The solid is layer 2; its pick whip sits left of its Parent dropdown.
    let whip = |r: Rect| pos2(r.left() - 18.0, r.center().y);
    let r = h.drag(&mut tl, whip(rows[1]), rows[0].center(), Modifiers::SHIFT);
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    assert_eq!(r.invocations[0].params["move_to_parent"], true);
    h.apply(&r);
    let parent = |h: &H| {
        h.stage
            .prim(&solid)
            .and_then(|p| p.value("parent").and_then(|v| v.as_prim_ref().cloned()))
    };
    assert_eq!(parent(&h), Some(nul.clone()));
    let e = bae_anim::evaluate_comp(&h.stage, &comp, Time::ZERO).unwrap();
    // The solid's anchor lands on the null's anchor.
    let anchor_on_screen = |l: &PrimPath| {
        let a = match query::attr_spec(&h.stage, l, "transform:anchor_point")
            .and_then(|s| s.value.clone())
            .or_else(|| {
                h.stage
                    .prim(l)
                    .and_then(|v| query::static_value(&v, "transform:anchor_point"))
            }) {
            Some(Value::Vec3(a)) => bae_anim::glam::DVec3::from_array(a),
            _ => bae_anim::glam::DVec3::ZERO,
        };
        e.layer(l).unwrap().world_matrix.transform_point3(a)
    };
    let (s_at, n_at) = (anchor_on_screen(&solid), anchor_on_screen(&nul));
    assert!((s_at - n_at).length() < 1e-6, "{s_at} vs {n_at}");
    // Cmd/Ctrl-click the pick whip: no parent.
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let r = h.click(&mut tl, whip(rows[1]), cmd());
    h.apply(&r);
    assert_eq!(parent(&h), None);
}

/// Return renames the topmost selected layer, the numpad Enter opens it (AE:
/// Open Layer Source); Zoom to Work Area (Mac Option+;) fits the work area
/// into the time graph.
#[test]
fn return_renames_and_zoom_to_work_area_fits_it() {
    use crate::actions::ids;
    let mut h = H::new();
    let layer = h.layer.clone();
    let comp = h.comp.clone();
    h.run(
        "comp.set_work_area",
        json!({"comp": comp, "start": Time::from_seconds(2.0), "end": Time::from_seconds(4.0)}),
    );
    let mut tl = h.bars();
    h.session().lock().selected_layers = vec![layer.clone()];
    // The numpad Enter: its Open Layer Source opens the Layer panel, and as a
    // key it is not the Timeline's Return.
    let r = h.action(&mut tl, Invocation::new(ids::OPEN_SOURCE));
    assert!(r.open.iter().any(|p| p.kind() == "layer"), "{:?}", r.open);
    h.frame(&mut tl, vec![pad_enter()], Modifiers::NONE);
    assert_eq!(tl.renaming(), None);
    h.frame(&mut tl, vec![press(egui::Key::Enter)], Modifiers::NONE);
    assert_eq!(tl.renaming(), Some(&layer));
    h.action(&mut tl, Invocation::new(ids::ZOOM_WORK_AREA));
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let (start, span) = tl.shown_span(&info);
    assert!(
        (start.as_seconds() - 2.0).abs() < 0.05 && (span.as_seconds() - 2.0).abs() < 0.05,
        "{start:?} {span:?}"
    );
}

/// An effect dragged in from Effects & Presets (its row holds egui's drag)
/// over a layer's bar or its columns: the layer takes it, its name lit like a
/// selected one (AE 26); empty Timeline space does not; a release applies it
/// to that layer.
/// The pointer on a layer's row: the viewer marks that layer (AE 26);
/// off the rows nothing is marked.
#[test]
fn the_hovered_layer_row_is_recorded_for_the_viewer() {
    let mut h = H::new();
    let mut tl = TimelinePanel::default();
    h.session().lock().graph_editor = false;
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let bar = bar_rect(&tl, &h.layer);
    h.frame(
        &mut tl,
        vec![Event::PointerMoved(pos2(60.0, bar.center().y))],
        Modifiers::NONE,
    );
    assert_eq!(h.session().lock().timeline_hover, Some(h.layer.clone()));
    h.frame(
        &mut tl,
        vec![Event::PointerMoved(pos2(60.0, bar.bottom() + 200.0))],
        Modifiers::NONE,
    );
    assert_eq!(h.session().lock().timeline_hover, None);
}

#[test]
fn an_effect_dragged_onto_a_layer_row_is_applied_to_it() {
    let mut h = H::new();
    let mut tl = TimelinePanel::default();
    h.session().lock().graph_editor = false;
    h.session().lock().selected_layers.clear();
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    crate::drag_feedback::install(&h.ctx);
    let bar = bar_rect(&tl, &h.layer);
    h.ctx.set_dragged_id(egui::Id::new("effects & presets row"));
    egui::DragAndDrop::set_payload(
        &h.ctx,
        crate::effects::EffectDrag::Effect("ADBE Gaussian Blur 2".into()),
    );
    let over = |h: &mut H, tl: &mut TimelinePanel, at: Pos2| {
        h.frame(tl, vec![Event::PointerMoved(at)], Modifiers::NONE);
        crate::drag_feedback::accepted(&h.ctx)
    };
    assert!(over(&mut h, &mut tl, bar.center()), "its bar");
    assert!(
        over(&mut h, &mut tl, pos2(40.0, bar.center().y)),
        "its switches"
    );
    assert!(
        !over(&mut h, &mut tl, pos2(bar.center().x, bar.bottom() + 200.0)),
        "below the layers"
    );
    over(&mut h, &mut tl, bar.center());
    let r = h.frame(
        &mut tl,
        vec![
            Event::PointerMoved(bar.center()),
            button(bar.center(), false, Modifiers::NONE),
        ],
        Modifiers::NONE,
    );
    let apply = r
        .invocations
        .iter()
        .find(|i| i.id == "effect.apply")
        .expect("the drop applies it");
    assert_eq!(apply.params["layers"], json!([h.layer]));
    // AE: the row's layer becomes the selected one, and Effect Controls
    // comes to the front.
    assert_eq!(h.session().lock().selected_layers, vec![h.layer.clone()]);
    assert!(r.invocations.iter().any(
        |i| i.id == bae_ui::action::ids::OPEN_PANEL && i.id_param() == Some("effect_controls")
    ));
}

/// Effects dragged off a layer (Effect Controls headers, Timeline effect
/// rows) onto another layer's row are copied there (AE), the selected ones
/// together; dropped on their own layer's row nothing is copied.
#[test]
fn effects_dragged_onto_another_layer_row_are_copied_to_it() {
    let mut h = H::new();
    let source = h.layer.clone();
    let folder = source.child("effects").unwrap();
    h.run(
        "prim.create",
        json!({"path": folder, "prim_type": "Folder"}),
    );
    let effects: Vec<PrimPath> = ["Gaussian_Blur", "Tint"]
        .iter()
        .map(|n| {
            let e = folder.child(n).unwrap();
            h.run("prim.create", json!({"path": e, "prim_type": "Effect"}));
            e
        })
        .collect();
    let target = path(&h.run("layer.create", json!({"comp": h.comp, "kind": "solid"}))["path"]);
    let mut tl = TimelinePanel::default();
    h.session().lock().graph_editor = false;
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    crate::drag_feedback::install(&h.ctx);
    h.session().lock().select_effects(effects.clone());
    let drag = crate::effects::dragged(&h.stage, &h.session(), &effects[1]);
    let drop_on = |h: &mut H, tl: &mut TimelinePanel, layer: &PrimPath| {
        let bar = bar_rect(tl, layer);
        h.ctx.set_dragged_id(egui::Id::new("effect header"));
        egui::DragAndDrop::set_payload(&h.ctx, drag.clone());
        h.frame(tl, vec![Event::PointerMoved(bar.center())], Modifiers::NONE);
        let r = h.frame(
            tl,
            vec![
                Event::PointerMoved(bar.center()),
                button(bar.center(), false, Modifiers::NONE),
            ],
            Modifiers::NONE,
        );
        r.invocations.into_iter().find(|i| i.id == "effect.paste")
    };
    let paste = drop_on(&mut h, &mut tl, &target).expect("copied onto the other layer");
    assert_eq!(paste.params["layers"], json!([target]));
    assert_eq!(
        paste.params["effects"].as_array().unwrap().len(),
        2,
        "both selected effects"
    );
    assert!(
        drop_on(&mut h, &mut tl, &source).is_none(),
        "not onto their own layer"
    );
}

#[test]
fn cmd_click_twirl_opens_and_closes_everything_inside() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let out = h.run(
        "shape.add",
        json!({"comp": comp, "kind": "rect", "position": [0.0, 0.0], "size": [100.0, 50.0]}),
    );
    let (layer, group) = (path(&out["layer"]), path(&out["group"]));
    let contents = format!("{layer}#contents");
    let group_id = format!("{layer}#{group}");
    let mut tl = h.bars();
    let y = tl
        .last_bars
        .iter()
        .find(|(p, _)| *p == layer)
        .unwrap()
        .1
        .center()
        .y;
    let twirl = pos2(5.0 + 63.0 + 7.0, y);
    h.click(&mut tl, twirl, Modifiers::COMMAND);
    for id in [layer.as_str(), &contents, &group_id] {
        assert!(tl.expanded.contains(id), "{id} opened: {:?}", tl.expanded);
    }
    assert!(
        tl.expanded.len() > 4,
        "transforms open too: {:?}",
        tl.expanded
    );
    h.click(&mut tl, twirl, Modifiers::COMMAND);
    assert!(tl.expanded.is_empty(), "{:?}", tl.expanded);

    // On a group: only that group and what is inside it.
    h.click(&mut tl, twirl, Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let (_, contents_twirl, _) = tl
        .last_groups
        .iter()
        .find(|(g, ..)| *g == contents)
        .cloned()
        .unwrap();
    h.click(&mut tl, contents_twirl, Modifiers::COMMAND);
    for id in [&group_id, &format!("{group_id}#transform")] {
        assert!(tl.expanded.contains(id), "{id} opened: {:?}", tl.expanded);
    }
    // What a group has is right below it, without a row Contents of its own (AE 26.2.1).
    let inner = format!("{group_id}#contents");
    assert!(!tl.expanded.contains(&inner), "{:?}", tl.expanded);
    assert!(!tl.expanded.contains(&format!("{layer}#transform")));
}

/// AE: a click on a layer's label swatch opens the Label menu; Select Label
/// Group there selects every layer with that color.
#[test]
fn label_swatch_opens_the_label_menu_with_select_label_group() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let a = h.layer.clone();
    let b = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let c = path(&h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    for (l, label) in [(&a, 3), (&b, 5), (&c, 3)] {
        h.run(
            "attr.set",
            json!({"path": l, "attr": "label", "value": {"type": "int", "value": label}}),
        );
    }
    let mut tl = h.bars();
    h.painted_text = Some(Vec::new());
    let swatch = tl
        .last_label
        .iter()
        .find(|(p, _)| *p == a)
        .unwrap()
        .1
        .center();
    h.click(&mut tl, swatch, Modifiers::NONE);
    assert_eq!(h.session().lock().selected_layers, std::slice::from_ref(&a));
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let item = h
        .painted_text
        .as_ref()
        .unwrap()
        .iter()
        .find(|(s, _)| s == bae_ui::tr("Select Label Group"))
        .map(|(_, r)| r.center())
        .expect("Label menu open");
    let r = h.click(&mut tl, item, Modifiers::NONE);
    let inv = r.invocations.into_iter().next().expect("menu item invoked");
    assert_eq!(inv.id, crate::actions::ids::SELECT_LABEL_GROUP);
    h.action(&mut tl, inv);
    let mut sel = h.session().lock().selected_layers.clone();
    sel.sort();
    let mut want = vec![a, c];
    want.sort();
    assert_eq!(sel, want);
}

/// AE: Alt/Opt+Shift-click a group or property name hides it from the
/// outline; twirling the layer or a reveal key shows it again.
#[test]
fn alt_shift_click_hides_a_row_from_the_outline() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let out = h.run(
        "shape.add",
        json!({"comp": comp, "kind": "rect", "position": [0.0, 0.0], "size": [100.0, 50.0]}),
    );
    let layer = path(&out["layer"]);
    h.session().lock().selected_layers = vec![layer.clone()];
    let mut tl = TimelinePanel::default();
    tl.expanded.insert(layer.to_string());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let transform = format!("{layer}#transform");
    let group = |tl: &TimelinePanel| {
        tl.last_groups
            .iter()
            .find(|(g, ..)| *g == transform)
            .cloned()
    };
    let (_, _, name) = group(&tl).expect("Transform drawn");
    h.click(&mut tl, name, Modifiers::ALT | Modifiers::SHIFT);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert!(group(&tl).is_none(), "Transform hidden");
    assert!(
        tl.last_groups
            .iter()
            .any(|(g, ..)| g.ends_with("#contents"))
    );
    assert!(
        h.session().lock().selected_groups.is_empty(),
        "hiding does not select"
    );
    let y = tl
        .last_bars
        .iter()
        .find(|(p, _)| *p == layer)
        .unwrap()
        .1
        .center()
        .y;
    let twirl = pos2(5.0 + 63.0 + 7.0, y);
    h.click(&mut tl, twirl, Modifiers::NONE);
    h.click(&mut tl, twirl, Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert!(group(&tl).is_some(), "twirling shows it again");

    // A property: P, then hide Position; a reveal key resets what is hidden.
    let reveal = |h: &mut H, tl: &mut TimelinePanel, what: &str| {
        h.action(
            tl,
            Invocation::with_params(crate::actions::ids::REVEAL, json!({"what": what})),
        );
        h.frame(tl, Vec::new(), Modifiers::NONE);
    };
    h.painted_text = Some(Vec::new());
    reveal(&mut h, &mut tl, "transform:position");
    let label = |h: &H, text: &str| {
        h.painted_text
            .as_ref()
            .unwrap()
            .iter()
            .find(|(s, _)| s == bae_ui::tr(text))
            .map(|(_, r)| r.center())
    };
    let position = label(&h, "Position").expect("Position shown");
    h.click(&mut tl, position, Modifiers::ALT | Modifiers::SHIFT);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    assert!(label(&h, "Position").is_none(), "Position hidden");
    assert!(h.session().lock().selected_props.is_empty());
    // P toggles: off, then on again with nothing hidden.
    reveal(&mut h, &mut tl, "transform:position");
    reveal(&mut h, &mut tl, "transform:position");
    assert!(label(&h, "Position").is_some(), "P shows it again");
}

/// AE 26.2: layers paste in the order they were selected, the first on top
/// (above the topmost selected layer, or at the top with none selected).
#[test]
fn layers_paste_in_selection_order() {
    use crate::actions::ids;
    let mut h = H::new();
    let comp = h.comp.clone();
    h.run("layer.delete", json!({"layers": [h.layer]}));
    for n in (1..=5).rev() {
        h.run(
            "layer.create",
            json!({"comp": comp, "kind": "solid", "name": format!("L{n}")}),
        );
    }
    let names = |h: &H| -> Vec<String> {
        query::comp_layers(&h.stage, &comp)
            .iter()
            .map(|l| query::display_name_of(&h.stage, l))
            .collect()
    };
    let by_name = |h: &H, n: &str| {
        query::comp_layers(&h.stage, &comp)
            .into_iter()
            .find(|l| query::display_name_of(&h.stage, l) == n)
            .unwrap()
    };
    assert_eq!(names(&h), ["L1", "L2", "L3", "L4", "L5"]);
    let mut tl = h.bars();
    let order = ["L4", "L1", "L3"].map(|n| by_name(&h, n)).to_vec();
    h.session().lock().selected_layers = order;
    let r = h.action(&mut tl, Invocation::new(ids::CUT));
    h.apply(&r);
    h.session().lock().selected_layers.clear();
    let r = h.action(&mut tl, Invocation::new(ids::PASTE));
    h.apply(&r);
    let order: Vec<String> = names(&h)
        .iter()
        .map(|n| n.trim_end_matches(" 2").to_owned())
        .collect();
    assert_eq!(order, ["L4", "L1", "L3", "L2", "L5"]);
}

/// AE: keypad digits typed quickly select layer 1–999 (numpad 0 then counts
/// as a digit, not Preview); with Shift they toggle that layer in the
/// selection held when typing began.
#[test]
fn keypad_digits_select_layers_past_nine() {
    use crate::actions::ids;
    let mut h = H::new();
    let comp = h.comp.clone();
    for _ in 0..11 {
        h.run("layer.create", json!({"comp": comp, "kind": "null"}));
    }
    let layers = query::comp_layers(&h.stage, &comp);
    assert_eq!(layers.len(), 12);
    let mut tl = h.bars();
    let digit = |h: &mut H, tl: &mut TimelinePanel, n: u64, toggle: bool| {
        h.action(
            tl,
            Invocation::with_params(ids::SELECT_LAYER_N, json!({"index": n, "toggle": toggle})),
        );
    };
    let zero = |h: &mut H, tl: &mut TimelinePanel, shift: bool| {
        let preview = if shift { "shift_numpad0" } else { "numpad0" };
        h.action(
            tl,
            Invocation::with_params(ids::PLAY, json!({"preview": preview})),
        );
    };
    let selected = |h: &H| h.session().lock().selected_layers.clone();
    digit(&mut h, &mut tl, 1, false);
    assert_eq!(selected(&h), [layers[0].clone()]);
    digit(&mut h, &mut tl, 2, false);
    assert_eq!(selected(&h), [layers[11].clone()], "1, 2: layer 12");
    h.session().lock().layer_number = None;
    digit(&mut h, &mut tl, 1, false);
    zero(&mut h, &mut tl, false);
    assert_eq!(selected(&h), [layers[9].clone()], "1, 0: layer 10");
    assert!(!h.session().lock().is_playing());
    // Shift: toggles in the selection held before the digits.
    h.session().lock().layer_number = None;
    h.session().lock().selected_layers = vec![layers[2].clone()];
    digit(&mut h, &mut tl, 1, true);
    assert_eq!(selected(&h), [layers[2].clone(), layers[0].clone()]);
    zero(&mut h, &mut tl, true);
    assert_eq!(selected(&h), [layers[2].clone(), layers[9].clone()]);
}

/// AE: Arrange (Cmd/Ctrl+Alt+Up/Down, Cmd/Ctrl+]/[) with masks selected moves
/// the masks, not the layer.
#[test]
fn arrange_moves_the_selected_masks() {
    use crate::actions::ids;
    let mut h = H::new();
    let solid = h.layer.clone();
    for x in [10.0, 40.0, 70.0] {
        h.run(
            "mask.create",
            json!({"layer": solid, "kind": "rect", "position": [x, 10.0], "size": [20.0, 20.0]}),
        );
    }
    let masks = |h: &H| -> Vec<String> {
        h.stage
            .children(&solid.child("masks").unwrap())
            .iter()
            .map(|m| query::display_name_of(&h.stage, m))
            .collect()
    };
    assert_eq!(masks(&h), ["Mask 1", "Mask 2", "Mask 3"]);
    let third = h.stage.children(&solid.child("masks").unwrap())[2].clone();
    let mut tl = h.bars();
    {
        let s = h.session();
        let mut s = s.lock();
        s.selected_layers = vec![solid.clone()];
        s.selected_groups = vec![format!("{solid}#{third}")];
    }
    let r = h.action(
        &mut tl,
        Invocation::with_params(ids::ORDER, json!({"to": "forward"})),
    );
    h.apply(&r);
    assert_eq!(masks(&h), ["Mask 1", "Mask 3", "Mask 2"]);
    let r = h.action(
        &mut tl,
        Invocation::with_params(ids::ORDER, json!({"to": "front"})),
    );
    h.apply(&r);
    assert_eq!(masks(&h), ["Mask 3", "Mask 1", "Mask 2"]);
    h.undo();
    assert_eq!(masks(&h), ["Mask 1", "Mask 3", "Mask 2"]);
}

/// AE: Return with a shape group (or an effect or mask) selected renames it,
/// not its layer.
#[test]
fn return_renames_the_selected_group() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let out = h.run(
        "shape.add",
        json!({"comp": comp, "kind": "rect", "position": [0.0, 0.0], "size": [100.0, 50.0]}),
    );
    let (layer, group) = (path(&out["layer"]), path(&out["group"]));
    let mut tl = TimelinePanel::default();
    tl.expanded.insert(layer.to_string());
    tl.expanded.insert(format!("{layer}#contents"));
    {
        let s = h.session();
        let mut s = s.lock();
        s.selected_layers = vec![layer.clone()];
        s.selected_groups = vec![format!("{layer}#{group}")];
    }
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, vec![press(egui::Key::Enter)], Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, vec![Event::Text("Box".into())], Modifiers::NONE);
    let r = h.frame(&mut tl, vec![press(egui::Key::Enter)], Modifiers::NONE);
    h.apply(&r);
    assert_eq!(query::display_name_of(&h.stage, &group), "Box");
    assert_ne!(query::display_name_of(&h.stage, &layer), "Box");
}

/// AE: in the Timeline Shift-click selects the masks from the one clicked last
/// to this one; Cmd/Ctrl-click toggles one.
#[test]
fn shift_click_selects_a_range_of_masks() {
    let mut h = H::new();
    let solid = h.layer.clone();
    for x in [10.0, 40.0, 70.0] {
        h.run(
            "mask.create",
            json!({"layer": solid, "kind": "rect", "position": [x, 10.0], "size": [20.0, 20.0]}),
        );
    }
    let masks = h.stage.children(&solid.child("masks").unwrap());
    let ids: Vec<String> = masks.iter().map(|m| format!("{solid}#{m}")).collect();
    let mut tl = TimelinePanel::default();
    h.session().lock().reveal.clear();
    tl.expanded.insert(solid.to_string());
    tl.expanded.insert(format!("{solid}#masks"));
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let name = |tl: &TimelinePanel, id: &str| {
        tl.last_groups
            .iter()
            .find(|(g, ..)| g == id)
            .map(|(_, _, n)| *n)
            .expect("drawn")
    };
    let at = name(&tl, &ids[0]);
    h.click(&mut tl, at, Modifiers::NONE);
    let at = name(&tl, &ids[2]);
    h.click(&mut tl, at, Modifiers::SHIFT);
    assert_eq!(h.session().lock().selected_groups, ids);
    let at = name(&tl, &ids[1]);
    h.click(&mut tl, at, Modifiers::COMMAND);
    assert_eq!(
        h.session().lock().selected_groups,
        [ids[0].clone(), ids[2].clone()]
    );
    // A mask's Lock switch (the layer's lock column): a locked mask is not
    // selected by a click or a range (AE).
    let lock = egui::pos2(5.0 + 15.0 * 3.5, name(&tl, &ids[1]).y);
    let r = h.click(&mut tl, lock, Modifiers::NONE);
    h.apply(&r);
    assert!(crate::masks::locked(&h.stage, &masks[1]));
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let at = name(&tl, &ids[0]);
    h.click(&mut tl, at, Modifiers::NONE);
    let at = name(&tl, &ids[1]);
    h.click(&mut tl, at, Modifiers::COMMAND);
    assert_eq!(h.session().lock().selected_groups, [ids[0].clone()]);
    let at = name(&tl, &ids[2]);
    h.click(&mut tl, at, Modifiers::SHIFT);
    assert_eq!(
        h.session().lock().selected_groups,
        [ids[0].clone(), ids[2].clone()]
    );
}

/// AE: a shape layer's Contents row has the Add menu of the Tools panel; a
/// pick adds the item to the selected group, else to the layer.
#[test]
fn the_contents_row_add_menu_adds_to_the_selected_group() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let out = h.run(
        "shape.add",
        json!({"comp": comp, "kind": "rect", "position": [0.0, 0.0], "size": [100.0, 50.0]}),
    );
    let (layer, group) = (path(&out["layer"]), path(&out["group"]));
    {
        let s = h.session();
        let mut s = s.lock();
        s.selected_layers = vec![layer.clone()];
        s.selected_groups = vec![format!("{layer}#{group}")];
    }
    let mut tl = TimelinePanel::default();
    tl.expanded.insert(layer.to_string());
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let at = |h: &H, text: &str| {
        h.painted_text
            .as_ref()
            .unwrap()
            .iter()
            .find(|(s, _)| s.starts_with(text))
            .map(|(_, r)| r.center())
            .unwrap_or_else(|| panic!("no {text} in {:?}", h.painted_text))
    };
    let add = at(&h, bae_ui::tr("Add:"));
    h.click(&mut tl, add, Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let fill = at(&h, bae_ui::tr("Fill"));
    let r = h.click(&mut tl, fill, Modifiers::NONE);
    let inv = r
        .invocations
        .iter()
        .find(|i| i.id == "shape.add_item")
        .unwrap_or_else(|| panic!("{:?}", r.invocations));
    assert_eq!(inv.params["targets"], json!([group]));
    assert_eq!(inv.params["item"], "fill");
}

/// AE 26.2: right-click a mask row and the composition menu opens, its
/// Rename renaming the mask; right-click a shape's path and Layer ▸ Mask and
/// Shape Path opens (Convert To Bezier Path for a parametric path). Both
/// select the row.
#[test]
fn mask_and_shape_rows_have_ae_right_click_menus() {
    let mut h = H::new();
    let solid = h.layer.clone();
    h.run(
        "mask.create",
        json!({"layer": solid, "kind": "rect", "position": [100.0, 50.0], "size": [100.0, 50.0]}),
    );
    let mask = h.stage.children(&solid.child("masks").unwrap())[0].clone();
    let comp = h.comp.clone();
    let out = h.run(
        "shape.add",
        json!({"comp": comp, "kind": "rect", "position": [0.0, 0.0], "size": [100.0, 50.0]}),
    );
    let (shape, group) = (path(&out["layer"]), path(&out["group"]));
    let rect = h.stage.children(&group.child("contents").unwrap())[0].clone();
    let mut tl = TimelinePanel::default();
    for id in [
        solid.to_string(),
        format!("{solid}#masks"),
        shape.to_string(),
        format!("{shape}#contents"),
        format!("{shape}#{group}"),
    ] {
        tl.expanded.insert(id);
    }
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let row = |tl: &TimelinePanel, id: &str| {
        tl.last_groups
            .iter()
            .find(|(g, ..)| g == id)
            .map(|(_, _, name)| *name)
            .unwrap_or_else(|| panic!("{id} not drawn: {:?}", tl.last_groups))
    };
    let find = |h: &H, text: &str| {
        h.painted_text
            .as_ref()
            .unwrap()
            .iter()
            .rev()
            .find(|(s, _)| s == text)
            .map(|(_, r)| r.center())
    };
    let right_click = |h: &mut H, tl: &mut TimelinePanel, p: Pos2| {
        let right = |down| Event::PointerButton {
            pos: p,
            button: PointerButton::Secondary,
            pressed: down,
            modifiers: Modifiers::NONE,
        };
        h.frame(
            tl,
            vec![Event::PointerMoved(p), right(true)],
            Modifiers::NONE,
        );
        h.frame(tl, vec![right(false)], Modifiers::NONE);
        h.frame(tl, Vec::new(), Modifiers::NONE);
    };
    let mask_id = format!("{solid}#{mask}");
    let at = row(&tl, &mask_id);
    right_click(&mut h, &mut tl, at);
    assert_eq!(
        h.session().lock().selected_groups,
        std::slice::from_ref(&mask_id)
    );
    let rename = find(&h, bae_ui::tr("Rename")).expect("Rename in the mask's menu");
    h.click(&mut tl, rename, Modifiers::NONE);
    assert_eq!(
        tl.rename_group.as_ref().map(|(g, _)| g.as_str()),
        Some(mask_id.as_str())
    );
    tl.rename_group = None;
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let rect_id = format!("{shape}#{rect}");
    let at = row(&tl, &rect_id);
    right_click(&mut h, &mut tl, at);
    assert_eq!(h.session().lock().selected_groups, [rect_id]);
    let convert = find(&h, bae_ui::tr("Convert To Bezier Path")).expect("the shape menu");
    let r = h.click(&mut tl, convert, Modifiers::NONE);
    assert!(
        r.invocations
            .iter()
            .any(|i| i.id == crate::path_menu::CONVERT),
        "{:?}",
        r.invocations
    );
}

/// The layer list (numbers, parent menu labels) is kept across edits that
/// change no layer's name or parent nor the list (a nudge, a value changed):
/// no walk over every layer after each one. A rename, a new parent and a
/// new layer show.
#[test]
fn the_layer_list_is_kept_across_value_edits() {
    use crate::timeline::TimelineLayers;
    use std::sync::Arc;
    let mut h = H::new();
    let comp = h.comp.clone();
    let a = h.layer.clone();
    let b = path(&h.run("layer.create", json!({"comp": comp, "kind": "null"}))["path"]);
    // The stage keeps its change journal once asked (the panels ask).
    let _ = h.stage.changes_since(h.stage.revision());
    let mut tl = TimelinePanel::default();
    let first = tl.layer_list(&h.stage, &comp);
    h.run(
        "attr.set",
        json!({"path": a, "attr": "transform:position",
               "value": {"type": "vec3", "value": [10.0, 20.0, 0.0]}}),
    );
    let kept = tl.layer_list(&h.stage, &comp);
    assert!(Arc::ptr_eq(&first, &kept), "a value edit keeps the list");
    let fresh = |h: &H| {
        let l = TimelinePanel::default().layer_list(&h.stage, &comp);
        (
            l.paths.clone(),
            l.parent_numbers.clone(),
            l.parent_labels.clone(),
        )
    };
    let shown = |l: &TimelineLayers| {
        (
            l.paths.clone(),
            l.parent_numbers.clone(),
            l.parent_labels.clone(),
        )
    };
    assert_eq!(shown(&kept), fresh(&h));
    h.run(
        "attr.set",
        json!({"path": b, "attr": "name", "value": {"type": "string", "value": "Boss"}}),
    );
    let renamed = tl.layer_list(&h.stage, &comp);
    assert!(!Arc::ptr_eq(&kept, &renamed));
    assert_eq!(shown(&renamed), fresh(&h));
    assert!(renamed.parent_labels.iter().any(|l| l.ends_with("Boss")));
    h.run(
        "layer.set_parent",
        json!({"layers": [a], "parent": b, "time": 0}),
    );
    let parented = tl.layer_list(&h.stage, &comp);
    assert_eq!(shown(&parented), fresh(&h));
    assert!(parented.parent_numbers.iter().any(|n| *n != 0));
    h.run("layer.create", json!({"comp": comp, "kind": "solid"}));
    let added = tl.layer_list(&h.stage, &comp);
    assert_eq!(shown(&added), fresh(&h));
    assert_eq!(added.paths.len(), 3);
}

/// Replaceable media: the layer menu publishes a layer's source, and a
/// Project item dropped on the property's row in a pre-comp layer is shown
/// there (instead of becoming a layer); a comp that holds it is refused.
#[test]
fn a_project_item_dropped_on_a_media_property_is_shown_there() {
    use crate::project::ItemDrag;
    let mut h = H::new();
    let comp = |h: &mut H, name: &str, size: u32| {
        let params = json!({"name": name, "width": size, "height": 60, "fps": 25});
        PrimPath::new(h.run("comp.create", params)["path"].as_str().unwrap()).unwrap()
    };
    let (red, blue) = (comp(&mut h, "Red", 100), comp(&mut h, "Blue", 60));
    let slot = comp(&mut h, "Slot", 200);
    let layer = |h: &mut H, comp: &PrimPath, source: &PrimPath| {
        let params = json!({"comp": comp, "kind": "pre_comp", "source": source});
        PrimPath::new(h.run("layer.create", params)["path"].as_str().unwrap()).unwrap()
    };
    let clip = layer(&mut h, &slot, &red);
    let main = h.comp.clone();
    let shown = layer(&mut h, &main, &slot);
    let session = h.session();
    session.lock().selected_layers = vec![clip.clone()];
    assert_eq!(
        crate::essential_graphics::media_to_add(&h.stage, &session),
        std::slice::from_ref(&clip)
    );
    h.run("essential.add", json!({"path": clip, "attr": "source"}));
    assert!(crate::essential_graphics::media_to_add(&h.stage, &session).is_empty());
    session.lock().selected_layers.clear();
    let attr = bae_model::essential::properties(&h.stage, &slot)[0].override_attr();
    let mut tl = TimelinePanel::default();
    tl.expanded.insert(shown.to_string());
    tl.expanded.insert(format!("{shown}#essential"));
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let rows = tl.prop_rows(&h.stage, &main, &session.lock());
    assert!(rows.contains(&(shown.clone(), attr.clone())), "{rows:?}");
    // The property has the published layer's name.
    h.painted_text = Some(Vec::new());
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let texts = h.painted_text.take().unwrap();
    let row = texts.iter().find(|(t, _)| t == "Red").expect("drawn").1;
    let row = row.center();
    let mut drop = |h: &mut H, item: &PrimPath| {
        egui::DragAndDrop::set_payload(&h.ctx, ItemDrag(vec![item.clone()]));
        h.frame(&mut tl, vec![Event::PointerMoved(row)], Modifiers::NONE);
        let release = Event::PointerButton {
            pos: row,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        };
        h.frame(&mut tl, vec![release], Modifiers::NONE)
    };
    let r = drop(&mut h, &blue);
    let ids: Vec<_> = r.invocations.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["essential.replace_media"]);
    h.apply(&r);
    let view = h.stage.prim(&shown).unwrap();
    let item = view.value(&attr).unwrap().as_prim_ref().unwrap();
    assert_eq!(
        bae_motion::essential_media::shown_item(&h.stage, item),
        blue
    );
    let r = drop(&mut h, &main);
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
}

/// The eye on the rows of a shape group, an item in it, a text animator and
/// its selector (AE): a click turns it off and on again, one undo step each;
/// a property row has none.
#[test]
fn shape_items_and_text_animators_have_an_eye() {
    let mut h = H::new();
    let comp = h.comp.clone();
    let shape = path(&h.run("layer.create", json!({"comp": comp, "kind": "shape"}))["path"]);
    h.run(
        "shape.add_item",
        json!({"targets": [shape], "item": "group"}),
    );
    let group = h
        .stage
        .children(&shape.child("contents").unwrap())
        .remove(0);
    h.run(
        "shape.add_item",
        json!({"targets": [group], "item": "fill"}),
    );
    let fill = h
        .stage
        .children(&group.child("contents").unwrap())
        .remove(0);
    let text = path(
        &h.run(
            "text.create",
            json!({"comp": comp, "text": "Hi", "position": [10, 50]}),
        )["path"],
    );
    h.run(
        "text.animate",
        json!({"layers": [text], "property": "opacity"}),
    );
    let animator = bae_motion::text_animators::animators_of(&h.stage, &text).remove(0);
    let selector = bae_motion::text_animators::selectors_of(&h.stage, &animator).remove(0);
    let mut tl = TimelinePanel::default();
    let rows = [&group, &fill, &animator, &selector].map(|p| crate::session::group_id(p).unwrap());
    for id in [
        shape.to_string(),
        format!("{shape}#contents"),
        text.to_string(),
        format!("{text}#text"),
    ]
    .into_iter()
    .chain(rows.clone())
    {
        tl.expanded.insert(id);
    }
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    let on = |h: &H, p: &PrimPath| {
        h.stage.prim(p).unwrap().value("enabled") != Some(&Value::Bool(false))
    };
    for (id, prim) in rows.iter().zip([&group, &fill, &animator, &selector]) {
        let eye = |tl: &TimelinePanel| {
            let row = tl.last_groups.iter().find(|(g, ..)| g == id);
            let at = row.unwrap_or_else(|| panic!("{id} not drawn: {:?}", tl.last_groups));
            pos2(5.0 + 15.0 * 0.5, at.1.y)
        };
        for want in [false, true] {
            let p = eye(&tl);
            let r = h.click(&mut tl, p, Modifiers::NONE);
            assert_eq!(r.invocations.len(), 1, "{id}");
            h.apply(&r);
            assert_eq!(on(&h, prim), want, "{id}");
            h.frame(&mut tl, Vec::new(), Modifiers::NONE);
        }
        h.undo();
        assert!(!on(&h, prim));
        h.undo();
        assert!(on(&h, prim));
        h.frame(&mut tl, Vec::new(), Modifiers::NONE);
    }
}

/// AE: a guide layer has a mark between its type and its name, which moves
/// over for it; a screen reader hears it.
#[test]
fn a_guide_layer_has_its_mark_before_the_name() {
    let mut h = H::new();
    let layer = h.layer.clone();
    let name = query::display_name_of(&h.stage, &layer);
    h.painted_text = Some(Vec::new());
    let name_at = |h: &mut H, tl: &mut TimelinePanel| {
        h.frame(tl, Vec::new(), Modifiers::NONE);
        let shown = |s: &str| s == name || s == format!("[{name}]");
        let text = h.painted_text.as_ref().unwrap();
        text.iter().find(|(s, _)| shown(s)).unwrap().1.left()
    };
    let heard = |h: &mut H, tl: &mut TimelinePanel| {
        let labels = h.labels(tl);
        labels
            .iter()
            .any(|l| l.contains(&name) && l.ends_with(bae_ui::tr("Guide Layer")))
    };
    let mut tl = h.bars();
    let plain = name_at(&mut h, &mut tl);
    assert!(!heard(&mut h, &mut tl));
    h.run(
        "attr.set",
        json!({"path": layer, "attr": "guide", "value": {"type": "bool", "value": true}}),
    );
    assert_eq!(name_at(&mut h, &mut tl) - plain, 16.0);
    assert!(heard(&mut h, &mut tl));
}
