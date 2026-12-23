//! Playing and scrubbing a 4K image sequence in the viewer's renderer
//! (docs/perf.md, 图片序列). Release build on a hardware adapter:
//!
//! ```text
//! BAE_SEQUENCE=/folder/shot_0001.jpg cargo test --release -p bae-ui-motion --lib \
//!     tests::playback_sequence::playback_sequence -- --exact --ignored --nocapture
//! ```
//!
//! `BAE_SEQUENCE_FPS=240` is the rate of the comp and the footage,
//! `BAE_SEQUENCE_HZ` (60) that of the display. Each line says how many new
//! pictures a second it got to show; playback waits for each one as the
//! session does, so its speed is there too (1 is real time).
//! `BAE_SEQUENCE_LOG=1` lists them (milliseconds:frame), `BAE_SEQUENCE_MODE=play`
//! runs one mode only.

use super::Harness;
use crate::gpu_preview::{PreviewEffects, PreviewSources};
use crate::playback::PlaybackPreview;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{FrameRate, PrimPath, Time, TimeRange, Value};
use serde_json::json;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Play,
    /// The layer time-reversed: the comp plays forward, the members backward.
    Reverse,
    /// The playhead dragged to and fro: 30 positions a second, 3 frames each.
    Scrub,
    /// The same by hand: 1 to 5 frames each.
    Drag,
    /// Clicks far apart, each held for a third of a second.
    Seek,
}

fn path(v: &serde_json::Value) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

