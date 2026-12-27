//! What is below the picture of a monitor: the time, how large and how fine it is, a ruler with
//! a bar that zooms it, and the buttons. Where it all is was measured
//! (`docs/reference/pr/interaction`), in points from the edges.

use bae_edit::Timeline;
use bae_model::Time;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::color as colors;
use bae_ui::widgets::list_dropdown;
use bae_ui::{Invocation, PanelContext, tr};
use bae_ui_panels::rail::{Seen, rail};
use egui::{Align, Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::buttons::Buttons;
use crate::markers;
use crate::session::{Deck, EditSession};
use crate::timecode::{field, timecode};
use crate::windows::{self, State};

pub(super) const HEIGHT: f32 = 134.0;
/// The middle of each row, up from the lower edge.
const INFO: f32 = 107.0;
const RULER: f32 = 78.0;
const BAR: f32 = 50.0;
const BUTTONS: f32 = 26.0;
/// What the ruler leaves free on the left and on the right.
const LEFT: f32 = 22.0;
const RIGHT: f32 = 14.0;

/// Of the picture, in percent; 0: as large as fits.
const ZOOMS: [u32; 11] = [0, 10, 25, 50, 75, 100, 150, 200, 400, 800, 1600];
/// Every how many pixels one is drawn, and what that is called.
const STEPS: [(u32, &str); 5] = [
    (1, "Full"),
    (2, "1/2"),
    (4, "1/4"),
    (8, "1/8"),
    (16, "1/16"),
];

/// What `monitor.show` turns on and off: the safe areas, and what is written over the picture.
pub(super) const SAFE: u32 = 1;
pub(super) const OVERLAYS: u32 = 2;

pub(super) struct Below {
    zoom: usize,
    step: usize,
    /// [`SAFE`] and [`OVERLAYS`].
    shows: u32,
    /// The part of the time that the ruler shows.
    seen: Seen,
    marks: Option<markers::Dragged>,
    buttons: Buttons,
}

impl Below {
    /// `saved`: what [`Below::save`] gave.
    pub fn new(session: &EditSession, saved: Option<&Value>) -> Self {
        let buttons = saved.and_then(|s| s.get("buttons"));
        Below {
            zoom: 0,
            step: 0,
            shows: saved
                .and_then(|s| s.get("shows")?.as_u64())
                .unwrap_or_default() as u32,
            seen: (0.0, 1.0),
            marks: None,
            buttons: Buttons::new(session, buttons),
        }
    }

    pub fn save(&self) -> Value {
        json!({ "buttons": self.buttons.save(), "shows": self.shows })
    }

    pub fn zoom(&self) -> u32 {
        ZOOMS[self.zoom]
    }

    pub fn step(&self) -> u32 {
        STEPS[self.step].0
    }

    /// `monitor.zoom` and `monitor.step`: how large the picture is, how fine. How it is now where
    /// `to` is only asked for.
    pub fn is(&self, what: &str, to: u32) -> bool {
        match what {
            "monitor.zoom" => self.zoom() == to,
            "monitor.show" => self.shows & to != 0,
            _ => self.step() == to,
        }
    }

    pub fn set(&mut self, what: &str, to: u32) {
        match what {
            "monitor.zoom" => self.zoom = ZOOMS.iter().position(|z| *z == to).unwrap_or(0),
            "monitor.show" => self.shows ^= to,
            _ => self.step = STEPS.iter().position(|(s, _)| *s == to).unwrap_or(0),
        }
    }

    /// The button that was pressed.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        t: Option<&Timeline>,
        (area, late): (Rect, u32),
    ) -> Option<Invocation> {
        let row = |up: f32, high: f32| {
            let y = area.bottom() - up;
            Rect::from_x_y_ranges(area.x_range(), y - high / 2.0..=y + high / 2.0)
        };
        self.info(ui, session, t, row(INFO, 24.0), late);
        let along = |r: Rect| {
            r.with_min_x(area.left() + LEFT)
                .with_max_x(area.right() - RIGHT)
        };
        if let Some(t) = t {
            self.ruler(ui, cx, session, t, along(row(RULER, 18.0)));
            let id = ui.id().with("bar");
            if let Some(seen) = rail(ui, id, along(row(BAR, 13.0)), self.seen, 0.02) {
                self.seen = seen;
            }
        }
        self.buttons
            .ui(ui, session, along(row(BUTTONS, 26.0)), RIGHT)
    }

    /// The time, how large and how fine the picture is, how long the marked part is.
    fn info(
        &mut self,
        ui: &mut Ui,
        session: &mut EditSession,
        t: Option<&Timeline>,
        row: Rect,
        late: u32,
    ) {
        let y = row.center().y;
        let font = egui::FontId::proportional(13.0);
        let mut long = String::new();
        if let Some(t) = t {
            let rate = t.sequence.frame_rate;
            let place =
                Rect::from_x_y_ranges(row.left() + 30.0..=row.left() + 125.0, y - 10.0..=y + 10.0);
            let look = (font.clone(), colors::ACCENT);
            let now = (session.playhead(), t.sequence.start_timecode);
            let id = ui.id().with("now");
            if let Some(to) = field(ui, id, (place, Align::Min), look, rate, now) {
                session.go_to(to);
            }
            let marked = session.marked().map(|m| m.end - m.start);
            long = timecode(rate, marked.unwrap_or_default());
        }
        let zoom =
            Rect::from_x_y_ranges(row.left() + 129.0..=row.left() + 224.0, y - 12.0..=y + 12.0);
        let from = (row.right() - 239.0).max(zoom.right() + 10.0);
        let step = Rect::from_x_y_ranges(from..=from + 86.0, zoom.y_range());
        let names = ZOOMS.map(|z| match z {
            0 => tr("Fit").to_owned(),
            z => format!("{z}%"),
        });
        let mut dropdown = |place: Rect, name: &str, items: &[Option<String>], at: usize, label| {
            let at_place = egui::UiBuilder::new().max_rect(place);
            let shown = items[at].clone().unwrap_or_default();
            ui.scope_builder(at_place, |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(row));
                // (As high as the row, so that it is on one line with the times.)
                ui.spacing_mut().interact_size.y = place.height();
                let id = ui.id().with(name);
                list_dropdown(ui, id, &shown, Some(at), items, place.width(), tr(label))
            })
            .inner
            .unwrap_or(at)
        };
        self.zoom = dropdown(
            zoom,
            "zoom",
            &names.map(Some),
            self.zoom,
            "Select Zoom Level",
        );
        let names = STEPS.map(|(_, name)| Some(tr(name).to_owned()));
        self.step = dropdown(step, "step", &names, self.step, "Playback Resolution");

        // Only where they do not lie over the others.
        let end = row.right() - 35.0;
        if end - 80.0 > step.right() + 24.0 {
            let p = ui.painter();
            let wrench = Rect::from_center_size(pos2(row.right() - 131.0, y), vec2(16.0, 16.0));
            icons::paint(p, wrench, Icon::Settings, colors::TEXT_DISABLED);
            let r = ui.interact(wrench, ui.id().with("settings"), Sense::hover());
            r.on_hover_text(format!("{}: {}", tr("Settings"), tr("Not made yet")));
            let right = pos2(end, y);
            p.text(right, Align2::RIGHT_CENTER, long, font, colors::TEXT_DIM);
            // Pictures came too late and were left out.
            if late > 0 {
                let at = pos2(step.left() - 14.0, y);
                let light = Rect::from_center_size(at, vec2(12.0, 12.0));
                p.circle_filled(at, 4.0, Color32::from_rgb(0xe8, 0xb0, 0x30));
                ui.interact(light, ui.id().with("late"), Sense::hover())
                    .on_hover_text(format!("{}: {late}", tr("Dropped Frames")));
            }
        }
        let room = zoom.right() + 10.0..step.left() - 34.0;
        let middle = row.center().x;
        if session.deck == Deck::Source && t.is_some() && room.contains(&(middle - 30.0)) {
            for (off, video) in [(-22.0, true), (10.0, false)] {
                let at = Rect::from_center_size(pos2(middle + off, y), vec2(18.0, 18.0));
                part(ui, session, at, video);
            }
        }
    }

    /// The time: the marked part, and the playhead, which follows the pointer.
    fn ruler(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        t: &Timeline,
        row: Rect,
    ) {
        let long = t.duration().as_seconds().max(1e-9);
        let (from, to) = self.seen;
        let wide = (to - from).max(1e-6);
        let x = |time: Time| {
            let part = (time.as_seconds() / long) as f32;
            row.left() + row.width() * (part - from) / wide
        };
        let r = ui.interact(row, ui.id().with("ruler"), Sense::click_and_drag());
        let menu = match session.deck {
            Deck::Program => "program_ruler",
            Deck::Source => "source_ruler",
        };
        let state = |_: &str, _: &serde_json::Value| State::default();
        let shown = egui::Popup::context_menu(&r)
            .show(|ui| windows::menu(ui, cx, (session.habits, menu), &state));
        if let Some(done) = shown.and_then(|r| r.inner) {
            cx.invoke_with(&done.id, done.params);
        }
        if let Some(at) = r
            .interact_pointer_pos()
            .filter(|_| r.is_pointer_button_down_on())
        {
            let part = from + wide * ((at.x - row.left()) / row.width()).clamp(0.0, 1.0);
            let last = t.duration() - t.sequence.frame_rate.frame_duration();
            session.go_to(Time::from_seconds(f64::from(part) * long).min(last));
        }
        let p = ui.painter_at(row.expand2(vec2(7.0, 0.0)));
        if session.marks() != (None, None)
            && let Some(m) = session.marked()
        {
            let marked = Rect::from_x_y_ranges(x(m.start)..=x(m.end), row.y_range());
            p.rect_filled(marked.shrink2(vec2(0.0, 3.0)), 0.0, colors::BUTTON_ON);
        }
        // About every ten points a line, every tenth of them long.
        let rate = t.sequence.frame_rate;
        let frame = rate.frame_duration().as_seconds() / long * f64::from(row.width() / wide);
        let steps = [
            1_i64, 2, 5, 10, 25, 50, 125, 250, 500, 1500, 3000, 7500, 15_000, 45_000,
        ];
        let every = steps.into_iter().find(|n| *n as f64 * frame >= 8.0);
        let every = every.unwrap_or(90_000);
        let first = (f64::from(from) * long * rate.as_f64()) as i64 / every;
        let line = Stroke::new(1.0, colors::TEXT_DISABLED);
        for n in first.. {
            let at = x(rate.frame_to_time(n * every));
            if at > row.right() || n - first > 4000 {
                break;
            }
            let high = if n % 10 == 0 { 7.0 } else { 3.0 };
            if at >= row.left() {
                p.vline(at, row.bottom() - high..=row.bottom(), line);
            }
        }
        let at = x(session.playhead());
        if (row.left() - 1.0..=row.right() + 1.0).contains(&at) {
            let head = vec![
                pos2(at - 5.5, row.top() + 2.0),
                pos2(at + 5.5, row.top() + 2.0),
                pos2(at + 5.5, row.bottom() - 7.0),
                pos2(at, row.bottom() - 2.0),
                pos2(at - 5.5, row.bottom() - 7.0),
            ];
            let head = egui::Shape::convex_polygon(head, colors::PLAYHEAD, Stroke::NONE);
            p.add(head);
        }
        let own = markers::Ruler {
            area: row,
            bottom: row.bottom() - 7.0,
            x: &x,
            long: &|points| {
                Time::from_seconds(f64::from(points * wide / row.width().max(1.0)) * long)
            },
        };
        markers::on_ruler(ui, cx, session, &own, &mut self.marks);
    }
}

