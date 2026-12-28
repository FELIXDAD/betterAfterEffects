//! Accessibility labels for the widgets the shell paints itself (accesskit:
//! VoiceOver on macOS, Narrator and UI Automation on Windows; automated tests
//! find widgets the same way). egui's own widgets label themselves; custom ones
//! built from `ui.interact` / `allocate_exact_size` call these.
//!
//! Callers pass display text: fixed strings through [`crate::i18n::tr`], names
//! (layers, panels, workspaces) as they are shown.

use std::collections::HashMap;

use egui::{Response, WidgetInfo, WidgetType};

/// A label with its context, most general first: `["Layer “Solid 1”",
/// "Position", "Time-Vary Stopwatch"]` → "Layer “Solid 1” · Position ·
/// Time-Vary Stopwatch". Empty parts are left out.
pub fn context(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// "Layer 2 “name”" (AE's layer number; two layers may share a name), or
/// "Layer “name”" without a number, translated: the context of a layer's
/// controls.
pub fn layer(number: Option<usize>, name: &str) -> String {
    match number {
        Some(n) => crate::i18n::tr("Layer {n} “{name}”")
            .replace("{n}", &n.to_string())
            .replace("{name}", name),
        None => crate::i18n::tr("Layer “{name}”").replace("{name}", name),
    }
}

/// A control displaying a verbatim value (device name, font, path or code sample).
pub const VERBATIM_VALUE: &str = "verbatim-value";
/// A link that displays the file name and exposes its full path to assistive technology.
pub const FILE_NAME_VALUE: &str = "file-name-value";
/// The selected system output includes the translated default-choice caption.
pub const SYSTEM_OUTPUT: &str = "system-audio-output";
/// The adapter name is followed by the backend and translated adapter kind.
pub const GPU_STATUS: &str = "gpu-status";

/// Identify the source of a value without changing the label or value read by AT.
pub fn value_source(response: &Response, class: &'static str) {
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_class_name(class));
}

/// Accessibility labels for a [`Response`].
pub trait Accessible: Sized {
    /// Name the widget.
    fn labeled(self, kind: WidgetType, label: &str) -> Self;
    /// Name a toggle (switch, tab, tool) and say whether it is on / selected.
    fn labeled_toggle(self, kind: WidgetType, label: &str, on: bool) -> Self;
    /// Name a widget that shows a value (hot numbers, dropdowns, timecodes).
    fn labeled_value(self, kind: WidgetType, label: &str, value: &str) -> Self;
}

/// The fixed labels bae-ui gives its widgets (translated through `tr`).
pub const LABELS: &[&str] = &[
    "Home",
    "Selection Tool",
    "Hand Tool",
    "Zoom Tool",
    "Orbit Around Cursor Tool",
    "Pan Under Cursor Tool",
    "Dolly Towards Cursor Tool",
    "Rotation Tool",
    "Pan Behind (Anchor Point) Tool",
    "Rectangle Tool",
    "Cube Tool",
    "Pen Tool",
    "Horizontal Type Tool",
    "Brush Tool",
    "Clone Stamp Tool",
    "Eraser Tool",
    "Object Matte Tool",
    "Puppet Position Pin Tool",
    "Close",
    "Minimize",
    "Zoom",
    "Resize Panels",
    "Close Panel",
    "Panel Menu",
    "More Panels",
    "Lock",
    "Workspace Menu",
    "Time-Vary Stopwatch",
    "Go to Previous Keyframe",
    "Add or Remove Keyframe at Current Time",
    "Go to Next Keyframe",
    "Expand",
    "Collapse",
    "Color",
    "Search",
    "Layer “{name}”",
    "Layer {n} “{name}”",
    "Close Window",
];

/// Labels egui gives its own widgets, in English only, and ours for them.
const EGUI_LABELS: &[(&str, &str)] = &[("Close window", "Close Window")];

