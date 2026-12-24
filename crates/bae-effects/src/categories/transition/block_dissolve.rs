//! AE's Block Dissolve (`ADBE Block Dissolve`, Transition). Its blocks go in
//! the order of a shift register with feedback that steps through all of them
//! once (AE 26.2.1, every block of eleven grids), so the order depends on how
//! many blocks there are and on nothing else.

use std::sync::{Arc, Mutex, Weak};

use bae_gpu::wgpu;
use bae_gpu::wgpu::util::DeviceExt as _;
use bae_model::EffectDef;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

use crate::blur::{self, Edge};
use crate::catalog::DefBuilder;
use crate::common::STORED;
use crate::effects::image_grid;
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect};
use crate::{Builtin, rust_builtin};

const LABEL: &str = "bae.effects.block_dissolve";
const UNIFORM_SIZE: usize = 96;
/// Larger grids repeat the order of this many rows and columns: a list of all
/// of theirs takes long to make, and more than a GPU binds.
const MOST: u32 = 4094;

pub(super) fn builtin() -> Builtin {
    let block = [1.0, 127.0];
    let (def, names) = DefBuilder::new("ADBE Block Dissolve", "Block Dissolve", "Transition")
        .slider(
            1,
            "Transition Completion",
            "过渡完成",
            0.0,
            [0.0, 100.0],
            [0.0, 100.0],
            0,
            "percent",
        )
        .slider(
            2,
            "Block Width",
            "块宽度",
            1.0,
            [1.0, 32000.0],
            block,
            1,
            "none",
        )
        .slider(
            3,
            "Block Height",
            "块高度",
            1.0,
            [1.0, 32000.0],
            block,
            1,
            "none",
        )
        .slider(
            4,
            "Feather",
            "羽化",
            0.0,
            [0.0, 32000.0],
            [0.0, 100.0],
            1,
            "none",
        )
        .checkbox(5, "Soft Edges (Best Quality)", "柔化边缘（最佳品质）", true)
        .build();
    rust_builtin(
        (Arc::new(BlockDissolve { def }), names),
        "block-dissolve",
        "块溶解",
        &["block", "dissolve", "块溶解"],
    )
}

struct BlockDissolve {
    def: EffectDef,
}

/// The feedback of a shift register of n bits that goes through every number
/// but 0 ("A Digital Dissolve Effect", Graphics Gems).
const FEEDBACK: [u32; 33] = [
    0,
    0,
    0x3,
    0x6,
    0xc,
    0x14,
    0x30,
    0x60,
    0xb8,
    0x110,
    0x240,
    0x500,
    0xca0,
    0x1b00,
    0x3500,
    0x6000,
    0xb400,
    0x12000,
    0x20400,
    0x72000,
    0x90000,
    0x14_0000,
    0x30_0000,
    0x40_0000,
    0xd8_0000,
    0x120_0000,
    0x388_0000,
    0x720_0000,
    0x900_0000,
    0x1400_0000,
    0x3280_0000,
    0x4800_0000,
    0xa300_0000,
];

/// When each of `columns` × `rows` blocks goes, 0 the first: a number of the
/// register is a row (its upper bits) and a column. The first is the block the
/// register does not come to, at the top left outside the layer.
fn ranks(columns: u32, rows: u32) -> Vec<u32> {
    let bits = |n: u32| 32 - n.leading_zeros();
    let low = bits(columns);
    let feedback = FEEDBACK[(low + bits(rows)) as usize];
    let mut out = vec![0; (columns * rows) as usize];
    let (mut at, mut rank) = (1u32, 1);
    loop {
        let (row, column) = (at >> low, at & ((1 << low) - 1));
        if row < rows && column < columns {
            out[(row * columns + column) as usize] = rank;
            rank += 1;
        }
        at = (at >> 1) ^ if at & 1 == 1 { feedback } else { 0 };
        if at == 1 {
            break;
        }
    }
    out
}

/// The order of a grid on the GPU, with the grid it is for.
type Kept = (Weak<gpu::Runtime>, [u32; 2], wgpu::Buffer);

/// The ranks of the last grids drawn: an animated completion asks for the same
/// ones every frame.
fn kept_ranks(rt: &Arc<gpu::Runtime>, grid: [u32; 2]) -> wgpu::Buffer {
    static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
    let mut kept = KEPT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    kept.retain(|(of, ..)| of.strong_count() > 0);
    let same = |(of, g, _): &Kept| *g == grid && std::ptr::eq(of.as_ptr(), Arc::as_ptr(rt));
    if let Some(i) = kept.iter().position(same) {
        let found = kept.remove(i);
        let buffer = found.2.clone();
        kept.push(found);
        return buffer;
    }
    let bytes: Vec<u8> = ranks(grid[0], grid[1])
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let buffer = rt
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(LABEL),
            contents: &bytes,
            usage: wgpu::BufferUsages::STORAGE,
        });
    if kept.len() >= 4 {
        kept.remove(0);
    }
    kept.push((Arc::downgrade(rt), grid, buffer.clone()));
    buffer
}

impl BlockDissolve {
    /// The blur of the mask, `mask` of it there, for Feather: that of Roughen
    /// Edges' Border (AE 26.2.1, Feather 1 to 40). AE repeats the pixels at
    /// the layer's edges.
    fn feather(p: Params<'_>, mask: IRect, roi: IRect) -> Option<blur::Plan> {
        let feather = p.f(4);
        (feather > 0.0).then(|| {
            let (passes, r) = blur::boxes(blur::border_sigma(feather) * p.p.scale);
            blur::plan_box(mask, [r; 2], passes, Edge::Repeat, roi)
        })
    }
}

