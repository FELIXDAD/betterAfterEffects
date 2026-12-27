//! Files are opened when they are heard, not all of them before the first sound: opening one
//! takes milliseconds, on a network drive seconds, and a comp can have hundreds, hidden pre-comps'
//! among them, whose sound is heard all the same. Those of the moment playback starts at are
//! opened at once, several at a time; the others by threads of their own, ahead of their time.
//!
//! The device never waits for a file: one that is not there in time is silent until it is. A
//! sequence has thousands of clips: their files are closed again when they were heard.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use bae_model::Time;
use parking_lot::Mutex;

use super::{AudioMix, Files, Input, Track};
use crate::conform::ConformedAudio;
use crate::{AudioSource as _, FileAudio, MediaError};

/// How long before it is heard a file is opened. (A network drive takes its time.)
pub(crate) const AHEAD: f64 = 4.0;
/// How long after it was heard the file of a clip is closed.
const AFTER: Time = Time(5 * Time::FLICKS_PER_SECOND);
/// At most so many files at once, however many there are.
const AT_ONCE: usize = 8;
/// How long a start waits for the files of what is heard first.
const PATIENCE: Duration = Duration::from_secs(2);

/// A file to open, and where in it one starts to listen, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wanted {
    pub path: PathBuf,
    pub at: f64,
}

/// What came of opening files before anybody read of them. One that several layers have is there
/// once for each: they are at other places in it.
#[derive(Default)]
pub(crate) struct Opened(Mutex<HashMap<PathBuf, Vec<Result<FileAudio, MediaError>>>>);

impl Opened {
    pub fn take(&self, path: &std::path::Path) -> Option<Result<FileAudio, MediaError>> {
        self.0.lock().get_mut(path)?.pop()
    }

    fn open(&self, wanted: &Wanted, cache: Option<&ConformedAudio>) {
        let file = ConformedAudio::open_source(cache, &wanted.path).map(|mut file| {
            let first = (wanted.at.max(0.0) * f64::from(file.info().sample_rate)) as u64;
            let _ = file.read_window(first, 1);
            file
        });
        let mut all = self.0.lock();
        all.entry(wanted.path.clone()).or_default().push(file);
    }
}

/// Files that threads open, one after the other.
struct Job {
    wanted: Vec<Wanted>,
    next: AtomicUsize,
    cache: Option<Arc<ConformedAudio>>,
    opened: Arc<Opened>,
}

impl Job {
    fn run(&self) {
        // (Playback waits for it: before the threads that draw.)
        bae_platform::sound::raise_priority();
        while let Some(one) = self.wanted.get(self.next.fetch_add(1, Ordering::Relaxed)) {
            // Another mix plays: nobody takes these any more.
            if Arc::strong_count(&self.opened) == 1 {
                break;
            }
            self.opened.open(one, self.cache.as_deref());
        }
    }
}

impl AudioMix {
    /// What of it is heard between `from` and `to` and nobody asked for yet, and asks for that.
    pub(crate) fn wanted(&mut self, from: Time, to: Time) -> Vec<Wanted> {
        let mut out = Vec::new();
        self.want((from.min(to), from.max(to)), &mut out);
        out
    }

    fn want(&mut self, (from, to): (Time, Time), out: &mut Vec<Wanted>) {
        for track in &mut self.tracks {
            let ends = [track.timing.in_point, track.timing.out_point];
            let (from, to) = (from.max(ends[0].min(ends[1])), to.min(ends[0].max(ends[1])));
            if from >= to {
                continue;
            }
            let at = track.source_seconds(from);
            // (Time Remap goes wherever it likes in between.)
            let steps = if track.remap.is_some() { 16 } else { 1 };
            let step = (to - from).as_seconds() / f64::from(steps);
            let times = (1..=steps).map(|i| from + Time::from_seconds(step * f64::from(i)));
            let inside = times.fold((at, at), |(first, last), time| {
                let at = track.source_seconds(time);
                (first.min(at), last.max(at))
            });
            match &mut track.input {
                Input::File(file) if file.file.is_none() && !file.asked => {
                    file.asked = true;
                    let path = file.path.clone();
                    out.push(Wanted { path, at });
                }
                Input::Comp(nested) => nested.mix.want(
                    (
                        Time::from_seconds(inside.0),
                        Time::from_seconds(inside.1) + Time(1),
                    ),
                    out,
                ),
                _ => {}
            }
        }
    }

