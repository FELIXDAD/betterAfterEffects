//! Suites one plug-in offers another, with plug-ins of BAE's own (`examples/offers_suite.rs`,
//! `ends_at_start.rs`, `asks_for_suites.rs`), found, described and run as those of others.
//! And effects that call each other (`talks.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_aex::catalog::{CacheFile, NotLoaded, Registered, register_installed};
use bae_aex_host::definitions::Definition;
use bae_aex_host::ipc::{
    BesideEffect, CompLayer, Depth, Frame, FrameContext, FrameTime, LayerDetail, LayerInfo,
    LayerKind, Rect, Runner, RunnerError, StreamGroup, StreamNode,
};
use bae_aex_host::params::ParamValue;
use bae_aex_host::testing::{pascal_bytes, pipl_props, pipl_props_windows, rsrc};
use bae_model::{EffectDef, EffectParamDef, ParamKind, Value};
use bae_plugin::{AppEffectRegistries, Notices};

const RUNNER: &str = env!("CARGO_BIN_EXE_bae-aex-runner");

/// Puts the test plug-in `example` into `folder`; a general one says so in its PiPL.
fn install(folder: &Path, example: &str, general: bool) -> PathBuf {
    let library = Path::new(RUNNER)
        .with_file_name("examples")
        .join(libloading::library_filename(example));
    let plugin = folder.join(example).with_extension(match cfg!(windows) {
        true => "aex",
        false => "plugin",
    });
    let code = match cfg!(windows) {
        true => plugin.clone(),
        false => plugin.join("Contents/MacOS").join(example),
    };
    std::fs::create_dir_all(code.parent().unwrap()).unwrap();
    std::fs::copy(&library, &code).unwrap_or_else(|e| {
        let build = "`cargo test -p bae-aex-runner` builds it, `--test` does not";
        panic!("{}: {e} ({build})", library.display())
    });
    if general {
        let entry = pascal_bytes("GeneralMain");
        let props = [
            (b"kind", b"AEgx".to_vec()),
            (b"name", pascal_bytes(example)),
            (b"catg", pascal_bytes("General Plugin")),
            (b"ma64", entry.clone()),
            (b"mi64", entry),
        ];
        if cfg!(windows) {
            let kind = (b"kind", b"xgEA".to_vec());
            let code = (b"8664", b"GeneralMain\0".to_vec());
            let [_, name, category, ..] = props;
            say(&plugin, &pipl_props_windows(&[kind, name, category, code]));
        } else {
            let resources = plugin.join("Contents/Resources");
            std::fs::create_dir_all(&resources).unwrap();
            std::fs::write(resources.join("it.rsrc"), rsrc(&pipl_props(&props))).unwrap();
        }
    }
    plugin
}

/// Puts `pipl` into the resources of the library `file`.
#[cfg(windows)]
fn say(file: &Path, pipl: &[u8]) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{
        BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
    };
    let name: Vec<u16> = file.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: NUL-terminated names, and `pipl` for as long as the calls take.
    unsafe {
        let update = BeginUpdateResourceW(name.as_ptr(), 0);
        assert!(!update.is_null());
        let kind = windows_sys::core::w!("PIPL");
        let id = 16000 as *const u16;
        let len = pipl.len() as u32;
        assert_ne!(
            UpdateResourceW(update, kind, id, 1033, pipl.as_ptr().cast(), len),
            0
        );
        assert_ne!(EndUpdateResourceW(update, 0), 0);
    }
}

#[cfg(not(windows))]
fn say(_: &Path, _: &[u8]) {}

/// A start of BAE with the plug-ins in `folder`: what it registered.
fn start(folder: &Path) -> (AppEffectRegistries, Registered) {
    let registries = AppEffectRegistries {
        definitions: Arc::new(bae_app::Registry::default()),
        effects: Arc::new(bae_app::Registry::default()),
    };
    let done = register_installed(
        &registries,
        &Notices::default(),
        Path::new(RUNNER),
        &CacheFile::new(folder.join("cache.json")),
        &[folder.join("Plug-ins")],
        bae_app::PendingRegistrations::start().1,
        false,
    );
    (registries, done)
}

/// A frame of 16 x 4 pixels in `runner`: what comes out.
fn draw(runner: &mut Runner, input: &[u8]) -> Result<Vec<u8>, RunnerError> {
    let values = [ParamValue::None, ParamValue::None];
    draw_in(runner, input, &values, &[], &FrameContext::default())
}

