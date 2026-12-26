use super::*;
use egui_kittest::kittest::Queryable as _;

/// The tests of this program share one list of fonts, to which an opened package
/// adds its own: rows of an open font menu move. So the test that opens one and
/// the one that clicks in the menu take turns.
static FONT_LIST: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn font_list() -> std::sync::MutexGuard<'static, ()> {
    let list = FONT_LIST.lock();
    list.unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn character_menu_uses_preview_size_and_recent_font_count() {
    let _list = font_list();
    let mut fonts = bae_text::FontSystem::new();
    let families = fonts.families();
    let [first, second, third, fourth, ..] = families.as_slice() else {
        return;
    };
    let mut h = gui();
    key(&mut h, Modifiers::COMMAND, Key::Num6);
    settle(&mut h);
    let open = |h: &mut Ui| {
        h.get_by_label("Set the font family").click();
        settle(h);
    };
    open(&mut h);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
    // A family (e.g. Arial on Windows) may also be the current font in
    // the field above the popup. Only menu rows have preview samples.
    let row = |h: &Ui, name: &str| {
        h.get_by_role_and_label(egui::accesskit::Role::Button, name)
            .rect()
    };
    // All of them: until the list has the fonts of the last package, too, it
    // changes once more.
    let listed = |h: &Ui, name: &str| {
        let mut rows = h.query_all_by_role_and_label(egui::accesskit::Role::Button, name);
        rows.next().is_some()
    };
    while ![first, second, third, fourth]
        .into_iter()
        .all(|name| listed(&h, name))
    {
        assert!(
            std::time::Instant::now() < deadline,
            "font picker did not populate"
        );
        settle(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let gap = |h: &Ui| (row(h, fourth).center().y - row(h, third).center().y).abs();
    let preview = |h: &Ui, height: f32| {
        let sample_row = row(h, third);
        h.output().shapes.iter().any(|shape| match &shape.shape {
            egui::Shape::Mesh(mesh) => {
                let rect = mesh.calc_bounds();
                sample_row.contains(rect.center())
                    && (rect.height() - height).abs() < 1.0
                    && matches!(mesh.texture_id, egui::TextureId::Managed(id) if id > 0)
            }
            _ => false,
        })
    };
    // They are drawn in the background, and once more when the list is new.
    let wait_for_preview = |h: &mut Ui, height: f32| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
        while !preview(h, height) {
            assert!(
                std::time::Instant::now() < deadline,
                "font samples did not appear"
            );
            settle(h);
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    };
    wait_for_preview(&mut h, 20.0);
    let small = gap(&h);
    h.get_by_role_and_label(egui::accesskit::Role::Button, second)
        .click();
    settle(&mut h);
    let mut prefs = (*h.state().prefs.current()).clone();
    prefs.set("type.font_preview_size", "extra_large");
    prefs.set("type.recent_fonts_count", "1");
    h.state().prefs.set(prefs.clone()).unwrap();
    open(&mut h);
    assert!(find_text(&h, "Recent Fonts").is_some());
    assert_eq!(
        h.query_all_by_role_and_label(egui::accesskit::Role::Button, second)
            .count(),
        2
    );
    key(&mut h, Modifiers::NONE, Key::Escape);
    prefs.set("type.recent_fonts_count", "0");
    h.state().prefs.set(prefs).unwrap();
    open(&mut h);
    assert!(find_text(&h, "Recent Fonts").is_none());
    assert!(gap(&h) > small + 10.0);
    wait_for_preview(&mut h, 42.0);
}

#[test]
fn opening_a_project_reports_missing_fonts_only_when_enabled() {
    const ABSENT: &str = "BAE-Acceptance-Absent-Font";
    let mut h = gui();
    comp_with(&mut h, &[]);
    let comp = h.state().active_comp().unwrap();
    h.state_mut().dispatch(Invocation::with_params(
        "text.create",
        serde_json::json!({"comp": comp, "text": "字幕", "font": ABSENT, "position": [12, 20]}),
    ));
    assert_eq!(h.state().layers().len(), 1);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("字幕.bae");
    h.state_mut().dialogs.save.push_back(Some(path.clone()));
    h.state_mut().dispatch(Invocation::new(ids::SAVE_AS));
    assert!(path.is_file());
    let open = Invocation::with_params(ids::OPEN_PROJECT, serde_json::json!({"path": path}));
    h.state_mut().dispatch(open.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
    while find_texts(&h, |s| s.contains(ABSENT)).is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "missing-font alert did not open"
        );
        settle(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(!h.state().doc.is_dirty());
    key(&mut h, Modifiers::NONE, Key::Enter);
    let mut prefs = (*h.state().prefs.current()).clone();
    prefs.set("type.do_not_warn_missing_fonts", true);
    h.state().prefs.set(prefs).unwrap();
    h.state_mut().dispatch(open);
    settle(&mut h);
    assert!(!dialog_open(&h));
    assert_eq!(h.state().layers().len(), 1);
}

/// A project opened while BAE still looks for the fonts: nobody is told that one is missing before
/// that is known. Then only the one that is; a font that the system does not list, and whose name
/// says nothing of its family, is not.
#[test]
fn a_font_is_only_missing_once_all_are_known() {
    const TEST: &str = "acceptance::type_preferences::a_font_is_only_missing_once_all_are_known";
    const ABSENT: &str = "BAE-Acceptance-Absent-Font";
    // (Of the whole process: in one of its own.)
    if std::env::var_os("BAE_ACC_CHILD").is_none() {
        let Some((arial, _)) = bae_text::FontSystem::new().font_file("ArialMT") else {
            eprintln!("skipped: needs Arial");
            return;
        };
        let mut data = std::fs::read(arial).unwrap();
        for (from, to) in [
            (&b"ArialMT"[..], &b"QrialMT"[..]),
            (b"\0A\0r\0i\0a\0l\0M", b"\0Q\0r\0i\0a\0l\0M"),
            (b"Arial", b"Zrial"),
            (b"\0A\0r\0i\0a\0l", b"\0Z\0r\0i\0a\0l"),
        ] {
            for at in 0..data.len() - from.len() {
                if data[at..].starts_with(from) {
                    data[at..at + to.len()].copy_from_slice(to);
                }
            }
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("zrial.ttf"), data).unwrap();
        let folder = dir.path().to_str().unwrap();
        in_child(TEST, &[(bae_text::FONT_FOLDERS, folder)]);
        return;
    }
    let names = bae_text::hold_font_names();
    bae_text::fonts_may_come_later();
    // As in the app: this thread does not wait for fonts.
    bae_render::set_interactive_thread(true);
    let mut h = gui();
    comp_with(&mut h, &[]);
    let comp = h.state().active_comp().unwrap();
    for font in ["QrialMT", ABSENT] {
        h.state_mut().dispatch(Invocation::with_params(
            "text.create",
            serde_json::json!({"comp": comp, "text": "字幕", "font": font, "position": [12, 20]}),
        ));
    }
    assert_eq!(h.state().layers().len(), 2);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("字幕.bae");
    h.state_mut().dialogs.save.push_back(Some(path.clone()));
    h.state_mut().dispatch(Invocation::new(ids::SAVE_AS));
    let open = Invocation::with_params(ids::OPEN_PROJECT, serde_json::json!({"path": path}));
    h.state_mut().dispatch(open);
    for _ in 0..60 {
        settle(&mut h);
        assert!(!dialog_open(&h), "nobody knows yet what is missing");
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    drop(names);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
    while find_texts(&h, |s| s.contains(ABSENT)).is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "missing-font alert did not open"
        );
        settle(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let missing = find_texts(&h, |s| s.contains("rialMT"));
    assert!(missing.is_empty(), "it is in a folder of BAE_FONTS");
}

/// A package brings its own fonts: the text is drawn with them, and only the
/// ones that are nowhere are reported.
#[test]
fn a_packages_own_fonts_are_not_missing() {
    let _list = font_list();
    const ABSENT: &str = "BAE-Acceptance-Absent-Font";
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/bae-text/tests/fonts/mixed.ttc");
    let own = bae_text::FontSystem::without_system_fonts()
        .register_font_data(std::fs::read(&file).unwrap())
        .remove(0)
        .postscript_name;
    let dir = tempfile::tempdir().unwrap();
    let (plain, package) = (dir.path().join("字幕.bae"), dir.path().join("字幕.baez"));
    let mut h = gui();
    comp_with(&mut h, &[]);
    let comp = h.state().active_comp().unwrap();
    for font in [&own, ABSENT] {
        h.state_mut().dispatch(Invocation::with_params(
            "text.create",
            serde_json::json!({"comp": comp, "text": "A", "font": font, "position": [12, 20]}),
        ));
    }
    h.state_mut().doc.save_as(&plain).unwrap();
    let font = bae_model::BaezAsset {
        name: "fonts/mixed.ttc".into(),
        source: file,
    };
    let mut project = bae_model::Project::open(&plain).unwrap();
    project.write_baez(&package, &[font]).unwrap();
    h.state_mut().dispatch(Invocation::with_params(
        ids::OPEN_PROJECT,
        serde_json::json!({"path": package}),
    ));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
    let warned = loop {
        let texts = painted_texts(&h);
        if let Some(text) = texts.into_iter().find(|text| text.contains(ABSENT)) {
            break text;
        }
        assert!(std::time::Instant::now() < deadline, "no alert");
        settle(&mut h);
        std::thread::sleep(std::time::Duration::from_millis(15));
    };
    assert!(!warned.contains(&own), "{warned}");
}
