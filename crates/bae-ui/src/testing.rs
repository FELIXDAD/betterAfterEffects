//! Helpers for tests that run the UI headless, in this crate and in the crates built
//! on it.
//!
//! egui's bundled fonts are off (see [`theme::system_ui_fonts`]), so an
//! `egui::Context::default()` has no fonts: text lays out empty, and a text edit's
//! selection collapses to nothing. Tests take their context from [`ctx_with_fonts`]
//! instead, which gets the fonts the app's window gets.

use crate::theme;

/// An egui context with the UI's system fonts installed, as the app installs them
/// before its first frame ([`theme::install_fonts`]).
///
/// The fonts load on the calling thread (once per process, cached), not on the
/// background thread the app starts with [`theme::prefetch_system_ui_fonts`], so
/// the first pass run on the returned context already has them.
pub fn ctx_with_fonts() -> egui::Context {
    let ctx = egui::Context::default();
    theme::install_fonts(&ctx);
    ctx
}

/// For a harness that creates its own context and runs the first pass at once
/// (egui_kittest's `Harness::builder().build_ui_state(..)`), where
/// [`ctx_with_fonts`] cannot be used. Call it first in the harness's UI closure:
/// on the context's first pass it installs the UI fonts, which take effect from the
/// next pass, and discards this pass, so egui runs it again with the fonts; the
/// caller draws nothing and returns when it gets `true`. kittest's first pass has
/// no input, so the discarded pass loses no events.
pub fn first_pass_installs_fonts(ctx: &egui::Context) -> bool {
    let installed = egui::Id::new("bae_ui::testing::fonts_installed");
    if ctx.data(|d| d.get_temp::<bool>(installed)).is_some() {
        return false;
    }
    ctx.data_mut(|d| d.insert_temp(installed, true));
    theme::install_fonts(ctx);
    ctx.request_discard("bae_ui::testing: UI fonts installed");
    true
}

/// What egui says in a picture about controls that have the same ID (in red, in debug builds
/// only): a click would go to the wrong one. Nothing, where all is right. Of a second pass or a
/// later one: a first one may only find out how large things are.
pub fn clashes(output: &egui::FullOutput) -> Vec<String> {
    fn see(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Vec(all) => all.iter().for_each(|s| see(s, out)),
            egui::Shape::Text(text) if text.galley.text().contains(" use of ") => {
                let at = text.pos;
                out.push(format!("{} at {at:?}", text.galley.text()));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for shape in &output.shapes {
        see(&shape.shape, &mut out);
    }
    out
}

/// The lines `draw` puts in a menu, as screen readers get them: each
/// button, checkbox or radio line's title (a submenu's arrow left out),
/// whether it can be chosen and its check mark, top to bottom. Separators
/// are not lines. For checking a menu's system-menu lines
/// ([`crate::native_menu::top_lines`]) against the drawn ones.
pub fn drawn_menu_lines(
    ctx: &egui::Context,
    mut draw: impl FnMut(&mut egui::Ui),
) -> Vec<crate::native_menu::MenuLine> {
    use egui::accesskit::{Role, Toggled};
    ctx.enable_accesskit();
    let input = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 2000.0),
        )),
        ..Default::default()
    };
    // The second pass: a first one may be a sizing pass, where nothing can
    // be clicked (all lines would read greyed).
    let mut update = None;
    for _ in 0..2 {
        let mut output = ctx.run_ui(input(), |ui| draw(ui));
        output.textures_delta.clear();
        update = output.platform_output.accesskit_update;
    }
    let Some(update) = update else {
        return Vec::new();
    };
    let mut lines: Vec<(f64, f64, crate::native_menu::MenuLine)> = update
        .nodes
        .iter()
        .filter(|(_, n)| {
            matches!(
                n.role(),
                Role::Button | Role::CheckBox | Role::RadioButton | Role::MenuItem
            )
        })
        .map(|(_, n)| {
            let (y, x) = n.bounds().map_or((0.0, 0.0), |b| (b.y0, b.x0));
            let label = n.label().unwrap_or_default();
            let label = label.trim_end_matches(crate::widgets::SUBMENU_ARROW).trim();
            let line = crate::native_menu::MenuLine {
                label: label.to_owned(),
                enabled: !n.is_disabled(),
                checked: n.toggled().map(|t| t == Toggled::True),
            };
            (y, x, line)
        })
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    lines.into_iter().map(|(_, _, l)| l).collect()
}

