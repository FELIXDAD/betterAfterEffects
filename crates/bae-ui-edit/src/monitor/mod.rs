//! The Program monitor: the sequence in front at the playhead, and what plays it
//! (`docs/spec/pr/monitors.md`).

mod screen;

use std::sync::Arc;

use bae_app::Resources;
use bae_edit::Timeline;
use bae_gpu::GpuContext;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::Time;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color as colors};
use bae_ui::widgets::{TimeFormat, list_dropdown};
use bae_ui::{Invocation, Panel, PanelContext, tr};
use egui::{Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};

use crate::actions;
use crate::session::{EditSession, SharedEdit};
pub(crate) use screen::Kit;
use screen::{Screen, Wanted};

const INFO: f32 = 26.0;
const RULER: f32 = 18.0;
const BUTTONS: f32 = 34.0;

/// Of the picture, in percent; 0: as large as fits.
const ZOOMS: [u32; 9] = [0, 10, 25, 50, 75, 100, 150, 200, 400];
/// Every how many pixels one is drawn, and what Premiere calls that.
const STEPS: [(u32, &str); 5] = [
    (1, "Full"),
    (2, "1/2"),
    (4, "1/4"),
    (8, "1/8"),
    (16, "1/16"),
];

pub(crate) struct ProgramPanel {
    session: SharedEdit,
    kit: Kit,
    screen: Option<Screen>,
    zoom: usize,
    step: usize,
}

impl ProgramPanel {
    pub fn new(session: SharedEdit, kit: Kit) -> Self {
        ProgramPanel {
            session,
            kit,
            screen: None,
            zoom: 0,
            step: 0,
        }
    }
}

impl Panel for ProgramPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let shared = self.session.clone();
        let mut session = shared.lock();
        session.tick(cx.stage, cx.resources, ui.ctx());
        let whole = ui.available_rect_before_wrap();
        ui.painter().rect_filled(whole, 0.0, colors::PANEL);
        let Some(t) = session.timeline().cloned() else {
            // (Its pictures and their memory go with the last sequence.)
            self.screen = None;
            return;
        };
        let (rest, buttons) = whole.split_top_bottom_at_y(whole.bottom() - BUTTONS);
        let (rest, ruler) = rest.split_top_bottom_at_y(rest.bottom() - RULER);
        let (picture, info) = rest.split_top_bottom_at_y(rest.bottom() - INFO);
        self.picture(ui, cx, &session, &t, picture);
        self.info(ui, &session, &t, info);
        scrub(ui, &mut session, &t, ruler);
        let pressed = transport(ui, &session, buttons);
        drop(session);
        if let Some(action) = pressed {
            actions::run(&shared, &action, cx);
        }
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        actions::run(&self.session, action, cx)
    }
}

fn open(resources: &Resources, kit: &Kit) -> Option<Screen> {
    let gpu = resources.get::<Arc<GpuContext>>()?.clone();
    let registry = resources.get::<Arc<ViewportTextureRegistry>>()?.clone();
    Some(Screen::new(gpu, registry, kit.clone()))
}

impl ProgramPanel {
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
        let zoom = match ZOOMS[self.zoom] {
            0 => (room.width() / size.x).min(room.height() / size.y),
            // Of the screen's own pixels.
            percent => percent as f32 / 100.0 / ui.ctx().pixels_per_point(),
        };
        let frame = Rect::from_center_size(room.center(), size * zoom);
        let p = ui.painter_at(room);
        p.rect_filled(frame, 0.0, Color32::BLACK);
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
            step: STEPS[self.step].0,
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
    }

    /// The time, how large and how fine the picture is, how long the marked part is.
    fn info(&mut self, ui: &mut Ui, session: &EditSession, t: &Timeline, bar: Rect) {
        let rate = t.sequence.frame_rate;
        let format = TimeFormat::timecode(rate.as_f64());
        let inner = bar.shrink2(vec2(8.0, 2.0));
        let text = |time: Time| format.format(rate.time_to_frame(time));
        let font = egui::FontId::monospace(13.0);
        let now = text(session.playhead() + t.sequence.start_timecode);
        let p = ui.painter();
        p.text(
            inner.left_center(),
            Align2::LEFT_CENTER,
            now,
            font.clone(),
            colors::ACCENT,
        );
        let long = session
            .marked()
            .map_or(Time::ZERO, |marked| marked.end - marked.start);
        p.text(
            inner.right_center(),
            Align2::RIGHT_CENTER,
            text(long),
            font,
            colors::TEXT_DIM,
        );
        // Pictures came too late and were left out (Premiere's Dropped Frame Indicator).
        let late = self.screen.as_ref().map_or(0, Screen::late);
        if late > 0 {
            let at = inner.right_center() - vec2(100.0, 0.0);
            let light = Rect::from_center_size(at, vec2(12.0, 12.0));
            p.circle_filled(at, 4.0, Color32::from_rgb(0xe8, 0xb0, 0x30));
            ui.interact(light, ui.id().with("late"), Sense::hover())
                .on_hover_text(format!("{}: {late}", tr("Dropped Frames")));
        }
        let middle = Rect::from_center_size(inner.center(), vec2(200.0, inner.height()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(middle), |ui| {
            ui.horizontal_centered(|ui| {
                let names = ZOOMS.map(|z| match z {
                    0 => tr("Fit").to_owned(),
                    z => format!("{z}%"),
                });
                let items = names.clone().map(Some);
                let (id, at) = (ui.id().with("zoom"), self.zoom);
                let label = tr("Select Zoom Level");
                let new = list_dropdown(ui, id, &names[at], Some(at), &items, 90.0, label);
                self.zoom = new.unwrap_or(at);
                let items = STEPS.map(|(_, name)| Some(tr(name)));
                let (id, at) = (ui.id().with("resolution"), self.step);
                let label = tr("Playback Resolution");
                let shown = tr(STEPS[at].1);
                let new = list_dropdown(ui, id, shown, Some(at), &items, 90.0, label);
                self.step = new.unwrap_or(at);
            });
        });
    }
}

