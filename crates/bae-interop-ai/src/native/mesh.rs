//! Gradient meshes: patches with curved sides and a colour at each corner. Nothing in a comp is
//! painted like that, so what has one becomes an image of it, as patterns do; what cuts it is
//! around it.

use std::sync::Arc;

use bae_vector::BlendMode;
use kurbo::{Affine, CubicBez, ParamCurve as _, Point, Rect, Vec2};

use super::look::{Setup, numbers};
use crate::doc::AiImage;

/// Pixels to a point.
const FINE: f64 = 2.0;
/// An image is no larger than this either way.
const LARGEST: f64 = 4096.0;
/// The pieces a patch is drawn in are about this many pixels long.
const PIECE: f64 = 4.0;

struct Corner {
    /// Straight, 0 to 255.
    color: [f32; 4],
    at: Point,
    /// The controls of the sides to the next corner and to the one before.
    next: Point,
    before: Point,
}

/// The lines between `/Mesh X!` and `/End X!`, as an image on the page, y down.
pub(super) fn image<'t>(lines: impl Iterator<Item = &'t str>, setup: &Setup) -> Option<AiImage> {
    let mut patches: Vec<Vec<Corner>> = Vec::new();
    for line in lines {
        let line = line.strip_prefix("%_").unwrap_or(line);
        match line {
            "/Cartesian /Type X#" => {}
            _ if line.ends_with(" /P X#") => patches.push(Vec::with_capacity(4)),
            _ => {
                if line.ends_with(" /Type X#") {
                    return None;
                }
                if let Some(numbers) = line.strip_suffix("] /N X#") {
                    let corner = corner(numbers.strip_prefix('[')?, setup)?;
                    patches.last_mut()?.push(corner);
                }
            }
        }
    }
    let patches: Vec<[Corner; 4]> = patches
        .into_iter()
        .map(|p| p.try_into().ok())
        .collect::<Option<_>>()?;
    let points = patches.iter().flatten();
    let area = points
        .flat_map(|c| [c.at, c.next, c.before])
        .map(|p| Rect::from_points(p, p))
        .reduce(|a, b| a.union(b))?;
    let long = area.width().max(area.height());
    if !(area.is_finite() && area.width() > 0.0 && area.height() > 0.0) {
        return None;
    }
    let fine = FINE.min(LARGEST / long);
    let size = [area.width(), area.height()].map(|v| (v * fine).ceil().max(1.0));
    let mut out = vec![0; (size[0] * size[1]) as usize * 4];
    let from_page = Affine::scale(fine) * Affine::translate(-area.origin().to_vec2());
    for patch in &patches {
        draw(patch, from_page, &mut out, size.map(|v| v as usize));
    }
    Some(AiImage {
        name: None,
        size: size.map(|v| v as u32),
        pixels: Some(Arc::new(out)),
        file: None,
        to_board: from_page.inverse(),
        opacity: 1.0,
        blend: BlendMode::Normal,
        hidden: false,
        clips: Vec::new(),
        tile: None,
        blends: false,
    })
}

/// The colour, its opacity, `x y`, the control towards the next corner, a flag, the control
/// towards the one before, a flag.
fn corner(args: &str, setup: &Setup) -> Option<Corner> {
    let all: Vec<f64> = numbers(args).collect();
    let (color, [opacity, x, y, nx, ny, _, bx, by, _]) = all.split_last_chunk::<9>()?;
    let [r, g, b] = match *color {
        [r, g, b] => [r, g, b],
        _ => setup.inks(color)?,
    };
    // The page here goes down.
    let point = |x: &f64, y: &f64| Point::new(*x, -y);
    Some(Corner {
        color: [r, g, b, *opacity].map(|v| (v * 255.0) as f32),
        at: point(x, y),
        next: point(nx, ny),
        before: point(bx, by),
    })
}

