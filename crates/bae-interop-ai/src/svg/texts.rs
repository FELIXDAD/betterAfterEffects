//! The texts of an SVG. It says where each line begins, and often each word: what goes on where the
//! last part ended is one line again, and lines that are equally far apart are one text.

use bae_model::{StyleRun, TextDocument, TextStyle};
use bae_text::{FontFace, FontMatch};
use bae_vector::Brush;
use bae_vector::kurbo::{Affine, BezPath, Rect};
use bae_vector::path::{from_bez_path, to_bez_path};
use roxmltree::Node;

use super::read::{Font, Ink, Named, Style, Svg, href, is, length, shape, transform};
use crate::doc::{AiGroup, AiItem, AiText, AiTextPath};
use crate::letters;
use crate::unlike::Difference;

/// What is written in one way.
struct Run {
    text: String,
    style: Style,
    /// Points above the line.
    up: f64,
}

struct Line {
    at: [f64; 2],
    runs: Vec<Run>,
}

impl Line {
    fn new(at: [f64; 2]) -> Self {
        Self {
            at,
            runs: Vec::new(),
        }
    }

    fn style(&self) -> &Style {
        &self.runs[0].style
    }
}

struct Reader<'s, 'd> {
    svg: &'s Svg<'d>,
    lines: Vec<Line>,
    /// The texts along paths, and what they run along.
    along: Vec<(Line, BezPath, f64)>,
    up: f64,
    /// Nothing, or a space, is before what comes next: another space is none.
    space: bool,
}

pub(super) fn read<'d>(
    svg: &Svg<'d>,
    node: Node<'_, 'd>,
    to: Affine,
    style: &Style,
) -> Option<AiItem> {
    let mut reader = Reader {
        svg,
        lines: vec![Line::new([0.0; 2])],
        along: Vec::new(),
        up: 0.0,
        space: true,
    };
    reader.element(node, style, false);
    let Reader {
        mut lines, along, ..
    } = reader;
    let mut out: Vec<AiItem> = Vec::new();
    lines.iter_mut().for_each(trim);
    lines.retain(|l| !l.runs.is_empty());
    let mut lines = lines.into_iter().peekable();
    while let Some(first) = lines.next() {
        let mut all = vec![first];
        let mut gap = None;
        while let Some(next) = lines.peek() {
            let last = &all[all.len() - 1];
            let size = last.style().font.size;
            let down = next.at[1] - last.at[1];
            let same = (next.at[0] - last.at[0]).abs() < 0.05 * size
                && next.style().font.anchor == last.style().font.anchor
                && down > 0.5 * size
                && down < 4.0 * size
                && gap.is_none_or(|gap: f64| (gap - down).abs() < 0.02 * size);
            if !same {
                break;
            }
            gap = Some(down);
            all.extend(lines.next());
        }
        let at = all[0].at;
        let text = made(svg, node, &all, gap, to)?;
        let text = text.placed(to * Affine::translate((at[0], at[1])));
        out.extend(text.map(AiItem::Text));
    }
    for (mut line, path, from) in along {
        trim(&mut line);
        let start = path.elements().first().and_then(|e| e.end_point());
        let (Some(start), false) = (start, line.runs.is_empty()) else {
            continue;
        };
        let mut text = made(svg, node, &[line], None, to)?;
        let own = Affine::translate(-start.to_vec2()) * path;
        let Some(path) = from_bez_path(&own).into_iter().next() else {
            continue;
        };
        text.path = Some(Box::new(AiTextPath {
            path,
            margins: [from, 0.0],
            reversed: false,
        }));
        let text = text.placed(to * Affine::translate(start.to_vec2()));
        out.extend(text.map(AiItem::Text));
    }
    match out.len() {
        0 | 1 => out.pop(),
        _ => {
            let mut group = AiGroup::new(None);
            out.reverse();
            group.items = out;
            Some(AiItem::Group(group))
        }
    }
}

/// Without the space at its end.
fn trim(line: &mut Line) {
    while let Some(last) = line.runs.last_mut() {
        let end = last.text.trim_end_matches(' ').len();
        last.text.truncate(end);
        if end > 0 {
            break;
        }
        line.runs.pop();
    }
}

