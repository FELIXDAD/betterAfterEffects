//! #152 retest (macOS, dev 8fb98fe), written apart from `i18n_scan`:
//!
//! - new folders, comps, layers and shape contents are named in the UI
//!   language they are created in, Chinese with `BAE_LANG=zh` and English with
//!   `BAE_LANG=en`, while their prim paths keep the same segments;
//! - the names are project data: a project saved in one language and opened in
//!   the other keeps every name, and new items follow the new language;
//! - the chrome #152 lists (shortcut scopes, the window close button, the GPU
//!   kind) and what #153 added (frame time, About) is translated, in the
//!   accessibility tree and in what is painted;
//! - painted text, including rows the panels paint themselves without an
//!   accessibility node, has no English words in Chinese and no Chinese in
//!   English.

use std::collections::BTreeMap;

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{AccessKitNode, NodeT as _, Queryable as _};

use super::*;

/// `Layer > New` items made in the first comp, in order (`shape:rect` /
/// `shape:ellipse`: shape layers with that path, see `add_layer`).
const NEW_LAYERS: &[&str] = &[
    "shape:rect",
    "shape:ellipse",
    "motion.layer.new.shape",
    "motion.layer.new.solid",
    "motion.layer.new.null",
    "motion.layer.new.text",
    "motion.layer.new.adjustment",
    "motion.layer.new.camera",
    "motion.layer.new.light",
];

/// Latin words of a Chinese UI with an open issue: let through here only, so the
/// rest of the scan keeps running. Remove an entry when its issue is fixed.
const KNOWN_ISSUES: &[(&str, &str)] = &[];

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// Latin words (two letters or more) of `text` that a Chinese UI should not
/// show; command ids (`viewer.fit`) are identifiers and pass.
fn latin_words(text: &str) -> Vec<String> {
    // Whole English phrases AE's official Chinese shows as they are
    // (docs/reference/ae/ui/preferences-dialog.json: the Project page's group
    // titles, titleZh "Project Options" / "Solids Folder").
    let mut text = text.to_owned();
    for phrase in ["Project Options", "Solids Folder"] {
        text = text.replace(phrase, " ");
    }
    // Data, not words: colour codes (#2D2D2D) and numbers with a unit (50mm, 8bpc).
    let data = |w: &str| {
        (w.len() == 6 && w.chars().all(|c| c.is_ascii_hexdigit()))
            || (w.starts_with(|c: char| c.is_ascii_digit())
                && matches!(
                    w.trim_start_matches(|c: char| c.is_ascii_digit()),
                    "mm" | "bpc" | "px" | "K"
                ))
    };
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_')
        .filter(|w| !data(w))
        .filter(|w| !(w.contains('.') && w.chars().any(|c| c.is_ascii_lowercase())))
        .flat_map(|w| w.split(['.', '_']))
        .filter(|w| w.chars().filter(|c| c.is_ascii_alphabetic()).count() >= 2)
        // The suite's one list of what AE's own Chinese UI keeps in Latin letters.
        .filter(|w| !super::i18n_scan::ALLOWED.contains(w))
        .filter(|w| !KNOWN_ISSUES.iter().any(|(k, _)| k == w))
        .map(str::to_owned)
        .collect()
}

/// The text drawn by a verbatim-value control and the UI-owned part to audit.
struct DisplayValue {
    bounds: Rect,
    shown: String,
    chrome: String,
}

