//! Foam: bubbles that a producer lets out, as circles or as pictures of bubbles.
//! ([`super::bubbles`] has where they are.)
use super::bubbles::{Bubble, Flow, Foams, RATE, SPEED, Weather, steps};
use super::flat::{Drawn, Flat, Look};
use super::pictures::Pictures;
use super::{Kind, Scene, surface, water};
use crate::gpu::UniformWriter;
use crate::params::Params;
use crate::{EffectTarget, common};
use bae_model::Time;
use bae_render::effect::Store;
use bae_render::{GpuImage, IRect, RenderError};

/// How bubbles are drawn: `Foam` in the shader, and the numbers of a sprite.
pub(super) static LOOK: Look = Look {
    label: "bae.effects.foam",
    wgsl: || bae_gpu::wgsl!("foam.wgsl").into(),
    bytes: 64,
    numbers: &[4, 3],
    through: true,
};
/// What a sprite is.
const RING: f32 = 0.;
const PRODUCER: f32 = 1.;
const UNIVERSE: f32 = 2.;
const BUBBLE: f32 = 3.;
/// How fine the flow map is looked at.
const CELLS: f32 = 256.;
/// What a step goes by.
pub(super) const OVER_TIME: &[u32] = &[
    4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32, 34, 36, 38, 40, 42, 44, 46, 48, 66,
];

/// The bubbles, and what draws them.
#[derive(Default)]
pub(crate) struct Foam {
    foams: Foams,
    flow: Pictures,
    pub(super) flat: Flat,
}

fn step_time(k: usize) -> Time {
    Time::from_seconds(k as f64 / RATE)
}

pub(super) fn times(t: f64) -> Vec<Time> {
    let last = (t * RATE).ceil().clamp(0., 20. * 60. * RATE) as usize;
    (0..=last).map(step_time).collect()
}

fn weather(scene: &Scene<'_>, p: Params<'_>, universe: bool) -> Weather {
    let [width, height] = scene.size.map(|v| f64::from(v.max(1.)));
    let zoom = p.f(46).max(1e-3);
    let point = scene.point_of(p, 4);
    // (Or the producer stays where it is however large all of it is.)
    let far = if p.b(12) { 1. } else { 1. / zoom };
    let towards = |id| {
        let (sin, cos) = p.f(id).to_radians().sin_cos();
        move |much: f64| [sin * much * SPEED, -cos * much * SPEED]
    };
    let shape = width / height;
    let all = p.f(48).max(1e-3);
    Weather {
        at: [
            (point.x - 0.5 * width) / width * far,
            (point.y - 0.5 * height) / width * far,
        ],
        reach: [6, 8].map(|id| p.f(id).max(0.)),
        angle: p.f(10).to_radians(),
        rate: p.f(14).clamp(0., 100.),
        size: p.f(16).max(0.),
        variance: p.f(18).max(0.),
        growth: p.f(22).clamp(0., 1.),
        life: p.f(20),
        strength: p.f(24),
        speed: towards(28)(p.f(26)),
        wind: towards(32)(p.f(30)),
        turbulence: p.f(34),
        wobble: p.f(36),
        repulsion: p.f(38),
        pop: p.f(40),
        viscosity: p.f(42).max(0.),
        stickiness: p.f(44).max(0.),
        universe: 0.5 * all,
        steepness: p.f(66),
        map: match universe {
            true => [1. / all, shape / all],
            false => [zoom, zoom * shape],
        },
        parts: p.popup(70).clamp(1, 3) as u32,
    }
}

/// What is drawn, in pixels of the picture.
#[derive(Default)]
struct Sprites(Vec<f32>);

impl Sprites {
    /// `turn`: of the shape; `aside`: how much less its picture is turned.
    fn add(&mut self, at: [f64; 2], half: [f64; 2], [turn, aside]: [f64; 2], what: f32) {
        let [x, y] = at.map(|v| v as f32);
        let [a, b] = half.map(|v| v as f32);
        (self.0).extend([x, y, a, b, turn as f32, aside as f32, what]);
    }
}

