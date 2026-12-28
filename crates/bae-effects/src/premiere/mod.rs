//! The effects of Premiere's Effects panel: which of After Effects' it has, under its own names,
//! and those only it has.
//!
//! An effect in a Premiere project is called what After Effects calls it with `AE.` in front.
//! The ones only Premiere has are not among [`crate::builtins`]: no menu, script or test of
//! After Effects' is to find them. The renderer finds them by name as any other.

mod blur;
mod sounds;

use std::sync::{Arc, OnceLock};

use bae_gpu::{GpuContext, wgpu};
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderError};

use crate::catalog::{DefBuilder, EffectInfo};
use crate::effects::image_grid;
use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect, in_texel_space};
use crate::{Builtin, rust_builtin};

pub use sounds::{SOUNDS, Sound, is_sound, repairs, sound};

const WGSL: bae_gpu::Wgsl = crate::wgsl!("clip.wgsl");
const LABEL: &str = "bae.effects.clip";
const UNIFORM: u32 = 176;

/// An effect as Premiere's panel lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipEffect {
    /// Premiere's names and category; `Obsolete` for those it keeps for older projects.
    pub info: EffectInfo,
    /// Its parameters: After Effects' own numbers, which are Premiere's too.
    pub def: EffectDef,
    /// What is set besides, always: where After Effects has a choice and Premiere none.
    pub always: Vec<(u32, Value)>,
}

/// Every effect of Premiere's panel BAE has, in the panel's order of categories.
pub fn list() -> Vec<ClipEffect> {
    // (Of those it draws in its own way there is one here.)
    let differs = |s: &Shared| {
        let own = own().iter().map(|of| of.info.match_name.as_str());
        own.filter_map(|name| name.strip_prefix("AE."))
            .any(|name| name == s.0)
    };
    let shared = SHARED.iter().filter(|s| !differs(s)).filter_map(|s| {
        let of = crate::get(s.0)?;
        let mut info = of.info.clone();
        info.category = s.1.to_owned();
        info.name = s.2.to_owned();
        info.name_zh = s.3.to_owned();
        info.obsolete = s.1 == "Obsolete";
        let def = of.registered_def();
        let always = match s.0 {
            // Its older way (Use Legacy) is the only one there.
            "ADBE Brightness & Contrast 2" => vec![(3, Value::Bool(true))],
            _ => Vec::new(),
        };
        Some(ClipEffect { info, def, always })
    });
    let own = own().iter().map(|of| ClipEffect {
        info: of.info.clone(),
        def: of.def().clone(),
        always: Vec::new(),
    });
    let mut all: Vec<_> = shared.chain(own).collect();
    all.sort_by(|a, b| (&a.info.category, &a.info.name).cmp(&(&b.info.category, &b.info.name)));
    all
}

/// The Chinese name of a category of Premiere's panel.
pub fn category_zh(category: &str) -> &'static str {
    match category {
        "Adjust" => "调整",
        "Blur & Sharpen" => "模糊与锐化",
        "Color Correction" => "颜色校正",
        "Distort" => "扭曲",
        "Generate" => "生成",
        "Image Control" => "图像控制",
        "Immersive Video" => "沉浸式视频",
        "Keying" => "键控",
        "Noise & Grain" => "杂色与颗粒",
        "Obsolete" => "过时",
        "Perspective" => "透视",
        "Stylize" => "风格化",
        "Time" => "时间",
        "Transform" => "变换",
        "Transition" => "过渡",
        "Utility" => "实用程序",
        _ => "其他",
    }
}

/// Those After Effects does not have, and those it has that Premiere draws otherwise: they keep
/// the `AE.` their name has in a Premiere project, After Effects' own is the one without.
pub fn own() -> &'static [Builtin] {
    static OWN: OnceLock<Vec<Builtin>> = OnceLock::new();
    OWN.get_or_init(|| {
        let own = Rule::ALL.into_iter().map(Rule::builtin);
        own.chain(blur::all()).collect()
    })
}

