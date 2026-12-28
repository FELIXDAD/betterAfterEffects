//! Files that are opened while the sound plays: on a thread of their own. On a network
//! drive that can take seconds, and the device never waits. One that is not there in time
//! is silent until it is; one that cannot be opened stays silent, the others play on.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use super::{AudioMix, BEFORE, Footage, Input};
use crate::audio_fx::spectral::{self, Print};
use crate::conform::ConformedAudio;
use crate::item_sound::ItemSound;
use crate::{AudioSource, FileAudio, MediaError};

/// How long a start waits for the files of what is heard first.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct Aside {
    coming: Option<Receiver<Result<FileAudio, MediaError>>>,
    refused: bool,
    /// It was heard of already that it is silent.
    said: bool,
}

/// What has to be listened to before a file plays: which part, what the item says of its sound,
/// which channels.
type Listens = ((f64, f64), ItemSound, Option<[usize; 2]>);

fn open(
    path: &Path,
    cache: Option<Arc<ConformedAudio>>,
    listens: Option<Listens>,
) -> Receiver<Result<FileAudio, MediaError>> {
    let (send, coming) = channel();
    let path = path.to_owned();
    // (Without a thread the receiver has nobody to wait for: it stays silent.)
    let _ = std::thread::Builder::new()
        .name("bae-audio-open".into())
        .spawn(move || {
            let mut file = ConformedAudio::open_source(cache.as_deref(), &path);
            if let (Ok(file), Some(listens)) = (&mut file, listens) {
                listen(file, path, listens);
            }
            let _ = send.send(file);
        });
    coming
}

/// What it sounds like when nobody speaks, for who asks for it when it plays
/// ([`super::Track::listen`]).
fn listen(file: &mut FileAudio, path: PathBuf, (part, sound, pick): Listens) {
    let key = spectral::key(path, part, pick);
    if Print::known(&key).is_some() {
        return;
    }
    let (rate, channels) = (file.info().sample_rate, usize::from(file.info().channels));
    let mut joined = Vec::new();
    let mut heard = Vec::new();
    for (from, long) in Print::moments(part) {
        let [first, many] = [from, long].map(|t: f64| (t * f64::from(rate)) as u64);
        match sound.read(file, &mut joined, first, many) {
            Ok(data) => heard.push(super::stereo(data, channels, pick)),
            // (Whoever plays it says so.)
            Err(_) => return,
        }
    }
    Print::of(&heard, rate).unwrap_or_default().keep(key);
}

impl Footage {
    /// Begins to open it, or looks whether it is open by now; waits `until` then.
    fn open_aside(&mut self, cache: Option<&Arc<ConformedAudio>>, until: Option<Instant>) {
        let Some(aside) = self.aside.as_mut().filter(|a| !a.refused) else {
            return;
        };
        if self.file.is_some() {
            return;
        }
        let listens = self.listens.map(|part| (part, self.sound, self.pick));
        let coming = aside
            .coming
            .get_or_insert_with(|| open(&self.path, cache.cloned(), listens));
        let wait = until.map_or(Duration::ZERO, |t| {
            t.saturating_duration_since(Instant::now())
        });
        let why = match coming.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => return,
            Ok(Ok(file)) => {
                self.file = Some(file);
                None
            }
            Ok(Err(error)) => Some(error.to_string()),
            Err(RecvTimeoutError::Disconnected) => Some("not opened".to_owned()),
        };
        aside.coming = None;
        aside.said = false;
        if let Some(why) = why {
            aside.refused = true;
            tracing::warn!("no sound of {}: {why}", self.path.display());
        }
    }

    /// It should be heard now and is not there.
    pub(super) fn is_missing(&mut self) -> bool {
        let Some(aside) = self.aside.as_mut().filter(|_| self.file.is_none()) else {
            return false;
        };
        if !aside.said && !aside.refused {
            aside.said = true;
            tracing::warn!("silent until it is open: {}", self.path.display());
        }
        true
    }
}

