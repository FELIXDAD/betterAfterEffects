mod cc;
mod deflicker;
mod three_way;

use super::packages;
use crate::Registry;
use crate::effects::color::arbitrary_map;
use crate::{effects, rust_builtin};
use std::sync::Arc;

pub(crate) mod ocio;

pub(crate) fn register(registry: &mut Registry) {
    cc::register(registry);
    three_way::register(registry);
    registry.native(deflicker::prewarm, [deflicker::builtin()]);
    registry.native(arbitrary_map::prewarm, [arbitrary_map::builtin()]);
    super::packages(
        registry,
        &[embedded!("color", ["shaders/cc_color_neutralizer.wgsl"])],
    );
    registry.effects.extend(ocio::entries());
    packages(
        registry,
        &[
            embedded!(
                "color-finishing",
                ["shaders/cc_color_offset.wgsl", "shaders/cc_kernel.wgsl"]
            ),
            embedded!("black-white", ["shaders/black_white.wgsl"]),
            embedded!(
                "brightness-contrast",
                [
                    "shaders/brightness_contrast.wgsl",
                    "shaders/brightness_contrast_legacy.wgsl"
                ]
            ),
            embedded!(
                "color-adjustments",
                [
                    "shaders/channel_mixer.wgsl",
                    "shaders/change_color.wgsl",
                    "shaders/change_to_color.wgsl",
                    "shaders/color_balance_hls.wgsl",
                    "shaders/hls.wgsl"
                ]
            ),
            embedded!(
                "color-balance",
                [
                    "shaders/color_balance.wgsl",
                    "shaders/color_balance_legacy.wgsl"
                ]
            ),
            embedded!(
                "color-selection",
                [
                    "shaders/gamma_pedestal_gain.wgsl",
                    "shaders/leave_color.wgsl",
                    "shaders/broadcast_colors.wgsl",
                    "shaders/selective_color.wgsl",
                    "shaders/video_limiter.wgsl",
                    "shaders/signal_limit.wgsl"
                ]
            ),
            embedded!("exposure", ["shaders/exposure.wgsl"]),
            embedded!("photo-filter", ["shaders/photo_filter.wgsl"]),
            embedded!("pro-levels", ["shaders/pro_levels.wgsl"]),
            embedded!("tint", ["shaders/tint.wgsl"]),
            embedded!(
                "tritone",
                [
                    "shaders/tritone.wgsl",
                    "shaders/cc_toner.wgsl",
                    "shaders/tone_ramp.wgsl"
                ]
            ),
            embedded!("vibrance", ["shaders/vibrance.wgsl"]),
        ],
    );
    registry.native(effects::color::prewarm, effects::color::auto::builtins());
    registry.native(
        effects::color::prewarm,
        [effects::color::colorama::builtin()],
    );
    registry.native(
        effects::color::lumetri::prewarm,
        [effects::color::lumetri::builtin()],
    );
    let (curves, zh) = effects::color::Curves::new();
    registry.native(
        effects::color::prewarm,
        [rust_builtin(
            (Arc::new(curves), zh),
            "curves",
            "曲线",
            &["curve", "曲线"],
        )],
    );
    let (levels, zh) = effects::color::Levels::new();
    registry.native(
        effects::color::prewarm,
        [rust_builtin(
            (Arc::new(levels), zh),
            "levels",
            "色阶",
            &[
                "levels",
                "gamma",
                "input",
                "output",
                "black point",
                "white point",
                "色阶",
                "灰度系数",
                "输入",
                "输出",
                "黑场",
                "白场",
            ],
        )],
    );
    let (hue_saturation, zh) = effects::color::HueSaturation::new();
    registry.native(
        effects::color::prewarm,
        [rust_builtin(
            (Arc::new(hue_saturation), zh),
            "hue-saturation",
            "色相/饱和度",
            &[
                "hue",
                "saturation",
                "lightness",
                "colorize",
                "desaturate",
                "色相",
                "饱和度",
                "亮度",
                "着色",
                "去色",
            ],
        )],
    );
    let (shadow, zh) = effects::color::ShadowHighlight::new();
    registry.native(
        effects::color::prewarm,
        [rust_builtin(
            (Arc::new(shadow), zh),
            "shadow-highlight",
            "阴影/高光",
            &["shadows", "highlights", "阴影", "高光"],
        )],
    );
}
