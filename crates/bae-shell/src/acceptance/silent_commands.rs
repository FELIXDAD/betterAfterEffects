//! Commands that do nothing and say nothing. In a few usual states every menu item that can
//! be chosen, and every shortcut, runs; where the project, the session, the tools, the panels
//! and all that is painted stay as they were, and nothing is said, the user sees "no
//! reaction". Lists them (a survey, not a check):
//!
//! ```text
//! cargo test -p bae-shell --lib -- silent_commands --ignored --nocapture
//! ```

use std::collections::BTreeMap;

use super::*;

/// What a user could notice, by name.
fn look(h: &Ui) -> BTreeMap<String, String> {
    let mut seen = BTreeMap::new();
    let mut add = |name: &str, value: String| seen.insert(name.to_owned(), value);
    let gui = h.state();
    add("project", gui.stage().revision().to_string());
    add("notice", gui.status.notice.clone());
    let d = &gui.dialogs;
    add(
        "asked",
        format!(
            "{:?}{:?}{:?}{:?}{:?}",
            d.errors, d.unexpected, d.suggested, d.asked, d.asked_replace
        ),
    );
    add(
        "panels",
        format!(
            "{:?}{:?}",
            gui.workspace.open_panels(),
            gui.workspace.focused_kind()
        ),
    );
    add("workspace", gui.workspace.active_workspace().to_owned());
    add("preferences", gui.prefs.generation().to_string());
    add("queue", gui.render_queue().lock().items().len().to_string());
    let tools = gui.app.resource::<bae_ui_motion::tools::SharedTools>();
    add("tools", format!("{tools:?}"));
    add("painted", painted_texts(h).join("|"));
    add("shapes", h.output().shapes.len().to_string());
    add("quit", gui.quit.to_string());
    add(
        "copied",
        format!("{:?}", h.output().platform_output.commands),
    );
    let mut name = String::new();
    for line in format!("{:#?}", *gui.session().lock()).lines() {
        let own = line
            .strip_prefix("    ")
            .filter(|l| !l.starts_with([' ', '}', ']', ')']));
        if let Some((field, value)) = own.and_then(|l| l.split_once(": ")) {
            name = format!("session.{field}");
            seen.insert(name.clone(), value.to_owned());
        } else if let Some(value) = seen.get_mut(&name) {
            value.push_str(line.trim());
        }
    }
    seen
}

fn changed(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Vec<String> {
    let differs =
        |(name, value): (&String, &String)| (before.get(name) != Some(value)).then(|| name.clone());
    after.iter().filter_map(differs).collect()
}

/// Only when keys were pressed, how long something took, or what a frame leaves behind.
const NOT_SEEN: &[&str] = &[
    "session.last_u",
    "session.last_l",
    "session.last_m",
    "session.last_e",
    "session.last_f",
    "session.last_s",
    "session.playback_stats",
    "session.validated",
    "session.layer_times",
    "session.frame_render_time",
    "session.timing_column_frame",
    "session.controls_views",
    "session.reserved",
    "session.pending",
    "session.artwork",
    "session.cached_preview",
    "session.output_devices",
    "session.opening_audio",
    "session.retry_audio_after",
    "session.output",
    "session.held_viewer_time",
    "session.info",
];

fn survey(state: &str, prepare: fn(&mut Ui)) {
    let fresh = || {
        let mut h = gui();
        prepare(&mut h);
        settle(&mut h);
        settle(&mut h);
        h
    };
    let mut h = fresh();
    let mut runs: Vec<(String, Invocation, Option<String>)> = Vec::new();
    for item in h.state().menu_items() {
        if item.enabled {
            let title = format!("menu {} > {}", item.path.join(" > "), item.title);
            runs.push((title, item.invocation, None));
        }
    }
    let greyed: Vec<Invocation> = (h.state().menu_items().into_iter())
        .filter(|i| !i.enabled)
        .map(|i| i.invocation)
        .collect();
    for b in &h.state().workspace.keymap().bindings {
        let inv = Invocation::with_params(b.action.clone(), b.params.clone());
        if !runs.iter().any(|(_, i, _)| *i == inv) {
            let grey = if greyed.contains(&inv) {
                " (greyed)"
            } else {
                ""
            };
            runs.push((format!("key {:?}{grey}", b.chord), inv, b.when.clone()));
        }
    }
    let _ = bae_platform::take_launches();
    let (mut ran, mut silent) = (0, 0);
    for (title, inv, panel) in runs {
        if matches!(inv.id.as_str(), ids::QUIT) {
            continue;
        }
        h.state_mut()
            .workspace
            .focus_panel(panel.as_deref().unwrap_or("timeline"));
        // (What the last one said would hide that this one says it, too.)
        h.state_mut().status.say(String::new());
        settle(&mut h);
        let before = look(&h);
        settle(&mut h);
        // What changes by itself.
        let restless = changed(&before, &look(&h));
        let before = look(&h);
        let outcomes = h.state().outcomes.len();
        h.state_mut().invoke(inv.clone());
        settle(&mut h);
        ran += 1;
        let mut what = changed(&before, &look(&h));
        what.retain(|n| !NOT_SEEN.contains(&n.as_str()) && !restless.contains(n));
        let launched = !bae_platform::take_launches().is_empty();
        if what.is_empty() && !launched {
            silent += 1;
            let said: Vec<_> = (h.state().outcomes[outcomes..].iter())
                .map(|(id, outcome)| format!("{id}: {outcome}"))
                .collect();
            println!(
                "DBG {state} | {title} | {} {} | {}",
                inv.id,
                inv.params,
                said.join("; ")
            );
        } else {
            h = fresh();
        }
    }
    println!("DBG {state}: {silent} of {ran} say and do nothing");
}

fn select(h: &mut Ui, name: &str) {
    let comp = h.state().active_comp().unwrap();
    let stage = h.state().stage();
    let layers = bae_motion::query::comp_layers(stage, &comp);
    let layer = layers
        .into_iter()
        .find(|l| bae_motion::query::display_name_of(stage, l).contains(name));
    let layer = layer.unwrap_or_else(|| panic!("no layer {name}"));
    h.state().session().lock().selected_layers = vec![layer];
    settle(h);
}

const LAYERS: [&str; 3] = [
    "motion.layer.new.solid",
    "shape:rect",
    "motion.layer.new.text",
];

#[test]
#[ignore = "survey"]
fn silent_commands_no_comp() {
    survey("no comp", |_| {});
}

#[test]
#[ignore = "survey"]
fn silent_commands_empty_comp() {
    survey("empty comp", new_comp);
}

#[test]
#[ignore = "survey"]
fn silent_commands_nothing_selected() {
    survey("nothing selected", |h| {
        comp_with(h, &LAYERS);
        h.state().session().lock().selected_layers.clear();
    });
}

#[test]
#[ignore = "survey"]
fn silent_commands_a_solid() {
    survey("a solid", |h| {
        comp_with(h, &LAYERS);
        select(h, "Solid");
    });
}

#[test]
#[ignore = "survey"]
fn silent_commands_text() {
    survey("text", |h| comp_with(h, &LAYERS));
}

#[test]
#[ignore = "survey"]
fn silent_commands_a_shape() {
    survey("a shape", |h| {
        comp_with(h, &LAYERS);
        select(h, "Shape");
    });
}
