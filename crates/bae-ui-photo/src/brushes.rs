//! How the brush and the eraser are set: the option bar, the settings window, the keys, and the
//! ring that shows how large they are.

use std::time::{Duration, Instant};

use bae_photo::blend::Mode;
use bae_photo::brush::{Brush, MAX_SIZE, Tip};
use bae_ui::PanelContext;
use bae_ui::i18n::tr;
use bae_ui_panels::table::{self, Is, Part, Side, Step, Value};
use egui::{Color32, Painter, Pos2, Sense, Stroke, Ui, vec2};
use serde_json::json;

use crate::state::SharedPhoto;
use crate::windows;

pub const BRUSH: &str = "brush";
pub const ERASER: &str = "eraser";
/// Actions of keys: `{"by": 1}` larger or harder, -1 the other way; `{"digit": 0–9, "flow": …}`.
pub const SIZE: &str = "photo.brush_size";
pub const HARDNESS: &str = "photo.brush_hardness";
pub const DIGIT: &str = "photo.opacity_digit";
/// What opens from the option bar.
pub const PICKER: &str = "ps.brush_picker";
/// The panel.
pub const SETTINGS: &str = "ps.brush_settings";

/// How a tool that paints is set. Each has its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub brush: Brush,
    /// Percent.
    pub opacity: f64,
    /// `clear`: what is painted over is gone.
    pub mode: String,
}

impl Default for Set {
    fn default() -> Self {
        Set {
            brush: Brush::default(),
            opacity: 100.0,
            mode: "normal".to_owned(),
        }
    }
}

/// The tool that is meant, if it paints.
pub fn paints(tool: &str) -> Option<&'static str> {
    [BRUSH, ERASER].into_iter().find(|t| *t == tool)
}

impl Set {
    fn value(&self, of: &str) -> Option<Value> {
        let brush = &self.brush;
        Some(match of {
            "size" => Value::Number(brush.size),
            "hardness" => Value::Number(brush.hardness),
            "spacing" => Value::Number(brush.spacing),
            "flow" => Value::Number(brush.flow),
            "roundness" => Value::Number(brush.roundness),
            "angle" => Value::Number(brush.angle),
            "opacity" => Value::Number(self.opacity),
            "size_pressure" => Value::On(brush.pressure_size),
            "opacity_pressure" => Value::On(brush.pressure_opacity),
            "mode" => Value::Text(self.mode.clone()),
            _ => return None,
        })
    }

    /// `false`: it cannot be that yet.
    fn put(&mut self, of: &str, value: &Value) -> bool {
        let brush = &mut self.brush;
        match (of, value) {
            ("size", Value::Number(v)) => brush.size = v.clamp(1.0, MAX_SIZE),
            ("hardness", Value::Number(v)) => brush.hardness = v.clamp(0.0, 100.0),
            ("spacing", Value::Number(v)) => brush.spacing = v.clamp(1.0, 1000.0),
            ("flow", Value::Number(v)) => brush.flow = v.clamp(1.0, 100.0),
            ("roundness", Value::Number(v)) => brush.roundness = v.clamp(1.0, 100.0),
            ("angle", Value::Number(v)) => brush.angle = *v,
            ("opacity", Value::Number(v)) => self.opacity = v.clamp(1.0, 100.0),
            ("size_pressure", Value::On(v)) => brush.pressure_size = *v,
            ("opacity_pressure", Value::On(v)) => brush.pressure_opacity = *v,
            ("mode", Value::Text(mode)) => {
                let there = Mode::parse(mode).is_some_and(|m| m != Mode::Dissolve);
                if !there && mode != "clear" {
                    return false;
                }
                self.mode.clone_from(mode);
            }
            _ => return false,
        }
        true
    }
}

/// The controls about the tool in use, wherever they are.
pub struct Settings(pub SharedPhoto);

impl Settings {
    fn now(&self) -> Option<(&'static str, Set)> {
        let state = self.0.lock();
        let tool = paints(state.tool)?;
        Some((tool, state.set_of(tool)))
    }
}

