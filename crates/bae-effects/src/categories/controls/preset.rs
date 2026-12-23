//! AE's preset controls: the parameter-only effects AE's animation presets
//! bring (Fade Master Control, Mask Fade Controls, Wiggle - position …).
//! AE defines them itself, so a preset names them by matchName only; no
//! menu lists them.
//!
//! These are the 46 AE's own presets use (the presets that use a
//! `Pseudo/ADBE …` one bring its definition along). English names, parameter
//! order and kinds, valid and slider ranges, decimals and defaults are those
//! of the plain-text `PresetEffects.xml` AE 26.2.1 has them from (the file
//! users add their own pseudo effects to). Chinese names, valid ranges and
//! defaults are what AE 26.2.1 zh_CN tells a script about each control on a
//! layer (`name`, `minValue`, `maxValue`, `value`); AE cuts names to 31
//! bytes, as [`ae_name`] does, which costs six "Wiggle Speed (wiggles/sec)"
//! their closing bracket. Both were compared with this table on 2026-12-23:
//! 109 parameters, no other difference.

use std::sync::Arc;

use bae_model::{EffectDef, EffectParamDef, ParamFlags, ParamKind, Value};

use super::Control;
use crate::{Builtin, rust_builtin};

/// A preset control.
struct C {
    match_name: &'static str,
    name: &'static str,
    zh: &'static str,
    params: &'static [P],
}

/// A parameter: name, Chinese name, kind and (numbers) default.
struct P(&'static str, &'static str, K, f64);

enum K {
    Slider {
        valid: (f64, f64),
        slider: (f64, f64),
        precision: u8,
        display: Display,
    },
    Angle,
    Checkbox,
    /// The default colour, 0–255.
    Color([f64; 3]),
    /// The default, a fraction of the layer.
    Point([f64; 2]),
}

enum Display {
    None,
    Percent,
}

