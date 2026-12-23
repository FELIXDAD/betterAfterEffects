//! The pictures between the playheads of one movie: layers showing the same
//! footage a little apart show the same pictures one after the other. The
//! first one decodes; its pictures stay as the decoder gave them (an eighth to
//! a fifth of a [`crate::GpuFrame`]) until the last one has shown them, so a movie
//! decodes once however many layers show it. Playheads too far apart for the
//! memory there is keep a decoder of their own.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{READ_AHEAD_FRAMES, READ_AHEAD_SKIP};
use crate::source::Picture;

/// A playhead not seen for so long while others move on is gone, in
/// milliseconds. One that played is gone sooner: once the others made this many
/// steps each without it (playback jumped back, the layer ended).
const GONE_MS: u64 = 3000;
const GONE_STEPS: u64 = 3;
/// So many steps forward make a playhead one that plays.
const PLAYS: u32 = 2;
/// Most playheads told apart (a scrub makes new ones).
const MOST_HEADS: usize = 128;

struct Head {
    at: i64,
    used: u64,
    steps: u32,
    /// [`Trail::moves`] when it was last seen, and at its last steps, the
    /// oldest first.
    seen: u64,
    stepped: [u64; 3],
    /// How far ahead the next playhead is, if the pictures up to there are
    /// kept for this one.
    gap: Option<i64>,
}

impl Head {
    fn plays(&self) -> bool {
        self.steps >= PLAYS
    }
}

/// What a movie's playheads leave each other.
pub(super) struct Trail {
    heads: Vec<Head>,
    /// Steps and jumps so far, of all of them.
    moves: u64,
    /// When a playhead was last seen.
    last: u64,
    kept: BTreeMap<i64, Arc<dyn Picture>>,
    bytes: u64,
    /// The bytes of every movie's.
    all: Arc<AtomicU64>,
}

/// Pictures nobody waits for any more: dropped where no lock is held.
pub(super) type Dropped = Vec<Arc<dyn Picture>>;

impl Trail {
    pub fn new(all: &Arc<AtomicU64>) -> Self {
        Self {
            heads: Vec::new(),
            moves: 0,
            last: 0,
            kept: BTreeMap::new(),
            bytes: 0,
            all: all.clone(),
        }
    }

    /// A layer shows frame `index` at `now`. `step`: frames from one to
    /// another, past the end of a movie that loops. `room`: how many pictures
    /// there is memory for. Whether the pictures from here to the next
    /// playhead are kept for this one: it needs no decoder where they are.
    pub fn show(
        &mut self,
        index: i64,
        now: u64,
        room: i64,
        step: impl Fn(i64, i64) -> i64,
    ) -> (bool, Dropped) {
        // (A pause is no reason: they all go on after it.)
        let last = std::mem::replace(&mut self.last, now);
        let gone = GONE_STEPS * self.heads.len() as u64;
        let moves = self.moves;
        self.heads.retain(|h| {
            last.saturating_sub(h.used) < GONE_MS && !(h.plays() && moves - h.seen > gone)
        });
        let near = self
            .heads
            .iter_mut()
            .filter_map(|h| {
                let ahead = step(h.at, index);
                (0..=READ_AHEAD_SKIP).contains(&ahead).then_some((ahead, h))
            })
            // One that plays goes on over where a scrub was.
            .min_by_key(|(ahead, h)| match (ahead, h.plays()) {
                (0, false) => (3, true),
                (ahead, plays) => (2 * ahead, !plays),
            });
        match near {
            Some((ahead, head)) => {
                head.used = now;
                head.at = index;
                if ahead > 0 {
                    self.moves += 1;
                    head.steps += 1;
                    head.stepped = [head.stepped[1], head.stepped[2], self.moves];
                }
                head.seen = self.moves;
            }
            None => {
                if self.heads.len() == MOST_HEADS {
                    self.heads.remove(0);
                }
                self.moves += 1;
                self.heads.push(Head {
                    at: index,
                    used: now,
                    steps: 0,
                    seen: self.moves,
                    stepped: [self.moves; 3],
                    gap: None,
                });
            }
        }
        self.share(room, &step);
        let served = self.heads.iter().any(|h| h.at == index && h.gap.is_some());
        (served, self.prune(step))
    }

