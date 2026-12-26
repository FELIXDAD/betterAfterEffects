//! What a drawing takes of Vello's buffers.
//!
//! Vello has room for so much in one render, whatever the machine: a drawing that needs more
//! comes out empty, and Vello says nothing of it. So this counts first, a little high rather
//! than low, what each of those buffers will hold ([`Load`]). The numbers follow Vello's
//! shaders (`vendor/vello_shaders`): `flatten` makes lines of the curves, `path_count` and
//! `path_tiling` a segment for each tile a line crosses, `tile_alloc` tiles for each path's
//! box, `binning` an entry for each bin of it, `coarse` the commands of each tile.

use std::hash::{Hash, Hasher};
use std::sync::Mutex;

use rustc_hash::FxHashMap;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::prelude::{LocationRef, NormalizedCoord, Size};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use vello::low_level::vello_encoding::{DrawTag, Encoding, PathTag, Style, Transform};

/// What Vello has room for (`BufferSizes::new` in vello_encoding 0.12): lines, segments and
/// tiles, entries of bins, words of commands, and pixels of nested layers.
const LINES: f64 = (1 << 21) as f64;
const BINS: f64 = (1 << 18) as f64;
const COMMANDS: f64 = (1 << 23) as f64;
const SPILLED: f64 = (1 << 20) as f64;
/// How full any of them may get: the count is a good guess. (Against what the GPU used, for a
/// dozen kinds of drawing: never lower, for lines up to twice, with thick strokes three times.)
const FULL: f64 = 0.85;

/// Commands every tile has from the start, how many it can use of them, and how many it gets
/// and can use when those are full.
const FIRST: [f64; 2] = [64.0, 61.0];
const MORE: [f64; 2] = [256.0, 249.0];
/// Layers in each other that a tile keeps without spilling them.
const NESTED: usize = 4;

/// Pixels the lines may be off the curve (`FLATTEN_TOL` in `flatten.wgsl`).
const TOLERANCE: f64 = 0.02;

/// How much one or more drawings take.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Load {
    pub lines: f64,
    pub crossings: f64,
    pub tiles: f64,
    pub bins: f64,
    /// Beyond those every tile has.
    pub commands: f64,
    pub spilled: f64,
}

/// A box in texels: x0, y0, x1, y1.
type Box4 = [f64; 4];

impl Load {
    pub fn plus(self, more: Self) -> Self {
        Self {
            lines: self.lines + more.lines,
            crossings: self.crossings + more.crossings,
            tiles: self.tiles + more.tiles,
            bins: self.bins + more.bins,
            commands: self.commands + more.commands,
            spilled: self.spilled + more.spilled,
        }
    }

    /// Whether one render into `width × height` texels has room for it.
    pub fn fits(&self, size: [u32; 2]) -> bool {
        #[cfg(test)]
        let full = tests::FILLED.with(std::cell::Cell::get);
        #[cfg(not(test))]
        let full = FULL;
        self.used(size) < full
    }

    /// How much of the room there is it takes, where it takes most.
    pub(crate) fn used(&self, [width, height]: [u32; 2]) -> f64 {
        let tiles = f64::from(width.div_ceil(16)) * f64::from(height.div_ceil(16));
        let commands = (COMMANDS - FIRST[0] * tiles).max(1.0);
        [
            self.lines / LINES,
            self.crossings / LINES,
            self.tiles / LINES,
            self.bins / BINS,
            self.commands / commands,
            self.spilled / SPILLED,
        ]
        .into_iter()
        .fold(0.0, f64::max)
    }

    /// What `drawing` takes; `within`: the texels it is cut to.
    pub fn of(drawing: &Encoding, within: Box4) -> Self {
        let mut count = Count {
            load: Self::default(),
            within,
            clips: Vec::new(),
            paths: Vec::new(),
        };
        count.walk(drawing);
        count.load.commands = commands(&count.paths, within);
        count.load
    }
}

