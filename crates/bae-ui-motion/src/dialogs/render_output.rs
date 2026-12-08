//! The Render Queue's settings dialogs, laid out as AE 26's: Render Settings
//! (the item's Best Settings link) with Custom Time Span, and Output Module
//! Settings (its output module link) with each format's Format Options. What
//! BAE's renderer follows is editable — Resolution, Proxy Use, Time Span,
//! Format, Channels, Post-Render Action ▸ Set Proxy, the H.264 bit rate, the
//! QuickTime codec and sound; AE's other settings show what BAE does,
//! greyed. OK changes the queue item. Edit ▸ Templates opens both on a
//! template instead: no comp, its own title, OK hands the settings back.

use bae_model::{PrimPath, Stage};
use bae_motion::query::{self, CompInfo};
use bae_render::ExportFormat;
use bae_ui::dialog::{self, Choice, GroupTitle, Outcome};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};

use super::fields;
use crate::render_queue::{self, Channels, QueueResolution, SharedRenderQueue};

/// Render Settings ▸ Time Span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Span {
    Comp,
    WorkArea,
    Custom,
}

/// An AE Render Settings menu: its entries and which one BAE uses. BAE has
/// one setting for most of them (the selected entry); the others are greyed.
fn fixed_menu(ui: &mut Ui, id: &str, entries: &[&'static str], selected: usize, width: f32) {
    let choices: Vec<Choice<'_>> = entries
        .iter()
        .enumerate()
        .map(|(i, &e)| match e {
            "---" => Choice::Separator,
            _ if i == selected => Choice::Item(tr(e)),
            _ => Choice::Disabled(tr(e)),
        })
        .collect();
    let mut index = entries[..selected].iter().filter(|e| **e != "---").count();
    dialog::dropdown(ui, id, &mut index, &choices, width);
}

/// A "Label: [menu]" row of Render Settings, the label ending at `label_x`
/// and the menu 8 pt after it.
fn settings_row(ui: &mut Ui, label_x: f32, label: &str, add: impl FnOnce(&mut Ui)) {
    dialog::line(ui, dialog::CONTROL_H, |ui| {
        dialog::label_to(ui, label_x, label);
        dialog::at_x(ui, label_x + 8.0);
        add(ui);
    });
}

/// Draws `add` in a column `x` pt right of `ui`'s left edge, from the
/// cursor down; returns its bottom.
fn column(ui: &mut Ui, x: f32, width: f32, add: impl FnOnce(&mut Ui)) -> f32 {
    let rect = egui::Rect::from_min_size(
        egui::pos2(ui.max_rect().left() + x, ui.cursor().top()),
        egui::vec2(width, f32::INFINITY),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.spacing_mut().item_spacing = egui::Vec2::ZERO;
    add(&mut child);
    child.min_rect().bottom()
}

/// The open Render Settings dialog.
#[derive(Clone, Debug)]
pub struct RenderSettings {
    /// The queue item and its comp; `None`: a template (Edit ▸ Templates).
    item: Option<(u64, PrimPath)>,
    /// The comp's or the template's name.
    title: String,
    span: Span,
    resolution: QueueResolution,
    proxy_use: bae_render::ProxyUse,
    /// The custom time span (comp frames, inclusive).
    start: i64,
    end: i64,
    /// The open Custom Time Span dialog and the span to go back to on its
    /// Cancel.
    custom: Option<(CustomSpan, Span)>,
}

impl RenderSettings {
    pub(crate) fn new(stage: &Stage, queue: &SharedRenderQueue, item: u64) -> Option<Self> {
        let q = queue.lock();
        let it = q.items().iter().find(|i| i.id == item)?;
        let info = query::comp_info(stage, &it.comp)?;
        let (wa_start, wa_end) = work_area(&info);
        let last = info.frame_count() - 1;
        let span = if (it.start, it.end) == (wa_start, wa_end) {
            Span::WorkArea
        } else if (it.start, it.end) == (0, last) {
            Span::Comp
        } else {
            Span::Custom
        };
        Some(RenderSettings {
            item: Some((item, it.comp.clone())),
            title: it.comp_name.clone(),
            resolution: it.resolution,
            proxy_use: it.proxy_use,
            span,
            start: it.start,
            end: it.end,
            custom: None,
        })
    }

    /// Render Settings on template `name` (Edit ▸ Templates ▸ New… / Edit…).
    pub(crate) fn for_template(
        name: &str,
        span: Span,
        resolution: QueueResolution,
        proxy_use: bae_render::ProxyUse,
    ) -> Self {
        RenderSettings {
            item: None,
            title: name.to_owned(),
            span,
            resolution,
            proxy_use,
            start: 0,
            end: 0,
            custom: None,
        }
    }

    /// A template's settings as set: Time Span, Resolution, Proxy Use.
    pub(crate) fn template_values(&self) -> (Span, QueueResolution, bae_render::ProxyUse) {
        (self.span, self.resolution, self.proxy_use)
    }

    /// The dialog on a template: `Some(true)` on OK, `Some(false)` on
    /// Cancel, `None` while it is open.
    pub(crate) fn template_ui(&mut self, ctx: &egui::Context) -> Option<bool> {
        let id = Id::new("bae-ui-motion.render-settings");
        let shown = dialog::window(ctx, id, tr("Render Settings"), |ui| {
            self.body(ui, None, 1)
        });
        match shown {
            Some(Outcome::Ok) => Some(true),
            Some(Outcome::Cancel) => Some(false),
            Some(Outcome::None) => None,
            None => dialog::closed_by_title_bar(ctx, id).then_some(false),
        }
    }

    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &PanelContext<'_>) -> bool {
        let Some((item, comp)) = self.item.clone() else {
            return false;
        };
        let Some(info) = query::comp_info(cx.stage, &comp) else {
            return false;
        };
        let id = Id::new("bae-ui-motion.render-settings");
        let comp_factor = crate::viewer::comp_resolution(cx.stage, &comp);
        // Custom Time Span over this dialog: drawn first, it takes Enter/Esc.
        let custom_open = self.custom.is_some();
        if let Some((custom, back)) = &mut self.custom {
            match custom.ui(ctx, &info) {
                Some(Some((s, e))) => {
                    (self.start, self.end, self.span) = (s, e, Span::Custom);
                    self.custom = None;
                }
                Some(None) => {
                    self.span = *back;
                    self.custom = None;
                }
                None => {}
            }
        }
        let shown = dialog::window(ctx, id, tr("Render Settings"), |ui| {
            self.body(ui, Some(&info), comp_factor)
        });
        if custom_open {
            return true;
        }
        match shown {
            Some(Outcome::Ok) => {
                let (start, end) = self.range(&info);
                let queue = render_queue::shared(cx.resources);
                if let Some(it) = queue.lock().item_mut(item) {
                    it.start = start;
                    it.end = end;
                    it.resolution = self.resolution;
                    it.proxy_use = self.proxy_use;
                }
                false
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    /// First and last frame (comp frames) of the time span.
    fn range(&self, info: &CompInfo) -> (i64, i64) {
        let last = info.frame_count() - 1;
        match self.span {
            Span::Comp => (0, last),
            Span::WorkArea => work_area(info),
            Span::Custom => {
                let s = self.start.clamp(0, last);
                (s, self.end.clamp(s, last))
            }
        }
    }

    /// Opens Custom Time Span on the current span.
    fn open_custom(&mut self, info: &CompInfo, back: Span) {
        let (s, e) = self.range(info);
        self.custom = Some((CustomSpan::new(info, s, e), back));
    }

    /// AE 26's layout (window 641 × 606 pt): two columns of menus in the
    /// Composition group, Time Sampling with the Frame Rate box, Options.
    /// A template (`info` None) has no size, comp frame rate or times.
    fn body(&mut self, ui: &mut Ui, info: Option<&CompInfo>, comp_factor: u32) -> Outcome {
        ui.set_width(601.0);
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let title = match info {
            Some(_) => tr("Composition \"{name}\""),
            None => tr("Render Settings \"{name}\""),
        }
        .replace("{name}", &self.title);
        dialog::group_box(ui, GroupTitle::Text(&title), |ui| {
            let size = info.map(|info| {
                self.resolution
                    .resolve(comp_factor)
                    .scaled_size(info.width, info.height)
            });
            let left = column(ui, 0.0, 300.0, |ui| {
                settings_row(ui, 80.0, tr("Quality:"), |ui| {
                    fixed_menu(ui, "rs-quality", QUALITY, 2, 200.0);
                });
                ui.add_space(12.0);
                settings_row(ui, 80.0, tr("Resolution:"), |ui| {
                    let mut choices = vec![Choice::Item(tr("Current Settings")), Choice::Separator];
                    choices.extend(
                        QueueResolution::ALL[1..]
                            .iter()
                            .map(|r| Choice::Item(tr(r.label()))),
                    );
                    choices.push(Choice::Separator);
                    choices.push(Choice::Disabled(tr("Custom...")));
                    let mut i = self.resolution as usize;
                    if dialog::dropdown(ui, "rs-resolution", &mut i, &choices, 200.0).changed()
                        && let Some(r) = QueueResolution::ALL.get(i)
                    {
                        self.resolution = *r;
                    }
                });
                ui.add_space(12.0);
                dialog::line(ui, 18.0, |ui| {
                    if let Some([w, h]) = size {
                        dialog::label_to(ui, 80.0, tr("Size:"));
                        dialog::at_x(ui, 88.0);
                        ui.label(format!("{w} x {h}"));
                    }
                });
                ui.add_space(11.0);
                settings_row(ui, 80.0, tr("Disk Cache:"), |ui| {
                    fixed_menu(ui, "rs-disk-cache", DISK_CACHE, 2, 200.0);
                });
            });
            let right = column(ui, 300.0, 281.0, |ui| {
                settings_row(ui, 99.0, tr("Proxy Use:"), |ui| {
                    let uses = render_queue::PROXY_USES;
                    let mut choices: Vec<Choice<'_>> =
                        vec![Choice::Item(tr(uses[0].1)), Choice::Separator];
                    choices.extend(uses[1..].iter().map(|(_, l)| Choice::Item(tr(l))));
                    let mut i = uses
                        .iter()
                        .position(|(p, _)| *p == self.proxy_use)
                        .unwrap_or(3);
                    if dialog::dropdown(ui, "rs-proxy-use", &mut i, &choices, 173.0).changed() {
                        self.proxy_use = uses[i].0;
                    }
                });
                for (label, id, entries, selected) in [
                    ("Effects:", "rs-effects", EFFECTS, 0),
                    ("Solo Switches:", "rs-solo", SOLO, 0),
                    ("Guide Layers:", "rs-guides", GUIDES, 2),
                    ("Color Depth:", "rs-depth", DEPTH, 0),
                ] {
                    ui.add_space(12.0);
                    settings_row(ui, 99.0, tr(label), |ui| {
                        fixed_menu(ui, id, entries, selected, 173.0);
                    });
                }
            });
            ui.advance_cursor_after_rect(egui::Rect::from_min_max(
                ui.cursor().min,
                egui::pos2(ui.max_rect().right(), left.max(right)),
            ));
        });
        ui.add_space(13.0);
        let times = info.map(|info| (info, self.range(info)));
        dialog::group_box(ui, GroupTitle::Text(tr("Time Sampling")), |ui| {
            let left = column(ui, 0.0, 310.0, |ui| {
                for (i, (label, id, entries, selected)) in [
                    ("Frame Blending:", "rs-blending", BLENDING, 2),
                    ("Field Render:", "rs-field", FIELD_RENDER, 0),
                ]
                .into_iter()
                .enumerate()
                {
                    if i > 0 {
                        ui.add_space(12.0);
                    }
                    settings_row(ui, 80.0, tr(label), |ui| {
                        fixed_menu(ui, id, entries, selected, 219.0);
                    });
                }
                ui.add_space(12.0);
                // AE greys it while Field Render is off.
                dialog::enabled_ui(ui, false, |ui| {
                    settings_row(ui, 80.0, tr("3:2 Pulldown:"), |ui| {
                        dialog::fixed_dropdown(ui, "rs-pulldown", tr("Off"), 219.0);
                    });
                });
                ui.add_space(12.0);
                settings_row(ui, 80.0, tr("Motion Blur:"), |ui| {
                    fixed_menu(ui, "rs-motion-blur", BLENDING, 2, 219.0);
                });
                ui.add_space(12.0);
                settings_row(ui, 80.0, tr("Time Span:"), |ui| {
                    let spans = [Span::Comp, Span::WorkArea, Span::Custom];
                    // A template has no comp to pick the custom times in.
                    let choices = [
                        Choice::Item(tr("Length of Comp")),
                        Choice::Item(tr("Work Area Only")),
                        Choice::Separator,
                        if info.is_some() {
                            Choice::Item(tr("Custom..."))
                        } else {
                            Choice::Disabled(tr("Custom..."))
                        },
                    ];
                    let mut i = spans.iter().position(|s| *s == self.span).unwrap_or(1);
                    if dialog::dropdown(ui, "rs-time-span", &mut i, &choices, 219.0).changed() {
                        let back = self.span;
                        self.span = spans[i];
                        if let Some(info) = info
                            && self.span == Span::Custom
                        {
                            self.open_custom(info, back);
                        }
                    }
                });
            });
            let right = column(ui, 319.0, 262.0, |ui| {
                let rate = info.map(|info| info.frame_rate.as_f64());
                dialog::group_box(ui, GroupTitle::Text(tr("Frame Rate")), |ui| {
                    dialog::line(ui, dialog::CONTROL_H, |ui| {
                        dialog::at_x(ui, 3.0);
                        let _ = bae_ui::widgets::radio(ui, true, tr("Use comp's frame rate"));
                        if let Some(rate) = rate {
                            dialog::at_x(ui, 141.0);
                            ui.label(format!("{rate:.2}"));
                        }
                    });
                    dialog::enabled_ui(ui, false, |ui| {
                        dialog::line(ui, dialog::CONTROL_H, |ui| {
                            dialog::at_x(ui, 3.0);
                            let _ = bae_ui::widgets::radio(ui, false, tr("Use this frame rate:"));
                            dialog::at_x(ui, 129.0);
                            // A template's: AE's 30.
                            ui.label(mbps(rate.unwrap_or(30.0)));
                        });
                    });
                });
                let Some((info, (s, e))) = times else {
                    return;
                };
                ui.add_space(14.0);
                let lines = [
                    tr("Start: {time}").replace("{time}", &shown(info, s)),
                    tr("End: {time}").replace("{time}", &shown(info, e)),
                    tr("Duration: {time}").replace(
                        "{time}",
                        &crate::common::duration_code(
                            info,
                            info.frame_rate.frame_to_time(e - s + 1),
                        ),
                    ),
                ];
                // Three lines 16 pt apart, right-aligned (AE).
                let top = ui.cursor().top();
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(154.0, 48.0), egui::Sense::hover());
                let ink = ui.visuals().text_color();
                for (i, text) in lines.iter().enumerate() {
                    ui.painter().text(
                        egui::pos2(rect.right(), rect.top() + 8.0 + 16.0 * i as f32),
                        egui::Align2::RIGHT_CENTER,
                        text,
                        bae_ui::theme::body(),
                        ink,
                    );
                }
                let text = lines.join("\n");
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &text)
                });
                let button = egui::Rect::from_min_size(
                    egui::pos2(ui.max_rect().left() + 166.0, top + 11.0),
                    egui::vec2(62.0, dialog::CONTROL_H),
                );
                let clicked = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(button), |ui| {
                        dialog::button(ui, tr("Custom..."), 62.0)
                    })
                    .inner
                    .clicked();
                if clicked {
                    let back = self.span;
                    self.open_custom(info, back);
                }
            });
            ui.advance_cursor_after_rect(egui::Rect::from_min_max(
                ui.cursor().min,
                egui::pos2(ui.max_rect().right(), left.max(right)),
            ));
        });
        ui.add_space(13.0);
        dialog::group_box(ui, GroupTitle::Text(tr("Options")), |ui| {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                dialog::at_x(ui, 91.0);
                dialog::fixed_check(
                    ui,
                    false,
                    tr("Skip existing files (allows multi-machine rendering)"),
                );
            });
        });
        ui.add_space(4.0);
        dialog::buttons(ui, true)
    }
}

