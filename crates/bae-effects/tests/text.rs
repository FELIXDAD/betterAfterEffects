mod common;
use bae_model::Value;
use bae_render::IRect;
use common::*;

#[test]
fn changing_numbers_changes_only_the_stamp() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(120, 56);
    let src = test_image(rect);
    let render = |n| {
        run(
            &gpu,
            F32,
            builtin("ADBE Numbers2"),
            vec![
                (3, Value::Float(n)),
                (6, Value::Vec2([5., 3.])),
                (11, Value::Float(30.)),
            ],
            &src,
            rect,
            1.,
        )
    };
    let first = render(12.);
    let next = render(13.);
    assert_ne!(first.data, next.data);
    assert_eq!(first.get(119, 55), src.get(119, 55));
}

#[test]
fn editable_text_and_paths_draw_shaped_glyphs_on_the_layer() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(240, 120);
    let clear = Pixels::new(rect, |_, _| [0.; 4]);
    let render = |effect, mut params: Vec<(u32, Value)>| {
        params.extend([(1, Value::String("BAE 字".into())), (3, Value::Float(22.))]);
        run(&gpu, F32, builtin(effect), params, &clear, rect, 1.)
    };
    let stamp = render("ADBE Basic Text2", vec![(10, Value::Vec2([120., 60.]))]);
    assert!(stamp.data.iter().filter(|p| p[3] > 0.1).count() > 60);
    let path = |y| {
        render(
            "ADBE Path Text",
            vec![
                (11, Value::Int(4)),
                (12, Value::Vec2([12., y])),
                (15, Value::Vec2([220., y])),
            ],
        )
    };
    let a = path(40.);
    let b = path(80.);
    let row_alpha = |p: &Pixels, y: usize| {
        p.data[y * 240..(y + 1) * 240]
            .iter()
            .map(|c| c[3])
            .sum::<f32>()
    };
    assert!(a.data.iter().any(|p| p[3] > 0.5));
    for y in 0..70 {
        assert!((row_alpha(&a, y) - row_alpha(&b, y + 40)).abs() < 0.1);
    }
}

