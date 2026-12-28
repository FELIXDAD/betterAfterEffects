//! `bae-aex-runner`: serves one AE plug-in to BAE over stdin/stdout
//! (`bae_aex_host::ipc`). `bae-aex-runner describe <plugin>` prints what a
//! plug-in's effects are and the parameters they set up; `bae-aex-runner
//! try <plugin>` checks that BAE registers each effect and renders a test
//! frame with it (`--frames 3840x2160x20`: how long each of 20 takes); `bae-aex-runner use`
//! (development builds) uses plug-ins as a person does (`bae_aex_runner::using`); `bae-aex-runner
//! scan`, the effects BAE finds in AE's plug-in folders.

use std::collections::HashMap;
#[cfg(unix)]
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use bae_aex_host::ipc::{
    CompInfo, CompLayer, Depth, DialogAction, EffectInfo, FrameContext, FrameLayout, FrameTime,
    IDENTITY, Kept, KeptData, LayerFacts, LayerInfo, LayerKind, LayerStream, Pcm, Rect, Reply,
    Request, Sound, SoundAsk, SourceItem, WORLD_SLACK,
};
use bae_aex_host::params::ParamValue;
use bae_aex_host::pipl::PluginKind;
use bae_aex_runner::host::{
    Around, Asks, Editors, Instance, Module, Pick, When, World, corner_to_world, layer_corner,
    moved_point, read_plugin,
};
use bae_aex_runner::{eprintln, general};
use bae_ipc::shm::Mapping;
use bae_ipc::{protocol_output, read_message, write_message};

/// The reply for a frame's failure: BAE renders again with more about the
/// layers when the plug-in asked for what it had not sent, and tells nobody
/// when the plug-in only cancelled it.
fn failure(e: bae_aex_runner::host::Error) -> Reply {
    match e {
        bae_aex_runner::host::Error::NeedsLayers(what) => Reply::NeedsLayers(what),
        bae_aex_runner::host::Error::NeedsTimes => Reply::NeedsTimes,
        bae_aex_runner::host::Error::NeedsSounds(asks) => Reply::NeedsSounds(asks),
        e if e.cancelled() => Reply::Cancelled,
        e => Reply::Failed(e.to_string()),
    }
}

fn main() {
    // A crash says where it happened and what the plug-in was doing.
    bae_aex_runner::report_crashes();
    #[cfg(windows)]
    find_ae_libraries();
    #[cfg(windows)]
    let gdiplus = std::mem::ManuallyDrop::new(bae_aex_runner::gdiplus::GdiPlus::start());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match &args[..] {
        [] => {
            #[cfg(windows)]
            ends_with_bae();
            serve()
        }
        [command, plugin] if command == "describe" => describe_cli(Path::new(plugin)),
        [command, plugin] if command == "try" => try_cli(Path::new(plugin), &Trial::default()),
        [command, flag, frames, plugin] if command == "try" && flag == "--frames" => {
            match Trial::parse(frames) {
                Some(trial) => try_cli(Path::new(plugin), &trial),
                None => {
                    eprintln!("--frames is <width>x<height>x<number of frames>");
                    1
                }
            }
        }
        // On a 3D layer (of a comp without a camera).
        [command, flag, plugin] if command == "try" && flag == "--3d" => {
            let deep = Trial {
                deep: true,
                ..Trial::default()
            };
            try_cli(Path::new(plugin), &deep)
        }
        [command, flag, plugin] if command == "try" && flag == "--discover" => {
            bae_aex_runner::discover();
            let code = try_cli(Path::new(plugin), &Trial::default());
            println!("Functions BAE does not provide yet, as first called (calls):");
            for (call, n) in bae_aex_runner::discovered() {
                println!("  {call} ({n})");
            }
            code
        }
        [command] if command == "scan" => scan_cli(),
        #[cfg(debug_assertions)]
        [command, flag, plugin, effect, from, only @ ..] if command == "use" && flag == "--one" => {
            use bae_aex_runner::using::{Only, one};
            let number = |text: &str| text.parse().unwrap_or(0);
            let only = only.first().and_then(|only| Only::read(only));
            one(Path::new(plugin), number(effect), number(from), only, end)
        }
        #[cfg(debug_assertions)]
        [command, args @ ..] if command == "use" => bae_aex_runner::using::every(args),
        _ => {
            eprintln!(
                "usage: bae-aex-runner [describe <plugin> | \
                 try [--discover | --3d | --frames <width>x<height>x<n>] <plugin> | \
                 use [--jobs <n>] [--out <folder>] [--only <text>] [--narrow] [<plugin>...] | scan]"
            );
            1
        }
    };
    // Effects that were only described are still there, and may be using it.
    if !DESCRIBED.load(std::sync::atomic::Ordering::Relaxed) {
        bae_aex_runner::over();
        #[cfg(windows)]
        drop(std::mem::ManuallyDrop::into_inner(gdiplus));
    }
    end(code)
}

/// Ends the runner once its plug-ins are set down, or have been described,
/// without the teardown of their libraries at exit (C++ statics, DLL detach),
/// which hangs in some (Mocha Pro).
fn end(code: u8) -> ! {
    unsafe extern "C" {
        fn fflush(stream: *mut std::ffi::c_void) -> i32;
    }
    let _ = io::Write::flush(&mut io::stdout());
    // SAFETY: a null stream flushes every C stream (plug-ins' logs too).
    unsafe { fflush(std::ptr::null_mut()) };
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn _exit(status: i32) -> !;
        }
        // SAFETY: ends the process at once.
        unsafe { _exit(code.into()) }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn TerminateProcess(process: *mut std::ffi::c_void, code: u32) -> i32;
        }
        // SAFETY: ends the process at once.
        unsafe { TerminateProcess(GetCurrentProcess(), code.into()) };
        unreachable!("the process has ended")
    }
}

