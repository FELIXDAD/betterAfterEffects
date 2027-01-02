//! A list with a head and rows ([`Kind::List`](super::Kind)): the table says the columns, the craft
//! gives the rows. Only those that are seen are asked for.

use bae_ui::theme::{self, color};
use bae_ui::{Icon, icons, tr};
use egui::{Align2, Id, Rangef, Rect, Sense, Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2};

use super::draw::Draw;
use super::{Is, Part};

/// How high the head is, and a row.
const HEAD: f32 = 22.0;
const ROW: f32 = 22.0;
/// How much further to the right what is in another row is.
const STEP: f32 = 14.0;

/// A line of a list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// What [`Listed`] calls it.
    pub id: String,
    /// One for each column, from the first on; what is missing is empty.
    pub cells: Vec<Cell>,
    /// How many others it is in.
    pub deep: u8,
    /// Others are in it, and whether they are seen.
    pub open: Option<bool>,
    pub selected: bool,
    /// It is grey: it is there, and nothing can be done with it.
    pub off: bool,
}

/// What a row has in a column.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Cell {
    #[default]
    Nothing,
    Text(String),
    Icon(Icon),
    /// A switch: the column's icon while it is on (an eye, a lock), a check without one.
    On(bool),
    /// A switch that is on for some of what the row is about: a dash.
    Partly,
}

impl From<&str> for Cell {
    fn from(text: &str) -> Self {
        Cell::Text(text.to_owned())
    }
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Cell::Text(text)
    }
}

