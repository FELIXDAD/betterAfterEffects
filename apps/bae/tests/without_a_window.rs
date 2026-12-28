//! After Effects projects without a window: `bae export-json`, `bae render`, `bae pack`
//! and `bae mcp` open an `.aep` as it is, and scripts open and save projects.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use bae_model::{PrimPath, Project, Stage, Value};
use serde_json::{Value as Json, json};

/// How long one reply may take.
const LIMIT: Duration = Duration::from_secs(600);

fn bae() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_bae"));
    c.env("BAE_LOG", "warn").env("BAE_LANG", "en");
    c
}

/// The fixture `name` of bae-interop-ae in `dir`.
fn aep(dir: &Path, name: &str) -> PathBuf {
    let gz = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/bae-interop-ae/tests/aep")
        .join(format!("{name}.aep.gz"));
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(gz).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    let path = dir.join(format!("{name}.aep"));
    std::fs::write(&path, bytes).unwrap();
    path
}

/// What the project has of settings.aep's: `16 extendscript true 2.2`.
fn settings(stage: &Stage) -> String {
    let project = stage.prim(&PrimPath::new("/project").unwrap());
    let project = project.expect("the project's settings");
    let of = |attr: &str| match project.value(attr) {
        Some(Value::Float(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(v) => v.as_str().unwrap_or("?").to_owned(),
        None => "-".to_owned(),
    };
    let attrs = [
        "bit_depth",
        "expression_engine",
        "blend_colors_using_gamma_1",
        "ae:workingGamma",
    ];
    attrs.map(of).join(" ")
}

const OF_SETTINGS: &str = "16 extendscript true 2.2";

#[test]
fn commands_open_an_ae_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = aep(dir.path(), "settings");
    let out = bae().arg("export-json").arg(&project).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let json: Json = serde_json::from_slice(&out.stdout).unwrap();
    let prims = json["prims"].as_array().unwrap();
    // At the root, as opened, not in a folder of an import.
    let names: Vec<_> = prims.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"project"), "{names:?}");
    assert!(!names.contains(&"settings_aep"), "{names:?}");

    let packed = dir.path().join("packed.baez");
    let out = bae()
        .arg("pack")
        .arg(&project)
        .arg("-o")
        .arg(&packed)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let stage = Project::open(&packed).unwrap().stage;
    assert_eq!(settings(&stage), OF_SETTINGS);

    // Its compositions by name; the frame range stops it before the GPU.
    let project = aep(dir.path(), "t1");
    let render = |comp: &str| {
        let mut c = bae();
        c.arg("render").arg(&project);
        let out = c.args(["--comp", comp, "--frames", "wrong"]).output();
        String::from_utf8(out.unwrap().stderr).unwrap()
    };
    let there = render("Main Comp");
    assert!(there.contains("bad --frames"), "{there}");
    assert!(render("Nothing").contains("Main Comp"));
}

/// The footage beside a project is found however the project is named: by its whole path, or by
/// its name alone from the folder it is in.
#[test]
fn footage_beside_a_project_named_without_its_folder_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let project = aep(dir.path(), "t1");
    let export = |project: &Path| -> Json {
        let mut c = bae();
        c.current_dir(dir.path()).arg("export-json").arg(project);
        let out = c.output().unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let missing = export(&project);
    std::fs::write(dir.path().join("tile.png"), b"a picture").unwrap();
    let whole = export(&project);
    assert!(whole != missing, "the picture beside it is not found");
    for name in ["t1.aep", "./t1.aep"] {
        assert!(
            export(Path::new(name)) == whole,
            "another project from {name}"
        );
    }
}

/// A session with `bae mcp`.
struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
    errors: std::thread::JoinHandle<String>,
    id: i64,
}

impl Mcp {
    fn start(args: &[&std::ffi::OsStr]) -> Mcp {
        Mcp::start_as("tester", args)
    }

