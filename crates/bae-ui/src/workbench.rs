//! The workbench: title bar, toolbar, workspace bar and dock, filled with the
//! registered panels; keyboard shortcuts; workspace switching, saving and resetting.
//!
//! The application shell (`bae-shell`) owns one [`Workbench`] and, every frame:
//!
//! 1. calls [`Workbench::ui`] inside `egui::Context::run_ui`, which draws everything
//!    and returns the command invocations collected this frame (shortcuts, menus
//!    in panels, the workspace bar, panel requests);
//! 2. passes each invocation (and each native menu click) to [`Workbench::handle`],
//!    which tries the focused panel and the workbench's own actions;
//! 3. runs whatever is left itself: undo/redo, application actions and
//!    `bae-model` commands (see [`crate::action`]).
//!
//! The persistent part ([`WorkbenchState`]: active workspace, layouts, panel view
//! state, shortcut customizations) is saved by the shell.

mod shortcuts;
mod workspaces;

use bae_model::ColdSort as _;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use bae_app::{App, Registry, RegistrySnapshot, Resources};
use bae_model::{AuthorId, Stage};
use egui::{Context, Event, Key, Rect, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

use crate::a11y::Accessible as _;
use crate::action::{ActionHandler, ActionInfo, Invocation, ids};
use crate::craft::Craft;
use crate::dock::{Dock, DocumentTab, DocumentTabAction, Layout, PanelHost, PanelId, TabInfo};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::keymap::{Chord, Keymap, KeymapBindings, KeymapOverrides};
use crate::panel::{Panel, PanelContext, PanelKind, PanelRequests, PanelSpawn};
use crate::theme::{color, metrics};
use crate::toolbar::Toolbar;
use crate::workspace::WorkspacePreset;
use crate::{titlebar, widgets};

pub mod suite;
pub use shortcuts::CommandEntry;
pub(crate) use shortcuts::ZH as SHORTCUTS_ZH;
/// Folder of the Keyboard Shortcuts presets in the config folder.
pub use shortcuts::presets::FOLDER as SHORTCUT_PRESETS_FOLDER;

/// Height of the status strip at the bottom of the window.
pub const STATUS_H: f32 = 0.0;
/// Width of the workspace bar at the right of the toolbar (AE 26 at 1920 pt:
/// its divider at x 1353, Default … Libraries and » fit).
const WORKSPACE_BAR_W: f32 = 567.0;

/// What the workbench remembers between sessions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkbenchState {
    /// Id of the active workspace.
    pub active: Option<String>,
    /// Current (possibly unsaved) layout of each workspace.
    pub current: BTreeMap<String, Layout>,
    /// Layouts saved with "Save Changes to this Workspace"; "Reset" returns here.
    pub saved: BTreeMap<String, Layout>,
    /// View state of panels ([`Panel::save_state`]), by panel id.
    pub panels: BTreeMap<String, serde_json::Value>,
    /// Shortcut customizations, by keymap id.
    pub keymaps: BTreeMap<String, KeymapOverrides>,
    /// The Keyboard Shortcuts preset selected for each keymap (a file name such
    /// as "Custom.txt"; the built-in preset when absent).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcut_presets: BTreeMap<String, String>,
    /// Panels whose first-use instruction the user dismissed.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub dismissed_coachmarks: BTreeSet<String>,
    /// Workspace bar order chosen in Edit Workspaces (ids; others follow).
    pub order: Vec<String>,
    /// Workspaces not shown in the bar (still in Window > Workspace).
    pub hidden: Vec<String>,
    /// Workspaces the user created with "Save as New Workspace".
    pub custom: BTreeMap<String, CustomWorkspace>,
}

/// A user-created workspace.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomWorkspace {
    pub title: String,
    pub keymap: String,
    pub layout: Layout,
    /// Whose workspace it was made from ([`WorkspacePreset::craft`]).
    #[serde(default = "motion", skip_serializing_if = "is_motion")]
    pub craft: String,
}

fn motion() -> String {
    crate::workspace::MOTION.to_owned()
}

fn is_motion(craft: &str) -> bool {
    craft == crate::workspace::MOTION
}

/// What the workbench needs from the shell for one frame.
pub struct WorkbenchContext<'a> {
    pub stage: &'a Stage,
    pub author: &'a AuthorId,
    pub resources: &'a Resources,
    /// Window title (project name), drawn in the custom title bar on macOS.
    pub title: &'a str,
    /// Unsaved changes (dot in the close button).
    pub dirty: bool,
}

/// What the host shows in the toolbar, right-aligned against the workspace
/// bar (BAE: the shared project's connection status and the faces of the
/// others on it). An app resource, `Arc<dyn ToolbarBadge>`; the tools stop
/// short of what it draws.
pub trait ToolbarBadge: Send + Sync {
    /// Draws into `ui` (the toolbar's height, laid out right to left);
    /// returns what to run. `stage`: the project, for names.
    fn ui(&self, ui: &mut Ui, resources: &Resources, stage: &Stage) -> Option<Invocation>;
}

/// The tools shown in the toolbar of AE-keymap workspaces when no module registers
/// a [`Toolbar`] for the `ae` keymap (the Motion workspace module does).
const AE_TOOLS: [(Icon, &str); 18] = [
    (Icon::Home, "Home"),
    (Icon::Selection, "Selection Tool"),
    (Icon::Hand, "Hand Tool"),
    (Icon::Zoom, "Zoom Tool"),
    (Icon::Orbit, "Orbit Around Cursor Tool"),
    (Icon::PanCamera, "Pan Under Cursor Tool"),
    (Icon::Dolly, "Dolly Towards Cursor Tool"),
    (Icon::Rotate, "Rotation Tool"),
    (Icon::PanBehind, "Pan Behind (Anchor Point) Tool"),
    (Icon::Rectangle, "Rectangle Tool"),
    (Icon::Extrude, "Cube Tool"),
    (Icon::Pen, "Pen Tool"),
    (Icon::Type, "Horizontal Type Tool"),
    (Icon::Brush, "Brush Tool"),
    (Icon::CloneStamp, "Clone Stamp Tool"),
    (Icon::Eraser, "Eraser Tool"),
    (Icon::RotoBrush, "Object Matte Tool"),
    (Icon::Puppet, "Puppet Position Pin Tool"),
];

pub struct Workbench {
    suite: Option<suite::Navigator>,
    dock: Dock,
    panels: HashMap<PanelId, Box<dyn Panel>>,
    kinds: Arc<Registry<PanelKind>>,
    presets: Arc<Registry<WorkspacePreset>>,
    keymaps: Arc<Registry<Keymap>>,
    keymap_extensions: Arc<Registry<KeymapBindings>>,
    actions: Arc<Registry<ActionInfo>>,
    /// Names of command variants (`motion.step` by frames, `layer.create` by kind).
    variants: Arc<Registry<crate::action::CommandVariant>>,
    /// Module action handlers, tried after the focused panel.
    handlers: Arc<Registry<dyn ActionHandler>>,
    handlers_gen: u64,
    /// Module dialogs, drawn over the dock (`crate::dialog`).
    dialog_hosts: Arc<Registry<dyn crate::dialog::DialogHost>>,
    crafts: Arc<Registry<dyn Craft>>,
    /// The craft that was told it is in front.
    front: Option<String>,
    handler_conflicts: Vec<String>,
    keymap_conflicts: Vec<String>,
    /// Model commands `(id, English title)` for the shortcut editor.
    extra_commands: Vec<(String, String)>,
    editor: shortcuts::ShortcutEditor,
    dialogs: workspaces::Dialogs,
    /// Workspaces sorted by order, rebuilt when the registry changes.
    workspaces: Vec<(String, Arc<WorkspacePreset>)>,
    presets_gen: u64,
    #[cfg(target_os = "macos")]
    standard_system_shortcuts: bool,
    keymaps_gen: u64,
    extensions_gen: u64,
    active: String,
    keymap: Keymap,
    state: WorkbenchState,
    requests: PanelRequests,
    tool: usize,
    /// Modifiers held at the end of the last frame (Copy / Cut / Paste chords).
    held: egui::Modifiers,
    /// Keyboard focus at the end of the last frame. egui drops the focus as a
    /// frame with Esc begins, so a focused field's Esc is judged by this.
    focus_before: KeyFocus,
    /// Toolbars by keymap id (`Registry<dyn Toolbar>`).
    toolbars: Arc<Registry<dyn Toolbar>>,
    /// Keymaps whose toolbar got its saved state back.
    toolbars_loaded: Vec<String>,
    /// A dialog the host draws (Preferences) is open: shortcuts wait.
    external_modal: bool,
    /// The host's floating notice has something to click ([`Workbench::set_notice_clickable`]).
    notice_clickable: bool,
    /// Menu items (`Registry<MenuItemSpec>`): the shortcut editor groups commands by menu.
    menus: Arc<Registry<crate::menu::MenuItemSpec>>,
    /// The state changed in a way the shell should save now (OK in Keyboard Shortcuts).
    save_requested: bool,
    /// Folder of the Keyboard Shortcuts presets (`None`: kept in memory).
    shortcut_presets_dir: Option<std::path::PathBuf>,
}

impl Workbench {
    /// A workbench over the app's registries, restoring `state`.
    pub fn new(app: &mut App, state: WorkbenchState) -> Self {
        let mut this = Self::with_registries(
            app.registry::<PanelKind>(),
            app.registry::<WorkspacePreset>(),
            app.registry::<Keymap>(),
            app.registry::<ActionInfo>(),
            state,
        )
        .with_keymap_extensions(app.registry::<KeymapBindings>())
        .with_action_handlers(app.registry::<dyn ActionHandler>())
        .with_command_variants(app.registry::<crate::action::CommandVariant>())
        .with_toolbars(app.registry::<dyn Toolbar>())
        .with_dialog_hosts(app.registry::<dyn crate::dialog::DialogHost>())
        .with_crafts(app.registry::<dyn Craft>())
        .with_menus(app.registry::<crate::menu::MenuItemSpec>());
        this.suite = app
            .resource::<suite::Suite>()
            .map(|_| suite::Navigator::default());
        this
    }

    /// Menu items (`Registry<MenuItemSpec>`), for the Keyboard Shortcuts tree.
    pub fn with_menus(mut self, menus: Arc<Registry<crate::menu::MenuItemSpec>>) -> Self {
        self.menus = menus;
        for (id, custom) in &self.state.custom {
            self.register_workspace_menu(id, &custom.title);
        }
        self
    }

    /// Where the Keyboard Shortcuts dialog keeps its presets (the shell passes
    /// `<config>/Keyboard Shortcuts`, [`SHORTCUT_PRESETS_FOLDER`]); without one
    /// they live in memory.
    pub fn set_shortcut_presets_dir(&mut self, dir: Option<std::path::PathBuf>) {
        self.shortcut_presets_dir = dir;
    }

    /// Whether the state changed in a way to save now (not only at exit): the
    /// shell asks once per frame.
    pub fn take_save_request(&mut self) -> bool {
        std::mem::take(&mut self.save_requested)
    }

    /// Toolbars modules register for their keymaps (`Registry<dyn Toolbar>`).
    pub fn with_toolbars(mut self, toolbars: Arc<Registry<dyn Toolbar>>) -> Self {
        self.toolbars = toolbars;
        self.toolbars_loaded.clear();
        self
    }

    /// Module dialogs (`Registry<dyn DialogHost>`), drawn after the dock; while
    /// one is open no shortcuts reach the project.
    pub fn with_dialog_hosts(
        mut self,
        hosts: Arc<Registry<dyn crate::dialog::DialogHost>>,
    ) -> Self {
        self.dialog_hosts = hosts;
        self
    }

    /// Whose the workspaces are (`Registry<dyn Craft>`).
    pub fn with_crafts(mut self, crafts: Arc<Registry<dyn Craft>>) -> Self {
        self.crafts = crafts;
        // (None of these was told yet.)
        self.front = None;
        self.tell_crafts();
        self
    }

    /// Id of the active workspace's craft.
    pub fn craft_id(&self) -> &str {
        self.preset(&self.active)
            .map_or(crate::workspace::MOTION, |p| p.craft.as_str())
    }

    /// The craft of the active workspace.
    pub fn craft(&self) -> Option<Arc<dyn Craft>> {
        self.crafts.get(self.craft_id())
    }

    /// Every craft in the program.
    pub fn crafts(&self) -> &Arc<Registry<dyn Craft>> {
        &self.crafts
    }

    /// Tells the crafts which is in front, when another one is.
    fn tell_crafts(&mut self) {
        let front = self.craft_id().to_owned();
        if self.front.as_ref() == Some(&front) {
            return;
        }
        let before = self.front.replace(front.clone());
        for (id, now) in [(before, false), (Some(front), true)] {
            if let Some(craft) = id.and_then(|id| self.crafts.get(&id)) {
                craft.in_front(now);
            }
        }
    }

    /// Opens what is at `path` in the workspace that shows it, brought to the front
    /// ([`ids::SHOW`]). `false`: no craft here has it.
    pub fn show(
        &mut self,
        stage: &Stage,
        path: &bae_model::PrimPath,
        time: Option<bae_model::Time>,
    ) -> bool {
        let all = self.crafts.snapshot();
        let Some(e) = all.iter().find(|e| e.item().show(stage, path, time)) else {
            return false;
        };
        if &**e.id() != self.craft_id() {
            self.switch_workspace(e.item().workspace());
        }
        true
    }

    /// Whether a modal dialog is open (naming or editing workspaces, a module
    /// dialog, or one of the host's). Hosts use it to disable the native menu bar, like AE.
    pub fn modal_open(&self, resources: &bae_app::Resources) -> bool {
        self.dialogs.naming_workspace()
            || self.dialogs.edit_open
            || self.external_modal
            || self.editor.open
            || self
                .dialog_hosts
                .snapshot()
                .iter()
                .any(|h| h.item().is_open(resources))
    }

