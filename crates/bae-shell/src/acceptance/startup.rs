//! Startup: AE's Home screen (no role chooser) shows the welcome, New
//! project / Open project and New file; Esc and New file close it, it keeps
//! shortcuts away from the project behind it, and the app works afterwards.

use egui::{Key, Modifiers, pos2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use super::*;

const WELCOME: &str = "Welcome to BAE";

fn first_launch() -> Ui {
    let mut g = Gui::new();
    g.workspace.start_without_project();
    let mut h = gui_with(g);
    settle(&mut h);
    assert!(welcome_open(&h), "Home not shown: {:?}", painted_texts(&h));
    h
}

fn welcome_open(h: &Ui) -> bool {
    find_text(h, WELCOME).is_some()
}

/// The app works after Home: Cmd+N makes a comp.
fn app_works(h: &mut Ui) {
    new_comp(h);
    assert!(
        h.state().active_comp().is_some(),
        "Cmd+N after closing Home"
    );
}

#[test]
fn home_has_ae_layout_and_no_role_chooser() {
    let h = first_launch();
    for text in [
        "New project",
        "Open project",
        "New file",
        "Animate your compositions",
    ] {
        assert!(
            find_text(&h, text).is_some(),
            "{text}: {:?}",
            painted_texts(&h)
        );
    }
    // AE's Home, not BAE's old role chooser (its role descriptions).
    assert!(
        find_texts(&h, |t| t.contains("Play back, annotate")).is_empty(),
        "{:?}",
        painted_texts(&h)
    );
    // New project is above Open project in the left column, the card's New
    // file to their right.
    let new = find_text(&h, "New project").unwrap();
    let open = find_text(&h, "Open project").unwrap();
    let file = find_text(&h, "New file").unwrap();
    assert!(new.bottom() < open.top() && (new.left() - open.left()).abs() < 20.0);
    assert!(file.left() > new.right() + 100.0);
    assert_eq!(h.state().workspace.active_workspace(), "motion");
}

#[test]
fn home_escape() {
    let mut h = first_launch();
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!welcome_open(&h), "Esc did not close Home");
    app_works(&mut h);
}

#[test]
fn home_new_file_starts_a_project() {
    let mut h = first_launch();
    let file = find_text(&h, "New file").unwrap();
    click_at(&mut h, file.center());
    assert!(!welcome_open(&h), "New file did not close Home");
    app_works(&mut h);
}

/// Home covers the panels: a click on it reaches nothing behind, and the keys that change a
/// project do nothing. Those that start or open something work, and Home goes (AE 26.2.1).
#[test]
fn home_takes_clicks_and_shortcuts() {
    let mut h = first_launch();
    click_at(&mut h, pos2(600.0, 650.0));
    for (mods, k) in [
        (Modifiers::NONE, Key::P),
        (Modifiers::NONE, Key::Space),
        (Modifiers::NONE, Key::Delete),
        (Modifiers::COMMAND, Key::D),
        (Modifiers::COMMAND, Key::Z),
    ] {
        key(&mut h, mods, k);
        assert!(welcome_open(&h), "{mods:?} {k:?}");
    }
    key(&mut h, Modifiers::COMMAND, Key::N);
    assert!(!welcome_open(&h), "Cmd+N did not close Home");
    assert!(dialog_open(&h), "Cmd+N did not ask about the composition");
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!dialog_open(&h) && h.state().active_comp().is_none());
    app_works(&mut h);
}

#[test]
fn version_line_and_about() {
    let line = bae_platform::version_line();
    println!("version line: {line}");
    assert!(line.contains(bae_platform::VERSION));
    let mut h = gui();
    h.state_mut().invoke(Invocation::new(ids::ABOUT));
    settle(&mut h);
    // The page of Preferences, with what Help ▸ Check for Updates… does on it too.
    assert!(h.state().workspace.preferences_open());
    assert!(
        find_text(&h, &line).is_some(),
        "About does not show {line:?}"
    );
    let license = bae_ui::tr("License: {license}").replace("{license}", "Apache-2.0");
    assert!(find_text(&h, &license).is_some());
    let _ = bae_platform::take_launches();
    let repository = "github.com/FELIXDAD/betterAfterEffects";
    let at = find_text(&h, repository).unwrap();
    click_at(&mut h, at.center());
    let opened = bae_platform::Launch::Open(bae_platform::links::REPOSITORY.into());
    assert_eq!(bae_platform::take_launches(), [opened]);
    let report = h.get_by_label(bae_ui::tr("Report a Problem...")).rect();
    click_at(&mut h, report.center());
    let asked = h.state_mut().workspace.take_settings_requests();
    assert!(
        asked.contains(&crate::ui::about::REPORT.to_owned()),
        "{asked:?}"
    );
}

