//! The Brushes panel gallery and its panel menu.
use super::*;
use bae_ui::dialog::{self, Alert, AlertButton, AlertKind, Outcome};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Tip {
    name: Option<String>,
    diameter: f64,
    angle: f64,
    roundness: f64,
    hardness: f64,
    spacing: f64,
    dynamics: [u8; 5],
    minimum_size: f64,
}

impl Tip {
    fn capture(p: &PaintOptions) -> Self {
        Self {
            name: None,
            diameter: p.diameter,
            angle: p.angle,
            roundness: p.roundness,
            hardness: p.hardness,
            spacing: p.spacing,
            dynamics: p.dynamics,
            minimum_size: p.minimum_size,
        }
    }

    fn apply(&self, p: &mut PaintOptions) {
        p.diameter = self.diameter;
        p.angle = self.angle;
        p.roundness = self.roundness;
        p.hardness = self.hardness;
        p.spacing = self.spacing;
        p.dynamics = self.dynamics;
        p.minimum_size = self.minimum_size;
    }

    fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| {
            let shape = match (self.hardness >= 100.0, self.roundness >= 100.0) {
                (true, true) => "Hard Round",
                (false, true) => "Soft Round",
                (true, false) => "Hard Elliptical",
                (false, false) => "Soft Elliptical",
            };
            format!("{} {} {}", tr(shape), self.diameter, tr("pixels"))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Gallery {
    Text,
    SmallThumb,
    LargeThumb,
    SmallList,
    LargeList,
}

const MODES: [(Gallery, &str); 5] = [
    (Gallery::Text, "Text Only"),
    (Gallery::SmallThumb, "Small Thumbnail"),
    (Gallery::LargeThumb, "Large Thumbnail"),
    (Gallery::SmallList, "Small List"),
    (Gallery::LargeList, "Large List"),
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct BrushLibrary {
    tips: Vec<Tip>,
    selected: Option<usize>,
    gallery: Gallery,
}

impl Default for BrushLibrary {
    fn default() -> Self {
        let tips = TIPS
            .iter()
            .map(|&(diameter, hard)| {
                Tip::capture(&PaintOptions {
                    diameter,
                    hardness: if hard { 100.0 } else { 0.0 },
                    ..Default::default()
                })
            })
            .collect();
        Self {
            tips,
            selected: None,
            gallery: Gallery::SmallThumb,
        }
    }
}

#[derive(Default)]
pub(crate) struct BrushesPanel {
    dialog: Option<Dialog>,
    /// The width the form took last.
    width: f32,
}

enum Dialog {
    New(Tip, String),
    Rename(usize, String),
    Delete(usize),
    Reset,
}

impl Dialog {
    /// Draws the dialog; whether it is done.
    fn show(&mut self, ui: &Ui, lib: &mut BrushLibrary) -> bool {
        let (ctx, id) = (ui.ctx(), ui.id().with("brush_tip_dialog"));
        let valid = |name: &str| !name.is_empty();
        let title = |title: &'static str| tr(title).trim_end_matches("...");
        let outcome = match self {
            Self::New(_, name) => {
                let label = tr("New Brush Tip Name:");
                dialog::ask_name(ctx, id, title("New Brush..."), label, name, valid, None)
            }
            Self::Rename(_, name) => {
                let label = tr("Rename Brush Tip:");
                dialog::ask_name(ctx, id, title("Rename Brush..."), label, name, valid, None)
            }
            Self::Delete(_) => {
                let buttons = vec![
                    AlertButton::new(tr("OK")).default(),
                    AlertButton::new(tr("Cancel")).cancel(),
                ];
                let ask = Alert::new(AlertKind::Warning, tr("Delete the brush?"), buttons);
                match dialog::alert(ctx, id, &ask) {
                    Some(0) => Outcome::Ok,
                    Some(_) => Outcome::Cancel,
                    None => Outcome::None,
                }
            }
            Self::Reset => {
                let buttons = vec![
                    AlertButton::new(tr("OK")).default(),
                    AlertButton::new(tr("Append")),
                    AlertButton::new(tr("Cancel")).cancel(),
                ];
                let text = tr("Replace current brush tips with the default brush tips?");
                match dialog::alert(ctx, id, &Alert::new(AlertKind::Warning, text, buttons)) {
                    Some(0) => Outcome::Ok,
                    Some(1) => {
                        lib.tips.extend(BrushLibrary::default().tips);
                        return true;
                    }
                    Some(_) => Outcome::Cancel,
                    None => Outcome::None,
                }
            }
        };
        if outcome != Outcome::Ok {
            return outcome == Outcome::Cancel;
        }
        match self {
            Self::New(tip, name) => {
                tip.name = Some(name.trim().into());
                lib.selected = Some(lib.tips.len());
                lib.tips.push(tip.clone());
            }
            Self::Rename(i, name) => {
                if let Some(tip) = lib.tips.get_mut(*i) {
                    tip.name = Some(name.trim().into());
                }
            }
            Self::Delete(i) => {
                if *i < lib.tips.len() {
                    lib.tips.remove(*i);
                    lib.selected = None;
                }
            }
            Self::Reset => {
                lib.tips = BrushLibrary::default().tips;
                lib.selected = None;
            }
        }
        true
    }
}

impl Panel for BrushesPanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr("Brushes")).min_size(vec2(self.width, 0.0))
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let tools = tools::shared(cx.resources);
        let mut state = tools.lock();
        if !matches!(
            state.current(),
            Tool::Brush | Tool::CloneStamp | Tool::Eraser
        ) {
            ui.disable();
        }
        let selected = state
            .brushes
            .selected
            .filter(|i| *i < state.brushes.tips.len());
        if ui.button(tr("New Brush...")).clicked() {
            let tip = Tip::capture(&state.options.paint);
            let name = tip.label();
            self.dialog = Some(Dialog::New(tip, name));
            ui.close();
        }
        if ui
            .add_enabled(selected.is_some(), egui::Button::new(tr("Rename Brush...")))
            .clicked()
            && let Some(i) = selected
        {
            self.dialog = Some(Dialog::Rename(i, state.brushes.tips[i].label()));
            ui.close();
        }
        if ui
            .add_enabled(selected.is_some(), egui::Button::new(tr("Delete Brush")))
            .clicked()
            && let Some(i) = selected
        {
            self.dialog = Some(Dialog::Delete(i));
            ui.close();
        }
        ui.separator();
        for (mode, label) in MODES {
            if ui
                .radio_value(&mut state.brushes.gallery, mode, tr(label))
                .clicked()
            {
                ui.close();
            }
        }
        ui.separator();
        if ui.button(tr("Reset Brush Tips...")).clicked() {
            self.dialog = Some(Dialog::Reset);
            ui.close();
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let tools = tools::shared(cx.resources);
        let mut state = tools.lock();
        if !matches!(
            state.current(),
            Tool::Brush | Tool::CloneStamp | Tool::Eraser
        ) {
            ui.disable();
        }
        let state = &mut *state;
        let lib = &mut state.brushes;
        if self
            .dialog
            .as_mut()
            .is_some_and(|dialog| dialog.show(ui, lib))
        {
            self.dialog = None;
        }
        let paint = &mut state.options.paint;
        let labels = BRUSH_LABELS.map(tr);
        let spec = Spec {
            labels: &labels,
            label_width: 80.0,
            control_width: 105.0,
            ..Spec::default()
        };
        self.width = Form::panel_width(ui, spec);
        gallery(ui, lib, paint);
        Form::show(ui, spec, |ui, form| brush_controls(ui, form, paint));
    }
}

/// A brush tip: a disc, blurred towards its edge unless hard.
pub(super) fn paint_tip(
    p: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    hardness: f64,
    ink: Color32,
) {
    if hardness >= 100.0 {
        p.circle_filled(center, radius, ink);
        return;
    }
    for ring in (1..=4u8).rev() {
        let r = radius * f32::from(ring) / 4.0;
        let alpha = 0.18 * f32::from(5 - ring);
        p.circle_filled(center, r, ink.gamma_multiply(alpha));
    }
}

/// The tip the settings make (AE's preview at the right of Diameter to
/// Hardness): its shape, turned and flattened, fitted in the box.
pub(super) fn preview(ui: &Ui, paint: &PaintOptions, at: Rect) {
    let p = widgets::unfaded(ui).with_clip_rect(at);
    let line = Stroke::new(1.0, color::FIELD_BORDER);
    p.rect_stroke(at, 0.0, line, egui::StrokeKind::Inside);
    let ink = if ui.is_enabled() {
        color::TEXT_STRONG
    } else {
        Color32::from_gray(0x4b)
    };
    let radius = (paint.diameter as f32 / 2.0).clamp(1.0, at.width() / 2.0 - 5.0);
    let flat = (paint.roundness as f32 / 100.0).clamp(0.02, 1.0);
    let turn = egui::emath::Rot2::from_angle(-(paint.angle as f32).to_radians());
    let rings: u8 = if paint.hardness >= 100.0 { 1 } else { 4 };
    for ring in (1..=rings).rev() {
        let r = radius * f32::from(ring) / f32::from(rings);
        let outline: Vec<_> = (0..48)
            .map(|k| {
                let a = std::f32::consts::TAU * k as f32 / 48.0;
                at.center() + turn * vec2(r * a.cos(), r * flat * a.sin())
            })
            .collect();
        let fill = if rings == 1 {
            ink
        } else {
            ink.gamma_multiply(0.18 * f32::from(5 - ring))
        };
        p.add(egui::Shape::convex_polygon(outline, fill, Stroke::NONE));
    }
}

/// The brush tips: AE's grid of cells with the diameter under each tip, or a
/// list with names.
fn gallery(ui: &mut Ui, lib: &mut BrushLibrary, paint: &mut PaintOptions) {
    let with_name = matches!(
        lib.gallery,
        Gallery::Text | Gallery::SmallList | Gallery::LargeList
    );
    let cell = match lib.gallery {
        Gallery::Text => 20.0,
        Gallery::LargeList | Gallery::LargeThumb => 48.0,
        _ => 32.0,
    };
    let ink = |on: Color32| {
        if ui.is_enabled() {
            on
        } else {
            widgets::DISABLED_INK
        }
    };
    let (tip_ink, text) = (ink(color::TEXT_STRONG), ink(color::TEXT));
    let pad = theme::metrics::PANEL_PADDING;
    let inner = egui::Margin {
        top: pad as i8,
        left: pad as i8,
        right: pad as i8,
        bottom: 0,
    };
    egui::Frame::new().inner_margin(inner).show(ui, |ui| {
        let columns = if with_name {
            1
        } else {
            ((ui.available_width() - 2.0) / cell).floor().max(1.0) as usize
        };
        let rows = lib.tips.len().div_ceil(columns);
        let width = if with_name {
            ui.available_width()
        } else {
            columns as f32 * cell
        };
        egui::ScrollArea::vertical()
            .id_salt("brush_gallery")
            .max_height(180.0)
            .show(ui, |ui| {
                let size = vec2(width, rows as f32 * cell);
                let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                let p = widgets::unfaded(ui);
                for (i, tip) in lib.tips.iter().enumerate() {
                    let at = vec2((i % columns) as f32, (i / columns) as f32) * cell;
                    let size = vec2(if with_name { width } else { cell }, cell);
                    let r = Rect::from_min_size(area.min + at, size);
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let name = tip.label();
                    let on = lib.selected == Some(i);
                    let resp = ui
                        .interact(r, ui.id().with(("tip", i)), Sense::click())
                        .labeled_toggle(egui::WidgetType::RadioButton, &name, on);
                    if on || resp.hovered() {
                        let fill = if on {
                            color::ROW_SELECTED
                        } else {
                            color::HOVER
                        };
                        p.rect_filled(r, 0.0, fill);
                    }
                    let line = Stroke::new(1.0, color::FIELD_BORDER);
                    p.rect_stroke(r, 0.0, line, egui::StrokeKind::Middle);
                    let thumb = lib.gallery != Gallery::Text;
                    if thumb {
                        let up = if with_name { 0.0 } else { 5.0 };
                        let center = pos2(r.left() + cell / 2.0, r.center().y - up);
                        let most = if with_name { cell * 0.36 } else { cell * 0.3 };
                        let radius = (tip.diameter as f32 / 2.0).clamp(0.6, most);
                        paint_tip(&p, center, radius, tip.hardness, tip_ink);
                    }
                    if with_name {
                        let x = if thumb { cell + 4.0 } else { 6.0 };
                        p.text(
                            pos2(r.left() + x, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            &name,
                            theme::body(),
                            text,
                        );
                    } else {
                        p.text(
                            r.center_bottom() - vec2(0.0, 1.0),
                            egui::Align2::CENTER_BOTTOM,
                            tip.diameter.to_string(),
                            theme::font(9.0),
                            text,
                        );
                    }
                    if resp.on_hover_text(name).clicked() {
                        lib.selected = Some(i);
                        tip.apply(paint);
                    }
                }
            });
    });
}
