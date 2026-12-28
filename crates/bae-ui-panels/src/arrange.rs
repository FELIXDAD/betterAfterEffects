//! Where things go that are aligned or spread evenly: the same in every program that has a
//! picture to put them in.

use bae_anim::glam::DVec2;
use bae_model::ColdSort as _;

/// An edge or center of a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    HCenter,
    Right,
    Top,
    VCenter,
    Bottom,
}

impl Edge {
    pub fn of(self, b: &Bounds) -> f64 {
        match self {
            Edge::Left => b.min.x,
            Edge::HCenter => (b.min.x + b.max.x) / 2.0,
            Edge::Right => b.max.x,
            Edge::Top => b.min.y,
            Edge::VCenter => (b.min.y + b.max.y) / 2.0,
            Edge::Bottom => b.max.y,
        }
    }

    pub fn horizontal(self) -> bool {
        matches!(self, Edge::Left | Edge::HCenter | Edge::Right)
    }
}

/// How far something reaches in the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: DVec2,
    pub max: DVec2,
}

impl Bounds {
    /// Of everything together. `None`: there is nothing.
    pub fn all(of: &[Bounds]) -> Option<Self> {
        of.iter().copied().reduce(|a, b| Bounds {
            min: a.min.min(b.min),
            max: a.max.max(b.max),
        })
    }
}

fn along(horizontal: bool, d: f64) -> DVec2 {
    match horizontal {
        true => DVec2::new(d, 0.0),
        false => DVec2::new(0.0, d),
    }
}

/// How far each layer moves to align `edge` with the selection's (or the
/// comp's, `comp = Some((width, height))`) same edge.
pub fn align_offsets(layers: &[Bounds], edge: Edge, comp: Option<(f64, f64)>) -> Vec<DVec2> {
    let whole = comp.map(|(w, h)| Bounds {
        min: DVec2::ZERO,
        max: DVec2::new(w, h),
    });
    let Some(target) = whole.or_else(|| Bounds::all(layers)).map(|b| edge.of(&b)) else {
        return Vec::new();
    };
    let by = |b: &Bounds| along(edge.horizontal(), target - edge.of(b));
    layers.iter().map(by).collect()
}

/// How far each layer moves so that `edge` is evenly spaced between the
/// outermost two layers' (which stay), in the layers' order along that axis.
pub fn distribute_offsets(layers: &[Bounds], edge: Edge) -> Vec<DVec2> {
    let mut out = vec![DVec2::ZERO; layers.len()];
    if layers.len() < 3 {
        return out;
    }
    let mut order: Vec<usize> = (0..layers.len()).collect();
    order.cold_sort_by(|&a, &b| edge.of(&layers[a]).total_cmp(&edge.of(&layers[b])));
    let first = edge.of(&layers[order[0]]);
    let last = edge.of(&layers[order[order.len() - 1]]);
    let step = (last - first) / (order.len() - 1) as f64;
    for (k, &i) in order.iter().enumerate() {
        let d = first + step * k as f64 - edge.of(&layers[i]);
        out[i] = along(edge.horizontal(), d);
    }
    out
}

/// How far each layer moves so that there is as much room between each two of them. The outermost
/// two stay.
pub fn space_offsets(layers: &[Bounds], horizontal: bool) -> Vec<DVec2> {
    let mut out = vec![DVec2::ZERO; layers.len()];
    if layers.len() < 3 {
        return out;
    }
    let ends = |b: &Bounds| match horizontal {
        true => (b.min.x, b.max.x),
        false => (b.min.y, b.max.y),
    };
    let mut order: Vec<usize> = (0..layers.len()).collect();
    order.cold_sort_by(|&a, &b| ends(&layers[a]).0.total_cmp(&ends(&layers[b]).0));
    let long: f64 = layers.iter().map(|b| ends(b).1 - ends(b).0).sum();
    let first = ends(&layers[order[0]]).0;
    let last = ends(&layers[order[order.len() - 1]]).1;
    let room = (last - first - long) / (order.len() - 1) as f64;
    let mut at = first;
    for i in order {
        let (from, to) = ends(&layers[i]);
        out[i] = along(horizontal, at - from);
        at += to - from + room;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(x0: f64, y0: f64, x1: f64, y1: f64) -> Bounds {
        Bounds {
            min: DVec2::new(x0, y0),
            max: DVec2::new(x1, y1),
        }
    }

    #[test]
    fn aligns_to_the_selection_or_the_comp() {
        let layers = [b(100.0, 100.0, 200.0, 150.0), b(300.0, 50.0, 500.0, 90.0)];
        // Left to the selection: the leftmost edge.
        let d = align_offsets(&layers, Edge::Left, None);
        assert_eq!(d, [DVec2::ZERO, DVec2::new(-200.0, 0.0)]);
        // Vertical centers to the comp's center.
        let d = align_offsets(&layers, Edge::VCenter, Some((1920.0, 1080.0)));
        assert_eq!(d, [DVec2::new(0.0, 415.0), DVec2::new(0.0, 470.0)]);
        // Right to the selection: the rightmost edge.
        let d = align_offsets(&layers, Edge::Right, None);
        assert_eq!(d[0], DVec2::new(300.0, 0.0));
        assert!(align_offsets(&[], Edge::Right, None).is_empty());
    }

    #[test]
    fn distributes_between_the_outermost_layers() {
        let layers = [
            b(0.0, 0.0, 10.0, 10.0),
            b(100.0, 0.0, 120.0, 10.0),
            b(30.0, 0.0, 40.0, 10.0),
        ];
        let d = distribute_offsets(&layers, Edge::Left);
        // Lefts 0, 30, 100 → 0, 50, 100: the middle one (index 2) moves 20.
        assert_eq!(d, [DVec2::ZERO, DVec2::ZERO, DVec2::new(20.0, 0.0)]);
        // As much room on both sides of it: 120 long, 40 of that is theirs.
        let d = space_offsets(&layers, true);
        assert_eq!(d, [DVec2::ZERO, DVec2::ZERO, DVec2::new(20.0, 0.0)]);
        let wider = [layers[0], layers[1], b(30.0, 0.0, 60.0, 10.0)];
        assert_eq!(space_offsets(&wider, true)[2], DVec2::new(10.0, 0.0));
        for d in [
            distribute_offsets(&layers[..2], Edge::Left),
            space_offsets(&layers[..2], true),
        ] {
            assert_eq!(d, [DVec2::ZERO; 2]);
        }
    }
}
