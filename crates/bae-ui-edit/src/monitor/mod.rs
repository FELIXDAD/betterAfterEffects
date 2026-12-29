//! The monitors: the program's shows the sequence in front at the playhead, the source's
//! whatever is looked at by itself, and both play it (`docs/spec/pr/monitors.md`). They are one
//! panel over two sessions.

mod below;
mod buttons;
mod cameras;
mod compare;
pub(crate) mod handles;
pub(crate) mod masks;
mod pair;
mod screen;
mod show;
mod writing;

use std::sync::{Arc, MutexGuard};

use bae_app::Resources;
use bae_edit::Timeline;
use bae_gpu::GpuContext;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_ui::drag::{self, ItemDrag};
use bae_ui::theme::color as colors;
use bae_ui::{Invocation, Panel, PanelContext, TabInfo, tr};
use bae_ui_panels::guides;
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::Value;

use crate::actions;
use crate::markers;
use crate::session::{Deck, EditSession, SharedEdit, Tool};
use crate::windows::{self, State};
use below::Below;
pub(crate) use below::PartDrag;
use cameras::Cameras;
pub(crate) use compare::{COMPARE, Compare};
use handles::Handles;
pub(crate) use pair::{Pair, cut_of};
pub(crate) use screen::{Kit, Screen, Wanted};
pub(crate) use show::{Show, to};

/// Above the picture; with the rows below it what is left is the picture's.
const ABOVE: f32 = 18.0;

pub(crate) struct MonitorPanel {
    session: SharedEdit,
    /// The program's: keys that are not of a monitor alone go there.
    program: SharedEdit,
    kit: Kit,
    screen: Option<Screen>,
    beside: pair::Beside,
    below: Below,
    handles: Handles,
    cameras: Cameras,
    other: compare::Other,
    rulers: guides::Rulers,
}

impl MonitorPanel {
    /// `session`: the one it shows, that of the program or of the source.
    /// `saved`: what it was like when it was closed.
    pub fn new(session: SharedEdit, program: SharedEdit, kit: Kit, saved: Option<&Value>) -> Self {
        let below = {
            let mut session = session.lock();
            session.show.restore(saved);
            Below::new(&session, saved)
        };
        MonitorPanel {
            session,
            program,
            kit,
            screen: None,
            beside: pair::Beside::default(),
            below,
            handles: Handles::default(),
            cameras: Cameras::default(),
            other: compare::Other::default(),
            rulers: guides::Rulers::default(),
        }
    }

    fn run(&self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        actions::run_in_source(&self.session, &self.program, action, cx)
    }
}

