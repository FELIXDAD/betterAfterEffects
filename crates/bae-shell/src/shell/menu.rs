//! The menu bar: the system's (muda) on macOS and Windows, drawn in the window
//! elsewhere (`bae_ui::menu_bar`, from [`super::plain_menu`]).
//!
//! The menu bar is the registered `Registry<MenuItemSpec>` tree: After Effects
//! 26's menus, which the motion workspace builds from its AE command catalog
//! (`bae_ui_motion::catalog`, with the macOS application menu), plus the shell's
//! BAE-only entries ([`extra_items`]: the History and Agent panels, the Agent
//! workspace). Like AE, items whose command cannot run now are greyed, not
//! hidden; checkable items (Window panels, workspaces) show a check mark.
//!
//! A click runs the item's invocation through the same dispatch as shortcuts
//! and panel requests. Every item shows the chord the active keymap binds to
//! its invocation ([`AppMenu::sync`]); the native key equivalent then handles
//! the key. Undo, Redo, Cut, Copy, Paste and Select All while a text field has
//! focus are handed back to the field (`Shell::user_event`), so the usual keys
//! still edit the text. The macOS application menu's Services, Hide, Hide
//! Others and Show All are the system's own items.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bae_ui::action::ids;
use bae_ui::menu::{APP_MENU, MenuContext, MenuEntry, MenuItemSpec, MenuPos, MenuTree, mnemonic};
use bae_ui::{Chord, Invocation, Keymap};
#[cfg(any(target_os = "macos", windows))]
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};

#[cfg(not(any(target_os = "macos", windows)))]
use super::plain_menu as muda;

use crate::i18n::tr;

/// Turns a menu item id back into an invocation.
pub fn invocation(menu_id: &str) -> Invocation {
    match menu_id.split_once(':') {
        Some((id, arg)) => Invocation::with_params(id, serde_json::json!({ "id": arg })),
        None => Invocation::new(menu_id),
    }
}

/// Prefix of the ids of items modules contribute (`Registry<MenuItemSpec>`).
const CONTRIBUTED: &str = "bae.menu:";
/// Prefix of File ▸ Open Recent's items (then their index in the list).
const RECENT: &str = "bae.recent:";
/// The File submenu that lists the recent projects.
const OPEN_RECENT: &str = "Open Recent";
const RECENT_FOOTAGE: &str = "bae.recent-footage:";
const IMPORT_RECENT: &str = "Import Recent Footage";
const RECENT_PRESET: &str = "bae.recent-preset:";
const RECENT_PRESETS: &str = "Recent Animation Presets";
/// Prefix of File ▸ Branches ▸ Switch To's items (then their index).
const LINE: &str = "bae.line:";
/// The submenu that lists the project's lines.
const SWITCH_TO: &str = "Switch To";

/// Actions a focused text field takes over from the Edit menu (their native key
/// equivalents would otherwise never reach it).
pub const TEXT_EDIT_ACTIONS: &[&str] = &[
    ids::UNDO,
    ids::REDO,
    "edit.cut",
    "edit.copy",
    "edit.paste",
    "motion.select_all",
];

/// Edit ▸ Duplicate: its key is the field's where a field repeats lines
/// ([`bae_ui::keymap::repeats_lines`]).
pub const DUPLICATE: &str = "motion.duplicate";

/// Whether the focused text field gets the command `id` of the menu (`lines`: it
/// repeats its line on Ctrl/Cmd+D).
pub fn field_takes(id: &str, lines: bool) -> bool {
    TEXT_EDIT_ACTIONS.contains(&id) || (lines && id == DUPLICATE)
}

/// Whether a native menu command `id` runs now. A text field with the
/// keyboard (`text_focused`) gets [`TEXT_EDIT_ACTIONS`] also while a modal
/// dialog is open (a hub's token pasted into the hub dialog, a name into
/// Save Version…, #1159); anything else asks the workspace (`accepts`:
/// `Workspace::accepts_native_menu`, which holds every command but Quit
/// while a modal dialog is open).
pub fn native_menu_runs(id: &str, text_focused: bool, accepts: impl FnOnce() -> bool) -> bool {
    (text_focused && TEXT_EDIT_ACTIONS.contains(&id)) || accepts()
}

/// The input a focused text field gets for a command it takes ([`field_takes`])
/// (`clipboard`: the text Paste pastes).
pub fn text_edit_event(id: &str, clipboard: impl FnOnce() -> String) -> egui::Event {
    let key = |key: egui::Key, shift: bool| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            shift,
            ..egui::Modifiers::COMMAND
        },
    };
    match id {
        ids::UNDO => key(egui::Key::Z, false),
        ids::REDO => key(egui::Key::Z, true),
        "edit.cut" => egui::Event::Cut,
        "edit.copy" => egui::Event::Copy,
        "edit.paste" => egui::Event::Paste(clipboard()),
        DUPLICATE => key(egui::Key::D, false),
        _ => key(egui::Key::A, false),
    }
}

/// A key press that fired a native key equivalent.
#[derive(Clone, Copy, Debug)]
pub struct KeyPress {
    pub modifiers: egui::Modifiers,
    /// The key is held down.
    pub repeat: bool,
}

/// The key press that fired a native key equivalent (`None`
/// when the menu was used with the mouse). AppKit fires a key equivalent on extra
/// modifiers too (the ⌃8 item on ⌃⌥8, issue #281): the shell then hands the press
/// to the UI, whose keymap runs the command bound to the chord pressed.
#[cfg(target_os = "macos")]
pub fn key_equivalent_press() -> Option<KeyPress> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    const KEY_DOWN: usize = 10; // NSEventTypeKeyDown
    // NSEventModifierFlagShift, Control, Option, Command.
    let (shift, ctrl, alt, cmd) = (1 << 17, 1 << 18, 1 << 19, 1 << 20);
    // SAFETY: muda calls the menu event handler on the main thread, from the
    // item's action; these are plain NSApplication / NSEvent getters.
    let (flags, repeat): (usize, bool) = unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let event: *mut AnyObject = msg_send![app, currentEvent];
        if event.is_null() {
            return None;
        }
        let kind: usize = msg_send![event, type];
        if kind != KEY_DOWN {
            return None;
        }
        (msg_send![event, modifierFlags], msg_send![event, isARepeat])
    };
    let modifiers = egui::Modifiers {
        alt: flags & alt != 0,
        ctrl: flags & ctrl != 0,
        shift: flags & shift != 0,
        mac_cmd: flags & cmd != 0,
        command: flags & cmd != 0,
    };
    Some(KeyPress { modifiers, repeat })
}

/// Windows menus match accelerators exactly.
#[cfg(windows)]
pub fn key_equivalent_press() -> Option<KeyPress> {
    None
}

/// Items picked that the shell has not heard of yet: the system says it at once, the event
/// loop a little later.
static ON_THE_WAY: AtomicUsize = AtomicUsize::new(0);

/// An item was picked: its event is sent.
pub fn picked() {
    ON_THE_WAY.fetch_add(1, Ordering::Relaxed);
}

/// The event of an item that was picked is here.
pub fn arrived() {
    ON_THE_WAY.fetch_sub(1, Ordering::Relaxed);
}

/// Whether the event of one is still to come.
#[cfg(any(target_os = "macos", windows))]
pub fn on_the_way() -> bool {
    ON_THE_WAY.load(Ordering::Relaxed) > 0
}

/// The key press to hand to the UI instead of running the item: its key
/// equivalent (`chord`) fired on a press with other modifiers (`keys`), or it is
/// an Enter and a text field has the keyboard (`typing`): that ends the text of a
/// layer, and in Quick Apply applies to a new layer. (Not while it is still held
/// from opening that: the field hears that it is let go.) Or a window `asks` for
/// whatever key is pressed next.
pub fn key_press_for_ui(
    chord: Option<Chord>,
    keys: Option<KeyPress>,
    typing: bool,
    asks: bool,
) -> Option<egui::Event> {
    let (chord, keys) = (chord?, keys?);
    let own = asks || (typing && chord.key == egui::Key::Enter);
    (own || !chord.matches_modifiers(keys.modifiers)).then_some(egui::Event::Key {
        key: chord.key,
        physical_key: Some(chord.key),
        pressed: !(own && keys.repeat),
        repeat: false,
        modifiers: keys.modifiers,
    })
}

