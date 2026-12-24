//! [`Field::places`] found on the GPU: the same place for every pixel, in a fraction of the
//! time and without bringing eight bytes a pixel there (`nearest.wgsl`).

use std::sync::{Arc, Weak};

use bae_gpu::{
    GpuContext,
    wgpu::{self, util::DeviceExt},
};
use bae_render::RenderError;

use super::field::{Area, Field, SQUARE};
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime};

const LABEL: &str = "bae.effects.inner-outer-key.nearest";
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Uint;
/// `Sweep` in `nearest.wgsl`.
const BYTES: usize = 56;
/// The lengths of ways have 16 bits: so long a side at most, and none is as long.
const LONGEST: usize = u16::MAX as usize / 7;

/// A line of steps of one kind: the neighbour asked, the pixel across a corner that would be
/// asked before it, and the step's length.
struct Sweep {
    look: [i32; 2],
    corner: [i32; 2],
    step: u32,
}

const fn asks(look: [i32; 2], corner: [i32; 2], step: u32) -> Sweep {
    Sweep { look, corner, step }
}

/// The way down asks above to the left, above, above to the right and to the left, and what a
/// pixel has itself first; the way back up to the right, below to the left, below and below to
/// the right. Here the last asked are first.
const NONE: [i32; 2] = [0; 2];
const DOWN: [Sweep; 4] = [
    asks([-1, 0], [-1, -1], 5),
    asks([1, -1], [-1, -1], 7),
    asks([0, -1], [-1, -1], 5),
    asks([-1, -1], NONE, 7),
];
const UP: [Sweep; 4] = [
    asks([1, 1], NONE, 7),
    asks([0, 1], [-1, 1], 5),
    asks([-1, 1], NONE, 7),
    asks([1, 0], NONE, 5),
];

fn kernel(rt: &Runtime, entry: &'static str) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from(LABEL),
        entry: Arc::from(entry),
        variant: 0,
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: LABEL,
            wgsl: bae_gpu::wgsl!("nearest.wgsl").into(),
            entry,
            bindings: vec![
                (0, Binding::ReadBuffer),
                (1, Binding::UintTextureArray),
                (2, Binding::ReadBuffer),
                (3, Binding::ReadWriteBuffer),
                (4, Binding::ReadWriteBuffer),
                (5, Binding::ReadWriteBuffer),
                (6, Binding::ReadWriteBuffer),
                (7, Binding::Storage(FORMAT)),
            ],
            workgroup: if entry == "sweep" {
                [64, 1, 1]
            } else {
                [8, 8, 1]
            },
        })
    })
}

pub(super) fn prewarm(rt: &Runtime) -> Result<(), RenderError> {
    for entry in ["begin", "sweep", "finish"] {
        kernel(rt, entry)?;
    }
    Ok(())
}

/// What the passes work in, kept while the paths move.
#[derive(Debug)]
pub(super) struct Work {
    gpu: Weak<GpuContext>,
    /// The ways, those of the way down, and where they lead: four bytes a pixel each.
    buffers: [wgpu::Buffer; 4],
}

impl Work {
    fn of(gpu: &Arc<GpuContext>, kept: &mut Option<Self>, bytes: u64) -> [wgpu::Buffer; 4] {
        let gpu_of = Arc::downgrade(gpu);
        let fits = |w: &Self| w.gpu.ptr_eq(&gpu_of) && w.buffers[0].size() >= bytes;
        if !kept.as_ref().is_some_and(fits) {
            // (The old ones first.)
            *kept = None;
            let buffers = std::array::from_fn(|_| {
                gpu.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some(LABEL),
                    size: bytes,
                    usage: wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::COPY_SRC
                        | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            });
            *kept = Some(Self {
                gpu: gpu_of,
                buffers,
            });
        }
        kept.as_ref().expect("just made").buffers.clone()
    }
}

