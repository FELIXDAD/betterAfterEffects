//! Rows AE 26.2.1 greys in Effect Controls because another parameter switches
//! them off, as measured in
//! `docs/reference/ae/interaction/effect-controls-greyed-1215.md`. Ids are AE's
//! parameter indices; popup values are 1-based menu positions, separators
//! included.

use bae_model::Value;

type Read<'a> = &'a mut dyn FnMut(u32) -> Option<Value>;

fn on(read: Read<'_>, id: u32) -> bool {
    match read(id) {
        Some(Value::Bool(b)) => b,
        Some(v) => v.as_f64().is_some_and(|x| x != 0.0),
        None => false,
    }
}

fn menu(read: Read<'_>, id: u32) -> i64 {
    read(id)
        .and_then(|v| v.as_f64())
        .map_or(1, |x| x.round() as i64)
}

/// Whether AE greys parameter `id` of the effect `match_name`; `read` returns
/// any parameter's shown value.
pub(super) fn greyed(match_name: &str, id: u32, read: Read<'_>) -> bool {
    match match_name {
        bae_vision::ROTO => match id {
            1..=10 if matches!(read(bae_vision::FROZEN), Some(Value::PrimRef(_))) => true,
            7..=10 => menu(read, 1) > 1 && !on(read, 6),
            14..=18 => !on(read, 13),
            20..=29 if bae_vision::segments(read(bae_vision::EDGE_STROKES).as_ref()).is_empty() => {
                true
            }
            21..=29 if !on(read, 20) => true,
            23..=29 if !on(read, 22) => true,
            29 => menu(read, 28) < 3,
            32..=35 => !on(read, 31),
            38..=42 => !on(read, 37),
            _ => false,
        },
        "ADBE HUE SATURATION" => match id {
            2 | 4..=6 => on(read, 7),
            8..=10 => !on(read, 7),
            _ => false,
        },
        // Channels: Master greys the Red, Green and Blue groups, Individual
        // Channels the Master group.
        "ADBE Exposure2" => match id {
            2..=6 => menu(read, 1) >= 2,
            7..=21 => menu(read, 1) < 2,
            _ => false,
        },
        "ADBE Geometry2" => id == 4 && on(read, 11),
        "ADBE Fractal Noise" => match id {
            10 => !on(read, 9),
            11 | 12 => on(read, 9),
            26 => !on(read, 25),
            _ => false,
        },
        "ADBE Turbulent Displace" => match id {
            9 => !on(read, 8),
            // Pinning: Pin All and Lock Pin All.
            13 => matches!(menu(read, 12), 3 | 11),
            _ => false,
        },
        // Tones: Duotone, Tritone, Pentone, -, Solid.
        "CC Toner" => {
            let tones = menu(read, 5);
            match id {
                6 | 7 => tones != 3,
                2 => tones == 1,
                1 | 3 => tones == 5,
                _ => false,
            }
        }
        "ADBE Fill" => match id {
            1 => on(read, 7),
            3 | 4 => !on(read, 7) && !matches!(read(1), Some(Value::PrimRef(_))),
            _ => false,
        },
        "ADBE Stroke" => match id {
            1 => on(read, 10),
            11 => !on(read, 10),
            _ => false,
        },
        "CC Glass" => lights(id, read, 23, 9),
        "CC Drizzle" => lights(id, read, 22, 8),
        "CC Mr. Mercury" => lights(id, read, 31, 17),
        "CC Force Motion Blur" => matches!(id, 3 | 5) && !on(read, 2),
        // Controls: only Classic UI folds in a direction.
        "CC Page Turn" => id == 2 && menu(read, 8) != 1,
        "CC Light Rays" => match id {
            6 => menu(read, 5) == 1,
            8 => on(read, 7),
            10 => !on(read, 7),
            _ => false,
        },
        "CC Sphere" => id == 23 && menu(read, 8) == 2,
        "ADBE Timewarp" => match id {
            // Tuning is for Pixel Motion only; its group names stay.
            6 | 8..=10 | 12..=16 | 18..=20 => menu(read, 1) != 3,
            3 => menu(read, 2) == 2,
            4 => menu(read, 2) == 1,
            25 | 27 => !on(read, 24),
            // Shutter Control: Manual, Automatic.
            26 => !on(read, 24) || menu(read, 25) == 2,
            _ => false,
        },
        "ADBE ShadowHighlight" => match id {
            2 | 3 => on(read, 1),
            4 => !on(read, 1),
            5 => !on(read, 1) || read(4).and_then(|v| v.as_f64()).unwrap_or(0.0) <= 0.0,
            _ => false,
        },
        // Filter: the presets, -, Custom (the legacy menu lacks LBA and LBB).
        "ADBE Photo Filter" => id == 2 && menu(read, 1) < 19,
        "ADBE PhotoFilterPS" => id == 2 && menu(read, 1) < 21,
        // Size From: Corner Point, Width Slider, Width & Height Sliders.
        "ADBE Grid" | "ADBE Checkerboard" => {
            let size = menu(read, 2);
            match id {
                3 => size != 1,
                4 => size == 1,
                5 => size != 3,
                _ => false,
            }
        }
        // Render: Regular, Glass Edge.
        "ADBE Radial Shadow" => id == 7 && menu(read, 6) == 1,
        "ADBE Roughen Edges" => match id {
            // Roughen Color, Rusty Color and Photocopy Color.
            10 => !matches!(menu(read, 1), 2 | 6 | 8),
            13 => !on(read, 12),
            _ => false,
        },
        // Shutter Control: Manual, Follow Layer Switch & Comp Settings.
        "ADBE OFMotionBlur" => matches!(id, 2 | 3) && menu(read, 1) == 2,
        // Method: Standard, Ultra.
        "ADBE Spill2" => (2..=8).contains(&id) && menu(read, 1) == 1,
        "ADBE RefineMatte2" => match id {
            25 | 26 => !on(read, 24),
            27 | 30 | 33 | 35 | 36 => on(read, 26),
            29 => menu(read, 35) == 1,
            9 | 10 | 14 | 17 => !on(read, 8),
            2 | 12 | 19 | 20 | 22 => !on(read, 11),
            _ => false,
        },
        "ADBE RefineRBMatte" => match id {
            9 | 10 | 14 | 17 => !on(read, 8),
            2 | 12 | 19 | 20 | 22 => !on(read, 11),
            _ => false,
        },
        // Camera System: Camera Position, Corner Pins, Comp Camera. Light
        // Type: Point, Distant, First Comp Light. Rows & Columns: Independent,
        // Columns Follow Rows.
        "APC CardWipeCam" => match id {
            30 | 32 | 34 | 36 | 38 | 40 | 42 | 98 => menu(read, 28) != 1,
            44 | 46 | 48 | 50 | 52 | 54 | 100 => menu(read, 28) != 2,
            56 | 58 | 60 | 62 => menu(read, 64) == 3,
            12 => menu(read, 8) == 2,
            _ => false,
        },
        // Particle Type: Line 1, …, Textured Tri- and QuadPolygon 14–15, the
        // lenses 17–21. Color Map: Birth to Death, Origin to Death, Birth to
        // Origin, Origin Constant. Transfer Mode 4 is Black Matte.
        "CC Particle Systems II" => match id {
            19..=21 => menu(read, 18) == 1,
            25 | 26 => {
                let by_map = match id {
                    25 => matches!(menu(read, 24), 2 | 4),
                    _ => matches!(menu(read, 24), 3 | 4),
                };
                matches!(menu(read, 18), 14 | 15 | 17..=21) || menu(read, 28) == 4 || by_map
            }
            _ => false,
        },
        "CSRainfall" => id == 21 && !on(read, 16),
        "CSSnowfall" => id == 30 && !on(read, 26),
        "APC Shatter" => match id {
            74 | 76 | 78 | 80 | 82 | 84 | 86 | 146 => menu(read, 72) != 1,
            88 | 90 | 92 | 94 | 96 | 98 | 148 => menu(read, 72) != 2,
            100 | 102 | 104 | 106 => menu(read, 108) == 3,
            _ => false,
        },
        "APC CardDanceCam" => match id {
            68 | 70 | 72 | 74 | 76 | 78 | 80 | 112 => menu(read, 66) != 1,
            82 | 84 | 86 | 88 | 90 | 92 | 114 => menu(read, 66) != 2,
            94 | 96 | 98 | 100 => menu(read, 102) == 3,
            6 => menu(read, 2) == 2,
            _ => false,
        },
        // Wave Type: Polygon, Image Contours, Mask; each greys the others'
        // groups.
        "APC Radio Waves" => match id {
            8 | 10 | 12 | 14 | 68 => menu(read, 2) != 1,
            16 => menu(read, 2) != 1 || !on(read, 14),
            18 | 20 | 22 | 24 | 26 | 28 | 30 | 32 | 70 => menu(read, 2) != 2,
            66 | 72 => menu(read, 2) != 3,
            _ => false,
        },
        // Stroke: Image Contours, Mask/Path.
        "APC Vegas" => match id {
            2 | 4 | 6 | 10 | 12 | 14 | 16 | 44 | 46 | 48 | 54 => menu(read, 52) != 1,
            50 | 56 => menu(read, 52) != 2,
            _ => false,
        },
        // Time Source: Layer Source, Composition, Custom.
        "ADBE Timecode" => match id {
            3 | 4 | 8 | 13 => menu(read, 9) != 3,
            11 => !on(read, 10),
            _ => false,
        },
        "ADBE Lumetri" => lumetri(id, read),
        "CC Particle World" => particle_world(id, read),
        _ => false,
    }
}

