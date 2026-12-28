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
use bae_aex_host::ui::Interface;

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
    b"PF AE Adv Time Suite\0",
];

/// Function slots of a stubbed suite (more than any of them has).
pub(crate) const STUB_SLOTS: usize = 64;
/// Tables for suites AE has that the runner does not: a plug-in gets them as
/// in AE, and is told when it calls one of their functions.
const SPARE_TABLES: usize = 14;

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
    nothing_given(&slot_functions(&name, slot), args);
    let suite = printable(&name);
    crate::gaps::once(crate::gaps::Key::Text(format!("{suite} #{slot}")), || {
        format!(
            "callback not provided: {suite} #{slot}{}",
            slot_names(&name, slot)
        )
    });
    ae::PF_Err_INVALID_CALLBACK as ae::PF_Err
}

/// A `missing!` callback `path` (`struct.field`) was called.
pub(crate) fn missing_called(path: &str, args: &Args) -> ae::PF_Err {
    if discovering() {
        return discovered_callback(path, args);
    }
    let field = path.rsplit('.').next().unwrap_or(path);
    let functions = crate::suite_table::FUNS.iter();
    let functions: Vec<_> = functions.filter(|f| f.name == field).collect();
    nothing_given(&functions, args);
    crate::gaps::once(crate::gaps::Key::Text(path.to_owned()), || {
        format!("callback not provided: {path}")
    });
    ae::PF_Err_INVALID_CALLBACK as ae::PF_Err
}

/// ` (AEGP_GetItemDimensions)`: the function in `slot` of `suite` in the
/// versions the plug-in got, or nothing when the slot is past them all.
fn slot_names(suite: &[u8], slot: usize) -> String {
    let versions: Vec<i32> = ACQUIRED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(n, _)| n == suite)
        .map(|(_, v)| *v)
        .collect();
    let mut names: Vec<&str> = Vec::new();
    for v in versions {
        let function = crate::suite_table::SUITES
            .iter()
            .find(|s| s.name == suite && s.version == v)
            .and_then(|s| s.fns.get(slot))
            .map(|&f| crate::suite_table::FUNS[usize::from(f)].name);
        if let Some(f) = function
            && !names.contains(&f)
        {
            names.push(f);
        }
    }
    if names.is_empty() {
        String::new()
    } else {
        format!(" ({})", names.join(" or "))
    }
}

/// Whether AE has suite `name` at `version`. A plug-in that tries the versions
/// from the newest down must be refused where AE refuses it.
pub(crate) fn there_is(name: &[u8], version: i32) -> bool {
    let has = |(suite, versions): &(&[u8], &[i32])| *suite == name && versions.contains(&version);
    crate::ae_suites::SUITES.iter().any(has)
}

/// What BAE knows of suite `name` at `version` (the SDK structs in
/// after-effects-sys), for a suite the runner does not give: nothing when
/// it knows that version, else the versions it knows (` (BAE knows versions
/// 1, 2)`) or that it knows no such suite.
pub(crate) fn sdk_versions(name: &[u8], version: i32) -> String {
    let mut versions: Vec<i32> = crate::suite_table::SUITES
        .iter()
        .filter(|s| s.name == name)
        .map(|s| s.version)
        .collect();
    versions.sort_unstable();
    if versions.contains(&version) {
        String::new()
    } else if versions.is_empty() {
        " (not a suite BAE knows)".into()
    } else {
        let list: Vec<String> = versions.iter().map(i32::to_string).collect();
        format!(" (BAE knows versions {})", list.join(", "))
    }
}

/// Whether `name` is a suite of [`STUB_SLOTS`] functions here.
pub(crate) fn is_stubbed(name: &[u8]) -> bool {
    STUBBED_SUITES.contains(&name)
}

/// Where the functions are that say they are missing.
#[cfg(test)]
pub(crate) fn stubs() -> std::collections::HashSet<usize> {
    let all = STUB_TABLES.iter().flatten();
    all.map(|f| *f as *const () as usize).collect()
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

/// The functions in `slot` of suite `name`, one of each version the plug-in got.
fn slot_functions(name: &[u8], slot: usize) -> Vec<&'static Fun> {
    let got = ACQUIRED.lock().unwrap_or_else(|e| e.into_inner());
    let versions = got.iter().filter(|(n, _)| n == name).map(|(_, v)| *v);
    versions
        .filter_map(|version| {
            let mut suites = crate::suite_table::SUITES.iter();
            let suite = suites.find(|s| s.name == name && s.version == version)?;
            let function = *suite.fns.get(slot)?;
            Some(&crate::suite_table::FUNS[usize::from(function)])
        })
        .collect()
}