pub(super) fn render(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    [own, sky, map]: [Option<&GpuImage>; 3],
    roi: IRect,
    foam: &Foam,
) -> Result<GpuImage, RenderError> {
    let p = scene.p;
    let universe = p.popup(68) != 2;
    let [width, height] = scene.size.map(|v| f64::from(v.max(1.)));
    let light = map
        .filter(|_| p.f(66) > 0. || p.popup(2) == 2)
        .map(|map| {
            let [w, h] = scene.size;
            let fine = CELLS / w.max(h).max(1.);
            let cells = [w, h].map(|v| (v * fine).round().max(2.) as u32);
            let light = foam.flow.of(target, map, cells)?;
            // (Blue does not count.)
            let light: Vec<f32> = light.iter().map(|c| 0.5 * (c[0] + c[1])).collect();
            Ok::<_, RenderError>((cells, light))
        })
        .transpose()?;
    let flow = light.as_ref().map(|(cells, light)| Flow {
        size: cells.map(|n| n as usize),
        light: light.as_slice(),
    });
    let changes = !p.p.parameter_samples.is_empty();
    let of = |step: u32| {
        let p = if changes {
            p.at_time(step_time(step as usize))
        } else {
            p
        };
        weather(scene, p, universe)
    };
    let t = p.p.time.as_seconds().max(0.);
    let patient = !bae_render::is_interactive_thread();
    let seed = Kind::Foam.seed() ^ p.f(72).round().max(0.) as u32;
    let Some(crowd) = (foam.foams).at(seed, flow.as_ref(), t, &of, changes, patient) else {
        return Err(bae_render::warming_up("the bubbles"));
    };

    let scale = p.p.scale;
    let zoom = p.f(46).max(1e-3) * width * scale;
    let middle = [(0, width, roi.x0), (1, height, roi.y0)]
        .map(|(i, size, from)| (f64::from(scene.origin[i]) + 0.5 * size) * scale - f64::from(from));
    // (How much of the last step is still to come.)
    let left = (f64::from(steps(t)) - t * RATE).max(0.);
    let drawn = p.popup(2) == 3;
    let look = match p.popup(52) {
        1 if own.is_none() => 0,
        look => look.clamp(1, 19),
    };
    let mut sprites = Sprites::default();
    if !drawn {
        let now = weather(scene, p, universe);
        let at = [0, 1].map(|k| middle[k] + zoom * now.at[k]);
        let reach = now.reach.map(|v| v * zoom);
        sprites.add(at, reach, [now.angle, 0.], PRODUCER);
        sprites.add(middle, [zoom * now.universe; 2], [0.; 2], UNIVERSE);
    }
    let what = if drawn && look > 0 { BUBBLE } else { RING };
    let shown = |b: &&Bubble| !b.popped;
    let mut large = 0f64;
    let mut each = |b: &Bubble| {
        let at =
            [0, 1].map(|k| middle[k] + zoom * (f64::from(b.at[k]) - left * f64::from(b.came[k])));
        let half = zoom * f64::from(b.half * b.grown);
        // (No picture reaches further than its corners.)
        let far = 1.5 * half * (1. + f64::from(b.long.abs())) + 1.;
        let [w, h] = roi.size().map(f64::from);
        if at[0] < -far || at[1] < -far || at[0] > w + far || at[1] > h + far {
            return;
        }
        large += half * half;
        let long = f64::from(b.long);
        let turn = f64::from(b.turn) - left / RATE * f64::from(b.spin);
        let aside = match p.popup(56) {
            2 => 0.,
            3 => turn - f64::from(b.speed[1]).atan2(b.speed[0].into()),
            _ => turn,
        };
        sprites.add(
            at,
            [half * (1. - long), half * (1. + long)],
            [turn, aside],
            what,
        );
    };
    match p.popup(50) {
        2 => crowd.bubbles.iter().filter(shown).rev().for_each(&mut each),
        _ => crowd.bubbles.iter().filter(shown).for_each(&mut each),
    }

    let mut u = UniformWriter::with_size(LOOK.bytes);
    let size = |image: Option<&GpuImage>| image.unwrap_or(input).rect.size().map(|v| v as f32);
    u.f32s(0, &roi.size().map(|v| v as f32))
        .f32s(
            8,
            &[0, 1].map(|k| (middle[k] - 0.5 * [width, height][k] * scale) as f32),
        )
        .f32s(16, &[width, height].map(|v| (v * scale) as f32))
        .f32s(24, &size(own))
        .f32s(32, &size(sky))
        .u32(40, look as u32);
    if sky.is_some() {
        u.f32s(48, &[p.f(60) as f32, p.f(62) as f32]);
    }
    let own = own
        .map(|image| common::premultiplied(target, image))
        .transpose()?;
    let sky = sky
        .map(|image| common::premultiplied(target, image))
        .transpose()?;
    let pictures = [own, sky].map(|image| image.unwrap_or_else(|| input.clone()));
    let through = what == BUBBLE && p.popup(50) == 1;
    let count = sprites.0.len() / LOOK.size();
    let pixels = 4. * large / count.max(1) as f64;
    let drawn = Drawn {
        sprites: &sprites.0,
        pixels,
        uniforms: &u,
        pictures: &pictures,
        through,
    };
    let out = foam
        .flat
        .draw(&LOOK, target, &drawn, (roi, input.pixel_scale))?;
    if let (2, Some(map)) = (p.popup(2), map) {
        let below = water::flow_background(target, p, input, map, roi)?;
        return surface::composite(Kind::Foam, target, scene, &below, &out);
    }
    match p.p.store() {
        Store::All => Ok(out),
        how => common::stored(target, &out, how),
    }
}
