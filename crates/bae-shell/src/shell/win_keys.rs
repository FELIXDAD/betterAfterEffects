//! F10 on Windows (#430, #460 retest). Windows sends F10 as a "system" key:
//! winit hands `WM_SYSKEYDOWN` / `WM_SYSKEYUP` on to `DefWindowProc`, which
//! turns the release into `SC_KEYMENU` and enters the native menu bar, so F10
//! (AE: Switch to 3D View A) and Shift+F10 (the Default workspace) never work
//! as shortcuts. AE treats F10 as an ordinary key. The event loop's message
//! hook rewrites F10 pressed without Alt into a plain key message before winit
//! sees it. Alt released after a wheel gesture must also reach the UI without
//! entering the menu loop. A bare Alt and menu mnemonics keep their native behavior,
//! but for a letter that is a shortcut with Alt ([`follow`]).

#[cfg(windows)]
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};

use bae_ui::keymap::Keymap;

const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
const WM_CHAR: u32 = 0x0102;
const WM_SYSCHAR: u32 = 0x0106;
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

/// The letters and digits that are shortcuts with Alt alone, a bit each.
static WITH_ALT: AtomicU64 = AtomicU64::new(0);

fn bit(c: char) -> u64 {
    c.to_digit(36).map_or(0, |i| 1 << i)
}

fn with_alt(keymap: &Keymap) -> u64 {
    let of = |chord: &bae_ui::keymap::Chord| {
        let alone = chord.alt && !(chord.command || chord.mac_ctrl || chord.shift);
        let mut name = chord.key.symbol_or_name().chars();
        match (alone, name.next(), name.next()) {
            (true, Some(c), None) => bit(c),
            _ => 0,
        }
    };
    keymap
        .bindings
        .iter()
        .map(|b| of(&b.chord))
        .fold(0, |a, b| a | b)
}

/// The shortcuts are those of `keymap` now. Alt+W is the Roto Brush (AE), and Windows opened the
/// Window menu besides: where no menu has the letter underlined, the first letter of its name
/// counts. The first stroke went into closing it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn follow(keymap: &Keymap) {
    WITH_ALT.store(with_alt(keymap), Ordering::Relaxed);
}

/// The plain message for the character of a shortcut with Alt: `DefWindowProc` looks for a menu
/// with that letter only in a system one.
fn shortcut(message: u32, wparam: usize, lparam: isize, with_alt: u64) -> Option<u32> {
    let c = u8::try_from(wparam).ok().map(char::from)?;
    let is = message == WM_SYSCHAR && lparam & ALT_HELD != 0 && with_alt & bit(c) != 0;
    is.then_some(WM_CHAR)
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
            .or_else(|| shortcut(message, key, lparam, WITH_ALT.load(Ordering::Relaxed)))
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

/// Whether egui-winit looks for text on the clipboard when this key goes down.
pub fn pastes(
    mods: egui::Modifiers,
    key: (&winit::keyboard::Key, winit::keyboard::PhysicalKey),
) -> bool {
    use winit::keyboard::{Key, KeyCode, NamedKey};
    // (Which key it is, as egui-winit has it: a letter egui does not know goes by its place.)
    let known = match key.0 {
        Key::Character(c) => egui::Key::from_name(c),
        _ => None,
    };
    match key.0 {
        Key::Named(NamedKey::Paste) => true,
        Key::Named(NamedKey::Insert) => mods.shift,
        _ if known.is_some() => mods.command && known == Some(egui::Key::V),
        _ => mods.command && key.1 == KeyCode::KeyV,
    }
}

/// Ctrl+V reaches BAE also where the clipboard has no text, as after a copy in Illustrator:
/// egui-winit looks for text there and, if there is none, drops the press. A held key does not
/// paste again and again. (macOS: the menu has the shortcut.)
pub fn restore_paste(
    events: &mut Vec<egui::Event>,
    before: usize,
    mods: egui::Modifiers,
    key: (&winit::keyboard::Key, winit::keyboard::PhysicalKey),
    repeat: bool,
) {
    if pastes(mods, key) && !repeat && events.len() == before {
        events.push(egui::Event::Paste(String::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy in Illustrator leaves no text: egui-winit gives no event for Ctrl+V then.
    #[test]
    fn ctrl_v_pastes_without_text_on_the_clipboard() {
        use egui::{Event, Modifiers};
        use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
        let v = Key::Character("v".into());
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let got = |mut events: Vec<Event>, mods, key: &Key, repeat| {
            let key = (key, PhysicalKey::Code(KeyCode::KeyV));
            restore_paste(&mut events, 0, mods, key, repeat);
            events
        };
        assert_eq!(got(vec![], ctrl, &v, false), [Event::Paste(String::new())]);
        // With Caps Lock, on a Russian keyboard, with an input method.
        let others = ["V", "м"].map(|c| Key::Character(c.into()));
        for key in others.iter().chain([&Key::Named(NamedKey::Process)]) {
            assert_eq!(got(vec![], ctrl, key, false).len(), 1, "{key:?}");
        }
        let paste = Key::Named(NamedKey::Paste);
        assert_eq!(got(vec![], Modifiers::NONE, &paste, false).len(), 1);
        // With text it is there already; held down it goes on with that alone.
        let text = vec![Event::Paste("a".into())];
        assert_eq!(got(text.clone(), ctrl, &v, false), text);
        assert_eq!(got(vec![], ctrl, &v, true), []);
        // Typing.
        assert_eq!(got(vec![], Modifiers::NONE, &v, false), []);
        assert_eq!(got(vec![], ctrl, &Key::Character("b".into()), false), []);
    }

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
    fn a_shortcut_with_alt_opens_no_menu_and_the_other_letters_do() {
        use bae_ui::keymap::Binding;
        let bindings = [
            ("Alt+W", "roto"),
            ("Alt+4", "alpha"),
            ("Ctrl+Alt+F", "fit"),
            ("Alt+Shift+E", "other"),
            ("E", "effects"),
            ("Alt+F10", "view"),
        ];
        let keymap = Keymap::new(
            "test",
            bindings
                .map(|(chord, action)| Binding::new(chord, action))
                .to_vec(),
        );
        let keys = with_alt(&keymap);
        let press = |c: char, lparam| shortcut(WM_SYSCHAR, c as usize, lparam, keys);
        for c in ['w', 'W', '4'] {
            assert_eq!(press(c, ALT_HELD), Some(WM_CHAR), "{c}");
        }
        for c in ['f', 'e', 'v', ' ', '-'] {
            assert_eq!(press(c, ALT_HELD), None, "{c}");
        }
        assert_eq!(press('w', 0), None);
        assert_eq!(shortcut(WM_CHAR, 'w' as usize, ALT_HELD, keys), None);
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
