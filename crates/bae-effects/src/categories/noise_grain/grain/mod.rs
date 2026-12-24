pub(crate) mod definitions;
use crate::catalog::DefBuilder;
use crate::effects::{
    image_grid, layer_input,
    sampled::{STORE, Shader},
    temporal,
};
use crate::{Builtin, EffectTarget, TargetEffect, params::Params, rust_builtin};
use bae_model::{EffectDef, Time, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError,
    effect::LayerDependency,
};
use std::sync::Arc;

const ADD: Shader = Shader {
    label: "bae.effects.add-grain",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("hash.wgsl"),
        bae_gpu::wgsl!("field.wgsl"),
        bae_gpu::wgsl!("colour.wgsl"),
        bae_gpu::wgsl!("matte_read.wgsl"),
        bae_gpu::wgsl!("add.wgsl"),
    ],
};
const MATCH: Shader = Shader {
    label: "bae.effects.match-grain",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("hash.wgsl"),
        bae_gpu::wgsl!("field.wgsl"),
        bae_gpu::wgsl!("colour.wgsl"),
        bae_gpu::wgsl!("matte_read.wgsl"),
        bae_gpu::wgsl!("grain.wgsl"),
        bae_gpu::wgsl!("match.wgsl"),
    ],
};
const REMOVE: Shader = Shader {
    label: "bae.effects.remove-grain",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("colour.wgsl"),
        bae_gpu::wgsl!("matte_read.wgsl"),
        bae_gpu::wgsl!("grain.wgsl"),
        bae_gpu::wgsl!("remove.wgsl"),
    ],
};
/// Remove Grain fills a workgroup tile before the non-local means loop.
const REMOVE_ENTRY: &str = "remove_main";
const MATTE: Shader = Shader {
    label: "bae.effects.grain-matte",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("colour.wgsl"),
        bae_gpu::wgsl!("matte.wgsl"),
    ],
};
/// Blurs the matte along one axis.
const BLUR_ENTRY: &str = "blur";
const PROFILE: Shader = Shader {
    label: "bae.effects.grain-patches",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("profile.wgsl"),
    ],
};
const REDUCE: Shader = Shader {
    label: "bae.effects.grain-profile",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("reduce.wgsl"),
    ],
};
pub(crate) fn prewarm(
    rt: &crate::gpu::Runtime,
    format: bae_gpu::wgpu::TextureFormat,
) -> Result<(), RenderError> {
    for shader in [ADD, MATCH, PROFILE, REDUCE, MATTE] {
        shader.kernel(rt, format)?;
    }
    REMOVE.kernel_at(rt, format, REMOVE_ENTRY)?;
    MATTE.kernel_at(rt, format, BLUR_ENTRY)?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Add,
    Match,
    Remove,
}

/// The parameters of Blend with Original by their AE ids.
struct Blend {
    /// Viewing Mode and its Blending Matte.
    view: (u32, i64),
    amount: u32,
    using: u32,
    color: u32,
    tolerance: u32,
    softness: u32,
    invert: u32,
    combine: u32,
    blur: u32,
    layer: u32,
    mode: u32,
    placement: u32,
}

impl Kind {
    fn blend(self) -> &'static Blend {
        match self {
            Kind::Add => &Blend {
                view: (21, 2),
                amount: 53,
                using: 57,
                color: 54,
                tolerance: 55,
                softness: 56,
                invert: 58,
                combine: 63,
                blur: 59,
                layer: 60,
                mode: 62,
                placement: 61,
            },
            Kind::Match => &Blend {
                view: (2, 4),
                amount: 143,
                using: 147,
                color: 144,
                tolerance: 145,
                softness: 146,
                invert: 148,
                combine: 153,
                blur: 149,
                layer: 150,
                mode: 152,
                placement: 151,
            },
            Kind::Remove => &Blend {
                view: (15, 3),
                amount: 8,
                using: 23,
                color: 9,
                tolerance: 10,
                softness: 11,
                invert: 12,
                combine: 72,
                blur: 68,
                layer: 69,
                mode: 71,
                placement: 70,
            },
        }
    }
}

