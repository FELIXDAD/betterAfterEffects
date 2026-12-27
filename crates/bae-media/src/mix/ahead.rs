//! A file decoded ahead of the place that is heard, on threads for that. The one that
//! mixes only takes what is there: with several sounds at a time each used to wait for
//! the disk and the decoders of all the others, and the device ran dry.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};

use parking_lot::{Condvar, Mutex};

use crate::item_sound::Samples;
use crate::meta::AudioInfo;
use crate::{FileAudio, MediaError};

/// As much of a file, in seconds, is decoded before it is needed; again when half of it
/// is used up.
const AHEAD: u64 = 1;
/// Decoded in one go: between two of them another file gets its turn at the lock.
const STEP: u64 = 4096;
/// What was read stays for a while: a filter reaches back.
const BEHIND: u64 = 2048;
/// At most so many files are decoded at the same time.
const THREADS: usize = 4;

pub(super) struct Ahead {
    info: AudioInfo,
    shared: Arc<Shared>,
    threads: Arc<Threads>,
    /// What was asked for last.
    out: Vec<f32>,
}

struct Shared {
    state: Mutex<State>,
    /// More is there, or the thread is done with it.
    news: Condvar,
    channels: usize,
    rate: u64,
}

struct State {
    /// `None` while a thread decodes.
    file: Option<FileAudio>,
    /// Decoded, from sample frame `start` on.
    samples: Vec<f32>,
    start: u64,
    /// The next one to be read.
    at: u64,
    /// The file has no more, or what is wrong with it.
    end: Option<Result<(), MediaError>>,
    /// The thread is to stop: another place is wanted.
    jump: bool,
    /// A thread was told to go on.
    asked: bool,
}

impl State {
    fn end(&self, channels: usize) -> u64 {
        self.start + (self.samples.len() / channels) as u64
    }
}

impl Ahead {
    pub fn new(file: FileAudio, threads: &Arc<Threads>) -> Self {
        let info = Samples::info(&file).clone();
        let shared = Shared {
            channels: usize::from(info.channels.max(1)),
            rate: u64::from(info.sample_rate),
            state: Mutex::new(State {
                file: Some(file),
                samples: Vec::new(),
                start: 0,
                at: 0,
                end: None,
                jump: false,
                asked: false,
            }),
            news: Condvar::new(),
        };
        Self {
            info,
            shared: Arc::new(shared),
            threads: threads.clone(),
            out: Vec::new(),
        }
    }
}

impl Samples for Ahead {
    fn info(&self) -> &AudioInfo {
        &self.info
    }

    fn read_window(&mut self, start: u64, count: u64) -> Result<&[f32], MediaError> {
        let Shared {
            state,
            news,
            channels,
            rate,
        } = &*self.shared;
        let channels = *channels;
        let end = start.saturating_add(count);
        let mut s = state.lock();
        let forwards = start >= s.at;
        s.at = start;
        // Not far behind what is decoded: it is on its way.
        while start >= s.start
            && s.file.is_none()
            && s.end(channels) < end
            && start <= s.end(channels) + rate / 2
        {
            news.wait(&mut s);
        }
        let known = s.end.is_some();
        if start < s.start || !known && s.end(channels) < end || start > s.end(channels) {
            // Another place, or the first one: it is read here and now.
            s.jump = true;
            while s.file.is_none() {
                news.wait(&mut s);
            }
            s.jump = false;
            // Backwards, some of what comes before it with it: every jump costs a seek.
            let back = start < s.start && s.start != s.end(channels);
            let from = start.saturating_sub(if back { rate / 2 } else { 0 });
            let mut file = s.file.take().expect("waited for");
            let read = file.read_window(from, end - from).map(<[f32]>::to_vec);
            s.file = Some(file);
            (s.start, s.samples, s.end) = (from, Vec::new(), None);
            s.samples = read?;
            if s.end(channels) < end {
                s.end = Some(Ok(()));
            }
        }
        self.out.clear();
        let place = |frame: u64| (frame.clamp(s.start, s.end(channels)) - s.start) as usize;
        let (a, b) = (place(start), place(end));
        self.out
            .extend_from_slice(&s.samples[a * channels..b * channels]);
        // What is wrong with it is heard of where that is.
        if s.end(channels) < end && matches!(s.end, Some(Err(_))) {
            let error = s.end.replace(Ok(()));
            return Err(error.and_then(Result::err).expect("matched"));
        }
        let more = s.end.is_none() && s.end(channels) < end + rate * AHEAD / 2;
        if more && forwards && s.file.is_some() && !s.asked {
            s.asked = true;
            self.threads.fill(&self.shared);
        }
        drop(s);
        Ok(&self.out)
    }
}

