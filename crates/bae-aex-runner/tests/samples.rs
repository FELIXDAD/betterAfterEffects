//! Samples of the `after-effects` crate (ports of the AE SDK's), built and
//! bundled outside the repo into the folder `BAE_AEX_TEST_PLUGINS` names
//! (`Simplest.plugin` / `Simplest.aex`, …); a test whose sample is not there
//! does not run.

use std::path::{Path, PathBuf};

use bae_aex_host::ipc::{
    Depth, Frame, FrameContext, FrameTime, IDENTITY, LayerInfo, LayerKind, LayerTime, Rect, Runner,
};
use bae_aex_host::layers::CompList;
use bae_aex_host::params::{ParamKind, ParamValue};
use bae_aex_runner::host::{Module, When, World};

fn sample(name: &str) -> Option<PathBuf> {
    let ext = if cfg!(windows) { "aex" } else { "plugin" };
    let path =
        PathBuf::from(std::env::var_os("BAE_AEX_TEST_PLUGINS")?).join(format!("{name}.{ext}"));
    path.exists().then_some(path)
}

/// A 4 × 2 frame of one colour: alpha opaque, red 10 / 1000 / 0.1.
fn input(depth: Depth) -> Vec<u8> {
    let pixel: Vec<u8> = match depth {
        Depth::Eight => vec![255, 10, 20, 30],
        Depth::Sixteen => [32768u16, 1000, 2000, 3000]
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect(),
        Depth::Float => [1.0f32, 0.1, 0.2, 0.3]
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect(),
    };
    pixel.repeat(8)
}

/// Each pixel's ARGB, in 0–1.
fn argb(depth: Depth, pixels: &[u8]) -> Vec<[f32; 4]> {
    pixels
        .chunks(depth.pixel_bytes())
        .map(|p| {
            std::array::from_fn(|k| match depth {
                Depth::Eight => f32::from(p[k]) / 255.0,
                Depth::Sixteen => f32::from(u16::from_ne_bytes([p[2 * k], p[2 * k + 1]])) / 32768.0,
                Depth::Float => f32::from_ne_bytes(p[4 * k..4 * k + 4].try_into().unwrap()),
            })
        })
        .collect()
}

/// Alpha and red of the first pixel.
fn first(depth: Depth, pixels: &[u8]) -> (u16, u16) {
    match depth {
        Depth::Eight => (u16::from(pixels[0]), u16::from(pixels[1])),
        Depth::Sixteen => (
            u16::from_ne_bytes([pixels[0], pixels[1]]),
            u16::from_ne_bytes([pixels[2], pixels[3]]),
        ),
        Depth::Float => unreachable!("simplest renders 8 and 16 bits"),
    }
}

const AT: FrameTime = FrameTime {
    time: 0,
    step: 1,
    scale: 30,
};

const LAYER: LayerInfo = LayerInfo {
    start: 0.0,
    in_point: 0.0,
    out_point: 10.0,
    stretch: 1.0,
    draft: false,
    pixel_aspect: 1.0,
    duration: 10.0,
    adjustment: false,
    three_d: false,
    solid: false,
    bounds: [0.0, 0.0, 64.0, 64.0],
    comp_background: [0.0, 0.0, 0.0],
    to_world: Some(IDENTITY),
    kind: LayerKind::Av,
    id: 1,
};

const WHEN: When = When {
    at: AT,
    scale: 1.0,
    layer: LAYER,
    linear: false,
    asked: None,
};

#[test]
fn simplest_sets_up_its_slider_and_scales_alpha() {
    let Some(plugin) = sample("Simplest") else {
        return;
    };
    let module = Module::load(Path::new(&plugin), 0).unwrap();
    assert_eq!(module.descriptor.match_name.as_str(), "ADBE Simplest");
    let params = module.params();
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].name.as_str(), "Opacity");
    assert!(matches!(
        params[0].kind,
        ParamKind::FloatSlider {
            slider: (0.0, 100.0),
            ..
        }
    ));
    let mut instance = module
        .instance(1, &WHEN, [64, 64], &Default::default())
        .unwrap();
    for (depth, opaque, red) in [(Depth::Eight, 255, 10), (Depth::Sixteen, 32768, 1000)] {
        let mut pixels = input(depth);
        let mut out = vec![0; pixels.len()];
        let world = |pixels| World {
            width: 4,
            height: 2,
            depth,
            origin: [0, 0],
            pixels,
        };
        module
            .render(
                &mut instance,
                &WHEN,
                &[ParamValue::Float(50.0)],
                &mut world(&mut pixels),
                &mut [],
                &mut [],
                &[],
                &FrameContext::default(),
                &mut world(&mut out),
            )
            .unwrap();
        assert_eq!(first(depth, &out), (opaque / 2, red), "{depth:?}");
    }
    module.forget(instance);
}

