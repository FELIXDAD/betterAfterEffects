//! The Paint and Brushes panels (AE-UI-104): settings of the Brush, Clone
//! Stamp and Eraser tools for the next stroke, kept in the tool options
//! ([`crate::tools::PaintOptions`]). Also AE's Paint workspace.

use bae_model::PrimPath;
use bae_motion::query;
use bae_ui::Accessible as _;
use bae_ui::form::{self, Form, Spec};
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::widgets::HotNumber;
use bae_ui::{Panel, PanelContext, TabInfo, tr, widgets};
use egui::{Color32, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::common;
use crate::tools::{self, PaintOptions, Tool};

/// Blend modes of a stroke, in AE's menu order (26.2.1).
pub(crate) const MODES: &[(&str, &str)] = &[
    ("normal", "Normal"),
    ("dissolve", "Dissolve"),
    ("darken", "Darken"),
    ("multiply", "Multiply"),
    ("linear_burn", "Linear Burn"),
    ("color_burn", "Color Burn"),
    ("add", "Add"),
    ("lighten", "Lighten"),
    ("screen", "Screen"),
    ("linear_dodge", "Linear Dodge"),
    ("color_dodge", "Color Dodge"),
    ("overlay", "Overlay"),
    ("soft_light", "Soft Light"),
    ("hard_light", "Hard Light"),
    ("linear_light", "Linear Light"),
    ("vivid_light", "Vivid Light"),
    ("pin_light", "Pin Light"),
    ("hard_mix", "Hard Mix"),
    ("difference", "Difference"),
    ("exclusion", "Exclusion"),
    ("hue", "Hue"),
    ("saturation", "Saturation"),
    ("color", "Color"),
    ("luminosity", "Luminosity"),
    ("silhouette_luma", "Silhouette Luma"),
];
const CHANNELS: &[(&str, &str)] = &[("rgba", "RGBA"), ("rgb", "RGB"), ("alpha", "Alpha")];
const DURATIONS: &[(&str, &str)] = &[
    ("constant", "Constant"),
    ("write_on", "Write On"),
    ("single_frame", "Single Frame"),
    ("custom", "Custom"),
];
const ERASE: &[(&str, &str)] = &[
    ("layer_and_paint", "Layer Source & Paint"),
    ("paint", "Paint Only"),
    ("last_stroke", "Last Stroke Only"),
];
const DYNAMICS: [&str; 4] = ["Off", "Pen Pressure", "Pen Tilt", "Stylus Wheel"];
/// AE's default brush tips: diameter, hard.
const TIPS: &[(f64, bool)] = &[
    (1.0, true),
    (3.0, true),
    (5.0, true),
    (9.0, true),
    (13.0, true),
    (19.0, true),
    (5.0, false),
    (9.0, false),
    (13.0, false),
    (17.0, false),
    (21.0, false),
    (27.0, false),
    (35.0, false),
    (45.0, false),
    (65.0, false),
    (100.0, false),
    (200.0, false),
    (300.0, false),
];

/// AE's paint shortcuts (`CCompPaintCmd`, `CCompCloneCmd`): keys that mean
/// something else in other tools while the Brush, Clone Stamp or Eraser is
/// the tool and the Layer panel or the Composition viewer has focus.
pub(crate) mod ids {
    pub const RESET_COLORS: &str = "motion.tool.paint_reset_colors";
    pub const SWAP_COLORS: &str = "motion.tool.paint_swap_colors";
    pub const OPACITY: &str = "motion.tool.paint_opacity";
    pub const FLOW: &str = "motion.tool.paint_flow";
    pub const STEP: &str = "motion.tool.paint_step";
    pub const CLONE_PRESET: &str = "motion.tool.clone_preset";
}

/// `(id, English title)` of the paint shortcuts (AE's names).
pub(crate) const ACTIONS: &[(&str, &str)] = &[
    (
        ids::RESET_COLORS,
        "Reset Foreground/Background to Black/White",
    ),
    (ids::SWAP_COLORS, "Swap Foreground/Background Colors"),
    (ids::OPACITY, "Set Paint Opacity"),
    (ids::FLOW, "Set Paint Flow"),
    (ids::STEP, "Paint Tools - Go by Stroke Duration"),
    (ids::CLONE_PRESET, "Clone Preset"),
];

/// One shortcut-editor row per shortcut: `(id, params, AE's name)`.
pub(crate) fn variants() -> Vec<(&'static str, serde_json::Value, String)> {
    let mut v = Vec::new();
    for n in 1..=10 {
        let percent = n * 10;
        v.push((
            ids::OPACITY,
            serde_json::json!({ "percent": percent }),
            format!("Set Paint Opacity to {percent}%"),
        ));
        v.push((
            ids::FLOW,
            serde_json::json!({ "percent": percent }),
            format!("Set Paint Flow to {percent}%"),
        ));
    }
    v.push((
        ids::STEP,
        serde_json::json!({ "frames": -1 }),
        "Paint Tools - Go Back by Stroke Duration".to_owned(),
    ));
    v.push((
        ids::STEP,
        serde_json::json!({ "frames": 1 }),
        "Paint Tools - Go Forward by Stroke Duration".to_owned(),
    ));
    for n in 1..=5 {
        v.push((
            ids::CLONE_PRESET,
            serde_json::json!({ "preset": n }),
            format!("Clone Preset {n}"),
        ));
    }
    v
}

/// The shortcut scopes of the current tool (the catalog's `paint_tool` and
/// `clone_tool` for AE's paint contexts), for the panels paint is used in.
pub(crate) fn tool_scopes(resources: &bae_app::Resources) -> &'static [&'static str] {
    match tools::shared(resources).current() {
        Tool::CloneStamp => &["clone_tool", "paint_tool"],
        Tool::Brush | Tool::Eraser => &["paint_tool"],
        _ => &[],
    }
}