/// Compiles them ahead of the first.
pub fn prewarm(gpu: &Arc<GpuContext>, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    let rt = gpu::runtime(gpu);
    blur::prewarm(&rt, format)?;
    kernel(&rt, format).map(drop)
}

/// After Effects' match name; category and names in Premiere 26.
struct Shared(&'static str, &'static str, &'static str, &'static str);

#[rustfmt::skip]
const SHARED: [Shared; 57] = [
    Shared("ADBE Brightness & Contrast 2", "Color Correction", "Brightness & Contrast", "亮度和对比度"),
    Shared("ADBE Basic 3D", "Perspective", "Basic 3D", "基本 3D"),
    Shared("ADBE Block Dissolve", "Transition", "Block Dissolve", "块溶解"),
    Shared("ADBE Broadcast Colors", "Obsolete", "Broadcast Colors", "广播颜色"),
    Shared("ADBE Brush Strokes", "Stylize", "Brush Strokes", "画笔描边"),
    Shared("ADBE Cineon Converter", "Utility", "Cineon Converter", "Cineon 转换器"),
    Shared("ADBE Color Emboss", "Stylize", "Color Emboss", "彩色浮雕"),
    Shared("ADBE Color Balance (HLS)", "Obsolete", "Color Balance (HLS)", "颜色平衡 (HLS)"),
    Shared("ADBE Color Key", "Keying", "Color Key", "颜色键"),
    Shared("ADBE 4ColorGradient", "Generate", "4-Color Gradient", "四色渐变"),
    Shared("ADBE Corner Pin", "Distort", "Corner Pin", "边角定位"),
    Shared("ADBE DigitalVideoLimiter", "Color Correction", "Video Limiter", "视频限幅器"),
    Shared("ADBE Motion Blur", "Blur & Sharpen", "Directional Blur (Legacy)", "定向模糊（旧版）"),
    Shared("ADBE Drop Shadow", "Perspective", "Drop Shadow", "投影"),
    Shared("ADBE Echo", "Time", "Echo", "残影"),
    Shared("ADBE Fast Blur", "Obsolete", "Fast Blur", "快速模糊"),
    Shared("ADBE Reduce Interlace Flicker", "Blur & Sharpen", "Reduce Interlace Flicker", "减少交错闪烁"),
    Shared("ADBE Find Edges", "Stylize", "Find Edges", "查找边缘"),
    Shared("ADBE Gaussian Blur 2", "Blur & Sharpen", "Gaussian Blur (Legacy)", "高斯模糊（旧版）"),
    Shared("ADBE Gradient Wipe", "Transition", "Gradient Wipe", "渐变擦除"),
    Shared("ADBE Invert", "Image Control", "Invert", "反转"),
    Shared("ADBE Lens Flare", "Generate", "Lens Flare", "镜头光晕"),
    Shared("ADBE Lightning", "Generate", "Lightning", "闪电"),
    Shared("ADBE Linear Wipe", "Transition", "Linear Wipe (Legacy)", "线性擦除（旧版）"),
    Shared("ADBE Lumetri", "Color Correction", "Lumetri Color", "Lumetri 颜色"),
    Shared("ADBE Magnify", "Distort", "Magnify (Legacy)", "放大（旧版）"),
    Shared("ADBE Mirror", "Distort", "Mirror", "镜像"),
    Shared("ADBE Mosaic", "Stylize", "Mosaic (Legacy)", "马赛克（旧版）"),
    Shared("ADBE Noise2", "Noise & Grain", "Noise (Legacy)", "杂色（旧版）"),
    Shared("ADBE Offset", "Transform", "Offset", "偏移"),
    Shared("ADBE Posterize", "Stylize", "Posterize", "色调分离"),
    Shared("ADBE Posterize Time", "Time", "Posterize Time", "抽帧"),
    Shared("ADBE Ramp", "Generate", "Ramp", "渐变（旧版）"),
    Shared("ADBE OFMotionBlur", "Time", "Pixel Motion Blur", "像素运动模糊"),
    Shared("ADBE Rolling Shutter", "Distort", "Rolling Shutter Repair", "果冻效应修复"),
    Shared("ADBE Timewarp", "Time", "Timewarp", "时间扭曲"),
    Shared("ADBE Roughen Edges", "Stylize", "Roughen Edges", "毛边"),
    Shared("ADBE Sharpen", "Blur & Sharpen", "Sharpen", "锐化"),
    Shared("ADBE Spherize", "Distort", "Spherize", "球面化"),
    Shared("ADBE SubspaceStabilizer", "Distort", "Warp Stabilizer", "变形稳定器"),
    Shared("ADBE Strobe", "Stylize", "Strobe Light", "闪光灯"),
    Shared("ADBE Tint", "Color Correction", "Tint", "色调"),
    Shared("ADBE Geometry", "Transform", "Transform", "变换"),
    Shared("ADBE Turbulent Displace", "Distort", "Turbulent Displace", "湍流置换"),
    Shared("ADBE Twirl", "Distort", "Twirl", "旋转扭曲"),
    Shared("ADBE Unsharp Mask", "Blur & Sharpen", "Unsharp Mask", "钝化蒙版"),
    Shared("Mettle SkyBox Chromatic Aberrat", "Immersive Video", "VR Chromatic Aberrations", "VR 色差"),
    Shared("Mettle SkyBox Color Gradients", "Immersive Video", "VR Color Gradients", "VR 颜色渐变"),
    Shared("Mettle SkyBox Denoise", "Immersive Video", "VR De-Noise", "VR 降噪"),
    Shared("Mettle SkyBox Digital Glitch", "Immersive Video", "VR Digital Glitch", "VR 数字故障"),
    Shared("Mettle SkyBox Fractal Noise", "Immersive Video", "VR Fractal Noise", "VR 分形杂色"),
    Shared("Mettle SkyBox Blur", "Immersive Video", "VR Blur", "VR 模糊"),
    Shared("Mettle SkyBox Glow", "Immersive Video", "VR Glow", "VR 发光"),
    Shared("Mettle SkyBox Project 2D", "Immersive Video", "VR Plane to Sphere", "VR 平面到球面"),
    Shared("Mettle SkyBox Rotate Sphere", "Immersive Video", "VR Rotate Sphere", "VR 旋转球面"),
    Shared("Mettle SkyBox Sharpen", "Immersive Video", "VR Sharpen", "VR 锐化"),
    Shared("ADBE Wave Warp", "Distort", "Wave Warp", "波形变形"),
];

