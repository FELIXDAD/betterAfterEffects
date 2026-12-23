//! Footage copied into a folder next to the project (`copy_into`).

use std::fs;
use std::path::{Path, PathBuf};

use bae_model::{AssetFile, AuthorId, CommandRegistry, PrimPath, Stage};
use bae_package::{AssetLocator, PackageError, Relink, copy_into};
use serde_json::json;

fn write(path: &Path, bytes: &[u8]) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    path.to_owned()
}

fn asset(stage: &mut Stage, path: &str, kind: &str, file: &Path) -> PrimPath {
    let registry = CommandRegistry::with_builtins();
    let mut run = |id: &str, params| {
        let who = AuthorId::system();
        registry.execute(stage, &who, id, params).unwrap();
    };
    run("prim.create", json!({"path": path, "prim_type": "Asset"}));
    run(
        "attr.set",
        json!({"path": path, "attr": "kind", "value": {"type": "enum", "value": kind}}),
    );
    let file = AssetFile::from_path(file, None, false).unwrap();
    run("asset.set_file", json!({"path": path, "file": file}));
    PrimPath::new(path).unwrap()
}

/// The names in `dir`, folders with what they have.
fn all(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match path.is_dir() {
                true => walk(root, &path, out),
                false => {
                    let name = path.strip_prefix(root).unwrap().to_string_lossy();
                    out.push(name.replace('\\', "/"));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn footage_is_copied_beside_what_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (mine, folder) = (root.join("mine"), root.join("job/Footage"));
    let mut stage = Stage::new();
    let still = write(&mine.join("title.png"), b"mine");
    let same = write(&mine.join("logo.png"), b"logo");
    for i in 1..=3 {
        write(&mine.join(format!("shot/s_{i:03}.png")), &[i; 9]);
    }
    write(&mine.join("shot/other.txt"), b"no frame");
    write(&mine.join("model/maps/wood.png"), b"wood");
    let model = br#"{"images":[{"uri":"maps/wood.png"}]}"#;
    let model = write(&mine.join("model/chair.gltf"), model);
    let items = [
        asset(&mut stage, "/still", "footage", &still),
        asset(&mut stage, "/still2", "footage", &still),
        asset(&mut stage, "/same", "footage", &same),
        asset(
            &mut stage,
            "/shot",
            "sequence",
            &mine.join("shot/s_001.png"),
        ),
        asset(&mut stage, "/model", "model", &model),
    ];
    // Somebody's, of the same name; and the same file, copied before.
    write(&folder.join("title.png"), b"somebody's");
    let copied = write(&folder.join("logo.png"), b"logo");
    let time = fs::metadata(&same).unwrap().modified().unwrap();
    let logo = fs::File::options().write(true).open(&copied).unwrap();
    logo.set_modified(time).unwrap();
    drop(logo);

    let locator = AssetLocator::new(None, Vec::new());
    let last = std::cell::Cell::new((0, 0));
    let progress = |done, total| last.set((done, total));
    let before = all(&folder);
    let stopped = |after: u64| {
        let seen = std::cell::Cell::new(0);
        let stop = || {
            seen.set(seen.get() + 1);
            seen.get() > after
        };
        copy_into(&stage, &locator, &items, &folder, &|_, _| (), &stop)
    };
    // Stopped anywhere, nothing stays.
    for after in [0, 3, 8] {
        assert!(matches!(stopped(after), Err(PackageError::Cancelled)));
        assert_eq!(all(&folder), before);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2, "no empty folder");
    }
    let relinks: Vec<Relink> =
        copy_into(&stage, &locator, &items, &folder, &progress, &|| false).unwrap();
    assert_eq!(
        all(&folder),
        [
            "chair/chair.gltf",
            "chair/maps/wood.png",
            "logo.png",
            "s/s_001.png",
            "s/s_002.png",
            "s/s_003.png",
            "title.png",
            "title_2.png",
        ]
    );
    let to = |i: usize| relinks[i].file.original.rsplit("Footage/").next().unwrap();
    let to: Vec<&str> = (0..items.len()).map(to).collect();
    assert_eq!(
        to,
        [
            "title_2.png",
            "title_2.png",
            "logo.png",
            "s/s_001.png",
            "chair/chair.gltf"
        ]
    );
    assert_eq!(fs::read(folder.join("title.png")).unwrap(), b"somebody's");
    assert_eq!(fs::read(folder.join("title_2.png")).unwrap(), b"mine");
    let (done, total) = last.get();
    assert!(done == total && total > 27, "{done} of {total}");
    assert!(still.is_file(), "a copy, not a move");
    let time = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
    assert_eq!(time(&folder.join("title_2.png")), time(&still));
}