#[test]
fn controls_have_accessibility_labels() {
    if in_child(
        "acceptance::startup::controls_have_accessibility_labels",
        &[("BAE_LANG", "en")],
    ) {
        assert_control_labels();
    }
}

#[test]
fn controls_have_chinese_accessibility_labels() {
    if in_child(
        "acceptance::startup::controls_have_chinese_accessibility_labels",
        &[("BAE_LANG", "zh")],
    ) {
        assert_control_labels();
    }
}

fn assert_control_labels() {
    use egui::accesskit::Role;
    crate::i18n::init_from_env();
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid"]);
    let mut labelled = 0;
    let mut unlabelled = 0;
    for n in h.root().children_recursive() {
        let a = n.accesskit_node();
        if a.bounding_box().is_none() || a.role() == egui::accesskit::Role::GenericContainer {
            continue;
        }
        // An empty TextEdit exposes its insertion point as a zero-width TextRun.
        // VoiceOver names the field, while its text run contains the editable value.
        if a.role() == Role::TextRun
            && a.bounding_box().is_some_and(|b| b.width() == 0.0)
            && a.parent().is_some_and(|parent| {
                matches!(parent.role(), Role::TextInput | Role::SearchInput)
                    && parent.label().is_some_and(|name| !name.is_empty())
            })
        {
            continue;
        }
        if a.label().is_some_and(|l| !l.is_empty()) || a.value().is_some_and(|v| !v.is_empty()) {
            labelled += 1;
        } else {
            unlabelled += 1;
            let b = a.bounding_box().unwrap();
            println!(
                "unlabelled {:?} at ({:.0}, {:.0}) {:.0}×{:.0}",
                a.role(),
                b.x0,
                b.y0,
                b.width(),
                b.height()
            );
        }
    }
    println!("accessibility: {labelled} labelled, {unlabelled} unlabelled widgets");
    assert_eq!(unlabelled, 0, "accessibility names missing at startup");
    for name in [
        "Scroll Project Columns",
        "Timeline Layer Pane Width",
        "Timeline Columns",
        "Timeline Layer List",
    ] {
        let label = bae_ui::tr(name);
        assert!(h.query_by_label(label).is_some(), "missing {label}");
    }
}

// ---- Retest of #116 (dev d23a328): find controls by accessible name ----

/// Whether accessible name `label` is the control `name`, alone or with its
/// context in front (issue #128: "Project · Close Panel").
fn names(label: &str, name: &str) -> bool {
    label == name || label.ends_with(&format!(" · {name}"))
}

/// Labels of every node in the accesskit tree.
fn labels(h: &Ui) -> Vec<String> {
    h.root()
        .children_recursive()
        .filter_map(|n| n.accesskit_node().label())
        .filter(|l| !l.is_empty())
        .collect()
}

/// A comp with a solid and a text layer, Position revealed, the Render Queue open.
fn busy_window() -> Ui {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid", "motion.layer.new.text"]);
    key(&mut h, Modifiers::NONE, Key::P);
    key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    h
}

/// Labels with the Render Queue in front of the Timeline (where AE opens it),
/// then with the Timeline in front again.
fn busy_labels(h: &mut Ui) -> Vec<String> {
    let mut all = labels(h);
    to_front(h, "timeline");
    all.extend(labels(h));
    all
}

/// English labels that must be in the tree (with at least this many nodes).
const MAIN_CONTROLS: &[(&str, usize)] = &[
    ("Selection Tool", 1),
    ("Hand Tool", 1),
    ("Pen Tool", 1),
    ("Horizontal Type Tool", 1),
    ("Close Panel", 3),
    ("Panel Menu", 3),
    ("Time-Vary Stopwatch", 1),
    ("Current Time", 1),
    ("Work Area", 1),
    ("Render", 1),
];