/// The layer in render pixels; standalone, what there is of it.
fn layer(params: &EffectParams<'_>, input: IRect) -> IRect {
    if params.layer_bounds.is_empty() {
        input
    } else {
        image_grid::layer_rect(params)
    }
}

impl Effect for BlockDissolve {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, params, input, output_roi)
    }
}

impl TargetEffect for BlockDissolve {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        crate::target::in_texel_space(target, params, input, roi, |target, input, roi| {
            self.encode_texels(target, params, input, roi)
        })
    }
}

impl BlockDissolve {
    fn encode_texels(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let p = Params::new(&self.def, params);
        let completion = (p.f(1) / 100.0).clamp(0.0, 1.0);
        if completion == 0.0 {
            return Ok(input.clone());
        }
        let input = &crate::common::premultiplied(target, input)?;
        let layer = layer(params, input.rect);
        let size = [layer.width(), layer.height()].map(|v| f64::from(v) / params.scale);
        let block = [p.f(2).max(1.0), p.f(3).max(1.0)];
        let grid = [0, 1].map(|a| ((size[a] / block[a] + 1e-6).floor() as u32 + 2).min(MOST));
        let pixel = block.map(|b| (65536.0 / (b * params.scale).max(1.0)).round() as i32);
        let gone = f64::from(grid[0]) * f64::from(grid[1]) * completion + 1e-6;
        let rt = gpu::runtime(target.gpu());
        let ranks = kept_ranks(&rt, grid);
        let draw = |target: &mut dyn EffectTarget,
                    entry: &'static str,
                    mask: &GpuImage,
                    rect: IRect|
         -> Result<GpuImage, RenderError> {
            let out = target.allocate(rect, input.pixel_scale)?;
            let mut u = UniformWriter::with_size(UNIFORM_SIZE);
            u.i32s(0, &image_grid::rect4(input.rect))
                .i32s(16, &image_grid::rect4(mask.rect))
                .i32s(32, &image_grid::rect4(rect))
                .i32s(48, &[layer.x0, layer.y0, pixel[0], pixel[1]])
                .i32s(64, &grid.map(|g| g as i32))
                .u32(72, gone as u32 + 1)
                .u32(76, u32::from(p.b(5)))
                .u32(80, params.store() as u32);
            let kernel = kernel(&rt, target.format(), entry)?;
            let offset = gpu::push_uniform(&rt, &u);
            let group = rt.bind_group(
                &kernel,
                &[
                    Resource::Uniform,
                    Resource::View(&input.view),
                    Resource::View(&mask.view),
                    Resource::View(&out.view),
                    Resource::Buffer(&ranks),
                ],
            );
            gpu::dispatch(
                target.compute_pass(),
                &kernel,
                &group,
                &[offset],
                rect.size(),
            );
            Ok(out)
        };
        let inside = roi.intersect(&layer);
        let Some(plan) = Self::feather(p, layer, inside).filter(|_| !inside.is_empty()) else {
            return draw(target, "hard", input, roi);
        };
        let read = plan.read.intersect(&layer);
        let mask = draw(target, "cover", input, read)?;
        match Self::feather(p, read, inside) {
            Some(plan) => {
                let soft = plan.encode(target, &mask)?;
                draw(target, "feathered", &soft, roi)
            }
            None => Ok(mask),
        }
    }
}

fn kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: LABEL.into(),
        entry: entry.into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: LABEL,
            wgsl: [STORED, bae_gpu::wgsl!("block_dissolve.wgsl")]
                .concat()
                .replace("WORKING_FORMAT", blur::format_name(format)?),
            entry,
            bindings: vec![
                (0, Binding::Uniform(UNIFORM_SIZE as u32)),
                (1, Binding::Texture),
                (2, Binding::Texture),
                (3, Binding::Storage(format)),
                (4, Binding::ReadBuffer),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for entry in ["cover", "hard", "feathered"] {
        kernel(rt, format, entry)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The order AE 26.2.1 takes the blocks of a 16 × 16 grid away in, read
    /// from 1,000 completions.
    #[test]
    fn blocks_go_in_the_order_of_ae() {
        let ranks = ranks(18, 18);
        let mut order: Vec<usize> = (0..324).collect();
        order.sort_by_key(|&i| ranks[i]);
        // (row, column) in the layer: the grid has one more around it.
        let inner: Vec<(usize, usize)> = order
            .into_iter()
            .map(|i| (i / 18, i % 18))
            .filter(|(y, x)| (1..17).contains(y) && (1..17).contains(x))
            .map(|(y, x)| (y - 1, x - 1))
            .collect();
        assert_eq!(
            inner[..12],
            [
                (3, 15),
                (1, 7),
                (0, 3),
                (8, 1),
                (15, 7),
                (7, 3),
                (3, 1),
                (1, 0),
                (8, 15),
                (1, 11),
                (0, 5),
                (3, 10),
            ]
        );
        // Each goes once, whatever the grid.
        for (columns, rows) in [(3, 3), (34, 34), (53, 38), (258, 130)] {
            let mut all = super::ranks(columns, rows);
            all.sort_unstable();
            assert!(all.into_iter().eq(0..columns * rows), "{columns} x {rows}");
        }
    }
}