impl Panel for MonitorPanel {
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        let session = self.session.lock();
        let shown = session.active.as_ref().filter(|p| cx.stage.has_prim(p));
        TabInfo::new(match (shown, session.deck) {
            (Some(p), _) => format!("{}: {}", tr(cx.kind_title), crate::name_of(cx.stage, p)),
            (None, Deck::Program) => tr("Program: (no sequences)").to_owned(),
            (None, Deck::Source) => tr("Source: (no clips)").to_owned(),
        })
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let shared = self.session.clone();
        let mut session = shared.lock();
        session.tick(cx.stage, cx.resources, ui.ctx());
        let whole = ui.available_rect_before_wrap();
        ui.painter().rect_filled(whole, 0.0, colors::PANEL);
        let shown = session.timeline().cloned();
        let below = whole.with_min_y((whole.bottom() - below::HEIGHT).max(whole.top()));
        let picture = whole
            .with_min_y(whole.top() + ABOVE)
            .with_max_y(below.top());
        // (Beside the picture too: PR-PROGRAM-MONITOR-502.)
        let back = ui.interact(picture, ui.id().with("menu"), Sense::click());
        self.menu(cx, &session, &back);
        // (It is not trimmed any more once no cut is selected.)
        session.trims = session.trims.filter(|_| session.points.is_some());
        let pair = session.pair.is_some() || session.trims.is_some();
        let mut trimmed = None;
        match &shown {
            Some(t) if pair && session.deck == Deck::Program => {
                let room = picture.shrink2(vec2(0.0, 6.0));
                trimmed = self.beside.ui(ui, cx, &self.kit, &session, (t, room));
            }
            Some(t) => {
                let mut picture = picture;
                let compare = session.compare.filter(|_| session.deck == Deck::Program);
                if let Some(compare) = compare {
                    let of = (&mut *session, compare);
                    trimmed = self.other.ui(ui, cx, &self.kit, of, (t, picture));
                    let s = &t.sequence;
                    let shape = vec2(s.size[0] as f32 * s.pixel_aspect as f32, s.size[1] as f32);
                    let [(place, seen), _] = compare.places(picture, shape);
                    self.picture(ui, cx, &session, t, (seen.intersect(picture), place));
                    self.below_and_what(ui, cx, session, (below, trimmed));
                    return;
                }
                self.other = compare::Other::default();
                if session.cameras && session.deck == Deck::Program {
                    let middle = picture.center().x;
                    let left = picture.with_max_x(middle - 3.0).shrink(4.0);
                    trimmed = self.cameras.ui(ui, cx, &self.kit, &session, (t, left));
                    picture = picture.with_min_x(middle + 3.0);
                } else {
                    self.cameras = Cameras::default();
                }
                let program = session.deck == Deck::Program;
                let rulers = program && session.show.has(show::RULERS);
                let (rulers, room) = guides::layout(picture, rulers);
                let frame = self.place(ui, &mut session, t, room, &back);
                if let Some(frame) = frame {
                    self.picture(ui, cx, &session, t, (room, frame));
                }
                if let Some(frame) = frame.filter(|_| program) {
                    let busy = self.guides(ui, cx, &session, t, (room, frame, rulers));
                    if !busy {
                        let there = (room, frame, &back);
                        self.handles.ui(ui, cx, &mut session, t, there);
                    }
                }
            }
            // (Its pictures and their memory go with what was shown last.)
            None => self.screen = None,
        }
        if shown.is_none() && session.deck == Deck::Source {
            let text = tr("Double-click something in the Project panel to look at it here.");
            let label = egui::Label::new(egui::RichText::new(text).weak()).wrap();
            ui.put(picture.shrink(20.0), label);
        }
        self.below_and_what(ui, cx, session, (below, trimmed));
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let mut session = self.session.lock();
        let own = |line: &str| {
            line.starts_with("close").then_some(State {
                off: session.active.is_none(),
                on: false,
            })
        };
        let state = |_: &str, _: &Value| State::default();
        let of = (session.habits, "panel_monitor");
        let Some(done) = windows::menu_with(ui, cx, of, &state, &own) else {
            return;
        };
        let gone: Vec<_> = match done.line {
            "close_all" => session.open.clone(),
            _ => session.active.iter().cloned().collect(),
        };
        for one in gone {
            session.close(&one);
        }
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        self.run(action, cx)
    }

    fn save_state(&self) -> Option<Value> {
        let mut saved = self.below.save();
        saved["show"] = self.session.lock().show.saved();
        Some(saved)
    }
}

/// What is written over the picture at first: at the left in the middle the time of the source
/// that is seen, and below in the middle what the markers say that are there. (How it looks was
/// not measured, only what is where, how large and how dark: PR-PROGRAM-MONITOR-OVERLAYS-101 to
/// 108.)
fn overlays(
    p: &egui::Painter,
    cx: &PanelContext<'_>,
    session: &EditSession,
    t: &Timeline,
    frame: Rect,
) {
    let now = session.playhead();
    let write = |at: Pos2, align: Align2, text: String| {
        let font = egui::FontId::proportional(16.0);
        let text = p.layout_no_wrap(text, font, Color32::WHITE);
        let rect = align.anchor_size(at, text.size() + vec2(10.0, 4.0));
        p.rect_filled(rect, 0.0, Color32::from_black_alpha(128));
        p.galley(rect.min + vec2(5.0, 2.0), text, Color32::WHITE);
    };
    let inside = frame.shrink2(frame.size() * 0.05);
    let seen = t.frame_at(now);
    if let Some(top) = seen.video.last()
        && let Some(source) = &top.clip.source
        && let Some(own) = bae_edit::query::source(cx.stage, source)
    {
        let rate = own.frame_rate.unwrap_or(t.sequence.frame_rate);
        let text = crate::timecode::timecode(rate, top.clip_time);
        write(inside.left_center(), Align2::LEFT_CENTER, text);
    }
    let there = markers::listed(session, cx.stage, t, None).into_iter();
    let there = there.filter(|m| {
        let frame = t.sequence.frame_rate.frame_duration();
        (m.at..m.at + m.marker.duration.max(frame)).contains(&now)
    });
    let said = there.map(|m| match m.marker.comment.is_empty() {
        true => m.marker.name,
        false => m.marker.comment,
    });
    let said: Vec<_> = said.filter(|s| !s.is_empty()).collect();
    if !said.is_empty() {
        write(
            inside.center_bottom(),
            Align2::CENTER_BOTTOM,
            said.join("  "),
        );
    }
}