/// CC effects' light group: `using` (Effect Light, AE Lights) and the light
/// rows from `first` (Intensity, Color, Light Type: Distant, Point; Height,
/// Position, Direction).
fn lights(id: u32, read: Read<'_>, using: u32, first: u32) -> bool {
    let ae_lights = menu(read, using) == 2;
    match id.checked_sub(first) {
        Some(0..=3) => ae_lights,
        Some(4) => ae_lights || menu(read, first + 2) == 1,
        Some(5) => ae_lights || menu(read, first + 2) == 2,
        _ => false,
    }
}

/// Each Lumetri section's Active greys the section (not the Active switches
/// inside it); High Dynamic Range greys Input LUT and all of Creative.
fn lumetri(id: u32, read: Read<'_>) -> bool {
    match id {
        5 => !on(read, 3) || on(read, 62),
        6..=8 | 10..=16 | 17 | 20 | 94 => !on(read, 3),
        // Basic Correction's Auto; HDR greys it but not Reset.
        18 => !on(read, 3) || on(read, 62),
        22 | 23 => on(read, 62),
        25..=33 => !on(read, 23) || on(read, 62),
        39 => !on(read, 37) || !on(read, 118),
        42 | 113 => !on(read, 37) || !on(read, 104),
        106 | 114 => !on(read, 37) || !on(read, 105),
        108 | 115 => !on(read, 37) || !on(read, 107),
        110 | 116 => !on(read, 37) || !on(read, 109),
        112 | 117 => !on(read, 37) || !on(read, 111),
        47 => !on(read, 46),
        70..=77 | 80..=82 | 84 | 86..=90 => !on(read, 68),
        51..=54 => !on(read, 50),
        _ => false,
    }
}

