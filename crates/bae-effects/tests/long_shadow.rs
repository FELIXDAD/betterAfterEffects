//! BAE's own shadow for LaForge's Crates Long Shadow (`effects::long_shadow`): every pixel's
//! is what adding up all its samples gives, though most are not added up; how far the
//! picture goes; and what it leaves to the plug-in. The formula is of pictures After
//! Effects 26.2.1 drew with the plug-in (`docs/effects/laforge.md`).

mod common;

use std::sync::Arc;

use bae_effects::effects::long_shadow::LongShadow;
use bae_effects::{Standalone, TargetEffect};
use bae_model::{EffectDef, EffectParamDef, ParamKind, Value};
use bae_render::effect::{LONG_SHADOW_ID, ParameterKeys};
use bae_render::{Effect, EffectParams, IRect, RenderEffect};
use common::{F16, F32, Pixels, context, instance, software};

const EXPANDS: u32 = 3;
const LENGTH: u32 = 4;
const OPACITY: u32 = 5;
const DIRECTION: u32 = 6;
const COLOR: u32 = 7;
const OFFSET: u32 = 8;
const PREVIEW: u32 = 9;
const FADES: u32 = 10;
const FADE: u32 = 11;
const SIDES: u32 = 14;
const ALL: u32 = 15;

/// The plug-in's effect, with what its controls start at.
fn plugin() -> EffectDef {
    let param = |id, name: &str, kind, default| EffectParamDef {
        id,
        name: name.into(),
        match_name: None,
        kind,
        default,
        flags: Default::default(),
    };
    let slider = |id, name, value| {
        let kind = ParamKind::Slider {
            valid_min: -3000.0,
            valid_max: 3000.0,
            slider_min: 0.0,
            slider_max: 3000.0,
            precision: 2,
            integer: false,
            display: "none".into(),
        };
        param(id, name, kind, Some(Value::Float(value)))
    };
    let switch = |id, name, on| param(id, name, ParamKind::Checkbox, Some(Value::Bool(on)));
    let menu = |id, name, n: usize| {
        let options = (0..n).map(|i| i.to_string()).collect();
        param(id, name, ParamKind::Popup { options }, Some(Value::Int(1)))
    };
    EffectDef {
        match_name: "PC_CratesLongShadow".into(),
        name: "Crates Long Shadow".into(),
        category: "LaForge".into(),
        plugin: None,
        params: vec![
            menu(2, "Plugin Presets", 4),
            param(12, "Warning", ParamKind::Display, None),
            switch(EXPANDS, "Expand Bounds", true),
            menu(SIDES, "Expand Mode", 2),
            slider(ALL, "Expand", 50.0),
            slider(16, "Expand Left", 50.0),
            slider(17, "Expand Top", 50.0),
            slider(18, "Expand Right", 50.0),
            slider(19, "Expand Bottom", 50.0),
            slider(LENGTH, "Length", 1500.0),
            slider(OPACITY, "Opacity", 50.0),
            slider(DIRECTION, "Direction", 144.0),
            param(
                COLOR,
                "Color",
                ParamKind::Color,
                Some(Value::Color([0.0, 0.0, 0.0, 1.0])),
            ),
            slider(OFFSET, "Height Offset", 0.0),
            switch(PREVIEW, "Preview Mode", false),
            switch(FADES, "Shadow Decay", false),
            slider(FADE, "Shadow Decay", 50.0),
        ],
        thread_safe: true,
        gpu: true,
    }
}

/// A ring, thin lines, half a square and one that is nearly nothing.
fn shapes(rect: IRect) -> Pixels {
    Pixels::new(rect, |x, y| {
        let r = f64::from(x - 40).hypot(f64::from(y - 38));
        let a = if (16.0..24.0).contains(&r) || (x > 90 && x < 130 && (x + y) % 9 == 0) {
            1.0
        } else if (150..180).contains(&x) && (20..50).contains(&y) {
            0.5
        } else if (20..60).contains(&x) && (90..120).contains(&y) {
            0.02
        } else {
            0.0
        };
        [0.3 * a, 0.6 * a, 0.1 * a, a]
    })
}

