//! What windows look like while nobody has made what is in them: the graphs, wheels and pictures
//! that the tables (`windows/*.txt`) cannot say. Nothing here can be touched. Sizes and colors as far
//! as they were read (`docs/reference/pr/interaction`): the scopes, the equalizer.

use bae_ui::theme::{self, color as colors};
use bae_ui::{icons, tr};
use bae_ui_panels::table::{Cell, Part, Row};
use egui::epaint::{Hsva, Mesh};
use egui::{
    Align2, Color32, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};

use crate::habits::Habits;

/// The lines of the equalizer's picture, and its curve.
const GRID: Color32 = Color32::from_rgb(0x40, 0x40, 0x40);
const CURVE: Color32 = Color32::from_rgb(0x4c, 0x66, 0xff);

fn line(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

fn label(p: &Painter, at: Pos2, side: Align2, text: impl ToString) {
    p.text(at, side, text, theme::font(9.0), colors::TEXT_DIM);
}

/// Lines across, that far apart from 0 to 1.
fn grid(p: &Painter, at: Rect, across: usize, down: usize) {
    let part = |i: usize, n: usize| i as f32 / n as f32;
    for i in 0..=across {
        let x = egui::lerp(at.x_range(), part(i, across));
        p.vline(x, at.y_range(), line(1.0, GRID));
    }
    for i in 0..=down {
        p.hline(
            at.x_range(),
            egui::lerp(at.y_range(), part(i, down)),
            line(1.0, GRID),
        );
    }
}

/// From one color to the next, from the left to the right.
fn shades(p: &Painter, at: Rect, all: impl Iterator<Item = Color32>) {
    let all: Vec<Color32> = all.collect();
    let mut mesh = Mesh::default();
    for (i, color) in all.iter().enumerate() {
        let x = egui::lerp(at.x_range(), i as f32 / (all.len() - 1).max(1) as f32);
        mesh.colored_vertex(pos2(x, at.top()), *color);
        mesh.colored_vertex(pos2(x, at.bottom()), *color);
        if i > 0 {
            let n = 2 * i as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    p.add(Shape::mesh(mesh));
}

fn hue(h: f32) -> Color32 {
    Hsva::new(h, 0.85, 0.85, 1.0).into()
}

/// The white in the middle, the colors around it, and where it stands.
fn wheel(p: &Painter, middle: Pos2, radius: f32) {
    let steps = 48_u32;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(middle, Color32::from_gray(0x60));
    for i in 0..=steps {
        let part = i as f32 / steps as f32;
        let angle = part * std::f32::consts::TAU;
        let at = middle + vec2(angle.cos(), -angle.sin()) * radius;
        mesh.colored_vertex(at, Hsva::new(part, 0.7, 0.7, 1.0).into());
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(mesh));
    p.circle_stroke(middle, radius, line(1.0, colors::SEPARATOR));
    p.circle_stroke(middle, 4.0, line(1.5, Color32::WHITE));
}

/// Wheels beside each other, each with a slider for how light it is.
fn wheels(p: &Painter, at: Rect, names: &[&str]) {
    let wide = at.width() / names.len() as f32;
    for (i, name) in names.iter().enumerate() {
        let x = at.left() + wide * i as f32;
        let radius = (wide / 2.0 - 16.0).min(at.height() / 2.0 - 14.0).max(6.0);
        let middle = pos2(x + wide / 2.0 + 6.0, at.top() + 20.0 + radius);
        label(
            p,
            pos2(middle.x, at.top() + 8.0),
            Align2::CENTER_CENTER,
            tr(name),
        );
        wheel(p, middle, radius);
        let slider = middle.x - radius - 9.0;
        let up = middle.y - radius..=middle.y + radius;
        p.vline(slider, up, line(2.0, GRID));
        p.circle_filled(pos2(slider, middle.y), 4.0, colors::ICON);
    }
}

fn equalizer(p: &Painter, at: Rect) {
    p.rect_filled(at, 0.0, Color32::BLACK);
    let inside = Rect::from_min_max(at.min + vec2(6.0, 8.0), at.max - vec2(26.0, 16.0));
    grid(p, inside, 10, 6);
    let names = [
        "31", "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
    ];
    // (In a narrow panel only every second one has room.)
    let every = if inside.width() < 240.0 { 2 } else { 1 };
    for (i, name) in names.iter().enumerate().step_by(every) {
        let x = egui::lerp(inside.x_range(), (i as f32 + 0.5) / 10.0);
        label(p, pos2(x, at.bottom() - 7.0), Align2::CENTER_CENTER, name);
    }
    for (i, level) in [15, 10, 5, 0, -5, -10, -15].iter().enumerate() {
        let y = egui::lerp(inside.y_range(), i as f32 / 6.0);
        label(p, pos2(at.right() - 4.0, y), Align2::RIGHT_CENTER, level);
    }
    p.hline(inside.x_range(), inside.center().y, line(1.5, CURVE));
}

fn scopes(p: &Painter, at: Rect) {
    p.rect_filled(at, 0.0, Color32::BLACK);
    let inside = Rect::from_min_max(at.min + vec2(27.0, 10.0), at.max - vec2(27.0, 10.0));
    for i in 0..=10 {
        let y = egui::lerp(inside.bottom()..=inside.top(), i as f32 / 10.0);
        p.hline(inside.x_range(), y, line(1.0, GRID));
        label(
            p,
            pos2(inside.left() - 5.0, y),
            Align2::RIGHT_CENTER,
            i * 10,
        );
        let of_255 = (255.0 * i as f32 / 10.0).round();
        label(
            p,
            pos2(inside.right() + 5.0, y),
            Align2::LEFT_CENTER,
            of_255,
        );
    }
}

fn curve(p: &Painter, at: Rect, hues: bool) {
    p.rect_filled(at, 0.0, colors::FIELD);
    grid(p, at, 4, 4);
    if hues {
        let strip = at.with_min_y(at.bottom() - 5.0);
        shades(p, strip, (0..=24).map(|i| hue(i as f32 / 24.0)));
        p.hline(at.x_range(), at.center().y, line(1.5, colors::ICON));
    } else {
        p.line_segment([at.left_bottom(), at.right_top()], line(1.5, colors::ICON));
        for end in [at.left_bottom(), at.right_top()] {
            p.circle_filled(end, 3.0, colors::ICON);
        }
    }
}

/// Hue, saturation and lightness with the range that is keyed.
fn ranges(p: &Painter, at: Rect) {
    let high = at.height() / 3.0;
    for (i, name) in ["H", "S", "L"].iter().enumerate() {
        let y = at.top() + high * i as f32;
        label(
            p,
            pos2(at.left() + 6.0, y + high / 2.0),
            Align2::CENTER_CENTER,
            name,
        );
        let bar = Rect::from_min_max(
            pos2(at.left() + 18.0, y + 8.0),
            pos2(at.right() - 6.0, y + high - 12.0),
        );
        let part = |n: i32| n as f32 / 24.0;
        shades(
            p,
            bar,
            (0..=24).map(|n| match i {
                0 => hue(part(n)),
                1 => Hsva::new(0.0, part(n) * 0.85, 0.8, 1.0).into(),
                _ => Color32::from_gray((part(n) * 255.0) as u8),
            }),
        );
        for x in [bar.left(), bar.right()] {
            let tip = pos2(x, bar.bottom() + 1.0);
            let corners = vec![tip, tip + vec2(-4.0, 6.0), tip + vec2(4.0, 6.0)];
            p.add(Shape::convex_polygon(corners, colors::ICON, Stroke::NONE));
        }
    }
}

/// The numbers that run down before a film.
fn leader(p: &Painter, at: Rect) {
    p.rect_filled(at, 0.0, Color32::from_gray(0xda));
    let (middle, radius) = (at.center(), at.height() * 0.42);
    let black = line(1.5, Color32::BLACK);
    p.hline(at.x_range(), middle.y, black);
    p.vline(middle.x, at.y_range(), black);
    for part in [1.0, 0.86] {
        p.circle_stroke(middle, radius * part, line(3.0, Color32::from_gray(0xf0)));
    }
    let font = theme::font(radius);
    p.text(middle, Align2::CENTER_CENTER, "8", font, Color32::BLACK);
}

/// Which edges a graphic keeps to.
fn pins(p: &Painter, at: Rect) {
    let all = Rect::from_center_size(at.center(), vec2(72.0, 48.0));
    p.rect_stroke(all, 0.0, line(1.0, colors::ICON), StrokeKind::Inside);
    let inside = all.shrink2(vec2(20.0, 14.0));
    p.rect_filled(inside, 1.0, GRID);
    let ends = [
        (all.left_center(), inside.left_center()),
        (all.right_center(), inside.right_center()),
        (all.center_top(), inside.center_top()),
        (all.center_bottom(), inside.center_bottom()),
    ];
    for (from, to) in ends {
        p.line_segment([from, to], line(2.0, colors::TEXT_DISABLED));
    }
}

/// A wave of sound, and what to do under it.
fn guide(p: &Painter, at: Rect, text: &str) {
    let middle = pos2(at.center().x, at.top() + 26.0);
    for (i, high) in [10.0, 22.0, 34.0, 22.0, 38.0, 18.0, 8.0]
        .into_iter()
        .enumerate()
    {
        let x = middle.x + 6.0 * (i as f32 - 3.0);
        let bar = Rect::from_center_size(pos2(x, middle.y), vec2(3.0, high));
        p.rect_filled(bar, 1.5, colors::ICON);
    }
    let font = theme::font(15.0);
    let text = p.layout(text.to_owned(), font, colors::TEXT, at.width() - 24.0);
    let place = pos2(at.center().x - text.size().x / 2.0, at.top() + 54.0);
    p.galley(place, text, colors::TEXT);
}

/// How bright the interface can be.
fn themes(p: &Painter, at: Rect) {
    let names = ["Darkest", "Dark", "Light"];
    let grays = [0x1d, 0x32, 0xf0];
    for (i, (name, gray)) in names.into_iter().zip(grays).enumerate() {
        let left = at.left() + 130.0 * i as f32;
        let window = Rect::from_min_size(pos2(left, at.top() + 6.0), vec2(116.0, 84.0));
        p.rect_filled(window, 4.0, Color32::from_gray(gray));
        let around = if i == 0 {
            colors::ACCENT
        } else {
            colors::SEPARATOR
        };
        p.rect_stroke(window, 4.0, line(1.5, around), StrokeKind::Outside);
        let below = pos2(window.center().x, window.bottom() + 14.0);
        let font = theme::body();
        p.text(below, Align2::CENTER_CENTER, tr(name), font, colors::TEXT);
    }
}

pub(crate) const LABELS: [&str; 16] = [
    "Violet",
    "Iris",
    "Caribbean",
    "Lavender",
    "Cerulean",
    "Forest",
    "Rose",
    "Mango",
    "Purple",
    "Blue",
    "Teal",
    "Magenta",
    "Tan",
    "Green",
    "Brown",
    "Yellow",
];

fn labels(p: &Painter, at: Rect, habits: &Habits) {
    let high = (at.height() / 16.0).min(34.0);
    for (i, name) in LABELS.iter().enumerate() {
        let y = at.top() + high * i as f32;
        let field = Rect::from_min_size(pos2(at.left(), y + 4.0), vec2(190.0, high - 8.0));
        p.rect_filled(field, 2.0, colors::FIELD);
        let text = pos2(field.left() + 8.0, field.center().y);
        p.text(text, Align2::LEFT_CENTER, name, theme::body(), colors::TEXT);
        let swatch =
            Rect::from_min_size(pos2(field.right() + 12.0, y + 6.0), vec2(40.0, high - 12.0));
        p.rect_filled(swatch, 1.0, habits.colors.label(i + 1));
    }
}

/// The colors markers can have, the first chosen.
fn swatches(p: &Painter, at: Rect, habits: &Habits) {
    for (i, (color, _)) in habits.markers.iter().enumerate() {
        let left = at.left() + 24.0 * i as f32;
        let one = Rect::from_min_size(pos2(left, at.top()), vec2(22.0, 22.0));
        p.rect_filled(one.shrink(4.0), 2.0, *color);
        if i == 0 {
            p.rect_stroke(one, 3.0, line(1.5, colors::TEXT_STRONG), StrokeKind::Inside);
        }
    }
}

/// Draws what the table calls `part`, if it is one of these.
pub(crate) fn own(ui: &mut Ui, habits: &Habits, part: &Part) -> bool {
    let high = match part.kind {
        bae_ui_panels::table::Kind::Own(high) if high > 0.0 => high,
        _ => ui.available_height().clamp(60.0, 2000.0),
    };
    let known = [
        "picture",
        "guide",
        "scopes",
        "look_picture",
        "tint_wheels",
        "color_wheels",
        "correction_wheels",
        "key_ranges",
        "pins",
        "themes",
        "labels",
        "markers",
        "color",
        "comments",
        "description",
        "progress",
        "rgb_curves",
        "hue_sat",
        "hue_hue",
        "hue_luma",
        "luma_sat",
        "sat_sat",
    ];
    if !known.contains(&part.id) {
        return false;
    }
    let wide = if part.wide > 0.0 {
        part.wide
    } else {
        ui.available_width()
    };
    let (at, r) = ui.allocate_exact_size(vec2(wide, high), Sense::hover());
    let name = part.name.get();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, false, name));
    let p = ui.painter_at(at);
    match part.id {
        "picture" if part.name.en == "Frequency response" => equalizer(&p, at),
        "picture" if high < 200.0 => leader(&p, at),
        "picture" | "look_picture" => {
            p.rect_filled(at, 0.0, Color32::BLACK);
            if part.id == "look_picture" {
                for (x, icon) in [
                    (at.left() + 12.0, bae_ui::Icon::ChevronLeft),
                    (at.right() - 12.0, bae_ui::Icon::ChevronRight),
                ] {
                    let place = Rect::from_center_size(pos2(x, at.center().y), vec2(16.0, 16.0));
                    icons::paint(&p, place, icon, colors::ICON);
                }
            }
        }
        "scopes" => scopes(&p, at),
        "guide" => guide(&p, at, name),
        "tint_wheels" => wheels(&p, at, &["Shadow Tint", "Highlight Tint"]),
        "color_wheels" => wheels(&p, at, &["Shadows", "Midtones", "Highlights"]),
        "correction_wheels" => wheels(&p, at, &["Midtones"]),
        "key_ranges" => ranges(&p, at),
        "pins" => pins(&p, at),
        "themes" => themes(&p, at),
        "labels" => labels(&p, at, habits),
        "markers" | "color" => swatches(&p, at, habits),
        "progress" => {
            let bar = Rect::from_center_size(at.center(), vec2(at.width() - 8.0, 6.0));
            p.rect_filled(bar, 3.0, GRID);
        }
        "comments" | "description" => {
            p.rect_filled(at, 2.0, colors::FIELD);
            let around = line(1.0, colors::SEPARATOR);
            p.rect_stroke(at, 2.0, around, StrokeKind::Inside);
        }
        id => curve(&p, at.shrink(2.0), id.starts_with("hue")),
    }
    r.on_hover_text(format!("{name}: {}", tr("Not made yet")));
    true
}

/// The rows of lists that are the same for everybody.
pub(crate) fn rows(part: &Part) -> Vec<Row> {
    let all: &[&[&str]] = match part.id {
        "bands" => &[
            &[
                "Frequency",
                "20 Hz",
                "80 Hz",
                "40 Hz",
                "120 Hz",
                "480 Hz",
                "1920 Hz",
                "7680 Hz",
                "12 kHz",
                "20 kHz",
            ],
            &[
                "Gain", "", "0 dB", "0 dB", "0 dB", "0 dB", "0 dB", "0 dB", "0 dB", "",
            ],
            &["Q / Width", "", "", "2", "2", "2", "2", "2", "", ""],
        ],
        "tree" => &[&["Favorites"], &["Local Drives"], &["Network Drives"]],
        "matrix" if part.name.en == "Output Channels" => &[&["L"], &["R"]],
        "matrix" => &[&["Clip 1"]],
        _ => &[],
    };
    let row = |(i, cells): (usize, &&[&str])| Row {
        id: i.to_string(),
        cells: cells.iter().map(|c| Cell::from(tr(c))).collect(),
        open: (part.id == "tree").then_some(false),
        off: true,
        ..Row::default()
    };
    all.iter().enumerate().map(row).collect()
}