/// A function that is not there gives no handle, nor whatever was in its place: a plug-in
/// that does not look at the error would free that. (Where the versions it could be of have
/// the same outputs: the call does not say which it is.)
fn nothing_given(functions: &[&Fun], args: &Args) {
    let Some((first, others)) = functions.split_first() else {
        return;
    };
    if others.iter().all(|f| f.outs == first.outs) {
        let handles = first.outs.iter().filter(|o| o.size == size_of::<usize>());
        zero(&handles.copied().collect::<Vec<_>>(), args);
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
    stub_table!(49; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
    stub_table!(50; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63),
];

/// The plug-in's out value `out`, emptied: a function that refuses gives no handle, nor
/// whatever was in its place. Some plug-ins go on without a look at the error, and AE
/// never refuses them what BAE only sends when it is asked for. (Not for values: AE
/// leaves those as they were when it fails, and one may be the function's input too.)
///
/// # Safety
/// `out` is null or the plug-in's out value, a plain C one.
unsafe fn fresh<'a, T>(out: *mut T) -> Option<&'a mut T> {
    if out.is_null() {
        return None;
    }
    // SAFETY: as the caller accepts.
    unsafe {
        out.write_bytes(0, 1);
        out.as_mut()
    }
}

/// AEGP_GetEffectLayer: the effect's layer, a handle to the frame's
/// timing (in a frame's commands and the sequence setup).
unsafe extern "C" fn effect_layer(
    effect_ref: ae::PF_ProgPtr,
    layer: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: `effect_ref` is this command's `Call`; `layer` the plug-in's
    // out handle.
    let (call, out) = unsafe { (call(effect_ref), fresh(layer)) };
    let owner = match &mut call.frame {
        Some(frame) => Some(&mut frame.when),
        None => call.setup_layer.as_mut(),
    };
    match (owner, out) {
        (Some(when), Some(out)) => {
            *out = std::ptr::from_mut(when).cast();
            ae::A_Err_NONE as ae::A_Err
        }
        _ => bad(),
    }
}

/// Layer time in comp time `seconds` of `when`'s layer, or comp time.
fn layer_seconds(when: &When, mode: ae::AEGP_LTimeMode, seconds: f64) -> f64 {
    if mode == ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode {
        when.layer.to_layer(seconds)
    } else {
        seconds
    }
}

fn in_comp(mode: ae::AEGP_LTimeMode) -> bool {
    mode != ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode
}

/// AEGP_GetLayerInPoint.
unsafe extern "C" fn layer_in_point(
    layer: ae::AEGP_LayerH,
    mode: ae::AEGP_LTimeMode,
    time: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: the layer handle is a `When` from `effect_layer`; `time` the
    // plug-in's out time.
    match unsafe { (layer.cast::<When>().as_ref(), fresh(time)) } {
        (Some(when), Some(out)) => {
            let [begin, _] = when.layer.span();
            *out = when.time(if in_comp(mode) {
                when.layer.to_comp(begin)
            } else {
                begin
            });
            ae::A_Err_NONE as ae::A_Err
        }
        _ => bad(),
    }
}

/// AEGP_GetLayerOffset: the comp time of the layer's time 0.
unsafe extern "C" fn layer_offset(layer: ae::AEGP_LayerH, time: *mut ae::A_Time) -> ae::A_Err {
    // SAFETY: as in `layer_in_point`.
    match unsafe { (layer.cast::<When>().as_ref(), fresh(time)) } {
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
    match unsafe { (layer.cast::<When>().as_ref(), fresh(time)) } {
        (Some(when), Some(out)) => {
            // (In comp time one played backwards lasts less than nothing.)
            let [_, long] = when.layer.span();
            *out = when.time(if in_comp(mode) {
                long * when.layer.stretch
            } else {
                long
            });
            ae::A_Err_NONE as ae::A_Err
        }
        _ => bad(),
    }
}

/// AEGP_ConvertEffectToCompTime: the effect's layer time to comp time
/// (the layer's start and stretch), in the same time scale, or the comp's where that is
/// finer: AE says where a layer is that starts between two whole seconds to one that asks
/// in seconds.
unsafe extern "C" fn effect_to_comp_time(
    effect_ref: ae::PF_ProgPtr,
    what_time: ae::A_long,
    time_scale: ae::A_u_long,
    comp_time: *mut ae::A_Time,
) -> ae::A_Err {
    // SAFETY: `effect_ref` is this command's `Call`; `comp_time` the
    // plug-in's out time.
    let (call, out) = unsafe { (call(effect_ref), comp_time.as_mut()) };
    // (AE answers in SEQUENCE_SETUP too.)
    let when = match &call.frame {
        Some(frame) => Some(&frame.when),
        None => call.setup_layer.as_ref(),
    };
    match (when, out) {
        (Some(when), Some(out)) if time_scale > 0 => {
            let layer = when.layer;
            let seconds = f64::from(what_time) / f64::from(time_scale);
            let comp = layer.to_comp(seconds);
            let scale = time_scale.max(when.at.scale as ae::A_u_long);
            *out = ae::A_Time {
                value: (comp * f64::from(scale)).round() as ae::A_long,
                scale,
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
    match (layer.is_null(), unsafe { fresh(comp) }) {
        (false, Some(out)) => {
            *out = match idle::layer(layer) {
                Some(l) => script::item_handle(l.comp).cast(),
                None => nested_comp(layer).unwrap_or(layer.cast()),
            };
            ae::A_Err_NONE as ae::A_Err
        }
        _ => bad(),
    }
}

/// The handle of the comp frame layer `layer` is in, when that is not the
/// effect's.
fn nested_comp(layer: ae::AEGP_LayerH) -> Option<ae::AEGP_CompH> {
    // SAFETY: called while the plug-in runs a command; frame layer handles are
    // `When`s.
    let (frame, when) = unsafe { (running()?.frame.as_ref()?, layer.cast::<When>().as_ref()?) };
    if when.layer.id == frame.when.layer.id {
        return None;
    }
    let nested = frame.nested_around(when.layer.id)?;
    Some(std::ptr::from_ref(nested).cast_mut().cast())
}

/// What OCIO does in the project the plug-in draws for. (As AE 26.2.1 answers, asked with a
/// plug-in of our own: `docs/spec/aex-compat.md`.)
fn ocio() -> Option<bae_aex_host::ipc::OcioNames> {
    // SAFETY: called while the plug-in runs a command or an idle hook.
    unsafe { running() }?.frame.as_ref()?.ocio.clone()
}

/// Puts `value` where the plug-in wants it.
///
/// # Safety
/// `to` is null or the plug-in's out value.
unsafe fn tell<T>(to: *mut T, value: T) -> ae::A_Err {
    // SAFETY: as the caller says.
    match unsafe { to.as_mut() } {
        Some(out) => {
            *out = value;
            ok()
        }
        None => bad(),
    }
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

/// AEGP_IsOCIOColorManagementUsed.
unsafe extern "C" fn ocio_used(_: ae::AEGP_PluginID, used: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    unsafe { tell(used, ae::A_Boolean::from(ocio().is_some())) }
}

/// The configuration of a project that does not use OCIO, too: the one it would start with.
fn configuration() -> bae_aex_host::ipc::OcioNames {
    ocio().unwrap_or_else(|| bae_aex_host::ipc::OcioNames {
        configuration: "ACES 1.2".into(),
        ..Default::default()
    })
}

/// AEGP_GetOCIOConfigurationFile: its name, or the path of one the user chose.
unsafe extern "C" fn ocio_configuration(
    _: ae::AEGP_PluginID,
    name: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    unsafe { tell(name, script::utf16_handle(&configuration().configuration)) }
}

/// AEGP_GetOCIOConfigurationFilePath: its file. After Effects' own, where it is installed: it
/// has the tables beside it.
unsafe extern "C" fn ocio_file(_: ae::AEGP_PluginID, path: *mut ae::AEGP_MemHandle) -> ae::A_Err {
    let configuration = configuration();
    let file = ocio_file_of_ae(&configuration.configuration).or(configuration.file);
    match file {
        // SAFETY: the plug-in's out value.
        Some(file) => unsafe { tell(path, script::utf16_handle(&file.to_string_lossy())) },
        None => {
            // SAFETY: as above.
            unsafe { tell(path, std::ptr::null_mut()) };
            bad()
        }
    }
}

fn ocio_file_of_ae(name: &str) -> Option<std::path::PathBuf> {
    let app = bae_aex_host::scan::newest_ae()?;
    let app = match cfg!(windows) {
        true => app.join("Support Files"),
        false => app.join("Contents/Resources"),
    };
    let folder = app.join("OpenColorIO-Configs").join(name);
    let mut files = std::fs::read_dir(folder).ok()?.flatten().map(|f| f.path());
    files.find(|f| f.extension().is_some_and(|e| e == "ocio"))
}

/// AEGPD_GetOCIOWorkingColorSpace: its name; null without one.
unsafe extern "C" fn ocio_working(
    _: ae::AEGP_PluginID,
    space: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    let working = ocio().map(|o| o.working).filter(|w| !w.is_empty());
    let name = working.map_or(std::ptr::null_mut(), |w| script::utf16_handle(&w));
    // SAFETY: the plug-in's out value.
    unsafe { tell(space, name) }
}

/// AEGPD_GetOCIODisplayColorSpace: AE fails without one, and what the viewer shows is no
/// matter of a frame BAE draws.
unsafe extern "C" fn ocio_display(
    _: ae::AEGP_PluginID,
    display: *mut ae::AEGP_MemHandle,
    view: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    for out in [display, view] {
        // SAFETY: the plug-in's out values.
        unsafe { tell(out, std::ptr::null_mut()) };
    }
    ae::A_Err_GENERIC as ae::A_Err
}

/// AEGPD_IsColorSpaceAwareEffectsEnabled: AE 26.2.1 says no, whatever the project has.
unsafe extern "C" fn ocio_aware(_: ae::AEGP_PluginID, aware: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    unsafe { tell(aware, 0) }
}

/// AEGPD_GetLUTInterpolationMethod: 0 between eight points, 1 between four.
unsafe extern "C" fn lut_method(_: ae::AEGP_PluginID, out: *mut ae::A_u_short) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    unsafe { tell(out, 0) }
}

/// AEGPD_GetGraphicsWhiteLuminance: that of a new project, in cd/m² (AE 26.2.1).
unsafe extern "C" fn graphics_white(_: ae::AEGP_PluginID, out: *mut ae::A_u_short) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    unsafe { tell(out, 100) }
}

static COLOR_TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The PF Color Settings suite at `version`.
fn color_settings_suite(version: i32) -> Option<*const c_void> {
    type E = ae::A_Err;
    type Id = ae::AEGP_PluginID;
    type Of = ae::AEGP_ConstColorProfileP;
    type Made = *mut ae::AEGP_ColorProfileP;
    type Text = *mut ae::AEGP_MemHandle;
    type Is = *mut ae::A_Boolean;
    type N = *mut ae::A_u_short;
    macro_rules! f {
        ($name:literal, $f:expr $(, $t:ty)*) => {
            ($name, slot!($f, unsafe extern "C" fn($($t),*) -> E))
        };
    }
    #[rustfmt::skip]
    let given = [
        f!("AEGP_GetNewWorkingSpaceColorProfile", profiles::working, Id, ae::AEGP_CompH, Made),
        f!("AEGP_GetNewColorProfileFromICCProfile", profiles::from_icc, Id, ae::A_long, *const c_void, Made),
        f!("AEGP_GetNewICCProfileFromColorProfile", profiles::to_icc, Id, Of, Text),
        f!("AEGP_GetNewColorProfileDescription", profiles::description, Id, Of, Text),
        f!("AEGP_DisposeColorProfile", profiles::dispose, ae::AEGP_ColorProfileP),
        f!("AEGP_GetColorProfileApproximateGamma", profiles::approximate_gamma, Of, *mut ae::A_FpShort),
        f!("AEGP_IsRGBColorProfile", profiles::is_rgb, Of, Is),
        f!("AEGP_SetWorkingColorSpace", profiles::set_working, Id, ae::AEGP_CompH, Of),
        f!("AEGP_IsOCIOColorManagementUsed", ocio_used, Id, Is),
        f!("AEGP_GetOCIOConfigurationFile", ocio_configuration, Id, Text),
        f!("AEGP_GetOCIOConfigurationFilePath", ocio_file, Id, Text),
        f!("AEGPD_GetOCIOWorkingColorSpace", ocio_working, Id, Text),
        f!("AEGPD_GetOCIODisplayColorSpace", ocio_display, Id, Text, Text),
        f!("AEGPD_IsColorSpaceAwareEffectsEnabled", ocio_aware, Id, Is),
        f!("AEGPD_GetLUTInterpolationMethod", lut_method, Id, N),
        f!("AEGPD_GetGraphicsWhiteLuminance", graphics_white, Id, N),
        f!("AEGPD_GetWorkingColorSpaceId", profiles::space_id, Id, ae::AEGP_GuidP),
    ];
    by_name(ae::kAEGPColorSettingsSuite, version, &given, &COLOR_TABLES)
}

static PF_INTERFACE_SUITE: std::sync::LazyLock<ae::AEGP_PFInterfaceSuite1> =
    std::sync::LazyLock::new(|| ae::AEGP_PFInterfaceSuite1 {
        AEGP_GetEffectLayer: Some(effect_layer),
        AEGP_GetNewEffectForEffect: Some(new_effect_for_effect),
        AEGP_ConvertEffectToCompTime: Some(effect_to_comp_time),
        AEGP_GetEffectCamera: Some(camera::effect_camera),
        AEGP_GetEffectCameraMatrix: Some(camera::effect_camera_matrix),
    });

/// AEGP_GetCompNumLayers: the comp BAE sent (the effect's layer alone
/// without one); in idle time, the comp's.
unsafe extern "C" fn comp_num_layers(comp: ae::AEGP_CompH, count: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let frame = unsafe { frame_now() };
    // SAFETY: the plug-in's out value.
    let out = unsafe { count.as_mut() };
    match (frame, out, comp::id_of(comp)) {
        (Some(frame), Some(out), _) => {
            let nested = frame.nested(comp);
            *out = nested.map_or(frame.comp.len().max(1), |n| n.layers.len()) as ae::A_long;
            ok()
        }
        (None, Some(out), Some(id)) => {
            let source = format!("{}.numLayers", idle::comp_expr(id));
            match idle::run(&source).map(|n| n.trim().parse()) {
                Ok(Ok(n)) => {
                    *out = n;
                    ok()
                }
                Ok(Err(_)) => crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
                Err(e) => e,
            }
        }
        _ => bad(),
    }
}

/// AEGP_GetCompLayerByIndex: 0 is the top layer.
unsafe extern "C" fn comp_layer_by_index(
    comp: ae::AEGP_CompH,
    index: ae::A_long,
    layer: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(layer) };
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let frame = unsafe { frame_now() };
    if let (None, Some(id)) = (&frame, comp::id_of(comp)) {
        let found = idle::layer_handle(Some(id), &format!("c.layer({})", i64::from(index) + 1));
        return match found {
            Ok(h) if h.is_null() => bad(),
            // SAFETY: the plug-in's out value.
            found => unsafe { idle::give(found, layer) },
        };
    }
    // SAFETY: the plug-in's out value.
    let out = unsafe { fresh(layer) };
    let (Some(frame), Some(out)) = (frame, out) else {
        return bad();
    };
    let nested = frame.nested(comp);
    let id = if frame.comp.is_empty() {
        (index == 0).then_some(frame.when.layer.id)
    } else {
        usize::try_from(index)
            .ok()
            .and_then(|i| nested.map_or(&frame.comp, |n| &n.layers).get(i))
            .map(|s| s.when.layer.id)
    };
    match id.and_then(|id| frame.layer_handle(id)) {
        Some(h) => {
            *out = h;
            ok()
        }
        None => crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err),
    }
}

/// AEGP_GetLayerIndex: 0 is the top layer. AE's hidden default camera is at no place
/// among the layers, and AE says so with this number.
unsafe extern "C" fn layer_index(layer: ae::AEGP_LayerH, index: *mut ae::A_long) -> ae::A_Err {
    if let Some(l) = idle::layer(layer) {
        // SAFETY: the plug-in's out value.
        return match unsafe { fresh(index) } {
            Some(out) => {
                *out = l.index;
                ok()
            }
            None => bad(),
        };
    }
    // SAFETY: called while the plug-in runs a command.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
    // SAFETY: layer handles are `When`s; `index` is the plug-in's out value.
    let (when, out) = unsafe { (layer.cast::<When>().as_ref(), fresh(index)) };
    match (frame, when, out) {
        (Some(frame), Some(when), Some(out)) => match frame.layer_index(when.layer.id) {
            Some(i) => {
                *out = i as ae::A_long;
                ok()
            }
            None if frame.is_default_camera(when.layer.id) => {
                *out = ae::A_long::MIN;
                ok()
            }
            None => bad(),
        },
        // (In SEQUENCE_SETUP.)
        (None, Some(when), Some(out)) => match crate::host::tree::place(when.layer.id) {
            Some(i) => {
                *out = i as ae::A_long;
                ok()
            }
            None => bad(),
        },
        _ => bad(),
    }
}

/// AEGP_GetLayerFromLayerID: a layer of that comp.
unsafe extern "C" fn layer_from_id(
    comp: ae::AEGP_CompH,
    id: ae::AEGP_LayerIDVal,
    layer: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(layer) };
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let frame = unsafe { frame_now() };
    if let (None, Some(comp)) = (&frame, comp::id_of(comp)) {
        let of = format!(
            "(function (l) {{ return l && l.containingComp.id === c.id ? l : null; }})\
             (app.project.layerByID({id}))"
        );
        return match idle::layer_handle(Some(comp), &of) {
            Ok(h) if h.is_null() => bad(),
            // SAFETY: the plug-in's out value.
            found => unsafe { idle::give(found, layer) },
        };
    }
    // SAFETY: the plug-in's out value.
    let out = unsafe { fresh(layer) };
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

/// Builds `suite`'s table at `version`: each slot by its function's name
/// in that version's SDK struct; the rest report.
fn by_name(
    suite: &'static [u8],
    version: i32,
    given: &[(&'static str, Stub)],
    tables: &Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>>,
) -> Option<*const std::ffi::c_void> {
    let mut made = tables.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, t)) = made.iter().find(|(v, _)| *v == version) {
        return Some((&raw const **t).cast());
    }
    let names = crate::suite_table::SUITES
        .iter()
        .find(|s| s.name == suite && s.version == version)?;
    let mut table = STUB_TABLES[stubs_of(suite)];
    for (slot, &f) in names.fns.iter().enumerate() {
        let name = crate::suite_table::FUNS[usize::from(f)].name;
        if let Some((_, stub)) = given.iter().find(|(n, _)| *n == name) {
            table[slot] = *stub;
        }
    }
    let table: &'static [Stub; STUB_SLOTS] = Box::leak(Box::new(table));
    made.push((version, table));
    Some((&raw const *table).cast())
}

mod adv_app;
mod application;
mod camera;
mod collections;
mod comp;
mod composite;
mod dialogs;
mod dynamic;
mod hash;
mod idle;
mod items;
mod iterate;
mod keyframes;
mod layers;
mod lights;
mod markers;
mod masks;
mod math;
mod places;
mod preferences;
mod profiles;
mod project;
mod register;
pub(crate) mod render;
mod script;
mod sounds;
mod streams;
mod text;
mod times;

pub use application::wants_idle_time;
pub use register::over;
pub use script::{Script, has_idle_hooks, idle, set_idle_stamp, with_scripts};

/// Function `name` of `suite` at `version`, as a plug-in gets it.
#[cfg(test)]
fn function(suite: &[u8], version: i32, name: &str) -> Stub {
    let table = self::suite(suite, version)
        .expect("a suite BAE gives")
        .cast::<[Stub; STUB_SLOTS]>();
    let names = crate::suite_table::SUITES
        .iter()
        .find(|s| s.name == suite && s.version == version)
        .expect("a version AE had");
    let slot = names
        .fns
        .iter()
        .position(|&f| crate::suite_table::FUNS[usize::from(f)].name == name)
        .expect("a function of that version");
    // SAFETY: `suite` gives a table of STUB_SLOTS stubs.
    unsafe { (*table)[slot] }
}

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
    let found = own(name, version).or_else(|| {
        // AE has it: its functions say that they are missing, when called.
        let stubs = STUBBED_SUITES.iter().position(|s| *s == name);
        stubs.map_or_else(|| spare(name), |i| Some((&raw const STUB_TABLES[i]).cast()))
    })?;
    let mut seen = ACQUIRED.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.iter().any(|(n, v)| n == name && *v == version) {
        seen.push((name.to_vec(), version));
        eprintln!("bae-aex-runner: suite {} v{version}", printable(name));
    }
    Some(found)
}

/// Suite `name` at `version`, where the runner has functions of it.
fn own(name: &[u8], version: i32) -> Option<*const c_void> {
    let v = |n: u32| version == n as i32;
    let found: *const c_void = match name {
        n if n == ae::kAEGPPFInterfaceSuite => (&raw const *PF_INTERFACE_SUITE).cast(),
        n if n == ae::kAEGPLayerSuite => layers::suite(version)?,
        n if n == ae::kAEGPCollectionSuite => collections::suite(version)?,
        n if n == ae::kAEGPColorSettingsSuite => color_settings_suite(version)?,
        n if n == ae::kPFAdvTimeSuite => times::suite(version)?,
        n if n == ae::kAEGPPersistentDataSuite && v(ae::kAEGPPersistentDataSuiteVersion4) => {
            (&raw const *PERSISTENT_DATA_SUITE4).cast()
        }
        n if n == ae::kAEGPPersistentDataSuite && v(ae::kAEGPPersistentDataSuiteVersion3) => {
            (&raw const *PERSISTENT_DATA_SUITE3).cast()
        }
        n if n == ae::kAEGPUtilitySuite => utility_suite(version)?,
        n if n == ae::kAEGPRegisterSuite && v(ae::kAEGPRegisterSuiteVersion5) => {
            (&raw const *register::REGISTER_SUITE5).cast()
        }
        // (AE 26.2.1 has two later ones, the same but for one function.)
        n if n == ae::kAEGPRegisterSuite && (v(7) || v(8)) => {
            (&raw const *register::REGISTER_SUITE7).cast()
        }
        n if n == ae::kAEGPCommandSuite && v(ae::kAEGPCommandSuiteVersion1) => {
            (&raw const *register::COMMAND_SUITE1).cast()
        }
        b"AEGP Workspace Panel Suite\0" if version == 1 => {
            (&raw const register::PANEL_SUITE1).cast()
        }
        n if n == ae::kPFAppSuite => app_suite(version)?,
        n if n == ae::kPFAdvAppSuite && v(ae::kPFAdvAppSuiteVersion1) => {
            (&raw const adv_app::ADV_APP_SUITE1).cast()
        }
        n if n == ae::kPFAdvAppSuite && v(ae::kPFAdvAppSuiteVersion2) => {
            (&raw const adv_app::ADV_APP_SUITE2).cast()
        }
        n if n == ae::kAEGPEffectSuite => effect_suite(version)?,
        n if n == ae::kAEGPStreamSuite => streams::suite(version)?,
        n if n == ae::kAEGPMaskSuite => masks::mask_suite(version)?,
        n if n == ae::kAEGPMaskOutlineSuite => masks::outline_suite(version)?,
        n if n == ae::kAEGPComputeCacheSuite && v(ae::kAEGPComputeCacheSuiteVersion1) => {
            (&raw const COMPUTE_CACHE_SUITE).cast()
        }
        n if n == ae::kAEGPHashSuite && v(ae::kAEGPHashSuiteVersion1) => {
            (&raw const hash::HASH_SUITE1).cast()
        }
        n if n == ae::kAEGPIterateSuite && (v(1) || v(2)) => (&raw const iterate::SUITE).cast(),
        n if n == ae::kAEGPMathSuite && v(1) => (&raw const math::SUITE).cast(),
        n if n == ae::kAEGPCompSuite => comp::suite(version)?,
        n if n == ae::kAEGPCompositeSuite => composite::suite(version)?,
        n if n == ae::kAEGPKeyframeSuite => keyframes::suite(version)?,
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
        n if n == ae::kAEGPItemSuite => items::suite(version)?,
        n if n == ae::kAEGPProjSuite => project::suite(version)?,
        n if n == ae::kAEGPTextLayerSuite && (v(1) || v(2)) => {
            (&raw const text::TEXT_LAYER_SUITE1).cast()
        }
        n if n == ae::kAEGPTextDocumentSuite && v(ae::kAEGPTextDocumentSuiteVersion1) => {
            (&raw const text::TEXT_DOCUMENT_SUITE1).cast()
        }
        n if n == ae::kAEGPCameraSuite => camera::suite(version)?,
        n if n == ae::kAEGPLightSuite => lights::suite(version)?,
        n if n == ae::kAEGPMarkerSuite => markers::suite(version)?,
        n if n == ae::kAEGPSoundDataSuite && v(ae::kAEGPSoundDataVersion1) => {
            (&raw const sounds::SUITE1).cast()
        }
        n if n == ae::kAEGPDynamicStreamSuite => dynamic::suite(version)?,
        _ => return None,
    };
    Some(found)
}

pub(crate) fn ok() -> ae::A_Err {
    ae::A_Err_NONE as ae::A_Err
}

/// What AE's suites answer to an argument that is none.
#[track_caller]
pub(crate) fn bad() -> ae::A_Err {
    crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err)
}

/// A frame is drawn, or the plug-in asked about one: not while the user works with it.
fn draws() -> bool {
    // SAFETY: called while the plug-in runs a command or an idle hook.
    unsafe { running() }.is_some_and(|c| c.dialog.is_none())
}

/// The frame that is open, as long as the project is as it was then ([`script::moved_on`]).
///
/// # Safety
/// Called while the plug-in runs a command or an idle hook, with no other reference to the
/// frame.
unsafe fn frame_now<'a>() -> Option<&'a mut crate::host::FrameCall> {
    // SAFETY: as the caller accepts.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_mut());
    frame.filter(|_| !script::moved_on())
}

/// Changes to the project: AE (26.2.1) refuses them with this while a frame is drawn.
#[track_caller]
fn locked() -> ae::A_Err {
    crate::gaps::refused(ae::A_Err_CONST_PROJECT_MODIFICATION as ae::A_Err)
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
    match unsafe { (layer.cast::<When>().as_ref(), fresh(flags)) } {
        (Some(when), Some(out)) => {
            if let Some(l) = idle::layer(layer) {
                *out = l.flags;
                return ok();
            }
            if let Some((_, facts)) = layers::sent(layer) {
                *out = layers::flags_of(&facts, when);
                return ok();
            }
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

/// What the masks' paths cover, whatever the masks do with it (AE 26.2.1: an
/// added, a subtracted and an intersected one count alike, feather and expansion do
/// not; of a curve all its control points). `None`: the whole layer, also with an
/// inverted mask.
fn masks_bounds(masks: &[bae_aex_host::ipc::MaskPath]) -> Option<[f64; 4]> {
    let mut all = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let used = |m: &&bae_aex_host::ipc::MaskPath| m.mode != ae::PF_MaskMode_NONE as u8;
    if masks.iter().filter(used).any(|m| m.inverted) {
        return None;
    }
    for mask in masks.iter().filter(used) {
        let last = mask.vertices.len().saturating_sub(1);
        for (i, v) in mask.vertices.iter().enumerate() {
            // (An open path has no tangents at its two ends.)
            let into = mask.closed || i > 0;
            let out = mask.closed || i < last;
            for axis in 0..2 {
                let points = [
                    Some(v[axis]),
                    into.then(|| v[axis] + v[axis + 2]),
                    out.then(|| v[axis] + v[axis + 4]),
                ];
                for p in points.into_iter().flatten() {
                    all[axis] = all[axis].min(p);
                    all[axis + 2] = all[axis + 2].max(p);
                }
            }
        }
    }
    (all[0] <= all[2]).then_some(all)
}

/// AEGP_GetLayerMaskedBounds: the layer's content bounds, in its pixels; what its
/// masks cover when it has some.
unsafe extern "C" fn layer_masked_bounds(
    layer: ae::AEGP_LayerH,
    _: ae::AEGP_LTimeMode,
    _: *const ae::A_Time,
    bounds: *mut ae::A_FloatRect,
) -> ae::A_Err {
    // SAFETY: the layer handle is a `When` from `effect_layer`; `bounds` is
    // the plug-in's out value.
    match unsafe { (layer.cast::<When>().as_ref(), fresh(bounds)) } {
        (Some(when), Some(out)) if when.layer.bounds[0].is_nan() => {
            // Another layer without masks: its source.
            let source = layers::sent(layer).and_then(|(_, facts)| facts.source);
            // SAFETY: called while the plug-in runs a command.
            let Some(call) = (unsafe { running() }) else {
                return bad();
            };
            let masks = call
                .frame
                .as_mut()
                .and_then(|f| masks::of(f, when.layer.id));
            match (source, masks) {
                (Some(source), Some(0)) => {
                    let [width, height] = source.size.map(f64::from);
                    *out = ae::A_FloatRect {
                        left: 0.0,
                        top: 0.0,
                        right: width,
                        bottom: height,
                    };
                    ok()
                }
                (Some(_), None) => crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
                _ => unsupported(call, "another layer's bounds"),
            }
        }
        (Some(when), Some(out)) => {
            // SAFETY: called while the plug-in runs a command or an idle hook.
            let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
            let own = frame.filter(|f| f.when.layer.id == when.layer.id);
            let masked = own.and_then(|f| masks_bounds(&f.masks));
            let [left, top, right, bottom] = masked.unwrap_or(when.layer.bounds);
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
            let comp = when.layer.to_comp(seconds);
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
    match unsafe { (layer.cast::<When>().as_ref(), fresh(stretch)) } {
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
    match unsafe { (layer.cast::<When>().as_ref(), fresh(ty)) } {
        (Some(when), Some(out)) => {
            // SAFETY: called while the plug-in runs a command or an idle hook.
            let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
            if frame.is_some_and(|f| f.when.layer.id != when.layer.id) {
                // Which others are cameras and lights is in their facts.
                let _ = layers::sent(layer);
            }
            *out = match when.layer.kind {
                LayerKind::Av => ae::AEGP_ObjectType_AV,
                LayerKind::Text => ae::AEGP_ObjectType_TEXT,
                LayerKind::Shape => ae::AEGP_ObjectType_VECTOR,
                LayerKind::Model => ae::AEGP_ObjectType_3D_MODEL,
                LayerKind::Camera => ae::AEGP_ObjectType_CAMERA,
                LayerKind::Light => ae::AEGP_ObjectType_LIGHT,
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
    match unsafe { (layer.cast::<When>().as_ref(), fresh(is)) } {
        (Some(when), Some(out)) => {
            let camera = when.layer.kind == LayerKind::Camera;
            *out = ae::A_Boolean::from((when.layer.three_d || camera) == THREE_D);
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
    match unsafe { (layer.cast::<When>().as_ref(), time.as_ref(), fresh(active)) } {
        (Some(when), Some(t), Some(out)) if t.scale > 0 => {
            let seconds = f64::from(t.value) / f64::from(t.scale);
            let comp = if mode == ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode {
                when.layer.to_comp(seconds)
            } else {
                seconds
            };
            // SAFETY: called while the plug-in runs a command or an idle hook.
            let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
            let other = frame.is_some_and(|f| f.when.layer.id != when.layer.id);
            let on = !other
                || layers::sent(layer).is_none_or(|(_, facts)| facts.enabled && facts.active);
            let there = (when.layer.in_point..when.layer.out_point).contains(&comp);
            *out = ae::A_Boolean::from(on && there);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetLayerID.
unsafe extern "C" fn layer_id(layer: ae::AEGP_LayerH, id: *mut ae::AEGP_LayerIDVal) -> ae::A_Err {
    // SAFETY: as in `layer_stretch`.
    match unsafe { (layer.cast::<When>().as_ref(), fresh(id)) } {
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

/// Whether layer `id` may be elsewhere in the comp at other times: its transform
/// or a parent's is animated.
fn may_move(frame: &crate::host::FrameCall, mut id: u32) -> bool {
    let layers = frame.nested_around(id).map_or(&frame.comp, |n| &n.layers);
    for _ in 0..layers.len() {
        let Some(slot) = layers.iter().find(|s| s.when.layer.id == id) else {
            return true;
        };
        // Anchor point, position, scale, rotation; rotation X, Y, orientation.
        if slot.streams.iter().any(|s| s.animated && s.which != 4) {
            return true;
        }
        match slot.facts.as_ref().and_then(|f| f.parent) {
            Some(parent) => id = parent,
            None => return false,
        }
    }
    true
}

/// AEGP_GetLayerToWorldXform: the layer's matrix. BAE sends the one at the
/// frame's time; at another it is worked out ([`places::matrix_at`]).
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
            fresh(transform),
        )
    } {
        (Some(when), Some(t), Some(out)) => {
            let mut then = None;
            if !is_now(when, ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode, t) {
                // SAFETY: the plug-in is in a command, on its thread.
                match unsafe { running() }.and_then(|c| c.frame.as_mut()) {
                    // (Nor is the frame's known.)
                    Some(frame) if frame.ahead => {}
                    Some(frame) => {
                        let t = f64::from(t.value) / f64::from(t.scale.max(1));
                        then = places::matrix_at(frame, when.layer.id, t);
                    }
                    None => crate::gaps::as_now("a moving layer's transform"),
                }
            }
            let Some(m) = then.or(when.layer.to_world) else {
                // SAFETY: as above.
                if let Some(frame) = unsafe { running() }.and_then(|c| c.frame.as_mut()) {
                    frame.tells_of_now();
                }
                if idle::layer(layer).is_some() {
                    eprintln!(
                        "bae-aex-runner: BAE does not give layer transforms in idle time yet"
                    );
                } else {
                    eprintln!(
                        "bae-aex-runner: the layer's transform is not provided ahead of time"
                    );
                }
                return bad();
            };
            // (No zeros below zero, as in AE.)
            out.mat = m.map(|row| row.map(|v| v + 0.0));
            ok()
        }
        _ => bad(),
    }
}

// ---------------------------------------------------------------- effects

/// The call an effect handle is: the effect's own (`None` for another
/// layer's effect).
///
/// # Safety
/// `effect` is a handle the runner gave out; called while the plug-in
/// runs a command.
unsafe fn own_effect<'a>(effect: ae::AEGP_EffectRefH) -> Option<&'a mut Call> {
    // SAFETY: as the caller accepts.
    let other = unsafe { running() }.is_some_and(|c| {
        c.other_effects
            .iter()
            .any(|e| std::ptr::eq(&**e, effect.cast::<OtherEffect>()))
    });
    if other {
        // SAFETY: as the caller accepts; a handle just found.
        let (call, place) = unsafe { (running()?, &*effect.cast::<OtherEffect>()) };
        return is_own(call, place).then_some(call);
    }
    // SAFETY: as the caller accepts: handles that are not other layers'
    // effects are calls (`new_effect_for_effect`).
    (!effect.is_null()).then(|| unsafe { call(effect.cast()) })
}

/// The other effect `effect` is: its layer and its place there.
///
/// # Safety
/// As [`own_effect`].
unsafe fn another_effect(effect: ae::AEGP_EffectRefH) -> Option<(u32, u32)> {
    // SAFETY: as the caller accepts.
    let call = unsafe { running() }?;
    let mut all = call.other_effects.iter();
    let place = all.find(|e| std::ptr::eq(&***e, effect.cast::<OtherEffect>()))?;
    (!is_own(call, place)).then_some((place.layer, place.index))
}

/// Whether the effect at `place` is the one `call` runs: BAE says which it is, or it is
/// the only one of its name on its layer.
fn is_own(call: &Call, place: &OtherEffect) -> bool {
    let Some(frame) = call.frame.as_ref() else {
        return false;
    };
    if let Some(own) = frame.place {
        return frame.when.layer.id == place.layer && own == place.index;
    }
    let Some(name) = frame.names().map(|[match_name, ..]| match_name) else {
        return false;
    };
    let effects = frame.layer_effects(place.layer).unwrap_or(&[]);
    frame.when.layer.id == place.layer
        && effects.get(place.index as usize) == Some(&name)
        && effects.iter().filter(|e| **e == name).count() == 1
}

/// The effects whose keys plug-ins have: match name, name and category. A key is
/// the place here, from 1.
static INSTALLED: Mutex<Vec<[String; 3]>> = Mutex::new(Vec::new());

/// AEGP_GetInstalledKeyFromLayerEffect.
unsafe extern "C" fn installed_key(
    effect: ae::AEGP_EffectRefH,
    key: *mut ae::AEGP_InstalledEffectKey,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(key) };
    // SAFETY: a handle the runner gave out, in a command.
    let names = match unsafe { own_effect(effect) } {
        Some(call) => call.frame.as_ref().and_then(|f| f.names()),
        None => {
            // SAFETY: called in a command.
            unsafe { running() }.and_then(|c| {
                let place = c.other_effects.iter();
                let mut place = place.filter(|e| std::ptr::eq(&***e, effect.cast::<OtherEffect>()));
                let place = place.next()?;
                let effects = effects_on(c, place.layer)?;
                let name = effects.get(place.index as usize)?;
                // (BAE says its match name only.)
                Some([name.clone(), name.clone(), String::new()])
            })
        }
    };
    // SAFETY: the plug-in's out value.
    let (Some(names), Some(out)) = (names, unsafe { fresh(key) }) else {
        return bad();
    };
    let mut all = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
    let at = all.iter().position(|n| n[0] == names[0]);
    let at = at.unwrap_or_else(|| {
        all.push(names);
        all.len() - 1
    });
    *out = at as ae::AEGP_InstalledEffectKey + 1;
    ok()
}

/// AEGP_GetEffectMatchName (`WHICH` 0), AEGP_GetEffectName (1) and
/// AEGP_GetEffectCategory (2) of an installed effect.
unsafe extern "C" fn installed_name<const WHICH: usize>(
    key: ae::AEGP_InstalledEffectKey,
    out: *mut std::ffi::c_char,
) -> ae::A_Err {
    let all = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
    let at = usize::try_from(key).ok().and_then(|k| k.checked_sub(1));
    let (Some(names), false) = (at.and_then(|i| all.get(i)), out.is_null()) else {
        return crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err);
    };
    let most = [
        ae::AEGP_MAX_EFFECT_MATCH_NAME_SIZE,
        ae::AEGP_MAX_EFFECT_NAME_SIZE,
        ae::AEGP_MAX_EFFECT_CATEGORY_NAME_SIZE,
    ][WHICH] as usize;
    let bytes = match WHICH {
        // (A match name is UTF-8, the others the system's text.)
        0 => names[0].clone().into_bytes(),
        _ => crate::host::platform_text_in(&names[WHICH], most),
    };
    let n = bytes.len().min(most - 1);
    // SAFETY: the plug-in's buffer of that size.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr().cast(), out, n);
        *out.add(n) = 0;
    }
    ok()
}

/// AEGP_GetNumInstalledEffects.
unsafe extern "C" fn num_installed(count: *mut ae::A_long) -> ae::A_Err {
    let all = every_installed();
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(count) } {
        Some(out) => {
            *out = all.len() as ae::A_long;
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetNextInstalledEffect: after 0 the first, after the last 0.
unsafe extern "C" fn next_installed(
    key: ae::AEGP_InstalledEffectKey,
    next: *mut ae::AEGP_InstalledEffectKey,
) -> ae::A_Err {
    let all = every_installed();
    let there = usize::try_from(key).is_ok_and(|key| key <= all.len());
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(next) } {
        Some(out) if there => {
            *out = match key as usize == all.len() {
                true => 0,
                false => key + 1,
            };
            ok()
        }
        _ => bad(),
    }
}

/// The effects of the plug-in file served here: BAE may not know them yet.
pub(crate) fn installed_here(effects: &[bae_aex_host::pipl::PluginDescriptor]) {
    let mut all = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
    for e in effects {
        let match_name = e.match_name.as_str();
        if e.kind == bae_aex_host::pipl::PluginKind::Effect
            && all.iter().all(|n| n[0] != match_name)
        {
            all.push([match_name.to_owned(), e.name.clone(), e.category.clone()]);
        }
    }
}

/// [`INSTALLED`] with every effect BAE has; those that have a key keep it.
fn every_installed() -> std::sync::MutexGuard<'static, Vec<[String; 3]>> {
    static ASKED: std::sync::Once = std::sync::Once::new();
    ASKED.call_once(|| {
        let every = crate::general::effects();
        let mut all = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
        let known: std::collections::HashSet<String> = all.iter().map(|n| n[0].clone()).collect();
        all.extend(every.into_iter().filter(|n| !known.contains(&n[0])));
    });
    INSTALLED.lock().unwrap_or_else(|e| e.into_inner())
}

/// AEGP_GetEffectFlags: BAE sends the effects that are on.
unsafe extern "C" fn effect_flags(
    effect: ae::AEGP_EffectRefH,
    flags: *mut ae::AEGP_EffectFlags,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match (effect.is_null(), unsafe { fresh(flags) }) {
        (false, Some(out)) => {
            *out = ae::AEGP_EffectFlags_ACTIVE as ae::AEGP_EffectFlags;
            ok()
        }
        _ => bad(),
    }
}

/// The match names of the effects on layer `id`: of the frame's comp, or, where an effect is
/// only set up, of the one it is set up in.
fn effects_on(call: &Call, id: u32) -> Option<Vec<String>> {
    match &call.frame {
        Some(frame) => frame.layer_effects(id).map(<[String]>::to_vec),
        None => crate::host::tree::effects_on(id),
    }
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
        unsafe { fresh(count) },
    ) else {
        return bad();
    };
    match effects_on(call, when.layer.id).map(|all| all.len()) {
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
        unsafe { fresh(effect) },
    ) else {
        return bad();
    };
    let id = when.layer.id;
    match effects_on(call, id).map(|all| all.len()) {
        Some(n) if (0..n as ae::AEGP_EffectIndex).contains(&index) => {
            let mut handle = Box::new(OtherEffect {
                layer: id,
                index: index as u32,
            });
            *out = (&raw mut *handle).cast();
            call.other_effects.push(handle);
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
    match (effect_ref.is_null(), unsafe { fresh(effect) }) {
        (false, Some(out)) => {
            *out = effect_ref.cast();
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_EffectCallGeneric: what the plug-in says to another effect on its layer, or to
/// itself ([`crate::host::beside`]). Before version 3 of the suite the command was always
/// PF_Cmd_COMPLETELY_GENERAL.
unsafe extern "C" fn effect_call(
    _: ae::AEGP_PluginID,
    effect: ae::AEGP_EffectRefH,
    time: *const ae::A_Time,
    cmd: ae::PF_Cmd,
    extra: *mut c_void,
) -> ae::A_Err {
    // SAFETY: a handle the runner gave out, in a command; the plug-in's time.
    let (caller, time, other) =
        unsafe { (running(), time.as_ref().copied(), another_effect(effect)) };
    let Some(caller) = caller else {
        return bad();
    };
    let frame = caller.frame.as_ref();
    let own = frame.and_then(|f| f.place.map(|place| (f.when.layer.id, place)));
    match (other.or(own), own) {
        (Some((layer, place)), Some((here, _))) if layer == here => {
            // SAFETY: the running call; `extra` is between the two plug-ins.
            unsafe { crate::host::beside::call(caller, place, time, cmd, extra) }
        }
        (Some(_), _) => unsupported(caller, "a call of an effect on another layer"),
        _ => bad(),
    }
}

unsafe extern "C" fn effect_call_v2(
    plugin: ae::AEGP_PluginID,
    effect: ae::AEGP_EffectRefH,
    time: *const ae::A_Time,
    extra: *mut c_void,
) -> ae::A_Err {
    let general = ae::PF_Cmd_COMPLETELY_GENERAL as ae::PF_Cmd;
    // SAFETY: as the plug-in's call.
    unsafe { effect_call(plugin, effect, time, general, extra) }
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
        if let Some(t) = fresh(ty) {
            *t = def.param_type;
        }
        if let Some(v) = fresh(value) {
            *v = def.u;
        }
    }
    ok()
}

static EFFECT_TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The Effect suite at `version`: each function in its slot of that
/// version (AEGP_DisposeEffect is in slot 8 of AEGP_EffectSuite1 and 2, in
/// slot 7 from 3 on).
fn effect_suite(version: i32) -> Option<*const c_void> {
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
    type Flags = unsafe extern "C" fn(ae::AEGP_EffectRefH, *mut ae::AEGP_EffectFlags) -> ae::A_Err;
    type Key =
        unsafe extern "C" fn(ae::AEGP_EffectRefH, *mut ae::AEGP_InstalledEffectKey) -> ae::A_Err;
    type Name =
        unsafe extern "C" fn(ae::AEGP_InstalledEffectKey, *mut std::ffi::c_char) -> ae::A_Err;
    type Message = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_EffectRefH,
        *const ae::A_Time,
        ae::PF_Cmd,
        *mut c_void,
    ) -> ae::A_Err;
    type MessageV2 = unsafe extern "C" fn(
        ae::AEGP_PluginID,
        ae::AEGP_EffectRefH,
        *const ae::A_Time,
        *mut c_void,
    ) -> ae::A_Err;
    let message = match version {
        ..=2 => slot!(effect_call_v2, MessageV2),
        _ => slot!(effect_call, Message),
    };
    by_name(
        ae::kAEGPEffectSuite,
        version,
        &[
            ("AEGP_GetLayerNumEffects", slot!(layer_num_effects, Count)),
            (
                "AEGP_GetLayerEffectByIndex",
                slot!(layer_effect_by_index, ByIndex),
            ),
            (
                "AEGP_GetEffectParamUnionByIndex",
                slot!(effect_param, Param),
            ),
            ("AEGP_EffectCallGeneric", message),
            ("AEGP_DisposeEffect", slot!(dispose_effect, Dispose)),
            ("AEGP_GetEffectFlags", slot!(effect_flags, Flags)),
            (
                "AEGP_GetInstalledKeyFromLayerEffect",
                slot!(installed_key, Key),
            ),
            (
                "AEGP_GetNumInstalledEffects",
                slot!(
                    num_installed,
                    unsafe extern "C" fn(*mut ae::A_long) -> ae::A_Err
                ),
            ),
            (
                "AEGP_GetNextInstalledEffect",
                slot!(
                    next_installed,
                    unsafe extern "C" fn(
                        ae::AEGP_InstalledEffectKey,
                        *mut ae::AEGP_InstalledEffectKey,
                    ) -> ae::A_Err
                ),
            ),
            ("AEGP_GetEffectMatchName", slot!(installed_name::<0>, Name)),
            ("AEGP_GetEffectName", slot!(installed_name::<1>, Name)),
            ("AEGP_GetEffectCategory", slot!(installed_name::<2>, Name)),
        ],
        &EFFECT_TABLES,
    )
}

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
    /// Computed while the plug-in was only asked which layers it renders:
    /// without their pixels. It goes with its last receipt.
    without_layers: bool,
}

impl CachedValue {
    fn is(&self, key: &[ae::A_long; 4]) -> bool {
        self.key == *key && !self.without_layers
    }
}

/// A checked out value.
struct Receipt {
    class: Vec<u8>,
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
    // (AE takes a class twice, and lets it go twice.)
    if classes.iter().any(|c| c.name == name) {
        return ok();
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
        return ok();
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
    let (Some(name), Some(out)) = (unsafe { class_name(class) }, unsafe { fresh(receipt) }) else {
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
        if let Some(i) = c.values.iter().position(|v| v.is(&key)) {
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
    // SAFETY: called while the plug-in runs a command.
    let without_layers = unsafe { running() }
        .and_then(|call| call.frame.as_ref())
        .is_some_and(|frame| !frame.renders_wanted.is_empty());
    let i = match c.values.iter().position(|v| v.is(&key)) {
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
                without_layers,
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
    let (Some(name), Some(out)) = (unsafe { class_name(class) }, unsafe { fresh(receipt) }) else {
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
    match c.values.iter().position(|v| v.is(&key)) {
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
    match unsafe { (receipt.cast::<Receipt>().as_ref(), fresh(value)) } {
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
    if let Some(c) = classes.iter_mut().find(|c| c.name == r.class)
        && let Some(i) = c.values.iter().position(|v| v.value == r.value)
    {
        let v = &mut c.values[i];
        v.held = v.held.saturating_sub(1);
        if v.held == 0 && v.without_layers {
            let (callbacks, value) = (c.callbacks, c.values.remove(i).value);
            drop(classes);
            delete_value(&callbacks, value);
        }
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
    match (preferences::get(&k), default) {
        (Some(v), _) => Some(v),
        (None, Some(d)) => {
            preferences::set(k, d.clone());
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
            preferences::set(k, value);
            ok()
        }
        None => bad(),
    }
}

unsafe extern "C" fn application_blob3(blob: *mut ae::AEGP_PersistentBlobH) -> ae::A_Err {
    // SAFETY: `blob` is the plug-in's out handle.
    match unsafe { fresh(blob) } {
        Some(out) => {
            *out = std::ptr::from_ref(&BLOB).cast_mut().cast();
            ok()
        }
        None => bad(),
    }
}

/// (AE 26.2.1: its last two kinds are there without a blob, others are refused.)
unsafe extern "C" fn application_blob4(
    kind: ae::AEGP_PersistentType,
    blob: *mut ae::AEGP_PersistentBlobH,
) -> ae::A_Err {
    // SAFETY: as in `application_blob3`.
    let e = unsafe { application_blob3(blob) };
    if e != ok() || (0..8).contains(&(kind as i32)) {
        return e;
    }
    // SAFETY: not null, as it said.
    unsafe { *blob = std::ptr::null_mut() };
    if matches!(kind as i32, 8 | 9) {
        ok()
    } else {
        bad()
    }
}

unsafe extern "C" fn key_exists(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    exists: *mut ae::A_Boolean,
) -> ae::A_Err {
    let found = key(section, value_key).map(|k| preferences::get(&k).is_some());
    // SAFETY: `exists` is the plug-in's out value.
    match (found, unsafe { fresh(exists) }) {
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
    if buf.is_null() {
        return bad();
    }
    let v = match (value_or(section, value_key, default.clone()), default) {
        (Some(v), _) if v.len() == n => v,
        // Kept in another size: the default takes its place.
        (Some(_), Some(default)) => {
            set(section, value_key, default.clone());
            default
        }
        // (AE's answer without one.)
        (Some(_), None) => vec![0; n],
        _ => return bad(),
    };
    // SAFETY: `buf` holds `size` bytes.
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), buf.cast::<u8>(), n) };
    ok()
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
        if let Some(a) = fresh(actual) {
            *a = (v.len() + 1) as ae::A_u_long;
        }
        if !buf.is_null() && buf_size > 0 {
            // (One it does not fit into stays empty; `actual` says what it takes.)
            let n = if v.len() < buf_size as usize {
                v.len()
            } else {
                0
            };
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

/// The number kept at `section`/`key`, read from its text with `read`;
/// `default`, as text, when there is none.
///
/// # Safety
/// `out` is null or the plug-in's out value.
unsafe fn get_number<T>(
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    default: Vec<u8>,
    out: *mut T,
    read: impl FnOnce(&str) -> T,
) -> ae::A_Err {
    // SAFETY: the caller guarantees `out`.
    match (value_or(section, value_key, Some(default)), unsafe {
        out.as_mut()
    }) {
        (Some(v), Some(out)) => {
            *out = read(&String::from_utf8_lossy(&v));
            ok()
        }
        _ => bad(),
    }
}

/// The whole number `text` begins with (C's `strtol`, base 10).
fn leading_long(text: &str) -> ae::A_long {
    let text = text.trim_start();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let v = digits[..end].parse::<i64>().unwrap_or(0);
    let v = if text.starts_with('-') { -v } else { v };
    v.clamp(ae::A_long::MIN.into(), ae::A_long::MAX.into()) as ae::A_long
}

/// The number `text` begins with (C's `strtod`, which knows `0x1F`).
fn leading_float(text: &str) -> f64 {
    let text = text.trim_start();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        let end = hex
            .find(|c: char| !c.is_ascii_hexdigit())
            .unwrap_or(hex.len());
        return u64::from_str_radix(&hex[..end], 16).map_or(0.0, |v| v as f64);
    }
    let may = |c: char| c.is_ascii_digit() || "+-.eE".contains(c);
    let end = text.find(|c| !may(c)).unwrap_or(text.len());
    (0..=end)
        .rev()
        .find_map(|end| text[..end].parse().ok())
        .unwrap_or(0.0)
}

fn float_text(v: f64) -> Vec<u8> {
    format!("{v:.6}").into_bytes()
}

unsafe extern "C" fn get_long(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    default: ae::A_long,
    out: *mut ae::A_long,
) -> ae::A_Err {
    let default = default.to_string().into_bytes();
    // SAFETY: `out` is the plug-in's out value.
    unsafe { get_number(section, value_key, default, out, leading_long) }
}

unsafe extern "C" fn get_fp_long(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    default: ae::A_FpLong,
    out: *mut ae::A_FpLong,
) -> ae::A_Err {
    // SAFETY: as in `get_long`.
    unsafe { get_number(section, value_key, float_text(default), out, leading_float) }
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
    if data.is_null() && size > 0 {
        return bad();
    }
    // SAFETY: `data` holds `size` bytes. (A handle of nothing has no address.)
    let v = unsafe { crate::host::bytes_at(data, size as usize) }.to_vec();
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
    set(section, value_key, v.to_string().into_bytes())
}

unsafe extern "C" fn set_fp_long(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    value_key: *const std::ffi::c_char,
    v: ae::A_FpLong,
) -> ae::A_Err {
    set(section, value_key, float_text(v))
}

/// AEGP_GetNumKeys: how many the section has.
unsafe extern "C" fn num_keys(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    count: *mut ae::A_long,
) -> ae::A_Err {
    // SAFETY: `count` is the plug-in's out value.
    match (keys(section), unsafe { fresh(count) }) {
        (Some(keys), Some(out)) => {
            *out = keys.len() as ae::A_long;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetValueKeyByIndex: the section's keys by name.
unsafe extern "C" fn key_by_index(
    _: ae::AEGP_PersistentBlobH,
    section: *const std::ffi::c_char,
    index: ae::A_long,
    size: ae::A_long,
    name: *mut std::ffi::c_char,
) -> ae::A_Err {
    let key = keys(section).and_then(|keys| keys.into_iter().nth(usize::try_from(index).ok()?));
    match key {
        // SAFETY: `name` holds `size` bytes.
        Some(key) => unsafe { give_key(&key, size, name) },
        None => bad(),
    }
}

/// Writes `key` to the plug-in's `name`, cut to its `size` bytes.
///
/// # Safety
/// `name` is null or has them.
unsafe fn give_key(key: &[u8], size: ae::A_long, name: *mut std::ffi::c_char) -> ae::A_Err {
    if name.is_null() || size <= 0 {
        return bad();
    }
    let n = key.len().min(size as usize - 1);
    // SAFETY: as the caller accepts.
    unsafe {
        std::ptr::copy_nonoverlapping(key.as_ptr(), name.cast::<u8>(), n);
        *name.add(n) = 0;
    }
    ok()
}

fn keys(section: *const std::ffi::c_char) -> Option<Vec<Vec<u8>>> {
    let (section, _) = key(section, c"".as_ptr())?;
    Some(preferences::keys(&section))
}

/// AEGP_GetNumSections.
unsafe extern "C" fn num_sections(_: Blob, count: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(count) } {
        Some(out) => {
            *out = preferences::sections().len() as ae::A_long;
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetSectionKeyByIndex: the sections by name. As in AE one before the first is the
/// first, and a name that does not fit is not given.
unsafe extern "C" fn section_by_index(
    _: Blob,
    index: ae::A_long,
    size: ae::A_long,
    name: *mut std::ffi::c_char,
) -> ae::A_Err {
    let all = preferences::sections();
    match all.get(index.max(0) as usize) {
        // SAFETY: the plug-in's buffer of `size` bytes.
        Some(section) if section.len() < size.max(0) as usize => unsafe {
            give_key(section, size, name)
        },
        // (AE's number for it has no name.)
        _ => crate::gaps::refused(ae::A_Err_RESERVED_10 as ae::A_Err),
    }
}

/// AEGP_GetDataHandle: the bytes at `section`/`key` in a handle of their own; `default`'s are
/// kept there first when there are none, or as in AE nothing, which is no handle then.
unsafe extern "C" fn get_data_handle(
    _: ae::AEGP_PluginID,
    _: Blob,
    section: Text,
    value_key: Text,
    default: ae::AEGP_MemHandle,
    out: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value and handle.
    let (Some(out), default) = (unsafe { (fresh(out), script::bytes_of(default)) }) else {
        return bad();
    };
    match value_or(section, value_key, default.or_else(|| Some(Vec::new()))) {
        Some(v) if !v.is_empty() => {
            *out = script::new_block(v);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_SetDataHandle: the handle stays the plug-in's.
unsafe extern "C" fn set_data_handle(
    _: Blob,
    section: Text,
    value_key: Text,
    value: ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: the plug-in's handle.
    match unsafe { script::bytes_of(value) } {
        Some(v) => set(section, value_key, v),
        None => bad(),
    }
}

/// AEGP_GetPrefsDirectory: a folder of BAE's, not AE's.
unsafe extern "C" fn preferences_folder(out: *mut ae::AEGP_MemHandle) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match (preferences::folder(), unsafe { fresh(out) }) {
        (Some(folder), Some(out)) => {
            // (No separator at its end, as in AE.)
            *out = script::utf16_handle(&folder.display().to_string());
            ok()
        }
        _ => bad(),
    }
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
            preferences::remove(&k);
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
type NumKeys = unsafe extern "C" fn(Blob, Text, *mut ae::A_long) -> ae::A_Err;
type NumSections = unsafe extern "C" fn(Blob, *mut ae::A_long) -> ae::A_Err;
type SectionByIndex =
    unsafe extern "C" fn(Blob, ae::A_long, ae::A_long, *mut std::ffi::c_char) -> ae::A_Err;
type GetHandle = unsafe extern "C" fn(
    ae::AEGP_PluginID,
    Blob,
    Text,
    Text,
    ae::AEGP_MemHandle,
    *mut ae::AEGP_MemHandle,
) -> ae::A_Err;
type SetHandle = unsafe extern "C" fn(Blob, Text, Text, ae::AEGP_MemHandle) -> ae::A_Err;
type Folder = unsafe extern "C" fn(*mut ae::AEGP_MemHandle) -> ae::A_Err;
type KeyByIndex =
    unsafe extern "C" fn(Blob, Text, ae::A_long, ae::A_long, *mut std::ffi::c_char) -> ae::A_Err;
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
                (1, slot!(num_sections, NumSections)),
                (2, slot!(section_by_index, SectionByIndex)),
                (6, slot!(get_data_handle, GetHandle)),
                (13, slot!(set_data_handle, SetHandle)),
                (21, slot!(preferences_folder, Folder)),
                (3, slot!(key_exists, Exists)),
                (4, slot!(num_keys, NumKeys)),
                (5, slot!(key_by_index, KeyByIndex)),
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
                (1, slot!(num_sections, NumSections)),
                (2, slot!(section_by_index, SectionByIndex)),
                (6, slot!(get_data_handle, GetHandle)),
                (11, slot!(set_data_handle, SetHandle)),
                (3, slot!(key_exists, Exists)),
                (4, slot!(num_keys, NumKeys)),
                (5, slot!(key_by_index, KeyByIndex)),
                (7, slot!(get_data, GetData)),
                (8, slot!(get_string, GetString)),
                (9, slot!(get_long, GetLong)),
                (10, slot!(get_fp_long, GetFp)),
                (12, slot!(set_data, SetData)),
                (13, slot!(set_string, SetString)),
                (14, slot!(set_long, SetLong)),
                (15, slot!(set_fp_long, SetFp)),
                (16, slot!(delete_entry, Delete)),
                (17, slot!(preferences_folder, Folder)),
            ],
        )
    });

// ---------------------------------------------------------------- utility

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

/// AEGP_RegisterWithAEGP: another number each time.
unsafe extern "C" fn register_with_aegp(
    refcon: ae::AEGP_GlobalRefcon,
    _: *const std::ffi::c_char,
    id: *mut ae::AEGP_PluginID,
) -> ae::A_Err {
    // SAFETY: `id` is the plug-in's out value.
    match unsafe { fresh(id) } {
        Some(out) => {
            *out = crate::general::number_effect(refcon as usize);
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

type StartQuiet = unsafe extern "C" fn(*mut ae::AEGP_ErrReportState) -> ae::A_Err;
type EndQuiet = unsafe extern "C" fn(ae::A_Boolean, *mut ae::AEGP_ErrReportState) -> ae::A_Err;
type StartUndo = unsafe extern "C" fn(*const std::ffi::c_char) -> ae::A_Err;
type Register = unsafe extern "C" fn(
    ae::AEGP_GlobalRefcon,
    *const std::ffi::c_char,
    *mut ae::AEGP_PluginID,
) -> ae::A_Err;

static UTILITY_TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The Utility suite at `version`: each function in its slot of that
/// version (AEGP_UtilitySuite1 to 6 move them).
/// AEGP_GetDriverPluginInitFuncVersion (1.9) and
/// AEGP_GetDriverImplementationVersion (126.2): AE 26.2.1's.
unsafe extern "C" fn driver_version<const MAJOR: i16, const MINOR: i16>(
    major: *mut ae::A_short,
    minor: *mut ae::A_short,
) -> ae::A_Err {
    // SAFETY: the plug-in's out values.
    match unsafe { (major.as_mut(), minor.as_mut()) } {
        (Some(major), Some(minor)) => {
            (*major, *minor) = (MAJOR, MINOR);
            ok()
        }
        _ => bad(),
    }
}

fn utility_suite(version: i32) -> Option<*const c_void> {
    type Version = unsafe extern "C" fn(*mut ae::A_short, *mut ae::A_short) -> ae::A_Err;
    let mut given = application::given();
    given.extend([
        #[cfg(windows)]
        (
            "AEGP_GetMainHWND",
            slot!(
                crate::host::dialog::main_hwnd,
                unsafe extern "C" fn(*mut c_void) -> ae::A_Err
            ),
        ),
        (
            "AEGP_StartQuietErrors",
            slot!(start_quiet_errors, StartQuiet),
        ),
        ("AEGP_EndQuietErrors", slot!(end_quiet_errors, EndQuiet)),
        ("AEGP_StartUndoGroup", slot!(start_undo_group, StartUndo)),
        (
            "AEGP_EndUndoGroup",
            slot!(end_undo_group, unsafe extern "C" fn() -> ae::A_Err),
        ),
        ("AEGP_RegisterWithAEGP", slot!(register_with_aegp, Register)),
        (
            "AEGP_GetDriverPluginInitFuncVersion",
            slot!(driver_version::<1, 9>, Version),
        ),
        (
            "AEGP_GetDriverImplementationVersion",
            slot!(driver_version::<126, 2>, Version),
        ),
        (
            "AEGP_ExecuteScript",
            slot!(script::execute_script, ExecuteScript),
        ),
        (
            "AEGP_GetPluginPaths",
            slot!(
                register::plugin_paths,
                unsafe extern "C" fn(
                    ae::AEGP_PluginID,
                    ae::AEGP_GetPathTypes,
                    *mut ae::AEGP_MemHandle,
                ) -> ae::A_Err
            ),
        ),
        (
            "AEGP_GetPluginPlatformRef",
            slot!(
                register::platform_ref,
                unsafe extern "C" fn(ae::AEGP_PluginID, *mut *mut c_void) -> ae::A_Err
            ),
        ),
        (
            "AEGP_GetSuppressInteractiveUI",
            slot!(
                register::no_windows,
                unsafe extern "C" fn(*mut ae::A_Boolean) -> ae::A_Err
            ),
        ),
    ]);
    by_name(ae::kAEGPUtilitySuite, version, &given, &UTILITY_TABLES)
}

// ---------------------------------------------------------------- application

/// BAE's interface now, for plug-ins that draw their own controls.
static INTERFACE: Mutex<Interface> = Mutex::new(Interface::DARK);

/// BAE's interface looks like this from now on.
pub(crate) fn set_interface(colors: Interface) {
    *INTERFACE.lock().unwrap_or_else(|e| e.into_inner()) = colors;
}

fn sixteen([red, green, blue]: [u8; 3]) -> ae::PF_App_Color {
    let [red, green, blue] = [red, green, blue].map(|v| u16::from(v) * 0x101);
    ae::PF_App_Color { red, green, blue }
}

/// What AE 26.2.1's dark interface answers for kinds 0 to 80 (red, green, blue).
#[rustfmt::skip]
const DARK: [u32; 81] = [
    0x1d_1d_1d, 0x1d_1d_1d, 0xb0_b0_b0, 0x1d_1d_1d, 0x1d_1d_1d, 0xb0_b0_b0, 0xff_ff_ff, 0x1d_1d_1d,
    0x6a_6a_6a, 0xd0_d0_d0, 0x1d_1d_1d, 0x1d_1d_1d, 0x1d_1d_1d, 0x6a_6a_6a, 0x1d_1d_1d, 0x30_30_30,
    0xff_ff_ff, 0x1d_1d_1d, 0x1d_1d_1d, 0x1d_1d_1d, 0x6a_6a_6a, 0x1d_1d_1d, 0x1d_1d_1d, 0x6a_6a_6a,
    0x1d_1d_1d, 0x1d_1d_1d, 0x6a_6a_6a, 0x6a_6a_6a, 0x1d_1d_1d, 0x30_30_30, 0x6a_6a_6a, 0x1d_1d_1d,
    0x1d_1d_1d, 0x1d_1d_1d, 0x1d_1d_1d, 0x1d_1d_1d, 0x30_30_30, 0x6a_6a_6a, 0x1d_1d_1d, 0x1d_1d_1d,
    0x1d_1d_1d, 0x1d_1d_1d, 0x00_00_00, 0x4c_4c_4c, 0x24_24_24, 0x3d_00_0f, 0xff_ff_00, 0x00_38_00,
    0x4d_4d_4d, 0x40_96_f3, 0xfc_00_00, 0x10_c0_20, 0x10_20_c0, 0xf1_c2_0a, 0x8e_8e_8e, 0x40_96_f3,
    0x6a_6a_6a, 0x66_66_66, 0xb5_38_38, 0xe4_d8_4c, 0xa9_cb_c7, 0xe5_bc_c9, 0xa9_a9_ca, 0xe7_c1_9e,
    0xb3_c7_b3, 0x67_7d_e0, 0x4a_a4_4c, 0x8e_2c_9a, 0xe8_92_0d, 0x7f_45_2a, 0xf4_6d_d6, 0x3d_a2_a5,
    0xa8_96_77, 0x1e_40_1e, 0x7c_b5_81, 0x1d_1d_1d, 0x1d_1d_1d, 0x5e_aa_f7, 0xcc_29_29, 0x00_00_00,
    0xff_ff_ff,
];

/// The interface's colour of kind `kind`: AE's own while BAE looks like it, else (a
/// skin) what is nearest to it in BAE.
fn color_of(kind: ae::PF_App_ColorType) -> ae::PF_App_Color {
    let ui = *INTERFACE.lock().unwrap_or_else(|e| e.into_inner());
    let dark = usize::try_from(kind).ok().and_then(|kind| DARK.get(kind));
    if let Some(color) = dark.filter(|_| ui == Interface::DARK) {
        let [_, red, green, blue] = color.to_be_bytes();
        return sixteen([red, green, blue]);
    }
    let is = |kinds: &[u32]| kinds.iter().any(|k| *k as ae::PF_App_ColorType == kind);
    let rgb = if is(&[
        ae::PF_App_Color_TEXT as u32,
        ae::PF_App_Color_BUTTON_TEXT as u32,
        ae::PF_App_Color_BUTTON_PRESSED_TEXT as u32,
        ae::PF_App_Color_DARK_CAPTION_TEXT as u32,
        ae::PF_App_Color_TEXT_ON_LIGHTER_BG as u32,
    ]) {
        ui.text
    } else if is(&[
        ae::PF_App_Color_TEXT_DISABLED as u32,
        ae::PF_App_Color_BUTTON_TEXT_DISABLED as u32,
        ae::PF_App_Color_BUTTON_PRESSED_TEXT_DISABLED as u32,
        ae::PF_App_Color_HOT_TEXT_DISABLED as u32,
    ]) {
        ui.disabled
    } else if is(&[
        ae::PF_App_Color_HOT_TEXT as u32,
        ae::PF_App_Color_HOT_TEXT_PRESSED as u32,
        ae::PF_App_Color_TLW_NEEDLE_CURRENT_TIME as u32,
    ]) {
        ui.accent
    } else if is(&[
        ae::PF_App_Color_FRAME as u32,
        ae::PF_App_Color_LIGHT_TINGE as u32,
        ae::PF_App_Color_HILITE as u32,
        ae::PF_App_Color_BUTTON_FRAME as u32,
        ae::PF_App_Color_BUTTON_LIGHT_TINGE as u32,
        ae::PF_App_Color_BUTTON_HILITE as u32,
        ae::PF_App_Color_BUTTON_PRESSED_FRAME as u32,
        ae::PF_App_Color_BUTTON_PRESSED_LIGHT_TINGE as u32,
        ae::PF_App_Color_BUTTON_PRESSED_HILITE as u32,
        ae::PF_App_Color_BUTTON_PRESSED_FILL as u32,
    ]) {
        ui.frame
    } else if is(&[
        ae::PF_App_Color_BUTTON_FILL as u32,
        ae::PF_App_Color_FILL_LIGHT as u32,
    ]) {
        ui.button
    } else if is(&[
        ae::PF_App_Color_DARK_TINGE as u32,
        ae::PF_App_Color_SHADOW as u32,
        ae::PF_App_Color_BUTTON_DARK_TINGE as u32,
        ae::PF_App_Color_BUTTON_SHADOW as u32,
        ae::PF_App_Color_BUTTON_PRESSED_DARK_TINGE as u32,
        ae::PF_App_Color_BUTTON_PRESSED_SHADOW as u32,
        ae::PF_App_Color_LIST_BOX_FILL as u32,
        ae::PF_App_Color_DARK_CAPTION_FILL as u32,
    ]) {
        ui.field
    } else if is(&[
        ae::PF_App_Color_WHITE as u32,
        ae::PF_App_Color_PURE_WHITE as u32,
    ]) {
        [255; 3]
    } else if is(&[
        ae::PF_App_Color_BLACK as u32,
        ae::PF_App_Color_PURE_BLACK as u32,
    ]) {
        [0; 3]
    } else if is(&[ae::PF_App_Color_RED as u32]) {
        [255, 0, 0]
    } else if is(&[
        ae::PF_App_Color_YELLOW as u32,
        ae::PF_App_Color_HOT_TEXT_WARNING as u32,
    ]) {
        [255, 255, 0]
    } else if is(&[ae::PF_App_Color_GREEN as u32]) {
        [0, 255, 0]
    } else if is(&[ae::PF_App_Color_CYAN as u32]) {
        [0, 255, 255]
    } else if is(&[ae::PF_App_Color_GRAY as u32])
        || (ae::PF_App_Color_LABEL_0 as ae::PF_App_ColorType
            ..=ae::PF_App_Color_LABEL_16 as ae::PF_App_ColorType)
            .contains(&kind)
    {
        [128; 3]
    } else {
        // Fills, and what has no place of its own in BAE.
        ui.panel
    };
    sixteen(rgb)
}

unsafe extern "C" fn app_bg_color(color: *mut ae::PF_App_Color) -> ae::PF_Err {
    let panel = ae::PF_App_Color_PANEL_BACKGROUND as ae::PF_App_ColorType;
    // SAFETY: `color` is the plug-in's out value.
    unsafe { app_color(panel, color) }
}

unsafe extern "C" fn app_color(
    kind: ae::PF_App_ColorType,
    color: *mut ae::PF_App_Color,
) -> ae::PF_Err {
    // SAFETY: `color` is the plug-in's out value.
    match unsafe { fresh(color) } {
        Some(out) => {
            *out = color_of(kind);
            ok()
        }
        None => bad(),
    }
}

/// PF_GetPersonalInfo: no user name, organisation or serial number.
unsafe extern "C" fn personal_info(info: *mut ae::PF_AppPersonalTextInfo) -> ae::PF_Err {
    // SAFETY: `info` is the plug-in's out value.
    match unsafe { fresh(info) } {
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
    match unsafe { fresh(engine) } {
        Some(out) => {
            *out = 0;
            ok()
        }
        None => bad(),
    }
}

/// PF_AppColorPickerDialog: the user picks a colour in BAE.
unsafe extern "C" fn pick_color(
    title: *const std::ffi::c_char,
    sample: *const ae::PF_PixelFloat,
    _to_monitor: ae::PF_Boolean,
    new: *mut ae::PF_PixelFloat,
) -> ae::PF_Err {
    let title = crate::host::c_str(title);
    // SAFETY: the plug-in's colours; both may be the same one.
    let Some(from) = unsafe { sample.as_ref() }.copied() else {
        return bad();
    };
    if new.is_null() {
        return bad();
    }
    let asked = crate::host::dialog::pick(&title, [from.red, from.green, from.blue, from.alpha]);
    let Some([red, green, blue, alpha]) = asked else {
        return ae::PF_Interrupt_CANCEL as ae::PF_Err;
    };
    let picked = ae::PF_PixelFloat {
        alpha,
        red,
        green,
        blue,
    };
    // SAFETY: not null.
    unsafe { new.write(picked) };
    ok()
}

/// PF_InvalidateRect: BAE draws a control again after every event anyway, but
/// for one that only says where the pointer is.
unsafe extern "C" fn invalidate(_: ae::PF_ContextH, _: *const ae::PF_Rect) -> ae::PF_Err {
    crate::host::events::invalidate();
    ok()
}

unsafe extern "C" fn set_cursor(to: ae::PF_CursorType) -> ae::PF_Err {
    crate::host::events::set_cursor(to);
    ok()
}

/// PF_GetMouse: where it was at the event that is going on.
unsafe extern "C" fn mouse(out: *mut ae::PF_Point) -> ae::PF_Err {
    let Some(at) = crate::host::dialog::pointer().filter(|_| !out.is_null()) else {
        return bad();
    };
    // SAFETY: the plug-in's out pointer.
    unsafe { out.write(at) };
    ok()
}

unsafe extern "C" fn local_to_global(
    local: *const ae::PF_Point,
    global: *mut ae::PF_Point,
) -> ae::PF_Err {
    // SAFETY: the plug-in's points.
    match unsafe { local.as_ref() } {
        Some(at) if !global.is_null() => {
            // SAFETY: not null.
            unsafe { global.write(*at) };
            ok()
        }
        _ => bad(),
    }
}

static APP_TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The PF AE App suite at `version` (PFAppSuite4 to 6; their versions are
/// 6, 7 and 1): each function in its slot of that version.
fn app_suite(version: i32) -> Option<*const c_void> {
    type Bg = unsafe extern "C" fn(*mut ae::PF_App_Color) -> ae::PF_Err;
    type Color = unsafe extern "C" fn(ae::PF_App_ColorType, *mut ae::PF_App_Color) -> ae::PF_Err;
    type Language = unsafe extern "C" fn(*mut std::ffi::c_char) -> ae::PF_Err;
    type Personal = unsafe extern "C" fn(*mut ae::PF_AppPersonalTextInfo) -> ae::PF_Err;
    type Engine = unsafe extern "C" fn(*mut ae::PF_Boolean) -> ae::PF_Err;
    type Pick = unsafe extern "C" fn(
        *const std::ffi::c_char,
        *const ae::PF_PixelFloat,
        ae::PF_Boolean,
        *mut ae::PF_PixelFloat,
    ) -> ae::PF_Err;
    type Invalidate = unsafe extern "C" fn(ae::PF_ContextH, *const ae::PF_Rect) -> ae::PF_Err;
    type Cursor = unsafe extern "C" fn(ae::PF_CursorType) -> ae::PF_Err;
    type Mouse = unsafe extern "C" fn(*mut ae::PF_Point) -> ae::PF_Err;
    type ToGlobal = unsafe extern "C" fn(*const ae::PF_Point, *mut ae::PF_Point) -> ae::PF_Err;
    type Font = unsafe extern "C" fn(
        ae::PF_FontStyleSheet,
        *mut ae::PF_FontName,
        *mut ae::A_short,
        *mut ae::A_short,
        *mut ae::A_short,
    ) -> ae::PF_Err;
    type NewProgress = unsafe extern "C" fn(
        *const ae::A_UTF16Char,
        *const ae::A_UTF16Char,
        ae::PF_Boolean,
        *mut ae::PF_AppProgressDialogP,
    ) -> ae::PF_Err;
    type Update =
        unsafe extern "C" fn(ae::PF_AppProgressDialogP, ae::A_long, ae::A_long) -> ae::PF_Err;
    type EndProgress = unsafe extern "C" fn(ae::PF_AppProgressDialogP) -> ae::PF_Err;
    by_name(
        ae::kPFAppSuite,
        version,
        &[
            ("PF_AppGetBgColor", slot!(app_bg_color, Bg)),
            ("PF_AppGetColor", slot!(app_color, Color)),
            ("PF_AppGetLanguage", slot!(app_language, Language)),
            ("PF_GetPersonalInfo", slot!(personal_info, Personal)),
            ("PF_IsRenderEngine", slot!(is_render_engine, Engine)),
            ("PF_AppColorPickerDialog", slot!(pick_color, Pick)),
            ("PF_InvalidateRect", slot!(invalidate, Invalidate)),
            ("PF_SetCursor", slot!(set_cursor, Cursor)),
            ("PF_GetMouse", slot!(mouse, Mouse)),
            ("PF_ConvertLocalToGlobal", slot!(local_to_global, ToGlobal)),
            ("PF_GetFontStyleSheet", slot!(dialogs::font, Font)),
            (
                "PF_CreateNewAppProgressDialog",
                slot!(dialogs::new_progress, NewProgress),
            ),
            (
                "PF_AppProgressDialogUpdate",
                slot!(dialogs::update_progress, Update),
            ),
            (
                "PF_DisposeAppProgressDialog",
                slot!(dialogs::end_progress, EndProgress),
            ),
        ],
        &APP_TABLES,
    )
}

/// PF_AppGetLanguage: BAE's plug-ins speak English (BAE keeps its own
/// writing for what a plug-in shows), as AE in English says `en_US`.
unsafe extern "C" fn app_language(tag: *mut std::ffi::c_char) -> ae::PF_Err {
    if tag.is_null() {
        return bad();
    }
    let en = b"en_US\0";
    // SAFETY: the plug-in's buffer of PF_APP_LANG_TAG_SIZE (6) bytes.
    unsafe { std::ptr::copy_nonoverlapping(en.as_ptr().cast(), tag, en.len()) };
    ae::PF_Err_NONE as ae::PF_Err
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_aex_host::ipc::{FrameTime, IDENTITY, LayerInfo};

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
                draft: false,
                pixel_aspect: 1.0,
                duration: 5.0,
                adjustment: false,
                three_d: false,
                solid: false,
                bounds: [0.0, 0.0, 64.0, 64.0],
                comp_background: [0.0, 0.0, 0.0],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
            asked: None,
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

        // Played backwards from 3 s, as AE 26.2.1 says of one 4 s long: it
        // begins at the end, a moment (1/3000 s) before, and lasts -4 s of comp.
        when.at.scale = 384_000;
        let l = &mut when.layer;
        (l.start, l.in_point, l.out_point, l.stretch) = (3.0, -1.0, 3.0, -1.0);
        assert_eq!(ask(layer_in_point, layer_time), (0, 384_000));
        assert_eq!(ask(layer_duration, layer_time), (4 * 384_000, 384_000));
        assert_eq!(ask(layer_in_point, comp_time), (1_151_872, 384_000));
        assert_eq!(ask(layer_duration, comp_time), (-4 * 384_000, 384_000));
        let (now, mut comp) = (
            ae::A_Time {
                value: 998_265,
                scale: 384_000,
            },
            ae::A_Time { value: 0, scale: 1 },
        );
        // SAFETY: a live layer and times.
        unsafe { layer_to_comp_time(layer, &now, &mut comp) };
        assert_eq!((comp.value, comp.scale), (153_607, 384_000));
    }

    /// What masks cover: their paths, whatever they do with it.
    #[test]
    fn masked_bounds_are_the_paths() {
        let mask = |vertices: Vec<[f64; 6]>| bae_aex_host::ipc::MaskPath {
            id: 1,
            name: String::new(),
            closed: true,
            inverted: false,
            mode: ae::PF_MaskMode_ADD as u8,
            vertices,
            opacity: 100.0,
            feather: [10.0, 6.0],
            expansion: 4.0,
            linear_falloff: false,
            feathers: Vec::new(),
        };
        let square = |x: f64| {
            let at = |x: f64, y: f64| [x, y, 0.0, 0.0, 0.0, 0.0];
            vec![
                at(x, 10.0),
                at(x + 100.0, 10.0),
                at(x + 100.0, 80.0),
                at(x, 80.0),
            ]
        };
        assert_eq!(masks_bounds(&[]), None);
        let all = masks_bounds(&[mask(square(20.0)), mask(square(40.0)), mask(square(60.0))]);
        assert_eq!(all, Some([20.0, 10.0, 160.0, 80.0]));
        // Half a circle to the right of x = 50: as far as its tangents.
        let arc = mask(vec![
            [50.0, 10.0, 0.0, 0.0, 30.0, 0.0],
            [50.0, 90.0, 30.0, 0.0, 0.0, 0.0],
        ]);
        assert_eq!(masks_bounds(&[arc]), Some([50.0, 10.0, 80.0, 90.0]));
        let mut inverted = mask(square(20.0));
        inverted.inverted = true;
        assert_eq!(masks_bounds(&[mask(square(40.0)), inverted]), None);
    }

    /// Every version of the Effect, Utility and App suites has BAE's
    /// functions in that version's slots: AEGP_DisposeEffect moved from
    /// slot 8 to 7 in AEGP_EffectSuite3; the App suite's versions are 6, 7
    /// and 1. A stub in the slot would answer 515.
    #[test]
    fn every_version_has_the_functions_in_its_slots() {
        type Dispose = unsafe extern "C" fn(ae::AEGP_EffectRefH) -> ae::A_Err;
        type Quiet = unsafe extern "C" fn(*mut ae::AEGP_ErrReportState) -> ae::A_Err;
        type Engine = unsafe extern "C" fn(*mut ae::PF_Boolean) -> ae::PF_Err;
        type Language = unsafe extern "C" fn(*mut std::ffi::c_char) -> ae::PF_Err;
        // SAFETY: each slot holds the named function, called with valid
        // arguments.
        unsafe {
            for v in 1..=5 {
                let dispose: Dispose =
                    std::mem::transmute(function(ae::kAEGPEffectSuite, v, "AEGP_DisposeEffect"));
                assert_eq!(dispose(std::ptr::null_mut()), 0, "AEGP_EffectSuite v{v}");
            }
            for v in [3, 5, 7, 10, 11, 13] {
                let quiet: Quiet = std::mem::transmute(function(
                    ae::kAEGPUtilitySuite,
                    v,
                    "AEGP_StartQuietErrors",
                ));
                assert_eq!(quiet(std::ptr::null_mut()), 0, "AEGP Utility Suite v{v}");
            }
            for v in [6, 7, 1] {
                let engine: Engine =
                    std::mem::transmute(function(ae::kPFAppSuite, v, "PF_IsRenderEngine"));
                let mut is = 9;
                assert_eq!(engine(&mut is), 0, "PF AE App Suite v{v}");
                assert_eq!(is, 0);
            }
            for v in [7, 1] {
                let language: Language =
                    std::mem::transmute(function(ae::kPFAppSuite, v, "PF_AppGetLanguage"));
                let mut tag = [0 as std::ffi::c_char; 6];
                assert_eq!(language(tag.as_mut_ptr()), 0);
                assert_eq!(std::ffi::CStr::from_ptr(tag.as_ptr()), c"en_US");
            }
        }
    }

    /// A stub's log line names the function in its slot of the versions
    /// the plug-in got; a missing suite's says which versions the SDK has.
    #[test]
    fn gaps_are_named() {
        assert!(suite(ae::kAEGPLightSuite, ae::kAEGPLightSuiteVersion3 as i32).is_some());
        assert_eq!(slot_names(ae::kAEGPLightSuite, 2), " (AEGP_GetLightSource)");
        assert_eq!(slot_names(ae::kAEGPLightSuite, 40), "");
        assert_eq!(sdk_versions(ae::kPFWorldSuite, 1), "");
        assert_eq!(
            sdk_versions(ae::kPFWorldSuite, 3),
            " (BAE knows versions 1, 2)"
        );
        assert_eq!(
            sdk_versions(b"PF AE Private Effect Suite\0", 3),
            " (not a suite BAE knows)"
        );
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

    /// What a function refuses leaves no handle behind, whatever was there: a plug-in
    /// that does not look at the error would go on with it.
    #[test]
    fn a_refused_call_gives_no_handle() {
        const WAS: usize = 0x5555_5555_5555_5555;
        // As large as a handle, and none.
        let numbers = ["Time", "Duration", "FpLong", "Shutter", "StreamProperties"];
        let (stubs, mut left, mut asked) = (stubs(), Vec::new(), 0);
        for suite in crate::suite_table::SUITES {
            // (Its functions take the running command, never null.)
            if suite.name == ae::kAEGPPFInterfaceSuite || !is_stubbed(suite.name) {
                continue;
            }
            for &f in suite.fns {
                let f = &crate::suite_table::FUNS[usize::from(f)];
                let at = |o: &Out| usize::from(if cfg!(windows) { o.win } else { o.mac });
                let handles = f.outs.iter().filter(|o| o.size == size_of::<usize>());
                let outs: Vec<usize> = handles.map(at).filter(|at| *at < 8).collect();
                let gives = f.name.starts_with("AEGP_Get") || f.name.starts_with("AEGP_New");
                if !gives || outs.is_empty() || numbers.iter().any(|n| f.name.contains(n)) {
                    continue;
                }
                let call = function(suite.name, suite.version, f.name);
                if stubs.contains(&(call as *const () as usize)) {
                    continue;
                }
                let (mut places, mut args) = ([WAS; 8], [0usize; 8]);
                for at in &outs {
                    args[*at] = &raw mut places[*at] as usize;
                }
                let [a, b, c, d, e, g, h, i] = args;
                // SAFETY: a function of the suite with null for all it takes and
                // room for what it gives.
                let error = unsafe { call(a, b, c, d, e, g, h, i) };
                asked += 1;
                if error != 0 && outs.iter().any(|at| places[*at] == WAS) {
                    left.push(format!("{} v{}", f.name, suite.version));
                }
            }
        }
        assert!(asked > 100, "{asked}");
        assert!(left.is_empty(), "leave what was there: {left:#?}");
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

    /// AE says when the effect's time is in the comp when it is just being added too.
    #[test]
    fn sequence_setup_knows_the_time_in_the_comp() {
        let mut call = Call::default();
        let mut time = ae::A_Time {
            value: -7,
            scale: 7,
        };
        // SAFETY: the call and the output live throughout the queries.
        unsafe {
            let effect = (&raw mut call).cast();
            assert_ne!(effect_to_comp_time(effect, 0, 25, &mut time), ok());
            let mut when = query_layer();
            (when.layer.start, when.layer.stretch) = (0.4, 1.0);
            when.at.scale = 25600;
            call.setup_layer = Some(when);
            // (What AE 26.2.1 says of a layer that starts at 0.4 s.)
            for (t, scale, says) in [(0, 25, 10240), (12, 25, 22528), (1, 1, 35840)] {
                let effect = (&raw mut call).cast();
                assert_eq!(effect_to_comp_time(effect, t, scale, &mut time), ok());
                assert_eq!((time.value, time.scale), (says, 25600));
            }
        }
    }

    /// Where its layer is, too, and what effects are on it: AE has the comp by then.
    #[test]
    fn sequence_setup_knows_the_layer_and_its_effects() {
        let layer = |id| bae_aex_host::ipc::CompLayer {
            id,
            start: 0.0,
            in_point: 0.0,
            out_point: 1.0,
            stretch: 1.0,
            adjustment: false,
            three_d: false,
            kind: LayerKind::Av,
            to_world: None,
            effects: Vec::new(),
            streams: Vec::new(),
            facts: None,
            tree: None,
            text_outlines: Vec::new(),
            nested: None,
            definitions: Vec::new(),
            keys: None,
        };
        let mut when = query_layer();
        let mut own = layer(when.layer.id);
        own.effects = vec!["Vendor Glow".into(), "Vendor Edge".into()];
        crate::host::receive_effects(&mut [layer(when.layer.id + 1), own]);
        assert_eq!(
            effects_on(&Call::default(), when.layer.id + 1),
            Some(vec![])
        );
        let on = effects_on(&Call::default(), when.layer.id).unwrap();
        assert_eq!(on, ["Vendor Glow", "Vendor Edge"]);
        assert_eq!(effects_on(&Call::default(), when.layer.id + 7), None);
        let _one = crate::host::ONE_CALL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut index = -1;
        // SAFETY: a layer handle and an out value.
        unsafe {
            assert_eq!(layer_index((&raw mut when).cast(), &mut index), ok());
            assert_eq!(index, 1);
            when.layer.id += 7;
            assert_ne!(layer_index((&raw mut when).cast(), &mut index), ok());
        }
    }

    /// A function BAE does not have gives no handle: a plug-in that does not look at the
    /// error frees what is there. What it would free is looked at too.
    #[test]
    fn what_is_not_there_leaves_no_handle() {
        if !cfg!(any(windows, target_arch = "aarch64")) {
            return;
        }
        let suite = ae::kAEGPFootageSuite;
        let path = function(suite, 11, "AEGP_GetFootagePath");
        let mut handle: usize = 0x1234;
        // SAFETY: a stub reads its integer arguments and writes the output of this one.
        let err = unsafe { path(0, 0, 0, (&raw mut handle) as usize, 0, 0, 0, 0) };
        assert_ne!(err, ok());
        assert_eq!(handle, 0);

        let memory = |name| function(ae::kAEGPMemorySuite, 1, name);
        let mut size: usize = 0;
        for garbage in [0_usize, 2, 0x1234_5678] {
            // SAFETY: handles that are none, and an out value.
            unsafe {
                assert_ne!(
                    memory("AEGP_FreeMemHandle")(garbage, 0, 0, 0, 0, 0, 0, 0),
                    ok()
                );
                let out = (&raw mut size) as usize;
                let lock = memory("AEGP_LockMemHandle");
                assert_ne!(lock(garbage, out, 0, 0, 0, 0, 0, 0), ok());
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
                draft: false,
                pixel_aspect: 1.0,
                duration: 5.0,
                adjustment: false,
                three_d: true,
                solid: false,
                bounds: [0.0, 0.0, 64.0, 64.0],
                comp_background: [0.0, 0.0, 0.0],
                to_world: Some(IDENTITY),
                kind: LayerKind::Text,
                id: 42,
            },
            linear: false,
            asked: None,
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
    /// is comp time 1 s); at other times it is the same one: BAE has no other,
    /// and a frame of a plug-in that is refused it fails.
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
                draft: false,
                pixel_aspect: 1.0,
                duration: 5.0,
                adjustment: false,
                three_d: false,
                solid: false,
                bounds: [0.0, 0.0, 64.0, 64.0],
                comp_background: [0.0, 0.0, 0.0],
                to_world: Some(to_world),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
            asked: None,
        };
        let layer: ae::AEGP_LayerH = (&raw mut when).cast();
        let mut m = ae::A_Matrix4 { mat: [[0.0; 4]; 4] };
        let at = |value| ae::A_Time { value, scale: 30 };
        // SAFETY: `layer` is a live `When`; the time and matrix are ours.
        unsafe {
            assert_eq!(layer_to_world(layer, &at(30), &mut m), ok());
            assert_eq!(m.mat, to_world);
            m.mat = [[0.0; 4]; 4];
            assert_eq!(layer_to_world(layer, &at(45), &mut m), ok());
            assert_eq!(m.mat, to_world);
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
                draft: false,
                pixel_aspect: 1.0,
                duration: 5.0,
                adjustment: false,
                three_d: false,
                solid: false,
                bounds: [0.0, 0.0, 64.0, 64.0],
                comp_background: [0.0, 0.0, 0.0],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
            asked: None,
        };
        // SAFETY: all-zero is a valid PF_ParamDef; each write and read is
        // the union member of the definition's type.
        unsafe {
            let mut point: ae::PF_ParamDef = std::mem::zeroed();
            point.param_type = ae::PF_Param_POINT;
            point.u.td.x_value = 10 << 16;
            point.u.td.y_value = 3 << 15;
            let v = streams::param_value(&point, &when, None).unwrap().two_d;
            assert_eq!((v.x, v.y), (20.0, 3.0));
            let mut slider: ae::PF_ParamDef = std::mem::zeroed();
            slider.param_type = ae::PF_Param_FLOAT_SLIDER;
            slider.u.fs_d.value = 0.25;
            assert_eq!(
                streams::param_value(&slider, &when, None).unwrap().one_d,
                0.25
            );
            let mut group: ae::PF_ParamDef = std::mem::zeroed();
            group.param_type = ae::PF_Param_GROUP_START;
            assert!(streams::param_value(&group, &when, None).is_none());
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

    /// Kept as text and read as every kind: what AE 26.2.1 answered our own
    /// plug-in.
    #[test]
    fn persistent_data_is_text() {
        let (section, key) = (c"Vendor Text".as_ptr(), c"value".as_ptr());
        let blob = std::ptr::null_mut();
        // SAFETY: C strings, and places of the sizes said.
        unsafe {
            let text = |size: u32| {
                let (mut buf, mut actual) = ([b'#' as std::ffi::c_char; 32], 0);
                let buffer = buf.as_mut_ptr();
                let default = c"default".as_ptr();
                get_string(blob, section, key, default, size as _, buffer, &mut actual);
                let text = std::ffi::CStr::from_ptr(buffer).to_str().unwrap();
                (text.to_owned(), actual as u32)
            };
            let numbers = || {
                let (mut long, mut float) = (77, 77.0);
                get_long(blob, section, key, 41, &mut long);
                get_fp_long(blob, section, key, 9.0, &mut float);
                (long, float)
            };
            assert_eq!(text(4), (String::new(), 8));
            assert_eq!(text(32), ("default".into(), 8));
            for (kept, long, float) in [
                (c"12abc", 12, 12.0),
                (c"-7.9", -7, -7.9),
                (c"0x1F", 0, 31.0),
                (c"ABC1", 0, 0.0),
                (c"", 0, 0.0),
            ] {
                set_string(blob, section, key, kept.as_ptr());
                assert_eq!(numbers(), (long, float), "{kept:?}");
            }
            set_long(blob, section, key, -3);
            assert_eq!((text(32), numbers()), (("-3".into(), 3), (-3, -3.0)));
            set_fp_long(blob, section, key, -1_234_567.891);
            assert_eq!(text(32), ("-1234567.891000".into(), 16));
            assert_eq!(numbers(), (-1_234_567, -1_234_567.891));
            // Data asked for in another size is the default from then on.
            let (default, mut got) = ([b'9'; 4], [0u8; 4]);
            let (from, to) = (default.as_ptr().cast(), got.as_mut_ptr().cast());
            assert_eq!(get_data(blob, section, key, 4, from, to), ok());
            assert_eq!((got, text(32)), (default, ("9999".into(), 5)));
            // The section's keys, by name.
            set_long(blob, section, c"a number".as_ptr(), 1);
            let (mut n, mut name) = (0, [0; 32]);
            num_keys(blob, section, &mut n);
            assert_eq!(n, 2);
            assert_eq!(key_by_index(blob, section, 0, 32, name.as_mut_ptr()), ok());
            assert_eq!(std::ffi::CStr::from_ptr(name.as_ptr()), c"a number");
        }
    }

    /// What a plug-in is told of OCIO: as After Effects 26.2.1 answers, asked with a plug-in of
    /// our own in projects with and without it.
    #[test]
    fn plug_ins_are_told_what_ocio_does_in_the_project() {
        use crate::host::World;
        use bae_aex_host::ipc::{Depth, OcioNames};
        type S = ae::AEGP_ColorSettingsSuite5;
        for (slot, offset) in [
            (11, std::mem::offset_of!(S, AEGP_IsOCIOColorManagementUsed)),
            (12, std::mem::offset_of!(S, AEGP_GetOCIOConfigurationFile)),
            (
                13,
                std::mem::offset_of!(S, AEGP_GetOCIOConfigurationFilePath),
            ),
            (14, std::mem::offset_of!(S, AEGPD_GetOCIOWorkingColorSpace)),
            (15, std::mem::offset_of!(S, AEGPD_GetOCIODisplayColorSpace)),
        ] {
            assert_eq!(offset, slot * size_of::<usize>());
        }
        let file = std::env::temp_dir().join("show.ocio");
        let own = |working: &str| OcioNames {
            configuration: file.to_string_lossy().into_owned(),
            file: Some(file.clone()),
            working: working.into(),
        };
        let shipped = OcioNames {
            configuration: "ACES 1.2".into(),
            file: Some(file.clone()),
            working: "ACES - ACEScg".into(),
        };
        let path = file.to_str().unwrap();
        for (ocio, used, name, working) in [
            (None, 0, "ACES 1.2", None),
            (Some(shipped), 1, "ACES 1.2", Some("ACES - ACEScg")),
            (Some(own("Scene Linear")), 1, path, Some("Scene Linear")),
            (Some(own("")), 1, path, None),
        ] {
            let mut pixels = [0u8; 64];
            let mut input = World {
                width: 4,
                height: 4,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels: &mut pixels,
            };
            Call::running_frame(when(), &mut input, &mut [], &[], true, |call| {
                call.frame.as_mut().unwrap().ocio = ocio.clone();
                let text = |handle: ae::AEGP_MemHandle| {
                    (!handle.is_null()).then(|| {
                        // SAFETY: a handle this got, once.
                        let bytes = unsafe { script::taken_block(handle) };
                        let units = bytes.chunks(2).map(|b| u16::from_ne_bytes([b[0], b[1]]));
                        String::from_utf16(&units.collect::<Vec<_>>()).unwrap()
                    })
                };
                let ended = |text: &str| Some(format!("{text}\0"));
                let (mut on, mut handle) = (9, std::ptr::null_mut());
                // SAFETY: out values that are there.
                unsafe {
                    assert_eq!(ocio_used(0, &mut on), ok());
                    assert_eq!(on, used);
                    assert_eq!(ocio_aware(0, &mut on), ok());
                    assert_eq!(on, 0);
                    assert_eq!(ocio_configuration(0, &mut handle), ok());
                    assert_eq!(text(handle), ended(name));
                    assert_eq!(ocio_working(0, &mut handle), ok());
                    assert_eq!(text(handle), working.and_then(ended));
                    // (Where After Effects is installed the shipped one is its own.)
                    if name == path {
                        assert_eq!(ocio_file(0, &mut handle), ok());
                        assert_eq!(text(handle), ended(path));
                    }
                    let mut view = handle;
                    assert_ne!(ocio_display(0, &mut handle, &mut view), ok());
                    assert!(handle.is_null() && view.is_null());
                    assert_ne!(ocio_used(0, std::ptr::null_mut()), ok());
                }
            });
        }
    }

    fn when() -> When {
        When {
            at: FrameTime {
                time: 0,
                step: 1,
                scale: 30,
            },
            scale: 1.0,
            layer: LayerInfo {
                start: 0.0,
                in_point: 0.0,
                out_point: 5.0,
                stretch: 1.0,
                draft: false,
                pixel_aspect: 1.0,
                duration: 5.0,
                adjustment: false,
                three_d: false,
                solid: false,
                bounds: [0.0, 0.0, 4.0, 4.0],
                comp_background: [0.0, 0.0, 0.0],
                to_world: Some(IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
            asked: None,
        }
    }
}
