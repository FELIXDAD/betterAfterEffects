//! Patterns in the data: those that are as they were stay so, others are written anew. As Illustrator
//! 30.4 writes them: the name and the piece of a page that is repeated, y up; what is on that page
//! in comments, the lowest a rectangle that is not painted. A fill names the pattern and says where
//! that page is on the canvas.

use super::*;

const BEGIN: &[u8] = b"%AI3_BeginPattern: ";
const END: &[u8] = b"%AI3_EndPattern";

/// A pattern of the drawing.
#[derive(Debug)]
pub(super) struct Now {
    pub path: PrimPath,
    pub name: String,
    pub size: [f64; 2],
    is_same: bool,
}

fn about(stage: &Stage, path: &PrimPath) -> Option<(String, [f64; 2])> {
    let view = stage.prim(path)?;
    let name = view.value("name")?.as_str()?.to_owned();
    match view.value("tile_size") {
        Some(Value::Vec2(size)) => Some((name, *size)),
        _ => None,
    }
}

fn patterns(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    let folder = drawing.child(bae_draw::PATTERNS);
    let mut all = folder.map_or(Vec::new(), |f| stage.children(&f));
    all.retain(|p| stage.prim(p).is_some_and(|v| v.is_a(&PrimType::PATTERN)));
    all
}

/// The patterns of `drawing`, and whether the file has each as it is.
pub(super) fn all(stage: &Stage, drawing: &PrimPath, was: &Was<'_>) -> Vec<Now> {
    let before = patterns(&was.stage, &was.drawing).into_iter();
    let before: Vec<_> = before
        .filter_map(|p| Some((about(&was.stage, &p)?, p)))
        .collect();
    let one = |path: PrimPath| {
        let (name, size) = about(stage, &path)?;
        let old = before.iter().find(|((other, _), _)| *other == name);
        let is_same = old.is_some_and(|((_, was_size), was_at)| {
            *was_size == size && brushes::same_artwork((stage, &path), (&was.stage, was_at))
        });
        Some(Now {
            path,
            name,
            size,
            is_same,
        })
    };
    let all = patterns(stage, drawing).into_iter();
    all.filter_map(one).collect()
}

/// Where the pattern `name` is in the data, with the ends of its last line.
fn block(data: &[u8], name: &str) -> Option<Range<usize>> {
    let mut at = 0;
    loop {
        let from = parts::find(data, at, BEGIN)?;
        let (line, next) = symbols::ends(data, from);
        at = next;
        let own = String::from_utf8_lossy(&data[from + BEGIN.len()..line]).into_owned();
        if quoted(&own).as_deref() == Some(name) {
            let end = parts::find(data, next, END)?;
            return Some(from..symbols::ends(data, end).1);
        }
    }
}

impl Save<'_, '_> {
    /// Whether both are painted with the same patterns, which are as they were.
    pub(super) fn same_patterns(&self, now: &PrimView<'_>, was: &PrimView<'_>) -> bool {
        let names = now.attr_names().into_iter();
        let mut all = names.filter(|n| n.ends_with(":pattern"));
        all.all(|attr| {
            let of = |view: &PrimView<'_>| view.value(attr)?.as_prim_ref().cloned();
            let known = of(now).and_then(|path| self.patterns.iter().find(|p| p.path == path));
            let before = of(was).and_then(|path| about(&self.was.stage, &path));
            match (known, before) {
                (Some(now), Some((was, _))) => now.is_same && now.name == was,
                (None, None) => true,
                _ => false,
            }
        })
    }

    /// The line that has the pattern of `item` painted with; `to`: from the object to the drawing.
    pub(super) fn pattern_line(
        &self,
        view: &PrimView<'_>,
        item: &str,
        to: Affine,
        stroke: bool,
    ) -> Option<String> {
        let of = |what: &str| view.value(&look::attr(item, what));
        let path = of("pattern")?.as_prim_ref()?;
        let pattern = self.patterns.iter().find(|p| p.path == *path)?;
        let at = match of("pattern_at") {
            Some(Value::FloatList(at)) => Affine::new(<[f64; 6]>::try_from(at.as_slice()).ok()?),
            _ => Affine::IDENTITY,
        };
        // From the page of the pattern to the canvas; y up in both. (As [`super::super::pattern`]
        // reads it, the other way round.)
        let canvas = self.ruler;
        let canvas = canvas.map_or(UP, |ruler| Affine::translate((-ruler.x, ruler.y)));
        let matrix = canvas * to * at * self.corner(pattern) * UP;
        let numbers = matrix.as_coeffs().map(|v| match v.abs() < 1e-12 {
            true => "0".to_owned(),
            false => format!("{v}"),
        });
        matrix.is_finite().then(|| {
            let op = if stroke { "P" } else { "p" };
            let name = string(&pattern.name);
            format!("({name}) 0 0 1 1 0 0 0 0 0 [{}] {op}", numbers.join(" "))
        })
    }