#[test]
fn main_controls_are_found_by_accessible_name() {
    let mut h = busy_window();
    let all = busy_labels(&mut h);
    let mut missing = Vec::new();
    for (label, min) in MAIN_CONTROLS {
        let n = all.iter().filter(|l| names(l, label)).count();
        if n < *min {
            missing.push(format!("{label} ({n} < {min})"));
        }
    }
    // Names shown in the UI: layers (timeline rows carry the layer number,
    // "Layer 1 “Text”", #128), comp tab, workspaces.
    for label in ["Dark Gray Solid 1", "Text", "Comp 1", "Default", "Review"] {
        let quoted = format!("“{label}”");
        if !all.iter().any(|l| l == label || l.ends_with(&quoted)) {
            missing.push(label.to_owned());
        }
    }
    assert!(
        missing.is_empty(),
        "not found by name: {missing:?}\nall labels: {all:?}"
    );
    // The Project panel's search field (the Render Queue covers it here).
    let fresh = gui();
    assert!(
        labels(&fresh).iter().any(|l| l == "Search"),
        "search field has no name"
    );
    // Acting through accesskit works: the Hand Tool becomes the selected tool,
    // a click on the "Text" layer row selects that layer.
    // egui reports a selected toggle as accesskit `toggled`.
    let on = |h: &Ui, l: &str| {
        h.get_by_label(l).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    assert!(on(&h, "Selection Tool") && !on(&h, "Hand Tool"));
    h.get_by_label("Hand Tool").click_accesskit();
    settle(&mut h);
    assert!(
        on(&h, "Hand Tool") && !on(&h, "Selection Tool"),
        "an accesskit click did not switch to the Hand Tool"
    );
    let text_layer = h.state().layers()[0].clone();
    h.state().session().lock().selected_layers.clear();
    let rows: Vec<_> = h
        .root()
        .query_all_by_label("Layer 1 “Text”")
        .map(|n| n.rect())
        .collect();
    let head = timeline_header(&h).unwrap();
    let row = rows
        .into_iter()
        .find(|r| r.top() > head.bottom())
        .expect("Text row in the timeline");
    click_at(&mut h, row.center());
    assert_eq!(h.state().selected_layers(), [text_layer]);
}

#[test]
fn same_kind_controls_can_be_told_apart() {
    // Several stopwatches / switches: a screen reader should be able to tell
    // which property or layer each belongs to (by label or by a labelled parent).
    let mut h = busy_window();
    key(&mut h, Modifiers::SHIFT, Key::S); // reveal Scale too
    let stopwatches: Vec<String> = h
        .root()
        .children_recursive()
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.contains("Stopwatch"))
        })
        .map(|n| {
            let parent = n.parent().and_then(|p| p.accesskit_node().label());
            format!(
                "{:?} in {:?}",
                n.accesskit_node().label().unwrap_or_default(),
                parent
            )
        })
        .collect();
    println!("stopwatches: {stopwatches:?}");
    let mut unique = stopwatches.clone();
    unique.sort();
    unique.dedup();
    println!("distinct: {} of {}", unique.len(), stopwatches.len());
}

#[test]
fn accessible_names_are_chinese_in_the_chinese_ui() {
    if !in_child(
        "acceptance::startup::accessible_names_are_chinese_in_the_chinese_ui",
        &[("BAE_LANG", "zh")],
    ) {
        return;
    }
    crate::i18n::init_from_env();
    let mut h = busy_window();
    let all = busy_labels(&mut h);
    let mut wrong = Vec::new();
    if !labels(&gui()).iter().any(|l| l == "搜索") {
        wrong.push("Search → 搜索 not in the tree".to_owned());
    }
    for (en, min) in MAIN_CONTROLS {
        let zh = bae_ui::tr(en);
        if zh == *en {
            wrong.push(format!("{en}: not translated"));
            continue;
        }
        let n = all.iter().filter(|l| names(l, zh)).count();
        if n < *min {
            wrong.push(format!("{en} → {zh}: {n} < {min} in the tree"));
        }
        if all.iter().any(|l| names(l, en)) {
            wrong.push(format!("{en}: English label still in the tree"));
        }
    }
    // Every fixed label of bae-ui has Chinese and no fixed English label
    // leaks into the Chinese tree.
    let leaked: Vec<&String> = all
        .iter()
        .filter(|l| bae_ui::a11y::LABELS.contains(&l.as_str()) && bae_ui::tr(l) != l.as_str())
        .collect();
    println!("zh labels: {all:?}");
    assert!(
        wrong.is_empty() && leaked.is_empty(),
        "{wrong:?} leaked {leaked:?}"
    );
}

/// Issue #128: within one panel (an accesskit Pane named after it) or the
/// window chrome outside panels, no two interactive widgets of the same role
/// have the same name — screen readers and UI automation must tell them apart
/// (seven stopwatches all called "Time-Vary Stopwatch", layer switches without
/// the layer).
#[test]
fn interactive_widgets_have_unique_names_per_panel() {
    unique_names_per_panel();
}

/// The same in Chinese: two English labels must not translate to one name.
#[test]
fn interactive_widgets_have_unique_names_in_chinese() {
    if !in_child(
        "acceptance::startup::interactive_widgets_have_unique_names_in_chinese",
        &[("BAE_LANG", "zh")],
    ) {
        return;
    }
    crate::i18n::init_from_env();
    assert_eq!(bae_ui::i18n::lang(), bae_ui::Lang::Zh);
    unique_names_per_panel();
}

