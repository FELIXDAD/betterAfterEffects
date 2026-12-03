use super::*;
use egui_kittest::kittest::Queryable as _;

#[test]
fn roto_brush_layer_strokes_and_undo() {
    let mut h = gui_with(Gui::with_app(crate::app_builder().build()));
    comp_with(&mut h, &["motion.layer.new.solid"]);
    let layer = h.state().layers()[0].clone();
    key(&mut h, Modifiers::ALT, Key::W);
    // Layer ▸ Open Layer (AE: the Layer panel shows a layer only once opened).
    h.state_mut()
        .invoke(Invocation::new(bae_ui_motion::actions::ids::OPEN_LAYER));
    settle(&mut h);
    let center = h.root().get_by_label("Object Matte Canvas").rect().center();
    drag(
        &mut h,
        center,
        center + egui::vec2(30., 0.),
        Modifiers::NONE,
    );
    let read = |h: &Ui| {
        let effect = bae_motion::effect::effects_of(h.state().stage(), &layer)
            .into_iter()
            .next()?;
        let prim = h.state().stage().prim(&effect)?;
        match prim.value("param:0000")? {
            bae_model::Value::FloatList(v) => Some(v.clone()),
            _ => None,
        }
    };
    let fg = read(&h).expect("foreground stroke on a new Object Matte effect");
    drag(
        &mut h,
        center + egui::vec2(0., 22.),
        center + egui::vec2(30., 22.),
        Modifiers::ALT,
    );
    let both = read(&h).unwrap();
    assert!(both.len() > fg.len());
    let (background, tail) = both[fg.len()..].as_chunks::<6>();
    assert!(tail.is_empty() && background.iter().all(|s| s[1] < 0.));
    let (modifiers, key_z) = cmd(Key::Z);
    key(&mut h, modifiers, key_z);
    assert_eq!(read(&h), Some(fg));
    key(&mut h, Modifiers::ALT, Key::W);
    let edge = h.get_by_label("Refine Edge Canvas").rect().center();
    drag(&mut h, edge, edge + egui::vec2(15., 20.), Modifiers::NONE);
    let effect = bae_motion::effect::effects_of(h.state().stage(), &layer)[0].clone();
    assert!(
        h.state()
            .stage()
            .prim(&effect)
            .unwrap()
            .value("param:50005")
            .is_some()
    );
    key(&mut h, modifiers, key_z);
    assert!(
        h.state()
            .stage()
            .prim(&effect)
            .unwrap()
            .value("param:50005")
            .is_none()
    );
    key(&mut h, modifiers, key_z);
    assert_eq!(read(&h), None);
}

