//! The list of a document's layers with everything in them, topmost first: eye, lock, name,
//! opened and closed, dragged to another place. What a layer is and what is done to it the craft
//! says ([`LayerSide`]).
//!
//! The tree is laid out flat once when the project changes; only the rows that are seen are
//! drawn.

use std::collections::HashSet;

use bae_model::{PrimPath, Stage};
use bae_ui::i18n::tr;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, PanelContext};
use egui::{
    Align2, Color32, FontId, Modifiers, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2,
};

/// Of a column with a switch.
const SWITCH: f32 = 20.0;
const INDENT: f32 = 12.0;

/// One of the switches at the left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Switch {
    Visible,
    Locked,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub path: PrimPath,
    pub depth: usize,
    pub name: String,
    /// It has a name of its own; else that says what it is.
    pub named: bool,
    /// Whether it has something in it, and that is shown.
    pub open: Option<bool>,
    pub visible: bool,
    pub locked: bool,
    /// What it is in is hidden, or locked.
    pub off: [bool; 2],
    /// The color it is marked with.
    pub color: Color32,
    /// It is only where the one below is: an arrow says so.
    pub clipped: bool,
    /// What of it is not as in the original, or cannot be edited.
    pub lacks: Option<String>,
    /// So many pictures before its name ([`LayerSide::picture`]).
    pub pictures: usize,
}

/// Where something is dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Above(PrimPath),
    Below(PrimPath),
    /// On top of what is in it.
    Into(PrimPath),
}

/// What the layers of a craft are.
pub trait LayerSide {
    /// All rows that are to be seen, topmost first; `open`: those whose contents are.
    fn rows(&mut self, stage: &Stage, open: &HashSet<PrimPath>) -> Vec<Row>;

    fn is_chosen(&self, row: &Row) -> bool;

