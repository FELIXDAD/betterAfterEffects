mod common;

use bae_media::{FrameCache, MediaFormats, MediaGpu, MediaLibrary};
use bae_model::{Time, Value};
use bae_render::{EffectParams, SourceRequest, footage::FootageSource, testing};
use common::{Pixels, context, instance};
use exr::prelude::*;
use std::sync::Arc;

#[test]
fn multipart_depth_reaches_registered_effects_without_half_quantization() {
    let Some(gpu) = context() else {
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("passes.exr");
    let part = |name: &str, samples: Vec<(&str, FlatSamples)>| {
        Layer::new(
            (2, 1),
            LayerAttributes::named(name),
            Encoding::FAST_LOSSLESS,
            AnyChannels::sort(
                samples
                    .into_iter()
                    .map(|(n, v)| AnyChannel::new(n, v))
                    .collect(),
            ),
        )
    };
    let beauty = part(
        "Beauty",
        ["R", "G", "B"]
            .map(|c| (c, FlatSamples::F32(vec![0.5, 0.75])))
            .to_vec(),
    );
    let depth = part(
        "Depth",
        vec![
            ("Z", FlatSamples::F32(vec![100000., 100001.])),
            (
                "Coverage",
                FlatSamples::F16(vec![f16::from_f32(0.25), f16::from_f32(0.5)]),
            ),
        ],
    );
    Image::from_layers(
        ImageAttributes::with_size((2, 1)),
        smallvec::smallvec![beauty, depth],
    )
    .write()
    .to_file(&path)
    .unwrap();
    let library = Arc::new(MediaLibrary::new(
        MediaFormats::builtin(),
        Arc::new(FrameCache::new(1 << 20)),
    ));
    let source = FootageSource::open(
        library,
        Arc::new(MediaGpu::new(gpu.clone())),
        &path,
        None,
        None,
    )
    .unwrap();
    let roi = bae_render::IRect::from_size(2, 1);
    let input = testing::render_source(
        &gpu,
        &source,
        &SourceRequest {
            roi,
            scale: 1.,
            time: Time::ZERO,
        },
    )
    .unwrap();
    // The beauty pass is the image, not a channel; nothing is uploaded until
    // an effect asks.
    let channels = input.channels.clone().unwrap();
    let names: Vec<_> = channels
        .info
        .channels
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, ["B", "G", "R", "Depth.Coverage", "Depth.Z"]);
    assert_eq!(channels.byte_size(), 0);
    for (name, values, expected) in [
        (
            "ADBE AUX CHANNEL EXTRACT",
            vec![(2, Value::Float(100000.)), (3, Value::Float(100001.))],
            [[0., 0., 0., 1.], [1.; 4]],
        ),
        (
            "ADBE DEPTH MATTE",
            vec![(1, Value::Float(100000.5))],
            [[0.; 4], [0.75, 0.75, 0.75, 1.]],
        ),
        (
            "ADBE FOG_3D",
            vec![(2, Value::Float(100000.)), (3, Value::Float(100001.))],
            [[0.5, 0.5, 0.5, 1.], [1.; 4]],
        ),
        (
            "ADBE DEPTH FIELD",
            vec![],
            [[0.5, 0.5, 0.5, 1.], [0.75, 0.75, 0.75, 1.]],
        ),
        // A half channel, kept at 16 bits.
        (
            "ADBE AUX CHANNEL EXTRACT",
            vec![(1, Value::Int(5))],
            [[0.25, 0.25, 0.25, 1.], [0.5, 0.5, 0.5, 1.]],
        ),
    ] {
        let inst = instance(name, values);
        let out = testing::render_effect(
            &gpu,
            bae_effects::get(name).unwrap().effect().as_ref(),
            &EffectParams::new(&inst),
            &input,
            roi,
        )
        .unwrap();
        assert_eq!(Pixels::download(&gpu, &out).data, expected, "{name}");
    }
    // One float and one half plane of 2×1.
    assert!(channels.byte_size() <= 2 * (4 + 2));
}

