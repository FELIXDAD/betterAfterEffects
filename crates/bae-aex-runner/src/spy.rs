//! `BAE_AEX_TRACE=calls`: every host function the plug-in calls, a line when it
//! is called (its first integer arguments) and one when it is back (what it
//! returned, what is behind its output pointers), for a plug-in that crashes
//! on something it was given. Only for finding that: it is slow.
//!
//! The plug-in gets copies of the suites and callback tables whose functions
//! are small pieces of code that say who they are ([`enter`], [`leave`]) around
//! the real one, which gets the arguments as the plug-in gave them, whatever
//! its signature. On Windows x64 and Apple arm64 only.

use std::ffi::c_void;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use after_effects_sys as ae;

use crate::aegp::Out;

/// Host functions there is code for.
const MOST: usize = 2048;
/// Bytes of each piece of code.
const PIECE: usize = 16;
/// Lines about the same function in a row; more are only counted.
const IN_A_ROW: usize = 6;

/// A host function the plug-in has.
struct Function {
    /// The table it is from, its place there, its name.
    label: String,
    outs: &'static [Out],
    real: usize,
}

struct Functions {
    all: Vec<Function>,
    /// The copies of tables: whose (the label, the real one) and the copy.
    tables: Vec<(String, usize, &'static [usize])>,
    /// The last function called and how often in a row.
    row: (usize, usize),
}

static FUNCTIONS: Mutex<Functions> = Mutex::new(Functions {
    all: Vec::new(),
    tables: Vec::new(),
    row: (usize::MAX, 0),
});

/// The label of the function called last, for the crash report.
static LAST: AtomicPtr<u8> = AtomicPtr::new(std::ptr::null_mut());
static LAST_LEN: AtomicUsize = AtomicUsize::new(0);

/// Whether calls are traced.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )) && *ON.get_or_init(|| std::env::var_os("BAE_AEX_TRACE").is_some_and(|v| v == "calls"))
}

/// The function called last (only what is safe after a crash).
pub(crate) fn last() -> Option<&'static str> {
    let (p, len) = (
        LAST.load(Ordering::Relaxed),
        LAST_LEN.load(Ordering::Relaxed),
    );
    // SAFETY: a leaked label's bytes and length (or, in the moment it changes,
    // another's: both live for ever and `len` is at most 96).
    (!p.is_null()).then(|| unsafe {
        std::str::from_utf8_unchecked(std::slice::from_raw_parts(p, len.min(96)))
    })
}

/// Suite `name` at `version`, given at `real`, as the plug-in gets it.
pub(crate) fn suite(name: &[u8], version: i32, real: *const c_void) -> *const c_void {
    if !on() {
        return real;
    }
    let shown = String::from_utf8_lossy(name.strip_suffix(b"\0").unwrap_or(name)).into_owned();
    let label = format!("{shown} v{version}");
    eprintln!("bae-aex-runner call: acquired {label}");
    let known = crate::suite_table::SUITES
        .iter()
        .find(|s| s.name == name && s.version == version);
    let slots = match known {
        Some(s) => s.fns.len(),
        None if crate::aegp::is_stubbed(name) => crate::aegp::STUB_SLOTS,
        None => {
            eprintln!("bae-aex-runner call: (its functions are not traced)");
            return real;
        }
    };
    let name_of = |i: usize| {
        let f = &crate::suite_table::FUNS[usize::from(*known?.fns.get(i)?)];
        Some((f.name, f.outs))
    };
    // SAFETY: a suite of that many functions.
    unsafe { table(&label, real.cast(), slots, &name_of) }.cast()
}

