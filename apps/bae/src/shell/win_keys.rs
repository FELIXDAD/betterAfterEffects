//! F10 on Windows (#430, #460 retest). Windows sends F10 as a "system" key:
//! winit hands `WM_SYSKEYDOWN` / `WM_SYSKEYUP` on to `DefWindowProc`, which
//! turns the release into `SC_KEYMENU` and enters the native menu bar, so F10
//! (AE: Switch to 3D View A) and Shift+F10 (the Default workspace) never work
//! as shortcuts. AE treats F10 as an ordinary key. The event loop's message
//! hook rewrites F10 pressed without Alt into a plain key message before winit
//! sees it. Alt released after a wheel gesture must also reach the UI without
//! entering the menu loop. A bare Alt and menu mnemonics keep their native behavior.

#[cfg(windows)]
use std::ffi::c_void;

const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_MOUSEHWHEEL: u32 = 0x020E;
const VK_MENU: usize = 0x12;
const VK_F10: usize = 0x79;
/// `lParam` bit 29 of a key message: Alt is held.
const ALT_HELD: isize = 1 << 29;

/// The leading fields of Win32's `MSG`.
#[cfg(windows)]
#[repr(C)]
struct MsgHead {
    hwnd: *mut c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
}

/// The plain key message for a system key message, if it is F10 without Alt.
fn plain(message: u32, wparam: usize, lparam: isize) -> Option<u32> {
    if wparam != VK_F10 || lparam & ALT_HELD != 0 {
        return None;
    }
    match message {
        WM_SYSKEYDOWN => Some(WM_KEYDOWN),
        WM_SYSKEYUP => Some(WM_KEYUP),
        _ => None,
    }
}

/// Whether the current Alt press has been used for scrolling in this window.
#[derive(Default)]
struct AltWheel {
    window: Option<usize>,
    turned: bool,
}

impl AltWheel {
    fn translate(&mut self, window: usize, message: u32, key: usize, lparam: isize) -> Option<u32> {
        match message {
            WM_SYSKEYDOWN | WM_KEYDOWN if key == VK_MENU && lparam & (1 << 30) == 0 => {
                self.window = Some(window);
                self.turned = false;
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL if self.window == Some(window) => self.turned = true,
            WM_SYSKEYUP | WM_KEYUP if key == VK_MENU => {
                let used = self.window.take() == Some(window) && self.turned;
                if used && message == WM_SYSKEYUP {
                    return Some(WM_KEYUP);
                }
            }
            _ => {}
        }
        plain(message, key, lparam)
    }
}

#[cfg(windows)]
pub fn hook() -> impl FnMut(*const c_void) -> bool {
    let mut alt = AltWheel::default();
    move |msg| {
        // SAFETY: winit passes the mutable MSG it is about to dispatch. Its leading
        // fields match MsgHead; only the message type is changed, during this call.
        let m = unsafe { &mut *msg.cast::<MsgHead>().cast_mut() };
        if let Some(message) = alt.translate(m.hwnd as usize, m.message, m.wparam, m.lparam) {
            m.message = message;
        }
        false
    }
}

/// egui-winit suppresses text with Ctrl held and maps Ctrl+C/X/V to clipboard
/// events. Use the characters Windows actually sent, including Ctrl's effect.
#[cfg(windows)]
pub fn restore_altgr(
    events: &mut Vec<egui::Event>,
    before: usize,
    mods: egui::Modifiers,
    text: Option<&str>,
) {
    use egui::Event;
    if mods.ctrl
        && mods.alt
        && let Some(text) = text
        && !text.is_empty()
        && !text.chars().any(char::is_control)
    {
        if matches!(
            events.get(before),
            Some(Event::Copy | Event::Cut | Event::Paste(_))
        ) {
            events.truncate(before);
        }
        events.push(Event::Text(text.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn altgr_keeps_printable_text_and_leaves_control_keys_alone() {
        use egui::{Event, Modifiers};
        let mods = Modifiers::CTRL | Modifiers::ALT | Modifiers::COMMAND;
        let mut events = vec![Event::Copy];
        restore_altgr(&mut events, 1, mods, None);
        restore_altgr(&mut events, 1, mods, Some("\u{13}"));
        restore_altgr(&mut events, 1, Modifiers::ALT, Some("s"));
        assert_eq!(events, [Event::Copy]);
        events.push(Event::Cut);
        restore_altgr(&mut events, 1, mods, Some("ź"));
        assert_eq!(events, [Event::Copy, Event::Text("ź".into())]);
    }

    #[test]
    fn alt_wheel_releases_to_the_editor_and_the_next_bare_alt_opens_the_menu() {
        let mut alt = AltWheel::default();
        assert_eq!(alt.translate(1, WM_SYSKEYDOWN, VK_MENU, 0), None);
        assert_eq!(alt.translate(1, WM_MOUSEWHEEL, 0, 0), None);
        assert_eq!(alt.translate(1, WM_SYSKEYDOWN, VK_MENU, 1 << 30), None);
        assert_eq!(alt.translate(1, WM_SYSKEYUP, VK_MENU, 0), Some(WM_KEYUP));
        assert_eq!(alt.translate(1, WM_SYSKEYDOWN, VK_MENU, 0), None);
        assert_eq!(alt.translate(2, WM_MOUSEWHEEL, 0, 0), None);
        assert_eq!(alt.translate(1, WM_SYSKEYUP, VK_MENU, 0), None);
    }

    #[test]
    fn f10_without_alt_becomes_a_plain_key() {
        assert_eq!(plain(WM_SYSKEYDOWN, VK_F10, 0), Some(WM_KEYDOWN));
        assert_eq!(plain(WM_SYSKEYUP, VK_F10, 0), Some(WM_KEYUP));
        assert_eq!(plain(WM_SYSKEYDOWN, VK_F10, ALT_HELD), None, "Alt+F10");
        assert_eq!(plain(WM_SYSKEYDOWN, 0x12, 0), None, "Alt");
        assert_eq!(plain(WM_KEYDOWN, VK_F10, 0), None);
    }
}
