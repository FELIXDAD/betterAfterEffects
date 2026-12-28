//! Idle time and scripts: plug-ins' idle hooks run when BAE says the runner
//! is idle (with the active comp and the project's timestamp AE would
//! give), and the ExtendScript they run with AEGP_ExecuteScript goes to BAE,
//! which answers with the result. Memory handles carry the result, as in AE.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::{CStr, c_char, c_void};
use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::CompInfo;

use super::{STUB_SLOTS, Stub, bad, fresh, ok, stubs_of, table};
use crate::host::{running, unsupported};

/// Runs a script in BAE: its result as text, or its error.
pub type Script<'a> = dyn FnMut(&str) -> Result<String, String> + 'a;

/// The idle hooks registered (AEGP_RegisterIdleHook): whose, the hook and its
/// refcon.
static HOOKS: Mutex<Vec<(ae::AEGP_PluginID, usize, usize)>> = Mutex::new(Vec::new());

/// What AE would say while the hooks run: the active comp and the
/// project's timestamp.
#[derive(Clone)]
struct Idle {
    active_comp: Option<CompInfo>,
    /// The timestamp `active_comp` is of.
    given: u64,
    stamp: u64,
}

/// The project's timestamps in idle time: when BAE said what the active
/// comp is, and now.
#[derive(Clone, Copy)]
pub(super) struct Stamps {
    pub given: u64,
    pub now: u64,
}

static IDLE: Mutex<Option<Idle>> = Mutex::new(None);

/// An item handle's item: its id, and for a layer's source what BAE said
/// of it (comps are read from the comp facts).
#[repr(C)]
pub(super) struct Item {
    pub id: u32,
    pub source: Option<bae_aex_host::ipc::SourceItem>,
}

/// One handle per item a plug-in was given: AE's item handles stay the
/// same for an item (boxed: they stay valid as more are added).
#[allow(clippy::vec_box)]
static ITEMS: Mutex<Vec<Box<Item>>> = Mutex::new(Vec::new());

thread_local! {
    /// How the scripts of the running idle hooks, or of a command that is not of a
    /// frame, reach BAE.
    static SCRIPT: RefCell<Option<*mut Script<'static>>> = const { RefCell::new(None) };
    /// The project's timestamp after the last script of the command that runs.
    static AFTER: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Whether the plug-in asked for idle time.
pub fn has_idle_hooks() -> bool {
    !HOOKS.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// Runs the idle hooks once, `active_comp` the active item and `stamp` the
/// project's timestamp; `script` runs the scripts they ask for.
pub fn idle(active_comp: Option<CompInfo>, stamp: u64, script: &mut Script<'_>) {
    let hooks = HOOKS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    with_idle(active_comp, stamp, script, || {
        let _doing = crate::crash::doing("an idle hook");
        for (plugin, hook, hook_refcon) in hooks {
            let refcon = crate::general::refcon(plugin);
            // SAFETY: a hook the plug-in registered, with the refcons it gave.
            let hook: ae::AEGP_IdleHook = unsafe { std::mem::transmute(hook) };
            let mut sleep: ae::A_long = 0;
            if let Some(hook) = hook {
                // SAFETY: as above; `sleep` is the hook's out value.
                let err = unsafe { hook(refcon as _, hook_refcon as _, &mut sleep) };
                if err != ok() {
                    eprintln!("bae-aex-runner: an idle hook failed ({err})");
                }
            }
        }
    });
}

/// Runs `f` in idle time: AE's answers are about `active_comp` and the
/// project at `stamp`, and `script` runs the scripts asked for. One idle
/// time at once.
pub(super) fn with_idle<R>(
    active_comp: Option<CompInfo>,
    stamp: u64,
    script: &mut Script<'_>,
    f: impl FnOnce() -> R,
) -> R {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    *IDLE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Idle {
        active_comp,
        given: stamp,
        stamp,
    });
    // SAFETY: only the lifetime is erased; the pointer is taken away below,
    // before `script` goes.
    let erased: *mut Script<'static> = unsafe { std::mem::transmute(script as *mut Script<'_>) };
    SCRIPT.with(|s| *s.borrow_mut() = Some(erased));
    let r = f();
    SCRIPT.with(|s| *s.borrow_mut() = None);
    *IDLE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    r
}

