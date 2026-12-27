//! Writes Illustrator's own data, what [`super::read`] reads: for its clipboard, and inside the
//! files BAE exports. Everything stays what it is there: layers, groups, names, points, gradients,
//! dashes, texts that can be typed in.
//!
//! The data are written as text, without packing them, which Illustrator reads as well. What the
//! drawing needs and nothing more: no swatches, brushes, styles or symbols.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use bae_interop_ae::{IllustratorText, TextOnPath, illustrator_text_data};
use bae_model::BezierPath;
use bae_vector::kurbo::{self, Affine, BezPath, Point, Shape as _, Vec2};
use bae_vector::{
    BlendMode, Brush, FillRule, Gradient, GradientKind, LineCap, LineJoin, StrokeStyle,
};

use super::look::{BLENDS, UP};
use crate::doc::{AiDocument, AiGroup, AiImage, AiItem, AiLayer, AiMask, AiPath, AiText, Artboard};
use crate::flat::{self, Look};

/// The middle of Illustrator's canvas, on which the artboards are.
const MIDDLE: f64 = 8191.0;

/// The colours Illustrator marks its layers with, one after the other.
pub(super) const LAYER_COLORS: [[u8; 3]; 7] = [
    [79, 128, 255],
    [255, 79, 79],
    [79, 255, 79],
    [79, 79, 255],
    [255, 79, 255],
    [79, 255, 255],
    [255, 255, 79],
];

/// `doc` as Illustrator's own data. Images without pixels are left out, and so are live effects.
pub fn write_native(doc: &AiDocument) -> Vec<u8> {
    let boards = doc.artboards.as_slice();
    let sizes = boards.iter().map(|b| (b.origin, b.size));
    let far = sizes.fold([0.0_f64; 4], |[x0, y0, x1, y1], ([x, y], [w, h])| {
        [x0.min(x), y0.min(y), x1.max(x + w), y1.max(y + h)]
    });
    // Whole numbers: the corner of the first artboard is on one of the canvas.
    let ruler = [
        MIDDLE - ((far[0] + far[2]) / 2.0).floor(),
        MIDDLE - ((far[1] + far[3]) / 2.0).floor(),
    ];
    let mut art = Art {
        out: Vec::new(),
        ruler: Vec2::new(ruler[0], ruler[1]),
        ..Art::default()
    };
    // The lowest first. Layers of the same name of several artboards stay apart.
    let mut count = 0;
    for board in boards.iter().rev() {
        art.board = Vec2::new(board.origin[0], board.origin[1]);
        for layer in board.layers.iter().rev() {
            art.layer(layer, count);
            count += 1;
        }
    }
    let mut out = head(doc, ruler, far, count);
    for (kind, stops, name) in &art.ramps {
        ramp(&mut out, kind, stops, name);
    }
    document_data(&mut out, boards, ruler);
    if !art.texts.is_empty() {
        texts(&mut out, &art.texts, ruler);
    }
    out.push_str("%%EndSetup\r");
    let mut data = out.into_bytes();
    data.append(&mut art.out);
    data.extend_from_slice(b"%%PageTrailer\r%%Trailer\r%%EOF\r");
    data
}