/// What a control is set to, or starts at.
fn number(params: &[(u32, Value)], id: u32) -> f64 {
    let set = params.iter().find(|p| p.0 == id).map(|p| p.1.clone());
    let def = plugin();
    let start = def.params.iter().find(|p| p.id == id).unwrap();
    match set.or(start.default.clone()) {
        Some(Value::Float(v)) => v,
        Some(Value::Bool(b)) => f64::from(u8::from(b)),
        other => panic!("{other:?}"),
    }
}

/// The alpha of the shadow at a pixel: all its samples, one by one.
fn added_up(input: &Pixels, params: &[(u32, Value)], scale: f64, x: i32, y: i32) -> f64 {
    let of = |id| number(params, id);
    let (sin, cos) = of(DIRECTION).to_radians().sin_cos();
    let every = if of(PREVIEW) == 0.0 { 1 } else { 5 };
    let (length, offset, fades) = (of(LENGTH), of(OFFSET), of(FADES) != 0.0);
    let mut full = 1.0;
    if fades {
        full = -1.2 * (of(FADE) / 100.0 + 0.01).ln() - 0.1;
        if every == 5 {
            full = 0.2 * full + 0.8;
        }
    }
    let mut sum = 0.0;
    for j in 1..=length as i32 / every + 1 {
        let i = f64::from(j * every);
        let left = if fades {
            (1.0 - i / length).max(0.0)
        } else {
            1.0
        };
        let far = (i + offset) * scale;
        let (px, py) = (f64::from(x) - sin * far, f64::from(y) + cos * far);
        let r = input.rect.inflate(1);
        if !(f64::from(r.x0)..=f64::from(r.x1)).contains(&px)
            || !(f64::from(r.y0)..=f64::from(r.y1)).contains(&py)
        {
            continue;
        }
        let (tx, ty) = (px - px.floor(), py - py.floor());
        for (dx, wx) in [(0, 1.0 - tx), (1, tx)] {
            for (dy, wy) in [(0, 1.0 - ty), (1, ty)] {
                let a = input.get(px.floor() as i32 + dx, py.floor() as i32 + dy)[3];
                sum += full * left * wx * wy * f64::from(a);
            }
        }
    }
    sum.min(1.0) * of(OPACITY) / 100.0
}

