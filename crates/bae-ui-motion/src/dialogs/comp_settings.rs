//! Composition Settings: AE's New Composition (Cmd/Ctrl+N) and Composition
//! Settings (Cmd/Ctrl+K) dialog, with the Basic, Advanced and 3D Renderer tabs.
//!
//! New: OK runs `comp.create` with every setting and opens the comp; the
//! settings are remembered for the next new comp (AE). Edit: OK runs one
//! `comp.set_settings` with the settings that changed (one undo step; resizing
//! moves layers with the Advanced tab's anchor). While Preview is checked the
//! project shows the values as they are edited ([`super::live`]).

use std::ops::RangeInclusive;

use bae_model::{PrimPath, Stage, Time};
use bae_motion::ResizeAnchor;
use bae_motion::query::{self, CompInfo};
use bae_ui::Accessible as _;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::dialog::{self, Outcome};
use bae_ui::theme::color;
use bae_ui::widgets::{HotNumber, menu_dropdown};
use bae_ui::{PanelContext, tr};
use egui::{Id, Sense, Ui, vec2};
use serde_json::json;

use super::SharedDialogs;
use super::fields::{self, PIXEL_ASPECTS};
use super::live::{Commands, LivePreview};
use crate::session::{Pending, SharedSession};

/// A composition preset: English name, width, height, pixel aspect, fps.
type Preset = (&'static str, u32, u32, f64, f64);

/// AE 26's composition presets, in menu order (`None`: separator).
const PRESETS: &[Option<Preset>] = &[
    Some(("HD", 1920, 1080, 1.0, 24.0)),
    Some(("HD", 1920, 1080, 1.0, 25.0)),
    Some(("HD", 1920, 1080, 1.0, 29.97)),
    None,
    Some(("UHD (4K)", 3840, 2160, 1.0, 23.976)),
    Some(("UHD (4K)", 3840, 2160, 1.0, 25.0)),
    Some(("UHD (4K)", 3840, 2160, 1.0, 29.97)),
    Some(("UHD (8K)", 7680, 4320, 1.0, 23.976)),
    None,
    Some(("Social Media Portrait HD", 1080, 1920, 1.0, 30.0)),
    Some(("Social Media Landscape HD", 1920, 1080, 1.0, 30.0)),
    Some(("Social Media Portrait", 720, 1280, 1.0, 30.0)),
    Some(("Social Media Landscape", 1280, 720, 1.0, 30.0)),
    Some(("Social Media Square", 1080, 1080, 1.0, 30.0)),
    None,
    Some(("HDV/HDTV", 1280, 720, 1.0, 25.0)),
    Some(("HDV/HDTV", 1280, 720, 1.0, 29.97)),
    Some(("HDV", 1440, 1080, 4.0 / 3.0, 25.0)),
    Some(("HDV", 1440, 1080, 4.0 / 3.0, 29.97)),
    Some(("DVCPRO HD", 960, 720, 4.0 / 3.0, 23.976)),
    Some(("DVCPRO HD", 960, 720, 4.0 / 3.0, 25.0)),
    Some(("DVCPRO HD", 960, 720, 4.0 / 3.0, 29.97)),
    Some(("DVCPRO HD", 1440, 1080, 4.0 / 3.0, 25.0)),
    Some(("DVCPRO HD", 1280, 1080, 1.5, 29.97)),
    None,
    Some(("Cineon Half", 1828, 1332, 1.0, 24.0)),
    Some(("Cineon Full", 3656, 2664, 1.0, 24.0)),
    Some(("Film (2K)", 2048, 1556, 1.0, 24.0)),
    Some(("Film (4K)", 4096, 3112, 1.0, 24.0)),
];

/// The frame rate menu.
const FRAME_RATES: &[f64] = &[
    8.0, 12.0, 15.0, 23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0, 120.0,
];

/// Resolution menu: English name and pixel step (`0`: Custom).
const RESOLUTIONS: &[(&str, u32)] = &[
    ("Full", 1),
    ("Half", 2),
    ("Third", 3),
    ("Quarter", 4),
    ("Custom...", 0),
];

/// 3D renderers: English name and model token.
const RENDERERS: &[(&str, &str)] = &[
    ("Classic 3D", "classic_3d"),
    ("Advanced 3D", "advanced_3d"),
    ("Cinema 4D", "cinema_4d"),
];

/// The 3×3 anchor grid, row by row.
const ANCHORS: [ResizeAnchor; 9] = [
    ResizeAnchor::TopLeft,
    ResizeAnchor::Top,
    ResizeAnchor::TopRight,
    ResizeAnchor::Left,
    ResizeAnchor::Center,
    ResizeAnchor::Right,
    ResizeAnchor::BottomLeft,
    ResizeAnchor::Bottom,
    ResizeAnchor::BottomRight,
];

/// Maximum comp duration and start timecode magnitude (AE: 3 hours / 24 hours).
const MAX_DURATION_S: f64 = 3.0 * 3600.0;
const MAX_START_S: f64 = 24.0 * 3600.0;

/// The settings the dialog edits.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Values {
    pub width: u32,
    pub height: u32,
    pub pixel_aspect: f64,
    pub fps: f64,
    pub drop_frame: bool,
    pub resolution: [u32; 2],
    pub start: Time,
    pub duration: Time,
    pub bg: [f64; 4],
    pub shutter_angle: f64,
    pub shutter_phase: f64,
    pub samples: i64,
    pub adaptive_limit: i64,
    pub preserve_frame_rate: bool,
    pub preserve_resolution: bool,
    pub renderer: String,
}

impl Default for Values {
    /// AE's defaults for a new comp.
    fn default() -> Self {
        Values {
            width: 1920,
            height: 1080,
            pixel_aspect: 1.0,
            fps: 30.0,
            drop_frame: false,
            resolution: [1, 1],
            start: Time::ZERO,
            duration: Time::from_seconds(10.0),
            bg: [0.0, 0.0, 0.0, 1.0],
            shutter_angle: 180.0,
            shutter_phase: 0.0,
            samples: 16,
            adaptive_limit: 128,
            preserve_frame_rate: false,
            preserve_resolution: false,
            renderer: "classic_3d".into(),
        }
    }
}

impl Values {
    fn of(stage: &Stage, info: &CompInfo) -> Self {
        let view = stage.prim(&info.path);
        let get = |a: &str| view.as_ref().and_then(|v| query::static_value(v, a));
        let num = |a: &str, d: f64| get(a).and_then(|v| v.as_f64()).unwrap_or(d);
        let flag = |a: &str, d: bool| get(a).and_then(|v| v.as_bool()).unwrap_or(d);
        let resolution = match get("resolution") {
            Some(bae_model::Value::Vec2([h, v])) => [h.max(1.0) as u32, v.max(1.0) as u32],
            _ => [1, 1],
        };
        let renderer = match get("renderer") {
            Some(bae_model::Value::Enum(r)) => r,
            _ => "classic_3d".into(),
        };
        Values {
            width: info.width,
            height: info.height,
            pixel_aspect: info.pixel_aspect,
            fps: info.frame_rate.as_f64(),
            drop_frame: flag("drop_frame", false),
            resolution,
            start: info.display_start,
            duration: info.duration,
            bg: info.bg_color,
            shutter_angle: num("shutter_angle", 180.0),
            shutter_phase: num("shutter_phase", -90.0),
            samples: num("motion_blur_samples", 16.0) as i64,
            adaptive_limit: num("motion_blur_adaptive_limit", 128.0) as i64,
            preserve_frame_rate: flag("preserve_frame_rate", false),
            preserve_resolution: flag("preserve_resolution", false),
            renderer,
        }
    }