/// The comments the data begin with.
fn head(doc: &AiDocument, ruler: [f64; 2], far: [f64; 4], layers: usize) -> String {
    let mut out = String::from("%!PS-Adobe-3.0 \r%%Creator: Adobe Illustrator(R) 24.0\r");
    let bounds = [far[0], -far[3], far[2], -far[1]].map(number).join(" ");
    let first = doc.artboards.first();
    let page = first.map_or([0.0; 4], |b| {
        let ([x, y], [w, h]) = (b.origin, b.size);
        [x, -(y + h), x + w, -y]
    });
    let page = page.map(number).join(" ");
    // (What is in the middle of the canvas; the canvas is an odd number of points wide.)
    let middle = [MIDDLE + 0.5 - ruler[0], ruler[1] - MIDDLE - 0.5].map(number);
    let [x, y] = &middle;
    let _ = write!(
        out,
        "%%AI8_CreatorVersion: 24.0.0\r%%Title: ({})\r%%Canvassize: 16383\r\
         %%BoundingBox: {bounds}\r%%HiResBoundingBox: {bounds}\r\
         %AI5_FileFormat 14.0\r%AI3_ColorUsage: Color\r%AI7_ImageSettings: 0\r\
         %AI3_Cropmarks: {page}\r%AI3_TemplateBox: {x} {y} {x} {y}\r\
         %AI3_DocumentPreview: None\r%AI5_ArtSize: 14400 14400\r%AI5_RulerUnits: 6\r\
         %AI24_LargeCanvasScale: 1\r%AI9_ColorModel: 1\r%AI5_NumLayers: {layers}\r\
         %%EndComments\r%%BeginProlog\r%%EndProlog\r%%BeginSetup\r",
        string(&doc.name),
    );
    out
}

/// One gradient of the document's list.
fn ramp(out: &mut String, kind: &GradientKind, stops: &[flat::Stop], name: &str) {
    let radial = !matches!(kind, GradientKind::Linear);
    let _ = write!(
        out,
        "%AI5_BeginGradient: ({name})\r({name}) {} {} Bd\r[\r",
        u8::from(radial),
        stops.len()
    );
    // (A round one from its middle on, a straight one from its end back: in the other order
    // Illustrator puts them in other places.)
    let mut stops: Vec<_> = stops.iter().collect();
    if !radial {
        stops.reverse();
    }
    for stop in stops {
        let [r, g, b] = stop.color.map(|v| number(f64::from(v)));
        let (opacity, at) = (number(stop.opacity), number(stop.at * 100.0));
        let line = format!("0 0 0 0 {r} {g} {b} 2 {opacity} 6 50 {at}");
        let _ = write!(out, "{line} %_BS\r%_{line} Bs\r");
    }
    out.push_str("BD\r%AI5_EndGradient\r");
}

/// What the document knows of its artboards.
fn document_data(out: &mut String, boards: &[Artboard], ruler: [f64; 2]) {
    out.push_str("%AI9_BeginDocumentData\r%_/Document :\r%_/Dictionary :\r");
    out.push_str("%_16383 /Int (AIDocumentCanvasSize) ,\r%_/Array :\r");
    for (i, board) in boards.iter().enumerate() {
        let name = match board.name.trim() {
            "" => format!("Artboard {}", i + 1),
            name => name.to_owned(),
        };
        let ruler = Vec2::new(ruler[0], ruler[1]);
        artboard(out, &name, board.origin, board.size, ruler);
    }
    // (Which of them is the current one: without that Illustrator exports nothing.)
    out.push_str("%_; (ArtboardArray) ,\r%_0 /Int (CropAreaActive) ,\r%_; /Recorded ,\r%_;\r%AI9_EndDocumentData\r");
}

/// One of the document's list. `ruler`: where its coordinates begin on the canvas.
pub(super) fn artboard(
    out: &mut String,
    name: &str,
    [x, y]: [f64; 2],
    [w, h]: [f64; 2],
    ruler: Vec2,
) {
    let name = string(name);
    let _ = write!(
        out,
        "%_/Dictionary :\r%_{} {} /RealPointRelToROrigin\r%_ (PositionPoint2) ,\r\
         %_0 /Int (DisplayMark) ,\r%_({name}) /UnicodeString (Name) ,\r\
         %_{} {} /RealPointRelToROrigin\r%_ (PositionPoint1) ,\r%_1 /Real (PAR) ,\r\
         %_{} {} /RealPoint\r%_ (RulerOrigin) ,\r%_; ,\r",
        number(x + w),
        number(-(y + h)),
        number(x),
        number(-y),
        number(ruler.x + x),
        number(ruler.y + y),
    );
}