/// The words of commands beyond the first ones, for `paths` (their boxes and words).
fn commands(paths: &[(Box4, f32)], within: Box4) -> f64 {
    let most: f64 = paths
        .iter()
        .map(|(_, words)| f64::from(words.max(0.0)))
        .sum();
    if most <= FIRST[1] {
        return 0.0;
    }
    // How many words each tile gets: added at a box's first tile and taken off after its
    // last, across and down.
    let [x0, y0, x1, y1] = tiles_of(within);
    let (wide, high) = ((x1 - x0).max(0) as usize, (y1 - y0).max(0) as usize);
    let mut words = vec![0_f32; (wide + 1) * (high + 1)];
    for (at, n) in paths {
        let [a0, b0, a1, b1] = tiles_of(*at);
        let across = |x: i64| (x - x0).clamp(0, wide as i64) as usize;
        let down = |y: i64| (y - y0).clamp(0, high as i64) as usize;
        let (a0, a1, b0, b1) = (across(a0), across(a1), down(b0), down(b1));
        for (a, b, n) in [(a0, b0, *n), (a1, b0, -n), (a0, b1, -n), (a1, b1, *n)] {
            words[b * (wide + 1) + a] += n;
        }
    }
    let mut more = 0.0;
    let mut above = vec![0_f32; wide + 1];
    for row in words.chunks_exact(wide + 1) {
        let mut sum = 0.0;
        for (above, n) in above.iter_mut().zip(row) {
            sum += n;
            *above += sum;
            let over = f64::from(*above) - FIRST[1];
            if over > 0.0 {
                more += MORE[0] * (over / MORE[1]).ceil();
            }
        }
    }
    more
}

/// The tiles a box touches.
fn tiles_of([x0, y0, x1, y1]: Box4) -> [i64; 4] {
    [
        (x0 / 16.0).floor() as i64,
        (y0 / 16.0).floor() as i64,
        (x1 / 16.0).ceil() as i64,
        (y1 / 16.0).ceil() as i64,
    ]
}

/// How many steps of `size` texels a box touches at most.
fn touched([x0, y0, x1, y1]: Box4, size: f64) -> f64 {
    let along = |a: f64, b: f64| (b / size).ceil() - (a / size).floor();
    (along(x0, x1) * along(y0, y1)).max(0.0)
}

fn cut(a: Box4, b: Box4) -> Box4 {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]).max(a[0].max(b[0])),
        a[3].min(b[3]).max(a[1].max(b[1])),
    ]
}

/// What is known of a transform: its numbers, how much longer it makes things at most, and how
/// much more tiles a line crosses where it turns them.
#[derive(Clone, Copy)]
struct Place {
    matrix: [f64; 4],
    at: [f64; 2],
    scale: f64,
    turned: f64,
}

impl Place {
    fn new(t: &Transform) -> Self {
        let m = t.matrix.map(f64::from);
        let [a, b, c, d] = m;
        let scale = 0.5 * ((a + d).hypot(b - c) + (a - d).hypot(b + c));
        let straight = (b == 0.0 && c == 0.0) || (a == 0.0 && d == 0.0);
        Self {
            matrix: m,
            at: t.translation.map(f64::from),
            scale,
            turned: if straight { 1.0 } else { 1.3 },
        }
    }

    /// The box around where `b` comes to.
    fn around(&self, b: Box4) -> Box4 {
        let [a, b1, c, d] = self.matrix;
        let along = |x: f64, y: f64, at: f64, from: Box4| {
            let (p, q) = (x * from[0], x * from[2]);
            let (r, s) = (y * from[1], y * from[3]);
            (at + p.min(q) + r.min(s), at + p.max(q) + r.max(s))
        };
        let (x0, x1) = along(a, c, self.at[0], b);
        let (y0, y1) = along(b1, d, self.at[1], b);
        [x0, y0, x1, y1]
    }
}

/// The outline of a path or a glyph, whatever its size: what its lines and crossings follow
/// from.
#[derive(Clone, Copy, Debug)]
struct Outline {
    /// Lines and curves.
    pieces: f64,
    /// Contours.
    contours: f64,
    /// Lines that curves take at a tolerance and a scale of 1.
    bent: f64,
    /// How far a pen goes across and down.
    long: f64,
    /// How far it turns in all (radians), for strokes.
    turns: f64,
    around: Box4,
    /// Its lines all go across or down.
    upright: bool,
}

