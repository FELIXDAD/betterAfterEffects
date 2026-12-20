//! Video trimming: the used ranges (in/out points, stretch, Time Remap, nested
//! comps, several layers on one item), image sequences packed with only their
//! used frames, movies cut by a trimmer and relinked with `trim_start`, and the
//! originals left alone. Movies are stand-in bytes here: a fake trimmer records
//! the requests and writes a smaller file; the real trimmers are tested in
//! `bae-media` and end to end in the app.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use bae_model::{AssetFile, AuthorId, CommandRegistry, PrimPath, Project, Time};
use bae_package::{
    ClipTrimRequest, ClipTrimmer, PackOptions, PackSource, PackageReader, TrimOptions, TrimmedClip,
    WarningCode, WriteOptions, collect_files, open_project, pack, scan,
};
use serde_json::{Value as Json, json};

const SEC: i64 = Time::FLICKS_PER_SECOND;

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn t(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

/// Writes `1/4` of the source per requested second; widens the start to whole
/// seconds like a GOP-aligned copy.
#[derive(Debug, Default)]
struct FakeTrimmer {
    requests: Mutex<Vec<(PathBuf, Time, Time)>>,
}

impl ClipTrimmer for FakeTrimmer {
    fn trim(&self, r: &ClipTrimRequest<'_>) -> Result<Option<TrimmedClip>, String> {
        if r.source.extension().is_some_and(|e| e == "wav") {
            return Ok(None);
        }
        let source = r.source.canonicalize().map_err(|e| e.to_string())?;
        self.requests.lock().unwrap().push((source, r.start, r.end));
        let start = Time(r.start.0 / SEC * SEC);
        fs::write(r.output, b"clip").map_err(|e| e.to_string())?;
        Ok(Some(TrimmedClip {
            output: r.output.to_owned(),
            start,
            end: r.end,
            passthrough: true,
        }))
    }
}

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    project: Project,
    registry: CommandRegistry,
}

impl Fx {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let mut registry = CommandRegistry::with_builtins();
        bae_package::register_commands(&mut registry);
        let mut project = Project::new();
        project.save_as(root.join("work/Film.bae")).unwrap();
        let mut fx = Fx {
            _tmp: tmp,
            root,
            project,
            registry,
        };
        fx.create("/assets", "Folder");
        fx.create("/comps", "Folder");
        fx
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        let who = AuthorId::new("user:test").unwrap();
        self.registry
            .execute(&mut self.project.stage, &who, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .output
    }

    fn create(&mut self, path: &str, ty: &str) {
        self.run("prim.create", json!({"path": path, "prim_type": ty}));
    }

    fn set(&mut self, path: &str, attr: &str, value: Json) {
        self.run(
            "attr.set",
            json!({"path": path, "attr": attr, "value": value}),
        );
    }

    fn set_time(&mut self, path: &str, attr: &str, time: Time) {
        self.set(path, attr, json!({"type": "time", "value": time.0}));
    }

