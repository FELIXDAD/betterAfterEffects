//! Colors to choose: sliders for gray, red-green-blue, hue-saturation-brightness, Lab and inks, a
//! spectrum, and tiles of swatches in color groups. For the Color and Swatches panels of every
//! workspace, and for dialogs with a color in them.

use std::borrow::Cow;

use bae_model::gradient::GradientColors;
use bae_ui::color_picker::{hsb_to_rgb, rgb_to_hsb, to_8bit};
use bae_ui::theme::{self, color};
use bae_ui::widgets::HotNumber;
use bae_ui::{Accessible as _, clicks, tr};
use egui::{
    Color32, CursorIcon, Id, Modifiers, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    Ui, pos2, vec2,
};

/// What the sliders are about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Model {
    Gray,
    #[default]
    Rgb,
    Hsb,
    Cmyk,
    /// Lightness, green to red, blue to yellow; the white of paper (D50).
    Lab,
    /// Red, green and blue in steps of a fifth.
    Web,
}

impl Model {
    /// By its name in the tables: `gray`, `rgb` …
    pub fn of(name: &str) -> Option<Self> {
        Some(match name {
            "gray" => Model::Gray,
            "rgb" => Model::Rgb,
            "hsb" => Model::Hsb,
            "cmyk" => Model::Cmyk,
            "lab" => Model::Lab,
            "web" => Model::Web,
            _ => return None,
        })
    }
}

/// A color, and its inks where it has some.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mixed {
    pub rgb: [f64; 3],
    pub ink: Option<[f64; 4]>,
}

/// How inks look, and which inks a color of light is.
#[derive(Clone, Copy)]
pub struct Print<'a> {
    pub rgb: &'a dyn Fn([f64; 4]) -> [f64; 3],
    pub inks: &'a dyn Fn([f64; 3]) -> [f64; 4],
}

/// What was done to a color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    None,
    /// It is another one, and the button is still down.
    Going,
    Done,
}

const ROW: f32 = 20.0;
const NUMBER: f32 = 44.0;

impl Mixed {
    /// Each 0 to 1. `hue`: what a gray keeps.
    fn parts(&self, model: Model, print: Print<'_>, hue: f64) -> Vec<f64> {
        match model {
            // (As ink: black is 100 %.)
            Model::Gray => {
                let [r, g, b] = self.rgb;
                let light = 0.299 * r + 0.587 * g + 0.114 * b;
                vec![
                    1.0 - self.ink.map_or(light, |[.., k]| {
                        if self.is_black_only() { 1.0 - k } else { light }
                    }),
                ]
            }
            Model::Rgb | Model::Web => self.rgb.to_vec(),
            Model::Hsb => {
                let [h, s, b] = rgb_to_hsb(self.rgb);
                let h = if s > 0.0 { h } else { hue };
                vec![h / 360.0, s, b]
            }
            Model::Cmyk => self.ink.unwrap_or_else(|| (print.inks)(self.rgb)).to_vec(),
            Model::Lab => {
                let [l, a, b] = rgb_to_lab(self.rgb);
                vec![l / 100.0, (a + 128.0) / 255.0, (b + 128.0) / 255.0]
            }
        }
    }

    fn is_black_only(&self) -> bool {
        matches!(self.ink, Some([0.0, 0.0, 0.0, _]))
    }

    fn of(parts: &[f64], model: Model, print: Print<'_>) -> Self {
        let at = |i: usize| parts.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        match model {
            Model::Gray => {
                let ink = [0.0, 0.0, 0.0, at(0)];
                Mixed {
                    rgb: [1.0 - at(0); 3],
                    ink: Some(ink),
                }
            }
            Model::Rgb => Mixed {
                rgb: [at(0), at(1), at(2)],
                ink: None,
            },
            Model::Web => Mixed {
                rgb: [0, 1, 2].map(|i| (at(i) * 5.0).round() / 5.0),
                ink: None,
            },
            Model::Hsb => Mixed {
                rgb: hsb_to_rgb([at(0) * 360.0, at(1), at(2)]),
                ink: None,
            },
            Model::Lab => Mixed {
                rgb: lab_to_rgb([at(0) * 100.0, at(1) * 255.0 - 128.0, at(2) * 255.0 - 128.0]),
                ink: None,
            },
            Model::Cmyk => {
                let ink = [at(0), at(1), at(2), at(3)];
                Mixed {
                    rgb: (print.rgb)(ink),
                    ink: Some(ink),
                }
            }
        }
    }
}

