//! The Text panel: what the captions of a track say, and the text of the graphics, one below the
//! other, to be read, looked for and written there. Where things are was measured
//! (`docs/reference/pr/interaction/text.md`, PR-TEXT-109 to 121), in points; the page of the
//! transcript is only to be seen.

use std::sync::Arc;

use bae_edit::Timeline;
use bae_edit::query::Clip;
use bae_model::{PrimPath, Stage, Time, UNDO_GROUP, UndoGroup};
use bae_motion::graphics::{is_graphic, texts};
use bae_ui::icons::Icon;
use bae_ui::theme::{self, color as colors};
use bae_ui::{PanelContext, tr};
use bae_ui_panels::table::{Is, Part, Side, Step, Value};
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Align2, Color32, Key, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

use crate::actions;
use crate::captions::{self, CAPTION};
use crate::face;
use crate::habits::Face;
use crate::session::{EditSession, SharedEdit};
use crate::timecode::timecode;

/// How high a caption is in the list, and how much higher while it is written.
const ROW: f32 = 66.7;
const WRITES: f32 = 35.0;
/// From the left edge of the list where its bar, its number, its times and its text begin.
const BAR: f32 = 6.7;
const NUMBER: f32 = 20.7;
const TIMES: f32 = 41.3;
const TEXT: f32 = 143.3;
/// Below the upper edge of a row the middle of the two times.
const LINES: [f32; 2] = [19.0, 39.7];
const SELECTED: Color32 = Color32::from_rgb(0x4b, 0x4b, 0x4b);
const HERE: Color32 = Color32::from_rgb(0x1d, 0x80, 0xf5);
/// The pages of the captions and of the graphics.
const CAPTIONS: usize = 1;
const GRAPHICS: usize = 2;

/// Something that is said: a caption, or a text layer of a graphic.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    /// From 1, in the order of their times.
    number: usize,
    clip: PrimPath,
    from: Time,
    to: Time,
    enabled: bool,
    says: Arc<str>,
    layer: Option<PrimPath>,
}

impl Line {
    /// The same one, whatever it says.
    fn is(&self, other: &(PrimPath, Option<PrimPath>)) -> bool {
        (&self.clip, &self.layer) == (&other.0, &other.1)
    }
}

/// All of them, as of a version of the project.
#[derive(Default)]
struct Known {
    of: Option<(u64, usize, PrimPath)>,
    lines: Arc<[Line]>,
}

/// One whose text is written.
struct Writes {
    of: (PrimPath, Option<PrimPath>),
    text: String,
    /// It has not begun yet.
    fresh: bool,
}

pub(crate) struct Text {
    session: SharedEdit,
    page: usize,
    pub(crate) search: String,
    pub(crate) with: String,
    writes: Option<Writes>,
    /// The list goes along with what plays and what is selected (Enable auto scrolling), and what
    /// it went to last.
    scrolls: bool,
    went: Option<PrimPath>,
    known: Known,
}

impl Text {
    pub fn new(session: SharedEdit) -> Self {
        Text {
            session,
            page: CAPTIONS,
            search: String::new(),
            with: String::new(),
            writes: None,
            scrolls: true,
            went: None,
            known: Known::default(),
        }
    }

    /// What the page lists.
    fn lines(&mut self, stage: &Stage, session: &EditSession, t: &Timeline) -> Arc<[Line]> {
        let track = captions::active(session, t).filter(|_| self.page == CAPTIONS);
        let whose = track.map_or(&t.sequence.path, |t| &t.info.path).clone();
        let of = Some((stage.revision(), self.page, whose));
        if self.known.of != of {
            let mut lines = match self.page {
                GRAPHICS => graphics(stage, t),
                _ => { track.into_iter() }
                    .flat_map(|t| t.clips())
                    .map(said)
                    .collect(),
            };
            for (i, line) in lines.iter_mut().enumerate() {
                line.number = i + 1;
            }
            self.known = Known {
                of,
                lines: lines.into(),
            };
        }
        self.known.lines.clone()
    }

