//! Real projects, one after the other: each is opened in the whole window,
//! its comps are shown, and it is saved as `.bae` and `.aep` and opened again.
//! Nothing is written next to a project: copies go to a folder of the test.
//!
//! ```text
//! BAE_CORPUS=list.txt cargo test --release -p bae-shell corpus -- --ignored --nocapture
//! ```
//!
//! `list.txt`: a path per line. Prints a line per project; what went wrong is
//! marked `!!`. `BAE_CORPUS_PART=2/6`: the second of six parts.
//! `BAE_CORPUS_PLUGINS=1`: with the AE plug-ins installed here, as in the app
//! (their list of parameters goes into an `.aep`); the runner is
//! `BAE_AEX_RUNNER`, or next to the test program.
//! `BAE_CORPUS_KEEP=<folder>`: keeps each `.aep` BAE wrote there, named by its
//! line, to open in After Effects (`tools/ae/open_all.jsx`): BAE reads its own
//! files even where AE says that they are damaged.

use std::time::{Duration, Instant};

use super::*;

/// Comps shown per project, the ones with the most layers first.
const COMPS: usize = 6;
/// UI frames each is shown for.
const FRAMES: usize = 12;

#[derive(PartialEq)]
pub(super) struct Counts {
    comps: usize,
    layers: usize,
    effects: usize,
    texts: usize,
}

impl std::fmt::Display for Counts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Counts {
            comps,
            layers,
            effects,
            texts,
        } = self;
        write!(
            f,
            "{comps} comps, {layers} layers, {effects} effects, {texts} texts"
        )
    }
}

pub(super) fn counts(stage: &Stage) -> Counts {
    let comps = bae_motion::query::comps(stage);
    let layers: Vec<_> = (comps.iter())
        .flat_map(|c| bae_motion::query::comp_layers(stage, c))
        .collect();
    let effects = |l| bae_motion::effect::effects_of(stage, l).len();
    let is_text = |l: &&bae_model::PrimPath| {
        bae_motion::query::layer_kind(stage, l).as_deref() == Some("text")
    };
    Counts {
        comps: comps.len(),
        texts: layers.iter().filter(is_text).count(),
        effects: layers.iter().map(effects).sum(),
        layers: layers.len(),
    }
}

fn open(file: &Path, notes: &mut Vec<String>) -> Ui {
    let mut gui = Gui::new();
    gui.with_gpu();
    if std::env::var_os("BAE_CORPUS_PLUGINS").is_some() {
        let dirs = bae_platform::AppDirs::resolve().unwrap();
        gui.app.insert_resource(dirs);
        assert!(bae_aex::runner_exe().is_some(), "no bae-aex-runner");
        bae_aex::load_installed(&mut gui.app, true);
    }
    let mut h = gui_with(gui);
    h.state_mut().dialogs.open.push_back(Some(file.to_owned()));
    h.state_mut().invoke(Invocation::new(ids::OPEN_PROJECT));
    settle(&mut h);
    notes.extend(h.state().dialogs.errors.iter().map(|e| format!("!! {e}")));
    h
}

