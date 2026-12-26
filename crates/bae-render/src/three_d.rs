//! 3D layers (2.5D, AE's Classic 3D renderer): grouping the layer stack into 3D
//! groups, projective layer geometry and per-pixel-exact depth order.
//!
//! * [`segments`] splits a comp's stack into what is composited by stacking order
//!   and contiguous runs of 3D layers ("3D bins", AE-CMP-406): 2D layers and
//!   adjustment layers break a run; cameras, lights and layers without pixels do
//!   not. A 3D pre-comp is one plane of the run (AE 26.2.1 sorts it by depth
//!   with the other 3D layers) unless effects, masks or a track matte flatten it.
//! * [`Homography`] is a planar projective map (a 3D layer seen through a camera,
//!   or a 2D affine), with the clipping and bounds the render graph needs for ROI
//!   negotiation.
//! * [`draw_order`] orders the layers of one 3D group back to front for the
//!   camera (AE-CMP-404), and [`depth_order`] splits those that pass through each other
//!   along the intersection line (AE-CMP-405), BSP style: every layer is a planar quad, so
//!   the order is exact per pixel. Each [`Fragment`] is a layer drawn with up to
//!   [`MAX_CLIPS`] half-planes in its own layer space. Layers less than
//!   [`TIE_DEPTH`] apart keep the stacking order (the higher layer in front),
//!   which also moves intersection seams like AE does.

use glam::{DAffine2, DMat3, DMat4, DVec2, DVec3};

use crate::blend::MaskMode;
use crate::geom::{IRect, Rect};
use crate::input::{LayerContent, RenderLayer};

/// Part of a comp's layer stack, bottom first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    /// A layer composited by stacking order (2D layers, adjustment layers).
    Layer(usize),
    /// A 3D group: layer indices, bottom of the stack first, rendered together
    /// in depth order and composited onto the layers below.
    Group(Vec<usize>),
}

/// The drawn layers of `layers` (top first, as in [`crate::RenderComp`]) from
/// the bottom of the stack up, with contiguous 3D layers grouped (AE-CMP-406).
/// Hidden and inactive layers are left out; layers without pixels (nulls,
/// cameras, lights) neither draw nor break a group.
pub fn segments(layers: &[RenderLayer]) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut group = Vec::new();
    for index in (0..layers.len()).rev() {
        let layer = &layers[index];
        if !layer.visible || !layer.active {
            continue;
        }
        let draws = layer.adjustment || !matches!(layer.content, LayerContent::None);
        if !draws {
            continue;
        }
        if layer.matrix_3d.is_some() && !layer.adjustment && layer.layer_styles.is_none() {
            // A 3D pre-comp with effects, masks or a track matte is flattened
            // and composited on its own (AE-CMP-406); a plain one sorts with
            // the group like any 3D layer (measured in AE 26.2.1).
            let flattened = matches!(layer.content, LayerContent::Comp(_))
                && (layer.effects.iter().any(|e| e.enabled)
                    || layer.masks.iter().any(|m| m.mode != MaskMode::None)
                    || layer.track_matte.is_some());
            if !flattened {
                group.push(index);
                continue;
            }
            if !group.is_empty() {
                out.push(Segment::Group(std::mem::take(&mut group)));
            }
            out.push(Segment::Group(vec![index]));
            continue;
        }
        if !group.is_empty() {
            out.push(Segment::Group(std::mem::take(&mut group)));
        }
        out.push(Segment::Layer(index));
    }
    if !group.is_empty() {
        out.push(Segment::Group(group));
    }
    out
}

/// A planar projective map `p ↦ (X/w, Y/w)` with `(X, Y, w) = M · (p, 1)`.
///
/// For a 3D layer seen through a camera `w` is the camera depth of the point
/// ([`crate::camera::Camera::plane_homography`]); affine maps have `w ≡ 1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Homography(pub DMat3);

impl Homography {
    /// An affine map as a homography.
    pub fn from_affine(a: &DAffine2) -> Self {
        Homography(DMat3::from_cols(
            a.matrix2.x_axis.extend(0.0),
            a.matrix2.y_axis.extend(0.0),
            a.translation.extend(1.0),
        ))
    }

    /// The affine map, when this is one (last row `(0, 0, 1)` up to rounding).
    pub fn as_affine(&self) -> Option<DAffine2> {
        let r = self.0.row(2);
        let scale = r.z.abs().max(1e-300);
        if r.x.abs() / scale > 1e-12 || r.y.abs() / scale > 1e-12 || r.z.abs() < 1e-300 {
            return None;
        }
        let m = self.0 * (1.0 / r.z);
        Some(DAffine2::from_cols(
            m.x_axis.truncate(),
            m.y_axis.truncate(),
            m.z_axis.truncate(),
        ))
    }

    /// `other` applied first, then `self`.
    pub fn then_after(&self, other: &Homography) -> Homography {
        Homography(self.0 * other.0)
    }

    /// `self` applied first, then the affine `a`.
    pub fn followed_by(&self, a: &DAffine2) -> Homography {
        Homography::from_affine(a).then_after(self)
    }

