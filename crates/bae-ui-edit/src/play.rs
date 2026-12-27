//! Playing a sequence: what time it is. The sound says so where it can be heard, else the
//! computer's clock. A picture that comes too late is left out: the
//! sound never waits for one.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bae_app::Resources;
use bae_media::conform::ConformedAudio;
use bae_media::mix::{AudioMix, Held, Live};
use bae_media::playback::AudioOutput;
use bae_model::{PrimPath, Stage, StageSnapshot, Time, TimeRange};
use bae_render::AssetFiles;

/// Pictures go on without the sound after this long: it comes in when it is there.
const PATIENCE: Duration = Duration::from_millis(700);

#[derive(Default)]
pub(crate) struct Transport {
    sound: Sound,
    playing: Option<Playing>,
    /// What was held was let go: it is heard until the mix has what was written.
    let_go: Option<LetGo>,
}

#[derive(Clone, Copy)]
struct LetGo {
    at: Instant,
    /// A mix came since then.
    new: bool,
}

struct Playing {
    range: TimeRange,
    /// How fast, backwards below nothing. Only at 1 there is sound.
    speed: f64,
    repeat: bool,
    asked: Instant,
    /// Where it was when, by the computer's clock. `None`: it waits for the sound.
    since: Option<(Time, Instant)>,
    heard: Heard,
}

#[derive(Clone, Copy, PartialEq)]
enum Heard {
    No,
    /// Ready to be from here on.
    Cued(Time),
    From(Time),
}

impl Transport {
    pub fn speed(&self) -> Option<f64> {
        self.playing.as_ref().map(|p| p.speed)
    }

    pub fn play(&mut self, from: Time, range: TimeRange, speed: f64, repeat: bool) {
        self.stop();
        let now = Instant::now();
        let silent = speed != 1.0;
        self.playing = Some(Playing {
            range,
            speed,
            repeat,
            asked: now,
            since: silent.then_some((from, now)),
            heard: Heard::No,
        });
        if !silent {
            self.sound.open();
            self.cue(from);
        }
    }

    pub fn stop(&mut self) {
        if self.playing.take().is_some() {
            self.sound.with(AudioOutput::stop);
        }
    }

    fn cue(&mut self, from: Time) {
        let Some(p) = &mut self.playing else { return };
        let (range, repeat) = (p.range, p.repeat);
        p.heard = match self.sound.with(|o| o.cue(from, range, repeat)) {
            Some(()) => Heard::Cued(from),
            None => Heard::No,
        };
    }

    /// The time it is, from `was`. `None`: it does not play (any more).
    pub fn now(&mut self, was: Time) -> Option<Time> {
        let sounds = self.playing.as_ref().is_some_and(|p| {
            // (What it says already is not cued again.)
            p.speed == 1.0 && matches!(p.heard, Heard::From(_))
        });
        let new = self.sound.take_new(sounds);
        if let Some(let_go) = &mut self.let_go {
            let_go.new |= new.is_some();
            let gone = let_go.at.elapsed();
            let over = match let_go.new {
                true => self.sound.settled() || gone > 5 * PATIENCE,
                false => gone > PATIENCE,
            };
            if over {
                self.let_go = None;
                self.sound.live.hold(None);
            }
        }
        let new = new == Some(New::Cue);
        let p = self.playing.as_mut()?;
        let time = |p: &Playing| {
            let (from, at) = p.since?;
            let gone = at.elapsed().as_secs_f64() * p.speed;
            Some(from + Time::from_seconds(gone))
        };
        let now = time(p);
        if new && p.speed == 1.0 {
            self.cue(now.unwrap_or(was));
        }
        let p = self.playing.as_mut()?;
        if let Heard::Cued(from) = p.heard
            && self.sound.with(AudioOutput::ready) == Some(true)
        {
            self.sound.with(AudioOutput::release);
            p.heard = Heard::From(from);
        }
        let heard = match p.heard {
            Heard::From(from) => self.sound.with(|o| (from + o.elapsed(), o.device_lost())),
            _ => None,
        };
        let now = match heard {
            // (Kept for when the device goes.)
            Some((at, lost)) => {
                p.since = Some((at, Instant::now()));
                if lost {
                    p.heard = Heard::No;
                    self.sound.close();
                }
                at
            }
            None => match now {
                Some(now) => now,
                None if p.asked.elapsed() > PATIENCE || self.sound.silent() => {
                    p.since = Some((was, Instant::now()));
                    was
                }
                None => return Some(was),
            },
        };
        let (start, end) = (p.range.start, p.range.end);
        let over = if p.speed < 0.0 {
            now < start
        } else {
            now >= end
        };
        if !over {
            return Some(now);
        }
        if p.repeat && end > start {
            let again = if p.speed < 0.0 { end } else { start };
            p.since = Some((again, Instant::now()));
            if p.speed == 1.0 {
                self.cue(again);
            }
            return Some(again);
        }
        self.stop();
        None
    }