    fn file(&self, name: &str, len: usize) -> PathBuf {
        let path = self.root.join("media").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![7u8; len]).unwrap();
        path
    }

    fn asset(&mut self, path: &str, kind: &str, file: &Path) {
        self.create(path, "Asset");
        self.set(path, "kind", json!({"type": "enum", "value": kind}));
        let base = self.project.base_dir().map(Path::to_owned);
        let file = AssetFile::from_path(file, base.as_deref(), false).unwrap();
        self.run("asset.set_file", json!({"path": path, "file": file}));
    }

    fn comp(&mut self, path: &str, duration: Time, fps: u32) {
        self.create(path, "Comp");
        self.create(&format!("{path}/layers"), "Folder");
        self.set_time(path, "duration", duration);
        self.set(
            path,
            "frame_rate",
            json!({"type": "frame_rate", "value": {"num": fps, "den": 1}}),
        );
    }

    fn layer(&mut self, path: &str, source: &str, in_out: (Time, Time)) {
        self.create(path, "Layer");
        self.set(path, "kind", json!({"type": "enum", "value": "footage"}));
        self.set(path, "source", json!({"type": "prim_ref", "value": source}));
        self.set_time(path, "in_point", in_out.0);
        self.set_time(path, "out_point", in_out.1);
    }

    fn remap(&mut self, layer: &str, keys: &[(Time, Time)]) {
        self.set(
            layer,
            "time_remap_enabled",
            json!({"type": "bool", "value": true}),
        );
        for (at, value) in keys {
            self.run(
                "key.set",
                json!({"path": layer, "attr": "time_remap", "time": at.0,
                       "keyframe": {"value": {"type": "time", "value": value.0}}}),
            );
        }
    }

    fn options(handle_frames: u32) -> PackOptions {
        PackOptions {
            trim: Some(TrimOptions {
                handle_frames,
                ..Default::default()
            }),
            ..Default::default()
        }
    }
}

fn snapshot(paths: &[&Path]) -> Vec<(Vec<u8>, SystemTime)> {
    paths
        .iter()
        .map(|p| {
            (
                fs::read(p).unwrap(),
                fs::metadata(p).unwrap().modified().unwrap(),
            )
        })
        .collect()
}

fn trim_start(project: &Project, asset: &str) -> Option<Time> {
    AssetFile::from_prim(&project.stage.prim(&p(asset)).unwrap()).and_then(|f| f.trim_start)
}

/// One comp frame at 30 fps.
fn f30(n: i64) -> Time {
    Time(SEC / 30 * n)
}

