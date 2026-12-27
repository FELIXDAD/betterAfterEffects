//! Markers: what the keys do with them, how they look on a ruler and on a clip, how they are
//! dragged, and the panel that lists them.

use std::collections::HashSet;

use bae_edit::query::{self, Marker};
use bae_edit::{Timeline, nearest_frame};
use bae_model::{PrimPath, Stage, Time};
use bae_ui::theme::{self, color as colors};
use bae_ui::{Invocation, Panel, PanelContext, tr};
use egui::{
    Align2, Color32, Key, Painter, Rangef, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use serde_json::json;

use crate::actions;
use crate::dialogs;
use crate::habits::Habits;
use crate::pictures::Pictures;
use crate::session::{Deck, EditSession, SharedEdit};
use crate::timecode::timecode;

/// Whose markers the keys are for, and which time of theirs it is now: of the clips that are
/// selected at the playhead those of their sources, else those of what is in front.
fn here(session: &EditSession, stage: &Stage) -> Vec<(PrimPath, Time)> {
    let (Some(t), Some(front)) = (session.timeline(), &session.active) else {
        return Vec::new();
    };
    let now = session.playhead();
    let mut out: Vec<(PrimPath, Time)> = Vec::new();
    if session.deck == Deck::Program {
        for clip in session.chosen() {
            let Some((_, clip)) = t.clip(&clip).filter(|(_, c)| c.place.contains(now)) else {
                continue;
            };
            let Some(source) = &clip.source else { continue };
            let whose = query::marked(stage, source);
            // (A picture and its sound are of one source.)
            if out.iter().all(|(known, _)| *known != whose) {
                out.push((whose, clip.place.clip_time(now)));
            }
        }
    }
    if out.is_empty() {
        out.push((query::marked(stage, front), now));
    }
    out
}

/// The markers of what is in front, from the first to the last, and the one that is meant: the
/// one that is selected, else the one at the playhead.
pub(crate) fn in_front(session: &EditSession, stage: &Stage) -> (Vec<Marker>, Option<PrimPath>) {
    let (Some(front), Some(t)) = (&session.active, session.timeline()) else {
        return Default::default();
    };
    let mut all = session
        .markers
        .of(stage, &query::marked(stage, front))
        .to_vec();
    all.sort_by_key(|m| m.time);
    let near = t.sequence.frame_rate.frame_duration().0;
    let now = session.playhead();
    let here = |m: &&Marker| (m.time - now).0.abs() * 2 < near;
    let selected = session.marked.iter().min().cloned();
    let meant = selected.or_else(|| all.iter().find(here).map(|m| m.path.clone()));
    (all, meant)
}

/// `edit.marker`.
pub(crate) fn run(session: &mut EditSession, what: &str, cx: &mut PanelContext<'_>) {
    let Some(t) = session.timeline().cloned() else {
        return;
    };
    let rate = t.sequence.frame_rate;
    let frame = rate.frame_duration();
    let own = here(session, cx.stage);
    let at = |stage: &Stage, (whose, now): &(PrimPath, Time)| -> Vec<Marker> {
        let all = session.markers.of(stage, whose);
        let near = |m: &&Marker| (m.time - *now).0.abs() * 2 < frame.0;
        all.iter().filter(near).cloned().collect()
    };
    match what {
        "add" => {
            for one in own {
                // A second time at the same place it is the one there that is meant.
                if let Some(there) = at(cx.stage, &one).first() {
                    session.marked = HashSet::from([there.path.clone()]);
                    cx.invoke(dialogs::MARKER);
                    return;
                }
                cx.invoke_with("marker.add", json!({"owner": one.0, "time": one.1}));
            }
        }
        "next" | "previous" => {
            // (Of a clip: where they are in the sequence.)
            let now = session.playhead();
            let all = listed(session, cx.stage, &t, own.first().map(|(p, _)| p));
            let times = all.iter().map(|m| m.at);
            let to = match what {
                "next" => times.filter(|at| *at > now).min(),
                _ => times.filter(|at| *at < now).max(),
            };
            if let Some(to) = to {
                session.go_to(to);
            }
        }
        _ => {
            let mut gone: Vec<PrimPath> = match what {
                "clear_all" => {
                    let all = own.iter().map(|(p, _)| session.markers.of(cx.stage, p));
                    all.flat_map(|all| all.iter().map(|m| m.path.clone()).collect::<Vec<_>>())
                        .collect()
                }
                _ if session.marked.is_empty() => {
                    let all = own.iter().flat_map(|one| at(cx.stage, one));
                    all.map(|m| m.path).collect()
                }
                _ => session.marked.iter().cloned().collect(),
            };
            gone.sort_unstable();
            if !gone.is_empty() {
                cx.invoke_with("marker.delete", json!({"markers": gone}));
            }
            session.marked.clear();
        }
    }
}

/// A marker where it is in what is in front.
#[derive(Clone)]
pub(crate) struct Placed {
    pub marker: Marker,
    pub at: Time,
}

/// Those of the sequence in front, or of its clips that show `whose`.
pub(crate) fn listed(
    session: &EditSession,
    stage: &Stage,
    t: &Timeline,
    whose: Option<&PrimPath>,
) -> Vec<Placed> {
    let front = session.active.as_ref().map(|p| query::marked(stage, p));
    if whose == front.as_ref() || whose.is_none() {
        let own = front.map(|p| session.markers.of(stage, &p));
        let own = own.iter().flat_map(|all| all.iter());
        let own = own.map(|m| Placed {
            at: m.time,
            marker: m.clone(),
        });
        return own.collect();
    }
    let clips = t.clips().map(|(_, c)| c).filter(|c| {
        let of = c.source.as_ref().map(|s| query::marked(stage, s));
        of.as_ref() == whose && session.selected.contains(&c.path)
    });
    clips.flat_map(|c| on_clip(session, stage, c)).collect()
}

/// The markers of a clip's source as far as the clip shows them.
pub(crate) fn on_clip(session: &EditSession, stage: &Stage, clip: &query::Clip) -> Vec<Placed> {
    let Some(source) = &clip.source else {
        return Vec::new();
    };
    let all = session.markers.of(stage, source);
    let placed = all.iter().filter_map(|m| {
        let at = clip.place.time_of(m.time);
        clip.place.contains(at).then(|| Placed {
            at,
            marker: m.clone(),
        })
    });
    placed.collect()
}

pub(crate) fn color(habits: &Habits, marker: &Marker) -> Color32 {
    habits.markers[marker.label % habits.markers.len()].0
}

/// A marker with its point at `x`, `bottom`, and how long it lasts to its right.
pub(crate) fn draw(p: &Painter, (x, end): (f32, f32), bottom: f32, color: Color32, on: bool) {
    if end > x + 2.0 {
        let long = Rect::from_x_y_ranges(x..=end, bottom - 9.0..=bottom - 4.0);
        p.rect_filled(long, 0.0, color.gamma_multiply(0.6));
    }
    let shape = [
        (-4.0, -12.0),
        (4.0, -12.0),
        (4.0, -4.0),
        (0.0, 0.0),
        (-4.0, -4.0),
    ];
    let shape = shape.map(|(dx, dy)| pos2(x + dx, bottom + dy)).to_vec();
    let line = match on {
        true => Stroke::new(1.5, colors::TEXT_STRONG),
        false => Stroke::new(1.0, Color32::from_black_alpha(160)),
    };
    p.add(Shape::convex_polygon(shape, color, line));
}

/// Markers that are dragged along a ruler, and how far they came.
pub(crate) struct Dragged {
    markers: Vec<PrimPath>,
    from: f32,
    by: Time,
}

/// A ruler that shows markers: which times are where on it.
pub(crate) struct Ruler<'a> {
    pub area: Rect,
    /// Where the points of the markers are.
    pub bottom: f32,
    pub x: &'a dyn Fn(Time) -> f32,
    /// How long so many points are.
    pub long: &'a dyn Fn(f32) -> Time,
}