/// One of Premiere's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    Crop,
    HorizontalFlip,
    VerticalFlip,
    Replicate,
    EdgeFeather,
    BlackAndWhite,
    ProcAmp,
    AlphaAdjust,
    LumaKey,
    AscCdl,
    Levels,
    Gamma,
    ColorBalance,
    Extract,
    LinearWipe,
    /// (Whoever lays a sequence out does what it says; it changes no picture.)
    TrackMatte,
}

/// The shapes of the shader (`Clip` there).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Kind {
    Place,
    Repeat,
    Crop,
    Feather,
    Matrix,
    Cdl,
    Alpha,
    Luma,
    Levels,
    Extract,
    Wipe,
}

/// What the shader goes by: where a pixel comes from, and five times four numbers.
struct Told {
    kind: Kind,
    from: [f64; 4],
    numbers: [[f64; 4]; 4],
    more: [f64; 4],
}

impl Rule {
    const ALL: [Rule; 16] = [
        Rule::Crop,
        Rule::HorizontalFlip,
        Rule::VerticalFlip,
        Rule::Replicate,
        Rule::EdgeFeather,
        Rule::BlackAndWhite,
        Rule::ProcAmp,
        Rule::AlphaAdjust,
        Rule::LumaKey,
        Rule::AscCdl,
        Rule::Levels,
        Rule::Gamma,
        Rule::ColorBalance,
        Rule::Extract,
        Rule::LinearWipe,
        Rule::TrackMatte,
    ];

