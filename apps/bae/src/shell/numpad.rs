//! Numpad keys for AE's shortcuts (#261). egui has no numpad keys: egui-winit
//! reports numpad digits as the main digits, numpad `*` not at all. The shell
//! replaces the key event of a numpad press with the function key
//! `bae_ui::keymap::NUMPAD` gives it (`PadMultiply` = F21 …); the text the press
//! types stays, so text fields still get it.

use winit::keyboard::KeyCode;

/// The key standing for a numpad press, if AE's shortcuts use it. Only presses
/// that type a character: with NumLock off (Windows) numpad 4 / 6 / 8 / 2 / 7 /
/// 1 / 9 / 3 / . are arrows, Home, End, Page Up / Down and Delete
/// and stay those keys.
pub fn key(code: KeyCode, logical: &winit::keyboard::Key) -> Option<egui::Key> {
    #[cfg(target_os = "macos")]
    if matches!(code, KeyCode::NumLock | KeyCode::NumpadClear) {
        return Some(egui::Key::BrowserBack);
    }
    // AE binds both Num 0 and Num Insert to the same preview transport.
    let pad_insert = code == KeyCode::Numpad0
        && matches!(
            logical,
            winit::keyboard::Key::Named(winit::keyboard::NamedKey::Insert)
        );
    if !pad_insert && !matches!(logical, winit::keyboard::Key::Character(_)) {
        return None;
    }
    let name = match code {
        KeyCode::NumpadMultiply => "PadMultiply",
        KeyCode::NumpadDivide => "PadSlash",
        KeyCode::NumpadAdd => "PadPlus",
        KeyCode::NumpadSubtract => "PadMinus",
        KeyCode::NumpadDecimal | KeyCode::NumpadComma => "PadDecimal",
        KeyCode::Numpad0 => "Pad0",
        KeyCode::Numpad1 => "Pad1",
        KeyCode::Numpad2 => "Pad2",
        KeyCode::Numpad3 => "Pad3",
        KeyCode::Numpad4 => "Pad4",
        KeyCode::Numpad5 => "Pad5",
        KeyCode::Numpad6 => "Pad6",
        KeyCode::Numpad7 => "Pad7",
        KeyCode::Numpad8 => "Pad8",
        KeyCode::Numpad9 => "Pad9",
        _ => return None,
    };
    bae_ui::keymap::NUMPAD
        .iter()
        .find(|(n, ..)| *n == name)
        .map(|(_, k, _)| *k)
}

/// Gives the Enter key events egui-winit added for a numpad Enter press
/// (`events[from..]`) the physical key `PAD_ENTER`: text fields and dialogs
/// still take the press as Enter, shortcuts as AE's numpad Enter (Fn+Return on
/// a Mac laptop, which macOS reports as the keypad Enter).
pub fn mark_pad_enter(events: &mut [egui::Event], from: usize, code: KeyCode) {
    if code != KeyCode::NumpadEnter {
        return;
    }
    for e in events.iter_mut().skip(from) {
        if let egui::Event::Key {
            key: egui::Key::Enter,
            physical_key,
            ..
        } = e
        {
            *physical_key = Some(bae_ui::keymap::PAD_ENTER);
        }
    }
}

/// The modifiers held in a window, as its own events had them. egui's may be
/// older: a change can come in with the press itself before any frame ran (Alt
/// held, then numpad `*`, right after startup on Windows, #537), and one that
/// comes with a click while a slow frame is drawn waits for two frames more
/// (`bae_ui::clicks::split_passes`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Held {
    pub now: egui::Modifiers,
    /// When Shift last went up ([`restore_shift`]).
    pub shift_up: Option<std::time::Instant>,
}

impl Held {
    /// Takes a change, as egui-winit reads it.
    pub fn change(&mut self, to: winit::keyboard::ModifiersState) {
        let (ctrl, logo) = (to.control_key(), to.super_key());
        if self.now.shift && !to.shift_key() {
            self.shift_up = Some(std::time::Instant::now());
        }
        self.now = egui::Modifiers {
            alt: to.alt_key(),
            ctrl,
            shift: to.shift_key(),
            mac_cmd: cfg!(target_os = "macos") && logo,
            command: if cfg!(target_os = "macos") {
                logo
            } else {
                ctrl
            },
        };
    }
}