impl Default for Outline {
    fn default() -> Self {
        let far = f64::INFINITY;
        Self {
            pieces: 0.0,
            contours: 0.0,
            bent: 0.0,
            long: 0.0,
            turns: 0.0,
            around: [far, far, -far, -far],
            upright: true,
        }
    }
}

impl Outline {
    fn reach(&mut self, p: [f64; 2]) {
        let a = &mut self.around;
        *a = [
            a[0].min(p[0]),
            a[1].min(p[1]),
            a[2].max(p[0]),
            a[3].max(p[1]),
        ];
    }

    /// A line (one more point), a curve with one handle (two) or two (three) from `from`.
    fn piece(&mut self, from: [f64; 2], to: &[[f64; 2]], turning: bool) {
        self.pieces += 1.0;
        let step = |a: [f64; 2], b: [f64; 2]| [b[0] - a[0], b[1] - a[1]];
        let mut legs = [[0.0; 2]; 3];
        let mut last = from;
        for (leg, p) in legs.iter_mut().zip(to) {
            *leg = step(last, *p);
            self.long += leg[0].abs() + leg[1].abs();
            self.reach(*p);
            last = *p;
        }
        self.upright &= to.len() == 1 && (legs[0][0] == 0.0 || legs[0][1] == 0.0);
        // Wang's formula, as Vello's own estimate has it.
        let bend = |a: [f64; 2], b: [f64; 2]| {
            let [x, y] = step(a, b);
            x * x + y * y
        };
        let most = match to.len() {
            2 => bend(legs[0], legs[1]) * 0.0625,
            3 => bend(legs[0], legs[1]).max(bend(legs[1], legs[2])) * 0.5625,
            _ => return,
        };
        self.bent += most.sqrt().sqrt();
        if turning {
            for pair in legs[..to.len()].windows(2) {
                let [(ax, ay), (bx, by)] = [(pair[0][0], pair[0][1]), (pair[1][0], pair[1][1])];
                self.turns += (ax * by - ay * bx).atan2(ax * bx + ay * by).abs();
            }
        }
    }

    /// Whether it is a rectangle that stands upright.
    fn is_box(&self) -> bool {
        self.upright && self.contours == 1.0 && self.pieces <= 4.0
    }

    /// Adds what it takes at `scale` with `stroke` (its width there, and whether its corners
    /// are round), to `load`.
    fn add(&self, load: &mut Load, scale: f64, turned: f64, stroke: Option<(f64, bool)>) {
        let fine = (1.0 / TOLERANCE).sqrt();
        let curves = self.pieces + self.bent * (scale).sqrt() * fine;
        let across = self.long * scale * turned / 16.0;
        let (lines, crossings) = match stroke {
            None => {
                let lines = curves + self.contours;
                (lines, lines + across)
            }
            Some((width, round)) => {
                let half = 0.5 * width;
                // Both sides, further out where it turns; a corner and an end at most at each
                // piece.
                let arc = if round {
                    let step = 2.0 * (1.0 - TOLERANCE / half.max(TOLERANCE)).acos().max(0.05);
                    1.0 + std::f64::consts::PI / step
                } else {
                    2.0
                };
                let corners = (self.pieces + 2.0 * self.contours) * (1.0 + arc);
                let sides = 2.0 * curves + self.turns * (half / (2.0 * TOLERANCE)).sqrt();
                let lines = sides + corners;
                (lines, lines + 2.0 * across + corners * width / 16.0)
            }
        };
        load.lines += lines;
        load.crossings += crossings;
    }
}

struct Count {
    load: Load,
    within: Box4,
    /// The boxes of the layers and clips open, and whether they are rectangles.
    clips: Vec<(Box4, bool)>,
    /// Boxes and words of commands (less than none: what the tiles inside do not take).
    paths: Vec<(Box4, f32)>,
}