#[test]
fn freeze_bakes_frames_and_unfreeze_keeps_the_seed_stroke() {
    // EXPERIMENT (branch only): wgpu-hal / D3D12 debug-layer messages to stderr.
    let _log = bae_platform::logging::init(&bae_platform::logging::LogOptions {
        filter: Some("warn".into()),
        ..Default::default()
    });
    let depth = std::env::var("BAE_TEST_FREEZE_DEPTH").unwrap_or_else(|_| "16".into());
    let Some(gpu) = gpu() else { return };
    eprintln!("freeze experiment: depth {depth} on {}", gpu.summary());
    let mut app = crate::app_builder().build();
    let directory = tempfile::tempdir().unwrap();
    let project = bae_ui::files::ProjectFile::default();
    project.set(Some(directory.path().join("freeze.bae")));
    app.insert_resource(project);
    app.get_registry::<dyn bae_gpu::WarmUp>()
        .unwrap()
        .get("vision.sequence")
        .unwrap()
        .run(&gpu)
        .unwrap();
    let mut h = gui_with(Gui::with_app(app));
    comp_with(&mut h, &["motion.layer.new.solid"]);
    let layer = h.state().layers()[0].clone();
    let comp = h.state().active_comp().unwrap();
    let dt = bae_motion::query::comp_info(h.state().stage(), &comp)
        .unwrap()
        .frame_duration()
        .0;
    h.state_mut().dispatch(Invocation::with_params("roto.stroke",serde_json::json!({
        "layer":layer,"time":0,"radius":8.0,"background":false,"points":[[100.,100.],[160.,100.]]
    })));
    let fx = bae_motion::effect::effects_of(h.state().stage(), &layer)[0].clone();
    h.state_mut().dispatch(Invocation::with_params("attr.set_at",serde_json::json!({
        "path":fx,"attr":"param:50001","time":0,"value":bae_model::Value::Vec2([0.,(2*dt) as f64])
    })));
    key(&mut h, Modifiers::ALT, Key::W);
    // Layer ▸ Open Layer (AE: the Layer panel shows a layer only once opened).
    h.state_mut()
        .invoke(Invocation::new(bae_ui_motion::actions::ids::OPEN_LAYER));
    settle(&mut h);
    h.state_mut().dispatch(Invocation::with_params(
        "project.set_settings",
        serde_json::json!({"bit_depth": depth}),
    ));
    settle(&mut h);
    h.get_by_label("Freeze").click();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        settle(&mut h);
        if h.query_by_label("Unfreeze").is_some() {
            break;
        }
        // A failed generation ends the test at once, with the GPU it ran on.
        if let Some(error) = bae_ui_motion::generation_failure(h.state().app.resources()) {
            panic!("freeze failed on {}: {error}", gpu.summary());
        }
        assert!(
            std::time::Instant::now() < until,
            "freeze on {}: {:?}",
            gpu.summary(),
            painted_texts(&h)
        );
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    // The span's end frame is frozen too, as the live effect includes it:
    // frames 0, 1 and 2.
    let pngs: Vec<_> = std::fs::read_dir(directory.path().join("BAE Generated"))
        .unwrap()
        .flatten()
        .flat_map(|sequence| std::fs::read_dir(sequence.path()).unwrap().flatten())
        .filter(|f| f.file_name().to_string_lossy().ends_with(".png"))
        .map(|f| f.path())
        .collect();
    assert_eq!(pngs.len(), 3);
    // At the project's depth (set to 16 bpc above): 16-bit PNGs.
    for png in &pngs {
        let bits = if depth == "16" { 16 } else { 8 };
        assert_eq!(std::fs::read(png).unwrap()[24], bits, "{}", png.display());
    }

    let matte = h
        .state()
        .stage()
        .prim(&fx)
        .unwrap()
        .value("param:50002")
        .and_then(bae_model::Value::as_prim_ref)
        .unwrap()
        .clone();
    assert_eq!(
        h.state().stage().prim(&matte).unwrap().value("enabled"),
        Some(&bae_model::Value::Bool(false))
    );
    // The matte layer goes to the bottom: the layers above keep their
    // numbers, so index-based expressions still find them.
    assert_eq!(
        bae_motion::query::comp_layers(h.state().stage(), &comp),
        [layer.clone(), matte.clone()]
    );
    h.get_by_label("Unfreeze").click();
    settle(&mut h);
    let (undo, _) = h.state().doc.undo_state();
    assert_eq!(undo.as_deref(), Some("Object Matte Freeze Change"));
    assert!(!h.state().stage().has_prim(&matte));
    assert!(
        h.state()
            .stage()
            .prim(&fx)
            .unwrap()
            .value("param:0000")
            .is_some()
    );
}

