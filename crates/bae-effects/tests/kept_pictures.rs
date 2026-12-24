//! Still pictures stay on the GPU as small as they can be kept: 8 bits per channel as
//! the file has them, without what is transparent around them. What an effect gets of
//! one is all of it in half floats, as ever: what repeats, tiles or outlines a layer's
//! edges draws the same bits.

mod common;

use std::path::Path;
use std::sync::Arc;

use bae_model::{PrimPath, Time, Value};
use bae_render::input::TrackMatte;
use bae_render::testing::{read_pixels, with_pictures_kept_whole};
use bae_render::{
    BitDepth, FootageRef, LayerContent, RenderComp, RenderEffect, RenderLayer, RenderPurpose,
    RenderRequest, Renderer, RendererConfig, Resolution, TrackMatteMode,
};
use common::instance;
use glam::{DAffine2, DVec2};

const PICTURE: [u32; 2] = [240, 160];

/// A mottled spot with soft edges (`soft`), or one cut out hard.
fn write(path: &Path, soft: bool) {
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(path).unwrap()),
        PICTURE[0],
        PICTURE[1],
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut data = Vec::new();
    for y in 0..PICTURE[1] {
        for x in 0..PICTURE[0] {
            let far = ((f64::from(x) - 90.0) / 60.0).hypot((f64::from(y) - 70.0) / 45.0);
            let alpha = ((1.0 - far) * 4.0).clamp(0.0, 1.0) * 255.0;
            let alpha = if soft {
                alpha
            } else {
                f64::from(u8::from(alpha > 0.0)) * 255.0
            };
            data.extend([(x * 7 + y) as u8, (y * 5) as u8, (x ^ y) as u8, alpha as u8]);
        }
    }
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&data)
        .unwrap();
}

fn picture(name: &str, file: &Path) -> RenderLayer {
    let path = PrimPath::new(&format!("/comps/main/layers/{name}")).unwrap();
    let footage = FootageRef {
        asset: PrimPath::new("/assets/picture").unwrap(),
        name: "picture".into(),
        psd_layer: None,
        file_revision: 0,
        file: Some(file.to_owned()),
        size: None,
        alphabetical: false,
        range: None,
        source_time: Time::ZERO,
        sequence: None,
        blend: None,
        pass: None,
        proxy_of: None,
        color: Default::default(),
    };
    RenderLayer::new(path, LayerContent::Footage(footage))
}

fn renderer(gpu: &Arc<bae_gpu::GpuContext>) -> Renderer {
    let config = RendererConfig {
        frame_cache_bytes: 0,
        layer_cache: false,
        ..RendererConfig::default()
    };
    let mut renderer = Renderer::with_config(gpu.clone(), config);
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    renderer
}

#[test]
fn effects_get_all_of_a_picture() {
    let Some(gpu) = common::context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (mut whole, mut kept) = (renderer(&gpu), renderer(&gpu));
    let mut check = |what: &str, comp: &RenderComp| {
        for resolution in [Resolution::Full, Resolution::Half] {
            for depth in [BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32] {
                let request = RenderRequest {
                    resolution,
                    depth,
                    // (With the pipelines for each blend mode.)
                    purpose: RenderPurpose::Final,
                    ..RenderRequest::full()
                };
                let draw = |renderer: &mut Renderer| {
                    let frame = renderer.render_frame(comp, &request).unwrap();
                    assert!(frame.warnings.is_empty(), "{what}: {:?}", frame.warnings);
                    read_pixels(&gpu, &frame.image).unwrap()
                };
                let before = with_pictures_kept_whole(|| draw(&mut whole));
                let now = draw(&mut kept);
                assert!(before.iter().any(|p| p[3] > 0.0), "{what}: nothing to see");
                let other = before.iter().zip(&now).filter(|(a, b)| a != b).count();
                assert_eq!(other, 0, "{what}, {resolution:?}, {depth:?}: other pixels");
            }
        }
    };
    for soft in [true, false] {
        let file = dir.path().join(format!("{soft}.png"));
        write(&file, soft);
        let comp = |layers: Vec<RenderLayer>| {
            let main = PrimPath::new("/comps/main").unwrap();
            let mut comp = RenderComp::new(main, 260, 180);
            comp.layers = layers;
            comp
        };
        let placed = |change: &dyn Fn(&mut RenderLayer)| {
            let mut layer = picture("a", &file);
            layer.transform = DAffine2::from_translation(DVec2::new(12.0, 9.0));
            change(&mut layer);
            layer
        };
        let effect = |layer: &RenderLayer, name: &str, params: Vec<(u32, Value)>| RenderEffect {
            path: layer.path.child("fx").unwrap(),
            ..instance(name, params)
        };
        for name in [
            "ADBE Gaussian Blur 2",
            "ADBE Box Blur2",
            "ADBE Tile",
            "ADBE Mirror",
            "ADBE Offset",
            "ADBE Drop Shadow",
            "ADBE Glo2",
            "ADBE Geometry2",
            "ADBE Turbulent Displace",
            "ADBE Fill",
            "ADBE Simple Choker",
            "ADBE Easy Levels2",
        ] {
            let layer = placed(&|l| l.effects = vec![effect(l, name, Vec::new())]);
            check(name, &comp(vec![layer]));
        }
        // Repeat Edge Pixels: what is there at the picture's edges, which is nothing.
        let layer = placed(&|l| {
            let params = vec![(1, Value::Float(30.0)), (3, Value::Bool(true))];
            l.effects = vec![effect(l, "ADBE Gaussian Blur 2", params)];
        });
        check("a blur that repeats the edges", &comp(vec![layer]));
        // Shadow, stroke, inner glow.
        let styled = placed(&|l| {
            l.layer_styles = Some(RenderEffect {
                path: l.path.child("layer_styles").unwrap(),
                effect: bae_model::layer_styles::RENDER_ID.into(),
                enabled: true,
                params: [100, 400, 900].map(|id| (id, Value::Bool(true))).to_vec(),
            });
        });
        check("layer styles", &comp(vec![styled]));
        // Through its own silhouette, moved.
        let mut through = placed(&|l| {
            l.track_matte = Some(TrackMatte {
                layer: 1,
                mode: TrackMatteMode::Alpha,
            });
            l.effects = vec![effect(
                l,
                "ADBE Gaussian Blur 2",
                vec![(1, Value::Float(8.0))],
            )];
        });
        let mut matte = picture("matte", &file);
        matte.transform = DAffine2::from_translation(DVec2::new(40.0, 20.0));
        matte.visible = false;
        check(
            "behind a matte",
            &comp(vec![through.clone(), matte.clone()]),
        );
        through.effects.clear();
        check("behind a matte, as it is", &comp(vec![through, matte]));
    }
}
