//! Pattern fills: a drawing repeated side by side. Nothing in a comp repeats like that, so what
//! has one becomes an image of the pattern, cut to its shape; the application draws the piece
//! that is repeated ([`crate::Copied::fill_patterns`]).

use std::sync::Arc;

use bae_vector::PaintKind;
use kurbo::{Affine, Rect, Vec2};

use super::{Node, items, look, quoted};
use crate::doc::{AiGroup, AiImage, AiItem, AiPath, AiTile};
use bae_vector::BlendMode;

/// Pixels to a point of the images.
const FINE: f64 = 2.0;
/// Neither an image nor a piece is larger than this.
const LARGEST: f64 = 8192.0;

/// `%AI3_BeginPattern`: the piece that is repeated.
#[derive(Debug)]
pub(super) struct Pattern {
    pub name: String,
    /// Of the page it is drawn on, y down.
    pub area: Rect,
    pub drawing: Node,
}

/// `(name) px py sx sy angle reflected … [a b c d tx ty] p`.
#[derive(Clone, Debug)]
pub(super) struct Named {
    pub name: String,
    /// From where its first piece lies at the lower left corner of nothing, to the page; y down.
    pub to_page: Affine,
}

/// A pattern and where it is on the page.
#[derive(Clone, Debug)]
pub(super) struct Tiling {
    pub pattern: Arc<Pattern>,
    pub to_page: Affine,
}

impl Named {
    pub fn read(args: &str) -> Option<Self> {
        let (name, rest) = args.rsplit_once(") ")?;
        let name = quoted(&format!("{name})"))?;
        let (own, matrix) = rest.split_once('[')?;
        let [px, py, sx, sy, angle] = look::list(own)?;
        // (Nothing there is all zero, but in what a script made.)
        let matrix = Affine::new(look::list(matrix.trim_end_matches(']'))?);
        let own = Affine::translate((px, py))
            * Affine::rotate(f64::to_radians(angle))
            * Affine::scale_non_uniform(sx, sy);
        let up = Affine::scale_non_uniform(1.0, -1.0);
        let to_page = up * matrix * own * up;
        (to_page.determinant().abs() > 1e-9).then_some(Named { name, to_page })
    }
}

/// `path`, whose stroke (the first of `tilings`) or fill is a pattern: that as an image cut to
/// its shape, under what else is painted. `ground`: the colour that is under the fill.
pub(super) fn filled(
    mut path: AiPath,
    tilings: &[Option<Tiling>; 2],
    ground: Option<[f32; 4]>,
) -> AiItem {
    let mut whole = AiGroup::new(path.name.take());
    whole.opacity = std::mem::replace(&mut path.opacity, 1.0);
    whole.blend = std::mem::replace(&mut path.blend, BlendMode::Normal);
    whole.hidden = std::mem::take(&mut path.hidden);
    // From the top down: a stroke, then a fill.
    for paint in std::mem::take(&mut path.paints) {
        let tiling = match &paint.kind {
            PaintKind::Stroke(_) => &tilings[0],
            PaintKind::Fill(_) => &tilings[1],
        };
        let rule = match paint.kind {
            PaintKind::Fill(rule) => Some(rule),
            PaintKind::Stroke(_) => None,
        };
        let mut rest = path.clone();
        rest.paints.push(paint);
        let mut image = tiling
            .as_ref()
            .and_then(|t| image(t, &rest, rule.is_none(), ground.filter(|_| rule.is_some())));
        // (Without a name the object has the pattern's.)
        if let (Some(image), Some(own)) = (&mut image, &whole.name) {
            image.name = Some(own.clone());
        }
        whole.items.push(match (image, rule) {
            (None, _) => AiItem::Path(rest),
            // (A line's outline crosses itself at every corner: no shape for masks.)
            (Some(image), None) => AiItem::Image(image),
            (Some(image), Some(rule)) => {
                let mut shape = rest.subpaths;
                if rule == bae_vector::FillRule::EvenOdd {
                    crate::clip::nonzero(&mut shape);
                }
                let mut cut = AiGroup::new(whole.name.clone());
                cut.clip = Some(shape);
                cut.items.push(AiItem::Image(image));
                AiItem::Group(cut)
            }
        });
    }
    match whole.items.as_mut_slice() {
        [AiItem::Group(cut)] => {
            (cut.opacity, cut.blend, cut.hidden) = (whole.opacity, whole.blend, whole.hidden);
            whole.items.remove(0)
        }
        [AiItem::Image(image)] => {
            (image.opacity, image.blend, image.hidden) = (whole.opacity, whole.blend, whole.hidden);
            whole.items.remove(0)
        }
        _ => AiItem::Group(whole),
    }
}

