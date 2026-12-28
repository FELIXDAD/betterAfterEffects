//! What a drag in a drawing lines up with: the objects and artboards that are seen, and the anchors
//! of the paths among them.
// Covers in part: `ai:menu/Snapomatic on-off menu item`: edges, middles, anchors and how far it went; no angles, no even spacing, no outlines under the pointer
// Covers in part: `ai:menu/snappoint`: anchors and middles, not guides

use bae_draw::units::Units;
use bae_draw::{place, query, shape};
use bae_model::{PrimPath, PrimType, Stage};
use bae_ui_panels::view::Screen;
use bae_ui_panels::view::guides::{self, Held, Kind, Targets};
use bae_vector::kurbo::{Affine, Point, Rect, Vec2};
use egui::{Modifiers, Painter, Pos2};

use crate::i18n::tr;
use crate::state::DrawState;

/// Of more pieces than this only the edges are looked at, as they are seen: with their strokes, and
/// not their anchors. (To begin a drag is to take no longer than a frame.)
const MOST: usize = 2000;

/// Which of it is on, as the View menu has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct On {
    pub lines: bool,
    pub points: bool,
    /// The lines of the grid hold, and nothing else.
    pub grid: bool,
    /// All is on whole points.
    pub pixels: bool,
}

#[derive(Debug, Default)]
pub struct Guides {
    targets: Option<Targets>,
    /// What is dragged, where it was: a copy lines up with that.
    own: Targets,
    /// Of what they were gathered for [`Guides::keep`].
    of: Option<(u64, Rect, On)>,
    held: Held,
    /// What is told beside the pointer.
    told: String,
    /// Where the grid begins, while it holds; and whether whole points do.
    grid: Option<[f64; 2]>,
    pixels: bool,
    /// From one of its lines to the next.
    part: f64,
    /// Points of the screen from which on something is held.
    near: f64,
    /// What holds has no name, or nobody says how far something goes.
    no_names: bool,
    silent: bool,
}

impl Guides {
    /// Something begins to be dragged. `area`: what is seen; `goes`: what is dragged and all in it
    /// holds nothing.
    pub fn begin(
        &mut self,
        stage: &Stage,
        state: &mut DrawState,
        units: &Units,
        area: Rect,
        goes: &[PrimPath],
    ) {
        self.end();
        let on = state.guides;
        let prefs = &state.prefs;
        self.part = prefs.grid_every / prefs.grid_parts.round().max(1.0);
        self.near = prefs.snapping;
        (self.no_names, self.silent) = (!prefs.anchor_labels, !prefs.measurements);
        let edges = on.lines && prefs.alignment;
        // (Smart guides do nothing then, as in Illustrator.)
        self.pixels = on.pixels;
        if on.grid {
            let drawing = state.drawing(stage);
            self.grid = drawing.map(|d| super::viewing::zero(stage, &d));
            return;
        }
        if !on.lines && !on.points {
            return;
        }
        let mut targets = Targets::default();
        if edges && let Some(drawing) = state.drawing(stage) {
            for board in query::artboards(stage, &drawing) {
                if let Some(board) = query::artboard_info(stage, &board) {
                    let [x, y] = board.origin;
                    let [w, h] = board.size;
                    targets.add(Rect::new(x, y, x + w, y + h));
                }
            }
        }
        if edges && goes.len() <= MOST {
            for path in goes {
                let is = place::bounds_with(stage, path, place::in_drawing(stage, path));
                is.into_iter().for_each(|is| self.own.add(is));
            }
        } else if edges && let Some(frame) = state.frame(stage) {
            self.own.add(frame.to.transform_rect_bbox(frame.area));
        }
        self.own.sort();
        let goes: std::collections::HashSet<&str> = goes.iter().map(|p| p.as_str()).collect();
        let stays = |path: &PrimPath| {
            let mut above = path.self_and_ancestors();
            !above.any(|p| goes.contains(p))
        };
        for line in state.lines.all.iter().filter(|l| stays(&l.path)) {
            if let Some((across, at)) = line.straight() {
                targets.add_line(across, at);
            }
        }
        let seen = units.within(area);
        let few = seen.len() <= MOST;
        for unit in seen {
            let path = &units.list()[unit as usize].path;
            if !stays(path) {
                continue;
            }
            if !few {
                if edges {
                    targets.add(units.list()[unit as usize].bounds);
                }
                continue;
            }
            let to = place::in_drawing(stage, path);
            // (Without the strokes, as Illustrator does.)
            let is = place::bounds_with(stage, path, to);
            if edges && let Some(is) = is.filter(|r| r.is_finite()) {
                targets.add(is);
            }
            if on.points {
                anchors(stage, path, to, &mut targets);
            }
        }
        targets.sort();
        self.targets = Some(targets);
    }