impl Count {
    /// The commands of a path that covers `at`: `own` words for what it does, and its edge,
    /// which the tiles inside a rectangle do without.
    fn commands(&mut self, at: Box4, own: f32, rectangle: bool) {
        self.paths.push((at, own + 4.0));
        if rectangle {
            let [x0, y0, x1, y1] = at.map(|v| v / 16.0);
            let inside = [x0.ceil(), y0.ceil(), x1.floor(), y1.floor()].map(|v| v * 16.0);
            if inside[0] < inside[2] && inside[1] < inside[3] {
                self.paths.push((inside, -3.0));
            }
        }
    }

    /// A path that covers `at` is drawn as `tag` says.
    fn path(&mut self, at: Box4, tag: DrawTag, rectangle: bool) {
        if tag == DrawTag::END_CLIP {
            let (at, rectangle) = self.clips.pop().unwrap_or((self.within, false));
            self.load.bins += touched(at, 256.0);
            self.commands(at, 3.0, rectangle);
            return;
        }
        let open = self.clips.last().map_or(self.within, |(at, _)| *at);
        let at = match at[0] <= at[2] {
            true => cut(at, open),
            false => [open[0], open[1], open[0], open[1]],
        };
        let tiles = touched(at, 16.0);
        self.load.bins += touched(at, 256.0);
        self.load.tiles += tiles;
        let own = if tag == DrawTag::COLOR { 2.0 } else { 3.0 };
        self.commands(at, own, rectangle);
        if tag == DrawTag::BEGIN_CLIP {
            self.clips.push((at, rectangle));
            if self.clips.len() > NESTED {
                self.load.spilled += tiles * 256.0;
            }
        }
    }

    fn walk(&mut self, drawing: &Encoding) {
        let mut transforms = drawing.transforms.iter();
        let mut styles = drawing.styles.iter();
        let mut draws = drawing.draw_tags.iter().copied();
        let mut runs = drawing.resources.glyph_runs.iter().peekable();
        let mut place = Place::new(&Transform::IDENTITY);
        let mut stroke = None;
        let (mut outline, mut at, mut last) = (Outline::default(), 0, None::<[f64; 2]>);
        let mut points = [[0.0; 2]; 3];
        for (i, tag) in drawing.path_tags.iter().enumerate() {
            while let Some(run) = runs.next_if(|r| r.stream_offsets.path_tags <= i) {
                self.run(drawing, run, draws.next());
            }
            let kind = usize::from(tag.path_segment_type().0);
            if kind != 0 {
                let point = |at: &mut usize| {
                    let p = match tag.is_f32() {
                        true => [0, 1].map(|k| {
                            f64::from(f32::from_bits(
                                drawing.path_data.get(*at + k).copied().unwrap_or(0),
                            ))
                        }),
                        false => {
                            let both = drawing.path_data.get(*at).copied().unwrap_or(0);
                            [both as i16, (both >> 16) as i16].map(f64::from)
                        }
                    };
                    *at += if tag.is_f32() { 2 } else { 1 };
                    p
                };
                let from = last.unwrap_or_else(|| {
                    let first = point(&mut at);
                    outline.reach(first);
                    outline.contours += 1.0;
                    first
                });
                for p in &mut points[..kind] {
                    *p = point(&mut at);
                }
                outline.piece(from, &points[..kind], stroke.is_some());
                last = (!tag.is_subpath_end()).then_some(points[kind - 1]);
            } else if *tag == PathTag::TRANSFORM {
                if let Some(t) = transforms.next() {
                    place = Place::new(t);
                }
            } else if *tag == PathTag::STYLE {
                stroke = styles.next().and_then(stroke_of);
            } else if *tag == PathTag::PATH {
                let one = std::mem::take(&mut outline);
                last = None;
                let wide = stroke.map(|(w, round): (f64, bool)| (w * place.scale, round));
                one.add(&mut self.load, place.scale, place.turned, wide);
                self.path(
                    grown(place.around(one.around), wide),
                    draws.next().unwrap_or(DrawTag::COLOR),
                    one.is_box() && place.turned == 1.0 && wide.is_none(),
                );
            }
        }
        for run in runs {
            self.run(drawing, run, draws.next());
        }
    }