/// The same through the runner process, as BAE uses it.
#[test]
fn simplest_renders_in_the_runner_process() {
    let Some(plugin) = sample("Simplest") else {
        return;
    };
    let mut runner = Runner::start(Path::new(env!("CARGO_BIN_EXE_bae-aex-runner"))).unwrap();
    let effects = runner.describe(&plugin).unwrap();
    assert_eq!(effects.len(), 1);
    let info = effects[0].as_ref().unwrap();
    assert_eq!(info.name, "Simplest");
    assert_eq!(info.params[0].name.as_str(), "Opacity");
    runner.load(&plugin, 0).unwrap();
    for (depth, opaque, red) in [(Depth::Eight, 255, 10), (Depth::Sixteen, 32768, 1000)] {
        let frame = Frame {
            width: 4,
            height: 2,
            depth,
            scale: 1.0,
            origin: [0, 0],
            output: Rect::sized(4, 2),
            asked: None,
            layer: LAYER,
            linear: false,
        };
        let out = runner
            .render(
                7,
                AT,
                &[ParamValue::Float(25.0)],
                frame,
                &input(depth),
                &[],
                &CompList::default(),
                &FrameContext::default(),
            )
            .unwrap();
        assert_eq!(first(depth, out), (opaque / 4, red), "{depth:?}");
    }
    runner.forget(7).unwrap();
}

/// SDK_Noise is a SmartFX effect (8, 16 and 32 bits): no noise copies the
/// input, noise brightens colour and keeps alpha.
#[test]
fn sdk_noise_renders_as_smartfx_at_every_depth() {
    let Some(plugin) = sample("SDKNoise") else {
        return;
    };
    let module = Module::load(&plugin, 0).unwrap();
    assert!(module.caps().smart_render && module.caps().float_color);
    let mut instance = module
        .instance(1, &WHEN, [64, 64], &Default::default())
        .unwrap();
    for depth in [Depth::Eight, Depth::Sixteen, Depth::Float] {
        for noise in [0.0, 100.0] {
            let mut pixels = input(depth);
            let mut out = vec![0; pixels.len()];
            let world = |pixels| World {
                width: 4,
                height: 2,
                depth,
                origin: [0, 0],
                pixels,
            };
            module
                .render(
                    &mut instance,
                    &WHEN,
                    &[ParamValue::Float(noise)],
                    &mut world(&mut pixels),
                    &mut [],
                    &mut [],
                    &[],
                    &FrameContext::default(),
                    &mut world(&mut out),
                )
                .unwrap_or_else(|e| panic!("{depth:?} {noise}: {e}"));
            let (before, after) = (argb(depth, &pixels), argb(depth, &out));
            if noise == 0.0 {
                assert_eq!(after, before, "{depth:?}");
            } else {
                assert!(
                    after
                        .iter()
                        .zip(&before)
                        .all(|(a, b)| a[0] == b[0] && a[1] >= b[1]),
                    "{depth:?}: {after:?}"
                );
                assert_ne!(after, before, "{depth:?}");
            }
        }
    }
    module.forget(instance);
}