    fn builtin(self) -> Builtin {
        let percent = [0.0, 100.0];
        let share = |b: DefBuilder, id, name: &str, zh: &str, start| {
            b.slider(id, name, zh, start, percent, percent, 1, "percent")
        };
        let (b, id, zh) = match self {
            Rule::Crop => {
                let b = DefBuilder::new("ADBE AECrop", "Crop", "Transform");
                let b = share(b, 1, "Left", "左侧", 0.0);
                let b = share(b, 2, "Top", "顶部", 0.0);
                let b = share(b, 3, "Right", "右侧", 0.0);
                let b = share(b, 4, "Bottom", "底部", 0.0).checkbox(5, "Zoom", "缩放", false);
                let (all, some) = ([-30000.0, 30000.0], [-100.0, 100.0]);
                let b = b.slider(6, "Edge Feather", "羽化边缘", 0.0, all, some, 0, "none");
                (b, "crop", "裁剪")
            }
            Rule::HorizontalFlip => {
                let b = DefBuilder::new("ADBE Horizontal Flip", "Horizontal Flip", "Transform");
                (b, "horizontal-flip", "水平翻转")
            }
            Rule::VerticalFlip => {
                let b = DefBuilder::new("ADBE Vertical Flip", "Vertical Flip", "Transform");
                (b, "vertical-flip", "垂直翻转")
            }
            Rule::Replicate => {
                let b = DefBuilder::new("ADBE Replicate", "Replicate", "Stylize");
                let count = [2.0, 16.0];
                let b = b.slider(1, "Count", "计数", 2.0, count, count, 0, "none");
                (b, "replicate", "复制")
            }
            Rule::EdgeFeather => {
                let b = DefBuilder::new("ADBE Edge Feather", "Edge Feather", "Transform");
                let b = b.slider(1, "Amount", "数量", 4.0, percent, percent, 0, "none");
                (b, "edge-feather", "羽化边缘")
            }
            Rule::BlackAndWhite => {
                let b = DefBuilder::new("ADBE Black & White", "Black & White", "Image Control");
                (b, "black-white", "黑白")
            }
            Rule::ProcAmp => {
                let b = DefBuilder::new("ADBE ProcAmp", "ProcAmp", "Adjust");
                let (light, twice) = ([-100.0, 100.0], [0.0, 200.0]);
                let mut b = b
                    .slider(1, "Brightness", "亮度", 0.0, light, light, 1, "none")
                    .slider(2, "Contrast", "对比度", 100.0, twice, twice, 1, "none");
                let still = Some(Value::Float(0.0));
                b.push(3, "Hue", "色相", ParamKind::Angle, still);
                let b = b
                    .slider(4, "Saturation", "饱和度", 100.0, twice, twice, 1, "none")
                    .checkbox(5, "Split Screen", "拆分屏幕", false);
                let b = share(b, 6, "Split Percent", "拆分百分比", 50.0);
                (b, "procamp", "基本信号控制")
            }
            Rule::AlphaAdjust => {
                let b = DefBuilder::new("ADBE Alpha Adjust", "Alpha Adjust", "Keying");
                let b = share(b, 1, "Opacity", "不透明度", 100.0)
                    .checkbox(2, "Ignore Alpha", "忽略 Alpha", false)
                    .checkbox(3, "Invert Alpha", "反转 Alpha", false)
                    .checkbox(4, "Mask Only", "仅蒙版", false);
                (b, "alpha-adjust", "Alpha 调整")
            }
            Rule::LumaKey => {
                let b = DefBuilder::new("ADBE Legacy Key Luma", "Luma Key", "Keying");
                let b = share(b, 1, "Threshold", "阈值", 100.0);
                (share(b, 2, "Cutoff", "屏蔽度", 0.0), "luma-key", "亮度键")
            }
            Rule::AscCdl => {
                let mut b = DefBuilder::new("ADBE AEASCCDL", "ASC CDL", "Color Correction");
                let colors = [("Red", "红色"), ("Green", "绿色"), ("Blue", "蓝色")];
                let (some, any) = ([0.0, 10.0], [-10.0, 10.0]);
                for (i, (en, zh)) in colors.into_iter().enumerate() {
                    let id = 3 * i as u32;
                    let of = |what: &str, zh_what: &str| {
                        (format!("{en} {what}"), format!("{zh}{zh_what}"))
                    };
                    let (slope, slope_zh) = of("Slope", "斜率");
                    let (offset, offset_zh) = of("Offset", "偏移");
                    let (power, power_zh) = of("Power", "功率");
                    b = b
                        .slider(id + 1, &slope, &slope_zh, 1.0, some, some, 2, "none")
                        .slider(id + 2, &offset, &offset_zh, 0.0, any, any, 2, "none")
                        .slider(id + 3, &power, &power_zh, 1.0, some, some, 2, "none");
                }
                let b = b.slider(10, "Saturation", "饱和度", 1.0, some, some, 2, "none");
                (b, "asc-cdl", "ASC CDL")
            }
            // (These four are Premiere's older ones: a project numbers their parameters by where
            // they are, from 1.)
            Rule::Levels => {
                let mut b = DefBuilder::new("PR.ADBE Levels", "Levels", "Adjust");
                let (byte, gamma) = ([0.0, 255.0], [0.0, 1000.0]);
                for (i, of) in ["RGB", "R", "G", "B"].into_iter().enumerate() {
                    let id = 5 * i as u32;
                    let names = [
                        ("Black Input Level", "输入黑色阶", 0.0, byte),
                        ("White Input Level", "输入白色阶", 255.0, byte),
                        ("Black Output Level", "输出黑色阶", 0.0, byte),
                        ("White Output Level", "输出白色阶", 255.0, byte),
                        ("Gamma", "灰度系数", 100.0, gamma),
                    ];
                    for (k, (en, zh, start, some)) in names.into_iter().enumerate() {
                        let (en, zh) = (format!("({of}) {en}"), format!("({of}) {zh}"));
                        let id = id + k as u32 + 1;
                        b = b.slider(id, &en, &zh, start, some, some, 0, "none");
                    }
                }
                (b, "levels", "色阶")
            }
            Rule::LinearWipe => {
                let name = "Linear Wipe (Legacy)";
                let b = DefBuilder::new("AE.ADBE Linear Wipe", name, "Transition");
                let mut b = share(b, 1, "Transition Completion", "过渡完成", 0.0);
                let start = Some(Value::Float(90.0));
                b.push(2, "Wipe Angle", "擦除角度", ParamKind::Angle, start);
                let (far, some) = ([0.0, 32000.0], percent);
                let b = b.slider(3, "Feather", "羽化", 0.0, far, some, 1, "none");
                (b, "linear-wipe", "线性擦除（旧版）")
            }
            Rule::TrackMatte => {
                let name = "Track Matte Key";
                let b = DefBuilder::new("ADBE Legacy Key Track Matte", name, "Keying");
                // (A sequence says which tracks there are.)
                let tracks = (1..=16).map(|n| format!("Video {n}"));
                let tracks: Vec<String> = std::iter::once("None".into()).chain(tracks).collect();
                let tracks: Vec<&str> = tracks.iter().map(String::as_str).collect();
                let b = b
                    .popup(1, "Matte", "遮罩", 1, &tracks)
                    .popup(
                        2,
                        "Composite Using",
                        "合成方式",
                        1,
                        &["Matte Alpha", "Matte Luma"],
                    )
                    .checkbox(3, "Reverse", "反向", false);
                (b, "track-matte-key", "轨道遮罩键")
            }
            Rule::Gamma => {
                let name = "Gamma Correction";
                let b = DefBuilder::new("PR.ADBE Gamma Correction", name, "Image Control");
                let some = [1.0, 28.0];
                let b = b.slider(1, "Gamma", "灰度系数", 10.0, some, some, 0, "none");
                (b, "gamma-correction", "灰度系数校正")
            }
            Rule::ColorBalance => {
                let name = "Color Balance (RGB)";
                let mut b = DefBuilder::new("PR.ADBE Color Balance", name, "Image Control");
                let some = [0.0, 511.0];
                let colors = [("Red", "红色"), ("Green", "绿色"), ("Blue", "蓝色")];
                for (i, (en, zh)) in colors.into_iter().enumerate() {
                    b = b.slider(i as u32 + 1, en, zh, 255.0, some, some, 0, "none");
                }
                (b, "color-balance", "颜色平衡 (RGB)")
            }
            Rule::Extract => {
                let b = DefBuilder::new("PR.ADBE Extract", "Extract", "Adjust");
                let byte = [0.0, 255.0];
                let soft = [0.0, 100.0];
                let b = b
                    .slider(
                        1,
                        "Black Input Level",
                        "输入黑色阶",
                        64.0,
                        byte,
                        byte,
                        0,
                        "none",
                    )
                    .slider(
                        2,
                        "White Input Level",
                        "输入白色阶",
                        192.0,
                        byte,
                        byte,
                        0,
                        "none",
                    )
                    .slider(3, "Softness", "柔和度", 25.0, soft, soft, 0, "none")
                    .checkbox(4, "Invert", "反转", false);
                (b, "extract", "提取")
            }
        };
        let (def, names) = b.build();
        let id = format!("premiere/{id}");
        let effect = Arc::new(Own { def, rule: self });
        rust_builtin((effect, names), &id, zh, &["Premiere", "剪辑"])
    }