/// The texture of `field`'s places, as [`Field::places`] has them; `None` for a field too large
/// for that. The commands go to the GPU at once: what a frame draws after them can read it.
pub(super) fn places(
    gpu: &Arc<GpuContext>,
    field: &Field,
    work: &mut Option<Work>,
) -> Result<Option<wgpu::Texture>, RenderError> {
    let rt = &gpu::runtime(gpu);
    let Area { min, size } = field.area;
    let bytes = (size[0] * size[1] * 4) as u64;
    let limits = rt.device.limits();
    if size.iter().any(|&v| v >= LONGEST)
        || bytes
            > limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size)
    {
        return Ok(None);
    }
    let [begin, sweep, finish] = [
        kernel(rt, "begin")?,
        kernel(rt, "sweep")?,
        kernel(rt, "finish")?,
    ];
    let [w, h] = size.map(|v| v as u32);
    let extent = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let texture = |format, usage| {
        rt.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(LABEL),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    };
    let kinds = texture(wgpu::TextureFormat::R8Uint, wgpu::TextureUsages::COPY_DST);
    rt.queue.write_texture(
        kinds.as_image_copy(),
        &field.kinds,
        wgpu::TexelCopyBufferLayout {
            offset: (min[1] * field.size[0] + min[0]) as u64,
            bytes_per_row: Some(field.size[0] as u32),
            rows_per_image: None,
        },
        extent,
    );
    let kinds = kinds.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let read_back = match cfg!(test) {
        true => wgpu::TextureUsages::COPY_SRC,
        false => wgpu::TextureUsages::empty(),
    };
    let places = texture(FORMAT, wgpu::TextureUsages::STORAGE_BINDING | read_back);
    let places_view = places.create_view(&Default::default());
    let read = |contents: &[u8]| {
        rt.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(LABEL),
                contents,
                usage: wgpu::BufferUsages::STORAGE,
            })
    };
    let [fore, back] = &field.needed;
    let needed: Vec<u8> = (fore.iter().zip(back))
        .flat_map(|(&a, &b)| u32::from(a || b).to_le_bytes())
        .collect();
    let needed = read(&needed);
    let buffers = Work::of(gpu, work, bytes);
    let [ways, down, fore, back] = &buffers;
    let bind = |kernel: &Kernel, sweep: &Sweep, after: bool| {
        let mut words = [0_i32; BYTES / 4];
        let pairs = [
            size.map(|v| v as i32),
            min.map(|v| v as i32),
            field.size.map(|v| v as i32),
            sweep.look,
            sweep.corner,
            [sweep.step as i32, i32::from(after)],
            [size[0].div_ceil(SQUARE) as i32, 0],
        ];
        for (to, from) in words.iter_mut().zip(pairs.iter().flatten()) {
            *to = *from;
        }
        let bytes: Vec<u8> = words.iter().flat_map(|v| v.to_le_bytes()).collect();
        rt.bind_group(
            kernel,
            &[
                Resource::Buffer(&read(&bytes)),
                Resource::View(&kinds),
                Resource::Buffer(&needed),
                Resource::Buffer(ways),
                Resource::Buffer(down),
                Resource::Buffer(fore),
                Resource::Buffer(back),
                Resource::View(&places_view),
            ],
        )
    };
    // Lines go along a row, down a column, or across: as many as there are pixels to begin at.
    let lines = |s: &Sweep| match s.look {
        [_, 0] => [h, 1],
        [0, _] => [w, 1],
        _ => [w + h - 1, 1],
    };
    let swept = |after: bool, sweeps: &[Sweep; 4]| {
        sweeps
            .each_ref()
            .map(|s| (&*sweep, bind(&sweep, s, after), lines(s)))
    };
    let still = asks(NONE, NONE, 0);
    let first = [(&*begin, bind(&begin, &still, false), [w, h])];
    let last = [(&*finish, bind(&finish, &still, false), [w, h])];
    let mut encoder = rt.device.create_command_encoder(&Default::default());
    record(
        &mut encoder,
        first.into_iter().chain(swept(false, &DOWN)).collect(),
    );
    encoder.copy_buffer_to_buffer(ways, 0, down, 0, bytes);
    record(
        &mut encoder,
        swept(true, &UP).into_iter().chain(last).collect(),
    );
    rt.queue.submit([encoder.finish()]);
    Ok(Some(places))
}

