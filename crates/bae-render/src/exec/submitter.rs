//! Hands a frame's commands to the GPU from threads of their own while the
//! frame is still being recorded.
//!
//! wgpu does most of the work of recording when an encoder is finished
//! (barriers, the native commands), about a third of what a frame of many
//! small layers costs. A frame is cut into parts of [`PART`] nodes; parts are
//! finished here side by side, and submitted in order, while the next is
//! recorded.
//!
//! Worker renders ([`crate::Renderer::yield_to_ui`]) are held back here too: one
//! queue serves the renderer and the UI, so a heavy frame submitted at once
//! (50–100 ms with many effects) would hold every UI frame behind it. A part is
//! submitted once the GPU has done the ones before it, if those take it a few
//! milliseconds; the UI's frame runs in between, and recording goes on.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use bae_gpu::{GpuContext, GpuError, wgpu};
use parking_lot::{Condvar, Mutex};

/// Nodes recorded before a part goes to the GPU: enough that the submission's
/// own cost does not count, few enough that a frame has several parts.
const PART: usize = 48;

/// A part has no more than this and one node's to write: effects take the
/// places of their parameters from a ring of 4 MiB, and one part must not use
/// a place twice.
const MOST_BYTES: usize = 1 << 20;

/// A part has no more passes than this and one node's.
const MOST_PASSES: usize = 256;

/// The passes of parts that are finished, or being so, and not submitted, of all
/// renderers. Metal has 4096 command buffers for them and each pass takes two; asking
/// for one more loses the device. An effect that reads other times of an effect that
/// does has thousands of passes in a frame, and a paced part waits for the GPU.
static FINISHED: AtomicUsize = AtomicUsize::new(0);

/// No part is finished before its turn while there are more of them.
const MOST_FINISHED: usize = THREADS * MOST_PASSES;

/// Parts finished at the same time.
const THREADS: usize = 3;

/// A paced part is submitted after this long even if the GPU seems to be at the
/// ones before it still: waiting only lets the UI's frames in between. Long, as
/// parts piled up on the GPU would hold the UI's frames back.
const LONGEST_WAIT: Duration = Duration::from_secs(2);

struct Part {
    /// Parts are submitted in this order.
    number: u64,
    encoder: wgpu::CommandEncoder,
    /// What its commands read. Written when it is submitted, not before: parts
    /// that still wait may read other values in the same place.
    writes: bae_gpu::Writes,
    nodes: usize,
    /// Leave the GPU to the UI in between ([`Paced`]).
    paced: bool,
    /// The renderer's thread has a raised priority: so has this part.
    raised: bool,
}

#[derive(Default)]
struct State {
    /// Parts sent, and parts submitted.
    sent: u64,
    submitted: u64,
    paced: Paced,
    lost: Option<GpuError>,
    panic: Option<Box<dyn std::any::Any + Send>>,
    /// wgpu's errors in parts since the last [`Submitter::wait`].
    errors: u64,
}

struct Shared {
    state: Mutex<State>,
    /// `State::submitted` changed.
    turn: Condvar,
    /// How many nodes the GPU gets at once when paced; adapts to the time
    /// they take it.
    slice: AtomicUsize,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            turn: Condvar::new(),
            slice: AtomicUsize::new(4),
        }
    }
}

/// The threads, started by the first frame that needs them.
#[derive(Default)]
pub(crate) struct Submitter(Option<(mpsc::Sender<Part>, Arc<Shared>)>);

impl Submitter {
    fn started(&mut self, gpu: &Arc<GpuContext>) -> &(mpsc::Sender<Part>, Arc<Shared>) {
        self.0.get_or_insert_with(|| {
            let shared = Arc::new(Shared::default());
            let (parts, received) = mpsc::channel();
            let received = Arc::new(Mutex::new(received));
            for _ in 0..THREADS {
                let (gpu, received, shared) = (gpu.clone(), received.clone(), shared.clone());
                std::thread::Builder::new()
                    .name("bae-submit".into())
                    .spawn(move || run(&gpu, &received, &shared))
                    .expect("a thread");
            }
            (parts, shared)
        })
    }

    /// Whether `nodes` recorded nodes are enough for a part with `left` more
    /// to come, or the `bytes` they read ([`MOST_BYTES`]) or their `passes` are.
    pub fn enough(
        &self,
        nodes: usize,
        left: usize,
        bytes: usize,
        passes: usize,
        paced: bool,
    ) -> bool {
        if left == 0 || bytes > MOST_BYTES || passes > MOST_PASSES {
            return left > 0;
        }
        if !paced && left < 8 {
            return false;
        }
        let slice = match &self.0 {
            Some((_, shared)) if paced => shared.slice.load(Ordering::Relaxed),
            None if paced => 4,
            _ => PART,
        };
        nodes >= slice.min(PART)
    }