    /// Above the list: the search, what is done with captions, and which track it is.
    fn above(&mut self, ui: &mut Ui, session: &mut EditSession, t: &Timeline) {
        let line = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 32.0));
        ui.allocate_rect(line, Sense::hover());
        let wide = (line.width() - 200.0).clamp(80.0, 210.0);
        let field = Rect::from_min_size(line.min, vec2(wide, 24.0));
        let hint = egui::TextEdit::singleline(&mut self.search).hint_text(tr("Search"));
        let field = ui.put(field, hint);
        // (PR-TEXT-118.)
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.search.clear();
        }
        if self.page != CAPTIONS {
            return;
        }
        let own = captions::chosen(session, t);
        let track = captions::active(session, t);
        let after = own.first().is_some_and(|one| {
            let mut all = track.into_iter().flat_map(|t| t.clips());
            all.any(|c| c.place.start() >= one.place.end())
        });
        let buttons = [
            (Icon::Add, "Add new caption segment", "add", track.is_some()),
            (
                Icon::Scissors,
                "Split caption segment",
                "split",
                !own.is_empty(),
            ),
            (
                Icon::Link,
                "Merge caption segments",
                "merge",
                after || own.len() > 1,
            ),
        ];
        let mut x = field.rect.right() + 26.0;
        for (icon, title, what, can) in buttons {
            let cell = Rect::from_center_size(pos2(x, field.rect.center().y), vec2(24.0, 24.0));
            x += 30.0;
            let sense = if can { Sense::click() } else { Sense::hover() };
            let r = ui.interact(cell, ui.id().with(what), sense);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, can, tr(title)));
            let ink = match (can, r.hovered()) {
                (false, _) => colors::TEXT_DISABLED,
                (_, true) => colors::TEXT_STRONG,
                _ => colors::ICON,
            };
            face::draw(ui.painter(), cell, Face::Icon(icon), ink);
            if r.on_hover_text(tr(title)).clicked() {
                actions::later(ui.ctx(), CAPTION, json!({ "what": what }));
            }
        }
        let Some(track) = track else { return };
        let title = |t: &bae_edit::Track| {
            let own = match t.info.name.is_empty() {
                true => tr("Subtitle"),
                false => &t.info.name,
            };
            format!("C{}: {own}", t.info.number)
        };
        let place = Rect::from_min_max(
            pos2(x, field.rect.top()),
            pos2(line.right(), field.rect.bottom()),
        );
        if place.width() < 40.0 {
            return;
        }
        let mut to = None;
        let place = egui::UiBuilder::new().max_rect(place);
        ui.scope_builder(place, |ui| {
            let list = egui::ComboBox::from_id_salt("track").selected_text(title(track));
            list.truncate().show_ui(ui, |ui| {
                for t in captions::tracks(t) {
                    let on = t.info.path == track.info.path;
                    if ui.selectable_label(on, title(t)).clicked() && !on {
                        to = Some(t.info.path.clone());
                    }
                }
            });
        });
        if let Some(to) = to {
            session.pick_fade(None);
            session.captions = Some(to);
        }
    }

    /// While something is looked for: what comes in its place.
    fn replace(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, found: &[&Line], all: &[&Line]) {
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.with).hint_text(tr("Replace with"));
            ui.add_sized(vec2(150.0, 24.0), field);
            let one = found.first().map(std::slice::from_ref).unwrap_or_default();
            for (title, of) in [("Replace", one), ("Replace All", all)] {
                let button = egui::Button::new(tr(title));
                if ui.add_enabled(!of.is_empty(), button).clicked() {
                    let new = |line: &&Line| {
                        let says = replaced(&line.says, &self.search, &self.with);
                        ((*line).clone(), says)
                    };
                    write(cx, of.iter().map(new).collect());
                }
            }
            let count = tr("{n} found").replace("{n}", &all.len().to_string());
            let count = match all.is_empty() {
                true => tr("Nothing found").to_owned(),
                false => count,
            };
            ui.colored_label(colors::TEXT_DIM, count);
        });
    }

    /// What there is to be done where there is no caption.
    fn empty(&self, ui: &mut Ui, track: bool) {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.3).min(160.0));
            ui.label(egui::RichText::new(tr("Create captions")).size(18.0));
            ui.add_space(24.0);
            let size = vec2(198.0, 32.0);
            let transcript = egui::Button::new(tr("Create captions from transcript"));
            let transcript = ui.add_enabled_ui(false, |ui| ui.add_sized(size, transcript));
            let why = format!(
                "{}: {}",
                tr("Create captions from transcript"),
                tr("Not made yet")
            );
            transcript.inner.on_disabled_hover_text(why);
            let others = [
                ("Create new caption track", "track", !track),
                ("Import captions from file", "import", true),
            ];
            for (title, what, can) in others {
                ui.add_space(6.0);
                let button = egui::Button::new(tr(title)).min_size(size);
                if ui.add_enabled(can, button).clicked() {
                    actions::later(ui.ctx(), CAPTION, json!({ "what": what }));
                }
            }
        });
    }

    /// A caption in the list. (Of thousands only those that are seen are drawn.)
    fn row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        t: &Timeline,
        line: &Line,
        rect: Rect,
    ) {
        let id = ui.id().with((&line.clip, &line.layer));
        let r = ui.interact(rect, id, Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &*line.says));
        let on = session.selected.contains(&line.clip);
        let now = session.playhead();
        let here = line.from <= now && now < line.to;
        let p = ui.painter_at(rect);
        let (row, below) = rect.split_top_bottom_at_y(rect.bottom() - 1.0);
        if on {
            p.rect_filled(row, 0.0, SELECTED);
        }
        p.rect_filled(below, 0.0, colors::SEPARATOR);
        let x = |points: f32| rect.left() + points;
        if on || here {
            let bar = Rect::from_x_y_ranges(x(0.0)..=x(BAR), row.y_range().shrink(7.0));
            p.rect_filled(bar, 0.0, HERE);
        }
        let small = theme::font(11.0);
        let y = rect.top() + LINES[0];
        let say = |x, y, text: String, ink| {
            let at = pos2(x, y);
            p.text(at, Align2::LEFT_CENTER, text, small.clone(), ink);
        };
        say(x(NUMBER), y, line.number.to_string(), colors::TEXT_DIM);
        let zero = t.sequence.start_timecode;
        for (down, time) in LINES.iter().zip([line.from, line.to]) {
            let text = timecode(t.sequence.frame_rate, time + zero);
            say(x(TIMES), rect.top() + down, text, colors::TEXT_DIM);
        }
        let place = Rect::from_x_y_ranges(
            x(TEXT)..=(rect.right() - 20.0).max(x(TEXT) + 40.0),
            row.y_range().shrink(9.0),
        );
        if self.write(ui, cx, line, place) {
            return;
        }
        let ink = match line.enabled {
            true => colors::TEXT,
            false => colors::TEXT_DISABLED,
        };
        let text = p.layout(line.says.to_string(), theme::body(), ink, place.width());
        let own = p.with_clip_rect(place.intersect(p.clip_rect()));
        own.galley(place.min, text, ink);
        if bae_ui::clicks::double_clicked(&r) && self.writes.is_none() {
            self.begins(line);
        } else if r.clicked() {
            let more = ui.input(|i| session.habits.held.more.on(i.modifiers));
            session.select(&line.clip, more, true);
            self.went = Some(line.clip.clone());
            if !more && !here {
                session.go_to(line.from);
            }
        }
    }

    fn begins(&mut self, line: &Line) {
        self.writes = Some(Writes {
            of: (line.clip.clone(), line.layer.clone()),
            text: line.says.to_string(),
            fresh: true,
        });
    }

    /// The field of a caption that is written: Return begins a line, Escape and a click elsewhere
    /// end it, and what was written stays (PR-TEXT-119 to 121). `false`: it is not this one.
    fn write(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, line: &Line, place: Rect) -> bool {
        let Some(writes) = self.writes.as_mut().filter(|w| line.is(&w.of)) else {
            return false;
        };
        let id = ui.id().with("writes");
        let field = egui::TextEdit::multiline(&mut writes.text).id(id);
        let r = ui.put(place, field);
        if std::mem::take(&mut writes.fresh) {
            r.request_focus();
            // (All of it is selected.)
            let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let all = CCursorRange::two(CCursor::new(0), CCursor::new(writes.text.chars().count()));
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
        } else if r.lost_focus() || !r.has_focus() {
            let text = std::mem::take(&mut writes.text);
            self.writes = None;
            if text != *line.says {
                write(cx, vec![(line.clone(), text)]);
            }
        }
        true
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        t: &Timeline,
    ) {
        let lines = self.lines(cx.stage, session, t);
        if lines.is_empty() {
            return match self.page {
                GRAPHICS => _ = ui.weak(tr("There is no text in the graphics of this sequence.")),
                _ => self.empty(ui, captions::active(session, t).is_some()),
            };
        }
        if let Some(clip) = session.says.take()
            && let Some(line) = lines.iter().find(|l| l.clip == clip)
        {
            self.begins(line);
        }
        let writes = self.writes.as_ref();
        if writes.is_some_and(|w| !lines.iter().any(|l| l.is(&w.of))) {
            self.writes = None;
        }
        let needle = self.search.to_lowercase();
        let has = |l: &&Line| needle.is_empty() || l.says.to_lowercase().contains(&needle);
        let found: Vec<&Line> = lines.iter().filter(has).collect();
        if !needle.is_empty() {
            let on = |l: &&&Line| session.selected.contains(&l.clip);
            let first = found.iter().find(on).or(found.first());
            let first: Vec<&Line> = first.into_iter().copied().collect();
            self.replace(ui, cx, &first, &found);
        }
        // (Where nothing has it all of them stay: PR-TEXT-117.)
        let shown = match found.is_empty() {
            true => lines.iter().collect(),
            false => found,
        };
        // To what is selected, and while it plays to what is said.
        let now = session.playhead();
        let to = match session.plays() {
            Some(_) => shown.iter().position(|l| l.from <= now && now < l.to),
            None => shown
                .iter()
                .position(|l| session.selected.contains(&l.clip)),
        };
        let to = to.filter(|i| self.scrolls && self.went.as_ref() != Some(&shown[*i].clip));
        if let Some(to) = to {
            self.went = Some(shown[to].clip.clone());
        }
        let writes = self.writes.as_ref();
        let writes = writes.and_then(|w| shown.iter().position(|l| l.is(&w.of)));
        // Where a row begins: one of them is higher.
        let top = |i: usize| {
            let more = writes.is_some_and(|w| w < i);
            i as f32 * ROW + if more { WRITES } else { 0.0 }
        };
        let area = egui::ScrollArea::vertical().auto_shrink(false);
        area.show_viewport(ui, |ui, seen| {
            ui.set_height(top(shown.len()));
            let corner = ui.max_rect().min;
            let wide = ui.available_width();
            let row = |i: usize| {
                let y = egui::Rangef::new(corner.y + top(i), corner.y + top(i + 1));
                Rect::from_x_y_ranges(corner.x..=corner.x + wide, y)
            };
            if let Some(to) = to {
                ui.scroll_to_rect(row(to), None);
            }
            let first = ((seen.min.y - WRITES) / ROW).max(0.0) as usize;
            for (i, one) in shown.iter().enumerate().skip(first) {
                if top(i) > seen.max.y {
                    break;
                }
                self.row(ui, cx, session, t, *one, row(i));
            }
        });
    }
}