/// BAE's own entries, beyond AE's menus: the History and Agent panels (a group
/// after AE's panels in Window) and the Agent workspace (sorted among AE's
/// workspaces in Window ▸ Workspace), and File ▸ Collaborate's panels.
pub fn extra_items() -> Vec<(&'static str, MenuItemSpec)> {
    // File ▸ Collaborate, after Revert (File's second group ends at 11).
    let collab = |title: &str, id: &str, group: i32, order: i32| {
        MenuItemSpec::new(&["File", "Collaborate"], title, id)
            .at(vec![MenuPos::new(1, 12), MenuPos::new(group, order)])
    };
    let collab_panel = |panel: &str, title: &str, order: i32| {
        let open = panel.to_owned();
        collab(title, ids::OPEN_PANEL, 0, order)
            .params(serde_json::json!({ "id": panel, "toggle": true }))
            .checked_when(move |cx| cx.panel_open(&open))
    };
    // File ▸ Branches, after Save Version….
    let branch = |title: &str, id: &str, group: i32, order: i32| {
        MenuItemSpec::new(&["File", "Branches"], title, id)
            .at(vec![MenuPos::new(1, 14), MenuPos::new(group, order)])
    };
    let on_branch = |cx: &MenuContext<'_>| {
        cx.resources
            .get::<bae_ui_collab::SharedVersions>()
            .is_some_and(|v| v.lock().line != bae_sync::Line::Main)
    };
    let panel = |panel: &str, title: &str, order: i32| {
        let open = panel.to_owned();
        MenuItemSpec::new(&["Window"], title, ids::OPEN_PANEL)
            .params(serde_json::json!({ "id": panel, "toggle": true }))
            // After AE's last block of panels: only the panels of scripts are below (AE).
            .group(4)
            .order(100 + order)
            .checked_when(move |cx| cx.panel_open(&open))
    };
    vec![
        (
            "shell.help.check_updates",
            MenuItemSpec::new(&["Help"], "Check for Updates...", crate::updates::CHECK)
                .group(10)
                .order(1),
        ),
        (
            "shell.help.report_a_problem",
            MenuItemSpec::new(
                &["Help"],
                "Report a Problem...",
                bae_ui_motion::actions::ids::FEEDBACK,
            )
            .group(10)
            .order(2),
        ),
        (
            "shell.file.collaborate.teams",
            collab("Teams...", bae_ui_collab::ids::TEAMS, 0, 0),
        ),
        (
            "shell.file.collaborate.collaborators",
            collab_panel("collaborators", "Collaborators", 1),
        ),
        (
            "shell.file.collaborate.activity_log",
            collab_panel("activity_log", "Activity Log", 2),
        ),
        (
            "shell.file.collaborate.version_history",
            collab_panel("version_history", "Version History", 3),
        ),
        (
            "shell.file.collaborate.retention",
            collab(
                bae_ui_motion::dialogs::retention::TITLE,
                bae_ui_motion::dialogs::retention::OPEN,
                1,
                1,
            ),
        ),
        (
            "shell.window.history",
            panel("history", "History", 1).fallback(),
        ),
        (
            "shell.window.plugin_market",
            // Beside AE's Extensions (the third group, its sixth line): below all the panels
            // it was off the end of a screen of 1080 lines at 125 %.
            MenuItemSpec::new(&["Window"], "Plug-in Market...", ids::OPEN_PANEL)
                .params(Invocation::plugin_market().params)
                .group(2)
                .order(7),
        ),
        (
            "shell.window.version_history",
            panel("version_history", "Version History", 5).fallback(),
        ),
        (
            "shell.window.activity_log",
            panel("activity_log", "Activity Log", 6),
        ),
        (
            "shell.file.save_version",
            MenuItemSpec::new(
                &["File"],
                "Save Version...",
                bae_ui_collab::ids::SAVE_VERSION,
            )
            .at(vec![MenuPos::new(1, 13)])
            .edits_project(),
        ),
        (
            "shell.file.branches.new",
            branch("New Branch...", bae_ui_collab::ids::NEW_BRANCH, 0, 1).edits_project(),
        ),
        (
            "shell.file.branches.merge",
            branch("Merge...", bae_ui_collab::ids::MERGE_DIALOG, 0, 2).edits_project(),
        ),
        (
            "shell.file.branches.switch_to",
            // Filled with the project's lines (`AppMenu::set_lines`).
            MenuItemSpec::new(
                &["File", "Branches", SWITCH_TO],
                "Main Line",
                bae_ui_collab::ids::SWITCH,
            )
            .params(serde_json::json!({ "line": "" }))
            .at(vec![
                MenuPos::new(1, 14),
                MenuPos::new(0, 3),
                MenuPos::new(0, 0),
            ]),
        ),
        (
            "shell.file.branches.rename",
            branch(
                "Rename Branch...",
                bae_ui_collab::ids::RENAME_BRANCH_DIALOG,
                1,
                3,
            )
            .enabled_when(on_branch)
            .edits_project(),
        ),
        (
            "shell.file.branches.delete",
            branch(
                "Delete Branch...",
                bae_ui_collab::ids::DELETE_BRANCH_DIALOG,
                1,
                4,
            )
            .enabled_when(on_branch)
            .edits_project(),
        ),
        (
            "shell.window.collaborators",
            panel("collaborators", "Collaborators", 4),
        ),
        (
            "shell.window.agent_activity",
            panel("agent_activity", "Agent Activity", 2),
        ),
        (
            "shell.window.agent_proposals",
            panel("agent_proposals", "Proposals", 3),
        ),
        (
            "shell.window.workspace.agent",
            MenuItemSpec::new(&["Window", "Workspace"], "Agent", ids::SWITCH_WORKSPACE)
                .params(serde_json::json!({ "id": bae_ui::presets::AGENT }))
                .at(vec![MenuPos::new(0, 1), MenuPos::new(0, 0).sorted()])
                .checked_when(|cx| cx.workspace == bae_ui::presets::AGENT),
        ),
    ]
}

/// A registry snapshot shares unchanged specs, including their callbacks.
#[cfg(windows)]
fn same_entries(left: &[MenuEntry], right: &[MenuEntry]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(a, b)| match (a, b) {
            (MenuEntry::Separator, MenuEntry::Separator) => true,
            (MenuEntry::Item { id: a, spec: x }, MenuEntry::Item { id: b, spec: y }) => {
                a == b && Arc::ptr_eq(x, y)
            }
            (
                MenuEntry::Submenu {
                    title: a,
                    entries: x,
                },
                MenuEntry::Submenu {
                    title: b,
                    entries: y,
                },
            ) => a == b && same_entries(x, y),
            _ => false,
        })
}

/// A native item: plain or with a check mark.
enum Native {
    Plain(MenuItem),
    Check(CheckMenuItem),
}

impl Native {
    fn set_enabled(&self, enabled: bool) {
        match self {
            Native::Plain(i) => i.set_enabled(enabled),
            Native::Check(i) => i.set_enabled(enabled),
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    fn set_accelerator(&self, accelerator: Option<Accelerator>) {
        let _ = match self {
            Native::Plain(i) => i.set_accelerator(accelerator),
            Native::Check(i) => i.set_accelerator(accelerator),
        };
    }

    fn set_text(&self, text: &str) {
        match self {
            Native::Plain(i) => i.set_text(text),
            Native::Check(i) => i.set_text(text),
        }
    }
}

/// A contributed item and the state last pushed to the native menu.
struct Contributed {
    item: Native,
    spec: Arc<MenuItemSpec>,
    enabled: bool,
    checked: bool,
    chord: Option<Chord>,
    /// The state-following title last shown ([`MenuItemSpec::label_when`]).
    label: Option<String>,
}

/// The native window theme for the workbench (`light`:
/// `bae_ui::theme::is_light`, a light skin or the Light color theme): the
/// title bar (macOS also shows it at the top of a full-screen window), and
/// the native menus and dialogs drawn in the window.
pub(super) fn title_theme(light: bool) -> winit::window::Theme {
    use winit::window::Theme;
    if light { Theme::Light } else { Theme::Dark }
}

/// The native title bar and menu follow the workbench, including live previews.
#[cfg(windows)]
pub(super) fn native_themes(light: bool) -> (winit::window::Theme, muda::MenuTheme) {
    use muda::MenuTheme;
    use winit::window::Theme;
    let title = title_theme(light);
    let menu = match title {
        Theme::Dark => MenuTheme::Dark,
        Theme::Light => MenuTheme::Light,
    };
    (title, menu)
}

/// PreferredAppMode for the menus below the bar (muda themes the bar itself).
#[cfg(windows)]
fn popup_mode(theme: muda::MenuTheme, system: bool) -> i32 {
    match theme {
        muda::MenuTheme::Dark if !system => 2,  // ForceDark
        muda::MenuTheme::Light if !system => 3, // ForceLight
        _ => 0,                                 // Default
    }
}

#[cfg(windows)]
fn theme_popups(theme: muda::MenuTheme) {
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};
    use windows::core::{PCSTR, w};

    // Ordinal 135 had a different signature before Windows 10 1903.
    if crate::file_association::windows_build().is_none_or(|b| b < 18_362) {
        return;
    }
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: SPI_GETHIGHCONTRAST writes exactly the supplied structure. The optional
    // UxTheme exports have the SetPreferredAppMode and FlushMenuThemes signatures on
    // these builds (see Microsoft PowerToys, ZoomIt/Utility.cpp). Resolve only from
    // System32 and use both functions while holding the library reference.
    unsafe {
        let system = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&raw mut contrast).cast()),
            Default::default(),
        )
        .is_err()
            || contrast.dwFlags.contains(HCF_HIGHCONTRASTON);
        let Ok(lib) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
            return;
        };
        if let Some(set) = GetProcAddress(lib, PCSTR(135usize as _))
            && let Some(flush) = GetProcAddress(lib, PCSTR(136usize as _))
        {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            set(popup_mode(theme, system));
            flush();
        }
        let _ = FreeLibrary(lib);
    }
}

/// Keeps a macOS/Linux window's appearance on the workbench's, including the
/// Appearance dialog's live preview.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) fn sync_title_theme(window: &winit::window::Window) {
    let theme = title_theme(bae_ui::theme::is_light());
    if window.theme() != Some(theme) {
        window.set_theme(Some(theme));
    }
}

/// What the native menu's colors depend on: light or dark, Accessibility
/// Color Contrast, the skin.
#[cfg(windows)]
fn native_theme_state() -> (bool, bool, u64) {
    (
        bae_ui::theme::is_light(),
        bae_ui::theme::accessible_contrast(),
        bae_ui::theme::skin_generation(),
    )
}