fn collect_texts(
    n: AccessKitNode<'_>,
    ppp: f32,
    texts: &mut Vec<String>,
    values: &mut Vec<DisplayValue>,
) {
    use bae_ui::a11y::{FILE_NAME_VALUE, GPU_STATUS, SYSTEM_OUTPUT, VERBATIM_VALUE};

    let label = n.label();
    let value = n.value();
    let typed = matches!(
        n.role(),
        Role::TextInput | Role::MultilineTextInput | Role::SearchInput
    );
    let shown = value.as_deref().or(label.as_deref()).unwrap_or_default();
    let chrome = match n.class_name() {
        Some(VERBATIM_VALUE | FILE_NAME_VALUE) => Some(""),
        // AE keeps "System Default" in Chinese on this control. Other captions
        // remain subject to the scan, even if concatenated with a device name.
        Some(SYSTEM_OUTPUT) => shown.split_once(" - ").map(|(caption, _)| {
            if caption == "System Default" {
                ""
            } else {
                caption
            }
        }),
        Some(GPU_STATUS) => shown.rsplit_once(" (").map(|(_, details)| details),
        _ => None,
    };
    if let Some(chrome) = chrome {
        if let Some(caption) = label.as_deref().filter(|caption| *caption != shown) {
            texts.push(caption.to_owned());
        }
        texts.push(chrome.to_owned());
        if let Some(r) = n.bounding_box() {
            let painted = if n.class_name() == Some(FILE_NAME_VALUE) {
                std::path::Path::new(shown)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
            } else {
                shown
            };
            values.push(DisplayValue {
                bounds: Rect::from_min_max(
                    egui::pos2(r.x0 as f32 / ppp, r.y0 as f32 / ppp),
                    egui::pos2(r.x1 as f32 / ppp, r.y1 as f32 / ppp),
                ),
                shown: painted.to_owned(),
                chrome: chrome.to_owned(),
            });
        }
        // AccessKit may repeat the same value in a child text run.
        return;
    }
    texts.extend(label);
    if !typed {
        texts.extend(value);
        for child in n.children() {
            collect_texts(child, ppp, texts, values);
        }
    }
}

pub(super) fn a11y_texts(h: &Ui) -> Vec<String> {
    let mut texts = Vec::new();
    collect_texts(
        h.root().accesskit_node(),
        h.ctx.pixels_per_point(),
        &mut texts,
        &mut Vec::new(),
    );
    texts
}

/// Audit each painted occurrence before deduplicating: another widget may draw
/// exactly the same string as a device, font or path and still need translating.
pub(super) fn wrong_language(
    h: &Harness<'_, impl Sized>,
    zh: bool,
    expected_zh_label: Option<&str>,
) -> Vec<String> {
    let mut texts = Vec::new();
    let mut values = Vec::new();
    collect_texts(
        h.root().accesskit_node(),
        h.ctx.pixels_per_point(),
        &mut texts,
        &mut values,
    );
    visit_painted_text(h, |clip, shape| {
        let text = shape.galley.text();
        let origin = shape.visual_bounding_rect().intersect(clip).left_center();
        let chrome = values
            .iter()
            .find(|v| v.shown == text && v.bounds.contains(origin));
        texts.push(chrome.map_or(text, |v| &v.chrome).to_owned());
    });
    texts.sort();
    texts.dedup();
    if zh && let Some(label) = expected_zh_label {
        let index = texts
            .iter()
            .position(|text| text == label)
            .unwrap_or_else(|| panic!("missing expected Chinese UI label {label:?}"));
        texts.remove(index);
    }
    texts
        .into_iter()
        // The language picker (Preferences > Appearance) names each language in
        // itself and the setting in both, to be found whatever the UI shows.
        .filter(|t| !matches!(t.as_str(), "简体中文" | "English"))
        .filter(|t| !t.starts_with("Language / 语言") && !t.starts_with("语言 / Language"))
        .filter_map(|t| {
            if zh {
                let words = latin_words(&t);
                (!words.is_empty()).then(|| format!("“{t}”: {}", words.join(", ")))
            } else {
                (t.chars().any(is_cjk)).then(|| format!("“{t}”"))
            }
        })
        .collect()
}

/// Runners may have no audio device. Keep a real popup and real path field in
/// the scan, including when an unrelated label happens to contain the same data.
#[test]
fn external_values_are_scoped_to_the_controls_that_display_them() {
    use bae_ui::settings::SettingsDialog;

    let name = "Studio Monitor 台";
    let path = "/Client Files/镜头 One";
    let mut prefs = bae_prefs::Preferences::default();
    prefs.set("disk.disk_cache_folder", path);
    let mut settings = SettingsDialog::default();
    settings.open(Some("audio"), &prefs);
    settings.set_audio_output(
        Some((name, 2, 48_000)),
        None,
        name,
        vec![("test-output".to_owned(), name.to_owned())].into(),
    );
    let mut h = Harness::builder()
        .with_pixels_per_point(2.0)
        .with_size(egui::vec2(1200.0, 850.0))
        .build_ui_state(
            |ui, (settings, show_labels): &mut (SettingsDialog, bool)| {
                if bae_ui::testing::first_pass_installs_fonts(ui.ctx()) {
                    return;
                }
                if *show_labels {
                    ui.label(name);
                    ui.label(path);
                }
                settings.show(ui.ctx());
            },
            (settings, false),
        );
    h.run();
    h.query_all_by_role(Role::ComboBox)
        .find(|node| {
            node.accesskit_node()
                .label()
                .is_some_and(|s| s.ends_with(name))
        })
        .expect("default output selector")
        .click();
    h.run();
    assert!(h.query_by_role_and_label(Role::Button, name).is_some());
    for zh in [false, true] {
        let leaks = wrong_language(&h, zh, None);
        assert!(!leaks.iter().any(|p| p.contains(name)), "{leaks:?}");
    }

    h.state_mut().0.open(Some("disk"), &prefs);
    h.run_steps(2);
    assert!(h.query_all_by_value(path).next().is_some());
    for show_labels in [false, true] {
        h.state_mut().1 = show_labels;
        h.run_steps(2);
        for zh in [false, true] {
            let leaks = wrong_language(&h, zh, None);
            for text in [name, path] {
                assert_eq!(
                    leaks.iter().any(|p| p.contains(text)),
                    show_labels,
                    "{leaks:?}"
                );
            }
        }
    }
}