const CONTROLS: &[C] = &[
    C {
        match_name: "ADBE CM Animated Shape 2",
        name: "Chaser Control",
        zh: "追踪控制",
        params: &[
            P(
                "Box Step Speed",
                "进行速度",
                K::Slider {
                    valid: (-10000.0, 10000.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                10.0,
            ),
            P("Size", "大小", K::Point([0.5, 0.5]), 0.0),
            P(
                "Spread",
                "扩展",
                K::Slider {
                    valid: (1.0, 1000.0),
                    slider: (1.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                10.0,
            ),
            P(
                "Elements",
                "元素",
                K::Slider {
                    valid: (1.0, 100.0),
                    slider: (1.0, 100.0),
                    precision: 0,
                    display: Display::None,
                },
                1.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM Animated Shape 3",
        name: "Animated Shape Control",
        zh: "动画形状控制",
        params: &[
            P(
                "Speed",
                "速度",
                K::Slider {
                    valid: (-10000.0, 10000.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                10.0,
            ),
            P("Random Seed", "随机植入", K::Angle, 0.0),
        ],
    },
    C {
        match_name: "ADBE CM Animated Shape Control",
        name: "Animated Shape Control",
        zh: "动画形状控制",
        params: &[
            P(
                "Speed",
                "速度",
                K::Slider {
                    valid: (-10000.0, 10000.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                10.0,
            ),
            P("Dimensions", "维度", K::Point([0.5, 0.5]), 0.0),
            P(
                "Rounding",
                "圆形",
                K::Slider {
                    valid: (-10000.0, 10000.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                0.0,
            ),
            P(
                "Spread",
                "扩展",
                K::Slider {
                    valid: (0.0, 10000.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                10.0,
            ),
            P("Random Seed", "随机植入", K::Angle, 0.0),
        ],
    },
    C {
        match_name: "ADBE CM AutoscrollHorizontal",
        name: "Autoscroll - horizontal",
        zh: "自动滚动 - 水平",
        params: &[P(
            "Speed (pixels/second)",
            "速度（像素/秒）",
            K::Slider {
                valid: (-10000.0, 10000.0),
                slider: (-1000.0, 1000.0),
                precision: 2,
                display: Display::None,
            },
            100.0,
        )],
    },
    C {
        match_name: "ADBE CM AutoscrollVertical",
        name: "Autoscroll - vertical",
        zh: "自动滚动 - 垂直",
        params: &[P(
            "Speed (pixels/second)",
            "速度（像素/秒）",
            K::Slider {
                valid: (-10000.0, 10000.0),
                slider: (-1000.0, 1000.0),
                precision: 2,
                display: Display::None,
            },
            -25.0,
        )],
    },
    C {
        match_name: "ADBE CM CrackedTiles",
        name: "Cracked Tiles",
        zh: "碎砖块拼贴",
        params: &[
            P(
                "Tile Cracking",
                "碎砖块拼贴",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                33.0,
            ),
            P(
                "Tiles Across",
                "横向拼贴",
                K::Slider {
                    valid: (2.0, 2000.0),
                    slider: (2.0, 200.0),
                    precision: 2,
                    display: Display::None,
                },
                50.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM CropEdges",
        name: "Crop Edges",
        zh: "裁切边缘",
        params: &[
            P(
                "Crop Amount (per edge)",
                "裁切量（每边缘）",
                K::Slider {
                    valid: (0.0, 50.0),
                    slider: (0.0, 50.0),
                    precision: 2,
                    display: Display::Percent,
                },
                5.0,
            ),
            P(
                "Feather",
                "羽化",
                K::Slider {
                    valid: (0.0, 1000.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                0.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM DissolveUnmelt",
        name: "Dissolve - unmelt",
        zh: "溶解 - 凝固",
        params: &[
            P(
                "Transition Completion",
                "过渡完成",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P(
                "Maximum Distortion",
                "最大扭曲",
                K::Slider {
                    valid: (-10000.0, 10000.0),
                    slider: (0.0, 5000.0),
                    precision: 2,
                    display: Display::None,
                },
                100.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM FadeInOutFrames",
        name: "Fade In+Out - frames",
        zh: "淡入淡出（帧）",
        params: &[
            P(
                "Fade In Duration (frames)",
                "淡入持续时间（帧）",
                K::Slider {
                    valid: (0.0, 1000.0),
                    slider: (0.0, 1000.0),
                    precision: 2,
                    display: Display::None,
                },
                15.0,
            ),
            P(
                "Fade Out Duration (frames)",
                "淡出持续时间（帧）",
                K::Slider {
                    valid: (0.0, 1000.0),
                    slider: (0.0, 1000.0),
                    precision: 2,
                    display: Display::None,
                },
                15.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM FadeInOutmsec",
        name: "Fade In+Out - msec",
        zh: "淡入淡出（毫秒）",
        params: &[
            P(
                "Fade In Duration (msec)",
                "淡入持续时间（毫秒）",
                K::Slider {
                    valid: (0.0, 30000.0),
                    slider: (0.0, 10000.0),
                    precision: 2,
                    display: Display::None,
                },
                500.0,
            ),
            P(
                "Fade Out Duration (msec)",
                "淡出持续时间（毫秒）",
                K::Slider {
                    valid: (0.0, 30000.0),
                    slider: (0.0, 10000.0),
                    precision: 2,
                    display: Display::None,
                },
                500.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM FlyToInset",
        name: "Fly to Inset",
        zh: "飞动嵌入",
        params: &[
            P(
                "Transition Completion",
                "过渡完成",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P(
                "Target Scale",
                "目标缩放比例",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                33.3,
            ),
            P("Target Position", "目标位置", K::Point([0.733, 0.267]), 0.0),
            P(
                "Frame Size",
                "帧大小",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 30.0),
                    precision: 2,
                    display: Display::None,
                },
                8.0,
            ),
            P(
                "Frame Color",
                "边框颜色",
                K::Color([229.0, 229.0, 229.0]),
                0.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM GridWipe",
        name: "Grid Wipe",
        zh: "网格擦除",
        params: &[
            P(
                "Transition Completion",
                "过渡完成",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P(
                "Cell Size",
                "单元格大小",
                K::Slider {
                    valid: (1.0, 2000.0),
                    slider: (1.0, 2000.0),
                    precision: 2,
                    display: Display::None,
                },
                20.0,
            ),
            P("Grid Angle", "网格角度", K::Angle, 0.0),
            P(
                "Feather",
                "羽化",
                K::Slider {
                    valid: (0.0, 1000.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                0.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM InsetVideoFramed",
        name: "Inset Video - framed",
        zh: "插入视频 - 加框",
        params: &[
            P(
                "Crop Amount",
                "裁切量",
                K::Slider {
                    valid: (0.0, 50.0),
                    slider: (0.0, 50.0),
                    precision: 2,
                    display: Display::Percent,
                },
                5.0,
            ),
            P(
                "Frame Size",
                "帧大小",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 30.0),
                    precision: 2,
                    display: Display::None,
                },
                8.0,
            ),
            P(
                "Frame Color",
                "边框颜色",
                K::Color([229.0, 229.0, 229.0]),
                0.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM InsetVideoTorn",
        name: "Inset Video - torn edges",
        zh: "插入视频 - 撕边",
        params: &[P(
            "Crop Amount",
            "裁切量",
            K::Slider {
                valid: (0.0, 50.0),
                slider: (0.0, 50.0),
                precision: 2,
                display: Display::Percent,
            },
            5.0,
        )],
    },
    C {
        match_name: "ADBE CM LightLeaksMarkers",
        name: "Light Leaks - layer markers",
        zh: "漏光 - 图层标记",
        params: &[P(
            "Flash Width (msec)",
            "闪烁宽度（毫秒）",
            K::Slider {
                valid: (1.0, 10000.0),
                slider: (1.0, 1000.0),
                precision: 2,
                display: Display::None,
            },
            200.0,
        )],
    },
    C {
        match_name: "ADBE CM LightLeaksRandom",
        name: "Light Leaks - random",
        zh: "漏光 - 随机",
        params: &[
            P(
                "Chance of Flashing",
                "闪烁频率",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                100.0,
            ),
            P(
                "Flash Nervousness",
                "不稳定闪烁",
                K::Slider {
                    valid: (1.0, 10000.0),
                    slider: (1.0, 500.0),
                    precision: 2,
                    display: Display::None,
                },
                50.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM MoodLightAmorph",
        name: "Mood Lighting - amorphous",
        zh: "情绪照明 - 无定形",
        params: &[
            P(
                "Evolution Speed",
                "展开速度",
                K::Slider {
                    valid: (-1000.0, 1000.0),
                    slider: (-500.0, 500.0),
                    precision: 2,
                    display: Display::None,
                },
                150.0,
            ),
            P(
                "Cloud Size",
                "云大小",
                K::Slider {
                    valid: (1.0, 5000.0),
                    slider: (10.0, 500.0),
                    precision: 2,
                    display: Display::None,
                },
                75.0,
            ),
            P(
                "Intensity",
                "强度",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM MoodLightDigital",
        name: "Mood Lighting - digital",
        zh: "情绪照明 - 数字化",
        params: &[
            P(
                "Evolution Speed",
                "展开速度",
                K::Slider {
                    valid: (-1000.0, 1000.0),
                    slider: (-500.0, 500.0),
                    precision: 2,
                    display: Display::None,
                },
                100.0,
            ),
            P(
                "Block Size",
                "块大小",
                K::Slider {
                    valid: (1.0, 5000.0),
                    slider: (20.0, 1000.0),
                    precision: 2,
                    display: Display::None,
                },
                250.0,
            ),
            P(
                "Intensity",
                "强度",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                75.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM MoodLightStreaks",
        name: "Mood Lighting - streaks",
        zh: "情绪照明 - 窄条光线",
        params: &[
            P(
                "Evolution Speed",
                "展开速度",
                K::Slider {
                    valid: (-1000.0, 1000.0),
                    slider: (-500.0, 500.0),
                    precision: 2,
                    display: Display::None,
                },
                200.0,
            ),
            P(
                "Streak Width",
                "条宽度",
                K::Slider {
                    valid: (1.0, 1000.0),
                    slider: (10.0, 500.0),
                    precision: 2,
                    display: Display::None,
                },
                75.0,
            ),
            P(
                "Intensity",
                "强度",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                75.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM OpacityFlashMarkers",
        name: "Opacity Flash - layer markers",
        zh: "不透明闪烁 - 图层标记",
        params: &[P(
            "Flash Width (msec)",
            "闪烁宽度（毫秒）",
            K::Slider {
                valid: (1.0, 10000.0),
                slider: (1.0, 2000.0),
                precision: 2,
                display: Display::None,
            },
            500.0,
        )],
    },
    C {
        match_name: "ADBE CM OpacityFlashRandom",
        name: "Opacity Flash - random",
        zh: "不透明闪烁 - 随机",
        params: &[
            P(
                "Chance of Flashing",
                "闪烁频率",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P(
                "Flash Nervousness",
                "不稳定闪烁",
                K::Slider {
                    valid: (1.0, 10000.0),
                    slider: (1.0, 500.0),
                    precision: 2,
                    display: Display::None,
                },
                50.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM ScaleBounceMarkers",
        name: "Scale Bounce - layer markers",
        zh: "缩放回弹 - 图层标记",
        params: &[
            P(
                "Bounce Duration (msec)",
                "回弹持续时间（毫秒）",
                K::Slider {
                    valid: (1.0, 10000.0),
                    slider: (1.0, 2000.0),
                    precision: 2,
                    display: Display::None,
                },
                500.0,
            ),
            P(
                "Target Scale Change",
                "目标缩放比例更改",
                K::Slider {
                    valid: (0.0, 10000.0),
                    slider: (0.0, 1000.0),
                    precision: 2,
                    display: Display::Percent,
                },
                200.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM ScaleBounceRandom",
        name: "Scale Bounce - random",
        zh: "缩放回弹 - 随机",
        params: &[
            P(
                "Chance of Bouncing",
                "跳跃频率",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P(
                "Bounce Nervousness",
                "不稳定回弹",
                K::Slider {
                    valid: (1.0, 10000.0),
                    slider: (1.0, 500.0),
                    precision: 2,
                    display: Display::None,
                },
                50.0,
            ),
            P(
                "Target Scale Change",
                "目标缩放比例更改",
                K::Slider {
                    valid: (0.0, 10000.0),
                    slider: (0.0, 1000.0),
                    precision: 2,
                    display: Display::Percent,
                },
                200.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM Spin",
        name: "Rotate Over Time",
        zh: "随时间旋转",
        params: &[P(
            "Rotation (degrees/second)",
            "旋转（度/秒）",
            K::Angle,
            10.0,
        )],
    },
    C {
        match_name: "ADBE CM Throw",
        name: "Drift Over Time",
        zh: "随时间漂移",
        params: &[
            P("Direction", "方向", K::Angle, 135.0),
            P(
                "Speed (pixels/second)",
                "速度（像素/秒）",
                K::Slider {
                    valid: (-10000.0, 10000.0),
                    slider: (-1000.0, 1000.0),
                    precision: 2,
                    display: Display::None,
                },
                50.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM TransCard",
        name: "Card Wipe Master Control",
        zh: "卡片擦除主控",
        params: &[
            P(
                "Transition Completion",
                "过渡完成",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P("reverse direction", "反转方向", K::Checkbox, 0.0),
        ],
    },
    C {
        match_name: "ADBE CM TransDissolve",
        name: "Dissolve Master Control",
        zh: "溶解主控",
        params: &[P(
            "Transition Completion",
            "过渡完成",
            K::Slider {
                valid: (0.0, 100.0),
                slider: (0.0, 100.0),
                precision: 2,
                display: Display::Percent,
            },
            50.0,
        )],
    },
    C {
        match_name: "ADBE CM TransFade",
        name: "Fade Master Control",
        zh: "淡入淡出主控",
        params: &[P(
            "Transition Completion",
            "过渡完成",
            K::Slider {
                valid: (0.0, 100.0),
                slider: (0.0, 100.0),
                precision: 2,
                display: Display::Percent,
            },
            50.0,
        )],
    },
    C {
        match_name: "ADBE CM TransFadeMask",
        name: "Mask Fade Controls",
        zh: "蒙版淡化控制",
        params: &[
            P(
                "Transition Completion",
                "过渡完成",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P(
                "Feather",
                "羽化",
                K::Slider {
                    valid: (0.0, 1000.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                0.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM TransSlide",
        name: "Slide Master Control",
        zh: "滑动主控",
        params: &[
            P(
                "Transition Completion",
                "过渡完成",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P("reverse direction", "反转方向", K::Checkbox, 0.0),
        ],
    },
    C {
        match_name: "ADBE CM TransStretch",
        name: "Stretch Master Control",
        zh: "伸缩主控",
        params: &[P(
            "Transition Completion",
            "过渡完成",
            K::Slider {
                valid: (0.0, 100.0),
                slider: (0.0, 100.0),
                precision: 2,
                display: Display::Percent,
            },
            50.0,
        )],
    },
    C {
        match_name: "ADBE CM TransWipe",
        name: "Wipe Master Control",
        zh: "擦除主控",
        params: &[P(
            "Transition Completion",
            "过渡完成",
            K::Slider {
                valid: (0.0, 100.0),
                slider: (0.0, 100.0),
                precision: 2,
                display: Display::Percent,
            },
            50.0,
        )],
    },
    C {
        match_name: "ADBE CM WiggleGelatin",
        name: "Wiggle - gelatin",
        zh: "摆动 - 凝结",
        params: &[
            P(
                "Wiggle Speed (wigs/sec)",
                "摆动速度（摆动次数/秒）",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                1.0,
            ),
            P(
                "Wiggle Amount",
                "摆动量",
                K::Slider {
                    valid: (0.0, 70.0),
                    slider: (0.0, 70.0),
                    precision: 2,
                    display: Display::None,
                },
                20.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM WigglePosition",
        name: "Wiggle - position",
        zh: "摆动 - 位置",
        params: &[
            P(
                "Wiggle Speed (wigs/sec)",
                "摆动速度（摆动次数/秒）",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                1.0,
            ),
            P(
                "Wiggle Amount (pixels)",
                "摆动量（像素）",
                K::Slider {
                    valid: (0.0, 10000.0),
                    slider: (0.0, 500.0),
                    precision: 2,
                    display: Display::None,
                },
                50.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM WiggleRotation",
        name: "Wiggle - rotation",
        zh: "摆动 - 旋转",
        params: &[
            P(
                "Wiggle Speed (wigs/sec)",
                "摆动速度（摆动次数/秒）",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                1.0,
            ),
            P("Wiggle Amount (degrees)", "摆动量（度）", K::Angle, 30.0),
        ],
    },
    C {
        match_name: "ADBE CM WiggleScale",
        name: "Wiggle - scale",
        zh: "摆动 - 缩放",
        params: &[
            P(
                "Wiggle Speed (wigs/sec)",
                "摆动速度（摆动次数/秒）",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                1.0,
            ),
            P(
                "Wiggle Amount",
                "摆动量",
                K::Slider {
                    valid: (0.0, 10000.0),
                    slider: (0.0, 1000.0),
                    precision: 2,
                    display: Display::Percent,
                },
                10.0,
            ),
            P(
                "Wiggle Width Separately?",
                "个别摆动宽度？",
                K::Checkbox,
                0.0,
            ),
            P(
                "Wiggle Width",
                "摆动宽度",
                K::Slider {
                    valid: (0.0, 10000.0),
                    slider: (0.0, 1000.0),
                    precision: 2,
                    display: Display::Percent,
                },
                10.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM WiggleShear",
        name: "Wiggle - shear",
        zh: "摆动 - 修剪",
        params: &[
            P(
                "Wiggle Speed (wigs/sec)",
                "摆动速度（摆动次数/秒）",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                1.0,
            ),
            P(
                "Wiggle Amount",
                "摆动量",
                K::Slider {
                    valid: (0.0, 70.0),
                    slider: (0.0, 70.0),
                    precision: 2,
                    display: Display::None,
                },
                20.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM Wigglerama",
        name: "Wigglerama",
        zh: "摆动的罗摩",
        params: &[
            P(
                "Wiggle Speed (wigs/sec)",
                "摆动速度（摆动次数/秒）",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::None,
                },
                1.0,
            ),
            P(
                "Wiggle Nervousness",
                "不稳定摆动",
                K::Slider {
                    valid: (1.0, 20.0),
                    slider: (1.0, 20.0),
                    precision: 2,
                    display: Display::None,
                },
                1.0,
            ),
            P(
                "Wiggle Position (pixels)",
                "摆动位置（像素）",
                K::Slider {
                    valid: (0.0, 10000.0),
                    slider: (0.0, 500.0),
                    precision: 2,
                    display: Display::None,
                },
                25.0,
            ),
            P(
                "Wiggle Rotation (degrees)",
                "摆动旋转（度）",
                K::Angle,
                30.0,
            ),
            P(
                "Wiggle Scale",
                "摆动缩放",
                K::Slider {
                    valid: (0.0, 10000.0),
                    slider: (0.0, 1000.0),
                    precision: 2,
                    display: Display::Percent,
                },
                15.0,
            ),
            P(
                "Wiggle Width Separately?",
                "个别摆动宽度？",
                K::Checkbox,
                0.0,
            ),
            P(
                "Wiggle Width",
                "摆动宽度",
                K::Slider {
                    valid: (0.0, 10000.0),
                    slider: (0.0, 1000.0),
                    precision: 2,
                    display: Display::Percent,
                },
                10.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM Zoom2DSpin",
        name: "Zoom - 2D spin",
        zh: "缩放 - 2D 旋转",
        params: &[
            P(
                "Transition Completion",
                "过渡完成",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P("Spin Amount", "旋转量", K::Angle, 180.0),
        ],
    },
    C {
        match_name: "ADBE CM Zoom3DTumble",
        name: "Zoom - 3D tumble",
        zh: "缩放 - 3D 翻滚",
        params: &[
            P(
                "Transition Completion",
                "过渡完成",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P("X tumble", "X 翻滚", K::Angle, 60.0),
            P("Y tumble", "Y 翻滚", K::Angle, 360.0),
        ],
    },
    C {
        match_name: "ADBE CM ZoomBubble",
        name: "Zoom - bubble",
        zh: "缩放 - 气泡",
        params: &[P(
            "Transition Completion",
            "过渡完成",
            K::Slider {
                valid: (0.0, 100.0),
                slider: (0.0, 100.0),
                precision: 2,
                display: Display::Percent,
            },
            50.0,
        )],
    },
    C {
        match_name: "ADBE CM ZoomSpiral",
        name: "Zoom - spiral",
        zh: "缩放 - 螺旋",
        params: &[
            P(
                "Transition Completion",
                "过渡完成",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P(
                "Spiral Size (pixels)",
                "螺旋大小（像素）",
                K::Slider {
                    valid: (0.0, 2000.0),
                    slider: (0.0, 2000.0),
                    precision: 2,
                    display: Display::None,
                },
                200.0,
            ),
            P(
                "Spiral Start Angle (degrees)",
                "螺旋起始角度（度）",
                K::Angle,
                -360.0,
            ),
            P(
                "Spiral End Angle (degrees)",
                "螺线结束角度（度）",
                K::Angle,
                0.0,
            ),
        ],
    },
    C {
        match_name: "ADBE CM ZoomWobble",
        name: "Zoom - wobble",
        zh: "缩放 - 摇摆",
        params: &[
            P(
                "Transition Completion",
                "过渡完成",
                K::Slider {
                    valid: (0.0, 100.0),
                    slider: (0.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                50.0,
            ),
            P("Wobble Amount", "摇摆量", K::Angle, 60.0),
        ],
    },
    C {
        match_name: "ADBE Sample Image",
        name: "Sample Image",
        zh: "采样图像",
        params: &[
            P("Center", "中心", K::Point([0.5, 0.5]), 0.0),
            P(
                "Radius",
                "半径",
                K::Slider {
                    valid: (0.01, 10000.0),
                    slider: (0.01, 2048.0),
                    precision: 2,
                    display: Display::None,
                },
                0.5,
            ),
            P(
                "Sampled Color Output",
                "颜色采样结果",
                K::Color([128.0, 128.0, 128.0]),
                0.0,
            ),
        ],
    },
    C {
        match_name: "ADBE Separate XYZ Position",
        name: "Separate XYZ Position",
        zh: "分离 XYZ 位置",
        params: &[
            P(
                "X Position",
                "X 位置",
                K::Slider {
                    valid: (-30000.0, 30000.0),
                    slider: (-1000.0, 1000.0),
                    precision: 2,
                    display: Display::None,
                },
                0.0,
            ),
            P(
                "Y Position",
                "Y 位置",
                K::Slider {
                    valid: (-30000.0, 30000.0),
                    slider: (-1000.0, 1000.0),
                    precision: 2,
                    display: Display::None,
                },
                0.0,
            ),
            P(
                "Z Position",
                "Z 位置",
                K::Slider {
                    valid: (-30000.0, 30000.0),
                    slider: (-1000.0, 1000.0),
                    precision: 2,
                    display: Display::None,
                },
                0.0,
            ),
        ],
    },
    C {
        match_name: "ADBE Separate XYZ Scale",
        name: "Separate XYZ Scale",
        zh: "分离 XYZ 比例",
        params: &[
            P(
                "X Scale",
                "X 轴缩放",
                K::Slider {
                    valid: (-1000000.0, 1000000.0),
                    slider: (-100.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                100.0,
            ),
            P(
                "Y Scale",
                "Y 轴缩放",
                K::Slider {
                    valid: (-1000000.0, 1000000.0),
                    slider: (-100.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                100.0,
            ),
            P(
                "Z Scale",
                "Z 轴缩放",
                K::Slider {
                    valid: (-1000000.0, 1000000.0),
                    slider: (-100.0, 100.0),
                    precision: 2,
                    display: Display::Percent,
                },
                100.0,
            ),
        ],
    },
];

pub(crate) fn builtins() -> Vec<Builtin> {
    CONTROLS.iter().map(builtin).collect()
}

/// Whether `match_name` is one of AE's preset controls: effects only
/// animation presets bring, which no effect list shows.
pub fn is_preset_control(match_name: &str) -> bool {
    CONTROLS.iter().any(|c| c.match_name == match_name)
}

fn builtin(c: &C) -> Builtin {
    let mut zh = Vec::new();
    let params = c
        .params
        .iter()
        .zip(1..)
        .map(|(P(name, name_zh, kind, default), id)| {
            zh.push((id, ae_name(name_zh)));
            let (kind, default, relative) = match kind {
                K::Slider {
                    valid,
                    slider,
                    precision,
                    display,
                } => (
                    ParamKind::Slider {
                        valid_min: valid.0,
                        valid_max: valid.1,
                        slider_min: slider.0,
                        slider_max: slider.1,
                        precision: *precision,
                        integer: false,
                        display: match display {
                            Display::None => "none",
                            Display::Percent => "percent",
                        }
                        .into(),
                    },
                    // AE keeps defaults as 32-bit floats (33.3 reads 33.299999).
                    Value::Float(f64::from(*default as f32)),
                    false,
                ),
                K::Angle => (
                    ParamKind::Angle,
                    Value::Float(f64::from(*default as f32)),
                    false,
                ),
                K::Checkbox => (ParamKind::Checkbox, Value::Bool(*default != 0.0), false),
                K::Color(rgb) => (
                    ParamKind::Color,
                    Value::Color([rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0, 1.0]),
                    false,
                ),
                K::Point(at) => (ParamKind::Point, Value::Vec2(at.map(percent)), true),
            };
            EffectParamDef {
                id,
                name: ae_name(name),
                match_name: Some(format!("{}-{id:04}", c.match_name)),
                kind,
                default: Some(default),
                flags: ParamFlags {
                    relative_default: relative,
                    ..ParamFlags::default()
                },
            }
        })
        .collect();
    let effect = Control(EffectDef {
        match_name: c.match_name.into(),
        name: c.name.into(),
        category: String::new(),
        plugin: None,
        params,
        thread_safe: true,
        gpu: false,
    });
    let slug = format!(
        "preset-{}",
        c.match_name
            .trim_start_matches("ADBE ")
            .to_lowercase()
            .replace(' ', "-")
    );
    rust_builtin(
        (Arc::new(effect), zh),
        &slug,
        c.zh,
        &["preset", c.name, c.zh],
    )
}

/// A parameter name as AE keeps it: at most 31 bytes of UTF-8 (the SDK's
/// limit; "摆动速度（摆动次数/秒）" loses its closing parenthesis).
fn ae_name(name: &str) -> String {
    let mut end = name.len().min(31);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_owned()
}

/// A point default as AE keeps it: a 16.16 fixed-point percentage.
fn percent(fraction: f64) -> f64 {
    (fraction * 100.0 * 65536.0).round() / 65536.0 / 100.0
}
