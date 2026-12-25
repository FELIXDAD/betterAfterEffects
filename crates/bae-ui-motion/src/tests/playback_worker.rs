use super::playback_4k::scene;
use crate::playback::PlaybackPreview;
use bae_gpu::{GpuContext, GpuContextDescriptor, viewport::ViewportTextureRegistry};
use bae_model::{FrameRate, Time, TimeRange};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn playhead_has_priority_after_preview_stops() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let (path, solid, shape) = h.comp_with_layers();
    h.run(
        "attr.set_expression",
        serde_json::json!({"path":shape, "attr":"transform:rotation", "source":"time*1000"}),
    );
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    let rate = FrameRate::FPS_60;
    let range = TimeRange::new(Time::ZERO, rate.frame_to_time(60));
    let get = |worker: &mut PlaybackPreview, h: &super::Harness, frame, range, looping| {
        let time = rate.frame_to_time(frame);
        let deadline = crate::tests::hang_deadline();
        loop {
            for e in registry.snapshot() {
                if e.texture.is_some() {
                    registry.set_display_handle(e.id, Some(e.id.raw()));
                }
            }
            if let Some((image, actual, _)) = worker.poll(
                &h.stage,
                &h.resources,
                &path,
                time,
                rate,
                range,
                looping,
                0,
                [1; 2],
                true,
                &h.ctx,
            ) {
                assert!(
                    actual <= time && range.contains(actual),
                    "stale frame {actual:?} at {time:?}"
                );
                if actual == time {
                    return image.handle;
                }
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let first = get(&mut worker, &h, 0, range, false);
    worker.stop();
    get(&mut worker, &h, 29, range, false);
    assert_eq!(get(&mut worker, &h, 0, range, false), first);
    h.run("comp.create", serde_json::json!({"name":"Unrelated"}));
    assert_eq!(get(&mut worker, &h, 0, range, false), first);
    // The viewer paints the background colour: the frame stays.
    h.run("attr.set",serde_json::json!({"path":path,"attr":"bg_color","value":bae_model::Value::Color([0.1,0.2,0.3,1.0])}));
    assert_eq!(get(&mut worker, &h, 0, range, false), first);
    h.run("attr.set",serde_json::json!({"path":solid,"attr":"transform:opacity","value":bae_model::Value::Float(50.0)}));
    assert_ne!(get(&mut worker, &h, 0, range, false), first);
    get(&mut worker, &h, 7, range, false);
    let short = TimeRange::new(rate.frame_to_time(5), rate.frame_to_time(8));
    get(&mut worker, &h, 7, short, true);
    get(&mut worker, &h, 5, short, true);
    let read = |worker: &PlaybackPreview| {
        bae_gpu::transfer::read_texture(&gpu, &worker.shown_texture().unwrap().texture)
            .unwrap()
            .data
    };
    let original = read(&worker);
    let deadline = crate::tests::hang_deadline();
    while !worker.saved_in_ram(rate.frame_to_time(5)) {
        assert!(Instant::now() < deadline, "frame 5 never reached RAM");
        std::thread::sleep(Duration::from_millis(1));
    }
    worker.evict_display();
    let restored = get(&mut worker, &h, 5, short, true);
    assert!(
        registry
            .snapshot()
            .iter()
            .any(|e| e.display_handle == Some(restored) && &*e.label == "RAM preview frame")
    );
    assert_eq!(read(&worker), original);
    worker.purge();
    get(&mut worker, &h, 5, short, true);
    assert_eq!(read(&worker), original);
}

/// Changing the resolution renders from the project already restored, and
/// an edit imports only its operations: on a large project restoring it
/// again took seconds, with nothing new shown.
#[test]
fn view_changes_and_edits_keep_the_restored_project() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let (path, solid, _) = h.comp_with_layers();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    let rate = FrameRate::FPS_30;
    let range = TimeRange::new(Time::ZERO, rate.frame_to_time(30));
    let get = |worker: &mut PlaybackPreview, h: &super::Harness, resolution: [u32; 2]| {
        let deadline = crate::tests::hang_deadline();
        loop {
            for e in registry.snapshot() {
                if e.texture.is_some() {
                    registry.set_display_handle(e.id, Some(e.id.raw()));
                }
            }
            let shown = worker.poll(
                &h.stage,
                &h.resources,
                &path,
                Time::ZERO,
                rate,
                range,
                false,
                0,
                resolution,
                false,
                &h.ctx,
            );
            // The 640 × 360 comp at this resolution.
            let size = shown.and_then(|(image, _, _)| {
                let entry = registry
                    .snapshot()
                    .into_iter()
                    .find(|e| e.id == image.viewport);
                entry.and_then(|e| e.texture).map(|t| t.size)
            });
            if size
                == Some([
                    640u32.div_ceil(resolution[0]),
                    360u32.div_ceil(resolution[1]),
                ])
            {
                return;
            }
            assert!(Instant::now() < deadline, "no frame at {resolution:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let center = |worker: &PlaybackPreview| {
        let shown = worker.shown_texture().unwrap();
        let image = bae_gpu::transfer::read_texture(&gpu, &shown.texture).unwrap();
        let bpp = (image.bytes_per_row / image.width) as usize;
        let at =
            (image.height / 2 * image.bytes_per_row) as usize + (image.width / 2) as usize * bpp;
        image.data[at..at + bpp].to_vec()
    };
    get(&mut worker, &h, [1; 2]);
    assert_eq!(worker.projects_restored(), 1);
    for steps in [
        [2, 2],
        [2, 3],
        [3, 2],
        [3, 3],
        [4, 4],
        [5, 5],
        [1, 99],
        [99, 1],
        [1, 1],
        [2, 3],
    ] {
        get(&mut worker, &h, steps);
    }
    assert_eq!(worker.projects_restored(), 1);
    let before = center(&worker);
    h.run(
        "attr.set",
        serde_json::json!({"path": solid, "attr": "transform:opacity", "value": bae_model::Value::Float(0.0)}),
    );
    get(&mut worker, &h, [2, 3]);
    assert_ne!(center(&worker), before, "the edit is shown");
    assert_eq!(worker.projects_restored(), 1);
}

#[test]
fn prepared_frames_follow_time_and_drop_old_expressions_on_edit() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let run = |h: &mut super::Harness, id: &str, params: serde_json::Value| h.run(id, params);
    let comp = run(
        &mut h,
        "comp.create",
        serde_json::json!({"width": 64, "height": 64, "fps": 30}),
    );
    let comp = bae_model::PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
    let solid = run(
        &mut h,
        "layer.create",
        serde_json::json!({"comp": comp, "kind": "solid", "color": [1.0, 1.0, 1.0, 1.0]}),
    );
    let solid = solid["path"].clone();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    // Its own: with the system's, no frame is kept while other programs
    // leave little memory.
    worker.set_ram_budget(64 << 20);
    let rate = FrameRate::FPS_30;
    let range = TimeRange::new(Time::ZERO, rate.frame_to_time(30));

    let pixel = |worker: &mut PlaybackPreview, h: &super::Harness, frame| {
        let at = rate.frame_to_time(frame);
        let mut patience = super::Patience::new(worker.debug_state());
        loop {
            for e in registry.snapshot() {
                if e.texture.is_some() {
                    registry.set_display_handle(e.id, Some(e.id.raw()));
                }
            }
            let current = worker
                .poll(
                    &h.stage,
                    &h.resources,
                    &comp,
                    at,
                    rate,
                    range,
                    false,
                    0,
                    [1, 1],
                    false,
                    &h.ctx,
                )
                .is_some_and(|(_, actual, errors)| actual == at && errors.is_empty());
            if current && let Some(frame) = worker.shown_texture() {
                let image = bae_gpu::transfer::read_texture(&gpu, &frame.texture).unwrap();
                let bpp = (image.bytes_per_row / image.width) as usize;
                let at = (image.height / 2 * image.bytes_per_row) as usize
                    + (image.width / 2) as usize * bpp;
                return image.data[at + 3];
            }
            patience.check(worker.debug_state(), "a frame");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    // The second and third frames can already be in flight at the edit.
    let opacity = |h: &mut super::Harness, source: &str| {
        run(
            h,
            "attr.set_expression",
            serde_json::json!({"path":solid,"attr":"transform:opacity","source":source}),
        );
    };
    opacity(&mut h, "25 + time * 750");
    assert!(pixel(&mut worker, &h, 0).abs_diff(64) <= 1);
    opacity(&mut h, "100 - time * 750");
    for (i, expected) in [255, 191, 128, 64].into_iter().enumerate() {
        let actual = pixel(&mut worker, &h, i as i64);
        assert!(
            actual.abs_diff(expected) <= 1,
            "frame {i}: {actual} != {expected}"
        );
    }
    // Moving back by a frame should prepare earlier times, not frames
    // beyond the position we just left.
    pixel(&mut worker, &h, 15);
    pixel(&mut worker, &h, 14);
    let mut patience = super::Patience::new(worker.debug_state());
    // Frames 13 and 12; on a machine too slow for those, earlier ones that
    // can still be ready in time.
    let asked = worker.asked_for();
    let at = rate.frame_to_time(14);
    assert!(
        asked.len() > 1 && asked.iter().all(|t| *t <= at),
        "{asked:?}"
    );
    while !asked.iter().all(|t| worker.saved_in_ram(*t)) {
        patience.check(worker.debug_state(), "reverse lookahead");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(worker.projects_restored(), 1);
}

/// Echo's earlier frame and the parameters prepared for plug-ins must
/// use the edited project, even when evaluated on a different thread.
#[test]
fn other_frames_follow_an_edit() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let mut modules = bae_app::AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    let mut app = modules.build();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    h.resources
        .insert(crate::gpu_preview::PreviewEffects(app.registry()));
    h.resources
        .insert(crate::gpu_preview::PreviewSources(app.registry()));
    let run = |h: &mut super::Harness, id: &str, params: serde_json::Value| h.run(id, params);
    let comp = run(
        &mut h,
        "comp.create",
        serde_json::json!({"width": 64, "height": 64, "fps": 30}),
    );
    let comp = bae_model::PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
    let solid = run(
        &mut h,
        "layer.create",
        serde_json::json!({"comp": comp, "kind": "solid", "color": [1.0, 1.0, 1.0, 1.0]}),
    );
    let solid = solid["path"].clone();
    // Red, then the frame before added to it (Echo's defaults).
    let fill = run(
        &mut h,
        "effect.apply",
        serde_json::json!({"layers": [solid], "match_name": "ADBE Fill"}),
    )["effects"][0]
        .clone();
    run(
        &mut h,
        "effect.apply",
        serde_json::json!({"layers": [solid], "match_name": "ADBE Echo"}),
    );
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    let rate = FrameRate::FPS_30;
    let range = TimeRange::new(Time::ZERO, rate.frame_to_time(30));
    let at = rate.frame_to_time(5);
    let pixel = |worker: &mut PlaybackPreview, h: &super::Harness| {
        let deadline = crate::tests::hang_deadline();
        loop {
            for e in registry.snapshot() {
                if e.texture.is_some() {
                    registry.set_display_handle(e.id, Some(e.id.raw()));
                }
            }
            let shown = worker
                .poll(
                    &h.stage,
                    &h.resources,
                    &comp,
                    at,
                    rate,
                    range,
                    false,
                    0,
                    [1, 1],
                    false,
                    &h.ctx,
                )
                .is_some();
            if shown && let Some(frame) = worker.shown_texture() {
                let image = bae_gpu::transfer::read_texture(&gpu, &frame.texture).unwrap();
                let bpp = (image.bytes_per_row / image.width) as usize;
                let at = (image.height / 2 * image.bytes_per_row) as usize
                    + (image.width / 2) as usize * bpp;
                return image.data[at..at + 4].to_vec();
            }
            assert!(Instant::now() < deadline, "no frame");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let red = pixel(&mut worker, &h);
    assert!(red[0] > 200 && red[2] < 50, "{red:?}");
    run(
        &mut h,
        "attr.set",
        serde_json::json!({"path": fill, "attr": "param:0002",
            "value": {"type": "color", "value": [0.0, 0.0, 1.0, 1.0]}}),
    );
    let blue = pixel(&mut worker, &h);
    assert!(
        blue[0] < 50 && blue[2] > 200,
        "the earlier frame still has the old colour: {blue:?}"
    );
}

/// Project Settings: a frame kept in memory is drawn again when one of those
/// that change the picture does, with nothing else touched.
#[test]
fn a_project_setting_changes_the_frames_in_memory() {
    use serde_json::json;
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let mut modules = bae_app::AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    let mut app = modules.build();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    h.resources
        .insert(crate::gpu_preview::PreviewEffects(app.registry()));
    h.resources
        .insert(crate::gpu_preview::PreviewSources(app.registry()));
    h.run("project.set_settings", json!({"bit_depth": "8"}));
    let comp = h.run("comp.create", json!({"width": 64, "height": 64, "fps": 30}));
    let comp = bae_model::PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
    let mut solid = |x: f64, color: [f64; 4], effects: &[(&str, &str, f64)]| {
        let layer = h.run(
            "layer.create",
            json!({"comp": comp, "kind": "solid", "color": color,
                "size": [20, 64], "position": [x, 32]}),
        )["path"]
            .clone();
        for (name, param, value) in effects {
            let effect = h.run(
                "effect.apply",
                json!({"layers": [layer], "match_name": name}),
            )["effects"][0]
                .clone();
            if !param.is_empty() {
                h.run(
                    "attr.set",
                    json!({"path": effect, "attr": param,
                        "value": {"type": "float", "value": value}}),
                );
            }
        }
        layer
    };
    // Whole numbers of 8 bpc between the effects, and what is cut off at white.
    let small = ("ADBE Easy Levels2", "param:0007", 1. / 64.);
    let big = ("ADBE Easy Levels2", "param:0004", 1. / 64.);
    let mixer = ("ADBE CHANNEL MIXER", "", 0.);
    solid(10., [0.2, 0.2, 0.2, 1.], &[small, mixer, big]);
    let (up, down) = (
        ("ADBE Exposure2", "param:0003", 1.),
        ("ADBE Exposure2", "param:0003", -1.),
    );
    solid(32., [1.; 4], &[up, down]);
    // How it is blended.
    solid(54., [0., 0., 1., 1.], &[]);
    let half = solid(54., [1., 0., 0., 1.], &[]);
    h.run(
        "attr.set",
        json!({"path": half, "attr": "transform:opacity",
            "value": {"type": "float", "value": 50.0}}),
    );
    let registry = Arc::new(ViewportTextureRegistry::new());
    let viewer = || {
        let worker = PlaybackPreview::new(gpu.clone(), registry.clone());
        worker.set_ram_budget(64 << 20);
        worker
    };
    let rate = FrameRate::FPS_30;
    let at = rate.frame_to_time(5);
    let parked = TimeRange::new(at, rate.frame_to_time(6));
    // Three pixels of the frame, once it is kept.
    let picture = |worker: &mut PlaybackPreview, h: &super::Harness| {
        let deadline = crate::tests::hang_deadline();
        loop {
            for e in registry.snapshot() {
                if e.texture.is_some() {
                    registry.set_display_handle(e.id, Some(e.id.raw()));
                }
            }
            let shown = worker
                .poll(
                    &h.stage,
                    &h.resources,
                    &comp,
                    at,
                    rate,
                    parked,
                    false,
                    0,
                    [1, 1],
                    false,
                    &h.ctx,
                )
                .is_some_and(|(_, actual, _)| actual == at);
            if shown
                && worker.saved_in_ram(at)
                && let Some(frame) = worker.shown_texture()
            {
                let image = bae_gpu::transfer::read_texture(&gpu, &frame.texture).unwrap();
                let row = (image.height / 2 * image.bytes_per_row) as usize;
                return [10, 32, 54].map(|x| {
                    let at = row + x * 4;
                    [image.data[at], image.data[at + 1], image.data[at + 2]]
                });
            }
            assert!(Instant::now() < deadline, "{}", worker.debug_state());
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    // (The viewers' colors are everyone's: another test may change them.)
    let colors = || crate::display_color::current().0;
    let mut worker = viewer();
    let mut before = picture(&mut worker, &h);
    for (setting, changed) in [
        (json!({"gpu_acceleration": false}), 1),
        (json!({"gpu_acceleration": true}), 1),
        (json!({"bit_depth": "16"}), 0),
        (json!({"blend_colors_using_gamma_1": true}), 2),
        (json!({"working_space": "ProPhoto RGB"}), 2),
        (json!({"linearize": true}), 2),
        (json!({"bit_depth": "8"}), 0),
    ] {
        h.run("project.set_settings", setting.clone());
        let (now, new) = loop {
            let color = colors();
            let pictures = (picture(&mut worker, &h), picture(&mut viewer(), &h));
            if colors() == color {
                break pictures;
            }
        };
        assert_eq!(now, new, "{setting}: as a new viewer draws it");
        assert_ne!(now[changed], before[changed], "{setting}: another picture");
        before = now;
    }
}

/// The live renderer restores the project and renders a frame unseen
/// before the first drag asks for one, and imports later edits instead of
/// restoring again.
#[test]
fn live_preview_prepares_ahead_of_the_first_drag() {
    use crate::live_preview::{LiveJob, LivePreview, LiveScene};
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let (path, solid, _) = h.comp_with_layers();
    let mut live = LivePreview::new(gpu);
    let warm = |h: &super::Harness| {
        let comp = bae_anim::Evaluator::new()
            .evaluate_comp(&h.stage, &path, Time::ZERO)
            .unwrap();
        LiveJob {
            scene: Arc::new(LiveScene {
                files: Arc::default(),
                key: (h.stage.revision(), None, None),
                snapshot: crate::preview_snapshot::PreviewSnapshot::take(&h.stage),
                sources: None,
                effects: None,
            }),
            comp: std::sync::Arc::new(comp),
            camera: None,
            overrides: Vec::new(),
            resolution: [1; 2],
            display: bae_render::Display::default(),
            roi: None,
            keep_shown: false,
            plays: false,
            measure: false,
            samples: None,
            render: true,
            histogram: None,
            unseen: Some(0),
        }
    };
    let wait = |live: &LivePreview, counts: (u64, u64)| {
        let deadline = crate::tests::hang_deadline();
        while live.projects() != counts {
            assert!(Instant::now() < deadline, "{:?}", live.projects());
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    live.warm(warm(&h));
    wait(&live, (1, 0));
    h.run(
        "attr.set",
        serde_json::json!({"path": solid, "attr": "transform:opacity", "value": bae_model::Value::Float(0.0)}),
    );
    live.warm(warm(&h));
    wait(&live, (1, 1));
    std::thread::sleep(Duration::from_millis(50));
    assert!(live.take().is_none(), "warm-up frames are not shown");
}

#[test]
fn cache_before_playback_renders_the_skipped_range_from_current_time() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu, registry);
    // Its own: other programs may leave the system's nothing.
    worker.set_ram_budget(1 << 30);
    let rate = FrameRate::FPS_30;
    let current = rate.frame_to_time(4);
    let range = TimeRange::new(current, rate.frame_to_time(5));
    let mut pass = crate::session::CachePass {
        first: 4,
        next: 4,
        step: 2,
        base: 0,
        frames: 8,
    };
    let deadline = crate::tests::hang_deadline();
    loop {
        worker.poll(
            &h.stage,
            &h.resources,
            &comp,
            current,
            rate,
            range,
            false,
            1,
            [4; 2],
            false,
            &h.ctx,
        );
        if let Some(report) = worker.fill_cache(&mut pass, rate, 1920 * 1080 * 4 / 16) {
            if report.reason == crate::session::CacheEnd::Complete {
                assert_eq!((report.retained, report.requested), (4, 4));
                break;
            }
            // Another test's viewer changed the display colors, which all
            // viewers share: the frames went.
            pass.next = 4;
        }
        assert!(
            Instant::now() < deadline,
            "cache stalled at frame {}",
            pass.next
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(pass.next, 12);
    let mut longer = crate::session::CachePass {
        frames: 16,
        ..pass.clone()
    };
    let limited = worker.fill_cache(&mut longer, rate, u64::MAX).unwrap();
    assert_eq!(limited.reason, crate::session::CacheEnd::Capacity);
    assert_eq!((limited.retained, limited.requested), (4, 8));
    worker.publish_ranges(&h.session(), rate);
    let session = h.session();
    let s = session.lock();
    let (_, _, ranges) = s.cached_preview.as_ref().unwrap();
    for frame in 0..8 {
        assert_eq!(
            ranges
                .iter()
                .any(|span| span.contains(rate.frame_to_time(frame))),
            frame % 2 == 0
        );
    }
}

/// A full RAM preview played while its budget drops by a frame (the system
/// has less free: an AE plug-in's runners rendering ahead): playback drops
/// the frame it needs last and draws only that one again. The least
/// recently used frame was the one right ahead of the playhead, and each
/// frame drawn again to fill the gap pushed out the next one ahead: the
/// whole cached range was drawn again behind a gap running ahead of the
/// playhead.
#[test]
fn a_smaller_ram_budget_while_playing_keeps_the_frames_ahead() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    h.run(
        "attr.set_expression",
        serde_json::json!({"path":solid, "attr":"transform:rotation", "source":"time*100"}),
    );
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu, registry.clone());
    worker.set_ram_budget(1 << 30);
    let rate = FrameRate::FPS_30;
    const FRAMES: i64 = 12;
    let range = TimeRange::new(Time::ZERO, rate.frame_to_time(FRAMES));
    let parked = TimeRange::new(Time::ZERO, rate.frame_to_time(1));
    let poll = |worker: &mut PlaybackPreview, h: &super::Harness, time, range| {
        for e in registry.snapshot() {
            if e.texture.is_some() {
                registry.set_display_handle(e.id, Some(e.id.raw()));
            }
        }
        worker
            .poll(
                &h.stage,
                &h.resources,
                &comp,
                time,
                rate,
                range,
                false,
                0,
                [4; 2],
                false,
                &h.ctx,
            )
            .map(|(_, shown, _)| shown)
    };
    // The range cached, as idle caching does with the playhead parked.
    let mut pass = crate::session::CachePass {
        first: 0,
        next: 0,
        step: 1,
        base: 0,
        frames: FRAMES,
    };
    let deadline = crate::tests::hang_deadline();
    loop {
        poll(&mut worker, &h, Time::ZERO, parked);
        if let Some(report) = worker.fill_cache(&mut pass, rate, 1) {
            assert_eq!(report.reason, crate::session::CacheEnd::Complete);
            break;
        }
        assert!(Instant::now() < deadline, "cache stalled at {}", pass.next);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(worker.cached_in_ram(), FRAMES as usize);
    // Played from RAM (the display textures hold a few frames of a longer
    // range).
    worker.evict_display();
    let frame = worker.ram_bytes() / FRAMES as u64;
    // Room for one frame less.
    worker.set_ram_budget(frame * (FRAMES as u64 - 1) + frame / 2);
    let drawn = worker.frames_rendered();
    for f in 0..FRAMES {
        let time = rate.frame_to_time(f);
        let deadline = crate::tests::hang_deadline();
        while poll(&mut worker, &h, time, range) != Some(time) {
            assert!(
                Instant::now() < deadline,
                "frame {f}: {}",
                worker.debug_state()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    // Not even that one while the renderer still has it: it drew it last.
    let again = worker.frames_rendered() - drawn;
    assert!(
        again <= 1,
        "only the frame dropped for the smaller budget, the last one, is drawn again: {again}"
    );
}

/// The RAM preview's budget, which follows the memory the system has free,
/// stays put while free memory swings by a gigabyte or so (an AE plug-in's
/// runners starting and stopping), so no cached frame is dropped; it shrinks
/// when the system is short of memory, and grows back only a minute later.
#[test]
fn the_ram_budget_holds_through_swings_and_shrinks_under_pressure() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let gib = 1u64 << 30;
    let mut h = super::Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu, registry);
    let secs = Duration::from_secs;
    worker.simulate_memory(16 * gib, 5 * gib, false, secs(0));
    let rate = FrameRate::FPS_30;
    const FRAMES: i64 = 12;
    let parked = TimeRange::new(Time::ZERO, rate.frame_to_time(1));
    let poll = |worker: &mut PlaybackPreview, h: &super::Harness| {
        worker.poll(
            &h.stage,
            &h.resources,
            &comp,
            Time::ZERO,
            rate,
            parked,
            false,
            0,
            [4; 2],
            false,
            &h.ctx,
        );
    };
    let mut pass = crate::session::CachePass {
        first: 0,
        next: 0,
        step: 1,
        base: 0,
        frames: FRAMES,
    };
    let deadline = crate::tests::hang_deadline();
    loop {
        poll(&mut worker, &h);
        if let Some(report) = worker.fill_cache(&mut pass, rate, 1) {
            if report.reason == crate::session::CacheEnd::Complete {
                break;
            }
            // Another test's viewer changed the display colors, which all
            // viewers share: the frames went.
            pass.next = 0;
        }
        assert!(Instant::now() < deadline, "cache stalled at {}", pass.next);
        std::thread::sleep(Duration::from_millis(5));
    }
    let budget = worker.ram_budget();
    assert!(budget >= 2 * gib, "{budget}");
    // Free memory swings (the budget it allows moves by gigabytes).
    for (free, at) in [
        (4 * gib, 5),
        (6 * gib, 10),
        (7 * gib / 2, 15),
        (5 * gib, 20),
    ] {
        worker.simulate_memory(16 * gib, free, false, secs(at));
        poll(&mut worker, &h);
        assert_eq!(worker.ram_budget(), budget, "{at} s");
        assert_eq!(worker.cached_in_ram(), FRAMES as usize);
    }
    // Short of memory: less than a gigabyte free, or the system says so.
    worker.simulate_memory(16 * gib, 4 * gib, true, secs(25));
    poll(&mut worker, &h);
    assert!(worker.ram_budget() < budget);
    assert_eq!(worker.cached_in_ram(), FRAMES as usize);
    worker.simulate_memory(16 * gib, gib / 2, false, secs(30));
    poll(&mut worker, &h);
    let short = worker.ram_budget();
    // Never nothing: these frames would be drawn again on every loop.
    assert_eq!(short, gib / 4);
    assert_eq!(worker.cached_in_ram(), FRAMES as usize);
    // Memory back: not right after shrinking, then once it stayed.
    for at in [35, 36] {
        worker.simulate_memory(16 * gib, 5 * gib, false, secs(at));
        poll(&mut worker, &h);
        assert_eq!(worker.ram_budget(), short, "{at} s");
    }
    worker.simulate_memory(16 * gib, 5 * gib, false, secs(41));
    poll(&mut worker, &h);
    assert_eq!(worker.ram_budget(), budget);
}

/// Consume consecutive worker frames as fast as possible. Shell registration is
/// emulated here. No window or monitor refresh rate enters this measurement.
#[test]
#[ignore = "4K hardware playback benchmark"]
fn playback_worker_4k() {
    let n: i64 = std::env::var("BAE_BENCH_FRAMES").map_or(24, |v| v.parse().unwrap());
    assert!((1..=240).contains(&n));
    let gpu = GpuContext::new_headless(GpuContextDescriptor {
        validation: false,
        allow_software_fallback: false,
        panic_on_uncaptured_error: true,
        ..GpuContextDescriptor::default().with_env()
    })
    .unwrap();
    let rate = FrameRate::FPS_60;
    for (layers, effects) in [(100, false), (1000, false), (100, true)] {
        let (h, path) = scene(layers, effects);
        let registry = Arc::new(ViewportTextureRegistry::new());
        let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
        let range = TimeRange::new(Time::ZERO, rate.frame_to_time(n + 3));
        let mut wall = Instant::now();
        let mut ui_times = Vec::new();
        for frame in 0..n + 3 {
            let time = rate.frame_to_time(frame);
            let deadline = crate::tests::hang_deadline();
            if frame == 3 {
                wall = Instant::now();
            }
            loop {
                for entry in registry.snapshot() {
                    if entry.texture.is_some() && entry.display_handle.is_none() {
                        registry.set_display_handle(entry.id, Some(entry.id.raw()));
                    }
                }
                let start = Instant::now();
                let ready = worker
                    .poll(
                        &h.stage,
                        &h.resources,
                        &path,
                        time,
                        rate,
                        range,
                        false,
                        0,
                        [1; 2],
                        true,
                        &h.ctx,
                    )
                    .is_some_and(|(_, actual, errors)| errors.is_empty() && actual == time);
                if frame >= 3 {
                    ui_times.push(start.elapsed());
                }
                if ready {
                    break;
                }
                assert!(Instant::now() < deadline, "frame {frame} never arrived");
                std::thread::sleep(Duration::from_micros(200));
            }
        }
        let fps = n as f64 / wall.elapsed().as_secs_f64();
        ui_times.sort_unstable();
        println!(
            "worker layers={layers} effects={effects} frames={n} ui_p95_ms={:.4} fps={fps:.2}",
            ui_times[ui_times.len() * 95 / 100].as_secs_f64() * 1000.
        );
        let loop_start = n + 3 - n.min(8);
        let cached = TimeRange::new(rate.frame_to_time(loop_start), range.end);
        draw_cached(&gpu, &registry, |i| {
            let time = rate.frame_to_time(loop_start + i % n.min(8));
            worker
                .poll(
                    &h.stage,
                    &h.resources,
                    &path,
                    time,
                    rate,
                    cached,
                    true,
                    0,
                    [1; 2],
                    true,
                    &h.ctx,
                )
                .and_then(|(image, actual, errors)| {
                    (actual == time && errors.is_empty()).then_some(image.viewport)
                })
        });
        for e in registry.snapshot() {
            if e.texture.is_some() {
                registry.set_display_handle(e.id, Some(e.id.raw()));
            }
        }
        measure_cadence(&h, &path, &gpu, &registry, &mut worker);
    }
}

/// Sample each cached texture with egui's real GPU pipeline and complete a
/// full-resolution draw. Timestamp writes enclose only the textured pass.
fn draw_cached(
    gpu: &GpuContext,
    registry: &ViewportTextureRegistry,
    mut lookup: impl FnMut(i64) -> Option<bae_gpu::viewport::ViewportTextureId>,
) {
    use bae_gpu::{timer::GpuTimer, wgpu};
    let device = gpu.device();
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let display = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("4K playback display"),
        size: wgpu::Extent3d {
            width: 3840,
            height: 2160,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = display.create_view(&Default::default());
    let mut renderer = egui_wgpu::Renderer::new(device, format, Default::default());
    let mut bound = None;
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [3840, 2160],
        pixels_per_point: 1.,
    };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(3840., 2160.));
    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
    const N: u32 = 240;
    let mut timer = GpuTimer::new(gpu, N).unwrap();
    let mut start = Instant::now();
    for i in 0..=N {
        if i == 1 {
            gpu.wait_idle().unwrap();
            start = Instant::now();
        }
        let deadline = crate::tests::hang_deadline();
        let texture = loop {
            for entry in registry.snapshot() {
                if entry.texture.is_some() && entry.display_handle.is_none() {
                    registry.set_display_handle(entry.id, Some(entry.id.raw()));
                }
            }
            if let Some(view) = lookup(i64::from(i)).and_then(|id| registry.get(id)) {
                break view;
            }
            assert!(Instant::now() < deadline, "cached frame {i} did not arrive");
            std::thread::sleep(Duration::from_micros(200));
        };
        let id = match bound {
            Some(id) => {
                renderer.update_egui_texture_from_wgpu_texture(
                    device,
                    &texture.view,
                    texture.filter,
                    id,
                );
                id
            }
            None => {
                let id = renderer.register_native_texture(device, &texture.view, texture.filter);
                bound = Some(id);
                id
            }
        };
        let mut mesh = egui::Mesh::with_texture(id);
        mesh.add_rect_with_uv(rect, uv, egui::Color32::WHITE);
        let jobs = [egui::ClippedPrimitive {
            clip_rect: rect,
            primitive: egui::epaint::Primitive::Mesh(mesh),
        }];
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut commands =
            renderer.update_buffers(device, gpu.queue(), &mut encoder, &jobs, &screen);
        let scope = (i > 0).then(|| timer.scope("cached draw").unwrap());
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    timestamp_writes: scope.map(|s| timer.render_pass_writes(s)),
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        if i == N {
            timer.resolve(&mut encoder);
        }
        commands.push(encoder.finish());
        gpu.queue().submit(commands);
    }
    gpu.wait_idle().unwrap();
    let fps = f64::from(N) / start.elapsed().as_secs_f64();
    let ms = timer
        .read(gpu)
        .unwrap()
        .iter()
        .map(|s| s.millis())
        .sum::<f64>()
        / f64::from(N);
    // The benchmark must actually sample the cached composition. Inspect the
    // completed BGRA target once, outside both timing intervals.
    let pixels = bae_gpu::transfer::read_texture(gpu, &display).unwrap();
    let red = pixels
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[2] > 64 && p[2] > p[0].saturating_add(16) && p[3] != 0);
    assert!(
        red,
        "display target did not contain any of the red shape pixels"
    );
    println!("cached 3840x2160 frames={N} gpu_pass_ms={ms:.4} completed_fps={fps:.2}");
}

/// Sample the viewer at composition deadlines. A new frame counts when its
/// published texture is copied to the offscreen display target. Repeated
/// draws of a held frame do not increase the numerator.
fn measure_cadence(
    h: &super::Harness,
    path: &bae_model::PrimPath,
    gpu: &GpuContext,
    registry: &ViewportTextureRegistry,
    worker: &mut PlaybackPreview,
) {
    use bae_gpu::wgpu;
    let seconds: u32 = std::env::var("BAE_BENCH_PLAY_SECONDS").map_or(30, |v| v.parse().unwrap());
    assert!((1..=120).contains(&seconds));
    let rate = FrameRate::FPS_60;
    let info = bae_motion::query::comp_info(&h.stage, path).unwrap();
    let end = rate.time_to_frame(info.work_area.end);
    let target = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("paced 4K viewer output"),
        size: wgpu::Extent3d {
            width: 3840,
            height: 2160,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let start = Instant::now();
    let mut samples = Vec::new();
    let mut last = None;
    let mut fresh = 0;
    let mut next = 0u64;
    let warm = 180;
    while next < warm + u64::from(seconds) * 60 {
        let at = start + Duration::from_nanos((next * 1_000_000_000).div_ceil(60));
        std::thread::sleep(at.saturating_duration_since(Instant::now()));
        let index = (start.elapsed().as_nanos() * 60 / 1_000_000_000) as u64;
        if index >= warm + u64::from(seconds) * 60 {
            break;
        }
        let time = rate.frame_to_time(index as i64 % end);
        let entries = registry.snapshot();
        for e in &entries {
            if e.texture.is_some() && e.display_handle.is_none() {
                registry.set_display_handle(e.id, Some(e.id.raw()));
            }
        }
        let poll = Instant::now();
        let selected = worker.poll(
            &h.stage,
            &h.resources,
            path,
            time,
            rate,
            info.work_area,
            true,
            0,
            [1; 2],
            true,
            &h.ctx,
        );
        if index >= warm {
            samples.push(poll.elapsed());
        }
        if let Some((image, actual, _)) = selected
            && let Some(tex) = entries
                .iter()
                .find(|e| e.id.raw() == image.handle)
                .and_then(|e| e.texture.as_ref())
        {
            let mut encoder = gpu.device().create_command_encoder(&Default::default());
            encoder.copy_texture_to_texture(
                tex.view.texture().as_image_copy(),
                target.as_image_copy(),
                target.size(),
            );
            gpu.queue().submit([encoder.finish()]);
            if last != Some(actual) && index >= warm {
                fresh += 1;
            }
            last = Some(actual);
        }
        next = index + 1;
    }
    gpu.wait_idle().unwrap();
    samples.sort_unstable();
    let elapsed = (start.elapsed() - Duration::from_secs(3)).as_secs_f64();
    println!(
        "paced 4K elapsed_s={elapsed:.3} samples={} fresh={fresh} fresh_fps={:.3} ui_p95_ms={:.4}",
        samples.len(),
        f64::from(fresh) / elapsed,
        samples[samples.len() * 95 / 100].as_secs_f64() * 1000.
    );
}

/// After Effects plug-ins are found and registered one by one for a minute
/// or more after the app starts (one runner process each). Playing meanwhile
/// goes on: an effect the project does not use changes no frame.
#[test]
fn plug_ins_registered_while_playing_do_not_hold_up_frames() {
    use bae_app::Owner;
    use std::sync::atomic::{AtomicBool, Ordering};
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let mut b = bae_app::AppBuilder::new();
    b.add_module(bae_render::RenderModule)
        .add_module(bae_effects::EffectsModule);
    let mut app = b.build();
    let effects = app.registry::<dyn bae_render::Effect>();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    h.resources
        .insert(crate::gpu_preview::PreviewEffects(effects.clone()));
    let (path, solid, _) = h.comp_with_layers();
    // Every frame another picture: the same one is drawn once.
    h.run(
        "attr.set_expression",
        serde_json::json!({"path": solid, "attr": "transform:rotation", "source": "time * 90"}),
    );
    let used = "ADBE Gaussian Blur 2";
    h.run(
        "effect.apply",
        serde_json::json!({"layers": [solid], "match_name": used}),
    );
    let any = effects
        .get(&bae_render::effect::registry_id(used))
        .expect("a built-in effect");
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    let rate = FrameRate::FPS_60;
    let range = TimeRange::new(Time::ZERO, rate.frame_to_time(60));
    let stop = Arc::new(AtomicBool::new(false));
    let scan = std::thread::spawn({
        let (effects, any, stop) = (effects.clone(), any.clone(), stop.clone());
        move || {
            for i in 0.. {
                if stop.load(Ordering::Relaxed) {
                    return i;
                }
                let id = format!("vendor.fx{i}");
                effects
                    .replace(Owner::plugin("vendor"), id, any.clone())
                    .unwrap();
                std::thread::sleep(Duration::from_millis(2));
            }
            unreachable!()
        }
    });
    let show = |worker: &mut PlaybackPreview, h: &super::Harness, frame| {
        let time = rate.frame_to_time(frame);
        let deadline = crate::tests::hang_deadline();
        loop {
            for e in registry.snapshot() {
                if e.texture.is_some() {
                    registry.set_display_handle(e.id, Some(e.id.raw()));
                }
            }
            let shown = worker.poll(
                &h.stage,
                &h.resources,
                &path,
                time,
                rate,
                range,
                false,
                0,
                [1; 2],
                false,
                &h.ctx,
            );
            if shown.is_some_and(|(_, actual, _)| actual == time) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "frame {frame} never came: {}",
                worker.debug_state()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    for frame in 0..60 {
        show(&mut worker, &h, frame);
    }
    let drawn = worker.frames_rendered();
    stop.store(true, Ordering::Relaxed);
    let registered = scan.join().unwrap();
    assert!(registered > 5, "{registered}");
    // Starting over at each one drew twice as many (and a heavy comp's
    // frames never got done in between).
    assert!(drawn < 90, "{drawn} frames drawn to show 60");
    // The one the project uses goes: its frames are drawn again.
    effects.unregister(&bae_render::effect::registry_id(used));
    show(&mut worker, &h, 0);
    assert!(worker.frames_rendered() > drawn, "drawn without the effect");
}

/// Another person dragging a value in a shared project: dozens of edits a
/// second, each before a frame of the last one is done. Playing goes on, and
/// once they stop the frames are the project's as it is.
#[test]
fn edits_faster_than_frames_do_not_stop_playback() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let (path, solid, _) = h.comp_with_layers();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    let rate = FrameRate::FPS_60;
    let range = TimeRange::new(Time::ZERO, rate.frame_to_time(60));
    let poll = |worker: &mut PlaybackPreview, h: &super::Harness, frame| {
        for e in registry.snapshot() {
            if e.texture.is_some() {
                registry.set_display_handle(e.id, Some(e.id.raw()));
            }
        }
        let time = rate.frame_to_time(frame);
        let shown = worker.poll(
            &h.stage,
            &h.resources,
            &path,
            time,
            rate,
            range,
            false,
            0,
            [1; 2],
            false,
            &h.ctx,
        );
        shown.is_some_and(|(_, actual, _)| actual == time)
    };
    let opacity = |h: &mut super::Harness, percent: f64| {
        h.run(
            "attr.set",
            serde_json::json!({"path": solid, "attr": "transform:opacity",
                               "value": {"type": "float", "value": percent}}),
        );
    };
    let deadline = crate::tests::hang_deadline();
    while !poll(&mut worker, &h, 0) {
        assert!(Instant::now() < deadline, "no first frame");
        std::thread::sleep(Duration::from_millis(1));
    }
    // An edit before every look: no frame of any one of them is done in time.
    let (mut frame, mut edits) = (0, 0);
    while frame < 30 {
        edits += 1;
        opacity(&mut h, 40.0 + f64::from(edits % 50));
        frame += i64::from(poll(&mut worker, &h, frame));
        assert!(
            Instant::now() < deadline,
            "stuck at frame {frame} after {edits} edits: {}",
            worker.debug_state()
        );
    }
    // The last edit counts, at the frame the playhead is on and after it.
    opacity(&mut h, 0.0);
    let alpha = |worker: &PlaybackPreview| {
        let shown = worker.shown_texture().unwrap();
        let image = bae_gpu::transfer::read_texture(&gpu, &shown.texture).unwrap();
        // A corner: the solid alone, not the star.
        image.data[3]
    };
    for frame in [30, 31, 32, 33] {
        loop {
            if poll(&mut worker, &h, frame) && alpha(&worker) == 0 {
                break;
            }
            assert!(Instant::now() < deadline, "frame {frame} is out of date");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn remote_edit_keeps_unrelated_hidden_and_trimmed_frames_on_the_gpu() {
    use bae_model::{PrimPath, Stage, Sublayer, SublayerId, Value};
    use serde_json::json;
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let hidden: PrimPath = serde_json::from_value(
        h.run(
            "layer.create",
            json!({"comp":comp,"kind":"solid","color":[0.,0.,1.,1.]}),
        )["path"]
            .clone(),
    )
    .unwrap();
    let (_, other, _) = h.comp_with_layers();
    let later: PrimPath = serde_json::from_value(
        h.run(
            "layer.create",
            json!({"comp":comp,"kind":"solid","color":[0.,1.,0.,1.]}),
        )["path"]
            .clone(),
    )
    .unwrap();
    let rate = FrameRate::FPS_60;
    h.run(
        "attr.set_expression",
        json!({"path":solid,"attr":"transform:opacity","source":"50 + 20 * Math.sin(time)"}),
    );
    h.run(
        "attr.set",
        json!({"path":hidden,"attr":"enabled","value":Value::Bool(false)}),
    );
    h.run(
        "attr.set",
        json!({"path":later,"attr":"in_point","value":Value::Time(rate.frame_to_time(10))}),
    );
    let id = SublayerId::root();
    let mut peer = Stage::from_sublayers(vec![
        Sublayer::from_snapshot(
            id.clone(),
            &h.stage.sublayer(&id).unwrap().export_snapshot().unwrap(),
        )
        .unwrap(),
    ])
    .unwrap();
    let mut edit = |h: &mut super::Harness, p: &PrimPath, attr: &str, value: Value| {
        h.reg
            .execute(
                &mut peer,
                &h.author,
                "attr.set",
                json!({"path":p,"attr":attr,"value":value}),
            )
            .unwrap();
        let bytes = peer
            .sublayer(&id)
            .unwrap()
            .export_updates(&h.stage.sublayer(&id).unwrap().version())
            .unwrap();
        assert!(!h.stage.import_updates(&id, &bytes).unwrap().is_empty());
    };
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu, registry.clone());
    let range = TimeRange::new(Time::ZERO, rate.frame_to_time(16));
    let get = |w: &mut PlaybackPreview, h: &super::Harness, n| {
        let time = rate.frame_to_time(n);
        let deadline = crate::tests::hang_deadline();
        loop {
            for e in registry.snapshot() {
                if e.texture.is_some() {
                    registry.set_display_handle(e.id, Some(e.id.raw()));
                }
            }
            if let Some((image, actual, _)) = w.poll(
                &h.stage,
                &h.resources,
                &comp,
                time,
                rate,
                range,
                false,
                0,
                [1; 2],
                true,
                &h.ctx,
            ) && actual == time
            {
                return image.handle;
            }
            assert!(Instant::now() < deadline, "{}", w.debug_state());
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let future = get(&mut worker, &h, 12);
    let first = get(&mut worker, &h, 0);
    let generation = worker.scene_generation();
    let rechecked = worker.kept_frames();
    for p in [&other, &hidden] {
        edit(&mut h, p, "transform:opacity", Value::Float(25.));
        assert_eq!(get(&mut worker, &h, 0), first);
        assert_eq!(worker.scene_generation(), generation, "{p}");
        assert_eq!(worker.kept_frames(), rechecked);
    }
    edit(&mut h, &later, "transform:opacity", Value::Float(10.));
    assert_eq!(get(&mut worker, &h, 0), first);
    assert_eq!(worker.scene_generation().0, generation.0);
    assert_eq!(worker.kept_frames(), rechecked);
    assert_ne!(get(&mut worker, &h, 12), future);
    edit(&mut h, &hidden, "enabled", Value::Bool(true));
    assert_ne!(get(&mut worker, &h, 0), first);
    h.run(
        "attr.set",
        json!({"path":hidden,"attr":"enabled","value":Value::Bool(false)}),
    );
    h.run(
        "layer.set_parent",
        json!({"layers":[solid],"parent":hidden,"keep_transform":false}),
    );
    let parented = get(&mut worker, &h, 0);
    edit(
        &mut h,
        &hidden,
        "transform:position",
        Value::Vec3([300., 300., 0.]),
    );
    assert_ne!(get(&mut worker, &h, 0), parented);
}

/// A viewer on a comp whose every frame is another picture, driven as the
/// session does: the playhead goes on once the frame it is on shows.
struct Playing {
    h: super::Harness,
    path: bae_model::PrimPath,
    solid: bae_model::PrimPath,
    registry: Arc<ViewportTextureRegistry>,
    worker: PlaybackPreview,
    rate: FrameRate,
    frames: i64,
    /// The display colors seen. All viewers share them: another test that
    /// changes them makes every frame of this one go.
    colors: std::collections::HashSet<u64>,
    resolution: [u32; 2],
}

impl Playing {
    fn new(gpu: &Arc<bae_gpu::GpuContext>, rate: FrameRate, frames: i64) -> Self {
        let mut h = super::Harness::new();
        let (path, solid, _) = h.comp_with_layers();
        h.run(
            "attr.set_expression",
            serde_json::json!({"path": solid, "attr": "transform:rotation", "source": "time * 90"}),
        );
        let registry = Arc::new(ViewportTextureRegistry::new());
        let worker = PlaybackPreview::new(gpu.clone(), registry.clone());
        worker.set_ram_budget(4 << 30);
        Self {
            h,
            path,
            solid,
            registry,
            worker,
            rate,
            frames,
            colors: Default::default(),
            resolution: [1; 2],
        }
    }

    /// One frame of the interface with the playhead at `frame`: whether the
    /// viewer shows it.
    fn shows(&mut self, frame: i64) -> bool {
        let range = TimeRange::new(Time::ZERO, self.rate.frame_to_time(self.frames));
        self.looks(frame, range)
    }

    /// The same while the playhead is dragged or rests.
    fn shows_parked(&mut self, frame: i64) -> bool {
        let (from, to) = (frame, frame + 1);
        let range = TimeRange::new(self.rate.frame_to_time(from), self.rate.frame_to_time(to));
        self.looks(frame, range)
    }

    fn looks(&mut self, frame: i64, range: TimeRange) -> bool {
        self.colors.insert(crate::display_color::current().0);
        for e in self.registry.snapshot() {
            if e.texture.is_some() {
                self.registry.set_display_handle(e.id, Some(e.id.raw()));
            }
        }
        let time = self.rate.frame_to_time(frame);
        let shown = self.worker.poll(
            &self.h.stage,
            &self.h.resources,
            &self.path,
            time,
            self.rate,
            range,
            true,
            0,
            self.resolution,
            false,
            &self.h.ctx,
        );
        shown.is_some_and(|(_, actual, _)| actual == time)
    }

    /// The playhead at `frame` until it shows and nothing more is drawn
    /// before it goes on.
    fn settles(&mut self, frame: i64, range: TimeRange) {
        let deadline = crate::tests::hang_deadline();
        while !(self.looks(frame, range) && self.worker.rests()) {
            assert!(
                Instant::now() < deadline,
                "frame {frame}: {}",
                self.worker.debug_state()
            );
            std::thread::sleep(Duration::from_micros(300));
        }
    }

    /// Plays the loop once, `step` frames each 1/60 s at best.
    fn pass(&mut self, step: i64, mut each: impl FnMut(&mut Self)) {
        let mut frame = 0;
        while frame < self.frames {
            let due = Instant::now();
            while !self.shows(frame) {
                each(self);
                std::thread::sleep(Duration::from_millis(1));
                let since = due.elapsed();
                assert!(
                    since < Duration::from_secs(60),
                    "frame {frame}: {}",
                    self.worker.debug_state()
                );
            }
            each(self);
            let next = due + Duration::from_micros(16_667);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            frame += step;
        }
    }
}

/// A comp whose frames take longer to draw than to play: all of them are
/// drawn, once, and the next time over they play from RAM.
#[test]
fn slow_frames_are_all_drawn_and_play_from_ram_the_next_time() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    const FRAMES: i64 = 45;
    let mut p = Playing::new(&gpu, FrameRate::FPS_60, FRAMES);
    p.worker.slow_down(Duration::from_millis(30));
    p.pass(1, |_| {});
    let deadline = crate::tests::hang_deadline();
    while p.worker.cached_runs() != (FRAMES as usize, 1) {
        assert!(Instant::now() < deadline, "{:?}", p.worker.cached_runs());
        p.shows(FRAMES - 1);
        std::thread::sleep(Duration::from_millis(1));
    }
    p.pass(1, |_| {});
    p.pass(1, |_| {});
    // From RAM: nothing is drawn again, nor prepared to be.
    if p.colors.len() == 1 {
        assert_eq!(p.worker.frames_rendered() as i64, FRAMES);
        let prepared = p.worker.frames_prepared() as i64;
        assert!(prepared <= FRAMES + 2, "{prepared} prepared");
    }
}

/// A loop of which RAM holds three quarters: each time over about as many
/// frames are drawn as are missing. Every one was, although 186 of the 240
/// were there: as soon as there was time a frame shown later was drawn, and
/// the one just shown went for it. With every frame drawn as soon as it may
/// be, however fast the machine is.
#[test]
fn a_loop_longer_than_ram_is_not_all_drawn_again() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    const FRAMES: i64 = 240;
    const HELD: u64 = 186;
    for reverse in [false, true] {
        let mut p = Playing::new(&gpu, FrameRate::FPS_60, FRAMES);
        p.resolution = [8; 2];
        // Drawn in no time, on a slow machine too.
        p.worker.set_pace(Duration::from_millis(1));
        let range = TimeRange::new(Time::ZERO, p.rate.frame_to_time(FRAMES));
        let pass = |p: &mut Playing| {
            let before = p.worker.frames_rendered();
            for f in 0..FRAMES {
                p.settles(if reverse { FRAMES - 1 - f } else { f }, range);
            }
            (p.worker.frames_rendered() - before) as i64
        };
        assert!(pass(&mut p) >= FRAMES);
        // All of it fits.
        let again = pass(&mut p);
        let frame = p.worker.ram_bytes() / FRAMES as u64;
        p.worker.set_ram_budget(frame * HELD + frame / 2);
        let drawn = [pass(&mut p), pass(&mut p), pass(&mut p)];
        println!("reverse {reverse}: {again}, then {drawn:?} of {FRAMES} drawn again");
        if p.colors.len() == 1 {
            assert_eq!(again, 0, "reverse {reverse}");
            let missing = FRAMES - HELD as i64;
            // The gap begins a quarter of a second earlier each time over: what
            // one time over draws is more than is missing by that at most.
            assert!(
                drawn[1..].iter().all(|n| (missing..=90).contains(n)),
                "reverse {reverse}: {drawn:?} of {FRAMES} drawn again"
            );
        }
        // An edit: as many as RAM holds are drawn again at once, with the
        // playhead where it is.
        let before = p.worker.frames_rendered();
        p.h.run(
            "attr.set",
            serde_json::json!({"path": p.solid, "attr": "transform:opacity",
                "value": {"type": "float", "value": 50.0}}),
        );
        p.settles(100, range);
        let edited = p.worker.frames_rendered() - before;
        assert!(edited >= HELD - 4, "{edited} after an edit");
        // A shorter work area that does not fit either: the frames outside it
        // go for those that are missing, without waiting for the playhead.
        let (from, to) = (30, 230);
        let shorter = TimeRange::new(p.rate.frame_to_time(from), p.rate.frame_to_time(to));
        p.settles(from, shorter);
        let saved = |f: &i64| p.worker.saved_in_ram(p.rate.frame_to_time(*f));
        let held = (from..to).filter(saved).count() as u64;
        assert!(held >= HELD - 4, "{held} of the work area");
    }
}

/// The display shows every other frame: those come in time although not all
/// could be drawn as fast as they play, and the others get to RAM too.
#[test]
fn frames_the_display_steps_over_are_cached_as_well() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    const FRAMES: i64 = 120;
    let mut p = Playing::new(&gpu, FrameRate::FPS_120, FRAMES);
    p.worker.set_per_refresh(2);
    // 12 ms each: 83 of the 120 in a second.
    p.worker.slow_down(Duration::from_millis(12));
    let start = Instant::now();
    let (mut passes, mut first) = (0, Duration::ZERO);
    while p.worker.cached_runs() != (FRAMES as usize, 1) {
        passes += 1;
        assert!(passes <= 30, "{:?} cached", p.worker.cached_runs());
        p.pass(2, |_| {});
        if passes == 1 {
            first = start.elapsed();
        }
    }
    if p.colors.len() == 1 {
        // The first pass draws every other frame, in a second when they come
        // in time; at that rate all of them take twice as long.
        let due = (2.0 * first.as_secs_f64()).round() as i32 + 1;
        assert!(passes <= due, "{passes} times over the loop, not {due}");
        let drawn = p.worker.frames_rendered() as i64;
        assert!(drawn <= FRAMES + 3, "{drawn} drawn");
    }
}

/// While another person drags a value every frame is out of date before it
/// is done: the preview goes on, slower, with the frames as they were asked
/// for.
#[test]
fn slow_frames_keep_coming_through_a_stream_of_edits() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut p = Playing::new(&gpu, FrameRate::FPS_60, 30);
    p.worker.slow_down(Duration::from_millis(45));
    let start = Instant::now();
    let mut edited = 0;
    p.pass(1, |p| {
        let n = start.elapsed().as_millis() / 30;
        if n > edited {
            edited = n;
            p.h.run(
                "attr.set",
                serde_json::json!({"path": p.solid, "attr": "transform:opacity",
                    "value": {"type": "float", "value": 20.0 + (n % 60) as f64}}),
            );
        }
    });
    // 45 ms each, three at a time on their way.
    let took = start.elapsed();
    assert!(edited > 10 && took < Duration::from_secs(12), "{took:?}");
}

/// With Skip the playhead goes on without waiting: pictures that take longer
/// than playing them show when they are done.
#[test]
fn late_pictures_show_when_the_playhead_does_not_wait() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut p = Playing::new(&gpu, FrameRate::FPS_60, 600);
    p.worker.slow_down(Duration::from_millis(40));
    let start = Instant::now();
    let mut shown = Vec::new();
    // As many as it takes on a busy machine: that they come is the point.
    while shown.len() < 10 {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "{} shown: {}",
            shown.len(),
            p.worker.debug_state()
        );
        let frame = (start.elapsed().as_secs_f64() * 60.0) as i64 % 600;
        p.shows(frame);
        let time = p.worker.shown_time();
        if time.is_some() && shown.last() != Some(&time) {
            shown.push(time);
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// Frames that take long to prepare on the CPU are prepared side by side,
/// shown in order, follow an edit at once, and stop with the viewer.
#[test]
fn frames_are_prepared_side_by_side() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let (path, solid, _) = h.comp_with_layers();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    let each = Duration::from_millis(60);
    worker.slow_down_cpu(each);
    let rate = FrameRate::FPS_60;
    let range = TimeRange::new(Time::ZERO, rate.frame_to_time(600));
    let poll = |worker: &mut PlaybackPreview, h: &super::Harness, frame: i64| {
        for e in registry.snapshot() {
            if e.texture.is_some() {
                registry.set_display_handle(e.id, Some(e.id.raw()));
            }
        }
        let shown = worker.poll(
            &h.stage,
            &h.resources,
            &path,
            rate.frame_to_time(frame),
            rate,
            range,
            false,
            0,
            [1; 2],
            false,
            &h.ctx,
        );
        shown.map(|(_, actual, _)| rate.time_to_frame(actual))
    };
    // One after another, each asked for when the last one is there.
    let through =
        |worker: &mut PlaybackPreview, h: &super::Harness, frames: std::ops::Range<i64>| {
            let start = Instant::now();
            for frame in frames {
                while poll(worker, h, frame) != Some(frame) {
                    assert!(
                        start.elapsed() < Duration::from_secs(30),
                        "no frame {frame}: {}",
                        worker.debug_state()
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            start.elapsed()
        };
    through(&mut worker, &h, 0..10);
    let took = through(&mut worker, &h, 10..40);
    let lanes = worker.lanes() as u32;
    // 30 frames of 60 ms: with 5 lanes 360 ms and what the machine adds.
    let alone = each * 30;
    if lanes >= 4 {
        assert!(
            took < alone / 2,
            "{took:?} with {lanes} lanes, {alone:?} alone"
        );
    }
    // An edit: none of the frames prepared before it is shown.
    h.run(
        "attr.set",
        serde_json::json!({"path": solid, "attr": "transform:opacity",
                           "value": {"type": "float", "value": 0.0}}),
    );
    for frame in 40..50 {
        through(&mut worker, &h, frame..frame + 1);
        let shown = worker.shown_texture().unwrap();
        let image = bae_gpu::transfer::read_texture(&gpu, &shown.texture).unwrap();
        assert_eq!(image.data[3], 0, "frame {frame} is from before the edit");
    }
    assert_eq!(worker.projects_restored(), 1);
    // Another project in the same viewer.
    let mut other = super::Harness::new();
    let (other_path, _, _) = other.comp_with_layers();
    assert_eq!(other_path, path);
    let range_start = through(&mut worker, &other, 0..3);
    assert!(range_start < Duration::from_secs(10));
    assert_eq!(worker.projects_restored(), 2);
    // The viewer closes in the middle of it all: every thread ends.
    let _ = poll(&mut worker, &other, 100);
    let _ = poll(&mut worker, &other, 101);
    let threads = worker.threads_left();
    drop(worker);
    let start = Instant::now();
    while threads() {
        assert!(start.elapsed() < Duration::from_secs(10), "a thread stays");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The playhead leaves frames out (Skip, a display slower than the comp):
/// those prepared and passed over give their place to the next ones.
#[test]
fn frames_passed_over_do_not_hold_up_the_lanes() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    const FRAMES: i64 = 4000;
    let mut p = Playing::new(&gpu, FrameRate::FPS_120, FRAMES);
    p.worker.slow_down_cpu(Duration::from_millis(20));
    let start = Instant::now();
    let at = |start: Instant| (start.elapsed().as_secs_f64() * 480.0) as i64;
    while at(start) < 1000 {
        p.shows(at(start));
        std::thread::sleep(Duration::from_millis(4));
    }
    // The playhead stands still: in a loop, what it has passed is almost a
    // whole loop away, and there is enough nearer by that is missing. It goes
    // before many more are prepared (however long the machine takes for them).
    let (start, before) = (Instant::now(), p.worker.frames_prepared());
    loop {
        p.shows(1000);
        let waiting = p.worker.waiting_ahead();
        if waiting.iter().all(|until| *until < FRAMES / 2) {
            break;
        }
        let more = p.worker.frames_prepared() - before;
        assert!(more < 100, "{waiting:?} after {more} more frames");
        assert!(start.elapsed() < Duration::from_secs(60), "{waiting:?}");
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// The playhead is dragged on before any picture is done (footage on a slow
/// disk): each one that was begun shows all the same, and at last the one
/// the playhead rests on.
#[test]
fn pictures_show_while_the_playhead_is_dragged_faster_than_they_are_drawn() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut p = Playing::new(&gpu, FrameRate::FPS_60, 600);
    while !p.shows_parked(0) {
        std::thread::sleep(Duration::from_millis(1));
    }
    p.worker.slow_down(Duration::from_millis(60));
    let (start, before) = (Instant::now(), p.worker.frames_rendered());
    let (mut shown, mut frame, mut drawn) = (Vec::new(), 0, 0);
    while drawn < 20 && frame < 590 {
        frame = 3 * (start.elapsed().as_secs_f64() * 30.0) as i64;
        p.shows_parked(frame);
        let time = p.worker.shown_time();
        if time.is_some() && shown.last() != Some(&time) {
            shown.push(time);
        }
        drawn = p.worker.frames_rendered() - before;
        std::thread::sleep(Duration::from_millis(4));
    }
    // All but the last, unless this thread looked too late. How many there are is up
    // to the machine.
    let count = shown.len() as u64;
    // (Where a processor draws, with a thousand tests beside it, it may be a few.)
    let slow = gpu.adapter_info().device_type == bae_gpu::wgpu::DeviceType::Cpu;
    let enough = if slow { count > 0 } else { 2 * count >= drawn };
    assert!(drawn > 1 && enough, "{count} of {drawn} shown");
    assert!(shown.is_sorted(), "{shown:?}");
    while !p.shows_parked(frame) {
        assert!(start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Frames in RAM show in time while those after them are being drawn.
#[test]
fn frames_in_ram_do_not_wait_behind_the_ones_being_drawn() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    const CACHED: i64 = 20;
    let mut p = Playing::new(&gpu, FrameRate::FPS_60, 600);
    p.worker.slow_down(Duration::from_millis(5));
    let start = Instant::now();
    while p.worker.cached_runs().0 < CACHED as usize {
        p.shows(0);
        assert!(start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(1));
    }
    p.worker.slow_down(Duration::from_millis(300));
    let start = Instant::now();
    for frame in 1..CACHED - 4 {
        while !p.shows(frame) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    // One at a time behind the others: 0.3 s each.
    let took = start.elapsed();
    assert!(took < Duration::from_secs(2), "{took:?}");
}

/// The comp stands still on screen: every lane compiles it before it plays,
/// and again after an edit.
#[test]
fn the_lanes_know_the_comp_before_it_plays() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut p = Playing::new(&gpu, FrameRate::FPS_60, 60);
    let deadline = crate::tests::hang_deadline();
    let still = |p: &mut Playing, times: u64| {
        while !p.shows_parked(3) || p.worker.lanes_readied() < times {
            assert!(Instant::now() < deadline, "{}", p.worker.debug_state());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    still(&mut p, 0);
    // The one that drew the picture knows it.
    let others = p.worker.lanes() as u64 - 1;
    still(&mut p, others);
    let drawn = p.worker.frames_rendered();
    let solid = p.solid.clone();
    p.h.run(
        "attr.set",
        serde_json::json!({"path": solid, "attr": "transform:opacity",
            "value": {"type": "float", "value": 40.0}}),
    );
    still(&mut p, 2 * others);
    if p.colors.len() == 1 {
        assert_eq!(p.worker.frames_rendered(), drawn + 1, "only the picture");
    }
}

/// A picture that stays for several frames (footage of a lower rate, a still)
/// is drawn once, takes the memory of one, and is every one of them.
#[test]
fn frames_that_show_the_same_picture_are_drawn_once() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    const FRAMES: i64 = 60;
    let mut p = Playing::new(&gpu, FrameRate::FPS_60, FRAMES);
    // Ten a second: 6 frames each.
    p.h.run(
        "attr.set_expression",
        serde_json::json!({"path": p.solid, "attr": "transform:rotation",
            "source": "Math.floor(time * 10 + 0.001) * 9"}),
    );
    p.pass(1, |_| {});
    let deadline = Instant::now() + Duration::from_secs(30);
    while p.worker.cached_runs() != (FRAMES as usize, 1) {
        assert!(Instant::now() < deadline, "{:?}", p.worker.cached_runs());
        p.shows(FRAMES - 1);
        std::thread::sleep(Duration::from_millis(1));
    }
    if p.colors.len() == 1 {
        let drawn = p.worker.frames_rendered();
        assert!((10..=14).contains(&drawn), "{drawn} drawn");
    }
    // From RAM: the same within the six, another after them.
    let mut picture = |frame| {
        while !p.shows(frame) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        let shown = p.worker.shown_texture().unwrap();
        bae_gpu::transfer::read_texture(&gpu, &shown.texture)
            .unwrap()
            .data
    };
    let first = picture(12);
    assert!((13..18).all(|frame| picture(frame) == first));
    assert!(picture(18) != first && picture(11) != first);
}