/// The application menu bar.
pub struct AppMenu {
    menu: Menu,
    #[cfg(windows)]
    tree: MenuTree,
    #[cfg(windows)]
    theme: (bool, bool, u64),
    undo_state: (Option<String>, Option<String>),
    /// Contributed items by registry id.
    contributed: HashMap<String, Contributed>,
    /// Registry ids of the Edit menu's Undo and Redo items.
    undo: Option<String>,
    redo: Option<String>,
    /// Window ▸ Workspace ▸ Reset "<workspace>" to Saved Layout: id and text.
    reset: Option<(String, String)>,
    assign: Option<Submenu>,
    /// File ▸ Open Recent and the projects it lists.
    recent: Option<(Submenu, Vec<std::path::PathBuf>)>,
    /// File ▸ Import Recent Footage and the paths the user can choose.
    footage: Option<(Submenu, Arc<[std::path::PathBuf]>, bool)>,
    /// Animation ▸ Recent Animation Presets and the list generation it shows.
    recent_presets: Option<(Submenu, Option<u64>)>,
    /// File ▸ Branches ▸ Switch To and the lines it lists.
    lines: Option<(Submenu, Vec<MenuLine>)>,
    assign_slots: Vec<(String, &'static str, Chord)>,
    /// Action ids modules handle (`bae_ui::menu::handled_actions`).
    actions: HashSet<String>,
    /// Counts [`AppMenu::sync`] calls (`MenuContext::generation`).
    generation: u64,
    /// The keymap the shown accelerators were looked up in: they are looked
    /// up again (a search of every binding per item) only when it changes.
    chords_of: Option<Vec<bae_ui::keymap::Binding>>,
    #[cfg(windows)]
    hidden_for_preview: bool,
}

impl AppMenu {
    /// Builds the menu bar from the registered menus (`contributed`, AE order);
    /// `actions` are the action ids modules handle.
    pub fn new(contributed: MenuTree, actions: HashSet<String>) -> muda::Result<Self> {
        let menu = Menu::new();
        let mut items: HashMap<String, Contributed> = HashMap::new();
        let mut special = Special::default();
        for (title, entries) in &contributed.menus {
            if title == APP_MENU {
                // The macOS application menu, under the application's name.
                if cfg!(target_os = "macos") {
                    let app = Submenu::new(crate::ui::program_name(), true);
                    append_entries(&app, entries, &contributed, &mut items, &mut special)?;
                    menu.append(&app)?;
                }
                continue;
            }
            let sub = Submenu::new(menu_text(contributed.name(title), mnemonic(title)), true);
            append_entries(&sub, entries, &contributed, &mut items, &mut special)?;
            #[cfg(target_os = "macos")]
            if title == "View" {
                sub.append(&PredefinedMenuItem::separator())?;
                sub.append(&PredefinedMenuItem::fullscreen(Some(tr("Full Screen"))))?;
            }
            menu.append(&sub)?;
        }
        let mut bar = Self {
            menu,
            #[cfg(windows)]
            tree: contributed,
            #[cfg(windows)]
            theme: native_theme_state(),
            undo_state: (None, None),
            contributed: items,
            undo: None,
            redo: None,
            reset: None,
            assign: special.assign,
            recent: special.recent.map(|sub| (sub, Vec::new())),
            footage: special.footage.map(|sub| (sub, Arc::default(), false)),
            recent_presets: special.recent_presets.map(|sub| (sub, None)),
            lines: special.lines.map(|sub| (sub, Vec::new())),
            assign_slots: Vec::new(),
            actions,
            generation: 0,
            chords_of: None,
            #[cfg(windows)]
            hidden_for_preview: false,
        };
        bar.bind_actions();
        Ok(bar)
    }

    fn bind_actions(&mut self) {
        let items = &self.contributed;
        let find = |action: &str| {
            items
                .iter()
                .find(|(_, c)| c.spec.action == action)
                .map(|(id, _)| id.clone())
        };
        self.undo = find(ids::UNDO);
        self.redo = find(ids::REDO);
        self.reset = find(ids::RESET_WORKSPACE).map(|id| (id, String::new()));
        self.assign_slots = items
            .iter()
            .filter(|(_, c)| c.spec.action == ids::ASSIGN_WORKSPACE_SHORTCUT)
            .filter_map(|(id, c)| {
                let slot = usize::try_from(c.spec.params["slot"].as_u64()?).ok()?;
                let key = *bae_ui::presets::WORKSPACE_KEYS.get(slot)?;
                Some((id.clone(), key, Chord::parse(key).ok()?))
            })
            .collect();
        self.write_undo_labels();
    }

    /// Keep the window's HMENU and its top-level buttons attached. Removing the
    /// bar even briefly resizes the client area and moves every child WebView.
    #[cfg(windows)]
    pub fn refresh(
        &mut self,
        tree: MenuTree,
        actions: HashSet<String>,
        language_changed: bool,
    ) -> muda::Result<()> {
        let previous = self
            .tree
            .menus
            .iter()
            .filter(|(title, _)| title != APP_MENU);
        let next = tree.menus.iter().filter(|(title, _)| title != APP_MENU);
        let unchanged: HashSet<_> = previous
            .zip(next.clone())
            .filter(|((a, x), (b, y))| !language_changed && a == b && same_entries(x, y))
            .map(|(_, (title, _))| title.as_str())
            .collect();
        // A command may move between menus. Keep its native item while the
        // registry id is live, even if the containing dropdown has changed.
        if language_changed {
            self.contributed.clear();
        } else {
            let live: HashSet<_> = tree
                .items()
                .into_iter()
                .filter(|(_, spec)| spec.path.first().is_some_and(|name| name != APP_MENU))
                .map(|(id, _)| id)
                .collect();
            self.contributed.retain(|id, _| live.contains(id.as_str()));
        }
        let current = self.menu.items();
        let mut special = Special::default();
        let count = next.clone().count();
        for (at, (title, entries)) in next.enumerate() {
            if unchanged.contains(title.as_str()) {
                continue;
            }
            let label = menu_text(tree.name(title), mnemonic(title));
            let sub = if let Some(muda::MenuItemKind::Submenu(sub)) = current.get(at) {
                if sub.text() != label {
                    sub.set_text(label);
                }
                while sub.remove_at(0).is_some() {}
                sub.clone()
            } else {
                let sub = Submenu::new(label, true);
                self.menu.append(&sub)?;
                sub
            };
            append_entries(&sub, entries, &tree, &mut self.contributed, &mut special)?;
        }
        while self.menu.remove_at(count).is_some() {}
        if !unchanged.contains("File") {
            // Reuse the paths already on screen. Looking them up again can
            // block the UI thread on an offline network share.
            let recent = self.recent.take().map(|(_, paths)| paths);
            let lines = self.lines.take().map(|(_, lines)| lines);
            self.recent = special.recent.map(|sub| (sub, Vec::new()));
            self.footage = special.footage.map(|sub| (sub, Arc::default(), false));
            self.lines = special.lines.map(|sub| (sub, Vec::new()));
            self.set_recent(recent.unwrap_or_default());
            self.set_lines(lines.unwrap_or_default());
        }
        if !unchanged.contains("Animation") {
            self.recent_presets = special.recent_presets.map(|sub| (sub, None));
        }
        if !unchanged.contains("Window") {
            self.assign = special.assign;
        }
        if !unchanged.contains("Edit") || !unchanged.contains("Window") {
            self.bind_actions();
        }
        self.tree = tree;
        self.actions = actions;
        self.chords_of = None;
        Ok(())
    }

    /// Use the same submenus for the compact caption. In particular, keep
    /// dynamic items, enabled states and key labels in sync with the shell.
    #[cfg(any(target_os = "macos", windows))]
    pub fn show_heading(
        &self,
        window: &winit::window::Window,
        index: usize,
        pos: egui::Pos2,
        zoom: f32,
    ) {
        let offset = usize::from(cfg!(target_os = "macos"));
        if let Some(muda::MenuItemKind::Submenu(sub)) = self.menu.items().get(index + offset) {
            super::native_menus::show_at(sub, window, pos, zoom);
        }
    }

    /// A full-screen video preview uses the whole client area. Muda keeps
    /// the attached menu, its theme and its accelerator table while hidden.
    #[cfg(windows)]
    pub fn sync_preview_visibility(&mut self, window: &winit::window::Window, hide: bool) {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let hide = hide || super::suite_caption();
        if hide == self.hidden_for_preview {
            return;
        }
        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            // SAFETY: the menu is initialized on this live window's UI thread.
            let changed = unsafe {
                if hide {
                    self.menu.hide_for_hwnd(win32.hwnd.get())
                } else {
                    self.menu.show_for_hwnd(win32.hwnd.get())
                }
            };
            match changed {
                Ok(()) => self.hidden_for_preview = hide,
                Err(error) => tracing::warn!("cannot change the native menu visibility: {error}"),
            }
        }
    }

    /// The invocation of a contributed item (`None` for ids this menu did not
    /// make, which [`invocation`] decodes).
    pub fn contributed_invocation(&self, menu_id: &str) -> Option<Invocation> {
        if menu_id.starts_with(RECENT) {
            return recent_invocation(&self.recent.as_ref()?.1, menu_id);
        }
        if let Some(index) = menu_id.strip_prefix(RECENT_FOOTAGE) {
            let path = self.footage.as_ref()?.1.get(index.parse::<usize>().ok()?)?;
            return Some(bae_ui_motion::import::RecentFootage::invocation(path));
        }
        if let Some(index) = menu_id.strip_prefix(RECENT_PRESET) {
            return Some(Invocation::with_params(
                bae_ui_panels::presets::LAST,
                serde_json::json!({ "index": index.parse::<usize>().ok()? }),
            ));
        }
        if menu_id.starts_with(LINE) {
            return line_invocation(&self.lines.as_ref()?.1, menu_id);
        }
        let id = menu_id.strip_prefix(CONTRIBUTED)?;
        self.contributed.get(id).map(|c| c.spec.invocation())
    }

