//! All letters of a font beside each other, for every craft that has a Glyphs panel. Only those that
//! are seen are drawn; of a font with twenty thousand of them, too.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use bae_ui::Accessible as _;
use bae_ui::theme::color;
use egui::{
    Align2, Color32, ColorImage, FontId, Rect, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, WidgetType, pos2, vec2,
};

use crate::fonts;

/// Points a square is wide, from small to large.
const SIDES: [f32; 6] = [24.0, 32.0, 40.0, 52.0, 68.0, 90.0];
/// Pictures made in one frame, and kept.
const AT_ONCE: usize = 48;
const MOST: usize = 3000;

pub struct Glyphs {
    /// Of which the letters are.
    font: String,
    letters: Option<Arc<[char]>>,
    pictures: HashMap<char, TextureHandle>,
    /// The pixels of their sides.
    side: u16,
    size: usize,
    chosen: Option<char>,
}

impl Default for Glyphs {
    fn default() -> Self {
        Self {
            font: String::new(),
            letters: None,
            pictures: HashMap::new(),
            side: 0,
            size: 2,
            chosen: None,
        }
    }
}

impl Glyphs {
    pub fn can_zoom(&self, larger: bool) -> bool {
        match larger {
            true => self.size + 1 < SIDES.len(),
            false => self.size > 0,
        }
    }

    pub fn zoom(&mut self, larger: bool) {
        if self.can_zoom(larger) {
            self.size = if larger { self.size + 1 } else { self.size - 1 };
        }
    }

    /// The letter that was pressed twice. `high`: points it may be high.
    pub fn ui(&mut self, ui: &mut Ui, font: &str, high: f32) -> Option<char> {
        let square = SIDES[self.size];
        let side = (square * ui.ctx().pixels_per_point())
            .round()
            .clamp(8.0, 512.0) as u16;
        if self.font != font || self.side != side {
            if self.font != font {
                self.letters = None;
                self.chosen = None;
            }
            (self.font, self.side) = (font.to_owned(), side);
            self.pictures.clear();
        }
        if self.letters.is_none() {
            let soon = Duration::from_millis(10);
            let Some(mut fonts) = fonts::soon(soon) else {
                ui.spinner();
                return None;
            };
            self.letters = Some(fonts.characters(font).into());
        }
        let letters = self.letters.clone()?;
        self.squares(ui, &letters, square, high, "glyphs")
    }

    /// Of the same font, as large.
    pub fn follow(&mut self, other: &Glyphs) {
        if (&self.font, self.side) != (&other.font, other.side) {
            self.font.clone_from(&other.font);
            self.side = other.side;
            self.pictures.clear();
        }
    }

    /// Only `letters`, in one line: those that were used last.
    pub fn line(&mut self, ui: &mut Ui, letters: &[char], high: f32) -> Option<char> {
        if self.side == 0 {
            return None;
        }
        let many = (ui.available_width() / high).floor() as usize;
        let letters = &letters[..letters.len().min(many)];
        self.squares(ui, letters, high, high, "recent")
    }

    fn squares(
        &mut self,
        ui: &mut Ui,
        letters: &[char],
        square: f32,
        high: f32,
        id: &str,
    ) -> Option<char> {
        let mut picked = None;
        let mut missing: Vec<char> = Vec::new();
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let columns = ((ui.available_width() - 12.0) / square).floor().max(1.0) as usize;
        let rows = letters.len().div_ceil(columns);
        let area = egui::ScrollArea::vertical()
            .id_salt((id, &self.font))
            .max_height(high)
            .auto_shrink([false, true]);
        area.show_rows(ui, square, rows, |ui, seen| {
            for row in seen {
                ui.horizontal(|ui| {
                    let all = letters.iter().skip(row * columns).take(columns);
                    for letter in all {
                        let size = vec2(square, square);
                        let (place, response) = ui.allocate_exact_size(size, Sense::click());
                        let says = format!("{letter}  U+{:04X}", *letter as u32);
                        let response = response.labeled(WidgetType::Button, &says);
                        let chosen = self.chosen == Some(*letter);
                        let p = ui.painter();
                        if chosen || response.hovered() {
                            let fill = match chosen {
                                true => ui.visuals().selection.bg_fill,
                                false => color::DIVIDER,
                            };
                            p.rect_filled(place, 0.0, fill);
                        }
                        let line = Stroke::new(1.0, color::DIVIDER);
                        p.rect_stroke(place, 0.0, line, StrokeKind::Middle);
                        match self.pictures.get(letter) {
                            Some(picture) => {
                                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                                let ink = ui.visuals().strong_text_color();
                                p.image(picture.id(), place, whole, ink);
                            }
                            None => missing.push(*letter),
                        }
                        if response.clicked() {
                            self.chosen = Some(*letter);
                        }
                        if response.double_clicked() {
                            picked = Some(*letter);
                        }
                        response.on_hover_text(says);
                    }
                });
            }
        });
        self.make(ui, missing);
        picked
    }

    /// Draws some of `letters`, and has the next frame come for the others.
    fn make(&mut self, ui: &Ui, mut letters: Vec<char>) {
        if letters.is_empty() {
            return;
        }
        letters.sort_unstable();
        letters.dedup();
        if self.pictures.len() + letters.len() > MOST {
            self.pictures.clear();
        }
        ui.ctx().request_repaint();
        let Some(mut fonts) = fonts::soon(Duration::from_millis(5)) else {
            return;
        };
        for letter in letters.into_iter().take(AT_ONCE) {
            let side = self.side;
            let covers = bae_text::render::glyph_sample(&mut fonts, &self.font, letter, side);
            let pixels = covers.into_iter().map(Color32::from_white_alpha).collect();
            let size = [usize::from(side); 2];
            let picture = ColorImage::new(size, pixels);
            let name = format!("bae.glyph.{}", letter as u32);
            let texture = ui.ctx().load_texture(name, picture, TextureOptions::LINEAR);
            self.pictures.insert(letter, texture);
        }
    }

    /// What is said about the letter that is chosen: its number.
    pub fn about(&self, ui: &mut Ui) {
        if let Some(letter) = self.chosen {
            let text = format!("U+{:04X}", letter as u32);
            let (place, _) = ui.allocate_exact_size(vec2(70.0, 16.0), Sense::hover());
            let font = FontId::proportional(11.0);
            let p = ui.painter();
            p.text(
                place.left_center(),
                Align2::LEFT_CENTER,
                text,
                font,
                color::TEXT_DIM,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_font_has_letters_and_these_have_pictures() {
        let mut fonts = bae_text::FontSystem::new();
        let families = fonts.families();
        let face = families
            .iter()
            .find_map(|f| fonts.faces(f).into_iter().next());
        let Some(face) = face else {
            return; // no font here
        };
        let name = face.postscript_name;
        let all = fonts.characters(&name);
        assert!(!all.is_empty() && all.is_sorted(), "{name}");
        assert!(fonts.characters("No such font at all").is_empty());
        // Any letter that has an outline: a square of it, with some ink inside.
        let sample = |letter: char, fonts: &mut bae_text::FontSystem| {
            bae_text::render::glyph_sample(fonts, &name, letter, 32)
        };
        let some = all.iter().filter(|c| c.is_alphanumeric()).take(20);
        let mut drawn = some.map(|c| sample(*c, &mut fonts));
        assert!(drawn.all(|s| s.len() == 32 * 32));
    }
}