/// Opens every closed timeline row: layer twirls (`图层 1“名称” · 展开`) and
/// property groups (`图层 1“名称” · 内容`, shape groups, `变换` …). Both are
/// toggle buttons labelled with the layer's context, ` · ` and one segment
/// naming what they open (keyframes add more segments; switches are check
/// boxes). Property rows look the same (a selectable label: toggled when
/// selected), so every row is clicked once (by its accesskit id: the contents
/// rows of a layer and of its shape group share a label): a group stays open,
/// a property is only selected. One row per frame: opening a row moves the rows below it.
fn expand_timeline(h: &mut Ui) {
    let mut clicked = std::collections::BTreeSet::new();
    for _ in 0..400 {
        let closed = h
            .query_all_by_role(Role::Button)
            .map(|n| n.accesskit_node())
            .find(|n| {
                n.toggled() == Some(egui::accesskit::Toggled::False)
                    && !clicked.contains(&n.id())
                    && n.label().is_some_and(|l| {
                        l.split_once("” · ")
                            .is_some_and(|(_, what)| !what.contains(" · "))
                    })
            })
            .map(|n| (n.id(), n.raw_bounds()));
        let Some((id, Some(r))) = closed else {
            return;
        };
        clicked.insert(id);
        let r = Rect::from_min_max(
            Pos2::new(r.x0 as f32, r.y0 as f32),
            Pos2::new(r.x1 as f32, r.y1 as f32),
        );
        click_at(h, r.center());
        settle(h);
    }
    panic!("timeline rows still closed after 400 clicks");
}

/// Whether `name` is painted, whole or, as in After Effects where the values leave it no
/// more room, without its middle (“Rectangle P…1”).
fn names_a_row(h: &Ui, name: &str) -> bool {
    let cut = |text: &str| {
        let (start, end) = text.split_once('…')?;
        Some(!start.is_empty() && name.starts_with(start) && name.ends_with(end))
    };
    !find_texts(h, |t| t == name || cut(t) == Some(true)).is_empty()
}

/// Display names of every prim under `root` (itself included), by path.
fn names_under(stage: &Stage, root: &str) -> BTreeMap<String, String> {
    stage
        .traverse()
        .into_iter()
        .filter(|p| p.as_str() == root || p.as_str().starts_with(&format!("{root}/")))
        .filter(|p| {
            stage
                .prim(p)
                .and_then(|v| bae_motion::query::static_value(&v, "name"))
                .is_some()
                || bae_motion::query::is_layer(stage, p)
                || bae_motion::query::comp_info(stage, p).is_some()
        })
        .map(|p| {
            let name = bae_motion::query::display_name_of(stage, &p);
            (p.as_str().to_owned(), name)
        })
        .collect()
}

/// Every named prim of the project, by path.
fn all_names(stage: &Stage) -> BTreeMap<String, String> {
    names_under(stage, "")
}

