//! Saving a project that came from a `.baez`: since `Project::save` and
//! `save_as` keep the files the package embeds (#1063), the document no
//! longer copies them out and writes them in once more. What it writes is
//! the same, entry for entry and byte for byte, as what the copying wrote.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use bae_model::{AuthorId, BaezAsset, CommandRegistry, Project};

use super::{Document, native};

/// A package's embedded files (name → contents) and its project data (the
/// manifest, and each sublayer's state).
fn entries(package: &Path) -> BTreeMap<String, Vec<u8>> {
    let reader = bae_package::PackageReader::open(package).unwrap();
    let mut out: BTreeMap<String, Vec<u8>> = reader
        .entries()
        .map(|e| (e.name.clone(), reader.read_entry(&e.name).unwrap()))
        .collect();
    let project = Project::open(package).unwrap();
    out.insert(
        "project.json".into(),
        serde_json::to_vec(&project.manifest).unwrap(),
    );
    for id in project.stage.layer_stack() {
        let layer = project.stage.sublayer(id).unwrap();
        out.insert(
            format!("sublayers/{id}"),
            format!("{:?}", layer.version()).into_bytes(),
        );
    }
    out
}

/// A package embedding footage and a font, opened in a document.
fn opened(dir: &Path) -> (Document, std::path::PathBuf) {
    let media = dir.join("clip.mov");
    fs::write(&media, b"not really a movie").unwrap();
    let font = dir.join("Font.ttf");
    fs::write(&font, (0..=255u8).cycle().take(70_000).collect::<Vec<_>>()).unwrap();
    let package = dir.join("Handoff.baez");
    let mut project = Project::new();
    CommandRegistry::with_builtins()
        .execute(
            &mut project.stage,
            &AuthorId::system(),
            "prim.create",
            serde_json::json!({ "path": "/Comp1", "prim_type": "Comp" }),
        )
        .unwrap();
    project
        .write_baez(
            &package,
            &[
                BaezAsset {
                    name: "assets/footage/clip.mov".into(),
                    source: media,
                },
                BaezAsset {
                    name: "fonts/Font.ttf".into(),
                    source: font,
                },
            ],
        )
        .unwrap();
    let mut doc = Document::new(None);
    doc.open(&package).unwrap();
    (doc, package)
}

/// What the document wrote before: the embedded files copied out of the
/// package, then a package with the project data and exactly those.
fn as_before(doc: &mut Document, target: &Path, scratch: &Path) {
    let pkg = doc.assets.package().cloned().unwrap();
    let mut assets = Vec::new();
    for entry in pkg.entries() {
        let source = scratch.join(native(&entry.name));
        pkg.extract_entry(&entry.name, &source).unwrap();
        assets.push(BaezAsset {
            name: entry.name.clone(),
            source,
        });
    }
    doc.with_main(|p| p.write_baez(target, &assets)).unwrap();
}

#[test]
fn saving_a_package_writes_what_copying_its_files_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let (mut doc, package) = opened(dir.path());
    let embedded: BTreeMap<String, Vec<u8>> = entries(&package)
        .into_iter()
        .filter(|(name, _)| name.starts_with("assets/") || name.starts_with("fonts/"))
        .collect();
    assert_eq!(embedded.len(), 2);

    // Save in place and Save As another package.
    let before = dir.path().join("Before.baez");
    as_before(&mut doc, &before, &dir.path().join("scratch"));
    doc.save().unwrap();
    assert_eq!(entries(&package), entries(&before));
    let copy = dir.path().join("Copy.baez");
    doc.save_as(&copy).unwrap();
    assert_eq!(entries(&copy), entries(&before));
    for (name, bytes) in &embedded {
        assert_eq!(&entries(&copy)[name], bytes, "{name}");
    }

    // Save As a folder: the embedded files are extracted once, as they were.
    let folder = dir.path().join("Work.bae");
    doc.save_as(&folder).unwrap();
    for (name, bytes) in &embedded {
        assert_eq!(
            &fs::read(folder.join(native(name))).unwrap(),
            bytes,
            "{name}"
        );
    }
    let mut reopened = Document::new(None);
    reopened.open(&folder).unwrap();
    assert!(reopened.stage().prim(&"/Comp1".parse().unwrap()).is_some());
}

/// An untitled project from a template package still takes the template's
/// embedded files along (the model does not know that package).
#[test]
fn a_template_s_embedded_files_still_go_with_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let (_, package) = opened(dir.path());
    let mut doc = Document::new(None);
    doc.replace(Document::load_template(&package).unwrap());
    assert!(doc.location().is_none());
    let saved = dir.path().join("From Template.baez");
    doc.save_as(&saved).unwrap();
    let names: Vec<String> = entries(&saved).into_keys().collect();
    assert!(
        names.contains(&"assets/footage/clip.mov".to_owned()),
        "{names:?}"
    );
    assert!(names.contains(&"fonts/Font.ttf".to_owned()), "{names:?}");
    let folder = dir.path().join("From Template.bae");
    let mut doc = Document::new(None);
    doc.replace(Document::load_template(&package).unwrap());
    doc.save_as(&folder).unwrap();
    assert_eq!(
        fs::read(folder.join("assets").join("footage").join("clip.mov")).unwrap(),
        b"not really a movie"
    );
}
