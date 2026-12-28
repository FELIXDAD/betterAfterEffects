//! Panels and panel registration.
//!
//! A feature crate registers a [`PanelKind`] in its `AppModule::build`:
//!
//! ```
//! use bae_app::{AppBuilder, AppModule};
//! use bae_ui::{Panel, PanelContext, PanelKind};
//!
//! #[derive(Default)]
//! struct Timeline { zoom: f32 }
//!
//! impl Panel for Timeline {
//!     fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
//!         ui.label(format!("{} sublayers", cx.stage.layer_stack().len()));
//!         if ui.button("Add solid").clicked() {
//!             // Data changes go through bae-model commands, run after this frame.
//!             cx.invoke_with("prim.create", serde_json::json!({ "path": "/Solid" }));
//!         }
//!     }
//! }
//!
//! struct MotionUi;
//! impl AppModule for MotionUi {
//!     fn build(&self, app: &mut AppBuilder) {
//!         app.register("timeline", PanelKind::new("Timeline", |_| Box::new(Timeline::default())).multi_instance())
//!             .expect("unique panel id");
//!     }
//! }
//! # let mut b = AppBuilder::new();
//! # b.add_module(MotionUi);
//! # let mut app = b.build();
//! # assert!(app.registry::<PanelKind>().contains("timeline"));
//! ```
//!
//! The registry id is the panel **kind** (`"timeline"`). An open panel is a
//! [`PanelId`]: the kind, or `kind:instance` for kinds that can be opened several
//! times (`"timeline:comp-1"`). Workspace layouts store panel ids.
//!
//! Panels only display and interact. They read the composed [`Stage`] and request
//! changes with [`PanelContext::invoke`]; the shell runs the request through the
//! command registry after the frame, so every change is a command (one undo step,
//! with author) and nothing a panel does is out of reach of agents and scripts.

use bae_app::Resources;
use bae_model::{AuthorId, Stage};
use egui::Ui;

use crate::action::Invocation;
use crate::dock::{DocumentTab, DocumentTabAction, PanelId, TabInfo};
use crate::i18n::tr;

/// The contents of one open panel. Lives on the UI thread (no `Send` bound).
pub trait Panel: 'static {
    /// What the tab shows (title, label color, lock). Default: the kind's title.
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr(cx.kind_title))
    }

    /// Open documents to show in the dock in place of this panel's single tab.
    fn document_tabs(&self, _cx: &PanelContext<'_>) -> Vec<DocumentTab> {
        Vec::new()
    }

    fn document_tab_action(
        &mut self,
        _key: &str,
        _action: DocumentTabAction,
        _cx: &mut PanelContext<'_>,
    ) {
    }

    /// Draw the panel contents. The `ui` is clipped to the panel.
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>);

    /// Panel-specific items appended to the panel's ☰ menu.
    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let _ = (ui, cx);
    }

    /// Draw related-document commands in Close Other Panels and return true when supplied.
    fn related_tabs_menu(&mut self, _ui: &mut Ui, _cx: &mut PanelContext<'_>) -> bool {
        false
    }

    /// Handle a command routed to this panel while it is focused (view actions such
    /// as zoom). Return `true` if handled; otherwise the shell tries its own
    /// actions and then the model command registry.
    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let _ = (action, cx);
        false
    }

    /// The shortcut scope the panel is in now when it is not its kind: a
    /// viewer editing text says `"text_editing"`, so AE's text shortcuts
    /// (Cmd/Ctrl+Shift+C centres the text, not Pre-compose) win, even over
    /// the keys the text field keeps.
    fn key_scope(&self) -> Option<&'static str> {
        None
    }

    /// Scopes layered over the panel's own while a tool is active (the Layer
    /// panel with a paint tool: AE's paint shortcuts), the first one bound
    /// wins; the panel's own bindings still apply to the other keys.
    fn tool_scopes(&self, resources: &Resources) -> &'static [&'static str] {
        let _ = resources;
        &[]
    }

    /// The tab's lock toggle was clicked (viewers; see [`TabInfo::locked`]).
    fn set_locked(&mut self, locked: bool) {
        let _ = locked;
    }

    /// View state saved with the workspace layout and passed back to the factory
    /// ([`PanelSpawn::state`]) when the panel is recreated.
    fn save_state(&self) -> Option<serde_json::Value> {
        None
    }

    /// The panel was closed and is about to be dropped.
    fn on_close(&mut self, cx: &mut PanelContext<'_>) {
        let _ = cx;
    }
}

