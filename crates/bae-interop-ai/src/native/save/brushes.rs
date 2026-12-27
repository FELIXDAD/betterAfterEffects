//! Brushes in the data: those that are as they were stay so, others are written anew; what is
//! drawn with one goes by its name. None is taken away that a look of the document still names:
//! Illustrator does not open such a file.

use super::super::brushes::{self, CALLED, Said};
use super::*;

const PATTERN: &[u8] = b"%AI8_BeginBrushPattern";
const PATTERN_END: &[u8] = b"%AI8_EndBrushPattern";
const OBJECT: &[u8] = b"%AI8_BeginPluginObject";
const OBJECT_END: &[u8] = b"%AI8_EndPluginObject";

/// A brush of the drawing.
#[derive(Debug)]
pub(super) struct Now {
    path: PrimPath,
    /// Its tool and its name.
    called: Called,
    /// `None`: it cannot be written, nor a stroke with it.
    said: Option<Said>,
    /// The same in the file.
    old: Option<Called>,
    /// But for its name.
    is_same: bool,
}

type Called = (&'static str, String);

fn called(stage: &Stage, path: &PrimPath) -> Called {
    let kind = text(stage, path, "brush_kind");
    let tool = brushes::tool_of(kind.as_deref().unwrap_or("calligraphic"));
    (tool, text(stage, path, "name").unwrap_or_default())
}

fn text(stage: &Stage, path: &PrimPath, attr: &str) -> Option<String> {
    let view = stage.prim(path)?;
    Some(view.value(attr)?.as_str()?.to_owned())
}

/// Between two lines, with the ends of the last one: where it is, and what is in between.
struct Block {
    all: Range<usize>,
    inside: Range<usize>,
}

fn blocks(data: &[u8], begin: &[u8], end: &[u8]) -> Vec<Block> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(begins) = parts::find(data, at, begin) {
        let (_, inside) = symbols::ends(data, begins);
        let Some(ends) = parts::find(data, inside, end) else {
            break;
        };
        (_, at) = symbols::ends(data, ends);
        out.push(Block {
            all: begins..at,
            inside: inside..ends,
        });
    }
    out
}

/// The first two lines of a block.
fn names(data: &[u8], block: &Block) -> Option<[String; 2]> {
    let inside = String::from_utf8_lossy(&data[block.inside.clone()]).into_owned();
    let mut lines = inside.split(['\r', '\n']).filter(|l| !l.is_empty());
    Some([quoted(lines.next()?)?, quoted(lines.next()?)?])
}

/// The brushes of `drawing`, and which of the file's each is.
pub(super) fn all(stage: &Stage, drawing: &PrimPath, was: &Was<'_>) -> Vec<Now> {
    let before = bae_draw::brush::all(&was.stage, &was.drawing).into_iter();
    let before: Vec<(Called, PrimPath)> = before
        .map(|path| (called(&was.stage, &path), path))
        .collect();
    let mut taken: Vec<PrimPath> = Vec::new();
    let one = |path: PrimPath| {
        let now = called(stage, &path);
        let known = text(stage, &path, CALLED);
        let old = before.iter().find(|((tool, name), was_at)| {
            // (A copy of one is another one.)
            known.as_ref() == Some(name) && *tool == now.0 && !taken.contains(was_at)
        });
        taken.extend(old.map(|(_, path)| path.clone()));
        let is_same = old.is_some_and(|(_, was_at)| {
            let views = stage.prim(&path).zip(was.stage.prim(was_at));
            let same = views.is_some_and(|(a, b)| same_self(&a, &b, &["name", CALLED]));
            same && same_artwork((stage, &path), (&was.stage, was_at))
        });
        let view = stage.prim(&path);
        Now {
            said: view.and_then(|v| Said::of(&v, now.1.clone())),
            old: old.map(|(called, _)| called.clone()),
            called: now,
            is_same,
            path,
        }
    };
    bae_draw::brush::all(stage, drawing)
        .into_iter()
        .map(one)
        .collect()
}

/// Whether `how` only moves and turns.
pub(super) fn is_rigid(how: Affine) -> bool {
    let [a, b, c, d, ..] = how.as_coeffs();
    let is = |v: f64, wanted: f64| (v - wanted).abs() < 1e-7;
    is(a, d) && is(b, -c) && is(a.hypot(b), 1.0)
}

/// Whether a stroke of `art`, or of what is in it, has a brush.
pub(super) fn has_brush(stage: &Stage, art: &PrimPath) -> bool {
    let is = |name: &&str| name.starts_with("stroke") && name.ends_with(":brush");
    let view = stage.prim(art);
    view.is_some_and(|v| v.attr_names().iter().any(is))
        || query::artwork(stage, art)
            .iter()
            .any(|a| has_brush(stage, a))
}

/// Whether two brushes are made of the same.
fn same_artwork((stage, now): (&Stage, &PrimPath), (before, was): (&Stage, &PrimPath)) -> bool {
    let (inside, was) = (query::artwork(stage, now), query::artwork(before, was));
    inside.len() == was.len()
        && inside.iter().zip(&was).all(|(a, b)| {
            let views = stage.prim(a).zip(before.prim(b));
            views.is_some_and(|(a, b)| same_self(&a, &b, &[]))
                && same_artwork((stage, a), (before, b))
        })
}