    /// The settings as `comp.create` / `comp.set_settings` parameters.
    fn params(&self) -> serde_json::Value {
        json!({
            "width": self.width,
            "height": self.height,
            "pixel_aspect": self.pixel_aspect,
            "fps": self.fps,
            "drop_frame": self.drop_frame,
            "resolution": self.resolution,
            "start_timecode": self.start,
            "duration": self.duration,
            "bg_color": self.bg,
            "shutter_angle": self.shutter_angle,
            "shutter_phase": self.shutter_phase,
            "samples_per_frame": self.samples,
            "adaptive_sample_limit": self.adaptive_limit,
            "preserve_frame_rate": self.preserve_frame_rate,
            "preserve_resolution": self.preserve_resolution,
            "renderer": self.renderer,
        })
    }

    /// Index into [`PRESETS`] of the preset these values match.
    fn preset(&self) -> Option<usize> {
        PRESETS.iter().position(|p| {
            p.is_some_and(|(_, w, h, par, fps)| {
                w == self.width
                    && h == self.height
                    && (par - self.pixel_aspect).abs() < 1e-3
                    && (fps - self.fps).abs() < 1e-3
            })
        })
    }

    /// Change the frame rate; drop-frame timecode only exists at 29.97 and
    /// 59.94 fps, so other rates switch it off (AE locks Non-Drop Frame).
    fn set_fps(&mut self, fps: f64) {
        self.fps = fps;
        if !bae_ui::widgets::supports_drop_frame(fps) {
            self.drop_frame = false;
        }
    }

    fn frames(&self, t: Time) -> i64 {
        (t.as_seconds() * self.fps).round() as i64
    }

    fn time(&self, frames: i64) -> Time {
        Time::from_seconds(frames as f64 / self.fps)
    }
}

/// What New Composition starts from: the last comp created with the dialog
/// (kept across runs, like AE).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CompSettingsMemory {
    pub values: Option<Values>,
    pub lock_aspect: bool,
    /// Presets saved with Save Custom Preset, in the order saved.
    pub presets: Vec<UserPreset>,
}

/// A preset saved with Save Custom Preset (AE keeps them in its preferences).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct UserPreset {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub pixel_aspect: f64,
    pub fps: f64,
}

impl Default for UserPreset {
    fn default() -> Self {
        UserPreset {
            name: String::new(),
            width: 1920,
            height: 1080,
            pixel_aspect: 1.0,
            fps: 30.0,
        }
    }
}