/// AE 26.2.1's Basic Text and Path Text, in Arial on a layer of 320 × 180: from
/// where to where each is drawn (left, right, top, bottom), as measured there.
#[test]
fn the_obsolete_texts_stand_where_aes_do() {
    let Some(gpu) = context() else { return };
    if bae_text::FontSystem::new()
        .postscript_name("Arial")
        .is_none()
    {
        return;
    }
    let rect = IRect::from_size(320, 180);
    let clear = Pixels::new(rect, |_, _| [0.; 4]);
    let check = |effect: &str, text: &str, set: &[(u32, Value)], ae: [i32; 4]| {
        let text = [(101, Value::String(text.into()))];
        let params = [&text[..], set].concat();
        let out = run(&gpu, F32, builtin(effect), params, &clear, rect, 1.);
        let seen = |x: usize, y: usize| out.data[y * 320 + x][3] > 0.5;
        let columns: Vec<_> = (0..320).filter(|x| (0..180).any(|y| seen(*x, y))).collect();
        let rows: Vec<_> = (0..180).filter(|y| (0..320).any(|x| seen(x, *y))).collect();
        let (Some(first), Some(top)) = (columns.first(), rows.first()) else {
            panic!("{text:?} {set:?}: nothing drawn");
        };
        let last = columns.last().unwrap() + 1;
        let bottom = rows.last().unwrap() + 1;
        let got = [*first, last, *top, bottom].map(|v| v as i32);
        let near = got.iter().zip(ae).all(|(a, b)| (a - b).abs() <= 1);
        assert!(near, "{effect} {text:?} {set:?}: {got:?}, not {ae:?}");
    };
    let n = |id: u32, v: f64| (id, Value::Float(v));
    let m = |id: u32, v: i64| (id, Value::Int(v));
    // Size; 104: alignment, 103: direction.
    let basic = |text: &str, set: &[(u32, Value)], ae| check("ADBE Basic Text2", text, set, ae);
    basic("HH", &[n(1, 60.)], [126, 203, 68, 111]);
    basic("HH", &[n(1, 60.), m(104, 1)], [165, 242, 68, 111]);
    basic("HH", &[n(1, 60.), m(104, 3)], [88, 165, 68, 111]);
    basic("HH", &[n(1, 60.), n(5, 20.)], [120, 209, 68, 111]);
    basic("HH", &[n(1, 60.), n(5, 20.), m(104, 3)], [76, 165, 68, 111]);
    basic("HH\rHHH", &[n(1, 40.)], [123, 203, 55, 124]);
    basic(
        "HH\rHHH\rH",
        &[n(1, 40.), n(6, 150.), m(104, 3)],
        [83, 163, 15, 164],
    );
    let moved = (2, Value::Vec2([100., 50.]));
    basic("HH", &[n(1, 60.), moved], [66, 143, 28, 71]);
    basic("HO", &[n(1, 90.), m(7, 2), n(8, 6.)], [101, 231, 52, 125]);
    basic("HH", &[n(1, 60.), m(103, 3)], [140, 183, 51, 129]);
    basic(
        "HH",
        &[n(1, 60.), m(103, 3), m(104, 1)],
        [140, 183, 95, 172],
    );
    basic("HH", &[n(1, 60.), m(103, 3), m(104, 3)], [140, 183, 8, 85]);
    basic("Hi", &[n(1, 60.), m(103, 3)], [140, 183, 66, 114]);
    basic("HH", &[n(1, 60.), m(103, 2)], [143, 177, 39, 142]);
    basic("HH", &[n(1, 60.), m(103, 2), m(104, 3)], [143, 177, 0, 82]);
    basic(
        "HH",
        &[n(1, 60.), m(103, 2), n(5, 20.)],
        [143, 177, 33, 148],
    );
    basic(
        "HH\rHH",
        &[n(1, 40.), m(103, 2), m(104, 1)],
        [129, 191, 96, 164],
    );
    // On a line from (64, 90) to (256, 90).
    let path = |text: &str, set: &[(u32, Value)], ae| {
        let line = [m(21, 4), n(13, 40.)];
        check("ADBE Path Text", text, &[&line[..], set].concat(), ae);
    };
    path("HHH", &[], [67, 147, 61, 90]);
    path("HHH", &[m(2, 2)], [173, 253, 61, 90]);
    path("HHH", &[m(2, 3)], [120, 200, 61, 90]);
    path("HHH", &[m(2, 4)], [67, 253, 61, 90]);
    path("HHH", &[n(5, 20.)], [67, 187, 61, 90]);
    path("HHH", &[n(3, 20.)], [87, 167, 61, 90]);
    path("HHH", &[m(2, 2), n(4, 20.)], [193, 273, 61, 90]);
    path("HHH", &[n(6, 20.)], [67, 147, 41, 70]);
    path("HHH", &[n(10, 150.)], [69, 189, 61, 90]);
    path("HHH", &[n(11, 150.)], [67, 147, 47, 90]);
    path("HHH", &[n(12, 30.)], [68, 164, 61, 90]);
    path("HHH", &[n(9, 45.)], [71, 164, 62, 98]);
    path("HHHH", &[n(27, 2.)], [67, 119, 61, 90]);
    path("HH\rHHH", &[], [67, 147, 61, 130]);
    path("HHHHHHHHHH", &[m(2, 4)], [67, 253, 61, 90]);
    // By default a curve, or around a circle.
    let along = "Path Text along";
    let curve = |set: &[(u32, Value)], ae| check("ADBE Path Text", along, set, ae);
    curve(&[], [58, 305, 51, 132]);
    curve(&[(23, Value::Bool(false))], [65, 294, 51, 132]);
    curve(&[(34, Value::Bool(true))], [26, 254, 76, 142]);
    let round = [
        m(21, 2),
        (18, Value::Vec2([160., 90.])),
        (17, Value::Vec2([160., 40.])),
    ];
    curve(&round, [91, 235, 14, 164]);
}

