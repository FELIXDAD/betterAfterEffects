//! The controls AE plug-ins draw themselves (a gradient, a curve, a logo), in
//! Effect Controls. The plug-in draws in a process of its own and says how
//! ([`DrawCmd`]); clicks and drags go to it one after the other, and what it
//! changes comes back as edits of the user's, one undo step a click or drag.

use std::collections::VecDeque;
use std::time::Duration;

use bae_aex::effect::dialog::{ACTION, DialogAction, Request};
use bae_aex::effect::drawn::{
    self, Align, DrawCmd, Modifiers, PathEl, Rgba, UiAnswer, UiEvent, UiEventKind,
};
use bae_model::{PrimPath, TextDocument, Time, UndoGroup, Value};
use bae_ui::color_picker::{ColorEdit, picker};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, PanelContext};
use egui::{Color32, ColorImage, Pos2, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use kurbo::{Affine, BezPath, Cap, Stroke};
use serde_json::json;
use vello_cpu::peniko::{Fill, ImageSampler};

/// Where AE's own controls below a row begin.
const LEFT: f32 = 47.0;

/// What a drawing depends on.
#[derive(Clone, PartialEq)]
struct Look {
    values: Vec<Option<Value>>,
    size: [i32; 2],
    scale: f32,
}

/// One control, from one frame to the next.
#[derive(Default)]
pub(super) struct Own {
    texture: Option<TextureHandle>,
    /// A drawing whose text waits for the fonts.
    undrawn: Option<std::sync::Arc<UiAnswer>>,
    /// As it was when the plug-in last drew it.
    look: Option<Look>,
    /// The plug-in draws nothing.
    empty: bool,
    /// The last answer it knows.
    seen: u64,
    /// Asked at this time, and no answer yet.
    waiting: Option<f64>,
    /// The last question, and when it was asked.
    asked: Option<(Pass, Request)>,
    events: VecDeque<UiEvent>,
    /// The plug-in follows the pointer.
    follows: bool,
    /// The button is down on it.
    held: bool,
    /// Where, when and how often it was clicked last.
    clicked: Option<(Pos2, f64, u32)>,
    step: Option<UndoGroup>,
}

/// A pass over the user interface. egui may throw one away and draw the frame
/// again; the commands of that one are lost, but not what panels keep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pass {
    frame: u64,
    number: u64,
}

impl Pass {
    pub(super) fn now(ctx: &egui::Context) -> Self {
        Pass {
            frame: ctx.cumulative_frame_nr(),
            number: ctx.cumulative_pass_nr(),
        }
    }

    /// It was thrown away: this is another one of its frame.
    pub(super) fn is_lost(self, ctx: &egui::Context) -> bool {
        let now = Pass::now(ctx);
        self.frame == now.frame && self.number != now.number
    }
}

/// What the row knows of the control.
pub(super) struct Control<'a> {
    pub effect: &'a PrimPath,
    /// The parameter's disk id.
    pub param: u32,
    pub label: &'a str,
    pub height: f32,
    pub enabled: bool,
    /// AE leaves such a control alone meanwhile.
    pub playing: bool,
    pub now: Time,
    /// Every value of the effect: the plug-in may draw any of them.
    pub values: Vec<Option<Value>>,
}