/// From sRGB to the white of paper and back, with what [`lab_to_rgb`] and the other do with them.
const TO_XYZ: [[f64; 3]; 3] = [
    [0.4360747, 0.3850649, 0.1430804],
    [0.2225045, 0.7168786, 0.0606169],
    [0.0139322, 0.0971045, 0.7141733],
];
const FROM_XYZ: [[f64; 3]; 3] = [
    [3.1338561, -1.6168667, -0.4906146],
    [-0.9787684, 1.9161415, 0.0334540],
    [0.0719453, -0.2289914, 1.4052427],
];
const PAPER: [f64; 3] = [0.9642, 1.0, 0.8251];

fn times(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

pub fn rgb_to_lab(rgb: [f64; 3]) -> [f64; 3] {
    let light = rgb.map(|v| match v {
        v if v <= 0.04045 => v / 12.92,
        v => ((v + 0.055) / 1.055).powf(2.4),
    });
    let xyz = times(&TO_XYZ, light);
    let f = |v: f64| match v {
        v if v > 216.0 / 24389.0 => v.cbrt(),
        v => (24389.0 / 27.0 * v + 16.0) / 116.0,
    };
    let [x, y, z] = [0, 1, 2].map(|i| f(xyz[i] / PAPER[i]));
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// The nearest a screen can show.
pub fn lab_to_rgb([l, a, b]: [f64; 3]) -> [f64; 3] {
    let y = (l + 16.0) / 116.0;
    let back = |v: f64| match v {
        v if v * v * v > 216.0 / 24389.0 => v * v * v,
        v => (116.0 * v - 16.0) * 27.0 / 24389.0,
    };
    let all = [y + a / 500.0, y, y - b / 200.0].map(back);
    let light = times(&FROM_XYZ, [0, 1, 2].map(|i| all[i] * PAPER[i]));
    light.map(|v| {
        let v = v.clamp(0.0, 1.0);
        match v {
            v if v <= 0.0031308 => v * 12.92,
            v => 1.055 * v.powf(1.0 / 2.4) - 0.055,
        }
    })
}

/// Letter, from where to where its number goes, and its sign.
fn rows(model: Model) -> &'static [(&'static str, f64, f64, &'static str)] {
    match model {
        Model::Gray => &[("K", 0.0, 100.0, "%")],
        Model::Rgb | Model::Web => &[
            ("R", 0.0, 255.0, ""),
            ("G", 0.0, 255.0, ""),
            ("B", 0.0, 255.0, ""),
        ],
        Model::Hsb => &[
            ("H", 0.0, 360.0, "°"),
            ("S", 0.0, 100.0, "%"),
            ("B", 0.0, 100.0, "%"),
        ],
        Model::Cmyk => &[
            ("C", 0.0, 100.0, "%"),
            ("M", 0.0, 100.0, "%"),
            ("Y", 0.0, 100.0, "%"),
            ("K", 0.0, 100.0, "%"),
        ],
        Model::Lab => &[
            ("L", 0.0, 100.0, ""),
            ("a", -128.0, 127.0, ""),
            ("b", -128.0, 127.0, ""),
        ],
    }
}

/// A row a part: its letter, a bar that shows what each place of it would make, a number.
pub fn sliders(ui: &mut Ui, id: Id, model: Model, now: &mut Mixed, print: Print<'_>) -> Edit {
    // (A gray has no hue: the one it had is kept; and what is dragged is ahead of the project.)
    let kept = id.with("parts");
    let held: Option<(Model, Vec<f64>)> = ui.data(|d| d.get_temp(kept));
    let hue = match &held {
        Some((Model::Hsb, parts)) => parts[0] * 360.0,
        _ => 0.0,
    };
    let mut parts = now.parts(model, print, hue);
    if let Some((of, held)) = &held
        && *of == model
        && Mixed::of(held, model, print) == *now
    {
        parts.clone_from(held);
    }
    let before = parts.clone();
    let mut out = Edit::None;
    // (Under each other also where they are beside something.)
    ui.vertical(|ui| {
        for (i, row) in rows(model).iter().enumerate() {
            let seen = |parts: &[f64]| Mixed::of(parts, model, print).rgb;
            let edit = self::row(ui, id.with(i), row, &mut parts, i, &seen);
            if model == Model::Web {
                parts[i] = (parts[i] * 5.0).round() / 5.0;
            }
            if edit != Edit::None {
                out = edit;
            }
        }
    });
    if out != Edit::None || parts != before {
        *now = Mixed::of(&parts, model, print);
        ui.data_mut(|d| d.insert_temp(kept, (model, parts)));
    }
    out
}

/// The letter, the bar and the number of one part.
fn row(
    ui: &mut Ui,
    id: Id,
    (letter, from, to, sign): &(&str, f64, f64, &str),
    parts: &mut [f64],
    part: usize,
    seen: &dyn Fn(&[f64]) -> [f64; 3],
) -> Edit {
    let mut out = Edit::None;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(row));
    let p = inside.painter();
    let font = egui::TextStyle::Body.resolve(inside.style());
    let left = pos2(row.left() + 6.0, row.center().y);
    p.text(
        left,
        egui::Align2::CENTER_CENTER,
        *letter,
        font,
        color::TEXT,
    );
    let bar = Rect::from_min_max(
        pos2(row.left() + 16.0, row.center().y - 5.0),
        pos2(row.right() - NUMBER - 8.0, row.center().y + 3.0),
    );
    if bar.width() > 12.0 {
        out = slider(&inside, id, bar, letter, parts, part, seen);
    }
    let mut number = from + parts[part] * (to - from);
    let field = Rect::from_min_max(
        pos2(row.right() - NUMBER, row.top()),
        pos2(row.right(), row.bottom()),
    );
    let hot = HotNumber::new(&mut number)
        .decimals(0)
        .suffix(sign)
        .range(*from..=*to)
        .field_width(NUMBER)
        .label(letter);
    let field = inside.put(field, hot);
    if field.changed() || field.drag_stopped() {
        parts[part] = (number - from) / (to - from);
        out = if field.dragged() {
            Edit::Going
        } else {
            Edit::Done
        };
    }
    out
}