    /// Submits `encoder` (the work of `nodes` nodes) after the parts before
    /// it, with the buffer writes this thread collected for it.
    pub fn send(
        &mut self,
        gpu: &Arc<GpuContext>,
        encoder: wgpu::CommandEncoder,
        nodes: usize,
        paced: bool,
    ) {
        let (parts, shared) = self.started(gpu);
        let number = {
            let mut state = shared.state.lock();
            state.sent += 1;
            state.sent - 1
        };
        let part = Part {
            number,
            encoder,
            writes: gpu.later_writes().take(),
            nodes,
            paced,
            raised: bae_gpu::warm_up::is_raised(),
        };
        parts.send(part).expect("the threads run as long as this");
    }

    /// Waits until every part is submitted: before anything else that has to
    /// come after them on the queue. That something was drawn into a texture that does not
    /// exist is only found when its part is finished: an error of this thread, as if it had
    /// done that itself ([`bae_gpu::Faults`]).
    pub fn wait(&self) -> Result<(), GpuError> {
        let Some((_, shared)) = &self.0 else {
            return Ok(());
        };
        let mut state = shared.state.lock();
        shared
            .turn
            .wait_while(&mut state, |state| state.submitted < state.sent);
        bae_gpu::Faults::add(std::mem::take(&mut state.errors));
        if let Some(panic) = state.panic.take() {
            drop(state);
            std::panic::resume_unwind(panic);
        }
        state.lost.take().map_or(Ok(()), Err)
    }
}

fn run(gpu: &GpuContext, parts: &Mutex<mpsc::Receiver<Part>>, shared: &Shared) {
    // Not in the loop's head: the lock would be held while the part is done.
    let next = || parts.lock().recv();
    while let Ok(part) = next() {
        bae_gpu::warm_up::raise_priority(part.raised);
        let faults = bae_gpu::Faults::begin();
        #[cfg(test)]
        if part.nodes == tests::WRONG {
            bae_gpu::simulate_error();
        }
        // A wgpu validation error panics in debug builds: the renderer's to
        // report ([`Submitter::wait`]).
        let catch = |f: &mut dyn FnMut() -> Result<(), GpuError>| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        };
        let (mut encoder, mut commands) = (Some(part.encoder), None);
        let mut writes = part.writes;
        let passes = writes.pushed().max(part.nodes);
        shared.turn.wait_while(&mut shared.state.lock(), |state| {
            state.submitted < part.number
                && FINISHED.load(Ordering::Relaxed) + passes > MOST_FINISHED
        });
        FINISHED.fetch_add(passes, Ordering::Relaxed);
        let finished = catch(&mut || {
            commands = encoder.take().map(wgpu::CommandEncoder::finish);
            Ok(())
        });
        let mut paced = {
            let mut state = shared.state.lock();
            shared
                .turn
                .wait_while(&mut state, |state| state.submitted < part.number);
            std::mem::take(&mut state.paced)
        };
        // This part's turn: nobody else is here.
        let done = finished.and_then(|_| {
            catch(&mut || {
                let ready = if part.paced {
                    paced.ready(gpu, part.number, part.nodes, shared)
                } else {
                    Ok(())
                };
                std::mem::take(&mut writes).put(gpu.queue());
                gpu.queue().submit(commands.take());
                if part.paced {
                    paced.submitted(gpu);
                }
                ready
            })
        });
        let mut state = shared.state.lock();
        match done {
            Ok(Ok(())) => {}
            Ok(Err(lost)) => state.lost = Some(lost),
            Err(panic) => state.panic = Some(panic),
        }
        state.errors += faults.count();
        state.paced = paced;
        FINISHED.fetch_sub(passes, Ordering::Relaxed);
        state.submitted += 1;
        shared.turn.notify_all();
    }
}

/// What the GPU got since it was last seen idle.
#[derive(Default)]
struct Paced {
    nodes: usize,
    since: Option<Instant>,
    /// When it had done all of it.
    done: Arc<OnceLock<Instant>>,
}

impl Paced {
    /// `nodes` more (part `number`) are about to be submitted: waits for the
    /// ones before, if together they are more than the GPU should have at once.
    fn ready(
        &mut self,
        gpu: &GpuContext,
        number: u64,
        nodes: usize,
        shared: &Shared,
    ) -> Result<(), GpuError> {
        let slice = &shared.slice;
        let most = slice.load(Ordering::Relaxed);
        if let Some(since) = self.since
            && self.nodes + nodes > most
        {
            let mut end = None;
            let began = Instant::now();
            gpu.wait_until_or_idle(|idle| {
                end = self.done.get().copied();
                if end.is_none() && !idle && began.elapsed() > LONGEST_WAIT {
                    tracing::warn!(
                        "part {number} waited {:?} for the GPU to do {} nodes, {} parts left",
                        began.elapsed(),
                        self.nodes,
                        shared.state.lock().sent - number,
                    );
                    end = Some(Instant::now());
                }
                end.is_some() || idle
            })?;
            let took = end.unwrap_or_else(Instant::now).duration_since(since);
            slice.store(adapted(most, took.as_secs_f64() * 1e3), Ordering::Relaxed);
            *self = Self::default();
        }
        self.nodes += nodes;
        self.since.get_or_insert_with(Instant::now);
        Ok(())
    }

