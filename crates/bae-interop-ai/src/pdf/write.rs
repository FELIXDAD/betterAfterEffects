//! Writes a PDF: a page for each artboard that every program shows alike, and Illustrator's own
//! data beside it, which is what Illustrator opens: the layers, the names, the texts.
//!
//! On the page letters are outlines: it needs no font, and none is in the file.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;

use bae_model::BezierPath;
use bae_vector::kurbo::{self, Affine, Rect, Shape as _};
use bae_vector::{
    BlendMode, Brush, FillRule, Gradient, GradientKind, LineCap, LineJoin, StrokeStyle,
};

use super::deflate;
use crate::doc::{AiDocument, AiGroup, AiImage, AiItem, AiMask, AiPath};
use crate::flat::{self, Look, Stop};
use crate::native::{extent, number, write_native};

/// Illustrator's own data are in pieces of this size.
const PIECE: usize = 65_536;

/// `doc` as a PDF that Illustrator opens as its own.
pub fn write_pdf(doc: &AiDocument) -> Vec<u8> {
    write_pdf_with(write_native(doc), || doc)
}

/// The same with `own`, Illustrator's own data of what `doc` shows to everybody else. (These can be
/// very large: they are gone before that is made.)
pub(crate) fn write_pdf_with<D: Borrow<AiDocument>>(
    own: Vec<u8>,
    doc: impl FnOnce() -> D,
) -> Vec<u8> {
    let mut file = File::default();
    let first = [file.next(), file.next(), file.next()];
    let native = native_data(&mut file, &own);
    drop(own);
    write(file, first, doc().borrow(), native)
}

/// The same without what only Illustrator reads: beside its own data on the clipboard.
pub fn write_plain_pdf(doc: &AiDocument) -> Vec<u8> {
    let mut file = File::default();
    let first = [file.next(), file.next(), file.next()];
    write(file, first, doc, None)
}

/// `native`: the number of Illustrator's own data.
fn write(
    mut file: File,
    [catalog, pages, resources]: [usize; 3],
    doc: &AiDocument,
    native: Option<usize>,
) -> Vec<u8> {
    let mut groups = Vec::new();
    let mut kids = Vec::new();
    let mut resources_of = Resources::default();
    for board in &doc.artboards {
        let [w, h] = board.size;
        let mut page = Page {
            file: &mut file,
            shared: &mut resources_of,
            resources,
            // The artboard's numbers go down.
            base: Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, h]),
            out: String::new(),
        };
        page.line(&format!("1 0 0 -1 0 {} cm", number(h)));
        for layer in board.layers.iter().rev() {
            let id = page.file.add(format!(
                "<< /Type /OCG /Name {} /Intent [ /View /Design ] >>",
                text(&layer.name)
            ));
            let name = page.shared.name("MC", &format!("{id} 0 R"));
            groups.push((id, layer.visible, layer.locked));
            page.line(&format!("/OC /{name} BDC"));
            page.items(&layer.items);
            page.line("EMC");
        }
        let content = std::mem::take(&mut page.out);
        let content = file.stream("", content.as_bytes());
        let private = native.map_or(String::new(), |id| {
            format!(
                "/LastModified ({DATE}) /PieceInfo << /Illustrator << /LastModified ({DATE}) \
                 /Private {id} 0 R >> >> "
            )
        });
        let area = [0.0, 0.0, w, h].map(number).join(" ");
        kids.push(file.add(format!(
            "<< /Type /Page /Parent {pages} 0 R /MediaBox [ {area} ] /CropBox [ {area} ] \
             /TrimBox [ {area} ] /Contents {content} 0 R /Resources {resources} 0 R \
             /Group << /S /Transparency /CS /DeviceRGB /I true /K false >> {private}>>"
        )));
    }
    let profile = bae_interop_ae::color_profile("sRGB IEC61966-2.1").unwrap_or_default();
    let profile = file.stream("/N 3 /Alternate /DeviceRGB ", &profile);
    file.put(resources, resources_of.dictionary(profile));
    let refs = |ids: &mut dyn Iterator<Item = usize>| {
        ids.map(|id| format!("{id} 0 R"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    // (The topmost layer comes first there.)
    let order = refs(&mut groups.iter().rev().map(|g| g.0));
    let off = refs(&mut groups.iter().filter(|g| !g.1).map(|g| g.0));
    let locked = refs(&mut groups.iter().filter(|g| g.2).map(|g| g.0));
    file.put(
        catalog,
        format!(
            "<< /Type /Catalog /Pages {pages} 0 R /OCProperties << /OCGs [ {order} ] \
             /D << /Order [ {order} ] /OFF [ {off} ] /Locked [ {locked} ] >> >> >>"
        ),
    );
    let count = kids.len();
    let kids = refs(&mut kids.into_iter());
    file.put(
        pages,
        format!("<< /Type /Pages /Kids [ {kids} ] /Count {count} >>"),
    );
    let info = file.add(format!(
        "<< /Title {} /Creator (betterAfterEffects) /Producer (betterAfterEffects) >>",
        text(&doc.name)
    ));
    file.finish(catalog, info)
}

/// (When it was made is nobody's business but the file system's.)
const DATE: &str = "D:20000101000000Z";

/// Illustrator's own data as it keeps them in a PDF.
fn native_data(file: &mut File, data: &[u8]) -> Option<usize> {
    let mark = b"%%EndComments";
    let head = data.windows(mark.len()).position(|w| w == mark)? + mark.len() + 1;
    let meta = file.stream("", &data[..head]);
    let mut pieces = Pieces {
        file,
        piece: Vec::with_capacity(PIECE),
        ids: Vec::new(),
    };
    pieces.add(b"%AI12_CompressedData");
    deflate::all(data, |packed| pieces.add(&packed));
    let ids = pieces.end();
    let count = ids.len();
    let mut parts = String::new();
    for (i, id) in ids.into_iter().enumerate() {
        let _ = write!(parts, "/AIPrivateData{} {id} 0 R ", i + 1);
    }
    Some(file.add(format!(
        "<< /AIMetaData {meta} 0 R {parts}/ContainerVersion 12 /CreatorVersion 24 \
         /NumBlock {count} /RoundtripStreamType 1 /RoundtripVersion 24 >>"
    )))
}

/// Bytes that come one after the other as objects of a file.
struct Pieces<'f> {
    file: &'f mut File,
    piece: Vec<u8>,
    ids: Vec<usize>,
}

impl Pieces<'_> {
    fn add(&mut self, mut more: &[u8]) {
        while !more.is_empty() {
            let count = more.len().min(PIECE - self.piece.len());
            self.piece.extend_from_slice(&more[..count]);
            more = &more[count..];
            if self.piece.len() == PIECE {
                self.put();
            }
        }
    }

    fn put(&mut self) {
        self.ids.push(self.file.raw("", &self.piece));
        self.piece.clear();
    }

    fn end(mut self) -> Vec<usize> {
        if !self.piece.is_empty() {
            self.put();
        }
        self.ids
    }
}

