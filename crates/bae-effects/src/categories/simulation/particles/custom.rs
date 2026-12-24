//! Shatter's Custom Shatter Map: every patch of one colour of a layer is a piece. The
//! picture is read back when it changes, and its patches are traced.
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::{EffectTarget, common};
use bae_gpu::transfer::{PendingReadback, TextureReadback};
use bae_gpu::wgpu;
use bae_render::model::extrude::{P, bridge};
use bae_render::{GpuImage, RenderError};
use glam::DVec2;
use std::hash::BuildHasher;
use std::sync::{Arc, Mutex};

/// Pixels of the map along its longer side at most.
const MOST: u32 = 2048;
/// Patches smaller than this many pixels belong to the one beside them.
const CRUMB: usize = 3;
/// How far a traced edge may be from the pixels', in pixels.
const LOOSE: f64 = 0.6;

/// A piece: one line around it and its holes, on a layer of 1 by 1.
pub(super) struct Patch {
    pub around: Vec<DVec2>,
    /// White Tiles Fixed keeps it where it is.
    pub white: bool,
}

pub(super) struct Patches {
    /// Not that of others.
    pub id: u64,
    pub all: Vec<Patch>,
}

impl Patches {
    /// The layer as one.
    pub fn whole() -> Self {
        let around = [DVec2::ZERO, DVec2::X, DVec2::ONE, DVec2::Y].to_vec();
        let all = vec![Patch {
            around,
            white: false,
        }];
        Self { id: 0, all }
    }
}

struct Pending {
    of: Option<u64>,
    read: PendingReadback,
}

#[derive(Default)]
pub(super) struct Custom {
    done: Mutex<Option<(Option<u64>, Arc<Patches>)>>,
    pending: Mutex<Option<Pending>>,
}

