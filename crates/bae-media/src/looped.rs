//! The sound of footage that loops (Interpret Footage): its file, over and over,
//! read as if it were one long file.

use bae_model::asset::Passes;

use crate::audio::sample_to_time;
use crate::time::Time;
use crate::{AudioSource, FileAudio, MediaError};

/// The sample frame at which pass `pass` starts, at `rate` a second.
fn first_sample(passes: Passes, pass: i64, rate: u32) -> u64 {
    let second = i128::from(Time::FLICKS_PER_SECOND);
    let at = i128::from(passes.start(pass).0) * i128::from(rate);
    ((at + second / 2) / second) as u64
}

/// `count` sample frames from `start` on of `file`, interleaved; fewer at the
/// end. With `passes` of the footage item: one pass follows the other without a
/// gap, and is silent where the file is shorter than its picture. `joined`
/// holds what comes from more than one pass.
pub(crate) fn read<'a>(
    file: &'a mut FileAudio,
    passes: Option<Passes>,
    joined: &'a mut Vec<f32>,
    start: u64,
    count: u64,
) -> Result<&'a [f32], MediaError> {
    let known = file.info().frame_count.unwrap_or(u64::MAX);
    let Some(passes) = passes else {
        return if start < known {
            file.read_window(start, count)
        } else {
            Ok(&[])
        };
    };
    let rate = file.info().sample_rate;
    let channels = usize::from(file.info().channels);
    let first = |pass| first_sample(passes, pass, rate);
    let (mut pass, _) = passes.at(sample_to_time(start as i64, rate));
    // (Seams are not always at a sample.)
    while pass > 0 && first(pass) > start {
        pass -= 1;
    }
    while pass < passes.count() && first(pass + 1) <= start {
        pass += 1;
    }
    let end = start.saturating_add(count).min(first(passes.count()));
    if start >= end {
        return Ok(&[]);
    }
    let from = start - first(pass);
    if end <= first(pass + 1) {
        return if from < known {
            file.read_window(from, end - start)
        } else {
            Ok(&[])
        };
    }
    joined.clear();
    let mut at = start;
    while at < end {
        let next = first(pass + 1).min(end);
        let from = at - first(pass);
        if from < known {
            joined.extend_from_slice(file.read_window(from, next - at)?);
        }
        joined.resize((next - start) as usize * channels, 0.0);
        (at, pass) = (next, pass + 1);
    }
    Ok(joined)
}