    fn start_as(name: &str, args: &[&std::ffi::OsStr]) -> Mcp {
        let mut child = bae()
            .args(["mcp", "--name", name, "--permission", "any-layer"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, lines) = mpsc::channel();
        let out = BufReader::new(child.stdout.take().unwrap());
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
        let mut stderr = child.stderr.take().unwrap();
        let errors = std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        let mut mcp = Mcp {
            stdin: child.stdin.take(),
            child,
            lines,
            errors,
            id: 0,
        };
        mcp.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "tester", "version": "1"}}),
        );
        mcp
    }

    fn request(&mut self, method: &str, params: Json) -> Json {
        self.id += 1;
        let message = json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        writeln!(self.stdin.as_mut().unwrap(), "{message}").unwrap();
        let line = self.lines.recv_timeout(LIMIT);
        let line = line.unwrap_or_else(|e| panic!("no reply to {message}: {e}"));
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, tool: &str, args: Json) -> Result<Json, String> {
        let reply = self.request("tools/call", json!({"name": tool, "arguments": args}));
        match reply["result"]["isError"] == false {
            true => Ok(reply["result"]["structuredContent"].clone()),
            false => Err(reply.to_string()),
        }
    }

    /// The report of a script that ends without an error.
    fn script(&mut self, source: &str) -> Json {
        let reply = self.call("script_run", json!({"source": source})).unwrap();
        let report = reply["output"].clone();
        assert!(report["error"].is_null(), "{source}: {report}");
        report
    }

    /// Ends the session; what it wrote to stderr.
    fn end(mut self) -> String {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
        self.errors.join().unwrap()
    }
}