/// The markers of what is in front on its ruler: pressed they are selected and the playhead
/// goes there, dragged they move.
pub(crate) fn on_ruler(
    ui: &Ui,
    cx: &mut PanelContext<'_>,
    session: &mut EditSession,
    ruler: &Ruler<'_>,
    dragged: &mut Option<Dragged>,
) {
    let (Some(front), Some(t)) = (session.active.clone(), session.timeline()) else {
        return;
    };
    let rate = t.sequence.frame_rate;
    let all = session.markers.of(cx.stage, &front);
    let p = ui.painter_at(ruler.area.expand2(vec2(5.0, 0.0)));
    let seen = ruler.area.x_range().expand(6.0);
    let mut last = f32::NEG_INFINITY;
    let now = ui.input(|i| i.pointer.interact_pos());
    if let (Some(d), Some(now)) = (dragged.as_mut(), now) {
        d.by = nearest_frame(rate, (ruler.long)(now.x - d.from));
    }
    let mut done = false;
    for m in all.iter() {
        let held = dragged.as_ref().filter(|d| d.markers.contains(&m.path));
        let time = m.time + held.map_or(Time::ZERO, |d| d.by);
        let time = time.max(Time::ZERO);
        let (x, end) = ((ruler.x)(time), (ruler.x)(time + m.duration));
        // (Of those that lie on each other one is enough.)
        if end < seen.min || x > seen.max || (x - last < 1.0 && held.is_none()) {
            continue;
        }
        last = x;
        let on = session.marked.contains(&m.path);
        draw(&p, (x, end), ruler.bottom, color(session.habits, m), on);
        let place = Rect::from_x_y_ranges(x - 5.0..=x + 5.0, ruler.bottom - 13.0..=ruler.bottom);
        let id = ui.id().with(&m.path);
        let r = ui.interact(
            place.intersect(ruler.area.expand(5.0)),
            id,
            Sense::click_and_drag(),
        );
        r.widget_info(|| {
            let name = if m.name.is_empty() {
                tr("Marker")
            } else {
                &m.name
            };
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name)
        });
        let more = ui.input(|i| session.habits.held.more.on(i.modifiers));
        if r.clicked() {
            select(session, &m.path, more);
            session.go_to(m.time);
        }
        if bae_ui::clicks::double_clicked(&r) {
            select(session, &m.path, false);
            cx.invoke(dialogs::MARKER);
        }
        if r.drag_started() {
            if !session.marked.contains(&m.path) {
                select(session, &m.path, more);
            }
            let from = ui.input(|i| i.pointer.press_origin()).map_or(x, |at| at.x);
            *dragged = Some(Dragged {
                markers: session.marked.iter().cloned().collect(),
                from,
                by: Time::ZERO,
            });
        }
        done |= r.drag_stopped();
        if !m.name.is_empty() || !m.comment.is_empty() {
            let text = [m.name.as_str(), m.comment.as_str()].join("\n");
            r.on_hover_text(text.trim());
        }
    }
    // (The one that was pressed may be out of sight by now.)
    let up = ui.input(|i| i.pointer.any_released());
    if (done || up)
        && let Some(mut d) = dragged.take()
        && d.by != Time::ZERO
    {
        d.markers.sort_unstable();
        let first = all.iter().filter(|m| d.markers.contains(&m.path));
        let first = first.map(|m| m.time).min().unwrap_or_default();
        let by = d.by.max(Time::ZERO - first);
        cx.invoke_with("marker.move", json!({"markers": d.markers, "delta": by}));
    }
}

