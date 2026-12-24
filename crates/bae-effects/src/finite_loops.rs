//! The kernels built without the counter wgpu adds to every loop.
//!
//! A loop that never ends is undefined behaviour to the GPU's compiler, so wgpu
//! counts the rounds of each and leaves the loop after 2^64 of them. That is a
//! second counter beside the shader's own: a tenth of the time of a long loop
//! on an Apple M4.
//!
//! A kernel is listed here after every loop it can reach was read, and only when
//! each one ends whatever the parameters and the picture hold (NaN and
//! infinities too). Such a loop counts an integer up to an integer that is a
//! constant, or comes from the processor or from a number brought into limits
//! right before the loop, never from a pixel. `Params::f` gives the processor
//! only numbers within reason. `tests/endless_values.rs` runs their effects on
//! what is not a number, infinite and huge.
//!
//! It holds for the kernel's twin that draws ([`crate::drawn`]) too: that has the
//! same loops.
//!
//! A new loop in a listed kernel has to be of this kind, or the kernel leaves
//! the list.

/// (label, entry points, what ends their loops).
const KERNELS: &[(&str, &[&str], &str)] = &[
    (
        "bae.effects.blur",
        &[
            "conv_line",
            "downsample",
            "halve",
            "halve_filtered",
            "box_rounds",
            "box_level",
            "box_line",
        ],
        "radius, rounds, segment and factor are whole numbers of the uniforms, all within the \
         size of a line",
    ),
    (
        "bae.effects.channel-blur",
        &["horizontal", "vertical", "vertical_native"],
        "the radii are whole numbers of the uniforms, no more than there are weights",
    ),
    (
        "bae.effects.optics.lens",
        &["main"],
        "16 to 80 taps of a disc, 2 to 256 of a line, and a cell of 2 x 2",
    ),
    (
        "bae.effects.optics.bilateral",
        &["main"],
        "1 to 5 taps each way, and a cell of 2 x 2",
    ),
    (
        "bae.effects.morphology",
        &["main"],
        "the radius is a whole number of the uniforms, within the choker's largest",
    ),
    (
        "bae.effects.spatial",
        &["directional", "matte_choke", "cartoon_smooth"],
        "at most 72 and 8 taps, or the choker's radius, which is within its largest",
    ),
    (
        "bae.effects.spread columns",
        &["main"],
        "the pixels of a line, its blocks and the 256 places of a block",
    ),
    ("bae.effects.spread rows", &["main"], "as for the columns"),
    (
        "bae.effects.cc-mr-smoothie",
        &["main", "table"],
        "the pixels of the source a sample covers, within the source",
    ),
    (
        "transform_color",
        &["warp"],
        "the pixels a pixel covers, within the source, and 16 shutter samples",
    ),
    ("wave_color", &["warp"], "4 x 4 samples at most"),
    (
        "bae.effects.matting",
        &[
            "mark", "arrange", "begin", "residual", "apply", "gather", "lines",
        ],
        "the 144 pixels of a tile and what is around it, windows of 9, and in gather the \
         tiles, no more than there is room for",
    ),
    (
        "bae.effects.refine_matte",
        &[
            "tiles",
            "near",
            "rows",
            "columns",
            "halve",
            "halve_region",
            "moments",
            "sums",
            "fit",
            "middle",
            "smooth_levels",
            "shape",
            "seeds",
            "nearest",
            "paint",
        ],
        "cells and reaches are whole numbers of the uniforms, within the size of a line; 19 \
         levels, 9 frames, 2 to 128 samples",
    ),
];

/// Whether every loop of the kernel surely ends.
pub(crate) fn has_only(label: &str, entry: &str) -> bool {
    KERNELS
        .iter()
        .any(|(l, entries, _)| *l == label && entries.contains(&entry))
}