/// Runs `f`, a command that is not of a frame: AE runs scripts plug-ins ask for in it.
pub fn with_scripts<R>(script: &mut Script<'_>, f: impl FnOnce() -> R) -> R {
    // SAFETY: only the lifetime is erased; the pointer is taken away below, before
    // `script` goes.
    let erased: *mut Script<'static> = unsafe { std::mem::transmute(script as *mut Script<'_>) };
    let outer = (SCRIPT.replace(Some(erased)), AFTER.replace(None));
    let r = f();
    SCRIPT.set(outer.0);
    AFTER.set(outer.1);
    r
}

/// The project's timestamp now (after a script changed it; 0: no script ran).
pub fn set_idle_stamp(stamp: u64) {
    if stamp == 0 {
        return;
    }
    AFTER.set(Some(stamp));
    if let Some(idle) = IDLE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        idle.stamp = stamp;
    }
}

/// AEGP_RegisterIdleHook. (One of a general plug-in that is here for its suites does not
/// run: there is a copy of it for each effect that uses them.)
pub(super) unsafe extern "C" fn register_idle_hook(
    plugin: ae::AEGP_PluginID,
    hook: ae::AEGP_IdleHook,
    refcon: ae::AEGP_IdleRefcon,
) -> ae::A_Err {
    let Some(f) = hook else {
        return bad();
    };
    if crate::general::is_guest(plugin) {
        return ok();
    }
    HOOKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((plugin, f as usize, refcon as usize));
    ok()
}

// ---------------------------------------------------------------- memory

/// A memory handle's block.
struct Block {
    bytes: Vec<u8>,
}

/// The blocks there are: a plug-in can come with a handle it never got (it did not look at an
/// error) or gave back before.
static BLOCKS: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

fn blocks() -> std::sync::MutexGuard<'static, BTreeSet<usize>> {
    BLOCKS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn new_block(bytes: Vec<u8>) -> ae::AEGP_MemHandle {
    let block = Box::into_raw(Box::new(Block { bytes }));
    blocks().insert(block as usize);
    block.cast()
}

/// A memory handle holding `text` as NUL-terminated UTF-16 (AE's
/// A_UTF16Char strings).
pub(super) fn utf16_handle(text: &str) -> ae::AEGP_MemHandle {
    let bytes = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_ne_bytes)
        .collect();
    new_block(bytes)
}

/// The block `handle` is, if it is one.
///
/// # Safety
/// It is not freed while it is used.
unsafe fn block<'a>(handle: ae::AEGP_MemHandle) -> Option<&'a mut Block> {
    let there = blocks().contains(&(handle as usize));
    // SAFETY: a block of `new_block`, as the caller accepts.
    there.then(|| unsafe { &mut *handle.cast::<Block>() })
}

/// A copy of what is in `handle`; `None`: it is no handle.
///
/// # Safety
/// As [`block`].
pub(super) unsafe fn bytes_of(handle: ae::AEGP_MemHandle) -> Option<Vec<u8>> {
    // SAFETY: as the caller accepts.
    unsafe { block(handle) }.map(|b| b.bytes.clone())
}

/// The bytes of `handle`, which is freed.
///
/// # Safety
/// As [`block`].
#[cfg(test)]
pub(super) unsafe fn taken_block(handle: ae::AEGP_MemHandle) -> Vec<u8> {
    assert!(blocks().remove(&(handle as usize)));
    // SAFETY: a box `new_block` made, freed once.
    unsafe { Box::from_raw(handle.cast::<Block>()) }.bytes
}

/// AEGP_NewMemHandle: zeroed.
unsafe extern "C" fn new_mem(
    _: ae::AEGP_PluginID,
    _: *const c_char,
    size: ae::AEGP_MemSize,
    _: ae::AEGP_MemFlag,
    out: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(out) } {
        Some(out) => {
            *out = new_block(vec![0; size as usize]);
            ok()
        }
        None => bad(),
    }
}

/// AEGP_FreeMemHandle.
unsafe extern "C" fn free_mem(handle: ae::AEGP_MemHandle) -> ae::A_Err {
    if !blocks().remove(&(handle as usize)) {
        return bad();
    }
    // SAFETY: a block `new_block` made, freed once.
    drop(unsafe { Box::from_raw(handle.cast::<Block>()) });
    ok()
}

