//! How footage enters a comp, against AE 26.2.1: EXR and float TIFF are linear
//! light (Interpret Footage ▸ Interpret As Linear Light), encoded for the
//! project's working space, and projects of 8 and 16 bits per channel clip
//! footage to 0–1 after that.
#![cfg(feature = "media")]

use std::path::Path;

use bae_media::export::{EncodeSettings, ExrCompression, TiffCompression, VideoCodec};
use bae_media::{AlphaMode, ColorInfo, CpuFrame, PixelAspect, PixelFormat};
use bae_model::{FrameRate, PrimPath, Value};
use bae_render::fixture::SceneBuilder;
use bae_render::{
    AnimEvaluator, BitDepth, CompEvaluator, LayerContent, RenderLayer, RenderRequest, Renderer,
    testing::read_pixels,
};

/// Straight colours, the last at half alpha.
const PATCHES: [[f32; 4]; 14] = [
    [0.0, 0.0, 0.0, 1.0],
    [0.01, 0.01, 0.01, 1.0],
    [0.1, 0.1, 0.1, 1.0],
    [0.2, 0.2, 0.2, 1.0],
    [0.5, 0.5, 0.5, 1.0],
    [0.8, 0.8, 0.8, 1.0],
    [1.0, 1.0, 1.0, 1.0],
    [2.0, 2.0, 2.0, 1.0],
    [10.0, 10.0, 10.0, 1.0],
    [-0.1, -0.1, -0.1, 1.0],
    [0.8, 0.1, 0.1, 1.0],
    [4.0, 0.1, 0.1, 1.0],
    [0.1, 0.4, 0.05, 1.0],
    [0.2, 0.2, 0.2, 0.5],
];

fn image(path: &Path, codec: VideoCodec, bits: u8) {
    picture(path, codec, bits, &PATCHES);
}

fn picture(path: &Path, codec: VideoCodec, bits: u8, patches: &[[f32; 4]]) {
    let size = [patches.len() as u32, 1];
    let mut settings = EncodeSettings::new(path, codec, size[0], size[1], FrameRate::FPS_30);
    settings.bit_depth = bits;
    settings.alpha = AlphaMode::Premultiplied;
    let samples = patches.iter();
    let samples: Vec<_> = samples
        .map(|[r, g, b, a]| [r * a, g * a, b * a, *a])
        .collect();
    let frame = CpuFrame {
        width: size[0],
        height: size[1],
        format: PixelFormat::Rgba32Float,
        data: samples
            .as_flattened()
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect(),
        alpha: AlphaMode::Premultiplied,
        color: ColorInfo::linear_bt709(),
        pixel_aspect: PixelAspect::SQUARE,
    };
    bae_media::export::write_image_file(&settings, path, &frame).unwrap();
}

/// The straight colours of the comp that shows `asset` alone.
fn shown(
    renderer: &mut Renderer,
    scene: &SceneBuilder,
    comp: &PrimPath,
    depth: BitDepth,
) -> Vec<[f32; 3]> {
    let time = bae_model::Time::ZERO;
    let comp = AnimEvaluator::new(None).evaluate(scene.stage(), comp, time);
    let request = RenderRequest {
        depth,
        ..RenderRequest::full()
    };
    let frame = renderer.render_frame(&comp.unwrap(), &request).unwrap();
    assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
    let pixels = read_pixels(renderer.gpu(), &frame.image).unwrap();
    let straight = |[r, g, b, a]: [f32; 4]| [r, g, b].map(|v| v / a.max(1e-6));
    pixels.into_iter().map(straight).collect()
}

