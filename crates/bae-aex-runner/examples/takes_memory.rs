//! An AE effect for tests (`tests/memory*.rs`, `tests/several.rs`): it copies its input, and
//! takes as much memory for a frame as its slider says, whatever the size of the picture, or
//! ever more. Every process that draws writes a line into the file `BAE_TAKES_MEMORY_LOG`
//! names; while there is a file `BAE_TAKES_MEMORY_CARD` names, one draws at a time, as if all
//! needed the graphics card. With `BAE_TAKES_MEMORY_IDLE` (`tests/idle.rs`) it asks for idle
//! time, takes so many milliseconds of it, and then has a script run. No code of Adobe's.

// (The bindings' constants are signed on Windows.)
#![allow(clippy::unnecessary_cast)]

use std::ffi::{c_char, c_void};
use std::io::Write as _;

use after_effects_sys as ae;

/// What a new one takes, in MB.
const TAKES: i32 = 1000;
/// From here on it takes more and more, 1.6 GB a second at most.
const WITHOUT_END: i32 = 1 << 19;
/// But for this, which no test lets it reach.
const END: usize = 3 << 30;

/// # Safety
/// Called by an AE host.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PluginDataEntryFunction2(
    to: ae::PF_PluginDataPtr,
    has_effect: ae::PF_PluginDataCB2,
    _suites: *mut ae::SPBasicSuite,
    _host: *const c_char,
    _version: *const c_char,
) -> ae::PF_Err {
    let Some(has_effect) = has_effect else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    // SAFETY: the host's callback, with texts that stay.
    let err = unsafe {
        has_effect(
            to,
            c"Takes Memory".as_ptr().cast(),
            c"BAE Takes Memory".as_ptr().cast(),
            c"BAE".as_ptr().cast(),
            c"EffectMain".as_ptr().cast(),
            i32::from_be_bytes(*b"eFKT") as ae::A_long,
            13,
            28,
            0,
            c"".as_ptr().cast(),
        )
    };
    err as ae::PF_Err
}

/// # Safety
/// Called by an AE host, with the structs of command `cmd`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn EffectMain(
    cmd: ae::PF_Cmd,
    in_data: *mut ae::PF_InData,
    out_data: *mut ae::PF_OutData,
    params: ae::PF_ParamList,
    output: *mut ae::PF_LayerDef,
    _extra: *mut c_void,
) -> ae::PF_Err {
    // SAFETY: as the caller says.
    unsafe {
        let (i, o) = (&*in_data, &mut *out_data);
        if cmd as u32 == ae::PF_Cmd_GLOBAL_SETUP as u32 {
            o.my_version = 1 << 19;
            o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_THREADED_RENDERING as _;
            if idle::time().is_some() {
                idle::ask(i.pica_basicP);
            }
        } else if cmd as u32 == ae::PF_Cmd_PARAMS_SETUP as u32 {
            let mut slider: ae::PF_ParamDef = std::mem::zeroed();
            slider.uu.id = 1;
            slider.param_type = ae::PF_Param_SLIDER as _;
            let name = slider.name_do_not_use_directly.iter_mut();
            name.zip(*b"Megabytes")
                .for_each(|(to, from)| *to = from as _);
            let values = &mut slider.u.sd;
            (values.valid_max, values.slider_max) = (1 << 20, 1 << 20);
            (values.value, values.dephault) = (TAKES, TAKES);
            let add = i.inter.add_param.expect("a host has it");
            add(i.effect_ref, -1, &mut slider);
            o.num_params = 2;
        } else if cmd as u32 == ae::PF_Cmd_RENDER as u32 {
            draw(&(**params).u.ld, &*output, (**params.add(1)).u.sd.value);
        }
    }
    0
}

