//! The gradients of a document that is written: the list it has, what is new in it, and how one
//! lies on a path.

use bae_model::gradient::GradientColors;
use bae_model::{PrimView, Value};
use bae_vector::kurbo::{self, Affine, BezPath, Point, Shape as _};
use bae_vector::{Gradient, GradientKind};

use super::look::{Ink, Ramp, Setup, Stop, UP};
use super::parts;
use super::save::plain_inks;
use super::write::number;

/// The list of a document, by name, and what comes to it.
pub(super) struct Ramps {
    known: Vec<(String, Ramp)>,
    new: usize,
}

impl Ramps {
    pub fn of(setup: &mut Setup) -> Self {
        let mut known = setup.take_ramps();
        // (Such a name cannot be written again.)
        known.retain(|(name, _)| !name.contains(char::REPLACEMENT_CHARACTER));
        Ramps {
            new: known.len(),
            known,
        }
    }

    /// The name of the one with these colors.
    pub fn name(&mut self, ramp: Ramp) -> String {
        if let Some((name, _)) = self.known.iter().find(|(_, known)| known.is_like(&ramp)) {
            return name.clone();
        }
        let mut number = self.known.len() - self.new + 1;
        let name = loop {
            let name = format!("BAI Gradient {number}");
            if !self.known.iter().any(|(known, _)| *known == name) {
                break name;
            }
            number += 1;
        };
        self.known.push((name.clone(), ramp));
        name
    }

    /// The same for a swatch that is called `name`, which it has if no other gradient does.
    pub fn called(&mut self, name: &str, ramp: Ramp) -> String {
        let mut free = name.to_owned();
        for number in 2.. {
            match self.known.iter().find(|(known, _)| *known == free) {
                Some((_, known)) if known.is_like(&ramp) => return free,
                Some(_) => free = format!("{name} {number}"),
                None => break,
            }
        }
        self.known.push((free.clone(), ramp));
        free
    }

    /// Puts what is new into the list, before what is in it.
    pub fn write(&self, data: &mut Vec<u8>) {
        let new = &self.known[self.new..];
        if new.is_empty() {
            return;
        }
        let mut lines = String::new();
        for (name, ramp) in new {
            ramp.write(name, &mut lines);
        }
        let first = parts::find(data, 0, b"%AI5_BeginGradient: ");
        let at = first.or_else(|| {
            // (Symbols, looks and swatches are painted with them: Illustrator opens no file that
            // has them later.)
            let first = |line: &[u8]| parts::find(data, 0, line);
            let painted = [first(b"%AI14_BeginSymbol"), first(b"%AI9_BeginArtStyles")];
            let palette = first(b"%AI5_BeginPalette").unwrap_or(usize::MAX);
            let painted = painted.into_iter().flatten().filter(|at| *at < palette);
            if let Some(styles) = painted.min() {
                let begin = b"%AI5_Begin_NonPrinting";
                let before = data[..styles]
                    .windows(begin.len())
                    .rposition(|w| w == begin);
                return Some(before.unwrap_or(styles));
            }
            let after = [
                &b"%AI5_BeginPalette"[..],
                b"%AI9_BeginDocumentData",
                b"%%EndSetup",
            ];
            after.iter().find_map(|line| parts::find(data, 0, line))
        });
        let Some(at) = at else { return };
        data.splice(at..at, lines.into_bytes());
        // (How many there are is said before them: `8 Bn`.)
        let before = &data[..at];
        let mut begins = before.trim_ascii_end().iter();
        let line = begins.rposition(|b| matches!(b, b'\r' | b'\n'));
        let line = line.map_or(0, |l| l + 1)..at;
        let text = std::str::from_utf8(&data[line.clone()]).unwrap_or_default();
        let count = text.trim_end().strip_suffix(" Bn");
        if let Some(count) = count.and_then(|n| n.parse::<usize>().ok()) {
            let end = &text[text.trim_end().len()..];
            let text = format!("{} Bn{end}", count + new.len());
            data.splice(line, text.into_bytes());
        }
    }
}

impl Ramp {
    /// The colors of `item` of a path.
    pub fn read(view: &PrimView<'_>, item: &str, cmyk: bool) -> Self {
        Self::of(|what| view.value(&bae_draw::look::attr(item, what)), cmyk)
    }