/// The names of the comps in the project, as `bae export-json` has them.
fn comps(project: &Path) -> Vec<String> {
    let out = bae().arg("export-json").arg(project).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let json: Json = serde_json::from_slice(&out.stdout).unwrap();
    let prims = json["prims"].as_array().unwrap();
    // (Of the project nothing else: no second `/comps` under a name of its own.)
    let [folder] = &prims[..] else {
        panic!("{prims:?}")
    };
    assert_eq!(folder["name"], "comps");
    let comps = folder["children"].as_array().unwrap().iter();
    let mut names: Vec<String> = comps
        .map(|c| {
            c["attrs"]["name"]["value"]["value"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    names.sort();
    names
}

/// Two sessions with one project, as when two people have Claude Code work in it: both are
/// `claude-code` then. What each made is there whatever the other does, and also when they
/// are ended without a word right after the answer.
#[test]
fn two_sessions_in_one_project_lose_nothing() {
    let start = |name: &str, project: &Path| Mcp::start_as(name, &[project.as_os_str()]);
    let made = |who: &mut Mcp, comp: &str| {
        let made = who.call("comp_create", json!({"name": comp, "duration": "30f"}));
        assert_eq!(made.unwrap()["saved"], true, "{comp}");
    };
    for (one, other) in [("claude-code", "claude-code"), ("SH010", "SH020")] {
        for round in 0..10 {
            let dir = tempfile::tempdir().unwrap();
            let project = dir.path().join("Film.bae");
            let create = ["--create".as_ref(), project.as_os_str()];
            let mut first = Mcp::start_as("setup", &create);
            made(&mut first, "base");
            first.end();

            let (mut a, mut b) = (start(one, &project), start(other, &project));
            made(&mut a, "a1");
            made(&mut b, "b1");
            // It has not seen the other's yet, and goes on in its own.
            made(&mut a, "a2");
            if round % 2 == 0 {
                a.end();
                b.end();
            } else {
                for mut who in [a, b] {
                    who.child.kill().unwrap();
                    who.child.wait().unwrap();
                }
            }
            let what = format!("{one} and {other}, round {round}");
            assert_eq!(comps(&project), ["a1", "a2", "b1", "base"], "{what}");
            // One that opens it again goes on.
            let mut again = start(one, &project);
            made(&mut again, "later");
            again.end();
            let all = ["a1", "a2", "b1", "base", "later"];
            assert_eq!(comps(&project), all, "{what}, opened again");
        }
    }
}

/// Both start on a new project at the same moment, each to make it: one does.
#[test]
fn two_sessions_that_make_the_project_share_it() {
    for round in 0..10 {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join(["Film.bae", "Film.baez"][round % 2]);
        let sessions = ["a", "b"].map(|comp| {
            let project = project.clone();
            std::thread::spawn(move || {
                let args = ["--create".as_ref(), project.as_os_str()];
                let mut who = Mcp::start_as("claude-code", &args);
                let made = who.call("comp_create", json!({"name": comp, "duration": "30f"}));
                assert_eq!(made.unwrap()["saved"], true, "{comp}");
                who.end();
            })
        });
        for session in sessions {
            session.join().unwrap();
        }
        assert_eq!(comps(&project), ["a", "b"], "round {round}");
    }
    // One that cannot be made leaves nothing there.
    let dir = tempfile::tempdir().unwrap();
    let (project, from) = (dir.path().join("New.bae"), dir.path().join("None.aep"));
    let mut mcp = bae();
    mcp.arg("mcp").arg(&project).arg("--create").arg("--from");
    let out = mcp.arg(&from).stdin(Stdio::null()).output().unwrap();
    assert!(!out.status.success(), "{out:?}");
    assert!(!project.exists());
}

/// `path` as a script names it.
fn js(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    format!("new File({})", json!(text))
}

const LOST: &str = "changes that were not saved";

/// `bae mcp FILE.aep`: that project, with its settings. A script saves it as BAE's and
/// as After Effects', opens others in its place and goes on in them.
#[test]
fn scripts_open_and_save_projects() {
    let dir = tempfile::tempdir().unwrap();
    let (project, other) = (aep(dir.path(), "settings"), aep(dir.path(), "t1"));
    let saved = dir.path().join("saved.bae");
    let before = std::fs::read(&project).unwrap();
    let mut mcp = Mcp::start(&[project.as_os_str()]);
    let of_project = "var p = app.project; [p.file && p.file.name, p.bitsPerChannel, \
                      p.expressionEngine, p.linearBlending, p.workingGamma]";
    let read = mcp.script(of_project);
    assert_eq!(
        read["result"],
        json!(["settings.aep", 16, "extendscript", true, 2.2])
    );
    // Nothing is written by itself, and another project does not take unsaved work away.
    let report = mcp.script(&format!(
        "app.project.items.addComp('Added', 64, 64, 1, 1, 25); $.writeln('before');
         var kept = ''; try {{ app.open({}); }} catch (e) {{ kept = e.message; }}
         [kept, app.project.file.name]",
        js(&other)
    ));
    let kept = report["result"][0].as_str().unwrap();
    assert!(kept.contains("not saved"), "{kept}");
    assert_eq!(report["result"][1], "settings.aep");
    assert_eq!(std::fs::read(&project).unwrap(), before);
    // Saved, it goes on in the other one, and comes back.
    let report = mcp.script(&format!(
        "$.writeln('one'); app.project.save({}); var name = app.project.file.name;
         $.writeln('two'); var opened = app.open({}) === app.project, comps = 0;
         for (var i = 1; i <= app.project.numItems; i++)
           if (app.project.item(i) instanceof CompItem) comps++;
         var there = app.project.file.name; $.writeln('three');
         app.open({}); var added = 0;
         for (var i = 1; i <= app.project.numItems; i++)
           if (app.project.item(i).name === 'Added') added++;
         [name, opened, comps, there, added, app.project.workingGamma]",
        js(&saved),
        js(&other),
        js(&saved),
    ));
    assert_eq!(
        report["result"],
        json!(["saved.bae", true, 3, "t1.aep", 1, 2.2])
    );
    let log = report["log"].as_array().unwrap();
    let said = |text: &str| log.iter().position(|l| l == text);
    assert!(
        said("one") < said("two") && said("two") < said("three"),
        "{log:?}"
    );
    assert!(said("one").is_some());
    let stage = Project::open(&saved).unwrap().stage;
    assert_eq!(settings(&stage), OF_SETTINGS);
    // An After Effects project of its own.
    let again = dir.path().join("again.aep");
    let report = mcp.script(&format!(
        "app.project.save({}); app.project.file.name",
        js(&again)
    ));
    assert_eq!(report["result"], "again.aep");
    let report = mcp.script(&format!("app.open({}); {of_project}", js(&again)));
    assert_eq!(
        report["result"],
        json!(["again.aep", 16, "extendscript", true, 2.2])
    );
    // Not in a batch: that is one step in one project.
    let batch = json!({"commands": [
        {"command": "comp.create", "params": {"name": "Batch"}},
        {"command": "script.run", "params": {"source": format!("app.open({})", js(&other))}},
    ]});
    let refused = mcp.call("command_batch", batch).unwrap_err();
    assert!(refused.contains("batch"), "{refused}");
    let left = mcp.script("app.project.file.name");
    assert_eq!(left["result"], "again.aep");
    // A project closed without its changes is not asked about.
    let report = mcp.script(
        "app.project.items.addComp('Gone', 64, 64, 1, 1, 25);
         app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES); [app.project.numItems, app.project.file]",
    );
    assert_eq!(report["result"], json!([0, null]));
    let said = mcp.end();
    assert!(!said.contains(LOST), "{said}");
}

/// A number an effect does not take is brought to the nearest it does, and the reply
/// says so; the effect's definition knows its limits, the project does not.
#[test]
fn numbers_beyond_an_effects_limits_are_said() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("limits.bae");
    let mut mcp = Mcp::start(&[project.as_os_str(), "--create".as_ref()]);
    let made = mcp.script(
        "var c = app.project.items.addComp('C', 64, 64, 1, 1, 25);
         c.layers.addSolid([1, 0, 0], 'S', 64, 64, 1)
           .property('ADBE Effect Parade').addProperty('ADBE Gaussian Blur 2'); 1",
    );
    assert_eq!(made["result"], 1);
    let stage = Project::open(&project).unwrap().stage;
    let blur = stage.traverse().into_iter().find(|path| {
        let name = stage
            .prim(path)
            .and_then(|p| p.value("match_name").cloned());
        name.is_some_and(|name| name.as_str() == Some("ADBE Gaussian Blur 2"))
    });
    let blur = blur.unwrap().to_string();
    let set = |value: f64| json!({"path": blur, "attr": "param:0001", "value": {"type": "float", "value": value}});
    let reply = mcp.call("attr_set", set(-5.0)).unwrap();
    let said = reply["adjusted"].to_string();
    assert!(
        said.contains("-5 is below the limit of 0: 0 was used"),
        "{reply}"
    );
    assert!(said.contains(&blur), "{reply}");
    let reply = mcp.call("attr_set", set(12.5)).unwrap();
    assert!(reply["adjusted"].is_null(), "{reply}");
    // In a batch, and at a time.
    let key = json!({"path": blur, "attr": "param:0001", "time": 0,
                     "keyframe": {"value": {"type": "float", "value": -7.0}}});
    let batch = json!({"commands": [{"command": "attr_set", "params": set(3.0)},
                                    {"command": "key_set", "params": key}]});
    let reply = mcp.call("command_batch", batch).unwrap();
    assert_eq!(
        reply["adjusted"].as_array().map(Vec::len),
        Some(1),
        "{reply}"
    );
    let kept = mcp.script(
        "app.project.item(1).layer(1).property('ADBE Effect Parade').property(1)
           .property(1).keyValue(1)",
    );
    assert_eq!(kept["result"].as_f64(), Some(0.0), "{kept}");
    mcp.end();
}

/// `--create --from` makes BAE's project of an After Effects one; `--no-autosave` leaves
/// saving to scripts, and what they did not save is said at the end.
#[test]
fn unsaved_work_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let from = aep(dir.path(), "settings");
    let made = dir.path().join("made.bae");
    let args = |more: &[&str]| {
        let mut args = vec![made.clone().into_os_string()];
        args.extend(more.iter().map(Into::into));
        args
    };
    let start = |args: Vec<std::ffi::OsString>| {
        Mcp::start(&args.iter().map(|a| a.as_os_str()).collect::<Vec<_>>())
    };
    let of_ae = from.to_string_lossy().into_owned();
    let mut mcp = start(args(&["--create", "--from", &of_ae]));
    mcp.call("comp_create", json!({"name": "Kept"})).unwrap();
    let said = mcp.end();
    assert!(!said.contains(LOST), "{said}");
    let names = |path: &Path| {
        let stage = Project::open(path).unwrap().stage;
        assert_eq!(settings(&stage), OF_SETTINGS);
        let comps = bae_motion::query::comps(&stage);
        let names = comps
            .iter()
            .map(|c| bae_motion::query::display_name_of(&stage, c));
        names.collect::<Vec<_>>()
    };
    assert!(names(&made).contains(&"Kept".to_owned()));

    let mut mcp = start(args(&["--no-autosave"]));
    mcp.call("comp_create", json!({"name": "Saved"})).unwrap();
    let dirty = |mcp: &mut Mcp| mcp.script("app.project.dirty")["result"].clone();
    assert_eq!(dirty(&mut mcp), true);
    mcp.script("if (app.project.dirty) app.project.save();");
    assert_eq!(dirty(&mut mcp), false);
    mcp.call("comp_create", json!({"name": "Lost"})).unwrap();
    let said = mcp.end();
    assert!(said.contains(LOST), "{said}");
    let names = names(&made);
    assert!(names.contains(&"Saved".to_owned()) && !names.contains(&"Lost".to_owned()));

    // It is there already.
    let out = bae()
        .arg("mcp")
        .args(args(&["--create", "--from", &of_ae]))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("is there already"));
}

