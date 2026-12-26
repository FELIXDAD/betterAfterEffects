//! Which frame shows, asked of Premiere 26.0.2 (`bridges/pr/sample`): movies
//! whose frames have their number on them, in sequences of four rates.

use bae_edit::{Place, source_frame};
use bae_model::{FrameRate, Time};

const SHOWN: &str = include_str!("data/premiere_frames.txt");
const RATES: [(&str, FrameRate); 4] = [
    ("23976", FrameRate::FPS_23_976),
    ("25", FrameRate::FPS_25),
    ("2997", FrameRate::FPS_29_97),
    ("60", FrameRate::new(60, 1)),
];

/// In each sequence a movie of each rate at four speeds, forwards from its frame 40 on
/// and backwards from there, eight frames of each.
#[test]
fn every_rate_at_every_speed() {
    let mut lines = SHOWN.lines();
    let mut frames = 0;
    for (name, rate) in RATES {
        assert_eq!(lines.next(), Some(name));
        let numbers = lines.by_ref().take(8).flat_map(str::split_whitespace);
        let mut shown = numbers.map(|n| n.parse::<i64>().unwrap());
        let mut start = 0;
        for (source, own) in RATES {
            for speed in [100.0, 50.0, 33.33, 90.5] {
                for reverse in [false, true] {
                    let from = own.frame_to_time(40);
                    let place = Place {
                        speed,
                        ..Place::new(rate.frame_to_time(start), from, Time::MAX)
                    };
                    let place = match reverse {
                        true => Place {
                            anchor_source: from - rate.frame_duration(),
                            reverse,
                            ..place
                        },
                        false => place,
                    };
                    for n in start..start + 8 {
                        let ours = source_frame(place.clip_time(rate.frame_to_time(n)), own);
                        let at = format!("{source} in {name} at {speed} {reverse}: {n}");
                        assert_eq!(Some(ours), shown.next(), "{at}");
                        frames += 1;
                    }
                    start += 8;
                }
            }
        }
    }
    assert_eq!(frames, 1024);
}
