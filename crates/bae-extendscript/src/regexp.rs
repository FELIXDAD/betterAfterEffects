//! Regular expressions through QuickJS's libregexp, which the program
//! already links for expressions (so no size cost): ES regular expression
//! syntax, matched on UTF-16 text. Only this module touches its C API.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rquickjs_sys as q;

use crate::heap::{Counted, Str};

unsafe extern "C" {
    fn lre_compile(
        plen: *mut c_int,
        error_msg: *mut c_char,
        error_msg_size: c_int,
        buf: *const c_char,
        buf_len: usize,
        re_flags: c_int,
        opaque: *mut c_void,
    ) -> *mut u8;
    fn lre_get_capture_count(bc: *const u8) -> c_int;
    fn lre_get_alloc_count(bc: *const u8) -> c_int;
    fn lre_exec(
        capture: *mut *mut u8,
        bc: *const u8,
        cbuf: *const u8,
        cindex: c_int,
        clen: c_int,
        cbuf_type: c_int,
        opaque: *mut c_void,
    ) -> c_int;
    fn lre_realloc(opaque: *mut c_void, ptr: *mut c_void, size: usize) -> *mut c_void;
}

const LRE_FLAG_GLOBAL: c_int = 1;
const LRE_FLAG_IGNORECASE: c_int = 1 << 1;
const LRE_FLAG_MULTILINE: c_int = 1 << 2;
const LRE_RET_TIMEOUT: c_int = -2;
/// `lre_exec` reads the text as 16-bit units.
const UTF16_TEXT: c_int = 1;

/// The flags of ES3 regular expressions.
#[derive(Clone, Copy, Default)]
pub struct Flags {
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
}

impl Flags {
    /// `"gim"` in any order, each at most once.
    pub fn parse(text: &[u16]) -> Option<Self> {
        let mut f = Flags::default();
        for &u in text {
            let flag = match u {
                0x67 => &mut f.global,
                0x69 => &mut f.ignore_case,
                0x6D => &mut f.multiline,
                _ => return None,
            };
            if *flag {
                return None;
            }
            *flag = true;
        }
        Some(f)
    }

    pub fn text(self) -> String {
        [
            (self.global, 'g'),
            (self.ignore_case, 'i'),
            (self.multiline, 'm'),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, c)| *c)
        .collect()
    }

    fn bits(self) -> c_int {
        let mut bits = 0;
        if self.global {
            bits |= LRE_FLAG_GLOBAL;
        }
        if self.ignore_case {
            bits |= LRE_FLAG_IGNORECASE;
        }
        if self.multiline {
            bits |= LRE_FLAG_MULTILINE;
        }
        bits
    }
}

/// A compiled regular expression.
pub struct Regex {
    bytecode: Box<[u8]>,
    /// Capture groups, the whole match included.
    pub captures: usize,
    /// Slots `lre_exec` writes (captures and its registers).
    slots: usize,
    pub source: Str,
    pub flags: Flags,
    _counted: Counted,
}

/// Each capture's range in the text (`None`: it took no part).
pub type Captures = Vec<Option<(usize, usize)>>;

/// Why a match did not finish.
pub enum Failed {
    /// The script was stopped (interrupt or time limit).
    Stopped,
    OutOfMemory,
}

/// When to give up a match: the engine's interrupt flag and time limit.
struct Stop {
    interrupt: Arc<AtomicBool>,
    deadline: Option<Instant>,
}

/// The QuickJS runtime libregexp calls back into for memory, stack checks
/// and time-outs (one per engine; no JavaScript runs in it).
pub struct Regexps {
    rt: *mut q::JSRuntime,
    ctx: *mut q::JSContext,
    stop: Box<Stop>,
}

unsafe extern "C" fn timed_out(_rt: *mut q::JSRuntime, opaque: *mut c_void) -> c_int {
    // SAFETY: `opaque` is the `Stop` box its `Regexps` owns for as long as
    // the runtime lives.
    let stop = unsafe { &*opaque.cast::<Stop>() };
    let stopped = stop.interrupt.load(Ordering::Relaxed)
        || stop.deadline.is_some_and(|d| Instant::now() >= d);
    c_int::from(stopped)
}

impl Regexps {
    pub fn new(interrupt: Arc<AtomicBool>) -> Self {
        let mut stop = Box::new(Stop {
            interrupt,
            deadline: None,
        });
        // SAFETY: a new runtime and a context without intrinsics; the
        // interrupt handler's opaque (`stop`) is boxed and lives as long as
        // `Self`, which frees the runtime in `drop`.
        unsafe {
            let rt = q::JS_NewRuntime();
            let ctx = q::JS_NewContextRaw(rt);
            let opaque: *mut Stop = &mut *stop;
            q::JS_SetInterruptHandler(rt, Some(timed_out), opaque.cast());
            Self { rt, ctx, stop }
        }
    }

