use super::gpu::{Matcher, Options, Region};
use bae_gpu::WarmUp;

/// Held by the tests that keep the GPU at work for long: on a software GPU
/// one waits in its queue for over a minute behind another.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ALONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The next of `job`'s updates, after `got` frames.
fn next(job: &super::worker::Job, got: usize) -> super::worker::Update {
    use std::sync::mpsc::RecvTimeoutError;
    let mut patience = crate::tests::Patience::new(got);
    loop {
        let tick = std::time::Duration::from_millis(100);
        match job.updates.recv_timeout(tick) {
            Ok(update) => return update,
            Err(RecvTimeoutError::Timeout) => patience.check(got, "tracking"),
            Err(RecvTimeoutError::Disconnected) => panic!("the analysis is gone"),
        }
    }
}

#[test]
fn background_analysis_follows_motion_inside_a_precomp() {
    let _alone = alone();
    use bae_model::{AuthorId, CommandRegistry, FrameRate, PrimPath, Time, Value};
    use bae_ui::{PanelContext, PanelId, PanelRequests};
    use serde_json::json;
    use std::sync::Arc;
    let Some(gpu) = shared_context() else {
        return;
    };
    let mut scene = bae_render::fixture::SceneBuilder::new();
    let fps = FrameRate::FPS_30;
    let dt = fps.frame_duration();
    let nested = scene.comp("source", 64, 48, fps, Time::ONE_SECOND).unwrap();
    let dot = scene
        .solid_layer(&nested, "dot", [1., 1., 1., 1.], [8, 8], [24., 20.])
        .unwrap();
    for n in 0..3 {
        scene
            .key(
                &dot,
                "transform:position",
                Time(dt.0 * n),
                Value::Vec3([28. + 3. * n as f64, 24., 0.]),
            )
            .unwrap();
    }
    let comp = scene.comp("main", 64, 48, fps, Time::ONE_SECOND).unwrap();
    let source = scene
        .layer(&comp, "plate", "pre_comp", Some(&nested))
        .unwrap();
    scene
        .set(&source, "out_point", Value::Time(Time(3 * dt.0)))
        .unwrap();
    let mut stage = scene.into_stage();
    let mut registry = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut registry);
    let author = AuthorId::new("user:tracker").unwrap();
    let track = registry
        .execute(
            &mut stage,
            &author,
            "tracker.create",
            json!({"layer":source,"center":[28,24]}),
        )
        .unwrap()
        .output;
    let track = PrimPath::new(track.as_str().unwrap()).unwrap();
    let cache = Arc::new(super::gpu::TrackingGpu::default());
    cache.run(&gpu).unwrap();
    let mut resources = bae_app::Resources::new();
    resources.insert(gpu);
    resources.insert(cache);
    let mut requests = PanelRequests::default();
    let id = PanelId::new("tracker");
    let cx = PanelContext::new(&id, "Tracker", &stage, &author, &resources, &mut requests);
    let job =
        super::worker::start(&cx, &egui::Context::default(), &track, Time::ZERO, 1, false).unwrap();
    let mut frames = Vec::new();
    loop {
        match next(&job, frames.len()) {
            super::worker::Update::Frame(f) => frames.push(f),
            super::worker::Update::Mask(..) => unreachable!(),
            super::worker::Update::End(result) => {
                result.unwrap();
                break;
            }
        }
    }
    assert_eq!(frames.len(), 3);
    for (i, f) in frames.iter().enumerate() {
        assert_eq!(f.time, Time(i as i64 * dt.0));
        let p = &f.points[0];
        assert!(
            (p.center[0] - 28. - 3. * i as f64).abs() < 0.3 && p.confidence > 99.,
            "{p:?}"
        );
    }
    registry
        .execute(
            &mut stage,
            &author,
            "tracker.record",
            json!({"tracker":track,"frames":frames}),
        )
        .unwrap();
    let point = bae_motion::tracker::points(&stage, &track).remove(0);
    assert_eq!(
        stage
            .prim(&point)
            .unwrap()
            .attr("attach_point")
            .unwrap()
            .keyframes
            .len(),
        3
    );
}
/// Track Mask: a mask around a dot moving 3 px a frame inside a precomp
/// follows it, a key per frame from the start frame on.
#[test]
fn mask_tracking_follows_the_image_inside_the_mask() {
    let _alone = alone();
    use bae_model::{AuthorId, BezierPath, CommandRegistry, FrameRate, PrimPath, Time, Value};
    use bae_ui::{PanelContext, PanelId, PanelRequests};
    use serde_json::json;
    use std::sync::Arc;
    let Some(gpu) = shared_context() else {
        return;
    };
    let mut scene = bae_render::fixture::SceneBuilder::new();
    let fps = FrameRate::FPS_30;
    let dt = fps.frame_duration();
    let nested = scene.comp("source", 96, 64, fps, Time::ONE_SECOND).unwrap();
    let dot = scene
        .solid_layer(&nested, "dot", [1., 1., 1., 1.], [10, 10], [40., 30.])
        .unwrap();
    for n in 0..4 {
        scene
            .key(
                &dot,
                "transform:position",
                Time(dt.0 * n),
                Value::Vec3([40. + 3. * n as f64, 30., 0.]),
            )
            .unwrap();
    }
    let comp = scene.comp("main", 96, 64, fps, Time::ONE_SECOND).unwrap();
    let plate = scene
        .layer(&comp, "plate", "pre_comp", Some(&nested))
        .unwrap();
    scene
        .set(&plate, "out_point", Value::Time(Time(4 * dt.0)))
        .unwrap();
    let mut stage = scene.into_stage();
    let mut registry = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut registry);
    let author = AuthorId::new("user:tracker").unwrap();
    let mask = registry
        .execute(
            &mut stage,
            &author,
            "mask.create",
            json!({"layer": plate, "kind": "rect", "position": [40.0, 30.0], "size": [24.0, 24.0]}),
        )
        .unwrap()
        .output["mask"]
        .clone();
    let mask: PrimPath = serde_json::from_value(mask).unwrap();
    let Some(Value::Bezier(start)) =
        bae_motion::query::sample_attr(&stage, &mask, "path", Time::ZERO)
    else {
        panic!("mask path");
    };
    let cache = Arc::new(super::gpu::TrackingGpu::default());
    cache.run(&gpu).unwrap();
    let mut resources = bae_app::Resources::new();
    resources.insert(gpu);
    resources.insert(cache);
    let mut requests = PanelRequests::default();
    let id = PanelId::new("tracker");
    let cx = PanelContext::new(&id, "Tracker", &stage, &author, &resources, &mut requests);
    let job = super::worker::launch(
        &cx,
        &egui::Context::default(),
        &mask,
        super::worker::Mode::Mask {
            masks: vec![(mask.clone(), bae_model::BezierPath::clone(&start))],
            method: super::worker::mask::MaskMethod::Position,
            start: Time::ZERO,
            step: 1,
            single: false,
        },
    )
    .unwrap();
    let mut frames: Vec<(Time, Vec<(PrimPath, BezierPath)>)> = Vec::new();
    loop {
        match next(&job, frames.len()) {
            super::worker::Update::Mask(t, paths) => frames.push((t, paths)),
            super::worker::Update::Frame(_) => unreachable!(),
            super::worker::Update::End(result) => {
                result.unwrap();
                break;
            }
        }
    }
    assert_eq!(frames.len(), 4);
    for (i, (t, paths)) in frames.iter().enumerate() {
        assert_eq!(*t, Time(i as i64 * dt.0));
        let dx = paths[0].1.vertices[0][0] - start.vertices[0][0];
        let dy = paths[0].1.vertices[0][1] - start.vertices[0][1];
        assert!(
            (dx - 3. * i as f64).abs() < 0.5 && dy.abs() < 0.5,
            "frame {i}: {dx}, {dy}"
        );
    }
    // The paths key the Mask Path in one step.
    let edits = super::mask_keys(&stage, &frames);
    registry
        .execute(
            &mut stage,
            &author,
            "attr.set_many",
            json!({"auto_key": true, "edits": edits}),
        )
        .unwrap();
    let keys = bae_motion::query::attr_spec(&stage, &mask, "path")
        .unwrap()
        .keyframes
        .len();
    assert_eq!(keys, 4);
}