/// How much there is of a color, `part` from 0 to 1: `all` of it at the right end.
pub fn tint(ui: &mut Ui, id: Id, part: &mut f64, all: [f64; 3]) -> Edit {
    let mut parts = [*part];
    let seen = |p: &[f64]| all.map(|v| 1.0 - (1.0 - v) * p[0]);
    let edit = row(ui, id, &("T", 0.0, 100.0, "%"), &mut parts, 0, &seen);
    *part = parts[0];
    edit
}

/// One bar; `part` of `parts` is dragged along it.
fn slider(
    ui: &Ui,
    id: Id,
    bar: Rect,
    name: &str,
    parts: &mut [f64],
    part: usize,
    seen: &dyn Fn(&[f64]) -> [f64; 3],
) -> Edit {
    let hit = bar.expand2(vec2(4.0, 6.0));
    let response = ui.interact(hit, id, Sense::click_and_drag());
    let response = response.labeled(egui::WidgetType::Slider, name);
    let mut out = Edit::None;
    if let Some(at) = response.interact_pointer_pos()
        && response.is_pointer_button_down_on()
    {
        let to = f64::from(((at.x - bar.left()) / bar.width()).clamp(0.0, 1.0));
        if to != parts[part] {
            parts[part] = to;
            out = Edit::Going;
        }
    }
    if response.drag_stopped() || response.clicked() {
        out = Edit::Done;
    }
    let p = ui.painter();
    let mut mesh = theme::true_color_mesh(ui.ctx());
    let mut all = parts.to_vec();
    // (Between these it is a straight way.)
    let count = 12;
    for i in 0..=count {
        let t = i as f32 / count as f32;
        all[part] = f64::from(t);
        let [r, g, b] = to_8bit(seen(&all));
        let x = bar.left() + t * bar.width();
        let base = mesh.vertices.len() as u32;
        for y in [bar.top(), bar.bottom()] {
            let vertex = theme::true_color_vertex(pos2(x, y), Color32::from_rgb(r, g, b));
            mesh.vertices.push(vertex);
        }
        if base > 0 {
            mesh.add_triangle(base - 2, base - 1, base);
            mesh.add_triangle(base - 1, base, base + 1);
        }
    }
    p.add(mesh);
    p.rect_stroke(
        bar,
        0.0,
        Stroke::new(1.0, color::DIVIDER),
        StrokeKind::Outside,
    );
    // The handle below it.
    let x = bar.left() + parts[part] as f32 * bar.width();
    let y = bar.bottom() + 1.0;
    let points = vec![pos2(x, y), pos2(x + 4.0, y + 6.0), pos2(x - 4.0, y + 6.0)];
    let on = response.hovered() || response.dragged();
    let fill = if on { color::TEXT_STRONG } else { color::TEXT };
    p.add(Shape::convex_polygon(points, fill, Stroke::NONE));
    out
}

