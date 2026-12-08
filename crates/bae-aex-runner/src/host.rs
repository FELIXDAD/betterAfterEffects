//! After Effects' side of the effect protocol: loads a plug-in and calls it
//! the way AE does (global setup, parameter setup, an instance's sequence
//! setup, renders, setdowns), with the callbacks and suites it asks for.
//!
//! Everything here runs in the runner process. Values cross into BAE as the
//! BAE-shaped types of `bae_aex_host`.

// after-effects-sys gives C enum constants u32 on macOS and i32 on Windows:
// the casts that make them one type are needed on one platform only.
#![allow(clippy::unnecessary_cast)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::fmt;
use std::path::{Path, PathBuf};

use after_effects_sys as ae;
use bae_aex_host::binary::{self, PluginFile};
use bae_aex_host::caps::{AudioCaps, EffectCaps};
use bae_aex_host::geometry::Fixed;
use bae_aex_host::ipc::{Depth, FrameTime, LayerTimes, Rect};
use bae_aex_host::params::{
    DiskId, ParamDescriptor, ParamFlags, ParamKind, ParamName, ParamUiFlags, ParamValue,
    ValueDisplay, parse_popup_choices,
};
use bae_aex_host::pipl::PluginDescriptor;
use bae_aex_host::scan::ARCH;

/// A callback the runner does not provide yet: says so and fails, instead
/// of the plug-in calling a null pointer.
macro_rules! missing {
    ($($slot:ident).+) => {{
        unsafe extern "C" fn stub() -> ae::PF_Err {
            eprintln!(
                "bae-aex-runner: callback not provided: {}",
                stringify!($($slot).+)
            );
            ae::PF_Err_INVALID_CALLBACK as ae::PF_Err
        }
        // The target is the type of whichever slot the stub fills.
        #[allow(clippy::missing_transmute_annotations)]
        // SAFETY: every callback returns PF_Err in the return register and
        // its arguments are the caller's to clean up; the stub reads none.
        let slot = unsafe { std::mem::transmute::<unsafe extern "C" fn() -> ae::PF_Err, _>(stub) };
        Some(slot)
    }};
}

/// What went wrong.
#[derive(Debug)]
pub enum Error {
    /// The plug-in's files could not be read or its code not loaded.
    Load(String),
    /// The plug-in returned an error for a command.
    Plugin {
        command: &'static str,
        code: i32,
        message: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Load(m) => write!(f, "{m}"),
            Error::Plugin {
                command,
                code,
                message,
            } => {
                write!(f, "{command} failed ({code})")?;
                if !message.is_empty() {
                    write!(f, ": {message}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for Error {}

fn load_error(e: impl fmt::Display) -> Error {
    Error::Load(e.to_string())
}

/// Reads a `.plugin` bundle or an `.aex` without running it.
pub fn read_plugin(path: &Path) -> Result<PluginFile, Error> {
    binary::read_plugin(path).map_err(Error::Load)
}

// ---------------------------------------------------------------- handles

/// A handle's block: the master pointer AE's handles point to, and the size.
#[repr(C)]
struct HandleBlock {
    data: *mut c_void,
    size: usize,
}

fn new_handle(size: usize) -> ae::PF_Handle {
    let data = vec![0u8; size].into_boxed_slice();
    let block = Box::new(HandleBlock {
        data: Box::into_raw(data).cast(),
        size,
    });
    Box::into_raw(block).cast()
}

/// # Safety
/// `h` is null or came from [`new_handle`].
unsafe fn block<'a>(h: ae::PF_Handle) -> Option<&'a mut HandleBlock> {
    // SAFETY: the caller guarantees `h` is one of our blocks or null.
    unsafe { h.cast::<HandleBlock>().as_mut() }
}

/// # Safety
/// `h` is null or came from [`new_handle`] and is not used afterwards.
unsafe fn dispose_handle(h: ae::PF_Handle) {
    if h.is_null() {
        return;
    }
    // SAFETY: `h` is a block from `new_handle`; its data is a boxed slice of
    // `size` bytes.
    unsafe {
        let b = Box::from_raw(h.cast::<HandleBlock>());
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            b.data.cast::<u8>(),
            b.size,
        )));
    }
}

unsafe extern "C" fn host_new_handle(size: u64) -> ae::PF_Handle {
    new_handle(size as usize)
}

unsafe extern "C" fn host_lock_handle(h: ae::PF_Handle) -> *mut c_void {
    // SAFETY: plug-ins only pass handles we gave them.
    unsafe { block(h) }.map_or(std::ptr::null_mut(), |b| b.data)
}

unsafe extern "C" fn host_unlock_handle(_: ae::PF_Handle) {}

unsafe extern "C" fn host_dispose_handle(h: ae::PF_Handle) {
    // SAFETY: plug-ins only pass handles we gave them, once.
    unsafe { dispose_handle(h) }
}

unsafe extern "C" fn host_get_handle_size(h: ae::PF_Handle) -> u64 {
    // SAFETY: plug-ins only pass handles we gave them.
    unsafe { block(h) }.map_or(0, |b| b.size as u64)
}

unsafe extern "C" fn host_resize_handle(size: u64, h: *mut ae::PF_Handle) -> ae::PF_Err {
    // SAFETY: `h` points to a handle we gave the plug-in.
    let Some(b) = (unsafe { h.as_ref() }).and_then(|h| unsafe { block(*h) }) else {
        return ae::PF_Err_INVALID_CALLBACK as ae::PF_Err;
    };
    let mut bytes = vec![0u8; size as usize];
    let keep = b.size.min(bytes.len());
    // SAFETY: `b.data` holds `b.size` bytes, and its box is replaced below.
    unsafe {
        std::ptr::copy_nonoverlapping(b.data.cast::<u8>(), bytes.as_mut_ptr(), keep);
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            b.data.cast::<u8>(),
            b.size,
        )));
    }
    b.data = Box::into_raw(bytes.into_boxed_slice()).cast();
    b.size = size as usize;
    ae::PF_Err_NONE as ae::PF_Err
}

static HANDLE_SUITE: ae::PF_HandleSuite1 = ae::PF_HandleSuite1 {
    host_new_handle: Some(host_new_handle),
    host_lock_handle: Some(host_lock_handle),
    host_unlock_handle: Some(host_unlock_handle),
    host_dispose_handle: Some(host_dispose_handle),
    host_get_handle_size: Some(host_get_handle_size),
    host_resize_handle: Some(host_resize_handle),
};

// ---------------------------------------------------------------- worlds

const ARGB32: u32 = ae::PF_PixelFormat_ARGB32 as u32;
const ARGB64: u32 = ae::PF_PixelFormat_ARGB64 as u32;
const ARGB128: u32 = ae::PF_PixelFormat_ARGB128 as u32;

/// Bytes per pixel of a pixel format.
fn pixel_bytes(format: u32) -> usize {
    match format {
        ARGB128 => 16,
        ARGB64 => 8,
        _ => 4,
    }
}

/// A world's pixel format: kept in `reserved_long1` (worlds the host or a
/// plug-in made through the host), else told by the deep flag.
fn world_format(w: &ae::PF_EffectWorld) -> u32 {
    match w.reserved_long1 as u32 {
        f @ (ARGB32 | ARGB64 | ARGB128) => f,
        _ if w.world_flags as u32 & ae::PF_WorldFlag_DEEP as u32 != 0 => ARGB64,
        _ => ARGB32,
    }
}

