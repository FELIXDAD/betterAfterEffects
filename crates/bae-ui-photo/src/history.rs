//! The History panel: the steps one did in the project, to go back to any of them. It is the undo,
//! seen as a list; everybody who works on the document has their own.

use bae_photo::query;
use bae_ui::action::ids;
use bae_ui::i18n::tr;
use bae_ui::icons::Icon;
use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, PanelContext, PanelSpawn};
use bae_ui_panels::layer_tree::Foot;
use bae_ui_panels::table::{Is, Part, Side, Step, Value};
use egui::{Align2, Rect, Sense, Shape, Stroke, Ui, WidgetType, pos2, vec2};

use crate::state::{self, SharedPhoto};

pub const HISTORY: &str = "ps.history";
const FOOT: f32 = 26.0;
const ROW: f32 = 22.0;
/// Where the names begin: before them is the mark of the state that is shown.
const NAME: f32 = 24.0;

pub struct History {
    state: SharedPhoto,
    /// How many steps there were when it was drawn last: at a new one the end is shown.
    count: usize,
}

impl History {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        History {
            state: state::of(spawn.resources),
            count: 0,
        }
    }

    fn list(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, at: Rect) {
        let photo = self.state.lock().photo(cx.stage);
        let first = photo
            .and_then(|p| query::photo_info(cx.stage, &p))
            .map(|i| i.name);
        let [done, undone] = cx.stage.steps(cx.author);
        let now = done.len();
        // The first is how the document was before all of them.
        let first = first.unwrap_or_else(|| tr("Open").to_owned());
        let labels = done
            .into_iter()
            .chain(undone)
            .map(|label| tr(label).to_owned());
        let rows: Vec<String> = std::iter::once(first).chain(labels).collect();
        let grew = rows.len() != self.count;
        self.count = rows.len();
        let mut to = None;
        let build = egui::UiBuilder::new().max_rect(at);
        ui.scope_builder(build, |ui| {
            let area = egui::ScrollArea::vertical()
                .auto_shrink(false)
                .id_salt("steps");
            area.show_viewport(ui, |ui, seen| {
                ui.set_height(rows.len() as f32 * ROW);
                let begin = ui.min_rect().min;
                let from = (seen.min.y / ROW).floor().max(0.0) as usize;
                let until = ((seen.max.y / ROW).ceil() as usize).min(rows.len());
                for (n, label) in rows.iter().enumerate().take(until).skip(from) {
                    let corner = pos2(begin.x, begin.y + n as f32 * ROW);
                    let row = Rect::from_min_size(corner, vec2(ui.available_width(), ROW));
                    if self.row(ui, row, n, label, now) {
                        to = Some(n);
                    }
                }
                if grew {
                    let corner = pos2(begin.x, begin.y + now as f32 * ROW);
                    ui.scroll_to_rect(Rect::from_min_size(corner, vec2(1.0, ROW)), None);
                }
            });
        });
        // As many steps as there are between: each is one as if it were done with the keys.
        if let Some(to) = to {
            let (id, count) = match to < now {
                true => (ids::UNDO, now - to),
                false => (ids::REDO, to - now),
            };
            (0..count).for_each(|_| cx.invoke(id));
        }
    }

    fn row(&self, ui: &Ui, row: Rect, n: usize, label: &str, now: usize) -> bool {
        let response = ui.interact(row, ui.id().with(n), Sense::click());
        let response = response.labeled(WidgetType::SelectableLabel, label);
        let p = ui.painter();
        if n == now {
            p.rect_filled(row, 0.0, color::ROW_SELECTED);
            // The mark is at the state that is shown.
            let c = pos2(row.left() + 10.0, row.center().y);
            let mark = vec![
                c + vec2(-4.0, -5.0),
                c + vec2(5.0, 0.0),
                c + vec2(-4.0, 5.0),
            ];
            p.add(Shape::convex_polygon(mark, color::ICON, Stroke::NONE));
        } else if response.hovered() {
            p.rect_filled(row, 0.0, color::HOVER);
        }
        // What was undone is grey: a new step takes its place.
        let ink = if n > now {
            color::TEXT_DISABLED
        } else {
            color::TEXT
        };
        let at = pos2(row.left() + NAME, row.center().y);
        let text = p.with_clip_rect(row.intersect(ui.clip_rect()));
        text.text(at, Align2::LEFT_CENTER, label, theme::font(12.0), ink);
        response.clicked()
    }
}

impl Side for History {
    fn is(&self, _: &PanelContext<'_>, _: &Part) -> Is {
        Is::NotDone
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Value, _: Step) {}

    // Covers in part: `ps:panel/static.history`: no snapshots, no document from a state
    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, control: &Part) -> bool {
        if control.id != "steps" {
            return false;
        }
        let whole = ui.available_rect_before_wrap();
        let foot = Rect::from_min_max(pos2(whole.min.x, whole.max.y - FOOT), whole.max);
        let list = Rect::from_min_max(whole.min, pos2(whole.max.x, foot.min.y));
        self.list(ui, cx, list);
        let not_yet = tr("Not done yet");
        let mut foot = Foot::new(ui, foot, "");
        foot.button(Icon::Trash, "Delete current state", false)
            .on_hover_text(not_yet);
        foot.button(Icon::Snapshot, "Create new snapshot", false)
            .on_hover_text(not_yet);
        foot.button(Icon::Add, "Create new document from current state", false)
            .on_hover_text(not_yet);
        ui.allocate_rect(whole, Sense::hover());
        true
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Delete current state", "删除当前状态"),
    ("Create new snapshot", "创建新快照"),
    (
        "Create new document from current state",
        "从当前状态创建新文档",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use bae_app::Resources;
    use bae_model::{AuthorId, OwnStep, Stage};
    use bae_ui::testing::{clashes, ctx_with_fonts};
    use bae_ui::{PanelId, PanelRequests};
    use egui::Pos2;
    use std::sync::Arc;

    /// A click on a step goes there, however many are between.
    #[test]
    fn a_click_goes_back_to_a_step_or_forward() {
        let me = AuthorId::new("user:me").unwrap();
        let mut stage = Stage::new();
        for n in 0..6 {
            stage.push_own_step(&me, &format!("step {n}"), OwnStep(Arc::new(())));
        }
        stage.undo_with(&me, &mut |_| true);
        // Now five are done and one is undone: the first row is the document before all.
        let (resources, id) = (Resources::new(), PanelId::new(HISTORY));
        let mut history = History::new(&PanelSpawn {
            id: &id,
            state: None,
            resources: &resources,
        });
        let ctx = ctx_with_fonts();
        let mut frame = |events: Vec<egui::Event>| {
            let mut requests = PanelRequests::default();
            let mut cx = PanelContext::new(&id, "History", &stage, &me, &resources, &mut requests);
            let area = Rect::from_min_size(Pos2::ZERO, vec2(250.0, 300.0));
            let input = egui::RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| history.list(ui, &mut cx, area));
            assert_eq!(clashes(&output), Vec::<String>::new());
            output.textures_delta.clear();
            requests
                .invocations
                .into_iter()
                .map(|i| i.id)
                .collect::<Vec<_>>()
        };
        let mut click = |row: usize| {
            let pos = pos2(60.0, (row as f32 + 0.5) * ROW);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![egui::Event::PointerMoved(pos)]);
            frame(vec![button(true)]);
            frame(vec![button(false)])
        };
        assert_eq!(click(2), [ids::UNDO; 3]);
        assert_eq!(click(6), [ids::REDO]);
        assert_eq!(click(5), Vec::<String>::new());
        assert_eq!(click(0), [ids::UNDO; 5]);
    }
}
