use bae_model::{EffectDef, ParamKind, Value};

use crate::catalog::DefBuilder;

type Labels = Vec<(u32, String)>;

pub(super) fn fractal_noise() -> (EffectDef, Labels) {
    let mut b = noise("ADBE Fractal Noise", "Fractal Noise", 31);
    b.push(19, "Sub Rotation", "子旋转", ParamKind::Angle, ZERO);
    point(&mut b, 20, "Sub Offset", "子位移", [0.0, 0.0]);
    b = b.checkbox(21, "Center Subscale", "中心辅助比例", false);
    b.push(22, "", "", ParamKind::GroupEnd, None);
    b.push(23, "Evolution", "演化", ParamKind::Angle, ZERO);
    group(&mut b, 24, "Evolution Options", "演化选项");
    b = b.checkbox(25, "Cycle Evolution", "循环演化", false);
    b = number(
        b,
        26,
        "Cycle (in Revolutions)",
        "循环（旋转次数）",
        1.0,
        [1.0, 88.0],
    );
    b = b.int(27, "Random Seed", "随机植入", 0, [0, 100_000]);
    b.push(28, "", "", ParamKind::GroupEnd, None);
    blending(b, 29, 30).build()
}

pub(super) fn turbulent_noise() -> (EffectDef, Labels) {
    let mut b = noise("ADBE AIF Perlin Noise 3D", "Turbulent Noise", 27);
    b.push(19, "", "", ParamKind::GroupEnd, None);
    b.push(20, "Evolution", "演化", ParamKind::Angle, ZERO);
    group(&mut b, 21, "Evolution Options", "演化选项");
    b = number(b, 22, "Turbulence Factor", "湍流因素", 1.5, [1.0, 4.0]);
    b = b.int(23, "Random Seed", "随机植入", 0, [0, 100_000]);
    b.push(24, "", "", ParamKind::GroupEnd, None);
    blending(b, 25, 26).build()
}

const ZERO: Option<Value> = Some(Value::Float(0.0));

/// What both have, up to Sub Scaling (inside the open Sub Settings group).
fn noise(match_name: &str, name: &str, perspective_offset: u32) -> DefBuilder {
    let mut b = DefBuilder::new(match_name, name, "Noise & Grain");
    b = b.popup(
        1,
        "Fractal Type",
        "分形类型",
        1,
        &[
            "Basic",
            "(-",
            "Turbulent Smooth",
            "Turbulent Basic",
            "Turbulent Sharp",
            "(-",
            "Dynamic",
            "Dynamic Progressive",
            "Dynamic Twist",
            "(-",
            "Max",
            "Smeary",
            "Swirly",
            "Rocky",
            "Cloudy",
            "Terrain",
            "Subscale",
            "Small Bumps",
            "Strings",
            "Threads",
        ],
    );
    b = b.popup(
        2,
        "Noise Type",
        "杂色类型",
        3,
        &["Block", "Linear", "Soft Linear", "Spline"],
    );
    b = b.checkbox(3, "Invert", "反转", false);
    b = number(b, 4, "Contrast", "对比度", 100.0, [0.0, 10_000.0]);
    b = number(b, 5, "Brightness", "亮度", 0.0, [-10_000.0, 10_000.0]);
    b = b.popup(
        6,
        "Overflow",
        "溢出",
        4,
        &["Clip", "Soft Clamp", "Wrap Back", "Allow HDR Results"],
    );
    group(&mut b, 7, "Transform", "变换");
    b.push(8, "Rotation", "旋转", ParamKind::Angle, ZERO);
    b = b.checkbox(9, "Uniform Scaling", "统一缩放", true);
    b = number(b, 10, "Scale", "缩放", 100.0, [1.0, 10_000.0]);
    b = number(b, 11, "Scale Width", "缩放宽度", 100.0, [1.0, 10_000.0]);
    b = number(b, 12, "Scale Height", "缩放高度", 100.0, [1.0, 10_000.0]);
    point(&mut b, 13, "Offset Turbulence", "偏移（湍流）", [0.5, 0.5]);
    b = b.checkbox(perspective_offset, "Perspective Offset", "透视位移", false);
    b.push(14, "", "", ParamKind::GroupEnd, None);
    b = number(b, 15, "Complexity", "复杂度", 6.0, [1.0, 20.0]);
    group(&mut b, 16, "Sub Settings", "子设置");
    b = number(
        b,
        17,
        "Sub Influence (%)",
        "子影响 (%)",
        70.0,
        [1.5e-5, 10_000.0],
    );
    number(b, 18, "Sub Scaling", "子缩放", 56.0, [10.0, 10_000.0])
}

fn blending(b: DefBuilder, opacity: u32, mode: u32) -> DefBuilder {
    number(b, opacity, "Opacity", "不透明度", 100.0, [0.0, 100.0]).popup(
        mode,
        "Blending Mode",
        "混合模式",
        2,
        &[
            "None",
            "Normal",
            "(-",
            "Add",
            "Multiply",
            "Screen",
            "Overlay",
            "Soft Light",
            "Hard Light",
            "(-",
            "Color Dodge",
            "Color Burn",
            "(-",
            "Darken",
            "Lighten",
            "Difference",
            "Exclusion",
            "(-",
            "Hue",
            "Saturation",
            "Luminosity",
        ],
    )
}

fn number(b: DefBuilder, id: u32, name: &str, zh: &str, v: f64, range: [f64; 2]) -> DefBuilder {
    b.slider(id, name, zh, v, range, range, 2, "none")
}

fn group(b: &mut DefBuilder, id: u32, name: &str, zh: &str) {
    b.push(id, name, zh, ParamKind::GroupStart, None);
}

/// A point whose default is a fraction of the layer.
fn point(b: &mut DefBuilder, id: u32, name: &str, zh: &str, at: [f64; 2]) {
    b.push(id, name, zh, ParamKind::Point, Some(Value::Vec2(at)));
    b.relative_last();
}

pub(crate) fn options_zh(match_name: &str, param: u32) -> Option<&'static [&'static str]> {
    let blending = match match_name {
        "ADBE Fractal Noise" => 30,
        "ADBE AIF Perlin Noise 3D" => 26,
        _ => return None,
    };
    Some(match param {
        1 => &[
            "基本",
            "(-",
            "湍流平滑",
            "湍流基本",
            "湍流锐化",
            "(-",
            "动态",
            "动态渐进",
            "动态扭转",
            "(-",
            "最大值",
            "脏污",
            "涡旋",
            "岩石",
            "阴天",
            "地形",
            "辅助比例",
            "小凹凸",
            "字符串",
            "线程",
        ],
        2 => &["块", "线性", "柔和线性", "样条"],
        6 => &["剪切", "柔和固定", "反绕", "允许 HDR 结果"],
        id if id == blending => &[
            "无",
            "正常",
            "(-",
            "相加",
            "相乘",
            "滤色",
            "叠加",
            "柔光",
            "强光",
            "(-",
            "颜色减淡",
            "颜色加深",
            "(-",
            "变暗",
            "变亮",
            "差值",
            "排除",
            "(-",
            "色相",
            "饱和度",
            "发光度",
        ],
        _ => return None,
    })
}
