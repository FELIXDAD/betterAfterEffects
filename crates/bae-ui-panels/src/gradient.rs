//! The colors of a gradient over its ramp: stops that are picked, added, dragged and pulled off, and
//! the midpoints between them. What After Effects' Gradient Editor and Illustrator's Gradient panel
//! have in common: there opacity has stops of its own above the ramp, here ([`Ramp::joined`]) each color
//! has one, and the midpoints are above.

use bae_model::ColdSort as _;
use bae_model::gradient::{GradientColors, MIDPOINT_RANGE};
use bae_ui::color_picker;
use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, tr};
use egui::{Color32, Id, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};

/// What is selected: a stop or the midpoint of a gap (between stop `i` and
/// `i + 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sel {
    Color(usize),
    Opacity(usize),
    ColorMid(usize),
    OpacityMid(usize),
}

impl Sel {
    /// On the color row (under the ramp).
    fn color(self) -> bool {
        matches!(self, Sel::Color(_) | Sel::ColorMid(_))
    }
}

/// A stop or midpoint being dragged; `off`: a stop pulled away from the
/// ramp (removed on release).
#[derive(Clone, Copy, Debug)]
struct Drag {
    off: bool,
}

/// Half the width of a stop.
const STOP_HALF: f32 = 6.0;
/// Half the size of a midpoint's diamond, and its center's distance from
/// the ramp.
const DIAMOND: f32 = 3.5;
const DIAMOND_GAP: f32 = 7.0;
/// How far a stop is pulled off the ramp to remove it.
const PULL_OFF: f32 = 40.0;

/// What [`Ramp::stops`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RampEdit {
    None,
    /// It is another gradient, and the button is still down.
    Going,
    /// It was let go of.
    Done,
}

/// The ramp of a gradient and what is selected on it.
#[derive(Clone, Debug)]
pub struct Ramp {
    /// Stops in location order.
    pub g: GradientColors,
    pub sel: Sel,
    /// Each color has its opacity: `g.alphas` are where `g.colors` are.
    joined: bool,
    drag: Option<Drag>,
}