    /// Keeps the pictures of the shortest gaps between playheads that play,
    /// as many as there is `room` for. Those kept already come first, and new
    /// ones have to leave some room: a gap is a frame longer while the
    /// playheads move on one after the other.
    fn share(&mut self, room: i64, step: &impl Fn(i64, i64) -> i64) {
        let mut gaps: Vec<(bool, i64, usize)> = Vec::new();
        for (i, h) in self.heads.iter().enumerate().filter(|(_, h)| h.plays()) {
            let next = self
                .heads
                .iter()
                // Not where playback was before it jumped back.
                .filter(|o| o.plays() && o.seen > h.stepped[0])
                .map(|o| step(h.at, o.at))
                .filter(|gap| *gap > 0)
                .min();
            gaps.extend(next.map(|gap| (h.gap.is_none(), gap, i)));
        }
        gaps.sort_unstable();
        for h in &mut self.heads {
            h.gap = None;
        }
        let mut left = room;
        for (new, gap, i) in gaps {
            let spare = if new { 2 * READ_AHEAD_FRAMES as i64 } else { 0 };
            if left - gap < spare {
                continue;
            }
            left -= gap;
            self.heads[i].gap = Some(gap);
        }
    }

    /// Whether a playhead comes to picture `index` that has no decoder for it.
    pub fn wants(&self, index: i64, step: impl Fn(i64, i64) -> i64) -> bool {
        self.heads.iter().any(|h| {
            h.gap.is_some_and(|gap| {
                (1..=gap + READ_AHEAD_FRAMES as i64).contains(&step(h.at, index))
            })
        })
    }

    /// Lets go of what no playhead comes to.
    fn prune(&mut self, step: impl Fn(i64, i64) -> i64) -> Dropped {
        if self.kept.is_empty() {
            return Vec::new();
        }
        let gone: Vec<i64> = self
            .kept
            .keys()
            .copied()
            .filter(|&index| !self.wants(index, &step) && !self.heads.iter().any(|h| h.at == index))
            .collect();
        gone.iter().filter_map(|index| self.take(*index)).collect()
    }

    fn take(&mut self, index: i64) -> Option<Arc<dyn Picture>> {
        let picture = self.kept.remove(&index)?;
        self.bytes -= picture.bytes();
        self.all.fetch_sub(picture.bytes(), Ordering::Relaxed);
        Some(picture)
    }

    pub fn keep(&mut self, index: i64, picture: Arc<dyn Picture>) {
        if self.kept.contains_key(&index) {
            return;
        }
        self.bytes += picture.bytes();
        self.all.fetch_add(picture.bytes(), Ordering::Relaxed);
        self.kept.insert(index, picture);
    }

    pub fn get(&self, index: i64) -> Option<Arc<dyn Picture>> {
        self.kept.get(&index).cloned()
    }

    pub fn has(&self, index: i64) -> bool {
        self.kept.contains_key(&index)
    }

    /// Bytes kept here.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Bytes of a picture, once there is one.
    pub fn size(&self) -> Option<u64> {
        (self.bytes > 0).then(|| self.bytes / self.kept.len() as u64)
    }

    /// Everything goes: the movie rests, or memory is short.
    pub fn clear(&mut self) -> Dropped {
        self.heads.clear();
        self.all.fetch_sub(self.bytes, Ordering::Relaxed);
        self.bytes = 0;
        std::mem::take(&mut self.kept).into_values().collect()
    }

    /// When a playhead was last seen.
    pub fn last(&self) -> u64 {
        self.last
    }
}

impl Drop for Trail {
    fn drop(&mut self) {
        self.all.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FrameRequest, GpuFrame, MediaError, MediaGpu};

    struct Fake;

    impl Picture for Fake {
        fn bytes(&self) -> u64 {
            10
        }
        fn frame(&self, _: &FrameRequest, _: &MediaGpu) -> Result<GpuFrame, MediaError> {
            unreachable!()
        }
    }

