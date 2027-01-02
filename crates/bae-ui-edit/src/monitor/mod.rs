//! The monitors: the program's shows the sequence in front at the playhead, the source's
//! whatever is looked at by itself, and both play it (`docs/spec/pr/monitors.md`). They are one
//! panel over two sessions.

mod below;
mod buttons;
mod leonardo;
mod pair;
mod screen;

use std::sync::Arc;

use bae_app::Resources;
use bae_edit::Timeline;
use bae_gpu::GpuContext;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_ui::drag::{self, ItemDrag};
use bae_ui::theme::color as colors;
use bae_ui::{Invocation, Panel, PanelContext, TabInfo, tr};
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::Value;

use crate::actions;
use crate::markers;
use crate::session::{Deck, EditSession, SharedEdit};
use crate::windows::{self, State};
use below::Below;
pub(crate) use below::PartDrag;
pub(crate) use pair::{Pair, cut_of};
pub(crate) use screen::{Kit, Posters};
use screen::{Screen, Wanted};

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
}

impl MonitorPanel {
    /// `session`: the one it shows, that of the program or of the source.
    /// `saved`: what it was like when it was closed.
    pub fn new(session: SharedEdit, program: SharedEdit, kit: Kit, saved: Option<&Value>) -> Self {
        let below = Below::new(&session.lock(), saved);
        MonitorPanel {
            session,
            program,
            kit,
            screen: None,
            beside: pair::Beside::default(),
            below,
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
        let area = ui.available_rect_before_wrap();
        if session.deck == Deck::Source
            && ui.rect_contains_pointer(area)
            && let Some(items) = egui::DragAndDrop::payload::<ItemDrag>(ui.ctx())
            && let Some(item) = items
                .0
                .iter()
                .find(|p| bae_edit::query::source(cx.stage, p).is_some())
        {
            drag::accept(ui.ctx());
            ui.ctx()
                .layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.id()))
                .rect_stroke(
                    area.shrink(1.),
                    0.,
                    Stroke::new(2., colors::ACCENT),
                    StrokeKind::Inside,
                );
            if ui.input(|i| i.pointer.primary_released()) {
                session.show(item);
                egui::DragAndDrop::clear_payload(ui.ctx());
                ui.ctx().request_repaint();
            }
        }
        session.tick(cx.stage, cx.resources, ui.ctx());
        if bae_ui::suite::leonardo::active(ui.ctx()) {
            self.page(ui, cx, &mut session);
            return;
        }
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
            Some(t) => self.picture(ui, cx, &session, t, picture),
            // (Its pictures and their memory go with what was shown last.)
            None => self.screen = None,
        }
        if shown.is_none() && session.deck == Deck::Source {
            let text = tr("Double-click something in the Project panel to look at it here.");
            let label = egui::Label::new(egui::RichText::new(text).weak()).wrap();
            ui.put(picture.shrink(20.0), label);
        }
        let late = self.screen.as_ref().map_or(0, Screen::late);
        let pressed = self
            .below
            .ui(ui, cx, &mut session, shown.as_deref(), (below, late));
        drop(session);
        match pressed.or(trimmed) {
            Some(own) if own.id.starts_with("monitor.") => {
                self.below.set(&own.id, to(&own.params));
            }
            Some(action) => _ = self.run(&action, cx),
            None => {}
        }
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
        Some(self.below.save())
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

/// What a line of a menu or a button of the monitor's own turns to.
fn to(params: &Value) -> u32 {
    params["to"].as_u64().unwrap_or(0) as u32
}

fn open(resources: &Resources, kit: &Kit) -> Option<Screen> {
    let gpu = resources.get::<Arc<GpuContext>>()?.clone();
    let registry = resources.get::<Arc<ViewportTextureRegistry>>()?.clone();
    Some(Screen::new(gpu, registry, kit.clone()))
}