/// AE's Render Settings menus ("---": a separator) and, in `fixed_menu`
/// calls, the entry BAE renders with.
const QUALITY: &[&str] = &["Current Settings", "---", "Best", "Draft", "Wireframe"];
const DISK_CACHE: &[&str] = &["Current Settings", "---", "Read Only"];
const EFFECTS: &[&str] = &["Current Settings", "---", "All On", "All Off"];
const SOLO: &[&str] = &["Current Settings", "---", "All Off"];
const GUIDES: &[&str] = &["Current Settings", "---", "All Off"];
const DEPTH: &[&str] = &[
    "Current Settings",
    "---",
    "8 bits per channel",
    "16 bits per channel",
    "32 bits per channel",
];
const BLENDING: &[&str] = &[
    "Current Settings",
    "---",
    "On for Checked Layers",
    "Off for All Layers",
];
const FIELD_RENDER: &[&str] = &["Off", "Upper Field First", "Lower Field First"];

/// `frame` as AE shows it in the comp (its start timecode applied).
fn shown(info: &CompInfo, frame: i64) -> String {
    let start = info.frame_rate.time_to_frame(info.display_start);
    bae_ui::widgets::timecode(frame + start, info.frame_rate.as_f64())
}

/// The open Custom Time Span dialog: Start, End and Duration as timecode.
#[derive(Clone, Debug)]
struct CustomSpan {
    start: String,
    end: String,
    duration: String,
    focused: bool,
}

impl CustomSpan {
    fn new(info: &CompInfo, start: i64, end: i64) -> Self {
        CustomSpan {
            start: shown(info, start),
            end: shown(info, end),
            duration: crate::common::duration_code(
                info,
                info.frame_rate.frame_to_time(end - start + 1),
            ),
            focused: false,
        }
    }

    /// The comp frame a typed timecode names (`None` when it does not parse).
    fn frame(info: &CompInfo, text: &str) -> Option<i64> {
        let start = info.frame_rate.time_to_frame(info.display_start);
        fields::parse_timecode(text.trim(), info.frame_rate.as_f64(), false).map(|f| f - start)
    }

    /// The span typed: Start and End, or Start and Duration when only the
    /// duration was edited.
    fn span(&self, info: &CompInfo) -> Option<(i64, i64)> {
        let last = info.frame_count() - 1;
        let s = Self::frame(info, &self.start)?.clamp(0, last);
        let e = Self::frame(info, &self.end)?.clamp(s, last);
        Some((s, e))
    }

    /// Draws it; `Some(Some(span))` on OK, `Some(None)` on Cancel.
    fn ui(&mut self, ctx: &egui::Context, info: &CompInfo) -> Option<Option<(i64, i64)>> {
        let id = Id::new("bae-ui-motion.custom-time-span");
        let fps = info.frame_rate.as_f64();
        let base = fields::timecode_base(fps);
        let shown = dialog::window(ctx, id, tr("Custom Time Span"), |ui| {
            ui.set_width(326.0);
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let mut edited = None;
            for (i, title) in [tr("Start"), tr("End"), tr("Duration")]
                .into_iter()
                .enumerate()
            {
                if i > 0 {
                    ui.add_space(13.0);
                }
                dialog::group_box(ui, GroupTitle::Text(title), |ui| {
                    dialog::line(ui, 19.0, |ui| {
                        let text = match i {
                            0 => &mut self.start,
                            1 => &mut self.end,
                            _ => &mut self.duration,
                        };
                        let mut focused = i > 0 || self.focused;
                        dialog::at_x(ui, 1.0);
                        let r = fields::name_field(ui, id.with(i), text, 78.0, title, &mut focused);
                        if i == 0 {
                            self.focused = focused;
                        }
                        if r.changed() {
                            edited = Some(i);
                        }
                        dialog::at_x(ui, 86.0);
                        let frames = if i == 2 {
                            fields::parse_timecode(text.trim(), fps, false)
                        } else {
                            Self::frame(info, text)
                        };
                        let is = frames.map_or_else(String::new, |f| {
                            if i == 2 {
                                crate::common::duration_code(info, info.frame_rate.frame_to_time(f))
                            } else {
                                shown(info, f)
                            }
                        });
                        ui.label(
                            tr("is {time}  Base {base}")
                                .replace("{time}", &is)
                                .replace("{base}", &base.to_string()),
                        );
                    });
                });
            }
            // Start or End typed: Duration follows; Duration typed: End.
            match edited {
                Some(2) => {
                    if let (Some(s), Some(d)) = (
                        Self::frame(info, &self.start),
                        fields::parse_timecode(self.duration.trim(), fps, false),
                    ) {
                        self.end = shown(info, s + d.max(1) - 1);
                    }
                }
                Some(_) => {
                    if let Some((s, e)) = self.span(info) {
                        self.duration = crate::common::duration_code(
                            info,
                            info.frame_rate.frame_to_time(e - s + 1),
                        );
                    }
                }
                None => {}
            }
            ui.add_space(5.0);
            dialog::buttons(ui, self.span(info).is_some())
        });
        match shown {
            Some(Outcome::Ok) => Some(self.span(info)),
            Some(Outcome::Cancel) => Some(None),
            Some(Outcome::None) => None,
            None => dialog::closed_by_title_bar(ctx, id).then_some(None),
        }
    }
}

