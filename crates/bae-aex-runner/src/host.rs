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
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, Ordering};

use after_effects_sys as ae;
use bae_aex_host::binary::{self, PluginFile};
use bae_aex_host::caps::{AudioCaps, EffectCaps};
use bae_aex_host::geometry::Fixed;
use bae_aex_host::ipc::{
    Animation, CompInfo, CompLayer, Depth, FrameContext, FrameTime, LayerDetail, LayerInfo,
    LayerKind, LayerRender, LayerTime, MaskPath, NOT_PROVIDED, ParamKey, ParamKeys, PreRendered,
    ROW_ALIGN, Rect, Sound, SoundAsk, WORLD_SLACK,
};
use bae_aex_host::params::{
    DiskId, ParamDescriptor, ParamFlags, ParamKind, ParamName, ParamUiFlags, ParamValue,
    ValueDisplay, parse_popup_choices,
};
use bae_aex_host::pipl::{
    EntryPoint as Entry, MatchName, PluginDescriptor, PluginKind, SpecVersion,
};
use bae_aex_host::scan::ARCH;

use crate::sample::{Pixel, Source};
use crate::trace::{self, trace};

pub(crate) mod beside;
mod blur;
pub(crate) use blur::blur_all;
#[cfg(test)]
mod copy_test;
pub(crate) mod dialog;
pub(crate) mod events;
mod kept;
pub(crate) mod keys;
mod lists;
pub(crate) mod tree;
pub use keys::receive_keys;
pub use lists::receive_list;
pub use tree::receive_effects;
mod sound;
mod times;
#[cfg(test)]
mod transfer_test;

pub use dialog::{Asks, Frames, Pick};
pub use events::Editors;
pub use kept::Around;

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
    /// It did not start, after it asked for these suites and did not get them.
    Lacks { why: Box<Error>, suites: String },
    /// The plug-in asked more about the comp's layers than BAE sent.
    NeedsLayers(LayerDetail),
    /// The plug-in asked for a layer at another time only when it rendered.
    NeedsTimes,
    /// The plug-in asked for sounds BAE did not send.
    NeedsSounds(Vec<SoundAsk>),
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
            Error::Lacks { why, suites } => write!(f, "{why}; {NOT_PROVIDED}{suites}"),
            Error::NeedsLayers(_) => write!(f, "the plug-in asks about the comp's layers"),
            Error::NeedsTimes => write!(f, "the plug-in asks for a layer at another time"),
            Error::NeedsSounds(_) => write!(f, "the plug-in asks what a layer sounds like"),
        }
    }
}

impl Error {
    /// Whether the plug-in cancelled the command and said nothing else: AE has
    /// no picture then, and tells the user nothing.
    pub fn cancelled(&self) -> bool {
        matches!(self, Error::Plugin { code, message, .. }
            if *code == ae::PF_Interrupt_CANCEL as i32 && message.is_empty())
    }
}

impl std::error::Error for Error {}

fn load_error(e: impl fmt::Display) -> Error {
    Error::Load(e.to_string())
}

/// Loads a plug-in's code. On Windows the DLLs it needs are also looked for
/// in its own folder (Sapphire keeps them next to its `.aex`); a failure
/// says the system's reason, and which of them are not there.
///
/// # Safety
/// Runs the library's initialisers.
pub(crate) unsafe fn open_library(path: &Path) -> Result<libloading::Library, Error> {
    #[cfg(windows)]
    // SAFETY: as the caller accepts.
    let opened = unsafe {
        use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library};
        // Its libraries are found next to it, then where Windows looks,
        // then on PATH (where the runner put AE's folder).
        Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH)
    }
    .map(libloading::Library::from);
    #[cfg(not(windows))]
    // SAFETY: as the caller accepts.
    let opened = unsafe { libloading::Library::new(path) };
    opened.map_err(|e| {
        let mut said = format!("{}: {e}", path.display());
        if let Some(why) = std::error::Error::source(&e) {
            said += &format!(": {why}");
            #[cfg(windows)]
            {
                let why = why.downcast_ref::<std::io::Error>();
                let one_is = why.is_some_and(|e| e.raw_os_error() == Some(MODULE_NOT_FOUND));
                let missing = if one_is { missing(path) } else { Vec::new() };
                if !missing.is_empty() {
                    let before = bae_aex_host::ipc::NOT_HERE;
                    said += &format!("; {before}{}", missing.join(", "));
                }
            }
        }
        load_error(said)
    })
}

/// `ERROR_MOD_NOT_FOUND`: a library, or one that it needs.
#[cfg(windows)]
const MODULE_NOT_FOUND: i32 = 126;

/// The DLLs that the code at `path` needs and Windows does not find: Windows says only that
/// there is one. Of those next to it also what they need.
#[cfg(windows)]
fn missing(path: &Path) -> Vec<String> {
    let folder = path.parent().unwrap_or(path);
    let (mut to_read, mut missing) = (vec![path.to_owned()], Vec::new());
    let mut seen = std::collections::HashSet::new();
    while let Some(file) = to_read.pop() {
        let bytes = std::fs::read(&file).unwrap_or_default();
        for name in binary::pe_imports(&bytes).unwrap_or_default() {
            if !seen.insert(name.to_lowercase()) {
                continue;
            }
            let beside = folder.join(&name);
            if beside.is_file() {
                to_read.push(beside);
            // SAFETY: what the plug-in was to load into this process all the same.
            } else if unsafe { libloading::Library::new(&name) }.is_err() {
                missing.push(name);
            }
        }
    }
    missing
}

/// Reads a `.plugin` bundle or an `.aex` without running it; one whose PiPL cannot
/// be read, or that has none, is asked itself.
pub fn read_plugin(path: &Path) -> Result<PluginFile, Error> {
    match binary::read_plugin(path) {
        Ok(file) if !file.effects.is_empty() => Ok(file),
        read => match binary::registers_itself(path) {
            Some(library) => registered(library),
            None => read.map_err(Error::Load),
        },
    }
}

/// The effects that plug-in library `library` says it has
/// ([`binary::REGISTRATIONS`]).
fn registered(library: PathBuf) -> Result<PluginFile, Error> {
    type Register<T> = unsafe extern "C" fn(
        ae::PF_PluginDataPtr,
        T,
        *mut ae::SPBasicSuite,
        *const c_char,
        *const c_char,
    ) -> ae::PF_Err;
    // SAFETY: loading a plug-in runs its initialisers; that is what this process is
    // for. It stays loaded: the effect is loaded from it next.
    let code = std::mem::ManuallyDrop::new(unsafe { open_library(&library) }?);
    let mut effects: Vec<PluginDescriptor> = Vec::new();
    let to = (&raw mut effects).cast();
    let suites = (&raw const BASIC_SUITE).cast_mut();
    let (host, version) = (c"After Effects".as_ptr(), c"26.2".as_ptr());
    let [third, second, first] = binary::REGISTRATIONS;
    // SAFETY: the SDK's signatures of the functions (what the third says more comes last and
    // is the plug-in's to clean up); `effects` outlives the call.
    let err = unsafe {
        let newer = [third, second].into_iter();
        let mut newer = newer.filter_map(|name| {
            code.get::<Register<ae::PF_PluginDataCB2>>(name.as_bytes())
                .ok()
        });
        if let Some(ask) = newer.next() {
            ask(to, Some(has_effect), suites, host, version)
        } else {
            let ask = code
                .get::<Register<ae::PF_PluginDataCB>>(first.as_bytes())
                .map_err(load_error)?;
            ask(to, Some(has_effect_first), suites, host, version)
        }
    };
    match err {
        0 => Ok(PluginFile {
            library,
            effects,
            by_adobe: false,
        }),
        e => Err(load_error(format!(
            "{}: {first} failed ({e})",
            library.display()
        ))),
    }
}

/// What a plug-in calls for each effect it has (PF_PluginDataCB2).
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn has_effect(
    to: ae::PF_PluginDataPtr,
    name: *const ae::A_u_char,
    match_name: *const ae::A_u_char,
    category: *const ae::A_u_char,
    entry: *const ae::A_u_char,
    kind: ae::A_long,
    major: ae::A_long,
    minor: ae::A_long,
    _reserved: ae::A_long,
    support_url: *const ae::A_u_char,
) -> ae::A_Err {
    let text = |p: *const ae::A_u_char| {
        // SAFETY: the plug-in's text, or null.
        (!p.is_null()).then(|| from_platform_text(unsafe { CStr::from_ptr(p.cast()) }.to_bytes()))
    };
    // SAFETY: the list `registered` gave the plug-in.
    let to = unsafe { &mut *to.cast::<Vec<PluginDescriptor>>() };
    let named = text(match_name).or_else(|| text(name)).unwrap_or_default();
    let (Ok(match_name), Some(symbol)) = (MatchName::new(named), text(entry)) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::A_Err);
    };
    to.push(PluginDescriptor {
        kind: match &kind.to_be_bytes() {
            b"eFKT" => PluginKind::Effect,
            other => PluginKind::Other(String::from_utf8_lossy(other).into_owned()),
        },
        name: text(name).unwrap_or_default(),
        category: text(category).unwrap_or_default(),
        spec_version: SpecVersion {
            major: major as u16,
            minor: minor as u16,
        },
        entry_points: vec![Entry { arch: ARCH, symbol }],
        support_url: text(support_url).filter(|t| !t.is_empty()),
        ..PluginDescriptor::registered(match_name)
    });
    ae::A_Err_NONE as ae::A_Err
}

/// PF_PluginDataCB: the same without a support address.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn has_effect_first(
    to: ae::PF_PluginDataPtr,
    name: *const ae::A_u_char,
    match_name: *const ae::A_u_char,
    category: *const ae::A_u_char,
    entry: *const ae::A_u_char,
    kind: ae::A_long,
    major: ae::A_long,
    minor: ae::A_long,
    reserved: ae::A_long,
) -> ae::A_Err {
    let none = std::ptr::null();
    // SAFETY: passed on as the plug-in gave them.
    unsafe {
        has_effect(
            to, name, match_name, category, entry, kind, major, minor, reserved, none,
        )
    }
}

// ---------------------------------------------------------------- handles

/// A handle's block: the master pointer AE's handles point to, and the size.
#[repr(C)]
struct HandleBlock {
    data: *mut c_void,
    size: usize,
}

impl HandleBlock {
    /// Its bytes (none have no address: [`into_data`]).
    fn bytes(&self) -> &[u8] {
        // SAFETY: the block holds `size` bytes.
        unsafe { bytes_at(self.data, self.size) }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        if self.data.is_null() {
            return &mut [];
        }
        // SAFETY: the block holds `size` bytes.
        unsafe { std::slice::from_raw_parts_mut(self.data.cast::<u8>(), self.size) }
    }
}

/// `size` bytes at `data`; none where that is null.
///
/// # Safety
/// `data` is null or `size` readable bytes, for as long as they are used.
pub(crate) unsafe fn bytes_at<'a>(data: *const c_void, size: usize) -> &'a [u8] {
    if data.is_null() {
        return &[];
    }
    // SAFETY: as the caller accepts.
    unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) }
}

/// `size` zeroed bytes; `None` when there is no such room.
fn zeroed(size: usize) -> Option<Box<[u8]>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size).ok()?;
    data.resize(size, 0);
    Some(data.into_boxed_slice())
}

/// A handle's bytes; none have no address, as in AE (a plug-in may look at that).
fn into_data(bytes: Box<[u8]>) -> *mut c_void {
    if bytes.is_empty() {
        return std::ptr::null_mut();
    }
    Box::into_raw(bytes).cast()
}

/// # Safety
/// `data` and `size` are a block's, of [`into_data`], not used afterwards.
unsafe fn free_data(data: *mut c_void, size: usize) {
    if !data.is_null() {
        // SAFETY: a boxed slice of that size, as the caller accepts.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(data.cast::<u8>(), size)) });
    }
}

/// Null when there is no room for it.
fn new_handle(size: usize) -> ae::PF_Handle {
    let Some(data) = zeroed(size) else {
        return std::ptr::null_mut();
    };
    let block = Box::new(HandleBlock {
        data: into_data(data),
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

/// A handle holding `bytes` (tests).
#[cfg(test)]
pub(crate) fn handle_with(bytes: &[u8]) -> ae::PF_Handle {
    let h = new_handle(bytes.len());
    // SAFETY: a new handle of that size.
    if let Some(b) = unsafe { block(h) } {
        b.bytes_mut().copy_from_slice(bytes);
    }
    h
}

/// # Safety
/// `h` is null or came from [`new_handle`] and is not used afterwards.
pub(crate) unsafe fn dispose_handle(h: ae::PF_Handle) {
    if h.is_null() {
        return;
    }
    // SAFETY: `h` is a block from `new_handle`; its data is a boxed slice of
    // `size` bytes.
    unsafe {
        let b = Box::from_raw(h.cast::<HandleBlock>());
        free_data(b.data, b.size);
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
    let Some(mut bytes) = zeroed(size as usize) else {
        return ae::PF_Err_OUT_OF_MEMORY as ae::PF_Err;
    };
    let keep = b.size.min(bytes.len());
    bytes[..keep].copy_from_slice(&b.bytes()[..keep]);
    // SAFETY: its own data, which is replaced below.
    unsafe { free_data(b.data, b.size) };
    b.data = into_data(bytes);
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

pub(crate) const ARGB32: u32 = ae::PF_PixelFormat_ARGB32 as u32;
pub(crate) const ARGB64: u32 = ae::PF_PixelFormat_ARGB64 as u32;
pub(crate) const ARGB128: u32 = ae::PF_PixelFormat_ARGB128 as u32;

/// Bytes per pixel of a pixel format.
pub(crate) fn pixel_bytes(format: u32) -> usize {
    match format {
        ARGB128 => 16,
        ARGB64 => 8,
        _ => 4,
    }
}

/// A world's pixel format: kept in `reserved_long1` (worlds the host or a
/// plug-in made through the host), else told by the deep flag.
pub(crate) fn world_format(w: &ae::PF_EffectWorld) -> u32 {
    match w.reserved_long1 as u32 {
        f @ (ARGB32 | ARGB64 | ARGB128) => f,
        _ if w.world_flags as u32 & ae::PF_WorldFlag_DEEP as u32 != 0 => ARGB64,
        _ => ARGB32,
    }
}

/// A world's pixels, zeroed, as aligned as AE's: from a page for a world of a
/// page or more, else from 128 bytes (AE 26.2.1 on macOS). Plug-ins load
/// them with vector instructions that need it, and the system's allocator
/// gives 16 bytes on Windows. As in AE, [`WORLD_SLACK`] more bytes follow them.
struct Pixels {
    data: std::ptr::NonNull<u8>,
    layout: std::alloc::Layout,
}

// SAFETY: memory of its own; who reads and writes it is the plug-in's business.
unsafe impl Send for Pixels {}
// SAFETY: as above.
unsafe impl Sync for Pixels {}

impl Pixels {
    fn new(len: usize) -> Pixels {
        let align = if len >= 4096 { 4096 } else { 128 };
        let layout = std::alloc::Layout::from_size_align(len + WORLD_SLACK, align)
            .unwrap_or_else(|_| std::alloc::Layout::new::<u8>());
        // SAFETY: the layout is not empty (the slack).
        let data = unsafe { std::alloc::alloc_zeroed(layout) };
        let data =
            std::ptr::NonNull::new(data).unwrap_or_else(|| std::alloc::handle_alloc_error(layout));
        Pixels { data, layout }
    }
}

impl Drop for Pixels {
    fn drop(&mut self) {
        // SAFETY: allocated in `new` with this layout.
        unsafe { std::alloc::dealloc(self.data.as_ptr(), self.layout) };
    }
}

/// Fills `world` with new (zeroed) pixels; its memory hangs off `reserved0`.
pub(crate) fn make_world(width: i32, height: i32, format: u32, world: &mut ae::PF_EffectWorld) {
    let (w, h) = (width.max(0) as usize, height.max(0) as usize);
    let rowbytes = (w * pixel_bytes(format)).next_multiple_of(ROW_ALIGN);
    let pixels = Pixels::new(rowbytes * h);
    // SAFETY: all-zero is a valid PF_EffectWorld.
    *world = unsafe { std::mem::zeroed() };
    world.data = pixels.data.as_ptr().cast();
    world.reserved0 = Arc::into_raw(Arc::new(pixels)).cast_mut().cast();
    world.reserved_long1 = format as _;
    world.world_flags = world_flags(format);
    world.rowbytes = rowbytes as _;
    world.width = width;
    world.height = height;
    world.extent_hint = ae::PF_UnionableRect {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
}

/// What a world of `format` says of its pixels (AE 26.2.1): the reserved flags
/// too, as nothing else tells a float world.
fn world_flags(format: u32) -> ae::PF_WorldFlags {
    (match format {
        ARGB64 => ae::PF_WorldFlag_DEEP | ae::PF_WorldFlag_RESERVED0,
        ARGB128 => ae::PF_WorldFlag_RESERVED1,
        _ => 0,
    }) as _
}

/// [`make_world`] for a plug-in: AE makes none without pixels or with a side
/// of more than 30000.
fn give_world(
    width: ae::A_long,
    height: ae::A_long,
    format: u32,
    world: &mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    const SIDES: std::ops::RangeInclusive<i32> = 1..=30000;
    if ![ARGB32, ARGB64, ARGB128].contains(&format) {
        // SAFETY: all-zero is a valid PF_EffectWorld.
        *world = unsafe { std::mem::zeroed() };
        return crate::gaps::refused(ae::A_Err_PARAMETER as ae::PF_Err);
    }
    if !SIDES.contains(&width) || !SIDES.contains(&height) {
        // SAFETY: as above.
        *world = unsafe { std::mem::zeroed() };
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    }
    make_world(width, height, format, world);
    ae::PF_Err_NONE as ae::PF_Err
}

/// # Safety
/// `world` is null or a world [`make_world`] filled.
pub(crate) unsafe fn free_world(world: *mut ae::PF_EffectWorld) -> ae::PF_Err {
    // SAFETY: the caller guarantees the world.
    let Some(w) = (unsafe { world.as_mut() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    if !w.reserved0.is_null() {
        // SAFETY: `reserved0` holds the world's share of its pixels.
        drop(unsafe { Arc::from_raw(w.reserved0.cast::<Pixels>().cast_const()) });
        // SAFETY: all-zero is a valid PF_EffectWorld.
        *w = unsafe { std::mem::zeroed() };
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// Another world of the same pixels, which are there until both are freed.
///
/// # Safety
/// `world` was made by [`make_world`] and is not freed.
pub(crate) unsafe fn share_world(world: &ae::PF_EffectWorld) -> ae::PF_EffectWorld {
    if !world.reserved0.is_null() {
        // SAFETY: as in `free_world`.
        unsafe { Arc::increment_strong_count(world.reserved0.cast::<Pixels>().cast_const()) };
    }
    *world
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
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    give_world(width, height, format as u32, world)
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
            *f = if crate::gpu::is_gpu(w) {
                ae::PF_PixelFormat_GPU_BGRA128 as _
            } else {
                world_format(w) as _
            };
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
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

/// PF_WorldSuite1: its new_world takes flags, as the in-data callback does
/// (PF_WorldSuite2's takes a clear flag and a pixel format).
static WORLD_SUITE1: ae::PF_WorldSuite1 = ae::PF_WorldSuite1 {
    new_world: Some(util_new_world),
    dispose_world: Some(util_dispose_world),
};

/// PF_MoveTimeStep, PF_MoveTimeStepActiveItem and PF_TouchActiveItem: the runner has no
/// time to move or panel to redraw.
unsafe extern "C" fn move_time_step(
    _: *mut ae::PF_InData,
    _: *mut ae::PF_EffectWorld,
    _: ae::PF_Step,
    _: ae::A_long,
) -> ae::PF_Err {
    crate::gaps::not_yet("steps in time");
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn move_active_time_step(_: ae::PF_Step, _: ae::A_long) -> ae::PF_Err {
    crate::gaps::not_yet("steps in time");
    ae::PF_Err_NONE as ae::PF_Err
}

/// The plug-in wants its frames drawn again.
static AGAIN: AtomicBool = AtomicBool::new(false);

/// Whether it did since this was asked last.
pub fn wants_frames_again() -> bool {
    AGAIN.swap(false, Ordering::Relaxed)
}

unsafe extern "C" fn touch_active_item() -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn force_rerender(
    _: *mut ae::PF_InData,
    _: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    AGAIN.store(true, Ordering::Relaxed);
    ae::PF_Err_NONE as ae::PF_Err
}

/// PF_EffectIsActiveOrEnabled: an effect the runner renders is on.
unsafe extern "C" fn effect_is_active(
    _: ae::PF_ContextH,
    enabled: *mut ae::PF_Boolean,
) -> ae::PF_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { enabled.as_mut() } {
        Some(out) => {
            *out = 1;
            ae::PF_Err_NONE as ae::PF_Err
        }
        None => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

static ADV_ITEM_SUITE1: ae::PF_AdvItemSuite1 = ae::PF_AdvItemSuite1 {
    PF_MoveTimeStep: Some(move_time_step),
    PF_MoveTimeStepActiveItem: Some(move_active_time_step),
    PF_TouchActiveItem: Some(touch_active_item),
    PF_ForceRerender: Some(force_rerender),
    PF_EffectIsActiveOrEnabled: Some(effect_is_active),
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
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    let deep = flags as u32 & ae::PF_NewWorldFlag_DEEP_PIXELS as u32 != 0;
    let format = if deep { ARGB64 } else { ARGB32 };
    give_world(width, height, format, world)
}

unsafe extern "C" fn util_dispose_world(
    _: ae::PF_ProgPtr,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: plug-ins dispose worlds the host made for them.
    unsafe { free_world(world) }
}

// ---------------------------------------------------------------- suites

/// AE's answer for a suite it does not have, or not at that version (AE
/// 26.2.1).
const SUITE_NOT_FOUND: ae::SPErr = i32::from_be_bytes(*b"S!Fd");

/// The table of suite `name` (with its NUL) at `version`, if there is one.
pub(crate) fn given(name: &[u8], version: i32) -> Option<*const c_void> {
    if !crate::aegp::there_is(name, version) {
        return None;
    }
    let found: Option<*const c_void> = match name {
        n if n == ae::kSPBasicSuite => Some((&raw const BASIC_SUITE).cast()),
        b"SP Suites Suite\0" => Some((&raw const crate::general::SUITES_SUITE).cast()),
        n if n == ae::kPFHandleSuite => Some((&raw const HANDLE_SUITE).cast()),
        n if n == ae::kPFWorldSuite && version == ae::kPFWorldSuiteVersion1 as i32 => {
            Some((&raw const WORLD_SUITE1).cast())
        }
        n if n == ae::kPFWorldSuite && version == ae::kPFWorldSuiteVersion2 as i32 => {
            Some((&raw const WORLD_SUITE).cast())
        }
        n if n == ae::kPFColorCallbacksSuite
            && version == ae::kPFColorCallbacksSuiteVersion1 as i32 =>
        {
            Some((&raw const crate::color::COLOR_SUITE8).cast())
        }
        n if n == ae::kPFColorCallbacks16Suite
            && version == ae::kPFColorCallbacks16SuiteVersion1 as i32 =>
        {
            Some((&raw const crate::color::COLOR_SUITE16).cast())
        }
        n if n == ae::kPFColorCallbacksFloatSuite
            && version == ae::kPFColorCallbacksFloatSuiteVersion1 as i32 =>
        {
            Some((&raw const crate::color::COLOR_SUITE_FLOAT).cast())
        }
        n if n == ae::kPFPointParamSuite && version == ae::kPFPointParamSuiteVersion1 as i32 => {
            Some((&raw const crate::param_utils::POINT_PARAM_SUITE1).cast())
        }
        n if n == ae::kPFAngleParamSuite && version == ae::kPFAngleParamSuiteVersion1 as i32 => {
            Some((&raw const crate::param_utils::ANGLE_PARAM_SUITE1).cast())
        }
        n if n == ae::kPFAdvItemSuite && version == ae::kPFAdvItemSuiteVersion1 as i32 => {
            Some((&raw const ADV_ITEM_SUITE1).cast())
        }
        n if n == ae::kPFEffectUISuite => Some((&raw const EFFECT_UI_SUITE).cast()),
        n if n == ae::kPFPixelDataSuite && version == ae::kPFPixelDataSuiteVersion1 as i32 => {
            Some((&raw const PIXEL_DATA_SUITE1).cast())
        }
        n if n == ae::kPFPixelDataSuite && version == ae::kPFPixelDataSuiteVersion2 as i32 => {
            Some((&raw const *PIXEL_DATA_SUITE2).cast())
        }
        n if n == ae::kPFSampling8Suite => Some((&raw const SAMPLING8_SUITE).cast()),
        n if n == ae::kPFSampling16Suite => Some((&raw const SAMPLING16_SUITE).cast()),
        n if n == ae::kPFSamplingFloatSuite => Some((&raw const SAMPLING_FLOAT_SUITE).cast()),
        n if n == ae::kPFWorldTransformSuite => Some((&raw const *WORLD_TRANSFORM_SUITE).cast()),
        n if n == ae::kPFFillMatteSuite => Some((&raw const *FILL_MATTE_SUITE).cast()),
        n if n == ae::kPFIterate8Suite => Some((&raw const *ITERATE8_SUITE).cast()),
        n if n == ae::kPFIterate16Suite => Some((&raw const *ITERATE16_SUITE).cast()),
        n if n == ae::kPFIterateFloatSuite => Some((&raw const *ITERATE_FLOAT_SUITE).cast()),
        n if n == ae::kPFEffectSequenceDataSuite => Some((&raw const SEQUENCE_DATA_SUITE).cast()),
        n if n == ae::kPFChannelSuite1 => Some((&raw const *CHANNEL_SUITE).cast()),
        n if n == ae::kPFGPUDeviceSuite && version == ae::kPFGPUDeviceSuiteVersion1 as i32 => {
            Some((&raw const crate::gpu::GPU_DEVICE_SUITE).cast())
        }
        n if n == ae::kPFANSISuite && version == ae::kPFANSISuiteVersion1 as i32 => {
            Some((&raw const ANSI_SUITE).cast())
        }
        n if n == ae::kPFANSISuite && version == 2 => Some((&raw const *ANSI_SUITE2).cast()),
        n if n == ae::kPFPathQuerySuite && version == ae::kPFPathQuerySuiteVersion1 as i32 => {
            Some((&raw const crate::paths::PATH_QUERY_SUITE).cast())
        }
        n if n == ae::kPFPathDataSuite && version == ae::kPFPathDataSuiteVersion1 as i32 => {
            Some((&raw const crate::paths::PATH_DATA_SUITE).cast())
        }
        n if n == ae::kPF_MaskSuite && version == ae::kPF_MaskSuiteVersion1 as i32 => {
            Some((&raw const crate::masking::MASK_SUITE).cast())
        }
        n if n == ae::kPFBatchSamplingSuite
            && version == ae::kPFBatchSamplingSuiteVersion1 as i32 =>
        {
            Some((&raw const crate::paths::BATCH_SAMPLING_SUITE).cast())
        }
        n if n == ae::kPFEffectCustomUISuite => Some((&raw const events::CUSTOM_UI_SUITE).cast()),
        n if n == ae::kPFHelperSuite => Some((&raw const events::HELPER_SUITE).cast()),
        n if n == ae::kPFHelperSuite2 => Some((&raw const events::HELPER_SUITE2).cast()),
        n if n == ae::kPFEffectCustomUIOverlayThemeSuite => {
            Some((&raw const crate::drawbot::OVERLAY_THEME_SUITE).cast())
        }
        n if n == ae::kDRAWBOT_DrawSuite => Some((&raw const crate::drawbot::DRAW_SUITE).cast()),
        n if n == ae::kDRAWBOT_SupplierSuite => {
            Some((&raw const crate::drawbot::SUPPLIER_SUITE).cast())
        }
        n if n == ae::kDRAWBOT_SurfaceSuite => {
            Some((&raw const crate::drawbot::SURFACE_SUITE).cast())
        }
        n if n == ae::kDRAWBOT_PathSuite => Some((&raw const crate::drawbot::PATH_SUITE).cast()),
        n if n == ae::kDRAWBOT_PenSuite => Some((&raw const crate::drawbot::PEN_SUITE).cast()),
        n if n == ae::kDRAWBOT_ImageSuite => Some((&raw const crate::drawbot::IMAGE_SUITE).cast()),
        n if n == ae::kPFParamUtilsSuite && version == ae::kPFParamUtilsSuiteVersion1 as i32 => {
            Some((&raw const crate::param_utils::PARAM_UTILS_SUITE1).cast())
        }
        n if n == ae::kPFParamUtilsSuite && version == ae::kPFParamUtilsSuiteVersion3 as i32 => {
            Some((&raw const crate::param_utils::PARAM_UTILS_SUITE3).cast())
        }
        n if n == ae::kPFColorParamSuite && version == ae::kPFColorParamSuiteVersion1 as i32 => {
            Some((&raw const crate::param_utils::COLOR_PARAM_SUITE1).cast())
        }
        _ => None,
    };
    found.or_else(|| crate::aegp::suite(name, version))
}

unsafe extern "C" fn acquire_suite(
    name: *const c_char,
    version: i32,
    suite: *mut *const c_void,
) -> ae::SPErr {
    // SAFETY: suite names are NUL-terminated strings.
    let plain = unsafe { CStr::from_ptr(name) };
    let name = plain.to_bytes_with_nul();
    if let Some(p) = given(name, version) {
        // SAFETY: `suite` is the plug-in's out pointer.
        unsafe { *suite = crate::spy::suite(name, version, p) };
        return ae::kSPNoError as ae::SPErr;
    }
    // One of another plug-in's: that is started first.
    let offered = crate::general::offered(plain, version)
        .or_else(|| crate::general::offered_by_another(plain, version));
    match offered {
        Some(p) => {
            // SAFETY: `suite` is the plug-in's out pointer.
            unsafe { *suite = p };
            ae::kSPNoError as ae::SPErr
        }
        None => {
            let printable = String::from_utf8_lossy(&name[..name.len() - 1]);
            crate::gaps::missed(&format!("{printable} v{version}"));
            crate::gaps::once(
                crate::gaps::Key::Text(format!("suite {printable} v{version}")),
                || {
                    format!(
                        "suite not provided: {printable} v{version}{}",
                        crate::aegp::sdk_versions(name, version)
                    )
                },
            );
            SUITE_NOT_FOUND
        }
    }
}

unsafe extern "C" fn release_suite(name: *const c_char, version: i32) -> ae::SPErr {
    if name.is_null() {
        return ae::kSPNoError as ae::SPErr;
    }
    // SAFETY: suite names are NUL-terminated strings.
    let name = unsafe { CStr::from_ptr(name) };
    crate::general::released(name, version).unwrap_or(ae::kSPNoError as ae::SPErr)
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

/// The basic suite, as plug-ins are handed it.
pub(crate) fn suites() -> *mut ae::SPBasicSuite {
    (&raw const BASIC_SUITE).cast_mut()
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
pub(crate) struct Call {
    /// Parameters added during PARAMS_SETUP.
    added: Vec<ae::PF_ParamDef>,
    /// Copies of the strings they point to, which plug-ins may free once
    /// `add_param` returns.
    strings: Vec<CString>,
    /// The custom UI the plug-in registered (Effect Controls, comp window).
    custom_ui: Option<ae::PF_CustomUIInfo>,
    /// The label of the effect's Options button (its DO_DIALOG).
    options_button: Option<String>,
    /// Owned UI updates and source checkouts for an interactive selector only.
    pub(crate) dialog: Option<Box<dialog::Session>>,
    /// The instance's sequence data.
    sequence: ae::PF_Handle,
    /// The owner exists before an instance has pixels, during SEQUENCE_SETUP.
    pub(crate) setup_layer: Option<When>,
    /// The frame being rendered.
    pub(crate) frame: Option<FrameCall>,
    /// Handles to other layers' effects handed out (boxed: the handles
    /// stay valid while more are added).
    #[allow(clippy::vec_box)]
    pub(crate) other_effects: Vec<Box<OtherEffect>>,
    /// What the plug-in asked for that BAE does not give yet.
    unsupported: Option<String>,
    /// It stands for no command: the plug-in asked between commands.
    outside: bool,
}

/// A float parameter's curve with keyframes `(seconds, value, hold)`.
#[cfg(test)]
pub(crate) fn float_curve(keys: &[(f64, f64, bool)]) -> bae_aex_host::ipc::ParamCurve {
    bae_aex_host::ipc::ParamCurve {
        keys: keys
            .iter()
            .map(|&(t, v, hold)| {
                let mut k = bae_model::Keyframe::linear(bae_model::Value::Float(v));
                if hold {
                    k.interp_out = bae_model::Interpolation::Hold;
                }
                (bae_model::Time::from_seconds(t), k)
            })
            .collect(),
        spatial: false,
        s: 1.0,
    }
}

/// Tests that need the process's running call (a frame, or none for idle
/// time) take it one at a time.
#[cfg(test)]
pub(crate) static ONE_CALL: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
impl Call {
    /// A frame being rendered of `input` (an empty output), with `comp` and
    /// the layer `renders` BAE sent; set as the running call while `f` runs.
    pub(crate) fn running_frame<T>(
        when: When,
        input: &mut World<'_>,
        renders: &mut [(LayerRender, World<'_>)],
        comp: &[CompLayer],
        rendering: bool,
        f: impl FnOnce(&mut Call) -> T,
    ) -> T {
        let _one = ONE_CALL.lock().unwrap_or_else(|e| e.into_inner());
        let mut call = Call {
            frame: Some(FrameCall {
                module: std::ptr::null(),
                when,
                instance: 0,
                animation: Animation::default(),
                curves: std::sync::OnceLock::new(),
                values: Vec::new(),
                comp_info: None,
                shutter: None,
                ocio: None,
                masks: Vec::new(),
                defs: Vec::new(),
                input: input.layer(),
                // SAFETY: all-zero is a valid PF_EffectWorld.
                output: unsafe { std::mem::zeroed() },
                checkouts: Vec::new(),
                parts: Vec::new(),
                then: Vec::new(),
                whole: None,
                others: Vec::new(),
                layer_ids: Vec::new(),
                apart: Vec::new(),
                input_asked: None,
                asks_whole: false,
                wanted: Vec::new(),
                asked_values: std::sync::Mutex::default(),
                masks_move: false,
                moments: Vec::new(),
                moments_wanted: Vec::new(),
                arbitrary: Vec::new(),
                comp: comp.iter().map(|l| comp_slot(&when, l)).collect(),
                default_camera: None,
                renders: renders.iter_mut().map(|(r, w)| (*r, w.layer())).collect(),
                renders_wanted: Vec::new(),
                renders_read: Vec::new(),
                mixed: None,
                missed: 0,
                place: None,
                beside: Vec::new(),
                called: Vec::new(),
                layers: comp,
                sounds: Vec::new(),
                heard: Vec::new(),
                handed: Vec::new(),
                sounds_wanted: Vec::new(),
                layers_wanted: None,
                ahead: false,
                told_old: false,
                rendering,
                read: Vec::new(),
                late: false,
            }),
            ..Call::default()
        };
        let outer = now_running(&raw mut call);
        let r = f(&mut call);
        now_running(outer);
        r
    }

    pub(crate) fn unsupported(&self) -> Option<&str> {
        self.unsupported.as_deref()
    }
}

impl Default for Call {
    fn default() -> Self {
        Call {
            other_effects: Vec::new(),
            added: Vec::new(),
            strings: Vec::new(),
            custom_ui: None,
            options_button: None,
            dialog: None,
            sequence: std::ptr::null_mut(),
            setup_layer: None,
            frame: None,
            unsupported: None,
            outside: false,
        }
    }
}

/// What `in_data` says of the effect's layer at `when`, in every command
/// with a layer: the time base, the layer's duration (Sapphire counts its
/// frames from it) and its size at full resolution (the SDK: not the
/// input's, and not downsampled).
fn layer_in_data(in_data: &mut ae::PF_InData, when: &When, smart: bool, input: [i32; 2]) {
    let at = when.at;
    in_data.quality = match when.layer.draft {
        true => ae::PF_Quality_LO as _,
        false => ae::PF_Quality_HI as _,
    };
    if when.layer.draft && !crate::spy::on() {
        in_data.utils = draft_callbacks();
    }
    in_data.pixel_aspect_ratio = aspect_ratio(when.layer.pixel_aspect);
    in_data.time_step = at.step;
    in_data.local_time_step = at.step;
    in_data.time_scale = at.scale;
    in_data.total_time = (when.layer.duration * f64::from(at.scale)).round() as ae::A_long;
    let vector = smart
        && !when.layer.three_d
        && matches!(when.layer.kind, LayerKind::Text | LayerKind::Shape);
    [in_data.width, in_data.height] = layer_size(when.layer.bounds, vector, input, when.scale);
}

/// Half resolution is 1/2, a third 1/3 (AE 26.2.1).
fn downsample(scale: f64) -> ae::PF_RationalScale {
    let part = (1.0 / scale).round();
    if (part * scale - 1.0).abs() < 1e-6 {
        return ae::PF_RationalScale {
            num: 1,
            den: part as _,
        };
    }
    ae::PF_RationalScale {
        num: (scale * 65536.0).round() as i32,
        den: 65536,
    }
}

/// A pixel aspect ratio as AE gives it: its presets by the numbers they have in
/// its projects, others as the simplest fraction.
pub(crate) fn aspect_ratio(aspect: f64) -> ae::PF_RationalScale {
    const PRESETS: [(i32, i32); 7] = [
        (10, 11),
        (768, 702),
        (40, 33),
        (1024, 702),
        (4, 3),
        (3, 2),
        (2, 1),
    ];
    let near = |(num, den): &(i32, i32)| (f64::from(*num) / f64::from(*den) - aspect).abs() < 1e-4;
    let simplest = |den: i32| ((aspect * f64::from(den)).round() as i32, den);
    let (num, den) = PRESETS
        .into_iter()
        .chain((1..=1000).map(simplest))
        .find(near)
        .unwrap_or(simplest(1000));
    ae::PF_RationalScale { num, den: den as _ }
}

/// The commands before there is a layer, and SEQUENCE_SETDOWN, say nothing of
/// one (AE 26.2.1).
fn no_layer(in_data: &mut ae::PF_InData) {
    (in_data.quality, in_data.time_scale) = (0, 0);
    (in_data.time_step, in_data.local_time_step) = (0, 0);
    let none = ae::PF_RationalScale { num: 0, den: 0 };
    (in_data.downsample_x, in_data.downsample_y) = (none, none);
    in_data.pixel_aspect_ratio = none;
}

fn layer_size(
    [x0, y0, x1, y1]: [f64; 4],
    round_out: bool,
    input: [i32; 2],
    scale: f64,
) -> [i32; 2] {
    // A zero-width interval at a fractional origin must stay empty.
    if x1 > x0 && y1 > y0 {
        if round_out {
            return [
                (x1.ceil() - x0.floor()) as i32,
                (y1.ceil() - y0.floor()) as i32,
            ];
        }
        let size = [(x1 - x0).round() as i32, (y1 - y0).round() as i32];
        if size[0] > 0 && size[1] > 0 {
            return size;
        }
    }
    // Empty content or a standalone effect: use the full-resolution input.
    input.map(|d| (f64::from(d) / scale).round() as i32)
}

/// Where AE's layer pixels start in BAE's, at render scale `scale`: AE puts
/// (0, 0) at the layer's corner, the top-left of its content before effects
/// (`in_data` width × height from there, a SmartFX checkout's rects, the
/// worlds' origins); BAE at the layer's own origin, which for text and
/// vector layers is not the corner (a text layer's anchor).
pub fn layer_corner(layer: &LayerInfo, scale: f64) -> [i32; 2] {
    let [x, y] = [layer.bounds[0], layer.bounds[1]];
    if !(x.is_finite() && y.is_finite()) {
        return [0, 0];
    }
    [(x * scale).floor() as i32, (y * scale).floor() as i32]
}

/// `value` moved by `by` pixels when it is a point (in the plug-in's
/// pixels at the render scale).
pub fn moved_point(value: &mut ParamValue, by: [f64; 2]) {
    if let ParamValue::Point(p) = value {
        p[0] += by[0];
        p[1] += by[1];
    }
}

/// `layer`'s transform to the world for the plug-in's pixels: from the
/// layer's corner rather than its origin (full-resolution pixels).
pub fn corner_to_world(layer: &mut LayerInfo) {
    let [x, y] = [layer.bounds[0], layer.bounds[1]];
    if let Some(m) = layer.to_world.as_mut()
        && x.is_finite()
        && y.is_finite()
    {
        // Row vectors (A_Matrix4): the translation row takes the corner.
        for row in 0..4 {
            m[3][row] += m[0][row] * x + m[1][row] * y;
        }
    }
}

/// When a frame is: its time, render scale (AE's downsample factor) and
/// where the effect's layer is in its comp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct When {
    pub at: FrameTime,
    pub scale: f64,
    pub layer: LayerInfo,
    /// The working colour space is linear.
    pub linear: bool,
    /// What of the layer AE would ask for ([`bae_aex_host::ipc::Frame::asked`]).
    pub asked: Option<Rect>,
}

impl When {
    /// What to ask the plug-in for when `needed` is needed.
    fn request(&self, needed: Option<Rect>) -> Option<Rect> {
        match (self.asked, needed) {
            (Some(a), Some(b)) => Some(Rect {
                left: a.left.min(b.left),
                top: a.top.min(b.top),
                right: a.right.max(b.right),
                bottom: a.bottom.max(b.bottom),
            }),
            (a, b) => a.or(b),
        }
    }

    /// The frame's comp time, in seconds.
    pub(crate) fn comp_seconds(&self) -> f64 {
        (self.layer).to_comp(f64::from(self.at.time) / f64::from(self.at.scale))
    }

    /// How long a frame of the comp is, in the frame's time scale.
    pub(crate) fn comp_step(&self) -> i32 {
        ((f64::from(self.at.step) * self.layer.stretch).round() as i32).max(1)
    }

    /// `seconds` of comp time in the frame's time scale.
    pub(crate) fn time(&self, seconds: f64) -> ae::A_Time {
        ae::A_Time {
            value: (seconds * f64::from(self.at.scale)).round() as ae::A_long,
            scale: self.at.scale as _,
        }
    }
}

/// A frame being rendered: what the checkout callbacks hand out.
pub(crate) struct FrameCall {
    /// Whose frame it is.
    module: *const Module,
    pub(crate) when: When,
    /// BAE's id for the instance (`Instance::id`).
    pub(crate) instance: u64,
    /// The parameters over time.
    pub(crate) animation: Animation,
    /// Curves of `animation`'s parameters that have one, made when first
    /// sampled.
    pub(crate) curves: std::sync::OnceLock<Vec<(u32, bae_anim::Curve)>>,
    /// The parameters' values now (the input layer left out).
    pub(crate) values: Vec<ParamValue>,
    /// The effect's comp, as BAE sent it.
    pub(crate) comp_info: Option<CompInfo>,
    /// See [`FrameContext::shutter`].
    shutter: Option<[f64; 2]>,
    /// See [`FrameContext::ocio`].
    pub(crate) ocio: Option<bae_aex_host::ipc::OcioNames>,
    /// The masks of the effect's layer.
    pub(crate) masks: Vec<MaskPath>,
    /// Parameter definitions with the frame's values, the input layer first.
    pub(crate) defs: Vec<ae::PF_ParamDef>,
    pub(crate) input: ae::PF_EffectWorld,
    output: ae::PF_EffectWorld,
    /// SmartFX layer checkouts.
    checkouts: Vec<LayerCheckout>,
    /// The pictures of the checkouts of a part of a layer, by checkout id.
    parts: Vec<(ae::A_long, Part)>,
    /// Pictures made of layers at other times ([`Self::layer_then`]).
    then: Vec<Part>,
    /// The input as large as its layer ([`Self::whole_input`]).
    whole: Option<Part>,
    /// The layer at other times BAE sent.
    /// The other layers BAE sent: whose (0 the effect's own, else the layer
    /// parameter), when, and the pixels.
    others: Vec<(u32, LayerTime, ae::PF_EffectWorld)>,
    /// Layer parameters set to a layer: the parameter and the layer's id.
    pub(crate) layer_ids: Vec<(usize, u32)>,
    /// [`FrameContext::apart`], by where the parameter is among the effect's.
    apart: Vec<usize>,
    /// What of the input the plug-in checked out (SMART_PRE_RENDER).
    input_asked: Option<ae::PF_LRect>,
    /// It asked for its layer with `preserve_rgb_of_zero_alpha`
    /// ([`PreRendered::whole`]).
    asks_whole: bool,
    /// The layers asked for at other times that BAE did not send: the
    /// parameter (0: the effect's own layer) and when.
    wanted: Vec<(u32, LayerTime)>,
    /// The layer times (seconds) it asked for the value of a parameter with an
    /// expression at, in order, and whether BAE did not send one of them.
    asked_values: std::sync::Mutex<(Vec<f64>, bool)>,
    /// Some of `masks` may be otherwise at other times.
    pub(crate) masks_move: bool,
    /// The comp at other times, as BAE sent it ([`Self::then_at`]).
    moments: Vec<Moment>,
    /// The comp times asked about that BAE did not send.
    moments_wanted: Vec<f64>,
    /// Arbitrary data made for this frame: the parameter, its handle.
    arbitrary: Vec<(usize, ae::PF_ArbitraryH)>,
    /// The comp's layers, top first (none for an effect rendered on its
    /// own). The effect's own layer's handle is `when`, not its slot's.
    pub(crate) comp: Vec<CompSlot>,
    /// The camera of a comp without one, once a plug-in asked for it (boxed: its
    /// handle stays).
    pub(crate) default_camera: Option<Box<CompSlot>>,
    /// The layer renders BAE sent.
    pub(crate) renders: Vec<(LayerRender, ae::PF_EffectWorld)>,
    /// Layer renders asked for that BAE did not send.
    pub(crate) renders_wanted: Vec<LayerRender>,
    /// Those asked for while it drew ([`times::TimesRead`]).
    pub(crate) renders_read: Vec<LayerRender>,
    /// What it mixed into what the frame is kept under (`GuidMixInPtr`).
    mixed: Option<u64>,
    /// [`Instance::missed`].
    pub(crate) missed: u32,
    /// Which of its layer's effects it is.
    pub(crate) place: Option<u32>,
    /// The effects on its layer ([`beside`]), and the calls of them it made: what they
    /// handed it goes with the frame.
    beside: Vec<bae_aex_host::ipc::BesideEffect>,
    called: Vec<(&'static Module, Box<Call>)>,
    /// The comp's layers as BAE sent them, which outlive the frame.
    layers: *const [CompLayer],
    /// The sounds BAE sent, and what the plug-in asked for besides.
    pub(crate) sounds: Vec<Sound>,
    /// Which of them it asked for.
    pub(crate) heard: Vec<bool>,
    /// The ones it has and did not give back (BCC+ effects never do).
    pub(crate) handed: Vec<sound::Given>,
    pub(crate) sounds_wanted: Vec<SoundAsk>,
    /// What the plug-in asked about the comp's layers and BAE did not send.
    pub(crate) layers_wanted: Option<LayerDetail>,
    /// The comp's layers are as in an earlier frame ([`FrameContext::ahead`]).
    pub(crate) ahead: bool,
    /// The plug-in was told what changes from frame to frame of them all the same.
    pub(crate) told_old: bool,
    /// The frame is rendered, not only asked about (SMART_PRE_RENDER for
    /// its bounds).
    pub(crate) rendering: bool,
    /// The layers at other times it read while it drew ([`times::TimesRead`]).
    read: Vec<times::AtTime>,
    /// It asked for a layer at a time BAE did not send, too late to get it.
    late: bool,
}

/// How many times a frame is told of the comp at.
const MOST_MOMENTS: usize = bae_aex_host::ipc::MOST_MOMENTS;

/// The effect's comp at another time than the frame's.
pub(crate) struct Moment {
    /// Comp seconds.
    time: f64,
    comp: Vec<CompSlot>,
    /// The masks of the effect's layer.
    pub(crate) masks: Vec<MaskPath>,
}

impl Moment {
    /// Layer `id` of the comp, or of one it shows.
    pub(crate) fn slot(&self, id: u32) -> Option<&CompSlot> {
        let (_, slot) = find_slot(&self.comp, id, None)?;
        // SAFETY: a slot of `self`'s.
        Some(unsafe { &*slot })
    }

    /// The layers of the comp layer `id` is in.
    pub(crate) fn layers_around(&self, id: u32) -> &[CompSlot] {
        let nested = find_slot(&self.comp, id, None).map(|(nested, _)| nested);
        // SAFETY: null or one of `self`'s.
        match nested.and_then(|n| unsafe { n.as_ref() }) {
            Some(nested) => &nested.layers,
            None => &self.comp,
        }
    }
}

/// A layer of the comp: AEGP layer handles point to its `when`.
pub(crate) struct CompSlot {
    pub(crate) when: When,
    /// Its effects' match names, in stack order.
    pub(crate) effects: Vec<String>,
    /// Its layer streams now.
    pub(crate) streams: Vec<bae_aex_host::ipc::LayerStream>,
    /// The keyframes of its own data, once BAE sent them.
    pub(crate) keys: Option<std::sync::Arc<keys::Keyed>>,
    /// What BAE said it is besides its pixels.
    pub(crate) facts: Option<bae_aex_host::ipc::LayerFacts>,
    /// Its property tree.
    pub(crate) tree: tree::Tree,
    /// A text layer's character contours (sent with the tree).
    pub(crate) text_outlines: Vec<MaskPath>,
    /// The comp it shows (sent with the tree), whose AEGP handle this is.
    pub(crate) nested: Option<Box<NestedSlots>>,
}

impl CompSlot {
    /// Its property tree, the layer itself first; empty when BAE sent none.
    pub(crate) fn entries(&self) -> &[tree::TreeEntry] {
        let layer = &self.when.layer;
        self.tree.entries(layer.id, layer.kind, &self.streams)
    }
}

/// A comp in the effect's comp and its layers.
pub(crate) struct NestedSlots {
    pub(crate) info: bae_aex_host::ipc::CompInfo,
    pub(crate) layers: Vec<CompSlot>,
}

/// Layer `id` among `slots` and in the comps they show, with the comp it is in
/// (`None`: `slots`).
fn find_slot(
    slots: &[CompSlot],
    id: u32,
    inside: Option<&NestedSlots>,
) -> Option<(*const NestedSlots, *const CompSlot)> {
    let here = slots.iter().find(|s| s.when.layer.id == id);
    if let Some(slot) = here {
        return Some((inside.map_or(std::ptr::null(), std::ptr::from_ref), slot));
    }
    let mut nested = slots.iter().filter_map(|s| s.nested.as_deref());
    nested.find_map(|n| find_slot(&n.layers, id, Some(n)))
}

/// The first of the comps `slots` show, and the comps in them, that `is` the one.
fn find_nested<'a>(
    slots: &'a [CompSlot],
    is: &dyn Fn(&NestedSlots) -> bool,
) -> Option<&'a NestedSlots> {
    let mut nested = slots.iter().filter_map(|s| s.nested.as_deref());
    nested.find_map(|n| {
        if is(n) {
            Some(n)
        } else {
            find_nested(&n.layers, is)
        }
    })
}

/// An effect of a layer by its place in the stack (AEGP_GetLayerEffectByIndex).
pub(crate) struct OtherEffect {
    pub(crate) layer: u32,
    pub(crate) index: u32,
}

/// A comp layer's slot: its `when` at the frame's comp time; its bounds
/// are NaN (not known).
fn comp_slot(frame: &When, layer: &CompLayer) -> CompSlot {
    comp_slot_at(frame, frame.comp_seconds(), layer)
}

/// [`comp_slot`] of a layer of a comp that is at `comp_seconds`.
fn comp_slot_at(frame: &When, comp_seconds: f64, layer: &CompLayer) -> CompSlot {
    let info = LayerInfo {
        start: layer.start,
        in_point: layer.in_point,
        out_point: layer.out_point,
        stretch: layer.stretch,
        draft: false,
        pixel_aspect: 1.0,
        duration: (layer.out_point - layer.in_point) / layer.stretch.abs(),
        adjustment: layer.adjustment,
        three_d: layer.three_d,
        solid: false,
        bounds: [f64::NAN; 4],
        comp_background: frame.layer.comp_background,
        to_world: layer.to_world,
        kind: layer.kind,
        id: layer.id,
    };
    let seconds = info.to_layer(comp_seconds);
    CompSlot {
        when: When {
            at: FrameTime {
                time: (seconds * f64::from(frame.at.scale)).round() as i32,
                ..frame.at
            },
            layer: info,
            ..*frame
        },
        effects: layer.effects.clone(),
        streams: layer.streams.clone(),
        keys: layer.keys.as_ref().and_then(keys::keyed),
        facts: layer.facts.clone(),
        tree: tree::Tree::of(layer),
        text_outlines: layer.text_outlines.clone(),
        nested: layer.nested.as_ref().map(|n| {
            Box::new(NestedSlots {
                info: n.info.clone(),
                layers: (n.layers.iter())
                    .map(|l| comp_slot_at(frame, n.time, l))
                    .collect(),
            })
        }),
    }
}

/// How far `t` is from keyframe `i` to the next, 0 to 1, eased as they say.
fn between(keys: &ParamKeys, i: usize, t: f64) -> f64 {
    let (a, b) = (keys.keys[i].time, keys.keys[i + 1].time);
    match keys.curve.as_ref().and_then(|c| c.keys.get(i..i + 2)) {
        Some([(_, left), (_, right)]) => bae_anim::progress(left, right, b - a, t - a),
        _ => ((t - a) / (b - a)).clamp(0.0, 1.0),
    }
}

impl FrameCall {
    /// The project's revision the frame is of.
    pub(crate) fn document(&self) -> u64 {
        self.animation.document
    }

    /// Whether `time / scale` is the frame's time.
    pub(crate) fn is_now(&self, time: ae::A_long, scale: ae::A_u_long) -> bool {
        let at = self.when.at;
        i64::from(time) * i64::from(at.scale) == i64::from(at.time) * i64::from(scale)
    }

    /// Parameter `index`'s definition at layer seconds `t`, unless an
    /// expression drives it: as it is now when it is not animated, else
    /// its keyframes' value there as BAE evaluates them. A layer parameter
    /// holds its layer as it is now, and its keyframes' layer at a
    /// keyframe (within `eps`) or in a hold keyframe's span.
    pub(crate) fn def_at(&self, index: usize, t: f64, eps: f64) -> Option<ae::PF_ParamDef> {
        let def = self.defs.get(index)?;
        // Before it renders: whichever parameter it asks for then, it will
        // ask for those with expressions there too (a simulation's steps).
        if !self.rendering {
            self.ask_values(t);
        }
        let keys = index
            .checked_sub(1)
            .and_then(|p| self.animation.params.iter().find(|k| k.param as usize == p));
        let Some(k) = keys else {
            return Some(*def);
        };
        if k.expression.is_some() {
            return Some(self.expression_at(*def, k, t));
        }
        let value = match &k.curve {
            Some(c) => {
                let (_, curve) = self.curves().iter().find(|(p, _)| *p == k.param)?;
                let v = curve.sample(bae_model::Time::from_seconds(t));
                let mut v = ParamValue::of(&descriptor(index as u32, def).kind, &v, c.s)?;
                // From the layer's corner, as the frame's own values.
                let [x, y] = layer_corner(&self.when.layer, self.when.scale);
                moved_point(&mut v, [-f64::from(x), -f64::from(y)]);
                v
            }
            None => known_key(&k.keys, t, eps)?.value.clone(),
        };
        let mut copy = *def;
        set_value(&mut copy, &value);
        Some(copy)
    }

    /// `def`, a parameter driven by an expression, at layer seconds `t`: BAE
    /// evaluated it at the times the plug-in asked for before. Another time
    /// is noted and gets the nearest value there is: BAE renders the frame again.
    fn expression_at(&self, def: ae::PF_ParamDef, k: &ParamKeys, t: f64) -> ae::PF_ParamDef {
        self.ask_values(t);
        let now = self.now();
        match nearest_sample(&k.samples, t) {
            Some((at, value)) if (at - t).abs() < (now - t).abs() => {
                let mut copy = def;
                set_value(&mut copy, value);
                copy
            }
            _ => def,
        }
    }

    /// Arbitrary data `index` at layer seconds `t`, if it is animated.
    pub(crate) fn data_at(&self, index: usize, t: f64) -> Option<ae::PF_ArbitraryH> {
        let mut keys = self.animation.params.iter();
        let keys = keys.find(|k| k.param as usize + 1 == index)?;
        let Some(ParamValue::Arbitrary(now)) = self.values.get(index - 1) else {
            return None;
        };
        // SAFETY: null, or the module that made this and outlives it.
        let module = unsafe { self.module.as_ref() }?;
        module.data_at(index, Some(keys), t, now).ok()
    }

    /// The frame's layer seconds.
    fn now(&self) -> f64 {
        f64::from(self.when.at.time) / f64::from(self.when.at.scale.max(1))
    }

    /// Notes that the plug-in asked for a parameter at layer seconds `t`, and whether
    /// BAE sent the values of those with expressions then.
    fn ask_values(&self, t: f64) {
        // Times go through BAE's own unit, some nanoseconds.
        let there = |at: f64| (at - t).abs() <= 1e-6;
        let Some(k) = self
            .animation
            .params
            .iter()
            .find(|k| k.expression.is_some())
        else {
            return;
        };
        if there(self.now()) {
            return;
        }
        let sent = nearest_sample(&k.samples, t).is_some_and(|s| there(s.0));
        let mut asked = self.asked_values.lock().unwrap_or_else(|e| e.into_inner());
        let (times, missing) = &mut *asked;
        *missing |= !sent;
        let i = times.partition_point(|a| *a < t - 1e-6);
        if !times.get(i).is_some_and(|a| there(*a)) {
            times.insert(i, t);
        }
    }

    /// The times [`Self::ask_values`] noted, all of them if BAE did not send one.
    pub(crate) fn take_asked_values(&self) -> Vec<f64> {
        let mut asked = self.asked_values.lock().unwrap_or_else(|e| e.into_inner());
        let (times, missing) = std::mem::take(&mut *asked);
        if missing { times } else { Vec::new() }
    }

    fn curves(&self) -> &[(u32, bae_anim::Curve)] {
        self.curves.get_or_init(|| {
            self.animation
                .params
                .iter()
                .filter_map(|k| {
                    let c = k.curve.as_ref()?;
                    let keys = c.keys.iter().cloned().collect();
                    let kind = if c.spatial {
                        bae_anim::CurveKind::Spatial
                    } else {
                        bae_anim::CurveKind::PerDimension
                    };
                    let mut curve = bae_anim::Curve::new(&keys, kind)?;
                    // As BAE evaluates the parameter at the frame's own time.
                    let index = k.param + 1;
                    let def = descriptor(index, self.defs.get(index as usize)?);
                    let kind = bae_aex_host::model::param_def(&def).def.kind;
                    if matches!(kind, bae_model::ParamKind::Slider { integer: true, .. }) {
                        curve = curve.counting();
                    }
                    if let Some([min, max]) = kind.range().filter(|[min, max]| min <= max) {
                        curve = curve.with_clamp(min, max);
                    }
                    Some((k.param, curve))
                })
                .collect()
        })
    }

    /// Whether layer parameter `index` is the effect's own layer.
    fn own_layer(&self, index: usize) -> bool {
        if index == 0 {
            return true;
        }
        match self.layer_id(index) {
            Some(id) => id == self.when.layer.id,
            None => self.defs.get(index).is_some_and(|d| {
                d.param_type == ae::PF_Param_LAYER
                    // SAFETY: a layer definition's member is `ld`.
                    && unsafe { d.u.ld.dephault } == ae::PF_LayerDefault_MYSELF as ae::A_long
            }),
        }
    }

    /// The id of the layer layer parameter `index` is set to.
    pub(crate) fn layer_id(&self, index: usize) -> Option<u32> {
        self.layer_ids
            .iter()
            .find(|(i, _)| *i == index)
            .map(|(_, id)| *id)
    }

    /// The handle of the comp's layer `id` (the effect's own is `when`).
    pub(crate) fn layer_handle(&mut self, id: u32) -> Option<ae::AEGP_LayerH> {
        if id == self.when.layer.id {
            return Some((&raw mut self.when).cast());
        }
        self.slot(id).map(|s| (&raw const s.when).cast_mut().cast())
    }

    /// Whether `id` is AE's hidden default camera, which the comp does not have.
    pub(crate) fn is_default_camera(&self, id: u32) -> bool {
        let hidden = self.default_camera.as_deref();
        hidden.is_some_and(|c| c.when.layer.id == id)
    }

    /// Layer `id` of the comp, or of one it shows.
    pub(crate) fn slot(&self, id: u32) -> Option<&CompSlot> {
        if self.is_default_camera(id) {
            return self.default_camera.as_deref();
        }
        let (_, slot) = find_slot(&self.comp, id, None)?;
        // SAFETY: a slot of `self`'s.
        Some(unsafe { &*slot })
    }

    /// The comp at comp second `t`, for what BAE has to work out itself: expressions, masks
    /// and texts that move. `None`: it was not sent, and is with the frame once it is drawn
    /// again; `what` is as in this one until then.
    pub(crate) fn then_at(&mut self, t: f64, what: &'static str) -> Option<&Moment> {
        // (Times go through BAE's own unit.)
        let near = |at: f64| (at - t).abs() <= 1e-6;
        let there = self.moments.iter().position(|m| near(m.time));
        if there.is_none() && !self.moments_wanted.iter().any(|at| near(*at)) {
            if self.moments_wanted.len() < MOST_MOMENTS {
                self.moments_wanted.push(t);
                crate::gaps::then(what);
            } else {
                crate::gaps::as_now(what);
            }
        }
        Some(&self.moments[there?])
    }

    /// The plug-in asks about the comp's layers what BAE did not send.
    pub(crate) fn want_layers(&mut self, what: LayerDetail) {
        self.layers_wanted = self.layers_wanted.max(Some(what));
    }

    /// The plug-in is told what may be otherwise in the next frame: where a layer or the
    /// camera is, the value of something that moves. In a frame rendered ahead that is an
    /// earlier frame's, so there is none.
    pub(crate) fn tells_of_now(&mut self) {
        self.told_old |= self.ahead;
    }

    /// The comp layer `id` is in, when that is not the effect's.
    pub(crate) fn nested_around(&self, id: u32) -> Option<&NestedSlots> {
        let (nested, _) = find_slot(&self.comp, id, None)?;
        // SAFETY: null or one of `self`'s.
        unsafe { nested.as_ref() }
    }

    /// The nested comp handle `comp` is; `None`: the effect's.
    pub(crate) fn nested(&self, comp: ae::AEGP_CompH) -> Option<&NestedSlots> {
        find_nested(&self.comp, &|n| std::ptr::eq(n, comp.cast()))
    }

    /// The nested comp whose item id is `id`.
    pub(crate) fn nested_item(&self, id: u32) -> Option<&NestedSlots> {
        find_nested(&self.comp, &|n| n.info.id == id)
    }

    /// Where layer `id` is in its comp (0 the top); the effect's own layer
    /// is alone in a comp BAE did not send.
    pub(crate) fn layer_index(&self, id: u32) -> Option<usize> {
        if self.comp.is_empty() {
            return (id == self.when.layer.id).then_some(0);
        }
        let layers = self.nested_around(id).map_or(&self.comp, |n| &n.layers);
        layers.iter().position(|s| s.when.layer.id == id)
    }

    /// Layer `id`'s effects (match names), when BAE sent the comp.
    pub(crate) fn layer_effects(&self, id: u32) -> Option<&[String]> {
        self.slot(id).map(|s| s.effects.as_slice())
    }

    /// The match name, name and category of the effect.
    pub(crate) fn names(&self) -> Option<[String; 3]> {
        // SAFETY: the module outlives its frames (null in tests).
        let d = &unsafe { self.module.as_ref() }?.descriptor;
        let match_name = d.match_name.as_str().to_owned();
        Some([match_name, d.name.clone(), d.category.clone()])
    }

    /// The pixels BAE sent for layer render `r`.
    pub(crate) fn rendered(&self, r: &LayerRender) -> Option<&ae::PF_EffectWorld> {
        self.renders
            .iter()
            .find(|(k, _)| {
                k.layer == r.layer && k.effects == r.effects && k.time.is(r.time.time, r.time.scale)
            })
            .map(|(_, w)| w)
    }

    /// The layer BAE sent for layer parameter `index`, at the frame's time.
    fn param_layer(&self, index: usize) -> Option<usize> {
        self.others
            .iter()
            .position(|(p, t, _)| *p as usize == index && self.is_now(t.time, t.scale))
    }

    /// It draws with layer parameter `index`, one [`Self::apart`]: that is made for the
    /// next frame too. Whether BAE did not send it for this one.
    fn reads_unsent(&mut self, index: usize) -> bool {
        let at = self.when.at;
        let read = (
            index as u32,
            LayerTime {
                time: at.time,
                scale: at.scale,
            },
        );
        if self.rendering && !self.read.contains(&read) {
            self.read.push(read);
        }
        self.param_layer(index).is_none()
    }

    /// What a checkout of layer parameter `param`'s layer (0: the effect's
    /// own) at `t`, not the frame's time, gets. One BAE did not send is noted:
    /// BAE renders the layer then and sends it next time.
    fn at_another_time(&mut self, param: u32, t: LayerTime) -> Checkout {
        let sent = self
            .others
            .iter()
            .position(|(p, at, _)| *p == param && at.is(t.time, t.scale));
        match sent {
            Some(i) if self.others[i].2.width == 0 => Checkout::Nothing,
            Some(i) => Checkout::Other(i),
            None => {
                if !self.wanted.contains(&(param, t)) {
                    self.wanted.push((param, t));
                }
                Checkout::Missing
            }
        }
    }
}

impl FrameCall {
    /// The depth of its pixels.
    fn depth(&self) -> Depth {
        match world_format(&self.input) {
            ARGB128 => Depth::Float,
            ARGB64 => Depth::Sixteen,
            _ => Depth::Eight,
        }
    }

    /// The pixels of layer parameter `index` (0: the effect's own layer) at `t`, not
    /// the frame's time, as PF_CHECKOUT_PARAM gives them. As in AE there are pixels
    /// before its layer starts too, empty ones, and none when it is set to none. Of a
    /// time BAE did not send it is what the frame has, and the frame is drawn again.
    fn layer_then(&mut self, index: usize, t: LayerTime) -> ae::PF_LayerDef {
        let own = self.own_layer(index);
        let got = if own || self.layer_id(index).is_some() {
            let whose = match own && !self.apart.contains(&index) {
                true => 0,
                false => index as u32,
            };
            if self.rendering && !self.read.contains(&(whose, t)) {
                self.read.push((whose, t));
            }
            self.at_another_time(whose, t)
        } else {
            Checkout::Nothing
        };
        match got {
            Checkout::Other(i) => {
                let mut world = self.others[i].2;
                let whole = self.whole_of(&world);
                if own && !same_rect(&whole, &world_rect(&world)) {
                    // All of its layer, as the frame's.
                    let all = Part::inside(whole, &world);
                    world = *all.0;
                    self.then.push(all);
                }
                (world.origin_x, world.origin_y) = (0, 0);
                world
            }
            Checkout::Nothing => {
                // SAFETY: all-zero is a layer without pixels; a layer definition's
                // member is `ld`.
                let (mut world, now): (ae::PF_LayerDef, _) =
                    unsafe { (std::mem::zeroed(), self.defs[index].u.ld) };
                if own || self.layer_id(index).is_some() {
                    let whole = self.whole_rect();
                    let size = if own || now.width == 0 {
                        lrect(whole.right - whole.left, whole.bottom - whole.top)
                    } else {
                        lrect(now.width, now.height)
                    };
                    let mut blank = Part::empty(size, world_format(&self.input));
                    blank.0.pix_aspect_ratio = self.input.pix_aspect_ratio;
                    world = *blank.0;
                    self.then.push(blank);
                }
                world
            }
            Checkout::Missing | Checkout::Input => {
                self.late |= self.rendering;
                let whole = if own { self.whole_input() } else { None };
                // SAFETY: a layer definition's member is `ld`.
                whole.unwrap_or_else(|| unsafe { self.defs[index].u.ld })
            }
        }
    }
}

/// What a SmartFX layer checkout gets.
#[derive(Clone, Copy, PartialEq)]
enum Checkout {
    /// The input.
    Input,
    /// A layer at another time, or a layer parameter's, that BAE sent
    /// (`others` index).
    Other(usize),
    /// A layer parameter set to none, or the layer before it starts or after
    /// it ends: no pixels.
    Nothing,
    /// The layer at a time BAE did not send.
    Missing,
}

/// A SmartFX layer checkout: its id, what it is, and what of it.
type LayerCheckout = (ae::A_long, Checkout, ae::PF_LRect);

/// A layer's picture, or a part of it, as one checkout has it: what the plug-in
/// asked for, in the rows of the whole (AE 26.2.1).
struct Part(Box<ae::PF_EffectWorld>);

impl Part {
    /// What of `world`'s pixels (none when it has none yet) is in `whole`, at its place;
    /// empty around it.
    fn inside(whole: ae::PF_LRect, world: &ae::PF_EffectWorld) -> Self {
        let mut all = Part::empty(whole, world_format(world));
        let seen = intersect(world_rect(world), whole);
        let px = pixel_bytes(world_format(world));
        let rows = if world.data.is_null() {
            seen.top..seen.top
        } else {
            seen.top..seen.bottom
        };
        for y in rows {
            // SAFETY: a row's pixels that are in both worlds.
            unsafe {
                let at = |w: &ae::PF_EffectWorld| {
                    let row = (y - w.origin_y) as usize * w.rowbytes as usize;
                    w.data
                        .cast::<u8>()
                        .add(row + (seen.left - w.origin_x) as usize * px)
                };
                let wide = (seen.right - seen.left) as usize * px;
                std::ptr::copy_nonoverlapping(at(world), at(&all.0), wide);
            }
        }
        all.0.pix_aspect_ratio = world.pix_aspect_ratio;
        all
    }

    /// `rect` with nothing in it.
    fn empty(rect: ae::PF_LRect, format: u32) -> Self {
        // SAFETY: all-zero is a valid PF_EffectWorld.
        let mut world: Box<ae::PF_EffectWorld> = Box::new(unsafe { std::mem::zeroed() });
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        make_world(w, h, format, &mut world);
        (world.origin_x, world.origin_y) = (rect.left, rect.top);
        Part(world)
    }

    /// `rect` of `of`, inside it; its pixels are `of`'s.
    fn of(of: &ae::PF_EffectWorld, rect: ae::PF_LRect) -> Self {
        let mut part = Box::new(*of);
        part.reserved0 = std::ptr::null_mut();
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        (part.width, part.height) = (w, h);
        (part.extent_hint.right, part.extent_hint.bottom) = (w, h);
        // (Nothing of the layer is asked for with a rect that need not be on it.)
        if w > 0 && h > 0 {
            (part.origin_x, part.origin_y) = (rect.left, rect.top);
            let [x, y] = [rect.left - of.origin_x, rect.top - of.origin_y].map(|d| d as usize);
            // (Where only its place is known yet, there are no pixels.)
            if !of.data.is_null() && [x, y] != [0, 0] {
                let first = y * of.rowbytes as usize + x * pixel_bytes(world_format(of));
                // SAFETY: a pixel of `rect`, which is inside `of`.
                part.data = unsafe { of.data.cast::<u8>().add(first) }.cast();
            }
        }
        Part(part)
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        // SAFETY: one with pixels of its own has them of `make_world`; no other has any
        // to free here.
        unsafe { free_world(&raw mut *self.0) };
    }
}

/// [`world_rect`] in BAE's words.
fn rect(w: &ae::PF_EffectWorld) -> Rect {
    let r = world_rect(w);
    Rect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

/// Where `w` is in its layer's pixels.
fn world_rect(w: &ae::PF_EffectWorld) -> ae::PF_LRect {
    ae::PF_LRect {
        left: w.origin_x,
        top: w.origin_y,
        right: w.origin_x + w.width,
        bottom: w.origin_y + w.height,
    }
}

fn same_rect(a: &ae::PF_LRect, b: &ae::PF_LRect) -> bool {
    (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
}

impl FrameCall {
    /// The layer, of which the input is what masks leave (or more, after effects that
    /// made it larger). A shape or text is as large as its comp, whatever reaches out.
    fn whole_rect(&self) -> ae::PF_LRect {
        self.whole_of(&self.input)
    }

    /// How large the layer is, at full resolution.
    fn layer_size(&self) -> [i32; 2] {
        let [x0, y0, x1, y1] = self.when.layer.bounds;
        [x1 - x0, y1 - y0].map(|v| v.max(0.0).ceil() as i32)
    }

    /// The same for its layer at another time, `world`.
    fn whole_of(&self, world: &ae::PF_EffectWorld) -> ae::PF_LRect {
        let (input, scale) = (world_rect(world), self.when.scale);
        let [x0, y0, x1, y1] = self.when.layer.bounds;
        let side = |v: f64| (v.max(0.0) * scale).ceil() as i32;
        let layer = lrect(side(x1 - x0), side(y1 - y0));
        let inside = input.left >= 0
            && input.top >= 0
            && input.right <= layer.right
            && input.bottom <= layer.bottom;
        let as_comp = matches!(self.when.layer.kind, LayerKind::Text | LayerKind::Shape);
        if inside || as_comp { layer } else { input }
    }

    /// The input with nothing where masks took it away, as large as the layer; nothing
    /// in all of it before its pixels are known. `None` where the input is all of it.
    fn whole_input(&mut self) -> Option<ae::PF_LayerDef> {
        let whole = self.whole_rect();
        let unknown = self.input.data.is_null();
        if !unknown && same_rect(&whole, &world_rect(&self.input)) {
            return None;
        }
        let part = self
            .whole
            .get_or_insert_with(|| Part::inside(whole, &self.input));
        Some(*part.0)
    }

    /// The picture `checkout` is of.
    fn checked_out(&self, checkout: Checkout) -> Option<&ae::PF_EffectWorld> {
        match checkout {
            Checkout::Input => Some(&self.input),
            Checkout::Other(i) => Some(&self.others[i].2),
            Checkout::Nothing | Checkout::Missing => None,
        }
    }

    /// What checkout `of` gets of its picture; `None`: all of it.
    fn part_of(&self, of: &LayerCheckout) -> Option<ae::PF_LRect> {
        let whole = world_rect(self.checked_out(of.1)?);
        let part = intersect(of.2, whole);
        (!same_rect(&part, &whole)).then_some(part)
    }
}

/// Notes what the plug-in asked for that BAE does not give yet, and fails
/// the callback.
pub(crate) fn unsupported(call: &mut Call, what: &str) -> ae::PF_Err {
    // Asked between commands: AE 26.2.1 answers PF_CHECKOUT_PARAM so (the
    // probe, from a thread of its own after SMART_RENDER).
    if call.outside {
        return crate::gaps::refused(ae::PF_Err_INTERNAL_STRUCT_DAMAGED as ae::PF_Err);
    }
    call.unsupported.get_or_insert_with(|| what.to_owned());
    crate::gaps::once(crate::gaps::Key::Text(what.to_owned()), || {
        format!("refused: {what}")
    });
    ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err
}

/// The call of the command a plug-in is in, for suite functions that are
/// given no effect (streams).
#[cfg(not(test))]
static RUNNING: AtomicPtr<Call> = AtomicPtr::new(std::ptr::null_mut());

// Tests run plug-ins side by side, which a runner never does.
#[cfg(test)]
thread_local! {
    static RUNNING: AtomicPtr<Call> = const { AtomicPtr::new(std::ptr::null_mut()) };
}

/// `call` is the running one from now on; the one before.
fn now_running(call: *mut Call) -> *mut Call {
    #[cfg(not(test))]
    return RUNNING.swap(call, Ordering::Relaxed);
    #[cfg(test)]
    RUNNING.with(|running| running.swap(call, Ordering::Relaxed))
}

/// The call of the command a plug-in is in.
///
/// # Safety
/// Only while the plug-in runs a command, on its thread.
pub(crate) unsafe fn running<'a>() -> Option<&'a mut Call> {
    #[cfg(not(test))]
    let call = RUNNING.load(Ordering::Relaxed);
    #[cfg(test)]
    let call = RUNNING.with(|running| running.load(Ordering::Relaxed));
    // SAFETY: `run` sets it for the duration of the command.
    unsafe { call.as_mut() }
}

/// What a plug-in is handed for its commands, at the same addresses for an
/// instance from command to command and frame to frame, as AE 26.2.1 does:
/// in_data, out_data, the extra of SMART_PRE_RENDER and SMART_RENDER (one
/// place for both), what it points to, and the effect_ref, which stands for
/// the call running (the probe: also between SMART_PRE_RENDER and
/// SMART_RENDER). Plug-ins keep these addresses. BAE's own structs are
/// copied in before a command and back after it.
#[repr(C)]
pub(crate) struct Handed {
    /// [`HANDED`]: tells an effect_ref that is one of these from a `Call`.
    tag: u64,
    /// The call it stands for while a command runs.
    call: AtomicPtr<Call>,
    /// A command uses it (one inside another gets BAE's own structs).
    busy: bool,
    in_data: std::mem::MaybeUninit<ae::PF_InData>,
    out_data: std::mem::MaybeUninit<ae::PF_OutData>,
    extra: ExtraRoom,
    pre_input: std::mem::MaybeUninit<ae::PF_PreRenderInput>,
    pre_output: std::mem::MaybeUninit<ae::PF_PreRenderOutput>,
    pre_cb: std::mem::MaybeUninit<ae::PF_PreRenderCallbacks>,
    smart_input: std::mem::MaybeUninit<ae::PF_SmartRenderInput>,
    smart_cb: std::mem::MaybeUninit<ae::PF_SmartRenderCallbacks>,
}

/// Room for either extra.
#[repr(C, align(16))]
struct ExtraRoom([u8; 64]);

const _: () = assert!(size_of::<ae::PF_PreRenderExtra>() <= 64);
const _: () = assert!(size_of::<ae::PF_SmartRenderExtra>() <= 64);

/// Not the first bytes of a `Call` (a `Vec`'s pointer, length or capacity).
const HANDED: u64 = u64::from_le_bytes(*b"BAE hand");

impl Handed {
    fn new() -> Box<Handed> {
        Box::new(Handed {
            tag: HANDED,
            call: AtomicPtr::new(std::ptr::null_mut()),
            busy: false,
            in_data: std::mem::MaybeUninit::uninit(),
            out_data: std::mem::MaybeUninit::uninit(),
            extra: ExtraRoom([0; 64]),
            pre_input: std::mem::MaybeUninit::uninit(),
            pre_output: std::mem::MaybeUninit::uninit(),
            pre_cb: std::mem::MaybeUninit::uninit(),
            smart_input: std::mem::MaybeUninit::uninit(),
            smart_cb: std::mem::MaybeUninit::uninit(),
        })
    }
}

/// What a plug-in is handed for `call` (tests).
#[cfg(test)]
pub(crate) fn handed_for(call: *mut Call) -> Box<Handed> {
    let handed = Handed::new();
    handed.call.store(call, Ordering::Relaxed);
    handed
}

/// The call an effect_ref stands for: one of [`Handed`], or a `Call` itself
/// (BAE's own calls into its callbacks).
pub(crate) fn resolve(effect_ref: ae::PF_ProgPtr) -> *mut Call {
    if effect_ref.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: an effect_ref is a `Handed` or a `Call`; both are at least 8
    // bytes, aligned.
    match unsafe { *effect_ref.cast::<u64>() } {
        HANDED => {
            // SAFETY: as just seen.
            let handed = unsafe { &*effect_ref.cast::<Handed>() };
            handed.call.load(Ordering::Relaxed)
        }
        _ => effect_ref.cast(),
    }
}

/// The call `effect_ref` is; for null, which AE takes too (Swarm Builder's
/// `transform_world`), the one running.
///
/// # Safety
/// `effect_ref` is null or the `Call` the host passed in `in_data`; called
/// while the plug-in runs a command.
pub(crate) unsafe fn call<'a>(effect_ref: ae::PF_ProgPtr) -> &'a mut Call {
    // SAFETY: we put a `*mut Call` there for the duration of the command.
    match unsafe { resolve(effect_ref).as_mut() } {
        Some(call) => call,
        // SAFETY: as the caller accepts.
        None => unsafe { running() }.unwrap_or_else(no_command),
    }
}

/// The call of a plug-in that calls the host while none of its commands runs
/// (from a thread of its own, after the command): one with no frame, which
/// the callbacks answer with an error, and not a panic.
fn no_command<'a>() -> &'a mut Call {
    thread_local! {
        static NONE: std::cell::Cell<*mut Call> = const { std::cell::Cell::new(std::ptr::null_mut()) };
    }
    crate::gaps::once(crate::gaps::Key::Text("outside a command".into()), || {
        "the plug-in called the host while no command ran".to_owned()
    });
    NONE.with(|none| {
        if none.get().is_null() {
            none.set(Box::into_raw(Box::new(Call::default())));
        }
        // SAFETY: a call of this thread's, never freed, with nothing in it.
        let call = unsafe { &mut *none.get() };
        call.frame = None;
        call.outside = true;
        call
    })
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
    if call.frame.is_some() {
        // Only while it sets its parameters up.
        return crate::gaps::refused(ae::PF_Err_INVALID_CALLBACK as ae::PF_Err);
    }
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
            trace!("register_ui {info:?}");
            // SAFETY: `effect_ref` is this command's `Call`.
            unsafe { call(effect_ref).custom_ui = Some(*info) };
            ae::PF_Err_NONE as ae::PF_Err
        }
        None => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// Of `samples` (in time order) the one nearest to `t`.
fn nearest_sample(samples: &[(f64, ParamValue)], t: f64) -> Option<&(f64, ParamValue)> {
    let next = samples.partition_point(|(at, _)| *at < t);
    let near = &samples[next.saturating_sub(1)..samples.len().min(next + 1)];
    near.iter()
        .min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs()))
}

/// The keyframe whose value parameter keys `keys` hold at layer seconds
/// `t`, when that is known without interpolating: before the first, after
/// the last, at a keyframe, or after a hold keyframe.
fn known_key(keys: &[ParamKey], t: f64, eps: f64) -> Option<&ParamKey> {
    let (first, last) = (keys.first()?, keys.last()?);
    if t <= first.time + eps {
        return Some(first);
    }
    if t >= last.time - eps {
        return Some(last);
    }
    if let Some(k) = keys.iter().find(|k| (k.time - t).abs() <= eps) {
        return Some(k);
    }
    let before = &keys[keys.partition_point(|k| k.time <= t) - 1];
    before.hold.then_some(before)
}

pub(crate) unsafe extern "C" fn checkout_param(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    what_time: ae::A_long,
    time_step: ae::A_long,
    time_scale: ae::A_u_long,
    param: *mut ae::PF_ParamDef,
) -> ae::PF_Err {
    // SAFETY: as the plug-in's call.
    let err = unsafe { checkout(effect_ref, index, what_time, time_step, time_scale, param) };
    if err != ae::PF_Err_NONE as ae::PF_Err {
        if trace::on() {
            // SAFETY: called while the plug-in runs a command.
            let defs = unsafe { running() }
                .and_then(|c| c.frame.as_ref())
                .map(|f| f.defs.len());
            trace!(
                "checkout_param {index} at {what_time}/{time_scale} refused ({err}), definitions {defs:?}"
            );
        }
        // A definition the host did not fill is empty: plug-ins keep and free
        // what they find there (Red Giant Universe).
        // SAFETY: the plug-in's definition, or null; all-zero is a valid one.
        if let Some(param) = unsafe { param.as_mut() } {
            // SAFETY: all-zero is a valid PF_ParamDef.
            *param = unsafe { std::mem::zeroed() };
        }
    }
    err
}

/// What AE checks out for parameter `index` of an effect that has `count`
/// (the input layer one of them) and not that one: all zero, but for the one
/// right after them, which has no data.
fn no_parameter(index: ae::PF_ParamIndex, count: usize) -> ae::PF_ParamDef {
    // SAFETY: all-zero is a valid PF_ParamDef.
    let mut def: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
    if usize::try_from(index).is_ok_and(|i| i == count) {
        def.param_type = ae::PF_Param_NO_DATA;
    }
    def
}

/// PF_CHECKOUT_PARAM's answer; what it fails leaves `param` to the caller.
///
/// # Safety
/// As `checkout_param`.
unsafe fn checkout(
    effect_ref: ae::PF_ProgPtr,
    index: ae::PF_ParamIndex,
    what_time: ae::A_long,
    _time_step: ae::A_long,
    time_scale: ae::A_u_long,
    param: *mut ae::PF_ParamDef,
) -> ae::PF_Err {
    // The native editor may request its own input from a worker thread.
    // SAFETY: the call and the input definition live for the entire command.
    let current: &Call = unsafe { call(effect_ref) };
    if index == 0
        && let Some(dialog) = &current.dialog
        && let Some(frame) = &current.frame
        // SAFETY: the plug-in supplies one writable definition.
        && let Some(out) = unsafe {param.as_mut()}
    {
        let at = LayerTime {
            time: what_time,
            scale: time_scale.max(1),
        };
        let Some(world) = dialog.checkout(frame.when.layer, at) else {
            return ae::PF_Err_BAD_CALLBACK_PARAM as _;
        };
        *out = frame.defs[0];
        out.u.ld = world;
        return ae::PF_Err_NONE as _;
    }
    // SAFETY: ordinary callbacks run on the command thread.
    let call = unsafe { call(effect_ref) };
    let Some(frame) = call.frame.as_mut() else {
        return unsupported(call, "parameters outside a render");
    };
    // A parameter the effect does not have is checked out all the same, empty;
    // the one right after its own has no data (AE 26.2.1, at every command:
    // Red Giant Universe asks for it).
    if usize::try_from(index).map_or(true, |i| i >= frame.defs.len()) {
        // SAFETY: the plug-in's out definition, or null.
        let Some(out) = (unsafe { param.as_mut() }) else {
            return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
        };
        *out = no_parameter(index, frame.defs.len());
        return ae::PF_Err_NONE as ae::PF_Err;
    }
    let index = index as usize;
    let now = frame.is_now(what_time, time_scale);
    let apart = now && frame.apart.contains(&index);
    let def = if now && !(apart && frame.reads_unsent(index)) {
        frame.defs.get(index).copied()
    } else {
        let Some(&now) = frame.defs.get(index) else {
            return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
        };
        if now.param_type == ae::PF_Param_LAYER {
            // SAFETY: `param` is the plug-in's out definition.
            let Some(out) = (unsafe { param.as_mut() }) else {
                return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
            };
            *out = as_checked_out(&now);
            out.u.ld = frame.layer_then(
                index,
                LayerTime {
                    time: what_time,
                    scale: time_scale.max(1),
                },
            );
            return ae::PF_Err_NONE as ae::PF_Err;
        }
        let scale = f64::from(time_scale.max(1));
        if now.param_type == ae::PF_Param_ARBITRARY_DATA {
            let made = frame.data_at(index, f64::from(what_time) / scale);
            let mut def = now;
            if let (Some(handle), Some(frame)) = (made, call.frame.as_mut()) {
                def.u.arb_d.value = handle;
                frame.arbitrary.push((index, handle));
            }
            // SAFETY: `param` is the plug-in's out definition.
            let Some(out) = (unsafe { param.as_mut() }) else {
                return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
            };
            *out = def;
            return ae::PF_Err_NONE as ae::PF_Err;
        }
        match frame.def_at(index, f64::from(what_time) / scale, 0.5 / scale) {
            Some(def) => Some(def),
            None => return unsupported(call, "a parameter's value at another time"),
        }
    };
    // SAFETY: `param` is the plug-in's out definition.
    match (def, unsafe { param.as_mut() }) {
        (Some(def), Some(out)) => {
            *out = as_checked_out(&def);
            if index == 0
                && let Some(whole) = frame.whole_input()
            {
                out.u.ld = whole;
            }
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

pub(crate) unsafe extern "C" fn checkin_param(
    effect_ref: ae::PF_ProgPtr,
    param: *mut ae::PF_ParamDef,
) -> ae::PF_Err {
    // SAFETY: checkout_param allocated this layer for the duration of checkout.
    if let Some(def) = unsafe { param.as_ref() }
        && def.param_type == ae::PF_Param_LAYER
    {
        // SAFETY: the callback and checked layer belong to this command.
        let (call, data): (&Call, _) = unsafe { (call(effect_ref), def.u.ld.data) };
        if let Some(dialog) = &call.dialog {
            dialog.checkin(data as usize);
        }
    }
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

/// What a plug-in renders after `pre`: its part of the output `wanted`, or
/// all it said when it returns more.
fn rendered_rect(pre: &ae::PF_PreRenderOutput, wanted: ae::PF_LRect) -> ae::PF_LRect {
    let extra = ae::PF_RenderOutputFlag_RETURNS_EXTRA_PIXELS as u32;
    if pre.flags as u32 & extra != 0 {
        pre.result_rect
    } else {
        intersect(pre.result_rect, wanted)
    }
}

/// AE's largest layer and buffer, on each side: past it a plug-in gets no memory.
const MOST_SIDE: i32 = 30_000;

/// Runs `draw`, which makes the picture at `rect` of its layer, for the frame's output:
/// where that is another rect it gets a world of its own, and what of it is in the
/// output is copied there; the rest of the output is transparent. Nothing is drawn when
/// none of it is.
fn drawn_at(
    frame: *mut FrameCall,
    rect: ae::PF_LRect,
    draw: impl FnOnce() -> Result<(), Error>,
) -> Result<(), Error> {
    // SAFETY: `frame` is the live call's frame.
    let target = unsafe { (*frame).output };
    let wanted = world_rect(&target);
    if same_rect(&rect, &wanted) {
        return draw();
    }
    let len = target.rowbytes as usize * target.height as usize;
    // SAFETY: `target` is the output frame.
    unsafe { std::ptr::write_bytes(target.data.cast::<u8>(), 0, len) };
    let shown = intersect(rect, wanted);
    if shown.right <= shown.left {
        return Ok(());
    }
    let format = world_format(&target);
    // SAFETY: all-zero is a valid PF_EffectWorld.
    let mut own: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
    make_world(
        rect.right - rect.left,
        rect.bottom - rect.top,
        format,
        &mut own,
    );
    (own.origin_x, own.origin_y) = (rect.left, rect.top);
    own.pix_aspect_ratio = target.pix_aspect_ratio;
    // SAFETY: `frame` is the live call's frame.
    unsafe { (*frame).output = own };
    let drawn = draw();
    // SAFETY: the frame's output is the world made above; `shown` is inside it and
    // inside `target`.
    unsafe {
        let mut own = (*frame).output;
        (*frame).output = target;
        let px = pixel_bytes(format);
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
    drawn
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

/// The GPU a frame is rendered on without one, as AE says it.
const NO_DEVICE: ae::A_u_long = ae::A_u_long::MAX;

/// A plug-in's GPU set up (GPU_DEVICE_SETUP): its data and the framework.
struct GpuSetup {
    data: usize,
    framework: ae::PF_GPU_Framework,
}

/// A float world (ARGB) as tightly packed GPU rows (BGRA float).
///
/// # Safety
/// `world` is a valid float world.
unsafe fn to_bgra(world: &ae::PF_EffectWorld) -> Vec<u8> {
    let (w, h) = (world.width.max(0) as usize, world.height.max(0) as usize);
    let mut out = vec![0u8; w * h * 16];
    let rows = out.as_mut_ptr() as usize;
    let world_at = Shared(std::ptr::from_ref(world));
    in_bands(0, h as i32, &|y0, y1| {
        // SAFETY: the world outlives the call; each band writes its rows.
        let world = unsafe { &*world_at.get() };
        for y in y0..y1 {
            for x in 0..w as i32 {
                // SAFETY: (x, y) is inside the world and the rows.
                unsafe {
                    let [a, r, g, b] = load_pixel(world, x, y);
                    let at = (rows as *mut f32).add((y as usize * w + x as usize) * 4);
                    for (k, v) in [b, g, r, a].into_iter().enumerate() {
                        at.add(k).write_unaligned(v);
                    }
                }
            }
        }
    });
    out
}

/// GPU rows (BGRA float) into a float world (ARGB).
///
/// # Safety
/// `world` is a valid float world as big as the rows.
unsafe fn from_bgra(bytes: &[u8], world: &ae::PF_EffectWorld) {
    let w = world.width.max(0) as usize;
    let rows = bytes.as_ptr() as usize;
    let world_at = Shared(std::ptr::from_ref(world));
    in_bands(0, world.height, &|y0, y1| {
        // SAFETY: the world outlives the call; each band writes its rows.
        let world = unsafe { &*world_at.get() };
        for y in y0..y1 {
            for x in 0..w as i32 {
                // SAFETY: (x, y) is inside the rows and the world.
                unsafe {
                    let at = (rows as *const f32).add((y as usize * w + x as usize) * 4);
                    let [b, g, r, a] = std::array::from_fn(|k| at.add(k).read_unaligned());
                    store_pixel(world, x, y, [a, r, g, b]);
                }
            }
        }
    });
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
    req: *const ae::PF_RenderRequest,
    what_time: ae::A_long,
    _time_step: ae::A_long,
    time_scale: ae::A_u_long,
    result: *mut ae::PF_CheckoutResult,
) -> ae::PF_Err {
    // SAFETY: the plug-in's request, or null.
    let traced = unsafe { req.as_ref() }.map(|r| {
        (
            [r.rect.left, r.rect.top, r.rect.right, r.rect.bottom],
            r.channel_mask,
            r.preserve_rgb_of_zero_alpha,
        )
    });
    trace!(
        "checkout_layer index={index} id={checkout_id} time={what_time}/{time_scale} request={traced:?}"
    );
    // SAFETY: `effect_ref` is this command's `Call`.
    let call = unsafe { call(effect_ref) };
    let Some(frame) = call.frame.as_mut() else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    // SAFETY: `result` is the plug-in's out struct.
    let Some(result) = (unsafe { result.as_mut() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    // The input, or a layer parameter: AE refuses others.
    let of_a_layer = index == 0
        || usize::try_from(index)
            .ok()
            .and_then(|i| frame.defs.get(i))
            .is_some_and(|def| def.param_type == ae::PF_Param_LAYER);
    if !of_a_layer {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    }
    let asked_time = LayerTime {
        time: what_time,
        scale: time_scale,
    };
    // At the steps of a simulation it reads its parameters too.
    if !frame.rendering && time_scale > 0 {
        frame.ask_values(asked_time.seconds());
    }
    let checkout = if frame.apart.contains(&(index as usize)) {
        match frame.param_layer(index as usize) {
            Some(i) if frame.is_now(what_time, time_scale) => Checkout::Other(i),
            _ => frame.at_another_time(index as u32, asked_time),
        }
    } else if !frame.own_layer(index as usize) {
        match frame.param_layer(index as usize) {
            // (0: set to none.)
            _ if frame.layer_id(index as usize).unwrap_or(0) == 0 => Checkout::Nothing,
            _ if !frame.is_now(what_time, time_scale) => {
                frame.at_another_time(index as u32, asked_time)
            }
            Some(i) => Checkout::Other(i),
            // Its picture comes when the frame renders: what the plug-in is told now is
            // not what it renders with.
            None if !frame.rendering => Checkout::Missing,
            None => Checkout::Nothing,
        }
    } else if frame.is_now(what_time, time_scale) {
        Checkout::Input
    } else {
        frame.at_another_time(0, asked_time)
    };
    if checkout == Checkout::Input {
        // SAFETY: the plug-in's request, or null.
        if let Some(request) = unsafe { req.as_ref() } {
            frame.asks_whole |= request.preserve_rgb_of_zero_alpha != 0;
            let r = request.rect;
            frame.input_asked = Some(match frame.input_asked {
                Some(a) => ae::PF_LRect {
                    left: a.left.min(r.left),
                    top: a.top.min(r.top),
                    right: a.right.max(r.right),
                    bottom: a.bottom.max(r.bottom),
                },
                None => r,
            });
        }
    }
    // (A missing one: as big as the input.)
    let bounds = match checkout {
        Checkout::Missing if frame.apart.contains(&(index as usize)) => frame.whole_rect(),
        Checkout::Input | Checkout::Missing => world_rect(&frame.input),
        Checkout::Other(i) => world_rect(&frame.others[i].2),
        Checkout::Nothing => lrect(0, 0),
    };
    // SAFETY: the plug-in's request, or null.
    let asked = unsafe { req.as_ref() }.map_or(bounds, |r| intersect(r.rect, bounds));
    // SAFETY: all-zero is a valid PF_CheckoutResult.
    *result = unsafe { std::mem::zeroed() };
    // What it asked for of the layer (AE), the picture it gets.
    result.result_rect = asked;
    result.max_result_rect = bounds;
    // (Nothing: 0/0, as the picture there is not.)
    result.par = match checkout {
        Checkout::Input | Checkout::Missing => frame.input.pix_aspect_ratio,
        Checkout::Other(i) => frame.others[i].2.pix_aspect_ratio,
        Checkout::Nothing => ae::PF_RationalScale { num: 0, den: 0 },
    };
    // The layer, whatever masks leave of it, and at full resolution at any.
    [result.ref_width, result.ref_height] = match checkout {
        Checkout::Other(i) if frame.others[i].0 != 0 => {
            let full = |side: i32| (f64::from(side) / frame.when.scale).round() as i32;
            [full(bounds.right), full(bounds.bottom)]
        }
        Checkout::Nothing => [0, 0],
        _ => frame.layer_size(),
    };
    let own = match checkout {
        Checkout::Input | Checkout::Missing => true,
        Checkout::Other(i) => frame.others[i].0 == 0,
        Checkout::Nothing => false,
    };
    result.solid = (own && frame.when.layer.solid).into();
    frame.checkouts.push((checkout_id, checkout, asked));
    ae::PF_Err_NONE as ae::PF_Err
}

/// What the frame is kept under besides its parameters and input ([`FrameCall::mixed`]).
unsafe extern "C" fn guid_mix_in(
    effect_ref: ae::PF_ProgPtr,
    size: ae::A_u_long,
    bytes: *const c_void,
) -> ae::PF_Err {
    // SAFETY: `effect_ref` is this command's `Call`.
    if let Some(frame) = unsafe { call(effect_ref) }.frame.as_mut() {
        let bytes: &[u8] = match bytes.is_null() {
            true => &[],
            // SAFETY: the plug-in's bytes, as many as it says.
            false => unsafe { std::slice::from_raw_parts(bytes.cast(), size as usize) },
        };
        let mut h = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&(frame.mixed, bytes), &mut h);
        frame.mixed = Some(std::hash::Hasher::finish(&h));
    }
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn guid_mix_in_undeclared(
    _: ae::PF_ProgPtr,
    _: ae::A_u_long,
    _: *const c_void,
) -> ae::PF_Err {
    crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err)
}

unsafe extern "C" fn checkout_layer_pixels(
    effect_ref: ae::PF_ProgPtr,
    checkout_id: ae::A_long,
    pixels: *mut *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    trace!("checkout_layer_pixels id={checkout_id}");
    // SAFETY: `effect_ref` is this command's `Call`.
    let call = unsafe { call(effect_ref) };
    // SAFETY: `pixels` is the plug-in's out pointer.
    let (Some(frame), Some(out)) = (call.frame.as_mut(), unsafe { pixels.as_mut() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    let Some(&asked) = frame.checkouts.iter().find(|c| c.0 == checkout_id) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    if !frame.parts.iter().any(|(id, _)| *id == checkout_id)
        && let Some(whole) = frame.checked_out(asked.1)
    {
        let rect = frame.part_of(&asked).unwrap_or(world_rect(whole));
        // (Nothing of a layer parameter's layer: no picture, as in AE.)
        let of_param = matches!(asked.1, Checkout::Other(i) if frame.others[i].0 != 0);
        if of_param && (rect.left >= rect.right || rect.top >= rect.bottom) {
            *out = std::ptr::null_mut();
            return ae::PF_Err_NONE as ae::PF_Err;
        }
        let part = Part::of(whole, rect);
        frame.parts.push((checkout_id, part));
    }
    let part = frame.parts.iter_mut().find(|(id, _)| *id == checkout_id);
    *out = match asked.1 {
        _ if let Some((_, part)) = part => &raw mut *part.0,
        Checkout::Input | Checkout::Other(_) | Checkout::Nothing => std::ptr::null_mut(),
        Checkout::Missing => return unsupported(call, "the layer at a time it was not rendered"),
    };
    trace!(
        "checkout_layer_pixels id={checkout_id}: {:?} {}",
        *out,
        trace::world(*out)
    );
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn checkin_layer_pixels(_: ae::PF_ProgPtr, _: ae::A_long) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn checkout_output(
    effect_ref: ae::PF_ProgPtr,
    output: *mut *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    trace!("checkout_output");
    // SAFETY: `effect_ref` is this command's `Call`.
    let frame = unsafe { call(effect_ref) }.frame.as_mut();
    // SAFETY: `output` is the plug-in's out pointer.
    match (frame, unsafe { output.as_mut() }) {
        (Some(frame), Some(out)) => {
            *out = &raw mut frame.output;
            trace!("checkout_output: {:?} {}", *out, trace::world(*out));
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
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
        None => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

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
    // SAFETY: the caller guarantees valid worlds, or null.
    let Some(dst) = (unsafe { dst.as_ref() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    // SAFETY: as above.
    let src = unsafe { src.as_ref() }.unwrap_or(dst);
    // SAFETY: `area` is null or a rect.
    let (left, top, right, bottom) = match unsafe { area.as_ref() } {
        Some(r) => (r.left, r.top, r.right, r.bottom),
        None => (0, 0, dst.width, dst.height),
    };
    let (right, bottom) = (right.min(dst.width), bottom.min(dst.height));
    let (src, dst, refcon) = (Shared(src), Shared(dst), Shared(refcon));
    // The first error stops every band.
    let error = AtomicI32::new(0);
    let rows = |y0: i32, y1: i32| {
        let (src, dst, refcon) = (src.get(), dst.get(), refcon.get());
        let at = |w: &ae::PF_EffectWorld, x: i32, y: i32| {
            let offset = y as isize * w.rowbytes as isize + x as isize * size_of::<P>() as isize;
            // SAFETY: callers pass (x, y) inside `w`.
            unsafe { w.data.cast::<u8>().offset(offset).cast::<P>() }
        };
        for y in y0..y1 {
            if error.load(Ordering::Relaxed) != 0 {
                return;
            }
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
                // SAFETY: both pointers address pixels; AE calls pixel
                // functions from several threads too.
                let err = unsafe { pix(refcon, x, y, from, at(dst, x, y)) };
                if err != 0 {
                    let _ = error.compare_exchange(0, err, Ordering::Relaxed, Ordering::Relaxed);
                    return;
                }
            }
        }
    };
    in_bands(top.max(0), bottom, &rows);
    error.load(Ordering::Relaxed)
}

/// A pointer handed to the iteration threads (AE's pixel functions run on
/// several threads).
#[derive(Clone, Copy)]
struct Shared<T>(T);
// SAFETY: the plug-in's worlds and refcon outlive the iteration, and AE
// shares them across its iteration threads the same way.
unsafe impl<T> Send for Shared<T> {}
// SAFETY: as above.
unsafe impl<T> Sync for Shared<T> {}

impl<T: Copy> Shared<T> {
    /// The pointer (a method, so closures take the whole `Shared`).
    fn get(&self) -> T {
        self.0
    }
}

/// Rows per thread, at least.
const BAND_ROWS: i32 = 32;

/// Runs `rows` over `top..bottom` in bands, one thread per core (at most).
fn in_bands(top: i32, bottom: i32, rows: &(dyn Fn(i32, i32) + Sync)) {
    let height = (bottom - top).max(0);
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min((height / BAND_ROWS).max(1) as usize) as i32;
    if threads <= 1 {
        rows(top, bottom);
        return;
    }
    let band = (height + threads - 1) / threads;
    std::thread::scope(|scope| {
        for i in 0..threads {
            let (y0, y1) = (top + i * band, (top + (i + 1) * band).min(bottom));
            if y0 < y1 {
                scope.spawn(move || rows(y0, y1));
            }
        }
    });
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
    trace!(
        "iterate8 src={} area={} dst={}",
        trace::world(src),
        trace::rect(area),
        trace::world(dst)
    );
    let Some(pix) = pix else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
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
    trace!(
        "iterate16 src={} area={} dst={}",
        trace::world(src),
        trace::rect(area),
        trace::world(dst)
    );
    let Some(pix) = pix else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    // SAFETY: the plug-in passes worlds the host gave it.
    unsafe { iterate_world(src, area, [0, 0], Outside::Skip, refcon, pix, dst) }
}

/// Pixel (`x`, `y`) of `world` as ARGB, 0–1 (float worlds as they are).
///
/// # Safety
/// The pixel is inside the world.
/// Straight colour (AE's worlds hold it) premultiplied: ARGB.
fn premultiplied([a, r, g, b]: [f32; 4]) -> [f32; 4] {
    [a, r * a, g * a, b * a]
}

/// Premultiplied colour back to straight (none where transparent).
fn straight([a, r, g, b]: [f32; 4]) -> [f32; 4] {
    if a > 0.0 {
        [a, r / a, g / a, b / a]
    } else {
        [0.0; 4]
    }
}

pub(crate) unsafe fn load_pixel(world: &ae::PF_EffectWorld, x: i32, y: i32) -> [f32; 4] {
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
pub(crate) unsafe fn store_pixel(world: &ae::PF_EffectWorld, x: i32, y: i32, v: [f32; 4]) {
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

/// The channels of pixel (`x`, `y`) of `world`, ARGB, as the numbers they are
/// kept as.
///
/// # Safety
/// The pixel is inside the world.
unsafe fn channels(world: &ae::PF_EffectWorld, x: i32, y: i32) -> [f64; 4] {
    let format = world_format(world);
    let at = y as usize * world.rowbytes as usize + x as usize * pixel_bytes(format);
    // SAFETY: the caller keeps (x, y) inside the world.
    unsafe {
        let p = world.data.cast::<u8>().add(at);
        match format {
            ARGB128 => std::array::from_fn(|k| p.cast::<f32>().add(k).read_unaligned().into()),
            ARGB64 => std::array::from_fn(|k| p.cast::<u16>().add(k).read_unaligned().into()),
            _ => std::array::from_fn(|k| (*p.add(k)).into()),
        }
    }
}

/// What a full channel of `world` is kept as.
fn full(world: &ae::PF_EffectWorld) -> f64 {
    match world_format(world) {
        ARGB128 => 1.0,
        ARGB64 => 32768.0,
        _ => 255.0,
    }
}

/// Sets pixel (`x`, `y`) of `world` to the ARGB numbers `v`, rounded for whole
/// ones.
///
/// # Safety
/// The pixel is inside the world.
unsafe fn set_channels(world: &ae::PF_EffectWorld, x: i32, y: i32, v: [f64; 4]) {
    let format = world_format(world);
    let at = y as usize * world.rowbytes as usize + x as usize * pixel_bytes(format);
    // SAFETY: the caller keeps (x, y) inside the world.
    unsafe {
        let p = world.data.cast::<u8>().add(at);
        for (k, v) in v.into_iter().enumerate() {
            match format {
                ARGB128 => p.cast::<f32>().add(k).write_unaligned(v as f32),
                ARGB64 => {
                    let v = v.clamp(0.0, 32768.0).round() as u16;
                    p.cast::<u16>().add(k).write_unaligned(v);
                }
                _ => *p.add(k) = v.clamp(0.0, 255.0).round() as u8,
            }
        }
    }
}

/// Along one axis, for each pixel of `to` that is inside a world of `size`: the
/// source pixels under it and how much of it each covers, of a source `of` long
/// where `from` is stretched over `to`. A pixel that is smaller than the source's
/// counts as one of those, so that a larger picture is a soft one. In 1/65536 as
/// AE has it, which is not quite the ratio.
fn shares(from: [i32; 2], of: i32, to: [i32; 2], size: i32) -> Vec<Vec<(i32, f64)>> {
    const ONE: i64 = 1 << 16;
    let ratio = i64::from(from[1] - from[0]) * ONE / i64::from(to[1] - to[0]);
    let wide = ratio.max(ONE);
    (to[0].max(0)..to[1].min(size))
        .map(|at| {
            let middle = i64::from(from[0]) * ONE + i64::from(at - to[0]) * ratio + ratio / 2;
            // Twice as fine: the half of an odd width is a whole number.
            let (first, last) = (2 * middle - wide, 2 * middle + wide);
            let pixels = first.div_euclid(2 * ONE)..=(last - 1).div_euclid(2 * ONE);
            pixels
                .filter(|p| (0..i64::from(of)).contains(p))
                .map(|p| {
                    let covered = last.min(2 * ONE * (p + 1)) - first.max(2 * ONE * p);
                    (p as i32, covered as f64 / (2 * wide) as f64)
                })
                .collect()
        })
        .collect()
}

/// Along one axis, for each pixel of `to` that is inside a world of `size`: the
/// source pixel it takes of `from`. AE cuts `to` off at the world's edges first,
/// and `from` with it, then each takes the last one it reaches into.
fn nearest(from: [i32; 2], to: [i32; 2], size: i32) -> Vec<i32> {
    let (long, over) = (from[1] - from[0], to[1] - to[0]);
    let (first, last) = (to[0].max(0), to[1].min(size));
    if first >= last {
        return Vec::new();
    }
    let start = from[0] + (first - to[0]) * long / over;
    let end = from[1] - (to[1] - last) * long / over;
    let (long, over) = (end - start, last - first);
    (1..=over)
        .map(|i| start + (i * long + over - 1) / over - 1)
        .collect()
}

/// PF_COPY / copy_hq: `src_r` of `src` into `dst_r` of `dst` (whole worlds when
/// null), scaled to fit. One of the same size goes pixel by pixel, and nothing is
/// written where the source has none. Another takes the nearest pixel, or when
/// `smooth` the average of what is under each, weighed by alpha: also what lies
/// outside `src_r`, and past the source's edges nothing, as in AE.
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
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    // SAFETY: as above.
    let (s, d) = unsafe {
        (
            src_r.as_ref().copied().unwrap_or(whole(src)),
            dst_r.as_ref().copied().unwrap_or(whole(dst)),
        )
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
    let (x0, y0) = (d.left.max(0), d.top.max(0));
    let same_format = world_format(src) == world_format(dst);
    if (sw, sh) == (dw, dh) && same_format {
        let px = pixel_bytes(world_format(src));
        let (by_x, by_y) = (s.left - d.left, s.top - d.top);
        let (x0, y0) = (x0.max(-by_x), y0.max(-by_y));
        let (x1, y1) = (
            d.right.min(dst.width).min(src.width - by_x),
            d.bottom.min(dst.height).min(src.height - by_y),
        );
        for y in y0..y1 {
            // SAFETY: both spans are inside their worlds; `copy` allows overlap.
            unsafe {
                std::ptr::copy(
                    src.data.cast::<u8>().add(
                        (y + by_y) as usize * src.rowbytes as usize + (x0 + by_x) as usize * px,
                    ),
                    dst.data
                        .cast::<u8>()
                        .add(y as usize * dst.rowbytes as usize + x0 as usize * px),
                    (x1 - x0).max(0) as usize * px,
                );
            }
        }
        return ae::PF_Err_NONE as ae::PF_Err;
    }
    let scale = full(dst) / full(src);
    let (sp, dp) = (
        Shared(std::ptr::from_ref(src)),
        Shared(std::ptr::from_ref(dst)),
    );
    if (sw, sh) == (dw, dh) || !smooth {
        let columns = nearest([s.left, s.right], [d.left, d.right], dst.width);
        let lines = nearest([s.top, s.bottom], [d.top, d.bottom], dst.height);
        let rows = |ya: i32, yb: i32| {
            // SAFETY: the worlds outlive the call; each band writes its rows.
            let (src, dst) = unsafe { (&*sp.get(), &*dp.get()) };
            for y in ya..yb {
                let v = lines[(y - y0) as usize];
                for (x, &u) in (x0..).zip(&columns) {
                    if (0..src.width).contains(&u) && (0..src.height).contains(&v) {
                        // SAFETY: (u, v) is inside `src`, (x, y) inside `dst`.
                        unsafe {
                            set_channels(dst, x, y, channels(src, u, v).map(|c| c * scale));
                        }
                    }
                }
            }
        };
        in_bands(y0, y0 + lines.len() as i32, &rows);
        return ae::PF_Err_NONE as ae::PF_Err;
    }
    let columns = shares([s.left, s.right], src.width, [d.left, d.right], dst.width);
    let lines = shares([s.top, s.bottom], src.height, [d.top, d.bottom], dst.height);
    let rows = |ya: i32, yb: i32| {
        // SAFETY: the worlds outlive the call; each band writes its rows.
        let (src, dst) = unsafe { (&*sp.get(), &*dp.get()) };
        for y in ya..yb {
            for (x, across) in (x0..).zip(&columns) {
                let mut sum = [0.0; 4];
                for &(v, down) in &lines[(y - y0) as usize] {
                    for &(u, part) in across {
                        // SAFETY: `shares` keeps (u, v) inside `src`.
                        let [a, r, g, b] = unsafe { channels(src, u, v) };
                        let a = a * part * down;
                        for (sum, c) in sum.iter_mut().zip([1.0, r, g, b]) {
                            *sum += c * a;
                        }
                    }
                }
                // SAFETY: (x, y) is inside `dst`; bands do not overlap.
                unsafe { set_channels(dst, x, y, over_alpha(sum).map(|c| c * scale)) };
            }
        }
    };
    in_bands(y0, y0 + lines.len() as i32, &rows);
    ae::PF_Err_NONE as ae::PF_Err
}

/// Alpha, and the colours that were summed times theirs; black where there is none.
fn over_alpha([a, r, g, b]: [f64; 4]) -> [f64; 4] {
    match a {
        0.0 => [0.0; 4],
        _ => [a, r / a, g / a, b / a],
    }
}

pub(crate) unsafe extern "C" fn copy(
    _: ae::PF_ProgPtr,
    src: *mut ae::PF_EffectWorld,
    dst: *mut ae::PF_EffectWorld,
    src_r: *mut ae::PF_Rect,
    dst_r: *mut ae::PF_Rect,
) -> ae::PF_Err {
    trace!(
        "copy src={} {} dst={} {}",
        trace::world(src),
        trace::rect(src_r),
        trace::world(dst),
        trace::rect(dst_r)
    );
    // SAFETY: the plug-in passes worlds the host gave it, and null or rects.
    unsafe { copy_world(src, dst, src_r, dst_r, false) }
}

pub(crate) unsafe extern "C" fn copy_hq(
    _: ae::PF_ProgPtr,
    src: *mut ae::PF_EffectWorld,
    dst: *mut ae::PF_EffectWorld,
    src_r: *mut ae::PF_Rect,
    dst_r: *mut ae::PF_Rect,
) -> ae::PF_Err {
    trace!(
        "copy_hq src={} {} dst={} {}",
        trace::world(src),
        trace::rect(src_r),
        trace::world(dst),
        trace::rect(dst_r)
    );
    // SAFETY: as in `copy`.
    unsafe { copy_world(src, dst, src_r, dst_r, true) }
}

/// Fills `rect` of `world` (all of it when null) with ARGB `color`. One whose
/// sides are the wrong way round is the same rect, as in AE.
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
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    // SAFETY: as above.
    let r = unsafe { rect.as_ref() }.copied().unwrap_or(whole(world));
    let (left, right) = (r.left.min(r.right), r.left.max(r.right));
    let (top, bottom) = (r.top.min(r.bottom), r.top.max(r.bottom));
    for y in top.max(0)..bottom.min(world.height) {
        for x in left.max(0)..right.min(world.width) {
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
    // SAFETY: the plug-in's colour, or null.
    let traced = unsafe { color.as_ref() }.map(|c| [c.alpha, c.red, c.green, c.blue]);
    trace!(
        "fill8 color={:?} rect={} world={}",
        traced,
        trace::rect(rect),
        trace::world(world)
    );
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
    // SAFETY: the plug-in's colour, or null.
    let traced = unsafe { color.as_ref() }.map(|c| [c.alpha, c.red, c.green, c.blue]);
    trace!(
        "fill16 color={:?} rect={} world={}",
        traced,
        trace::rect(rect),
        trace::world(world)
    );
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
    // SAFETY: the plug-in's colour, or null.
    let traced = unsafe { color.as_ref() }.map(|c| [c.alpha, c.red, c.green, c.blue]);
    trace!(
        "fill_float color={:?} rect={} world={}",
        traced,
        trace::rect(rect),
        trace::world(world)
    );
    // SAFETY: as in `fill8`.
    unsafe {
        let c = fill_color(color, |c| [c.alpha, c.red, c.green, c.blue]);
        fill_world(world, rect, c)
    }
}

/// The transfer modes' numbers.
mod xfer {
    use after_effects_sys as ae;

    pub const ADD: i32 = ae::PF_Xfer_ADD as i32;
    pub const ADDITIVE_PREMUL: i32 = ae::PF_Xfer_ADDITIVE_PREMUL as i32;
    pub const ALPHA_ADD: i32 = ae::PF_Xfer_ALPHA_ADD as i32;
    pub const BEHIND: i32 = ae::PF_Xfer_BEHIND as i32;
    pub const COLOR: i32 = ae::PF_Xfer_COLOR as i32;
    pub const COLOR_BURN: i32 = ae::PF_Xfer_COLOR_BURN as i32;
    pub const COLOR_BURN2: i32 = ae::PF_Xfer_COLOR_BURN2 as i32;
    pub const COLOR_DODGE: i32 = ae::PF_Xfer_COLOR_DODGE as i32;
    pub const COLOR_DODGE2: i32 = ae::PF_Xfer_COLOR_DODGE2 as i32;
    pub const COPY: i32 = ae::PF_Xfer_COPY as i32;
    pub const DARKEN: i32 = ae::PF_Xfer_DARKEN as i32;
    pub const DARKER_COLOR: i32 = ae::PF_Xfer_DARKER_COLOR as i32;
    pub const DIFFERENCE: i32 = ae::PF_Xfer_DIFFERENCE as i32;
    pub const DIFFERENCE2: i32 = ae::PF_Xfer_DIFFERENCE2 as i32;
    pub const DISSOLVE: i32 = ae::PF_Xfer_DISSOLVE as i32;
    pub const DIVIDE: i32 = ae::PF_Xfer_DIVIDE as i32;
    pub const EXCLUSION: i32 = ae::PF_Xfer_EXCLUSION as i32;
    pub const HARD_LIGHT: i32 = ae::PF_Xfer_HARD_LIGHT as i32;
    pub const HARD_MIX: i32 = ae::PF_Xfer_HARD_MIX as i32;
    pub const HUE: i32 = ae::PF_Xfer_HUE as i32;
    pub const IN_FRONT: i32 = ae::PF_Xfer_IN_FRONT as i32;
    pub const LIGHTEN: i32 = ae::PF_Xfer_LIGHTEN as i32;
    pub const LIGHTER_COLOR: i32 = ae::PF_Xfer_LIGHTER_COLOR as i32;
    pub const LINEAR_BURN: i32 = ae::PF_Xfer_LINEAR_BURN as i32;
    pub const LINEAR_DODGE: i32 = ae::PF_Xfer_LINEAR_DODGE as i32;
    pub const LINEAR_LIGHT: i32 = ae::PF_Xfer_LINEAR_LIGHT as i32;
    pub const LUMINOSITY: i32 = ae::PF_Xfer_LUMINOSITY as i32;
    pub const MULTIPLY: i32 = ae::PF_Xfer_MULTIPLY as i32;
    pub const MULTIPLY_ALPHA: i32 = ae::PF_Xfer_MULTIPLY_ALPHA as i32;
    pub const MULTIPLY_ALPHA_LUMA: i32 = ae::PF_Xfer_MULTIPLY_ALPHA_LUMA as i32;
    pub const MULTIPLY_NOT_ALPHA: i32 = ae::PF_Xfer_MULTIPLY_NOT_ALPHA as i32;
    pub const MULTIPLY_NOT_ALPHA_LUMA: i32 = ae::PF_Xfer_MULTIPLY_NOT_ALPHA_LUMA as i32;
    pub const OVERLAY: i32 = ae::PF_Xfer_OVERLAY as i32;
    pub const PIN_LIGHT: i32 = ae::PF_Xfer_PIN_LIGHT as i32;
    pub const SATURATION: i32 = ae::PF_Xfer_SATURATION as i32;
    pub const SCREEN: i32 = ae::PF_Xfer_SCREEN as i32;
    pub const SOFT_LIGHT: i32 = ae::PF_Xfer_SOFT_LIGHT as i32;
    pub const SUBTRACT: i32 = ae::PF_Xfer_SUBTRACT as i32;
    pub const VIVID_LIGHT: i32 = ae::PF_Xfer_VIVID_LIGHT as i32;
}

/// The colour where source `s` and destination `d` overlap in a transfer mode
/// that takes each channel on its own; `None` for the others ([`Compositing`]).
fn blend_fn(mode: ae::PF_TransferMode) -> Option<fn(f32, f32) -> f32> {
    fn burn(s: f32, d: f32) -> f32 {
        if d >= 1.0 {
            1.0
        } else if s <= 0.0 {
            0.0
        } else {
            1.0 - ((1.0 - d) / s).min(1.0)
        }
    }
    fn dodge(s: f32, d: f32) -> f32 {
        1.0 - burn(1.0 - s, 1.0 - d)
    }
    fn hard_light(s: f32, d: f32) -> f32 {
        if s <= 0.5 {
            2.0 * s * d
        } else {
            1.0 - 2.0 * (1.0 - s) * (1.0 - d)
        }
    }
    Some(match mode as i32 {
        xfer::IN_FRONT => |s, _| s,
        xfer::ADD | xfer::LINEAR_DODGE => |s, d| s + d,
        xfer::MULTIPLY => |s, d| s * d,
        xfer::SCREEN => |s, d| s + d - s * d,
        xfer::OVERLAY => |s, d| hard_light(d, s),
        xfer::HARD_LIGHT => hard_light,
        xfer::SOFT_LIGHT => |s, d| {
            if s <= 0.5 {
                d - (1.0 - 2.0 * s) * d * (1.0 - d)
            } else {
                let g = if d <= 0.25 {
                    ((16.0 * d - 12.0) * d + 4.0) * d
                } else {
                    d.sqrt()
                };
                d + (2.0 * s - 1.0) * (g - d)
            }
        },
        xfer::DARKEN => f32::min,
        xfer::LIGHTEN => f32::max,
        xfer::DIFFERENCE2 => |s, d| (s - d).abs(),
        xfer::EXCLUSION => |s, d| s + d - 2.0 * s * d,
        xfer::COLOR_DODGE2 => dodge,
        xfer::COLOR_BURN2 => burn,
        xfer::LINEAR_BURN => |s, d| (s + d - 1.0).max(0.0),
        xfer::LINEAR_LIGHT => |s, d| d + 2.0 * s - 1.0,
        xfer::VIVID_LIGHT => |s, d| {
            if s <= 0.5 {
                burn(2.0 * s, d)
            } else {
                dodge(2.0 * s - 1.0, d)
            }
        },
        xfer::PIN_LIGHT => |s, d| {
            if s <= 0.5 {
                d.min(2.0 * s)
            } else {
                d.max(2.0 * s - 1.0)
            }
        },
        xfer::HARD_MIX => |s, d| if s + d >= 1.0 { 1.0 } else { 0.0 },
        xfer::SUBTRACT => |s, d| d - s,
        xfer::DIVIDE => |s, d| if s <= 0.0 { 1.0 } else { d / s },
        _ => return None,
    })
}

fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

/// The least and the most of a colour's channels.
fn ends(c: [f32; 3]) -> [f32; 2] {
    [c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2])]
}

/// `c` with how far its channels are apart those of `like`.
fn with_saturation(c: [f32; 3], like: [f32; 3]) -> [f32; 3] {
    let ([low, high], [a, b]) = (ends(c), ends(like));
    match high - low {
        0.0 => [0.0; 3],
        apart => c.map(|v| (v - low) * (b - a) / apart),
    }
}

/// `c` as light as `like`, drawn towards grey as far as it takes to stay a colour.
fn with_light(c: [f32; 3], like: [f32; 3]) -> [f32; 3] {
    let light = luma(like);
    let more = light - luma(c);
    let c = c.map(|v| v + more);
    let [low, high] = ends(c);
    let c = match low < 0.0 && light > low {
        true => c.map(|v| light + (v - light) * light / (light - low)),
        false => c,
    };
    let c = match high > 1.0 && high > light {
        true => c.map(|v| light + (v - light) * (1.0 - light) / (high - light)),
        false => c,
    };
    c.map(|v| v.clamp(0.0, 1.0))
}

/// 0 to 1, a different one for each pixel.
fn noise(x: i32, y: i32, seed: i32) -> f32 {
    let mut h =
        seed as u32 ^ (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    ((h ^ (h >> 16)) >> 8) as f32 / 16_777_216.0
}

/// How a source pixel lands on a destination pixel (PF_CompositeMode): the
/// transfer mode, the opacity, and whether only RGB changes. Worlds hold straight
/// colour, and so AE takes them, whatever the call's PF_ModeFlags say.
#[derive(Clone, Copy)]
struct Compositing {
    xfer: i32,
    blend: fn(f32, f32) -> f32,
    opacity: f32,
    rgb_only: bool,
    seed: i32,
    /// What a full channel counts, 0 in float.
    levels: f32,
}

impl Compositing {
    /// `mode` onto `dst`; `None` for a number that is no transfer mode.
    fn new(mode: &ae::PF_CompositeMode, dst: &ae::PF_EffectWorld) -> Option<Self> {
        let known = xfer::COPY..=xfer::DIVIDE;
        let format = world_format(dst);
        known.contains(&(mode.xfer as i32)).then(|| Compositing {
            xfer: mode.xfer as i32,
            blend: blend_fn(mode.xfer).unwrap_or(|s, _| s),
            // The finer of the two is for finer worlds, and only between none and
            // all of it.
            opacity: match (mode.opacity, mode.opacitySu) {
                (1..=254, fine @ 1..) if format != ARGB32 => f32::from(fine) / 32768.0,
                (opacity, _) => f32::from(opacity) / 255.0,
            },
            rgb_only: mode.rgb_only != 0,
            seed: mode.rand_seed as i32,
            levels: match format {
                ARGB128 => 0.0,
                ARGB64 => 32768.0,
                _ => 255.0,
            },
        })
    }

    /// The mask's opacity at destination pixel (`x`, `y`): its alpha, or as light
    /// as it is seen, maybe inverted; 0 outside it.
    fn mask_at(mask: &ae::PF_MaskWorld, x: i32, y: i32) -> f32 {
        let (mx, my) = (x - mask.offset.h, y - mask.offset.v);
        let mut v = if (0..mask.mask.width).contains(&mx) && (0..mask.mask.height).contains(&my) {
            // SAFETY: (mx, my) is inside the mask.
            let p = unsafe { load_pixel(&mask.mask, mx, my) };
            if mask.what_is_mask as i32 & ae::PF_MaskFlag_LUMINANCE as i32 != 0 {
                p[0] * luma([p[1], p[2], p[3]])
            } else {
                p[0]
            }
        } else {
            0.0
        };
        if mask.what_is_mask as i32 & ae::PF_MaskFlag_INVERTED as i32 != 0 {
            v = 1.0 - v;
        }
        v
    }

    /// Source pixel `s` (ARGB) at extra opacity `o` over destination `d`, at
    /// (`x`, `y`) of it: all straight colour. The formulas are what AE 26.2.1
    /// answers (transfer_test.rs).
    fn apply(&self, s: [f32; 4], o: f32, d: [f32; 4], x: i32, y: i32) -> [f32; 4] {
        let o = o * self.opacity;
        let (a, b) = (s[0] * o, d[0]);
        let ([_, r, g, bl], [_, dr, dg, db]) = (s, d);
        let (sc, dc) = ([r, g, bl], [dr, dg, db]);
        // Where both are.
        let either = a + b - a * b;
        let each = |f: &dyn Fn(f32, f32) -> f32| [f(r, dr), f(g, dg), f(bl, db)];
        // A colour that was summed times alpha. What is not seen stays what it was.
        let mixed = |alpha: f32, c: [f32; 3]| match alpha > 0.0 {
            true => (alpha, c.map(|v| v / alpha)),
            false => (0.0, dc),
        };
        // `f`: the colour where they overlap, from the source's and the other.
        let over = |f: &dyn Fn(f32, f32) -> f32| {
            let c = each(&|s, d| {
                let mut v = f(s, d);
                // (Add goes on past white until the pixel is done.)
                if self.levels > 0.0 && self.xfer != xfer::ADD {
                    v = v.clamp(0.0, 1.0);
                }
                s * a * (1.0 - b) + d * b * (1.0 - a) + a * b * v
            });
            mixed(either, c)
        };
        // Those of a colour as a whole go from what is behind the source to it.
        let component = |f: &dyn Fn([f32; 3], [f32; 3]) -> [f32; 3]| {
            if either <= 0.0 {
                return (0.0, dc);
            }
            let base = each(&|s, d| (d * b + s * a * (1.0 - b)) / either);
            let to = f(sc, base);
            let c = std::array::from_fn(|k| base[k] + (to[k] - base[k]) * a);
            (either, c)
        };
        // How light AE finds a colour: a whole number where channels are.
        let tone = |c: [f32; 3]| match self.levels {
            0.0 => luma(c),
            levels => (luma(c) * levels).round(),
        };
        let (alpha, c) = match self.xfer {
            xfer::COPY => (a, sc),
            xfer::BEHIND => {
                let c = each(&|s, d| d * b + s * a * (1.0 - b));
                mixed(either, c)
            }
            xfer::DISSOLVE => match noise(x, y, self.seed) < a {
                true => (1.0, sc),
                false => (b, dc),
            },
            // The destination, as much of it as the source leaves: its alpha
            // changes with only RGB too.
            xfer::MULTIPLY_ALPHA => return [b * a, dr, dg, db],
            xfer::MULTIPLY_ALPHA_LUMA => return [b * a * luma(sc), dr, dg, db],
            xfer::MULTIPLY_NOT_ALPHA => return [b * (1.0 - a), dr, dg, db],
            xfer::MULTIPLY_NOT_ALPHA_LUMA => {
                return [b * (1.0 - a * luma(sc)), dr, dg, db];
            }
            // Its source is light, as much as there is whatever the alpha.
            xfer::ADDITIVE_PREMUL => mixed(either, each(&|s, d| d * b * (1.0 - a) + s * o)),
            xfer::ALPHA_ADD => {
                let left = b.min(1.0 - a);
                mixed((a + b).min(1.0), each(&|s, d| s * a + d * left))
            }
            // The older three work on colours times alpha.
            xfer::DIFFERENCE => mixed(either, each(&|s, d| (s * a - d * b).abs())),
            xfer::COLOR_DODGE => {
                let c = each(&|s, d| match 1.0 - s * a {
                    left if left > 0.0 => d * b / left,
                    _ if d * b > 0.0 => 1.0,
                    _ => 0.0,
                });
                mixed(either, c.map(|v| v.min(either)))
            }
            xfer::COLOR_BURN => mixed(
                either,
                each(&|s, d| match s * a + 1.0 - a {
                    lit if lit > 0.0 => either - (b - d * b) / lit,
                    _ => 0.0,
                }),
            ),
            xfer::HUE => component(&|s, d| with_light(with_saturation(s, d), d)),
            xfer::SATURATION => component(&|s, d| with_light(with_saturation(d, s), d)),
            xfer::COLOR => component(&|s, d| with_light(s, d)),
            xfer::LUMINOSITY => component(&|s, d| with_light(d, s)),
            xfer::LIGHTER_COLOR if tone(sc) > tone(dc) => over(&|s, _| s),
            xfer::DARKER_COLOR if tone(sc) < tone(dc) => over(&|s, _| s),
            xfer::LIGHTER_COLOR | xfer::DARKER_COLOR => over(&|_, d| d),
            _ => over(&self.blend),
        };
        [if self.rgb_only { b } else { alpha }, c[0], c[1], c[2]]
    }
}

/// PF_TRANSFER_RECT / composite_rect: `src_rect` of `src` (all of it when
/// null) composited onto `dst` with its corner at (`dx`, `dy`) as `mode`
/// says, times the mask's opacity: every line, or those of one field.
///
/// # Safety
/// The worlds are valid; the rect and mask null or valid.
#[allow(clippy::too_many_arguments)]
unsafe fn transfer(
    call: &mut Call,
    src_rect: *const ae::PF_Rect,
    src: *const ae::PF_EffectWorld,
    mode: &ae::PF_CompositeMode,
    mask: *const ae::PF_MaskWorld,
    dx: i32,
    dy: i32,
    field: ae::PF_Field,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: the caller guarantees the pointers.
    let (Some(src), Some(dst)) = (unsafe { src.as_ref() }, unsafe { dst.as_ref() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    // SAFETY: as above.
    let (r, mask) = unsafe {
        (
            src_rect.as_ref().copied().unwrap_or(whole(src)),
            mask.as_ref(),
        )
    };
    let Some(how) = Compositing::new(mode, dst) else {
        return unsupported(call, &format!("transfer mode {}", mode.xfer));
    };
    // Where the source's pixels land in the destination, clipped to both.
    let (sx0, sx1) = (r.left.max(0), r.right.min(src.width));
    let (sy0, sy1) = (r.top.max(0), r.bottom.min(src.height));
    let (x0, x1) = (
        (dx + sx0 - r.left).max(0),
        (dx + sx1 - r.left).min(dst.width),
    );
    let (y0, y1) = (
        (dy + sy0 - r.top).max(0),
        (dy + sy1 - r.top).min(dst.height),
    );
    if x0 >= x1 || y0 >= y1 {
        return ae::PF_Err_NONE as ae::PF_Err;
    }
    let (sp, dp, mp) = (
        Shared(std::ptr::from_ref(src)),
        Shared(std::ptr::from_ref(dst)),
        Shared(mask.map_or(std::ptr::null(), std::ptr::from_ref)),
    );
    let rows = |ya: i32, yb: i32| {
        // SAFETY: the worlds outlive the call; each band writes its rows.
        let (src, dst, mask) = unsafe { (&*sp.get(), &*dp.get(), mp.get().as_ref()) };
        for y in (ya..yb).filter(|y| match field as i32 {
            f if f == ae::PF_Field_UPPER as i32 => y % 2 == 0,
            f if f == ae::PF_Field_LOWER as i32 => y % 2 == 1,
            _ => true,
        }) {
            for x in x0..x1 {
                let (sx, sy) = (x - dx + r.left, y - dy + r.top);
                // SAFETY: (sx, sy) is inside `src` and (x, y) inside `dst`.
                let (s, d) = unsafe { (load_pixel(src, sx, sy), load_pixel(dst, x, y)) };
                let o = mask.map_or(1.0, |m| Compositing::mask_at(m, x, y));
                // SAFETY: (x, y) is inside `dst`; bands do not overlap.
                unsafe { store_pixel(dst, x, y, how.apply(s, o, d, x, y)) };
            }
        }
    };
    in_bands(y0, y1, &rows);
    ae::PF_Err_NONE as ae::PF_Err
}

/// A point through AE's 3×3 matrix (row vectors: `[x y 1] · m`).
fn through(m: &ae::PF_FloatMatrix, x: f64, y: f64) -> [f64; 2] {
    let m = &m.mat;
    let w = x * m[0][2] + y * m[1][2] + m[2][2];
    [
        (x * m[0][0] + y * m[1][0] + m[2][0]) / w,
        (x * m[0][1] + y * m[1][1] + m[2][1]) / w,
    ]
}

/// The inverse of a 3×3 matrix; `None` when it has none.
fn inverse(m: &ae::PF_FloatMatrix) -> Option<ae::PF_FloatMatrix> {
    let a = &m.mat;
    let c =
        |r0: usize, c0: usize, r1: usize, c1: usize| a[r0][c0] * a[r1][c1] - a[r0][c1] * a[r1][c0];
    let det = a[0][0] * c(1, 1, 2, 2) - a[0][1] * c(1, 0, 2, 2) + a[0][2] * c(1, 0, 2, 1);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = [
        [c(1, 1, 2, 2), -c(0, 1, 2, 2), c(0, 1, 1, 2)],
        [-c(1, 0, 2, 2), c(0, 0, 2, 2), -c(0, 0, 1, 2)],
        [c(1, 0, 2, 1), -c(0, 0, 2, 1), c(0, 0, 1, 1)],
    ];
    Some(ae::PF_FloatMatrix {
        mat: inv.map(|row| row.map(|v| v / det)),
    })
}

/// PF_TRANSFORM_WORLD: `src` through `matrices` (several: motion blur,
/// averaged) composited onto `dest_rect` of `dst` as `mode` says. The
/// matrices map the source to the destination, or the destination to the
/// source when `src2dst` is false; smooth sampling unless the quality is
/// low.
///
/// # Safety
/// The worlds are valid; the matrices `count` long; the rect and mask null
/// or valid.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn transform_world(
    effect_ref: ae::PF_ProgPtr,
    quality: ae::PF_Quality,
    m_flags: ae::PF_ModeFlags,
    _field: ae::PF_Field,
    src: *const ae::PF_EffectWorld,
    comp_mode: *const ae::PF_CompositeMode,
    mask: *const ae::PF_MaskWorld,
    matrices: *const ae::PF_FloatMatrix,
    count: ae::A_long,
    src2dst: ae::PF_Boolean,
    dest_rect: *const ae::PF_Rect,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    trace!(
        "transform_world quality={quality} flags={m_flags:#x} matrices={count} src2dst={src2dst} rect={} src={} dst={}",
        trace::rect(dest_rect),
        trace::world(src),
        trace::world(dst)
    );
    // SAFETY: `effect_ref` is this command's `Call`; the rest the plug-in's.
    let (call, src, dst, mode, mask) = unsafe {
        (
            call(effect_ref),
            src.as_ref(),
            dst.as_ref(),
            comp_mode.as_ref(),
            mask.as_ref(),
        )
    };
    let (Some(src), Some(dst), Some(mode)) = (src, dst, mode) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    if matrices.is_null() || count < 1 {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    }
    // SAFETY: the plug-in passes `count` matrices.
    let given = unsafe { std::slice::from_raw_parts(matrices, count as usize) };
    let to_src: Option<Vec<ae::PF_FloatMatrix>> = if src2dst != 0 {
        given.iter().map(inverse).collect()
    } else {
        Some(given.to_vec())
    };
    let Some(to_src) = to_src else {
        // A matrix that flattens the source: nothing lands.
        return ae::PF_Err_NONE as ae::PF_Err;
    };
    // The source is sampled into premultiplied colour.
    let Some(how) = Compositing::new(mode, dst) else {
        return unsupported(call, &format!("transfer mode {}", mode.xfer));
    };
    let smooth = quality as i32 != ae::PF_Quality_LO as i32;
    // SAFETY: as above.
    let r = unsafe { dest_rect.as_ref() }.copied().unwrap_or(whole(dst));
    let (x0, x1) = (r.left.max(0), r.right.min(dst.width));
    let (y0, y1) = (r.top.max(0), r.bottom.min(dst.height));
    if x0 >= x1 || y0 >= y1 {
        return ae::PF_Err_NONE as ae::PF_Err;
    }
    let (sp, dp, mp) = (
        Shared(std::ptr::from_ref(src)),
        Shared(std::ptr::from_ref(dst)),
        Shared(mask.map_or(std::ptr::null(), std::ptr::from_ref)),
    );
    let n = to_src.len() as f32;
    let rows = |ya: i32, yb: i32| {
        // SAFETY: the worlds outlive the call; each band writes its rows.
        let (src, dst, mask) = unsafe { (&*sp.get(), &*dp.get(), mp.get().as_ref()) };
        for y in ya..yb {
            for x in x0..x1 {
                // Pixel centres: the destination's through each matrix.
                let mut s = [0.0f32; 4];
                for m in &to_src {
                    let [u, v] = through(m, f64::from(x) + 0.5, f64::from(y) + 0.5);
                    let p = sample_world(src, u - 0.5, v - 0.5, smooth);
                    for k in 0..4 {
                        s[k] += p[k] / n;
                    }
                }
                // SAFETY: (x, y) is inside `dst`.
                let d = unsafe { load_pixel(dst, x, y) };
                let o = mask.map_or(1.0, |m| Compositing::mask_at(m, x, y));
                // SAFETY: (x, y) is inside `dst`; bands do not overlap.
                unsafe { store_pixel(dst, x, y, how.apply(straight(s), o, d, x, y)) };
            }
        }
    };
    in_bands(y0, y1, &rows);
    ae::PF_Err_NONE as ae::PF_Err
}

/// PF_BLEND: `src1` and `src2` mixed, `ratio` (0–1 fixed) of the second, each
/// colour as much as it is seen. Two of different sizes are an error, as in AE.
///
/// # Safety
/// The worlds are valid.
unsafe extern "C" fn blend(
    _: ae::PF_ProgPtr,
    src1: *const ae::PF_EffectWorld,
    src2: *const ae::PF_EffectWorld,
    ratio: ae::PF_Fixed,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    trace!(
        "blend ratio={ratio} src1={} src2={} dst={}",
        trace::world(src1),
        trace::world(src2),
        trace::world(dst)
    );
    // SAFETY: the plug-in passes worlds the host gave it.
    let (Some(a), Some(b), Some(dst)) =
        (unsafe { src1.as_ref() }, unsafe { src2.as_ref() }, unsafe {
            dst.as_ref()
        })
    else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    if (a.width, a.height) != (b.width, b.height) {
        return crate::gaps::refused(ae::A_Err_PARAMETER as ae::PF_Err);
    }
    let t = (f64::from(ratio) / 65536.0).clamp(0.0, 1.0);
    let (w, h) = (dst.width.min(a.width), dst.height.min(a.height));
    let (from_a, from_b) = (full(dst) / full(a), full(dst) / full(b));
    let (ap, bp, dp) = (
        Shared(std::ptr::from_ref(a)),
        Shared(std::ptr::from_ref(b)),
        Shared(std::ptr::from_ref(dst)),
    );
    let rows = |ya: i32, yb: i32| {
        // SAFETY: the worlds outlive the call; each band writes its rows.
        let (a, b, dst) = unsafe { (&*ap.get(), &*bp.get(), &*dp.get()) };
        for y in ya..yb {
            for x in 0..w {
                // SAFETY: (x, y) is inside all three worlds.
                unsafe {
                    let p = channels(a, x, y).map(|c| c * from_a);
                    let q = channels(b, x, y).map(|c| c * from_b);
                    let (pa, qa) = (p[0] * (1.0 - t), q[0] * t);
                    let sum: [f64; 4] = std::array::from_fn(|k| match k {
                        0 => pa + qa,
                        _ => p[k] * pa + q[k] * qa,
                    });
                    // (What is not seen has a colour too: the second's, or the
                    // first's when that is all there is.)
                    let mixed = match sum[0] {
                        _ if t == 0.0 => p,
                        0.0 => q,
                        _ => over_alpha(sum),
                    };
                    set_channels(dst, x, y, mixed);
                }
            }
        }
    };
    in_bands(0, h, &rows);
    ae::PF_Err_NONE as ae::PF_Err
}

/// A kernel's weights as numbers: `size` (1D) or `size²` (2D) of the type
/// the flags say.
///
/// # Safety
/// `kernel` holds that many values of that type.
unsafe fn kernel_weights(kernel: *const c_void, flags: u32, count: usize) -> Vec<f32> {
    // SAFETY: as the caller accepts.
    unsafe {
        match flags & ae::PF_KernelFlag_USE_UNDEFINED {
            ae::PF_KernelFlag_USE_CHAR => std::slice::from_raw_parts(kernel.cast::<u8>(), count)
                .iter()
                .map(|v| f32::from(*v))
                .collect(),
            _ => std::slice::from_raw_parts(kernel.cast::<i32>(), count)
                .iter()
                .map(|v| *v as f32)
                .collect(),
        }
    }
}

/// PF_CONVOLVE: `area` of `src` (all of it when null) through a `size`-wide
/// kernel per channel into `dst`: 2D, or 1D across or down. Normalized
/// kernels are weights in their type's units (65536, or 255 for bytes);
/// others are divided by their sum. Outside the source is transparent, or
/// its edge pixels repeated. Colours are straight, weighed by alpha only
/// with PF_KernelFlag_ALPHA_WEIGHT_CONVOLVE.
///
/// # Safety
/// The worlds are valid; the kernels hold `size` (1D) or `size²` values.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn convolve(
    _: ae::PF_ProgPtr,
    src: *mut ae::PF_EffectWorld,
    area: *const ae::PF_Rect,
    flags: ae::PF_KernelFlags,
    size: ae::A_long,
    a_kernel: *mut c_void,
    r_kernel: *mut c_void,
    g_kernel: *mut c_void,
    b_kernel: *mut c_void,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    trace!(
        "convolve flags={flags:#x} size={size} area={} src={} dst={}",
        trace::rect(area),
        trace::world(src),
        trace::world(dst)
    );
    // SAFETY: the plug-in passes worlds the host gave it.
    let (Some(src), Some(dst)) = (unsafe { src.as_ref() }, unsafe { dst.as_ref() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    if size < 1
        || [a_kernel, r_kernel, g_kernel, b_kernel]
            .iter()
            .any(|k| k.is_null())
    {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    }
    let flags = flags as u32;
    let one_d = flags & ae::PF_KernelFlag_1D != 0;
    let vertical = flags & ae::PF_KernelFlag_VERTICAL != 0;
    let count = if one_d { size } else { size * size } as usize;
    // SAFETY: the plug-in's kernels hold `count` values.
    let kernels: [Vec<f32>; 4] = unsafe {
        [a_kernel, r_kernel, g_kernel, b_kernel].map(|k| kernel_weights(k, flags, count))
    };
    let unit = if flags & ae::PF_KernelFlag_USE_UNDEFINED == ae::PF_KernelFlag_USE_CHAR {
        255.0
    } else {
        65536.0
    };
    let scale: [f32; 4] = std::array::from_fn(|c| {
        if flags & ae::PF_KernelFlag_NORMALIZED != 0 {
            1.0 / unit
        } else {
            let sum: f32 = kernels[c].iter().sum();
            if sum == 0.0 { 1.0 } else { 1.0 / sum }
        }
    });
    let replicate = flags & ae::PF_KernelFlag_REPLICATE_BORDERS != 0;
    let weighed = flags & ae::PF_KernelFlag_ALPHA_WEIGHT_CONVOLVE != 0;
    let clamp = flags & ae::PF_KernelFlag_NO_CLAMP == 0 && world_format(dst) != ARGB128;
    // SAFETY: as above.
    let r = unsafe { area.as_ref() }.copied().unwrap_or(whole(src));
    let (x0, x1) = (r.left.max(0), r.right.min(dst.width));
    let (y0, y1) = (r.top.max(0), r.bottom.min(dst.height));
    let half = size / 2;
    let (sp, dp) = (
        Shared(std::ptr::from_ref(src)),
        Shared(std::ptr::from_ref(dst)),
    );
    let kernels = &kernels;
    let rows = |ya: i32, yb: i32| {
        // SAFETY: the worlds outlive the call; each band writes its rows.
        let (src, dst) = unsafe { (&*sp.get(), &*dp.get()) };
        let at = |x: i32, y: i32| {
            let p = if replicate {
                // SAFETY: clamped into the source.
                unsafe { load_pixel(src, x.clamp(0, src.width - 1), y.clamp(0, src.height - 1)) }
            } else if (0..src.width).contains(&x) && (0..src.height).contains(&y) {
                // SAFETY: inside the source.
                unsafe { load_pixel(src, x, y) }
            } else {
                [0.0; 4]
            };
            if weighed { premultiplied(p) } else { p }
        };
        for y in ya..yb {
            for x in x0..x1 {
                let mut sum = [0.0f32; 4];
                let mut taps = |i: usize, p: [f32; 4]| {
                    for c in 0..4 {
                        sum[c] += kernels[c][i] * p[c];
                    }
                };
                if one_d {
                    for i in 0..size {
                        let (dx, dy) = if vertical {
                            (0, i - half)
                        } else {
                            (i - half, 0)
                        };
                        taps(i as usize, at(x + dx, y + dy));
                    }
                } else {
                    for j in 0..size {
                        for i in 0..size {
                            taps((j * size + i) as usize, at(x + i - half, y + j - half));
                        }
                    }
                }
                let mut out: [f32; 4] = std::array::from_fn(|c| sum[c] * scale[c]);
                if weighed {
                    out = straight(out);
                }
                if clamp {
                    out = out.map(|v| v.clamp(0.0, 1.0));
                }
                // SAFETY: (x, y) is inside `dst`; bands do not overlap.
                unsafe { store_pixel(dst, x, y, out) };
            }
        }
    };
    in_bands(y0, y1, &rows);
    ae::PF_Err_NONE as ae::PF_Err
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe extern "C" fn transfer_rect(
    effect_ref: ae::PF_ProgPtr,
    _quality: ae::PF_Quality,
    m_flags: ae::PF_ModeFlags,
    field: ae::PF_Field,
    src_rect: *const ae::PF_Rect,
    src: *const ae::PF_EffectWorld,
    comp_mode: *const ae::PF_CompositeMode,
    mask: *const ae::PF_MaskWorld,
    dest_x: ae::A_long,
    dest_y: ae::A_long,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: the plug-in's mode, or null.
    let mode = unsafe { comp_mode.as_ref() }.map(|m| (m.xfer, m.opacity, m.opacitySu, m.rgb_only));
    trace!(
        "transfer_rect flags={m_flags:#x} mode(xfer,opacity,su,rgb_only)={mode:?} mask={} src_rect={} src={} at={dest_x},{dest_y} dst={}",
        !mask.is_null(),
        trace::rect(src_rect),
        trace::world(src),
        trace::world(dst)
    );
    // SAFETY: `effect_ref` is this command's `Call`; the plug-in passes its
    // mode, worlds and rects.
    unsafe {
        let Some(mode) = comp_mode.as_ref() else {
            return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
        };
        transfer(
            call(effect_ref),
            src_rect,
            src,
            mode,
            mask,
            dest_x,
            dest_y,
            field,
            dst,
        )
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn composite_rect(
    effect_ref: ae::PF_ProgPtr,
    src_rect: *mut ae::PF_Rect,
    src_opacity: ae::A_long,
    src: *mut ae::PF_EffectWorld,
    dest_x: ae::A_long,
    dest_y: ae::A_long,
    field: ae::PF_Field,
    xfer: ae::PF_XferMode,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    trace!(
        "composite_rect xfer={xfer} opacity={src_opacity} src_rect={} src={} at={dest_x},{dest_y} dst={}",
        trace::rect(src_rect),
        trace::world(src),
        trace::world(dst)
    );
    let opacity = src_opacity.clamp(0, 255);
    let mode = ae::PF_CompositeMode {
        xfer: xfer as _,
        rand_seed: 0,
        opacity: opacity as u8,
        rgb_only: 0,
        opacitySu: ((opacity * 32768 + 127) / 255) as u16,
    };
    // SAFETY: as in `transfer_rect`.
    unsafe {
        transfer(
            call(effect_ref),
            src_rect,
            src,
            &mode,
            std::ptr::null(),
            dest_x,
            dest_y,
            field,
            dst,
        )
    }
}

/// PF_GetLayerChannelCount: BAE's layers have no auxiliary channels (depth,
/// normals, object ids).
unsafe extern "C" fn layer_channel_count(
    _: ae::PF_ProgPtr,
    _: ae::PF_ParamIndex,
    count: *mut ae::A_long,
) -> ae::PF_Err {
    // SAFETY: `count` is the plug-in's out value.
    match unsafe { count.as_mut() } {
        Some(out) => {
            *out = 0;
            ae::PF_Err_NONE as ae::PF_Err
        }
        None => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// PF_GetLayerChannelIndexedRefAndDesc / TypedRefAndDesc: no channel found.
unsafe extern "C" fn layer_channel_none<T>(
    _: ae::PF_ProgPtr,
    _: ae::PF_ParamIndex,
    _: T,
    found: *mut ae::PF_Boolean,
    _: *mut ae::PF_ChannelRef,
    _: *mut ae::PF_ChannelDesc,
) -> ae::PF_Err {
    // SAFETY: `found` is the plug-in's out value.
    match unsafe { found.as_mut() } {
        Some(out) => {
            *out = 0;
            ae::PF_Err_NONE as ae::PF_Err
        }
        None => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

static CHANNEL_SUITE: std::sync::LazyLock<ae::PF_ChannelSuite1> =
    std::sync::LazyLock::new(|| ae::PF_ChannelSuite1 {
        PF_GetLayerChannelCount: Some(layer_channel_count),
        PF_GetLayerChannelIndexedRefAndDesc: Some(layer_channel_none::<ae::PF_ChannelIndex>),
        PF_GetLayerChannelTypedRefAndDesc: Some(layer_channel_none::<ae::PF_ChannelType>),
        PF_CheckoutLayerChannel: missing!(ChannelSuite.PF_CheckoutLayerChannel),
        PF_CheckinLayerChannel: missing!(ChannelSuite.PF_CheckinLayerChannel),
    });

static WORLD_TRANSFORM_SUITE: std::sync::LazyLock<ae::PF_WorldTransformSuite1> =
    std::sync::LazyLock::new(|| ae::PF_WorldTransformSuite1 {
        composite_rect: Some(composite_rect),
        blend: Some(blend),
        convolve: Some(convolve),
        copy: Some(copy),
        copy_hq: Some(copy_hq),
        transfer_rect: Some(transfer_rect),
        transform_world: Some(transform_world),
    });

static FILL_MATTE_SUITE: std::sync::LazyLock<ae::PF_FillMatteSuite2> =
    std::sync::LazyLock::new(|| ae::PF_FillMatteSuite2 {
        fill: Some(fill8),
        fill16: Some(fill16),
        fill_float: Some(fill_float),
        premultiply: Some(premultiply),
        premultiply_color: Some(premultiply_color8),
        premultiply_color16: Some(premultiply_color16),
        premultiply_color_float: Some(premultiply_color_float),
    });

/// What of the source goes to the destination's (0, 0): `origin` is where the
/// source's corner is in the destination (AE 26.2.1); null: at (0, 0).
///
/// # Safety
/// `origin` is null or a point.
unsafe fn offset(origin: *const ae::PF_Point) -> [i32; 2] {
    // SAFETY: the caller guarantees the pointer.
    unsafe { origin.as_ref() }.map_or([0, 0], |o| [-o.h, -o.v])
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
                return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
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
    trace!(
        "iterate_lut src={} area={} dst={}",
        trace::world(src),
        trace::rect(area),
        trace::world(dst)
    );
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

pub(crate) type GenericFn =
    unsafe extern "C" fn(*mut c_void, ae::A_long, ae::A_long, ae::A_long) -> ae::PF_Err;

/// How many threads the work of a plug-in is shared out over.
pub(crate) fn iteration_threads() -> i32 {
    std::thread::available_parallelism().map_or(1, |n| n.get()) as i32
}

/// PF_Iterate_Generic: `f` for each of `iterations` (once, on this thread,
/// for one per processor).
pub(crate) unsafe extern "C" fn iterate_generic(
    iterations: ae::A_long,
    refcon: *mut c_void,
    f: Option<GenericFn>,
) -> ae::PF_Err {
    trace!("iterate_generic iterations={iterations}");
    let Some(f) = f else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    let threads = iteration_threads();
    // Once per processor: each thread calls it once, with its index.
    let n = if iterations == ae::PF_Iterations_ONCE_PER_PROCESSOR {
        threads
    } else {
        iterations
    };
    let refcon = Shared(refcon);
    let error = AtomicI32::new(0);
    let each = |thread: i32, first: i32, last: i32| {
        let refcon = refcon.get();
        for i in first..last {
            if error.load(Ordering::Relaxed) != 0 {
                return;
            }
            // SAFETY: the plug-in's own function and refcon; AE calls it
            // from several threads too.
            let err = unsafe { f(refcon, thread, i, n) };
            if err != 0 {
                let _ = error.compare_exchange(0, err, Ordering::Relaxed, Ordering::Relaxed);
                return;
            }
        }
    };
    let used = threads.min(n.max(1));
    let share = (n + used - 1) / used.max(1);
    std::thread::scope(|scope| {
        for t in 0..used {
            let (first, last) = (t * share, ((t + 1) * share).min(n));
            if first < last {
                let each = &each;
                scope.spawn(move || each(t, first, last));
            }
        }
    });
    error.load(Ordering::Relaxed)
}

/// `world` at (`x`, `y`), pixel centres on whole numbers: the nearest
/// pixel, or the four around it blended by their alpha; outside is
/// transparent. Premultiplied colour, from a world of straight colour.
fn sample_world(world: &ae::PF_EffectWorld, x: f64, y: f64, smooth: bool) -> [f32; 4] {
    let at = |px: i32, py: i32| {
        if px < 0 || py < 0 || px >= world.width || py >= world.height {
            [0.0; 4]
        } else {
            // SAFETY: (px, py) is inside the world.
            premultiplied(unsafe { load_pixel(world, px, py) })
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

#[derive(Clone, Copy)]
enum Sampling {
    Nearest,
    Bilinear,
    Area,
    /// The same of premultiplied colour.
    BilinearPremul,
    AreaPremul,
}

type Sampler<P> = unsafe extern "C" fn(
    ae::PF_ProgPtr,
    ae::PF_Fixed,
    ae::PF_Fixed,
    *const ae::PF_SampPB,
    *mut P,
) -> ae::PF_Err;
type Sample8 = Sampler<ae::PF_Pixel>;
type Sample16 = Sampler<ae::PF_Pixel16>;

/// A sample of `params.src` at fixed-point (`x`, `y`) into `out`.
///
/// # Safety
/// `params` points to sampling parameters with a valid source world, `out`
/// to a pixel.
#[inline(always)]
unsafe fn sample_into<P: Pixel>(
    x: ae::PF_Fixed,
    y: ae::PF_Fixed,
    params: *const ae::PF_SampPB,
    out: *mut P,
    how: Sampling,
) -> ae::PF_Err {
    // SAFETY: the caller guarantees the pointers.
    let (Some(p), Some(out)) = (unsafe { params.as_ref() }, unsafe { out.as_mut() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    // SAFETY: as above.
    let Some(source) = (unsafe { p.src.as_ref() }).and_then(Source::<P>::of) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    *out = match how {
        Sampling::Nearest => source.nearest(x, y),
        Sampling::Bilinear => source.between(x, y),
        Sampling::Area => source.within(x, y, [p.x_radius, p.y_radius]),
        Sampling::BilinearPremul => source.between_premul(x, y),
        Sampling::AreaPremul => source.within_premul(x, y, [p.x_radius, p.y_radius], p.area),
    };
    ae::PF_Err_NONE as ae::PF_Err
}

macro_rules! sampler {
    ($name:ident, $pixel:ty, $how:expr) => {
        unsafe extern "C" fn $name(
            _: ae::PF_ProgPtr,
            x: ae::PF_Fixed,
            y: ae::PF_Fixed,
            params: *const ae::PF_SampPB,
            out: *mut $pixel,
        ) -> ae::PF_Err {
            // SAFETY: the plug-in passes its sampling parameters and pixel.
            unsafe { sample_into(x, y, params, out, $how) }
        }
    };
}

sampler!(nn_sample8, ae::PF_Pixel, Sampling::Nearest);
sampler!(subpixel_sample8, ae::PF_Pixel, Sampling::Bilinear);
sampler!(area_sample8, ae::PF_Pixel, Sampling::Area);
sampler!(nn_sample16, ae::PF_Pixel16, Sampling::Nearest);
sampler!(subpixel_sample16, ae::PF_Pixel16, Sampling::Bilinear);
sampler!(area_sample16, ae::PF_Pixel16, Sampling::Area);
sampler!(nn_sample_float, ae::PF_PixelFloat, Sampling::Nearest);
sampler!(subpixel_sample_float, ae::PF_PixelFloat, Sampling::Bilinear);
sampler!(area_sample_float, ae::PF_PixelFloat, Sampling::Area);

sampler!(
    subpixel_sample_premul8,
    ae::PF_Pixel,
    Sampling::BilinearPremul
);
sampler!(area_sample_premul8, ae::PF_Pixel, Sampling::AreaPremul);
sampler!(
    subpixel_sample_premul16,
    ae::PF_Pixel16,
    Sampling::BilinearPremul
);
sampler!(area_sample_premul16, ae::PF_Pixel16, Sampling::AreaPremul);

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
    trace!(
        "premultiply forward={forward} world={}",
        trace::world(world)
    );
    // SAFETY: the plug-in passes a world the host gave it, both ways.
    unsafe { premultiply_with(world, [0.0; 3], forward != 0, world) }
}

/// `src` premultiplied with matte colour `matte` into `dst` (`forward`:
/// c·a + matte·(1 − a)), or back to straight colour.
///
/// # Safety
/// `src` and `dst` are null or worlds of the same depth (they may be one).
unsafe fn premultiply_with(
    src: *mut ae::PF_EffectWorld,
    matte: [f32; 3],
    forward: bool,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: as the caller accepts.
    let (Some(src), Some(dst)) = (unsafe { src.as_ref() }, unsafe { dst.as_ref() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    for y in 0..src.height.min(dst.height) {
        for x in 0..src.width.min(dst.width) {
            // SAFETY: (x, y) is inside both worlds.
            unsafe {
                let [a, r, g, b] = load_pixel(src, x, y);
                let rgb = [r, g, b];
                let c: [f32; 3] = std::array::from_fn(|k| {
                    let m = matte[k] * (1.0 - a);
                    if forward {
                        rgb[k] * a + m
                    } else if a > 0.0 {
                        (rgb[k] - m) / a
                    } else {
                        0.0
                    }
                });
                store_pixel(dst, x, y, [a, c[0], c[1], c[2]]);
            }
        }
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// PF_PREMULTIPLY_COLOR and the Fill Matte suite's premultiply_color.
unsafe extern "C" fn premultiply_color8(
    _: ae::PF_ProgPtr,
    src: *mut ae::PF_EffectWorld,
    color: *const ae::PF_Pixel,
    forward: ae::A_long,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: the plug-in's colour, or null.
    let traced = unsafe { color.as_ref() }.map(|c| [c.alpha, c.red, c.green, c.blue]);
    trace!(
        "premultiply_color8 forward={forward} color={:?} src={} dst={}",
        traced,
        trace::world(src),
        trace::world(dst)
    );
    // SAFETY: the plug-in's colour, or null.
    let Some(c) = (unsafe { color.as_ref() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    let matte = [c.red, c.green, c.blue].map(|v| f32::from(v) / 255.0);
    // SAFETY: the plug-in's worlds.
    unsafe { premultiply_with(src, matte, forward != 0, dst) }
}

/// PF_PREMULTIPLY_COLOR16 and the Fill Matte suite's premultiply_color16.
unsafe extern "C" fn premultiply_color16(
    _: ae::PF_ProgPtr,
    src: *mut ae::PF_EffectWorld,
    color: *const ae::PF_Pixel16,
    forward: ae::A_long,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: the plug-in's colour, or null.
    let traced = unsafe { color.as_ref() }.map(|c| [c.alpha, c.red, c.green, c.blue]);
    trace!(
        "premultiply_color16 forward={forward} color={:?} src={} dst={}",
        traced,
        trace::world(src),
        trace::world(dst)
    );
    // SAFETY: the plug-in's colour, or null.
    let Some(c) = (unsafe { color.as_ref() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    let matte = [c.red, c.green, c.blue].map(|v| f32::from(v) / 32768.0);
    // SAFETY: the plug-in's worlds.
    unsafe { premultiply_with(src, matte, forward != 0, dst) }
}

/// The Fill Matte suite's premultiply_color_float.
unsafe extern "C" fn premultiply_color_float(
    _: ae::PF_ProgPtr,
    src: *mut ae::PF_EffectWorld,
    color: *const ae::PF_PixelFloat,
    forward: ae::A_long,
    dst: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    // SAFETY: the plug-in's colour, or null.
    let traced = unsafe { color.as_ref() }.map(|c| [c.alpha, c.red, c.green, c.blue]);
    trace!(
        "premultiply_color_float forward={forward} color={:?} src={} dst={}",
        traced,
        trace::world(src),
        trace::world(dst)
    );
    // SAFETY: the plug-in's colour, or null.
    let Some(c) = (unsafe { color.as_ref() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    // SAFETY: the plug-in's worlds.
    unsafe { premultiply_with(src, [c.red, c.green, c.blue], forward != 0, dst) }
}

/// The names of what `in_data.inter` and `in_data.utils` have, for
/// [`crate::spy`].
const INTER: &[&str] = &[
    "checkout_param",
    "checkin_param",
    "add_param",
    "abort",
    "progress",
    "register_ui",
    "checkout_layer_audio",
    "checkin_layer_audio",
    "get_audio_data",
];
const UTILS: &[&str] = &[
    "begin_sampling",
    "subpixel_sample",
    "area_sample",
    "get_batch_func",
    "end_sampling",
    "composite_rect",
    "blend",
    "convolve",
    "copy",
    "fill",
    "gaussian_kernel",
    "iterate",
    "premultiply",
    "premultiply_color",
    "new_world",
    "dispose_world",
    "iterate_origin",
    "iterate_lut",
    "transfer_rect",
    "transform_world",
    "host_new_handle",
    "host_lock_handle",
    "host_unlock_handle",
    "host_dispose_handle",
    "get_callback_addr",
    "app",
    "ansi and after it: colorCB, get_platform_data, host_get_handle_size, …",
];

/// PF_GET_PIXEL_DATA8 / 16: a world's pixels, or null when they are not that
/// deep. That is no error: plug-ins ask for one depth after the other.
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
        (Some(w), Some(out)) => {
            *out = match (world_format(w) == format, pixels.is_null()) {
                (false, _) => std::ptr::null_mut(),
                (true, true) => w.data.cast(),
                (true, false) => pixels.cast(),
            };
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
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

unsafe extern "C" fn pixel_data_float(
    world: *mut ae::PF_EffectWorld,
    pixels: ae::PF_PixelPtr,
    out: *mut *mut ae::PF_PixelFloat,
) -> ae::PF_Err {
    // SAFETY: as in `pixel_data`.
    unsafe { pixel_data(world, pixels, ARGB128, out) }
}

static PIXEL_DATA_SUITE1: ae::PF_PixelDataSuite1 = ae::PF_PixelDataSuite1 {
    get_pixel_data8: Some(pixel_data8),
    get_pixel_data16: Some(pixel_data16),
    get_pixel_data_float: Some(pixel_data_float),
};

static PIXEL_DATA_SUITE2: std::sync::LazyLock<ae::PF_PixelDataSuite2> =
    std::sync::LazyLock::new(|| ae::PF_PixelDataSuite2 {
        get_pixel_data8: Some(pixel_data8),
        get_pixel_data16: Some(pixel_data16),
        get_pixel_data_float: Some(pixel_data_float),
        get_pixel_data_float_gpu: missing!(PixelDataSuite.get_pixel_data_float_gpu),
    });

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
    trace!(
        "iterate_float src={} area={} dst={}",
        trace::world(src),
        trace::rect(area),
        trace::world(dst)
    );
    let Some(pix) = pix else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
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

/// The plug-in file served here, as it is loaded.
pub(crate) fn plugin_file() -> Option<PathBuf> {
    let paths = PLUGIN_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    paths.as_ref().map(|(exe, _)| exe.clone())
}

/// The module loaded from `path`, the full path used to load it; null if there is none.
#[cfg(windows)]
pub(crate) fn module_of(path: &Path) -> *mut c_void {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let name: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: name is a NUL-terminated UTF-16 path.
    unsafe { GetModuleHandleW(name.as_ptr()) }
}

/// Some effects (e.g. Mocha Pro) cancel a render without a valid host HWND.
/// Commands run on the runner thread. Give it a message-only window on first
/// use, independent of the editor and valid until the thread exits.
#[cfg(windows)]
fn main_window() -> Option<*mut c_void> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE};

    thread_local! {
        static WINDOW: HWND = {
            // SAFETY: STATIC is a predefined class, HWND_MESSAGE creates no
            // visible UI, and the window retains no pointers into the runner.
            unsafe {
                CreateWindowExW(
                    0, windows_sys::core::w!("STATIC"), null(), 0, 0, 0, 0, 0,
                    HWND_MESSAGE, null_mut(), null_mut(), null(),
                )
            }
        };
    }
    dialog::owner().or_else(|| WINDOW.with(|&window| (!window.is_null()).then_some(window)))
}

unsafe extern "C" fn get_platform_data(
    _: ae::PF_ProgPtr,
    which: ae::PF_PlatDataID,
    data: *mut c_void,
) -> ae::PF_Err {
    if data.is_null() {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    }
    if which as u32 == ae::PF_PlatData_MAIN_WND as u32 {
        // (AE has none on a Mac.)
        #[cfg(not(windows))]
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
        #[cfg(windows)]
        {
            let Some(window) = main_window() else {
                return crate::gaps::refused(ae::PF_Err_INTERNAL_STRUCT_DAMAGED as ae::PF_Err);
            };
            // SAFETY: the plug-in passes room for a window handle.
            unsafe { data.cast::<*mut c_void>().write(window) };
            return ae::PF_Err_NONE as ae::PF_Err;
        }
    }

    let paths = PLUGIN_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    let Some((exe, res)) = paths.as_ref() else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    let (path, wide) = match which as u32 {
        #[cfg(windows)]
        x if x == ae::PF_PlatData_RES_DLLINSTANCE as u32 => {
            // The AEX contains its own resources. Borrow its handle while
            // Module owns the library.
            let instance = module_of(exe);
            if instance.is_null() {
                return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
            }
            // SAFETY: the plug-in passes room for one HINSTANCE.
            unsafe { data.cast::<*mut c_void>().write(instance) };
            return ae::PF_Err_NONE as ae::PF_Err;
        }
        #[cfg(target_os = "macos")]
        x if x == ae::PF_PlatData_BUNDLE_REF as u32 => {
            let bundle = crate::bundle::folder_of(res).map(crate::bundle::of);
            let Some(bundle) = bundle.filter(|b| !b.is_null()) else {
                return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
            };
            // SAFETY: the plug-in passes room for one CFBundleRef.
            unsafe { data.cast::<*mut c_void>().write(bundle) };
            return ae::PF_Err_NONE as ae::PF_Err;
        }
        x if x == ae::PF_PlatData_EXE_FILE_PATH_W as u32 => (exe, true),
        x if x == ae::PF_PlatData_RES_FILE_PATH_W as u32 => (res, true),
        x if x == ae::PF_PlatData_EXE_FILE_PATH_DEPRECATED as u32 => (exe, false),
        x if x == ae::PF_PlatData_RES_FILE_PATH_DEPRECATED as u32 => (res, false),
        _ => {
            eprintln!("bae-aex-runner: platform data {which} is not provided");
            return ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
        }
    };
    // NUL-terminated, in the plug-in's buffer of AEFX_MAX_PATH units (260
    // on Windows, the smallest).
    if wide {
        let path = path.to_string_lossy();
        let units: Vec<u16> = path.encode_utf16().take(259).chain(Some(0)).collect();
        // SAFETY: the plug-in passes a buffer of at least 260 UTF-16 units.
        unsafe { std::ptr::copy_nonoverlapping(units.as_ptr(), data.cast::<u16>(), units.len()) };
    } else {
        let bytes = own_path(path);
        // SAFETY: the plug-in passes a buffer of at least 260 bytes.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), data.cast::<u8>(), bytes.len()) };
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// `path` as a plug-in is told it in the system's text: some go by their file's name
/// (Continuum), others open files beside it. Where that text has not all its characters, or it is
/// too long, it is the short name Windows keeps of it, which leads to the same file; where there
/// is none, what can be said of it.
fn own_path(path: &Path) -> Vec<u8> {
    let text = path.to_string_lossy();
    if let Some(bytes) = narrow_path(&text, CP_ACP) {
        return bytes;
    }
    if let Some(bytes) = short_path(&text).and_then(|short| narrow_path(&short, CP_ACP)) {
        return bytes;
    }
    let bytes = cut_path(&text, CP_ACP);
    let told = from_platform_text(&bytes[..bytes.len() - 1]);
    eprintln!("bae-aex-runner: the system's text has not all of {text}: the plug-in gets {told}");
    bytes
}

/// `path` in `code_page` (UTF-8 but on Windows), with a NUL, if that has all its characters and
/// it is no longer than a plug-in has room for.
fn narrow_path(path: &str, code_page: u32) -> Option<Vec<u8>> {
    let mut bytes = encoded(path, code_page);
    if bytes.len() > 259 || decoded(&bytes, code_page) != path {
        return None;
    }
    bytes.push(0);
    Some(bytes)
}

/// As much of `path` in `code_page` as a plug-in has room for, with a "?" for what is not in it
/// (and not a letter that looks like it, which may be another file's name).
fn cut_path(path: &str, code_page: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    for c in path.chars() {
        let mut buffer = [0; 4];
        let c = &*c.encode_utf8(&mut buffer);
        let mut said = encoded(c, code_page);
        if decoded(&said, code_page) != c {
            said = b"?".to_vec();
        }
        if bytes.len() + said.len() > 259 {
            break;
        }
        bytes.extend(said);
    }
    bytes.push(0);
    bytes
}

/// The path of short names (8.3) that leads to `path`, where the disk keeps them.
fn short_path(path: &str) -> Option<String> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetShortPathNameW(path: *const u16, short: *mut u16, len: u32) -> u32;
        }
        /// Before a path that is longer than others may be.
        const LONG: &str = r"\\?\";
        let before = match path.len() >= 248 && !path.starts_with(r"\\") {
            true => LONG,
            false => "",
        };
        let path: Vec<u16> = before
            .encode_utf16()
            .chain(path.encode_utf16())
            .chain([0])
            .collect();
        let mut short = vec![0_u16; 1024];
        // SAFETY: a path that ends with 0, and a buffer of the length said.
        let len = unsafe { GetShortPathNameW(path.as_ptr(), short.as_mut_ptr(), 1024) } as usize;
        let short = String::from_utf16_lossy(short.get(..len).filter(|s| !s.is_empty())?);
        Some(short.strip_prefix(before).unwrap_or(&short).to_owned())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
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

/// PF ANSI Suite: the same C library functions as `utils->ansi`.
static ANSI_SUITE: ae::PF_ANSICallbacksSuite1 = ae::PF_ANSICallbacksSuite1 {
    atan: Some(atan),
    atan2: Some(atan2),
    ceil: Some(ceil),
    cos: Some(cos),
    exp: Some(exp),
    fabs: Some(fabs),
    floor: Some(floor),
    fmod: Some(fmod),
    hypot: Some(hypot),
    log: Some(log),
    log10: Some(log10),
    pow: Some(pow),
    sin: Some(sin),
    sqrt: Some(sqrt),
    tan: Some(tan),
    sprintf: Some(sprintf),
    strcpy: Some(strcpy),
    asin: Some(asin),
    acos: Some(acos),
};

/// The same as AE 26.2.1 gives it under version 2: without the two that write text (`sprintf`,
/// `strcpy`), the others closed up.
static ANSI_SUITE2: std::sync::LazyLock<[usize; 17]> = std::sync::LazyLock::new(|| {
    const ALL: usize = size_of::<ae::PF_ANSICallbacksSuite1>() / size_of::<usize>();
    const { assert!(ALL == 19) };
    // SAFETY: a table of functions, each as large as an address.
    let all: [usize; ALL] = unsafe { std::mem::transmute_copy(&ANSI_SUITE) };
    std::array::from_fn(|i| all[if i < 15 { i } else { i + 2 }])
});

/// The utility callbacks on a draft layer: they take the nearest pixel (AE 26.2.1).
fn draft_callbacks() -> *mut ae::_PF_UtilCallbacks {
    struct Table(ae::_PF_UtilCallbacks);
    // SAFETY: functions, and nothing that changes.
    unsafe impl Send for Table {}
    // SAFETY: as above.
    unsafe impl Sync for Table {}
    static DRAFT: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| {
        let mut u = util_callbacks();
        u.subpixel_sample = Some(nn_sample8);
        u.area_sample = Some(nn_sample8);
        u.subpixel_sample16 = Some(nn_sample16);
        u.area_sample16 = Some(nn_sample16);
        u.copy = Some(copy);
        Table(u)
    });
    (&raw const DRAFT.0).cast_mut()
}

fn util_callbacks() -> ae::_PF_UtilCallbacks {
    // SAFETY: an all-null callback table is a valid value; every slot is
    // filled in below.
    let mut u: ae::_PF_UtilCallbacks = unsafe { std::mem::zeroed() };
    u.begin_sampling = Some(sampling_bracket);
    u.subpixel_sample = Some(subpixel_sample8);
    u.area_sample = Some(area_sample8);
    u.end_sampling = Some(sampling_bracket);
    u.composite_rect = Some(composite_rect);
    u.blend = Some(blend);
    u.convolve = Some(convolve);
    // As the layer's quality is, in AE; BAE draws every layer at its best.
    u.copy = Some(copy_hq);
    u.fill = Some(fill8);
    u.gaussian_kernel = Some(blur::gaussian_kernel);
    u.premultiply = Some(premultiply);
    u.premultiply_color = Some(premultiply_color8);
    u.iterate_origin = Some(iterate_origin8);
    u.iterate_lut = Some(iterate_lut);
    u.transfer_rect = Some(transfer_rect);
    u.transform_world = Some(transform_world);
    u.get_callback_addr = Some(get_callback_addr);
    u.app = missing!(app);
    u.get_platform_data = Some(get_platform_data);
    u.iterate_origin_non_clip_src = Some(iterate_origin_non_clip8);
    u.iterate_generic = Some(iterate_generic);
    u.subpixel_sample16 = Some(subpixel_sample16);
    u.area_sample16 = Some(area_sample16);
    u.fill16 = Some(fill16);
    u.premultiply_color16 = Some(premultiply_color16);
    u.iterate_origin16 = Some(iterate_origin16);
    u.iterate_origin_non_clip_src16 = Some(iterate_origin_non_clip16);
    u.get_pixel_data8 = Some(pixel_data8);
    u.get_pixel_data16 = Some(pixel_data16);
    u.colorCB = crate::color::CALLBACKS8;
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

/// The number of [`blur::blur`] in `get_callback_addr`.
const AE_BLUR: i32 = -2;

/// get_callback_addr: the utility callback `which`, the same function as
/// in the plug-in's callback table at every quality (the table's samplers
/// do not change with it either).
unsafe extern "C" fn get_callback_addr(
    _: ae::PF_ProgPtr,
    quality: ae::PF_Quality,
    mode: ae::PF_ModeFlags,
    which: ae::PF_CallbackID,
    out: *mut ae::PF_CallbackFunc,
) -> ae::PF_Err {
    let u = util_callbacks();
    macro_rules! at {
        ($f:expr) => {
            $f.map(|f| f as ae::PF_CallbackFunc)
        };
    }
    // The samplers go by the quality, and by whether the plug-in's colour is
    // premultiplied (AE 26.2.1).
    let draft = quality as i32 == ae::PF_Quality_LO as i32;
    let straight = mode as i32 & ae::PF_MF_Alpha_STRAIGHT as i32 != 0;
    let (subpixel, area) = match (draft, straight) {
        (true, _) => (
            at!(Some(nn_sample8 as Sample8)),
            at!(Some(nn_sample8 as Sample8)),
        ),
        (_, true) => (at!(u.subpixel_sample), at!(u.area_sample)),
        _ => (
            at!(Some(subpixel_sample_premul8 as Sample8)),
            at!(Some(area_sample_premul8 as Sample8)),
        ),
    };
    let (subpixel16, area16) = match (draft, straight) {
        (true, _) => (
            at!(Some(nn_sample16 as Sample16)),
            at!(Some(nn_sample16 as Sample16)),
        ),
        (_, true) => (at!(u.subpixel_sample16), at!(u.area_sample16)),
        _ => (
            at!(Some(subpixel_sample_premul16 as Sample16)),
            at!(Some(area_sample_premul16 as Sample16)),
        ),
    };
    let c = &u.colorCB;
    let table = [
        (AE_BLUR as _, at!(Some(blur::blur as blur::Blur))),
        (ae::PF_Callback_BEGIN_SAMPLING, at!(u.begin_sampling)),
        (ae::PF_Callback_SUBPIXEL_SAMPLE, subpixel),
        (ae::PF_Callback_AREA_SAMPLE, area),
        (ae::PF_Callback_END_SAMPLING, at!(u.end_sampling)),
        (ae::PF_Callback_COMPOSITE_RECT, at!(u.composite_rect)),
        (ae::PF_Callback_BLEND, at!(u.blend)),
        (ae::PF_Callback_CONVOLVE, at!(u.convolve)),
        (ae::PF_Callback_COPY, at!(u.copy)),
        (ae::PF_Callback_FILL, at!(u.fill)),
        (ae::PF_Callback_GAUSSIAN, at!(u.gaussian_kernel)),
        (ae::PF_Callback_ITERATE, at!(u.iterate)),
        (ae::PF_Callback_PREMUL, at!(u.premultiply)),
        (ae::PF_Callback_PREMUL_COLOR, at!(u.premultiply_color)),
        (ae::PF_Callback_RGB_TO_HLS, at!(c.RGBtoHLS)),
        (ae::PF_Callback_HLS_TO_RGB, at!(c.HLStoRGB)),
        (ae::PF_Callback_RGB_TO_YIQ, at!(c.RGBtoYIQ)),
        (ae::PF_Callback_YIQ_TO_RGB, at!(c.YIQtoRGB)),
        (ae::PF_Callback_LUMINANCE, at!(c.Luminance)),
        (ae::PF_Callback_HUE, at!(c.Hue)),
        (ae::PF_Callback_LIGHTNESS, at!(c.Lightness)),
        (ae::PF_Callback_SATURATION, at!(c.Saturation)),
        (ae::PF_Callback_NEW_WORLD, at!(u.new_world)),
        (ae::PF_Callback_DISPOSE_WORLD, at!(u.dispose_world)),
        (ae::PF_Callback_ITERATE_ORIGIN, at!(u.iterate_origin)),
        (ae::PF_Callback_ITERATE_LUT, at!(u.iterate_lut)),
        (ae::PF_Callback_TRANSFER_RECT, at!(u.transfer_rect)),
        (ae::PF_Callback_TRANSFORM_WORLD, at!(u.transform_world)),
        (
            ae::PF_Callback_ITERATE_ORIGIN_NON_CLIP_SRC,
            at!(u.iterate_origin_non_clip_src),
        ),
        (ae::PF_Callback_ITERATE_GENERIC, at!(u.iterate_generic)),
        (ae::PF_Callback_SUBPIXEL_SAMPLE16, subpixel16),
        (ae::PF_Callback_AREA_SAMPLE16, area16),
        (ae::PF_Callback_FILL16, at!(u.fill16)),
        (ae::PF_Callback_PREMUL_COLOR16, at!(u.premultiply_color16)),
        (ae::PF_Callback_ITERATE16, at!(u.iterate16)),
        (ae::PF_Callback_ITERATE_ORIGIN16, at!(u.iterate_origin16)),
        (
            ae::PF_Callback_ITERATE_ORIGIN_NON_CLIP_SRC16,
            at!(u.iterate_origin_non_clip_src16),
        ),
        // The NO_MAX_THREADS ones differ from the others only in how many
        // threads AE may use.
        (
            ae::PF_Callback_ITERATE_GENERIC_NO_MAX_THREADS,
            at!(u.iterate_generic),
        ),
        (ae::PF_Callback_ITERATE_NO_MAX_THREADS, at!(u.iterate)),
        (
            ae::PF_Callback_ITERATE_ORIGIN_NO_MAX_THREADS,
            at!(u.iterate_origin),
        ),
        (
            ae::PF_Callback_ITERATE_ORIGIN_NON_CLIP_SRC_NO_MAX_THREADS,
            at!(u.iterate_origin_non_clip_src),
        ),
        (ae::PF_Callback_ITERATE16_NO_MAX_THREADS, at!(u.iterate16)),
        (
            ae::PF_Callback_ITERATE_ORIGIN16_NO_MAX_THREADS,
            at!(u.iterate_origin16),
        ),
        (
            ae::PF_Callback_ITERATE_ORIGIN_NON_CLIP_SRC16_NO_MAX_THREADS,
            at!(u.iterate_origin_non_clip_src16),
        ),
    ];
    let found = table
        .iter()
        .find(|(id, _)| *id as ae::PF_CallbackID == which)
        .and_then(|(_, f)| *f);
    // SAFETY: the plug-in's out value.
    let mut out = unsafe { out.as_mut() };
    if let Some(out) = &mut out {
        **out = found.unwrap_or(std::ptr::null_mut());
    }
    match (found, out) {
        (Some(_), Some(_)) => ae::PF_Err_NONE as ae::PF_Err,
        _ => {
            crate::gaps::once(crate::gaps::Key::Text(format!("callback {which}")), || {
                format!("no utility callback {which}")
            });
            crate::gaps::refused(ae::PF_Err_INVALID_CALLBACK as ae::PF_Err)
        }
    }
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
    /// The plug-in's own caption for the Options button.
    pub options_button: Option<String>,
    /// Parameter definitions, the input layer first.
    params: Vec<ae::PF_ParamDef>,
    /// The strings `params` point to.
    _strings: Vec<CString>,
    /// The plug-in's set-up GPU (GPU_DEVICE_SETUP), once asked.
    gpu: std::sync::OnceLock<Option<GpuSetup>>,
    /// Where it wants to hear of events (`PF_CustomEFlag_*`).
    ui_events: i32,
    /// Its global setup succeeded: only then is there one to set down.
    set_up: bool,
    /// What each instance is handed (0: commands of none), kept while the
    /// module is: a plug-in may hold on to the addresses.
    handed: std::sync::Mutex<Vec<(u64, Box<Handed>)>>,
    /// Never unloaded: the exit handlers of its libraries call into each
    /// other's, some of which are gone by then (Sapphire). The process ends
    /// without them.
    _library: std::mem::ManuallyDrop<libloading::Library>,
}

impl Module {
    /// Loads effect `effect` of `path` and runs its global and parameter
    /// setup.
    pub fn load(path: &Path, effect: usize) -> Result<Module, Error> {
        let file = read_plugin(path)?;
        crate::aegp::installed_here(&file.effects);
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
        crate::gaps::of(path);
        let loading = crate::crash::doing("loading");
        // SAFETY: loading a plug-in runs its initialisers; that is what this
        // process is for.
        let library = unsafe { open_library(&file.library) }?;
        drop(loading);
        // SAFETY: the PiPL names this symbol as the effect's entry point.
        let entry: EntryPoint =
            *unsafe { library.get::<EntryPoint>(symbol.as_bytes()) }.map_err(load_error)?;
        Self::set_up(entry, descriptor, library)
    }

    /// The effect `entry` of a loaded library after its global and parameter
    /// setup.
    fn set_up(
        entry: EntryPoint,
        descriptor: PluginDescriptor,
        library: libloading::Library,
    ) -> Result<Module, Error> {
        crate::gaps::take_missed();
        let mut module = Module {
            entry,
            descriptor,
            utils: Box::new(util_callbacks()),
            global: std::ptr::null_mut(),
            out_flags: 0,
            out_flags2: 0,
            options_button: None,
            params: Vec::new(),
            _strings: Vec::new(),
            gpu: std::sync::OnceLock::new(),
            ui_events: 0,
            set_up: false,
            handed: std::sync::Mutex::new(Vec::new()),
            _library: std::mem::ManuallyDrop::new(library),
        };
        let lacks = |why| match crate::gaps::take_missed() {
            suites if suites.is_empty() => why,
            suites => Error::Lacks {
                why: Box::new(why),
                suites: suites.join(", "),
            },
        };
        let mut setup = Call::default();
        let out = module
            .command(ae::PF_Cmd_GLOBAL_SETUP as u32, "GLOBAL_SETUP", &mut setup)
            .map_err(lacks)?;
        module.set_up = true;
        module.global = out.global_data;
        module.out_flags = out.out_flags as u32;
        module.out_flags2 = out.out_flags2 as u32;
        let sound = ae::PF_OutFlag_AUDIO_EFFECT_TOO as u32
            | ae::PF_OutFlag_AUDIO_EFFECT_ONLY as u32
            | ae::PF_OutFlag_I_SYNTHESIZE_AUDIO as u32;
        if module.out_flags & sound != 0 {
            crate::gaps::not_yet("changed sound");
        }
        // Param 0 is the layer the effect is on.
        // SAFETY: an all-zero PF_ParamDef is a valid layer param.
        setup.added.push(unsafe { std::mem::zeroed() });
        module
            .command(ae::PF_Cmd_PARAMS_SETUP as u32, "PARAMS_SETUP", &mut setup)
            .map_err(lacks)?;
        module.options_button = setup.options_button;
        module.ui_events = setup.custom_ui.map_or(0, |info| info.events as i32);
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
        let mut params: Vec<ParamDescriptor> = self
            .params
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
            .collect();
        tell_apart(&mut params);
        params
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

    /// Parameter `index`'s data at layer seconds `t`, in a new handle: between
    /// two keyframes what the plug-in makes of them, as in AE, which knows
    /// nothing of what is in it; else theirs, or `now` where it has none.
    fn data_at(
        &self,
        index: usize,
        keys: Option<&ParamKeys>,
        t: f64,
        now: &[u8],
    ) -> Result<ae::PF_ArbitraryH, Error> {
        let Some(keys) = keys.filter(|k| k.expression.is_none() && !k.keys.is_empty()) else {
            return self.unflatten(index, now);
        };
        let next = keys.keys.partition_point(|k| k.time <= t);
        let flat = |i: usize| match &keys.keys.get(i)?.value {
            ParamValue::Arbitrary(flat) => Some(flat.as_slice()),
            _ => None,
        };
        let before = flat(next.saturating_sub(1)).unwrap_or(now);
        let cannot = self.params[index].flags & ae::PF_ParamFlag_CANNOT_INTERP as i32 != 0;
        let after = flat(next).filter(|_| next > 0 && !cannot && !keys.keys[next - 1].hold);
        let Some(after) = after else {
            return self.unflatten(index, before);
        };
        let left = self.unflatten(index, before)?;
        let right = match self.unflatten(index, after) {
            Ok(right) => right,
            Err(e) => {
                self.dispose_arbitrary(vec![(index, left)]);
                return Err(e);
            }
        };
        let mut made: ae::PF_ArbitraryH = std::ptr::null_mut();
        let done = self.arbitrary(index, ae::PF_Arbitrary_INTERP_FUNC as u32, |e, refcon| {
            e.u.interp_func_params.refconPV = refcon;
            e.u.interp_func_params.left_arbH = left;
            e.u.interp_func_params.right_arbH = right;
            e.u.interp_func_params.tF = between(keys, next - 1, t);
            e.u.interp_func_params.interpPH = &mut made;
        });
        // One that cannot has the first until the second.
        let (kept, over) = match done.is_ok() && !made.is_null() {
            true => (made, vec![(index, left), (index, right)]),
            false => (left, vec![(index, right)]),
        };
        self.dispose_arbitrary(over);
        Ok(kept)
    }

    /// Parameter `index`'s data `flat`, unpacked by the plug-in and packed up again.
    #[cfg(debug_assertions)]
    pub(crate) fn packed_again(&self, index: usize, flat: &[u8]) -> Result<Vec<u8>, Error> {
        let handle = self.unflatten(index, flat)?;
        let again = self.flatten(index, handle);
        self.dispose_arbitrary(vec![(index, handle)]);
        again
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
        d.inter.checkout_layer_audio = Some(sound::checkout);
        d.inter.checkin_layer_audio = Some(sound::checkin);
        d.inter.get_audio_data = Some(sound::data);
        d.utils = (&raw const *self.utils).cast_mut();
        if crate::spy::on() {
            // SAFETY: both are pointers only (and a reserved zero).
            unsafe {
                d.inter = crate::spy::callbacks("in_data.inter", &d.inter, INTER);
                let utils = crate::spy::callbacks("in_data.utils", &*self.utils, UTILS);
                d.utils = Box::leak(Box::new(utils));
            }
        }
        d.effect_ref = call.cast();
        // SAFETY: the caller's `Call` outlives the command.
        d.sequence_data = unsafe { (*call).sequence };
        d.quality = ae::PF_Quality_HI as _;
        d.version = ae::PF_SpecVersion {
            major: ae::PF_PLUG_IN_VERSION as _,
            minor: ae::PF_PLUG_IN_SUBVERS as _,
        };
        d.appl_id = i32::from_be_bytes(*b"FXTC");
        // (`num_params` stays 0, as in AE 26.2.1 at every command but PARAMS_SETUP.)
        d.serial_num = i32::MIN;
        d.what_cpu = 3;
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
        if cmd == ae::PF_Cmd_PARAMS_SETUP as u32 {
            in_data.num_params = 1;
        }
        if [ae::PF_Cmd_GLOBAL_SETUP, ae::PF_Cmd_PARAMS_SETUP].contains(&(cmd as _)) {
            no_layer(&mut in_data);
        }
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
        let out: ae::PF_OutData = unsafe { std::mem::zeroed() };
        self.run_with(cmd, name, in_data, params, output, extra, out)
    }

    /// `out`: what the plug-in finds in its `out_data`.
    #[allow(clippy::too_many_arguments)]
    fn run_with(
        &self,
        cmd: u32,
        name: &'static str,
        in_data: &mut ae::PF_InData,
        params: ae::PF_ParamList,
        output: *mut ae::PF_LayerDef,
        extra: *mut c_void,
        mut out: ae::PF_OutData,
    ) -> Result<ae::PF_OutData, Error> {
        let caps = self.caps();
        if [
            ae::PF_Cmd_SMART_PRE_RENDER,
            ae::PF_Cmd_SMART_RENDER,
            ae::PF_Cmd_SMART_RENDER_GPU,
        ]
        .contains(&(cmd as _))
            && caps.threaded_rendering
            && !caps.mutable_render_sequence_data
        {
            // AE (26.2.1): what renders on several threads at once finds its data
            // through PF_GetConstSequenceData only.
            in_data.sequence_data = std::ptr::null_mut();
        }
        // One that leaves it as it is keeps it; one that has no more says so.
        out.sequence_data = in_data.sequence_data;
        // AE (26.2.1) has it there in every command, and plug-ins read it there.
        out.global_data = in_data.global_data;
        trace!(
            "{name} {} output={}",
            trace::in_data(in_data),
            trace::world(output)
        );
        let call = resolve(in_data.effect_ref);
        let outer = now_running(call);
        crate::opengl::before(cmd);
        let doing = crate::crash::doing(name);
        let began = trace::timing_on().then(std::time::Instant::now);
        // SAFETY: the protocol call; every pointer is valid for its duration.
        let code = unsafe { self.hand(cmd, call, in_data, &mut out, params, output, extra) };
        if let Some(began) = began {
            eprintln!(
                "bae-aex-runner timing: {name} {:.2} ms",
                began.elapsed().as_secs_f64() * 1000.0
            );
        }
        drop(doing);
        now_running(outer);
        trace!(
            "{name} -> {code} out_flags={:#x} out_flags2={:#x} width={} height={} message={:?}",
            out.out_flags,
            out.out_flags2,
            out.width,
            out.height,
            c_text(&out.return_msg)
        );
        if code != ae::PF_Err_NONE as ae::PF_Err {
            return Err(Error::Plugin {
                command: name,
                code,
                message: c_text(&out.return_msg),
            });
        }
        // (In what it says of itself and of a frame the flag means nothing.)
        let used = [
            ae::PF_Cmd_EVENT as u32,
            ae::PF_Cmd_USER_CHANGED_PARAM as u32,
            ae::PF_Cmd_UPDATE_PARAMS_UI as u32,
            ae::PF_Cmd_DO_DIALOG as u32,
        ];
        if used.contains(&cmd) && out.out_flags as u32 & ae::PF_OutFlag_FORCE_RERENDER as u32 != 0 {
            AGAIN.store(true, Ordering::Relaxed);
        }
        Ok(out)
    }

    /// Runs command `cmd` with what the instance of `call` is handed
    /// ([`Handed`]): `in_data`, `out` and `extra` are copied there before
    /// and back after.
    ///
    /// # Safety
    /// The protocol call's pointers, valid for its duration.
    #[allow(clippy::too_many_arguments)]
    unsafe fn hand(
        &self,
        cmd: u32,
        call: *mut Call,
        in_data: &mut ae::PF_InData,
        out: &mut ae::PF_OutData,
        params: ae::PF_ParamList,
        output: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: `call` is null or the running command's.
        let key = unsafe { call.as_ref() }
            .and_then(|c| c.frame.as_ref())
            .map_or(0, |f| f.instance);
        let slot: *mut Handed = {
            let mut all = self.handed.lock().unwrap_or_else(|e| e.into_inner());
            match all.iter_mut().find(|(k, _)| *k == key) {
                Some((_, h)) => &raw mut **h,
                None => {
                    all.push((key, Handed::new()));
                    &raw mut *all.last_mut().unwrap().1
                }
            }
        };
        let pre = cmd == ae::PF_Cmd_SMART_PRE_RENDER as u32 && !extra.is_null();
        let smart = (cmd == ae::PF_Cmd_SMART_RENDER as u32
            || cmd == ae::PF_Cmd_SMART_RENDER_GPU as u32)
            && !extra.is_null();
        // SAFETY: the slot is boxed and kept; commands run on one thread, and
        // one inside another for the same instance gets BAE's own structs.
        unsafe {
            let h = &mut *slot;
            if h.busy {
                return (self.entry)(cmd as ae::PF_Cmd, in_data, out, params, output, extra);
            }
            h.busy = true;
            h.call.store(call, Ordering::Relaxed);
            let given = in_data.effect_ref;
            h.in_data.write(ae::PF_InData {
                effect_ref: slot.cast(),
                ..*in_data
            });
            h.out_data.write(*out);
            let handed_extra: *mut c_void = if pre {
                let e = &*extra.cast::<ae::PF_PreRenderExtra>();
                h.pre_input.write(*e.input);
                h.pre_output.write(*e.output);
                h.pre_cb.write(*e.cb);
                let x = (&raw mut h.extra).cast::<ae::PF_PreRenderExtra>();
                x.write(ae::PF_PreRenderExtra {
                    input: h.pre_input.as_mut_ptr(),
                    output: h.pre_output.as_mut_ptr(),
                    cb: h.pre_cb.as_mut_ptr(),
                });
                x.cast()
            } else if smart {
                let e = &*extra.cast::<ae::PF_SmartRenderExtra>();
                h.smart_input.write(*e.input);
                h.smart_cb.write(*e.cb);
                let x = (&raw mut h.extra).cast::<ae::PF_SmartRenderExtra>();
                x.write(ae::PF_SmartRenderExtra {
                    input: h.smart_input.as_mut_ptr(),
                    cb: h.smart_cb.as_mut_ptr(),
                });
                x.cast()
            } else {
                extra
            };
            let code = (self.entry)(
                cmd as ae::PF_Cmd,
                h.in_data.as_mut_ptr(),
                h.out_data.as_mut_ptr(),
                params,
                output,
                handed_extra,
            );
            *in_data = ae::PF_InData {
                effect_ref: given,
                ..h.in_data.assume_init_read()
            };
            *out = h.out_data.assume_init_read();
            if pre {
                let e = &*extra.cast::<ae::PF_PreRenderExtra>();
                *e.output = h.pre_output.assume_init_read();
            } else if smart {
                let e = &*extra.cast::<ae::PF_SmartRenderExtra>();
                *e.input = h.smart_input.assume_init_read();
            }
            // What the plug-in asks with it between commands has no call.
            h.call.store(std::ptr::null_mut(), Ordering::Relaxed);
            h.busy = false;
            code
        }
    }

    /// The call and in-data of a frame of `instance` with the parameter
    /// `values` (one per parameter, the input layer left out).
    #[allow(clippy::too_many_arguments)]
    fn frame_call(
        &self,
        instance: &Instance,
        when: When,
        values: &[ParamValue],
        input: &mut World<'_>,
        others: &mut [(u32, LayerTime, World<'_>)],
        renders: &mut [(LayerRender, World<'_>)],
        comp: &[CompLayer],
        context: &FrameContext,
        output: &mut World<'_>,
    ) -> Result<Call, Error> {
        let mut defs: Vec<_> = self.params.iter().map(as_given).collect();
        // The layer's own pictures have its pixels' shape.
        let aspect = aspect_ratio(when.layer.pixel_aspect);
        let own_picture = |w: &mut World<'_>| ae::PF_LayerDef {
            pix_aspect_ratio: aspect,
            ..w.layer()
        };
        defs[0].u.ld = own_picture(input);
        let mut arbitrary = Vec::new();
        let mut layer_ids = Vec::new();
        for ((i, def), value) in defs.iter_mut().enumerate().skip(1).zip(values) {
            match value {
                ParamValue::Layer(id) if def.param_type == ae::PF_Param_LAYER => {
                    layer_ids.push((i, *id));
                    // Checked out (PF_CHECKOUT_PARAM) with the layer's pixels.
                    if let Some((_, _, w)) = others
                        .iter_mut()
                        .find(|(p, t, _)| *p as usize == i && t.is(when.at.time, when.at.scale))
                    {
                        def.u.ld = w.layer();
                    }
                }
                ParamValue::Arbitrary(flat) if def.param_type == ae::PF_Param_ARBITRARY_DATA => {
                    let mut keys = context.animation.params.iter();
                    let keys = keys.find(|k| k.param as usize + 1 == i);
                    let t = f64::from(when.at.time) / f64::from(when.at.scale.max(1));
                    match self.data_at(i, keys, t, flat) {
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
        // Layer parameters on the effect's own layer (set to it, or left at
        // a default of "this layer") check out its input, or what BAE sent for them.
        let at = when.at;
        for (i, def) in defs.iter_mut().enumerate().skip(1) {
            if def.param_type != ae::PF_Param_LAYER {
                continue;
            }
            let own = match layer_ids.iter().find(|(p, _)| *p == i) {
                Some((_, id)) => *id == when.layer.id,
                None => {
                    // SAFETY: a layer definition's member is `ld`.
                    let default = unsafe { def.u.ld.dephault };
                    default == ae::PF_LayerDefault_MYSELF as ae::A_long
                }
            };
            if own {
                // (Its default stays: that is what says whose picture it is.)
                // SAFETY: a layer definition's member is `ld`.
                let dephault = unsafe { def.u.ld.dephault };
                let mut sent = others.iter_mut();
                let apart = sent.find(|(p, t, _)| *p as usize == i && t.is(at.time, at.scale));
                def.u.ld = match apart {
                    Some((.., w)) => own_picture(w),
                    None => own_picture(input),
                };
                def.u.ld.dephault = dephault;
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
                module: self,
                when,
                instance: instance.id,
                animation: context.animation.clone(),
                curves: std::sync::OnceLock::new(),
                values: values.to_vec(),
                comp_info: context.comp.clone(),
                shutter: context.shutter,
                ocio: context.ocio.clone(),
                masks: context.masks.clone(),
                defs,
                input: own_picture(input),
                output: own_picture(output),
                checkouts: Vec::new(),
                parts: Vec::new(),
                then: Vec::new(),
                whole: None,
                others: {
                    let mut all: Vec<_> = others
                        .iter_mut()
                        .map(|(p, t, w)| {
                            let picture = if *p == 0 { own_picture(w) } else { w.layer() };
                            (*p, *t, picture)
                        })
                        .collect();
                    all.extend(
                        context
                            .same
                            .iter()
                            .filter_map(|(i, p, t)| {
                                let (_, _, world) = all.get(*i as usize)?;
                                Some((*p, *t, *world))
                            })
                            .collect::<Vec<_>>(),
                    );
                    all
                },
                layer_ids,
                input_asked: None,
                asks_whole: false,
                wanted: Vec::new(),
                apart: context.apart.iter().map(|i| *i as usize).collect(),
                asked_values: std::sync::Mutex::default(),
                masks_move: context.masks_move,
                moments: (context.moments.iter())
                    .map(|m| Moment {
                        time: m.time,
                        comp: (m.layers.iter())
                            .map(|l| comp_slot_at(&when, m.time, l))
                            .collect(),
                        masks: m.masks.clone(),
                    })
                    .collect(),
                moments_wanted: Vec::new(),
                arbitrary,
                comp: comp.iter().map(|l| comp_slot(&when, l)).collect(),
                default_camera: None,
                renders: renders.iter_mut().map(|(r, w)| (*r, w.layer())).collect(),
                renders_wanted: Vec::new(),
                renders_read: Vec::new(),
                mixed: None,
                missed: instance.missed,
                place: context.place,
                beside: context.beside.clone(),
                called: Vec::new(),
                layers: comp,
                sounds: context.sounds.clone(),
                heard: vec![false; context.sounds.len()],
                handed: Vec::new(),
                sounds_wanted: Vec::new(),
                layers_wanted: None,
                ahead: context.ahead,
                told_old: false,
                rendering: false,
                read: Vec::new(),
                late: false,
            }),
            ..Call::default()
        })
    }

    /// After a frame's commands: disposes its data and says what the
    /// plug-in asked for that BAE does not give.
    fn end_frame<T>(&self, call: *mut Call, result: Result<T, Error>) -> Result<T, Error> {
        // SAFETY: the frame's commands are over; `call` is live.
        let (made, unsupported, layers, told_old) = unsafe {
            (
                (*call)
                    .frame
                    .as_mut()
                    .map(|f| std::mem::take(&mut f.arbitrary))
                    .unwrap_or_default(),
                (*call).unsupported.take(),
                // (While the user works with it nothing is drawn again for that.)
                (*call)
                    .frame
                    .as_ref()
                    .filter(|_| (*call).dialog.is_none())
                    .and_then(|f| f.layers_wanted),
                (*call).frame.as_ref().is_some_and(|f| f.told_old),
            )
        };
        self.dispose_arbitrary(made);
        // SAFETY: as above.
        let called = unsafe { (*call).frame.as_mut() }.map(|f| std::mem::take(&mut f.called));
        for (module, mut call) in called.unwrap_or_default() {
            let _ = module.end_frame(&raw mut *call, Ok(()));
        }
        if let Some(what) = layers {
            return Err(Error::NeedsLayers(what));
        }
        if told_old {
            return Err(Error::NeedsTimes);
        }
        finish(result, unsupported)
    }

    fn frame_in_data(&self, call: *mut Call, when: When) -> ae::PF_InData {
        let (at, scale) = (when.at, when.scale);
        let mut in_data = self.in_data(call);
        // SAFETY: the caller's call has its frame.
        let (input, shutter) = unsafe {
            let frame = (*call).frame.as_ref().unwrap();
            (frame.input, frame.shutter)
        };
        layer_in_data(
            &mut in_data,
            &when,
            self.smart(),
            [input.width, input.height],
        );
        in_data.current_time = at.time;
        in_data.downsample_x = downsample(scale);
        in_data.downsample_y = downsample(scale);
        // Parts of a turn, and of a frame; nothing without motion blur (AE's
        // plug-in guide, and AE 26.2.1).
        if let Some([angle, phase]) = shutter {
            let part = |degrees: f64| (degrees / 360.0 * 65536.0).round() as ae::PF_Fixed;
            (in_data.shutter_angle, in_data.shutter_phase) = (part(angle), part(phase));
        }
        // Where the layer's corner is in an input that effects before made larger.
        in_data.pre_effect_source_origin_x = (-input.origin_x).max(0);
        in_data.pre_effect_source_origin_y = (-input.origin_y).max(0);
        in_data
    }

    fn smart(&self) -> bool {
        self.out_flags2 & ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as u32 != 0
    }

    /// What `instance`'s output covers for `input` (in layer pixels) `when`
    /// and what of the input it needs for the `asked` output (all of what it
    /// can make when `None`): SmartFX effects say in SMART_PRE_RENDER, others
    /// draw over their whole input.
    #[allow(clippy::too_many_arguments)]
    pub fn bounds(
        &self,
        instance: &mut Instance,
        when: &When,
        values: &[ParamValue],
        input: Rect,
        asked: Option<Rect>,
        depth: Depth,
        comp: &[CompLayer],
        context: &FrameContext,
    ) -> Result<PreRendered, Error> {
        if !self.smart() && !self.sizes() {
            return Ok(PreRendered {
                bounds: input,
                times: instance.times.of(when.at),
                input: Some(input),
                renders: Vec::new(),
                values_at: Vec::new(),
                moments_at: Vec::new(),
                varies: None,
                mixed: None,
                whole: false,
            });
        }
        let r = when.request(asked).unwrap_or(input);
        let key = PreRenderKey {
            when: *when,
            values: values.to_vec(),
            context: context.clone(),
            input,
            request: r,
            depth,
            comp: comp.to_vec(),
        };
        if let Some(last) = instance.pre_renders.iter().find(|p| p.key == key) {
            return Ok(last.rendered.clone());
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
            &mut [],
            &mut [],
            comp,
            context,
            &mut world(&mut b),
        )?;
        let call = &raw mut call;
        let mut in_data = self.frame_in_data(call, *when);
        if !self.smart() {
            // SAFETY: the frame was set above; `call` outlives the commands.
            let frame = unsafe { (*call).frame.as_mut().unwrap() as *mut FrameCall };
            let made = self.frame_setup(&mut in_data, frame).and_then(|made| {
                self.frame_setdown(&mut in_data, frame)?;
                Ok(made)
            });
            let made = self.end_frame(call, made)?;
            let rendered = PreRendered {
                bounds: Rect {
                    left: made.left,
                    top: made.top,
                    right: made.right,
                    bottom: made.bottom,
                },
                times: instance.times.of(when.at),
                input: Some(input),
                renders: Vec::new(),
                values_at: Vec::new(),
                moments_at: Vec::new(),
                varies: None,
                mixed: None,
                whole: false,
            };
            instance.keep_pre_render(LastPreRender {
                key,
                rendered: rendered.clone(),
                // SAFETY: all-zero is a valid PF_PreRenderOutput, with nothing to delete.
                output: unsafe { std::mem::zeroed() },
                checkouts: None,
            });
            return Ok(rendered);
        }
        let request = ae::PF_LRect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        };
        let varies = self.varies_now(&mut in_data);
        let pre = self.pre_render(&mut in_data, request, depth, None);
        // SAFETY: the pre-render is over; `call` is live.
        let (mixed, whole) = unsafe { (*call).frame.as_ref() }
            .map(|f| (f.mixed, f.asks_whole))
            .unwrap_or_default();
        // SAFETY: as above.
        let deaf = unsafe { (*call).frame.as_ref() }.is_some_and(|f| !f.sounds_wanted.is_empty());
        // SAFETY: as above.
        let (times, asked, renders, checkouts, values_at, moments_at) =
            unsafe { (*call).frame.as_mut() }
                .map(|f| {
                    (
                        std::mem::take(&mut f.wanted),
                        f.input_asked,
                        std::mem::take(&mut f.renders_wanted),
                        std::mem::take(&mut f.checkouts),
                        f.take_asked_values(),
                        std::mem::take(&mut f.moments_wanted),
                    )
                })
                .unwrap_or_default();
        let pre = self.end_frame(call, pre)?;
        let max = pre.max_result_rect;
        let r = if max.right > max.left && max.bottom > max.top {
            max
        } else {
            pre.result_rect
        };
        let mut rendered = PreRendered {
            bounds: Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            },
            times,
            input: asked.map(|a| Rect {
                left: a.left,
                top: a.top,
                right: a.right,
                bottom: a.bottom,
            }),
            renders,
            values_at,
            moments_at,
            varies,
            mixed,
            whole,
        };
        // (Those it reads only when it draws are no checkouts of this.)
        let own = rendered.times.is_empty()
            && rendered.values_at.is_empty()
            && rendered.moments_at.is_empty()
            && rendered.renders.is_empty()
            && checkouts
                .iter()
                .all(|(_, c, _)| matches!(c, Checkout::Input | Checkout::Nothing));
        for read in instance.times.of(when.at) {
            if !rendered.times.contains(&read) {
                rendered.times.push(read);
            }
        }
        for ((layer, effects), time) in instance.renders.of(when.at) {
            let r = LayerRender {
                layer,
                effects,
                time,
            };
            if !rendered.renders.contains(&r) {
                rendered.renders.push(r);
            }
        }
        instance.keep_pre_render(LastPreRender {
            key,
            rendered: rendered.clone(),
            output: pre,
            checkouts: own.then_some(checkouts),
        });
        if deaf {
            // The frame's pre-render hears what BAE sends then.
            instance.forget_pre_renders(when.at, values);
        }
        Ok(rendered)
    }

    /// Renders `input` into `output` for `instance` with the parameter
    /// `values` (one per parameter, the input layer left out); `others` are
    /// the other layers (whose: 0 the effect's own at the other times the
    /// plug-in asks for, else a layer parameter's), `renders` the layer
    /// renders it asks for, `comp` its comp's layers. `output`'s origin is
    /// where it sits in the input's pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        instance: &mut Instance,
        when: &When,
        values: &[ParamValue],
        input: &mut World<'_>,
        others: &mut [(u32, LayerTime, World<'_>)],
        renders: &mut [(LayerRender, World<'_>)],
        comp: &[CompLayer],
        context: &FrameContext,
        output: &mut World<'_>,
    ) -> Result<(), Error> {
        let world_rect = |w: &World<'_>| Rect {
            left: w.origin[0],
            top: w.origin[1],
            right: w.origin[0] + w.width as i32,
            bottom: w.origin[1] + w.height as i32,
        };
        let kept = instance.take_pre_render(&PreRenderKey {
            when: *when,
            values: values.to_vec(),
            context: context.silent(),
            input: world_rect(input),
            request: when.request(Some(world_rect(output))).unwrap(),
            depth: input.depth,
            comp: comp.to_vec(),
        });
        let mut call = self.frame_call(
            instance, *when, values, input, others, renders, comp, context, output,
        )?;
        if let Some(frame) = call.frame.as_mut() {
            frame.rendering = true;
        }
        let call = &raw mut call;
        let mut in_data = self.frame_in_data(call, *when);
        // SAFETY: the frame was set above; `call` outlives every command.
        let frame = unsafe { (*call).frame.as_mut().unwrap() as *mut FrameCall };
        let rendered = if self.smart() {
            // AE's GPU worlds are 32-bit float: only float frames.
            let gpu = (input.depth == Depth::Float).then(|| self.gpu()).flatten();
            match self.smart_render(&mut in_data, frame, input.depth, gpu, kept) {
                Err(e) if gpu.is_some() => {
                    eprintln!("bae-aex-runner: the GPU render failed ({e}); rendering on the CPU");
                    // SAFETY: `frame` is the live call's frame.
                    unsafe { (*frame).checkouts.clear() };
                    self.smart_render(&mut in_data, frame, input.depth, None, None)
                }
                rendered => rendered,
            }
        } else {
            if let Some(kept) = kept {
                delete_pre_render(&kept.output);
            }
            self.render_frame(&mut in_data, frame)
        };
        if trace::on() {
            // SAFETY: `frame` is the live call's frame.
            let f = unsafe { &*frame };
            trace!(
                "frame input: {} {}",
                trace::world(&raw const f.input),
                trace::pixels(&raw const f.input)
            );
            trace!(
                "frame output: {} {}",
                trace::world(&raw const f.output),
                trace::pixels(&raw const f.output)
            );
        }
        // SAFETY: `frame` is the live call's frame.
        let (read, late, sounds) = unsafe {
            instance.asked_values = (*frame).take_asked_values();
            instance.asked_moments = std::mem::take(&mut (*frame).moments_wanted);
            let sounds = std::mem::take(&mut (*frame).sounds_wanted);
            let sent = (*frame).sounds.iter().zip(&(*frame).heard);
            instance.unheard = sent.filter(|s| !s.1).map(|s| s.0.ask).collect();
            // (Those of the frame before go now.)
            instance.handed = std::mem::take(&mut (*frame).handed);
            (std::mem::take(&mut (*frame).read), (*frame).late, sounds)
        };
        // SAFETY: as above.
        let (renders, unsent) = unsafe {
            let read = std::mem::take(&mut (*frame).renders_read);
            let read = read.iter().map(|r| ((r.layer, r.effects), r.time));
            (read.collect(), !(*frame).renders_wanted.is_empty())
        };
        let again = instance.times.drawn(when.at, read, late)
            | instance.renders.drawn(when.at, renders, unsent);
        let rendered = match rendered {
            // It drew without the layer, once more.
            Ok(()) if unsent && !again => Err(Error::Plugin {
                command: "SMART_RENDER",
                // SAFETY: the commands are over; `call` is live.
                code: unsupported(unsafe { &mut *call }, "a layer render BAE did not send"),
                message: String::new(),
            }),
            rendered => rendered,
        };
        let ended = match self.end_frame(call, rendered) {
            _ if again => Err(Error::NeedsTimes),
            Err(Error::NeedsLayers(what)) => Err(Error::NeedsLayers(what)),
            // It drew with silence.
            _ if !sounds.is_empty() => Err(Error::NeedsSounds(sounds)),
            ended => ended,
        };
        if late && !again {
            crate::gaps::as_now("a layer");
        }
        if matches!(
            ended,
            Err(Error::NeedsTimes | Error::NeedsLayers(_) | Error::NeedsSounds(_))
        ) {
            // What was said of this frame before is without them.
            instance.forget_pre_renders(when.at, values);
            instance.missed += 1;
        } else if !(instance.asked_values.is_empty() && instance.asked_moments.is_empty()) {
            instance.missed += 1;
        }
        ended
    }

    /// Whether the picture goes by the time itself, asked of a plug-in that says so by its
    /// parameters (QUERY_DYNAMIC_FLAGS). It finds what it said when it was set up, and
    /// what it leaves is so (AE 26.2.1).
    fn varies_now(&self, in_data: &mut ae::PF_InData) -> Option<bool> {
        if !self.caps().query_dynamic_flags {
            return None;
        }
        let varies = (ae::PF_OutFlag_NON_PARAM_VARY | ae::PF_OutFlag_WIDE_TIME_INPUT) as u32;
        let may =
            varies | (ae::PF_OutFlag_PIX_INDEPENDENT | ae::PF_OutFlag_I_USE_SHUTTER_ANGLE) as u32;
        let may2 = (ae::PF_OutFlag2_I_USE_3D_CAMERA
            | ae::PF_OutFlag2_I_USE_3D_LIGHTS
            | ae::PF_OutFlag2_DOESNT_NEED_EMPTY_PIXELS
            | ae::PF_OutFlag2_REVEALS_ZERO_ALPHA
            | ae::PF_OutFlag2_DEPENDS_ON_UNREFERENCED_MASKS
            | ae::PF_OutFlag2_OUTPUT_IS_WATERMARKED) as u32;
        // SAFETY: all-zero is a valid PF_OutData.
        let mut out: ae::PF_OutData = unsafe { std::mem::zeroed() };
        out.out_flags = (self.out_flags & may) as _;
        out.out_flags2 = (self.out_flags2 & may2) as _;
        let none = std::ptr::null_mut();
        let said = self.run_with(
            ae::PF_Cmd_QUERY_DYNAMIC_FLAGS as u32,
            "QUERY_DYNAMIC_FLAGS",
            in_data,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            none,
            out,
        );
        Some(said.ok()?.out_flags as u32 & varies != 0)
    }

    /// Whether a plug-in without SmartFX may say at FRAME_SETUP that its picture is
    /// larger or smaller than its input.
    fn sizes(&self) -> bool {
        let flags = ae::PF_OutFlag_I_EXPAND_BUFFER | ae::PF_OutFlag_I_SHRINK_BUFFER;
        self.out_flags & flags as u32 != 0
    }

    /// A command of a non-SmartFX render, with the frame's definitions and output.
    /// Its worlds begin at (0, 0), the input is all of the layer with what masks leave as
    /// its extent; at FRAME_SETUP and FRAME_SETDOWN they have no pixels. (AE 26.2.1.)
    fn frame_command(
        &self,
        cmd: u32,
        name: &'static str,
        in_data: &mut ae::PF_InData,
        frame: *mut FrameCall,
    ) -> Result<ae::PF_OutData, Error> {
        // SAFETY: `frame` is the live call's frame.
        let frame = unsafe { &mut *frame };
        // SAFETY: all-zero is a valid PF_OutData, and a valid world.
        let (mut out, nothing): (ae::PF_OutData, ae::PF_EffectWorld) =
            unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        let (input, output) = (frame.input, frame.output);
        let whole = frame.whole_rect();
        let mut shown = frame.whole_input().unwrap_or(input);
        shown.extent_hint = ae::PF_UnionableRect {
            left: input.origin_x - whole.left,
            top: input.origin_y - whole.top,
            right: input.origin_x - whole.left + input.width,
            bottom: input.origin_y - whole.top + input.height,
        };
        let mut drawn = output;
        // In the input's pixels, as the hint of what there is to draw.
        let (x, y) = (-in_data.output_origin_x, -in_data.output_origin_y);
        drawn.extent_hint = ae::PF_UnionableRect {
            left: x,
            top: y,
            right: x + drawn.width,
            bottom: y + drawn.height,
        };
        if cmd != ae::PF_Cmd_RENDER as u32 {
            (shown.data, shown.rowbytes) = (std::ptr::null_mut(), 0);
            drawn = nothing;
        }
        if cmd == ae::PF_Cmd_FRAME_SETUP as u32 {
            // A picture as large as its input, unless it says otherwise.
            (out.width, out.height) = (shown.width, shown.height);
            drawn.extent_hint = lrect(shown.width, shown.height);
        }
        for world in [&mut shown, &mut drawn] {
            (world.origin_x, world.origin_y) = (0, 0);
        }
        frame.defs[0].u.ld = shown;
        frame.output = drawn;
        let mut list: Vec<*mut ae::PF_ParamDef> = (frame.defs.iter_mut())
            .map(|d| d as *mut _)
            .chain([std::ptr::null_mut()])
            .collect();
        let to = &raw mut frame.output;
        let ran = self.run_with(
            cmd,
            name,
            in_data,
            list.as_mut_ptr(),
            to,
            std::ptr::null_mut(),
            out,
        );
        frame.defs[0].u.ld = input;
        frame.output = output;
        ran
    }

    /// FRAME_SETUP: where the picture is that the plug-in will make, in its input's
    /// pixels.
    fn frame_setup(
        &self,
        in_data: &mut ae::PF_InData,
        frame: *mut FrameCall,
    ) -> Result<ae::PF_LRect, Error> {
        let setup =
            self.frame_command(ae::PF_Cmd_FRAME_SETUP as u32, "FRAME_SETUP", in_data, frame)?;
        in_data.frame_data = setup.frame_data;
        // SAFETY: `frame` is the live call's frame.
        let input = unsafe { (*frame).whole_rect() };
        if !self.sizes() || setup.width <= 0 || setup.height <= 0 {
            return Ok(input);
        }
        // Where its input's corner is in its picture.
        let corner = setup.origin;
        let place = |from: i32, by: i32, size: i32| {
            let start = from.checked_sub(by)?;
            (size <= MOST_SIDE).then_some((start, start.checked_add(size)?))
        };
        let (Some((left, right)), Some((top, bottom))) = (
            place(input.left, corner.h, setup.width),
            place(input.top, corner.v, setup.height),
        ) else {
            return Err(Error::Plugin {
                command: "FRAME_SETUP",
                code: ae::PF_Err_OUT_OF_MEMORY as ae::PF_Err,
                message: format!(
                    "it asked for a picture of {} x {} at {}, {}",
                    setup.width, setup.height, corner.h, corner.v
                ),
            });
        };
        (in_data.output_origin_x, in_data.output_origin_y) = (corner.h, corner.v);
        Ok(ae::PF_LRect {
            left,
            top,
            right,
            bottom,
        })
    }

    fn frame_setdown(
        &self,
        in_data: &mut ae::PF_InData,
        frame: *mut FrameCall,
    ) -> Result<(), Error> {
        let cmd = ae::PF_Cmd_FRAME_SETDOWN as u32;
        (in_data.output_origin_x, in_data.output_origin_y) = (0, 0);
        self.frame_command(cmd, "FRAME_SETDOWN", in_data, frame)
            .map(drop)
    }

    /// A non-SmartFX render: FRAME_SETUP, RENDER, FRAME_SETDOWN.
    fn render_frame(
        &self,
        in_data: &mut ae::PF_InData,
        frame: *mut FrameCall,
    ) -> Result<(), Error> {
        let made = self.frame_setup(in_data, frame)?;
        let render = drawn_at(frame, made, || {
            // What there is of both pictures; the other commands have none (AE
            // 26.2.1).
            // SAFETY: `frame` is the live call's frame.
            let (input, output, whole) =
                unsafe { (&(*frame).input, &(*frame).output, (*frame).whole_rect()) };
            let (left, top) = (input.origin_x - whole.left, input.origin_y - whole.top);
            // In the input's pixels: its corner may lie outside of the output.
            let (x, y) = (-in_data.output_origin_x, -in_data.output_origin_y);
            let (across, down) = (x + output.width, y + output.height);
            in_data.extent_hint = ae::PF_Rect {
                left: left.max(x).min(across),
                top: top.max(y).min(down),
                right: (left + input.width).max(x).min(across),
                bottom: (top + input.height).max(y).min(down),
            };
            self.frame_command(ae::PF_Cmd_RENDER as u32, "RENDER", in_data, frame)
                .map(drop)
        });
        in_data.extent_hint = lrect(0, 0);
        self.frame_setdown(in_data, frame)?;
        render
    }

    /// SMART_PRE_RENDER for `rect`: what the plug-in will render, with its
    /// pre-render data (the caller deletes it with [`delete_pre_render`]).
    fn pre_render(
        &self,
        in_data: &mut ae::PF_InData,
        rect: ae::PF_LRect,
        depth: Depth,
        gpu: Option<&GpuSetup>,
    ) -> Result<ae::PF_PreRenderOutput, Error> {
        let mut input = ae::PF_PreRenderInput {
            output_request: request(rect),
            bitdepth: bitdepth(depth),
            gpu_data: gpu.map_or(std::ptr::null(), |g| g.data as *const c_void),
            what_gpu: gpu.map_or(ae::PF_GPU_Framework_NONE as _, |g| g.framework),
            device_index: gpu.map_or(NO_DEVICE, |_| 0),
        };
        // SAFETY: all-zero is a valid PF_PreRenderOutput.
        let mut output: ae::PF_PreRenderOutput = unsafe { std::mem::zeroed() };
        let mut callbacks = ae::PF_PreRenderCallbacks {
            checkout_layer: Some(checkout_layer),
            GuidMixInPtr: Some(match self.caps().mix_guid_dependencies {
                true => guid_mix_in,
                // (AE: only for those that said they would.)
                false => guid_mix_in_undeclared,
            }),
        };
        // SAFETY: two functions.
        callbacks = unsafe {
            crate::spy::callbacks("extra.cb", &callbacks, &["checkout_layer", "GuidMixInPtr"])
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
        trace!(
            "pre-rendered: result={:?} max={:?} flags={:#x} solid={} pre_render_data={:?} deleted by={}",
            [
                output.result_rect.left,
                output.result_rect.top,
                output.result_rect.right,
                output.result_rect.bottom
            ],
            [
                output.max_result_rect.left,
                output.max_result_rect.top,
                output.max_result_rect.right,
                output.max_result_rect.bottom
            ],
            output.flags,
            output.solid,
            output.pre_render_data,
            output.delete_pre_render_data_func.is_some()
        );
        Ok(output)
    }

    /// A SmartFX render of the output world's rect: SMART_PRE_RENDER (or
    /// the `kept` one asked the same on the CPU), the input layer checked
    /// out whole, SMART_RENDER of the part the plug-in said it renders; the
    /// rest of the output is transparent.
    fn smart_render(
        &self,
        in_data: &mut ae::PF_InData,
        frame: *mut FrameCall,
        depth: Depth,
        gpu: Option<&GpuSetup>,
        kept: Option<LastPreRender>,
    ) -> Result<(), Error> {
        // SAFETY: `frame` is the live call's frame.
        let wanted = unsafe { (*frame).when.request(Some(rect(&(*frame).output))) };
        let wanted = wanted.map_or(lrect(0, 0), |r| ae::PF_LRect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        });
        let pre = match kept {
            Some(LastPreRender {
                output,
                checkouts: Some(checkouts),
                ..
            }) if gpu.is_none() => {
                // SAFETY: `frame` is the live call's frame.
                unsafe { (*frame).checkouts = checkouts };
                output
            }
            kept => {
                if let Some(kept) = kept {
                    delete_pre_render(&kept.output);
                }
                self.pre_render(in_data, wanted, depth, gpu)?
            }
        };
        // It renders on the GPU when it says it can.
        let gpu = gpu
            .filter(|_| pre.flags as u32 & ae::PF_RenderOutputFlag_GPU_RENDER_POSSIBLE as u32 != 0);
        let result = rendered_rect(&pre, wanted);
        let rendered = drawn_at(frame, result, || {
            self.run_smart_render(in_data, frame, &pre, wanted, depth, gpu)
        });
        // The plug-in deletes it between commands: what it asks then is of
        // this frame's call.
        let outer = now_running(resolve(in_data.effect_ref));
        delete_pre_render(&pre);
        now_running(outer);
        rendered
    }

    /// SMART_RENDER (or SMART_RENDER_GPU) after `pre`, into the frame's output.
    fn run_smart_render(
        &self,
        in_data: &mut ae::PF_InData,
        frame: *mut FrameCall,
        pre: &ae::PF_PreRenderOutput,
        wanted: ae::PF_LRect,
        depth: Depth,
        gpu: Option<&GpuSetup>,
    ) -> Result<(), Error> {
        let mut smart_input = ae::PF_SmartRenderInput {
            output_request: request(wanted),
            bitdepth: bitdepth(depth),
            pre_render_data: pre.pre_render_data,
            gpu_data: std::ptr::null(),
            what_gpu: ae::PF_GPU_Framework_NONE as _,
            device_index: NO_DEVICE,
        };
        let mut callbacks = ae::PF_SmartRenderCallbacks {
            checkout_layer_pixels: Some(checkout_layer_pixels),
            checkin_layer_pixels: Some(checkin_layer_pixels),
            checkout_output: Some(checkout_output),
        };
        // SAFETY: three functions.
        callbacks = unsafe {
            let names = [
                "checkout_layer_pixels",
                "checkin_layer_pixels",
                "checkout_output",
            ];
            crate::spy::callbacks("extra.cb", &callbacks, &names)
        };
        let mut extra = ae::PF_SmartRenderExtra {
            input: &mut smart_input,
            cb: &mut callbacks,
        };
        match gpu {
            // SAFETY: `frame` is the live call's frame.
            Some(setup) => unsafe { self.render_on_gpu(in_data, frame, &mut extra, setup) },
            None => self
                .run(
                    ae::PF_Cmd_SMART_RENDER as u32,
                    "SMART_RENDER",
                    in_data,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    (&raw mut extra).cast(),
                )
                .map(drop),
        }
    }

    /// The plug-in's GPU, set up on first use (GPU_DEVICE_SETUP): only
    /// when GPUs are on, the plug-in renders on one, and it takes the
    /// runner's device.
    fn gpu(&self) -> Option<&GpuSetup> {
        self.gpu
            .get_or_init(|| {
                if !crate::gpu::enabled()
                    || self.out_flags2 & ae::PF_OutFlag2_SUPPORTS_GPU_RENDER_F32 as u32 == 0
                {
                    return None;
                }
                let device = crate::gpu::device()?;
                let framework = device.framework();
                let mut input = ae::PF_GPUDeviceSetupInput {
                    what_gpu: framework,
                    device_index: 0,
                };
                let mut output = ae::PF_GPUDeviceSetupOutput {
                    gpu_data: std::ptr::null_mut(),
                };
                let mut extra = ae::PF_GPUDeviceSetupExtra {
                    input: &mut input,
                    output: &mut output,
                };
                let mut call = Call::default();
                let mut in_data = self.in_data(&mut call);
                match self.run(
                    ae::PF_Cmd_GPU_DEVICE_SETUP as u32,
                    "GPU_DEVICE_SETUP",
                    &mut in_data,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    (&raw mut extra).cast(),
                ) {
                    Ok(out)
                        if out.out_flags2 as u32
                            & ae::PF_OutFlag2_SUPPORTS_GPU_RENDER_F32 as u32
                            != 0 =>
                    {
                        eprintln!(
                            "bae-aex-runner: {} renders on the GPU ({})",
                            self.descriptor.name,
                            crate::gpu::framework_name(framework)
                        );
                        Some(GpuSetup {
                            data: output.gpu_data as usize,
                            framework,
                        })
                    }
                    Ok(_) => {
                        eprintln!("bae-aex-runner: the plug-in does not render on this GPU");
                        None
                    }
                    Err(e) => {
                        eprintln!("bae-aex-runner: {e}");
                        None
                    }
                }
            })
            .as_ref()
    }

    /// SMART_RENDER_GPU: the frame's worlds as GPU worlds (BGRA float)
    /// while it runs, the output read back into the frame's own.
    ///
    /// # Safety
    /// `frame` is the live call's frame, its worlds float.
    unsafe fn render_on_gpu(
        &self,
        in_data: &mut ae::PF_InData,
        frame: *mut FrameCall,
        extra: &mut ae::PF_SmartRenderExtra,
        setup: &GpuSetup,
    ) -> Result<(), Error> {
        let gpu_error = |e: String| Error::Plugin {
            command: "SMART_RENDER_GPU",
            code: ae::PF_Err_INTERNAL_STRUCT_DAMAGED as i32,
            message: e,
        };
        let device = crate::gpu::device().ok_or_else(|| gpu_error("no GPU".into()))?;
        // SAFETY: as the caller accepts.
        let frame = unsafe { &mut *frame };
        let mut made: Vec<ae::PF_EffectWorld> = Vec::new();
        let mut upload =
            |cpu: &ae::PF_EffectWorld, copy: bool| -> Result<ae::PF_EffectWorld, String> {
                let mut w = crate::gpu::new_world(device, cpu.width, cpu.height, !copy)?;
                w.origin_x = cpu.origin_x;
                w.origin_y = cpu.origin_y;
                made.push(w);
                if copy {
                    // SAFETY: a float CPU world.
                    device.write(w.data.cast(), &unsafe { to_bgra(cpu) })?;
                }
                Ok(w)
            };
        let cpu_input = frame.input;
        let cpu_output = frame.output;
        let cpu_others: Vec<ae::PF_EffectWorld> = frame.others.iter().map(|o| o.2).collect();
        let swapped = (|| -> Result<(), String> {
            // Of the layers it asked a part of, only that.
            for of in frame.checkouts.clone() {
                if let (Some(rect), Some(whole)) = (frame.part_of(&of), frame.checked_out(of.1)) {
                    let gpu = upload(&Part::of(whole, rect).0, true)?;
                    frame.parts.push((of.0, Part(Box::new(gpu))));
                }
            }
            let of_input = || frame.checkouts.iter().filter(|c| c.1 == Checkout::Input);
            if of_input().next().is_none() || of_input().any(|c| frame.part_of(c).is_none()) {
                frame.input = upload(&cpu_input, true)?;
            }
            // One copy of those that are the same pixels ([`FrameContext::same`]).
            let mut there = std::collections::HashMap::new();
            for (o, cpu) in frame.others.iter_mut().zip(&cpu_others) {
                if cpu.width > 0 {
                    o.2 = match there.get(&cpu.data) {
                        Some(world) => *world,
                        None => *there.entry(cpu.data).or_insert(upload(cpu, true)?),
                    };
                }
            }
            frame.output = upload(&cpu_output, false)?;
            Ok(())
        })();
        let gpu_output = frame.output;
        let result = match swapped {
            Ok(()) => {
                // SAFETY: the extra's input is the smart render's.
                unsafe {
                    (*extra.input).gpu_data = setup.data as *const c_void;
                    (*extra.input).what_gpu = setup.framework;
                    (*extra.input).device_index = 0;
                }
                self.run(
                    ae::PF_Cmd_SMART_RENDER_GPU as u32,
                    "SMART_RENDER_GPU",
                    in_data,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    (extra as *mut ae::PF_SmartRenderExtra).cast(),
                )
                .and_then(|_| {
                    let mut bytes =
                        vec![0u8; gpu_output.rowbytes as usize * gpu_output.height.max(0) as usize];
                    device
                        .read(gpu_output.data.cast(), &mut bytes)
                        .map_err(gpu_error)?;
                    // SAFETY: the frame's float output world.
                    unsafe { from_bgra(&bytes, &cpu_output) };
                    Ok(())
                })
            }
            Err(e) => Err(gpu_error(e)),
        };
        frame.parts.clear();
        frame.input = cpu_input;
        frame.output = cpu_output;
        for (o, cpu) in frame.others.iter_mut().zip(cpu_others) {
            o.2 = cpu;
        }
        for w in made {
            device.free(w.data.cast());
        }
        result
    }

    /// `instance` is no longer used (its sequence setdown).
    pub fn forget(&self, instance: Instance) {
        for kept in &instance.pre_renders {
            delete_pre_render(&kept.output);
        }
        let first = Some(instance.first).filter(|first| !first.is_null());
        for sequence in std::iter::once(instance.sequence).chain(first) {
            self.set_down(sequence);
        }
    }

    /// SEQUENCE_SETDOWN of `sequence`.
    fn set_down(&self, sequence: ae::PF_Handle) {
        let mut call = Call::default();
        let mut in_data = self.in_data(&mut call);
        no_layer(&mut in_data);
        in_data.sequence_data = sequence;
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
        if !self.set_up {
            // It has no global data, which its setdown may use all the same
            // (Cineware crashed).
            return;
        }
        if let Some(Some(setup)) = self.gpu.get() {
            let mut input = ae::PF_GPUDeviceSetdownInput {
                gpu_data: setup.data as *mut c_void,
                what_gpu: setup.framework,
                device_index: 0,
            };
            let mut extra = ae::PF_GPUDeviceSetdownExtra { input: &mut input };
            let mut call = Call::default();
            let mut in_data = self.in_data(&mut call);
            let _ = self.run(
                ae::PF_Cmd_GPU_DEVICE_SETDOWN as u32,
                "GPU_DEVICE_SETDOWN",
                &mut in_data,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                (&raw mut extra).cast(),
            );
        }
        let _ = self.command(
            ae::PF_Cmd_GLOBAL_SETDOWN as u32,
            "GLOBAL_SETDOWN",
            &mut Call::default(),
        );
    }
}

pub(crate) fn c_text(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    text(&bytes)
}

/// A plug-in's text: UTF-8, or else (on Windows) the system's ANSI code
/// page, which AE reads plug-ins' strings in (GBK on Chinese Windows).
fn text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => from_platform_text(bytes),
    }
}

/// Text in the platform's encoding (AEGP's `platform_encodingB`): the
/// system's ANSI code page on Windows, UTF-8 on macOS.
pub(crate) fn from_platform_text(bytes: &[u8]) -> String {
    decoded(bytes, CP_ACP)
}

/// `text` in the platform's encoding (see [`from_platform_text`]).
pub(crate) fn to_platform_text(text: &str) -> Vec<u8> {
    encoded(text, CP_ACP)
}

/// As much of `text` in the platform's encoding as goes into `room` bytes with its NUL: no part
/// of a character.
pub(crate) fn platform_text_in(text: &str, room: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    for c in text.chars() {
        let c = to_platform_text(c.encode_utf8(&mut [0; 4]));
        if bytes.len() + c.len() >= room {
            break;
        }
        bytes.extend(c);
    }
    bytes.push(0);
    bytes
}

/// The system's ANSI code page on Windows.
const CP_ACP: u32 = 0;

/// `text` in a code page of Windows'; elsewhere in UTF-8.
fn encoded(text: &str, code_page: u32) -> Vec<u8> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn WideCharToMultiByte(
                code_page: u32,
                flags: u32,
                wide: *const u16,
                wide_len: i32,
                text: *mut u8,
                len: i32,
                default: *const u8,
                used_default: *mut i32,
            ) -> i32;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let wide_len = wide.len() as i32;
        let none = std::ptr::null_mut();
        // SAFETY: `wide` holds `wide_len` units; a null buffer asks for the
        // length.
        let len = unsafe {
            WideCharToMultiByte(
                code_page,
                0,
                wide.as_ptr(),
                wide_len,
                none,
                0,
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        };
        let mut out = vec![0u8; len.max(0) as usize];
        // SAFETY: `out` holds `len` bytes.
        let got = unsafe {
            WideCharToMultiByte(
                code_page,
                0,
                wide.as_ptr(),
                wide_len,
                out.as_mut_ptr(),
                len,
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        };
        out.truncate(got.max(0) as usize);
        out
    }
    #[cfg(not(windows))]
    {
        let _ = code_page;
        text.as_bytes().to_vec()
    }
}

/// `bytes` in a code page of Windows'; elsewhere in UTF-8.
fn decoded(bytes: &[u8], code_page: u32) -> String {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn MultiByteToWideChar(
                code_page: u32,
                flags: u32,
                text: *const u8,
                len: i32,
                wide: *mut u16,
                wide_len: i32,
            ) -> i32;
        }
        let (text, len, none) = (bytes.as_ptr(), bytes.len() as i32, std::ptr::null_mut());
        // SAFETY: `bytes` holds `len` bytes; a null buffer asks for the length.
        let wide_len = unsafe { MultiByteToWideChar(code_page, 0, text, len, none, 0) };
        let mut wide = vec![0u16; wide_len.max(0) as usize];
        // SAFETY: `wide` holds `wide_len` units.
        let got =
            unsafe { MultiByteToWideChar(code_page, 0, text, len, wide.as_mut_ptr(), wide_len) };
        String::from_utf16_lossy(&wide[..got.max(0) as usize])
    }
    #[cfg(not(windows))]
    {
        let _ = code_page;
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Pixels the plug-in reads or writes: rows of ARGB (`u8`, or `u16` in AE's
/// 0–32768 range), each of an even share of `pixels`.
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
        match self.pixels.len() / self.height.max(1) as usize {
            // (Only its size is known.)
            0 => self.depth.row_bytes(self.width) as i32,
            row => row as i32,
        }
    }

    pub(crate) fn layer(&mut self) -> ae::PF_LayerDef {
        // SAFETY: all-zero is a valid PF_LayerDef.
        let mut l: ae::PF_LayerDef = unsafe { std::mem::zeroed() };
        let format = match self.depth {
            Depth::Eight => ARGB32,
            Depth::Sixteen => ARGB64,
            Depth::Float => ARGB128,
        };
        l.world_flags = world_flags(format);
        l.reserved_long1 = format as _;
        // (Only its place is known yet: no pixels.)
        if !self.pixels.is_empty() {
            l.data = self.pixels.as_mut_ptr().cast();
        }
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
    /// BAE's id for this use of the effect.
    pub(crate) id: u64,
    sequence: ae::PF_Handle,
    /// What SEQUENCE_SETUP made, when `sequence` was unpacked from a copy of it
    /// ([`Module::render_instance`]): both are set down.
    first: ae::PF_Handle,
    /// It is only rendered: the user works with another.
    render_only: bool,
    /// The layer it was set up on.
    made_on: (When, [i32; 2]),
    /// The [`Kept::id`] of what it was set up with.
    pub kept: u64,
    /// Its last SMART_PRE_RENDERs, newest last, answering one asked with
    /// the same inputs: AE pre-renders a frame once, where BAE asks for its
    /// bounds, the layers it needs (over the whole layer) and then renders it.
    pre_renders: Vec<LastPreRender>,
    /// [`Self::take_asked_values`].
    asked_values: Vec<f64>,
    /// [`Self::take_moments`].
    asked_moments: Vec<f64>,
    /// [`Self::take_unheard`].
    unheard: Vec<SoundAsk>,
    /// Sounds the last frame did not give back.
    handed: Vec<sound::Given>,
    /// The layers at other times it reads when it draws.
    times: times::TimesRead,
    /// The layers it has rendered when it draws: which, and how many of its effects.
    renders: times::TimesRead<(u32, u32)>,
    /// How many frames it drew without something it asked for. What a plug-in keeps of
    /// such a frame it keeps under the states it was told
    /// ([`crate::param_utils`]): no later frame has the same.
    missed: u32,
}

/// Pre-renders an instance keeps.
const KEPT_PRE_RENDERS: usize = 4;

impl Instance {
    /// Keeps `last` (letting the plug-in delete the oldest it replaces).
    /// [`PreRendered::values_at`] of the last frame rendered.
    pub fn take_asked_values(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.asked_values)
    }

    /// [`PreRendered::moments_at`] of the last frame rendered.
    pub fn take_moments(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.asked_moments)
    }

    /// The sounds of the last frame rendered that it did not ask for.
    pub fn take_unheard(&mut self) -> Vec<SoundAsk> {
        std::mem::take(&mut self.unheard)
    }

    fn keep_pre_render(&mut self, last: LastPreRender) {
        if self.pre_renders.len() == KEPT_PRE_RENDERS {
            delete_pre_render(&self.pre_renders.remove(0).output);
        }
        self.pre_renders.push(last);
    }

    /// The kept pre-render a render with `key` may use as is.
    /// Lets go of what was said of the frame `at` with `values`.
    fn forget_pre_renders(&mut self, at: FrameTime, values: &[ParamValue]) {
        self.pre_renders.retain(|p| {
            let other = p.key.when.at != at || p.key.values != values;
            if !other {
                delete_pre_render(&p.output);
            }
            other
        });
    }

    fn take_pre_render(&mut self, key: &PreRenderKey) -> Option<LastPreRender> {
        let i = self
            .pre_renders
            .iter()
            .rposition(|p| p.checkouts.is_some() && p.key == *key)?;
        Some(self.pre_renders.remove(i))
    }
}

/// A SMART_PRE_RENDER kept by its instance.
struct LastPreRender {
    key: PreRenderKey,
    rendered: PreRendered,
    /// Its output, with the plug-in's pre-render data (deleted when it is
    /// replaced, used or forgotten).
    output: ae::PF_PreRenderOutput,
    /// Its checkouts, when they were all of the input now: no other time,
    /// layer or layer render, which a render has and a bounds call has
    /// not. Only then may a render use it.
    checkouts: Option<Vec<LayerCheckout>>,
}

/// Everything a SMART_PRE_RENDER is asked with.
#[derive(PartialEq)]
struct PreRenderKey {
    when: When,
    values: Vec<ParamValue>,
    context: FrameContext,
    input: Rect,
    request: Rect,
    depth: Depth,
    comp: Vec<CompLayer>,
}

fn fixed(v: f64) -> ae::PF_Fixed {
    (v * 65536.0).round() as ae::PF_Fixed
}

#[inline]
pub(crate) fn unfixed(v: ae::PF_Fixed) -> f64 {
    f64::from(v) / 65536.0
}

/// Puts `value` into a parameter definition.
pub(crate) fn set_value(def: &mut ae::PF_ParamDef, value: &ParamValue) {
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
                let rgba = c.map(|v| v as f32);
                def.u.cd.value = color_bytes(rgba);
                keep_float_color(def, rgba);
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
            // The id the PF Path suites know the mask by.
            ParamValue::Mask(id) if t == ae::PF_Param_PATH => def.u.path_d.path_id = *id as _,
            _ => {}
        }
    }
}

/// A colour's 8-bit value.
fn color_bytes([r, g, b, a]: [f32; 4]) -> ae::PF_Pixel {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    ae::PF_Pixel {
        alpha: byte(a),
        red: byte(r),
        green: byte(g),
        blue: byte(b),
    }
}

/// Where a colour definition keeps its full value (RGBA, `f32`): the union
/// bytes after its 8-bit value and default, which a colour definition does
/// not use. Copies of the definition carry it.
const FLOAT_COLOR_AT: usize =
    std::mem::offset_of!(ae::PF_ParamDef, u) + std::mem::size_of::<ae::PF_ColorDef>();
const _: () = assert!(
    std::mem::size_of::<ae::PF_ParamDefUnion>() >= std::mem::size_of::<ae::PF_ColorDef>() + 16
);

fn keep_float_color(def: &mut ae::PF_ParamDef, rgba: [f32; 4]) {
    // SAFETY: the 16 bytes at FLOAT_COLOR_AT are inside the definition's
    // union (asserted above).
    unsafe {
        (&raw mut *def)
            .cast::<u8>()
            .add(FLOAT_COLOR_AT)
            .cast::<[f32; 4]>()
            .write_unaligned(rgba);
    }
}

/// A colour definition's value at full precision: the value BAE gave while
/// it is still the 8-bit value's colour, the 8-bit value once the plug-in
/// changed it (or made the definition itself).
pub(crate) fn float_color(def: &ae::PF_ParamDef) -> ae::PF_PixelFloat {
    // SAFETY: as in `keep_float_color`; a colour definition's member is
    // `cd`.
    let (kept, value) = unsafe {
        (
            (&raw const *def)
                .cast::<u8>()
                .add(FLOAT_COLOR_AT)
                .cast::<[f32; 4]>()
                .read_unaligned(),
            def.u.cd.value,
        )
    };
    let same = |a: ae::PF_Pixel, b: ae::PF_Pixel| {
        (a.alpha, a.red, a.green, a.blue) == (b.alpha, b.red, b.green, b.blue)
    };
    let [red, green, blue, alpha] = if same(color_bytes(kept), value) {
        kept
    } else {
        [value.red, value.green, value.blue, value.alpha].map(|v| f32::from(v) / 255.0)
    };
    ae::PF_PixelFloat {
        alpha,
        red,
        green,
        blue,
    }
}

pub(crate) fn c_str(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: plug-ins give NUL-terminated strings.
    text(unsafe { CStr::from_ptr(p) }.to_bytes())
}

/// Gives every parameter an id of its own. A plug-in can give an id twice
/// (Deep Glow 2 does, three times): the first parameter keeps it, the next one
/// has 1000 more in AE's projects (AE 26.2.1). What AE does with a third, or
/// where that id is taken, is not known; they get the next free thousand.
fn tell_apart(params: &mut [ParamDescriptor]) {
    let own: std::collections::HashSet<_> = params.iter().map(|d| d.disk_id).collect();
    let mut used = std::collections::HashSet::new();
    // BAE up to 0.2.1 numbered them on from the largest id.
    let mut former = own.iter().map(|d| d.0).filter(|&k| k < 1 << 30).max();
    for d in params {
        if used.insert(d.disk_id) {
            continue;
        }
        let given = d.disk_id.0;
        let mut id = given.wrapping_add(1000);
        while own.contains(&DiskId(id)) || !used.insert(DiskId(id)) {
            id = id.wrapping_add(1000);
        }
        former = former.map(|k| k + 1).or(Some(1));
        d.former_id = former.map(DiskId);
        d.disk_id = DiskId(id);
    }
}

/// A definition as commands get it (AE 26.2.1): nothing changed so far, where its id
/// was, and what AE makes of its flags.
fn as_given(def: &ae::PF_ParamDef) -> ae::PF_ParamDef {
    let mut def = *def;
    def.uu.change_flags = 0;
    // Two flags have no name: a value of steps, and one with every value that stays.
    const STEPS: i32 = 0x800;
    const STAYS: i32 = 0x8 | ae::PF_ParamFlag_CANNOT_TIME_VARY as i32;
    def.flags |= match def.param_type {
        t if t == ae::PF_Param_CHECKBOX || t == ae::PF_Param_POPUP => STEPS,
        t if t == ae::PF_Param_BUTTON => STAYS | STEPS,
        t if [
            ae::PF_Param_LAYER,
            ae::PF_Param_PATH,
            ae::PF_Param_NO_DATA,
            ae::PF_Param_GROUP_START,
            ae::PF_Param_GROUP_END,
        ]
        .contains(&t) =>
        {
            STAYS
        }
        _ => 0,
    };
    if def.param_type == ae::PF_Param_GROUP_END {
        def.ui_flags |= ae::PF_PUI_NO_ECW_UI as i32;
    }
    def
}

/// `def` as `checkout_param` gives it (AE 26.2.1): only its kind and value where it is
/// a layer or a group, nothing where it has no value.
fn as_checked_out(def: &ae::PF_ParamDef) -> ae::PF_ParamDef {
    // SAFETY: all-zero is a valid PF_ParamDef.
    let mut out: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
    match def.param_type {
        t if t == ae::PF_Param_BUTTON || t == ae::PF_Param_NO_DATA => {}
        t if [
            ae::PF_Param_LAYER,
            ae::PF_Param_GROUP_START,
            ae::PF_Param_GROUP_END,
        ]
        .contains(&t) =>
        {
            (out.param_type, out.u) = (def.param_type, def.u);
        }
        _ => out = *def,
    }
    out
}

/// A slider's number as BAE is told it: one without end is the largest there is (some
/// plug-ins say so of a range with no limit), and what is not a number is 0. The
/// messages have neither.
fn number(v: f32) -> f64 {
    if v.is_nan() {
        return 0.0;
    }
    f64::from(v.clamp(f32::MIN, f32::MAX))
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
                valid: (number(u.fs_d.valid_min), number(u.fs_d.valid_max)),
                slider: (number(u.fs_d.slider_min), number(u.fs_d.slider_max)),
                default: number(u.fs_d.dephault),
                precision: u.fs_d.precision as u16,
                display: display(u.fs_d.display_flags),
                want_phase: u.fs_d.fs_flags as i32 & ae::PF_FSliderFlag_WANT_PHASE as i32 != 0,
                curve_tolerance: number(u.fs_d.curve_tolerance) as f32,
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
        // AE keeps a parameter's own id, negative ones too; one without
        // (0) goes by its index.
        disk_id: if id != 0 {
            DiskId::from_ae(id)
        } else {
            DiskId(index)
        },
        former_id: None,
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
pub(crate) mod tests {
    use super::*;

    /// The second parameter of an id has 1000 more, as in AE's projects, and
    /// says which id BAE gave it before; ids that nobody repeats stay, and so
    /// does one a parameter has of its own.
    #[test]
    fn a_slider_without_end_has_numbers() {
        assert_eq!(number(0.25), 0.25);
        assert_eq!(number(f32::INFINITY), f64::from(f32::MAX));
        assert_eq!(number(f32::NEG_INFINITY), f64::from(f32::MIN));
        assert_eq!(number(f32::NAN), 0.0);
    }

    #[test]
    fn a_repeated_id_is_told_apart_as_ae_does() {
        let numbered = |ids: &[u32]| {
            // SAFETY: an all-zero definition is a layer parameter.
            let def: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
            let given = ids.iter().zip(1..).map(|(&id, index)| ParamDescriptor {
                disk_id: DiskId(id),
                ..descriptor(index, &def)
            });
            let mut params: Vec<_> = given.collect();
            tell_apart(&mut params);
            let ids = |p: &ParamDescriptor| (p.disk_id.0, p.former_id.map(|d| d.0));
            params.iter().map(ids).collect::<Vec<_>>()
        };
        // Deep Glow 2's three.
        assert_eq!(
            numbered(&[36, 48, 107, 36, 159, 48, 107]),
            [
                (36, None),
                (48, None),
                (107, None),
                (1036, Some(160)),
                (159, None),
                (1048, Some(161)),
                (1107, Some(162))
            ]
        );
        assert_eq!(
            numbered(&[1, 2, u32::MAX - 5]).last(),
            Some(&(u32::MAX - 5, None))
        );
        assert_eq!(
            numbered(&[5, 5, 5, 1005]),
            [
                (5, None),
                (2005, Some(1006)),
                (3005, Some(1007)),
                (1005, None)
            ]
        );
    }

    /// A suite of `name` at `version`, as a plug-in acquires it.
    fn acquired(name: &[u8], version: u32) -> Option<*const c_void> {
        // (One it does not get is missed by whoever looks at the list.)
        let _alone = crate::gaps::alone();
        let mut suite = std::ptr::null();
        // SAFETY: a NUL-terminated name and an out pointer.
        let err = unsafe { acquire_suite(name.as_ptr().cast(), version as i32, &mut suite) };
        (err == ae::kSPNoError as ae::SPErr).then_some(suite)
    }

    /// An effect whose global setup asks for a suite there is not; it fails
    /// where `FAILS`. What it was told is in `TOLD`.
    static FAILS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static TOLD: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

    unsafe extern "C" fn movie(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        _: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        _: *mut c_void,
    ) -> ae::PF_Err {
        TOLD.lock().unwrap().push(cmd as u32);
        if cmd as u32 != ae::PF_Cmd_GLOBAL_SETUP as u32 {
            return 0;
        }
        let mut suite = std::ptr::null();
        // SAFETY: the host's basic suite, a NUL-terminated name and an out
        // pointer.
        let got = unsafe {
            (*(*in_data).pica_basicP).AcquireSuite.unwrap()(
                c"Combustion Basic Suite".as_ptr(),
                1,
                &mut suite,
            )
        };
        assert_eq!(got, SUITE_NOT_FOUND);
        if FAILS.load(Ordering::Relaxed) { 13 } else { 0 }
    }

    /// Only an effect whose global setup succeeded gets a global setdown
    /// (Cineware crashed in it); the error of one that failed names the suite
    /// it did not get.
    #[test]
    fn an_effect_that_did_not_start_is_not_set_down() {
        let _alone = crate::gaps::alone();
        let dir = std::env::temp_dir().join(format!("bae-aex-setup-{}", std::process::id()));
        let path = dir.join("Movie.plugin");
        bae_aex_host::testing::effect_bundle(&path, "Movie", "Movie", 1);
        let effect = || {
            let descriptor = read_plugin(&path).unwrap().effects[0].clone();
            #[cfg(unix)]
            let this = libloading::os::unix::Library::this();
            #[cfg(windows)]
            let this = libloading::os::windows::Library::this().unwrap();
            Module::set_up(movie, descriptor, this.into())
        };
        let told = || std::mem::take(&mut *TOLD.lock().unwrap());
        let [setup, params, setdown] = [
            ae::PF_Cmd_GLOBAL_SETUP as u32,
            ae::PF_Cmd_PARAMS_SETUP as u32,
            ae::PF_Cmd_GLOBAL_SETDOWN as u32,
        ];

        drop(effect().unwrap());
        assert_eq!(told(), [setup, params, setdown]);
        FAILS.store(true, Ordering::Relaxed);
        let why = effect().err().unwrap().to_string();
        assert_eq!(told(), [setup]);
        assert_eq!(
            why,
            format!("GLOBAL_SETUP failed (13); {NOT_PROVIDED}Combustion Basic Suite v1")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The first frame of a 4 by 2 layer.
    pub(crate) fn still_frame() -> When {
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
                bounds: [0.0, 0.0, 4.0, 2.0],
                comp_background: [0.0; 3],
                to_world: Some(bae_aex_host::ipc::IDENTITY),
                kind: LayerKind::Av,
                id: 1,
            },
            linear: false,
            asked: None,
        }
    }

    /// The shutter an effect is told, in 1/65536 of a turn and of a frame.
    static SHUTTER: std::sync::Mutex<[i32; 2]> = std::sync::Mutex::new([1; 2]);

    unsafe extern "C" fn blurs(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        _: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        let (i, o) = unsafe { (&*in_data, &mut *out_data) };
        if cmd as u32 == ae::PF_Cmd_GLOBAL_SETUP as u32 {
            o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
        }
        if cmd as u32 == ae::PF_Cmd_SMART_PRE_RENDER as u32 {
            *SHUTTER.lock().unwrap() = [i.shutter_angle, i.shutter_phase];
        }
        0
    }

    /// Nothing without motion blur. With it S_WarpTransform, S_Grid and others
    /// draw as in AE 26.2.1 by these numbers.
    #[test]
    fn an_effect_is_told_the_shutter_of_a_blurred_layer() {
        let module = super::dialog::tests::set_up("Blurs", blurs);
        let when = still_frame();
        let kept = bae_aex_host::ipc::Kept::default();
        let mut instance = module.instance(1, &when, [4, 2], &kept).unwrap();
        let mut told = |shutter| {
            let context = FrameContext {
                shutter,
                ..Default::default()
            };
            let (all, eight) = (Rect::sized(4, 2), Depth::Eight);
            let asked = module.bounds(&mut instance, &when, &[], all, None, eight, &[], &context);
            asked.unwrap();
            *SHUTTER.lock().unwrap()
        };
        assert_eq!(told(None), [0, 0]);
        assert_eq!(told(Some([180.0, -90.0])), [32768, -16384]);
        assert_eq!(told(Some([720.0, 360.0])), [131072, 65536]);
        module.forget(instance);
    }

    /// What [`own_data`] saw: its data now and a second later; then how many
    /// handles it made and gave back.
    static DATA: std::sync::Mutex<([f64; 2], [i32; 2])> = std::sync::Mutex::new(([0.0; 2], [0; 2]));

    /// An effect with one number of its own that only it can read: arbitrary
    /// data, a handle at the number, kept as its bytes.
    unsafe extern "C" fn own_data(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        fn made(value: f64) -> ae::PF_ArbitraryH {
            DATA.lock().unwrap().1[0] += 1;
            Box::into_raw(Box::new(value)).cast()
        }
        // SAFETY: the host's structs of each command, and this effect's data.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            let of = |h: ae::PF_ArbitraryH| *h.cast::<f64>();
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
                }
                c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
                    let mut def: ae::PF_ParamDef = std::mem::zeroed();
                    def.param_type = ae::PF_Param_ARBITRARY_DATA;
                    def.u.arb_d.dephault = made(1.0);
                    i.inter.add_param.unwrap()(i.effect_ref, -1, &mut def);
                    o.num_params = 2;
                }
                c if c == ae::PF_Cmd_ARBITRARY_CALLBACK as u32 => {
                    let e = &mut *extra.cast::<ae::PF_ArbParamsExtra>();
                    match e.which_function as u32 {
                        f if f == ae::PF_Arbitrary_FLAT_SIZE_FUNC as u32 => {
                            *e.u.flat_size_func_params.flat_data_sizePLu = 8;
                        }
                        f if f == ae::PF_Arbitrary_FLATTEN_FUNC as u32 => {
                            let to = &e.u.flatten_func_params;
                            to.flat_dataPV.cast::<f64>().write_unaligned(of(to.arbH));
                        }
                        f if f == ae::PF_Arbitrary_UNFLATTEN_FUNC as u32 => {
                            let from = &e.u.unflatten_func_params;
                            *from.arbPH = made(from.flat_dataPV.cast::<f64>().read_unaligned());
                        }
                        f if f == ae::PF_Arbitrary_INTERP_FUNC as u32 => {
                            let p = &e.u.interp_func_params;
                            let (a, b) = (of(p.left_arbH), of(p.right_arbH));
                            *p.interpPH = made(a + (b - a) * p.tF);
                        }
                        f if f == ae::PF_Arbitrary_DISPOSE_FUNC as u32 => {
                            drop(Box::from_raw(e.u.dispose_func_params.arbH.cast::<f64>()));
                            DATA.lock().unwrap().1[1] += 1;
                        }
                        _ => return ae::PF_Err_BAD_CALLBACK_PARAM as _,
                    }
                }
                c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => {
                    let checkout = i.inter.checkout_param.unwrap();
                    let seen = [0, 30].map(|later| {
                        let mut def: ae::PF_ParamDef = std::mem::zeroed();
                        let time = i.current_time + later;
                        checkout(i.effect_ref, 1, time, 1, i.time_scale, &mut def);
                        let value = of(def.u.arb_d.value);
                        i.inter.checkin_param.unwrap()(i.effect_ref, &mut def);
                        value
                    });
                    DATA.lock().unwrap().0 = seen;
                }
                _ => {}
            }
        }
        0
    }

    /// Between two keyframes of data BAE cannot read, the plug-in says what it
    /// is, eased as the keyframes are; at them, before, after and on hold it is
    /// theirs. The same for a time it asks for. It gets back all it made.
    #[test]
    fn a_plugin_says_what_its_data_is_between_keyframes() {
        use bae_model::{Interpolation, Keyframe, Time, Value};
        let module = super::dialog::tests::set_up("OwnData", own_data);
        let flat = |v: f64| v.to_ne_bytes().to_vec();
        let key = |time: i64, v: f64, hold: bool| {
            let mut key = Keyframe::linear(Value::Bytes(flat(v).into()));
            if hold {
                key.interp_out = Interpolation::Hold;
            }
            let of = ParamKey {
                time: time as f64,
                value: ParamValue::Arbitrary(flat(v)),
                hold,
            };
            (of, (Time::from_seconds(time as f64), key))
        };
        let (keys, curve): (Vec<_>, Vec<_>) =
            [key(1, 10.0, false), key(3, 20.0, true), key(5, 90.0, false)]
                .into_iter()
                .unzip();
        let context = FrameContext {
            animation: Animation {
                document: 1,
                params: vec![ParamKeys {
                    param: 0,
                    keys,
                    expression: None,
                    samples: Vec::new(),
                    curve: Some(bae_aex_host::ipc::ParamCurve {
                        keys: curve,
                        spatial: false,
                        s: 1.0,
                    }),
                }],
            },
            ..FrameContext::default()
        };
        let kept = bae_aex_host::ipc::Kept::default();
        let mut instance = module.instance(1, &still_frame(), [4, 2], &kept).unwrap();
        let mut told = |time: i32| {
            let mut when = still_frame();
            when.at.time = time;
            // BAE's own value: the last keyframe's, held.
            let values = [ParamValue::Arbitrary(flat(10.0))];
            let (all, eight) = (Rect::sized(4, 2), Depth::Eight);
            let asked = module.bounds(
                &mut instance,
                &when,
                &values,
                all,
                None,
                eight,
                &[],
                &context,
            );
            asked.unwrap();
            DATA.lock().unwrap().0
        };
        let near = |a: [f64; 2], b: [f64; 2]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        for (time, want) in [
            (0, [10.0, 10.0]),
            (30, [10.0, 15.0]),
            (45, [12.5, 17.5]),
            (90, [20.0, 20.0]),
            (150, [90.0, 90.0]),
        ] {
            let got = told(time);
            assert!(near(got, want), "at frame {time}: {got:?}, not {want:?}");
        }
        let [made, back] = DATA.lock().unwrap().1;
        assert_eq!(made - back, 1, "all but the default, of {made}");
        module.forget(instance);
    }

    /// The addresses each SmartFX command was handed: in_data, out_data,
    /// extra, its input, its callbacks, the effect_ref.
    static HANDED_AT: std::sync::Mutex<Vec<(u32, [usize; 6])>> = std::sync::Mutex::new(Vec::new());

    /// A SmartFX effect that copies its input and notes where its structs are.
    unsafe extern "C" fn notes_addresses(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&*in_data, &mut *out_data);
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
                }
                c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => {
                    let x = &*extra.cast::<ae::PF_PreRenderExtra>();
                    let mut result = std::mem::zeroed();
                    let request = &(*x.input).output_request;
                    let (t, step, scale) = (i.current_time, i.time_step, i.time_scale);
                    let checkout = (*x.cb).checkout_layer.unwrap();
                    checkout(i.effect_ref, 0, 0, request, t, step, scale, &mut result);
                    (*x.output).result_rect = result.result_rect;
                    (*x.output).max_result_rect = result.max_result_rect;
                    let at = [
                        in_data,
                        out_data.cast(),
                        extra.cast(),
                        x.input.cast(),
                        x.cb.cast(),
                    ];
                    let at = at.map(|p| p as usize);
                    let all = [at[0], at[1], at[2], at[3], at[4], i.effect_ref as usize];
                    HANDED_AT.lock().unwrap().push((c, all));
                }
                c if c == ae::PF_Cmd_SMART_RENDER as u32 => {
                    let x = &*extra.cast::<ae::PF_SmartRenderExtra>();
                    let (mut input, mut output) = (std::ptr::null_mut(), std::ptr::null_mut());
                    // The callbacks know the effect by the address it was handed.
                    assert_eq!(
                        (*x.cb).checkout_layer_pixels.unwrap()(i.effect_ref, 0, &mut input),
                        0
                    );
                    assert_eq!(
                        (*x.cb).checkout_output.unwrap()(i.effect_ref, &mut output),
                        0
                    );
                    assert!(!input.is_null() && !output.is_null());
                    let at = [
                        in_data,
                        out_data.cast(),
                        extra.cast(),
                        x.input.cast(),
                        x.cb.cast(),
                    ];
                    let at = at.map(|p| p as usize);
                    let all = [at[0], at[1], at[2], at[3], at[4], i.effect_ref as usize];
                    HANDED_AT.lock().unwrap().push((c, all));
                }
                _ => {}
            }
        }
        0
    }

    /// AE 26.2.1 hands an instance's commands in_data, out_data, the extra (one
    /// place for SMART_PRE_RENDER and SMART_RENDER), what it points to and the
    /// effect_ref at the same addresses, frame after frame (the probe).
    #[test]
    fn an_instance_is_handed_the_same_structs() {
        let module = super::dialog::tests::set_up("Notes", notes_addresses);
        let when = still_frame();
        let kept = bae_aex_host::ipc::Kept::default();
        let mut instance = module.instance(1, &when, [4, 2], &kept).unwrap();
        let context = FrameContext::default();
        for _ in 0..2 {
            let all = Rect::sized(4, 2);
            module
                .bounds(
                    &mut instance,
                    &when,
                    &[],
                    all,
                    None,
                    Depth::Eight,
                    &[],
                    &context,
                )
                .unwrap();
            let mut input = [1u8; 4 * 2 * 4];
            let mut out = [0u8; 4 * 2 * 4];
            let world = |pixels| World {
                width: 4,
                height: 2,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels,
            };
            module
                .render(
                    &mut instance,
                    &when,
                    &[],
                    &mut world(&mut input[..]),
                    &mut [],
                    &mut [],
                    &[],
                    &context,
                    &mut world(&mut out[..]),
                )
                .unwrap();
        }
        module.forget(instance);
        let seen = std::mem::take(&mut *HANDED_AT.lock().unwrap());
        let pre = ae::PF_Cmd_SMART_PRE_RENDER as u32;
        let of = |pre_render: bool| {
            let mut v: Vec<_> = seen
                .iter()
                .filter(|(c, _)| (*c == pre) == pre_render)
                .collect();
            v.dedup_by(|a, b| a.1 == b.1);
            v.into_iter().map(|(_, at)| *at).collect::<Vec<_>>()
        };
        let (pres, renders) = (of(true), of(false));
        assert!(seen.len() >= 4, "{seen:?}");
        assert_eq!(pres.len(), 1, "one place for every pre-render: {seen:?}");
        assert_eq!(renders.len(), 1, "one place for every render: {seen:?}");
        let (p, r) = (pres[0], renders[0]);
        // in_data, out_data, extra and the effect_ref are the same for both.
        assert_eq!([p[0], p[1], p[2], p[5]], [r[0], r[1], r[2], r[5]]);
    }

    /// Between commands what an instance was handed stands for no call: a
    /// plug-in asking with it then (from a thread of its own) gets an error,
    /// for PF_CHECKOUT_PARAM the one AE 26.2.1 gives (the probe).
    #[test]
    fn handed_between_commands_answers_with_errors() {
        let _one = ONE_CALL.lock().unwrap_or_else(|e| e.into_inner());
        let handed = handed_for(std::ptr::null_mut());
        let effect: ae::PF_ProgPtr = (&raw const *handed).cast_mut().cast();
        // SAFETY: a definition of ours; no command runs on this thread.
        unsafe {
            let mut def: ae::PF_ParamDef = std::mem::zeroed();
            let damaged = ae::PF_Err_INTERNAL_STRUCT_DAMAGED as ae::PF_Err;
            assert_eq!(checkout_param(effect, 1, 0, 1, 30, &mut def), damaged);
            let mut out = std::ptr::null_mut();
            assert_ne!(checkout_output(effect, &mut out), 0);
            assert!(out.is_null());
        }
    }

    /// What each command said of its layer: quality, time scale, both steps, total
    /// time, resolution, pixel shape.
    type Told = [i32; 9];
    static OF_LAYER: std::sync::Mutex<Vec<(u32, Told)>> = std::sync::Mutex::new(Vec::new());

    unsafe extern "C" fn listens(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        _: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        let (i, o) = unsafe { (&*in_data, &mut *out_data) };
        if cmd as u32 == ae::PF_Cmd_GLOBAL_SETUP as u32 {
            o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
        }
        let (down, shape) = (i.downsample_y, i.pixel_aspect_ratio);
        let told = [
            i.quality as i32,
            i.time_scale as i32,
            i.time_step,
            i.local_time_step,
            i.total_time,
            down.num,
            down.den as i32,
            shape.num,
            shape.den as i32,
        ];
        assert_eq!((i.extent_hint.right, i.extent_hint.bottom), (0, 0));
        OF_LAYER.lock().unwrap().push((cmd as u32, told));
        0
    }

    /// Of a draft layer of wide pixels played backwards, at half resolution.
    #[test]
    fn an_effect_is_told_of_its_layer_as_ae_does() {
        let module = super::dialog::tests::set_up("Listens", listens);
        let mut when = still_frame();
        when.at = FrameTime {
            time: 2048,
            step: -1024,
            scale: 25600,
        };
        when.scale = 0.5;
        (when.layer.draft, when.layer.pixel_aspect) = (true, 2.0);
        (when.layer.stretch, when.layer.duration) = (-1.0, 4.0);
        let kept = bae_aex_host::ipc::Kept::default();
        let mut instance = module.instance(1, &when, [4, 2], &kept).unwrap();
        let (all, eight) = (Rect::sized(4, 2), Depth::Eight);
        let context = FrameContext::default();
        module
            .bounds(&mut instance, &when, &[], all, None, eight, &[], &context)
            .unwrap();
        module.forget(instance);
        // (To render only, what it keeps is packed up and unpacked again.)
        let instance = module.render_instance(2, &when, [4, 2], &kept).unwrap();
        module.forget(instance);
        let told = std::mem::take(&mut *OF_LAYER.lock().unwrap());
        let of = |cmd: u32| told.iter().find(|(c, _)| *c == cmd).unwrap().1;
        let nothing = [0; 9];
        assert_eq!(of(ae::PF_Cmd_GLOBAL_SETUP as u32), nothing);
        assert_eq!(of(ae::PF_Cmd_PARAMS_SETUP as u32), nothing);
        // (It is set up at full resolution, whatever it is drawn at.)
        let layer = [0, 25600, -1024, -1024, 102_400, 1, 1, 2, 1];
        assert_eq!(of(ae::PF_Cmd_SEQUENCE_SETUP as u32), layer);
        assert_eq!(of(ae::PF_Cmd_SEQUENCE_FLATTEN as u32), layer);
        let frame = [0, 25600, -1024, -1024, 102_400, 1, 2, 2, 1];
        assert_eq!(of(ae::PF_Cmd_SMART_PRE_RENDER as u32), frame);
        assert_eq!(of(ae::PF_Cmd_SEQUENCE_SETDOWN as u32), nothing);
    }

    /// What `GuidMixInPtr` answered to an effect that said it would call it, and to one that
    /// did not.
    static MIXED: std::sync::Mutex<Vec<(bool, ae::PF_Err)>> = std::sync::Mutex::new(Vec::new());

    unsafe extern "C" fn mixes<const SAID: bool>(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            if cmd as u32 == ae::PF_Cmd_GLOBAL_SETUP as u32 {
                let mixes = match SAID {
                    true => ae::PF_OutFlag2_I_MIX_GUID_DEPENDENCIES,
                    false => 0,
                };
                (*out_data).out_flags2 = (ae::PF_OutFlag2_SUPPORTS_SMART_RENDER | mixes) as _;
            }
            if cmd as u32 == ae::PF_Cmd_SMART_PRE_RENDER as u32 {
                let extra = &*extra.cast::<ae::PF_PreRenderExtra>();
                let mix = (*extra.cb).GuidMixInPtr.unwrap();
                let key = 7u32;
                let answer = mix((*in_data).effect_ref, 4, (&raw const key).cast());
                MIXED.lock().unwrap().push((SAID, answer));
            }
        }
        0
    }

    /// AE 26.2.1 refuses it to those that did not say so (`I_MIX_GUID_DEPENDENCIES`).
    #[test]
    fn only_who_said_so_mixes_into_the_frames_key() {
        for entry in [mixes::<true> as super::EntryPoint, mixes::<false>] {
            let module = super::dialog::tests::set_up("Mixes", entry);
            let when = still_frame();
            let kept = bae_aex_host::ipc::Kept::default();
            let mut instance = module.instance(1, &when, [4, 2], &kept).unwrap();
            let (all, eight) = (Rect::sized(4, 2), Depth::Eight);
            let context = FrameContext::default();
            module
                .bounds(&mut instance, &when, &[], all, None, eight, &[], &context)
                .unwrap();
            module.forget(instance);
        }
        let refused = ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
        let answers = std::mem::take(&mut *MIXED.lock().unwrap());
        assert_eq!(answers, [(true, 0), (false, refused)]);
    }

    /// What [`says_when`] found in its flags when it was asked, by the frame's time.
    static FOUND: std::sync::Mutex<Vec<(i32, ae::A_long, ae::A_long)>> =
        std::sync::Mutex::new(Vec::new());

    /// An effect that varies with time, but not before 100, and mixes in every other time.
    unsafe extern "C" fn says_when(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&*in_data, &mut *out_data);
            if cmd as u32 == ae::PF_Cmd_GLOBAL_SETUP as u32 {
                o.out_flags =
                    (ae::PF_OutFlag_NON_PARAM_VARY | ae::PF_OutFlag_DEEP_COLOR_AWARE) as _;
                o.out_flags2 = (ae::PF_OutFlag2_SUPPORTS_SMART_RENDER
                    | ae::PF_OutFlag2_SUPPORTS_QUERY_DYNAMIC_FLAGS
                    | ae::PF_OutFlag2_REVEALS_ZERO_ALPHA
                    | ae::PF_OutFlag2_I_MIX_GUID_DEPENDENCIES) as _;
            }
            if cmd as u32 == ae::PF_Cmd_QUERY_DYNAMIC_FLAGS as u32 {
                let found = (i.current_time, o.out_flags, o.out_flags2);
                FOUND.lock().unwrap().push(found);
                if i.current_time < 100 {
                    o.out_flags &= !(ae::PF_OutFlag_NON_PARAM_VARY as ae::A_long);
                }
            }
            if cmd as u32 == ae::PF_Cmd_SMART_PRE_RENDER as u32 {
                let extra = &*extra.cast::<ae::PF_PreRenderExtra>();
                let mix = (*extra.cb).GuidMixInPtr.unwrap();
                let key = i.current_time / 2;
                assert_eq!(mix(i.effect_ref, 4, (&raw const key).cast()), 0);
                // At one time it asks for its layer with the colours under transparent pixels.
                let mut request = (*extra.input).output_request;
                request.preserve_rgb_of_zero_alpha = (i.current_time == 2) as _;
                let mut result = std::mem::zeroed();
                let (at, step, scale) = (i.current_time, i.time_step, i.time_scale);
                let checkout = (*extra.cb).checkout_layer.unwrap();
                let err = checkout(i.effect_ref, 0, 0, &request, at, step, scale, &mut result);
                assert_eq!(err, 0);
            }
        }
        0
    }

    /// What a plug-in says of whether a frame's picture is another one: by its parameters
    /// now, and by what it mixes in. It finds the flags it set that may change (AE 26.2.1).
    /// And whether it asks for the colours under transparent pixels.
    #[test]
    fn a_plug_in_says_whether_the_picture_is_another_one() {
        let module = super::dialog::tests::set_up("Says", says_when);
        let mut when = still_frame();
        let kept = bae_aex_host::ipc::Kept::default();
        let mut instance = module.instance(1, &when, [4, 2], &kept).unwrap();
        let (all, eight) = (Rect::sized(4, 2), Depth::Eight);
        let context = FrameContext::default();
        let said = [0, 1, 2, 100, 101].map(|time| {
            when.at.time = time;
            let pre = module
                .bounds(&mut instance, &when, &[], all, None, eight, &[], &context)
                .unwrap();
            (pre.varies, pre.mixed.unwrap(), pre.whole)
        });
        module.forget(instance);
        let varies = [false, false, false, true, true].map(Some);
        assert_eq!(said.map(|s| s.0), varies);
        assert_eq!((said[0].1, said[3].1), (said[1].1, said[4].1));
        assert_ne!(said[1].1, said[2].1);
        let whole = [false, false, true, false, false];
        assert_eq!(said.map(|s| s.2), whole);
        let flags = (
            ae::PF_OutFlag_NON_PARAM_VARY as ae::A_long,
            ae::PF_OutFlag2_REVEALS_ZERO_ALPHA as ae::A_long,
        );
        let found = std::mem::take(&mut *FOUND.lock().unwrap());
        assert_eq!(found, [0, 1, 2, 100, 101].map(|t| (t, flags.0, flags.1)));
    }

    /// How large the layer of [`its_own`]'s parameter is.
    static OF_ITSELF: std::sync::Mutex<[i32; 2]> = std::sync::Mutex::new([0; 2]);

    /// An effect with a layer parameter that is its own layer unless set to another.
    unsafe extern "C" fn its_own(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            if cmd as u32 == ae::PF_Cmd_GLOBAL_SETUP as u32 {
                o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
            }
            if cmd as u32 == ae::PF_Cmd_PARAMS_SETUP as u32 {
                let mut def: ae::PF_ParamDef = std::mem::zeroed();
                def.param_type = ae::PF_Param_LAYER;
                def.u.ld.dephault = ae::PF_LayerDefault_MYSELF as _;
                i.inter.add_param.unwrap()(i.effect_ref, -1, &mut def);
                o.num_params = 2;
            }
            if cmd as u32 == ae::PF_Cmd_SMART_PRE_RENDER as u32 {
                let extra = &mut *extra.cast::<ae::PF_PreRenderExtra>();
                let nothing: ae::PF_RenderRequest = std::mem::zeroed();
                let mut result: ae::PF_CheckoutResult = std::mem::zeroed();
                let checkout = (*extra.cb).checkout_layer.unwrap();
                let (at, step, scale) = (i.current_time, i.time_step, i.time_scale);
                let e = checkout(i.effect_ref, 1, 1, &nothing, at, step, scale, &mut result);
                let all = result.max_result_rect;
                *OF_ITSELF.lock().unwrap() = [all.right - all.left, all.bottom - all.top];
                return e;
            }
            0
        }
    }

    /// Deep Glow 2 asks how large its Iris Layer is, which it has not been set: AE gives
    /// it the effect's own.
    #[test]
    fn a_layer_parameter_is_the_effects_own_layer_until_it_is_set() {
        let module = super::dialog::tests::set_up("ItsOwn", its_own);
        let kept = bae_aex_host::ipc::Kept::default();
        let when = still_frame();
        let mut instance = module.instance(1, &when, [4, 2], &kept).unwrap();
        let context = FrameContext::default();
        let (all, eight) = (Rect::sized(4, 2), Depth::Eight);
        for (value, size) in [
            (ParamValue::None, [4, 2]),
            (ParamValue::Layer(when.layer.id), [4, 2]),
            // Set to none.
            (ParamValue::Layer(0), [0, 0]),
        ] {
            module
                .bounds(
                    &mut instance,
                    &when,
                    &[value],
                    all,
                    None,
                    eight,
                    &[],
                    &context,
                )
                .unwrap();
            assert_eq!(*OF_ITSELF.lock().unwrap(), size);
        }
        module.forget(instance);
    }

    /// An 8-bit SmartFX effect that works like a simulation: parameter 1's
    /// layer at the frame's time and the three steps before, summed into its
    /// output's first pixel. The step at which it asked for each comes from
    /// the time, so a step answered with another's pixels shows.
    unsafe extern "C" fn steps(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
                }
                c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
                    let mut def: ae::PF_ParamDef = std::mem::zeroed();
                    def.param_type = ae::PF_Param_LAYER;
                    let add = i.inter.add_param.unwrap();
                    add(i.effect_ref, -1, &mut def);
                    o.num_params = 2;
                }
                c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => {
                    let extra = &mut *extra.cast::<ae::PF_PreRenderExtra>();
                    let checkout = (*extra.cb).checkout_layer.unwrap();
                    for step in 0..4 {
                        let mut result: ae::PF_CheckoutResult = std::mem::zeroed();
                        let time = i.current_time - step;
                        let request = &(*extra.input).output_request;
                        let (id, scale) = (step + 1, i.time_scale);
                        let e = checkout(i.effect_ref, 1, id, request, time, 1, scale, &mut result);
                        if e != 0 {
                            return e;
                        }
                        (*extra.output).result_rect = lrect(4, 2);
                        (*extra.output).max_result_rect = lrect(4, 2);
                    }
                }
                c if c == ae::PF_Cmd_SMART_RENDER as u32 => {
                    let extra = &mut *extra.cast::<ae::PF_SmartRenderExtra>();
                    let pixels = (*extra.cb).checkout_layer_pixels.unwrap();
                    let mut sum = 0;
                    for step in 0..4 {
                        let mut world = std::ptr::null_mut();
                        let e = pixels(i.effect_ref, step + 1, &mut world);
                        if e != 0 {
                            return e;
                        }
                        if let Some(world) = world.as_ref() {
                            sum += (*world.data).red << (2 * step);
                        }
                    }
                    let mut out = std::ptr::null_mut();
                    (*extra.cb).checkout_output.unwrap()(i.effect_ref, &mut out);
                    (*(*out).data).red = sum;
                }
                _ => {}
            }
        }
        0
    }

    /// A SmartFX echo that asks for its layer one step before only when it renders: 10
    /// times its red then, and its red now.
    unsafe extern "C" fn late_echo(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            let (now, step, scale) = (i.current_time, i.time_step, i.time_scale);
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
                }
                c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => {
                    let x = &mut *extra.cast::<ae::PF_PreRenderExtra>();
                    let request = (*x.input).output_request;
                    let mut result: ae::PF_CheckoutResult = std::mem::zeroed();
                    let checkout = (*x.cb).checkout_layer.unwrap();
                    checkout(i.effect_ref, 0, 0, &request, now, step, scale, &mut result);
                    (*x.output).result_rect = result.result_rect;
                    (*x.output).max_result_rect = result.max_result_rect;
                }
                c if c == ae::PF_Cmd_SMART_RENDER as u32 => {
                    let cb = &*(*extra.cast::<ae::PF_SmartRenderExtra>()).cb;
                    let (mut input, mut output) = (std::ptr::null_mut(), std::ptr::null_mut());
                    cb.checkout_layer_pixels.unwrap()(i.effect_ref, 0, &mut input);
                    cb.checkout_output.unwrap()(i.effect_ref, &mut output);
                    let mut def: ae::PF_ParamDef = std::mem::zeroed();
                    let checkout = i.inter.checkout_param.unwrap();
                    let e = checkout(i.effect_ref, 0, now - step, step, scale, &mut def);
                    if e != 0 {
                        return e;
                    }
                    let red = |w: &ae::PF_LayerDef| (*w.data).red;
                    (*(*output).data).red = 10 * red(&def.u.ld) + red(&*input);
                }
                _ => {}
            }
        }
        0
    }

    /// BorisFX's plug-ins ask so: the first frame is drawn again with the layer at that
    /// time, and later ones have it from the start.
    #[test]
    fn a_layer_at_another_time_asked_for_when_rendering() {
        let module = super::dialog::tests::set_up("Late", late_echo);
        let (at, depth) = (still_frame().at, Depth::Eight);
        let when = |time| When {
            at: FrameTime { time, ..at },
            ..still_frame()
        };
        let mut instance = module
            .instance(1, &when(9), [4, 2], &Default::default())
            .unwrap();
        let context = FrameContext::default();
        let bounds = |instance: &mut Instance, time| {
            let (input, when) = (Rect::sized(4, 2), when(time));
            let pre = module.bounds(instance, &when, &[], input, None, depth, &[], &context);
            pre.unwrap().times
        };
        let before = |time| LayerTime {
            time: time - 1,
            scale: at.scale,
        };
        let render = |instance: &mut Instance, time, sent: bool| {
            let layer = |red: u8| [255, red, 0, 0].repeat(8);
            let (mut now, mut then, mut out) = (layer(1), layer(2), layer(0));
            fn world(pixels: &mut [u8]) -> World<'_> {
                World {
                    width: 4,
                    height: 2,
                    depth: Depth::Eight,
                    origin: [0, 0],
                    pixels,
                }
            }
            let mut others = match sent {
                true => vec![(0, before(time), world(&mut then))],
                false => Vec::new(),
            };
            let drawn = module.render(
                instance,
                &when(time),
                &[],
                &mut world(&mut now),
                &mut others,
                &mut [],
                &[],
                &context,
                &mut world(&mut out),
            );
            drawn.map(|()| out[1])
        };
        assert_eq!(bounds(&mut instance, 9), []);
        let first = render(&mut instance, 9, false);
        assert!(matches!(first, Err(Error::NeedsTimes)), "{first:?}");
        assert_eq!(bounds(&mut instance, 9), [(0, before(9))]);
        assert_eq!(render(&mut instance, 9, true).unwrap(), 21);
        assert_eq!(bounds(&mut instance, 10), [(0, before(10))]);
        assert_eq!(render(&mut instance, 10, true).unwrap(), 21);
        // Never sent: not drawn again for ever, but with the frame's own.
        let again = (0..9).filter(|_| render(&mut instance, 11, false).is_err());
        assert_eq!(again.count(), 4);
        assert_eq!(render(&mut instance, 11, false).unwrap(), 11);
        module.forget(instance);
    }

    /// A SmartFX effect with a layer parameter that starts on its own layer: 100 times the
    /// red of what PF_CHECKOUT_PARAM gives it, 10 times that of the SmartFX checkout, and
    /// the red of its input.
    unsafe extern "C" fn itself_and_its_input(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            let (now, step, scale) = (i.current_time, i.time_step, i.time_scale);
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
                }
                c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
                    let mut def: ae::PF_ParamDef = std::mem::zeroed();
                    def.param_type = ae::PF_Param_LAYER;
                    def.u.ld.dephault = ae::PF_LayerDefault_MYSELF as _;
                    i.inter.add_param.unwrap()(i.effect_ref, -1, &mut def);
                    o.num_params = 2;
                }
                c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => {
                    let x = &mut *extra.cast::<ae::PF_PreRenderExtra>();
                    let request = (*x.input).output_request;
                    let mut result: ae::PF_CheckoutResult = std::mem::zeroed();
                    let checkout = (*x.cb).checkout_layer.unwrap();
                    for (at, id) in [(1, 1), (0, 0)] {
                        checkout(
                            i.effect_ref,
                            at,
                            id,
                            &request,
                            now,
                            step,
                            scale,
                            &mut result,
                        );
                    }
                    (*x.output).result_rect = result.result_rect;
                    (*x.output).max_result_rect = result.max_result_rect;
                }
                c if c == ae::PF_Cmd_SMART_RENDER as u32 => {
                    let cb = &*(*extra.cast::<ae::PF_SmartRenderExtra>()).cb;
                    let red = |w: &ae::PF_LayerDef| (*w.data).red;
                    let mut sum = 0;
                    for (id, times) in [(1, 10), (0, 1)] {
                        let mut world = std::ptr::null_mut();
                        let e = cb.checkout_layer_pixels.unwrap()(i.effect_ref, id, &mut world);
                        if e != 0 {
                            return e;
                        }
                        sum += times * red(&*world);
                    }
                    let mut def: ae::PF_ParamDef = std::mem::zeroed();
                    let checkout = i.inter.checkout_param.unwrap();
                    checkout(i.effect_ref, 1, now, step, scale, &mut def);
                    sum += 100 * red(&def.u.ld);
                    let mut output = std::ptr::null_mut();
                    cb.checkout_output.unwrap()(i.effect_ref, &mut output);
                    (*(*output).data).red = sum;
                }
                _ => {}
            }
        }
        0
    }

    /// AE 26.2.1 gives a layer parameter on the effect's own layer that layer's source,
    /// which its masks and the effects before make another picture than the input: BAE
    /// says so, and sends it when the plug-in asks.
    #[test]
    fn its_own_layer_can_be_another_picture_than_its_input() {
        let module = super::dialog::tests::set_up("Itself", itself_and_its_input);
        let (when, input, depth) = (still_frame(), Rect::sized(4, 2), Depth::Eight);
        let now = LayerTime {
            time: when.at.time,
            scale: when.at.scale,
        };
        for (value, apart, asks, red) in [
            (ParamValue::None, false, vec![], 111),
            (ParamValue::None, true, vec![(1, now)], 221),
            (ParamValue::Layer(when.layer.id), true, vec![(1, now)], 221),
        ] {
            let kept = Default::default();
            let mut instance = module.instance(1, &when, [4, 2], &kept).unwrap();
            let context = FrameContext {
                apart: if apart { vec![1] } else { Vec::new() },
                ..FrameContext::default()
            };
            let values = [value];
            let pre = module
                .bounds(
                    &mut instance,
                    &when,
                    &values,
                    input,
                    None,
                    depth,
                    &[],
                    &context,
                )
                .unwrap();
            assert_eq!(pre.times, asks);
            let layer = |red: u8| [255, red, 0, 0].repeat(8);
            let (mut one, mut two, mut out) = (layer(1), layer(2), layer(0));
            fn world(pixels: &mut [u8]) -> World<'_> {
                World {
                    width: 4,
                    height: 2,
                    depth: Depth::Eight,
                    origin: [0, 0],
                    pixels,
                }
            }
            let mut others = match apart {
                true => vec![(1, now, world(&mut two))],
                false => Vec::new(),
            };
            module
                .render(
                    &mut instance,
                    &when,
                    &values,
                    &mut world(&mut one),
                    &mut others,
                    &mut [],
                    &[],
                    &context,
                    &mut world(&mut out),
                )
                .unwrap();
            drop(others);
            assert_eq!(out[1], red);
            module.forget(instance);
        }
    }

    /// An 8-bit SmartFX effect that asks for as much of parameter 1's layer as the
    /// parameter's definition says there is (Saber does), and draws its red.
    unsafe extern "C" fn as_large_as_it_is(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            let (now, step, scale) = (i.current_time, i.time_step, i.time_scale);
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
                }
                c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
                    let mut def: ae::PF_ParamDef = std::mem::zeroed();
                    def.param_type = ae::PF_Param_LAYER;
                    i.inter.add_param.unwrap()(i.effect_ref, -1, &mut def);
                    o.num_params = 2;
                }
                c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => {
                    let x = &mut *extra.cast::<ae::PF_PreRenderExtra>();
                    let mut def: ae::PF_ParamDef = std::mem::zeroed();
                    let checkout = i.inter.checkout_param.unwrap();
                    checkout(i.effect_ref, 1, now, step, scale, &mut def);
                    let mut request = (*x.input).output_request;
                    (*x.output).result_rect = request.rect;
                    (*x.output).max_result_rect = request.rect;
                    request.rect = lrect(def.u.ld.width, def.u.ld.height);
                    let mut result: ae::PF_CheckoutResult = std::mem::zeroed();
                    let checkout = (*x.cb).checkout_layer.unwrap();
                    return checkout(i.effect_ref, 1, 1, &request, now, step, scale, &mut result);
                }
                c if c == ae::PF_Cmd_SMART_RENDER as u32 => {
                    let cb = &*(*extra.cast::<ae::PF_SmartRenderExtra>()).cb;
                    let (mut layer, mut output) = (std::ptr::null_mut(), std::ptr::null_mut());
                    cb.checkout_layer_pixels.unwrap()(i.effect_ref, 1, &mut layer);
                    cb.checkout_output.unwrap()(i.effect_ref, &mut output);
                    (*(*output).data).red = layer.as_ref().map_or(0, |l| (*l.data).red);
                }
                _ => {}
            }
        }
        0
    }

    /// The layer a parameter is set to has no picture when BAE asks for the bounds. What
    /// the plug-in asked for then is not what it renders with.
    #[test]
    fn a_parameters_layer_is_asked_for_again_when_it_is_there() {
        let module = super::dialog::tests::set_up("AsLarge", as_large_as_it_is);
        let when = still_frame();
        let mut instance = (module.instance(1, &when, [4, 2], &Default::default())).unwrap();
        let (values, context) = ([ParamValue::Layer(7)], FrameContext::default());
        let input = Rect::sized(4, 2);
        let depth = Depth::Eight;
        let asked = Some(Rect::sized(4, 2));
        module
            .bounds(
                &mut instance,
                &when,
                &values,
                input,
                asked,
                depth,
                &[],
                &context,
            )
            .unwrap();
        fn world(pixels: &mut [u8]) -> World<'_> {
            World {
                width: 4,
                height: 2,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels,
            }
        }
        let layer = |red: u8| [255, red, 0, 0].repeat(8);
        let (mut own, mut other, mut out) = (layer(1), layer(9), layer(0));
        let now = LayerTime {
            time: when.at.time,
            scale: when.at.scale,
        };
        module
            .render(
                &mut instance,
                &when,
                &values,
                &mut world(&mut own),
                &mut [(1, now, world(&mut other))],
                &mut [],
                &[],
                &context,
                &mut world(&mut out),
            )
            .unwrap();
        assert_eq!(out[1], 9);
        module.forget(instance);
    }

    /// An 8-bit echo without SmartFX: of the red of its layer now, of its layer one
    /// step before and of its layer parameter's then, two bits each (3: no pixels, or
    /// not as many as now).
    /// With its slider at 0 it reads only its layer now.
    unsafe extern "C" fn echoes(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        params: ae::PF_ParamList,
        output: *mut ae::PF_LayerDef,
        _: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags = ae::PF_OutFlag_WIDE_TIME_INPUT as _;
                }
                c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
                    for kind in [ae::PF_Param_LAYER, ae::PF_Param_SLIDER] {
                        let mut def: ae::PF_ParamDef = std::mem::zeroed();
                        def.param_type = kind;
                        i.inter.add_param.unwrap()(i.effect_ref, -1, &mut def);
                    }
                    o.num_params = 3;
                }
                c if c == ae::PF_Cmd_RENDER as u32 => {
                    let red = |w: &ae::PF_LayerDef| match (w.data.is_null(), w.width) {
                        (false, 4) => (*w.data).red,
                        _ => 3,
                    };
                    let mut sum = red(&(**params).u.ld);
                    for index in 0..2 {
                        if (**params.add(2)).u.sd.value == 0 {
                            continue;
                        }
                        let mut def: ae::PF_ParamDef = std::mem::zeroed();
                        let time = i.current_time - i.time_step;
                        let checkout = i.inter.checkout_param.unwrap();
                        let (step, scale) = (i.time_step, i.time_scale);
                        let e = checkout(i.effect_ref, index, time, step, scale, &mut def);
                        if e != 0 {
                            return e;
                        }
                        sum += red(&def.u.ld) << (2 * (index + 1));
                        i.inter.checkin_param.unwrap()(i.effect_ref, &mut def);
                    }
                    (*(*output).data).red = sum;
                }
                _ => {}
            }
        }
        0
    }

    /// A plug-in without SmartFX gets its layers at other times (PF_CHECKOUT_PARAM), as
    /// in AE: the first frame is drawn again with them, the next ones have them.
    #[test]
    fn layers_at_other_times_without_smartfx() {
        let module = super::dialog::tests::set_up("Echoes", echoes);
        let frame = |time| When {
            at: FrameTime {
                time,
                step: 1,
                scale: 30,
            },
            ..still_frame()
        };
        let when = frame(9);
        let mut instance = module
            .instance(1, &when, [4, 2], &Default::default())
            .unwrap();
        let before = |time| LayerTime {
            time: time - 1,
            scale: 30,
        };
        let context = FrameContext::default();
        let bounds = |instance: &mut Instance, slider: i32, time: i32| {
            let values = [ParamValue::Layer(9), ParamValue::Int(slider)];
            let (input, when) = (Rect::sized(4, 2), frame(time));
            let depth = Depth::Eight;
            let pre = module
                .bounds(instance, &when, &values, input, None, depth, &[], &context)
                .unwrap();
            assert_eq!(pre.bounds, input);
            pre.times
        };
        let both = |time| vec![(0, before(time)), (1, before(time))];
        assert_eq!(bounds(&mut instance, 1, 9), []);

        let layer = |red: u8| [255, red, 0, 0].repeat(8);
        let (mut now, mut own, mut other) = (layer(1), layer(2), layer(1));
        let mut none = [];
        let mut out = layer(0);
        fn world(size: u32, pixels: &mut [u8]) -> World<'_> {
            World {
                width: 4 * size,
                height: 2 * size,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels,
            }
        }
        let mut render = |instance: &mut Instance, slider: i32, starts_later: bool, sent: usize| {
            let then = match starts_later {
                true => world(0, &mut none),
                false => world(1, &mut own),
            };
            let mut others = vec![(0, before(9), then), (1, before(9), world(1, &mut other))];
            others.truncate(sent);
            let drawn = module.render(
                instance,
                &when,
                &[ParamValue::Layer(9), ParamValue::Int(slider)],
                &mut world(1, &mut now),
                &mut others,
                &mut [],
                &[],
                &context,
                &mut world(1, &mut out),
            );
            drawn.map(|()| out[1])
        };
        let first = render(&mut instance, 1, false, 0);
        assert!(matches!(first, Err(Error::NeedsTimes)), "{first:?}");
        assert_eq!(bounds(&mut instance, 1, 9), both(9));
        let all = 1 + (2 << 2) + (1 << 4);
        assert_eq!(render(&mut instance, 1, false, 2).unwrap(), all);
        let empty = render(&mut instance, 1, true, 2).unwrap();
        assert_eq!(empty, 1 + (1 << 4), "empty before it starts");
        assert_eq!(bounds(&mut instance, 1, 10), both(10));
        // With the slider at 0 it reads none: nor are they made for the next frame.
        assert_eq!(render(&mut instance, 0, false, 2).unwrap(), 1);
        assert_eq!(bounds(&mut instance, 0, 11), []);
        module.forget(instance);
    }

    /// Its first pixel's red says how many points the mask has that its path parameter is
    /// set to; 99: none is chosen. Its alpha is the mask, drawn by the host.
    unsafe extern "C" fn along(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        output: *mut ae::PF_LayerDef,
        _: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command and its suites.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            let mut def: ae::PF_ParamDef = std::mem::zeroed();
            if cmd == ae::PF_Cmd_PARAMS_SETUP as ae::PF_Cmd {
                def.param_type = ae::PF_Param_PATH;
                i.inter.add_param.unwrap()(i.effect_ref, -1, &mut def);
                o.num_params = 2;
            } else if cmd == ae::PF_Cmd_RENDER as ae::PF_Cmd {
                let (now, step, scale) = (i.current_time, i.time_step, i.time_scale);
                let me = i.effect_ref;
                i.inter.checkout_param.unwrap()(me, 1, now, step, scale, &mut def);
                let id = def.u.path_d.path_id;
                let mut points = 99;
                if id != 0 {
                    let query: &ae::PF_PathQuerySuite1 = taken(i, ae::kPFPathQuerySuite, 1);
                    let data: &ae::PF_PathDataSuite1 = taken(i, ae::kPFPathDataSuite, 1);
                    let mut path = std::ptr::null_mut();
                    let out = query.PF_CheckoutPath.unwrap();
                    assert_eq!(out(me, id, now, step, scale, &mut path), 0);
                    data.PF_PathNumSegments.unwrap()(me, path, &mut points);
                    let mask: &ae::PF_MaskSuite1 = taken(i, ae::kPF_MaskSuite, 1);
                    let draw = mask.PF_MaskWorldWithPath.unwrap();
                    (*output).data.write_bytes(255, 4);
                    let (best, none) = (ae::PF_Quality_HI as _, std::ptr::null_mut());
                    let err = draw(me, &mut path, 0.0, 0.0, 0, 0.5, best, output, none);
                    assert_eq!(err, 0);
                    query.PF_CheckinPath.unwrap()(me, id, 0, path);
                }
                (*(*output).data).red = points as u8;
            }
        }
        0
    }

    /// The user chooses a mask in a path parameter (Sapphire's effects have one): the
    /// plug-in gets the id it asks the PF Path suites for it by.
    #[test]
    fn a_chosen_mask_reaches_the_plugin() {
        let module = super::dialog::tests::set_up("Along", along);
        let when = still_frame();
        let mask = |id: u32, points: usize| MaskPath {
            id,
            name: format!("Mask {id}"),
            closed: true,
            inverted: false,
            mode: 1,
            vertices: [[0, 0], [2, 0], [2, 9], [0, 9], [0, 1]][..points]
                .iter()
                .map(|[x, y]| [f64::from(*x), f64::from(*y), 0.0, 0.0, 0.0, 0.0])
                .collect(),
            opacity: 100.0,
            feather: [0.0; 2],
            expansion: 0.0,
            linear_falloff: false,
            feathers: Vec::new(),
        };
        let context = FrameContext {
            masks: vec![mask(70, 3), mask(31, 5)],
            ..FrameContext::default()
        };
        let mut instance = module
            .instance(1, &when, [4, 2], &Default::default())
            .unwrap();
        for (chosen, points) in [(0, 99), (70, 3), (31, 5)] {
            let (mut pixels, mut out) = ([255u8; 128], [0u8; 128]);
            let world = |pixels| World {
                width: 4,
                height: 2,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels,
            };
            module
                .render(
                    &mut instance,
                    &when,
                    &[ParamValue::Mask(chosen)],
                    &mut world(&mut pixels[..]),
                    &mut [],
                    &mut [],
                    &[],
                    &context,
                    &mut world(&mut out[..]),
                )
                .unwrap();
            assert_eq!(out[1], points, "mask {chosen}");
            if chosen == 31 {
                let alpha = [0, 4, 12].map(|at| out[at]);
                assert_eq!(alpha, [128, 128, 0], "half as opaque inside it");
            }
        }
        module.forget(instance);
    }

    /// The `T` a plug-in gets for suite `name` at `version`.
    ///
    /// # Safety
    /// `T` is that suite's struct; `in_data` a command's.
    unsafe fn taken<'a, T>(in_data: &ae::PF_InData, name: &[u8], version: u32) -> &'a T {
        let mut suite = std::ptr::null();
        // SAFETY: the host's basic suite, a NUL-terminated name, an out pointer.
        unsafe {
            let acquire = (*in_data.pica_basicP).AcquireSuite.unwrap();
            assert_eq!(acquire(name.as_ptr().cast(), version as i32, &mut suite), 0);
            &*suite.cast()
        }
    }

    /// An 8-bit SmartFX effect that works as Swarm Builder does: it takes its
    /// suites before it renders, and has layer 9 rendered only while it
    /// renders. The red it finds there goes through the compute cache, under a
    /// key of the project's timestamp, into its output's first pixel; that of
    /// its input's last pixel into the second.
    unsafe extern "C" fn late(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        const CLASS: &CStr = c"bae.test.late";
        unsafe extern "C" fn key(
            options: ae::AEGP_CCComputeOptionsRefconP,
            key: ae::AEGP_CCComputeKeyP,
        ) -> ae::A_Err {
            // SAFETY: the in-data below; the host's out value.
            unsafe {
                let i = &*options.cast::<ae::PF_InData>();
                let renders: &ae::AEGP_RenderSuite5 =
                    taken(i, ae::kAEGPRenderSuite, ae::kAEGPRenderSuiteVersion5);
                let hash: &ae::AEGP_HashSuite1 = taken(i, ae::kAEGPHashSuite, 1);
                let mut stamp: ae::AEGP_TimeStamp = std::mem::zeroed();
                renders.AEGP_GetCurrentTimestamp.unwrap()(&mut stamp);
                hash.AEGP_CreateHashFromPtr.unwrap()(4, stamp.a.as_ptr().cast(), key)
            }
        }
        unsafe extern "C" fn compute(
            options: ae::AEGP_CCComputeOptionsRefconP,
            value: *mut ae::AEGP_CCComputeValueRefconP,
        ) -> ae::A_Err {
            // SAFETY: the in-data below; every out value is a local.
            unsafe {
                let i = &*options.cast::<ae::PF_InData>();
                let own: &ae::AEGP_PFInterfaceSuite1 = taken(i, ae::kAEGPPFInterfaceSuite, 1);
                let layers: &ae::AEGP_LayerSuite9 =
                    taken(i, ae::kAEGPLayerSuite, ae::kAEGPLayerSuiteVersion9);
                let options: &ae::AEGP_LayerRenderOptionsSuite2 = taken(
                    i,
                    ae::kAEGPLayerRenderOptionsSuite,
                    ae::kAEGPLayerRenderOptionsSuiteVersion2,
                );
                let renders: &ae::AEGP_RenderSuite5 =
                    taken(i, ae::kAEGPRenderSuite, ae::kAEGPRenderSuiteVersion5);
                let (mut layer, mut comp) = (std::ptr::null_mut(), std::ptr::null_mut());
                own.AEGP_GetEffectLayer.unwrap()(i.effect_ref, &mut layer);
                layers.AEGP_GetLayerParentComp.unwrap()(layer, &mut comp);
                layers.AEGP_GetLayerFromLayerID.unwrap()(comp, 9, &mut layer);
                let (mut how, mut receipt) = (std::ptr::null_mut(), std::ptr::null_mut());
                options.AEGP_NewFromLayer.unwrap()(1, layer, &mut how);
                let render = renders.AEGP_RenderAndCheckoutLayerFrame.unwrap();
                let err = render(how, None, std::ptr::null_mut(), &mut receipt);
                options.AEGP_Dispose.unwrap()(how);
                if err != 0 {
                    return err;
                }
                let mut world = std::ptr::null_mut();
                renders.AEGP_GetReceiptWorld.unwrap()(receipt, &mut world);
                let red = world
                    .cast::<ae::PF_EffectWorld>()
                    .as_ref()
                    .map_or(0, |w| (*w.data).red);
                renders.AEGP_CheckinFrame.unwrap()(receipt);
                *value = usize::from(red) as _;
            }
            0
        }
        unsafe extern "C" fn delete(_: ae::AEGP_CCComputeValueRefconP) {}
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&*in_data, &mut *out_data);
            let cache =
                || -> &ae::AEGP_ComputeCacheSuite1 { taken(i, ae::kAEGPComputeCacheSuite, 1) };
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
                    let _: &ae::AEGP_LayerRenderOptionsSuite2 =
                        taken(i, ae::kAEGPLayerRenderOptionsSuite, 2);
                    let callbacks = ae::AEGP_ComputeCacheCallbacks {
                        generate_key: Some(key),
                        compute: Some(compute),
                        approx_size_value: None,
                        delete_compute_value: Some(delete),
                    };
                    return cache().AEGP_ClassRegister.unwrap()(CLASS.as_ptr(), &callbacks);
                }
                c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => {
                    let _: &ae::AEGP_LayerRenderOptionsSuite2 =
                        taken(i, ae::kAEGPLayerRenderOptionsSuite, 2);
                    let extra = &mut *extra.cast::<ae::PF_PreRenderExtra>();
                    let mut result: ae::PF_CheckoutResult = std::mem::zeroed();
                    let request = &(*extra.input).output_request;
                    let (now, scale) = (i.current_time, i.time_scale);
                    (*extra.cb).checkout_layer.unwrap()(
                        i.effect_ref,
                        0,
                        1,
                        request,
                        now,
                        1,
                        scale,
                        &mut result,
                    );
                    (*extra.output).result_rect = lrect(4, 2);
                    (*extra.output).max_result_rect = lrect(4, 2);
                }
                c if c == ae::PF_Cmd_SMART_RENDER as u32 => {
                    let extra = &mut *extra.cast::<ae::PF_SmartRenderExtra>();
                    let (mut input, mut out) = (std::ptr::null_mut(), std::ptr::null_mut());
                    (*extra.cb).checkout_layer_pixels.unwrap()(i.effect_ref, 1, &mut input);
                    (*extra.cb).checkout_output.unwrap()(i.effect_ref, &mut out);
                    // All of the input can be read.
                    assert_eq!(((*input).width, (*input).height), (4, 2));
                    let last = (*(*input).data.add(7)).red;
                    let (mut receipt, mut value) = (std::ptr::null_mut(), std::ptr::null_mut());
                    let err = cache().AEGP_ComputeIfNeededAndCheckout.unwrap()(
                        CLASS.as_ptr(),
                        in_data.cast(),
                        true,
                        &mut receipt,
                    );
                    if err != 0 {
                        return err;
                    }
                    cache().AEGP_GetReceiptComputeValue.unwrap()(receipt, &mut value);
                    cache().AEGP_CheckinComputeReceipt.unwrap()(receipt);
                    (*(*out).data).red = value as usize as u8;
                    (*(*out).data.add(1)).red = last;
                }
                _ => {}
            }
        }
        0
    }

    /// A plug-in that has a layer rendered only while it renders draws the frame again
    /// with it, and the next one has it from the start; what it made without the layer
    /// is not kept.
    #[test]
    fn layers_rendered_while_rendering_come_with_the_next_frame() {
        let dir = std::env::temp_dir().join(format!("bae-aex-late-{}", std::process::id()));
        let path = dir.join("Late.plugin");
        bae_aex_host::testing::effect_bundle(&path, "Late", "Late", 1);
        let descriptor = read_plugin(&path).unwrap().effects[0].clone();
        std::fs::remove_dir_all(dir).unwrap();
        #[cfg(unix)]
        let this = libloading::os::unix::Library::this();
        #[cfg(windows)]
        let this = libloading::os::windows::Library::this().unwrap();
        let module = Module::set_up(late, descriptor, this.into()).unwrap();
        let when = still_frame();
        let mut instance = module
            .instance(1, &when, [4, 2], &Default::default())
            .unwrap();
        let comp = [1, 9].map(|id| CompLayer {
            id,
            start: 0.0,
            in_point: 0.0,
            out_point: 5.0,
            stretch: 1.0,
            adjustment: false,
            three_d: false,
            kind: LayerKind::Av,
            to_world: Some(bae_aex_host::ipc::IDENTITY),
            effects: Vec::new(),
            streams: Vec::new(),
            facts: None,
            tree: None,
            text_outlines: Vec::new(),
            nested: None,
            definitions: Vec::new(),
            keys: None,
        });
        let context = |document| FrameContext {
            animation: Animation {
                document,
                ..Default::default()
            },
            ..Default::default()
        };
        // The layers BAE renders for the frame, what the plug-in made of them, and how
        // often it drew.
        let mut frame = |time, document, red: u8, send: bool| {
            let mut when = when;
            when.at.time = time;
            let context = context(document);
            let all = Rect::sized(4, 2);
            for drawn in 1.. {
                let eight = Depth::Eight;
                let pre = module
                    .bounds(&mut instance, &when, &[], all, None, eight, &comp, &context)
                    .unwrap();
                let mut below = [255, red, 0, 0].repeat(8);
                fn world(pixels: &mut [u8]) -> World<'_> {
                    World {
                        width: 4,
                        height: 2,
                        depth: Depth::Eight,
                        origin: [0, 0],
                        pixels,
                    }
                }
                let mut sent: Vec<_> = (pre.renders.iter().copied())
                    .zip([world(&mut below)])
                    .filter(|_| send)
                    .collect();
                let (mut input, mut output) = ([255, 77, 0, 0].repeat(8), [0; 32]);
                let ended = module.render(
                    &mut instance,
                    &when,
                    &[],
                    &mut world(&mut input),
                    &mut [],
                    &mut sent,
                    &comp,
                    &context,
                    &mut world(&mut output),
                );
                assert_eq!(output[5], 77);
                match ended {
                    Err(Error::NeedsTimes) => assert!(drawn < 9, "again and again"),
                    ended => {
                        let ended = ended.map_err(|e| e.to_string());
                        let layers = pre.renders.iter().map(|r| r.layer).collect::<Vec<_>>();
                        return (layers, ended.map(|()| output[1]), drawn);
                    }
                }
            }
            unreachable!()
        };
        assert_eq!(frame(0, 1, 50, true), (vec![9], Ok(50), 2));
        // The next frame gets it from the start. (It has what it computed, and asks for
        // no layer: the one after gets none.)
        assert_eq!(frame(1, 1, 50, true), (vec![9], Ok(50), 1));
        assert_eq!(frame(2, 1, 50, true), (vec![], Ok(50), 1));
        // The project changed: so may the layer have.
        assert_eq!(frame(2, 2, 60, true), (vec![9], Ok(60), 2));
        // Never sent: it is not drawn again for ever.
        let (_, ended, drawn) = frame(3, 3, 60, false);
        assert!(
            ended
                .unwrap_err()
                .contains("a layer render BAE did not send")
        );
        assert_eq!(drawn, 5);
    }

    /// How often [`keeps_its_input`] drew.
    static DREW: AtomicI32 = AtomicI32::new(0);

    /// An effect that keeps its input for as long as its state stays the same, as the
    /// LaForge effects do, and takes the Layer Render Options suite in its pre-render
    /// without having a layer rendered.
    unsafe extern "C" fn keeps_its_input(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        static KEPT: std::sync::Mutex<Option<([ae::A_long; 4], u8)>> = std::sync::Mutex::new(None);
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&*in_data, &mut *out_data);
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_SMART_RENDER as _;
                }
                c if c == ae::PF_Cmd_SMART_PRE_RENDER as u32 => {
                    let _: &ae::AEGP_LayerRenderOptionsSuite2 =
                        taken(i, ae::kAEGPLayerRenderOptionsSuite, 2);
                    let extra = &mut *extra.cast::<ae::PF_PreRenderExtra>();
                    let mut result: ae::PF_CheckoutResult = std::mem::zeroed();
                    let request = &(*extra.input).output_request;
                    let (now, scale) = (i.current_time, i.time_scale);
                    let checkout = (*extra.cb).checkout_layer.unwrap();
                    checkout(i.effect_ref, 0, 0, request, now, 1, scale, &mut result);
                    (*extra.output).result_rect = lrect(4, 2);
                    (*extra.output).max_result_rect = lrect(4, 2);
                }
                c if c == ae::PF_Cmd_SMART_RENDER as u32 => {
                    DREW.fetch_add(1, Ordering::Relaxed);
                    let extra = &mut *extra.cast::<ae::PF_SmartRenderExtra>();
                    let (mut input, mut out) = (std::ptr::null_mut(), std::ptr::null_mut());
                    (*extra.cb).checkout_layer_pixels.unwrap()(i.effect_ref, 0, &mut input);
                    (*extra.cb).checkout_output.unwrap()(i.effect_ref, &mut out);
                    let utils: &ae::PF_ParamUtilsSuite3 = taken(i, ae::kPFParamUtilsSuite, 3);
                    let mut state: ae::PF_State = std::mem::zeroed();
                    let ask = utils.PF_GetCurrentState.unwrap();
                    let (at, long) = (std::ptr::null(), std::ptr::null());
                    assert_eq!(ask(i.effect_ref, 0, at, long, &mut state), 0);
                    let mut kept = KEPT.lock().unwrap();
                    let red = match *kept {
                        Some((then, red)) if then == state.reservedAL => red,
                        _ => (*(*input).data).red,
                    };
                    *kept = Some((state.reservedAL, red));
                    (*(*out).data).red = red;
                }
                _ => {}
            }
        }
        0
    }

    /// What a plug-in keeps by the state of its input is of the input's pixels, and a
    /// frame is drawn once (AE 26.2.1: the LaForge effects showed only their watermark).
    #[test]
    fn what_is_kept_by_state_is_of_the_frames_pixels() {
        let module = super::dialog::tests::set_up("Keeps", keeps_its_input);
        let when = still_frame();
        let kept = bae_aex_host::ipc::Kept::default();
        let mut instance = module.instance(1, &when, [4, 2], &kept).unwrap();
        let (all, eight) = (Rect::sized(4, 2), Depth::Eight);
        let context = FrameContext::default();
        module
            .bounds(&mut instance, &when, &[], all, None, eight, &[], &context)
            .unwrap();
        fn world(pixels: &mut [u8]) -> World<'_> {
            World {
                width: 4,
                height: 2,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels,
            }
        }
        let (mut input, mut output) = ([255, 77, 0, 0].repeat(8), [0; 32]);
        module
            .render(
                &mut instance,
                &when,
                &[],
                &mut world(&mut input),
                &mut [],
                &mut [],
                &[],
                &context,
                &mut world(&mut output),
            )
            .unwrap();
        assert_eq!((output[1], DREW.load(Ordering::Relaxed)), (77, 1));
        module.forget(instance);
    }

    /// Pixels asked for at a depth they do not have: null, and no error, so a
    /// plug-in goes on to ask for the next depth (L3tt3rM4pp3r2).
    #[test]
    fn pixels_of_another_depth_are_null() {
        // SAFETY: all-zero is a valid PF_EffectWorld.
        let mut world: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
        make_world(2, 1, ARGB32, &mut world);
        let mut bytes = std::ptr::NonNull::<ae::PF_Pixel8>::dangling().as_ptr();
        let mut deep = std::ptr::NonNull::<ae::PF_Pixel16>::dangling().as_ptr();
        let mut float = std::ptr::NonNull::<ae::PF_PixelFloat>::dangling().as_ptr();
        let none = std::ptr::null_mut();
        // SAFETY: a world and out pointers.
        unsafe {
            assert_eq!(pixel_data16(&mut world, none, &mut deep), 0);
            assert_eq!(pixel_data_float(&mut world, none, &mut float), 0);
            assert_eq!(pixel_data8(&mut world, none, &mut bytes), 0);
            assert!(deep.is_null() && float.is_null());
            assert_eq!(bytes.cast(), world.data);
            free_world(&mut world);
        }
    }

    /// A world's memory goes on after its last row, as AE's does: what a
    /// plug-in writes a little past it is nobody else's.
    #[test]
    fn worlds_have_room_after_them() {
        for (w, h, format) in [(64, 64, ARGB32), (3, 2, ARGB64), (0, 5, ARGB128)] {
            // SAFETY: all-zero is a valid PF_EffectWorld.
            let mut world: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
            make_world(w, h, format, &mut world);
            // SAFETY: `make_world` hangs the pixels off `reserved0`.
            let pixels = unsafe { &*world.reserved0.cast::<Pixels>() };
            let used = world.rowbytes as usize * world.height as usize;
            assert!(pixels.layout.size() >= used + WORLD_SLACK);
            // SAFETY: inside the memory just measured.
            unsafe {
                let end = world.data.cast::<u8>().add(used);
                std::ptr::write_bytes(end, 0xAB, WORLD_SLACK);
                free_world(&mut world);
            }
        }
    }

    /// Without SmartFX: a picture 1 wider on the left and 2 on the right, 1 higher at
    /// the bottom, all of it 9 but for the input's pixels, where the host says they are.
    unsafe extern "C" fn larger(
        cmd: ae::PF_Cmd,
        i: *mut ae::PF_InData,
        o: *mut ae::PF_OutData,
        params: ae::PF_ParamList,
        output: *mut ae::PF_LayerDef,
        _: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the structs of the runner's calls, 8 bits a channel.
        unsafe {
            if cmd == ae::PF_Cmd_GLOBAL_SETUP as ae::PF_Cmd {
                (*o).out_flags = ae::PF_OutFlag_I_EXPAND_BUFFER as _;
            } else if cmd == ae::PF_Cmd_FRAME_SETUP as ae::PF_Cmd {
                // As large as its input it is without a word, and there are no pixels yet.
                let from = (**params).u.ld;
                assert!(from.data.is_null() && (*output).data.is_null());
                assert_eq!([(*o).width, (*o).height], [from.width, from.height]);
                ((*o).width, (*o).height) = (from.width + 3, from.height + 1);
                (*o).origin.h = 1;
            } else if cmd == ae::PF_Cmd_RENDER as ae::PF_Cmd {
                let (from, to) = ((**params).u.ld, *output);
                assert_eq!([from.origin_x, to.origin_x], [0, 0]);
                let bytes = (to.rowbytes * to.height) as usize;
                std::ptr::write_bytes(to.data.cast::<u8>(), 9, bytes);
                for y in 0..from.height {
                    let row = |w: &ae::PF_LayerDef, x: i32, y: i32| {
                        w.data.cast::<u8>().add((y * w.rowbytes + 4 * x) as usize)
                    };
                    let (ox, oy) = ((*i).output_origin_x, (*i).output_origin_y);
                    let at = row(&to, ox, y + oy);
                    std::ptr::copy_nonoverlapping(row(&from, 0, y), at, 4 * from.width as usize);
                }
            }
        }
        0
    }

    #[test]
    fn a_picture_larger_than_its_input_without_smartfx() {
        let dir = std::env::temp_dir().join(format!("bae-aex-larger-{}", std::process::id()));
        let path = dir.join("Larger.plugin");
        bae_aex_host::testing::effect_bundle(&path, "Larger", "Larger", 1);
        let descriptor = read_plugin(&path).unwrap().effects[0].clone();
        std::fs::remove_dir_all(dir).unwrap();
        #[cfg(unix)]
        let this = libloading::os::unix::Library::this();
        #[cfg(windows)]
        let this = libloading::os::windows::Library::this().unwrap();
        let module = Module::set_up(larger, descriptor, this.into()).unwrap();
        let when = still_frame();
        let mut instance = module
            .instance(1, &when, [4, 2], &Default::default())
            .unwrap();
        let context = FrameContext::default();
        let pre = module.bounds(
            &mut instance,
            &when,
            &[],
            Rect::sized(4, 2),
            None,
            Depth::Eight,
            &[],
            &context,
        );
        let all = Rect {
            left: -1,
            top: 0,
            right: 6,
            bottom: 3,
        };
        assert_eq!(pre.unwrap().bounds, all);
        let mut render = |r: Rect| {
            let mut input = [1u8; 4 * 2 * 4];
            let mut out = vec![5u8; (4 * r.width() * r.height()) as usize];
            let world = |pixels, origin: [i32; 2], width, height| World {
                width,
                height,
                depth: Depth::Eight,
                origin,
                pixels,
            };
            let drawn = module.render(
                &mut instance,
                &when,
                &[],
                &mut world(&mut input[..], [0, 0], 4, 2),
                &mut [],
                &mut [],
                &[],
                &context,
                &mut world(&mut out[..], [r.left, r.top], r.width(), r.height()),
            );
            drawn.unwrap();
            out.chunks(4).map(|p| p[1]).collect::<Vec<_>>()
        };
        let whole = [9, 1, 1, 1, 1, 9, 9].repeat(2);
        assert_eq!(render(all), [whole, vec![9; 7]].concat());
        // A part of it, and what is beyond it.
        let part = Rect {
            left: 3,
            top: 1,
            right: 8,
            bottom: 3,
        };
        assert_eq!(render(part), [1, 9, 9, 0, 0, 9, 9, 9, 0, 0]);
        // Masks leave a part of the layer; the plug-in gets all of it.
        let mut left = [1u8; 2 * 4];
        let mut out = [5u8; 7 * 3 * 4];
        let world = |pixels, origin: [i32; 2], width, height| World {
            width,
            height,
            depth: Depth::Eight,
            origin,
            pixels,
        };
        let drawn = module.render(
            &mut instance,
            &when,
            &[],
            &mut world(&mut left[..], [1, 1], 2, 1),
            &mut [],
            &mut [],
            &[],
            &context,
            &mut world(&mut out[..], [all.left, all.top], 7, 3),
        );
        drawn.unwrap();
        let red: Vec<_> = out.chunks(4).map(|p| p[1]).collect();
        let rows = [[9, 0, 0, 0, 0, 9, 9], [9, 0, 1, 1, 0, 9, 9], [9; 7]];
        assert_eq!(red, rows.concat());
        module.forget(instance);
    }

    /// Without SmartFX: a picture without its input's first column, drawn where the
    /// host says there is something to draw, as the input's pixels are counted.
    unsafe extern "C" fn inner(
        cmd: ae::PF_Cmd,
        i: *mut ae::PF_InData,
        o: *mut ae::PF_OutData,
        params: ae::PF_ParamList,
        output: *mut ae::PF_LayerDef,
        _: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the structs of the runner's calls, 8 bits a channel.
        unsafe {
            if cmd == ae::PF_Cmd_GLOBAL_SETUP as ae::PF_Cmd {
                (*o).out_flags = ae::PF_OutFlag_I_EXPAND_BUFFER as _;
            } else if cmd == ae::PF_Cmd_FRAME_SETUP as ae::PF_Cmd {
                (*o).width = (**params).u.ld.width - 1;
                (*o).origin.h = -1;
            } else if cmd == ae::PF_Cmd_RENDER as ae::PF_Cmd {
                let (area, to) = ((*i).extent_hint, *output);
                let all = to.extent_hint;
                assert_eq!([all.left, all.top, all.right, all.bottom], [1, 0, 4, 2]);
                for y in area.top..area.bottom {
                    for x in area.left..area.right {
                        let at = y * to.rowbytes + 4 * (x + (*i).output_origin_x);
                        to.data.cast::<u8>().add(at as usize + 1).write(7);
                    }
                }
            }
        }
        0
    }

    #[test]
    fn what_there_is_to_draw_is_told_in_the_inputs_pixels() {
        let dir = std::env::temp_dir().join(format!("bae-aex-inner-{}", std::process::id()));
        let path = dir.join("Inner.plugin");
        bae_aex_host::testing::effect_bundle(&path, "Inner", "Inner", 1);
        let descriptor = read_plugin(&path).unwrap().effects[0].clone();
        std::fs::remove_dir_all(dir).unwrap();
        #[cfg(unix)]
        let this = libloading::os::unix::Library::this();
        #[cfg(windows)]
        let this = libloading::os::windows::Library::this().unwrap();
        let module = Module::set_up(inner, descriptor, this.into()).unwrap();
        let when = still_frame();
        let mut instance = module
            .instance(1, &when, [4, 2], &Default::default())
            .unwrap();
        let (mut input, mut out) = ([1u8; 4 * 2 * 4], [0u8; 3 * 2 * 4]);
        let world = |pixels, origin: [i32; 2], width| World {
            width,
            height: 2,
            depth: Depth::Eight,
            origin,
            pixels,
        };
        let drawn = module.render(
            &mut instance,
            &when,
            &[],
            &mut world(&mut input[..], [0, 0], 4),
            &mut [],
            &mut [],
            &[],
            &FrameContext::default(),
            &mut world(&mut out[..], [1, 0], 3),
        );
        drawn.unwrap();
        // The last column too.
        assert_eq!(out.chunks(4).map(|p| p[1]).collect::<Vec<_>>(), [7; 6]);
        module.forget(instance);
    }

    /// What each command of a render without SmartFX was given: the size and place of its
    /// input and where in it something is, whether it had pixels, where the layer's corner
    /// is in it, and `num_params`, `serial_num` and `what_cpu`.
    type Given = ([i32; 4], [i32; 4], bool, [i32; 2], [i32; 3]);
    static GIVEN: std::sync::Mutex<Vec<(u32, Given)>> = std::sync::Mutex::new(Vec::new());

    /// Copies its input.
    unsafe extern "C" fn copies(
        cmd: ae::PF_Cmd,
        i: *mut ae::PF_InData,
        _: *mut ae::PF_OutData,
        params: ae::PF_ParamList,
        output: *mut ae::PF_LayerDef,
        _: *mut c_void,
    ) -> ae::PF_Err {
        let frame = [ae::PF_Cmd_FRAME_SETUP, ae::PF_Cmd_RENDER].contains(&(cmd as _));
        if !frame {
            return 0;
        }
        // SAFETY: the structs of the runner's calls, 8 bits a channel.
        unsafe {
            let (i, from) = (&*i, (**params).u.ld);
            let there = from.extent_hint;
            let given = (
                [from.width, from.height, from.origin_x, from.origin_y],
                [there.left, there.top, there.right, there.bottom],
                !from.data.is_null(),
                [i.pre_effect_source_origin_x, i.pre_effect_source_origin_y],
                [i.num_params, i.serial_num, i.what_cpu as i32],
            );
            GIVEN.lock().unwrap().push((cmd as u32, given));
            if cmd as u32 == ae::PF_Cmd_RENDER as u32 {
                let to = &*output;
                for y in 0..to.height.min(from.height) {
                    let row =
                        |w: &ae::PF_LayerDef| w.data.cast::<u8>().add((y * w.rowbytes) as usize);
                    let bytes = 4 * to.width.min(from.width) as usize;
                    std::ptr::copy_nonoverlapping(row(&from), row(to), bytes);
                }
            }
        }
        0
    }

    /// AE 26.2.1 gives a plug-in without SmartFX all of a masked layer, with nothing where
    /// the masks took it away, and says where there is something. (One that has SmartFX:
    /// [`a_masked_layer_is_as_large_as_its_layer`].)
    #[test]
    fn a_plug_in_without_smartfx_gets_all_of_a_masked_layer() {
        let module = super::dialog::tests::set_up("Copies", copies);
        let when = still_frame();
        let mut instance = module
            .instance(1, &when, [2, 1], &Default::default())
            .unwrap();
        // The masks leave the two pixels in the middle of the second row of 4 x 2.
        let (mut input, mut out) = ([7u8; 2 * 4], [9u8; 4 * 2 * 4]);
        let world = |pixels, origin: [i32; 2], [width, height]: [u32; 2]| World {
            width,
            height,
            depth: Depth::Eight,
            origin,
            pixels,
        };
        let drawn = module.render(
            &mut instance,
            &when,
            &[],
            &mut world(&mut input[..], [1, 1], [2, 1]),
            &mut [],
            &mut [],
            &[],
            &FrameContext::default(),
            &mut world(&mut out[..], [0, 0], [4, 2]),
        );
        drawn.unwrap();
        module.forget(instance);
        let red: Vec<_> = out.chunks(4).map(|p| p[1]).collect();
        assert_eq!(red, [0, 0, 0, 0, 0, 7, 7, 0]);
        let given = std::mem::take(&mut *GIVEN.lock().unwrap());
        let of = |cmd: u32| given.iter().find(|(c, _)| *c == cmd).unwrap().1;
        let layer = |pixels| {
            let numbers = [0, i32::MIN, 3];
            ([4, 2, 0, 0], [1, 1, 3, 2], pixels, [0; 2], numbers)
        };
        assert_eq!(of(ae::PF_Cmd_FRAME_SETUP as u32), layer(false));
        assert_eq!(of(ae::PF_Cmd_RENDER as u32), layer(true));
    }

    /// A simulation reads the layer of a layer parameter at every step up to
    /// the frame: it says so before it renders and gets each, one image where
    /// the layer did not change; a step it did not get fails the frame.
    #[test]
    fn a_layer_parameters_layer_at_the_steps_before() {
        let dir = std::env::temp_dir().join(format!("bae-aex-steps-{}", std::process::id()));
        let path = dir.join("Steps.plugin");
        bae_aex_host::testing::effect_bundle(&path, "Steps", "Steps", 1);
        let descriptor = read_plugin(&path).unwrap().effects[0].clone();
        std::fs::remove_dir_all(dir).unwrap();
        #[cfg(unix)]
        let this = libloading::os::unix::Library::this();
        #[cfg(windows)]
        let this = libloading::os::windows::Library::this().unwrap();
        let module = Module::set_up(steps, descriptor, this.into()).unwrap();
        let when = When {
            at: FrameTime {
                time: 9,
                step: 1,
                scale: 30,
            },
            ..still_frame()
        };
        let mut instance = module
            .instance(1, &when, [4, 2], &Default::default())
            .unwrap();
        let values = [ParamValue::Layer(9)];
        let pre = module
            .bounds(
                &mut instance,
                &when,
                &values,
                Rect::sized(4, 2),
                None,
                Depth::Eight,
                &[],
                &FrameContext::default(),
            )
            .unwrap();
        let at = |time| LayerTime { time, scale: 30 };
        assert_eq!(pre.times, [(1, at(8)), (1, at(7)), (1, at(6))]);
        fn world(pixels: &mut [u8]) -> World<'_> {
            World {
                width: 4,
                height: 2,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels,
            }
        }
        // Red (the second byte): 1 now and one step before, 2 before that, and
        // nothing yet at the first step.
        let layer = |red: u8| [255, red, 0, 0].repeat(8);
        let (mut input, mut now, mut before) = (layer(0), layer(1), layer(2));
        let mut none = [];
        let mut out = layer(0);
        let mut render = |same: Vec<(u32, u32, LayerTime)>| {
            let empty = World {
                width: 0,
                height: 0,
                ..world(&mut none)
            };
            let result = module.render(
                &mut instance,
                &when,
                &values,
                &mut world(&mut input),
                &mut [
                    (1, at(9), world(&mut now)),
                    (1, at(7), world(&mut before)),
                    (1, at(6), empty),
                ],
                &mut [],
                &[],
                &FrameContext {
                    same,
                    ..FrameContext::default()
                },
                &mut world(&mut out),
            );
            result.map(|_| out[1])
        };
        assert_eq!(
            render(vec![(0, 1, at(8))]).unwrap(),
            1 + (1 << 2) + (2 << 4)
        );
        let why = render(Vec::new()).unwrap_err().to_string();
        assert!(why.contains("not rendered"), "{why}");
        module.forget(instance);
    }

    /// Before its layer starts a SmartFX effect gets nothing, without an error
    /// (AI Relight looks at the frames before the first); a time BAE has not
    /// been asked for yet is noted. So with the layer of a layer parameter.
    #[test]
    fn the_layer_before_it_starts_has_no_pixels() {
        let (mut pixels, mut other, mut none) = ([255u8; 32], [128u8; 8], []);
        let world = |width, height, pixels| World {
            width,
            height,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels,
        };
        let mut empty = world(0, 0, &mut none[..]);
        let mut before = world(2, 1, &mut other[..]);
        let at = |time| LayerTime { time, scale: 30 };
        let when = still_frame();
        Call::running_frame(
            when,
            &mut world(4, 2, &mut pixels[..]),
            &mut [],
            &[],
            false,
            |call| {
                // SAFETY: all-zero is a valid PF_ParamDef: a layer.
                call.frame.as_mut().unwrap().defs = vec![unsafe { std::mem::zeroed() }; 5];
                let frame = call.frame.as_mut().unwrap();
                frame.others.push((0, at(-1), empty.layer()));
                frame.layer_ids.push((3, 9));
                frame.others.push((3, at(-1), before.layer()));
                let effect: ae::PF_ProgPtr = (&raw mut *call).cast();
                let checkout = |index: i32, time: i32| {
                    // SAFETY: all-zero is a valid PF_CheckoutResult.
                    let mut result: ae::PF_CheckoutResult = unsafe { std::mem::zeroed() };
                    let mut pixels = std::ptr::null_mut();
                    // SAFETY: a running frame's call and out structs.
                    let errors = unsafe {
                        [
                            checkout_layer(
                                effect,
                                index,
                                100 * index + time,
                                std::ptr::null(),
                                time,
                                1,
                                30,
                                &mut result,
                            ),
                            checkout_layer_pixels(effect, 100 * index + time, &mut pixels),
                        ]
                    };
                    let r = result.result_rect;
                    (errors, [r.left, r.top, r.right, r.bottom], pixels.is_null())
                };
                let ok = ae::PF_Err_NONE as ae::PF_Err;
                assert_eq!(checkout(0, -1), ([ok, ok], [0; 4], true));
                assert_eq!(call.unsupported(), None);
                assert_eq!(checkout(3, -1), ([ok, ok], [0, 0, 2, 1], false));
                // A layer parameter set to none.
                assert_eq!(checkout(4, -1), ([ok, ok], [0; 4], true));
                let (errors, rect, _) = checkout(0, -2);
                assert_eq!((errors[0], rect), (ok, [0, 0, 4, 2]));
                assert_ne!(errors[1], ok);
                assert_eq!(checkout(3, -2).0[0], ok);
                let wanted = &call.frame.as_ref().unwrap().wanted;
                assert_eq!(*wanted, [(0, at(-2)), (3, at(-2))]);
            },
        );
    }

    /// AE 26.2.1 refuses to check out what is not a layer.
    #[test]
    fn only_layers_are_checked_out() {
        let mut pixels = [0u8; 4 * 2 * 4];
        let mut input = World {
            width: 4,
            height: 2,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels[..],
        };
        // SAFETY: all-zero is a valid PF_ParamDef: a layer.
        let mut defs: [ae::PF_ParamDef; 3] = unsafe { std::mem::zeroed() };
        defs[2].param_type = ae::PF_Param_FLOAT_SLIDER;
        Call::running_frame(still_frame(), &mut input, &mut [], &[], false, |call| {
            call.frame.as_mut().unwrap().defs = defs.to_vec();
            let effect: ae::PF_ProgPtr = (&raw mut *call).cast();
            let checkout = |index| {
                // SAFETY: all-zero is a valid request and result; a running frame.
                unsafe {
                    let request: ae::PF_RenderRequest = std::mem::zeroed();
                    let mut result: ae::PF_CheckoutResult = std::mem::zeroed();
                    result.ref_width = 77;
                    let err = checkout_layer(effect, index, 5, &request, 0, 1, 30, &mut result);
                    (err, result.ref_width, result.par.num)
                }
            };
            let refused = ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err;
            assert_eq!(checkout(0), (0, 4, 1));
            // A layer parameter without a layer: there, and nothing.
            assert_eq!(checkout(1), (0, 0, 0));
            assert_eq!(checkout(2), (refused, 77, 0));
            assert_eq!(checkout(9), (refused, 77, 0));
        });
    }

    /// A picture AE has no buffers for is an error, not that much memory.
    #[test]
    fn a_picture_past_the_largest_is_refused() {
        static VAST: std::sync::Mutex<[i32; 3]> = std::sync::Mutex::new([0; 3]);
        unsafe extern "C" fn vast(
            cmd: ae::PF_Cmd,
            _: *mut ae::PF_InData,
            o: *mut ae::PF_OutData,
            _: ae::PF_ParamList,
            _: *mut ae::PF_LayerDef,
            _: *mut c_void,
        ) -> ae::PF_Err {
            // SAFETY: the runner's own struct.
            let o = unsafe { &mut *o };
            if cmd == ae::PF_Cmd_GLOBAL_SETUP as ae::PF_Cmd {
                o.out_flags = ae::PF_OutFlag_I_EXPAND_BUFFER as _;
            } else if cmd == ae::PF_Cmd_FRAME_SETUP as ae::PF_Cmd {
                [o.width, o.height, o.origin.h] = *VAST.lock().unwrap();
            }
            0
        }
        let dir = std::env::temp_dir().join(format!("bae-aex-vast-{}", std::process::id()));
        let path = dir.join("Vast.plugin");
        bae_aex_host::testing::effect_bundle(&path, "Vast", "Vast", 1);
        let descriptor = read_plugin(&path).unwrap().effects[0].clone();
        std::fs::remove_dir_all(dir).unwrap();
        #[cfg(unix)]
        let this = libloading::os::unix::Library::this();
        #[cfg(windows)]
        let this = libloading::os::windows::Library::this().unwrap();
        let module = Module::set_up(vast, descriptor, this.into()).unwrap();
        let size = |said: [i32; 3]| {
            *VAST.lock().unwrap() = said;
            let when = still_frame();
            let mut instance = module
                .instance(1, &when, [4, 2], &Default::default())
                .unwrap();
            let (all, depth) = (Rect::sized(4, 2), Depth::Eight);
            let context = FrameContext::default();
            let pre = module.bounds(&mut instance, &when, &[], all, None, depth, &[], &context);
            module.forget(instance);
            pre.map(|p| p.bounds.width())
        };
        assert_eq!(size([30_000, 2, 0]).unwrap(), 30_000);
        for said in [
            [30_001, 2, 0],
            [4, i32::MAX, 0],
            [30_000, 2, i32::MIN],
            [30_000, 2, -i32::MAX],
        ] {
            let why = size(said).unwrap_err().to_string();
            assert!(why.contains("it asked for a picture"), "{why}");
        }
    }

    /// Masks leave a part of the layer: the layer is as large as before.
    #[test]
    fn a_masked_layer_is_as_large_as_its_layer() {
        let mut pixels = [7u8; 2 * 4];
        let mut input = World {
            width: 2,
            height: 1,
            depth: Depth::Eight,
            origin: [1, 1],
            pixels: &mut pixels[..],
        };
        // (The layer of `still_frame` is 4 x 2.)
        Call::running_frame(still_frame(), &mut input, &mut [], &[], false, |call| {
            // SAFETY: all-zero is a valid PF_ParamDef: a layer.
            call.frame.as_mut().unwrap().defs = vec![unsafe { std::mem::zeroed() }];
            let effect: ae::PF_ProgPtr = (&raw mut *call).cast();
            // SAFETY: all-zero structs are valid; a running frame's call; the world's rows.
            unsafe {
                let mut result: ae::PF_CheckoutResult = std::mem::zeroed();
                let whole = ae::PF_RenderRequest {
                    rect: lrect(9, 9),
                    ..std::mem::zeroed()
                };
                assert_eq!(
                    checkout_layer(effect, 0, 1, &whole, 0, 1, 30, &mut result),
                    0
                );
                let r = result.result_rect;
                assert_eq!([r.left, r.top, r.right, r.bottom], [1, 1, 3, 2]);
                assert_eq!([result.ref_width, result.ref_height], [4, 2]);
                assert_eq!(result.solid, 0);
                // At half resolution the layer is as large as ever.
                let frame = call.frame.as_mut().unwrap();
                (frame.when.scale, frame.when.layer.solid) = (0.5, true);
                let effect: ae::PF_ProgPtr = (&raw mut *call).cast();
                let err = checkout_layer(effect, 0, 2, &whole, 0, 1, 30, &mut result);
                let size = [result.ref_width, result.ref_height];
                assert_eq!((err, size, result.solid), (0, [4, 2], 1));
                call.frame.as_mut().unwrap().when.scale = 1.0;
                let effect: ae::PF_ProgPtr = (&raw mut *call).cast();
                let mut def: ae::PF_ParamDef = std::mem::zeroed();
                assert_eq!(checkout_param(effect, 0, 0, 1, 30, &mut def), 0);
                let world = def.u.ld;
                assert_eq!([world.width, world.height, world.origin_x], [4, 2, 0]);
                let red = |x: i32, y: i32| {
                    *world
                        .data
                        .cast::<u8>()
                        .add((y * world.rowbytes + 4 * x + 1) as usize)
                };
                let rows = [0, 1].map(|y| [0, 1, 2, 3].map(|x| red(x, y)));
                assert_eq!(rows, [[0; 4], [0, 7, 7, 0]]);
            }
        });
    }

    /// Parameters an effect does not have, as AE 26.2.1 checks them out (the
    /// probe, every command and depth): no error, an empty definition, and
    /// one without data right after the effect's own. What the plug-in had
    /// there is gone (Red Giant Universe kept and freed it).
    #[test]
    fn parameters_there_are_not() {
        let mut pixels = [0u8; 32];
        let mut input = World {
            width: 4,
            height: 2,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels,
        };
        Call::running_frame(still_frame(), &mut input, &mut [], &[], false, |call| {
            let count = call.frame.as_ref().unwrap().defs.len() as ae::PF_ParamIndex;
            let effect: ae::PF_ProgPtr = (&raw mut *call).cast();
            for (index, kind) in [
                (count, ae::PF_Param_NO_DATA),
                (count + 1, 0),
                (1000, 0),
                (-1, 0),
            ] {
                // SAFETY: a definition of ours, painted; a running frame's call.
                unsafe {
                    let mut def: ae::PF_ParamDef = std::mem::zeroed();
                    std::ptr::write_bytes(&raw mut def, 0xCD, 1);
                    assert_eq!(checkout_param(effect, index, 0, 1, 30, &mut def), 0);
                    assert_eq!(def.param_type, kind as ae::PF_ParamType, "{index}");
                    def.param_type = 0;
                    let bytes = std::slice::from_raw_parts(
                        (&raw const def).cast::<u8>(),
                        size_of::<ae::PF_ParamDef>(),
                    );
                    assert!(bytes.iter().all(|b| *b == 0), "{index}");
                    assert_eq!(checkin_param(effect, &mut def), 0);
                }
            }
        });
    }

    /// What AE 26.2.1 makes of definitions before it hands them out.
    #[test]
    fn definitions_are_given_as_ae_does() {
        let of = |kind: i64, flags: i64| {
            // SAFETY: all-zero is a valid PF_ParamDef.
            let mut def: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
            (def.uu.id, def.param_type, def.flags) = (5, kind as _, flags as _);
            def.name_do_not_use_directly[0] = b'N' as _;
            let given = as_given(&def);
            let out = as_checked_out(&given);
            // SAFETY: a number either way.
            let id = unsafe { given.uu.id };
            let name = |d: &ae::PF_ParamDef| d.name_do_not_use_directly[0] != 0;
            assert!(name(&given));
            (
                [id, given.flags, given.ui_flags],
                (out.param_type as i64, out.flags, name(&out)),
            )
        };
        let supervise = ae::PF_ParamFlag_SUPERVISE as i64;
        let cases = [
            (
                ae::PF_Param_FLOAT_SLIDER as i64,
                0,
                [0, 0, 0],
                (10, 0, true),
            ),
            (
                ae::PF_Param_CHECKBOX as i64,
                0,
                [0, 0x800, 0],
                (4, 0x800, true),
            ),
            (ae::PF_Param_LAYER as i64, 0, [0, 0xa, 0], (0, 0, false)),
            (
                ae::PF_Param_GROUP_END as i64,
                0,
                [0, 0xa, 8],
                (14, 0, false),
            ),
            (ae::PF_Param_PATH as i64, 0, [0, 0xa, 0], (12, 0xa, true)),
            (
                ae::PF_Param_BUTTON as i64,
                supervise,
                [0, 0x84a, 0],
                (0, 0, false),
            ),
        ];
        for (kind, flags, given, out) in cases {
            assert_eq!(of(kind, flags), (given, out), "kind {kind}");
        }
    }

    /// AE 26.2.1: a plug-in gets the part of its layer it asks for, as big as
    /// that and at its place, and hears how big the layer is. Pixel Sorter 4
    /// takes its input and its output for equally big: with a layer larger
    /// than its comp it sorted the wrong rows.
    #[test]
    fn a_plug_in_gets_what_it_asks_for_of_a_layer() {
        let mut pixels: Vec<u8> = (0..4 * 3 * 4).collect();
        let mut input = World {
            width: 4,
            height: 3,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels[..],
        };
        let mut when = still_frame();
        when.layer.bounds = [0.0, 0.0, 4.0, 3.0];
        Call::running_frame(when, &mut input, &mut [], &[], false, |call| {
            let effect: ae::PF_ProgPtr = (&raw mut *call).cast();
            let checkout = |id: i32, [left, top, right, bottom]: [i32; 4]| {
                let rect = ae::PF_LRect {
                    left,
                    top,
                    right,
                    bottom,
                };
                let request = ae::PF_RenderRequest {
                    rect,
                    // SAFETY: all-zero is a valid PF_RenderRequest.
                    ..unsafe { std::mem::zeroed() }
                };
                // SAFETY: all-zero is a valid PF_CheckoutResult.
                let mut result: ae::PF_CheckoutResult = unsafe { std::mem::zeroed() };
                let mut world = std::ptr::null_mut();
                // SAFETY: a running frame's call and out structs.
                let world = unsafe {
                    let e = checkout_layer(effect, 0, id, &request, 0, 1, 30, &mut result);
                    assert_eq!(e, 0);
                    assert_eq!(checkout_layer_pixels(effect, id, &mut world), 0);
                    &*world
                };
                let r = result.result_rect;
                let max = result.max_result_rect;
                assert_eq!([max.left, max.top, max.right, max.bottom], [0, 0, 4, 3]);
                assert_eq!([result.ref_width, result.ref_height], [4, 3]);
                // SAFETY: the world's rows.
                let rows = (0..world.height).map(|y| unsafe {
                    let row = world.data.cast::<u8>().add((y * world.rowbytes) as usize);
                    std::slice::from_raw_parts(row, 4 * world.width as usize).to_vec()
                });
                (
                    [r.left, r.top, r.right, r.bottom],
                    [world.origin_x, world.origin_y, world.width, world.height],
                    world.rowbytes,
                    rows.collect::<Vec<_>>(),
                )
            };
            let (rect, place, rowbytes, rows) = checkout(1, [1, 1, 3, 9]);
            // In the rows of the whole (AE 26.2.1).
            assert_eq!((rect, place, rowbytes), ([1, 1, 3, 3], [1, 1, 2, 2], 16));
            assert_eq!(rows[0], (20..28).collect::<Vec<u8>>());
            assert_eq!(rows[1], (36..44).collect::<Vec<u8>>());
            let (rect, place, rowbytes, _) = checkout(2, [-9, -9, 9, 9]);
            assert_eq!((rect, place, rowbytes), ([0, 0, 4, 3], [0, 0, 4, 3], 16));
            // Beside the layer.
            let (rect, place, ..) = checkout(3, [5, 0, 9, 3]);
            assert_eq!((rect, place), ([0; 4], [0; 4]));
        });
    }

    /// As AE 26.2.1 makes them, at every depth.
    #[test]
    fn a_new_world_has_ae_s_rows_flags_and_limits() {
        // SAFETY: all-zero is a valid PF_EffectWorld; the suite's functions
        // with a world of our own.
        unsafe {
            // A kind of pixels it does not make.
            let mut w: ae::PF_EffectWorld = std::mem::zeroed();
            let bgra = ae::PF_PixelFormat_BGRA32 as _;
            assert_eq!(
                suite_new_world(std::ptr::null_mut(), 5, 3, 1, bgra, &mut w),
                3
            );
            assert!(w.data.is_null());
            for (format, flags, rows) in [
                (
                    ARGB32,
                    0,
                    [(1, 64), (17, 128), (33, 192), (100, 448), (1921, 7744)],
                ),
                (
                    ARGB64,
                    0x1000001,
                    [(1, 64), (17, 192), (33, 320), (100, 832), (1921, 15424)],
                ),
                (
                    ARGB128,
                    0x2000000,
                    [(1, 64), (17, 320), (33, 576), (100, 1600), (1921, 30784)],
                ),
            ] {
                let null = std::ptr::null_mut();
                for (width, row) in rows {
                    let mut w: ae::PF_EffectWorld = std::mem::zeroed();
                    assert_eq!(suite_new_world(null, width, 2, 1, format as _, &mut w), 0);
                    assert_eq!((w.rowbytes, w.world_flags as u32), (row, flags));
                    assert_eq!([w.width, w.height], [width, 2]);
                    assert_eq!(w.data as usize % 64, 0);
                    assert_eq!(world_format(&w), format);
                    assert_eq!(suite_dispose_world(null, &mut w), 0);
                    assert!(w.data.is_null());
                    assert_eq!([w.width, w.height, w.rowbytes], [0; 3]);
                }
                for (width, height) in [(0, 5), (5, 0), (-1, 5), (30001, 1)] {
                    let mut w: ae::PF_EffectWorld = std::mem::zeroed();
                    let err = suite_new_world(null, width, height, 1, format as _, &mut w);
                    assert_eq!(err, ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
                    assert!(w.data.is_null());
                    // AE looks at the format first.
                    let err = suite_new_world(null, width, height, 1, 7, &mut w);
                    assert_eq!(err, ae::A_Err_PARAMETER as ae::PF_Err);
                }
            }
        }
    }

    #[test]
    fn resolutions_and_pixel_shapes_are_ae_s_fractions() {
        let of = |r: ae::PF_RationalScale| (r.num, r.den as i32);
        assert_eq!(of(downsample(1.0)), (1, 1));
        assert_eq!(of(downsample(0.5)), (1, 2));
        assert_eq!(of(downsample(1.0 / 3.0)), (1, 3));
        assert_eq!(of(downsample(0.25)), (1, 4));
        assert_eq!(of(aspect_ratio(1.0)), (1, 1));
        assert_eq!(of(aspect_ratio(2.0)), (2, 1));
        assert_eq!(of(aspect_ratio(1.0940170940171)), (768, 702));
        assert_eq!(of(aspect_ratio(10.0 / 11.0)), (10, 11));
        assert_eq!(of(aspect_ratio(1.25)), (5, 4));
    }

    /// Nothing of a layer that does not begin at 0: a world without pixels.
    #[test]
    fn an_empty_part_of_a_layer_has_no_pixels() {
        let mut pixels = [9u8; 4 * 3 * 4];
        let mut input = World {
            width: 4,
            height: 3,
            depth: Depth::Eight,
            origin: [19, 7],
            pixels: &mut pixels[..],
        };
        Call::running_frame(still_frame(), &mut input, &mut [], &[], false, |call| {
            let effect: ae::PF_ProgPtr = (&raw mut *call).cast();
            // SAFETY: all-zero is a valid request (of nothing) and result; a
            // running frame's call and out structs.
            unsafe {
                let request: ae::PF_RenderRequest = std::mem::zeroed();
                let mut result: ae::PF_CheckoutResult = std::mem::zeroed();
                assert_eq!(
                    checkout_layer(effect, 0, 1, &request, 0, 1, 30, &mut result),
                    0
                );
                let mut world = std::ptr::null_mut();
                assert_eq!(checkout_layer_pixels(effect, 1, &mut world), 0);
                assert_eq!([(*world).width, (*world).height], [0, 0]);
            }
        });
    }

    /// What a plug-in may get wrong is an error, not the end of the runner.
    #[test]
    fn iterating_into_nothing_and_handles_without_room_are_errors() {
        unsafe extern "C" fn never(
            _: *mut c_void,
            _: ae::A_long,
            _: ae::A_long,
            _: *mut ae::PF_Pixel,
            _: *mut ae::PF_Pixel,
        ) -> ae::PF_Err {
            panic!("there is no pixel")
        }
        let null = std::ptr::null_mut::<c_void>();
        // SAFETY: null worlds are errors; handles of our own.
        unsafe {
            let err = iterate8(
                null.cast(),
                0,
                0,
                null.cast(),
                null.cast(),
                null,
                Some(never),
                null.cast(),
            );
            assert_ne!(err, 0);
            assert!(host_new_handle(u64::MAX / 2).is_null());
            let mut h = host_new_handle(3);
            assert_ne!(host_resize_handle(u64::MAX / 2, &mut h), 0);
            assert_eq!(host_get_handle_size(h), 3);
            host_dispose_handle(h);
        }
    }

    /// PF World Suite v1's new_world takes flags (v2's a clear flag and a
    /// pixel format): each version gets its own table.
    #[test]
    fn each_world_suite_version_has_its_own_new_world() {
        let v1 = acquired(ae::kPFWorldSuite, ae::kPFWorldSuiteVersion1).unwrap();
        // SAFETY: the table acquire_suite gave for version 1.
        let v1 = unsafe { &*v1.cast::<ae::PF_WorldSuite1>() };
        // SAFETY: all-zero is a valid PF_EffectWorld.
        let mut world: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
        let deep = ae::PF_NewWorldFlag_DEEP_PIXELS as ae::PF_NewWorldFlags;
        // SAFETY: an out world, disposed below.
        unsafe {
            assert_eq!(
                v1.new_world.unwrap()(std::ptr::null_mut(), 4, 2, deep, &mut world),
                0
            );
        }
        assert_eq!(
            (world.width, world.height, world_format(&world)),
            (4, 2, ARGB64)
        );
        // SAFETY: the world new_world made.
        unsafe { v1.dispose_world.unwrap()(std::ptr::null_mut(), &mut world) };
        assert!(acquired(ae::kPFWorldSuite, ae::kPFWorldSuiteVersion2).is_some());
        assert!(acquired(ae::kPFWorldSuite, 3).is_none());
    }

    /// The suites added for plug-ins' render-time calls are there.
    #[test]
    fn render_time_suites_are_given() {
        for (name, version) in [
            (
                &ae::kPFColorCallbacksSuite[..],
                ae::kPFColorCallbacksSuiteVersion1,
            ),
            (
                ae::kPFColorCallbacks16Suite,
                ae::kPFColorCallbacks16SuiteVersion1,
            ),
            (
                ae::kPFColorCallbacksFloatSuite,
                ae::kPFColorCallbacksFloatSuiteVersion1,
            ),
            (ae::kPFPointParamSuite, ae::kPFPointParamSuiteVersion1),
            (ae::kPFAngleParamSuite, ae::kPFAngleParamSuiteVersion1),
            (ae::kPFAdvItemSuite, ae::kPFAdvItemSuiteVersion1),
        ] {
            assert!(
                acquired(name, version).is_some(),
                "{}",
                String::from_utf8_lossy(name)
            );
        }
        let adv = acquired(ae::kPFAdvItemSuite, ae::kPFAdvItemSuiteVersion1).unwrap();
        // SAFETY: the table acquire_suite gave.
        let adv = unsafe { &*adv.cast::<ae::PF_AdvItemSuite1>() };
        let mut on = 0;
        // SAFETY: an out value.
        unsafe { adv.PF_EffectIsActiveOrEnabled.unwrap()(std::ptr::null_mut(), &mut on) };
        assert_eq!(on, 1);
    }

    #[cfg(windows)]
    #[test]
    fn main_window_is_valid_hidden_and_stable() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible};

        let query = || {
            let mut window: *mut c_void = std::ptr::null_mut();
            // SAFETY: the callback writes one HWND to the local slot.
            let err = unsafe {
                get_platform_data(
                    std::ptr::null_mut(),
                    ae::PF_PlatData_MAIN_WND as _,
                    (&raw mut window).cast(),
                )
            };
            assert_eq!(err, ae::PF_Err_NONE as ae::PF_Err);
            window
        };
        let window = query();
        assert!(!window.is_null());
        assert_eq!(window, query());
        // SAFETY: both calls only inspect the handle returned by the runner.
        unsafe {
            assert_ne!(IsWindow(window), 0);
            assert_eq!(IsWindowVisible(window), 0);
        }
    }

    #[cfg(windows)]
    #[test]
    fn resource_instance_is_the_loaded_dll() {
        use libloading::os::windows::Library;

        let path =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\kernel32.dll");
        let dll = Library::open_already_loaded(&path).unwrap();
        let _one = ONE_CALL.lock().unwrap_or_else(|e| e.into_inner());
        let old = PLUGIN_PATHS.lock().unwrap().replace((path.clone(), path));
        let mut instance: *mut c_void = std::ptr::null_mut();
        // SAFETY: this query only needs the loaded module and an HINSTANCE slot.
        let err = unsafe {
            get_platform_data(
                std::ptr::null_mut(),
                ae::PF_PlatData_RES_DLLINSTANCE as _,
                (&raw mut instance).cast(),
            )
        };
        *PLUGIN_PATHS.lock().unwrap() = old;
        let expected = dll.into_raw();
        // SAFETY: put the owned reference back under libloading's management.
        let _dll = unsafe { Library::from_raw(expected) };
        assert_eq!(err, ae::PF_Err_NONE as ae::PF_Err);
        assert_eq!(instance as isize, expected);
    }

    /// A plug-in's own path in the system's text (some go by their file's name).
    #[test]
    fn a_narrow_path_is_the_systems_text() {
        let ends = |bytes: &[u8]| [bytes, &[0]].concat();
        let glow = r"C:\Plug-ins\发光FG.aex";
        if cfg!(windows) {
            // Simplified Chinese (its names as they are in Continuum's library), and Western
            // European, whatever this system has.
            let mut chinese = br"C:\Plug-ins\".to_vec();
            chinese.extend([0xb7, 0xa2, 0xb9, 0xe2]);
            chinese.extend(b"FG.aex");
            assert_eq!(narrow_path(glow, 936), Some(ends(&chinese)));
            assert_eq!(narrow_path(glow, 1252), None);
            assert_eq!(cut_path(glow, 1252), ends(br"C:\Plug-ins\??FG.aex"));
            let western = [b"C:\\Fl".as_slice(), &[0xfc], b"ssig.aex"].concat();
            assert_eq!(narrow_path("C:\\Flüssig.aex", 1252), Some(ends(&western)));
            // (Windows would put an "o" there.)
            assert_eq!(narrow_path("C:\\Glōw.aex", 1252), None);
            assert_eq!(cut_path("C:\\Glōw.aex", 1252), ends(b"C:\\Gl?w.aex"));
            assert_eq!(cut_path("C:\\Glow 🌟.aex", 936), ends(b"C:\\Glow ?.aex"));
            // Two bytes a character: no half of one at the end.
            let long = format!("C:\\{}", "发".repeat(200));
            assert_eq!(cut_path(&long, 936).len(), 3 + 2 * 128 + 1);
        } else {
            assert_eq!(own_path(Path::new(glow)), ends(glow.as_bytes()));
        }
        let long = "x".repeat(259);
        assert_eq!(narrow_path(&long, CP_ACP), Some(ends(long.as_bytes())));
        assert_eq!(narrow_path(&format!("{long}x"), CP_ACP), None);
        assert_eq!(cut_path(&format!("{long}x"), CP_ACP), ends(long.as_bytes()));
    }

    /// As plug-ins ask for it: never an error, and it leads to the file where there is a way.
    #[test]
    fn a_plug_in_is_told_its_path() {
        let _one = ONE_CALL.lock().unwrap_or_else(|e| e.into_inner());
        let ask = |path: &Path, which: u32| {
            let paths = (path.to_owned(), path.to_owned());
            let old = PLUGIN_PATHS.lock().unwrap().replace(paths);
            let mut said = [0xaa55_u16; 260];
            let (none, data) = (std::ptr::null_mut(), said.as_mut_ptr().cast());
            // SAFETY: a buffer of 260 units.
            let err = unsafe { get_platform_data(none, which as ae::PF_PlatDataID, data) };
            *PLUGIN_PATHS.lock().unwrap() = old;
            assert_eq!(err, ae::PF_Err_NONE as ae::PF_Err);
            said
        };
        let narrow = |path: &Path, which: u32| {
            let bytes: Vec<u8> = ask(path, which)
                .iter()
                .flat_map(|u| u.to_ne_bytes())
                .collect();
            from_platform_text(CStr::from_bytes_until_nul(&bytes).unwrap().to_bytes())
        };
        let folder = std::env::temp_dir().join(format!("bae-aex-path-{}", std::process::id()));
        let named = folder.join("发光 Glōw 🌟");
        std::fs::create_dir_all(&named).unwrap();
        let (plain, other) = (folder.join("Glow Darks.aex"), named.join("Glow.aex"));
        let long = folder.join("x".repeat(300));
        for file in [&plain, &other] {
            std::fs::write(file, file.to_str().unwrap()).unwrap();
        }
        for which in [
            ae::PF_PlatData_EXE_FILE_PATH_DEPRECATED as u32,
            ae::PF_PlatData_RES_FILE_PATH_DEPRECATED as u32,
        ] {
            assert_eq!(narrow(&plain, which), plain.to_str().unwrap());
            // (Some disks keep no short names.)
            let said = narrow(&other, which);
            let read = std::fs::read_to_string(&said);
            let there = read.is_ok_and(|text| text == other.to_str().unwrap());
            assert!(there || cfg!(windows) && said.contains('?'), "{said}");
            println!("{} is told as {said}", other.display());
            assert!(long.to_str().unwrap().starts_with(&narrow(&long, which)));
        }
        let wide = ask(&other, ae::PF_PlatData_EXE_FILE_PATH_W as u32);
        let units: Vec<u16> = other.to_str().unwrap().encode_utf16().chain([0]).collect();
        assert!(wide.starts_with(&units));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Names are cut where a character ends.
    #[test]
    fn text_that_is_too_long_ends_with_a_whole_character() {
        assert_eq!(platform_text_in("Glow", 5), b"Glow\0");
        assert_eq!(platform_text_in("Glow", 4), b"Glo\0");
        let name = "é".repeat(20);
        let said = platform_text_in(&name, 32);
        let kept = from_platform_text(&said[..said.len() - 1]);
        assert!(said.len() <= 32 && kept.len() >= 2 * 10, "{kept}");
        assert!(name.starts_with(&kept));
    }

    /// A handle of nothing has no address, and grows and goes like others.
    #[test]
    fn a_handle_of_nothing_points_nowhere() {
        let mut h = new_handle(0);
        // SAFETY: a handle of ours.
        unsafe {
            assert!(!h.is_null() && host_lock_handle(h).is_null());
            assert_eq!(host_resize_handle(8, &mut h), 0);
            assert!(!host_lock_handle(h).is_null());
            assert_eq!(host_resize_handle(0, &mut h), 0);
            assert!(host_lock_handle(h).is_null());
            assert_eq!(host_get_handle_size(h), 0);
            dispose_handle(h);
        }
    }

    /// get_callback_addr gives the callback table's functions by id, and
    /// fails for ids that name none.
    #[test]
    fn callback_addresses_are_the_tables_functions() {
        let get = |id: u32| {
            let mut f: ae::PF_CallbackFunc = std::ptr::null_mut();
            // SAFETY: the out value is a local.
            let err = unsafe {
                get_callback_addr(
                    std::ptr::null_mut(),
                    ae::PF_Quality_LO as _,
                    0,
                    id as ae::PF_CallbackID,
                    &mut f,
                )
            };
            (err, f)
        };
        let u = util_callbacks();
        let blend = u.blend.map(|f| f as ae::PF_CallbackFunc).unwrap();
        let iterate16 = u.iterate16.map(|f| f as ae::PF_CallbackFunc).unwrap();
        assert_eq!(get(ae::PF_Callback_BLEND as u32), (0, blend));
        assert_eq!(
            get(ae::PF_Callback_ITERATE16_NO_MAX_THREADS as u32),
            (0, iterate16)
        );
        // (AE 26.2.1: this error, and no address.)
        let none = (
            ae::PF_Err_INVALID_CALLBACK as ae::PF_Err,
            std::ptr::null_mut(),
        );
        assert_eq!(get(ae::PF_Callback_NONE as u32), none);
        assert_eq!(get(-7_i32 as u32), none);
    }

    #[test]
    fn smart_vector_bounds_cover_each_intersected_pixel() {
        let bounds = [-1.25, 0.75, 3.1, 1.1];
        assert_eq!(layer_size(bounds, true, [1, 1], 0.5), [6, 2]);
        assert_eq!(
            layer_size([0.2, -0.9, 0.3, -0.1], true, [8, 9], 1.0),
            [1, 1]
        );
        assert_eq!(layer_size([-1.0, 2.0, 3.0, 5.0], true, [8, 9], 1.0), [4, 3]);
        assert_eq!(
            layer_size([-1.25, 0.75, 3.1, 2.1], false, [8, 9], 1.0),
            [4, 1]
        );
    }

    #[test]
    fn empty_vector_uses_both_full_resolution_input_dimensions() {
        for bounds in [[0.25, 1.5, 0.25, 8.0], [1.0, 0.25, 4.0, 0.25], [0.0; 4]] {
            assert_eq!(layer_size(bounds, true, [12, 7], 1.0), [12, 7]);
            assert_eq!(layer_size(bounds, true, [12, 7], 0.5), [24, 14]);
        }
    }

    /// A float pixel at half alpha, premultiplied with a red matte and
    /// back: c·a + red·(1 − a), then the straight colour again.
    #[test]
    fn premultiply_with_a_matte_colour() {
        // SAFETY: all-zero is a valid world; `make_world` fills it.
        let mut w: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
        make_world(1, 1, ARGB128, &mut w);
        let red = ae::PF_PixelFloat {
            alpha: 1.0,
            red: 1.0,
            green: 0.0,
            blue: 0.0,
        };
        // SAFETY: the pixel is inside the world; the world is freed once.
        unsafe {
            store_pixel(&w, 0, 0, [0.5, 0.2, 0.4, 0.6]);
            let world = &raw mut w;
            assert_eq!(
                premultiply_color_float(std::ptr::null_mut(), world, &red, 1, world),
                0
            );
            assert_eq!(load_pixel(&w, 0, 0), [0.5, 0.6, 0.2, 0.3]);
            assert_eq!(
                premultiply_color_float(std::ptr::null_mut(), world, &red, 0, world),
                0
            );
            let back = load_pixel(&w, 0, 0);
            for (v, want) in back.iter().zip([0.5, 0.2, 0.4, 0.6]) {
                assert!((v - want).abs() < 1e-6, "{back:?}");
            }
            free_world(world);
        }
    }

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

    /// The picture of the questions AE 26.2.1 was asked.
    fn asked_picture(width: i32, height: i32, format: u32) -> ae::PF_EffectWorld {
        // SAFETY: all-zero is a valid PF_EffectWorld.
        let mut w: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
        make_world(width, height, format, &mut w);
        for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
            let part = |v: i32| v.rem_euclid(256) as f32 / 255.0;
            let alpha = [1.0, 0.4, 1.0, 0.0, 0.8][((x + 2 * y) % 5) as usize];
            let (green, blue) = (y * 53 + x * 7 + 90, 200 - x * 31 - y * 17);
            let pixel = [alpha, part(x * 61 + 20), part(green), part(blue)];
            // SAFETY: (x, y) is inside the world.
            unsafe { store_pixel(&w, x, y, pixel) };
        }
        w
    }

    #[test]
    fn samples_are_as_ae_takes_them() {
        let mut w = asked_picture(5, 4, ARGB64);
        // SAFETY: all-zero is valid sampling parameters; the source is set.
        let mut params: ae::PF_SampPB = unsafe { std::mem::zeroed() };
        params.src = &raw mut w;
        let took = |out: ae::PF_Pixel16| [out.alpha, out.red, out.green, out.blue];
        // SAFETY: all-zero is a pixel; the parameters have a valid world.
        unsafe {
            for (x, y, ae) in [
                // (Half a pixel before the first one is still that one.)
                (-0.5, -0.5, [32768, 2570, 11565, 25700]),
                (0.0, 0.0, [32768, 2570, 11565, 25700]),
                (0.5, 0.5, [0, 10409, 19275, 19532]),
                (1.25, 2.75, [32768, 10409, 0, 15163]),
                (4.5, 3.5, [0; 4]),
            ] {
                let mut out = std::mem::zeroed();
                nn_sample16(std::ptr::null_mut(), fixed(x), fixed(y), &params, &mut out);
                assert_eq!(took(out), ae, "nearest {x},{y}");
            }
            for ([rx, ry, x, y], ae) in [
                ([1.0, 1.0, 2.0, 2.0], [20480, 18874, 20591, 13220]),
                ([1.0, 1.0, 0.0, 0.0], [13926, 3492, 13674, 24589]),
                ([1.5, 1.0, 2.25, 1.0], [20343, 19374, 21101, 13888]),
                ([2.0, 1.25, 1.5, 1.5], [23429, 14465, 21195, 16340]),
                ([0.5, 0.5, -0.5, 1.0], [16384, 2570, 18376, 23516]),
                ([0.25, 0.25, 2.25, 1.0], [27853, 20553, 20439, 14377]),
                ([1.0, 3.0, 4.5, 3.5], [3823, 1028, 8206, 4461]),
                ([0.0, 0.0, 2.0, 2.0], [0; 4]),
            ] {
                (params.x_radius, params.y_radius) = (fixed(rx), fixed(ry));
                let mut out = std::mem::zeroed();
                area_sample16(std::ptr::null_mut(), fixed(x), fixed(y), &params, &mut out);
                assert_eq!(took(out), ae, "{rx},{ry} around {x},{y}");
            }
            free_world(&mut w);
        }
    }

    /// What get_callback_addr gives for a quality and a kind of alpha, and what a draft
    /// layer's own callbacks do: AE 26.2.1's samples at three places.
    #[test]
    fn samplers_by_number_go_by_quality_and_alpha() {
        let mut w = asked_picture(5, 4, ARGB32);
        // SAFETY: all-zero is valid sampling parameters; the source is set.
        let mut params: ae::PF_SampPB = unsafe { std::mem::zeroed() };
        params.src = &raw mut w;
        (params.x_radius, params.y_radius) = (fixed(1.0), fixed(1.0));
        let took = |f: Sample8, params: &ae::PF_SampPB| {
            [(0.5, 0.5), (1.25, 2.75), (0.0, 0.0)].map(|(x, y)| {
                // SAFETY: all-zero is a pixel; the parameters have a valid world.
                let out = unsafe {
                    let mut out = std::mem::zeroed();
                    f(std::ptr::null_mut(), fixed(x), fixed(y), params, &mut out);
                    out
                };
                [out.alpha, out.red, out.green, out.blue]
            })
        };
        let given = |quality: i32, mode: u32, which: i32| {
            let mut f: ae::PF_CallbackFunc = std::ptr::null_mut();
            let (null, mode) = (std::ptr::null_mut(), mode as ae::PF_ModeFlags);
            // SAFETY: the out value is a local; the number is a sampler's.
            unsafe {
                let e = get_callback_addr(null, quality as _, mode, which as _, &mut f);
                assert_eq!(e, 0);
                std::mem::transmute::<ae::PF_CallbackFunc, Sample8>(f)
            }
        };
        let (low, high) = (ae::PF_Quality_LO as i32, ae::PF_Quality_HI as i32);
        let premul = ae::PF_MF_Alpha_PREMUL as u32;
        let straight = ae::PF_MF_Alpha_STRAIGHT as u32;
        let subpixel = ae::PF_Callback_SUBPIXEL_SAMPLE as i32;
        let area = ae::PF_Callback_AREA_SAMPLE as i32;
        let nearest = [[0, 81, 150, 152], [255, 81, 0, 118], [255, 20, 90, 200]];
        for (which, mode) in [(subpixel, premul), (subpixel, straight), (area, straight)] {
            assert_eq!(took(given(low, mode, which), &params), nearest);
        }
        assert_eq!(
            took(given(high, straight, subpixel), &params),
            [[153, 30, 113, 188], [198, 83, 56, 122], [255, 20, 90, 200]]
        );
        assert_eq!(
            took(given(high, premul, subpixel), &params),
            [[153, 51, 120, 176], [198, 96, 53, 115], [255, 20, 90, 200]]
        );
        assert_eq!(
            took(given(high, straight, area), &params),
            [
                [153, 30, 113, 188],
                [142, 80, 114, 127],
                [108, 27, 106, 191]
            ]
        );
        // The premultiplied one divides by the area it is told.
        assert_eq!(took(given(high, premul, area), &params), [[0; 4]; 3]);
        params.area = fixed(4.0);
        assert_eq!(
            took(given(high, premul, area), &params),
            [[153, 51, 120, 176], [142, 84, 94, 103], [108, 23, 62, 104]]
        );
        // SAFETY: all-zero is a valid PF_InData; the table given is one of functions.
        unsafe {
            let mut in_data: ae::PF_InData = std::mem::zeroed();
            let mut when = still_frame();
            when.layer.draft = true;
            layer_in_data(&mut in_data, &when, true, [5, 4]);
            let utils = &*in_data.utils;
            for f in [utils.subpixel_sample, utils.area_sample] {
                assert_eq!(took(f.unwrap(), &params), nearest);
            }
            free_world(&mut w);
        }
    }

    /// The source's corner goes to the origin, in the destination's pixels (AE
    /// 26.2.1, with a source of 3 x 2 and a destination of 5 x 4).
    #[test]
    fn iterate_origin_is_where_the_source_goes() {
        type Seen = std::sync::Mutex<Vec<(i32, i32, u8)>>;
        unsafe extern "C" fn look(
            refcon: *mut c_void,
            x: ae::A_long,
            y: ae::A_long,
            from: *mut ae::PF_Pixel,
            _: *mut ae::PF_Pixel,
        ) -> ae::PF_Err {
            // SAFETY: the refcon is the list; `from` is a pixel.
            unsafe {
                (*refcon.cast::<Seen>())
                    .lock()
                    .unwrap()
                    .push((x, y, (*from).blue))
            };
            0
        }
        let (mut src, mut dst) = (asked_picture(3, 2, ARGB32), asked_picture(5, 4, ARGB32));
        let mut seen = |h: i32, v: i32, all: bool| {
            let list = Seen::default();
            let f = if all {
                iterate_origin_non_clip8
            } else {
                iterate_origin8
            };
            let origin = ae::PF_Point { h, v };
            let refcon = std::ptr::from_ref(&list).cast_mut().cast();
            // SAFETY: valid worlds, a point and the list.
            unsafe {
                let (null, area) = (std::ptr::null_mut(), std::ptr::null());
                f(
                    null,
                    0,
                    4,
                    &mut src,
                    area,
                    &origin,
                    refcon,
                    Some(look),
                    &mut dst,
                );
            }
            let mut list = list.into_inner().unwrap();
            list.sort_by_key(|(x, y, _)| (*y, *x));
            list
        };
        let ae = [
            (1, 1, 200),
            (2, 1, 169),
            (3, 1, 138),
            (1, 2, 183),
            (2, 2, 152),
            (3, 2, 121),
        ];
        assert_eq!(seen(1, 1, false), ae);
        let ae = [(0, 0, 169), (1, 0, 138), (0, 1, 152), (1, 1, 121)];
        assert_eq!(seen(-1, 0, false), ae);
        // Every pixel, nothing where the source is not.
        let every = seen(1, 1, true);
        assert_eq!(every.len(), 20);
        assert_eq!((every[0], every[6]), ((0, 0, 0), (1, 1, 200)));
        // SAFETY: made by `make_world`.
        unsafe {
            free_world(&mut src);
            free_world(&mut dst);
        }
    }

    #[test]
    fn samples_blend_between_pixel_centres_and_fade_outside() {
        let mut w = black_white();
        // SAFETY: all-zero is valid sampling parameters; the source is set.
        let mut params: ae::PF_SampPB = unsafe { std::mem::zeroed() };
        params.src = &raw mut w;
        (params.x_radius, params.y_radius) = (fixed(1.0), fixed(0.5));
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
        // Fading out, white stays white (straight colour, weighed by alpha).
        assert_eq!(sample(subpixel_sample8, 1.5), (128, 255));
        assert_eq!(sample(nn_sample8, 0.4), (255, 0));
        // Half of what is within 1 of 0.5 is pixel 0, half pixel 1.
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
        let pixel = unsafe { load_pixel(&w, 1, 0) };
        assert_eq!(pixel[1], 1.0);
        // SAFETY: `w` was made by `make_world`.
        unsafe { free_world(&mut w) };
    }

    /// PF_TRANSFER_RECT: normal over a red pixel, Add of straight colours,
    /// and a source placed one pixel over at half opacity (worlds hold
    /// straight colour).
    #[test]
    fn transfer_rect_composites_like_ae() {
        // SAFETY: all-zero is a valid world; `make_world` fills it.
        let (mut dst, mut src): (ae::PF_EffectWorld, ae::PF_EffectWorld) =
            unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        make_world(2, 1, ARGB128, &mut dst);
        make_world(1, 1, ARGB128, &mut src);
        let mode = |xfer: ae::PF_TransferMode, opacity: u8| ae::PF_CompositeMode {
            xfer,
            rand_seed: 0,
            opacity,
            rgb_only: 0,
            opacitySu: 0,
        };
        let mut call = Call::default();
        // SAFETY: the pixels are inside the worlds; the worlds are valid.
        unsafe {
            store_pixel(&dst, 0, 0, [1.0, 1.0, 0.0, 0.0]);
            store_pixel(&src, 0, 0, [0.5, 0.0, 0.0, 0.5]);
            let over = mode(ae::PF_Xfer_IN_FRONT as _, 255);
            let (null, no_mask) = (std::ptr::null(), std::ptr::null());
            let all = ae::PF_Field_FRAME as ae::PF_Field;
            transfer(&mut call, null, &src, &over, no_mask, 0, 0, all, &mut dst);
            assert_eq!(load_pixel(&dst, 0, 0), [1.0, 0.5, 0.0, 0.25]);
            let half = mode(ae::PF_Xfer_IN_FRONT as _, 128);
            transfer(&mut call, null, &src, &half, no_mask, 1, 0, all, &mut dst);
            let [a, _, _, blue] = load_pixel(&dst, 1, 0);
            assert!((a - 0.5 * 128.0 / 255.0).abs() < 1e-6, "{a}");
            // Both worlds hold straight colour.
            assert!((blue - 0.5).abs() < 1e-6, "{blue}");
            store_pixel(&dst, 0, 0, [1.0, 0.25, 0.25, 0.25]);
            store_pixel(&src, 0, 0, [1.0, 0.5, 0.5, 0.5]);
            let add = mode(ae::PF_Xfer_ADD as _, 255);
            transfer(&mut call, null, &src, &add, no_mask, 0, 0, all, &mut dst);
            assert_eq!(load_pixel(&dst, 0, 0), [1.0, 0.75, 0.75, 0.75]);
            free_world(&mut dst);
            free_world(&mut src);

            // Add at a fifth of the strength adds a fifth, also where the sum
            // of both colours is past white (CC Light Rays); Linear Dodge has a
            // fifth of the white.
            make_world(1, 1, ARGB32, &mut dst);
            make_world(1, 1, ARGB32, &mut src);
            store_pixel(&src, 0, 0, [0.2, 0.8, 0.8, 0.8]);
            for (xfer, sum) in [(ae::PF_Xfer_ADD, 0.76), (ae::PF_Xfer_LINEAR_DODGE, 0.68)] {
                store_pixel(&dst, 0, 0, [1.0, 0.6, 0.6, 0.6]);
                let mode = mode(xfer as _, 255);
                transfer(&mut call, null, &src, &mode, no_mask, 0, 0, all, &mut dst);
                let [_, red, ..] = load_pixel(&dst, 0, 0);
                assert!((red - sum).abs() < 0.005, "{red} {sum}");
            }
            free_world(&mut dst);
            free_world(&mut src);
        }
    }

    /// PF_BLEND mixes two worlds, PF_TRANSFORM_WORLD moves one by a matrix
    /// (row vectors: the translation in the last row), PF_CONVOLVE with a
    /// 1D box kernel averages neighbours (normalized or not).
    #[test]
    fn blend_transform_and_convolve_worlds() {
        // SAFETY: all-zero is a valid world; `make_world` fills it.
        let mut w: [ae::PF_EffectWorld; 3] = unsafe { std::mem::zeroed() };
        for world in &mut w {
            make_world(3, 1, ARGB128, world);
        }
        let [mut a, mut b, mut d] = w;
        let mut call = Call::default();
        let effect = (&raw mut call).cast();
        // SAFETY: the pixels are inside the worlds; the worlds are valid.
        unsafe {
            for x in 0..3 {
                store_pixel(&a, x, 0, [1.0, 0.0, 0.0, 0.0]);
                store_pixel(&b, x, 0, [1.0, 1.0, 1.0, 1.0]);
            }
            blend(effect, &a, &b, 1 << 14, &mut d);
            assert_eq!(load_pixel(&d, 1, 0), [1.0, 0.25, 0.25, 0.25]);

            store_pixel(&b, 0, 0, [1.0, 1.0, 0.0, 0.0]);
            let mut moved = 0;
            let shift = ae::PF_FloatMatrix {
                mat: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 1.0]],
            };
            let copy = ae::PF_CompositeMode {
                xfer: ae::PF_Xfer_COPY as _,
                rand_seed: 0,
                opacity: 255,
                rgb_only: 0,
                opacitySu: 0,
            };
            let err = transform_world(
                effect,
                ae::PF_Quality_HI as _,
                0,
                0,
                &b,
                &copy,
                std::ptr::null(),
                &shift,
                1,
                1,
                std::ptr::null(),
                &mut d,
            );
            assert_eq!(err, 0);
            for x in 0..3 {
                if load_pixel(&d, x, 0) == [1.0, 1.0, 0.0, 0.0] {
                    moved = x;
                }
            }
            assert_eq!(moved, 1, "the red pixel moved one to the right");

            store_pixel(&a, 0, 0, [1.0, 0.0, 0.0, 0.0]);
            store_pixel(&a, 1, 0, [1.0, 0.6, 0.0, 0.0]);
            store_pixel(&a, 2, 0, [1.0, 0.0, 0.0, 0.0]);
            for (flags, mut k) in [
                (ae::PF_KernelFlag_1D, [1i32, 1, 1]),
                (
                    ae::PF_KernelFlag_1D | ae::PF_KernelFlag_NORMALIZED,
                    [21845, 21846, 21845],
                ),
            ] {
                let kernel = k.as_mut_ptr().cast();
                convolve(
                    effect,
                    &mut a,
                    std::ptr::null(),
                    flags as _,
                    3,
                    kernel,
                    kernel,
                    kernel,
                    kernel,
                    &mut d,
                );
                let red = load_pixel(&d, 1, 0)[1];
                assert!((red - 0.2).abs() < 1e-4, "{flags}: {red}");
            }
            for world in [&mut a, &mut b, &mut d] {
                free_world(world);
            }
        }
    }

    /// Worlds' pixels are as aligned as AE's (vector loads need it, and
    /// Windows' allocator gives 16 bytes): a page for a page or more, else
    /// 128 bytes; zeroed, and freed with the world.
    #[test]
    fn world_pixels_are_aligned_as_in_after_effects() {
        for (w, h, format, align) in [
            (1, 1, ARGB32, 128),
            (17, 9, ARGB64, 128),
            (16, 64, ARGB32, 4096),
            (194, 120, ARGB128, 4096),
            (0, 0, ARGB32, 128),
        ] {
            // SAFETY: all-zero is a valid world; `make_world` fills it.
            let mut world: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
            make_world(w, h, format, &mut world);
            let at = world.data as usize;
            assert_eq!(at % align, 0, "{w}x{h}: {at:#x}");
            let len = world.rowbytes as usize * h as usize;
            // SAFETY: the world's pixels hold `len` bytes.
            let bytes = unsafe { std::slice::from_raw_parts(world.data.cast::<u8>(), len) };
            assert!(bytes.iter().all(|b| *b == 0));
            // SAFETY: a world `make_world` filled.
            assert_eq!(unsafe { free_world(&mut world) }, 0);
            assert!(world.data.is_null());
        }
    }

    /// A world tall enough to iterate in bands on several threads: each
    /// pixel is called once, and a pixel's error ends the iteration.
    #[test]
    fn iterating_in_bands_calls_each_pixel_once() {
        // SAFETY: all-zero is a valid world; `make_world` fills it.
        let mut w: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
        make_world(16, 512, ARGB32, &mut w);
        unsafe extern "C" fn count(
            refcon: *mut c_void,
            x: ae::A_long,
            y: ae::A_long,
            _: *mut ae::PF_Pixel,
            to: *mut ae::PF_Pixel,
        ) -> ae::PF_Err {
            // SAFETY: the refcon is the counter; `to` a pixel of the world.
            unsafe {
                (*refcon.cast::<std::sync::atomic::AtomicU32>()).fetch_add(1, Ordering::Relaxed);
                (*to).red = (x + y) as u8;
            }
            if (x, y) == (3, 400) { 7 } else { 0 }
        }
        let n = std::sync::atomic::AtomicU32::new(0);
        let refcon = std::ptr::from_ref(&n).cast_mut().cast();
        let area = ae::PF_Rect {
            left: 0,
            top: 0,
            right: 16,
            bottom: 300,
        };
        // SAFETY: an 8-bit world; `area` inside it.
        let err =
            unsafe { iterate_world(&mut w, &area, [0, 0], Outside::Skip, refcon, count, &mut w) };
        assert_eq!((err, n.load(Ordering::Relaxed)), (0, 16 * 300));
        // SAFETY: (5, 299) is inside the world.
        let red = unsafe { load_pixel(&w, 5, 299) }[1];
        assert_eq!(red, ((5 + 299) as u8) as f32 / 255.0);
        // SAFETY: the whole world.
        let err = unsafe {
            iterate_world(
                &mut w,
                std::ptr::null(),
                [0, 0],
                Outside::Skip,
                refcon,
                count,
                &mut w,
            )
        };
        assert_eq!(err, 7);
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
