use super::{Kind, MOST_AT_ONCE, Scene};
use crate::gpu::UniformWriter;
use bae_render::effect::ScalarTrack;

#[derive(Clone, Copy, Default)]
pub(super) struct Batch {
    first: u64,
    pub count: u32,
    start: f64,
    area: f64,
    rate: f64,
    slope: f64,
    life: f64,
    life_slope: f64,
}

// GPU layout of BirthInterval in shared.wgsl.
pub(super) const INTERVAL_BYTES: usize = 32;

pub(super) struct Page {
    pub count: u32,
    pub intervals: UniformWriter,
}

/// Pack consecutive birth intervals in draw order. An interval crossing a page
/// boundary starts the next page at the same birth ID and fractional ordinal.
pub(super) fn pages(mut batches: &[Batch], capacity: u32) -> impl Iterator<Item = Page> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        batches.first()?;
        let mut page = Page {
            count: 0,
            intervals: UniformWriter::with_size(0),
        };
        while let Some(batch) = batches.first() {
            let count = (batch.count - offset).min(capacity - page.count);
            let first = batch.first + u64::from(offset);
            let at = page.intervals.bytes.len();
            page.intervals
                .u32(at, page.count)
                .u32(at + 4, first as u32)
                .f32s(
                    at + 8,
                    &[
                        batch.start as f32,
                        (first as f64 + 0.5 - batch.area) as f32,
                        batch.rate as f32,
                        batch.slope as f32,
                        batch.life as f32,
                        batch.life_slope as f32,
                    ],
                );
            page.count += count;
            offset += count;
            if offset == batch.count {
                batches = &batches[1..];
                offset = 0;
            }
            if page.count == capacity {
                break;
            }
        }
        Some(page)
    })
}

struct Control<'a> {
    track: Option<&'a ScalarTrack>,
    value: f64,
}
impl Control<'_> {
    fn at(&self, t: f64) -> (f64, f64) {
        self.track
            .map_or((self.value, self.value * t), |curve| curve.at(t))
    }
}

/// The controls that say how many particles a kind makes a second and how long each lives
/// (0: for ever), and what the first counts in; `popup` tells what is chosen in one.
pub(super) fn births(kind: Kind, popup: impl Fn(u32) -> i64) -> Option<(u32, u32, f64)> {
    Some(match kind {
        Kind::World if popup(23) == 1 => (4, 5, 4000.),
        Kind::World => (4, 5, 125.),
        // (Lines are thin, and 32 times as many.)
        Kind::Systems if popup(18) == 1 => (1, 2, 6000.),
        Kind::Systems => (1, 2, 187.5),
        // (Their first animations are lines, too.)
        Kind::Classic if popup(9) == 10 => (2, 3, 9700.),
        Kind::Classic if popup(9) <= 10 => (2, 3, 7500.),
        Kind::Classic if popup(9) == 12 => (2, 3, 5.),
        Kind::Classic if popup(9) == 13 => (2, 3, 80.),
        Kind::Classic => (2, 3, 187.5),
        Kind::ClassicLe if popup(12) <= 13 => (5, 6, 7600.),
        Kind::ClassicLe => (5, 6, 103.),
        Kind::Drizzle => (1, 2, 25.),
        Kind::Mercury => (6, 7, 100.),
        // The cannon keeps every particle.
        Kind::Playground => (103, 0, 1.),
        Kind::Foam => (14, 20, 18.),
        _ => return None,
    })
}