impl UserPreset {
    fn matches(&self, v: &Values) -> bool {
        self.width == v.width
            && self.height == v.height
            && (self.pixel_aspect - v.pixel_aspect).abs() < 1e-3
            && (self.fps - v.fps).abs() < 1e-3
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Target {
    New {
        folder: Option<PrimPath>,
    },
    Edit {
        comp: PrimPath,
        initial: Box<Values>,
        name: String,
    },
}

/// The open Composition Settings dialog.
#[derive(Clone, Debug)]
pub struct CompSettings {
    target: Target,
    pub name: String,
    pub values: Values,
    pub tab: usize,
    pub lock_aspect: bool,
    /// Width / height when the lock was turned on.
    aspect: f64,
    pub anchor: ResizeAnchor,
    fps_text: Option<String>,
    preview: bool,
    /// The name field got its initial focus (AE opens with the name selected).
    name_focused: bool,
    /// Saved custom presets (written to the dialog memory when they change).
    presets: Vec<UserPreset>,
    presets_changed: bool,
    /// The open Choose Name dialog of Save Custom Preset: the typed name and
    /// whether its field got the initial focus.
    naming: Option<(String, bool)>,
    /// The open Custom Resolution dialog: horizontal and vertical steps.
    custom_resolution: Option<[f64; 2]>,
    /// OK was pressed with a frame rate above [`CONFIRM_FPS_ABOVE`]: the
    /// question is open.
    fps_question: bool,
    /// The user chose to use such a rate: this dialog does not ask again.
    fps_confirmed: bool,
    live: LivePreview,
}

/// Above this frame rate OK asks once before using it: previews and renders
/// get much slower and take more memory (the composition allows up to 999,
/// [`bae_motion::comp::FRAME_RATE_RANGE`]). Scripts, agents and `.aep` files
/// set any rate in that range without asking.
const CONFIRM_FPS_ABOVE: f64 = 240.0;

impl CompSettings {
    /// New Composition: the next "Comp N" with the remembered settings.
    pub(crate) fn new_comp(
        stage: &Stage,
        session: &SharedSession,
        memory: &CompSettingsMemory,
        folder: Option<PrimPath>,
    ) -> Self {
        let values = memory.values.clone().unwrap_or_default();
        let aspect = f64::from(values.width) / f64::from(values.height);
        CompSettings {
            name: next_comp_name(stage, session, folder.as_ref()),
            target: Target::New { folder },
            values,
            tab: 0,
            lock_aspect: memory.lock_aspect,
            aspect,
            anchor: ResizeAnchor::Center,
            fps_text: None,
            preview: false,
            name_focused: false,
            presets: memory.presets.clone(),
            presets_changed: false,
            naming: None,
            custom_resolution: None,
            fps_question: false,
            fps_confirmed: false,
            live: LivePreview::default(),
        }
    }

    /// Composition Settings of an existing comp.
    pub(crate) fn edit(
        stage: &Stage,
        comp: &PrimPath,
        memory: &CompSettingsMemory,
    ) -> Option<Self> {
        let info = query::comp_info(stage, comp)?;
        let values = Values::of(stage, &info);
        let aspect = f64::from(values.width) / f64::from(values.height);
        Some(CompSettings {
            name: info.name.clone(),
            target: Target::Edit {
                comp: comp.clone(),
                initial: Box::new(values.clone()),
                name: info.name,
            },
            values,
            tab: 0,
            lock_aspect: false,
            aspect,
            anchor: ResizeAnchor::Center,
            fps_text: None,
            preview: true,
            name_focused: false,
            presets: memory.presets.clone(),
            presets_changed: false,
            naming: None,
            custom_resolution: None,
            fps_question: false,
            fps_confirmed: false,
            live: LivePreview::default(),
        })
    }

    #[cfg(test)]
    pub(crate) fn set_preview(&mut self, on: bool) {
        self.preview = on;
    }

    pub fn is_new(&self) -> bool {
        matches!(self.target, Target::New { .. })
    }

    /// OK asks before using a frame rate above [`CONFIRM_FPS_ABOVE`]: once in
    /// this dialog, and not for a composition that already had this rate.
    fn asks_for_frame_rate(&self) -> bool {
        let fps = self.values.fps;
        let unchanged = match &self.target {
            Target::Edit { initial, .. } => (initial.fps - fps).abs() < 1e-6,
            Target::New { .. } => false,
        };
        fps > CONFIRM_FPS_ABOVE && !unchanged && !self.fps_confirmed
    }

    /// Draw the dialog; returns whether it stays open.
    pub(crate) fn ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        dialogs: &SharedDialogs,
    ) -> bool {
        let id = Id::new("bae-ui-motion.comp-settings");
        // The frame rate question, over the dialog: drawn first, it takes
        // Enter and Esc before the dialog does.
        let answer = self
            .fps_question
            .then(|| dialog::alert(ctx, id.with("fps-question"), &fps_question(self.values.fps)))
            .flatten();
        let title = tr("Composition Settings");
        let inset = egui::Margin::ZERO;
        let shown = dialog::window_inset(ctx, id, title, inset, |ui| self.body(ui, id));
        if std::mem::take(&mut self.presets_changed) {
            let mut d = dialogs.lock();
            d.comp.presets = self.presets.clone();
            super::memory::save(&d);
        }
        if self.fps_question {
            match answer {
                Some(0) => {
                    self.fps_question = false;
                    self.fps_confirmed = true;
                    self.commit(cx, session, dialogs);
                    return false;
                }
                // Cancel: back to the dialog, the rate can be changed.
                Some(_) => self.fps_question = false,
                None => {}
            }
            return true;
        }
        let outcome = match shown {
            Some(o) => o,
            None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
            None => Outcome::None,
        };
        match outcome {
            Outcome::None => {
                if self.preview {
                    let commands = self.edit_commands();
                    self.live.show(cx, commands);
                } else {
                    self.live.revert(cx);
                }
                true
            }
            Outcome::Cancel => {
                self.live.revert(cx);
                false
            }
            Outcome::Ok if self.asks_for_frame_rate() => {
                self.fps_question = true;
                true
            }
            Outcome::Ok => {
                self.commit(cx, session, dialogs);
                false
            }
        }
    }

    fn valid(&self) -> bool {
        !self.name.trim().is_empty()
    }

    fn commit(
        &mut self,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        dialogs: &SharedDialogs,
    ) {
        let Target::New { folder } = &self.target else {
            let commands = self.edit_commands();
            self.live.finish(cx, commands);
            return;
        };
        let name = self.name.trim().to_owned();
        let mut params = self.values.params();
        params["name"] = json!(name);
        let prefs = crate::prefs::current(cx.resources);
        params["label"] = json!(crate::prefs::comp_label(&prefs));
        let parent = folder
            .clone()
            .unwrap_or_else(|| PrimPath::new(query::COMPS_FOLDER).expect("valid"));
        if let Some(f) = folder {
            params["parent"] = json!(f);
        }
        let path = parent
            .child(&query::unique_child_name(cx.stage, &parent, &name))
            .ok();
        cx.invoke_with("comp.create", params);
        if let Some(path) = path {
            let mut s = session.lock();
            s.expect(Pending::Comp(path.clone()));
            s.reserve_name(path, name);
        }
        let mut d = dialogs.lock();
        d.comp.values = Some(self.values.clone());
        d.comp.lock_aspect = self.lock_aspect;
        super::memory::save(&d);
    }

    /// Editing: the command that sets what changed (none when nothing did).
    fn edit_commands(&self) -> Commands {
        let Target::Edit {
            comp,
            initial,
            name: old_name,
        } = &self.target
        else {
            return Vec::new();
        };
        let mut params = json!({ "comp": comp });
        let name = self.name.trim();
        if name != old_name && !name.is_empty() {
            params["name"] = json!(name);
        }
        let new = self.values.params();
        let old = initial.params();
        if let (Some(n), Some(o)) = (new.as_object(), old.as_object()) {
            for (k, v) in n {
                if o.get(k) != Some(v) {
                    params[k] = v.clone();
                }
            }
        }
        if params.get("width").is_some() || params.get("height").is_some() {
            params["width"] = json!(self.values.width);
            params["height"] = json!(self.values.height);
            params["anchor"] = json!(self.anchor);
        }
        if params.as_object().is_none_or(|m| m.len() < 2) {
            return Vec::new();
        }
        vec![("comp.set_settings", params)]
    }

    fn body(&mut self, ui: &mut Ui, id: Id) -> Outcome {
        // The name accepts the dialog's default button. The other text
        // editors in this form commit a number or timecode first.
        let editing_number = self.naming.is_none()
            && self.custom_resolution.is_none()
            && ui.memory(|m| m.focused()).is_some_and(|focus| {
                focus != id.with("name") && egui::TextEdit::load_state(ui.ctx(), focus).is_some()
            });
        // Labels longer than AE's Chinese ones move everything after them to
        // the right and make the dialog that much wider.
        let end = LEFT + widest(ui, BASIC_LABELS);
        let shift = (end - LABEL_END).max(0.0).ceil();
        let size = SIZE + vec2(shift, 0.0);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut form = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let ui = &mut form;
        ui.spacing_mut().interact_size.y = dialog::CONTROL_H;
        row_at(ui, 15.0, 24.0, |ui| {
            dialog::label_to(ui, 176.0, tr("Composition Name:"));
            dialog::at_x(ui, 184.0);
            let (name, focused) = (&mut self.name, &mut self.name_focused);
            let label = tr("Composition Name");
            fields::name_field(ui, id.with("name"), name, 270.0, label, focused);
        });
        row_at(ui, 49.0, 26.0, |ui| {
            dialog::at_x(ui, 15.0);
            let names = [tr("Basic"), tr("Advanced"), tr("3D Renderer")];
            dialog::tabs(ui, &mut self.tab, &names);
        });
        match self.tab {
            0 => self.basic(ui, id, shift),
            1 => self.advanced(ui),
            _ => self.renderer(ui),
        }
        // Sub-dialogs first: they take Enter and Esc before this dialog.
        self.choose_name(ui.ctx(), id);
        self.custom_resolution(ui.ctx(), id);
        if editing_number {
            ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        }
        let mut out = Outcome::None;
        row_at(ui, 482.0, 24.0, |ui| {
            dialog::at_x(ui, 15.0);
            // A new composition has nothing to show yet.
            dialog::enabled_ui(ui, !self.is_new(), |ui| {
                bae_ui::widgets::checkbox(ui, &mut self.preview, tr("Preview"));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(15.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                out = dialog::buttons(ui, self.valid());
            });
        });
        out
    }

    /// Save Custom Preset's Choose Name dialog: OK saves the current size,
    /// pixel aspect ratio and frame rate under the name (replacing a saved
    /// preset of that name).
    fn choose_name(&mut self, ctx: &egui::Context, id: Id) {
        let Some((name, focused)) = &mut self.naming else {
            return;
        };
        let sub = id.with("choose-name");
        let shown = dialog::window(ctx, sub, tr("Choose Name"), |ui| {
            ui.set_width(320.0);
            ui.horizontal(|ui| {
                ui.label(tr("Name:"));
                fields::name_field(ui, sub.with("name"), name, 240.0, tr("Name"), focused);
            });
            ui.add_space(6.0);
            dialog::buttons(ui, !name.trim().is_empty())
        });
        match shown {
            Some(Outcome::Ok) => {
                let name = name.trim().to_owned();
                let v = &self.values;
                let preset = UserPreset {
                    name,
                    width: v.width,
                    height: v.height,
                    pixel_aspect: v.pixel_aspect,
                    fps: v.fps,
                };
                self.presets.retain(|p| p.name != preset.name);
                self.presets.push(preset);
                self.presets_changed = true;
                self.naming = None;
            }
            Some(Outcome::Cancel) => self.naming = None,
            None if dialog::closed_by_title_bar(ctx, sub) => self.naming = None,
            _ => {}
        }
    }

    /// Resolution ▸ Custom...: render every Nth pixel across and down.
    fn custom_resolution(&mut self, ctx: &egui::Context, id: Id) {
        let Some(steps) = &mut self.custom_resolution else {
            return;
        };
        let sub = id.with("custom-resolution");
        let shown = dialog::window(ctx, sub, tr("Custom Resolution"), |ui| {
            for (i, (text, name)) in [
                ("pixel(s) horizontally.", "Horizontal"),
                ("pixel(s) vertically.", "Vertical"),
            ]
            .into_iter()
            .enumerate()
            {
                ui.horizontal(|ui| {
                    ui.label(tr("Render every"));
                    fields::number(ui, &mut steps[i], 1.0..=99.0, 0, "", tr(name));
                    ui.label(tr(text));
                });
            }
            ui.add_space(6.0);
            dialog::buttons(ui, true)
        });
        let steps = *steps;
        match shown {
            Some(Outcome::Ok) => {
                self.values.resolution = steps.map(|s| s.round().clamp(1.0, 99.0) as u32);
                self.custom_resolution = None;
            }
            Some(Outcome::Cancel) => self.custom_resolution = None,
            None if dialog::closed_by_title_bar(ctx, sub) => self.custom_resolution = None,
            _ => {}
        }
    }

    /// The Basic tab; everything after the labels is `shift` pt further right
    /// than in AE's Chinese dialog.
    fn basic(&mut self, ui: &mut Ui, id: Id, shift: f32) {
        let v = &mut self.values;
        let field = LABEL_END + shift + LABEL_GAP;
        let labeled = |ui: &mut Ui, label: &str| {
            dialog::label_to(ui, LABEL_END + shift, tr(label));
            dialog::at_x(ui, field);
        };
        row_at(ui, 93.0, 26.0, |ui| {
            labeled(ui, "Preset:");
            let user = self.presets.iter().position(|p| p.matches(v));
            let label = match (v.preset(), user) {
                (Some(i), _) => preset_label(i),
                (None, Some(u)) => self.presets[u].name.clone(),
                (None, None) => tr("Custom").to_owned(),
            };
            // Custom, AE's presets (separators between groups), then the
            // saved ones.
            let mut items: Vec<Option<String>> = vec![Some(tr("Custom").to_owned())];
            items.extend(
                PRESETS
                    .iter()
                    .enumerate()
                    .map(|(i, p)| p.map(|_| preset_label(i))),
            );
            if !self.presets.is_empty() {
                items.push(None);
                items.extend(self.presets.iter().map(|p| Some(p.name.clone())));
            }
            let first_user = PRESETS.len() + 2;
            if let Some(picked) =
                menu_dropdown(ui, id.with("preset"), &label, &items, 275.0, tr("Preset"))
            {
                let size = if let Some(Some((_, w, h, par, fps))) =
                    picked.checked_sub(1).and_then(|i| PRESETS.get(i))
                {
                    Some((*w, *h, *par, *fps))
                } else {
                    picked
                        .checked_sub(first_user)
                        .and_then(|u| self.presets.get(u))
                        .map(|p| (p.width, p.height, p.pixel_aspect, p.fps))
                };
                if let Some((w, h, par, fps)) = size {
                    v.width = w;
                    v.height = h;
                    v.pixel_aspect = par;
                    v.set_fps(fps);
                    self.fps_text = None;
                }
            }
            // Save Custom Preset is always available; Delete only for a
            // saved preset.
            dialog::at_x(ui, 397.0 + shift);
            if icon_button(ui, bae_ui::Icon::Save, "Save Custom Preset", true).clicked() {
                self.naming = Some((String::new(), false));
            }
            if icon_button(
                ui,
                bae_ui::Icon::Trash,
                "Delete Custom Preset",
                user.is_some(),
            )
            .clicked()
                && let Some(u) = user
            {
                self.presets.remove(u);
                self.presets_changed = true;
            }
        });
        // Width / height with the aspect lock between them at the right. Tab
        // goes from Width to Height, as in AE.
        let (mut w, mut h) = (f64::from(v.width), f64::from(v.height));
        let ratio = frame_aspect_text(v.width, v.height, 1.0);
        let px = |ui: &mut Ui, value: &mut f64, label: &str| {
            let unit = format!(" {}", tr("px"));
            number(ui, Number(value, 1.0..=30000.0, &unit, label)).changed()
        };
        row_at(ui, 131.0, 24.0, |ui| {
            labeled(ui, "Width:");
            if px(ui, &mut w, "Width") {
                v.width = w as u32;
                if self.lock_aspect {
                    v.height = ((w / self.aspect).round() as u32).clamp(1, 30000);
                }
            }
        });
        row_at(ui, 167.0, 24.0, |ui| {
            labeled(ui, "Height:");
            if px(ui, &mut h, "Height") {
                v.height = h as u32;
                if self.lock_aspect {
                    v.width = ((h * self.aspect).round() as u32).clamp(1, 30000);
                }
            }
        });
        row_at(ui, 149.0, 24.0, |ui| {
            dialog::at_x(ui, 194.0 + shift);
            let mut lock = self.lock_aspect;
            let label = tr("Lock Aspect Ratio to {ratio}").replace("{ratio}", &ratio);
            if bae_ui::widgets::checkbox(ui, &mut lock, &label).changed() {
                self.lock_aspect = lock;
                self.aspect = f64::from(v.width) / f64::from(v.height);
            }
        });
        row_at(ui, 203.0, 26.0, |ui| {
            labeled(ui, "Pixel Aspect Ratio:");
            let current = PIXEL_ASPECTS
                .iter()
                .position(|(_, a)| (a - v.pixel_aspect).abs() < 1e-3);
            let label = current.map_or_else(
                || format!("{} ({:.2})", tr("Custom"), v.pixel_aspect),
                |i| tr(PIXEL_ASPECTS[i].0).to_owned(),
            );
            let items: Vec<Option<String>> = PIXEL_ASPECTS
                .iter()
                .map(|(n, _)| Some(tr(n).to_owned()))
                .collect();
            if let Some(i) = menu_dropdown(
                ui,
                id.with("par"),
                &label,
                &items,
                275.0,
                tr("Pixel Aspect Ratio"),
            ) {
                v.pixel_aspect = PIXEL_ASPECTS[i].1;
            }
        });
        let frame_aspect = frame_aspect_text(v.width, v.height, v.pixel_aspect);
        for (y, text) in [(203.0, tr("Frame Aspect Ratio:")), (222.0, &frame_aspect)] {
            row_at(ui, y, 19.0, |ui| {
                dialog::at_x(ui, 397.0 + shift);
                ui.label(text);
            });
        }
        row_at(ui, 253.0, 26.0, |ui| {
            labeled(ui, "Frame Rate:");
            let mut text = self.fps_text.clone().unwrap_or_else(|| fps_text(v.fps));
            let r = ui
                .add(fields::boxed(&mut text, 60.0))
                .labeled(egui::WidgetType::TextEdit, tr("Frame Rate"));
            if r.changed() {
                self.fps_text = Some(text.clone());
            }
            if r.lost_focus() {
                if let Ok(f) = text.trim().parse::<f64>()
                    && bae_motion::comp::FRAME_RATE_RANGE.contains(&f)
                {
                    v.set_fps(f);
                }
                self.fps_text = None;
            }
            let items: Vec<Option<String>> =
                FRAME_RATES.iter().map(|f| Some(fps_text(*f))).collect();
            dialog::at_x(ui, 182.0 + shift);
            let presets = dialog::chevron_button(ui, tr("Frame Rate Presets"));
            if let Some(i) = popup_items(&presets, id.with("fps-menu"), &items, 90.0) {
                v.set_fps(FRAME_RATES[i]);
                self.fps_text = None;
            }
            dialog::at_x(ui, 218.0 + shift);
            ui.label(tr("frames per second"));
            ui.add_space(12.0);
            dialog::at_x(ui, 271.0 + shift);
            let df = bae_ui::widgets::supports_drop_frame(v.fps);
            dialog::enabled_ui(ui, df, |ui| {
                let names = [tr("Drop Frame").to_owned(), tr("Non-Drop Frame").to_owned()];
                let label = if v.drop_frame && df {
                    &names[0]
                } else {
                    &names[1]
                };
                let items: Vec<Option<String>> = names.iter().cloned().map(Some).collect();
                if let Some(i) =
                    menu_dropdown(ui, id.with("df"), label, &items, 160.0, tr("Timecode"))
                {
                    v.drop_frame = i == 0;
                }
            });
        });
        rule_at(ui, 291.0);
        row_at(ui, 305.0, 26.0, |ui| {
            labeled(ui, "Resolution:");
            let custom = RESOLUTIONS.len() - 1;
            let current = RESOLUTIONS
                .iter()
                .position(|(_, s)| *s != 0 && v.resolution == [*s, *s])
                .unwrap_or(custom);
            let items: Vec<Option<String>> = RESOLUTIONS
                .iter()
                .map(|(n, _)| Some(tr(n).to_owned()))
                .collect();
            let label = if current == custom {
                tr("Custom")
            } else {
                tr(RESOLUTIONS[current].0)
            };
            if let Some(i) =
                menu_dropdown(ui, id.with("res"), label, &items, 156.0, tr("Resolution"))
            {
                match RESOLUTIONS[i].1 {
                    0 => {
                        self.custom_resolution = Some(v.resolution.map(|s| f64::from(s.max(1))));
                    }
                    s => v.resolution = [s, s],
                }
            }
            let (rw, rh) = (
                v.width.div_ceil(v.resolution[0].max(1)),
                v.height.div_ceil(v.resolution[1].max(1)),
            );
            dialog::at_x(ui, 278.0 + shift);
            ui.label(
                tr("{w} x {h}, {size} per 8bpc frame")
                    .replace("{w}", &rw.to_string())
                    .replace("{h}", &rh.to_string())
                    .replace("{size}", &frame_size_text(rw, rh)),
            );
        });
        let df = v.drop_frame && bae_ui::widgets::supports_drop_frame(v.fps);
        let base = bae_ui::widgets::timecode_base(v.fps);
        let fps = v.fps;
        let is_text = move |frames: i64| {
            tr("is {time}  Base {base}")
                .replace(
                    "{time}",
                    &bae_ui::widgets::TimeFormat::timecode_drop(fps, df).format(frames),
                )
                .replace("{base}", &base.to_string())
        };
        row_at(ui, 343.0, 24.0, |ui| {
            labeled(ui, "Start Timecode:");
            let mut f = v.frames(v.start);
            let max = (MAX_START_S * v.fps) as i64;
            if fields::timecode_edit(
                ui,
                Id::new("cs.start"),
                &mut f,
                v.fps,
                df,
                (-max, max),
                tr("Start Timecode"),
            )
            .changed()
            {
                v.start = v.time(f);
            }
            dialog::at_x(ui, 195.0 + shift);
            ui.label(is_text(f));
        });
        row_at(ui, 379.0, 24.0, |ui| {
            labeled(ui, "Duration:");
            let mut f = v.frames(v.duration).max(1);
            let max = (MAX_DURATION_S * v.fps) as i64;
            if fields::timecode_edit(
                ui,
                Id::new("cs.duration"),
                &mut f,
                v.fps,
                df,
                (1, max),
                tr("Duration"),
            )
            .changed()
            {
                v.duration = v.time(f);
            }
            dialog::at_x(ui, 195.0 + shift);
            ui.label(is_text(f));
        });
        rule_at(ui, 415.0);
        row_at(ui, 429.0, 24.0, |ui| {
            labeled(ui, "Background Color:");
            dialog::at_x(ui, field + 4.0);
            let title = tr("Background Color");
            let size = vec2(40.0, 22.0);
            if let ColorEdit::Commit(c) =
                color_picker::color_button(ui, "comp-bg", &mut v.bg, size, title, title)
            {
                v.bg = c;
            }
            dialog::at_x(ui, 169.0 + shift);
            if let Some(rgb) = color_picker::eyedropper_button(ui, id.with("bg-dropper")) {
                v.bg = [rgb[0], rgb[1], rgb[2], 1.0];
            }
            if v.bg[..3].iter().all(|c| *c == 0.0) {
                dialog::at_x(ui, 202.0 + shift);
                ui.label(tr("Black"));
            }
        });
    }

    fn advanced(&mut self, ui: &mut Ui) {
        const ANCHOR_END: f32 = 97.0;
        let editing = !self.is_new();
        // Only resizing moves the layers with the anchor: AE has it off in New
        // Composition.
        row_at(ui, 93.0, 74.0, |ui| {
            dialog::label_to(ui, ANCHOR_END, tr("Anchor:"));
            dialog::at_x(ui, 108.0);
            dialog::enabled_ui(ui, editing, |ui| anchor_grid(ui, &mut self.anchor));
        });
        let v = &mut self.values;
        let frame_rate = tr("Preserve frame rate when nested or in render queue");
        let resolution = tr("Preserve resolution when nested");
        for (y, on, label) in [
            (178.0, &mut v.preserve_frame_rate, frame_rate),
            (207.0, &mut v.preserve_resolution, resolution),
        ] {
            row_at(ui, y, 24.0, |ui| {
                dialog::at_x(ui, 57.0);
                bae_ui::widgets::checkbox(ui, on, label);
            });
        }
        // Two columns of values: the labels of each end on one line.
        const INSET: f32 = LEFT + 10.0;
        let first = widest(ui, &["Shutter Angle:", "Samples Per Frame:"]);
        let second = widest(ui, &["Shutter Phase:", "Adaptive Sample Limit:"]);
        let first = (INSET + first).max(97.0);
        let second = (first + 70.0 + second).max(253.0);
        let width = ui.max_rect().width() - LEFT - RIGHT;
        let mut group = child_at(ui, LEFT, 247.0, vec2(width, 160.0));
        dialog::group(&mut group, tr("Motion Blur"), |ui| {
            ui.allocate_space(vec2(ui.available_width(), 124.0));
        });
        let value = |ui: &mut Ui, end: f32, label: &str, value: Number<'_>| {
            dialog::label_to(ui, end, tr(label));
            dialog::at_x(ui, end + LABEL_GAP);
            number(ui, value);
        };
        let (mut samples, mut limit) = (v.samples as f64, v.adaptive_limit as f64);
        let (angle, phase) = (&mut v.shutter_angle, &mut v.shutter_phase);
        row_at(ui, 276.0, 24.0, |ui| {
            let angle = Number(angle, 0.0..=720.0, " °", "Shutter Angle Value");
            value(ui, first, "Shutter Angle:", angle);
            let phase = Number(phase, -360.0..=360.0, " °", "Shutter Phase Value");
            value(ui, second, "Shutter Phase:", phase);
        });
        let area = ui.max_rect();
        let x = egui::Rangef::new(area.left() + INSET, area.right() - RIGHT - 10.0);
        dialog::rule(ui, x, area.top() + 311.0);
        row_at(ui, 326.0, 24.0, |ui| {
            let samples = Number(&mut samples, 2.0..=64.0, "", "Samples Per Frame");
            value(ui, first, "Samples Per Frame:", samples);
            let limit = Number(&mut limit, 64.0..=256.0, "", "Adaptive Sample Limit");
            value(ui, second, "Adaptive Sample Limit:", limit);
        });
        v.samples = samples as i64;
        v.adaptive_limit = limit as i64;
        let mut note = child_at(ui, INSET, 361.0, vec2(width - 20.0, 40.0));
        note.add(egui::Label::new(tr(MOTION_BLUR_HELP)).wrap());
    }

    fn renderer(&mut self, ui: &mut Ui) {
        let width = ui.max_rect().width() - LEFT - RIGHT;
        let mut help = child_at(ui, LEFT, 93.0, vec2(width, 36.0));
        help.add(egui::Label::new(tr(RENDERER_HELP)).wrap());
        let v = &mut self.values;
        let end = LEFT + widest(ui, &["Renderer:"]).max(39.0);
        let field = end + LABEL_GAP;
        row_at(ui, 141.0, 26.0, |ui| {
            dialog::label_to(ui, end, tr("Renderer:"));
            dialog::at_x(ui, field);
            let current = RENDERERS
                .iter()
                .position(|(_, t)| *t == v.renderer)
                .unwrap_or(0);
            let items: Vec<Option<String>> = RENDERERS
                .iter()
                .map(|(n, _)| Some(tr(n).to_owned()))
                .collect();
            let label = tr(RENDERERS[current].0).to_owned();
            if let Some(i) = menu_dropdown(
                ui,
                Id::new("cs.renderer"),
                &label,
                &items,
                210.0,
                tr("Renderer"),
            ) {
                v.renderer = RENDERERS[i].1.to_owned();
            }
            dialog::at_x(ui, field + 251.0);
            ui.spacing_mut().item_spacing.x = 12.0;
            // The renderer options and About windows are not implemented yet.
            dialog::enabled_ui(ui, false, |ui| {
                let _ = dialog::button(ui, tr("Options..."), 80.0);
                let _ = dialog::button(ui, tr("About..."), 80.0);
            });
        });
        let (about, lists) = match v.renderer.as_str() {
            "cinema_4d" => (ABOUT_C4D, Some((ENABLED_C4D, DISABLED_C4D))),
            "advanced_3d" => (ABOUT_ADVANCED, Some((ENABLED_ADVANCED, DISABLED_ADVANCED))),
            _ => (ABOUT_CLASSIC, None),
        };
        let width = ui.max_rect().width() - RIGHT - field;
        let mut text = child_at(ui, field, 180.0, vec2(width, 290.0));
        text.add(egui::Label::new(tr(about)).wrap());
        // AE lists what the renderer adds and leaves out (not for Classic 3D).
        if let Some((enabled, disabled)) = lists {
            text.add_space(8.0);
            text.columns(2, |cols| {
                for (col, (title, text)) in cols
                    .iter_mut()
                    .zip([("Enabled", enabled), ("Disabled", disabled)])
                {
                    col.label(egui::RichText::new(tr(title)).color(color::TEXT_STRONG));
                    col.add(egui::Label::new(tr(text)).wrap());
                }
            });
        }
    }
}

// AE 26 puts this dialog's controls at fixed positions. The numbers in this
// file are from its Chinese dialog at 100 %, below the title bar.

/// Size of the dialog.
const SIZE: egui::Vec2 = vec2(580.0, 521.0);
/// Left edge of the widest label, of the rules and of the group boxes.
const LEFT: f32 = 35.0;
/// Between the rules and group boxes and the dialog's right edge.
const RIGHT: f32 = 25.0;
/// Where the Basic tab's labels end.
const LABEL_END: f32 = 102.0;
/// Between a label and its control.
const LABEL_GAP: f32 = 8.0;

/// The Basic tab's labels.
const BASIC_LABELS: &[&str] = &[
    "Preset:",
    "Width:",
    "Height:",
    "Pixel Aspect Ratio:",
    "Frame Rate:",
    "Resolution:",
    "Start Timecode:",
    "Duration:",
    "Background Color:",
];

/// A whole number: value, range, unit after it and accessible name.
struct Number<'a>(&'a mut f64, RangeInclusive<f64>, &'a str, &'a str);

