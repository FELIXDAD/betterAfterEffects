use super::*;
use crate::common::EvalCache;
use crate::gpu_preview::GpuPreview;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{AuthorId, CommandRegistry, Keyframe, Value};
use bae_render::fixture::SceneBuilder;
use serde_json::json;

fn alpha(rgba: &[u8]) -> Vec<u8> {
    let (pixels, _) = rgba.as_chunks::<4>();
    pixels.iter().map(|pixel| pixel[3]).collect()
}

fn export_alpha(gpu: &Arc<GpuContext>, stage: &Stage, comp: &PrimPath, frame: i64) -> Vec<u8> {
    export_with_switches(gpu, stage, comp, frame, true)
}

fn export_with_switches(
    gpu: &Arc<GpuContext>,
    stage: &Stage,
    comp: &PrimPath,
    frame: i64,
    nested_switches: bool,
) -> Vec<u8> {
    // As the viewer shows it.
    export_as(gpu, stage, comp, frame, nested_switches, |item| {
        assert!(super::templates::apply_render(
            item,
            &bae_motion::query::comp_info(stage, comp).unwrap(),
            None,
            "Current Settings",
        ));
    })
}

fn export_as(
    gpu: &Arc<GpuContext>,
    stage: &Stage,
    comp: &PrimPath,
    frame: i64,
    nested_switches: bool,
    set: impl FnOnce(&mut QueueItem),
) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("frame.png");
    let queue = SharedRenderQueue::default();
    {
        let mut q = queue.lock();
        let id = q.add(
            &bae_motion::query::comp_info(stage, comp).unwrap(),
            dir.path(),
        );
        let item = q.item_mut(id).unwrap();
        set(item);
        item.outputs[0].set_format(bae_render::ExportFormat::Png);
        item.outputs[0].output = file.to_string_lossy().into_owned();
        item.outputs[0].channels = Channels::RgbAlpha;
        (item.start, item.end) = (frame, frame);
        assert!(q.begin());
    }
    let mut evaluator = bae_render::AnimEvaluator::new(None);
    evaluator.set_nested_switches(nested_switches);
    run_worker(
        &queue,
        &crate::preview_snapshot::PreviewSnapshot::take(stage),
        gpu.clone(),
        &[],
        None,
        evaluator,
        None,
    );
    let (w, h, rgba) = bae_render::png_out::read_rgba8(&file).unwrap();
    assert_eq!((w, h), (120, 40));
    alpha(&rgba)
}

