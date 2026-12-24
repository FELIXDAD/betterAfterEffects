//! How AE 26.2's Effect Controls first show an effect's rows: which groups
//! start open, which sliders show their slider and which angles their dial.
//!
//! Measured by applying every effect to a solid and reading the panel. A row
//! hidden in a collapsed group follows the rules the measured rows show: an
//! angle's dial starts open unless its definition sets `COLLAPSE_TWIRLY`, a
//! slider starts closed (AE opens one only when the effect redefines it while
//! running, as Checkerboard's Width), and a group starts collapsed unless the
//! effect honours `START_COLLAPSED` and leaves it unset.

use bae_model::{EffectDef, ParamKind};

/// Effects whose groups keep the state their definition gives them
/// (Lumetri's sections are set where Lumetri is defined).
const OWN_GROUPS: &[&str] = &["ADBE Lumetri"];

/// Sets `flags.collapsed` on `def`'s groups, sliders and angles as AE starts
/// them. An effect AE does not have keeps its groups, and its sliders start
/// closed as AE's usually do.
pub(crate) fn apply(def: &mut EffectDef) {
    let open = OPEN
        .binary_search_by(|(m, _)| (*m).cmp(def.match_name.as_str()))
        .ok()
        .map(|i| OPEN[i].1);
    let own_groups = OWN_GROUPS.contains(&def.match_name.as_str());
    for p in &mut def.params {
        let starts_open = match (&p.kind, open) {
            (ParamKind::GroupStart, _) if own_groups => continue,
            (ParamKind::GroupStart | ParamKind::Slider { .. } | ParamKind::Angle, Some(open)) => {
                open.contains(&p.id)
            }
            (ParamKind::Slider { .. }, None) => false,
            _ => continue,
        };
        p.flags.collapsed = !starts_open;
    }
}

