//! The After Effects command catalog: every AE 26 main-menu item
//! (`docs/reference/ae/menus.json`) and every default shortcut command
//! (`docs/reference/ae/shortcuts.json`) mapped to a BAE action id, with the agent
//! that implements it and its status.
//!
//! This is the shared table of the AE-parity work: the menu bar, the AE keymap, scripts'
//! menu commands and `docs/ui/ae-commands.md` are built from it. The document is generated
//! from these tables; `BAE_UPDATE_DOCS=1 cargo test -p bae-ui-motion catalog` rewrites it
//! and a test fails while it is stale. The app reads the tables from `catalog.bin`,
//! which `build.rs` generates from the source tables (see `blob`).
//!
//! Only data: what the menu bar and the keymap make of it is `bae_ui_motion::catalog`.
//!
//! Action ids follow `docs/ui/ae-commands.md` ("动作 id 命名"): existing ids are
//! kept (`app.* file.* edit.* window.* workspace.* help.*`, `motion.*`,
//! `viewer.*` / `timeline.*` panel actions); new UI actions are
//! `motion.<area>.<snake_case AE title>` where area is an AE top-level menu
//! (`file edit comp layer effect anim view window help`) or `tool`, `timeline`,
//! `viewer`, `project`, `panel`. Variants of one action differ by parameters
//! (`motion.layer.blending_mode {"mode": "multiply"}`).

mod blob;
// The source tables are compiled into tests only; the app reads them from the
// compressed `catalog.bin` that `build.rs` generates from them (see `blob`).
#[cfg(test)]
mod encode;
#[cfg(test)]
mod keys;
#[cfg(test)]
mod menu;
#[cfg(test)]
mod zh;

#[cfg(test)]
use keys::{KEYS, MAC_KEYS};
#[cfg(test)]
use menu::{EFFECT_CATEGORIES, MAC_APP_MENU, MENUS};
#[cfg(test)]
use zh::MENU_ZH;

pub mod script;
mod types;
pub use types::*;

/// The Composition Mini-Flowchart follows the pointer, whatever panel has focus.
pub const MINI_FLOW: &str = "motion.comp.composition_mini_flowchart";

/// The top-level menus in AE's order: `(English title, entries)`.
pub fn menus() -> &'static [(&'static str, &'static [Node])] {
    blob::tables().menus
}

/// The macOS application menu (About, Settings ▸ the Preferences pages,
/// Services, Hide, Hide Others, Show All, Quit).
pub fn mac_app_menu() -> &'static [Node] {
    blob::tables().mac_app_menu
}

/// AE's effect categories (English, as in AE), in English alphabetical order;
/// the menu sorts them by their localized title like AE.
pub fn effect_categories() -> &'static [&'static str] {
    blob::tables().effect_categories
}

/// Chinese titles of the menu entries (`bae_ui::i18n` pairs).
pub fn menu_zh() -> &'static [(&'static str, &'static str)] {
    blob::tables().zh
}

/// AE 26's effects by category (299; the Effect menu lists them, greying the
/// ones no effect module implements).
pub fn ae_effects() -> &'static [AeEffect] {
    blob::tables().effects
}

/// Every AE default-shortcut command (`docs/reference/ae/shortcuts.json`) plus
/// the menu shortcuts AE's file does not list, in AE's order.
pub fn keys() -> &'static [Key] {
    blob::tables().keys
}

/// The commands whose macOS shortcuts are not the Windows ones with Ctrl → ⌘
/// and Alt → Option: `(context, command, keys in AE's macOS notation)`.
pub fn mac_keys() -> &'static [(&'static str, &'static str, &'static str)] {
    blob::tables().mac_keys
}

impl Key {
    /// AE's default chords for this command on Windows (`mac = false`) or macOS,
    /// in BAE notation (see [`chords`]). On macOS they are the ones AE uses with
    /// "Use System Shortcut Keys" on (its default): the system keeps ⌘H, ⌥⌘H and
    /// ⌘M (`MacSysShortcutsStd`; the `MacSysShortcutsAlt` set is for the setting
    /// off) and AE's own commands on them get Control (see [`mac_system_key`]).
    pub fn chords(&self, mac: bool) -> Vec<String> {
        if !mac {
            if self.flags & MAC_ONLY != 0 {
                return Vec::new();
            }
            return chords(self.keys, false);
        }
        if self.context == "MacSysShortcutsAlt" {
            return Vec::new();
        }
        let file = match mac_keys()
            .iter()
            .find(|(ctx, cmd, _)| *ctx == self.context && *cmd == self.command)
        {
            Some((_, _, keys)) => mac_chords(keys),
            None => chords(self.keys, true),
        };
        if self.context == "MacSysShortcutsStd" {
            return file;
        }
        file.into_iter().map(mac_system_key).collect()
    }