    /// For a layer of `size`, in its pixels.
    fn told(self, v: Params<'_>, size: [f64; 2]) -> Told {
        let [width, height] = size;
        let part = |id| v.f(id) / 100.0;
        let told = |kind, numbers| Told {
            kind,
            from: [1.0, 1.0, 0.0, 0.0],
            numbers,
            more: [0.0; 4],
        };
        let on = |yes| f64::from(u8::from(yes));
        let none = [0.0; 4];
        match self {
            Rule::HorizontalFlip => Told {
                from: [-1.0, 1.0, width, 0.0],
                ..told(Kind::Place, [none; 4])
            },
            Rule::VerticalFlip => Told {
                from: [1.0, -1.0, 0.0, height],
                ..told(Kind::Place, [none; 4])
            },
            Rule::Replicate => {
                let count = v.f(1).round().max(1.0);
                Told {
                    from: [count, count, 0.0, 0.0],
                    ..told(Kind::Repeat, [none; 4])
                }
            }
            Rule::Crop => {
                let left = (width * part(1)).round();
                let top = (height * part(2)).round();
                let right = (width * (1.0 - part(3))).round().max(left);
                let bottom = (height * (1.0 - part(4))).round().max(top);
                if v.b(5) && right > left && bottom > top {
                    let x = (right - left) / width;
                    let y = (bottom - top) / height;
                    return Told {
                        from: [x, y, left, top],
                        ..told(Kind::Place, [none; 4])
                    };
                }
                // Outwards where it is more than nothing, inwards where less.
                let feather = v.f(6) * v.p.scale;
                let how = [
                    feather.abs() + 1.0,
                    feather.max(0.0),
                    on(feather > 0.0),
                    0.0,
                ];
                told(Kind::Crop, [[left, top, right, bottom], how, none, none])
            }
            Rule::EdgeFeather => {
                // (Pixels, whatever the size of the frame.)
                let wide = (v.f(1) * 4.0 / 3.0 + 0.5) * v.p.scale;
                let first = [wide, 0.4 * v.p.scale, v.p.scale, 0.0];
                told(Kind::Feather, [none, first, none, none])
            }
            Rule::BlackAndWhite => {
                let y = [LUMA[0], LUMA[1], LUMA[2], 0.0];
                told(Kind::Matrix, [y, y, y, [f64::MAX, 0.0, 0.0, 0.0]])
            }
            Rule::ProcAmp => {
                let [r, g, b] = signal(part(2), part(4), v.f(3).to_radians());
                let light = part(1) * 256.0 / 255.0;
                let row = |[x, y, z]: [f64; 3]| [x, y, z, light];
                let split = if v.b(5) { width * part(6) } else { f64::MAX };
                told(
                    Kind::Matrix,
                    [row(r), row(g), row(b), [split, 0.0, 0.0, 0.0]],
                )
            }
            Rule::AscCdl => {
                let of = |i: u32| [v.f(i), v.f(i + 3), v.f(i + 6), 0.0];
                let [r, g, b, _] = of(1);
                told(Kind::Cdl, [[r, g, b, v.f(10)], of(2), of(3), none])
            }
            Rule::Levels => {
                // Red, green, blue and all of them, of one of the five.
                let of = |k: u32| [6, 11, 16, 1].map(|id| v.f(id + k));
                let part = |k| of(k).map(|v| v / 255.0);
                let (low, high, dark) = (part(0), part(1), part(2));
                let less = |a: [f64; 4], b: [f64; 4]| std::array::from_fn(|i| a[i] - b[i]);
                // (The other way round everything from the first on is white.)
                let times = less(high, low).map(|d: f64| 1.0 / d.max(1e-5));
                Told {
                    more: of(4).map(|v| 100.0 / v.max(0.1)),
                    ..told(Kind::Levels, [low, times, dark, less(part(3), dark)])
                }
            }
            Rule::LinearWipe => {
                let a = v.f(2).to_radians();
                let (x, y) = (a.sin(), -a.cos());
                let long = width * x.abs() + height * y.abs();
                let part = part(1).clamp(0.0, 1.0);
                // (Before it begins nothing of the layer is gone, at its end all of it.)
                let far = match part {
                    p if p <= 0.0 => -1e9,
                    p if p >= 1.0 => 1e9,
                    p => (p - 0.5) * long,
                };
                let soft = 0.13 * v.f(3).max(0.0) * v.p.scale;
                told(Kind::Wipe, [[x, y, far, soft], none, none, none])
            }
            Rule::TrackMatte => told(Kind::Place, [none; 4]),
            Rule::Gamma => {
                let power = [v.f(1) / 10.0, v.f(1) / 10.0, v.f(1) / 10.0, 0.0];
                told(Kind::Cdl, [[1.0; 4], none, power, none])
            }
            Rule::ColorBalance => {
                let [r, g, b] = [1, 2, 3].map(|id| v.f(id) / 255.0);
                let rows = [[r, 0.0, 0.0, 0.0], [0.0, g, 0.0, 0.0], [0.0, 0.0, b, 0.0]];
                let all = [f64::MAX, 0.0, 0.0, 0.0];
                told(Kind::Matrix, [rows[0], rows[1], rows[2], all])
            }
            Rule::Extract => {
                let soft = (v.f(3) / 255.0).max(1e-5);
                let how = [v.f(1) / 255.0, v.f(2) / 255.0, soft, on(v.b(4))];
                told(Kind::Extract, [how, none, none, none])
            }
            Rule::AlphaAdjust => {
                let how = [part(1), on(v.b(2)), on(v.b(3)), on(v.b(4))];
                told(Kind::Alpha, [how, none, none, none])
            }
            Rule::LumaKey => {
                // Clear below the cutoff; at it there is as much as it says, and from there more
                // evenly. With the two the other way round what is dark stays: all of it as far
                // from white as the cutoff, nothing nearer to it than the threshold.
                let (threshold, cutoff) = (part(1), part(2));
                let how = match threshold - cutoff {
                    d if d >= 0.0 => {
                        let slope = 1.0 / d.max(1e-3);
                        [slope, cutoff - cutoff * slope, cutoff, 0.0]
                    }
                    d => [1.0 / d, (threshold - 1.0) / d, 0.0, 0.0],
                };
                told(Kind::Luma, [how, none, none, none])
            }
        }
    }
}

