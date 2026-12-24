//! The RAM preview of what is not on screen, the comp at another resolution
//! and other comps: there again when it is shown again (AE 26.2), never out
//! of date, and the first to go when memory is short.

use crate::playback::PlaybackPreview;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{FrameRate, PrimPath, TimeRange, Value};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const FRAMES: i64 = 12;
const RATE: FrameRate = FrameRate::FPS_30;
const W: u32 = 64;
const H: u32 = 32;
/// A frame at Full.
const BYTES: u64 = W as u64 * H as u64 * 4;

/// A comp and the resolution (1: Full, 2: Half) it is shown at.
type View<'a> = (&'a PrimPath, u32);

struct Viewer {
    h: super::Harness,
    gpu: Arc<bae_gpu::GpuContext>,
    registry: Arc<ViewportTextureRegistry>,
    worker: PlaybackPreview,
    /// The display colors seen. All viewers share them: another test that
    /// changes them makes every frame of this one be drawn again.
    colors: std::collections::HashSet<u64>,
}

impl Viewer {
    fn new() -> Option<Self> {
        let gpu = bae_gpu::testing::shared_context()?;
        let mut h = super::Harness::new();
        let mut modules = bae_app::AppBuilder::new();
        modules.add_module(bae_effects::EffectsModule);
        let mut app = modules.build();
        bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
        h.resources
            .insert(crate::gpu_preview::PreviewEffects(app.registry()));
        h.resources
            .insert(crate::gpu_preview::PreviewSources(app.registry()));
        let registry = Arc::new(ViewportTextureRegistry::new());
        let worker = PlaybackPreview::new(gpu.clone(), registry.clone());
        worker.set_ram_budget(1 << 30);
        Some(Viewer {
            h,
            gpu,
            registry,
            worker,
            colors: Default::default(),
        })
    }

    /// Runs a command that makes something; its path.
    fn make(&mut self, id: &str, params: serde_json::Value) -> PrimPath {
        PrimPath::new(self.h.run(id, params)["path"].as_str().unwrap()).unwrap()
    }

    fn set(&mut self, path: &PrimPath, attr: &str, value: Value) {
        self.h.run(
            "attr.set",
            json!({"path": path, "attr": attr, "value": value}),
        );
    }

    /// A comp with a square that turns, another picture in every frame.
    fn comp(&mut self, name: &str, color: [f64; 4]) -> (PrimPath, PrimPath) {
        let duration = RATE.frame_to_time(FRAMES);
        let comp = self.make(
            "comp.create",
            json!({"name": name, "width": W, "height": H, "fps": 30, "duration": duration}),
        );
        let square = self.make(
            "layer.create",
            json!({"comp": comp, "kind": "solid", "color": color, "size": [20, 20]}),
        );
        self.h.run(
            "attr.set_expression",
            json!({"path": square, "attr": "transform:rotation", "source": "time * 200"}),
        );
        (comp, square)
    }

    fn poll(&mut self, (comp, step): View<'_>, frame: i64) -> bool {
        self.colors.insert(crate::display_color::current().0);
        for e in self.registry.snapshot() {
            if e.texture.is_some() {
                self.registry.set_display_handle(e.id, Some(e.id.raw()));
            }
        }
        let time = RATE.frame_to_time(frame);
        let shown = self.worker.poll(
            &self.h.stage,
            &self.h.resources,
            comp,
            time,
            RATE,
            TimeRange::new(time, RATE.frame_to_time(frame + 1)),
            false,
            0,
            [step; 2],
            false,
            &self.h.ctx,
        );
        shown.is_some_and(|(_, actual, _)| actual == time)
    }

