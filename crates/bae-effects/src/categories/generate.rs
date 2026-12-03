mod cc;
mod native;
pub(crate) mod strokes;
use crate::Registry;

use super::packages;

pub(crate) fn register(registry: &mut Registry) {
    use self::native::*;
    registry.native(
        prewarm,
        [
            radio_waves(),
            paint_bucket(),
            eyedropper_fill(),
            cc_light_rays(),
            cc_light_burst_2_5(),
        ],
    );
    cc::register(registry);
    crate::effects::audio_visual::register(registry);
    registry.native(
        crate::effects::compound::prewarm,
        [crate::effects::compound::fill()],
    );
    registry.native(
        strokes::prewarm,
        [
            strokes::stroke(),
            strokes::write_on(),
            strokes::paint_effect(),
            strokes::scribble(),
            strokes::vegas(),
        ],
    );
    packages(
        registry,
        &[
            embedded!(
                "generate",
                [
                    "shaders/lens_flare.wgsl",
                    "shaders/beam.wgsl",
                    "shaders/advanced_lightning.wgsl",
                    "shaders/cc_light_sweep.wgsl",
                    "shaders/fractal.wgsl",
                    "shaders/cc_threads.wgsl"
                ]
            ),
            embedded!("gradient-ramp", ["shaders/gradient_ramp.wgsl"]),
            embedded!(
                "procedural",
                [
                    "shaders/four_color_gradient.wgsl",
                    "shaders/grid.wgsl",
                    "shaders/cell_pattern.wgsl",
                    "shaders/checkerboard.wgsl",
                    "shaders/circle.wgsl",
                    "shaders/ellipse.wgsl",
                ]
            ),
        ],
    )
}