impl super::Track {
    /// Has its file opened when it is soon heard at the sample `start`, and closes it when
    /// it was.
    pub(super) fn come_and_go(
        &mut self,
        start: i64,
        rate: u32,
        cache: Option<&Arc<ConformedAudio>>,
    ) {
        let now = crate::audio::sample_to_time(start, rate);
        let (from, to) = (self.timing.in_point, self.timing.out_point);
        if now < to && now >= from - BEFORE {
            match &mut self.input {
                Input::File(footage) if footage.aside.is_some() => footage.open_aside(cache, None),
                // (What cannot be opened is said when it should be heard.)
                input => drop(input.open(cache.map(AsRef::as_ref))),
            }
        } else if let Input::File(footage) = &mut self.input
            && (now > to + super::AFTER || now < from - BEFORE - super::AFTER)
        {
            footage.close();
        }
    }
}

impl AudioMix {
    /// Before it plays from the sample `start` on: waits for what is heard there at once,
    /// but not for ever.
    pub(crate) fn wait_at(&mut self, start: i64, rate: u32) {
        self.wait_until(start, rate, Instant::now() + PATIENCE);
    }

    /// Whether all that is heard at the sample `start` can be read by now, or never will be; what
    /// is not begins to be opened. Waits for nothing.
    pub(crate) fn is_ready_at(&mut self, start: i64, rate: u32) -> bool {
        self.wait_until(start, rate, Instant::now());
        let now = crate::audio::sample_to_time(start, rate);
        self.tracks.iter_mut().all(|track| {
            if !(track.timing.in_point..track.timing.out_point).contains(&now) {
                return true;
            }
            let inside = track.source_seconds(now) * f64::from(rate);
            match &mut track.input {
                Input::File(footage) => {
                    let coming = footage.aside.as_ref().is_some_and(|a| !a.refused);
                    footage.file.is_some() || !coming
                }
                Input::Comp(nested) => nested.mix.is_ready_at(inside.max(0.0) as i64, rate),
                Input::Silence => true,
            }
        })
    }

    fn wait_until(&mut self, start: i64, rate: u32, until: Instant) {
        let now = crate::audio::sample_to_time(start, rate);
        // (All of them at the same time, then one after the other.)
        for track in self.tracks.iter_mut().filter(|t| t.late) {
            track.come_and_go(start, rate, self.cache.as_ref());
        }
        for track in &mut self.tracks {
            if !(track.timing.in_point..track.timing.out_point).contains(&now) {
                continue;
            }
            let inside = track.source_seconds(now) * f64::from(rate);
            match &mut track.input {
                Input::File(footage) => footage.open_aside(self.cache.as_ref(), Some(until)),
                Input::Comp(nested) => nested.mix.wait_until(inside.max(0.0) as i64, rate, until),
                Input::Silence => {}
            }
        }
    }
}

/// Mixes of files that are one value for a second.
#[cfg(test)]
pub(crate) mod made {
    use bae_anim::LayerTiming;
    use bae_model::Time;

    use super::*;
    use crate::mix::{Loudness, Track};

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

#[cfg(all(test, unix))]
mod tests {
    use super::made::a_second_of;
    use super::*;
    use crate::mix::Track;

    /// A file that does not open does not hold up the others, and is silent. (A pipe opens
    /// only when somebody writes to it.)
    #[test]
    fn a_slow_file_is_silent_and_holds_nothing_up() {
        let folder = tempfile::tempdir().unwrap();
        let [good, slow] = ["good.wav", "slow.wav"].map(|n| folder.path().join(n));
        std::fs::write(&good, a_second_of(0.25)).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&slow).status();
        assert!(made.unwrap().success());
        let mut mix = made::of(&[&slow, &good]);
        mix.prepare_sources(48_000);
        // At once: neither is there.
        let mut out = [[0.0; 2]; 480];
        mix.render(0, 48_000, &mut out).unwrap();
        let begun = Instant::now();
        mix.wait_until(480, 48_000, begun + Duration::from_millis(300));
        assert!(begun.elapsed() < Duration::from_secs(5));
        mix.render(480, 48_000, &mut out).unwrap();
        assert!((out[100][0] - 0.25).abs() < 1e-3, "{:?}", out[100]);
        assert!(!mix.is_ready_at(480, 48_000));
        // The slow one turns out to be none: still the others play.
        std::fs::write(&slow, b"no sound").unwrap();
        for _ in 0..200 {
            mix.render(960, 48_000, &mut out).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!((out[100][0] - 0.25).abs() < 1e-3);
        let refused =
            |t: &Track| matches!(&t.input, Input::File(f) if f.aside.as_ref().unwrap().refused);
        assert!(refused(&mix.tracks[0]) && !refused(&mix.tracks[1]));
        assert!(mix.is_ready_at(960, 48_000));
    }
}