/// Draws a patch: the surface between its four sides (Coons), the colours of its corners mixed
/// so that they do not change at the sides, across which the next patch goes on.
fn draw([a, b, c, d]: &[Corner; 4], to_image: Affine, out: &mut [u8], [w, h]: [usize; 2]) {
    let side =
        |p: &Corner, p1: Point, q1: Point, q: &Corner| to_image * CubicBez::new(p.at, p1, q1, q.at);
    // From `a` to `b` one way, from `a` to `d` the other.
    let left = side(a, a.next, b.before, b);
    let right = side(d, d.before, c.next, c);
    let top = side(a, a.before, d.next, d);
    let bottom = side(b, b.next, c.before, c);
    let long = |s: &CubicBez| (s.p1 - s.p0).hypot() + (s.p2 - s.p1).hypot() + (s.p3 - s.p2).hypot();
    let pieces = |s: f64| (s / PIECE).ceil().clamp(1.0, 256.0) as usize;
    let (across, down) = (
        pieces(long(&top).max(long(&bottom))),
        pieces(long(&left).max(long(&right))),
    );
    let ease = |t: f64| t * t * (3.0 - 2.0 * t);
    let at = |i: usize, j: usize| {
        let (u, v) = (i as f64 / across as f64, j as f64 / down as f64);
        let sides = top.eval(u).to_vec2() * (1.0 - v)
            + bottom.eval(u).to_vec2() * v
            + left.eval(v).to_vec2() * (1.0 - u)
            + right.eval(v).to_vec2() * u;
        let corners = (left.p0.to_vec2() * (1.0 - u) + right.p0.to_vec2() * u) * (1.0 - v)
            + (left.p3.to_vec2() * (1.0 - u) + right.p3.to_vec2() * u) * v;
        let (s, t) = (ease(u) as f32, ease(v) as f32);
        let color: [f32; 4] = std::array::from_fn(|k| {
            (a.color[k] * (1.0 - s) + d.color[k] * s) * (1.0 - t)
                + (b.color[k] * (1.0 - s) + c.color[k] * s) * t
        });
        (sides - corners, color)
    };
    let mut above: Vec<_> = (0..=across).map(|i| at(i, 0)).collect();
    for j in 1..=down {
        let below: Vec<_> = (0..=across).map(|i| at(i, j)).collect();
        for i in 0..across {
            let [p, q, r, s] = [&above[i], &above[i + 1], &below[i], &below[i + 1]];
            triangle([p, q, r], out, [w, h]);
            triangle([q, r, s], out, [w, h]);
        }
        above = below;
    }
}

/// Fills the pixels whose middle is in a triangle, its sides included.
pub(crate) fn triangle(corners: [&(Vec2, [f32; 4]); 3], out: &mut [u8], [w, h]: [usize; 2]) {
    let [p, q, r] = corners.map(|c| c.0);
    let double = (q - p).cross(r - p);
    if double == 0.0 || !double.is_finite() {
        return;
    }
    let ends = |v: [f64; 3], size: usize| {
        let low = v.into_iter().fold(f64::MAX, f64::min) - 0.5;
        let high = v.into_iter().fold(f64::MIN, f64::max) - 0.5;
        (low.ceil().max(0.0) as usize)..((high.floor() + 1.0).clamp(0.0, size as f64) as usize)
    };
    for y in ends([p.y, q.y, r.y], h) {
        for x in ends([p.x, q.x, r.x], w) {
            let at = Vec2::new(x as f64 + 0.5, y as f64 + 0.5);
            let of_q = (at - p).cross(r - p) / double;
            let of_r = (q - p).cross(at - p) / double;
            let of_p = 1.0 - of_q - of_r;
            if of_p < -1e-6 || of_q < -1e-6 || of_r < -1e-6 {
                continue;
            }
            let parts = [of_p, of_q, of_r].map(|v| v as f32);
            let pixel = &mut out[(y * w + x) * 4..][..4];
            for (k, value) in pixel.iter_mut().enumerate() {
                let mixed: f32 = (0..3).map(|c| corners[c].1[k] * parts[c]).sum();
                *value = (mixed + 0.5) as u8;
            }
        }
    }
}