    /// What a drawing has for it.
    pub fn values(&self, setup: &Setup) -> Vec<(&'static str, Value)> {
        // Colours, opacities, and where between two of them it is half of each.
        let stops = &self.stops;
        let mut out = Vec::with_capacity(5);
        let clear = stops.iter().any(|s| s.opacity < 1.0);
        let even = stops.iter().all(|s| s.middle == 0.5);
        let mut list = Vec::with_capacity(stops.len() * 8);
        for s in stops {
            let [r, g, b] = setup.rgb(s.ink);
            list.extend([s.at, r, g, b]);
        }
        if clear || !even {
            stops.iter().for_each(|s| list.extend([s.at, s.opacity]));
            let between = stops.len().saturating_sub(1);
            for _ in 0..2 {
                list.extend(stops[..between].iter().map(|s| s.middle));
            }
            out.push(("opacity_stops", Value::Int(stops.len() as i64)));
        }
        out.push(("colors", Value::FloatList(list)));
        out.push(("color_stops", Value::Int(stops.len() as i64)));
        let inks = stops.iter().map(|s| match s.ink {
            Ink::Cmyk(inks) => Some(inks),
            Ink::Rgb(_) => None,
        });
        if let (Some(inks), true) = (inks.collect::<Option<Vec<_>>>(), setup.is_cmyk()) {
            out.push(("color_inks", Value::FloatList(inks.concat())));
        }
        out
    }

    /// `of`: the values of a gradient, by their names without `fill:`.
    pub fn of<'v>(of: impl Fn(&str) -> Option<&'v Value>, cmyk: bool) -> Self {
        let count = |what: &str, or: f64| {
            let count = of(what).and_then(Value::as_f64).unwrap_or(or);
            count.max(0.0) as usize
        };
        let colors = match of("colors") {
            Some(Value::FloatList(list)) => {
                let stops = count("color_stops", 2.0);
                GradientColors::parse(list, stops, count("opacity_stops", 0.0))
            }
            _ => GradientColors::default(),
        };
        let inks: Vec<[f64; 4]> = match of("color_inks") {
            Some(Value::FloatList(inks)) => inks.as_chunks::<4>().0.to_vec(),
            _ => Vec::new(),
        };
        let ink = |n: Option<usize>, rgb: [f64; 3]| match cmyk {
            true => {
                let own = n.and_then(|n| inks.get(n)).copied();
                Ink::Cmyk(own.unwrap_or_else(|| plain_inks(rgb)))
            }
            false => Ink::Rgb(rgb),
        };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let places = colors.colors.iter().map(|c| c.0);
        // (There each color has an opacity of its own.)
        let mut all: Vec<f64> = places.chain(colors.alphas.iter().map(|a| a.0)).collect();
        all.sort_by(f64::total_cmp);
        let of_both = colors.colors.len() == colors.alphas.len()
            && colors
                .colors
                .iter()
                .zip(&colors.alphas)
                .all(|(c, a)| near(c.0, a.0));
        let stops = match of_both || colors.alphas.iter().all(|a| near(a.1, 1.0)) {
            true => {
                let each = colors.colors.iter().enumerate();
                each.map(|(n, (at, rgb))| Stop {
                    at: *at,
                    ink: ink(Some(n), *rgb),
                    opacity: if of_both { colors.alphas[n].1 } else { 1.0 },
                    middle: colors.color_mids.get(n).copied().unwrap_or(0.5),
                })
                .collect()
            }
            false => {
                all.dedup_by(|a, b| near(*a, *b));
                all.iter()
                    .map(|at| {
                        let own = colors.colors.iter().position(|c| near(c.0, *at));
                        Stop {
                            at: *at,
                            ink: ink(own, colors.color_at(*at)),
                            opacity: colors.alpha_at(*at),
                            middle: 0.5,
                        }
                    })
                    .collect()
            }
        };
        let kind = of("gradient_type").and_then(Value::as_str);
        Ramp {
            radial: matches!(kind, Some("radial" | "freeform")),
            stops,
        }
    }

    fn is_like(&self, other: &Self) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-4;
        let all = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| near(*a, *b));
        let same = |a: &Stop, b: &Stop| {
            let ink = match (&a.ink, &b.ink) {
                (Ink::Rgb(a), Ink::Rgb(b)) => all(a, b),
                (Ink::Cmyk(a), Ink::Cmyk(b)) => all(a, b),
                _ => false,
            };
            ink && near(a.at, b.at) && near(a.opacity, b.opacity)
        };
        let last = self.stops.len().saturating_sub(1);
        self.radial == other.radial
            && self.stops.len() == other.stops.len()
            && self.stops.iter().zip(&other.stops).all(|(a, b)| same(a, b))
            // (After the last there is nothing more.)
            && self.stops[..last]
                .iter()
                .zip(&other.stops)
                .all(|(a, b)| near(a.middle, b.middle))
    }

    /// As one of the document's list.
    pub fn write(&self, name: &str, out: &mut String) {
        use std::fmt::Write as _;
        let (radial, count) = (u8::from(self.radial), self.stops.len());
        let _ = write!(
            out,
            "%AI5_BeginGradient: ({name})\r({name}) {radial} {count} Bd\r[\r"
        );
        // (A round one from its middle on, a straight one from its end back: in the other order
        // Illustrator puts them in other places.)
        let each: Box<dyn Iterator<Item = &Stop>> = match self.radial {
            true => Box::new(self.stops.iter()),
            false => Box::new(self.stops.iter().rev()),
        };
        for stop in each {
            let (color, kind) = match stop.ink {
                Ink::Rgb(c) => (["0 0 0 0".to_owned(), list(&c)].join(" "), 2),
                Ink::Cmyk(c) => (list(&c), 1),
            };
            let rest = [stop.middle * 100.0, stop.at * 100.0];
            let line = format!("{color} {kind} {} 6 {}", number(stop.opacity), list(&rest));
            let _ = write!(out, "{line} %_BS\r%_{line} Bs\r");
        }
        out.push_str("BD\r%AI5_EndGradient\r");
    }
}

