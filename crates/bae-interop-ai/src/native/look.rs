//! How the paths of Illustrator's own data are painted: fill and stroke, gradients,
//! transparency. The data only say what changes from one object to the next.

use bae_model::ColdSort as _;
use std::collections::HashMap;
use std::sync::Mutex;

use bae_model::BezierPath;
use bae_vector::kurbo::{Affine, Point, Vec2};
use bae_vector::{
    BlendMode, Brush, Composite, FillRule, Gradient, GradientKind, GradientStop, LineCap, LineJoin,
    Paint, PaintKind, StrokeStyle,
};

use super::palette::Said;
use super::pattern::Named;
use crate::doc::AiPath;
use crate::inks::{printed, with_black};
use crate::pdf::color::{bend, midway};
use crate::pdf::icc::Cmyk;

/// A colour in the document's own colours: gradients run straight between these.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ink {
    Rgb([f64; 3]),
    Cmyk([f64; 4]),
}

impl Ink {
    /// The line that has it paint, a fill or a `stroke`.
    pub fn line(&self, stroke: bool) -> String {
        let list = |v: &[f64]| {
            let v = v.iter().map(|v| super::write::number(*v));
            v.collect::<Vec<_>>().join(" ")
        };
        match self {
            Ink::Rgb(c) => format!("0 0 0 0 {} {}", list(c), if stroke { "XA" } else { "Xa" }),
            Ink::Cmyk(c) => format!("{} {}", list(c), if stroke { "K" } else { "k" }),
        }
    }
}

#[derive(Debug)]
pub(super) struct Stop {
    /// 0 to 1.
    pub at: f64,
    pub ink: Ink,
    pub opacity: f64,
    /// Where between this stop and the next the colour is half of each.
    pub middle: f64,
}

/// A gradient of the document's list.
#[derive(Debug, Default)]
pub(super) struct Ramp {
    pub radial: bool,
    pub stops: Vec<Stop>,
}

/// What the document says before its first layer: colours and gradients.
#[derive(Default)]
pub(super) struct Setup {
    /// A CMYK document's profile.
    profile: Option<Cmyk>,
    cmyk: bool,
    /// Whether all of it is kept at a tenth of its size.
    pub large: bool,
    ramps: HashMap<String, Option<Ramp>>,
    reading: Option<(String, Option<Ramp>)>,
}

/// How the next path is painted.
#[derive(Clone, Debug)]
pub(super) struct Look {
    /// `None`: a pattern.
    pub(super) fill: Option<Ink>,
    /// The stroke's and the fill's.
    patterns: [Option<Named>; 2],
    pub(super) stroke: Option<Ink>,
    /// The fill's and the stroke's, if they are colors with a name.
    pub(super) named: [Option<Said>; 2],
    pub(super) style: StrokeStyle,
    pub(super) even_odd: bool,
    pub opacity: f64,
    pub blend: BlendMode,
    /// A group's: what is in it blends only with that, or with nothing.
    pub isolated: bool,
    pub knockout: bool,
    pub hidden: bool,
    /// Where gradients are placed on the canvas of the document, and paths are not: the origin of
    /// the paths there.
    on_canvas: Option<Vec2>,
    /// Between `Bb` and `BB`: the fill's and (`1 Bb`) the stroke's.
    /// They hold after that, too, until a color is said again: Illustrator 30.4 fills what comes
    /// next with them.
    gradients: [Option<Placed>; 2],
    on_stroke: bool,
    /// Between `Bb` and `BB`.
    laying: bool,
}

/// A gradient on a path.
#[derive(Clone, Debug, Default)]
struct Placed {
    name: String,
    /// From the unit vector (or circle) to the page, y down.
    to_page: Option<Affine>,
    /// That is for all of it, not for what is between two of its colours.
    whole: bool,
    /// From the middle of a round one to where its first colour is, in the numbers of the page,
    /// and in those of the unit circle.
    highlight: Vec2,
    focus: Point,
}