/// Per-character 3D text with an effect, as a track matte and with the matte of another layer:
/// each character stays where it is in the comp (AE). They were drawn flat then, in the
/// layer's plane.
#[test]
fn characters_in_3d_stay_there_with_effects_and_mattes() {
    use bae_model::{FrameRate, TextDocument, Time};
    use bae_render::fixture::SceneBuilder;
    use bae_render::input::TrackMatte;
    use bae_render::{
        AnimEvaluator, CompEvaluator as _, OutputAlpha, RenderComp, RenderRequest, Renderer,
        TrackMatteMode,
    };
    let Some(gpu) = context() else { return };
    let mut fonts = bae_text::FontSystem::new();
    if fonts.postscript_name("Arial").is_none() {
        return;
    }
    let mut b = SceneBuilder::new();
    let comp = b
        .comp("main", 480, 200, FrameRate::FPS_30, Time::ONE_SECOND)
        .unwrap();
    let layer = b.layer(&comp, "title", "text", None).unwrap();
    let mut text = TextDocument::new("BAE 3D", "ArialMT", 110.0);
    text.style.fill_color = [1.; 4];
    b.set(&layer, "text:source", Value::TextDocument(Box::new(text)))
        .unwrap();
    for (attr, on) in [("three_d", true), ("text:per_char_3d", true)] {
        b.set(&layer, attr, Value::Bool(on)).unwrap();
    }
    b.set(&layer, "transform:position", Value::Vec3([40., 140., 0.]))
        .unwrap();
    for (name, color) in [("white", [1.; 4]), ("back", [0.1, 0.1, 0.12, 1.])] {
        b.solid_layer(&comp, name, color, [480, 200], [0., 0.])
            .unwrap();
    }
    let mut stage = b.into_stage();
    let registry = bae_model::CommandRegistry::with_builtins();
    let author = bae_model::AuthorId::new("user:test").unwrap();
    let mut run = |id: &str, params: serde_json::Value| {
        let done = registry.execute(&mut stage, &author, id, params);
        done.unwrap().output
    };
    let animator = serde_json::json!({"layer": layer, "name": "turn"});
    let animator = run("text.create_animator", animator)["path"].clone();
    for (attr, value) in [
        ("animator:rotation_y", Value::Float(60.0)),
        ("animator:position", Value::Vec3([0., 0., -120.])),
    ] {
        let set = serde_json::json!({"path": animator, "attr": attr, "value": value});
        run("attr.set", set);
    }
    let scene = AnimEvaluator::new(None)
        .evaluate(&stage, &comp, Time::ZERO)
        .unwrap();
    let mut r = Renderer::new(gpu.clone());
    bae_effects::register(&mut bae_model::EffectRegistry::new(), r.effects_mut());
    let provider = std::sync::Arc::new(bae_text::render::TextProvider::new());
    r.providers_mut().register(provider);
    let mut draw = |change: &dyn Fn(&mut RenderComp)| {
        let mut scene = scene.clone();
        assert_eq!(scene.layers.len(), 3);
        scene.layers[1].visible = false;
        change(&mut scene);
        let frame = r.render_frame(&scene, &RenderRequest::full()).unwrap();
        r.read_rgba8(&frame, OutputAlpha::Straight).unwrap().data
    };
    let plain = draw(&|_| ());
    let ink = |data: &[u8]| data.chunks(4).filter(|p| p[0] > 128).count();
    assert!(ink(&plain) > 1000, "the text draws: {}", ink(&plain));
    let differs = |data: &[u8]| {
        let far = data.iter().zip(&plain).map(|(a, b)| a.abs_diff(*b));
        (far.clone().max().unwrap(), far.filter(|d| *d > 2).count())
    };
    // An effect that changes nothing.
    let tint = || instance("ADBE Tint", vec![(3, Value::Float(0.0))]);
    let with = draw(&|c| c.layers[0].effects = vec![tint()]);
    assert_eq!(differs(&with).1, 0, "with an effect: {:?}", differs(&with));
    let matte = |layer| {
        let mode = TrackMatteMode::Alpha;
        Some(TrackMatte { layer, mode })
    };
    // The white solid through the letters.
    let through = draw(&|c| {
        c.layers[0].visible = false;
        c.layers[1].visible = true;
        c.layers[1].track_matte = matte(0);
    });
    let far = differs(&through);
    assert_eq!(far.1, 0, "as a matte: {far:?}");
    // The letters through a solid that is everywhere.
    let behind = draw(&|c| c.layers[0].track_matte = matte(1));
    let far = differs(&behind);
    assert_eq!(far.1, 0, "with a matte: {far:?}");
    // White to the edge: what is transparent around a letter does not darken it.
    let mut alone = scene.clone();
    alone.background = [0.; 4];
    alone.layers.truncate(1);
    let frame = r.render_frame(&alone, &RenderRequest::full()).unwrap();
    let edge = r
        .read_rgba8(&frame, OutputAlpha::Premultiplied)
        .unwrap()
        .data;
    let dark = edge.chunks(4).map(|p| p[3].abs_diff(p[0])).max();
    assert!(dark <= Some(1), "{dark:?} darker than its alpha");
}

