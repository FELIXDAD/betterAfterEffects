//! What was only moved, turned or scaled: its lines as they are, with other places in them. All
//! else that is said of it stays, also what this module does not know, as long as that says of no
//! place.

use bae_vector::kurbo::{Affine, Point, Vec2};

use super::look::{UP, list, numbers};
use super::parts::{self, Part, PartKind};
use super::write::number;

/// What was done to an object, in the data's own coordinates: they go up.
#[derive(Clone, Copy, Debug)]
pub(super) struct Move {
    by: Affine,
    /// The same for what a matrix places: gradients, pictures, symbols.
    placed: Affine,
    /// The same on the canvas, which goes down from its corner: gradients say so where they are,
    /// between the two. `None`: it is not known where the page is there.
    canvas: Option<[Affine; 2]>,
}

/// A text by its number in the text engine's data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TextAt {
    pub story: usize,
    /// It is what a look or an effect has drawn: those are in a piece of their own.
    pub drawn: bool,
}

/// Lines that say of no place, by their last word.
const PLAIN: &[&str] = &[
    "As", "Ar", "A", "AE", "Ae", "Ap", "O", "R", "D", "Xd", "XW", "Xy", "Xw", "XR", "J", "j", "w",
    "M", "d", "g", "G", "k", "K", "Xa", "XA", "x", "X", "Xk", "XK", "Xx", "XX", "Xs", "XS", "f",
    "F", "s", "S", "b", "B", "n", "N", "*", "h", "H", "W", "u", "U", "q", "Q", "*u", "*U", "Bb",
    "BB", "XG", "XN", "XI", "XF", "XH", "XP", "X=", "X+", "X#", "X!",
];

/// The plug-ins whose data say of no place.
const PLUGINS: &[&str] = &[
    "(Adobe Path Blends)",
    "(Adobe Deform Plugin)",
    "(Adobe Planar Group)",
    "(Adobe Calligraphic Brush Tool)",
    "(Adobe ArtOnPath Brush Tool)",
    "(Adobe Scatter Brush Tool)",
];

impl Move {
    /// `by`: in the drawing, where coordinates go down. `ruler`: where the page begins on the
    /// canvas.
    pub fn new(by: Affine, ruler: Option<Vec2>) -> Self {
        let canvas = ruler.map(|r| Affine::translate(r) * by * Affine::translate(-r));
        let by = UP * by * UP;
        Move {
            by,
            placed: by,
            canvas: canvas.map(|canvas| [canvas, Affine::IDENTITY]),
        }
    }

    /// What was written as if it were on the page is in a symbol there: about an origin of its
    /// own, its paths down, its gradients, pictures and symbols on the canvas.
    pub fn into_symbol(ruler: Vec2) -> Self {
        Move {
            by: UP,
            placed: Affine::translate((-ruler.x, ruler.y)),
            canvas: Some([Affine::translate(-ruler), Affine::translate(ruler)]),
        }
    }

    /// Whether it is only somewhere else.
    fn is_only_shifted(&self) -> bool {
        let [a, b, c, d, ..] = self.placed.as_coeffs();
        [a - 1.0, b, c, d - 1.0].iter().all(|v| v.abs() < 1e-9)
    }

    /// `lines`, all of `part`, there, and the numbers of the texts in it: where these are is in another
    /// piece of the data, too. `None`: something in it is in a place in a way that is not known.
    pub fn part(&self, lines: &[u8], part: &Part) -> Option<(Vec<u8>, Vec<TextAt>)> {
        // (What an effect makes of it is another thing at another size.)
        fn is_made(part: &Part) -> bool {
            let mask = part.mask.iter().flat_map(|m| &m.parts);
            let mut inside = part.parts.iter().chain(&part.own).chain(mask);
            matches!(part.kind, PartKind::Styled | PartKind::Plugin) || inside.any(is_made)
        }
        if is_made(part) && !self.is_only_shifted() {
            return None;
        }
        self.lines(lines)
    }

