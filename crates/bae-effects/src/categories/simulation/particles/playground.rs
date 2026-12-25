//! Particle Playground: dots or copies of a layer, from a cannon, a grid, a layer or each
//! other. ([`super::play`] has where they are.)
use super::Scene;
use super::flat::{Drawn, Flat, Look};
use super::history::hash;
use super::pictures::Pictures;
use super::play::{
    Affects, Cannon, Channel, Field, Grid, MOST, Map, Particle, Rules, Swarms, steps, towards_part,
};
use crate::gpu::UniformWriter;
use crate::params::Params;
use crate::{EffectTarget, common};
use bae_model::{Time, Value};
use bae_render::effect::{Store, draws_at_most};
use bae_render::{EffectParams, GpuImage, IRect, RenderError, RenderMask};

pub(super) static LOOK: Look = Look {
    label: "bae.effects.playground",
    wgsl: || crate::wgsl!("playground.wgsl").into(),
    bytes: 16,
    numbers: &[4, 2, 4],
    through: false,
};
/// How fine the maps are looked at.
const CELLS: f32 = 1024.;
/// In how many lines a curve of the wall is cut, as in AE.
const LINES: usize = 16;
/// The layers, as the inputs come.
pub(super) const LAYERS: [u32; 9] = [201, 281, 501, 551, 253, 303, 353, 403, 423];
/// What a step goes by.
pub(super) const OVER_TIME: &[u32] = &[
    101, 102, 103, 104, 105, 106, 107, 108, 110, 131, 132, 133, 134, 135, 136, 137, 202, 204, 231,
    233, 252, 255, 256, 331, 332, 333, 352, 355, 356, 381, 382, 402, 405, 406, 422, 425, 426, 472,
    475, 502, 504, 505, 506, 508, 509, 510, 512, 513, 517, 520, 521,
];
/// Of each choice of the menu, where the particles come from: 1 the cannon, 2 the grid, 4 a
/// layer, 8 particles.
const FROM: [u8; 16] = [15, 0, 1, 2, 4, 8, 3, 5, 9, 6, 10, 12, 7, 11, 13, 14];

/// The particles, and what draws them.
#[derive(Default)]
pub(crate) struct Play {
    swarms: Swarms,
    maps: Pictures,
    pub(super) flat: Flat,
}

/// Seconds of a step: a frame.
fn step(p: &EffectParams<'_>) -> f64 {
    p.frame_rate.as_f64().recip().clamp(1e-3, 1.)
}

fn step_time(k: u32, step: f64) -> Time {
    Time::from_seconds(f64::from(k) * step)
}

pub(super) fn times(p: &EffectParams<'_>) -> Vec<Time> {
    let step = step(p);
    let count = steps(p.time.as_seconds(), step).min((20. * 60. / step) as u32);
    // (And the next one: what the cannon shoots comes until then.)
    (0..=count).map(|k| step_time(k, step)).collect()
}

fn affects(p: Params<'_>, from: u32) -> Affects {
    Affects {
        from: FROM[(p.popup(from).clamp(1, 16) - 1) as usize],
        older: p.f(from + 3),
        feather: match from {
            472 => 0.,
            _ => p.f(from + 4),
        },
    }
}

fn color(p: Params<'_>, id: u32) -> [f64; 3] {
    match p.value(id) {
        Some(Value::Color([r, g, b, _])) => [*r, *g, *b],
        _ => [1., 0., 0.],
    }
}

/// What a channel of a map does: `first` is its menu, and `low` where its Min is.
fn channel(p: Params<'_>, first: u32, how: Option<u32>, low: u32) -> Channel {
    Channel {
        what: p.popup(first),
        how: how.map_or(1, |id| p.popup(id)),
        low: p.f(low),
        high: p.f(low + 1),
    }
}

