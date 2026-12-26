//! A project the user may only look at: a shared project they have read-only
//! access to (`docs/spec/sync.md` 7.5). Nothing they do could reach the
//! others, so the app refuses every change (`bae-shell`'s document); this
//! module makes that visible before anything is tried, with one switch:
//!
//! - [`ProjectReadOnly`], an app resource the shell keeps up to date;
//! - menu items that change the project ([`crate::MenuItemSpec::edits_project`])
//!   are greyed while it is set;
//! - panels whose contents change the project
//!   ([`crate::PanelKind::edits_project`]: the Timeline's values and
//!   switches, Effect Controls, Properties …) are drawn [`locked`]: the
//!   shared widgets that change a value ([`crate::widgets::HotNumber`], the
//!   stopwatch, checkboxes, dropdowns, sliders …) are disabled there. Reading
//!   stays possible: selecting, twirling, scrolling, the playhead;
//! - a click on one of those is never silent: it is [`refused`], and the
//!   workbench says why in the status bar.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bae_app::Resources;
use egui::{Id, Ui};

/// The open project may only be read (an app resource; the shell sets it).
#[derive(Clone, Debug, Default)]
pub struct ProjectReadOnly(Arc<AtomicBool>);

impl ProjectReadOnly {
    /// Set it; whether it changed.
    pub fn set(&self, on: bool) -> bool {
        self.0.swap(on, Ordering::Relaxed) != on
    }

    pub fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Whether the app's open project may only be read.
    pub fn of(resources: &Resources) -> bool {
        resources.get::<ProjectReadOnly>().is_some_and(Self::get)
    }
}

/// Where [`with_locked`] keeps its state (the context's temporary data).
const LOCKED: &str = "bae.project_locked";
/// Set by [`refused`] until the workbench takes it.
const REFUSED: &str = "bae.project_locked_click";
/// What the status bar says to a click that would change the project.
pub const READ_ONLY: &str =
    "You can only view this shared project: your access to it is read-only.";

/// What the status bar says to a change of a locked layer (`{name}`).
pub const LAYER_LOCKED: &str = "Layer “{name}” is locked. Unlock it first.";

/// The user tried to change something of a project they may only read: the
/// status bar says so ([`READ_ONLY`]) once this panel is drawn.
pub fn refused(ui: &Ui) {
    ui.data_mut(|d| d.insert_temp(Id::new(REFUSED), true));
}

/// Whether something was [`refused`] since the last call.
pub(crate) fn take_refused(ui: &Ui) -> bool {
    ui.data_mut(|d| d.remove_temp::<bool>(Id::new(REFUSED)))
        .unwrap_or(false)
}

/// Inside a panel that changes the project, while it may only be read:
/// widgets that change it are disabled.
pub fn locked(ui: &Ui) -> bool {
    ui.data(|d| d.get_temp::<bool>(Id::new(LOCKED)))
        .unwrap_or(false)
}

/// Run `add` with the widgets that change the project [`locked`] (`on`) or
/// not, as before afterwards.
pub fn with_locked<R>(ui: &mut Ui, on: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let before = locked(ui);
    ui.data_mut(|d| d.insert_temp(Id::new(LOCKED), on));
    let r = add(ui);
    ui.data_mut(|d| d.insert_temp(Id::new(LOCKED), before));
    r
}

/// Add a widget that changes the project: disabled (greyed, not
/// interactive) while [`locked`], a click on it [`refused`].
pub fn lockable<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    if locked(ui) {
        let shown = ui.add_enabled_ui(false, add);
        if ui.input(|i| i.pointer.primary_clicked())
            && ui.rect_contains_pointer(shown.response.rect)
        {
            refused(ui);
        }
        shown.inner
    } else {
        add(ui)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_is_one_switch_for_the_app() {
        let mut builder = bae_app::AppBuilder::new();
        let flag = ProjectReadOnly::default();
        builder.insert_resource(flag.clone());
        let app = builder.build();
        assert!(!ProjectReadOnly::of(app.resources()));
        assert!(flag.set(true));
        assert!(!flag.set(true));
        assert!(ProjectReadOnly::of(app.resources()));
        let bare = bae_app::AppBuilder::new().build();
        assert!(!ProjectReadOnly::of(bare.resources()));
    }

    /// A checkbox in a locked panel cannot be clicked and is greyed, and the
    /// click is known to be refused; outside the lock (or after it) it works.
    #[test]
    fn locked_widgets_do_not_take_clicks() {
        let ctx = crate::testing::ctx_with_fonts();
        let click = |ctx: &egui::Context, lock: bool| -> (bool, bool, bool) {
            let mut on = false;
            let mut enabled = true;
            let mut told = false;
            let mut pos = egui::Pos2::ZERO;
            // Lay out, then click where the box was.
            for frame in 0..3 {
                let events = if frame == 1 {
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: Default::default(),
                        },
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: Default::default(),
                        },
                    ]
                } else {
                    Vec::new()
                };
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 300.0),
                    )),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    with_locked(ui, lock, |ui| {
                        let r = crate::widgets::checkbox(ui, &mut on, "Lock");
                        pos = r.rect.center();
                        enabled = r.enabled();
                    });
                    assert!(!locked(ui), "the lock ends with its scope");
                    told |= take_refused(ui);
                });
                out.textures_delta.clear();
            }
            (on, enabled, told)
        };
        assert_eq!(click(&ctx, false), (true, true, false));
        assert_eq!(click(&ctx, true), (false, false, true));
    }
}