fn deflated(data: &[u8]) -> Vec<u8> {
    let level = flate2::Compression::fast();
    let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), level);
    // (Memory takes all there is.)
    let _ = packer.write_all(data);
    packer.finish().unwrap_or_default()
}

/// A string of a PDF.
fn text(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for unit in s.encode_utf16() {
        let _ = write!(out, "{unit:04X}");
    }
    out.push('>');
    out
}

/// The objects of a file.
#[derive(Default)]
struct File {
    /// The one with the number `n` is at `n - 1`.
    objects: Vec<Vec<u8>>,
}

impl File {
    /// The number of an object that is still to be put.
    fn next(&mut self) -> usize {
        self.objects.push(Vec::new());
        self.objects.len()
    }

    fn put(&mut self, id: usize, body: String) {
        self.objects[id - 1] = body.into_bytes();
    }

    fn add(&mut self, body: String) -> usize {
        self.objects.push(body.into_bytes());
        self.objects.len()
    }

    /// A stream with `entries` in its dictionary, packed.
    fn stream(&mut self, entries: &str, data: &[u8]) -> usize {
        let entries = format!("/Filter /FlateDecode {entries}");
        self.raw(&entries, &deflated(data))
    }

    fn raw(&mut self, entries: &str, data: &[u8]) -> usize {
        let mut body = format!("<< {entries}/Length {} >>\nstream\n", data.len()).into_bytes();
        let end = b"\nendstream";
        body.reserve_exact(data.len() + end.len());
        body.extend_from_slice(data);
        body.extend_from_slice(end);
        self.objects.push(body);
        self.objects.len()
    }