    fn module_dialogs(&mut self, ctx: &egui::Context, cx: &WorkbenchContext<'_>) {
        let hosts = self.dialog_hosts.snapshot();
        if hosts.is_empty() {
            return;
        }
        let id = PanelId::new("dialog");
        for h in hosts.iter() {
            let mut pcx = PanelContext::new(
                &id,
                "",
                cx.stage,
                cx.author,
                cx.resources,
                &mut self.requests,
            );
            h.item().ui(ctx, &mut pcx);
        }
        self.apply_panel_requests(cx);
    }

    /// Names of command variants (`Registry<CommandVariant>`) for the shortcut editor.
    pub fn with_command_variants(
        mut self,
        variants: Arc<Registry<crate::action::CommandVariant>>,
    ) -> Self {
        self.variants = variants;
        self
    }

    /// Module action handlers (`Registry<dyn ActionHandler>`), tried after the
    /// focused panel and before the shell's actions.
    pub fn with_action_handlers(mut self, handlers: Arc<Registry<dyn ActionHandler>>) -> Self {
        self.handlers = handlers;
        self.handlers_gen = u64::MAX;
        self.refresh_registries();
        self
    }

    /// Action ids claimed by more than one module handler (also logged).
    pub fn handler_conflicts(&self) -> &[String] {
        &self.handler_conflicts
    }

    /// Chords bound by more than one module keymap extension (also logged).
    pub fn keymap_conflicts(&self) -> &[String] {
        &self.keymap_conflicts
    }

    /// Module handlers in priority order: those of the craft in front, then those that
    /// are nobody's, each in registration order.
    fn ordered_handlers(&self) -> Vec<Arc<dyn ActionHandler>> {
        let snapshot = self.handlers.snapshot();
        let craft = self.craft_id();
        let mut v: Vec<(usize, Arc<dyn ActionHandler>)> = snapshot
            .iter()
            .enumerate()
            .filter(|(_, e)| crate::craft::has(e.item().workspace(), craft))
            .map(|(i, e)| (i, e.item().clone()))
            .collect();
        v.cold_sort_by_key(|(i, h)| (h.workspace() != Some(craft), *i));
        v.into_iter().map(|(_, h)| h).collect()
    }

    /// Merge bindings other modules add to keymaps (`Registry<KeymapBindings>`).
    pub fn with_keymap_extensions(mut self, extensions: Arc<Registry<KeymapBindings>>) -> Self {
        self.keymap_extensions = extensions;
        self.extensions_gen = u64::MAX;
        self.refresh_registries();
        self
    }

    pub fn with_registries(
        kinds: Arc<Registry<PanelKind>>,
        presets: Arc<Registry<WorkspacePreset>>,
        keymaps: Arc<Registry<Keymap>>,
        actions: Arc<Registry<ActionInfo>>,
        state: WorkbenchState,
    ) -> Self {
        let mut wb = Workbench {
            dock: Dock::new(crate::dock::Node::tabs(&[])),
            panels: HashMap::new(),
            kinds,
            presets,
            keymaps,
            keymap_extensions: Arc::new(Registry::new()),
            actions,
            variants: Arc::new(Registry::new()),
            handlers: Arc::new(Registry::new()),
            handlers_gen: u64::MAX,
            dialog_hosts: Arc::new(Registry::new()),
            crafts: Arc::new(Registry::new()),
            front: None,
            handler_conflicts: Vec::new(),
            keymap_conflicts: Vec::new(),
            extra_commands: Vec::new(),
            editor: shortcuts::ShortcutEditor::default(),
            dialogs: workspaces::Dialogs::default(),
            workspaces: Vec::new(),
            presets_gen: u64::MAX,
            #[cfg(target_os = "macos")]
            standard_system_shortcuts: true,
            keymaps_gen: u64::MAX,
            extensions_gen: u64::MAX,
            active: String::new(),
            suite: None,
            keymap: Keymap::default(),
            state,
            requests: PanelRequests::default(),
            tool: 1,
            held: egui::Modifiers::NONE,
            focus_before: KeyFocus::None,
            toolbars: Arc::new(Registry::new()),
            toolbars_loaded: Vec::new(),
            external_modal: false,
            notice_clickable: false,
            menus: Arc::new(Registry::new()),
            save_requested: false,
            shortcut_presets_dir: None,
        };
        wb.refresh_registries();
        let active = wb
            .state
            .active
            .clone()
            .filter(|id| wb.preset(id).is_some())
            .or_else(|| wb.workspaces.first().map(|(id, _)| id.clone()))
            .unwrap_or_default();
        wb.load_workspace(&active);
        wb
    }

    /// A modal dialog drawn by the host (Preferences) is open: like the role
    /// picker, it owns the keyboard and no shortcut reaches the workbench.
    pub fn set_external_modal(&mut self, open: bool) {
        self.external_modal = open;
    }

    /// The notice the host shows has a link: the floating notice takes
    /// clicks. Otherwise clicks go through it to the panels underneath.
    pub fn set_notice_clickable(&mut self, clickable: bool) {
        self.notice_clickable = clickable;
    }

    // ---- queries -----------------------------------------------------------------

    /// Id of the active workspace.
    pub fn active_workspace(&self) -> &str {
        &self.active
    }