    /// A run of glyphs is one path; its outlines come from the font.
    fn run(
        &mut self,
        drawing: &Encoding,
        run: &vello::low_level::vello_encoding::GlyphRun,
        tag: Option<DrawTag>,
    ) {
        let own = run.glyph_transform.unwrap_or(Transform::IDENTITY);
        let to = Place::new(&run.transform);
        let glyph = Place::new(&own);
        let size = f64::from(run.font_size);
        let stroke = match &run.style {
            vello::peniko::Style::Fill(_) => None,
            vello::peniko::Style::Stroke(s) => {
                let round = s.join == kurbo::Join::Round
                    || [s.start_cap, s.end_cap].contains(&kurbo::Cap::Round);
                Some((s.width * to.scale, round))
            }
        };
        let coords = &drawing.resources.normalized_coords[run.normalized_coords.clone()];
        let glyphs = &drawing.resources.glyphs[run.glyphs.clone()];
        let mut around = Outline::default().around;
        let outlines = glyph_outlines(&run.font, coords, glyphs.iter().map(|g| g.id));
        for (g, outline) in glyphs.iter().zip(outlines) {
            outline.add(
                &mut self.load,
                size * glyph.scale * to.scale,
                to.turned.max(glyph.turned),
                stroke,
            );
            if outline.pieces > 0.0 {
                // The font's y goes up.
                let [x0, y0, x1, y1] = outline.around.map(|v| v * size);
                let b = Place::new(&own).around([x0, y0, x1, y1]);
                let (x, y) = (f64::from(g.x), f64::from(g.y));
                around = [
                    around[0].min(x + b[0]),
                    around[1].min(y - b[3]),
                    around[2].max(x + b[2]),
                    around[3].max(y - b[1]),
                ];
            }
        }
        self.path(
            grown(to.around(around), stroke),
            tag.unwrap_or(DrawTag::COLOR),
            false,
        );
    }
}

/// `at` with the width of a stroke around it (its corners may stick out).
fn grown(at: Box4, stroke: Option<(f64, bool)>) -> Box4 {
    let by = stroke.map_or(0.0, |(w, _)| 2.0 * w);
    [at[0] - by, at[1] - by, at[2] + by, at[3] + by]
}

/// The width of a stroke and whether its corners or ends are round; `None`: a fill.
fn stroke_of(style: &Style) -> Option<(f64, bool)> {
    if style.flags_and_miter_limit & Style::FLAGS_STYLE_BIT == 0 {
        return None;
    }
    let bits = style.flags_and_miter_limit;
    let round = bits & Style::FLAGS_JOIN_MASK == Style::FLAGS_JOIN_BITS_ROUND
        || bits & Style::FLAGS_END_CAP_MASK == Style::FLAGS_END_CAP_BITS_ROUND
        || bits & Style::FLAGS_START_CAP_MASK == Style::FLAGS_START_CAP_BITS_ROUND;
    Some((f64::from(style.line_width), round))
}

/// Glyphs looked up are kept: which font (its data's id and index), its axes, which glyph.
type Known = FxHashMap<(u64, u32, u64, u32), Outline>;
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
/// Beyond so many they start over.
const MOST_KNOWN: usize = 1 << 16;

/// The outlines of `ids` at a size of 1.
fn glyph_outlines(
    font: &vello::peniko::FontData,
    coords: &[i16],
    ids: impl Iterator<Item = u32>,
) -> Vec<Outline> {
    let axes = {
        let mut h = rustc_hash::FxHasher::default();
        coords.hash(&mut h);
        h.finish()
    };
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_default();
    if known.len() > MOST_KNOWN {
        known.clear();
    }
    let mut source = None;
    ids.map(|id| {
        let key = (font.data.id(), font.index, axes, id);
        *known.entry(key).or_insert_with(|| {
            let source = source.get_or_insert_with(|| {
                let font = FontRef::from_index(font.data.as_ref(), font.index).ok()?;
                Some(font.outline_glyphs())
            });
            let glyph = source.as_ref().and_then(|s| s.get(GlyphId::new(id)));
            let axes: Vec<_> = coords
                .iter()
                .map(|c| NormalizedCoord::from_bits(*c))
                .collect();
            let mut pen = Pen::default();
            let drawn = glyph.is_some_and(|g| {
                let how = DrawSettings::unhinted(Size::new(1.0), LocationRef::new(&axes));
                g.draw(how, &mut pen).is_ok()
            });
            if drawn {
                pen.outline
            } else {
                Outline::default()
            }
        })
    })
    .collect()
}