pub(super) fn show(ui: &mut Ui, cx: &mut PanelContext<'_>, own: &mut Own, control: Control<'_>) {
    // (A plug-in that keeps something there and shows nothing.)
    let height = if own.empty { 0.0 } else { control.height };
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let left = ui.max_rect().left() + LEFT;
    let right = (ui.max_rect().right() - super::controls::GUTTER).max(left + 40.0);
    let rect = Rect::from_min_max(pos2(left, area.top()), pos2(right, area.bottom()));
    // No rule between the row and its control.
    let rule = Rect::from_min_max(area.min - vec2(0.0, 1.0), area.right_top());
    ui.painter().rect_filled(rule, 0.0, color::PANEL);
    let id = ui
        .id()
        .with(("fx-own", control.effect.as_str(), control.param));
    let response = ui
        .interact(rect, id, Sense::click_and_drag())
        .labeled(egui::WidgetType::Other, control.label);

    match drawn::new_answer(control.effect, control.param, &mut own.seen) {
        Some(Ok(answer)) => own.answered(ui, &answer, [rect.width(), control.height]),
        Some(Err(_)) => {
            // It is asked again when a value changes, not in every frame.
            own.waiting = None;
            own.follows = false;
            own.events.clear();
        }
        None => {}
    }
    if own.undrawn.is_some() {
        own.draw(ui, [rect.width(), control.height]);
    }
    let size = [rect.width(), control.height].map(|v| v.round() as i32);
    let scale = ui.pixels_per_point();
    let event = |kind, at: Pos2, clicks| UiEvent {
        param: control.param,
        kind,
        frame: [0, 0, size[0], size[1]],
        scale,
        point: [at.x - rect.left(), at.y - rect.top()].map(|v| v.round() as i32),
        clicks,
        modifiers: ui.input(|i| Modifiers {
            shift: i.modifiers.shift,
            command: i.modifiers.command,
            option: i.modifiers.alt,
            control: i.modifiers.mac_cmd && i.modifiers.ctrl,
        }),
    };
    if control.enabled {
        own.pointer(ui, &response, event);
    }

    let look = Look {
        values: control.values,
        size,
        scale,
    };
    if let Some((pass, request)) = &mut own.asked
        && pass.is_lost(ui.ctx())
    {
        *pass = Pass::now(ui.ctx());
        cx.invoke_with(ACTION, json!(request));
    } else if own.waiting.is_none() && ui.is_rect_visible(rect) {
        let next = own.next_event();
        let next = next.or_else(|| {
            let due = own.look.as_ref() != Some(&look) && (!control.playing || own.look.is_none());
            due.then(|| event(UiEventKind::Draw, rect.min, 0))
        });
        if let Some(event) = next {
            own.waiting = Some(ui.input(|i| i.time));
            own.look = Some(look);
            let request = Request {
                effect: control.effect.clone(),
                time: control.now,
                action: DialogAction::Event(event),
                step: own.step.filter(|_| event.kind != UiEventKind::Draw),
            };
            cx.invoke_with(ACTION, json!(request));
            own.asked = Some((Pass::now(ui.ctx()), request));
        }
    }
    if own.waiting.is_some() {
        // (It may ask for a colour meanwhile.)
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }

    if let Some(texture) = &own.texture
        && !own.empty
    {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let tint = match control.enabled {
            true => Color32::WHITE,
            false => Color32::from_white_alpha(90),
        };
        ui.painter_at(rect).image(texture.id(), rect, uv, tint);
    }
}

impl Own {
    fn answered(&mut self, ui: &Ui, answer: &std::sync::Arc<UiAnswer>, size: [f32; 2]) {
        self.waiting = None;
        self.follows = answer.drag;
        if std::mem::replace(&mut self.empty, answer.drawing.is_empty()) != self.empty {
            ui.ctx().request_repaint();
        }
        self.undrawn = Some(answer.clone());
        self.draw(ui, size);
    }

    fn draw(&mut self, ui: &Ui, size: [f32; 2]) {
        let Some(answer) = &self.undrawn else {
            return;
        };
        let scale = ui.pixels_per_point();
        let image = crate::ae_panels::character::with_fonts(|fonts| {
            rasterize(&answer.drawing, size.map(|v| v.round()), scale, fonts)
        });
        let Some(image) = image else {
            // The fonts are being read, right after BAE started.
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            return;
        };
        self.undrawn = None;
        match &mut self.texture {
            Some(texture) => texture.set(image, TextureOptions::LINEAR),
            none => {
                let texture = ui
                    .ctx()
                    .load_texture("fx-own", image, TextureOptions::LINEAR);
                *none = Some(texture);
            }
        }
    }

