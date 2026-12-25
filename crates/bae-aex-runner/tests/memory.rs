//! How many processes a plug-in that takes much memory gets, with one of BAE's own
//! (`examples/takes_memory.rs`).

#[path = "takes_memory/draw.rs"]
mod draw;
mod takes_memory;

use bae_aex::effect::{FREE_ENV, RUNNERS_ENV};
use bae_model::Time;
use bae_plugin::Notices;
use bae_render::EffectParams;
use takes_memory::Installed;

/// A plug-in that takes one and a half gigabytes for a frame of 64 pixels, and gives them
/// back after, gets as many processes as there is memory for when all of them work: not by
/// what its picture is worth, nor by what they hold between two frames.
#[test]
fn processes_are_started_by_what_a_frame_takes() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    // Three gigabytes stay free: there is room for one more. Between two frames there
    // would be for another, but not once all three work.
    let installed = Installed::new(
        &[(RUNNERS_ENV, "8"), (FREE_ENV, "4700")],
        &Notices::default(),
    );
    let instance = installed.taking(1500);
    let ahead: Vec<Time> = (1..9)
        .map(|f| Time::from_seconds(f as f64 / 30.0))
        .collect();
    let params = EffectParams {
        ahead: &ahead,
        ..EffectParams::new(&instance)
    };
    for _ in 0..12 {
        draw::draw(&installed, &gpu, &params);
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(bae_render::effect::take_effect_failures().is_empty());
    let mut processes = installed.drew();
    processes.sort_unstable();
    processes.dedup();
    assert_eq!(processes.len(), 2, "{:?}", installed.drew());
}
