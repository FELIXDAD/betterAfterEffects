//! What the runner says when it crashes, in the plug-in's code or in the
//! host functions the plug-in calls: a line on its error output (BAE's log)
//! with the Windows exception or the signal, the address it touched, the
//! module and offset it happened in and what the plug-in was doing
//! (`GLOBAL_SETUP`, `SMART_RENDER`, …), then a line with the stack as
//! module+offset. The runner then ends as it would have: BAE sees the same
//! exit.
//!
//! ```text
//! bae-aex-runner: crashed during SMART_RENDER: access violation (0xC0000005) reading 0x10 at Effect.aex+0x1a2b3
//! bae-aex-runner: stack: Effect.aex+0x1a2b3 < Effect.aex+0x4410 < bae-aex-runner.exe+0x2f00
//! ```
//!
//! The report only does what is safe after a crash: it allocates nothing,
//! takes none of the runner's locks and writes straight to the error output.

#![cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

/// The name of what the plug-in is doing, or null between its commands.
static DOING: AtomicPtr<u8> = AtomicPtr::new(std::ptr::null_mut());
static DOING_LEN: AtomicUsize = AtomicUsize::new(0);

/// Set by the first crash reported, so a crash in another thread (or in
/// the report) does not report again.
static REPORTED: AtomicBool = AtomicBool::new(false);

/// Set once the runner's work is done and its plug-ins are only set down
/// ([`ending`]).
static ENDING: AtomicBool = AtomicBool::new(false);

/// How many frames of the stack are reported.
const FRAMES: usize = 16;

/// Reports crashes from now on (see the module).
pub fn report_crashes() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(platform::install);
}

/// Everything asked of the plug-ins is answered, they are only set down: one that
/// crashes in that loses nothing. It is reported, and the runner ends as if it had
/// finished, at once: no window and no report of the system's.
pub fn ending() {
    ENDING.store(true, Ordering::SeqCst);
    // (Plug-ins put their own handlers in its place.)
    platform::install();
    platform::keep_libraries();
}

/// The first crash while [`ending`]: said, then the end.
fn over() -> bool {
    let ending = ENDING.load(Ordering::SeqCst);
    if ending {
        platform::write_error(b"bae-aex-runner: it was only being set down: nothing is lost\n");
    }
    ending
}

/// Notes that the plug-in is doing `what` (a command's name, `loading`)
/// until the guard drops, when what it did before is noted again.
pub(crate) fn doing(what: &'static str) -> Doing {
    let before = Doing {
        name: DOING.load(Ordering::Relaxed),
        len: DOING_LEN.load(Ordering::Relaxed),
    };
    note(what.as_ptr().cast_mut(), what.len());
    before
}

/// What the plug-in did before [`doing`]; noted again when dropped.
pub(crate) struct Doing {
    name: *mut u8,
    len: usize,
}

impl Drop for Doing {
    fn drop(&mut self) {
        note(self.name, self.len);
    }
}

fn note(name: *mut u8, len: usize) {
    DOING_LEN.store(0, Ordering::Relaxed);
    DOING.store(name, Ordering::Relaxed);
    DOING_LEN.store(len, Ordering::Relaxed);
}

/// What the plug-in is doing now (a command's name, `loading`), if
/// anything: for the log's other lines.
pub(crate) fn now() -> Option<&'static str> {
    let name = DOING.load(Ordering::Relaxed);
    let len = DOING_LEN.load(Ordering::Relaxed).min(64);
    if name.is_null() {
        return None;
    }
    // SAFETY: a `&'static str` noted by `doing`.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(name, len) }).ok()
}

/// What the plug-in was doing, for the report.
fn what_it_was_doing(line: &mut Line) {
    let name = DOING.load(Ordering::Relaxed);
    let len = DOING_LEN.load(Ordering::Relaxed).min(64);
    if name.is_null() {
        let _ = line.write_str(" outside the plug-in's commands");
        return;
    }
    // SAFETY: a `&'static str` noted by `doing`.
    let bytes = unsafe { std::slice::from_raw_parts(name, len) };
    let _ = line.write_str(" during ");
    line.bytes(bytes);
    if let Some(function) = crate::spy::last() {
        let _ = line.write_str(", last having called ");
        line.bytes(function.as_bytes());
        let _ = line.write_str(",");
    }
}