/// The work area as comp frames (inclusive), as the queue adds items.
fn work_area(info: &CompInfo) -> (i64, i64) {
    let rate = info.frame_rate;
    let start = rate.time_to_frame(info.work_area.start);
    (
        start,
        (rate.time_to_frame(info.work_area.end) - 1).max(start),
    )
}

/// QuickTime is a container; the video codec is a separate output setting
/// (AE's order: Animation first).
const QT_CODECS: [(ExportFormat, &str); 6] = [
    (ExportFormat::QuickTimeAnimation, "Animation"),
    (ExportFormat::ProRes422, "Apple ProRes 422"),
    (ExportFormat::ProRes, "Apple ProRes 422 HQ"),
    (ExportFormat::ProRes4444, "Apple ProRes 4444"),
    (ExportFormat::QuickTimeH264, "H.264"),
    (ExportFormat::QuickTimeHevc, "HEVC"),
];

/// The QuickTime codecs this system can write.
fn qt_codecs() -> Vec<(ExportFormat, &'static str)> {
    QT_CODECS
        .into_iter()
        .filter(|(f, _)| render_queue::ui_format_available(*f))
        .collect()
}

/// What BAE writes for an entry of AE 26's Output Module ▸ Format menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AeFormat {
    /// A format BAE does not write (greyed).
    Missing,
    /// One BAE format.
    Is(ExportFormat),
    /// QuickTime: the codec is chosen in its Format Options.
    QuickTime,
}

/// AE 26's Format menu (macOS; Windows adds AVI after AIFF).
const AE_FORMATS: &[(&str, AeFormat)] = &[
    ("AIFF", AeFormat::Missing),
    #[cfg(windows)]
    ("AVI", AeFormat::Missing),
    ("DPX/Cineon Sequence", AeFormat::Missing),
    ("H.264", AeFormat::Is(ExportFormat::H264)),
    ("IFF Sequence", AeFormat::Missing),
    ("JPEG Sequence", AeFormat::Missing),
    ("MP3", AeFormat::Missing),
    ("OpenEXR Sequence", AeFormat::Is(ExportFormat::Exr)),
    ("PNG Sequence", AeFormat::Is(ExportFormat::Png)),
    ("Photoshop Sequence", AeFormat::Missing),
    ("QuickTime", AeFormat::QuickTime),
    ("Radiance Sequence", AeFormat::Missing),
    ("SGI Sequence", AeFormat::Missing),
    ("TIFF Sequence", AeFormat::Is(ExportFormat::Tiff)),
    ("Targa Sequence", AeFormat::Missing),
    ("WAV", AeFormat::Is(ExportFormat::Wav)),
];

/// The Format menu entry of `format`.
fn ae_format_label(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Png => "PNG Sequence",
        ExportFormat::Tiff => "TIFF Sequence",
        ExportFormat::Exr => "OpenEXR Sequence",
        ExportFormat::Wav => "WAV",
        ExportFormat::H264 => "H.264",
        ExportFormat::Hevc => "HEVC",
        _ => "QuickTime",
    }
}

/// The Format menu for an output now in `current`: each entry's label and
/// the format picking it switches to (`None`: greyed). BAE's own HEVC movie,
/// not in AE's menu, is listed after H.264 while the output uses it.
fn format_menu(current: ExportFormat) -> Vec<(&'static str, Option<ExportFormat>)> {
    let quicktime = if current.is_quicktime() {
        Some(current)
    } else {
        qt_codecs().first().map(|(f, _)| *f)
    };
    let mut out = Vec::new();
    for &(label, format) in AE_FORMATS {
        let target = match format {
            AeFormat::Missing => None,
            AeFormat::Is(f) => Some(f).filter(|f| render_queue::ui_format_available(*f)),
            AeFormat::QuickTime => quicktime,
        };
        out.push((label, target));
        if label == "H.264" && current == ExportFormat::Hevc {
            out.push(("HEVC", Some(ExportFormat::Hevc)));
        }
    }
    out
}

/// AE's Depth menu (a separator after Floating Point+).
const DEPTHS: [&str; 9] = [
    "256 Colors",
    "Millions of Colors",
    "Millions of Colors+",
    "Trillions of Colors",
    "Trillions of Colors+",
    "Floating Point",
    "Floating Point+",
    "256 Grays",
    "Floating Point Gray",
];

/// The [`DEPTHS`] entry of `bits` per channel ("+": with alpha; OpenEXR is
/// Floating Point whatever its 32-bit float option).
fn depth_index(format: ExportFormat, channels: Channels, bits: u8) -> usize {
    let alpha = usize::from(channels == Channels::RgbAlpha);
    match (format, bits) {
        (ExportFormat::Exr, _) | (_, 32) => 5 + alpha,
        (_, 16) => 3 + alpha,
        _ => 1 + alpha,
    }
}

/// The depths offered for `format` and `channels` ([`DEPTHS`] index, bits),
/// as AE 26 enables them.
fn depth_choices(format: ExportFormat, channels: Channels) -> Vec<(usize, u8)> {
    let bits = render_queue::depths(format);
    let mut out: Vec<(usize, u8)> = Vec::new();
    for &b in bits {
        let at = depth_index(format, channels, b);
        if !out.iter().any(|(i, _)| *i == at) {
            out.push((at, b));
        }
    }
    out
}

/// Whether the output is sound only (its Video Output is off).
fn audio_only(format: ExportFormat) -> bool {
    format == ExportFormat::Wav
}

/// Whether the output can carry sound.
fn has_audio(format: ExportFormat) -> bool {
    !format.is_image()
}

/// Which Format Options dialog a format has.
fn video_options(format: ExportFormat) -> Option<SubDialog> {
    match format {
        ExportFormat::H264 | ExportFormat::Hevc => Some(SubDialog::H264 { tab: 0 }),
        ExportFormat::Tiff => Some(SubDialog::Tiff),
        ExportFormat::Png => Some(SubDialog::Png),
        ExportFormat::Exr => Some(SubDialog::Exr),
        f if f.is_quicktime() => Some(SubDialog::QuickTime { tab: 0 }),
        _ => None,
    }
}

/// Which Format Options dialog the Audio Output group's button opens.
fn audio_options(format: ExportFormat) -> Option<SubDialog> {
    match format {
        ExportFormat::H264 | ExportFormat::Hevc => Some(SubDialog::H264 { tab: 1 }),
        ExportFormat::Wav => Some(SubDialog::Wav),
        f if f.is_quicktime() => Some(SubDialog::QuickTime { tab: 1 }),
        _ => None,
    }
}

