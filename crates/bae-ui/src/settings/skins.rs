//! Appearance ▸ Theme ▸ Skin: the skin dropdown with a strip of its colors,
//! Duplicate as Custom Skin, Import / Export (one TOML file, run by the host)
//! and, for a custom skin, its name and key colors with the text contrast
//! they give (docs/ui/skins.md).

use bae_prefs::keys;
use egui::{Color32, RichText, Ui, vec2};

use super::{SettingsDialog, button_enabled, field_label, tall, tr};
use crate::dialog;
use crate::skin::{self, KeyColor, Skin};
use crate::theme::color;
use crate::widgets;

/// Host button: pick a skin file and hand its text to
/// [`SettingsDialog::import_skin`].
pub const IMPORT_SKIN: &str = "appearance.import_skin";
/// Host button: save [`SettingsDialog::skin_to_export`] to a file.
pub const EXPORT_SKIN: &str = "appearance.export_skin";

/// A key color being picked: the skin as it was, for Cancel.
pub(super) struct SkinEdit {
    key: KeyColor,
    before: Skin,
}

/// WCAG AA for body text.
const AA: f32 = 4.5;

impl SettingsDialog {
    pub(super) fn skin_control(&mut self, ui: &mut Ui) {
        let skins = skin::all(&self.draft);
        let current = self.draft.str(keys::SKIN).to_owned();
        let mut index = skins.iter().position(|s| s.id == current).unwrap_or(0);
        let names: Vec<&str> = skins.iter().map(Skin::display_name).collect();
        let presets = skin::presets().len();
        super::line(ui, true, |ui| {
            self.label(ui, tr("Skin"));
            let response = tall(ui, |ui| {
                widgets::dropdown_with_source(
                    ui,
                    keys::SKIN,
                    &mut index,
                    &names,
                    220.0,
                    // The user's skins are named by the user.
                    |i| (i >= presets).then_some(crate::a11y::VERBATIM_VALUE),
                )
            });
            if response.changed() {
                self.skin_edit = None;
                self.set(keys::SKIN, skins[index].id.clone());
            }
            ui.add_space(6.0);
            preview(ui, &skins[index]);
        });
        let selected = skins[index].clone();
        ui.horizontal(|ui| {
            if dialog::button(ui, tr("Duplicate as Custom Skin"), 0.0).clicked() {
                self.duplicate_skin(&selected);
            }
            for (id, label) in [
                (IMPORT_SKIN, "Import Skin..."),
                (EXPORT_SKIN, "Export Skin..."),
            ] {
                if button_enabled(ui, self.handles(id), tr(label)) {
                    self.requests.push(id.to_owned());
                }
            }
            if selected.is_custom() && dialog::button(ui, tr("Delete Skin"), 0.0).clicked() {
                self.delete_skin(&selected);
            }
        });
        if selected.is_custom() {
            self.custom_skin_editor(ui, selected);
        } else if selected.id != skin::ADOBE {
            ui.label(
                RichText::new(tr("Color Theme applies to the Adobe skin.")).color(color::TEXT_DIM),
            );
        }
        ui.add_space(4.0);
    }

    /// A new custom skin from `from`, selected.
    fn duplicate_skin(&mut self, from: &Skin) {
        let mut copy = from.clone();
        copy.id = skin::new_custom_id(&self.draft);
        copy.name = tr("{name} Copy").replace("{name}", from.display_name());
        copy.name_zh = String::new();
        if !from.is_custom() {
            copy.base = from.id.clone();
        }
        self.store_skin(&copy);
        self.skin_edit = None;
        self.set(keys::SKIN, copy.id);
    }

    fn delete_skin(&mut self, skin: &Skin) {
        self.draft.remove_custom_skin(&skin.id);
        let base = if skin::preset(&skin.base).is_some() {
            skin.base.clone()
        } else {
            skin::ADOBE.to_owned()
        };
        self.skin_edit = None;
        self.set(keys::SKIN, base);
        self.display_changed = true;
    }

    fn store_skin(&mut self, skin: &Skin) {
        if self.draft.set_custom_skin(&skin.id, skin.to_json()) {
            self.display_changed = true;
        }
    }