/// AEGP_LockMemHandle: the block's bytes (they stay put while it is not
/// resized).
unsafe extern "C" fn lock_mem(handle: ae::AEGP_MemHandle, at: *mut *mut c_void) -> ae::A_Err {
    // SAFETY: a block; `at` is the plug-in's out value.
    match unsafe { (block(handle), fresh(at)) } {
        (Some(b), Some(out)) => {
            *out = b.bytes.as_mut_ptr().cast();
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_UnlockMemHandle.
unsafe extern "C" fn unlock_mem(handle: ae::AEGP_MemHandle) -> ae::A_Err {
    if handle.is_null() { bad() } else { ok() }
}

/// AEGP_GetMemHandleSize.
unsafe extern "C" fn mem_size(
    handle: ae::AEGP_MemHandle,
    size: *mut ae::AEGP_MemSize,
) -> ae::A_Err {
    // SAFETY: a block; `size` is the plug-in's out value.
    match unsafe { (block(handle), fresh(size)) } {
        (Some(b), Some(out)) => {
            *out = b.bytes.len() as ae::AEGP_MemSize;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_ResizeMemHandle: new bytes are zeroed.
unsafe extern "C" fn resize_mem(
    _: *const c_char,
    size: ae::AEGP_MemSize,
    handle: ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: a block.
    match unsafe { block(handle) } {
        Some(b) => {
            b.bytes.resize(size as usize, 0);
            ok()
        }
        None => bad(),
    }
}

/// AEGP_SetMemReportingOn: BAE keeps no memory report.
unsafe extern "C" fn mem_reporting(_: ae::A_Boolean) -> ae::A_Err {
    ok()
}

/// AEGP_GetMemStats: BAE does not count handles.
unsafe extern "C" fn mem_stats(
    _: ae::AEGP_PluginID,
    count: *mut ae::A_long,
    size: *mut ae::A_long,
) -> ae::A_Err {
    // SAFETY: the plug-in's out values.
    match unsafe { (fresh(count), fresh(size)) } {
        (Some(c), Some(s)) => {
            (*c, *s) = (0, 0);
            ok()
        }
        _ => bad(),
    }
}

type NewMem = unsafe extern "C" fn(
    ae::AEGP_PluginID,
    *const c_char,
    ae::AEGP_MemSize,
    ae::AEGP_MemFlag,
    *mut ae::AEGP_MemHandle,
) -> ae::A_Err;
type FreeMem = unsafe extern "C" fn(ae::AEGP_MemHandle) -> ae::A_Err;
type LockMem = unsafe extern "C" fn(ae::AEGP_MemHandle, *mut *mut c_void) -> ae::A_Err;
type SizeMem = unsafe extern "C" fn(ae::AEGP_MemHandle, *mut ae::AEGP_MemSize) -> ae::A_Err;
type ResizeMem =
    unsafe extern "C" fn(*const c_char, ae::AEGP_MemSize, ae::AEGP_MemHandle) -> ae::A_Err;
type Reporting = unsafe extern "C" fn(ae::A_Boolean) -> ae::A_Err;
type Stats = unsafe extern "C" fn(ae::AEGP_PluginID, *mut ae::A_long, *mut ae::A_long) -> ae::A_Err;

/// AEGP_MemorySuite1.
pub(super) static MEMORY_SUITE1: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| {
        table(
            stubs_of(ae::kAEGPMemorySuite),
            &[
                (0, slot!(new_mem, NewMem)),
                (1, slot!(free_mem, FreeMem)),
                (2, slot!(lock_mem, LockMem)),
                (3, slot!(unlock_mem, FreeMem)),
                (4, slot!(mem_size, SizeMem)),
                (5, slot!(resize_mem, ResizeMem)),
                (6, slot!(mem_reporting, Reporting)),
                (7, slot!(mem_stats, Stats)),
            ],
        )
    });

// ---------------------------------------------------------------- scripts

/// `text` as a NUL-terminated memory handle (UTF-8, or the system's code
/// page when `platform`).
fn text_handle(text: &str, platform: bool) -> ae::AEGP_MemHandle {
    let mut bytes = if platform {
        crate::host::to_platform_text(text)
    } else {
        text.as_bytes().to_vec()
    };
    bytes.push(0);
    new_block(bytes)
}

/// AEGP_ExecuteScript: BAE runs it (in idle time and in commands that are not of a
/// frame: AE's main thread); the result and the error come back as text handles.
pub(super) unsafe extern "C" fn execute_script(
    _: ae::AEGP_PluginID,
    source: *const c_char,
    platform: ae::A_Boolean,
    result: *mut ae::AEGP_MemHandle,
    error: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { (fresh(result), fresh(error)) };
    if source.is_null() {
        return bad();
    }
    // SAFETY: the plug-in's NUL-terminated script.
    let bytes = unsafe { CStr::from_ptr(source) }.to_bytes();
    let source = if platform != 0 {
        crate::host::from_platform_text(bytes)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let Some(script) = SCRIPT.with(|s| *s.borrow()) else {
        // SAFETY: called while the plug-in runs a command, if any.
        return match unsafe { running() } {
            Some(call) => unsupported(call, "a script while a frame is rendered"),
            None => bad(),
        };
    };
    // SAFETY: set for the duration of what runs, on this thread.
    let outcome = unsafe { (*script)(&source) };
    let (text, failed) = match &outcome {
        Ok(text) => (text.as_str(), ""),
        Err(e) => ("", e.as_str()),
    };
    // SAFETY: the plug-in's optional out values.
    unsafe {
        if let Some(out) = fresh(result) {
            *out = text_handle(text, platform != 0);
        }
        if let Some(out) = fresh(error) {
            *out = text_handle(failed, platform != 0);
        }
    }
    match outcome {
        Ok(_) => ok(),
        Err(_) => crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
    }
}

// ---------------------------------------------------------------- items

/// The active comp BAE said, in idle time.
pub(super) fn idle_comp() -> Option<CompInfo> {
    IDLE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|i| i.active_comp.clone())
}

/// The project's timestamps, in idle time and while the user works with the plug-in.
pub(super) fn idle_stamp() -> Option<Stamps> {
    let idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
    let idle = idle.as_ref().map(|i| Stamps {
        given: i.given,
        now: i.stamp,
    });
    idle.or_else(|| {
        SCRIPT.with(|s| *s.borrow())?;
        // SAFETY: called while the plug-in runs a command.
        let frame = unsafe { running() }.and_then(|call| call.frame.as_ref());
        let given = frame.map_or(0, |frame| frame.document());
        Some(Stamps {
            given,
            now: AFTER.get().unwrap_or(given),
        })
    })
}

/// Whether the project is another than the one of the frame that is open: what the plug-in
/// had changed while the user works with it is there for it at once, as in AE.
pub(super) fn moved_on() -> bool {
    SCRIPT.with(|s| s.borrow().is_some()) && idle_stamp().is_some_and(|s| s.given != s.now)
}

/// The handle of item `id`, with what BAE said of it when it is a layer's
/// source: the same handle for the same item.
fn handle(id: u32, source: Option<bae_aex_host::ipc::SourceItem>) -> ae::AEGP_ItemH {
    let mut items = ITEMS.lock().unwrap_or_else(|e| e.into_inner());
    let at = match items.iter().position(|b| b.id == id) {
        Some(i) => i,
        None => {
            items.push(Box::new(Item { id, source: None }));
            items.len() - 1
        }
    };
    if source.is_some() {
        items[at].source = source;
    }
    (&raw mut *items[at]).cast()
}

/// The item handle of comp `id`: the same for the same item.
pub(super) fn item_handle(id: u32) -> ae::AEGP_ItemH {
    handle(id, None)
}

/// The item handle of a layer's source.
pub(super) fn source_handle(source: &bae_aex_host::ipc::SourceItem) -> ae::AEGP_ItemH {
    handle(source.id, Some(source.clone()))
}

/// The item an item handle is: its id and, for a layer's source, what BAE
/// said of it.
pub(super) fn item_of(
    item: ae::AEGP_ItemH,
) -> Option<(u32, Option<bae_aex_host::ipc::SourceItem>)> {
    ITEMS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|b| std::ptr::eq(&***b, item.cast::<Item>()))
        .map(|b| (b.id, b.source.clone()))
}

/// The id of a comp's item handle (not a layer's footage source).
pub(super) fn item_id(item: ae::AEGP_ItemH) -> Option<u32> {
    match item_of(item)? {
        (id, None) => Some(id),
        (id, Some(s)) => (s.kind == "comp").then_some(id),
    }
}

/// Runs `source` in BAE as the idle hooks' scripts run (`None` outside
/// idle time).
pub(super) fn run_script(source: &str) -> Option<Result<String, String>> {
    let script = SCRIPT.with(|s| *s.borrow())?;
    // SAFETY: set for the duration of what runs, on this thread.
    Some(unsafe { (*script)(source) })
}

/// AEGP_GetCurrentTimestamp: changes when the project does (for a frame: the
/// project the frame is of).
pub(super) unsafe extern "C" fn current_timestamp(stamp: *mut ae::AEGP_TimeStamp) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let Some(out) = (unsafe { fresh(stamp) }) else {
        return bad();
    };
    let s = IDLE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|i| i.stamp);
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let frame = || unsafe { running() }.and_then(|call| call.frame.as_ref());
    let s = s.or_else(|| Some(frame()?.document())).unwrap_or_default();
    let folded = (s ^ (s >> 32)) as u32;
    out.a = folded.to_ne_bytes().map(|b| b as c_char);
    ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hook's script goes to BAE; its result comes back as a text handle,
    /// and the timestamp it reads afterwards is the one BAE gave after it.
    #[test]
    fn idle_hooks_run_scripts_through_bae() {
        unsafe extern "C" fn hook(
            _: ae::AEGP_GlobalRefcon,
            refcon: ae::AEGP_IdleRefcon,
            _: *mut ae::A_long,
        ) -> ae::A_Err {
            let (mut result, mut error) = (std::ptr::null_mut(), std::ptr::null_mut());
            let mut text = std::ptr::null_mut();
            // SAFETY: what a plug-in does in its hook; `refcon` is the test's
            // vector, every out value a local.
            unsafe {
                let err = execute_script(1, c"1+1".as_ptr(), 0, &mut result, &mut error);
                lock_mem(result, &mut text);
                let text = CStr::from_ptr(text.cast()).to_string_lossy().into_owned();
                let mut stamp = std::mem::zeroed::<ae::AEGP_TimeStamp>();
                current_timestamp(&mut stamp);
                (*refcon.cast::<Vec<String>>()).push(format!("{err} {text} {:?}", stamp.a));
                free_mem(result);
                free_mem(error);
            }
            ok()
        }
        let mut seen: Vec<String> = Vec::new();
        // SAFETY: the hook and its refcon outlive the idle call.
        unsafe { register_idle_hook(1, Some(hook), (&raw mut seen).cast()) };
        idle(None, 5, &mut |source| {
            set_idle_stamp(9);
            Ok(format!("ran {source}"))
        });
        assert_eq!(seen, ["0 ran 1+1 [9, 0, 0, 0]"]);
    }
    /// In a click, for a changed parameter, in a dialog: BAE runs it too, and what it
    /// gives and what went wrong are told apart. None is run once the command is over.
    #[test]
    fn scripts_run_in_commands_that_are_not_of_a_frame() {
        let run = |source: &CStr| {
            let (mut result, mut error) = (std::ptr::null_mut(), std::ptr::null_mut());
            // SAFETY: a script that ends with 0, and places for both answers.
            unsafe {
                let err = execute_script(1, source.as_ptr(), 0, &mut result, &mut error);
                let said = [result, error].map(|handle| {
                    let mut text = std::ptr::null_mut();
                    if handle.is_null() {
                        return "none".to_owned();
                    }
                    lock_mem(handle, &mut text);
                    let text = CStr::from_ptr(text.cast()).to_string_lossy().into_owned();
                    free_mem(handle);
                    text
                });
                (err == ok(), said)
            }
        };
        let mut bae = |source: &str| match source {
            "app.version" => Ok("26.2".to_owned()),
            _ => Err("Error: no such thing".to_owned()),
        };
        with_scripts(&mut bae, || {
            assert_eq!(run(c"app.version"), (true, ["26.2".into(), String::new()]));
            let failed = [String::new(), "Error: no such thing".into()];
            assert_eq!(run(c"nothing()"), (false, failed));
        });
        assert_eq!(run(c"app.version").1, ["none", "none"]);
    }
}