    /// Plays layers starting at `starts` for `frames`; the frames decoded for
    /// each shown one at the end, and the most pictures kept.
    fn play(starts: &[i64], room: i64, frames: i64) -> (usize, usize, Arc<AtomicU64>) {
        let all = Arc::new(AtomicU64::new(0));
        let mut trail = Trail::new(&all);
        let step = |from: i64, to: i64| to - from;
        let (mut decoded, mut most) = (0, 0);
        for frame in 0..frames {
            decoded = 0;
            for start in starts {
                let index = start + frame;
                let (served, dropped) = trail.show(index, frame as u64 * 16, room, step);
                drop(dropped);
                if served && trail.has(index) {
                    continue;
                }
                decoded += 1;
                if trail.wants(index, step) {
                    trail.keep(index, Arc::new(Fake));
                }
            }
            most = most.max(trail.kept.len());
        }
        assert_eq!(all.load(Ordering::Relaxed), 10 * trail.kept.len() as u64);
        (decoded, most, all)
    }

    #[test]
    fn layers_a_little_apart_decode_once() {
        let starts: Vec<i64> = (0..8).map(|i| 1000 - i * 15).collect();
        let (decoded, most, all) = play(&starts, 200, 300);
        assert_eq!(decoded, 1);
        assert!((105..=106).contains(&most), "{most}");
        // Backwards is the same.
        let back: Vec<i64> = starts.iter().rev().copied().collect();
        assert_eq!(play(&back, 200, 300).0, 1);
        // The last trail is gone, with its bytes.
        assert_eq!(all.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn the_shortest_gaps_are_kept_when_memory_is_short() {
        // Three gaps of 15 and one of 70.
        let starts = [1000, 985, 970, 900, 885];
        let (decoded, most, _) = play(&starts, 50, 300);
        assert_eq!(decoded, 3);
        assert!(most <= 32, "{most}");
        let (decoded, most, _) = play(&starts, 200, 300);
        assert_eq!(decoded, 1);
        assert!(most <= 117, "{most}");
        let (decoded, most, _) = play(&starts, 8, 300);
        assert_eq!((decoded, most), (5, 0));
    }

    #[test]
    fn a_jump_back_does_not_follow_where_playback_was() {
        let all = Arc::new(AtomicU64::new(0));
        let mut trail = Trail::new(&all);
        let step = |from: i64, to: i64| to - from;
        for n in 0..200 {
            let (served, _) = trail.show(n % 50, n as u64 * 16, 200, step);
            assert!(!served && !trail.wants(n % 50 + 1, step), "{n}");
        }
        // Two layers go on sharing once both have jumped.
        let mut decoded = Vec::new();
        for n in 0..200 {
            for start in [115, 100] {
                let index = start + n % 100;
                let (served, _) = trail.show(index, 4000 + n as u64 * 16, 200, step);
                if !(served && trail.has(index)) {
                    decoded.push(n);
                    if trail.wants(index, step) {
                        trail.keep(index, Arc::new(Fake));
                    }
                }
            }
        }
        // One each frame, and the other's until it is where the first began.
        assert!((200..=240).contains(&decoded.len()), "{}", decoded.len());
    }

    #[test]
    fn playing_over_where_a_scrub_was_changes_nothing() {
        let all = Arc::new(AtomicU64::new(0));
        let mut trail = Trail::new(&all);
        let step = |from: i64, to: i64| to - from;
        for (n, index) in [130, 117, 105, 100].into_iter().enumerate() {
            trail.show(index, n as u64 * 16, 200, step);
        }
        for n in 0..60 {
            for start in [115, 100] {
                let now = 64 + n as u64 * 16;
                let (served, _) = trail.show(start + n, now, 200, step);
                assert_eq!(served, start == 100 && n > 1, "{n}");
            }
        }
    }

    #[test]
    fn one_playhead_and_a_scrub_keep_nothing() {
        assert_eq!(play(&[0], 200, 100).1, 0);
        let all = Arc::new(AtomicU64::new(0));
        let mut trail = Trail::new(&all);
        let step = |from: i64, to: i64| to - from;
        for (n, index) in [500, 20, 900, 40, 700, 60, 300].into_iter().enumerate() {
            trail.show(index, n as u64 * 16, 200, step);
            assert!(!trail.wants(index, step));
        }
    }
}
