//! Guessing a file's alpha (Interpret Unlabeled Alpha As: Guess, and the
//! Guess button of the two Interpret Footage dialogs) reads its pixels. The
//! window has no media library among its resources: these used to give up,
//! so every file came in straight and the buttons did nothing.
use super::*;
use egui_kittest::kittest::Queryable as _;

/// An 8×1 RGBA TIFF without `ExtraSamples` (its alpha is unlabeled) whose
/// colour is never brighter than its alpha: premultiplied, by its pixels.
fn premultiplied_tiff(path: &std::path::Path) {
    let (w, pixels) = (8_u32, [[100_u8, 0, 0, 128]; 8].concat());
    let entries: [(u16, u16, u32); 9] = [
        (256, 4, w),
        (257, 4, 1),
        (258, 3, 8),
        (259, 3, 1),
        (262, 3, 2),
        (273, 4, 8 + 2 + 9 * 12 + 4),
        (277, 3, 4),
        (278, 4, 1),
        (279, 4, pixels.len() as u32),
    ];
    let mut out = b"II*\0".to_vec();
    out.extend(8_u32.to_le_bytes());
    out.extend(9_u16.to_le_bytes());
    for (tag, kind, value) in entries {
        out.extend(tag.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(1_u32.to_le_bytes());
        out.extend(value.to_le_bytes());
    }
    out.extend(0_u32.to_le_bytes());
    out.extend(pixels);
    std::fs::write(path, out).unwrap();
}

/// A window with Interpret Unlabeled Alpha As set to `pref` that has just
/// imported the premultiplied TIFF.
fn imported(pref: &str, dir: &std::path::Path) -> Ui {
    let path = dir.join("matte.tif");
    premultiplied_tiff(&path);
    let mut h = gui();
    let mut prefs = (*h.state().prefs.current()).clone();
    prefs.set("import.interpret_unlabeled_alpha_as", pref);
    h.state().prefs.set(prefs).unwrap();
    h.state_mut()
        .app
        .insert_resource(SharedFilePicker::new(ImportPicker {
            first: path,
            sequences: true,
            alphabetical: false,
            photoshop_kind: Default::default(),
        }));
    h.state_mut().workspace.focus_panel("project");
    h.state_mut()
        .dispatch(Invocation::new("motion.file.import_file"));
    settle(&mut h);
    h
}

/// The imported item and its alpha interpretation.
fn item_alpha(h: &Ui) -> Option<(PrimPath, String)> {
    let stage = h.state().stage();
    let item = stage
        .children(&PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap())
        .into_iter()
        .find(|p| {
            stage
                .prim(p)
                .is_some_and(|v| v.is_a(&bae_model::PrimType::ASSET))
        })?;
    let alpha = stage
        .prim(&item)?
        .value("alpha_mode")
        .and_then(|v| v.as_str().map(str::to_owned))?;
    Some((item, alpha))
}

/// Guess, then frames until the worker thread answered, then OK.
fn guess_and_ok(h: &mut Ui) {
    h.get_by_label(bae_ui::tr("Guess")).click();
    for _ in 0..100 {
        frame(h);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.get_by_label(bae_ui::tr("OK")).click();
    settle(h);
}

#[test]
fn interpret_unlabeled_alpha_as_guess_reads_the_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let h = imported("guess", dir.path());
    assert_eq!(
        item_alpha(&h).map(|a| a.1).as_deref(),
        Some("premultiplied")
    );
}

/// Ask User: the dialog's Guess picks what the pixels say (it starts at
/// Straight).
#[test]
fn the_unlabeled_alpha_dialogs_guess_reads_the_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = imported("ask_user", dir.path());
    assert!(item_alpha(&h).is_none(), "the dialog asks first");
    guess_and_ok(&mut h);
    assert_eq!(
        item_alpha(&h).map(|a| a.1).as_deref(),
        Some("premultiplied")
    );
}

/// File ▸ Interpret Footage ▸ Main: Guess picks what the pixels say for an
/// item interpreted as straight.
#[test]
fn interpret_footages_guess_reads_the_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = imported("straight_unmatted", dir.path());
    let (item, alpha) = item_alpha(&h).expect("imported");
    assert_eq!(alpha, "straight");
    h.state().session().lock().selected_items = vec![item];
    h.state_mut()
        .dispatch(Invocation::new("motion.file.interpret_footage_main"));
    settle(&mut h);
    guess_and_ok(&mut h);
    assert_eq!(
        item_alpha(&h).map(|a| a.1).as_deref(),
        Some("premultiplied")
    );
}