use bae_gpu::{testing::shared_context, transfer::create_texture_with_data, wgpu};
/// A picture whose green is `green` at each pixel.
fn picture(
    gpu: &bae_gpu::GpuContext,
    [width, height]: [u32; 2],
    green: impl Fn(f32, f32) -> f32,
) -> wgpu::Texture {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let green = green(x as f32, y as f32).round() as u8;
            pixels.extend_from_slice(&[240, green, 220, 255]);
        }
    }
    create_texture_with_data(
        gpu,
        &wgpu::TextureDescriptor {
            label: Some("tracker fixture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        &pixels,
    )
    .unwrap()
}
/// A large region is searched by blocks first, a long one in parts: both end
/// between pixels.
#[test]
fn gpu_finds_large_features_far_away() {
    let Some(gpu) = shared_context() else {
        return;
    };
    let matcher = Matcher::new(&gpu);
    // Waves of 7 to 60 pixels in all directions.
    let texture = |dx: f32, dy: f32| {
        picture(&gpu, [420, 380], |x, y| {
            let waves = (0..16).map(|i| {
                let (i, turn) = (i as f32, i as f32 * 2.4);
                let along = (x - dx) * turn.cos() + (y - dy) * turn.sin();
                (along * std::f32::consts::TAU / (7.0 + 0.23 * i * i) + i).sin()
            });
            128.0 + 7.0 * waves.sum::<f32>()
        })
    };
    let reference = texture(0., 0.);
    let (dx, dy) = (43.3, -37.6);
    let current = texture(dx, dy);
    let region = |feature, search| Region {
        reference: &reference,
        picture: None,
        field: 0,
        center: [200, 190],
        search_center: [200, 190],
        feature,
        search,
    };
    let options = Options {
        channel: 1,
        subpixel: true,
        enhance: 0,
        radius: 2,
        field: 0,
    };
    let regions = [
        region([128, 128], [240, 240]),
        region([7, 240], [420, 380]),
        region([20, 20], [120, 120]),
    ];
    let found = matcher.analyze(&gpu, &current, &regions, options).unwrap();
    for m in found {
        assert!(
            (m[0] - 200. - dx).hypot(m[1] - 190. - dy) < 0.05 && m[2] > 0.98,
            "{m:?}"
        );
    }
}
#[test]
fn gpu_finds_translated_feature_in_all_channels() {
    let Some(gpu) = shared_context() else {
        return;
    };
    let matcher = Matcher::new(&gpu);
    let texture = |dx: f32, dy: f32| {
        picture(&gpu, [48, 40], |x, y| {
            let (x, y) = (x - 20.0 - dx, y - 18.0 - dy);
            30.0 + 160.0 * (-(x * x + y * y) / 9.0).exp()
        })
    };
    let reference = texture(0., 0.);
    for (dx, dy) in [(3.0, -2.0), (3.35, -2.4)] {
        let current = texture(dx, dy);
        for channel in 0..3 {
            let region = Region {
                reference: &reference,
                picture: None,
                field: 0,
                center: [20, 18],
                search_center: [20, 18],
                feature: [12, 12],
                search: [26, 26],
            };
            let m = matcher
                .analyze(
                    &gpu,
                    &current,
                    &[region],
                    Options {
                        channel,
                        subpixel: true,
                        enhance: 0,
                        radius: 2,
                        field: 0,
                    },
                )
                .unwrap()[0];
            assert!(
                (m[0] - 20. - dx).hypot(m[1] - 18. - dy) < 0.05 && m[2] > 0.98,
                "channel {channel}, shift ({dx}, {dy}): {m:?}"
            );
        }
    }
}

/// A Warp Stabilizer on `layer`, and what its analysis finds.
fn stabilized(
    scene: bae_render::fixture::SceneBuilder,
    layer: &bae_model::PrimPath,
) -> Option<(
    bae_model::Stage,
    bae_model::PrimPath,
    Vec<bae_motion::tracker::Frame>,
)> {
    use bae_model::{AuthorId, CommandRegistry, Value, effect::stabilizer::MATCH_NAME};
    use bae_ui::{PanelContext, PanelId, PanelRequests};
    use serde_json::json;
    use std::sync::Arc;
    let gpu = shared_context()?;
    let folder = layer.child("effects").unwrap();
    let effect = folder.child("warp").unwrap();
    let mut stage = scene.into_stage();
    let registry = CommandRegistry::with_builtins();
    let author = AuthorId::new("user:stabilizer").unwrap();
    for (id, args) in [
        ("prim.create", json!({"path": folder, "prim_type": "Scope"})),
        (
            "prim.create",
            json!({"path": effect, "prim_type": "Effect"}),
        ),
        (
            "attr.set",
            json!({"path": effect, "attr": "match_name", "value": Value::String(MATCH_NAME.into())}),
        ),
    ] {
        registry.execute(&mut stage, &author, id, args).unwrap();
    }
    let cache = Arc::new(super::gpu::TrackingGpu::default());
    cache.run(&gpu).unwrap();
    let mut resources = bae_app::Resources::new();
    resources.insert(gpu);
    resources.insert(cache);
    let id = PanelId::new("tracker");
    let mut requests = PanelRequests::default();
    let cx = PanelContext::new(&id, "Tracker", &stage, &author, &resources, &mut requests);
    let mode = super::worker::Mode::Stabilize(2);
    let job = super::worker::launch(&cx, &egui::Context::default(), &effect, mode).unwrap();
    let mut frames = Vec::new();
    loop {
        match next(&job, frames.len()) {
            super::worker::Update::Frame(frame) => frames.push(frame),
            super::worker::Update::Mask(..) => unreachable!(),
            super::worker::Update::End(result) => {
                result.unwrap();
                break;
            }
        }
    }
    Some((stage, effect, frames))
}

#[test]
fn warp_analysis_finds_a_pan_in_front_of_nothing() {
    use bae_model::{FrameRate, Time, Value};
    let _alone = alone();
    let fps = FrameRate::FPS_30;
    let dt = fps.frame_duration();
    let end = Time(dt.0 * 3);
    let mut scene = bae_render::fixture::SceneBuilder::new();
    let nested = scene.comp("source", 96, 72, fps, end).unwrap();
    let dot = scene
        .solid_layer(&nested, "dot", [1., 1., 1., 1.], [8, 8], [48., 36.])
        .unwrap();
    for i in 0..3 {
        let at = Value::Vec3([48. + i as f64 * 2., 36., 0.]);
        let time = Time(dt.0 * i);
        scene.key(&dot, "transform:position", time, at).unwrap();
    }
    let comp = scene.comp("main", 96, 72, fps, end).unwrap();
    let layer = scene
        .layer(&comp, "plate", "pre_comp", Some(&nested))
        .unwrap();
    let Some((_, _, frames)) = stabilized(scene, &layer) else {
        return;
    };
    assert_eq!(frames.len(), 3);
    for point in &frames[2].points {
        let [x, y] = point.center;
        assert!((x - 4.).abs() < 0.4 && y.abs() < 0.4, "{frames:?}");
    }
}

#[test]
fn warp_analysis_goes_on_when_a_shape_grows() {
    use bae_model::{FrameRate, Time, Value};
    let _alone = alone();
    let fps = FrameRate::FPS_30;
    let dt = fps.frame_duration();
    let mut scene = bae_render::fixture::SceneBuilder::new();
    let comp = scene.comp("main", 640, 360, fps, Time(dt.0 * 8)).unwrap();
    let layer = scene.layer(&comp, "shape", "shape", None).unwrap();
    let contents = layer.child("contents").unwrap();
    scene.prim(contents.as_str(), "Scope").unwrap();
    for (name, ty) in [("rect", "Rect"), ("fill", "Fill")] {
        let path = contents.child(name).unwrap();
        scene.prim(path.as_str(), ty).unwrap();
    }
    let rect = contents.child("rect").unwrap();
    // It moves within its layer, and in the middle of that grows once.
    for i in 0..8 {
        let time = Time(dt.0 * i);
        let at = Value::Vec2([i as f64 * 3., 0.]);
        scene.key(&rect, "position", time, at).unwrap();
        let size = if i < 4 { 100. } else { 160. };
        let size = Value::Vec2([size, 100.]);
        scene.key(&rect, "size", time, size).unwrap();
    }
    let Some((_, _, frames)) = stabilized(scene, &layer) else {
        return;
    };
    let found: Vec<_> = frames.iter().map(|f| f.points[4].center[0]).collect();
    assert_eq!(found.len(), 8, "{found:?}");
    for (i, x) in found.into_iter().enumerate() {
        assert!((x - i as f64 * 3.).abs() < 0.5, "frame {i}: {x}");
    }
}

#[test]
fn camera_features_follow_a_textured_plate_and_reject_a_blank_one() {
    let _alone = alone();
    let Some(gpu) = shared_context() else {
        return;
    };
    let tracker = super::features::Features::new(gpu.device());
    let texture = |dx: u32, blank: bool| {
        let mut pixels = Vec::new();
        for y in 0..96u32 {
            for x in 0..128u32 {
                let x = x.wrapping_sub(dx);
                let seed = x.wrapping_mul(747796405) ^ y.wrapping_mul(2891336453);
                let gray = if blank {
                    0
                } else {
                    ((seed ^ (seed >> 15)).wrapping_mul(2246822519) >> 24) as u8
                };
                pixels.extend_from_slice(&[gray, gray, gray, 255]);
            }
        }
        create_texture_with_data(
            &gpu,
            &wgpu::TextureDescriptor {
                label: Some("Camera plate"),
                size: wgpu::Extent3d {
                    width: 128,
                    height: 96,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            &pixels,
        )
        .unwrap()
    };
    let (a, b, blank) = (texture(0, false), texture(3, false), texture(0, true));
    let c = texture(6, false);
    let follow = |size, detailed, frames: &[&wgpu::Texture]| {
        let mut shot = tracker.start(&gpu, size, detailed);
        let mut found: Vec<_> = frames
            .iter()
            .filter_map(|f| shot.push(f).unwrap())
            .collect();
        while let Some(last) = shot.next().unwrap() {
            found.push(last);
        }
        found
    };
    let [seeds, moved, last] = follow([128, 96], false, &[&a, &b, &c]).try_into().unwrap();
    let hits = moved
        .iter()
        .filter(|p| {
            seeds.iter().find(|s| s.id == p.id).is_some_and(|s| {
                (p.pixel[0] - s.pixel[0] - 3.).hypot(p.pixel[1] - s.pixel[1]) < 0.35
            })
        })
        .count();
    assert!(hits > 100, "{hits} of {} seeds", seeds.len());
    use bae_motion::camera_track::{Measurements, Settings, solve};
    let frames = [seeds, moved, last]
        .into_iter()
        .enumerate()
        .map(|(i, samples)| Measurements {
            time: bae_model::Time(i as i64),
            samples,
            layer_from_comp: bae_anim::glam::DAffine2::IDENTITY.to_cols_array(),
        })
        .collect();
    let solution = solve(
        [128, 96],
        frames,
        Settings {
            shot: 4,
            angle: 60.,
            method: 4,
            detailed: false,
        },
        || false,
    )
    .unwrap();
    assert_eq!(solution.frames.len(), 3);
    assert!(solution.points.len() > 100 && solution.error < 0.75);
    // The plate moved 6 pixels.
    let depth = solution.points.values().map(|p| p.world[2]).sum::<f64>();
    let depth = depth / solution.points.len() as f64;
    let camera = solution.frames[2].camera;
    let moved = camera.position().length() / depth * camera.zoom;
    assert!((moved - 6.).abs() < 0.5, "{moved}");
    assert!(follow([128, 96], false, &[&blank])[0].is_empty());
}

#[test]
fn camera_search_reaches_fast_motion_on_a_portrait_plate() {
    let _alone = alone();
    let Some(gpu) = shared_context() else {
        return;
    };
    let tracker = super::features::Features::new(gpu.device());
    let texture = |dy: u32| {
        let mut pixels = Vec::new();
        for y in 0u32..768 {
            for x in 0u32..432 {
                let seed = (x / 5).wrapping_mul(747796405)
                    ^ (y.wrapping_sub(dy) / 5).wrapping_mul(2891336453);
                let value = ((seed ^ (seed >> 15)).wrapping_mul(2246822519) >> 24) as u8;
                pixels.extend_from_slice(&[value, value, value, 255]);
            }
        }
        create_texture_with_data(
            &gpu,
            &wgpu::TextureDescriptor {
                label: Some("Portrait camera plate"),
                size: wgpu::Extent3d {
                    width: 432,
                    height: 768,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            &pixels,
        )
        .unwrap()
    };
    let a = texture(0);
    for (detailed, dy) in [(false, 37), (true, 69)] {
        let b = texture(dy);
        let mut shot = tracker.start(&gpu, [432, 768], detailed);
        for frame in [&a, &b] {
            assert!(shot.push(frame).unwrap().is_none());
        }
        let seeds = shot.next().unwrap().unwrap();
        let moved = shot.next().unwrap().unwrap();
        let hits = moved
            .iter()
            .filter(|s| {
                seeds.iter().any(|p| {
                    p.id == s.id
                        && (s.pixel[0] - p.pixel[0]).hypot(s.pixel[1] - p.pixel[1] - dy as f32)
                            < 0.5
                })
            })
            .count();
        assert!(
            hits * 4 > seeds.len() * 3,
            "{hits}/{} at {dy} px",
            seeds.len()
        );
    }
}