#[test]
fn a_pixels_shadow_is_all_its_samples_together() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-3, 5, 197, 130);
    let input = shapes(rect);
    let float = |id, v| (id, Value::Float(v));
    let on = |id| (id, Value::Bool(true));
    let white = (COLOR, Value::Color([1.0; 4]));
    let looks: Vec<(Vec<(u32, Value)>, f64)> = vec![
        (vec![], 1.0),
        (vec![float(LENGTH, 0.0), white.clone()], 1.0),
        (vec![float(LENGTH, 60.7), float(DIRECTION, 180.0)], 1.0),
        (vec![float(LENGTH, 90.0), float(DIRECTION, -31.0)], 1.0),
        (vec![float(OPACITY, 100.0), float(DIRECTION, 270.0)], 1.0),
        (vec![float(LENGTH, 40.0), float(OFFSET, 25.5)], 1.0),
        (vec![float(LENGTH, 80.0), float(OFFSET, -20.0)], 1.0),
        (vec![float(LENGTH, 300.0), on(FADES)], 1.0),
        (
            vec![float(LENGTH, 300.0), on(FADES), float(FADE, 100.0)],
            1.0,
        ),
        (vec![float(LENGTH, 120.0), on(PREVIEW)], 1.0),
        (vec![float(LENGTH, 120.0), on(PREVIEW), on(FADES)], 1.0),
        (vec![float(LENGTH, 200.0), float(OFFSET, 10.0)], 0.5),
        (vec![float(LENGTH, 200.0), on(PREVIEW)], 0.5),
        (vec![float(LENGTH, 3000.0), on(FADES), white], 0.25),
    ];
    let every = if software(&gpu) { 3 } else { 1 };
    // (Around the layer too, and starting at no whole tile of it.)
    let roi = IRect::new(-20, -11, 231, 178);
    let effect = LongShadow::of(&plugin()).unwrap();
    for (params, scale) in looks.into_iter().step_by(every) {
        let inst: RenderEffect = instance("PC_CratesLongShadow", params.clone());
        let p = EffectParams {
            float: true,
            scale,
            ..EffectParams::new(&inst)
        };
        let image = input.upload(&gpu, F32);
        let mut target = Standalone::new(gpu.clone(), F32);
        let out = effect.encode(&mut target, &p, &image, roi).unwrap();
        target.finish().unwrap();
        let out = Pixels::download(&gpu, &out);
        let mut worst = (0.0, 0, 0);
        // (Not every pixel, but some at every place of a tile.)
        for y in (roi.y0..roi.y1).step_by(3) {
            for x in (roi.x0..roi.x1).step_by(5) {
                let under = f64::from(input.get(x, y)[3]);
                let shadow = added_up(&input, &params, scale, x, y) * (1.0 - under);
                let off = (f64::from(out.get(x, y)[3]) - (under + shadow)).abs();
                if off > worst.0 {
                    worst = (off, x, y);
                }
            }
        }
        // (A GPU places a sample to a 256th of a pixel.)
        assert!(worst.0 < 0.03, "{params:?} at {scale}: {worst:?}");
    }
}

#[test]
fn the_picture_grows_by_parts_of_the_layer() {
    let effect = LongShadow::of(&plugin()).unwrap();
    let bounds = |params: Vec<(u32, Value)>, layer: IRect, input: IRect| {
        let inst = instance("PC_CratesLongShadow", params);
        let p = EffectParams {
            layer_bounds: layer,
            ..EffectParams::new(&inst)
        };
        let (drawn, inst) = effect
            .resolve_alias_by_keys(&inst, &mut |_| Vec::new())
            .unwrap();
        assert_eq!(inst.effect, LONG_SHADOW_ID);
        drawn.output_bounds(&p, input)
    };
    let layer = IRect::new(0, 0, 200, 180);
    let all = IRect::new(-100, -90, 300, 270);
    assert_eq!(bounds(vec![], layer, layer), all);
    // As large around a mask: AE's plug-in is told of the layer.
    assert_eq!(bounds(vec![], layer, IRect::new(20, 20, 120, 120)), all);
    let off = vec![(EXPANDS, Value::Bool(false))];
    assert_eq!(bounds(off, layer, layer), layer);
    let sides = vec![
        (SIDES, Value::Int(2)),
        (16, Value::Float(10.0)),
        (17, Value::Float(20.0)),
        (18, Value::Float(60.0)),
        (19, Value::Float(40.0)),
    ];
    let grown = IRect::new(-20, -36, 320, 252);
    assert_eq!(bounds(sides, layer, layer), grown);
}

/// A translated one has other names and the same numbers; with neither it is the plug-in's.
#[test]
fn it_is_known_by_the_plug_ins_numbers() {
    let mut translated = plugin();
    for p in &mut translated.params {
        p.name = format!("译 {}", p.name);
    }
    let effect: Arc<dyn Effect> = Arc::new(LongShadow::of(&translated).unwrap());
    let ours = |params| {
        let inst = instance("PC_CratesLongShadow", params);
        effect.resolve_alias_by_keys(&inst, &mut |_| Vec::new())
    };
    assert!(ours(vec![(2, Value::Int(1)), (LENGTH, Value::Float(3.0))]).is_some());
    let (glow, instance) = ours(vec![(EXPANDS, Value::Bool(false))]).unwrap();
    let layer = IRect::new(0, 0, 200, 180);
    assert_eq!(
        glow.output_bounds(&EffectParams::new(&instance), layer),
        layer
    );

    let direction = translated.params.iter_mut().find(|p| p.id == DIRECTION);
    direction.unwrap().id = 40;
    assert!(LongShadow::of(&translated).is_none());
}

