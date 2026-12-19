//! Drop zones shown while a panel or a panel group is dragged, as in AE 26.
//!
//! The group under the pointer is covered by a translucent wash. Its content
//! (below the tab row) is cut into five zones: a center rectangle and a
//! trapezoid on each side, the corners joined by diagonals. The zone under
//! the pointer is highlighted: the center groups the panel with the others,
//! a side docks it beside the group. The tab row groups too ("Grouping zones
//! exist in the middle of a panel or group, and along the tab area of
//! panels", Adobe help); there a marker shows where the tab goes. Close to
//! the edge of a window, the window's own docking zone takes the panel along
//! the whole edge.
//!
//! The overlay is painted from the same geometry [`FrameZones::hit`] tests,
//! so what is highlighted is where the panel lands.

use egui::{Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

use super::DropZone;
use crate::theme::{color, metrics};

/// AE details that Adobe's help does not give, kept together: what each
/// value is based on is noted (measured on AE 26.2.1, or a guess still to
/// check against AE).
pub(crate) mod ae {
    use super::DropZone;

    /// Inset of the center zone from every side of a group's content
    /// (measured on AE 26.2.1: 50 pt on panels 1055 × 583 and 1054 × 585,
    /// 45° diagonals).
    pub const CENTER_INSET: f32 = 50.0;
    /// A small group keeps at least this share of its width and height for
    /// the center zone (guess: not measured on small panels).
    pub const CENTER_MIN_SHARE: f32 = 0.5;
    /// Depth of a window's docking zone along an edge: a strip over the
    /// panels as long as the edge (measured on AE 26.2.1: 20 pt).
    pub const WINDOW_EDGE_DEPTH: f32 = 20.0;
    /// The window edges that dock a panel along the whole edge (AE 26.2.1:
    /// left, right and bottom; nothing shows above the panels).
    pub const WINDOW_EDGES: [DropZone; 3] = [DropZone::Left, DropZone::Right, DropZone::Bottom];
    /// Share of the window a panel docked along a whole edge gets (guess:
    /// AE rebalances the groups, not measured).
    pub const WINDOW_EDGE_SHARE: f32 = 0.25;
    /// Opacity of a floating window while it follows the pointer
    /// (estimated from an AE 26.2.1 screenshot: about 0.65).
    pub const DRAGGED_WINDOW_OPACITY: f32 = 0.65;
    /// Where a panel dragged with Command (macOS) / Ctrl held becomes a
    /// floating window: its corner this far up and left of the pointer, so
    /// the pointer is on its tab row (AE 26.2.1: 2 pt left, 30 pt up with a
    /// 25 pt title bar).
    pub const FLOAT_GRAB: [f32; 2] = [2.0, 30.0];
    /// A panel dropped on the free part of another group's tab row goes
    /// first (AE 26.2.1, three times; on its own row it goes last).
    pub const FREE_ROW_FIRST: bool = true;
    /// Something follows the pointer while a docked panel is dragged
    /// (AE 26.2.1: nothing, only the zones).
    pub const GHOST_LABEL: bool = false;
    /// A marker on the tab row shows where the tab will go (AE 26.2.1: none,
    /// the whole row is highlighted).
    pub const TAB_MARKER: bool = false;
    /// Esc cancels a drag (guess).
    pub const ESC_CANCELS: bool = true;
}

/// Where in a group a drop lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    /// The tab row: into the group, at the pointer.
    Tabs,
    Zone(DropZone),
}

/// The drop zones of one panel group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameZones {
    /// The whole group, tab row included: what the wash covers.
    pub frame: Rect,
    /// The tab row; a stack has none.
    pub tabs: Option<Rect>,
    /// The panel content below the tab row: the five zones.
    pub content: Rect,
    /// The center zone.
    pub center: Rect,
}

impl FrameZones {
    /// The zones of a group drawn in `frame`, with a tab row `tab_row` high
    /// (0: none).
    pub fn new(frame: Rect, tab_row: f32) -> Self {
        let tabs = (tab_row > 0.0).then(|| {
            Rect::from_min_max(
                frame.min,
                pos2(frame.right(), (frame.top() + tab_row).min(frame.bottom())),
            )
        });
        let content = Rect::from_min_max(
            pos2(frame.left(), tabs.map_or(frame.top(), |t| t.bottom())),
            frame.max,
        );
        let inset = |len: f32| {
            ae::CENTER_INSET
                .min(len * (1.0 - ae::CENTER_MIN_SHARE) / 2.0)
                .max(0.0)
        };
        let center = content.shrink2(vec2(inset(content.width()), inset(content.height())));
        FrameZones {
            frame,
            tabs,
            content,
            center,
        }
    }