/// All hues from left to right, white above, black below: where it is pressed is the color.
pub fn spectrum(
    ui: &Ui,
    id: Id,
    rect: Rect,
    model: Model,
    now: &mut Mixed,
    print: Print<'_>,
) -> Edit {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let response = response.labeled(egui::WidgetType::Button, tr("Color Spectrum"));
    let response = response.on_hover_cursor(CursorIcon::Crosshair);
    let gray = model == Model::Gray;
    let seen = |x: f64, y: f64| match gray {
        true => [1.0 - x; 3],
        false if y < 0.5 => hsb_to_rgb([x * 360.0, y * 2.0, 1.0]),
        false => hsb_to_rgb([x * 360.0, 1.0, 2.0 - y * 2.0]),
    };
    let mut mesh = theme::true_color_mesh(ui.ctx());
    let (wide, high) = (36u32, if gray { 1 } else { 2u32 });
    for j in 0..=high {
        for i in 0..=wide {
            let (x, y) = (
                f64::from(i) / f64::from(wide),
                f64::from(j) / f64::from(high),
            );
            let [r, g, b] = to_8bit(seen(x, y));
            let at = rect.min + rect.size() * vec2(x as f32, y as f32);
            let vertex = theme::true_color_vertex(at, Color32::from_rgb(r, g, b));
            mesh.vertices.push(vertex);
            if i > 0 && j > 0 {
                let here = j * (wide + 1) + i;
                let above = here - wide - 1;
                mesh.add_triangle(above - 1, above, here);
                mesh.add_triangle(above - 1, here, here - 1);
            }
        }
    }
    ui.painter().add(mesh);
    let Some(at) = response.interact_pointer_pos() else {
        return Edit::None;
    };
    let by = (at - rect.min) / rect.size();
    let rgb = seen(
        f64::from(by.x.clamp(0.0, 1.0)),
        f64::from(by.y.clamp(0.0, 1.0)),
    );
    let new = Mixed { rgb, ink: None };
    let new = Mixed::of(&new.parts(model, print, 0.0), model, print);
    let ends = response.drag_stopped() || response.clicked();
    let other = new != *now;
    *now = new;
    match (ends, other) {
        (true, _) => Edit::Done,
        (_, true) => Edit::Going,
        _ => Edit::None,
    }
}