    /// Has them opened, several at a time: one that takes for ever holds up only its thread. The
    /// receiver hears when all are done.
    fn begin(&mut self, wanted: Vec<Wanted>) -> Receiver<()> {
        let (done, all) = channel();
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let threads = wanted.len().min(AT_ONCE).min(cores.max(2));
        let job = Arc::new(Job {
            wanted,
            next: AtomicUsize::new(0),
            cache: self.cache.clone(),
            opened: self.opened.clone(),
        });
        let mut there = 0;
        for _ in 0..threads {
            let (job, done) = (job.clone(), done.clone());
            let thread = std::thread::Builder::new().name("bae-audio-open".into());
            let begun = thread.spawn(move || {
                job.run();
                drop(done);
            });
            there += usize::from(begun.is_ok());
        }
        if there == 0 {
            // (Without a thread the files are opened when they are read.)
            self.forget();
        }
        all
    }

    /// Nobody opens what was asked for.
    fn forget(&mut self) {
        for track in &mut self.tracks {
            match &mut track.input {
                Input::File(file) => file.asked = false,
                Input::Comp(nested) => nested.mix.forget(),
                Input::Silence => {}
            }
        }
    }

    /// Has what is heard between `from` and `to` opened by then.
    pub(crate) fn open_ahead(&mut self, from: Time, to: Time) {
        let wanted = self.wanted(from, to);
        if !wanted.is_empty() {
            self.begin(wanted);
        }
    }

    /// Opens what is heard between `from` and `to`, and comes back when that is done, or when it
    /// takes too long: what is missing then is heard once it is there.
    pub(crate) fn open_now(&mut self, from: Time, to: Time) {
        let wanted = self.wanted(from, to);
        if !wanted.is_empty() {
            // (Nothing is ever sent: it hears that the last thread is gone.)
            let _ = self.begin(wanted).recv_timeout(PATIENCE);
        }
    }

    /// Whether all that is heard at `now` can be read by now, or never will be. Asks for nothing
    /// and waits for nothing.
    pub(crate) fn is_ready_at(&mut self, now: Time) -> bool {
        let files = Files {
            cache: self.cache.as_deref(),
            opened: &self.opened,
            threads: self.threads.as_ref(),
        };
        self.tracks.iter_mut().all(|track| {
            let (from, to) = track.span();
            if track.goes.failed || !(from..to).contains(&now) {
                return true;
            }
            let inside = track.source_seconds(now);
            if let Input::Comp(nested) = &mut track.input {
                return nested.mix.is_ready_at(Time::from_seconds(inside));
            }
            track.input.open(files).unwrap_or_else(|error| {
                track.goes.failed = true;
                tracing::warn!(%error, "a sound of the preview cannot be read and is left out");
                true
            })
        })
    }

    /// It plays from `now` on: the files of clips that are far from there are closed.
    pub(crate) fn leave_far(&mut self, now: Time) {
        for track in &mut self.tracks {
            let inside = track.source_seconds(now);
            if track.late {
                track.leave(now, &self.opened);
            }
            if let Input::Comp(nested) = &mut track.input {
                nested.mix.leave_far(Time::from_seconds(inside));
            }
        }
    }
}

impl Input {
    fn close(&mut self, opened: &Opened) {
        match self {
            Input::File(file) => {
                // (What is still on its way stays asked for, and is taken when it is wanted again.
                // Another clip may have the same file: each takes one.)
                if file.asked && file.file.is_none() && opened.take(&file.path).is_some() {
                    file.asked = false;
                }
                file.file = None;
                (file.joined, file.picked) = (Vec::new(), Vec::new());
            }
            Input::Comp(nested) => {
                for track in &mut nested.mix.tracks {
                    track.input.close(opened);
                    track.goes.heard = false;
                }
            }
            Input::Silence => {}
        }
    }
}

impl Track {
    /// From when to when it is heard, backwards too.
    fn span(&self) -> (Time, Time) {
        let ends = [self.timing.in_point, self.timing.out_point];
        (ends[0].min(ends[1]), ends[0].max(ends[1]))
    }