fn record(encoder: &mut wgpu::CommandEncoder, passes: Vec<(&Kernel, wgpu::BindGroup, [u32; 2])>) {
    let mut pass = encoder.begin_compute_pass(&Default::default());
    for (kernel, group, size) in &passes {
        gpu::dispatch(&mut pass, kernel, group, &[], *size);
    }
}

#[cfg(test)]
mod tests {
    use bae_model::BezierPath;
    use glam::DVec2;

    use super::super::field::{BLUR, OPEN, Outline};
    use super::*;

    /// A path with rounded corners at `points`.
    fn path(points: &[[f64; 2]], round: f64) -> Outline {
        let n = points.len();
        let along = |i: usize| {
            let (a, b) = (points[(i + n - 1) % n], points[(i + 1) % n]);
            [0, 1].map(|k| (b[k] - a[k]) * round)
        };
        let shape = BezierPath {
            vertices: points.to_vec(),
            in_tangents: (0..n).map(|i| along(i).map(|v| -v)).collect(),
            out_tangents: (0..n).map(along).collect(),
            closed: true,
            feather: Vec::new(),
        };
        Outline::new(&shape, (1.0, DVec2::ZERO)).unwrap()
    }

    fn oval(x: f64, y: f64, w: f64, h: f64) -> Outline {
        path(&[[x, y - h], [x + w, y], [x, y + h], [x - w, y]], 0.276)
    }

    /// Of numbers that only look like chance.
    struct Chance(u64);
    impl Chance {
        fn within(&mut self, lo: f64, hi: f64) -> f64 {
            self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(11);
            lo + (hi - lo) * ((self.0 >> 40) as f64 / (1_u64 << 24) as f64)
        }
        fn path(&mut self, [w, h]: [f64; 2]) -> Outline {
            let (x, y) = (
                self.within(-0.1 * w, 1.1 * w),
                self.within(-0.1 * h, 1.1 * h),
            );
            let long = w.max(h);
            let points: Vec<_> = (0..self.within(3.0, 9.0) as usize)
                .map(|_| {
                    let to = |c: &mut Self, v: f64| v + c.within(-0.45 * long, 0.45 * long);
                    [to(self, x), to(self, y)]
                })
                .collect();
            let round = self.within(0.0, 0.3);
            path(&points, round)
        }
    }

    fn on_the_gpu(gpu: &Arc<GpuContext>, field: &Field, work: &mut Option<Work>) -> Vec<[u16; 4]> {
        let texture = places(gpu, field, work).unwrap().expect("small enough");
        let image = bae_gpu::transfer::read_texture(gpu, &texture).unwrap();
        let [w, h] = field.area.size;
        let rows = image.data.chunks_exact(image.data.len() / h);
        rows.flat_map(|row| {
            let pixels = row[..w * 8].as_chunks::<8>().0.iter();
            pixels.map(|p| [0, 2, 4, 6].map(|i| u16::from_le_bytes([p[i], p[i + 1]])))
        })
        .collect()
    }