#[test]
fn movies_are_cut_to_the_hull_of_their_uses() {
    let mut fx = Fx::new();
    let movie = fx.file("plate.mov", 100_000);
    let other = fx.file("other.mov", 50_000);
    fx.asset("/assets/plate", "footage", &movie);
    fx.asset("/assets/other", "footage", &other);
    fx.comp("/comps/main", t(10.0), 30);
    // Plate shown 2 s – 4 s, starting at comp time 0: source 2 s – 4 s.
    fx.layer("/comps/main/layers/a", "/assets/plate", (t(2.0), t(4.0)));
    // Again, starting at comp 5 s, shown 6 s – 7 s: source 1 s – 2 s.
    fx.layer("/comps/main/layers/b", "/assets/plate", (t(6.0), t(7.0)));
    fx.set_time("/comps/main/layers/b", "start_time", t(5.0));
    // Stretched to 200 %, shown 0 – 4 s: source 0 – 2 s of the other movie.
    fx.layer("/comps/main/layers/c", "/assets/other", (t(0.0), t(4.0)));
    fx.set(
        "/comps/main/layers/c",
        "stretch",
        json!({"type": "float", "value": 200.0}),
    );
    fx.project.save().unwrap();
    let before = snapshot(&[&movie, &other]);

    let trimmer = FakeTrimmer::default();
    let source = PackSource::project(&fx.project).with_trimmer(&trimmer);
    let out = fx.root.join("Film.baez");
    let report = pack(&source, &out, &Fx::options(0), WriteOptions::default()).unwrap();

    let requests = trimmer.requests.lock().unwrap().clone();
    let plate = requests.iter().find(|r| r.0 == movie).unwrap();
    // Hull of 1 s – 4 s, two comp frames either side.
    assert_eq!((plate.1, plate.2), (t(1.0) - f30(2), t(4.0) + f30(2)));
    let other_req = requests.iter().find(|r| r.0 == other).unwrap();
    assert_eq!(other_req.1, Time::ZERO);
    // Two comp frames at 200 % are one source frame.
    assert_eq!(other_req.2, t(2.0) + f30(1));

    let a = report.asset(&p("/assets/plate")).unwrap();
    let trim = a.trim.unwrap();
    assert_eq!(trim.start, Time::ZERO, "widened to the whole second");
    assert_eq!(trim.passthrough, Some(true));
    assert_eq!(trim.source_bytes, 100_000);
    assert_eq!(a.bytes, 4);
    assert_eq!(report.stats.trimmed, 2);
    assert_eq!(report.stats.untrimmed_bytes, 150_000);
    assert_eq!(report.stats.asset_bytes, 8);

    // The package: clip in place of the movie, its fingerprint and start.
    let pkg = PackageReader::open(&out).unwrap();
    assert_eq!(pkg.entry("assets/plate.mov").unwrap().size, 4);
    let opened = open_project(&out).unwrap();
    assert_eq!(
        trim_start(&opened.project, "/assets/plate"),
        Some(Time::ZERO)
    );
    let file =
        AssetFile::from_prim(&opened.project.stage.prim(&p("/assets/plate")).unwrap()).unwrap();
    assert_eq!(file.size, 4);
    assert_eq!(file.file_time(t(3.0)), t(3.0));
    assert!(opened.missing().is_empty());
    let manifest = bae_package::read_manifest(&out).unwrap();
    assert_eq!(manifest.extra["package"]["trimmed"], json!(true));

    // Originals: same bytes and times; the open project still points at them.
    assert_eq!(snapshot(&[&movie, &other]), before);
    assert_eq!(trim_start(&fx.project, "/assets/plate"), None);

    // Handles (frames of the item's rate, 30 fps by default) widen the range.
    let trimmer = FakeTrimmer::default();
    let source = PackSource::project(&fx.project).with_trimmer(&trimmer);
    scan(&source, &Fx::options(15)).unwrap();
    assert!(
        trimmer.requests.lock().unwrap().is_empty(),
        "a scan cuts nothing"
    );
    collect_files(&source, &fx.root.join("Collected.bae"), &Fx::options(15)).unwrap();
    let requests = trimmer.requests.lock().unwrap().clone();
    let plate = requests.iter().find(|r| r.0 == movie).unwrap();
    assert_eq!(plate.1, t(0.5) - f30(2));
    assert_eq!(plate.2, t(4.5) + f30(2));
    assert_eq!(
        fs::read(fx.root.join("Collected.bae/assets/plate.mov")).unwrap(),
        b"clip"
    );
    let collected = open_project(fx.root.join("Collected.bae")).unwrap();
    assert!(collected.missing().is_empty());
    assert_eq!(snapshot(&[&movie, &other]), before);
}

#[test]
fn time_remap_and_nested_comps_widen_the_range() {
    let mut fx = Fx::new();
    let movie = fx.file("plate.mov", 100_000);
    fx.asset("/assets/plate", "footage", &movie);
    // Inner comp: 2 s long, the plate on a layer that runs 0 – 20 s.
    fx.comp("/comps/inner", t(2.0), 30);
    fx.layer(
        "/comps/inner/layers/plate",
        "/assets/plate",
        (t(0.0), t(20.0)),
    );
    // Outer comp: the inner comp remapped to show its 6 s – 7 s.
    fx.comp("/comps/outer", t(1.0), 30);
    fx.layer("/comps/outer/layers/nest", "/comps/inner", (t(0.0), t(1.0)));
    fx.remap(
        "/comps/outer/layers/nest",
        &[(t(0.0), t(6.0)), (t(1.0), t(7.0))],
    );
    fx.project.save().unwrap();

    let trimmer = FakeTrimmer::default();
    let source = PackSource::project(&fx.project).with_trimmer(&trimmer);
    pack(
        &source,
        &fx.root.join("n.baez"),
        &Fx::options(0),
        WriteOptions::default(),
    )
    .unwrap();
    let (_, start, end) = trimmer.requests.lock().unwrap()[0].clone();
    assert_eq!(start, Time::ZERO, "the inner comp's own duration counts");
    // Remapped samples reach 7 s + margins; the inner layer adds its own.
    assert!(end >= t(7.0) + f30(2), "{end:?}");
    assert!(end <= t(7.0) + f30(8), "{end:?}");

    // A remapped footage layer: only the remapped source times.
    let mut fx = Fx::new();
    let movie = fx.file("plate.mov", 100_000);
    fx.asset("/assets/plate", "footage", &movie);
    fx.comp("/comps/main", t(1.0), 30);
    fx.layer(
        "/comps/main/layers/plate",
        "/assets/plate",
        (t(0.0), t(1.0)),
    );
    fx.remap(
        "/comps/main/layers/plate",
        &[(t(0.0), t(30.0)), (t(1.0), t(28.0))],
    );
    fx.project.save().unwrap();
    let trimmer = FakeTrimmer::default();
    let source = PackSource::project(&fx.project).with_trimmer(&trimmer);
    pack(
        &source,
        &fx.root.join("r.baez"),
        &Fx::options(0),
        WriteOptions::default(),
    )
    .unwrap();
    let (_, start, end) = trimmer.requests.lock().unwrap()[0].clone();
    assert!(start >= t(27.5) && start <= t(28.0), "{start:?}");
    assert!(end >= t(30.0) && end <= t(30.5), "{end:?}");
}