    fn choose(&mut self, cx: &mut PanelContext<'_>, rows: &[Row], at: usize, keys: Modifiers);

    fn switch(&mut self, cx: &mut PanelContext<'_>, row: &Row, which: Switch, on: bool);

    /// Whether this can be its name (an empty one: that it has none).
    fn can_be_called(&self, _: &Row, name: &str) -> bool {
        !name.is_empty()
    }

    fn rename(&mut self, cx: &mut PanelContext<'_>, row: &Row, name: String);

    /// Its name can be written over.
    fn has_name(&self, _: &Row) -> bool {
        true
    }

    /// What goes when this row is dragged; nothing: it stays.
    fn drags(&self, _: &Row) -> Vec<PrimPath> {
        Vec::new()
    }

    /// Whether something can be dropped into it.
    fn takes(&self, _: &Row) -> bool {
        false
    }

    fn drop_at(&mut self, _: &mut PanelContext<'_>, _: Vec<PrimPath>, _: Target) {}

    /// Let go of while these keys are down.
    fn drop_with(
        &mut self,
        cx: &mut PanelContext<'_>,
        dragged: Vec<PrimPath>,
        to: Target,
        _: Modifiers,
    ) {
        self.drop_at(cx, dragged, to);
    }

    /// How much of a row's right end is the craft's: a circle to select it with, a mark that it is.
    fn tail(&self) -> f32 {
        0.0
    }

    /// Draws that, and does what a click there does.
    fn draw_tail(&mut self, _: &Ui, _: &mut PanelContext<'_>, _: &Row, _: Rect) {}

    /// Draws its `n`th picture.
    fn picture(&mut self, _: &Ui, _: &mut PanelContext<'_>, _: &Row, _n: usize, _: Rect) {}

    fn row_height(&self) -> f32 {
        22.0
    }
}

/// What the panel keeps of it.
#[derive(Default)]
pub struct LayerTree {
    photo: bool,
    open: HashSet<PrimPath>,
    rows: Vec<Row>,
    /// Of which document and at which revision `rows` are.
    of: Option<(PrimPath, u64)>,
    /// The one whose name is being written, and that.
    naming: Option<(PrimPath, String)>,
    /// A switch the pointer goes over with the button down does as the first one did.
    sweeping: Option<(Switch, bool)>,
    /// The click still to come was one already when the button went down.
    pressed: bool,
    /// What is being dragged.
    dragged: Vec<PrimPath>,
}

impl LayerTree {
    /// Shows what is in it.
    pub fn open(&mut self, path: PrimPath) {
        self.open.insert(path);
        self.of = None;
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The layers of `document` in `at`.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        side: &mut dyn LayerSide,
        document: &PrimPath,
        at: Rect,
    ) {
        let of = (document.clone(), cx.stage.revision());
        if self.of.as_ref() != Some(&of) {
            self.rows = side.rows(cx.stage, &self.open);
            self.of = Some(of);
        }
        let (down, released) =
            ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_released()));
        if !down {
            self.sweeping = None;
            self.pressed &= released;
        }
        self.photo = bae_ui::suite::workspace(ui.ctx()).as_deref() == Some("photo");
        let high = if self.photo { 39. } else { side.row_height() };
        let mut target = None;
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.dragged.clear();
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let rows = std::mem::take(&mut self.rows);
            let area = egui::ScrollArea::vertical().auto_shrink(false);
            area.show_rows(ui, high, rows.len(), |ui, seen| {
                for i in seen {
                    let size = vec2(ui.available_width(), high);
                    let (at, _) = ui.allocate_exact_size(size, Sense::hover());
                    self.row(ui, cx, side, &rows, i, at);
                    let line = Stroke::new(1.0, color::SEPARATOR);
                    ui.painter().hline(at.x_range(), at.max.y - 0.5, line);
                    if !self.dragged.is_empty() {
                        target = target.take().or_else(|| over(ui, side, &rows[i], at));
                    }
                }
            });
            self.rows = rows;
        });
        if target.is_some() && bae_ui::suite::enabled(ui.ctx()) {
            bae_ui::drag::accept(ui.ctx());
        }
        if !self.dragged.is_empty() && !down {
            let dragged = std::mem::take(&mut self.dragged);
            if released && let Some(target) = target {
                side.drop_with(cx, dragged, target, ui.input(|i| i.modifiers));
            }
        }
    }

    fn switch(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        side: &mut dyn LayerSide,
        row: &Row,
        which: Switch,
        at: Rect,
    ) {
        let (on, off, icon, says) = match which {
            Switch::Visible => (row.visible, row.off[0], Icon::Eye, "Visibility"),
            Switch::Locked => (row.locked, row.off[1], Icon::Lock, "Lock"),
        };
        let response = ui.interact(
            at,
            ui.id().with((which, row.path.as_str())),
            Sense::click_and_drag(),
        );
        let name = format!("{} · {}", row.name, tr(says));
        let response = response.labeled_toggle(egui::WidgetType::Checkbox, &name, on);
        if on {
            let color = if off {
                color::TEXT_DISABLED
            } else {
                color::ICON
            };
            icons::paint(
                ui.painter(),
                Rect::from_center_size(at.center(), Vec2::splat(14.0)),
                icon,
                color,
            );
        }
        let pressed = ui.input(|i| i.pointer.primary_pressed()) && response.contains_pointer();
        if pressed {
            self.sweeping = Some((which, !on));
            self.pressed = true;
        } else if response.clicked() && !std::mem::take(&mut self.pressed) {
            // (Not with the pointer: a screen reader, a key.)
            side.switch(cx, row, which, !on);
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let over = pointer.is_some_and(|p| at.contains(p));
        let sweeping = self
            .sweeping
            .filter(|(of, to)| *of == which && *to != on && over);
        if let Some((which, to)) = sweeping {
            side.switch(cx, row, which, to);
        }
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        side: &mut dyn LayerSide,
        rows: &[Row],
        i: usize,
        at: Rect,
    ) {
        let row = &rows[i];
        let high = at.height();
        let p = ui.painter().clone();
        let chosen = side.is_chosen(row);
        if chosen {
            let fill = if self.photo {
                Color32::from_gray(108)
            } else {
                color::ACCENT_DIM
            };
            p.rect_filled(at, 0.0, fill);
        }
        let mut x = at.min.x;
        let mut cell = |width: f32| {
            let cell = Rect::from_min_size(pos2(x, at.min.y), vec2(width, high));
            x += width;
            cell
        };
        let (eye, lock) = if self.photo {
            let eye = cell(26.);
            p.vline(
                eye.right(),
                at.y_range(),
                Stroke::new(1., Color32::from_gray(56)),
            );
            (eye, at.with_min_x((at.right() - 24.).max(at.left())))
        } else {
            (cell(SWITCH), cell(SWITCH))
        };
        self.switch(ui, cx, side, row, Switch::Visible, eye);
        self.switch(ui, cx, side, row, Switch::Locked, lock);
        let mark = cell(3.0);
        p.rect_filled(mark.shrink2(vec2(0.0, 1.0)), 0.0, row.color);
        cell(row.depth as f32 * INDENT + 3.0);
        let triangle = cell(if self.photo && row.open.is_none() {
            0.
        } else {
            14.
        });
        if let Some(open) = row.open {
            let id = ui.id().with(("open", row.path.as_str()));
            let name = format!(
                "{} · {}",
                row.name,
                tr(if open { "Collapse" } else { "Expand" })
            );
            let response = ui.interact(triangle, id, Sense::click());
            let response = response.labeled_toggle(egui::WidgetType::CollapsingHeader, &name, open);
            let icon = if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            let on = Rect::from_center_size(triangle.center(), Vec2::splat(12.0));
            icons::paint(&p, on, icon, color::ICON);
            if response.clicked() {
                self.of = None;
                if !self.open.remove(&row.path) {
                    self.open.insert(row.path.clone());
                }
            }
        }
        if row.clipped {
            clip_arrow(&p, cell(14.0));
        }
        for n in 0..row.pictures {
            let side_ = high - 6.0;
            let size = if self.photo {
                vec2(33., side_)
            } else {
                Vec2::splat(side_)
            };
            if self.photo && n > 0 {
                cell(6.);
            }
            let cell = cell(size.x + 6.0);
            let at = Rect::from_center_size(cell.center(), size);
            side.picture(ui, cx, row, n, at);
            if self.photo && chosen && n == 0 {
                p.rect_stroke(
                    at.expand(1.5),
                    0.,
                    Stroke::new(1.5, Color32::WHITE),
                    egui::StrokeKind::Inside,
                );
            }
        }
        let mut rest = Rect::from_min_max(pos2(x + 2.0, at.min.y), at.max);
        if self.photo {
            rest.max.x = lock.left().max(rest.min.x);
        }
        rest.max.x -= side.tail();
        if side.tail() > 0.0 {
            side.draw_tail(ui, cx, row, at.with_min_x(rest.max.x));
        }
        if let Some(lacks) = &row.lacks {
            let mark = Rect::from_min_max(pos2(rest.max.x - 22.0, at.min.y), rest.max);
            rest.max.x = mark.min.x;
            let id = ui.id().with(("lacks", row.path.as_str()));
            let response = ui.interact(mark, id, Sense::hover()).on_hover_text(lacks);
            let color = if response.hovered() {
                color::TEXT_STRONG
            } else {
                color::ICON_DIM
            };
            icons::paint(
                &p,
                Rect::from_center_size(mark.center(), Vec2::splat(13.0)),
                Icon::Info,
                color,
            );
            response.labeled(egui::WidgetType::Label, &format!("{} · {lacks}", row.name));
        }
        if self
            .naming
            .as_ref()
            .is_some_and(|(path, _)| *path == row.path)
        {
            return self.name(ui, cx, side, row, rest);
        }
        let response = ui.interact(
            rest,
            ui.id().with(row.path.as_str()),
            Sense::click_and_drag(),
        );
        let kind = egui::WidgetType::SelectableLabel;
        let response = response.labeled_toggle(kind, &row.name, chosen);
        let color = match (chosen, row.named, row.visible && !row.off[0]) {
            (true, ..) => color::TEXT_STRONG,
            (_, _, false) => color::TEXT_DISABLED,
            (_, true, _) => color::TEXT,
            _ => color::TEXT_DIM,
        };
        let from = Pos2::new(rest.min.x, rest.center().y);
        let clipped = p.with_clip_rect(rest.intersect(ui.clip_rect()));
        clipped.text(
            from,
            Align2::LEFT_CENTER,
            &row.name,
            FontId::proportional(12.0),
            color,
        );
        if response.drag_started() {
            self.dragged = side.drags(row);
            if bae_ui::suite::enabled(ui.ctx()) {
                // A background layer can be referenced even when it cannot be reordered.
                let items = if self.dragged.is_empty() {
                    vec![row.path.clone()]
                } else {
                    self.dragged.clone()
                };
                let count = items.len();
                bae_ui::drag::source(
                    &response,
                    || bae_ui::drag::Ghost::of(&response, count),
                    || bae_ui::drag::ItemDrag(items),
                );
            }
        }
        if bae_ui::clicks::double_clicked(&response) && side.has_name(row) {
            let name = if row.named {
                row.name.clone()
            } else {
                String::new()
            };
            self.naming = Some((row.path.clone(), name));
        } else if response.clicked() {
            let keys = ui.input(|i| i.modifiers);
            side.choose(cx, rows, i, keys);
            if bae_ui::suite::enabled(ui.ctx()) {
                bae_ui::suite::select_for_copy(ui.ctx(), row.path.clone());
            }
        }
    }

    fn name(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        side: &mut dyn LayerSide,
        row: &Row,
        at: Rect,
    ) {
        let Some((_, name)) = &mut self.naming else {
            return;
        };
        let id = ui.id().with("name");
        let edit = egui::TextEdit::singleline(name)
            .id(id)
            .desired_width(at.width());
        let room = ((at.height() - 20.0) / 2.0).max(1.0);
        let response = ui.put(at.shrink2(vec2(0.0, room)), edit);
        let response = response.labeled(egui::WidgetType::TextEdit, tr("Name"));
        let left = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if response.lost_focus() {
            let name = name.trim().to_owned();
            if !left && name != row.name && side.can_be_called(row, &name) {
                side.rename(cx, row, name);
            }
            self.naming = None;
        } else if !response.has_focus() {
            response.request_focus();
        }
    }
}

/// Where what is dragged goes if it is let go over this row; and shows it.
fn over(ui: &Ui, side: &dyn LayerSide, row: &Row, at: Rect) -> Option<Target> {
    let pointer = ui.input(|i| i.pointer.interact_pos())?;
    if !at.contains(pointer) {
        return None;
    }
    let part = (pointer.y - at.min.y) / at.height();
    let into = side.takes(row) && (0.3..0.7).contains(&part);
    let line = Stroke::new(2.0, color::ACCENT);
    if into {
        let p = ui.painter();
        p.rect_stroke(at.shrink(1.0), 1.0, line, egui::StrokeKind::Inside);
        return Some(Target::Into(row.path.clone()));
    }
    let y = if part < 0.5 { at.min.y } else { at.max.y };
    ui.painter().hline(at.x_range(), y, line);
    Some(match part < 0.5 {
        true => Target::Above(row.path.clone()),
        false => Target::Below(row.path.clone()),
    })
}

fn clip_arrow(p: &egui::Painter, at: Rect) {
    let c = at.center();
    let line = Stroke::new(1.2, color::ICON);
    p.line_segment([c + vec2(3.0, -4.0), c + vec2(-2.0, -4.0)], line);
    p.line_segment([c + vec2(-2.0, -4.0), c + vec2(-2.0, 4.0)], line);
    p.line_segment([c + vec2(-4.5, 1.5), c + vec2(-2.0, 4.0)], line);
    p.line_segment([c + vec2(0.5, 1.5), c + vec2(-2.0, 4.0)], line);
}

/// A button of the foot of the panel, from the right on.
pub struct Foot<'u> {
    step: f32,
    ui: &'u Ui,
    x: f32,
    middle: f32,
}

impl<'u> Foot<'u> {
    /// With a line above and `text` at the left.
    pub fn new(ui: &'u Ui, at: Rect, text: &str) -> Self {
        let p = ui.painter();
        p.hline(at.x_range(), at.min.y, Stroke::new(1.0, color::SEPARATOR));
        p.text(
            pos2(at.min.x + 6.0, at.center().y),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(11.0),
            color::TEXT_DIM,
        );
        let spread = bae_ui::suite::workspace(ui.ctx()).as_deref() == Some("photo");
        Foot {
            step: if spread {
                (at.width() / 11.5).clamp(22., 27.)
            } else {
                22.
            },
            ui,
            x: at.max.x - if spread { 13. } else { 6. },
            middle: at.center().y,
        }
    }

    pub fn button(&mut self, icon: Icon, says: &str, enabled: bool) -> Response {
        self.painted(says, enabled, &|p, at, color| {
            icons::paint(p, at, icon, color);
        })
    }

    /// Whose picture is `paint`ed in this color.
    pub fn painted(
        &mut self,
        says: &str,
        enabled: bool,
        paint: &dyn Fn(&egui::Painter, Rect, Color32),
    ) -> Response {
        self.x -= self.step;
        let at = Rect::from_min_size(pos2(self.x, self.middle - 10.0), Vec2::splat(20.0));
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = self.ui.interact(at, self.ui.id().with(says), sense);
        let color = match (enabled, response.hovered()) {
            (false, _) => color::TEXT_DISABLED,
            (_, true) => color::TEXT_STRONG,
            _ => color::ICON,
        };
        paint(self.ui.painter(), at.shrink(3.0), color);
        let response = response.on_hover_text(tr(says));
        response.labeled(egui::WidgetType::Button, tr(says))
    }
}