impl Default for Look {
    fn default() -> Self {
        let black = Some(Ink::Rgb([0.0; 3]));
        Look {
            fill: black,
            patterns: [None, None],
            stroke: black,
            named: [None, None],
            style: StrokeStyle {
                width: 1.0,
                miter_limit: 10.0,
                ..StrokeStyle::default()
            },
            even_odd: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
            isolated: false,
            knockout: false,
            hidden: false,
            on_canvas: None,
            gradients: [None, None],
            on_stroke: false,
            laying: false,
        }
    }
}

pub(super) const BLENDS: [BlendMode; 16] = [
    BlendMode::Normal,
    BlendMode::Multiply,
    BlendMode::Screen,
    BlendMode::Overlay,
    BlendMode::SoftLight,
    BlendMode::HardLight,
    BlendMode::ColorDodge,
    BlendMode::ColorBurn,
    BlendMode::Darken,
    BlendMode::Lighten,
    BlendMode::Difference,
    BlendMode::Exclusion,
    BlendMode::Hue,
    BlendMode::Saturation,
    BlendMode::Color,
    BlendMode::Luminosity,
];

/// The blending mode with the number `n`.
pub(super) fn blend(n: usize) -> Option<BlendMode> {
    BLENDS.get(n).copied()
}

pub(super) fn numbers(args: &str) -> impl Iterator<Item = f64> {
    args.split(' ').filter_map(|a| a.parse().ok())
}

pub(super) fn list<const N: usize>(args: &str) -> Option<[f64; N]> {
    let mut n = numbers(args);
    let mut out = [0.0; N];
    for v in &mut out {
        *v = n.next()?;
    }
    Some(out)
}

/// `all`, or less of it: with a `tint` of 0 it is the full colour, with 1 white.
fn spot(tint: f64, all: Ink) -> Ink {
    let part = 1.0 - tint;
    match all {
        Ink::Rgb(c) => Ink::Rgb(c.map(|v| 1.0 - (1.0 - v) * part)),
        Ink::Cmyk(c) => Ink::Cmyk(c.map(|v| v * part)),
    }
}