/// `/project`'s working space (`OCIO`: OCIO color management) and gamma, the item's Interpret As Linear Light,
/// the file, and AE's red of each patch in a project of 16 bits per channel.
type Case = (&'static str, f64, &'static str, &'static str, [f32; 14]);

const GAMMA_24: [f32; 14] = [
    0.0, 0.1468, 0.3831, 0.5114, 0.7491, 0.9112, 1.0, 1.0, 1.0, 0.0, 0.9112, 1.0, 0.3831, 0.5114,
];
const SRGB: [f32; 14] = [
    0.0, 0.0999, 0.3492, 0.4845, 0.7353, 0.9063, 1.0, 1.0, 1.0, 0.0, 0.9063, 1.0, 0.3492, 0.4845,
];
const NUMBERS: [f32; 14] = [
    0.0, 0.01, 0.1, 0.2, 0.5, 0.8, 1.0, 1.0, 1.0, 0.0, 0.8, 1.0, 0.1, 0.2,
];
/// Primaries of Rec. 709 in Rec. 2020: the coloured patches move.
const REC2020: [f32; 14] = [
    0.0, 0.1468, 0.3831, 0.5114, 0.7491, 0.9112, 1.0, 1.0, 1.0, 0.0, 0.7731, 1.0, 0.5078, 0.5114,
];
/// The numbers taken as sRGB's.
const REC2020_OFF: [f32; 14] = [
    0.0, 0.0507, 0.1469, 0.2417, 0.5261, 0.8104, 1.0, 1.0, 1.0, 0.0, 0.6701, 1.0, 0.2875, 0.2417,
];

const REC2020_NAME: &str = "Rec.2020 Gamma 2.4";
const SRGB_NAME: &str = "sRGB IEC61966-2.1";

const CASES: [Case; 17] = [
    ("", 2.4, "on_32bpc", "half.exr", GAMMA_24),
    ("", 2.4, "on_32bpc", "float.exr", GAMMA_24),
    ("", 2.4, "on_32bpc", "float.tif", GAMMA_24),
    ("", 2.4, "on", "half.exr", GAMMA_24),
    ("", 2.4, "off", "half.exr", NUMBERS),
    ("", 2.4, "off", "float.tif", NUMBERS),
    // The working gamma 2.2 is sRGB's curve.
    ("", 2.2, "on_32bpc", "half.exr", SRGB),
    // AE has it in projects of 32 bits only.
    ("OCIO", 2.4, "on_32bpc", "half.exr", NUMBERS),
    ("OCIO", 2.4, "on", "float.tif", NUMBERS),
    (SRGB_NAME, 2.4, "on_32bpc", "half.exr", SRGB),
    (SRGB_NAME, 2.4, "on_32bpc", "float.tif", SRGB),
    (SRGB_NAME, 2.4, "off", "half.exr", NUMBERS),
    // A float TIFF says it is linear, whatever the setting.
    (SRGB_NAME, 2.4, "off", "float.tif", SRGB),
    (REC2020_NAME, 2.4, "on_32bpc", "half.exr", REC2020),
    (REC2020_NAME, 2.4, "on_32bpc", "float.tif", REC2020),
    (REC2020_NAME, 2.4, "off", "half.exr", REC2020_OFF),
    (REC2020_NAME, 2.4, "off", "float.tif", REC2020),
];

#[test]
fn linear_light_enters_a_comp_as_in_ae() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().join(name);
    image(&file("half.exr"), VideoCodec::Exr(ExrCompression::None), 16);
    image(
        &file("float.exr"),
        VideoCodec::Exr(ExrCompression::None),
        32,
    );
    image(
        &file("float.tif"),
        VideoCodec::Tiff(TiffCompression::None),
        32,
    );
    let mut renderer = Renderer::new(gpu);
    for (space, gamma, linear, name, ae) in CASES {
        let mut scene = SceneBuilder::new();
        let size = [PATCHES.len() as u32, 1];
        let rate = FrameRate::FPS_30;
        let comp = scene
            .comp("main", size[0], size[1], rate, rate.frame_to_time(1))
            .unwrap();
        let asset = scene
            .footage_asset("source", &file(name), None, Some(size))
            .unwrap();
        for (attr, value) in [("linear_light", linear), ("alpha_mode", "premultiplied")] {
            scene.set(&asset, attr, Value::Enum(value.into())).unwrap();
        }
        let project = scene.prim("/project", "Project").unwrap();
        let (space, ocio) = if space == "OCIO" {
            ("", true)
        } else {
            (space, false)
        };
        let working = Value::String(space.into());
        scene.set(&project, "working_space", working).unwrap();
        if ocio {
            let json = r#"{"colorManagementSystem":1,"ocioConfigurationFile":"ACES 1.2"}"#;
            let json = Value::String(json.into());
            scene.set(&project, "ae:colorManagement", json).unwrap();
        }
        let gamma_value = Value::Float(gamma);
        scene.set(&project, "ae:workingGamma", gamma_value).unwrap();
        scene
            .layer(&comp, "source", "footage", Some(&asset))
            .unwrap();
        let case = format!("{name}, {linear}, working space [{space}], gamma {gamma}");
        for depth in [BitDepth::Bpc8, BitDepth::Bpc16] {
            let got = shown(&mut renderer, &scene, &comp, depth);
            for (i, (got, ae)) in got.iter().zip(ae).enumerate() {
                assert!(
                    (got[0] - ae).abs() < 0.0015,
                    "{case}, {depth:?}, patch {i}: {got:?}, AE {ae}"
                );
            }
        }
        // 32 bits: nothing is clipped. AE writes 2, 10 and −0.1 back as they
        // were into a file of linear light, from numbers of its own curve.
        let got = shown(&mut renderer, &scene, &comp, BitDepth::Float32);
        let output = bae_render::export::output_color(scene.stage(), true);
        for i in [7, 8, 9] {
            let written = match &output {
                Some(t) => t.apply(got[i])[0],
                None => got[i][0],
            };
            let linear_file = ocio || linear != "off" || (!space.is_empty() && name == "float.tif");
            let ae = match (linear_file, space.is_empty(), i) {
                (true, ..) => PATCHES[i][0],
                (false, true, 7) => 5.278,
                (false, true, 8) => 251.185,
                (false, true, _) => -0.004,
                (false, false, 7) => 5.0199,
                (false, false, 8) => 233.268,
                (false, false, _) => -0.01,
            };
            // Above 1 AE's sRGB curve is a table's: 1 to 4 % brighter.
            let tolerance = if linear_file { 0.002 } else { 0.045 };
            assert!(
                (written - ae).abs() <= 0.0005 + ae.abs() * tolerance,
                "{case}, 32 bits, patch {i}: {written}, AE {ae}"
            );
        }
    }
}

