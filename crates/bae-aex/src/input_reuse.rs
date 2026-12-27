//! A plug-in's input that is already in its runner's frame memory.
//!
//! Dragging a parameter renders the same frame again and again: the layer
//! before the effect does not change, and converting it into the frame
//! memory every time is wasted (up to a few milliseconds a frame at 4K). It
//! is converted again only when anything about it changed: the picture, the
//! runner process, the memory, where it lies in it, its depth, size or
//! alpha.
//!
//! Plug-ins read their input; one that says it writes it
//! (`PF_OutFlag_I_WRITE_INPUT_BUFFER`) always gets it written. Whether one
//! that does not say so wrote it all the same is checked after every frame
//! on rows spread over the input; one seen doing so gets its input written
//! every frame from then on.

use bae_aex_host::ipc::Depth;
use bae_render::ImageAlpha;

/// Everything that makes the input in the frame memory the one a frame asks
/// for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InputKey {
    /// The picture ([`bae_render::GpuImage::content_key`]).
    pub content: u64,
    /// The runner process.
    pub runner: u32,
    /// Its frame memory ([`bae_aex_host::ipc::FrameMemory::id`]).
    pub memory: u64,
    /// Where the input lies in it.
    pub at: (usize, usize),
    pub depth: Depth,
    pub size: [u32; 2],
    pub alpha: ImageAlpha,
    /// The texel of it that comes first.
    pub from: [i32; 2],
}

/// The input last put into a runner's frame memory, and what its sampled
/// rows held then.
#[derive(Default)]
pub(crate) struct LastInput {
    held: Option<(InputKey, u64)>,
}

impl LastInput {
    /// Whether the frame memory still holds `key`'s input.
    pub fn holds(&self, key: &InputKey) -> bool {
        self.held.as_ref().is_some_and(|(k, _)| k == key)
    }

    /// Something else used the frame memory, or the runner changed.
    pub fn forget(&mut self) {
        self.held = None;
    }

    /// The frame memory now holds `key`'s input; `sample` of it.
    pub fn hold(&mut self, key: InputKey, sample: u64) {
        self.held = Some((key, sample));
    }

    /// After the plug-in rendered: whether its input is as it was (`sample`
    /// now). One that changed is forgotten, and written again next time.
    pub fn unchanged(&mut self, sample: u64) -> bool {
        match self.held {
            Some((_, before)) if before == sample => true,
            Some(_) => {
                self.held = None;
                false
            }
            None => true,
        }
    }
}

/// Rows sampled of an input.
const SAMPLED_ROWS: usize = 16;

/// A fingerprint of an input of `rows` rows of `row_bytes` at `bytes`: rows
/// spread over all of it.
///
/// # Safety
/// `bytes` is valid for `rows * row_bytes` bytes.
pub(crate) unsafe fn sample(bytes: *const u8, row_bytes: usize, rows: usize) -> u64 {
    // (Eight bytes at a time; a change anywhere in a sampled row changes it.)
    let mix = |h: u64, w: u64| (h ^ w).wrapping_mul(0x0100_0000_01b3).rotate_left(29);
    let mut hash = mix(0xcbf2_9ce4_8422_2325, rows as u64);
    let step = rows.div_ceil(SAMPLED_ROWS).max(1);
    for row in (0..rows).step_by(step) {
        // SAFETY: a whole row inside the input, as the caller accepts.
        let bytes = unsafe { std::slice::from_raw_parts(bytes.add(row * row_bytes), row_bytes) };
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            hash = mix(hash, u64::from_le_bytes(*w));
        }
        for b in rest {
            hash = mix(hash, u64::from(*b));
        }
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> InputKey {
        InputKey {
            content: 7,
            runner: 100,
            memory: 1,
            at: (0, 64 * 4),
            depth: Depth::Eight,
            size: [16, 4],
            alpha: ImageAlpha::Premultiplied,
            from: [0, 0],
        }
    }

    /// The frame memory as a runner holds it, and the input BAE puts there.
    struct Frames {
        memory: Vec<u8>,
        last: LastInput,
        writes: usize,
    }

    impl Frames {
        /// One frame of `input` (the picture `content`), by a plug-in that
        /// writes into its input when `scribbles`; what it read.
        fn frame(&mut self, content: u64, input: &[u8], writes_input: bool) -> Vec<u8> {
            let key = InputKey { content, ..key() };
            if !self.last.holds(&key) {
                self.memory.copy_from_slice(input);
                self.writes += 1;
                // SAFETY: the memory's own bytes.
                let s = unsafe { sample(self.memory.as_ptr(), 64, 4) };
                self.last.hold(key, s);
            }
            let read = self.memory.clone();
            if writes_input {
                self.memory[64 * 2 + 5] ^= 0xFF;
            }
            // SAFETY: as above.
            let now = unsafe { sample(self.memory.as_ptr(), 64, 4) };
            self.last.unchanged(now);
            read
        }
    }

    /// Dragging: the same input is written once; another picture, process,
    /// place, depth, size or alpha writes it again.
    #[test]
    fn the_same_input_is_written_once() {
        let mut last = LastInput::default();
        assert!(!last.holds(&key()));
        last.hold(key(), 1);
        assert!(last.holds(&key()));
        for other in [
            InputKey {
                content: 8,
                ..key()
            },
            InputKey {
                runner: 101,
                ..key()
            },
            InputKey { memory: 2, ..key() },
            InputKey {
                at: (64, 64 * 5),
                ..key()
            },
            InputKey {
                depth: Depth::Sixteen,
                ..key()
            },
            InputKey {
                size: [16, 5],
                ..key()
            },
            InputKey {
                alpha: ImageAlpha::Straight,
                ..key()
            },
        ] {
            assert!(!last.holds(&other), "{other:?}");
        }
        last.forget();
        assert!(!last.holds(&key()));
    }

    /// A plug-in that writes into its input without saying so: the next frame
    /// gets its input written again and reads it as it is.
    #[test]
    fn an_input_the_plug_in_wrote_is_written_again() {
        let input: Vec<u8> = (0..64 * 4).map(|i| i as u8).collect();
        let mut frames = Frames {
            memory: vec![0; 64 * 4],
            last: LastInput::default(),
            writes: 0,
        };
        // Reading only: written once for three frames.
        for _ in 0..3 {
            assert_eq!(frames.frame(7, &input, false), input);
        }
        assert_eq!(frames.writes, 1);
        // Writing into it: every frame still reads the input as it is; the
        // first, which found it intact, did not need it written again.
        for _ in 0..3 {
            assert_eq!(frames.frame(7, &input, true), input);
        }
        assert_eq!(frames.writes, 3);
        // Another picture.
        let other: Vec<u8> = input.iter().map(|b| b.wrapping_add(1)).collect();
        assert_eq!(frames.frame(8, &other, false), other);
        assert_eq!(frames.writes, 4);
    }
}