    /// Closes its file where that is not heard at `now` nor soon.
    pub(super) fn leave(&mut self, now: Time, opened: &Opened) {
        let (from, to) = self.span();
        let before = Time::from_seconds(AHEAD) + AFTER;
        if now > to.saturating_add(AFTER) || now.saturating_add(before) < from {
            self.input.close(opened);
            self.goes.heard = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
    use serde_json::json;

    const RATE: u32 = 8000;

    struct Scene {
        stage: Stage,
        commands: CommandRegistry,
        folder: tempfile::TempDir,
    }

    fn seconds(s: f64) -> Value {
        Value::Time(Time::from_seconds(s))
    }

    impl Scene {
        /// `/main`, ten seconds long: a clip, and two hidden pre-comps with one each, the
        /// second from the sixth second on.
        fn new() -> Self {
            let mut s = Scene {
                stage: Stage::new(),
                commands: CommandRegistry::with_builtins(),
                folder: tempfile::tempdir().unwrap(),
            };
            for comp in ["/main", "/hidden", "/later"] {
                s.run("prim.create", json!({"path": comp, "prim_type": "Comp"}));
                let layers = format!("{comp}/layers");
                s.run(
                    "prim.create",
                    json!({"path": layers, "prim_type": "Folder"}),
                );
                s.set(comp, "duration", seconds(10.0));
            }
            for (layer, clip, pitch) in [
                ("/main/layers/clip", "now", 220.0),
                ("/hidden/layers/clip", "hidden", 330.0),
                ("/later/layers/clip", "later", 550.0),
            ] {
                let item = s.clip(clip, pitch);
                s.layer(layer, "footage", &item);
            }
            for comp in ["hidden", "later"] {
                let layer = format!("/main/layers/{comp}");
                s.layer(&layer, "pre_comp", &format!("/{comp}"));
                s.set(&layer, "enabled", Value::Bool(false));
            }
            s.set("/main/layers/later", "start_time", seconds(6.0));
            s.set("/main/layers/later", "in_point", seconds(6.0));
            s
        }

        fn run(&mut self, id: &str, params: serde_json::Value) {
            let user = AuthorId::new("user:test").unwrap();
            self.commands
                .execute(&mut self.stage, &user, id, params)
                .unwrap();
        }

        fn set(&mut self, path: &str, attr: &str, value: Value) {
            self.run(
                "attr.set",
                json!({"path": path, "attr": attr, "value": value}),
            );
        }

        fn layer(&mut self, path: &str, kind: &str, source: &str) {
            self.run("prim.create", json!({"path": path, "prim_type": "Layer"}));
            self.set(path, "kind", Value::Enum(kind.into()));
            let source = PrimPath::new(source).unwrap();
            self.set(path, "source", Value::PrimRef(source));
        }

        /// A tone of ten seconds as a footage item.
        fn clip(&mut self, name: &str, pitch: f64) -> String {
            let file = self.folder.path().join(format!("{name}.wav"));
            let mut wav = crate::wav::WavWriter::create(&file, RATE).unwrap();
            let tone = |i: u32| {
                let t = f64::from(i) / f64::from(RATE);
                (0.2 * (t * pitch * std::f64::consts::TAU).sin()) as f32
            };
            let samples: Vec<[f32; 2]> = (0..10 * RATE).map(|i| [tone(i); 2]).collect();
            wav.write(&samples).unwrap();
            wav.finish().unwrap();
            let item = format!("/items/{name}");
            if self.stage.prim(&PrimPath::new("/items").unwrap()).is_none() {
                self.run(
                    "prim.create",
                    json!({"path": "/items", "prim_type": "Folder"}),
                );
            }
            self.run("prim.create", json!({"path": item, "prim_type": "Asset"}));
            self.set(&item, "kind", Value::Enum("footage".into()));
            self.set(&item, "has_audio", Value::Bool(true));
            let file = file.to_string_lossy().into_owned();
            self.set(&item, "file:original", Value::String(file));
            self.set(&item, "duration", seconds(10.0));
            item
        }

        /// As it is written into a file.
        fn written(&self) -> AudioMix {
            let main = PrimPath::new("/main").unwrap();
            let folder = self.folder.path().to_owned();
            let file = move |item: &bae_model::PrimView<'_>| {
                Some(folder.join(format!("{}.wav", item.path().name())))
            };
            AudioMix::with_files(&self.stage, &main, &file)
        }

        /// As it plays.
        fn mix(&self) -> AudioMix {
            let mut mix = self.written();
            mix.prepare(RATE);
            mix
        }
    }

    /// The files of `mix` that are open, by name.
    fn open(mix: &AudioMix) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for track in &mix.tracks {
            match &track.input {
                Input::File(f) if f.file.is_some() => {
                    out.push(f.path.file_stem().unwrap().to_string_lossy().into_owned());
                }
                Input::Comp(nested) => out.extend(open(&nested.mix)),
                _ => {}
            }
        }
        out.sort();
        out
    }

