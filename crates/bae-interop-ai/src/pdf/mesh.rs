//! Shadings without an axis (§8.7.4.5.2, .5–.8): functions of the place, meshes
//! of triangles and of patches (Illustrator's gradient meshes, freeform
//! gradients). Nothing draws them as such, so each becomes a picture once.

use bae_vector::kurbo::{Affine, Point, Rect, Vec2};

use super::color::{ColorSpace, Function};
use super::content::matrix;
use super::file::PdfFile;
use super::lexer::{Dict, Obj};
use crate::native::mesh::triangle;

/// Pixels to a point.
const FINE: f64 = 2.0;
/// A picture is no larger than this either way.
const LARGEST: f64 = 4096.0;
/// The pieces a patch or a triangle is drawn in are about this many pixels long.
const PIECE: f64 = 4.0;

/// The shading as a picture (straight RGBA) with what puts it onto the board.
pub(crate) struct Drawn {
    pub size: [u32; 2],
    pub pixels: Vec<u8>,
    pub to_board: Affine,
}

struct Shading {
    space: ColorSpace,
    function: Option<Function>,
}

impl Shading {
    /// 0 to 255, opaque.
    fn color(&self, values: &[f64]) -> [f32; 4] {
        let rgb = match &self.function {
            Some(f) => self.space.to_rgb(&f.eval(values)),
            None => self.space.to_rgb(values),
        };
        let [r, g, b] = rgb.map(|v| (v * 255.0) as f32);
        [r, g, b, 255.0]
    }
}

/// A corner: where it is in the shading, and its colour's values.
type Corner = (Point, Vec<f64>);

/// `kind`: 1 or 4 to 7. `within`: the part of the board that shows.
pub(crate) fn draw(
    pdf: &PdfFile<'_>,
    obj: &Obj,
    kind: i64,
    to_board: Affine,
    within: Rect,
    warnings: &mut Vec<String>,
) -> Option<Drawn> {
    let dict = obj.as_dict()?;
    let function = pdf.dict_get(dict, b"Function");
    let shading = Shading {
        space: ColorSpace::parse(pdf, &pdf.dict_get(dict, b"ColorSpace"), warnings),
        function: match function {
            Obj::Null => None,
            f => Some(Function::parse(pdf, &f, warnings)?),
        },
    };
    if kind == 1 {
        return of_place(pdf, dict, &shading, to_board, within);
    }
    let count = match &shading.function {
        Some(_) => 1,
        None => shading.space.components(),
    };
    let data = pdf.stream_data(obj).ok()?;
    let mut bits = Bits::new(pdf, dict, data, count)?;
    let mut triangles: Vec<[Corner; 3]> = Vec::new();
    let mut patches: Vec<Patch> = Vec::new();
    match kind {
        4 => {
            while let Some((flag, corner)) = bits.flagged() {
                match (flag, triangles.last()) {
                    (1 | 2, Some([a, b, c])) => {
                        let first = if flag == 1 { b } else { a };
                        triangles.push([first.clone(), c.clone(), corner]);
                    }
                    _ => {
                        let (Some((_, b)), Some((_, c))) = (bits.flagged(), bits.flagged()) else {
                            break;
                        };
                        triangles.push([corner, b, c]);
                    }
                }
            }
        }
        5 => {
            let across = pdf.dict_get(dict, b"VerticesPerRow").as_i64();
            let across = usize::try_from(across?).ok().filter(|n| *n > 1)?;
            let all: Vec<Corner> = std::iter::from_fn(|| bits.corner()).collect();
            for (above, below) in all
                .chunks_exact(across)
                .zip(all.chunks_exact(across).skip(1))
            {
                for i in 0..across - 1 {
                    let four = [&above[i], &above[i + 1], &below[i], &below[i + 1]];
                    let [a, b, c, d] = four.map(Clone::clone);
                    triangles.push([a, b.clone(), c.clone()]);
                    triangles.push([b, c, d]);
                }
            }
        }
        6 | 7 => {
            while let Some(patch) = Patch::read(&mut bits, kind == 7, patches.last()) {
                patches.push(patch);
            }
        }
        _ => return None,
    }
    let points = triangles.iter().flatten().map(|(p, _)| *p);
    let points = points.chain(patches.iter().flat_map(|p| p.at.into_iter().flatten()));
    let area = points
        .map(|p| to_board * p)
        .map(|p| Rect::from_points(p, p))
        .reduce(|a, b| a.union(b))?;
    let mut canvas = Canvas::new(area.intersect(within))?;
    let to_pixels = canvas.from_board * to_board;
    for corners in &triangles {
        // The colours of a function do not run straight between two corners.
        let pieces = match shading.function {
            Some(_) => {
                let [a, b, c] = [0, 1, 2].map(|i| to_pixels * corners[i].0);
                let long = (b - a).hypot().max((c - b).hypot()).max((a - c).hypot());
                (long / PIECE).ceil().clamp(1.0, 64.0) as usize
            }
            None => 1,
        };
        let at = |i: usize, j: usize| {
            let (u, v) = (i as f64 / pieces as f64, j as f64 / pieces as f64);
            let [a, b, c] = corners;
            let place = to_pixels * (a.0 + (b.0 - a.0) * u + (c.0 - a.0) * v);
            let values: Vec<f64> = (a.1.iter().zip(&b.1).zip(&c.1))
                .map(|((a, b), c)| a + (b - a) * u + (c - a) * v)
                .collect();
            (place.to_vec2(), shading.color(&values))
        };
        for i in 0..pieces {
            for j in 0..pieces - i {
                let (q, r) = (at(i + 1, j), at(i, j + 1));
                canvas.triangle([&at(i, j), &q, &r]);
                if i + j + 2 <= pieces {
                    canvas.triangle([&q, &r, &at(i + 1, j + 1)]);
                }
            }
        }
    }
    patches
        .iter()
        .for_each(|p| p.draw(&shading, to_pixels, &mut canvas));
    Some(canvas.drawn())
}