/// Runs a paint shortcut; `false` for other actions.
pub(crate) fn handle(inv: &bae_ui::Invocation, cx: &PanelContext<'_>) -> bool {
    let shared = tools::shared(cx.resources);
    let num = |k: &str| inv.params.get(k).and_then(|v| v.as_f64());
    match inv.id.as_str() {
        ids::RESET_COLORS => {
            let p = &mut shared.lock().options.paint;
            p.foreground = [0.0; 3];
            p.background = [1.0; 3];
        }
        ids::SWAP_COLORS => {
            let p = &mut shared.lock().options.paint;
            std::mem::swap(&mut p.foreground, &mut p.background);
        }
        ids::OPACITY => {
            shared.lock().options.paint.opacity = num("percent").unwrap_or(100.0).clamp(0.0, 100.0);
        }
        ids::FLOW => {
            shared.lock().options.paint.flow = num("percent").unwrap_or(100.0).clamp(0.0, 100.0);
        }
        ids::CLONE_PRESET => {
            let n = num("preset").unwrap_or(1.0).clamp(1.0, 5.0) as usize;
            shared.lock().options.paint.choose_clone_preset(n - 1);
        }
        ids::STEP => {
            // The Paint panel's stroke duration: Custom's frames, else one.
            let frames = {
                let p = &shared.lock().options.paint;
                if p.duration == "custom" {
                    i64::from(p.frames.max(1))
                } else {
                    1
                }
            };
            let back = num("frames").unwrap_or(1.0) < 0.0;
            let session = common::session(cx.resources);
            let Some(info) = common::active_comp(cx.stage, &session) else {
                return true;
            };
            let mut s = session.lock();
            let now = s.time(&info.path);
            let step = info.frame_duration().0 * if back { -frames } else { frames };
            s.stop();
            s.set_time(&info, now + bae_model::Time(step));
        }
        _ => return false,
    }
    true
}

/// A dropdown over `(token, English label)` pairs editing `value`.
fn choice(ui: &mut Ui, id: &str, value: &mut String, items: &[(&str, &str)], width: f32) {
    let labels: Vec<&str> = items.iter().map(|(_, l)| tr(l)).collect();
    let mut i = items.iter().position(|(t, _)| t == value).unwrap_or(0);
    if widgets::dropdown(ui, id, &mut i, &labels, width).changed() {
        *value = items[i].0.to_owned();
    }
}

/// A blue number of the two panels, named `label` for screen readers.
fn number<'a>(
    v: &'a mut f64,
    label: &'a str,
    range: std::ops::RangeInclusive<f64>,
) -> HotNumber<'a> {
    HotNumber::new(v).label(tr(label)).range(range)
}