/// A key a panel handles itself (not through the keymap), such as Enter to
/// rename the selected item: pressed this frame, no widget has keyboard focus
/// (a focused widget — a button pressed with Enter, a text field — consumes
/// the keys it gets) and no modal dialog is open.
pub fn panel_key_pressed(ui: &Ui, key: egui::Key) -> bool {
    ui.ctx().add_plugin(FocusBefore);
    !modal_open(ui.ctx())
        && ui.memory(|m| m.focused().is_none())
        && !ui
            .data(|d| d.get_temp::<bool>(focus_before_id()))
            .unwrap_or(false)
        && ui.input(|i| {
            i.events.iter().any(|e| {
                // Enter is the main Enter key (AE's Return), not the numpad's.
                matches!(e, egui::Event::Key { key: k, pressed: true, .. } if *k == key)
                    && !(key == egui::Key::Enter && crate::keymap::is_pad_enter(e))
            })
        })
}

/// Whether a widget had the keys when the pass began. The Enter that confirms a number
/// takes them from its field in that very pass: it is not one for the panel, too.
struct FocusBefore;

impl egui::Plugin for FocusBefore {
    fn debug_name(&self) -> &'static str {
        "BAE focus before the pass"
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let had = ui.memory(|m| m.focused().is_some());
        ui.data_mut(|d| d.insert_temp(focus_before_id(), had));
    }
}

fn focus_before_id() -> egui::Id {
    egui::Id::new("bae-ui.focus-before")
}

fn modal_id() -> egui::Id {
    egui::Id::new("bae-ui.modal-open")
}

/// The workbench marks the frames in which a modal dialog is open.
pub(crate) fn set_modal_open(ctx: &egui::Context, open: bool) {
    ctx.data_mut(|d| d.insert_temp(modal_id(), open));
}

/// A modal dialog owns the keyboard this frame.
pub fn modal_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(modal_id()))
        .unwrap_or(false)
}

/// The area `id` lies over the window and nothing is to be seen of it: it only keeps
/// clicks from what is under an open dialog.
pub(crate) fn set_see_through(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.insert_temp(id.with("see-through"), true));
}

/// Whether nothing is to be seen of the area `id`, whatever it lies over.
pub fn see_through(ctx: &egui::Context, id: egui::Id) -> bool {
    ctx.data(|d| d.get_temp::<bool>(id.with("see-through")))
        .unwrap_or(false)
}

/// Creates panel instances of one kind.
pub type PanelFactory = dyn Fn(&PanelSpawn<'_>) -> Box<dyn Panel> + Send + Sync;

/// A registered panel kind (`bae_app::Registry<PanelKind>`, id = kind).
pub struct PanelKind {
    /// English title; displayed through [`crate::i18n::tr`].
    pub title: String,
    /// Several instances may be open at once (`kind:instance` ids).
    pub multi_instance: bool,
    /// Listed in the Window menu (false for panels opened only by other panels).
    pub in_window_menu: bool,
    /// A "Not implemented yet." stand-in ([`PanelKind::placeholder`]): the menus
    /// show its Window item greyed.
    pub is_placeholder: bool,
    /// Its values and switches change the project ([`PanelKind::edits_project`]).
    pub edits_project: bool,
    /// Opened for the first time it goes to the frame of the first of these that is open
    /// ([`PanelKind::beside`]).
    pub beside: &'static [&'static str],
    factory: Box<PanelFactory>,
}

impl PanelKind {
    pub fn new(
        title: impl Into<String>,
        factory: impl Fn(&PanelSpawn<'_>) -> Box<dyn Panel> + Send + Sync + 'static,
    ) -> Self {
        PanelKind {
            title: title.into(),
            multi_instance: false,
            in_window_menu: true,
            is_placeholder: false,
            edits_project: false,
            beside: &[],
            factory: Box::new(factory),
        }
    }

    /// The panel's values and switches change the project (Timeline, Effect
    /// Controls, Properties): while it may only be read, they are drawn
    /// disabled ([`crate::read_only`]).
    pub fn edits_project(mut self) -> Self {
        self.edits_project = true;
        self
    }

    /// Where it opens when the workspace has no place for it.
    pub fn beside(mut self, panels: &'static [&'static str]) -> Self {
        self.beside = panels;
        self
    }

    pub fn multi_instance(mut self) -> Self {
        self.multi_instance = true;
        self
    }

    pub fn hidden_from_window_menu(mut self) -> Self {
        self.in_window_menu = false;
        self
    }