    /// `a` applied first, then `self`.
    pub fn preceded_by(&self, a: &DAffine2) -> Homography {
        self.then_after(&Homography::from_affine(a))
    }

    /// The homogeneous weight of `p` (camera depth for 3D layers).
    pub fn w(&self, p: DVec2) -> f64 {
        self.0.row(2).dot(p.extend(1.0))
    }

    /// The image of `p`; `None` where `w ≤ 0` (behind the camera).
    pub fn map(&self, p: DVec2) -> Option<DVec2> {
        let v = self.0 * p.extend(1.0);
        (v.z > 0.0).then(|| v.truncate() / v.z)
    }

    /// The inverse map (`None` when degenerate).
    pub fn inverse(&self) -> Option<Homography> {
        let det = self.0.determinant();
        (det.is_finite() && det.abs() > 1e-300).then(|| Homography(self.0.inverse()))
    }

    /// Whether the map is non-degenerate (the layer is not seen edge-on).
    pub fn is_invertible(&self) -> bool {
        let m = self.0;
        // Relative to the scale of the matrix, so tiny layers still count.
        let norm = m.x_axis.length() * m.y_axis.length() * m.z_axis.length();
        let det = m.determinant();
        det.is_finite() && norm > 0.0 && det.abs() > 1e-12 * norm
    }

    /// The part of `rect` (input space) that lies at `w ≥ near` and maps into
    /// `canvas` (output space), as a convex polygon in input space (empty when
    /// nothing is visible).
    pub fn visible(&self, rect: &Rect, canvas: &Rect, near: f64) -> Vec<DVec2> {
        if rect.is_empty() || canvas.is_empty() {
            return Vec::new();
        }
        let mut poly = rect.corners().to_vec();
        let [r0, r1, r2] = [self.0.row(0), self.0.row(1), self.0.row(2)];
        // w ≥ near, then X ≥ x0·w, X ≤ x1·w, Y ≥ y0·w, Y ≤ y1·w (w > 0 there).
        let planes = [
            r2 - DVec3::new(0.0, 0.0, near),
            r0 - canvas.x0 * r2,
            canvas.x1 * r2 - r0,
            r1 - canvas.y0 * r2,
            canvas.y1 * r2 - r1,
        ];
        for plane in planes {
            poly = clip_polygon(&poly, plane);
            if poly.len() < 3 {
                return Vec::new();
            }
        }
        poly
    }

    /// Bounding box of the images of `points` (which must have `w > 0`).
    pub fn image_bounds(&self, points: &[DVec2]) -> Rect {
        let mut r = Rect::new(f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for p in points {
            if let Some(q) = self.map(*p) {
                r.x0 = r.x0.min(q.x);
                r.y0 = r.y0.min(q.y);
                r.x1 = r.x1.max(q.x);
                r.y1 = r.y1.max(q.y);
            }
        }
        if r.x0 > r.x1 { Rect::default() } else { r }
    }

    /// Lengths of the images of the input's unit x and y vectors at `p` (the
    /// local axis scales; [`crate::geom::axis_scales`] for affine maps).
    pub fn axis_scales_at(&self, p: DVec2) -> DVec2 {
        let v = self.0 * p.extend(1.0);
        if v.z.abs() < 1e-300 {
            return DVec2::splat(f64::INFINITY);
        }
        let q = v.truncate() / v.z;
        let g = self.0.row(2).truncate();
        let jx = (self.0.x_axis.truncate() - q * g.x) / v.z;
        let jy = (self.0.y_axis.truncate() - q * g.y) / v.z;
        DVec2::new(jx.length(), jy.length())
    }

    /// The largest local axis scale over `points`.
    pub fn max_scale(&self, points: &[DVec2]) -> f64 {
        points
            .iter()
            .map(|p| self.axis_scales_at(*p).max_element())
            .fold(0.0, f64::max)
    }
}

/// Bounding box of `points` (empty rect for none).
pub fn points_bounds(points: &[DVec2]) -> Rect {
    if points.is_empty() {
        return Rect::default();
    }
    let mut r = Rect::new(f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in points {
        r.x0 = r.x0.min(p.x);
        r.y0 = r.y0.min(p.y);
        r.x1 = r.x1.max(p.x);
        r.y1 = r.y1.max(p.y);
    }
    r
}

/// `poly` clipped to the half-plane `plane · (p, 1) ≥ 0` (Sutherland–Hodgman).
fn clip_polygon(poly: &[DVec2], plane: DVec3) -> Vec<DVec2> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    let d = |p: DVec2| plane.dot(p.extend(1.0));
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (da, db) = (d(a), d(b));
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            out.push(a + (b - a) * (da / (da - db)));
        }
    }
    out
}

/// Most half-planes a [`Fragment`] carries. Layers that would be cut more often
/// keep their last piece whole (sorted by its centre); this only matters for
/// many mutually intersecting layers.
pub const MAX_CLIPS: usize = 4;