#[derive(Default)]
struct Pen {
    outline: Outline,
    last: [f64; 2],
}

impl Pen {
    fn piece(&mut self, to: &[[f32; 2]]) {
        let mut points = [[0.0; 2]; 3];
        for (p, to) in points.iter_mut().zip(to) {
            *p = to.map(f64::from);
        }
        self.outline.piece(self.last, &points[..to.len()], true);
        self.last = points[to.len() - 1];
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.last = [x, y].map(f64::from);
        self.outline.reach(self.last);
        self.outline.contours += 1.0;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.piece(&[[x, y]]);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.piece(&[[cx0, cy0], [x, y]]);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.piece(&[[cx0, cy0], [cx1, cy1], [x, y]]);
    }
    fn close(&mut self) {}
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use bae_gpu::wgpu;
    use kurbo::{Affine, BezPath, Circle, Rect, Stroke};
    use vello::Scene;
    use vello::peniko::{Color, Fill};

    thread_local! {
        /// [`FULL`], for tests that want a batch cut sooner or later.
        pub(crate) static FILLED: std::cell::Cell<f64> = const { std::cell::Cell::new(FULL) };
    }

    /// Twelve anchors, every other one further in.
    pub(crate) fn star(x: f64, y: f64, r: f64, turn: f64) -> BezPath {
        let at = |a: usize| {
            let t = a as f64 / 12.0 * std::f64::consts::TAU + turn;
            let r = if a % 2 == 1 { 0.62 * r } else { r };
            let (sin, cos) = t.sin_cos();
            let p = kurbo::Point::new(x + r * cos, y + r * sin);
            (p, kurbo::Vec2::new(-sin, cos) * 0.25 * r)
        };
        let mut path = BezPath::new();
        path.move_to(at(0).0);
        for a in 0..12 {
            let ((p, d), (q, e)) = (at(a), at((a + 1) % 12));
            path.curve_to(p + d, q - e, q);
        }
        path.close_path();
        path
    }