// ---------------------------------------------------------------- tiles

/// What a tile shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Tile {
    /// Not painted at all.
    None,
    /// On every plate.
    Registration,
    Color([f64; 3]),
    /// And whether it is a round one.
    Gradient(GradientColors, bool),
    Pattern,
    /// Any other thing, and how large its picture is; `None`: there is none yet.
    Picture(Option<(egui::TextureId, egui::Vec2)>),
    /// What follows is in it: it begins a line.
    Group,
    /// The same as a line of its own with a name, which can be folded: open or not. (What is in a
    /// folded one is not among the tiles.)
    Head(bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    /// What is painted with it follows it.
    Global,
    Spot,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Swatch<'a> {
    pub tile: Tile,
    pub name: Cow<'a, str>,
    pub mark: Mark,
    pub on: bool,
}

/// How tiles are shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub size: f32,
    /// Each in a line with its name.
    pub list: bool,
}

impl View {
    // (Illustrator's.)
    pub const SMALL: Self = Self::tiles(15.0);
    pub const MEDIUM: Self = Self::tiles(25.0);
    pub const LARGE: Self = Self::tiles(45.0);
    pub const SMALL_LIST: Self = Self::lines(18.0);
    pub const LARGE_LIST: Self = Self::lines(32.0);

    pub const fn tiles(size: f32) -> Self {
        View { size, list: false }
    }

    pub const fn lines(size: f32) -> Self {
        View { size, list: true }
    }
}

const HEAD: f32 = 20.0;

/// What the pointer did to one of the tiles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Did {
    Clicked {
        at: usize,
        twice: bool,
        with: Modifiers,
    },
    /// With the other button.
    Menu { at: usize },
    /// The triangle of a [`Tile::Head`].
    Folded { at: usize },
    /// `from` was let go of before `to`; after all where that is how many there are.
    Moved { from: usize, to: usize },
}

