//! Project-panel location of moved footage, including native AE control projects.
use super::*;

fn locate_from_project(h: &mut Ui, item: &PrimPath, chosen: PathBuf) {
    h.state().session().lock().selected_items = vec![item.clone()];
    h.state_mut()
        .app
        .insert_resource(SharedFilePicker::new(PickOnce(std::sync::Mutex::new(
            vec![chosen],
        ))));
    h.state_mut().workspace.focus_panel("project");
    assert!(h.state_mut().menu("menu.file.replace_footage.file"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !h
        .state()
        .dispatched
        .iter()
        .any(|inv| inv.id == "asset.set_files")
    {
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            h.state().outcomes
        );
        frame(h);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn locate_a_sequence_frame_restores_the_missing_sibling_as_one_edit() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("工程目录");
    std::fs::create_dir(&bundle).unwrap();
    let old = bundle.join("旧位置");
    let new = bundle.join("新位置");
    std::fs::create_dir(&old).unwrap();
    for name in ["shot_1001.png", "shot_1002.png", "still.png"] {
        std::fs::write(old.join(name), PNG).unwrap();
    }
    let mut h = gui();
    let probed = bae_ui_motion::import::probe(
        &[old.join("shot_1001.png"), old.join("still.png")],
        &Default::default(),
    );
    h.state_mut().dispatch(Invocation::with_params(
        "item.import",
        serde_json::json!({"files": probed.files}),
    ));
    let assets = h
        .state()
        .stage()
        .children(&PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap());
    assert_eq!(assets.len(), 2);
    let sequence = assets
        .iter()
        .find(|path| {
            h.state()
                .stage()
                .prim(path)
                .unwrap()
                .value("kind")
                .unwrap()
                .as_str()
                == Some("sequence")
        })
        .unwrap();
    h.state_mut().dispatch(Invocation::with_params("footage.interpret", serde_json::json!({"items":[sequence],"frame_rate":12,"loop_count":4,"alpha_mode":"ignore"})));
    let saved = bundle.join("Relocated.bae");
    h.state_mut().doc.save_as(&saved).unwrap();
    let project = bae_ui::files::ProjectFile::default();
    project.set(Some(saved.clone()));
    h.state_mut().app.insert_resource(project);
    std::fs::rename(&old, &new).unwrap();
    let references = |stage: &bae_model::Stage| {
        assets
            .iter()
            .map(|p| bae_model::AssetFile::from_prim(&stage.prim(p).unwrap()).unwrap())
            .collect::<Vec<_>>()
    };
    let original = references(h.state().stage());
    h.state().session().lock().selected_items = vec![sequence.clone()];
    h.state_mut()
        .app
        .insert_resource(SharedFilePicker::new(PickOnce(Default::default())));
    h.state_mut().workspace.focus_panel("project");
    let revision = h.state().stage().revision();
    assert!(h.state_mut().menu("menu.file.replace_footage.file"));
    settle(&mut h);
    assert_eq!(h.state().stage().revision(), revision);
    locate_from_project(&mut h, sequence, new.join("shot_1002.png"));
    let found = references(h.state().stage());
    for (previous, current) in original.iter().zip(&found) {
        assert_eq!(
            current.original,
            bae_model::asset::to_slash(&new.join(previous.file_name()).canonicalize().unwrap())
        );
    }
    let seq = h.state().stage().prim(sequence).unwrap();
    assert_eq!(seq.value("kind").unwrap().as_str(), Some("sequence"));
    assert_eq!(
        seq.value("sequence:first_frame"),
        Some(&bae_model::Value::Int(1001))
    );
    assert_eq!(seq.value("loop").unwrap().as_f64(), Some(4.0));
    assert_eq!(seq.value("alpha_mode").unwrap().as_str(), Some("ignore"));
    let interpretation = [
        "kind",
        "sequence:pattern",
        "sequence:first_frame",
        "frame_rate",
        "loop",
        "alpha_mode",
    ]
    .map(|key| (key, seq.value(key).cloned()));
    h.state_mut().doc.save().unwrap();
    let moved = dir.path().join("移动后的工程");
    std::fs::rename(&bundle, &moved).unwrap();
    let reopened = crate::document::Document::load(&moved.join("Relocated.bae")).unwrap();
    assert_eq!(references(&reopened.project.stage), found);
    for file in &found {
        let bae_package::AssetLocation::File {
            path,
            via: bae_package::FoundVia::Relative,
        } = reopened.assets.locate(file)
        else {
            panic!("moved file missing: {file:?}")
        };
        assert_eq!(
            path.canonicalize().unwrap(),
            moved
                .join("新位置")
                .join(file.file_name())
                .canonicalize()
                .unwrap()
        );
    }
    let reopened_sequence = reopened.project.stage.prim(sequence).unwrap();
    for (key, value) in interpretation {
        assert_eq!(reopened_sequence.value(key), value.as_ref(), "{key}");
    }
    h.state_mut()
        .doc
        .run(&Invocation::new(bae_ui::action::ids::UNDO));
    assert_eq!(references(h.state().stage()), original);
}

fn open_locate_fixture(source: &std::path::Path) -> Ui {
    let (opened, (ae, _)) = Document::load_ae(source, &|_| None).unwrap();
    let mut gui = Gui::new();
    crate::view_state::open_read_project(
        &mut gui.app,
        &mut gui.doc,
        &mut gui.workspace,
        source,
        opened,
        Some(ae),
    );
    gui_with(gui)
}

/// The original control AEP used for the native Ctrl+H comparison in AE 26.
#[test]
#[ignore = "requires the Windows AE native menu fixture"]
fn locate_in_the_windows_menu_control_project() {
    let root =
        PathBuf::from(std::env::var_os("BAE_WINDOWS_LOCATE_FIXTURE").expect("fixture directory"));
    let mut h = open_locate_fixture(&root.join("project/fixture.aep"));
    let assets = |stage: &bae_model::Stage| {
        stage
            .traverse()
            .into_iter()
            .filter_map(|p| {
                let prim = stage.prim(&p)?;
                let file = bae_model::AssetFile::from_prim(&prim)?;
                Some((prim.value("name")?.as_str()?.to_owned(), (p, file)))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = assets(h.state().stage());
    assert_eq!(before.len(), 8);
    locate_from_project(
        &mut h,
        &before["A"].0,
        root.join("relocated/selected/key.png"),
    );
    settle(&mut h);
    let additional = format!("{} 5", bae_ui::tr("Additional footage items found:"));
    assert!(!find_texts(&h, |text| text.contains(&additional)).is_empty());
    key(&mut h, Modifiers::NONE, Key::Enter);
    let after = assets(h.state().stage());
    for (name, path) in [
        ("A", "relocated/selected/key.png"),
        ("B", "relocated/selected/peer.png"),
        ("C", "relocated/selected/sub/child.png"),
        ("E", "relocated/selected/dupe.png"),
        ("F", "relocated/other/dupe.png"),
        ("S", "relocated/seq/f_0001.png"),
    ] {
        assert_ne!(before[name].1, after[name].1, "{name}");
        assert_eq!(
            after[name].1.original,
            bae_model::asset::to_slash(&root.join(path).canonicalize().unwrap()),
            "{name}"
        );
    }
    assert_eq!(after["D"], before["D"]);
    assert_eq!(
        after["D"].1.original,
        bae_model::asset::to_slash(&root.join("project/adjacent.png").canonicalize().unwrap())
    );
    assert_eq!(after["A00042"].1, before["A00042"].1);
    let saved_dir = tempfile::tempdir().unwrap();
    let saved = saved_dir.path().join("Reopened.bae");
    h.state_mut().doc.save_as(&saved).unwrap();
    let reopened = Document::load(&saved).unwrap();
    assert_eq!(assets(&reopened.project.stage), after);
    let sequence = reopened.project.stage.prim(&after["S"].0).unwrap();
    assert_eq!(
        sequence.value("frame_rate"),
        Some(&bae_model::Value::FrameRate(
            bae_model::FrameRate::from_fps(30.)
        ))
    );
    let duration = sequence
        .value("duration")
        .and_then(bae_model::Value::as_time)
        .unwrap();
    assert!((duration.as_seconds() - 0.1).abs() < 1e-6);
    let entry = bae_package::AssetEntry::from_prim(&sequence);
    assert_eq!(entry.sequence.as_ref().unwrap().first_frame, 1);
    let frames = reopened
        .assets
        .files(&entry, &reopened.assets.locate(&after["S"].1))
        .unwrap();
    assert_eq!(
        frames
            .iter()
            .map(bae_package::FileSource::file_name)
            .collect::<Vec<_>>(),
        ["f_0001.png", "f_0002.png", "f_0003.png"]
    );
    let library = bae_media::MediaLibrary::new(
        bae_media::MediaFormats::builtin(),
        std::sync::Arc::new(bae_media::FrameCache::new(1 << 20)),
    );
    let options = bae_media::OpenOptions::sequence(bae_model::FrameRate::from_fps(30.));
    let first = reopened.assets.locate(&after["S"].1);
    for (i, pixel) in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]]
        .into_iter()
        .enumerate()
    {
        let frame = library
            .frame_cpu(
                first.path().unwrap(),
                &options,
                &bae_media::FrameRequest::new(i as i64),
            )
            .unwrap();
        assert_eq!(frame.pixel(0, 0), pixel, "frame {i}");
    }
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(assets(h.state().stage()), before);
}

/// The AEP generated in AE by crates/bae-package/tests/fixtures/nearby.py.
#[test]
#[ignore = "requires a locally generated AE locate fixture"]
fn locate_in_the_ae_control_project() {
    let root = PathBuf::from(std::env::var_os("BAE_LOCATE_FIXTURE").expect("fixture directory"));
    let mut h = open_locate_fixture(&root.join("project/nearby.aep"));
    let files = |stage: &bae_model::Stage| {
        stage
            .traverse()
            .into_iter()
            .filter_map(|p| {
                Some((
                    p.clone(),
                    bae_model::AssetFile::from_prim(&stage.prim(&p)?)?.original,
                ))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = files(h.state().stage());
    assert_eq!(before.len(), 9);
    let anchor = before
        .iter()
        .find(|(_, f)| f.ends_with("/old/anchor.png"))
        .unwrap()
        .0
        .clone();
    locate_from_project(&mut h, &anchor, root.join("relocated/anchor.png"));
    let actual = files(h.state().stage());
    for (item, original) in &before {
        let expected =
            if original.ends_with("/missing.png") || original.ends_with("/乙/duplicate.png") {
                original.clone()
            } else {
                original.replace("/old/", "/relocated/")
            };
        assert_eq!(actual[item], expected, "{item}");
        if original.ends_with("shot_1001.png") {
            let seq = h.state().stage().prim(item).unwrap();
            assert_eq!(seq.value("kind").unwrap().as_str(), Some("sequence"));
            assert_eq!(
                seq.value("sequence:first_frame"),
                Some(&bae_model::Value::Int(1001))
            );
            assert_eq!(
                seq.value("frame_rate"),
                Some(&bae_model::Value::FrameRate(
                    bae_model::FrameRate::from_fps(12.)
                ))
            );
        }
    }
}

/// A project next to its footage, saved on another computer (this one does not
/// know where the footage was), with four pictures of different sizes.
fn from_another_computer(dir: &std::path::Path) -> PathBuf {
    let footage = dir.join("工程/素材");
    std::fs::create_dir_all(footage.join("子")).unwrap();
    let names = ["一.png", "二.png", "子/三.png", "子/四.png"];
    for (i, name) in names.iter().enumerate() {
        let mut picture = PNG.to_vec();
        picture.resize(PNG.len() + i, 0);
        std::fs::write(footage.join(name), picture).unwrap();
    }
    bae_model::asset::keep_in(&dir.join("another-computer"));
    let mut h = gui();
    let files: Vec<_> = names.iter().map(|name| footage.join(name)).collect();
    let probed = bae_ui_motion::import::probe(&files, &Default::default());
    h.state_mut().dispatch(Invocation::with_params(
        "item.import",
        serde_json::json!({"files": probed.files}),
    ));
    let project = dir.join("工程/片子.bae");
    h.state_mut().doc.save_as(&project).unwrap();
    bae_model::asset::keep_in(&dir.join("this-computer"));
    project
}

/// Which footage the app does not find, by name.
fn missing(h: &Ui) -> Vec<String> {
    let files = bae_render::AssetFiles::open(h.state().doc.location());
    let stage = h.state().stage();
    let items = stage.prims_of(&bae_model::PrimType::ASSET);
    let gone = |item: &&PrimPath| files.file(&stage.prim(item).unwrap()).unwrap().is_none();
    let gone = items.iter().filter(gone);
    gone.map(|item| h.state().name(item)).collect()
}

/// On a computer that never had the footage, one file chosen by hand brings
/// back the rest: under its old name, renamed, or exported again since.
#[test]
fn one_file_brings_the_others_back_on_another_computer() {
    let test = "acceptance::import_preferences::locate_footage::one_file_brings_the_others_back_on_another_computer";
    // (Where footage is on this computer is one list for the process.)
    if !in_child(test, &[]) {
        return;
    }
    for (chosen, exported_again) in [("一.png", false), ("一 最终.png", false), ("一.png", true)]
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let project = from_another_computer(&root);
        let moved = root.join("硬盘/镜头");
        std::fs::create_dir(root.join("硬盘")).unwrap();
        std::fs::rename(root.join("工程/素材"), &moved).unwrap();
        std::fs::rename(moved.join("一.png"), moved.join(chosen)).unwrap();
        if exported_again {
            std::fs::write(moved.join(chosen), [PNG, &[0; 100]].concat()).unwrap();
        }
        let mut h = gui();
        h.state_mut().dispatch(Invocation::with_params(
            bae_ui::action::ids::OPEN_PROJECT,
            serde_json::json!({"path": project}),
        ));
        // File ▸ Dependencies ▸ Find Missing Footage lists them once the first
        // look for the footage is done.
        h.state_mut()
            .invoke(Invocation::new("motion.file.find_missing_footage"));
        settle(&mut h);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while find_text(&h, "四.png").is_none() {
            assert!(std::time::Instant::now() < deadline, "not listed");
            frame(&mut h);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        settle(&mut h);
        if dialog_open(&h) {
            // What is missing.
            key(&mut h, Modifiers::NONE, Key::Enter);
        }
        let before = missing(&h);
        assert_eq!(before, ["一.png", "二.png", "三.png", "四.png"]);
        let items = h.state().stage().prims_of(&bae_model::PrimType::ASSET);
        locate_from_project(&mut h, &items[0], moved.join(chosen));
        settle(&mut h);
        assert_eq!(missing(&h), [""; 0], "{chosen} {exported_again}");
        let found = format!("{} 3", bae_ui::tr("Additional footage items found:"));
        assert!(!find_texts(&h, |text| text.contains(&found)).is_empty());
        // One step, whichever way.
        h.state_mut()
            .doc
            .run(&Invocation::new(bae_ui::action::ids::UNDO));
        assert_eq!(missing(&h), before);
    }
}