mod idle {
    use std::ffi::CStr;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicI32, AtomicPtr, Ordering::Relaxed};
    use std::time::Duration;

    use super::*;

    static BASIC: AtomicPtr<ae::SPBasicSuite> = AtomicPtr::new(null_mut());
    static ID: AtomicI32 = AtomicI32::new(0);

    pub fn time() -> Option<Duration> {
        let set = std::env::var("BAE_TAKES_MEMORY_IDLE").ok()?;
        set.parse().ok().map(Duration::from_millis)
    }

    /// # Safety
    /// The host's suites, as they are documented.
    unsafe fn suite<T>(name: &CStr, version: i32) -> &'static T {
        let mut suite = std::ptr::null();
        // SAFETY: as the caller says.
        unsafe {
            let acquire = (*BASIC.load(Relaxed)).AcquireSuite.expect("there");
            assert_eq!(acquire(name.as_ptr(), version, &mut suite), 0, "{name:?}");
            &*suite.cast()
        }
    }

    /// # Safety
    /// `basic` is the host's.
    pub unsafe fn ask(basic: *mut ae::SPBasicSuite) {
        BASIC.store(basic, Relaxed);
        // SAFETY: as documented.
        unsafe {
            let utility: &ae::AEGP_UtilitySuite6 = suite(c"AEGP Utility Suite", 13);
            let register = utility.AEGP_RegisterWithAEGP.expect("there");
            let mut id = 0;
            assert_eq!(register(null_mut(), c"Takes Memory".as_ptr(), &mut id), 0);
            ID.store(id as i32, Relaxed);
            let hooks: &ae::AEGP_RegisterSuite5 = suite(c"AEGP Register Suite", 6);
            let hook = hooks.AEGP_RegisterIdleHook.expect("there");
            assert_eq!(hook(id, Some(run), null_mut()), 0);
        }
    }

    unsafe extern "C" fn run(
        _: ae::AEGP_GlobalRefcon,
        _: ae::AEGP_IdleRefcon,
        _: *mut ae::A_long,
    ) -> ae::A_Err {
        std::thread::sleep(time().unwrap_or_default());
        // SAFETY: as documented; what it gives is not asked for.
        unsafe {
            let utility: &ae::AEGP_UtilitySuite6 = suite(c"AEGP Utility Suite", 13);
            let script = utility.AEGP_ExecuteScript.expect("there");
            let source = c"app.version".as_ptr();
            script(ID.load(Relaxed) as _, source, 0, null_mut(), null_mut())
        }
    }
}

/// # Safety
/// `from` and `to` are worlds of 8 bits.
unsafe fn draw(from: &ae::PF_LayerDef, to: &ae::PF_LayerDef, megabytes: i32) {
    let log = std::env::var_os("BAE_TAKES_MEMORY_LOG");
    if let Some(file) = log.and_then(|f| std::fs::File::options().append(true).open(f).ok()) {
        // (In one piece: others write into it at the same time.)
        let _ = (&file).write_all(format!("{}\n", std::process::id()).as_bytes());
    }
    if megabytes >= WITHOUT_END {
        let mut taken = Vec::new();
        while taken.len() << 24 < END {
            taken.push(vec![1_u8; 1 << 24]);
            std::hint::black_box(&taken);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        return;
    }
    let card = std::env::var_os("BAE_TAKES_MEMORY_CARD").and_then(|f| std::fs::File::open(f).ok());
    if let Some(card) = &card {
        let _ = card.lock();
    }
    take(megabytes.max(0) as usize * (1 << 20));
    drop(card);
    let (rows, row) = (from.height.min(to.height), from.width.min(to.width) * 4);
    for y in 0..rows as isize {
        // SAFETY: inside both worlds.
        unsafe {
            let (a, b) = (from.data.cast::<u8>(), to.data.cast::<u8>());
            let a = a.offset(y * from.rowbytes as isize);
            let b = b.offset(y * to.rowbytes as isize);
            std::ptr::copy_nonoverlapping(a, b, row as usize);
        }
    }
}

/// Holds `bytes` for a moment and gives them back to the system. (Written into: memory
/// nobody writes into is not taken.)
fn take(bytes: usize) {
    let hold = || std::thread::sleep(std::time::Duration::from_millis(50));
    #[cfg(windows)]
    {
        let taken = vec![1_u8; bytes];
        std::hint::black_box(&taken);
        hold();
    }
    // macOS keeps large blocks for the next one in the process.
    #[cfg(unix)]
    if bytes > 0 {
        // SAFETY: memory of its own, there until it is given back.
        unsafe {
            let (access, private) = (
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
            );
            let taken = libc::mmap(std::ptr::null_mut(), bytes, access, private, -1, 0);
            assert_ne!(taken, libc::MAP_FAILED);
            std::ptr::write_bytes(taken.cast::<u8>(), 1, bytes);
            hold();
            libc::munmap(taken, bytes);
        }
    }
}
