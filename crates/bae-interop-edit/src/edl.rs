//! One picture track of a timeline and its first two sound tracks as an edit decision list
//! (CMX 3600): what every application that finishes films reads. It knows cuts, dissolves and
//! speeds; everything else is a remark, or stays behind.

use std::fmt::Write as _;

use bae_model::{FrameRate, Time};

use crate::timeline::{Clip, Sequence, Timeline, Track, Transition, TransitionKind};
use crate::xmeml::transitions;

/// Of files, that have no tape; and of black.
const FILE: &str = "AX";
const BLACK: &str = "BL";

/// What of a sequence, and what it is called there.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The picture track, from 0, the lowest.
    pub video: usize,
    /// Else the sequence's name.
    pub title: Option<String>,
    /// The timecode it begins at; else the sequence's.
    pub start: Option<Time>,
}

/// The timeline's last sequence.
pub fn write(t: &Timeline, how: &Options) -> String {
    let Some(s) = t.sequences.last() else {
        return String::new();
    };
    let mut w = Writer {
        t,
        s,
        zero: how.start.unwrap_or(s.start_timecode),
        out: String::new(),
        events: 0,
    };
    let drop = skipped(s.frame_rate) > 0;
    let title = how.title.as_ref().unwrap_or(&s.name);
    let title = title.replace(['\r', '\n'], " ");
    w.line(format_args!("TITLE: {title}"));
    let count = if drop { "DROP FRAME" } else { "NON-DROP FRAME" };
    w.line(format_args!("FCM: {count}"));
    w.line(format_args!(""));
    let sounds = s.audio.iter().take(2).zip(["AA", "NONE"]);
    let tracks = s.video.get(how.video).map(|k| (k, "V")).into_iter();
    for (track, channel) in tracks.chain(sounds) {
        if track.enabled {
            w.track(track, channel);
        }
    }
    w.out
}

/// How many numbers a minute leaves out so that the count keeps up with the clock.
fn skipped(rate: FrameRate) -> i64 {
    match (rate.as_f64().round() as i64, rate.den) {
        (30, 1001) => 2,
        (60, 1001) => 4,
        _ => 0,
    }
}

/// Hours, minutes, seconds and frames, with the count of the rate.
pub fn timecode(rate: FrameRate, at: Time) -> String {
    let base = (rate.as_f64().round() as i64).max(1);
    let skip = skipped(rate);
    let mut n = rate.time_to_frame(at).max(0);
    if skip > 0 {
        // (Not in every tenth minute.)
        let ten = base * 600 - 9 * skip;
        let rest = n % ten;
        let minutes = (rest - skip).max(0) / (base * 60 - skip);
        n += 9 * skip * (n / ten) + skip * minutes;
    }
    let (s, f) = (n / base, n % base);
    let mark = if skip > 0 { ';' } else { ':' };
    let (h, m, s) = (s / 3600 % 24, s / 60 % 60, s % 60);
    format!("{h:02}:{m:02}:{s:02}{mark}{f:02}")
}

struct Writer<'t> {
    t: &'t Timeline,
    s: &'t Sequence,
    /// The timecode of its beginning.
    zero: Time,
    out: String,
    events: usize,
}

/// One line of an event.
struct Row<'a> {
    reel: &'a str,
    channel: &'a str,
    /// `C`, or `D` and how many frames.
    how: String,
    source: (Time, Time),
    record: (Time, Time),
}