/// Where each tile is, from the left top corner.
fn places(all: &[Swatch<'_>], view: View, wide: f32) -> Vec<Rect> {
    let size = view.size;
    let step = size + 1.0;
    let (mut x, mut y) = (0.0, 0.0);
    let each = all.iter();
    each.map(|swatch| {
        let is_head = matches!(swatch.tile, Tile::Head(_));
        if is_head || view.list {
            if x > 0.0 {
                (x, y) = (0.0, y + step);
            }
            let high = if is_head { HEAD } else { size };
            let line = Rect::from_min_size(pos2(0.0, y), vec2(wide, high));
            y += high;
            return line;
        }
        if x > 0.0 && (swatch.tile == Tile::Group || x + size > wide) {
            (x, y) = (0.0, y + step);
        }
        let rect = Rect::from_min_size(pos2(x, y), vec2(size, size));
        x += step;
        rect
    })
    .collect()
}

/// The tiles of a Swatches panel, as high as `ui` lets them be.
pub fn swatches(ui: &mut Ui, id: Id, view: View, all: &[Swatch<'_>]) -> Option<Did> {
    let mut did = None;
    let area = ScrollArea::vertical().id_salt(id).auto_shrink(false);
    area.show(ui, |ui| {
        let places = places(all, view, ui.available_width());
        let high = places.last().map_or(0.0, |r| r.bottom());
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
        let by = rect.min.to_vec2();
        let held = id.with("dragged");
        let dragged: Option<usize> = ui.data(|d| d.get_temp(held));
        for (i, (swatch, place)) in all.iter().zip(&places).enumerate() {
            let place = place.translate(by);
            if !ui.is_rect_visible(place) {
                continue;
            }
            let response = ui.interact(place, id.with(i), Sense::click_and_drag());
            let name = &*swatch.name;
            let response = response.labeled_toggle(egui::WidgetType::Button, name, swatch.on);
            let response = response.on_hover_text(name);
            paint_swatch(ui, place, swatch, view);
            let pressed = response.interact_pointer_pos();
            let twice = clicks::double_clicked(&response);
            let on_triangle = matches!(swatch.tile, Tile::Head(_))
                && pressed.is_some_and(|p| p.x < place.left() + HEAD);
            if response.secondary_clicked() {
                did = Some(Did::Menu { at: i });
            } else if response.clicked() && on_triangle {
                did = Some(Did::Folded { at: i });
            } else if twice || response.clicked() {
                did = Some(Did::Clicked {
                    at: i,
                    twice,
                    with: ui.input(|i| i.modifiers),
                });
            }
            if response.drag_started() {
                ui.data_mut(|d| d.insert_temp(held, i));
            }
            if response.drag_stopped()
                && let Some(from) = dragged
            {
                ui.data_mut(|d| d.remove::<usize>(held));
                let at = ui.input(|i| i.pointer.interact_pos()).map(|p| p - by);
                let to = at.map(|at| before(&places, view, at));
                did = to
                    .filter(|to| *to != from && *to != from + 1)
                    .map(|to| Did::Moved { from, to });
            }
        }
        // Where it would go.
        if dragged.is_some()
            && let Some(at) = ui.input(|i| i.pointer.interact_pos())
            && !places.is_empty()
        {
            let to = before(&places, view, at - by);
            let next = places.get(to).map(|r| [r.left_top(), r.left_bottom()]);
            let last = places[places.len() - 1];
            let line = match view.list {
                true => {
                    let y = places.get(to).map_or(last.bottom(), |r| r.top());
                    [pos2(0.0, y), pos2(rect.width(), y)]
                }
                false => next.unwrap_or([last.right_top(), last.right_bottom()]),
            };
            let stroke = Stroke::new(2.0, color::ACCENT);
            ui.painter().line_segment(line.map(|p| p + by), stroke);
        }
    });
    did
}

/// Before which tile something is let go of at `at`.
fn before(places: &[Rect], view: View, at: Pos2) -> usize {
    let past = |r: &Rect| match view.list {
        true => at.y > r.center().y,
        false => at.y > r.bottom() || at.y > r.top() && at.x > r.center().x,
    };
    places.iter().rposition(past).map_or(0, |i| i + 1)
}

fn paint_swatch(ui: &Ui, place: Rect, swatch: &Swatch<'_>, view: View) {
    let p = ui.painter();
    let mut tile = place;
    if let Tile::Head(open) = swatch.tile {
        if swatch.on {
            p.rect_filled(place, 0.0, color::ROW_SELECTED);
        }
        let at = pos2(place.left() + HEAD / 2.0, place.center().y);
        let by = match open {
            true => [vec2(-4.0, -2.0), vec2(4.0, -2.0), vec2(0.0, 3.0)],
            false => [vec2(-2.0, -4.0), vec2(3.0, 0.0), vec2(-2.0, 4.0)],
        };
        let points = by.map(|by| at + by).to_vec();
        p.add(Shape::convex_polygon(points, color::ICON, Stroke::NONE));
        let font = egui::TextStyle::Body.resolve(ui.style());
        let left = pos2(place.left() + HEAD, at.y);
        let align = egui::Align2::LEFT_CENTER;
        p.text(left, align, &*swatch.name, font, color::TEXT);
        return;
    }
    if view.list {
        if swatch.on {
            p.rect_filled(place, 0.0, color::ROW_SELECTED);
        }
        let size = place.height() - 4.0;
        tile = Rect::from_min_size(place.min + vec2(4.0, 2.0), vec2(size, size));
        let font = egui::TextStyle::Body.resolve(ui.style());
        let left = pos2(tile.right() + 8.0, place.center().y);
        let align = egui::Align2::LEFT_CENTER;
        p.text(left, align, &*swatch.name, font, color::TEXT);
    }
    paint_tile(ui, tile, &swatch.tile);
    let corner = tile.right_bottom();
    let size = (tile.width() * 0.4).clamp(4.0, 8.0);
    if swatch.mark != Mark::None {
        let points = vec![corner, corner - vec2(size, 0.0), corner - vec2(0.0, size)];
        p.add(Shape::convex_polygon(points, Color32::WHITE, Stroke::NONE));
    }
    if swatch.mark == Mark::Spot {
        p.circle_filled(corner - vec2(1.6, 1.6), 1.0, Color32::BLACK);
    }
    if swatch.on && !view.list {
        let (light, dark) = (Color32::WHITE, Color32::BLACK);
        p.rect_stroke(tile, 0.0, Stroke::new(2.0, light), StrokeKind::Inside);
        p.rect_stroke(tile, 0.0, Stroke::new(1.0, dark), StrokeKind::Outside);
    }
}

/// `tile` over all of `rect`.
pub fn paint_tile(ui: &Ui, rect: Rect, tile: &Tile) {
    let p = ui.painter();
    let ink = |rgb: [f64; 3]| {
        let [r, g, b] = to_8bit(rgb);
        Color32::from_rgb(r, g, b)
    };
    match tile {
        Tile::Color(rgb) => theme::paint_true_color(p, rect, ink(*rgb)),
        Tile::Gradient(g, radial) => crate::gradient::paint(ui, rect, g, *radial),
        Tile::None => {
            theme::paint_true_color(p, rect, Color32::WHITE);
            let red = Stroke::new((rect.width() * 0.12).max(1.5), Color32::from_rgb(230, 0, 0));
            let p = p.with_clip_rect(rect.intersect(p.clip_rect()));
            p.line_segment([rect.left_bottom(), rect.right_top()], red);
        }
        Tile::Registration => {
            theme::paint_true_color(p, rect, Color32::WHITE);
            let line = Stroke::new(1.0, Color32::BLACK);
            let (at, far) = (rect.center(), rect.width() * 0.28);
            p.circle_stroke(at, far, line);
            p.hline(rect.x_range().shrink(1.0), at.y, line);
            p.vline(at.x, rect.y_range().shrink(1.0), line);
        }
        Tile::Pattern => {
            theme::paint_true_color(p, rect, Color32::WHITE);
            let size = rect.size() / 4.0;
            for i in (0..16).filter(|i| (i % 4 + i / 4) % 2 == 0) {
                let at = rect.min + size * vec2((i % 4) as f32, (i / 4) as f32);
                p.rect_filled(Rect::from_min_size(at, size), 0.0, Color32::GRAY);
            }
        }
        Tile::Picture(picture) => {
            p.rect_filled(rect, 0.0, Color32::from_gray(200));
            if let Some((texture, size)) = picture {
                let inside = rect.shrink((rect.width() * 0.06).max(1.0));
                let by = (inside.width() / size.x.max(1.0)).min(inside.height() / size.y.max(1.0));
                let place = Rect::from_center_size(inside.center(), *size * by);
                let all = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                p.image(*texture, place, all, Color32::WHITE);
            }
        }
        Tile::Group | Tile::Head(_) => {
            let r = rect.shrink2(rect.size() * vec2(0.12, 0.22));
            let tab = Rect::from_min_size(r.min, r.size() * vec2(0.45, 0.4));
            p.rect_filled(tab, 1.0, color::ICON);
            let body = Rect::from_min_max(r.min + vec2(0.0, r.height() * 0.2), r.max);
            p.rect_filled(body, 1.0, color::ICON);
        }
    }
}

pub const ZH: &[(&str, &str)] = &[("Color Spectrum", "色谱")];

#[cfg(test)]
mod tests {
    use super::*;

    fn swatch(tile: Tile) -> Swatch<'static> {
        Swatch {
            tile,
            name: "one".into(),
            mark: Mark::None,
            on: false,
        }
    }

    #[test]
    fn a_group_begins_a_line() {
        let mut all: Vec<Swatch<'_>> = (0..5).map(|_| swatch(Tile::Color([0.5; 3]))).collect();
        all.insert(4, swatch(Tile::Group));
        // (Three beside each other.)
        let places = places(&all, View::SMALL, 48.0);
        let at: Vec<[f32; 2]> = places.iter().map(|r| [r.left(), r.top()]).collect();
        let wanted = [
            [0.0, 0.0],
            [16.0, 0.0],
            [32.0, 0.0],
            [0.0, 16.0],
            [0.0, 32.0],
            [16.0, 32.0],
        ];
        assert_eq!(at, wanted);
        let to = |x: f32, y: f32| before(&places, View::SMALL, pos2(x, y));
        assert_eq!([to(1.0, 1.0), to(20.0, 5.0), to(38.0, 5.0)], [0, 1, 2]);
        assert_eq!([to(47.0, 5.0), to(40.0, 36.0)], [3, 6]);
    }

    /// In Illustrator's panel they are beside the squares of fill and stroke.
    #[test]
    fn the_rows_are_under_each_other_beside_something() {
        let ctx = bae_ui::testing::ctx_with_fonts();
        let id = Id::new("rows");
        let print = Print {
            rgb: &|[c, m, y, _]| [1.0 - c, 1.0 - m, 1.0 - y],
            inks: &|[r, g, b]| [1.0 - r, 1.0 - g, 1.0 - b, 0.0],
        };
        let mut now = Mixed {
            rgb: [0.8, 0.2, 0.4],
            ink: None,
        };
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320.0, 200.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                ui.horizontal(|ui| {
                    ui.label("beside");
                    sliders(ui, id, Model::Cmyk, &mut now, print);
                });
            });
            out.textures_delta.clear();
        }
        let of = |i: usize| ctx.read_response(id.with(i)).unwrap().rect;
        let bars = [0, 1, 2, 3].map(of);
        for pair in bars.windows(2) {
            assert_eq!(pair[0].left(), pair[1].left());
            assert!(pair[1].top() - pair[0].top() > 10.0, "{bars:?}");
        }
    }

    /// Whatever the sliders are about, they show the color and give it back.
    #[test]
    fn a_color_is_the_same_in_every_model() {
        let rgb = |[c, m, y, k]: [f64; 4]| [c, m, y].map(|v| (1.0 - v) * (1.0 - k));
        let inks = |rgb: [f64; 3]| {
            let k = 1.0 - rgb.iter().copied().fold(0.0, f64::max);
            let [c, m, y] = rgb.map(|v| (1.0 - v - k) / (1.0 - k));
            [c, m, y, k]
        };
        let print = Print {
            rgb: &rgb,
            inks: &inks,
        };
        let one = Mixed {
            rgb: [0.8, 0.2, 0.4],
            ink: None,
        };
        for model in [Model::Rgb, Model::Hsb, Model::Cmyk, Model::Web, Model::Lab] {
            let again = Mixed::of(&one.parts(model, print, 0.0), model, print);
            let near = again
                .rgb
                .iter()
                .zip(&one.rgb)
                .all(|(a, b)| (a - b).abs() < 1e-5);
            assert!(near, "{model:?} {again:?}");
            assert_eq!(again.ink.is_some(), model == Model::Cmyk);
        }
        // (As Photoshop says it.)
        let [l, a, b] = rgb_to_lab([1.0, 0.0, 0.0]).map(f64::round);
        assert_eq!([l, a, b], [54.0, 81.0, 70.0]);
        // A gray keeps the hue it had.
        let gray = Mixed {
            rgb: [0.5; 3],
            ink: None,
        };
        assert_eq!(gray.parts(Model::Hsb, print, 180.0), [0.5, 0.0, 0.5]);
        assert_eq!(gray.parts(Model::Gray, print, 0.0), [0.5]);
    }
}
