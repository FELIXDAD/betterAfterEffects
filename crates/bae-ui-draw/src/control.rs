//! Window ▸ Control: a line below the menus with what is changed most often of what is selected:
//! its paint, its stroke, where it is. Of texts also their size; with nothing selected what the
//! document has.
// Covers in part: `ai:panel/drover control palette plugin`, `ai:menu/drover control palette plugin`: paint, stroke, opacity, align and place; for texts size, leading and tracking; nothing of single anchors, pictures and symbols, cannot be put elsewhere, not compared with Illustrator in a window yet

use bae_model::PrimType;
use bae_ui::keymap::Keymap;
use bae_ui::toolbar::Toolbar;
use bae_ui::{Accessible as _, PanelContext, form};
use bae_ui_panels::table;
use egui::Ui;
use parking_lot::Mutex;

use crate::i18n::tr;
use crate::selected::Selected;
use crate::state::SharedDraw;
use crate::type_panels::TypeSide;
use crate::windows::tables;

/// The line of the Window menu.
pub const TOGGLE: &str = "draw.control_bar";

pub struct ControlBar {
    state: SharedDraw,
    sides: Mutex<Sides>,
}

struct Sides {
    selected: Selected,
    letters: TypeSide,
}

impl ControlBar {
    pub fn new(state: SharedDraw) -> Self {
        let sides = Sides {
            selected: Selected::of(state.clone()),
            letters: TypeSide::new(state.clone(), false),
        };
        ControlBar {
            state,
            sides: Mutex::new(sides),
        }
    }
}

impl Toolbar for ControlBar {
    fn ui(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, _: &Keymap) {
        let (shown, open) = {
            let mut state = self.state.lock();
            (state.prefs.control, state.drawing(cx.stage).is_some())
        };
        if !shown || !open {
            return;
        }
        let mut sides = self.sides.lock();
        let Sides { selected, letters } = &mut *sides;
        selected.look(cx);
        ui.spacing_mut().item_spacing.x = 8.0;
        let what = ui.label(selected.what());
        let _ = what.labeled(egui::WidgetType::Label, selected.what());
        ui.separator();
        // (What is painted next, where nothing is selected.)
        selected.paint(ui, cx, "fill", tr("Fill"));
        selected.paint(ui, cx, "stroke", tr("Stroke"));
        ui.separator();
        let selection = selected.selection().to_vec();
        if selection.is_empty() {
            for (name, does) in [
                ("Document Setup", "ai.document_setup"),
                ("Preferences", crate::prefs::DIALOG),
            ] {
                if form::button_enabled(ui, true, tr(name), 90.0).clicked() {
                    cx.invoke(does);
                }
            }
            return;
        }
        let is_text = |art: &bae_model::PrimPath| {
            let view = cx.stage.prim(art);
            view.is_some_and(|v| v.is_a(&PrimType::ART_TEXT))
        };
        let texts = selection.iter().all(is_text);
        if texts && let Some(bar) = tables().get("ai.control.character") {
            letters.look(cx);
            table::show(ui, cx, bar, letters);
            ui.separator();
        }
        let bar = if texts {
            "ai.control.text"
        } else {
            "ai.control"
        };
        if let Some(bar) = tables().get(bar) {
            table::show(ui, cx, bar, selected);
        }
    }
}

pub const ZH: &[(&str, &str)] = &[("Preferences", "首选项")];
