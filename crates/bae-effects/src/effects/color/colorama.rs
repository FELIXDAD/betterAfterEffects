use crate::effects::image_grid;
use crate::{
    Builtin, EffectTarget, TargetEffect, gpu::UniformWriter, params::Params, rust_builtin,
};
use bae_model::{EffectDef, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::LayerDependency,
};
use std::sync::Arc;

pub(super) const BYTES: usize = 192 + 64 * 32;
struct Colorama(EffectDef);

/// The stops AE's Output Cycle data has room for: a phase (65536 a turn) and
/// the colour's four bytes (ARGB) each, all big-endian, then how many there are
/// and which one is selected (AE 26.2.1, its presets).
const STOPS: usize = 64;

/// Colorama's Output Cycle: `[phase, r, g, b, a]` stops (phase a fraction of
/// a turn, clockwise from the top of AE's wheel), the custom ones in
/// `custom` (param 12, AE's data) when the preset (param 10) is [none],
/// otherwise the preset's.
pub fn output_cycle(preset: i64, custom: Option<&Value>) -> Vec<[f32; 5]> {
    if let Some(Value::Bytes(bytes)) = custom
        && preset == 1
        && let Some(stops) = custom_stops(bytes)
    {
        return stops;
    }
    super::colorama_palettes::palette(preset)
        .iter()
        .map(|&(phase, rgba)| {
            let [r, g, b, a] = rgba.to_be_bytes().map(|v| f32::from(v) / 255.);
            [f32::from(phase) / 65536., r, g, b, a]
        })
        .collect()
}

fn custom_stops(bytes: &[u8]) -> Option<Vec<[f32; 5]>> {
    // JSON: as BAE 0.2.0 kept them.
    if bytes.first() == Some(&b'[') {
        let stops: Vec<[f32; 5]> = serde_json::from_slice(bytes).ok()?;
        return (!stops.is_empty()).then_some(stops);
    }
    let word = |at: usize| Some(u32::from_be_bytes(*bytes.get(at..at + 4)?.as_array()?));
    let count = usize::try_from(word(8 * STOPS)?).ok()?;
    if !(1..=STOPS).contains(&count) {
        return None;
    }
    (0..count)
        .map(|i| {
            let [a, r, g, b] = word(8 * i + 4)?.to_be_bytes().map(|v| f32::from(v) / 255.);
            Some([(f64::from(word(8 * i)?) / 65536.) as f32, r, g, b, a])
        })
        .collect()
}

/// The Output Cycle parameter's value for `stops`: AE's data.
pub fn output_cycle_value(stops: &[[f32; 5]]) -> Value {
    let stops = &stops[..stops.len().min(STOPS)];
    let mut data = Vec::with_capacity(8 * STOPS + 8);
    for [phase, r, g, b, a] in stops {
        let phase = (f64::from(*phase) * 65536.).round().clamp(0., 65535.) as u32;
        data.extend(phase.to_be_bytes());
        data.extend([a, r, g, b].map(|v| (v.clamp(0., 1.) * 255.).round() as u8));
    }
    data.resize(8 * STOPS, 0);
    data.extend((stops.len() as u32).to_be_bytes());
    data.extend([0; 4]);
    Value::Bytes(data)
}

pub(crate) fn builtin() -> Builtin {
    let (def, names) = super::colorama_definition::definition();
    rust_builtin(
        (Arc::new(Colorama(def)), names),
        "colorama",
        "色光",
        &["彩色光", "palette", "调板"],
    )
}