#[test]
fn ranked_mattes_and_integer_ids_survive_the_import_path() {
    use bae_effects::exr_controls::{self, CryptoSelection, IdChannel, Routing};
    let Some(gpu) = context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("channels.0001.exr");
    let mut attrs = LayerAttributes::named("Scene");
    attrs.other.insert(
        Text::from("cryptomatte/1234567/name"),
        AttributeValue::Text(Text::from("CryptoObject")),
    );
    attrs.other.insert(
        Text::from("cryptomatte/1234567/manifest"),
        AttributeValue::Text(Text::from(r#"{"Ball":"3f800000","Cube":"40000000"}"#)),
    );
    // A second key naming the same pass must not fail the import.
    attrs.other.insert(
        Text::from("cryptomatte/89abcde/name"),
        AttributeValue::Text(Text::from("CryptoObject")),
    );
    let mut channels = smallvec::smallvec![
        AnyChannel::new("ObjectID", FlatSamples::U32(vec![16777216, 16777217])),
        AnyChannel::new("MaterialID", FlatSamples::U32(vec![5, 6])),
    ];
    for (name, values) in [
        ("R", [1., 1.]),
        ("G", [1., 1.]),
        ("B", [1., 1.]),
        ("A", [1., 1.]),
        ("CryptoObject00.R", [1., 2.]),
        ("CryptoObject00.G", [0.7, 1.]),
        ("CryptoObject00.B", [2., 0.]),
        ("CryptoObject00.A", [0.2, 0.]),
        ("CryptoObject01.R", [2., 0.]),
        ("CryptoObject01.G", [0.1, 0.]),
    ] {
        channels.push(AnyChannel::new(name, FlatSamples::F32(values.to_vec())));
    }
    let mut image = Image::from_layer(Layer::new(
        (2, 1),
        attrs,
        Encoding::FAST_LOSSLESS,
        AnyChannels::sort(channels),
    ));
    image.write().to_file(&path).unwrap();
    for channel in &mut image.layer_data.channel_data.list {
        match &mut channel.sample_data {
            FlatSamples::F32(v) => v.reverse(),
            FlatSamples::U32(v) => v.reverse(),
            FlatSamples::F16(v) => v.reverse(),
        }
    }
    image
        .write()
        .to_file(dir.path().join("channels.0002.exr"))
        .unwrap();
    let lib = Arc::new(MediaLibrary::new(
        MediaFormats::builtin(),
        Arc::new(FrameCache::new(1 << 20)),
    ));
    let source = FootageSource::open(
        lib,
        Arc::new(MediaGpu::new(gpu.clone())),
        &path,
        Some(bae_model::FrameRate::FPS_30),
        None,
    )
    .unwrap();
    let roi = bae_render::IRect::from_size(2, 1);
    let input = testing::render_source(
        &gpu,
        &source,
        &SourceRequest {
            roi,
            time: Time::ZERO,
            scale: 1.,
        },
    )
    .unwrap();
    let info = &input.channels.as_ref().unwrap().info;
    let group = &info.crypto[0];
    let selected = 2f32.to_bits();
    assert_eq!(group.manifest[&selected], "Cube");
    let crypto = CryptoSelection {
        layer: group.name.clone(),
        objects: [selected].into(),
    };
    let routing = Routing {
        channels: [
            exr_controls::Route::Channel("MaterialID".into()),
            exr_controls::Route::Copy,
            exr_controls::Route::Copy,
            exr_controls::Route::Copy,
        ],
    };
    for (name, params, expected) in [
        (
            "Cryptomatte",
            vec![(1, exr_controls::value(&crypto)), (2, Value::Int(4))],
            [0.3, 1.],
        ),
        (
            "IDentifier",
            vec![
                (
                    5,
                    exr_controls::value(&IdChannel {
                        name: "ObjectID".into(),
                    }),
                ),
                (3, Value::Int(2)),
                (4, Value::Int(16777217)),
            ],
            [0., 1.],
        ),
        (
            "ADBE ID MATTE",
            vec![(1, Value::Int(1)), (2, Value::Int(5))],
            [1., 0.],
        ),
        (
            "EXtractoR",
            vec![(13, exr_controls::value(&routing)), (6, Value::Float(10.))],
            [0.5, 0.6],
        ),
    ] {
        let inst = instance(name, params);
        let out = testing::render_effect(
            &gpu,
            bae_effects::get(name).unwrap().effect().as_ref(),
            &EffectParams::new(&inst),
            &input,
            roi,
        )
        .unwrap();
        for (rgba, expected) in Pixels::download(&gpu, &out).data.iter().zip(expected) {
            assert!(
                (rgba[0] - expected).abs() < 0.001,
                "{name}: {rgba:?}, expected {expected}"
            );
        }
    }
    let next = testing::render_source(
        &gpu,
        &source,
        &SourceRequest {
            roi,
            scale: 1.,
            time: bae_model::FrameRate::FPS_30.frame_to_time(1),
        },
    )
    .unwrap();
    let inst = instance(
        "Cryptomatte",
        vec![(1, exr_controls::value(&crypto)), (2, Value::Int(4))],
    );
    let out = testing::render_effect(
        &gpu,
        bae_effects::get("Cryptomatte").unwrap().effect().as_ref(),
        &EffectParams::new(&inst),
        &next,
        roi,
    )
    .unwrap();
    let matte = Pixels::download(&gpu, &out);
    assert_eq!(matte.data[0], [1.; 4]);
    assert!((matte.data[1][0] - 0.3).abs() < 0.001);
}

/// Float RGBA and two ranked contributions at an antialiased edge. Expected
/// values were measured in AE on the same linear, black-premultiplied input.
#[test]
fn source_channel_edges_match_ae_32bpc() {
    use bae_effects::exr_controls::{self, CryptoSelection, Route, Routing};
    let Some(gpu) = context() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edge.exr");
    let ids = [0xf7bfd247, 0x9e5632d8, 0xadc4139e];
    let [a, b, c] = ids.map(f32::from_bits);
    let mut attrs = LayerAttributes::default();
    for (key, value) in [
        ("name", "CryptoObject"),
        (
            "manifest",
            r#"{"objectA":"f7bfd247","objectB":"9e5632d8","objectC":"adc4139e"}"#,
        ),
    ] {
        attrs.other.insert(
            Text::from(format!("cryptomatte/1234567/{key}").as_str()),
            AttributeValue::Text(Text::from(value)),
        );
    }
    let channels = [
        ("R", [0.1, 0.2]),
        ("G", [0.2, 0.3]),
        ("B", [0.05, 0.4]),
        ("A", [0.5, 1.]),
        ("Pass.X", [0.625, 0.625]),
        ("Pass.W", [0.5, 0.5]),
        ("CryptoObject00.R", [a, b]),
        ("CryptoObject00.G", [0.625, 1.]),
        ("CryptoObject00.B", [b, 0.]),
        ("CryptoObject00.A", [0.25, 0.]),
        ("CryptoObject01.R", [c, 0.]),
        ("CryptoObject01.G", [0.125, 0.]),
    ]
    .into_iter()
    .map(|(name, v)| AnyChannel::new(name, FlatSamples::F32(v.to_vec())))
    .collect();
    Image::from_layer(Layer::new(
        (2, 1),
        attrs,
        Encoding::FAST_LOSSLESS,
        AnyChannels::sort(channels),
    ))
    .write()
    .to_file(&path)
    .unwrap();
    let source = FootageSource::open(
        Arc::new(MediaLibrary::new(
            MediaFormats::builtin(),
            Arc::new(FrameCache::new(1 << 20)),
        )),
        Arc::new(MediaGpu::new(gpu.clone())),
        &path,
        None,
        None,
    )
    .unwrap();
    let roi = bae_render::IRect::from_size(2, 1);
    let im = testing::render_source(
        &gpu,
        &source,
        &SourceRequest {
            roi,
            time: Time::ZERO,
            scale: 1.,
        },
    )
    .unwrap();
    let selection = |ids: &[u32]| {
        exr_controls::value(&CryptoSelection {
            layer: "CryptoObject".into(),
            objects: ids.iter().copied().collect(),
        })
    };
    let routing = exr_controls::value(&Routing {
        channels: [
            Route::Channel("Pass.X".into()),
            Route::Copy,
            Route::Channel("absent".into()),
            Route::Channel("Pass.W".into()),
        ],
    });
    for (name, params, expected) in [
        (
            "Cryptomatte",
            vec![(1, selection(&ids[..1])), (2, Value::Int(3))],
            [0.125, 0.25, 0.0625, 0.625],
        ),
        (
            "Cryptomatte",
            vec![(1, selection(&ids[..2])), (2, Value::Int(4))],
            [0.875, 0.875, 0.875, 1.],
        ),
        (
            "Cryptomatte",
            vec![(1, selection(&ids[1..2])), (2, Value::Int(4))],
            [0.25, 0.25, 0.25, 1.],
        ),
        (
            "Cryptomatte",
            vec![(1, selection(&ids[..1])), (2, Value::Int(2))],
            [0.4327, 0.4344, 0.4338, 0.625],
        ),
        (
            "EXtractoR",
            vec![
                (13, routing.clone()),
                (5, Value::Float(0.1)),
                (6, Value::Float(0.9)),
            ],
            [0.328125, 0.2, 0., 0.5],
        ),
        (
            "EXtractoR",
            vec![
                (13, routing),
                (5, Value::Float(0.1)),
                (6, Value::Float(0.9)),
                (7, Value::Bool(true)),
            ],
            [0.65625, 0.4, 0., 0.5],
        ),
    ] {
        let inst = instance(name, params);
        let out = testing::render_effect(
            &gpu,
            bae_effects::get(name).unwrap().effect().as_ref(),
            &EffectParams::new(&inst),
            &im,
            roi,
        )
        .unwrap();
        let pixel = Pixels::download(&gpu, &out).data[0];
        for (actual, expected) in pixel.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 0.001, "{name}: {pixel:?}");
        }
    }
}