#[test]
fn sequences_keep_only_their_used_frames() {
    let mut fx = Fx::new();
    let frames: Vec<PathBuf> = (1..=10)
        .map(|i| fx.file(&format!("seq/shot_{i:04}.png"), 1000 + i))
        .collect();
    fx.asset("/assets/seq", "sequence", &frames[0]);
    fx.set(
        "/assets/seq",
        "sequence:pattern",
        json!({"type": "string", "value": "shot_####.png"}),
    );
    fx.set(
        "/assets/seq",
        "frame_rate",
        json!({"type": "frame_rate", "value": {"num": 10, "den": 1}}),
    );
    fx.comp("/comps/main", t(10.0), 30);
    // 0.3 s – 0.6 s at 10 fps: frames 3–5; with two 30 fps frames either side
    // 0.233 s – 0.667 s: frames 2–6 (shot_0003 – shot_0007).
    fx.layer("/comps/main/layers/seq", "/assets/seq", (t(0.3), t(0.6)));
    fx.project.save().unwrap();
    let before = snapshot(&frames.iter().map(PathBuf::as_path).collect::<Vec<_>>());

    let options = Fx::options(0);
    let report = scan(&PackSource::project(&fx.project), &options).unwrap();
    let seq = report.asset(&p("/assets/seq")).unwrap();
    assert_eq!(seq.files, 5);
    assert_eq!(seq.trim.unwrap().start, t(0.2));

    let out = fx.root.join("s.baez");
    let report = pack(
        &PackSource::project(&fx.project),
        &out,
        &options,
        WriteOptions::default(),
    )
    .unwrap();
    assert_eq!(report.stats.files, 5);
    assert_eq!(report.stats.trimmed, 1);
    let pkg = PackageReader::open(&out).unwrap();
    let names: Vec<_> = pkg
        .entries()
        .filter(|e| e.name.starts_with("assets/"))
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(
        names,
        (3..=7)
            .map(|i| format!("assets/shot/shot_{i:04}.png"))
            .collect::<Vec<_>>()
    );
    let opened = open_project(&out).unwrap();
    assert_eq!(trim_start(&opened.project, "/assets/seq"), Some(t(0.2)));
    let file =
        AssetFile::from_prim(&opened.project.stage.prim(&p("/assets/seq")).unwrap()).unwrap();
    assert_eq!(file.relative.as_deref(), Some("assets/shot/shot_0003.png"));
    // Item time 0.45 s (frame 4, shot_0005) is file time 0.25 s: its frame 2,
    // counted from shot_0003.
    assert_eq!(file.file_time(t(0.45)), t(0.25));
    assert!(opened.missing().is_empty());
    assert_eq!(
        snapshot(&frames.iter().map(PathBuf::as_path).collect::<Vec<_>>()),
        before
    );
}

