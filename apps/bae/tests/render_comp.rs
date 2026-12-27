//! Exercise composition selection through the executable, even without a GPU.

use std::path::Path;
use std::process::Command;

use bae_model::{AuthorId, CommandRegistry, Project};
use serde_json::json;

fn save_project(path: &Path, names: &[&str]) -> Vec<String> {
    let mut project = Project::new();
    let mut commands = CommandRegistry::with_builtins();
    commands.register(bae_motion::comp::CreateComp).unwrap();
    let author = AuthorId::new("user:render-test").unwrap();
    let paths = names
        .iter()
        .map(|name| {
            let result = commands
                .execute(
                    &mut project.stage,
                    &author,
                    "comp.create",
                    json!({"name": name}),
                )
                .unwrap();
            result.output["path"].as_str().unwrap().to_owned()
        })
        .collect();
    project.save_as(path).unwrap();
    paths
}

fn render_error(path: &Path, comp: &str) -> String {
    render_error_in("en", path, comp)
}

/// The error of `bae render` with the UI language `lang` (`BAE_LANG`).
fn render_error_in(lang: &str, path: &Path, comp: &str) -> String {
    // Invalid frame range stops a resolved request before GPU initialization.
    let out = Command::new(env!("CARGO_BIN_EXE_bae"))
        .env("BAE_LOG", "warn")
        .env("BAE_LANG", lang)
        .arg("render")
        .arg(path)
        .args(["--comp", comp, "--frames", "invalid"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    String::from_utf8(out.stderr).unwrap()
}

#[test]
fn accepts_display_names_and_internal_selectors() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project.bae");
    let names = ["Opening Shot", "片头✨", "主 合成"];
    let paths = save_project(&project, &names);
    for name in names.into_iter().chain(
        paths
            .iter()
            .flat_map(|path| [path.as_str(), path.strip_prefix("/comps/").unwrap()]),
    ) {
        let error = render_error(&project, name);
        assert!(error.contains("bad --frames"), "{name:?}: {error}");
    }
}

#[test]
fn ambiguous_name_lists_each_matching_path() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project.bae");
    let paths = save_project(&project, &["Intro", "Intro", "Credits"]);

    let error = render_error(&project, "Intro");
    assert!(error.contains("ambiguous"), "{error}");
    for path in &paths[..2] {
        assert!(error.contains(path), "{error}");
        let by_path = render_error(&project, path);
        assert!(by_path.contains("bad --frames"), "{by_path}");
    }
    assert!(!error.contains(&paths[2]), "{error}");
}

#[test]
fn missing_name_lists_project_compositions() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project.bae");
    let names = ["主 合成", "End Credits"];
    let paths = save_project(&project, &names);

    let error = render_error(&project, "Missing Comp");
    assert!(error.contains("\"Missing Comp\" not found"), "{error}");
    for (name, path) in names.into_iter().zip(paths) {
        assert!(error.contains(&format!("{name:?} ({path})")), "{error}");
    }
}

/// #302: the composition errors follow the UI language like `bae render`'s
/// others ("… does not exist."), with AE's term 合成.
#[test]
fn composition_errors_follow_the_ui_language() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project.bae");
    let paths = save_project(&project, &["v", "重复", "重复"]);
    let listed = |item: &dyn Fn(&str, &str) -> String, separator: &str| {
        ["v", "重复", "重复"]
            .iter()
            .zip(&paths)
            .map(|(name, path)| item(name, path))
            .collect::<Vec<_>>()
            .join(separator)
    };

    let missing = render_error_in("zh", &project, "没有 这个");
    let comps = listed(&|name, path| format!("“{name}”（{path}）"), "、");
    assert!(
        missing.contains(&format!("找不到合成“没有 这个”。项目中的合成：{comps}")),
        "{missing}"
    );
    let missing = render_error_in("en", &project, "没有 这个");
    let comps = listed(&|name, path| format!("\"{name}\" ({path})"), ", ");
    assert!(
        missing.contains(&format!(
            "composition \"没有 这个\" not found; available compositions: {comps}"
        )),
        "{missing}"
    );

    let ambiguous = render_error_in("zh", &project, "重复");
    let both = format!("{}、{}", paths[1], paths[2]);
    assert!(
        ambiguous.contains(&format!("有多个合成叫“重复”，请用完整路径：{both}")),
        "{ambiguous}"
    );
    let ambiguous = render_error_in("en", &project, "重复");
    let both = format!("{}, {}", paths[1], paths[2]);
    assert!(
        ambiguous.contains(&format!(
            "composition name \"重复\" is ambiguous; use a full prim path: {both}"
        )),
        "{ambiguous}"
    );

    let empty = dir.path().join("empty.bae");
    save_project(&empty, &[]);
    let none = render_error_in("zh", &empty, "没有 这个");
    assert!(
        none.contains("找不到合成“没有 这个”。项目中没有合成。"),
        "{none}"
    );
    let none = render_error_in("en", &empty, "没有 这个");
    assert!(
        none.contains("composition \"没有 这个\" not found; the project has no compositions"),
        "{none}"
    );
}

/// Text in a font this computer does not have is drawn in another: the render says so,
/// in words and in the report, and is a render like any other.
#[test]
fn a_font_that_is_not_there_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.bae");
    let mut project = Project::new();
    let mut commands = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut commands);
    let author = AuthorId::new("user:render-test").unwrap();
    let mut run = |id: &str, params: serde_json::Value| {
        let out = commands.execute(&mut project.stage, &author, id, params);
        out.unwrap().output["path"].clone()
    };
    let comp = run(
        "comp.create",
        json!({"name": "Title", "width": 64, "height": 36}),
    );
    let layer = run(
        "text.create",
        json!({"comp": comp, "text": "a", "font": "NobodyHasThis-Bold", "position": [9, 30]}),
    );
    project.save_as(&path).unwrap();
    let render = |more: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_bae"))
            .env("BAE_LOG", "warn")
            .env("BAE_LANG", "en")
            .arg("render")
            .arg(&path)
            .args(["--comp", "Title", "-o"])
            .arg(dir.path().join("title.png"))
            .args(more)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        out
    };
    let said = String::from_utf8(render(&[]).stderr).unwrap();
    assert!(said.contains("NobodyHasThis-Bold"), "{said}");
    let report: serde_json::Value = serde_json::from_slice(&render(&["--json"]).stdout).unwrap();
    assert_eq!(
        report["missing_fonts"],
        json!([{"font": "NobodyHasThis-Bold", "layers": [layer]}])
    );
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}