/// Replaces the key events egui-winit added for one numpad press (`events[from..]`)
/// with one event of `pad`, with their modifiers (or `modifiers` when there was
/// none: numpad `*`).
pub fn rewrite(
    events: &mut Vec<egui::Event>,
    from: usize,
    pad: egui::Key,
    pressed: bool,
    repeat: bool,
    mut modifiers: egui::Modifiers,
) {
    let mut i = from;
    while i < events.len() {
        if let egui::Event::Key { modifiers: m, .. } = events[i] {
            modifiers = m;
            events.remove(i);
        } else {
            i += 1;
        }
    }
    events.push(egui::Event::Key {
        key: pad,
        physical_key: Some(pad),
        pressed,
        repeat,
        modifiers,
    });
}

/// Windows lets go of Shift for a moment around a numpad key pressed with
/// NumLock on (a fake Shift up, the key as its navigation key, a fake Shift
/// down), so Shift+numpad 3 (or Shift+Page Down sent with the numpad's scan
/// code) arrives as a bare Page Down. AE still reads Shift+Page Down (10
/// frames, #468): a navigation key from the numpad right after Shift went up
/// keeps Shift.
pub fn restore_shift(
    events: &mut [egui::Event],
    from: usize,
    code: KeyCode,
    logical: &winit::keyboard::Key,
    shift_up: Option<std::time::Instant>,
) {
    use winit::keyboard::{Key, NamedKey};
    let numpad = matches!(
        code,
        KeyCode::Numpad0
            | KeyCode::Numpad1
            | KeyCode::Numpad2
            | KeyCode::Numpad3
            | KeyCode::Numpad4
            | KeyCode::Numpad5
            | KeyCode::Numpad6
            | KeyCode::Numpad7
            | KeyCode::Numpad8
            | KeyCode::Numpad9
            | KeyCode::NumpadDecimal
    );
    let navigation = matches!(
        logical,
        Key::Named(
            NamedKey::PageUp
                | NamedKey::PageDown
                | NamedKey::Home
                | NamedKey::End
                | NamedKey::ArrowUp
                | NamedKey::ArrowDown
                | NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::Insert
                | NamedKey::Delete
        )
    );
    let just_up = shift_up.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(50));
    if !(cfg!(windows) && numpad && navigation && just_up) {
        return;
    }
    for e in events.iter_mut().skip(from) {
        if let egui::Event::Key { modifiers, .. } = e {
            modifiers.shift = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shift+Page Down from the numpad on Windows: Shift released a moment
    /// before the key still counts (#468); a Page Down long after does not.
    #[test]
    #[cfg(windows)]
    fn numpad_navigation_keeps_a_just_released_shift() {
        use winit::keyboard::{Key, NamedKey};
        let page_down = || egui::Event::Key {
            key: egui::Key::PageDown,
            physical_key: Some(egui::Key::Num3),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let shifted =
            |e: &egui::Event| matches!(e, egui::Event::Key { modifiers, .. } if modifiers.shift);
        let logical = Key::Named(NamedKey::PageDown);
        let mut events = vec![page_down()];
        let now = std::time::Instant::now();
        restore_shift(&mut events, 0, KeyCode::Numpad3, &logical, Some(now));
        assert!(shifted(&events[0]));
        let mut events = vec![page_down()];
        let long_ago = now.checked_sub(std::time::Duration::from_secs(1));
        restore_shift(&mut events, 0, KeyCode::Numpad3, &logical, long_ago);
        assert!(!shifted(&events[0]));
        // The dedicated Page Down key is left alone.
        let mut events = vec![page_down()];
        restore_shift(&mut events, 0, KeyCode::PageDown, &logical, Some(now));
        assert!(!shifted(&events[0]));
    }

    /// The numpad Enter keeps Enter as its key (text fields, dialogs) and gets
    /// the PadEnter physical key; the main Enter stays as it is.
    #[test]
    fn numpad_enter_is_marked() {
        let enter = || egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::ALT,
        };
        let mut events = vec![enter()];
        mark_pad_enter(&mut events, 0, KeyCode::NumpadEnter);
        assert!(matches!(
            events[0],
            egui::Event::Key { key: egui::Key::Enter, physical_key: Some(p), .. }
                if p == bae_ui::keymap::PAD_ENTER
        ));
        let pad = bae_ui::Chord::parse("Alt+PadEnter").unwrap();
        let egui::Event::Key {
            key,
            physical_key,
            modifiers,
            ..
        } = events[0]
        else {
            unreachable!()
        };
        assert!(pad.matches(key, physical_key, modifiers));
        let mut events = vec![enter()];
        mark_pad_enter(&mut events, 0, KeyCode::Enter);
        assert!(!bae_ui::keymap::is_pad_enter(&events[0]));
    }

    /// Alt pressed after the last frame still counts for numpad `*` (#537).
    #[test]
    fn queued_modifier_changes_count() {
        use winit::keyboard::ModifiersState;
        let mut held = Held::default();
        held.change(ModifiersState::ALT);
        assert_eq!(held.now, egui::Modifiers::ALT);
        held.change(ModifiersState::SHIFT);
        assert!(held.now.shift && held.shift_up.is_none());
        held.change(ModifiersState::empty());
        assert_eq!(held.now, egui::Modifiers::NONE);
        assert!(held.shift_up.is_some());
    }

    /// A click and Ctrl while a slow frame is drawn: in the next one egui does not know of Ctrl yet.
    /// A V pressed then is still Ctrl+V (it pasted nothing where the clipboard has no text).
    #[test]
    fn ctrl_counts_right_after_a_click() {
        let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        let button = |pressed| egui::Event::PointerButton {
            pos: egui::pos2(5.0, 5.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let input = egui::RawInput {
            events: vec![
                button(true),
                button(false),
                egui::Event::ModifiersChanged(ctrl),
            ],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        bae_ui::clicks::split_passes(&ctx);
        let frame = |input| ctx.run_ui(input, |_| {}).textures_delta.clear();
        frame(input);
        assert!(!ctx.input(|i| i.modifiers.ctrl));
        let mut held = Held::default();
        held.change(winit::keyboard::ModifiersState::CONTROL);
        assert!(held.now.ctrl);
        assert_eq!(held.now.command, cfg!(not(target_os = "macos")));
        // egui hears of it, two frames later.
        for _ in 0..2 {
            frame(egui::RawInput::default());
        }
        assert!(ctx.input(|i| i.modifiers.ctrl));
    }

    /// Numpad 1 is its own key (not the main 1) and still types "1".
    #[test]
    fn numpad_presses_become_their_own_keys() {
        let ch = |c: &str| winit::keyboard::Key::Character(c.into());
        let pad1 = key(KeyCode::Numpad1, &ch("1")).unwrap();
        assert_eq!(bae_ui::Chord::parse("Pad1").unwrap().key, pad1);
        let mut events = vec![
            egui::Event::Key {
                key: egui::Key::Num1,
                physical_key: Some(egui::Key::Num1),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::ALT,
            },
            egui::Event::Text("1".into()),
        ];
        rewrite(&mut events, 0, pad1, true, false, egui::Modifiers::NONE);
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], egui::Event::Text(ref t) if t == "1"));
        assert!(matches!(
            events[1],
            egui::Event::Key { key, modifiers, .. } if key == pad1 && modifiers.alt
        ));
        assert!(key(KeyCode::Digit1, &ch("1")).is_none());
        let insert = winit::keyboard::Key::Named(winit::keyboard::NamedKey::Insert);
        assert_eq!(
            key(KeyCode::Numpad0, &insert),
            key(KeyCode::Numpad0, &ch("0"))
        );
        assert!(key(KeyCode::Digit0, &ch("0")).is_none());
        assert!(key(KeyCode::NumpadMultiply, &ch("*")).is_some());
        // NumLock off: numpad 4 is the left arrow, not Pad4.
        let left = winit::keyboard::Key::Named(winit::keyboard::NamedKey::ArrowLeft);
        assert!(key(KeyCode::Numpad4, &left).is_none());
    }
}