/// sRGB's numbers of a picture (greys, the primaries, mixed colors).
const COLORS: [[f64; 3]; 12] = [
    [0.01, 0.01, 0.01],
    [0.1, 0.1, 0.1],
    [0.2, 0.2, 0.2],
    [0.5, 0.5, 0.5],
    [0.8, 0.8, 0.8],
    [1.0, 1.0, 1.0],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.8, 0.1, 0.1],
    [0.1, 0.4, 0.05],
    [0.2, 0.3, 0.9],
];

/// A project of a gamma 2.4 working space: its name, whether it is linearized, and
/// what After Effects 26.2.1 writes of [`COLORS`] at 32 bits per channel (an output
/// module's numbers are the working space's own): the picture alone, and at 50 %
/// over a solid 0.2, 0.6, 0.9. At 8 and 16 bits it writes the same, to a step. (Not
/// of a PNG with a cICP chunk in a linearized project: that is black there.)
type Gamma24 = (&'static str, bool, [[[f64; 3]; 12]; 2]);
#[allow(clippy::approx_constant)] // (0.5235 is no sixth of pi.)
const SPACES_OF_GAMMA_24: [Gamma24; 4] = [
    (
        "Rec.709 Gamma 2.4",
        false,
        [
            [
                [0.0506, 0.0506, 0.0506],
                [0.1469, 0.1469, 0.1469],
                [0.2417, 0.2417, 0.2417],
                [0.5261, 0.5261, 0.5261],
                [0.8104, 0.8104, 0.8104],
                [1.0000, 1.0000, 1.0000],
                [1.0000, 0.0000, 0.0000],
                [0.0000, 1.0000, 0.0000],
                [0.0000, 0.0000, 1.0000],
                [0.8104, 0.1469, 0.1469],
                [0.1469, 0.4313, 0.0995],
                [0.2417, 0.3365, 0.9052],
            ],
            [
                [0.1253, 0.3253, 0.4753],
                [0.1735, 0.3735, 0.5235],
                [0.2209, 0.4209, 0.5709],
                [0.3630, 0.5630, 0.7130],
                [0.5052, 0.7052, 0.8552],
                [0.6000, 0.8000, 0.9500],
                [0.6000, 0.3000, 0.4500],
                [0.1000, 0.8000, 0.4500],
                [0.1000, 0.3000, 0.9500],
                [0.5052, 0.3735, 0.5235],
                [0.1735, 0.5156, 0.4998],
                [0.2209, 0.4682, 0.9026],
            ],
        ],
    ),
    (
        "Rec.709 Gamma 2.4",
        true,
        [
            [
                [0.0506, 0.0506, 0.0506],
                [0.1469, 0.1469, 0.1469],
                [0.2417, 0.2417, 0.2417],
                [0.5261, 0.5261, 0.5261],
                [0.8104, 0.8104, 0.8104],
                [1.0000, 1.0000, 1.0000],
                [1.0000, 0.0000, 0.0000],
                [0.0000, 1.0000, 0.0000],
                [0.0000, 0.0000, 1.0000],
                [0.8104, 0.1469, 0.1469],
                [0.1469, 0.4313, 0.0995],
                [0.2417, 0.3365, 0.9052],
            ],
            [
                [0.3837, 0.6059, 0.7172],
                [0.3910, 0.6097, 0.7203],
                [0.4084, 0.6192, 0.7278],
                [0.5188, 0.6876, 0.7836],
                [0.6840, 0.8094, 0.8880],
                [0.8083, 0.9112, 0.9789],
                [0.8083, 0.6055, 0.7170],
                [0.3831, 0.9112, 0.7170],
                [0.3831, 0.6055, 0.9789],
                [0.6840, 0.6097, 0.7203],
                [0.3910, 0.6582, 0.7183],
                [0.4084, 0.6353, 0.9316],
            ],
        ],
    ),
    (
        "Rec.2020 Gamma 2.4",
        false,
        [
            [
                [0.0506, 0.0506, 0.0506],
                [0.1469, 0.1469, 0.1469],
                [0.2417, 0.2417, 0.2417],
                [0.5261, 0.5261, 0.5261],
                [0.8104, 0.8104, 0.8104],
                [1.0000, 1.0000, 1.0000],
                [0.8235, 0.3284, 0.1804],
                [0.6295, 0.9657, 0.3633],
                [0.2704, 0.1548, 0.9551],
                [0.6701, 0.2895, 0.1949],
                [0.2875, 0.4175, 0.1756],
                [0.3473, 0.3465, 0.8681],
            ],
            [
                [0.1253, 0.3253, 0.4753],
                [0.1735, 0.3735, 0.5235],
                [0.2209, 0.4209, 0.5709],
                [0.3630, 0.5630, 0.7130],
                [0.5052, 0.7052, 0.8552],
                [0.6000, 0.8000, 0.9500],
                [0.5117, 0.4642, 0.5402],
                [0.4148, 0.7828, 0.6316],
                [0.2352, 0.3774, 0.9276],
                [0.4351, 0.4448, 0.5474],
                [0.2438, 0.5088, 0.5378],
                [0.2737, 0.4733, 0.8841],
            ],
        ],
    ),
    (
        "Rec.2020 Gamma 2.4",
        true,
        [
            [
                [0.0506, 0.0506, 0.0506],
                [0.1469, 0.1469, 0.1469],
                [0.2417, 0.2417, 0.2417],
                [0.5261, 0.5261, 0.5261],
                [0.8104, 0.8104, 0.8104],
                [1.0000, 1.0000, 1.0000],
                [0.8235, 0.3284, 0.1804],
                [0.6295, 0.9657, 0.3633],
                [0.2704, 0.1548, 0.9551],
                [0.6701, 0.2895, 0.1949],
                [0.2875, 0.4175, 0.1756],
                [0.3473, 0.3465, 0.8681],
            ],
            [
                [0.3837, 0.6059, 0.7172],
                [0.3910, 0.6097, 0.7203],
                [0.4084, 0.6192, 0.7278],
                [0.5188, 0.6876, 0.7836],
                [0.6840, 0.8094, 0.8880],
                [0.8083, 0.9112, 0.9789],
                [0.6923, 0.6337, 0.7224],
                [0.5747, 0.8918, 0.7454],
                [0.4157, 0.6103, 0.9561],
                [0.5981, 0.6265, 0.7235],
                [0.4206, 0.6544, 0.7220],
                [0.4401, 0.6374, 0.9141],
            ],
        ],
    ),
];

/// A project's picture of `colors` (sRGB's numbers, 16 bits) in a working space, as an
/// output module writes it: alone, and at 50 % over a solid 0.2, 0.6, 0.9.
struct InSpace {
    dir: tempfile::TempDir,
    size: [u32; 2],
    /// The colors that have a channel without light.
    traces: Vec<usize>,
    renderer: Renderer,
}

impl InSpace {
    fn new(gpu: std::sync::Arc<bae_gpu::GpuContext>, colors: &[[f64; 3]]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("colors.png");
        let size = [colors.len() as u32, 1];
        let mut settings =
            EncodeSettings::new(&file, VideoCodec::Png, size[0], size[1], FrameRate::FPS_30);
        settings.bit_depth = 16;
        let frame = CpuFrame {
            width: size[0],
            height: size[1],
            format: PixelFormat::Rgba16,
            data: colors
                .iter()
                .flat_map(|[r, g, b]| [*r, *g, *b, 1.0])
                .flat_map(|v| ((v * 65535.0).round() as u16).to_ne_bytes())
                .collect(),
            alpha: AlphaMode::Straight,
            color: ColorInfo::srgb(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        bae_media::export::write_image_file(&settings, &file, &frame).unwrap();
        let pure = |c: &[f64; 3]| c.contains(&0.0) && c.contains(&1.0);
        Self {
            traces: (0..colors.len()).filter(|i| pure(&colors[*i])).collect(),
            dir,
            size,
            renderer: Renderer::new(gpu),
        }
    }

    /// `ae`: what After Effects writes, by whether the solid is there and the depth.
    fn compare(&mut self, space: &str, linearize: bool, ae: &[(bool, BitDepth, Vec<[f64; 3]>)]) {
        let mut scene = SceneBuilder::new();
        let rate = FrameRate::FPS_30;
        let project = scene.prim("/project", "Project").unwrap();
        let name = Value::String(space.into());
        scene.set(&project, "working_space", name).unwrap();
        scene
            .set(&project, "linearize", Value::Bool(linearize))
            .unwrap();
        let ([w, h], file) = (self.size, self.dir.path().join("colors.png"));
        let asset = scene.footage_asset("source", &file, None, Some([w, h]));
        let asset = asset.unwrap();
        let comps = [("alone", false), ("over", true)].map(|(comp, half)| {
            let comp = scene.comp(comp, w, h, rate, rate.frame_to_time(1)).unwrap();
            let layer = scene.layer(&comp, "source", "footage", Some(&asset));
            if half {
                let half = Value::Float(50.0);
                scene
                    .set(&layer.unwrap(), "transform:opacity", half)
                    .unwrap();
                scene
                    .solid_layer(&comp, "solid", [0.2, 0.6, 0.9, 1.0], [w, h], [0.0; 2])
                    .unwrap();
            }
            comp
        });
        let output = bae_render::export::output_color(scene.stage(), false);
        let working = bae_color::ae_working_space(space).unwrap();
        let curve = working.transfer().unwrap();
        let traces = &self.traces;
        for (over, depth, ae) in ae {
            let got = shown(
                &mut self.renderer,
                &scene,
                &comps[usize::from(*over)],
                *depth,
            );
            assert_eq!(got.len(), ae.len());
            for (i, (got, ae)) in got.iter().zip(ae).enumerate() {
                let written = output.as_ref().map_or(*got, |t| t.apply(*got));
                for (ours, ae) in written.map(f64::from).into_iter().zip(ae) {
                    let step = if *depth == BitDepth::Bpc8 {
                        1.0 / 255.0
                    } else {
                        0.0
                    };
                    // As far apart as a step of the buffer: linear light has few
                    // steps in the dark.
                    let light = |v: f64| {
                        if linearize {
                            curve.decode(v.max(0.0))
                        } else {
                            v
                        }
                    };
                    // Where a channel has no light, AE's matrices of whole numbers leave a
                    // trace, which a curve makes visible: up to 0.0096 in P3 D65 Gamma 2.6,
                    // half of it over the solid.
                    let trace = if *over { 0.005 } else { 0.01 };
                    let trace = traces.contains(&i) && (ours - ae).abs() <= trace;
                    let near = (light(ours) - light(*ae)).abs() <= step + 0.0015
                        // (Of 8 bits AE writes codes of 8 bits.)
                        || (ours - ae).abs() <= step * 0.5 + 0.0015
                        || trace;
                    assert!(
                        near,
                        "{space}, linearized {linearize}, over the solid {over}, {depth:?}, patch {i}: {written:?}, AE {ae:?}"
                    );
                }
            }
        }
    }
}

/// A project OCIO manages the colours of (ACES 1.2, working in ACEScg, 32 bits per channel), as
/// `sampleImage` of After Effects 26.2.1 reads it: an EXR in the space it gives every file
/// (ACES2065-1), a PNG called an sRGB texture, and two solids, the upper at 50 %: numbers of the
/// working space.
#[test]
fn ocio_projects_are_after_effects() {
    const FLOATS: [[f32; 4]; 8] = [
        [0.18, 0.18, 0.18, 1.0],
        [1.0, 1.0, 1.0, 1.0],
        [4.0, 0.5, 0.1, 1.0],
        [0.02, 0.3, 2.5, 1.0],
        [0.35, 0.6, 0.25, 1.0],
        [0.0, 0.0, 0.0, 1.0],
        [-0.1, 0.5, 0.2, 1.0],
        [16.0, 16.0, 16.0, 1.0],
    ];
    const NUMBERS: [[f32; 4]; 8] = [
        [0.18, 0.18, 0.18, 1.0],
        [1.0, 1.0, 1.0, 1.0],
        [0.9, 0.2, 0.05, 1.0],
        [0.05, 0.5, 0.8, 1.0],
        [0.35, 0.6, 0.25, 1.0],
        [0.0, 0.0, 0.0, 1.0],
        [0.5, 0.5, 0.5, 1.0],
        [1.0, 0.0, 0.0, 1.0],
    ];
    const LIGHT: [[f32; 3]; 8] = [
        [0.18, 0.18, 0.18],
        [1.0, 1.0, 1.0],
        [5.666, 0.2719, 0.13],
        [-0.5792, 0.1021, 2.4926],
        [0.3124, 0.654, 0.2487],
        [0.0, 0.0, 0.0],
        [-0.3064, 0.5758, 0.1957],
        [16.0, 16.0, 16.0],
    ];
    const TEXTURE: [[f32; 3]; 8] = [
        [0.0273, 0.0273, 0.0273],
        [1.0, 1.0, 1.0],
        [0.4966, 0.0859, 0.0234],
        [0.1044, 0.2062, 0.5489],
        [0.1718, 0.2996, 0.0816],
        [0.0, 0.0, 0.0],
        [0.2159, 0.2159, 0.2159],
        [0.6131, 0.0702, 0.0206],
    ];
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().join(name);
    let exr = VideoCodec::Exr(ExrCompression::Zip);
    picture(&file("light.exr"), exr, 32, &FLOATS);
    picture(&file("texture.png"), VideoCodec::Png, 8, &NUMBERS);
    let mut renderer = Renderer::new(gpu);
    let cases: [(&str, &str, [[f32; 3]; 8]); 3] = [
        ("light.exr", "", LIGHT),
        ("texture.png", "Utility/Utility - sRGB - Texture", TEXTURE),
        ("", "", [[0.59, 0.25, 0.45]; 8]),
    ];
    for (name, space, ae) in cases {
        let mut scene = SceneBuilder::new();
        let rate = FrameRate::FPS_30;
        let project = scene.prim("/project", "Project").unwrap();
        for (attr, value) in [
            ("working_space", "ACES/ACES - ACEScg"),
            (
                "ae:colorManagement",
                r#"{"colorManagementSystem":1,"ocioConfigurationFile":"ACES 1.2"}"#,
            ),
        ] {
            let value = Value::String(value.into());
            scene.set(&project, attr, value).unwrap();
        }
        let comp = scene
            .comp("main", 8, 1, rate, rate.frame_to_time(1))
            .unwrap();
        if name.is_empty() {
            let half = scene.solid_layer(&comp, "half", [1.0, 0.0, 0.0, 1.0], [8, 1], [0.0; 2]);
            let opacity = Value::Float(50.0);
            scene
                .set(&half.unwrap(), "transform:opacity", opacity)
                .unwrap();
            scene
                .solid_layer(&comp, "solid", [0.18, 0.5, 0.9, 1.0], [8, 1], [0.0; 2])
                .unwrap();
        } else {
            let asset = scene
                .footage_asset("source", &file(name), None, Some([8, 1]))
                .unwrap();
            let space = Value::String(space.into());
            scene.set(&asset, "color_space", space).unwrap();
            scene
                .layer(&comp, "source", "footage", Some(&asset))
                .unwrap();
        }
        let got = shown(&mut renderer, &scene, &comp, BitDepth::Float32);
        for (i, (got, ae)) in got.iter().zip(ae).enumerate() {
            for (got, ae) in got.iter().zip(ae) {
                let near = (got - ae).abs() <= 0.0008 * ae.abs().max(1.0);
                assert!(near, "{name}, colour {i}: {got}, AE {ae}");
            }
        }
        // An output module that writes what the viewer shows, or a colour space (AE's numbers
        // of 0.18, 0.5, 0.9), and one that does not say.
        let to = |space| bae_render::export::output_color_in(scene.stage(), false, space);
        for (space, ae) in [
            ("ACES/Rec.709", [0.0, 0.683100, 0.813331]),
            ("Output/Output - sRGB", [0.0, 0.665670, 0.803063]),
        ] {
            let got = to(space).unwrap().apply([0.18, 0.5, 0.9]);
            let near = |(got, ae): (&f32, f32)| (got - ae).abs() < 0.0005;
            assert!(got.iter().zip(ae).all(near), "{space}: {got:?}");
        }
        assert_eq!(to("Nowhere"), None);
        // Exports have the working space's own numbers.
        assert_eq!(bae_render::export::output_color(scene.stage(), true), None);
        assert_eq!(bae_render::export::output_color(scene.stage(), false), None);
    }
}

/// Footage goes into the working spaces "Rec.709 Gamma 2.4" and "Rec.2020 Gamma
/// 2.4" and comes out of them as in After Effects, at every depth, linearized
/// (layers then blend in linear light) and not.
#[test]
fn working_spaces_of_gamma_2_4_are_after_effects() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut project = InSpace::new(gpu, &COLORS);
    for (space, linearize, [alone, over]) in SPACES_OF_GAMMA_24 {
        let depths = [BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32];
        let ae = depths.map(|d| [(false, d, alone.to_vec()), (true, d, over.to_vec())]);
        project.compare(space, linearize, &ae.concat());
    }
}

/// The same for P3 D65, Rec. 2100 PQ and HLG, and ACEScct (whose white is not neutral:
/// that is After Effects' too).
#[test]
fn wide_and_hdr_working_spaces_are_after_effects() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let measured = include_str!("../../bae-color/tests/data/ae_working_spaces.json");
    let measured: serde_json::Value = serde_json::from_str(measured).unwrap();
    let colors =
        |v: &serde_json::Value| -> Vec<[f64; 3]> { serde_json::from_value(v.clone()).unwrap() };
    let mut project = InSpace::new(gpu, &colors(&measured["patches"]));
    for case in measured["composited"].as_array().unwrap() {
        let depth = match case["depth"].as_u64() {
            Some(8) => BitDepth::Bpc8,
            Some(16) => BitDepth::Bpc16,
            _ => BitDepth::Float32,
        };
        let space = case["space"].as_str().unwrap();
        let ae =
            [(false, "alone"), (true, "over")].map(|(over, ae)| (over, depth, colors(&case[ae])));
        project.compare(space, case["linearized"] == true, &ae);
    }
}

/// An environment light's picture is not clipped: After Effects 26.2.1 lights a
/// model alike in projects of 8 and 32 bits.
#[test]
fn an_environment_light_keeps_what_is_above_white() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sky.exr");
    image(&file, VideoCodec::Exr(ExrCompression::None), 16);
    let mut scene = SceneBuilder::new();
    let rate = FrameRate::FPS_30;
    let comp = scene.comp("main", 64, 64, rate, rate.frame_to_time(1));
    let comp = comp.unwrap();
    let size = Some([PATCHES.len() as u32, 1]);
    let asset = scene.footage_asset("sky", &file, None, size).unwrap();
    let light = scene.layer(&comp, "light", "light", None).unwrap();
    let sky = scene.layer(&comp, "sky", "footage", Some(&asset)).unwrap();
    for (prim, attr, value) in [
        (&light, "light:type", Value::Enum("environment".into())),
        (&light, "light:source", Value::PrimRef(sky.clone())),
        (&light, "light:intensity", Value::Float(20.0)),
        (&sky, "enabled", Value::Bool(false)),
    ] {
        scene.set(prim, attr, value).unwrap();
    }
    let mut eval = AnimEvaluator::new(None);
    let mut comp = eval
        .evaluate(scene.stage(), &comp, bae_model::Time::ZERO)
        .unwrap();
    let mut ball = RenderLayer::new(
        PrimPath::new("/comps/main/layers/ball").unwrap(),
        LayerContent::Mesh(Box::new(bae_anim::MeshState {
            shape: "sphere".into(),
            width: 200.0,
            height: 200.0,
            depth: 200.0,
            length: 200.0,
            radius: 24.0,
            sides: 48.0,
            ring_radius: 100.0,
            pipe_radius: 20.0,
            ring_sides: 48.0,
            pipe_sides: 48.0,
            top_radius: 0.0,
            bottom_radius: 100.0,
            top_cap: true,
            bottom_cap: true,
            slice_start: 0.0,
            slice_end: 360.0,
            invert_slice: false,
            smoothing_angle: 40.0,
            slice_caps: true,
            caps: true,
            bevel_radius: 0.0,
            bevel_sides: 20.0,
            bevel_top_radius: 0.0,
            bevel_top_sides: 20.0,
            bevel_bottom_radius: 0.0,
            bevel_bottom_sides: 20.0,
            corner_radius: 1.0,
            corner_sides: 20.0,
            base_color: [0.8, 0.8, 0.8, 1.0],
            roughness: 30.0,
            metallic: 30.0,
            emission_color: [1.0; 4],
            emission_intensity: 0.0,
        })),
    );
    ball.matrix_3d = Some(glam::DMat4::from_translation(glam::DVec3::new(
        32., 32., 0.,
    )));
    comp.layers.push(ball);
    let mut renderer = Renderer::new(gpu);
    let [eight, sixteen, float] =
        [BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32].map(|depth| {
            let request = RenderRequest {
                depth,
                ..RenderRequest::full()
            };
            let frame = renderer.render_frame(&comp, &request).unwrap();
            read_pixels(renderer.gpu(), &frame.image).unwrap()[32 * 64 + 32]
        });
    assert!(float[0] > 0.1 && float[0] < 1.0, "{float:?}");
    for got in [eight, sixteen] {
        assert!((got[0] - float[0]).abs() < 0.005, "{got:?}, not {float:?}");
    }
    // Nor does the light see what is done to the layer.
    let sky = PrimPath::new("/comps/main/layers/sky").unwrap();
    let sky = comp.layers.iter_mut().find(|l| l.path == sky).unwrap();
    sky.masks.push(bae_render::RenderMask {
        path: PrimPath::new("/comps/main/layers/sky/masks/m").unwrap(),
        shape: bae_render::fixture::rect_path(0., 0., 3., 1.),
        mode: bae_render::MaskMode::Add,
        inverted: false,
        opacity: 1.,
        feather: [0.; 2],
        expansion: 0.,
        linear_falloff: false,
        motion: Vec::new(),
    });
    let frame = renderer
        .render_frame(&comp, &RenderRequest::full())
        .unwrap();
    let got = read_pixels(renderer.gpu(), &frame.image).unwrap()[32 * 64 + 32];
    assert!(
        (got[0] - float[0]).abs() < 0.005,
        "masked: {got:?}, not {float:?}"
    );
}