    /// A placeholder kind showing "Not implemented yet." (used for workspace panels
    /// whose owning workstream has not registered them yet).
    pub fn placeholder(title: impl Into<String>) -> Self {
        PanelKind {
            is_placeholder: true,
            ..PanelKind::new(title, |_| Box::new(Placeholder))
        }
    }

    pub fn create(&self, spawn: &PanelSpawn<'_>) -> Box<dyn Panel> {
        (self.factory)(spawn)
    }
}

impl std::fmt::Debug for PanelKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelKind")
            .field("title", &self.title)
            .field("multi_instance", &self.multi_instance)
            .finish_non_exhaustive()
    }
}

/// What a factory gets when a panel is opened.
pub struct PanelSpawn<'a> {
    pub id: &'a PanelId,
    /// State saved by [`Panel::save_state`] when the layout was stored.
    pub state: Option<&'a serde_json::Value>,
    pub resources: &'a Resources,
}

impl PanelSpawn<'_> {
    /// The instance part of `kind:instance`, if any.
    pub fn instance(&self) -> Option<&str> {
        self.id.instance()
    }
}

/// Requests a panel made during a frame; the workbench applies them afterwards.
#[derive(Debug, Default)]
pub struct PanelRequests {
    pub invocations: Vec<Invocation>,
    pub open: Vec<PanelId>,
    pub close: Vec<PanelId>,
    /// New panels to dock to the right of another one's frame (new, beside).
    pub split: Vec<(PanelId, PanelId)>,
    /// Floating panels whose window should grow by (dx, dy) points.
    pub grow: Vec<(PanelId, [f32; 2])>,
}

impl PanelRequests {
    pub fn is_empty(&self) -> bool {
        self.invocations.is_empty()
            && self.open.is_empty()
            && self.close.is_empty()
            && self.split.is_empty()
            && self.grow.is_empty()
    }
}

/// What a panel can see and do during a frame.
pub struct PanelContext<'a> {
    /// The panel being drawn.
    pub panel: &'a PanelId,
    /// English title of its kind.
    pub kind_title: &'a str,
    /// Whether this panel is the active panel of the focused frame (AE's blue box).
    pub focused: bool,
    /// The focused dock panel while drawing the workbench.
    pub focused_panel: Option<&'a PanelId>,
    /// The open project's composed stage (read-only; change it with [`Self::invoke`]).
    pub stage: &'a Stage,
    /// The local user; undo/redo and new commands are attributed to it.
    pub author: &'a AuthorId,
    /// App resources (`Arc<GpuContext>`, `Arc<ViewportTextureRegistry>`, services
    /// other modules inserted …).
    pub resources: &'a Resources,
    requests: &'a mut PanelRequests,
}

/// Why a setting is as it was after the next start.
pub(crate) const SETTINGS_NOT_SAVED: &str = "The settings were not saved: {error}";

/// The notice that settings hold for now only: `error` kept them from being saved.
pub fn settings_not_saved(error: &dyn std::fmt::Display) -> Invocation {
    tracing::warn!("settings not saved: {error}");
    let text = crate::i18n::tr(SETTINGS_NOT_SAVED).replace("{error}", &error.to_string());
    let params = serde_json::json!({ "text": text });
    Invocation::with_params(crate::action::ids::NOTICE, params)
}

impl<'a> PanelContext<'a> {
    pub fn new(
        panel: &'a PanelId,
        kind_title: &'a str,
        stage: &'a Stage,
        author: &'a AuthorId,
        resources: &'a Resources,
        requests: &'a mut PanelRequests,
    ) -> Self {
        PanelContext {
            panel,
            kind_title,
            focused: false,
            focused_panel: None,
            stage,
            author,
            resources,
            requests,
        }
    }

    /// Run a command id without parameters after this frame.
    pub fn invoke(&mut self, id: &str) {
        self.requests.invocations.push(Invocation::new(id));
    }

    /// Run a command id with JSON parameters after this frame.
    pub fn invoke_with(&mut self, id: &str, params: serde_json::Value) {
        self.requests
            .invocations
            .push(Invocation::with_params(id, params));
    }

    /// Say `text` (translated) in the status bar after this frame: why what
    /// the user just did changed nothing. A click never goes unanswered.
    pub fn notice(&mut self, text: impl Into<String>) {
        self.invoke_with(
            crate::action::ids::NOTICE,
            serde_json::json!({ "text": text.into() }),
        );
    }