    /// The zone at `p`, if it is over the group.
    pub fn hit(&self, p: Pos2) -> Option<Hit> {
        if !self.frame.contains(p) {
            return None;
        }
        if self.tabs.is_some_and(|t| p.y < t.bottom()) {
            return Some(Hit::Tabs);
        }
        Some(Hit::Zone(self.zone(p)))
    }

    /// The zone of a point of the content: the center, or the side whose
    /// trapezoid holds it. Depths into each side are measured in units of
    /// that side's inset, so the diagonals (equal depth on two sides)
    /// separate the trapezoids.
    fn zone(&self, p: Pos2) -> DropZone {
        let (c, i) = (self.content, self.center);
        let dx = (i.left() - c.left()).max(f32::EPSILON);
        let dy = (i.top() - c.top()).max(f32::EPSILON);
        let sides = [
            ((p.x - c.left()) / dx, DropZone::Left),
            ((c.right() - p.x) / dx, DropZone::Right),
            ((p.y - c.top()) / dy, DropZone::Top),
            ((c.bottom() - p.y) / dy, DropZone::Bottom),
        ];
        let (depth, side) = sides
            .into_iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((1.0, DropZone::Center));
        if depth >= 1.0 { DropZone::Center } else { side }
    }

    /// The outline of a zone, clockwise on screen.
    pub fn polygon(&self, zone: DropZone) -> [Pos2; 4] {
        let (c, i) = (self.content, self.center);
        match zone {
            DropZone::Center => [
                i.left_top(),
                i.right_top(),
                i.right_bottom(),
                i.left_bottom(),
            ],
            DropZone::Left => [c.left_top(), i.left_top(), i.left_bottom(), c.left_bottom()],
            DropZone::Right => [
                i.right_top(),
                c.right_top(),
                c.right_bottom(),
                i.right_bottom(),
            ],
            DropZone::Top => [c.left_top(), c.right_top(), i.right_top(), i.left_top()],
            DropZone::Bottom => [
                i.left_bottom(),
                i.right_bottom(),
                c.right_bottom(),
                c.left_bottom(),
            ],
        }
    }

    /// Paints the wash, the zone lines and the highlighted `hit`; on the
    /// tab row, the marker at `marker` (x).
    pub fn paint(&self, painter: &Painter, hit: Hit, marker: Option<f32>) {
        let line = Stroke::new(metrics::DROP_ZONE_LINE, color::DROP_ZONE_LINE);
        painter.rect_filled(self.frame, 0.0, color::DROP_ZONE_IDLE);
        match hit {
            Hit::Tabs => {
                if let Some(tabs) = self.tabs {
                    painter.rect_filled(tabs, 0.0, color::DROP_ZONE);
                }
            }
            Hit::Zone(zone) => {
                painter.add(Shape::convex_polygon(
                    self.polygon(zone).to_vec(),
                    color::DROP_ZONE,
                    Stroke::NONE,
                ));
            }
        }
        let (c, i) = (self.content, self.center);
        for (outer, inner) in [
            (c.left_top(), i.left_top()),
            (c.right_top(), i.right_top()),
            (c.right_bottom(), i.right_bottom()),
            (c.left_bottom(), i.left_bottom()),
        ] {
            painter.line_segment([outer, inner], line);
        }
        painter.rect_stroke(i, 0.0, line, StrokeKind::Outside);
        if let (Some(tabs), Some(x), true) = (self.tabs, marker, ae::TAB_MARKER) {
            painter.vline(
                x,
                (tabs.top() + 3.0)..=(tabs.bottom() - 3.0),
                Stroke::new(metrics::DROP_MARKER, color::ACCENT),
            );
        }
    }
}

/// Where a tab dropped at `x` on a tab row goes: the panel index it is
/// inserted at, and the x of the marker. `tabs` are the row's tabs (panel
/// index, rect) from left to right; `count` the panels in the group;
/// `own_row`: the dragged panel is in this group. AE 26.2.1: before the tab
/// under the pointer; on the free part of the row, last on its own row and
/// first on another group's.
pub(crate) fn insertion(
    tabs: &[(usize, Rect)],
    x: f32,
    count: usize,
    own_row: bool,
) -> (usize, Option<f32>) {
    match tabs.iter().find(|(_, r)| x < r.right()) {
        Some((i, r)) => (*i, Some(r.left())),
        None if ae::FREE_ROW_FIRST && !own_row => (0, tabs.first().map(|(_, r)| r.left())),
        None => (count, tabs.last().map(|(_, r)| r.right())),
    }
}