impl Writer<'_> {
    fn line(&mut self, text: std::fmt::Arguments<'_>) {
        self.out.write_fmt(text).expect("a string");
        self.out.push_str("\r\n");
    }

    fn row(&mut self, r: &Row<'_>) {
        let rate = self.s.frame_rate;
        let of = |t: Time| timecode(rate, t);
        let zero = self.zero;
        self.line(format_args!(
            "{:03}  {:<8} {:<5} {:<8} {} {} {} {}",
            self.events,
            r.reel,
            r.channel,
            r.how,
            of(r.source.0),
            of(r.source.1),
            of(r.record.0 + zero),
            of(r.record.1 + zero),
        ));
    }

    /// What of its source a clip shows from `from` to `to` in the sequence, as timecodes.
    fn shown(&self, c: &Clip, (from, to): (Time, Time)) -> (Time, Time) {
        let far = |t: Time| Time((t.0 as f64 * c.speed).round() as i64);
        let zero = c.source.and_then(|i| self.t.sources.get(i));
        let zero = zero.map_or(Time::ZERO, |s| s.start_timecode);
        let (from, to) = (from - c.start, to - c.start);
        let ends = match (c.remap.first(), c.reverse) {
            (Some(k), _) => (k.source, k.source + (to - from)),
            (None, true) => (c.source_out - far(to), c.source_out - far(from)),
            (None, false) => (c.source_in + far(from), c.source_in + far(to)),
        };
        let some = |t: Time| (t + zero).max(Time::ZERO);
        (some(ends.0), some(ends.1))
    }

    fn name(&self, c: &Clip) -> String {
        let of = c.source.and_then(|i| self.t.sources.get(i));
        let name = of.map_or(c.name.as_str(), |s| s.name.as_str());
        name.replace(['\r', '\n'], " ")
    }

    /// Its speed, where it is another one.
    fn speed(&mut self, c: &Clip, at: Time) {
        let rate = self.s.frame_rate;
        let fps = match c.remap.is_empty() {
            true => rate.as_f64() * if c.reverse { -c.speed } else { c.speed },
            false => 0.0,
        };
        if fps != rate.as_f64() {
            let at = timecode(rate, at);
            self.line(format_args!(
                "M2   {FILE:<8} {fps:05.1}                {at}"
            ));
        }
    }

    fn track(&mut self, track: &Track, channel: &str) {
        let extra = (channel == "NONE").then_some("AUD   3    4");
        let mut before: Option<&Clip> = None;
        for c in track.clips.iter().filter(|c| c.enabled) {
            let (comes, goes) = transitions(track, c);
            let from = comes.map_or(c.start, |x| x.start);
            // (How it goes in a transition is in the event of what comes there.)
            let end = goes.map_or(c.end, |x| x.start).max(from);
            self.events += 1;
            let source = self.shown(c, (from, end));
            let own = Row {
                reel: FILE,
                channel,
                how: "C".into(),
                source,
                record: (from, end),
            };
            match comes {
                None => self.row(&own),
                Some(x) => {
                    let other = before.filter(|_| x.outgoing);
                    self.dissolve(other, (channel, x), own);
                }
            }
            if let Some(extra) = extra {
                self.line(format_args!("{extra}"));
            }
            self.speed(c, source.0);
            let name = self.name(c);
            match comes {
                None => self.line(format_args!("* FROM CLIP NAME: {name}")),
                Some(x) => {
                    let other = before.filter(|_| x.outgoing);
                    let other = other.map_or_else(|| BLACK.to_owned(), |c| self.name(c));
                    self.effect(x);
                    self.line(format_args!("* FROM CLIP NAME: {other}"));
                    self.line(format_args!("* TO CLIP NAME: {name}"));
                }
            }
            // It goes to black.
            if let Some(x) = goes.filter(|x| !x.incoming) {
                self.events += 1;
                let long = x.end - x.start;
                let black = Row {
                    reel: BLACK,
                    channel,
                    how: String::new(),
                    source: (Time::ZERO, long),
                    record: (x.start, x.end),
                };
                self.dissolve(Some(c), (channel, x), black);
                self.effect(x);
                self.line(format_args!("* FROM CLIP NAME: {name}"));
            }
            before = Some(c);
        }
    }

    /// An event of two lines: where the first one is left, and what comes over it.
    fn dissolve(&mut self, other: Option<&Clip>, (channel, x): (&str, &Transition), own: Row<'_>) {
        let at = (x.start, x.start);
        self.row(&Row {
            reel: other.map_or(BLACK, |_| FILE),
            channel,
            how: "C".into(),
            source: other.map_or((Time::ZERO, Time::ZERO), |c| self.shown(c, at)),
            record: at,
        });
        let long = self.s.frame_rate.time_to_frame(x.end - x.start);
        self.row(&Row {
            how: format!("D    {long:03}"),
            ..own
        });
    }

    /// What it is, where it is not the dissolve the list knows.
    fn effect(&mut self, x: &Transition) {
        let plain = matches!(
            x.kind,
            TransitionKind::CrossDissolve | TransitionKind::ConstantPower
        );
        if !plain {
            let name = x.name.to_uppercase();
            self.line(format_args!("* EFFECT NAME: {name}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_keeps_up_with_the_clock() {
        let rate = FrameRate::FPS_29_97;
        let of = |n: i64| timecode(rate, rate.frame_to_time(n));
        assert_eq!(of(0), "00:00:00;00");
        assert_eq!(of(1799), "00:00:59;29");
        assert_eq!(of(1800), "00:01:00;02");
        assert_eq!(of(17_981), "00:09:59;29");
        assert_eq!(of(17_982), "00:10:00;00");
        assert_eq!(of(107_892), "01:00:00;00");
        let rate = FrameRate::FPS_25;
        assert_eq!(timecode(rate, rate.frame_to_time(90_001)), "01:00:00:01");
    }
}
