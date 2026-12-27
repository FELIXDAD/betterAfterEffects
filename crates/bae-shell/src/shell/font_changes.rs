//! Fonts installed or removed while BAE runs: the OS says so (macOS posts
//! `kCTFontManagerRegisteredFontsChangedNotification`, Windows sends
//! `WM_FONTCHANGE` to top-level windows) and the fonts are scanned again
//! ([`bae_text::reload_system_fonts`]).

use std::sync::{Arc, OnceLock};

use bae_ui::shell_part::ShellPart;

/// Who else has to know. (The OS hands its callbacks nothing of ours.)
static PARTS: OnceLock<Vec<Arc<dyn ShellPart>>> = OnceLock::new();

/// Scans the fonts again in the background; then text is laid out and drawn again: a missing
/// font that is now installed draws.
fn changed() {
    bae_text::reload_system_fonts(|| {
        bae_gpu::warm_up::request_redraw();
        for part in PARTS.get().into_iter().flatten() {
            part.fonts_changed();
        }
    });
}

#[cfg(target_os = "macos")]
pub(super) fn watch(parts: Vec<Arc<dyn ShellPart>>) {
    use std::ffi::c_void;
    let _ = PARTS.set(parts);

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFNotificationCenterGetLocalCenter() -> *mut c_void;
        fn CFNotificationCenterAddObserver(
            center: *mut c_void,
            observer: *const c_void,
            callback: extern "C" fn(
                *mut c_void,
                *mut c_void,
                *const c_void,
                *const c_void,
                *const c_void,
            ),
            name: *const c_void,
            object: *const c_void,
            behavior: isize,
        );
    }
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        static kCTFontManagerRegisteredFontsChangedNotification: *const c_void;
    }
    const DELIVER_IMMEDIATELY: isize = 4;

    extern "C" fn told(
        _: *mut c_void,
        _: *mut c_void,
        _: *const c_void,
        _: *const c_void,
        _: *const c_void,
    ) {
        changed();
    }

    // SAFETY: the local center lives for the process; the name is Core
    // Text's constant string; no observer object or user data is passed.
    unsafe {
        CFNotificationCenterAddObserver(
            CFNotificationCenterGetLocalCenter(),
            std::ptr::null(),
            told,
            kCTFontManagerRegisteredFontsChangedNotification,
            std::ptr::null(),
            DELIVER_IMMEDIATELY,
        );
    }
}

#[cfg(windows)]
pub(super) fn watch(hwnd: windows::Win32::Foundation::HWND, parts: Vec<Arc<dyn ShellPart>>) {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{WM_FONTCHANGE, WM_NCDESTROY};

    let _ = PARTS.set(parts);

    /// Beside the menu painter's subclass (ID 1).
    const ID: usize = 2;

    unsafe extern "system" fn proc(
        hwnd: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        match message {
            WM_FONTCHANGE => changed(),
            // SAFETY: removal uses the callback and ID it was added with.
            WM_NCDESTROY => unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(proc), ID);
            },
            _ => {}
        }
        // SAFETY: the arguments are the ones Windows passed in.
        unsafe { DefSubclassProc(hwnd, message, w, l) }
    }

    // SAFETY: the shell calls this on the window's thread with a live HWND.
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(proc), ID, 0);
    }
}
