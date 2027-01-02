//! Appearance ▸ Theme ▸ Skin: a grid of live-preview cards,
//! Duplicate as Custom Skin, Import / Export (one TOML file, run by the host)
//! and, for a custom skin, its name and key colors with the text contrast
//! they give (docs/ui/skins.md).

use bae_prefs::keys;
use egui::{Color32, RichText, Ui, vec2};

use super::{SettingsDialog, button_enabled, tr};
use crate::dialog;
use crate::skin::{self, KeyColor, Skin};
use crate::theme::color;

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

/// A hover preview never enters the editable draft, so a mouse sweep,
/// changing pages or confirming another setting cannot save a transient skin.
#[derive(Default)]
pub(super) struct Hover {
    // Do not decode and validate the user's skin files on every repaint.
    pub(super) cards: Option<[std::sync::Arc<[Skin]>; 2]>,
    pending_cards: [usize; 2],
    motion: bool,
    pub(super) seen: bool,
    pub(super) open: bool,
    pending: Option<(String, f64)>,
    pub(super) preview: Option<bae_prefs::Preferences>,
}

const HOVER_DELAY: f64 = 0.15;

impl SettingsDialog {
    pub fn recover_skin(&mut self, current: &bae_prefs::Preferences) {
        self.recovered_skin = Some(current.str(keys::SKIN).to_owned());
    }

    pub fn apply_saved(&self, prefs: &bae_prefs::Preferences) {
        if self.recovered_skin.is_some() {
            super::apply_classic(prefs);
        } else {
            super::apply(prefs);
        }
    }

    pub(super) fn confirm_skin(&mut self, saved: &mut bae_prefs::Preferences) {
        if self.skin_chosen {
            self.recovered_skin = None;
        } else if let Some(id) = &self.recovered_skin {
            saved.set(keys::SKIN, id.as_str());
        }
    }

    pub fn refresh_skin_cards(&mut self) {
        self.skin_hover.cards = None;
    }

    pub(super) fn restore_skin(&mut self) {
        self.skin_hover.pending = None;
        self.display_changed |= self.skin_hover.preview.take().is_some();
    }

    fn hover_skin(&mut self, now: f64, id: &str) -> f64 {
        self.skin_hover.seen = true;
        if self
            .skin_hover
            .pending
            .as_ref()
            .is_none_or(|(old, _)| old != id)
        {
            self.restore_skin();
            self.skin_hover.pending = Some((id.to_owned(), now));
        }
        let since = self.skin_hover.pending.as_ref().unwrap().1;
        let remaining = since + HOVER_DELAY - now;
        if remaining <= 0. && self.skin_hover.preview.is_none() {
            let mut preview = self.draft.clone();
            preview.set(self.picker_key(), id);
            self.skin_hover.preview = Some(preview);
            self.display_changed = true;
        }
        remaining
    }