/// Per-character 3D text below the comp: a blur brings it in from there, as in AE.
#[test]
fn characters_in_3d_around_the_comp_are_blurred_into_it() {
    use bae_model::{FrameRate, TextDocument, Time};
    use bae_render::fixture::SceneBuilder;
    use bae_render::{AnimEvaluator, CompEvaluator as _, OutputAlpha, RenderRequest, Renderer};
    let Some(gpu) = context() else { return };
    if bae_text::FontSystem::new()
        .postscript_name("Arial")
        .is_none()
    {
        return;
    }
    let mut r = Renderer::new(gpu.clone());
    bae_effects::register(&mut bae_model::EffectRegistry::new(), r.effects_mut());
    let provider = std::sync::Arc::new(bae_text::render::TextProvider::new());
    r.providers_mut().register(provider);
    // The row `row` with the text at `y`: characters turned half round, in the comp's plane.
    let mut rows = |y: f64, row: u32| {
        let mut b = SceneBuilder::new();
        let comp = b
            .comp("main", 300, 200, FrameRate::FPS_24, Time::ONE_SECOND)
            .unwrap();
        let text = b.layer(&comp, "title", "text", None).unwrap();
        let mut doc = TextDocument::new("HILT", "ArialMT", 80.);
        doc.style.fill_color = [1.; 4];
        b.set(&text, "text:source", Value::TextDocument(Box::new(doc)))
            .unwrap();
        for attr in ["three_d", "text:per_char_3d"] {
            b.set(&text, attr, Value::Bool(true)).unwrap();
        }
        b.set(&text, "transform:position", Value::Vec3([60., y, 0.]))
            .unwrap();
        let animators = format!("{text}/animators");
        b.prim(&animators, "Folder").unwrap();
        let turned = b
            .prim(&format!("{animators}/turned"), "TextAnimator")
            .unwrap();
        b.set(&turned, "animator:rotation_y", Value::Float(180.))
            .unwrap();
        let mut scene = AnimEvaluator::new(None)
            .evaluate(&b.into_stage(), &comp, Time::ZERO)
            .unwrap();
        let blur = vec![(1, Value::Float(40.)), (3, Value::Bool(false))];
        scene.layers[0].effects = vec![instance("ADBE Gaussian Blur 2", blur)];
        let frame = r.render_frame(&scene, &RenderRequest::full()).unwrap();
        let image = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        (0..300)
            .map(|x| i32::from(image.pixel(x, row)[3]))
            .collect::<Vec<_>>()
    };
    // 5 pixels below, and the same 80 higher.
    let (below, inside) = (rows(262., 199), rows(182., 119));
    assert!(inside.iter().max() > Some(&20), "{inside:?}");
    let far = below.iter().zip(&inside).map(|(a, b)| (a - b).abs()).max();
    assert!(far <= Some(2), "{far:?}: {below:?}, inside {inside:?}");
}

/// Motion blur in AE 26.2.1 also covers what animators do to letters: these get wider, 24 fps,
/// the shutter open for half a frame (`saveFrameToPng`; the same with an effect).
#[test]
fn letters_that_grow_are_blurred() {
    use bae_model::{FrameRate, TextDocument, Time};
    use bae_render::fixture::SceneBuilder;
    use bae_render::{AnimEvaluator, CompEvaluator as _, OutputAlpha, RenderRequest, Renderer};
    let Some(gpu) = context() else { return };
    if bae_text::FontSystem::new()
        .postscript_name("Arial")
        .is_none()
    {
        return;
    }
    let fps = FrameRate::FPS_24;
    let mut b = SceneBuilder::new();
    let comp = b.comp("main", 400, 200, fps, Time::ONE_SECOND).unwrap();
    let text = b.layer(&comp, "title", "text", None).unwrap();
    for prim in [&comp, &text] {
        b.set(prim, "motion_blur", Value::Bool(true)).unwrap();
    }
    b.set(&text, "transform:position", Value::Vec3([200., 120., 0.]))
        .unwrap();
    let mut doc = TextDocument::new("HI", "ArialMT", 60.);
    doc.style.fill_color = [1.; 4];
    doc.paragraph.justification = "center".into();
    b.set(&text, "text:source", Value::TextDocument(Box::new(doc)))
        .unwrap();
    let animators = format!("{text}/animators");
    b.prim(&animators, "Folder").unwrap();
    let wider = b
        .prim(&format!("{animators}/wider"), "TextAnimator")
        .unwrap();
    for (frame, scale) in [(0, 20.), (4, 380.)] {
        let scale = Value::Vec3([scale, 100., 100.]);
        b.key(&wider, "animator:scale", fps.frame_to_time(frame), scale)
            .unwrap();
    }
    let scene = AnimEvaluator::new(None)
        .evaluate(&b.into_stage(), &comp, fps.frame_to_time(2))
        .unwrap();
    let mut r = Renderer::new(gpu.clone());
    bae_effects::register(&mut bae_model::EffectRegistry::new(), r.effects_mut());
    let provider = std::sync::Arc::new(bae_text::render::TextProvider::new());
    r.providers_mut().register(provider);
    let tint = instance("ADBE Tint", vec![(3, Value::Float(0.0))]);
    for effects in [vec![], vec![tint]] {
        let mut scene = scene.clone();
        scene.layers[0].effects = effects;
        let frame = r.render_frame(&scene, &RenderRequest::full()).unwrap();
        let image = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        let has: Vec<i32> = (150..235)
            .step_by(3)
            .map(|x| i32::from(image.pixel(x, 90)[3]))
            .collect();
        let mut ae = vec![0, 0, 63, 164, 255, 255, 188, 38];
        ae.resize(21, 0);
        ae.extend([121, 251, 255, 255, 255, 12, 0, 0]);
        let near = has.iter().zip(&ae).all(|(a, b)| (a - b).abs() <= 14);
        assert!(near, "{has:?}, AE {ae:?}");
    }
}