/// AE's dialogs show a number and its unit without the panels' underline.
fn number(ui: &mut Ui, Number(value, range, unit, name): Number<'_>) -> egui::Response {
    let hot = HotNumber::new(value).range(range).decimals(0).suffix(unit);
    ui.add(hot.label(tr(name)))
}

/// Width of the widest of the (English) `labels` in the current language.
fn widest(ui: &Ui, labels: &[&str]) -> f32 {
    let width = |label: &&str| {
        let text = tr(label).to_owned();
        let galley = ui
            .painter()
            .layout_no_wrap(text, bae_ui::theme::body(), color::TEXT);
        galley.size().x
    };
    labels.iter().map(width).fold(0.0, f32::max)
}

/// The part of the dialog's `ui` at (`x`, `y`).
fn child_at(ui: &mut Ui, x: f32, y: f32, size: egui::Vec2) -> Ui {
    let rect = egui::Rect::from_min_size(ui.max_rect().min + vec2(x, y), size);
    ui.new_child(egui::UiBuilder::new().max_rect(rect))
}

/// A row `height` pt high at `y`: place its controls with [`dialog::at_x`].
fn row_at<R>(ui: &mut Ui, y: f32, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let size = vec2(ui.max_rect().width(), height);
    let rect = egui::Rect::from_min_size(ui.max_rect().min + vec2(0.0, y), size);
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    row.spacing_mut().item_spacing.x = 0.0;
    add(&mut row)
}