    /// Peaks of left and right since they were asked for last.
    pub fn peaks(&self) -> [f32; 2] {
        let peaks = self.sound.with(AudioOutput::peaks);
        peaks.filter(|_| self.playing.is_some()).unwrap_or_default()
    }

    /// As [`Transport::peaks`], of one track; `None`: of the mix. For the mixers, which take
    /// them from the mix itself: the meters have the device's.
    pub fn peaks_of(&self, track: Option<&PrimPath>) -> [f32; 2] {
        let peaks = self.sound.live.peaks(track);
        let heard = self.speed() == Some(1.0);
        if heard { peaks } else { [0.0; 2] }
    }

    /// A fader or a knob is held: that is heard, before it is written.
    pub fn hold(&mut self, held: Held) {
        self.let_go = None;
        self.sound.live.hold(Some(held));
    }

    /// It was let go, and is written now.
    pub fn let_go(&mut self) {
        self.let_go = Some(LetGo {
            at: Instant::now(),
            new: false,
        });
        if self.playing.is_none() {
            self.let_go = None;
            self.sound.live.hold(None);
        }
    }

    /// What was held is not meant after all.
    pub fn take_back(&mut self) {
        self.let_go = None;
        self.sound.live.hold(None);
    }

    /// Has the sound of `sequence` as it is now worked out, once for each version of the
    /// project.
    pub fn listen(&mut self, stage: &Stage, sequence: &PrimPath, resources: &Resources) {
        self.sound.mix(stage, sequence, resources);
    }
}

/// The device, and what it plays.
#[derive(Default)]
struct Sound {
    shared: Arc<Mutex<Shared>>,
    /// What the mixers do to it while it is heard.
    live: Arc<Live>,
    /// What the newest mix is of.
    of: Option<(PrimPath, u64)>,
}

/// What a new mix comes to.
#[derive(Clone, Copy, PartialEq)]
enum New {
    /// It has to be cued.
    Cue,
    /// It comes in by itself, without a gap.
    GoesOn,
}

#[derive(Default)]
struct Shared {
    device: Device,
    /// A mix is being worked out.
    busy: bool,
    mix: Option<AudioMix>,
    /// The mix that is with the device has something to hear.
    sounds: bool,
}