/// All of the sequence, the part that is marked, and the playhead, which follows the pointer.
fn scrub(ui: &Ui, session: &mut EditSession, t: &Timeline, bar: Rect) {
    let line = bar.shrink2(vec2(10.0, 0.0));
    let long = t.duration().as_seconds().max(1e-9);
    let x = |time: Time| {
        let part = (time.as_seconds() / long).clamp(0.0, 1.0);
        line.left() + line.width() * part as f32
    };
    let r = ui.interact(bar, ui.id().with("scrub"), Sense::click_and_drag());
    if let Some(at) = r
        .interact_pointer_pos()
        .filter(|_| r.is_pointer_button_down_on())
    {
        let part = f64::from((at.x - line.left()) / line.width()).clamp(0.0, 1.0);
        let last = t.duration() - t.sequence.frame_rate.frame_duration();
        session.go_to(Time::from_seconds(part * long).min(last));
    }
    let p = ui.painter_at(bar);
    let y = bar.center().y;
    let groove = Rect::from_x_y_ranges(line.x_range(), y - 2.0..=y + 2.0);
    p.rect_filled(groove, 2.0, colors::FIELD);
    let s = &t.sequence;
    if let Some(m) = session
        .marked()
        .filter(|_| s.mark_in.is_some() || s.mark_out.is_some())
    {
        let marked = Rect::from_x_y_ranges(x(m.start)..=x(m.end), groove.y_range());
        p.rect_filled(marked, 0.0, colors::ACCENT.gamma_multiply(0.5));
    }
    let at = x(session.playhead());
    p.circle_filled(pos2(at, y), 5.0, colors::PLAYHEAD);
}

/// What a button shows: a picture, or a brace with or without an arrow to it.
#[derive(Clone, Copy)]
enum Face {
    Icon(Icon),
    Brace { left: bool, arrow: bool },
}

/// The buttons under the picture. The one that was pressed.
fn transport(ui: &Ui, session: &EditSession, bar: Rect) -> Option<Invocation> {
    let plays = session.plays().is_some();
    let brace = |left, arrow| Face::Brace { left, arrow };
    let play = match plays {
        true => (Face::Icon(Icon::Stop), "Stop"),
        false => (Face::Icon(Icon::Play), "Play"),
    };
    let all = [
        (
            brace(true, false),
            "Mark In",
            actions::MARK,
            json!({"what": "in"}),
        ),
        (
            brace(false, false),
            "Mark Out",
            actions::MARK,
            json!({"what": "out"}),
        ),
        (
            brace(true, true),
            "Go to In",
            actions::GO,
            json!({"to": "in"}),
        ),
        (
            Face::Icon(Icon::PrevFrame),
            "Step Back 1 Frame",
            actions::STEP,
            json!({"frames": -1}),
        ),
        (play.0, play.1, actions::PLAY, Value::Null),
        (
            Face::Icon(Icon::NextFrame),
            "Step Forward 1 Frame",
            actions::STEP,
            json!({"frames": 1}),
        ),
        (
            brace(false, true),
            "Go to Out",
            actions::GO,
            json!({"to": "out"}),
        ),
        (Face::Icon(Icon::Loop), "Loop", actions::LOOP, Value::Null),
    ];
    let (wide, high) = (32.0, 26.0);
    let left = bar.center().x - wide * all.len() as f32 / 2.0;
    let mut pressed = None;
    for (i, (face, title, action, params)) in all.into_iter().enumerate() {
        let at = pos2(left + wide * i as f32, bar.center().y - high / 2.0);
        let cell = Rect::from_min_size(at, vec2(wide - 2.0, high));
        let r = ui.interact(cell, ui.id().with(("transport", i)), Sense::click());
        let on = action == actions::LOOP && session.repeat;
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tr(title))
        });
        let p = ui.painter();
        if r.hovered() || on {
            p.rect_filled(
                cell,
                3.0,
                if on { colors::BUTTON_ON } else { colors::HOVER },
            );
        }
        draw(p, cell, face, colors::ICON);
        if r.on_hover_text(tr(title)).clicked() {
            pressed = Some(Invocation::with_params(action, params));
        }
    }
    pressed
}

fn draw(p: &egui::Painter, cell: Rect, face: Face, color: Color32) {
    let square = Rect::from_center_size(cell.center(), vec2(16.0, 16.0));
    let (left, arrow) = match face {
        Face::Icon(icon) => return icons::paint(p, square, icon, color),
        Face::Brace { left, arrow } => (left, arrow),
    };
    let text = if left { "{" } else { "}" };
    // The arrow comes to the brace from inside of it.
    let side = if left { 1.0 } else { -1.0 };
    let at = square.center() - vec2(if arrow { 4.0 * side } else { 0.0 }, 1.0);
    p.text(at, Align2::CENTER_CENTER, text, theme::font(17.0), color);
    if arrow {
        let (tip, y) = (square.center().x, square.center().y);
        let line = Stroke::new(1.3, color);
        p.line_segment([pos2(tip, y), pos2(tip + 7.0 * side, y)], line);
        for up in [-3.0, 3.0] {
            p.line_segment([pos2(tip, y), pos2(tip + 3.0 * side, y + up)], line);
        }
    }
}
