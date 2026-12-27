//! The Audio Track Mixer and the Audio Clip Mixer: a strip for every track with sound, with the
//! balance, the switches and the level of the track, or of the clip that is under the playhead
//! there. Where things are was measured (`docs/reference/pr/interaction/audio-track-mixer.md`,
//! `audio-clip-mixer.md`); how the faders are divided between their ends was not.

use bae_anim::Evaluator;
use bae_edit::query::TrackKind;
use std::collections::HashMap;

use bae_anim::Evaluator;
use bae_edit::query::TrackKind;
use bae_media::mix::{Held, Knob};
use bae_model::{PrimPath, Stage, Time, Value as Of};
use bae_ui::theme::{self, color as colors};
use bae_ui::{PanelContext, tr, widgets};
use bae_ui_panels::table::{Is, Part, Side, Step, Value};
use egui::{Align2, Color32, CursorIcon, Painter, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::json;

use crate::actions;
use crate::meters::Levels;
use crate::session::SharedEdit;
use crate::timecode::timecode;

const LEVEL: &str = "audio:level";
const PAN: &str = "audio:pan";
/// How far down the meters beside the faders go, in dB (not measured).
const METER: f32 = 60.0;
/// Below 0 dB a fader goes as levels do between keyframes ([`bae_edit::level`]).
const DECIBELS: f64 = 44.666;

/// What the strips are of, and where on them things are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Tracks,
    Clips,
}

impl Kind {
    fn wide(self) -> f32 {
        match self {
            Kind::Tracks => 95.0,
            Kind::Clips => 99.0,
        }
    }

    /// The highest level, and how far from the top of the fader 0 dB is.
    fn scale(self) -> (f64, f32) {
        match self {
            Kind::Tracks => (6.0, 0.293),
            Kind::Clips => (15.0, 0.249),
        }
    }

    /// How large the knob is.
    fn knob(self) -> f32 {
        match self {
            Kind::Tracks => 46.0,
            Kind::Clips => 20.0,
        }
    }

    /// How far down a level is, from nothing to 1.
    fn down(self, level: f64) -> f32 {
        let (most, zero) = self.scale();
        if level >= 0.0 {
            return zero * (1.0 - (level / most).min(1.0) as f32);
        }
        zero + (1.0 - zero) * (1.0 - 10_f64.powf(level / DECIBELS) as f32)
    }

    fn level(self, down: f32) -> f64 {
        let (most, zero) = self.scale();
        if down <= zero {
            return most * f64::from(1.0 - (down / zero).max(0.0));
        }
        let rest = 1.0 - f64::from((down - zero) / (1.0 - zero));
        if rest <= 0.01 {
            return f64::NEG_INFINITY;
        }
        DECIBELS * rest.log10()
    }
}

/// A knob or a fader that is held: whose it is, and what it says until it is let go.
struct Held {
    of: PrimPath,
    attr: &'static str,
    value: f64,
}

/// A knob or a fader that is held, from when it is pressed until it is let go. Whose it is stays
/// what it was then, though the playhead goes on to the next clip.
#[derive(Clone, Debug, PartialEq)]
struct Hand {
    /// The track whose strip it is on.
    strip: Option<PrimPath>,
    /// The track or the clip, and the time in it.
    of: (PrimPath, Time),
    attr: &'static str,
    /// `None`: it was not moved yet.
    value: Option<f64>,
}

impl Hand {
    /// What is written once it is let go.
    fn edit(&self) -> Option<serde_json::Value> {
        let (path, time) = &self.of;
        let value = Of::Float(self.value?);
        Some(json!({"path": path, "attr": self.attr, "time": time, "value": value}))
    }

    /// What is heard until then.
    fn held(&self) -> Option<Held> {
        let knob = match self.attr {
            LEVEL => Knob::Level,
            _ => Knob::Balance,
        };
        Some(Held {
            of: self.of.0.clone(),
            knob,
            value: self.value?,
        })
    }
}

pub(crate) struct Mixer {
    session: SharedEdit,
    kind: Kind,
    eval: Evaluator,
    held: Option<Held>,
    hand: Option<Hand>,
    /// How loud each track is, and the mix (`None`).
    levels: HashMap<Option<PrimPath>, Levels>,
}