/// `add_guide`, `safe_guides` and `clear_guides`, for what the monitor shows.
pub(crate) fn change_guides(
    session: &EditSession,
    cx: &mut PanelContext<'_>,
    what: &str,
    params: &Value,
) {
    let Some(t) = session.timeline() else { return };
    let size = t.sequence.size.map(f64::from);
    let item = &t.sequence.path;
    let mut all = guides::guides_of(cx.stage, item);
    let before = all.clone();
    let new = match what {
        "clear_guides" => {
            all.clear();
            Vec::new()
        }
        "safe_guides" => {
            // Of actions and of titles, on each side.
            let sides = [0.05, 0.1, 0.9, 0.95];
            let one = |vertical: bool| {
                let long = size[usize::from(!vertical)];
                sides.map(|part| guides::Guide {
                    vertical,
                    at: (long * part).round(),
                })
            };
            [one(true), one(false)].concat()
        }
        _ => {
            let vertical = params["orientation"] != "horizontal";
            let long = size[usize::from(!vertical)];
            let mut at = params["position"].as_f64().unwrap_or(0.0);
            if params["unit"] == "percent" {
                at *= long / 100.0;
            }
            if params["from"] == "right" {
                at = long - at;
            }
            vec![guides::Guide { vertical, at }]
        }
    };
    for guide in new {
        if !all.contains(&guide) {
            all.push(guide);
        }
    }
    if all != before {
        let (id, params) = guides::written(item, &all);
        cx.invoke_with(id, params);
    }
}

/// What draws pictures, where there is a graphics card.
pub(crate) fn open(resources: &Resources, kit: &Kit) -> Option<Screen> {
    let gpu = resources.get::<Arc<GpuContext>>()?.clone();
    let registry = resources.get::<Arc<ViewportTextureRegistry>>()?.clone();
    Some(Screen::new(gpu, registry, kit.clone()))
}

/// What is behind a picture that lets something through. `from`: where the first square begins.
fn squares(p: &egui::Painter, area: Rect, from: Pos2) {
    const SIDE: f32 = 8.0;
    p.rect_filled(area, 0.0, Color32::from_gray(0xc8));
    let row = |y: f32| ((y - from.y) / SIDE).floor() as i32;
    let column = |x: f32| ((x - from.x) / SIDE).floor() as i32;
    for j in row(area.top())..=row(area.bottom()) {
        for i in column(area.left())..=column(area.right()) {
            if (i + j) % 2 == 0 {
                continue;
            }
            let at = from + vec2(i as f32, j as f32) * SIDE;
            let square = Rect::from_min_size(at, vec2(SIDE, SIDE)).intersect(area);
            p.rect_filled(square, 0.0, Color32::from_gray(0x9a));
        }
    }
}

/// A menu of the monitor, and what its lines do.
fn lines(cx: &mut PanelContext<'_>, session: &EditSession, name: &str, popup: egui::Popup<'_>) {
    let empty = session.timeline().is_none();
    let state = |id: &str, params: &Value| State {
        off: empty,
        on: session.is_on(id, params) == Some(true),
    };
    let shown = popup.show(|ui| windows::menu(ui, cx, (session.habits, name), &state));
    if let Some(done) = shown.and_then(|r| r.inner) {
        cx.invoke_with(&done.id, done.params);
    }
}

impl MonitorPanel {
    /// What is below the picture, and what was pressed there or in it (`pressed`).
    fn below_and_what(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        mut session: MutexGuard<'_, EditSession>,
        (below, pressed): (Rect, Option<Invocation>),
    ) {
        let shown = session.timeline().cloned();
        let late = self.screen.as_ref().map_or(0, Screen::late);
        session.seen = self.screen.as_ref().and_then(Screen::seen);
        let own = self
            .below
            .ui(ui, cx, &mut session, shown.as_deref(), (below, late));
        drop(session);
        if let Some(action) = own.or(pressed) {
            self.run(&action, cx);
        }
    }

    /// The menu of a right click on the picture.
    fn menu(&mut self, cx: &mut PanelContext<'_>, session: &EditSession, back: &egui::Response) {
        let name = match session.deck {
            Deck::Program => "program",
            Deck::Source => "source",
        };
        lines(cx, session, name, egui::Popup::context_menu(back));
    }