    /// Whether Vello draws `scene` into a picture of `size`, or finds no room for it: then it
    /// says nothing, and what was in the picture before is still there.
    fn is_drawn(
        renderer: &crate::render::VelloRenderer,
        gpu: &bae_gpu::GpuContext,
        scene: &Scene,
        [width, height]: [u32; 2],
    ) -> bool {
        const MARK: [u8; 4] = [1, 2, 3, 0];
        let texel = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let texture = |size| {
            gpu.device().create_texture(&wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let (picture, first) = (
            texture(wgpu::Extent3d {
                width,
                height,
                ..texel
            }),
            texture(texel),
        );
        let row = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: None,
        };
        let to = picture.as_image_copy();
        gpu.queue().write_texture(to, &MARK, row, texel);
        let view = picture.create_view(&wgpu::TextureViewDescriptor::default());
        renderer
            .render_into(gpu, scene, &view, width, height)
            .unwrap();
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        encoder.copy_texture_to_texture(picture.as_image_copy(), first.as_image_copy(), texel);
        gpu.queue().submit([encoder.finish()]);
        let read = bae_gpu::transfer::read_texture(gpu, &first).unwrap();
        read.data[..4] != MARK
    }

    type Add = Box<dyn Fn(&mut Scene, usize)>;

    /// One more of each kind of thing in a picture of `w` × `h`.
    fn kinds(w: f64, h: f64) -> Vec<(&'static str, Add)> {
        const RED: Color = Color::from_rgb8(200, 60, 20);
        let place = move |k: usize| {
            let (x, y) = (k as f64 * 0.618_034, k as f64 * 0.649_36);
            (x.fract() * w, y.fract() * h)
        };
        let fill = |s: &mut Scene, shape: &dyn Fn() -> BezPath| {
            s.fill(Fill::NonZero, Affine::IDENTITY, RED, None, &shape());
        };
        let whole = Rect::new(0.0, 0.0, w, h);
        vec![
            (
                "stars with a stroke",
                Box::new(move |s: &mut Scene, k| {
                    let (x, y) = place(k);
                    let star = star(x, y, 20.0, k as f64 * 0.1);
                    fill(s, &|| star.clone());
                    s.stroke(&Stroke::new(2.0), Affine::IDENTITY, RED, None, &star);
                }) as Add,
            ),
            (
                "large circles",
                Box::new(move |s, k| {
                    let circle = Circle::new(place(k), 300.0);
                    s.fill(Fill::NonZero, Affine::IDENTITY, RED, None, &circle);
                }),
            ),
            (
                "thick round strokes, turned and scaled",
                Box::new(move |s, k| {
                    let at =
                        Affine::translate(place(k)) * Affine::rotate(0.4) * Affine::scale(30.0);
                    let pen = Stroke::new(1.0);
                    let pen = pen
                        .with_caps(kurbo::Cap::Round)
                        .with_join(kurbo::Join::Round);
                    s.stroke(&pen, at, RED, None, &star(0.0, 0.0, 3.0, 0.3));
                }),
            ),
            (
                "lines across the picture",
                Box::new(move |s, k| {
                    let (x, y) = place(k);
                    let line = kurbo::Line::new((x, 0.0), (w - x, y));
                    s.stroke(&Stroke::new(1.0), Affine::IDENTITY, RED, None, &line);
                }),
            ),
            (
                "boxes as large as the picture",
                Box::new(move |s, _| s.fill(Fill::NonZero, Affine::IDENTITY, RED, None, &whole)),
            ),
            (
                "boxes on one spot",
                Box::new(move |s, k| {
                    let spot = Rect::new(100.0 + (k % 7) as f64, 100.0, 400.0, 400.0);
                    s.fill(Fill::NonZero, Affine::IDENTITY, RED, None, &spot);
                }),
            ),
            (
                "clips in clips",
                Box::new(move |s, k| {
                    let (x, y) = place(k);
                    for i in 0..7 {
                        let clip = Rect::new(x, y, x + 90.0 - f64::from(i), y + 90.0);
                        s.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &clip);
                    }
                    s.fill(Fill::NonZero, Affine::IDENTITY, RED, None, &whole);
                    (0..7).for_each(|_| s.pop_layer());
                }),
            ),
        ]
    }

    /// Whatever is drawn, as much of it as the count lets through comes out of Vello, in
    /// pictures of any size; and it does not stop far too soon.
    #[test]
    fn what_fits_is_drawn() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let renderer = crate::render::VelloRenderer::shared(&gpu).unwrap();
        if renderer.vello().is_none() {
            return;
        }
        for size in [[1920, 1080], [3840, 2160], [4096, 4096], [7680, 4320]] {
            let [w, h] = size;
            for (name, add) in kinds(f64::from(w), f64::from(h)) {
                // Twice as many until it is too much, then what of that fits.
                let drawing = |n: usize| {
                    let mut scene = Scene::new();
                    (0..n).for_each(|k| add(&mut scene, k));
                    let within = [0.0, 0.0, f64::from(w), f64::from(h)];
                    let fits = Load::of(scene.encoding(), within).fits(size);
                    (scene, fits)
                };
                let mut n = 1;
                while drawing(2 * n).1 {
                    n *= 2;
                }
                let step = (n / 4).max(1);
                while drawing(n + step).1 {
                    n += step;
                }
                let (scene, _) = drawing(n);
                let drawn = is_drawn(&renderer, &gpu, &scene, size);
                assert!(drawn, "{n} {name} in {w} × {h}");
                assert!(n >= 10, "only {n} {name} in {w} × {h}");
            }
        }
    }
}