/// A track with sound, as its strip shows it.
struct Strip {
    number: String,
    name: String,
    /// `None`: the mix, which cannot be changed yet.
    track: Option<PrimPath>,
    /// What has the level and the balance, and the time in it; nothing: no clip is there.
    of: Option<(PrimPath, Time)>,
    muted: bool,
    solo: bool,
}

fn said(level: f64) -> String {
    match level {
        f64::NEG_INFINITY => "-∞".to_owned(),
        level => format!("{:.1}", level + 0.0),
    }
}

impl Mixer {
    pub fn new(session: SharedEdit, kind: Kind) -> Self {
        Mixer {
            session,
            kind,
            eval: Evaluator::new(),
            held: None,
            hand: None,
            levels: HashMap::new(),
        }
    }

    fn strips(&self) -> Vec<Strip> {
        let session = self.session.lock();
        let Some(t) = session.timeline() else {
            return Vec::new();
        };
        let now = session.playhead();
        let own = t.tracks.iter().filter(|t| t.info.kind == TrackKind::Audio);
        let strip = |track: &bae_edit::Track| {
            let info = &track.info;
            let number = format!("A{}", info.number);
            let name = match info.name.is_empty() {
                true => format!("{} {}", tr("Audio"), info.number),
                false => info.name.clone(),
            };
            let of = match self.kind {
                Kind::Tracks => Some((info.path.clone(), now)),
                Kind::Clips => {
                    let clip = track.clips().iter().find(|c| c.place.contains(now));
                    clip.map(|c| (c.path.clone(), c.place.clip_time(now)))
                }
            };
            Strip {
                number,
                name,
                track: Some(info.path.clone()),
                of,
                muted: info.muted,
                solo: info.solo,
            }
        };
        let mut all: Vec<Strip> = own.map(strip).collect();
        if self.kind == Kind::Tracks {
            all.push(Strip {
                number: String::new(),
                name: tr("Mix").to_owned(),
                track: None,
                of: None,
                muted: false,
                solo: false,
            });
        }
        all
    }

