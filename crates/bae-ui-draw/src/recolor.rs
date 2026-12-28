//! Edit ▸ Edit Colors ▸ Recolor Artwork: every color of what is selected, on a wheel and in a list,
//! each of which can become another one; all of them together, or those of a color group.
// Covers in part: `ai:menu/Recolor Art Dialog`: one window and not two, colors are not joined, left out or put in another order by hand, no libraries, not compared with Illustrator in a window yet

use bae_draw::swatches::{self, Entry};
use bae_draw::tones::{self, Tone};
use bae_model::{PrimPath, Stage, Value};
use bae_ui::color_picker::{ColorEdit, color_button, hsb_to_rgb, rgb_to_hsb};
use bae_ui::{Accessible as _, Invocation, PanelContext};
use bae_ui_panels::colors::{Tile, paint_tile};
use bae_ui_panels::table::{Part, Value as Shown, Values, Window};
use egui::{Color32, Mesh, Rect, Sense, Shape, Stroke, Ui, WidgetType, pos2, vec2};
use serde_json::{Map, Value as Json, json};

use crate::i18n::tr;
use crate::paint::PRINT;
use crate::state::{self, DrawState};

pub const RECOLOR: &str = "ai.recolor";
/// More of them the wheel does not show.
const MOST: usize = 64;

pub const ZH: &[(&str, &str)] = &[
    ("Current color", "当前颜色"),
    ("New color", "新建颜色"),
    ("Color {n}", "颜色 {n}"),
    ("{n} colors", "{n} 种颜色"),
];

/// Where a color is from.
#[derive(Clone, Debug, PartialEq)]
enum Of {
    Color(Tone),
    /// What is painted with this swatch.
    Swatch(PrimPath, Tone),
}

impl Of {
    fn tone(&self) -> &Tone {
        match self {
            Of::Color(tone) | Of::Swatch(_, tone) => tone,
        }
    }
}

/// What the dialog works on.
#[derive(Clone, Debug, Default)]
pub struct Recolor {
    all: Vec<Of>,
    /// What each of them becomes.
    now: Vec<[f64; 3]>,
    /// The color groups of the document: name and colors.
    groups: Vec<(String, Vec<[f64; 3]>)>,
    /// The handle that is dragged.
    held: Option<usize>,
    cmyk: bool,
    /// Where the numbers by chance are.
    turns: u64,
}

