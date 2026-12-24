//! A second editor and the actual GPU playback pipeline (including RAM hits).
use crate::playback::PlaybackPreview;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{
    FrameRate, Keyframe, PrimPath, Stage, Sublayer, SublayerId, Time, TimeRange, Value,
};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn common_expressions_and_random_remote_edits_match_a_fresh_render() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_30;
    let mut h = super::Harness::new();
    let mut modules = bae_app::AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    let mut app = modules.build();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    let comp: PrimPath = serde_json::from_value(
        h.run("comp.create", json!({"width":64,"height":64,"fps":30}))["path"].clone(),
    )
    .unwrap();
    let layers: Vec<_> = (0..300)
        .map(|i| {
            if i < 239 {
                json!({"comp":comp, "kind":"null", "name":format!("L{i}")})
            } else {
                json!({"comp":comp, "kind":"solid", "name":format!("L{i}"),
                "color":if i == 299 {[1., 0., 0., 1.]} else {[0., 0., 1., 1.]},
                "size":if i == 299 {[32,32]} else {[16,16]}})
            }
        })
        .collect();
    let paths: Vec<PrimPath> = serde_json::from_value(
        h.run("layer.create_many", json!({"layers":layers}))["paths"].clone(),
    )
    .unwrap();
    let (_, other, _) = h.comp_with_layers();
    let (control, hidden, parent, visible) = (&paths[0], &paths[1], &paths[2], &paths[239]);
    let alternate = &paths[3];
    for p in [control, hidden, alternate] {
        h.run(
            "attr.set",
            json!({"path":p,"attr":"enabled","value":Value::Bool(false)}),
        );
    }
    let slider: PrimPath = serde_json::from_value(
        h.run(
            "effect.apply",
            json!({"layers":[control],"match_name":"ADBE Slider Control"}),
        )["effects"][0]
            .clone(),
    )
    .unwrap();
    h.run(
        "attr.set",
        json!({"path":slider,"attr":"param:0001","value":Value::Float(20.)}),
    );
    let opacity = "transform:opacity";
    h.run(
        "attr.set",
        json!({"path":control,"attr":opacity,"value":Value::Float(100.)}),
    );
    h.run(
        "attr.set",
        json!({"path":alternate,"attr":opacity,"value":Value::Float(84.)}),
    );
    for (i, p) in paths[240..].iter().enumerate() {
        let source = match i % 5 {
            0 => "wiggle(2, 12)",
            1 => {
                h.run(
                    "layer.set_parent",
                    json!({"layers":[p],"parent":parent,"keep_transform":false}),
                );
                "clamp(parent.opacity, 10, 80)"
            }
            2 => {
                for (n, value) in [(0, 12.), (2, 32.)] {
                    h.run("key.set", json!({"path":p,"attr":opacity,"time":rate.frame_to_time(n),"keyframe":Keyframe::linear(Value::Float(value))}));
                }
                "loopOut('cycle')"
            }
            3 => "linear(time - index * 0.001, 0, 0.3, 0, 50)",
            _ => {
                "time < 0.1 ? 50 : (thisComp.layer('L0').opacity.value > 50 ? thisComp.layer('L0').effect(1)(1).value : thisComp.layer('L3').opacity.value)"
            }
        };
        h.run(
            "attr.set_expression",
            json!({"path":p,"attr":opacity,"source":source}),
        );
    }
    let root = SublayerId::root();
    let mut peer = Stage::from_sublayers(vec![
        Sublayer::from_snapshot(
            root.clone(),
            &h.stage.sublayer(&root).unwrap().export_snapshot().unwrap(),
        )
        .unwrap(),
    ])
    .unwrap();
    let mut edit = |h: &mut super::Harness, path: &PrimPath, v: f64| {
        let attr = if path == &slider {
            "param:0001"
        } else {
            opacity
        };
        h.reg
            .execute(
                &mut peer,
                &h.author,
                "attr.set",
                json!({"path":path,"attr":attr,"value":Value::Float(v)}),
            )
            .unwrap();
        let blob = peer
            .sublayer(&root)
            .unwrap()
            .export_updates(&h.stage.sublayer(&root).unwrap().version())
            .unwrap();
        assert!(!h.stage.import_updates(&root, &blob).unwrap().is_empty());
    };
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    // Frames of its own: other tests' viewers push out shared ones.
    worker.set_ram_budget(1 << 30);
    let frame =
        |w: &mut PlaybackPreview, h: &super::Harness, n| pixels(&gpu, &registry, w, h, &comp, n);
    let early = frame(&mut worker, &h, 0);
    let generation = worker.scene_generation();
    let checks = worker.kept_frames();
    for p in [hidden, &other] {
        edit(&mut h, p, 28.);
        assert_eq!(early.0, frame(&mut worker, &h, 0).0);
        assert_eq!(generation, worker.scene_generation());
        assert_eq!(checks, worker.kept_frames());
    }
    // The branch that reads the slider has not run yet.
    edit(&mut h, &slider, 45.);
    assert_eq!(early.0, frame(&mut worker, &h, 0).0);
    let late = frame(&mut worker, &h, 7);
    let (evaluation, trace) = bae_anim::Evaluator::new()
        .evaluate_comp_traced(&h.stage, &comp, rate.frame_to_time(7))
        .unwrap();
    assert!(
        trace.touched_by(&bae_model::Change::AttrChanged {
            path: slider.clone(),
            attr: "param:0001".into(),
            range: TimeRange::ALL
        }),
        "opacity {} {trace:?}",
        evaluation.layers[0].opacity
    );
    edit(&mut h, &slider, 84.);
    let direct = frame(&mut worker, &h, 7);
    assert!(late.1 != direct.1);
    // Switch to an input with identical pixels, then change just that
    // input. Confirming an unchanged frame must also update its reads.
    edit(&mut h, control, 10.);
    assert_eq!(direct.0, frame(&mut worker, &h, 7).0);
    edit(&mut h, alternate, 12.);
    assert!(direct.1 != frame(&mut worker, &h, 7).1);
    assert_eq!(early.0, frame(&mut worker, &h, 0).0);
    let generation = worker.scene_generation();
    edit(&mut h, visible, 62.);
    frame(&mut worker, &h, 0);
    assert_eq!(generation, worker.scene_generation());

    // Mix cache hits with edits to the conditional input and visible layers.
    // A new viewer each time cannot share the other viewer's evaluator or frames.
    let mut rng = 17_u32;
    let mut random = || {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        rng
    };
    let targets = [hidden, &other, &slider, visible, parent, control, alternate];
    let mut hits = 0;
    for _ in 0..16 {
        let n = [0, 1, 5, 7][random() as usize % 4];
        let before = frame(&mut worker, &h, n);
        let p = targets[random() as usize % targets.len()];
        edit(&mut h, p, (random() % 9000) as f64 / 100. + 1.);
        let (id, cached) = frame(&mut worker, &h, n);
        hits += usize::from(id == before.0);
        let mut fresh = PlaybackPreview::new(gpu.clone(), registry.clone());
        let (_, redrawn) = frame(&mut fresh, &h, n);
        assert!(
            cached == redrawn,
            "different pixels at {n} after editing {p}"
        );
    }
    assert!(hits != 0);
}

