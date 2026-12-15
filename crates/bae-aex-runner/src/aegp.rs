//! The AEGP suites (and AE's other application suites) as plug-ins see
//! them in the runner: the functions effects call while they render are
//! answered from the frame BAE sends; every other function of a suite AE
//! always has is a stub that says which one (suite and slot) was called and
//! fails. Suite versions are the numbers plug-ins ask for, not the numbers
//! of the bindings' structs (Layer v14 is AEGP_LayerSuite8).

// The bindings' enum constants are u32 on macOS and i32 on Windows: casts
// that are no-ops on one are needed on the other.
#![allow(clippy::unnecessary_cast)]

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use after_effects_sys as ae;

use bae_aex_host::ipc::LayerKind;

use crate::host::{Call, OtherEffect, When, call, running, unsupported};

// ---------------------------------------------------------------- stubbed suites

/// Suites AE always has whose functions the runner does not give yet:
/// plug-ins get them, and every function says which one was called (its
/// slot in the suite) and fails, so a log shows what to implement next.
const STUBBED_SUITES: [&[u8]; 37] = [
    b"AEGP Stream Suite\0",
    b"AEGP Keyframe Suite\0",
    b"AEGP Dynamic Stream Suite\0",
    b"AEGP Comp Suite\0",
    b"AEGP Utility Suite\0",
    b"PF Color Settings Suite\0",
    b"AEGP Effect Suite\0",
    b"AEGP Layer Suite\0",
    b"AEGP Item Suite\0",
    b"AEGP Proj Suite\0",
    b"AEGP Memory Suite\0",
    b"AEGP Layer Mask Suite\0",
    b"AEGP Mask Outline Suite\0",
    b"AEGP Footage Suite\0",
    b"AEGP Command Suite\0",
    b"AEGP Register Suite\0",
    b"AEGP Render Suite\0",
    b"AEGP Render Options Suite\0",
    b"AEGP Layer Render Options Suite\0",
    b"AEGP World Suite\0",
    b"AEGP Persistent Data Suite\0",
    b"AEGP Collection Suite\0",
    b"AEGP Math Suite\0",
    b"AEGP Marker Suite\0",
    b"AEGP Camera Suite\0",
    b"AEGP Light Suite\0",
    b"AEGP Text Document Suite\0",
    b"AEGP Text Layer Suite\0",
    b"AEGP Composite Suite\0",
    b"AEGP Iterate Suite\0",
    b"AEGP Sound Data Suite\0",
    b"AEGP Hash Suite\0",
    b"AEGP Compute Cache\0",
    b"AEGP Item View Suite\0",
    b"AEGP QueryXform Suite\0",
    b"PF AE App Suite\0",
    b"AEGP Mask Suite\0",
];

/// Where the Layer suite is in [`STUBBED_SUITES`].
const LAYER_SUITE_STUBS: usize = 7;
/// Where the Color Settings suite is in [`STUBBED_SUITES`].
const COLOR_SETTINGS_STUBS: usize = 5;

/// Function slots of a stubbed suite (more than any of them has).
const STUB_SLOTS: usize = 64;
/// Tables for suites AE has that the runner does not, used for discovery
/// and for specific versions that plug-ins acquire without calling.
const SPARE_TABLES: usize = 12;

/// A suite function slot. Stubs read the first eight integer arguments
/// (registers or stack slots of the call; those a caller did not pass are
/// never dereferenced); a slot's real function has the suite's signature.
type Stub =
    unsafe extern "C" fn(usize, usize, usize, usize, usize, usize, usize, usize) -> ae::PF_Err;

/// The integer arguments a stub saw.
pub(crate) type Args = [usize; 8];

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn stub<const S: usize, const I: usize>(
    a0: usize,
    a1: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
    a6: usize,
    a7: usize,
) -> ae::PF_Err {
    stub_called(S, I, &[a0, a1, a2, a3, a4, a5, a6, a7])
}

/// What every stub does (one copy, so each stub is only a jump here).
#[inline(never)]
fn stub_called(suite: usize, slot: usize, args: &Args) -> ae::PF_Err {
    let name = suite_name(suite);
    if discovering() {
        return discovered_slot(&name, slot, args);
    }
    eprintln!(
        "bae-aex-runner: callback not provided: {} #{slot}",
        printable(&name)
    );
    ae::PF_Err_INVALID_CALLBACK as ae::PF_Err
}

/// A `missing!` callback `path` (`struct.field`) was called.
pub(crate) fn missing_called(path: &str, args: &Args) -> ae::PF_Err {
    if discovering() {
        return discovered_callback(path, args);
    }
    eprintln!("bae-aex-runner: callback not provided: {path}");
    ae::PF_Err_INVALID_CALLBACK as ae::PF_Err
}

/// A suite's name without its NUL.
fn printable(name: &[u8]) -> String {
    String::from_utf8_lossy(name.strip_suffix(b"\0").unwrap_or(name)).into_owned()
}

/// The name of stub table `index`'s suite.
fn suite_name(index: usize) -> Vec<u8> {
    match STUBBED_SUITES.get(index) {
        Some(name) => name.to_vec(),
        None => {
            SPARES.lock().unwrap_or_else(|e| e.into_inner())[index - STUBBED_SUITES.len()].clone()
        }
    }
}

// ---------------------------------------------------------------- discover mode

/// A suite version's functions in order, as indices into
/// `suite_table::FUNS`.
pub(crate) struct SuiteFns {
    pub(crate) name: &'static [u8],
    pub(crate) version: i32,
    pub(crate) fns: &'static [u16],
}

/// A suite function: its name and output pointers.
pub(crate) struct Fun {
    pub(crate) name: &'static str,
    pub(crate) outs: &'static [Out],
}

/// An output pointer: its argument slot on Windows x64, its integer
/// register on Apple arm64 (255: none), and the bytes it points to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Out {
    pub(crate) win: u8,
    pub(crate) mac: u8,
    pub(crate) size: usize,
}

/// `try --discover`: functions the runner does not provide return no
/// error with their outputs zeroed, so a plug-in goes on and one run lists
/// every function its path uses.
static DISCOVER: AtomicBool = AtomicBool::new(false);

/// Turns discover mode on (`try --discover`; never in the app).
pub fn discover() {
    DISCOVER.store(true, Ordering::Relaxed);
}

fn discovering() -> bool {
    DISCOVER.load(Ordering::Relaxed)
}

/// Suites only Premiere Pro gives AE plug-ins: discover mode gives them no
/// table, as AE gives none (a plug-in that gets one takes Premiere's path).
const PREMIERE_ONLY: [&[u8]; 4] = [
    b"PF Utility Suite\0",
    b"PF Source Settings Suite\0",
    b"PF Transition Suite\0",
    b"PF Background Frame Suite\0",
];

/// Suites given spare tables, in order.
static SPARES: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

/// Suite versions plug-ins asked for and got.
static ACQUIRED: Mutex<Vec<(Vec<u8>, i32)>> = Mutex::new(Vec::new());

/// Unprovided functions called in discover mode, in the order of their
/// first call, with their call counts.
static DISCOVERED: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());