/// A planar layer of a 3D group for [`depth_order`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    /// Layer space → comp space.
    pub matrix: DMat4,
    /// The layer's drawn rectangle in layer space (z = 0).
    pub rect: Rect,
}

/// One piece of a layer in drawing order.
#[derive(Clone, Debug, PartialEq)]
pub struct Fragment {
    /// Index into the plates given to [`depth_order`].
    pub item: usize,
    /// Half-planes `a·x + b·y + c ≥ 0` in the layer's space (`(a, b)` unit
    /// length, so the value is a distance in layer pixels) the piece is cut to,
    /// and in `[3]` how far (target pixels) its coverage reaches past the cut:
    /// the piece drawn first reaches one pixel under the piece drawn over it,
    /// which alone anti-aliases the cut, so a cut never leaves a see-through
    /// seam.
    pub clips: Vec<[f64; 4]>,
}

/// Distance below which a point counts as on a plane (comp pixels).
const PLANE_EPS: f64 = 1e-4;

/// Depth along the view ray (comp pixels) within which the layer higher in the
/// stack wins over another layer's plane. Measured in AE 26.2.1: the seam of a
/// layer crossing a camera-facing one at 45° sits one pixel into the lower
/// layer's half.
pub const TIE_DEPTH: f64 = 1.0;

struct Poly {
    item: usize,
    points: Vec<DVec3>,
    clips: Vec<[f64; 4]>,
}

/// A plane and what lies in it; what is on either side of it, by place in the tree.
struct Node {
    normal: DVec3,
    offset: f64,
    on: Vec<Poly>,
    front: Option<usize>,
    back: Option<usize>,
}

/// Back-to-front drawing order of `plates` (bottom of the stack first), each within its
/// `bounds` on the screen, seen from `eye` in the direction `along`: most by how far away
/// they are, and [`depth_order`] for those that overlap on the screen and in depth, which
/// alone may pass through each other. (A plane has no end: sorted by planes only, two
/// thousand cards in a row were cut into four and a half thousand pieces.)
pub fn draw_order(plates: &[Plate], bounds: &[IRect], eye: DVec3, along: DVec3) -> Vec<Fragment> {
    let whole = |item: usize| Fragment {
        item,
        clips: Vec::new(),
    };
    // All in one plane (thousands of 3D layers mostly are): the stack is their order.
    if in_one_plane(plates.iter()) {
        return (0..plates.len()).map(whole).collect();
    }
    // Where each ends and begins, away from the camera. One that begins behind another's
    // end is behind it wherever both show.
    let mut far: Vec<(f64, f64, usize)> = (plates.iter().enumerate())
        .map(|(i, p)| {
            let at = p.rect.corners().map(|c| {
                let c = p.matrix.transform_point3(c.extend(0.0));
                along.dot(c - eye)
            });
            let end = at.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let begin = at.iter().copied().fold(f64::INFINITY, f64::min);
            (end, begin, i)
        })
        .collect();
    far.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.2.cmp(&b.2)));
    let n = far.len();
    let on: Vec<IRect> = far.iter().map(|f| bounds[f.2]).collect();
    // By this order, what overlaps in depth too: the last after it that it may pass through.
    // From the first to the last of them, what is between may have to be sorted with them.
    // (Near each other, the stack decides.)
    let through =
        |i: usize, j: usize| far[j].0 >= far[i].1 - 2.0 * TIE_DEPTH && meet(&on[i], &on[j]);
    let mut last = vec![0; n];
    for i in 0..n {
        // (Those after it end nearer and nearer.)
        let end = i + far[i..].partition_point(|f| f.0 >= far[i].1 - 2.0 * TIE_DEPTH);
        last[i] = (i + 1..end)
            .rev()
            .find(|&j| meet(&on[i], &on[j]))
            .unwrap_or(0);
    }
    let mut out = Vec::with_capacity(n);
    let mut from = 0;
    while from < n {
        let (mut to, mut at) = (last[from], from);
        while at < to {
            at += 1;
            to = to.max(last[at]);
        }
        if to <= from {
            out.push(whole(far[from].2));
            from += 1;
            continue;
        }
        for together in sorted_together(&on[from..=to], |i, j| through(from + i, from + j)) {
            let mut items: Vec<usize> = together.iter().map(|i| far[from + i].2).collect();
            if let [one] = items[..] {
                out.push(whole(one));
                continue;
            }
            // Bottom of the stack first.
            items.sort_unstable();
            let some: Vec<Plate> = items.iter().map(|&i| plates[i]).collect();
            out.extend(depth_order(&some, eye).into_iter().map(|f| Fragment {
                item: items[f.item],
                ..f
            }));
        }
        from = to + 1;
    }
    out
}

fn meet(a: &IRect, b: &IRect) -> bool {
    (a.x0 < b.x1) & (b.x0 < a.x1) & (a.y0 < b.y1) & (b.y0 < a.y1)
}