impl Side for Settings {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let Some((tool, set)) = self.now() else {
            return Is::NotDone;
        };
        // (The eraser's are kinds of tips.)
        if tool == ERASER && control.id == "mode" {
            return Is::NotDone;
        }
        set.value(control.id).map_or(Is::NotDone, Is::Now)
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Value, _: Step) {
        let Some((tool, mut set)) = self.now() else {
            return;
        };
        match set.put(control.id, &value) {
            true => _ = self.0.lock().sets.insert(tool, set),
            false => cx.notice(tr("Not done yet")),
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, control: &Part) -> bool {
        let (Some((_, set)), "tip") = (self.now(), control.id) else {
            return false;
        };
        let size = vec2(ui.available_width().min(56.0), 22.0);
        let (at, button) = ui.allocate_exact_size(size, Sense::click());
        let name = tr("Brush Preset Picker");
        let button = bae_ui::Accessible::labeled(button, egui::WidgetType::Button, name);
        let ink = match button.hovered() {
            true => bae_ui::theme::color::TEXT_STRONG,
            false => bae_ui::theme::color::TEXT,
        };
        let p = ui.painter().with_clip_rect(at);
        let middle = egui::pos2(at.left() + 12.0, at.center().y);
        dot(&p, middle, &set.brush, 8.0, ink);
        let text = format!("{:.0}", set.brush.size);
        let font = bae_ui::theme::small();
        let right = egui::pos2(at.right() - 4.0, at.center().y);
        p.text(right, egui::Align2::RIGHT_CENTER, text, font, ink);
        let popup = egui::Popup::menu(&button);
        let popup = popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        popup.show(|ui| {
            ui.set_width(260.0);
            if let Some(window) = windows::tables().get(PICKER) {
                table::show(ui, cx, window, self);
            }
        });
        button.on_hover_text(name);
        true
    }
}

/// The tip, no larger than `most`.
fn dot(p: &Painter, at: Pos2, brush: &Brush, most: f32, ink: Color32) {
    let tip = Tip::of(brush);
    let radius = (brush.size as f32 / 2.0).clamp(1.0, most);
    for n in 0..8 {
        // (From the outside in: each lies on those before.)
        let part = 1.0 - n as f32 / 8.0;
        let r = tip.core + (1.0 - tip.core) * part;
        let left = match tip.fade > 0.0 && r > tip.core {
            true => 10f32.powf(-((r - tip.core) / tip.fade).powi(2)),
            false => 1.0,
        };
        p.circle_filled(at, radius * r, ink.gamma_multiply(left.max(0.12)));
    }
}

/// The next size that `[` and `]` come to: between 100 and 200 they are 25 apart
/// (PS-BRUSHTOOL-001, 002). The others were not measured.
fn next(size: f64, up: bool) -> f64 {
    let at = |edge: f64| match up {
        true => size < edge,
        false => size <= edge,
    };
    let step = match size {
        _ if at(10.0) => 1.0,
        _ if at(100.0) => 10.0,
        _ if at(200.0) => 25.0,
        _ if at(300.0) => 50.0,
        _ => 100.0,
    };
    let to = if up { size + step } else { size - step };
    to.clamp(1.0, MAX_SIZE)
}

/// Two digits this soon after each other are one number (PS-BRUSHTOOL-009; how long it may take
/// was not measured).
const TWO: Duration = Duration::from_millis(600);

/// 1 is 10 %, 0 is 100 %; 2 and 7 are 27 %, 0 and 0 are 100 % again (PS-BRUSHTOOL-005 to 009).
fn percent(before: Option<(u8, Instant)>, digit: u8, now: Instant) -> f64 {
    match before {
        Some((first, at)) if now.duration_since(at) < TWO => {
            let both = f64::from(first) * 10.0 + f64::from(digit);
            if both == 0.0 { 100.0 } else { both }
        }
        _ if digit == 0 => 100.0,
        _ => f64::from(digit) * 10.0,
    }
}