    /// What the user does with the pointer, for the plug-in.
    fn pointer(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        event: impl Fn(UiEventKind, Pos2, u32) -> UiEvent,
    ) {
        // (egui counts a click when the button is up again.)
        const AGAIN: f64 = 0.4;
        let (pressed, down, at, now) = ui.input(|i| {
            let p = &i.pointer;
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.time,
            )
        });
        let Some(at) = at else {
            return;
        };
        // It has a window of its own open: clicks meanwhile are not for later.
        let away = self.waiting.is_some_and(|since| now - since > 1.0);
        if pressed && response.contains_pointer() && !self.held && !away {
            let clicks = match self.clicked {
                Some((before, when, clicks)) if now - when < AGAIN && before.distance(at) < 4.0 => {
                    clicks + 1
                }
                _ => 1,
            };
            self.clicked = Some((at, now, clicks));
            self.held = true;
            self.step = Some(UndoGroup::new());
            self.events.push_back(event(UiEventKind::Click, at, clicks));
            return;
        }
        if !self.held {
            return;
        }
        let last = !down;
        self.held = down;
        let moved = event(UiEventKind::Drag { last }, at, 1);
        // Only where it is now counts.
        let earlier = self.events.back().map(|e| (e.kind, e.point));
        match earlier {
            Some((UiEventKind::Drag { last: false }, _)) => {
                self.events.pop_back();
                self.events.push_back(moved);
            }
            _ if last || ui.input(|i| i.pointer.is_moving()) => self.events.push_back(moved),
            _ => {}
        }
    }

    /// The next one the plug-in wants to hear of.
    fn next_event(&mut self) -> Option<UiEvent> {
        while let Some(event) = self.events.pop_front() {
            match event.kind {
                UiEventKind::Drag { .. } if !self.follows => {}
                _ => return Some(event),
            }
        }
        None
    }
}

/// The colour picker a plug-in asked for. In every frame Effect Controls is
/// open, whichever effect it shows.
pub(crate) fn color_picker(ui: &Ui) {
    let Some((number, title, from)) = drawn::picking() else {
        return;
    };
    let id = egui::Id::new(("fx-own-color", number));
    let title = match title.is_empty() {
        true => bae_ui::tr("Color").to_owned(),
        false => title,
    };
    match picker(ui.ctx(), id, &title, from.map(f64::from)) {
        ColorEdit::Commit(color) => drawn::picked(Some(color.map(|v| v as f32))),
        ColorEdit::Cancel => drawn::picked(None),
        _ => {}
    }
}

// ---- drawing ----

fn paint(color: Rgba) -> vello_cpu::peniko::Color {
    vello_cpu::peniko::Color::new(color.map(|v| v.clamp(0.0, 1.0)))
}

fn outline(path: &[PathEl]) -> BezPath {
    let point = |[x, y]: [f32; 2]| kurbo::Point::new(f64::from(x), f64::from(y));
    let mut out = BezPath::new();
    let mut begun = false;
    for piece in path {
        match *piece {
            PathEl::Move(to) => {
                out.move_to(point(to));
                begun = true;
            }
            // (An outline begins somewhere, also where a plug-in forgot to.)
            PathEl::Line(to) if !begun => {
                out.move_to(point(to));
                begun = true;
            }
            PathEl::Line(to) => out.line_to(point(to)),
            PathEl::Curve([a, b, to]) => {
                if !begun {
                    out.move_to(point(a));
                    begun = true;
                }
                out.curve_to(point(a), point(b), point(to));
            }
            PathEl::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let radii = (f64::from(radius), f64::from(radius));
                let [start, sweep] = [start, sweep].map(|v| f64::from(v).to_radians());
                let arc = kurbo::Arc::new(point(center), radii, start, sweep, 0.0);
                let mut pieces = kurbo::Shape::path_elements(&arc, 0.05);
                if begun && let Some(kurbo::PathEl::MoveTo(from)) = pieces.next() {
                    out.line_to(from);
                }
                out.extend(pieces);
                begun = true;
            }
            PathEl::Close if begun => {
                out.close_path();
                begun = false;
            }
            PathEl::Close => {}
        }
    }
    out
}