/// The project as text to compare with what was saved, without what saving adds:
/// where a footage file lies from the project's folder.
fn saved_lines(stage: &Stage) -> String {
    fn strip(json: &mut serde_json::Value) {
        match json {
            serde_json::Value::Object(map) => {
                map.remove(bae_model::asset::attrs::RELATIVE);
                map.values_mut().for_each(strip);
            }
            serde_json::Value::Array(list) => list.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut json = bae_model::export_flattened_json(stage);
    strip(&mut json);
    format!("{json:#}")
}

fn one(line: usize, file: &Path, dir: &Path, notes: &mut Vec<String>) {
    let began = Instant::now();
    let copy = dir.join(file.file_name().unwrap());
    if let Err(e) = std::fs::copy(file, &copy) {
        notes.push(format!("not copied: {e}"));
        return;
    }
    let mut h = open(&copy, notes);
    let there = counts(h.state().stage());
    notes.push(format!(
        "{there}, open in {:.1} s",
        began.elapsed().as_secs_f64()
    ));
    if there.comps == 0 {
        return;
    }

    let mut comps = bae_motion::query::comps(h.state().stage());
    comps.sort_by_key(|c| {
        std::cmp::Reverse(bae_motion::query::comp_layers(h.state().stage(), c).len())
    });
    let shown = std::env::var_os("BAE_CORPUS_KEEP").map_or(COMPS, |_| 0);
    for comp in comps.iter().take(shown) {
        let began = Instant::now();
        let name = h.state().name(comp);
        h.state().session().lock().open_comp(comp);
        let mut slowest = Duration::ZERO;
        for _ in 0..FRAMES {
            let began = Instant::now();
            frame(&mut h);
            slowest = slowest.max(began.elapsed());
        }
        if slowest > Duration::from_secs(2) {
            notes.push(format!("!! {name}: a UI frame of {slowest:.1?}"));
        }
        let errors = h.state().session().lock().expr_errors.clone();
        if !errors.is_empty() {
            notes.push(format!("{name}: {} expression errors", errors.len()));
        }
        for e in errors.iter().take(4) {
            let why = e.message.lines().next().unwrap_or("");
            notes.push(format!("  {} {}: {why}", e.prim, e.attr));
        }
        let _ = began;
    }

    // As BAE's own project, and back.
    let before = saved_lines(h.state().stage());
    let bae = dir.join("saved.bae");
    if let Err(e) = h.state_mut().doc.save_as(&bae) {
        notes.push(format!("!! not saved as .bae: {e:#}"));
        return;
    }
    let again = open(&bae, notes);
    if let Some(how) = monkey::difference(&before, &saved_lines(again.state().stage())) {
        notes.push(format!("!! .bae: not what was saved {how}"));
    }
    drop(again);

    // As an AE project. What it cannot hold yet is told before anything is
    // written.
    let aep = dir.join("saved.aep");
    match h.state_mut().doc.save_as(&aep) {
        Err(e) => {
            let why = format!("{e:#}");
            let first: Vec<&str> = why.lines().take(3).collect();
            notes.push(format!("no .aep: {}", first.join(" / ")));
        }
        Ok(()) => {
            if let Some(kept) = std::env::var_os("BAE_CORPUS_KEEP") {
                let kept = PathBuf::from(kept).join(format!("{line}.aep"));
                std::fs::copy(&aep, kept).expect("keep the AE project");
            }
            let again = open(&aep, notes);
            let now = counts(again.state().stage());
            if now != there {
                notes.push(format!("!! .aep: {now}"));
            } else {
                notes.push(".aep ok".into());
            }
        }
    }
}

#[test]
#[ignore = "opens the projects BAE_CORPUS lists"]
fn every_project_opens_and_saves() {
    let list = std::env::var_os("BAE_CORPUS").expect("BAE_CORPUS");
    let list = std::fs::read_to_string(list).unwrap();
    let files: Vec<&str> = (list.lines())
        .map(|l| l.trim_start_matches('\u{feff}').trim())
        .filter(|l| !l.is_empty())
        .collect();
    let (part, parts) = std::env::var("BAE_CORPUS_PART")
        .ok()
        .and_then(|p| {
            let (a, b) = p.split_once('/')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .unwrap_or((1usize, 1usize));
    for (i, file) in files.iter().enumerate() {
        if i % parts != part - 1 {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Vec::new();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            one(i, Path::new(file), dir.path(), &mut notes);
        }));
        if let Err(why) = done {
            let why = (why.downcast_ref::<String>().map(String::as_str))
                .or(why.downcast_ref::<&str>().copied())
                .unwrap_or("?");
            notes.push(format!("!! PANIC: {}", why.lines().next().unwrap_or("")));
        }
        println!("{i} {file}\n    {}", notes.join("\n    "));
    }
}
