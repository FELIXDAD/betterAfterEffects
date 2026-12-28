use super::*;
use crate::render::View;
use bae_anim::glam::DVec2;
use bae_model::Time;
use egui::{Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, vec2};

/// AE 26 draws the regions in light gray with a dark line beside it, so that
/// they show on light and on dark pictures, brighter while one is dragged.
const LINE: Color32 = Color32::from_rgb(0xd3, 0xd3, 0xd3);
const LINE_ACTIVE: Color32 = Color32::WHITE;
const HANDLE: Color32 = Color32::from_rgb(0xf7, 0xf7, 0xf7);
const SHADE: Color32 = Color32::from_black_alpha(190);
/// How near a corner or the cross the pointer grabs it, in points.
const GRAB: f32 = 5.0;

/// Magnify Feature When Dragging: the lens shows what the feature region holds
/// five times enlarged, whatever the viewer's magnification, once the point
/// was dragged further than `LENS_AFTER` points. From 400 % up the picture is
/// large enough and there is none.
const LENS_SCALE: f32 = 5.0;
const LENS_BELOW: f32 = 4.0;
const LENS_AFTER: f32 = 3.0;
/// What a drag moves (AE's Layer panel).
#[derive(Clone, Copy)]
enum Handle {
    /// The whole track point: inside the search region.
    Center,
    /// The two regions without the attach point: the same with Alt/Option.
    Regions,
    /// The attach point's cross.
    Attach,
    /// The search region's edge.
    Search,
    /// A corner of a region.
    Size { outer: bool, x: f64, y: f64 },
}
impl Handle {
    fn cursor(self) -> CursorIcon {
        match self {
            Handle::Size { x, y, .. } if x == y => CursorIcon::ResizeNwSe,
            Handle::Size { .. } => CursorIcon::ResizeNeSw,
            _ => CursorIcon::Move,
        }
    }
}
#[derive(Clone, Copy)]
struct Geometry {
    center: DVec2,
    feature: DVec2,
    offset: DVec2,
    search: DVec2,
    attach: DVec2,
}
/// The search region stays this much (layer pixels) outside the feature region
/// on every side (AE).
const RIM: f64 = 1.;
/// The smallest feature region.
const LEAST: f64 = 2.;
impl Geometry {
    fn moved(mut self, h: Handle, d: DVec2) -> Self {
        match h {
            Handle::Center => {
                self.center += d;
                self.attach += d;
            }
            Handle::Regions => self.center += d,
            Handle::Attach => self.attach += d,
            Handle::Search => {
                let room = (self.search - self.feature) * 0.5 - RIM;
                let room = room.max(DVec2::ZERO);
                self.offset = (self.offset + d).clamp(-room, room);
            }
            Handle::Size { outer, x, y } => {
                // Either region grows and shrinks around its own center.
                let change = DVec2::new(2. * x * d.x, 2. * y * d.y);
                if outer {
                    self.search = (self.search + change).max(DVec2::ZERO);
                } else {
                    self.feature = (self.feature + change).max(DVec2::splat(LEAST));
                }
                // The search region always holds the feature region: each
                // side the feature region would pass goes out with it.
                let (from, to) = self.region(true);
                let (inner_from, inner_to) = self.region(false);
                let from = from.min(inner_from - RIM);
                let to = to.max(inner_to + RIM);
                self.search = to - from;
                self.offset = (from + to) * 0.5 - self.center;
            }
        }
        self
    }
    fn edits(self, base: Geometry, h: Handle) -> Vec<(&'static str, DVec2)> {
        match h {
            Handle::Center => vec![
                ("feature_center", self.center),
                ("attach_point", self.attach),
            ],
            Handle::Regions => vec![
                ("feature_center", self.center),
                ("attach_offset", self.attach - self.center),
            ],
            Handle::Attach => vec![
                ("attach_point", self.attach),
                ("attach_offset", self.attach - self.center),
            ],
            Handle::Search => vec![("search_offset", self.offset)],
            // Resizing one region may push the other.
            Handle::Size { .. } => [
                ("feature_size", self.feature, base.feature),
                ("search_size", self.search, base.search),
                ("search_offset", self.offset, base.offset),
            ]
            .into_iter()
            .filter(|(_, new, old)| new != old)
            .map(|(attr, new, _)| (attr, new))
            .collect(),
        }
    }
    /// The feature or the search region.
    fn region(&self, outer: bool) -> (DVec2, DVec2) {
        let (center, size) = if outer {
            (self.center + self.offset, self.search)
        } else {
            (self.center, self.feature)
        };
        (center - size * 0.5, center + size * 0.5)
    }
}
struct Drag {
    point: PrimPath,
    handle: Handle,
    start: Pos2,
    base: Geometry,
    time: Time,
    /// The point when the drag began (`base`'s search region grows).
    from: Geometry,
    /// Went further than a click's jitter: the lens shows.
    moved: bool,
}
impl Drag {
    /// The point with the pointer at `to`, moved `delta` layer pixels. The
    /// search region a growing feature region pushed out stays out when that
    /// shrinks again before the button is up (AE).
    fn at(&mut self, delta: DVec2) -> Geometry {
        let now = self.base.moved(self.handle, delta);
        if matches!(self.handle, Handle::Size { outer: false, .. }) {
            self.base.search = now.search;
            self.base.offset = now.offset;
        }
        now
    }
}
#[derive(Default)]
pub(crate) struct Overlay {
    drag: Option<Drag>,
    /// The points whose regions show their corners: the one last pressed, or
    /// all after an analysis (AE).
    selected: Vec<PrimPath>,
    /// Where the first point was drawn, in layer pixels.
    #[cfg(test)]
    pub(crate) drawn: Option<DVec2>,
}
/// A track point as it shows now.
struct Shown {
    path: PrimPath,
    now: Geometry,
    dragged: bool,
    lens: bool,
}
impl Overlay {
    /// Whether the points of a track on `layer` are drawn, and dragged.
    pub(crate) fn shows(cx: &PanelContext<'_>, layer: &PrimPath) -> bool {
        let shared = cx.resources.get::<Shared>();
        shared.is_some_and(|sh| {
            let s = sh.lock().unwrap();
            let track = s.current.as_ref();
            track.is_some_and(|t| query::owning_layer(cx.stage, t).as_ref() == Some(layer))
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        area: Rect,
        view: &View,
        min: DVec2,
        layer: &PrimPath,
        // The picture's.
        time: Time,
        // A tool or Space has the pointer: the points only show.
        busy: bool,
        magnify: impl Fn(&egui::Painter, Rect, DVec2, f32),
    ) {
        let Some(sh) = cx.resources.get::<Shared>() else {
            self.drag = None;
            return;
        };
        let s = sh.lock().unwrap();
        let Some(track) = s
            .current
            .as_ref()
            .filter(|p| query::owning_layer(cx.stage, p).as_ref() == Some(layer))
        else {
            self.drag = None;
            return;
        };
        let painter = ui.painter_at(area);
        let screen = |p: DVec2| view.to_screen(p - min);
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let movable = !busy && s.job.is_none() && !query::is_locked(cx.stage, layer);
        let alt = ui.input(|i| i.modifiers.alt);
        let ppp = ui.ctx().pixels_per_point();
        let points = model::points(cx.stage, track);
        if s.job.is_some() {
            self.selected.clone_from(&points);
        }
        // Of the frames an analysis found so far, the one in the picture.
        let comp = query::owning_comp(cx.stage, layer);
        let info = comp.and_then(|comp| query::comp_info(cx.stage, &comp));
        let found = info.and_then(|info| {
            let shown = |f: &&Frame| info.playhead_time(f.time) == info.playhead_time(time);
            s.live.iter().rev().find(shown)
        });
        let mut shown = Vec::new();
        for (i, path) in points.into_iter().enumerate() {
            let at =
                |key| DVec2::from(model::vector_at(cx.stage, &path, key, time).unwrap_or_default());
            let mut now = Geometry {
                center: at("feature_center"),
                feature: at("feature_size"),
                offset: at("search_offset"),
                search: at("search_size"),
                attach: at("attach_point"),
            };
            if s.display.paths
                && let Some(a) = query::attr_spec(cx.stage, &path, "attach_point")
                && a.keyframes.len() > 1
            {
                let keys = a.keyframes.values().filter_map(|k| match k.value {
                    Value::Vec2(at) => Some(screen(at.into())),
                    _ => None,
                });
                track_path(&painter, keys, label_color(cx.stage, layer), ppp);
            }
            if let Some(v) = found.and_then(|f| f.points.get(i)) {
                now.center = v.center.into();
                now.attach = v.attach.map(DVec2::from).unwrap_or(now.center);
            }
            let (mut dragged, mut lens) = (false, false);
            if let Some(d) = self.drag.as_mut().filter(|d| d.point == path) {
                dragged = true;
                if let Some(p) = pointer {
                    d.moved |= p.distance(d.start) > LENS_AFTER;
                    now = d.at(view.to_comp(p) - view.to_comp(d.start));
                    lens = d.moved && matches!(d.handle, Handle::Center | Handle::Regions);
                }
            }
            shown.push(Shown {
                path,
                now,
                dragged,
                lens,
            });
        }
        #[cfg(test)]
        {
            self.drawn = shown.first().map(|p| p.now.center);
        }
        let attached: Vec<Pos2> = shown.iter().map(|p| screen(p.now.attach)).collect();
        let count = model::count(cx.stage, track).min(attached.len());
        joined(&painter, &attached[..count]);
        let mut hit = None;
        for p in &shown {
            let (pt, g) = (&p.path, p.now);
            let stroke = Stroke::new(1., if p.dragged { LINE_ACTIVE } else { LINE });
            let center = screen(g.center);
            let attach = screen(g.attach);
            let rects = [true, false].map(|outer| {
                let (from, to) = g.region(outer);
                (outer, Rect::from_two_pos(screen(from), screen(to)))
            });
            label(&painter, cx.stage, pt, rects[0].1.left_top());
            let corners = self.selected.contains(pt);
            for (outer, rect) in rects {
                if pointer.is_some_and(|p| rect.expand(3.).contains(p)) {
                    // The search region's edge moves it alone; inside it the
                    // whole point moves.
                    let edge = outer && !pointer.is_some_and(|p| rect.shrink(4.).contains(p));
                    let handle = match (edge, alt) {
                        (true, _) => Handle::Search,
                        (false, true) => Handle::Regions,
                        (false, false) => Handle::Center,
                    };
                    hit = Some((pt.clone(), handle, g));
                }
                let shade = Stroke::new(1., SHADE);
                let under = rect.translate(vec2(1., 1.));
                painter.rect_stroke(under, 0., shade, StrokeKind::Middle);
                painter.rect_stroke(rect, 0., stroke, StrokeKind::Middle);
                // Corners of a small region leave its middle to drag it by.
                let grab = GRAB.min(rect.width().min(rect.height()) * 0.3);
                for (x, y) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
                    let p = rect.center() + rect.size() * 0.5 * vec2(x as f32, y as f32);
                    if corners {
                        painter.rect_filled(Rect::from_center_size(p, vec2(5., 5.)), 0., HANDLE);
                    }
                    if pointer.is_some_and(|m| m.distance(p) < grab) {
                        hit = Some((pt.clone(), Handle::Size { outer, x, y }, g));
                    }
                }
            }
            cross(&painter, attach, [vec2(4., 0.), vec2(0., 4.)], stroke.color);
            let near = GRAB.min(rects[1].1.width().min(rects[1].1.height()) * 0.25);
            if pointer.is_some_and(|p| p.distance(attach) < near) {
                hit = Some((pt.clone(), Handle::Attach, g));
            }
            if s.display.magnify && p.lens && view.scale * ppp < LENS_BELOW {
                let scale = LENS_SCALE / ppp;
                let size = vec2(g.feature.x as f32 * view.aspect, g.feature.y as f32) * scale;
                // Over the panel's edges, like AE's window of its own.
                let layer = egui::LayerId::new(egui::Order::Foreground, ui.id().with("lens"));
                let over = ui.ctx().layer_painter(layer);
                let lens = Rect::from_center_size(center, size);
                for (grow, alpha) in [(4., 14), (3., 20), (2., 28)] {
                    let shade = Color32::from_black_alpha(alpha);
                    over.rect_filled(lens.expand(grow).translate(vec2(0., 1.)), 2., shade);
                }
                over.rect_filled(lens.expand(1.), 0., Color32::BLACK);
                magnify(&over.with_clip_rect(lens), lens, g.center - min, scale);
                cross(&over, center, [vec2(4., 4.), vec2(4., -4.)], LINE_ACTIVE);
            }
        }
        if !movable {
            self.drag = None;
            return;
        }
        if ui.input(|i| i.pointer.primary_pressed()) && pointer.is_some_and(|p| area.contains(p)) {
            self.selected = hit.iter().map(|h| h.0.clone()).collect();
        }
        if hit.is_none() && self.drag.is_none() {
            return;
        }
        let shown = self.drag.as_ref().map(|d| d.handle);
        if let Some(handle) = shown.or(hit.as_ref().map(|h| h.1)) {
            ui.ctx().set_cursor_icon(handle.cursor());
        }
        let resp = ui.interact(area, ui.id().with("track_point_drag"), Sense::drag());
        if resp.is_pointer_button_down_on()
            && ui.input(|i| i.pointer.primary_pressed())
            && let Some((point, handle, base)) = hit
            && let Some(start) = pointer
        {
            self.drag = Some(Drag {
                point,
                handle,
                base,
                start,
                time,
                from: base,
                moved: false,
            });
        }
        if ui.input(|i| i.pointer.primary_released())
            && let Some(mut d) = self.drag.take()
            && let Some(p) = pointer
            && p != d.start
        {
            let delta = view.to_comp(p) - view.to_comp(d.start);
            let new = d.at(delta);
            let time = query::to_key_time(cx.stage, &d.point, d.time);
            let edits: Vec<_> = new
                .edits(d.from, d.handle)
                .into_iter()
                .map(|(attr, v)| {
                    json!({"path": d.point, "attr": attr, "value": Value::Vec2(v.to_array()), "time": time})
                })
                .collect();
            if edits.is_empty() {
                return;
            }
            cx.invoke_with("attr.set_many", json!({"edits":edits}));
        }
    }
}

/// The lines AE draws between the attach points: an arrow from the first to
/// the second of two (rotation, scale), or the outline of a corner pin.
fn joined(painter: &egui::Painter, at: &[Pos2]) {
    let (lines, arrow) = match *at {
        [a, b] => {
            let middle = a.lerp(b, 0.5);
            let back = (a - b).normalized() * 5.5;
            let turn = |angle| middle + egui::emath::Rot2::from_angle(angle) * back;
            let turns = [std::f32::consts::FRAC_PI_4, -std::f32::consts::FRAC_PI_4];
            (vec![a, b], turns.map(|t| [turn(t), middle]).to_vec())
        }
        // The fourth corner of a parallel corner pin follows from the others.
        [a, b, c] => (vec![a, b, b + (c - a), c, a], Vec::new()),
        [a, b, c, d] => (vec![a, b, d, c, a], Vec::new()),
        _ => return,
    };
    for (shift, color) in [(vec2(1., 1.), SHADE), (egui::Vec2::ZERO, LINE)] {
        for line in lines.windows(2).map(|l| [l[0], l[1]]).chain(arrow.clone()) {
            painter.line_segment(line.map(|p| p + shift), Stroke::new(1., color));
        }
    }
}

fn label_color(stage: &Stage, layer: &PrimPath) -> Color32 {
    let label = stage
        .prim(layer)
        .and_then(|l| query::static_value(&l, "label"))
        .and_then(|v| v.as_f64())
        .unwrap_or_default();
    bae_ui::theme::label_color(label as usize)
}

/// A tracked path in the layer's label color (AE): a square with a dot for
/// each frame, joined by a thin line. One mesh, for tracks of many frames.
fn track_path(
    painter: &egui::Painter,
    keys: impl Iterator<Item = Pos2>,
    color: Color32,
    pixels_per_point: f32,
) {
    const HALF: f32 = 4.5;
    let visible = painter.clip_rect().expand(HALF + 1.);
    let mut line = Vec::new();
    let mut squares = egui::Mesh::default();
    for at in keys {
        line.push(at);
        if !visible.contains(at) {
            continue;
        }
        // Whole pixels keep the one-point lines sharp.
        let corner = (at - vec2(HALF, HALF)) * pixels_per_point;
        let corner = corner.round() / pixels_per_point;
        for (shift, color) in [(1., SHADE), (0., color)] {
            let mut rect = |x: f32, y: f32, w: f32, h: f32| {
                let from = corner + vec2(x + shift, y + shift);
                squares.add_colored_rect(Rect::from_min_size(from, vec2(w, h)), color);
            };
            let (size, end) = (2. * HALF, 2. * HALF - 1.);
            rect(0., 0., size, 1.);
            rect(0., end, size, 1.);
            rect(0., 1., 1., end - 1.);
            rect(end, 1., 1., end - 1.);
            rect(HALF - 1., HALF - 1., 2., 2.);
        }
    }
    let thin = Stroke::new(1., color.gamma_multiply(0.3));
    painter.add(egui::Shape::line(line, thin));
    painter.add(squares);
}

/// Two lines crossing at `at`, reaching `arms` to both sides, with a dark line
/// under them.
fn cross(painter: &egui::Painter, at: Pos2, arms: [egui::Vec2; 2], ink: Color32) {
    for (shift, color) in [(vec2(1., 1.), SHADE), (egui::Vec2::ZERO, ink)] {
        for arm in arms {
            let line = [at - arm + shift, at + arm + shift];
            painter.line_segment(line, Stroke::new(1., color));
        }
    }
}

/// The point's name above its search region, as AE writes it.
fn label(painter: &egui::Painter, stage: &Stage, point: &PrimPath, at: Pos2) {
    let name = query::display_name_of(stage, point);
    let at = at - vec2(0., 3.);
    for (shift, color) in [(vec2(1., 1.), SHADE), (egui::Vec2::ZERO, LINE)] {
        painter.text(
            at + shift,
            egui::Align2::LEFT_BOTTOM,
            &name,
            bae_ui::theme::small(),
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(offset: [f64; 2]) -> Geometry {
        Geometry {
            center: DVec2::new(100., 100.),
            feature: DVec2::splat(20.),
            offset: offset.into(),
            search: DVec2::splat(40.),
            attach: DVec2::new(100., 100.),
        }
    }
    fn drag(handle: Handle) -> Drag {
        let base = geometry([0., 0.]);
        Drag {
            point: PrimPath::root(),
            handle,
            start: Pos2::ZERO,
            base,
            time: Time::ZERO,
            from: base,
            moved: false,
        }
    }
    const FEATURE: Handle = Handle::Size {
        outer: false,
        x: 1.,
        y: 1.,
    };
    const SEARCH: Handle = Handle::Size {
        outer: true,
        x: 1.,
        y: 1.,
    };

    /// AE: past the search region the feature region takes it along, one
    /// layer pixel outside on every side, and it stays when the drag returns.
    #[test]
    fn a_growing_feature_region_pushes_the_search_region_out() {
        let mut d = drag(FEATURE);
        let within = d.at(DVec2::new(5., 5.));
        assert_eq!((within.feature.x, within.search.x), (30., 40.));
        let past = d.at(DVec2::new(25., 15.));
        assert_eq!(past.feature, DVec2::new(70., 50.));
        assert_eq!(past.search, DVec2::new(72., 52.));
        let back = d.at(DVec2::new(1., 1.));
        assert_eq!(back.feature, DVec2::splat(22.));
        assert_eq!(back.search, DVec2::new(72., 52.));
    }

    /// AE: only the side the feature region passes moves.
    #[test]
    fn an_offset_search_region_is_pushed_on_one_side() {
        let now = geometry([7.5, 0.]).moved(FEATURE, DVec2::new(7., 0.));
        assert_eq!(now.feature.x, 34.);
        // 87.5–127.5 around a feature region at 83–117.
        assert_eq!(now.region(true).0.x, 82.);
        assert_eq!(now.region(true).1.x, 127.5);
        assert_eq!(now.search.y, 40.);
    }

    /// AE: the search region stops one layer pixel outside the feature region.
    #[test]
    fn a_shrinking_search_region_stops_at_the_feature_region() {
        let small = geometry([6., -4.]).moved(SEARCH, DVec2::splat(-50.));
        assert_eq!(small.feature, DVec2::splat(20.));
        assert_eq!(small.search, DVec2::splat(22.));
        assert_eq!(small.offset, DVec2::ZERO, "around the feature region");
    }

    #[test]
    fn the_search_region_moves_as_far_as_it_holds_the_feature_region() {
        let moved = geometry([0., 0.]).moved(Handle::Search, DVec2::new(100., -3.));
        assert_eq!(moved.offset, DVec2::new(9., -3.));
        assert_eq!(moved.center, DVec2::new(100., 100.));
    }

    /// Only what changed is keyed; the regions alone leave the attach point.
    #[test]
    fn edits_name_what_the_drag_changed() {
        let base = geometry([0., 0.]);
        let names = |h: Handle, d: DVec2| {
            let edits = base.moved(h, d).edits(base, h);
            edits.into_iter().map(|e| e.0).collect::<Vec<_>>()
        };
        assert_eq!(names(FEATURE, DVec2::splat(5.)), ["feature_size"]);
        assert_eq!(
            names(FEATURE, DVec2::splat(15.)),
            ["feature_size", "search_size"]
        );
        assert_eq!(names(SEARCH, DVec2::splat(5.)), ["search_size"]);
        assert_eq!(
            names(Handle::Regions, DVec2::splat(5.)),
            ["feature_center", "attach_offset"]
        );
    }
}