fn rgba(rgb: [f64; 3], a: f64) -> Color32 {
    let [r, g, b] = color_picker::to_8bit(rgb);
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// `g` over all of `rect`, over what shows through it.
pub fn paint(ui: &Ui, rect: Rect, g: &GradientColors, radial: bool) {
    let p = ui.painter();
    let color = |t: f64| rgba(g.color_at(t), g.alpha_at(t));
    theme::paint_true_color(p, rect, Color32::WHITE);
    let count = 32;
    if radial {
        let far = rect.size().length() / 2.0;
        let p = p.with_clip_rect(rect.intersect(p.clip_rect()));
        for i in (0..=count).rev() {
            let t = i as f32 / count as f32;
            p.circle_filled(rect.center(), far * t.max(0.02), color(f64::from(t)));
        }
        return;
    }
    let mut mesh = theme::true_color_mesh(p.ctx());
    for i in 0..=count {
        let t = i as f32 / count as f32;
        let x = rect.left() + t * rect.width();
        let base = mesh.vertices.len() as u32;
        for y in [rect.top(), rect.bottom()] {
            let vertex = theme::true_color_vertex(pos2(x, y), color(f64::from(t)));
            mesh.vertices.push(vertex);
        }
        if base > 0 {
            mesh.add_triangle(base - 2, base - 1, base);
            mesh.add_triangle(base - 1, base, base + 1);
        }
    }
    p.add(mesh);
}

/// Locations of `stops`.
fn locations<T>(stops: &[(f64, T)]) -> Vec<f64> {
    stops.iter().map(|s| s.0).collect()
}

/// Sort `stops` by location; returns where the stop at `i` went.
fn resort<T: Copy>(stops: &mut [(f64, T)], i: usize) -> usize {
    let mut order: Vec<usize> = (0..stops.len()).collect();
    order.cold_sort_by(|a, b| stops[*a].0.total_cmp(&stops[*b].0));
    let copy = stops.to_vec();
    for (k, o) in order.iter().enumerate() {
        stops[k] = copy[*o];
    }
    order.iter().position(|o| *o == i).unwrap_or(i)
}

/// Insert a stop at `t` with `value` into sorted `stops`, splitting its gap
/// into two even ones; returns its index.
fn insert<T: Copy>(stops: &mut Vec<(f64, T)>, mids: &mut Vec<f64>, t: f64, value: T) -> usize {
    let k = stops.iter().position(|s| s.0 > t).unwrap_or(stops.len());
    stops.insert(k, (t, value));
    if k == 0 {
        mids.insert(0, 0.5);
    } else if k == stops.len() - 1 {
        mids.push(0.5);
    } else {
        mids[k - 1] = 0.5;
        mids.insert(k, 0.5);
    }
    k
}

/// Remove stop `i` from `stops`, joining its gaps into one even one.
fn remove<T>(stops: &mut Vec<(f64, T)>, mids: &mut Vec<f64>, i: usize) {
    stops.remove(i);
    if mids.is_empty() {
        return;
    }
    if i == 0 {
        mids.remove(0);
    } else if i >= mids.len() {
        mids.pop();
    } else {
        mids.remove(i);
        mids[i - 1] = 0.5;
    }
}

impl Ramp {
    /// Opacity has stops of its own.
    pub fn new(g: GradientColors) -> Self {
        Ramp {
            g,
            sel: Sel::Color(0),
            joined: false,
            drag: None,
        }
    }

    /// Each color has its opacity: stops of `g` that have none, or no color, get what is there.
    pub fn joined(g: &GradientColors) -> Self {
        let mut places: Vec<f64> = locations(&g.colors);
        places.extend(locations(&g.alphas));
        places.cold_sort_by(f64::total_cmp);
        places.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        let same = |stops: &[f64]| {
            let near = |(a, b): (&f64, &f64)| (a - b).abs() < 1e-6;
            stops.len() == places.len() && stops.iter().zip(&places).all(near)
        };
        let even = vec![0.5; places.len().saturating_sub(1)];
        // (An opacity that is the same everywhere asks for no stops.)
        let opaque = g.alphas.iter().all(|a| (a.1 - 1.0).abs() < 1e-6);
        let g = if opaque || same(&locations(&g.colors)) {
            GradientColors {
                alphas: g.colors.iter().map(|c| (c.0, g.alpha_at(c.0))).collect(),
                alpha_mids: g.color_mids.clone(),
                ..g.clone()
            }
        } else {
            GradientColors {
                colors: places.iter().map(|t| (*t, g.color_at(*t))).collect(),
                alphas: places.iter().map(|t| (*t, g.alpha_at(*t))).collect(),
                color_mids: even.clone(),
                alpha_mids: even,
            }
        };
        Ramp {
            joined: true,
            ..Self::new(g)
        }
    }

    /// The selected stop's location or the selected midpoint (0–1 of its
    /// gap).
    pub fn location(&self) -> f64 {
        match self.sel {
            Sel::Color(i) => self.g.colors[i].0,
            Sel::Opacity(i) => self.g.alphas[i].0,
            Sel::ColorMid(i) => self.g.color_mids[i],
            Sel::OpacityMid(i) => self.g.alpha_mids[i],
        }
    }

    /// Move the selected stop or midpoint (stops stay in location order).
    pub fn set_location(&mut self, t: f64) {
        let mid = t.clamp(MIDPOINT_RANGE.0, MIDPOINT_RANGE.1);
        let t = t.clamp(0.0, 1.0);
        match self.sel {
            Sel::Color(i) => {
                self.g.colors[i].0 = t;
                if self.joined {
                    self.g.alphas[i].0 = t;
                    resort(&mut self.g.alphas, i);
                }
                self.sel = Sel::Color(resort(&mut self.g.colors, i));
            }
            Sel::Opacity(i) => {
                self.g.alphas[i].0 = t;
                self.sel = Sel::Opacity(resort(&mut self.g.alphas, i));
            }
            Sel::ColorMid(i) => {
                self.g.color_mids[i] = mid;
                if self.joined {
                    self.g.alpha_mids[i] = mid;
                }
            }
            Sel::OpacityMid(i) => self.g.alpha_mids[i] = mid,
        }
    }

    pub fn can_delete(&self) -> bool {
        match self.sel {
            Sel::Color(_) => self.g.colors.len() > 2,
            Sel::Opacity(_) => self.g.alphas.len() > 2,
            Sel::ColorMid(_) | Sel::OpacityMid(_) => false,
        }
    }

    /// Remove the selected stop (two of each kind stay) and select its
    /// neighbour.
    pub fn delete(&mut self) {
        if !self.can_delete() {
            return;
        }
        match self.sel {
            Sel::Color(i) => {
                if self.joined {
                    remove(&mut self.g.alphas, &mut self.g.alpha_mids, i);
                }
                remove(&mut self.g.colors, &mut self.g.color_mids, i);
                self.sel = Sel::Color(i.saturating_sub(1));
            }
            Sel::Opacity(i) => {
                remove(&mut self.g.alphas, &mut self.g.alpha_mids, i);
                self.sel = Sel::Opacity(i.saturating_sub(1));
            }
            _ => {}
        }
    }

    /// Add a stop of the kind at location `t` with the gradient's value there
    /// and select it.
    pub fn add(&mut self, color: bool, t: f64) {
        let t = t.clamp(0.0, 1.0);
        if color || self.joined {
            let (c, a) = (self.g.color_at(t), self.g.alpha_at(t));
            let k = insert(&mut self.g.colors, &mut self.g.color_mids, t, c);
            if self.joined {
                insert(&mut self.g.alphas, &mut self.g.alpha_mids, t, a);
            }
            self.sel = Sel::Color(k);
        } else {
            let a = self.g.alpha_at(t);
            let k = insert(&mut self.g.alphas, &mut self.g.alpha_mids, t, a);
            self.sel = Sel::Opacity(k);
        }
    }

    /// The gaps whose midpoints show: those beside the selected stop, or the
    /// selected midpoint's; on the color row or not.
    fn shown_mids(&self) -> (bool, Vec<usize>) {
        let beside = |i: usize, n: usize| -> Vec<usize> {
            [i.checked_sub(1), (i + 1 < n).then_some(i)]
                .into_iter()
                .flatten()
                .collect()
        };
        match self.sel {
            Sel::Color(i) => (true, beside(i, self.g.colors.len())),
            Sel::Opacity(i) => (false, beside(i, self.g.alphas.len())),
            Sel::ColorMid(i) => (true, vec![i]),
            Sel::OpacityMid(i) => (false, vec![i]),
        }
    }

    /// Where gap `i`'s midpoint is, as a location.
    fn mid_location(&self, color: bool, i: usize) -> f64 {
        let (ts, mids) = if color {
            (locations(&self.g.colors), &self.g.color_mids)
        } else {
            (locations(&self.g.alphas), &self.g.alpha_mids)
        };
        let m = mids.get(i).copied().unwrap_or(0.5);
        ts[i] + (ts[i + 1] - ts[i]) * m
    }

    /// The opacity of the selected color, where each has one.
    pub fn opacity(&self) -> Option<f64> {
        match self.sel {
            Sel::Color(i) if self.joined => self.g.alphas.get(i).map(|a| a.1),
            _ => None,
        }
    }

    pub fn set_opacity(&mut self, to: f64) {
        if let Sel::Color(i) = self.sel
            && let Some(alpha) = self.g.alphas.get_mut(i).filter(|_| self.joined)
        {
            alpha.1 = to.clamp(0.0, 1.0);
        }
    }

    /// All of it the other way round.
    pub fn reverse(&mut self) {
        fn turn<T>(stops: &mut [(f64, T)], mids: &mut [f64]) {
            stops.reverse();
            stops.iter_mut().for_each(|s| s.0 = 1.0 - s.0);
            mids.reverse();
            mids.iter_mut().for_each(|m| *m = 1.0 - *m);
        }
        let (colors, alphas) = (self.g.colors.len(), self.g.alphas.len());
        turn(&mut self.g.colors, &mut self.g.color_mids);
        turn(&mut self.g.alphas, &mut self.g.alpha_mids);
        self.sel = match self.sel {
            Sel::Color(i) => Sel::Color(colors - 1 - i),
            Sel::Opacity(i) => Sel::Opacity(alphas - 1 - i),
            Sel::ColorMid(i) => Sel::ColorMid(colors - 2 - i),
            Sel::OpacityMid(i) => Sel::OpacityMid(alphas - 2 - i),
        };
    }

    /// The ramp at `ramp` with its stops: pick, add, drag and pull off stops, drag midpoints. What
    /// was done to it.
    pub fn stops(&mut self, ui: &Ui, id: Id, ramp: Rect) -> RampEdit {
        let before = self.g.clone();
        let was_dragged = self.drag.is_some();
        let x_of = |t: f64| ramp.left() + t as f32 * ramp.width();
        let t_of = |x: f32| ((x - ramp.left()) / ramp.width()).clamp(0.0, 1.0) as f64;
        let hit = Rect::from_min_max(
            pos2(ramp.left() - STOP_HALF - 2.0, ramp.top() - 16.0),
            pos2(ramp.right() + STOP_HALF + 2.0, ramp.bottom() + 18.0),
        );
        let resp = ui.interact(hit, id, Sense::click_and_drag());
        let (pressed, released, pointer) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.interact_pos(),
            )
        });
        if pressed
            && resp.hovered()
            && let Some(p) = pointer
            && !ramp.y_range().contains(p.y)
        {
            // (Joined, there are only midpoints above.)
            let below = p.y > ramp.bottom();
            let color = below || self.joined;
            let nearest = |ts: &[f64], within: f32| {
                ts.iter()
                    .enumerate()
                    .map(|(i, t)| (i, (x_of(*t) - p.x).abs()))
                    .filter(|(_, d)| *d <= within)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            };
            let stops = if color {
                locations(&self.g.colors)
            } else {
                locations(&self.g.alphas)
            };
            let (mid_row, gaps) = self.shown_mids();
            let mids: Vec<f64> = gaps
                .iter()
                .map(|g| self.mid_location(mid_row, *g))
                .collect();
            let found = nearest(&stops, STOP_HALF + 1.0)
                .filter(|_| below || !self.joined)
                .map(|i| {
                    if color {
                        Sel::Color(i)
                    } else {
                        Sel::Opacity(i)
                    }
                })
                .or_else(|| {
                    (mid_row == color)
                        .then(|| nearest(&mids, DIAMOND + 2.0))
                        .flatten()
                        .map(|k| {
                            if color {
                                Sel::ColorMid(gaps[k])
                            } else {
                                Sel::OpacityMid(gaps[k])
                            }
                        })
                });
            match found {
                Some(sel) => self.sel = sel,
                None if below || !self.joined => self.add(color, t_of(p.x)),
                None => {}
            }
            if found.is_some() || below || !self.joined {
                self.drag = Some(Drag { off: false });
            }
        }
        if let (Some(mut drag), Some(p)) = (self.drag, pointer)
            && resp.dragged()
        {
            match self.sel {
                Sel::Color(_) | Sel::Opacity(_) => {
                    let away = if self.sel.color() {
                        p.y - ramp.bottom()
                    } else {
                        ramp.top() - p.y
                    };
                    drag.off = self.can_delete() && away > PULL_OFF;
                    self.set_location(t_of(p.x));
                }
                Sel::ColorMid(i) | Sel::OpacityMid(i) => {
                    let ts = if self.sel.color() {
                        locations(&self.g.colors)
                    } else {
                        locations(&self.g.alphas)
                    };
                    let (x0, x1) = (x_of(ts[i]), x_of(ts[i + 1]));
                    if x1 - x0 > 1.0 {
                        self.set_location(((p.x - x0) / (x1 - x0)) as f64);
                    }
                }
            }
            self.drag = Some(drag);
        }
        if released
            && let Some(drag) = self.drag.take()
            && drag.off
        {
            self.delete();
        }
        let resp = resp.labeled(egui::WidgetType::Other, tr("Click to add stop"));
        if self.drag.is_none() {
            resp.on_hover_text(tr("Click to add stop"));
        }
        self.paint_ramp(ui, ramp);
        let pulled = self.drag.is_some_and(|d| d.off);
        let p = ui.painter();
        for (i, (t, a)) in self.g.alphas.iter().enumerate().filter(|_| !self.joined) {
            let sel = self.sel == Sel::Opacity(i);
            if sel && pulled {
                continue;
            }
            let g = ((1.0 - a) * 255.0).round().clamp(0.0, 255.0) as u8;
            stop_marker(p, x_of(*t), ramp.top(), false, Color32::from_gray(g), sel);
        }
        for (i, (t, c)) in self.g.colors.iter().enumerate() {
            let sel = self.sel == Sel::Color(i);
            if sel && pulled {
                continue;
            }
            stop_marker(p, x_of(*t), ramp.bottom(), true, rgba(*c, 1.0), sel);
        }
        if !pulled {
            let (color, gaps) = self.shown_mids();
            let y = if color && !self.joined {
                ramp.bottom() + DIAMOND_GAP
            } else {
                ramp.top() - DIAMOND_GAP
            };
            for g in gaps {
                let selected = matches!(
                    (self.sel, color),
                    (Sel::ColorMid(i), true) | (Sel::OpacityMid(i), false) if i == g
                );
                diamond(p, pos2(x_of(self.mid_location(color, g)), y), selected);
            }
        }
        match self.drag {
            Some(_) if self.g != before => RampEdit::Going,
            None if was_dragged || self.g != before => RampEdit::Done,
            _ => RampEdit::None,
        }
    }

    /// The gradient over a checkerboard (what shows through transparency).
    fn paint_ramp(&self, ui: &Ui, ramp: Rect) {
        let p = ui.painter();
        const CHECK: f32 = 6.0;
        let (cols, rows) = (
            (ramp.width() / CHECK).ceil() as usize,
            (ramp.height() / CHECK).ceil() as usize,
        );
        // The gradient's own colors, whatever the skin.
        theme::paint_true_color(p, ramp, Color32::WHITE);
        for r in 0..rows {
            for c in (r % 2..cols).step_by(2) {
                let cell = Rect::from_min_size(
                    ramp.min + vec2(c as f32 * CHECK, r as f32 * CHECK),
                    vec2(CHECK, CHECK),
                )
                .intersect(ramp);
                theme::paint_true_color(p, cell, Color32::from_gray(0xcc));
            }
        }
        let mut ts = self.g.ramp_positions(31);
        ts.insert(0, 0.0);
        ts.push(1.0);
        ts.dedup();
        let mut mesh = theme::true_color_mesh(p.ctx());
        for t in ts {
            let c = rgba(self.g.color_at(t), self.g.alpha_at(t));
            let x = ramp.left() + t as f32 * ramp.width();
            let base = mesh.vertices.len() as u32;
            for y in [ramp.top(), ramp.bottom()] {
                mesh.vertices.push(theme::true_color_vertex(pos2(x, y), c));
            }
            if base > 0 {
                mesh.add_triangle(base - 2, base - 1, base);
                mesh.add_triangle(base - 1, base, base + 1);
            }
        }
        p.add(mesh);
        p.rect_stroke(
            ramp,
            0.0,
            Stroke::new(1.0, color::DIVIDER),
            egui::StrokeKind::Outside,
        );
    }
}