    fn submitted(&mut self, gpu: &GpuContext) {
        self.done = Arc::default();
        let done = self.done.clone();
        gpu.queue().on_submitted_work_done(move || {
            let _ = done.set(Instant::now());
        });
    }
}

/// The nodes to give the GPU at once when `most` took it `ms`.
fn adapted(most: usize, ms: f64) -> usize {
    if ms < 3.0 {
        (most * 3 / 2 + 1).min(512)
    } else if ms > 8.0 {
        (most / 2).max(1)
    } else {
        most
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_settle_at_a_few_milliseconds() {
        // 0.2 ms a node.
        let mut most = 4;
        for _ in 0..20 {
            most = adapted(most, most as f64 * 0.2);
        }
        assert!((3.0..=8.0).contains(&(most as f64 * 0.2)), "{most}");
        assert_eq!(adapted(1, 50.0), 1);
        assert_eq!(adapted(512, 0.1), 512);
    }

    /// A completion that never arrives does not stop the renderer: an idle GPU
    /// has done everything.
    #[test]
    fn a_lost_completion_does_not_stop_the_renderer() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut paced = Paced {
            nodes: 4,
            since: Some(Instant::now()),
            done: Arc::default(),
        };
        paced.ready(&gpu, 0, 4, &Shared::default()).unwrap();
        assert_eq!((paced.nodes, paced.done.get()), (4, None));
    }

    /// So many nodes: a part with an error of the GPU's.
    pub(super) const WRONG: usize = 12_345;

    /// What draws into a texture that does not exist is found out on the thread that
    /// finishes the part: the frame's has to hear of it.
    #[test]
    fn errors_in_a_part_are_the_frames() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut submitter = Submitter::default();
        let faults = bae_gpu::Faults::begin();
        for (nodes, errors) in [(1, 0), (WRONG, 1), (1, 1)] {
            let encoder = gpu.device().create_command_encoder(&Default::default());
            submitter.send(&gpu, encoder, nodes, false);
            submitter.wait().unwrap();
            assert_eq!(faults.count(), errors);
        }
    }

    /// Parts run in the order they were sent, before what is submitted after
    /// [`Submitter::wait`].
    #[test]
    fn parts_keep_their_order() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let device = gpu.device();
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 4,
                usage,
                mapped_at_creation: false,
            })
        };
        let end = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let value = |v: u32| {
            use bae_gpu::BufferInit as _;
            device.buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: &v.to_ne_bytes(),
                usage: wgpu::BufferUsages::COPY_SRC,
            })
        };
        let copy = |v: u32| {
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_buffer_to_buffer(&value(v), 0, &end, 0, 4);
            encoder
        };
        for paced in [false, true] {
            let mut submitter = Submitter::default();
            for v in 1..=9 {
                submitter.send(&gpu, copy(v), 3, paced);
            }
            submitter.wait().unwrap();
            let slice = end.slice(..);
            slice.map_async(wgpu::MapMode::Read, |r| r.unwrap());
            gpu.wait_idle().unwrap();
            assert_eq!(
                *slice.get_mapped_range().unwrap(),
                9u32.to_ne_bytes()[..],
                "paced: {paced}"
            );
            end.unmap();
        }
    }

    /// Every part reads what was written for it, though all are written to
    /// one place and most wait while the next are recorded.
    #[test]
    fn parts_carry_their_writes() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let buffer = |size, usage| {
            gpu.device().create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        const PARTS: u32 = 64;
        let place = buffer(4, wgpu::BufferUsages::COPY_SRC);
        for paced in [false, true] {
            let read = buffer(u64::from(PARTS) * 4, wgpu::BufferUsages::MAP_READ);
            let mut submitter = Submitter::default();
            for v in 0..PARTS {
                gpu.later_writes().push(&place, 0, &v.to_ne_bytes());
                let mut encoder = gpu.device().create_command_encoder(&Default::default());
                encoder.copy_buffer_to_buffer(&place, 0, &read, u64::from(v) * 4, 4);
                submitter.send(&gpu, encoder, 3, paced);
            }
            submitter.wait().unwrap();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.unwrap());
            gpu.wait_idle().unwrap();
            let bytes = read.slice(..).get_mapped_range().unwrap().to_vec();
            let expected: Vec<u8> = (0..PARTS).flat_map(u32::to_ne_bytes).collect();
            assert_eq!(bytes, expected, "paced: {paced}");
        }
    }
}