/// [`draw`] with `values`, in a comp of `layers`.
fn draw_in(
    runner: &mut Runner,
    input: &[u8],
    values: &[ParamValue],
    layers: &[CompLayer],
    context: &FrameContext,
) -> Result<Vec<u8>, RunnerError> {
    let (width, height) = (16, 4);
    let frame = Frame {
        width,
        height,
        origin: [0, 0],
        depth: Depth::Eight,
        scale: 1.0,
        output: Rect::sized(width, height),
        asked: None,
        layer: LayerInfo {
            start: 0.0,
            in_point: 0.0,
            out_point: 1.0,
            stretch: 1.0,
            draft: false,
            pixel_aspect: 1.0,
            duration: 1.0,
            adjustment: false,
            three_d: false,
            solid: true,
            bounds: [0.0, 0.0, 16.0, 4.0],
            comp_background: [0.0; 3],
            to_world: None,
            kind: LayerKind::Av,
            id: 1,
        },
        linear: false,
    };
    let at = FrameTime {
        time: 0,
        step: 1,
        scale: 30,
    };
    let drawn = runner.render(1, at, values, frame, input, &[], layers, context)?;
    Ok(drawn.to_vec())
}

/// An effect that needs the suite of a general plug-in starts once that is installed, with
/// it in the same process; it is told of every effect there is. A general plug-in that falls
/// over takes only the process that asked for its suite, once.
#[test]
fn a_plugin_gets_the_suite_another_offers() {
    let folder = std::env::temp_dir().join(format!("bae-aex-suites-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let plugins = folder.join("Plug-ins");
    let asks = install(&plugins.join("Vendor"), "asks_for_suites", false);

    // Nobody offers it: that is said.
    let (_, done) = start(&folder);
    assert_eq!(
        (done.effects, done.problems.len()),
        (0, 1),
        "{:?}",
        done.problems
    );
    assert_eq!(
        NotLoaded::of(&done.problems[0]),
        Some(NotLoaded::Lacks("BAE Doubling Suite 1 v1"))
    );

    // Its maker's general plug-in is installed, too, somewhere else. It is not called as an
    // effect, whoever asks what is in its file.
    let general = install(&plugins.join("General"), "offers_suite", true);
    let mut runner = Runner::start_for(Path::new(RUNNER), &general).unwrap();
    let inside = runner.describe(&general).unwrap();
    assert!(matches!(&inside[..], [Err(why)] if why.contains("no effect")));
    let falls = install(&plugins.join("Vendor"), "ends_at_start", true);
    let (registries, done) = start(&folder);
    assert_eq!(
        (done.effects, done.problems.len()),
        (1, 0),
        "{:?}",
        done.problems
    );
    let id = bae_render::effect::registry_id("BAE Asks for Suites");
    let params = &registries.definitions.get(&id).unwrap().params;
    let defaults: Vec<&Value> = params.iter().flat_map(|p| &p.default).collect();
    // (The one effect there is.)
    assert_eq!(defaults, [&Value::Int(41), &Value::Int(1)]);

    // It draws; one of them asked for the suite of the one that falls over, and its process
    // is gone. The other's is not, and the next does without.
    let runner = || {
        let mut runner = Runner::start_for(Path::new(RUNNER), &asks).unwrap();
        runner.load(&asks, 0).unwrap();
        runner
    };
    let input: Vec<u8> = (0..=255).collect();
    let (mut one, mut other) = (runner(), runner());
    match draw(&mut one, &input) {
        Err(RunnerError::Crashed(_)) => {}
        drawn => panic!("{drawn:?}, with {}", falls.display()),
    }
    assert!(!one.alive() && other.alive());
    assert_eq!(draw(&mut other, &input).unwrap(), input);
    assert_eq!(draw(&mut runner(), &input).unwrap(), input);
    drop(other);
    let _ = std::fs::remove_dir_all(&folder);
}

/// An effect finds its place among its layer's effects and calls the others, as Stardust's
/// asks its nodes: in AE all plug-ins are in one process. BAE sends what they are set to once
/// one is called, and the plug-in that is called runs in the caller's process.
#[test]
fn a_plugin_calls_the_other_effects_on_its_layer() {
    let folder = std::env::temp_dir().join(format!("bae-aex-talks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let talks = install(&folder, "talks", false);
    // (The file's effects: 0 asks, 1 tells.)
    let stack = [
        ("BAE Tells", 1, 30),
        ("BAE Asks", 0, 0),
        ("BAE Tells", 1, 12),
    ];
    let definitions = ["BAE Asks", "BAE Tells"].map(|name| {
        Definition::of(Arc::new(EffectDef {
            match_name: name.into(),
            name: name.into(),
            category: String::new(),
            plugin: None,
            params: vec![EffectParamDef {
                id: 1,
                name: "S".into(),
                match_name: None,
                kind: ParamKind::Slider {
                    valid_min: 0.0,
                    valid_max: 255.0,
                    slider_min: 0.0,
                    slider_max: 255.0,
                    precision: 0,
                    integer: true,
                    display: String::new(),
                },
                default: Some(Value::Int(0)),
                flags: Default::default(),
            }],
            thread_safe: false,
            gpu: false,
        }))
    });
    let group = |name: &str, group, children| StreamNode {
        match_name: name.into(),
        group,
        children,
        ..StreamNode::default()
    };
    let effects = stack.map(|(name, effect, _)| StreamNode {
        definition: Some(definitions[effect].id),
        ..group(name, StreamGroup::Named, Vec::new())
    });
    let parade = group("ADBE Effect Parade", StreamGroup::Indexed, effects.into());
    let tree = Arc::new(group("", StreamGroup::Named, vec![parade]));
    let layer = |tree: Option<&Arc<StreamNode>>| CompLayer {
        id: 1,
        start: 0.0,
        in_point: 0.0,
        out_point: 1.0,
        stretch: 1.0,
        adjustment: false,
        three_d: false,
        kind: LayerKind::Av,
        to_world: None,
        effects: stack.map(|(name, ..)| name.into()).into(),
        streams: Vec::new(),
        facts: None,
        tree: tree.cloned(),
        definitions: tree.map_or(Vec::new(), |_| definitions.to_vec()),
        text_outlines: Vec::new(),
        nested: None,
        keys: None,
    };
    let beside: Vec<_> = std::iter::zip(100.., stack)
        .map(|(instance, (_, effect, value))| BesideEffect {
            plugin: Some((talks.clone(), effect as u32)),
            instance,
            values: vec![ParamValue::Int(value)],
            ..BesideEffect::default()
        })
        .collect();

    let mut runner = Runner::start_for(Path::new(RUNNER), &talks).unwrap();
    runner.load(&talks, 0).unwrap();
    let mut draw = |tree, beside: &[BesideEffect]| {
        let context = FrameContext {
            place: Some(1),
            beside: beside.to_vec(),
            ..FrameContext::default()
        };
        let values = [ParamValue::Int(0)];
        draw_in(&mut runner, &[0; 256], &values, &[layer(tree)], &context)
    };
    let missing = |drawn: Result<Vec<u8>, RunnerError>| match drawn {
        Err(RunnerError::NeedsLayers(what)) => what,
        drawn => panic!("{drawn:?}"),
    };
    assert_eq!(missing(draw(None, &[])), LayerDetail::Trees);
    assert_eq!(missing(draw(Some(&tree), &[])), LayerDetail::Effects);
    // (ARGB.) Red: what both say together; green: its place.
    assert_eq!(draw(Some(&tree), &beside).unwrap()[1..3], [42, 1]);
    // Set to something else, they say that.
    let mut other = beside.clone();
    other[2].values = vec![ParamValue::Int(70)];
    assert_eq!(draw(Some(&tree), &other).unwrap()[1..3], [100, 1]);
    let _ = std::fs::remove_dir_all(&folder);
}

/// What suites nobody has cost when BAE starts: eight plug-ins at once ask for fifteen each,
/// with the general plug-ins of the After Effects installed here. (`--ignored --nocapture`;
/// `bae-aex-host` built with optimizations.)
#[test]
#[ignore = "a measurement; needs After Effects"]
fn what_suites_nobody_has_cost() {
    use bae_aex_host::general::General;
    use bae_aex_host::scan::{ae_folders, scan};

    let folder = std::env::temp_dir().join(format!("bae-aex-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let asks = install(&folder, "asks_for_suites", false);
    let files = scan(&ae_folders()).general;
    let names: Vec<String> = (1..=15).map(|i| format!("Vendor {i} Suite")).collect();
    let time = |asked: bool, general: &Arc<General>| {
        general.install();
        let asked = if asked {
            names.join("|")
        } else {
            String::new()
        };
        // SAFETY: nothing else reads it now.
        unsafe { std::env::set_var("BAE_ASKS_FOR", asked) };
        let began = std::time::Instant::now();
        std::thread::scope(|threads| {
            for _ in 0..8 {
                threads.spawn(|| {
                    let mut runner = Runner::start_for(Path::new(RUNNER), &asks).unwrap();
                    runner.describe(&asks).unwrap()
                });
            }
        });
        began.elapsed()
    };
    let new = |files: Vec<(PathBuf, Option<Vec<String>>)>| {
        Arc::new(General::new(files, Box::new(Vec::new)))
    };
    let none = new(Vec::new());
    time(false, &none);
    let unread = new(files.iter().map(|f| (f.clone(), None)).collect());
    let first = time(true, &unread);
    let known = unread
        .names()
        .map(|(f, n)| (f.to_owned(), Some(n.to_vec())));
    let known = new(known.collect());
    let count: usize = known.names().map(|(_, n)| n.len()).sum();
    for _ in 0..3 {
        let nothing = time(false, &none);
        let again = new(files.iter().map(|f| (f.clone(), None)).collect());
        println!(
            "without {nothing:.0?}, read {:.0?}, known {:.0?}",
            time(true, &again),
            time(true, &known)
        );
    }
    println!(
        "{} general plug-ins, {count} names; the first time {first:.0?}",
        files.len()
    );
    let _ = std::fs::remove_dir_all(&folder);
}
