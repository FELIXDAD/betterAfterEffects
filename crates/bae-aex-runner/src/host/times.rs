//! Which pictures of layers a plug-in asks for only while it draws: its layers at other
//! times, and layers of the comp it has rendered.
//!
//! AE makes such a picture when the plug-in asks for it (PF_CHECKOUT_PARAM,
//! AEGP_RenderAndCheckoutLayerFrame). BAE has to make it before the frame: what the last
//! frame read, as far from its time, is made for the next one too. A frame that asks for
//! others is drawn again with them.

use std::collections::VecDeque;

use bae_aex_host::ipc::{FrameTime, LayerTime};

/// A layer at another time: whose (0 the effect's own, else the layer parameter), and
/// when. Of a layer render `W` is the layer and how many of its effects it has.
pub(super) type AtTime<W = u32> = (W, LayerTime);

/// How often a frame is drawn again for layers it asks for: a plug-in may choose one
/// after it saw another.
const MOST_AGAIN: u8 = 4;
/// Frames that get the same answer when they are asked about again.
const FRAMES: usize = 64;

/// What one use of an effect reads.
#[derive(Default)]
pub(super) struct TimesRead<W = u32> {
    /// The last frame drawn, and what it read.
    last: Option<(FrameTime, Vec<AtTime<W>>)>,
    /// The frames asked about, newest last. BAE makes the layers after the first
    /// question and sends them after another: both get the same answer, whatever was
    /// drawn in between.
    said: VecDeque<Said<W>>,
}

struct Said<W> {
    at: FrameTime,
    times: Vec<AtTime<W>>,
    again: u8,
}

impl<W: Copy + PartialEq> TimesRead<W> {
    /// What the frame `at` will read, as far as is known.
    pub(super) fn of(&mut self, at: FrameTime) -> Vec<AtTime<W>> {
        if let Some(said) = self.said.iter().find(|s| s.at == at) {
            return said.times.clone();
        }
        let times = match &self.last {
            Some((then, read)) => read.iter().filter_map(|t| moved(*t, *then, at)).collect(),
            None => Vec::new(),
        };
        self.say(at, times).times.clone()
    }

    /// The frame `at` was drawn and read `read`; `missing`: BAE had not sent all of it.
    /// Whether to draw it again: BAE knows of them now.
    pub(super) fn drawn(&mut self, at: FrameTime, read: Vec<AtTime<W>>, missing: bool) -> bool {
        let i = self.said.iter().position(|s| s.at == at);
        let mut again = false;
        match i.map(|i| &mut self.said[i]) {
            Some(said) if missing => {
                again = said.again < MOST_AGAIN;
                said.again += u8::from(again);
                for t in &read {
                    if !said.times.contains(t) {
                        said.times.push(*t);
                    }
                }
            }
            Some(said) => (said.times, said.again) = (read.clone(), 0),
            None if missing => {
                again = true;
                self.say(at, read.clone()).again = 1;
            }
            None => {}
        }
        self.last = Some((at, read));
        again
    }

    fn say(&mut self, at: FrameTime, times: Vec<AtTime<W>>) -> &mut Said<W> {
        if self.said.len() == FRAMES {
            self.said.pop_front();
        }
        self.said.push_back(Said {
            at,
            times,
            again: 0,
        });
        self.said.back_mut().expect("just added")
    }
}

/// `t`, read by the frame `then`, as far from the frame `now`.
fn moved<W>((whose, t): AtTime<W>, then: FrameTime, now: FrameTime) -> Option<AtTime<W>> {
    if then.scale != now.scale || now.scale == 0 {
        return None;
    }
    let by = (i64::from(now.time) - i64::from(then.time)) * i64::from(t.scale);
    let time = i64::from(t.time) + by.div_euclid(i64::from(now.scale));
    let time = i32::try_from(time).ok()?;
    Some((whose, LayerTime { time, ..t }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: i32) -> FrameTime {
        FrameTime {
            time,
            step: 1001,
            scale: 30_000,
        }
    }

    fn layer(whose: u32, time: i32) -> AtTime {
        let scale = 30_000;
        (whose, LayerTime { time, scale })
    }

    #[test]
    fn the_next_frame_reads_as_far_from_its_time() {
        let mut t = TimesRead::<u32>::default();
        assert_eq!(t.of(at(2002)), []);
        assert!(t.drawn(at(2002), vec![layer(0, 1001), layer(3, 4004)], true));
        // Drawn again, with what it asked for; a layer it chose from that is added.
        assert_eq!(t.of(at(2002)).len(), 2);
        assert!(t.drawn(at(2002), vec![layer(0, 1001), layer(0, 0)], true));
        assert_eq!(t.of(at(2002)).len(), 3);
        assert!(!t.drawn(at(2002), vec![layer(0, 1001), layer(0, 0)], false));
        assert_eq!(
            t.of(at(2002)).len(),
            2,
            "what it did not read is not made again"
        );
        let next = t.of(at(3003));
        assert_eq!(next, [layer(0, 2002), layer(0, 1001)]);
        // It stays so for this frame, whatever is drawn before it.
        assert!(!t.drawn(at(5005), vec![], false));
        assert_eq!((t.of(at(3003)), t.of(at(4004))), (next, vec![]));
    }

    #[test]
    fn a_frame_is_not_drawn_again_for_ever() {
        let mut t = TimesRead::<u32>::default();
        let again = (0..10).filter(|n| t.drawn(at(0), vec![layer(0, 1001 * (n + 1))], true));
        assert_eq!(again.count(), usize::from(MOST_AGAIN));
    }

    #[test]
    fn a_scale_of_its_own() {
        // 24 a second in a comp of 30: a second later is a second later.
        let frame = |time| FrameTime {
            time,
            step: 1,
            scale: 30,
        };
        let t = |time| (0, LayerTime { time, scale: 24 });
        assert_eq!(moved(t(5), frame(10), frame(40)), Some(t(29)));
        assert_eq!(moved(t(5), frame(10), at(40)), None);
    }
}
