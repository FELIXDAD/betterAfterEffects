//! Opening a project reuses each sublayer's mirror from the machine-local
//! cache folder when the sublayer has not changed (`set_mirror_cache`).

use bae_model::{AuthorId, CommandRegistry, PrimPath, Project, Value, set_mirror_cache};
use serde_json::json;

fn wait_for(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    for _ in 0..200 {
        let files: Vec<_> = std::fs::read_dir(dir)
            .map(|d| d.filter_map(|e| Some(e.ok()?.path())).collect())
            .unwrap_or_default();
        if files
            .iter()
            .any(|f| f.extension().is_some_and(|e| e == "json"))
        {
            return files;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no mirror written in {}", dir.display());
}

#[test]
fn reopening_reuses_the_mirror_until_the_project_changes() {
    let work = tempfile::tempdir().unwrap();
    let cache = work.path().join("mirrors");
    set_mirror_cache(Some(cache.clone()));
    let reg = CommandRegistry::with_builtins();
    let author = AuthorId::new("user:a").unwrap();
    let path = work.path().join("p.bae");
    let mut project = Project::new();
    for (prim, prim_type) in [("/comp", "Comp"), ("/comp/a", "Layer")] {
        reg.execute(
            &mut project.stage,
            &author,
            "prim.create",
            json!({"path": prim, "prim_type": prim_type}),
        )
        .unwrap();
    }
    project.save_as(&path).unwrap();
    let a = PrimPath::new("/comp/a").unwrap();

    // First open: read from Loro, mirror written behind.
    let first = Project::open(&path).unwrap();
    let files = wait_for(&cache);
    assert_eq!(files.len(), 1, "{files:?}");
    // Second open: from the mirror, the same project.
    let second = Project::open(&path).unwrap();
    assert!(second.stage.prim(&a).is_some());
    assert_eq!(
        format!("{:?}", second.stage.sublayers().next().unwrap().to_trees()),
        format!("{:?}", first.stage.sublayers().next().unwrap().to_trees())
    );

    // Changed and saved: the old mirror is not used.
    let mut edited = second;
    reg.execute(
        &mut edited.stage,
        &author,
        "attr.set",
        json!({"path": "/comp/a", "attr": "opacity", "value": {"type": "float", "value": 25.0}}),
    )
    .unwrap();
    edited.save().unwrap();
    let third = Project::open(&path).unwrap();
    assert_eq!(
        third.stage.prim(&a).unwrap().value("opacity"),
        Some(&Value::Float(25.0))
    );

    // A damaged mirror is ignored.
    std::fs::write(&files[0], b"{").unwrap();
    let fourth = Project::open(&path).unwrap();
    assert_eq!(
        fourth.stage.prim(&a).unwrap().value("opacity"),
        Some(&Value::Float(25.0))
    );
    set_mirror_cache(None);
}