    /// A level or a balance at its time.
    fn value(&mut self, stage: &Stage, (of, t): &(PrimPath, Time), attr: &'static str) -> f64 {
        let held = self.held.as_ref().filter(|h| h.of == *of && h.attr == attr);
        if let Some(held) = held {
            return held.value;
    /// Whose the knobs of a strip are: while one is held, what it was when it was pressed.
    fn of(&self, strip: &Strip) -> Option<(PrimPath, Time)> {
        let hand = self.hand.as_ref().filter(|h| h.strip == strip.track);
        hand.map(|h| h.of.clone()).or_else(|| strip.of.clone())
    }

    /// A level or a balance at its time.
    fn value(&mut self, stage: &Stage, (of, t): &(PrimPath, Time), attr: &'static str) -> f64 {
        let hand = self.hand.as_ref();
        let hand = hand.filter(|h| h.of.0 == *of && h.attr == attr);
        if let Some(value) = hand.and_then(|h| h.value) {
            return value;
        }
        if attr == LEVEL
            && let Some(level) = stage
                .prim(of)
                .and_then(|v| bae_media::mix::level_at(&v, attr, *t))
        {
            return level;
        }
        let value = self.eval.evaluate_attribute(stage, of, attr, *t).ok();
        value.and_then(|v| v.as_f64()).unwrap_or(0.0)
    }

    /// Follows the pointer: `to` is what is meant while it is held; written once it is let go.
    fn hold(
        &mut self,
        cx: &mut PanelContext<'_>,
        r: &egui::Response,
    /// Follows the pointer: `to` is what is meant while it is held, and heard at once; written
    /// once it is let go.
    fn hold(
        &mut self,
        r: &egui::Response,
        strip: &Strip,
        of: &(PrimPath, Time),
        attr: &'static str,
        to: Option<f64>,
    ) {
        if let Some(value) = to {
            self.held = Some(Held {
                of: of.0.clone(),
                attr,
                value,
            });
        }
        let done = r.drag_stopped() || bae_ui::clicks::double_clicked(r);
        if done && let Some(held) = self.held.take() {
            let value = Of::Float(held.value);
            let edit = json!({"path": held.of, "attr": attr, "time": of.1, "value": value});
        if self.hand.is_none() && (r.drag_started() || to.is_some()) {
            self.hand = Some(Hand {
                strip: strip.track.clone(),
                of: of.clone(),
                attr,
                value: None,
            });
        }
        let Some(hand) = self.hand.as_mut().filter(|h| h.attr == attr) else {
            return;
        };
        if to.is_some() {
            hand.value = to;
            if let Some(held) = hand.held() {
                self.session.lock().transport.hold(held);
            }
        }
    }

    /// Once no button is down any more (the strip may be out of sight by then).
    fn let_go(&mut self, cx: &PanelContext<'_>) {
        let Some(hand) = self.hand.take() else {
            return;
        };
        self.session.lock().transport.let_go();
        if let Some(edit) = hand.edit() {
            cx.invoke_with("attr.set_many", json!({ "edits": [edit] }));
        }
    }

    /// The balance: turned, or with two clicks back in the middle.
    fn knob(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, at: Pos2, strip: &Strip) {
        let wide = self.kind.knob();
        let rect = Rect::from_center_size(at, vec2(wide, wide));
        let id = ui.id().with((&strip.track, "pan"));
        let sense = match strip.of {
        let of = self.of(strip);
        let sense = match of {
            Some(_) => Sense::click_and_drag(),
            None => Sense::hover(),
        };
        let r = ui.interact(rect, id, sense);
        let mut pan = 0.0;
        if let Some(of) = &strip.of {
        if let Some(of) = &of {
            pan = self.value(cx.stage, of, PAN);
            let by = r.drag_delta();
            let to = match (bae_ui::clicks::double_clicked(&r), by.x - by.y) {
                (true, _) => Some(0.0),
                (_, 0.0) => None,
                (_, by) => Some((pan + f64::from(by)).clamp(-100.0, 100.0)),
            };
            pan = to.unwrap_or(pan);
            self.hold(cx, &r, of, PAN, to);
        }
        let (line, text) = match strip.of {
            self.hold(&r, strip, of, PAN, to);
        }
        let (line, text) = match of {
            Some(_) => (colors::ICON, colors::TEXT),
            None => (colors::TEXT_DISABLED, colors::TEXT_DISABLED),
        };
        let p = ui.painter();
        p.circle_stroke(at, wide / 2.0 - 1.0, Stroke::new(1.5, line));
        let turned = (pan / 100.0) as f32 * 0.75 * std::f32::consts::PI;
        let to = vec2(turned.sin(), -turned.cos()) * (wide / 2.0 - 3.0);
        p.line_segment([at + to * 0.35, at + to], Stroke::new(2.0, line));
        let below = rect.bottom() + 9.0;
        let small = theme::font(10.0);
        for (side, letter) in [(-1.0, "L"), (1.0, "R")] {
            let at = pos2(at.x + side * 15.0, below - 2.0);
            p.text(at, Align2::CENTER_CENTER, letter, small.clone(), line);
        }
        let value = pos2(at.x, below + 14.0);
        p.text(value, Align2::CENTER_CENTER, said(pan), small, text);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider, true, tr("Balance")));
    }

    /// Mute and Solo, and what is still to be made.
    fn switches(&self, ui: &Ui, cx: &mut PanelContext<'_>, at: Pos2, strip: &Strip) {
        let (mute, solo) = {
            let session = self.session.lock();
            (session.habits.colors.mute, session.habits.colors.solo)
        };
        let third = match self.kind {
            Kind::Tracks => ("R", "Enable Track for Recording"),
            Kind::Clips => ("◆", "Write Keyframes"),
        };
        for (i, (letter, title, on, color)) in [
            ("M", "Mute Track", Some(strip.muted), mute),
            ("S", "Solo Track", Some(strip.solo), solo),
            (third.0, third.1, None, colors::TEXT_DISABLED),
        ]
        .into_iter()
        .enumerate()
        {
            let cell =
                Rect::from_center_size(at + vec2(19.0 * (i as f32 - 1.0), 0.0), vec2(16.0, 16.0));
            let r = ui.interact(cell, ui.id().with((&strip.track, letter)), Sense::click());
            let on = on.filter(|_| strip.track.is_some());
            let p = ui.painter();
            if on == Some(true) {
                p.rect_filled(cell, 2.0, color);
            }
            let ink = match on {
                Some(true) => Color32::BLACK,
                Some(false) if r.hovered() => colors::TEXT_STRONG,
                Some(false) => colors::TEXT,
                None => colors::TEXT_DISABLED,
            };
            p.text(
                cell.center(),
                Align2::CENTER_CENTER,
                letter,
                theme::font(11.0),
                ink,
            );
            r.widget_info(|| {
                let kind = egui::WidgetType::Checkbox;
                egui::WidgetInfo::selected(kind, on.is_some(), on == Some(true), tr(title))
            });
            if let (Some(track), Some(on), true) = (&strip.track, on, r.clicked()) {
                let what = if letter == "M" { "muted" } else { "solo" };
                let mut params = json!({ "track": track });
                params[what] = json!(!on);
                cx.invoke_with("track.set", params);
            }
            let text = match on {
                Some(_) => tr(title).to_owned(),
                None => format!("{}: {}", tr(title), tr("Not made yet")),
            };
            r.on_hover_text(text);
        }
    }

    /// The level, beside the bars of a meter.
    fn fader(&mut self, ui: &Ui, cx: &mut PanelContext<'_>, along: Rect, strip: &Strip) {
    fn fader(&mut self, ui: &Ui, cx: &PanelContext<'_>, along: Rect, strip: &Strip) {
        let p = ui.painter();
        let handle = match self.kind {
            Kind::Tracks => vec2(12.67, 30.67),
            Kind::Clips => vec2(13.33, 30.67),
        };
        // (The handle's middle is where the level is.)
        let y = |down: f32| along.top() + down * along.height();
        let x = along.left() + handle.x / 2.0;
        let meter = Rect::from_min_max(pos2(along.left() + 19.0, along.top()), along.max);
        p.rect_filled(meter, 0.0, Color32::BLACK);
        let middle = meter.center().x;
        p.vline(middle, meter.y_range(), Stroke::new(1.0, colors::PANEL));
        p.vline(x, along.y_range(), Stroke::new(2.0, colors::SEPARATOR));
        ticks(p, self.kind, meter.right() + 3.0, &y);
        let below = pos2(x + 4.0, along.bottom() + 16.0);
        let Some(of) = &strip.of else {
        match self.levels.get(&strip.track) {
            Some(levels) => levels.beside(p, meter, METER),
            None => _ = p.rect_filled(meter, 0.0, Color32::BLACK),
        }
        p.vline(x, along.y_range(), Stroke::new(2.0, colors::SEPARATOR));
        ticks(p, self.kind, meter.right() + 3.0, &y);
        let below = pos2(x + 4.0, along.bottom() + 16.0);
        let Some(of) = &self.of(strip) else {
            return;
        };
        let mut level = self.value(cx.stage, of, LEVEL);
        let at = pos2(x, y(self.kind.down(level)));
        let grip = Rect::from_center_size(at, handle);
        let id = ui.id().with((&strip.track, "level"));
        let r = ui.interact(grip.expand(2.0), id, Sense::click_and_drag());
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        let by = r.drag_delta().y;
        let to = match (bae_ui::clicks::double_clicked(&r), by) {
            (true, _) => Some(0.0),
            (_, 0.0) => None,
            (_, by) => {
                let down = self.kind.down(level) + by / along.height().max(1.0);
                Some(self.kind.level(down.clamp(0.0, 1.0)))
            }
        };
        level = to.unwrap_or(level);
        self.hold(cx, &r, of, LEVEL, to);
        self.hold(&r, strip, of, LEVEL, to);
        let p = ui.painter();
        let color = match r.hovered() || r.dragged() {
            true => colors::TEXT_STRONG,
            false => colors::ICON,
        };
        p.rect_filled(grip, 2.0, color);
        p.hline(grip.x_range(), at.y, Stroke::new(1.5, Color32::BLACK));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider, true, tr("Volume")));
        p.text(
            below,
            Align2::CENTER_CENTER,
            said(level),
            theme::font(10.0),
            colors::TEXT,
        );
    }

    fn strip(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, area: Rect, strip: &Strip) {
        let middle = area.left() + 47.0;
        let top = area.top();
        let mut y = top;
        if self.kind == Kind::Tracks {
            for (down, title, now) in [
                (17.0, "Track Input", "No Input"),
                (40.0, "Track Output", "Mix"),
                (157.0, "Automation Mode", "Read"),
            ] {
                if strip.track.is_none() && down < 100.0 {
                    continue;
                }
                let place =
                    Rect::from_min_size(pos2(area.left() + 5.0, top + down), vec2(83.0, 20.0));
                let place = egui::UiBuilder::new()
                    .max_rect(place)
                    .id_salt((&strip.track, title));
                ui.scope_builder(place, |ui| {
                    ui.add_enabled_ui(false, |ui| {
                        let id = ui.id().with(title);
                        widgets::list_dropdown::<&str>(ui, id, tr(now), None, &[], 83.0, tr(title));
                    });
                });
            }
            if strip.track.is_some() {
                self.knob(ui, cx, pos2(middle, top + 90.0), strip);
            }
            self.switches(ui, cx, pos2(middle, top + 190.0), strip);
            y += 209.0;
        } else {
            self.knob(ui, cx, pos2(middle, top + 30.0), strip);
            self.switches(ui, cx, pos2(middle, top + 97.0), strip);
            y += 136.0;
        }
        let fader = Rect::from_min_max(
            pos2(middle - 21.0, y),
            pos2(middle + 21.0, (area.bottom() - 48.0).max(y + 60.0)),
        );
        self.fader(ui, cx, fader, strip);
        let p = ui.painter();
        let name = pos2(middle, area.bottom() - 12.0);
        let text = format!("{}  {}", strip.number, strip.name);
        let inside = p.with_clip_rect(area.shrink2(vec2(3.0, 0.0)).intersect(p.clip_rect()));
        inside.text(
            name,
            Align2::CENTER_CENTER,
            text.trim(),
            theme::font(11.0),
            colors::TEXT,
        );
        p.vline(
            area.right(),
            area.y_range(),
            Stroke::new(1.0, colors::SEPARATOR),
        );
    }
}

/// The numbers beside a fader.
fn ticks(p: &Painter, kind: Kind, x: f32, y: &dyn Fn(f32) -> f32) {
    let most = kind.scale().0;
    let all = [
        most,
        0.0,
        -6.0,
        -12.0,
        -18.0,
        -24.0,
        -36.0,
        f64::NEG_INFINITY,
    ];
    for level in all {
        let text = match level {
            f64::NEG_INFINITY => "-∞".to_owned(),
            level => format!("{level}"),
        };
        let at = pos2(x, y(kind.down(level)));
        p.text(
            at,
            Align2::LEFT_CENTER,
            text,
            theme::font(9.0),
            colors::TEXT_DIM,
        );
    }
}

impl Side for Mixer {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let session = self.session.lock();
        let there = session.timeline().is_some();
        match control.id {
            _ if !there => Is::Idle(None),
            "go_in" | "go_out" | "play_marked" => Is::Now(Value::On(false)),
            "play" => Is::Now(Value::On(session.plays().is_some())),
            "loop" | "loop_play" => Is::Now(Value::On(session.repeat)),
            "now" => {
                let rate = session.timeline().map(|t| t.sequence.frame_rate);
                let text = rate.map(|rate| timecode(rate, session.playhead()));
                Is::Now(Value::Text(text.unwrap_or_default()))
            }
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, _: Value, _: Step) {
        self.press(cx, control);
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        let (action, params) = match control.id {
            "go_in" => (actions::GO, json!({"to": "in"})),
            "go_out" => (actions::GO, json!({"to": "out"})),
            "play" => (actions::PLAY, json!({})),
            "play_marked" => (actions::PLAY_MARKED, json!({})),
            "loop" | "loop_play" => (actions::LOOP, json!({})),
            _ => return,
        };
        actions::run(
            &self.session,
            &bae_ui::Invocation::with_params(action, params),
            cx,
        );
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, _: &Part) -> bool {
        self.session.lock().sync(cx.stage);
        let all = self.strips();
        if all.is_empty() {
            return false;
        }
        let (now, gone) = ui.input(|i| (i.time, i.stable_dt.min(0.1)));
        let mut moves = self.session.lock().plays().is_some();
        for strip in &all {
            let session = self.session.lock();
            let peaks = session.transport.peaks_of(strip.track.as_ref());
            drop(session);
            let levels = self.levels.entry(strip.track.clone()).or_default();
            levels.follow(peaks, now, gone, false);
            moves |= levels.moves();
        }
        if moves {
            ui.ctx().request_repaint();
        }
        let wide = self.kind.wide();
        // (The row with the buttons is below.)
        let below = if self.kind == Kind::Tracks { 34.0 } else { 4.0 };
        let high = (ui.clip_rect().bottom() - ui.cursor().top() - below).max(300.0);
        egui::ScrollArea::horizontal().show(ui, |ui| {
            let size = vec2(wide * all.len() as f32, high - 12.0);
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            for (i, strip) in all.iter().enumerate() {
                let left = area.left() + wide * i as f32;
                let area = Rect::from_min_size(pos2(left, area.top()), vec2(wide, area.height()));
                self.strip(ui, cx, area, strip);
            }
        });
        if !ui.input(|i| i.pointer.any_down()) {
            self.let_go(cx);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The playhead goes from one clip into the next while a fader is held: it stays the first
    /// one's, at the time it was pressed.
    #[test]
    fn a_hand_stays_on_its_clip() {
        let path = |p: &str| PrimPath::new(p).unwrap();
        let mut mixer = Mixer::new(SharedEdit::default(), Kind::Clips);
        let strip = |clip: Option<(&str, f64)>| Strip {
            number: "A1".into(),
            name: "Audio 1".into(),
            track: Some(path("/cut/a1")),
            of: clip.map(|(c, t)| (path(c), Time::from_seconds(t))),
            muted: false,
            solo: false,
        };
        let first = strip(Some(("/cut/a1/first", 3.0)));
        mixer.hand = Some(Hand {
            strip: first.track.clone(),
            of: first.of.clone().unwrap(),
            attr: LEVEL,
            value: Some(-6.0),
        });
        let stage = Stage::new();
        for later in [strip(Some(("/cut/a1/second", 0.5))), strip(None)] {
            let of = mixer.of(&later).unwrap();
            assert_eq!(of, first.of.clone().unwrap());
            assert_eq!(mixer.value(&stage, &of, LEVEL), -6.0);
        }
        let hand = mixer.hand.clone().unwrap();
        let edit = hand.edit().unwrap();
        assert_eq!(edit["path"], json!(path("/cut/a1/first")));
        assert_eq!(edit["time"], json!(Time::from_seconds(3.0)));
        let held = hand.held().unwrap();
        assert_eq!((held.of, held.value), (path("/cut/a1/first"), -6.0));
        // Pressed and not moved, nothing is written.
        assert_eq!(
            Hand {
                value: None,
                ..hand
            }
            .edit(),
            None
        );
        assert!(mixer.of(&strip(None)).is_some());
        mixer.hand = None;
        assert!(mixer.of(&strip(None)).is_none());
    }

    #[test]
    fn a_fader_is_where_its_level_is() {
        for kind in [Kind::Tracks, Kind::Clips] {
            let (most, zero) = kind.scale();
            assert_eq!((kind.down(most), kind.down(0.0)), (0.0, zero));
            assert_eq!(kind.down(f64::NEG_INFINITY), 1.0);
            assert_eq!(kind.level(1.0), f64::NEG_INFINITY);
            for level in [most, 2.0, 0.0, -6.0, -30.0] {
                assert!(
                    (kind.level(kind.down(level)) - level).abs() < 0.01,
                    "{level}"
                );
            }
        }
    }
}