    /// The first picture shown of a frame, whatever is still being done.
    fn picture(&mut self, view: View<'_>, frame: i64) -> Vec<u8> {
        let mut patience = super::Patience::new(self.worker.debug_state());
        while !self.poll(view, frame) {
            patience.check(self.worker.debug_state(), format_args!("frame {frame}"));
            std::thread::sleep(Duration::from_millis(1));
        }
        let texture = self.worker.shown_texture().unwrap().texture;
        let image = bae_gpu::transfer::read_texture(&self.gpu, &texture).unwrap();
        (0..image.height)
            .flat_map(|y| image.row(y).to_vec())
            .collect()
    }

    /// Shows `view` until the green bar is whole; how many frames had to be
    /// drawn for it.
    fn fill(&mut self, view: View<'_>) -> u64 {
        let before = self.worker.frames_rendered();
        let start = || crate::session::CachePass {
            first: 0,
            next: 0,
            step: 1,
            base: 0,
            frames: FRAMES,
        };
        let mut pass = start();
        let mut patience = super::Patience::new(String::new());
        loop {
            self.poll(view, 0);
            if let Some(report) = self.worker.fill_cache(&mut pass, RATE, 1) {
                if report.reason == crate::session::CacheEnd::Complete {
                    return self.worker.frames_rendered() - before;
                }
                pass = start();
            }
            patience.check(self.worker.debug_state(), format_args!("{}", pass.next));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// A viewer that has seen nothing yet takes its place, and the other way
    /// round.
    fn swap(&mut self, other: &mut PlaybackPreview) {
        std::mem::swap(&mut self.worker, other);
    }

    /// Every one of `views` shows what a viewer that never saw another
    /// version of the project shows; how many frames each had to draw.
    fn check(&mut self, views: &[View<'_>], what: &str) -> Vec<u64> {
        let mut new = PlaybackPreview::new(self.gpu.clone(), self.registry.clone());
        new.set_ram_budget(1 << 30);
        let mut drawn = Vec::new();
        for &view in views {
            // The first look comes before anything had the time to be done.
            let some = [5, 0, FRAMES - 1];
            let before = self.worker.frames_rendered();
            let seen = some.map(|frame| self.picture(view, frame));
            self.fill(view);
            drawn.push(self.worker.frames_rendered() - before);
            self.swap(&mut new);
            let want = some.map(|frame| self.picture(view, frame));
            self.swap(&mut new);
            for ((frame, seen), want) in some.iter().zip(&seen).zip(&want) {
                assert!(seen == want, "{what}: frame {frame} of {view:?}");
            }
        }
        drawn
    }
}

/// Full, Half and Full again, another comp and back: every frame is still
/// there, none is drawn again.
#[test]
fn frames_of_other_resolutions_and_comps_are_still_there() {
    let Some(mut v) = Viewer::new() else {
        return;
    };
    let (a, _) = v.comp("A", [1., 0., 0., 1.]);
    let (b, _) = v.comp("B", [0., 1., 0., 1.]);
    let views = [(&a, 1), (&a, 2), (&b, 1), (&a, 3)];
    let pictures: Vec<_> = views
        .iter()
        .map(|&view| {
            v.fill(view);
            v.picture(view, 7)
        })
        .collect();
    let drawn = v.worker.frames_rendered();
    for _ in 0..3 {
        for (&view, picture) in views.iter().zip(&pictures) {
            v.poll(view, 7);
            if v.colors.len() == 1 {
                // At once: the green bar.
                assert_eq!(v.worker.cached_runs(), (FRAMES as usize, 1));
                assert_eq!(v.worker.kept_views().len(), views.len() - 1);
            }
            assert!(v.picture(view, 7) == *picture, "{view:?}");
        }
    }
    if v.colors.len() == 1 {
        assert_eq!(v.worker.frames_rendered(), drawn);
    }
    // Edit ▸ Purge: all of them.
    v.worker.purge();
    assert_eq!((v.worker.kept_views().len(), v.worker.ram_bytes()), (0, 0));
}

fn grey(file: &Path, grey: u8) {
    let out = std::fs::File::create(file).unwrap();
    let mut png = png::Encoder::new(out, 16, 16);
    png.set_color(png::ColorType::Rgb);
    let mut png = png.write_header().unwrap();
    png.write_image_data(&[grey; 16 * 16 * 3]).unwrap();
}

/// Every kind of edit reaches the frames of every resolution and comp: none
/// shows a picture from before it, and those it does not touch stay.
#[test]
fn an_edit_reaches_the_frames_that_are_not_on_screen() {
    let Some(mut v) = Viewer::new() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("grey.png");
    grey(&file, 60);
    let info = bae_media::MediaFormats::builtin()
        .find(&file)
        .and_then(|f| f.open(&file))
        .unwrap();
    let attrs: serde_json::Map<String, serde_json::Value> = info
        .info()
        .asset_attributes()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), serde_json::to_value(v).unwrap()))
        .collect();
    v.h.run(
        "item.import",
        json!({"files": [{"path": file.to_string_lossy(), "attrs": attrs}]}),
    );
    let assets = PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap();
    let asset = v.h.stage.children(&assets)[0].clone();

