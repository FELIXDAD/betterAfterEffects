//! The device's one producer owns the live mix and decoders across seeks.
use super::{BLOCK_FRAMES, Block, Monitor};
use crate::audio::{sample_to_time, time_to_sample};
use crate::mix::AudioMix;
use crate::mix::opening::AHEAD;
use bae_model::{Time, TimeRange};
use rtrb::Producer;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

pub(super) enum Command {
    Prepare(AudioMix),
    /// Goes on with this one, from one block to the next.
    Swap(AudioMix),
    Seek {
        epoch: u64,
        at: Time,
        range: TimeRange,
    },
    Stop,
}

/// What is heard within this long after a start has to be there for it.
const AT_FIRST: f64 = 0.1;

/// So many blocks are there before the sound begins: the first ones take the longest.
const AT_START: usize = 4;

struct Cursor {
    epoch: u64,
    /// Rendered so far.
    blocks: usize,
    /// When to look again for what is heard next.
    look: i64,
    next: i64,
    first: i64,
    end: i64,
}

pub(super) fn run(
    messages: &Receiver<Command>,
    mut ring: Producer<Block>,
    monitor: &Monitor,
    rate: u32,
) {
    let mut mix = AudioMix::default();
    let mut cursor: Option<Cursor> = None;
    // The mix that comes next, once it can be heard.
    let mut coming: Option<AudioMix> = None;
    let mut old = [[0.0_f32; 2]; BLOCK_FRAMES];
    bae_platform::sound::raise_priority();
    loop {
        let message = if cursor.is_none() {
            match messages.recv() {
                Ok(msg) => Some(msg),
                Err(_) => return,
            }
        } else if is_full(&ring, &mix, monitor) {
            match messages.recv_timeout(Duration::from_millis(3)) {
                Ok(msg) => Some(msg),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => continue,
            }
        } else {
            match messages.try_recv() {
                Ok(msg) => Some(msg),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            }
        };
        if let Some(msg) = message {
            match msg {
                Command::Prepare(new_mix) => {
                    mix = new_mix;
                    mix.prepare(rate);
                    cursor = None;
                    coming = None;
                    monitor.coming.store(false, Ordering::Release);
                }
                Command::Swap(mut new_mix) => {
                    new_mix.prepare(rate);
                    if cursor.is_some() {
                        coming = Some(new_mix);
                    } else {
                        mix = new_mix;
                        monitor.coming.store(false, Ordering::Release);
                    }
                }
                Command::Seek { epoch, at, range } => {
                    if let Some(new) = coming.take() {
                        mix = new;
                        monitor.coming.store(false, Ordering::Release);
                    }
                    let first = time_to_sample(range.start, rate);
                    let end = time_to_sample(range.end, rate).max(first);
                    let next = time_to_sample(at, rate).clamp(first, end);
                    let at = sample_to_time(next, rate);
                    let until = at + Time::from_seconds(AT_FIRST);
                    mix.try_again();
                    mix.leave_far(at);
                    mix.open_now(at, until.min(sample_to_time(end, rate)));
                    cursor = Some(Cursor {
                        epoch,
                        blocks: 0,
                        look: next,
                        first,
                        end,
                        next,
                    });
                }
                Command::Stop => cursor = None,
            }
            continue;
        }
        let Some(play) = &mut cursor else { continue };
        let mut chunk = ring.write_chunk(1).expect("one producer and a free slot");
        let (a, b) = chunk.as_mut_slices();
        let block = a.first_mut().or_else(|| b.first_mut()).unwrap();
        block.epoch = play.epoch;
        let repeats = monitor.repeat.load(Ordering::Relaxed);
        if play.next >= play.end && repeats {
            play.next = play.first;
            play.look = play.first;
        }
        if play.next >= play.look {
            play.look = play.next + i64::from(rate) / 4;
            let ahead = (AHEAD * f64::from(rate)) as i64;
            let mut ask = |from: i64, to: i64| {
                let [from, to] = [from, to.min(play.end)].map(|at| sample_to_time(at, rate));
                mix.open_ahead(from, to);
            };
            ask(play.next, play.next + ahead);
            // (And from the start again.)
            if repeats && play.next + ahead > play.end {
                ask(play.first, play.first + play.next + ahead - play.end);
            }
        }
        let count = (play.end - play.next).min(BLOCK_FRAMES as i64) as usize;
        block.len = count;
        // The old mix plays on until all of the new one can be read; then, within a block, one
        // comes as the other goes.
        let mut before = None;
        if let Some(new) = coming.as_mut().filter(|_| count > 0) {
            let now = sample_to_time(play.next, rate);
            let end = sample_to_time(play.end, rate);
            new.open_ahead(now, end.min(now + Time::from_seconds(AHEAD)));
            if new.is_ready_at(now) {
                before = coming.take().map(|new| std::mem::replace(&mut mix, new));
                monitor.coming.store(false, Ordering::Release);
            }
        }
        if let Err(error) = mix.render(play.next, rate, &mut block.samples[..count]) {
            tracing::warn!(%error, "Audio preview decode failed");
            block.len = 0;
        }
        if let Some(mut before) = before
            && before.render(play.next, rate, &mut old[..count]).is_ok()
        {
            for (i, (new, old)) in block.samples[..count].iter_mut().zip(&old).enumerate() {
                let t = (i + 1) as f32 / count as f32;
                for (new, old) in new.iter_mut().zip(old) {
                    *new = old + (*new - old) * t;
                }
            }
        }
        play.next += block.len as i64;
        // A zero-length block marks the precise end for the consumer.
        let ended = block.len == 0;
        play.blocks += 1;
        let ready = (ended || play.blocks >= AT_START).then_some(play.epoch);
        if ended {
            cursor = None;
        }
        chunk.commit_all();
        if let Some(epoch) = ready {
            monitor.ready_epoch.store(epoch, Ordering::Release);
        }
    }
}

/// Whether enough waits for the device. Of what somebody mixes while it plays little does: a fader
/// is heard when it is moved, not a quarter of a second later.
fn is_full(ring: &Producer<Block>, mix: &AudioMix, monitor: &Monitor) -> bool {
    let (free, short) = (ring.slots(), monitor.short.load(Ordering::Relaxed));
    let waits = ring.buffer().capacity() - free;
    free == 0 || (short > 0 && waits >= short && mix.is_mixed())
}