    /// The same of some lines.
    pub fn lines(&self, data: &[u8]) -> Option<(Vec<u8>, Vec<TextAt>)> {
        let mut texts = Vec::new();
        let mut drawn = false;
        let mut out = Vec::with_capacity(data.len() + data.len() / 8);
        // Where the dictionaries began that are open: what a live shape says of itself goes.
        let mut open: Vec<usize> = Vec::new();
        let mut at = 0;
        while at < data.len() {
            let rest = &data[at..];
            let end = rest.iter().position(|b| matches!(b, b'\r' | b'\n'));
            let end = end.map_or(data.len(), |end| at + end);
            let mut next = (end + 1).min(data.len());
            if data[end..].starts_with(b"\r\n") {
                next = end + 2;
            }
            let line = &data[at..end];
            let from = at;
            at = next;
            // Pixels and packed data are any bytes at all.
            let plain = line.strip_prefix(b"%_").unwrap_or(line);
            let long = plain.strip_prefix(b"%%BeginData: ");
            let skips = [
                (long.is_some(), b"%%EndData".as_slice()),
                (line.ends_with(b"/ASCII85Decode ,"), b"~>".as_slice()),
            ];
            if let Some((_, until)) = skips.into_iter().find(|(is, _)| *is) {
                if until == b"~>" && !self.is_only_shifted() {
                    return None;
                }
                let long = std::str::from_utf8(long.unwrap_or(b"0"));
                let long: usize = long.ok()?.trim().parse().ok()?;
                at = parts::find(data, next + long.saturating_sub(2), until)?;
                out.extend_from_slice(&data[from..at]);
                continue;
            }
            // (A byte a character: names can be in any encoding.)
            let text: String = line.iter().map(|b| char::from(*b)).collect();
            let bare = text.strip_prefix("%_").unwrap_or(&text);
            if let Some(is) = bare.strip_suffix(" /FreeUndo ,") {
                drawn = is.trim() == "1";
            }
            if let Some(text) = bare.strip_suffix(" /StoryIndex ,") {
                let story = text.trim().parse().ok()?;
                texts.push(TextAt { story, drawn });
            }
            match parts::entered(bare.as_bytes()) {
                1 => open.push(out.len()),
                -1 => {
                    let begun = open.pop();
                    if let Some(begun) = begun.filter(|_| bare.contains("ai::LiveShape")) {
                        out.truncate(begun);
                        continue;
                    }
                }
                _ if bare.contains("ai::LiveShape") => continue,
                _ => {}
            }
            // (What a number is called is in the next line.)
            let is_matrix = bare.ends_with(" /RealMatrix");
            let next_is =
                |what: &[u8]| data[next..].windows(what.len()).take(80).any(|w| w == what);
            let moved = match is_matrix && next_is(b"(CAIGradientTformMatrix)") {
                true => Some(self.on_canvas(bare.strip_suffix(" /RealMatrix")?)? + " /RealMatrix"),
                false => self.line(bare)?,
            };
            match moved {
                Some(moved) => {
                    let comment = if bare.len() < text.len() { "%_" } else { "" };
                    let moved = comment.chars().chain(moved.chars());
                    // (Each is of the line, or of a number.)
                    out.extend(moved.map(|c| c as u8));
                }
                None => out.extend_from_slice(line),
            }
            out.extend_from_slice(&data[end..next]);
        }
        Some((out, texts))
    }

    /// A line of the data there. `Some(None)`: it stays as it is; `None`: that is not known.
    #[allow(clippy::option_option)]
    fn line(&self, line: &str) -> Option<Option<String>> {
        let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
        let moved = match op {
            "m" | "L" | "l" => self.points(args, 1)?,
            "V" | "v" | "Y" | "y" => self.points(args, 2)?,
            "C" | "c" => self.points(args, 3)?,
            // Where a gradient is: Illustrator goes by the first; the others are the same for who
            // only draws it, whole and in pieces.
            "Bg" => self.gradient(args)?,
            "Xm" | "Bm" | "Bc" => self.matrix(args)?,
            // Its light: `x y angle length`, a way from its middle.
            "Bh" => {
                let [x, y, ..] = list::<4>(args)?;
                let [a, b, c, d, ..] = self.placed.as_coeffs();
                let way = Vec2::new(a * x + c * y, b * x + d * y);
                let angle = way.atan2().to_degrees();
                let all = [way.x, way.y, angle, way.hypot()];
                all.map(number).join(" ")
            }
            "/RTransformMatrix" => self.matrix(args)?,
            // Pictures and patterns: `[a b c d x y] width height …`.
            "Xh" | "p" | "P" => self.bracket(args)?,
            _ if line.starts_with("[ ") => return Some(Some(self.bracket(line)?)),
            // A corner of a mesh: its color, then three points, the last two with a flag.
            "X#" if args.ends_with("] /N") => self.corner(args)?,
            _ => return stays(line, op).then_some(None),
        };
        Some(Some(match op {
            "X#" => format!("[{moved}] /N X#"),
            _ => format!("{moved} {op}"),
        }))
    }

    /// `count` points, `x y` each.
    fn points(&self, args: &str, count: usize) -> Option<String> {
        let all: Vec<f64> = numbers(args).collect();
        if all.len() != 2 * count {
            return None;
        }
        let moved = all.as_chunks::<2>().0.iter().flat_map(|p| {
            let p = self.by * Point::new(p[0], p[1]);
            [number(p.x), number(p.y)]
        });
        Some(moved.collect::<Vec<_>>().join(" "))
    }