    fn names(wanted: &[Wanted]) -> Vec<String> {
        let name = |w: &Wanted| w.path.file_stem().unwrap().to_string_lossy().into_owned();
        wanted.iter().map(name).collect()
    }

    fn at(s: f64) -> Time {
        Time::from_seconds(s)
    }

    fn sound(mix: &mut AudioMix, from: f64, to: f64) -> Vec<[f32; 2]> {
        let mut out = vec![[0.0; 2]; ((to - from) * f64::from(RATE)) as usize];
        for (i, block) in out.chunks_mut(480).enumerate() {
            let start = (from * f64::from(RATE)) as i64 + i as i64 * 480;
            mix.render(start, RATE, block).unwrap();
        }
        out
    }

    #[test]
    fn a_file_is_opened_when_it_is_heard() {
        let scene = Scene::new();
        let mut mix = scene.mix();
        assert!(open(&mix).is_empty(), "none before anybody listens");
        mix.open_now(at(0.0), at(0.1));
        sound(&mut mix, 0.0, 0.1);
        // The hidden pre-comp's, too: a layer whose eye is closed is heard.
        assert_eq!(open(&mix), ["hidden", "now"]);
        assert!(mix.wanted(at(0.1), at(5.9)).is_empty());
        let wanted = mix.wanted(at(2.5), at(2.5 + AHEAD));
        assert_eq!(names(&wanted), ["later"]);
        assert!(wanted[0].at.abs() < 1e-6);
        assert!(
            mix.wanted(at(2.5), at(2.5 + AHEAD)).is_empty(),
            "asked once"
        );

        // The thread has it ready before its time, and it is taken from there.
        let mut mix = scene.mix();
        mix.open_ahead(at(5.0), at(9.0));
        let began = std::time::Instant::now();
        let ready = |mix: &AudioMix| mix.opened.0.lock().values().map(Vec::len).sum::<usize>();
        while ready(&mix) < 3 {
            assert!(began.elapsed().as_secs() < 20);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::fs::remove_file(scene.folder.path().join("later.wav")).unwrap();
        sound(&mut mix, 6.0, 6.2);
        assert_eq!(ready(&mix), 0);
    }

    /// Whatever its layers do to time, nothing is heard that was not opened for it, and it
    /// sounds as if every file had been open from the start. (Decoded ahead by threads too:
    /// that is how it plays.)
    #[test]
    fn what_is_opened_ahead_is_all_that_is_heard() {
        type Change = fn(&mut Scene);
        let changes: [Change; 5] = [
            |_| {},
            |s| s.set("/main/layers/hidden", "stretch", Value::Float(37.0)),
            |s| {
                s.set("/main/layers/hidden", "stretch", Value::Float(-100.0));
                s.set("/main/layers/hidden", "start_time", seconds(8.0));
            },
            |s| s.set("/hidden/layers/clip", "start_time", seconds(3.0)),
            |s| {
                let layer = "/main/layers/hidden";
                s.set("/hidden/layers/clip", "in_point", seconds(4.0));
                s.set("/hidden/layers/clip", "out_point", seconds(5.0));
                s.set(layer, "time_remap_enabled", Value::Bool(true));
                for (time, value) in [(0.0, 0.0), (1.0, 6.0), (2.0, 0.0)] {
                    let key = bae_model::Keyframe::linear(seconds(value));
                    let time = Time::from_seconds(time).flicks();
                    let key = serde_json::to_value(key).unwrap();
                    s.run(
                        "key.set",
                        json!({"path": layer, "attr": "time_remap", "time": time, "keyframe": key}),
                    );
                }
            },
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut scene = Scene::new();
            change(&mut scene);
            let whole = sound(&mut scene.written(), 0.0, 9.0);
            assert!(whole.iter().any(|s| s[0].abs() > 0.3), "{i}: silent");
            let mut mix = scene.mix();
            mix.open_now(at(0.0), at(9.0));
            for name in ["now", "hidden", "later"] {
                std::fs::remove_file(scene.folder.path().join(format!("{name}.wav"))).unwrap();
            }
            assert!(sound(&mut mix, 0.0, 9.0) == whole, "{i}: sounds other");
        }
    }

    /// One that cannot be read is silent, the others are heard: playing ended for all of
    /// them. Written into a file, that is an error as before.
    #[test]
    fn one_broken_file_takes_no_other_with_it() {
        let scene = Scene::new();
        let whole = sound(&mut scene.written(), 0.0, 1.0);
        std::fs::write(scene.folder.path().join("hidden.wav"), b"no sound at all").unwrap();
        let mut mix = scene.mix();
        let left = sound(&mut mix, 0.0, 1.0);
        assert!(left != whole && left.iter().any(|s| s[0].abs() > 0.15));
        let mut block = [[0.0; 2]; 480];
        assert!(scene.written().render(0, RATE, &mut block).is_err());
        // It is back: heard from the next start on.
        let wav = scene.folder.path().join("now.wav");
        std::fs::copy(wav, scene.folder.path().join("hidden.wav")).unwrap();
        assert!(sound(&mut mix, 0.0, 1.0) == left);
        mix.try_again();
        assert!(sound(&mut mix, 0.0, 1.0) != left);
    }

    /// What playback waits for before its first sound, with four hidden pre-comps of six clips
    /// each, at the playhead or not: `cargo test --release -p bae-media -- --ignored first_sound`.
    #[test]
    #[ignore = "a measurement"]
    fn first_sound() {
        for start in [0.0, 6.0] {
            let mut scene = Scene::new();
            for k in 0..4 {
                let comp = format!("/v{k}");
                scene.run("prim.create", json!({"path": comp, "prim_type": "Comp"}));
                let layers = format!("{comp}/layers");
                scene.run(
                    "prim.create",
                    json!({"path": layers, "prim_type": "Folder"}),
                );
                scene.set(&comp, "duration", seconds(10.0));
                for i in 0..6 {
                    let clip = scene.clip(&format!("v{k}-{i}"), 200.0 + 40.0 * f64::from(i));
                    scene.layer(&format!("{layers}/l{i}"), "footage", &clip);
                }
                let layer = format!("/main/layers/v{k}");
                scene.layer(&layer, "pre_comp", &comp);
                scene.set(&layer, "enabled", Value::Bool(false));
                scene.set(&layer, "in_point", seconds(start));
            }
            let ms = |times: &mut Vec<f64>| {
                times.sort_by(f64::total_cmp);
                format!("{:.2} ms, best {:.2}", times[times.len() / 2], times[0])
            };
            let (mut all, mut first) = (Vec::new(), Vec::new());
            for _ in 0..30 {
                // As it was: every file, one after the other.
                let mut mix = scene.mix();
                let began = std::time::Instant::now();
                for one in mix.wanted(at(0.0), at(10.0)) {
                    mix.opened.open(&one, None);
                }
                all.push(began.elapsed().as_secs_f64() * 1e3);
                let mut mix = scene.mix();
                let began = std::time::Instant::now();
                mix.open_now(at(0.0), at(0.1));
                first.push(began.elapsed().as_secs_f64() * 1e3);
            }
            println!(
                "from {start} s on: all {}; now {}",
                ms(&mut all),
                ms(&mut first)
            );
        }
    }

    /// Clips of a sequence, one behind the other, a second each: only those that are heard about
    /// now are open, played and written; one that was closed is there again when it is.
    #[test]
    fn clips_are_closed_when_they_were_heard() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("one.wav");
        std::fs::write(&path, made::a_second_of(0.25)).unwrap();
        let clips = || {
            let mut mix = made::of(&[path.as_path(); 40]);
            for (i, track) in mix.tracks.iter_mut().enumerate() {
                let from = Time::from_seconds(i as f64);
                (track.timing.start_time, track.timing.in_point) = (from, from);
                track.timing.out_point = from + Time::ONE_SECOND;
            }
            mix
        };
        let is_open = |t: &Track| matches!(&t.input, Input::File(f) if f.file.is_some());
        let most = |mix: &mut AudioMix, plays: bool| {
            let (mut most, mut out) = (0, [[0.0; 2]; 480]);
            for i in 0..4000 {
                if plays && i % 25 == 0 {
                    let now = crate::audio::sample_to_time(i * 480, 48_000);
                    mix.open_now(now, now + Time::from_seconds(AHEAD));
                }
                mix.render(i * 480, 48_000, &mut out).unwrap();
                assert!((out[240][0] - 0.25).abs() < 1e-3, "{i}: {}", out[240][0]);
                most = most.max(mix.tracks.iter().filter(|t| is_open(t)).count());
            }
            most
        };
        assert!(most(&mut clips(), false) <= 8);
        let mut mix = clips();
        mix.prepare(48_000);
        assert!(most(&mut mix, true) <= 12);
        // Back to the start: those at the end are closed, and what is heard is there.
        mix.leave_far(Time::ZERO);
        assert!(!mix.tracks.iter().any(is_open));
        mix.open_now(Time::ZERO, Time::ONE_SECOND);
        let mut out = [[0.0; 2]; 480];
        mix.render(480, 48_000, &mut out).unwrap();
        assert!((out[100][0] - 0.25).abs() < 1e-3);
    }

