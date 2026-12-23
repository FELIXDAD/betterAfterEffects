//! What a script leaves behind to be called later (controls, tasks, functions
//! of a session) works however often objects are collected: nothing else holds
//! what is only in a function's variables.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};

use super::*;
use crate::native::COLLECT_ALWAYS;

/// A socket that answers what it was sent, once for each time; the rest of
/// the application is not there.
struct Echo(Mutex<Vec<String>>);

impl ScriptApplication for Echo {
    fn locale(&self) -> &'static str {
        "en_US"
    }

    fn call(&self, _: &RunScope, _: &Stage, operation: &str, args: &Json) -> Result<Json, String> {
        let mut sent = self.0.lock().unwrap();
        match operation {
            "socketOpen" => Ok(json!(7)),
            "socketWrite" => {
                sent.push(args["text"].as_str().unwrap().to_owned());
                Ok(json!(true))
            }
            "socketRead" => Ok(json!({"text": sent.pop().unwrap_or_default(), "eof": false})),
            _ => Err(format!("{operation} is not there")),
        }
    }

    fn render_samples(
        &self,
        _: &Stage,
        _: RunChanges<'_>,
        _: &PrimPath,
        _: Time,
        _: &Arc<bae_anim::ImageSamples>,
    ) -> Result<(), String> {
        Ok(())
    }
}

struct Desk {
    windows: ScriptWindows,
    sessions: ScriptSessions,
    commands: CommandRegistry,
    stage: Stage,
}

impl Desk {
    /// `always`: objects are collected wherever they may be.
    fn new(always: bool) -> Self {
        COLLECT_ALWAYS.store(always, Ordering::Relaxed);
        let defs = Arc::new(Registry::<EffectDef>::new());
        let (windows, sessions) = (ScriptWindows::default(), ScriptSessions::default());
        let mut commands = standard_commands(defs.clone());
        let run = RunScript {
            windows: Some(windows.clone()),
            sessions: sessions.clone(),
            application: Some(Arc::new(Echo(Mutex::default()))),
            ..RunScript::standalone(defs)
        };
        commands.register(run).unwrap();
        Desk {
            windows,
            sessions,
            commands,
            stage: Stage::new(),
        }
    }

    fn run(&mut self, params: Json) -> ScriptReport {
        let author = AuthorId::new("user:test").unwrap();
        let out = self
            .commands
            .execute(&mut self.stage, &author, RUN_SCRIPT, params)
            .unwrap();
        serde_json::from_value(out.output).unwrap()
    }

    fn event(&mut self, id: &Json, kind: &str, value: Json) {
        let window = self.windows.windows().remove(0).id;
        let event = json!({"id": id, "kind": kind, "value": value});
        let report = self.run(json!({"window": window, "event": event}));
        assert_eq!(report.error, None, "{kind}");
    }

    /// The control of `kind` in the window, wherever it is.
    fn control(&self, kind: &str) -> Json {
        fn find(node: &Json, kind: &str) -> Option<Json> {
            if node["type"] == kind {
                return Some(node.clone());
            }
            let children = node["children"].as_array()?;
            children.iter().find_map(|c| find(c, kind))
        }
        let window = self.windows.windows().remove(0);
        find(&window.tree, kind).unwrap_or_else(|| panic!("{kind}: {}", window.tree))
    }
}

/// As panels are written: all of it in a function's variables.
const PANEL: &str = r#"(function (thisObj) {
    function build(host) {
        var w = host instanceof Panel ? host : new Window("palette", "Test", undefined, {resizeable: true});
        var state = {clicks: 0, heard: 0, answer: "", kept: []};
        var count = (function () {
            var seen = {};
            return function (what) { seen[what] = (seen[what] || 0) + 1; return seen[what]; };
        })();
        var row = w.add("group");
        var go = row.add("button", undefined, "Go");
        var on = row.add("checkbox", undefined, "On");
        var field = w.add("edittext", undefined, "");
        var list = w.add("dropdownlist", undefined, ["a", "b", "c"]);
        var slide = w.add("slider", undefined, 0, 0, 100);
        var out = w.add("statictext", undefined, "-");
        var socket = new Socket();
        function waste() { for (var i = 0; i < 40; i++) { var t = {i: i, n: [i]}; } return t.n[0]; }
        function show() {
            out.text = [state.clicks, state.heard, state.answer, on.value, field.text,
                list.selection ? list.selection.text : "", Math.round(slide.value),
                state.kept.length, count("shown"), count("resized") - 1, waste()].join("|");
            count.last = {text: out.text};
        }
        go.onClick = function () {
            if (++state.clicks === 1 && !socket.open("127.0.0.1:9", "UTF-8")) throw Error(socket.error);
            socket.write("message " + state.clicks);
            state.answer = socket.read();
            state.kept.push({n: state.clicks, by: this});
            show();
        };
        go.addEventListener("click", function (e) { if (e.target === go) state.heard++; });
        on.onClick = field.onChange = list.onChange = slide.onChange = function () { waste(); show(); };
        w.onResizing = w.onResize = function () { count("resized"); this.layout.resize(); show(); };
        return w;
    }
    var w = build(thisObj);
    if (w instanceof Window) { w.center(); w.show(); } else w.layout.layout(true);
})(this);"#;