    /// Workspace ids and titles in bar order.
    pub fn workspaces(&self) -> impl Iterator<Item = (&str, &WorkspacePreset)> + '_ {
        self.workspaces.iter().map(|(id, p)| (id.as_str(), &**p))
    }

    /// The effective keymap of the active workspace (preset + user overrides).
    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    /// Id of the active workspace's keymap.
    pub fn keymap_id(&self) -> String {
        self.preset(&self.active)
            .map(|p| p.keymap.clone())
            .unwrap_or_default()
    }

    pub fn dock(&self) -> &Dock {
        &self.dock
    }

    pub fn dock_mut(&mut self) -> &mut Dock {
        &mut self.dock
    }

    /// The focused panel (shortcut routing, AE's blue frame).
    pub fn focused_panel(&self) -> Option<&PanelId> {
        self.dock.focused_panel()
    }

    /// Whether a panel instance exists (it has been shown at least once).
    pub fn has_instance(&self, panel: &PanelId) -> bool {
        self.panels.contains_key(panel)
    }

    /// The state to persist (captures the current layout and panel view state).
    pub fn state(&mut self) -> WorkbenchState {
        self.capture();
        self.state.clone()
    }

    /// Show previously dismissed panel instructions again.
    pub fn reset_coachmarks(&mut self) {
        self.state.dismissed_coachmarks.clear();
        self.save_requested = true;
    }

    /// Model commands `(id, English title)` the shortcut editor lists in addition
    /// to registered UI actions (the shell passes its `CommandRegistry` infos).
    pub fn set_extra_commands(&mut self, commands: Vec<(String, String)>) {
        self.extra_commands = commands;
    }

    /// Whether the Keyboard Shortcuts window is open.
    pub fn shortcut_editor_open(&self) -> bool {
        self.editor.open
    }

    /// Replace the user's customization of keymap `id` (shortcut editor).
    pub fn set_keymap_overrides(&mut self, id: &str, overrides: KeymapOverrides) {
        if overrides.is_empty() {
            self.state.keymaps.remove(id);
        } else {
            self.state.keymaps.insert(id.to_owned(), overrides);
        }
        self.rebuild_keymap();
    }

    pub fn keymap_overrides(&self, id: &str) -> KeymapOverrides {
        self.state.keymaps.get(id).cloned().unwrap_or_default()
    }

    fn preset(&self, id: &str) -> Option<&Arc<WorkspacePreset>> {
        self.workspaces
            .iter()
            .find(|(w, _)| w == id)
            .map(|(_, p)| p)
    }

    // ---- workspaces --------------------------------------------------------------

    /// Switch to workspace `id`, keeping the current one's layout for later.
    pub fn switch_workspace(&mut self, id: &str) -> bool {
        if self.preset(id).is_none() {
            return false;
        }
        if id != self.active {
            self.remember_face();
            self.capture();
            self.load_workspace(id);
        }
        true
    }

    /// "Reset to Saved Layout": the last saved layout, or the preset.
    pub fn reset_workspace(&mut self) {
        let id = self.active.clone();
        let layout = self.saved_layout(&id);
        self.state.current.remove(&id);
        self.set_layout(layout);
    }

    /// "Save Changes to this Workspace".
    pub fn save_workspace(&mut self) {
        self.state
            .saved
            .insert(self.active.clone(), self.dock.layout.clone());
    }

    fn saved_layout(&self, id: &str) -> Layout {
        self.state
            .saved
            .get(id)
            .cloned()
            .or_else(|| self.preset(id).map(|p| p.layout.clone()))
            .unwrap_or_else(|| Layout {
                root: crate::dock::Node::tabs(&[]),
                floating: Vec::new(),
            })
    }

    fn load_workspace(&mut self, id: &str) {
        self.active = id.to_owned();
        self.publish_face();
        self.state.active = Some(id.to_owned());
        let layout = self
            .state
            .current
            .get(id)
            .cloned()
            .unwrap_or_else(|| self.saved_layout(id));
        self.set_layout(layout);
        self.rebuild_keymap();
        self.tell_crafts();
    }

    /// Replace the dock layout, dropping instances of panels it no longer shows
    /// (their view state is kept for when they come back).
    fn set_layout(&mut self, layout: Layout) {
        let keep = layout.panel_ids();
        let gone: Vec<PanelId> = self
            .panels
            .keys()
            .filter(|p| self.suite.is_none() && !keep.contains(p))
            .cloned()
            .collect();
        for id in gone {
            if let Some(panel) = self.panels.remove(&id)
                && let Some(state) = panel.save_state()
            {
                self.state.panels.insert(id.0.clone(), state);
            }
        }
        self.dock.set_layout(layout);
    }

    /// Store the live layout and panel view state into `self.state`.
    fn capture(&mut self) {
        if !self.active.is_empty() {
            self.state
                .current
                .insert(self.active.clone(), self.dock.layout.clone());
        }
        for (id, panel) in &self.panels {
            if let Some(state) = panel.save_state() {
                self.state.panels.insert(id.0.clone(), state);
            }
        }
        for keymap in &self.toolbars_loaded {
            if let Some(state) = self.toolbars.get(keymap).and_then(|t| t.save_state()) {
                self.state
                    .panels
                    .insert(crate::toolbar::state_key(keymap), state);
            }
        }
    }

    fn refresh_registries(&mut self) {
        let generation = self.presets.generation();
        if generation != self.presets_gen {
            self.presets_gen = generation;
            self.rebuild_workspaces();
        }
        let generations = (
            self.keymaps.generation(),
            self.keymap_extensions.generation(),
        );
        if generations != (self.keymaps_gen, self.extensions_gen) {
            (self.keymaps_gen, self.extensions_gen) = generations;
            self.rebuild_keymap();
        }
        let generation = self.handlers.generation();
        if generation != self.handlers_gen {
            self.handlers_gen = generation;
            let snapshot = self.handlers.snapshot();
            let mut owners: BTreeMap<String, Vec<(&str, Option<&str>)>> = BTreeMap::new();
            for e in snapshot.iter() {
                for a in e.item().actions() {
                    let of = e.item().workspace();
                    owners.entry(a).or_default().push((&**e.id(), of));
                }
            }
            // (Each craft may have its own Copy.)
            let meet = |a: Option<&str>, b: Option<&str>| a.is_none() || b.is_none() || a == b;
            self.handler_conflicts = owners
                .into_iter()
                .filter(|(_, o)| {
                    let mut pairs = o.iter().enumerate();
                    pairs.any(|(i, (_, a))| o[i + 1..].iter().any(|(_, b)| meet(*a, *b)))
                })
                .map(|(a, o)| {
                    let names: Vec<&str> = o.iter().map(|(id, _)| *id).collect();
                    let m = format!(
                        "action `{a}` is claimed by several modules: {}",
                        names.join(", ")
                    );
                    tracing::warn!("{m}");
                    m
                })
                .collect();
        }
    }

    #[cfg(target_os = "macos")]
    pub fn set_standard_system_shortcuts(&mut self, standard: bool) {
        if self.standard_system_shortcuts != standard {
            self.standard_system_shortcuts = standard;
            self.rebuild_keymap();
        }
    }

    #[cfg(target_os = "macos")]
    fn apply_system_shortcuts(&self, base: &mut Keymap) {
        if !self.standard_system_shortcuts {
            for b in &mut base.bindings {
                let c = &mut b.chord;
                if matches!(
                    b.action.as_str(),
                    crate::action::ids::MINIMIZE | "app.hide" | "app.hide_others"
                ) {
                    c.mac_ctrl = true;
                    continue;
                }
                if c.mac_ctrl
                    && c.command
                    && !c.shift
                    && matches!(
                        (b.action.as_str(), c.key, c.alt),
                        ("motion.file.replace_footage_file", egui::Key::H, false)
                            | ("motion.toggle_hold", egui::Key::H, true)
                            | ("motion.add_to_render_queue", egui::Key::M, false)
                    )
                {
                    c.mac_ctrl = false;
                }
            }
        }
    }

    fn rebuild_keymap(&mut self) {
        let id = self.keymap_id();
        let base = self.extended_keymap_logged(&id);
        self.keymap = match self.state.keymaps.get(&id) {
            Some(overrides) => base.with_overrides(overrides),
            None => base,
        };
        // The native menu reads this same map, including the user's overrides.
        // Leave suite navigation and page actions to their own input handlers.
        if self.suite.is_some() {
            suite::input::profile(self.suite_index()).filter(&self.active, &id, &mut self.keymap);
        }
    }

    /// Keymap `id` with the modules' extensions, without the user's changes.
    pub(super) fn extended_keymap(&self, id: &str) -> Keymap {
        let mut base = self
            .keymaps
            .get(id)
            .map(|k| (*k).clone())
            .unwrap_or_default();
        for (_, _, k) in self.keymap_extensions_for(id) {
            base.bindings.extend(k.bindings.iter().cloned());
        }
        #[cfg(target_os = "macos")]
        self.apply_system_shortcuts(&mut base);
        base
    }

    /// The extensions of keymap `id` in priority order: modules of the craft in front
    /// first, then registration order (the first binding of a chord wins).
    fn keymap_extensions_for(&self, id: &str) -> Vec<(usize, String, Arc<KeymapBindings>)> {
        let extensions = self.keymap_extensions.snapshot();
        let mut ext: Vec<(usize, String, Arc<KeymapBindings>)> = extensions
            .iter()
            .enumerate()
            .filter(|(_, e)| e.item().keymap == id)
            .map(|(i, e)| (i, e.id().to_string(), e.item().clone()))
            .collect();
        let craft = self.craft_id();
        ext.cold_sort_by_key(|(i, _, k)| (k.workspace.as_deref() != Some(craft), *i));
        ext
    }

    /// [`Self::extended_keymap`], recording chords two modules bind.
    fn extended_keymap_logged(&mut self, id: &str) -> Keymap {
        let mut base = self
            .keymaps
            .get(id)
            .map(|k| (*k).clone())
            .unwrap_or_default();
        let ext = self.keymap_extensions_for(id);
        self.keymap_conflicts.clear();
        let mut claimed: Vec<(&Chord, Option<&str>, &str)> = Vec::new();
        for (_, owner, k) in &ext {
            for b in &k.bindings {
                if let Some((_, _, first)) = claimed
                    .iter()
                    .find(|(c, w, o)| **c == b.chord && *w == b.when.as_deref() && o != owner)
                {
                    let m = format!(
                        "shortcut {} ({}) of `{owner}` conflicts with `{first}`; `{first}` wins",
                        b.chord,
                        b.when.as_deref().unwrap_or("global")
                    );
                    tracing::warn!("{m}");
                    self.keymap_conflicts.push(m);
                } else {
                    claimed.push((&b.chord, b.when.as_deref(), owner.as_str()));
                }
            }
        }
        for (_, _, k) in &ext {
            base.bindings.extend(k.bindings.iter().cloned());
        }
        #[cfg(target_os = "macos")]
        self.apply_system_shortcuts(&mut base);
        base
    }

    // ---- frame ---------------------------------------------------------------------

    /// Draw the workbench into `ui` (the whole window) and return the invocations
    /// collected this frame. `status` draws the contents of the bottom status strip.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        cx: &WorkbenchContext<'_>,
        status: impl FnOnce(&mut Ui),
    ) -> Vec<Invocation> {
        self.refresh_registries();
        self.publish_face();
        crate::a11y::install(ui.ctx());
        crate::theme::sync_contrast(ui);
        crate::theme::sync_skin(ui);
        ime_undo_before(ui.ctx());
        // A modal dialog (the welcome / role picker, an external window such as
        // Preferences, a module dialog) owns the keyboard: no shortcuts and no
        // panel keys reach the project behind it.
        let modal = self.modal_open(cx.resources) || crate::color_picker::open_last_pass(ui.ctx());
        crate::panel::set_modal_open(ui.ctx(), modal);
        if let Some(suite) = cx.resources.get::<suite::Suite>() {
            let id = PanelId::new("composition");
            let mut viewport = PanelContext::new(
                &id,
                "",
                cx.stage,
                cx.author,
                cx.resources,
                &mut self.requests,
            );
            (suite.viewport)(ui.ctx(), &mut viewport, &self.active, modal);
        }
        if !modal {
            self.suite_keys(ui.ctx(), cx.stage);
        }
        if !modal && !self.chooser_open() {
            let hits = self.collect_shortcuts(ui.ctx(), cx.resources, None);
            self.requests.invocations.extend(hits);
        }

        let full = ui.max_rect();
        let chrome = self.suite.as_ref().map(|_| suite::mark(ui));
        let leo = self.suite.is_some() && self.suite_index() == 4;
        ui.painter().rect_filled(
            full,
            0.0,
            if leo {
                suite::leonardo::EDGE
            } else {
                color::APP_BG
            },
        );
        let caption = self
            .suite
            .is_some()
            .then(|| self.caption(ui, cx.title, modal))
            .flatten();
        let inline = self.suite.is_some()
            && caption.is_none()
            && cfg!(target_os = "macos")
            && matches!(self.suite_index(), 1 | 3);
        if !leo && !inline && caption.is_none() {
            titlebar::show(ui, cx.title, cx.dirty);
        }

        // Toolbar strip: tools on the left, workspaces on the right.
        // AE 26: the toolbar right under the title bar's line, 40 pt, then a
        // 2 pt black gap above the panels.
        let blender_face = self.active == "blender";
        let toolbar_h = if inline {
            if self.suite_index() == 1 { 35. } else { 23. }
        } else if blender_face {
            (32.0 - titlebar::height()).max(0.)
        } else {
            metrics::TOOLBAR_H
        };
        let toolbar_gap = if blender_face || leo || inline {
            0.0
        } else {
            metrics::TOOLBAR_GAP
        };
        let top = caption.map_or_else(
            || {
                full.top()
                    + if leo || inline {
                        0.
                    } else {
                        titlebar::height()
                    }
            },
            |r| r.bottom(),
        );
        let toolbar =
            Rect::from_min_max(pos2(full.left(), top), pos2(full.right(), top + toolbar_h));
        let toolbar = if leo {
            Rect::from_min_size(
                pos2(full.left(), top),
                vec2(full.width(), suite::leonardo::TOP_H),
            )
        } else {
            toolbar
        };
        ui.painter().rect_filled(toolbar, 0.0, color::PANEL);
        if leo {
            let name = if caption.is_some() {
                cx.title.split_once(" - ").map_or(cx.title, |(_, doc)| doc)
            } else {
                cx.title
            };
            self.leo_bar(ui, toolbar, name, cx.dirty, caption.is_some());
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("suite.workspace"), self.active.clone()));
        } else if self.suite.is_some() {
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("suite.workspace"), self.active.clone()));
            // The Blender face paints one bar over the title and this strip.
            if !blender_face {
                let mut strip = toolbar;
                if inline {
                    // The title, application controls and document path share one row.
                    strip.min.x += 64.;
                    let controls = Rect::from_min_size(
                        pos2(toolbar.left(), toolbar.center().y - 18.),
                        vec2(64., 36.),
                    );
                    titlebar::page_controls(ui, controls, cx.dirty);
                }
                let center = self.suite_bar(ui, cx.stage, strip, caption.is_some());
                if inline && center.width() > 200. {
                    let handle = ui.interact(
                        center,
                        ui.id().with("suite.drag.title"),
                        egui::Sense::click_and_drag(),
                    );
                    if handle.drag_started_by(egui::PointerButton::Primary) {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    } else if crate::clicks::double_clicked(&handle) {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(
                            !ui.input(|i| i.viewport().maximized.unwrap_or(false)),
                        ));
                    }
                    ui.painter().with_clip_rect(center).text(
                        pos2(toolbar.center().x, center.center().y),
                        egui::Align2::CENTER_CENTER,
                        cx.title,
                        egui::FontId::proportional(12.),
                        color::TEXT_STRONG,
                    );
                }
                if !inline && center.width() > 90. {
                    let key = self.keymap_id();
                    if let Some(tb) = self.toolbars.get(&key) {
                        self.module_toolbar(ui, cx, &*tb, &key, center, center.right());
                    } else if key == "ae" {
                        self.tools(ui, center, center.right());
                    }
                }
            }
        } else {
            let bar_w = WORKSPACE_BAR_W.min(toolbar.width() * 0.5);
            let ws_rect =
                Rect::from_min_max(pos2(full.right() - bar_w, toolbar.top()), toolbar.max);
            ui.painter().vline(
                ws_rect.left() - 0.5,
                toolbar.y_range(),
                egui::Stroke::new(1.0, color::APP_BG),
            );
            let mut tools_right = ws_rect.left();
            if let Some(badge) = cx.resources.get::<Arc<dyn ToolbarBadge>>().cloned() {
                let area = Rect::from_min_max(
                    pos2(toolbar.center().x, toolbar.top()),
                    pos2(ws_rect.left() - 8.0, toolbar.bottom()),
                );
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(area)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                );
                if let Some(inv) = badge.ui(&mut child, cx.resources, cx.stage) {
                    self.requests.invocations.push(inv);
                }
                if child.min_rect().width() > 0.0 {
                    tools_right = child.min_rect().left() - 8.0;
                }
            }
            let keymap_id = self.keymap_id();
            if let Some(tb) = self.toolbars.get(&keymap_id) {
                self.module_toolbar(ui, cx, &*tb, &keymap_id, toolbar, tools_right);
            } else if keymap_id == "ae" {
                self.tools(ui, toolbar, tools_right);
            }
            self.workspace_bar(ui, ws_rect);
        }

        if let Some(suite) = cx.resources.get::<suite::Suite>() {
            let controls = if let Some(row) = caption {
                row
            } else if blender_face {
                let bar = Rect::from_min_max(full.min, toolbar.max);
                let right = Rect::from_min_max(pos2(bar.right() - 104., bar.top()), bar.max);
                ui.painter()
                    .rect_filled(right, 0., egui::Color32::from_gray(24));
                self.layout_controls(ui, bar);
                bar
            } else {
                toolbar
            };
            self.face_control(ui, controls, suite.reduce_motion);
        }
        // AE has no status strip: the panels reach the window's bottom edge.
        // The status line (GPU, frame time) is drawn only while
        // STATUS_H is non-zero.
        // The Blender face keeps a thin status strip; the AE faces still have none.
        let pages = self.suite.as_ref().map(|_| suite::mark(ui));
        let status_h = if blender_face { 22.0 } else { STATUS_H };
        let status_rect = Rect::from_min_max(pos2(full.left(), full.bottom() - status_h), full.max);
        if blender_face {
            ui.painter().rect_filled(status_rect, 0.0, color::APP_BG);
        }
        if !blender_face && STATUS_H > 0.0 {
            ui.painter().rect_filled(status_rect, 0.0, color::PANEL);
            let mut status_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(status_rect.shrink2(vec2(8.0, 0.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            status(&mut status_ui);
        } else {
            // Without a strip, what the host shows (a notice) floats at the
            // lower left above the panels.
            egui::Area::new(egui::Id::new("bae-status-notice"))
                .order(egui::Order::Foreground)
                .interactable(self.notice_clickable)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(pos2(full.left() + 8.0, full.bottom() - 28.0 - status_h))
                .show(ui.ctx(), status);
        }

        let mut bottom = status_rect.top();
        if leo {
            bottom -= suite::leonardo::BOTTOM_H;
            self.leo_pages(
                ui,
                Rect::from_min_max(pos2(full.left(), bottom), status_rect.right_top()),
            );
        }
        // Dock.
        let dock_rect = Rect::from_min_max(
            pos2(full.left() + 1.0, toolbar.bottom() + toolbar_gap),
            // AE leaves a 1 pt black edge under the panels.
            pos2(full.right() - 1.0, bottom - 1.0),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(dock_rect));
        if leo {
            let style = child.style_mut();
            style.visuals.panel_fill = suite::leonardo::PANEL;
            style.visuals.widgets.inactive.bg_fill = suite::leonardo::DARK;
            style.visuals.widgets.inactive.weak_bg_fill = suite::leonardo::DARK;
            style.visuals.selection.bg_fill = suite::leonardo::BAR;
            style.visuals.selection.stroke.color = egui::Color32::WHITE;
            style.spacing.item_spacing = vec2(4., 3.);
        }
        let kinds = self.kinds.snapshot();
        let focused = self.dock.focused_panel().cloned();
        let show_coachmarks = cx
            .resources
            .get::<Arc<bae_prefs::PrefsStore>>()
            .is_some_and(|p| p.current().bool("appearance.show_coachmarks"))
            && !self.modal_open(cx.resources);
        let mut host = Host {
            dismissed_coachmarks: show_coachmarks.then_some(&mut self.state.dismissed_coachmarks),
            save_requested: &mut self.save_requested,
            panels: &mut self.panels,
            kinds: &kinds,
            saved: &mut self.state.panels,
            cx,
            requests: &mut self.requests,
            focused,
        };
        let files = if self.suite.is_some() && !modal {
            suite::transfer::take(ui.ctx())
        } else {
            Vec::new()
        };
        if let (Some(nav), Some(start), Some(pages)) = (&self.suite, chrome, pages) {
            nav.prepare(
                ui,
                self.dock.suite_paint.get_or_insert_default(),
                start,
                pages,
                dock_rect.with_min_y(toolbar.bottom()),
            );
        }
        self.dock.blend_chrome = blender_face;
        self.dock.show(&mut child, &mut host);
        if self.suite.is_some() && !modal {
            self.dropped(ui.ctx(), cx, files);
        }
        if let (Some(nav), Some(frames)) = (&mut self.suite, &self.dock.suite_paint) {
            nav.animate(
                ui,
                full,
                &self.active,
                frames,
                cx.resources
                    .get::<suite::Suite>()
                    .is_some_and(|s| s.reduce_motion),
            );
        }
        if caption.is_some() && !modal {
            suite::caption::edges(ui);
        }
        self.apply_panel_requests(cx);
        self.module_dialogs(ui.ctx(), cx);
        self.shortcut_window(ui.ctx());
        self.workspace_dialogs(ui.ctx());
        ime_follows_caret(ui.ctx());
        ime_undo_after(ui.ctx());
        self.focus_before = KeyFocus::of(ui.ctx());
        std::mem::take(&mut self.requests.invocations)
    }

    /// Draw an existing panel across the window without changing the dock.
    /// The ordinary shortcuts still reach the workbench during presentation.
    pub fn present_panel(
        &mut self,
        ui: &mut Ui,
        cx: &WorkbenchContext<'_>,
        panel: PanelId,
    ) -> Vec<Invocation> {
        if !self.modal_open(cx.resources) {
            let hits = self.collect_shortcuts(ui.ctx(), cx.resources, None);
            self.requests.invocations.extend(hits);
        }
        let kinds = self.kinds.snapshot();
        let mut host = Host {
            dismissed_coachmarks: None,
            save_requested: &mut self.save_requested,
            panels: &mut self.panels,
            kinds: &kinds,
            saved: &mut self.state.panels,
            cx,
            requests: &mut self.requests,
            focused: Some(panel.clone()),
        };
        host.ui(ui, &panel);
        self.apply_panel_requests(cx);
        self.module_dialogs(ui.ctx(), cx);
        std::mem::take(&mut self.requests.invocations)
    }

    /// A module's toolbar (tools and tool options) left of the workspace bar.
    fn module_toolbar(
        &mut self,
        ui: &mut Ui,
        cx: &WorkbenchContext<'_>,
        tb: &dyn Toolbar,
        keymap_id: &str,
        toolbar: Rect,
        right: f32,
    ) {
        if !self.toolbars_loaded.iter().any(|k| k == keymap_id) {
            if let Some(state) = self.state.panels.get(&crate::toolbar::state_key(keymap_id)) {
                tb.load_state(state);
            }
            self.toolbars_loaded.push(keymap_id.to_owned());
        }
        // AE 26: a grip at the far left, the first tool centered 24 pt in.
        let grip_x = toolbar.left() + 6.0;
        let mut y = toolbar.top() + 12.0;
        while y < toolbar.bottom() - 12.0 {
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(grip_x, y), vec2(1.0, 1.0)),
                0.0,
                color::DIVIDER,
            );
            y += 2.0;
        }
        let area = Rect::from_min_max(
            toolbar.min + vec2(12.0, 4.0),
            pos2(right - 8.0, toolbar.bottom() - 4.0),
        );
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(area)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        row.set_clip_rect(area);
        let id = PanelId::new("toolbar");
        let mut pcx = PanelContext::new(
            &id,
            "",
            cx.stage,
            cx.author,
            cx.resources,
            &mut self.requests,
        );
        tb.ui(&mut row, &mut pcx, &self.keymap);
    }

    fn tools(&mut self, ui: &mut Ui, toolbar: Rect, right: f32) {
        let area = Rect::from_min_max(
            toolbar.min + vec2(20.0, 8.0),
            pos2(right - 8.0, toolbar.bottom() - 8.0),
        );
        let mut tools = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(area)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        tools.set_clip_rect(area);
        for (i, (icon, name)) in AE_TOOLS.into_iter().enumerate() {
            let selected = i == self.tool;
            // One tool is active at a time: radio buttons.
            let resp = icons::tool_button(&mut tools, icon, 24.0, selected).labeled_toggle(
                egui::WidgetType::RadioButton,
                tr(name),
                selected,
            );
            if resp.clicked() && i > 0 {
                self.tool = i;
            }
        }
    }

    fn workspace_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let visible: Vec<&(String, Arc<WorkspacePreset>)> = self
            .workspaces
            .iter()
            .filter(|(id, _)| !self.state.hidden.contains(id) || *id == self.active)
            .collect();
        let names: Vec<&str> = visible.iter().map(|(_, p)| p.title.as_str()).collect();
        let active = visible
            .iter()
            .position(|(id, _)| *id == self.active)
            .unwrap_or(0);
        let Some(event) = widgets::workspace_bar(ui, rect, &names, active) else {
            return;
        };
        let inv = match event {
            widgets::WorkspaceEvent::Switch(i) => match visible.get(i) {
                Some((id, _)) => {
                    Invocation::with_params(ids::SWITCH_WORKSPACE, serde_json::json!({ "id": id }))
                }
                None => return,
            },
            widgets::WorkspaceEvent::Reset => Invocation::new(ids::RESET_WORKSPACE),
            widgets::WorkspaceEvent::Save => Invocation::new(ids::SAVE_WORKSPACE),
            widgets::WorkspaceEvent::Edit => Invocation::new(ids::EDIT_WORKSPACES),
        };
        self.requests.invocations.push(inv);
    }

    /// The shortcuts pressed whose command `takes`, over a page that covers the
    /// panels: the others stay events and do nothing.
    pub fn shortcuts_over_a_page(
        &mut self,
        ctx: &Context,
        resources: &Resources,
        takes: &dyn Fn(&str) -> bool,
    ) -> Vec<Invocation> {
        self.collect_shortcuts(ctx, resources, Some(takes))
    }

    /// Turn key presses (and copy/cut/paste) into invocations through the keymap,
    /// consuming the events they trigger. Keys the focused widget uses stay with
    /// it ([`KeyFocus`]); with nothing focused every bound key is a shortcut.
    /// `only`: the commands to look for.
    fn collect_shortcuts(
        &mut self,
        ctx: &Context,
        resources: &Resources,
        only: Option<&dyn Fn(&str) -> bool>,
    ) -> Vec<Invocation> {
        let focus = KeyFocus::of(ctx);
        let typing = focus == KeyFocus::Text;
        // An open menu or popup closes on Esc before Esc is a shortcut; so
        // does a field or widget that had the focus (egui let go of it as this
        // frame began).
        let popup = egui::Popup::is_any_open(ctx);
        let esc_focus = self.focus_before;
        let hosts = self.dialog_hosts.snapshot();
        let esc_taken = || hosts.iter().any(|h| h.item().takes_escape(resources));
        // A panel can be in a narrower scope than its kind (a viewer editing
        // text): its own bindings win even over keys the text field keeps.
        let own_scope = self
            .dock
            .focused_panel()
            .and_then(|p| self.panels.get(p))
            .and_then(|panel| panel.key_scope());
        let focused = own_scope
            .map(str::to_owned)
            .or_else(|| self.dock.focused_panel().map(|p| p.kind().to_owned()));
        let own =
            |b: &crate::keymap::Binding| own_scope.is_some() && b.when.as_deref() == own_scope;
        let tool_scopes = self
            .dock
            .focused_panel()
            .and_then(|p| self.panels.get(p))
            .map_or(&[][..], |panel| panel.tool_scopes(resources));
        let keymap = &self.keymap;
        // A tool's scope first (its own bindings only), then the panel's.
        let lookup = |key: Key, physical: Option<Key>, mods: egui::Modifiers| {
            tool_scopes
                .iter()
                .find_map(|scope| {
                    keymap
                        .match_event(key, physical, mods, Some(scope))
                        .filter(|b| b.when.as_deref() == Some(*scope))
                })
                .or_else(|| keymap.match_event(key, physical, mods, focused.as_deref()))
                .filter(|b| only.is_none_or(|takes| takes(&b.invocation().id)))
        };
        // Windows' Shift+Delete and Shift+Insert, where they are something else here (Ripple
        // Delete): egui-winit makes Cut and Paste of them.
        let other = |event: &Event, mods: egui::Modifiers| {
            let key = crate::keymap::clipboard_key(event, mods);
            let key = key.filter(|key| matches!(key, Key::Delete | Key::Insert))?;
            lookup(key, Some(key), mods)
        };
        let mut hits = Vec::new();
        let mut captured_tab = false;
        let held = ctx.input_mut(|input| {
            // egui-winit turns every Cmd/Ctrl+C / X / V into Copy / Cut / Paste,
            // with Shift or Alt held too (and sends no key event): those chords
            // are other shortcuts (Ctrl+Shift+C Pre-compose, Ctrl+Alt+Shift+C New
            // Camera, Ctrl+Shift+X Trim Comp to Work Area …), #220.
            // The modifiers as of each event: fast input brings modifiers down,
            // the key and modifiers up in one frame (#279).
            let mut mods = self.held;
            // A Windows AltGr press can arrive as Ctrl+Alt followed by the
            // character it produced. Look ahead before dispatching the key.
            let has_text = cfg!(windows)
                && typing
                && input
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::Text(s) if !s.is_empty()));
            input.events.retain(|event| match event {
                Event::ModifiersChanged(m) => {
                    mods = *m;
                    true
                }
                Event::Copy | Event::Cut | Event::Paste(_)
                    if mods.command && (mods.shift || mods.alt) =>
                {
                    let key = crate::keymap::clipboard_key(event, mods);
                    match key.and_then(|key| lookup(key, Some(key), mods)) {
                        Some(binding) if !typing || own(binding) => {
                            hits.push(binding.invocation());
                            false
                        }
                        _ => true,
                    }
                }
                Event::Cut | Event::Paste(_) if !typing && other(event, mods).is_some() => {
                    hits.extend(other(event, mods).map(|b| b.invocation()));
                    false
                }
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    modifiers,
                    repeat,
                } => {
                    let Some(binding) = lookup(*key, *physical_key, *modifiers) else {
                        return true;
                    };
                    let esc = *key == Key::Escape && modifiers.is_none();
                    if (focus.reserves(&binding.chord, has_text) && !own(binding))
                        || (esc
                            && (popup || esc_focus.reserves(&binding.chord, false) || esc_taken()))
                    {
                        return true;
                    }
                    if *key == Key::Tab && modifiers.is_none() {
                        captured_tab = true;
                        if *repeat {
                            return false;
                        }
                    }
                    hits.push(binding.invocation());
                    false
                }
                Event::Copy | Event::Cut if !typing && only.is_none() => {
                    let id = if matches!(event, Event::Copy) {
                        "edit.copy"
                    } else {
                        "edit.cut"
                    };
                    hits.push(Invocation::new(id));
                    false
                }
                Event::Paste(text) if !typing && only.is_none() => {
                    hits.push(Invocation::with_params(
                        "edit.paste",
                        serde_json::json!({ "text": text }),
                    ));
                    false
                }
                _ => true,
            });
            mods
        });
        if captured_tab {
            // egui scheduled traversal from RawInput before we consumed the shortcut.
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }
        self.held = held;
        hits
    }

    fn apply_panel_requests(&mut self, cx: &WorkbenchContext<'_>) {
        for id in std::mem::take(&mut self.requests.close) {
            self.close_panel(&id, cx);
        }
        for id in std::mem::take(&mut self.requests.open) {
            self.open_panel(id);
        }
        for (id, beside) in std::mem::take(&mut self.requests.split) {
            self.dock
                .open_near(id.clone(), std::slice::from_ref(&beside));
            if let Some(frame) = self.dock.frame_of(&beside) {
                self.dock
                    .move_panel(&id, frame, crate::dock::DropZone::Right, None);
            }
            self.dock.focus_panel(&id);
        }
        for (id, [dx, dy]) in std::mem::take(&mut self.requests.grow) {
            self.dock.grow_floating(&id, egui::vec2(dx, dy));
        }
    }

    /// Open (or bring to front) a panel: back where it was, else where the
    /// active workspace puts it, else in AE's group for its kind.
    pub fn open_panel(&mut self, id: PanelId) {
        let near = self.home_of(&id);
        self.dock.open_near(id.clone(), &near);
        self.dock.focus_panel(&id);
    }

    /// Panels whose frame a closed panel `id` opens into (in order): the tabs
    /// beside it in the active workspace's layout, then AE's usual group for
    /// its kind (the Render Queue with the Timeline, viewers with the
    /// Composition viewer, small panels in the stack at the right).
    /// Whether the active workspace places `id`.
    fn in_workspace(&self, id: &PanelId) -> bool {
        self.workspaces
            .iter()
            .find(|(w, _)| *w == self.active)
            .is_some_and(|(_, preset)| preset.layout.frames().iter().any(|f| f.tabs.contains(id)))
    }

    fn home_of(&self, id: &PanelId) -> Vec<PanelId> {
        let mut near: Vec<PanelId> = Vec::new();
        if let Some((_, preset)) = self.workspaces.iter().find(|(w, _)| *w == self.active)
            && let Some(f) = preset.layout.frames().iter().find(|f| f.tabs.contains(id))
        {
            near.extend(f.tabs.iter().filter(|t| *t != id).cloned());
        }
        if let Some(kind) = self.kinds.snapshot().get(id.kind()) {
            near.extend(kind.beside.iter().map(|k| PanelId::new(*k)));
        }
        let preset = self.workspaces.iter().find(|(w, _)| *w == self.active);
        near.extend(preset.and_then(|(_, preset)| preset.beside.clone()));
        // AE 26's Default workspace reopens these there (its frames' ReanimTabs).
        let group: &[&str] = match id.kind() {
            "render_queue" => &["timeline"],
            "flowchart" | "media_browser" | "metadata" | "footage" | "layer" | "lumetri_scopes"
            | "essential_graphics" => &["composition"],
            "project" | "effect_controls" => &["project", "effect_controls"],
            "composition" | "timeline" => &[],
            _ => &[
                "effects",
                "properties",
                "align",
                "audio",
                "info",
                "preview",
                "character",
            ],
        };
        near.extend(group.iter().map(|k| PanelId::new(*k)));
        near
    }

    /// Close a panel, letting it save its view state first.
    pub fn close_panel(&mut self, id: &PanelId, cx: &WorkbenchContext<'_>) {
        self.dock.close(id);
        if let Some(mut panel) = self.panels.remove(id) {
            if let Some(state) = panel.save_state() {
                self.state.panels.insert(id.0.clone(), state);
            }
            let kinds = self.kinds.snapshot();
            let title = kinds.get(id.kind()).map_or("", |k| k.title.as_str());
            let mut pcx = PanelContext::new(
                id,
                title,
                cx.stage,
                cx.author,
                cx.resources,
                &mut self.requests,
            );
            panel.on_close(&mut pcx);
        }
    }

    /// Run `inv` if the focused panel or the workbench handles it. Returns `false`
    /// when the shell should handle it (undo/redo, application, model commands).
    pub fn handle(&mut self, inv: &Invocation, cx: &WorkbenchContext<'_>) -> bool {
        if self.suite.is_some() && inv.id == "suite.enter" {
            self.enter(inv, cx.stage);
            return true;
        }
        if let Some(id) = self.dock.focused_panel().cloned()
            && let Some(panel) = self.panels.get_mut(&id)
        {
            let kinds = self.kinds.snapshot();
            let title = kinds.get(id.kind()).map_or("", |k| k.title.as_str());
            let mut pcx = PanelContext::new(
                &id,
                title,
                cx.stage,
                cx.author,
                cx.resources,
                &mut self.requests,
            );
            pcx.focused = true;
            if panel.on_action(inv, &mut pcx) {
                self.apply_panel_requests(cx);
                return true;
            }
        }
        // Module handlers (menus and shortcuts work whichever panel has focus).
        let focused = self
            .dock
            .focused_panel()
            .cloned()
            .unwrap_or_else(|| PanelId::new("workbench"));
        for h in self.ordered_handlers() {
            if !h.actions().contains(&inv.id) {
                continue;
            }
            let mut pcx = PanelContext::new(
                &focused,
                "",
                cx.stage,
                cx.author,
                cx.resources,
                &mut self.requests,
            );
            if h.handle(inv, &mut pcx) {
                self.apply_panel_requests(cx);
                return true;
            }
        }
        match inv.id.as_str() {
            ids::SWITCH_WORKSPACE => {
                if let Some(id) = inv.id_param() {
                    self.switch_workspace(id);
                } else if let Some(i) = inv.params.get("index").and_then(|v| v.as_u64())
                    && let Some((id, _)) = self.workspaces.get(i as usize).cloned()
                {
                    self.switch_workspace(&id);
                }
                true
            }
            ids::SHOW => {
                let path = inv.params.get("path").and_then(|v| v.as_str());
                let time = inv.params.get("time").and_then(|v| v.as_i64());
                path.and_then(|p| p.parse().ok())
                    .is_some_and(|p| self.show(cx.stage, &p, time.map(bae_model::Time)))
            }
            ids::RESET_WORKSPACE => {
                self.reset_workspace();
                true
            }
            ids::SAVE_WORKSPACE => {
                self.save_workspace();
                true
            }
            ids::OPEN_PANEL => {
                if let Some(id) = inv.id_param().map(PanelId::new) {
                    // AE: a panel shortcut closes the panel if it is already in front.
                    let toggle = inv.params.get("toggle").and_then(|v| v.as_bool()) == Some(true);
                    let in_front = self
                        .dock
                        .frame_of(&id)
                        .and_then(|f| self.dock.frame(f))
                        .and_then(|f| f.active_panel())
                        == Some(&id);
                    // A panel that opens floating the first time (`float`:
                    // its content size), unless the workspace places it.
                    let float = inv
                        .params
                        .get("float")
                        .and_then(|v| serde_json::from_value::<[f32; 2]>(v.clone()).ok());
                    if toggle && in_front {
                        self.close_panel(&id, cx);
                    } else if let Some([w, h]) = float
                        && !self.in_workspace(&id)
                    {
                        self.dock.open_floating(id.clone(), egui::vec2(w, h));
                        self.dock.focus_panel(&id);
                    } else {
                        self.open_panel(id);
                    }
                }
                true
            }
            ids::CLOSE_PANEL => {
                if let Some(id) = self.dock.focused_panel().cloned() {
                    self.close_panel(&id, cx);
                }
                true
            }
            ids::MAXIMIZE_FRAME => {
                self.dock.toggle_maximize(None);
                true
            }
            ids::NEXT_TAB | ids::PREVIOUS_TAB => {
                self.dock
                    .cycle_tab(if inv.id == ids::NEXT_TAB { 1 } else { -1 });
                true
            }
            ids::CLOSE_SAME_KIND => {
                if let Some(focused) = self.dock.focused_panel().cloned() {
                    let same: Vec<PanelId> = self
                        .dock
                        .frame_ids()
                        .into_iter()
                        .filter_map(|f| self.dock.frame(f))
                        .flat_map(|f| f.tabs.clone())
                        .filter(|p| p.kind() == focused.kind())
                        .collect();
                    for p in same {
                        self.close_panel(&p, cx);
                    }
                }
                true
            }
            ids::EDIT_WORKSPACES => {
                self.dialogs.edit_open = true;
                true
            }
            ids::NEW_WORKSPACE => {
                if let Some(title) = inv.params.get("title").and_then(|v| v.as_str()) {
                    self.save_as_new_workspace(title);
                } else {
                    self.dialogs.start_naming();
                }
                true
            }
            ids::ASSIGN_WORKSPACE_SHORTCUT => {
                if let Some(key) = inv.params["slot"]
                    .as_u64()
                    .and_then(|slot| usize::try_from(slot).ok())
                    .and_then(|slot| crate::presets::WORKSPACE_KEYS.get(slot))
                {
                    let id = self.keymap_id();
                    let mut overrides = self.keymap_overrides(&id);
                    overrides.bind(
                        crate::keymap::Binding::new(key, ids::SWITCH_WORKSPACE)
                            .params(serde_json::json!({"id":self.active})),
                    );
                    self.set_keymap_overrides(&id, overrides);
                    self.save_requested = true;
                }
                true
            }
            ids::KEYBOARD_SHORTCUTS => {
                self.open_shortcut_editor();
                true
            }
            _ => false,
        }
    }
}