/// Which of `on` have to be sorted together, in drawing order: each is behind every later
/// one it meets, and an earlier one it is `through` (the earlier one first) is behind it and
/// in front of it. These are the strongly connected components of that graph (Tarjan's,
/// without recursion).
fn sorted_together(on: &[IRect], through: impl Fn(usize, usize) -> bool) -> Vec<Vec<usize>> {
    const NEW: usize = usize::MAX;
    let n = on.len();
    // What is in front of `i`, from place `at` on: the later ones, then the earlier ones it is
    // through.
    let next = |i: usize, at: usize| {
        let later = (at..n).find(|&j| meet(&on[i], &on[j]));
        if let Some(j) = later {
            return Some((j, j + 1));
        }
        let earlier = (at.max(n) - n..i).find(|&j| through(j, i));
        earlier.map(|j| (j, n + j + 1))
    };
    let (mut index, mut low, mut open) = (vec![NEW; n], vec![0; n], vec![false; n]);
    let (mut stack, mut found, mut count) = (Vec::new(), Vec::new(), 0);
    let mut path: Vec<(usize, usize)> = Vec::new();
    for start in 0..n {
        if index[start] == NEW {
            path.push((start, start + 1));
        }
        while let Some((i, at)) = path.last_mut() {
            let i = *i;
            if index[i] == NEW {
                (index[i], low[i], open[i]) = (count, count, true);
                count += 1;
                stack.push(i);
            }
            if let Some((j, then)) = next(i, *at) {
                *at = then;
                if index[j] == NEW {
                    path.push((j, j + 1));
                } else if open[j] {
                    low[i] = low[i].min(index[j]);
                }
                continue;
            }
            path.pop();
            if let Some(&(before, _)) = path.last() {
                low[before] = low[before].min(low[i]);
            }
            if low[i] == index[i] {
                let from = (stack.iter().rposition(|&k| k == i)).expect("on the stack");
                let all = stack.split_off(from);
                all.iter().for_each(|&k| open[k] = false);
                found.push(all);
            }
        }
    }
    // The first found has nothing in front of it.
    found.reverse();
    found
}

/// Back-to-front drawing order of `plates` (bottom of the stack first) seen
/// from `eye` (comp space), with layers that pass through each other split
/// along their intersection. Degenerate plates (zero area) are left out.
pub fn depth_order(plates: &[Plate], eye: DVec3) -> Vec<Fragment> {
    let polys: Vec<Poly> = plates
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.rect.is_empty() && plane_of(p).is_some())
        .map(|(item, p)| Poly {
            item,
            points: p
                .rect
                .corners()
                .iter()
                .map(|c| p.matrix.transform_point3(c.extend(0.0)))
                .collect(),
            clips: Vec::new(),
        })
        .collect();
    if polys.len() <= 1 {
        return polys
            .into_iter()
            .map(|p| Fragment {
                item: p.item,
                clips: p.clips,
            })
            .collect();
    }
    let whole = |p: Poly| Fragment {
        item: p.item,
        clips: p.clips,
    };
    if in_one_plane(polys.iter().map(|p| &plates[p.item])) {
        return polys.into_iter().map(whole).collect();
    }
    let tree = build(polys, plates, eye);
    in_order(tree, eye).into_iter().map(whole).collect()
}

/// Whether no corner of `plates` is off the plane of the first.
fn in_one_plane<'a>(mut plates: impl Iterator<Item = &'a Plate>) -> bool {
    let Some(first) = plates.next() else {
        return true;
    };
    plane_of(first).is_some_and(|(normal, offset)| {
        plates.all(|p| {
            let corners = p
                .rect
                .corners()
                .map(|c| p.matrix.transform_point3(c.extend(0.0)));
            corners
                .iter()
                .all(|c| (normal.dot(*c) + offset).abs() <= PLANE_EPS)
        })
    })
}

/// Unit normal and offset (`n · x + d = 0`) of a plate's plane.
fn plane_of(p: &Plate) -> Option<(DVec3, f64)> {
    let x = p.matrix.x_axis.truncate();
    let y = p.matrix.y_axis.truncate();
    let n = x.cross(y);
    let len = n.length();
    if !len.is_finite() || len < 1e-12 {
        return None;
    }
    let n = n / len;
    Some((n, -n.dot(p.matrix.w_axis.truncate())))
}

/// The tree of `polys`, its root first. It is as deep as there are layers when each is in
/// front of the last: nothing here calls itself.
fn build(polys: Vec<Poly>, plates: &[Plate], eye: DVec3) -> Vec<Node> {
    let mut budget = plates.len() * 4 + 16;
    let mut tree: Vec<Node> = Vec::new();
    // What is still to be put in it, and where: in front of a node (`true`) or behind it.
    type Place = Option<(usize, bool)>;
    let mut open: Vec<(Vec<Poly>, Place)> = vec![(polys, None)];
    while let Some((polys, under)) = open.pop() {
        let mut polys = polys.into_iter();
        let Some(root) = polys.next() else { continue };
        let at = tree.len();
        match under {
            Some((node, true)) => tree[node].front = Some(at),
            Some((node, false)) => tree[node].back = Some(at),
            None => {}
        }
        let (node, front, back) = divide(root, polys, plates, eye, &mut budget);
        tree.push(node);
        // (The front comes first: it takes of the budget before the back.)
        open.push((back, Some((at, false))));
        open.push((front, Some((at, true))));
    }
    tree
}