/// The colour an operator sets, `op` being the one for fills.
pub(super) fn ink(args: &str, op: &str, cmyk: bool) -> Option<Ink> {
    match op {
        "g" => list(args).map(|[v]: [f64; 1]| {
            if cmyk {
                Ink::Cmyk([0.0, 0.0, 0.0, 1.0 - v])
            } else {
                Ink::Rgb([v; 3])
            }
        }),
        "k" => list(args).map(Ink::Cmyk),
        "Xa" => list(args).map(|[_, _, _, _, r, g, b]: [f64; 7]| Ink::Rgb([r, g, b])),
        // `… (name) tint` and, of the second, its kind (0: CMYK, 1: RGB, its CMYK first).
        "x" => {
            let (color, rest) = args.split_once('(')?;
            let tint = numbers(rest.rsplit_once(')')?.1).next()?;
            Some(spot(tint, Ink::Cmyk(list(color)?)))
        }
        // The registration colour: all inks, black without any.
        "Xs" => {
            let tint = numbers(args.rsplit_once(')')?.1).next()?;
            Some(match cmyk {
                true => spot(tint, Ink::Cmyk([1.0; 4])),
                false => spot(tint, Ink::Rgb([0.0; 3])),
            })
        }
        "Xk" | "Xx" => {
            let (color, rest) = args.split_once('(')?;
            let mut rest = numbers(rest.rsplit_once(')')?.1);
            let (tint, kind) = (rest.next()?, rest.next()?);
            match kind as i64 {
                0 => Some(spot(tint, Ink::Cmyk(list(color)?))),
                1 => {
                    let [_, _, _, _, r, g, b] = list(color)?;
                    Some(spot(tint, Ink::Rgb([r, g, b])))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// From y up to y down.
pub(super) const UP: Affine = Affine::scale_non_uniform(1.0, -1.0);

/// Where the ruler of the document begins on its canvas; `text` is up to its layers.
pub(super) fn ruler(text: &str) -> Option<Vec2> {
    let before = &text[..text.rfind(" /RulerOrigin ,")?];
    let line = before
        .rfind(['\r', '\n'])
        .map_or(before, |at| &before[at + 1..]);
    let [x, y] = list(line.trim_start_matches("%_"))?;
    Some(Vec2::new(x, y))
}

impl Look {
    /// For the drawing of a symbol or a pattern: its paths go down from an origin of their own,
    /// but its gradients, images and patterns are on the canvas, which goes up. `ruler` is where
    /// the origin is there.
    pub fn on_canvas(ruler: Option<Vec2>) -> Self {
        Look {
            on_canvas: ruler,
            ..Look::default()
        }
    }

    /// What takes a thing that is placed on the canvas from where that puts it to its paths.
    pub fn canvas_to_paths(&self) -> Affine {
        let origin = self.on_canvas.map(|o| Affine::translate((o.x, -o.y)));
        origin.map_or(Affine::IDENTITY, |origin| origin * UP)
    }

    /// Applies a line of the data. `false`: it says something this module does not know.
    pub fn line(&mut self, args: &str, op: &str, setup: &Setup) -> bool {
        let args = args.trim();
        if !self.laying {
            match op {
                "g" | "k" | "Xa" | "x" | "Xk" | "Xx" | "Xs" | "p" => self.gradients[0] = None,
                "G" | "K" | "XA" | "X" | "XK" | "XX" | "XS" | "P" => self.gradients[1] = None,
                _ => {}
            }
        }
        match op {
            "g" | "k" | "Xa" | "x" | "Xk" | "Xx" | "Xs" => {
                self.fill = ink(args, op, setup.cmyk);
                self.named[0] = Said::read(args, op);
                return self.fill.is_some();
            }
            "G" | "K" | "XA" | "X" | "XK" | "XX" | "XS" => {
                let fill = match op {
                    "XA" => "Xa",
                    "XK" | "XX" => "Xk",
                    "XS" => "Xs",
                    "G" => "g",
                    "K" => "k",
                    _ => "x",
                };
                self.stroke = ink(args, fill, setup.cmyk);
                self.named[1] = Said::read(args, if op == "XX" { "Xx" } else { fill });
                return self.stroke.is_some();
            }
            "p" => {
                (self.fill, self.patterns[1]) = (None, Named::read(args));
                self.named[0] = None;
            }
            "P" => {
                (self.stroke, self.patterns[0]) = (None, Named::read(args));
                self.named[1] = None;
            }
            "XR" => self.even_odd = args == "1",
            "Xw" => self.hidden = args == "1",
            "Xy" => {
                let mut n = numbers(args);
                let (blend, opacity) = (n.next().unwrap_or(0.0), n.next().unwrap_or(1.0));
                self.opacity = opacity;
                self.blend = *BLENDS.get(blend as usize).unwrap_or(&BlendMode::Normal);
                (self.isolated, self.knockout) = (n.next() == Some(1.0), n.next() == Some(1.0));
            }
            "J" | "j" | "w" | "M" | "d" => self.stroke_line(args, op),
            "Bb" => {
                self.laying = true;
                self.on_stroke = args == "1";
                self.gradients[usize::from(self.on_stroke)] = Some(Placed::default());
            }
            "BB" => self.laying = false,
            "Bg" | "Bm" | "Xm" | "Bh" => {
                let to_page = self.canvas_to_paths() * UP;
                let Some(placed) = &mut self.gradients[usize::from(self.on_stroke)] else {
                    return true;
                };
                match op {
                    "Bg" => {
                        let name = args.split_once('(').and_then(|(_, r)| r.rsplit_once(')'));
                        placed.name = name.map_or("", |(n, _)| n).to_owned();
                    }
                    // `x y angle length`: the last two say the same again.
                    "Bh" => {
                        let mut n = numbers(args);
                        placed.highlight = match (n.next(), n.next()) {
                            (Some(x), Some(y)) => Vec2::new(x, y),
                            _ => Vec2::ZERO,
                        };
                    }
                    // A straight one has its place in `Xm`, then each piece of it in `Bm`.
                    "Bm" if placed.whole => {}
                    _ => {
                        placed.whole = op == "Xm";
                        let own = list(args).map(Affine::new);
                        placed.to_page = own.map(|m| to_page * m);
                        let light = placed.highlight;
                        let focus = own.map(|m| m.inverse() * (m * Point::ZERO + light));
                        placed.focus = focus.filter(|p| p.is_finite()).unwrap_or_default();
                    }
                }
            }
            // The kind of points, the resolution for printing, locks, overprinting, winding, the
            // style's name, what is before and after a gradient, a brush's name.
            "As" | "Ar" | "A" | "AE" | "Ae" | "Ap" | "O" | "R" | "D" | "Xd" | "XW" | "Bc"
            | "Lb" | "Ln" | "LB" | "XP" | "X=" | "X+" | "h" | "" => {}
            _ => return false,
        }
        true
    }

    /// `0 J 0 j 1 w 10 M [6 3 ]2 d`, or some of these.
    fn stroke_line(&mut self, args: &str, op: &str) {
        let mut value = 0.0;
        let mut dashes = None;
        let mut rest = args;
        loop {
            rest = rest.trim_start();
            if let Some((inside, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
                dashes = Some(numbers(inside).collect::<Vec<_>>());
                rest = after;
                continue;
            }
            let (word, after) = rest.split_once(' ').unwrap_or((rest, ""));
            let word = if word.is_empty() { op } else { word };
            match (word, value) {
                ("J", v) => {
                    self.style.cap = match v as i64 {
                        1 => LineCap::Round,
                        2 => LineCap::Projecting,
                        _ => LineCap::Butt,
                    }
                }
                ("j", v) => {
                    self.style.join = match v as i64 {
                        1 => LineJoin::Round,
                        2 => LineJoin::Bevel,
                        _ => LineJoin::Miter,
                    }
                }
                ("w", v) => self.style.width = v,
                ("M", v) => self.style.miter_limit = v,
                ("d", v) => {
                    self.style.dashes = dashes.take().unwrap_or_default();
                    self.style.dash_offset = v;
                }
                (number, _) => value = number.parse().unwrap_or(0.0),
            }
            if rest.is_empty() {
                return;
            }
            rest = after;
        }
    }

    /// The gradient of the fill or the stroke: where it is, and its colours as the document has
    /// them. `Some(None)`: one that is not read.
    pub fn gradient<'s>(
        &self,
        stroke: bool,
        setup: &'s Setup,
    ) -> Option<Option<(Gradient, &'s Ramp)>> {
        let placed = self.gradients[usize::from(stroke)].as_ref()?;
        let ramp = setup.ramps.get(&placed.name).and_then(Option::as_ref);
        Some(setup.gradient(placed).zip(ramp))
    }

    /// Whether the stroke and the fill that `op` paints are patterns, and which.
    pub fn patterns(&self, op: &str) -> [Option<Option<&Named>>; 2] {
        let [fill, stroke] = &self.gradients;
        let plain =
            |ink: &Option<Ink>, gradient: &Option<Placed>| ink.is_none() && gradient.is_none();
        let filled = matches!(op, "f" | "F" | "b" | "B") && plain(&self.fill, fill);
        let stroked = matches!(op, "s" | "S" | "b" | "B") && plain(&self.stroke, stroke);
        [
            stroked.then_some(self.patterns[0].as_ref()),
            filled.then_some(self.patterns[1].as_ref()),
        ]
    }

    /// `subpaths` with this look, for the painting operator `op`. `None`: something in it is
    /// not known.
    pub fn paint(&self, subpaths: Vec<BezierPath>, op: &str, setup: &Setup) -> Option<AiPath> {
        let mut out = AiPath::new(subpaths);
        out.opacity = self.opacity;
        out.blend = self.blend;
        out.hidden = self.hidden;
        let paint = |kind, brush| Paint {
            kind,
            brush,
            opacity: 1.0,
            blend: BlendMode::Normal,
            composite: Composite::Below,
        };
        let brush = |ink: Option<Ink>, gradient: &Option<Placed>| match gradient {
            Some(placed) => setup.gradient(placed).map(Brush::Gradient),
            None => {
                let [r, g, b] = ink.map_or([0.5; 3], |ink| setup.rgb(ink));
                Some(Brush::Solid([r as f32, g as f32, b as f32, 1.0]))
            }
        };
        let [fill, stroke] = &self.gradients;
        if matches!(op, "s" | "S" | "b" | "B") {
            let kind = PaintKind::Stroke(self.style.clone());
            out.paints.push(paint(kind, brush(self.stroke, stroke)?));
        }
        if matches!(op, "f" | "F" | "b" | "B") {
            let kind = PaintKind::Fill(match self.even_odd {
                true => FillRule::EvenOdd,
                false => FillRule::NonZero,
            });
            out.paints.push(paint(kind, brush(self.fill, fill)?));
        }
        Some(out)
    }
}

/// Puts a gradient where `by` puts what it fills.
pub(crate) fn place_gradient(g: &mut Gradient, by: Affine) {
    let whole = by * g.transform;
    match g.kind {
        GradientKind::Linear => {
            (g.start, g.end) = Gradient {
                transform: whole,
                ..g.clone()
            }
            .linear_ends();
            g.transform = Affine::IDENTITY;
        }
        GradientKind::Radial {
            highlight_length,
            highlight_angle,
        } => {
            let to_end = g.end - g.start;
            let circle = [g.start.x, g.start.y, to_end.hypot()];
            let turn = Affine::rotate(highlight_angle.to_radians());
            let light = turn * (to_end * (highlight_length / 100.0)).to_point();
            let focus = g.start + light.to_vec2();
            let stops = std::mem::take(&mut g.stops);
            if let Some(new) = crate::pdf::content::radial(whole, circle, focus, stops) {
                *g = new;
            }
        }
    }
}

impl Setup {
    /// A line before the first layer that is no comment.
    pub fn line(&mut self, args: &str, op: &str) {
        let Some((_, ramp)) = &mut self.reading else {
            return;
        };
        match op {
            "Bd" => {
                let kind = args.rsplit_once(')').and_then(|(_, r)| numbers(r).next());
                *ramp = match kind {
                    Some(0.0) => Some(Ramp::default()),
                    Some(1.0) => Some(Ramp {
                        radial: true,
                        ..Ramp::default()
                    }),
                    _ => None,
                };
            }
            "%_BS" | "Bs" => {
                if let Some(r) = ramp {
                    match stop(args, self.cmyk) {
                        Some(s) => r.stops.push(s),
                        None => *ramp = None,
                    }
                }
            }
            _ => {}
        }
    }

    /// A comment before the first layer, without its `%`.
    pub fn comment(&mut self, line: &str) {
        if let Some(name) = line.strip_prefix("AI5_BeginGradient: (") {
            let name = name.strip_suffix(')').unwrap_or(name).to_owned();
            self.reading = Some((name, None));
        } else if line == "AI5_EndGradient" {
            if let Some((name, mut ramp)) = self.reading.take() {
                if let Some(r) = &mut ramp {
                    r.stops.cold_sort_by(|a, b| a.at.total_cmp(&b.at));
                }
                self.ramps.insert(name, ramp);
            }
        } else if line == "AI9_ColorModel: 2" {
            self.cmyk = true;
        } else if let Some(scale) = line.strip_prefix("AI24_LargeCanvasScale: ") {
            self.large = scale.trim() != "1";
        }
    }

    pub fn ramp(&self, name: &str) -> Option<&Ramp> {
        self.ramps.get(name)?.as_ref()
    }

    /// The gradients of the document's list, by name.
    pub fn take_ramps(&mut self) -> Vec<(String, Ramp)> {
        let all = std::mem::take(&mut self.ramps).into_iter();
        let mut all: Vec<_> = all.filter_map(|(name, ramp)| Some((name, ramp?))).collect();
        all.cold_sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    /// Reads a CMYK document's profile out of its data, `text`.
    pub fn read_profile(&mut self, text: &str) {
        if !self.cmyk {
            return;
        }
        let packed = text
            .find("(AI12 Document Profile Data)")
            .and_then(|end| Some(&text[text[..end].rfind("/ASCII85Decode ,")? + 16..end]));
        self.profile = packed.and_then(profile);
    }

    /// Whether the document is one of inks.
    pub fn is_cmyk(&self) -> bool {
        self.cmyk
    }

    /// By the profile of the document, if it has one, else as prints usually look.
    pub fn rgb(&self, ink: Ink) -> [f64; 3] {
        let print = |inks| match &self.profile {
            Some(profile) => profile.to_rgb(inks),
            None => printed(inks),
        };
        match ink {
            Ink::Rgb(c) => c,
            Ink::Cmyk(c) if self.cmyk => with_black(c, print),
            Ink::Cmyk(c) => print(c),
        }
    }

    /// The document's CMYK as RGB.
    pub fn cmyk(&self, inks: [f64; 4]) -> [f64; 3] {
        self.rgb(Ink::Cmyk(inks))
    }

    /// What greys of the document are made of.
    pub fn black(&self) -> Ink {
        match self.cmyk {
            true => Ink::Cmyk([0.0, 0.0, 0.0, 1.0]),
            false => Ink::Rgb([0.0; 3]),
        }
    }

    /// `ink` with that much `white`.
    pub fn tint(&self, ink: Ink, white: f64) -> [u8; 3] {
        let color = self.rgb(spot(white, ink));
        color.map(|v| (v * 255.0).round() as u8)
    }

    /// The colour of a grey or of four inks, as texts have them.
    pub fn inks(&self, inks: &[f64]) -> Option<[f64; 3]> {
        match *inks {
            [grey] => Some(self.rgb(spot(grey, self.black()))),
            [c, m, y, k] => Some(self.cmyk([c, m, y, k])),
            _ => None,
        }
    }

    pub fn cmyk8(&self, inks: [u8; 4]) -> [u8; 3] {
        let inks = inks.map(|v| f64::from(v) / 255.0);
        self.cmyk(inks).map(|v| (v * 255.0).round() as u8)
    }

    fn gradient(&self, placed: &Placed) -> Option<Gradient> {
        let ramp = self.ramps.get(&placed.name)?.as_ref()?;
        let m = placed.to_page?;
        if ramp.stops.is_empty() {
            return None;
        }
        let stops = self.stops(ramp);
        if ramp.radial {
            return crate::pdf::content::radial(m, [0.0, 0.0, 1.0], placed.focus, stops);
        }
        // Across its lines of one colour, which need not stand square on its vector.
        let [a, b, c, d, ..] = m.as_coeffs();
        let start = m * Point::ZERO;
        let speed = Vec2::new(d, -c) / (a * d - b * c);
        let end = match speed.is_finite() && speed.hypot2() > 0.0 {
            true => start + speed / speed.hypot2(),
            false => start + Vec2::new(a, b),
        };
        Some(Gradient {
            kind: GradientKind::Linear,
            start,
            end,
            stops,
            transform: Affine::IDENTITY,
        })
    }

    /// The colours of `ramp`, with more stops where they do not run straight.
    fn stops(&self, ramp: &Ramp) -> Vec<GradientStop> {
        let color = |ink: Ink, opacity: f64| {
            let [r, g, b] = self.rgb(ink);
            [r, g, b, opacity].map(|v| v as f32)
        };
        let mut out = Vec::new();
        let mut add = |at: f64, color| {
            out.push(GradientStop {
                offset: at.clamp(0.0, 1.0) as f32,
                color,
            });
        };
        for pair in ramp.stops.windows(2) {
            let [a, b] = pair else { continue };
            add(a.at, color(a.ink, a.opacity));
            if b.at <= a.at {
                continue;
            }
            let between = |t: f64| {
                let t = midway(t, a.middle);
                let mix = |a: f64, b: f64| a + (b - a) * t;
                let ink = match (a.ink, b.ink) {
                    (Ink::Rgb(a), Ink::Rgb(b)) => {
                        Ink::Rgb(std::array::from_fn(|i| mix(a[i], b[i])))
                    }
                    (Ink::Cmyk(a), Ink::Cmyk(b)) => {
                        Ink::Cmyk(std::array::from_fn(|i| mix(a[i], b[i])))
                    }
                    (a, b) => {
                        let (a, b) = (self.rgb(a), self.rgb(b));
                        Ink::Rgb(std::array::from_fn(|i| mix(a[i], b[i])))
                    }
                };
                color(ink, mix(a.opacity, b.opacity))
            };
            let mut more = Vec::new();
            if a.middle != 0.5 || matches!(a.ink, Ink::Cmyk(_)) {
                bend(&between, [0.0, 1.0], 4, &mut more);
                more.cold_sort_by(f64::total_cmp);
            }
            for t in more {
                add(a.at + (b.at - a.at) * t, between(t));
            }
        }
        if let Some(last) = ramp.stops.last() {
            add(last.at, color(last.ink, last.opacity));
        }
        // No stop is before the one that is before it. All in one place, the first colour is on
        // one side of that and the last on the other: said from the beginning on.
        for i in 1..out.len() {
            out[i].offset = out[i].offset.max(out[i - 1].offset);
        }
        if let [first, .., last] = out.as_slice()
            && last.offset - first.offset < 1e-3
            && first.offset > 0.0
        {
            let start = GradientStop {
                offset: 0.0,
                ..*first
            };
            out.insert(0, start);
        }
        out
    }
}

/// `color… kind opacity 6 midpoint position`: kind 0 grey, 1 CMYK, 2 RGB (its CMYK first).
fn stop(args: &str, cmyk: bool) -> Option<Stop> {
    let n: Option<Vec<f64>> = args.split_whitespace().map(|v| v.parse().ok()).collect();
    let n = n?;
    let (color, [kind, opacity, _, middle, at]) = n.split_last_chunk::<5>()?;
    let ink = match (*kind as i64, color) {
        (0, &[v]) if cmyk => Ink::Cmyk([0.0, 0.0, 0.0, 1.0 - v]),
        (0, &[v]) => Ink::Rgb([v; 3]),
        (1, &[c, m, y, k]) => Ink::Cmyk([c, m, y, k]),
        (2, &[_, _, _, _, r, g, b]) => Ink::Rgb([r, g, b]),
        _ => return None,
    };
    Some(Stop {
        at: at / 100.0,
        ink,
        opacity: *opacity,
        middle: middle / 100.0,
    })
}

/// The profile in `packed` (ASCII85 in comment lines). The last one is kept: every copy out of
/// a document brings its profile, half a megabyte.
fn profile(packed: &str) -> Option<Cmyk> {
    static LAST: Mutex<Option<(String, Option<Cmyk>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((known, profile)) = &*last
        && known == packed
    {
        return profile.clone();
    }
    let lines = packed.split(['\r', '\n']);
    let data: String = lines.map(|l| l.strip_prefix('%').unwrap_or(l)).collect();
    let read = || Cmyk::read(&crate::pdf::file::ascii85(data.trim().as_bytes()).ok()?);
    let profile = read();
    *last = Some((packed.to_owned(), profile.clone()));
    profile
}
