//! Caps Lock from the system (egui and winit do not report it), for
//! [`bae_ui::keylocks::KeyLocks`].

#[cfg(target_os = "macos")]
pub(super) fn on() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceFlagsState(state: i32) -> u64;
    }
    // kCGEventSourceStateCombinedSessionState, kCGEventFlagMaskAlphaShift.
    // SAFETY: a pure query of the modifier state; no pointers involved.
    unsafe { CGEventSourceFlagsState(0) & (1 << 16) != 0 }
}

#[cfg(windows)]
pub(super) fn on() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};
    // SAFETY: a pure query of the key's toggle state; no pointers involved.
    unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) & 1 != 0 }
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn on() -> bool {
    false
}