    /// The BAE panel kind the AE context corresponds to (`None` = everywhere).
    pub fn scope(&self) -> Option<&'static str> {
        // The mini-flowchart follows the pointer across workbench panels.
        if self.action == MINI_FLOW {
            return None;
        }
        context_scope(self.context)
    }
}

/// BAE panel kind for an AE shortcut context; `None` for application-wide
/// contexts (AE's comp/timeline contexts are application-wide in BAE: the motion
/// actions work whichever motion panel has focus).
pub fn context_scope(context: &str) -> Option<&'static str> {
    Some(match context {
        "CCompMarkerCmd" | "COutline" | "CTopic" | "TLOutlinePano" => "timeline",
        "CDirTabPanel" | "CItem" | "CPanoProjItem" => "composition",
        "CPanoECOutline" => "effect_controls",
        "CDirItemTabPanelTime" | "CPanoProjFootage" => "footage",
        "CPanoProjLayer" | "CPanoProjLayerPano" | "CPanoProjLayerPanoMask" => "layer",
        "CPanoRender" | "RQOutlinePano" => "render_queue",
        "POutlinePano" => "project",
        "FloPano" => "flowchart",
        "Tracker" => "tracker",
        "CCompCloneCmd" => "clone_tool",
        "CCompPaintCmd" => "paint_tool",
        "CameraToolUI" => "camera_tool",
        "TextLayerUI" => "text_editing",
        "CSwitchboardModal" => "dialog",
        _ => return None,
    })
}

/// The English title AE shows on macOS for a catalog title (`menus.json` is the
/// Windows menu bar): Finder instead of Explorer.
pub fn mac_title(title: &str) -> &str {
    match title {
        "Reveal in Explorer" => "Reveal in Finder",
        other => other,
    }
}

/// The English title shown on the platform BAE runs on.
pub fn shown_title(title: &str) -> &str {
    // Until somebody has opened such copies in the After Effects they are for.
    match title {
        "Save a Copy As 25.x..." => return "Save a Copy As 25.x... (Test)",
        "Save a Copy As 24.x..." => return "Save a Copy As 24.x... (Test)",
        "Save a Copy As 23.x..." => return "Save a Copy As 23.x... (Test)",
        _ => {}
    }
    if cfg!(target_os = "macos") {
        mac_title(title)
    } else {
        title
    }
}