    /// A file that does not open does not hold up the others, and is silent. (A pipe opens
    /// only when somebody writes to it.)
    #[cfg(unix)]
    #[test]
    fn a_slow_file_is_silent_and_holds_nothing_up() {
        let folder = tempfile::tempdir().unwrap();
        let [good, slow] = ["good.wav", "slow.wav"].map(|n| folder.path().join(n));
        std::fs::write(&good, made::a_second_of(0.25)).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&slow).status();
        assert!(made.unwrap().success());
        let mut mix = made::of(&[&slow, &good]);
        mix.prepare(48_000);
        let begun = std::time::Instant::now();
        mix.open_now(Time::ZERO, Time::ONE_SECOND);
        assert!(begun.elapsed() < Duration::from_secs(6));
        let mut out = [[0.0; 2]; 480];
        mix.render(480, 48_000, &mut out).unwrap();
        assert!((out[100][0] - 0.25).abs() < 1e-3, "{:?}", out[100]);
        let now = crate::audio::sample_to_time(480, 48_000);
        assert!(!mix.is_ready_at(now));
        // The slow one turns out to be none: still the others play.
        std::fs::write(&slow, b"no sound").unwrap();
        for _ in 0..400 {
            mix.render(960, 48_000, &mut out).unwrap();
            if mix.tracks[0].goes.failed {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!((out[100][0] - 0.25).abs() < 1e-3);
        assert!(mix.tracks[0].goes.failed && !mix.tracks[1].goes.failed);
        assert!(mix.is_ready_at(now));
    }
}

/// Mixes of files that are one value for a second.
#[cfg(test)]
pub(crate) mod made {
    use std::path::Path;

