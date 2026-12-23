//! `out_flags` and `out_flags2` of each effect: what GLOBAL_SETUP answers and what
//! `run.py` writes into the PiPL, which must be the same.

pub const SMART: [u32; 2] = [0x0200_0400, 0x0800_1400];
pub const LEGACY: [u32; 2] = [0x0200_0400, 0];