/// The docking zone of a window's edge at `p`: within
/// [`ae::WINDOW_EDGE_DEPTH`] of one of [`ae::WINDOW_EDGES`] of `area`.
pub(crate) fn window_edge(area: Rect, p: Pos2) -> Option<DropZone> {
    if !area.contains(p) {
        return None;
    }
    ae::WINDOW_EDGES
        .iter()
        .map(|&side| {
            let depth = match side {
                DropZone::Left => p.x - area.left(),
                DropZone::Right => area.right() - p.x,
                DropZone::Top => p.y - area.top(),
                DropZone::Bottom => area.bottom() - p.y,
                DropZone::Center => f32::INFINITY,
            };
            (depth, side)
        })
        .filter(|(depth, _)| *depth < ae::WINDOW_EDGE_DEPTH)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, side)| side)
}

/// The band along a window's `side` that docks along the whole edge.
pub(crate) fn window_edge_rect(area: Rect, side: DropZone) -> Rect {
    let d = ae::WINDOW_EDGE_DEPTH
        .min(area.width() / 2.0)
        .min(area.height() / 2.0);
    match side {
        DropZone::Left => Rect::from_min_max(area.min, pos2(area.left() + d, area.bottom())),
        DropZone::Right => Rect::from_min_max(pos2(area.right() - d, area.top()), area.max),
        DropZone::Top => Rect::from_min_max(area.min, pos2(area.right(), area.top() + d)),
        DropZone::Bottom => Rect::from_min_max(pos2(area.left(), area.bottom() - d), area.max),
        DropZone::Center => area,
    }
}

