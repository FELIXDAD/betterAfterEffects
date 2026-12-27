//! What pre-comps cost that nobody sees, without a GPU: a comp with four of them deleted, hidden,
//! at another time and shown. For each what a frame of playback costs one thread before anything
//! is drawn, and what an edit of another layer costs the viewer.
//!
//!     cargo run --release -p bae-render --example hidden_precomps [layers in each]…

use std::time::Instant;

use bae_model::{FrameRate, PrimPath, Time, Value};
use bae_render::fixture::SceneBuilder;
use bae_render::{AnimEvaluator, RenderError};

const FRAMES: i64 = 60;

fn scene(
    kind: &str,
    layers: usize,
    chained: bool,
) -> Result<(SceneBuilder, PrimPath, PrimPath), RenderError> {
    let mut b = SceneBuilder::new();
    let (rate, long) = (FrameRate::FPS_30, Time::from_seconds(20.0));
    let main = b.comp("main", 1920, 1080, rate, long)?;
    let title = b.solid_layer(
        &main,
        "title",
        [0.2, 0.5, 0.9, 1.0],
        [800, 300],
        [100.0, 100.0],
    )?;
    b.expression(&title, "transform:rotation", "time*20")?;
    for k in 0..4 {
        if kind == "none" {
            break;
        }
        let comp = b.comp(&format!("chorus{k}"), 1920, 1080, rate, long)?;
        let color = b.solid_asset(&format!("color{k}"), [0.9, 0.4, 0.1, 1.0], 400, 300)?;
        for i in 0..layers {
            let l = b.layer(&comp, &format!("l{i}"), "solid", Some(&color))?;
            let at = |x: usize| Value::Vec3([(x % 1600) as f64, (x * 7 % 800) as f64, 0.0]);
            b.key(&l, "transform:position", Time::ZERO, at(200 + i * 11))?;
            b.key(
                &l,
                "transform:position",
                Time::from_seconds(19.0),
                at(1700 + i * 9),
            )?;
            if i % 2 == 0 {
                b.expression(&l, "transform:opacity", "50+40*Math.sin(time*3+index)")?;
            }
            if chained && i > 0 {
                let above = "thisComp.layer(index-1).transform.position[0]/10";
                b.expression(&l, "transform:rotation", above)?;
            }
        }
        let l = b.layer(&main, &format!("chorus{k}"), "pre_comp", Some(&comp))?;
        match kind {
            "hidden" => b.set(&l, "enabled", Value::Bool(false))?,
            "later" => b.set(&l, "in_point", Value::Time(Time::from_seconds(10.0)))?,
            _ => {}
        }
    }
    Ok((b, main, title))
}

fn memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|l| l.starts_with("VmRSS"));
    line.and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        .map_or(0, |kb: u64| kb / 1024)
}

/// The best and the middle one, in milliseconds.
fn said(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    format!("{:7.3} / {:7.3}", times[0], times[times.len() / 2])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sizes: Vec<usize> = (std::env::args().skip(1))
        .map(|a| a.parse())
        .collect::<Result<_, _>>()?;
    println!("Milliseconds: the best and the middle one of {FRAMES}.");
    println!(
        "layers expressions evaluated pre-comps   first   a frame played      after an edit       what is heard      MiB"
    );
    for layers in if sizes.is_empty() {
        vec![150, 1000]
    } else {
        sizes
    } {
        for chained in [false, true] {
            let kinds = ["none", "hidden", "later", "shown"];
            let ways = [false, true].into_iter();
            for (left_out, kind) in ways.flat_map(|way| kinds.map(|kind| (way, kind))) {
                let (mut b, main, title) = scene(kind, layers, chained)?;
                let before = memory();
                let mut anim = AnimEvaluator::new(None);
                let mut viewer = bae_anim::Evaluator::new();
                if left_out {
                    anim = anim.only_seen();
                    viewer.set_only_seen(Some(bae_render::effect::only_seen(true)));
                }
                let way = if left_out { "left out" } else { "all of it" };
                let ms = |from: Instant| from.elapsed().as_secs_f64() * 1e3;
                let began = Instant::now();
                let ec = viewer.evaluate_comp(b.stage(), &main, Time::ZERO)?;
                anim.convert(b.stage(), &ec, 0)?;
                let first = ms(began);
                let mut play = Vec::new();
                for frame in 1..=FRAMES {
                    let time = FrameRate::FPS_30.frame_to_time(frame);
                    let began = Instant::now();
                    let ec = viewer.evaluate_comp(b.stage(), &main, time)?;
                    std::hint::black_box(anim.convert(b.stage(), &ec, 0)?);
                    play.push(ms(began));
                }
                let time = FrameRate::FPS_30.frame_to_time(30);
                let mut edit = Vec::new();
                viewer.evaluate_comp_shared(b.stage(), &main, time)?;
                for i in 0..FRAMES {
                    let revision = b.stage().revision();
                    let _ = b.stage().changes_since(revision);
                    b.set(&title, "transform:opacity", Value::Float(i as f64))?;
                    let events: Vec<_> = (b.stage().changes_since(revision))
                        .map(|events| events.cloned().collect())
                        .unwrap_or_default();
                    let began = Instant::now();
                    for event in &events {
                        viewer.invalidate(event);
                        bae_render::CompEvaluator::invalidate(&mut anim, event);
                    }
                    let ec = viewer.evaluate_comp_shared(b.stage(), &main, time)?;
                    std::hint::black_box(anim.convert(b.stage(), &ec, 0)?);
                    edit.push(ms(began));
                }
                // (Playback starts with it, on the window's thread.)
                #[cfg(feature = "media")]
                let heard = (0..10).map(|_| {
                    let began = Instant::now();
                    std::hint::black_box(bae_media::mix::AudioMix::from_stage(b.stage(), &main));
                    ms(began)
                });
                #[cfg(not(feature = "media"))]
                let heard = [f64::NAN];
                let expressions = if chained { "others" } else { "own" };
                println!(
                    "{layers:6} {expressions:11} {way:9} {kind:9} {first:7.1}   {}   {}   {}   {:5}",
                    said(play),
                    said(edit),
                    said(heard.into_iter().collect()),
                    memory().saturating_sub(before),
                );
            }
        }
    }
    Ok(())
}