    /// Of every pixel that is read, the place is the one the sweeps over the rows find.
    #[test]
    fn lines_side_by_side_find_what_the_sweeps_find() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut chance = Chance(7);
        let mut cases = vec![
            (
                [420, 300],
                vec![oval(200., 150., 90., 90.)],
                vec![oval(200., 150., 99., 99.)],
                None,
            ),
            // Ways across the other side, along the layer's edges and in its corners.
            (
                [420, 300],
                vec![oval(60., 60., 20., 20.)],
                vec![oval(60., 60., 40., 40.), oval(330., 200., 60., 60.)],
                None,
            ),
            (
                [420, 300],
                vec![oval(4., 150., 80., 80.)],
                vec![oval(0., 150., 120., 170.)],
                None,
            ),
            ([97, 61], vec![oval(48., 30., 30., 20.)], vec![], Some(9.0)),
        ];
        for _ in 0..60 {
            let size = [0, 1].map(|_| chance.within(5.0, 300.0) as usize);
            let of = size.map(|v| v as f64);
            let mut some = |least: f64| {
                let n = chance.within(least, 3.0) as usize;
                (0..n).map(|_| chance.path(of)).collect::<Vec<_>>()
            };
            let (inside, outside) = (some(1.0), some(0.0));
            let radius = outside.is_empty().then(|| chance.within(1.0, 40.0));
            cases.push((size, inside, outside, radius));
        }
        let (mut compared, mut read, mut work) = (0, 0, None);
        for (n, (size, inside, outside, radius)) in cases.iter().enumerate() {
            let Some(field) = Field::new(*size, inside, outside, *radius) else {
                continue;
            };
            compared += 1;
            let there = field.places();
            let there = there.as_chunks::<8>().0.iter();
            let there = there.map(|p| [0, 2, 4, 6].map(|i| u16::from_le_bytes([p[i], p[i + 1]])));
            let here = on_the_gpu(&gpu, &field, &mut work);
            let (area, near) = (field.area, BLUR);
            let open = |x: i32, y: i32| {
                let there = (0..size[0] as i32).contains(&x) && (0..size[1] as i32).contains(&y);
                there && field.kinds[y as usize * size[0] + x as usize] == OPEN
            };
            for (i, (here, there)) in here.iter().zip(there).enumerate() {
                let x = (area.min[0] + i % area.size[0]) as i32;
                let y = (area.min[1] + i / area.size[0]) as i32;
                // (What a pixel is counts everywhere.)
                let marks = |p: &[u16; 4]| [p[0] >> 15, p[2] >> 15];
                assert_eq!(marks(here), marks(&there), "case {n}: {x}, {y}");
                let is_read =
                    (-near..=near).any(|dy| (-near..=near).any(|dx| open(x + dx, y + dy)));
                if is_read {
                    read += 1;
                    assert_eq!(*here, there, "case {n}, {size:?}: {x}, {y} of {area:?}");
                }
            }
        }
        assert!(
            compared > 30 && read > 200_000,
            "{compared} cases, {read} pixels"
        );
    }

    /// How long both take for paths that move, on a layer of 4K with a narrow edge and with a
    /// wide one. (`--ignored --nocapture`, with `--release`.)
    #[test]
    #[ignore = "timing"]
    fn what_a_moving_path_takes() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let size = [3840, 2160];
        let mut work = None;
        for wide in [60.0, 600.0] {
            let paths = |n: usize| {
                let x = 1900.0 + 3.0 * n as f64;
                let inside = vec![oval(x, 1080., 700., 450.)];
                let outside = vec![oval(x, 1080., 700. + wide, 450. + wide)];
                (inside, outside)
            };
            let mut took = [const { Vec::new() }; 3];
            for n in 0..12 {
                let (inside, outside) = paths(n);
                let start = std::time::Instant::now();
                let field = Field::new(size, &inside, &outside, None).unwrap();
                took[0].push(start.elapsed().as_secs_f64() * 1e3);
                let start = std::time::Instant::now();
                std::hint::black_box(field.places());
                took[1].push(start.elapsed().as_secs_f64() * 1e3);
                let start = std::time::Instant::now();
                places(&gpu, &field, &mut work).unwrap();
                let _ = gpu.device().poll(wgpu::PollType::wait_indefinitely());
                took[2].push(start.elapsed().as_secs_f64() * 1e3);
            }
            let [field, sweeps, lines] = took.map(|mut t| {
                t.sort_unstable_by(f64::total_cmp);
                t[t.len() / 2]
            });
            println!(
                "edge {wide} wide: the field {field:.1} ms, then the sweeps {sweeps:.1} ms or \
                 the lines {lines:.1} ms"
            );
        }
    }
}