impl Shared {
    /// Decodes until enough is there.
    fn fill(&self) {
        let mut s = self.state.lock();
        s.asked = false;
        let Some(mut file) = s.file.take() else {
            return;
        };
        loop {
            let from = s.end(self.channels);
            if s.jump || s.end.is_some() || from >= s.at + self.rate * AHEAD {
                break;
            }
            // Only now and then: the rest is moved.
            let behind = s.at.saturating_sub(BEHIND).clamp(s.start, from) - s.start;
            if behind > self.rate / 4 {
                s.samples.drain(..behind as usize * self.channels);
                s.start += behind;
            }
            let read = parking_lot::MutexGuard::unlocked(&mut s, || {
                file.read_window(from, STEP).map(<[f32]>::to_vec)
            });
            match read {
                Ok(more) => {
                    if (more.len() / self.channels) < STEP as usize {
                        s.end = Some(Ok(()));
                    }
                    s.samples.extend(more);
                }
                Err(error) => s.end = Some(Err(error)),
            }
            self.news.notify_all();
        }
        s.file = Some(file);
        self.news.notify_all();
    }
}

/// The threads that decode. They end with the last file that has them.
pub(crate) struct Threads(Mutex<Option<Sender<Weak<Shared>>>>);

impl Threads {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(None)))
    }

    fn fill(&self, file: &Arc<Shared>) {
        let mut jobs = self.0.lock();
        let jobs = jobs.get_or_insert_with(|| {
            let (jobs, next) = channel::<Weak<Shared>>();
            let next = Arc::new(Mutex::new(next));
            for _ in 0..THREADS {
                let next = next.clone();
                // (Without a thread the sound is decoded when it is mixed.)
                let _ = std::thread::Builder::new()
                    .name("bae-audio-decode".into())
                    .spawn(move || Self::run(&next));
            }
            jobs
        });
        let _ = jobs.send(Arc::downgrade(file));
    }

    fn run(next: &Mutex<Receiver<Weak<Shared>>>) {
        bae_platform::sound::raise_priority();
        loop {
            let Ok(file) = next.lock().recv() else {
                return;
            };
            if let Some(file) = file.upgrade() {
                file.fill();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever is read of it in whatever order is what the file has there.
    #[test]
    fn it_reads_as_the_file_does() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ramp.wav");
        let mut wav = crate::wav::WavWriter::create(&path, 8000).unwrap();
        let ramp: Vec<[f32; 2]> = (0..80_000)
            .map(|i| [i as f32 / 80_000.0, -(i as f32) / 80_000.0])
            .collect();
        wav.write(&ramp).unwrap();
        wav.finish().unwrap();
        let mut plain = FileAudio::open(&path).unwrap();
        let mut ahead = Ahead::new(FileAudio::open(&path).unwrap(), &Threads::new());
        assert_eq!(ahead.info(), Samples::info(&plain));
        let mut same = |start: u64, count: u64| {
            let want = Samples::read_window(&mut plain, start, count).unwrap();
            let got = ahead.read_window(start, count).unwrap();
            assert!(got == want, "{count} from {start}");
        };
        // On and on, each a little over the one before, as a filter reads.
        (0..150).for_each(|i| same(i * 480, 500));
        // Backwards, and here and there; past the end, and across it.
        (0..150).rev().for_each(|i| same(i * 480, 500));
        for i in 0..200_u64 {
            same(i * 7919 % 90_000, 1 + i * 131 % 9_000);
        }
        same(79_990, 100);
        same(80_000, 100);
        same(0, 80_001);
        same(1000, 0);
    }
}