fn rules(scene: &Scene<'_>, p: Params<'_>) -> Rules {
    let point = |id| scene.point_of(p, id).to_array();
    let count = |id| p.f(id).round().clamp(0., 10_000.) as u32;
    Rules {
        cannon: Cannon {
            at: point(101),
            barrel: p.f(102),
            rate: p.f(103),
            direction: p.f(105),
            spread: p.f(106),
            speed: p.f(107),
            speeds: p.f(108),
            color: color(p, 104),
            radius: p.f(110),
        },
        grid: Grid {
            at: point(131),
            size: [p.f(132), p.f(133)],
            count: [count(134), count(135)],
            color: color(p, 137),
            radius: p.f(136),
        },
        layer: [p.f(202), p.f(204)],
        burst: [p.f(231), p.f(233)],
        bursts: affects(p, 252),
        gravity: [p.f(331), p.f(332), p.f(333)],
        falls: affects(p, 352),
        repel: p.f(382),
        reach: p.f(381),
        repels: affects(p, 402),
        repelled: affects(p, 422),
        walled: affects(p, 472),
        given: affects(p, 517),
        gives: [502, 506, 510].map(|id| channel(p, id, None, id + 2)),
    }
}

/// The edges of the wall, from the layer's corner.
fn wall(mask: &RenderMask, origin: [f32; 2]) -> Vec<[[f32; 2]; 2]> {
    use kurbo::{ParamCurve, PathSeg};
    let path = bae_render::mask::to_bez_path(&mask.shape);
    let place = |p: kurbo::Point| [p.x as f32 - origin[0], p.y as f32 - origin[1]];
    let mut edges = Vec::new();
    for part in path.segments() {
        let lines = if matches!(part, PathSeg::Line(_)) {
            1
        } else {
            LINES
        };
        let at = |i: usize| place(part.eval(i as f64 / lines as f64));
        edges.extend((0..lines).map(|i| [at(i), at(i + 1)]));
    }
    edges
}

/// `p` as a map that changes nothing for good shows it.
fn seen(mut p: Particle, map: &Map, gives: &[Channel; 3], much: f32, size: [f32; 2]) -> Particle {
    let Some(color) = map.below(p.at, p.radius(), size).filter(|_| much > 0.) else {
        return p;
    };
    for (i, channel) in gives.iter().enumerate() {
        let by = channel.low as f32 + (channel.high - channel.low) as f32 * color[i];
        let made = |v: f32| match channel.how {
            2 => v + by,
            3 => (v - by).abs(),
            4 => v - by,
            5 => v * by,
            6 => v.min(by),
            7 => v.max(by),
            _ => by,
        };
        let set = |v: &mut f32| *v = towards_part(*v, made(*v), much);
        match channel.what {
            n @ 2..=4 => {
                let color = &mut p.color[n as usize - 2];
                set(color);
                // (In AE less than nothing of a colour is all of it.)
                if channel.how == 4 && *color < 0. {
                    *color = 1.;
                }
            }
            5 => set(&mut p.angle),
            7 => p.scale.iter_mut().for_each(set),
            8 => set(&mut p.scale[0]),
            9 => set(&mut p.scale[1]),
            10 => set(&mut p.at[0]),
            11 => set(&mut p.at[1]),
            15 => set(&mut p.color[3]),
            // (Speeds are for the next frame, and letters are not of dots.)
            _ => {}
        }
    }
    p
}