/// Every sample in the folder renders with its defaults at each depth it
/// supports (given the layer at the other times it asks for).
#[test]
fn every_sample_renders_with_its_defaults() {
    let Some(folder) = std::env::var_os("BAE_AEX_TEST_PLUGINS").map(PathBuf::from) else {
        return;
    };
    let mut failed = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let module = match Module::load(&path, 0) {
            Ok(m) => m,
            Err(e) => {
                failed.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        let caps = module.caps();
        let mut depths = vec![Depth::Eight];
        if caps.deep_color {
            depths.push(Depth::Sixteen);
        }
        if caps.float_color && caps.smart_render {
            depths.push(Depth::Float);
        }
        let values = vec![ParamValue::None; module.params().len()];
        let mut instance = match module.instance(1, &WHEN, [64, 64], &Default::default()) {
            Ok(i) => i,
            Err(e) => {
                failed.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        for depth in depths {
            // The layer at the other times the effect asks for, as BAE
            // would render them first: here the input again.
            let times = match module.bounds(
                &mut instance,
                &WHEN,
                &values,
                Rect::sized(4, 2),
                None,
                depth,
                &[],
                &FrameContext::default(),
            ) {
                Ok(pre) => pre.times,
                Err(e) => {
                    failed.push(format!("{} {depth:?}: {e}", path.display()));
                    continue;
                }
            };
            let mut pixels = input(depth);
            let mut others: Vec<Vec<u8>> = times.iter().map(|_| input(depth)).collect();
            let mut out = vec![0; pixels.len()];
            let world = |pixels| World {
                width: 4,
                height: 2,
                depth,
                origin: [0, 0],
                pixels,
            };
            let mut other_worlds: Vec<_> = times
                .iter()
                .zip(others.iter_mut())
                .map(|((param, t), p)| (*param, *t, world(p)))
                .collect();
            if let Err(e) = module.render(
                &mut instance,
                &WHEN,
                &values,
                &mut world(&mut pixels),
                &mut other_worlds,
                &mut [],
                &[],
                &FrameContext::default(),
                &mut world(&mut out),
            ) {
                failed.push(format!("{} {depth:?}: {e}", path.display()));
            }
        }
        module.forget(instance);
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Resizer (SmartFX) grows the layer by a coloured border: its bounds reach
/// past the input, and a render of them has the input inside the border.
#[test]
fn resizer_output_reaches_past_its_input() {
    let Some(plugin) = sample("Resizer") else {
        return;
    };
    let module = Module::load(&plugin, 0).unwrap();
    let mut instance = module
        .instance(1, &WHEN, [64, 64], &Default::default())
        .unwrap();
    let values = vec![ParamValue::None; module.params().len()];
    let input_rect = Rect::sized(4, 2);
    let bounds = module
        .bounds(
            &mut instance,
            &WHEN,
            &values,
            input_rect,
            None,
            Depth::Eight,
            &[],
            &FrameContext::default(),
        )
        .unwrap()
        .bounds;
    assert!(
        bounds.left < 0 && bounds.top < 0 && bounds.right >= 4 && bounds.bottom >= 2,
        "{bounds:?}"
    );
    let mut pixels = input(Depth::Eight);
    let mut out = vec![0; (bounds.width() * bounds.height() * 4) as usize];
    module
        .render(
            &mut instance,
            &WHEN,
            &values,
            &mut World {
                width: 4,
                height: 2,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels: &mut pixels,
            },
            &mut [],
            &mut [],
            &[],
            &FrameContext::default(),
            &mut World {
                width: bounds.width(),
                height: bounds.height(),
                depth: Depth::Eight,
                origin: [bounds.left, bounds.top],
                pixels: &mut out,
            },
        )
        .unwrap();
    let pixel = |x: i32, y: i32| {
        let at = (((y - bounds.top) * bounds.width() as i32 + x - bounds.left) * 4) as usize;
        &out[at..at + 4]
    };
    // The layer's corner keeps its pixels; the border has Resizer's colour.
    assert_eq!(pixel(0, 0), &[255, 10, 20, 30]);
    assert_eq!(pixel(bounds.left, bounds.top), &[255, 128, 255, 255]);
    module.forget(instance);
}

/// ColorGrid keeps its grid's colours in arbitrary data: describing it
/// flattens the default, and the data a render gets is what it draws (each
/// box averages the input with the box's colour).
#[test]
fn arbitrary_data_reaches_the_plugin() {
    let Some(plugin) = sample("ColorGrid") else {
        return;
    };
    let module = Module::load(&plugin, 0).unwrap();
    let ParamKind::ArbitraryData { default_flat, .. } = &module.params()[0].kind else {
        panic!("{:?}", module.params()[0].kind);
    };
    let floats = |v: [f32; 4]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
    // The first box, ARGB: orange.
    assert_eq!(&default_flat[..16], floats([1.0, 1.0, 0.5, 0.0]));
    let mut blue = default_flat.clone();
    blue[..16].copy_from_slice(&floats([1.0, 0.0, 0.0, 1.0]));
    let mut instance = module
        .instance(1, &WHEN, [64, 64], &Default::default())
        .unwrap();
    for (flat, want) in [
        (default_flat.clone(), [255, 191, 127, 64]),
        (blue, [255, 64, 64, 191]),
    ] {
        let mut pixels = [255u8, 128, 128, 128].repeat(64 * 64);
        let mut out = vec![0; pixels.len()];
        let world = |pixels| World {
            width: 64,
            height: 64,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels,
        };
        module
            .render(
                &mut instance,
                &WHEN,
                &[ParamValue::Arbitrary(flat)],
                &mut world(&mut pixels),
                &mut [],
                &mut [],
                &[],
                &FrameContext::default(),
                &mut world(&mut out),
            )
            .unwrap();
        let at = (2 * 64 + 2) * 4;
        assert_eq!(&out[at..at + 4], &want);
    }
    module.forget(instance);
}

/// EchoTest (a SmartFX test effect) outputs its own layer a frame earlier:
/// its pre-render asks for that time, and a render given the layer then
/// draws it; without it the render fails and says why.
#[test]
fn smartfx_effects_get_their_layer_at_other_times() {
    let Some(plugin) = sample("EchoTest") else {
        return;
    };
    let module = Module::load(&plugin, 0).unwrap();
    let mut instance = module
        .instance(1, &WHEN, [64, 64], &Default::default())
        .unwrap();
    let values = vec![ParamValue::None; module.params().len()];
    let now = When {
        at: FrameTime {
            time: 10,
            step: 1,
            scale: 30,
        },
        ..WHEN
    };
    let pre = module
        .bounds(
            &mut instance,
            &now,
            &values,
            Rect::sized(4, 2),
            None,
            Depth::Eight,
            &[],
            &FrameContext::default(),
        )
        .unwrap();
    assert_eq!(pre.times, [(0, LayerTime { time: 9, scale: 30 })]);
    fn world(pixels: &mut [u8]) -> World<'_> {
        World {
            width: 4,
            height: 2,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels,
        }
    }
    let mut pixels = input(Depth::Eight);
    let mut before = [255u8, 200, 100, 50].repeat(8);
    let mut out = vec![0; pixels.len()];
    module
        .render(
            &mut instance,
            &now,
            &values,
            &mut world(&mut pixels),
            &mut [(0, pre.times[0].1, world(&mut before))],
            &mut [],
            &[],
            &FrameContext::default(),
            &mut world(&mut out),
        )
        .unwrap();
    assert_eq!(&out[..4], &[255, 200, 100, 50]);
    let missing = module.render(
        &mut instance,
        &now,
        &values,
        &mut world(&mut pixels),
        &mut [],
        &mut [],
        &[],
        &FrameContext::default(),
        &mut world(&mut out),
    );
    assert!(
        missing
            .as_ref()
            .is_err_and(|e| e.to_string().contains("not rendered")),
        "{missing:?}"
    );
    module.forget(instance);
}

/// The SDK's Checkout draws its layer parameter's layer in its top half and
/// its input below: set to another layer, it gets that layer's pixels;
/// left at "this layer", its own.
#[test]
fn layer_parameters_check_out_the_layer_they_are_set_to() {
    let Some(plugin) = sample("Checkout") else {
        return;
    };
    let module = Module::load(&plugin, 0).unwrap();
    let mut instance = module
        .instance(1, &WHEN, [64, 64], &Default::default())
        .unwrap();
    fn world(pixels: &mut [u8]) -> World<'_> {
        World {
            width: 4,
            height: 2,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels,
        }
    }
    let red = [255u8, 255, 0, 0].repeat(8);
    let mut layer = [255u8, 0, 255, 0].repeat(8);
    for (values, mut others, top) in [
        (
            vec![ParamValue::Int(0), ParamValue::Layer(2)],
            vec![(2, LayerTime { time: 0, scale: 30 }, world(&mut layer))],
            [255, 0, 255, 0],
        ),
        (
            vec![ParamValue::Int(0), ParamValue::None],
            Vec::new(),
            [255, 255, 0, 0],
        ),
    ] {
        let mut pixels = red.clone();
        let mut out = vec![0; pixels.len()];
        module
            .render(
                &mut instance,
                &WHEN,
                &values,
                &mut world(&mut pixels),
                &mut others,
                &mut [],
                &[],
                &FrameContext::default(),
                &mut world(&mut out),
            )
            .unwrap();
        assert_eq!(&out[..4], &top, "{values:?}");
        assert_eq!(&out[16..20], &[255, 255, 0, 0], "the input below");
    }
    module.forget(instance);
}

/// Asked for part of its output, a SmartFX plug-in (SDK_Noise checks out
/// what it is asked for) says it needs only that part of its input.
#[test]
fn smartfx_effects_say_what_input_an_output_needs() {
    let Some(plugin) = sample("SDKNoise") else {
        return;
    };
    let module = Module::load(&plugin, 0).unwrap();
    let mut instance = module
        .instance(1, &WHEN, [64, 64], &Default::default())
        .unwrap();
    let values = vec![ParamValue::None; module.params().len()];
    let input = Rect::sized(64, 64);
    let asked = Rect {
        left: 8,
        top: 16,
        right: 24,
        bottom: 32,
    };
    let whole = module
        .bounds(
            &mut instance,
            &WHEN,
            &values,
            input,
            None,
            Depth::Eight,
            &[],
            &FrameContext::default(),
        )
        .unwrap();
    assert_eq!(whole.input, Some(input));
    let part = module
        .bounds(
            &mut instance,
            &WHEN,
            &values,
            input,
            Some(asked),
            Depth::Eight,
            &[],
            &FrameContext::default(),
        )
        .unwrap();
    assert_eq!(part.input, Some(asked));
    module.forget(instance);
}

/// The runner says things to a log nobody reads any more (BAE has ended)
/// without falling over: it ends as it would have.
#[test]
fn a_closed_log_does_not_stop_the_runner() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_bae-aex-runner"))
        .arg("no such command")
        .stderr(writer)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1), "{status}");
}