/// The image behind what `path` paints, still to be drawn. `within`: only there. `ground`: the
/// colour under it, which becomes a part of it.
fn image(
    tiling: &Tiling,
    path: &AiPath,
    within: bool,
    ground: Option<[f32; 4]>,
) -> Option<AiImage> {
    let seen = super::extent(&AiItem::Path(path.clone()), true)?;
    let fine = FINE.min(LARGEST / seen.width().max(seen.height()).max(1.0));
    let size = [seen.width(), seen.height()].map(|v| (v * fine).ceil().max(1.0));
    let to_board = Affine::translate(seen.origin().to_vec2()) * Affine::scale(1.0 / fine);
    // A whole number of pixels, so that its edges meet.
    let Pattern {
        name,
        area,
        drawing,
    } = &*tiling.pattern;
    let [a, b, c, d, _, _] = tiling.to_page.as_coeffs();
    let pixels = [area.width() * a.hypot(b), area.height() * c.hypot(d)]
        .map(|v| (v * fine).round().clamp(1.0, LARGEST));
    let shrink = Affine::scale_non_uniform(pixels[0] / area.width(), pixels[1] / area.height());
    let mut drawing = drawing.clone();
    if let Some(color) = ground {
        let sheet = Node {
            kind: super::Kind::Path,
            path: Some(super::sheet(*area, color)),
            ..Node::default()
        };
        lay_under(&mut drawing, sheet);
    }
    drawing.place(shrink * Affine::translate(-area.origin().to_vec2()));
    let page = Node {
        children: vec![drawing],
        ..Node::default()
    };
    // (A pattern's own space begins at its lower left corner.)
    let from_tile =
        tiling.to_page * Affine::translate(Vec2::new(0.0, -area.height())) * shrink.inverse();
    let within = match within {
        true => {
            let mut path = Node {
                kind: super::Kind::Path,
                path: Some(path.clone()),
                ..Node::default()
            };
            path.place(to_board.inverse());
            items(&Node {
                children: vec![path],
                ..Node::default()
            })
        }
        false => Vec::new(),
    };
    let items = items(&page);
    Some(AiImage {
        name: Some(name.clone()),
        size: size.map(|v| v as u32),
        pixels: None,
        file: None,
        to_board,
        opacity: 1.0,
        blend: BlendMode::Normal,
        hidden: false,
        clips: Vec::new(),
        blends: crate::unlike::blends(&items),
        tile: Some(Arc::new(AiTile {
            size: pixels.map(|v| v as u32),
            items,
            to_image: to_board.inverse() * from_tile,
            within,
        })),
    })
}

/// Puts `sheet` below all in `node`: into the groups that are around everything, for what blends
/// in a group reaches no further.
fn lay_under(node: &mut Node, sheet: Node) {
    let around_all = matches!(node.children.as_slice(), [only] if only.kind == super::Kind::Group
        && (only.opacity, only.blend) == (1.0, BlendMode::Normal)
        && only.effects.is_empty()
        && only.mask.is_none());
    match around_all {
        true => lay_under(&mut node.children[0], sheet),
        false => node.children.insert(0, sheet),
    }
}

/// `size` pixels of `tile` side by side; both straight RGBA, 8 bits a channel.
pub(crate) fn repeated(tile: &AiTile, pixels: &[u8], size: [u32; 2]) -> Vec<u8> {
    let [w, h] = tile.size.map(|v| v as usize);
    let [wide, high] = size.map(|v| v as usize);
    let from = tile.to_image.inverse();
    let [a, b, ..] = from.as_coeffs();
    let mut out = vec![0; wide * high * 4];
    let line = |y: usize, row: &mut [u8]| {
        let mut at = from * kurbo::Point::new(0.5, y as f64 + 0.5) - Vec2::new(0.5, 0.5);
        for out in row.as_chunks_mut::<4>().0 {
            let (x, y) = (at.x.rem_euclid(w as f64), at.y.rem_euclid(h as f64));
            let (left, top) = (x as usize % w, y as usize % h);
            let (fx, fy) = (x.fract() as f32, y.fract() as f32);
            let mut sum = [0.0_f32; 4];
            for (dx, dy, part) in [
                (0, 0, (1.0 - fx) * (1.0 - fy)),
                (1, 0, fx * (1.0 - fy)),
                (0, 1, (1.0 - fx) * fy),
                (1, 1, fx * fy),
            ] {
                let i = ((top + dy) % h * w + (left + dx) % w) * 4;
                let alpha = f32::from(pixels[i + 3]) * part;
                for (sum, color) in sum.iter_mut().zip(&pixels[i..i + 3]) {
                    *sum += f32::from(*color) * alpha;
                }
                sum[3] += alpha;
            }
            if sum[3] > 0.0 {
                let [r, g, b, alpha] = sum;
                *out = [r / alpha, g / alpha, b / alpha, alpha].map(|v| (v + 0.5) as u8);
            }
            at += Vec2::new(a, b);
        }
    };
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let rows = high.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (n, part) in out.chunks_mut(rows * wide * 4).enumerate() {
            scope.spawn(move || {
                let lines = part.chunks_mut(wide * 4).enumerate();
                lines.for_each(|(y, row)| line(n * rows + y, row));
            });
        }
    });
    out
}
