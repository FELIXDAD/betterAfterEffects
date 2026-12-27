//! The Text panel: what the captions of a track say, one below the other, to be read, looked for
//! and written there. Where things are was measured (`docs/reference/pr/interaction/text.md`,
//! PR-TEXT-109 to 121), in points; its other two pages are only to be seen.

use bae_edit::Timeline;
use bae_edit::query::Clip;
use bae_model::PrimPath;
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
/// The page of the captions.
const CAPTIONS: usize = 1;

/// A caption whose text is written.
struct Writes {
    clip: PrimPath,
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
        }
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
    fn replace(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, found: &[&Clip], all: &[&Clip]) {
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.with).hint_text(tr("Replace with"));
            ui.add_sized(vec2(150.0, 24.0), field);
            let one = found.first().map(std::slice::from_ref).unwrap_or_default();
            for (title, of) in [("Replace", one), ("Replace All", all)] {
                let button = egui::Button::new(tr(title));
                if ui.add_enabled(!of.is_empty(), button).clicked() {
                    let new = |c: &&Clip| {
                        let says = c.caption.as_deref().unwrap_or_default();
                        json!({"clip": c.path, "text": replaced(says, &self.search, &self.with)})
                    };
                    let new: Vec<_> = of.iter().map(new).collect();
                    cx.invoke_with("caption.write", json!({ "captions": new }));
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
        (number, clip): (usize, &Clip),
        rect: Rect,
    ) {
        let r = ui.interact(rect, ui.id().with(&clip.path), Sense::click());
        let says = clip.caption.as_deref().unwrap_or_default();
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, says));
        let on = session.selected.contains(&clip.path);
        let here = clip.place.contains(session.playhead());
        let p = ui.painter_at(rect);
        let (row, line) = rect.split_top_bottom_at_y(rect.bottom() - 1.0);
        if on {
            p.rect_filled(row, 0.0, SELECTED);
        }
        p.rect_filled(line, 0.0, colors::SEPARATOR);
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
        say(x(NUMBER), y, number.to_string(), colors::TEXT_DIM);
        let zero = t.sequence.start_timecode;
        for (line, time) in LINES.iter().zip([clip.place.start(), clip.place.end()]) {
            let text = timecode(t.sequence.frame_rate, time + zero);
            say(x(TIMES), rect.top() + line, text, colors::TEXT_DIM);
        }
        let place = Rect::from_x_y_ranges(
            x(TEXT)..=(rect.right() - 20.0).max(x(TEXT) + 40.0),
            row.y_range().shrink(9.0),
        );
        if self.write(ui, cx, clip, place) {
            return;
        }
        let ink = match clip.enabled {
            true => colors::TEXT,
            false => colors::TEXT_DISABLED,
        };
        let text = p.layout(says.to_owned(), theme::body(), ink, place.width());
        let own = p.with_clip_rect(place.intersect(p.clip_rect()));
        own.galley(place.min, text, ink);
        if bae_ui::clicks::double_clicked(&r) && self.writes.is_none() {
            self.begins(clip);
        } else if r.clicked() {
            let more = ui.input(|i| session.habits.held.more.on(i.modifiers));
            session.select(&clip.path, more, true);
            self.went = Some(clip.path.clone());
            if !more {
                session.go_to(clip.place.start());
            }
        }
    }

    fn begins(&mut self, clip: &Clip) {
        self.writes = Some(Writes {
            clip: clip.path.clone(),
            text: clip.caption.as_deref().unwrap_or_default().to_owned(),
            fresh: true,
        });
    }

    /// The field of a caption that is written: Return begins a line, Escape and a click elsewhere
    /// end it, and what was written stays (PR-TEXT-119 to 121). `false`: it is not this one.
    fn write(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, clip: &Clip, place: Rect) -> bool {
        let Some(writes) = self.writes.as_mut().filter(|w| w.clip == clip.path) else {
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
            if Some(text.as_str()) != clip.caption.as_deref() {
                let new = json!({"captions": [{"clip": clip.path, "text": text}]});
                cx.invoke_with("caption.write", new);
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
        let track = captions::active(session, t);
        let clips = track.map(|t| t.clips()).unwrap_or_default();
        if clips.is_empty() {
            return self.empty(ui, track.is_some());
        }
        if let Some(clip) = session.says.take()
            && let Some(clip) = clips.iter().find(|c| c.path == clip)
        {
            self.begins(clip);
        }
        if self
            .writes
            .as_ref()
            .is_some_and(|w| clips.iter().all(|c| c.path != w.clip))
        {
            self.writes = None;
        }
        let needle = self.search.to_lowercase();
        let has = |c: &&Clip| {
            let says = c.caption.as_deref().unwrap_or_default();
            needle.is_empty() || says.to_lowercase().contains(&needle)
        };
        let shown: Vec<(usize, &Clip)> = {
            let all = clips.iter().enumerate().map(|(i, c)| (i + 1, c));
            // (Where nothing has it all of them stay: PR-TEXT-117.)
            let found: Vec<_> = all.clone().filter(|(_, c)| has(c)).collect();
            if found.is_empty() {
                all.collect()
            } else {
                found
            }
        };
        if !needle.is_empty() {
            let found: Vec<&Clip> = clips.iter().filter(has).collect();
            let on = |c: &&&Clip| session.selected.contains(&c.path);
            let first = found.iter().find(on).or(found.first());
            let first: Vec<&Clip> = first.into_iter().copied().collect();
            self.replace(ui, cx, &first, &found);
        }
        // To what is selected, and while it plays to what is said.
        let now = session.playhead();
        let plays = session.plays().is_some();
        let to = match plays {
            true => shown.iter().position(|(_, c)| c.place.contains(now)),
            false => shown
                .iter()
                .position(|(_, c)| session.selected.contains(&c.path)),
        };
        let to = to.filter(|i| self.scrolls && self.went.as_ref() != Some(&shown[*i].1.path));
        if let Some(to) = to {
            self.went = Some(shown[to].1.path.clone());
        }
        let writes = self.writes.as_ref();
        let writes = writes.and_then(|w| shown.iter().position(|(_, c)| c.path == w.clip));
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
        if part.id != "captions" {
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