/// 1 in a project of 8 bits (`EIGHT_BITS` in `matte_read.wgsl`), else 0.
fn eight_bits(p: &EffectParams<'_>) -> u32 {
    u32::from(!p.float && !p.sixteen_bpc)
}

/// The pixels Blur Matte takes in, before and after one (AE 26.2.1: three
/// times its value, at least nine, one more before than after when even).
fn blur_reach(blur: f64) -> Option<[i32; 2]> {
    (blur > 0.).then(|| {
        let taps = ((3. * blur) as i32).max(9);
        [taps / 2, taps - taps / 2 - 1]
    })
}

struct Grain {
    def: EffectDef,
    kind: Kind,
}
pub(crate) fn builtins() -> [Builtin; 3] {
    let builtin = |kind, b: DefBuilder, id, zh, keywords: &[&str]| {
        let (def, names) = b.build();
        rust_builtin((Arc::new(Grain { def, kind }), names), id, zh, keywords)
    };
    [
        builtin(
            Kind::Add,
            definitions::add_grain(),
            "add-grain",
            "添加颗粒",
            &["film", "grain", "stock", "颗粒", "胶片"],
        ),
        builtin(
            Kind::Match,
            definitions::match_grain().reference_points(),
            "match-grain",
            "匹配颗粒",
            &["match-grain", "匹配颗粒"],
        ),
        builtin(
            Kind::Remove,
            definitions::remove_grain().reference_points(),
            "remove-grain",
            "移除颗粒",
            &["remove-grain", "移除颗粒"],
        ),
    ]
}
impl Grain {
    /// Whether the matte shows: it is what is looked at, or lets some of the
    /// original through.
    fn uses_matte(&self, v: Params<'_>) -> bool {
        let blend = self.kind.blend();
        v.popup(blend.view.0) == blend.view.1 || v.f(blend.amount) > 0.
    }

    fn inputs(&self, p: &EffectParams<'_>) -> [Option<LayerDependency>; 3] {
        let v = Params::new(&self.def, p);
        let at = |id| Time::from_seconds(v.f(id) * p.time_step.as_seconds());
        let reference = match self.kind {
            Kind::Add => None,
            Kind::Match => layer_input::dependency(p, 13, false).map(|mut dep| {
                dep.time = at(141);
                dep
            }),
            Kind::Remove => temporal::before_effect(p, at(58)),
        };
        let mask = if self.uses_matte(v) {
            layer_input::dependency(p, self.kind.blend().layer, false)
        } else {
            None
        };
        let previous = if self.kind == Kind::Remove && v.b(22) {
            temporal::before_effect(p, p.comp_time - p.time_step)
        } else {
            None
        };
        [reference, mask, previous]
    }