/// The undo history of the focused text field while an input method composes
/// (#222): egui's `TextEdit` records undo points of the composition text
/// (pinyin `w'q'g't` that was never entered), so Cmd/Ctrl+Z could bring it
/// back. [`ime_undo_before`] keeps the history from before the composition,
/// [`ime_undo_after`] puts it back after every frame of the composition, so
/// undo only returns to text that was really entered. Every text field of the
/// workbench (search, rename, dialog names) gets this.
#[derive(Clone)]
struct ImeUndoGuard {
    field: egui::Id,
    undoer: egui::util::undoer::Undoer<(egui::text::CCursorRange, String)>,
}

fn ime_guard_id() -> egui::Id {
    egui::Id::new("bae.ime_undo_guard")
}

/// Whether this frame's input carries composition text (a non-empty preedit),
/// and whether it ends a composition (commit, or an empty preedit).
fn ime_events(ctx: &Context) -> (bool, bool) {
    ctx.input(|i| {
        let mut composing = false;
        let mut ends = false;
        for e in &i.events {
            if let Event::Ime(ime) = e {
                match ime {
                    egui::ImeEvent::Preedit { text, .. } if !text.is_empty() => composing = true,
                    egui::ImeEvent::Preedit { .. } | egui::ImeEvent::Commit(_) => ends = true,
                    _ => {}
                }
            }
        }
        (composing, ends)
    })
}