/// A bit rate as AE prints it ("15", "2.5").
fn mbps(rate: f64) -> String {
    let s = format!("{rate:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The line under Format Options... (AE: "VBR, Target 15 Mbps", the
/// QuickTime codec).
fn format_summary(format: ExportFormat, bit_rate: f64) -> String {
    if format.is_quicktime() {
        qt_codecs()
            .into_iter()
            .chain(QT_CODECS)
            .find(|(f, _)| *f == format)
            .map(|(_, name)| tr(name).to_owned())
            .unwrap_or_default()
    } else if render_queue::has_bit_rate(format) {
        tr("VBR, Target {rate} Mbps").replace("{rate}", &mbps(bit_rate))
    } else {
        String::new()
    }
}

/// `tr` for a string whose Chinese differs from the same English elsewhere
/// (keys start with "om:", which English drops).
fn tr_om(key: &'static str) -> &'static str {
    let t = tr(key);
    t.strip_prefix("om:").unwrap_or(t)
}

/// A Format Options dialog over Output Module Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SubDialog {
    /// H.264 Options (tabs Video, Audio, Multiplexer).
    H264 { tab: usize },
    /// QuickTime Options (tabs Video, Audio).
    QuickTime { tab: usize },
    /// TIFF Options.
    Tiff,
    /// PNG Options.
    Png,
    /// OpenEXR Options.
    Exr,
    /// WAV Options (one tab, Audio).
    Wav,
}

/// What a template's Output Module Settings show as its size (AE).
const TEMPLATE_SIZE: [u32; 2] = [320, 240];

/// Post-Render Action ▸ Set Proxy (after None, a separator, Import and
/// Import & Replace Usage).
const POST_SET_PROXY: usize = 3;

/// The open Output Module Settings dialog.
#[derive(Clone, Debug)]
pub struct OutputModule {
    item: u64,
    module: usize,
    comp: PrimPath,
    /// Edit ▸ Templates: the template's name (no queue item or comp).
    template: Option<String>,
    resolution: QueueResolution,
    /// The first frame rendered (Starting # with Use Comp Frame Number).
    first: i64,
    o: Opts,
    channels: Channels,
    /// Color: Straight (Unmatted).
    straight: bool,
    /// Starting # when Use Comp Frame Number is off.
    start: Option<i64>,
    /// Resize and Crop.
    geo: render_queue::OutputGeometry,
    /// The comp's size and its viewer's region of interest ([left, top,
    /// right, bottom], comp pixels), for Use Region of Interest.
    comp_size: [u32; 2],
    roi: Option<[f64; 4]>,
    /// Post-Render Action.
    post: usize,
    /// Main Options / Color.
    tab: usize,
    /// The open Format Options dialog and what it edits, kept apart until
    /// its OK.
    sub: Option<(SubDialog, Opts)>,
}

/// What the Format Options dialogs edit.
#[derive(Clone, Debug, PartialEq)]
struct Opts {
    format: ExportFormat,
    bit_rate: f64,
    pcm_audio: bool,
    /// Bits per channel (OpenEXR: its 32-bit float option).
    bits: u8,
    /// TIFF LZW, the OpenEXR compression; `None`: the format's default.
    compression: Option<String>,
    /// Output Audio, rate, bits, channels.
    audio: render_queue::QueueAudio,
}

impl Opts {
    /// A new format: its default depth and compression; a sound file always
    /// writes sound.
    fn set_format(&mut self, format: ExportFormat) {
        if format == ExportFormat::Wav {
            self.audio.output = render_queue::OutputAudio::On;
        } else if self.format == ExportFormat::Wav {
            self.audio.output = render_queue::OutputAudio::Auto;
        }
        self.format = format;
        self.bits = render_queue::default_bits(format);
        self.compression = None;
    }

    /// The OpenEXR compression (its index in [`render_queue::EXR_COMPRESSIONS`]).
    fn exr_compression(&self) -> usize {
        let name = self
            .compression
            .as_deref()
            .unwrap_or(render_queue::DEFAULT_EXR_COMPRESSION);
        render_queue::EXR_COMPRESSIONS
            .iter()
            .position(|(_, n)| *n == name)
            .unwrap_or(4)
    }
}

impl OutputModule {
    pub(crate) fn new(queue: &SharedRenderQueue, item: u64, module: usize) -> Option<Self> {
        let q = queue.lock();
        let it = q.items().iter().find(|i| i.id == item)?;
        let out = it.outputs.get(module)?;
        Some(OutputModule {
            item,
            module,
            comp: it.comp.clone(),
            template: None,
            resolution: it.resolution,
            first: it.start,
            o: Opts {
                format: out.format,
                bit_rate: out.bit_rate_mbps,
                pcm_audio: out.pcm_audio,
                bits: out.bits,
                compression: out.compression.clone(),
                audio: out.audio,
            },
            channels: out.channels,
            straight: out.straight,
            start: out.start_number,
            geo: out.geometry.clone(),
            comp_size: [0; 2],
            roi: None,
            post: if it.set_proxy.is_some() {
                POST_SET_PROXY
            } else {
                0
            },
            tab: 0,
            sub: None,
        })
    }

    /// Output Module Settings on template `name` with `out`'s settings
    /// (Edit ▸ Templates ▸ New… / Edit…).
    pub(crate) fn for_template(name: &str, out: &render_queue::QueueOutput) -> Self {
        OutputModule {
            item: 0,
            module: 0,
            comp: PrimPath::root(),
            template: Some(name.to_owned()),
            resolution: QueueResolution::Full,
            first: 0,
            o: Opts {
                format: out.format,
                bit_rate: out.bit_rate_mbps,
                pcm_audio: out.pcm_audio,
                bits: out.bits,
                compression: out.compression.clone(),
                audio: out.audio,
            },
            channels: out.channels,
            straight: out.straight,
            start: None,
            geo: out.geometry.clone(),
            comp_size: [0; 2],
            roi: None,
            post: 0,
            tab: 0,
            sub: None,
        }
    }

    /// The dialog on a template: `Some(true)` on OK (then
    /// [`OutputModule::write`] the settings), `Some(false)` on Cancel,
    /// `None` while it is open.
    pub(crate) fn template_ui(&mut self, ctx: &egui::Context) -> Option<bool> {
        let id = Id::new("bae-ui-motion.output-module");
        let sub_open = self.sub.is_some();
        self.sub_ui(ctx, None, None);
        let shown = dialog::window(ctx, id, tr("Output Module Settings"), |ui| {
            self.body(ui, None)
        });
        if sub_open {
            return None;
        }
        match shown {
            Some(Outcome::Ok) => Some(true),
            Some(Outcome::Cancel) => Some(false),
            Some(Outcome::None) => None,
            None => dialog::closed_by_title_bar(ctx, id).then_some(false),
        }
    }

    /// The open Format Options dialog over this one: drawn first, it takes
    /// Enter and Esc.
    fn sub_ui(&mut self, ctx: &egui::Context, size: Option<[u32; 2]>, fps: Option<f64>) {
        if let Some((sub, opts)) = &mut self.sub {
            let done = sub_dialog(ctx, sub, opts, size, fps);
            let picked = opts.clone();
            match done {
                Some(true) => {
                    self.o = picked;
                    if !render_queue::supports_alpha(self.o.format) {
                        self.channels = Channels::Rgb;
                    }
                    self.sub = None;
                }
                Some(false) => self.sub = None,
                None => {}
            }
        }
    }

    /// The settings as set on `it`.
    pub(crate) fn write(&self, it: &mut render_queue::QueueOutput) {
        let o = &self.o;
        if it.format != o.format {
            it.set_format(o.format);
        }
        it.channels = if render_queue::supports_alpha(o.format) {
            self.channels
        } else {
            Channels::Rgb
        };
        it.pcm_audio = o.pcm_audio;
        it.bit_rate_mbps = o.bit_rate;
        it.bits = if render_queue::depths(o.format).contains(&o.bits) {
            o.bits
        } else {
            render_queue::default_bits(o.format)
        };
        it.compression = o.compression.clone();
        it.straight = self.straight;
        it.start_number = self.start.filter(|_| o.format.is_image());
        it.geometry = self.geo.clone();
        // A template resized without a size typed: the 320 × 240 shown.
        if self.template.is_some() && it.geometry.resize && it.geometry.size.is_none() {
            it.geometry.size = Some(TEMPLATE_SIZE);
        }
        it.audio = o.audio;
        if !render_queue::audio_rates(o.format, o.pcm_audio).contains(&o.audio.rate) {
            it.audio.rate = 48_000;
        }
    }

    pub(crate) fn ui(
        &mut self,
        ctx: &egui::Context,
        cx: &PanelContext<'_>,
        session: &crate::session::SharedSession,
    ) -> bool {
        let id = Id::new("bae-ui-motion.output-module");
        let info = query::comp_info(cx.stage, &self.comp);
        self.comp_size = info.as_ref().map_or([0; 2], |i| [i.width, i.height]);
        self.roi = session
            .lock()
            .roi
            .clone()
            .filter(|(comp, _)| *comp == self.comp)
            .map(|(_, r)| r);
        let size = info.as_ref().map(|info| {
            let factor = crate::viewer::comp_resolution(cx.stage, &self.comp);
            self.resolution
                .resolve(factor)
                .scaled_size(info.width, info.height)
        });
        let fps = info.as_ref().map(|i| i.frame_rate.as_f64());
        let sub_open = self.sub.is_some();
        self.sub_ui(ctx, size, fps);
        let shown = dialog::window(ctx, id, tr("Output Module Settings"), |ui| {
            self.body(ui, size)
        });
        if sub_open {
            return true;
        }
        match shown {
            Some(Outcome::Ok) => {
                let queue = render_queue::shared(cx.resources);
                let mut q = queue.lock();
                if let Some(item) = q.item_mut(self.item) {
                    item.set_proxy = (self.post == POST_SET_PROXY).then(|| item.comp.clone());
                    if let Some(it) = item.outputs.get_mut(self.module) {
                        self.write(it);
                    }
                }
                false
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    /// Main Options / Color, laid out at AE 26's positions (window 625 ×
    /// 749 pt, group boxes 40 pt in).
    fn body(&mut self, ui: &mut Ui, size: Option<[u32; 2]>) -> Outcome {
        ui.set_width(585.0);
        dialog::tabs(ui, &mut self.tab, &[tr("Main Options"), tr("Color")]);
        ui.add_space(12.0);
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 20,
                right: 10,
                top: 0,
                bottom: 0,
            })
            .show(ui, |ui| {
                ui.set_min_height(594.0);
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                if self.tab == 0 {
                    self.main_options(ui, size);
                } else {
                    self.color_tab(ui);
                }
            });
        dialog::buttons(ui, true)
    }

    fn main_options(&mut self, ui: &mut Ui, size: Option<[u32; 2]>) {
        let menu = format_menu(self.o.format);
        let movie = !self.o.format.is_image();
        let template = self.template.as_ref().map(|name| {
            tr("Output Module \"{name}\"").replace("{name}", name)
        });
        let title = template.as_deref().map_or(GroupTitle::None, GroupTitle::Text);
        // A template keeps no Post-Render Action.
        let set_proxy = if self.template.is_none() {
            Choice::Item(tr("Set Proxy"))
        } else {
            Choice::Disabled(tr("Set Proxy"))
        };
        dialog::group_box(ui, title, |ui| {
            dialog::line(ui, 24.0, |ui| {
                dialog::label_to(ui, 97.0, tr("Format:"));
                dialog::at_x(ui, 105.0);
                let choices: Vec<Choice<'_>> = menu
                    .iter()
                    .map(|(label, target)| {
                        if target.is_some() {
                            Choice::Item(tr(label))
                        } else {
                            Choice::Disabled(tr(label))
                        }
                    })
                    .collect();
                let current = ae_format_label(self.o.format);
                let mut i = menu.iter().position(|(l, _)| *l == current).unwrap_or(0);
                if dialog::dropdown(ui, "om-format", &mut i, &choices, 200.0).changed()
                    && let Some(Some(format)) = menu.get(i).map(|e| e.1)
                {
                    self.o.set_format(format);
                    if !render_queue::supports_alpha(format) {
                        self.channels = Channels::Rgb;
                    }
                    // AE asks for the TIFF options as soon as TIFF is picked.
                    if format == ExportFormat::Tiff {
                        self.sub = Some((SubDialog::Tiff, self.o.clone()));
                    }
                }
                dialog::at_x(ui, 315.0);
                dialog::fixed_check(ui, movie, tr("Include Project Link"));
            });
            ui.add_space(5.0);
            dialog::line(ui, 24.0, |ui| {
                dialog::label_to(ui, 97.0, tr("Post-Render Action:"));
                dialog::at_x(ui, 105.0);
                dialog::dropdown(
                    ui,
                    "om-post",
                    &mut self.post,
                    &[
                        Choice::Item(tr("None")),
                        Choice::Separator,
                        Choice::Disabled(tr("Import")),
                        Choice::Disabled(tr("Import & Replace Usage")),
                        set_proxy,
                    ],
                    200.0,
                );
                dialog::at_x(ui, 315.0);
                dialog::fixed_check(ui, false, tr("Include Source XMP Metadata"));
            });
        });
        ui.add_space(13.0);
        let video = !audio_only(self.o.format);
        dialog::group_box(
            ui,
            GroupTitle::FixedCheck(tr("Video Output"), video),
            |ui| {
                self.video_output(ui, size);
            },
        );
        ui.add_space(10.0);
        self.audio_output(ui);
    }

    fn video_output(&mut self, ui: &mut Ui, size: Option<[u32; 2]>) {
        // A template has no rendered size: AE shows 320 × 240.
        let template = self.template.is_some();
        let [w, h] = size.unwrap_or(if template { TEMPLATE_SIZE } else { [0, 0] });
        let format = self.o.format;
        dialog::line(ui, 24.0, |ui| {
            dialog::label_to(ui, 97.0, tr("Channels:"));
            dialog::at_x(ui, 105.0);
            let alpha = render_queue::supports_alpha(format);
            let item = |on: bool, label| {
                if on {
                    Choice::Item(label)
                } else {
                    Choice::Disabled(label)
                }
            };
            let choices = [
                Choice::Item("RGB"),
                item(alpha, "Alpha"),
                item(alpha, "RGB + Alpha"),
            ];
            let mut i = match self.channels {
                Channels::Rgb => 0,
                Channels::Alpha => 1,
                Channels::RgbAlpha => 2,
            };
            if dialog::dropdown(ui, "om-channels", &mut i, &choices, 180.0).changed() {
                self.channels = [Channels::Rgb, Channels::Alpha, Channels::RgbAlpha][i];
            }
            dialog::at_x(ui, 373.0);
            let options = video_options(format);
            if dialog::enabled_ui(ui, options.is_some(), |ui| {
                dialog::button(ui, tr("Format Options..."), 119.0)
            })
            .clicked()
                && let Some(sub) = options
            {
                self.sub = Some((sub, self.o.clone()));
            }
        });
        ui.add_space(5.0);
        dialog::line(ui, 24.0, |ui| {
            dialog::label_to(ui, 97.0, tr("Depth:"));
            dialog::at_x(ui, 105.0);
            let offered = depth_choices(format, self.channels);
            let current = depth_index(format, self.channels, self.o.bits);
            let mut choices: Vec<Choice<'_>> = DEPTHS
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    if offered.iter().any(|(at, _)| *at == i) {
                        Choice::Item(tr(d))
                    } else {
                        Choice::Disabled(tr(d))
                    }
                })
                .collect();
            choices.insert(7, Choice::Separator);
            // The separator shifts the later entries by one.
            let shown = |i: usize| if i >= 7 { i + 1 } else { i };
            let mut picked = shown(current);
            if dialog::dropdown(ui, "om-depth", &mut picked, &choices, 180.0).changed() {
                let index = if picked > 7 { picked - 1 } else { picked };
                if let Some((_, bits)) = offered.iter().find(|(at, _)| *at == index) {
                    // OpenEXR's Floating Point keeps its 32-bit float option.
                    if format != ExportFormat::Exr {
                        self.o.bits = *bits;
                    }
                }
            }
            dialog::at_x(ui, 372.0);
            ui.label(format_summary(format, self.o.bit_rate));
        });
        ui.add_space(5.0);
        dialog::line(ui, 24.0, |ui| {
            dialog::label_to(ui, 97.0, tr("Color:"));
            dialog::at_x(ui, 105.0);
            let fixed = render_queue::fixed_straight(format, self.channels);
            let straight = fixed.unwrap_or(self.straight);
            let choices = [
                Choice::Item(tr("Straight (Unmatted)")),
                Choice::Item(tr("Premultiplied (Matted)")),
            ];
            let mut i = usize::from(!straight);
            if dialog::enabled_ui(ui, fixed.is_none(), |ui| {
                dialog::dropdown(ui, "om-color", &mut i, &choices, 180.0)
            })
            .changed()
            {
                self.straight = i == 0;
            }
        });
        ui.add_space(5.0);
        // A template numbers frames from the comp's.
        let sequence = format.is_image() && !template;
        dialog::line(ui, 24.0, |ui| {
            let numbering = sequence && self.start.is_some();
            dialog::enabled_ui(ui, numbering, |ui| {
                dialog::label_to(ui, 97.0, tr("Starting #:"));
            });
            dialog::at_x(ui, 106.0);
            if numbering {
                let mut n = self.start.unwrap_or(self.first) as f64;
                if hot(ui, &mut n, -9_999_999.0..=99_999_999.0, tr("Starting #:")).changed() {
                    self.start = Some(n.round() as i64);
                }
            } else {
                dialog::enabled_ui(ui, false, |ui| {
                    ui.label(if sequence {
                        self.first.to_string()
                    } else {
                        "0".to_owned()
                    })
                });
            }
            dialog::at_x(ui, 172.0);
            let mut comp_numbers = self.start.is_none();
            if dialog::enabled_ui(ui, sequence, |ui| {
                bae_ui::widgets::checkbox(ui, &mut comp_numbers, tr("Use Comp Frame Number"))
            })
            .changed()
            {
                self.start = (!comp_numbers).then_some(self.first);
            }
        });
        ui.add_space(12.0);
        let ratio = aspect_text(w, h);
        let roi = self.roi_edges();
        let comp_size = self.comp_size;
        let g = &mut self.geo;
        let size = g.size.unwrap_or([w, h]);
        // AE greys a group while it is off and keeps its values.
        let (resize_on, crop_on) = (g.resize, g.crop);
        let mut resize = g.resize;
        dialog::group_box(ui, GroupTitle::Check(tr("Resize"), &mut resize), |ui| {
            dialog::enabled_ui(ui, resize_on, |ui| {
                dialog::line(ui, 18.0, |ui| {
                    column_title(ui, 95.0, tr("Width"));
                    column_title(ui, 179.0, tr("Height"));
                    dialog::at_x(ui, 235.0);
                    bae_ui::widgets::checkbox(ui, &mut g.lock_aspect, &ratio);
                });
                ui.add_space(10.0);
                dialog::line(ui, 18.0, |ui| {
                    if template {
                        return;
                    }
                    dialog::label_to(ui, 85.0, tr("Rendering at:"));
                    dialog::at_x(ui, 96.0);
                    ui.label(w.to_string());
                    dialog::at_x(ui, 162.0);
                    ui.label("x");
                    dialog::at_x(ui, 179.0);
                    ui.label(h.to_string());
                });
                ui.add_space(1.0);
                dialog::line(ui, 24.0, |ui| {
                    dialog::label_to(ui, 85.0, tr("Resize to:"));
                    dialog::at_x(ui, 96.0);
                    let [mut rw, mut rh] = size.map(f64::from);
                    let across = hot(ui, &mut rw, 1.0..=30_000.0, tr("Width")).changed();
                    dialog::at_x(ui, 162.0);
                    ui.label("x");
                    dialog::at_x(ui, 179.0);
                    let down = hot(ui, &mut rh, 1.0..=30_000.0, tr("Height")).changed();
                    if across || down {
                        g.size = Some(locked_size(
                            [rw, rh],
                            [w, h],
                            g.lock_aspect.then_some(across),
                        ));
                        g.preset = None;
                    }
                    dialog::at_x(ui, 245.0);
                    // Custom, then the Composition Settings presets.
                    let menu = super::comp_settings::preset_menu();
                    let mut choices = vec![Choice::Item(tr("Custom")), Choice::Separator];
                    choices.extend(menu.iter().map(|e| match e {
                        Some((label, _)) => Choice::Item(label.as_str()),
                        None => Choice::Separator,
                    }));
                    let mut i = g.preset.map_or(0, |p| p + 2);
                    if dialog::dropdown(ui, "om-resize-preset", &mut i, &choices, 270.0).changed() {
                        g.preset = i.checked_sub(2);
                        if let Some(Some((_, size))) = g.preset.and_then(|p| menu.get(p)) {
                            g.size = Some(*size);
                        }
                    }
                });
                ui.add_space(3.0);
                dialog::line(ui, 24.0, |ui| {
                    let percent = |part: u32, whole: u32| {
                        format!("{:.2}", f64::from(part) * 100.0 / f64::from(whole.max(1)))
                    };
                    if !template {
                        dialog::label_to(ui, 85.0, tr("Resize %:"));
                        if resize_on {
                            dialog::at_x(ui, 96.0);
                            ui.label(percent(size[0], w));
                        }
                        dialog::at_x(ui, 162.0);
                        ui.label("x");
                        if resize_on {
                            dialog::at_x(ui, 179.0);
                            ui.label(percent(size[1], h));
                        }
                    }
                    dialog::label_to(ui, 406.0, tr("Resize Quality:"));
                    dialog::at_x(ui, 415.0);
                    let mut q = usize::from(g.high_quality);
                    if dialog::dropdown(
                        ui,
                        "om-resize-quality",
                        &mut q,
                        &[Choice::Item(tr("Low")), Choice::Item(tr("High"))],
                        100.0,
                    )
                    .changed()
                    {
                        g.high_quality = q == 1;
                    }
                });
            });
        });
        g.resize = resize;
        ui.add_space(13.0);
        let resized = if resize_on { size } else { [w, h] };
        let mut crop = g.crop;
        dialog::group_box(ui, GroupTitle::Check(tr("Crop"), &mut crop), |ui| {
            dialog::enabled_ui(ui, crop_on, |ui| {
                dialog::line(ui, 24.0, |ui| {
                    dialog::at_x(ui, 22.0);
                    // A template has no comp viewer to take the region from.
                    if dialog::enabled_ui(ui, !template, |ui| {
                        bae_ui::widgets::checkbox(ui, &mut g.roi, tr("Use Region of Interest"))
                    })
                    .changed()
                        && g.roi
                    {
                        g.edges = roi.map_or([0; 4], |r| scaled_edges(r, comp_size, resized));
                    }
                    if template {
                        return;
                    }
                    let [top, left, bottom, right] = if crop_on { g.edges } else { [0; 4] };
                    let fw = i64::from(resized[0]) - i64::from(left) - i64::from(right);
                    let fh = i64::from(resized[1]) - i64::from(top) - i64::from(bottom);
                    dialog::at_x(ui, 223.0);
                    ui.label(
                        tr("Final Size: {w} x {h}")
                            .replace("{w}", &fw.max(0).to_string())
                            .replace("{h}", &fh.max(0).to_string()),
                    );
                });
                ui.add_space(9.0);
                dialog::line(ui, 18.0, |ui| {
                    // Use Region of Interest sets the edges.
                    if g.roi && ui.is_enabled() {
                        ui.disable();
                    }
                    for (i, (label, x, value_x)) in [
                        ("Top:", 0.0, 31.0),
                        ("Left:", 119.0, 150.0),
                        ("Bottom:", 239.0, 287.0),
                        ("Right:", 375.0, 413.0),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        dialog::at_x(ui, x);
                        ui.label(tr(label));
                        dialog::at_x(ui, value_x);
                        let mut v = f64::from(g.edges[i]);
                        if hot(ui, &mut v, -30_000.0..=30_000.0, tr(label)).changed() {
                            g.edges[i] = v.round() as i32;
                        }
                    }
                });
            });
        });
        g.crop = crop;
    }

    /// The comp viewer's region of interest as Crop edges ([top, left,
    /// bottom, right], comp pixels), when it has one.
    fn roi_edges(&self) -> Option<[f64; 4]> {
        let [l, t, r, b] = self.roi?;
        let [cw, ch] = self.comp_size.map(f64::from);
        Some([t, l, ch - b, cw - r])
    }

    fn audio_output(&mut self, ui: &mut Ui) {
        use render_queue::OutputAudio;
        let format = self.o.format;
        let audio = has_audio(format);
        let only = audio_only(format);
        let mut a = self.o.audio;
        let mut open_sub = None;
        let rates = render_queue::audio_rates(format, self.o.pcm_audio);
        if !rates.contains(&a.rate) {
            a.rate = 48_000;
        }
        // A sound file always writes sound; a format without any is Off.
        let enabled = |mode: OutputAudio| {
            audio && (!only || mode == OutputAudio::On) || (!audio && mode == OutputAudio::Off)
        };
        let modes = [OutputAudio::On, OutputAudio::Auto, OutputAudio::Off];
        let names = [
            tr("Audio Output On"),
            tr("Audio Output Auto"),
            tr("Audio Output Off"),
        ];
        let labels = modes.map(|m| {
            let name = names[m as usize];
            if enabled(m) {
                Choice::Item(name)
            } else {
                Choice::Disabled(name)
            }
        });
        let shown = if audio { a.output } else { OutputAudio::Off };
        let mut mode = shown as usize;
        let note = match shown {
            OutputAudio::On => {
                tr("A silent audio track will be output if the composition has no audio.")
            }
            OutputAudio::Auto => tr("Audio will be output only if the composition has audio."),
            OutputAudio::Off => "",
        };
        dialog::enabled_ui(ui, audio, |ui| {
            dialog::group_box(
                ui,
                GroupTitle::Dropdown {
                    id_salt: Id::new("om-audio"),
                    selected: &mut mode,
                    choices: &labels,
                    width: 160.0,
                },
                |ui| {
                    dialog::line(ui, 18.0, |ui| ui.label(note));
                    ui.add_space(3.0);
                    dialog::line(ui, 24.0, |ui| {
                        dialog::enabled_ui(ui, shown != OutputAudio::Off, |ui| {
                            if audio {
                                let rate_names: Vec<String> = rates
                                    .iter()
                                    .map(|r| format!("{:.3} kHz", f64::from(*r) / 1000.0))
                                    .collect();
                                let choices: Vec<Choice<'_>> = rate_names
                                    .iter()
                                    .map(|n| Choice::Item(n.as_str()))
                                    .collect();
                                let mut i = rates.iter().position(|r| *r == a.rate).unwrap_or(0);
                                if dialog::dropdown(ui, "om-rate", &mut i, &choices, 90.0).changed()
                                {
                                    a.rate = rates[i];
                                }
                                dialog::at_x(ui, 95.0);
                                let bits = render_queue::AUDIO_BITS;
                                let mut i = bits.iter().position(|b| *b == a.bits).unwrap_or(1);
                                let choices =
                                    [tr("8 Bit"), tr("16 Bit"), tr("32 Bit")].map(Choice::Item);
                                if dialog::dropdown(ui, "om-bits", &mut i, &choices, 90.0).changed()
                                {
                                    a.bits = bits[i];
                                }
                                dialog::at_x(ui, 190.0);
                                let mut i = usize::from(a.channels == 2);
                                let choices = [tr("Mono"), tr("Stereo")].map(Choice::Item);
                                if dialog::dropdown(ui, "om-stereo", &mut i, &choices, 90.0)
                                    .changed()
                                {
                                    a.channels = if i == 0 { 1 } else { 2 };
                                }
                            } else {
                                dialog::fixed_dropdown(ui, "om-rate", "", 90.0);
                                dialog::at_x(ui, 95.0);
                                dialog::fixed_dropdown(ui, "om-bits", "", 90.0);
                                dialog::at_x(ui, 190.0);
                                dialog::fixed_dropdown(ui, "om-stereo", "", 90.0);
                            }
                        });
                        dialog::at_x(ui, 393.0);
                        let sub = audio_options(format);
                        if dialog::enabled_ui(ui, sub.is_some(), |ui| {
                            dialog::button(ui, tr("Format Options..."), 119.0)
                        })
                        .clicked()
                        {
                            open_sub = sub;
                        }
                    });
                },
            );
        });
        if audio && mode != shown as usize && enabled(modes[mode]) {
            a.output = modes[mode];
        }
        self.o.audio = a;
        if let Some(sub) = open_sub {
            self.sub = Some((sub, self.o.clone()));
        }
    }

    fn color_tab(&self, ui: &mut Ui) {
        // BAE has no color management: AE's text for a project with it off.
        dialog::group_box(ui, GroupTitle::Text(tr("Color Space")), |ui| {
            dialog::enabled_ui(ui, false, |ui| {
                dialog::line(ui, 24.0, |ui| {
                    dialog::at_x(ui, 131.0);
                    dialog::fixed_check(
                        ui,
                        false,
                        tr("Preserve RGB (disable color management conversions for this item)"),
                    );
                });
                ui.add_space(12.0);
                dialog::line(ui, 24.0, |ui| {
                    dialog::label_to(ui, 118.0, tr("Output Color Space:"));
                    dialog::at_x(ui, 128.0);
                    dialog::fixed_dropdown(ui, "om-ocs", tr("Working Color Space - None"), 200.0);
                    dialog::at_x(ui, 333.0);
                    dialog::fixed_check(ui, false, tr("Show all"));
                });
                ui.add_space(13.0);
                dialog::line(ui, 24.0, |ui| {
                    dialog::label_to(ui, 118.0, tr("Convert To Linear Light:"));
                    dialog::at_x(ui, 128.0);
                    dialog::fixed_dropdown(ui, "om-linear", tr("On for 32 bpc"), 200.0);
                });
                ui.add_space(12.0);
                dialog::line(ui, 24.0, |ui| {
                    dialog::at_x(ui, 131.0);
                    dialog::fixed_check(ui, false, tr("Embed color space"));
                });
            });
        });
        ui.add_space(13.0);
        let embeds = matches!(self.o.format, ExportFormat::Png | ExportFormat::Tiff)
            || self.o.format.is_quicktime();
        dialog::group_box(ui, GroupTitle::Text(tr("Description")), |ui| {
            ui.set_min_height(374.0);
            for (i, text) in [
                tr("Color management is off. To turn color management on, go to Project Settings."),
                tr("Color values will not be converted because color management is off."),
                if embeds {
                    tr("The output color space will not be embedded.")
                } else {
                    tr("This format does not support embedded profiles.")
                },
            ]
            .into_iter()
            .enumerate()
            {
                if i > 0 {
                    ui.add_space(12.0);
                }
                dialog::line(ui, 18.0, |ui| ui.label(text));
            }
        });
    }
}

/// A column title of Resize's header row at `x`: AE sets it 4 pt lower than
/// the row's Lock checkbox.
fn column_title(ui: &mut Ui, x: f32, text: &str) {
    dialog::at_x(ui, x);
    let ink = ui.visuals().text_color();
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), bae_ui::theme::body(), ink);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(galley.size().x, 18.0), egui::Sense::hover());
    let top = rect.top() + 4.0 + (18.0 - galley.size().y) / 2.0;
    ui.painter()
        .galley(egui::pos2(rect.left(), top), galley, ink);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text));
}