    /// `kind (name) x y angle length a b c d x y seen`: as long and high as the path it fills, before
    /// the matrix does the rest.
    fn gradient(&self, args: &str) -> Option<String> {
        let (named, numbers) = args.rsplit_once(") ")?;
        let all: Vec<&str> = numbers.split(' ').collect();
        let [first @ .., a, b, c, d, x, y, seen] = all.as_slice() else {
            return None;
        };
        let matrix = [*a, *b, *c, *d, *x, *y].join(" ");
        let matrix = match self.is_only_shifted() && matrix == "1 0 0 1 0 0" {
            true => matrix,
            false => self.on_canvas(&matrix)?,
        };
        Some(format!("{named}) {} {matrix} {seen}", first.join(" ")))
    }

    /// A matrix that is on the canvas.
    fn on_canvas(&self, args: &str) -> Option<String> {
        let was = Affine::new(list(args)?);
        let [before, after] = self.canvas?;
        let now = before * was * after;
        Some(now.as_coeffs().map(exact).join(" "))
    }

    fn matrix(&self, args: &str) -> Option<String> {
        let was = Affine::new(list(args)?);
        let words = args.split_whitespace().count();
        let now = (self.placed * was).as_coeffs().map(exact).join(" ");
        (words == 6).then_some(now)
    }

    /// `… [a b c d x y] …`: a pattern or a picture.
    fn bracket(&self, args: &str) -> Option<String> {
        let (before, rest) = args.split_once('[')?;
        let (matrix, after) = rest.split_once(']')?;
        let moved = self.matrix(matrix.trim())?;
        let space = if matrix.starts_with(' ') { " " } else { "" };
        Some(format!("{before}[{space}{moved}{space}]{after}"))
    }

    fn corner(&self, args: &str) -> Option<String> {
        let inside = args.strip_prefix('[')?.strip_suffix("] /N")?;
        let all: Vec<f64> = numbers(inside).collect();
        let (color, last) = all.split_last_chunk::<8>()?;
        let [x, y, nx, ny, next, bx, by, before] = *last;
        let at = |x: f64, y: f64| {
            let p = self.placed * Point::new(x, y);
            [p.x, p.y]
        };
        let ([x, y], [nx, ny], [bx, by]) = (at(x, y), at(nx, ny), at(bx, by));
        let moved = [x, y, nx, ny, next, bx, by, before];
        let all = color.iter().chain(&moved).map(|v| exact(*v));
        Some(all.collect::<Vec<_>>().join(" "))
    }

    /// A line for a pattern: it is one that holds for the objects after it, too.
    pub fn pattern(&self, line: &str) -> Option<String> {
        let (args, op) = line.rsplit_once(' ')?;
        matches!(op, "p" | "P").then(|| Some(format!("{} {op}", self.bracket(args)?)))?
    }
}

/// Whether a line that is not moved says of no place.
fn stays(line: &str, op: &str) -> bool {
    if line.is_empty() || line.starts_with('%') {
        // (Comments, plug-ins' data.)
        return true;
    }
    if line.starts_with(['/', ';']) || line.ends_with(" ,") {
        let places = ["/RealPoint", "/RealMatrix", "/Rect "];
        return !places.iter().any(|w| line.contains(w));
    }
    match op {
        "XP" => PLUGINS.iter().any(|name| line.starts_with(name)),
        op => PLAIN.contains(&op),
    }
}