/// Before the panels draw: when a composition starts in the focused text field,
/// remember its undo history.
fn ime_undo_before(ctx: &Context) {
    let (composing, _) = ime_events(ctx);
    let guarded = ctx.data(|d| d.get_temp::<ImeUndoGuard>(ime_guard_id()).is_some());
    if !composing || guarded {
        return;
    }
    let Some(field) = ctx.memory(|m| m.focused()) else {
        return;
    };
    if let Some(state) = egui::TextEdit::load_state(ctx, field) {
        let guard = ImeUndoGuard {
            field,
            undoer: state.undoer(),
        };
        ctx.data_mut(|d| d.insert_temp(ime_guard_id(), guard));
    }
}

/// After the panels drew: while composing (and on the frame that commits), put
/// the remembered history back, dropping the undo points of composition text.
fn ime_undo_after(ctx: &Context) {
    let Some(guard) = ctx.data(|d| d.get_temp::<ImeUndoGuard>(ime_guard_id())) else {
        return;
    };
    let (_, ends) = ime_events(ctx);
    if let Some(mut state) = egui::TextEdit::load_state(ctx, guard.field) {
        state.set_undoer(guard.undoer.clone());
        state.store(ctx, guard.field);
    }
    let left = ctx.memory(|m| m.focused()) != Some(guard.field);
    if ends || left {
        ctx.data_mut(|d| d.remove::<ImeUndoGuard>(ime_guard_id()));
    }
}

/// Anchor the IME candidate window at the text caret instead of the whole text
/// field. egui-winit passes `IMEOutput::rect` to `Window::set_ime_cursor_area`, so
/// with the field's rect the pinyin candidates open at the field's left edge; AE
/// (and native macOS / Windows text fields) open them under the caret.
pub fn ime_follows_caret(ctx: &Context) {
    ctx.output_mut(|o| {
        if let Some(ime) = &mut o.ime {
            ime.rect = ime.cursor_rect;
        }
    });
}

/// Chords a focused text field needs: plain typing, editing and navigation keys,
/// and the standard text-editing commands.
/// What has keyboard focus, for routing keys: the focused widget gets the keys
/// it uses, everything else stays a shortcut (AE: Space plays unless a text
/// field or a focused button wants it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyFocus {
    /// Nothing: every bound key is a shortcut.
    None,
    /// A text field: typing, caret movement, Enter and text commands.
    Text,
    /// A button, checkbox, combo box, slider …: activation and navigation.
    Widget,
}

impl KeyFocus {
    fn of(ctx: &Context) -> Self {
        if ctx.text_edit_focused() {
            KeyFocus::Text
        } else if ctx.memory(|m| m.focused().is_some()) {
            KeyFocus::Widget
        } else {
            KeyFocus::None
        }
    }

    /// The focused widget gets this chord instead of the keymap.
    fn reserves(self, chord: &Chord, has_text: bool) -> bool {
        match self {
            KeyFocus::None => false,
            KeyFocus::Text => reserved_while_typing(chord, has_text),
            KeyFocus::Widget => reserved_by_focused_widget(chord),
        }
    }
}

/// Keys egui widgets use while focused: Space / Enter (either Enter key) press
/// buttons and toggle checkboxes, Shift+Tab moves focus, arrows change
/// sliders and drag values, Esc leaves.
fn reserved_by_focused_widget(chord: &Chord) -> bool {
    use Key::*;
    !chord.command
        && !chord.alt
        && !chord.mac_ctrl
        && (chord.key == crate::keymap::PAD_ENTER
            || (chord.key == Tab && chord.shift)
            || matches!(
                chord.key,
                Space | Enter | Escape | ArrowLeft | ArrowRight | ArrowUp | ArrowDown
            ))
}

fn reserved_while_typing(chord: &Chord, has_text: bool) -> bool {
    use Key::*;
    if chord.is_typing_key() || (has_text && chord.command && chord.alt) {
        return true;
    }
    let editing = matches!(
        chord.key,
        ArrowLeft
            | ArrowRight
            | ArrowUp
            | ArrowDown
            | Home
            | End
            | Backspace
            | Delete
            | Enter
            | Tab
            | Escape
    );
    let text_command = chord.command && !chord.alt && matches!(chord.key, Z | Y | A | C | V | X);
    editing || chord.key == crate::keymap::PAD_ENTER || text_command
}

/// Adapts registered panels to the dock.
struct Host<'a, 'c> {
    dismissed_coachmarks: Option<&'a mut BTreeSet<String>>,
    save_requested: &'a mut bool,
    panels: &'a mut HashMap<PanelId, Box<dyn Panel>>,
    kinds: &'a RegistrySnapshot<PanelKind>,
    saved: &'a mut BTreeMap<String, serde_json::Value>,
    cx: &'a WorkbenchContext<'c>,
    requests: &'a mut PanelRequests,
    focused: Option<PanelId>,
}

impl Host<'_, '_> {
    fn ensure(&mut self, id: &PanelId) {
        if self.panels.contains_key(id) {
            return;
        }
        let state = self.saved.remove(id.as_str());
        let panel: Box<dyn Panel> = match self.kinds.get(id.kind()) {
            Some(kind) => kind.create(&PanelSpawn {
                id,
                state: state.as_ref(),
                resources: self.cx.resources,
            }),
            None => Box::new(Missing(id.clone())),
        };
        self.panels.insert(id.clone(), panel);
    }

    /// Run `f` with the panel and a context for it.
    fn with_panel<R>(
        &mut self,
        id: &PanelId,
        f: impl FnOnce(&mut dyn Panel, &mut PanelContext<'_>) -> R,
    ) -> R {
        self.ensure(id);
        let title = self.kinds.get(id.kind()).map_or("", |k| k.title.as_str());
        let focused = self.focused.as_ref() == Some(id);
        let panel = self
            .panels
            .get_mut(id)
            .unwrap_or_else(|| unreachable!("panel instance was just created"));
        let mut cx = PanelContext::new(
            id,
            title,
            self.cx.stage,
            self.cx.author,
            self.cx.resources,
            self.requests,
        );
        cx.focused = focused;
        cx.focused_panel = self.focused.as_ref();
        f(panel.as_mut(), &mut cx)
    }
}

impl PanelHost for Host<'_, '_> {
    fn tab(&mut self, panel: &PanelId) -> TabInfo {
        if self.kinds.get(panel.kind()).is_none() {
            return TabInfo::new(panel.as_str());
        }
        let mut tab = self.with_panel(panel, |p, cx| p.tab(cx));
        if self.cx.resources.get::<suite::Suite>().is_some() {
            // Keep the side docks in logical points while the document grows.
            match panel.kind() {
                "canvas" | "ps.canvas" => tab.viewer = true,
                "ai.tools" | "ps.tools" => {
                    tab.bare = true;
                    tab.min_size.x = 41.;
                }
                "edit_tools" => tab.min_size.x = 54.,
                // The dock includes the normal tab strip in its minimum.
                "ps.options" => tab.min_size.y = 37.33 - metrics::TAB_BAR_H,
                _ => {}
            }
        }
        tab
    }

