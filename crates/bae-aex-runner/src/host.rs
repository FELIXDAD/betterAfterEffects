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
use bae_aex_host::ipc::{Depth, FrameTime};
use bae_aex_host::params::{
    DiskId, ParamDescriptor, ParamFlags, ParamKind, ParamName, ParamUiFlags, ParamValue,
    ValueDisplay, parse_popup_choices,
};
use bae_aex_host::pipl::PluginDescriptor;
use bae_aex_host::scan::ARCH;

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
        _ => None,
    };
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
#[derive(Default)]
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

unsafe extern "C" fn abort(_: ae::PF_ProgPtr) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn progress(_: ae::PF_ProgPtr, _: ae::A_long, _: ae::A_long) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

/// Iterates `area` of `dst` (all of it when null), calling `pix` with the
/// matching pixels of `src` (`dst`'s own when null).
///
/// # Safety
/// The worlds describe valid pixel memory of `P` pixels.
unsafe fn iterate_world<P>(
    src: *mut ae::PF_EffectWorld,
    area: *const ae::PF_Rect,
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
    for y in top.max(0)..bottom {
        for x in left.max(0)..right {
            let at = |w: &ae::PF_EffectWorld| {
                let offset =
                    y as isize * w.rowbytes as isize + x as isize * size_of::<P>() as isize;
                // SAFETY: (x, y) is inside both worlds.
                unsafe { w.data.cast::<u8>().offset(offset).cast::<P>() }
            };
            // SAFETY: both pointers address pixels of the worlds.
            let err = unsafe { pix(refcon, x, y, at(src), at(dst)) };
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
    unsafe { iterate_world(src, area, refcon, pix, dst) }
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
    unsafe { iterate_world(src, area, refcon, pix, dst) }
}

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

fn util_callbacks() -> ae::_PF_UtilCallbacks {
    // SAFETY: an all-null callback table is a valid value; every slot is
    // filled in below.
    let mut u: ae::_PF_UtilCallbacks = unsafe { std::mem::zeroed() };
    u.begin_sampling = missing!(begin_sampling);
    u.subpixel_sample = missing!(subpixel_sample);
    u.area_sample = missing!(area_sample);
    u.end_sampling = missing!(end_sampling);
    u.composite_rect = missing!(composite_rect);
    u.blend = missing!(blend);
    u.convolve = missing!(convolve);
    u.copy = missing!(copy);
    u.fill = missing!(fill);
    u.gaussian_kernel = missing!(gaussian_kernel);
    u.premultiply = missing!(premultiply);
    u.premultiply_color = missing!(premultiply_color);
    u.iterate_origin = missing!(iterate_origin);
    u.iterate_lut = missing!(iterate_lut);
    u.transfer_rect = missing!(transfer_rect);
    u.transform_world = missing!(transform_world);
    u.get_callback_addr = missing!(get_callback_addr);
    u.app = missing!(app);
    u.get_platform_data = Some(get_platform_data);
    u.iterate_origin_non_clip_src = missing!(iterate_origin_non_clip_src);
    u.iterate_generic = missing!(iterate_generic);
    u.subpixel_sample16 = missing!(subpixel_sample16);
    u.area_sample16 = missing!(area_sample16);
    u.fill16 = missing!(fill16);
    u.premultiply_color16 = missing!(premultiply_color16);
    u.iterate_origin16 = missing!(iterate_origin16);
    u.iterate_origin_non_clip_src16 = missing!(iterate_origin_non_clip_src16);
    u.get_pixel_data8 = missing!(get_pixel_data8);
    u.get_pixel_data16 = missing!(get_pixel_data16);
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

    /// The parameters BAE shows (the input layer left out).
    pub fn params(&self) -> Vec<ParamDescriptor> {
        self.params
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, p)| descriptor(i as u32, p))
            .collect()
    }

    fn in_data(&self, call: &mut Call) -> ae::PF_InData {
        // SAFETY: all-zero is a valid PF_InData; what the plug-in reads is
        // filled in below.
        let mut d: ae::PF_InData = unsafe { std::mem::zeroed() };
        d.inter.add_param = Some(add_param);
        d.inter.abort = Some(abort);
        d.inter.progress = Some(progress);
        d.inter.checkout_param = missing!(inter.checkout_param);
        d.inter.checkin_param = missing!(inter.checkin_param);
        d.inter.register_ui = Some(register_ui);
        d.inter.checkout_layer_audio = missing!(inter.checkout_layer_audio);
        d.inter.checkin_layer_audio = missing!(inter.checkin_layer_audio);
        d.inter.get_audio_data = missing!(inter.get_audio_data);
        d.utils = (&raw const *self.utils).cast_mut();
        d.effect_ref = (call as *mut Call).cast();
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
        )
    }

    fn run(
        &self,
        cmd: u32,
        name: &'static str,
        in_data: &mut ae::PF_InData,
        params: ae::PF_ParamList,
        output: *mut ae::PF_LayerDef,
    ) -> Result<ae::PF_OutData, Error> {
        // SAFETY: all-zero is a valid PF_OutData.
        let mut out: ae::PF_OutData = unsafe { std::mem::zeroed() };
        // SAFETY: the protocol call; every pointer is valid for its duration.
        let code = unsafe {
            (self.entry)(
                cmd as ae::PF_Cmd,
                in_data,
                &mut out,
                params,
                output,
                std::ptr::null_mut(),
            )
        };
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

    /// Renders `input` into `output` for `instance` with the parameter
    /// `values` (one per parameter, the input layer left out).
    pub fn render(
        &self,
        instance: &mut Instance,
        at: FrameTime,
        scale: f64,
        values: &[ParamValue],
        input: &mut World<'_>,
        output: &mut World<'_>,
    ) -> Result<(), Error> {
        let mut defs = self.params.clone();
        defs[0].u.ld = input.layer();
        for (def, value) in defs.iter_mut().skip(1).zip(values) {
            set_value(def, value);
        }
        let mut list: Vec<*mut ae::PF_ParamDef> = defs.iter_mut().map(|d| d as *mut _).collect();
        list.push(std::ptr::null_mut());
        let mut out_layer = output.layer();
        let mut call = Call::default();
        let mut in_data = self.in_data(&mut call);
        in_data.sequence_data = instance.sequence;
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
        in_data.width = input.width as i32;
        in_data.height = input.height as i32;
        in_data.extent_hint = ae::PF_Rect {
            left: 0,
            top: 0,
            right: input.width as i32,
            bottom: input.height as i32,
        };
        let frame = self.run(
            ae::PF_Cmd_FRAME_SETUP as u32,
            "FRAME_SETUP",
            &mut in_data,
            list.as_mut_ptr(),
            &mut out_layer,
        )?;
        in_data.frame_data = frame.frame_data;
        let render = self.run(
            ae::PF_Cmd_RENDER as u32,
            "RENDER",
            &mut in_data,
            list.as_mut_ptr(),
            &mut out_layer,
        );
        self.run(
            ae::PF_Cmd_FRAME_SETDOWN as u32,
            "FRAME_SETDOWN",
            &mut in_data,
            list.as_mut_ptr(),
            &mut out_layer,
        )?;
        render.map(drop)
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
    pub pixels: &'a mut [u8],
}

impl World<'_> {
    fn rowbytes(&self) -> i32 {
        (self.width as usize * self.depth.pixel_bytes()) as i32
    }

    fn layer(&mut self) -> ae::PF_LayerDef {
        // SAFETY: all-zero is a valid PF_LayerDef.
        let mut l: ae::PF_LayerDef = unsafe { std::mem::zeroed() };
        l.world_flags = match self.depth {
            Depth::Eight => 0,
            Depth::Sixteen => ae::PF_WorldFlag_DEEP as _,
        };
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