/// Pictures of what egui draws, made on the processor: for windows to look at where there is no
/// graphics card, and for pull requests. (What the program draws on the card itself, a canvas,
/// is left out.)
#[derive(Default)]
pub struct Camera {
    textures: std::collections::HashMap<egui::TextureId, Texture>,
}

/// A texture, and how it is looked up.
struct Texture {
    image: egui::ColorImage,
    options: egui::TextureOptions,
}

impl Camera {
    /// A pass nobody wants to see: only its textures are kept, they are said once.
    pub fn skip(&mut self, mut output: egui::FullOutput) {
        self.learn(&mut output);
        self.forget(&mut output);
    }

    /// The pixels of a pass. All passes of the context before have to have been here.
    pub fn take(&mut self, ctx: &egui::Context, mut output: egui::FullOutput) -> egui::ColorImage {
        self.learn(&mut output);
        let scale = output.pixels_per_point;
        let screen = ctx.content_rect().size() * scale;
        let size = [screen.x.ceil() as usize, screen.y.ceil() as usize];
        let mut picture = egui::ColorImage::filled(size, egui::Color32::TRANSPARENT);
        for part in ctx.tessellate(std::mem::take(&mut output.shapes), scale) {
            let egui::epaint::Primitive::Mesh(mesh) = &part.primitive else {
                continue;
            };
            let Some(texture) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let clip = part.clip_rect * scale;
            for corners in mesh.indices.as_chunks::<3>().0 {
                let corner = |i: usize| mesh.vertices[corners[i] as usize];
                triangle(
                    &mut picture,
                    texture,
                    clip,
                    [corner(0), corner(1), corner(2)],
                    scale,
                );
            }
        }
        self.forget(&mut output);
        picture
    }

    /// The textures that are used for the last time in this pass.
    fn forget(&mut self, output: &mut egui::FullOutput) {
        for id in output.textures_delta.free.drain() {
            self.textures.remove(&id);
        }
    }

    fn learn(&mut self, output: &mut egui::FullOutput) {
        for (id, deltas) in output.textures_delta.set.drain() {
            for delta in deltas {
                let egui::ImageData::Color(new) = delta.image;
                match (delta.pos, self.textures.get_mut(&id)) {
                    (Some([x, y]), Some(Texture { image: old, .. })) => {
                        for (row, line) in new.pixels.chunks(new.size[0]).enumerate() {
                            let at = (y + row) * old.size[0] + x;
                            old.pixels[at..at + line.len()].copy_from_slice(line);
                        }
                    }
                    _ => {
                        let image = (*new).clone();
                        let options = delta.options;
                        self.textures.insert(id, Texture { image, options });
                    }
                }
            }
        }
    }
}