/// Type 1: a colour for each place.
fn of_place(
    pdf: &PdfFile<'_>,
    dict: &Dict,
    shading: &Shading,
    to_board: Affine,
    within: Rect,
) -> Option<Drawn> {
    let domain = numbers(pdf, dict, b"Domain");
    let [x0, x1, y0, y1] = match *domain.as_slice() {
        [x0, x1, y0, y1] => [x0, x1, y0, y1],
        _ => [0.0, 1.0, 0.0, 1.0],
    };
    let own = matrix(&pdf.dict_get(dict, b"Matrix")).unwrap_or_default();
    let to_board = to_board * own;
    let area = to_board.transform_rect_bbox(Rect::new(x0, y0, x1, y1));
    let mut canvas = Canvas::new(area.intersect(within))?;
    if to_board.determinant() == 0.0 {
        return None;
    }
    let back = to_board.inverse() * canvas.from_board.inverse();
    let [w, _] = canvas.size;
    for (i, pixel) in canvas.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let p = back * Point::new((i % w) as f64 + 0.5, (i / w) as f64 + 0.5);
        if (x0..=x1).contains(&p.x) && (y0..=y1).contains(&p.y) {
            *pixel = shading.color(&[p.x, p.y]).map(|v| (v + 0.5) as u8);
        }
    }
    Some(canvas.drawn())
}

fn numbers(pdf: &PdfFile<'_>, dict: &Dict, key: &[u8]) -> Vec<f64> {
    match pdf.dict_get(dict, key) {
        Obj::Array(a) => a.iter().filter_map(|v| pdf.resolve(v).as_f64()).collect(),
        _ => Vec::new(),
    }
}

struct Canvas {
    size: [usize; 2],
    pixels: Vec<u8>,
    from_board: Affine,
}