fn select(session: &mut EditSession, marker: &PrimPath, more: bool) {
    if !more {
        session.marked = HashSet::from([marker.clone()]);
    } else if !session.marked.remove(marker) {
        session.marked.insert(marker.clone());
    }
}

/// The Markers panel: those of the sequence and of its clips, by colour and by what they say.
pub(crate) struct MarkersPanel {
    session: SharedEdit,
    search: String,
    /// The colours that are shown.
    shown: [bool; 8],
    of: Whose,
    /// Clips that are selected do not narrow it down.
    ignores: bool,
    ends: bool,
    /// The marker whose name (`true`) or comment is written, and the text.
    writes: Option<(PrimPath, bool, String, bool)>,
    pictures: Pictures,
}

#[derive(Clone, Copy, PartialEq)]
enum Whose {
    All,
    Sequence,
    Clips,
}

/// How high the line above the list is, and a marker in the list; and from its left edge where
/// its picture is, its fields begin and what is in them, and its comment: PR-MARKERS-106 and 107.
const ABOVE: f32 = 50.0;
const ROW: f32 = 88.0;
const PICTURE: Rangef = Rangef {
    min: 16.0,
    max: 151.3,
};
const NAMES: f32 = 163.3;
const VALUES: f32 = 198.7;
const COMMENT: f32 = 301.3;
/// Below the upper edge of a row the middle of its name, its in and its out point.
const LINES: [f32; 3] = [17.0, 43.0, 69.0];

impl MarkersPanel {
    pub fn new(session: SharedEdit) -> Self {
        MarkersPanel {
            session,
            search: String::new(),
            shown: [true; 8],
            of: Whose::All,
            ignores: false,
            ends: true,
            writes: None,
            pictures: Pictures::default(),
        }
    }