/// The next number by chance.
fn chance(turns: &mut u64) -> u64 {
    *turns = turns.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let x = (*turns ^ (*turns >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn luma([r, g, b]: [f64; 3]) -> f64 {
    0.3 * r + 0.59 * g + 0.11 * b
}

impl Recolor {
    fn new(stage: &Stage, drawing: &PrimPath, objects: &[PrimPath]) -> Self {
        let found = tones::of(stage, objects);
        let swatch = |path: PrimPath| {
            let (color, ink, _) = swatches::shown(stage, &path)?;
            let tone = Tone::of(color.as_ref(), ink.as_ref());
            // (A gradient or a pattern has no color.)
            color.is_some().then_some(Of::Swatch(path, tone))
        };
        let mut all: Vec<Of> = found.colors.into_iter().map(Of::Color).collect();
        all.extend(found.swatches.into_iter().filter_map(swatch));
        let now = all.iter().map(|of| of.tone().color).collect();
        let info = bae_draw::query::drawing_info(stage, drawing);
        Recolor {
            all,
            now,
            groups: groups(stage, drawing),
            cmyk: info.is_some_and(|info| info.cmyk),
            ..Self::default()
        }
    }

    fn restore(&mut self) {
        self.now = self.all.iter().map(|of| of.tone().color).collect();
    }

    /// As it is now, brighter or darker by `bright`.
    fn color(&self, i: usize, bright: f64) -> [f64; 3] {
        let [h, s, b] = rgb_to_hsb(self.now[i]);
        hsb_to_rgb([h, s, (b * bright).clamp(0.0, 100.0)])
    }

    /// `held` goes to this hue and saturation; `linked`: the others as much further around, and
    /// as much paler or stronger.
    fn turn(&mut self, held: usize, [hue, much]: [f64; 2], linked: bool) {
        let [was, had, bright] = rgb_to_hsb(self.now[held]);
        if !linked {
            self.now[held] = hsb_to_rgb([hue, much, bright]);
            return;
        }
        let around = hue - was;
        let times = if had > 1.0 { much / had } else { 1.0 };
        for color in &mut self.now {
            let [h, s, b] = rgb_to_hsb(*color);
            let s = (s * times).clamp(0.0, 100.0);
            *color = hsb_to_rgb([(h + around).rem_euclid(360.0), s, b]);
        }
    }

    /// At most `count` different ones: those that are nearest to each other become one, again and
    /// again.
    fn fewer(&mut self, count: usize) {
        self.restore();
        let mut sets: Vec<(Vec<usize>, [f64; 3])> = Vec::new();
        for (i, color) in self.now.iter().enumerate() {
            sets.push((vec![i], *color));
        }
        let far = |a: [f64; 3], b: [f64; 3]| -> f64 {
            let part = [0.3, 0.59, 0.11];
            (0..3).map(|i| (a[i] - b[i]).powi(2) * part[i]).sum()
        };
        while sets.len() > count.max(1) {
            let mut best = (f64::MAX, 0, 1);
            for i in 0..sets.len() {
                for k in i + 1..sets.len() {
                    let is = far(sets[i].1, sets[k].1);
                    if is < best.0 {
                        best = (is, i, k);
                    }
                }
            }
            let (_, i, k) = best;
            let (other, color) = sets.remove(k);
            let [a, b] = [sets[i].0.len(), other.len()].map(|n| n as f64);
            let mean = |c: usize| (sets[i].1[c] * a + color[c] * b) / (a + b);
            sets[i].1 = [mean(0), mean(1), mean(2)];
            sets[i].0.extend(other);
        }
        for (of, color) in sets {
            of.into_iter().for_each(|i| self.now[i] = color);
        }
    }

    /// The darkest of them becomes the darkest of `colors`, the lightest the lightest, and those
    /// between them what is between.
    fn like(&mut self, colors: &[[f64; 3]]) {
        let Some(last) = colors.len().checked_sub(1) else {
            return;
        };
        let mut to = colors.to_vec();
        to.sort_by(|a, b| luma(*a).total_cmp(&luma(*b)));
        let own = |i: &usize| luma(self.all[*i].tone().color);
        let mut order: Vec<usize> = (0..self.all.len()).collect();
        order.sort_by(|a, b| own(a).total_cmp(&own(b)));
        let count = order.len().saturating_sub(1).max(1);
        for (at, i) in order.into_iter().enumerate() {
            let part = at as f64 / count as f64 * last as f64;
            self.now[i] = to[(part.round() as usize).min(last)];
        }
    }

    /// The new colors go to other ones, by chance.
    fn shuffle(&mut self) {
        for i in (1..self.now.len()).rev() {
            let other = chance(&mut self.turns) % (i as u64 + 1);
            self.now.swap(i, other as usize);
        }
    }

    /// Each a little stronger or paler, lighter or darker, by chance.
    fn vary(&mut self) {
        let turns = &mut self.turns;
        let mut next = || (chance(turns) >> 11) as f64 / (1u64 << 52) as f64 - 1.0;
        for color in &mut self.now {
            let [h, s, b] = rgb_to_hsb(*color);
            let (s, b) = (s + 25.0 * next(), b + 25.0 * next());
            *color = hsb_to_rgb([h, s.clamp(0.0, 100.0), b.clamp(10.0, 100.0)]);
        }
    }

    /// `art.edit_colors`'s parameters, without the objects.
    fn params(&self, bright: f64) -> Json {
        let to = |i: usize| {
            let color = self.color(i, bright);
            match self.cmyk {
                true => {
                    let ink = (PRINT.inks)(color);
                    Tone {
                        color: (PRINT.rgb)(ink),
                        ink: Some(ink),
                    }
                }
                false => Tone { color, ink: None },
            }
        };
        let (mut colors, mut swatches) = (Vec::new(), Vec::new());
        for (i, of) in self.all.iter().enumerate() {
            // (What nobody touched keeps its inks, and its swatch.)
            if self.now[i] == of.tone().color && bright == 1.0 {
                continue;
            }
            match of {
                Of::Color(tone) => colors.push((*tone, to(i))),
                Of::Swatch(path, _) => swatches.push((path.clone(), to(i))),
            }
        }
        json!({"colors": colors, "swatches": swatches})
    }
}

/// The color groups of a document that have two colors at least.
fn groups(stage: &Stage, drawing: &PrimPath) -> Vec<(String, Vec<[f64; 3]>)> {
    let color = |path: &PrimPath| {
        let (color, ink, tint) = swatches::shown(stage, path)?;
        color.as_ref()?;
        let tone = Tone::of(color.as_ref(), ink.as_ref());
        Some(tone.tint(tint / 100.0).color)
    };
    let mut out = Vec::new();
    for entry in swatches::entries(stage, drawing) {
        let Entry::Group(path, inside) = entry else {
            continue;
        };
        let all: Vec<[f64; 3]> = inside.iter().filter_map(color).collect();
        let name = stage.prim(&path);
        let name = name.and_then(|v| Some(v.value("name")?.as_str()?.to_owned()));
        if all.len() > 1 {
            out.push((name.unwrap_or_default(), all));
        }
    }
    out
}

fn bright(values: &Map<String, Json>) -> f64 {
    values
        .get("brightness")
        .and_then(Json::as_f64)
        .unwrap_or(100.0)
        / 100.0
}

pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id != RECOLOR {
        return;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let selection = state.selection(cx.stage);
    values.insert("brightness", Shown::Number(100.0));
    values.insert("colors", Shown::Text("auto".into()));
    // (Reset, while the others are shown.)
    if cx.stage.has_preview() {
        return state.recolor.restore();
    }
    state.recolor = match state.drawing(cx.stage) {
        Some(drawing) => Recolor::new(cx.stage, &drawing, &selection),
        None => Recolor::default(),
    };
}

/// The number of colors was chosen.
pub fn changed(cx: &PanelContext<'_>, window: &Window, control: &Part, values: &Values) {
    if window.id != RECOLOR || control.id != "colors" {
        return;
    }
    let shared = state::of(cx.resources);
    let recolor = &mut shared.lock().recolor;
    let count = values.get("colors").and_then(Shown::text);
    match count.and_then(|count| count.parse().ok()) {
        Some(count) => recolor.fewer(count),
        None => recolor.restore(),
    }
}

const BUTTONS: &[&str] = &["random_order", "random_brightness"];

pub fn takes(control: &str) -> bool {
    BUTTONS.contains(&control)
}

pub fn press(cx: &PanelContext<'_>, button: &str) {
    if !takes(button) {
        return;
    }
    let shared = state::of(cx.resources);
    let recolor = &mut shared.lock().recolor;
    match button {
        "random_order" => recolor.shuffle(),
        _ => recolor.vary(),
    }
}

/// `None`: OK was of another dialog, or no color is another.
pub fn runs(
    cx: &PanelContext<'_>,
    window: &str,
    values: &Map<String, Json>,
    selection: &[PrimPath],
) -> Option<Invocation> {
    if window != RECOLOR || selection.is_empty() {
        return None;
    }
    let shared = state::of(cx.resources);
    let state = shared.lock();
    let mut params = state.recolor.params(bright(values));
    params["objects"] = json!(selection);
    Some(Invocation::with_params("art.edit_colors", params))
}

/// The wheel, the list and the color groups.
pub fn own(ui: &mut Ui, cx: &PanelContext<'_>, part: &Part, values: &mut Values) -> bool {
    if !["wheel", "table", "groups"].contains(&part.id) {
        return false;
    }
    let shared = state::of(cx.resources);
    let state: &mut DrawState = &mut shared.lock();
    let of = |id: &str| values.get(id).cloned();
    let bright = match of("brightness") {
        Some(Shown::Number(v)) => v / 100.0,
        _ => 1.0,
    };
    let linked = !matches!(of("link"), Some(Shown::On(false)));
    match part.id {
        "wheel" => wheel(ui, &mut state.recolor, bright, linked),
        "table" => list(ui, &mut state.recolor, bright),
        _ => all_groups(ui, &mut state.recolor),
    }
    true
}

fn color32(color: [f64; 3]) -> Color32 {
    let [r, g, b] = color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

fn wheel(ui: &mut Ui, recolor: &mut Recolor, bright: f64, linked: bool) {
    let side = ui.available_width().min(210.0);
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click_and_drag());
    let response = response.labeled(WidgetType::Other, tr("Color Wheel"));
    let (middle, radius) = (rect.center(), side / 2.0 - 4.0);
    // Full colors around, white in the middle.
    const PARTS: u32 = 72;
    let mut mesh = Mesh::default();
    let light = (bright * 100.0).clamp(0.0, 100.0);
    mesh.colored_vertex(middle, color32(hsb_to_rgb([0.0, 0.0, light])));
    let place = |hue: f64, much: f64| {
        let (sin, cos) = hue.to_radians().sin_cos();
        middle + vec2(cos as f32, -sin as f32) * radius * (much / 100.0) as f32
    };
    for i in 0..=PARTS {
        let hue = f64::from(i) / f64::from(PARTS) * 360.0;
        let color = color32(hsb_to_rgb([hue.rem_euclid(360.0), 100.0, light]));
        mesh.colored_vertex(place(hue, 100.0), color);
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    let p = ui.painter();
    p.add(Shape::mesh(mesh));
    p.circle_stroke(middle, radius, Stroke::new(1.0, Color32::from_gray(90)));
    let count = recolor.now.len().min(MOST);
    let at = |color: [f64; 3]| {
        let [h, s, _] = rgb_to_hsb(color);
        place(h, s)
    };
    if let Some(pointer) = response.interact_pointer_pos() {
        if response.drag_started() || response.clicked() {
            let far = |i: &usize| (at(recolor.now[*i]) - pointer).length();
            let nearest = (0..count).min_by(|a, b| far(a).total_cmp(&far(b)));
            recolor.held = nearest.filter(|i| far(i) < 14.0);
        }
        if let Some(held) = recolor.held.filter(|_| response.dragged()) {
            let by = pointer - middle;
            let hue = f64::from(-by.y).atan2(f64::from(by.x)).to_degrees();
            let much = f64::from(by.length() / radius).min(1.0) * 100.0;
            recolor.turn(held, [hue.rem_euclid(360.0), much], linked);
        }
    }
    if response.drag_stopped() {
        recolor.held = None;
    }
    for i in 0..count {
        let spot = at(recolor.now[i]);
        p.line_segment(
            [middle, spot],
            Stroke::new(1.0, Color32::from_black_alpha(90)),
        );
    }
    for i in 0..count {
        let spot = at(recolor.now[i]);
        let wide = if recolor.held == Some(i) { 9.0 } else { 7.0 };
        p.circle(spot, wide, Color32::WHITE, Stroke::new(1.0, Color32::BLACK));
        p.circle_filled(spot, wide - 2.0, color32(recolor.color(i, bright)));
    }
}

/// Each color, and what it becomes: a click asks for another.
fn list(ui: &mut Ui, recolor: &mut Recolor, bright: f64) {
    ui.horizontal(|ui| {
        ui.add_sized(vec2(60.0, 16.0), egui::Label::new(tr("Current color")));
        ui.add_space(24.0);
        ui.label(tr("New color"));
    });
    let high = ui.available_height().clamp(60.0, 200.0);
    let rows = egui::ScrollArea::vertical()
        .max_height(high)
        .auto_shrink([false, true]);
    let count = recolor.all.len();
    rows.show_rows(ui, 22.0, count, |ui, seen| {
        for i in seen {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(60.0, 18.0), Sense::hover());
                paint_tile(ui, rect, &Tile::Color(recolor.all[i].tone().color));
                ui.add_sized(vec2(16.0, 18.0), egui::Label::new("→"));
                let [r, g, b] = recolor.color(i, bright);
                let mut rgba = [r, g, b, 1.0];
                let name = tr("Color {n}").replace("{n}", &(i + 1).to_string());
                let size = vec2(60.0, 18.0);
                match color_button(ui, ("recolor", i), &mut rgba, size, tr("New color"), &name) {
                    ColorEdit::Live([r, g, b, _]) | ColorEdit::Commit([r, g, b, _]) => {
                        recolor.now[i] = [r, g, b];
                    }
                    ColorEdit::None | ColorEdit::Cancel => {}
                }
            });
        }
    });
}

/// A click on one has the artwork be painted with its colors.
fn all_groups(ui: &mut Ui, recolor: &mut Recolor) {
    let mut chosen = None;
    let all = egui::ScrollArea::vertical().max_height(80.0);
    all.id_salt("groups")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (i, (name, colors)) in recolor.groups.iter().enumerate() {
                ui.horizontal(|ui| {
                    let wide = 14.0 * colors.len().min(16) as f32;
                    let (rect, response) = ui.allocate_exact_size(vec2(wide, 16.0), Sense::click());
                    for (k, color) in colors.iter().take(16).enumerate() {
                        let at = pos2(rect.left() + 14.0 * k as f32, rect.top());
                        let tile = Rect::from_min_size(at, vec2(13.0, 16.0));
                        paint_tile(ui, tile, &Tile::Color(*color));
                    }
                    let response = response.labeled(WidgetType::Button, name);
                    let said = ui.add(egui::Label::new(name).sense(Sense::click()));
                    if response.clicked() || said.clicked() {
                        chosen = Some(i);
                    }
                });
            }
        });
    if let Some((_, colors)) = chosen.and_then(|i| recolor.groups.get(i).cloned()) {
        recolor.like(&colors);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};

    fn desk() -> Desk {
        let one = |i: usize, color: [f64; 3]| {
            let [r, g, b] = color;
            let set = [
                ("fill:kind", Value::Enum("color".into())),
                ("fill:color", Value::Color([r, g, b, 1.0])),
            ];
            rectangle([20.0 * i as f64, 0.0, 10.0, 10.0], &set)
        };
        Desk::new(vec![
            one(0, [1.0, 0.0, 0.0]),
            one(1, [0.9, 0.1, 0.1]),
            one(2, [0.0, 0.0, 1.0]),
        ])
    }

    fn color(desk: &Desk, i: usize) -> [f64; 3] {
        let view = desk.stage.prim(&desk.objects[i]).unwrap();
        match view.value("fill:color") {
            Some(Value::Color([r, g, b, _])) => [*r, *g, *b].map(|v| (v * 1e3).round() / 1e3),
            other => panic!("{other:?}"),
        }
    }

    fn ok(desk: &mut Desk, change: impl FnOnce(&mut Recolor)) {
        let (all, drawing) = (desk.objects.clone(), desk.drawing.clone());
        let mut recolor = Recolor::new(&desk.stage, &drawing, &all);
        assert_eq!(recolor.all.len(), 3);
        change(&mut recolor);
        desk.state.lock().recolor = recolor;
        desk.go(|cx| {
            let does = runs(cx, RECOLOR, &Map::new(), &all).unwrap();
            cx.invoke_with(&does.id, does.params);
        });
    }

    #[test]
    fn linked_colors_turn_together() {
        let mut desk = desk();
        ok(&mut desk, |all| all.turn(0, [120.0, 100.0], true));
        assert_eq!(color(&desk, 0), [0.0, 1.0, 0.0]);
        assert_eq!(color(&desk, 2), [1.0, 0.0, 0.0]);
        desk.undo();
        ok(&mut desk, |all| all.turn(0, [120.0, 100.0], false));
        assert_eq!(color(&desk, 0), [0.0, 1.0, 0.0]);
        assert_eq!(color(&desk, 2), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn near_colors_become_one_and_groups_are_followed_by_light() {
        let mut desk = desk();
        ok(&mut desk, |all| all.fewer(2));
        assert_eq!(color(&desk, 0), color(&desk, 1));
        assert_eq!(color(&desk, 2), [0.0, 0.0, 1.0]);
        desk.undo();
        // (Blue is the darkest, the paler red the lightest.)
        let (black, white) = ([0.0; 3], [1.0; 3]);
        ok(&mut desk, |all| all.like(&[white, black]));
        assert_eq!((color(&desk, 2), color(&desk, 1)), (black, white));
    }
}
