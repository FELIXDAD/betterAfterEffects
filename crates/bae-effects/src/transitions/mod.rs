//! Transitions between two clips, as Premiere has them: effects with two pictures
//! ([`bae_render::effect::TransitionAt`]). They are called what Premiere calls them inside,
//! without the `AE.` in front, as its effects are, and are a list of their own: an effect of
//! AE's can have the same name (Radial Wipe), and nothing that shows or tries the effects is to
//! find them.

mod mix;
mod moves;
mod newer;
mod placed;

use std::sync::{Arc, OnceLock};

use bae_gpu::{GpuContext, wgpu};
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::effect::{TransitionAt, TransitionSides};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

use crate::catalog::{DefBuilder, EffectInfo};
use crate::effects::image_grid;
use crate::gpu;
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect, in_texel_space, on_texels};
use crate::{Builtin, rust_builtin};
use mix::{Mix, Tone, ease};
use moves::{Move, Order, Side};
use newer::{Along, Newer, Push, Wipe, eased};
use placed::Placed;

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

/// `Direction` of a transition in a project (Premiere's own have it beside their name, a bit for
/// every side: 1 top, 2 right, 4 bottom, 8 left, 16 top right and on clockwise) as the option of
/// parameter 8 here; none for those that have only one way, and for what it cannot have.
pub fn direction(match_name: &str, bits: u32) -> Option<i64> {
    let of = LIST.iter().find(|l| l.0 == match_name)?;
    match of.4 {
        Way::From(some, ..) => {
            let (side, ..) = Sides::All.list().get(bits.trailing_zeros() as usize)?;
            let i = some.list().iter().position(|(s, ..)| s == side)?;
            Some(i as i64 + 1)
        }
        // (Two opposite sides.)
        Way::Along(..) => match (bits & 0b1010 != 0, bits & 0b0101 != 0) {
            (true, false) => Some(1),
            (false, true) => Some(2),
            _ => None,
        },
        _ => None,
    }
}

