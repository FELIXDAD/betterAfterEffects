//! The device's one producer owns the live mix and decoders across seeks.
use super::{BLOCK_FRAMES, Block, Monitor};
use crate::audio::time_to_sample;
use crate::mix::AudioMix;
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

struct Cursor {
    epoch: u64,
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
    loop {
        let message = if cursor.is_none() {
            match messages.recv() {
                Ok(msg) => Some(msg),
                Err(_) => return,
            }
        } else if ring.slots() == 0 {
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
                    mix.prepare_sources(rate);
                    cursor = None;
                    coming = None;
                    monitor.coming.store(false, Ordering::Release);
                }
                Command::Swap(mut new_mix) => {
                    new_mix.prepare_sources(rate);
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
                    mix.wait_at(next, rate);
                    cursor = Some(Cursor {
                        epoch,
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
        if play.next >= play.end && monitor.repeat.load(Ordering::Relaxed) {
            play.next = play.first;
        }
        let count = (play.end - play.next).min(BLOCK_FRAMES as i64) as usize;
        block.len = count;
        // The old mix plays on until all of the new one can be read; then, within a block, one
        // comes as the other goes.
        let mut before = None;
        if count > 0
            && coming
                .as_mut()
                .is_some_and(|c| c.is_ready_at(play.next, rate))
        {
            let new = coming.take().expect("it is there");
            before = Some(std::mem::replace(&mut mix, new));
            monitor.coming.store(false, Ordering::Release);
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
        if block.len == 0 {
            cursor = None;
        }
        let epoch = block.epoch;
        chunk.commit_all();
        monitor.ready_epoch.store(epoch, Ordering::Release);
    }
}