/// With all its digits: a matrix can be of very small numbers.
fn exact(v: f64) -> String {
    match v.abs() < 1e-12 || !v.is_finite() {
        true => "0".into(),
        false => format!("{v}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(by: Affine, text: &str) -> Option<String> {
        let ruler = Some(Vec2::new(100.0, 200.0));
        let (out, _) = Move::new(by, ruler).lines(text.as_bytes())?;
        Some(String::from_utf8(out).unwrap())
    }

    #[test]
    fn only_places_change() {
        // 10 to the right and 20 down.
        let by = Affine::translate((10.0, 20.0));
        let was = "4 As\r0 -10 m\r1 2 3 4 5 6 C\r%_1 2 L\rBb\r1 (Mine) 0 0 0 1 1 0 0 1 0 0 1 Bg\r\
                   80 0 0 -44 280 -148 Xm\r3 4 53 5 Bh\rf\r0 BB\r1 0 0 1 5 6 /RTransformMatrix\r;\r";
        let is = "4 As\r10 -30 m\r11 -18 13 -16 15 -14 C\r%_11 -18 L\rBb\r\
                  1 (Mine) 0 0 0 1 1 0 0 1 0 0 1 Bg\r80 0 0 -44 290 -168 Xm\r3 4 53.130102 5 Bh\r\
                  f\r0 BB\r1 0 0 1 15 -14 /RTransformMatrix\r;\r";
        assert_eq!(moved(by, was).unwrap(), is);
        // A quarter to the right: what was up is on the right.
        let turned = moved(Affine::rotate(std::f64::consts::FRAC_PI_2), "0 10 m\r").unwrap();
        assert_eq!(turned, "10 0 m\r");
        let picture =
            "[ 1 0 0 1 300 -110 ] 40 40 0 Xh\r%%BeginData: 9\rXI\r1 2 m\r%%EndData\r1 2 m\r";
        let is =
            "[ 1 0 0 1 310 -130 ] 40 40 0 Xh\r%%BeginData: 9\rXI\r1 2 m\r%%EndData\r11 -18 m\r";
        assert_eq!(moved(by, picture).unwrap(), is);
        // (Of an object with an effect, in comments.)
        let picture = "%_%%BeginData: 9\r%_XI\r1 2 m\r%_%%EndData\r%_1 2 m\r";
        let is = picture.replace("%_1 2 m", "%_11 -18 m");
        assert_eq!(moved(by, picture).unwrap(), is);
        let corner = "[1 0.5 0 1 1 2 3 4 1 5 6 0] /N X#\r";
        let is = "[1 0.5 0 1 11 -18 13 -16 1 15 -14 0] /N X#\r";
        assert_eq!(moved(by, corner).unwrap(), is);
        let pattern = Move::new(by, None).pattern("(Dots) 0 0 1 1 0 0 0 0 0 [2 0 0 2 5 6] p");
        assert_eq!(
            pattern.unwrap(),
            "(Dots) 0 0 1 1 0 0 0 0 0 [2 0 0 2 15 -14] p"
        );
    }

    /// As Illustrator 30.4 writes it: about the page's place on the canvas, going down.
    #[test]
    fn a_gradient_goes_with_its_path() {
        let was = "0 (A (b)) 0 0 0 1 1 0 0 1 0 0 1 Bg\r";
        let shifted = moved(Affine::translate((5.0, 6.0)), was).unwrap();
        assert_eq!(shifted, was);
        // Twice as wide about the page's corner.
        let by = Affine::scale_non_uniform(2.0, 1.0);
        let is = "0 (A (b)) 0 0 0 1 2 0 0 1 -100 0 1 Bg\r";
        assert_eq!(moved(by, was).unwrap(), is);
        let again = "0 (A (b)) 0 0 0 1 4 0 0 1 -300 0 1 Bg\r";
        assert_eq!(moved(by, is).unwrap(), again);
        let told = "%_2 0 0 1 -100 0 /RealMatrix\r%_ (CAIGradientTformMatrix) ,\r";
        let is = "%_4 0 0 1 -300 0 /RealMatrix\r%_ (CAIGradientTformMatrix) ,\r";
        assert_eq!(moved(by, told).unwrap(), is);
        assert_eq!(moved(by, "%_2 0 0 1 0 0 /RealMatrix\r%_ (Other) ,\r"), None);
    }

    #[test]
    fn what_is_not_known_is_not_moved() {
        let by = Affine::translate((1.0, 0.0));
        for text in [
            "(Somebody's) 1 0 0 XP\r",
            "%_1 2 /RealPoint (Center) ,\r",
            "1 2 3 Zz\r",
        ] {
            assert_eq!(moved(by, text), None, "{text}");
        }
        // Of a text it is said which one it is, and of which kind.
        for drawn in [false, true] {
            let kind = u8::from(drawn);
            let text = format!("/AI11Text :\r{kind} /FreeUndo ,\r3 /StoryIndex ,\r;\r");
            let (same, texts) = Move::new(by, None).lines(text.as_bytes()).unwrap();
            assert_eq!(same, text.as_bytes());
            assert_eq!(texts, [TextAt { story: 3, drawn }]);
        }
        // A live shape is an ordinary path.
        let live = "%_/ArtDictionary :\r%_/XMLUID : (a) ; (AI10_ArtUID) ,\r%_/Dictionary :\r\
                    %_5 /Real (ai::Rectangle::CenterX) ,\r%_; (ai::LiveShape) ,\r%_;\r";
        let is = "%_/ArtDictionary :\r%_/XMLUID : (a) ; (AI10_ArtUID) ,\r%_;\r";
        assert_eq!(moved(by, live).unwrap(), is);
    }
}