/// AE's whole-number hot text in a dialog: blue, no field underline; grey
/// text in a greyed group.
fn hot(
    ui: &mut Ui,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    label: &str,
) -> egui::Response {
    if !ui.is_enabled() {
        return ui.label(format!("{value:.0}"));
    }
    ui.add(
        bae_ui::widgets::HotNumber::new(value)
            .range(range)
            .label(label),
    )
}

/// The Resize to size typed: with Lock Aspect Ratio (`Some(true)`: the width
/// was typed) the other side follows the rendered frame's ratio.
fn locked_size([w, h]: [f64; 2], [rw, rh]: [u32; 2], lock: Option<bool>) -> [u32; 2] {
    let round = |v: f64| (v.round().max(1.0) as u32).min(30_000);
    match lock {
        Some(true) if rw > 0 => [round(w), round(w * f64::from(rh) / f64::from(rw))],
        Some(false) if rh > 0 => [round(h * f64::from(rw) / f64::from(rh)), round(h)],
        _ => [round(w), round(h)],
    }
}

/// Crop edges ([top, left, bottom, right]) in pixels of a `comp`-sized comp,
/// for its frames written at `frame` pixels.
fn scaled_edges(edges: [f64; 4], comp: [u32; 2], frame: [u32; 2]) -> [i32; 4] {
    let sx = f64::from(frame[0]) / f64::from(comp[0].max(1));
    let sy = f64::from(frame[1]) / f64::from(comp[1].max(1));
    let [t, l, b, r] = edges;
    [t * sy, l * sx, b * sy, r * sx].map(|v| v.round() as i32)
}

