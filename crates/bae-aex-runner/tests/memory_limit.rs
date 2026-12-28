//! A plug-in that takes more and more memory is stopped before the computer stands still
//! ([`bae_aex_host::memory`]), with one of BAE's own (`examples/takes_memory.rs`).

#[path = "takes_memory/draw.rs"]
mod draw;
mod takes_memory;

use std::path::Path;
use std::time::{Duration, Instant};

use bae_aex_host::ipc::{
    Depth, Frame, FrameContext, FrameTime, IDENTITY, LayerInfo, LayerKind, Rect, Runner,
    RunnerError,
};
use bae_aex_host::params::ParamValue;
use bae_model::Time;
use bae_plugin::{NoticeKind, Notices};
use bae_render::EffectParams;
use takes_memory::{Installed, PLUGIN, RUNNER};

const WITHOUT_END: i64 = 1 << 19;

fn frame() -> Frame {
    Frame {
        width: 4,
        height: 2,
        depth: Depth::Eight,
        scale: 1.0,
        origin: [0, 0],
        output: Rect::sized(4, 2),
        asked: None,
        layer: LayerInfo {
            start: 0.0,
            in_point: 0.0,
            out_point: 1.0,
            stretch: 1.0,
            draft: false,
            pixel_aspect: 1.0,
            duration: 1.0,
            adjustment: false,
            three_d: false,
            solid: false,
            bounds: [0.0, 0.0, 4.0, 2.0],
            comp_background: [0.0; 3],
            to_world: Some(IDENTITY),
            kind: LayerKind::Av,
            id: 1,
        },
        linear: false,
    }
}

/// The process is ended while it works on the frame, which fails, and says how much it
/// held; one that holds less than the limit for as long is left alone.
fn a_process_that_takes_ever_more_is_stopped(plugin: &Path) {
    let at = FrameTime {
        time: 0,
        step: 1,
        scale: 30,
    };
    let start = || {
        let mut runner = Runner::start(Path::new(RUNNER)).unwrap();
        runner.load(plugin, 0).unwrap();
        runner
    };
    let draw = |runner: &mut Runner, megabytes: i64| {
        let values = [ParamValue::Int(megabytes as i32)];
        let input = vec![7; 2 * Depth::Eight.row_bytes(4)];
        let context = FrameContext::default();
        let drawn = runner.render(
            1,
            at,
            &values,
            frame(),
            &input,
            &[],
            &Default::default(),
            &context,
        );
        drawn.map(<[u8]>::to_vec)
    };
    let mut runner = start();
    for _ in 0..12 {
        assert_eq!(draw(&mut runner, 100).unwrap()[..16], [7; 16]);
    }
    let began = Instant::now();
    let stopped = draw(&mut runner, WITHOUT_END);
    let took = began.elapsed();
    let Err(RunnerError::TooMuchMemory(bytes)) = stopped else {
        panic!("{stopped:?}");
    };
    assert!((300 << 20..2 << 30).contains(&bytes), "{bytes}");
    assert!(!runner.alive() && took < Duration::from_secs(5), "{took:?}");
    println!("stopped with {} MB after {took:?}", bytes >> 20);
}

/// The layer shows without the effect, the user and the export are told which and how
/// much, and it is not started for the same again, at no time. With smaller settings it
/// is back.
#[test]
fn a_plug_in_that_takes_too_much_memory_is_not_asked_again() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    bae_aex_host::memory::limit_to(300 << 20);
    let notices = Notices::default();
    let installed = Installed::new(&[], &notices);
    a_process_that_takes_ever_more_is_stopped(&installed.folder.join(PLUGIN));

    let drew = installed.drew().len();
    let instance = installed.taking(WITHOUT_END);
    let mut told = Vec::new();
    for second in 0..3 {
        let params = EffectParams {
            time: Time::from_seconds(f64::from(second)),
            ..EffectParams::new(&instance)
        };
        draw::draw(&installed, &gpu, &params);
        told.extend(bae_render::effect::take_effect_failures());
    }
    // Every frame says that it lacks the effect; one of them drew.
    assert_eq!((told.len(), installed.drew().len()), (3, drew + 1));
    assert!(told.iter().all(|f| f == &told[0]), "{told:?}");
    let memory = bae_aex::effect::memory_taken(&told[0].message).unwrap();
    assert!(memory.ends_with(" GB"), "{memory}");
    let notices = notices.take();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].kind, NoticeKind::TooMuchMemory);
    assert_eq!(
        (notices[0].plugin.as_str(), notices[0].detail.as_str()),
        ("Takes Memory", memory)
    );

    let instance = installed.taking(50);
    draw::draw(&installed, &gpu, &EffectParams::new(&instance));
    assert!(bae_render::effect::take_effect_failures().is_empty());
    assert_eq!(installed.drew().len(), drew + 2);
}