/// CC Particle World. Animation: Explosive 1, Direction Axis 2, Cone Axis 3,
/// Viscouse 5, Twirl 6, Twirly 7, Vortex 8, Fire 9, Jet Sideways 11, Fractal
/// Omni 13, Fractal Uni 14. Particle Type: Line 1, Star 2, the spheres and
/// Bubble 4–7, Motion Polygon and Square 9–10, TriPolygon 11, QuadPolygon 12,
/// Textured Tri- and QuadPolygon 13–14, Tetrahedron 15, Cube 16, the lenses
/// 18–22, Textured Square 24, Textured Disc 25, Textured Faded Disc 26.
fn particle_world(id: u32, read: Read<'_>) -> bool {
    match id {
        54 => !on(read, 53),
        56 | 58 | 59 => !on(read, 55),
        57 => !on(read, 55) || menu(read, 56) == 1,
        95..=97 => !matches!(menu(read, 15), 2 | 3 | 6 | 7 | 8 | 14),
        // Floor Action: None, Ice, Glue, Bounce.
        67..=69 => menu(read, 66) != 4,
        41 => matches!(menu(read, 66), 3 | 4),
        24..=26 => menu(read, 23) == 1,
        42 | 43 => !matches!(menu(read, 23), 11..=16 | 25 | 26),
        71 => !matches!(menu(read, 23), 11..=16),
        45..=47 => !matches!(menu(read, 23), 13 | 14 | 24..=26),
        49 => !matches!(menu(read, 23), 25 | 26),
        // Birth Color, Death Color, Volume Shade: Transfer Mode Black Matte,
        // the textured polygons and lenses, and Color Map (Custom, Birth to
        // Death, Origin to Death, Birth to Origin, Origin Constant) or
        // Animation for each.
        29 | 30 | 40 => {
            let by_kind = matches!(menu(read, 23), 13 | 14 | 18..=22);
            let black_matte = menu(read, 39) == 4;
            let own = match id {
                29 => matches!(menu(read, 28), 1 | 3 | 5),
                30 => matches!(menu(read, 28), 1 | 4 | 5),
                _ => matches!(menu(read, 15), 2 | 8 | 14),
            };
            by_kind || black_matte || own
        }
        74..=78 => menu(read, 28) != 1,
        // Depth Cue Type: None, Fade, Fog.
        83 => menu(read, 82) == 1,
        84 => menu(read, 82) != 3,
        _ => false,
    }
}

