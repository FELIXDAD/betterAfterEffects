//! The Timeline panel: the tracks of the sequence in front, V1 in the middle and up from
//! there, A1 below it and down (`docs/spec/pr/timeline-editing.md`). Clips are looked at
//! through `bae-edit` and changed by its commands.

mod drag;
mod ends;
mod paint;
mod scale;
mod waves;

use std::sync::Arc;

use bae_edit::query::{Clip, TrackKind};
use bae_edit::{Guest, Timeline, nearest_frame};
use bae_model::{PrimPath, PrimType, Time};
use bae_ui::drag::ItemDrag;
use bae_ui::icons::Icon;
use bae_ui::theme::color as colors;
use bae_ui::{Panel, PanelContext, icons, tr};
use egui::{CursorIcon, Key, PointerButton, Pos2, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

use crate::actions;
use crate::habits::Hold;
use crate::monitor::PartDrag;
use crate::session::{EditSession, Points, SharedEdit, Tool, View};
use crate::timecode::timecode;
use drag::{Drag, Grip, Held};
use scale::{ROW, Scale, rows};

const HEADS: f32 = 176.0;
const BAR: f32 = 26.0;
const RULER: f32 = 26.0;
/// How near to an edge something dragged sticks to it.
const STICKS: f32 = 8.0;

pub(crate) struct TimelinePanel {
    session: SharedEdit,
    grip: Option<Grip>,
    settling: Option<Settling>,
    waves: waves::Waves,
    /// What comes from another panel, and the items it is.
    guests: Option<(Coming, Grip)>,
}

/// What was let go: shown until the command for it has run, so that nothing jumps back in
/// between. When that is refused nothing changes, and what is there shows again.
struct Settling {
    shown: Arc<Timeline>,
    revision: u64,
    /// Of the window, when it was let go: the command runs after it.
    frame: u64,
}

impl TimelinePanel {
    pub fn new(session: SharedEdit) -> Self {
        TimelinePanel {
            session,
            grip: None,
            settling: None,
            waves: waves::Waves::default(),
            guests: None,
        }
    }

    /// Something else is shown than the project has.
    #[cfg(test)]
    pub fn drafts(&self) -> bool {
        self.settling.is_some() || self.grip.is_some()
    }
}

impl Panel for TimelinePanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let shared = self.session.clone();
        let mut session = shared.lock();
        session.tick(cx.stage, cx.resources, ui.ctx());
        let whole = ui.available_rect_before_wrap();
        ui.painter().rect_filled(whole, 0.0, colors::TIMELINE_BG);
        let Some(t) = session.timeline().cloned() else {
            ui.centered_and_justified(|ui| {
                ui.weak(tr(
                    "No sequence is open. Open a project or make a new sequence.",
                ))
            });
            return;
        };
        let (bar, rest) = whole.split_top_bottom_at_y(whole.top() + BAR);
        self.bar(ui, cx, &mut session, &t, bar);
        let (heads, body) = rest.split_left_right_at_x(rest.left() + HEADS);
        self.body(ui, cx, &mut session, t, (heads, body));
        actions::flush(ui.ctx(), cx);
    }

    fn on_action(&mut self, action: &bae_ui::Invocation, cx: &mut PanelContext<'_>) -> bool {
        actions::run(&self.session, action, cx)
    }
}