impl<'d> Reader<'_, 'd> {
    fn element(&mut self, node: Node<'_, 'd>, style: &Style, preserve: bool) {
        let size = style.font.size;
        // (Of a list, which has a place for each letter, the first one.)
        let first = |what: &str, whole: f64| {
            let all = node.attribute(what)?;
            let one = all.split([',', ' ', '\n', '\t']).find(|p| !p.is_empty())?;
            length(one, whole, size)
        };
        let [w, h] = style.view;
        let (x, y) = (first("x", w), first("y", h));
        let (dx, dy) = (first("dx", w).unwrap_or(0.0), first("dy", h).unwrap_or(0.0));
        let last = self.lines.last().map_or([0.0; 2], |l| l.at);
        match (x, y) {
            (Some(x), y) => self.at([x + dx, y.unwrap_or(last[1]) + dy], size),
            (None, Some(y)) => self.up = last[1] - y - dy,
            (None, None) if is(node, "text") => self.at([dx, dy], size),
            (None, None) => self.up -= dy,
        }
        let up = self.up;
        let space = |a: roxmltree::Attribute<'_, '_>| {
            a.name() == "space" && a.namespace().is_some() && a.value() == "preserve"
        };
        let preserve = preserve
            || node.attributes().any(space)
            || (self.svg.said(node).get("white-space")).is_some_and(|w| w.starts_with("pre"));
        for child in node.children() {
            if let Some(text) = child.text().filter(|_| child.is_text()) {
                self.write(text, style, preserve);
                continue;
            }
            if !child.is_element() || self.svg.said(child).get("display") == Some("none") {
                continue;
            }
            let style = self.svg.style(child, style);
            match child.tag_name().name() {
                "tspan" | "a" => {
                    let lines = self.lines.len();
                    self.element(child, &style, preserve);
                    // (What comes after it goes on in its line, as high as before.)
                    if self.lines.len() == lines {
                        self.up = up;
                    }
                }
                "textPath" => self.on_path(child, &style, preserve),
                _ => {}
            }
        }
    }

    /// The next letter is at `at`: in the same line, where that is about where it would be anyhow.
    fn at(&mut self, at: [f64; 2], size: f64) {
        self.up = 0.0;
        if let Some(line) = self.lines.last_mut() {
            if line.runs.is_empty() {
                line.at = at;
                return;
            }
            let level = (line.at[1] - at[1]).abs() < 0.01 * size;
            let begins = line.style().font.anchor == "start";
            if level && begins && at[0] > line.at[0] {
                let far = at[0] - line.at[0] - width(self.svg, line);
                if far.abs() < 0.4 * size {
                    let spaced = far > 0.15 * size && !self.space;
                    if let Some(last) = line.runs.last_mut().filter(|_| spaced) {
                        last.text.push(' ');
                        self.space = true;
                    }
                    return;
                }
            }
        }
        self.space = true;
        self.lines.push(Line::new(at));
    }

    fn write(&mut self, text: &str, style: &Style, preserve: bool) {
        let mut new = String::with_capacity(text.len());
        for c in text.chars() {
            let blank = matches!(c, ' ' | '\n' | '\r' | '\t');
            if blank && self.space && !preserve {
                continue;
            }
            self.space = blank;
            new.push(if blank { ' ' } else { c });
        }
        let up = self.up;
        let Some(line) = self.lines.last_mut().filter(|_| !new.is_empty()) else {
            return;
        };
        line.runs.push(Run {
            text: new,
            style: style.clone(),
            up,
        });
    }

    fn on_path(&mut self, node: Node<'_, 'd>, style: &Style, preserve: bool) {
        let path = href(node)
            .and_then(|h| self.svg.of(h.strip_prefix('#')?))
            .and_then(|of| {
                let own = self.svg.said(of).get("transform").map(transform);
                Some(own.unwrap_or(Affine::IDENTITY) * shape(of, style)?)
            });
        let Some(path) = path else {
            return;
        };
        let mut inner = Reader {
            svg: self.svg,
            lines: vec![Line::new([0.0; 2])],
            along: Vec::new(),
            up: 0.0,
            space: true,
        };
        for child in node.children() {
            match child.text().filter(|_| child.is_text()) {
                Some(text) => inner.write(text, style, preserve),
                None if child.is_element() => {
                    let style = self.svg.style(child, style);
                    inner.element(child, &style, preserve);
                }
                None => {}
            }
        }
        let mut line = Line::new([0.0; 2]);
        line.runs = inner.lines.into_iter().flat_map(|l| l.runs).collect();
        let whole = bae_vector::kurbo::Shape::perimeter(&path, 0.1);
        let from = node.attribute("startOffset");
        let from = from.and_then(|t| length(t, whole, style.font.size));
        self.along.push((line, path, from.unwrap_or(0.0)));
    }
}

/// How far the line goes.
fn width(svg: &Svg<'_>, line: &Line) -> f64 {
    let document = document(svg, std::slice::from_ref(line), None, &mut |_| [0.0; 4]);
    let layout = letters::with_fonts(|fonts| bae_text::layout_text(fonts, &document));
    let ends = layout.chars.iter().map(|c| c.origin.x + c.advance);
    ends.fold(0.0, f64::max)
}

fn document(
    svg: &Svg<'_>,
    lines: &[Line],
    leading: Option<f64>,
    color: &mut dyn FnMut(&Ink) -> [f64; 4],
) -> TextDocument {
    let mut text = String::new();
    let mut runs: Vec<StyleRun<TextStyle>> = Vec::new();
    let mut count = 0;
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            text.push('\r');
            count += 1;
        }
        for run in &line.runs {
            let style = text_style(svg, run, leading, color);
            text.push_str(&run.text);
            if runs.last().is_none_or(|last| last.style != style) {
                let start = if runs.is_empty() { 0 } else { count };
                runs.push(StyleRun { start, style });
            }
            count += run.text.chars().count();
        }
    }
    let first = runs.remove(0).style;
    let mut document = TextDocument::new(text, first.font.clone(), first.font_size);
    (document.style, document.runs) = (first, runs);
    document.paragraph.justification = justified(&lines[0].style().font.anchor).to_owned();
    document
}