fn click_through(desk: &mut Desk) -> Vec<String> {
    let mut shown = Vec::new();
    for i in 0..100 {
        let mut act = |kind: &str, event: &str, value: Json| {
            let id = desk.control(kind)["id"].clone();
            desk.event(&id, event, value);
        };
        act("button", "onClick", Json::Null);
        if i % 10 != 9 {
            continue;
        }
        act("checkbox", "onClick", json!(i % 2 == 0));
        act("edittext", "onChanging", json!(format!("text {i}")));
        act("edittext", "onChange", json!(format!("text {i}")));
        act("dropdownlist", "onChange", json!(i % 3));
        act("slider", "onChange", json!(i));
        let window = desk.windows.windows().remove(0);
        desk.event(&window.tree["id"], "onResize", Json::Null);
        shown.push(
            desk.control("statictext")["text"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    shown
}

#[test]
fn a_panel_and_a_window_work_after_their_script_ended() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("Test.jsx");
    std::fs::write(&file, PANEL).unwrap();
    let mut all = Vec::new();
    for always in [false, true] {
        let mut desk = Desk::new(always);
        let program = Arc::new(PanelProgram::new(file.clone()));
        desk.windows.register_panel("test".into(), program);
        let opened = desk.run(json!({"source": "", "panel": "test", "interactive": true}));
        assert_eq!(opened.error, None);
        all.push(click_through(&mut desk));

        let mut desk = Desk::new(always);
        let opened = desk.run(json!({"source": PANEL, "interactive": true}));
        assert_eq!(opened.error, None);
        all.push(click_through(&mut desk));
    }
    COLLECT_ALWAYS.store(false, Ordering::Relaxed);
    assert_eq!(
        all[0][9],
        "100|100|message 100|false|text 99|a|99|100|150|159|39"
    );
    assert!(all.iter().all(|shown| *shown == all[0]));
}

/// Tasks, what another program asks of a session (`AEGP_ExecuteScript`, a
/// CEP page's `evalScript`), and scripts run one after the other in the main
/// engine: functions made in an earlier run are called.
#[test]
fn functions_of_an_earlier_run_are_called() {
    let define = r#"(function () {
        var ticks = 0, kept = [], socket = new Socket();
        socket.open("127.0.0.1:9");
        $.global.handlers = {
            tick: function () {
                kept.push({n: ++ticks, tell: function () { return this.n; }});
                socket.write("tick " + ticks);
                for (var i = 0; i < 50; i++) { var waste = {i: [i]}; }
            },
            told: function () { return ticks + "|" + kept[kept.length - 1].tell() + "|" + socket.read(); }
        };
    })();"#;
    let tell = "handlers.told()";
    for always in [false, true] {
        let mut desk = Desk::new(always);
        let session = |source: &str| json!({"source": source, "session": "main"});
        let task = "app.scheduleTask('handlers.tick()', 1, true);";
        let begun = desk.run(session(&format!("{define} {task}")));
        assert_eq!(begun.error, None);
        let later = Instant::now() + Duration::from_secs(1);
        for i in 0..100 {
            let (due, _) = desk.sessions.due_tasks(later + Duration::from_secs(i));
            assert_eq!(due.len(), 1);
            assert_eq!(desk.run(due[0].clone()).error, None);
        }
        assert_eq!(desk.run(session(tell)).result, "100|100|tick 100");

        // (A thread of its own: the engine stays with it.)
        std::thread::spawn(move || {
            let mut desk = Desk::new(always);
            assert_eq!(desk.run(json!({"source": define})).error, None);
            for _ in 0..100 {
                assert_eq!(desk.run(json!({"source": "handlers.tick()"})).error, None);
            }
            assert_eq!(desk.run(json!({"source": tell})).result, "100|100|tick 100");
        })
        .join()
        .unwrap();
    }
    COLLECT_ALWAYS.store(false, Ordering::Relaxed);
}