pub(super) fn render(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    layers: &[Option<GpuImage>],
    roi: IRect,
    play: &Play,
) -> Result<GpuImage, RenderError> {
    let p = scene.p;
    let layer = |id: u32| {
        let i = LAYERS.iter().position(|one| *one == id)?;
        layers.get(i)?.as_ref()
    };
    let size = scene.size.map(|v| v.max(1.));
    // Every map is asked for, and only then waited for.
    let mut waits = None;
    let mut of = 0;
    let mut map = |target: &mut dyn EffectTarget, id: u32, used: bool| {
        let image = layer(id).filter(|_| used)?;
        let [w, h] = image.rect.size().map(|v| v as f32);
        let fine = (CELLS / w.max(h).max(1.)).min(1.);
        let cells = [w, h].map(|v| (v * fine).round().max(2.) as u32);
        match play.maps.of(target, image, cells) {
            Ok(there) => {
                let key = image.content_key().unwrap_or_else(|| {
                    let bits = there.iter().flatten().map(|v| u64::from(v.to_bits()));
                    hash(0, bits)
                });
                of = hash(of, [u64::from(id), key]);
                let size = cells.map(|n| n as usize);
                Some(Map { size, cells: there })
            }
            Err(e) => {
                waits.get_or_insert(e);
                None
            }
        }
    };
    let now = rules(scene, p);
    let changes = !p.p.parameter_samples.is_empty();
    let gives = changes || now.gives.iter().any(|c| c.what > 1);
    let shows = [552, 556, 560].map(|id| channel(p, id, Some(id + 1), id + 2));
    let blown = map(target, 201, true).zip(layer(201));
    let own = |image: &GpuImage| {
        let scale = image.pixel_scale.recip();
        image.rect.size().map(|v| (f64::from(v) / scale) as f32)
    };
    let mut field = Field {
        size,
        step: step(p.p),
        blown: blown.map(|(map, image)| (map, own(image))),
        bursts: map(target, 253, true),
        falls: map(target, 353, true),
        repels: map(target, 403, true),
        repelled: map(target, 423, true),
        gives: map(target, 501, gives),
        wall: Vec::new(),
    };
    let copied = map(target, 303, layer(281).is_some());
    let shown = map(target, 551, shows.iter().any(|c| c.what > 1));
    if let Some(e) = waits {
        return Err(e);
    }
    if let Some(Value::PrimRef(path)) = p.p.value(453)
        && let Some(mask) = p.p.mask_paths.iter().find(|m| m.path == *path)
    {
        field.wall = wall(mask, scene.origin);
    }

    let of_step = |k: u32| {
        let p = if changes {
            p.at_time(step_time(k, field.step))
        } else {
            p
        };
        rules(scene, p)
    };
    let count = steps(p.p.time.as_seconds(), field.step);
    let patient = !bae_render::is_interactive_thread();
    let Some(swarm) = (play.swarms).at(&field, of, count, &of_step, changes, patient) else {
        return Err(bae_render::warming_up("the particles"));
    };
    let there = swarm.particles.len() as u64;
    draws_at_most(
        p.p,
        MOST as u64,
        match swarm.left_out {
            0 => 0,
            more => there.max(MOST as u64) + more,
        },
    );

    let scale = p.p.scale as f32;
    let from = [roi.x0 as f32, roi.y0 as f32];
    let copy = layer(281).map(|image| (image, own(image), affects(p, 302)));
    let changed = affects(p, 567);
    let [width, height] = roi.size().map(|v| v as f32);
    let mut sprites = Vec::with_capacity(LOOK.size() * swarm.particles.len());
    let mut large = 0f64;
    // The oldest is the nearest.
    for one in swarm.particles.iter().rev() {
        let age = field.age(one, count - 1);
        let mut one = *one;
        if let Some(map) = &shown {
            let much = changed.weight(one.from(), age);
            one = seen(one, map, &shows, much, size);
        }
        let mut half = one.half();
        let mut picture = 0.;
        if let Some((_, own, for_whom)) = &copy {
            let much = for_whom.weight(one.from(), age);
            let there = (copied.as_ref()).map_or(1., |map| map.light(&one, size));
            if much > 0. {
                // (Where it is but partly for one that shows through.)
                one.color[3] *= much * there;
                half = [0, 1].map(|k| 0.5 * own[k] * one.scale[k]);
                picture = 1.;
            }
        }
        let half = half.map(|v| (v * scale).abs());
        let at = [0, 1].map(|k| (one.at[k] + scene.origin[k]) * scale - from[k]);
        let far = half[0].hypot(half[1]) + 1.;
        let beside = at[0] < -far || at[1] < -far || at[0] > width + far || at[1] > height + far;
        if beside || one.color[3] <= 0. || half.contains(&0.) {
            continue;
        }
        large += f64::from(half[0] * half[1]);
        let [r, g, b, a] = one.color;
        let a = a.min(1.);
        let turn = one.angle.to_radians();
        sprites.extend([at[0], at[1], half[0], half[1], turn, picture]);
        sprites.extend([r * a, g * a, b * a, a]);
    }

    let mut u = UniformWriter::with_size(LOOK.bytes);
    let image = copy.as_ref().map(|(image, ..)| *image);
    let texels = image.unwrap_or(input).rect.size().map(|v| v as f32);
    u.f32s(0, &[width, height]).f32s(8, &texels);
    let picture = match image {
        Some(image) => common::premultiplied(target, image)?,
        None => input.clone(),
    };
    let drawn = Drawn {
        sprites: &sprites,
        pixels: 4. * large / (sprites.len() / LOOK.size()).max(1) as f64,
        uniforms: &u,
        pictures: &[picture, input.clone()],
        through: false,
    };
    let out = (play.flat).draw(&LOOK, target, &drawn, (roi, input.pixel_scale))?;
    match p.p.store() {
        Store::All => Ok(out),
        how => common::stored(target, &out, how),
    }
}
