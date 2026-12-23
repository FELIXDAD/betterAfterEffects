//! Font packaging (`FontPolicy::Embed`): the used fonts' files go into
//! `fonts/` when their license allows, the rest is reported; an opened package
//! gives its fonts back, and packing it again keeps them. The fonts are
//! minimal generated sfnt files (an `OS/2` table with the license bits and a
//! `name` table with the PostScript name).

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use bae_model::{AuthorId, CommandRegistry, Project};
use bae_package::embed::Footage;
use bae_package::{
    Embedding, FontFile, FontFinder, FontPolicy, FontStatus, PackOptions, PackSource,
    PackageReader, PackageReport, WarningCode, WriteOptions, collect_files, open_project, pack,
    scan,
};
use serde_json::{Value as Json, json};

/// A minimal font: `OS/2` (fsType) and `name` (PostScript name) tables.
fn font(postscript: &str, fs_type: u16) -> Vec<u8> {
    let utf16: Vec<u8> = postscript
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    let mut name = Vec::new();
    for v in [0u16, 1, 18, 3, 1, 0x409, 6, utf16.len() as u16, 0] {
        name.extend(v.to_be_bytes());
    }
    name.extend(&utf16);
    let mut os2 = vec![0u8; 78];
    os2[8..10].copy_from_slice(&fs_type.to_be_bytes());
    let os2_at = 12 + 2 * 16u32;
    let name_at = os2_at + os2.len() as u32;
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend(2u16.to_be_bytes());
    out.extend([0u8; 6]);
    for (tag, at, len) in [
        (b"OS/2", os2_at, os2.len() as u32),
        (b"name", name_at, name.len() as u32),
    ] {
        out.extend(tag);
        out.extend(0u32.to_be_bytes());
        out.extend(at.to_be_bytes());
        out.extend(len.to_be_bytes());
    }
    out.extend(os2);
    out.extend(name);
    out
}

/// Finds the fonts it was given by PostScript name.
#[derive(Debug, Default)]
struct Finder(HashMap<String, PathBuf>);

impl FontFinder for Finder {
    fn find(&self, name: &str) -> Option<FontFile> {
        Some(FontFile {
            path: self.0.get(name)?.clone(),
            index: 0,
        })
    }
}

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    project: Project,
    finder: Finder,
}

/// A saved project with three text layers: `Brand-Bold` (editable license),
/// `Locked-Regular` (restricted) and `Gone-Regular` (not installed).
fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let fonts = root.join("user-fonts");
    fs::create_dir_all(&fonts).unwrap();
    let mut finder = Finder::default();
    for (ps, file, fs_type) in [
        ("Brand-Bold", "Brand.ttf", 0x0008),
        ("Locked-Regular", "Locked.otf", 0x0002),
    ] {
        let path = fonts.join(file);
        fs::write(&path, font(ps, fs_type)).unwrap();
        finder.0.insert(ps.to_owned(), path);
    }
    let mut registry = CommandRegistry::with_builtins();
    bae_package::register_commands(&mut registry);
    let mut project = Project::new();
    fs::create_dir_all(root.join("work")).unwrap();
    project.save_as(root.join("work/Film.bae")).unwrap();
    let author = AuthorId::new("user:test").unwrap();
    let run = |project: &mut Project, id: &str, params: Json| {
        registry
            .execute(&mut project.stage, &author, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
    };
    run(
        &mut project,
        "prim.create",
        json!({"path": "/comps", "prim_type": "Folder"}),
    );
    run(
        &mut project,
        "prim.create",
        json!({"path": "/comps/main", "prim_type": "Comp"}),
    );
    run(
        &mut project,
        "prim.create",
        json!({"path": "/comps/main/layers", "prim_type": "Folder"}),
    );
    for (i, ps) in ["Brand-Bold", "Locked-Regular", "Gone-Regular"]
        .iter()
        .enumerate()
    {
        let layer = format!("/comps/main/layers/t{i}");
        run(
            &mut project,
            "prim.create",
            json!({"path": layer, "prim_type": "Layer"}),
        );
        run(
            &mut project,
            "attr.set",
            json!({"path": layer, "attr": "kind", "value": {"type": "enum", "value": "text"}}),
        );
        run(
            &mut project,
            "attr.set",
            json!({"path": layer, "attr": "text:source", "value": {"type": "text_document", "value": {"text": "Hi", "font": ps, "font_size": 72.0}}}),
        );
    }
    project.save().unwrap();
    Fixture {
        _tmp: tmp,
        root,
        project,
        finder,
    }
}

