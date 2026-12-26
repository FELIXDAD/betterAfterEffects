//! Sequences to ask a real Premiere about its effects and transitions with
//! (`bridges/pr/effects`): one clip for every effect, two that meet for every
//! transition.
//!
//! ```sh
//! cargo run -p bae-interop-edit --example premiere_effects -- FOOTAGE OUT
//! ```
//!
//! FOOTAGE: what `bridges/pr/effects/footage.sh` makes.

use bae_interop_edit::prproj;
use bae_interop_edit::timeline::{Clip, Sequence, Source, Timeline, Track};
use bae_model::{FrameRate, Time};

/// Room for every effect and transition Premiere 26 has, and some.
const EFFECTS: usize = 200;
const TRANSITIONS: usize = 150;
/// A pair of clips and the gap after it, in seconds.
const PAIR: f64 = 5.0;
const PICTURES: [&str; 5] = ["place_a", "place_b", "tone_a", "tone_b", "grey"];
/// Those `bae-effects` compares its effects with After Effects on, each in a sequence of its
/// own: `CASES` clips of a second.
const INPUTS: [&str; 6] = ["chart", "rgb-cube", "ramp", "step", "line", "lineg"];
const CASES: usize = 120;
/// The two of the first pictures, twice as large: what is measured in pixels and what in parts
/// of the frame. And colours, for what a transition takes from a picture.
const LARGER: [&str; 2] = ["large_a", "large_b"];
const COLORS: [&str; 4] = ["color_a", "color_b", "halves_a", "halves_b"];

fn t(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let footage = args.next().ok_or("footage?")?;
    let out = args.next().ok_or("where to?")?;
    let pictures = PICTURES.iter().map(|name| (*name, (320, 180)));
    let inputs = INPUTS.iter().map(|name| (*name, (256, 128)));
    let larger = LARGER.iter().map(|name| (*name, (640, 360)));
    let colors = COLORS.iter().map(|name| (*name, (320, 180)));
    let sources: Vec<Source> = pictures
        .chain(inputs)
        .chain(larger)
        .chain(colors)
        .map(|(name, size)| Source {
            name: format!("{name}.mov"),
            path: Some(format!("{footage}/{name}.mov")),
            size: Some(size),
            frame_rate: Some(FrameRate::FPS_25),
            duration: Some(t(10.0)),
            has_video: true,
            ..Source::default()
        })
        .collect();
    // (Every clip has seconds of its source before and after it: a script's transition is
    // cut to what there is.)
    let clip = |source: usize, start: f64, length: f64| Clip {
        name: sources[source].name.clone(),
        source: Some(source),
        start: t(start),
        end: t(start + length),
        source_in: t(3.0),
        source_out: t(3.0 + length),
        ..Clip::default()
    };
    let sequence = |name: &str, tracks: Vec<Vec<Clip>>| Sequence {
        name: name.to_owned(),
        size: (320, 180),
        frame_rate: FrameRate::FPS_25,
        video: tracks
            .into_iter()
            .map(|clips| Track {
                clips,
                ..Track::default()
            })
            .collect(),
        ..Sequence::default()
    };
    let pairs = |a: usize, b: usize| -> Vec<Clip> {
        (0..TRANSITIONS)
            .flat_map(|i| {
                let start = i as f64 * PAIR;
                [clip(a, start, 2.0), clip(b, start + 2.0, 2.0)]
            })
            .collect()
    };
    let effects = (0..EFFECTS).map(|i| clip(0, i as f64, 1.0)).collect();
    // One clip alone: a transition at its beginning and one at its end.
    let alone = (0..TRANSITIONS)
        .map(|i| clip(0, i as f64 * PAIR, 4.0))
        .collect();
    // Two that are mixed into what is below them each in its own way.
    let ways = [
        ["", ""],
        ["multiply", ""],
        ["", "multiply"],
        ["screen", "multiply"],
    ];
    let mixed: Vec<Clip> = ways
        .iter()
        .enumerate()
        .flat_map(|(i, modes)| {
            let start = i as f64 * PAIR;
            let mut two = [clip(2, start, 2.0), clip(3, start + 2.0, 2.0)];
            for (c, mode) in two.iter_mut().zip(modes) {
                c.blend_mode = mode;
            }
            two
        })
        .collect();
    let compared = INPUTS.iter().enumerate().map(|(i, name)| Sequence {
        size: (256, 128),
        ..sequence(
            name,
            vec![(0..CASES).map(|k| clip(5 + i, k as f64, 1.0)).collect()],
        )
    });
    let below = (0..5).map(|i| clip(4, i as f64 * 4.0, 4.0)).collect();
    let mut sequences = vec![
        sequence("Effects", vec![effects]),
        sequence("Places", vec![pairs(0, 1)]),
        sequence("Tones", vec![pairs(2, 3)]),
        sequence("Alone", vec![alone]),
        sequence("Mixed", vec![below, mixed]),
    ];
    sequences.extend(compared);
    let first = PICTURES.len() + INPUTS.len();
    sequences.push(Sequence {
        size: (640, 360),
        ..sequence("Large", vec![pairs(first, first + 1)])
    });
    sequences.push(sequence("Colors", vec![pairs(first + 2, first + 3)]));
    sequences.push(sequence("Halves", vec![pairs(first + 4, first + 5)]));
    let timeline = Timeline {
        name: "Effects".into(),
        sequences,
        sources,
        ..Timeline::default()
    };
    std::fs::create_dir_all(&out)?;
    let file = std::path::Path::new(&out).join("effects.prproj");
    std::fs::write(file, prproj::write(&timeline))?;
    Ok(())
}