/// What the user did with a list. (To another place they cannot be dragged yet.)
#[derive(Clone, Debug, PartialEq)]
pub enum Listed {
    /// These are selected now, with Ctrl and Shift as everywhere.
    Select(Vec<String>),
    /// Two clicks on one.
    Press(String),
    /// A switch in a row; the row is not selected by that.
    Switch {
        row: String,
        column: &'static str,
        on: bool,
    },
    Open {
        row: String,
        open: bool,
    },
    /// The title of this column: how rows are sorted is the craft's.
    Title(&'static str),
}

/// Where the columns are: those without a width have what the others leave.
fn columns(columns: &[&Part], x: Rangef) -> Vec<Rangef> {
    let given: f32 = columns.iter().map(|c| c.wide).sum();
    let free = columns.iter().filter(|c| c.wide == 0.0).count();
    let each = ((x.span() - given) / free.max(1) as f32).max(40.0);
    let mut at = x.min;
    let one = |c: &&Part| {
        let wide = if c.wide > 0.0 { c.wide } else { each };
        at += wide;
        Rangef::new(at - wide, at)
    };
    columns.iter().map(one).collect()
}

impl Draw<'_, '_> {
    /// `high`: all of it, with the head.
    pub(super) fn list(&mut self, ui: &mut Ui, part: &Part, size: egui::Vec2) {
        let (all, whole) = ui.allocate_exact_size(size, Sense::hover());
        let works = !matches!(self.side.is(self.cx, part), Is::NotDone);
        let titles: Vec<&Part> = part.parts.iter().collect();
        let titled = titles.iter().any(|t| !t.name.is_empty() && !t.bare);
        let columns = columns(&titles, all.x_range());
        let p = ui.painter_at(all);
        p.rect_filled(all, 0.0, color::PANEL);
        p.rect_stroke(
            all,
            0.0,
            Stroke::new(1.0, color::SEPARATOR),
            egui::StrokeKind::Inside,
        );
        let id = ui.id().with((part.id, "list"));
        let mut did = None;
        let mut top = all.top();
        if titled {
            top += HEAD;
            for (i, (title, x)) in titles.iter().zip(&columns).enumerate() {
                let at = Rect::from_x_y_ranges(*x, all.top()..=top);
                let r = ui.interact(at.intersect(all), id.with(("title", i)), Sense::click());
                let name = title.name.get();
                if !title.bare {
                    let place = pos2(at.left() + 8.0, at.center().y);
                    let p = p.with_clip_rect(at.shrink2(vec2(3.0, 0.0)).intersect(all));
                    let font = theme::body();
                    p.text(place, Align2::LEFT_CENTER, name, font, color::TEXT_DIM);
                }
                r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, works, name));
                if r.clicked() && works {
                    did = Some(Listed::Title(title.id));
                }
                if i > 0 {
                    let line = Stroke::new(1.0, color::SEPARATOR);
                    p.vline(at.left(), at.y_range().shrink(4.0), line);
                }
            }
            p.hline(all.x_range(), top, Stroke::new(1.0, color::SEPARATOR));
        }
        // (What is always the same can be there before any of it works.)
        let rows = self.side.rows(self.cx, part);
        let body = Rect::from_min_max(pos2(all.left(), top), all.max).shrink(1.0);
        let place = egui::UiBuilder::new().max_rect(body).id_salt(id);
        ui.scope_builder(place, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let area = egui::ScrollArea::vertical().auto_shrink(false);
            area.show_rows(ui, ROW, rows, |ui, seen| {
                for i in seen {
                    let mut row = self.side.row(self.cx, part, i);
                    row.off |= !works;
                    let size = vec2(body.width(), ROW);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    if let Some(new) = self.row(ui, (part, id), &columns, (i, &row), rect) {
                        did = Some(new);
                    }
                }
            });
        });
        if let Some(did) = did {
            self.side.listed(self.cx, part, did);
        }
        whole.widget_info(|| WidgetInfo::labeled(WidgetType::Other, works, part.name.get()));
        if !works {
            whole.on_hover_text(tr("Not done yet"));
        }
    }

    fn row(
        &self,
        ui: &Ui,
        (part, id): (&Part, Id),
        columns: &[Rangef],
        (i, row): (usize, &Row),
        rect: Rect,
    ) -> Option<Listed> {
        let id = id.with(&row.id);
        let board = self.cx.panel.kind() == "ai.artboards" && bae_ui::suite::enabled(ui.ctx());
        let sense = if row.off {
            Sense::hover()
        } else if board {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let r = ui.interact(rect, id, sense);
        if board
            && r.drag_started()
            && let Ok(path) = bae_model::PrimPath::new(&row.id)
        {
            bae_ui::drag::source(
                &r,
                || bae_ui::drag::Ghost::of(&r, 1),
                || bae_ui::drag::ItemDrag(vec![path]),
            );
        }
        let p = ui.painter_at(rect);
        if row.selected {
            p.rect_filled(rect, 0.0, color::ACCENT_DIM);
        }
        p.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, color::ROW),
        );
        let ink = match (row.off, row.selected) {
            (true, _) => color::TEXT_DISABLED,
            (_, true) => color::TEXT_STRONG,
            _ => color::TEXT,
        };
        let mut did = None;
        let mut said = Vec::new();
        // (The first text has the steps and what opens it before it.)
        let first = row.cells.iter().position(|c| matches!(c, Cell::Text(_)));
        for (n, (x, cell)) in columns.iter().zip(&row.cells).enumerate() {
            let at = Rect::from_x_y_ranges(*x, rect.y_range());
            let middle = Rect::from_center_size(at.center(), vec2(16.0, 16.0));
            match cell {
                Cell::Nothing => {}
                Cell::Text(text) => {
                    let mut left = at.left() + 8.0;
                    if first == Some(n) {
                        left += f32::from(row.deep) * STEP;
                        if let Some(open) = row.open {
                            let arrow = Rect::from_center_size(
                                pos2(left + 3.0, at.center().y),
                                vec2(14.0, 16.0),
                            );
                            let icon = match open {
                                true => Icon::ChevronDown,
                                false => Icon::ChevronRight,
                            };
                            icons::paint(&p, arrow.shrink(2.0), icon, color::ICON);
                            let r = ui.interact(arrow, id.with("open"), Sense::click());
                            let kind = WidgetType::CollapsingHeader;
                            r.widget_info(|| WidgetInfo::selected(kind, true, open, text));
                            if r.clicked() {
                                let (row, open) = (row.id.clone(), !open);
                                did = Some(Listed::Open { row, open });
                            }
                            left += STEP;
                        }
                    }
                    let inside = at.with_max_x(at.right() - 4.0).intersect(rect);
                    let p = p.with_clip_rect(inside);
                    let place = pos2(left, at.center().y);
                    p.text(place, Align2::LEFT_CENTER, text, theme::body(), ink);
                    said.push(text.as_str());
                }
                Cell::Icon(icon) => icons::paint(&p, middle, *icon, ink),
                Cell::On(_) | Cell::Partly => {
                    let on = &(*cell != Cell::On(false));
                    let column = &part.parts[n];
                    if *cell == Cell::Partly {
                        let dash = Rect::from_center_size(middle.center(), vec2(8.0, 1.5));
                        p.rect_filled(dash, 0.0, ink);
                    } else if *on {
                        match &column.icon {
                            Some(icon) => icon.paint(&p, middle, ink),
                            None => icons::paint(&p, middle, Icon::Checkmark, ink),
                        }
                    } else {
                        let empty = middle.shrink(1.0);
                        let line = Stroke::new(1.0, color::SEPARATOR);
                        p.rect_stroke(empty, 2.0, line, egui::StrokeKind::Inside);
                    }
                    let r = ui.interact(middle.expand(2.0), id.with(n), Sense::click());
                    let name = column.name.get();
                    r.widget_info(|| {
                        WidgetInfo::selected(WidgetType::Checkbox, !row.off, *on, name)
                    });
                    if r.on_hover_text(name).clicked() && !row.off {
                        let (row, on) = (row.id.clone(), !on);
                        let column = column.id;
                        did = Some(Listed::Switch { row, column, on });
                    }
                }
            }
        }
        r.widget_info(|| {
            let kind = WidgetType::SelectableLabel;
            WidgetInfo::selected(kind, !row.off, row.selected, said.join(", "))
        });
        if did.is_some() || row.off {
            return did;
        }
        if bae_ui::clicks::double_clicked(&r) {
            return Some(Listed::Press(row.id.clone()));
        }
        r.clicked().then(|| self.selected(ui, part, i, row))
    }

    /// What is selected after a click on row `i`.
    fn selected(&self, ui: &Ui, part: &Part, i: usize, row: &Row) -> Listed {
        // Where the last click was: Shift goes from there on.
        let key = ui.id().with((part.id, "from"));
        let from: Option<usize> = ui.data(|d| d.get_temp(key));
        let keys = ui.input(|i| i.modifiers);
        let rows = self.side.rows(self.cx, part);
        if keys.shift
            && let Some(from) = from
        {
            let all = from.min(i)..=from.max(i).min(rows.saturating_sub(1));
            let ids = all.map(|i| self.side.row(self.cx, part, i));
            return Listed::Select(ids.filter(|r| !r.off).map(|r| r.id).collect());
        }
        ui.data_mut(|d| d.insert_temp(key, i));
        if !keys.command {
            return Listed::Select(vec![row.id.clone()]);
        }
        let all = (0..rows).map(|i| self.side.row(self.cx, part, i));
        let mut ids: Vec<String> = all.filter(|r| r.selected).map(|r| r.id).collect();
        match row.selected {
            true => ids.retain(|id| *id != row.id),
            false => ids.push(row.id.clone()),
        }
        Listed::Select(ids)
    }
}