/// The line between two parts of the Basic tab.
fn rule_at(ui: &Ui, y: f32) {
    let area = ui.max_rect();
    let x = egui::Rangef::new(area.left() + LEFT, area.right() - RIGHT);
    dialog::rule(ui, x, area.top() + y);
}

/// The Advanced tab's note under Motion Blur (AE's text).
pub(crate) const MOTION_BLUR_HELP: &str = "Samples Per Frame controls the number of motion blur samples for \
Classic 3D layers, shape layers, and certain effects. 2D layer motion automatically uses more \
samples per frame when needed, up to the Adaptive Sample Limit.";

/// The 3D Renderer tab's texts (AE's).
pub(crate) const RENDERER_HELP: &str = "The selected renderer determines the features that 3D layers in the \
composition can use, and how they interact with 2D layers.";
pub(crate) const ABOUT_CLASSIC: &str = "Classic 3D is the legacy After Effects renderer. Layers can be \
placed as planes in 3D space.";
pub(crate) const ABOUT_ADVANCED: &str = "The 3D renderer supports 3D models, environment lights, shadows, \
and extrusion of text and shapes.";
pub(crate) const ABOUT_C4D: &str = "The Cinema 4D renderer enables extruded text and shapes.";
pub(crate) const ENABLED_ADVANCED: &str = "• 3D models and materials
• Environment lights and shadows
• Physically based rendering of 3D layers
• Extruded and beveled 3D text and shapes
• Footage overlays on text/shape bevels and sides
• Bent footage layers
• Accepts Shadows Only
• Shadows from spot and parallel lights";
pub(crate) const DISABLED_ADVANCED: &str =
    "• Effects, blend modes, layer styles, track mattes, masks and \
Preserve Underlying Transparency on:
    • 3D models
    • 3D text and shape layers
    • Collapsed 3D precomp layers
    • Continuously rasterized 3D layers
