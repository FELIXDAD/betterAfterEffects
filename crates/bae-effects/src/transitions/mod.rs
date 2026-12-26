//! Transitions between two clips, as Premiere has them: effects with two pictures
//! ([`bae_render::effect::TransitionAt`]). They are called what Premiere calls them inside,
//! without the `AE.` in front, as its effects are, and are a list of their own: an effect of
//! AE's can have the same name (Radial Wipe), and nothing that shows or tries the effects is to
//! find them.

mod mix;

use std::sync::{Arc, OnceLock};

use bae_gpu::{GpuContext, wgpu};
use bae_model::EffectDef;
use bae_render::effect::{TransitionAt, TransitionSides};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

use crate::catalog::{DefBuilder, EffectInfo};
use crate::effects::image_grid;
use crate::gpu;
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect, in_texel_space, on_texels};
use crate::{Builtin, rust_builtin};
use mix::{Mix, ease};

/// A transition as lists and commands know it.
#[derive(Clone, Debug, PartialEq)]
pub struct TransitionInfo {
    /// What it is called, and its category: as Premiere shows it, `Obsolete` for those that are
    /// only there for older projects.
    pub info: EffectInfo,
    /// Its parameters, with Premiere's ids.
    pub def: EffectDef,
}

/// Every transition.
pub fn all() -> &'static [Builtin] {
    static ALL: OnceLock<Vec<Builtin>> = OnceLock::new();
    ALL.get_or_init(|| LIST.iter().map(Listed::builtin).collect())
}

/// The transition `match_name`.
pub fn get(match_name: &str) -> Option<&'static Builtin> {
    all().iter().find(|t| t.info.match_name == match_name)
}

/// Compiles all of them ahead of the first.
pub fn prewarm(gpu: &Arc<GpuContext>, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    mix::kernel(&gpu::runtime(gpu), format).map(drop)
}

/// How a transition gets from one picture to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// Evenly.
    Dissolve,
    /// Along a curve, `Ease In` and `Ease Out` (16, 17) as they are when it is new.
    Eased(Eased, f64),
    /// Evenly, in light.
    Film,
    Additive,
    /// To black or to white and back.
    Dip(f64),
    /// In light, with `Dissolve Time` (7060).
    SoftDip(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Eased {
    Dissolve,
    Film,
    Additive,
}

/// Premiere's match name and the names of its panel. (26.0: those without `(Legacy)` are the
/// newer ones it makes now; older projects have the others.)
struct Listed(&'static str, &'static str, &'static str, &'static str, Way);

#[rustfmt::skip]
const LIST: [Listed; 11] = [
    Listed("AE_Impact_Dissolve", "cross-dissolve", "Cross Dissolve", "交叉溶解", Way::Eased(Eased::Dissolve, 34.0)),
    Listed("ADBE Cross Dissolve New", "cross-dissolve-legacy", "Cross Dissolve (Legacy)", "交叉溶解（旧版）", Way::Dissolve),
    Listed("ADBE Cross Dissolve", "cross-dissolve-native", "Cross Dissolve (Legacy)", "交叉溶解（旧版）", Way::Dissolve),
    Listed("Impact_Film_Dissolve", "film-dissolve", "Film Dissolve", "胶片溶解", Way::Eased(Eased::Film, 34.0)),
    Listed("ADBE Film Dissolve", "film-dissolve-native", "Film Dissolve (Legacy)", "胶片溶解（旧版）", Way::Film),
    Listed("Impact_Additive_Dissolve", "additive-dissolve", "Additive Dissolve", "叠加溶解", Way::Eased(Eased::Additive, 40.0)),
    Listed("ADBE Additive Dissolve", "additive-dissolve-native", "Additive Dissolve (Legacy)", "叠加溶解（旧版）", Way::Additive),
    Listed("AE_Impact_Dip_To_Black", "dip-to-black", "Dip to Black", "渐隐为黑色", Way::SoftDip(0.0)),
    Listed("ADBE Dip To Black", "dip-to-black-native", "Dip to Black (Legacy)", "渐隐为黑色（旧版）", Way::Dip(0.0)),
    Listed("AE_Impact_Dip_To_White", "dip-to-white", "Dip to White", "渐隐为白色", Way::SoftDip(1.0)),
    Listed("ADBE Dip To White", "dip-to-white-native", "Dip to White (Legacy)", "渐隐为白色（旧版）", Way::Dip(1.0)),
];

const EASE_IN: u32 = 16;
const EASE_OUT: u32 = 17;
const DISSOLVE_TIME: u32 = 7060;

impl Listed {
    fn builtin(&self) -> Builtin {
        let Listed(match_name, id, name, name_zh, way) = *self;
        // (Premiere's own, not plug-ins: it keeps them for older projects.)
        let category = match id.ends_with("-native") {
            true => "Obsolete",
            false => "Dissolve",
        };
        let b = DefBuilder::new(match_name, name, category);
        let whole = [0.0, 100.0];
        let b = match way {
            Way::Eased(_, start) => b
                .slider(
                    EASE_IN, "Ease In", "缓入", start, whole, whole, 1, "percent",
                )
                .slider(
                    EASE_OUT, "Ease Out", "缓出", start, whole, whole, 1, "percent",
                ),
            Way::SoftDip(_) => {
                let some = [1.0, 100.0];
                let zh = "溶解时间";
                b.slider(
                    DISSOLVE_TIME,
                    "Dissolve Time",
                    zh,
                    10.0,
                    some,
                    some,
                    1,
                    "percent",
                )
            }
            Way::Dissolve | Way::Film | Way::Additive | Way::Dip(_) => b,
        };
        let (def, names) = b.build();
        rust_builtin(
            (Arc::new(Transition { def, way }), names),
            &format!("transition/{id}"),
            name_zh,
            &["过渡", "溶解", "dissolve"],
        )
    }
}

struct Transition {
    def: EffectDef,
    way: Way,
}

impl Transition {
    fn mix(&self, params: &EffectParams<'_>, p: f64, sides: TransitionSides) -> Mix {
        let of = Params::new(&self.def, params);
        let part = |id| of.f(id) / 100.0;
        match self.way {
            Way::Dissolve => Mix::dissolve(p),
            Way::Film => Mix::film(p),
            Way::Additive => Mix::add(p),
            Way::Dip(color) => Mix::dip(p, color),
            Way::SoftDip(color) => Mix::dip_softly(p, color, part(DISSOLVE_TIME), sides),
            Way::Eased(what, _) => {
                let p = ease(p, part(EASE_IN), part(EASE_OUT));
                match what {
                    Eased::Dissolve => Mix::dissolve(p),
                    Eased::Film => Mix::film(p),
                    Eased::Additive => Mix::add_softly(p),
                }
            }
        }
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
            let mix = self.mix(params, at.progress.min(1.0), at.sides);
            mix::draw(target, params, [goes, &comes], mix, roi)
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
