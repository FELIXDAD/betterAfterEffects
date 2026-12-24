//! When playback showed each frame, and why one came late: for a report like "it stops at
//! frame 1332". Off, but with `BAE_LOG=info,bae::pace=debug` (or `--log`): a line for every
//! frame that came late, and one with all of them when playback ends.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use bae_media::time::Timecode;
use bae_model::{FrameRate, PrimPath, Time};
use parking_lot::Mutex;

const TARGET: &str = "bae::pace";
/// Frames whose drawing is remembered: more than are ready ahead of the one shown.
const KEPT: usize = 4096;
/// Intervals written out when playback ends.
const LISTED: usize = 2000;

fn enabled() -> bool {
    tracing::enabled!(target: TARGET, tracing::Level::DEBUG)
}

struct Drawn {
    comp: PrimPath,
    time: Time,
    /// The processor's part, and how much of that it waited for footage.
    took: Duration,
    waited: Duration,
    ready: Option<Instant>,
}

static DRAWN: Mutex<VecDeque<Drawn>> = Mutex::new(VecDeque::new());

/// A frame that is being drawn for playback.
pub(crate) struct Drawing {
    started: Instant,
    waited: Duration,
}

fn waited() -> Duration {
    bae_media::timing::totals().waits.total
}

impl Drawing {
    /// `None` where nobody wants to know.
    pub(crate) fn begin() -> Option<Self> {
        enabled().then(|| Drawing {
            started: Instant::now(),
            waited: waited(),
        })
    }

    pub(crate) fn end(self, comp: &PrimPath, time: Time) {
        let mut drawn = DRAWN.lock();
        drawn.retain(|d| (&d.comp, d.time) != (comp, time));
        if drawn.len() >= KEPT {
            drawn.pop_front();
        }
        drawn.push_back(Drawn {
            comp: comp.clone(),
            time,
            took: self.started.elapsed(),
            waited: waited().saturating_sub(self.waited),
            ready: None,
        });
    }
}

/// The picture of `comp` at `time` can be shown from now on.
pub(crate) fn ready(comp: &PrimPath, time: Time) {
    if !enabled() {
        return;
    }
    let mut drawn = DRAWN.lock();
    if let Some(it) = (drawn.iter_mut().rev()).find(|d| (&d.comp, d.time) == (comp, time)) {
        it.ready.get_or_insert_with(Instant::now);
    }
}

/// How `comp` plays.
pub(crate) struct Playing<'a> {
    pub comp: &'a PrimPath,
    pub rate: FrameRate,
    /// Pictures a second that are to be shown, and frames of the comp from one to the next.
    pub fps: f64,
    pub every: u64,
}

/// One run of playback.
#[derive(Debug, Default)]
pub(crate) struct PaceLog {
    comp: Option<(PrimPath, FrameRate)>,
    planned: f64,
    /// The frame on the screen and since when.
    shown: Option<(i64, Instant)>,
    /// When the window was drawn last, and the longest time between two of those since
    /// the frame came.
    window: Option<(Instant, Duration)>,
    first: i64,
    /// Frames and their milliseconds after the one before.
    frames: Vec<(i64, f64)>,
    late: Vec<(i64, f64)>,
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

fn name(frame: i64, rate: FrameRate) -> String {
    let code = u64::try_from(frame).map(|f| Timecode::from_frame_number(f, rate, false));
    code.map_or_else(|_| frame.to_string(), |code| format!("{frame} ({code})"))
}

/// Whether a frame that is to come after `planned` milliseconds and came after `took` is
/// one a person sees come late: half as long again, and not only by a refresh of the screen.
fn is_late(took: f64, planned: f64) -> bool {
    took > 1.5 * planned && took > planned + 10.0
}

impl PaceLog {
    /// The window is on the screen, with the picture of `time` in it if there is a new one.
    pub(crate) fn presented(&mut self, now: Instant, playing: &Playing<'_>, time: Option<Time>) {
        if enabled()
            && let Some(late) = self.note(now, playing, time)
        {
            tracing::debug!(target: TARGET, "{late}");
        }
    }