    fn document_tabs(&mut self, panel: &PanelId) -> Vec<DocumentTab> {
        self.with_panel(panel, |p, cx| p.document_tabs(cx))
    }

    fn document_tab_action(&mut self, panel: &PanelId, key: &str, action: DocumentTabAction) {
        self.with_panel(panel, |p, cx| p.document_tab_action(key, action, cx));
    }

    fn ui(&mut self, ui: &mut Ui, panel: &PanelId) {
        let anchor = ui.max_rect().left_top() + vec2(8.0, 8.0);
        // A project that may only be read: the values and switches of the
        // panels that change it are disabled (one switch, `read_only`).
        let locked = self
            .kinds
            .get(panel.kind())
            .is_some_and(|k| k.edits_project)
            && crate::ProjectReadOnly::of(self.cx.resources);
        #[cfg(feature = "profile-panels")]
        let start = std::time::Instant::now();
        crate::read_only::with_locked(ui, locked, |ui| {
            self.with_panel(panel, |p, cx| p.ui(ui, cx));
        });
        #[cfg(feature = "profile-panels")]
        if let Some(probe) = self
            .cx
            .resources
            .get::<std::sync::mpsc::Sender<(String, std::time::Duration)>>()
        {
            let _ = probe.send((panel.kind().to_owned(), start.elapsed()));
        }
        if crate::read_only::take_refused(ui) {
            self.with_panel(panel, |_, cx| cx.notice(tr(crate::read_only::READ_ONLY)));
        }
        let Some(dismissed) = self.dismissed_coachmarks.as_deref_mut() else {
            return;
        };
        if self.focused.as_ref() != Some(panel) || dismissed.contains(panel.kind()) {
            return;
        }
        let tip = match panel.kind() {
            "project" => "Drop files here to import footage.",
            "composition" => "Hold Space and drag to pan the composition.",
            "timeline" => "Drag the time indicator to preview a frame.",
            _ => return,
        };
        egui::Area::new(egui::Id::new(("panel-coachmark", panel)))
            .fixed_pos(anchor)
            .movable(false)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(220.0);
                    ui.label(tr(tip));
                    if ui.button(tr("Got it")).clicked() {
                        dismissed.insert(panel.kind().to_owned());
                        *self.save_requested = true;
                    }
                });
            });
    }

    fn menu(&mut self, ui: &mut Ui, panel: &PanelId) {
        self.with_panel(panel, |p, cx| p.menu(ui, cx));
    }

    fn related_tabs_menu(&mut self, ui: &mut Ui, panel: &PanelId) -> bool {
        self.with_panel(panel, |p, cx| p.related_tabs_menu(ui, cx))
    }

    fn on_close(&mut self, panel: &PanelId) {
        if let Some(mut p) = self.panels.remove(panel) {
            if let Some(state) = p.save_state() {
                self.saved.insert(panel.0.clone(), state);
            }
            let title = self
                .kinds
                .get(panel.kind())
                .map_or("", |k| k.title.as_str());
            let mut cx = PanelContext::new(
                panel,
                title,
                self.cx.stage,
                self.cx.author,
                self.cx.resources,
                self.requests,
            );
            p.on_close(&mut cx);
        }
    }

    fn set_locked(&mut self, panel: &PanelId, locked: bool) {
        self.with_panel(panel, |p, _| p.set_locked(locked));
    }
}

/// Shown for panel ids no module registers (a removed plugin, an old layout).
struct Missing(PanelId);

impl Panel for Missing {
    fn ui(&mut self, ui: &mut Ui, _cx: &mut PanelContext<'_>) {
        ui.centered_and_justified(|ui| {
            ui.weak(format!(
                "{} ({})",
                tr("This panel is not available."),
                self.0.as_str()
            ));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::Node;
    use crate::keymap::Binding;
    use bae_app::Owner;
    use egui::{Modifiers, RawInput};

    struct Echo;
    impl Panel for Echo {
        fn ui(&mut self, ui: &mut Ui, _cx: &mut PanelContext<'_>) {
            ui.label("echo");
        }
        fn on_action(&mut self, action: &Invocation, _cx: &mut PanelContext<'_>) -> bool {
            action.id == "echo.zoom"
        }
        fn save_state(&self) -> Option<serde_json::Value> {
            Some(serde_json::json!("kept"))
        }
    }

    type Registries = (
        Arc<Registry<PanelKind>>,
        Arc<Registry<WorkspacePreset>>,
        Arc<Registry<Keymap>>,
        Arc<Registry<ActionInfo>>,
    );

    fn registries() -> Registries {
        let owner = Owner::module("test");
        let kinds = Arc::new(Registry::<PanelKind>::new());
        for k in ["a", "b", "c"] {
            kinds
                .register(owner.clone(), k, PanelKind::new(k, |_| Box::new(Echo)))
                .unwrap();
        }
        let presets = Arc::new(Registry::<WorkspacePreset>::new());
        presets
            .register(
                owner.clone(),
                "one",
                WorkspacePreset::new(
                    "One",
                    "km",
                    Node::row(vec![(1.0, Node::tabs(&["a"])), (1.0, Node::tabs(&["b"]))]),
                )
                .craft("one"),
            )
            .unwrap();
        presets
            .register(
                owner.clone(),
                "two",
                WorkspacePreset::new("Two", "other", Node::tabs(&["c"]))
                    .order(1)
                    .craft("two"),
            )
            .unwrap();
        let keymaps = Arc::new(Registry::<Keymap>::new());
        keymaps
            .register(
                owner.clone(),
                "km",
                Keymap::new(
                    "KM",
                    vec![
                        Binding::new("Shift+F11", ids::SWITCH_WORKSPACE)
                            .params(serde_json::json!({ "id": "two" })),
                        Binding::new("U", "layer.reveal_keyframes"),
                    ],
                ),
            )
            .unwrap();
        keymaps
            .register(owner.clone(), "other", Keymap::new("Other", vec![]))
            .unwrap();
        let actions = Arc::new(Registry::<ActionInfo>::new());
        actions
            .register(owner, ids::UNDO, ActionInfo::new("Undo"))
            .unwrap();
        (kinds, presets, keymaps, actions)
    }

    fn frame(wb: &mut Workbench, events: Vec<Event>) -> Vec<Invocation> {
        let ctx = crate::testing::ctx_with_fonts();
        frame_in(&ctx, wb, events)
    }

    fn frame_in(ctx: &Context, wb: &mut Workbench, events: Vec<Event>) -> Vec<Invocation> {
        frame_mods(ctx, wb, Modifiers::NONE, events)
    }

    /// [`frame_in`] with these modifiers held.
    fn frame_mods(
        ctx: &Context,
        wb: &mut Workbench,
        modifiers: Modifiers,
        events: Vec<Event>,
    ) -> Vec<Invocation> {
        frame_full(ctx, wb, modifiers, None, events)
    }

    /// [`frame_mods`] at an input time (seconds).
    fn frame_full(
        ctx: &Context,
        wb: &mut Workbench,
        modifiers: Modifiers,
        time: Option<f64>,
        events: Vec<Event>,
    ) -> Vec<Invocation> {
        let stage = Stage::new();
        let author = AuthorId::system();
        let resources = Resources::new();
        let cx = WorkbenchContext {
            stage: &stage,
            author: &author,
            resources: &resources,
            title: "BAE",
            dirty: false,
        };
        let mut all = vec![Event::ModifiersChanged(modifiers)];
        all.extend(events);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 900.0))),
            events: all,
            time,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut full = ctx.run_ui(input, |ui| out = wb.ui(ui, &cx, |_| {}));
        full.textures_delta.clear();
        let mut rest = Vec::new();
        for inv in out {
            if !wb.handle(&inv, &cx) {
                rest.push(inv);
            }
        }
        rest
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// A panel with a button (keyboard-focused on request) and a text field.
    struct Focusable {
        clicks: Arc<std::sync::atomic::AtomicUsize>,
        text: Arc<std::sync::Mutex<String>>,
        focus: Arc<std::sync::Mutex<Option<&'static str>>>,
    }
    impl Panel for Focusable {
        fn ui(&mut self, ui: &mut Ui, _cx: &mut PanelContext<'_>) {
            let button = ui.button("Render");
            if button.clicked() {
                self.clicks
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            let mut text = self.text.lock().unwrap();
            let field = ui.text_edit_singleline(&mut *text);
            match self.focus.lock().unwrap().take() {
                Some("button") => button.request_focus(),
                Some("field") => field.request_focus(),
                _ => {}
            }
        }
    }

    /// #222: Cmd/Ctrl+Z in a text field never brings back an input method's
    /// composition text (pinyin `w'q'g't`), even when the composition lasted long
    /// enough for egui to take an undo point; it returns to text really entered.
    #[test]
    fn undo_in_a_text_field_skips_ime_composition() {
        use egui::ImeEvent;
        let text = Arc::new(std::sync::Mutex::new(String::new()));
        let focus = Arc::new(std::sync::Mutex::new(Some("field")));
        let (kinds, presets, keymaps, actions) = registries();
        let (t, f) = (text.clone(), focus.clone());
        let clicks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        kinds
            .replace(
                Owner::module("test"),
                "a",
                Arc::new(PanelKind::new("A", move |_| {
                    Box::new(Focusable {
                        clicks: clicks.clone(),
                        text: t.clone(),
                        focus: f.clone(),
                    })
                })),
            )
            .unwrap();
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default());
        let ctx = crate::testing::ctx_with_fonts();
        let none = Modifiers::NONE;
        let mut time = 0.0;
        let mut step = |wb: &mut Workbench, dt: f64, events: Vec<Event>| {
            time += dt;
            frame_full(&ctx, wb, none, Some(time), events);
        };
        step(&mut wb, 0.1, vec![]);
        step(&mut wb, 0.1, vec![]);
        step(&mut wb, 0.1, vec![]);
        // Composing for two seconds: longer than egui's 1 s undo-point delay.
        let preedit = |s: &str| {
            Event::Ime(ImeEvent::Preedit {
                text: s.to_owned(),
                active_range_chars: None,
            })
        };
        step(&mut wb, 0.1, vec![preedit("w")]);
        step(&mut wb, 0.1, vec![preedit("w'q'g't")]);
        for _ in 0..20 {
            step(&mut wb, 0.1, vec![]);
        }
        assert_eq!(text.lock().unwrap().as_str(), "w'q'g't");
        step(
            &mut wb,
            0.1,
            vec![Event::Ime(ImeEvent::Commit("wqgt".into()))],
        );
        assert_eq!(text.lock().unwrap().as_str(), "wqgt");
        for _ in 0..20 {
            step(&mut wb, 0.1, vec![]);
        }
        // Replace the text, then undo until nothing changes: never the pinyin.
        step(&mut wb, 0.1, vec![Event::Text("X".into())]);
        for _ in 0..20 {
            step(&mut wb, 0.1, vec![]);
        }
        let undo = Event::Key {
            key: Key::Z,
            physical_key: Some(Key::Z),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        let mut seen = vec![text.lock().unwrap().clone()];
        for _ in 0..4 {
            time += 0.1;
            frame_full(
                &ctx,
                &mut wb,
                Modifiers::COMMAND,
                Some(time),
                vec![undo.clone()],
            );
            seen.push(text.lock().unwrap().clone());
        }
        assert!(seen.iter().all(|s| s != "w'q'g't" && s != "w"), "{seen:?}");
        assert!(seen.iter().any(|s| s == "wqgt"), "{seen:?}");
    }

    /// A toolbar that counts frames, remembers its state and sees the keymap.
    #[derive(Default)]
    struct CountingToolbar {
        frames: std::sync::atomic::AtomicUsize,
        loaded: std::sync::Mutex<Option<serde_json::Value>>,
        saw_u: std::sync::atomic::AtomicBool,
    }
    impl Toolbar for CountingToolbar {
        fn ui(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, keymap: &Keymap) {
            use std::sync::atomic::Ordering::Relaxed;
            self.frames.fetch_add(1, Relaxed);
            assert_eq!(cx.panel.as_str(), "toolbar");
            self.saw_u.store(
                keymap.chords_for("layer.reveal_keyframes").next().is_some(),
                Relaxed,
            );
            ui.label("tools");
        }
        fn save_state(&self) -> Option<serde_json::Value> {
            Some(serde_json::json!({"tool": "pen"}))
        }
        fn load_state(&self, state: &serde_json::Value) {
            *self.loaded.lock().unwrap() = Some(state.clone());
        }
    }

    #[test]
    fn registered_toolbar_draws_and_keeps_its_state() {
        use std::sync::atomic::Ordering::Relaxed;
        let (kinds, presets, keymaps, actions) = registries();
        let toolbars = Arc::new(Registry::<dyn Toolbar>::new());
        let tb = Arc::new(CountingToolbar::default());
        toolbars
            .register_arc(Owner::module("test"), "km", tb.clone() as Arc<dyn Toolbar>)
            .unwrap();
        let mut state = WorkbenchState::default();
        state.panels.insert(
            crate::toolbar::state_key("km"),
            serde_json::json!({"tool": "hand"}),
        );
        let mut wb = Workbench::with_registries(kinds, presets, keymaps, actions, state)
            .with_toolbars(toolbars);
        frame(&mut wb, vec![]);
        frame(&mut wb, vec![]);
        assert_eq!(tb.frames.load(Relaxed), 2, "drawn every frame");
        assert!(tb.saw_u.load(Relaxed), "gets the active keymap");
        assert_eq!(
            *tb.loaded.lock().unwrap(),
            Some(serde_json::json!({"tool": "hand"})),
            "saved state restored once"
        );
        let saved = wb.state();
        assert_eq!(
            saved.panels.get("toolbar:km"),
            Some(&serde_json::json!({"tool": "pen"}))
        );
        // A workspace with another keymap and no toolbar: not drawn.
        assert!(wb.switch_workspace("two"));
        frame(&mut wb, vec![]);
        assert_eq!(tb.frames.load(Relaxed), 2);
    }

    #[test]
    fn focused_widgets_get_their_keys_before_shortcuts() {
        let clicks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let text = Arc::new(std::sync::Mutex::new(String::from("a")));
        let focus = Arc::new(std::sync::Mutex::new(None));
        let (kinds, presets, keymaps, actions) = registries();
        let (c, t, f) = (clicks.clone(), text.clone(), focus.clone());
        kinds
            .replace(
                Owner::module("test"),
                "a",
                Arc::new(PanelKind::new("A", move |_| {
                    Box::new(Focusable {
                        clicks: c.clone(),
                        text: t.clone(),
                        focus: f.clone(),
                    })
                })),
            )
            .unwrap();
        keymaps
            .replace(
                Owner::module("test"),
                "km",
                Arc::new(Keymap::new(
                    "KM",
                    vec![
                        Binding::new("Space", "motion.play"),
                        Binding::new("Enter", "layer.rename"),
                        Binding::new("U", "layer.reveal_keyframes"),
                    ],
                )),
            )
            .unwrap();
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default());
        let ctx = crate::testing::ctx_with_fonts();
        let none = Modifiers::NONE;
        frame_in(&ctx, &mut wb, vec![]);
        // Nothing focused: Space plays.
        assert_eq!(
            frame_in(&ctx, &mut wb, vec![key(Key::Space, none)]),
            vec![Invocation::new("motion.play")]
        );

        // A focused button: Space and Enter press it, nothing else runs.
        *focus.lock().unwrap() = Some("button");
        frame_in(&ctx, &mut wb, vec![]);
        frame_in(&ctx, &mut wb, vec![]);
        assert!(frame_in(&ctx, &mut wb, vec![key(Key::Space, none)]).is_empty());
        assert!(frame_in(&ctx, &mut wb, vec![key(Key::Enter, none)]).is_empty());
        assert_eq!(clicks.load(std::sync::atomic::Ordering::Relaxed), 2);
        // Keys a button does not use are still shortcuts.
        assert_eq!(
            frame_in(&ctx, &mut wb, vec![key(Key::U, none)]),
            vec![Invocation::new("layer.reveal_keyframes")]
        );

        // A focused text field: Space types a space.
        *focus.lock().unwrap() = Some("field");
        frame_in(&ctx, &mut wb, vec![]);
        frame_in(&ctx, &mut wb, vec![]);
        let typed = frame_in(
            &ctx,
            &mut wb,
            vec![key(Key::Space, none), Event::Text(" ".into())],
        );
        assert!(typed.is_empty(), "{typed:?}");
        // …and U types a U.
        let typed = frame_in(
            &ctx,
            &mut wb,
            vec![key(Key::U, none), Event::Text("U".into())],
        );
        assert!(typed.is_empty(), "{typed:?}");
        assert_eq!(text.lock().unwrap().as_str(), "a U");
    }

    /// #220: egui-winit reports Cmd/Ctrl+Shift+C, Cmd/Ctrl+Alt+Shift+C … as
    /// Copy / Cut / Paste (no key event). Those run their own shortcuts (Pre-compose,
    /// New Camera); plain Cmd/Ctrl+C / V stay Copy / Paste, and a text field still
    /// gets its paste.
    #[test]
    fn modified_copy_keys_run_their_own_shortcuts() {
        let text = Arc::new(std::sync::Mutex::new(String::from("a")));
        let focus = Arc::new(std::sync::Mutex::new(None));
        let (kinds, presets, keymaps, actions) = registries();
        let (t, f) = (text.clone(), focus.clone());
        let clicks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        kinds
            .replace(
                Owner::module("test"),
                "a",
                Arc::new(PanelKind::new("A", move |_| {
                    Box::new(Focusable {
                        clicks: clicks.clone(),
                        text: t.clone(),
                        focus: f.clone(),
                    })
                })),
            )
            .unwrap();
        let camera = serde_json::json!({ "kind": "camera" });
        keymaps
            .replace(
                Owner::module("test"),
                "km",
                Arc::new(Keymap::new(
                    "KM",
                    vec![
                        Binding::new("Cmd+Shift+C", "motion.layer.pre_compose"),
                        Binding::new("Cmd+Alt+Shift+C", "motion.new_layer").params(camera.clone()),
                        Binding::new("Shift+Delete", "edit.ripple_delete"),
                    ],
                )),
            )
            .unwrap();
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default());
        let ctx = crate::testing::ctx_with_fonts();
        frame_in(&ctx, &mut wb, vec![]);
        let cmd = Modifiers::COMMAND;
        assert_eq!(
            frame_mods(&ctx, &mut wb, cmd | Modifiers::SHIFT, vec![Event::Copy]),
            vec![Invocation::new("motion.layer.pre_compose")]
        );
        assert_eq!(
            frame_mods(
                &ctx,
                &mut wb,
                cmd | Modifiers::ALT | Modifiers::SHIFT,
                vec![Event::Copy]
            ),
            vec![Invocation::with_params("motion.new_layer", camera)]
        );
        assert_eq!(
            frame_mods(&ctx, &mut wb, cmd, vec![Event::Copy]),
            vec![Invocation::new("edit.copy")]
        );
        // Windows' Shift+Delete, which comes as Cut; where Shift+Insert is nothing else it pastes.
        assert_eq!(
            frame_mods(&ctx, &mut wb, Modifiers::SHIFT, vec![Event::Cut]),
            vec![Invocation::new("edit.ripple_delete")]
        );
        assert_eq!(
            frame_mods(&ctx, &mut wb, cmd, vec![Event::Cut]),
            vec![Invocation::new("edit.cut")]
        );
        let paste = vec![Event::Paste("x".into())];
        let pasted = frame_mods(&ctx, &mut wb, Modifiers::SHIFT, paste);
        assert_eq!(pasted[0].id, "edit.paste");
        // Fast input (#279): modifiers down, Copy, modifiers up in one frame.
        assert_eq!(
            frame_in(
                &ctx,
                &mut wb,
                vec![
                    Event::ModifiersChanged(cmd | Modifiers::SHIFT),
                    Event::Copy,
                    Event::ModifiersChanged(Modifiers::NONE),
                ]
            ),
            vec![Invocation::new("motion.layer.pre_compose")]
        );
        assert_eq!(
            frame_mods(&ctx, &mut wb, cmd, vec![Event::Paste("x".into())]),
            vec![Invocation::with_params(
                "edit.paste",
                serde_json::json!({ "text": "x" })
            )]
        );
        // A focused text field pastes the text itself.
        *focus.lock().unwrap() = Some("field");
        frame_in(&ctx, &mut wb, vec![]);
        frame_in(&ctx, &mut wb, vec![]);
        let pasted = frame_mods(&ctx, &mut wb, cmd, vec![Event::Paste("bc".into())]);
        assert!(pasted.is_empty(), "{pasted:?}");
        assert!(
            text.lock().unwrap().contains("bc"),
            "{:?}",
            text.lock().unwrap()
        );
    }