/// Visit every item of a menu tree, depth first, with its English path.
pub fn walk(
    nodes: &'static [Node],
    path: &mut Vec<&'static str>,
    f: &mut dyn FnMut(&[&'static str], &'static Item),
) {
    for n in nodes {
        match n {
            Node::Item(it) => f(path, it),
            Node::Submenu(s) => {
                path.push(s.title);
                walk(s.children, path, f);
                path.pop();
            }
            Node::Separator | Node::Effects => {}
        }
    }
}

/// Every menu item with its English path (top-level menu first), the macOS
/// application menu (path `BAE`) included.
pub fn menu_items() -> Vec<(Vec<&'static str>, &'static Item)> {
    let mut out = Vec::new();
    let (menus, app) = (menus(), mac_app_menu());
    let tops = menus.iter().copied().chain([("BAE", app)]);
    for (top, nodes) in tops {
        let mut path = vec![top];
        walk(nodes, &mut path, &mut |p, it| out.push((p.to_vec(), it)));
    }
    out
}

/// AE shortcuts in AE's notation turned into BAE chord strings (`Cmd` = ⌘ on
/// macOS / Ctrl on Windows, `Ctrl` = the macOS Control key) for one platform.
/// Chords with `macControl` exist on macOS only. Keys BAE cannot bind yet (numpad
/// keys) are kept in AE's spelling (`Pad0`, `PadMultiply`).
pub fn chords(keys: &str, mac: bool) -> Vec<String> {
    keys.split('|')
        .filter(|k| !k.is_empty())
        .filter_map(|k| {
            let parts: Vec<&str> = k.split('+').collect();
            let (key, mods) = match parts.split_last() {
                // "Ctrl++" style is not used by AE; a trailing empty part means '+'.
                Some((key, mods)) => (*key, mods),
                None => return None,
            };
            let mut ctrl = false;
            let mut cmd = false;
            let mut alt = false;
            let mut shift = false;
            for m in mods {
                match *m {
                    "Ctrl" => cmd = true,
                    "Alt" => alt = true,
                    "Shift" => shift = true,
                    "macControl" => {
                        if !mac {
                            return None;
                        }
                        ctrl = true;
                    }
                    _ => return None,
                }
            }
            Some(chord_string(ctrl, cmd, alt, shift, key))
        })
        .collect()
}

/// A macOS chord of AE's shortcut file as AE binds it: Hide (⌘H), Hide Others
/// (⌥⌘H) and Minimize (⌘M) belong to the system, so with "Use System Shortcut
/// Keys" on (AE's default) AE adds Control to its commands on them
/// (`docs/reference/ae/mac/menus.md` 5.4).
pub fn mac_system_key(chord: String) -> String {
    if ["Cmd+H", "Cmd+Alt+H", "Cmd+M"].contains(&chord.as_str()) {
        format!("Ctrl+{chord}")
    } else {
        chord
    }
}

/// AE's macOS notation (`Cmd+Option+macControl+H`) in BAE chord strings.
pub fn mac_chords(keys: &str) -> Vec<String> {
    keys.split('|')
        .filter(|k| !k.is_empty())
        .filter_map(|k| {
            let parts: Vec<&str> = k.split('+').collect();
            let (key, mods) = parts.split_last()?;
            let (mut ctrl, mut cmd, mut alt, mut shift) = (false, false, false, false);
            for m in mods {
                match *m {
                    "Cmd" => cmd = true,
                    "Option" => alt = true,
                    "Shift" => shift = true,
                    "macControl" => ctrl = true,
                    _ => return None,
                }
            }
            Some(chord_string(ctrl, cmd, alt, shift, key))
        })
        .collect()
}

fn chord_string(ctrl: bool, cmd: bool, alt: bool, shift: bool, key: &str) -> String {
    let mut s = String::new();
    if ctrl {
        s.push_str("Ctrl+");
    }
    if cmd {
        s.push_str("Cmd+");
    }
    if alt {
        s.push_str("Alt+");
    }
    if shift {
        s.push_str("Shift+");
    }
    s.push_str(ae_key_name(key));
    s
}

/// BAE key name (`egui::Key::name`) for an AE key name, or the AE name for keys
/// BAE does not distinguish yet (numpad).
pub fn ae_key_name(key: &str) -> &str {
    match key {
        "." => "Period",
        "Comma" => "Comma",
        "/" => "Slash",
        "Backslash" => "Backslash",
        ";" => "Semicolon",
        "SingleQuote" => "Quote",
        "`" => "Backtick",
        "=" => "Equals",
        "-" => "Minus",
        "[" => "OpenBracket",
        "]" => "CloseBracket",
        "HOME" => "Home",
        "END" => "End",
        "PageUP" => "PageUp",
        "PageDOWN" => "PageDown",
        "LeftArrow" => "ArrowLeft",
        "RightArrow" => "ArrowRight",
        "UpArrow" => "ArrowUp",
        "DownArrow" => "ArrowDown",
        // AE: "Delete" is the backspace key, "FwdDel" the forward delete key,
        // "Return" the main Enter key and "Enter" the numpad Enter key.
        "Delete" => "Backspace",
        "FwdDel" => "Delete",
        "Return" => "Enter",
        "Enter" => "PadEnter",
        "0" => "0",
        "1" => "1",
        "2" => "2",
        "3" => "3",
        "4" => "4",
        "5" => "5",
        "6" => "6",
        "7" => "7",
        "8" => "8",
        "9" => "9",
        other => other,
    }
}

/// Display form of a BAE chord string for docs: `Ctrl+Alt+F` (Windows) or
/// `Cmd+Opt+F` (macOS).
pub fn display_chord(chord: &str, mac: bool) -> String {
    chord
        .split('+')
        .map(|p| match (p, mac) {
            ("Cmd", false) => "Ctrl",
            ("Cmd", true) => "Cmd",
            ("Ctrl", true) => "Control",
            ("Alt", true) => "Opt",
            ("Period", _) => ".",
            ("Comma", _) => ",",
            ("Slash", _) => "/",
            ("Backslash", _) => "\\",
            ("Semicolon", _) => ";",
            ("Quote", _) => "'",
            ("Backtick", _) => "`",
            ("Equals", _) => "=",
            ("Minus", _) => "-",
            ("OpenBracket", _) => "[",
            ("CloseBracket", _) => "]",
            ("ArrowLeft", _) => "Left",
            ("ArrowRight", _) => "Right",
            ("ArrowUp", _) => "Up",
            ("ArrowDown", _) => "Down",
            (other, _) => other,
        })
        .collect::<Vec<_>>()
        .join("+")
}
