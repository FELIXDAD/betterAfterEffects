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
    let size = [PATCHES.len() as u32, 1];
    let mut settings = EncodeSettings::new(path, codec, size[0], size[1], FrameRate::FPS_30);
    settings.bit_depth = bits;
    settings.alpha = AlphaMode::Premultiplied;
    let samples = PATCHES.map(|[r, g, b, a]| [r * a, g * a, b * a, a]);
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