/// An agent names a file, and nothing else: it is footage of the size, length and
/// rate the file has, as a script's `importFile` makes it. Without that it was one
/// pixel wide.
#[test]
fn a_file_that_is_only_named_is_looked_into() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Film.bae");
    let movie = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/bae-media/tests/fixtures/h264-192x128.mp4");
    let mut mcp = Mcp::start(&["--create".as_ref(), project.as_os_str()]);
    let size = |mcp: &mut Mcp, item: &Json| {
        let item = mcp.call("prim_get", json!({"path": item})).unwrap();
        let attrs = &item["attributes"];
        [
            "width",
            "height",
            "frame_rate",
            "duration",
            "has_audio",
            "alpha_mode",
        ]
        .map(|attr| attrs[attr]["value"].clone())
    };
    let script = format!(
        "app.project.importFile(new ImportOptions({})).primPath",
        js(&movie)
    );
    let by_script = mcp.script(&script)["result"].clone();
    let by_script = size(&mut mcp, &by_script);
    assert_eq!(by_script[0]["value"], 192, "{by_script:?}");

    let file = json!({"path": movie});
    let one = mcp.call("item_import", json!({"files": [file]})).unwrap();
    assert_eq!(size(&mut mcp, &one["output"]["items"][0]), by_script);

    // In a batch, with a comp made for it.
    let import = json!({"files": [file], "create_comp": true});
    let batch = json!({"commands": [{"command": "item.import", "params": import}]});
    let made = mcp.call("command_batch", batch).unwrap();
    assert_eq!(size(&mut mcp, &made["output"]["items"][0]), by_script);

    // One that is not there, or is no footage, is an error, and nothing is imported.
    let count = |mcp: &mut Mcp| mcp.script("app.project.numItems")["result"].clone();
    let before = count(&mut mcp);
    let text = dir.path().join("notes.mp4");
    std::fs::write(&text, "not a movie").unwrap();
    for path in [dir.path().join("none.mp4"), text] {
        let files = json!([file, {"path": path}]);
        let error = mcp
            .call("item_import", json!({"files": files}))
            .unwrap_err();
        assert!(error.contains("cannot import"), "{error}");
    }
    assert_eq!(count(&mut mcp), before);
    mcp.end();
}