    /// The Blending Matte over `roi` (`matte.wgsl`). `None`: it does not show,
    /// or `matte_read.wgsl` works it out by itself: the colour matching alone,
    /// or neither a colour nor a mask chosen, where Amount does nothing (AE
    /// 26.2.1).
    fn matte(
        &self,
        target: &mut dyn EffectTarget,
        v: Params<'_>,
        roi: IRect,
        input: &GpuImage,
        mask: Option<&GpuImage>,
    ) -> Result<Option<GpuImage>, RenderError> {
        let blend = self.kind.blend();
        let using = v.popup(blend.using);
        let blur = v.f(blend.blur) * v.p.scale;
        if !self.uses_matte(v) || (mask.is_none() && (using < 3 || blur <= 0.)) {
            return Ok(None);
        }
        let reach = blur_reach(blur);
        let read = reach.map_or(roi, |[before, after]| {
            let grown = roi.inflate(before.max(after));
            grown.intersect(&image_grid::layer_rect(v.p)).union(&roi)
        });
        let number = |id| v.f(id) as f32;
        let mut matte = MATTE.dispatch_at(
            "main",
            target,
            v,
            read,
            input,
            [mask],
            [0, 0],
            |u, values| {
                u.f32s(
                    values,
                    &[
                        using as f32,
                        number(blend.tolerance),
                        number(blend.softness),
                        number(blend.invert),
                    ],
                );
                if let Some(Value::Color(c)) = v.value(blend.color) {
                    u.f32s(values + 16, &c.map(|x| x as f32));
                }
                let [combine, mode, placement] =
                    [blend.combine, blend.mode, blend.placement].map(|id| v.popup(id) as f32);
                let eight = eight_bits(v.p) as f32;
                u.f32s(values + 32, &[combine, mode, placement, eight]);
            },
        )?;
        let Some([before, after]) = reach else {
            return Ok(Some(matte));
        };
        // The Gaussian's taps lie closer than its shape needs when it is wide:
        // then means of `gap` pixels stand for them (at most one level of 255
        // from AE, up to its limit of 100).
        let taps = before + after + 1;
        let gap = if taps > 46 { 2 * (taps / 48) + 1 } else { 1 };
        let ends = [-f64::from(before) - 0.5, f64::from(after) + 0.5].map(|x| x as f32);
        let half = gap as f32 / 2.;
        let count = ((f64::from(before) + 0.5 - f64::from(gap) / 2.) / f64::from(gap)).ceil();
        let boxes = ([-half, half, 0.], [(gap / 2) as f32, 1.]);
        let gaussian = ([ends[0], ends[1], blur as f32], [count as f32, gap as f32]);
        for (span, taps) in [boxes, gaussian].into_iter().skip(usize::from(gap == 1)) {
            for axis in 0..2 {
                matte = MATTE.dispatch_at(
                    BLUR_ENTRY,
                    target,
                    v,
                    read,
                    &matte,
                    [None],
                    [axis, 0],
                    |u, values| {
                        u.f32s(values, &span).f32s(values + 16, &taps);
                    },
                )?;
            }
        }
        Ok(Some(matte))
    }
}
impl Effect for Grain {
    /// It reads the time itself.
    fn varies_with_time(&self, _params: &bae_render::EffectParams<'_>) -> bool {
        true
    }

    fn def(&self) -> &EffectDef {
        &self.def
    }
    /// All but the frame of its preview, which can have any colour.
    fn keeps_opaque(&self, instance: &RenderEffect) -> bool {
        self.kind == Kind::Add && !matches!(instance.param(29), Some(Value::Color(c)) if c[3] < 1.)
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.inputs(p).into_iter().flatten().collect()
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        if self.kind != Kind::Add {
            return image_grid::layer_rect(p).union(&roi);
        }
        // Only the colour matching looks around, for its blur.
        let v = Params::new(&self.def, p);
        let blend = self.kind.blend();
        let matching = self.uses_matte(v) && v.popup(blend.using) >= 3;
        match blur_reach(v.f(blend.blur) * p.scale) {
            Some([before, _]) if matching && !roi.is_empty() => roi.inflate(before),
            _ => roi,
        }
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
impl TargetEffect for Grain {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.def, p);
        let [reference, mask, previous] = self
            .inputs(p)
            .map(|r| r.and_then(|r| target.effect_layer(&r)).cloned());
        let matching = self.kind == Kind::Match;
        if matching && reference.is_none() {
            return Ok(input.clone());
        }
        let matte = self.matte(target, v, roi, input, mask.as_ref())?;
        let eight = eight_bits(p);
        if self.kind == Kind::Add {
            let aux = [None, None, None, matte.as_ref()];
            return ADD.dispatch_last(target, v, roi, input, aux, [0, eight]);
        }
        let (shader, entry) = if matching {
            (&MATCH, "main")
        } else {
            (&REMOVE, REMOVE_ENTRY)
        };
        let count = v.f(if matching { 10 } else { 3 }).round().clamp(1., 10.) as u32;
        let profiles = 1 + u32::from(matching && v.f(118) > 0.);
        let patches = PROFILE.dispatch(
            target,
            v,
            IRect::from_size(16, count * profiles),
            input,
            [reference.as_ref(), None, None],
            [0, u32::from(matching)],
        )?;
        let stats = REDUCE.dispatch(
            target,
            v,
            IRect::from_size(profiles, 1),
            input,
            [Some(&patches), None, None],
            [0, count],
        )?;
        let other = if matching { reference } else { previous };
        let aux = [Some(&stats), None, other.as_ref(), matte.as_ref()];
        shader.dispatch_at(entry, target, v, roi, input, aux, [0, eight], |u, _| {
            u.u32(STORE, p.store() as u32);
        })
    }
}