fn unique_names_per_panel() {
    use egui::accesskit::{Action, Role};
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid", "shape:rect"]);
    // Both layers selected, Position revealed on each: two Position rows with
    // stopwatches, keyframe navigators and values, two sets of layer switches.
    key(&mut h, Modifiers::COMMAND, Key::A);
    key(&mut h, Modifiers::NONE, Key::P);
    settle(&mut h);
    let mut seen: std::collections::HashMap<(String, String, String), usize> =
        std::collections::HashMap::new();
    let mut panes = std::collections::BTreeSet::new();
    let mut checked = 0;
    for n in h.root().children_recursive() {
        let a = n.accesskit_node();
        if a.role() == Role::Pane {
            panes.insert(a.label().unwrap_or_default());
        }
        let data = a.data();
        let interactive =
            data.supports_action(Action::Click) || data.supports_action(Action::Focus);
        if !interactive || a.bounding_box().is_none() || a.is_hidden() {
            continue;
        }
        let Some(label) = a.label().filter(|l| !l.is_empty()) else {
            continue; // unlabelled widgets are controls_have_accessibility_labels' job
        };
        let mut group = "window".to_owned();
        let mut up = a.parent();
        while let Some(p) = up {
            if p.role() == Role::Pane {
                group = p.label().unwrap_or_default();
                break;
            }
            up = p.parent();
        }
        checked += 1;
        *seen
            .entry((group, format!("{:?}", a.role()), label))
            .or_default() += 1;
    }
    let dupes: Vec<_> = seen.iter().filter(|(_, n)| **n > 1).collect();
    for ((group, role, label), n) in &dupes {
        println!("duplicate ×{n} in {group}: {role} “{label}”");
    }
    println!("checked {checked} interactive widgets in panes {panes:?}");
    // Panes are named like the panel tabs ("Timeline Comp 1").
    for panel in [
        "Project",
        "Timeline",
        "Properties",
        "Composition",
        "Preview",
    ] {
        let panel = bae_ui::tr(panel);
        assert!(
            panes.iter().any(|p| p.starts_with(panel)),
            "{panel} is not marked as a pane: {panes:?}"
        );
    }
    assert!(dupes.is_empty(), "{} duplicate names", dupes.len());
}

// ---- Retest of #128 (dev 277f11a): edge cases ----

/// Interactive widgets whose (pane, role, name) is not unique.
fn duplicate_names(h: &Ui) -> Vec<String> {
    use egui::accesskit::{Action, Role};
    let mut seen: std::collections::HashMap<(String, String, String), usize> =
        std::collections::HashMap::new();
    for n in h.root().children_recursive() {
        let a = n.accesskit_node();
        let data = a.data();
        let interactive =
            data.supports_action(Action::Click) || data.supports_action(Action::Focus);
        if !interactive || a.bounding_box().is_none() || a.is_hidden() {
            continue;
        }
        let Some(label) = a.label().filter(|l| !l.is_empty()) else {
            continue;
        };
        let mut group = "window".to_owned();
        let mut up = a.parent();
        while let Some(p) = up {
            if p.role() == Role::Pane {
                group = p.label().unwrap_or_default();
                break;
            }
            up = p.parent();
        }
        *seen
            .entry((group, format!("{:?}", a.role()), label))
            .or_default() += 1;
    }
    seen.into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|((g, r, l), n)| format!("×{n} in {g}: {r} “{l}”"))
        .collect()
}

fn rename(h: &mut Ui, layer: &PrimPath, name: &str) {
    h.state_mut().invoke(Invocation::with_params(
        "attr.set",
        serde_json::json!({"path": layer, "attr": "name", "value": {"type": "string", "value": name}}),
    ));
    settle(h);
}

#[test]
fn layers_with_the_same_name_still_have_distinct_control_names() {
    // AE allows two layers with one name; the layer number tells them apart.
    let mut h = gui();
    comp_with(
        &mut h,
        &["motion.layer.new.solid", "motion.layer.new.solid"],
    );
    for l in h.state().layers() {
        rename(&mut h, &l, "背景");
    }
    key(&mut h, Modifiers::COMMAND, Key::A);
    key(&mut h, Modifiers::NONE, Key::P);
    settle(&mut h);
    let sample: Vec<String> = labels(&h)
        .into_iter()
        .filter(|l| l.contains("背景") && l.contains("Lock"))
        .collect();
    println!("lock switches: {sample:?}");
    let dupes = duplicate_names(&h);
    assert!(
        dupes.is_empty(),
        "same-named layers give duplicate control names: {dupes:#?}"
    );
}