fn embed() -> PackOptions {
    PackOptions {
        fonts: FontPolicy::Embed,
        ..PackOptions::default()
    }
}

fn status(report: &PackageReport, name: &str) -> FontStatus {
    report
        .fonts
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("{name} not in the report"))
        .status
}

fn codes(report: &PackageReport) -> Vec<WarningCode> {
    report.warnings.iter().map(|w| w.code).collect()
}

#[test]
fn packs_the_fonts_the_license_allows_and_reports_the_rest() {
    let fx = fixture();
    let source = PackSource::project(&fx.project).with_font_finder(&fx.finder);

    let scanned = scan(&source, &embed()).unwrap();
    assert_eq!(status(&scanned, "Brand-Bold"), FontStatus::Embedded);
    assert_eq!(
        status(&scanned, "Locked-Regular"),
        FontStatus::NotEmbeddable
    );
    assert_eq!(status(&scanned, "Gone-Regular"), FontStatus::Missing);
    let brand = scanned
        .fonts
        .iter()
        .find(|f| f.name == "Brand-Bold")
        .unwrap();
    assert_eq!(brand.embedding, Some(Embedding::Editable));
    assert_eq!(brand.packaged_as.as_deref(), Some("fonts/Brand.ttf"));
    assert_eq!(scanned.missing_fonts().count(), 1);
    let warnings = codes(&scanned);
    assert!(
        warnings.contains(&WarningCode::MissingFonts),
        "{warnings:?}"
    );
    assert!(
        warnings.contains(&WarningCode::FontsNotEmbedded),
        "{warnings:?}"
    );

    let out = fx.root.join("out/Film.baez");
    fs::create_dir_all(out.parent().unwrap()).unwrap();
    let report = pack(&source, &out, &embed(), WriteOptions::default()).unwrap();
    assert_eq!(status(&report, "Brand-Bold"), FontStatus::Embedded);
    let pkg = PackageReader::open(&out).unwrap();
    assert_eq!(
        pkg.read_entry("fonts/Brand.ttf").unwrap(),
        font("Brand-Bold", 0x0008)
    );
    assert!(!pkg.contains("fonts/Locked.otf"), "restricted font packed");

    // Opened, the package gives its fonts back to register.
    let opened = open_project(&out).unwrap();
    assert_eq!(opened.font_data(), [font("Brand-Bold", 0x0008)]);

    // Packed again where the font is not installed: the package's own copy
    // goes along.
    let nothing = Finder::default();
    let again = PackSource::project(&opened.project).with_font_finder(&nothing);
    let out2 = fx.root.join("out/Again.baez");
    let report = pack(&again, &out2, &embed(), WriteOptions::default()).unwrap();
    assert_eq!(status(&report, "Brand-Bold"), FontStatus::Embedded);
    assert!(
        PackageReader::open(&out2)
            .unwrap()
            .contains("fonts/Brand.ttf")
    );
}

