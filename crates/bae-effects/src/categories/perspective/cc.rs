use crate::{
    Builtin, EffectTarget, Registry, TargetEffect,
    catalog::DefBuilder,
    effects::{
        layer_input,
        sampled::{STORE, Shader},
    },
    gpu,
    params::Params,
    rust_builtin,
};
use bae_gpu::wgpu;
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::LayerDependency,
};
use std::sync::Arc;

static SHADER: Shader = Shader {
    label: "bae.effects.perspective.cc",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("cc.wgsl"),
    ],
};

pub(super) fn register(registry: &mut Registry) {
    registry.native(prewarm, [cc_environment()]);
}

fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    SHADER.kernel(rt, format)?;
    Ok(())
}

fn cc_environment() -> Builtin {
    let mut b = DefBuilder::new("CC Environment", "CC Environment", "Perspective");
    b = b.layer(1, "Environment", "Environment").layer_stage(1);
    b = b.popup(
        4,
        "Mapping",
        "Mapping",
        1,
        &["Spherical", "Probe", "Vertical Cross"],
    );
    b = b.slider(
        2,
        "Horizontal Pan",
        "Horizontal Pan",
        0.0,
        [-10000.0, 10000.0],
        [-10000.0, 10000.0],
        2,
        "none",
    );
    b = b.checkbox(3, "Filter Environment", "Filter Environment", false);
    b = b.slider(
        5,
        "Lens Distortion",
        "Lens Distortion",
        0.0,
        [-200.0, 500.0],
        [-200.0, 500.0],
        2,
        "none",
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (Arc::new(Environment(def)), labels),
        "cc-environment",
        "CC Environment",
        &["CC Environment", "透视"],
    )
}

struct Environment(bae_model::EffectDef);

impl Effect for Environment {
    fn def(&self) -> &bae_model::EffectDef {
        &self.0
    }
    /// The comp camera turns the environment (and keys the frame cache).
    fn uses_scene(&self, _: &EffectParams<'_>) -> bool {
        true
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        layer_input::dependency(p, 1, true).into_iter().collect()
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
impl TargetEffect for Environment {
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
        let map =
            layer_input::dependency(p, 1, true).and_then(|d| target.effect_layer(&d).cloned());
        // The comp camera's axes and zoom. Without one AE draws nothing.
        let mut rows = [[0.; 4]; 3];
        if let Some(camera) = p.scene.and_then(|s| s.camera) {
            let axes = [
                camera.world.x_axis,
                camera.world.y_axis,
                camera.world.z_axis,
            ];
            for (row, axis) in rows.iter_mut().zip(axes) {
                let [x, y, z] = axis.truncate().normalize_or_zero().to_array();
                *row = [x as f32, y as f32, z as f32, camera.zoom as f32];
            }
        }
        let v = Params::new(&self.0, p);
        // Filter Environment, which only a spherical one takes.
        let short = match &map {
            Some(map) if v.b(3) && v.popup(4) == 1 && rows[0][3] > 0. => {
                let [w, h] = map.texel_size();
                let all = IRect::from_size(w, h);
                Some(SHADER.dispatch_at(
                    "shorten",
                    target,
                    v,
                    all,
                    input,
                    [Some(map)],
                    [0, 0],
                    |_, _| {},
                )?)
            }
            _ => None,
        };
        SHADER.dispatch_at(
            "main",
            target,
            v,
            roi,
            input,
            [map.as_ref(), short.as_ref()],
            [0, 0],
            |u, header| {
                u.u32(STORE, p.store() as u32);
                for (i, row) in rows.iter().enumerate() {
                    u.f32s(header + (61 + i) * 16, row);
                }
            },
        )
    }
}