    #[test]
    fn shortcuts_switch_workspaces_and_keymaps() {
        let (kinds, presets, keymaps, actions) = registries();
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default());
        assert_eq!(wb.active_workspace(), "one");
        let rest = frame(&mut wb, vec![key(Key::U, Modifiers::NONE)]);
        assert_eq!(rest, vec![Invocation::new("layer.reveal_keyframes")]);
        assert!(wb.has_instance(&"a".into()) && wb.has_instance(&"b".into()));

        let rest = frame(&mut wb, vec![key(Key::F11, Modifiers::SHIFT)]);
        assert!(
            rest.is_empty(),
            "workspace.switch is handled by the workbench"
        );
        assert_eq!(wb.active_workspace(), "two");
        assert_eq!(wb.keymap_id(), "other");
        // The other keymap has no `U`.
        assert!(frame(&mut wb, vec![key(Key::U, Modifiers::NONE)]).is_empty());
        // Panels of the old workspace were dropped but kept their view state.
        assert!(!wb.has_instance(&"a".into()));
        assert_eq!(wb.state().panels.get("a"), Some(&serde_json::json!("kept")));
    }

    #[test]
    fn layouts_are_kept_per_workspace_and_reset_to_saved() {
        let (kinds, presets, keymaps, actions) = registries();
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default());
        frame(&mut wb, vec![]);
        wb.open_panel("c".into());
        assert!(wb.dock().contains(&"c".into()));
        wb.switch_workspace("two");
        wb.switch_workspace("one");
        assert!(
            wb.dock().contains(&"c".into()),
            "unsaved change survives a switch"
        );
        wb.reset_workspace();
        assert!(
            !wb.dock().contains(&"c".into()),
            "reset returns to the preset"
        );

        wb.open_panel("c".into());
        wb.save_workspace();
        wb.close_panel(
            &"c".into(),
            &WorkbenchContext {
                stage: &Stage::new(),
                author: &AuthorId::system(),
                resources: &Resources::new(),
                title: "",
                dirty: false,
            },
        );
        wb.reset_workspace();
        assert!(
            wb.dock().contains(&"c".into()),
            "reset returns to the saved layout"
        );

        // State survives a restart.
        let state = wb.state();
        let (kinds, presets, keymaps, actions) = registries();
        let wb2 = Workbench::with_registries(kinds, presets, keymaps, actions, state);
        assert!(wb2.dock().contains(&"c".into()));
        assert_eq!(wb2.active_workspace(), "one");
    }

    #[test]
    fn focused_panel_gets_actions_first_and_overrides_apply() {
        let (kinds, presets, keymaps, actions) = registries();
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default());
        frame(&mut wb, vec![]);
        wb.open_panel("b".into());
        let cx_stage = Stage::new();
        let author = AuthorId::system();
        let resources = Resources::new();
        let cx = WorkbenchContext {
            stage: &cx_stage,
            author: &author,
            resources: &resources,
            title: "",
            dirty: false,
        };
        assert!(wb.handle(&Invocation::new("echo.zoom"), &cx));
        assert!(!wb.handle(&Invocation::new("prim.create"), &cx));

        let mut ov = KeymapOverrides::default();
        ov.bind(Binding::new("U", "custom.thing"));
        wb.set_keymap_overrides("km", ov);
        let rest = frame(&mut wb, vec![key(Key::U, Modifiers::NONE)]);
        assert_eq!(rest, vec![Invocation::new("custom.thing")]);
    }

    #[test]
    fn ime_composition_in_text_fields() {
        use egui::ImeEvent;
        let (kinds, presets, keymaps, actions) = registries();
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default());
        let stage = Stage::new();
        let author = AuthorId::system();
        let resources = Resources::new();
        let cx = WorkbenchContext {
            stage: &stage,
            author: &author,
            resources: &resources,
            title: "",
            dirty: false,
        };
        let ctx = crate::testing::ctx_with_fonts();
        let run = |wb: &mut Workbench, events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 900.0))),
                events,
                ..Default::default()
            };
            let mut out = Vec::new();
            let mut full = ctx.run_ui(input, |ui| out = wb.ui(ui, &cx, |_| {}));
            full.textures_delta.clear();
            (out, full.platform_output.ime)
        };
        // Cmd+Alt+' equivalent: open the editor; its search field takes focus.
        assert!(wb.handle(&Invocation::new(ids::KEYBOARD_SHORTCUTS), &cx));
        run(&mut wb, vec![]);
        let (_, ime) = run(&mut wb, vec![]);
        let ime = ime.expect("a focused text field asks for the IME");

        // Pinyin composition; a `U` that slips through as a key event must not
        // trigger the `U` shortcut while a text field has focus.
        let preedit = |t: &str| {
            Event::Ime(ImeEvent::Preedit {
                text: t.into(),
                active_range_chars: None,
            })
        };
        let (out, during) = run(
            &mut wb,
            vec![preedit("ni'hao"), key(Key::U, Modifiers::NONE)],
        );
        assert!(out.is_empty(), "no shortcut fires while composing: {out:?}");
        let during = during.expect("IME stays enabled while composing");
        // The candidate window is anchored at the caret, inside the field.
        assert_eq!(during.rect, during.cursor_rect);
        assert!(during.cursor_rect.height() <= 24.0);
        assert!(ime.rect.min.y >= 0.0 && during.cursor_rect.min.x >= ime.rect.min.x);

        // macOS commit sequence (egui-winit docs): Preedit("") then Commit.
        run(
            &mut wb,
            vec![preedit(""), Event::Ime(ImeEvent::Commit("你好".into()))],
        );
        assert_eq!(wb.editor.search, "你好");
        // Backspace removing the whole composition commits nothing.
        run(&mut wb, vec![preedit("j"), preedit("")]);
        assert_eq!(wb.editor.search, "你好");
        // The caret moved after the committed text.
        let (_, after) = run(&mut wb, vec![]);
        assert!(after.unwrap().cursor_rect.min.x > ime.cursor_rect.min.x);
    }

    #[test]
    fn user_workspaces_order_hide_delete_and_persist() {
        let (kinds, presets, keymaps, actions) = registries();
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default());
        wb.open_panel("c".into());
        let id = wb.save_as_new_workspace("  Mine ").unwrap();
        assert_eq!(wb.active_workspace(), id);
        assert!(wb.dock().contains(&"c".into()));
        let titles = |wb: &Workbench| {
            wb.workspaces()
                .map(|(_, p)| p.title.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(&wb), ["One", "Two", "Mine"]);
        wb.move_workspace(&id, -1);
        wb.move_workspace(&id, -1);
        wb.move_workspace(&id, -1);
        assert_eq!(titles(&wb), ["Mine", "One", "Two"]);
        wb.set_workspace_hidden("two", true);
        assert!(
            !wb.delete_workspace(&id),
            "the active workspace cannot be deleted"
        );
        assert!(!wb.delete_workspace("one"), "presets cannot be deleted");

        // Survives a restart, in the same order.
        let state = wb.state();
        let (kinds, presets, keymaps, actions) = registries();
        let mut wb = Workbench::with_registries(kinds, presets, keymaps, actions, state);
        assert_eq!(wb.active_workspace(), id);
        assert_eq!(titles(&wb), ["Mine", "One", "Two"]);
        assert_eq!(wb.state().hidden, ["two"]);
        wb.switch_workspace("one");
        assert!(wb.delete_workspace(&id));
        assert_eq!(titles(&wb), ["One", "Two"]);
        // Workspace actions are routed through `handle`.
        let resources = Resources::new();
        let stage = Stage::new();
        let author = AuthorId::system();
        let cx = WorkbenchContext {
            stage: &stage,
            author: &author,
            resources: &resources,
            title: "",
            dirty: false,
        };
        assert!(wb.handle(
            &Invocation::with_params(ids::NEW_WORKSPACE, serde_json::json!({ "title": "Two B" })),
            &cx
        ));
        assert_eq!(wb.workspaces().count(), 3);
        assert!(wb.handle(&Invocation::new(ids::EDIT_WORKSPACES), &cx));
        frame(&mut wb, vec![]);
    }

    /// Issue #112: while a modal dialog (here: naming a new workspace) is
    /// open, shortcuts and panel keys do not reach the project behind it.
    #[test]
    fn no_shortcuts_behind_a_modal() {
        let (kinds, presets, keymaps, actions) = registries();
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default());
        let ctx = crate::testing::ctx_with_fonts();
        wb.dialogs.start_naming();
        frame_in(&ctx, &mut wb, vec![]);
        assert!(frame_in(&ctx, &mut wb, vec![key(Key::U, Modifiers::NONE)]).is_empty());
        assert!(crate::panel::modal_open(&ctx));
        frame_in(&ctx, &mut wb, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!wb.dialogs.naming_workspace());
        frame_in(&ctx, &mut wb, vec![]);
        assert!(!crate::panel::modal_open(&ctx));
        assert_eq!(
            frame_in(&ctx, &mut wb, vec![key(Key::U, Modifiers::NONE)]),
            vec![Invocation::new("layer.reveal_keyframes")]
        );
    }

    #[test]
    fn modules_extend_keymaps() {
        let (kinds, presets, keymaps, actions) = registries();
        let extensions = Arc::new(Registry::<KeymapBindings>::new());
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default())
                .with_keymap_extensions(extensions.clone());
        extensions
            .register(
                Owner::module("motion"),
                "motion.timeline",
                KeymapBindings::new("km", vec![Binding::new("J", "timeline.prev_key").when("b")]),
            )
            .unwrap();
        extensions
            .register(
                Owner::module("other"),
                "other",
                KeymapBindings::new("not-active", vec![Binding::new("K", "x")]),
            )
            .unwrap();
        frame(&mut wb, vec![]);
        wb.open_panel("b".into());
        let rest = frame(&mut wb, vec![key(Key::J, Modifiers::NONE)]);
        assert_eq!(rest, vec![Invocation::new("timeline.prev_key")]);
        assert!(frame(&mut wb, vec![key(Key::K, Modifiers::NONE)]).is_empty());
        // Unregistering (plugin unload) removes the shortcut.
        extensions.unregister("motion.timeline");
        assert!(frame(&mut wb, vec![key(Key::J, Modifiers::NONE)]).is_empty());
    }

    struct Claim {
        workspace: Option<&'static str>,
        tag: &'static str,
        log: Arc<std::sync::Mutex<Vec<&'static str>>>,
    }

    impl ActionHandler for Claim {
        fn actions(&self) -> Vec<String> {
            vec!["mod.go".into()]
        }
        fn workspace(&self) -> Option<&str> {
            self.workspace
        }
        fn handle(&self, _inv: &Invocation, _cx: &mut PanelContext<'_>) -> bool {
            self.log.lock().unwrap().push(self.tag);
            true
        }
    }

    #[test]
    fn module_handlers_run_by_workspace_priority() {
        let (kinds, presets, keymaps, actions) = registries();
        let handlers = Arc::new(Registry::<dyn ActionHandler>::new());
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        for (id, workspace) in [("a", None), ("b", Some("two"))] {
            let h = Claim {
                workspace,
                tag: id,
                log: log.clone(),
            };
            handlers
                .register_arc(Owner::module(id), id, Arc::new(h))
                .unwrap();
        }
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default())
                .with_action_handlers(handlers);
        assert_eq!(
            wb.handler_conflicts().len(),
            1,
            "{:?}",
            wb.handler_conflicts()
        );
        let resources = Resources::new();
        let stage = Stage::new();
        let author = AuthorId::system();
        let cx = WorkbenchContext {
            stage: &stage,
            author: &author,
            resources: &resources,
            title: "",
            dirty: false,
        };
        // Workspace "one": b is another craft's → a.
        assert!(wb.handle(&Invocation::new("mod.go"), &cx));
        // Workspace "two": b belongs to it and goes first.
        wb.switch_workspace("two");
        assert!(wb.handle(&Invocation::new("mod.go"), &cx));
        assert_eq!(*log.lock().unwrap(), ["a", "b"]);
        // Ids nobody claims fall through to the shell.
        assert!(!wb.handle(&Invocation::new("model.command"), &cx));
    }

    /// What a craft was told and asked.
    struct Told {
        id: &'static str,
        log: Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl Craft for Told {
        fn workspace(&self) -> &str {
            self.id
        }
        fn selection(&self) -> crate::Selection {
            Default::default()
        }
        fn open(&self) -> Vec<bae_model::PrimPath> {
            Vec::new()
        }
        fn show(
            &self,
            _: &Stage,
            what: &bae_model::PrimPath,
            time: Option<bae_model::Time>,
        ) -> bool {
            let own = what.as_str().starts_with(&format!("/{}", self.id));
            if own {
                let line = format!("{} shows {what} at {time:?}", self.id);
                self.log.lock().unwrap().push(line);
            }
            own
        }
        fn in_front(&self, front: bool) {
            let line = format!("{} in front: {front}", self.id);
            self.log.lock().unwrap().push(line);
        }
        fn project_opened(&self, _: &crate::Opened<'_>) {}
        fn save_view(&self, _: &mut serde_json::Map<String, serde_json::Value>) {}
        fn name_of(&self, _: &Stage, _: &bae_model::PrimPath, _: &str) -> Option<(String, String)> {
            None
        }
    }

    /// `view.show` opens what it names with the craft it belongs to, whose workspace
    /// comes to the front; each is told when that changes, and only then.
    #[test]
    fn what_is_shown_brings_its_craft_to_the_front() {
        let (kinds, presets, keymaps, actions) = registries();
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let crafts = Arc::new(Registry::<dyn Craft>::new());
        for id in ["one", "two"] {
            let craft = Arc::new(Told {
                id,
                log: log.clone(),
            });
            crafts.register_arc(Owner::module(id), id, craft).unwrap();
        }
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default())
                .with_crafts(crafts);
        let resources = Resources::new();
        let stage = Stage::new();
        let author = AuthorId::system();
        let cx = WorkbenchContext {
            stage: &stage,
            author: &author,
            resources: &resources,
            title: "",
            dirty: false,
        };
        let mut show = |path: &str| {
            let params = serde_json::json!({ "path": path, "time": 7 });
            wb.handle(&Invocation::with_params(ids::SHOW, params), &cx)
        };
        assert!(show("/one/A"));
        assert!(show("/two/B"));
        assert!(!show("/nobody/C"));
        assert_eq!(wb.active_workspace(), "two");
        let told = [
            "one in front: true",
            "one shows /one/A at Some(Time(7))",
            "two shows /two/B at Some(Time(7))",
            "one in front: false",
            "two in front: true",
        ];
        assert_eq!(*log.lock().unwrap(), told);
        // A workspace of the user's own is the craft's it was made from.
        let own = wb.save_as_new_workspace("Mine").unwrap();
        assert_eq!(
            (wb.active_workspace(), wb.craft_id()),
            (own.as_str(), "two")
        );
        assert_eq!(log.lock().unwrap().len(), told.len());
    }

    /// A module dialog: open until OK (runs `ask.ok`) or Cancel.
    struct Ask {
        open: Arc<std::sync::Mutex<bool>>,
    }

    impl crate::dialog::DialogHost for Ask {
        fn is_open(&self, _: &Resources) -> bool {
            *self.open.lock().unwrap()
        }
        fn ui(&self, ctx: &Context, cx: &mut PanelContext<'_>) {
            use crate::dialog::{self, Outcome};
            let mut open = self.open.lock().unwrap();
            if !*open {
                return;
            }
            let id = egui::Id::new("ask");
            let shown = dialog::window(ctx, id, "Ask", |ui| {
                ui.label("Sure?");
                dialog::buttons(ui, true)
            });
            match shown {
                Some(Outcome::Ok) => {
                    cx.invoke("ask.ok");
                    *open = false;
                }
                Some(Outcome::Cancel) => *open = false,
                None if dialog::closed_by_title_bar(ctx, id) => *open = false,
                _ => {}
            }
        }
    }

    #[test]
    fn module_dialogs_are_modal_and_run_commands_after_the_frame() {
        let (kinds, presets, keymaps, actions) = registries();
        let hosts = Arc::new(Registry::<dyn crate::dialog::DialogHost>::new());
        let open = Arc::new(std::sync::Mutex::new(false));
        hosts
            .register_arc(
                Owner::module("ask"),
                "ask",
                Arc::new(Ask { open: open.clone() }),
            )
            .unwrap();
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default())
                .with_dialog_hosts(hosts);
        let ctx = crate::testing::ctx_with_fonts();
        let u = || key(Key::U, Modifiers::NONE);
        // Closed: shortcuts work.
        assert_eq!(
            frame_in(&ctx, &mut wb, vec![u()]),
            vec![Invocation::new("layer.reveal_keyframes")]
        );
        assert!(!wb.modal_open(&Resources::new()));
        // Open: U goes nowhere, Esc cancels without a command.
        *open.lock().unwrap() = true;
        assert!(wb.modal_open(&Resources::new()));
        assert!(frame_in(&ctx, &mut wb, vec![]).is_empty());
        assert!(frame_in(&ctx, &mut wb, vec![u()]).is_empty());
        assert!(frame_in(&ctx, &mut wb, vec![key(Key::Escape, Modifiers::NONE)]).is_empty());
        assert!(!*open.lock().unwrap());
        // Reopened: Enter is OK, and its command comes out after the frame.
        *open.lock().unwrap() = true;
        assert!(frame_in(&ctx, &mut wb, vec![]).is_empty());
        assert_eq!(
            frame_in(&ctx, &mut wb, vec![key(Key::Enter, Modifiers::NONE)]),
            vec![Invocation::new("ask.ok")]
        );
        assert!(!*open.lock().unwrap());
    }

    #[test]
    fn keymap_extensions_prefer_the_active_workspace() {
        let (kinds, presets, keymaps, actions) = registries();
        let extensions = Arc::new(Registry::<KeymapBindings>::new());
        let mut wb =
            Workbench::with_registries(kinds, presets, keymaps, actions, WorkbenchState::default())
                .with_keymap_extensions(extensions.clone());
        let first = KeymapBindings::new("km", vec![Binding::new("J", "first.j")]);
        extensions
            .register(Owner::module("first"), "first", first)
            .unwrap();
        let second = |ws: &str| {
            Arc::new(
                KeymapBindings::new("km", vec![Binding::new("J", "second.j")]).for_workspace(ws),
            )
        };
        extensions
            .register_arc(Owner::module("second"), "second", second("elsewhere"))
            .unwrap();
        // Same chord in two modules: a conflict, the first registered wins.
        assert_eq!(
            frame(&mut wb, vec![key(Key::J, Modifiers::NONE)]),
            vec![Invocation::new("first.j")]
        );
        assert_eq!(wb.keymap_conflicts().len(), 1);
        // The module of the active workspace ("one") wins.
        extensions
            .replace(Owner::module("second"), "second", second("one"))
            .unwrap();
        assert_eq!(
            frame(&mut wb, vec![key(Key::J, Modifiers::NONE)]),
            vec![Invocation::new("second.j")]
        );
        assert!(
            wb.keymap_conflicts()[0].ends_with("`second` wins"),
            "{:?}",
            wb.keymap_conflicts()
        );
    }

    #[test]
    fn typing_keys_are_left_to_text_fields() {
        let reserved = |keys| reserved_while_typing(&Chord::parse(keys).unwrap(), false);
        assert!(reserved("U"));
        assert!(reserved("Cmd+Z"));
        assert!(reserved("Shift+ArrowLeft"));
        assert!(!reserved("Cmd+S"));
        assert!(!reserved("F9"));
        assert!(!reserved("Cmd+Alt+S"));
    }
}