/// "Lock Aspect Ratio to 16:9 (1.78)" for a `w` × `h` frame.
fn aspect_text(w: u32, h: u32) -> String {
    fn gcd(a: u32, b: u32) -> u32 {
        if b == 0 { a.max(1) } else { gcd(b, a % b) }
    }
    let g = gcd(w, h);
    let ratio = if h > 0 { w as f64 / h as f64 } else { 1.0 };
    tr_om("om:Lock Aspect Ratio to {w}:{h} ({ratio})")
        .replace("{w}", &(w / g).to_string())
        .replace("{h}", &(h / g).to_string())
        .replace("{ratio}", &format!("{ratio:.2}"))
}

/// Draws the open Format Options dialog; `Some(true)` on OK, `Some(false)`
/// on Cancel. AE's H.264 and QuickTime options are Media Encoder's: export
/// settings with a summary, then tabbed sections; what BAE writes is
/// editable (H.264 bit rate, QuickTime codec and sound), the rest greyed.
fn sub_dialog(
    ctx: &egui::Context,
    sub: &mut SubDialog,
    opts: &mut Opts,
    size: Option<[u32; 2]>,
    fps: Option<f64>,
) -> Option<bool> {
    let id = Id::new("bae-ui-motion.output-module.options");
    let title = match sub {
        SubDialog::H264 { .. } => tr("H.264 Options"),
        SubDialog::QuickTime { .. } => tr("QuickTime Options"),
        SubDialog::Tiff => tr("TIFF Options"),
        SubDialog::Png => tr("PNG Options"),
        SubDialog::Exr => "OpenEXR Options",
        SubDialog::Wav => "WAV Options",
    };
    let [w, h] = size.unwrap_or([0, 0]);
    let fps = mbps(fps.unwrap_or(30.0));
    let shown = dialog::window(ctx, id, title, |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        match sub {
            SubDialog::Tiff => {
                ui.set_width(120.0);
                dialog::line(ui, 24.0, |ui| {
                    let mut lzw = opts.compression.as_deref() == Some("lzw");
                    if bae_ui::widgets::checkbox(ui, &mut lzw, tr("LZW Compression")).changed() {
                        opts.compression = lzw.then(|| "lzw".to_owned());
                    }
                });
                ui.add_space(15.0);
                dialog::line(ui, 24.0, |ui| {
                    dialog::fixed_check(ui, false, tr("IBM PC Byte Order"))
                });
            }
            SubDialog::Png => png_options(ui),
            SubDialog::Exr => exr_options(ui, opts),
            SubDialog::Wav => {
                // Media Encoder's WAV exporter: one Audio tab.
                ui.set_width(430.0);
                dialog::tabs(ui, &mut 0, &[tr("Audio")]);
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.set_min_height(PAGE_H + 176.0);
                    dialog::group_box(ui, GroupTitle::Text(tr("Basic Audio Settings")), |ui| {
                        option_row(ui, 70.0, tr("Audio Codec:"), |ui| {
                            ui.label(tr("Uncompressed"));
                        });
                    });
                });
            }
            SubDialog::H264 { tab } | SubDialog::QuickTime { tab } => {
                let Opts {
                    format,
                    bit_rate: rate,
                    pcm_audio: pcm,
                    ..
                } = opts;
                let h264 = !format.is_quicktime();
                ui.set_width(430.0);
                let video = if h264 {
                    tr("VBR, 1 pass, Target {rate} Mbps").replace("{rate}", &format!("{rate:.2}"))
                } else {
                    format_summary(*format, *rate)
                };
                let audio = if h264 {
                    "AAC, 192 kbps, 48 kHz, Stereo".to_owned()
                } else if *pcm {
                    tr("Uncompressed, 48000 Hz, Stereo, 24 bit").to_owned()
                } else {
                    "AAC, 48000 Hz, Stereo".to_owned()
                };
                dialog::group_box(ui, GroupTitle::Text(tr("Export Settings")), |ui| {
                    dialog::line(ui, 24.0, |ui| {
                        dialog::fixed_check(ui, true, tr("Export Captions"))
                    });
                    ui.add_space(8.0);
                    dialog::group_box(ui, GroupTitle::Text(tr("Summary")), |ui| {
                        let output = format!("{w}x{h} (1.0), {fps} fps, {}", tr("Progressive"));
                        for (i, text) in [output, video, audio].into_iter().enumerate() {
                            dialog::line(ui, 15.0, |ui| {
                                dialog::label_to(ui, 40.0, if i == 0 { tr("Output:") } else { "" });
                                dialog::at_x(ui, 44.0);
                                ui.label(text);
                            });
                        }
                    });
                });
                ui.add_space(16.0);
                let names: &[&str] = if h264 {
                    &[tr("Video"), tr("Audio"), tr("Multiplexer")]
                } else {
                    &[tr("Video"), tr("Audio")]
                };
                dialog::tabs(ui, tab, names);
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.set_min_height(PAGE_H);
                    match (h264, *tab) {
                        (true, 0) => h264_video(ui, rate),
                        (true, 1) => h264_audio(ui),
                        (true, _) => h264_multiplexer(ui),
                        (false, 0) => quicktime_video(ui, format),
                        (false, _) => quicktime_audio(ui, format, pcm),
                    }
                });
            }
        }
        dialog::buttons(ui, true)
    });
    match shown {
        Some(Outcome::Ok) => Some(true),
        Some(Outcome::Cancel) => Some(false),
        Some(Outcome::None) => None,
        None => dialog::closed_by_title_bar(ctx, id).then_some(false),
    }
}