/// Replaces egui's built-in English accessibility labels (the window close
/// button's "Close window") with ours, translated, in every frame's
/// accessibility tree. Installed by [`install`].
struct EguiLabels;

impl egui::Plugin for EguiLabels {
    fn debug_name(&self) -> &'static str {
        "bae-egui-labels"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        let Some(update) = output.platform_output.accesskit_update.as_mut() else {
            return;
        };
        for (_, node) in &mut update.nodes {
            let Some(label) = node.label() else {
                continue;
            };
            if let Some((_, ours)) = EGUI_LABELS.iter().find(|(egui, _)| *egui == label) {
                node.set_label(crate::i18n::tr(ours));
            }
        }
    }
}

/// Accessibility "press" (VoiceOver's VO-Space, automation) acts like a click
/// on the widget. egui moves the keyboard to a text field only from a pointer
/// press, and a press action leaves the keyboard where it was. So text being
/// edited elsewhere (the viewer's Type tool) took what was typed next (#1180).
/// Here, a pressed text field takes the keyboard (as egui's "focus" action
/// does). A press on anything else takes the keyboard away from where it is,
/// as a click elsewhere does: text being edited there ends. The panel pressed
/// in becomes the active one ([`pressed_in`]). Installed by [`install`].
#[derive(Default)]
struct PressActsLikeClick {
    /// Each window's last accessibility tree: where its widgets are, and
    /// which are text fields.
    nodes: HashMap<egui::ViewportId, HashMap<egui::accesskit::NodeId, PressTarget>>,
}

#[derive(Clone, Copy)]
struct PressTarget {
    rect: egui::Rect,
    text_field: bool,
}

/// Where this pass's accessibility presses landed ([`pressed_in`]).
const PRESSED: &str = "bae.a11y.pressed";

/// Accessibility press and focus requests in `events`: (target, is a press).
fn press_or_focus(events: &[egui::Event]) -> impl Iterator<Item = (egui::accesskit::NodeId, bool)> {
    use egui::accesskit::{Action, TreeId};
    events.iter().filter_map(|e| match e {
        egui::Event::AccessKitActionRequest(r)
            if r.target_tree == TreeId::ROOT
                && matches!(r.action, Action::Click | Action::Focus) =>
        {
            Some((r.target_node, r.action == Action::Click))
        }
        _ => None,
    })
}

impl egui::Plugin for PressActsLikeClick {
    fn debug_name(&self) -> &'static str {
        "bae-press-acts-like-click"
    }

    fn input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        let Some(nodes) = self.nodes.get(&input.viewport_id) else {
            return;
        };
        let focus: Vec<egui::Event> = press_or_focus(&input.events)
            .filter(|(node, press)| *press && nodes.get(node).is_some_and(|n| n.text_field))
            .map(|(target_node, _)| {
                egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Focus,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node,
                    data: None,
                })
            })
            .collect();
        input.events.extend(focus);
    }

    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        let presses: Vec<_> = ctx.input(|i| {
            press_or_focus(&i.events)
                .filter_map(|(node, press)| press.then_some(node))
                .collect()
        });
        let nodes = self.nodes.get(&ctx.viewport_id());
        let rects: Vec<egui::Rect> = presses
            .iter()
            .filter_map(|node| Some(nodes?.get(node)?.rect))
            .collect();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(PRESSED), rects));
        for node in presses {
            // After egui's own focus handling of this frame's input: the
            // widget that had the keyboard sees it lost (`lost_focus`).
            if let Some(focused) = ctx.memory(|m| m.focused())
                && focused.accesskit_id() != node
            {
                ctx.memory_mut(|m| m.surrender_focus(focused));
            }
        }
    }

    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        use egui::accesskit::Role;
        let Some(update) = output.platform_output.accesskit_update.as_ref() else {
            return;
        };
        // Every frame while accessibility is on: the map's room is reused.
        let nodes = self.nodes.entry(ctx.viewport_id()).or_default();
        nodes.clear();
        nodes.extend(update.nodes.iter().filter_map(|(id, n)| {
            let b = n.bounds()?;
            let rect = egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            );
            let text_field = matches!(
                n.role(),
                Role::TextInput
                    | Role::MultilineTextInput
                    | Role::SearchInput
                    | Role::PasswordInput
            ) && !n.is_disabled();
            Some((*id, PressTarget { rect, text_field }))
        }));
    }
}