fn texts(out: &mut String, texts: &[IllustratorText], ruler: [f64; 2]) {
    // (There is nothing in a text that it refuses.)
    let Ok(data) = illustrator_text_data(texts) else {
        return;
    };
    out.push_str("%AI11_BeginTextDocument\r/AI11TextDocument : /ASCII85Decode ,\r");
    let packed = ascii85(&data);
    for line in packed.as_bytes().chunks(100) {
        out.push('%');
        out.push_str(std::str::from_utf8(line).unwrap_or_default());
        out.push('\r');
    }
    let [x, y] = ruler.map(number);
    let _ = write!(out, "{x} {y} /RulerOrigin ,\r;\r%AI11_EndTextDocument\r");
}

/// A gradient of the list: its kind, its colours, its name there.
type Ramp = (GradientKind, Vec<flat::Stop>, String);

/// The drawing, while it is written.
#[derive(Default)]
struct Art {
    out: Vec<u8>,
    ruler: Vec2,
    /// Where the artboard is.
    board: Vec2,
    ramps: Vec<Ramp>,
    /// The number of a gradient, by all that makes it what it is.
    known: HashMap<Vec<u32>, usize>,
    texts: Vec<IllustratorText>,
    names: Ids,
    /// Whether what is drawn is a mask in the dictionary of an object: comments, each line.
    masking: bool,
}

impl Art {
    fn line(&mut self, line: &str) {
        if self.masking {
            self.out.extend_from_slice(b"%_");
        }
        self.out.extend_from_slice(line.as_bytes());
        self.out.push(b'\r');
    }

    /// A place on the artboard in the numbers of the data, y up.
    fn at(&self, [x, y]: [f64; 2]) -> [String; 2] {
        [x + self.board.x, -(y + self.board.y)].map(number)
    }

    fn layer(&mut self, layer: &AiLayer, index: usize) {
        let on = |v: bool| u8::from(v);
        let [r, g, b] = LAYER_COLORS[index % LAYER_COLORS.len()];
        self.line("%AI5_BeginLayer");
        self.line(&format!(
            "{} 1 {} 1 0 0 {} {index} {r} {g} {b} 0 50 0 Lb",
            on(layer.visible),
            on(!layer.locked),
            on(layer.visible),
        ));
        self.line(&format!("({}) Ln", string(&layer.name)));
        self.line("0 AE");
        self.dictionary(Some(&layer.name), None);
        self.line("0 A");
        self.line("0 Xw");
        for item in layer.items.iter().rev() {
            self.item(item);
        }
        self.line("LB");
        self.line("%AI5_EndLayer--");
    }

    fn item(&mut self, item: &AiItem) {
        let (hidden, clips) = match item {
            AiItem::Group(g) => (g.hidden, g.clips.as_slice()),
            AiItem::Path(p) => (p.hidden, &[][..]),
            AiItem::Text(t) => (t.hidden, t.clips.as_slice()),
            AiItem::Image(i) => (i.hidden, i.clips.as_slice()),
        };
        if hidden {
            self.line("1 Xw");
        }
        clips.iter().for_each(|_| self.line("q"));
        match item {
            AiItem::Group(g) => self.group(g),
            AiItem::Path(p) => self.path(p),
            AiItem::Text(t) => self.text(t),
            AiItem::Image(i) => self.image(i),
        }
        for clip in clips {
            self.clip(clip);
            self.line("Q");
            self.dictionary(None, None);
            self.line("9 () XW");
        }
        if hidden {
            self.line("0 Xw");
        }
    }