impl TimelinePanel {
    /// The time, the sequences there are, and the switches.
    fn bar(
        &self,
        ui: &mut Ui,
        cx: &PanelContext<'_>,
        session: &mut EditSession,
        t: &Timeline,
        bar: Rect,
    ) {
        let inner = egui::UiBuilder::new().max_rect(bar.shrink2(vec2(8.0, 2.0)));
        ui.scope_builder(inner, |ui| {
            ui.horizontal_centered(|ui| {
                let rate = t.sequence.frame_rate;
                let at = session.playhead() + t.sequence.start_timecode;
                let time = egui::RichText::new(timecode(rate, at));
                ui.label(time.color(colors::ACCENT).monospace().size(14.0));
                ui.add_space(8.0);
                let mut snap = session.snap;
                let size = vec2(20.0, 18.0);
                let named = |r: egui::Response, name: &str| r.on_hover_text(tr(name));
                let on = bae_ui::widgets::switch_cell(ui, &mut snap, Icon::SnapEdges, size);
                named(on, "Snap in Timeline");
                session.snap = snap;
                let mut linked = session.linked;
                let on = bae_ui::widgets::switch_cell(ui, &mut linked, Icon::Link, size);
                named(on, "Linked Selection");
                session.linked = linked;
                ui.add_space(8.0);
                // Every sequence of the project: the one in front is named.
                let all = cx.stage.prims_of(&PrimType::SEQUENCE);
                let name = |p: &PrimPath| {
                    let view = cx.stage.prim(p);
                    let own = view.as_ref().and_then(|v| v.value("name")?.as_str());
                    own.unwrap_or(p.name()).to_owned()
                };
                let names: Vec<String> = all.iter().map(name).collect();
                let at = all.iter().position(|p| Some(p) == session.active.as_ref());
                let front = at.and_then(|i| names.get(i)).cloned().unwrap_or_default();
                let items: Vec<_> = names.into_iter().map(Some).collect();
                let id = ui.id().with("sequences");
                let label = tr("Sequence");
                let chosen =
                    bae_ui::widgets::list_dropdown(ui, id, &front, at, &items, 220.0, label);
                if let Some(p) = chosen.and_then(|i| all.get(i)) {
                    session.show(p);
                }
            });
        });
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        t: Arc<Timeline>,
        (heads, body): (Rect, Rect),
    ) {
        let (ruler, tracks) = body.split_top_bottom_at_y(body.top() + RULER);
        let (_, heads) = heads.split_top_bottom_at_y(heads.top() + RULER);
        let rows = rows(&t);
        let tall = rows.last().map_or(0.0, |(_, y)| y + ROW);
        let larger = session.habits.held.zoom;
        let view = session.view().expect("there is a timeline");
        view.wide = tracks.width();
        if view.fresh {
            view.fresh = false;
            fit(view, t.duration(), view.wide);
        }
        wheel(ui, view, body, tall - tracks.height(), larger);
        let view = view.clone();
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
            if edits && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                if let Drag::Frame { before, .. } = grip.drag {
                    session.selected = before;
                }
            } else {
                if let Some(now) = ui.input(|i| i.pointer.interact_pos()) {
                    (held, sticks_at) = self.held(ui, cx, session, &t, &scale, (&mut grip, now));
                }
                self.grip = Some(grip);
            }
        }
        let mut comes = None;
        if self.grip.is_none() {
            (comes, sticks_at) = self.visit(ui, cx, session, &t, &scale, (&rows, view.down));
            held = comes.clone();
        }
        let settling = self.settling.as_ref().map(|s| &s.shown);
        let shown = held.as_ref().or(settling).unwrap_or(&t);

        let look = paint::Look {
            stage: cx.stage,
            selected: &session.selected,
            scale,
            down: view.down,
            colors: &session.habits.colors,
        };
        look.tracks(&ui.painter_at(tracks), shown, &rows);
        let of = (cx.stage, cx.resources);
        let color = |clip: &Clip| look.sound(clip);
        let sounds = waves::Shown {
            timeline: shown,
            rows: &rows,
            scale,
            down: view.down,
        };
        self.waves.draw(&ui.painter_at(tracks), of, &sounds, color);
        look.ruler(&ui.painter_at(ruler), ruler, shown);
        if let Some(points) = &session.points {
            look.points(&ui.painter_at(tracks), shown, &rows, points);
        }
        self.heads(ui, cx, &t, &rows, heads, view.down);
        if let Some(grip) = &self.grip
            && matches!(grip.drag, Drag::Frame { .. })
            && let Some(now) = ui.input(|i| i.pointer.interact_pos())
        {
            look.frame(&ui.painter_at(tracks), Rect::from_two_pos(grip.start, now));
        }
        if let Some(at) = sticks_at {
            look.edge(&ui.painter_at(tracks), at);
        }
        look.playhead(ui, ruler, tracks, view.playhead);

        self.pointer(ui, session, &t, &scale, (ruler, tracks), (&rows, view.down));
        let up = ui.input(|i| i.pointer.any_released());
        let grip = match self.guests.take_if(|_| up && comes.is_some()) {
            Some((_, grip)) => {
                egui::DragAndDrop::clear_payload(ui.ctx());
                Some(grip)
            }
            None => self.grip.take_if(|_| up),
        };
        if let Some(grip) = grip {
            if let Some((shown, id, params)) = held.and_then(|_| grip.done(&t)) {
                session.points = None;
                cx.invoke_with(id, params);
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
        (rows, down): (&[(usize, f32)], f32),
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
        let y = at.y - scale.area.top() + down;
        let far = |(_, top): &&(usize, f32)| (*top + ROW / 2.0 - y).abs();
        let row = rows.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        let onto = row.map_or([None; 2], |(track, _)| pair(t, *track));
        // (Of what comes without its picture or its sound the tracks for that stay out of it.)
        let [video, audio] = onto;
        let onto = [video.filter(|_| parts.0), audio.filter(|_| parts.1)];
        let mut by = scale.time(at.x).max(Time::ZERO);
        let mut edge = None;
        if session.snap {
            (by, edge) = grip.snapped(session.playhead(), by, scale.long(STICKS));
        }
        let held = Held {
            by,
            onto,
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
        scale: &Scale,
        (grip, now): (&mut Grip, Pos2),
    ) -> (Option<Arc<Timeline>>, Option<Time>) {
        let keys = ui.input(|i| i.modifiers);
        let own = session.habits.held;
        let start = grip.start;
        match &grip.drag {
            Drag::Playhead => {
                session.go_to(scale.time(now.x));
                return (None, None);
            }
            Drag::Pan { from, down } => {
                if let Some(view) = session.view() {
                    view.from = (*from - scale.long(now.x - start.x)).max(Time::ZERO);
                    view.down = (down - (now.y - start.y)).max(0.0);
                }
                return (None, None);
            }
            Drag::Frame { before, more } => {
                let down = session.view().map_or(0.0, |v| v.down);
                let area = Rect::from_two_pos(start, now);
                let (from, to) = (scale.time(area.left()), scale.time(area.right()));
                let on = |y: f32| {
                    let top = scale.area.top() + y - down;
                    top < area.bottom() && top + ROW > area.top()
                };
                let rows = rows(t).into_iter().filter(|(_, y)| on(*y));
                let inside = rows.flat_map(|(i, _)| {
                    let clips = t.tracks[i].clips();
                    let clips = &clips[..clips.partition_point(|c| c.place.start() < to)];
                    clips.iter().filter(|c| c.place.end() > from)
                });
                session.selected = grip.with_links(inside, session.linked && !own.alone.on(keys));
                if *more {
                    session.selected.extend(before.iter().cloned());
                }
                return (None, None);
            }
            _ => {}
        }
        // (A click that trembles is no drag.)
        if (now - start).length() < 3.0 {
            return (None, None);
        }
        let mut by = scale.long(now.x - start.x);
        let mut edge = None;
        if session.snap {
            (by, edge) = grip.snapped(session.playhead(), by, scale.long(STICKS));
        }
        let up = match &grip.drag {
            Drag::Move { track, .. } => tracks_up(t, *track, start, now),
            _ => 0,
        };
        let held = Held {
            by,
            up,
            insert: own.insert.on(keys),
            copy: own.copy.on(keys),
            linked: session.linked,
            apart: session.habits.tracks_apart,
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
        session: &mut EditSession,
        t: &Timeline,
        scale: &Scale,
        (ruler, tracks): (Rect, Rect),
        (rows, down): (&[(usize, f32)], f32),
    ) {
        let on_ruler = ui.interact(ruler, ui.id().with("ruler"), Sense::drag());
        let on_tracks = ui.interact(tracks, ui.id().with("tracks"), Sense::click_and_drag());
        let pressed = ui.input(|i| i.pointer.button_pressed(PointerButton::Primary));
        let at = ui.input(|i| i.pointer.interact_pos());
        if on_ruler.is_pointer_button_down_on() && pressed {
            self.grip = Some(Grip::new(Drag::Playhead, at.unwrap_or_default(), t));
            return;
        }
        let Some(at) = at.filter(|_| on_tracks.contains_pointer()) else {
            return;
        };
        if bae_ui::clicks::double_clicked(&on_tracks)
            && let Some(source) = &session.source
            && let Some((_, clip)) = hit_track(rows, down, tracks, at)
                .and_then(|i| Some((i, t.tracks.get(i)?.clips())))
                .and_then(|(i, clips)| {
                    let now = scale.time(at.x);
                    Some((i, clips.iter().find(|c| c.place.contains(now))?))
                })
            && let Some(item) = &clip.source
        {
            // Its source, as far as the clip shows it.
            let mut source = source.lock();
            source.show(item);
            let frame = t.sequence.frame_rate.frame_duration();
            let (from, to) = clip.place.source_range(frame);
            source.mark((Some(from), Some(to)));
            source.look_at(clip.place.clip_time(session.playhead()).clamp(from, to));
        }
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
        let hit = hit(t, scale, rows, (down, at.y), taking);
        ui.ctx().set_cursor_icon(match (&hit, tool) {
            _ if self.grip.is_some() => return,
            (_, Tool::Hand) => CursorIcon::Grab,
            (_, Tool::Zoom) if own.zoom.on(keys) => CursorIcon::ZoomOut,
            (_, Tool::Zoom) => CursorIcon::ZoomIn,
            (Some(_), Tool::Razor) => CursorIcon::Crosshair,
            (Some(h), _) if h.points.is_some() => CursorIcon::ResizeHorizontal,
            _ => CursorIcon::Default,
        });
        if middle {
            let pan = Drag::Pan {
                from: scale.from,
                down,
            };
            self.grip = Some(Grip::new(pan, at, t));
            return;
        }
        if !(pressed && on_tracks.is_pointer_button_down_on()) {
            return;
        }
        let drag = match (tool, hit) {
            (Tool::Hand, _) => Some(Drag::Pan {
                from: scale.from,
                down,
            }),
            (Tool::Zoom, _) => {
                let times = if own.zoom.on(keys) { 0.5 } else { 2.0 };
                if let Some(view) = session.view() {
                    zoom(view, times, scale.time(at.x));
                }
                None
            }
            (Tool::TrackForward | Tool::TrackBackward, _) => {
                let time = scale.time(at.x);
                let all = t.clips().filter(|(_, c)| match tool {
                    Tool::TrackForward => c.place.end() > time,
                    _ => c.place.start() < time,
                });
                session.selected = all.map(|(_, c)| c.path.clone()).collect();
                let track = hit_track(rows, down, tracks, at).unwrap_or(0);
                let clips = session.chosen();
                (!clips.is_empty()).then_some(Drag::Move { clips, track })
            }
            (Tool::Razor, Some(h)) => {
                self.razor(ui, session, t, scale, &h, at);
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
                session.points = Some(match session.linked && !own.alone.on(keys) {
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
                let more = own.more.on(keys);
                if more || !session.selected.contains(&h.clip) {
                    session.select(&h.clip, more, own.alone.on(keys));
                }
                let clips = session.chosen();
                (!clips.is_empty()).then_some(Drag::Move {
                    clips,
                    track: h.track,
                })
            }
            (_, None) => {
                let more = own.more.on(keys);
                let before = match more {
                    true => session.selected.clone(),
                    false => std::mem::take(&mut session.selected),
                };
                session.points = None;
                Some(Drag::Frame { before, more })
            }
        };
        self.grip = drag.map(|d| Grip::new(d, at, t));
    }

    /// Cuts the clip under the pointer, with Shift every track.
    fn razor(
        &self,
        ui: &Ui,
        session: &EditSession,
        t: &Timeline,
        scale: &Scale,
        hit: &Hit,
        at: Pos2,
    ) {
        let keys = ui.input(|i| i.modifiers);
        let own = session.habits.held;
        let mut time = nearest_frame(t.sequence.frame_rate, scale.time(at.x));
        let playhead = session.playhead();
        if session.snap && (scale.x(playhead) - at.x).abs() < STICKS {
            time = playhead;
        }
        let track = &t.tracks[hit.track].info.path;
        let mut params = json!({
            "sequence": t.sequence.path, "at": time, "linked": session.linked && !own.alone.on(keys),
        });
        if !own.more.on(keys) {
            params["tracks"] = json!([track]);
        }
        actions::later(ui.ctx(), "clip.razor", params);
    }

    /// The names and switches of the tracks.
    fn heads(
        &self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        t: &Timeline,
        rows: &[(usize, f32)],
        heads: Rect,
        down: f32,
    ) {
        ui.painter().rect_filled(heads, 0.0, colors::PANEL);
        let clip = ui.clip_rect().intersect(heads);
        let at = egui::UiBuilder::new().max_rect(heads);
        ui.scope_builder(at, |ui| {
            ui.set_clip_rect(clip);
            for (i, y) in rows {
                let info = &t.tracks[*i].info;
                let top = heads.top() + y - down;
                let row = Rect::from_min_size(pos2(heads.left(), top), vec2(HEADS, ROW - 1.0));
                if !row.intersects(heads) {
                    continue;
                }
                ui.painter().rect_filled(row, 0.0, colors::ROW);
                let letter = match info.kind {
                    TrackKind::Audio => "A",
                    TrackKind::Caption => "C",
                    _ => "V",
                };
                let number = format!("{letter}{}", info.number);
                let mid = row.center().y;
                let font = bae_ui::theme::body();
                let p = ui.painter();
                let left = |x: f32| pos2(row.left() + x, mid);
                let align = egui::Align2::LEFT_CENTER;
                p.text(left(8.0), align, &number, font.clone(), colors::TEXT_STRONG);
                let name = p.with_clip_rect(row.with_max_x(row.right() - 78.0).intersect(clip));
                name.text(left(34.0), align, &info.name, font, colors::TEXT_DIM);
                let mut x = row.right() - 74.0;
                let sound = info.kind == TrackKind::Audio;
                let cells = [
                    Some(("Toggle Track Lock", Icon::Lock, info.locked, "locked")),
                    (!sound).then_some(("Toggle Track Output", Icon::Eye, info.enabled, "enabled")),
                    sound.then_some(("Mute Track", Icon::Speaker, !info.muted, "muted")),
                    sound.then_some(("Solo Track", Icon::Solo, info.solo, "solo")),
                ];
                for (name, icon, on, attr) in cells.into_iter().flatten() {
                    let cell = Rect::from_center_size(pos2(x + 10.0, mid), vec2(20.0, 20.0));
                    x += 24.0;
                    let id = ui.id().with((*i, attr));
                    let r = ui.interact(cell, id, Sense::click());
                    let label = format!("{number} {}", tr(name));
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, &label)
                    });
                    let color = match (on, r.hovered()) {
                        (_, true) => colors::TEXT_STRONG,
                        (true, _) => colors::ICON,
                        (false, _) => colors::TEXT_DISABLED,
                    };
                    icons::paint(ui.painter(), cell.shrink(3.0), icon, color);
                    if r.on_hover_text(tr(name)).clicked() {
                        // (Muted is what is stored, heard what is shown.)
                        let to = if attr == "muted" { on } else { !on };
                        cx.invoke_with("track.set", json!({"track": info.path, attr: to}));
                    }
                }
            }
        });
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

/// What lies under the pointer.
struct Hit {
    track: usize,
    clip: PrimPath,
    /// The ends the pointer is near to.
    points: Option<Points>,
}

fn hit_track(rows: &[(usize, f32)], down: f32, tracks: Rect, at: Pos2) -> Option<usize> {
    let y = at.y - tracks.top() + down;
    let row = rows.iter().find(|(_, top)| (*top..*top + ROW).contains(&y));
    row.map(|(i, _)| *i)
}

fn hit(
    t: &Timeline,
    scale: &Scale,
    rows: &[(usize, f32)],
    (down, y): (f32, f32),
    taking: ends::Taking<'_>,
) -> Option<Hit> {
    let track = hit_track(rows, down, scale.area, pos2(taking.x, y))?;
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

/// How many tracks up the pointer went: among those of the same kind.
fn tracks_up(t: &Timeline, track: usize, start: Pos2, now: Pos2) -> i32 {
    let rows = ((start.y - now.y) / ROW).round() as i32;
    match t.tracks.get(track).map(|t| t.info.kind) {
        // (Down is one more there.)
        Some(TrackKind::Audio) => -rows,
        _ => rows,
    }
}

/// All of the sequence in `wide` points, with a little room behind it.
pub(crate) fn fit(view: &mut View, long: Time, wide: f32) {
    let seconds = long.as_seconds().max(1.0);
    view.scale = f64::from(wide).max(50.0) / (seconds * 1.05);
    view.from = Time::ZERO;
}

/// Shows it `times` as large; `at` stays where it is.
pub(crate) fn zoom(view: &mut View, times: f64, at: Time) {
    let before = view.scale;
    view.scale = (before * times).clamp(0.01, 6000.0);
    let kept = (at - view.from).0 as f64 * before / view.scale;
    view.from = Time((at.0 as f64 - kept) as i64).max(Time::ZERO);
}

/// The wheel scrolls the tracks, with Shift the time, and with `larger` held it zooms.
fn wheel(ui: &Ui, view: &mut View, body: Rect, over: f32, larger: Hold) {
    let over = over.max(0.0);
    view.down = view.down.clamp(0.0, over);
    if !ui.rect_contains_pointer(body) {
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
        view.down = (view.down - by.y).clamp(0.0, over);
        let along = Time((-f64::from(by.x) / view.scale * Time::FLICKS_PER_SECOND as f64) as i64);
        view.from = (view.from + along).max(Time::ZERO);
    }
}
