use super::*;
use bae_ui_motion::render_queue::ItemStatus;
use egui_kittest::kittest::Queryable as _;

#[test]
fn draft_and_lossless_alpha_render_a_half_size_transparent_animation_movie() {
    let mut app = Gui::new();
    if !app.with_gpu() {
        eprintln!("No GPU adapter for render queue acceptance");
        return;
    }
    let mut h = gui_with(app);
    new_comp(&mut h);
    key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    assert!(find_text(&h, "Queued").is_some());
    for (menu, preset) in [
        ("Render Settings Templates", "Draft Settings"),
        ("Output Module Templates", "Lossless with Alpha"),
    ] {
        queue_control(&h, 1, menu).unwrap().click();
        settle(&mut h);
        h.get_by_role_and_label(egui::accesskit::Role::Button, preset)
            .click();
        settle(&mut h);
    }
    let dir = tempfile::tempdir().unwrap();
    // AE 26: QuickTime Animation, sound as PCM.
    assert!(find_text(&h, "Lossless with Alpha").is_some());
    queue_control(&h, 1, "Output Module").unwrap().click();
    settle(&mut h);
    assert!(find_text(&h, "QuickTime").is_some());
    assert!(find_text(&h, "Animation").is_some());
    assert!(find_text(&h, "24-bit PCM").is_some());
    h.get_by_role_and_label(egui::accesskit::Role::Button, "OK")
        .click();
    settle(&mut h);
    let queue = h.state().render_queue();
    let info = {
        let mut queue = queue.lock();
        let id = queue.items()[0].id;
        let item = queue.item_mut(id).unwrap();
        item.end = item.start;
        item.outputs[0].output = dir.path().join("draft.mov").display().to_string();
        bae_motion::query::comp_info(h.state().stage(), &item.comp).unwrap()
    };
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Render")
        .click();
    settle(&mut h);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while queue.lock().is_running() {
        assert!(std::time::Instant::now() < deadline, "render timed out");
        frame(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let status = queue.lock().items()[0].status.clone();
    settle(&mut h);
    assert!(find_text(&h, "Done").is_some());
    let ItemStatus::Done {
        files: 1, first, ..
    } = status
    else {
        panic!("unexpected queue status: {status:?}");
    };
    let mut source = bae_media::MediaFormats::builtin()
        .open(&first, &Default::default())
        .unwrap();
    let frame = source.decode_cpu(&bae_media::FrameRequest::new(0)).unwrap();
    assert_eq!(
        (frame.width, frame.height),
        (info.width.div_ceil(2), info.height.div_ceil(2))
    );
    assert_eq!(frame.data[3], 0);
    // File > Import brings the movie back as footage with its alpha (BAE
    // decodes Animation itself on every system).
    let picker = super::dialogs::PickOnce(std::sync::Mutex::new(vec![first.clone()]));
    h.state_mut()
        .app
        .insert_resource(bae_ui::files::SharedFilePicker::new(picker));
    key(&mut h, Modifiers::COMMAND, Key::I);
    let stage = h.state().stage();
    let assets = bae_model::PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap();
    let footage = stage
        .children(&assets)
        .into_iter()
        .find(|c| bae_motion::query::display_name_of(stage, c) == "draft.mov")
        .expect("the movie is imported");
    let prim = stage.prim(&footage).unwrap();
    assert_eq!(
        prim.value("has_video").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        prim.value("width").and_then(|v| v.as_f64()),
        Some(f64::from(info.width.div_ceil(2)))
    );
    assert_eq!(
        prim.value("alpha_mode").and_then(|v| v.as_str()),
        Some("straight")
    );
    assert_eq!(
        prim.value("duration").and_then(|v| v.as_time()),
        Some(info.frame_rate.frame_duration())
    );
}