    /// Those to be listed, in the order of their times.
    fn all(&self, session: &EditSession, stage: &Stage) -> Vec<Placed> {
        let Some(t) = session.timeline() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if self.of != Whose::Clips {
            out = listed(session, stage, t, None);
        }
        if self.of != Whose::Sequence {
            let own = !self.ignores && !session.selected.is_empty();
            let mut seen = HashSet::new();
            for (_, clip) in t.clips() {
                if own && !session.selected.contains(&clip.path) {
                    continue;
                }
                let of = on_clip(session, stage, clip).into_iter();
                // (On a picture and on its sound it is one.)
                out.extend(of.filter(|m| seen.insert((m.marker.path.clone(), m.at))));
            }
        }
        let needle = self.search.to_lowercase();
        out.retain(|m| {
            let has = |s: &str| s.to_lowercase().contains(&needle);
            let m = &m.marker;
            self.shown[m.label % 8] && (needle.is_empty() || has(&m.name) || has(&m.comment))
        });
        out.sort_by_key(|m| m.at);
        out
    }

    fn above(&mut self, ui: &mut Ui, habits: &Habits, at: Rect) {
        let y = at.center().y;
        let wide = (at.width() - 203.0).clamp(60.0, 205.0);
        let field = Rect::from_x_y_ranges(
            at.left() + 5.0..=at.left() + 5.0 + wide,
            y - 12.0..=y + 12.0,
        );
        let edit = egui::TextEdit::singleline(&mut self.search).hint_text(tr("Search markers"));
        ui.put(field, edit);
        for (i, (color, name)) in habits.markers.iter().enumerate() {
            let x = field.right() + 28.0 + 32.0 * i as f32;
            let cell = Rect::from_center_size(pos2(x, y), vec2(24.0, 24.0));
            let r = ui.interact(cell, ui.id().with(("color", i)), Sense::click());
            let on = self.shown[i];
            r.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, tr(name))
            });
            let p = ui.painter();
            match on {
                true => p.rect_filled(cell, 3.0, *color),
                false => {
                    let line = Stroke::new(2.0, color.gamma_multiply(0.6));
                    p.rect_stroke(cell.shrink(1.0), 3.0, line, StrokeKind::Inside)
                }
            };
            if r.on_hover_text(tr(name)).clicked() {
                self.shown[i] = !on;
            }
        }
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        (t, m): (&Timeline, &Placed),
        rect: Rect,
    ) {
        let r = ui.interact(rect, ui.id().with((&m.marker.path, m.at)), Sense::click());
        let on = session.marked.contains(&m.marker.path);
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let (row, line) = rect.split_top_bottom_at_y(rect.bottom() - 1.3);
        p.rect_filled(line, 0.0, colors::SEPARATOR);
        if on {
            p.rect_filled(row, 0.0, Color32::from_rgb(0x2f, 0x2f, 0x2f));
        }
        let x = |points: f32| rect.left() + points;
        let high = row.y_range().shrink(4.7);
        let chip = Rect::from_x_y_ranges(x(8.7)..=x(14.7), high);
        p.rect_filled(chip, 0.0, color(session.habits, &m.marker));
        let picture = Rect::from_x_y_ranges(x(PICTURE.min)..=x(PICTURE.max), high);
        p.rect_filled(picture, 0.0, Color32::BLACK);
        if let Some(shown) = self.picture(ui, cx, t, m.at) {
            let size = shown.size_vec2();
            let size = size * (picture.size() / size).min_elem();
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let at = Rect::from_center_size(picture.center(), size);
            p.image(shown.id(), at, all, Color32::WHITE);
        }

        // Its name, and from when to when it is.
        let small = theme::font(11.0);
        let name = |line: usize, text: &str| {
            let at = pos2(x(NAMES), rect.top() + LINES[line]);
            let ink = colors::TEXT_DIM;
            p.text(at, Align2::LEFT_CENTER, text, small.clone(), ink);
        };
        name(0, tr("Name:"));
        if self.ends {
            let rate = t.sequence.frame_rate;
            let from = m.at + t.sequence.start_timecode;
            for (line, title, time) in [(1, "In:", from), (2, "Out:", from + m.marker.duration)] {
                name(line, tr(title));
                let at = pos2(x(VALUES), rect.top() + LINES[line]);
                let text = timecode(rate, time);
                p.text(at, Align2::LEFT_CENTER, text, small.clone(), colors::ACCENT);
            }
        }
        let place = |line: usize, to: f32| {
            let y = rect.top() + LINES[line];
            Rect::from_x_y_ranges(x(VALUES)..=to.max(x(VALUES) + 40.0), y - 11.0..=y + 11.0)
        };
        let comment = Rect::from_x_y_ranges(
            x(COMMENT)..=(rect.right() - 17.0).max(x(COMMENT)),
            row.y_range().shrink(6.0),
        );
        let mut fields = vec![(true, place(0, x(COMMENT) - 8.0), &m.marker.name)];
        if comment.width() > 40.0 {
            p.rect_filled(comment, 2.0, Color32::from_rgb(0x0e, 0x0e, 0x0e));
            fields.push((false, comment.shrink2(vec2(6.0, 4.0)), &m.marker.comment));
        }
        for (name, place, own) in fields {
            if self.write(ui, cx, &m.marker, (name, place)) {
                continue;
            }
            let p = p.with_clip_rect(place.intersect(p.clip_rect()));
            let (at, align) = match name {
                true => (place.left_center(), Align2::LEFT_CENTER),
                false => (place.left_top(), Align2::LEFT_TOP),
            };
            let text = p.layout(own.clone(), theme::body(), colors::TEXT, place.width());
            p.galley(align.anchor_size(at, text.size()).min, text, colors::TEXT);
            let id = ui.id().with((&m.marker.path, m.at, name));
            let r = ui.interact(place, id, Sense::click());
            if bae_ui::clicks::double_clicked(&r) {
                self.writes = Some((m.marker.path.clone(), name, own.clone(), true));
            } else if r.clicked() {
                self.go(ui, session, m);
            }
        }
        if r.clicked() {
            self.go(ui, session, m);
        }
    }

    /// What the highest picture there shows. (Of a file, without what is done to it.)
    fn picture(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        t: &Timeline,
        at: Time,
    ) -> Option<egui::TextureHandle> {
        let frame = t.frame_at(at);
        let all = frame.video.iter().rev();
        let (source, own) = all
            .filter_map(|i| Some((i.clip.source.as_ref()?, i.clip_time)))
            .next()?;
        let of = (cx.stage, cx.resources);
        self.pictures.of(ui.ctx(), of, source, own)
    }

    fn go(&self, ui: &Ui, session: &mut EditSession, m: &Placed) {
        let more = ui.input(|i| session.habits.held.more.on(i.modifiers));
        select(session, &m.marker.path, more);
        session.go_to(m.at);
    }

    /// The field of a name or a comment while that is written. `false`: it is not.
    fn write(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        m: &Marker,
        (name, place): (bool, Rect),
    ) -> bool {
        let Some((of, own, text, fresh)) = &mut self.writes else {
            return false;
        };
        if *of != m.path || *own != name {
            return false;
        }
        // (In a comment Return begins a line.)
        let field = match name {
            true => egui::TextEdit::singleline(text),
            false => egui::TextEdit::multiline(text),
        };
        let r = ui.put(place, field);
        if std::mem::take(fresh) {
            r.request_focus();
        } else if r.lost_focus() {
            let text = std::mem::take(text);
            self.writes = None;
            let (key, was) = match name {
                true => ("name", &m.name),
                false => ("comment", &m.comment),
            };
            if !ui.input(|i| i.key_pressed(Key::Escape)) && text != *was {
                cx.invoke_with("marker.edit", json!({"path": m.path, key: text}));
            }
        }
        true
    }
}