    let (a, square) = v.comp("A", [0.8, 0.3, 0.2, 1.]);
    let (b, turning) = v.comp("B", [0.2, 0.8, 0.3, 1.]);
    for path in [&b, &turning] {
        v.set(path, "motion_blur", Value::Bool(true));
    }
    let (outer, _) = v.comp("Outer", [0.1, 0.1, 0.9, 1.]);
    v.h.run(
        "layer.create",
        json!({"comp": outer, "kind": "pre_comp", "source": a}),
    );
    let effect = v.h.run(
        "effect.apply",
        json!({"layers": [square], "match_name": "ADBE Exposure2"}),
    )["effects"][0]
        .clone();
    let effect = PrimPath::new(effect.as_str().unwrap()).unwrap();
    let footage = v.make(
        "layer.create",
        json!({"comp": a, "kind": "footage", "source": asset}),
    );
    v.set(&footage, "transform:position", Value::Vec3([8., 8., 0.]));

    let views = [(&a, 1), (&a, 2), (&outer, 1), (&b, 1), (&b, 2)];
    v.check(&views, "at first");
    // The frames each edit changes, in A, Outer and B.
    let at = |frame| Value::Time(RATE.frame_to_time(frame));
    type Edit<'a> = Box<dyn Fn(&mut Viewer) + 'a>;
    let run = |id: &'static str, params: serde_json::Value| -> Edit<'_> {
        Box::new(move |v| {
            v.h.run(id, params.clone());
        })
    };
    let set = |path: &PrimPath, attr: &'static str, value: Value| -> Edit<'_> {
        let path = path.clone();
        Box::new(move |v| v.set(&path, attr, value.clone()))
    };
    let opacity = |value| set(&square, "transform:opacity", Value::Float(value));
    let all = FRAMES as u64;
    let edits: Vec<(&str, Edit<'_>, [u64; 2])> = vec![
        ("a layer", opacity(40.), [all, 0]),
        (
            "undo",
            Box::new(|v| {
                let author = v.h.author.clone();
                assert!(v.h.stage.undo(&author).is_some());
            }),
            [all, 0],
        ),
        (
            "an effect",
            set(&effect, "param:0003", Value::Float(1.)),
            [all, 0],
        ),
        ("a cut", set(&footage, "out_point", at(4)), [all - 4, 0]),
        (
            "a new layer",
            run(
                "layer.create",
                json!({"comp": a, "kind": "solid", "color": [1, 1, 1, 1], "size": [9, 9]}),
            ),
            [all, 0],
        ),
        (
            "the footage file",
            Box::new(|v| {
                grey(&file, 200);
                // The viewers look at the files every few seconds.
                std::thread::sleep(Duration::from_millis(4100));
                v.poll((&b, 1), 0);
                std::thread::sleep(Duration::from_millis(300));
            }),
            [all, all],
        ),
        (
            "the color depth",
            run("project.set_settings", json!({"bit_depth": "16"})),
            [all, all],
        ),
        (
            "the working space",
            run(
                "project.set_settings",
                json!({"working_space": "ProPhoto RGB", "linearize": true}),
            ),
            [all, all],
        ),
        (
            "the frame size",
            run("comp.set_settings", json!({"comp": a, "width": 80})),
            [all, 0],
        ),
        (
            "the shutter",
            run(
                "comp.set_settings",
                json!({"comp": b, "shutter_angle": 300}),
            ),
            [0, all],
        ),
        (
            "a layer that goes",
            {
                let layers = [square.clone()];
                run("layer.delete", json!({"layers": layers}))
            },
            [all, 0],
        ),
    ];
    for (what, edit, [in_a, in_b]) in edits {
        v.colors.clear();
        edit(&mut v);
        let drawn = v.check(&views, what);
        eprintln!("{what}: {drawn:?} of {FRAMES} drawn again");
        if v.colors.len() == 1 {
            let most = [in_a, in_a, in_a, in_b, in_b];
            // (The frame on screen can be drawn twice.)
            let few = drawn.iter().zip(most).all(|(&n, most)| n <= most + 1);
            assert!(few, "{what}: {drawn:?} drawn again, {most:?} changed");
        }
    }
}