/// Compiles all of them ahead of the first.
pub fn prewarm(gpu: &Arc<GpuContext>, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    let rt = gpu::runtime(gpu);
    mix::kernel(&rt, format)?;
    mix::average_kernel(&rt, format)?;
    moves::kernel(&rt, format)?;
    placed::kernel(&rt, format)?;
    newer::kernel(&rt, format).map(drop)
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
    /// The same to a colour: one of the picture's (31) or the user's (7).
    ColorDip,
    /// Both blurred, more and more until they change.
    Blurred,
    /// The lighter one.
    Lighter,
    /// Always the same way.
    Moves(Move),
    /// From a side the user chooses (8): the first is where a new one comes from.
    From(Sides, usize, fn(Side) -> Move),
    /// From left to right, or from top to bottom (8), as a new one does or not.
    Along(bool, fn(bool) -> Move),
    /// Stretched, turned or in pieces.
    Placed(Placed),
    /// Premiere 26's wipes, with parameters each numbers its own way.
    Wipes(&'static WipeIds),
    /// Its push.
    Pushes,
    /// Its roll: a push that goes on.
    Rolls,
}

/// Which parameter of a wipe is what, and as a new one has it.
#[derive(Debug)]
struct WipeIds {
    along: Along,
    ease: [f64; 2],
    angle: (u32, f64),
    backwards: u32,
    center: u32,
    both_ends: u32,
    count: (u32, [f64; 2]),
    feather: (u32, f64),
    /// How round and how deep, of a round one.
    round: Option<(u32, u32)>,
}

const LINEAR: WipeIds = WipeIds {
    along: Along::Line,
    ease: [24.0, 24.0],
    angle: (2, 60.0),
    backwards: 3,
    center: 4,
    both_ends: 5,
    count: (8, [0.0, 64.0]),
    feather: (6, 5.0),
    round: None,
};
const CLOCK: WipeIds = WipeIds {
    along: Along::Clock,
    ease: [24.0, 24.0],
    angle: (2, 0.0),
    backwards: 3,
    center: 4,
    both_ends: 5,
    count: (8, [1.0, 64.0]),
    feather: (6, 10.0),
    round: None,
};
const RADIAL: WipeIds = WipeIds {
    along: Along::Round,
    ease: [20.0, 40.0],
    angle: (1, 0.0),
    backwards: 7,
    center: 8,
    both_ends: 10,
    count: (9, [1.0, 32.0]),
    feather: (11, 0.0),
    round: Some((5, 27)),
};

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
const LIST: [Listed; 64] = [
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
    Listed("AE_Impact_Blur_To_Color", "dip-to-color", "Dip to Color", "渐隐为颜色", Way::ColorDip),
    Listed("AE_Impact_Blur_dissolve", "blur-dissolve", "Blur Dissolve", "模糊溶解", Way::Blurred),
    Listed("ADBE Non-Additive Dissolve", "non-additive-dissolve", "Non-Additive Dissolve", "非叠加溶解", Way::Lighter),
    Listed("AE_Impact_Push", "push", "Push", "推", Way::Pushes),
    Listed("AE_Impact_Roll", "roll", "Roll", "滚动", Way::Rolls),
    Listed("AE_Impact_Linear_Wipe", "linear-wipe", "Linear Wipe", "线性擦除", Way::Wipes(&LINEAR)),
    Listed("Impact_Radial_Wipe", "radial-wipe", "Radial Wipe", "径向擦除", Way::Wipes(&RADIAL)),
    Listed("AE_Impact_Clock_Wipe", "clock-wipe", "Clock Wipe", "时钟式擦除", Way::Wipes(&CLOCK)),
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
    Listed("ADBE CheckerBoard", "checkerboard-native", "CheckerBoard", "棋盘", Way::Moves(Move::Cells([8, 6], Order::Chess))),
    Listed("ADBE Checker Wipe", "checker-wipe-native", "Checker Wipe", "棋盘擦除", Way::Moves(Move::Staggered)),
    Listed("ADBE Spiral Boxes", "spiral-boxes-native", "Spiral Boxes", "螺旋框", Way::Moves(Move::Cells([16, 8], Order::Spiral))),
    Listed("ADBE Zig-Zag Blocks", "zig-zag-blocks-native", "Zig-Zag Blocks", "水波块", Way::Moves(Move::Cells([16, 8], Order::ZigZag))),
    Listed("ADBE Random Blocks", "random-blocks-native", "Random Blocks", "随机块", Way::Moves(Move::Cells([20, 15], Order::Random))),
    Listed("ADBE Random Wipe", "random-wipe-native", "Random Wipe", "随机擦除", Way::Moves(Move::Ragged)),
    Listed("ADBE Pinwheel", "pinwheel-native", "Pinwheel", "风车", Way::Moves(Move::Pinwheel)),
    Listed("ADBE Iris Points", "iris-points-native", "Iris Points", "点划像", Way::Moves(Move::Points)),
    Listed("ADBE Iris Shapes", "iris-shapes-native", "Iris Shapes", "划像形状", Way::Moves(Move::Shapes)),
    Listed("ADBE Iris Star", "iris-star-native", "Iris Star", "星形划像", Way::Moves(Move::Star)),
    Listed("ADBE Random Invert", "random-invert-native", "Random Invert", "随机反转", Way::Moves(Move::Inverted)),
    Listed("ADBE Center Merge", "center-merge-native", "Center Merge", "中心合并", Way::Moves(Move::Together)),
    Listed("ADBE Zoom Trails", "zoom-trails-native", "Zoom Trails", "缩放轨迹", Way::Moves(Move::Trails)),
    Listed("ADBE Cross Stretch", "cross-stretch-native", "Cross Stretch", "交叉伸展", Way::Placed(Placed::CrossStretch)),
    Listed("ADBE Stretch", "stretch-native", "Stretch", "伸展", Way::Placed(Placed::Stretch)),
    Listed("ADBE Stretch In", "stretch-in-native", "Stretch In", "伸展进入", Way::Placed(Placed::StretchIn)),
    Listed("ADBE Stretch Over", "stretch-over-native", "Stretch Over", "伸展覆盖", Way::Placed(Placed::StretchOver)),
    Listed("ADBE Spin", "spin-native", "Spin", "旋转", Way::Placed(Placed::Spin)),
    Listed("ADBE Spin Away", "spin-away-native", "Spin Away", "旋转离开", Way::Placed(Placed::SpinAway)),
    Listed("ADBE Tumble Away", "tumble-away-native", "Tumble Away", "筋斗过渡", Way::Placed(Placed::TumbleAway)),
    Listed("ADBE Swap", "swap-native", "Swap", "互换", Way::Placed(Placed::Swap)),
    Listed("ADBE Swing In", "swing-in-native", "Swing In", "摆入", Way::Placed(Placed::SwingIn)),
    Listed("ADBE Swing Out", "swing-out-native", "Swing Out", "摆出", Way::Placed(Placed::SwingOut)),
    Listed("ADBE Doors", "doors-native", "Doors", "门", Way::Placed(Placed::Doors)),
    Listed("ADBE Zoom", "zoom-native", "Zoom", "缩放", Way::Placed(Placed::Zoom)),
    Listed("ADBE Zoom Boxes", "zoom-boxes-native", "Zoom Boxes", "缩放框", Way::Placed(Placed::ZoomBoxes)),
    Listed("ADBE Multi-Spin", "multi-spin-native", "Multi-Spin", "多旋转", Way::Placed(Placed::MultiSpin)),
    Listed("ADBE Sliding Boxes", "sliding-boxes-native", "Sliding Boxes", "内滑框", Way::Placed(Placed::SlidingBoxes)),
];

const EASE_IN: u32 = 16;
const EASE_OUT: u32 = 17;
const DISSOLVE_TIME: u32 = 7060;
const BLUR_TIME: u32 = 7080;
const BLUR: [u32; 2] = [5, 6];
const BOTH_WAYS: u32 = 7;
const TONE: u32 = 7;
const AUTO_TONE: u32 = 31;
/// Those of Premiere's own have no parameters in a project, `Direction` is beside them: a bit for
/// each side, from the top on, in the order of [`Sides::All`]. Here all have the ones that some
/// of them have.
const DIRECTION: u32 = 8;
const WIPE_EASE: [u32; 2] = [7020, 7021];
const PUSH_EASE: [u32; 2] = [29, 30];
const PUSH_TO: u32 = 5;
const PUSH_BLUR: u32 = 6;
const PUSH_SLIDES: u32 = 43;
const ROLL_EASE: [u32; 2] = [30, 31];
const ROLLS: u32 = 7;
/// How wide the blur of a push and of a roll is at 100 %, in a frame 180 high.
const PUSH_WIDTH: f64 = 8.85;
const ROLL_WIDTH: f64 = 4.9;

impl Listed {
    fn builtin(&self) -> Builtin {
        let Listed(match_name, id, name, name_zh, way) = *self;
        // (Premiere's own, not plug-ins: it keeps them for older projects.)
        let category = match way {
            _ if id.ends_with("-native") => "Obsolete",
            Way::Moves(Move::Quarters) | Way::Along(..) if name.contains("Split") => "Slide",
            Way::Pushes | Way::Rolls => "Slide",
            Way::Moves(_) | Way::From(..) | Way::Along(..) | Way::Wipes(_) => "Wipe",
            Way::Placed(_) => "Slide",
            _ => "Dissolve",
        };
        let b = DefBuilder::new(match_name, name, category);
        let whole = [0.0, 100.0];
        let mut sides: Vec<(&str, &str)> = Vec::new();
        let mut options_zh: Vec<(u32, &[&str])> = Vec::new();
        let easing = |b: DefBuilder, [first, last]: [u32; 2], start: [f64; 2]| {
            b.slider(
                first, "Ease In", "缓入", start[0], whole, whole, 1, "percent",
            )
            .slider(
                last, "Ease Out", "缓出", start[1], whole, whole, 1, "percent",
            )
        };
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
            Way::Eased(_, start) => easing(b, [EASE_IN, EASE_OUT], [start; 2]),
            Way::Wipes(ids) => ids.parameters(easing(b, WIPE_EASE, ids.ease)),
            Way::Pushes => {
                options_zh.push((PUSH_TO, &["上", "下", "左", "右"]));
                options_zh.push((PUSH_SLIDES, &["两个都动", "来的动", "走的动"]));
                let to = ["Up", "Down", "Left", "Right"];
                let slides = ["Both", "Incoming", "Outgoing"];
                let blur = "Blur Amount";
                easing(b, PUSH_EASE, [33.0; 2])
                    .popup(PUSH_TO, "Direction", "方向", 3, &to)
                    .slider(PUSH_BLUR, blur, "模糊量", 26.0, whole, whole, 1, "percent")
                    .popup(PUSH_SLIDES, "Slide", "滑动", 1, &slides)
            }
            Way::Rolls => {
                options_zh.push((PUSH_TO, &["上", "下", "左", "右"]));
                let to = ["Up", "Down", "Left", "Right"];
                let (blur, few) = ("Blur Amount", [0.0, 5.0]);
                easing(b, ROLL_EASE, [32.0, 100.0])
                    .popup(PUSH_TO, "Direction", "方向", 2, &to)
                    .slider(ROLLS, "Rolls", "圈数", 2.0, few, few, 0, "none")
                    .slider(PUSH_BLUR, blur, "模糊量", 30.0, whole, whole, 1, "percent")
            }
            Way::ColorDip => {
                let tone = Some(Value::Color([1.0, 1.0, 1.0, 1.0]));
                let mut b = b.checkbox(AUTO_TONE, "Auto Color", "自动颜色", true);
                b.push(TONE, "Tone", "色调", ParamKind::Color, tone);
                let (some, name) = ([1.0, 100.0], "Dissolve Time");
                b.slider(
                    DISSOLVE_TIME,
                    name,
                    "溶解时间",
                    10.0,
                    some,
                    some,
                    1,
                    "percent",
                )
            }
            Way::Blurred => {
                let (some, name) = ([1.0, 100.0], "Dissolve Time");
                let (along, up) = ("Horizontal Blur", "Vertical Blur");
                b.slider(BLUR[0], along, "水平模糊", 25.0, whole, whole, 1, "percent")
                    .slider(BLUR[1], up, "垂直模糊", 25.0, whole, whole, 1, "percent")
                    .checkbox(BOTH_WAYS, "Uniform Blur", "等量模糊", true)
                    .slider(
                        BLUR_TIME,
                        "Blur Duration",
                        "模糊时长",
                        75.0,
                        whole,
                        whole,
                        1,
                        "percent",
                    )
                    .slider(
                        DISSOLVE_TIME,
                        name,
                        "溶解时间",
                        25.0,
                        some,
                        some,
                        1,
                        "percent",
                    )
            }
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
            Way::Moves(_) | Way::Placed(_) | Way::Lighter => b,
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
        for (id, zh) in options_zh {
            let zh = zh.iter().map(|s| (*s).to_owned()).collect();
            builtin.info.param_options_zh.push((id, zh));
        }
        builtin
    }
}

impl WipeIds {
    fn parameters(&self, mut b: DefBuilder) -> DefBuilder {
        let whole = [0.0, 100.0];
        let start = Some(Value::Float(self.angle.1));
        b.push(self.angle.0, "Angle", "角度", ParamKind::Angle, start);
        b = b.checkbox(self.backwards, "Reverse Direction", "反转方向", false);
        let middle = Some(Value::Vec2([0.5; 2]));
        b.push(self.center, "Center", "中心", ParamKind::Point, middle);
        b.relative_last();
        let (count, range) = self.count;
        let (feather, soft) = self.feather;
        b = b
            .checkbox(self.both_ends, "Mirror", "镜像", false)
            .slider(count, "Repeats", "重复", range[0], range, range, 0, "none")
            .slider(
                feather,
                "Wipe Feather",
                "擦除羽化",
                soft,
                whole,
                whole,
                1,
                "percent",
            );
        let Some((round, depth)) = self.round else {
            return b;
        };
        b.slider(
            round,
            "Roundness",
            "圆度",
            100.0,
            whole,
            whole,
            1,
            "percent",
        )
        .slider(
            depth,
            "Perspective",
            "透视",
            100.0,
            whole,
            whole,
            1,
            "percent",
        )
    }

    fn at(&self, of: Params<'_>, def: &EffectDef, frame: IRect, p: f64) -> Wipe {
        let part = |id| of.f(id) / 100.0;
        let size = frame.size().map(f64::from);
        let origin = [frame.x0, frame.y0].map(f64::from);
        let center = def
            .param(self.center)
            .and_then(|c| of.render_point(c, origin, size))
            .map_or([0.5; 2], |c| {
                std::array::from_fn(|i| (c[i] - origin[i]) / size[i].max(1.0))
            });
        Wipe {
            along: self.along,
            angle: of.f(self.angle.0),
            center: center.into(),
            backwards: of.b(self.backwards),
            from_both_ends: of.b(self.both_ends),
            count: of.f(self.count.0),
            feather: part(self.feather.0),
            round: self.round.map_or(1.0, |(round, _)| part(round)),
            depth: self.round.map_or(0.0, |(_, depth)| part(depth)),
            at: eased(p, part(WIPE_EASE[0]), part(WIPE_EASE[1])).0,
        }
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
    Newer(Newer),
    Placed(Placed),
}

impl Transition {
    fn done(
        &self,
        params: &EffectParams<'_>,
        p: f64,
        sides: TransitionSides,
        frame: IRect,
    ) -> Done {
        let of = Params::new(&self.def, params);
        let part = |id| of.f(id) / 100.0;
        Done::Mix(match self.way {
            Way::Moves(how) => return Done::Move(how),
            Way::Placed(how) => return Done::Placed(how),
            Way::From(some, _, how) => {
                let list = some.list();
                let i = (of.f(DIRECTION).max(1.0) as usize).min(list.len());
                return Done::Move(how(list[i - 1].0));
            }
            Way::Along(_, how) => return Done::Move(how(of.f(DIRECTION) < 2.0)),
            Way::Wipes(ids) => {
                return Done::Newer(Newer::Wipe(ids.at(of, &self.def, frame, p)));
            }
            Way::Pushes => {
                let (at, speed) = eased(p, part(PUSH_EASE[0]), part(PUSH_EASE[1]));
                return Done::Newer(Newer::Push(Push {
                    to: of.f(PUSH_TO) as i64 - 1,
                    slides: of.f(PUSH_SLIDES) as i64 - 1,
                    rolls: 0.0,
                    blur: PUSH_WIDTH * part(PUSH_BLUR),
                    at,
                    speed,
                }));
            }
            Way::Rolls => {
                let (at, speed) = eased(p, part(ROLL_EASE[0]), part(ROLL_EASE[1]));
                return Done::Newer(Newer::Push(Push {
                    to: of.f(PUSH_TO) as i64 - 1,
                    slides: 0,
                    rolls: of.f(ROLLS),
                    blur: ROLL_WIDTH * part(PUSH_BLUR),
                    at,
                    speed,
                }));
            }
            Way::Dissolve => Mix::dissolve(p),
            Way::Film => Mix::film(p),
            Way::Additive => Mix::add(p),
            Way::Dip(color) => Mix::dip(p, color),
            Way::SoftDip(grey) => Mix::dip_softly(p, Tone::Grey(grey), part(DISSOLVE_TIME), sides),
            Way::ColorDip => {
                let tone = match (of.b(AUTO_TONE), of.value(TONE)) {
                    (false, Some(Value::Color([r, g, b, _]))) => Tone::Rgb([*r, *g, *b]),
                    _ => Tone::OfPicture,
                };
                Mix::dip_softly(p, tone, part(DISSOLVE_TIME), sides)
            }
            Way::Blurred => Mix::short(p, part(DISSOLVE_TIME)),
            Way::Lighter => Mix::lighter(),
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

impl Transition {
    /// How blurred the one that goes is at `p`, sideways and up, and the one that comes; in
    /// pixels. (Followed through Premiere 26.0.2's at 25 %: within 3 %.)
    fn blur(&self, params: &EffectParams<'_>, p: f64, frame: IRect) -> [[f64; 2]; 2] {
        let of = Params::new(&self.def, params);
        let time = (of.f(BLUR_TIME) / 100.0).max(1e-3);
        let begins = (1.0 - time) / 2.0;
        let amount = |p: f64| {
            let x = ((p - begins) / time).max(0.0);
            4.35 * x + 15.0 * x * x * x
        };
        let along = of.f(BLUR[0]) / 25.0;
        let up = if of.b(BOTH_WAYS) {
            along
        } else {
            of.f(BLUR[1]) / 25.0
        };
        let size = newer::by_height(f64::from(frame.height()));
        [p, 1.0 - p].map(|p| [along, up].map(|v| v * size * amount(p)))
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
            let frame = match params.layer_bounds.is_empty() {
                true => goes.rect,
                false => image_grid::layer_rect(params),
            };
            match self.done(params, p, at.sides, frame) {
                Done::Mix(mix) if matches!(self.way, Way::Blurred) => {
                    let sigma = self.blur(params, p, frame);
                    let [a, b] = [(goes, sigma[0]), (&comes, sigma[1])];
                    let a = mix::in_light(target, a.0, a.1, roi)?;
                    let b = mix::in_light(target, b.0, b.1, roi)?;
                    mix::draw(target, params, [&a, &b], mix, frame, roi)
                }
                Done::Mix(mix) => mix::draw(target, params, [goes, &comes], mix, frame, roi),
                Done::Newer(what) => newer::draw(target, params, [goes, &comes], frame, what, roi),
                Done::Move(how) => {
                    let how = (how, p, counted(at), at.step.abs());
                    moves::draw(target, params, [goes, &comes], frame, how, roi)
                }
                Done::Placed(how) => {
                    let how = (how, p, at.step.abs());
                    placed::draw(target, params, [goes, &comes], frame, how, roi)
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

    /// All of it, for those that move or blur it.
    fn input_roi(&self, params: &EffectParams<'_>, roi: IRect) -> IRect {
        let still = matches!(
            self.way,
            Way::Dissolve
                | Way::Eased(..)
                | Way::Film
                | Way::Additive
                | Way::Dip(_)
                | Way::SoftDip(_)
                | Way::Lighter
                | Way::Wipes(_)
        );
        match still || params.layer_bounds.is_empty() {
            true => roi,
            false => image_grid::layer_rect(params),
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