    fn group(&mut self, group: &AiGroup) {
        let clip = group.clip.as_ref();
        self.line(if clip.is_some() { "q" } else { "u" });
        for item in group.items.iter().rev() {
            self.item(item);
        }
        if let Some(clip) = clip {
            self.clip(clip);
        }
        self.line(if clip.is_some() { "Q" } else { "U" });
        self.dictionary(group.name.as_deref(), group.mask.as_deref());
        let plain = group.opacity == 1.0 && group.blend == BlendMode::Normal;
        if plain && !group.isolated && group.mask.is_none() {
            self.line("9 () XW");
        } else {
            self.seen(group.opacity, group.blend, group.isolated);
        }
    }

    /// How the object that has just ended is seen as a whole.
    fn seen(&mut self, opacity: f64, blend: BlendMode, isolated: bool) {
        let (blend, opacity) = (blend_number(blend), number(opacity));
        self.line(&format!("{blend} {opacity} {} 2 0 Xy", u8::from(isolated)));
        self.line("0 0 Xd");
        self.line("6 () XW");
    }

    fn clip(&mut self, clip: &[BezierPath]) {
        self.line("0 XR");
        if clip.len() > 1 {
            self.line("*u");
        }
        for path in clip {
            self.points(path);
            ["h", "W", "n"].iter().for_each(|l| self.line(l));
        }
        if clip.len() > 1 {
            self.line("*U");
        }
    }

    fn path(&mut self, path: &AiPath) {
        if !path.operators.is_empty() || path.repeater.is_some() {
            self.group(&flat::drawn(path));
            return;
        }
        let parts = flat::parts(path);
        if let [one] = parts.as_slice() {
            self.object(one, path.name.as_deref());
            return;
        }
        // More than one fill and one stroke: these are objects of their own, in a group.
        self.line("u");
        for part in parts.iter().rev() {
            self.object(part, None);
        }
        self.line("U");
        self.dictionary(path.name.as_deref(), None);
        if path.opacity == 1.0 && path.blend == BlendMode::Normal {
            self.line("9 () XW");
        } else {
            self.seen(path.opacity, path.blend, false);
        }
    }

    /// One object: outlines, at most a fill and a stroke on it.
    fn object(&mut self, look: &Look<'_>, name: Option<&str>) {
        let fill = look.fill.map(|(brush, _)| brush);
        let stroke = look.stroke.as_ref().map(|(brush, _)| *brush);
        self.line("0 O");
        if let Some(Brush::Solid(c)) = fill {
            self.color(c, "Xa");
        }
        self.line("0 R");
        if let Some(Brush::Solid(c)) = stroke {
            self.color(c, "XA");
        }
        let (blend, opacity) = (blend_number(look.blend), number(look.opacity));
        self.line(&format!("{blend} {opacity} 0 0 0 Xy"));
        if let Some((_, style)) = &look.stroke {
            self.stroke_style(style);
        }
        let even_odd = look.fill.is_some_and(|(_, rule)| rule == FillRule::EvenOdd);
        self.line(if even_odd { "1 XR" } else { "0 XR" });
        let compound = look.subpaths.len() > 1;
        if compound {
            self.line("*u");
        }
        // Where its gradients are, by what they are on.
        let mut gradients = Vec::new();
        if let Some(Brush::Gradient(g)) = fill {
            gradients.extend(self.gradient(g, &look.subpaths, None));
        }
        if let (Some(Brush::Gradient(g)), Some((_, style))) = (stroke, &look.stroke) {
            gradients.extend(self.gradient(g, &look.subpaths, Some(style)));
        }
        for path in look.subpaths.iter() {
            self.points(path);
            gradients.iter().for_each(|l| self.line(l));
            let paint = match (fill.is_some(), stroke.is_some()) {
                (true, true) => "b",
                (true, false) => "f",
                (false, true) => "s",
                (false, false) => "n",
            };
            // (Capital letters leave the path open.)
            match path.closed {
                true => self.line(paint),
                false => self.line(&paint.to_uppercase()),
            }
            if !gradients.is_empty() {
                let gradient = |b: Option<&Brush>| matches!(b, Some(Brush::Gradient(_)));
                self.line(match gradient(stroke) {
                    true => "2 BB",
                    false => "0 BB",
                });
            }
        }
        if compound {
            self.line("*U");
        }
        self.dictionary(name, None);
    }