/// Fills a triangle: its corners' colors, times the texture, over what is there.
fn triangle(
    picture: &mut egui::ColorImage,
    texture: &Texture,
    clip: egui::Rect,
    mut corners: [egui::epaint::Vertex; 3],
    scale: f32,
) {
    let cross = |a: egui::Vec2, b: egui::Vec2| a.x * b.y - a.y * b.x;
    let at = |c: &egui::epaint::Vertex| (c.pos.to_vec2() * scale).to_pos2();
    let mut whole = cross(
        at(&corners[1]) - at(&corners[0]),
        at(&corners[2]) - at(&corners[0]),
    );
    if whole < 0.0 {
        corners.swap(1, 2);
        whole = -whole;
    }
    if whole < 1e-6 {
        return;
    }
    let [a, b, c] = [at(&corners[0]), at(&corners[1]), at(&corners[2])];
    let bounds = egui::Rect::from_points(&[a, b, c]).intersect(clip);
    let [wide, high] = picture.size;
    // (A pixel belongs to a triangle when its middle is in it; on an edge that two share, to one.)
    let edge = |from: egui::Pos2, to: egui::Pos2, p: egui::Pos2| {
        let along = to - from;
        let side = cross(along, p - from);
        let ours = along.y < 0.0 || (along.y == 0.0 && along.x > 0.0);
        (side > 0.0 || (side == 0.0 && ours)).then_some(side / whole)
    };
    let rows = bounds.top().max(0.0).floor() as usize..(bounds.bottom().max(0.0).ceil() as usize);
    let columns = bounds.left().max(0.0).floor() as usize..bounds.right().max(0.0).ceil() as usize;
    for y in rows.start..rows.end.min(high) {
        for x in columns.start..columns.end.min(wide) {
            let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
            if !clip.contains(p) {
                continue;
            }
            let (Some(near_a), Some(near_b), Some(near_c)) =
                (edge(b, c, p), edge(c, a, p), edge(a, b, p))
            else {
                continue;
            };
            let near = [near_a, near_b, near_c];
            let uv = (0..3).fold(egui::Vec2::ZERO, |uv, i| {
                uv + corners[i].uv.to_vec2() * near[i]
            });
            let texel = sample(texture, uv);
            let under = &mut picture.pixels[y * wide + x];
            let color: [f32; 4] = std::array::from_fn(|n| {
                let own: f32 = (0..3)
                    .map(|i| f32::from(corners[i].color[n]) * near[i])
                    .sum();
                own * texel[n] / 255.0
            });
            let left = 1.0 - color[3] / 255.0;
            let [r, g, b, a] =
                std::array::from_fn(|n| (color[n] + f32::from(under[n]) * left).round() as u8);
            *under = egui::Color32::from_rgba_premultiplied(r, g, b, a);
        }
    }
}

/// The texture there, between its texels unless it is one that keeps them apart.
fn sample(Texture { image, options }: &Texture, uv: egui::Vec2) -> [f32; 4] {
    let [wide, high] = image.size;
    let (mut x, mut y) = (uv.x * wide as f32 - 0.5, uv.y * high as f32 - 0.5);
    if options.magnification == egui::TextureFilter::Nearest {
        (x, y) = (x.round(), y.round());
    }
    let (left, top) = (x.floor(), y.floor());
    let (right_part, low_part) = (x - left, y - top);
    let texel = |x: f32, y: f32| {
        let at = |v: f32, size: usize| match options.wrap_mode {
            egui::TextureWrapMode::Repeat => v.rem_euclid(size as f32) as usize % size,
            _ => (v.max(0.0) as usize).min(size - 1),
        };
        image.pixels[at(y, high) * wide + at(x, wide)]
    };
    let four = [
        (texel(left, top), (1.0 - right_part) * (1.0 - low_part)),
        (texel(left + 1.0, top), right_part * (1.0 - low_part)),
        (texel(left, top + 1.0), (1.0 - right_part) * low_part),
        (texel(left + 1.0, top + 1.0), right_part * low_part),
    ];
    std::array::from_fn(|n| four.iter().map(|(t, part)| f32::from(t[n]) * part).sum())
}

#[cfg(test)]
mod tests {
    fn first_pass_text_width(ctx: &egui::Context) -> f32 {
        let mut width = 0.0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            width = ui.label("Ag 中").rect.width();
        });
        out.textures_delta.clear();
        width
    }

    #[test]
    fn the_first_pass_lays_text_out_with_the_ui_fonts() {
        let width = first_pass_text_width(&super::ctx_with_fonts());
        assert!(width > 10.0, "text laid out {width} wide");
    }

    /// What the helper is for: without it a test's text has no width.
    #[test]
    fn a_default_context_lays_text_out_empty() {
        let width = first_pass_text_width(&egui::Context::default());
        assert_eq!(width, 0.0);
    }

    /// The first pass that draws, in the run that installed the fonts, has them;
    /// later runs draw at once.
    #[test]
    fn the_first_drawn_pass_has_fonts_when_installed_on_the_first_pass() {
        let ctx = egui::Context::default();
        let mut widths = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                if super::first_pass_installs_fonts(ui.ctx()) {
                    return;
                }
                widths.push(ui.label("Ag 中").rect.width());
            });
            out.textures_delta.clear();
        }
        assert_eq!(widths.len(), 2, "one drawn pass per run: {widths:?}");
        assert!(widths.iter().all(|w| *w > 10.0), "{widths:?}");
    }
}