/// The plane of `root` with what of `polys` lies in it, and what is in front of it and
/// behind it.
fn divide(
    root: Poly,
    polys: impl Iterator<Item = Poly>,
    plates: &[Plate],
    eye: DVec3,
    budget: &mut usize,
) -> (Node, Vec<Poly>, Vec<Poly>) {
    let (normal, offset) = plane_of(&plates[root.item]).expect("degenerate plates filtered");
    let root_item = root.item;
    let mut node = Node {
        normal,
        offset,
        on: vec![root],
        front: None,
        back: None,
    };
    let (mut front, mut back) = (Vec::new(), Vec::new());
    // Towards the eye: +1 or −1 (0 when the eye is on the plane).
    let towards_eye = (normal.dot(eye) + offset).signum();
    let mut d: Vec<f64> = Vec::new();
    for poly in polys {
        // Ties go to the higher layer (the larger item): another layer's points
        // within TIE_DEPTH (along the view ray) of this plane count as behind it
        // when this layer is higher, as in front of it when that layer is higher.
        let centre = poly.points.iter().sum::<DVec3>() / poly.points.len() as f64;
        let along_ray = normal.dot((centre - eye).normalize_or_zero()).abs();
        let tie = TIE_DEPTH * along_ray * towards_eye;
        let bias = match poly.item.cmp(&root_item) {
            std::cmp::Ordering::Less => -tie,
            std::cmp::Ordering::Greater => tie,
            std::cmp::Ordering::Equal => 0.0,
        };
        let offset = offset + bias;
        d.clear();
        d.extend(poly.points.iter().map(|p| normal.dot(*p) + offset));
        let pos = d.iter().any(|&v| v > PLANE_EPS);
        let neg = d.iter().any(|&v| v < -PLANE_EPS);
        match (pos, neg) {
            (false, false) => node.on.push(poly),
            (true, false) => front.push(poly),
            (false, true) => back.push(poly),
            (true, true) => {
                if poly.clips.len() >= MAX_CLIPS || *budget == 0 {
                    // Too many cuts: keep the piece whole, on its centre's side.
                    if d.iter().sum::<f64>() >= 0.0 {
                        front.push(poly);
                    } else {
                        back.push(poly);
                    }
                    continue;
                }
                *budget -= 1;
                let (f, b) = split(poly, &d, normal, offset, plates, towards_eye);
                front.extend(f);
                back.extend(b);
            }
        }
    }
    (node, front, back)
}

/// Splits `poly` (signed distances `d` to the plane) into its front and back
/// pieces, each with the plane's trace as a new half-plane in layer space. The
/// piece on the far side from the eye (`towards_eye`: the eye's side) is drawn
/// first and reaches under the cut.
fn split(
    poly: Poly,
    d: &[f64],
    normal: DVec3,
    offset: f64,
    plates: &[Plate],
    towards_eye: f64,
) -> (Option<Poly>, Option<Poly>) {
    let m = plates[poly.item].matrix;
    // The plane's trace on the layer: n · (M · (x, y, 0, 1)) + offset.
    let line = DVec3::new(
        normal.dot(m.x_axis.truncate()),
        normal.dot(m.y_axis.truncate()),
        normal.dot(m.w_axis.truncate()) + offset,
    );
    let len = line.truncate().length();
    if len < 1e-12 {
        // Parallel planes cannot straddle; keep it on its centre's side.
        let side = d.iter().sum::<f64>() >= 0.0;
        return if side {
            (Some(poly), None)
        } else {
            (None, Some(poly))
        };
    }
    let line = line / len;
    let n = poly.points.len();
    let (mut fp, mut bp) = (Vec::with_capacity(n + 1), Vec::with_capacity(n + 1));
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (poly.points[i], poly.points[j]);
        let (da, db) = (d[i], d[j]);
        if da >= 0.0 {
            fp.push(a);
        }
        if da <= 0.0 {
            bp.push(a);
        }
        if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
            let x = a + (b - a) * (da / (da - db));
            fp.push(x);
            bp.push(x);
        }
    }
    let piece = |points: Vec<DVec3>, sign: f64| {
        (points.len() >= 3).then(|| {
            let mut clips = poly.clips.clone();
            let first = sign * towards_eye < 0.0;
            clips.push(
                (line * sign)
                    .extend(if first { 1.0 } else { 0.0 })
                    .to_array(),
            );
            Poly {
                item: poly.item,
                points,
                clips,
            }
        })
    };
    (piece(fp, 1.0), piece(bp, -1.0))
}