    /// From the page of a pattern (y down) to its piece.
    fn corner(&self, pattern: &Now) -> Affine {
        // (One of the file is somewhere on its page; a new one at the corner.)
        let there = pattern
            .is_same
            .then(|| parts::pattern(self.data, &pattern.name));
        let corner = there
            .flatten()
            .map(|([x0, _, _, y1], _)| Vec2::new(x0, -y1));
        Affine::translate(-corner.unwrap_or_default())
    }

    /// Brings the patterns in what is written up to `head` up to date; how long that is now.
    pub(super) fn write_patterns(&mut self, head: usize) -> usize {
        let mut new = Vec::new();
        let all = std::mem::take(&mut self.patterns);
        for pattern in all.iter().filter(|p| !p.is_same) {
            new.push((pattern.name.clone(), self.pattern(pattern)));
        }
        self.patterns = all;
        if new.is_empty() {
            return head;
        }
        let layers = self.out.split_off(head);
        let mut more = Vec::new();
        for (name, lines) in new {
            match block(&self.out, &name) {
                Some(there) => _ = self.out.splice(there, lines),
                None => more.extend(lines),
            }
        }
        if !more.is_empty() {
            let last = {
                let mut at = 0;
                let mut last = None;
                while let Some(found) = parts::find(&self.out, at, END) {
                    at = symbols::ends(&self.out, found).1;
                    last = Some(at);
                }
                last
            };
            // (Before all that can be painted with it.)
            let after = [
                b"%AI8_BeginBrushPattern".as_slice(),
                b"%AI14_BeginSymbol",
                b"%AI8_BeginPluginObject",
                b"%AI9_BeginArtStyles",
                b"%AI5_BeginPalette",
            ];
            let first = after
                .iter()
                .filter_map(|what| symbols::section(&self.out, what));
            let first = first.min().or_else(|| symbols::after_resources(&self.out));
            match (last, first) {
                (Some(at), _) => _ = self.out.splice(at..at, more),
                (None, Some(at)) => {
                    let all = [
                        b"%AI5_Begin_NonPrinting\rNp\r".as_slice(),
                        &more,
                        b"%AI5_End_NonPrinting--\r",
                    ];
                    self.out.splice(at..at, all.concat());
                }
                (None, None) => self.lose(LostKind::Paint, None),
            }
        }
        let head = self.out.len();
        self.out.extend(layers);
        head
    }

    /// The lines of a pattern whose piece is the left top corner of its page.
    fn pattern(&mut self, pattern: &Now) -> Vec<u8> {
        let [w, h] = pattern.size;
        let out = std::mem::take(&mut self.out);
        let now = std::mem::replace(&mut self.now, Lines::unknown());
        for line in ["0 A", "0 Xw", "0 Ae", "u"] {
            self.line(line);
        }
        let corners = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
        let piece = Contour {
            closed: true,
            anchors: corners.map(Anchor::corner).to_vec(),
        };
        self.outlines(&[&piece], Affine::IDENTITY, &Coat::default(), false, false);
        self.out.extend_from_slice(
            b"%_/ArtDictionary :\r%_1 /Bool (AIPattern_Editor_Backing_Tile_Rect) ,\r%_;\r%_\r",
        );
        for art in query::artwork(self.stage, &pattern.path).iter().rev() {
            self.art(art, Affine::IDENTITY);
        }
        self.line("U");
        self.line("9 () XW");
        self.now = now;
        let lines = std::mem::replace(&mut self.out, out);
        let name = string(&pattern.name);
        let mut all = BEGIN.to_vec();
        let area = [0.0, -h, w, 0.0].map(number).join(" ");
        all.extend(format!("({name})\r({name}) {area}\r").into_bytes());
        all.extend(commented(&lines));
        all.extend_from_slice(b"E\r");
        all.extend_from_slice(END);
        all.push(b'\r');
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_is_found_by_its_name() {
        let data = b"Np\r%AI3_BeginPattern: (a)\r(a) 0 0 1 1\rE\r%AI3_EndPattern\r\
            %AI3_BeginPattern: (b \\(2\\))\r(b) 0 0 1 1\rE\r%AI3_EndPattern\rx";
        let there = block(data, "b (2)").unwrap();
        assert!(data[there.clone()].starts_with(b"%AI3_BeginPattern: (b"));
        assert_eq!(&data[there.end..], b"x");
        assert_eq!(block(data, "c"), None);
    }
}