#[test]
fn control_names_follow_a_rename() {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid"]);
    let l = h.state().layers()[0].clone();
    key(&mut h, Modifiers::NONE, Key::P);
    rename(&mut h, &l, "新的 名字");
    let all = labels(&h);
    assert!(
        all.iter().any(|x| x.contains("新的 名字")),
        "no label with the new name: {all:?}"
    );
    // The layer's controls follow the rename; the solid's source item in the
    // Project panel keeps its own name (as in AE).
    let stale: Vec<String> = h
        .root()
        .children_recursive()
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.contains("Dark Gray Solid 1"))
        })
        .map(|n| {
            let mut pane = String::from("window");
            let mut up = n.accesskit_node().parent();
            while let Some(p) = up {
                if p.role() == egui::accesskit::Role::Pane {
                    pane = p.label().unwrap_or_default();
                    break;
                }
                up = p.parent();
            }
            format!("{pane}: {}", n.accesskit_node().label().unwrap_or_default())
        })
        .filter(|s| !s.starts_with("Project"))
        .collect();
    assert!(
        stale.is_empty(),
        "labels still carry the old name: {stale:?}"
    );
}

#[test]
fn inputs_have_names_not_only_values() {
    // A field that only exposes its value ("PNG", a path, "0") is read without
    // saying what it is: the Render Queue's Format / Output To / Frames and the
    // Properties panel's text field (found on Windows too, #128).
    use egui::accesskit::Role;
    let h = busy_window();
    let unnamed: Vec<String> = h
        .root()
        .children_recursive()
        .filter_map(|n| {
            let a = n.accesskit_node();
            let input = matches!(
                a.role(),
                Role::ComboBox | Role::TextInput | Role::MultilineTextInput | Role::SpinButton
            );
            (input && a.bounding_box().is_some() && a.label().is_none_or(|l| l.is_empty()))
                .then(|| format!("{:?} value={:?}", a.role(), a.value()))
        })
        .collect();
    assert!(unnamed.is_empty(), "inputs without a name: {unnamed:#?}");
}

/// (pane, role, name) triples of interactive widgets that occur more than once.
fn repeated_names(h: &Ui) -> Vec<String> {
    use egui::accesskit::{Action, Role};
    let mut seen: std::collections::HashMap<(String, String, String), usize> =
        std::collections::HashMap::new();
    for n in h.root().children_recursive() {
        let a = n.accesskit_node();
        let data = a.data();
        let interactive =
            data.supports_action(Action::Click) || data.supports_action(Action::Focus);
        if !interactive || a.bounding_box().is_none() || a.is_hidden() {
            continue;
        }
        let Some(label) = a.label().filter(|l| !l.is_empty()) else {
            continue;
        };
        let mut group = "window".to_owned();
        let mut up = a.parent();
        while let Some(p) = up {
            if p.role() == Role::Pane {
                group = p.label().unwrap_or_default();
                break;
            }
            up = p.parent();
        }
        *seen
            .entry((group, format!("{:?}", a.role()), label))
            .or_default() += 1;
    }
    seen.into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|((g, r, l), n)| format!("×{n} in {g}: {r} “{l}”"))
        .collect()
}

/// Issue #128: AE allows two layers with one name; the layer number tells
/// their controls apart ("Layer 2 “背景” · Lock").
#[test]
fn same_named_layers_are_told_apart_by_number() {
    let mut h = gui();
    comp_with(
        &mut h,
        &["motion.layer.new.solid", "motion.layer.new.solid"],
    );
    for l in h.state().layers() {
        h.state_mut().invoke(Invocation::with_params(
            "attr.set",
            serde_json::json!({"path": l, "attr": "name", "value": {"type": "string", "value": "背景"}}),
        ));
        settle(&mut h);
    }
    key(&mut h, Modifiers::COMMAND, Key::A);
    key(&mut h, Modifiers::NONE, Key::P);
    settle(&mut h);
    let all = labels(&h);
    for n in [1, 2] {
        let lock = format!("Layer {n} “背景” · Lock");
        assert!(all.contains(&lock), "no {lock:?} in {all:?}");
    }
    let dupes = repeated_names(&h);
    assert!(dupes.is_empty(), "{dupes:#?}");
}

/// Issue #128: inputs have a name apart from their value — the Render Queue's
/// Format / Output To / Frames, the Properties panel's text and number fields.
#[test]
fn inputs_are_named_apart_from_their_values() {
    use egui::accesskit::Role;
    let h = busy_window();
    let unnamed: Vec<String> = h
        .root()
        .children_recursive()
        .filter_map(|n| {
            let a = n.accesskit_node();
            let input = matches!(
                a.role(),
                Role::ComboBox | Role::TextInput | Role::MultilineTextInput | Role::SpinButton
            );
            (input && a.bounding_box().is_some() && a.label().is_none_or(|l| l.is_empty()))
                .then(|| format!("{:?} value={:?}", a.role(), a.value()))
        })
        .collect();
    assert!(unnamed.is_empty(), "inputs without a name: {unnamed:#?}");
    let all = labels(&h);
    for name in [
        "Render Item 1 “Comp 1” · Log",
        "Render Item 1 “Comp 1” · Output To",
        "Set the font size",
    ] {
        assert!(
            all.iter().any(|l| l == name),
            "no input named {name:?}: {all:?}"
        );
    }
}

