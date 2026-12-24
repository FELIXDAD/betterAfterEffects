//! Solves the equations of `matting.wgsl` on a grid half as large, and from there on the
//! grid itself.
use std::sync::Arc;

use bae_gpu::wgpu::{self, TextureFormat::Rgba32Float};
use bae_render::{GpuImage, IRect, RenderError};

use crate::{
    EffectTarget,
    effects::image_grid,
    gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter},
};

const LABEL: &str = "bae.effects.matting";
const BYTES: u32 = 96;
const TILE: u32 = 8;
/// Bytes of a tile in the vectors, and in the equations (matting.wgsl).
const FIELDS: u64 = 512 * 4;
const ROW: u64 = 768 * 4;

/// Every pass: entry point, slots besides the uniform, workgroup.
const PASSES: [(&str, &[u32], [u32; 3]); 9] = [
    ("reset", &[5], [1, 1, 1]),
    ("mark", &[2, 5, 7, 16], [8, 8, 1]),
    ("arrange", &[6, 9, 14], [1, 1, 1]),
    ("begin", &[1, 2, 3, 8, 10, 12, 15, 16], [8, 8, 1]),
    ("residual", &[2, 6, 8, 11, 12, 16], [8, 8, 1]),
    ("apply", &[6, 8, 11, 12, 13], [8, 8, 1]),
    ("gather", &[6, 9, 13, 14], [256, 1, 1]),
    ("step_on", &[12, 14], [8, 8, 1]),
    ("lines", &[1, 2, 4, 6, 8, 12, 16], [8, 8, 1]),
];

pub(super) fn prewarm(rt: &gpu::Runtime) -> Result<(), RenderError> {
    for (entry, ..) in PASSES {
        kernel(rt, entry)?;
    }
    Ok(())
}

fn kernel(rt: &gpu::Runtime, entry: &'static str) -> Result<Arc<Kernel>, RenderError> {
    let (_, slots, workgroup) = PASSES
        .into_iter()
        .find(|p| p.0 == entry)
        .expect("a pass of the table");
    let key = KernelKey {
        owner: LABEL.into(),
        entry: entry.into(),
        variant: 0,
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: LABEL,
            wgsl: [
                image_grid::CHANNEL_MATH,
                crate::common::STORED,
                bae_gpu::wgsl!("../../../shaders/image_grid.wgsl"),
                bae_gpu::wgsl!("matting.wgsl"),
            ]
            .concat(),
            entry,
            bindings: std::iter::once((0, Binding::Uniform(BYTES)))
                .chain(slots.iter().map(|&slot| {
                    let kind = match slot {
                        1..=3 | 16 => Binding::Texture,
                        4 => Binding::Storage(Rgba32Float),
                        6 | 8 | 11 | 15 => Binding::ReadBuffer,
                        _ => Binding::ReadWriteBuffer,
                    };
                    (slot, kind)
                }))
                .collect(),
            workgroup,
        })
    })
}

#[derive(Clone, Copy)]
pub(super) enum Picture<'a> {
    /// The layer itself, and one of `halve`'s.
    Layer(&'a GpuImage),
    Small(&'a GpuImage),
}

#[derive(Clone, Copy)]
pub(super) struct Grid<'a> {
    pub size: [u32; 2],
    pub picture: Picture<'a>,
    pub region: &'a GpuImage,
    /// Pixels of the layer along one of the grid's.
    pub cell: u32,
}

pub(super) struct Solved {
    /// Where the tiles of the last grid are in `vectors`.
    pub slots: wgpu::Buffer,
    pub vectors: wgpu::Buffer,
    /// The lines rgb -> alpha of the last grid, if asked for.
    pub lines: Option<GpuImage>,
}

struct Space {
    list: wgpu::Buffer,
    args: wgpu::Buffer,
    rows: wgpu::Buffer,
    vectors: wgpu::Buffer,
    sums: wgpu::Buffer,
    steps: wgpu::Buffer,
}

