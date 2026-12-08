//! The `simplest` sample of the `after-effects` crate (one Opacity slider
//! that scales alpha), built and bundled outside the repo. Runs when
//! `BAE_AEX_TEST_PLUGIN` names its `.plugin` / `.aex`.

use std::path::{Path, PathBuf};

use bae_aex_host::ipc::{Depth, Frame, FrameTime, Runner};
use bae_aex_host::params::{ParamKind, ParamValue};
use bae_aex_runner::host::{Module, World};

fn plugin() -> Option<PathBuf> {
    std::env::var_os("BAE_AEX_TEST_PLUGIN").map(PathBuf::from)
}

/// A 4 × 2 frame of one colour: alpha opaque, red 10 / 1000.
fn input(depth: Depth) -> Vec<u8> {
    let pixel: Vec<u8> = match depth {
        Depth::Eight => vec![255, 10, 20, 30],
        Depth::Sixteen => [32768u16, 1000, 2000, 3000]
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect(),
    };
    pixel.repeat(8)
}

/// Alpha and red of the first pixel.
fn first(depth: Depth, pixels: &[u8]) -> (u16, u16) {
    match depth {
        Depth::Eight => (u16::from(pixels[0]), u16::from(pixels[1])),
        Depth::Sixteen => (
            u16::from_ne_bytes([pixels[0], pixels[1]]),
            u16::from_ne_bytes([pixels[2], pixels[3]]),
        ),
    }
}

const AT: FrameTime = FrameTime {
    time: 0,
    step: 1,
    scale: 30,
};

#[test]
fn simplest_sets_up_its_slider_and_scales_alpha() {
    let Some(plugin) = plugin() else {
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
    let mut instance = module.instance().unwrap();
    for (depth, opaque, red) in [(Depth::Eight, 255, 10), (Depth::Sixteen, 32768, 1000)] {
        let mut pixels = input(depth);
        let mut out = vec![0; pixels.len()];
        let world = |pixels| World {
            width: 4,
            height: 2,
            depth,
            pixels,
        };
        module
            .render(
                &mut instance,
                AT,
                1.0,
                &[ParamValue::Float(50.0)],
                &mut world(&mut pixels),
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
    let Some(plugin) = plugin() else {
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
        };
        let out = runner
            .render(7, AT, &[ParamValue::Float(25.0)], frame, &input(depth))
            .unwrap();
        assert_eq!(first(depth, out), (opaque / 4, red), "{depth:?}");
    }
    runner.forget(7).unwrap();
}