    /// File ▸ Open Recent lists `paths` (newest first), greyed when empty.
    pub fn set_recent(&mut self, paths: Vec<std::path::PathBuf>) {
        let Some((sub, shown)) = &mut self.recent else {
            return;
        };
        if *shown == paths {
            return;
        }
        while sub.remove_at(0).is_some() {}
        for (i, path) in paths.iter().enumerate() {
            let item = MenuItem::with_id(
                format!("{RECENT}{i}"),
                native_text(&path.display().to_string()),
                true,
                None,
            );
            let _ = sub.append(&item);
        }
        sub.set_enabled(!paths.is_empty());
        *shown = paths;
    }

    pub fn sync_recent_footage(&mut self, resources: &bae_app::Resources) {
        let Some((sub, shown, enabled)) = &mut self.footage else {
            return;
        };
        let Some(recent) = resources.get::<bae_ui_motion::import::RecentFootage>() else {
            sub.set_enabled(false);
            return;
        };
        let paths = recent.paths();
        let on = !paths.is_empty() && !bae_ui::ProjectReadOnly::of(resources);
        if Arc::ptr_eq(shown, &paths) && *enabled == on {
            return;
        }
        while sub.remove_at(0).is_some() {}
        for (i, path) in paths.iter().enumerate() {
            let item = MenuItem::with_id(
                format!("{RECENT_FOOTAGE}{i}"),
                native_text(&path.display().to_string()),
                on,
                None,
            );
            let _ = sub.append(&item);
        }
        sub.set_enabled(on);
        *enabled = on;
        *shown = paths;
    }

    /// Animation ▸ Recent Animation Presets lists the presets applied last
    /// (newest first, greyed when none), refilled when the list changed.
    pub fn sync_recent_presets(&mut self, resources: &bae_app::Resources) {
        let (Some(recent), Some((sub, shown))) = (
            resources.get::<Arc<bae_ui_panels::presets::RecentPresets>>(),
            &mut self.recent_presets,
        ) else {
            return;
        };
        let generation = recent.generation();
        if *shown == Some(generation) {
            return;
        }
        *shown = Some(generation);
        while sub.remove_at(0).is_some() {}
        let names = recent.names();
        for (i, name) in names.iter().enumerate() {
            let item =
                MenuItem::with_id(format!("{RECENT_PRESET}{i}"), native_text(name), true, None);
            let _ = sub.append(&item);
        }
        sub.set_enabled(!names.is_empty());
    }

    /// File ▸ Branches ▸ Switch To lists `lines`, the one edited checked.
    pub fn set_lines(&mut self, lines: Vec<MenuLine>) {
        let Some((sub, shown)) = &mut self.lines else {
            return;
        };
        if *shown == lines {
            return;
        }
        while sub.remove_at(0).is_some() {}
        for (i, line) in lines.iter().enumerate() {
            let item = CheckMenuItem::with_id(
                format!("{LINE}{i}"),
                native_text(&line.name),
                true,
                line.current,
                None,
            );
            let _ = sub.append(&item);
        }
        *shown = lines;
    }

    /// The shortcut shown on a contributed item (its native key equivalent).
    pub fn contributed_chord(&self, menu_id: &str) -> Option<Chord> {
        let id = menu_id.strip_prefix(CONTRIBUTED)?;
        self.contributed.get(id).and_then(|c| c.chord)
    }

    /// Updates the items: enabled state, check marks, and the shortcut the
    /// active keymap binds to the same invocation (display; on macOS the menu
    /// also handles the key, which then does not reach the UI, so it runs once).
    /// `text_focus`: a text field has focus, so the Edit menu's text commands
    /// stay enabled for it ([`TEXT_EDIT_ACTIONS`]).
    pub fn sync(&mut self, keymap: &Keymap, cx: &MenuContext<'_>, text_focus: bool) {
        self.generation += 1;
        let cx = MenuContext::new(cx.stage, cx.resources, cx.workspace)
            .with_open_panels(cx.open_panels)
            .with_focused(cx.focused)
            .with_generation(self.generation)
            .with_actions(&self.actions);
        let undo = self.undo_state.0.is_some();
        let redo = self.undo_state.1.is_some();
        let keys_changed = self.chords_of.as_deref() != Some(keymap.bindings.as_slice());
        if keys_changed {
            self.chords_of = Some(keymap.bindings.clone());
        }
        for (id, c) in &mut self.contributed {
            let enabled = if Some(id) == self.undo.as_ref() {
                undo || text_focus
            } else if Some(id) == self.redo.as_ref() {
                redo || text_focus
            } else {
                c.spec.is_enabled(&cx)
                    || (text_focus && TEXT_EDIT_ACTIONS.contains(&c.spec.action.as_str()))
            };
            if enabled != c.enabled {
                c.item.set_enabled(enabled);
                c.enabled = enabled;
            }
            if let Native::Check(item) = &c.item {
                let checked = c.spec.is_checked(&cx);
                // A click toggles the native mark itself: always re-assert it.
                if checked != c.checked || item.is_checked() != checked {
                    item.set_checked(checked);
                    c.checked = checked;
                }
            }
            let label = c.spec.label(&cx);
            if label != c.label {
                // (Without one it has its own title, again too.)
                c.item.set_text(&match &label {
                    Some(label) => native_text(label),
                    None => menu_text(c.spec.display_title(), c.spec.mnemonic),
                });
                c.label = label;
            }
            if keys_changed {
                let chord = shell_chord(keymap, &c.spec.invocation());
                if chord != c.chord {
                    #[cfg(any(target_os = "macos", windows))]
                    c.item.set_accelerator(chord.as_ref().and_then(accelerator));
                    c.chord = chord;
                }
            }
        }
    }

    /// Names the active workspace in Window ▸ Workspace ▸ Reset “<name>” to Saved
    /// Layout, as AE does.
    pub fn sync_workspace_titles(&mut self, workspace: &crate::ui::Workspace) {
        let Some((id, shown)) = &mut self.reset else {
            return;
        };
        let title = workspace.active_workspace_title();
        let text = tr("Reset “{name}” to Saved Layout").replace("{name}", title);
        if text != *shown {
            if let Some(c) = self.contributed.get(id.as_str()) {
                c.item.set_text(&native_text(&text));
            }
            if let Some(sub) = &self.assign {
                sub.set_text(native_text(
                    &tr("Assign Shortcut to “{name}” Workspace").replace("{name}", title),
                ));
            }
            *shown = text;
        }
        for (id, key, chord) in &self.assign_slots {
            let Some(c) = self.contributed.get_mut(id) else {
                continue;
            };
            let target = workspace
                .keymap()
                .lookup(chord, None)
                .filter(|b| b.action == ids::SWITCH_WORKSPACE)
                .and_then(|b| b.params["id"].as_str())
                .and_then(|id| workspace.workspace_title(id));
            let label = match target {
                Some(name) => tr("{key} (replaces “{name}”)")
                    .replace("{key}", key)
                    .replace("{name}", name),
                None => (*key).to_owned(),
            };
            if c.label.as_ref() != Some(&label) {
                c.item.set_text(&native_text(&label));
                c.label = Some(label);
            }
        }
    }

    /// Updates the Undo / Redo items (`Some(label)` = enabled, AE: "Undo <step>",
    /// "Can’t Undo" when there is nothing to undo).
    pub fn set_undo_state(&mut self, state: (Option<String>, Option<String>)) {
        if state == self.undo_state {
            return;
        }
        self.undo_state = state;
        self.write_undo_labels();
    }

    fn write_undo_labels(&self) {
        for (id, base, label) in [
            (&self.undo, "Undo", self.undo_state.0.as_deref()),
            (&self.redo, "Redo", self.undo_state.1.as_deref()),
        ] {
            if let Some(c) = id.as_ref().and_then(|id| self.contributed.get(id)) {
                c.item.set_text(&native_text(&undo_redo_text(base, label)));
            }
        }
    }

    #[cfg(target_os = "macos")]
    pub fn detach(&self) {
        self.menu.remove_for_nsapp();
    }

    /// The Appearance dialog previews its palette before OK and restores it on Cancel.
    #[cfg(windows)]
    pub fn sync_theme(&mut self, window: &winit::window::Window) {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let theme = native_theme_state();
        if theme != self.theme
            && let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            let (title, menu) = native_themes(theme.0);
            theme_popups(menu);
            window.set_theme(Some(title));
            // SAFETY: this is the attached window, borrowed on its UI thread.
            match unsafe { self.menu.set_theme_for_hwnd(win32.hwnd.get(), menu) } {
                Ok(()) => self.theme = theme,
                Err(error) => tracing::warn!("cannot change the native menu theme: {error}"),
            }
        }
    }

    /// Attaches the menu bar: the global NSApp menu on macOS, the window's menu
    /// on Windows.
    pub fn attach(&self, window: &winit::window::Window) {
        #[cfg(target_os = "macos")]
        {
            let _ = window;
            self.menu.init_for_nsapp();
        }
        #[cfg(windows)]
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                let (_, menu) = native_themes(self.theme.0);
                theme_popups(menu);
                let hwnd = win32.hwnd.get();
                let before = window.inner_size().height;
                // SAFETY: `hwnd` is the live window's handle; the menu is attached
                // once, from the thread that owns the window.
                if let Err(error) = unsafe { self.menu.init_for_hwnd_with_theme(hwnd, menu) } {
                    tracing::warn!("native menu unavailable: {error}");
                } else {
                    let hwnd = windows::Win32::Foundation::HWND(hwnd as _);
                    super::win_menu_colors::attach(hwnd);
                    if !super::suite_caption() {
                        preserve_client_height(window, hwnd, before);
                    }
                }
            }
        }
        // (Elsewhere it is drawn in the window.)
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = window;
    }
}

