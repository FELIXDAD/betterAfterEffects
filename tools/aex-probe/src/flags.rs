//! `out_flags` and `out_flags2` of each effect: what GLOBAL_SETUP answers and what
//! `run.py` writes into the PiPL, which must be the same.

// Controls of its own, deep colour, each pixel by itself, other times' inputs; SmartFX, float, several frames.
pub const SMART: [u32; 2] = [0x0200_8402, 0x0800_1400];
// The same, and a larger or a smaller picture.
pub const LEGACY: [u32; 2] = [0x0200_9602, 0];