/// A stop: a square filled with its color (opacity: grey, black opaque)
/// pointing at the ramp edge `edge` from above (opacity) or below (color),
/// outlined in blue when selected.
fn stop_marker(p: &egui::Painter, x: f32, edge: f32, below: bool, fill: Color32, selected: bool) {
    let dir = if below { 1.0 } else { -1.0 };
    let tip = pos2(x, edge + dir * 1.0);
    let neck = edge + dir * 5.0;
    let body = Rect::from_x_y_ranges(
        x - STOP_HALF..=x + STOP_HALF,
        if below {
            neck..=neck + 10.0
        } else {
            neck - 10.0..=neck
        },
    );
    let outline = if selected {
        color::ACCENT
    } else {
        Color32::from_gray(0xd0)
    };
    let shape = vec![
        tip,
        pos2(body.right(), neck),
        if below {
            body.right_bottom()
        } else {
            body.right_top()
        },
        if below {
            body.left_bottom()
        } else {
            body.left_top()
        },
        pos2(body.left(), neck),
    ];
    p.add(egui::Shape::convex_polygon(shape, outline, Stroke::NONE));
    theme::paint_true_color(p, body.shrink(2.0), fill);
}

/// A midpoint: AE's hollow diamond, filled when selected.
fn diamond(p: &egui::Painter, c: Pos2, selected: bool) {
    let pts = vec![
        c + vec2(0.0, -DIAMOND),
        c + vec2(DIAMOND, 0.0),
        c + vec2(0.0, DIAMOND),
        c + vec2(-DIAMOND, 0.0),
    ];
    let ink = Color32::from_gray(0xd0);
    let fill = if selected { ink } else { Color32::TRANSPARENT };
    p.add(egui::Shape::convex_polygon(
        pts,
        fill,
        Stroke::new(1.0, ink),
    ));
}