/// What a session in one language makes: two comps (Cmd+N), every
/// `Layer > New` item in the first, by menu id.
struct Made {
    comps: Vec<PrimPath>,
    layers: Vec<(&'static str, PrimPath)>,
}

fn make_everything(h: &mut Ui) -> Made {
    comp_with(h, NEW_LAYERS);
    let first = h.state().active_comp().unwrap();
    // Layer > New puts the new layer on top: the last made is first.
    let mut layers: Vec<PrimPath> = h.state().layers();
    layers.reverse();
    assert_eq!(
        layers.len(),
        NEW_LAYERS.len(),
        "{:?}",
        h.state().layer_names()
    );
    let layers = NEW_LAYERS.iter().copied().zip(layers).collect();
    // Cmd+N asks for Composition Settings first; OK makes the comp.
    new_comp(h);
    let second = h.state().active_comp().unwrap();
    assert_ne!(first, second, "second Cmd+N made no comp");
    Made {
        comps: vec![first, second],
        layers,
    }
}

impl Made {
    fn layer(&self, id: &str) -> &PrimPath {
        &self.layers.iter().find(|(i, _)| *i == id).unwrap().1
    }
}

/// Shape contents under `layer`: `(path relative to the layer, name)`.
fn contents(stage: &Stage, layer: &PrimPath) -> Vec<(String, String)> {
    let root = format!("{}/contents", layer.as_str());
    names_under(stage, &root)
        .into_iter()
        .filter(|(p, _)| p != &root)
        .map(|(p, n)| (p[layer.as_str().len() + 1..].to_owned(), n))
        .collect()
}

/// A GUI like the window's.
pub(super) fn gui_with_status() -> Ui {
    let g = Gui::new();
    // Tall, so that the expanded timeline rows of two shape layers fit.
    gui_sized(g, egui::vec2(1600.0, 2600.0))
}

/// In the active (second, empty) comp: a rectangle and an ellipse layer, numbered
/// per comp like AE, then every timeline row expanded.
fn two_shapes_expanded(h: &mut Ui) -> Vec<String> {
    for id in ["shape:rect", "shape:ellipse"] {
        assert!(add_layer(h, id), "{id} disabled");
        settle(h);
    }
    let names = h.state().layer_names();
    expand_timeline(h);
    names
}

/// Opens Keyboard Shortcuts and returns the panel scopes of its command tree
/// (the groups under Panels, AE's names: 时间轴面板 / Timeline Panel).
fn shortcut_scopes(h: &mut Ui) -> Vec<String> {
    h.state_mut()
        .invoke(Invocation::new(ids::KEYBOARD_SHORTCUTS));
    settle(h);
    // Close Application (open at first, like AE) to see the Panels groups.
    let application = h
        .query_all_by_role(Role::Button)
        .find(|n| n.accesskit_node().label().as_deref() == Some(bae_ui::tr("Application")))
        .map(|n| n.rect())
        .expect("the Application group");
    click_at(h, application.center());
    settle(h);
    let panels = bae_ui::tr("Panels");
    let mut scopes: Vec<String> = h
        .query_all_by_role(Role::Button)
        .filter_map(|n| n.accesskit_node().label())
        .filter(|l| {
            l != panels && !l.contains(" · ") && (l.ends_with("面板") || l.ends_with(" Panel"))
        })
        .collect();
    scopes.sort();
    scopes.dedup();
    scopes
}

const TEST_ZH: &str = "acceptance::i18n_retest::chinese_ui_names_new_items_in_chinese";
const TEST_EN: &str = "acceptance::i18n_retest::english_ui_names_new_items_in_english";

#[test]
fn chinese_ui_names_new_items_in_chinese() {
    if !in_child(TEST_ZH, &[("BAE_LANG", "zh")]) {
        return;
    }
    crate::i18n::init_from_env();
    let mut h = gui_with_status();
    let mut problems = Vec::new();
    let check = |h: &Ui, step: &str, problems: &mut Vec<String>| {
        for p in wrong_language(h, true, None) {
            problems.push(format!("{step}: {p}"));
        }
    };
    settle(&mut h);
    assert_eq!(h.state().doc.title(), "BAE - 未命名项目");
    check(&h, "start", &mut problems);

    let made = make_everything(&mut h);
    let stage = h.state().stage();
    let names: Vec<String> = made.comps.iter().map(|c| h.state().name(c)).collect();
    assert_eq!(names, ["合成 1", "合成 2"]);
    for (path, zh) in [
        ("/comps", "合成"),
        ("/assets", "素材"),
        ("/assets/solids", "纯色"),
    ] {
        let p = PrimPath::new(path).unwrap();
        assert!(stage.has_prim(&p), "{path} missing");
        assert_eq!(bae_motion::query::display_name_of(stage, &p), zh, "{path}");
    }
    let layer_names: Vec<(&str, String)> = made
        .layers
        .iter()
        .map(|(id, p)| (*id, h.state().name(p)))
        .collect();
    println!("zh layers: {layer_names:?}");
    for (id, name) in &layer_names {
        assert!(
            !name.chars().any(|c| c.is_ascii_alphabetic()) && name.chars().any(is_cjk),
            "{id} made “{name}”"
        );
    }
    let by_id = |id: &str| {
        layer_names
            .iter()
            .find(|(i, _)| *i == id)
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(by_id("shape:rect"), "形状图层 1");
    assert_eq!(by_id("shape:ellipse"), "形状图层 2");
    assert_eq!(by_id("motion.layer.new.shape"), "形状图层 3");
    assert_eq!(by_id("motion.layer.new.null"), "空 1");
    assert_eq!(by_id("motion.layer.new.adjustment"), "调整图层 1");
    assert_eq!(by_id("motion.layer.new.camera"), "摄像机 1");
    // AE 26 zh_CN names a new light after its type (R1, #192): "聚光 1".
    assert_eq!(by_id("motion.layer.new.light"), "聚光 1");
    let rect = contents(stage, made.layer("shape:rect"));
    let ellipse = contents(stage, made.layer("shape:ellipse"));
    println!("zh rectangle contents: {rect:?}\nzh ellipse contents: {ellipse:?}");
    let rect_names: Vec<&str> = rect.iter().map(|(_, n)| n.as_str()).collect();
    let ellipse_names: Vec<&str> = ellipse.iter().map(|(_, n)| n.as_str()).collect();
    for want in ["矩形 1", "矩形路径 1", "填充 1"] {
        assert!(rect_names.contains(&want), "{want} not in {rect:?}");
    }
    for want in ["椭圆 1", "椭圆路径 1", "填充 1"] {
        assert!(ellipse_names.contains(&want), "{want} not in {ellipse:?}");
    }
    // Contents paths keep the English segments in every language.
    for (path, name) in rect.iter().chain(&ellipse) {
        assert!(path.is_ascii(), "path {path} of “{name}” is not English");
        assert!(name.chars().any(is_cjk), "“{name}” ({path}) is not Chinese");
    }

    // Layers are numbered per comp, and the timeline paints the same names.
    assert_eq!(two_shapes_expanded(&mut h), ["形状图层 2", "形状图层 1"]);
    for want in [
        "形状图层 1",
        "矩形 1",
        "矩形路径 1",
        "填充 1",
        "椭圆 1",
        "椭圆路径 1",
    ] {
        assert!(
            find_text(&h, want).is_some(),
            "timeline does not paint “{want}”: {:?}",
            painted_texts(&h)
        );
    }
    check(&h, "comp 2 expanded", &mut problems);
    // Comp 1, every kind of layer, expanded.
    h.state().session().lock().active_comp = Some(made.comps[0].clone());
    settle(&mut h);
    expand_timeline(&mut h);
    check(&h, "comp 1 expanded", &mut problems);

    // The GPU kind (Help ▸ GPU information; AE's window has no status bar).
    if let Some(gpu) = gpu() {
        let kind = crate::ui::workspace_gpu_kind(gpu.adapter_info().device_type);
        let zh_kind = bae_ui::tr(kind);
        assert!(
            zh_kind.chars().all(|c| !c.is_ascii_alphabetic()),
            "{kind}: {zh_kind}"
        );
    }

    key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    settle(&mut h);
    let file = "Client Footage.mov";
    {
        let queue = h.state().render_queue();
        let mut queue = queue.lock();
        let id = queue.items()[0].id;
        queue.item_mut(id).unwrap().outputs[0].output = std::env::temp_dir()
            .join(file)
            .to_string_lossy()
            .into_owned();
    }
    settle(&mut h);
    assert!(find_text(&h, file).is_some());
    check(&h, "render queue", &mut problems);

    let scopes = shortcut_scopes(&mut h);
    println!("zh shortcut scopes: {scopes:?}");
    assert!(scopes.iter().any(|s| s == "合成面板"), "{scopes:?}");
    assert!(scopes.iter().any(|s| s == "时间轴面板"), "{scopes:?}");
    assert!(
        scopes.iter().all(|s| s.chars().any(is_cjk)),
        "untranslated scopes: {scopes:?}"
    );
    let texts = a11y_texts(&h);
    assert!(
        texts.iter().any(|t| t == "关闭窗口"),
        "no 关闭窗口: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.eq_ignore_ascii_case("Close window")),
        "{texts:?}"
    );
    check(&h, "keyboard shortcuts", &mut problems);
    key(&mut h, Modifiers::NONE, Key::Escape);

    h.state_mut().invoke(Invocation::new(ids::ABOUT));
    settle(&mut h);
    let texts = a11y_texts(&h);
    let build = if cfg!(debug_assertions) {
        "调试版"
    } else {
        "发布版"
    };
    assert!(texts.iter().any(|t| t.contains(build)), "{texts:?}");
    assert!(texts.iter().any(|t| t == "许可证：Apache-2.0"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "BAE 交流 1 群"), "{texts:?}");
    check(&h, "about", &mut problems);
    key(&mut h, Modifiers::NONE, Key::Escape);

    // The suggested file name of Save As.
    h.state_mut().dialogs.save.push_back(None);
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    assert_eq!(h.state().dialogs.suggested, ["未命名项目.bae"]);

    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn english_ui_names_new_items_in_english() {
    if !in_child(TEST_EN, &[("BAE_LANG", "en")]) {
        return;
    }
    crate::i18n::init_from_env();
    let mut h = gui_with_status();
    let mut problems = Vec::new();
    let check = |h: &Ui, step: &str, problems: &mut Vec<String>| {
        for p in wrong_language(h, false, None) {
            problems.push(format!("{step}: {p}"));
        }
    };
    settle(&mut h);
    check(&h, "start", &mut problems);
    let made = make_everything(&mut h);
    let stage = h.state().stage();
    let names: Vec<String> = made.comps.iter().map(|c| h.state().name(c)).collect();
    assert_eq!(names, ["Comp 1", "Comp 2"]);
    for path in ["/comps", "/assets", "/assets/solids"] {
        let p = PrimPath::new(path).unwrap();
        let name = bae_motion::query::display_name_of(stage, &p);
        assert!(name.is_ascii(), "{path} is named “{name}”");
    }
    let layer_names: Vec<(&str, String)> = made
        .layers
        .iter()
        .map(|(id, p)| (*id, h.state().name(p)))
        .collect();
    println!("en layers: {layer_names:?}");
    for (id, name) in &layer_names {
        assert!(name.is_ascii(), "{id} made “{name}”");
    }
    let by_id = |id: &str| {
        layer_names
            .iter()
            .find(|(i, _)| *i == id)
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(by_id("shape:rect"), "Shape Layer 1");
    assert_eq!(by_id("shape:ellipse"), "Shape Layer 2");
    let rect = contents(stage, made.layer("shape:rect"));
    let ellipse = contents(stage, made.layer("shape:ellipse"));
    let rect_names: Vec<&str> = rect.iter().map(|(_, n)| n.as_str()).collect();
    let ellipse_names: Vec<&str> = ellipse.iter().map(|(_, n)| n.as_str()).collect();
    for want in ["Rectangle 1", "Rectangle Path 1", "Fill 1"] {
        assert!(rect_names.contains(&want), "{want} not in {rect:?}");
    }
    for want in ["Ellipse 1", "Ellipse Path 1", "Fill 1"] {
        assert!(ellipse_names.contains(&want), "{want} not in {ellipse:?}");
    }

    assert_eq!(
        two_shapes_expanded(&mut h),
        ["Shape Layer 2", "Shape Layer 1"]
    );
    for want in [
        "Shape Layer 1",
        "Rectangle 1",
        "Rectangle Path 1",
        "Fill 1",
        "Ellipse Path 1",
    ] {
        assert!(names_a_row(&h, want), "timeline lacks “{want}”");
    }
    check(&h, "comp 2 expanded", &mut problems);
    h.state().session().lock().active_comp = Some(made.comps[0].clone());
    settle(&mut h);
    expand_timeline(&mut h);

    check(&h, "comp 1 expanded", &mut problems);
    key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    settle(&mut h);
    check(&h, "render queue", &mut problems);
    let scopes = shortcut_scopes(&mut h);
    println!("en shortcut scopes: {scopes:?}");
    assert!(
        scopes.iter().any(|s| s == "Composition Panel"),
        "{scopes:?}"
    );
    assert!(scopes.iter().any(|s| s == "Timeline Panel"), "{scopes:?}");
    let texts = a11y_texts(&h);
    assert!(texts.iter().any(|t| t == "Close Window"), "{texts:?}");
    check(&h, "keyboard shortcuts", &mut problems);
    key(&mut h, Modifiers::NONE, Key::Escape);
    h.state_mut().invoke(Invocation::new(ids::ABOUT));
    settle(&mut h);
    let texts = a11y_texts(&h);
    assert!(
        texts.iter().any(|t| t == "License: Apache-2.0"),
        "{texts:?}"
    );
    check(&h, "about", &mut problems);
    key(&mut h, Modifiers::NONE, Key::Escape);
    h.state_mut().dialogs.save.push_back(None);
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    assert_eq!(h.state().dialogs.suggested, ["Untitled Project.bae"]);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

const TEST_SWITCH: &str = "acceptance::i18n_retest::names_stay_when_the_language_changes";

fn read_names(path: &Path) -> BTreeMap<String, String> {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn write_names(path: &Path, names: &BTreeMap<String, String>) {
    std::fs::write(path, serde_json::to_string_pretty(names).unwrap()).unwrap();
}

/// Opens `project` through File > Open in a fresh GUI.
fn open(project: &Path) -> Ui {
    let mut h = gui();
    settle(&mut h);
    h.state_mut()
        .dialogs
        .open
        .push_back(Some(project.to_owned()));
    key(&mut h, Modifiers::COMMAND, Key::O);
    let d = &h.state().dialogs;
    assert!(
        d.errors.is_empty() && d.unexpected.is_empty(),
        "{:?} {:?}",
        d.errors,
        d.unexpected
    );
    assert_eq!(h.state().doc.location(), Some(project));
    h
}

/// zh session makes and saves a project; an en session opens it (nothing
/// renamed), adds a comp and a shape layer (English) and saves; a zh session
/// opens it again (nothing renamed either way) and numbers the next comp after
/// the Chinese ones.
#[test]
fn names_stay_when_the_language_changes() {
    let Some(phase) = std::env::var("BAE_RETEST_PHASE").ok() else {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tricky_dir(tmp.path());
        for (lang, phase) in [("zh", "1"), ("en", "2"), ("zh", "3")] {
            // `in_child` returns in the parent; each child runs one phase.
            assert!(!in_child(
                TEST_SWITCH,
                &[
                    ("BAE_LANG", lang),
                    ("BAE_RETEST_PHASE", phase),
                    ("BAE_RETEST_DIR", dir.to_str().unwrap()),
                ],
            ));
        }
        return;
    };
    crate::i18n::init_from_env();
    let dir = PathBuf::from(std::env::var("BAE_RETEST_DIR").unwrap());
    let project = dir.join("双语 工程.bae");
    match phase.as_str() {
        "1" => {
            let mut h = gui();
            comp_with(&mut h, &["shape:rect", "motion.layer.new.solid"]);
            h.state_mut().dialogs.save.push_back(Some(project.clone()));
            key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
            assert!(!h.state().doc.is_dirty());
            let names = all_names(h.state().stage());
            assert!(names.values().any(|n| n == "合成 1"), "{names:?}");
            assert!(names.values().any(|n| n == "矩形路径 1"), "{names:?}");
            write_names(&dir.join("names-1.json"), &names);
        }
        "2" => {
            let mut h = open(&project);
            let before = read_names(&dir.join("names-1.json"));
            assert_eq!(
                all_names(h.state().stage()),
                before,
                "renamed on open in English"
            );
            comp_with(&mut h, &["shape:rect"]);
            let comp = h.state().active_comp().unwrap();
            assert_eq!(h.state().name(&comp), "Comp 1");
            assert_eq!(h.state().layer_names(), ["Shape Layer 1"]);
            key(&mut h, Modifiers::COMMAND, Key::S);
            assert!(!h.state().doc.is_dirty());
            let names = all_names(h.state().stage());
            for (path, name) in &before {
                assert_eq!(names.get(path), Some(name), "{path} renamed by new items");
            }
            assert!(names.values().any(|n| n == "Rectangle Path 1"), "{names:?}");
            write_names(&dir.join("names-2.json"), &names);
        }
        "3" => {
            let mut h = open(&project);
            let before = read_names(&dir.join("names-2.json"));
            assert_eq!(
                all_names(h.state().stage()),
                before,
                "renamed on open in Chinese"
            );
            new_comp(&mut h);
            let comp = h.state().active_comp().unwrap();
            assert_eq!(h.state().name(&comp), "合成 2", "AE numbers comps per name");
        }
        other => panic!("phase {other}"),
    }
}

/// Clicks the widget with accessible `role` and `label` (first match).
fn click_labelled(h: &mut Ui, role: Role, label: &str) {
    let r = h
        .query_all_by_role(role)
        .find(|n| n.accesskit_node().label().as_deref() == Some(label))
        .unwrap_or_else(|| panic!("no {role:?} “{label}”"))
        .rect();
    click_at(h, r.center());
    settle(h);
}

/// #197: pixel units of the Graph Editor (value and speed graph axes) and the
/// Character settings' font size follow the UI language: 像素 / 像素/秒 in
/// Chinese (AE zh_CN), px / px/sec in English.
fn pixel_units(zh: bool) {
    crate::i18n::init_from_env();
    let mut h = gui_with_status();
    comp_with(&mut h, &["motion.layer.new.text", "shape:rect"]);
    let [rect, text]: [PrimPath; 2] = h.state().layers().try_into().unwrap();
    // Position keyframes at 0 s and 1 s on the rectangle.
    h.state().session().lock().selected_layers = vec![rect.clone()];
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::P);
    h.state_mut().invoke(Invocation::with_params(
        "attr.set_at",
        serde_json::json!({"path": rect, "attr": "transform:position",
                           "time": bae_model::Time::FLICKS_PER_SECOND,
                           "value": {"type": "vec3", "value": [1500.0, 300.0, 0.0]}}),
    ));
    settle(&mut h);
    let keys = bae_motion::query::attr_spec(h.state().stage(), &rect, "transform:position")
        .map_or(0, |s| s.keyframes.len());
    assert_eq!(keys, 2, "{:?}", h.state().outcomes);
    let (px, per_sec) = if zh {
        ("像素", "像素/秒")
    } else {
        ("px", "px/sec")
    };
    let other = if zh { "px" } else { "像素" };
    let mut problems = Vec::new();

    // Graph Editor, Auto-Select: position is spatial, so the speed graph.
    click_labelled(&mut h, Role::Button, bae_ui::tr("Graph Editor"));
    let speed = find_texts(&h, |t| t.ends_with(per_sec)).len();
    assert!(
        speed >= 2,
        "speed graph axis without “{per_sec}”: {:?}",
        painted_texts(&h)
    );
    problems.extend(
        wrong_language(&h, zh, None)
            .into_iter()
            .map(|p| format!("speed graph: {p}")),
    );

    // Graph Type and Options > Edit Value Graph.
    click_labelled(
        &mut h,
        Role::Button,
        bae_ui::tr("Choose graph type and options"),
    );
    click_labelled(&mut h, Role::RadioButton, bae_ui::tr("Edit Value Graph"));
    let value = find_texts(&h, |t| t.ends_with(&format!(" {px}"))).len();
    assert!(
        value >= 2,
        "value graph axis without “ {px}”: {:?}",
        painted_texts(&h)
    );
    assert!(
        find_texts(&h, |t| t.ends_with(per_sec)).is_empty(),
        "still the speed graph"
    );
    problems.extend(
        wrong_language(&h, zh, None)
            .into_iter()
            .map(|p| format!("value graph: {p}")),
    );
    assert!(
        find_texts(&h, |t| t.contains(other)).is_empty(),
        "“{other}” in the {} UI: {:?}",
        if zh { "Chinese" } else { "English" },
        painted_texts(&h)
    );

    // Character settings of the selected text layer: the font size.
    h.state().session().lock().selected_layers = vec![text];
    settle(&mut h);
    let size = format!("72 {px}");
    assert!(
        find_text(&h, &size).is_some(),
        "no font size “{size}”: {:?}",
        painted_texts(&h)
    );
    assert!(
        find_texts(&h, |t| t.contains(other)).is_empty(),
        "{:?}",
        painted_texts(&h)
    );
    problems.extend(
        wrong_language(&h, zh, None)
            .into_iter()
            .map(|p| format!("character: {p}")),
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn pixel_units_are_chinese_in_the_chinese_ui() {
    if !in_child(
        "acceptance::i18n_retest::pixel_units_are_chinese_in_the_chinese_ui",
        &[("BAE_LANG", "zh")],
    ) {
        return;
    }
    pixel_units(true);
}

#[test]
fn pixel_units_stay_px_in_the_english_ui() {
    if !in_child(
        "acceptance::i18n_retest::pixel_units_stay_px_in_the_english_ui",
        &[("BAE_LANG", "en")],
    ) {
        return;
    }
    pixel_units(false);
}