impl Save<'_, '_> {
    /// The brush at `path`, if strokes with it can be written.
    pub(super) fn brush(&self, path: &PrimPath) -> Option<&Said> {
        let brush = self.brushes.iter().find(|b| b.path == *path)?;
        brush.said.as_ref()
    }

    /// Whether the brushes that strokes of these are drawn with are the same.
    pub(super) fn same_brushes(&self, now: &PrimView<'_>, was: &PrimView<'_>) -> bool {
        let names = now.attr_names().into_iter();
        let mut all = names.filter(|n| n.starts_with("stroke") && n.ends_with(":brush"));
        all.all(|attr| {
            let of = |view: &PrimView<'_>| view.value(attr)?.as_prim_ref().cloned();
            let brush = of(now).and_then(|path| self.brushes.iter().find(|b| b.path == path));
            let before = of(was).map(|path| called(&self.was.stage, &path));
            let old = brush.and_then(|b| b.old.as_ref());
            brush.is_none_or(|b| b.is_same) && old == before.as_ref()
        })
    }

    /// What the stroke `item` covers of `outline`, which is in the drawing, if it has a brush.
    pub(super) fn brushed(
        &self,
        view: &PrimView<'_>,
        item: &Item,
        outline: &BezPath,
    ) -> Option<Vec<DrawItem>> {
        item.brush.as_ref()?;
        let all = self.painter.brush_outlines(view, &item.name, outline)?;
        let one = |(path, color)| {
            DrawItem::Fill(bae_vector::scene::FillDraw {
                path,
                transform: Affine::IDENTITY,
                rule: FillRule::NonZero,
                brush: Brush::Solid(color),
                opacity: 1.0,
            })
        };
        Some(all.into_iter().map(one).collect())
    }

    /// Brings the brushes in what is written up to `head` up to date; how long that is now.
    pub(super) fn write_brushes(&mut self, head: usize) -> usize {
        let all = std::mem::take(&mut self.brushes);
        let was = self.was.clone();
        let known = bae_draw::brush::all(&was.stage, &was.drawing).into_iter();
        let known: Vec<Called> = known.map(|path| called(&was.stage, &path)).collect();
        let now: Vec<Called> = all.iter().map(|b| b.called.clone()).collect();
        let is_told = all
            .iter()
            .all(|b| b.is_same && b.old.as_ref() == Some(&b.called));
        if is_told && now == known {
            self.brushes = all;
            return head;
        }
        let layers = self.out.split_off(head);
        let is_left = |old: &&Called| all.iter().any(|b| b.old.as_ref() == Some(*old));
        for gone in known.iter().filter(|old| !is_left(old)) {
            self.forget_looks(gone, &layers);
        }
        // What is new or another. (Its artwork first: a brush names it.)
        let mut artworks: Vec<u8> = Vec::new();
        let mut objects: Vec<u8> = Vec::new();
        let taken = String::from_utf8_lossy(&self.out).into_owned();
        let mut number = 0;
        for brush in all.iter().filter(|b| !b.is_same) {
            let Some(said) = &brush.said else {
                self.lose(LostKind::Stroke, Some(&brush.called.1));
                continue;
            };
            let mut artwork = String::new();
            if said.tool == brushes::ART {
                artwork = loop {
                    number += 1;
                    let name = format!("BAI Brush {number}");
                    if !taken.contains(&format!("({name})")) {
                        break name;
                    }
                };
                artworks.extend(self.brush_artwork(&brush.path, &artwork));
            }
            objects.extend(said.lines(&artwork).into_bytes());
        }
        // What those had before goes; a name that a look still says stays.
        let gone: Vec<&Called> = known
            .iter()
            .filter(|old| {
                let kept = all.iter().find(|b| b.old.as_ref() == Some(*old));
                match kept {
                    // (One that cannot be written stays as it was.)
                    Some(brush) => !brush.is_same && brush.said.is_some(),
                    None => {
                        let mark = format!("/GObjRef : ({}) ({})", write::string(&old.1), old.0);
                        !taken.contains(&mark)
                    }
                }
            })
            .collect();
        for block in blocks(&self.out, OBJECT, OBJECT_END).into_iter().rev() {
            let Some([tool, name]) = names(&self.out, &block) else {
                continue;
            };
            let is_order = tool == brushes::ORDER;
            if is_order || gone.iter().any(|g| g.0 == tool && g.1 == name) {
                self.out.splice(block.all, []);
            }
        }
        // (Those that no brush of the drawing is any more stay, after the others.)
        let mut order: Vec<(String, String)> = Vec::new();
        order.extend(
            now.iter()
                .map(|(tool, name)| ((*tool).to_owned(), name.clone())),
        );
        for block in blocks(&self.out, OBJECT, OBJECT_END) {
            let Some([tool, name]) = names(&self.out, &block) else {
                continue;
            };
            let is_there = all.iter().any(|b| {
                let is = |c: &Called| c.0 == tool && c.1 == name;
                is(&b.called) || b.old.as_ref().is_some_and(is)
            });
            if brushes::is_tool(&tool) && !is_there {
                order.push((tool, name));
            }
        }
        let mut new: Vec<u8> = Vec::new();
        for lines in [artworks, objects, brushes::order(&order).into_bytes()] {
            if !lines.is_empty() {
                new.extend_from_slice(b"%AI5_Begin_NonPrinting\rNp\r");
                new.extend(lines);
                new.extend_from_slice(b"%AI5_End_NonPrinting--\r");
            }
        }
        // Before the looks, which name them.
        let at = symbols::section(&self.out, b"%AI9_BeginArtStyles")
            .or_else(|| symbols::after_resources(&self.out));
        match at {
            Some(at) => _ = self.out.splice(at..at, new),
            None => self.lose(LostKind::Stroke, None),
        }
        self.rename_brushes(&all);
        let head = self.out.len();
        self.out.extend(layers);
        self.brushes = all;
        head
    }

