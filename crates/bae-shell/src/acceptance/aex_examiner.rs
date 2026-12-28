//! What BAE answers our examiner (`crates/bae-aex-runner/examples/examiner`) while the user
//! changes one of its parameters: then its scripts run, as they do not when a script of the
//! user's changes it. `tools/aex-examiner/run.py used` runs this with the scene After Effects
//! was asked in and says where the plug-in is and where its answers go.

use super::*;
use bae_aex::effect::{dialog, scripts};
use serde_json::{Value as Json, json};
use std::sync::mpsc::channel;
use std::time::Duration;

struct Scene {
    h: Ui,
    wakes: std::sync::mpsc::Receiver<()>,
}

impl Scene {
    fn run(&mut self, id: &str, params: Json) -> (Outcome, Json) {
        let inv = Invocation::with_params(id, params);
        self.h.state_mut().doc.run_with_output(&inv)
    }

    /// Runs `source` in the engine that keeps what was run before.
    fn script(&mut self, name: &str, source: &str) -> Result<Json, String> {
        let params =
            json!({"session": "main", "source": source, "name": name, "time_limit": 120.0});
        let (_, output) = self.run(bae_script::RUN_SCRIPT, params);
        match serde_json::from_value::<bae_script::ScriptReport>(output) {
            Ok(report) => report.error.map_or(Ok(report.result), Err),
            Err(e) => Err(e.to_string()),
        }
    }

    /// The user gives the slider `Do` of `effect` the value `n`.
    fn change(&mut self, effect: &str, n: i64) {
        const DO: u32 = 2;
        let value = json!({"type": "int", "value": n});
        let set = json!({"path": effect, "attr": format!("param:{DO:04}"), "value": value});
        let (outcome, _) = self.run("attr.set", set);
        assert!(!matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
        let request = dialog::Request {
            effect: PrimPath::new(effect).unwrap(),
            time: bae_model::Time::ZERO,
            action: dialog::DialogAction::Changed(DO),
            step: None,
        };
        let stage = self.h.state().doc.stage().reading_copy();
        let asked = std::thread::spawn(move || {
            let no_window = || unreachable!("a quiet question draws nothing");
            dialog::run(&stage, request, 0, |_| {}, no_window, None)
        });
        while !asked.is_finished() {
            let _ = self.wakes.recv_timeout(Duration::from_millis(5));
            let comp = PrimPath::new("/comps/first").unwrap();
            let stage = self.h.state().doc.stage();
            let (facts, stamp) = (bae_render::eval::comp_facts(stage, &comp), stage.revision());
            bae_aex::effect::idle(facts.as_ref(), stamp, &mut |plugin, source| {
                let said = self.script(plugin, source);
                let said = said.map(|v| match v {
                    Json::String(text) => text,
                    Json::Null => "undefined".to_owned(),
                    other => other.to_string(),
                });
                (said, self.h.state().doc.stage().revision())
            });
        }
        if let Err(e) = asked.join().unwrap() {
            println!("change {n}: {e}");
        }
    }
}

#[test]
#[ignore = "tools/aex-examiner/run.py runs it"]
fn the_examiner_is_answered_while_the_user_works() {
    let scene = std::env::var_os("EXAMINER_SCENE").expect("EXAMINER_SCENE");
    let scene = std::fs::read_to_string(scene).unwrap();
    let mut gui = Gui::new();
    let dirs = bae_platform::AppDirs::resolve().unwrap();
    gui.app.insert_resource(dirs);
    assert!(bae_aex::runner_exe().is_some(), "no bae-aex-runner");
    bae_aex::load_installed(&mut gui.app, true);
    let (woken, wakes) = channel();
    let woken = std::sync::Mutex::new(woken);
    scripts::run_here(move || woken.lock().unwrap().send(()).unwrap());
    let h = gui_with(gui);
    let mut scene_now = Scene { h, wakes };
    let begins = "var SAID = []; function say(t) { SAID.push(t); } function DRAW() {}";
    scene_now.script("scene", begins).unwrap();
    // What the user does (`CHANGE(effect, n);`, a line of its own) is between two scripts.
    let mut part = String::new();
    let mut changes = 0;
    for line in scene.lines().chain(["CHANGE(end)"]) {
        let Some(change) = line.strip_prefix("CHANGE(") else {
            part.push_str(line);
            part.push('\n');
            continue;
        };
        if let Err(e) = scene_now.script("scene", &std::mem::take(&mut part)) {
            panic!("the scene, after {changes} changes: {e}");
        }
        let change = change.trim_end_matches([';', ')']);
        let Some((effect, n)) = change.split_once(", ") else {
            break;
        };
        let path = scene_now.script("scene", &format!("{effect}._path"));
        let path = path.unwrap().as_str().unwrap().to_owned();
        scene_now.change(&path, n.parse().unwrap());
        changes += 1;
    }
    println!("{changes} changes");
    assert!(changes > 10);
}
