//! The empty places of the Timeline (docs/reference/ae/interaction/empty-places.md):
//! what of the rows no name, switch, value, bar or keyframe takes, and what is
//! below them.

use super::*;

impl TimelinePanel {
    /// The outline and the time graph, under everything that is drawn on them:
    /// a press deselects all, a drag draws a box, the right button opens AE 26's
    /// comp menu (New ▸, Composition Settings, Preview ▸ …) and leaves the
    /// selection. A press beside an open menu only closes it.
    ///
    /// Called before the rows: what they put here lies over it. Both sides take
    /// clicks and drags, so nothing beside the pointer is hit in their stead
    /// (egui reaches 5 points far, into the next row). To egui a press on a
    /// control that only takes clicks is one on what takes drags under it, too:
    /// the clicks have a widget of their own, which tells whether the place was
    /// empty.
    pub(super) fn empty_places(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        info: &CompInfo,
        outline: Rect,
        graph: Rect,
    ) {
        let places = [
            (outline, "outline_bg", "Timeline Layer List"),
            (graph, "graph_bg", "Time Graph"),
        ];
        let menu = egui::Popup::is_any_open(ui.ctx());
        let down = ui.input(|i| i.pointer.primary_pressed());
        if down {
            self.empty_press = None;
        }
        // The Graph Editor has its own.
        for (rect, id, name) in places.into_iter().take(2 - usize::from(self.graph_mode)) {
            let under = ui
                .interact(rect, ui.id().with(id), Sense::click_and_drag())
                .labeled(egui::WidgetType::Other, tr(name));
            let bg = ui.interact(rect, under.id.with("click"), Sense::CLICK);
            let press = down && bg.is_pointer_button_down_on() && !menu;
            if press {
                self.empty_press = Some(id);
            }
            // From where the button went down, not where the drag was recognised
            // (a few points later), or a tight marquee misses keys there (#551).
            if under.drag_started_by(egui::PointerButton::Primary)
                && self.empty_press == Some(id)
                && let Some(origin) = ui
                    .input(|i| i.pointer.press_origin())
                    .or_else(|| under.interact_pointer_pos())
            {
                let mode = MarqueeMode::of(ui.input(|i| i.modifiers));
                let base = MarqueeBase::of(&session.lock());
                self.drag = Some(if id == "graph_bg" {
                    Drag::Marquee { origin, mode, base }
                } else {
                    Drag::LayerMarquee { origin, mode, base }
                });
            }
            let mods = ui.input(|i| i.modifiers);
            let plain = !mods.shift && !mods.command;
            // (Without a pointer, by a screen reader, it is the one with the name.)
            let click = (bg.clicked() || under.clicked()) && !menu;
            if (press && plain) || click {
                let mut s = session.lock();
                if plain {
                    s.deselect_all();
                } else if id == "outline_bg" {
                    click_with(&mut s, cx.stage, mods.shift);
                } else if !mods.shift {
                    s.selected_keys.clear();
                }
            }
            let mut chosen = None;
            crate::common::context_menu(&bg, &mut |ui| {
                chosen = crate::context_menu::show(ui, cx, crate::context_menu::TIMELINE_BLANK);
            });
            if chosen == Some("Rename") {
                rename_comp(cx, session, &info.path);
            }
        }
    }
}

/// A click on an empty place of the outline with Shift or Cmd/Ctrl, as AE 26.0 on
/// Windows takes it: Shift deselects what is selected in the layers, and the
/// layers nothing else is selected in; Cmd/Ctrl deselects the groups (masks,
/// effects …) alone.
fn click_with(s: &mut Session, stage: &Stage, shift: bool) {
    if shift {
        let group = |id: &String| PrimPath::new(id.split('#').next()?).ok();
        let paths = (s.selected_props.iter().map(|(p, _)| p.clone()))
            .chain(s.selected_keys.iter().map(|k| k.path.clone()))
            .chain(s.selected_groups.iter().filter_map(group));
        let within: HashSet<PrimPath> = paths
            .filter_map(|p| query::owning_layer(stage, &p))
            .collect();
        s.selected_layers.retain(|l| within.contains(l));
        s.selected_props.clear();
        s.selected_keys.clear();
    }
    s.selected_groups.clear();
    s.selected_effects.clear();
}