#[test]
fn whatever_cannot_be_followed_stays_whole() {
    let mut fx = Fx::new();
    let movie = fx.file("plate.mov", 100_000);
    let looped = fx.file("loop.mov", 100_000);
    let hidden = fx.file("hidden.mov", 100_000);
    let sound = fx.file("music.wav", 100_000);
    fx.asset("/assets/plate", "footage", &movie);
    fx.asset("/assets/loop", "footage", &looped);
    fx.set("/assets/loop", "loop", json!({"type": "int", "value": 3}));
    fx.asset("/assets/hidden", "footage", &hidden);
    fx.asset("/assets/music", "footage", &sound);
    fx.comp("/comps/main", t(10.0), 30);
    fx.layer(
        "/comps/main/layers/plate",
        "/assets/plate",
        (t(1.0), t(2.0)),
    );
    fx.layer("/comps/main/layers/loop", "/assets/loop", (t(1.0), t(2.0)));
    // Starts after the comp ends: never shows.
    fx.layer(
        "/comps/main/layers/hidden",
        "/assets/hidden",
        (t(20.0), t(30.0)),
    );
    fx.layer(
        "/comps/main/layers/music",
        "/assets/music",
        (t(1.0), t(2.0)),
    );
    // A storyboard panel uses the plate too: its time is unknown.
    fx.create("/board", "Panel");
    fx.set(
        "/board",
        "image",
        json!({"type": "prim_ref", "value": "/assets/plate"}),
    );
    fx.project.save().unwrap();

    let trimmer = FakeTrimmer::default();
    let source = PackSource::project(&fx.project).with_trimmer(&trimmer);
    let report = pack(
        &source,
        &fx.root.join("w.baez"),
        &Fx::options(0),
        WriteOptions::default(),
    )
    .unwrap();
    for asset in ["/assets/plate", "/assets/loop", "/assets/hidden"] {
        assert!(report.asset(&p(asset)).unwrap().trim.is_none(), "{asset}");
    }
    // Only the sound was offered; the trimmer declined it.
    let requests = trimmer.requests.lock().unwrap();
    assert!(requests.is_empty(), "{requests:?}");
    assert!(report.asset(&p("/assets/music")).unwrap().trim.is_none());
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.code == WarningCode::TrimNotAvailable && w.message.contains("music"))
    );
    assert_eq!(report.stats.trimmed, 0);
    assert_eq!(report.stats.asset_bytes, report.stats.untrimmed_bytes);
}

#[test]
fn trimmed_references_never_fall_back_to_the_untrimmed_original() {
    let mut fx = Fx::new();
    let movie = fx.file("plate.mov", 100_000);
    fx.asset("/assets/plate", "footage", &movie);
    fx.comp("/comps/main", t(10.0), 30);
    fx.layer(
        "/comps/main/layers/plate",
        "/assets/plate",
        (t(3.0), t(4.0)),
    );
    fx.project.save().unwrap();
    let trimmer = FakeTrimmer::default();
    let source = PackSource::project(&fx.project).with_trimmer(&trimmer);
    let out = fx.root.join("Collected.bae");
    collect_files(&source, &out, &Fx::options(0)).unwrap();
    fs::remove_file(out.join("assets/plate.mov")).unwrap();
    // The original is still at `file:original`, but its times differ.
    let opened = open_project(&out).unwrap();
    assert_eq!(opened.missing(), [p("/assets/plate")]);
    assert_eq!(trim_start(&opened.project, "/assets/plate"), Some(t(2.0)));
}

