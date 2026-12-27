//! Helpers for tests that run the UI headless, in this crate and in the crates built
//! on it.
//!
//! egui's bundled fonts are off (see [`theme::system_ui_fonts`]), so an
//! `egui::Context::default()` has no fonts: text lays out empty, and a text edit's
//! selection collapses to nothing. Tests take their context from [`ctx_with_fonts`]
//! instead, which gets the fonts the app's window gets.

use crate::theme;

/// An egui context with the UI's system fonts installed, as the app installs them
/// before its first frame ([`theme::install_fonts`]).
///
/// The fonts load on the calling thread (once per process, cached), not on the
/// background thread the app starts with [`theme::prefetch_system_ui_fonts`], so
/// the first pass run on the returned context already has them.
pub fn ctx_with_fonts() -> egui::Context {
    let ctx = egui::Context::default();
    theme::install_fonts(&ctx);
    ctx
}

/// For a harness that creates its own context and runs the first pass at once
/// (egui_kittest's `Harness::builder().build_ui_state(..)`), where
/// [`ctx_with_fonts`] cannot be used. Call it first in the harness's UI closure:
/// on the context's first pass it installs the UI fonts, which take effect from the
/// next pass, and discards this pass, so egui runs it again with the fonts; the
/// caller draws nothing and returns when it gets `true`. kittest's first pass has
/// no input, so the discarded pass loses no events.
pub fn first_pass_installs_fonts(ctx: &egui::Context) -> bool {
    let installed = egui::Id::new("bae_ui::testing::fonts_installed");
    if ctx.data(|d| d.get_temp::<bool>(installed)).is_some() {
        return false;
    }
    ctx.data_mut(|d| d.insert_temp(installed, true));
    theme::install_fonts(ctx);
    ctx.request_discard("bae_ui::testing: UI fonts installed");
    true
}

/// What egui says in a picture about controls that have the same ID (in red, in debug builds
/// only): a click would go to the wrong one. Nothing, where all is right. Of a second pass or a
/// later one: a first one may only find out how large things are.
pub fn clashes(output: &egui::FullOutput) -> Vec<String> {
    fn see(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Vec(all) => all.iter().for_each(|s| see(s, out)),
            egui::Shape::Text(text) if text.galley.text().contains(" use of ") => {
                let at = text.pos;
                out.push(format!("{} at {at:?}", text.galley.text()));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for shape in &output.shapes {
        see(&shape.shape, &mut out);
    }
    out
}

/// The lines `draw` puts in a menu, as screen readers get them: each
/// button, checkbox or radio line's title (a submenu's arrow left out),
/// whether it can be chosen and its check mark, top to bottom. Separators
/// are not lines. For checking a menu's system-menu lines
/// ([`crate::native_menu::top_lines`]) against the drawn ones.
pub fn drawn_menu_lines(
    ctx: &egui::Context,
    mut draw: impl FnMut(&mut egui::Ui),
) -> Vec<crate::native_menu::MenuLine> {
    use egui::accesskit::{Role, Toggled};
    ctx.enable_accesskit();
    let input = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 2000.0),
        )),
        ..Default::default()
    };
    // The second pass: a first one may be a sizing pass, where nothing can
    // be clicked (all lines would read greyed).
    let mut update = None;
    for _ in 0..2 {
        let mut output = ctx.run_ui(input(), |ui| draw(ui));
        output.textures_delta.clear();
        update = output.platform_output.accesskit_update;
    }
    let Some(update) = update else {
        return Vec::new();
    };
    let mut lines: Vec<(f64, f64, crate::native_menu::MenuLine)> = update
        .nodes
        .iter()
        .filter(|(_, n)| {
            matches!(
                n.role(),
                Role::Button | Role::CheckBox | Role::RadioButton | Role::MenuItem
            )
        })
        .map(|(_, n)| {
            let (y, x) = n.bounds().map_or((0.0, 0.0), |b| (b.y0, b.x0));
            let label = n.label().unwrap_or_default();
            let label = label.trim_end_matches(crate::widgets::SUBMENU_ARROW).trim();
            let line = crate::native_menu::MenuLine {
                label: label.to_owned(),
                enabled: !n.is_disabled(),
                checked: n.toggled().map(|t| t == Toggled::True),
            };
            (y, x, line)
        })
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    lines.into_iter().map(|(_, _, l)| l).collect()
}

#[cfg(test)]
mod tests {
    fn first_pass_text_width(ctx: &egui::Context) -> f32 {
        let mut width = 0.0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            width = ui.label("Ag 中").rect.width();
        });
        out.textures_delta.clear();
        width
    }

    #[test]
    fn the_first_pass_lays_text_out_with_the_ui_fonts() {
        let width = first_pass_text_width(&super::ctx_with_fonts());
        assert!(width > 10.0, "text laid out {width} wide");
    }

    /// What the helper is for: without it a test's text has no width.
    #[test]
    fn a_default_context_lays_text_out_empty() {
        let width = first_pass_text_width(&egui::Context::default());
        assert_eq!(width, 0.0);
    }

    /// The first pass that draws, in the run that installed the fonts, has them;
    /// later runs draw at once.
    #[test]
    fn the_first_drawn_pass_has_fonts_when_installed_on_the_first_pass() {
        let ctx = egui::Context::default();
        let mut widths = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                if super::first_pass_installs_fonts(ui.ctx()) {
                    return;
                }
                widths.push(ui.label("Ag 中").rect.width());
            });
            out.textures_delta.clear();
        }
        assert_eq!(widths.len(), 2, "one drawn pass per run: {widths:?}");
        assert!(widths.iter().all(|w| *w > 10.0), "{widths:?}");
    }
}