/// Run serially with BAE_EXR_PROFILE pointing at a local multilayer EXR.
#[test]
#[ignore = "requires a local multilayer EXR and timestamp queries"]
fn profile_source_channel_passes() {
    use bae_effects::{
        Standalone,
        exr_controls::{self, CryptoSelection, Route, Routing},
    };
    use bae_render::LayerSource;
    let gpu = context().unwrap();
    let path = std::path::PathBuf::from(std::env::var_os("BAE_EXR_PROFILE").unwrap());
    let source = FootageSource::open(
        Arc::new(MediaLibrary::new(
            MediaFormats::builtin(),
            Arc::new(FrameCache::new(1 << 20)),
        )),
        Arc::new(MediaGpu::new(gpu.clone())),
        &path,
        None,
        None,
    )
    .unwrap();
    let [w, h] = source.size();
    let roi = bae_render::IRect::from_size(w, h);
    let image = testing::render_source(
        &gpu,
        &source,
        &SourceRequest {
            roi,
            time: Time::ZERO,
            scale: 1.,
        },
    )
    .unwrap();
    let channels = image.channels.as_ref().unwrap();
    let group = &channels.info.crypto[0];
    let sel = CryptoSelection {
        layer: group.name.clone(),
        objects: group.manifest.keys().take(2).copied().collect(),
    };
    let routing = Routing {
        channels: std::array::from_fn(|i| Route::Channel(channels.info.channels[i].name.clone())),
    };
    for (name, params) in [
        (
            "Cryptomatte",
            vec![(1, exr_controls::value(&sel)), (2, Value::Int(4))],
        ),
        ("EXtractoR", vec![(13, exr_controls::value(&routing))]),
    ] {
        let builtin = bae_effects::get(name).unwrap();
        let inst = instance(name, params);
        let params = EffectParams::new(&inst);
        let mut target = Standalone::new(gpu.clone(), common::F32);
        for _ in 0..5 {
            builtin.render(&mut target, &params, &image, roi).unwrap();
            target.submit();
        }
        target.finish().unwrap();
        bae_effects::profile::install(bae_gpu::timer::GpuTimer::new(&gpu, 12).unwrap());
        for _ in 0..12 {
            builtin.render(&mut target, &params, &image, roi).unwrap();
            target.submit();
        }
        let timer = bae_effects::profile::take().unwrap();
        timer.resolve(target.encoder_mut());
        target.finish().unwrap();
        let mut samples = timer.read(&gpu).unwrap();
        assert_eq!(samples.len(), 12);
        samples.sort_by(|a, b| a.millis().total_cmp(&b.millis()));
        println!(
            "{name}: {w}x{h}, 1 dispatch/frame, 12 samples, median {:.3} ms, max {:.3} ms",
            (samples[5].millis() + samples[6].millis()) * 0.5,
            samples[11].millis()
        );
    }
}