impl Effect for Colorama {
    fn def(&self) -> &EffectDef {
        &self.0
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        [4, 28]
            .into_iter()
            .filter_map(|id| match p.value(id) {
                Some(Value::PrimRef(layer)) => {
                    Some(LayerDependency::source(layer.clone(), p.comp_time))
                }
                _ => None,
            })
            .collect()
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

impl TargetEffect for Colorama {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.0, p);
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let source = |id| match p.value(id) {
            Some(Value::PrimRef(layer)) => target.effect_input(layer).cloned(),
            _ => None,
        };
        let phase = source(4);
        let mask = source(28);
        let grid = image_grid::grid_scale(p, input);
        let mut u = UniformWriter::with_size(BYTES);
        image_grid::image_coords(&mut u, 0, input, grid);
        image_grid::image_coords(&mut u, 32, phase.as_ref().unwrap_or(input), grid);
        image_grid::image_coords(&mut u, 64, mask.as_ref().unwrap_or(input), grid);
        u.i32s(96, &[roi.x0, roi.y0])
            .u32(104, roi.width())
            .u32(108, roi.height());
        for (i, id) in [2, 6, 40, 16].into_iter().enumerate() {
            u.u32(112 + 4 * i, v.popup(id) as u32);
        }
        u.f32(128, (v.f(8) / 360.) as f32)
            .f32(132, v.f(38) as f32)
            .f32(136, v.f(22) as f32)
            .f32(140, v.f(24) as f32);
        if let Some(Value::Color(color)) = v.value(20) {
            u.f32s(144, &color.map(|x| x as f32));
        }
        let flags = u32::from(v.b(14))
            | u32::from(v.b(18)) << 1
            | u32::from(v.b(34)) << 2
            | u32::from(v.b(32)) << 3
            | u32::from(!p.float && !p.sixteen_bpc) << 4
            | (p.store() as u32) << 5;
        u.u32(160, v.popup(26) as u32)
            .u32(164, u32::from(phase.is_some()))
            .u32(
                168,
                if mask.is_some() {
                    v.popup(30) as u32
                } else {
                    1
                },
            )
            .u32(172, flags)
            .f32(176, (v.f(36) / 100.) as f32);
        // Around the wheel: one added to it comes last in the data.
        let mut stops = output_cycle(v.popup(10), v.value(12));
        stops.sort_by(|a, b| a[0].total_cmp(&b[0]));
        if stops.is_empty() || stops.len() > 64 {
            return Err(RenderError::Other(
                "Colorama requires 1–64 palette stops".into(),
            ));
        }
        for (i, stop) in stops.iter().enumerate() {
            u.f32s(192 + 32 * i, &stop[1..]).f32(208 + 32 * i, stop[0]);
        }
        u.u32(180, stops.len() as u32);
        let out = super::output(target, "colorama", image_grid::pixel_rect(roi, grid), grid)?;
        super::dispatch(
            target,
            "colorama",
            &u,
            &[
                input,
                phase.as_ref().unwrap_or(input),
                mask.as_ref().unwrap_or(input),
            ],
            &out,
            roi.size(),
        )?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AE's data for a palette of its own, the first two of the seven stops of
    /// the kind AE's preset Chip Foil has, and BAE's of before.
    #[test]
    fn a_custom_palette_is_read_from_the_data_ae_keeps() {
        let mut data = vec![0u8; 8 * STOPS + 8];
        data[..8].copy_from_slice(&[0, 0, 0x40, 0, 0xff, 0x33, 0, 0x66]);
        data[8..16].copy_from_slice(&[0, 0, 0x80, 0, 0x80, 0xff, 0xff, 0]);
        data[8 * STOPS + 3] = 2;
        let value = Value::Bytes(data.clone());
        let stops = output_cycle(1, Some(&value));
        let half = 128. / 255.;
        assert_eq!(stops, [[0.25, 0.2, 0., 0.4, 1.], [0.5, 1., 1., 0., half]]);
        assert_eq!(output_cycle_value(&stops), value);
        // Another preset has its own; no or broken data, the first one's.
        let hue = output_cycle(1, None);
        assert_ne!(output_cycle(3, Some(&value)), stops);
        for broken in [vec![], vec![0; 520], data[..100].to_vec()] {
            assert_eq!(output_cycle(1, Some(&Value::Bytes(broken))), hue);
        }
        let before = b"[[0.25,0.2,0.0,0.4,1.0]]".to_vec();
        assert_eq!(output_cycle(1, Some(&Value::Bytes(before))), stops[..1]);
    }
}
