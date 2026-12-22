//! One persistent decoder per active playhead. Queue decoder-owned images,
//! not RGB copies. A seek invalidates both the queue and the in-flight read.
use super::reader::{Image, Reader};
use crate::{FrameRate, MediaError};
use parking_lot::{Condvar, Mutex};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

struct State {
    head: Option<i64>,
    generation: u64,
    ready: VecDeque<Result<Image, MediaError>>,
    capacity: usize,
    stop: bool,
}
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    cancel: Arc<AtomicBool>,
}
pub(super) struct Queue {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
    decoder: Option<Decoder>,
    count: Option<u64>,
}
struct Decoder {
    reader: Reader,
    next: Option<i64>,
    rate: FrameRate,
}
impl Decoder {
    fn advance(&mut self, index: i64) -> Result<(), MediaError> {
        let frame_seconds = self.rate.den as f64 / self.rate.num as f64;
        let next = self.next.take();
        if next != Some(index) {
            self.reader.seek(index as f64 * frame_seconds)?;
        }
        while self.reader.next()? {
            if next == Some(index)
                || self
                    .reader
                    .seconds()
                    .is_none_or(|pts| (pts / frame_seconds).round() >= index as f64)
            {
                self.next = index.checked_add(1);
                return Ok(());
            }
        }
        Err(MediaError::decode(&self.reader.path, "end of video"))
    }
    fn read(&mut self, index: i64) -> Result<Image, MediaError> {
        let _timer = crate::timing::Timed::new(crate::timing::Stage::Decode);
        let sequential = self.next == Some(index) && index > 0;
        let start = std::time::Instant::now();
        match self.advance(index) {
            Err(MediaError::Canceled) => return Err(MediaError::Canceled),
            Err(_) if self.reader.hardware => {
                self.reader =
                    Reader::open(&self.reader.path, 0, false, self.reader.cancel.clone())?;
                self.next = Some(0);
                self.advance(index)?;
            }
            Ok(()) if sequential => super::admission::observe(
                self.reader.params(),
                self.reader.hardware,
                start.elapsed(),
            ),
            other => other?,
        }
        self.reader.take_image()
    }
    fn run(mut self, shared: &Shared, count: Option<u64>) {
        let mut state = shared.state.lock();
        loop {
            if state.stop {
                return;
            }
            let target = state
                .head
                .and_then(|n| n.checked_add(state.ready.len() as i64));
            let Some(index) = target.filter(|n| {
                state.ready.len() < state.capacity
                    && !state.ready.back().is_some_and(Result::is_err)
                    && count.is_none_or(|len| (*n as u64) < len)
            }) else {
                shared.wake.wait(&mut state);
                continue;
            };
            let generation = state.generation;
            shared.cancel.store(false, Ordering::Release);
            drop(state);
            let frame = self.read(index);
            state = shared.state.lock();
            if state.generation == generation && !state.stop {
                state.ready.push_back(frame);
                shared.wake.notify_one();
            } else {
                self.next = None;
            }
        }
    }
}

impl Queue {
    pub fn new(reader: Reader, rate: FrameRate, count: Option<u64>) -> Self {
        let cancel = reader.cancel.clone();
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    head: None,
                    generation: 0,
                    ready: VecDeque::new(),
                    capacity: 1,
                    stop: false,
                }),
                wake: Condvar::new(),
                cancel,
            }),
            worker: None,
            decoder: Some(Decoder {
                reader,
                next: Some(0),
                rate,
            }),
            count,
        }
    }
    pub fn cancel(&self) -> Arc<AtomicBool> {
        self.shared.cancel.clone()
    }
    pub fn get(&mut self, index: i64) -> Result<Image, MediaError> {
        if let Some(decoder) = self.decoder.take() {
            let shared = self.shared.clone();
            let count = self.count;
            self.worker = Some(
                std::thread::Builder::new()
                    .name("bae-video-decode".into())
                    .spawn(move || {
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            decoder.run(&shared, count)
                        }));
                        if result.is_err() {
                            shared.state.lock().stop = true;
                            shared.wake.notify_all();
                        }
                    })
                    .map_err(|e| MediaError::Unsupported(e.to_string()))?,
            );
        }
        if self.worker.is_none() {
            return Err(MediaError::Canceled);
        }
        let mut state = self.shared.state.lock();
        if state.head != Some(index) {
            self.shared.cancel.store(true, Ordering::Release);
            state.generation = state.generation.wrapping_add(1);
            state.ready.clear();
            state.head = Some(index);
            state.capacity = 1;
        } else {
            state.capacity = 2
        }
        self.shared.wake.notify_one();
        while state.ready.is_empty() && !state.stop {
            self.shared.wake.wait(&mut state);
        }
        let frame = state.ready.pop_front().ok_or(MediaError::Canceled)?;
        if frame.is_ok() {
            state.head = index.checked_add(1);
            // Do not speculate after an isolated random request. A second
            // consecutive demand establishes playback direction.
            if state.capacity == 1 {
                state.capacity = 0;
            }
        } else {
            state.head = None
        }
        self.shared.wake.notify_one();
        frame
    }
}
impl Drop for Queue {
    fn drop(&mut self) {
        self.shared.state.lock().stop = true;
        self.shared.cancel.store(true, Ordering::Release);
        self.shared.wake.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