• Motion blur and depth of field
• Light transmission
• Shadows from point and ambient lights";
pub(crate) const ENABLED_C4D: &str = "• AE lights and shadows
• Extruded and beveled 3D text and shapes
• Footage overlays on text/shape bevels and sides
• Bent footage layers
• Environment layer (in reflections only)
• Depth pass using 3D Channel effects (precomp required)";
pub(crate) const DISABLED_C4D: &str = "• 3D models and materials
• Environment lights
• Physically based rendering of 3D layers
• Effects, blend modes, layer styles, track mattes, masks and Preserve Underlying \
Transparency on:
    • 3D models
    • 3D text and shape layers
    • Collapsed 3D precomp layers
    • Continuously rasterized 3D layers
• Motion blur and depth of field
• Light transmission
• Accepts Shadows Only";

/// The presets for other menus (Output Module ▸ Resize to): label and size
/// of each, `None` for a separator.
pub(crate) fn preset_menu() -> Vec<Option<(String, [u32; 2])>> {
    PRESETS
        .iter()
        .enumerate()
        .map(|(i, p)| p.map(|(_, w, h, ..)| (preset_label(i), [w, h])))
        .collect()
}

/// Localized label of `PRESETS[i]`: "HD  •  1920x1080 • 29.97 fps".
fn preset_label(i: usize) -> String {
    let Some(Some((name, w, h, par, fps))) = PRESETS.get(i) else {
        return String::new();
    };
    let size = if (par - 1.0).abs() < 1e-6 {
        format!("{w}x{h}")
    } else {
        // AE: "(1.33)", "(1.5)".
        let par = format!("{par:.2}");
        format!("{w}x{h} ({})", par.trim_end_matches('0'))
    };
    format!("{}  •  {size} • {} fps", tr(name), fps_text(*fps))
}