/// Whether an accessibility press landed in `rect` in this pass, as a click
/// would have: the dock makes the panel there the active one. Not a press in a
/// menu or a dialog that lies over `ui` there.
pub fn pressed_in(ui: &egui::Ui, rect: egui::Rect) -> bool {
    let ctx = ui.ctx();
    let pressed = ctx.data(|d| d.get_temp::<Vec<egui::Rect>>(egui::Id::new(PRESSED)));
    pressed.unwrap_or_default().iter().any(|p| {
        let at = p.center();
        rect.contains(at) && ctx.layer_id_at(at) == Some(ui.layer_id())
    })
}

/// Whether assistive technology asked to focus this widget in this frame
/// (VoiceOver with the keyboard following its cursor, automation's "focus").
/// Values that open for typing on a click (hot numbers, timecodes) open on it
/// too, as the next value does on Tab.
pub fn focus_requested(response: &Response) -> bool {
    response.enabled()
        && response
            .ctx
            .input(|i| i.has_accesskit_action_request(response.id, egui::accesskit::Action::Focus))
}

/// Installs the accessibility fixes on `ctx` (once; later calls do nothing).
pub fn install(ctx: &egui::Context) {
    if ctx.plugin_opt::<EguiLabels>().is_none() {
        ctx.add_plugin(EguiLabels);
    }
    if ctx.plugin_opt::<PressActsLikeClick>().is_none() {
        ctx.add_plugin(PressActsLikeClick::default());
    }
}

impl Accessible for Response {
    fn labeled(self, kind: WidgetType, label: &str) -> Self {
        let enabled = self.enabled();
        self.widget_info(|| WidgetInfo::labeled(kind, enabled, label));
        self
    }

    fn labeled_toggle(self, kind: WidgetType, label: &str, on: bool) -> Self {
        let enabled = self.enabled();
        self.widget_info(|| WidgetInfo::selected(kind, enabled, on, label));
        self
    }

