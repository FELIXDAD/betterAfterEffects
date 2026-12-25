//! PS Arbitrary Map: every level of a channel becomes another by a table of 256, as
//! Photoshop's map files (`.amp`) have them, turned by the Phase.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

use super::curve_settings::CurveSettings;
use crate::effects::image_grid;
use crate::gpu::{self, Resource, UniformWriter};
use crate::params::Params;
use crate::{Builtin, EffectTarget, TargetEffect, catalog::DefBuilder, drawn, rust_builtin};

const LABEL: &str = "bae.effects.arbitrary-map";
const SOURCE: bae_gpu::Wgsl = crate::wgsl!("arbitrary_map.wgsl");
const LEVELS: usize = 256;
/// Of red, green, blue and alpha.
const MAPS: usize = 4 * LEVELS;
const HEAD: usize = 64;
/// The maps, as Curves keeps them ([`CurveSettings`]). After Effects has no parameter for
/// them: they are the effect's own data.
pub const MAP_PARAM: u32 = 3;

pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel(rt, format).map(|_| ())
}

fn kernel(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<Arc<gpu::Kernel>, RenderError> {
    image_grid::kernel_with_inputs(rt, format, LABEL, SOURCE, (HEAD + MAPS) as u32, 1)
}

pub(crate) fn builtin() -> Builtin {
    let mut b = DefBuilder::new(
        "ADBE PS Arbitrary Map",
        "PS Arbitrary Map",
        "Color Correction",
    );
    b.push(
        1,
        "Phase",
        "相位",
        ParamKind::Angle,
        Some(Value::Float(0.0)),
    );
    let mut b = b.checkbox(
        2,
        "Apply Phase Map To Alpha",
        "应用相位映射到 Alpha 通道",
        false,
    );
    b.push(MAP_PARAM, "Map", "映射", ParamKind::ArbitraryData, None);
    let (mut def, names) = b.static_param().build();
    def.params.last_mut().unwrap().match_name = None;
    rust_builtin(
        (Arc::new(ArbitraryMap { def }), names),
        "ps-arbitrary-map",
        "PS 任意映射",
        &["amp", "lookup", "映射", "查找表"],
    )
}

/// What each level of red, green, blue and alpha becomes, as After Effects 26.2.1 has it
/// (measured with every level at 29 settings): the channel's own map comes first, then the
/// one of all three colours. The phase is added to the level before, and its fraction cut off
/// towards zero, so that a phase below zero makes one of two levels.
fn tables(maps: &CurveSettings, phase: f64, with_alpha: bool) -> Vec<u8> {
    let maps = maps.to_amp();
    let map = |number: usize| &maps[number * LEVELS..][..LEVELS];
    let turned = |level: usize| {
        let at = (level as f64 + phase * LEVELS as f64 / 360.0) as i64;
        at.rem_euclid(LEVELS as i64) as usize
    };
    let colours = (1..4).flat_map(|channel| {
        (0..LEVELS).map(move |level| map(0)[usize::from(map(channel)[turned(level)])])
    });
    let alpha = (0..LEVELS).map(|level| map(4)[if with_alpha { turned(level) } else { level }]);
    colours.chain(alpha).collect()
}

/// Whether the colours, and whether the alpha, stay as they are.
pub(crate) fn keeps(v: &Params<'_>) -> (bool, bool) {
    let tables = tables(
        &CurveSettings::from_value(v.value(MAP_PARAM)),
        v.f(1),
        v.b(2),
    );
    let same = |tables: &[u8]| {
        let (tables, _) = tables.as_chunks::<LEVELS>();
        tables.iter().all(|t| t.iter().copied().eq(0..=u8::MAX))
    };
    let (colours, alpha) = tables.split_at(3 * LEVELS);
    (same(colours), same(alpha))
}

struct ArbitraryMap {
    def: EffectDef,
}

impl Effect for ArbitraryMap {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}

impl TargetEffect for ArbitraryMap {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let v = Params::new(&self.def, p);
        let maps = CurveSettings::from_value(v.value(MAP_PARAM));
        let rt = gpu::runtime(target.gpu());
        let kernel = kernel(&rt, target.format())?;
        let grid = image_grid::grid_scale(p, input);
        let out = drawn::output(target, &kernel, image_grid::pixel_rect(roi, grid), grid)?;
        let mut u = UniformWriter::with_size(HEAD + MAPS);
        image_grid::image_coords(&mut u, 0, input, grid);
        u.i32s(32, &image_grid::rect4(roi))
            .u32(48, p.store() as u32);
        u.bytes[HEAD..].copy_from_slice(&tables(&maps, v.f(1), v.b(2)));
        let offset = gpu::push_uniform(&rt, &u);
        let resources = [
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(&out.view),
        ];
        drawn::run(target, &kernel, &resources, offset, &out, roi.size());
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Levels as After Effects 26.2.1 draws them.
    #[test]
    fn levels_turn_and_change_as_in_ae() {
        let plain = CurveSettings::from_value(None);
        let red = |phase: f64| tables(&plain, phase, false)[..LEVELS].to_vec();
        for (phase, first) in [
            (0., 0),
            (1., 0),
            (5.5, 3),
            (10., 7),
            (359., 255),
            (400., 28),
        ] {
            assert_eq!(red(phase)[0], first, "{phase}");
        }
        let below = red(-30.0);
        assert_eq!(
            [below[0], below[16], below[21], below[22], below[32]],
            [235, 251, 0, 0, 10]
        );

        let mut amp: Vec<u8> = (0..5).flat_map(|_| 0..=255).collect();
        for level in 0..LEVELS {
            amp[level] = 255 - level as u8;
            amp[LEVELS + level] = (level * level / 255) as u8;
            amp[4 * LEVELS + level] = (level + 60).min(255) as u8;
        }
        let maps = CurveSettings::from_amp(&amp).unwrap();
        let drawn = tables(&maps, 45.0, false);
        // Red: its own map, then the common one. Green: the common one. Alpha: not turned.
        assert_eq!(drawn[100], 255 - (132_u32 * 132 / 255) as u8);
        assert_eq!(drawn[LEVELS + 100], 255 - 132);
        assert_eq!(drawn[3 * LEVELS + 100], 160);
        assert_eq!(tables(&maps, 45.0, true)[3 * LEVELS + 100], 192);
    }
}