#[test]
fn motion_blur_preview_and_export() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_30;
    let mut scene = SceneBuilder::new();
    let comp = scene.comp("main", 120, 40, rate, Time::ONE_SECOND).unwrap();
    let layer = scene
        .solid_layer(&comp, "white", [1.0; 4], [20, 20], [40.0, 10.0])
        .unwrap();
    for path in [&comp, &layer] {
        scene.set(path, "motion_blur", Value::Bool(true)).unwrap();
    }
    let mut stage = scene.into_stage();
    let resources = Resources::new();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut preview = GpuPreview::with(gpu.clone(), registry.clone());
    registry.set_display_handle(preview.viewport(), Some(1));
    let mut eval = EvalCache::default();
    let mut preview_alpha = |stage: &Stage, frame| {
        let ec = eval
            .get(stage)
            .evaluate_comp(stage, &comp, rate.frame_to_time(frame))
            .unwrap();
        preview
            .frame(&resources, stage, &ec, [1; 2], None, false)
            .unwrap();
        let published = registry.get(preview.viewport()).unwrap();
        let pixels = bae_gpu::transfer::read_texture(&gpu, published.view.texture()).unwrap();
        alpha(&pixels.data)
    };
    let partial = |row: &[u8]| row.iter().filter(|&a| (1..255).contains(a)).count();
    let still = preview_alpha(&stage, 1);
    assert_eq!(still, export_alpha(&gpu, &stage, &comp, 1));
    assert_eq!(partial(&still), 0);
    assert_eq!(still.iter().filter(|&&a| a == 255).count(), 20 * 20);

    // Keep the middle frame's position unchanged while adding 30 px/frame of motion.
    let commands = CommandRegistry::with_builtins();
    let author = AuthorId::new("user:animator").unwrap();
    let edit = |stage: &mut Stage, id, params| {
        commands.execute(stage, &author, id, params).unwrap();
    };
    for (frame, x) in [(0, 20.0), (2, 80.0)] {
        let key = Keyframe::linear(Value::Vec3([x, 20.0, 0.0]));
        edit(
            &mut stage,
            "key.set",
            json!({"path": layer, "attr": "transform:position", "time": rate.frame_to_time(frame).flicks(), "keyframe": key}),
        );
    }
    let moving = export_alpha(&gpu, &stage, &comp, 1);
    let middle_row = &moving[20 * 120..21 * 120];
    assert_eq!(partial(&middle_row[..50]), 15);
    assert_eq!(partial(&middle_row[50..]), 15);
    assert_eq!(preview_alpha(&stage, 1), moving, "immediately after keying");
    for (comp_on, layer_on) in [(false, false), (true, false), (false, true), (true, true)] {
        for (path, on) in [(&comp, comp_on), (&layer, layer_on)] {
            edit(
                &mut stage,
                "attr.set",
                json!({"path": path, "attr": "motion_blur", "value": Value::Bool(on)}),
            );
        }
        let preview = preview_alpha(&stage, 1);
        let png = export_alpha(&gpu, &stage, &comp, 1);
        let expected = if comp_on && layer_on { &moving } else { &still };
        assert_eq!(&png, expected, "PNG: comp={comp_on} layer={layer_on}");
        assert_eq!(preview, png, "preview: comp={comp_on} layer={layer_on}");
    }
    assert_eq!(
        preview_alpha(&stage, 0),
        export_alpha(&gpu, &stage, &comp, 0)
    );
    assert_eq!(preview_alpha(&stage, 1), moving, "forward playback");
    assert_eq!(
        preview_alpha(&stage, 2),
        export_alpha(&gpu, &stage, &comp, 2)
    );
    assert_eq!(preview_alpha(&stage, 1), moving, "backward seek");

    edit(
        &mut stage,
        "key.remove",
        json!({"path": layer, "attr": "transform:position", "time": rate.frame_to_time(2).flicks()}),
    );
    let stopped = export_alpha(&gpu, &stage, &comp, 1);
    assert_eq!(partial(&stopped), 0);
    assert_eq!(stopped[20 * 120 + 20], 255);
    assert_eq!(
        preview_alpha(&stage, 1),
        stopped,
        "after deleting the end key"
    );
    stage.undo(&author).unwrap();
    assert_eq!(export_alpha(&gpu, &stage, &comp, 1), moving);
    assert_eq!(preview_alpha(&stage, 1), moving, "undo");
    stage.redo(&author).unwrap();
    assert_eq!(export_alpha(&gpu, &stage, &comp, 1), stopped);
    assert_eq!(preview_alpha(&stage, 1), stopped, "redo");
}

/// AE 26.2.1: layers of a nested comp blur by their own switches and its
/// Enable Motion Blur, in the viewer and the render queue; neither the switch
/// of the pre-comp layer nor the comp around it takes that away.
#[test]
fn nested_layers_blur_whatever_the_pre_comp_layer_has() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_30;
    let mut scene = SceneBuilder::new();
    let outer = scene
        .comp("outer", 120, 40, rate, Time::ONE_SECOND)
        .unwrap();
    let middle = scene
        .comp("middle", 120, 40, rate, Time::ONE_SECOND)
        .unwrap();
    let inner = scene
        .comp("inner", 120, 40, rate, Time::ONE_SECOND)
        .unwrap();
    let top = scene
        .layer(&outer, "Middle", "pre_comp", Some(&middle))
        .unwrap();
    let sub = scene
        .layer(&middle, "Inner", "pre_comp", Some(&inner))
        .unwrap();
    let solid = scene
        .solid_layer(&inner, "moving", [1.; 4], [20, 20], [20., 10.])
        .unwrap();
    for item in [&inner, &solid] {
        scene.set(item, "motion_blur", Value::Bool(true)).unwrap();
    }
    for item in [&outer, &middle, &top, &sub] {
        scene.set(item, "motion_blur", Value::Bool(false)).unwrap();
    }
    for (frame, x) in [(0, 20.), (2, 80.)] {
        scene
            .key(
                &solid,
                "transform:position",
                rate.frame_to_time(frame),
                Value::Vec3([x, 20., 0.]),
            )
            .unwrap();
    }
    let stage = scene.into_stage();
    let mut resources = Resources::new();
    let prefs = Arc::new(bae_prefs::PrefsStore::new(bae_prefs::Preferences::default()));
    resources.insert(prefs.clone());
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut preview = GpuPreview::with(gpu.clone(), registry.clone());
    registry.set_display_handle(preview.viewport(), Some(1));
    let ec = bae_anim::evaluate_comp(&stage, &outer, rate.frame_to_time(1)).unwrap();
    for enabled in [true, false, true] {
        let mut settings = (*prefs.current()).clone();
        settings.set("composition.switches_affect_nested_comps", enabled);
        prefs.set(settings).unwrap();
        preview
            .frame(&resources, &stage, &ec, [1; 2], None, false)
            .unwrap();
        let published = registry.get(preview.viewport()).unwrap();
        let pixels = bae_gpu::transfer::read_texture(&gpu, published.view.texture()).unwrap();
        let shown = alpha(&pixels.data);
        assert!(shown.iter().any(|&a| (1..255).contains(&a)));
        assert_eq!(
            shown,
            export_with_switches(&gpu, &stage, &outer, 1, enabled)
        );
    }
}