fn percent(ui: &mut Ui, form: &Form, label: &str, v: &mut f64) {
    form.row(ui, tr(label), |ui| {
        ui.add(number(v, label, 0.0..=100.0).suffix(" %"));
    });
}

/// Whether the current tool paints: AE greys both panels for the others.
fn paints(tool: Tool) -> bool {
    matches!(tool, Tool::Brush | Tool::CloneStamp | Tool::Eraser)
}

fn color32(c: [f64; 3]) -> Color32 {
    let to = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(to(c[0]), to(c[1]), to(c[2]))
}

/// A color swatch that opens a picker.
fn swatch(ui: &Ui, id: &str, c: &mut [f64; 3], tip: &str, at: Rect) {
    let resp = ui
        .interact(at, ui.id().with(id), Sense::click())
        .on_hover_text(tr(tip));
    ui.painter().rect_filled(at, 0.0, color32(*c));
    ui.painter().rect_stroke(
        at,
        0.0,
        Stroke::new(1.0, Color32::from_gray(160)),
        egui::StrokeKind::Inside,
    );
    let picker = egui::Popup::from_response(&resp)
        .id(egui::Id::new(("paint_swatch", id)))
        .open_memory(resp.clicked().then_some(egui::SetOpenCommand::Toggle))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    picker.show(|ui| {
        let mut v = color32(*c);
        if egui::color_picker::color_picker_color32(ui, &mut v, egui::color_picker::Alpha::Opaque) {
            *c = [v.r(), v.g(), v.b()].map(|x| f64::from(x) / 255.0);
        }
    });
}

/// Edit the tool options' paint settings with `f`; changes are kept.
fn with_paint(cx: &PanelContext<'_>, f: impl FnOnce(&mut PaintOptions, Tool)) {
    let shared = tools::shared(cx.resources);
    let (mut paint, tool) = {
        let t = shared.lock();
        (t.options.paint.clone(), t.current())
    };
    let before = paint.clone();
    f(&mut paint, tool);
    if paint != before {
        shared.lock().options.paint = paint;
    }
}

/// The Paint panel and the width its form took last.
#[derive(Default)]
pub struct PaintPanel {
    width: f32,
}

const PAINT_LABELS: [&str; 9] = [
    "Opacity:",
    "Flow:",
    "Mode:",
    "Channels:",
    "Duration:",
    "Erase:",
    "Preset:",
    "Source:",
    "Offset:",
];