/// `reach`: pixels of the last grid the region goes from the edge.
pub(super) fn solve(
    target: &mut dyn EffectTarget,
    rt: &Arc<gpu::Runtime>,
    grids: [Grid<'_>; 2],
    near: &GpuImage,
    reach: f64,
    with_lines: bool,
) -> Result<Solved, RenderError> {
    let tiles = |g: &Grid<'_>| g.size.map(|n| n.div_ceil(TILE));
    let count = |g: &Grid<'_>| tiles(g)[0] * tiles(g)[1];
    // Edges take a part of a picture: more of it the farther around them is looked.
    let share = (reach / 50.).clamp(0.08, 0.4);
    let most = |g: &Grid<'_>| (2048 + (f64::from(count(g)) * share) as u32).min(count(g));
    let room = u64::from(grids.iter().map(most).max().unwrap_or(1).max(1));
    let space = Space {
        list: rt.scratch("bae.matting.list", 4 * room),
        args: rt.scratch("bae.matting.args", 32),
        rows: rt.scratch("bae.matting.rows", ROW * room),
        vectors: rt.scratch("bae.matting.vectors", FIELDS * room),
        sums: rt.scratch("bae.matting.sums", 8 * room),
        steps: rt.scratch("bae.matting.steps", 32),
    };
    const SLOTS: [&str; 2] = ["bae.matting.slots.half", "bae.matting.slots"];
    let mut before: Option<(wgpu::Buffer, GpuImage, [u32; 2])> = None;
    let mut slots = None;
    for (i, grid) in grids.iter().enumerate() {
        let last = i == 1;
        let own = rt.scratch(SLOTS[i], u64::from(4 * (4 + count(grid))).max(32));
        let [w, h] = grid.size;
        let [across, down] = tiles(grid);
        let mut u = UniformWriter::with_size(BYTES as usize);
        u.u32(0, w)
            .u32(4, h)
            .u32(8, across)
            .u32(12, down)
            .u32(16, most(grid))
            .f32(20, if last && !with_lines { 1e-7 } else { 1e-6 })
            .f32(24, 1.)
            .f32(28, 1e-11)
            .f32(40, 1e-5)
            .u32(80, grid.cell);
        if let Some((.., [w, h])) = &before {
            u.u32(32, *w).u32(36, *h);
        }
        let picture = match grid.picture {
            Picture::Layer(image) => {
                u.u32(44, 1);
                image_grid::image_coords(&mut u, 48, image, 1.);
                image
            }
            Picture::Small(image) => image,
        };
        let offset = gpu::push_uniform(rt, &u);
        let lines = (!last || with_lines)
            .then(|| target.allocate_format(IRect::from_size(w, h), 1., Rgba32Float))
            .transpose()?;
        let (from, start) = match &before {
            Some((slots, lines, _)) => (slots.clone(), Some(lines.clone())),
            None => (own.clone(), None),
        };
        let group = |kernel: &Kernel| {
            let resources: Vec<Resource<'_>> = kernel
                .bindings
                .iter()
                .map(|&(slot, _)| match slot {
                    1 => Resource::View(&picture.view),
                    2 => Resource::View(&grid.region.view),
                    3 => (start.as_ref()).map_or(Resource::Uniform, |l| Resource::View(&l.view)),
                    4 => (lines.as_ref()).map_or(Resource::Uniform, |l| Resource::View(&l.view)),
                    5 | 6 => Resource::Buffer(&own),
                    7 | 8 => Resource::Buffer(&space.list),
                    9 => Resource::Buffer(&space.args),
                    10 | 11 => Resource::Buffer(&space.rows),
                    12 => Resource::Buffer(&space.vectors),
                    13 => Resource::Buffer(&space.sums),
                    14 => Resource::Buffer(&space.steps),
                    15 => Resource::Buffer(&from),
                    16 => Resource::View(&near.view),
                    _ => Resource::Uniform,
                })
                .collect();
            rt.bind_group(kernel, &resources)
        };
        // How many steps: the way across the region is what takes them.
        let steps = if last { 20. } else { 30. } + reach;
        let steps = (steps as usize).min(160);
        enum Over {
            Groups([u32; 2]),
            /// The tiles, while there are steps to go or whatever came of them.
            Going,
            Tiles,
        }
        let mut run = |entries: &[(&'static str, Over)], times: usize| {
            let kernels = entries
                .iter()
                .map(|(entry, over)| {
                    let kernel = kernel(rt, entry)?;
                    let group = group(&kernel);
                    Ok((kernel, group, over))
                })
                .collect::<Result<Vec<_>, RenderError>>()?;
            let pass = target.compute_pass();
            for _ in 0..times {
                for (kernel, group, over) in &kernels {
                    pass.set_pipeline(&kernel.pipeline);
                    pass.set_bind_group(0, group, &[offset]);
                    match over {
                        Over::Groups([x, y]) => pass.dispatch_workgroups(*x, *y, 1),
                        Over::Going => pass.dispatch_workgroups_indirect(&space.args, 0),
                        Over::Tiles => pass.dispatch_workgroups_indirect(&space.args, 16),
                    }
                }
            }
            Ok::<_, RenderError>(())
        };
        run(
            &[
                ("reset", Over::Groups([1, 1])),
                ("mark", Over::Groups([across, down])),
                ("arrange", Over::Groups([1, 1])),
                ("begin", Over::Tiles),
                ("residual", Over::Tiles),
            ],
            1,
        )?;
        run(
            &[
                ("apply", Over::Going),
                ("gather", Over::Groups([1, 1])),
                ("step_on", Over::Going),
            ],
            steps,
        )?;
        if let Some(lines) = &lines {
            run(&[("lines", Over::Tiles)], 1)?;
            before = Some((own.clone(), lines.clone(), grid.size));
        }
        target.flush();
        slots = Some(own);
    }
    Ok(Solved {
        slots: slots.expect("two grids"),
        vectors: space.vectors,
        lines: before.filter(|_| with_lines).map(|b| b.1),
    })
}