/// A depth in millimetres as an EXR and a TIFF of 32-bit floats, in a project of 32
/// bits per channel: the numbers AE 26.2.1 has in the comp (`sampleImage`), encoded for
/// its working gamma of 2.4. Half floats end at 65504, which is 101.574 there, and have
/// 60017 and 60033 as 60000 and 60032. In 16 bits all of it is white, as before.
#[test]
fn depths_past_half_floats_stay_in_projects_of_32_bits() {
    const DEPTHS: [(f32, f64); 10] = [
        (0.5, 0.749153),
        (1.0, 1.0),
        (60000.0, 97.926773),
        (60017.0, 97.938332),
        (60033.0, 97.949211),
        (65504.0, 101.574196),
        (70000.0, 104.422958),
        (1475000.0, 371.823273),
        (-1475000.0, -371.823273),
        (3.0e9, 8888.133789),
    ];
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let rate = FrameRate::FPS_30;
    let size = [DEPTHS.len() as u32, 1];
    let mut renderer = Renderer::new(gpu);
    let full = renderer.work_format(&RenderRequest {
        depth: BitDepth::Float32,
        ..RenderRequest::full()
    }) == bae_gpu::wgpu::TextureFormat::Rgba32Float;
    for (name, codec, sequence) in [
        ("still.exr", VideoCodec::Exr(ExrCompression::None), false),
        ("still.tif", VideoCodec::Tiff(TiffCompression::None), false),
        ("moving_0.exr", VideoCodec::Exr(ExrCompression::None), true),
    ] {
        let path = dir.path().join(name);
        let mut settings = EncodeSettings::new(&path, codec, size[0], size[1], rate);
        settings.bit_depth = 32;
        settings.alpha = AlphaMode::Premultiplied;
        let pixels = DEPTHS.iter().flat_map(|(v, _)| [*v, *v, *v, 1.0]);
        let frame = CpuFrame {
            width: size[0],
            height: size[1],
            format: PixelFormat::Rgba32Float,
            data: pixels.flat_map(f32::to_ne_bytes).collect(),
            alpha: AlphaMode::Premultiplied,
            color: ColorInfo::linear_bt709(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        bae_media::export::write_image_file(&settings, &path, &frame).unwrap();
        let mut scene = SceneBuilder::new();
        let comp = scene
            .comp("main", size[0], size[1], rate, rate.frame_to_time(1))
            .unwrap();
        let asset = scene
            .footage_asset("source", &path, None, Some(size))
            .unwrap();
        if sequence {
            for (attr, value) in [
                ("kind", Value::Enum("sequence".into())),
                ("frame_rate", Value::FrameRate(rate)),
                ("duration", Value::Time(rate.frame_to_time(1))),
                ("sequence:first_frame", Value::Int(0)),
                ("sequence:pattern", Value::String("moving_#.exr".into())),
            ] {
                scene.set(&asset, attr, value).unwrap();
            }
        }
        let project = scene.prim("/project", "Project").unwrap();
        let gamma = Value::Float(2.4);
        scene.set(&project, "ae:workingGamma", gamma).unwrap();
        (scene.layer(&comp, "source", "footage", Some(&asset))).unwrap();
        for (got, (depth, ae)) in shown(&mut renderer, &scene, &comp, BitDepth::Float32)
            .iter()
            .zip(DEPTHS)
        {
            let ae = if full {
                ae
            } else {
                ae.clamp(-101.574, 101.574)
            };
            let near = if full { 3e-5 } else { 6e-4 };
            let off = (f64::from(got[0]) - ae).abs();
            assert!(off <= ae.abs() * near, "{name}, {depth}: {got:?}, AE {ae}");
        }
        for (got, (depth, _)) in shown(&mut renderer, &scene, &comp, BitDepth::Bpc16)
            .iter()
            .zip(DEPTHS)
        {
            let ae = [0.0, 0.7491, 1.0][usize::from(depth > 0.) + usize::from(depth > 0.5)];
            assert!((got[0] - ae).abs() < 0.0015, "{name}, {depth}: {got:?}");
        }
    }
}