/// One batch per linear interval intersecting the live window. Cumulative areas
/// keep an absolute birth ID across edits in rate, changes of lifetime and seeks.
/// And how many particles there are in all: of more than [`MOST_AT_ONCE`] the last are drawn.
pub(super) fn batches(kind: Kind, scene: &Scene<'_>) -> (Vec<Batch>, u64) {
    let Some((rate_id, life_id, mut density)) = births(kind, |id| scene.p.popup(id)) else {
        let count = scene.count(kind);
        let batch = Batch {
            count: count.min(u64::from(MOST_AT_ONCE)) as u32,
            ..Default::default()
        };
        return (vec![batch], count);
    };
    if kind == Kind::Playground {
        // One slot per child of Explode Particles: children are born within one birth of
        // their parent.
        density = scene.playground_children();
    }
    let control = |id| Control {
        track: scene
            .p
            .p
            .tracks
            .iter()
            .find(|(n, _)| *n == id)
            .map(|(_, c)| c.as_ref()),
        value: scene.p.f(id).max(0.),
    };
    let mut rate = control(rate_id);
    let life = if life_id == 0 {
        Control {
            track: None,
            value: 1e9,
        }
    } else {
        control(life_id)
    };
    if kind == Kind::Drizzle {
        // Three drops are always there.
        rate.value = rate.value.max(3. / (density * life.value.max(0.001)));
    }
    let end = scene.p.p.time.as_seconds().max(0.);
    let start = (end - life.track.map_or(life.value, |c| c.maximum_through(end))).max(0.);
    let mut times = vec![start, end];
    for track in [rate.track, life.track].into_iter().flatten() {
        times.extend(track.breaks(start, end));
    }
    times.sort_unstable_by(f64::total_cmp);
    times.dedup();
    let births = |area: f64| (area * density + 0.5).floor() as u64;
    let born = births(rate.at(end).1);
    let earliest = born.saturating_sub(u64::from(MOST_AT_ONCE));
    let mut all = born - births(rate.at(start).1).min(born);
    let mut batches = Vec::new();
    if kind == Kind::Drizzle && end < life.at(0.).0 {
        // It has rained before the layer begins.
        let (rate, life) = (rate.at(0.).0 * density, life.at(0.).0);
        let first = 1 << 31;
        batches.push(Batch {
            first,
            count: (rate * life).round().min(f64::from(MOST_AT_ONCE)) as u32,
            start: -life,
            area: first as f64,
            rate,
            life,
            ..Default::default()
        });
    }
    for interval in times.windows(2) {
        let (a, b) = (interval[0], interval[1]);
        let (r0, area) = rate.at(a);
        let after = rate.at(b).1;
        let r1 = rate.track.map_or(rate.value, |c| c.incoming(b));
        let first = births(area).max(earliest);
        let count = births(after).saturating_sub(first) as u32;
        let l0 = life.at(a).0;
        let l1 = life.track.map_or(life.value, |c| c.incoming(b));
        if count == 0 || b + l0.max(l1) <= end {
            continue;
        }
        batches.push(Batch {
            first,
            count,
            start: a,
            area: area * density,
            rate: r0 * density,
            slope: (r1 - r0) * density / (b - a),
            life: l0,
            life_slope: (l1 - l0) / (b - a),
        });
    }
    if kind == Kind::Playground {
        // Grid and exploded-layer particles come first; cannon IDs follow them.
        let there = scene.count(kind);
        let fixed = there.min(u64::from(MOST_AT_ONCE)) as u32;
        all += there;
        batches.retain(|b| b.count > 0);
        for b in &mut batches {
            b.first += u64::from(fixed);
        }
        batches.insert(
            0,
            Batch {
                count: fixed,
                ..Default::default()
            },
        );
    }
    if batches.is_empty() {
        batches.push(Batch::default());
    }
    (batches, all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_intervals_preserve_slots_and_birth_ids_across_draws() {
        const CAPACITY: u32 = 65_536;
        let mut batches: Vec<_> = (0..64u64)
            .map(|i| {
                let first = i * 4096;
                Batch {
                    first,
                    count: 1024,
                    area: first as f64 + 0.25,
                    ..Batch::default()
                }
            })
            .collect();
        assert_eq!(pages(&batches, CAPACITY).count(), 1);
        batches[63].count += 17;
        let mut draws = pages(&batches, CAPACITY);
        let full = draws.next().unwrap();
        assert_eq!(full.count, CAPACITY);
        let records = full.intervals.bytes.as_chunks::<INTERVAL_BYTES>().0;
        assert_eq!(records.len(), 64);
        for (i, record) in records.iter().enumerate() {
            assert_eq!(record[0..4], (i as u32 * 1024).to_le_bytes());
            assert_eq!(record[4..8], (i as u32 * 4096).to_le_bytes());
        }
        let tail = draws.next().unwrap();
        assert_eq!(tail.count, 17);
        let record = tail.intervals.bytes;
        assert_eq!(record.len(), INTERVAL_BYTES);
        assert_eq!(record[0..4], 0u32.to_le_bytes());
        assert_eq!(record[4..8], (63u32 * 4096 + 1024).to_le_bytes());
        assert_eq!(record[12..16], 1024.25f32.to_le_bytes());
        assert!(draws.next().is_none());
    }
}