#[derive(Default)]
enum Device {
    #[default]
    Closed,
    Opening,
    Open(AudioOutput),
    /// There is none.
    None,
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Sound {
    /// The driver may take its time: on a thread.
    fn open(&self) {
        let mut shared = lock(&self.shared);
        if !matches!(shared.device, Device::Closed) {
            return;
        }
        shared.device = Device::Opening;
        let all = self.shared.clone();
        let opened = std::thread::Builder::new()
            .name("bae-edit-sound".into())
            .spawn(move || {
                let device = match AudioOutput::open() {
                    Ok(output) => Device::Open(output),
                    Err(error) => {
                        tracing::warn!("no sound: {error}");
                        Device::None
                    }
                };
                lock(&all).device = device;
            });
        if opened.is_err() {
            shared.device = Device::None;
        }
    }

    fn close(&self) {
        lock(&self.shared).device = Device::Closed;
    }

    /// With the device, if there is one and something to hear.
    fn with<T>(&self, f: impl FnOnce(&AudioOutput) -> T) -> Option<T> {
        let shared = lock(&self.shared);
        match &shared.device {
            Device::Open(output) if shared.sounds => Some(f(output)),
            _ => None,
        }
    }

    /// There will be nothing to wait for.
    fn silent(&self) -> bool {
        let shared = lock(&self.shared);
        let worked_out = !shared.busy && shared.mix.is_none();
        matches!(shared.device, Device::None) || (worked_out && !shared.sounds)
    }

    /// Hands a new mix to the device, if there is one: under what is heard now where something is.
    fn take_new(&self, heard: bool) -> Option<New> {
        let mut shared = lock(&self.shared);
        let shared = &mut *shared;
        let Device::Open(output) = &shared.device else {
            return None;
        };
        let mix = shared.mix.take()?;
        let before = std::mem::replace(&mut shared.sounds, !mix.is_empty());
        if heard && before && shared.sounds {
            output.swap(mix);
            return Some(New::GoesOn);
        }
        output.prepare(mix);
        Some(New::Cue)
    }

    /// The device has the last mix it was given.
    fn settled(&self) -> bool {
        match &lock(&self.shared).device {
            Device::Open(output) => output.settled(),
            _ => true,
        }
    }

    fn mix(&mut self, stage: &Stage, sequence: &PrimPath, resources: &Resources) {
        let same = |(p, r): &(PrimPath, u64)| p == sequence && *r == stage.revision();
        if self.of.as_ref().is_some_and(same) || lock(&self.shared).busy {
            return;
        }
        let known = self.of.take().filter(|(p, _)| p == sequence);
        self.of = Some((sequence.clone(), stage.revision()));
        if known.is_some_and(|(_, r)| !bae_media::mix::may_differ(stage, r)) {
            return;
        }
        lock(&self.shared).busy = true;
        let snapshot = StageSnapshot::take(stage);
        let project = resources
            .get::<bae_ui::files::ProjectFile>()
            .and_then(|p| p.get());
        let cache = resources.get::<Arc<ConformedAudio>>().cloned();
        let (all, sequence) = (self.shared.clone(), sequence.clone());
        let live = self.live.clone();
        let work = move || {
            let files = AssetFiles::open(project.as_deref());
            let mix = snapshot.restore().map(|stage| {
                let place = |asset: &bae_model::PrimView<'_>| files.file(asset).ok().flatten();
                let mix = AudioMix::with_files(&stage, &sequence, &place);
                mix.with_cache(cache).with_live(live)
            });
            let mut shared = lock(&all);
            shared.busy = false;
            match mix {
                Ok(mix) => shared.mix = Some(mix),
                Err(error) => tracing::warn!("no sound: {error}"),
            }
        };
        let thread = std::thread::Builder::new().name("bae-edit-mix".into());
        if thread.spawn(work).is_err() {
            lock(&self.shared).busy = false;
        }
    }
}

impl std::fmt::Debug for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transport")
            .field("speed", &self.speed())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: f64) -> Time {
        Time::from_seconds(t)
    }

    /// Without a device: by the clock.
    #[test]
    fn it_plays_to_the_end_and_back() {
        let mut t = Transport::default();
        t.sound.shared.lock().unwrap().device = Device::None;
        let range = TimeRange::new(s(1.0), s(1.3));
        t.play(s(1.1), range, 1.0, false);
        assert_eq!(t.now(s(1.1)), Some(s(1.1)));
        std::thread::sleep(Duration::from_millis(60));
        let now = t.now(s(1.1)).unwrap();
        assert!(now > s(1.15) && now < s(1.3), "{now:?}");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(t.now(now), None);
        assert_eq!(t.speed(), None);
        t.play(s(1.1), range, -4.0, true);
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(t.now(s(1.1)), Some(s(1.3)));
    }
}