/// The Linear / Radial Gradient button: a small ramp of its kind.
pub fn type_button(ui: &Ui, r: Rect, radial: bool, on: bool, hovered: bool) {
    let p = ui.painter();
    let bg = match (on, hovered) {
        (true, _) => Color32::from_gray(0x4a),
        (false, true) => Color32::from_gray(0x33),
        (false, false) => Color32::TRANSPARENT,
    };
    p.rect_filled(r, 3.0, bg);
    let inner = Rect::from_center_size(r.center(), vec2(14.0, 10.0));
    if radial {
        p.rect_filled(inner, 1.0, Color32::from_gray(0x30));
        for k in (1..=5).rev() {
            let f = k as f32 / 5.0;
            let g = (0xe0 as f32 - f * 0xb0 as f32) as u8;
            p.circle_filled(inner.center(), 4.5 * f, Color32::from_gray(g));
        }
    } else {
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(inner.left_top(), Color32::from_gray(0xe0));
        mesh.colored_vertex(inner.left_bottom(), Color32::from_gray(0xe0));
        mesh.colored_vertex(inner.right_top(), Color32::from_gray(0x30));
        mesh.colored_vertex(inner.right_bottom(), Color32::from_gray(0x30));
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        p.add(mesh);
    }
    p.rect_stroke(
        inner,
        1.0,
        Stroke::new(1.0, color::ICON),
        egui::StrokeKind::Outside,
    );
}