    fn color(&mut self, color: &[f32; 4], op: &str) {
        let [r, g, b, _] = color.map(|v| number(f64::from(v)));
        self.line(&format!("0 0 0 0 {r} {g} {b} {op}"));
    }

    fn stroke_style(&mut self, style: &StrokeStyle) {
        let cap = match style.cap {
            LineCap::Butt => 0,
            LineCap::Round => 1,
            LineCap::Projecting => 2,
        };
        let join = match style.join {
            LineJoin::Miter => 0,
            LineJoin::Round => 1,
            LineJoin::Bevel => 2,
        };
        // (Illustrator has room for three pairs.)
        let dashes = style.effective_dashes();
        let dashes: Vec<String> = dashes.into_iter().take(6).map(number).collect();
        let dashes = match dashes.is_empty() {
            true => String::new(),
            false => dashes.join(" ") + " ",
        };
        self.line(&format!(
            "{cap} J {join} j {} w {} M [{dashes}]{} d",
            number(style.width),
            number(style.miter_limit.max(1.0)),
            number(style.dash_offset),
        ));
    }

    /// `path` from its first point on; closed, it ends where it began.
    fn points(&mut self, path: &BezierPath) {
        let n = path.vertices.len();
        if n == 0 {
            return;
        }
        let [x, y] = self.at(path.vertices[0]);
        self.line(&format!("{x} {y} m"));
        let last = if path.closed { n } else { n - 1 };
        for i in 0..last {
            let (from, to) = (i, (i + 1) % n);
            let handle = |at: usize, all: &[[f64; 2]]| all.get(at).copied().unwrap_or_default();
            let (out, into) = (
                handle(from, &path.out_tangents),
                handle(to, &path.in_tangents),
            );
            let ([ax, ay], [bx, by]) = (path.vertices[from], path.vertices[to]);
            let [x, y] = self.at([bx, by]);
            if out == [0.0; 2] && into == [0.0; 2] {
                self.line(&format!("{x} {y} L"));
                continue;
            }
            let [cx, cy] = self.at([ax + out[0], ay + out[1]]);
            let [dx, dy] = self.at([bx + into[0], by + into[1]]);
            self.line(&format!("{cx} {cy} {dx} {dy} {x} {y} C"));
        }
    }