/// "29.97", "30", "23.976", "12.5".
pub(crate) fn fps_text(fps: f64) -> String {
    let s = format!("{fps:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The frame aspect ratio of a size with a pixel aspect ratio, reduced:
/// (16, 9, "1.78"); 1828x1332 is (457, 333, "1.37") as in AE.
pub(crate) fn frame_aspect(width: u32, height: u32, pixel_aspect: f64) -> (u64, u64, String) {
    let w = ((f64::from(width) * pixel_aspect).round() as u64).max(1);
    let h = u64::from(height.max(1));
    let g = gcd(w, h);
    (w / g, h / g, format!("{:.2}", w as f64 / h as f64))
}

/// "16:9 (1.78)": [`frame_aspect`] as AE shows it.
pub(crate) fn frame_aspect_text(width: u32, height: u32, pixel_aspect: f64) -> String {
    let (a, b, ratio) = frame_aspect(width, height, pixel_aspect);
    format!("{a}:{b} ({ratio})")
}

/// The memory of one 8-bpc RGBA frame: "7.9 MB", or "39 KB" under a megabyte.
fn frame_size_text(width: u32, height: u32) -> String {
    let bytes = f64::from(width) * f64::from(height) * 4.0;
    if bytes >= 1024.0 * 1024.0 {
        format!("{:.1} MB", bytes / (1024.0 * 1024.0))
    } else {
        format!("{:.0} KB", (bytes / 1024.0).max(1.0))
    }
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The next "Comp N" (localized), counting comps commands are about to create.
pub(crate) fn next_comp_name(
    stage: &Stage,
    session: &SharedSession,
    folder: Option<&PrimPath>,
) -> String {
    let base = tr("Comp");
    let number = |n: &str| -> Option<u32> { n.strip_prefix(base)?.trim().parse().ok() };
    let max = query::comps(stage)
        .iter()
        .filter_map(|c| number(&query::display_name_of(stage, c)))
        .max()
        .unwrap_or(0);
    let parent = folder
        .cloned()
        .unwrap_or_else(|| PrimPath::new(query::COMPS_FOLDER).expect("valid"));
    let reserved = session
        .lock()
        .reserved_names(&parent)
        .filter_map(|n| number(&n))
        .max()
        .unwrap_or(0);
    format!("{base} {}", max.max(reserved) + 1)
}

/// A preset button (floppy disk, trash can) named `label` for accessibility.
fn icon_button(ui: &mut Ui, icon: bae_ui::Icon, label: &str, enabled: bool) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let size = egui::Vec2::splat(dialog::CONTROL_H);
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let resp = resp.labeled(egui::WidgetType::Button, tr(label));
    let fg = if !enabled {
        color::TEXT_DISABLED
    } else if resp.hovered() {
        color::TEXT_STRONG
    } else {
        color::TEXT
    };
    bae_ui::icons::paint(ui.painter(), rect.shrink(4.0), icon, fg);
    resp.on_hover_text(tr(label))
}

/// The greyed Save / Delete preset buttons (floppy disk, trash can).
pub(crate) fn preset_buttons(ui: &mut Ui) {
    for (icon, label) in [
        (bae_ui::Icon::Save, "Save Preset"),
        (bae_ui::Icon::Trash, "Delete Preset"),
    ] {
        let (rect, resp) = ui.allocate_exact_size(egui::Vec2::splat(18.0), Sense::hover());
        let _ = resp.labeled(egui::WidgetType::Button, tr(label));
        bae_ui::icons::paint(ui.painter(), rect.shrink(2.0), icon, color::TEXT_DISABLED);
    }
}

/// A small chevron button opening a menu (the frame rate presets, here and in
/// the Preview panel).
pub(crate) fn menu_button(
    ui: &mut Ui,
    id: Id,
    items: &[Option<String>],
    label: &str,
) -> Option<usize> {
    let (rect, resp) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::click());
    let resp = resp.labeled(egui::WidgetType::Button, label);
    let chev = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(12.0));
    bae_ui::icons::paint(
        ui.painter(),
        chev,
        bae_ui::Icon::ChevronDown,
        color::TEXT_STRONG,
    );
    popup_items(&resp, id, items, 90.0)
}

fn popup_items(
    resp: &egui::Response,
    id: Id,
    items: &[Option<String>],
    width: f32,
) -> Option<usize> {
    let mut picked = None;
    egui::Popup::menu(resp).id(id).width(width).show(|ui| {
        for (i, item) in items.iter().enumerate() {
            match item {
                Some(text) => {
                    if ui.button(text).clicked() {
                        picked = Some(i);
                    }
                }
                None => {
                    ui.separator();
                }
            }
        }
    });
    picked
}