fn said(clip: &Clip) -> Line {
    Line {
        number: 0,
        clip: clip.path.clone(),
        from: clip.place.start(),
        to: clip.place.end(),
        enabled: clip.enabled,
        says: clip.caption.clone().unwrap_or_default(),
        layer: None,
    }
}

/// The text layers of the graphics there are, by when their clips begin.
fn graphics(stage: &Stage, t: &Timeline) -> Vec<Line> {
    let clips = t.clips().map(|(_, c)| c);
    let own = clips.filter_map(|c| Some((c, c.source.as_ref()?)));
    let own = own.filter(|(_, comp)| is_graphic(stage, comp));
    let own = own.flat_map(|(clip, comp)| {
        texts(stage, comp)
            .into_iter()
            .map(move |(layer, says)| Line {
                says: says.into(),
                layer: Some(layer),
                ..said(clip)
            })
    });
    let mut own: Vec<Line> = own.collect();
    own.sort_by_key(|l| l.from);
    own
}

/// What they say from now on, one step to undo.
fn write(cx: &mut PanelContext<'_>, new: Vec<(Line, String)>) {
    let group = UndoGroup::new();
    let mut captions = Vec::new();
    for (line, text) in new {
        match line.layer {
            None => captions.push(json!({"clip": line.clip, "text": text})),
            Some(layer) => {
                let mut params = json!({"layer": layer, "text": text});
                params[UNDO_GROUP] = json!(group);
                cx.invoke_with("text.set_text", params);
            }
        }
    }
    if !captions.is_empty() {
        cx.invoke_with("caption.write", json!({ "captions": captions }));
    }
}