/// The control as an image of `size` points, `scale` pixels each.
fn rasterize(
    drawing: &[DrawCmd],
    size: [f32; 2],
    scale: f32,
    fonts: &mut bae_text::FontSystem,
) -> ColorImage {
    let [width, height] = size.map(|v| (v * scale).round().clamp(1.0, 8192.0) as u16);
    let mut ctx = vello_cpu::RenderContext::new(width, height);
    let mut transform = Affine::scale(f64::from(scale));
    // Transforms before each `Save`, and how many clips there were.
    let (mut saved, mut clips) = (Vec::new(), 0);
    for command in drawing {
        ctx.set_transform(transform);
        match command {
            DrawCmd::Save => saved.push((transform, clips)),
            DrawCmd::Restore => {
                if let Some((before, there)) = saved.pop() {
                    transform = before;
                    for _ in there..clips {
                        ctx.pop_layer();
                    }
                    clips = there;
                }
            }
            DrawCmd::Transform(m) => transform *= Affine::new(m.map(f64::from)),
            DrawCmd::Clip([left, top, right, bottom]) => {
                let [x0, y0, x1, y1] = [*left, *top, *right, *bottom].map(f64::from);
                let rect = kurbo::Rect::new(x0, y0, x1.max(x0), y1.max(y0));
                ctx.push_clip_layer(&kurbo::Shape::to_path(&rect, 0.1));
                clips += 1;
            }
            DrawCmd::Fill {
                path,
                color,
                even_odd,
            } => {
                ctx.set_paint(paint(*color));
                ctx.set_fill_rule(match even_odd {
                    true => Fill::EvenOdd,
                    false => Fill::NonZero,
                });
                ctx.fill_path(&outline(path));
            }
            DrawCmd::Stroke {
                path,
                color,
                width,
                dashes,
            } => {
                ctx.set_paint(paint(*color));
                let stroke = Stroke::new(f64::from(width.max(0.0))).with_caps(Cap::Butt);
                ctx.set_stroke(stroke.with_dashes(0.0, dashes.iter().copied().map(f64::from)));
                ctx.stroke_path(&outline(path));
            }
            DrawCmd::Text {
                origin,
                text,
                size,
                color,
                align,
                width,
                ellipsis,
            } => {
                let (layout, wide) = line(fonts, text, *size, *color, *width, *ellipsis);
                let x = f64::from(origin[0])
                    - match align {
                        Align::Left => 0.0,
                        Align::Center => wide / 2.0,
                        Align::Right => wide,
                    };
                let at = Affine::translate((x, f64::from(origin[1])));
                bae_text::render::draw_cpu(&mut ctx, &layout, transform * at);
            }
            DrawCmd::Image {
                origin,
                size: [w, h],
                rgba8,
                opacity,
                scale,
            } => {
                let pixels = rgba8.as_chunks::<4>().0.iter();
                let pixels =
                    pixels.map(|&[r, g, b, a]| vello_cpu::color::PremulRgba8 { r, g, b, a });
                let pixels: Vec<_> = pixels.collect();
                let (Ok(w), Ok(h)) = (u16::try_from(*w), u16::try_from(*h)) else {
                    continue;
                };
                if pixels.len() != usize::from(w) * usize::from(h) {
                    continue;
                }
                let pixmap = vello_cpu::Pixmap::from_parts(pixels, w, h);
                let [x, y] = origin.map(f64::from);
                ctx.set_transform(
                    transform * Affine::translate((x, y)) * Affine::scale(f64::from(*scale)),
                );
                ctx.set_paint(vello_cpu::Image {
                    image: vello_cpu::ImageSource::Pixmap(std::sync::Arc::new(pixmap)),
                    sampler: ImageSampler::new().with_alpha(opacity.clamp(0.0, 1.0)),
                });
                ctx.fill_rect(&kurbo::Rect::new(0.0, 0.0, f64::from(w), f64::from(h)));
            }
        }
    }
    for _ in 0..clips {
        ctx.pop_layer();
    }
    ctx.flush();
    let mut pixmap = vello_cpu::Pixmap::new(width, height);
    ctx.render(&mut pixmap, &mut vello_cpu::Resources::new());
    let size = [usize::from(width), usize::from(height)];
    ColorImage::from_rgba_premultiplied(size, pixmap.data_as_u8_slice())
}