#[test]
#[ignore = "4K image sequence benchmark (BAE_SEQUENCE)"]
fn playback_sequence() {
    let file = PathBuf::from(std::env::var_os("BAE_SEQUENCE").expect("BAE_SEQUENCE=<first file>"));
    let fps: u32 = std::env::var("BAE_SEQUENCE_FPS").map_or(60, |v| v.parse().unwrap());
    let hz: f64 = std::env::var("BAE_SEQUENCE_HZ").map_or(60.0, |v| v.parse().unwrap());
    let only = std::env::var("BAE_SEQUENCE_MODE").ok();
    let gpu = super::playback_4k::bench_gpu();
    let rate = FrameRate::new(fps, 1);
    for mode in [
        Mode::Play,
        Mode::Reverse,
        Mode::Scrub,
        Mode::Drag,
        Mode::Seek,
    ] {
        if only
            .as_ref()
            .is_some_and(|only| !format!("{mode:?}").eq_ignore_ascii_case(only))
        {
            continue;
        }
        let mut h = Harness::new();
        let mut modules = bae_app::AppBuilder::new();
        modules.add_module(bae_effects::EffectsModule);
        let mut app = modules.build();
        h.resources.insert(PreviewEffects(app.registry()));
        h.resources.insert(PreviewSources(app.registry()));
        let probed = crate::import::probe(
            std::slice::from_ref(&file),
            &crate::import::ImportDefaults {
                sequence_fps: rate.as_f64(),
                ..Default::default()
            },
        );
        let item = path(&h.run("item.import", json!({"files": probed.files}))["items"][0]);
        let frames = {
            let prim = h.stage.prim(&item).unwrap();
            let Some(Value::Time(d)) = bae_motion::query::static_value(&prim, "duration") else {
                panic!("no duration")
            };
            rate.time_to_frame(d)
        };
        let comp = path(
            &h.run(
                "comp.create",
                json!({"name":"Sequence","width":3840,"height":2160,"fps":fps,
                    "duration": rate.frame_to_time(frames)}),
            )["path"],
        );
        let layer = h.run(
            "layer.create",
            json!({"comp": comp, "kind": "footage", "source": item}),
        );
        if mode == Mode::Reverse {
            h.run("layer.time_reverse", json!({"layers": [layer["path"]]}));
        }
        let plays = matches!(mode, Mode::Play | Mode::Reverse);
        let registry = Arc::new(ViewportTextureRegistry::new());
        let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
        let work = TimeRange::new(Time::ZERO, rate.frame_to_time(frames));
        let length = f64::from(frames as u32) / f64::from(fps);
        let run = match mode {
            Mode::Play | Mode::Reverse => length.min(8.0),
            _ => 6.0,
        };
        let warm = 0.5_f64.min(run / 4.0);
        let start = Instant::now();
        let mut seen: Vec<(f64, i64)> = Vec::new();
        let mut asked = HashSet::new();
        let mut waits = Vec::new();
        let mut wanted = (i64::MIN, 0.0);
        let mut slowest_poll = Duration::ZERO;
        // The frames between two pictures of the display, and the clock that
        // stands still while one is late.
        let step = if plays {
            ((f64::from(fps) / hz - 0.05).ceil() as i64).max(1)
        } else {
            1
        };
        worker.set_per_refresh(step as u64);
        let (mut playhead, mut started) = (0i64, 0.0);
        loop {
            let now = start.elapsed().as_secs_f64();
            if now >= run {
                break;
            }
            let frame = match mode {
                Mode::Play | Mode::Reverse => {
                    let due = ((now - started) * f64::from(fps)) as i64;
                    let next = playhead + step;
                    if due >= next && seen.last().is_some_and(|(_, shown)| *shown == playhead) {
                        playhead = next;
                        if due >= next + step {
                            started = now - next as f64 / f64::from(fps);
                        }
                    }
                    playhead
                }
                Mode::Scrub | Mode::Drag => {
                    const EVEN: [i64; 10] = [3; 10];
                    const UNEVEN: [i64; 10] = [3, 2, 4, 3, 5, 1, 2, 4, 3, 3];
                    let steps = if mode == Mode::Scrub { EVEN } else { UNEVEN };
                    let moves = (now * 30.0) as usize;
                    let round: i64 = steps.iter().sum();
                    let at = (moves / 10) as i64 * round + steps[..moves % 10].iter().sum::<i64>();
                    let at = at.rem_euclid(2 * frames);
                    if at < frames { at } else { 2 * frames - 1 - at }
                }
                Mode::Seek => ((now * 3.0) as i64 * 97).rem_euclid(frames),
            }
            .clamp(0, frames - 1);
            for e in registry.snapshot() {
                if e.texture.is_some() && e.display_handle.is_none() {
                    registry.set_display_handle(e.id, Some(e.id.raw()));
                }
            }
            let time = rate.frame_to_time(frame);
            let range = if plays {
                work
            } else {
                TimeRange::new(time, rate.frame_to_time(frame + 1))
            };
            if wanted.0 != frame {
                wanted = (frame, now);
            }
            asked.insert(frame);
            let poll = Instant::now();
            let shown = worker.poll(
                &h.stage,
                &h.resources,
                &comp,
                time,
                rate,
                range,
                false,
                0,
                [1; 2],
                false,
                &h.ctx,
            );
            let shown = shown.map(|(_, at, errors)| {
                assert!(errors.is_empty(), "{errors:?}");
                rate.time_to_frame(at)
            });
            slowest_poll = slowest_poll.max(poll.elapsed());
            if let Some(shown) = shown
                && seen.last().is_none_or(|(_, last)| *last != shown)
            {
                if shown == wanted.0 {
                    waits.push(now - wanted.1);
                }
                seen.push((now, shown));
            }
            // Scrubs are measured in a 240 Hz window.
            let hz = if plays { hz } else { 240.0 };
            let next = ((now * hz).floor() + 1.0) / hz;
            let left = next - start.elapsed().as_secs_f64();
            std::thread::sleep(Duration::from_secs_f64(left.max(0.0)));
        }
        let counted: Vec<f64> = seen.iter().map(|s| s.0).filter(|t| *t >= warm).collect();
        let mut gaps: Vec<f64> = counted.windows(2).map(|w| w[1] - w[0]).collect();
        gaps.sort_by(f64::total_cmp);
        waits.sort_by(f64::total_cmp);
        let p = |v: &[f64], q: f64| v.get((v.len() as f64 * q) as usize).copied().unwrap_or(0.0);
        println!(
            "{mode:?} {fps} fps: {:.1} new pictures/s (asked {}){}, first after {:.0} ms, gap p95 {:.0} ms max {:.0} ms, wait p50 {:.0} ms p95 {:.0} ms, slowest poll {:.1} ms",
            counted.len() as f64 / (run - warm),
            asked.len(),
            if plays {
                format!(", speed {:.2}", playhead as f64 / f64::from(fps) / run)
            } else {
                String::new()
            },
            seen.first().map_or(f64::NAN, |s| s.0 * 1000.0),
            p(&gaps, 0.95) * 1000.0,
            gaps.last().copied().unwrap_or(0.0) * 1000.0,
            p(&waits, 0.5) * 1000.0,
            p(&waits, 0.95) * 1000.0,
            slowest_poll.as_secs_f64() * 1000.0,
        );
        if std::env::var_os("BAE_SEQUENCE_LOG").is_some() {
            let line: Vec<_> = seen
                .iter()
                .map(|(at, frame)| format!("{:.0}:{frame}", at * 1000.0))
                .collect();
            println!("{}", line.join(" "));
        }
        worker.stop();
        drop(worker);
        // The next mode starts with cold caches of its own.
        std::thread::sleep(Duration::from_millis(300));
    }
}
