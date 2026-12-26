//! The transitions between two clips: both pictures, how far it is, one side alone.

mod common;

use bae_effects::{Standalone, transitions};
use bae_gpu::wgpu;
use bae_model::EffectRegistry;
use bae_render::effect::{LayerDependency, TransitionAt, TransitionSides};
use bae_render::{EffectLibrary, EffectParams, IRect, ImageAlpha};
use common::*;

const SIZE: IRect = IRect {
    x0: 0,
    y0: 0,
    x1: 48,
    y1: 32,
};
const DISSOLVE: &str = "ADBE Cross Dissolve New";

/// One of the two pictures, and how it is given.
struct Given {
    picture: Pixels,
    alpha: ImageAlpha,
    texel: f64,
}

impl Given {
    fn new(picture: Pixels) -> Self {
        Self {
            picture,
            alpha: ImageAlpha::Premultiplied,
            texel: 1.0,
        }
    }
}

/// `name` at `progress` between two pictures of a sequence of `SIZE`.
fn between(
    name: &str,
    [goes, comes]: [Option<&Given>; 2],
    progress: f64,
    format: wgpu::TextureFormat,
) -> Option<Pixels> {
    let gpu = context()?;
    let fx = transitions::get(name).unwrap();
    let inst = instance(name, Vec::new());
    let p = EffectParams {
        float: format == F32,
        layer_bounds: SIZE,
        transition: Some(TransitionAt {
            progress,
            step: 0.04,
            sides: match (goes, comes) {
                (Some(_), None) => TransitionSides::Goes,
                (None, Some(_)) => TransitionSides::Comes,
                _ => TransitionSides::Both,
            },
        }),
        ..EffectParams::new(&inst)
    };
    let mut target = Standalone::new(gpu.clone(), format);
    let nothing = Given::new(Pixels::new(SIZE, |_, _| [0.0; 4]));
    let given = |g: &Given| {
        let mut image = g.picture.upload(&gpu, format);
        image.alpha = g.alpha;
        image.pixel_scale = g.texel;
        let r = image.rect;
        image.rect = IRect::new(
            r.x0,
            r.y0,
            r.x0 + (f64::from(r.width()) * g.texel) as i32,
            r.y0 + (f64::from(r.height()) * g.texel) as i32,
        );
        image
    };
    let input = given(goes.unwrap_or(&nothing));
    if let Some(comes) = comes {
        target.set_effect_inputs(vec![(LayerDependency::comes(), given(comes))], Vec::new());
    }
    let out = fx.render(&mut target, &p, &input, SIZE).unwrap();
    target.finish().unwrap();
    Some(Pixels::download(&gpu, &out))
}

fn pictures() -> [Given; 2] {
    let other = |x: i32, y: i32| {
        let a = if x < 24 { 1.0 } else { 0.25 };
        [0.9 * a, y as f32 / 32.0 * a, x as f32 / 48.0 * a, a]
    };
    [test_image(SIZE), Pixels::new(SIZE, other)].map(Given::new)
}

/// Part `t` of the one and the rest of the other, premultiplied.
fn mixed(a: &Pixels, b: &Pixels, t: f32) -> Pixels {
    Pixels::new(SIZE, |x, y| {
        let (a, b) = (a.get(x, y), b.get(x, y));
        std::array::from_fn(|k| a[k] * (1.0 - t) + b[k] * t)
    })
}

#[test]
fn a_dissolve_is_evenly_one_and_the_other() {
    let [a, b] = pictures();
    for t in [0.0, 0.04, 0.48, 0.96, 1.0] {
        let Some(got) = between(DISSOLVE, [Some(&a), Some(&b)], t, F32) else {
            return;
        };
        let want = mixed(&a.picture, &b.picture, t as f32);
        assert_close(&got, &want, SIZE, 1e-6, &format!("at {t}"));
    }
}

/// With one side there is only a clip that comes or goes: over what is below, transparent.
#[test]
fn a_side_that_is_not_there_is_transparent() {
    let [a, b] = pictures();
    let clear = Pixels::new(SIZE, |_, _| [0.0; 4]);
    let Some(got) = between(DISSOLVE, [Some(&a), None], 0.25, F32) else {
        return;
    };
    let want = mixed(&a.picture, &clear, 0.25);
    assert_close(&got, &want, SIZE, 1e-6, "a clip that goes");
    let got = between(DISSOLVE, [None, Some(&b)], 0.25, F32).unwrap();
    let want = mixed(&clear, &b.picture, 0.25);
    assert_close(&got, &want, SIZE, 1e-6, "a clip that comes");
}

/// The two come as they are: a part of the frame, straight or opaque, smaller.
#[test]
fn the_two_need_not_be_alike() {
    let [a, b] = pictures();
    let part = IRect::new(8, 4, 40, 20);
    let small = Given::new(Pixels::new(part, |x, y| b.picture.get(x, y)));
    let Some(got) = between(DISSOLVE, [Some(&a), Some(&small)], 0.5, F32) else {
        return;
    };
    let want = mixed(&a.picture, &small.picture, 0.5);
    assert_close(&got, &want, SIZE, 1e-6, "a part of the frame");

    let straight = Given {
        picture: b.picture.map(unpremultiply),
        alpha: ImageAlpha::Straight,
        texel: 1.0,
    };
    let got = between(DISSOLVE, [Some(&a), Some(&straight)], 0.5, F32).unwrap();
    let want = mixed(&a.picture, &b.picture, 0.5);
    assert_close(&got, &want, SIZE, 1e-6, "straight");

    let halves = IRect::from_size(24, 16);
    let half = Given {
        picture: Pixels::new(halves, |_, _| [0.2, 0.4, 0.6, 1.0]),
        alpha: ImageAlpha::Opaque,
        texel: 2.0,
    };
    let got = between(DISSOLVE, [Some(&half), Some(&b)], 0.5, F32).unwrap();
    let even = Pixels::new(SIZE, |_, _| [0.2, 0.4, 0.6, 1.0]);
    let inner = SIZE.inflate(-2);
    assert_close(
        &got,
        &mixed(&even, &b.picture, 0.5),
        inner,
        1e-6,
        "of half size",
    );
}

/// In a list of their own: neither the effects nor what draws them has one by the name.
#[test]
fn a_transition_is_no_effect() {
    let mut defs = EffectRegistry::new();
    let mut library = EffectLibrary::new();
    bae_effects::register(&mut defs, &mut library);
    for t in transitions::all() {
        let name = t.info.match_name.as_str();
        assert!(t.effect().is_transition(), "{name}");
        assert!(!t.info.name_zh.is_empty(), "{name}");
        assert_ne!(bae_effects::category_zh(&t.info.category), "其他");
        library.register(t.effect());
        assert!(library.transition(name).is_some());
    }
    assert!(library.get(DISSOLVE).is_none());
    assert_eq!(library.len(), bae_effects::builtins().len());
    assert!(
        bae_effects::builtins()
            .iter()
            .all(|b| !b.effect().is_transition())
    );
}