fn justified(anchor: &str) -> &'static str {
    match anchor {
        "middle" => "center",
        "end" => "right",
        _ => "left",
    }
}

fn text_style(
    svg: &Svg<'_>,
    run: &Run,
    leading: Option<f64>,
    color: &mut dyn FnMut(&Ink) -> [f64; 4],
) -> TextStyle {
    let style = &run.style;
    let (font, bold, italic) = svg.font_of(&style.font);
    let mut out = TextDocument::new("", font, style.font.size).style;
    (out.faux_bold, out.faux_italic) = (bold, italic);
    out.leading = leading;
    out.baseline_shift = run.up;
    out.tracking = (style.font.spacing / style.font.size.max(1e-6) * 1000.0).round();
    let clear = |mut color: [f64; 4], opacity: f64| {
        color[3] *= opacity;
        color
    };
    out.fill_color = clear(color(&style.fill), style.fill_opacity);
    if style.stroke != Ink::None && style.line.width > 0.0 {
        out.stroke_color = Some(clear(color(&style.stroke), style.stroke_opacity));
        out.stroke_width = style.line.width;
        out.stroke_over_fill = !style.fill_last;
    }
    out
}

/// `lines` as one text, each a `leading` below the last one.
fn made(
    svg: &Svg<'_>,
    node: Node<'_, '_>,
    lines: &[Line],
    leading: Option<f64>,
    to: Affine,
) -> Option<AiText> {
    let first = lines.first()?;
    let view = first.style().view;
    let mut other = false;
    let mut color = |ink: &Ink| {
        // (A letter has one color.)
        let brush = svg.brush(ink, Rect::new(0.0, 0.0, 1.0, 1.0), to, view);
        let color = match brush {
            None => [0.0; 4],
            Some(Brush::Solid(color)) => color,
            Some(Brush::Gradient(g)) => {
                other = true;
                g.stops.first().map_or([0.0, 0.0, 0.0, 1.0], |s| s.color)
            }
        };
        color.map(|v| (f64::from(v) * 1e6).round() / 1e6)
    };
    let document = document(svg, lines, leading, &mut color);
    if other {
        svg.unlike(Difference::Effect, node);
    }
    let mut text = AiText::new(
        document.text.clone(),
        document.style.font.clone(),
        document.style.font_size,
    );
    text.fill = Some(document.style.fill_color);
    text.justification
        .clone_from(&document.paragraph.justification);
    text.hidden = first.style().hidden;
    text.document = Some(Box::new(document));
    Some(text)
}

/// The font that `font` means, and whether it has to be made bold and slanted.
pub(super) fn find(font: &Font) -> Named {
    let families: Vec<&str> = font
        .families
        .split(',')
        .map(|f| f.trim().trim_matches(['"', '\'']))
        .filter(|f| !f.is_empty())
        .collect();
    let bold = font.weight >= 600.0;
    let known = letters::with_fonts(|fonts| {
        families.iter().find_map(|family| {
            let family = match *family {
                "sans-serif" | "system-ui" | "ui-sans-serif" => "Arial",
                "serif" | "ui-serif" => "Times New Roman",
                "monospace" | "ui-monospace" => "Courier New",
                other => other,
            };
            let faces = fonts.faces(family);
            let far = |f: &FontFace| {
                let lean = if f.italic == font.italic { 0.0 } else { 1000.0 };
                lean + (f.weight - font.weight).abs() + (f.width - 1.0).abs() * 500.0
            };
            let best = faces.into_iter().min_by(|a, b| far(a).total_cmp(&far(b)));
            // (Illustrator writes the name of the face first, which has its weight.)
            best.map(|face| (face, false))
                .or_else(|| match fonts.resolve(family) {
                    FontMatch::Found(face) => Some((face, true)),
                    FontMatch::Missing => None,
                })
        })
    });
    match known {
        Some((face, true)) => (face.postscript_name, false, false),
        Some((face, false)) => {
            let (faux_bold, faux_italic) =
                (bold && face.weight < 600.0, font.italic && !face.italic);
            (face.postscript_name, faux_bold, faux_italic)
        }
        None => {
            let name = families.first().copied().unwrap_or("Arial");
            (name.to_owned(), bold, font.italic)
        }
    }
}

/// Adds the outlines of the letters of `item` to `out`.
pub(super) fn outlines(item: &AiItem, out: &mut BezPath) {
    match item {
        AiItem::Text(text) => {
            let group = letters::outlined(text);
            group.items.iter().for_each(|i| outlines(i, out));
        }
        AiItem::Group(group) => group.items.iter().for_each(|i| outlines(i, out)),
        AiItem::Path(path) => {
            for path in &path.subpaths {
                out.extend(to_bez_path(path).elements().iter().copied());
            }
        }
        AiItem::Image(_) => {}
    }
}