/// One "Label: control" row of the exporter options, the label ending at
/// `label_w`.
fn option_row(ui: &mut Ui, label_w: f32, label: &str, add: impl FnOnce(&mut Ui)) {
    dialog::line(ui, 24.0, |ui| {
        dialog::label_to(ui, label_w, label);
        dialog::at_x(ui, label_w + 8.0);
        add(ui);
    });
}

fn h264_video(ui: &mut Ui, rate: &mut f64) {
    dialog::group_box(ui, GroupTitle::Text(tr("Encoding Settings")), |ui| {
        dialog::enabled_ui(ui, false, |ui| {
            for (i, (label, value)) in [
                (tr("Performance:"), tr("Hardware Encoding")),
                (tr("Profile:"), "Main"),
                (tr("Level:"), "4.1"),
                (tr("HDR Graphics White (Nits):"), "100 (63% HLG, 51% PQ)"),
            ]
            .into_iter()
            .enumerate()
            {
                if i > 0 {
                    ui.add_space(16.0);
                }
                option_row(ui, 140.0, label, |ui| {
                    dialog::fixed_dropdown(ui, label, value, 230.0);
                });
            }
        });
    });
    ui.add_space(12.0);
    dialog::group_box(ui, GroupTitle::Text(tr("Bitrate Settings")), |ui| {
        dialog::enabled_ui(ui, false, |ui| {
            option_row(ui, 140.0, tr("Bitrate Encoding:"), |ui| {
                let _ = bae_ui::widgets::radio(ui, false, "CBR");
                dialog::at_x(ui, 270.0);
                let _ = bae_ui::widgets::radio(ui, true, tr("VBR, 1 pass"));
            });
        });
        ui.add_space(14.0);
        option_row(ui, 140.0, tr("Target Bitrate [Mbps]:"), |ui| {
            ui.add(egui::Slider::new(rate, 1.0..=80.0).show_value(false));
            ui.add_space(8.0);
            super::fields::number(ui, rate, 0.1..=800.0, 2, "", tr("Target Bitrate [Mbps]:"));
        });
    });
    ui.add_space(12.0);
    dialog::group_box(ui, GroupTitle::Text(tr("Advanced Settings")), |ui| {
        dialog::line(ui, 24.0, |ui| {
            dialog::fixed_check(ui, false, tr("Key Frame Distance:"));
        });
    });
    ui.add_space(12.0);
    dialog::group_box(ui, GroupTitle::Text(tr("VR Video")), |ui| {
        dialog::line(ui, 24.0, |ui| {
            dialog::fixed_check(ui, false, tr("Video Is VR"));
        });
    });
}

fn h264_audio(ui: &mut Ui) {
    fixed_group(ui, tr("Audio Format Settings"), |ui| {
        option_row(ui, 70.0, tr("Audio Format:"), |ui| {
            let _ = bae_ui::widgets::radio(ui, true, "AAC");
            dialog::at_x(ui, 240.0);
            let _ = bae_ui::widgets::radio(ui, false, "MPEG");
        });
    });
    ui.add_space(12.0);
    fixed_group(ui, tr("Basic Audio Settings"), |ui| {
        option_row(ui, 70.0, tr("Audio Codec:"), |ui| {
            dialog::fixed_dropdown(ui, "h264-audio-codec", "AAC", 320.0);
        });
    });
    ui.add_space(12.0);
    fixed_group(ui, tr("Bitrate Settings"), |ui| {
        option_row(ui, 70.0, tr("Bitrate [kbps]:"), |ui| {
            dialog::fixed_dropdown(ui, "h264-audio-rate", "192", 320.0);
        });
    });
}

fn h264_multiplexer(ui: &mut Ui) {
    fixed_group(ui, tr("Basic Settings"), |ui| {
        option_row(ui, 120.0, tr("Multiplexer:"), |ui| {
            dialog::fixed_dropdown(ui, "h264-mux", "MP4", 276.0);
        });
        ui.add_space(16.0);
        option_row(ui, 120.0, tr("Stream Compatibility:"), |ui| {
            dialog::fixed_dropdown(ui, "h264-stream", tr("Standard"), 276.0);
        });
    });
}

/// The tab page height of the exporter options (AE's window: 857 pt).
const PAGE_H: f32 = 540.0;

/// AE's PNG Options: what BAE writes (no interlacing, no HDR10 metadata).
fn png_options(ui: &mut Ui) {
    ui.set_width(311.0);
    dialog::line(ui, 24.0, |ui| {
        dialog::label_to(ui, 98.0, tr("Compression:"));
        dialog::at_x(ui, 116.0);
        dialog::dropdown(
            ui,
            "png-compression",
            &mut 0,
            &[Choice::Item(tr("None")), Choice::Disabled(tr("Interlaced"))],
            160.0,
        );
    });
    ui.add_space(8.0);
    dialog::line(ui, 18.0, |ui| {
        dialog::at_x(ui, 34.0);
        dialog::fixed_check(ui, false, "Include HDR10 metadata");
    });
    ui.add_space(10.0);
    fixed_group(ui, "Mastering Display Color Volume", |ui| {
        option_row(ui, 123.0, "Color Primaries:", |ui| {
            dialog::fixed_dropdown(ui, "png-primaries", "P3D65", 160.0);
        });
        ui.add_space(4.0);
        for (label, value) in [
            ("Luminance Min (cd/m^2):", "0"),
            ("Luminance Max (cd/m^2):", "1000"),
        ] {
            ui.add_space(4.0);
            option_row(ui, 123.0, label, |ui| {
                ui.add_space(3.0);
                ui.label(value);
            });
        }
    });
    ui.add_space(9.0);
    fixed_group(ui, "Content Light Levels", |ui| {
        for (label, value) in [("Maximum (cd/m^2):", "1000"), ("Average (cd/m^2):", "200")] {
            option_row(ui, 123.0, label, |ui| {
                ui.add_space(3.0);
                ui.label(value);
            });
        }
    });
}