/// The menus for the bar drawn in the window ([`bae_ui::menu_bar`]).
#[cfg(not(any(target_os = "macos", windows)))]
impl bae_ui::menu_bar::Menus for AppMenu {
    fn titles(&self) -> Vec<bae_ui::menu_bar::Title> {
        let title = |menu: Submenu| bae_ui::menu_bar::Title {
            text: menu.text(),
            enabled: menu.is_enabled(),
        };
        self.submenus().map(title).collect()
    }

    fn lines(&self, menu: usize) -> Vec<bae_ui::menu_bar::Line> {
        let menu = self.submenus().nth(menu);
        menu.map_or_else(Vec::new, |menu| self.lines_of(&menu.items()))
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
impl AppMenu {
    fn submenus(&self) -> impl Iterator<Item = Submenu> + use<> {
        self.menu.items().into_iter().filter_map(|item| match item {
            muda::MenuItemKind::Submenu(menu) => Some(menu),
            _ => None,
        })
    }

    fn lines_of(&self, items: &[muda::MenuItemKind]) -> Vec<bae_ui::menu_bar::Line> {
        use bae_ui::menu_bar::Line;
        use muda::MenuItemKind as Kind;
        let line = |id: &muda::MenuId, text: String, enabled: bool, checked: Option<bool>| {
            let id = id.as_ref();
            Line::Item {
                id: id.to_owned(),
                text,
                enabled,
                checked,
                keys: self.contributed_chord(id).map(|chord| chord.display()),
            }
        };
        items
            .iter()
            .map(|item| match item {
                // (The others are the Mac's.)
                Kind::Separator => Line::Separator,
                Kind::Submenu(menu) => Line::Submenu {
                    text: menu.text(),
                    enabled: menu.is_enabled(),
                    lines: self.lines_of(&menu.items()),
                },
                Kind::MenuItem(i) => line(i.id(), i.text(), i.is_enabled(), None),
                Kind::Check(i) => line(i.id(), i.text(), i.is_enabled(), Some(i.is_checked())),
            })
            .collect()
    }
}

#[cfg(windows)]
fn preserve_client_height(
    window: &winit::window::Window,
    hwnd: windows::Win32::Foundation::HWND,
    before: u32,
) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos,
    };
    if window.is_maximized() || window.is_minimized() == Some(true) || window.fullscreen().is_some()
    {
        return;
    }
    // SetMenu consumes part of the restored client area. Measure the actual loss
    // in physical pixels, including any extra rows when the menu wraps.
    let outer = window.outer_size();
    let Some(height) = outer_height_with_menu(outer.height, before, window.inner_size().height)
    else {
        return;
    };
    // SAFETY: same live HWND and UI thread as the menu attachment above.
    if let Err(error) = unsafe {
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            outer.width as i32,
            height,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    } {
        tracing::warn!("cannot restore the client height after adding the menu: {error}");
    }
}

#[cfg(windows)]
fn outer_height_with_menu(outer: u32, before: u32, after: u32) -> Option<i32> {
    if after == 0 || after >= before {
        return None;
    }
    i32::try_from(outer.checked_add(before - after)?).ok()
}

/// A title as the native menu needs it: muda reads a single `&` as a mnemonic
/// marker and drops it (Windows and macOS), so "Effects & Presets" showed as
/// "Effects  Presets" (#226); `&&` shows one `&`.
/// A title as the native menu shows it, with AE's mnemonic on Windows
/// (`文件(&F)`, `&File`); macOS menus have none.
fn menu_text(text: &str, mnemonic: Option<char>) -> String {
    let zh = bae_ui::i18n::lang() == bae_ui::Lang::Zh;
    mnemonic_text(text, mnemonic.filter(|_| cfg!(windows)), zh)
}

/// `text` (escaped for the native menu) with `mnemonic`: AE's Chinese menus
/// put `(&X)` after the title, before a trailing `...`; English ones mark the
/// letter in the word (`Effec&t`), else add ` (&X)`.
fn mnemonic_text(text: &str, mnemonic: Option<char>, zh: bool) -> String {
    let escaped = native_text(text);
    let Some(c) = mnemonic else {
        return escaped;
    };
    if zh {
        let (base, tail) = match escaped.strip_suffix("...") {
            Some(base) => (base, "..."),
            None => (escaped.as_str(), ""),
        };
        return format!("{base}(&{c}){tail}");
    }
    match escaped
        .char_indices()
        .find(|(_, ch)| ch.eq_ignore_ascii_case(&c))
    {
        Some((i, _)) => format!("{}&{}", &escaped[..i], &escaped[i..]),
        None => format!("{escaped} (&{c})"),
    }
}

pub(crate) fn native_text(text: &str) -> String {
    text.replace('&', "&&")
}

/// The keyboard shortcut a popup's system menu shows next to a line running
/// `invocation` ([`super::native_menus`]): the menu bar's.
#[cfg(any(target_os = "macos", windows))]
pub(crate) fn popup_accelerator(keymap: &Keymap, invocation: &Invocation) -> Option<Accelerator> {
    accelerator(&shell_chord(keymap, invocation)?)
}

/// The system's own item for a macOS application-menu action, if it has one.
fn app_label(spec: &MenuItemSpec) -> String {
    let name = spec.display_title();
    if bae_platform::is_suite()
        && (spec.path.first().map(String::as_str) == Some(APP_MENU) || spec.action == ids::ABOUT)
    {
        return name.replace("BAE", &crate::ui::program_name());
    }
    name.into()
}

#[cfg(target_os = "macos")]
fn predefined(spec: &MenuItemSpec) -> Option<PredefinedMenuItem> {
    if spec.path.first().map(String::as_str) != Some(APP_MENU) {
        return None;
    }
    let owned = native_text(&app_label(spec));
    let text = Some(owned.as_str());
    Some(match spec.action.as_str() {
        "app.services" => PredefinedMenuItem::services(text),
        "app.hide" => PredefinedMenuItem::hide(text),
        "app.hide_others" => PredefinedMenuItem::hide_others(text),
        "app.show_all" => PredefinedMenuItem::show_all(text),
        _ => return None,
    })
}

/// Appends resolved menu entries (items, separators, submenus) to `menu`.
/// Open Project on the recent project File ▸ Open Recent's item `menu_id`
/// stands for.
fn recent_invocation(paths: &[std::path::PathBuf], menu_id: &str) -> Option<Invocation> {
    let index = menu_id.strip_prefix(RECENT)?.parse::<usize>().ok()?;
    crate::shell::open_files_invocation(std::slice::from_ref(paths.get(index)?))
}

/// Switch to the line File ▸ Branches ▸ Switch To's item `menu_id` stands for.
fn line_invocation(lines: &[MenuLine], menu_id: &str) -> Option<Invocation> {
    let line = lines.get(menu_id.strip_prefix(LINE)?.parse::<usize>().ok()?)?;
    Some(Invocation::with_params(
        bae_ui_collab::ids::SWITCH,
        serde_json::json!({ "line": line.id }),
    ))
}

/// Submenus the menu bar fills itself.
#[derive(Default)]
struct Special {
    assign: Option<Submenu>,
    recent: Option<Submenu>,
    footage: Option<Submenu>,
    recent_presets: Option<Submenu>,
    lines: Option<Submenu>,
}

/// File ▸ Branches ▸ Switch To: the main line, then the branches.
pub fn menu_lines(v: &bae_ui_collab::Versions) -> Vec<MenuLine> {
    v.history
        .lines()
        .into_iter()
        .map(|line| MenuLine {
            id: line.branch().map_or_else(String::new, ToString::to_string),
            name: bae_ui_collab::line_name(&v.history, &line),
            current: line == v.line,
        })
        .collect()
}

/// One line in File ▸ Branches ▸ Switch To.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuLine {
    /// The branch ID (`""`: the main line), as `branch.switch` takes it.
    pub id: String,
    pub name: String,
    /// The line being edited.
    pub current: bool,
}

fn append_entries(
    menu: &Submenu,
    entries: &[MenuEntry],
    tree: &MenuTree,
    items: &mut HashMap<String, Contributed>,
    special: &mut Special,
) -> muda::Result<()> {
    for e in entries {
        match e {
            MenuEntry::Separator => menu.append(&PredefinedMenuItem::separator())?,
            MenuEntry::Item { id, spec } => {
                #[cfg(target_os = "macos")]
                if let Some(item) = predefined(spec) {
                    menu.append(&item)?;
                    continue;
                }
                // WM_COMMAND uses 16-bit ids. Reallocating every effect on
                // each scan update can wrap the allocator in a single scan.
                #[cfg(windows)]
                if let Some(c) = items.get_mut(id)
                    && c.spec.is_checkable() == spec.is_checkable()
                    && c.spec.title == spec.title
                    && c.spec.title_zh == spec.title_zh
                    && c.spec.literal_title == spec.literal_title
                    && c.spec.mnemonic == spec.mnemonic
                    && c.label.is_none()
                {
                    match &c.item {
                        Native::Plain(item) => menu.append(item)?,
                        Native::Check(item) => menu.append(item)?,
                    }
                    c.spec = spec.clone();
                    continue;
                }
                let menu_id = format!("{CONTRIBUTED}{id}");
                let item = if spec.is_checkable() {
                    let item = CheckMenuItem::with_id(
                        menu_id,
                        menu_text(&app_label(spec), spec.mnemonic),
                        true,
                        false,
                        None,
                    );
                    menu.append(&item)?;
                    Native::Check(item)
                } else {
                    let item = MenuItem::with_id(
                        menu_id,
                        menu_text(&app_label(spec), spec.mnemonic),
                        true,
                        None,
                    );
                    menu.append(&item)?;
                    Native::Plain(item)
                };
                items.insert(
                    id.clone(),
                    Contributed {
                        item,
                        spec: spec.clone(),
                        enabled: true,
                        checked: false,
                        chord: None,
                        label: None,
                    },
                );
            }
            MenuEntry::Submenu { title, entries } => {
                if MenuEntry::literal_submenu(entries) {
                    let sub = Submenu::new(native_text(title), true);
                    append_entries(&sub, entries, tree, items, special)?;
                    menu.append(&sub)?;
                    continue;
                }
                // AE shows a submenu with nothing in it (History) greyed.
                let text = menu_text(tree.name(title), mnemonic(title));
                let sub = Submenu::new(text, !entries.is_empty());
                if title == "Assign Shortcut to Workspace" {
                    special.assign = Some(sub.clone());
                }
                if title == OPEN_RECENT {
                    // Its items are the recent projects (AppMenu::set_recent).
                    special.recent = Some(sub.clone());
                } else if title == IMPORT_RECENT {
                    special.footage = Some(sub.clone());
                } else if title == RECENT_PRESETS {
                    // AppMenu::sync_recent_presets fills it.
                    special.recent_presets = Some(sub.clone());
                } else if title == SWITCH_TO {
                    // Its items are the project's lines (AppMenu::set_lines).
                    special.lines = Some(sub.clone());
                } else {
                    append_entries(&sub, entries, tree, items, special)?;
                }
                menu.append(&sub)?;
                #[cfg(windows)]
                if title == "Blending Mode" {
                    super::win_menu_colors::mark_blending_menu(menu);
                }
            }
        }
    }
    Ok(())
}