/// `callbacks`, a struct of `N` pointers (functions, or null), with its
/// functions traced; `names` in order.
///
/// # Safety
/// `T` is nothing but `N` pointers.
pub(crate) unsafe fn callbacks<T: Copy>(label: &str, callbacks: &T, names: &[&'static str]) -> T {
    if !on() {
        return *callbacks;
    }
    let slots = size_of::<T>() / size_of::<usize>();
    let name_of = |i: usize| Some((*names.get(i)?, &[][..]));
    // SAFETY: as the caller accepts.
    unsafe {
        let copy = table(label, std::ptr::from_ref(callbacks).cast(), slots, &name_of);
        *copy.cast::<T>()
    }
}

/// A copy of the table of `slots` functions at `real` with each one traced,
/// made once for the same functions.
///
/// # Safety
/// `real` is that many pointers.
unsafe fn table(
    label: &str,
    real: *const usize,
    slots: usize,
    name_of: &dyn Fn(usize) -> Option<(&'static str, &'static [Out])>,
) -> *const usize {
    // SAFETY: as the caller accepts.
    let functions = unsafe { std::slice::from_raw_parts(real, slots) };
    let mut known = FUNCTIONS.lock().unwrap_or_else(|e| e.into_inner());
    let first = functions.first().copied().unwrap_or_default();
    if let Some((_, _, copy)) = known
        .tables
        .iter()
        .find(|(l, f, _)| l == label && *f == first)
    {
        return copy.as_ptr();
    }
    let copy: Vec<usize> = functions
        .iter()
        .enumerate()
        .map(|(i, &f)| {
            // (Not a function: a reserved field.)
            if f < 0x10000 || known.all.len() == MOST {
                return f;
            }
            let (name, outs) = name_of(i).unwrap_or(("", &[]));
            known.all.push(Function {
                label: format!("{label} #{i} {name}"),
                outs,
                real: f,
            });
            code::piece(known.all.len() - 1)
        })
        .collect();
    let copy: &'static [usize] = Vec::leak(copy);
    known.tables.push((label.to_owned(), first, copy));
    copy.as_ptr()
}

/// Integer argument `i` of a call: a register or a place on the stack.
///
/// # Safety
/// `registers` and `stack` are a call's, as [`code`] keeps them.
unsafe fn argument(registers: *const usize, stack: *const usize, i: usize) -> usize {
    // SAFETY: as the caller accepts.
    unsafe {
        match i.checked_sub(code::REGISTERS) {
            None => *registers.add(i),
            Some(i) => *stack.add(i),
        }
    }
}

/// Function `id` is called: the real one.
unsafe extern "C" fn enter(id: usize, registers: *const usize, stack: *const usize) -> usize {
    let mut functions = FUNCTIONS.lock().unwrap_or_else(|e| e.into_inner());
    let again = functions.row.0 == id;
    if !again && functions.row.1 > IN_A_ROW {
        let (before, n) = functions.row;
        eprintln!(
            "bae-aex-runner call: {} ({n} times in a row)",
            functions.all[before].label
        );
    }
    functions.row = (id, if again { functions.row.1 + 1 } else { 1 });
    let quiet = functions.row.1 > IN_A_ROW;
    let f = &functions.all[id];
    LAST_LEN.store(0, Ordering::Relaxed);
    LAST.store(f.label.as_ptr().cast_mut(), Ordering::Relaxed);
    LAST_LEN.store(f.label.len(), Ordering::Relaxed);
    if !quiet {
        let mut line = format!("bae-aex-runner call: {}(", f.label);
        for i in 0..6 {
            // SAFETY: the call's.
            let a = unsafe { argument(registers, stack, i) };
            let _ = write!(line, "{}{a:#x}", if i > 0 { ", " } else { "" });
        }
        eprintln!("{line})");
    }
    f.real
}

/// Function `id` returned `value`.
unsafe extern "C" fn leave(id: usize, registers: *const usize, stack: *const usize, value: usize) {
    let functions = FUNCTIONS.lock().unwrap_or_else(|e| e.into_inner());
    if functions.row.0 == id && functions.row.1 > IN_A_ROW {
        return;
    }
    let f = &functions.all[id];
    let mut line = format!("bae-aex-runner call:   {} -> {value:#x}", f.label);
    for out in f.outs {
        let place = if cfg!(windows) { out.win } else { out.mac };
        if place == 255 {
            continue;
        }
        // SAFETY: the call's; an output pointer is null or the plug-in's value
        // of that size.
        unsafe {
            let p = argument(registers, stack, usize::from(place));
            if p < 0x10000 {
                let _ = write!(line, ", {place}: null");
            } else if out.size == size_of::<ae::PF_EffectWorld>() {
                let _ = write!(line, ", {place}: {}", crate::trace::world(p as *const _));
            } else {
                let mut b = [0u8; 8];
                let n = out.size.min(8);
                std::ptr::copy_nonoverlapping(p as *const u8, b.as_mut_ptr(), n);
                let _ = write!(line, ", {place}: {:#x}", u64::from_le_bytes(b));
            }
        }
    }
    eprintln!("{line}");
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod code {
    /// Integer arguments in registers.
    pub(super) const REGISTERS: usize = 4;

    // Each piece says its number in r10 and goes on to the common part. That
    // keeps the registers, asks `enter` for the real function, calls it with
    // the same registers and the 16 places on the stack above them, and tells
    // `leave` what it returned.
    std::arch::global_asm!(
        ".text",
        ".balign 16",
        // (Optimised, what takes its address is another object file.)
        ".globl bae_spy_pieces",
        "bae_spy_pieces:",
        ".set bae_spy_n, 0",
        ".rept {most}",
        ".balign 16",
        "movl $bae_spy_n, %r10d",
        "jmp bae_spy_common",
        ".set bae_spy_n, bae_spy_n + 1",
        ".endr",
        ".balign 16",
        "bae_spy_common:",
        "pushq %rbp",
        "movq %rsp, %rbp",
        "subq $320, %rsp",
        "movq %rcx, 160(%rsp)",
        "movq %rdx, 168(%rsp)",
        "movq %r8, 176(%rsp)",
        "movq %r9, 184(%rsp)",
        "movups %xmm0, 192(%rsp)",
        "movups %xmm1, 208(%rsp)",
        "movups %xmm2, 224(%rsp)",
        "movups %xmm3, 240(%rsp)",
        "movq %r10, 256(%rsp)",
        "movq %r10, %rcx",
        "leaq 160(%rsp), %rdx",
        "leaq 48(%rbp), %r8",
        "callq {enter}",
        "movq %rax, 264(%rsp)",
        ".set bae_spy_i, 0",
        ".rept 16",
        "movq 48+bae_spy_i*8(%rbp), %rax",
        "movq %rax, 32+bae_spy_i*8(%rsp)",
        ".set bae_spy_i, bae_spy_i + 1",
        ".endr",
        "movq 160(%rsp), %rcx",
        "movq 168(%rsp), %rdx",
        "movq 176(%rsp), %r8",
        "movq 184(%rsp), %r9",
        "movups 192(%rsp), %xmm0",
        "movups 208(%rsp), %xmm1",
        "movups 224(%rsp), %xmm2",
        "movups 240(%rsp), %xmm3",
        "callq *264(%rsp)",
        "movq %rax, 272(%rsp)",
        "movups %xmm0, 288(%rsp)",
        "movq 256(%rsp), %rcx",
        "leaq 160(%rsp), %rdx",
        "leaq 48(%rbp), %r8",
        "movq %rax, %r9",
        "callq {leave}",
        "movq 272(%rsp), %rax",
        "movups 288(%rsp), %xmm0",
        "movq %rbp, %rsp",
        "popq %rbp",
        "retq",
        most = const super::MOST,
        enter = sym super::enter,
        leave = sym super::leave,
        options(att_syntax)
    );

    unsafe extern "C" {
        static bae_spy_pieces: u8;
    }

    pub(super) fn piece(id: usize) -> usize {
        (&raw const bae_spy_pieces) as usize + id * super::PIECE
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod code {
    /// Integer arguments in registers.
    pub(super) const REGISTERS: usize = 8;

    // As on Windows; the number is in x9.
    std::arch::global_asm!(
        ".text",
        ".p2align 4",
        ".globl _bae_spy_pieces",
        ".private_extern _bae_spy_pieces",
        "_bae_spy_pieces:",
        ".set bae_spy_n, 0",
        ".rept {most}",
        ".p2align 4",
        "mov w9, #bae_spy_n",
        "b _bae_spy_common",
        ".set bae_spy_n, bae_spy_n + 1",
        ".endr",
        ".p2align 4",
        "_bae_spy_common:",
        "stp x29, x30, [sp, #-16]!",
        "mov x29, sp",
        "sub sp, sp, #304",
        "stp x0, x1, [sp, #128]",
        "stp x2, x3, [sp, #144]",
        "stp x4, x5, [sp, #160]",
        "stp x6, x7, [sp, #176]",
        "stp d0, d1, [sp, #192]",
        "stp d2, d3, [sp, #208]",
        "stp d4, d5, [sp, #224]",
        "stp d6, d7, [sp, #240]",
        "stp x9, x8, [sp, #256]",
        "mov x0, x9",
        "add x1, sp, #128",
        "add x2, x29, #16",
        "bl {enter}",
        "str x0, [sp, #272]",
        ".set bae_spy_i, 0",
        ".rept 8",
        "ldp x10, x11, [x29, #(16 + bae_spy_i * 16)]",
        "stp x10, x11, [sp, #(bae_spy_i * 16)]",
        ".set bae_spy_i, bae_spy_i + 1",
        ".endr",
        "ldp x0, x1, [sp, #128]",
        "ldp x2, x3, [sp, #144]",
        "ldp x4, x5, [sp, #160]",
        "ldp x6, x7, [sp, #176]",
        "ldp d0, d1, [sp, #192]",
        "ldp d2, d3, [sp, #208]",
        "ldp d4, d5, [sp, #224]",
        "ldp d6, d7, [sp, #240]",
        "ldr x8, [sp, #264]",
        "ldr x16, [sp, #272]",
        "blr x16",
        "str x0, [sp, #280]",
        "str d0, [sp, #288]",
        "mov x3, x0",
        "ldr x0, [sp, #256]",
        "add x1, sp, #128",
        "add x2, x29, #16",
        "bl {leave}",
        "ldr x0, [sp, #280]",
        "ldr d0, [sp, #288]",
        "mov sp, x29",
        "ldp x29, x30, [sp], #16",
        "ret",
        most = const super::MOST,
        enter = sym super::enter,
        leave = sym super::leave,
    );

    unsafe extern "C" {
        static bae_spy_pieces: u8;
    }

    pub(super) fn piece(id: usize) -> usize {
        (&raw const bae_spy_pieces) as usize + id * super::PIECE
    }
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
mod code {
    pub(super) const REGISTERS: usize = 6;

    pub(super) fn piece(_: usize) -> usize {
        unreachable!("calls are not traced here")
    }
}

#[cfg(test)]
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod tests {
    use super::*;

    unsafe extern "C" fn many(
        a: i32,
        b: f64,
        c: *mut u32,
        d: f32,
        e: i64,
        f: f64,
        g: u8,
        h: f64,
        i: i64,
        j: i64,
        k: i64,
        l: f64,
        m: i64,
        n: i64,
    ) -> f64 {
        // SAFETY: the test's value.
        unsafe { *c = g.into() };
        f64::from(a)
            + b * 2.0
            + f64::from(d) * 4.0
            + e as f64 * 8.0
            + f * 16.0
            + h * 32.0
            + (i + j * 2 + k * 4 + m * 8 + n * 16) as f64 * 64.0
            + l * 0.5
    }
    unsafe extern "C" fn second(a: usize) -> usize {
        a + 1
    }

    /// A traced function gets what it was called with, wherever it is passed,
    /// and gives back what it returns.
    #[test]
    fn a_traced_function_is_as_the_real_one() {
        type Many = unsafe extern "C" fn(
            i32,
            f64,
            *mut u32,
            f32,
            i64,
            f64,
            u8,
            f64,
            i64,
            i64,
            i64,
            f64,
            i64,
            i64,
        ) -> f64;
        let real = [
            many as Many as usize,
            second as unsafe extern "C" fn(usize) -> usize as usize,
            0,
        ];
        // SAFETY: a table of three; the functions called as they are.
        unsafe {
            let copy = table("Test", real.as_ptr(), 3, &|i| {
                (i == 0).then_some((
                    "many",
                    &[Out {
                        win: 2,
                        mac: 1,
                        size: 4,
                    }][..],
                ))
            });
            assert_eq!(copy, table("Test", real.as_ptr(), 3, &|_| None));
            let copy = std::slice::from_raw_parts(copy, 3);
            assert!(copy[0] != real[0] && copy[1] != real[1] && copy[2] == 0);
            let traced: Many = std::mem::transmute(copy[0]);
            let mut out = [0u32; 2];
            for (f, out) in [(many as Many, 0), (traced, 1)].into_iter().zip(&mut out) {
                assert_eq!(
                    f.0(1, 0.25, out, 1.5, -3, 7.0, 200, 0.125, 9, -8, 77, 3.5, 5, 6),
                    many(1, 0.25, out, 1.5, -3, 7.0, 200, 0.125, 9, -8, 77, 3.5, 5, 6)
                );
            }
            assert_eq!(out, [200, 200]);
            assert_eq!(last(), Some("Test #0 many"));
            let next: unsafe extern "C" fn(usize) -> usize = std::mem::transmute(copy[1]);
            for i in 0..10 {
                assert_eq!(next(i), i + 1);
            }
        }
    }
}