    fn picker_key(&self) -> &'static str {
        if self.skin_hover.motion {
            keys::MOTION_SKIN
        } else {
            keys::SKIN
        }
    }

    fn skins(&mut self, motion: bool) -> std::sync::Arc<[Skin]> {
        self.skin_hover.cards.get_or_insert_with(|| {
            let (mut list, pending) = skin::cards(&self.draft);
            self.skin_hover.pending_cards = pending;
            let mut profiles = Vec::new();
            for (id, name) in [("follow", "Follow Skin"), ("default", "Default Motion")] {
                let mut choice = list[0].clone();
                choice.id = id.into();
                choice.name = tr(name).to_owned();
                choice.name_zh.clear();
                profiles.push(choice);
            }
            profiles.extend(list.iter().filter(|s| s.has_motion()).cloned());
            list.retain(|s| !s.motion_only());
            [list.into(), profiles.into()]
        })[usize::from(motion)]
        .clone()
    }

    pub(super) fn skin_control(&mut self, ui: &mut Ui, key: &'static str) {
        let motion = key == keys::MOTION_SKIN;
        let skins = self.skins(motion);
        let current = skins
            .iter()
            .find(|s| s.id == self.draft.str(key))
            .unwrap_or(&skins[0]);
        let height = ui.spacing().interact_size.y.max(dialog::CONTROL_H);
        dialog::line(ui, height, |ui| {
            ui.spacing_mut().interact_size.y = height;
            self.label(ui, tr(if motion { "Response Motion" } else { "Skin" }));
            ui.add_space(8.);
            let (rect, _) = ui.allocate_exact_size(vec2(47., 24.), egui::Sense::hover());
            thumbnail(ui, current, rect.shrink(1.), motion);
            ui.painter().rect_stroke(
                rect,
                3.,
                egui::Stroke::new(1., color::DIVIDER),
                egui::StrokeKind::Inside,
            );
            ui.add_space(8.);
            let name = current.display_name();
            let width = (ui.clip_rect().right() - ui.cursor().left() - 112.).clamp(64., 190.);
            let mut job = egui::text::LayoutJob::simple_singleline(
                name.into(),
                crate::theme::body(),
                color::TEXT_STRONG,
            );
            job.wrap.max_width = width;
            job.wrap.max_rows = 1;
            let label = ui.fonts_mut(|f| f.layout_job(job));
            let (rect, response) =
                ui.allocate_exact_size(vec2(label.size().x, 24.), egui::Sense::hover());
            ui.painter().galley(
                rect.left_center() - vec2(0., label.size().y / 2.),
                label,
                color::TEXT_STRONG,
            );
            response.on_hover_text(name);
            ui.add_space(16.);
            if dialog::button(ui, tr("Change..."), 0.).clicked() {
                self.skin_hover.motion = motion;
                self.skin_hover.open = true;
                self.requests.push(skin::LOAD_PLUGGED.to_owned());
            }
        });
        if motion {
            dialog::line(ui, height, |ui| {
                let name = tr("Agent Pointer Size");
                self.label(ui, name);
                ui.add_space(8.);
                crate::pointers::size_control(ui, &crate::pointers::preferences(), name);
            });
        }
    }

    pub(super) fn skin_picker(&mut self, ctx: &egui::Context) {
        let motion = self.skin_hover.motion;
        let key = self.picker_key();
        let skins = self.skins(motion);
        let current = self.draft.str(key);
        let mut index = skins.iter().position(|s| s.id == current).unwrap_or(0);
        let frame = egui::Frame::popup(&ctx.global_style())
            .fill(dialog::DIALOG_BG)
            .stroke(egui::Stroke::new(1., color::DIVIDER))
            .inner_margin(16)
            .corner_radius(6);
        let picker = egui::Modal::new(egui::Id::new("bae-skin-picker"))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(80))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = vec2(8., 8.);
                let width = (ctx.content_rect().width() - 64.).clamp(360., 600.);
                ui.set_width(width);
                ui.label(
                    RichText::new(tr(if motion { "Response Motion" } else { "Skin" }))
                        .size(16.)
                        .color(color::TEXT_STRONG),
                );
                let gap = ui.spacing().item_spacing.x;
                ui.spacing_mut().scroll.floating = false;
                let room = (ctx.content_rect().height() - 158.).max(96.);
                egui::ScrollArea::vertical()
                    .id_salt("skin-grid")
                    .max_height(room.min(580.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let card_width = (ui.available_width() - 3. * gap) / 4.;
                        let total =
                            skins.len() + self.skin_hover.pending_cards[usize::from(motion)];
                        for row in (0..total).step_by(4) {
                            ui.horizontal_top(|ui| {
                                for slot in row..(row + 4).min(total) {
                                    let Some(skin) = skins.get(slot) else {
                                        let height = picture_size(card_width).y + 32.;
                                        let (rect, _) = ui.allocate_exact_size(
                                            vec2(card_width, height),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect_filled(rect.shrink(5.), 3., color::FIELD);
                                        continue;
                                    };
                                    let response = ui
                                        .push_id(&skin.id, |ui| {
                                            card(
                                                ui,
                                                skin,
                                                skins[index].id == skin.id,
                                                card_width,
                                                motion,
                                            )
                                        })
                                        .inner;
                                    if response.clicked() {
                                        self.restore_skin();
                                        self.skin_edit = None;
                                        index = skins
                                            .iter()
                                            .position(|s| s.id == skin.id)
                                            .unwrap_or(index);
                                        self.set(key, skin.id.clone());
                                    } else if response.hovered()
                                        && skins[index].id != skin.id
                                        && (response.is_pointer_button_down_on()
                                            || !ui.input(|i| i.pointer.any_down()))
                                    {
                                        let delay = self.hover_skin(ui.input(|i| i.time), &skin.id);
                                        if delay > 0. {
                                            ctx.request_repaint_after(
                                                std::time::Duration::from_secs_f64(delay),
                                            );
                                        }
                                    }
                                }
                            });
                        }
                        if !motion && skins[index].is_custom() {
                            ui.separator();
                            self.custom_skin_editor(ui, skins[index].clone());
                        }
                    });
                ui.separator();
                self.skin_actions(ui, &skins[index]);
            });
        if !self.confirm_layout
            && !crate::color_picker::open_last_pass(ctx)
            && (picker.should_close() || !self.skin_hover.open)
        {
            self.skin_hover.open = false;
            self.skin_edit = None;
            self.restore_skin();
        }
    }

    fn skin_actions(&mut self, ui: &mut Ui, selected: &Skin) {
        ui.horizontal(|ui| {
            let motion = self.skin_hover.motion;
            if !motion && dialog::button(ui, tr("Duplicate as Custom Skin"), 0.).clicked() {
                self.duplicate_skin(selected);
            }
            if button_enabled(ui, self.handles(IMPORT_SKIN), tr("Import Skin...")) {
                self.requests.push(IMPORT_SKIN.to_owned());
            }
            if !motion
                && selected
                    .extension
                    .as_ref()
                    .is_some_and(|e| !e.layout.center.is_empty() || !e.layout.toolbar.is_empty())
            {
                if self.use_skin_layout() {
                    if dialog::button(ui, tr("Keep Current Layout"), 0.).clicked() {
                        self.suggested_for = None;
                    }
                } else if dialog::button(ui, tr("Suggested Layout..."), 0.).clicked() {
                    self.confirm_layout = true;
                }
            }
            crate::widgets::menu_button(ui, "⋯", |ui| {
                if ui
                    .add_enabled(
                        self.handles(EXPORT_SKIN)
                            && !matches!(selected.id.as_str(), "follow" | "default"),
                        egui::Button::new(tr("Export Skin...")),
                    )
                    .clicked()
                {
                    self.requests.push(EXPORT_SKIN.to_owned());
                    ui.close();
                }
                if selected.is_custom() && ui.button(tr("Delete Skin")).clicked() {
                    self.delete_skin(selected);
                    ui.close();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if dialog::button(ui, tr("Close"), 0.).clicked() {
                    self.skin_hover.open = false;
                }
            });
        });
    }

    /// A new custom skin from `from`, selected.
    fn duplicate_skin(&mut self, from: &Skin) {
        let mut copy = from.clone();
        copy.id = skin::new_custom_id(&self.draft);
        copy.name = tr("{name} Copy")
            .replace("{name}", from.display_name())
            .chars()
            .take(64)
            .collect();
        copy.name_zh = String::new();
        if skin::preset(&from.id).is_some() {
            copy.base = from.id.clone();
        }
        self.store_skin(&copy);
        self.skin_edit = None;
        self.set(keys::SKIN, copy.id);
    }

    fn delete_skin(&mut self, skin: &Skin) {
        self.draft.remove_custom_skin(&skin.id);
        self.skin_hover.cards = None;
        let base = if skin::preset(&skin.base).is_some() {
            skin.base.clone()
        } else {
            skin::ADOBE.to_owned()
        };
        self.skin_edit = None;
        if self.draft.str(keys::SKIN) == skin.id {
            self.set(keys::SKIN, base);
        }
        if self.draft.str(keys::MOTION_SKIN) == skin.id {
            self.set(keys::MOTION_SKIN, "default");
        }
        self.display_changed = true;
    }

    fn store_skin(&mut self, skin: &Skin) {
        if self.draft.set_custom_skin(&skin.id, skin.to_json()) {
            self.skin_hover.cards = None;
            self.display_changed = true;
        }
    }
}