#[test]
fn content_aware_fill_generates_a_masked_sequence_and_undo_removes_it() {
    use bae_model::Value;
    use serde_json::json;
    let Some(gpu) = gpu() else { return };
    let mut app = crate::app_builder().build();
    let dir = tempfile::tempdir().unwrap();
    let project = bae_ui::files::ProjectFile::default();
    project.set(Some(dir.path().join("fill.bae")));
    app.insert_resource(project);
    app.get_registry::<dyn bae_gpu::WarmUp>()
        .unwrap()
        .get("vision.sequence")
        .unwrap()
        .run(&gpu)
        .unwrap();
    let mut h = gui_with(Gui::with_app(app));
    let run =
        |h: &mut Ui, id: &str, args| h.state_mut().dispatch(Invocation::with_params(id, args));
    run(
        &mut h,
        "comp.create",
        json!({"name":"Fill","width":64,"height":32,"fps":25.,"duration":56448000}),
    );
    let comp = bae_motion::query::comps(h.state().stage())[0].clone();
    h.state().session().lock().open_comp(&comp);
    run(
        &mut h,
        "layer.create",
        json!({"comp":comp,"kind":"solid","color":[1.,0.,0.,1.]}),
    );
    let layer = h.state().layers()[0].clone();
    run(
        &mut h,
        "mask.create",
        json!({"layer":layer,"kind":"rect","mode":"subtract","position":[32,16],"size":[14,10]}),
    );
    h.state().session().lock().selected_layers = vec![layer.clone()];
    h.state_mut().invoke(Invocation::with_params(
        "window.panel",
        json!({"id":"content_aware_fill"}),
    ));
    settle(&mut h);
    let number = h
        .query_all_by_label("Alpha Expansion")
        .map(|node| node.rect())
        .max_by(|a, b| a.right().total_cmp(&b.right()))
        .expect("alpha expansion control")
        .center();
    let end = number + egui::vec2(24., 0.);
    send(&mut h, Event::PointerMoved(number));
    send(
        &mut h,
        Event::PointerButton {
            pos: number,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
    );
    send(&mut h, Event::PointerMoved(end));
    let live = h
        .state()
        .session()
        .lock()
        .scrub
        .as_ref()
        .filter(|edit| edit.path == layer && edit.attr == "vision:fill_expansion")
        .and_then(|edit| edit.value.as_f64())
        .expect("live expansion during drag");
    assert!(live > 0.);
    send(
        &mut h,
        Event::PointerButton {
            pos: end,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    );
    settle(&mut h);
    let expansion = |h: &Ui| {
        h.state()
            .stage()
            .prim(&layer)
            .and_then(|p| p.value("vision:fill_expansion").and_then(Value::as_f64))
            .unwrap_or(0.)
    };
    assert_eq!(expansion(&h), live);
    let (modifiers, z) = cmd(Key::Z);
    key(&mut h, modifiers, z);
    assert_eq!(expansion(&h), 0.);
    // An 8 bpc project: 8-bit PNGs (read below byte by byte).
    h.state_mut().dispatch(Invocation::with_params(
        "project.set_settings",
        json!({"bit_depth": "8"}),
    ));
    settle(&mut h);
    h.get_by_label("Generate Fill Layer").click();
    settle(&mut h);
    // The fill goes on with its panel closed (or hidden behind another tab),
    // and its layer is added when it ends.
    h.state_mut().invoke(Invocation::new("window.close_panel"));
    settle(&mut h);
    assert!(
        h.query_by_label("Generate Fill Layer").is_none(),
        "panel closed"
    );
    // An edit meanwhile does not throw the fill away (it shows the frames
    // as they were when it started).
    run(
        &mut h,
        "attr.set",
        json!({"path": layer, "attr": "transform:opacity", "value": {"type": "float", "value": 50.0}}),
    );
    // With its kernels compiled (by other tests on the shared GPU) the fill
    // can end before the edit: the edit is then the last undo step.
    let fill_first = h.state().layers().len() == 2;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        settle(&mut h);
        if h.state().layers().len() == 2 {
            break;
        }
        if let Some(error) = bae_ui_motion::generation_failure(h.state().app.resources()) {
            panic!("fill failed: {error}");
        }
        assert!(
            std::time::Instant::now() < until,
            "fill: {:?}",
            painted_texts(&h)
        );
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let output = h.state().layers()[0].clone();
    let prim = h.state().stage().prim(&output).unwrap();
    assert_eq!(
        prim.value("parent").and_then(Value::as_prim_ref),
        Some(&layer)
    );
    let asset = prim
        .value("source")
        .and_then(Value::as_prim_ref)
        .unwrap()
        .clone();
    let footage = h.state().stage().prim(&asset).unwrap();
    // Like AE: "Fill 1" footage inside a "Fills" project folder.
    let stage = h.state().stage();
    assert_eq!(bae_motion::query::display_name_of(stage, &asset), "Fill 1");
    assert_eq!(
        bae_motion::query::display_name_of(stage, &asset.parent().unwrap()),
        "Fills"
    );
    let file = std::path::Path::new(
        footage
            .value("file:original")
            .and_then(Value::as_str)
            .unwrap(),
    );
    for name in ["frame_00000000.png", "frame_00000001.png"] {
        let mut png = png::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(file.with_file_name(name)).unwrap(),
        ))
        .read_info()
        .unwrap();
        let mut buf = vec![0; png.output_buffer_size().unwrap()];
        let f = png.next_frame(&mut buf).unwrap();
        assert_eq!((f.width, f.height), (64, 32));
        assert_eq!(f.bit_depth, png::BitDepth::Eight);
        let i = (16 * 64 + 32) * 4;
        assert!(
            buf[i] > 245 && buf[i + 3] > 245,
            "hole filled from red layer, got {:?}",
            &buf[i..i + 4]
        );
        assert_eq!(buf[3], 0, "original outside the mask stays clear");
    }
    let (modifiers, z) = cmd(Key::Z);
    if fill_first {
        key(&mut h, modifiers, z);
    }
    key(&mut h, modifiers, z);
    assert_eq!(h.state().layers(), vec![layer]);
    assert!(!h.state().stage().has_prim(&asset));
}