/// More edits than the project keeps a list of, and another project: nothing
/// old is shown.
#[test]
fn frames_from_before_what_is_not_known_any_more_go() {
    let Some(mut v) = Viewer::new() else {
        return;
    };
    let (a, square) = v.comp("A", [1., 0., 0., 1.]);
    let (b, _) = v.comp("B", [0., 1., 0., 1.]);
    let views = [(&a, 1), (&b, 1)];
    v.check(&views, "at first");
    for n in 0..200 {
        v.set(
            &square,
            "transform:opacity",
            Value::Float(f64::from(n % 90)),
        );
    }
    v.check(&views, "200 edits");
    // Another project with the same comps and layers in other colors.
    v.h.stage = bae_model::Stage::new();
    let again = [
        v.comp("A", [0., 0., 1., 1.]).0,
        v.comp("B", [1., 1., 0., 1.]).0,
    ];
    assert_eq!(again, [a.clone(), b.clone()]);
    v.check(&views, "another project");
}

/// With no room for all, those not on screen go, the least recently shown
/// first; the comp on screen keeps its own. All of them together stay
/// within the budget.
#[test]
fn what_is_not_on_screen_makes_room() {
    let Some(mut v) = Viewer::new() else {
        return;
    };
    let (a, _) = v.comp("A", [1., 0., 0., 1.]);
    let (b, _) = v.comp("B", [0., 1., 0., 1.]);
    let (c, _) = v.comp("C", [0., 0., 1., 1.]);
    let room = |frames: i64| frames as u64 * BYTES;
    v.worker.set_ram_budget(room(FRAMES * 2 + 5));
    for view in [(&a, 1), (&b, 1), (&c, 1)] {
        v.fill(view);
        assert!(v.worker.ram_bytes_of_all() <= room(FRAMES * 2 + 5));
    }
    if v.colors.len() > 1 {
        return;
    }
    let kept = |v: &Viewer| -> Vec<(PrimPath, usize)> {
        let views = v.worker.kept_views().into_iter();
        views.map(|(comp, _, frames)| (comp, frames)).collect()
    };
    assert_eq!(kept(&v), [(a.clone(), 5), (b.clone(), FRAMES as usize)]);
    // Back to A: the five are used, the rest takes C's place no more than it
    // must: B was shown before it.
    assert_eq!(v.fill((&a, 1)), FRAMES as u64 - 5);
    assert_eq!(kept(&v), [(b.clone(), 5), (c.clone(), FRAMES as usize)]);

    // The system needs memory: B's, C's, then what A has left of its own.
    let mut shrink = |frames: i64, kept_in_a: i64, others: usize| {
        v.worker.set_ram_budget(room(frames));
        let mut patience = super::Patience::new(0);
        v.poll((&a, 1), 0);
        while v.worker.ram_bytes_of_all() > room(frames) {
            patience.check(v.worker.ram_bytes_of_all(), "the smaller budget");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(v.worker.ram_bytes(), room(kept_in_a), "{frames} frames");
        assert_eq!(v.worker.kept_views().len(), others, "{frames} frames");
    };
    shrink(FRAMES + 3, FRAMES, 1);
    shrink(FRAMES, FRAMES, 0);
    shrink(4, 4, 0);
}

/// While the render queue shows its own picture the preview rests: it keeps
/// what it has, here and at another resolution, and goes with a smaller budget.
#[test]
fn a_preview_that_rests_keeps_its_frames_within_the_budget() {
    let Some(mut v) = Viewer::new() else {
        return;
    };
    let (a, _) = v.comp("A", [1., 0., 0., 1.]);
    v.fill((&a, 2));
    v.fill((&a, 1));
    let all = v.worker.ram_bytes_of_all();
    let rest = |v: &mut Viewer| {
        for _ in 0..20 {
            v.worker.rest(&v.h.resources);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    rest(&mut v);
    assert!(!v.worker.asks());
    assert_eq!(v.worker.ram_bytes_of_all(), all);
    if v.colors.len() == 1 {
        assert_eq!([v.fill((&a, 1)), v.fill((&a, 2)), v.fill((&a, 1))], [0; 3]);
    }

    let half = v.worker.ram_bytes() / 2;
    v.worker.set_ram_budget(half);
    let mut patience = super::Patience::new(0);
    while v.worker.ram_bytes_of_all() > half {
        rest(&mut v);
        patience.check(v.worker.ram_bytes_of_all(), "the smaller budget");
    }
    assert_eq!(v.worker.ram_bytes(), half);
    assert!(v.worker.kept_views().is_empty());
}

/// BAE is behind another program that takes the memory: nobody asks for a
/// frame, and what is not on screen goes all the same.
#[test]
fn memory_goes_back_while_the_interface_rests() {
    const GIB: u64 = 1 << 30;
    let Some(mut v) = Viewer::new() else {
        return;
    };
    let (a, _) = v.comp("A", [1., 0., 0., 1.]);
    let memory = |v: &Viewer, free: u64, short, at| {
        let at = Duration::from_secs(at);
        v.worker.simulate_memory(16 * GIB, free, short, at);
    };
    v.worker.set_ram_budget(0);
    memory(&v, 9 * GIB, false, 0);
    // Three GiB at each resolution, as the budget counts them. (Once none is
    // being drawn: it would take the place of one of these.)
    let half = |v: &Viewer| {
        let times = (0..FRAMES).map(|i| RATE.frame_to_time(i));
        v.worker
            .stuff(times, 1, 3 * GIB / FRAMES as u64, |_| vec![]);
    };
    for resolution in [1, 2] {
        v.fill((&a, resolution));
        half(&v);
    }
    let all = v.worker.ram_bytes_of_all();
    assert_eq!(all, 6 * GIB);

    // Half a GiB is left: it gives a GiB and a half back, at once when it sees
    // that.
    memory(&v, GIB / 2, true, 9);
    let since = std::time::Instant::now();
    let mut patience = super::Patience::new(0);
    while v.worker.ram_bytes_of_all() > all - 3 * GIB / 2 {
        patience.check(v.worker.ram_bytes_of_all(), "the memory back");
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("given back after {:?}", since.elapsed());
    assert_eq!(v.worker.ram_bytes(), 3 * GIB, "what is on screen stays");
    assert_eq!(v.worker.kept_views()[0].2, FRAMES as usize / 2);
}

/// How long the interface waits for the cache with an hour of frames in it:
/// leaving a resolution and coming back, an edit, a smaller budget while it
/// plays and at rest, a purge.
#[test]
#[ignore = "timing"]
fn an_hour_of_frames_does_not_hold_the_interface_up() {
    let Some(mut v) = Viewer::new() else {
        return;
    };
    const COUNT: i64 = 100_000;
    v.worker.set_ram_budget(1 << 40);
    let (a, square) = v.comp("A", [1., 0., 0., 1.]);
    v.picture((&a, 1), 0);
    let deps = |time| {
        let of = |path: &PrimPath| bae_render::Dependency {
            path: path.clone(),
            time,
        };
        vec![of(&a), of(&square)]
    };
    let stuff = |v: &Viewer| {
        let times = (0..COUNT).map(|n| RATE.frame_to_time(n));
        v.worker.stuff(times, 1, 1000, deps);
    };
    // The longest of the next looks, while the rest is done.
    let looks = |v: &mut Viewer, step: u32, what: &str| {
        let (mut first, mut longest) = (None, Duration::ZERO);
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_millis(400) {
            let look = std::time::Instant::now();
            v.poll((&a, step), 0);
            let took = look.elapsed();
            first.get_or_insert(took);
            longest = longest.max(took);
            std::thread::sleep(Duration::from_micros(500));
        }
        let first = first.unwrap();
        eprintln!("{what}: {first:?} at first, {longest:?} at most");
        assert!(longest < Duration::from_millis(20), "{what}");
    };
    looks(&mut v, 1, "nothing in it");
    stuff(&v);
    looks(&mut v, 1, "full");
    looks(&mut v, 2, "Half");
    looks(&mut v, 1, "Full again");
    v.set(&square, "transform:opacity", Value::Float(50.));
    looks(&mut v, 1, "an edit");
    v.worker.set_ram_budget(COUNT as u64 * 500);
    looks(&mut v, 1, "half the budget");
    looks(&mut v, 2, "Half");
    v.set(&square, "transform:opacity", Value::Float(60.));
    looks(&mut v, 2, "an edit that is for what is not on screen");
    v.worker.set_ram_budget(COUNT as u64 * 100);
    looks(&mut v, 2, "a tenth of the budget");
    v.worker.set_ram_budget(1 << 40);
    looks(&mut v, 1, "Full");
    stuff(&v);
    let start = std::time::Instant::now();
    v.worker.purge();
    eprintln!("purge: {:?}", start.elapsed());
    looks(&mut v, 1, "after it");
}

/// How long it takes the system to have 1.5 of 2 GB back, most of them of
/// another resolution, and how long the interface waits for it.
#[test]
#[ignore = "timing"]
fn memory_is_given_back_fast() {
    let Some(mut v) = Viewer::new() else {
        return;
    };
    const PIXELS: u32 = 1920 * 1080;
    const FRAME: u64 = PIXELS as u64 * 4;
    v.worker.set_ram_budget(250 * FRAME);
    let (a, _) = v.comp("A", [1., 0., 0., 1.]);
    for step in [1, 2] {
        v.picture((&a, step), 0);
        let times = (1..=125).map(|n| RATE.frame_to_time(n));
        v.worker.stuff(times, PIXELS, FRAME, |_| Vec::new());
    }
    std::thread::sleep(Duration::from_millis(200));
    let free = || bae_platform::memory::available_bytes().unwrap_or(0) >> 20;
    let before = free();
    v.worker.set_ram_budget(60 * FRAME);
    let start = std::time::Instant::now();
    v.poll((&a, 2), 0);
    let waited = start.elapsed();
    let done = || v.worker.ram_bytes_of_all() <= 60 * FRAME && PlaybackPreview::ram_freeing() == 0;
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(9), "still there");
        std::thread::sleep(Duration::from_micros(200));
    }
    eprintln!(
        "the system has {before} MiB free, {} after {:?}; the interface waited {waited:?}",
        free(),
        start.elapsed()
    );
    assert_eq!(v.worker.kept_views().len(), 0);
}