/// The OpenEXR exporter's options: AE's compressions (Piz by default) and
/// half or 32-bit float; BAE writes RGB, not luminance/chroma.
fn exr_options(ui: &mut Ui, opts: &mut Opts) {
    ui.set_width(250.0);
    dialog::line(ui, 24.0, |ui| {
        dialog::label_to(ui, 115.0, tr("Compression:"));
        dialog::at_x(ui, 121.0);
        let names: Vec<Choice<'_>> = render_queue::EXR_COMPRESSIONS
            .iter()
            .map(|(n, _)| Choice::Item(n))
            .collect();
        let mut i = opts.exr_compression();
        if dialog::dropdown(ui, "exr-compression", &mut i, &names, 100.0).changed() {
            opts.compression = Some(render_queue::EXR_COMPRESSIONS[i].1.to_owned());
        }
    });
    ui.add_space(14.0);
    dialog::line(ui, 24.0, |ui| {
        dialog::at_x(ui, 52.0);
        dialog::fixed_check(ui, false, "Luminance/Chroma");
    });
    ui.add_space(4.0);
    dialog::line(ui, 24.0, |ui| {
        dialog::at_x(ui, 52.0);
        let mut float = opts.bits == 32;
        if bae_ui::widgets::checkbox(ui, &mut float, "32-bit float").changed() {
            opts.bits = if float { 32 } else { 16 };
        }
    });
    dialog::line(ui, 14.0, |ui| {
        dialog::at_x(ui, 73.0);
        ui.label("(not recommended)");
    });
}

fn quicktime_video(ui: &mut Ui, format: &mut ExportFormat) {
    dialog::group_box(ui, GroupTitle::Text(tr("Video Codec")), |ui| {
        option_row(ui, 90.0, tr("Video Codec:"), |ui| {
            let codecs = qt_codecs();
            let names: Vec<Choice<'_>> = codecs.iter().map(|&(_, n)| Choice::Item(tr(n))).collect();
            let mut i = codecs.iter().position(|(f, _)| f == format).unwrap_or(0);
            if dialog::dropdown(ui, "qt-codec", &mut i, &names, 300.0).changed() {
                *format = codecs[i].0;
            }
        });
    });
    ui.add_space(12.0);
    fixed_group(ui, tr("Basic Video Settings"), |ui| {
        option_row(ui, 90.0, tr("Quality:"), |ui| {
            ui.add(egui::Slider::new(&mut 100.0, 0.0..=100.0).show_value(false));
            ui.add_space(8.0);
            ui.label("100");
        });
    });
    ui.add_space(12.0);
    fixed_group(ui, tr("Bitrate Settings"), |ui| {
        dialog::line(ui, 24.0, |ui| {
            dialog::fixed_check(ui, false, tr("Limit data rate to 1,000 kbps"));
        });
    });
    ui.add_space(12.0);
    fixed_group(ui, tr("Advanced Settings"), |ui| {
        dialog::line(ui, 24.0, |ui| {
            dialog::fixed_check(ui, false, tr("Key frame every 1 frames"));
        });
        ui.add_space(8.0);
        dialog::line(ui, 24.0, |ui| {
            dialog::fixed_check(ui, false, tr("Frame Reordering"));
        });
    });
}

/// A titled section whose settings BAE does not have: greyed, its title not
/// (AE).
fn fixed_group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    dialog::group_box(ui, GroupTitle::Text(title), |ui| {
        dialog::enabled_ui(ui, false, add)
    });
}

fn quicktime_audio(ui: &mut Ui, format: &ExportFormat, pcm: &mut bool) {
    dialog::group_box(ui, GroupTitle::Text(tr("Basic Audio Settings")), |ui| {
        option_row(ui, 70.0, tr("Audio Codec:"), |ui| {
            // Animation movies are written by BAE: uncompressed sound only.
            // AAC is BAE's (AE's QuickTime writes uncompressed sound).
            let aac = *format != ExportFormat::QuickTimeAnimation;
            let choices = [
                Choice::Item(tr("Uncompressed")),
                if aac {
                    Choice::Item("AAC")
                } else {
                    Choice::Disabled("AAC")
                },
            ];
            let mut i = usize::from(!*pcm && aac);
            if dialog::dropdown(ui, "qt-audio-codec", &mut i, &choices, 200.0).changed() {
                *pcm = i == 0;
            }
        });
    });
}

/// English strings of these dialogs (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Render Settings",
    "Quality:",
    "Best",
    "Resolution:",
    "Full",
    "Size:",
    "Disk Cache:",
    "Read Only",
    "Proxy Use:",
    "Use All Proxies",
    "Use Comp Proxies Only",
    "Use No Proxies",
    "Effects:",
    "Current Settings",
    "Solo Switches:",
    "Guide Layers:",
    "All Off",
    "Color Depth:",
    "Time Sampling",
    "Frame Blending:",
    "On for Checked Layers",
    "Field Render:",
    "Off",
    "Motion Blur:",
    "Time Span:",
    "Length of Comp",
    "Work Area Only",
    "Custom...",
    "Start:",
    "End:",
    "Duration:",
    "Use comp's frame rate",
    "Use this frame rate:",
    "Options",
    "Skip existing files (allows multi-machine rendering)",
    "Composition \"{name}\"",
    "Draft",
    "Wireframe",
    "Current Settings",
    "Full",
    "Half",
    "Third",
    "Quarter",
    "All On",
    "8 bits per channel",
    "16 bits per channel",
    "32 bits per channel",
    "Off for All Layers",
    "Upper Field First",
    "Lower Field First",
    "3:2 Pulldown:",
    "Frame Rate",
    "Start: {time}",
    "End: {time}",
    "Duration: {time}",
    "Custom Time Span",
    "Start",
    "End",
    "Duration",
    "is {time}  Base {base}",
    "Output Module Settings",
    "Format:",
    "Post-Render Action:",
    "Include Project Link",
    "Include Source XMP Metadata",
    "Import & Replace Usage",
    "DPX/Cineon Sequence",
    "IFF Sequence",
    "JPEG Sequence",
    "OpenEXR Sequence",
    "PNG Sequence",
    "Photoshop Sequence",
    "Radiance Sequence",
    "SGI Sequence",
    "TIFF Sequence",
    "Targa Sequence",
    "Video Output",
    "Resize",
    "Crop",
    "Channels:",
    "Depth:",
    "256 Colors",
    "Millions of Colors",
    "Millions of Colors+",
    "Trillions of Colors",
    "Trillions of Colors+",
    "Floating Point",
    "Floating Point+",
    "256 Grays",
    "Floating Point Gray",
    "Straight (Unmatted)",
    "Premultiplied (Matted)",
    "Starting #:",
    "Use Comp Frame Number",
    "Format Options...",
    "VBR, Target {rate} Mbps",
    "om:Lock Aspect Ratio to {w}:{h} ({ratio})",
    "Rendering at:",
    "Resize to:",
    "Resize %:",
    "Resize Quality:",
    "High",
    "Low",
    "Custom",
    "Use Region of Interest",
    "Final Size: {w} x {h}",
    "Audio Output On",
    "Audio Output Auto",
    "Audio Output Off",
    "Audio will be output only if the composition has audio.",
    "A silent audio track will be output if the composition has no audio.",
    "8 Bit",
    "16 Bit",
    "32 Bit",
    "Mono",
    "Stereo",
    "Color Space",
    "Preserve RGB (disable color management conversions for this item)",
    "Output Color Space:",
    "Working Color Space - None",
    "Show all",
    "Convert To Linear Light:",
    "On for 32 bpc",
    "Embed color space",
    "Color management is off. To turn color management on, go to Project Settings.",
    "Color values will not be converted because color management is off.",
    "This format does not support embedded profiles.",
    "The output color space will not be embedded.",
    "TIFF Options",
    "LZW Compression",
    "IBM PC Byte Order",
    "H.264 Options",
    "QuickTime Options",
    "Export Settings",
    "Export Captions",
    "Summary",
    "Output:",
    "Progressive",
    "Multiplexer",
    "Encoding Settings",
    "Performance:",
    "Hardware Encoding",
    "Profile:",
    "Level:",
    "HDR Graphics White (Nits):",
    "Bitrate Settings",
    "Bitrate Encoding:",
    "VBR, 1 pass",
    "VBR, 1 pass, Target {rate} Mbps",
    "Target Bitrate [Mbps]:",
    "Advanced Settings",
    "Key Frame Distance:",
    "VR Video",
    "Video Is VR",
    "Audio Format Settings",
    "Audio Format:",
    "Basic Audio Settings",
    "Audio Codec:",
    "Bitrate [kbps]:",
    "Basic Settings",
    "Multiplexer:",
    "Stream Compatibility:",
    "PNG Options",
    "Compression:",
    "Interlaced",
    "Video Codec:",
    "Basic Video Settings",
    "Limit data rate to 1,000 kbps",
    "Key frame every 1 frames",
    "Frame Reordering",
    "Uncompressed",
    "Uncompressed, 48000 Hz, Stereo, 24 bit",
    "Video Codec",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_lock_and_roi_edges() {
        // Lock Aspect Ratio: the typed side leads.
        assert_eq!(
            locked_size([960.0, 1.0], [1920, 1080], Some(true)),
            [960, 540]
        );
        assert_eq!(
            locked_size([1.0, 720.0], [1920, 1080], Some(false)),
            [1280, 720]
        );
        assert_eq!(locked_size([100.0, 50.0], [1920, 1080], None), [100, 50]);
        // A region of interest in comp pixels, written at half size.
        assert_eq!(
            scaled_edges([100.0, 200.0, 50.0, 20.0], [1920, 1080], [960, 540]),
            [50, 100, 25, 10]
        );
    }
}