/// Apply only changed fields. Unrelated widget metrics, layout and the
/// original color and label tables must survive editing a skin.
fn tune(skin: &mut Skin, section: &str, key: &str, value: toml::Value) -> Result<(), String> {
    let mut tables = skin
        .extension
        .as_ref()
        .map(|e| e.tables.clone())
        .unwrap_or_default();
    let table = tables
        .entry(section.to_owned())
        .or_insert_with(|| toml::Value::Table(Default::default()));
    table
        .as_table_mut()
        .ok_or("invalid skin table")?
        .insert(key.to_owned(), value);
    let extension = bae_prefs::skin::resolve_extension(tables)?;
    if skin::preset(&skin.base).is_none() {
        skin.base = skin::ADOBE.to_owned();
    }
    skin.extension = Some(std::sync::Arc::new(extension));
    Ok(())
}

fn detail_label(ui: &mut Ui, label: &str) {
    let edge = ui.cursor().left();
    ui.label(tr(label));
    ui.add_space((edge + 126. - ui.cursor().left()).max(0.));
}

impl SettingsDialog {
    fn tune_skin(&mut self, ui: &mut Ui, skin: &mut Skin) {
        use skin::Density;
        let s = skin.style();
        let mut change = None;
        ui.label(RichText::new(tr("Skin Details")).color(color::TEXT_STRONG));
        let slider = |ui: &mut Ui, label: &str, mut v: f64, range, step: f64, unit: &str| {
            let mut changed = false;
            ui.horizontal(|ui| {
                detail_label(ui, label);
                let (rect, _) = ui.allocate_exact_size(vec2(176., 20.), egui::Sense::hover());
                changed = crate::widgets::ae_slider(ui, rect, &mut v, range, tr(label)).changed();
                v = (v / step).round() * step;
                ui.label(RichText::new(format!("{v}{unit}")).color(color::ACCENT));
            });
            changed.then_some(v)
        };
        if let Some(radius) = slider(
            ui,
            "Corner Radius",
            f64::from(s.shape.radius.unwrap_or(3)),
            0.0..=16.0,
            1.,
            "",
        ) {
            change = Some(("shape", "radius", toml::Value::Integer(radius as i64)));
        }
        let mut density = match s.shape.density {
            Density::Compact => 0,
            Density::Standard => 1,
            Density::Roomy => 2,
        };
        ui.horizontal(|ui| {
            detail_label(ui, "Spacing");
            if crate::widgets::dropdown(
                ui,
                "skin-density",
                &mut density,
                &[tr("Compact"), tr("Standard"), tr("Roomy")],
                176.,
            )
            .changed()
            {
                let key = ["compact", "standard", "roomy"][density];
                change = Some(("shape", "density", toml::Value::String(key.to_owned())));
            }
        });
        if let Some(size) = slider(
            ui,
            "Interface Font Size",
            f64::from(s.font.size),
            f64::from(s.font.small.max(11.))..=16.0,
            0.5,
            "",
        ) {
            change = Some(("font", "size", toml::Value::Float(size)));
        }
        if let Some(percent) = slider(
            ui,
            "Panel Opacity",
            f64::from(s.background.opacity) * 100.,
            80.0..=100.0,
            1.,
            "%",
        ) {
            change = Some(("background", "opacity", toml::Value::Float(percent / 100.)));
        }
        if let Some((section, key, value)) = change {
            match tune(skin, section, key, value) {
                Ok(()) => self.store_skin(skin),
                Err(message) => tracing::warn!("skin edit rejected: {message}"),
            }
        }
    }

