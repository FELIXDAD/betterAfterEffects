//! The Timeline panel: the tracks of the sequence in front, V1 in the middle and up from
//! there, A1 below it and down (`docs/spec/pr/timeline-editing.md`). Clips are looked at
//! through `bae-edit` and changed by its commands.

mod drag;
mod drops;
mod ends;
mod files;
mod heads;
mod lines;
mod paint;
mod scale;
pub(crate) mod speeds;
mod thumbs;
mod waves;

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use bae_edit::query::{self, Clip, TrackKind};
use bae_edit::{Guest, Timeline, nearest_frame};
use bae_model::{PrimPath, PrimType, Time};
use bae_motion::KeyRef;
use bae_ui::dock::{DocumentTab, DocumentTabAction};
use bae_ui::drag::ItemDrag;
use bae_ui::theme::color as colors;
use bae_ui::{Panel, PanelContext, TabInfo, tr};
use bae_ui_panels::rail::{Seen, rail};
use egui::{CursorIcon, Key, PointerButton, Pos2, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

use crate::actions;
use crate::captions;
use crate::effects::Lists;
use crate::habits::Hold;
use crate::markers;
use crate::monitor::PartDrag;
use crate::pictures::Pictures;
use crate::session::{EditSession, Points, SharedEdit, Tool, View};
use crate::took;
use crate::windows::{self, State};
use drag::{Drag, Grip, Held};
use heads::HEADS;
pub(crate) use heads::shown;
pub(crate) use scale::{HIGH, LARGE, LOW, ROW};
use scale::{Row, Rows, Scale};

/// From the upper edge: the middle of the timecode and of the switches, where the ruler
/// begins and where the tracks do. All of it was measured (`docs/reference/pr/interaction`).
const TIME: f32 = 13.0;
const TOOLS: f32 = 38.0;
const RULER: f32 = 27.0;
const TOP: f32 = 60.0;
/// Right of the tracks and below them, for the bars.
const RIGHT: f32 = 34.0;
const BELOW: f32 = 27.0;
/// Points a second, at least and at most.
const LEAST: f64 = 0.01;
const MOST: f64 = 6000.0;
/// How near to an edge something dragged sticks to it, in points (PR-TIMELINE-239 and 240).
const STICKS: f32 = 12.0;
/// The same for a cut of the razor and the playhead (PR-TOOLS-204 to 217).
const RAZOR_STICKS: f32 = 8.0;

pub(crate) struct TimelinePanel {
    session: SharedEdit,
    grip: Option<Grip>,
    settling: Option<Settling>,
    waves: waves::Waves,
    pictures: Pictures,
    /// What is out of sync in what is shown.
    apart: (Weak<Timeline>, HashMap<PrimPath, i64>),
    /// What comes from another panel, and the items it is.
    guests: Option<(Coming, Grip)>,
    /// Files from outside that were let go here and are read now.
    awaited: Option<files::Awaited>,
    /// A track whose name is written, that name, and whether it has not begun yet.
    naming: Option<(PrimPath, String, bool)>,
    marks: Option<markers::Dragged>,
    /// The menu of what was clicked with the other button.
    context: Option<&'static str>,
    /// What there is to be dragged onto clips.
    lists: Option<Lists>,
}

/// What was let go: shown until the command for it has run, so that nothing jumps back in
/// between. When that is refused nothing changes, and what is there shows again.
struct Settling {
    shown: Arc<Timeline>,
    revision: u64,
    /// Of the window, when it was let go: the command runs after it.
    frame: u64,
}

/// The playhead that has left what is seen since it was drawn last is brought back: while it plays
/// the page is turned (Page Scroll, as Premiere has it at first), or it stays in the middle
/// (`smooth`); after a jump it is in the middle (that was not measured). Who scrolls away from it
/// is left alone.
fn follow(view: &mut View, plays: Option<&str>) {
    let (now, was) = (
        view.playhead,
        std::mem::replace(&mut view.drawn, view.playhead),
    );
    let page = Time::from_seconds(f64::from(view.wide) / view.scale.max(1e-9));
    let seen = |t: Time| view.from <= t && t <= view.from + page;
    let middle = now - Time(page.0 / 2);
    let left = match plays {
        _ if now == was => return,
        Some("none") => return,
        Some(_) if !seen(was) => return,
        Some("smooth") if now > was && now < view.from + Time(page.0 / 2) => return,
        Some("smooth") => middle,
        _ if seen(now) => return,
        Some(_) if now > was => now,
        Some(_) => now - page,
        None => middle,
    };
    view.from = left.max(Time::ZERO);
}

/// The gap under the pointer: its track, and a time in it. (Behind the last clip there is none:
/// PR-TIMELINE-024.)
fn gap(t: &Timeline, row: Option<&Row>, at: Time) -> Option<(PrimPath, Time)> {
    let track = row?.track;
    let gap = t.gap_at(track, at)?;
    Some((t.tracks[track].info.path.clone(), gap.start))
}

impl TimelinePanel {
    pub fn new(session: SharedEdit) -> Self {
        TimelinePanel {
            session,
            grip: None,
            settling: None,
            waves: waves::Waves::default(),
            pictures: Pictures::default(),
            apart: Default::default(),
            guests: None,
            awaited: None,
            naming: None,
            marks: None,
            context: None,
            lists: None,
        }
    }

    pub fn with(mut self, lists: Lists) -> Self {
        self.lists = Some(lists);
        self
    }

    /// Something else is shown than the project has.
    #[cfg(test)]
    pub fn drafts(&self) -> bool {
        self.settling.is_some() || self.grip.is_some()
    }
}

/// The tab of a sequence: its name alone, as the Timeline's.
fn named(cx: &PanelContext<'_>, sequence: &PrimPath) -> TabInfo {
    let name = crate::name_of(cx.stage, sequence);
    TabInfo::new(format!("{} {name}", tr("Timeline")))
        .shown_as(name)
        .closes()
}

/// The pointer trembles so far, in points, without dragging anything.
const STILL: f32 = 3.0;

impl Panel for TimelinePanel {
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        let session = self.session.lock();
        match session.active.as_ref().filter(|p| cx.stage.has_prim(p)) {
            Some(p) => named(cx, p),
            None => TabInfo::new(tr("Timeline: (no sequences)")),
        }
    }

    /// Every sequence that is open has a tab in the dock.
    fn document_tabs(&self, cx: &PanelContext<'_>) -> Vec<DocumentTab> {
        let session = self.session.lock();
        let open = session.open.iter().filter(|p| cx.stage.has_prim(p));
        open.map(|p| DocumentTab {
            key: p.to_string(),
            info: named(cx, p),
            selected: session.active.as_ref() == Some(p),
        })
        .collect()
    }

    fn document_tab_action(
        &mut self,
        key: &str,
        action: DocumentTabAction,
        _cx: &mut PanelContext<'_>,
    ) {
        let mut session = self.session.lock();
        let Some(p) = session.open.iter().find(|p| p.as_str() == key).cloned() else {
            return;
        };
        match action {
            DocumentTabAction::Select => session.show(&p),
            DocumentTabAction::Close => session.close(&p),
        }
    }

    /// The sequences that are not open, and what the one in front looks like.
    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let mut session = self.session.lock();
        let all = cx.stage.prims_of(&PrimType::SEQUENCE);
        let closed: Vec<_> = all.iter().filter(|p| !session.open.contains(p)).collect();
        if !closed.is_empty() {
            ui.menu_button(tr("Open Sequence"), |ui| {
                for p in closed {
                    if ui.button(crate::name_of(cx.stage, p)).clicked() {
                        session.show(p);
                        ui.close();
                    }
                }
            });
            ui.separator();
        }
        let active = session.active.clone();
        let view = active.as_ref().and_then(|p| cx.stage.prim(p));
        let label = view.and_then(|v| v.static_value("label")?.as_f64());
        let number = |line: &str| line.strip_prefix("sequence_label_")?.parse::<i64>().ok();
        let own = |line: &str| {
            let on = number(line).map(|n| label == Some(n as f64));
            let there = on.or((line == "reveal_sequence").then_some(false));
            there.map(|on| State {
                off: active.is_none(),
                on,
            })
        };
        let state = |_: &str, _: &Value| State::default();
        let of = (session.habits, "panel_timeline");
        let Some(done) = windows::menu_with(ui, cx, of, &state, &own) else {
            return;
        };
        match (number(done.line), active) {
            (Some(n), Some(sequence)) => {
                let label = bae_model::Value::Int(n);
                let params = json!({"path": sequence, "attr": "label", "value": label});
                cx.invoke_with("attr.set", params);
            }
            (_, Some(sequence)) if done.line == "reveal_sequence" => {
                session.reveal = Some(sequence);
                cx.open_panel("edit_project");
            }
            _ => {
                if let Some(does) = done.does {
                    cx.invoke_with(&does.id, does.params);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let shared = self.session.clone();
        let mut session = shared.lock();
        session.tick(cx.stage, cx.resources, ui.ctx());
        crate::templates::place(&mut session, cx);
        self.files_came(cx, &session);
        if let Some(comp) = session.made.take() {
            cx.invoke_with(bae_ui::action::ids::SHOW, json!({ "path": comp }));
        }
        session.follow();
        let whole = ui.available_rect_before_wrap();
        ui.painter().rect_filled(whole, 0.0, colors::PANEL);
        let Some(t) = session.timeline().cloned() else {
            ui.centered_and_justified(|ui| {
                ui.weak(tr(
                    "No sequence is open. Open a project or make a new sequence.",
                ))
            });
            first(ui, cx, &session, whole);
            self.files_first(ui, cx, &session, whole);
            return;
        };
        let left = whole.with_max_x(whole.left() + HEADS);
        if self.tools(ui, cx, &mut session, &t, left.with_max_y(whole.top() + TOP)) {
            markers::run(&mut session, "add", cx);
        }
        self.body(ui, cx, &mut session, t, whole);
        actions::flush(ui.ctx(), cx);
    }

    fn on_action(&mut self, action: &bae_ui::Invocation, cx: &mut PanelContext<'_>) -> bool {
        actions::run(&self.session, action, cx)
    }
}

impl TimelinePanel {
    fn body(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        t: Arc<Timeline>,
        whole: Rect,
    ) {
        let top = whole.top() + TOP;
        let bottom = (whole.bottom() - BELOW).max(top);
        let from = whole.left() + HEADS;
        let tracks = Rect::from_min_max(
            pos2(from, top),
            pos2((whole.right() - RIGHT).max(from + 1.0), bottom),
        );
        let ruler = Rect::from_x_y_ranges(tracks.x_range(), whole.top() + RULER..=top);
        let heads = tracks.with_min_x(whole.left()).with_max_x(from);
        let larger = session.habits.held.zoom;
        let shows = session.shows;
        let scroll = session.prefs.text("auto_scroll").to_owned();
        let plays = session.plays().map(|_| scroll.as_str());
        let along = session.prefs.text("wheel") == "horizontal";
        let view = session.view().expect("there is a timeline");
        view.wide = tracks.width();
        if view.fresh {
            view.fresh = false;
            fit(view, t.duration(), view.wide);
        }
        if self.grip.is_none() {
            follow(view, plays);
        }
        self.bars(ui, view, &t, (whole, tracks));
        let before = Rows::of(&t, view, tracks);
        wheel(ui, view, &before, tracks, (larger, along));
        let rows = Rows::of(&t, view, tracks);
        let playhead = view.playhead;
        let scale = Scale {
            area: tracks,
            from: view.from,
            scale: view.scale,
        };

        // What is held shows how it will be.
        let revision = cx.stage.revision();
        let frame = ui.ctx().cumulative_frame_nr();
        let ran = |s: &Settling| s.revision != revision || frame > s.frame + 1;
        if self.settling.as_ref().is_some_and(ran) {
            self.settling = None;
        } else if self.settling.is_some() {
            ui.ctx().request_repaint();
        }
        let mut sticks_at = None;
        let mut held = None;
        if let Some(mut grip) = self.grip.take() {
            let edits = grip.drag.edits();
            let gives_up =
                edits && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            // (Of a rectangle what it has selected by then stays: PR-TIMELINE-194.)
            if gives_up {
                if let Drag::Line(_) = grip.drag {
                    session.bent = None;
                    session.transport.take_back();
                }
                session.speeds.drop_now();
            } else {
                if let Some(now) = ui.input(|i| i.pointer.interact_pos()) {
                    let of = (&scale, &rows);
                    (held, sticks_at) = self.held(ui, cx, session, &t, of, (&mut grip, now));
                }
                self.grip = Some(grip);
            }
        }
        // (The monitor shows both sides of what is trimmed.)
        session.pair = self.grip.as_ref().and_then(|grip| grip.pair(&t));
        let mut comes = None;
        if self.grip.is_none() {
            (comes, sticks_at) = self.visit(ui, cx, session, &t, &scale, &rows);
            held = comes.clone();
        }
        let settling = self.settling.as_ref().map(|s| &s.shown);
        let shown = held.as_ref().or(settling).unwrap_or(&t);
        // (With a new track there is a row more.)
        let more = (shown.tracks.len() != t.tracks.len())
            .then(|| session.view().map(|view| Rows::of(shown, view, tracks)));
        let more = more.flatten();
        let drawn = more.as_ref().unwrap_or(&rows);

        // (Worked out once for what is shown.)
        if !std::ptr::eq(self.apart.0.as_ptr(), Arc::as_ptr(shown)) {
            self.apart = (Arc::downgrade(shown), shown.out_of_sync());
        }
        let look = paint::Look {
            apart: &self.apart.1,
            stage: cx.stage,
            selected: &session.selected,
            scale,
            colors: &session.habits.colors,
            shows,
            session,
        };
        if let Some((track, gap)) = session.gap() {
            look.gap(&ui.painter_at(tracks), drawn, track, gap);
        }
        look.tracks(&ui.painter_at(tracks), shown, drawn);
        if shows.pictures {
            let of = (cx.stage, cx.resources);
            let clips = waves::Shown {
                timeline: shown,
                rows: drawn,
                scale,
            };
            let p = ui.painter_at(rows.halves[0]);
            let fades = |clip: &Clip, rect| look.transitions(&p, clip, rect);
            thumbs::draw(&mut self.pictures, &p, of, &clips, fades);
        }
        if shows.waves {
            let of = (cx.stage, cx.resources);
            let color = |clip: &Clip| look.sound(clip);
            let sounds = waves::Shown {
                timeline: shown,
                rows: drawn,
                scale,
            };
            let p = ui.painter_at(rows.halves[1]);
            self.waves.draw(&p, of, &sounds, color);
        }
        lines::draw(
            &ui.painter_at(tracks),
            (cx.stage, session),
            shown,
            (&scale, drawn),
        );
        speeds::draw(
            &ui.painter_at(tracks),
            (cx.stage, session),
            shown,
            (&scale, drawn),
        );
        look.ruler(&ui.painter_at(ruler), ruler, shown);
        if let Some(points) = &session.points {
            look.points(&ui.painter_at(tracks), shown, drawn, points);
        }
        if let Some(grip) = &self.grip
            && matches!(grip.drag, Drag::Frame { .. } | Drag::Zoom { out: false })
            && let Some(now) = ui.input(|i| i.pointer.interact_pos())
        {
            look.frame(&ui.painter_at(tracks), Rect::from_two_pos(grip.start, now));
        }
        if let Some(at) = sticks_at {
            look.edge(&ui.painter_at(tracks), at);
        }
        look.playhead(ui, ruler, tracks, playhead);
        let said = self.grip.as_ref().and_then(|grip| match &grip.drag {
            Drag::Line(line) => Some(line.now.as_ref()?.2.clone()),
            Drag::Ramp(bend) => Some(bend.now.as_ref()?.1.clone()),
            _ => Some(paint::said(t.sequence.frame_rate, grip.said(&t)?)),
        });
        if let Some(said) = said
            && let Some(now) = ui.input(|i| i.pointer.interact_pos())
        {
            paint::beside(&ui.painter_at(whole), now, said);
        }

        let on_ruler = ui.interact(ruler, ui.id().with("ruler"), Sense::click_and_drag());
        let on_tracks = ui.interact(tracks, ui.id().with("tracks"), Sense::click_and_drag());
        let of = (&on_ruler, &on_tracks);
        self.pointer(ui, (cx.stage, session), &t, &scale, of, &rows);
        // (After it: a button that is pressed and let go within a frame has both at once.)
        self.menus(ui, cx, session, &t, of);
        let own = markers::Ruler {
            area: ruler,
            bottom: ruler.bottom() - 10.0,
            x: &|t| scale.x(t),
            long: &|points| scale.long(points),
        };
        markers::on_ruler(ui, cx, session, &own, &mut self.marks);
        self.effects_over(ui, cx, session, &t, (&scale, &rows));
        self.files_over(ui, cx, session, &t, (&scale, &rows));
        self.heads(ui, cx, session, &t, (&rows, heads));
        middle(ui, session, &rows, tracks.union(heads));
        let up = ui.input(|i| i.pointer.any_released());
        let grip = match self.guests.take_if(|_| up && comes.is_some()) {
            Some((_, grip)) => {
                egui::DragAndDrop::clear_payload(ui.ctx());
                Some(grip)
            }
            None => self.grip.take_if(|_| up),
        };
        if let Some(grip) = grip {
            let now = ui.input(|i| i.pointer.interact_pos());
            if let Some((clip, alone)) = &grip.takes_out
                && now.is_none_or(|now| (now - grip.start).length() < STILL)
            {
                session.select(clip, true, *alone);
            }
            // To the cut that was taken (PR-TIMELINE-190).
            let cut = session.points.as_ref().and_then(|p| p.ends.first());
            if matches!(grip.drag, Drag::Frame { cuts: true, .. })
                && let Some((clip, edge)) = cut
                && let Some((_, clip)) = t.clip(clip)
            {
                session.go_to(match edge {
                    bae_edit::Edge::In => clip.place.start(),
                    bae_edit::Edge::Out => clip.place.end(),
                });
            }
            if let Drag::Line(line) = &grip.drag {
                session.transport.let_go();
                match line.command() {
                    Some((id, params)) => {
                        session.bent_sent = Some((revision, std::time::Instant::now()));
                        if let (Some(_), Some((time, ..))) = (line.on.key, &line.now) {
                            session.key = Some((line.on.clip.clone(), line.on.line.attr(), *time));
                        }
                        cx.invoke_with(id, params);
                    }
                    None => session.bent = None,
                }
            }
            if let Drag::Ramp(bend) = &grip.drag
                && let Some((ramp, _)) = &bend.now
                && let Some((_, clip)) = t.clip(&bend.on.clip)
            {
                let done = speeds::set(clip, ramp);
                session.speeds.sent(revision);
                cx.invoke_with(&done.id, done.params);
            }
            if let Drag::Zoom { out } = grip.drag
                && let Some(now) = ui.input(|i| i.pointer.interact_pos())
                && let Some(view) = session.view()
            {
                let (from, to) = (scale.time(grip.start.x), scale.time(now.x));
                match (now - grip.start).length() < 3.0 {
                    // (What was clicked is in the middle then: PR-TOOLS-180 and 181.)
                    true => look_at(view, view.scale * if out { 0.5 } else { 2.0 }, to),
                    false if out => {}
                    false => {
                        let long = Time((to - from).0.abs()).as_seconds().max(1e-6);
                        let middle = Time(from.0.midpoint(to.0));
                        look_at(view, f64::from(view.wide) / long, middle);
                    }
                }
            }
            if let Some((shown, id, params)) = held.and_then(|_| grip.done(&t)) {
                session.points = None;
                if id == "clip.move" {
                    session.moves();
                }
                cx.invoke_with(id, session.along(params));
                self.settling = Some(Settling {
                    shown,
                    revision,
                    frame,
                });
            }
            ui.ctx().request_repaint();
        }
    }

    /// Items of the project held over the tracks: how it would be with them, the first where
    /// the pointer is, and the edge they stick to.
    fn visit(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        session: &EditSession,
        t: &Timeline,
        scale: &Scale,
        rows: &Rows,
    ) -> (Option<Arc<Timeline>>, Option<Time>) {
        let comes = Coming::of(ui.ctx());
        let at = ui.input(|i| i.pointer.interact_pos());
        let over = |at: &Pos2| scale.area.contains(*at) && ui.rect_contains_pointer(scale.area);
        let (Some(comes), Some(at)) = (comes, at.filter(over)) else {
            self.guests = None;
            return (None, None);
        };
        let parts = (comes.picture, comes.sound);
        if self
            .guests
            .as_ref()
            .is_none_or(|(known, _)| *known != comes)
        {
            // Each from its in point to its out point.
            let source = session.source.as_ref().map(SharedEdit::lock);
            let guest = |item: &PrimPath| {
                let marks = source.as_ref().map(|s| s.marks_of(item));
                let marks = marks.unwrap_or_default();
                let marks = session
                    .prefs
                    .ends(cx.stage, item, marks, t.sequence.frame_rate);
                let mut guest = Guest::of(cx.stage, &t.sequence.path, item, marks)?;
                guest.picture &= comes.picture;
                guest.sound &= comes.sound;
                (guest.picture || guest.sound).then_some(guest)
            };
            let all = comes.items.iter().filter_map(guest).collect();
            let grip = Grip::new(Drag::Guests(all), at, t);
            self.guests = Some((comes, grip));
        }
        let Some((_, grip)) = &mut self.guests else {
            return (None, None);
        };
        // (Past the last row it is the last row.)
        let row = rows.nearest(at.y, |_| true);
        let onto = row.map_or([None; 2], |row| pair(t, row.track));
        // (Of what comes without its picture or its sound the tracks for that stay out of it.)
        let [video, audio] = onto;
        let mut onto = [video.filter(|_| parts.0), audio.filter(|_| parts.1)];
        // Beyond all of them it is on a new one.
        let fresh = rows.beyond(at.y).filter(|half| [parts.0, parts.1][*half]);
        if let Some(half) = fresh {
            onto[half] = Some(t.tracks.len());
        }
        let fresh = fresh.map(|half| [TrackKind::Video, TrackKind::Audio][half]);
        let mut by = scale.time(at.x).max(Time::ZERO);
        let mut edge = None;
        if session.snap {
            (by, edge) = grip.snapped(session.playhead(), by, scale.long(STICKS));
        }
        let held = Held {
            by,
            onto,
            fresh,
            insert: session.habits.held.insert.on(ui.input(|i| i.modifiers)),
            ..Held::default()
        };
        let shown = grip.shown(cx.stage, t, held);
        if shown.is_some() {
            bae_ui::drag::accept(ui.ctx());
        }
        (shown, edge)
    }

    /// What the drag comes to with the pointer at `now`, and the edge it sticks to.
    fn held(
        &self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        session: &mut EditSession,
        t: &Timeline,
        (scale, rows): (&Scale, &Rows),
        (grip, now): (&mut Grip, Pos2),
    ) -> (Option<Arc<Timeline>>, Option<Time>) {
        let keys = ui.input(|i| i.modifiers);
        let own = session.habits.held;
        let start = grip.start;
        if let Drag::Line(line) = &mut grip.drag {
            if line.now.is_none() && (now - start).length() < 1.5 {
                return (None, None);
            }
            session.bent = line.to((cx.stage, t), scale, now, keys);
            if let (lines::Line::Level, None, Some((_, value, _))) =
                (line.on.line, line.on.key, &line.now)
            {
                session.transport.hold(bae_media::mix::Held {
                    of: line.on.clip.clone(),
                    knob: bae_media::mix::Knob::Level,
                    value: *value,
                });
            }
            return (None, None);
        }
        if let Drag::Ramp(bend) = &mut grip.drag {
            if bend.moved(now) {
                bend.to(session, t, scale, now, keys);
            }
            return (None, None);
        }
        match &grip.drag {
            Drag::Playhead => {
                session.go_to(scale.time(now.x));
                return (None, None);
            }
            Drag::Pan { from, down, half } => {
                if let Some(view) = session.view() {
                    view.from = (*from - scale.long(now.x - start.x)).max(Time::ZERO);
                    // (Away from the middle is up for the pictures.)
                    let by = [now.y - start.y, start.y - now.y][*half];
                    view.down[*half] = (down + by).max(0.0);
                }
                return (None, None);
            }
            Drag::Frame {
                before,
                linked,
                cuts,
            } => {
                let area = Rect::from_two_pos(start, now);
                let (from, to) = (scale.time(area.left()), scale.time(area.right()));
                // (Along a line it takes nothing: PR-TIMELINE-203. What is locked stays out.)
                let on = |row: &&Row| {
                    area.height() > 0.0
                        && row.rect.y_range().intersects(area.y_range())
                        && !t.tracks[row.track].info.locked
                };
                if *cuts {
                    let rows = rows.seen().filter(on);
                    let ends = rows.map(|row| ends::within(t.tracks[row.track].clips(), from, to));
                    let points = ends::joined(ends.flatten().collect());
                    session.points = points.map(|points| match linked {
                        true => ends::with_links(t, &points),
                        false => points,
                    });
                    return (None, None);
                }
                let inside = rows.seen().filter(on).flat_map(|row| {
                    let clips = t.tracks[row.track].clips();
                    let clips = &clips[..clips.partition_point(|c| c.place.start() < to)];
                    clips.iter().filter(|c| c.place.end() > from)
                });
                session.selected = grip.with_links(inside, *linked);
                session.selected.extend(before.iter().cloned());
                return (None, None);
            }
            Drag::Zoom { .. } | Drag::Line(_) | Drag::Ramp(_) => return (None, None),
            _ => {}
        }
        // (A click that trembles is no drag.)
        if (now - start).length() < STILL {
            return (None, None);
        }
        let mut by = scale.long(now.x - start.x);
        let mut edge = None;
        // (With Shift only to other tracks: PR-TOOLS-142 and 145, PR-TIMELINE-213, 216 and 219.)
        let stays = matches!(grip.drag, Drag::Move { .. });
        if stays && own.more.on(keys) {
            by = Time::ZERO;
        } else if session.snap {
            (by, edge) = grip.snapped(session.playhead(), by, scale.long(STICKS));
        }
        let mut up = match &grip.drag {
            Drag::Move { track, .. } => tracks_up(t, *track, rows, now.y),
            _ => 0,
        };
        // Beyond the last track of its kind there is a new one.
        let mut fresh = None;
        if let Drag::Move { track, .. } = &grip.drag
            && let Some(half) = rows.beyond(now.y)
            && let kind = [TrackKind::Video, TrackKind::Audio][half]
            && t.tracks.get(*track).is_some_and(|t| t.info.kind == kind)
        {
            up += 1;
            fresh = Some(kind);
        }
        let held = Held {
            by,
            up,
            insert: own.insert.on(keys),
            copy: own.copy.on(keys),
            extract: grip.extract,
            // (What is moved is selected with all that goes along.)
            linked: grip.linked && !matches!(grip.drag, Drag::Move { .. }),
            apart: session.habits.tracks_apart,
            fresh,
            ..Held::default()
        };
        ui.ctx().set_cursor_icon(match &grip.drag {
            Drag::Move { .. } => CursorIcon::Grabbing,
            _ => CursorIcon::ResizeHorizontal,
        });
        (grip.shown(cx.stage, t, held), edge)
    }

    /// What is taken hold of, and what the pointer is over.
    fn pointer(
        &mut self,
        ui: &Ui,
        (stage, session): (&bae_model::Stage, &mut EditSession),
        t: &Timeline,
        scale: &Scale,
        (on_ruler, on_tracks): (&egui::Response, &egui::Response),
        rows: &Rows,
    ) {
        let pressed = ui.input(|i| i.pointer.button_pressed(PointerButton::Primary));
        let at = ui.input(|i| i.pointer.interact_pos());
        // Down on it still, or up again already: on a slow computer a click is over in a frame.
        let on = |r: &egui::Response| pressed && (r.is_pointer_button_down_on() || r.clicked());
        if on(on_ruler) {
            let at = at.unwrap_or_default();
            session.go_to(scale.time(at.x));
            self.grip = Some(Grip::new(Drag::Playhead, at, t));
            return;
        }
        let Some(at) = at.filter(|_| on_tracks.contains_pointer()) else {
            return;
        };
        let middle = ui.input(|i| i.pointer.button_pressed(PointerButton::Middle));
        let keys = ui.input(|i| i.modifiers);
        let own = session.habits.held;
        let tool = session.tool;
        let taking = ends::Taking {
            x: at.x,
            tool,
            other: own.other_trim.on(keys),
            ends: &session.habits.ends,
        };
        let row = rows.at(at.y).filter(|_| tool == Tool::Selection);
        // (What is locked is not taken hold of: PR-TIMELINE-132.)
        let free = |track: usize| !t.tracks[track].info.locked;
        let row = row.filter(|row| free(row.track));
        let fade = row.and_then(|row| {
            let clips = t.tracks[row.track].clips();
            let (own, end) = paint::fade_at(scale, clips, row.rect, at)?;
            Some((own.path.clone(), end))
        });
        let (fade, fade_end) = fade.unzip();
        let fade_end = fade_end.flatten();
        let hit = hit(t, scale, rows, at.y, taking);
        let hit = hit.filter(|h| fade.is_none() && free(h.track));
        // Twice on a cut it is trimmed in the monitor.
        let twice = bae_ui::clicks::double_clicked(on_tracks);
        let on_cut = hit.as_ref().is_some_and(|h| h.points.is_some());
        if twice
            && on_cut
            && let Some(cut) = session
                .points
                .as_ref()
                .and_then(|p| crate::monitor::cut_of(t, p))
        {
            session.trims = Some(cut);
            session.go_to(cut);
        }
        if twice
            && !on_cut
            && let Some(source) = &session.source
            && let Some(row) = rows.at(at.y)
            && let Some(track) = t.tracks.get(row.track)
            && let time = scale.time(at.x)
            && let Some(clip) = track.clips().iter().find(|c| c.place.contains(time))
            && let Some(item) = &clip.source
        {
            // Its source, as far as the clip shows it.
            let mut source = source.lock();
            source.show(item);
            let frame = t.sequence.frame_rate.frame_duration();
            let (from, to) = match &clip.course {
                Some(_) => (
                    clip.source_at(clip.place.start()),
                    clip.source_at(clip.place.end()),
                ),
                None => clip.place.source_range(frame),
            };
            source.mark((Some(from), Some(to)));
            source.look_at(clip.source_at(session.playhead()).clamp(from, to));
        }
        if twice
            && !on_cut
            && let Some(h) = &hit
            && t.tracks[h.track].info.kind == TrackKind::Caption
        {
            // (PR-TEXT-112.)
            let params = json!({ "what": "properties" });
            actions::later(ui.ctx(), captions::CAPTION, params);
        }
        // The line of a clip, where its ends are not: with the pen all of it, with the pointer its
        // keyframes, and as a whole one that has none.
        let own_line = matches!(tool, Tool::Selection | Tool::Pen)
            && self.grip.is_none()
            && hit.as_ref().is_some_and(|h| h.points.is_none());
        let line = own_line
            .then(|| lines::at((stage, session), t, (scale, rows), at))
            .flatten();
        let line = line.filter(|l| tool == Tool::Pen || l.key.is_some() || !l.keyed);
        let bend = own_line
            .then(|| speeds::at((stage, session), t, (scale, rows), at))
            .flatten();
        let splits = tool == Tool::Pen || Hold::Command.on(keys);
        let bends = bend.as_ref().map(|b| b.part);
        let cut = (tool == Tool::Razor && self.grip.is_none())
            .then(|| razor((&*session, t), (scale, rows), hit.as_ref(), at, keys))
            .flatten();
        if let Some((_, x, across, sticks)) = &cut {
            // (PR-TOOLS-204 to 210 and 217.)
            let color = match sticks {
                true => egui::Color32::from_rgb(0xfa, 0xfa, 0xfa),
                false => egui::Color32::from_rgb(0x06, 0x6c, 0xe7),
            };
            let p = ui.painter_at(scale.area);
            for y in across {
                p.vline(*x, *y, egui::Stroke::new(1.0, color));
            }
        }
        ui.ctx().set_cursor_icon(match (&hit, tool) {
            _ if self.grip.is_some() => return,
            _ if fade_end.is_some() => CursorIcon::ResizeHorizontal,
            _ if line.as_ref().is_some_and(|l| l.key.is_some()) => CursorIcon::PointingHand,
            _ if matches!(bends, Some(speeds::Part::Line(_))) && splits => CursorIcon::Crosshair,
            _ if matches!(bends, Some(speeds::Part::Line(_))) => CursorIcon::ResizeVertical,
            _ if bends.is_some() => CursorIcon::ResizeHorizontal,
            (_, Tool::Pen) if line.is_some() => CursorIcon::Crosshair,
            _ if line.is_some() => CursorIcon::ResizeVertical,
            (_, Tool::Hand) => CursorIcon::Grab,
            (_, Tool::Zoom) if own.zoom.on(keys) => CursorIcon::ZoomOut,
            (_, Tool::Zoom) => CursorIcon::ZoomIn,
            (_, Tool::Razor) if cut.is_some() => CursorIcon::Crosshair,
            (Some(h), _) if h.points.is_some() => CursorIcon::ResizeHorizontal,
            _ => CursorIcon::Default,
        });
        if ui.input(|i| i.pointer.button_pressed(PointerButton::Secondary)) {
            // What the menu is about is selected.
            if let Some(on) = line.filter(|l| l.key.is_some()) {
                if !session.selected.contains(&on.clip) {
                    session.select(&on.clip, false, own.alone.on(keys));
                }
                session.key = on.key.map(|key| (on.clip, on.line.attr(), key));
                self.context = Some("keys");
                return;
            }
            self.context = match (fade, hit) {
                (Some(fade), _) => {
                    session.pick_fade(Some(fade));
                    Some("fade")
                }
                (
                    _,
                    Some(Hit {
                        points: Some(points),
                        ..
                    }),
                ) => {
                    session.pick_fade(None);
                    session.points = Some(match session.linked {
                        true => ends::with_links(t, &points),
                        false => points,
                    });
                    Some("point")
                }
                (_, Some(h)) => {
                    if !session.selected.contains(&h.clip) {
                        session.select(&h.clip, false, own.alone.on(keys));
                    }
                    // (A caption has no menu: PR-TIMELINE-013.)
                    let caption = t.tracks[h.track].info.kind == TrackKind::Caption;
                    (!caption).then_some("clip")
                }
                _ => {
                    let gap = gap(t, rows.at(at.y), scale.time(at.x));
                    gap.map(|(track, at)| {
                        session.pick_gap(track, at);
                        "gap"
                    })
                }
            };
            return;
        }
        let half = usize::from(at.y > rows.halves[0].bottom());
        let pan = Drag::Pan {
            from: scale.from,
            down: session.view().map_or(0.0, |v| v.down[half]),
            half,
        };
        if middle {
            self.grip = Some(Grip::new(pan, at, t));
            return;
        }
        if !on(on_tracks) {
            return;
        }
        // (A press in the timeline is the end of trimming in the monitor.)
        session.trims = None;
        // With or without what is linked: that is decided now.
        let linked = session.linked != own.alone.on(keys);
        if fade.is_some() {
            session.pick_fade(fade.clone());
            let of = fade.zip(fade_end);
            let drag = of.map(|(transition, before)| Drag::Fade { transition, before });
            self.grip = drag.map(|d| Grip::new(d, at, t));
            return;
        }
        if let Some(on) = bend {
            session.select(&on.clip, false, own.alone.on(keys));
            match on.part {
                speeds::Part::Line(_) if splits => {
                    let clip = t.clip(&on.clip);
                    if let Some((point, done)) = clip.and_then(|(_, clip)| on.split(clip)) {
                        session.speeds.point = Some((on.clip, point));
                        actions::later(ui.ctx(), &done.id, done.params);
                    }
                    return;
                }
                speeds::Part::Line(_) => {}
                speeds::Part::Left(i) | speeds::Part::Right(i) => {
                    session.speeds.point = Some((on.clip.clone(), i));
                }
            }
            self.grip = Some(Grip::new(Drag::Ramp(speeds::Bend::new(on, at)), at, t));
            return;
        }
        if let Some(on) = line {
            // (The clip is selected with what goes along: PR-TOOLS-188.)
            session.select(&on.clip, false, own.alone.on(keys));
            if on.key.is_none() && tool == Tool::Pen {
                // A keyframe right there, not on a frame, and what it says stays.
                session.key = Some((on.clip.clone(), on.line.attr(), on.own));
                let params = json!({
                    "path": on.clip, "attr": on.line.attr(), "time": on.own,
                    "value": bae_model::Value::Float(on.value), "auto_key": true,
                });
                actions::later(ui.ctx(), "attr.set_at", params);
                return;
            }
            session.key = on.key.map(|key| (on.clip.clone(), on.line.attr(), key));
            self.grip = Some(Grip::new(Drag::Line(lines::Bending::new(on, at)), at, t));
            return;
        }
        let mut takes_out = None;
        let drag = match (tool, hit) {
            (Tool::Pen, _) => None,
            (Tool::Hand, _) => Some(pan),
            (Tool::Zoom, _) => Some(Drag::Zoom {
                out: own.zoom.on(keys),
            }),
            (Tool::TrackForward | Tool::TrackBackward, _) => {
                let time = scale.time(at.x);
                let all = session.free().filter(|(_, c)| match tool {
                    Tool::TrackForward => c.place.end() > time,
                    _ => c.place.start() < time,
                });
                // With Shift those of the track under the pointer (and what they are linked with),
                // of an empty one none: PR-TOOLS-123 to 138.
                let one = own.more.on(keys);
                let under = rows.at(at.y).map(|row| row.track);
                let all = all.filter(|(track, _)| !one || Some(*track) == under);
                let all: Vec<_> = all.map(|(_, c)| c.path.clone()).collect();
                session.selected = match one {
                    true => {
                        let with = all.iter().flat_map(|c| session.with_all(c, false));
                        with.collect()
                    }
                    false => all.into_iter().collect(),
                };
                session.points = None;
                let track = rows.at(at.y).map_or(0, |row| row.track);
                let clips = session.chosen();
                (!clips.is_empty()).then_some(Drag::Move { clips, track })
            }
            (Tool::Razor, _) => {
                if let Some((params, ..)) = cut {
                    actions::later(ui.ctx(), "clip.razor", params);
                }
                None
            }
            (Tool::Slip, Some(h)) => Some(Drag::Slip { clip: h.clip }),
            (Tool::Slide, Some(h)) => Some(Drag::Slide { clip: h.clip }),
            (
                _,
                Some(Hit {
                    points: Some(points),
                    ..
                }),
            ) => {
                // Dragged or not they are selected, those of what is linked too.
                session.selected.clear();
                session.points = Some(match linked {
                    true => ends::with_links(t, &points),
                    false => points.clone(),
                });
                // (Of the two sides that roll one says it all.)
                let mut ends = points.ends;
                ends.truncate(1);
                let how = points.how;
                Some(Drag::Trim { ends, how })
            }
            (_, Some(h)) => {
                // (What is selected is moved together; which one alone, a click says.)
                let (more, alone) = (own.more.on(keys), own.alone.on(keys));
                if !session.selected.contains(&h.clip) {
                    session.select(&h.clip, more, alone);
                } else if more {
                    // (Whether it is taken out or dragged along is known when it is let go.)
                    takes_out = Some((h.clip.clone(), alone));
                }
                let clips = session.chosen();
                (!clips.is_empty()).then_some(Drag::Move {
                    clips,
                    track: h.track,
                })
            }
            (_, None) => {
                let (more, cuts) = (own.more.on(keys), own.cuts.on(keys));
                let mut before = std::mem::take(&mut session.selected);
                if more && !cuts {
                    session.selected = before.clone();
                } else {
                    before.clear();
                }
                session.points = None;
                if !more {
                    session.pick_fade(None);
                    if let Some((track, at)) = gap(t, rows.at(at.y), scale.time(at.x)) {
                        session.pick_gap(track, at);
                    }
                }
                Some(Drag::Frame {
                    before,
                    linked,
                    cuts,
                })
            }
        };
        let extract = own.insert.on(keys) && matches!(drag, Some(Drag::Move { .. }));
        self.grip = drag.map(|d| Grip::new(d, at, t).linked(linked).extract(extract));
        if let Some(grip) = &mut self.grip {
            grip.takes_out = takes_out;
        }
    }

    /// The menus of the ruler and of what is on the tracks.
    fn menus(
        &self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &EditSession,
        t: &Timeline,
        (ruler, tracks): (&egui::Response, &egui::Response),
    ) {
        let stage = cx.stage;
        let own = session.selected.iter().filter_map(|c| Some(t.clip(c)?.1));
        let own: Vec<&Clip> = own.collect();
        let linked = own.iter().any(|c| t.linked(&c.path).len() > 1);
        let state = |id: &str, what: &Value| {
            let word = |key: &str| what[key].as_str().unwrap_or_default();
            let mut state = State::default();
            match id {
                "edit.ripple_delete" if let Some((track, gap)) = session.gap() => {
                    let mut draft = bae_edit::Draft::new(stage, t);
                    state.off = draft.close_gap(track, gap.start, true).is_err();
                }
                "edit.enable" => state.on = own.iter().all(|c| c.enabled),
                actions::TO_COMP => {
                    let is = |c: &&Clip| {
                        let track = t.clip(&c.path).map(|(i, _)| t.tracks[i].info.kind);
                        track == Some(TrackKind::Video)
                    };
                    state.off = !own.iter().any(is);
                }
                actions::OPEN_ORIGINAL => {
                    state.off = !own.iter().any(|c| actions::shows_comp(stage, c));
                }
                actions::FIT_FRAME => {
                    let is = |c: &&&Clip| {
                        t.clip(&c.path)
                            .is_some_and(|(i, _)| t.tracks[i].info.kind == TrackKind::Video)
                    };
                    let mut pictures = own.iter().filter(is).peekable();
                    state.off = pictures.peek().is_none();
                    state.on = word("how") == "scale"
                        && !state.off
                        && pictures.all(|c| actions::is_fitted(stage, c));
                }
                "edit.join" => {
                    let points = session.points.as_ref();
                    let mut draft = bae_edit::Draft::new(stage, t);
                    state.off = points.is_none_or(|p| draft.join(&p.ends).is_err());
                }
                actions::CLIP_LINE => {
                    let speed = word("of") == "speed";
                    let is = |c: &&Clip| speeds::ramp_of(stage, c).is_some();
                    let picture = |c: &&&Clip| {
                        let track = t.clip(&c.path).map(|(i, _)| t.tracks[i].info.kind);
                        track == Some(TrackKind::Video)
                    };
                    let mut pictures = own.iter().filter(picture).peekable();
                    state.off = match speed {
                        true => !own.iter().filter(picture).any(is),
                        false => pictures.peek().is_none(),
                    };
                    let shown = |c: &&Clip| session.speeds.shown.contains(&c.path);
                    state.on = !state.off && pictures.all(|c| shown(c) == speed);
                }
                "edit.link" => {
                    state.off = match what["on"].as_bool() {
                        Some(true) => linked || own.len() < 2,
                        _ => !linked,
                    }
                }
                "edit.clip_set" if what["to"].is_number() => {
                    let to = what["to"].as_u64();
                    let is = |c: &&Clip| Some(bae_edit::query::label(stage, c) as u64) == to;
                    state.on = own.iter().all(is);
                }
                "edit.clip_set" => {
                    let is = |c: &&Clip| {
                        let view = stage.prim(&c.path);
                        let now = view.as_ref().and_then(|v| v.value(word("attr"))?.as_str());
                        // (Nobody said anything: it is the first of them.)
                        now.unwrap_or("frame_sampling") == word("to")
                    };
                    state.on = own.iter().all(is);
                }
                _ => {}
            }
            state
        };
        let habits = session.habits;
        let key = session.key.clone();
        let key = key.map(|(clip, attr, at)| KeyRef::new(clip, attr, at));
        let mut menu = |r: &egui::Response, name: &str| {
            let shown = egui::Popup::context_menu(r).show(|ui| match name {
                "keys" => took::menu(ui, cx, habits, key.as_slice(), session.took.is_some()),
                _ => windows::menu(ui, cx, (habits, name), &state),
            });
            shown.and_then(|r| r.inner)
        };
        let done = menu(ruler, "ruler");
        let done = done.or_else(|| self.context.and_then(|name| menu(tracks, name)));
        if let Some(done) = done {
            actions::later(ui.ctx(), &done.id, done.params);
        }
    }

    /// The bars: below everything the time, and beside each half how high its tracks are.
    fn bars(&self, ui: &Ui, view: &mut View, t: &Timeline, (whole, tracks): (Rect, Rect)) {
        // A little more than there is, and all that is looked at.
        let seconds = |t: Time| t.as_seconds();
        let shown = f64::from(tracks.width()) / view.scale;
        let from = seconds(view.from);
        let all = (seconds(t.duration()) * 1.05).max(from + shown).max(1.0);
        let row = Rect::from_x_y_ranges(
            whole.left() + 13.0..=whole.right() - 24.0,
            whole.bottom() - 25.5..=whole.bottom() - 12.5,
        );
        let part = |seconds: f64| (seconds / all) as f32;
        let seen = (part(from), part(from + shown));
        let least = part(f64::from(tracks.width()) / MOST);
        if let Some((a, b)) = rail(ui, ui.id().with("along"), row, seen, least) {
            let long = f64::from(b - a) * all;
            view.scale = (f64::from(tracks.width()) / long).clamp(LEAST, MOST);
            view.from = Time::from_seconds(f64::from(a) * all);
        }
        let rows = Rows::of(t, view, tracks);
        for (half, area) in rows.halves.into_iter().enumerate() {
            let x = whole.right() - 29.5..=whole.right() - 17.0;
            let beside = area.with_min_x(*x.start()).with_max_x(*x.end());
            let beside = beside.shrink2(vec2(0.0, 2.0));
            if beside.height() < 40.0 {
                continue;
            }
            // As much of it as is to be seen, or how much larger the tracks were made.
            let (tall, room) = (rows.tall[half], area.height().max(1.0));
            let fits = (room * view.zoom[half] / tall).min(1.0);
            let long = (fits / view.zoom[half]).min(1.0);
            let over = (tall - room).max(0.0);
            let at = if over > 0.0 {
                view.down[half] / over
            } else {
                0.0
            };
            let at = at.clamp(0.0, 1.0) * (1.0 - long);
            // (From the middle on: the pictures' is upside down.)
            let turn = |(a, b): Seen| {
                if half == 0 {
                    (1.0 - b, 1.0 - a)
                } else {
                    (a, b)
                }
            };
            let id = ui.id().with(("beside", half));
            if let Some(new) = rail(ui, id, beside, turn((at, at + long)), 0.1) {
                let (a, b) = turn(new);
                let long = (b - a).max(0.01);
                let zoom = fits / long;
                let over = (tall * zoom / view.zoom[half] - room).max(0.0);
                view.zoom[half] = zoom;
                view.down[half] = match 1.0 - long {
                    rest if rest > 0.001 => (a / rest).clamp(0.0, 1.0) * over,
                    _ => 0.0,
                };
            }
        }
    }
}

/// Between the pictures and the sounds: dragged, the one half gets more room.
fn middle(ui: &Ui, session: &mut EditSession, rows: &Rows, across: Rect) {
    let [up, low] = rows.halves;
    let band = Rect::from_x_y_ranges(across.x_range(), up.bottom()..=low.top());
    ui.painter().rect_filled(band, 0.0, colors::ROW);
    if let Some(below) = rows.band() {
        let below = Rect::from_x_y_ranges(across.x_range(), below.y_range());
        ui.painter().rect_filled(below, 0.0, colors::ROW);
    }
    let r = ui.interact(band, ui.id().with("middle"), Sense::drag());
    if r.hovered() || r.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
    }
    let room = (across.height() - band.height()).max(1.0);
    if let Some(at) = r.interact_pointer_pos().filter(|_| r.dragged())
        && let Some(view) = session.view()
    {
        view.split = ((at.y - band.height() / 2.0 - across.top()) / room).clamp(0.05, 0.95);
    }
}

/// What is dragged here from another panel.
#[derive(Clone, Debug, PartialEq)]
struct Coming {
    items: Vec<PrimPath>,
    picture: bool,
    sound: bool,
}

impl Coming {
    fn of(ctx: &egui::Context) -> Option<Self> {
        if let Some(part) = egui::DragAndDrop::payload::<PartDrag>(ctx) {
            return Some(Coming {
                items: vec![part.item.clone()],
                picture: part.video,
                sound: !part.video,
            });
        }
        let items = egui::DragAndDrop::payload::<ItemDrag>(ctx)?;
        Some(Coming {
            items: items.0.clone(),
            picture: true,
            sound: true,
        })
    }
}

/// While no sequence is open: what is let go in `whole` makes one, as large and as fast as it is.
fn first(ui: &Ui, cx: &mut PanelContext<'_>, session: &EditSession, whole: Rect) {
    let over = ui.rect_contains_pointer(whole);
    let Some(coming) = Coming::of(ui.ctx()).filter(|_| over) else {
        return;
    };
    let source = session.source.as_ref().map(|s| s.lock());
    let part = |item: &PrimPath| {
        query::source(cx.stage, item)?;
        let marks = source.as_ref().map(|s| s.marks_of(item));
        let rate = bae_model::FrameRate::FPS_25;
        let marks = marks.unwrap_or_default();
        let (from, to) = session.prefs.ends(cx.stage, item, marks, rate);
        Some(json!({ "source": item, "source_in": from, "source_out": to }))
    };
    let parts: Vec<_> = coming.items.iter().filter_map(part).collect();
    if parts.is_empty() {
        return;
    }
    bae_ui::drag::accept(ui.ctx());
    let line = egui::Stroke::new(2.0, colors::ACCENT);
    let edge = egui::StrokeKind::Inside;
    ui.painter().rect_stroke(whole.shrink(1.0), 0.0, line, edge);
    if ui.input(|i| i.pointer.any_released()) {
        cx.invoke_with("sequence.from_items", json!({ "items": parts }));
    }
}

/// What lies under the pointer.
struct Hit {
    track: usize,
    clip: PrimPath,
    /// The ends the pointer is near to.
    points: Option<Points>,
}

fn hit(t: &Timeline, scale: &Scale, rows: &Rows, y: f32, taking: ends::Taking<'_>) -> Option<Hit> {
    let track = rows.at(y)?.track;
    let clips = t.tracks[track].clips();
    let points = ends::at(clips, scale, taking);
    let time = scale.time(taking.x);
    let inside = clips.iter().find(|c| c.place.contains(time));
    let taken = points.as_ref().map(|p| &p.ends[0].0);
    let clip = taken.or(inside.map(|c| &c.path))?.clone();
    Some(Hit {
        track,
        clip,
        points,
    })
}

/// A cut that a click makes: what the command is told, where it is on the screen and across which
/// rows, and whether it is on the playhead.
type Cut = (Value, f32, Vec<egui::Rangef>, bool);

/// The cut under the pointer: of the clip there with what it is linked with, or of every track.
fn razor(
    (session, t): (&EditSession, &Timeline),
    (scale, rows): (&Scale, &Rows),
    hit: Option<&Hit>,
    at: Pos2,
    keys: egui::Modifiers,
) -> Option<Cut> {
    let own = session.habits.held;
    let mut time = nearest_frame(t.sequence.frame_rate, scale.time(at.x));
    let (playhead, off) = (session.playhead(), at.x - scale.x(session.playhead()));
    // (Eight points to the right it still sticks, to the left no more: PR-TOOLS-217 to 222.)
    let sticks = session.snap && off > -RAZOR_STICKS && off <= RAZOR_STICKS;
    if sticks {
        time = playhead;
    }
    let mut params = json!({"sequence": t.sequence.path, "at": time});
    if own.more.on(keys) {
        return Some((params, scale.x(time), vec![scale.area.y_range()], sticks));
    }
    let hit = hit?;
    let linked = session.linked != own.alone.on(keys);
    let over = |c: &Clip| c.place.start() < time && time < c.place.end();
    t.clip(&hit.clip).filter(|(_, c)| over(c))?;
    params["tracks"] = json!([t.tracks[hit.track].info.path]);
    params["linked"] = json!(linked);
    let all = match linked {
        true => t.linked(&hit.clip),
        false => t.clip(&hit.clip).into_iter().collect(),
    };
    let across = all.into_iter().filter(|(_, c)| over(c));
    let across = across.filter_map(|(track, _)| Some(rows.of_track(track)?.rect.y_range()));
    Some((params, scale.x(time), across.collect(), sticks))
}

/// The track for the picture and the one for the sound of what is held over `track`: the
/// other has the same number, or is the last there is.
fn pair(t: &Timeline, track: usize) -> [Option<usize>; 2] {
    let own = &t.tracks[track].info;
    let of = |kind: TrackKind| {
        if own.kind == kind {
            return Some(track);
        }
        let number = if own.kind == TrackKind::Caption {
            1
        } else {
            own.number
        };
        let all = t.tracks.iter().enumerate();
        let all = all.filter(|(_, t)| t.info.kind == kind && t.info.number <= number);
        all.max_by_key(|(_, t)| t.info.number).map(|(i, _)| i)
    };
    [of(TrackKind::Video), of(TrackKind::Audio)]
}

/// By how many tracks of its own kind what is held goes on: to the one where the pointer is.
fn tracks_up(t: &Timeline, track: usize, rows: &Rows, y: f32) -> i32 {
    let Some(own) = t.tracks.get(track).map(|t| &t.info) else {
        return 0;
    };
    let info = |row: &Row| &t.tracks[row.track].info;
    let onto = rows.nearest(y, |row| info(row).kind == own.kind);
    onto.map_or(0, |row| info(row).number as i32 - own.number as i32)
}

/// All of the sequence in `wide` points, with a little room behind it.
pub(crate) fn fit(view: &mut View, long: Time, wide: f32) {
    let seconds = long.as_seconds().max(1.0);
    view.scale = f64::from(wide).max(50.0) / (seconds * 1.05);
    view.from = Time::ZERO;
}

/// Shows it `times` as large; `at` stays where it is.
/// (The wheel's; the keys have the playhead in the middle.)
pub(crate) fn zoom(view: &mut View, times: f64, at: Time) {
    let before = view.scale;
    view.scale = (before * times).clamp(LEAST, MOST);
    let kept = (at - view.from).0 as f64 * before / view.scale;
    view.from = Time((at.0 as f64 - kept) as i64).max(Time::ZERO);
}

/// Shows `scale` points a second, with `middle` in the middle.
pub(crate) fn look_at(view: &mut View, scale: f64, middle: Time) {
    view.scale = scale.clamp(LEAST, MOST);
    let half = Time::from_seconds(f64::from(view.wide) / 2.0 / view.scale);
    view.from = (middle - half).max(Time::ZERO);
}

/// The wheel scrolls the tracks of the half it is over, with Shift the time (`time_first`: the
/// other way round), and with `larger` held it zooms.
fn wheel(ui: &Ui, view: &mut View, rows: &Rows, body: Rect, (larger, time_first): (Hold, bool)) {
    let over = rows.over();
    for half in [0, 1] {
        view.down[half] = view.down[half].clamp(0.0, over[half]);
    }
    if !ui.rect_contains_pointer(body.with_min_x(body.left() - HEADS)) {
        return;
    }
    let (by, pinch, keys, at) = ui.input(|i| {
        (
            i.smooth_scroll_delta,
            i.zoom_delta(),
            i.modifiers,
            i.pointer.hover_pos(),
        )
    });
    let time = at.map_or(view.playhead, |at| {
        view.from
            + Time(
                ((at.x - body.left()) as f64 / view.scale * Time::FLICKS_PER_SECOND as f64) as i64,
            )
    });
    if pinch != 1.0 {
        zoom(view, f64::from(pinch), time);
    } else if larger.on(keys) && by.y != 0.0 {
        zoom(view, (f64::from(by.y) / 200.0).exp(), time);
    } else {
        let half = usize::from(at.is_some_and(|at| at.y > rows.halves[0].bottom()));
        // (With Shift what a wheel says is across already. Two fingers say where they go.)
        let by = match time_first && (by.x == 0.0 || by.y == 0.0 && keys.shift) {
            true => egui::vec2(by.y, by.x),
            false => by,
        };
        let by_y = [by.y, -by.y][half];
        view.down[half] = (view.down[half] + by_y).clamp(0.0, over[half]);
        let along = Time((-f64::from(by.x) / view.scale * Time::FLICKS_PER_SECOND as f64) as i64);
        view.from = (view.from + along).max(Time::ZERO);
    }
}
