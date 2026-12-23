//! Parameters After Effects 26.2 does not let vary over time (no stopwatch
//! in Effect Controls or the Timeline): `canVaryOverTime` false, read from
//! every built-in effect by script (12-15). Generated; ids are the
//! matchName suffixes, which are BAE's parameter ids.

/// (effect matchName, parameter ids).
pub(crate) const STATIC: &[(&str, &[u32])] = &[
    ("ADBE 3D Glasses2", &[1, 2]),
    (
        "ADBE 3D Tracker",
        &[
            1, 11, 24, 25, 26, 36, 305, 306, 311, 312, 313, 314, 400, 403, 405, 406, 410, 414,
        ],
    ),
    ("ADBE 4ColorGradient", &[11, 12]),
    ("ADBE AIF Perlin Noise 3D", &[7, 14, 16, 19, 21, 24]),
    (
        "ADBE ATG Extract",
        &[
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
            26, 27, 28, 31, 32, 33, 36, 37, 38, 41, 42, 43, 46, 47, 48, 51, 52, 53, 56, 57, 58, 61,
            62, 63, 66, 67, 68, 69, 70, 73, 74, 75, 78, 79, 80, 83, 84, 85, 88, 89, 90, 93, 94, 95,
            98, 99, 100, 103, 104, 105, 108, 109,
        ],
    ),
    ("ADBE AUX CHANNEL EXTRACT", &[1]),
    ("ADBE Aud Delay", &[1]),
    ("ADBE Aud Distortion", &[9, 10, 11, 12]),
    ("ADBE Aud HiLo", &[1]),
    ("ADBE Aud Modulator", &[1]),
    ("ADBE Aud Reverb", &[1]),
    ("ADBE Aud Reverse", &[1]),
    ("ADBE Aud Stereo Mixer", &[5]),
    ("ADBE Aud Tone", &[1]),
    ("ADBE AudSpect", &[1, 4]),
    ("ADBE AudWave", &[1, 4]),
    ("ADBE Aud_Flange", &[6, 7]),
    ("ADBE Blend", &[1]),
    ("ADBE Calculations", &[1, 4, 5, 6, 11]),
    ("ADBE Camera Lens Blur", &[2, 8, 9, 10, 15, 16, 20]),
    ("ADBE Cartoonify", &[4, 7, 8, 13, 14, 18]),
    ("ADBE Cell Pattern", &[8, 12, 14, 18]),
    ("ADBE Change To Color", &[10, 11]),
    ("ADBE Channel Combiner", &[1, 3, 4]),
    ("ADBE Checkerboard", &[6, 9]),
    ("ADBE Circle", &[5, 8]),
    ("ADBE Color Difference Key", &[1]),
    ("ADBE Color Link", &[1]),
    ("ADBE Color Range", &[1]),
    ("ADBE Compound Arithmetic", &[1]),
    ("ADBE Compound Blur", &[1]),
    ("ADBE CurvesCustom", &[2]),
    ("ADBE Difference", &[1]),
    ("ADBE Difference Matte2", &[2]),
    ("ADBE DigitalVideoLimiter", &[1, 2, 3, 4]),
    ("ADBE Displacement Map", &[1]),
    ("ADBE Easy Levels2", &[1, 3, 4, 5, 6, 7]),
    ("ADBE Exposure2", &[2, 6, 7, 11, 12, 16, 17, 21]),
    ("ADBE Extract", &[1]),
    ("ADBE FOG_3D", &[7]),
    ("ADBE Fill", &[1, 7]),
    ("ADBE Fractal", &[3, 8, 9, 14, 15, 23, 24, 27, 28, 31]),
    ("ADBE Fractal Noise", &[7, 14, 16, 22, 24, 28]),
    ("ADBE Gradient Wipe", &[3]),
    ("ADBE Grid", &[7, 10]),
    ("ADBE HUE SATURATION", &[2, 4, 5, 6, 7]),
    ("ADBE ID MATTE", &[1]),
    (
        "ADBE LIQUIFY",
        &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 17],
    ),
    ("ADBE Layer Control", &[1]),
    ("ADBE Lightning 2", &[5, 9, 10, 14, 21, 30]),
    ("ADBE Linear Color Key2", &[1]),
    (
        "ADBE Lumetri",
        &[
            1, 2, 3, 4, 5, 6, 9, 10, 17, 18, 19, 21, 22, 23, 24, 25, 27, 34, 35, 36, 37, 38, 39,
            40, 41, 42, 43, 44, 45, 46, 48, 49, 50, 55, 56, 57, 58, 59, 60, 61, 62, 67, 68, 69, 70,
            71, 72, 74, 75, 76, 77, 78, 79, 80, 83, 84, 91, 92, 93, 94, 95, 96, 98, 99, 100, 101,
            102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118,
            119, 120, 122, 124, 125, 126, 127, 128, 129, 130,
        ],
    ),
    ("ADBE MESH WARP", &[1, 2]),
    ("ADBE Noise Alpha2", &[6, 9]),
    ("ADBE OCIO CDL Transform", &[1, 2, 3, 4, 5, 6]),
    ("ADBE OCIO Color Space Transform", &[1, 2, 3, 4]),
    ("ADBE OCIO Display Transform", &[1, 2, 3, 4, 5, 6]),
    ("ADBE OCIO FILE Transform", &[1, 2, 3, 4, 5]),
    ("ADBE OCIO Look Transform", &[1, 2, 3, 4, 5, 6]),
    ("ADBE OFMotionBlur", &[1]),
    ("ADBE Param EQ", &[1, 2, 6, 10]),
    (
        "ADBE Playgnd",
        &[
            100, 109, 130, 138, 200, 201, 203, 230, 232, 250, 251, 253, 280, 281, 283, 300, 301,
            303, 330, 334, 350, 351, 353, 380, 383, 400, 401, 403, 420, 421, 423, 450, 452, 453,
            470, 471, 500, 501, 514, 515, 516, 550, 551, 564, 565, 566,
        ],
    ),
    (
        "ADBE Pro Levels2",
        &[1, 2, 3, 9, 10, 16, 17, 23, 24, 30, 31, 37],
    ),
    ("ADBE ProfileToProfile", &[1, 3, 5, 7]),
    ("ADBE RESHAPE", &[1, 2, 3]),
    ("ADBE Radial Blur", &[5]),
    ("ADBE Ramp", &[8]),
    ("ADBE RefineMatte2", &[8, 11, 17, 18, 19, 21]),
    ("ADBE RefineRBMatte", &[8, 11, 17, 18, 19, 21]),
    ("ADBE Rolling Shutter", &[2, 3, 4, 5, 7]),
    ("ADBE Roughen Edges", &[11, 15]),
    ("ADBE SCHMEAR", &[1, 2]),
    ("ADBE Scribble Fill", &[2, 9, 21, 31, 45, 64]),
    (
        "ADBE SelectiveColor",
        &[
            2, 3, 4, 5, 6, 7, 8, 13, 14, 19, 20, 25, 26, 31, 32, 37, 38, 43, 44, 49, 50, 55, 56,
            61, 62,
        ],
    ),
    ("ADBE Set Channels", &[1, 3, 5, 7]),
    ("ADBE Set Matte3", &[1]),
    ("ADBE ShadowHighlight", &[6, 15]),
    ("ADBE Spill2", &[2, 9]),
    ("ADBE Stroke", &[1, 10, 11]),
    (
        "ADBE SubspaceStabilizer",
        &[
            1, 3, 4, 8, 9, 11, 12, 13, 17, 18, 19, 20, 22, 23, 24, 25, 26, 28, 29, 30, 36, 37, 38,
            44, 46, 47, 280, 301, 305, 306, 308,
        ],
    ),
    ("ADBE Texturize", &[1]),
    ("ADBE Time Displacement", &[1]),
    ("ADBE Timecode", &[13, 14]),
    (
        "ADBE Timewarp",
        &[
            1, 2, 5, 7, 11, 12, 13, 14, 17, 23, 24, 25, 28, 29, 30, 31, 32, 33, 38, 277, 278,
        ],
    ),
    ("ADBE Tint", &[4]),
    ("ADBE Turbulent Displace", &[7, 11]),
    ("ADBE Unsharp Mask2", &[4]),
    ("ADBE Upscale", &[3, 4]),
    (
        "APC CardDanceCam",
        &[
            8, 10, 12, 19, 27, 29, 37, 39, 47, 49, 57, 59, 67, 69, 77, 79, 87, 89, 97, 112, 114,
            116, 117, 118, 133, 149, 159,
        ],
    ),
    (
        "APC CardWipeCam",
        &[6, 22, 47, 63, 79, 89, 91, 98, 100, 102, 104, 105, 107, 121],
    ),
    (
        "APC Caustics",
        &[2, 3, 10, 15, 17, 35, 37, 51, 67, 70, 77, 90, 92],
    ),
    (
        "APC Colorama",
        &[3, 4, 10, 15, 17, 27, 28, 29, 37, 39, 49, 51, 57],
    ),
    (
        "APC Foam",
        &[5, 19, 21, 33, 35, 54, 57, 58, 63, 64, 79, 81, 89],
    ),
    (
        "APC Radio Waves",
        &[18, 23, 43, 49, 51, 66, 68, 69, 70, 71, 72, 87],
    ),
    (
        "APC Shatter",
        &[
            7, 8, 20, 23, 25, 35, 37, 47, 49, 57, 59, 62, 66, 70, 77, 79, 97, 117, 133, 146, 148,
            149, 150, 152, 159,
        ],
    ),
    ("APC Vegas", &[2, 27, 33, 35, 49, 50, 51, 54, 56, 69]),
    (
        "APC Wave World",
        &[5, 13, 15, 27, 29, 36, 43, 45, 55, 57, 75, 77, 95],
    ),
    ("CC Blobbylize", &[1, 2, 6, 7, 10, 14, 15, 21, 22]),
    ("CC Cylinder", &[3, 7, 8, 12, 14, 19, 20, 26]),
    ("CC Drizzle", &[7, 10, 14, 15, 21, 22]),
    ("CC Environment", &[1, 4]),
    ("CC Force Motion Blur", &[2]),
    ("CC Glass", &[1, 2, 7, 8, 11, 15, 16, 22, 23]),
    ("CC Glass Wipe", &[2, 3]),
    ("CC Glue Gun", &[7, 8, 12, 13, 16, 20, 21, 27, 28]),
    ("CC Hair", &[5, 6, 8, 12, 13, 17, 18, 21, 22, 27]),
    ("CC Image Wipe", &[5, 8, 9]),
    ("CC Light Burst 2.5", &[6]),
    ("CC Light Rays", &[5, 7]),
    ("CC Light Wipe", &[4, 6]),
    ("CC Mr. Mercury", &[7, 16, 19, 23, 24, 30, 31]),
    ("CC Mr. Smoothie", &[1]),
    ("CC Page Turn", &[5]),
    ("CC Particle Systems II", &[2, 3, 7, 8, 16, 17, 27, 30]),
    (
        "CC Particle World",
        &[
            5, 6, 13, 14, 21, 22, 31, 32, 38, 44, 45, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57,
            58, 59, 60, 61, 62, 63, 64, 65, 66, 70, 72, 73, 79, 80, 81, 85, 86, 87, 88, 89, 90, 93,
            94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104,
        ],
    ),
    ("CC Plastic", &[1, 2, 8, 9, 12, 17, 18, 25, 26]),
    ("CC Power Pin", &[7, 8, 13]),
    ("CC RepeTile", &[5]),
    ("CC Simple Wire Removal", &[3]),
    ("CC Slant", &[5]),
    ("CC Sphere", &[1, 5, 9, 14, 15, 22, 25]),
    ("CC Spotlight", &[8, 9]),
    ("CC Twister", &[1]),
    ("CC Vector Blur", &[1, 5]),
    ("CC WarpoMatic", &[2]),
    (
        "CS Color Neutralizer",
        &[1, 2, 6, 7, 8, 12, 13, 14, 18, 21, 25],
    ),
    ("CS Composite", &[2, 4]),
    ("CS Kernel", &[1, 5, 6, 10, 11, 15]),
    ("CS LineSweep", &[2, 3]),
    ("CS Threads", &[3]),
    ("CSRainfall", &[3, 6, 7, 10, 14, 17, 23]),
    (
        "CSSnowfall",
        &[3, 4, 6, 8, 9, 10, 12, 13, 14, 15, 17, 20, 24, 27, 32],
    ),
    ("Cryptomatte", &[1, 3]),
    ("EXtractoR", &[11, 12, 13]),
    ("IDentifier", &[5]),
    ("ISL MochaShapeImporter", &[10, 11, 13, 14, 15, 16, 17]),
    (
        "Keylight 906",
        &[
            1, 2, 9, 11, 19, 21, 22, 23, 26, 28, 29, 30, 31, 34, 35, 40, 41, 44, 45, 48, 49, 50,
            51, 59, 60, 63, 64, 67, 68, 69, 70, 71, 72, 74, 79,
        ],
    ),
    ("Mettle SkyBox Blur", &[3, 4]),
    ("Mettle SkyBox Chromatic Aberrat", &[2, 9]),
    ("Mettle SkyBox Color Gradients", &[2, 7, 24, 26]),
    ("Mettle SkyBox Converter", &[5, 9]),
    ("Mettle SkyBox Denoise", &[4, 5]),
    (
        "Mettle SkyBox Digital Glitch",
        &[2, 3, 10, 17, 18, 21, 22, 28, 34, 40],
    ),
    ("Mettle SkyBox Fractal Noise", &[2, 9, 14, 15, 21, 25]),
    ("Mettle SkyBox Glow", &[8, 9]),
    ("Mettle SkyBox Project 2D", &[4, 8, 9, 13, 14, 16]),
    ("Mettle SkyBox Rotate Sphere", &[6, 7]),
    ("Mettle SkyBox Sharpen", &[3, 4]),
    ("Mettle SkyBox Viewer", &[5, 9]),
    (
        "VISINF Grain Duplication",
        &[
            13, 150, 200, 201, 202, 203, 204, 205, 206, 207, 210, 211, 212, 213, 214, 215, 216,
            217, 218, 219, 220, 221, 224, 225, 226, 227, 228, 229, 230, 231,
        ],
    ),
    (
        "VISINF Grain Implant",
        &[
            60, 100, 101, 102, 103, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 120, 121,
            122, 123, 124, 125, 126, 127,
        ],
    ),
    (
        "VISINF Grain Removal",
        &[
            69, 100, 101, 102, 103, 104, 105, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117,
            118, 119, 120, 121, 122, 123,
        ],
    ),
    (
        "mochaAECC",
        &[
            2324, 2328, 2330, 2331, 2332, 2334, 2335, 2337, 2338, 2341, 2347, 2348, 2349, 2353,
            2354, 2355, 2356, 2360, 2361, 2362, 2363, 2364, 2365, 2366, 2367, 2368, 2369, 2370,
            2371, 2372, 2373, 2374, 2375, 2376, 2377, 2378, 2380, 3329,
        ],
    ),
];

/// Marks the parameters of `def` that AE cannot animate.
pub(crate) fn apply(def: &mut bae_model::EffectDef) {
    let Ok(i) = STATIC.binary_search_by(|(m, _)| (*m).cmp(def.match_name.as_str())) else {
        return;
    };
    for p in &mut def.params {
        if STATIC[i].1.contains(&p.id) {
            p.flags.cannot_animate = true;
        }
    }
}

#[cfg(test)]
mod tests {
    /// AE 26.2: Hue/Saturation's Channel Control and Colorize switch, and
    /// Curves' Channel, have no stopwatch; Colorize Hue has one.
    #[test]
    fn registered_defs_have_no_stopwatch_where_ae_has_none() {
        let hue = crate::get("ADBE HUE SATURATION").unwrap().registered_def();
        let flag = |id| hue.param(id).unwrap().flags.cannot_animate;
        assert!(flag(2) && flag(7));
        assert!(!flag(8));
        let curves = crate::get("ADBE CurvesCustom").unwrap().registered_def();
        assert!(curves.param(2).unwrap().flags.cannot_animate);
        assert!(super::STATIC.windows(2).all(|w| w[0].0 < w[1].0));
    }
}
