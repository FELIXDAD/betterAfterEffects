//! Accessibility labels for the widgets the shell paints itself (accesskit:
//! VoiceOver on macOS, Narrator and UI Automation on Windows; automated tests
//! find widgets the same way). egui's own widgets label themselves; custom ones
//! built from `ui.interact` / `allocate_exact_size` call these.
//!
//! Callers pass display text: fixed strings through [`crate::i18n::tr`], names
//! (layers, panels, workspaces) as they are shown.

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

/// Installs the accessibility fixes on `ctx` (once; later calls do nothing).
pub fn install(ctx: &egui::Context) {
    if ctx.plugin_opt::<EguiLabels>().is_none() {
        ctx.add_plugin(EguiLabels);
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

    #[test]
    fn every_label_has_chinese() {
        let missing: Vec<_> = super::LABELS
            .iter()
            .filter(|l| !crate::i18n::has_translation(l))
            .collect();
        assert!(missing.is_empty(), "no Chinese for {missing:?}");
    }
}