impl Canvas {
    fn new(area: Rect) -> Option<Self> {
        if !(area.is_finite() && area.width() > 0.0 && area.height() > 0.0) {
            return None;
        }
        let fine = FINE.min(LARGEST / area.width().max(area.height()));
        let size = [area.width(), area.height()].map(|v| (v * fine).ceil().max(1.0) as usize);
        Some(Self {
            size,
            pixels: vec![0; size[0] * size[1] * 4],
            from_board: Affine::scale(fine) * Affine::translate(-area.origin().to_vec2()),
        })
    }

    fn triangle(&mut self, corners: [&(Vec2, [f32; 4]); 3]) {
        triangle(corners, &mut self.pixels, self.size);
    }

    fn drawn(self) -> Drawn {
        Drawn {
            size: self.size.map(|v| v as u32),
            pixels: self.pixels,
            to_board: self.from_board.inverse(),
        }
    }
}

/// The values of a mesh, one after the other.
struct Bits {
    data: Vec<u8>,
    at: usize,
    /// Of a flag, a coordinate, a colour's value.
    lengths: [usize; 3],
    decode: Vec<f64>,
    count: usize,
}

impl Bits {
    fn new(pdf: &PdfFile<'_>, dict: &Dict, data: Vec<u8>, count: usize) -> Option<Self> {
        let length = |key: &[u8]| pdf.dict_get(dict, key).as_i64().unwrap_or(0);
        let keys: [&[u8]; 3] = [b"BitsPerFlag", b"BitsPerCoordinate", b"BitsPerComponent"];
        let lengths = keys.map(|k| length(k).clamp(0, 32) as usize);
        let decode = numbers(pdf, dict, b"Decode");
        let enough = decode.len() >= 4 + 2 * count && lengths[1] > 0 && lengths[2] > 0;
        enough.then_some(Self {
            data,
            at: 0,
            lengths,
            decode,
            count,
        })
    }

    fn next(&mut self, kind: usize) -> Option<u64> {
        let n = self.lengths[kind];
        if self.at + n > self.data.len() * 8 {
            return None;
        }
        let bit = |at: usize| u64::from(self.data[at / 8] >> (7 - at % 8) & 1);
        let value = (self.at..self.at + n).fold(0, |v, at| v << 1 | bit(at));
        self.at += n;
        Some(value)
    }

    fn value(&mut self, kind: usize, of: usize) -> Option<f64> {
        let most = ((1u64 << self.lengths[kind]) - 1) as f64;
        let v = self.next(kind)? as f64 / most;
        let (a, b) = (self.decode[2 * of], self.decode[2 * of + 1]);
        Some(a + v * (b - a))
    }

    fn point(&mut self) -> Option<Point> {
        Some(Point::new(self.value(1, 0)?, self.value(1, 1)?))
    }

    fn color(&mut self) -> Option<Vec<f64>> {
        (0..self.count).map(|k| self.value(2, 2 + k)).collect()
    }

    fn corner(&mut self) -> Option<Corner> {
        let corner = (self.point()?, self.color()?);
        self.whole();
        Some(corner)
    }

    fn flagged(&mut self) -> Option<(u64, Corner)> {
        Some((self.next(0)? & 3, self.corner()?))
    }

    /// What comes next begins with a byte.
    fn whole(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }
}

/// A surface between four curves.
struct Patch {
    /// Its 4 × 4 control points.
    at: [[Point; 4]; 4],
    /// Of the corners (0, 0), (0, 3), (3, 3), (3, 0).
    colors: [Vec<f64>; 4],
}

/// Where the points of a patch are among its control points, as they are written.
const ORDER: [(usize, usize); 16] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (1, 3),
    (2, 3),
    (3, 3),
    (3, 2),
    (3, 1),
    (3, 0),
    (2, 0),
    (1, 0),
    (1, 1),
    (1, 2),
    (2, 2),
    (2, 1),
];