impl Panel for PaintPanel {
    fn tab(&self, _cx: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr("Paint")).min_size(vec2(self.width, 0.0))
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        let layers: Vec<(PrimPath, String)> = common::active_comp(cx.stage, &session)
            .map(|info| {
                query::comp_layers(cx.stage, &info.path)
                    .into_iter()
                    .map(|l| {
                        let name = query::display_name_of(cx.stage, &l);
                        (l, name)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let labels = PAINT_LABELS.map(tr);
        let spec = Spec {
            labels: &labels,
            label_width: 53.0,
            control_width: 137.0,
            ..Spec::default()
        };
        self.width = Form::panel_width(ui, spec);
        let mut open_brushes = false;
        with_paint(cx, |p, tool| {
            Form::show(ui, spec, |ui, form| {
                bae_ui::dialog::enabled_ui(ui, paints(tool), |ui| {
                    open_brushes = paint_controls(ui, form, p);
                    bae_ui::dialog::enabled_ui(ui, tool == Tool::Eraser, |ui| {
                        form.row(ui, tr("Erase:"), |ui| {
                            choice(ui, "paint_erase", &mut p.erase, ERASE, form.control);
                        });
                    });
                    bae_ui::dialog::enabled_ui(ui, tool == Tool::CloneStamp, |ui| {
                        clone_options(ui, form, p, &layers);
                    });
                });
            });
        });
        if open_brushes {
            cx.open_panel("brushes");
        }
    }
}

/// Opacity to Duration with the brush tip and the colors at their right.
/// Whether the brush tip was clicked (it opens the Brushes panel).
fn paint_controls(ui: &mut Ui, form: &Form, p: &mut PaintOptions) -> bool {
    let top = ui.cursor().min;
    let right = top.x + form.width();
    percent(ui, form, "Opacity:", &mut p.opacity);
    percent(ui, form, "Flow:", &mut p.flow);
    let tip = Rect::from_min_size(
        pos2(top.x + form.label + form::LABEL_GAP + 46.0, top.y),
        vec2(30.0, 40.0),
    );
    let clicked = brush_tip(ui, p, tip);
    colors(ui, p, pos2(right, top.y));
    let short = (form.control - 34.0).max(56.0);
    form.row(ui, tr("Mode:"), |ui| {
        choice(ui, "paint_mode", &mut p.mode, MODES, short);
        let id = ui.id().with("paint_eyedropper");
        if let Some(rgb) = bae_ui::color_picker::eyedropper_button(ui, id) {
            p.foreground = rgb;
        }
    });
    form.row(ui, tr("Channels:"), |ui| {
        choice(ui, "paint_channels", &mut p.channels, CHANNELS, short);
    });
    form.row(ui, tr("Duration:"), |ui| {
        choice(ui, "paint_duration", &mut p.duration, DURATIONS, short);
        // AE greys the frame count unless the duration is Custom.
        bae_ui::dialog::enabled_ui(ui, p.duration == "custom", |ui| {
            let mut frames = f64::from(p.frames);
            ui.add(number(&mut frames, "Duration:", 1.0..=99999.0).suffix(" f"));
            p.frames = frames.round() as _;
        });
    });
    clicked
}

/// The current brush tip and its diameter.
fn brush_tip(ui: &Ui, p: &PaintOptions, at: Rect) -> bool {
    let resp = ui
        .interact(at, ui.id().with("brush_tip"), Sense::click())
        .labeled(egui::WidgetType::Button, tr("Brushes"))
        .on_hover_text(tr("Brushes"));
    let painter = widgets::unfaded(ui);
    let (ink, text) = if ui.is_enabled() {
        (color::TEXT_STRONG, color::TEXT)
    } else {
        (Color32::from_gray(0x4b), widgets::DISABLED_INK)
    };
    let center = pos2(at.center().x, at.top() + 13.0);
    let radius = (p.diameter as f32 / 2.0).clamp(1.0, 9.0);
    brushes::paint_tip(&painter, center, radius, p.hardness, ink);
    painter.text(
        pos2(at.center().x, at.bottom()),
        egui::Align2::CENTER_BOTTOM,
        format!("{}", p.diameter.round()),
        theme::small(),
        text,
    );
    resp.clicked()
}

/// AE's foreground and background swatches, ending at `corner`'s right and
/// starting at its top: Swap above the background, Black / White under the
/// foreground.
fn colors(ui: &Ui, p: &mut PaintOptions, corner: egui::Pos2) {
    let at = |x: f32, y: f32, size: f32| Rect::from_min_size(corner + vec2(x, y), vec2(size, size));
    let (foreground, background) = (at(-42.0, 0.0, 26.0), at(-28.0, 14.0, 26.0));
    swatch(
        ui,
        "background",
        &mut p.background,
        "Set background color",
        background,
    );
    swatch(
        ui,
        "foreground",
        &mut p.foreground,
        "Set foreground color",
        foreground,
    );
    let ink = if ui.is_enabled() {
        color::ICON
    } else {
        Color32::from_gray(0x4b)
    };
    let painter = widgets::unfaded(ui);
    let swap = at(-14.0, 0.0, 12.0);
    icons::paint(&painter, swap, Icon::Rotate, ink);
    let tip = tr("Swap foreground and background colors");
    if ui
        .interact(swap, ui.id().with("flip"), Sense::click())
        .labeled(egui::WidgetType::Button, tip)
        .on_hover_text(tip)
        .clicked()
    {
        std::mem::swap(&mut p.foreground, &mut p.background);
    }
    let reset = at(-42.0, 29.0, 11.0);
    let part = |x: f32, y: f32, fill: Color32| {
        let r = Rect::from_min_size(reset.min + vec2(x, y), vec2(7.0, 7.0));
        let line = Stroke::new(1.0, ink);
        painter.rect(r, 0.0, fill, line, egui::StrokeKind::Inside);
    };
    part(
        4.0,
        4.0,
        Color32::WHITE.gamma_multiply(if ui.is_enabled() { 1.0 } else { 0.3 }),
    );
    part(0.0, 0.0, Color32::BLACK);
    let tip = tr("Reset Foreground/Background to Black/White");
    if ui
        .interact(reset, ui.id().with("reset_colors"), Sense::click())
        .labeled(egui::WidgetType::Button, tip)
        .on_hover_text(tip)
        .clicked()
    {
        p.foreground = [0.0; 3];
        p.background = [1.0; 3];
    }
}

/// The Clone Options, greyed unless the Clone Stamp is the tool (AE).
fn clone_options(ui: &mut Ui, form: &Form, p: &mut PaintOptions, layers: &[(PrimPath, String)]) {
    title_line(ui, form, tr("Clone Options"));
    // The five presets (AE): each recalls its Clone Options.
    form.row(ui, tr("Preset:"), |ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        for i in 0..5 {
            let on = p.clone_preset == i;
            let name = tr("Clone Preset {n}").replace("{n}", &(i + 1).to_string());
            if icons::button(ui, Icon::CloneStamp, 22.0, on)
                .labeled_toggle(egui::WidgetType::RadioButton, &name, on)
                .on_hover_text(&name)
                .clicked()
            {
                if ui.input(|i| i.modifiers.alt) {
                    p.copy_clone_preset_to(i);
                } else {
                    p.choose_clone_preset(i);
                }
            }
        }
    });
    form.row(ui, tr("Source:"), |ui| {
        let mut names = vec![tr("Current Layer").to_owned()];
        names.extend(layers.iter().map(|(_, n)| n.clone()));
        let items: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut i = p
            .clone_source
            .as_ref()
            .and_then(|s| layers.iter().position(|(l, _)| l == s))
            .map_or(0, |i| i + 1);
        if widgets::dropdown(ui, "clone_source", &mut i, &items, form.control).changed() {
            p.clone_source = (i > 0).then(|| layers[i - 1].0.clone());
        }
    });
    let mut checks = [
        (tr("Aligned"), p.aligned),
        (tr("Lock Source Time"), p.lock_source_time),
    ];
    if form.checks(ui, &mut checks).is_some() {
        [p.aligned, p.lock_source_time] = checks.map(|c| c.1);
    }
    form.row(ui, tr("Offset:"), |ui| {
        let [x, y] = &mut p.clone_offset;
        let any = f64::NEG_INFINITY..=f64::INFINITY;
        ui.add(number(x, "Offset:", any.clone()).suffix(" ,"));
        ui.add(number(y, "Offset:", any));
    });
    // AE: Source Time when locked, else Source Time Shift. Longer labels
    // than the column's: their values start where they end.
    let (label, time, range) = if p.lock_source_time {
        ("Source Time:", &mut p.clone_source_time, 0.0..=f64::MAX)
    } else {
        let any = f64::NEG_INFINITY..=f64::INFINITY;
        ("Source Time Shift:", &mut p.clone_time_shift, any)
    };
    ui.horizontal(|ui| {
        form::label_to(ui, LONG_LABEL, tr(label));
        ui.add(
            number(time, label, range)
                .speed(0.04)
                .decimals(2)
                .suffix(" s"),
        );
    });
    // Clone Source Overlay and its opacity (AE).
    ui.horizontal(|ui| {
        widgets::checkbox(ui, &mut p.clone_overlay, tr("Clone Source Overlay:"));
        bae_ui::dialog::enabled_ui(ui, p.clone_overlay, |ui| {
            let v = &mut p.overlay_opacity;
            ui.add(number(v, "Clone Source Overlay:", 0.0..=100.0).suffix(" %"));
        });
    });
}

/// The label column of the Clone Options' longer labels.
const LONG_LABEL: f32 = 96.0;

/// A group's title with a line after it to the form's right edge.
fn title_line(ui: &mut Ui, form: &Form, title: &str) {
    ui.horizontal(|ui| {
        let left = ui.max_rect().left();
        let ink = if ui.is_enabled() {
            color::TEXT
        } else {
            widgets::DISABLED_INK
        };
        let painter = widgets::unfaded(ui);
        let galley = painter.layout_no_wrap(title.to_owned(), theme::body(), ink);
        let (rect, resp) = ui.allocate_exact_size(vec2(form.width(), form::ROW_H), Sense::hover());
        resp.labeled(egui::WidgetType::Label, title);
        let y = rect.center().y;
        let end = left + galley.size().x;
        painter.galley(pos2(left, y - galley.size().y / 2.0), galley, ink);
        let line = end + 8.0..=left + form.width();
        painter.hline(line, y.round() + 0.5, Stroke::new(1.0, color::ROW));
    });
}

mod brushes;
pub(crate) use brushes::{BrushLibrary, BrushesPanel};

const BRUSH_LABELS: [&str; 8] = [
    "Diameter:",
    "Angle:",
    "Roundness:",
    "Hardness:",
    "Spacing:",
    "Minimum Size:",
    "Opacity:",
    "Flow:",
];

fn brush_controls(ui: &mut Ui, form: &Form, p: &mut PaintOptions) {
    let top = ui.cursor().min;
    form.row(ui, tr("Diameter:"), |ui| {
        let pixels = format!(" {}", tr("pixels"));
        ui.add(number(&mut p.diameter, "Diameter:", 1.0..=2500.0).suffix(&pixels));
    });
    form.row(ui, tr("Angle:"), |ui| {
        ui.add(number(&mut p.angle, "Angle:", -180.0..=180.0).suffix("°"));
    });
    percent(ui, form, "Roundness:", &mut p.roundness);
    percent(ui, form, "Hardness:", &mut p.hardness);
    form.row(ui, tr("Spacing:"), |ui| {
        ui.add(number(&mut p.spacing, "Spacing:", 1.0..=1000.0).suffix(" %"));
    });
    // The tip these make, at the form's right edge beside them.
    let size = 57.0;
    if form.control >= 100.0 {
        let corner = pos2(top.x + form.width() - size, top.y + form::ROW_H - 1.0);
        brushes::preview(ui, p, Rect::from_min_size(corner, vec2(size, size)));
    }
    title_line(ui, form, tr("Brush Dynamics"));
    let labels: Vec<&str> = DYNAMICS.iter().map(|l| tr(l)).collect();
    for (k, name) in ["Size:", "Angle:", "Roundness:", "Opacity:", "Flow:"]
        .into_iter()
        .enumerate()
    {
        form.row(ui, tr(name), |ui| {
            let mut i = usize::from(p.dynamics[k]).min(3);
            let id = format!("dynamics{k}");
            if widgets::dropdown(ui, id, &mut i, &labels, form.control).changed() {
                p.dynamics[k] = i as u8;
            }
        });
        if k == 0 {
            percent(ui, form, "Minimum Size:", &mut p.minimum_size);
        }
    }
}

/// The Paint and Brushes panels and their Chinese (AE's Paint workspace, in
/// `workspaces`, lays them out).
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    crate::register_panel(
        app,
        "paint",
        bae_ui::PanelKind::new("Paint", |_| Box::new(PaintPanel::default())),
    );
    crate::register_panel(
        app,
        "brushes",
        bae_ui::PanelKind::new("Brushes", |_| Box::new(BrushesPanel::default())),
    );
}

/// Chinese of the Paint and Brushes panels (AE's zh_CN dictionary,
/// Paint_Palette / BrushPal), registered by the module.
pub(crate) const ZH: &[(&str, &str)] = &[
    ("New Brush...", "新建画笔..."),
    ("Rename Brush...", "重命名画笔..."),
    ("Delete Brush", "删除画笔"),
    ("Text Only", "仅文本"),
    ("Small Thumbnail", "小缩览图"),
    ("Large Thumbnail", "大缩览图"),
    ("Small List", "小列表"),
    ("Large List", "大列表"),
    ("Reset Brush Tips...", "重置画笔笔尖..."),
    (
        "Replace current brush tips with the default brush tips?",
        "是否将当前画笔笔尖替换为默认画笔笔尖？",
    ),
    ("New Brush Tip Name:", "新建画笔笔尖名称:"),
    ("Rename Brush Tip:", "重命名画笔笔尖:"),
    ("Delete the brush?", "是否删除画笔？"),
    ("Append", "追加"),
    ("Opacity:", "不透明度:"),
    ("Flow:", "流量:"),
    ("Mode:", "模式:"),
    ("Channels:", "通道:"),
    ("Erase:", "抹除:"),
    ("Clone Options", "仿制选项"),
    ("Source:", "源:"),
    ("Current Layer", "当前图层"),
    ("Aligned", "已对齐"),
    ("Lock Source Time", "锁定源时间"),
    ("Clone Source Overlay:", "仿制源叠加:"),
    ("Clone Preset {n}", "仿制预设 {n}"),
    ("Offset:", "偏移:"),
    ("Source Time Shift:", "源时间转移:"),
    ("Source Time:", "源时间:"),
    ("Set background color", "设定背景颜色"),
    ("Set foreground color", "设置前景颜色"),
    (
        "Swap foreground and background colors",
        "切换前景颜色和背景颜色",
    ),
    ("RGBA", "RGBA"),
    ("Alpha", "Alpha"),
    ("Constant", "固定"),
    ("Write On", "写入"),
    ("Single Frame", "单帧"),
    ("Layer Source & Paint", "图层源和绘画"),
    ("Paint Only", "仅绘画"),
    ("Last Stroke Only", "仅最后描边"),
    ("Pen Pressure", "笔头压力"),
    ("Pen Tilt", "笔倾斜"),
    ("Stylus Wheel", "笔尖转动"),
    ("Hard Elliptical", "实边椭圆"),
    ("Soft Elliptical", "柔边椭圆"),
    ("Hard Round", "尖角"),
    ("Soft Round", "柔角"),
    ("Diameter:", "直径:"),
    ("Angle:", "角度:"),
    ("Roundness:", "圆度:"),
    ("Hardness:", "硬度:"),
    ("Spacing:", "间距:"),
    ("Brush Dynamics", "画笔动态"),
    ("Size:", "大小:"),
    ("Minimum Size:", "最小大小:"),
    (
        "Paint on layers in the Layer panel with the Brush, Clone Stamp and Eraser.",
        "在图层面板里用画笔、仿制图章和橡皮擦在图层上绘画。",
    ),
    // The paint shortcuts (AE's `KB/S/PaintPanel` and `CloneToolPresets`).
    (
        "Reset Foreground/Background to Black/White",
        "将前景/背景重置为黑/白",
    ),
    ("Swap Foreground/Background Colors", "前景色/背景色互换"),
    ("Set Paint Opacity", "设置绘画透明度"),
    ("Set Paint Flow", "设置绘画流量"),
    (
        "Paint Tools - Go by Stroke Duration",
        "绘图工具 - 按照描边持续时间前进",
    ),
    (
        "Paint Tools - Go Back by Stroke Duration",
        "绘图工具 - 按照描边持续时间后退",
    ),
    (
        "Paint Tools - Go Forward by Stroke Duration",
        "绘图工具 - 按照描边持续时间前进",
    ),
    ("Clone Preset", "克隆预设"),
    ("Set Paint Opacity to 10%", "将绘画透明度设为 10%"),
    ("Set Paint Opacity to 20%", "将绘画透明度设为 20%"),
    ("Set Paint Opacity to 30%", "将绘画透明度设为 30%"),
    ("Set Paint Opacity to 40%", "将绘画透明度设为 40%"),
    ("Set Paint Opacity to 50%", "将绘画透明度设为 50%"),
    ("Set Paint Opacity to 60%", "将绘画透明度设为 60%"),
    ("Set Paint Opacity to 70%", "将绘画透明度设为 70%"),
    ("Set Paint Opacity to 80%", "将绘画透明度设为 80%"),
    ("Set Paint Opacity to 90%", "将绘画透明度设为 90%"),
    ("Set Paint Opacity to 100%", "将绘画透明度设为 100%"),
    ("Set Paint Flow to 10%", "将绘画流量设为 10%"),
    ("Set Paint Flow to 20%", "将绘画流量设为 20%"),
    ("Set Paint Flow to 30%", "将绘画流量设为 30%"),
    ("Set Paint Flow to 40%", "将绘画流量设为 40%"),
    ("Set Paint Flow to 50%", "将绘画流量设为 50%"),
    ("Set Paint Flow to 60%", "将绘画流量设为 60%"),
    ("Set Paint Flow to 70%", "将绘画流量设为 70%"),
    ("Set Paint Flow to 80%", "将绘画流量设为 80%"),
    ("Set Paint Flow to 90%", "将绘画流量设为 90%"),
    ("Set Paint Flow to 100%", "将绘画流量设为 100%"),
    ("Clone Preset 1", "克隆预设 1"),
    ("Clone Preset 2", "克隆预设 2"),
    ("Clone Preset 3", "克隆预设 3"),
    ("Clone Preset 4", "克隆预设 4"),
    ("Clone Preset 5", "克隆预设 5"),
];