/// AE's name for a row another parameter renames: Transform's first scale
/// row is Scale while Uniform Scale is on.
pub(super) fn label(match_name: &str, id: u32, read: Read<'_>) -> Option<String> {
    (match_name == "ADBE Geometry2" && id == 3 && on(read, 11)).then(|| {
        if crate::effects::chinese() {
            "缩放"
        } else {
            "Scale"
        }
        .into()
    })
}

/// Whether AE leaves the row's name blank: Transform's second scale row while
/// Uniform Scale is on.
pub(super) fn unnamed(match_name: &str, id: u32, read: Read<'_>) -> bool {
    match_name == "ADBE Geometry2" && id == 4 && on(read, 11)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};

    use super::*;

    /// The rows `match_name` greys with `set` over its defaults.
    fn greyed_ids(match_name: &str, set: &[(u32, Value)]) -> BTreeSet<u32> {
        let def = bae_effects::get(match_name).unwrap().def().clone();
        let set: HashMap<u32, Value> = set.iter().cloned().collect();
        let mut read = |id: u32| {
            set.get(&id)
                .cloned()
                .or_else(|| def.param(id).and_then(|p| p.default.clone()))
        };
        def.params
            .iter()
            .filter(|p| greyed(match_name, p.id, &mut read))
            .map(|p| p.id)
            .collect()
    }

    /// `"8-10 26"`: ids 8, 9, 10 and 26.
    fn ids(spec: &str) -> BTreeSet<u32> {
        spec.split_whitespace()
            .flat_map(|part| {
                let (a, b) = part.split_once('-').unwrap_or((part, part));
                a.parse().unwrap()..=b.parse().unwrap()
            })
            .collect()
    }

    #[test]
    fn roto_frozen_locks_propagation_but_keeps_matte_controls() {
        let frozen = Value::PrimRef(bae_model::PrimPath::new("/matte").unwrap());
        let disabled = greyed_ids(bae_vision::ROTO, &[(bae_vision::FROZEN, frozen)]);
        assert!(ids("1 2 4 7-10").is_subset(&disabled));
        assert!(ids("12 13 15 16").is_disjoint(&disabled));
        let live = greyed_ids(bae_vision::ROTO, &[]);
        assert!(ids("1 4").is_disjoint(&live));
    }

    /// Every effect's rows greyed at its defaults, as AE 26.2.1 shows them.
    #[test]
    fn defaults_grey_what_ae_greys() {
        let cases = [
            ("ADBE HUE SATURATION", "8-10"),
            ("ADBE Exposure2", "7-21"),
            ("ADBE Geometry2", "4"),
            ("ADBE Fractal Noise", "11-12 26"),
            ("ADBE Turbulent Displace", "9 13"),
            ("CC Toner", "6-7"),
            ("ADBE Fill", "3-4"),
            ("ADBE Stroke", "11"),
            ("CC Glass", "13"),
            ("CC Page Turn", "2"),
            ("CC Light Rays", "6 8"),
            ("CC Sphere", ""),
            ("ADBE Timewarp", "4 25-27"),
            ("ADBE ShadowHighlight", "2-3 5"),
            ("ADBE Photo Filter", "2"),
            ("ADBE PhotoFilterPS", "2"),
            ("ADBE Grid", "4-5"),
            ("ADBE Checkerboard", "3 5"),
            ("ADBE Radial Shadow", "7"),
            ("ADBE Roughen Edges", "10 13"),
            ("ADBE OFMotionBlur", ""),
            ("ADBE Spill2", "2-8"),
            ("ADBE RefineMatte2", "9-10 14 17 29"),
            ("ADBE RefineRBMatte", ""),
            ("APC CardWipeCam", "44 46 48 50 52 54 100"),
            ("ADBE Lumetri", ""),
            ("CC Particle Systems II", "19-21"),
            ("CSRainfall", ""),
            ("CSSnowfall", ""),
            ("APC Shatter", "88 90 92 94 96 98 148"),
            ("APC CardDanceCam", "82 84 86 88 90 92 114"),
            ("APC Radio Waves", "16 18 20 22 24 26 28 30 32 66 70 72"),
            ("ADBE Timecode", "3-4 8 13"),
            ("APC Vegas", "50 56"),
            ("CC Drizzle", "12"),
            ("CC Mr. Mercury", "21"),
            ("CC Force Motion Blur", ""),
            (
                "CC Particle World",
                "24-26 42-43 45-47 49 57 67-69 71 74-78 83-84 95-97",
            ),
        ];
        for (match_name, want) in cases {
            let def = bae_effects::get(match_name).unwrap().def().clone();
            let want = ids(want);
            for id in &want {
                assert!(
                    def.param(*id).is_some(),
                    "{match_name} has no parameter {id}"
                );
            }
            assert_eq!(greyed_ids(match_name, &[]), want, "{match_name}");
        }
    }

    /// The switches AE 26.2.1 was measured with and the rows each then greys.
    #[test]
    fn switches_grey_what_ae_greys() {
        let int = Value::Int;
        let cases = [
            (
                "ADBE Timewarp",
                vec![(1, int(1))],
                "4 6 8-10 12-16 18-20 25-27",
            ),
            ("ADBE Timewarp", vec![(2, int(2))], "3 25-27"),
            ("ADBE Timewarp", vec![(24, Value::Bool(true))], "4 26"),
            (
                "ADBE Timewarp",
                vec![(24, Value::Bool(true)), (25, int(1))],
                "4",
            ),
            ("ADBE ShadowHighlight", vec![(1, Value::Bool(false))], "4-5"),
            ("ADBE ShadowHighlight", vec![(4, Value::Float(1.0))], "2-3"),
            ("ADBE Photo Filter", vec![(1, int(20))], ""),
            ("ADBE Grid", vec![(2, int(2))], "3 5"),
            ("ADBE Grid", vec![(2, int(3))], "3"),
            (
                "ADBE Roughen Edges",
                vec![(1, int(6)), (12, Value::Bool(true))],
                "",
            ),
            ("ADBE OFMotionBlur", vec![(1, int(2))], "2-3"),
            ("ADBE Spill2", vec![(1, int(2))], ""),
            (
                "ADBE RefineMatte2",
                vec![(26, Value::Bool(true))],
                "9-10 14 17 27 29-30 33 35-36",
            ),
            (
                "ADBE RefineRBMatte",
                vec![(11, Value::Bool(false))],
                "2 12 19-20 22",
            ),
            (
                "APC CardWipeCam",
                vec![(28, int(2)), (64, int(3))],
                "30 32 34 36 38 40 42 56 58 60 62 98",
            ),
            (
                "ADBE Lumetri",
                vec![(3, Value::Bool(false))],
                "5-8 10-18 20 94",
            ),
            (
                "ADBE Lumetri",
                vec![(62, Value::Bool(true))],
                "5 18 22-23 25-33",
            ),
            (
                "ADBE Lumetri",
                vec![(37, Value::Bool(false))],
                "39 42 106 108 110 112-117",
            ),
            (
                "CC Particle World",
                vec![(15, int(2)), (23, int(25))],
                "40 57 67-69 71 74-78 83-84",
            ),
            (
                "CC Particle World",
                vec![(66, int(4)), (28, int(1)), (82, int(3))],
                "24-26 29-30 41-43 45-47 49 57 71 95-97",
            ),
            (
                "CC Particle Systems II",
                vec![(18, int(14)), (24, int(3))],
                "25-26",
            ),
            (
                "CC Particle Systems II",
                vec![(18, int(2)), (24, int(2))],
                "25",
            ),
            (
                "CC Particle Systems II",
                vec![(18, int(4)), (28, int(4))],
                "25-26",
            ),
            ("CSRainfall", vec![(16, Value::Bool(false))], "21"),
            ("CSSnowfall", vec![(26, Value::Bool(false))], "30"),
            (
                "APC Shatter",
                vec![(72, int(2)), (108, int(3))],
                "74 76 78 80 82 84 86 100 102 104 106 146",
            ),
            (
                "APC CardDanceCam",
                vec![(66, int(3)), (2, int(2))],
                "6 68 70 72 74 76 78 80 82 84 86 88 90 92 112 114",
            ),
            (
                "APC Radio Waves",
                vec![(14, Value::Bool(true))],
                "18 20 22 24 26 28 30 32 66 70 72",
            ),
            (
                "APC Radio Waves",
                vec![(2, int(2))],
                "8 10 12 14 16 66 68 72",
            ),
            (
                "APC Radio Waves",
                vec![(2, int(3))],
                "8 10 12 14 16 18 20 22 24 26 28 30 32 68 70",
            ),
            (
                "ADBE Timecode",
                vec![(9, int(3)), (10, Value::Bool(false))],
                "11",
            ),
            (
                "APC Vegas",
                vec![(52, int(2))],
                "2 4 6 10 12 14 16 44 46 48 54",
            ),
            (
                "ADBE Lumetri",
                vec![(68, Value::Bool(false))],
                "70-77 80-82 84 86-90",
            ),
            ("CC Drizzle", vec![(10, int(2))], "13"),
            ("CC Drizzle", vec![(22, int(2))], "8-13"),
            ("CC Mr. Mercury", vec![(19, int(2))], "22"),
            ("CC Mr. Mercury", vec![(31, int(2))], "17-22"),
            ("CC Force Motion Blur", vec![(2, Value::Bool(false))], "3 5"),
        ];
        for (match_name, set, want) in cases {
            assert_eq!(
                greyed_ids(match_name, &set),
                ids(want),
                "{match_name} {set:?}"
            );
        }
    }

    /// Transform's scale rows are Scale and an unnamed row while Uniform
    /// Scale is on, Scale Height and Scale Width when it is off.
    #[test]
    fn uniform_scale_renames_the_scale_rows() {
        let mut uniform = |_: u32| Some(Value::Bool(true));
        assert_eq!(
            label("ADBE Geometry2", 3, &mut uniform).as_deref(),
            Some("Scale")
        );
        assert!(unnamed("ADBE Geometry2", 4, &mut uniform));
        let mut separate = |_: u32| Some(Value::Bool(false));
        assert_eq!(label("ADBE Geometry2", 3, &mut separate), None);
        assert!(!unnamed("ADBE Geometry2", 4, &mut separate));
    }
}
