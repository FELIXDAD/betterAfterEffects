//! BPS does not load the plug-ins of After Effects. A project that has effects of theirs comes out
//! of it as it went in: opened, changed elsewhere and saved, and packed.
#![cfg(any(target_os = "macos", windows))]

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use bae_model::{AuthorId, CommandRegistry, Project};
use serde_json::{Value as Json, json};

const EFFECT: &str = "/comps/main/layers/a/effects/glow";

fn bps(home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_bps"));
    c.env("BAE_HOME", home)
        .env("BAE_LOG", "warn")
        .env("BAE_LANG", "en");
    c
}

/// A layer with an effect that nobody here can draw, with all that such a one has: numbers,
/// keyframes, a choice, what only the plug-in can read, and something nobody has heard of.
fn project(to: &Path) {
    let mut project = Project::new();
    let commands = CommandRegistry::with_builtins();
    let me = AuthorId::new("user:test").unwrap();
    let mut run = |id: &str, params: Json| {
        let done = commands.execute(&mut project.stage, &me, id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}"));
    };
    for (path, kind) in [
        ("/comps", "Folder"),
        ("/comps/main", "Comp"),
        ("/comps/main/layers", "Folder"),
        ("/comps/main/layers/a", "Layer"),
        ("/comps/main/layers/a/effects", "Folder"),
        (EFFECT, "Effect"),
    ] {
        run("prim.create", json!({"path": path, "prim_type": kind}));
    }
    for (attr, value) in [
        (
            "match_name",
            json!({"type": "string", "value": "Vendor Glow 7"}),
        ),
        ("name", json!({"type": "string", "value": "辉光"})),
        (
            "plugin:id",
            json!({"type": "string", "value": "vendor.glow"}),
        ),
        (
            "plugin:version",
            json!({"type": "string", "value": "7.1.0"}),
        ),
        ("param:0001", json!({"type": "float", "value": 0.1})),
        ("param:0003", json!({"type": "enum", "value": "Screen"})),
        (
            "param:0004",
            json!({"type": "color", "value": [1.5, 0.25, 0.0, 1.0]}),
        ),
        (
            "aex:arbitrary:5",
            json!({"type": "bytes", "value": "AAECAwT/gA=="}),
        ),
        (
            "aex:nobody_knows",
            json!({"type": "string", "value": "  two spaces  "}),
        ),
    ] {
        run(
            "attr.set",
            json!({"path": EFFECT, "attr": attr, "value": value}),
        );
    }
    for (time, value) in [(0, 1.0), (705_600_000, 0.333_333_333_333)] {
        let key = json!({"value": {"type": "float", "value": value}});
        let at = json!({"path": EFFECT, "attr": "param:0002", "time": time, "keyframe": key});
        run("key.set", at);
    }
    project.save_as(to).unwrap();
}

/// The effect as `bps export-json` has it.
fn effect(home: &Path, project: &Path) -> String {
    let mut export = bps(home);
    export.arg("export-json").arg(project);
    let out = export.args(["--prim", EFFECT]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// Opens it as an agent does, gives the layer another name and leaves: it is saved then.
fn change(home: &Path, project: &Path) {
    let mut child = bps(home)
        .args(["mcp", "--name", "tester", "--permission", "any-layer"])
        .arg(project)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut to, from) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let mut from = BufReader::new(from).lines();
    let mut ask = |id: u32, method: &str, params: Json| -> Json {
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(to, "{message}").unwrap();
        serde_json::from_str(&from.next().unwrap().unwrap()).unwrap()
    };
    let client = json!({"protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "tester", "version": "1"}});
    ask(1, "initialize", client);
    let name = json!({"path": "/comps/main/layers/a", "attr": "name",
        "value": {"type": "string", "value": "renamed in BPS"}});
    let done = ask(
        2,
        "tools/call",
        json!({"name": "attr_set", "arguments": name}),
    );
    assert_eq!(done["result"]["isError"], false, "{done}");
    drop(to);
    assert!(child.wait().unwrap().success());
}

#[test]
fn effects_of_ae_plug_ins_come_out_as_they_went_in() {
    let dir = tempfile::tempdir().unwrap();
    let (home, file) = (dir.path().join("home"), dir.path().join("a.bps"));
    project(&file);
    let before = effect(&home, &file);
    for part in [
        "Vendor Glow 7",
        "辉光",
        "AAECAwT/gA==",
        "0.333333333333",
        "nobody_knows",
    ] {
        assert!(before.contains(part), "{part}: {before}");
    }
    change(&home, &file);
    // (It was saved: the name is there.)
    let after = Project::open(&file).unwrap().stage;
    let layer = after
        .prim(&"/comps/main/layers/a".parse().unwrap())
        .unwrap();
    let name = layer
        .value("name")
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    assert_eq!(name.as_deref(), Some("renamed in BPS"));
    assert_eq!(effect(&home, &file), before);

    let packed = dir.path().join("packed.baez");
    let mut pack = bps(&home);
    pack.arg("pack").arg(&file).arg("-o").arg(&packed);
    let out = pack.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(effect(&home, &packed), before);
}