    /// Name, key colors and the contrast of body text.
    fn custom_skin_editor(&mut self, ui: &mut Ui, mut skin: Skin) {
        ui.horizontal(|ui| {
            field_label(ui, tr("Skin Name:"));
            let mut name = skin.name.clone();
            if ui
                .add(egui::TextEdit::singleline(&mut name).desired_width(200.0))
                .changed()
                && !name.trim().is_empty()
            {
                skin.name = name;
                self.store_skin(&skin);
            }
        });
        ui.horizontal(|ui| {
            for key in KeyColor::ALL {
                let c = skin.key_color(key);
                let rgb = [c.r(), c.g(), c.b()].map(|v| f64::from(v) / 255.0);
                let mut picked = [rgb[0], rgb[1], rgb[2], 1.0];
                let label = tr(key.label());
                ui.label(label);
                let edit = crate::color_picker::color_button(
                    ui,
                    ("skin-key", key.token()),
                    &mut picked,
                    vec2(28.0, 16.0),
                    label,
                    label,
                );
                ui.add_space(8.0);
                use crate::color_picker::ColorEdit;
                let chosen = match edit {
                    ColorEdit::Live(c) | ColorEdit::Commit(c) => Some(c),
                    ColorEdit::Cancel => {
                        if let Some(edit) = self.skin_edit.take() {
                            self.store_skin(&edit.before);
                        }
                        None
                    }
                    ColorEdit::None => None,
                };
                if let Some(c) = chosen {
                    // Each step starts from the skin as it was when the picker
                    // opened, so the family moves once, not step by step.
                    if self.skin_edit.as_ref().is_none_or(|e| e.key != key) {
                        self.skin_edit = Some(SkinEdit {
                            key,
                            before: skin.clone(),
                        });
                    }
                    let mut edited = self
                        .skin_edit
                        .as_ref()
                        .map_or_else(|| skin.clone(), |e| e.before.clone());
                    let to = Color32::from_rgb(
                        (c[0] * 255.0).round() as u8,
                        (c[1] * 255.0).round() as u8,
                        (c[2] * 255.0).round() as u8,
                    );
                    edited.set_key_color(key, to);
                    edited.name = skin.name.clone();
                    self.store_skin(&edited);
                    if matches!(edit, ColorEdit::Commit(_)) {
                        self.skin_edit = None;
                    }
                }
            }
        });
        let p = &skin.colors;
        let body = [p.panel, p.surface, p.field, p.row, p.selected]
            .into_iter()
            .map(|bg| skin::contrast(p.text, bg))
            .fold(f32::MAX, f32::min);
        let secondary = [p.panel, p.surface, p.row]
            .into_iter()
            .map(|bg| skin::contrast(p.text_dim, bg))
            .fold(f32::MAX, f32::min);
        let line = tr("Text contrast: body {body}:1, secondary {secondary}:1")
            .replace("{body}", &format!("{body:.1}"))
            .replace("{secondary}", &format!("{secondary:.1}"));
        ui.horizontal(|ui| {
            ui.label(RichText::new(line).color(color::TEXT_DIM));
            if body.min(secondary) < AA {
                ui.label(
                    RichText::new(tr("Below WCAG AA (4.5:1)")).color(crate::dialog::ALERT_WARNING),
                );
            }
        });
    }

    /// Adds the skin in `text` (an Import… file) as a custom skin and selects
    /// it; returns its name.
    pub fn import_skin(&mut self, text: &str) -> Result<String, skin::SkinError> {
        let id = skin::new_custom_id(&self.draft);
        let mut imported = Skin::from_toml(&id, text)?;
        if imported.name.trim().is_empty() {
            imported.name = tr("Imported Skin").to_owned();
        }
        let name = imported.name.clone();
        self.store_skin(&imported);
        self.skin_edit = None;
        self.set(keys::SKIN, id);
        Ok(name)
    }

    /// The selected skin for Export…: a file name (without extension) and
    /// the file's text.
    pub fn skin_to_export(&self) -> Option<(String, String)> {
        let id = self.draft.str(keys::SKIN);
        let skin = skin::all(&self.draft).into_iter().find(|s| s.id == id)?;
        let stem: String = skin
            .display_name()
            .chars()
            .map(|c| if "/\\:*?\"<>|".contains(c) { '-' } else { c })
            .collect();
        Some((stem.trim().to_owned(), skin.to_toml()))
    }
}

/// A strip of the skin's colors (panel, surface, field, text, accent,
/// playhead and a few labels), drawn as they are whatever skin is in use.
fn preview(ui: &mut Ui, skin: &Skin) {
    let p = &skin.colors;
    let chips = [
        p.window,
        p.panel,
        p.surface,
        p.field,
        p.text,
        p.accent,
        p.playhead,
        skin.labels[0],
        skin.labels[1],
        skin.labels[7],
        skin.labels[8],
    ];
    let (rect, _) =
        ui.allocate_exact_size(vec2(chips.len() as f32 * 14.0, 16.0), egui::Sense::hover());
    let painter = ui.painter();
    for (i, c) in chips.into_iter().enumerate() {
        let chip = egui::Rect::from_min_size(
            rect.min + vec2(i as f32 * 14.0, 0.0),
            vec2(14.0, rect.height()),
        );
        crate::theme::paint_true_color(painter, chip, c);
    }
    painter.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0, color::DIVIDER),
        egui::StrokeKind::Outside,
    );
}