/// Per effect, sorted by match name: the groups, sliders and angles that start
/// open. All its other groups, sliders and angles start closed.
static OPEN: &[(&str, &[u32])] = &[
    ("ADBE 3D Glasses2", &[]),
    ("ADBE 3D Tracker", &[]),
    ("ADBE 4ColorGradient", &[11]),
    ("ADBE AIF Perlin Noise 3D", &[20]),
    ("ADBE ATG Extract", &[]),
    ("ADBE AUX CHANNEL EXTRACT", &[]),
    ("ADBE Alpha Levels2", &[]),
    ("ADBE Alpha Levels3", &[]),
    ("ADBE Angle Control", &[1]),
    ("ADBE Arithmetic", &[]),
    ("ADBE Aud BT", &[]),
    ("ADBE Aud Compressor", &[]),
    ("ADBE Aud Delay", &[]),
    ("ADBE Aud Distortion", &[9, 11]),
    ("ADBE Aud Gate", &[]),
    ("ADBE Aud HiLo", &[]),
    ("ADBE Aud Modulator", &[]),
    ("ADBE Aud Reverb", &[]),
    ("ADBE Aud Stereo Mixer", &[]),
    ("ADBE Aud Tone", &[]),
    ("ADBE AudSpect", &[17]),
    ("ADBE AudWave", &[]),
    ("ADBE Aud_Flange", &[]),
    ("ADBE AutoColor", &[]),
    ("ADBE AutoContrast", &[]),
    ("ADBE AutoLevels", &[]),
    ("ADBE BEZMESH", &[]),
    ("ADBE Basic 3D", &[1, 2]),
    ("ADBE Bevel Alpha", &[2]),
    ("ADBE Bevel Edges", &[2]),
    ("ADBE Bilateral", &[]),
    ("ADBE Black&White", &[]),
    ("ADBE Blend", &[]),
    ("ADBE Block Dissolve", &[]),
    ("ADBE Box Blur", &[]),
    ("ADBE Box Blur2", &[]),
    ("ADBE Brightness & Contrast", &[]),
    ("ADBE Brightness & Contrast 2", &[]),
    ("ADBE Broadcast Colors", &[]),
    ("ADBE Brush Strokes", &[1]),
    ("ADBE Bulge", &[]),
    ("ADBE CHANNEL MIXER", &[]),
    ("ADBE Calculations", &[1, 5]),
    ("ADBE Camera Lens Blur", &[2, 9, 16]),
    ("ADBE Cartoonify", &[4, 8]),
    ("ADBE Cell Pattern", &[3, 13]),
    ("ADBE Change Color", &[]),
    ("ADBE Change To Color", &[10]),
    ("ADBE Channel Blur", &[]),
    ("ADBE Channel Combiner", &[1]),
    ("ADBE Checkerboard", &[4]),
    ("ADBE Cineon Converter", &[]),
    ("ADBE Cineon Converter2", &[]),
    ("ADBE Circle", &[]),
    ("ADBE Color Balance", &[]),
    ("ADBE Color Balance (HLS)", &[1]),
    ("ADBE Color Balance 2", &[]),
    ("ADBE Color Difference Key", &[]),
    ("ADBE Color Emboss", &[1]),
    ("ADBE Color Key", &[]),
    ("ADBE Color Link", &[]),
    ("ADBE Color Range", &[]),
    ("ADBE Compound Arithmetic", &[]),
    ("ADBE Compound Blur", &[]),
    ("ADBE DEPTH FIELD", &[]),
    ("ADBE DEPTH MATTE", &[]),
    ("ADBE Deflicker", &[]),
    ("ADBE Difference", &[]),
    ("ADBE Difference Matte2", &[]),
    ("ADBE Displacement Map", &[]),
    ("ADBE Drop Shadow", &[3]),
    ("ADBE Dust & Scratches", &[]),
    ("ADBE ELLIPSE", &[]),
    ("ADBE Easy Levels", &[]),
    ("ADBE Easy Levels2", &[]),
    ("ADBE Echo", &[]),
    ("ADBE Emboss", &[1]),
    ("ADBE Equalize", &[]),
    ("ADBE Exposure", &[2]),
    ("ADBE Exposure2", &[2]),
    ("ADBE Extract", &[]),
    ("ADBE Eyedropper Fill", &[]),
    ("ADBE FOG_3D", &[]),
    ("ADBE Fast Blur", &[]),
    ("ADBE Fill", &[]),
    ("ADBE Find Edges", &[]),
    ("ADBE Fractal", &[19, 21]),
    ("ADBE Fractal Noise", &[19, 23]),
    ("ADBE FreePin3", &[]),
    ("ADBE GROW BOUNDS", &[]),
    ("ADBE Gamma/Pedestal/Gain2", &[]),
    ("ADBE Gaussian Blur", &[]),
    ("ADBE Gaussian Blur 2", &[]),
    ("ADBE Geometry", &[6, 7]),
    ("ADBE Geometry2", &[6, 7]),
    ("ADBE Glo2", &[10]),
    ("ADBE Gradient Wipe", &[]),
    ("ADBE Grid", &[]),
    ("ADBE HUE SATURATION", &[4, 5, 6]),
    ("ADBE ID MATTE", &[]),
    ("ADBE IRIS_WIPE", &[6]),
    ("ADBE Invert", &[]),
    ("ADBE KeyCleaner", &[]),
    ("ADBE LIQUIFY", &[]),
    ("ADBE Laser", &[]),
    ("ADBE Leave Color", &[]),
    ("ADBE Lens Flare", &[]),
    ("ADBE Lightning", &[]),
    ("ADBE Lightning 2", &[]),
    ("ADBE Linear Color Key2", &[]),
    ("ADBE Linear Wipe", &[2]),
    ("ADBE Luma Key", &[]),
    ("ADBE Lumetri", &[]),
    ("ADBE MESH WARP", &[]),
    ("ADBE Magnify", &[]),
    ("ADBE Matte Choker", &[]),
    ("ADBE Median", &[]),
    ("ADBE Minimax", &[]),
    ("ADBE Mirror", &[2]),
    ("ADBE Mosaic", &[]),
    ("ADBE Motion Blur", &[1]),
    ("ADBE Noise", &[]),
    ("ADBE Noise Alpha", &[5]),
    ("ADBE Noise Alpha2", &[5]),
    ("ADBE Noise HLS", &[6]),
    ("ADBE Noise HLS Auto", &[]),
    ("ADBE Noise HLS Auto2", &[]),
    ("ADBE Noise HLS2", &[6]),
    ("ADBE Noise2", &[]),
    ("ADBE OCIO CDL Transform", &[]),
    ("ADBE OFMotionBlur", &[]),
    ("ADBE Offset", &[]),
    ("ADBE Optics Compensation", &[]),
    ("ADBE PS Arbitrary Map", &[1]),
    ("ADBE PS Median", &[]),
    ("ADBE PSL Bevel Emboss", &[2]),
    ("ADBE PSL Drop Shadow", &[2]),
    ("ADBE PSL Inner Glow", &[]),
    ("ADBE PSL Inner Shadow", &[2]),
    ("ADBE PSL Outer Glow", &[]),
    ("ADBE Paint Bucket", &[]),
    ("ADBE Param EQ", &[]),
    ("ADBE Photo Filter", &[]),
    ("ADBE PhotoFilterPS", &[]),
    ("ADBE Playgnd", &[]),
    ("ADBE Polar Coordinates", &[]),
    ("ADBE Posterize", &[]),
    ("ADBE Posterize Time", &[]),
    ("ADBE Pro Levels", &[]),
    ("ADBE Pro Levels2", &[]),
    ("ADBE Radial Blur", &[]),
    ("ADBE Radial Shadow", &[]),
    ("ADBE Radial Wipe", &[2]),
    ("ADBE Ramp", &[]),
    ("ADBE Reduce Interlace Flicker", &[]),
    ("ADBE RefineMatte", &[19]),
    ("ADBE RefineMatte2", &[19]),
    ("ADBE RefineRBMatte", &[19]),
    ("ADBE Ripple", &[7]),
    ("ADBE Rolling Shutter", &[3]),
    ("ADBE Roughen Edges", &[9]),
    ("ADBE Samurai", &[14, 23]),
    ("ADBE Scatter", &[]),
    ("ADBE Scribble Fill", &[]),
    ("ADBE SelectiveColor", &[]),
    ("ADBE ShadowHighlight", &[]),
    ("ADBE Sharpen", &[]),
    ("ADBE Simple Choker", &[]),
    ("ADBE Slider Control", &[]),
    ("ADBE Smart Blur", &[]),
    ("ADBE Solid Composite", &[]),
    ("ADBE Spherize", &[]),
    ("ADBE Spill Suppressor", &[]),
    ("ADBE Spill2", &[]),
    ("ADBE Stereo 3D Controls", &[]),
    ("ADBE Strobe", &[]),
    ("ADBE Stroke", &[]),
    ("ADBE SubspaceStabilizer", &[8, 12]),
    ("ADBE Texturize", &[2]),
    (
        "ADBE Three-Way Color Corrector",
        &[19, 22, 36, 39, 53, 56, 70, 73],
    ),
    ("ADBE Threshold", &[]),
    ("ADBE Threshold2", &[]),
    ("ADBE Tile", &[7]),
    ("ADBE Time Displacement", &[]),
    ("ADBE Timecode", &[]),
    ("ADBE Timewarp", &[5, 7, 17, 23, 33]),
    ("ADBE Tint", &[]),
    ("ADBE Tritone", &[]),
    ("ADBE Turbulent Displace", &[6]),
    ("ADBE Twirl", &[1]),
    ("ADBE Unmult", &[]),
    ("ADBE Unsharp Mask", &[1, 2]),
    ("ADBE Unsharp Mask2", &[1, 2]),
    ("ADBE Upscale", &[]),
    ("ADBE Venetian Blinds", &[2]),
    ("ADBE Vibrance", &[]),
    ("ADBE WRPMESH", &[]),
    ("ADBE Wave Warp", &[4, 7]),
    ("ADBE Write-on", &[]),
    ("APC CardDanceCam", &[]),
    ("APC CardWipeCam", &[]),
    ("APC Caustics", &[3, 17, 37]),
    ("APC Colorama", &[8]),
    ("APC Foam", &[]),
    ("APC Radio Waves", &[51, 71]),
    ("APC Shatter", &[]),
    ("APC Vegas", &[35, 51]),
    ("APC Wave World", &[]),
    ("CC Ball Action", &[5]),
    ("CC Bend It", &[]),
    ("CC Bender", &[]),
    ("CC Blobbylize", &[]),
    ("CC Bubbles", &[]),
    ("CC Burn Film", &[]),
    ("CC Color Offset", &[1, 2, 3]),
    ("CC Composite", &[]),
    ("CC Cylinder", &[9, 10, 11, 18]),
    ("CC Drizzle", &[3]),
    ("CC Environment", &[]),
    ("CC Flo Motion", &[]),
    ("CC Force Motion Blur", &[]),
    ("CC Glass", &[]),
    ("CC Glass Wipe", &[]),
    ("CC Glue Gun", &[]),
    ("CC Grid Wipe", &[3]),
    ("CC Griddler", &[4]),
    ("CC Hair", &[20]),
    ("CC Image Wipe", &[]),
    ("CC Jaws", &[3]),
    ("CC Kaleida", &[4]),
    ("CC Lens", &[]),
    ("CC Light Burst 2.5", &[]),
    ("CC Light Rays", &[]),
    ("CC Light Sweep", &[2]),
    ("CC Light Wipe", &[]),
    ("CC Mr. Mercury", &[4]),
    ("CC Mr. Smoothie", &[6]),
    ("CC PS Classic", &[]),
    ("CC PS LE Classic", &[]),
    ("CC Page Turn", &[4]),
    ("CC Particle Systems II", &[]),
    ("CC Particle World", &[]),
    ("CC Pixel Polly", &[3]),
    ("CC Plastic", &[]),
    ("CC Power Pin", &[]),
    ("CC Radial Blur", &[]),
    ("CC Radial Fast Blur", &[]),
    ("CC Radial ScaleWipe", &[]),
    ("CC Rain", &[]),
    ("CC RepeTile", &[]),
    ("CC Ripple Pulse", &[]),
    ("CC Scale Wipe", &[3]),
    ("CC Scatterize", &[2, 3]),
    ("CC Simple Wire Removal", &[]),
    ("CC Slant", &[]),
    ("CC Smear", &[]),
    ("CC Snow", &[]),
    ("CC Sphere", &[2, 3, 4, 13]),
    ("CC Split", &[]),
    ("CC Split 2", &[]),
    ("CC Spotlight", &[]),
    ("CC Star Burst", &[]),
    ("CC Threshold", &[]),
    ("CC Threshold RGB", &[]),
    ("CC Tiler", &[]),
    ("CC Time Blend", &[]),
    ("CC Time Blend FX", &[]),
    ("CC Toner", &[]),
    ("CC Twister", &[5]),
    ("CC Vector Blur", &[]),
    ("CC WarpoMatic", &[]),
    ("CC Wide Time", &[]),
    ("CS BlockLoad", &[]),
    ("CS Color Neutralizer", &[]),
    ("CS Composite", &[]),
    ("CS CrossBlur", &[]),
    ("CS HexTile", &[]),
    ("CS Kernel", &[]),
    ("CS LineSweep", &[2]),
    ("CS Threads", &[4]),
    ("CS Vignette", &[]),
    ("CSRainfall", &[]),
    ("CSSnowfall", &[]),
    ("EXtractoR", &[11]),
    ("IDentifier", &[]),
    ("Keylight 906", &[]),
    ("Mettle SkyBox Blur", &[5, 6]),
    ("Mettle SkyBox Chromatic Aberrat", &[10, 11]),
    ("Mettle SkyBox Color Gradients", &[27, 28]),
    ("Mettle SkyBox Converter", &[6, 7, 8]),
    ("Mettle SkyBox Denoise", &[6, 7]),
    ("Mettle SkyBox Digital Glitch", &[9, 26, 32, 41, 42]),
    (
        "Mettle SkyBox Fractal Noise",
        &[8, 11, 12, 13, 18, 19, 20, 26, 27],
    ),
    ("Mettle SkyBox Glow", &[10, 11]),
    ("Mettle SkyBox Project 2D", &[5, 6, 7, 10, 11, 12, 17, 18]),
    ("Mettle SkyBox Rotate Sphere", &[2, 3, 4, 8, 9]),
    ("Mettle SkyBox Sharpen", &[5, 6]),
    ("Mettle SkyBox Viewer", &[6, 7, 8]),
    ("VISINF Grain Duplication", &[]),
    ("VISINF Grain Implant", &[110]),
    ("VISINF Grain Removal", &[]),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn starts_open(match_name: &str, id: u32) -> bool {
        let def = crate::get(match_name).unwrap().registered_def();
        let p = def.params.iter().find(|p| p.id == id).unwrap();
        !p.flags.collapsed
    }

    #[test]
    fn the_table_is_sorted_and_names_real_rows() {
        assert!(OPEN.windows(2).all(|w| w[0].0 < w[1].0));
        for (m, ids) in OPEN {
            let def = crate::get(m)
                .unwrap_or_else(|| panic!("{m} is not built in"))
                .def();
            for id in *ids {
                let p = def.params.iter().find(|p| p.id == *id);
                assert!(
                    p.is_some_and(|p| matches!(
                        p.kind,
                        ParamKind::GroupStart | ParamKind::Slider { .. } | ParamKind::Angle
                    )),
                    "{m} {id} is not a group, slider or angle"
                );
            }
        }
    }

    #[test]
    fn rows_start_twirled_as_in_ae() {
        // Colorama's groups start collapsed; Phase Shift's dial, inside one, open.
        for id in [3, 17, 29, 39, 51] {
            assert!(!starts_open("APC Colorama", id));
        }
        assert!(starts_open("APC Colorama", 8));
        // 4-Color Gradient: Positions & Colors open, Blend closed.
        assert!(starts_open("ADBE 4ColorGradient", 11));
        assert!(!starts_open("ADBE 4ColorGradient", 9));
        // Checkerboard shows Width's slider, not Height's.
        assert!(starts_open("ADBE Checkerboard", 4));
        assert!(!starts_open("ADBE Checkerboard", 5));
        // Angles show their dial; Lumetri keeps its own sections.
        assert!(starts_open("ADBE Turbulent Displace", 6));
        assert!(starts_open("ADBE Drop Shadow", 3));
        assert!(!starts_open("ADBE Lumetri", 2));
    }
}