impl MonitorPanel {
    /// The menu of a right click on the picture.
    fn menu(&mut self, cx: &mut PanelContext<'_>, session: &EditSession, back: &egui::Response) {
        let name = match session.deck {
            Deck::Program => "program",
            Deck::Source => "source",
        };
        let empty = session.timeline().is_none();
        let below = &self.below;
        let state = |id: &str, params: &Value| State {
            off: empty,
            on: id.starts_with("monitor.") && below.is(id, to(params)),
        };
        let shown = egui::Popup::context_menu(back)
            .show(|ui| windows::menu(ui, cx, (session.habits, name), &state));
        match shown.and_then(|r| r.inner) {
            Some(done) if done.id.starts_with("monitor.") => {
                self.below.set(&done.id, to(&done.params));
            }
            Some(done) => cx.invoke_with(&done.id, done.params),
            None => {}
        }
    }

    fn picture(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        session: &EditSession,
        t: &Timeline,
        room: Rect,
    ) {
        let s = &t.sequence;
        let size = vec2(s.size[0] as f32 * s.pixel_aspect as f32, s.size[1] as f32);
        let zoom = match self.below.zoom() {
            0 => (room.width() / size.x).min(room.height() / size.y),
            // Of the screen's own pixels.
            percent => percent as f32 / 100.0 / ui.ctx().pixels_per_point(),
        };
        if zoom <= 0.0 {
            return;
        }
        let frame = Rect::from_center_size(room.center(), size * zoom);
        let p = ui.painter_at(room);
        let picture_start = bae_ui::suite::mark(ui);
        p.rect_filled(frame, 0.0, Color32::BLACK);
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
        let Some(screen) = &mut self.screen else {
            return;
        };
        let project = cx.resources.get::<bae_ui::files::ProjectFile>();
        let wanted = Wanted {
            stage: cx.stage,
            project: project.and_then(|p| p.get()),
            path: &s.path,
            step: self.below.step(),
            held: session.held_back(cx.stage),
            at: session.playhead(),
            frame: s.frame_rate.frame_duration(),
            speed: session.plays().unwrap_or(0.0),
            end: t.duration(),
        };
        screen.want(&wanted, ui.ctx());
        let image = screen.picture();
        if let Some(picture) = image {
            if bae_ui::suite::leonardo::active(ui.ctx()) {
                let key = egui::Id::new(("pool.frame", &s.path));
                ui.ctx()
                    .data_mut(|d| d.insert_temp(key, (cx.stage.revision(), picture)));
            }
            if session.deck == Deck::Program
                && bae_ui::suite::workspace(ui.ctx()).as_deref() == Some("leonardo_color")
                && let Some(texture) = screen.program_texture()
            {
                use std::hash::{Hash, Hasher};
                let mut key = std::collections::hash_map::DefaultHasher::new();
                (cx.stage.revision(), session.playhead(), &s.path, &texture).hash(&mut key);
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        egui::Id::new("grade.image"),
                        (picture, frame.intersect(room)),
                    );
                    d.insert_temp(egui::Id::new("grade.scope"), (texture, key.finish()));
                });
            }
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(picture, frame, all, Color32::WHITE);
            if screen.cycles_missing() {
                bae_ui_panels::cycles::notice(&p, frame.intersect(room));
            }
        }
        if session.deck == Deck::Program {
            bae_ui::suite::canvas(ui, picture_start, frame.intersect(room), image.is_some());
        }
        if self.below.is("monitor.show", below::SAFE) {
            // Of actions 10 %, of titles 20 % (PR-PROGRAM-MONITOR-OVERLAYS-101): half on each side.
            let line = Stroke::new(1.0, Color32::from_white_alpha(150));
            for part in [0.05, 0.1] {
                let inside = frame.shrink2(frame.size() * part);
                p.rect_stroke(inside, 0.0, line, StrokeKind::Middle);
            }
        }
        if self.below.is("monitor.show", below::OVERLAYS) {
            overlays(&p, cx, session, t, frame);
        }
    }
}