    /// Say that a setting changed for now only: `error` kept it from being saved.
    pub fn settings_not_saved(&self, error: &dyn std::fmt::Display) {
        let notice = settings_not_saved(error);
        if let Some(actions) = self.resources.get::<crate::Actions>() {
            actions.send(notice);
        }
    }

    /// Open (or focus) a panel after this frame.
    pub fn open_panel(&mut self, id: impl Into<PanelId>) {
        self.requests.open.push(id.into());
    }

    /// Open a new panel to the right of `beside`, splitting its frame, after
    /// this frame (AE's View > Split with New Locked Viewer).
    pub fn split_open(&mut self, id: impl Into<PanelId>, beside: impl Into<PanelId>) {
        self.requests.split.push((id.into(), beside.into()));
    }

    /// Give this panel `delta` more room (points) by resizing its window, if
    /// it floats; docked, nothing changes (AE's Zoom In and Resize).
    pub fn grow_window(&mut self, delta: egui::Vec2) {
        self.requests
            .grow
            .push((self.panel.clone(), [delta.x, delta.y]));
    }
}

struct Placeholder;

impl Panel for Placeholder {
    fn ui(&mut self, ui: &mut Ui, _cx: &mut PanelContext<'_>) {
        // Short panels (Preview's 52pt strip) stay empty instead of clipping text.
        if ui.available_height() >= 40.0 {
            ui.centered_and_justified(|ui| {
                ui.weak(tr("Not implemented yet."));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Counter(u32);

    impl Panel for Counter {
        fn ui(&mut self, _ui: &mut Ui, cx: &mut PanelContext<'_>) {
            self.0 += 1;
            cx.invoke_with("prim.create", serde_json::json!({ "path": "/A" }));
        }

        fn on_action(&mut self, action: &Invocation, _cx: &mut PanelContext<'_>) -> bool {
            action.id == "counter.reset" && {
                self.0 = 0;
                true
            }
        }

        fn save_state(&self) -> Option<serde_json::Value> {
            Some(self.0.into())
        }
    }

    /// A number typed in a panel and confirmed with Enter does not rename the layer that is
    /// selected there; the next Enter does.
    #[test]
    fn the_enter_that_confirms_a_field_is_not_one_for_the_panel() {
        let ctx = crate::testing::ctx_with_fonts();
        let mut text = String::from("37");
        let mut pass = |events: Vec<egui::Event>, focus: bool| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut state = (false, false);
            let mut out = ctx.run_ui(input, |ui| {
                let field = ui.text_edit_singleline(&mut text);
                if focus {
                    field.request_focus();
                }
                let focused = ui.memory(|m| m.has_focus(field.id));
                state = (focused, panel_key_pressed(ui, egui::Key::Enter));
            });
            out.textures_delta.clear();
            state
        };
        let enter = || {
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        pass(Vec::new(), true);
        assert_eq!(pass(Vec::new(), false), (true, false));
        assert_eq!(pass(enter(), false), (false, false), "confirms the field");
        assert_eq!(pass(Vec::new(), false), (false, false));
        assert_eq!(pass(enter(), false), (false, true), "the panel's");
    }

    #[test]
    fn factory_gets_instance_and_state() {
        let kind = PanelKind::new("Counter", |spawn| {
            let start = spawn.state.and_then(|s| s.as_u64()).unwrap_or(0) as u32;
            assert_eq!(spawn.instance(), Some("b"));
            Box::new(Counter(start))
        })
        .multi_instance();
        let resources = Resources::new();
        let id = PanelId::new("counter:b");
        let state = serde_json::json!(41);
        let mut panel = kind.create(&PanelSpawn {
            id: &id,
            state: Some(&state),
            resources: &resources,
        });
        let stage = Stage::new();
        let author = AuthorId::system();
        let mut requests = PanelRequests::default();
        let ctx = crate::testing::ctx_with_fonts();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let mut cx =
                PanelContext::new(&id, &kind.title, &stage, &author, &resources, &mut requests);
            assert_eq!(panel.tab(&cx).title, "Counter");
            panel.ui(ui, &mut cx);
            assert!(panel.on_action(&Invocation::new("counter.reset"), &mut cx));
            assert!(!panel.on_action(&Invocation::new("other"), &mut cx));
        });
        out.textures_delta.clear();
        assert_eq!(panel.save_state(), Some(serde_json::json!(0)));
        assert_eq!(requests.invocations.len(), 1);
        assert_eq!(requests.invocations[0].id, "prim.create");
    }
}