    fn finish(self, root: usize, info: usize) -> Vec<u8> {
        let size: usize = self.objects.iter().map(|body| body.len() + 40).sum();
        let mut out = Vec::with_capacity(size + 1024);
        out.extend_from_slice(b"%PDF-1.6\n%\xE2\xE3\xCF\xD3\n");
        let mut places = Vec::with_capacity(self.objects.len());
        for (i, body) in self.objects.into_iter().enumerate() {
            places.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(&body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let table = out.len();
        let size = places.len() + 1;
        let mut end = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for place in places {
            let _ = writeln!(end, "{place:010} 00000 n ");
        }
        let _ = write!(
            end,
            "trailer\n<< /Size {size} /Root {root} 0 R /Info {info} 0 R >>\n\
             startxref\n{table}\n%%EOF\n"
        );
        out.extend_from_slice(end.as_bytes());
        out
    }
}

/// What the pages and everything in them draw with, by kind and name.
#[derive(Default)]
struct Resources {
    /// Kind (`GS`, `Sh`, `Pa`, `Fm`, `Im`, `MC`) and what it is: its name.
    known: HashMap<(&'static str, String), String>,
    named: Vec<(&'static str, String, String)>,
}

impl Resources {
    /// The name `what` has, the same each time.
    fn name(&mut self, kind: &'static str, what: &str) -> String {
        if let Some(name) = self.known.get(&(kind, what.to_owned())) {
            return name.clone();
        }
        let name = format!("{kind}{}", self.named.len());
        self.known.insert((kind, what.to_owned()), name.clone());
        self.named.push((kind, name.clone(), what.to_owned()));
        name
    }

    /// `profile`: what the colours are by.
    fn dictionary(&self, profile: usize) -> String {
        let mut out = format!("<< /ColorSpace << /DefaultRGB [ /ICCBased {profile} 0 R ] >> ");
        for (key, kinds) in [
            ("ExtGState", &["GS"][..]),
            ("Shading", &["Sh"]),
            ("Pattern", &["Pa"]),
            ("XObject", &["Fm", "Im"]),
            ("Properties", &["MC"]),
        ] {
            let _ = write!(out, "/{key} << ");
            for (_, name, what) in self.named.iter().filter(|(k, ..)| kinds.contains(k)) {
                let _ = write!(out, "/{name} {what} ");
            }
            out.push_str(">> ");
        }
        out.push_str(">>");
        out
    }
}

/// What a page, or a drawing in it, says so far.
struct Page<'f> {
    file: &'f mut File,
    shared: &'f mut Resources,
    /// The number of the dictionary all of them share.
    resources: usize,
    /// From the numbers of the artboard to those this began with, which patterns go by.
    base: Affine,
    out: String,
}

fn blend_name(blend: BlendMode) -> &'static str {
    match blend {
        BlendMode::Multiply => "Multiply",
        BlendMode::Screen => "Screen",
        BlendMode::Overlay => "Overlay",
        BlendMode::SoftLight => "SoftLight",
        BlendMode::HardLight => "HardLight",
        BlendMode::ColorDodge => "ColorDodge",
        BlendMode::ColorBurn => "ColorBurn",
        BlendMode::Darken => "Darken",
        BlendMode::Lighten => "Lighten",
        BlendMode::Difference => "Difference",
        BlendMode::Exclusion => "Exclusion",
        BlendMode::Hue => "Hue",
        BlendMode::Saturation => "Saturation",
        BlendMode::Color => "Color",
        BlendMode::Luminosity => "Luminosity",
        _ => "Normal",
    }
}

fn matrix(m: Affine) -> String {
    m.as_coeffs().map(number).join(" ")
}

impl Page<'_> {
    fn line(&mut self, line: &str) {
        self.out.push_str(line);
        self.out.push('\n');
    }

    /// `items`, given the topmost first.
    fn items(&mut self, items: &[AiItem]) {
        items.iter().rev().for_each(|i| self.item(i));
    }

    fn item(&mut self, item: &AiItem) {
        match item {
            AiItem::Group(g) if !g.hidden => self.group(g),
            AiItem::Path(p) if !p.hidden => self.path(p),
            AiItem::Text(t) if !t.hidden => self.group(&crate::letters::outlined(t)),
            AiItem::Image(i) if !i.hidden => self.image(i),
            _ => {}
        }
    }

    fn group(&mut self, g: &AiGroup) {
        self.line("q");
        for clip in g.clip.iter().chain(&g.clips) {
            self.clip(clip);
        }
        let plain = g.opacity == 1.0 && g.blend == BlendMode::Normal && !g.isolated;
        if plain && g.mask.is_none() {
            self.items(&g.items);
        } else {
            self.state(g.opacity, g.blend, g.mask.as_deref());
            let form = self.form(&g.items, true);
            self.line(&format!("/{form} Do"));
        }
        self.line("Q");
    }

    /// `items` as a drawing of its own, for all of it to be seen through at once.
    fn form(&mut self, items: &[AiItem], isolated: bool) -> String {
        let content = self.drawing(&mut |page| page.items(items));
        let area = items.iter().filter_map(|i| extent(i, true));
        let area = area.reduce(|a, b| a.union(b)).unwrap_or_default();
        self.put_form(content, "DeviceRGB", isolated, area)
    }

    /// What `draw` draws. It is not in the file yet: what is around it is said with it.
    fn drawing(&mut self, draw: &mut dyn FnMut(&mut Page<'_>)) -> String {
        let mut page = Page {
            file: self.file,
            shared: self.shared,
            resources: self.resources,
            base: Affine::IDENTITY,
            out: String::new(),
        };
        draw(&mut page);
        page.out
    }

    fn put_form(&mut self, content: String, space: &str, isolated: bool, area: Rect) -> String {
        let id = self.form_object(content, space, isolated, area);
        self.shared.name("Fm", &format!("{id} 0 R"))
    }

    fn form_object(&mut self, content: String, space: &str, isolated: bool, area: Rect) -> usize {
        // (Letters may be wider than they say they are.)
        let area = area.inflate(area.height() + 10.0, area.height() + 10.0);
        let area = [area.x0, area.y0, area.x1, area.y1].map(number).join(" ");
        let entries = format!(
            "/Type /XObject /Subtype /Form /BBox [ {area} ] /Resources {} 0 R \
             /Group << /S /Transparency /CS /{space} /I {isolated} /K false >> ",
            self.resources
        );
        self.file.stream(&entries, content.as_bytes())
    }

    /// How what comes next is seen.
    fn state(&mut self, opacity: f64, blend: BlendMode, mask: Option<&AiMask>) {
        let opacity = number(opacity);
        let mut state = format!(
            "<< /Type /ExtGState /ca {opacity} /CA {opacity} /BM /{} /AIS false ",
            blend_name(blend)
        );
        if let Some(mask) = mask {
            let area = mask.items.iter().filter_map(|i| extent(i, true));
            let area = area.reduce(|a, b| a.union(b)).unwrap_or_default();
            let content = self.drawing(&mut |page| page.items(&mask.items));
            let id = self.form_object(content, "DeviceRGB", true, area);
            // (What is dark shows then what is light hid.)
            let turned = match mask.inverted {
                true => "/TR << /FunctionType 2 /Domain [ 0 1 ] /C0 [ 1 ] /C1 [ 0 ] /N 1 >> ",
                false => "",
            };
            let _ = write!(
                state,
                "/SMask << /Type /Mask /S /Luminosity /G {id} 0 R /BC [ 0 0 0 ] {turned}>> "
            );
        }
        state.push_str(">>");
        let name = self.shared.name("GS", &state);
        self.line(&format!("/{name} gs"));
    }

    fn clip(&mut self, clip: &[BezierPath]) {
        clip.iter().for_each(|p| self.points(p));
        self.line("W n");
    }

    fn points(&mut self, path: &BezierPath) {
        let bez = bae_vector::path::to_bez_path(path);
        self.bez(&bez);
    }

    fn bez(&mut self, path: &kurbo::BezPath) {
        use kurbo::PathEl;
        let mut last = kurbo::Point::ZERO;
        for el in path.elements() {
            let xy = |p: kurbo::Point| format!("{} {}", number(p.x), number(p.y));
            match *el {
                PathEl::MoveTo(p) => self.line(&format!("{} m", xy(p))),
                PathEl::LineTo(p) => self.line(&format!("{} l", xy(p))),
                PathEl::CurveTo(a, b, p) => {
                    self.line(&format!("{} {} {} c", xy(a), xy(b), xy(p)));
                }
                PathEl::QuadTo(q, p) => {
                    let (a, b) = (last.lerp(q, 2.0 / 3.0), p.lerp(q, 2.0 / 3.0));
                    self.line(&format!("{} {} {} c", xy(a), xy(b), xy(p)));
                }
                PathEl::ClosePath => self.line("h"),
            }
            last = el.end_point().unwrap_or(last);
        }
    }

    fn path(&mut self, path: &AiPath) {
        if !path.operators.is_empty() || path.repeater.is_some() {
            self.group(&flat::drawn(path));
            return;
        }
        let parts = flat::parts(path);
        if let [one] = parts.as_slice() {
            self.look(one);
            return;
        }
        let through = path.opacity < 1.0 || path.blend != BlendMode::Normal;
        if !through {
            parts.iter().rev().for_each(|p| self.look(p));
            return;
        }
        let all = AiItem::Path(AiPath {
            opacity: 1.0,
            blend: BlendMode::Normal,
            ..path.clone()
        });
        let mut group = AiGroup::new(None);
        (group.opacity, group.blend) = (path.opacity, path.blend);
        group.items = vec![all];
        self.group(&group);
    }

    fn look(&mut self, look: &Look<'_>) {
        if look.fill.is_none() && look.stroke.is_none() {
            return;
        }
        let through = look.opacity < 1.0 || look.blend != BlendMode::Normal;
        self.line("q");
        if through {
            self.state(look.opacity, look.blend, None);
        }
        if through && look.fill.is_some() && look.stroke.is_some() {
            // The stroke hides the fill under it first.
            let content = self.drawing(&mut |page| page.paints(look));
            let form = self.put_form(content, "DeviceRGB", true, area_of(look));
            self.line(&format!("/{form} Do"));
        } else {
            self.paints(look);
        }
        self.line("Q");
    }

    fn paints(&mut self, look: &Look<'_>) {
        let rule = |rule: FillRule| match rule {
            FillRule::NonZero => "",
            FillRule::EvenOdd => "*",
        };
        let solid = |c: &[f32; 4]| {
            let [r, g, b, _] = c.map(|v| number(f64::from(v)));
            format!("{r} {g} {b}")
        };
        // Both in one go, as one object.
        if let (Some((Brush::Solid(fill), r)), Some((Brush::Solid(line), style))) =
            (&look.fill, &look.stroke)
        {
            self.line(&format!("{} rg {} RG", solid(fill), solid(line)));
            self.stroke_style(style);
            look.subpaths.iter().for_each(|p| self.points(p));
            self.line(&format!("B{}", rule(*r)));
            return;
        }
        if let Some((brush, r)) = &look.fill {
            match brush {
                Brush::Solid(c) => {
                    self.line(&format!("{} rg", solid(c)));
                    look.subpaths.iter().for_each(|p| self.points(p));
                    self.line(&format!("f{}", rule(*r)));
                }
                Brush::Gradient(g) => {
                    self.line("q");
                    look.subpaths.iter().for_each(|p| self.points(p));
                    self.line(&format!("W{} n", rule(*r)));
                    self.through(g, area_of(look));
                    self.line(&format!("{} cm", matrix(g.transform)));
                    let shading = self.shading(g, false);
                    self.line(&format!("/{shading} sh"));
                    self.line("Q");
                }
            }
        }
        if let Some((brush, style)) = &look.stroke {
            self.line("q");
            match brush {
                Brush::Solid(c) => self.line(&format!("{} RG", solid(c))),
                Brush::Gradient(g) => {
                    self.through(g, area_of(look));
                    let shading = shading(g, false);
                    let pattern = format!(
                        "<< /Type /Pattern /PatternType 2 /Matrix [ {} ] /Shading {shading} >>",
                        matrix(self.base * g.transform)
                    );
                    let name = self.shared.name("Pa", &pattern);
                    self.line(&format!("/Pattern CS /{name} SCN"));
                }
            }
            self.stroke_style(style);
            look.subpaths.iter().for_each(|p| self.points(p));
            self.line("S");
            self.line("Q");
        }
    }

    /// Where the colours of `g` let through what is below, what comes next does.
    fn through(&mut self, g: &Gradient, area: Rect) {
        if !flat::is_clear(g) {
            return;
        }
        let content = self.drawing(&mut |page| {
            page.line(&format!("{} cm", matrix(g.transform)));
            let shading = page.shading(g, true);
            page.line(&format!("/{shading} sh"));
        });
        let id = self.form_object(content, "DeviceGray", true, area);
        let state =
            format!("<< /Type /ExtGState /SMask << /Type /Mask /S /Luminosity /G {id} 0 R >> >>");
        let name = self.shared.name("GS", &state);
        self.line(&format!("/{name} gs"));
    }

    /// `greys`: how opaque its colours are, instead of these.
    fn shading(&mut self, g: &Gradient, greys: bool) -> String {
        self.shared.name("Sh", &shading(g, greys))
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
        let dashes = style.effective_dashes().into_iter().map(number);
        let dashes = dashes.collect::<Vec<_>>().join(" ");
        self.line(&format!(
            "{} w {cap} J {join} j {} M [ {dashes} ] {} d",
            number(style.width),
            number(style.miter_limit.max(1.0)),
            number(if dashes.is_empty() {
                0.0
            } else {
                style.dash_offset
            }),
        ));
    }

    fn image(&mut self, image: &AiImage) {
        let Some(pixels) = &image.pixels else {
            return;
        };
        let [w, h] = image.size.map(|v| v as usize);
        if pixels.len() != w * h * 4 || w * h == 0 {
            return;
        }
        let all = pixels.as_chunks::<4>().0;
        let opaque = all.iter().all(|p| p[3] == 255);
        let format =
            format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /BitsPerComponent 8 ");
        let mask = (!opaque).then(|| {
            let greys: Vec<u8> = all.iter().map(|p| p[3]).collect();
            let entries = format!("{format}/ColorSpace /DeviceGray ");
            self.file.stream(&entries, &greys)
        });
        let mask = mask.map_or(String::new(), |id| format!("/SMask {id} 0 R "));
        let colors: Vec<u8> = all.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        let entries = format!("{format}/ColorSpace /DeviceRGB {mask}");
        let id = self.file.stream(&entries, &colors);
        let name = self.shared.name("Im", &format!("{id} 0 R"));
        self.line("q");
        image.clips.iter().for_each(|c| self.clip(c));
        self.state(image.opacity, image.blend, None);
        // (The unit square, whose top is the image's first row.)
        let [w, h] = [w as f64, h as f64];
        let unit = image.to_board * Affine::new([w, 0.0, 0.0, -h, 0.0, h]);
        self.line(&format!("{} cm /{name} Do", matrix(unit)));
        self.line("Q");
    }
}

fn area_of(look: &Look<'_>) -> Rect {
    let wide = look.stroke.as_ref().map_or(0.0, |(_, s)| s.outset());
    let bounds = |p: &BezierPath| bae_vector::path::to_bez_path(p).bounding_box();
    let all = look.subpaths.iter().map(bounds);
    let all = all.reduce(|a, b| a.union(b)).unwrap_or_default();
    all.inflate(wide, wide)
}

/// The dictionary of `g`, before its own matrix.
fn shading(g: &Gradient, greys: bool) -> String {
    let (kind, coords) = match g.kind {
        GradientKind::Linear => (2, vec![g.start.x, g.start.y, g.end.x, g.end.y]),
        GradientKind::Radial {
            highlight_length,
            highlight_angle,
        } => {
            let to_end = g.end - g.start;
            let turn = Affine::rotate(highlight_angle.to_radians());
            let light = turn * (to_end * (highlight_length / 100.0)).to_point();
            let focus = g.start + light.to_vec2();
            let radius = to_end.hypot();
            (3, vec![focus.x, focus.y, 0.0, g.start.x, g.start.y, radius])
        }
    };
    let coords = coords.into_iter().map(number).collect::<Vec<_>>().join(" ");
    let space = if greys { "DeviceGray" } else { "DeviceRGB" };
    format!(
        "<< /ShadingType {kind} /ColorSpace /{space} /Coords [ {coords} ] \
         /Extend [ true true ] /Function {} >>",
        function(&flat::stops(g), greys)
    )
}

/// The colours from 0 to 1.
fn function(stops: &[Stop], greys: bool) -> String {
    let color = |s: &Stop| match greys {
        true => number(s.opacity),
        false => s.color.map(|v| number(f64::from(v))).join(" "),
    };
    let mut parts = Vec::new();
    let mut ends = Vec::new();
    let mut at = 0.0;
    let mut add = |a: &Stop, b: &Stop, end: f64| {
        // (No piece may be without a length.)
        if end - at < 1e-5 {
            return;
        }
        at = end;
        ends.push(number(end));
        parts.push(format!(
            "<< /FunctionType 2 /Domain [ 0 1 ] /C0 [ {} ] /C1 [ {} ] /N 1 >>",
            color(a),
            color(b)
        ));
    };
    let (first, last) = (&stops[0], &stops[stops.len() - 1]);
    add(first, first, first.at);
    for pair in stops.windows(2) {
        add(&pair[0], &pair[1], pair[1].at);
    }
    add(last, last, 1.0);
    ends.pop();
    let encode = ["0 1"].repeat(parts.len()).join(" ");
    format!(
        "<< /FunctionType 3 /Domain [ 0 1 ] /Functions [ {} ] /Bounds [ {} ] /Encode [ {encode} ] >>",
        parts.join(" "),
        ends.join(" ")
    )
}
