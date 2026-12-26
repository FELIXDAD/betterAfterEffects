//! Transitions between two clips, as Premiere has them: effects with two pictures
//! ([`bae_render::effect::TransitionAt`]). They are called what Premiere calls them inside,
//! without the `AE.` in front, as its effects are, and are a list of their own: an effect of
//! AE's can have the same name, and nothing that shows or tries the effects is to find them.

use std::sync::{Arc, OnceLock};

use bae_gpu::{GpuContext, wgpu};
use bae_model::EffectDef;
use bae_render::effect::{TransitionAt, TransitionSides};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderError};

use crate::catalog::{DefBuilder, EffectInfo};
use crate::effects::image_grid;
use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::target::{EffectTarget, TargetEffect, in_texel_space, on_texels};
use crate::{Builtin, rust_builtin};

const WGSL: bae_gpu::Wgsl = crate::wgsl!("transitions.wgsl");
const LABEL: &str = "bae.effects.transitions";
const UNIFORM: u32 = 96;

/// A transition as lists and commands know it: what it is called, its category, its parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct TransitionInfo {
    /// What it is called, and its category, as Premiere shows it.
    pub info: EffectInfo,
    /// Its parameters, with Premiere's ids.
    pub def: EffectDef,
}

/// Every transition.
pub fn all() -> &'static [Builtin] {
    static ALL: OnceLock<Vec<Builtin>> = OnceLock::new();
    ALL.get_or_init(|| {
        // (Both are called the same in Premiere 26.)
        vec![
            cross_dissolve("ADBE Cross Dissolve New", "cross-dissolve-legacy"),
            cross_dissolve("ADBE Cross Dissolve", "cross-dissolve-native"),
        ]
    })
}

/// The transition `match_name`.
pub fn get(match_name: &str) -> Option<&'static Builtin> {
    all().iter().find(|t| t.info.match_name == match_name)
}

/// Compiles all of them ahead of the first.
pub fn prewarm(gpu: &Arc<GpuContext>, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    let rt = gpu::runtime(gpu);
    WAYS.iter()
        .try_for_each(|way| kernel(&rt, *way, format).map(drop))
}

/// Premiere's Cross Dissolve (Legacy), the default one of its older versions. Its first frame,
/// middle and last are this to 0.6 of 255 (Premiere 26.2).
fn cross_dissolve(match_name: &str, id: &str) -> Builtin {
    let def = DefBuilder::new(match_name, "Cross Dissolve (Legacy)", "Dissolve");
    let (def, names) = def.build();
    let way = Way::Dissolve;
    rust_builtin(
        (Arc::new(Transition { def, way }), names),
        &format!("transition/{id}"),
        "交叉溶解（旧版）",
        &["溶解", "淡入淡出", "crossfade"],
    )
}

/// How a transition gets from one picture to the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Evenly.
    Dissolve,
}

const WAYS: [Way; 1] = [Way::Dissolve];

impl Way {
    /// Its entry in the shader.
    fn entry(self) -> &'static str {
        match self {
            Way::Dissolve => "dissolve",
        }
    }
}

struct Transition {
    def: EffectDef,
    way: Way,
}

fn kernel(rt: &Runtime, way: Way, format: wgpu::TextureFormat) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from(LABEL),
        entry: Arc::from(way.entry()),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: LABEL,
            wgsl: [crate::common::STORED, WGSL]
                .concat()
                .replace("WORKING_FORMAT", crate::blur::format_name(format)?),
            entry: way.entry(),
            bindings: vec![
                (0, Binding::Uniform(UNIFORM)),
                (1, Binding::Texture),
                (2, Binding::Texture),
                (3, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

impl Transition {
    /// `goes` and `comes` in texels.
    fn draw(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        [goes, comes]: [&GpuImage; 2],
        progress: f64,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let rt = gpu::runtime(target.gpu());
        let kernel = kernel(&rt, self.way, target.format())?;
        let out = target.allocate(roi, 1.0)?;
        let rect = |r: IRect| [r.x0, r.y0, r.width() as i32, r.height() as i32];
        let mode = |image: &GpuImage| match image.alpha {
            ImageAlpha::Premultiplied => 0,
            ImageAlpha::Straight => 1,
            ImageAlpha::Opaque => 2,
        };
        let mut w = UniformWriter::with_size(UNIFORM as usize);
        w.i32s(0, &rect(roi))
            .i32s(16, &rect(goes.rect))
            .i32s(32, &rect(comes.rect))
            .u32(48, goes.origin[0])
            .u32(52, goes.origin[1])
            .u32(56, comes.origin[0])
            .u32(60, comes.origin[1])
            .u32(64, mode(goes))
            .u32(68, mode(comes))
            .u32(72, params.store() as u32)
            .f32(80, progress as f32);
        let offset = gpu::push_uniform(&rt, &w);
        let resources = [
            Resource::Uniform,
            Resource::View(&goes.view),
            Resource::View(&comes.view),
            Resource::View(&out.view),
        ];
        let group = rt.bind_group(&kernel, &resources);
        gpu::dispatch(
            target.compute_pass(),
            &kernel,
            &group,
            &[offset],
            roi.size(),
        );
        Ok(out)
    }
}

impl TargetEffect for Transition {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        // (By itself, on a layer: it has not begun.)
        let at = params.transition.unwrap_or(TransitionAt {
            progress: 0.0,
            step: 0.0,
            sides: TransitionSides::Goes,
        });
        if roi.is_empty() || at.progress <= 0.0 {
            return Ok(input.clone());
        }
        let comes = target.transition_other().cloned();
        in_texel_space(target, params, input, roi, |target, goes, roi| {
            let comes = match comes {
                Some(image) => on_texels(target, params, &image)?,
                // Nothing comes: a picture that covers nothing.
                None => {
                    let mut nothing = goes.clone();
                    nothing.rect = IRect::EMPTY;
                    nothing
                }
            };
            self.draw(target, params, [goes, &comes], at.progress, roi)
        })
    }
}

impl Effect for Transition {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn is_transition(&self) -> bool {
        true
    }

    /// The frame, however much of it the picture that goes has.
    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        match params.layer_bounds.is_empty() {
            true => input,
            false => image_grid::layer_rect(params).union(&input),
        }
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, params, input, roi)
    }
}