/// The unprovided functions called so far, and how often.
pub fn discovered() -> Vec<(String, usize)> {
    DISCOVERED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn note(call: String) {
    let mut found = DISCOVERED.lock().unwrap_or_else(|e| e.into_inner());
    match found.iter_mut().find(|(c, _)| *c == call) {
        Some((_, n)) => *n += 1,
        None => {
            eprintln!("bae-aex-runner: discover: {call}");
            found.push((call, 1));
        }
    }
}

/// Slot `slot` of suite `name` in discover mode: logged with its name in
/// each version the plug-in got, outputs zeroed when those agree on them.
fn discovered_slot(name: &[u8], slot: usize, args: &Args) -> ae::PF_Err {
    let versions: Vec<i32> = ACQUIRED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(n, _)| n == name)
        .map(|(_, v)| *v)
        .collect();
    let funs: Vec<&Fun> = versions
        .iter()
        .filter_map(|v| {
            crate::suite_table::SUITES
                .iter()
                .find(|s| s.name == name && s.version == *v)
                .and_then(|s| s.fns.get(slot))
                .map(|&i| &crate::suite_table::FUNS[usize::from(i)])
        })
        .collect();
    let mut names: Vec<&str> = funs.iter().map(|f| f.name).collect();
    names.dedup();
    let numbers: Vec<String> = versions.iter().map(i32::to_string).collect();
    note(format!(
        "{} v{} #{slot} {}",
        printable(name),
        numbers.join("/"),
        if names.is_empty() {
            "?".to_owned()
        } else {
            names.join("/")
        }
    ));
    if funs.len() == versions.len()
        && funs.windows(2).all(|w| w[0].outs == w[1].outs)
        && let Some(f) = funs.first()
    {
        zero(f.outs, args);
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// A `missing!` callback `path` in discover mode: logged, outputs zeroed
/// when every suite function of that name agrees on them.
fn discovered_callback(path: &str, args: &Args) -> ae::PF_Err {
    note(format!("callback {path}"));
    let field = path.rsplit('.').next().unwrap_or(path);
    let mut outs = crate::suite_table::FUNS
        .iter()
        .filter(|f| f.name == field)
        .map(|f| f.outs);
    if let Some(first) = outs.next()
        && outs.all(|o| o == first)
    {
        zero(first, args);
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// Zeroes outputs `outs` among a call's integer arguments.
fn zero(outs: &[Out], args: &Args) {
    for out in outs {
        let at = if cfg!(all(windows, target_arch = "x86_64")) {
            out.win
        } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            out.mac
        } else {
            u8::MAX
        };
        if let Some(&p) = args.get(usize::from(at))
            && p != 0
        {
            // SAFETY: the suite's signature says this argument points to
            // `size` bytes the function writes.
            unsafe { std::ptr::write_bytes(p as *mut u8, 0, out.size) };
        }
    }
}

/// A spare table for suite `name` (one AE has).
fn spare(name: &[u8]) -> Option<*const c_void> {
    let mut spares = SPARES.lock().unwrap_or_else(|e| e.into_inner());
    let i = match spares.iter().position(|n| n == name) {
        Some(i) => i,
        None if spares.len() < SPARE_TABLES => {
            spares.push(name.to_vec());
            spares.len() - 1
        }
        None => return None,
    };
    Some((&raw const STUB_TABLES[STUBBED_SUITES.len() + i]).cast())
}

macro_rules! stub_table {
    ($s:literal; $($i:literal)*) => {
        [$(stub::<$s, $i> as Stub),*]
    };
}

/// One table per stubbed suite; a table is laid out as a suite of function
/// pointers.
static STUB_TABLES: [[Stub; STUB_SLOTS]; 37 + SPARE_TABLES] = [
    stub_table!(0; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(1; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(2; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(3; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(4; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(5; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(6; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(7; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(8; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(9; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(10; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(11; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(12; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(13; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(14; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(15; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(16; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(17; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(18; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(19; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(20; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(21; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(22; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(23; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(24; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(25; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(26; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(27; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(28; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(29; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(30; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(31; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(32; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(33; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(34; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(35; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(36; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(37; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(38; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(39; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(40; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(41; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(42; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(43; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(44; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(45; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(46; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(47; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(48; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
];

/// AEGP_GetEffectLayer: the effect's layer, a handle to the frame's
/// timing (in a frame's commands and the sequence setup).
unsafe extern "C" fn effect_layer(
    effect_ref: ae::PF_ProgPtr,
    layer: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: `effect_ref` is this command's `Call`; `layer` the plug-in's
    // out handle.
    let (call, out) = unsafe { (call(effect_ref), layer.as_mut()) };
    let owner = match &mut call.frame {
        Some(frame) => Some(&mut frame.when),
        None => call.setup_layer.as_mut(),
    };
    match (owner, out) {
        (Some(when), Some(out)) => {
            *out = std::ptr::from_mut(when).cast();
            ae::A_Err_NONE as ae::A_Err
        }
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::A_Err,
    }
}

/// Layer time in comp time `seconds` of `when`'s layer, or comp time.
fn layer_seconds(when: &When, mode: ae::AEGP_LTimeMode, seconds: f64) -> f64 {
    if mode == ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode {
        (seconds - when.layer.start) / when.layer.stretch
    } else {
        seconds
    }
}

/// AEGP_GetLayerInPoint.
unsafe extern "C" fn layer_in_point(
    layer: ae::AEGP_LayerH,
    mode: ae::AEGP_LTimeMode,
    time: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: the layer handle is a `When` from `effect_layer`; `time` the
    // plug-in's out time.
    match unsafe { (layer.cast::<When>().as_ref(), time.as_mut()) } {
        (Some(when), Some(out)) => {
            *out = when.time(layer_seconds(when, mode, when.layer.in_point));
            ae::A_Err_NONE as ae::A_Err
        }
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::A_Err,
    }
}

/// AEGP_GetLayerOffset: the comp time of the layer's time 0.
unsafe extern "C" fn layer_offset(layer: ae::AEGP_LayerH, time: *mut ae::A_Time) -> ae::A_Err {
    // SAFETY: as in `layer_in_point`.
    match unsafe { (layer.cast::<When>().as_ref(), time.as_mut()) } {
        (Some(when), Some(out)) => {
            *out = when.time(when.layer.start);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetLayerDuration.
unsafe extern "C" fn layer_duration(
    layer: ae::AEGP_LayerH,
    mode: ae::AEGP_LTimeMode,
    time: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: as in `layer_in_point`.
    match unsafe { (layer.cast::<When>().as_ref(), time.as_mut()) } {
        (Some(when), Some(out)) => {
            let l = when.layer;
            let span =
                layer_seconds(when, mode, l.out_point) - layer_seconds(when, mode, l.in_point);
            *out = when.time(span.abs());
            ae::A_Err_NONE as ae::A_Err
        }
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::A_Err,
    }
}

/// AEGP_ConvertEffectToCompTime: the effect's layer time to comp time
/// (the layer's start and stretch), in the same time scale.
unsafe extern "C" fn effect_to_comp_time(
    effect_ref: ae::PF_ProgPtr,
    what_time: ae::A_long,
    time_scale: ae::A_u_long,
    comp_time: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: `effect_ref` is this command's `Call`; `comp_time` the
    // plug-in's out time.
    match unsafe { (call(effect_ref).frame.as_ref(), comp_time.as_mut()) } {
        (Some(frame), Some(out)) if time_scale > 0 => {
            let layer = frame.when.layer;
            let seconds = f64::from(what_time) / f64::from(time_scale);
            let comp = layer.start + seconds * layer.stretch;
            *out = ae::A_Time {
                value: (comp * f64::from(time_scale)).round() as ae::A_long,
                scale: time_scale,
            };
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetLayerParentComp: the comp, a handle to the same frame timing.
unsafe extern "C" fn layer_parent_comp(
    layer: ae::AEGP_LayerH,
    comp: *mut ae::AEGP_CompH,
) -> ae::A_Err {
    // SAFETY: `comp` is the plug-in's out handle.
    match (layer.is_null(), unsafe { comp.as_mut() }) {
        (false, Some(out)) => {
            *out = layer.cast();
            ae::A_Err_NONE as ae::A_Err
        }
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::A_Err,
    }
}

/// The working colour space's approximate gamma: what a colour profile
/// handle points to.
static LINEAR_GAMMA: f32 = 1.0;
static ENCODED_GAMMA: f32 = 2.2;

/// AEGP_GetNewWorkingSpaceColorProfile: the comp's working space.
unsafe extern "C" fn working_space_profile(
    _: ae::AEGP_PluginID,
    comp: ae::AEGP_CompH,
    profile: *mut ae::AEGP_ColorProfileP,
) -> ae::A_Err {
    // SAFETY: the comp handle is a `When` from `layer_parent_comp`;
    // `profile` is the plug-in's out handle.
    match unsafe { (comp.cast::<When>().as_ref(), profile.as_mut()) } {
        (Some(when), Some(out)) => {
            let gamma = if when.linear {
                &LINEAR_GAMMA
            } else {
                &ENCODED_GAMMA
            };
            *out = std::ptr::from_ref(gamma).cast_mut().cast();
            ae::A_Err_NONE as ae::A_Err
        }
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::A_Err,
    }
}

/// AEGP_DisposeColorProfile: profiles are static.
unsafe extern "C" fn dispose_profile(_: ae::AEGP_ColorProfileP) -> ae::A_Err {
    ae::A_Err_NONE as ae::A_Err
}

/// AEGP_GetColorProfileApproximateGamma.
unsafe extern "C" fn profile_gamma(
    profile: ae::AEGP_ConstColorProfileP,
    gamma: *mut ae::A_FpShort,
) -> ae::A_Err {
    // SAFETY: profiles point to a gamma; `gamma` is the plug-in's out value.
    match unsafe { (profile.cast::<f32>().as_ref(), gamma.as_mut()) } {
        (Some(g), Some(out)) => {
            *out = *g;
            ae::A_Err_NONE as ae::A_Err
        }
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::A_Err,
    }
}

/// AEGP_IsOCIOColorManagementUsed: BAE does not use OCIO.
unsafe extern "C" fn ocio_used(_: ae::AEGP_PluginID, used: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: `used` is the plug-in's out value.
    match unsafe { used.as_mut() } {
        Some(out) => {
            *out = 0;
            ae::A_Err_NONE as ae::A_Err
        }
        None => ae::PF_Err_BAD_CALLBACK_PARAM as ae::A_Err,
    }
}

/// The PF Color Settings suite: stubs, but for the functions given (their
/// slots are the same in AEGP_ColorSettingsSuite2 to 5, versions 3 to 6;
/// OCIO's is only in 5).
static COLOR_SETTINGS_SUITE: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| {
        let mut table = STUB_TABLES[COLOR_SETTINGS_STUBS];
        type Profile = unsafe extern "C" fn(
            ae::AEGP_PluginID,
            ae::AEGP_CompH,
            *mut ae::AEGP_ColorProfileP,
        ) -> ae::A_Err;
        type Dispose = unsafe extern "C" fn(ae::AEGP_ColorProfileP) -> ae::A_Err;
        type Gamma =
            unsafe extern "C" fn(ae::AEGP_ConstColorProfileP, *mut ae::A_FpShort) -> ae::A_Err;
        type Ocio = unsafe extern "C" fn(ae::AEGP_PluginID, *mut ae::A_Boolean) -> ae::A_Err;
        // SAFETY: each slot gets a function of that slot's signature.
        unsafe {
            table[3] = std::mem::transmute::<Profile, Stub>(working_space_profile);
            table[7] = std::mem::transmute::<Dispose, Stub>(dispose_profile);
            table[8] = std::mem::transmute::<Gamma, Stub>(profile_gamma);
            table[11] = std::mem::transmute::<Ocio, Stub>(ocio_used);
        }
        table
    });

static PF_INTERFACE_SUITE: std::sync::LazyLock<ae::AEGP_PFInterfaceSuite1> =
    std::sync::LazyLock::new(|| ae::AEGP_PFInterfaceSuite1 {
        AEGP_GetEffectLayer: Some(effect_layer),
        AEGP_GetNewEffectForEffect: Some(new_effect_for_effect),
        AEGP_ConvertEffectToCompTime: Some(effect_to_comp_time),
        AEGP_GetEffectCamera: missing!(PFInterfaceSuite.AEGP_GetEffectCamera),
        AEGP_GetEffectCameraMatrix: missing!(PFInterfaceSuite.AEGP_GetEffectCameraMatrix),
    });

/// The Layer suite: stubs, but for the functions given (their slots are
/// the same in every version of AEGP_LayerSuite since 5).
static LAYER_SUITE: std::sync::LazyLock<[Stub; STUB_SLOTS]> = std::sync::LazyLock::new(|| {
    let mut table = STUB_TABLES[LAYER_SUITE_STUBS];
    type InPoint =
        unsafe extern "C" fn(ae::AEGP_LayerH, ae::AEGP_LTimeMode, *mut ae::A_Time) -> ae::A_Err;
    // SAFETY: a slot holds any function pointer the plug-in calls with the
    // suite's signature for that slot; these two have those signatures.
    unsafe {
        type ParentComp = unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::AEGP_CompH) -> ae::A_Err;
        table[6] = std::mem::transmute::<ParentComp, Stub>(layer_parent_comp);
        type Flags = unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::AEGP_LayerFlags) -> ae::A_Err;
        table[10] = std::mem::transmute::<Flags, Stub>(layer_flags);
        type Bounds = unsafe extern "C" fn(
            ae::AEGP_LayerH,
            ae::AEGP_LTimeMode,
            *const ae::A_Time,
            *mut ae::A_FloatRect,
        ) -> ae::A_Err;
        table[27] = std::mem::transmute::<Bounds, Stub>(layer_masked_bounds);
        type ToComp =
            unsafe extern "C" fn(ae::AEGP_LayerH, *const ae::A_Time, *mut ae::A_Time) -> ae::A_Err;
        table[35] = std::mem::transmute::<ToComp, Stub>(layer_to_comp_time);
        type ToWorld = unsafe extern "C" fn(
            ae::AEGP_LayerH,
            *const ae::A_Time,
            *mut ae::A_Matrix4,
        ) -> ae::A_Err;
        table[38] = std::mem::transmute::<ToWorld, Stub>(layer_to_world);
        type Stretch = unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::A_Ratio) -> ae::A_Err;
        table[20] = std::mem::transmute::<Stretch, Stub>(layer_stretch);
        type Offset = unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::A_Time) -> ae::A_Err;
        table[18] = std::mem::transmute::<Offset, Stub>(layer_offset);
        type Object = unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::AEGP_ObjectType) -> ae::A_Err;
        table[28] = std::mem::transmute::<Object, Stub>(layer_object_type);
        type Is = unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::A_Boolean) -> ae::A_Err;
        table[29] = std::mem::transmute::<Is, Stub>(layer_is_3d::<true>);
        table[30] = std::mem::transmute::<Is, Stub>(layer_is_3d::<false>);
        type Active = unsafe extern "C" fn(
            ae::AEGP_LayerH,
            ae::AEGP_LTimeMode,
            *const ae::A_Time,
            *mut ae::A_Boolean,
        ) -> ae::A_Err;
        table[31] = std::mem::transmute::<Active, Stub>(layer_video_active);
        type Id = unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::AEGP_LayerIDVal) -> ae::A_Err;
        table[37] = std::mem::transmute::<Id, Stub>(layer_id);
        table[15] = std::mem::transmute::<InPoint, Stub>(layer_in_point);
        table[16] = std::mem::transmute::<InPoint, Stub>(layer_duration);
        type Count = unsafe extern "C" fn(ae::AEGP_CompH, *mut ae::A_long) -> ae::A_Err;
        table[0] = std::mem::transmute::<Count, Stub>(comp_num_layers);
        type ByIndex =
            unsafe extern "C" fn(ae::AEGP_CompH, ae::A_long, *mut ae::AEGP_LayerH) -> ae::A_Err;
        table[1] = std::mem::transmute::<ByIndex, Stub>(comp_layer_by_index);
        type Index = unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::A_long) -> ae::A_Err;
        table[3] = std::mem::transmute::<Index, Stub>(layer_index);
        type FromId = unsafe extern "C" fn(
            ae::AEGP_CompH,
            ae::AEGP_LayerIDVal,
            *mut ae::AEGP_LayerH,
        ) -> ae::A_Err;
        table[45] = std::mem::transmute::<FromId, Stub>(layer_from_id);
    }
    table
});

/// AEGP_GetCompNumLayers: the comp BAE sent (the effect's layer alone
/// without one).
unsafe extern "C" fn comp_num_layers(_: ae::AEGP_CompH, count: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
    // SAFETY: the plug-in's out value.
    let out = unsafe { count.as_mut() };
    match (frame, out) {
        (Some(frame), Some(out)) => {
            *out = frame.comp.len().max(1) as ae::A_long;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetCompLayerByIndex: 0 is the top layer.
unsafe extern "C" fn comp_layer_by_index(
    _: ae::AEGP_CompH,
    index: ae::A_long,
    layer: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_mut());
    // SAFETY: the plug-in's out value.
    let out = unsafe { layer.as_mut() };
    let (Some(frame), Some(out)) = (frame, out) else {
        return bad();
    };
    let id = if frame.comp.is_empty() {
        (index == 0).then_some(frame.when.layer.id)
    } else {
        usize::try_from(index)
            .ok()
            .and_then(|i| frame.comp.get(i))
            .map(|s| s.when.layer.id)
    };
    match id.and_then(|id| frame.layer_handle(id)) {
        Some(h) => {
            *out = h;
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetLayerIndex: 0 is the top layer.
unsafe extern "C" fn layer_index(layer: ae::AEGP_LayerH, index: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
    // SAFETY: layer handles are `When`s; `index` is the plug-in's out value.
    let (when, out) = unsafe { (layer.cast::<When>().as_ref(), index.as_mut()) };
    match (frame, when, out) {
        (Some(frame), Some(when), Some(out)) => match frame.layer_index(when.layer.id) {
            Some(i) => {
                *out = i as ae::A_long;
                ok()
            }
            None => bad(),
        },
        _ => bad(),
    }
}

/// AEGP_GetLayerFromLayerID.
unsafe extern "C" fn layer_from_id(
    _: ae::AEGP_CompH,
    id: ae::AEGP_LayerIDVal,
    layer: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_mut());
    // SAFETY: the plug-in's out value.
    let out = unsafe { layer.as_mut() };
    match (frame, out) {
        (Some(frame), Some(out)) => match frame.layer_handle(id as u32) {
            Some(h) => {
                *out = h;
                ok()
            }
            None => bad(),
        },
        _ => bad(),
    }
}

// ---------------------------------------------------------------- tables

/// A stubbed suite's table with `slots` given real functions.
fn table(stubs: usize, slots: &[(usize, Stub)]) -> [Stub; STUB_SLOTS] {
    let mut table = STUB_TABLES[stubs];
    for &(slot, f) in slots {
        table[slot] = f;
    }
    table
}

/// A function in a stub table's slot.
macro_rules! slot {
    ($f:expr, $ty:ty) => {{
        let f: $ty = $f;
        // SAFETY: the slot is called with this function's signature; the
        // table only stores it.
        unsafe { std::mem::transmute::<$ty, Stub>(f) }
    }};
}

mod render;
mod script;

pub use script::{Script, has_idle_hooks, idle, set_idle_stamp};

fn stubs_of(name: &[u8]) -> usize {
    STUBBED_SUITES
        .iter()
        .position(|n| *n == name)
        .expect("a stubbed suite")
}

/// The suites this module answers: `name` at `version`, the version a
/// plug-in asks for. Each suite and version is logged once, so a stub's
/// slot in the log can be read against the right struct.
pub(crate) fn suite(name: &[u8], version: i32) -> Option<*const c_void> {
    let v = |n: u32| version == n as i32;
    let found: *const c_void = match name {
        n if n == ae::kAEGPPFInterfaceSuite => (&raw const *PF_INTERFACE_SUITE).cast(),
        n if n == ae::kAEGPLayerSuite => (&raw const *LAYER_SUITE).cast(),
        n if n == ae::kAEGPColorSettingsSuite => (&raw const *COLOR_SETTINGS_SUITE).cast(),
        n if n == ae::kAEGPPersistentDataSuite && v(ae::kAEGPPersistentDataSuiteVersion4) => {
            (&raw const *PERSISTENT_DATA_SUITE4).cast()
        }
        n if n == ae::kAEGPPersistentDataSuite && v(ae::kAEGPPersistentDataSuiteVersion3) => {
            (&raw const *PERSISTENT_DATA_SUITE3).cast()
        }
        n if n == ae::kAEGPUtilitySuite && v(ae::kAEGPUtilitySuiteVersion6) => {
            (&raw const *UTILITY_SUITE6).cast()
        }
        n if n == ae::kAEGPUtilitySuite && v(ae::kAEGPUtilitySuiteVersion5) => {
            (&raw const *UTILITY_SUITE5).cast()
        }
        n if n == ae::kAEGPUtilitySuite && v(ae::kAEGPUtilitySuiteVersion3) => {
            (&raw const *UTILITY_SUITE3).cast()
        }
        n if n == ae::kAEGPRegisterSuite && v(ae::kAEGPRegisterSuiteVersion5) => {
            (&raw const *REGISTER_SUITE5).cast()
        }
        n if n == ae::kPFAppSuite && v(ae::kPFAppSuiteVersion4) => (&raw const *APP_SUITE4).cast(),
        n if n == ae::kAEGPEffectSuite => (&raw const *EFFECT_SUITE).cast(),
        n if n == ae::kAEGPStreamSuite => (&raw const *STREAM_SUITE).cast(),
        n if n == ae::kAEGPComputeCacheSuite && v(ae::kAEGPComputeCacheSuiteVersion1) => {
            (&raw const COMPUTE_CACHE_SUITE).cast()
        }
        n if n == ae::kAEGPCompSuite && !v(ae::kAEGPCompSuiteVersion1) => {
            let table: &[Stub; STUB_SLOTS] = if version < ae::kAEGPCompSuiteVersion5 as i32 {
                &COMP_SUITE2
            } else if version < ae::kAEGPCompSuiteVersion10 as i32 {
                &COMP_SUITE5
            } else {
                &COMP_SUITE10
            };
            (&raw const *table).cast()
        }
        n if n == ae::kAEGPLayerRenderOptionsSuite
            && v(ae::kAEGPLayerRenderOptionsSuiteVersion1) =>
        {
            (&raw const *render::OPTIONS_SUITE1).cast()
        }
        n if n == ae::kAEGPLayerRenderOptionsSuite
            && v(ae::kAEGPLayerRenderOptionsSuiteVersion2) =>
        {
            (&raw const *render::OPTIONS_SUITE2).cast()
        }
        n if n == ae::kAEGPRenderSuite && v(ae::kAEGPRenderSuiteVersion4) => {
            (&raw const *render::RENDER_SUITE4).cast()
        }
        n if n == ae::kAEGPRenderSuite && v(ae::kAEGPRenderSuiteVersion5) => {
            (&raw const *render::RENDER_SUITE5).cast()
        }
        n if n == ae::kAEGPWorldSuite && v(ae::kAEGPWorldSuiteVersion2) => {
            (&raw const *render::WORLD_SUITE2).cast()
        }
        n if n == ae::kAEGPWorldSuite && v(ae::kAEGPWorldSuiteVersion3) => {
            (&raw const *render::WORLD_SUITE3).cast()
        }
        n if n == ae::kAEGPMemorySuite && v(ae::kAEGPMemorySuiteVersion1) => {
            (&raw const *script::MEMORY_SUITE1).cast()
        }
        n if n == ae::kAEGPItemSuite && version >= ae::kAEGPItemSuiteVersion6 as i32 => {
            (&raw const *script::ITEM_SUITE).cast()
        }
        n if n == ae::kAEGPItemSuite => (&raw const *script::ITEM_SUITE_OLD).cast(),
        // Windows Sapphire expects these AE tables even when no slot is
        // used. Keep the normal error for any unimplemented callback.
        #[cfg(windows)]
        b"PF Param Utils Suite\0" if version == 2 => spare(name)?,
        #[cfg(windows)]
        b"PF Path Data Suite\0" | b"PF Batch Sampling Suite\0" if version == 1 => spare(name)?,
        n => match STUBBED_SUITES.iter().position(|s| *s == n) {
            Some(i) => (&raw const STUB_TABLES[i]).cast(),
            None if discovering()
                && !PREMIERE_ONLY.contains(&n)
                && crate::suite_table::SUITES.iter().any(|s| s.name == n) =>
            {
                spare(n)?
            }
            None => return None,
        },
    };
    let mut seen = ACQUIRED.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.iter().any(|(n, v)| n == name && *v == version) {
        seen.push((name.to_vec(), version));
        eprintln!("bae-aex-runner: suite {} v{version}", printable(name));
    }
    Some(found)
}

fn ok() -> ae::A_Err {
    ae::A_Err_NONE as ae::A_Err
}

fn bad() -> ae::A_Err {
    ae::PF_Err_BAD_CALLBACK_PARAM as ae::A_Err
}

// ---------------------------------------------------------------- layers

/// AEGP_GetLayerFlags: on, with its effects on; adjustment and 3D as BAE
/// says.
unsafe extern "C" fn layer_flags(
    layer: ae::AEGP_LayerH,
    flags: *mut ae::AEGP_LayerFlags,
) -> ae::A_Err {
    // SAFETY: the layer handle is a `When` from `effect_layer`; `flags` is
    // the plug-in's out value.
    match unsafe { (layer.cast::<When>().as_ref(), flags.as_mut()) } {
        (Some(when), Some(out)) => {
            let mut f = ae::AEGP_LayerFlag_VIDEO_ACTIVE | ae::AEGP_LayerFlag_EFFECTS_ACTIVE;
            if when.layer.adjustment {
                f |= ae::AEGP_LayerFlag_ADJUSTMENT_LAYER;
            }
            if when.layer.three_d {
                f |= ae::AEGP_LayerFlag_LAYER_IS_3D;
            }
            *out = f as ae::AEGP_LayerFlags;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetLayerMaskedBounds: the layer's content bounds, in its pixels.
unsafe extern "C" fn layer_masked_bounds(
    layer: ae::AEGP_LayerH,
    _: ae::AEGP_LTimeMode,
    _: *const ae::A_Time,
    bounds: *mut ae::A_FloatRect,
) -> ae::A_Err {
    // SAFETY: the layer handle is a `When` from `effect_layer`; `bounds` is
    // the plug-in's out value.
    match unsafe { (layer.cast::<When>().as_ref(), bounds.as_mut()) } {
        (Some(when), Some(_)) if when.layer.bounds[0].is_nan() => {
            // SAFETY: called while the plug-in runs a command.
            match unsafe { running() } {
                Some(call) => unsupported(call, "another layer's bounds"),
                None => bad(),
            }
        }
        (Some(when), Some(out)) => {
            let [left, top, right, bottom] = when.layer.bounds;
            *out = ae::A_FloatRect {
                left,
                top,
                right,
                bottom,
            };
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_ConvertLayerToCompTime: through the layer's start and stretch.
unsafe extern "C" fn layer_to_comp_time(
    layer: ae::AEGP_LayerH,
    layer_time: *const ae::A_Time,
    comp_time: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: the layer handle is a `When` from `effect_layer`; the times
    // are the plug-in's.
    match unsafe {
        (
            layer.cast::<When>().as_ref(),
            layer_time.as_ref(),
            comp_time.as_mut(),
        )
    } {
        (Some(when), Some(t), Some(out)) if t.scale > 0 => {
            let seconds = f64::from(t.value) / f64::from(t.scale);
            let comp = when.layer.start + seconds * when.layer.stretch;
            *out = ae::A_Time {
                value: (comp * f64::from(t.scale)).round() as ae::A_long,
                scale: t.scale,
            };
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetLayerStretch: comp time per layer time, as a ratio.
unsafe extern "C" fn layer_stretch(layer: ae::AEGP_LayerH, stretch: *mut ae::A_Ratio) -> ae::A_Err {
    // SAFETY: the layer handle is a `When` from `effect_layer`; `stretch`
    // is the plug-in's out value.
    match unsafe { (layer.cast::<When>().as_ref(), stretch.as_mut()) } {
        (Some(when), Some(out)) => {
            let den: u32 = 10_000;
            let num = (when.layer.stretch * f64::from(den)).round() as i64;
            let (mut a, mut b) = (num.unsigned_abs(), u64::from(den));
            while b != 0 {
                (a, b) = (b, a % b);
            }
            let g = a.max(1);
            *out = ae::A_Ratio {
                num: (num / g as i64) as ae::A_long,
                den: (u64::from(den) / g) as ae::A_u_long,
            };
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetLayerObjectType.
unsafe extern "C" fn layer_object_type(
    layer: ae::AEGP_LayerH,
    ty: *mut ae::AEGP_ObjectType,
) -> ae::A_Err {
    // SAFETY: as in `layer_stretch`.
    match unsafe { (layer.cast::<When>().as_ref(), ty.as_mut()) } {
        (Some(when), Some(out)) => {
            *out = match when.layer.kind {
                LayerKind::Av => ae::AEGP_ObjectType_AV,
                LayerKind::Text => ae::AEGP_ObjectType_TEXT,
                LayerKind::Shape => ae::AEGP_ObjectType_VECTOR,
                LayerKind::Model => ae::AEGP_ObjectType_3D_MODEL,
            } as ae::AEGP_ObjectType;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_IsLayer3D (`three_d`) and AEGP_IsLayer2D (not).
unsafe extern "C" fn layer_is_3d<const THREE_D: bool>(
    layer: ae::AEGP_LayerH,
    is: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: as in `layer_stretch`.
    match unsafe { (layer.cast::<When>().as_ref(), is.as_mut()) } {
        (Some(when), Some(out)) => {
            *out = ae::A_Boolean::from(when.layer.three_d == THREE_D);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_IsVideoActive: between its in and out points (its video is on).
unsafe extern "C" fn layer_video_active(
    layer: ae::AEGP_LayerH,
    mode: ae::AEGP_LTimeMode,
    time: *const ae::A_Time,
    active: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: as in `layer_stretch`; `time` is the plug-in's.
    match unsafe {
        (
            layer.cast::<When>().as_ref(),
            time.as_ref(),
            active.as_mut(),
        )
    } {
        (Some(when), Some(t), Some(out)) if t.scale > 0 => {
            let seconds = f64::from(t.value) / f64::from(t.scale);
            let comp = if mode == ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode {
                when.layer.start + seconds * when.layer.stretch
            } else {
                seconds
            };
            *out = ae::A_Boolean::from((when.layer.in_point..when.layer.out_point).contains(&comp));
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetLayerID.
unsafe extern "C" fn layer_id(layer: ae::AEGP_LayerH, id: *mut ae::AEGP_LayerIDVal) -> ae::A_Err {
    // SAFETY: as in `layer_stretch`.
    match unsafe { (layer.cast::<When>().as_ref(), id.as_mut()) } {
        (Some(when), Some(out)) => {
            *out = when.layer.id as ae::AEGP_LayerIDVal;
            ok()
        }
        _ => bad(),
    }
}

/// Whether `t` (in `mode`) is the frame's time, to its time unit.
fn is_now(when: &When, mode: ae::AEGP_LTimeMode, t: &ae::A_Time) -> bool {
    t.scale > 0
        && (f64::from(t.value) / f64::from(t.scale)
            - layer_seconds(when, mode, when.comp_seconds()))
        .abs()
            <= 0.5 / f64::from(t.scale)
}

/// AEGP_GetLayerToWorldXform: the layer's matrix at the frame's time (BAE
/// sends no other).
unsafe extern "C" fn layer_to_world(
    layer: ae::AEGP_LayerH,
    comp_time: *const ae::A_Time,
    transform: *mut ae::A_Matrix4,
) -> ae::A_Err {
    // SAFETY: the layer handle is a `When` from `effect_layer`; the time
    // and matrix are the plug-in's.
    match unsafe {
        (
            layer.cast::<When>().as_ref(),
            comp_time.as_ref(),
            transform.as_mut(),
        )
    } {
        (Some(when), Some(t), Some(out)) => {
            if !is_now(when, ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode, t) {
                eprintln!("bae-aex-runner: the layer's transform at another time is not provided");
                return bad();
            }
            let Some(m) = when.layer.to_world else {
                eprintln!("bae-aex-runner: the layer's transform is not provided ahead of time");
                return bad();
            };
            out.mat = m;
            ok()
        }
        _ => bad(),
    }
}

// ---------------------------------------------------------------- comps

/// AEGP_GetCompBGColor: the comp's background, opaque.
unsafe extern "C" fn comp_bg_color(
    comp: ae::AEGP_CompH,
    color: *mut ae::AEGP_ColorVal,
) -> ae::A_Err {
    // SAFETY: the comp handle is a `When` from `layer_parent_comp`; `color`
    // is the plug-in's out value.
    match unsafe { (comp.cast::<When>().as_ref(), color.as_mut()) } {
        (Some(when), Some(out)) => {
            let [r, g, b] = when.layer.comp_background;
            *out = ae::AEGP_ColorVal {
                alphaF: 1.0,
                redF: r,
                greenF: g,
                blueF: b,
            };
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetCompFramerate: the comp's frames per second.
unsafe extern "C" fn comp_framerate(comp: ae::AEGP_CompH, fps: *mut ae::A_FpLong) -> ae::A_Err {
    // SAFETY: the comp handle is a `When` from `layer_parent_comp`; `fps`
    // is the plug-in's out value.
    match unsafe { (comp.cast::<When>().as_ref(), fps.as_mut()) } {
        (Some(when), Some(out)) if when.at.step > 0 => {
            *out = f64::from(when.at.scale) / f64::from(when.at.step);
            ok()
        }
        _ => bad(),
    }
}

/// The Comp suite in AEGP_CompSuite2 to 12 (every version but 4): slot 4
/// is GetCompBGColor; GetCompFramerate is at `framerate`, which moved.
fn comp_suite(framerate: usize) -> [Stub; STUB_SLOTS] {
    type Bg = unsafe extern "C" fn(ae::AEGP_CompH, *mut ae::AEGP_ColorVal) -> ae::A_Err;
    type Fps = unsafe extern "C" fn(ae::AEGP_CompH, *mut ae::A_FpLong) -> ae::A_Err;
    table(
        stubs_of(ae::kAEGPCompSuite),
        &[
            (4, slot!(comp_bg_color, Bg)),
            (framerate, slot!(comp_framerate, Fps)),
        ],
    )
}

/// AEGP_CompSuite2 to 4.
static COMP_SUITE2: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| comp_suite(6));
/// AEGP_CompSuite5 to 9.
static COMP_SUITE5: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| comp_suite(7));
/// AEGP_CompSuite10 to 12.
static COMP_SUITE10: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| comp_suite(11));

// ---------------------------------------------------------------- effects

/// The call an effect handle is: the effect's own (`None` for another
/// layer's effect).
///
/// # Safety
/// `effect` is a handle the runner gave out; called while the plug-in
/// runs a command.
unsafe fn own_effect<'a>(effect: ae::AEGP_EffectRefH) -> Option<&'a mut Call> {
    // SAFETY: as the caller accepts.
    let other = unsafe { running() }
        .and_then(|c| c.frame.as_ref())
        .is_some_and(|f| {
            f.other_effects
                .iter()
                .any(|e| std::ptr::eq(&**e, effect.cast::<OtherEffect>()))
        });
    // SAFETY: as the caller accepts: handles that are not other layers'
    // effects are calls (`new_effect_for_effect`).
    (!other && !effect.is_null()).then(|| unsafe { call(effect.cast()) })
}

/// AEGP_GetLayerNumEffects: the effects of a layer of the comp BAE sent.
unsafe extern "C" fn layer_num_effects(
    layer: ae::AEGP_LayerH,
    count: *mut ae::A_long,
) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command; layer handles are
    // `When`s; `count` is the plug-in's out value.
    let (Some(call), Some(when), Some(out)) = (
        unsafe { running() },
        unsafe { layer.cast::<When>().as_ref() },
        unsafe { count.as_mut() },
    ) else {
        return bad();
    };
    let effects = call
        .frame
        .as_ref()
        .and_then(|f| f.layer_effects(when.layer.id))
        .map(<[String]>::len);
    match effects {
        Some(n) => {
            *out = n as ae::A_long;
            ok()
        }
        None => unsupported(call, "the effects of a layer of a comp BAE did not send"),
    }
}

/// AEGP_GetLayerEffectByIndex: a handle naming the layer and the place in
/// its stack (layer renders up- or downstream of it).
unsafe extern "C" fn layer_effect_by_index(
    _: ae::AEGP_PluginID,
    layer: ae::AEGP_LayerH,
    index: ae::AEGP_EffectIndex,
    effect: *mut ae::AEGP_EffectRefH,
) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command; layer handles are
    // `When`s; `effect` is the plug-in's out value.
    let (Some(call), Some(when), Some(out)) = (
        unsafe { running() },
        unsafe { layer.cast::<When>().as_ref() },
        unsafe { effect.as_mut() },
    ) else {
        return bad();
    };
    let id = when.layer.id;
    let Some(frame) = call.frame.as_mut() else {
        return bad();
    };
    let count = frame.layer_effects(id).map(<[String]>::len);
    match count {
        Some(n) if (0..n as ae::AEGP_EffectIndex).contains(&index) => {
            let mut handle = Box::new(OtherEffect {
                layer: id,
                index: index as u32,
            });
            *out = (&raw mut *handle).cast();
            frame.other_effects.push(handle);
            ok()
        }
        Some(_) => bad(),
        None => unsupported(call, "the effects of a layer of a comp BAE did not send"),
    }
}

/// AEGP_GetNewEffectForEffect: the effect itself, its handle the command's
/// call.
unsafe extern "C" fn new_effect_for_effect(
    _: ae::AEGP_PluginID,
    effect_ref: ae::PF_ProgPtr,
    effect: *mut ae::AEGP_EffectRefH,
) -> ae::A_Err {
    // SAFETY: `effect` is the plug-in's out handle.
    match (effect_ref.is_null(), unsafe { effect.as_mut() }) {
        (false, Some(out)) => {
            *out = effect_ref.cast();
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_DisposeEffect: effect handles are the commands' own calls.
unsafe extern "C" fn dispose_effect(_: ae::AEGP_EffectRefH) -> ae::A_Err {
    ok()
}

/// AEGP_GetEffectParamUnionByIndex: a parameter of the frame being
/// rendered (0 is the input layer).
unsafe extern "C" fn effect_param(
    _: ae::AEGP_PluginID,
    effect: ae::AEGP_EffectRefH,
    index: ae::PF_ParamIndex,
    ty: *mut ae::PF_ParamType,
    value: *mut ae::PF_ParamDefUnion,
) -> ae::A_Err {
    // SAFETY: a handle the runner gave out, in a command; `ty` and `value`
    // are the plug-in's out values.
    let frame = unsafe { own_effect(effect) }.and_then(|c| c.frame.as_ref());
    let Some(def) = frame.and_then(|f| f.defs.get(index as usize)) else {
        return bad();
    };
    // SAFETY: as above.
    unsafe {
        if let Some(t) = ty.as_mut() {
            *t = def.param_type;
        }
        if let Some(v) = value.as_mut() {
            *v = def.u;
        }
    }
    ok()
}

/// The Effect suite: its slots are the same in AEGP_EffectSuite1 to 5.
static EFFECT_SUITE: std::sync::LazyLock<[Stub; STUB_SLOTS]> = std::sync::LazyLock::new(|| {
    type Param = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_EffectRefH,
        ae::PF_ParamIndex,
        *mut ae::PF_ParamType,
        *mut ae::PF_ParamDefUnion,
    ) -> ae::A_Err;
    type Dispose = unsafe extern "C" fn(ae::AEGP_EffectRefH) -> ae::A_Err;
    type Count = unsafe extern "C" fn(ae::AEGP_LayerH, *mut ae::A_long) -> ae::A_Err;
    type ByIndex = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_LayerH,
        ae::AEGP_EffectIndex,
        *mut ae::AEGP_EffectRefH,
    ) -> ae::A_Err;
    table(
        stubs_of(ae::kAEGPEffectSuite),
        &[
            (0, slot!(layer_num_effects, Count)),
            (1, slot!(layer_effect_by_index, ByIndex)),
            (3, slot!(effect_param, Param)),
            (8, slot!(dispose_effect, Dispose)),
        ],
    )
});

// ---------------------------------------------------------------- streams

/// A stream: the index of a parameter of the effect (0 is the input
/// layer). Its values are the frame's being rendered when it is read.
type Stream = usize;

fn new_stream(index: Stream) -> ae::AEGP_StreamRefH {
    Box::into_raw(Box::new(index)).cast()
}

/// The parameter definition a stream reads, with the frame's value, and
/// the id of the layer a layer parameter is set to.
///
/// # Safety
/// `stream` is from `new_stream` and not disposed; called while the
/// plug-in runs a command.
unsafe fn stream_def<'a>(
    stream: ae::AEGP_StreamRefH,
) -> Option<(&'a ae::PF_ParamDef, &'a When, Option<u32>)> {
    // SAFETY: as the caller accepts.
    let index = *unsafe { stream.cast::<Stream>().as_ref() }?;
    // SAFETY: as the caller accepts.
    let frame = unsafe { running() }?.frame.as_ref()?;
    Some((frame.defs.get(index)?, &frame.when, frame.layer_id(index)))
}

/// AEGP_GetEffectNumParamStreams: the effect's parameters, the input layer
/// included.
unsafe extern "C" fn effect_streams(
    effect: ae::AEGP_EffectRefH,
    count: *mut ae::A_long,
) -> ae::A_Err {
    // SAFETY: a handle the runner gave out, in a command.
    let frame = unsafe { own_effect(effect) }.and_then(|c| c.frame.as_ref());
    // SAFETY: the plug-in's out value.
    let out = unsafe { count.as_mut() };
    match (frame, out) {
        (Some(frame), Some(out)) => {
            *out = frame.defs.len() as ae::A_long;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetNewEffectStreamByIndex.
unsafe extern "C" fn effect_stream(
    _: ae::AEGP_PluginID,
    effect: ae::AEGP_EffectRefH,
    index: ae::PF_ParamIndex,
    stream: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: as in `effect_streams`.
    let (frame, out) = unsafe {
        (
            own_effect(effect).and_then(|c| c.frame.as_ref()),
            stream.as_mut(),
        )
    };
    match (frame, out) {
        (Some(frame), Some(out)) if (0..frame.defs.len() as ae::PF_ParamIndex).contains(&index) => {
            *out = new_stream(index as Stream);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_DisposeStream.
unsafe extern "C" fn dispose_stream(stream: ae::AEGP_StreamRefH) -> ae::A_Err {
    if stream.is_null() {
        return bad();
    }
    // SAFETY: streams are boxes from `new_stream`, disposed once.
    drop(unsafe { Box::from_raw(stream.cast::<Stream>()) });
    ok()
}

/// AEGP_DuplicateStreamRef.
unsafe extern "C" fn duplicate_stream(
    _: ae::AEGP_PluginID,
    stream: ae::AEGP_StreamRefH,
    copy: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: `stream` is from `new_stream`; `copy` the plug-in's out handle.
    match unsafe { (stream.cast::<Stream>().as_ref(), copy.as_mut()) } {
        (Some(&index), Some(out)) => {
            *out = new_stream(index);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetUniqueStreamID: the parameter's index.
unsafe extern "C" fn stream_id(stream: ae::AEGP_StreamRefH, id: *mut i32) -> ae::A_Err {
    // SAFETY: as in `duplicate_stream`.
    match unsafe { (stream.cast::<Stream>().as_ref(), id.as_mut()) } {
        (Some(&index), Some(out)) => {
            *out = index as i32;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetStreamType.
unsafe extern "C" fn stream_type(
    stream: ae::AEGP_StreamRefH,
    ty: *mut ae::AEGP_StreamType,
) -> ae::A_Err {
    // SAFETY: as `stream_def` needs; `ty` is the plug-in's out value.
    match unsafe { (stream_def(stream), ty.as_mut()) } {
        (Some((def, _, _)), Some(out)) => {
            let t = def.param_type;
            let one_d = [
                ae::PF_Param_SLIDER,
                ae::PF_Param_FIX_SLIDER,
                ae::PF_Param_FLOAT_SLIDER,
                ae::PF_Param_ANGLE,
                ae::PF_Param_CHECKBOX,
                ae::PF_Param_POPUP,
            ];
            *out = if one_d.contains(&t) {
                ae::AEGP_StreamType_OneD
            } else if t == ae::PF_Param_COLOR {
                ae::AEGP_StreamType_COLOR
            } else if t == ae::PF_Param_POINT {
                ae::AEGP_StreamType_TwoD_SPATIAL
            } else if t == ae::PF_Param_POINT_3D {
                ae::AEGP_StreamType_ThreeD_SPATIAL
            } else if t == ae::PF_Param_ARBITRARY_DATA {
                ae::AEGP_StreamType_ARB
            } else if t == ae::PF_Param_LAYER {
                ae::AEGP_StreamType_LAYER_ID
            } else if t == ae::PF_Param_PATH {
                ae::AEGP_StreamType_MASK_ID
            } else {
                ae::AEGP_StreamType_NO_DATA
            } as ae::AEGP_StreamType;
            ok()
        }
        _ => bad(),
    }
}

/// A parameter's value as a stream's, points in full-resolution layer
/// pixels, a layer parameter's the id of `layer` (or of the effect's own
/// when it defaults to it, else 0); `None` for kinds whose values are not
/// given yet.
fn stream_value(
    def: &ae::PF_ParamDef,
    when: &When,
    layer: Option<u32>,
) -> Option<ae::AEGP_StreamVal2> {
    let t = def.param_type;
    let fixed = |v: ae::PF_Fixed| f64::from(v) / 65536.0;
    let one = |v: f64| ae::AEGP_StreamVal2 { one_d: v };
    let u = &def.u;
    // SAFETY: each arm reads the union member of the definition's type.
    unsafe {
        Some(match t {
            x if x == ae::PF_Param_SLIDER => one(f64::from(u.sd.value)),
            x if x == ae::PF_Param_FIX_SLIDER => one(fixed(u.fd.value)),
            x if x == ae::PF_Param_FLOAT_SLIDER => one(u.fs_d.value),
            x if x == ae::PF_Param_ANGLE => one(fixed(u.ad.value)),
            x if x == ae::PF_Param_CHECKBOX => one(f64::from(u.bd.value)),
            x if x == ae::PF_Param_POPUP => one(f64::from(u.pd.value)),
            x if x == ae::PF_Param_COLOR => {
                let c = u.cd.value;
                let f = |v: u8| f64::from(v) / 255.0;
                ae::AEGP_StreamVal2 {
                    color: ae::AEGP_ColorVal {
                        alphaF: f(c.alpha),
                        redF: f(c.red),
                        greenF: f(c.green),
                        blueF: f(c.blue),
                    },
                }
            }
            x if x == ae::PF_Param_POINT => ae::AEGP_StreamVal2 {
                two_d: ae::AEGP_TwoDVal {
                    x: fixed(u.td.x_value) / when.scale,
                    y: fixed(u.td.y_value) / when.scale,
                },
            },
            x if x == ae::PF_Param_LAYER => ae::AEGP_StreamVal2 {
                layer_id: match layer {
                    Some(id) => id as ae::AEGP_LayerIDVal,
                    None if u.ld.dephault == ae::PF_LayerDefault_MYSELF as ae::A_long => {
                        when.layer.id as ae::AEGP_LayerIDVal
                    }
                    None => 0,
                },
            },
            x if x == ae::PF_Param_POINT_3D => ae::AEGP_StreamVal2 {
                three_d: ae::AEGP_ThreeDVal {
                    x: u.point3d_d.x_value / when.scale,
                    y: u.point3d_d.y_value / when.scale,
                    z: u.point3d_d.z_value,
                },
            },
            _ => return None,
        })
    }
}

/// AEGP_GetNewStreamValue: at the frame's time (BAE sends no other).
unsafe extern "C" fn new_stream_value(
    _: ae::AEGP_PluginID,
    stream: ae::AEGP_StreamRefH,
    mode: ae::AEGP_LTimeMode,
    time: *const ae::A_Time,
    _pre_expression: ae::A_Boolean,
    value: *mut ae::AEGP_StreamValue2,
) -> ae::A_Err {
    // SAFETY: as `stream_def` needs; `time` and `value` are the plug-in's.
    let (Some((def, when, layer)), Some(t), Some(out)) = (
        unsafe { stream_def(stream) },
        unsafe { time.as_ref() },
        unsafe { value.as_mut() },
    ) else {
        return bad();
    };
    if !is_now(when, mode, t) {
        eprintln!("bae-aex-runner: a parameter's value at another time is not provided");
        return bad();
    }
    let Some(val) = stream_value(def, when, layer) else {
        eprintln!(
            "bae-aex-runner: the value of a parameter of type {} is not provided",
            def.param_type
        );
        return bad();
    };
    *out = ae::AEGP_StreamValue2 {
        streamH: stream,
        val,
    };
    ok()
}

/// AEGP_DisposeStreamValue: values own nothing.
unsafe extern "C" fn dispose_stream_value(_: *mut ae::AEGP_StreamValue2) -> ae::A_Err {
    ok()
}

/// The Stream suite: its slots are the same in AEGP_StreamSuite1 to 6
/// (versions 4 to 11).
static STREAM_SUITE: std::sync::LazyLock<[Stub; STUB_SLOTS]> = std::sync::LazyLock::new(|| {
    type Count = unsafe extern "C" fn(ae::AEGP_EffectRefH, *mut ae::A_long) -> ae::A_Err;
    type ByIndex = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_EffectRefH,
        ae::PF_ParamIndex,
        *mut ae::AEGP_StreamRefH,
    ) -> ae::A_Err;
    type Dispose = unsafe extern "C" fn(ae::AEGP_StreamRefH) -> ae::A_Err;
    type Type = unsafe extern "C" fn(ae::AEGP_StreamRefH, *mut ae::AEGP_StreamType) -> ae::A_Err;
    type Value = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_StreamRefH,
        ae::AEGP_LTimeMode,
        *const ae::A_Time,
        ae::A_Boolean,
        *mut ae::AEGP_StreamValue2,
    ) -> ae::A_Err;
    type DisposeValue = unsafe extern "C" fn(*mut ae::AEGP_StreamValue2) -> ae::A_Err;
    type Duplicate = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_StreamRefH,
        *mut ae::AEGP_StreamRefH,
    ) -> ae::A_Err;
    type Id = unsafe extern "C" fn(ae::AEGP_StreamRefH, *mut i32) -> ae::A_Err;
    table(
        stubs_of(ae::kAEGPStreamSuite),
        &[
            (4, slot!(effect_streams, Count)),
            (5, slot!(effect_stream, ByIndex)),
            (7, slot!(dispose_stream, Dispose)),
            (12, slot!(stream_type, Type)),
            (13, slot!(new_stream_value, Value)),
            (14, slot!(dispose_stream_value, DisposeValue)),
            (21, slot!(duplicate_stream, Duplicate)),
            (22, slot!(stream_id, Id)),
        ],
    )
});

// ---------------------------------------------------------------- compute cache

/// A compute cache class a plug-in registered: its callbacks and the values
/// computed so far (oldest first).
struct CacheClass {
    name: Vec<u8>,
    callbacks: ae::AEGP_ComputeCacheCallbacks,
    values: Vec<CachedValue>,
}

/// A computed value: its key, the plug-in's value, its size and how many
/// receipts hold it.
struct CachedValue {
    key: [ae::A_long; 4],
    value: usize,
    bytes: usize,
    held: usize,
}

/// A checked out value.
struct Receipt {
    class: Vec<u8>,
    key: [ae::A_long; 4],
    value: usize,
}

/// Bytes of values a runner keeps; beyond it the oldest values nobody
/// holds are deleted.
const CACHE_BYTES: usize = 512 << 20;

static COMPUTE_CACHE: Mutex<Vec<CacheClass>> = Mutex::new(Vec::new());

/// A class id's bytes.
///
/// # Safety
/// `class` is null or a NUL-terminated string.
unsafe fn class_name(class: ae::AEGP_CCComputeClassIdP) -> Option<Vec<u8>> {
    if class.is_null() {
        return None;
    }
    // SAFETY: as the caller accepts.
    Some(
        unsafe { std::ffi::CStr::from_ptr(class) }
            .to_bytes()
            .to_vec(),
    )
}

/// AEGP_ClassRegister.
unsafe extern "C" fn cache_register(
    class: ae::AEGP_CCComputeClassIdP,
    callbacks: *const ae::AEGP_ComputeCacheCallbacks,
) -> ae::A_Err {
    // SAFETY: the plug-in passes its class id and callbacks.
    let (Some(name), Some(callbacks)) =
        (unsafe { class_name(class) }, unsafe { callbacks.as_ref() })
    else {
        return bad();
    };
    let mut classes = COMPUTE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if classes.iter().any(|c| c.name == name) {
        return bad();
    }
    classes.push(CacheClass {
        name,
        callbacks: *callbacks,
        values: Vec::new(),
    });
    ok()
}

/// Deletes a computed value with its class's callback.
fn delete_value(callbacks: &ae::AEGP_ComputeCacheCallbacks, value: usize) {
    if let Some(delete) = callbacks.delete_compute_value {
        // SAFETY: the value is one `compute` made and nothing holds it.
        unsafe { delete(value as ae::AEGP_CCComputeValueRefconP) };
    }
}

/// AEGP_ClassUnregister: its values are deleted.
unsafe extern "C" fn cache_unregister(class: ae::AEGP_CCComputeClassIdP) -> ae::A_Err {
    // SAFETY: as in `cache_register`.
    let Some(name) = (unsafe { class_name(class) }) else {
        return bad();
    };
    let mut classes = COMPUTE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(i) = classes.iter().position(|c| c.name == name) else {
        return bad();
    };
    let class = classes.remove(i);
    drop(classes);
    for v in class.values {
        delete_value(&class.callbacks, v.value);
    }
    ok()
}

/// The key the class's `generate_key` makes of `options`.
fn cache_key(
    callbacks: &ae::AEGP_ComputeCacheCallbacks,
    options: ae::AEGP_CCComputeOptionsRefconP,
) -> Result<[ae::A_long; 4], ae::A_Err> {
    let generate = callbacks.generate_key.ok_or_else(bad)?;
    let mut key = ae::AEGP_GUID { bytes: [0; 4] };
    // SAFETY: the plug-in's callback with its options and our key.
    match unsafe { generate(options, &mut key) } {
        0 => Ok(key.bytes),
        e => Err(e),
    }
}

/// A receipt for value `index` of `class`, held once more.
fn checkout(class: &mut CacheClass, index: usize) -> ae::AEGP_CCCheckoutReceiptP {
    let v = &mut class.values[index];
    v.held += 1;
    Box::into_raw(Box::new(Receipt {
        class: class.name.clone(),
        key: v.key,
        value: v.value,
    }))
    .cast()
}

/// AEGP_ComputeIfNeededAndCheckout: the value for `options`, computed
/// (outside the lock, so computations may use the cache) when it is not
/// cached yet.
unsafe extern "C" fn cache_compute_and_checkout(
    class: ae::AEGP_CCComputeClassIdP,
    options: ae::AEGP_CCComputeOptionsRefconP,
    _wait_for_other_thread: bool,
    receipt: *mut ae::AEGP_CCCheckoutReceiptP,
) -> ae::A_Err {
    // SAFETY: as in `cache_register`; `receipt` is the plug-in's out value.
    let (Some(name), Some(out)) = (unsafe { class_name(class) }, unsafe { receipt.as_mut() })
    else {
        return bad();
    };
    let callbacks = {
        let classes = COMPUTE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        match classes.iter().find(|c| c.name == name) {
            Some(c) => c.callbacks,
            None => return bad(),
        }
    };
    let key = match cache_key(&callbacks, options) {
        Ok(k) => k,
        Err(e) => return e,
    };
    {
        let mut classes = COMPUTE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(c) = classes.iter_mut().find(|c| c.name == name) else {
            return bad();
        };
        if let Some(i) = c.values.iter().position(|v| v.key == key) {
            *out = checkout(c, i);
            return ok();
        }
    }
    let Some(compute) = callbacks.compute else {
        return bad();
    };
    let mut value: ae::AEGP_CCComputeValueRefconP = std::ptr::null_mut();
    // SAFETY: the plug-in's callback with its options and our out value.
    let err = unsafe { compute(options, &mut value) };
    if err != 0 {
        return err;
    }
    // SAFETY: the value `compute` just made.
    let bytes = callbacks
        .approx_size_value
        .map_or(0, |size| unsafe { size(value) });
    let mut classes = COMPUTE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = classes.iter_mut().find(|c| c.name == name) else {
        delete_value(&callbacks, value as usize);
        return bad();
    };
    let i = match c.values.iter().position(|v| v.key == key) {
        // Another thread computed it meanwhile.
        Some(i) => {
            delete_value(&callbacks, value as usize);
            i
        }
        None => {
            c.values.push(CachedValue {
                key,
                value: value as usize,
                bytes,
                held: 0,
            });
            c.values.len() - 1
        }
    };
    *out = checkout(c, i);
    trim(&mut classes);
    ok()
}

/// Deletes the oldest values nobody holds until the cache fits.
fn trim(classes: &mut [CacheClass]) {
    let mut total: usize = classes
        .iter()
        .flat_map(|c| &c.values)
        .map(|v| v.bytes)
        .sum();
    for c in classes.iter_mut() {
        while total > CACHE_BYTES {
            let Some(i) = c.values.iter().position(|v| v.held == 0) else {
                break;
            };
            let v = c.values.remove(i);
            total -= v.bytes;
            delete_value(&c.callbacks, v.value);
        }
    }
}

/// AEGP_CheckoutCached: the value for `options` if it is cached.
unsafe extern "C" fn cache_checkout_cached(
    class: ae::AEGP_CCComputeClassIdP,
    options: ae::AEGP_CCComputeOptionsRefconP,
    receipt: *mut ae::AEGP_CCCheckoutReceiptP,
) -> ae::A_Err {
    // SAFETY: as in `cache_compute_and_checkout`.
    let (Some(name), Some(out)) = (unsafe { class_name(class) }, unsafe { receipt.as_mut() })
    else {
        return bad();
    };
    let callbacks = {
        let classes = COMPUTE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        match classes.iter().find(|c| c.name == name) {
            Some(c) => c.callbacks,
            None => return bad(),
        }
    };
    let key = match cache_key(&callbacks, options) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let mut classes = COMPUTE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = classes.iter_mut().find(|c| c.name == name) else {
        return bad();
    };
    match c.values.iter().position(|v| v.key == key) {
        Some(i) => {
            *out = checkout(c, i);
            ok()
        }
        None => {
            *out = std::ptr::null_mut();
            ae::A_Err_NOT_IN_CACHE_OR_COMPUTE_PENDING as ae::A_Err
        }
    }
}

/// AEGP_GetReceiptComputeValue.
unsafe extern "C" fn cache_receipt_value(
    receipt: ae::AEGP_CCCheckoutReceiptP,
    value: *mut ae::AEGP_CCComputeValueRefconP,
) -> ae::A_Err {
    // SAFETY: receipts are `Receipt`s from `checkout`; `value` the
    // plug-in's out value.
    match unsafe { (receipt.cast::<Receipt>().as_ref(), value.as_mut()) } {
        (Some(r), Some(out)) => {
            *out = r.value as ae::AEGP_CCComputeValueRefconP;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_CheckinComputeReceipt.
unsafe extern "C" fn cache_checkin(receipt: ae::AEGP_CCCheckoutReceiptP) -> ae::A_Err {
    if receipt.is_null() {
        return bad();
    }
    // SAFETY: receipts are boxes from `checkout`, checked in once.
    let r = unsafe { Box::from_raw(receipt.cast::<Receipt>()) };
    let mut classes = COMPUTE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = classes
        .iter_mut()
        .find(|c| c.name == r.class)
        .and_then(|c| c.values.iter_mut().find(|v| v.key == r.key))
    {
        v.held = v.held.saturating_sub(1);
    }
    ok()
}

static COMPUTE_CACHE_SUITE: ae::AEGP_ComputeCacheSuite1 = ae::AEGP_ComputeCacheSuite1 {
    AEGP_ClassRegister: Some(cache_register),
    AEGP_ClassUnregister: Some(cache_unregister),
    AEGP_ComputeIfNeededAndCheckout: Some(cache_compute_and_checkout),
    AEGP_CheckoutCached: Some(cache_checkout_cached),
    AEGP_GetReceiptComputeValue: Some(cache_receipt_value),
    AEGP_CheckinComputeReceipt: Some(cache_checkin),
};

// ---------------------------------------------------------------- persistent data

/// What plug-ins keep in AE's preferences (AEGP Persistent Data), by
/// section and key, for the runner's life.
static PREFERENCES: std::sync::Mutex<Preferences> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Values by (section, key).
type Preferences = std::collections::BTreeMap<(Vec<u8>, Vec<u8>), Vec<u8>>;

/// The one blob plug-ins get (its value is never read).
static BLOB: u8 = 0;

fn key(
    section: *const std::ffi::c_char,
    key: *const std::ffi::c_char,
) -> Option<(Vec<u8>, Vec<u8>)> {
    if section.is_null() || key.is_null() {
        return None;
    }
    // SAFETY: plug-ins pass NUL-terminated keys.
    unsafe {
        Some((
            std::ffi::CStr::from_ptr(section).to_bytes().to_vec(),
            std::ffi::CStr::from_ptr(key).to_bytes().to_vec(),
        ))
    }
}

/// The value at `section`/`key`, `default` stored there first when there
/// is none (as AE does); `None` without either.
fn value_or(
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    default: Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let k = key(section, value_key)?;
    let mut prefs = PREFERENCES.lock().unwrap_or_else(|e| e.into_inner());
    match (prefs.get(&k), default) {
        (Some(v), _) => Some(v.clone()),
        (None, Some(d)) => {
            prefs.insert(k, d.clone());
            Some(d)
        }
        (None, None) => None,
    }
}

fn set(
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    value: Vec<u8>,
) -> ae::A_Err {
    match key(section, value_key) {
        Some(k) => {
            PREFERENCES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(k, value);
            ok()
        }
        None => bad(),
    }
}

unsafe extern "C" fn application_blob3(blob: *mut ae::AEGP_PersistentBlobH) -> ae::A_Err {
    // SAFETY: `blob` is the plug-in's out handle.
    match unsafe { blob.as_mut() } {
        Some(out) => {
            *out = std::ptr::from_ref(&BLOB).cast_mut().cast();
            ok()
        }
        None => bad(),
    }
}

unsafe extern "C" fn application_blob4(
    _: ae::AEGP_PersistentType,
    blob: *mut ae::AEGP_PersistentBlobH,
) -> ae::A_Err {
    // SAFETY: as in `application_blob3`.
    unsafe { application_blob3(blob) }
}

unsafe extern "C" fn key_exists(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    exists: *mut ae::A_Boolean,
) -> ae::A_Err {
    let found = key(section, value_key).map(|k| {
        PREFERENCES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&k)
    });
    // SAFETY: `exists` is the plug-in's out value.
    match (found, unsafe { exists.as_mut() }) {
        (Some(f), Some(out)) => {
            *out = f as ae::A_Boolean;
            ok()
        }
        _ => bad(),
    }
}

unsafe extern "C" fn get_data(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    size: ae::A_u_long,
    default: *const c_void,
    buf: *mut c_void,
) -> ae::A_Err {
    let n = size as usize;
    let default = (!default.is_null()).then(|| {
        // SAFETY: a default holds `size` bytes.
        unsafe { std::slice::from_raw_parts(default.cast::<u8>(), n) }.to_vec()
    });
    match (value_or(section, value_key, default), buf.is_null()) {
        (Some(v), false) if v.len() == n => {
            // SAFETY: `buf` holds `size` bytes.
            unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), buf.cast::<u8>(), n) };
            ok()
        }
        _ => bad(),
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn get_string(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    default: *const std::ffi::c_char,
    buf_size: ae::A_u_long,
    buf: *mut std::ffi::c_char,
    actual: *mut ae::A_u_long,
) -> ae::A_Err {
    let default = (!default.is_null()).then(|| {
        // SAFETY: a default is a C string.
        unsafe { std::ffi::CStr::from_ptr(default) }
            .to_bytes()
            .to_vec()
    });
    let Some(v) = value_or(section, value_key, default) else {
        return bad();
    };
    // SAFETY: `actual` is null or the plug-in's out size; `buf` null or
    // `buf_size` bytes.
    unsafe {
        if let Some(a) = actual.as_mut() {
            *a = (v.len() + 1) as ae::A_u_long;
        }
        if !buf.is_null() && buf_size > 0 {
            let n = v.len().min(buf_size as usize - 1);
            std::ptr::copy_nonoverlapping(v.as_ptr(), buf.cast::<u8>(), n);
            *buf.add(n) = 0;
        }
    }
    ok()
}

/// A fixed-size value at `section`/`key`, `default` when there is none.
///
/// # Safety
/// `out` is null or the plug-in's out value.
unsafe fn get_value<T: Copy>(
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    default: T,
    out: *mut T,
) -> ae::A_Err {
    // SAFETY: `T` is plain data; its bytes are what is stored.
    let bytes = unsafe {
        std::slice::from_raw_parts(std::ptr::from_ref(&default).cast::<u8>(), size_of::<T>())
    }
    .to_vec();
    // SAFETY: the caller guarantees `out`.
    match (value_or(section, value_key, Some(bytes)), unsafe {
        out.as_mut()
    }) {
        (Some(v), Some(out)) if v.len() == size_of::<T>() => {
            // SAFETY: `v` holds a `T`'s bytes.
            *out = unsafe { v.as_ptr().cast::<T>().read_unaligned() };
            ok()
        }
        _ => bad(),
    }
}

/// A plain value's bytes.
fn bytes_of<T: Copy>(v: &T) -> Vec<u8> {
    // SAFETY: `T` is plain data.
    unsafe { std::slice::from_raw_parts(std::ptr::from_ref(v).cast::<u8>(), size_of::<T>()) }
        .to_vec()
}

unsafe extern "C" fn get_long(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    default: ae::A_long,
    out: *mut ae::A_long,
) -> ae::A_Err {
    // SAFETY: `out` is the plug-in's out value.
    unsafe { get_value(section, value_key, default, out) }
}

unsafe extern "C" fn get_fp_long(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    default: ae::A_FpLong,
    out: *mut ae::A_FpLong,
) -> ae::A_Err {
    // SAFETY: as in `get_long`.
    unsafe { get_value(section, value_key, default, out) }
}

unsafe extern "C" fn get_time(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    default: *const ae::A_Time,
    out: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: `default` is a time; `out` the plug-in's out value.
    match unsafe { default.as_ref() } {
        // SAFETY: `out` is the plug-in's out value.
        Some(d) => unsafe { get_value(section, value_key, *d, out) },
        None => bad(),
    }
}

unsafe extern "C" fn get_argb(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    default: *const ae::PF_PixelFloat,
    out: *mut ae::PF_PixelFloat,
) -> ae::A_Err {
    // SAFETY: as in `get_time`.
    match unsafe { default.as_ref() } {
        // SAFETY: `out` is the plug-in's out value.
        Some(d) => unsafe { get_value(section, value_key, *d, out) },
        None => bad(),
    }
}

unsafe extern "C" fn set_data(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    size: ae::A_u_long,
    data: *const c_void,
) -> ae::A_Err {
    if data.is_null() {
        return bad();
    }
    // SAFETY: `data` holds `size` bytes.
    let v = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size as usize) }.to_vec();
    set(section, value_key, v)
}

unsafe extern "C" fn set_string(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    s: *const std::ffi::c_char,
) -> ae::A_Err {
    if s.is_null() {
        return bad();
    }
    // SAFETY: plug-ins pass a C string.
    let v = unsafe { std::ffi::CStr::from_ptr(s) }.to_bytes().to_vec();
    set(section, value_key, v)
}

unsafe extern "C" fn set_long(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    v: ae::A_long,
) -> ae::A_Err {
    set(section, value_key, bytes_of(&v))
}

unsafe extern "C" fn set_fp_long(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    v: ae::A_FpLong,
) -> ae::A_Err {
    set(section, value_key, bytes_of(&v))
}

unsafe extern "C" fn set_time(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    v: *const ae::A_Time,
) -> ae::A_Err {
    // SAFETY: plug-ins pass a time.
    match unsafe { v.as_ref() } {
        Some(t) => set(section, value_key, bytes_of(t)),
        None => bad(),
    }
}

unsafe extern "C" fn set_argb(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    v: *const ae::PF_PixelFloat,
) -> ae::A_Err {
    // SAFETY: plug-ins pass a colour.
    match unsafe { v.as_ref() } {
        Some(c) => set(section, value_key, bytes_of(c)),
        None => bad(),
    }
}

unsafe extern "C" fn delete_entry(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
) -> ae::A_Err {
    match key(section, value_key) {
        Some(k) => {
            PREFERENCES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&k);
            ok()
        }
        None => bad(),
    }
}

type Blob = ae::AEGP_PersistentBlobH;
type Text = *const std::ffi::c_char;
type GetData =
    unsafe extern "C" fn(Blob, Text, Text, ae::A_u_long, *const c_void, *mut c_void) -> ae::A_Err;
type GetString = unsafe extern "C" fn(
    Blob,
    Text,
    Text,
    Text,
    ae::A_u_long,
    *mut std::ffi::c_char,
    *mut ae::A_u_long,
) -> ae::A_Err;
type GetLong = unsafe extern "C" fn(Blob, Text, Text, ae::A_long, *mut ae::A_long) -> ae::A_Err;
type GetFp = unsafe extern "C" fn(Blob, Text, Text, ae::A_FpLong, *mut ae::A_FpLong) -> ae::A_Err;
type GetTime =
    unsafe extern "C" fn(Blob, Text, Text, *const ae::A_Time, *mut ae::A_Time) -> ae::A_Err;
type GetArgb = unsafe extern "C" fn(
    Blob,
    Text,
    Text,
    *const ae::PF_PixelFloat,
    *mut ae::PF_PixelFloat,
) -> ae::A_Err;
type Exists = unsafe extern "C" fn(Blob, Text, Text, *mut ae::A_Boolean) -> ae::A_Err;
type SetData = unsafe extern "C" fn(Blob, Text, Text, ae::A_u_long, *const c_void) -> ae::A_Err;
type SetString = unsafe extern "C" fn(Blob, Text, Text, Text) -> ae::A_Err;
type SetLong = unsafe extern "C" fn(Blob, Text, Text, ae::A_long) -> ae::A_Err;
type SetFp = unsafe extern "C" fn(Blob, Text, Text, ae::A_FpLong) -> ae::A_Err;
type SetTime = unsafe extern "C" fn(Blob, Text, Text, *const ae::A_Time) -> ae::A_Err;
type SetArgb = unsafe extern "C" fn(Blob, Text, Text, *const ae::PF_PixelFloat) -> ae::A_Err;
type Delete = unsafe extern "C" fn(Blob, Text, Text) -> ae::A_Err;

/// Slots of AEGP_PersistentDataSuite4 (version 4).
static PERSISTENT_DATA_SUITE4: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| {
        type App = unsafe extern "C" fn(ae::AEGP_PersistentType, *mut Blob) -> ae::A_Err;
        table(
            stubs_of(ae::kAEGPPersistentDataSuite),
            &[
                (0, slot!(application_blob4, App)),
                (3, slot!(key_exists, Exists)),
                (7, slot!(get_data, GetData)),
                (8, slot!(get_string, GetString)),
                (9, slot!(get_long, GetLong)),
                (10, slot!(get_fp_long, GetFp)),
                (11, slot!(get_time, GetTime)),
                (12, slot!(get_argb, GetArgb)),
                (14, slot!(set_data, SetData)),
                (15, slot!(set_string, SetString)),
                (16, slot!(set_long, SetLong)),
                (17, slot!(set_fp_long, SetFp)),
                (18, slot!(set_time, SetTime)),
                (19, slot!(set_argb, SetArgb)),
                (20, slot!(delete_entry, Delete)),
            ],
        )
    });

/// Slots of AEGP_PersistentDataSuite3 (version 3: no times or colours).
static PERSISTENT_DATA_SUITE3: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| {
        type App = unsafe extern "C" fn(*mut Blob) -> ae::A_Err;
        table(
            stubs_of(ae::kAEGPPersistentDataSuite),
            &[
                (0, slot!(application_blob3, App)),
                (3, slot!(key_exists, Exists)),
                (7, slot!(get_data, GetData)),
                (8, slot!(get_string, GetString)),
                (9, slot!(get_long, GetLong)),
                (10, slot!(get_fp_long, GetFp)),
                (12, slot!(set_data, SetData)),
                (13, slot!(set_string, SetString)),
                (14, slot!(set_long, SetLong)),
                (15, slot!(set_fp_long, SetFp)),
                (16, slot!(delete_entry, Delete)),
            ],
        )
    });

// ---------------------------------------------------------------- utility

/// AEGP_ReportInfo: what the plug-in would show the user.
unsafe extern "C" fn report_info(_: ae::AEGP_PluginID, info: *const std::ffi::c_char) -> ae::A_Err {
    if !info.is_null() {
        // SAFETY: plug-ins pass a C string.
        let text = unsafe { std::ffi::CStr::from_ptr(info) }.to_string_lossy();
        eprintln!("bae-aex-runner: the plug-in reports: {text}");
    }
    ok()
}

/// AEGP_StartQuietErrors: the runner shows no error dialogs anyway.
unsafe extern "C" fn start_quiet_errors(_: *mut ae::AEGP_ErrReportState) -> ae::A_Err {
    ok()
}

unsafe extern "C" fn end_quiet_errors(
    _: ae::A_Boolean,
    _: *mut ae::AEGP_ErrReportState,
) -> ae::A_Err {
    ok()
}

/// AEGP_StartUndoGroup / EndUndoGroup: the runner changes no project.
unsafe extern "C" fn start_undo_group(_: *const std::ffi::c_char) -> ae::A_Err {
    ok()
}

unsafe extern "C" fn end_undo_group() -> ae::A_Err {
    ok()
}

/// AEGP_RegisterWithAEGP: one plug-in per runner, id 1.
unsafe extern "C" fn register_with_aegp(
    refcon: ae::AEGP_GlobalRefcon,
    _: *const std::ffi::c_char,
    id: *mut ae::AEGP_PluginID,
) -> ae::A_Err {
    // SAFETY: `id` is the plug-in's out value.
    match unsafe { id.as_mut() } {
        Some(out) => {
            *out = 1;
            *script::GLOBAL_REFCON
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = refcon as usize;
            ok()
        }
        None => bad(),
    }
}

type ExecuteScript = unsafe extern "C" fn(
    ae::AEGP_PluginID,
    *const std::ffi::c_char,
    ae::A_Boolean,
    *mut ae::AEGP_MemHandle,
    *mut ae::AEGP_MemHandle,
) -> ae::A_Err;

type Report = unsafe extern "C" fn(ae::AEGP_PluginID, *const std::ffi::c_char) -> ae::A_Err;
type StartQuiet = unsafe extern "C" fn(*mut ae::AEGP_ErrReportState) -> ae::A_Err;
type EndQuiet = unsafe extern "C" fn(ae::A_Boolean, *mut ae::AEGP_ErrReportState) -> ae::A_Err;
type StartUndo = unsafe extern "C" fn(*const std::ffi::c_char) -> ae::A_Err;
type Register = unsafe extern "C" fn(
    ae::AEGP_GlobalRefcon,
    *const std::ffi::c_char,
    *mut ae::AEGP_PluginID,
) -> ae::A_Err;

/// Slots of AEGP_UtilitySuite6 (version 13).
static UTILITY_SUITE6: std::sync::LazyLock<[Stub; STUB_SLOTS]> = std::sync::LazyLock::new(|| {
    table(
        stubs_of(ae::kAEGPUtilitySuite),
        &[
            (0, slot!(report_info, Report)),
            (4, slot!(start_quiet_errors, StartQuiet)),
            (5, slot!(end_quiet_errors, EndQuiet)),
            (7, slot!(start_undo_group, StartUndo)),
            (
                8,
                slot!(end_undo_group, unsafe extern "C" fn() -> ae::A_Err),
            ),
            (9, slot!(register_with_aegp, Register)),
            (28, slot!(script::execute_script, ExecuteScript)),
        ],
    )
});

/// Slots of AEGP_UtilitySuite5 (version 11).
static UTILITY_SUITE5: std::sync::LazyLock<[Stub; STUB_SLOTS]> = std::sync::LazyLock::new(|| {
    table(
        stubs_of(ae::kAEGPUtilitySuite),
        &[
            (0, slot!(report_info, Report)),
            (3, slot!(start_quiet_errors, StartQuiet)),
            (4, slot!(end_quiet_errors, EndQuiet)),
            (6, slot!(start_undo_group, StartUndo)),
            (
                7,
                slot!(end_undo_group, unsafe extern "C" fn() -> ae::A_Err),
            ),
            (8, slot!(register_with_aegp, Register)),
            (27, slot!(script::execute_script, ExecuteScript)),
        ],
    )
});

/// Slots of AEGP_UtilitySuite3 (version 7).
static UTILITY_SUITE3: std::sync::LazyLock<[Stub; STUB_SLOTS]> = std::sync::LazyLock::new(|| {
    table(
        stubs_of(ae::kAEGPUtilitySuite),
        &[
            (0, slot!(report_info, Report)),
            (3, slot!(start_quiet_errors, StartQuiet)),
            (4, slot!(end_quiet_errors, EndQuiet)),
            (5, slot!(start_undo_group, StartUndo)),
            (
                6,
                slot!(end_undo_group, unsafe extern "C" fn() -> ae::A_Err),
            ),
            (7, slot!(register_with_aegp, Register)),
        ],
    )
});

// ---------------------------------------------------------------- register

/// Slots of AEGP_RegisterSuite5 (version 6).
static REGISTER_SUITE5: std::sync::LazyLock<[Stub; STUB_SLOTS]> = std::sync::LazyLock::new(|| {
    type Idle = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_IdleHook,
        ae::AEGP_IdleRefcon,
    ) -> ae::A_Err;
    table(
        stubs_of(ae::kAEGPRegisterSuite),
        &[(8, slot!(script::register_idle_hook, Idle))],
    )
});

// ---------------------------------------------------------------- application

/// The panel grey of AE's dark interface, for plug-ins that draw their own
/// controls.
const PANEL: ae::PF_App_Color = ae::PF_App_Color {
    red: 0x2323,
    green: 0x2323,
    blue: 0x2323,
};

unsafe extern "C" fn app_bg_color(color: *mut ae::PF_App_Color) -> ae::PF_Err {
    // SAFETY: `color` is the plug-in's out value.
    match unsafe { color.as_mut() } {
        Some(out) => {
            *out = PANEL;
            ok()
        }
        None => bad(),
    }
}

unsafe extern "C" fn app_color(
    _: ae::PF_App_ColorType,
    color: *mut ae::PF_App_Color,
) -> ae::PF_Err {
    // SAFETY: as in `app_bg_color`.
    unsafe { app_bg_color(color) }
}

/// PF_GetPersonalInfo: no user name, organisation or serial number.
unsafe extern "C" fn personal_info(info: *mut ae::PF_AppPersonalTextInfo) -> ae::PF_Err {
    // SAFETY: `info` is the plug-in's out value.
    match unsafe { info.as_mut() } {
        Some(out) => {
            // SAFETY: all-zero is empty text.
            *out = unsafe { std::mem::zeroed() };
            ok()
        }
        None => bad(),
    }
}

/// PF_IsRenderEngine: BAE is the application, not a render engine.
unsafe extern "C" fn is_render_engine(engine: *mut ae::PF_Boolean) -> ae::PF_Err {
    // SAFETY: `engine` is the plug-in's out value.
    match unsafe { engine.as_mut() } {
        Some(out) => {
            *out = 0;
            ok()
        }
        None => bad(),
    }
}

/// Slots of PFAppSuite4 (the PF AE App Suite's version 6).
static APP_SUITE4: std::sync::LazyLock<[Stub; STUB_SLOTS]> = std::sync::LazyLock::new(|| {
    type Bg = unsafe extern "C" fn(*mut ae::PF_App_Color) -> ae::PF_Err;
    type Color = unsafe extern "C" fn(ae::PF_App_ColorType, *mut ae::PF_App_Color) -> ae::PF_Err;
    type Personal = unsafe extern "C" fn(*mut ae::PF_AppPersonalTextInfo) -> ae::PF_Err;
    type Engine = unsafe extern "C" fn(*mut ae::PF_Boolean) -> ae::PF_Err;
    table(
        stubs_of(ae::kPFAppSuite),
        &[
            (0, slot!(app_bg_color, Bg)),
            (1, slot!(app_color, Color)),
            (2, slot!(personal_info, Personal)),
            (5, slot!(is_render_engine, Engine)),
        ],
    )
});

#[cfg(test)]
mod tests {
    use super::*;
    use bae_aex_host::ipc::{FrameTime, IDENTITY, LayerInfo};

    #[cfg(windows)]
    #[test]
    fn sapphire_can_acquire_ae_tables_without_discovery() {
        for (name, version) in [
            (&b"PF Param Utils Suite\0"[..], 2),
            (&b"PF Path Data Suite\0"[..], 1),
            (&b"PF Batch Sampling Suite\0"[..], 1),
        ] {
            let table = suite(name, version).unwrap();
            assert_eq!(table, spare(name).unwrap());
        }
        assert!(suite(b"PF Param Utils Suite\0", 3).is_none());
        assert!(suite(b"PF Utility Suite\0", 8).is_none());
    }

    /// A layer whose time 0 is at 1 s, shown from 2 s to 5 s, stretched
    /// to twice its length: AEGP's in point and duration in both modes.
    #[test]
    fn layer_times_answer_in_layer_and_comp_time() {
        let mut when = When {
            at: FrameTime {
                time: 0,
                step: 1,
                scale: 30,
            },
            scale: 1.0,
            layer: LayerInfo {
                start: 1.0,
                in_point: 2.0,
                out_point: 5.0,
                stretch: 2.0,
                adjustment: false,
                three_d: false,
                bounds: [0.0, 0.0, 64.0, 64.0],
                comp_background: [0.0, 0.0, 0.0],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
        };
        let layer: ae::AEGP_LayerH = (&raw mut when).cast();
        type Ask =
            unsafe extern "C" fn(ae::AEGP_LayerH, ae::AEGP_LTimeMode, *mut ae::A_Time) -> ae::A_Err;
        let ask = |f: Ask, mode: u32| {
            let mut t = ae::A_Time { value: 0, scale: 1 };
            // SAFETY: `layer` is a live `When`; `t` an out time.
            unsafe { f(layer, mode as ae::AEGP_LTimeMode, &mut t) };
            (t.value, t.scale)
        };
        let (layer_time, comp_time) = (
            ae::AEGP_LTimeMode_LayerTime as u32,
            ae::AEGP_LTimeMode_CompTime as u32,
        );
        assert_eq!(ask(layer_in_point, layer_time), (15, 30));
        assert_eq!(ask(layer_duration, layer_time), (45, 30));
        assert_eq!(ask(layer_in_point, comp_time), (60, 30));
        assert_eq!(ask(layer_duration, comp_time), (90, 30));
    }

    /// The compute cache: a value is computed once per key, read from the
    /// cache after that, and deleted when its class goes.
    #[test]
    fn compute_cache_computes_once_per_key() {
        use std::sync::atomic::AtomicUsize;
        static COMPUTED: AtomicUsize = AtomicUsize::new(0);
        static DELETED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn key(
            options: ae::AEGP_CCComputeOptionsRefconP,
            out: ae::AEGP_CCComputeKeyP,
        ) -> ae::A_Err {
            // SAFETY: the test's options are a u32; `out` a key.
            unsafe { (*out).bytes[0] = *options.cast::<u32>() as ae::A_long };
            0
        }
        unsafe extern "C" fn compute(
            options: ae::AEGP_CCComputeOptionsRefconP,
            out: *mut ae::AEGP_CCComputeValueRefconP,
        ) -> ae::A_Err {
            COMPUTED.fetch_add(1, Ordering::Relaxed);
            // SAFETY: as in `key`.
            let v = unsafe { *options.cast::<u32>() } * 10;
            // SAFETY: `out` is the cache's out value.
            unsafe { *out = Box::into_raw(Box::new(v)).cast() };
            0
        }
        unsafe extern "C" fn delete(value: ae::AEGP_CCComputeValueRefconP) {
            DELETED.fetch_add(1, Ordering::Relaxed);
            // SAFETY: values are boxes from `compute`.
            drop(unsafe { Box::from_raw(value.cast::<u32>()) });
        }
        let callbacks = ae::AEGP_ComputeCacheCallbacks {
            generate_key: Some(key),
            compute: Some(compute),
            approx_size_value: None,
            delete_compute_value: Some(delete),
        };
        let class = c"bae.test.cache".as_ptr();
        let mut options = 7u32;
        let opts = (&raw mut options).cast();
        let (mut first, mut second, mut cached) = (
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let mut value: ae::AEGP_CCComputeValueRefconP = std::ptr::null_mut();
        // SAFETY: the class id is a C string; the options and receipts live
        // through the calls.
        unsafe {
            assert_eq!(cache_register(class, &callbacks), ok());
            assert_eq!(
                cache_compute_and_checkout(class, opts, true, &mut first),
                ok()
            );
            assert_eq!(
                cache_compute_and_checkout(class, opts, true, &mut second),
                ok()
            );
            assert_eq!(cache_checkout_cached(class, opts, &mut cached), ok());
            cache_receipt_value(cached, &mut value);
            assert_eq!(*value.cast::<u32>(), 70);
            for r in [first, second, cached] {
                assert_eq!(cache_checkin(r), ok());
            }
            let mut other = 8u32;
            let mut missing = std::ptr::null_mut();
            assert_eq!(
                cache_checkout_cached(class, (&raw mut other).cast(), &mut missing),
                ae::A_Err_NOT_IN_CACHE_OR_COMPUTE_PENDING as ae::A_Err
            );
            assert_eq!(cache_unregister(class), ok());
        }
        assert_eq!(COMPUTED.load(Ordering::Relaxed), 1);
        assert_eq!(DELETED.load(Ordering::Relaxed), 1);
    }

    /// Discover mode: an unprovided function's output is zeroed and the
    /// call is named after the suite version the plug-in got.
    #[test]
    fn discover_mode_zeroes_outputs_and_names_the_call() {
        let suite = b"AEGP Layer Suite\0";
        ACQUIRED.lock().unwrap().push((suite.to_vec(), 11));
        let mut layers: ae::A_long = 7;
        let mut args = [0; 8];
        args[1] = (&raw mut layers) as usize;
        assert_eq!(
            discovered_slot(suite, 0, &args),
            ae::PF_Err_NONE as ae::PF_Err
        );
        if cfg!(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        )) {
            assert_eq!(layers, 0);
        }
        assert!(
            discovered()
                .iter()
                .any(|(call, _)| call.ends_with("#0 AEGP_GetCompNumLayers")),
            "{:?}",
            discovered()
        );
    }

    /// Swarm Builder checks the placement of its owner in SEQUENCE_SETUP.
    #[test]
    fn sequence_setup_reports_the_owner_before_rendering() {
        let mut call = Call::default();
        let mut layer = std::ptr::null_mut();
        let mut flags = 0;
        let mut id = 0;
        // SAFETY: the call and the output slots live throughout the queries.
        unsafe {
            assert_ne!(effect_layer((&raw mut call).cast(), &mut layer), ok());
            for (adjustment, three_d) in [(true, false), (false, true), (false, false)] {
                let mut when = query_layer();
                when.layer.adjustment = adjustment;
                when.layer.three_d = three_d;
                call.setup_layer = Some(when);
                assert_eq!(effect_layer((&raw mut call).cast(), &mut layer), ok());
                assert_eq!(layer_flags(layer, &mut flags), ok());
                assert_eq!(layer_id(layer, &mut id), ok());
                assert_eq!(id, when.layer.id as ae::AEGP_LayerIDVal);
                assert_eq!(
                    flags & ae::AEGP_LayerFlag_ADJUSTMENT_LAYER as ae::AEGP_LayerFlags != 0,
                    adjustment
                );
                assert_eq!(
                    flags & ae::AEGP_LayerFlag_LAYER_IS_3D as ae::AEGP_LayerFlags != 0,
                    three_d
                );
            }
        }
    }

    fn query_layer() -> When {
        When {
            at: FrameTime {
                time: 0,
                step: 1,
                scale: 30,
            },
            scale: 1.0,
            layer: LayerInfo {
                start: 1.0,
                in_point: 2.0,
                out_point: 5.0,
                stretch: 2.0,
                adjustment: false,
                three_d: true,
                bounds: [0.0, 0.0, 64.0, 64.0],
                comp_background: [0.0, 0.0, 0.0],
                to_world: Some(IDENTITY),
                kind: LayerKind::Text,
                id: 42,
            },
            linear: false,
        }
    }

    /// A 3D text layer stretched to 200 %, shown from comp 2 s to 5 s: its
    /// type, dimension, stretch, id and when its video is active.
    #[test]
    fn layer_queries_answer_from_the_frame() {
        let mut when = query_layer();
        let layer: ae::AEGP_LayerH = (&raw mut when).cast();
        let (mut ty, mut ratio, mut id) = (0, ae::A_Ratio { num: 0, den: 0 }, 0);
        let (mut three, mut two, mut active) = (0, 1, 0);
        let at = |value| ae::A_Time { value, scale: 30 };
        let layer_time = ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode;
        // SAFETY: `layer` is a live `When`; the rest are out values.
        unsafe {
            layer_object_type(layer, &mut ty);
            layer_stretch(layer, &mut ratio);
            layer_id(layer, &mut id);
            layer_is_3d::<true>(layer, &mut three);
            layer_is_3d::<false>(layer, &mut two);
            assert_eq!(
                (ty, ratio.num, ratio.den, id, three, two),
                (3, 2, 1, 42, 1, 0)
            );
            // Layer time 1 s is comp time 3 s (inside), layer 0 s comp 1 s.
            layer_video_active(layer, layer_time, &at(30), &mut active);
            assert_eq!(active, 1);
            layer_video_active(layer, layer_time, &at(0), &mut active);
            assert_eq!(active, 0);
        }
    }

    /// The layer's matrix is given at the frame's comp time (layer time 0
    /// is comp time 1 s), and refused at other times.
    #[test]
    fn layer_matrix_answers_at_the_frame_time() {
        let mut to_world = IDENTITY;
        to_world[3] = [120.0, 80.0, 0.0, 1.0];
        let mut when = When {
            at: FrameTime {
                time: 0,
                step: 1,
                scale: 30,
            },
            scale: 0.5,
            layer: LayerInfo {
                start: 1.0,
                in_point: 0.0,
                out_point: 5.0,
                stretch: 2.0,
                adjustment: false,
                three_d: false,
                bounds: [0.0, 0.0, 64.0, 64.0],
                comp_background: [0.0, 0.0, 0.0],
                to_world: Some(to_world),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
        };
        let layer: ae::AEGP_LayerH = (&raw mut when).cast();
        let mut m = ae::A_Matrix4 { mat: [[0.0; 4]; 4] };
        let at = |value| ae::A_Time { value, scale: 30 };
        // SAFETY: `layer` is a live `When`; the time and matrix are ours.
        unsafe {
            assert_eq!(layer_to_world(layer, &at(30), &mut m), ok());
            assert_eq!(m.mat, to_world);
            assert_eq!(layer_to_world(layer, &at(45), &mut m), bad());
        }
    }

    /// Stream values are AE's: slider values as they are, points in
    /// full-resolution layer pixels (the frame is at half resolution).
    #[test]
    fn stream_values_are_full_resolution() {
        let when = When {
            at: FrameTime {
                time: 0,
                step: 1,
                scale: 30,
            },
            scale: 0.5,
            layer: LayerInfo {
                start: 0.0,
                in_point: 0.0,
                out_point: 5.0,
                stretch: 1.0,
                adjustment: false,
                three_d: false,
                bounds: [0.0, 0.0, 64.0, 64.0],
                comp_background: [0.0, 0.0, 0.0],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
        };
        // SAFETY: all-zero is a valid PF_ParamDef; each write and read is
        // the union member of the definition's type.
        unsafe {
            let mut point: ae::PF_ParamDef = std::mem::zeroed();
            point.param_type = ae::PF_Param_POINT;
            point.u.td.x_value = 10 << 16;
            point.u.td.y_value = 3 << 15;
            let v = stream_value(&point, &when, None).unwrap().two_d;
            assert_eq!((v.x, v.y), (20.0, 3.0));
            let mut slider: ae::PF_ParamDef = std::mem::zeroed();
            slider.param_type = ae::PF_Param_FLOAT_SLIDER;
            slider.u.fs_d.value = 0.25;
            assert_eq!(stream_value(&slider, &when, None).unwrap().one_d, 0.25);
            let mut group: ae::PF_ParamDef = std::mem::zeroed();
            group.param_type = ae::PF_Param_GROUP_START;
            assert!(stream_value(&group, &when, None).is_none());
        }
    }

    /// Plug-ins' preferences: a missing value is the default, stored; a set
    /// value is read back; deleting forgets it.
    #[test]
    fn persistent_data_keeps_what_plug_ins_set() {
        let (section, key) = (c"Vendor Glow".as_ptr(), c"quality".as_ptr());
        let blob = std::ptr::null_mut();
        let mut v = 0;
        // SAFETY: the keys are C strings; `v` an out value.
        unsafe {
            get_long(blob, section, key, 3, &mut v);
            assert_eq!(v, 3);
            set_long(blob, section, key, 7);
            get_long(blob, section, key, 3, &mut v);
            assert_eq!(v, 7);
            delete_entry(blob, section, key);
            get_long(blob, section, key, 5, &mut v);
            assert_eq!(v, 5);
        }
    }
}
