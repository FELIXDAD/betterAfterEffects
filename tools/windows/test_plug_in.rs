//! An After Effects effect that fills its layer with one color, for `own_folders.py`: `rustc`
//! alone builds it, in a second. Its name and color come from the environment when it is built.
//! It says of After Effects' structs only what it uses, by where that is. No code of Adobe's.
//!
//!     PLUG_IN_NAME="BAE Test" PLUG_IN_COLOR=230,40,200 rustc --crate-type cdylib -C panic=abort -o test.aex test_plug_in.rs
//!
//! With `--cfg needs` Windows loads it only where `bae_beside.dll` is, with a function `beside`.
#![allow(clippy::missing_safety_doc, reason = "a program of a test")]

use std::ffi::{c_char, c_void};

const NAME: &str = concat!(env!("PLUG_IN_NAME"), "\0");
const COLOR: &str = env!("PLUG_IN_COLOR");

/// An effect of the host: its name, the one it is saved by, its category, the function; what it
/// is, the interface it was made for, a link.
type HasEffect = unsafe extern "C" fn(
    *mut c_void,
    *const u8,
    *const u8,
    *const u8,
    *const u8,
    i32,
    i32,
    i32,
    i32,
    *const u8,
) -> i32;

/// The start of what an effect answers with.
#[repr(C)]
pub struct Answer {
    version: u32,
    name: [c_char; 32],
    kept: *mut c_void,
    params: i32,
}

/// The start of a picture; its pixels are alpha, red, green, blue.
#[repr(C)]
pub struct Picture {
    reserved: [*mut c_void; 2],
    flags: i32,
    pixels: *mut u8,
    row: i32,
    width: i32,
    height: i32,
}

#[cfg(needs)]
#[link(name = "bae_beside", kind = "raw-dylib")]
unsafe extern "C" {
    fn beside();
}

const START: i32 = 1;
const PARAMS: i32 = 4;
const RENDER: i32 = 11;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn PluginDataEntryFunction2(
    host: *mut c_void,
    has_effect: Option<HasEffect>,
    _suites: *mut c_void,
    _host_name: *const c_char,
    _host_version: *const c_char,
) -> i32 {
    let Some(has_effect) = has_effect else {
        return 1;
    };
    let (name, kind) = (NAME.as_ptr(), i32::from_be_bytes(*b"eFKT"));
    let (category, main, link) = (b"BAE Test\0".as_ptr(), b"Main\0".as_ptr(), b"\0".as_ptr());
    unsafe { has_effect(host, name, name, category, main, kind, 13, 28, 0, link) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Main(
    command: i32,
    _asked: *mut c_void,
    answer: *mut Answer,
    _params: *mut c_void,
    output: *mut Picture,
    _more: *mut c_void,
) -> i32 {
    match command {
        START => {
            #[cfg(needs)]
            unsafe {
                beside()
            };
            unsafe { (*answer).version = 1 << 19 }
        }
        PARAMS => unsafe { (*answer).params = 1 },
        RENDER => {
            let mut pixel = [255; 4];
            for (to, from) in pixel[1..].iter_mut().zip(COLOR.split(',')) {
                *to = from.parse().unwrap_or(0);
            }
            let to = unsafe { &*output };
            for y in 0..to.height as isize {
                let row = unsafe { to.pixels.offset(y * to.row as isize) }.cast::<[u8; 4]>();
                for x in 0..to.width as usize {
                    unsafe { row.add(x).write(pixel) };
                }
            }
        }
        _ => {}
    }
    0
}