fn list(all: &[f64]) -> String {
    all.iter().map(|v| number(*v)).collect::<Vec<_>>().join(" ")
}

/// What lays the gradient `g` with the name `name` on `on`: a path, or what its stroke covers
/// (`stroke`). `to_page`: from the numbers of both to those of the data, which go up; `to_canvas`:
/// to those of the canvas.
///
/// Illustrator says it by what it is on, as that is before a matrix: a straight one by how far that
/// reaches in its direction, a round one by how far its middle is from the right and the lower side
/// of the box around it. (What it drew comes after that, and is not looked at.)
pub(super) fn laid(
    g: &Gradient,
    name: &str,
    on: &BezPath,
    stroke: bool,
    to_page: Affine,
    to_canvas: Affine,
) -> Vec<String> {
    let mut lines = vec![if stroke { "1 Bb" } else { "Bb" }.to_owned()];
    let list = |m: Affine| m.as_coeffs().map(number).join(" ");
    match g.kind {
        GradientKind::Linear => {
            let (start, end) = g.linear_ends();
            let along = end - start;
            let level = Affine::rotate(-along.atan2());
            let area = (level * on).bounding_box();
            let long = area.width().max(1e-3);
            let from = ((level * start).x - area.x0) / long;
            // (Angles go round the other way, y up.)
            let angle = (-along.y).atan2(along.x).to_degrees();
            let [from, angle, length] = [from, angle, along.hypot() / long].map(number);
            lines.push(format!(
                "1 ({name}) {from} 0 {angle} {length} 1 0 0 1 0 0 1 Bg"
            ));
            let (start, end) = (to_page * start, to_page * end);
            let along = end - start;
            let vector = Affine::new([along.x, along.y, along.y, -along.x, start.x, start.y]);
            lines.push(format!("{} Xm", list(vector)));
            lines.push(format!("{} Bm", list(vector)));
        }
        GradientKind::Radial {
            highlight_length,
            highlight_angle,
        } => {
            let to_end = g.end - g.start;
            let radius = to_end.hypot();
            let turn = Affine::rotate(highlight_angle.to_radians());
            let light = turn * (to_end * (highlight_length / 100.0)).to_point();
            let place = |p: Point| to_page * g.transform * p;
            let light = place(g.start + light.to_vec2()) - place(g.start);
            let angle = number(light.y.atan2(light.x).to_degrees());
            let length = number(highlight_length.abs() / 100.0);
            let [x, y] = [light.x, light.y].map(number);
            lines.push(format!("{x} {y} {angle} {length} Bh"));
            let area = (g.transform.inverse() * on).bounding_box();
            let mut middle = g.start;
            let far = |p: Point| {
                let to_corner = Point::new(area.x1, area.y1) - p;
                to_corner.hypot() / std::f64::consts::SQRT_2
            };
            // (In a corner there is nothing to measure it by.)
            if far(middle) < 1e-3 {
                middle.x += 0.01;
            }
            let at = middle - area.center();
            let [x, y, size] = [
                at.x / area.width().max(1e-3),
                at.y / area.height().max(1e-3),
                radius / far(middle),
            ]
            .map(number);
            let matrix = list(to_canvas * g.transform * to_canvas.inverse());
            lines.push(format!("1 ({name}) {x} {y} 0 {size} {matrix} 1 Bg"));
            let circle = to_page
                * g.transform
                * Affine::translate(g.start.to_vec2())
                * Affine::scale(radius)
                * UP;
            lines.push(format!("{} Bm", list(circle)));
        }
    }
    lines
}

/// What a stroke of this style covers.
pub(super) fn stroked(path: &BezPath, style: &bae_vector::StrokeStyle) -> BezPath {
    let options = kurbo::StrokeOpts::default();
    kurbo::stroke(path.iter(), &style.to_kurbo(), &options, 0.01)
}