/// A version with other controls, and one it does not know that is set to something, are
/// the plug-in's to draw.
#[test]
fn what_it_does_not_know_is_the_plug_ins() {
    let mut fewer = plugin();
    fewer.params.retain(|p| p.id != OFFSET);
    assert!(LongShadow::of(&fewer).is_none());

    let mut more = plugin();
    more.params.push(EffectParamDef {
        id: 30,
        name: "Softness".into(),
        ..more.params[4].clone()
    });
    let effect: Arc<dyn Effect> = Arc::new(LongShadow::of(&more).unwrap());
    let drawn = |effect: &Arc<dyn Effect>, params, keyed: u32| {
        let inst = instance("PC_CratesLongShadow", params);
        let keys = |_: &[u32]| {
            vec![ParameterKeys {
                id: keyed,
                keys: Vec::new(),
                spatial: false,
                expression: Some("time * 90".into()),
            }]
        };
        effect.resolve_alias_by_keys(&inst, &mut { keys }).is_some()
    };
    assert!(drawn(&effect, vec![(LENGTH, Value::Float(3.0))], DIRECTION));
    assert!(drawn(&effect, vec![(30, Value::Float(50.0))], DIRECTION));
    assert!(!drawn(&effect, vec![(30, Value::Float(51.0))], DIRECTION));
    assert!(!drawn(&effect, vec![], 30));
    // (Asked for the keyframes of no control, BAE has those of all.)
    let known: Arc<dyn Effect> = Arc::new(LongShadow::of(&plugin()).unwrap());
    assert!(drawn(&known, vec![], DIRECTION));
}

/// A frame of 4K. (`--ignored --nocapture`; a measurement.)
#[test]
#[ignore = "a measurement"]
fn how_long_a_frame_takes() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(3840, 2160);
    let words = Pixels::new(rect, |x, y| {
        // Lines of letters of a kind over a fifth of it.
        let (u, v) = (x % 170, y % 420);
        let on = v < 210 && y < 1300 && (300..3300).contains(&x);
        let a = on && (u < 34 || (v < 34 || (90..124).contains(&v)) && u < 130);
        [f32::from(u8::from(a)); 4]
    });
    let soft = Pixels::new(rect, |x, y| {
        let r = f64::from(x - 1500).hypot(f64::from(y - 800)) / 500.0;
        [(-r * r).exp() as f32; 4]
    });
    let full = Pixels::new(rect, |_, _| [1.0; 4]);
    let faint = Pixels::new(rect, |x, y| [0.004 * ((x ^ y) & 1) as f32; 4]);
    let fades = vec![(FADES, Value::Bool(true))];
    let long = vec![(LENGTH, Value::Float(3000.0))];
    let effect = LongShadow::of(&plugin()).unwrap();
    for (name, input, params) in [
        ("letters", &words, vec![]),
        ("letters, 3000 long", &words, long),
        ("letters, fading", &words, fades.clone()),
        ("a soft spot", &soft, vec![]),
        ("a soft spot, fading", &soft, fades),
        ("opaque", &full, vec![]),
        ("nearly nothing, everywhere", &faint, vec![]),
    ] {
        let image = input.upload(&gpu, F16);
        let mut target = Standalone::new(gpu.clone(), F16);
        let inst = instance("PC_CratesLongShadow", params);
        let p = EffectParams::new(&inst);
        let mut times = Vec::new();
        for _ in 0..12 {
            let started = std::time::Instant::now();
            effect.encode(&mut target, &p, &image, rect).unwrap();
            target.finish().unwrap();
            times.push(started.elapsed().as_secs_f64() * 1e3);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{name}: {:.1} ms ({:.1}-{:.1})",
            times[6], times[0], times[11]
        );
    }
}