/// `says` with `with` in the place of each `what`, however that is written.
fn replaced(says: &str, what: &str, with: &str) -> String {
    let what: Vec<char> = what.to_lowercase().chars().collect();
    let all: Vec<char> = says.chars().collect();
    if what.is_empty() {
        return says.to_owned();
    }
    let same = |a: char, b: char| a == b || a.to_lowercase().eq([b]);
    let mut out = String::with_capacity(says.len());
    let mut i = 0;
    while i < all.len() {
        let here = all.get(i..i + what.len());
        if here.is_some_and(|h| h.iter().zip(&what).all(|(a, b)| same(*a, *b))) {
            out.push_str(with);
            i += what.len();
        } else {
            out.push(all[i]);
            i += 1;
        }
    }
    out
}

impl Side for Text {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        match control.id {
            "page" => Is::Now(Value::Number(self.page as f64)),
            "auto_scroll" => Is::Now(Value::On(self.scrolls)),
            "export_txt" | "export_csv" | "export_srt" => {
                let session = self.session.lock();
                let t = session.timeline();
                let own = t.and_then(|t| captions::active(&session, t));
                match own.is_some_and(|t| !t.clips().is_empty()) {
                    true => Is::Now(Value::On(false)),
                    false => Is::Idle(None),
                }
            }
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Value, _: Step) {
        match control.id {
            "page" => self.page = value.number().unwrap_or(0.0) as usize,
            "auto_scroll" => self.scrolls = !self.scrolls,
            id => {
                if let Some(kind) = id.strip_prefix("export_") {
                    cx.invoke_with(CAPTION, json!({"what": "export", "kind": kind}));
                }
            }
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        if !matches!(part.id, "captions" | "graphics") {
            return false;
        }
        let shared = self.session.clone();
        let mut session = shared.lock();
        session.tick(cx.stage, cx.resources, ui.ctx());
        let Some(t) = session.timeline().cloned() else {
            ui.weak(tr(
                "No sequence is open. Open a project or make a new sequence.",
            ));
            return true;
        };
        self.above(ui, &mut session, &t);
        self.list(ui, cx, &mut session, &t);
        drop(session);
        actions::flush(ui.ctx(), cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_replaced() {
        for (says, what, with, is) in [
            ("做动画的人 做动画", "动画", "片子", "做片子的人 做片子"),
            ("BAE and bae", "bae", "BPR", "BPR and BPR"),
            ("aaa", "aa", "b", "ba"),
            ("same", "", "x", "same"),
            ("short", "longer than it", "x", "short"),
            ("gone", "gone", "", ""),
        ] {
            assert_eq!(replaced(says, what, with), is, "{says}");
        }
    }
}