const LUMA: [f64; 3] = [0.299, 0.587, 0.114];

/// Red, green and blue of a video signal with so much of its luma and of its colour, which is
/// turned by `hue`: rows over red, green and blue.
fn signal(luma: f64, colour: f64, hue: f64) -> [[f64; 3]; 3] {
    const BLUE: f64 = 0.564;
    const RED: f64 = 0.713;
    let (sin, cos) = hue.sin_cos();
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        let y = LUMA[i];
        let u = BLUE * (f64::from(u8::from(i == 2)) - y);
        let v = RED * (f64::from(u8::from(i == 0)) - y);
        let (u, v) = (colour * (u * cos - v * sin), colour * (v * cos + u * sin));
        let y = luma * y;
        let (r, b) = (y + v / RED, y + u / BLUE);
        let g = (y - LUMA[0] * r - LUMA[2] * b) / LUMA[1];
        [out[0][i], out[1][i], out[2][i]] = [r, g, b];
    }
    out
}

struct Own {
    def: EffectDef,
    rule: Rule,
}

fn kernel(rt: &Runtime, format: wgpu::TextureFormat) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from(LABEL),
        entry: Arc::from("main"),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: LABEL,
            wgsl: [crate::common::STORED, WGSL]
                .concat()
                .replace("WORKING_FORMAT", crate::blur::format_name(format)?),
            entry: "main",
            bindings: vec![
                (0, Binding::Uniform(UNIFORM)),
                (1, Binding::Texture),
                (2, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

impl TargetEffect for Own {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        in_texel_space(target, params, input, roi, |target, input, roi| {
            let layer = match params.layer_bounds.is_empty() {
                true => input.rect,
                false => image_grid::layer_rect(params),
            };
            let v = Params::new(&self.def, params);
            let told = self.rule.told(v, layer.size().map(f64::from));
            let rt = gpu::runtime(target.gpu());
            let kernel = kernel(&rt, target.format())?;
            let out = target.allocate(roi, 1.0)?;
            let rect = |r: IRect| [r.x0, r.y0, r.width() as i32, r.height() as i32];
            let mode = match input.alpha {
                ImageAlpha::Premultiplied => 0,
                ImageAlpha::Straight => 1,
                ImageAlpha::Opaque => 2,
            };
            let numbers: Vec<_> = (rect(layer).map(f64::from).iter())
                .chain(&told.from)
                .chain(told.numbers.as_flattened())
                .chain(&told.more)
                .map(|v| *v as f32)
                .collect();
            let mut w = UniformWriter::with_size(UNIFORM as usize);
            w.i32s(0, &rect(roi))
                .i32s(16, &rect(input.rect))
                .u32(32, input.origin[0])
                .u32(36, input.origin[1])
                .u32(48, mode)
                .u32(52, params.store() as u32)
                .u32(56, told.kind as u32)
                .f32s(64, &numbers);
            let offset = gpu::push_uniform(&rt, &w);
            let resources = [
                Resource::Uniform,
                Resource::View(&input.view),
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
        })
    }
}

impl Effect for Own {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn input_roi(&self, params: &EffectParams<'_>, roi: IRect) -> IRect {
        let moves = matches!(
            self.rule,
            Rule::Crop | Rule::HorizontalFlip | Rule::VerticalFlip | Rule::Replicate
        );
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