#[test]
fn the_pack_command_trims_with_the_installed_trimmer() {
    // Only this test installs a trimmer (tests share the process).
    let trimmer = std::sync::Arc::new(FakeTrimmer::default());
    bae_package::install_clip_trimmer(trimmer.clone());
    let mut fx = Fx::new();
    let movie = fx.file("plate.mov", 100_000);
    fx.asset("/assets/plate", "footage", &movie);
    fx.comp("/comps/main", t(10.0), 30);
    fx.layer(
        "/comps/main/layers/plate",
        "/assets/plate",
        (t(3.0), t(4.0)),
    );
    fx.project.save().unwrap();
    let project = fx.project.location().unwrap().to_owned();
    let out = fx.root.join("cmd.baez");
    let report = fx.run(
        "package.pack",
        json!({"output": out, "project": project, "trim": {"handle_frames": 6}}),
    );
    assert_eq!(report["stats"]["trimmed"], json!(1));
    assert_eq!(report["assets"][0]["trim"]["passthrough"], json!(true));
    let (_, start, _) = trimmer.requests.lock().unwrap()[0].clone();
    assert_eq!(start, t(3.0) - f30(2) - t(0.2));
}

/// A re-encode that came out bigger than the whole movie: the movie is packed
/// whole and the report says why (a short or lightly compressed movie).
#[test]
fn a_cut_that_is_not_smaller_packs_the_whole_movie_and_says_so() {
    #[derive(Debug)]
    struct Bloating;
    impl ClipTrimmer for Bloating {
        fn trim(&self, r: &ClipTrimRequest<'_>) -> Result<Option<TrimmedClip>, String> {
            fs::write(r.output, vec![0u8; 200_000]).map_err(|e| e.to_string())?;
            Ok(Some(TrimmedClip {
                output: r.output.to_owned(),
                start: r.start,
                end: r.end,
                passthrough: false,
            }))
        }
    }
    let mut fx = Fx::new();
    let movie = fx.file("plate.mov", 100_000);
    fx.asset("/assets/plate", "footage", &movie);
    fx.comp("/comps/main", t(10.0), 30);
    fx.layer("/comps/main/layers/a", "/assets/plate", (t(2.0), t(4.0)));
    fx.project.save().unwrap();

    let source = PackSource::project(&fx.project).with_trimmer(&Bloating);
    let out = fx.root.join("Film.baez");
    let report = pack(&source, &out, &Fx::options(0), WriteOptions::default()).unwrap();
    assert!(report.asset(&p("/assets/plate")).unwrap().trim.is_none());
    assert_eq!(report.stats.trimmed, 0);
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.code == WarningCode::TrimNotSmaller && w.message.contains("plate")),
        "{:?}",
        report.warnings
    );
    let pkg = PackageReader::open(&out).unwrap();
    let packed = report
        .asset(&p("/assets/plate"))
        .unwrap()
        .packaged_as
        .clone()
        .unwrap();
    assert_eq!(pkg.read_entry(&packed).unwrap().len(), 100_000);
}

#[test]
fn expression_use_on_source_layer_keeps_only_that_movie_whole() {
    let mut fx = Fx::new();
    fx.comp("/comps/main", t(10.0), 30);
    for name in ["plate", "other"] {
        let file = fx.file(&format!("{name}.mov"), 100_000);
        let asset = format!("/assets/{name}");
        fx.asset(&asset, "footage", &file);
        fx.layer(
            &format!("/comps/main/layers/{name}"),
            &asset,
            (t(2.0), t(4.0)),
        );
    }
    fx.run(
        "attr.set_expression",
        json!({
            "path":"/comps/main/layers/plate","attr":"rotation","source":"footage('plate').duration"
        }),
    );
    let trimmer = FakeTrimmer::default();
    let source = PackSource::project(&fx.project).with_trimmer(&trimmer);
    let report = pack(
        &source,
        &fx.root.join("cuts.baez"),
        &Fx::options(0),
        WriteOptions::default(),
    )
    .unwrap();
    assert!(report.asset(&p("/assets/plate")).unwrap().trim.is_none());
    assert!(report.asset(&p("/assets/other")).unwrap().trim.is_some());
}