    /// The same for a tool that draws: while it is in use, gathered again when something is
    /// another.
    pub fn keep(&mut self, stage: &Stage, state: &mut DrawState, units: &Units, area: Rect) {
        let of = Some((stage.revision(), area, state.guides));
        if self.of != of {
            self.begin(stage, state, units, area, &[]);
            self.of = of;
        }
    }

    pub fn end(&mut self) {
        self.targets = None;
        self.own = Targets::default();
        self.of = None;
        self.held = Held::default();
        self.told.clear();
        (self.grid, self.pixels) = (None, false);
    }

    /// How far the nearest line of the grid, or whole point, is from the edges of `area`.
    fn to_grid(&self, area: Rect, near: f64, free: [bool; 2]) -> Vec2 {
        let sides = [[area.x0, area.x1], [area.y0, area.y1]];
        let by = |k: usize| {
            if !free[k] {
                return 0.0;
            }
            if let Some(zero) = self.grid {
                let to = |v: f64| super::viewing::nearest(v, zero[k], self.part) - v;
                let [a, b] = sides[k].map(to);
                let least = if b.abs() < a.abs() { b } else { a };
                if least.abs() <= near {
                    return least;
                }
            }
            match self.pixels {
                true => sides[k][0].round() - sides[k][0],
                false => 0.0,
            }
        };
        Vec2::new(by(0), by(1))
    }

    /// Whether something else than what is there holds.
    fn is_regular(&self) -> bool {
        self.grid.is_some() || self.pixels
    }

    /// Something that would be at `area`, held at `grabbed` by the pointer: how far it goes from
    /// there. `free`: whether it can go across and down. With Ctrl or Command nothing holds it
    /// (AI-GROUP-024), with Alt what it is a copy of does first.
    pub fn hold(
        &mut self,
        area: Rect,
        grabbed: Option<Point>,
        screen: Screen,
        free: [bool; 2],
        keys: Modifiers,
    ) -> Vec2 {
        self.held = Held::default();
        if keys.command {
            return Vec2::ZERO;
        }
        let near = self.near / screen.zoom;
        let Some(targets) = self.targets.as_ref() else {
            return match self.is_regular() {
                true => self.to_grid(area, near, free),
                false => Vec2::ZERO,
            };
        };
        // An anchor that is dragged onto one is on it.
        if let Some(grabbed) = grabbed {
            let held = targets.hold_point(grabbed, near, free);
            if held.point.is_some() {
                self.held = held;
                return self.held.by;
            }
        }
        let own = keys.alt.then_some(&self.own);
        self.held = targets.hold(area, near, free, own);
        if self.held.by == Vec2::ZERO && self.pixels {
            return self.to_grid(area, near, free);
        }
        self.held.by
    }

    /// Where a point goes that is drawn or dragged to `at`.
    pub fn hold_point(&mut self, at: Point, screen: Screen, free: [bool; 2]) -> Point {
        self.held = Held::default();
        let near = self.near / screen.zoom;
        let point = Rect::from_points(at, at);
        let Some(targets) = &self.targets else {
            return match self.is_regular() {
                true => at + self.to_grid(point, near, free),
                false => at,
            };
        };
        self.held = targets.hold_point(at, near, free);
        if self.held.by == Vec2::ZERO && self.pixels {
            return at + self.to_grid(point, near, free);
        }
        at + self.held.by
    }

    pub fn tell(&mut self, told: String) {
        if self.targets.is_some() && !self.silent {
            self.told = told;
        }
    }

    pub fn paint(&self, p: &Painter, screen: Screen, at: Option<Pos2>) {
        if self.targets.is_none() {
            return;
        }
        let name = |kind| match kind {
            _ if self.no_names => String::new(),
            Kind::Anchor => tr("anchor").to_owned(),
            Kind::Center => tr("center").to_owned(),
        };
        let at = at.unwrap_or_else(|| p.clip_rect().center());
        guides::paint(p, screen, &self.held, name, at, &self.told);
    }
}

fn anchors(stage: &Stage, path: &PrimPath, to: Affine, out: &mut Targets) {
    let Some(view) = stage.prim(path) else { return };
    if !view.is_a(&PrimType::ART_PATH) {
        return;
    }
    let outline = shape::outline(&view);
    let contours = outline.iter().flat_map(|o| &o.contours);
    for anchor in contours.flat_map(|c| &c.anchors) {
        out.add_point(to * Point::new(anchor.at[0], anchor.at[1]));
    }
}

/// How far, in what the document counts in: `dX: 12 mm`.
pub fn told(all: &[(&str, f64)], units: &str) -> String {
    let times = 1.0 / bae_ui_panels::view::rulers::points_in(units);
    let one = |(name, v): &(&str, f64)| {
        let v = (v * times * 1000.0).round() / 1000.0;
        // (No "-0".)
        format!("{name}: {} {units}", v + 0.0)
    };
    all.iter().map(one).collect::<Vec<_>>().join("\n")
}

pub const ZH: &[(&str, &str)] = &[("anchor", "锚点"), ("center", "中心点")];