/// Whether this is the first crash: only that one is reported.
fn first() -> bool {
    !REPORTED.swap(true, Ordering::SeqCst)
}

/// A line of the report, built without allocating: what does not fit is
/// left out.
struct Line {
    buf: [u8; 2048],
    len: usize,
}

impl Line {
    fn new() -> Line {
        Line {
            buf: [0; 2048],
            len: 0,
        }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        let n = bytes.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
        self.len += n;
    }

    /// Ends the line and writes it to the error output.
    fn end(&mut self) {
        if self.len == self.buf.len() {
            self.len -= 1;
        }
        self.bytes(b"\n");
        platform::write_error(&self.buf[..self.len]);
        self.len = 0;
    }
}

impl std::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.bytes(s.as_bytes());
        Ok(())
    }
}

/// Writes the module `address` is in and the offset in it (`Effect.aex+0x1a2b3`),
/// or the bare address outside every module, given the module's path and
/// start.
fn located(line: &mut Line, address: usize, module: Option<(&[u8], usize)>) {
    match module {
        Some((path, start)) => {
            let name = match path.iter().rposition(|&c| c == b'/' || c == b'\\') {
                Some(i) => &path[i + 1..],
                None => path,
            };
            line.bytes(name);
            let _ = write!(line, "+{:#x}", address.wrapping_sub(start));
        }
        None => {
            let _ = write!(line, "{address:#x}");
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::fmt::Write as _;

    use super::{FRAMES, Line, first, what_it_was_doing};

    /// `EXCEPTION_RECORD` (winnt.h).
    #[repr(C)]
    struct ExceptionRecord {
        code: u32,
        flags: u32,
        record: *mut ExceptionRecord,
        address: *mut c_void,
        parameters: u32,
        information: [usize; 15],
    }

    /// `EXCEPTION_POINTERS` (winnt.h).
    #[repr(C)]
    struct ExceptionPointers {
        record: *mut ExceptionRecord,
        context: *mut c_void,
    }

    type Filter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetUnhandledExceptionFilter(filter: Option<Filter>) -> Option<Filter>;
        fn GetModuleHandleExW(flags: u32, address: *const c_void, module: *mut *mut c_void) -> i32;
        fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, size: u32) -> u32;
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn K32EnumProcessModules(
            process: *mut c_void,
            modules: *mut *mut c_void,
            bytes: u32,
            needed: *mut u32,
        ) -> i32;
        fn SetErrorMode(mode: u32) -> u32;
        fn GetCurrentProcess() -> *mut c_void;
        fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
        fn WriteFile(
            file: *mut c_void,
            data: *const u8,
            len: u32,
            written: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
    }

    const STD_ERROR_HANDLE: u32 = -12i32 as u32;
    const GET_MODULE_HANDLE_EX_FLAG_PIN: u32 = 0x1;
    const SEM_FAILCRITICALERRORS: u32 = 0x1;
    const SEM_NOGPFAULTERRORBOX: u32 = 0x2;
    const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x2;
    const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;
    /// Windows goes on as without the filter: it ends the process with the
    /// exception's code.
    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
    const ACCESS_VIOLATION: u32 = 0xC000_0005;
    const IN_PAGE_ERROR: u32 = 0xC000_0006;

    pub(super) fn install() {
        // No window over the user's work, and no wait for Windows' own report: BAE
        // says what happened, and this one is in its log.
        // SAFETY: set the process's error mode and its last-chance exception filter.
        unsafe {
            SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
            SetUnhandledExceptionFilter(Some(filter));
        }
    }

    /// No library is unloaded from now on. A plug-in that lets go of one in its
    /// GLOBAL_SETDOWN takes the libraries that one uses with it, while their threads
    /// still run (BorisFX's wipes: OpenMP's `VCOMP140.DLL`).
    pub(super) fn keep_libraries() {
        let mut modules = vec![std::ptr::null_mut(); 4096];
        let (mut needed, size) = (0, size_of::<*mut c_void>());
        // SAFETY: this process, and a buffer of that many bytes; then each module it
        // found, by an address in it.
        unsafe {
            let bytes = (modules.len() * size) as u32;
            if K32EnumProcessModules(
                GetCurrentProcess(),
                modules.as_mut_ptr(),
                bytes,
                &mut needed,
            ) == 0
            {
                return;
            }
            for module in modules.iter().take(needed as usize / size) {
                let mut kept = std::ptr::null_mut();
                let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN;
                GetModuleHandleExW(how, *module, &mut kept);
            }
        }
    }

    pub(super) fn write_error(bytes: &[u8]) {
        let mut written = 0;
        // SAFETY: the process's error output and a buffer of `bytes.len()`.
        unsafe {
            WriteFile(
                GetStdHandle(STD_ERROR_HANDLE),
                bytes.as_ptr(),
                bytes.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
    }

    /// What the registers held (their places in Windows' CONTEXT).
    #[cfg(target_arch = "x86_64")]
    fn registers(line: &mut Line, context: *const u8) {
        let _ = line.write_str("bae-aex-runner: registers:");
        let names = [
            "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11",
            "r12", "r13", "r14", "r15",
        ];
        for (i, name) in names.into_iter().enumerate() {
            // SAFETY: the context Windows passes, 1232 bytes; these are the 8
            // byte registers from 0x78 on.
            let value = unsafe { context.add(0x78 + 8 * i).cast::<u64>().read_unaligned() };
            let _ = write!(line, " {name}={value:#x}");
        }
        line.end();
    }

    unsafe extern "system" fn filter(pointers: *mut ExceptionPointers) -> i32 {
        if !first() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        // SAFETY: Windows passes the exception's record and context.
        let (record, context) = unsafe { (&*(*pointers).record, (*pointers).context) };
        let mut line = Line::new();
        let _ = line.write_str("bae-aex-runner: crashed");
        what_it_was_doing(&mut line);
        let _ = line.write_str(": ");
        let _ = match bae_aex_host::ipc::exception_name(record.code) {
            Some(name) => write!(line, "{name} (0x{:08X})", record.code),
            None => write!(line, "exception 0x{:08X}", record.code),
        };
        if matches!(record.code, ACCESS_VIOLATION | IN_PAGE_ERROR) && record.parameters >= 2 {
            let how = match record.information[0] {
                0 => "reading",
                1 => "writing",
                8 => "executing",
                _ => "touching",
            };
            let _ = write!(line, " {how} {:#x}", record.information[1]);
        }
        let _ = line.write_str(" at ");
        locate(&mut line, record.address as usize);
        line.end();
        #[cfg(target_arch = "x86_64")]
        if crate::spy::on() {
            registers(&mut line, context.cast());
        }
        #[cfg(target_arch = "x86_64")]
        stack(&mut line, context);
        #[cfg(not(target_arch = "x86_64"))]
        let _ = context;
        if super::over() {
            // SAFETY: ends this process.
            unsafe { TerminateProcess(GetCurrentProcess(), 0) };
        }
        EXCEPTION_CONTINUE_SEARCH
    }

    /// Writes the module `address` is in and the offset in it.
    fn locate(line: &mut Line, address: usize) {
        let mut module = std::ptr::null_mut();
        // SAFETY: looks up the module containing `address` without taking
        // a reference to it.
        let found = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                address as *const c_void,
                &mut module,
            )
        } != 0;
        if !found {
            super::located(line, address, None);
            return;
        }
        let mut wide = [0u16; 520];
        // SAFETY: a loaded module and a buffer of `wide.len()` characters.
        let n = unsafe { GetModuleFileNameW(module, wide.as_mut_ptr(), wide.len() as u32) };
        let mut path = [0u8; 1040];
        let mut len = 0;
        for c in char::decode_utf16(wide[..(n as usize).min(wide.len())].iter().copied()) {
            let mut utf8 = [0u8; 4];
            let c = c.unwrap_or('?').encode_utf8(&mut utf8);
            if len + c.len() > path.len() {
                break;
            }
            path[len..len + c.len()].copy_from_slice(c.as_bytes());
            len += c.len();
        }
        super::located(line, address, Some((&path[..len], module as usize)));
    }

    /// The stack at the exception, unwound from its context with the
    /// modules' unwind tables.
    #[cfg(target_arch = "x86_64")]
    fn stack(line: &mut Line, context: *mut c_void) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn RtlLookupFunctionEntry(
                pc: u64,
                image_base: *mut u64,
                history: *mut c_void,
            ) -> *mut c_void;
            fn RtlVirtualUnwind(
                kind: u32,
                image_base: u64,
                pc: u64,
                entry: *mut c_void,
                context: *mut Context,
                handler_data: *mut *mut c_void,
                establisher_frame: *mut u64,
                pointers: *mut c_void,
            ) -> *mut c_void;
            fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
        }

        /// x64 `CONTEXT` (winnt.h) as bytes: 1232 of them, 16-aligned, the
        /// stack pointer at 0x98 and the instruction pointer at 0xF8.
        #[repr(C, align(16))]
        struct Context([u8; 1232]);
        const RSP: usize = 0x98;
        const RIP: usize = 0xF8;
        impl Context {
            fn get(&self, at: usize) -> u64 {
                u64::from_ne_bytes(std::array::from_fn(|i| self.0[at + i]))
            }
            fn set(&mut self, at: usize, value: u64) {
                self.0[at..at + 8].copy_from_slice(&value.to_ne_bytes());
            }
        }

        let mut ctx = Context([0; 1232]);
        // SAFETY: the exception's context is an x64 CONTEXT.
        unsafe {
            std::ptr::copy_nonoverlapping(context.cast::<u8>(), ctx.0.as_mut_ptr(), ctx.0.len())
        };
        let (mut low, mut high) = (0usize, 0usize);
        // SAFETY: the filter runs on the thread that crashed.
        unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
        let on_stack =
            |sp: u64| (sp as usize) >= low && (sp as usize) < high && sp.is_multiple_of(8);

        let _ = line.write_str("bae-aex-runner: stack:");
        for i in 0..FRAMES {
            let pc = ctx.get(RIP);
            let sp = ctx.get(RSP);
            if i > 0 && pc == 0 {
                break;
            }
            let _ = line.write_str(if i == 0 { " " } else { " < " });
            locate(line, pc as usize);
            let mut image_base = 0u64;
            // SAFETY: looks up `pc` in the loaded modules' unwind tables.
            let entry =
                unsafe { RtlLookupFunctionEntry(pc, &mut image_base, std::ptr::null_mut()) };
            if entry.is_null() {
                // A leaf function (or a jump to nowhere): the return address
                // is on the top of the stack.
                if !on_stack(sp) {
                    break;
                }
                // SAFETY: an aligned address on this thread's stack.
                let ret = unsafe { (sp as *const u64).read() };
                ctx.set(RIP, ret);
                ctx.set(RSP, sp + 8);
            } else {
                let mut handler_data = std::ptr::null_mut();
                let mut frame = 0u64;
                // SAFETY: unwinds one frame of `ctx` with `pc`'s function
                // entry; reads the frame from this thread's stack.
                unsafe {
                    RtlVirtualUnwind(
                        0,
                        image_base,
                        pc,
                        entry,
                        &mut ctx,
                        &mut handler_data,
                        &mut frame,
                        std::ptr::null_mut(),
                    )
                };
            }
            let next = ctx.get(RSP);
            if next <= sp || !on_stack(next) {
                break;
            }
        }
        line.end();
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::{c_char, c_int, c_void};
    use std::fmt::Write as _;
    use std::sync::OnceLock;

    use super::{FRAMES, Line, first, what_it_was_doing};

    /// `struct sigaction` (signal.h).
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SigAction {
        handler: usize,
        mask: u32,
        flags: c_int,
    }

    /// `Dl_info` (dlfcn.h).
    #[repr(C)]
    struct DlInfo {
        fname: *const c_char,
        fbase: *mut c_void,
        sname: *const c_char,
        saddr: *mut c_void,
    }

    unsafe extern "C" {
        fn sigaction(signal: c_int, action: *const SigAction, old: *mut SigAction) -> c_int;
        fn dladdr(address: *const c_void, info: *mut DlInfo) -> c_int;
        fn write(fd: c_int, data: *const c_void, len: usize) -> isize;
        fn raise(signal: c_int) -> c_int;
        fn alarm(seconds: u32) -> u32;
        fn _exit(status: c_int) -> !;
        fn pthread_self() -> *mut c_void;
        fn pthread_get_stackaddr_np(thread: *mut c_void) -> *mut c_void;
        fn pthread_get_stacksize_np(thread: *mut c_void) -> usize;
        fn strlen(s: *const c_char) -> usize;
    }

    const SA_ONSTACK: c_int = 0x1;
    const SA_SIGINFO: c_int = 0x40;
    const SIGBUS: c_int = 10;
    const SIGSEGV: c_int = 11;
    /// SIGILL, SIGTRAP, SIGABRT, SIGFPE, SIGBUS, SIGSEGV.
    const SIGNALS: [c_int; 6] = [4, 5, 6, 8, SIGBUS, SIGSEGV];

    /// The actions the handler replaced (Rust's stack overflow check, or
    /// the default), in the order of `SIGNALS`.
    static BEFORE: OnceLock<[SigAction; 6]> = OnceLock::new();

    pub(super) fn install() {
        let action = SigAction {
            handler: handler as *const () as usize,
            mask: 0,
            flags: SA_SIGINFO | SA_ONSTACK,
        };
        let mut before = [SigAction {
            handler: 0,
            mask: 0,
            flags: 0,
        }; 6];
        for (signal, old) in SIGNALS.iter().zip(&mut before) {
            // SAFETY: valid actions; the old one is kept to hand back to.
            unsafe { sigaction(*signal, &action, old) };
        }
        let _ = BEFORE.set(before);
    }

    /// (Not seen to be needed on macOS.)
    pub(super) fn keep_libraries() {}

    pub(super) fn write_error(bytes: &[u8]) {
        // SAFETY: a buffer of `bytes.len()`.
        unsafe { write(2, bytes.as_ptr().cast(), bytes.len()) };
    }

    extern "C" fn handler(signal: c_int, info: *mut c_void, context: *mut c_void) {
        // A report that hangs does not keep the runner from ending.
        // SAFETY: async-signal-safe.
        unsafe { alarm(5) };
        if first() {
            report(signal, info, context);
            if super::over() {
                // SAFETY: async-signal-safe.
                unsafe { _exit(0) };
            }
        }
        // Back to the action before (Rust's check for a stack overflow, or
        // the default, which ends the runner).
        if let Some(i) = SIGNALS.iter().position(|s| *s == signal)
            && let Some(before) = BEFORE.get()
        {
            // SAFETY: an action `sigaction` gave back.
            unsafe { sigaction(signal, &before[i], std::ptr::null_mut()) };
        }
        // SAFETY: the kernel's siginfo_t; `si_code` follows `si_signo` and
        // `si_errno`.
        let code = unsafe { *info.cast::<c_int>().add(2) };
        // A fault happens again when its instruction runs again; a signal
        // that was sent (abort) is sent again.
        if !(0 < code && code < 0x10000) {
            // SAFETY: async-signal-safe.
            unsafe { raise(signal) };
        }
    }

    fn report(signal: c_int, info: *mut c_void, context: *mut c_void) {
        let mut line = Line::new();
        let _ = line.write_str("bae-aex-runner: crashed");
        what_it_was_doing(&mut line);
        let _ = line.write_str(": ");
        let _ = match bae_aex_host::ipc::signal_name(signal) {
            Some(name) => line.write_str(name),
            None => write!(line, "signal {signal}"),
        };
        if matches!(signal, SIGSEGV | SIGBUS) {
            // SAFETY: the kernel's siginfo_t; `si_addr` is at 24 on macOS.
            let address = unsafe { *info.cast::<u8>().add(24).cast::<usize>() };
            let _ = write!(line, " accessing {address:#x}");
        }
        let registers = registers(context);
        if let Some((pc, _)) = registers {
            let _ = line.write_str(" at ");
            locate(&mut line, pc);
        }
        line.end();
        if let Some((pc, fp)) = registers {
            stack(&mut line, pc, fp);
        }
    }

    /// The instruction that faulted and its frame pointer, from the
    /// signal's `ucontext_t`.
    fn registers(context: *mut c_void) -> Option<(usize, usize)> {
        if context.is_null() {
            return None;
        }
        // SAFETY: the kernel's ucontext_t; `uc_mcontext` is at 48.
        let mcontext = unsafe { *context.cast::<u8>().add(48).cast::<*const u8>() };
        if mcontext.is_null() {
            return None;
        }
        // The thread state follows the 16 bytes of exception state.
        #[cfg(target_arch = "aarch64")]
        // SAFETY: `__darwin_mcontext64`: x0–x28, fp, lr, sp, pc.
        let (pc, fp) = unsafe {
            (
                *mcontext.add(16 + 32 * 8).cast::<usize>(),
                *mcontext.add(16 + 29 * 8).cast::<usize>(),
            )
        };
        #[cfg(target_arch = "x86_64")]
        // SAFETY: `__darwin_mcontext64`: rax … rbp (6th) … rip (16th).
        let (pc, fp) = unsafe {
            (
                *mcontext.add(16 + 16 * 8).cast::<usize>(),
                *mcontext.add(16 + 6 * 8).cast::<usize>(),
            )
        };
        Some((pc, fp))
    }

    /// Writes the module `address` is in and the offset in it.
    fn locate(line: &mut Line, address: usize) {
        let mut info = DlInfo {
            fname: std::ptr::null(),
            fbase: std::ptr::null_mut(),
            sname: std::ptr::null(),
            saddr: std::ptr::null_mut(),
        };
        // SAFETY: looks up the image containing `address`.
        let found = unsafe { dladdr(address as *const c_void, &mut info) } != 0;
        if !found || info.fname.is_null() {
            super::located(line, address, None);
            return;
        }
        // SAFETY: dyld's NUL-terminated path of the image.
        let path =
            unsafe { std::slice::from_raw_parts(info.fname.cast::<u8>(), strlen(info.fname)) };
        super::located(line, address, Some((path, info.fbase as usize)));
    }

    /// The stack at the signal: the faulting instruction, then the return
    /// addresses along the frame pointers, within the thread's stack.
    fn stack(line: &mut Line, pc: usize, mut fp: usize) {
        // SAFETY: the handler runs on the thread that crashed.
        let (high, size) = unsafe {
            let thread = pthread_self();
            (
                pthread_get_stackaddr_np(thread) as usize,
                pthread_get_stacksize_np(thread),
            )
        };
        let low = high.saturating_sub(size);
        let _ = line.write_str("bae-aex-runner: stack: ");
        locate(line, pc);
        for _ in 1..FRAMES {
            if fp < low || fp.saturating_add(16) > high || !fp.is_multiple_of(8) {
                break;
            }
            // SAFETY: a frame record on this thread's stack: the caller's
            // frame pointer, then the return address.
            let (next, ret) = unsafe { (*(fp as *const usize), *((fp + 8) as *const usize)) };
            if ret == 0 {
                break;
            }
            let _ = line.write_str(" < ");
            locate(line, ret);
            if next <= fp {
                break;
            }
            fp = next;
        }
        line.end();
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    pub(super) fn install() {}

    pub(super) fn keep_libraries() {}

    pub(super) fn write_error(bytes: &[u8]) {
        use std::io::Write;
        let _ = std::io::stderr().write_all(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Set in the copy of the test process that crashes.
    const CRASH: &str = "BAE_AEX_RUNNER_CRASH_TEST";

    #[inline(never)]
    fn fault() {
        // SAFETY: none: it faults on purpose, reading near address 0.
        let _ = unsafe { std::ptr::read_volatile(std::hint::black_box(16usize) as *const u64) };
    }

    /// A crash says what the plug-in was doing, what it touched and where
    /// it happened, then the stack; the process still ends as a crash.
    #[test]
    fn a_crash_says_where_it_happened() {
        if std::env::var_os(CRASH).is_some() {
            report_crashes();
            let _doing = doing("SMART_RENDER");
            fault();
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "crash::tests::a_crash_says_where_it_happened",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CRASH, "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{err}");
        #[cfg(windows)]
        assert!(
            err.contains(
                "bae-aex-runner: crashed during SMART_RENDER: access violation (0xC0000005) reading 0x10 at "
            ),
            "{err}"
        );
        #[cfg(target_os = "macos")]
        assert!(
            err.contains("bae-aex-runner: crashed during SMART_RENDER: SIGSEGV accessing 0x10 at "),
            "{err}"
        );
        if cfg!(any(windows, target_os = "macos")) {
            // The fault is in the test executable, and so are its callers.
            let exe = std::env::current_exe().unwrap();
            let exe = exe.file_name().unwrap().to_string_lossy();
            let report = err
                .lines()
                .find(|l| l.starts_with("bae-aex-runner: crashed"))
                .unwrap();
            assert!(report.contains(&format!(" at {exe}+0x")), "{err}");
            let stack = err
                .lines()
                .find(|l| l.starts_with("bae-aex-runner: stack: "))
                .unwrap_or_else(|| panic!("{err}"));
            assert!(stack.matches(&format!("{exe}+0x")).count() >= 2, "{err}");
            // Ended by the crash, as without the report.
            assert_eq!(
                bae_aex_host::ipc::ending(out.status),
                if cfg!(windows) {
                    "access violation, 0xC0000005"
                } else {
                    "SIGSEGV"
                },
                "{err}"
            );
        }
    }

    /// While its plug-ins are only set down a crash is reported too, but the process
    /// ends well.
    #[test]
    fn a_crash_at_the_end_is_none() {
        if std::env::var_os(CRASH).is_some() {
            report_crashes();
            ending();
            let _doing = doing("GLOBAL_SETDOWN");
            fault();
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "crash::tests::a_crash_at_the_end_is_none",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CRASH, "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        if cfg!(any(windows, target_os = "macos")) {
            assert!(out.status.success(), "{:?} {err}", out.status);
            assert!(err.contains("crashed during GLOBAL_SETDOWN: "), "{err}");
            assert!(err.contains("nothing is lost"), "{err}");
        }
    }

    /// A library that is let go of at the end stays: threads may still be in it.
    #[cfg(windows)]
    #[test]
    fn libraries_stay_at_the_end() {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryA(name: *const u8) -> *mut std::ffi::c_void;
            fn FreeLibrary(module: *mut std::ffi::c_void) -> i32;
            fn GetModuleHandleA(name: *const u8) -> *mut std::ffi::c_void;
        }
        let name = c"cabinet.dll".as_ptr().cast();
        // SAFETY: a library of Windows', loaded, let go of and looked for by name.
        unsafe {
            assert!(!LoadLibraryA(name).is_null());
            platform::keep_libraries();
            FreeLibrary(GetModuleHandleA(name));
            assert!(!GetModuleHandleA(name).is_null());
        }
    }

    /// What the plug-in does is noted while its guard lives; then what it
    /// did before.
    #[test]
    fn what_the_plugin_does_is_noted() {
        let said = |f: &dyn Fn(&mut Line)| {
            let mut line = Line::new();
            f(&mut line);
            String::from_utf8(line.buf[..line.len].to_vec()).unwrap()
        };
        let outer = doing("GLOBAL_SETUP");
        {
            let _inner = doing("an idle hook");
            assert_eq!(said(&what_it_was_doing), " during an idle hook");
        }
        assert_eq!(said(&what_it_was_doing), " during GLOBAL_SETUP");
        drop(outer);
        assert_eq!(said(&what_it_was_doing), " outside the plug-in's commands");
        assert_eq!(
            said(&|l| located(l, 0x1234, Some((b"C:\\Plug-ins\\Effect.aex", 0x1000)))),
            "Effect.aex+0x234"
        );
        assert_eq!(said(&|l| located(l, 0x10, None)), "0x10");
    }
}