/// The chord an item shows: what the keymap binds to its command (plain typing
/// keys never: the menu would take them from text fields; nor a plain Esc: the
/// menu would take it before an open menu or popup, a text field or a drag
/// sees it; the keymap still runs the command when nothing else wants Esc).
fn shell_chord(keymap: &Keymap, invocation: &Invocation) -> Option<Chord> {
    keymap
        .chord_for_invocation(invocation)
        .filter(|ch| !ch.is_typing_key() && **ch != Chord::key(egui::Key::Escape))
        .cloned()
}

/// The native accelerator for a chord (`None` for keys the menu cannot show).
#[cfg(any(target_os = "macos", windows))]
fn accelerator(chord: &Chord) -> Option<Accelerator> {
    use egui::Key as K;
    let code = match chord.key {
        K::A => Code::KeyA,
        K::B => Code::KeyB,
        K::C => Code::KeyC,
        K::D => Code::KeyD,
        K::E => Code::KeyE,
        K::F => Code::KeyF,
        K::G => Code::KeyG,
        K::H => Code::KeyH,
        K::I => Code::KeyI,
        K::J => Code::KeyJ,
        K::K => Code::KeyK,
        K::L => Code::KeyL,
        K::M => Code::KeyM,
        K::N => Code::KeyN,
        K::O => Code::KeyO,
        K::P => Code::KeyP,
        K::Q => Code::KeyQ,
        K::R => Code::KeyR,
        K::S => Code::KeyS,
        K::T => Code::KeyT,
        K::U => Code::KeyU,
        K::V => Code::KeyV,
        K::W => Code::KeyW,
        K::X => Code::KeyX,
        K::Y => Code::KeyY,
        K::Z => Code::KeyZ,
        K::Num0 => Code::Digit0,
        K::Num1 => Code::Digit1,
        K::Num2 => Code::Digit2,
        K::Num3 => Code::Digit3,
        K::Num4 => Code::Digit4,
        K::Num5 => Code::Digit5,
        K::Num6 => Code::Digit6,
        K::Num7 => Code::Digit7,
        K::Num8 => Code::Digit8,
        K::Num9 => Code::Digit9,
        K::F1 => Code::F1,
        K::F2 => Code::F2,
        K::F3 => Code::F3,
        K::F4 => Code::F4,
        K::F5 => Code::F5,
        K::F6 => Code::F6,
        K::F7 => Code::F7,
        K::F8 => Code::F8,
        K::F9 => Code::F9,
        K::F10 => Code::F10,
        K::F11 => Code::F11,
        K::F12 => Code::F12,
        K::OpenBracket => Code::BracketLeft,
        K::CloseBracket => Code::BracketRight,
        K::Comma => Code::Comma,
        K::Period => Code::Period,
        K::Slash => Code::Slash,
        K::Minus => Code::Minus,
        K::Equals => Code::Equal,
        K::Quote => Code::Quote,
        K::Semicolon => Code::Semicolon,
        K::Backslash => Code::Backslash,
        K::Backtick => Code::Backquote,
        K::Space => Code::Space,
        K::Delete => Code::Delete,
        K::Backspace => Code::Backspace,
        K::Home => Code::Home,
        K::End => Code::End,
        K::PageUp => Code::PageUp,
        K::PageDown => Code::PageDown,
        K::ArrowLeft => Code::ArrowLeft,
        K::ArrowRight => Code::ArrowRight,
        K::ArrowUp => Code::ArrowUp,
        K::ArrowDown => Code::ArrowDown,
        K::Enter => Code::Enter,
        K::Escape => Code::Escape,
        K::Tab => Code::Tab,
        #[cfg(target_os = "macos")]
        key => mac_extended_key(key)?,
        #[cfg(not(target_os = "macos"))]
        _ => return None,
    };
    let mut mods = Modifiers::empty();
    if chord.command {
        mods |= if cfg!(target_os = "macos") {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        };
    }
    if chord.mac_ctrl {
        mods |= Modifiers::CONTROL;
    }
    if chord.alt {
        mods |= Modifiers::ALT;
    }
    if chord.shift {
        mods |= Modifiers::SHIFT;
    }
    Some(Accelerator::new(mods, code))
}

/// NumericPad is part of an AppKit key equivalent, so the main digits stay
/// distinct. Windows has no numpad accelerators (its accelerator tables take
/// the numpad Enter for Enter): those menu items show no shortcut there.
#[cfg(target_os = "macos")]
fn mac_extended_key(key: egui::Key) -> Option<Code> {
    use egui::Key as K;
    Some(match key {
        K::F13 => Code::F13,
        K::F14 => Code::F14,
        K::F15 => Code::F15,
        K::F16 => Code::F16,
        K::F17 => Code::F17,
        K::F18 => Code::F18,
        K::F19 => Code::F19,
        K::F20 => Code::F20,
        K::F21 => Code::NumpadMultiply,
        K::F22 => Code::NumpadDivide,
        K::F23 => Code::NumpadAdd,
        K::F24 => Code::NumpadSubtract,
        K::F25 => Code::NumpadDecimal,
        K::F26 => Code::Numpad0,
        K::F27 => Code::Numpad1,
        K::F28 => Code::Numpad2,
        K::F29 => Code::Numpad3,
        K::F30 => Code::Numpad4,
        K::F31 => Code::Numpad5,
        K::F32 => Code::Numpad6,
        K::F33 => Code::Numpad7,
        K::F34 => Code::Numpad8,
        K::F35 => Code::Numpad9,
        // ⌤, not ↩: AppKit's key equivalent for the keypad Enter.
        bae_ui::keymap::PAD_ENTER => Code::NumpadEnter,
        _ => return None,
    })
}

