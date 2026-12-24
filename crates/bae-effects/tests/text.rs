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
