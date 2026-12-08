//! How long the first and the second drag of a layer take to show it
//! moved, on a 4K comp with effects (the live renderer prepared in the
//! background once the project is open). Run explicitly, in release mode on
//! a hardware adapter, optionally with a movie under the layers:
//! `BAE_BENCH_VIDEO=<movie> cargo test --release -p bae-ui-motion first_drag -- --ignored --nocapture`.

use super::*;
use bae_app::AppBuilder;
use bae_gpu::{testing::shared_context, viewport::ViewportTextureRegistry};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(16);

fn register(registry: &ViewportTextureRegistry) {
    for slot in registry.snapshot() {
        if slot.texture.is_some() && slot.display_handle.is_none() {
            registry.set_display_handle(slot.id, Some(slot.id.raw()));
        }
    }
}

/// One viewer frame every 16 ms of wall time.
fn tick(h: &mut H, registry: &ViewportTextureRegistry, events: Vec<Event>) -> PanelRequests {
    tick_timed(h, registry, events).0
}

/// [`tick`], and how long the viewer's frame took.
fn tick_timed(
    h: &mut H,
    registry: &ViewportTextureRegistry,
    events: Vec<Event>,
) -> (PanelRequests, Duration) {
    let start = Instant::now();
    register(registry);
    let r = h.frame(events, Modifiers::NONE);
    let took = start.elapsed();
    std::thread::sleep(FRAME.saturating_sub(took));
    (r, took)
}

fn live_frames(h: &H) -> u64 {
    h.viewer.gpu.as_ref().map_or(0, |g| g.live_frames())
}

/// Press on the layer at comp `at`, move 4 pt a frame until the viewer shows
/// a live frame; the milliseconds from the first move and from egui's drag
/// start, and how far the pointer had gone.
fn drag(h: &mut H, registry: &ViewportTextureRegistry, at: (f64, f64)) -> (f64, f64, f32) {
    let from = h.screen(at.0, at.1);
    tick(h, registry, vec![Event::PointerMoved(from)]);
    tick(
        h,
        registry,
        vec![Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
    );
    let before = live_frames(h);
    let moved = Instant::now();
    let mut started = None;
    let mut to = from;
    let mut ui = Vec::new();
    for _ in 0..500 {
        to += vec2(4.0, 0.0);
        let (_, took) = tick_timed(h, registry, vec![Event::PointerMoved(to)]);
        ui.push(format!("{:.0}", took.as_secs_f64() * 1e3));
        if started.is_none() && h.viewer.select.busy() {
            started = Some(Instant::now());
        }
        if live_frames(h) != before {
            break;
        }
    }
    let shown = Instant::now();
    let r = tick(
        h,
        registry,
        vec![Event::PointerButton {
            pos: to,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
    h.apply(&r);
    println!("  UI frames (ms): {}", ui.join(" "));
    let ms = |t: Instant| shown.duration_since(t).as_secs_f64() * 1e3;
    (ms(moved), started.map_or(f64::NAN, ms), to.x - from.x)
}

#[test]
#[ignore = "first drag latency benchmark"]
fn first_drag() {
    let Some(gpu) = shared_context() else {
        return;
    };
    let mut h = H::new();
    let registry = Arc::new(ViewportTextureRegistry::new());
    h.resources.insert(gpu);
    h.resources.insert(registry.clone());
    h.resources
        .insert(Arc::new(bae_prefs::PrefsStore::default()));
    let mut modules = AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    modules
        .register_arc::<dyn bae_render::SourceProvider>(
            bae_vector::SHAPE_PROVIDER,
            Arc::new(bae_vector::render::ShapeProvider::new()),
        )
        .unwrap();
    let mut app = modules.build();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    h.resources
        .insert(crate::gpu_preview::PreviewEffects(app.registry()));
    h.resources
        .insert(crate::gpu_preview::PreviewSources(app.registry()));
    h.viewer = CompositionViewer::new(None);
    let comp = path(
        &h.run(
            "comp.create",
            json!({"width": 3840, "height": 2160, "fps": 29.97}),
        )["path"],
    );
    h.comp = comp.clone();
    let layers: usize = std::env::var("BAE_BENCH_LAYERS").map_or(60, |v| v.parse().unwrap());
    for i in 0..layers {
        let layer = h.run(
            "layer.create",
            json!({"comp": comp, "kind": "shape", "shape": (["rect", "ellipse", "star"][i % 3]),
                   "position": [(i % 10 * 384 + 192) as f64, (i / 10 * 360 + 180) as f64]}),
        );
        if i % 6 == 0 {
            for name in ["ADBE Gaussian Blur 2", "ADBE Glo2"] {
                h.run(
                    "effect.apply",
                    json!({"layers": [layer["path"]], "match_name": name}),
                );
            }
        }
    }
    // `BAE_BENCH_VIDEO=<movie>`: under everything, a video filling the comp.
    if let Some(video) = std::env::var_os("BAE_BENCH_VIDEO") {
        let file = std::path::PathBuf::from(video);
        let source = bae_media::MediaFormats::builtin()
            .find(&file)
            .and_then(|f| f.open(&file))
            .expect("open BAE_BENCH_VIDEO");
        let attrs: serde_json::Map<String, serde_json::Value> = source
            .info()
            .asset_attributes()
            .into_iter()
            .map(|(k, v)| (k.to_owned(), serde_json::to_value(v).unwrap()))
            .collect();
        let item = h.run(
            "item.import",
            json!({"files": [{"path": file.to_string_lossy(), "attrs": attrs}]}),
        );
        let item = path(&item["items"][0]);
        h.run(
            "layer.create",
            json!({"comp": comp, "kind": "footage", "source": item, "index": layers}),
        );
    }
    // The layer dragged, on top.
    h.solid([600.0, 400.0], [1920.0, 1080.0]);
    h.session().lock().open_comp(&comp);
    let opened = Instant::now();
    let deadline = opened + Duration::from_secs(60);
    while !h.viewer.on_gpu {
        tick(&mut h, &registry, Vec::new());
        assert!(Instant::now() < deadline, "no first picture");
    }
    println!(
        "first picture {:.0} ms",
        opened.elapsed().as_secs_f64() * 1e3
    );
    // The user looks at it before dragging.
    let idle: u64 = std::env::var("BAE_BENCH_IDLE_MS").map_or(3000, |v| v.parse().unwrap());
    let idle_until = Instant::now() + Duration::from_millis(idle);
    while Instant::now() < idle_until {
        tick(&mut h, &registry, Vec::new());
    }
    for (n, x) in [(1, 1920.0), (2, 1980.0), (3, 2040.0)] {
        let (from_move, from_start, px) = drag(&mut h, &registry, (x, 1080.0));
        println!(
            "drag {n}: shown {from_move:.0} ms after the first move ({from_start:.0} ms after the drag started), {px} pt moved"
        );
        let settle = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < settle {
            tick(&mut h, &registry, Vec::new());
        }
    }
}