/// Fills `world` with new (zeroed) pixels; its memory hangs off `reserved0`.
fn make_world(width: i32, height: i32, format: u32, world: &mut ae::PF_EffectWorld) {
    let (w, h) = (width.max(0) as usize, height.max(0) as usize);
    let rowbytes = w * pixel_bytes(format);
    let mut pixels = vec![0u8; rowbytes * h].into_boxed_slice();
    // SAFETY: all-zero is a valid PF_EffectWorld.
    *world = unsafe { std::mem::zeroed() };
    world.data = pixels.as_mut_ptr().cast();
    world.reserved0 = Box::into_raw(Box::new(pixels)).cast();
    world.reserved_long1 = format as _;
    world.world_flags = if format == ARGB64 {
        ae::PF_WorldFlag_DEEP as _
    } else {
        0
    };
    world.rowbytes = rowbytes as _;
    world.width = width;
    world.height = height;
    world.extent_hint = ae::PF_UnionableRect {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    world.pix_aspect_ratio = ae::PF_RationalScale { num: 1, den: 1 };
}

/// # Safety
/// `world` is null or a world [`make_world`] filled.
unsafe fn free_world(world: *mut ae::PF_EffectWorld) -> ae::PF_Err {
    // SAFETY: the caller guarantees the world.
    let Some(w) = (unsafe { world.as_mut() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    if !w.reserved0.is_null() {
        // SAFETY: `reserved0` holds the world's boxed pixels.
        drop(unsafe { Box::from_raw(w.reserved0.cast::<Box<[u8]>>()) });
        w.reserved0 = std::ptr::null_mut();
        w.data = std::ptr::null_mut();
    }
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn suite_new_world(
    _: ae::PF_ProgPtr,
    width: ae::A_long,
    height: ae::A_long,
    _clear: ae::PF_Boolean,
    format: ae::PF_PixelFormat,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: `world` is the plug-in's out world.
    let Some(world) = (unsafe { world.as_mut() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    make_world(width, height, format as u32, world);
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn suite_dispose_world(
    _: ae::PF_ProgPtr,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: plug-ins dispose worlds the host made for them.
    unsafe { free_world(world) }
}

unsafe extern "C" fn suite_pixel_format(
    world: *const ae::PF_EffectWorld,
    format: *mut ae::PF_PixelFormat,
) -> ae::PF_Err {
    // SAFETY: both pointers come from the plug-in for this call.
    match unsafe { (world.as_ref(), format.as_mut()) } {
        (Some(w), Some(f)) => {
            *f = world_format(w) as _;
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err,
    }
}

unsafe extern "C" fn set_options_button_name(
    effect_ref: ae::PF_ProgPtr,
    name: *const c_char,
) -> ae::PF_Err {
    // SAFETY: `effect_ref` is this command's `Call`; `name` a C string.
    unsafe { call(effect_ref).options_button = Some(c_str(name)) };
    ae::PF_Err_NONE as ae::PF_Err
}

static EFFECT_UI_SUITE: ae::PF_EffectUISuite1 = ae::PF_EffectUISuite1 {
    PF_SetOptionsButtonName: Some(set_options_button_name),
};

static WORLD_SUITE: ae::PF_WorldSuite2 = ae::PF_WorldSuite2 {
    PF_NewWorld: Some(suite_new_world),
    PF_DisposeWorld: Some(suite_dispose_world),
    PF_GetPixelFormat: Some(suite_pixel_format),
};

unsafe extern "C" fn util_new_world(
    _: ae::PF_ProgPtr,
    width: ae::A_long,
    height: ae::A_long,
    flags: ae::PF_NewWorldFlags,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: `world` is the plug-in's out world.
    let Some(world) = (unsafe { world.as_mut() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    let deep = flags as u32 & ae::PF_NewWorldFlag_DEEP_PIXELS as u32 != 0;
    let format = if deep { ARGB64 } else { ARGB32 };
    make_world(width, height, format, world);
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn util_dispose_world(
    _: ae::PF_ProgPtr,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: plug-ins dispose worlds the host made for them.
    unsafe { free_world(world) }
}

// ---------------------------------------------------------------- stubbed suites

/// Suites AE always has whose functions the runner does not give yet:
/// plug-ins get them, and every function says which one was called (its
/// slot in the suite) and fails, so a log shows what to implement next.
const STUBBED_SUITES: [&[u8]; 35] = [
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
];

/// Where the Layer suite is in [`STUBBED_SUITES`].
const LAYER_SUITE_STUBS: usize = 7;
/// Where the Color Settings suite is in [`STUBBED_SUITES`].
const COLOR_SETTINGS_STUBS: usize = 5;

/// Function slots of a stubbed suite (more than any of them has).
const STUB_SLOTS: usize = 96;

type Stub = unsafe extern "C" fn() -> ae::PF_Err;

unsafe extern "C" fn stub<const S: usize, const I: usize>() -> ae::PF_Err {
    stub_called(S, I)
}

/// What every stub does (one copy, so each stub is only a jump here).
#[inline(never)]
fn stub_called(suite: usize, slot: usize) -> ae::PF_Err {
    let name = STUBBED_SUITES[suite];
    eprintln!(
        "bae-aex-runner: callback not provided: {} #{slot}",
        String::from_utf8_lossy(&name[..name.len() - 1])
    );
    ae::PF_Err_INVALID_CALLBACK as ae::PF_Err
}

macro_rules! stub_table {
    ($s:literal; $($i:literal)*) => {
        [$(stub::<$s, $i> as Stub),*]
    };
}

/// One table per stubbed suite; a table is laid out as a suite of function
/// pointers.
static STUB_TABLES: [[Stub; STUB_SLOTS]; 35] = [
    stub_table!(0; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(1; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(2; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(3; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(4; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(5; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(6; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(7; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(8; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(9; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(10; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(11; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(12; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(13; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(14; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(15; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(16; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(17; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(18; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(19; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(20; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(21; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(22; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(23; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(24; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(25; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(26; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(27; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(28; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(29; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(30; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(31; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(32; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(33; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
    stub_table!(34; 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95),
];

// ---------------------------------------------------------------- suites

/// `kSPSuiteNotFoundError` ('S!Su'): no such suite.
const SUITE_NOT_FOUND: ae::SPErr = i32::from_be_bytes(*b"S!Su");

unsafe extern "C" fn acquire_suite(
    name: *const c_char,
    version: i32,
    suite: *mut *const c_void,
) -> ae::SPErr {
    // SAFETY: suite names are NUL-terminated strings.
    let name = unsafe { CStr::from_ptr(name) }.to_bytes_with_nul();
    let found: Option<*const c_void> = match name {
        n if n == ae::kPFHandleSuite => Some((&raw const HANDLE_SUITE).cast()),
        n if n == ae::kPFWorldSuite => Some((&raw const WORLD_SUITE).cast()),
        n if n == ae::kPFEffectUISuite => Some((&raw const EFFECT_UI_SUITE).cast()),
        n if n == ae::kAEGPPFInterfaceSuite => Some((&raw const *PF_INTERFACE_SUITE).cast()),
        n if n == ae::kAEGPLayerSuite => Some((&raw const *LAYER_SUITE).cast()),
        n if n == ae::kAEGPColorSettingsSuite => Some((&raw const *COLOR_SETTINGS_SUITE).cast()),
        n if n == ae::kPFSampling8Suite => Some((&raw const SAMPLING8_SUITE).cast()),
        n if n == ae::kPFSampling16Suite => Some((&raw const SAMPLING16_SUITE).cast()),
        n if n == ae::kPFSamplingFloatSuite => Some((&raw const SAMPLING_FLOAT_SUITE).cast()),
        n if n == ae::kPFWorldTransformSuite => Some((&raw const *WORLD_TRANSFORM_SUITE).cast()),
        n if n == ae::kPFFillMatteSuite => Some((&raw const *FILL_MATTE_SUITE).cast()),
        n if n == ae::kPFIterate8Suite => Some((&raw const *ITERATE8_SUITE).cast()),
        n if n == ae::kPFIterate16Suite => Some((&raw const *ITERATE16_SUITE).cast()),
        n if n == ae::kPFIterateFloatSuite => Some((&raw const *ITERATE_FLOAT_SUITE).cast()),
        n if n == ae::kPFEffectSequenceDataSuite => Some((&raw const SEQUENCE_DATA_SUITE).cast()),
        _ => None,
    };
    let found = found.or_else(|| {
        STUBBED_SUITES
            .iter()
            .position(|n| *n == name)
            .map(|i| (&raw const STUB_TABLES[i]).cast())
    });
    match found {
        Some(p) => {
            // SAFETY: `suite` is the plug-in's out pointer.
            unsafe { *suite = p };
            ae::kSPNoError as ae::SPErr
        }
        None => {
            eprintln!(
                "bae-aex-runner: suite not provided: {} v{version}",
                String::from_utf8_lossy(&name[..name.len() - 1])
            );
            SUITE_NOT_FOUND
        }
    }
}

unsafe extern "C" fn release_suite(_: *const c_char, _: i32) -> ae::SPErr {
    ae::kSPNoError as ae::SPErr
}

unsafe extern "C" fn is_equal(a: *const c_char, b: *const c_char) -> ae::SPBoolean {
    // SAFETY: both are NUL-terminated strings.
    (unsafe { CStr::from_ptr(a) == CStr::from_ptr(b) }) as ae::SPBoolean
}

unsafe extern "C" fn allocate_block(size: usize, block: *mut *mut c_void) -> ae::SPErr {
    // SAFETY: plain allocation; `block` is the plug-in's out pointer.
    unsafe { *block = libc_malloc(size) };
    ae::kSPNoError as ae::SPErr
}

unsafe extern "C" fn free_block(block: *mut c_void) -> ae::SPErr {
    // SAFETY: `block` came from `allocate_block` or `reallocate_block`.
    unsafe { libc_free(block) };
    ae::kSPNoError as ae::SPErr
}

unsafe extern "C" fn reallocate_block(
    block: *mut c_void,
    size: usize,
    new: *mut *mut c_void,
) -> ae::SPErr {
    // SAFETY: `block` came from us; `new` is the plug-in's out pointer.
    unsafe { *new = libc_realloc(block, size) };
    ae::kSPNoError as ae::SPErr
}

unsafe extern "C" fn undefined() -> ae::SPErr {
    ae::kSPNoError as ae::SPErr
}

unsafe extern "C" {
    #[link_name = "malloc"]
    fn libc_malloc(size: usize) -> *mut c_void;
    #[link_name = "free"]
    fn libc_free(p: *mut c_void);
    #[link_name = "realloc"]
    fn libc_realloc(p: *mut c_void, size: usize) -> *mut c_void;
}

static BASIC_SUITE: ae::SPBasicSuite = ae::SPBasicSuite {
    AcquireSuite: Some(acquire_suite),
    ReleaseSuite: Some(release_suite),
    IsEqual: Some(is_equal),
    AllocateBlock: Some(allocate_block),
    FreeBlock: Some(free_block),
    ReallocateBlock: Some(reallocate_block),
    Undefined: Some(undefined),
};

// ---------------------------------------------------------------- calls

/// What a command collects through the host callbacks.
struct Call {
    /// Parameters added during PARAMS_SETUP.
    added: Vec<ae::PF_ParamDef>,
    /// Copies of the strings they point to, which plug-ins may free once
    /// `add_param` returns.
    strings: Vec<CString>,
    /// The custom UI the plug-in registered (Effect Controls, comp window).
    custom_ui: Option<ae::PF_CustomUIInfo>,
    /// The label of the effect's Options button (its DO_DIALOG).
    options_button: Option<String>,
    /// The instance's sequence data.
    sequence: ae::PF_Handle,
    /// The frame being rendered.
    frame: Option<FrameCall>,
    /// What the plug-in asked for that BAE does not give yet.
    unsupported: Option<String>,
}

impl Default for Call {
    fn default() -> Self {
        Call {
            added: Vec::new(),
            strings: Vec::new(),
            custom_ui: None,
            options_button: None,
            sequence: std::ptr::null_mut(),
            frame: None,
            unsupported: None,
        }
    }
}

/// When a frame is: its time, render scale (AE's downsample factor) and
/// where the effect's layer is in its comp.
#[derive(Clone, Copy, Debug)]
pub struct When {
    pub at: FrameTime,
    pub scale: f64,
    pub layer: LayerTimes,
    /// The working colour space is linear.
    pub linear: bool,
}

impl When {
    /// `seconds` of comp time in the frame's time scale.
    fn time(&self, seconds: f64) -> ae::A_Time {
        ae::A_Time {
            value: (seconds * f64::from(self.at.scale)).round() as ae::A_long,
            scale: self.at.scale as _,
        }
    }
}

/// A frame being rendered: what the checkout callbacks hand out.
struct FrameCall {
    when: When,
    /// Parameter definitions with the frame's values, the input layer first.
    defs: Vec<ae::PF_ParamDef>,
    input: ae::PF_EffectWorld,
    output: ae::PF_EffectWorld,
    /// SmartFX layer checkouts: their id, and whether it is the input layer
    /// (else a layer parameter set to none).
    checkouts: Vec<(ae::A_long, bool)>,
    /// Arbitrary data made for this frame: the parameter, its handle.
    arbitrary: Vec<(usize, ae::PF_ArbitraryH)>,
}

impl FrameCall {
    /// Whether `time / scale` is the frame's time.
    fn is_now(&self, time: ae::A_long, scale: ae::A_u_long) -> bool {
        let at = self.when.at;
        i64::from(time) * i64::from(at.scale) == i64::from(at.time) * i64::from(scale)
    }

    /// Whether layer parameter `index` is the effect's own layer.
    fn own_layer(&self, index: usize) -> bool {
        index == 0
            || self.defs.get(index).is_some_and(|d| {
                d.param_type == ae::PF_Param_LAYER
                    // SAFETY: a layer definition's member is `ld`.
                    && unsafe { d.u.ld.dephault } == ae::PF_LayerDefault_MYSELF as ae::A_long
            })
    }
}

/// Notes what the plug-in asked for that BAE does not give yet, and fails
/// the callback.
fn unsupported(call: &mut Call, what: &str) -> ae::PF_Err {
    call.unsupported.get_or_insert_with(|| what.to_owned());
    ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err
}

/// # Safety
/// `effect_ref` is the `Call` the host passed in `in_data`.
unsafe fn call<'a>(effect_ref: ae::PF_ProgPtr) -> &'a mut Call {
    // SAFETY: we put a `*mut Call` there for the duration of the command.
    unsafe { &mut *effect_ref.cast::<Call>() }
}

unsafe extern "C" fn add_param(
    effect_ref: ae::PF_ProgPtr,
    _index: ae::PF_ParamIndex,
    def: ae::PF_ParamDefPtr,
) -> ae::PF_Err {
    // SAFETY: AE plug-ins pass a full PF_ParamDef.
    let mut def = unsafe { *def };
    // SAFETY: `effect_ref` is this command's `Call`.
    let call = unsafe { call(effect_ref) };
    // SAFETY: the member read is the one of the definition's type.
    let label = unsafe {
        match def.param_type {
            t if t == ae::PF_Param_CHECKBOX => Some(&mut def.u.bd.u.nameptr),
            t if t == ae::PF_Param_POPUP => Some(&mut def.u.pd.u.namesptr),
            t if t == ae::PF_Param_BUTTON => Some(&mut def.u.button_d.u.namesptr),
            _ => None,
        }
    };
    if let Some(p) = label.filter(|p| !p.is_null()) {
        // SAFETY: plug-ins give NUL-terminated strings.
        let owned = unsafe { CStr::from_ptr(*p) }.to_owned();
        *p = owned.as_ptr();
        call.strings.push(owned);
    }
    call.added.push(def);
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn register_ui(
    effect_ref: ae::PF_ProgPtr,
    info: *mut ae::PF_CustomUIInfo,
) -> ae::PF_Err {
    // SAFETY: the plug-in passes its custom UI description for this call.
    match unsafe { info.as_ref() } {
        Some(info) => {
            // SAFETY: `effect_ref` is this command's `Call`.
            unsafe { call(effect_ref).custom_ui = Some(*info) };
            ae::PF_Err_NONE as ae::PF_Err
        }
        None => ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err,
    }
}

unsafe extern "C" fn checkout_param(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    what_time: ae::A_long,
    _time_step: ae::A_long,
    time_scale: ae::A_u_long,
    param: *mut ae::PF_ParamDef,
) -> ae::PF_Err {
    // SAFETY: `effect_ref` is this command's `Call`.
    let call = unsafe { call(effect_ref) };
    let Some(frame) = call.frame.as_ref() else {
        return unsupported(call, "parameters outside a render");
    };
    if !frame.is_now(what_time, time_scale) {
        return unsupported(call, "parameter values at another time");
    }
    // SAFETY: `param` is the plug-in's out definition.
    match (frame.defs.get(index as usize), unsafe { param.as_mut() }) {
        (Some(def), Some(out)) => {
            *out = *def;
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err,
    }
}

unsafe extern "C" fn checkin_param(_: ae::PF_ProgPtr, _: *mut ae::PF_ParamDef) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

fn lrect(width: i32, height: i32) -> ae::PF_LRect {
    ae::PF_LRect {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    }
}

fn intersect(a: ae::PF_LRect, b: ae::PF_LRect) -> ae::PF_LRect {
    let r = ae::PF_LRect {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    if r.left < r.right && r.top < r.bottom {
        r
    } else {
        lrect(0, 0)
    }
}

/// A request for `rect`, all channels, whole frames.
fn request(rect: ae::PF_LRect) -> ae::PF_RenderRequest {
    // SAFETY: all-zero is a valid PF_RenderRequest.
    let mut r: ae::PF_RenderRequest = unsafe { std::mem::zeroed() };
    r.rect = rect;
    r.field = ae::PF_Field_FRAME as _;
    r.channel_mask = ae::PF_ChannelMask_ARGB as _;
    r
}

fn bitdepth(depth: Depth) -> i16 {
    match depth {
        Depth::Eight => 8,
        Depth::Sixteen => 16,
        Depth::Float => 32,
    }
}

/// Lets the plug-in delete its pre-render data.
fn delete_pre_render(pre: &ae::PF_PreRenderOutput) {
    if let (Some(delete), false) = (
        pre.delete_pre_render_data_func,
        pre.pre_render_data.is_null(),
    ) {
        // SAFETY: the plug-in's own deleter for its own data, once.
        unsafe { delete(pre.pre_render_data) };
    }
}

/// A command's result, with what the plug-in asked for that BAE does not
/// give yet: the reason it failed, or (when it coped) a log line.
fn finish<T>(result: Result<T, Error>, unsupported: Option<String>) -> Result<T, Error> {
    match (result, unsupported) {
        (Err(Error::Plugin { command, code, .. }), Some(what)) => Err(Error::Plugin {
            command,
            code,
            message: format!("BAE does not give plug-ins {what} yet"),
        }),
        (result, what) => {
            if let Some(what) = what {
                eprintln!("bae-aex-runner: the plug-in asked for {what}");
            }
            result
        }
    }
}

unsafe extern "C" fn checkout_layer(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    checkout_id: ae::A_long,
    _req: *const ae::PF_RenderRequest,
    what_time: ae::A_long,
    _time_step: ae::A_long,
    time_scale: ae::A_u_long,
    result: *mut ae::PF_CheckoutResult,
) -> ae::PF_Err {
    // SAFETY: `effect_ref` is this command's `Call`.
    let call = unsafe { call(effect_ref) };
    let Some(frame) = call.frame.as_mut() else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    // SAFETY: `result` is the plug-in's out struct.
    let Some(result) = (unsafe { result.as_mut() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    if !frame.is_now(what_time, time_scale) {
        return unsupported(call, "layer pixels at another time");
    }
    let own = frame.own_layer(index as usize);
    // The whole input, whatever part was asked for.
    let input = &frame.input;
    let bounds = if own {
        ae::PF_LRect {
            left: input.origin_x,
            top: input.origin_y,
            right: input.origin_x + input.width,
            bottom: input.origin_y + input.height,
        }
    } else {
        lrect(0, 0)
    };
    // SAFETY: all-zero is a valid PF_CheckoutResult.
    *result = unsafe { std::mem::zeroed() };
    result.result_rect = bounds;
    result.max_result_rect = bounds;
    result.par = ae::PF_RationalScale { num: 1, den: 1 };
    result.ref_width = bounds.right - bounds.left;
    result.ref_height = bounds.bottom - bounds.top;
    frame.checkouts.push((checkout_id, own));
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn guid_mix_in(
    _: ae::PF_ProgPtr,
    _: ae::A_u_long,
    _: *const c_void,
) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn checkout_layer_pixels(
    effect_ref: ae::PF_ProgPtr,
    checkout_id: ae::A_long,
    pixels: *mut *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: `effect_ref` is this command's `Call`.
    let frame = unsafe { call(effect_ref) }.frame.as_mut();
    // SAFETY: `pixels` is the plug-in's out pointer.
    match (frame, unsafe { pixels.as_mut() }) {
        (Some(frame), Some(out)) => match frame.checkouts.iter().find(|c| c.0 == checkout_id) {
            Some(&(_, own)) => {
                // A layer parameter set to none has no pixels.
                *out = if own {
                    &raw mut frame.input
                } else {
                    std::ptr::null_mut()
                };
                ae::PF_Err_NONE as ae::PF_Err
            }
            None => ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err,
        },
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err,
    }
}

unsafe extern "C" fn checkin_layer_pixels(_: ae::PF_ProgPtr, _: ae::A_long) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn checkout_output(
    effect_ref: ae::PF_ProgPtr,
    output: *mut *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: `effect_ref` is this command's `Call`.
    let frame = unsafe { call(effect_ref) }.frame.as_mut();
    // SAFETY: `output` is the plug-in's out pointer.
    match (frame, unsafe { output.as_mut() }) {
        (Some(frame), Some(out)) => {
            *out = &raw mut frame.output;
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err,
    }
}

unsafe extern "C" fn const_sequence_data(
    effect_ref: ae::PF_ProgPtr,
    sequence: *mut ae::PF_ConstHandle,
) -> ae::PF_Err {
    // SAFETY: `sequence` is the plug-in's out handle.
    match unsafe { sequence.as_mut() } {
        Some(out) => {
            // SAFETY: `effect_ref` is this command's `Call`.
            *out = unsafe { call(effect_ref) }.sequence.cast();
            ae::PF_Err_NONE as ae::PF_Err
        }
        None => ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err,
    }
}

/// AEGP_GetEffectLayer: the effect's layer, a handle to the frame's
/// timing (there is a layer only while a frame renders).
unsafe extern "C" fn effect_layer(
    effect_ref: ae::PF_ProgPtr,
    layer: *mut ae::AEGP_LayerH,
) -> ae::A_Err {
    // SAFETY: `effect_ref` is this command's `Call`; `layer` the plug-in's
    // out handle.
    let (frame, out) = unsafe { (call(effect_ref).frame.as_mut(), layer.as_mut()) };
    match (frame, out) {
        (Some(frame), Some(out)) => {
            *out = (&raw mut frame.when).cast();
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

/// The PF Color Settings suite: stubs, but for the functions given (slots
/// of AEGP_ColorSettingsSuite5, the suite's version 6).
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
        AEGP_GetNewEffectForEffect: missing!(PFInterfaceSuite.AEGP_GetNewEffectForEffect),
        AEGP_ConvertEffectToCompTime: missing!(PFInterfaceSuite.AEGP_ConvertEffectToCompTime),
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
        table[15] = std::mem::transmute::<InPoint, Stub>(layer_in_point);
        table[16] = std::mem::transmute::<InPoint, Stub>(layer_duration);
    }
    table
});

unsafe extern "C" fn abort(_: ae::PF_ProgPtr) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn progress(_: ae::PF_ProgPtr, _: ae::A_long, _: ae::A_long) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

/// What iterating does with a destination pixel whose source pixel is
/// outside the source.
#[derive(Clone, Copy, PartialEq)]
enum Outside {
    /// Leaves it out (AE's iterate and iterate_origin).
    Skip,
    /// Passes a transparent source pixel (iterate_origin_non_clip_src).
    Transparent,
}

/// Iterates `area` of `dst` (all of it when null), calling `pix` with the
/// pixels of `src` (`dst`'s own when null) `origin` away.
///
/// # Safety
/// The worlds describe valid pixel memory of `P` pixels.
unsafe fn iterate_world<P>(
    src: *mut ae::PF_EffectWorld,
    area: *const ae::PF_Rect,
    origin: [i32; 2],
    outside: Outside,
    refcon: *mut c_void,
    pix: unsafe extern "C" fn(*mut c_void, ae::A_long, ae::A_long, *mut P, *mut P) -> ae::PF_Err,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: the caller guarantees valid worlds.
    let (dst, src) = unsafe { (&*dst, src.as_ref().unwrap_or(&*dst)) };
    // SAFETY: `area` is null or a rect.
    let (left, top, right, bottom) = match unsafe { area.as_ref() } {
        Some(r) => (r.left, r.top, r.right, r.bottom),
        None => (0, 0, dst.width, dst.height),
    };
    let (right, bottom) = (right.min(dst.width), bottom.min(dst.height));
    let at = |w: &ae::PF_EffectWorld, x: i32, y: i32| {
        let offset = y as isize * w.rowbytes as isize + x as isize * size_of::<P>() as isize;
        // SAFETY: callers pass (x, y) inside `w`.
        unsafe { w.data.cast::<u8>().offset(offset).cast::<P>() }
    };
    for y in top.max(0)..bottom {
        for x in left.max(0)..right {
            let (sx, sy) = (x + origin[0], y + origin[1]);
            // SAFETY: all-zero is a transparent pixel of every format.
            let mut clear: P = unsafe { std::mem::zeroed() };
            let from = if sx >= 0 && sy >= 0 && sx < src.width && sy < src.height {
                at(src, sx, sy)
            } else if outside == Outside::Transparent {
                &raw mut clear
            } else {
                continue;
            };
            // SAFETY: both pointers address pixels.
            let err = unsafe { pix(refcon, x, y, from, at(dst, x, y)) };
            if err != 0 {
                return err;
            }
        }
    }
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn iterate8(
    _: *mut ae::PF_InData,
    _: ae::A_long,
    _: ae::A_long,
    src: *mut ae::PF_EffectWorld,
    area: *const ae::PF_Rect,
    refcon: *mut c_void,
    pix: ae::PF_IteratePixel8Func,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    let Some(pix) = pix else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    // SAFETY: the plug-in passes worlds the host gave it.
    unsafe { iterate_world(src, area, [0, 0], Outside::Skip, refcon, pix, dst) }
}

unsafe extern "C" fn iterate16(
    _: *mut ae::PF_InData,
    _: ae::A_long,
    _: ae::A_long,
    src: *mut ae::PF_EffectWorld,
    area: *const ae::PF_Rect,
    refcon: *mut c_void,
    pix: ae::PF_IteratePixel16Func,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    let Some(pix) = pix else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    // SAFETY: the plug-in passes worlds the host gave it.
    unsafe { iterate_world(src, area, [0, 0], Outside::Skip, refcon, pix, dst) }
}

/// Pixel (`x`, `y`) of `world` as ARGB, 0–1 (float worlds as they are).
///
/// # Safety
/// The pixel is inside the world.
unsafe fn load_pixel(world: &ae::PF_EffectWorld, x: i32, y: i32) -> [f32; 4] {
    let format = world_format(world);
    let at = y as usize * world.rowbytes as usize + x as usize * pixel_bytes(format);
    // SAFETY: the caller keeps (x, y) inside the world.
    unsafe {
        let p = world.data.cast::<u8>().add(at);
        match format {
            ARGB128 => std::array::from_fn(|k| p.cast::<f32>().add(k).read_unaligned()),
            ARGB64 => std::array::from_fn(|k| {
                f32::from(p.cast::<u16>().add(k).read_unaligned()) / 32768.0
            }),
            _ => std::array::from_fn(|k| f32::from(*p.add(k)) / 255.0),
        }
    }
}

/// Sets pixel (`x`, `y`) of `world` to ARGB `v` (0–1).
///
/// # Safety
/// The pixel is inside the world.
unsafe fn store_pixel(world: &ae::PF_EffectWorld, x: i32, y: i32, v: [f32; 4]) {
    let format = world_format(world);
    let at = y as usize * world.rowbytes as usize + x as usize * pixel_bytes(format);
    // SAFETY: the caller keeps (x, y) inside the world.
    unsafe {
        let p = world.data.cast::<u8>().add(at);
        for (k, v) in v.into_iter().enumerate() {
            match format {
                ARGB128 => p.cast::<f32>().add(k).write_unaligned(v),
                ARGB64 => p
                    .cast::<u16>()
                    .add(k)
                    .write_unaligned((v.clamp(0.0, 1.0) * 32768.0).round() as u16),
                _ => *p.add(k) = (v.clamp(0.0, 1.0) * 255.0).round() as u8,
            }
        }
    }
}

fn whole(world: &ae::PF_EffectWorld) -> ae::PF_Rect {
    ae::PF_Rect {
        left: 0,
        top: 0,
        right: world.width,
        bottom: world.height,
    }
}

/// PF_COPY / copy_hq: `src_r` of `src` into `dst_r` of `dst` (whole worlds
/// when null), scaled to fit (nearest pixel, or bilinear when `smooth`).
///
/// # Safety
/// The worlds are valid; the rects null or rects.
unsafe fn copy_world(
    src: *mut ae::PF_EffectWorld,
    dst: *mut ae::PF_EffectWorld,
    src_r: *const ae::PF_Rect,
    dst_r: *const ae::PF_Rect,
    smooth: bool,
) -> ae::PF_Err {
    // SAFETY: the caller guarantees the pointers.
    let (Some(src), Some(dst)) = (unsafe { src.as_ref() }, unsafe { dst.as_ref() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    // SAFETY: as above.
    let (s, d) = unsafe {
        (
            src_r.as_ref().copied().unwrap_or(whole(src)),
            dst_r.as_ref().copied().unwrap_or(whole(dst)),
        )
    };
    let s = ae::PF_Rect {
        left: s.left.max(0),
        top: s.top.max(0),
        right: s.right.min(src.width),
        bottom: s.bottom.min(src.height),
    };
    let (sw, sh, dw, dh) = (
        s.right - s.left,
        s.bottom - s.top,
        d.right - d.left,
        d.bottom - d.top,
    );
    if sw <= 0 || sh <= 0 || dw <= 0 || dh <= 0 {
        return ae::PF_Err_NONE as ae::PF_Err;
    }
    let (x0, x1) = (d.left.max(0), d.right.min(dst.width));
    let (y0, y1) = (d.top.max(0), d.bottom.min(dst.height));
    let format = world_format(src);
    if (sw, sh) == (dw, dh) && format == world_format(dst) {
        let px = pixel_bytes(format);
        for y in y0..y1 {
            let sy = s.top + y - d.top;
            let sx = s.left + x0 - d.left;
            // SAFETY: both spans are inside their worlds; `copy` allows overlap.
            unsafe {
                std::ptr::copy(
                    src.data
                        .cast::<u8>()
                        .add(sy as usize * src.rowbytes as usize + sx as usize * px),
                    dst.data
                        .cast::<u8>()
                        .add(y as usize * dst.rowbytes as usize + x0 as usize * px),
                    (x1 - x0).max(0) as usize * px,
                );
            }
        }
        return ae::PF_Err_NONE as ae::PF_Err;
    }
    let (fx, fy) = (sw as f32 / dw as f32, sh as f32 / dh as f32);
    for y in y0..y1 {
        let v = s.top as f32 + (y - d.top) as f32 * fy + 0.5 * fy - 0.5;
        for x in x0..x1 {
            let u = s.left as f32 + (x - d.left) as f32 * fx + 0.5 * fx - 0.5;
            let clamp_x = |x: f32| (x as i32).clamp(s.left, s.right - 1);
            let clamp_y = |y: f32| (y as i32).clamp(s.top, s.bottom - 1);
            // SAFETY: every sampled pixel is clamped into `s`, inside `src`;
            // (x, y) is inside `dst`.
            unsafe {
                let p = if smooth {
                    let (u0, v0) = (u.floor(), v.floor());
                    let (tx, ty) = (u - u0, v - v0);
                    let c = |du: f32, dv: f32| load_pixel(src, clamp_x(u0 + du), clamp_y(v0 + dv));
                    let (a, b, c0, c1) = (c(0.0, 0.0), c(1.0, 0.0), c(0.0, 1.0), c(1.0, 1.0));
                    std::array::from_fn(|k| {
                        let top = a[k] + (b[k] - a[k]) * tx;
                        let bottom = c0[k] + (c1[k] - c0[k]) * tx;
                        top + (bottom - top) * ty
                    })
                } else {
                    load_pixel(src, clamp_x(u.round()), clamp_y(v.round()))
                };
                store_pixel(dst, x, y, p);
            }
        }
    }
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn copy(
    _: ae::PF_ProgPtr,
    src: *mut ae::PF_EffectWorld,
    dst: *mut ae::PF_EffectWorld,
    src_r: *mut ae::PF_Rect,
    dst_r: *mut ae::PF_Rect,
) -> ae::PF_Err {
    // SAFETY: the plug-in passes worlds the host gave it, and null or rects.
    unsafe { copy_world(src, dst, src_r, dst_r, false) }
}

unsafe extern "C" fn copy_hq(
    _: ae::PF_ProgPtr,
    src: *mut ae::PF_EffectWorld,
    dst: *mut ae::PF_EffectWorld,
    src_r: *mut ae::PF_Rect,
    dst_r: *mut ae::PF_Rect,
) -> ae::PF_Err {
    // SAFETY: as in `copy`.
    unsafe { copy_world(src, dst, src_r, dst_r, true) }
}

/// Fills `rect` of `world` (all of it when null) with ARGB `color`.
///
/// # Safety
/// `world` is valid, `rect` null or a rect.
unsafe fn fill_world(
    world: *mut ae::PF_EffectWorld,
    rect: *const ae::PF_Rect,
    color: [f32; 4],
) -> ae::PF_Err {
    // SAFETY: the caller guarantees the pointers.
    let Some(world) = (unsafe { world.as_ref() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    // SAFETY: as above.
    let r = unsafe { rect.as_ref() }.copied().unwrap_or(whole(world));
    for y in r.top.max(0)..r.bottom.min(world.height) {
        for x in r.left.max(0)..r.right.min(world.width) {
            // SAFETY: (x, y) is inside the world.
            unsafe { store_pixel(world, x, y, color) };
        }
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// A fill colour, transparent black when null.
///
/// # Safety
/// `color` is null or a pixel.
unsafe fn fill_color<P: Copy>(color: *const P, argb: impl Fn(P) -> [f32; 4]) -> [f32; 4] {
    // SAFETY: the caller guarantees the pointer.
    unsafe { color.as_ref() }.map_or([0.0; 4], |c| argb(*c))
}

unsafe extern "C" fn fill8(
    _: ae::PF_ProgPtr,
    color: *const ae::PF_Pixel,
    rect: *const ae::PF_Rect,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: the plug-in passes null or a pixel, null or a rect, a world.
    unsafe {
        let c = fill_color(color, |c| {
            [c.alpha, c.red, c.green, c.blue].map(|v| f32::from(v) / 255.0)
        });
        fill_world(world, rect, c)
    }
}

unsafe extern "C" fn fill16(
    _: ae::PF_ProgPtr,
    color: *const ae::PF_Pixel16,
    rect: *const ae::PF_Rect,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: as in `fill8`.
    unsafe {
        let c = fill_color(color, |c| {
            [c.alpha, c.red, c.green, c.blue].map(|v| f32::from(v) / 32768.0)
        });
        fill_world(world, rect, c)
    }
}

unsafe extern "C" fn fill_float(
    _: ae::PF_ProgPtr,
    color: *const ae::PF_PixelFloat,
    rect: *const ae::PF_Rect,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: as in `fill8`.
    unsafe {
        let c = fill_color(color, |c| [c.alpha, c.red, c.green, c.blue]);
        fill_world(world, rect, c)
    }
}

static WORLD_TRANSFORM_SUITE: std::sync::LazyLock<ae::PF_WorldTransformSuite1> =
    std::sync::LazyLock::new(|| ae::PF_WorldTransformSuite1 {
        composite_rect: missing!(WorldTransformSuite.composite_rect),
        blend: missing!(WorldTransformSuite.blend),
        convolve: missing!(WorldTransformSuite.convolve),
        copy: Some(copy),
        copy_hq: Some(copy_hq),
        transfer_rect: missing!(WorldTransformSuite.transfer_rect),
        transform_world: missing!(WorldTransformSuite.transform_world),
    });

static FILL_MATTE_SUITE: std::sync::LazyLock<ae::PF_FillMatteSuite2> =
    std::sync::LazyLock::new(|| ae::PF_FillMatteSuite2 {
        fill: Some(fill8),
        fill16: Some(fill16),
        fill_float: Some(fill_float),
        premultiply: missing!(FillMatteSuite.premultiply),
        premultiply_color: missing!(FillMatteSuite.premultiply_color),
        premultiply_color16: missing!(FillMatteSuite.premultiply_color16),
        premultiply_color_float: missing!(FillMatteSuite.premultiply_color_float),
    });

/// The point's offset, `[0, 0]` when null.
///
/// # Safety
/// `origin` is null or a point.
unsafe fn offset(origin: *const ae::PF_Point) -> [i32; 2] {
    // SAFETY: the caller guarantees the pointer.
    unsafe { origin.as_ref() }.map_or([0, 0], |o| [o.h, o.v])
}

macro_rules! iterate_origin {
    ($name:ident, $pix:ty, $outside:expr) => {
        unsafe extern "C" fn $name(
            _: *mut ae::PF_InData,
            _: ae::A_long,
            _: ae::A_long,
            src: *mut ae::PF_EffectWorld,
            area: *const ae::PF_Rect,
            origin: *const ae::PF_Point,
            refcon: *mut c_void,
            pix: $pix,
            dst: *mut ae::PF_EffectWorld,
        ) -> ae::PF_Err {
            let Some(pix) = pix else {
                return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
            };
            // SAFETY: the plug-in passes worlds the host gave it, null or a
            // point.
            unsafe { iterate_world(src, area, offset(origin), $outside, refcon, pix, dst) }
        }
    };
}

iterate_origin!(iterate_origin8, ae::PF_IteratePixel8Func, Outside::Skip);
iterate_origin!(iterate_origin16, ae::PF_IteratePixel16Func, Outside::Skip);
iterate_origin!(
    iterate_origin_float,
    ae::PF_IteratePixelFloatFunc,
    Outside::Skip
);
iterate_origin!(
    iterate_origin_non_clip8,
    ae::PF_IteratePixel8Func,
    Outside::Transparent
);
iterate_origin!(
    iterate_origin_non_clip16,
    ae::PF_IteratePixel16Func,
    Outside::Transparent
);
iterate_origin!(
    iterate_origin_non_clip_float,
    ae::PF_IteratePixelFloatFunc,
    Outside::Transparent
);

/// PF_ITERATE_LUT (8 bits): each channel through its table (null: as is).
unsafe extern "C" fn iterate_lut(
    _: *mut ae::PF_InData,
    _: ae::A_long,
    _: ae::A_long,
    src: *mut ae::PF_EffectWorld,
    area: *const ae::PF_Rect,
    a: *mut ae::A_u_char,
    r: *mut ae::A_u_char,
    g: *mut ae::A_u_char,
    b: *mut ae::A_u_char,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    let luts = [a, r, g, b];
    unsafe extern "C" fn through(
        refcon: *mut c_void,
        _: ae::A_long,
        _: ae::A_long,
        from: *mut ae::PF_Pixel,
        to: *mut ae::PF_Pixel,
    ) -> ae::PF_Err {
        // SAFETY: `refcon` is the four tables; the pixels are the worlds'.
        unsafe {
            let luts = &*refcon.cast::<[*mut ae::A_u_char; 4]>();
            let p = *from;
            let map = |lut: *mut ae::A_u_char, v: u8| {
                lut.as_ref().map_or(v, |_| *lut.add(usize::from(v)))
            };
            *to = ae::PF_Pixel {
                alpha: map(luts[0], p.alpha),
                red: map(luts[1], p.red),
                green: map(luts[2], p.green),
                blue: map(luts[3], p.blue),
            };
        }
        ae::PF_Err_NONE as ae::PF_Err
    }
    let refcon = std::ptr::from_ref(&luts).cast_mut().cast();
    // SAFETY: the plug-in passes worlds the host gave it and 256-entry tables.
    unsafe { iterate_world(src, area, [0, 0], Outside::Skip, refcon, through, dst) }
}

type GenericFn =
    unsafe extern "C" fn(*mut c_void, ae::A_long, ae::A_long, ae::A_long) -> ae::PF_Err;

/// PF_Iterate_Generic: `f` for each of `iterations` (once, on this thread,
/// for one per processor).
unsafe extern "C" fn iterate_generic(
    iterations: ae::A_long,
    refcon: *mut c_void,
    f: Option<GenericFn>,
) -> ae::PF_Err {
    let Some(f) = f else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    let n = if iterations == ae::PF_Iterations_ONCE_PER_PROCESSOR {
        1
    } else {
        iterations
    };
    for i in 0..n {
        // SAFETY: the plug-in's own function and refcon.
        let err = unsafe { f(refcon, 0, i, n) };
        if err != 0 {
            return err;
        }
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// `world` at (`x`, `y`), pixel centres on whole numbers: the nearest
/// pixel, or the four around it blended; outside is transparent.
fn sample_world(world: &ae::PF_EffectWorld, x: f64, y: f64, smooth: bool) -> [f32; 4] {
    let at = |px: i32, py: i32| {
        if px < 0 || py < 0 || px >= world.width || py >= world.height {
            [0.0; 4]
        } else {
            // SAFETY: (px, py) is inside the world.
            unsafe { load_pixel(world, px, py) }
        }
    };
    if !smooth {
        return at(x.round() as i32, y.round() as i32);
    }
    let (fx, fy) = (x.floor(), y.floor());
    let (tx, ty) = ((x - fx) as f32, (y - fy) as f32);
    let (x0, y0) = (fx as i32, fy as i32);
    let (a, b, c, d) = (
        at(x0, y0),
        at(x0 + 1, y0),
        at(x0, y0 + 1),
        at(x0 + 1, y0 + 1),
    );
    std::array::from_fn(|k| {
        let top = a[k] + (b[k] - a[k]) * tx;
        let bottom = c[k] + (d[k] - c[k]) * tx;
        top + (bottom - top) * ty
    })
}

/// The pixels of `world` within `rx`, `ry` of (`x`, `y`) averaged (the
/// nearest one when that box holds none); outside counts as transparent.
fn area_world(world: &ae::PF_EffectWorld, x: f64, y: f64, rx: f64, ry: f64) -> [f32; 4] {
    let (x0, x1) = ((x - rx).ceil() as i32, (x + rx).floor() as i32);
    let (y0, y1) = ((y - ry).ceil() as i32, (y + ry).floor() as i32);
    if x1 < x0 || y1 < y0 {
        return sample_world(world, x, y, false);
    }
    let mut sum = [0.0f32; 4];
    for py in y0..=y1 {
        for px in x0..=x1 {
            let p = sample_world(world, f64::from(px), f64::from(py), false);
            for k in 0..4 {
                sum[k] += p[k];
            }
        }
    }
    let n = ((x1 - x0 + 1) * (y1 - y0 + 1)) as f32;
    sum.map(|v| v / n)
}

#[derive(Clone, Copy)]
enum Sampling {
    Nearest,
    Bilinear,
    Area,
}

/// A sample of `params.src` at fixed-point (`x`, `y`) into `out`.
///
/// # Safety
/// `params` points to sampling parameters with a valid source world, `out`
/// to a pixel.
unsafe fn sample_into<P>(
    x: ae::PF_Fixed,
    y: ae::PF_Fixed,
    params: *const ae::PF_SampPB,
    out: *mut P,
    how: Sampling,
    pixel: fn([f32; 4]) -> P,
) -> ae::PF_Err {
    // SAFETY: the caller guarantees the pointers.
    let (Some(p), Some(out)) = (unsafe { params.as_ref() }, unsafe { out.as_mut() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    // SAFETY: as above.
    let Some(world) = (unsafe { p.src.as_ref() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    let (x, y) = (unfixed(x), unfixed(y));
    let v = match how {
        Sampling::Nearest => sample_world(world, x, y, false),
        Sampling::Bilinear => sample_world(world, x, y, true),
        Sampling::Area => area_world(world, x, y, unfixed(p.x_radius), unfixed(p.y_radius)),
    };
    *out = pixel(v);
    ae::PF_Err_NONE as ae::PF_Err
}

fn pixel8(v: [f32; 4]) -> ae::PF_Pixel {
    let c = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    ae::PF_Pixel {
        alpha: c(v[0]),
        red: c(v[1]),
        green: c(v[2]),
        blue: c(v[3]),
    }
}

fn pixel16(v: [f32; 4]) -> ae::PF_Pixel16 {
    let c = |x: f32| (x.clamp(0.0, 1.0) * 32768.0).round() as u16;
    ae::PF_Pixel16 {
        alpha: c(v[0]),
        red: c(v[1]),
        green: c(v[2]),
        blue: c(v[3]),
    }
}

fn pixel_float(v: [f32; 4]) -> ae::PF_PixelFloat {
    ae::PF_PixelFloat {
        alpha: v[0],
        red: v[1],
        green: v[2],
        blue: v[3],
    }
}

macro_rules! sampler {
    ($name:ident, $pixel:ty, $how:expr, $convert:expr) => {
        unsafe extern "C" fn $name(
            _: ae::PF_ProgPtr,
            x: ae::PF_Fixed,
            y: ae::PF_Fixed,
            params: *const ae::PF_SampPB,
            out: *mut $pixel,
        ) -> ae::PF_Err {
            // SAFETY: the plug-in passes its sampling parameters and pixel.
            unsafe { sample_into(x, y, params, out, $how, $convert) }
        }
    };
}

sampler!(nn_sample8, ae::PF_Pixel, Sampling::Nearest, pixel8);
sampler!(subpixel_sample8, ae::PF_Pixel, Sampling::Bilinear, pixel8);
sampler!(area_sample8, ae::PF_Pixel, Sampling::Area, pixel8);
sampler!(nn_sample16, ae::PF_Pixel16, Sampling::Nearest, pixel16);
sampler!(
    subpixel_sample16,
    ae::PF_Pixel16,
    Sampling::Bilinear,
    pixel16
);
sampler!(area_sample16, ae::PF_Pixel16, Sampling::Area, pixel16);
sampler!(
    nn_sample_float,
    ae::PF_PixelFloat,
    Sampling::Nearest,
    pixel_float
);
sampler!(
    subpixel_sample_float,
    ae::PF_PixelFloat,
    Sampling::Bilinear,
    pixel_float
);
sampler!(
    area_sample_float,
    ae::PF_PixelFloat,
    Sampling::Area,
    pixel_float
);

/// PF_BEGIN_SAMPLING / PF_END_SAMPLING: nothing to set up.
unsafe extern "C" fn sampling_bracket(
    _: ae::PF_ProgPtr,
    _: ae::PF_Quality,
    _: ae::PF_ModeFlags,
    _: *mut ae::PF_SampPB,
) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

/// PF_PREMULTIPLY: colour times alpha (`forward`), or divided by it.
unsafe extern "C" fn premultiply(
    _: ae::PF_ProgPtr,
    forward: ae::A_long,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: the plug-in passes a world the host gave it.
    let Some(world) = (unsafe { world.as_ref() }) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    for y in 0..world.height {
        for x in 0..world.width {
            // SAFETY: (x, y) is inside the world.
            unsafe {
                let [a, r, g, b] = load_pixel(world, x, y);
                let f = if forward != 0 {
                    a
                } else if a > 0.0 {
                    1.0 / a
                } else {
                    0.0
                };
                store_pixel(world, x, y, [a, r * f, g * f, b * f]);
            }
        }
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// PF_GET_PIXEL_DATA8 / 16: a world's pixels, when they are that deep.
///
/// # Safety
/// `world` is null or a world; `out` null or the plug-in's out pointer.
unsafe fn pixel_data<P>(
    world: *mut ae::PF_EffectWorld,
    pixels: ae::PF_PixelPtr,
    format: u32,
    out: *mut *mut P,
) -> ae::PF_Err {
    // SAFETY: the caller guarantees the pointers.
    match unsafe { (world.as_ref(), out.as_mut()) } {
        (Some(w), Some(out)) if world_format(w) == format => {
            *out = if pixels.is_null() { w.data } else { pixels }.cast();
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err,
    }
}

unsafe extern "C" fn pixel_data8(
    world: *mut ae::PF_EffectWorld,
    pixels: ae::PF_PixelPtr,
    out: *mut *mut ae::PF_Pixel8,
) -> ae::PF_Err {
    // SAFETY: as in `pixel_data`.
    unsafe { pixel_data(world, pixels, ARGB32, out) }
}

unsafe extern "C" fn pixel_data16(
    world: *mut ae::PF_EffectWorld,
    pixels: ae::PF_PixelPtr,
    out: *mut *mut ae::PF_Pixel16,
) -> ae::PF_Err {
    // SAFETY: as in `pixel_data`.
    unsafe { pixel_data(world, pixels, ARGB64, out) }
}

static SAMPLING8_SUITE: ae::PF_Sampling8Suite1 = ae::PF_Sampling8Suite1 {
    nn_sample: Some(nn_sample8),
    subpixel_sample: Some(subpixel_sample8),
    area_sample: Some(area_sample8),
};

static SAMPLING16_SUITE: ae::PF_Sampling16Suite1 = ae::PF_Sampling16Suite1 {
    nn_sample16: Some(nn_sample16),
    subpixel_sample16: Some(subpixel_sample16),
    area_sample16: Some(area_sample16),
};

static SAMPLING_FLOAT_SUITE: ae::PF_SamplingFloatSuite1 = ae::PF_SamplingFloatSuite1 {
    nn_sample_float: Some(nn_sample_float),
    subpixel_sample_float: Some(subpixel_sample_float),
    area_sample_float: Some(area_sample_float),
};

unsafe extern "C" fn iterate_float(
    _: *mut ae::PF_InData,
    _: ae::A_long,
    _: ae::A_long,
    src: *mut ae::PF_EffectWorld,
    area: *const ae::PF_Rect,
    refcon: *mut c_void,
    pix: ae::PF_IteratePixelFloatFunc,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    let Some(pix) = pix else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    // SAFETY: the plug-in passes worlds the host gave it.
    unsafe { iterate_world(src, area, [0, 0], Outside::Skip, refcon, pix, dst) }
}

static ITERATE8_SUITE: std::sync::LazyLock<ae::PF_Iterate8Suite2> =
    std::sync::LazyLock::new(|| ae::PF_Iterate8Suite2 {
        iterate: Some(iterate8),
        iterate_origin: Some(iterate_origin8),
        iterate_lut: Some(iterate_lut),
        iterate_origin_non_clip_src: Some(iterate_origin_non_clip8),
        iterate_generic: Some(iterate_generic),
    });

static ITERATE16_SUITE: std::sync::LazyLock<ae::PF_iterate16Suite2> =
    std::sync::LazyLock::new(|| ae::PF_iterate16Suite2 {
        iterate: Some(iterate16),
        iterate_origin: Some(iterate_origin16),
        iterate_origin_non_clip_src: Some(iterate_origin_non_clip16),
    });

static ITERATE_FLOAT_SUITE: std::sync::LazyLock<ae::PF_iterateFloatSuite2> =
    std::sync::LazyLock::new(|| ae::PF_iterateFloatSuite2 {
        iterate: Some(iterate_float),
        iterate_origin: Some(iterate_origin_float),
        iterate_origin_non_clip_src: Some(iterate_origin_non_clip_float),
    });

static SEQUENCE_DATA_SUITE: ae::PF_EffectSequenceDataSuite1 = ae::PF_EffectSequenceDataSuite1 {
    PF_GetConstSequenceData: Some(const_sequence_data),
};

// ---------------------------------------------------------------- the rest

/// The plug-in file this process serves (one per runner): where
/// `get_platform_data` says its code and resources are.
static PLUGIN_PATHS: std::sync::Mutex<Option<(PathBuf, PathBuf)>> = std::sync::Mutex::new(None);

unsafe extern "C" fn get_platform_data(
    _: ae::PF_ProgPtr,
    which: ae::PF_PlatDataID,
    data: *mut c_void,
) -> ae::PF_Err {
    let paths = PLUGIN_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    let (Some((exe, res)), false) = (paths.as_ref(), data.is_null()) else {
        return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
    };
    let path = match which as u32 {
        x if x == ae::PF_PlatData_EXE_FILE_PATH_W as u32 => exe,
        x if x == ae::PF_PlatData_RES_FILE_PATH_W as u32 => res,
        _ => {
            eprintln!("bae-aex-runner: platform data {which} is not provided");
            return ae::PF_Err_UNRECOGNIZED_PARAM_TYPE as ae::PF_Err;
        }
    };
    // UTF-16, NUL-terminated, in the plug-in's buffer of AEFX_MAX_PATH
    // units (260 on Windows, the smallest).
    let units: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .take(259)
        .chain(Some(0))
        .collect();
    // SAFETY: the plug-in passes a buffer of at least 260 UTF-16 units.
    unsafe { std::ptr::copy_nonoverlapping(units.as_ptr(), data.cast::<u16>(), units.len()) };
    ae::PF_Err_NONE as ae::PF_Err
}

// The C library's own: AE gives plug-ins these through `utils->ansi`.
#[cfg_attr(windows, link(name = "legacy_stdio_definitions"))]
unsafe extern "C" {
    fn atan(x: f64) -> f64;
    fn atan2(y: f64, x: f64) -> f64;
    fn ceil(x: f64) -> f64;
    fn cos(x: f64) -> f64;
    fn exp(x: f64) -> f64;
    fn fabs(x: f64) -> f64;
    fn floor(x: f64) -> f64;
    fn fmod(x: f64, y: f64) -> f64;
    fn hypot(x: f64, y: f64) -> f64;
    fn log(x: f64) -> f64;
    fn log10(x: f64) -> f64;
    fn pow(x: f64, y: f64) -> f64;
    fn sin(x: f64) -> f64;
    fn sqrt(x: f64) -> f64;
    fn tan(x: f64) -> f64;
    fn asin(x: f64) -> f64;
    fn acos(x: f64) -> f64;
    fn sprintf(buf: *mut c_char, format: *const c_char, ...) -> std::ffi::c_int;
    fn strcpy(dst: *mut c_char, src: *const c_char) -> *mut c_char;
}

fn util_callbacks() -> ae::_PF_UtilCallbacks {
    // SAFETY: an all-null callback table is a valid value; every slot is
    // filled in below.
    let mut u: ae::_PF_UtilCallbacks = unsafe { std::mem::zeroed() };
    u.begin_sampling = Some(sampling_bracket);
    u.subpixel_sample = Some(subpixel_sample8);
    u.area_sample = Some(area_sample8);
    u.end_sampling = Some(sampling_bracket);
    u.composite_rect = missing!(composite_rect);
    u.blend = missing!(blend);
    u.convolve = missing!(convolve);
    u.copy = Some(copy);
    u.fill = Some(fill8);
    u.gaussian_kernel = missing!(gaussian_kernel);
    u.premultiply = Some(premultiply);
    u.premultiply_color = missing!(premultiply_color);
    u.iterate_origin = Some(iterate_origin8);
    u.iterate_lut = Some(iterate_lut);
    u.transfer_rect = missing!(transfer_rect);
    u.transform_world = missing!(transform_world);
    u.get_callback_addr = missing!(get_callback_addr);
    u.app = missing!(app);
    u.get_platform_data = Some(get_platform_data);
    u.iterate_origin_non_clip_src = Some(iterate_origin_non_clip8);
    u.iterate_generic = Some(iterate_generic);
    u.subpixel_sample16 = Some(subpixel_sample16);
    u.area_sample16 = Some(area_sample16);
    u.fill16 = Some(fill16);
    u.premultiply_color16 = missing!(premultiply_color16);
    u.iterate_origin16 = Some(iterate_origin16);
    u.iterate_origin_non_clip_src16 = Some(iterate_origin_non_clip16);
    u.get_pixel_data8 = Some(pixel_data8);
    u.get_pixel_data16 = Some(pixel_data16);
    let c = &mut u.colorCB;
    c.RGBtoHLS = missing!(colorCB.RGBtoHLS);
    c.HLStoRGB = missing!(colorCB.HLStoRGB);
    c.RGBtoYIQ = missing!(colorCB.RGBtoYIQ);
    c.YIQtoRGB = missing!(colorCB.YIQtoRGB);
    c.Luminance = missing!(colorCB.Luminance);
    c.Hue = missing!(colorCB.Hue);
    c.Lightness = missing!(colorCB.Lightness);
    c.Saturation = missing!(colorCB.Saturation);
    let a = &mut u.ansi;
    a.atan = Some(atan);
    a.atan2 = Some(atan2);
    a.ceil = Some(ceil);
    a.cos = Some(cos);
    a.exp = Some(exp);
    a.fabs = Some(fabs);
    a.floor = Some(floor);
    a.fmod = Some(fmod);
    a.hypot = Some(hypot);
    a.log = Some(log);
    a.log10 = Some(log10);
    a.pow = Some(pow);
    a.sin = Some(sin);
    a.sqrt = Some(sqrt);
    a.tan = Some(tan);
    a.asin = Some(asin);
    a.acos = Some(acos);
    a.sprintf = Some(sprintf);
    a.strcpy = Some(strcpy);
    u.iterate = Some(iterate8);
    u.iterate16 = Some(iterate16);
    u.new_world = Some(util_new_world);
    u.dispose_world = Some(util_dispose_world);
    u.host_new_handle = Some(host_new_handle);
    u.host_lock_handle = Some(host_lock_handle);
    u.host_unlock_handle = Some(host_unlock_handle);
    u.host_dispose_handle = Some(host_dispose_handle);
    u.host_get_handle_size = Some(host_get_handle_size);
    u.host_resize_handle = Some(host_resize_handle);
    u
}

// ---------------------------------------------------------------- module

type EntryPoint = unsafe extern "C" fn(
    ae::PF_Cmd,
    *mut ae::PF_InData,
    *mut ae::PF_OutData,
    ae::PF_ParamList,
    *mut ae::PF_LayerDef,
    *mut c_void,
) -> ae::PF_Err;

/// One effect of a loaded plug-in, after global and parameter setup.
pub struct Module {
    entry: EntryPoint,
    pub descriptor: PluginDescriptor,
    utils: Box<ae::_PF_UtilCallbacks>,
    global: ae::PF_Handle,
    pub out_flags: u32,
    pub out_flags2: u32,
    /// Parameter definitions, the input layer first.
    params: Vec<ae::PF_ParamDef>,
    /// The strings `params` point to.
    _strings: Vec<CString>,
    // Last: the code stays loaded until everything above is gone.
    _library: libloading::Library,
}

impl Module {
    /// Loads effect `effect` of `path` and runs its global and parameter
    /// setup.
    pub fn load(path: &Path, effect: usize) -> Result<Module, Error> {
        let file = read_plugin(path)?;
        let descriptor = file
            .effects
            .get(effect)
            .cloned()
            .ok_or_else(|| load_error(format!("{}: no effect {effect}", path.display())))?;
        let symbol = descriptor
            .entry_points
            .iter()
            .find(|e| e.arch == ARCH)
            .ok_or_else(|| load_error(format!("{}: no {ARCH:?} code", path.display())))?
            .symbol
            .clone();
        let resources = if path.is_dir() {
            path.join("Contents/Resources")
        } else {
            path.to_owned()
        };
        *PLUGIN_PATHS.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((file.library.clone(), resources));
        // SAFETY: loading a plug-in runs its initialisers; that is what this
        // process is for.
        let library = unsafe { libloading::Library::new(&file.library) }.map_err(load_error)?;
        // SAFETY: the PiPL names this symbol as the effect's entry point.
        let entry: EntryPoint =
            *unsafe { library.get::<EntryPoint>(symbol.as_bytes()) }.map_err(load_error)?;
        let mut module = Module {
            entry,
            descriptor,
            utils: Box::new(util_callbacks()),
            global: std::ptr::null_mut(),
            out_flags: 0,
            out_flags2: 0,
            params: Vec::new(),
            _strings: Vec::new(),
            _library: library,
        };
        let out = module.command(
            ae::PF_Cmd_GLOBAL_SETUP as u32,
            "GLOBAL_SETUP",
            &mut Call::default(),
        )?;
        module.global = out.global_data;
        module.out_flags = out.out_flags as u32;
        module.out_flags2 = out.out_flags2 as u32;
        let mut setup = Call::default();
        // Param 0 is the layer the effect is on.
        // SAFETY: an all-zero PF_ParamDef is a valid layer param.
        setup.added.push(unsafe { std::mem::zeroed() });
        module.command(ae::PF_Cmd_PARAMS_SETUP as u32, "PARAMS_SETUP", &mut setup)?;
        module.params = setup.added;
        module._strings = setup.strings;
        Ok(module)
    }

    /// What the effect can do, from the flags it reported at global setup.
    pub fn caps(&self) -> EffectCaps {
        let f = |bit| self.out_flags & bit as u32 != 0;
        let g = |bit| self.out_flags2 & bit as u32 != 0;
        EffectCaps {
            smart_render: g(ae::PF_OutFlag2_SUPPORTS_SMART_RENDER),
            deep_color: f(ae::PF_OutFlag_DEEP_COLOR_AWARE),
            float_color: g(ae::PF_OutFlag2_FLOAT_COLOR_AWARE),
            gpu_render_f32: g(ae::PF_OutFlag2_SUPPORTS_GPU_RENDER_F32),
            gpu_directx: g(ae::PF_OutFlag2_SUPPORTS_DIRECTX_RENDERING),
            threaded_rendering: g(ae::PF_OutFlag2_SUPPORTS_THREADED_RENDERING),
            mutable_render_sequence_data: g(ae::PF_OutFlag2_MUTABLE_RENDER_SEQUENCE_DATA_SLOWER),
            get_flattened_sequence_data: g(ae::PF_OutFlag2_SUPPORTS_GET_FLATTENED_SEQUENCE_DATA),
            wide_time_input: f(ae::PF_OutFlag_WIDE_TIME_INPUT),
            automatic_wide_time_input: g(ae::PF_OutFlag2_AUTOMATIC_WIDE_TIME_INPUT),
            non_param_vary: f(ae::PF_OutFlag_NON_PARAM_VARY),
            pixel_independent: f(ae::PF_OutFlag_PIX_INDEPENDENT),
            uses_shutter_angle: f(ae::PF_OutFlag_I_USE_SHUTTER_ANGLE),
            uses_3d_camera: g(ae::PF_OutFlag2_I_USE_3D_CAMERA),
            uses_3d_lights: g(ae::PF_OutFlag2_I_USE_3D_LIGHTS),
            uses_comp_timecode: g(ae::PF_OutFlag2_I_USE_TIMECODE),
            depends_on_unreferenced_masks: g(ae::PF_OutFlag2_DEPENDS_ON_UNREFERENCED_MASKS),
            mix_guid_dependencies: g(ae::PF_OutFlag2_I_MIX_GUID_DEPENDENCIES),
            output_is_watermarked: g(ae::PF_OutFlag2_OUTPUT_IS_WATERMARKED),
            reveals_zero_alpha: g(ae::PF_OutFlag2_REVEALS_ZERO_ALPHA),
            preserves_fully_opaque_pixels: g(ae::PF_OutFlag2_PRESERVES_FULLY_OPAQUE_PIXELS),
            doesnt_need_empty_pixels: g(ae::PF_OutFlag2_DOESNT_NEED_EMPTY_PIXELS),
            query_dynamic_flags: g(ae::PF_OutFlag2_SUPPORTS_QUERY_DYNAMIC_FLAGS),
            expands_buffer: f(ae::PF_OutFlag_I_EXPAND_BUFFER),
            shrinks_buffer: f(ae::PF_OutFlag_I_SHRINK_BUFFER),
            uses_output_extent: f(ae::PF_OutFlag_USE_OUTPUT_EXTENT),
            writes_input_buffer: f(ae::PF_OutFlag_I_WRITE_INPUT_BUFFER),
            custom_ui: f(ae::PF_OutFlag_CUSTOM_UI),
            send_update_params_ui: f(ae::PF_OutFlag_SEND_UPDATE_PARAMS_UI),
            has_dialog: f(ae::PF_OutFlag_I_DO_DIALOG),
            param_group_start_collapsed: g(ae::PF_OutFlag2_PARAM_GROUP_START_COLLAPSED_FLAG),
            keep_resource_open: f(ae::PF_OutFlag_KEEP_RESOURCE_OPEN),
            has_external_dependencies: f(ae::PF_OutFlag_I_HAVE_EXTERNAL_DEPENDENCIES),
            obsolete: f(ae::PF_OutFlag_I_AM_OBSOLETE),
            deprecated: g(ae::PF_OutFlag2_I_AM_DEPRECATED),
            strings_utf8: false,
            audio: AudioCaps {
                effect_too: f(ae::PF_OutFlag_AUDIO_EFFECT_TOO),
                effect_only: f(ae::PF_OutFlag_AUDIO_EFFECT_ONLY),
                float_only: f(ae::PF_OutFlag_AUDIO_FLOAT_ONLY),
                iir: f(ae::PF_OutFlag_AUDIO_IIR),
                synthesizes: f(ae::PF_OutFlag_I_SYNTHESIZE_AUDIO),
                uses_audio: f(ae::PF_OutFlag_I_USE_AUDIO),
            },
        }
    }

    /// The parameters BAE shows (the input layer left out); arbitrary data
    /// with the plug-in's default flattened.
    pub fn params(&self) -> Vec<ParamDescriptor> {
        self.params
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, p)| {
                let mut d = descriptor(i as u32, p);
                if let ParamKind::ArbitraryData { default_flat, .. } = &mut d.kind {
                    // SAFETY: the definition is arbitrary data.
                    match self.flatten(i, unsafe { p.u.arb_d.dephault }) {
                        Ok(flat) => *default_flat = flat,
                        Err(e) => eprintln!(
                            "bae-aex-runner: {}: default not flattened: {e}",
                            d.name.as_str()
                        ),
                    }
                }
                d
            })
            .collect()
    }

    /// Runs the plug-in's arbitrary-data function `which` for parameter
    /// `index`; `fill` sets its arguments (given the parameter's refcon).
    fn arbitrary(
        &self,
        index: usize,
        which: u32,
        fill: impl FnOnce(&mut ae::PF_ArbParamsExtra, *mut c_void),
    ) -> Result<(), Error> {
        // SAFETY: the parameter is arbitrary data.
        let arb = unsafe { self.params[index].u.arb_d };
        // SAFETY: all-zero is a valid PF_ArbParamsExtra.
        let mut extra: ae::PF_ArbParamsExtra = unsafe { std::mem::zeroed() };
        extra.which_function = which as _;
        extra.id = arb.id;
        fill(&mut extra, arb.refconPV);
        let mut call = Call::default();
        let mut in_data = self.in_data(&mut call);
        self.run(
            ae::PF_Cmd_ARBITRARY_CALLBACK as u32,
            "ARBITRARY_CALLBACK",
            &mut in_data,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            (&raw mut extra).cast(),
        )
        .map(drop)
    }

    /// Parameter `index`'s data `handle`, flattened.
    fn flatten(&self, index: usize, handle: ae::PF_ArbitraryH) -> Result<Vec<u8>, Error> {
        let mut size: ae::A_u_long = 0;
        self.arbitrary(
            index,
            ae::PF_Arbitrary_FLAT_SIZE_FUNC as u32,
            |e, refcon| {
                e.u.flat_size_func_params.refconPV = refcon;
                e.u.flat_size_func_params.arbH = handle;
                e.u.flat_size_func_params.flat_data_sizePLu = &mut size;
            },
        )?;
        let mut flat = vec![0u8; size as usize];
        self.arbitrary(index, ae::PF_Arbitrary_FLATTEN_FUNC as u32, |e, refcon| {
            e.u.flatten_func_params.refconPV = refcon;
            e.u.flatten_func_params.arbH = handle;
            e.u.flatten_func_params.buf_sizeLu = size;
            e.u.flatten_func_params.flat_dataPV = flat.as_mut_ptr().cast();
        })?;
        Ok(flat)
    }

    /// Parameter `index`'s data from `flat`, in a new handle.
    fn unflatten(&self, index: usize, flat: &[u8]) -> Result<ae::PF_ArbitraryH, Error> {
        let mut handle: ae::PF_ArbitraryH = std::ptr::null_mut();
        self.arbitrary(
            index,
            ae::PF_Arbitrary_UNFLATTEN_FUNC as u32,
            |e, refcon| {
                e.u.unflatten_func_params.refconPV = refcon;
                e.u.unflatten_func_params.buf_sizeLu = flat.len() as _;
                e.u.unflatten_func_params.flat_dataPV = flat.as_ptr().cast();
                e.u.unflatten_func_params.arbPH = &mut handle;
            },
        )?;
        Ok(handle)
    }

    /// Lets the plug-in dispose the data the frame made.
    fn dispose_arbitrary(&self, made: Vec<(usize, ae::PF_ArbitraryH)>) {
        for (index, handle) in made {
            let disposed =
                self.arbitrary(index, ae::PF_Arbitrary_DISPOSE_FUNC as u32, |e, refcon| {
                    e.u.dispose_func_params.refconPV = refcon;
                    e.u.dispose_func_params.arbH = handle;
                });
            if let Err(e) = disposed {
                eprintln!("bae-aex-runner: arbitrary data not disposed: {e}");
            }
        }
    }

    fn in_data(&self, call: *mut Call) -> ae::PF_InData {
        // SAFETY: all-zero is a valid PF_InData; what the plug-in reads is
        // filled in below.
        let mut d: ae::PF_InData = unsafe { std::mem::zeroed() };
        d.inter.add_param = Some(add_param);
        d.inter.abort = Some(abort);
        d.inter.progress = Some(progress);
        d.inter.checkout_param = Some(checkout_param);
        d.inter.checkin_param = Some(checkin_param);
        d.inter.register_ui = Some(register_ui);
        d.inter.checkout_layer_audio = missing!(inter.checkout_layer_audio);
        d.inter.checkin_layer_audio = missing!(inter.checkin_layer_audio);
        d.inter.get_audio_data = missing!(inter.get_audio_data);
        d.utils = (&raw const *self.utils).cast_mut();
        d.effect_ref = call.cast();
        // SAFETY: the caller's `Call` outlives the command.
        d.sequence_data = unsafe { (*call).sequence };
        d.quality = ae::PF_Quality_HI as _;
        d.version = ae::PF_SpecVersion {
            major: ae::PF_PLUG_IN_VERSION as _,
            minor: ae::PF_PLUG_IN_SUBVERS as _,
        };
        d.appl_id = i32::from_be_bytes(*b"FXTC");
        d.num_params = self.params.len().max(1) as _;
        d.time_scale = 1;
        d.time_step = 1;
        d.local_time_step = 1;
        d.pixel_aspect_ratio = ae::PF_RationalScale { num: 1, den: 1 };
        d.downsample_x = ae::PF_RationalScale { num: 1, den: 1 };
        d.downsample_y = ae::PF_RationalScale { num: 1, den: 1 };
        d.global_data = self.global;
        d.pica_basicP = (&raw const BASIC_SUITE).cast_mut();
        d
    }

    fn command(
        &self,
        cmd: u32,
        name: &'static str,
        call: &mut Call,
    ) -> Result<ae::PF_OutData, Error> {
        let mut in_data = self.in_data(call);
        self.run(
            cmd,
            name,
            &mut in_data,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    }

    fn run(
        &self,
        cmd: u32,
        name: &'static str,
        in_data: &mut ae::PF_InData,
        params: ae::PF_ParamList,
        output: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> Result<ae::PF_OutData, Error> {
        // SAFETY: all-zero is a valid PF_OutData.
        let mut out: ae::PF_OutData = unsafe { std::mem::zeroed() };
        // SAFETY: the protocol call; every pointer is valid for its duration.
        let code =
            unsafe { (self.entry)(cmd as ae::PF_Cmd, in_data, &mut out, params, output, extra) };
        if code != ae::PF_Err_NONE as ae::PF_Err {
            return Err(Error::Plugin {
                command: name,
                code,
                message: c_text(&out.return_msg),
            });
        }
        Ok(out)
    }

    /// A new instance of the effect (its sequence setup).
    pub fn instance(&self) -> Result<Instance, Error> {
        let out = self.command(
            ae::PF_Cmd_SEQUENCE_SETUP as u32,
            "SEQUENCE_SETUP",
            &mut Call::default(),
        )?;
        Ok(Instance {
            sequence: out.sequence_data,
        })
    }

    /// The call and in-data of a frame of `instance` with the parameter
    /// `values` (one per parameter, the input layer left out).
    fn frame_call(
        &self,
        instance: &Instance,
        when: When,
        values: &[ParamValue],
        input: &mut World<'_>,
        output: &mut World<'_>,
    ) -> Result<Call, Error> {
        let mut defs = self.params.clone();
        defs[0].u.ld = input.layer();
        let mut arbitrary = Vec::new();
        for ((i, def), value) in defs.iter_mut().enumerate().skip(1).zip(values) {
            match value {
                ParamValue::Arbitrary(flat) if def.param_type == ae::PF_Param_ARBITRARY_DATA => {
                    match self.unflatten(i, flat) {
                        Ok(handle) => {
                            def.u.arb_d.value = handle;
                            arbitrary.push((i, handle));
                        }
                        Err(e) => {
                            self.dispose_arbitrary(arbitrary);
                            return Err(e);
                        }
                    }
                }
                _ => set_value(def, value),
            }
        }
        // Arbitrary data the frame does not set is the plug-in's default.
        for def in defs.iter_mut() {
            if def.param_type == ae::PF_Param_ARBITRARY_DATA {
                // SAFETY: the definition is arbitrary data.
                unsafe {
                    if def.u.arb_d.value.is_null() {
                        def.u.arb_d.value = def.u.arb_d.dephault;
                    }
                }
            }
        }
        Ok(Call {
            sequence: instance.sequence,
            frame: Some(FrameCall {
                when,
                defs,
                input: input.layer(),
                output: output.layer(),
                checkouts: Vec::new(),
                arbitrary,
            }),
            ..Call::default()
        })
    }

    /// After a frame's commands: disposes its data and says what the
    /// plug-in asked for that BAE does not give.
    fn end_frame<T>(&self, call: *mut Call, result: Result<T, Error>) -> Result<T, Error> {
        // SAFETY: the frame's commands are over; `call` is live.
        let (made, unsupported) = unsafe {
            (
                (*call)
                    .frame
                    .as_mut()
                    .map(|f| std::mem::take(&mut f.arbitrary))
                    .unwrap_or_default(),
                (*call).unsupported.take(),
            )
        };
        self.dispose_arbitrary(made);
        finish(result, unsupported)
    }

    fn frame_in_data(&self, call: *mut Call, when: When) -> ae::PF_InData {
        let (at, scale) = (when.at, when.scale);
        let mut in_data = self.in_data(call);
        // SAFETY: the caller's call has its frame.
        let input = unsafe { (*call).frame.as_ref().unwrap().input };
        in_data.current_time = at.time;
        in_data.time_step = at.step;
        in_data.local_time_step = at.step;
        in_data.time_scale = at.scale;
        let downsample = ae::PF_RationalScale {
            num: (scale * 65536.0).round() as i32,
            den: 65536,
        };
        in_data.downsample_x = downsample;
        in_data.downsample_y = downsample;
        in_data.width = input.width;
        in_data.height = input.height;
        // Where the layer's corner is in the input.
        in_data.pre_effect_source_origin_x = -input.origin_x;
        in_data.pre_effect_source_origin_y = -input.origin_y;
        in_data.extent_hint = ae::PF_Rect {
            left: 0,
            top: 0,
            right: input.width,
            bottom: input.height,
        };
        in_data
    }

    fn smart(&self) -> bool {
        self.out_flags2 & ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as u32 != 0
    }

    /// What `instance`'s output covers for all of `input` (in layer pixels)
    /// `when`: SmartFX effects say in SMART_PRE_RENDER, others draw over
    /// their input.
    pub fn bounds(
        &self,
        instance: &Instance,
        when: &When,
        values: &[ParamValue],
        input: Rect,
        depth: Depth,
    ) -> Result<Rect, Error> {
        if !self.smart() {
            return Ok(input);
        }
        let world = |pixels| World {
            width: input.width(),
            height: input.height(),
            depth,
            origin: [input.left, input.top],
            pixels,
        };
        let (mut a, mut b) = ([], []);
        let mut call = self.frame_call(
            instance,
            *when,
            values,
            &mut world(&mut a),
            &mut world(&mut b),
        )?;
        let call = &raw mut call;
        let mut in_data = self.frame_in_data(call, *when);
        let whole = ae::PF_LRect {
            left: input.left,
            top: input.top,
            right: input.right,
            bottom: input.bottom,
        };
        let pre = self.pre_render(&mut in_data, whole, depth);
        let pre = self.end_frame(call, pre)?;
        let max = pre.max_result_rect;
        let r = if max.right > max.left && max.bottom > max.top {
            max
        } else {
            pre.result_rect
        };
        Ok(Rect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
    }

    /// Renders `input` into `output` for `instance` with the parameter
    /// `values` (one per parameter, the input layer left out). `output`'s
    /// origin is where it sits in the input's pixels.
    pub fn render(
        &self,
        instance: &mut Instance,
        when: &When,
        values: &[ParamValue],
        input: &mut World<'_>,
        output: &mut World<'_>,
    ) -> Result<(), Error> {
        let mut call = self.frame_call(instance, *when, values, input, output)?;
        let call = &raw mut call;
        let mut in_data = self.frame_in_data(call, *when);
        // SAFETY: the frame was set above; `call` outlives every command.
        let frame = unsafe { (*call).frame.as_mut().unwrap() as *mut FrameCall };
        let rendered = if self.smart() {
            self.smart_render(&mut in_data, frame, input.depth)
        } else {
            self.render_frame(&mut in_data, frame)
        };
        self.end_frame(call, rendered)
    }

    /// A non-SmartFX render: FRAME_SETUP, RENDER, FRAME_SETDOWN.
    fn render_frame(
        &self,
        in_data: &mut ae::PF_InData,
        frame: *mut FrameCall,
    ) -> Result<(), Error> {
        // SAFETY: `frame` is the live call's frame.
        let (mut list, output) = unsafe {
            let list: Vec<*mut ae::PF_ParamDef> = (*frame)
                .defs
                .iter_mut()
                .map(|d| d as *mut _)
                .chain([std::ptr::null_mut()])
                .collect();
            (list, &raw mut (*frame).output)
        };
        let run = |cmd: u32, name, in_data: &mut ae::PF_InData, list: &mut Vec<_>| {
            self.run(
                cmd,
                name,
                in_data,
                list.as_mut_ptr(),
                output,
                std::ptr::null_mut(),
            )
        };
        let setup = run(
            ae::PF_Cmd_FRAME_SETUP as u32,
            "FRAME_SETUP",
            in_data,
            &mut list,
        )?;
        in_data.frame_data = setup.frame_data;
        let render = run(ae::PF_Cmd_RENDER as u32, "RENDER", in_data, &mut list);
        run(
            ae::PF_Cmd_FRAME_SETDOWN as u32,
            "FRAME_SETDOWN",
            in_data,
            &mut list,
        )?;
        render.map(drop)
    }

    /// SMART_PRE_RENDER for `rect`: what the plug-in will render, with its
    /// pre-render data (the caller deletes it with [`delete_pre_render`]).
    fn pre_render(
        &self,
        in_data: &mut ae::PF_InData,
        rect: ae::PF_LRect,
        depth: Depth,
    ) -> Result<ae::PF_PreRenderOutput, Error> {
        let mut input = ae::PF_PreRenderInput {
            output_request: request(rect),
            bitdepth: bitdepth(depth),
            gpu_data: std::ptr::null(),
            what_gpu: ae::PF_GPU_Framework_NONE as _,
            device_index: 0,
        };
        // SAFETY: all-zero is a valid PF_PreRenderOutput.
        let mut output: ae::PF_PreRenderOutput = unsafe { std::mem::zeroed() };
        let mut callbacks = ae::PF_PreRenderCallbacks {
            checkout_layer: Some(checkout_layer),
            GuidMixInPtr: Some(guid_mix_in),
        };
        let mut extra = ae::PF_PreRenderExtra {
            input: &mut input,
            output: &mut output,
            cb: &mut callbacks,
        };
        let ran = self.run(
            ae::PF_Cmd_SMART_PRE_RENDER as u32,
            "SMART_PRE_RENDER",
            in_data,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            (&raw mut extra).cast(),
        );
        if let Err(e) = ran {
            delete_pre_render(&output);
            return Err(e);
        }
        Ok(output)
    }

    /// A SmartFX render of the output world's rect: SMART_PRE_RENDER, the
    /// input layer checked out whole, SMART_RENDER of the part the plug-in
    /// said it renders; the rest of the output is transparent.
    fn smart_render(
        &self,
        in_data: &mut ae::PF_InData,
        frame: *mut FrameCall,
        depth: Depth,
    ) -> Result<(), Error> {
        // SAFETY: `frame` is the live call's frame.
        let target = unsafe { (*frame).output };
        let wanted = ae::PF_LRect {
            left: target.origin_x,
            top: target.origin_y,
            right: target.origin_x + target.width,
            bottom: target.origin_y + target.height,
        };
        let pre = self.pre_render(in_data, wanted, depth)?;
        // The plug-in's world: what it renders of the request, or all it
        // renders when it said it returns more.
        let extra = pre.flags as u32 & ae::PF_RenderOutputFlag_RETURNS_EXTRA_PIXELS as u32 != 0;
        let result = if extra {
            pre.result_rect
        } else {
            intersect(pre.result_rect, wanted)
        };
        let shown = intersect(result, wanted);
        // Another world than the output is rendered, then copied in.
        let part = (result.left, result.top, result.right, result.bottom)
            != (wanted.left, wanted.top, wanted.right, wanted.bottom);
        if part {
            let len = target.rowbytes as usize * target.height as usize;
            // SAFETY: `target` is the output frame.
            unsafe { std::ptr::write_bytes(target.data.cast::<u8>(), 0, len) };
        }
        if shown.right <= shown.left {
            delete_pre_render(&pre);
            return Ok(());
        }
        if part {
            // SAFETY: all-zero is a valid PF_EffectWorld.
            let mut own: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
            make_world(
                result.right - result.left,
                result.bottom - result.top,
                world_format(&target),
                &mut own,
            );
            own.origin_x = result.left;
            own.origin_y = result.top;
            // SAFETY: `frame` is the live call's frame.
            unsafe { (*frame).output = own };
        }
        let mut smart_input = ae::PF_SmartRenderInput {
            output_request: request(wanted),
            bitdepth: bitdepth(depth),
            pre_render_data: pre.pre_render_data,
            gpu_data: std::ptr::null(),
            what_gpu: ae::PF_GPU_Framework_NONE as _,
            device_index: 0,
        };
        let mut callbacks = ae::PF_SmartRenderCallbacks {
            checkout_layer_pixels: Some(checkout_layer_pixels),
            checkin_layer_pixels: Some(checkin_layer_pixels),
            checkout_output: Some(checkout_output),
        };
        let mut extra = ae::PF_SmartRenderExtra {
            input: &mut smart_input,
            cb: &mut callbacks,
        };
        let rendered = self.run(
            ae::PF_Cmd_SMART_RENDER as u32,
            "SMART_RENDER",
            in_data,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            (&raw mut extra).cast(),
        );
        delete_pre_render(&pre);
        if part {
            // SAFETY: `frame` is the live call's frame; its output is the
            // world made above; `shown` is inside it and inside `target`.
            unsafe {
                let mut own = (*frame).output;
                (*frame).output = target;
                let px = depth.pixel_bytes();
                let at = |w: &ae::PF_EffectWorld, y: i32| {
                    w.data.cast::<u8>().add(
                        (y - w.origin_y) as usize * w.rowbytes as usize
                            + (shown.left - w.origin_x) as usize * px,
                    )
                };
                for y in shown.top..shown.bottom {
                    std::ptr::copy_nonoverlapping(
                        at(&own, y),
                        at(&target, y),
                        (shown.right - shown.left) as usize * px,
                    );
                }
                free_world(&mut own);
            }
        }
        rendered.map(drop)
    }

    /// `instance` is no longer used (its sequence setdown).
    pub fn forget(&self, instance: Instance) {
        let mut call = Call::default();
        let mut in_data = self.in_data(&mut call);
        in_data.sequence_data = instance.sequence;
        let _ = self.run(
            ae::PF_Cmd_SEQUENCE_SETDOWN as u32,
            "SEQUENCE_SETDOWN",
            &mut in_data,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        let _ = self.command(
            ae::PF_Cmd_GLOBAL_SETDOWN as u32,
            "GLOBAL_SETDOWN",
            &mut Call::default(),
        );
    }
}

fn c_text(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Pixels the plug-in reads or writes: rows of ARGB without padding (`u8`,
/// or `u16` in AE's 0–32768 range).
pub struct World<'a> {
    pub width: u32,
    pub height: u32,
    pub depth: Depth,
    /// Where its first pixel is in the input's pixels.
    pub origin: [i32; 2],
    pub pixels: &'a mut [u8],
}

impl World<'_> {
    fn rowbytes(&self) -> i32 {
        (self.width as usize * self.depth.pixel_bytes()) as i32
    }

    fn layer(&mut self) -> ae::PF_LayerDef {
        // SAFETY: all-zero is a valid PF_LayerDef.
        let mut l: ae::PF_LayerDef = unsafe { std::mem::zeroed() };
        let format = match self.depth {
            Depth::Eight => ARGB32,
            Depth::Sixteen => ARGB64,
            Depth::Float => ARGB128,
        };
        l.world_flags = if format == ARGB64 {
            ae::PF_WorldFlag_DEEP as _
        } else {
            0
        };
        l.reserved_long1 = format as _;
        l.data = self.pixels.as_mut_ptr().cast();
        l.rowbytes = self.rowbytes();
        l.width = self.width as i32;
        l.height = self.height as i32;
        l.extent_hint = ae::PF_UnionableRect {
            left: 0,
            top: 0,
            right: self.width as i32,
            bottom: self.height as i32,
        };
        l.pix_aspect_ratio = ae::PF_RationalScale { num: 1, den: 1 };
        [l.origin_x, l.origin_y] = self.origin;
        l
    }
}

/// One use of the effect on a layer: its sequence data.
pub struct Instance {
    sequence: ae::PF_Handle,
}

fn fixed(v: f64) -> ae::PF_Fixed {
    (v * 65536.0).round() as ae::PF_Fixed
}

fn unfixed(v: ae::PF_Fixed) -> f64 {
    f64::from(v) / 65536.0
}

/// Puts `value` into a parameter definition.
fn set_value(def: &mut ae::PF_ParamDef, value: &ParamValue) {
    let t = def.param_type;
    // Each arm writes the union member of the definition's type.
    {
        match value {
            ParamValue::Int(v) if t == ae::PF_Param_SLIDER => def.u.sd.value = *v,
            ParamValue::Float(v) if t == ae::PF_Param_FLOAT_SLIDER => def.u.fs_d.value = *v,
            ParamValue::Float(v) if t == ae::PF_Param_FIX_SLIDER => def.u.fd.value = fixed(*v),
            ParamValue::Float(v) if t == ae::PF_Param_ANGLE => def.u.ad.value = fixed(*v),
            ParamValue::Bool(v) if t == ae::PF_Param_CHECKBOX => def.u.bd.value = *v as _,
            ParamValue::Color(c) if t == ae::PF_Param_COLOR => {
                let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                def.u.cd.value = ae::PF_Pixel {
                    alpha: byte(c[3]),
                    red: byte(c[0]),
                    green: byte(c[1]),
                    blue: byte(c[2]),
                };
            }
            ParamValue::Point(p) if t == ae::PF_Param_POINT => {
                def.u.td.x_value = fixed(p[0]);
                def.u.td.y_value = fixed(p[1]);
            }
            ParamValue::Point3(p) if t == ae::PF_Param_POINT_3D => {
                def.u.point3d_d.x_value = p[0];
                def.u.point3d_d.y_value = p[1];
                def.u.point3d_d.z_value = p[2];
            }
            ParamValue::Choice(v) if t == ae::PF_Param_POPUP => def.u.pd.value = *v as _,
            _ => {}
        }
    }
}

fn c_str(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: plug-ins give NUL-terminated strings.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// A parameter definition in BAE's words.
fn descriptor(index: u32, def: &ae::PF_ParamDef) -> ParamDescriptor {
    let t = def.param_type;
    let has = |flags: i32, bit: i64| i64::from(flags) & bit != 0;
    let display = |flags: i16| ValueDisplay {
        percent: flags as i32 & ae::PF_ValueDisplayFlag_PERCENT as i32 != 0,
        pixel: flags as i32 & ae::PF_ValueDisplayFlag_PIXEL as i32 != 0,
    };
    // SAFETY: each arm reads the union member of the definition's type.
    let kind = unsafe {
        let u = &def.u;
        match t {
            x if x == ae::PF_Param_LAYER => ParamKind::Layer {
                default_self: u.ld.dephault != 0,
            },
            x if x == ae::PF_Param_SLIDER => ParamKind::IntSlider {
                valid: (u.sd.valid_min, u.sd.valid_max),
                slider: (u.sd.slider_min, u.sd.slider_max),
                default: u.sd.dephault,
            },
            x if x == ae::PF_Param_FIX_SLIDER => ParamKind::FixedSlider {
                valid: (Fixed(u.fd.valid_min), Fixed(u.fd.valid_max)),
                slider: (Fixed(u.fd.slider_min), Fixed(u.fd.slider_max)),
                default: Fixed(u.fd.dephault),
                precision: u.fd.precision as u16,
                display: display(u.fd.display_flags),
            },
            x if x == ae::PF_Param_FLOAT_SLIDER => ParamKind::FloatSlider {
                valid: (f64::from(u.fs_d.valid_min), f64::from(u.fs_d.valid_max)),
                slider: (f64::from(u.fs_d.slider_min), f64::from(u.fs_d.slider_max)),
                default: f64::from(u.fs_d.dephault),
                precision: u.fs_d.precision as u16,
                display: display(u.fs_d.display_flags),
                want_phase: u.fs_d.fs_flags as i32 & ae::PF_FSliderFlag_WANT_PHASE as i32 != 0,
                curve_tolerance: u.fs_d.curve_tolerance,
            },
            x if x == ae::PF_Param_ANGLE => ParamKind::Angle {
                default: Fixed(u.ad.dephault),
            },
            x if x == ae::PF_Param_CHECKBOX => ParamKind::Checkbox {
                default: u.bd.dephault != 0,
                label: c_str(u.bd.u.nameptr),
            },
            x if x == ae::PF_Param_COLOR => ParamKind::Color {
                default_rgb8: [u.cd.dephault.red, u.cd.dephault.green, u.cd.dephault.blue],
            },
            x if x == ae::PF_Param_POINT => ParamKind::Point {
                default_percent: (unfixed(u.td.x_dephault), unfixed(u.td.y_dephault)),
                restrict_bounds: u.td.restrict_bounds != 0,
            },
            x if x == ae::PF_Param_POINT_3D => ParamKind::Point3D {
                default: [
                    u.point3d_d.x_dephault,
                    u.point3d_d.y_dephault,
                    u.point3d_d.z_dephault,
                ],
            },
            x if x == ae::PF_Param_POPUP => ParamKind::Popup {
                choices: parse_popup_choices(&c_str(u.pd.u.namesptr)),
                default: u.pd.dephault as u32,
            },
            x if x == ae::PF_Param_PATH => ParamKind::Path {
                default_mask: u.path_d.dephault as u32,
            },
            x if x == ae::PF_Param_GROUP_START => ParamKind::GroupStart,
            x if x == ae::PF_Param_GROUP_END => ParamKind::GroupEnd,
            x if x == ae::PF_Param_BUTTON => ParamKind::Button {
                label: c_str(u.button_d.u.namesptr),
            },
            x if x == ae::PF_Param_ARBITRARY_DATA => ParamKind::ArbitraryData {
                arb_type: u.arb_d.id as u16,
                default_flat: Vec::new(),
            },
            _ => ParamKind::NoData,
        }
    };
    let f = def.flags;
    let ui = def.ui_flags;
    // SAFETY: at setup the first union is the id.
    let id = unsafe { def.uu.id };
    let name = c_text(&def.name_do_not_use_directly);
    ParamDescriptor {
        index,
        disk_id: DiskId(if id > 0 { id as u32 } else { index }),
        name: ParamName::new(name).unwrap_or_else(|_| ParamName::new(format!("{index}")).unwrap()),
        kind,
        flags: ParamFlags {
            cannot_time_vary: has(f, ae::PF_ParamFlag_CANNOT_TIME_VARY as i64),
            cannot_interp: has(f, ae::PF_ParamFlag_CANNOT_INTERP as i64),
            collapse_twirly: has(f, ae::PF_ParamFlag_COLLAPSE_TWIRLY as i64),
            supervise: has(f, ae::PF_ParamFlag_SUPERVISE as i64),
            start_collapsed: has(f, ae::PF_ParamFlag_START_COLLAPSED as i64),
            use_value_for_old_projects: has(f, ae::PF_ParamFlag_USE_VALUE_FOR_OLD_PROJECTS as i64),
            layer_param_is_trackmatte: has(f, ae::PF_ParamFlag_LAYER_PARAM_IS_TRACKMATTE as i64),
            exclude_from_have_inputs_changed: has(
                f,
                ae::PF_ParamFlag_EXCLUDE_FROM_HAVE_INPUTS_CHANGED as i64,
            ),
            skip_reveal_when_unhidden: has(f, ae::PF_ParamFlag_SKIP_REVEAL_WHEN_UNHIDDEN as i64),
        },
        ui: ParamUiFlags {
            topic: has(ui, ae::PF_PUI_TOPIC as i64),
            control: has(ui, ae::PF_PUI_CONTROL as i64),
            std_control_only: has(ui, ae::PF_PUI_STD_CONTROL_ONLY as i64),
            no_ecw_ui: has(ui, ae::PF_PUI_NO_ECW_UI as i64),
            ecw_separator: has(ui, ae::PF_PUI_ECW_SEPARATOR as i64),
            disabled: has(ui, ae::PF_PUI_DISABLED as i64),
            dont_erase_topic: has(ui, ae::PF_PUI_DONT_ERASE_TOPIC as i64),
            dont_erase_control: has(ui, ae::PF_PUI_DONT_ERASE_CONTROL as i64),
            radio_button: has(ui, ae::PF_PUI_RADIO_BUTTON as i64),
            invisible: has(ui, ae::PF_PUI_INVISIBLE as i64),
        },
        custom_ui_size: (has(ui, ae::PF_PUI_TOPIC as i64) || has(ui, ae::PF_PUI_CONTROL as i64))
            .then_some((def.ui_width as u16, def.ui_height as u16)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An 8-bit world, one row: black, then white (both opaque).
    fn black_white() -> ae::PF_EffectWorld {
        // SAFETY: all-zero is a valid world; `make_world` fills it.
        let mut w: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
        make_world(2, 1, ARGB32, &mut w);
        // SAFETY: both pixels are inside the world.
        unsafe {
            store_pixel(&w, 0, 0, [1.0, 0.0, 0.0, 0.0]);
            store_pixel(&w, 1, 0, [1.0; 4]);
        }
        w
    }

    #[test]
    fn samples_blend_between_pixel_centres_and_fade_outside() {
        let mut w = black_white();
        // SAFETY: all-zero is valid sampling parameters; the source is set.
        let mut params: ae::PF_SampPB = unsafe { std::mem::zeroed() };
        params.src = &raw mut w;
        params.x_radius = fixed(1.0);
        let sample = |f: unsafe extern "C" fn(
            ae::PF_ProgPtr,
            ae::PF_Fixed,
            ae::PF_Fixed,
            *const ae::PF_SampPB,
            *mut ae::PF_Pixel,
        ) -> ae::PF_Err,
                      x: f64| {
            let mut out = ae::PF_Pixel {
                alpha: 0,
                red: 0,
                green: 0,
                blue: 0,
            };
            // SAFETY: `params` has a valid world; `out` is a pixel.
            unsafe { f(std::ptr::null_mut(), fixed(x), 0, &params, &mut out) };
            (out.alpha, out.red)
        };
        assert_eq!(sample(subpixel_sample8, 0.5), (255, 128));
        assert_eq!(sample(subpixel_sample8, -0.5), (128, 0));
        assert_eq!(sample(nn_sample8, 0.4), (255, 0));
        // Pixels 0 and 1 are within 1 of 0.5.
        assert_eq!(sample(area_sample8, 0.5), (255, 128));
        // SAFETY: `w` was made by `make_world`.
        unsafe { free_world(&mut w) };
    }

    #[test]
    fn premultiplying_and_back_keeps_the_colour() {
        let mut w = black_white();
        // SAFETY: the pixel is inside the world.
        unsafe { store_pixel(&w, 1, 0, [0.5, 1.0, 0.5, 0.0]) };
        // SAFETY: `w` is a valid world.
        unsafe { premultiply(std::ptr::null_mut(), 1, &mut w) };
        // SAFETY: the pixel is inside the world.
        let [a, r, g, _] = unsafe { load_pixel(&w, 1, 0) };
        assert_eq!((a, r), (128.0 / 255.0, 128.0 / 255.0));
        assert!((g - 64.0 / 255.0).abs() < 1.0 / 255.0);
        // SAFETY: as above.
        unsafe { premultiply(std::ptr::null_mut(), 0, &mut w) };
        // SAFETY: as above.
        assert_eq!(unsafe { load_pixel(&w, 1, 0) }[1], 1.0);
        // SAFETY: `w` was made by `make_world`.
        unsafe { free_world(&mut w) };
    }

    #[test]
    fn iterating_skips_pixels_outside_a_smaller_source() {
        let mut src = black_white();
        // SAFETY: all-zero is a valid world; `make_world` fills it.
        let mut dst: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
        make_world(4, 2, ARGB32, &mut dst);
        unsafe extern "C" fn count(
            refcon: *mut c_void,
            _: ae::A_long,
            _: ae::A_long,
            _: *mut ae::PF_Pixel,
            _: *mut ae::PF_Pixel,
        ) -> ae::PF_Err {
            // SAFETY: the refcon is the counter.
            unsafe { *refcon.cast::<u32>() += 1 };
            0
        }
        let mut n = 0u32;
        let refcon = (&raw mut n).cast();
        // SAFETY: both worlds are valid 8-bit worlds.
        unsafe {
            iterate_world(
                &mut src,
                std::ptr::null(),
                [0, 0],
                Outside::Skip,
                refcon,
                count,
                &mut dst,
            );
        }
        assert_eq!(n, 2);
        n = 0;
        // SAFETY: as above.
        unsafe {
            iterate_world(
                &mut src,
                std::ptr::null(),
                [1, 0],
                Outside::Transparent,
                refcon,
                count,
                &mut dst,
            );
        }
        assert_eq!(n, 8);
        // SAFETY: both were made by `make_world`.
        unsafe {
            free_world(&mut src);
            free_world(&mut dst);
        }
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
            layer: LayerTimes {
                start: 1.0,
                in_point: 2.0,
                out_point: 5.0,
                stretch: 2.0,
            },
            linear: false,
        };
        let layer: ae::AEGP_LayerH = (&raw mut when).cast();
        let ask = |f: unsafe extern "C" fn(
            ae::AEGP_LayerH,
            ae::AEGP_LTimeMode,
            *mut ae::A_Time,
        ) -> ae::A_Err,
                   mode: u32| {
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

    #[test]
    fn labels_survive_plug_ins_reusing_their_strings_after_add_param() {
        let mut call = Call::default();
        let effect_ref: ae::PF_ProgPtr = (&mut call as *mut Call).cast();
        let mut label = *b"Make Slower|Make Jaggy\0";
        let names = label.as_mut_ptr();
        // SAFETY: an all-zero PF_ParamDef is valid; the popup's members are set.
        let mut def: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
        def.param_type = ae::PF_Param_POPUP;
        def.u.pd.num_choices = 2;
        def.u.pd.u.namesptr = names.cast();
        // SAFETY: `effect_ref` is a live `Call`; `def` is a full definition.
        unsafe { add_param(effect_ref, 0, &mut def) };
        // SAFETY: `names` points into `label`. The plug-in reuses its buffer.
        unsafe { *names = 0 };
        let kind = descriptor(1, &call.added[0]).kind;
        assert!(
            matches!(&kind, ParamKind::Popup { choices, .. } if choices.len() == 2),
            "{kind:?}"
        );
    }
}