/// "Undo New Layer" / "撤消 新建图层": the Edit menu's undo and redo items. `label` is
/// the command's English title (what the stage records); both parts are translated
/// (#136). `None`: nothing to undo ("Can’t Undo").
pub(crate) fn undo_redo_text(base: &str, label: Option<&str>) -> String {
    match label {
        Some(label) if !label.is_empty() => format!("{} {}", tr(base), tr(label)),
        Some(_) => tr(base).to_owned(),
        // AE: "Can't Undo" / "Can't Redo" while there is nothing to undo.
        None => tr(&format!("Can’t {base}")).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn menu_attachment_preserves_the_saved_client_height_on_every_launch() {
        // Repeat the save/restore cycle at different scales and with a wrapped bar.
        for bar in [20, 30, 60] {
            let mut saved = 1320;
            for _ in 0..6 {
                let outer = saved + 48;
                let after = saved - bar;
                let resized = outer_height_with_menu(outer, saved, after).unwrap_or(outer as i32);
                saved = resized as u32 - 48 - bar;
                assert_eq!(saved, 1320);
            }
        }
        assert_eq!(outer_height_with_menu(1368, 1320, 1320), None);
    }

    #[test]
    fn the_title_bar_follows_light_and_dark_workbenches() {
        use winit::window::Theme;

        assert_eq!(title_theme(false), Theme::Dark);
        assert_eq!(title_theme(true), Theme::Light);
    }

    #[cfg(windows)]
    #[test]
    fn title_and_menu_follow_light_and_dark_workbenches() {
        use muda::MenuTheme;
        use winit::window::Theme;

        assert_eq!(native_themes(false), (Theme::Dark, MenuTheme::Dark));
        assert_eq!(native_themes(true), (Theme::Light, MenuTheme::Light));
        assert_eq!(popup_mode(native_themes(false).1, false), 2);
        assert_eq!(popup_mode(native_themes(true).1, false), 3);
        for light in [false, true] {
            assert_eq!(popup_mode(native_themes(light).1, true), 0);
        }
    }

    #[cfg(windows)]
    #[test]
    fn recent_footage_follows_the_file_menu_after_a_rebuild() {
        use bae_ui_motion::import::RecentFootage;
        let dir = tempfile::tempdir().unwrap();
        let mut resources = bae_app::Resources::new();
        resources.insert(RecentFootage::load(dir.path().join("recent.json"), 8));
        let mut tree = app_menu_tree();
        let mut bar = AppMenu::new(tree.clone(), HashSet::new()).unwrap();
        bar.refresh(tree.clone(), HashSet::new(), true).unwrap();
        // Rebuild one dropdown at a time after a language change.
        for title in ["File", "Animation"] {
            let previous = bar.footage.as_ref().unwrap().0.id().clone();
            let (_, entries) = tree.menus.iter_mut().find(|(t, _)| t == title).unwrap();
            entries.push(MenuEntry::Separator);
            bar.refresh(tree.clone(), HashSet::new(), false).unwrap();
            let file = dir.path().join(format!("{title}.png"));
            resources
                .get::<RecentFootage>()
                .unwrap()
                .imported(&Invocation::with_params(
                    "item.import",
                    serde_json::json!({"files":[{"path":file}]}),
                ));
            bar.sync_recent_footage(&resources);
            let sub = &bar.footage.as_ref().unwrap().0;
            assert_eq!(sub.id() != &previous, title == "File");
            assert_eq!(
                bar.contributed_invocation(sub.items()[0].id().as_ref()),
                Some(RecentFootage::invocation(&file))
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn plugin_updates_keep_the_menu_bar_and_other_dropdowns() {
        let tree = app_menu_tree();
        let mut bar = AppMenu::new(tree.clone(), HashSet::new()).unwrap();
        let root = bar.menu.id().clone();
        let buttons = |bar: &AppMenu| {
            bar.menu
                .items()
                .iter()
                .map(|item| item.id().clone())
                .collect::<Vec<_>>()
        };
        let original = buttons(&bar);
        let path = std::path::PathBuf::from("Example.aep");
        bar.set_recent(vec![path.clone()]);
        bar.set_lines(vec![MenuLine {
            id: "client".into(),
            name: "Client".into(),
            current: true,
        }]);
        let recent = bar.recent.as_ref().unwrap().0.id().clone();
        let mut loaded = tree.clone();
        let (_, entries) = loaded
            .menus
            .iter_mut()
            .find(|(title, _)| title == "Effect")
            .unwrap();
        entries.push(MenuEntry::Submenu {
            title: "Vendor".into(),
            entries: vec![MenuEntry::Item {
                id: "vendor.glow".into(),
                spec: Arc::new(MenuItemSpec::new(
                    &["Effect", "Vendor"],
                    "Glow",
                    "apply.glow",
                )),
            }],
        });
        bar.refresh(loaded, HashSet::new(), false).unwrap();
        assert_eq!(
            bar.contributed_invocation("bae.menu:vendor.glow")
                .unwrap()
                .id,
            "apply.glow"
        );
        assert_eq!(bar.menu.id(), &root);
        assert_eq!(buttons(&bar), original);
        bar.refresh(tree.clone(), HashSet::new(), false).unwrap();
        assert!(bar.contributed_invocation("bae.menu:vendor.glow").is_none());
        assert_eq!(bar.menu.id(), &root);
        assert_eq!(buttons(&bar), original);
        assert_eq!(bar.recent.as_ref().unwrap().0.id(), &recent);
        // A language change refreshes even unchanged specs, including File.
        bar.refresh(tree, HashSet::new(), true).unwrap();
        assert_eq!(bar.menu.id(), &root);
        assert_eq!(buttons(&bar), original);
        assert_ne!(bar.recent.as_ref().unwrap().0.id(), &recent);
        assert_eq!(
            bar.contributed_invocation("bae.recent:0"),
            recent_invocation(&[path], "bae.recent:0")
        );
        let switch = bar.contributed_invocation("bae.line:0").unwrap();
        assert_eq!(switch.params["line"], "client");
    }

    #[cfg(windows)]
    #[test]
    fn moving_a_command_keeps_its_shortcut_and_removes_stale_bindings() {
        let mut tree = MenuTree::default();
        let entry = |title: &str, action: &str| MenuEntry::Item {
            id: "moving".into(),
            spec: Arc::new(MenuItemSpec::new(&[title], "Command", action)),
        };
        tree.menus.push(("File".into(), Vec::new()));
        tree.menus
            .push(("Window".into(), vec![entry("Window", ids::OPEN_PROJECT)]));
        let mut bar = AppMenu::new(tree.clone(), HashSet::new()).unwrap();
        let stage = bae_model::Stage::new();
        let resources = bae_app::Resources::new();
        let cx = MenuContext::new(&stage, &resources, "motion");
        let keys = bae_ui::presets::ae_keymap();
        bar.sync(&keys, &cx, false);
        let open = bar.contributed_chord("bae.menu:moving").unwrap();
        let Native::Plain(item) = &bar.contributed["moving"].item else {
            panic!("expected a plain command");
        };
        let original = item.clone();
        tree.menus[1].1.clear();
        tree.menus.insert(
            1,
            ("Vendor".into(), vec![entry("Vendor", ids::OPEN_PROJECT)]),
        );
        bar.refresh(tree.clone(), HashSet::new(), false).unwrap();
        bar.sync(&keys, &cx, false);
        assert_eq!(bar.contributed_chord("bae.menu:moving"), Some(open));
        assert_eq!(bar.menu.items().len(), 3);
        tree.menus[1].1[0] = entry("Vendor", "plugin.no_shortcut");
        bar.refresh(tree.clone(), HashSet::new(), false).unwrap();
        bar.sync(&keys, &cx, false);
        assert!(bar.contributed_chord("bae.menu:moving").is_none());
        // The original native item now dispatches the replacement action.
        bar.contributed["moving"].item.set_text("Updated");
        assert_eq!(original.text(), "Updated");
        assert_eq!(
            bar.contributed_invocation("bae.menu:moving").unwrap().id,
            "plugin.no_shortcut"
        );
        tree.menus.remove(1);
        bar.refresh(tree, HashSet::new(), false).unwrap();
        assert_eq!(bar.menu.items().len(), 2);
        assert!(bar.contributed_invocation("bae.menu:moving").is_none());
    }

    #[test]
    fn menu_ids_map_to_invocations() {
        assert_eq!(invocation("edit.undo"), Invocation::new("edit.undo"));
        let inv = invocation("workspace.switch:review");
        assert_eq!(inv.id, "workspace.switch");
        assert_eq!(inv.id_param(), Some("review"));
    }

    /// The menu bar the app's modules register, as `AppMenu::new` gets it.
    fn app_menu_tree() -> MenuTree {
        let mut app = crate::app_builder().build();
        let tree = bae_ui::menu::build_menus_localized(
            &app.registry::<MenuItemSpec>().snapshot(),
            "motion",
            &|t| t.to_owned(),
        );
        assert!(tree.conflicts.is_empty(), "{:?}", tree.conflicts);
        tree
    }

    fn titles(entries: &[MenuEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                MenuEntry::Item { spec, .. } => spec.title.clone(),
                MenuEntry::Separator => "---".into(),
                MenuEntry::Submenu { title, .. } => format!("{title} ▸"),
            })
            .collect()
    }

    /// Issue #117: the menu shows the keymap's shortcut for each item (Undo
    /// Cmd+Z, Redo Cmd+Shift+Z, Keyboard Shortcuts, Quit / Exit, the Window panel
    /// bindings).
    #[test]
    fn items_show_keymap_shortcuts() {
        let keymap = bae_ui::presets::ae_keymap();
        let tree = app_menu_tree();
        let shown = |action: &str, params: serde_json::Value| {
            let (_, spec) = tree
                .items()
                .into_iter()
                .find(|(_, s)| s.action == action && s.params == params)
                .unwrap_or_else(|| panic!("no menu item for {action} {params}"));
            shell_chord(&keymap, &spec.invocation()).map(|c| c.to_string())
        };
        let parse = |s: &str| Some(Chord::parse(s).unwrap().to_string());
        let none = serde_json::Value::Null;
        assert_eq!(shown(ids::UNDO, none.clone()), parse("Cmd+Z"));
        assert_eq!(shown(ids::REDO, none.clone()), parse("Cmd+Shift+Z"));
        assert_eq!(
            shown(ids::KEYBOARD_SHORTCUTS, none.clone()),
            parse("Cmd+Alt+Quote")
        );
        assert_eq!(shown(ids::QUIT, none), parse("Cmd+Q"));
        let panel = |id: &str| serde_json::json!({ "id": id, "toggle": true });
        assert_eq!(shown(ids::OPEN_PANEL, panel("project")), parse("Cmd+0"));
        assert_eq!(
            shown(ids::OPEN_PANEL, panel("effect_controls")),
            parse("F3")
        );
        assert_eq!(shown(ids::OPEN_PANEL, panel("timeline")), None);
        // Esc (Switch to Last 3D View) is no menu key: the menu would take it
        // before open menus and popups, fields and drags (the keymap runs it).
        assert_eq!(
            shown(
                "motion.view.switch_to_last_3d_view",
                serde_json::Value::Null
            ),
            None
        );
    }

    /// File ▸ Open Recent's items open their project like File ▸ Open
    /// Project (the same command, so the same unsaved-changes question).
    #[test]
    fn switch_to_items_switch_to_their_line() {
        let mut v = bae_ui_collab::Versions::default();
        let stage = bae_model::Stage::new();
        let b = v
            .history
            .create_branch(
                &bae_model::AuthorId::system(),
                "Client A",
                "",
                &bae_sync::Line::Main,
                None,
                &bae_sync::ProjectVersion::current(&stage),
                stage.layer_stack(),
            )
            .unwrap();
        v.line = bae_sync::Line::Branch(b.id.clone());
        let lines = menu_lines(&v);
        assert_eq!(
            lines
                .iter()
                .map(|l| (l.name.as_str(), l.current))
                .collect::<Vec<_>>(),
            [("Main Line", false), ("Client A", true)]
        );
        let inv = line_invocation(&lines, &format!("{LINE}1")).unwrap();
        assert_eq!(inv.id, bae_ui_collab::ids::SWITCH);
        assert_eq!(inv.params["line"], b.id.as_str());
        assert_eq!(
            line_invocation(&lines, &format!("{LINE}0")).unwrap().params["line"],
            ""
        );
        assert!(line_invocation(&lines, &format!("{LINE}2")).is_none());
    }

    #[test]
    fn open_recent_items_open_their_project() {
        let paths = [
            std::path::PathBuf::from("/work/新片.bae"),
            std::path::PathBuf::from("/work/Film.aep"),
        ];
        let inv = recent_invocation(&paths, &format!("{RECENT}1")).unwrap();
        assert_eq!(inv.id, ids::OPEN_PROJECT);
        assert_eq!(inv.params["path"], "/work/Film.aep");
        assert!(recent_invocation(&paths, &format!("{RECENT}2")).is_none());
        assert!(recent_invocation(&paths, "bae.menu:x").is_none());
    }

    /// The File menu is AE's (New ▸, Open Project…, Open Recent ▸ …) with AE's
    /// shortcuts; BAE's own panels follow AE's in Window, the Agent workspace is
    /// sorted among AE's workspaces.
    #[test]
    fn menu_bar_is_ae_with_bae_extras() {
        let tree = app_menu_tree();
        let menu = |title: &str| {
            &tree
                .menus
                .iter()
                .find(|(t, _)| t == title)
                .unwrap_or_else(|| panic!("no {title} menu"))
                .1
        };
        assert_eq!(
            titles(menu("File"))[..9],
            [
                "New ▸",
                "Open Project...",
                "Open Recent ▸",
                "Browse in Bridge...",
                "---",
                "Close",
                "Close Project",
                "Save",
                "Save As ▸",
            ]
        );
        let keymap = bae_ui::presets::ae_keymap();
        let chord = |id: &str| {
            let (_, spec) = tree.items().into_iter().find(|(i, _)| *i == id).unwrap();
            keymap
                .chord_for_invocation(&spec.invocation())
                .map(|c| c.to_string())
        };
        assert_eq!(
            chord("shell.file.new_project").as_deref(),
            Some("Cmd+Alt+N")
        );
        assert_eq!(chord("shell.file.open_project").as_deref(), Some("Cmd+O"));
        assert_eq!(chord("shell.file.close_project"), None);
        assert_eq!(chord("shell.file.save").as_deref(), Some("Cmd+S"));
        assert_eq!(chord("shell.file.save_as").as_deref(), Some("Cmd+Shift+S"));
        let window = titles(menu("Window"));
        let extensions = window.iter().position(|t| t == "Extensions ▸").unwrap();
        assert_eq!(
            window[extensions - 1..extensions + 3],
            ["---", "Extensions ▸", "Plug-in Market...", "---"]
        );
        let own = window.iter().position(|t| t == "History").unwrap();
        assert_eq!(
            window[own - 1..own + 6],
            [
                "Timeline",
                "History",
                "Agent Activity",
                "Proposals",
                "Collaborators",
                "Version History",
                "Activity Log"
            ]
        );
        // Below are only the panels of scripts (also those of an After Effects on this computer).
        let below = &window[own + 6..];
        assert!(below.first().is_none_or(|t| t == "---"), "{below:?}");
        assert!(below.iter().skip(1).all(|t| t.contains(".js")), "{below:?}");
        let Some(MenuEntry::Submenu { entries, .. }) = menu("Window").first() else {
            panic!("Window ▸ Workspace");
        };
        assert_eq!(titles(entries)[..3], ["Agent", "All Panels", "Animation"]);
    }

    /// AE: "Undo <step>", and "Can’t Undo" / "Can’t Redo" (无法撤消) when there
    /// is nothing to undo.
    #[test]
    fn undo_items_say_what_they_undo() {
        crate::i18n::register_tables();
        assert_eq!(
            undo_redo_text("Undo", Some("New Solid")),
            format!("{} {}", tr("Undo"), tr("New Solid"))
        );
        for base in ["Undo", "Redo"] {
            let cant = format!("Can’t {base}");
            assert!(bae_ui::i18n::has_translation(&cant), "{cant}");
            assert_eq!(undo_redo_text(base, None), tr(&cant));
        }
    }

    /// #226: titles with `&` (Effects & Presets, Blur & Sharpen, Startup & Repair…)
    /// keep it in the native menu.
    #[test]
    fn windows_menus_get_ae_mnemonics() {
        assert_eq!(mnemonic_text("文件", Some('F'), true), "文件(&F)");
        assert_eq!(
            mnemonic_text("打开项目...", Some('O'), true),
            "打开项目(&O)..."
        );
        assert_eq!(mnemonic_text("Effect", Some('T'), false), "Effec&t");
        assert_eq!(mnemonic_text("File", Some('F'), false), "&File");
        assert_eq!(
            mnemonic_text("Effects & Presets", None, false),
            "Effects && Presets"
        );
        // Every top-level AE menu has its letter (the Chinese Window menu has
        // none in AE 26).
        let _app = crate::acceptance::build_app();
        crate::i18n::register_tables();
        assert_eq!(mnemonic("Window"), None);
        for (title, letter) in [
            ("File", 'F'),
            ("Edit", 'E'),
            ("Composition", 'C'),
            ("Layer", 'L'),
            ("Effect", 'T'),
            ("Animation", 'A'),
            ("View", 'V'),
            ("Help", 'H'),
        ] {
            assert_eq!(mnemonic(title), Some(letter), "{title}");
        }
    }

    #[test]
    fn ampersands_survive_the_native_menu() {
        assert_eq!(native_text("Effects & Presets"), "Effects && Presets");
        assert_eq!(native_text("效果和预设"), "效果和预设");
        assert_eq!(native_text("A && B"), "A &&&& B");
        // Every registered title with an `&` is escaped where the menu is built.
        let tree = app_menu_tree();
        let with_amp: Vec<&str> = tree
            .items()
            .iter()
            .map(|(_, s)| s.title.as_str())
            .filter(|t| t.contains('&'))
            .collect();
        assert!(with_amp.contains(&"Effects & Presets"), "{with_amp:?}");
        for t in with_amp {
            assert_eq!(
                native_text(t).matches("&&").count(),
                t.matches('&').count(),
                "{t}"
            );
        }
    }

    /// ⌃⌥8 fires the ⌃8 item (Add Marker) on macOS: the press goes to the UI,
    /// whose keymap runs Add Marker with Dialog. The exact chord, a mouse click
    /// and items without a shortcut run the item.
    #[test]
    fn a_key_equivalent_with_other_modifiers_goes_to_the_ui() {
        let ctrl_8 = Chord::parse("Ctrl+8").ok();
        let mods = |ctrl, alt| egui::Modifiers {
            ctrl,
            alt,
            ..Default::default()
        };
        let press = |modifiers, repeat| Some(KeyPress { modifiers, repeat });
        let with_alt = press(mods(true, true), false);
        let handed = key_press_for_ui(ctrl_8, with_alt, false, false);
        assert!(matches!(
            handed,
            Some(egui::Event::Key { key: egui::Key::Num8, pressed: true, modifiers, .. })
                if modifiers == mods(true, true)
        ));
        if cfg!(target_os = "macos") {
            let own = press(mods(true, false), false);
            assert!(key_press_for_ui(ctrl_8, own, true, false).is_none());
            assert!(key_press_for_ui(ctrl_8, own, true, true).is_some());
        }
        assert!(key_press_for_ui(ctrl_8, None, true, true).is_none());
        assert!(key_press_for_ui(None, with_alt, true, true).is_none());
        // Cmd+Return of a text field is the field's.
        let enter = Some(Chord::key(egui::Key::Enter).cmd());
        let cmd = egui::Modifiers::COMMAND;
        let field = |repeat| key_press_for_ui(enter, press(cmd, repeat), true, false);
        assert!(matches!(
            field(false),
            Some(egui::Event::Key { pressed: true, .. })
        ));
        assert!(matches!(
            field(true),
            Some(egui::Event::Key { pressed: false, .. })
        ));
        assert!(key_press_for_ui(enter, None, true, false).is_none());
    }

    #[test]
    #[cfg(any(target_os = "macos", windows))]
    fn chords_become_native_accelerators() {
        let cmd = if cfg!(target_os = "macos") {
            Modifiers::META
        } else {
            Modifiers::CONTROL
        };
        let a = |s: &str| accelerator(&Chord::parse(s).unwrap());
        assert_eq!(a("Cmd+N"), Some(Accelerator::new(cmd, Code::KeyN)));
        assert_eq!(
            a("Cmd+Alt+Shift+Y"),
            Some(Accelerator::new(
                cmd | Modifiers::ALT | Modifiers::SHIFT,
                Code::KeyY
            ))
        );
        assert_eq!(
            a("F9"),
            Some(Accelerator::new(Modifiers::empty(), Code::F9))
        );
        assert_eq!(
            a("Cmd+CloseBracket"),
            Some(Accelerator::new(cmd, Code::BracketRight))
        );
        // AE's Open Layer Source: ⌥⌤ on macOS; none on Windows, where the
        // accelerator would also take the main Enter.
        let pad =
            cfg!(target_os = "macos").then(|| Accelerator::new(Modifiers::ALT, Code::NumpadEnter));
        assert_eq!(a("Alt+PadEnter"), pad);
        assert_eq!(
            a("Alt+Enter"),
            Some(Accelerator::new(Modifiers::ALT, Code::Enter))
        );
    }

    #[test]
    fn contributed_ids_are_namespaced() {
        // Shell items keep `command:argument` ids; contributed items use their own
        // prefix and are looked up by `AppMenu::contributed_invocation`.
        assert!(format!("{CONTRIBUTED}motion.layer.new.solid").starts_with("bae.menu:"));
        assert_ne!(
            invocation("bae.menu:motion.layer.new.solid").id,
            "motion.new_layer"
        );
    }
}