    use bae_anim::LayerTiming;

    use super::*;
    use crate::mix::{Footage, Goes, Loudness};

    pub(crate) fn of(files: &[&Path]) -> AudioMix {
        let track = |path: &&Path| Track {
            input: Input::File(Footage::at(path.to_path_buf())),
            kernel: None,
            timing: LayerTiming {
                start_time: Time::ZERO,
                stretch: 100.0,
                in_point: Time::ZERO,
                out_point: Time::ONE_SECOND,
            },
            remap: None,
            loudness: Loudness::default(),
            glides: None,
            effects: Default::default(),
            late: true,
            goes: Goes::default(),
            whose: None,
        };
        AudioMix {
            tracks: files.iter().map(track).collect(),
            ..AudioMix::default()
        }
    }

    /// 48 kHz, one channel, floats.
    pub(crate) fn a_second_of(v: f32) -> Vec<u8> {
        let long = 48_000_u32 * 4;
        let mut out = b"RIFF".to_vec();
        out.extend((36 + long).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16_u32.to_le_bytes());
        out.extend([3_u16, 1].iter().flat_map(|v| v.to_le_bytes()));
        out.extend([48_000_u32, long].iter().flat_map(|v| v.to_le_bytes()));
        out.extend([4_u16, 32].iter().flat_map(|v| v.to_le_bytes()));
        out.extend(b"data");
        out.extend(long.to_le_bytes());
        out.extend(std::iter::repeat_n(v.to_le_bytes(), 48_000).flatten());
        out
    }
}