/// Paints a window's docking zone along `side`.
pub(crate) fn paint_window_edge(painter: &Painter, area: Rect, side: DropZone) {
    painter.rect_filled(window_edge_rect(area, side), 0.0, color::DROP_ZONE_EDGE);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A group like AE's Composition panel in the reference screenshot:
    /// 1055 × 607 pt with a 24 pt tab row.
    fn comp() -> FrameZones {
        FrameZones::new(
            Rect::from_min_size(pos2(37.0, 30.0), vec2(1055.0, 607.0)),
            24.0,
        )
    }

    #[test]
    fn the_center_is_inset_50_points_below_the_tab_row() {
        let z = comp();
        assert_eq!(z.content.top(), 54.0);
        assert_eq!(
            z.center,
            Rect::from_min_max(pos2(87.0, 104.0), pos2(1042.0, 587.0))
        );
        // A small group keeps half its size for the center.
        let small = FrameZones::new(Rect::from_min_size(Pos2::ZERO, vec2(120.0, 88.0)), 28.0);
        assert_eq!(small.center.width(), 60.0);
        assert_eq!(small.center.height(), 30.0);
    }

    #[test]
    fn each_zone_holds_its_points_and_not_the_others() {
        let z = comp();
        let (c, i) = (z.content, z.center);
        let cases = [
            // Tab row, across its width.
            (pos2(40.0, 31.0), Some(Hit::Tabs)),
            (pos2(1090.0, 53.0), Some(Hit::Tabs)),
            // Center: just inside each side of its rectangle.
            (i.center(), Some(Hit::Zone(DropZone::Center))),
            (
                pos2(i.left() + 1.0, i.center().y),
                Some(Hit::Zone(DropZone::Center)),
            ),
            (
                pos2(i.right() - 1.0, i.top() + 1.0),
                Some(Hit::Zone(DropZone::Center)),
            ),
            (
                pos2(i.left() + 1.0, i.bottom() - 1.0),
                Some(Hit::Zone(DropZone::Center)),
            ),
            // Just outside the center: the side it borders.
            (
                pos2(i.left() - 1.0, i.center().y),
                Some(Hit::Zone(DropZone::Left)),
            ),
            (
                pos2(i.right() + 1.0, i.center().y),
                Some(Hit::Zone(DropZone::Right)),
            ),
            (
                pos2(i.center().x, i.top() - 1.0),
                Some(Hit::Zone(DropZone::Top)),
            ),
            (
                pos2(i.center().x, i.bottom() + 1.0),
                Some(Hit::Zone(DropZone::Bottom)),
            ),
            // Along the outer edges.
            (
                pos2(c.left() + 1.0, c.center().y),
                Some(Hit::Zone(DropZone::Left)),
            ),
            (
                pos2(c.right() - 1.0, c.center().y),
                Some(Hit::Zone(DropZone::Right)),
            ),
            (
                pos2(c.center().x, c.top() + 1.0),
                Some(Hit::Zone(DropZone::Top)),
            ),
            (
                pos2(c.center().x, c.bottom() - 1.0),
                Some(Hit::Zone(DropZone::Bottom)),
            ),
            // Outside the group.
            (pos2(36.0, 300.0), None),
            (pos2(500.0, 29.0), None),
            (pos2(500.0, 638.0), None),
        ];
        for (p, want) in cases {
            assert_eq!(z.hit(p), want, "{p:?}");
        }
    }

    /// The diagonals from the content's corners to the center's corners
    /// split neighbouring trapezoids: a point a little to either side of a
    /// diagonal falls in the trapezoid on that side.
    #[test]
    fn diagonals_split_the_trapezoids() {
        let z = comp();
        let (c, i) = (z.content, z.center);
        let corners = [
            (c.left_top(), i.left_top(), DropZone::Left, DropZone::Top),
            (c.right_top(), i.right_top(), DropZone::Right, DropZone::Top),
            (
                c.right_bottom(),
                i.right_bottom(),
                DropZone::Right,
                DropZone::Bottom,
            ),
            (
                c.left_bottom(),
                i.left_bottom(),
                DropZone::Left,
                DropZone::Bottom,
            ),
        ];
        for (outer, inner, beside, above_below) in corners {
            for t in [0.2, 0.5, 0.9] {
                let on = outer + (inner - outer) * t;
                // Toward the vertical edge: the left or right trapezoid.
                let toward_side = on + vec2((outer.x - inner.x).signum() * 2.0, 0.0);
                // Toward the horizontal edge: the top or bottom trapezoid.
                let toward_top = on + vec2(0.0, (outer.y - inner.y).signum() * 2.0);
                assert_eq!(
                    z.hit(toward_side),
                    Some(Hit::Zone(beside)),
                    "{toward_side:?}"
                );
                assert_eq!(
                    z.hit(toward_top),
                    Some(Hit::Zone(above_below)),
                    "{toward_top:?}"
                );
            }
        }
    }

    /// What is painted for a zone is where the hit test puts that zone.
    #[test]
    fn painted_zones_match_the_hit_test() {
        let z = comp();
        for zone in [
            DropZone::Center,
            DropZone::Left,
            DropZone::Right,
            DropZone::Top,
            DropZone::Bottom,
        ] {
            let poly = z.polygon(zone);
            let centroid = poly.iter().fold(Pos2::ZERO, |a, p| a + p.to_vec2() / 4.0);
            assert_eq!(z.hit(centroid), Some(Hit::Zone(zone)), "{zone:?}");
        }
    }

    #[test]
    fn stacks_have_no_tab_row() {
        let z = FrameZones::new(Rect::from_min_size(Pos2::ZERO, vec2(300.0, 400.0)), 0.0);
        assert_eq!(z.tabs, None);
        assert_eq!(z.hit(pos2(150.0, 2.0)), Some(Hit::Zone(DropZone::Top)));
    }

    #[test]
    fn tabs_go_before_the_tab_under_the_pointer() {
        let tabs = [
            (0, Rect::from_min_max(pos2(10.0, 0.0), pos2(60.0, 28.0))),
            (1, Rect::from_min_max(pos2(70.0, 0.0), pos2(150.0, 28.0))),
        ];
        assert_eq!(insertion(&tabs, 20.0, 2, false), (0, Some(10.0)));
        // Either half of a tab, and the gap before it.
        assert_eq!(insertion(&tabs, 55.0, 2, false), (0, Some(10.0)));
        assert_eq!(insertion(&tabs, 65.0, 2, false), (1, Some(70.0)));
        assert_eq!(insertion(&tabs, 140.0, 2, false), (1, Some(70.0)));
        // The free part of the row: first on another group's row, last on
        // its own.
        assert_eq!(insertion(&tabs, 200.0, 2, false), (0, Some(10.0)));
        assert_eq!(insertion(&tabs, 200.0, 2, true), (2, Some(150.0)));
        assert_eq!(insertion(&[], 140.0, 0, false), (0, None));
    }

    #[test]
    fn window_edges_are_a_band_at_the_sides_and_bottom() {
        let area = Rect::from_min_size(pos2(0.0, 70.0), vec2(1280.0, 600.0));
        assert_eq!(window_edge(area, pos2(3.0, 300.0)), Some(DropZone::Left));
        assert_eq!(
            window_edge(area, pos2(1277.0, 300.0)),
            Some(DropZone::Right)
        );
        assert_eq!(
            window_edge(area, pos2(600.0, 667.0)),
            Some(DropZone::Bottom)
        );
        // The corner goes to the nearer edge.
        assert_eq!(window_edge(area, pos2(2.0, 665.0)), Some(DropZone::Left));
        assert_eq!(window_edge(area, pos2(6.0, 668.0)), Some(DropZone::Bottom));
        assert_eq!(window_edge(area, pos2(600.0, 72.0)), None);
        assert_eq!(window_edge(area, pos2(30.0, 300.0)), None);
        assert_eq!(window_edge(area, pos2(-1.0, 300.0)), None);
        assert!(window_edge_rect(area, DropZone::Bottom).contains(pos2(600.0, 667.0)));
    }
}