/// Chinese for what is said here.
pub const ZH: &[(&str, &str)] = &[("Click to add stop", "单击以添加色标")];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_and_midpoints_edit_like_ae() {
        let mut ed = Ramp::new(GradientColors::default());
        // A stop added in the middle takes the gradient's color there; its two gaps are even.
        ed.add(true, 0.5);
        assert_eq!(ed.g.colors[1], (0.5, [0.5; 3]));
        assert_eq!(ed.sel, Sel::Color(1));
        assert_eq!(ed.g.color_mids, [0.5, 0.5]);
        // Its midpoints show beside it.
        assert_eq!(ed.shown_mids(), (true, vec![0, 1]));
        ed.sel = Sel::ColorMid(1);
        ed.set_location(0.25);
        assert_eq!(ed.location(), 0.25);
        // Midpoints stay in 5 %–95 %.
        ed.set_location(1.0);
        assert_eq!(ed.location(), MIDPOINT_RANGE.1);
        // A stop dragged past another stays selected; stops stay in order.
        ed.sel = Sel::Color(0);
        ed.set_location(0.75);
        assert_eq!(ed.sel, Sel::Color(1));
        assert_eq!(locations(&ed.g.colors), [0.5, 0.75, 1.0]);
        // Delete joins the gaps into an even one and keeps two of each kind.
        ed.delete();
        assert_eq!((ed.g.colors.len(), ed.g.color_mids.len()), (2, 1));
        ed.delete();
        assert_eq!(ed.g.colors.len(), 2);
        ed.sel = Sel::Opacity(0);
        ed.delete();
        assert_eq!(ed.g.alphas.len(), 2);
    }

    #[test]
    fn colors_with_an_opacity_each_stay_together() {
        let g = GradientColors {
            alphas: vec![(0.0, 1.0), (0.5, 0.5), (1.0, 0.0)],
            alpha_mids: vec![0.5; 2],
            ..Default::default()
        };
        let mut ramp = Ramp::joined(&g);
        assert_eq!(locations(&ramp.g.colors), [0.0, 0.5, 1.0]);
        assert_eq!(locations(&ramp.g.alphas), [0.0, 0.5, 1.0]);
        assert_eq!(ramp.g.color_at(0.5), g.color_at(0.5));
        ramp.sel = Sel::Color(1);
        assert_eq!(ramp.opacity(), Some(0.5));
        ramp.set_opacity(0.2);
        ramp.set_location(0.7);
        assert_eq!((ramp.g.colors[1].0, ramp.g.alphas[1]), (0.7, (0.7, 0.2)));
        ramp.add(true, 0.3);
        assert_eq!((ramp.g.colors.len(), ramp.g.alphas.len()), (4, 4));
        ramp.sel = Sel::ColorMid(0);
        ramp.set_location(0.2);
        assert_eq!(ramp.g.alpha_mids[0], 0.2);
        let (first, last) = (ramp.g.colors[0].1, ramp.g.colors[3].1);
        ramp.reverse();
        assert_eq!((ramp.g.colors[0].1, ramp.g.colors[3].1), (last, first));
        assert_eq!((ramp.sel, ramp.location()), (Sel::ColorMid(2), 0.8));
        ramp.sel = Sel::Color(2);
        ramp.delete();
        assert_eq!((ramp.g.colors.len(), ramp.g.alphas.len()), (3, 3));
        // Nothing is seen through: what the opacity stops were is no matter.
        let ramp = Ramp::joined(&GradientColors::default());
        assert_eq!(ramp.g.alphas, [(0.0, 1.0), (1.0, 1.0)]);
    }
}