/// Only the picture or only the sound of what the source monitor shows, to be dragged.
#[derive(Clone, Debug)]
pub(crate) struct PartDrag {
    pub item: bae_model::PrimPath,
    pub video: bool,
}

fn part(ui: &Ui, session: &EditSession, at: Rect, video: bool) {
    let Some(item) = session.active.clone() else {
        return;
    };
    let title = match video {
        true => "Drag Video Only",
        false => "Drag Audio Only",
    };
    let r = ui.interact(at, ui.id().with(title), Sense::drag());
    let color = match r.hovered() {
        true => colors::TEXT_STRONG,
        false => colors::ICON,
    };
    let p = ui.painter();
    let c = at.center();
    if video {
        icons::paint(p, at.shrink(1.0), Icon::FilmStrip, color);
    } else {
        for (i, high) in [2.0, 6.0, 9.0, 4.0, 7.0, 2.0].into_iter().enumerate() {
            let x = c.x - 6.5 + 2.6 * i as f32;
            let y = c.y - high / 2.0..=c.y + high / 2.0;
            p.vline(x, y, Stroke::new(1.4, color));
        }
    }
    bae_ui::drag::source(
        &r,
        || bae_ui::drag::Ghost::of(&r, 1),
        || PartDrag { item, video },
    );
    r.on_hover_text(tr(title));
}