/// What is in `tree`, the farthest from `eye` first.
fn in_order(mut tree: Vec<Node>, eye: DVec3) -> Vec<Poly> {
    enum Next {
        All(usize),
        InPlane(usize),
    }
    let mut out = Vec::new();
    let mut open = Vec::new();
    open.extend((!tree.is_empty()).then_some(Next::All(0)));
    while let Some(next) = open.pop() {
        match next {
            Next::InPlane(at) => out.append(&mut tree[at].on),
            Next::All(at) => {
                let node = &tree[at];
                // The half-space without the eye is farther away: it comes first.
                let (first, second) = match node.normal.dot(eye) + node.offset >= 0.0 {
                    true => (node.back, node.front),
                    false => (node.front, node.back),
                };
                open.extend(second.map(Next::All));
                open.push(Next::InPlane(at));
                open.extend(first.map(Next::All));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use bae_model::PrimPath;

    use super::*;
    use crate::camera::Camera;

    fn solid(name: &str) -> RenderLayer {
        RenderLayer::new(
            PrimPath::new(&format!("/comps/c/layers/{name}")).unwrap(),
            LayerContent::Solid {
                color: [1.0; 4],
                width: 10,
                height: 10,
            },
        )
    }

    fn three_d(name: &str) -> RenderLayer {
        let mut l = solid(name);
        l.matrix_3d = Some(DMat4::IDENTITY);
        l
    }

    #[test]
    fn segments_group_contiguous_3d_layers() {
        // Top first: a(3D) b(3D) null(2D, no pixels) c(2D) d(3D) e(3D, hidden) f(3D)
        let mut null = solid("null");
        null.content = LayerContent::None;
        let mut hidden = three_d("e");
        hidden.visible = false;
        let layers = vec![
            three_d("a"),
            three_d("b"),
            null,
            solid("c"),
            three_d("d"),
            hidden,
            three_d("f"),
        ];
        assert_eq!(
            segments(&layers),
            vec![
                Segment::Group(vec![6, 4]),
                Segment::Layer(3),
                Segment::Group(vec![1, 0]),
            ]
        );
        // Adjustment layers break groups even when 3D.
        let mut adj = three_d("adj");
        adj.adjustment = true;
        adj.content = LayerContent::None;
        let layers = vec![three_d("a"), adj, three_d("b")];
        assert_eq!(
            segments(&layers),
            vec![
                Segment::Group(vec![2]),
                Segment::Layer(1),
                Segment::Group(vec![0]),
            ]
        );
    }

    #[test]
    fn segments_sort_3d_precomps_with_other_layers() {
        let mut pre = three_d("pre");
        pre.content = LayerContent::Comp(std::sync::Arc::new(crate::RenderComp::new(
            PrimPath::new("/comps/inner").unwrap(),
            10,
            10,
        )));
        let layers = vec![three_d("a"), pre.clone(), three_d("b")];
        assert_eq!(segments(&layers), vec![Segment::Group(vec![2, 1, 0])]);
        // With a track matte it is flattened and composited on its own.
        let mut matted = pre;
        matted.track_matte = Some(crate::TrackMatte {
            layer: 0,
            mode: crate::TrackMatteMode::Alpha,
        });
        let layers = vec![three_d("a"), matted, three_d("b")];
        assert_eq!(
            segments(&layers),
            vec![
                Segment::Group(vec![2]),
                Segment::Group(vec![1]),
                Segment::Group(vec![0]),
            ]
        );
    }

    #[test]
    fn visible_part_clips_near_plane_and_canvas() {
        let cam = Camera::default_for(100, 100, 1.0);
        // A layer receding from z = 0 at its left edge through the camera plane.
        let m = DMat4::from_translation(DVec3::new(0.0, 0.0, 0.0))
            * DMat4::from_rotation_y(-80f64.to_radians());
        let h = Homography(cam.plane_homography(&m, DVec2::splat(100.0)));
        let rect = Rect::from_size(1000.0, 100.0);
        let canvas = Rect::from_size(100.0, 100.0);
        let poly = h.visible(&rect, &canvas, crate::camera::NEAR);
        assert!(poly.len() >= 3);
        for p in &poly {
            assert!(h.w(*p) >= crate::camera::NEAR - 1e-9);
            let q = h.map(*p).unwrap();
            assert!(q.x > -1e-6 && q.x < 100.0 + 1e-6, "{q}");
        }
        // Affine maps: just the canvas.
        let a = Homography::from_affine(&DAffine2::from_translation(DVec2::new(-50.0, 0.0)));
        let poly = a.visible(&Rect::from_size(100.0, 10.0), &canvas, 0.0);
        let b = points_bounds(&poly);
        assert!((b.x0 - 50.0).abs() < 1e-9 && (b.x1 - 100.0).abs() < 1e-9);
        assert!(a.as_affine().is_some());
        assert!(h.as_affine().is_none());
    }

    #[test]
    fn axis_scales_halve_at_double_distance() {
        let cam = Camera::default_for(100, 100, 1.0);
        let m = DMat4::from_translation(DVec3::new(0.0, 0.0, cam.zoom));
        let h = Homography(cam.plane_homography(&m, DVec2::splat(100.0)));
        let s = h.axis_scales_at(DVec2::new(30.0, 70.0));
        assert!((s - DVec2::splat(0.5)).length() < 1e-12, "{s}");
    }

    fn plate(z: f64, rot_y: f64) -> Plate {
        Plate {
            matrix: DMat4::from_translation(DVec3::new(0.0, 0.0, z))
                * DMat4::from_rotation_y(rot_y.to_radians())
                * DMat4::from_translation(DVec3::new(-50.0, -50.0, 0.0)),
            rect: Rect::from_size(100.0, 100.0),
        }
    }

    const EYE: DVec3 = DVec3::new(0.0, 0.0, -1000.0);

    #[test]
    fn parallel_layers_sort_by_depth_not_stack() {
        // Bottom-of-stack plate is nearest the camera: it must be drawn last.
        let order = depth_order(
            &[plate(-100.0, 0.0), plate(0.0, 0.0), plate(100.0, 0.0)],
            EYE,
        );
        let items: Vec<usize> = order.iter().map(|f| f.item).collect();
        assert_eq!(items, vec![2, 1, 0]);
        assert!(order.iter().all(|f| f.clips.is_empty()));
        // Seen from behind the order flips.
        let order = depth_order(
            &[plate(-100.0, 0.0), plate(0.0, 0.0)],
            DVec3::new(0.0, 0.0, 1000.0),
        );
        assert_eq!(order.iter().map(|f| f.item).collect::<Vec<_>>(), vec![0, 1]);
    }

    #[test]
    fn coplanar_layers_keep_stacking_order() {
        let order = depth_order(&[plate(0.0, 0.0), plate(0.0, 0.0), plate(0.0, 0.0)], EYE);
        assert_eq!(
            order.iter().map(|f| f.item).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
    }

    #[test]
    fn intersecting_layers_are_split() {
        // A flat plate and one turned 45° about y through the same centre.
        let plates = [plate(0.0, 0.0), plate(0.0, 45.0)];
        let order = depth_order(&plates, EYE);
        assert_eq!(order.len(), 3, "{order:?}");
        // The turned plate is cut in two near its centre line x = 50: where it
        // is less than TIE_DEPTH (in depth) behind the flat one it still wins
        // (it is the higher layer), so the cut sits √2 · TIE_DEPTH to the left.
        let cut: Vec<&Fragment> = order.iter().filter(|f| f.item == 1).collect();
        assert_eq!(cut.len(), 2);
        for f in &cut {
            let [a, b, c, _] = f.clips[0];
            assert!((b.abs()) < 1e-9 && (a.abs() - 1.0).abs() < 1e-9);
            let x = -c / a;
            assert!(
                x < 50.0 - 0.9 * TIE_DEPTH && x > 50.0 - 1.5 * TIE_DEPTH,
                "{x}"
            );
        }
        // Back half (left side, x < 50, which is pushed away from the eye)
        // first, then the flat plate, then the front half.
        let first = &order[0];
        let last = &order[2];
        assert_eq!((first.item, order[1].item, last.item), (1, 0, 1));
        let side = |f: &Fragment, x: f64| f.clips[0][0] * x + f.clips[0][2];
        assert!(side(first, 0.0) > 0.0, "{first:?}");
        assert!(side(last, 100.0) > 0.0, "{last:?}");
    }

    /// Where a ray from [`EYE`] hits `plate`: how far away, and where on it.
    fn hit(plate: &Plate, ray: DVec3) -> Option<(f64, DVec2)> {
        let back = plate.matrix.inverse();
        let (eye, ray) = (back.transform_point3(EYE), back.transform_vector3(ray));
        let away = -eye.z / ray.z;
        let at = (eye + ray * away).truncate();
        let r = &plate.rect;
        let inside = at.x > r.x0 && at.x < r.x1 && at.y > r.y0 && at.y < r.y1;
        (away.is_finite() && away > 0.0 && inside).then_some((away, at))
    }

    /// Cards in a row, each turned its own way, that never touch: none is cut, and all are
    /// drawn from the farthest to the nearest.
    #[test]
    fn layers_that_do_not_touch_are_not_cut() {
        let plates: Vec<Plate> = (0..60)
            .map(|i| plate(f64::from((i * 37) % 60) * 120.0, f64::from(i * 41)))
            .collect();
        let bounds = vec![IRect::new(0, 0, 100, 100); plates.len()];
        let order = draw_order(&plates, &bounds, EYE, DVec3::Z);
        assert_eq!(order.len(), plates.len());
        assert!(order.iter().all(|f| f.clips.is_empty()));
        let middle = |f: &Fragment| {
            plates[f.item]
                .matrix
                .transform_point3(DVec3::new(50.0, 50.0, 0.0))
                .z
        };
        assert!(order.windows(2).all(|w| middle(&w[0]) > middle(&w[1])));
    }

    /// A few cards anywhere, some through each other: along any ray they are drawn from the
    /// farthest to the nearest.
    #[test]
    fn a_ray_meets_layers_in_their_order() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut random = |from: f64, to: f64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            from + (to - from) * ((seed >> 11) as f64 / (1u64 << 53) as f64)
        };
        let (mut rays, mut cut) = (0, 0);
        for _ in 0..400 {
            let plates: Vec<Plate> = (0..5)
                .map(|_| Plate {
                    matrix: DMat4::from_translation(DVec3::new(
                        random(-150.0, 150.0),
                        random(-150.0, 150.0),
                        random(-300.0, 300.0),
                    )) * DMat4::from_rotation_y(random(-1.4, 1.4))
                        * DMat4::from_rotation_x(random(-1.4, 1.4))
                        * DMat4::from_translation(DVec3::new(-150.0, -100.0, 0.0)),
                    rect: Rect::from_size(300.0, 200.0),
                })
                .collect();
            // On a screen through the origin.
            let bounds: Vec<IRect> = (plates.iter())
                .map(|p| {
                    let on = p.rect.corners().map(|c| {
                        let v = p.matrix.transform_point3(c.extend(0.0)) - EYE;
                        v.truncate() * 1000.0 / v.z
                    });
                    let r = points_bounds(&on);
                    let [x0, y0] = [r.x0, r.y0].map(|v| v.floor() as i32);
                    IRect::new(x0, y0, r.x1.ceil() as i32, r.y1.ceil() as i32)
                })
                .collect();
            let order = draw_order(&plates, &bounds, EYE, DVec3::Z);
            cut += order.len() - plates.len();
            for _ in 0..40 {
                let ray = DVec3::new(random(-250.0, 250.0), random(-250.0, 250.0), 1000.0);
                let ray = ray.normalize();
                let mut hits: Vec<(f64, usize)> = Vec::new();
                for (item, plate) in plates.iter().enumerate() {
                    let Some((away, at)) = hit(plate, ray) else {
                        continue;
                    };
                    let shows = |f: &&Fragment| {
                        let sides = |c: &[f64; 4]| c[0] * at.x + c[1] * at.y + c[2] >= 0.0;
                        f.item == item && f.clips.iter().all(sides)
                    };
                    let drawn = order.iter().rposition(|f| shows(&f));
                    hits.push((away, drawn.expect("a piece of each shows")));
                }
                hits.sort_by(|a, b| b.0.total_cmp(&a.0));
                // (Near each other the stack decides.)
                if hits.windows(2).all(|w| w[0].0 - w[1].0 > 4.0) {
                    rays += usize::from(hits.len() > 1);
                    assert!(hits.windows(2).all(|w| w[0].1 < w[1].1), "{hits:?}");
                }
            }
        }
        assert!(rays > 2000 && cut > 100, "{rays} rays, {cut} cuts");
    }

    #[test]
    fn clip_budget_limits_fragments() {
        // Many layers fanned around the same axis all intersect each other.
        let plates: Vec<Plate> = (0..12).map(|i| plate(0.0, f64::from(i) * 15.0)).collect();
        let order = depth_order(&plates, EYE);
        assert!(order.len() <= plates.len() * 5 + 16, "{}", order.len());
        assert!(order.iter().all(|f| f.clips.len() <= MAX_CLIPS));
        // Every layer is still drawn.
        for i in 0..plates.len() {
            assert!(order.iter().any(|f| f.item == i));
        }
    }

    /// Each behind the last: the tree is as deep as there are layers, the stack is not.
    #[test]
    fn thousands_one_behind_the_other() {
        let plates: Vec<Plate> = (0..4000).map(|i| plate(f64::from(i) * 0.01, 0.0)).collect();
        let run = std::thread::Builder::new().stack_size(128 << 10);
        let order = run.spawn(move || depth_order(&plates, EYE)).unwrap();
        let order: Vec<usize> = order.join().unwrap().iter().map(|f| f.item).collect();
        // (Those within a pixel of each other are in the stack's order.)
        let near = |w: &[usize]| w[0] < w[1] || w[0] - w[1] > 90;
        assert_eq!(order.len(), 4000);
        assert!(order.windows(2).all(near), "{order:?}");
    }

    /// In one plane, turned from the camera or not, the stack is the order.
    #[test]
    fn layers_in_one_plane_keep_the_stacks_order() {
        let turned = DMat4::from_translation(DVec3::new(0.0, 0.0, 50.0))
            * DMat4::from_rotation_y(0.8)
            * DMat4::from_rotation_x(-0.4);
        let plates: Vec<Plate> = (0..50)
            .map(|i| Plate {
                matrix: turned
                    * DMat4::from_translation(DVec3::new(f64::from(i * 37 % 50), 0.0, 0.0)),
                rect: Rect::from_size(40.0, 40.0),
            })
            .collect();
        let bounds = vec![IRect::new(-100, -100, 100, 100); plates.len()];
        let order = draw_order(&plates, &bounds, EYE, DVec3::Z);
        assert!(order.iter().map(|f| f.item).eq(0..50));
        assert!(order.iter().all(|f| f.clips.is_empty()));
    }
}