    /// Takes the looks away that name a brush and that nothing has any more. (Those of the Graphic
    /// Styles panel have a name, and stay.)
    fn forget_looks(&mut self, (tool, name): &Called, layers: &[u8]) {
        let begins = b"/KnownStyle :".as_slice();
        let mark = format!("/GObjRef : ({}) ({tool})", write::string(name));
        let mut found = Vec::new();
        let mut at = 0;
        while let Some(from) = parts::find(&self.out, at, begins) {
            at = from + begins.len();
            let ends = [begins, b"%AI9_EndArtStyles"];
            let ends = ends
                .iter()
                .filter_map(|end| parts::find(&self.out, at, end));
            let Some(to) = ends.min() else { break };
            let look = &self.out[from..to];
            if parts::find(look, 0, mark.as_bytes()).is_none() {
                continue;
            }
            let called = look[begins.len()..].split(|b| matches!(b, b'\r' | b'\n'));
            let called = called
                .filter_map(|l| l.strip_suffix(b" /Name ,"))
                .next()
                .unwrap_or_default();
            let is_used = |data: &[u8]| {
                let said = [called, b" XW"].concat();
                parts::find(data, 0, &said).is_some()
            };
            if called.starts_with(b"(Anon") && !is_used(layers) && !is_used(&self.out) {
                found.push(from..to);
            }
        }
        for look in found.into_iter().rev() {
            self.out.splice(look, []);
        }
    }

    /// Has the brushes that are called something else now be called so, and the looks of the
    /// document say so.
    fn rename_brushes(&mut self, all: &[Now]) {
        let mut renamed: Vec<(String, String)> = Vec::new();
        for brush in all {
            let (tool, name) = &brush.called;
            if let Some((_, old)) = brush.old.as_ref().filter(|(_, old)| old != name) {
                let mark = |name: &str| format!("({}) ({tool}) /PluginObject", write::string(name));
                renamed.push((mark(old), mark(name)));
                // (What is another one is written anew, with its name.)
                let object = |name: &str| format!("({tool})\r({})\r", write::string(name));
                if brush.is_same {
                    renamed.push((object(old), object(name)));
                }
            }
        }
        if renamed.is_empty() {
            return;
        }
        let data = std::mem::take(&mut self.out);
        let mut at = 0;
        while at < data.len() {
            let here = renamed
                .iter()
                .find(|(old, _)| data[at..].starts_with(old.as_bytes()));
            match here {
                Some((old, new)) => {
                    self.out.extend_from_slice(new.as_bytes());
                    at += old.len();
                }
                None => {
                    self.out.push(data[at]);
                    at += 1;
                }
            }
        }
    }

    /// The artwork of a brush, with its box as the lowest.
    fn brush_artwork(&mut self, path: &PrimPath, called: &str) -> Vec<u8> {
        let size = self.stage.prim(path);
        let size = size.and_then(|v| match v.value("size") {
            Some(Value::Vec2(size)) => Some(*size),
            _ => None,
        });
        let [w, h] = size.unwrap_or([1.0, 1.0]);
        let corners = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
        let frame = Contour {
            closed: true,
            anchors: corners.map(Anchor::corner).to_vec(),
        };
        let mut out = PATTERN.to_vec();
        out.extend(format!("\r({})\r", write::string(called)).into_bytes());
        out.extend(self.resource(path, called, Some(&frame)));
        out.extend_from_slice(PATTERN_END);
        out.push(b'\r');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_found_with_their_names() {
        let data =
            b"Np\r%AI8_BeginPluginObject\r(Tool)\r(a \\(1\\))\r(1 2) .\r%AI8_EndPluginObject\r\
            %AI8_BeginPluginObject\n(Tool)\n(b)\n%AI8_EndPluginObject\nE\r";
        let all = blocks(data, OBJECT, OBJECT_END);
        let said: Vec<_> = all.iter().map(|b| names(data, b).unwrap()).collect();
        assert_eq!(said, [["Tool", "a (1)"], ["Tool", "b"]]);
        assert_eq!(all[0].all.end, all[1].all.start);
        assert_eq!(&data[all[1].all.end..], b"E\r");
    }
}