impl Patch {
    /// `inner`: with the four points in the middle.
    fn read(bits: &mut Bits, inner: bool, before: Option<&Patch>) -> Option<Self> {
        let flag = bits.next(0)? as usize & 3;
        let mut at = [[Point::ZERO; 4]; 4];
        let mut colors: [Vec<f64>; 4] = Default::default();
        let mut first = 0;
        if flag > 0 {
            // It goes on at a side of the one before.
            let before = before?;
            for (k, (i, j)) in ORDER[..4].iter().enumerate() {
                let (a, b) = ORDER[(flag * 3 + k) % 12];
                at[*i][*j] = before.at[a][b];
            }
            colors[0].clone_from(&before.colors[flag]);
            colors[1].clone_from(&before.colors[(flag + 1) % 4]);
            first = 4;
        }
        for (i, j) in &ORDER[first..if inner { 16 } else { 12 }] {
            at[*i][*j] = bits.point()?;
        }
        for color in &mut colors[first / 2..] {
            *color = bits.color()?;
        }
        bits.whole();
        if !inner {
            let p = |i: usize, j: usize| at[i][j].to_vec2();
            let middle = |i: usize, j: usize| {
                // The nearest corner, and the one across.
                let (a, b) = (if i == 1 { 0 } else { 3 }, if j == 1 { 0 } else { 3 });
                let (c, d) = (3 - a, 3 - b);
                (p(a, b) * -4.0 + (p(a, j) + p(i, b)) * 6.0 - (p(a, d) + p(c, b)) * 2.0
                    + (p(c, j) + p(i, d)) * 3.0
                    - p(c, d))
                    / 9.0
            };
            let four = [(1, 1), (1, 2), (2, 1), (2, 2)].map(|(i, j)| (i, j, middle(i, j)));
            four.into_iter()
                .for_each(|(i, j, v)| at[i][j] = v.to_point());
        }
        Some(Self { at, colors })
    }

    fn draw(&self, shading: &Shading, to_pixels: Affine, canvas: &mut Canvas) {
        let at = self.at.map(|row| row.map(|p| (to_pixels * p).to_vec2()));
        let long = |p: [Vec2; 4]| p.windows(2).map(|w| (w[1] - w[0]).hypot()).sum::<f64>();
        let most = |sides: [[Vec2; 4]; 2]| {
            let long = long(sides[0]).max(long(sides[1]));
            (long / PIECE).ceil().clamp(1.0, 256.0) as usize
        };
        let (across, down) = (
            most([at[0], at[3]]),
            most([0, 3].map(|j| std::array::from_fn(|i| at[i][j]))),
        );
        let weights = |t: f64| {
            let s = 1.0 - t;
            [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t]
        };
        let one = |i: usize, j: usize| {
            let (u, v) = (i as f64 / down as f64, j as f64 / across as f64);
            let (wu, wv) = (weights(u), weights(v));
            let mut place = Vec2::ZERO;
            for (row, wu) in at.iter().zip(wu) {
                for (p, wv) in row.iter().zip(wv) {
                    place += *p * (wu * wv);
                }
            }
            let [a, b, c, d] = &self.colors;
            let values: Vec<f64> = (0..a.len())
                .map(|k| {
                    let (first, last) = (a[k] + (b[k] - a[k]) * v, d[k] + (c[k] - d[k]) * v);
                    first + (last - first) * u
                })
                .collect();
            (place, shading.color(&values))
        };
        let mut above: Vec<_> = (0..=across).map(|j| one(0, j)).collect();
        for i in 1..=down {
            let below: Vec<_> = (0..=across).map(|j| one(i, j)).collect();
            for j in 0..across {
                canvas.triangle([&above[j], &above[j + 1], &below[j]]);
                canvas.triangle([&above[j + 1], &below[j], &below[j + 1]]);
            }
            above = below;
        }
    }
}