fn kernel(rt: &gpu::Runtime) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from("bae.effects/shatter"),
        entry: Arc::from("tell"),
        variant: 0,
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: "bae.effects.shatter_map",
            wgsl: bae_gpu::wgsl!("shatter_map.wgsl").into(),
            entry: "tell",
            bindings: vec![
                (0, Binding::Uniform(16)),
                (1, Binding::Texture),
                (2, Binding::Storage(wgpu::TextureFormat::Rgba8Unorm)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

pub(super) fn prewarm(rt: &gpu::Runtime) -> Result<(), RenderError> {
    kernel(rt).map(|_| ())
}

impl Custom {
    /// The patches of `map`. Where nothing may wait for the GPU they are an error until they
    /// are known, and the picture is asked for again.
    pub fn patches(
        &self,
        target: &mut dyn EffectTarget,
        map: &GpuImage,
    ) -> Result<Arc<Patches>, RenderError> {
        let of = map.content_key();
        if let Some((known, patches)) = &*self.done.lock().unwrap()
            && of.is_some()
            && *known == of
        {
            return Ok(patches.clone());
        }
        let failed = |e: bae_gpu::GpuError| RenderError::Other(e.to_string());
        let gpu = target.gpu().clone();
        let waits = !bae_render::is_interactive_thread();
        let mut pending = self.pending.lock().unwrap();
        if pending.as_ref().is_none_or(|p| p.of != of) || waits {
            *pending = Some(Pending {
                of,
                read: read(target, map)?,
            });
        }
        let read = if waits {
            pending.take().unwrap().read.wait(&gpu)
        } else {
            let _ = gpu.device().poll(wgpu::PollType::Poll);
            match pending.as_ref().unwrap().read.try_finish() {
                Some(read) => read,
                None => return Err(bae_render::warming_up("the shatter map")),
            }
        };
        *pending = None;
        let read = read.map_err(failed)?;
        let kinds: Vec<u8> = read.data.as_chunks::<4>().0.iter().map(|c| c[0]).collect();
        let size = [read.width as usize, read.height as usize];
        let id = rustc_hash::FxBuildHasher.hash_one((size, &kinds));
        let mut done = self.done.lock().unwrap();
        let patches = match &*done {
            Some((_, patches)) if patches.id == id => patches.clone(),
            _ => Arc::new(Patches {
                id,
                all: trace(&kinds, size),
            }),
        };
        *done = Some((of, patches.clone()));
        Ok(patches)
    }
}

/// Which of the eight colours every pixel is of, on its way back.
fn read(target: &mut dyn EffectTarget, map: &GpuImage) -> Result<PendingReadback, RenderError> {
    let map = common::premultiplied(target, map)?;
    let rt = gpu::runtime(target.gpu());
    let [w, h] = map.rect.size();
    let less = (f64::from(MOST) / f64::from(w.max(h).max(1))).min(1.);
    let size = [w, h].map(|v| (f64::from(v) * less).ceil().max(1.) as u32);
    // (Not from the pool, whose textures may be larger.)
    let texture = rt.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bae.effects.shatter_map"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let kernel = kernel(&rt)?;
    let view = texture.create_view(&Default::default());
    let resources = [
        Resource::Uniform,
        Resource::View(&map.view),
        Resource::View(&view),
    ];
    let group = rt.bind_group(&kernel, &resources);
    let mut u = UniformWriter::with_size(16);
    u.u32(0, w).u32(4, h).u32(8, size[0]).u32(12, size[1]);
    let offset = rt.uniform(&u.bytes);
    let mut pass = target.encoder().begin_compute_pass(&Default::default());
    gpu::dispatch(&mut pass, &kernel, &group, &[offset], size);
    drop(pass);
    target.flush();
    TextureReadback::start(target.gpu(), &texture).map_err(|e| RenderError::Other(e.to_string()))
}

type Spot = (i32, i32);

/// The patches of a picture whose pixels are of these kinds.
fn trace(kinds: &[u8], size: [usize; 2]) -> Vec<Patch> {
    let [w, h] = size;
    let (labels, white) = patches(kinds, size);
    let at = |x: i32, y: i32| match x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
        true => labels[y as usize * w + x as usize],
        false => u32::MAX,
    };
    // Where more than two edges meet, and the picture's corners: every line between two of
    // these is made simpler once, the same for the patches on both sides of it.
    let fixed = |(x, y): Spot| {
        let around = [at(x - 1, y - 1), at(x, y - 1), at(x, y), at(x - 1, y)];
        let edges = (0..4).filter(|&i| around[i] != around[(i + 1) % 4]).count();
        edges > 2 || around.iter().filter(|&&l| l == u32::MAX).count() == 3
    };
    let mut lines: Vec<(Vec<P>, Vec<Vec<P>>)> = white.iter().map(|_| Default::default()).collect();
    // Above every pixel whose own neighbour there is another patch an edge runs to the right,
    // and every line around a patch or a hole has one.
    let mut seen = vec![false; w * h];
    for start in 0..w * h {
        let (x, y) = ((start % w) as i32, (start / w) as i32);
        let label = labels[start];
        if seen[start] || at(x, y - 1) == label {
            continue;
        }
        // Along the patch, which is on the right.
        let mut line: Vec<Spot> = Vec::new();
        let (mut spot, mut way) = ((x, y), (1, 0));
        loop {
            line.push(spot);
            if way == (1, 0) {
                seen[spot.1 as usize * w + spot.0 as usize] = true;
            }
            spot = (spot.0 + way.0, spot.1 + way.1);
            // The pixels ahead, on the right and on the left of the way.
            let pixel = |side: i32| {
                let across = (-way.1 * side, way.0 * side);
                let twice = |a: i32, b: i32| (a + b - 1).div_euclid(2);
                at(
                    spot.0 + twice(way.0, across.0),
                    spot.1 + twice(way.1, across.1),
                )
            };
            if pixel(1) != label {
                way = (-way.1, way.0);
            } else if pixel(-1) == label {
                way = (way.1, -way.0);
            }
            if spot == (x, y) && way == (1, 0) {
                break;
            }
        }
        let line = simpler(&line, fixed);
        let next = line.iter().cycle().skip(1);
        let twice: f64 = line
            .iter()
            .zip(next)
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum();
        let of = &mut lines[label as usize];
        match twice > 0. {
            _ if line.len() < 3 => {}
            true => of.0 = line,
            false => of.1.push(line),
        }
    }
    let scale = DVec2::new(1. / w as f64, 1. / h as f64);
    let patch = |((around, holes), white): ((Vec<P>, Vec<Vec<P>>), &bool)| {
        let around = if holes.is_empty() {
            around
        } else {
            bridge(&around, &holes)
        };
        Patch {
            around: around
                .into_iter()
                .map(|p| DVec2::from_array(p) * scale)
                .collect(),
            white: *white,
        }
    };
    let all = lines
        .into_iter()
        .zip(&white)
        .filter(|((p, _), _)| p.len() > 2);
    all.map(patch).collect()
}

/// Which patch each pixel is in, and whether each patch is white.
fn patches(kinds: &[u8], [w, h]: [usize; 2]) -> (Vec<u32>, Vec<bool>) {
    let mut labels = vec![u32::MAX; w * h];
    let mut sizes: Vec<usize> = Vec::new();
    let mut white = Vec::new();
    let mut open = Vec::new();
    for start in 0..w * h {
        if labels[start] != u32::MAX {
            continue;
        }
        let label = sizes.len() as u32;
        labels[start] = label;
        open.push(start);
        let mut size = 0;
        while let Some(i) = open.pop() {
            size += 1;
            let (x, y) = (i % w, i / w);
            let beside = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for j in beside.into_iter().flatten() {
                if labels[j] == u32::MAX && kinds[j] == kinds[start] {
                    labels[j] = label;
                    open.push(j);
                }
            }
        }
        sizes.push(size);
        white.push(kinds[start] == 7);
    }
    // What is only a crumb goes to the patch before it.
    for i in 1..w * h {
        if sizes[labels[i] as usize] < CRUMB {
            labels[i] = labels[if i % w > 0 { i - 1 } else { i - w }];
        }
    }
    (labels, white)
}

/// A line around pixels, that is only ever a pixel long in a direction, as straight lines.
fn simpler(line: &[Spot], fixed: impl Fn(Spot) -> bool) -> Vec<P> {
    let n = line.len();
    let ends: Vec<usize> = (0..n).filter(|&i| fixed(line[i])).collect();
    let mut out = Vec::new();
    if ends.is_empty() {
        // From the same one on and the same way around for both sides.
        let first = (0..n).min_by_key(|&i| line[i]).unwrap();
        let after = |k: usize| line[(first + k) % n];
        let turned = after(n - 1) < after(1);
        let mut spots: Vec<Spot> = (0..=n).map(after).collect();
        if turned {
            spots.reverse();
        }
        out = straight(&spots, true);
        if turned {
            out.reverse();
        }
        return out;
    }
    for (i, &from) in ends.iter().enumerate() {
        let to = ends[(i + 1) % ends.len()];
        let long = (to + n - from - 1) % n + 1;
        let mut spots: Vec<Spot> = (0..=long).map(|k| line[(from + k) % n]).collect();
        let key = |s: &[Spot]| (s[0], s[1]);
        let back: Vec<Spot> = spots.iter().rev().copied().collect();
        let turned = key(&back) < key(&spots);
        if turned {
            spots = back;
        }
        let mut part = straight(&spots, false);
        if turned {
            part.reverse();
        }
        part.pop();
        out.extend(part);
    }
    out
}

/// Through the middles of the steps, and through the corners between two long ones; without
/// those that are nearly on the way. `closed`: it ends where it began.
fn straight(spots: &[Spot], closed: bool) -> Vec<P> {
    let mut corners = vec![spots[0]];
    for i in 1..spots.len() - 1 {
        let (a, b, c) = (spots[i - 1], spots[i], spots[i + 1]);
        if (b.0 - a.0, b.1 - a.1) != (c.0 - b.0, c.1 - b.1) {
            corners.push(b);
        }
    }
    corners.push(spots[spots.len() - 1]);
    let point = |(x, y): Spot| [f64::from(x), f64::from(y)];
    let long = |i: usize| {
        let (a, b) = (corners[i], corners[i + 1]);
        (a.0 - b.0).abs() + (a.1 - b.1).abs()
    };
    let sides = corners.len() - 1;
    let mut through = Vec::with_capacity(sides * 2 + 1);
    if !closed || long(sides - 1).min(long(0)) > 2 {
        through.push(point(corners[0]));
    }
    for i in 0..sides {
        let (a, b) = (point(corners[i]), point(corners[i + 1]));
        through.push([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]);
        if i + 1 < sides && long(i).min(long(i + 1)) > 2 {
            through.push(b);
        }
    }
    if closed {
        through.push(through[0]);
    } else {
        through.push(point(corners[sides]));
    }
    let far = |a: P, b: P, p: P| {
        let (d, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let long = d[0].hypot(d[1]);
        match long < 1e-9 {
            true => q[0].hypot(q[1]),
            false => ((d[0] * q[1] - d[1] * q[0]) / long).abs(),
        }
    };
    let mut kept = vec![false; through.len()];
    let mut open = vec![(0, through.len() - 1)];
    while let Some((from, to)) = open.pop() {
        kept[from] = true;
        kept[to] = true;
        let between = (from + 1..to).map(|i| (far(through[from], through[to], through[i]), i));
        if let Some((d, i)) = between.max_by(|a, b| a.0.total_cmp(&b.0))
            && (d > LOOSE || closed && from == 0 && to == through.len() - 1)
        {
            open.extend([(from, i), (i, to)]);
        }
    }
    let mut out: Vec<P> = (through.into_iter().zip(kept))
        .filter_map(|(p, kept)| kept.then_some(p))
        .collect();
    if closed {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(p: &[DVec2]) -> f64 {
        let next = p.iter().cycle().skip(1);
        p.iter().zip(next).map(|(a, b)| a.perp_dot(*b)).sum::<f64>() * 0.5
    }

    /// The patches of a picture lie side by side: a disc with a square hole in it, a slanted
    /// corner and what is left.
    #[test]
    fn patches_cover_the_picture_once_and_have_straight_edges() {
        let (w, h) = (200, 100);
        let kind = |x: i32, y: i32| match () {
            _ if (55..65).contains(&x) && (45..55).contains(&y) => 2,
            _ if (x - 60).pow(2) + (y - 50).pow(2) < 900 => 4,
            _ if x > 130 && 3 * y < 2 * (x - 130) => 0,
            _ => 7,
        };
        let kinds: Vec<u8> = (0..w * h).map(|i| kind(i % w, i / w)).collect();
        let all = trace(&kinds, [w as usize, h as usize]);
        assert_eq!(all.len(), 4);
        let sizes: Vec<f64> = (all.iter())
            .map(|p| area(&p.around) * f64::from(w * h))
            .collect();
        assert!((sizes.iter().sum::<f64>() - f64::from(w * h)).abs() < 1e-6);
        assert_eq!(all.iter().filter(|p| p.white).count(), 1);
        let near = |size: f64, off: f64| sizes.iter().any(|s| (s - size).abs() < off);
        assert!(near(100., 1e-6), "the square: {sizes:?}");
        let round = kinds.iter().filter(|k| **k == 4).count() as f64;
        assert!(near(round, 25.), "the disc: {round}, {sizes:?}");
        // A straight slope is two corners, whatever its pixels.
        let corner = all
            .iter()
            .find(|p| p.around.iter().any(|q| q.x > 0.99 && q.y < 0.01) && !p.white);
        assert!(corner.unwrap().around.len() < 8);
        let disc = all.iter().map(|p| p.around.len()).max().unwrap();
        assert!(disc < 80, "{disc}");
    }
}