fn pixels(
    gpu: &bae_gpu::GpuContext,
    registry: &ViewportTextureRegistry,
    w: &mut PlaybackPreview,
    h: &super::Harness,
    comp: &PrimPath,
    n: i64,
) -> (u64, Vec<u8>) {
    let rate = FrameRate::FPS_30;
    let time = rate.frame_to_time(n);
    let deadline = crate::tests::hang_deadline();
    loop {
        for item in registry.snapshot() {
            if item.texture.is_some() {
                registry.set_display_handle(item.id, Some(item.id.raw()));
            }
        }
        if let Some((handle, actual)) = w
            .poll(
                &h.stage,
                &h.resources,
                comp,
                time,
                rate,
                TimeRange::new(Time::ZERO, rate.frame_to_time(12)),
                false,
                0,
                [1; 2],
                true,
                &h.ctx,
            )
            .map(|(image, actual, errors)| {
                assert!(errors.is_empty(), "{errors:?}");
                (image.handle, actual)
            })
            && actual == time
            && w.displayed_cached_frame(time)
        {
            let pixels = bae_gpu::transfer::read_texture(gpu, &w.shown_texture().unwrap().texture)
                .unwrap()
                .data;
            return (handle, pixels);
        }
        assert!(Instant::now() < deadline, "{}", w.debug_state());
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn nested_remapped_motion_blur_keeps_only_unaffected_frames() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let mut comps = Vec::new();
    for i in 0..4 {
        let path: PrimPath = serde_json::from_value(
            h.run(
                "comp.create",
                json!({"width":64,"height":64,"fps":30,"name":format!("C{i}")}),
            )["path"]
                .clone(),
        )
        .unwrap();
        comps.push(path);
    }
    let set = |h: &mut super::Harness, p: &PrimPath, attr: &str, v: Value| {
        h.run("attr.set", json!({"path":p,"attr":attr,"value":v}));
    };
    let mut instances = Vec::new();
    for (i, c) in comps.iter().enumerate() {
        set(&mut h, c, "motion_blur", Value::Bool(true));
        set(&mut h, c, "motion_blur_samples", Value::Int(4));
        if let Some(source) = comps.get(i + 1) {
            let layer: PrimPath = serde_json::from_value(
                h.run(
                    "layer.create",
                    json!({"comp":c,"kind":"pre_comp","source":source}),
                )["path"]
                    .clone(),
            )
            .unwrap();
            set(&mut h, &layer, "motion_blur", Value::Bool(true));
            instances.push(layer);
        }
    }
    set(&mut h, &instances[0], "stretch", Value::Float(200.));
    set(
        &mut h,
        &instances[2],
        "time_remap_enabled",
        Value::Bool(true),
    );
    set(
        &mut h,
        &instances[2],
        "time_remap",
        Value::Time(Time::ONE_SECOND),
    );
    let inner = &comps[3];
    let layer = |h: &mut super::Harness, name: &str, kind: &str| -> PrimPath {
        serde_json::from_value(
            h.run(
                "layer.create",
                json!({"comp":inner,"kind":kind,"name":name,"size":[38,14],"color":[1.,0.,0.,1.]}),
            )["path"]
                .clone(),
        )
        .unwrap()
    };
    let driver = layer(&mut h, "Driver", "null");
    let shutter = layer(&mut h, "Shutter", "null");
    let unrelated = layer(&mut h, "Unrelated", "null");
    let bar = layer(&mut h, "Bar", "solid");
    for p in [&driver, &shutter, &unrelated] {
        set(&mut h, p, "enabled", Value::Bool(false));
    }
    let opacity = "transform:opacity";
    set(&mut h, &driver, opacity, Value::Float(60.));
    set(&mut h, &bar, "motion_blur", Value::Bool(true));
    h.run(
        "attr.set_expression",
        json!({"path":bar,"attr":opacity,"source":"thisComp.layer('Driver').opacity.value"}),
    );
    // Only the negative shutter samples take this branch. The center is at 1s.
    h.run("attr.set_expression",json!({"path":bar,"attr":"transform:rotation","source":"time < 1 ? thisComp.layer('Shutter').opacity.value : 0"}));
    let published: PrimPath = serde_json::from_value(
        h.run("essential.add", json!({"path":instances[2],"attr":opacity}))["path"].clone(),
    )
    .unwrap();
    let attr = bae_model::essential::override_attr(&published);
    let override_layer = &instances[1];
    h.run(
        "attr.set_at",
        json!({"path":override_layer,"attr":attr,"time":0,"value":Value::Float(80.)}),
    );
    let root = SublayerId::root();
    let mut peer = Stage::from_sublayers(vec![
        Sublayer::from_snapshot(
            root.clone(),
            &h.stage.sublayer(&root).unwrap().export_snapshot().unwrap(),
        )
        .unwrap(),
    ])
    .unwrap();
    let mut edit = |h: &mut super::Harness, p: &PrimPath, v: f64| {
        let name = if p == override_layer { &attr } else { opacity };
        h.reg
            .execute(
                &mut peer,
                &h.author,
                "attr.set",
                json!({"path":p,"attr":name,"value":Value::Float(v)}),
            )
            .unwrap();
        let blob = peer
            .sublayer(&root)
            .unwrap()
            .export_updates(&h.stage.sublayer(&root).unwrap().version())
            .unwrap();
        assert!(!h.stage.import_updates(&root, &blob).unwrap().is_empty());
    };
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    let frame = |w: &mut PlaybackPreview, h: &super::Harness, n| {
        pixels(&gpu, &registry, w, h, &comps[0], n)
    };
    let initial = frame(&mut worker, &h, 6);
    let generation = worker.scene_generation();
    let checks = worker.kept_frames();
    edit(&mut h, &unrelated, 48.);
    assert_eq!(frame(&mut worker, &h, 6).0, initial.0);
    assert_eq!(generation, worker.scene_generation());
    assert_eq!(checks, worker.kept_frames());
    let mut previous = initial.1;
    for (p, v) in [(&driver, 92.), (&shutter, 70.), (override_layer, 32.)] {
        edit(&mut h, p, v);
        let now = frame(&mut worker, &h, 6).1;
        assert!(now != previous, "{p} should change pixels");
        previous = now;
    }
    let mut seed = 523u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 8
    };
    for _ in 0..12 {
        let n = i64::from(random() % 10);
        frame(&mut worker, &h, n);
        let target = [&driver, &unrelated, &shutter, override_layer][random() as usize % 4];
        edit(&mut h, target, f64::from(random() % 9900) / 100.);
        let cached = frame(&mut worker, &h, n).1;
        let mut fresh = PlaybackPreview::new(gpu.clone(), registry.clone());
        assert!(
            frame(&mut fresh, &h, n).1 == cached,
            "frame {n} after editing {target}"
        );
    }
}