    /// Name, key colors and the contrast of body text.
    fn custom_skin_editor(&mut self, ui: &mut Ui, mut skin: Skin) {
        ui.horizontal(|ui| {
            detail_label(ui, "Skin Name:");
            let mut name = skin.name.clone();
            let r = ui.add(
                egui::TextEdit::singleline(&mut name)
                    .char_limit(64)
                    .desired_width(200.0),
            );
            crate::dialog::select_on_entry(&r, &name);
            if r.changed() && !name.trim().is_empty() {
                skin.name = name;
                self.store_skin(&skin);
            }
        });
        ui.columns(4, |columns| {
            for (column, key) in columns.iter_mut().zip(KeyColor::ALL) {
                let c = skin.key_color(key);
                let rgb = [c.r(), c.g(), c.b()].map(|v| f64::from(v) / 255.0);
                let mut picked = [rgb[0], rgb[1], rgb[2], 1.0];
                let label = tr(key.label());
                let edit = column
                    .horizontal(|ui| {
                        let text = ui.painter().layout(
                            label.to_owned(),
                            crate::theme::body(),
                            color::TEXT,
                            (ui.available_width() - 36.).max(40.),
                        );
                        ui.label(text);
                        crate::color_picker::color_button(
                            ui,
                            ("skin-key", key.token()),
                            &mut picked,
                            vec2(28., 16.),
                            label,
                            label,
                        )
                    })
                    .inner;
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
        self.tune_skin(ui, &mut skin);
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
        Ok(self.import_resolved(Skin::from_toml(&id, text)?))
    }

    /// Select a fully validated file, including its already decoded assets.
    pub fn import_resolved(&mut self, mut imported: Skin) -> String {
        let id = imported.id.clone();
        if imported.name.trim().is_empty() {
            imported.name = tr("Imported Skin").to_owned();
        }
        let name = imported.name.clone();
        self.store_skin(&imported);
        self.skin_edit = None;
        self.skin_hover.motion = imported.motion_only()
            || (self.skin_hover.motion && self.skin_hover.open && imported.has_motion());
        self.set(self.picker_key(), id);
        name
    }

    /// The selected skin for Export…: a file name (without extension) and
    /// the file's text.
    pub fn skin_to_export(&self) -> Option<(String, String)> {
        self.skin_and_stem()
            .map(|(stem, skin)| (stem, skin.to_toml()))
    }

    /// The selected skin including its optional package resources.
    pub fn skin_and_stem(&self) -> Option<(String, Skin)> {
        let id = self.draft.str(self.picker_key());
        let skin = skin::all(&self.draft).into_iter().find(|s| s.id == id)?;
        let stem: String = skin
            .display_name()
            .chars()
            .map(|c| if "/\\:*?\"<>|".contains(c) { '-' } else { c })
            .collect();
        Some((stem.trim().to_owned(), skin))
    }
}

/// Paint the same miniature for the chooser and the first-launch window.
pub fn paint_skin_thumbnail(ui: &Ui, skin: &Skin, rect: egui::Rect) {
    use egui::Rect;
    let painter = ui.painter();
    let p = &skin.colors;
    let style = skin.style();
    let mut mesh = crate::theme::true_color_mesh(ui.ctx());
    let mut tile = |x: f32, y: f32, w: f32, h: f32, color: Color32| {
        let point =
            |x: f32, y: f32| rect.min + vec2(x * rect.width() / 112., y * rect.height() / 57.);
        let area = Rect::from_min_max(point(x, y), point(x + w, y + h));
        mesh.add_rect_with_uv(
            area,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            color,
        );
    };
    let rgb = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    let header = style.parts.header_fill.map_or(p.panel, rgb);
    let indicator = style.parts.tab_ink.map_or(p.text, rgb);
    tile(0., 0., 112., 57., p.window);
    if rect.width() >= 250. {
        // The large cards show the sides of the actual workspaces. Keep all
        // samples flat and independent of the currently previewed palette.
        let bae = skin.id == "bae-slate";
        let left = if bae { 20. } else { 23. };
        let right = if bae { 90. } else { 92. };
        let split = if bae { 37. } else { 34. };
        for (x, w) in [
            (0., left),
            (left + 0.6, right - left - 1.2),
            (right, 112. - right),
        ] {
            tile(x, 0., w, split, p.panel);
            tile(x, 0., w, 5., header);
            tile(x + 1.5, 2., 9., 0.6, p.text);
            tile(x + 1.5, 4., 9., 0.6, indicator);
        }
        tile(1.5, 6., left - 3., 3., p.field);
        for i in 0..4 {
            let y = 11. + 4. * i as f32;
            tile(2., y, 2., 2., skin.labels[i]);
            tile(5., y + 0.5, [10., 8., 12., 9.][i], 0.7, p.text);
        }
        tile(left + 3., 6., right - left - 6., split - 8., p.field);
        tile(37., 11., 38., 18., p.accent_dim);
        tile(46., 15., 20., 10., p.accent);
        for i in 0..5 {
            let y = 6. + i as f32 * if bae { 3. } else { 5. };
            tile(right + 1., y, 110. - right, 2.5, p.surface);
            tile(
                right + 2.,
                y + 0.9,
                [8., 11., 7., 13., 10.][i],
                0.6,
                p.text_dim,
            );
        }
        if bae {
            tile(right, 22., 112. - right, 5., header);
            tile(right + 2., 24., 11., 0.7, p.text);
            tile(right + 2., 26., 11., 0.6, indicator);
            tile(right + 1., 28., 110. - right, 3., p.field);
        }
        tile(0., split + 0.6, 112., 56.4 - split, p.surface);
        tile(1., split + 2., 12., 0.8, p.accent);
        for i in 0..4 {
            let y = split + 4. + i as f32 * 4.;
            tile(0., y, 35., 3.5, p.row);
            tile(2., y + 1., 2., 1.5, skin.labels[i]);
            tile(6., y + 1.2, [10., 14., 8., 15.][i], 0.7, p.text);
            tile(
                [36., 48., 55., 36.][i],
                y,
                [62., 49., 30., 75.][i],
                3.5,
                skin.labels[[7, 4, 0, 3][i]],
            );
        }
        tile(65., split + 1., 0.6, 56. - split, p.playhead);
        tile(63.8, split + 1., 3., 2., p.playhead);
        painter.add(egui::Shape::mesh(mesh));
        return;
    }
    tile(0., 0., 35., 34., p.panel);
    tile(36., 0., 76., 34., p.surface);
    tile(0., 0., 112., 7., header);
    tile(3., 3., 15., 1., p.text);
    tile(3., 6., 15., style.parts.tab_line, indicator);
    tile(39., 3., 18., 1., p.text_dim);
    tile(3., 10., 29., 5., p.field);
    for row in 0..3 {
        let y = 18. + 5. * row as f32;
        tile(3., y, 3., 3., skin.labels[row]);
        tile(8., y + 1., [17., 22., 14.][row], 1., p.text);
    }
    tile(50., 9., 48., 23., p.field);
    tile(61., 15., 26., 11., p.accent_dim);
    tile(68., 18., 12., 5., p.accent);
    tile(0., 35., 112., 22., p.surface);
    for row in 0..3 {
        let y = 39. + 6. * row as f32;
        tile(0., y, 35., 5., p.row);
        tile(3., y + 2., [16., 21., 13.][row], 1., p.text_dim);
        tile(
            [39., 54., 46.][row],
            y,
            [49., 52., 24.][row],
            4.,
            skin.labels[[7, 4, 0][row]],
        );
    }
    tile(63., 35., 1., 22., p.playhead);
    tile(61., 35., 5., 3., p.playhead);
    painter.add(egui::Shape::mesh(mesh));
}

/// A miniature of this skin, painted on a white texture to keep its own
/// palette even when another skin or a brighter theme is active.
fn thumbnail(ui: &Ui, skin: &Skin, rect: egui::Rect, motion: bool) {
    if !motion {
        return paint_skin_thumbnail(ui, skin, rect);
    }
    let p = ui.painter();
    p.rect_filled(rect, 3., color::FIELD);
    if crate::pointers::thumbnail(p, skin, rect) {
        return;
    }
    let n = 6;
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let pos =
            rect.min + rect.size() * vec2(0.14 + 0.72 * t, 0.68 - 0.38 * (1. - (1. - t).powi(3)));
        p.circle_filled(
            pos,
            (rect.height() * 0.1).max(1.5),
            if i + 1 == n {
                color::ACCENT
            } else {
                color::TEXT_DIM
            },
        );
    }
}

fn picture_size(width: f32) -> egui::Vec2 {
    let scale = ((width - 10.) / 112.).min(1.);
    vec2(112. * scale, (57. * scale).round())
}

fn card(ui: &mut Ui, skin: &Skin, selected: bool, width: f32, motion: bool) -> egui::Response {
    use egui::{Rect, Sense, Stroke, StrokeKind, WidgetInfo, WidgetType};
    let size = picture_size(width);
    let picture_h = size.y;
    let name = skin.display_name();
    let mut job = egui::text::LayoutJob::simple(
        name.into(),
        crate::theme::small(),
        color::TEXT_STRONG,
        width - 12.,
    );
    job.halign = egui::Align::Center;
    let label = ui.fonts_mut(|f| f.layout_job(job));
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, picture_h + 16. + label.size().y.max(16.)),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, name));
    if skin.is_custom() {
        crate::a11y::value_source(&response, crate::a11y::VERBATIM_VALUE);
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    let border = if selected || response.has_focus() {
        color::ACCENT
    } else if response.hovered() {
        color::TEXT
    } else {
        color::DIVIDER
    };
    painter.rect_filled(
        rect,
        5.,
        if response.hovered() {
            color::HOVER
        } else {
            color::FIELD
        },
    );
    painter.rect_stroke(
        rect,
        5.,
        Stroke::new(if selected { 2. } else { 1. }, border),
        StrokeKind::Inside,
    );

    let thumb = Rect::from_center_size(rect.center_top() + vec2(0., 5. + picture_h / 2.), size);
    thumbnail(ui, skin, thumb, motion);

    let pos = rect.center_top() + vec2(0., picture_h + 10.);
    painter.galley(pos, label, color::TEXT_STRONG);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tuning_round_trips_without_replacing_other_metrics_or_the_base() {
        let source = "skin_version = 2\nbase='nord'\n[parts]\nknob=9";
        let mut custom = Skin::from_toml("custom-1", source).unwrap();
        let colors = custom.colors;
        tune(&mut custom, "shape", "radius", 12_i64.into()).unwrap();
        tune(&mut custom, "font", "size", 14_f64.into()).unwrap();
        tune(&mut custom, "background", "opacity", 0.88_f64.into()).unwrap();
        let saved = Skin::from_json(&custom.id, &custom.to_json()).unwrap();
        assert_eq!(saved.base, "nord");
        assert_eq!(saved.colors, colors);
        assert_eq!(saved.style().parts.knob, 9.);
        assert_eq!(saved.style().shape.radius, Some(12));
        assert_eq!(saved.style().font.size, 14.);
        assert_eq!(saved.style().background.opacity, 0.88);
        assert!(tune(&mut custom, "font", "size", 100_f64.into()).is_err());
        assert_eq!(custom, saved);
    }

    #[test]
    fn motion_import_leaves_the_palette_in_place() {
        let mut dialog = SettingsDialog::default();
        dialog.open(Some("appearance"), &bae_prefs::Preferences::default());
        dialog.set(keys::SKIN, "nord");
        dialog
            .import_skin("skin_version=2\n[motion]\nbounce=0.15")
            .unwrap();
        assert_eq!(dialog.draft().str(keys::SKIN), "nord");
        assert_eq!(dialog.draft().str("appearance.motion_skin"), "custom-1");
    }

    #[test]
    fn hovering_waits_and_does_not_save_or_notify_the_project() {
        let mut dialog = SettingsDialog::default();
        let store = bae_prefs::PrefsStore::default();
        let generation = store.generation();
        dialog.open(Some("appearance"), &store.current());
        assert!(dialog.hover_skin(0., "nord") > 0.);
        assert!(dialog.hover_skin(0.149, "nord") > 0.);
        assert!(dialog.take_display_preview().is_none());
        assert!(dialog.hover_skin(0.150, "codex") > 0.);
        assert!(dialog.take_display_preview().is_none());
        dialog.hover_skin(0.301, "codex");
        store.preview_display(dialog.take_display_preview());
        assert_eq!(store.display().str(keys::SKIN), "codex");
        assert_eq!(store.current().str(keys::SKIN), skin::ADOBE);
        assert_eq!(dialog.draft().str(keys::SKIN), skin::ADOBE);
        dialog.restore_skin();
        store.preview_display(dialog.take_display_preview());
        assert_eq!(store.display().str(keys::SKIN), skin::ADOBE);
        assert_eq!(store.generation(), generation);
    }
}