    /// What lays the gradient `g` on `subpaths`, or on their stroke.
    ///
    /// Illustrator says it by what it is on, as that is before a matrix: a straight one by how far
    /// that reaches in its direction, a round one by how far its middle is from the right and the
    /// lower side of the box around it. (What it drew comes after that, and is not looked at.)
    fn gradient(
        &mut self,
        g: &Gradient,
        subpaths: &[BezierPath],
        stroke: Option<&StrokeStyle>,
    ) -> Vec<String> {
        let name = self.ramp(g);
        let mut lines = vec![if stroke.is_some() { "1 Bb" } else { "Bb" }.to_owned()];
        let list = |m: Affine| m.as_coeffs().map(number).join(" ");
        // From the unit vector, or circle, to the page, y up in both.
        let to_page = Affine::translate((self.board.x, -self.board.y)) * UP;
        let mut on = BezPath::new();
        for path in subpaths {
            bae_vector::path::append_bezier(path, &mut on);
        }
        if let Some(style) = stroke {
            let options = kurbo::StrokeOpts::default();
            on = kurbo::stroke(on.iter(), &style.to_kurbo(), &options, 0.01);
        }
        match g.kind {
            GradientKind::Linear => {
                let (start, end) = g.linear_ends();
                let along = end - start;
                let level = Affine::rotate(-along.atan2());
                let area = (level * &on).bounding_box();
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
                let area = (g.transform.inverse() * &on).bounding_box();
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
                let canvas = Affine::translate(self.ruler + self.board);
                let matrix = list(canvas * g.transform * canvas.inverse());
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

    /// The name of the gradient with the colours of `g`.
    fn ramp(&mut self, g: &Gradient) -> String {
        let stops = flat::stops(g);
        let kind = match g.kind {
            GradientKind::Linear => GradientKind::Linear,
            GradientKind::Radial { .. } => GradientKind::Radial {
                highlight_length: 0.0,
                highlight_angle: 0.0,
            },
        };
        let mut key = vec![u32::from(kind != GradientKind::Linear)];
        for s in &stops {
            key.extend(s.color.map(f32::to_bits));
            key.extend([s.opacity as f32, s.at as f32].map(f32::to_bits));
        }
        let next = self.ramps.len();
        let at = *self.known.entry(key).or_insert(next);
        if at == next {
            let name = format!("BAE Gradient {}", at + 1);
            self.ramps.push((kind, stops, name));
        }
        self.ramps[at].2.clone()
    }

    fn text(&mut self, text: &AiText) {
        let document = crate::letters::document_of(text);
        let at = self.ruler + self.board + Vec2::new(text.position[0], text.position[1]);
        let [a, b, c, d, ..] = text.axes().as_coeffs();
        let on_path = text.path.as_ref().and_then(|on| {
            // Its curves are in the numbers of the canvas, not of the text.
            let to_canvas = Affine::translate(at) * text.axes();
            let line = to_canvas * bae_vector::path::to_bez_path(&on.path);
            on_path(&line, on)
        });
        let path = on_path.is_some();
        let index = self.texts.len();
        self.texts.push(IllustratorText {
            document,
            position: if path { [0.0; 2] } else { [at.x, at.y] },
            axes: match path {
                true => [[1.0, 0.0], [0.0, 1.0]],
                false => [[a, b], [c, d]],
            },
            on_path,
            unread: Vec::new(),
        });
        for line in ["/AI11Text :", "0 /FreeUndo ,", "0 /FrameIndex ,"] {
            self.line(line);
        }
        self.line(&format!("{index} /StoryIndex ,"));
        for line in ["2 /TextAntialiasing ,", ";", ""] {
            self.line(line);
        }
        let words = || text.text.split(['\r', '\n']).next().unwrap_or_default();
        self.dictionary(text.name.as_deref().or_else(|| Some(words())), None);
        self.seen(text.opacity, text.blend, false);
    }

    fn image(&mut self, image: &AiImage) {
        let Some(pixels) = &image.pixels else {
            return;
        };
        let [w, h] = image.size.map(|v| v as usize);
        if pixels.len() != w * h * 4 || w * h == 0 {
            return;
        }
        let to_page = Affine::translate((self.board.x, -self.board.y)) * UP;
        let [a, b, c, d, x, y] = (to_page * image.to_board).as_coeffs();
        let place = [a, b, -c, -d, x, y].map(number).join(" ");
        let (blend, opacity) = (blend_number(image.blend), number(image.opacity));
        self.line(&format!("{blend} {opacity} 0 0 0 Xy"));
        self.line("%AI5_File:");
        self.line("%AI5_BeginRaster");
        let name = image.name.as_deref().unwrap_or("Image");
        self.line(&format!("({}.png) 1 XG", string(name)));
        self.line("/DeviceRGB XN");
        self.line(&format!("[ {place} ] {w} {h} 0 Xh"));
        self.line(&format!(
            "[ {place} ] 0 0 {w} {h} {w} {h} 8 3 1 17 1 0 4 4 0 0"
        ));
        // (The operator and the end of its line are counted, the opacities are not.)
        self.line(&format!("%%BeginData: {}", w * h * 3 + 3));
        self.line("XI");
        let all = pixels.as_chunks::<4>().0;
        self.out.reserve(w * h * 4);
        self.out.extend(all.iter().flat_map(|p| [p[0], p[1], p[2]]));
        self.out.extend(all.iter().map(|p| p[3]));
        self.out.push(b'\r');
        self.line("%%EndData");
        self.line("%AI5_EndRaster");
        self.line("N");
        self.dictionary(Some(name), None);
    }

    /// The name of what has just ended, and its opacity mask.
    fn dictionary(&mut self, name: Option<&str>, mask: Option<&AiMask>) {
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        if name.is_none() && mask.is_none() {
            return;
        }
        // (What draws a mask is in comments already, and so is what is said of it.)
        let begin = if self.masking { "" } else { "%_" };
        self.line(&format!("{begin}/ArtDictionary :"));
        if let Some(name) = name {
            let id = self.names.of(name);
            self.line(&format!("{begin}/XMLUID : ({id}) ; (AI10_ArtUID) ,"));
        }
        // (A mask in a mask is one too many for Illustrator.)
        if let Some(mask) = mask.filter(|_| !self.masking) {
            self.line("%_/Mask :");
            self.line("%_1 /Bool (Clipping) ,");
            self.line(&format!("%_{} /Bool (Inverted) ,", u8::from(mask.inverted)));
            self.line("%_0 /Bool (Disabled) ,");
            self.line("%_X=");
            self.masking = true;
            self.line("u");
            for item in mask.items.iter().rev() {
                self.item(item);
            }
            self.line("U");
            self.line("9 () XW");
            self.masking = false;
            self.line("%_X+");
            self.line("%_ (Art) ,");
            self.line("%_1 /Bool (Linked) ,");
            self.line("%_; (AI9_Mask) ,");
        }
        self.line(&format!("{begin};"));
        self.line(begin);
    }
}

/// The names of a document's objects as Illustrator writes them, names of XML: each only once.
#[derive(Default)]
pub(crate) struct Ids(HashSet<String>);

impl Ids {
    /// The document has an object with this one already.
    pub fn taken(&mut self, id: &str) {
        self.0.insert(id.to_owned());
    }

    pub fn of(&mut self, name: &str) -> String {
        let id = written(name);
        if self.0.insert(id.clone()) {
            return id;
        }
        // (It has a number of 38 digits there, and shows the name without it.)
        let number = self.0.len();
        let id = format!("{id}_{number:038}_");
        self.0.insert(id.clone());
        id
    }
}

/// The line a text runs along, as the text engine has it.
fn on_path(line: &BezPath, on: &crate::doc::AiTextPath) -> Option<TextOnPath> {
    use bae_vector::kurbo::{ParamCurveArclen as _, PathSeg};
    let segments: Vec<PathSeg> = line.segments().collect();
    let curves = segments.iter().map(|s| {
        let c = s.to_cubic();
        [
            c.p0.x, c.p0.y, c.p1.x, c.p1.y, c.p2.x, c.p2.y, c.p3.x, c.p3.y,
        ]
    });
    let curves: Vec<[f64; 8]> = curves.collect();
    if curves.is_empty() {
        return None;
    }
    let lengths: Vec<f64> = segments.iter().map(|s| s.arclen(1e-3)).collect();
    let all: f64 = lengths.iter().sum();
    // Where `length` along it is: the number of the curve, and how far on that.
    let at = |length: f64| {
        let mut rest = length.clamp(0.0, all);
        for (i, one) in lengths.iter().enumerate() {
            if rest <= *one {
                let on = segments[i].inv_arclen(rest, 1e-3);
                return i as f64 + on;
            }
            rest -= one;
        }
        lengths.len() as f64
    };
    let scale = all / line.perimeter(1e-3).max(1e-9);
    let [first, last] = on.margins.map(|m| m * scale);
    // Another way round, the text begins at the path's other end.
    let range = match on.reversed {
        true => [at(-last), at(all - first)],
        false => [at(first), at(all + last)],
    };
    Some(TextOnPath {
        curves,
        range,
        flipped: on.reversed,
    })
}

fn blend_number(blend: BlendMode) -> usize {
    BLENDS.iter().position(|b| *b == blend).unwrap_or(0)
}

/// `name` as an identifier of XML, which Illustrator shows as the name: `_` is a space, what
/// these cannot have is `_x28_`.
fn written(name: &str) -> String {
    // Letters that such names may have; Illustrator takes any other for the end of the data.
    let letter = |c: char| {
        c.is_ascii_alphanumeric()
            || matches!(c, '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{FF}')
            || matches!(c, '\u{3041}'..='\u{3094}' | '\u{30A1}'..='\u{30FA}')
            || matches!(c, '\u{4E00}'..='\u{9FA5}' | '\u{AC00}'..='\u{D7A3}')
    };
    let mut out = String::with_capacity(name.len());
    for (i, c) in name.trim().chars().enumerate() {
        match c {
            ' ' if i > 0 => out.push('_'),
            c if letter(c) && !(i == 0 && c.is_ascii_digit()) => out.push(c),
            '-' | '.' | ':' if i > 0 => out.push(c),
            c => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    let _ = write!(out, "_x{unit:02X}_");
                }
            }
        }
    }
    out
}

/// What is between the brackets of a string.
pub(super) fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '(' | ')' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// `v` with six digits after the point, none of them for nothing.
pub(crate) fn number(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let rounded = (v * 1e6).round() / 1e6;
    if rounded == rounded.trunc() && rounded.abs() < 1e15 {
        // (No minus before a zero.)
        return (rounded as i64).to_string();
    }
    let text = format!("{rounded:.6}");
    text.trim_end_matches('0').to_owned()
}

/// ASCII85 with its end mark.
fn ascii85(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() * 5 / 4 + 8);
    for group in data.chunks(4) {
        let mut four = [0; 4];
        four[..group.len()].copy_from_slice(group);
        let mut v = u32::from_be_bytes(four);
        if v == 0 && group.len() == 4 {
            out.push('z');
            continue;
        }
        let mut five = [b'!'; 5];
        for digit in five.iter_mut().rev() {
            *digit = b'!' + (v % 85) as u8;
            v /= 85;
        }
        out.extend(five[..=group.len()].iter().map(|b| char::from(*b)));
    }
    out.push_str("~>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short() {
        let all = [
            0.0,
            -0.0,
            12.0,
            -3.5,
            0.1 + 0.2,
            1e-9,
            -1e-9,
            1_234.567_891_23,
        ];
        assert_eq!(
            all.map(number),
            ["0", "0", "12", "-3.5", "0.3", "0", "0", "1234.567891"]
        );
        assert_eq!(number(f64::NAN), "0");
    }

    #[test]
    fn names_come_back() {
        for name in [
            "Star (1)",
            "a_b  c",
            "1st",
            "图层 1",
            "x:y.z-w",
            "50% “好”",
            "é",
        ] {
            let id = written(name);
            assert!(!id.contains([' ', '(', ')', '\\']), "{id}");
            assert_eq!(super::super::plain_name(&id).as_deref(), Some(name));
        }
        let mut ids = Ids::default();
        let [a, b] = [ids.of("same"), ids.of("same")];
        assert_ne!(a, b);
        assert_eq!(super::super::plain_name(&b).as_deref(), Some("same"));
    }

    #[test]
    fn ascii85_is_read_back() {
        for n in 0..12 {
            let data: Vec<u8> = (0..n).map(|v: u8| v.wrapping_mul(37)).collect();
            let packed = ascii85(&data);
            let read = crate::pdf::file::ascii85(packed.trim_end_matches("~>").as_bytes());
            assert_eq!(read.ok().as_deref(), Some(&data[..]), "{packed}");
        }
        assert_eq!(ascii85(&[0; 4]), "z~>");
    }
}