    /// Where the sequence's frame is on the screen, and what the Hand and the Zoom tool do to
    /// that. The middle button is a hand too.
    fn place(
        &mut self,
        ui: &Ui,
        session: &mut EditSession,
        t: &Timeline,
        room: Rect,
        back: &egui::Response,
    ) -> Option<Rect> {
        let s = &t.sequence;
        let size = vec2(s.size[0] as f32 * s.pixel_aspect as f32, s.size[1] as f32);
        let fits = (room.width() / size.x).min(room.height() / size.y);
        // Of the screen's own pixels.
        let one = 1.0 / (100.0 * ui.ctx().pixels_per_point());
        let zoom = |percent: u32| match percent {
            0 => fits,
            percent => percent as f32 * one,
        };
        let mut scale = zoom(session.show.zoom);
        if scale <= 0.0 {
            return None;
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let pointer = pointer.filter(|p| room.contains(*p) && back.contains_pointer());
        let mut by = egui::Vec2::ZERO;
        if ui.input(|i| i.pointer.middle_down()) && pointer.is_some() {
            by = ui.input(|i| i.pointer.delta());
        }
        match session.tool {
            Tool::Hand => {
                let r = ui.interact(room, ui.id().with("hand"), Sense::drag());
                by += r.drag_delta();
                let icon = match r.dragged() {
                    true => egui::CursorIcon::Grabbing,
                    false => egui::CursorIcon::Grab,
                };
                r.on_hover_and_drag_cursor(icon);
            }
            Tool::Zoom if let Some(at) = pointer => {
                let out = ui.input(|i| i.modifiers.alt);
                ui.ctx().set_cursor_icon(match out {
                    true => egui::CursorIcon::ZoomOut,
                    false => egui::CursorIcon::ZoomIn,
                });
                if back.clicked() {
                    // What is under the pointer stays there.
                    let from = at - room.center();
                    let there = session.show.off + from / scale;
                    let to = session.show.next_zoom(fits / one, !out);
                    session.show.zoom_to(to);
                    scale = zoom(to);
                    session.show.off = there - from / scale;
                }
            }
            _ => {}
        }
        session.show.off -= by / scale;
        session.show.settle(size * scale, room.size(), scale);
        let middle = room.center() - session.show.off * scale;
        Some(Rect::from_center_size(middle, size * scale))
    }

    /// The guides over the picture, and the rulers beside it. Whether the pointer has one.
    fn guides(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &EditSession,
        t: &Timeline,
        (room, frame, rulers): (Rect, Rect, Option<(Rect, Rect)>),
    ) -> bool {
        let look = guides::Look {
            shown: session.show.has(show::GUIDES),
            locked: session.show.has(show::LOCKED),
            grab: session.tool == Tool::Selection && session.plays().is_none(),
        };
        let place = handles::Place::new(frame, t);
        let item = Some(&t.sequence.path);
        let of = (&place as &dyn guides::Spot, room, rulers);
        let done = guides::frame(&mut self.rulers, ui, cx, item, of, look);
        if let Some(list) = done.guides {
            let (id, params) = guides::written(&t.sequence.path, &list);
            cx.invoke_with(id, params);
        }
        done.busy
    }

    /// Draws the picture in its `frame`, as far as `room` goes.
    fn picture(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        session: &EditSession,
        t: &Timeline,
        (room, frame): (Rect, Rect),
    ) {
        let s = &t.sequence;
        let p = ui.painter_at(room);
        match session.show.has(show::CLEAR) {
            true => squares(&p, frame.intersect(room), frame.min),
            false => _ = p.rect_filled(frame, 0.0, Color32::BLACK),
        }
        if session.deck == Deck::Source {
            // Pulled out of the monitor it goes where it is dropped.
            let r = ui.interact(
                frame.intersect(room),
                ui.id().with("picture"),
                Sense::drag(),
            );
            drag::source(
                &r,
                || drag::Ghost::of(&r, 1),
                || ItemDrag(vec![s.path.clone()]),
            );
        }
        if self.screen.is_none() {
            self.screen = open(cx.resources, &self.kit);
        }
        // (Without a graphics card it stays black.)
        let Some(screen) = &mut self.screen else {
            return;
        };
        let project = cx.resources.get::<bae_ui::files::ProjectFile>();
        let wanted = Wanted {
            stage: cx.stage,
            copy: 0,
            project: project.and_then(|p| p.get()),
            path: &s.path,
            step: session.show.step(session.plays().is_some()),
            channel: session.show.channel,
            held: session.held_back(cx.stage),
            at: session.playhead(),
            frame: s.frame_rate.frame_duration(),
            speed: session.plays().unwrap_or(0.0),
            end: t.duration(),
        };
        screen.want(&wanted, ui.ctx());
        if let Some(picture) = screen.picture() {
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(picture, frame, all, Color32::WHITE);
        }
        if session.show.has(show::SAFE) {
            // Of actions 10 %, of titles 20 % (PR-PROGRAM-MONITOR-OVERLAYS-101): half on each side.
            let line = Stroke::new(1.0, Color32::from_white_alpha(150));
            for part in [0.05, 0.1] {
                let inside = frame.shrink2(frame.size() * part);
                p.rect_stroke(inside, 0.0, line, StrokeKind::Middle);
            }
        }
        if session.show.has(show::OVERLAYS) {
            overlays(&p, cx, session, t, frame);
        }
    }
}