    fn labeled_value(self, kind: WidgetType, label: &str, value: &str) -> Self {
        let enabled = self.enabled();
        self.widget_info(|| {
            let mut info = WidgetInfo::labeled(kind, enabled, label);
            info.current_text_value = Some(value.to_owned());
            info
        });
        self
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn egui_labels_are_replaced_by_ours() {
        let ctx = crate::testing::ctx_with_fonts();
        ctx.enable_accesskit();
        super::install(&ctx);
        super::install(&ctx);
        let mut open = true;
        let mut out = None;
        for _ in 0..2 {
            let mut o = ctx.run_ui(Default::default(), |ui| {
                egui::Window::new("W")
                    .open(&mut open)
                    .show(ui.ctx(), |ui| ui.label("x"));
            });
            o.textures_delta.clear();
            out = Some(o);
        }
        let labels: Vec<String> = out
            .unwrap()
            .platform_output
            .accesskit_update
            .expect("accesskit on")
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect();
        assert!(labels.iter().any(|l| l == "Close Window"), "{labels:?}");
        assert!(!labels.iter().any(|l| l == "Close window"), "{labels:?}");
    }

    /// What the accessibility press and focus tests draw: text being edited
    /// (`a`), another text field, a disabled one, a button and a hot number.
    struct Form {
        ctx: egui::Context,
        a: String,
        b: String,
        c: String,
        n: f64,
        ids: Vec<egui::Id>,
    }

    impl Form {
        fn new() -> Self {
            let ctx = crate::testing::ctx_with_fonts();
            ctx.enable_accesskit();
            super::install(&ctx);
            let mut f = Self {
                ctx,
                a: "text".into(),
                b: String::new(),
                c: String::new(),
                n: 3.0,
                ids: Vec::new(),
            };
            f.frame(Vec::new());
            f.ctx.memory_mut(|m| m.request_focus(f.ids[0]));
            f.frame(Vec::new());
            f
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 300.0),
                )),
                events,
                ..Default::default()
            };
            let mut ids = Vec::new();
            let (a, b, c, n) = (&mut self.a, &mut self.b, &mut self.c, &mut self.n);
            let mut out = self.ctx.run_ui(raw, |ui| {
                ids.push(ui.text_edit_singleline(a).id);
                ids.push(ui.text_edit_singleline(b).id);
                ids.push(ui.add_enabled(false, egui::TextEdit::singleline(c)).id);
                ids.push(ui.button("Go").id);
                ids.push(ui.add(crate::widgets::HotNumber::new(n).label("N")).id);
            });
            out.textures_delta.clear();
            self.ids = ids;
        }

        /// An accessibility action on widget `i`, then a frame.
        fn act(&mut self, i: usize, action: egui::accesskit::Action) {
            let target_node = self.ids[i].accesskit_id();
            self.frame(vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node,
                    data: None,
                },
            )]);
            self.frame(Vec::new());
        }

        fn focused(&self) -> Option<egui::Id> {
            self.ctx.memory(|m| m.focused())
        }

        fn type_text(&mut self, text: &str) {
            self.frame(vec![egui::Event::Text(text.into())]);
        }
    }

    /// Accessibility "press" on a text field gives it the keyboard (egui does
    /// so only for a pointer press); a press on anything else takes the
    /// keyboard away from the text being edited, as a click elsewhere does.
    #[test]
    fn a_press_moves_the_keyboard_like_a_click() {
        use egui::accesskit::Action;
        let mut f = Form::new();
        assert_eq!(f.focused(), Some(f.ids[0]));
        f.act(1, Action::Click);
        assert_eq!(f.focused(), Some(f.ids[1]));
        f.type_text("x");
        assert_eq!((f.a.as_str(), f.b.as_str()), ("text", "x"));
        // A press on the button: no text field has the keyboard.
        f.act(3, Action::Click);
        assert_eq!(f.focused(), None);
        f.type_text("y");
        assert_eq!((f.a.as_str(), f.b.as_str()), ("text", "x"));
        // A disabled field does not take it.
        f.ctx.memory_mut(|m| m.request_focus(f.ids[0]));
        f.frame(Vec::new());
        f.act(2, Action::Click);
        assert_ne!(f.focused(), Some(f.ids[2]));
        f.type_text("z");
        assert_eq!((f.a.as_str(), f.c.as_str()), ("text", ""));
        // Pressing the field that has the keyboard keeps it there.
        f.ctx.memory_mut(|m| m.request_focus(f.ids[0]));
        f.frame(Vec::new());
        f.act(0, Action::Click);
        assert_eq!(f.focused(), Some(f.ids[0]));
    }

    /// Accessibility "focus" on a hot number opens it for typing, as a click
    /// or Tab does; the text being edited lets the keyboard go.
    #[test]
    fn focus_opens_a_hot_number_for_typing() {
        let mut f = Form::new();
        f.act(4, egui::accesskit::Action::Focus);
        f.frame(Vec::new());
        assert!(f.ctx.text_edit_focused(), "the number is open for typing");
        assert_ne!(f.focused(), Some(f.ids[0]));
        f.type_text("5");
        f.frame(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        f.frame(Vec::new());
        assert_eq!((f.a.as_str(), f.n), ("text", 5.0));
    }

    #[test]
    fn every_label_has_chinese() {
        let missing: Vec<_> = super::LABELS
            .iter()
            .filter(|l| !crate::i18n::has_translation(l))
            .collect();
        assert!(missing.is_empty(), "no Chinese for {missing:?}");
    }
}