/// Ends the runner some seconds after BAE, if it is still there: the plug-in may be waiting
/// for an answer in a window nobody sees ([`bae_aex_host::ipc::ENDS_WITH_ENV`]).
#[cfg(windows)]
fn ends_with_bae() {
    use windows_sys::Win32::System::Threading::{
        INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    /// What it has to set itself down in.
    const TIME: std::time::Duration = std::time::Duration::from_secs(10);
    let bae = std::env::var(bae_aex_host::ipc::ENDS_WITH_ENV);
    let Some(bae) = bae.ok().and_then(|bae| bae.parse().ok()) else {
        return;
    };
    // SAFETY: a process or none; its handle stays open until this one ends.
    let bae = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, bae) } as usize;
    if bae == 0 {
        return;
    }
    let wait = move || {
        // SAFETY: the handle above.
        unsafe { WaitForSingleObject(bae as _, INFINITE) };
        std::thread::sleep(TIME);
        end(1)
    };
    let _ = std::thread::Builder::new()
        .name("bae-aex-ends".into())
        .spawn(wait);
}

/// AE's plug-ins may link to libraries next to AfterFX.exe (Intel's
/// libmmd.dll for Sapphire's loader), which AE finds in its own folder: the
/// runner puts that folder first on its PATH.
#[cfg(windows)]
fn find_ae_libraries() {
    let Some(app) = bae_aex_host::scan::newest_ae() else {
        return;
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders = std::iter::once(app.join("Support Files")).chain(std::env::split_paths(&path));
    if let Ok(path) = std::env::join_paths(folders) {
        // SAFETY: the runner has one thread yet.
        unsafe { std::env::set_var("PATH", path) };
    }
}

fn info(module: &Module) -> EffectInfo {
    let d = &module.descriptor;
    EffectInfo {
        name: d.name.clone(),
        category: d.category.clone(),
        match_name: d.match_name.as_str().to_owned(),
        caps: module.caps(),
        params: module.params(),
        options_button: module.options_button.clone(),
        idle: bae_aex_runner::has_idle_hooks(),
    }
}

/// Effects were described: they are never set down.
static DESCRIBED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the effects of a plug-in file are. They are not set down: the runner
/// ends as soon as BAE has the answer.
fn describe(path: &Path) -> Result<Vec<Result<EffectInfo, String>>, String> {
    DESCRIBED.store(true, std::sync::atomic::Ordering::Relaxed);
    let file = read_plugin(path).map_err(|e| e.to_string())?;
    Ok((0..file.effects.len())
        .map(|i| {
            // A general plug-in in the same file is not called as an effect.
            let what = &file.effects[i];
            if what.kind != PluginKind::Effect {
                return Err(format!("{} is no effect", what.name));
            }
            let module =
                std::mem::ManuallyDrop::new(Module::load(path, i).map_err(|e| e.to_string())?);
            Ok(info(&module))
        })
        .collect())
}

fn describe_cli(path: &Path) -> u8 {
    match describe(path) {
        Ok(effects) => {
            for e in effects {
                match e {
                    Ok(e) => {
                        println!("{} ({}) in {}", e.name, e.match_name, e.category);
                        for p in e.params {
                            println!(
                                "  #{} id {} {} {:?}",
                                p.index,
                                p.disk_id.0 as i32,
                                p.name.as_str(),
                                p.kind
                            );
                            if let Some((width, height)) = p.custom_ui_size {
                                println!("    own control {width} x {height} {:?}", p.ui);
                            }
                        }
                    }
                    Err(e) => println!("{e}"),
                }
            }
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// What `try` renders.
struct Trial {
    size: [u32; 2],
    frames: i32,
    /// The layer is a 3D one.
    deep: bool,
}

impl Default for Trial {
    fn default() -> Self {
        Trial {
            size: [64, 64],
            frames: 1,
            deep: false,
        }
    }
}

impl Trial {
    fn parse(said: &str) -> Option<Self> {
        let mut n = said.split('x').map(|n| n.parse().ok().filter(|n| *n > 0));
        let trial = Trial {
            size: [n.next()??, n.next()??],
            frames: n.next()??.try_into().ok()?,
            deep: false,
        };
        n.next().is_none().then_some(trial)
    }
}

/// `len` zeroed bytes with [`WORLD_SLACK`] more after them in the same
/// memory, as AE's worlds and BAE's frame memory have.
fn with_slack(len: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(len + WORLD_SLACK);
    v.resize(len, 0);
    v
}

/// A grey frame at `depth`, opaque.
fn grey(depth: Depth, [w, h]: [u32; 2]) -> Vec<u8> {
    let pixel: Vec<u8> = match depth {
        Depth::Eight => vec![255, 128, 128, 128],
        Depth::Sixteen => [32768u16, 16384, 16384, 16384]
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect(),
        Depth::Float => [1.0f32, 0.5, 0.5, 0.5]
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect(),
    };
    let mut v = with_slack(depth.world_bytes(w, h));
    for p in v.chunks_exact_mut(pixel.len()) {
        p.copy_from_slice(&pixel);
    }
    v
}

/// Loads each effect of `path` and renders grey frames, one of 64 × 64 unless `trial`
/// says otherwise, with its defaults at every depth it supports; says what worked. What the plug-in
/// asked for that the runner does not give goes to stderr.
fn try_cli(path: &Path, trial: &Trial) -> u8 {
    let [w, h] = trial.size;
    let file = match read_plugin(path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let when = When {
        at: FrameTime {
            time: 0,
            step: 1,
            scale: 30,
        },
        scale: 1.0,
        layer: LayerInfo {
            start: 0.0,
            in_point: 0.0,
            out_point: 10.0,
            stretch: 1.0,
            draft: false,
            pixel_aspect: 1.0,
            duration: 10.0,
            adjustment: false,
            three_d: trial.deep,
            solid: false,
            bounds: [0.0, 0.0, f64::from(w), f64::from(h)],
            comp_background: [0.0, 0.0, 0.0],
            to_world: Some(IDENTITY),
            kind: LayerKind::Av,
            id: 1,
        },
        linear: false,
        asked: None,
    };
    let mut failed = false;
    for (i, found) in file.effects.iter().enumerate() {
        if found.kind != PluginKind::Effect {
            // Its entry point takes other arguments than an effect's.
            println!("{}: not an effect; BAE does not load it", found.name);
            continue;
        }
        let loading = std::time::Instant::now();
        let module = match Module::load(path, i) {
            Ok(m) => m,
            Err(e) => {
                println!("effect {i}: {e}");
                failed = true;
                continue;
            }
        };
        let caps = module.caps();
        println!(
            "{} ({}): SmartFX {}, 16-bit {}, 32-bit {}, MFR {}, GPU {}; loaded in {}",
            module.descriptor.name,
            module.descriptor.match_name.as_str(),
            caps.smart_render,
            caps.deep_color,
            caps.float_color,
            caps.threaded_rendering,
            caps.gpu_render_f32,
            seconds(loading)
        );
        // What BAE's registration makes of it (as the app would).
        if let Err(e) = bae_aex_host::model::effect_def(&module.descriptor, &caps, &module.params())
        {
            println!("  BAE does not register it: {e}");
            failed = true;
        }
        let (mut comp, context) =
            one_layer(&when, module.descriptor.match_name.as_str(), trial.size);
        bae_aex_runner::host::receive_effects(&mut comp);
        let mut instance = match module.render_instance(
            0,
            &when,
            trial.size.map(|n| n as i32),
            &Kept::default(),
        ) {
            Ok(i) => i,
            Err(e) => {
                println!("  {e}");
                failed = true;
                continue;
            }
        };
        let values = vec![ParamValue::None; module.params().len()];
        let mut depths = vec![Depth::Eight];
        if caps.deep_color {
            depths.push(Depth::Sixteen);
        }
        if caps.float_color && caps.smart_render {
            depths.push(Depth::Float);
        }
        for depth in depths {
            let input_rect = Rect::sized(w, h);
            let mut context = context.clone();
            // The frame, and how long the plug-in took for it.
            let mut frame = |time: i32, context: &FrameContext| {
                let mut when = when;
                when.at.time = time;
                let asked = std::time::Instant::now();
                let pre = module.bounds(
                    &mut instance,
                    &when,
                    &values,
                    input_rect,
                    None,
                    depth,
                    &comp,
                    context,
                );
                let took = asked.elapsed();
                let pre = match pre {
                    Ok(pre) => pre,
                    Err(e) => return (Err(e), took),
                };
                // The layer at the other times it asks for (BAE renders them first):
                // here the same grey frame.
                let grey = || grey(depth, trial.size);
                let mut other_pixels: Vec<Vec<u8>> = pre.times.iter().map(|_| grey()).collect();
                let world = |pixels| World {
                    width: w,
                    height: h,
                    depth,
                    origin: [0, 0],
                    pixels,
                };
                let mut others: Vec<_> = pre
                    .times
                    .iter()
                    .zip(&mut other_pixels)
                    .map(|((param, t), p)| (*param, *t, world(p)))
                    .collect();
                let (mut pixels, b) = (grey(), pre.bounds);
                let mut out = with_slack(depth.world_bytes(b.width(), b.height()));
                let mut output = World {
                    width: b.width(),
                    height: b.height(),
                    depth,
                    origin: [b.left, b.top],
                    pixels: &mut out,
                };
                let drawing = std::time::Instant::now();
                let drawn = module.render(
                    &mut instance,
                    &when,
                    &values,
                    &mut world(&mut pixels),
                    &mut others,
                    &mut [],
                    &comp,
                    context,
                    &mut output,
                );
                let took = took + drawing.elapsed();
                // Plug-ins read their input and do not write it (unless they
                // say so): BAE may hand the same input again unconverted.
                if drawn.is_ok() && pixels != grey() {
                    let changed = pixels.iter().zip(grey()).filter(|(a, b)| **a != *b).count();
                    println!("  {depth:?}: the plug-in wrote into its input ({changed} bytes)");
                }
                (drawn.map(|()| (b, pre.times.len())), took)
            };
            let (mut again, mut took) = (0, Vec::new());
            let mut shown = String::new();
            let (mut idled, started) = (0, std::time::Instant::now());
            for time in 0..trial.frames {
                let mut spent = std::time::Duration::ZERO;
                let drawn = loop {
                    match frame(time, &context) {
                        // Known from now on: BAE draws it again, too.
                        (Err(bae_aex_runner::host::Error::NeedsTimes), t) => {
                            (spent, again) = (spent + t, again + 1);
                        }
                        (Err(bae_aex_runner::host::Error::NeedsSounds(asks)), t) => {
                            context.sounds.extend(asks.into_iter().map(hum));
                            (spent, again) = (spent + t, again + 1);
                        }
                        // It works on it in the time AE gives it between frames.
                        (Err(e), t)
                            if e.cancelled()
                                && bae_aex_runner::has_idle_hooks()
                                && started.elapsed() < WORKING =>
                        {
                            let mut none = |_: &str| Err("there is no project here".to_owned());
                            bae_aex_runner::idle(context.comp.clone(), 1, &mut none);
                            std::thread::sleep(std::time::Duration::from_millis(50));
                            (spent, idled) = (spent + t, idled + 1);
                        }
                        (drawn, t) => {
                            spent += t;
                            break drawn;
                        }
                    }
                };
                match drawn {
                    Ok((b, times)) => {
                        took.push(spent.as_secs_f64() * 1000.0);
                        shown = format!("rendered {}×{}", b.width(), b.height());
                        shown += &format!(" at ({}, {})", b.left, b.top);
                        if times > 0 {
                            shown += &format!(", with the layer at {times} other times");
                        }
                    }
                    Err(e) => {
                        println!("  {depth:?}: {e}");
                        failed = true;
                        break;
                    }
                }
            }
            if idled > 0 {
                println!(
                    "    cancelled {idled} times in {:.1} s, with idle time in between",
                    started.elapsed().as_secs_f64()
                );
            }
            if let [first, rest @ ..] = &mut took[..] {
                rest.sort_by(f64::total_cmp);
                println!("  {depth:?}: {shown} in {:.2} s", *first / 1000.0);
                if let Some(middle) = rest.get(rest.len() / 2) {
                    println!(
                        "    the next {}: {middle:.1} ms each; {again} drawn again",
                        rest.len()
                    );
                }
            }
        }
        // The setdowns AE does at quit, given the time BAE gives them.
        let (done, waiting) = std::sync::mpsc::channel::<()>();
        let watchdog = std::thread::spawn(move || {
            if waiting.recv_timeout(SETDOWN).is_err() {
                println!(
                    "  its setdowns did not finish within {} s",
                    SETDOWN.as_secs()
                );
                end(2);
            }
        });
        let setting_down = std::time::Instant::now();
        if i + 1 == file.effects.len() {
            bae_aex_runner::ending();
        }
        module.forget(instance);
        drop(module);
        let _ = done.send(());
        let _ = watchdog.join();
        println!("  set down in {}", seconds(setting_down));
    }
    if failed { 1 } else { 0 }
}

/// What BAE says of an untouched solid of that size (its AEGP layer streams).
fn solid_streams(size: [u32; 2]) -> Vec<LayerStream> {
    let [x, y] = size.map(|n| f64::from(n) / 2.0);
    let one = |v: f64| [v, 0.0, 0.0, 0.0];
    let transform = [
        (0, [x, y, 0.0, 0.0]),
        (1, [x, y, 0.0, 0.0]),
        (2, [100.0, 100.0, 100.0, 0.0]),
        (3, one(0.0)),
        (4, one(100.0)),
        (8, one(0.0)),
        (9, one(0.0)),
        (10, one(0.0)),
    ];
    // Accepts shadows, accepts lights, ambient … metal.
    let material = [1.0, 1.0, 100.0, 50.0, 50.0, 5.0, 0.0, 0.0, 100.0];
    let material = (22..).zip(material.map(one));
    (transform.into_iter().chain(material))
        .map(|(which, value)| LayerStream {
            which,
            value,
            animated: false,
            expression: None,
        })
        .collect()
}

/// The comp of `try`: one solid of the size of the picture with the effect, as
/// BAE says it, so that a plug-in that asks about its comp gets as far as in BAE.
fn one_layer(
    when: &When,
    effect: &str,
    [width, height]: [u32; 2],
) -> (Vec<CompLayer>, FrameContext) {
    let l = when.layer;
    let layer = CompLayer {
        id: l.id,
        start: l.start,
        in_point: l.in_point,
        out_point: l.out_point,
        stretch: l.stretch,
        adjustment: false,
        three_d: l.three_d,
        kind: l.kind,
        to_world: l.to_world,
        effects: vec![effect.to_owned()],
        streams: solid_streams([width, height]),
        facts: Some(LayerFacts {
            name: "solid".into(),
            blend: "normal".into(),
            enabled: true,
            active: true,
            audio: true,
            effects: true,
            frame_blending: "off".into(),
            auto_orient: "off".into(),
            quality: "best".into(),
            source: Some(SourceItem {
                id: 2,
                kind: "solid".into(),
                name: "solid".into(),
                size: [width, height],
                frame_rate: [when.at.scale, when.at.step.max(1) as u32],
                pixel_aspect: 1.0,
                has_video: true,
                ..SourceItem::default()
            }),
            ..LayerFacts::default()
        }),
        tree: None,
        text_outlines: Vec::new(),
        nested: None,
        definitions: Vec::new(),
        keys: None,
    };
    let comp = CompInfo {
        id: 3,
        name: "comp".into(),
        width,
        height,
        pixel_aspect: 1.0,
        frame_rate: [when.at.scale, when.at.step.max(1) as u32],
        duration: l.out_point,
        background: l.comp_background,
        work_area: [0.0, l.out_point],
        display_start: 0.0,
        shutter: [180.0, -90.0],
        motion_blur: false,
        motion_blur_samples: 16,
        motion_blur_adaptive_limit: 128,
        frame_blending: false,
        draft_3d: false,
        hide_shy_layers: false,
        preserve_resolution: false,
        preserve_frame_rate: false,
        downsample: 1,
        label: 15,
        comment: String::new(),
        ..CompInfo::default()
    };
    let context = FrameContext {
        comp: Some(comp),
        ..FrameContext::default()
    };
    (vec![layer], context)
}

/// Time since `start`, for people.
fn seconds(start: std::time::Instant) -> String {
    format!("{:.2} s", start.elapsed().as_secs_f64())
}

/// A layer's sound for `try`: a hum of 220 Hz.
fn hum(ask: SoundAsk) -> Sound {
    let samples = ask.samples();
    let step = 220.0 * std::f64::consts::TAU / f64::from(ask.rate.max(1));
    let wave = (0..samples).map(|i| (i as f64 * step).sin() as f32 * 0.5);
    Sound {
        ask,
        samples,
        pcm: Pcm(wave.flat_map(|v| [v, v]).collect()),
    }
}

/// How long `try` lets an effect work on a frame it cancels.
const WORKING: std::time::Duration = std::time::Duration::from_secs(20);

/// How long `try` waits for an effect's setdowns.
const SETDOWN: std::time::Duration = std::time::Duration::from_secs(5);

/// The effects BAE finds in AE's plug-in folders.
fn scan_cli() -> u8 {
    let folders = bae_aex_host::scan::ae_folders();
    let bae_aex_host::scan::Found {
        effects: found,
        others,
        skipped,
        unread,
        general,
    } = bae_aex_host::scan::scan(&folders);
    for f in &folders {
        println!("folder {}", f.display());
    }
    for e in &found {
        let d = &e.descriptor;
        // The enums are u32 on macOS, i32 on Windows.
        let flags2 = i64::from(d.declared_flags.flags2);
        let gpu = match (
            flags2 & after_effects_sys::PF_OutFlag2_SUPPORTS_GPU_RENDER_F32 as i64 != 0,
            flags2 & after_effects_sys::PF_OutFlag2_SUPPORTS_DIRECTX_RENDERING as i64 != 0,
        ) {
            (true, true) => " | GPU, DirectX",
            (true, false) => " | GPU",
            _ => "",
        };
        println!(
            "{} | {} | {} | {}#{}{gpu}",
            d.match_name.as_str(),
            d.name,
            d.category,
            e.path.display(),
            e.effect
        );
    }
    for e in &others {
        let name = e.descriptor.match_name.as_str();
        println!("another {name} {}", e.path.display());
    }
    for (f, _) in &unread {
        println!("says itself {}", f.display());
    }
    for f in &general {
        println!("general plug-in {}", f.display());
    }
    for s in &skipped {
        println!("skipped {s}");
    }
    0
}

/// The loaded effect, its instances and the frame memory.
#[derive(Default)]
struct State {
    module: Option<Module>,
    instances: HashMap<u64, Instance>,
    kept: AllKept,
    shm: Option<Mapping>,
    /// Those of the comp the request is about.
    layers: Option<std::sync::Arc<[CompLayer]>>,
}

/// What the plug-in keeps of each instance, which BAE sends once.
#[derive(Default)]
struct AllKept(HashMap<u64, Kept>);

impl AllKept {
    /// `sent` about `instance`, with its data.
    fn of(&mut self, instance: u64, sent: Kept) -> &Kept {
        let has = self.0.entry(instance).or_default();
        if has.id != sent.id {
            *has = sent;
        }
        has
    }
}

impl State {
    /// The loaded effect and instance `id` (set up on first use, on the
    /// layer of `when`, and again when what the plug-in keeps of it is
    /// another).
    fn instance(
        &mut self,
        id: u64,
        when: &When,
        input: [i32; 2],
        kept: Kept,
        around: Around<'_>,
    ) -> Result<(&Module, &mut Instance), bae_aex_runner::host::Error> {
        let kept = self.kept.of(id, kept);
        let none = || bae_aex_runner::host::Error::Load("no effect loaded".into());
        let module = self.module.as_ref().ok_or_else(none)?;
        if let Some(old) = self.instances.remove(&id) {
            if old.kept == kept.id {
                return Ok((module, self.instances.entry(id).or_insert(old)));
            }
            module.forget(old);
        }
        let instance = module.render_instance_in(id, when, input, kept, Some(around))?;
        let instance = self.instances.entry(id).or_insert(instance);
        Ok((module, instance))
    }

    fn handle(&mut self, request: Request) -> Reply {
        match request {
            Request::Describe { plugin } => match describe(&plugin) {
                Ok(e) => Reply::Described(e),
                Err(e) => Reply::Failed(e),
            },
            Request::Load { plugin, effect } => match Module::load(&plugin, effect as usize) {
                Ok(m) => {
                    let reply = Reply::Loaded(info(&m));
                    self.module = Some(m);
                    reply
                }
                Err(e) => Reply::Failed(e.to_string()),
            },
            Request::Dialog { .. } | Request::DialogPixels { .. } | Request::Picked(_) => {
                Reply::Failed("unexpected dialog request".into())
            }
            Request::Answer(_) => Reply::Failed("an answer to no question".into()),
            Request::Render {
                instance,
                at,
                mut values,
                mut frame,
                others,
                shm,
                comp: _,
                mut context,
            } => {
                // AE's layer pixels: from the layer's corner.
                let c = layer_corner(&frame.layer, frame.scale);
                let from_corner = |o: [i32; 2]| [o[0] - c[0], o[1] - c[1]];
                to_layer_corner(&mut frame, &mut values, &mut context, c);
                if let Some(spec) = shm {
                    match spec.open() {
                        Ok(m) => self.shm = Some(m),
                        Err(e) => return Reply::Failed(format!("cannot map frame memory: {e}")),
                    }
                }
                let Some(comp) = self.layers.take() else {
                    return Reply::NeedsList;
                };
                let mut shm = match self.shm.take() {
                    Some(m) => m,
                    None => return Reply::Failed("no frame memory".into()),
                };
                let layout = FrameLayout::new(&frame, &others);
                let reply = if shm.len() < layout.len {
                    Reply::Failed("the frame does not fit the frame memory".into())
                } else {
                    let mut regions = regions(&mut shm, &layout).into_iter();
                    let input = regions.next().unwrap();
                    let mut input = World {
                        width: frame.width,
                        height: frame.height,
                        depth: frame.depth,
                        origin: from_corner(frame.origin),
                        pixels: input,
                    };
                    let mut other_worlds = Vec::with_capacity(others.len());
                    let mut renders = Vec::new();
                    for o in &others {
                        let pixels = regions.next().unwrap();
                        // Its own layer at other times is in its pixels;
                        // other layers keep theirs.
                        let own = o.render.is_none() && o.param == 0;
                        let world = World {
                            width: o.width,
                            height: o.height,
                            depth: frame.depth,
                            origin: if own { from_corner(o.origin) } else { o.origin },
                            pixels,
                        };
                        match o.render {
                            Some(r) => renders.push((r, world)),
                            None => other_worlds.push((o.param, o.at, world)),
                        }
                    }
                    let o = frame.output;
                    let mut output = World {
                        width: o.width(),
                        height: o.height(),
                        depth: frame.depth,
                        origin: from_corner([o.left, o.top]),
                        pixels: regions.next().unwrap(),
                    };
                    let when = When {
                        at,
                        scale: frame.scale,
                        layer: frame.layer,
                        linear: frame.linear,
                        asked: frame.asked.map(|a| moved(a, [-c[0], -c[1]])),
                    };
                    let began = bae_aex_runner::timing_on().then(std::time::Instant::now);
                    let size = [frame.width as i32, frame.height as i32];
                    let kept = std::mem::take(&mut context.kept);
                    let around = Around {
                        values: &values,
                        comp: &comp,
                        context: &context,
                        depth: frame.depth,
                    };
                    let rendered = match self
                        .instance(instance, &when, size, kept, around)
                        .and_then(|(module, instance)| {
                            module.render(
                                instance,
                                &when,
                                &values,
                                &mut input,
                                &mut other_worlds,
                                &mut renders,
                                &comp,
                                &context,
                                &mut output,
                            )?;
                            Ok((
                                instance.take_asked_values(),
                                instance.take_unheard(),
                                instance.take_moments(),
                            ))
                        }) {
                        Ok((asked, unheard, moments))
                            if asked.is_empty() && unheard.is_empty() && moments.is_empty() =>
                        {
                            Reply::Rendered
                        }
                        Ok((asked, unheard, moments)) => {
                            Reply::RenderedAsking(asked, unheard, moments)
                        }
                        Err(e) => failure(e),
                    };
                    if let Some(began) = began {
                        eprintln!(
                            "bae-aex-runner timing: render request {:.2} ms",
                            began.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    rendered
                };
                self.shm = Some(shm);
                reply
            }
            Request::Bounds {
                instance,
                at,
                mut values,
                mut frame,
                comp: _,
                mut context,
            } => {
                let Some(comp) = self.layers.take() else {
                    return Reply::NeedsList;
                };
                // AE's layer pixels: from the layer's corner, and back.
                let c = layer_corner(&frame.layer, frame.scale);
                to_layer_corner(&mut frame, &mut values, &mut context, c);
                let input = moved(
                    Rect {
                        left: frame.origin[0],
                        top: frame.origin[1],
                        right: frame.origin[0] + frame.width as i32,
                        bottom: frame.origin[1] + frame.height as i32,
                    },
                    [-c[0], -c[1]],
                );
                let when = When {
                    at,
                    scale: frame.scale,
                    layer: frame.layer,
                    linear: frame.linear,
                    asked: frame.asked.map(|a| moved(a, [-c[0], -c[1]])),
                };
                let size = [frame.width as i32, frame.height as i32];
                let kept = std::mem::take(&mut context.kept);
                let around = Around {
                    values: &values,
                    comp: &comp,
                    context: &context,
                    depth: frame.depth,
                };
                match self.instance(instance, &when, size, kept, around).and_then(
                    |(module, instance)| {
                        module.bounds(
                            instance,
                            &when,
                            &values,
                            input,
                            // An empty output asks for all it can make.
                            (frame.output.width() > 0 && frame.output.height() > 0)
                                .then_some(moved(frame.output, [-c[0], -c[1]])),
                            frame.depth,
                            &comp,
                            &context,
                        )
                    },
                ) {
                    Ok(mut r) => {
                        r.bounds = moved(r.bounds, c);
                        r.input = r.input.map(|i| moved(i, c));
                        Reply::Bounds(r)
                    }
                    Err(e) => failure(e),
                }
            }
            Request::Idle { .. } | Request::ScriptDone { .. } => {
                Reply::Failed("idle time is served by the runner's loop".into())
            }
            Request::Forget { instance } => {
                self.kept.0.remove(&instance);
                if let (Some(module), Some(i)) =
                    (self.module.as_ref(), self.instances.remove(&instance))
                {
                    module.forget(i);
                }
                Reply::Done
            }
        }
    }
}

/// Dropped before the plug-ins are, whatever ends [`serve`].
struct SetDown;

impl Drop for SetDown {
    fn drop(&mut self) {
        bae_aex_runner::ending();
    }
}

impl Drop for State {
    fn drop(&mut self) {
        // Every instance's sequence setdown before the global setdown.
        if let Some(module) = self.module.as_ref() {
            for (_, i) in self.instances.drain() {
                module.forget(i);
            }
        }
    }
}

/// The input, other frames and output regions of the frame memory, in that
/// order, as `layout` places them.
fn regions<'a>(memory: &'a mut [u8], layout: &FrameLayout) -> Vec<&'a mut [u8]> {
    let mut out = Vec::with_capacity(layout.others.len() + 2);
    let mut rest = memory;
    let mut at = 0;
    for r in std::iter::once(&layout.input)
        .chain(&layout.others)
        .chain(std::iter::once(&layout.output))
    {
        let (_, tail) = rest.split_at_mut(r.start - at);
        let (region, tail) = tail.split_at_mut(r.len());
        out.push(region);
        rest = tail;
        at = r.end;
    }
    out
}

fn serve() -> u8 {
    let mut output = match protocol_output() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("bae-aex-runner: {e}");
            return 1;
        }
    };
    // Unix also carries the frame memory's descriptor on stdin: read exactly
    // the message, so a buffered read cannot take the descriptor's byte.
    #[cfg(unix)]
    let mut input = {
        use std::os::fd::AsFd;
        match io::stdin().as_fd().try_clone_to_owned() {
            Ok(fd) => File::from(fd),
            Err(_) => return 1,
        }
    };
    #[cfg(windows)]
    let mut input = {
        use std::os::windows::io::AsHandle;
        let Ok(handle) = io::stdin().as_handle().try_clone_to_owned() else {
            return 1;
        };
        std::fs::File::from(handle)
    };
    let mut state = State::default();
    // The effects that answered quiet questions, the last one last. They stay set up, as
    // in AE: a crash in one's GLOBAL_SETDOWN would take the others with it.
    let mut quiet: Vec<((std::path::PathBuf, u32), Module)> = Vec::new();
    let mut editors = Editors::default();
    let mut kept = AllKept::default();
    let _last = SetDown;
    let mut turn = general::turn();
    if let (Ok(output), Ok(input)) = (output.try_clone(), input.try_clone()) {
        turn.through(output, input);
    }
    drop(turn);
    loop {
        let Ok(bytes) = read_message(&mut input) else {
            return 0;
        };
        general::turn().works(true);
        let mut request: Request = match serde_json::from_slice(&bytes) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("bae-aex-runner: bad request: {e}");
                return 1;
            }
        };
        match &mut request {
            Request::Render { comp, .. } | Request::Bounds { comp, .. } => {
                state.layers = bae_aex_runner::host::receive_list(comp);
            }
            Request::Dialog { dialog, .. } => {
                bae_aex_runner::host::receive_keys(&mut dialog.comp);
                bae_aex_runner::host::receive_effects(&mut dialog.comp);
            }
            _ => {}
        }
        let reply = match request {
            // Nothing to look at: the plug-in stays loaded for the next change.
            Request::Dialog {
                plugin,
                effect,
                mut dialog,
            } if dialog.action.is_quiet() => {
                let instance = dialog.instance;
                let sent = std::mem::take(&mut dialog.context.kept);
                dialog.context.kept = kept.of(instance, sent).clone();
                let key = (plugin, effect);
                if quiet.last().is_none_or(|(k, _)| *k != key) {
                    if let Some((_, module)) = quiet.last() {
                        module.close_all(std::mem::take(&mut editors));
                    }
                    let loaded = match quiet.iter().position(|(k, _)| *k == key) {
                        Some(i) => Ok(quiet.remove(i)),
                        None => Module::load(&key.0, effect as usize).map(|m| (key, m)),
                    };
                    match loaded {
                        Ok(module) => quiet.push(module),
                        Err(e) => {
                            let failed = send(&mut output, &failure(e)).is_err();
                            if failed {
                                return 0;
                            }
                            continue;
                        }
                    }
                }
                let (_, module) = quiet.last().expect("loaded above");
                let (Ok(pipe), Ok(answers)) = (output.try_clone(), input.try_clone()) else {
                    return 1;
                };
                let line = Arc::new(Mutex::new((pipe, answers)));
                let mut script = scripts_through(line.clone());
                let answer = bae_aex_runner::with_scripts(&mut script, || match dialog.action {
                    DialogAction::Event(event) => {
                        let pick = pick_through(line);
                        let frames = Asks::none().frames;
                        module.event(&mut editors, *dialog, event, Asks { frames, pick })
                    }
                    _ => module.answer(*dialog, Asks::none()),
                });
                match answer {
                    Ok(mut r) => {
                        r.again = bae_aex_runner::host::wants_frames_again();
                        if let Some(KeptData(data)) = r.kept.clone() {
                            kept.0.insert(instance, Kept::new(data));
                        }
                        Reply::Dialog(r)
                    }
                    Err(e) => failure(e),
                }
            }
            // An editor owns its runner until the window closes. Some plug-ins
            // request source frames on another thread during their modal loop.
            Request::Dialog {
                plugin,
                effect,
                dialog,
            } => {
                let Ok(pipe) = output.try_clone() else {
                    return 1;
                };
                let line = Arc::new(Mutex::new((pipe, input)));
                let pick = pick_through(line.clone());
                let mut script = scripts_through(line.clone());
                let mut mapping: Option<Mapping> = None;
                let frames = move |at, scale| {
                    let mut line = line.lock().ok()?;
                    let _turn = general::turn();
                    let (pipe, input) = &mut *line;
                    write_message(pipe, &Reply::DialogFrame(at, scale)).ok()?;
                    let bytes = read_message(input).ok()?;
                    let Request::DialogPixels { size: [w, h], shm } =
                        serde_json::from_slice(&bytes).ok()?
                    else {
                        return None;
                    };
                    if let Some(spec) = shm {
                        mapping = Some(spec.open().ok()?);
                    }
                    let len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
                    if len == 0 {
                        return None;
                    }
                    Some(([w, h], mapping.as_ref()?.get(..len)?.to_vec()))
                };
                let asks = Asks {
                    frames: Box::new(frames),
                    pick,
                };
                let module = match Module::for_dialog(&plugin, effect as usize, dialog.owner) {
                    Ok(module) => module,
                    Err(e) => return u8::from(send(&mut output, &failure(e)).is_err()),
                };
                let answer =
                    bae_aex_runner::with_scripts(&mut script, || module.answer(*dialog, asks));
                let reply = match answer {
                    Ok(mut r) => {
                        r.again = bae_aex_runner::host::wants_frames_again();
                        Reply::Dialog(r)
                    }
                    Err(e) => failure(e),
                };
                // Before the plug-in is set down: when it crashes in that, what the user
                // did in its window is not lost.
                let written = send(&mut output, &reply);
                bae_aex_runner::ending();
                return u8::from(written.is_err());
            }
            // Scripts the idle hooks run go to BAE and back meanwhile.
            Request::Idle { active_comp, stamp } => {
                let mut script = |source: &str| run_in_bae(&mut output, &mut input, source);
                bae_aex_runner::idle(active_comp, stamp, &mut script);
                match bae_aex_runner::wants_idle_time() {
                    true => Reply::IdleAgain,
                    false => Reply::Done,
                }
            }
            request => state.handle(request),
        };
        if send(&mut output, &reply).is_err() {
            return 0;
        }
    }
}

/// Writes the reply to a request: what the plug-in's threads ask BAE after it goes
/// unanswered.
fn send(output: &mut impl io::Write, reply: &Reply) -> io::Result<()> {
    let mut turn = general::turn();
    turn.works(false);
    write_message(output, reply)
}

/// Has BAE run `source`: its result as text, or its error.
fn run_in_bae(
    output: &mut impl io::Write,
    input: &mut impl io::Read,
    source: &str,
) -> Result<String, String> {
    let ask = Reply::Script {
        source: source.to_owned(),
    };
    let _turn = general::turn();
    write_message(output, &ask).map_err(|e| e.to_string())?;
    let bytes = read_message(input).map_err(|e| e.to_string())?;
    match serde_json::from_slice::<Request>(&bytes) {
        Ok(Request::ScriptDone { result, stamp }) => {
            bae_aex_runner::set_idle_stamp(stamp);
            result
        }
        Ok(_) => Err("BAE answered a script with another request".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// [`run_in_bae`] over the pipes requests come through.
fn scripts_through(
    line: Arc<Mutex<(impl io::Write, impl io::Read)>>,
) -> impl FnMut(&str) -> Result<String, String> {
    move |source| {
        let mut line = line.lock().map_err(|e| e.to_string())?;
        let (output, input) = &mut *line;
        run_in_bae(output, input, source)
    }
}

/// Asks BAE for a colour the user picks, over the pipes requests come through.
fn pick_through(
    line: Arc<
        Mutex<(
            impl io::Write + Send + 'static,
            impl io::Read + Send + 'static,
        )>,
    >,
) -> Pick {
    Box::new(move |title, color| {
        let mut line = line.lock().ok()?;
        let (pipe, input) = &mut *line;
        let title = title.to_owned();
        let _turn = general::turn();
        write_message(pipe, &Reply::PickColor { title, color }).ok()?;
        match serde_json::from_slice(&read_message(input).ok()?).ok()? {
            Request::Picked(color) => color,
            _ => None,
        }
    })
}

/// `r` moved by `by` pixels.
fn moved(r: Rect, by: [i32; 2]) -> Rect {
    Rect {
        left: r.left + by[0],
        top: r.top + by[1],
        right: r.right + by[0],
        bottom: r.bottom + by[1],
    }
}

/// What a frame tells the plug-in about its layer, from the layer's corner
/// `c` (render-scale pixels) as AE has it: its points now and at its
/// keyframes, its masks and its transform to the world. The worlds and
/// rects move where they are made.
fn to_layer_corner(
    frame: &mut bae_aex_host::ipc::Frame,
    values: &mut [ParamValue],
    context: &mut FrameContext,
    c: [i32; 2],
) {
    let by = [-f64::from(c[0]), -f64::from(c[1])];
    for v in values.iter_mut() {
        moved_point(v, by);
    }
    for p in &mut context.animation.params {
        for (_, value) in &mut p.samples {
            moved_point(value, by);
        }
    }
    for key in context
        .animation
        .params
        .iter_mut()
        .flat_map(|p| p.keys.iter_mut())
    {
        moved_point(&mut key.value, by);
    }
    // Masks are in full-resolution pixels.
    let [x, y] = [frame.layer.bounds[0], frame.layer.bounds[1]];
    if x.is_finite() && y.is_finite() {
        for m in &mut context.masks {
            for v in &mut m.vertices {
                v[0] -= x;
                v[1] -= y;
            }
        }
    }
    corner_to_world(&mut frame.layer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_aex_host::ipc::{IDENTITY, LayerInfo, LayerKind};

    fn text_layer() -> LayerInfo {
        LayerInfo {
            start: 0.0,
            in_point: 0.0,
            out_point: 10.0,
            stretch: 1.0,
            draft: false,
            pixel_aspect: 1.0,
            duration: 10.0,
            adjustment: false,
            three_d: false,
            solid: false,
            // A 512 × 385 text layer around its anchor.
            bounds: [-256.0, -384.0, 256.0, 1.0],
            comp_background: [0.0; 3],
            to_world: Some(IDENTITY),
            kind: LayerKind::Text,
            id: 1,
        }
    }

    /// AE's layer pixels start at the layer's corner: a 512 × 385 text
    /// layer's input is {0, 0, 512, 385} (BAE's {-256, -384, 256, 1}),
    /// at half resolution too; a point and the transform move with it, and
    /// what the plug-in says moves back.
    #[test]
    fn smartfx_rects_are_from_the_layer_corner() {
        let layer = text_layer();
        assert_eq!(layer_corner(&layer, 1.0), [-256, -384]);
        assert_eq!(layer_corner(&layer, 0.5), [-128, -192]);
        let footage = LayerInfo {
            bounds: [0.0, 0.0, 640.0, 360.0],
            ..text_layer()
        };
        assert_eq!(layer_corner(&footage, 1.0), [0, 0]);
        let c = layer_corner(&layer, 1.0);
        let bae = Rect {
            left: -256,
            top: -384,
            right: 256,
            bottom: 1,
        };
        let ae = moved(bae, [-c[0], -c[1]]);
        assert_eq!((ae.left, ae.top, ae.right, ae.bottom), (0, 0, 512, 385));
        assert_eq!(moved(ae, c), bae);
        let mut point = ParamValue::Point([0.0, -192.0]);
        moved_point(&mut point, [256.0, 384.0]);
        assert_eq!(point, ParamValue::Point([256.0, 192.0]));
        // The corner's pixel (0, 0) is the layer's (-256, -384) in the world.
        let mut placed = text_layer();
        corner_to_world(&mut placed);
        let m = placed.to_world.unwrap();
        assert_eq!((m[3][0], m[3][1]), (-256.0, -384.0));
    }
}