/// A key. `false`: it is about something else.
pub fn key(state: &SharedPhoto, action: &bae_ui::Invocation, cx: &mut PanelContext<'_>) -> bool {
    let number = |of: &str| action.params.get(of).and_then(serde_json::Value::as_f64);
    let mut state = state.lock();
    let tool = paints(state.tool);
    let mut set = tool.map(|tool| state.set_of(tool)).unwrap_or_default();
    match action.id.as_str() {
        SIZE => set.brush.size = next(set.brush.size, number("by") > Some(0.0)),
        HARDNESS => {
            let to = set.brush.hardness + number("by").unwrap_or_default() * 25.0;
            set.brush.hardness = to.clamp(0.0, 100.0);
        }
        DIGIT => {
            let digit = number("digit").unwrap_or_default() as u8;
            let flow = action.params.get("flow").is_some();
            let now = Instant::now();
            let before = state.digit.replace((digit, now));
            // (The third is a first one again.)
            if before.is_some_and(|(_, at)| now.duration_since(at) < TWO) {
                state.digit = None;
            }
            let percent = percent(before, digit, now);
            match (tool, flow) {
                (None, false) => {
                    let layers = state.layers(cx.stage);
                    let to = json!({"layers": layers, "opacity": percent});
                    cx.invoke_with("photo.update_layers", to);
                }
                (None, true) => {}
                (Some(_), false) => set.opacity = percent.max(1.0),
                (Some(_), true) => set.brush.flow = percent.max(1.0),
            }
        }
        _ => return false,
    }
    if let Some(tool) = tool {
        state.sets.insert(tool, set);
    }
    true
}

/// Where half of the ink is left, around the pointer (Photoshop's Normal Brush Tip). `zoom`:
/// points of the screen to a pixel; `turned`: degrees.
pub fn ring(p: &Painter, at: Pos2, brush: &Brush, zoom: f64, turned: f64) {
    let tip = Tip::of(brush);
    let half = tip.core + tip.fade * 0.5487;
    let radius = (brush.size / 2.0 * zoom) as f32 * half;
    let (dark, light) = (
        Color32::from_black_alpha(200),
        Color32::from_white_alpha(200),
    );
    if radius < 2.0 {
        for (by, color) in [(1.0, light), (0.0, dark)] {
            for along in [vec2(5.0, 0.0), vec2(0.0, 5.0)] {
                let off = vec2(by, by);
                p.line_segment(
                    [at - along + off, at + along + off],
                    Stroke::new(1.0, color),
                );
            }
        }
        return;
    }
    let angle = (turned - brush.angle).to_radians() as f32;
    let (sin, cos) = angle.sin_cos();
    let count = ((radius * 0.8) as usize).clamp(24, 256);
    let around = |radius: f32| -> Vec<Pos2> {
        let all = (0..count).map(|n| {
            let (y, x) = (n as f32 / count as f32 * std::f32::consts::TAU).sin_cos();
            let (x, y) = (x * radius, y * radius * tip.roundness);
            at + vec2(x * cos - y * sin, x * sin + y * cos)
        });
        all.collect()
    };
    p.add(egui::Shape::closed_line(
        around(radius + 0.5),
        Stroke::new(1.0, light),
    ));
    p.add(egui::Shape::closed_line(
        around(radius - 0.5),
        Stroke::new(1.0, dark),
    ));
}

pub const ZH: &[(&str, &str)] = &[
    ("Brush Preset Picker", "画笔预设选取器"),
    ("Brush Tool", "画笔工具"),
    ("Eraser Tool", "橡皮擦工具"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_do_what_photoshop_does() {
        assert_eq!([next(100.0, true), next(125.0, false)], [125.0, 100.0]);
        assert_eq!([next(1.0, false), next(4990.0, true)], [1.0, 5000.0]);
        let now = Instant::now();
        let soon = now + Duration::from_millis(82);
        let first = |digit| Some((digit, now));
        assert_eq!(
            [1, 0, 3].map(|d| percent(None, d, now)),
            [10.0, 100.0, 30.0]
        );
        assert_eq!(percent(first(2), 7, soon), 27.0);
        assert_eq!(percent(first(0), 0, soon), 100.0);
        assert_eq!(percent(first(2), 7, now + TWO), 70.0);
    }
}