/// Enable Motion Blur reaches the comps in the comp: their frames are drawn again at once, those
/// that do not show such a comp stay in the cache.
#[test]
fn a_comp_switch_drops_only_the_frames_that_show_it() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = super::Harness::new();
    let made = |h: &mut super::Harness, id: &str, params| -> PrimPath {
        serde_json::from_value(h.run(id, params)["path"].clone()).unwrap()
    };
    let [outer, inner, apart] = ["Outer", "Inner", "Apart"].map(|name| {
        let comp = json!({"width":64,"height":64,"fps":30,"name":name});
        made(&mut h, "comp.create", comp)
    });
    let within = json!({"comp":outer,"kind":"pre_comp","source":inner});
    made(&mut h, "layer.create", within);
    for comp in [&inner, &apart] {
        let bar = json!({"comp":comp,"kind":"solid","size":[12,12],"color":[1.,0.,0.,1.]});
        let bar = made(&mut h, "layer.create", bar);
        h.run(
            "attr.set",
            json!({"path":bar,"attr":"motion_blur","value":Value::Bool(true)}),
        );
        let source = "[10 + 300 * time, 32]";
        h.run(
            "attr.set_expression",
            json!({"path":bar,"attr":"transform:position","source":source}),
        );
    }
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    let switch = |h: &mut super::Harness, comp: &PrimPath, on: bool| {
        h.run(
            "comp.set_switch",
            json!({"comp":comp,"switch":"motion_blur","on":on,"nested":true}),
        );
    };
    let sharp = pixels(&gpu, &registry, &mut worker, &h, &outer, 3);
    switch(&mut h, &apart, true);
    let same = pixels(&gpu, &registry, &mut worker, &h, &outer, 3);
    assert_eq!(same.0, sharp.0, "the frame in the cache");
    switch(&mut h, &outer, true);
    let blurred = pixels(&gpu, &registry, &mut worker, &h, &outer, 3);
    assert!(blurred.1 != sharp.1, "the nested layer blurs");
    h.stage.undo(&h.author).unwrap();
    let back = pixels(&gpu, &registry, &mut worker, &h, &outer, 3);
    assert!(back.1 == sharp.1, "undone");
}