impl Panel for MarkersPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let whole = ui.available_rect_before_wrap();
        let shared = self.session.clone();
        let mut session = shared.lock();
        session.tick(cx.stage, cx.resources, ui.ctx());
        ui.painter().rect_filled(whole, 0.0, colors::PANEL);
        let (above, list) = whole.split_top_bottom_at_y(whole.top() + ABOVE);
        self.above(ui, session.habits, above);
        let Some(t) = session.timeline().cloned() else {
            return;
        };
        let all = self.all(&session, cx.stage);
        let inner = egui::UiBuilder::new().max_rect(list);
        ui.scope_builder(inner, |ui| {
            if all.is_empty() {
                ui.centered_and_justified(|ui| ui.weak(tr("There are no markers.")));
                return;
            }
            let area = egui::ScrollArea::vertical().auto_shrink(false);
            area.show_rows(ui, ROW, all.len(), |ui, seen| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for m in &all[seen] {
                    let size = vec2(ui.available_width(), ROW);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    self.row(ui, cx, &mut session, (&t, m), rect);
                }
            });
        });
    }

    fn menu(&mut self, ui: &mut Ui, _: &mut PanelContext<'_>) {
        for (of, title) in [
            (Whose::All, "Show All Markers"),
            (Whose::Sequence, "Show Sequence Markers"),
            (Whose::Clips, "Show Clip Markers Only"),
        ] {
            if ui.radio_value(&mut self.of, of, tr(title)).clicked() {
                ui.close();
            }
        }
        ui.separator();
        for (on, title) in [
            (&mut self.ignores, "Ignore Selection in Timeline"),
            (&mut self.ends, "Show In and Out Points"),
        ] {
            if bae_ui::widgets::checkbox(ui, on, tr(title)).clicked() {
                ui.close();
            }
        }
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        actions::run(&self.session, action, cx)
    }
}