/// Render Settings ▸ Motion Blur (AE 26.2.1): Best Settings has it on for the checked layers, even
/// where the comps' Enable Motion Blur is off; Current Settings goes by the comps; Draft Settings
/// has none. The window, scripts and templates have the same three.
#[test]
fn the_render_settings_say_whether_layers_blur() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_30;
    let mut scene = SceneBuilder::new();
    let [inner, comp] =
        ["inner", "main"].map(|name| scene.comp(name, 120, 40, rate, Time::ONE_SECOND).unwrap());
    scene.layer(&comp, "pre", "pre_comp", Some(&inner)).unwrap();
    let layer = scene
        .solid_layer(&inner, "white", [1.0; 4], [20, 20], [20.0, 10.0])
        .unwrap();
    scene.set(&layer, "motion_blur", Value::Bool(true)).unwrap();
    for (frame, x) in [(0, 20.0), (2, 80.0)] {
        let at = Value::Vec3([x, 20.0, 0.0]);
        scene
            .key(&layer, "transform:position", rate.frame_to_time(frame), at)
            .unwrap();
    }
    for comp_on in [false, true] {
        for comp in [&inner, &comp] {
            scene
                .set(comp, "motion_blur", Value::Bool(comp_on))
                .unwrap();
        }
        let stage = scene.stage();
        let info = bae_motion::query::comp_info(stage, &comp).unwrap();
        let blurs = |set: &dyn Fn(&mut QueueItem)| {
            let shown = export_as(&gpu, stage, &comp, 1, true, set);
            shown.iter().any(|a| (1..255).contains(a))
        };
        assert!(blurs(&|_| {}), "a new item, comps {comp_on}");
        for (template, expected) in [
            ("Best Settings", true),
            ("Current Settings", comp_on),
            ("Draft Settings", false),
        ] {
            let set = |item: &mut QueueItem| {
                assert!(super::templates::apply_render(item, &info, None, template));
                let now = super::templates::Render::capture(item);
                assert_eq!(
                    super::templates::render_name(item, &now, None),
                    Some(tr(template))
                );
                item.resolution = QueueResolution::Full;
            };
            assert_eq!(blurs(&set), expected, "{template}, comps {comp_on}");
        }
        for (used, _) in SWITCH_USES {
            let expected = match used {
                SwitchUse::Current => comp_on,
                SwitchUse::Checked => true,
                SwitchUse::Off => false,
            };
            assert_eq!(
                blurs(&|item| item.motion_blur = used),
                expected,
                "{used:?}, {comp_on}"
            );
        }
    }
    // Templates saved before the two were stored have what the window showed then.
    let old = r#"{"span":"WorkArea","resolution":"Full"}"#;
    let old: super::templates::Render = serde_json::from_str(old).unwrap();
    assert_eq!(
        [old.motion_blur, old.frame_blending],
        [SwitchUse::Checked; 2]
    );
    let kept = super::templates::Render {
        motion_blur: SwitchUse::Off,
        frame_blending: SwitchUse::Current,
        ..old
    };
    let text = serde_json::to_string(&kept).unwrap();
    assert_eq!(
        serde_json::from_str::<super::templates::Render>(&text).unwrap(),
        kept
    );
}