#[test]
fn collected_folders_carry_their_fonts() {
    let fx = fixture();
    let source = PackSource::project(&fx.project).with_font_finder(&fx.finder);
    let film = fx.root.join("collected/Film.bae");
    collect_files(&source, &film, &embed()).unwrap();
    // In the project's file.
    let package = PackageReader::open(&film).unwrap();
    assert!(package.contains("fonts/Brand.ttf"));
    assert!(!package.contains("fonts/Locked.otf"));
    let opened = open_project(&film).unwrap();
    assert_eq!(opened.font_data(), [font("Brand-Bold", 0x0008)]);
}

#[test]
fn recording_fonts_packs_none_but_still_reports_missing_ones() {
    let fx = fixture();
    let source = PackSource::project(&fx.project).with_font_finder(&fx.finder);
    let report = scan(&source, &PackOptions::default()).unwrap();
    assert_eq!(status(&report, "Brand-Bold"), FontStatus::Recorded);
    assert_eq!(status(&report, "Gone-Regular"), FontStatus::Missing);
    assert!(report.fonts.iter().all(|f| f.packaged_as.is_none()));
    // Without a way to find font files nothing is known to be missing.
    let blind = scan(&PackSource::project(&fx.project), &embed()).unwrap();
    assert!(blind.fonts.iter().all(|f| f.status == FontStatus::Recorded));
}

/// A project saved as `.baez` takes the fonts along that may go; it says
/// which do not, and copies them once.
#[test]
fn a_saved_baez_holds_the_fonts_that_may_go() {
    let mut fx = fixture();
    let out = fx.root.join("work/Film.baez");
    let prepare = |project: &Project| {
        let footage = Footage::of(&PackSource::project(project));
        footage
            .prepare(&out, &Default::default(), Some(&fx.finder), None)
            .unwrap()
    };
    let files = prepare(&fx.project);
    assert_eq!(files.left_out.fonts, ["Locked-Regular"]);
    assert_eq!(files.left_out.missing_fonts, ["Gone-Regular"]);
    let saved = files
        .into_contents(fx.project.contents())
        .write(&out, bae_model::WriteJob::default())
        .unwrap();
    fx.project.saved(&saved);
    let names: Vec<String> = PackageReader::open(&out)
        .unwrap()
        .entries()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, ["fonts/Brand.ttf"]);
    assert_eq!(prepare(&fx.project).bytes(), 0);
}

/// A computer that has a font only from the package opened: its file goes
/// along again also where a text names an instance of a variable font, which
/// the file itself does not list.
#[test]
fn a_font_only_the_package_has_goes_along_again() {
    #[derive(Debug)]
    struct Elsewhere;
    impl FontFinder for Elsewhere {
        fn find(&self, _: &str) -> Option<FontFile> {
            None
        }
        fn face_in(&self, font: Vec<u8>, name: &str) -> Option<String> {
            assert!(!font.is_empty());
            (name == "Brand-Heavy").then(|| "Brand-Bold".into())
        }
    }
    let fx = fixture();
    let first = fx.root.join("Film.baez");
    let source = PackSource::project(&fx.project).with_font_finder(&fx.finder);
    pack(&source, &first, &embed(), WriteOptions::default()).unwrap();
    let mut project = open_project(&first).unwrap().project;
    let author = AuthorId::new("user:test").unwrap();
    CommandRegistry::with_builtins()
        .execute(
            &mut project.stage,
            &author,
            "attr.set",
            json!({"path": "/comps/main/layers/t0", "attr": "text:source", "value": {"type": "text_document", "value": {"text": "Hi", "font": "Brand-Heavy", "font_size": 72.0}}}),
        )
        .unwrap();
    let source = PackSource::project(&project).with_font_finder(&Elsewhere);
    let again = fx.root.join("Again.baez");
    let report = pack(&source, &again, &embed(), WriteOptions::default()).unwrap();
    assert_eq!(status(&report, "Brand-Heavy"), FontStatus::Embedded);
    assert_eq!(status(&report, "Gone-Regular"), FontStatus::Missing);
    let package = PackageReader::open(&again).unwrap();
    assert!(package.contains("fonts/Brand.ttf"));
}