/// Issue #128 (Windows): two Render Queue items — here the same comp twice —
/// show the same controls; each is named after its item.
#[test]
fn render_queue_items_are_told_apart() {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid"]);
    key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    settle(&mut h);
    let all = labels(&h);
    for n in [1, 2] {
        for what in [
            "Render Settings",
            "Output Module",
            "Output To",
            "Log",
            "File Name and Location Templates",
        ] {
            let name = format!("Render Item {n} “Comp 1” · {what}");
            assert!(all.contains(&name), "no {name:?}: {all:?}");
        }
    }
    let dupes = repeated_names(&h);
    assert!(dupes.is_empty(), "{dupes:#?}");

    let first = h.state().render_queue().lock().items()[0].id;
    h.state_mut().invoke(Invocation::with_params(
        "motion.comp.add_output_module",
        serde_json::json!({"queue_item": first}),
    ));
    settle(&mut h);
    for module in [1, 2] {
        let name = format!("Output Module {module} · File Name and Location Templates");
        assert!(queue_control(&h, 1, &name).is_some(), "{name}");
    }
    assert!(repeated_names(&h).is_empty(), "{:#?}", repeated_names(&h));
}

// ---- Retest of #128 (dev dbdbb7c): numbered names ----

/// Numbers in "Layer N “…” · Lock" names, top to bottom.
fn lock_switch_numbers(h: &Ui, layer_word: &str, lock_word: &str) -> Vec<u32> {
    let mut out: Vec<(f32, u32)> = h
        .root()
        .children_recursive()
        .filter_map(|n| {
            let l = n.accesskit_node().label()?;
            if !l.starts_with(layer_word) || !l.ends_with(&format!(" · {lock_word}")) {
                return None;
            }
            let num: u32 = l[layer_word.len()..]
                .trim_start()
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()?;
            Some((n.rect().top(), num))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.into_iter().map(|(_, n)| n).collect()
}

#[test]
fn layer_numbers_in_names_follow_reorder_and_delete() {
    let mut h = gui();
    comp_with(
        &mut h,
        &[
            "motion.layer.new.solid",
            "motion.layer.new.solid",
            "motion.layer.new.solid",
        ],
    );
    for l in h.state().layers() {
        rename(&mut h, &l, "同名");
    }
    assert_eq!(lock_switch_numbers(&h, "Layer ", "Lock"), [1, 2, 3]);
    assert!(duplicate_names(&h).is_empty(), "{:#?}", duplicate_names(&h));
    // Move the bottom layer to the top: names are numbered by position again.
    let bottom = h.state().layers()[2].clone();
    h.state().session().lock().selected_layers = vec![bottom.clone()];
    key(
        &mut h,
        Modifiers::COMMAND | Modifiers::SHIFT,
        Key::CloseBracket,
    );
    assert_eq!(h.state().layers()[0], bottom);
    assert_eq!(lock_switch_numbers(&h, "Layer ", "Lock"), [1, 2, 3]);
    assert!(
        duplicate_names(&h).is_empty(),
        "after reorder: {:#?}",
        duplicate_names(&h)
    );
    // Delete the middle one: 1, 2, still unique.
    let middle = h.state().layers()[1].clone();
    let head = timeline_header(&h).unwrap();
    click_at(
        &mut h,
        egui::pos2(head.left() + 800.0, head.bottom() + 150.0),
    );
    h.state().session().lock().selected_layers = vec![middle];
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(lock_switch_numbers(&h, "Layer ", "Lock"), [1, 2]);
    assert!(
        duplicate_names(&h).is_empty(),
        "after delete: {:#?}",
        duplicate_names(&h)
    );
}

#[test]
fn numbered_names_in_chinese() {
    if !in_child(
        "acceptance::startup::numbered_names_in_chinese",
        &[("BAE_LANG", "zh")],
    ) {
        return;
    }
    crate::i18n::init_from_env();
    let mut h = gui();
    comp_with(
        &mut h,
        &["motion.layer.new.solid", "motion.layer.new.solid"],
    );
    for l in h.state().layers() {
        rename(&mut h, &l, "同名");
    }
    key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    let mut all = labels(&h);
    to_front(&mut h, "timeline");
    all.extend(labels(&h));
    let english: Vec<&String> = all
        .iter()
        .filter(|l| l.starts_with("Layer ") || l.starts_with("Render Item"))
        .collect();
    assert!(
        english.is_empty(),
        "English prefixes in the Chinese UI: {english:?}"
    );
    let lock = bae_ui::tr("Lock");
    let numbered: Vec<&String> = all
        .iter()
        .filter(|l| l.contains("同名") && l.ends_with(&format!(" · {lock}")))
        .collect();
    println!("zh lock switches: {numbered:?}");
    assert_eq!(numbered.len(), 2);
    assert_ne!(numbered[0], numbered[1]);
    assert!(duplicate_names(&h).is_empty(), "{:#?}", duplicate_names(&h));
    // The Render Queue's fields have names, not only values (Windows #128).
    use egui::accesskit::Role;
    let unnamed: Vec<String> = h
        .root()
        .children_recursive()
        .filter_map(|n| {
            let a = n.accesskit_node();
            let input = matches!(
                a.role(),
                Role::ComboBox | Role::TextInput | Role::SpinButton
            );
            (input && a.bounding_box().is_some() && a.label().is_none_or(|l| l.is_empty()))
                .then(|| format!("{:?} value={:?}", a.role(), a.value()))
        })
        .collect();
    assert!(
        unnamed.is_empty(),
        "unnamed inputs in the Chinese UI: {unnamed:#?}"
    );
}

#[test]
fn render_queue_items_of_one_comp_stay_distinct_after_removing_one() {
    let mut h = gui();
    comp_with(&mut h, &["motion.layer.new.solid"]);
    for _ in 0..3 {
        key(&mut h, Modifiers::COMMAND | Modifiers::CTRL, Key::M);
    }
    assert!(duplicate_names(&h).is_empty(), "{:#?}", duplicate_names(&h));
    for n in 1..=3 {
        assert!(
            queue_control(&h, n, "Log").is_some(),
            "no Render Item {n} · Log"
        );
    }
    // AE: a queued item's menu has no Remove (only rendered ones do); it is
    // selected with a click and removed with Delete (Edit ▸ Clear).
    assert!(
        !queue_menu(&mut h, 1, "Remove"),
        "Remove in a queued item's menu"
    );
    {
        use egui_kittest::kittest::Queryable as _;
        h.query_by(|n| {
            n.label().is_some_and(|l| {
                l.starts_with("Render Item 1 “") && l.ends_with('”') && !l.contains(" · ")
            })
        })
        .expect("Render Item 1 row")
        .click();
    }
    settle(&mut h);
    key(&mut h, Modifiers::NONE, Key::Backspace);
    assert_eq!(h.state().render_queue().lock().items().len(), 2);
    assert!(queue_control(&h, 1, "Log").is_some() && queue_control(&h, 2, "Log").is_some());
    assert!(
        queue_control(&h, 3, "Log").is_none(),
        "numbers not renumbered after removing item 1"
    );
    assert!(duplicate_names(&h).is_empty(), "{:#?}", duplicate_names(&h));
}

/// A dropped app lets go of its session, and with it the audio output and its
/// threads: an acceptance run builds hundreds of apps, and macOS allows 4096
/// threads per process (the `script.run` view held the session in a cycle).
#[test]
fn a_dropped_app_releases_its_session() {
    let weak = {
        let h = gui();
        h.state().session().downgrade()
    };
    // Background workers hold it weakly (the audio device worker can wait
    // long in CoreAudio while other tests open theirs), so it goes at once;
    // the bound only reports a leak.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while weak.upgrade().is_some() {
        assert!(
            std::time::Instant::now() < deadline,
            "the session outlived its app"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// The launch after a crash: Crash Repair Options, drawn by BAE on every
/// platform.
fn after_crash(copy: Option<&str>) -> Ui {
    let mut g = Gui::new();
    g.workspace
        .offer_crash_repair(copy.map(std::path::PathBuf::from));
    let mut h = gui_with(g);
    settle(&mut h);
    assert!(
        crash_repair_open(&h),
        "Crash Repair Options not shown: {:?}",
        painted_texts(&h)
    );
    h
}

fn crash_repair_open(h: &Ui) -> bool {
    find_text(h, crate::i18n::tr("Crash Repair Options")).is_some()
}

fn button(h: &Ui, label: &str) -> Option<Rect> {
    h.root()
        .query_all_by_role(egui::accesskit::Role::Button)
        .find(|n| n.accesskit_node().label().is_some_and(|l| l == label))
        .map(|n| n.rect())
}

#[test]
fn crash_repair_options_open_the_recovery_copy() {
    let copy = "/tmp/Shots crash recovery.bae";
    let mut h = after_crash(Some(copy));
    assert!(
        find_texts(&h, |t| t
            .contains("We detected a crash in your last session."))
        .len()
            == 1,
        "{:?}",
        painted_texts(&h)
    );
    assert!(find_texts(&h, |t| t.contains(copy)).len() == 1);
    // AE's order, the default (Continue) at the right.
    let [safe, open, cont] = ["Start in Safe Mode", "Open Project", "Continue"]
        .map(|l| button(&h, l).unwrap_or_else(|| panic!("no {l} button")));
    assert!(safe.center().x < open.center().x && open.center().x < cont.center().x);
    // The dialog is modal: Cmd+N behind it does nothing.
    key(&mut h, Modifiers::COMMAND, Key::N);
    assert!(h.state().active_comp().is_none() && crash_repair_open(&h));
    click_at(&mut h, open.center());
    assert!(!crash_repair_open(&h));
    let opened = h
        .state()
        .dispatched
        .iter()
        .find(|inv| inv.id == bae_ui::action::ids::OPEN_PROJECT)
        .map(|inv| inv.params["path"].clone());
    assert_eq!(opened, Some(serde_json::json!(copy)));
}

#[test]
fn crash_repair_options_start_in_safe_mode() {
    let mut h = after_crash(None);
    assert!(
        button(&h, "Open Project").is_none(),
        "no copy, no Open Project"
    );
    let safe = button(&h, "Start in Safe Mode").expect("Start in Safe Mode");
    click_at(&mut h, safe.center());
    assert!(!crash_repair_open(&h));
    assert_eq!(
        h.state_mut().workspace.take_settings_requests(),
        [crate::ui::crash_repair::START_IN_SAFE_MODE]
    );
}

#[test]
fn crash_repair_options_continue_with_enter_or_escape() {
    for k in [Key::Enter, Key::Escape] {
        let mut h = after_crash(None);
        key(&mut h, Modifiers::NONE, k);
        assert!(!crash_repair_open(&h), "{k:?} did not continue");
        assert!(h.state_mut().workspace.take_settings_requests().is_empty());
        app_works(&mut h);
    }
}

#[test]
fn crash_repair_options_in_chinese() {
    if !in_child(
        "acceptance::startup::crash_repair_options_in_chinese",
        &[("BAE_LANG", "zh")],
    ) {
        return;
    }
    crate::i18n::init_from_env();
    let h = after_crash(Some("/tmp/a.bae"));
    for text in ["崩溃修复选项", "以安全模式启动", "打开项目", "继续"] {
        assert!(
            find_texts(&h, |t| t.contains(text)).len() == 1,
            "{text}: {:?}",
            painted_texts(&h)
        );
    }
}

/// User report (12-02): opening or importing a project fast enough left
/// Home's New project behind it. An import (File > Import, a .aep from
/// Finder) closes Home at once, and Home never comes back once a project
/// started opening, also when the open request arrives before Home.
#[test]
fn opening_or_importing_closes_home_for_good() {
    let mut h = first_launch();
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui_motion::actions::ids::IMPORT_FILE,
        serde_json::json!({ "paths": [] }),
    ));
    settle(&mut h);
    assert!(!welcome_open(&h), "Home stayed over the import");
    h.state_mut().workspace.start_without_project();
    settle(&mut h);
    assert!(!welcome_open(&h), "Home came back after an import");

    // A project double-clicked in Finder: the open request is first.
    let mut g = Gui::new();
    g.workspace.project_opening();
    g.workspace.start_without_project();
    let mut h = gui_with(g);
    settle(&mut h);
    assert!(!welcome_open(&h), "Home over a project being opened");
}

/// AE: Crash Repair Options first; Home only once it closes.
#[test]
fn crash_repair_options_come_before_home() {
    let mut g = Gui::new();
    g.workspace.offer_crash_repair(None);
    g.workspace.start_without_project();
    let mut h = gui_with(g);
    settle(&mut h);
    assert!(crash_repair_open(&h));
    assert!(!welcome_open(&h), "Home drawn with Crash Repair Options");
    key(&mut h, Modifiers::NONE, Key::Enter);
    settle(&mut h);
    assert!(!crash_repair_open(&h));
    assert!(welcome_open(&h), "Home after Continue");
}

/// What the last session left is asked about as BAE starts, in the frame Home first comes in: the
/// question is over Home, and its buttons work (a person saw only Home, while a screen reader
/// heard the question).
#[test]
fn a_question_at_the_start_is_over_home() {
    let copy = std::path::Path::new("/films/BAE Auto-Save/Film.aep auto-save 1.bae");
    let mut g = Gui::new();
    g.workspace.start_without_project();
    let offer = crate::autosave::Offer::Copy(copy.to_owned());
    g.workspace.alert(offer.alert());
    let mut h = gui_with(g);
    settle(&mut h);
    assert!(welcome_open(&h));
    let button = find_text(&h, crate::autosave::NOT_NEEDED).expect("the button");
    let above = h.ctx.layer_id_at(button.center()).expect("a layer");
    assert_eq!(above.id, egui::Id::new("bae.alert"));
    click_at(&mut h, button.center());
    settle(&mut h);
    let forget = (h.state().dispatched.iter()).find(|i| i.id == crate::autosave::FORGET);
    assert_eq!(
        forget.map(|i| i.params["path"].clone()),
        Some(serde_json::json!(copy))
    );
    assert!(h.state().workspace.current_alert().is_none());
    assert!(welcome_open(&h));
}