/// The Advanced tab's 3×3 anchor grid of arrow buttons.
fn anchor_grid(ui: &mut Ui, anchor: &mut ResizeAnchor) {
    const NAMES: [&str; 9] = [
        "Top Left",
        "Top",
        "Top Right",
        "Left",
        "Center",
        "Right",
        "Bottom Left",
        "Bottom",
        "Bottom Right",
    ];
    let cell = 24.0;
    let gap = 1.0;
    let (rect, _) =
        ui.allocate_exact_size(egui::Vec2::splat(cell * 3.0 + gap * 2.0), Sense::hover());
    let enabled = ui.is_enabled();
    for (i, a) in ANCHORS.iter().enumerate() {
        let (r, c) = ((i / 3) as f32, (i % 3) as f32);
        let cr = egui::Rect::from_min_size(
            rect.min + vec2(c * (cell + gap), r * (cell + gap)),
            egui::Vec2::splat(cell),
        );
        let resp = ui
            .interact(cr, ui.id().with(("anchor", i)), Sense::click())
            .labeled_toggle(
                egui::WidgetType::RadioButton,
                &bae_ui::a11y::context(&[tr("Anchor"), tr(NAMES[i])]),
                anchor == a,
            );
        if resp.clicked() && enabled {
            *anchor = *a;
        }
        let p = ui.painter();
        let on = anchor == a;
        let fg = dialog::cell(p, cr, on, enabled, resp.hovered());
        // An arrow pointing away from the selected cell (where the frame grows).
        let sel = ANCHORS.iter().position(|x| x == anchor).unwrap_or(4);
        let (dr, dc) = (r - (sel / 3) as f32, c - (sel % 3) as f32);
        if !on && dr.abs() <= 1.0 && dc.abs() <= 1.0 {
            arrow(p, cr.center(), vec2(dc, dr).normalized(), fg);
        }
    }
}

/// AE's anchor arrow: 11 pt long with a filled head.
fn arrow(p: &egui::Painter, center: egui::Pos2, dir: egui::Vec2, ink: egui::Color32) {
    let (tip, tail) = (center + dir * 5.5, center - dir * 5.5);
    let neck = tip - dir * 5.0;
    let side = dir.rot90() * 3.5;
    p.line_segment([tail, neck], egui::Stroke::new(2.0, ink));
    let head = vec![tip, neck + side, neck - side];
    p.add(egui::Shape::convex_polygon(head, ink, egui::Stroke::NONE));
}

/// The question OK asks before using `fps` (above [`CONFIRM_FPS_ABOVE`]):
/// Use (Enter) or Cancel (Esc).
fn fps_question(fps: f64) -> dialog::Alert {
    dialog::Alert::new(
        dialog::AlertKind::Warning,
        tr("A frame rate above 240 fps makes previews and renders much slower and uses more memory. Use {fps} fps anyway?")
            .replace("{fps}", &fps_text(fps)),
        vec![
            dialog::AlertButton::new(tr("Use")).default(),
            dialog::AlertButton::new(tr("Cancel")).cancel(),
        ],
    )
}

/// English strings this dialog shows (for the i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "px",
    "Composition Settings",
    "A frame rate above 240 fps makes previews and renders much slower and uses more memory. Use {fps} fps anyway?",
    "Use",
    "Composition Name:",
    "Composition Name",
    "Basic",
    "Advanced",
    "3D Renderer",
    "Preview",
    "Preset:",
    "Preset",
    "Custom",
    "Save Custom Preset",
    "Delete Custom Preset",
    "Choose Name",
    "Name:",
    "Name",
    "Width:",
    "Width",
    "Height:",
    "Height",
    "Lock Aspect Ratio to {ratio}",
    "Pixel Aspect Ratio:",
    "Pixel Aspect Ratio",
    "Frame Aspect Ratio:",
    "Frame Rate:",
    "Frame Rate",
    "Frame Rate Presets",
    "frames per second",
    "Drop Frame",
    "Non-Drop Frame",
    "Timecode",
    "Resolution:",
    "Resolution",
    "Full",
    "Half",
    "Third",
    "Quarter",
    "Custom...",
    "Custom Resolution",
    "Render every",
    "pixel(s) horizontally.",
    "pixel(s) vertically.",
    "Horizontal",
    "Vertical",
    "{w} x {h}, {size} per 8bpc frame",
    "is {time}  Base {base}",
    "Start Timecode:",
    "Start Timecode",
    "Duration:",
    "Duration",
    "Background Color:",
    "Background Color",
    "Black",
    "Anchor:",
    "Anchor",
    "Top Left",
    "Top",
    "Top Right",
    "Left",
    "Center",
    "Right",
    "Bottom Left",
    "Bottom",
    "Bottom Right",
    "Preserve frame rate when nested or in render queue",
    "Preserve resolution when nested",
    "Motion Blur",
    "Shutter Angle:",
    "Shutter Angle",
    "Shutter Angle Value",
    "Shutter Phase:",
    "Shutter Phase",
    "Shutter Phase Value",
    "Samples Per Frame:",
    "Samples Per Frame",
    "Adaptive Sample Limit:",
    "Adaptive Sample Limit",
    "Renderer:",
    "Renderer",
    "Classic 3D",
    "Cinema 4D",
    "Advanced 3D",
    "Options...",
    "About...",
    MOTION_BLUR_HELP,
    RENDERER_HELP,
    ABOUT_CLASSIC,
    ABOUT_ADVANCED,
    ABOUT_C4D,
    "Enabled",
    "Disabled",
    ENABLED_ADVANCED,
    DISABLED_ADVANCED,
    ENABLED_C4D,
    DISABLED_C4D,
    "Square Pixels",
    "D1/DV NTSC (0.91)",
    "D1/DV NTSC Widescreen (1.21)",
    "D1/DV PAL (1.09)",
    "D1/DV PAL Widescreen (1.46)",
    "Anamorphic 2:1 (2)",
    "HDV 1080/DVCPRO HD 720 (1.33)",
    "DVCPRO HD 1080 (1.5)",
    "Social Media Portrait HD",
    "Social Media Landscape HD",
    "Social Media Portrait",
    "Social Media Landscape",
    "Social Media Square",
    "Cineon Half",
    "Cineon Full",
    "Film (2K)",
    "Film (4K)",
    "Comp",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_labels() {
        assert_eq!(fps_text(29.97), "29.97");
        assert_eq!(fps_text(30.0), "30");
        assert_eq!(fps_text(23.976), "23.976");
        assert_eq!(fps_text(12.5), "12.5");
        assert_eq!(frame_aspect_text(1920, 1080, 1.0), "16:9 (1.78)");
        assert_eq!(frame_aspect_text(1440, 1080, 4.0 / 3.0), "16:9 (1.78)");
        assert_eq!(frame_aspect_text(1080, 1080, 1.0), "1:1 (1.00)");
        assert_eq!(frame_aspect_text(1828, 1332, 1.0), "457:333 (1.37)");
        assert_eq!(frame_aspect_text(2048, 1556, 1.0), "512:389 (1.32)");
        assert_eq!(frame_size_text(1920, 1080), "7.9 MB");
        assert_eq!(frame_size_text(100, 100), "39 KB");
        let v = Values {
            fps: 29.97,
            ..Values::default()
        };
        assert_eq!(v.preset(), Some(2));
        assert_eq!(preset_label(2), "HD  •  1920x1080 • 29.97 fps");
        assert_eq!(preset_label(17), "HDV  •  1440x1080 (1.33) • 25 fps");
        assert_eq!(
            preset_label(23),
            "DVCPRO HD  •  1280x1080 (1.5) • 29.97 fps"
        );
        // The default (1920x1080, 30 fps) is Social Media Landscape HD.
        assert_eq!(Values::default().preset(), Some(10));
    }
}