    pub fn compile(&mut self, source: Str, flags: Flags) -> Result<Regex, String> {
        // libregexp reads the pattern up to a terminating NUL.
        let mut pattern = wtf8(&source.units);
        pattern.push(0);
        let mut len: c_int = 0;
        let mut message = [0 as c_char; 128];
        // SAFETY: `pattern` and `message` outlive the call; the returned
        // bytecode is copied, then freed with the allocator that made it.
        unsafe {
            q::JS_UpdateStackTop(self.rt);
            let bc = lre_compile(
                &mut len,
                message.as_mut_ptr(),
                message.len() as c_int,
                pattern.as_ptr().cast(),
                pattern.len() - 1,
                flags.bits(),
                self.ctx.cast(),
            );
            if bc.is_null() {
                return Err(CStr::from_ptr(message.as_ptr())
                    .to_string_lossy()
                    .into_owned());
            }
            let bytecode: Box<[u8]> = std::slice::from_raw_parts(bc, len as usize).into();
            lre_realloc(self.ctx.cast(), bc.cast(), 0);
            let captures = lre_get_capture_count(bytecode.as_ptr()) as usize;
            let slots = lre_get_alloc_count(bytecode.as_ptr()) as usize;
            Ok(Regex {
                _counted: Counted::new(size_of::<Regex>() + bytecode.len()),
                bytecode,
                captures,
                slots,
                source,
                flags,
            })
        }
    }

    /// The first match in `text` at or after `start`.
    pub fn exec(
        &mut self,
        re: &Regex,
        text: &[u16],
        start: usize,
        deadline: Option<Instant>,
    ) -> Result<Option<Captures>, Failed> {
        self.stop.deadline = deadline;
        let mut slots = vec![std::ptr::null_mut::<u8>(); re.slots.max(2)];
        let base = text.as_ptr().cast::<u8>();
        // SAFETY: `slots` has the size libregexp asks for; it fills them
        // with pointers into `text`, which outlives the call.
        let rc = unsafe {
            q::JS_UpdateStackTop(self.rt);
            lre_exec(
                slots.as_mut_ptr(),
                re.bytecode.as_ptr(),
                base,
                start as c_int,
                text.len() as c_int,
                UTF16_TEXT,
                self.ctx.cast(),
            )
        };
        match rc {
            1 => Ok(Some(
                (0..re.captures)
                    .map(|i| {
                        let (from, to) = (slots[2 * i], slots[2 * i + 1]);
                        (!from.is_null() && !to.is_null()).then(|| {
                            // SAFETY: both point into `text`.
                            unsafe {
                                (
                                    from.offset_from(base) as usize / 2,
                                    to.offset_from(base) as usize / 2,
                                )
                            }
                        })
                    })
                    .collect(),
            )),
            0 => Ok(None),
            LRE_RET_TIMEOUT => Err(Failed::Stopped),
            _ => Err(Failed::OutOfMemory),
        }
    }
}

impl Drop for Regexps {
    fn drop(&mut self) {
        // SAFETY: made in `new`, freed once.
        unsafe {
            q::JS_FreeContext(self.ctx);
            q::JS_FreeRuntime(self.rt);
        }
    }
}

/// UTF-16 as UTF-8, lone surrogates as their 3-byte forms (what QuickJS
/// passes libregexp).
fn wtf8(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len());
    for c in char::decode_utf16(units.iter().copied()) {
        match c {
            Ok(c) => {
                let mut buf = [0; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            Err(e) => {
                let u = u32::from(e.unpaired_surrogate());
                out.extend_from_slice(&[
                    0xE0 | (u >> 12) as u8,
                    0x80 | ((u >> 6) & 0x3F) as u8,
                    0x80 | (u & 0x3F) as u8,
                ]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::JsString;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn compiles_and_matches_utf16() {
        let mut r = Regexps::new(Arc::new(AtomicBool::new(false)));
        let re = r
            .compile(JsString::of("(\\d+)-(x)?"), Flags::parse(&u("i")).unwrap())
            .unwrap();
        assert_eq!(re.captures, 3);
        let text = u("é 12-X 3-");
        let m = r.exec(&re, &text, 0, None).ok().unwrap().unwrap();
        assert_eq!(m, vec![Some((2, 6)), Some((2, 4)), Some((5, 6))]);
        let m = r.exec(&re, &text, 6, None).ok().unwrap().unwrap();
        assert_eq!(m, vec![Some((7, 9)), Some((7, 8)), None]);
        assert!(r.exec(&re, &text, 9, None).ok().unwrap().is_none());
        assert!(r.compile(JsString::of("a("), Flags::default()).is_err());
        let empty = r.compile(JsString::of(""), Flags::default()).unwrap();
        assert_eq!(
            r.exec(&empty, &[], 0, None).ok().unwrap(),
            Some(vec![Some((0, 0))])
        );
        assert!(Flags::parse(&u("gg")).is_none());
        assert!(Flags::parse(&u("y")).is_none());
    }

    #[test]
    fn runaway_matches_stop() {
        let stop = Arc::new(AtomicBool::new(true));
        let mut r = Regexps::new(stop);
        let re = r.compile(JsString::of("(a*)*b"), Flags::default()).unwrap();
        let text = u(&"a".repeat(40));
        assert!(r.exec(&re, &text, 0, None).is_err());
    }
}