    /// What to say of the frame, if it came late.
    fn note(&mut self, now: Instant, playing: &Playing<'_>, time: Option<Time>) -> Option<String> {
        let longest = match &mut self.window {
            Some((last, longest)) => {
                *longest = (*longest).max(now.saturating_duration_since(*last));
                *last = now;
                *longest
            }
            None => {
                self.window = Some((now, Duration::ZERO));
                Duration::ZERO
            }
        };
        let time = time?;
        let frame = playing.rate.time_to_frame(time);
        let Some((before, since)) = self.shown else {
            self.comp = Some((playing.comp.clone(), playing.rate));
            self.first = frame;
            self.shown = Some((frame, now));
            return None;
        };
        if before == frame {
            return None;
        }
        self.shown = Some((frame, now));
        self.window = Some((now, Duration::ZERO));
        // A jump, or once around: as long as one.
        let every = playing.every.max(1);
        let steps = (frame.abs_diff(before) / every).max(1);
        let steps = if steps > 8 { 1 } else { steps };
        self.planned = 1e3 / playing.fps.max(1.0);
        let planned = self.planned * steps as f64;
        let took = ms(now.saturating_duration_since(since));
        self.frames.push((frame, took));
        if !is_late(took, planned) {
            return None;
        }
        self.late.push((frame, took));
        let drawn = DRAWN.lock();
        let it = (drawn.iter().rev()).find(|d| (&d.comp, d.time) == (playing.comp, time));
        let why = match it {
            Some(d) if d.ready.is_some_and(|ready| ready > since) => {
                let ready = d.ready.unwrap_or(now);
                format!(
                    "its picture was ready after {:.0} ms, drawn in {:.0}, {:.0} of them waiting for footage",
                    ms(ready.saturating_duration_since(since)),
                    ms(d.took),
                    ms(d.waited),
                )
            }
            _ => "its picture was ready before".to_owned(),
        };
        Some(format!(
            "frame {} came after {took:.0} ms instead of {planned:.0}: {why}; the window was drawn every {:.0} ms at most",
            name(frame, playing.rate),
            ms(longest),
        ))
    }

    /// Playback has ended, or begins again.
    pub(crate) fn end(&mut self) {
        if let Some(all) = self.summary() {
            tracing::debug!(target: TARGET, "{all}");
        }
    }

    fn summary(&mut self) -> Option<String> {
        // (Without `comp` there is nothing left to say when `run` is dropped.)
        let mut run = std::mem::take(self);
        let (comp, rate) = run.comp.take().filter(|_| !run.frames.is_empty())?;
        let last = run.frames.last().map_or(run.first, |(frame, _)| *frame);
        let all: f64 = run.frames.iter().map(|(_, ms)| ms).sum();
        let list = |frames: &[(i64, f64)]| {
            let each = frames.iter().map(|(frame, ms)| format!("{frame}:{ms:.0}"));
            each.collect::<Vec<_>>().join(" ")
        };
        let listed = run.frames.len().min(LISTED);
        Some(format!(
            "{comp} played from frame {} to {}: {} frames, {:.1} ms from one to the next \
             ({:.1} planned), {} late: {}; frame:ms of the first {listed}: {}",
            name(run.first, rate),
            name(last, rate),
            run.frames.len() + 1,
            all / run.frames.len() as f64,
            run.planned,
            run.late.len(),
            list(&run.late),
            list(&run.frames[..listed]),
        ))
    }
}

impl Drop for PaceLog {
    fn drop(&mut self) {
        if self.comp.is_some() {
            self.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_frame_is_said_with_its_number_and_why() {
        let comp = PrimPath::new("/comps/shot").unwrap();
        let rate = FrameRate::FPS_30;
        let playing = Playing {
            comp: &comp,
            rate,
            fps: 30.0,
            every: 1,
        };
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let time = |frame| Some(rate.frame_to_time(frame));
        let mut log = PaceLog::default();
        assert_eq!(log.summary(), None);
        // A window of 60 Hz: each picture twice, then one that comes after five.
        let mut note = |ms, shown| log.note(at(ms), &playing, shown);
        for (ms, frame) in [(0, 1330), (16, 1330), (33, 1331), (50, 1331), (67, 1332)] {
            assert_eq!(note(ms, time(frame)), None, "{ms}");
        }
        assert_eq!(note(80, None), None);
        DRAWN.lock().push_back(Drawn {
            comp: comp.clone(),
            time: rate.frame_to_time(1333),
            took: Duration::from_millis(70),
            waited: Duration::from_millis(62),
            ready: Some(at(148)),
        });
        let late = note(151, time(1333)).expect("late");
        for part in [
            "frame 1333 (00:00:44:13) came after 84 ms instead of 33",
            "ready after 81 ms, drawn in 70, 62 of them waiting for footage",
            "every 71 ms at most",
        ] {
            assert!(late.contains(part), "{part}: {late}");
        }
        // Around once.
        assert_eq!(note(184, time(1330)), None);
        let all = log.summary().unwrap();
        for part in [
            "from frame 1330 (00:00:44:10) to 1330",
            "5 frames, 46.0 ms",
            "1 late: 1333:84;",
            "1331:33 1332:34 1333:84 1330:33",
        ] {
            assert!(all.contains(part), "{part}: {all}");
        }
        assert_eq!(log.summary(), None);
    }
}