/// Content-Aware Fill > Create Reference Frame: the current frame filled, as a
/// one-frame still above the target. Touched up (here the file is rewritten
/// green in the hole, as after editing it in an image editor), the next fill
/// follows it.
#[test]
fn reference_frame_is_a_whole_filled_still_that_the_fill_follows() {
    use bae_model::Value;
    use serde_json::json;
    let Some(gpu) = gpu() else { return };
    let mut app = crate::app_builder().build();
    let dir = tempfile::tempdir().unwrap();
    let project = bae_ui::files::ProjectFile::default();
    project.set(Some(dir.path().join("reference.bae")));
    app.insert_resource(project);
    app.get_registry::<dyn bae_gpu::WarmUp>()
        .unwrap()
        .get("vision.sequence")
        .unwrap()
        .run(&gpu)
        .unwrap();
    let mut h = gui_with(Gui::with_app(app));
    let run =
        |h: &mut Ui, id: &str, args| h.state_mut().dispatch(Invocation::with_params(id, args));
    run(
        &mut h,
        "comp.create",
        json!({"name":"Fill","width":64,"height":32,"fps":25.,"duration":56448000}),
    );
    run(&mut h, "project.set_settings", json!({"bit_depth": "8"}));
    let comp = bae_motion::query::comps(h.state().stage())[0].clone();
    h.state().session().lock().open_comp(&comp);
    run(
        &mut h,
        "layer.create",
        json!({"comp":comp,"kind":"solid","color":[1.,0.,0.,1.]}),
    );
    let layer = h.state().layers()[0].clone();
    run(
        &mut h,
        "mask.create",
        json!({"layer":layer,"kind":"rect","mode":"subtract","position":[32,16],"size":[14,10]}),
    );
    h.state().session().lock().selected_layers = vec![layer.clone()];
    h.state_mut().invoke(Invocation::with_params(
        "window.panel",
        json!({"id":"content_aware_fill"}),
    ));
    settle(&mut h);
    let wait_for = |h: &mut Ui, layers: usize| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while h.state().layers().len() < layers {
            settle(h);
            if let Some(error) = bae_ui_motion::generation_failure(h.state().app.resources()) {
                panic!("fill failed: {error}");
            }
            assert!(std::time::Instant::now() < until, "{:?}", painted_texts(h));
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    };
    let png_of = |h: &Ui, layer: &bae_model::PrimPath, name: &str| {
        let stage = h.state().stage();
        let asset = stage
            .prim(layer)
            .and_then(|p| p.value("source").and_then(Value::as_prim_ref).cloned())
            .unwrap();
        let file = stage
            .prim(&asset)
            .and_then(|p| {
                p.value("file:original")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap();
        std::path::Path::new(&file).with_file_name(name)
    };
    let read = |path: &std::path::Path| {
        let mut png = png::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(path).expect("png"),
        ))
        .read_info()
        .unwrap();
        let mut buf = vec![0; png.output_buffer_size().unwrap()];
        let f = png.next_frame(&mut buf).unwrap();
        assert_eq!((f.width, f.height), (64, 32));
        buf
    };
    let centre = (16 * 64 + 32) * 4;

    h.get_by_label("Create Reference Frame").click();
    wait_for(&mut h, 2);
    let reference = h.state().layers()[0].clone();
    let stage = h.state().stage();
    assert_eq!(
        stage
            .prim(&reference)
            .and_then(|p| p.value("vision:reference_frame").and_then(Value::as_bool)),
        Some(true)
    );
    assert_eq!(
        bae_motion::query::display_name_of(stage, &reference),
        "Reference Frame"
    );
    let timing = bae_motion::query::layer_timing(stage, &reference);
    assert_eq!(
        [timing.in_point, timing.out_point],
        [bae_model::Time::ZERO, bae_model::Time::from_seconds(0.04)]
    );
    let file = png_of(&h, &reference, "frame_00000000.png");
    let mut buf = read(&file);
    assert_eq!(&buf[centre..centre + 4], [255, 0, 0, 255], "hole filled");
    assert_eq!(&buf[..4], [255, 0, 0, 255], "the whole layer, not a patch");
    // The touch-up: green where the mask cuts the hole.
    for y in 11..21 {
        for x in 25..39 {
            let i = (y * 64 + x) * 4;
            buf[i..i + 4].copy_from_slice(&[0, 255, 0, 255]);
        }
    }
    let mut enc = png::Encoder::new(std::fs::File::create(&file).unwrap(), 64, 32);
    enc.set_color(png::ColorType::Rgba);
    enc.write_header().unwrap().write_image_data(&buf).unwrap();

    h.get_by_label("Generate Fill Layer").click();
    wait_for(&mut h, 3);
    // Fills go right above the target, under the reference.
    let layers = h.state().layers();
    assert_eq!([&layers[0], &layers[2]], [&reference, &layer]);
    let fill = layers[1].clone();
    for name in ["frame_00000000.png", "frame_00000001.png"] {
        let buf = read(&png_of(&h, &fill, name));
        let p = &buf[centre..centre + 4];
        assert!(p[1] > 245 && p[0] < 10 && p[3] > 245, "{name}: {p:?}");
    }

    // Panel menu > Delete Unused Fill Footage: once the fill layer is gone,
    // its footage leaves the project and its files the disk (AE asks first).
    let frames = png_of(&h, &fill, "frame_00000000.png");
    let source = h
        .state()
        .stage()
        .prim(&fill)
        .and_then(|p| p.value("source").and_then(Value::as_prim_ref).cloned())
        .unwrap();
    run(&mut h, "item.delete", json!({"paths": [fill]}));
    settle(&mut h);
    let panel_menu = bae_ui::a11y::context(&["Content-Aware Fill", "Panel Menu"]);
    let button = h.root().get_by_label(&panel_menu).rect().center();
    click_at(&mut h, button);
    let item = h
        .root()
        .get_by_label("Delete Unused Fill Footage...")
        .rect()
        .center();
    click_at(&mut h, item);
    settle(&mut h);
    assert!(
        painted_texts(&h)
            .iter()
            .any(|t| t.contains("2 unused fill files")),
        "{:?}",
        painted_texts(&h)
    );
    // The dialog's button (drawn over the panels).
    let delete = h
        .query_by_label("Delete Files")
        .expect("Delete Files button")
        .rect()
        .center();
    click_at(&mut h, delete);
    settle(&mut h);
    settle(&mut h);
    assert!(!h.state().stage().has_prim(&source));
    assert!(!frames.exists() && !frames.parent().unwrap().exists());
    // The reference frame is still used: it stays.
    assert!(png_of(&h, &reference, "frame_00000000.png").exists());
}