/// A line of text and its width: cut off where it is wider than `most`.
fn line(
    fonts: &mut bae_text::FontSystem,
    text: &str,
    size: f32,
    color: Rgba,
    most: Option<f32>,
    ellipsis: bool,
) -> (bae_text::TextLayout, f64) {
    const FONT: &str = if cfg!(windows) {
        "Segoe UI"
    } else {
        "Helvetica Neue"
    };
    let mut lay_out = |text: String| {
        let mut document = TextDocument::new(text, FONT, f64::from(size));
        document.style.fill_color = color.map(f64::from);
        let layout = bae_text::layout_text(fonts, &document);
        let wide = layout.lines.iter().map(|l| l.width).fold(0.0, f64::max);
        (layout, wide)
    };
    let one_line: String = text.chars().filter(|c| !c.is_control()).collect();
    let whole = lay_out(one_line.clone());
    let Some(most) = most.map(f64::from).filter(|most| whole.1 > *most) else {
        return whole;
    };
    let chars: Vec<char> = one_line.chars().collect();
    let shorter = |n: usize| -> String {
        let end = ellipsis.then_some('…');
        chars[..n].iter().copied().chain(end).collect()
    };
    let (mut fits, mut wider) = (0, chars.len());
    while wider - fits > 1 {
        let middle = usize::midpoint(fits, wider);
        match lay_out(shorter(middle)).1 <= most {
            true => fits = middle,
            false => wider = middle,
        }
    }
    lay_out(shorter(fits))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(image: &ColorImage, x: usize, y: usize) -> [u8; 4] {
        image.pixels[y * image.width() + x].to_array()
    }

    fn square(left: f32, top: f32, side: f32) -> Vec<PathEl> {
        vec![
            PathEl::Move([left, top]),
            PathEl::Line([left + side, top]),
            PathEl::Line([left + side, top + side]),
            PathEl::Line([left, top + side]),
            PathEl::Close,
        ]
    }

    fn fill(path: Vec<PathEl>, color: Rgba) -> DrawCmd {
        DrawCmd::Fill {
            path,
            color,
            even_odd: false,
        }
    }

    const RED: Rgba = [1.0, 0.0, 0.0, 1.0];
    const BLUE: Rgba = [0.0, 0.0, 1.0, 1.0];

    /// Clips and transforms hold until the state before them is restored, and
    /// everything is drawn in the order it was recorded in.
    #[test]
    fn a_recorded_control_is_drawn() {
        let drawing = [
            fill(square(0.0, 0.0, 20.0), RED),
            DrawCmd::Save,
            DrawCmd::Clip([0.0, 0.0, 10.0, 20.0]),
            DrawCmd::Transform([1.0, 0.0, 0.0, 1.0, 5.0, 5.0]),
            fill(square(0.0, 0.0, 10.0), BLUE),
            DrawCmd::Restore,
            fill(square(16.0, 16.0, 4.0), BLUE),
            DrawCmd::Image {
                origin: [0.0, 16.0],
                size: [4, 2],
                rgba8: [0, 255, 0, 255].repeat(8),
                opacity: 1.0,
                scale: 1.0,
            },
        ];
        let mut fonts = bae_text::FontSystem::new();
        let image = rasterize(&drawing, [20.0, 20.0], 2.0, &mut fonts);
        assert_eq!(image.size, [40, 40]);
        let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
        assert_eq!(pixel(&image, 4, 4), red);
        assert_eq!(pixel(&image, 14, 14), blue);
        // Outside of the clip, which is over by the next square.
        assert_eq!(pixel(&image, 24, 14), red);
        assert_eq!(pixel(&image, 36, 36), blue);
        assert_eq!(pixel(&image, 4, 34), [0, 255, 0, 255]);
        assert_eq!(pixel(&image, 4, 38), red);
        assert_eq!(pixel(&image, 10, 34), red);
    }

    #[test]
    fn text_is_cut_off_and_aligned() {
        let mut fonts = bae_text::FontSystem::new();
        let whole = line(&mut fonts, "Position 100 %", 11.0, RED, None, false).1;
        let cut = line(&mut fonts, "Position 100 %", 11.0, RED, Some(40.0), true).1;
        assert!(whole > 50.0 && cut <= 40.0 && cut > 25.0, "{whole} {cut}");
        let text = |align, x| DrawCmd::Text {
            origin: [x, 15.0],
            text: "HHH".into(),
            size: 14.0,
            color: RED,
            align,
            width: None,
            ellipsis: false,
        };
        let mut columns = |command| {
            let image = rasterize(&[command], [100.0, 20.0], 1.0, &mut fonts);
            let inked = |x: &usize| (0..20).any(|y| pixel(&image, *x, y)[3] > 60);
            let inked: Vec<usize> = (0..100).filter(inked).collect();
            (inked[0], inked[inked.len() - 1])
        };
        let (left, right) = (
            columns(text(Align::Left, 50.0)),
            columns(text(Align::Right, 50.0)),
        );
        assert!(left.0 >= 50 && right.1 <= 50, "{left:?} {right:?}");
        let middle = columns(text(Align::Center, 50.0));
        assert!(middle.0.abs_diff(100 - middle.1) <= 3, "{middle:?}");
    }

    /// A question asked in a pass egui throws away is asked in the next one.
    #[test]
    fn a_pass_that_is_thrown_away_is_known() {
        let ctx = egui::Context::default();
        let mut passes = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let lost = passes
                .iter()
                .map(|p: &Pass| p.is_lost(ui.ctx()))
                .collect::<Vec<_>>();
            assert_eq!(lost, vec![true; passes.len()]);
            passes.push(Pass::now(ui.ctx()));
            if passes.len() == 1 {
                ui.ctx().request_discard("test");
            }
        });
        out.textures_delta.clear();
        assert_eq!(passes.len(), 2, "drawn twice");
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(!passes[1].is_lost(ui.ctx()));
        });
        out.textures_delta.clear();
    }

    /// Clicks and drags reach the plug-in in their order, a drag only as it is
    /// by then, and only if the plug-in follows the pointer.
    #[test]
    fn drags_go_only_to_who_follows_them() {
        let event = |kind, x| UiEvent {
            param: 1,
            kind,
            frame: [0; 4],
            scale: 1.0,
            point: [x, 0],
            clicks: 1,
            modifiers: Modifiers::default(),
        };
        let mut own = Own::default();
        own.events.push_back(event(UiEventKind::Click, 1));
        own.events
            .push_back(event(UiEventKind::Drag { last: true }, 2));
        assert_eq!(own.next_event().map(|e| e.point[0]), Some(1));
        assert_eq!(own.next_event(), None);
        own.events.push_back(event(UiEventKind::Click, 3));
        own.events
            .push_back(event(UiEventKind::Drag { last: true }, 4));
        assert_eq!(own.next_event().map(|e| e.point[0]), Some(3));
        own.follows = true;
        assert_eq!(own.next_event().map(|e| e.point[0]), Some(4));
    }

    /// The recorded drawings (`installed_plugin_draws_its_controls` writes them)
    /// as pictures next to them.
    #[test]
    #[ignore = "a tool: BAE_OWN_DRAWINGS=a.json:b.json"]
    fn pictures_of_drawings() {
        let mut fonts = bae_text::FontSystem::new();
        let files = std::env::var("BAE_OWN_DRAWINGS").unwrap();
        for file in files.split(':') {
            let drawing: Vec<DrawCmd> =
                serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            let began = std::time::Instant::now();
            let image = rasterize(&drawing, [280.0, 160.0], 2.0, &mut fonts);
            println!("{file}: {:?}", began.elapsed());
            let out = std::fs::File::create(format!("{file}.png")).unwrap();
            let [w, h] = image.size.map(|v| v as u32);
            let mut encoder = png::Encoder::new(out, w, h);
            encoder.set_color(png::ColorType::Rgba);
            let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&pixels).unwrap();
        }
    }
}
