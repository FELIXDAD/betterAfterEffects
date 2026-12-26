//! Transitions between two clips, as Premiere has them: effects with two pictures
//! ([`bae_render::effect::TransitionAt`]). They are called what Premiere calls them inside,
//! without the `AE.` in front, as its effects are, and are a list of their own: an effect of
//! AE's can have the same name (Radial Wipe), and nothing that shows or tries the effects is to
//! find them.

mod mix;
mod moves;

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
use moves::{Move, Side};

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
    let rt = gpu::runtime(gpu);
    mix::kernel(&rt, format)?;
    moves::kernel(&rt, format).map(drop)
}

/// How a transition gets from one picture to the other.
#[derive(Clone, Copy, Debug)]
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
    /// Always the same way.
    Moves(Move),
    /// From a side the user chooses (8): the first is where a new one comes from.
    From(Sides, usize, fn(Side) -> Move),
    /// From left to right, or from top to bottom (8), as a new one does or not.
    Along(bool, fn(bool) -> Move),
}

/// The sides one can come from, in the order Premiere has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sides {
    Edges,
    Corners,
    All,
}

impl Sides {
    fn list(self) -> &'static [(Side, &'static str, &'static str)] {
        const EDGES: [(Side, &str, &str); 4] = [
            (Side::Top, "Top", "上"),
            (Side::Right, "Right", "右"),
            (Side::Bottom, "Bottom", "下"),
            (Side::Left, "Left", "左"),
        ];
        const CORNERS: [(Side, &str, &str); 4] = [
            (Side::TopLeft, "Top Left", "左上"),
            (Side::TopRight, "Top Right", "右上"),
            (Side::BottomRight, "Bottom Right", "右下"),
            (Side::BottomLeft, "Bottom Left", "左下"),
        ];
        const ALL: [(Side, &str, &str); 8] = [
            EDGES[0], EDGES[1], EDGES[2], EDGES[3], CORNERS[1], CORNERS[2], CORNERS[3], CORNERS[0],
        ];
        match self {
            Sides::Edges => &EDGES,
            Sides::Corners => &CORNERS,
            Sides::All => &ALL,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Eased {
    Dissolve,
    Film,
    Additive,
}

/// Premiere's match name, BAE's and the names of its panel. (26.0: those without `(Legacy)` are
/// the newer ones it makes now; older projects have the others.)
struct Listed(&'static str, &'static str, &'static str, &'static str, Way);

#[rustfmt::skip]
const LIST: [Listed; 28] = [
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
    Listed("ADBE Push", "push-native", "Push (Legacy)", "推动（旧版）", Way::From(Sides::Edges, 3, Move::Push)),
    Listed("ADBE Slide", "slide-native", "Slide (Legacy)", "幻灯片（旧版）", Way::From(Sides::Edges, 3, Move::Slide)),
    Listed("ADBE Wipe", "wipe-native", "Wipe", "划出", Way::From(Sides::All, 3, Move::Wipe)),
    Listed("ADBE Band Wipe", "band-wipe-native", "Band Wipe", "带状擦除", Way::Along(true, |sideways| Move::Bands { sideways, slide: false })),
    Listed("ADBE Band Slide", "band-slide-native", "Band Slide", "带状内滑", Way::Along(true, |sideways| Move::Bands { sideways, slide: true })),
    Listed("ADBE Venetian Blinds", "venetian-blinds-native", "Venetian Blinds", "百叶窗", Way::Along(false, |sideways| Move::Blinds { sideways })),
    Listed("ADBE Wedge Wipe", "wedge-wipe-native", "Wedge Wipe", "楔形擦除", Way::From(Sides::All, 0, Move::Wedge)),
    Listed("ADBE Iris Square", "iris-box-native", "Iris Box", "盒形划像", Way::Moves(Move::Box)),
    Listed("ADBE Iris Cross", "iris-cross-native", "Iris Cross", "交叉划像", Way::Moves(Move::Cross)),
    Listed("ADBE Iris Diamond", "iris-diamond-native", "Iris Diamond", "菱形划像", Way::Moves(Move::Diamond)),
    Listed("ADBE Iris Round", "iris-round-native", "Iris Round", "圆划像", Way::Moves(Move::Round)),
    Listed("ADBE Barn Doors", "barn-doors", "Barn Doors", "双侧平推门", Way::Along(true, |sideways| Move::Doors { sideways })),
    Listed("ADBE Split", "split-legacy", "Split (Legacy)", "拆分（旧版）", Way::Along(true, |sideways| Move::Split { sideways })),
    Listed("ADBE Center Split", "center-split", "Center Split", "中心拆分", Way::Moves(Move::Quarters)),
    Listed("ADBE Inset", "inset", "Inset", "插入", Way::From(Sides::Corners, 0, Move::Inset)),
    Listed("ADBE Clock Wipe", "clock-wipe-legacy", "Clock Wipe (Legacy)", "时钟擦除（旧版）", Way::From(Sides::All, 0, Move::Clock)),
    Listed("ADBE Radial Wipe", "radial-wipe-legacy", "Radial Wipe (Legacy)", "径向擦除（旧版）", Way::From(Sides::Corners, 0, Move::Radial)),
];

const EASE_IN: u32 = 16;
const EASE_OUT: u32 = 17;
const DISSOLVE_TIME: u32 = 7060;
/// Those of Premiere's own have no parameters in a project, `Direction` is beside them: a bit for
/// each side, from the top on, in the order of [`Sides::All`]. Here all have the ones that some
/// of them have.
const DIRECTION: u32 = 8;

impl Listed {
    fn builtin(&self) -> Builtin {
        let Listed(match_name, id, name, name_zh, way) = *self;
        // (Premiere's own, not plug-ins: it keeps them for older projects.)
        let category = match way {
            _ if id.ends_with("-native") => "Obsolete",
            Way::Moves(Move::Quarters) | Way::Along(..) if name.contains("Split") => "Slide",
            Way::Moves(_) | Way::From(..) | Way::Along(..) => "Wipe",
            _ => "Dissolve",
        };
        let b = DefBuilder::new(match_name, name, category);
        let whole = [0.0, 100.0];
        let mut sides: Vec<(&str, &str)> = Vec::new();
        let b = match way {
            Way::From(some, start, _) => {
                sides = some.list().iter().map(|(_, en, zh)| (*en, *zh)).collect();
                let names: Vec<_> = sides.iter().map(|(en, _)| *en).collect();
                b.popup(DIRECTION, "From", "来自", start as i64 + 1, &names)
            }
            Way::Along(sideways, _) => {
                sides = vec![("Horizontal", "水平"), ("Vertical", "垂直")];
                let names = ["Horizontal", "Vertical"];
                b.popup(
                    DIRECTION,
                    "Direction",
                    "方向",
                    2 - i64::from(sideways),
                    &names,
                )
            }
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
            Way::Dissolve | Way::Film | Way::Additive | Way::Dip(_) | Way::Moves(_) => b,
        };
        let (def, names) = b.build();
        let mut builtin = rust_builtin(
            (Arc::new(Transition { def, way }), names),
            &format!("transition/{id}"),
            name_zh,
            &["过渡", "transition"],
        );
        if !sides.is_empty() {
            let zh = sides.iter().map(|(_, zh)| (*zh).to_owned()).collect();
            builtin.info.param_options_zh.push((DIRECTION, zh));
        }
        builtin
    }
}

struct Transition {
    def: EffectDef,
    way: Way,
}

/// How far one is that counts its frames: the first shows a part of what comes already, as if
/// there were one more. (Nothing before it begins, and backwards the same from the other end.)
fn counted(at: TransitionAt) -> f64 {
    let step = at.step.abs();
    match at.progress {
        p if p <= 0.0 || p >= 1.0 => p.clamp(0.0, 1.0),
        p if at.step >= 0.0 => (p + step) / (1.0 + step),
        p => p / (1.0 + step),
    }
}

/// What a transition does at a time.
enum Done {
    Mix(Mix),
    Move(Move),
}

impl Transition {
    fn done(&self, params: &EffectParams<'_>, p: f64, sides: TransitionSides) -> Done {
        let of = Params::new(&self.def, params);
        let part = |id| of.f(id) / 100.0;
        Done::Mix(match self.way {
            Way::Moves(how) => return Done::Move(how),
            Way::From(some, _, how) => {
                let list = some.list();
                let i = (of.f(DIRECTION).max(1.0) as usize).min(list.len());
                return Done::Move(how(list[i - 1].0));
            }
            Way::Along(_, how) => return Done::Move(how(of.f(DIRECTION) < 2.0)),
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
        })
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
            let p = at.progress.min(1.0);
            match self.done(params, p, at.sides) {
                Done::Mix(mix) => mix::draw(target, params, [goes, &comes], mix, roi),
                Done::Move(how) => {
                    let frame = match params.layer_bounds.is_empty() {
                        true => goes.rect,
                        false => image_grid::layer_rect(params),
                    };
                    let how = (how, p, counted(at));
                    moves::draw(target, params, [goes, &comes], frame, how, roi)
                }
            }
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

    /// All of it, for those that move it.
    fn input_roi(&self, params: &EffectParams<'_>, roi: IRect) -> IRect {
        let moves = matches!(self.way, Way::Moves(_) | Way::From(..) | Way::Along(..));
        match moves && !params.layer_bounds.is_empty() {
            true => image_grid::layer_rect(params),
            false => roi,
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
