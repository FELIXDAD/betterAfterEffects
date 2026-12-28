//! The outlines of the letters in a PDF, from the fonts that are in it (§9.6–9.8):
//! TrueType, OpenType, bare CFF, Type 1. Nothing is looked for among the
//! system's fonts: a file shows what it brings, as in After Effects.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use bae_vector::kurbo::BezPath;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::DrawSettings;
use skrifa::raw::TableProvider as _;
use skrifa::raw::ps::{Sid, cff::CffFontRef, type1::Type1Font};
use skrifa::{FontRef, GlyphId, MetadataProvider as _};

use super::content::matrix;
use super::file::PdfFile;
use super::lexer::{Dict, Lexer, Obj, Token};
use bae_vector::kurbo::Affine;

/// Outlines are read as large as this many units to an em.
const EM: f32 = 1000.0;

/// One letter of a string.
pub(crate) struct Shown {
    pub glyph: Glyph,
    /// How far the next one is, in the text's direction, 1 for an em.
    pub advance: f64,
    /// Written down the page: from its origin to the one the outline has.
    pub origin: [f64; 2],
    /// A space of one byte: the word spacing counts.
    pub space: bool,
}

pub(crate) enum Glyph {
    /// 1 for an em, y up.
    Outline(Rc<BezPath>),
    /// A drawing: its content, resources, and what places it.
    Drawing(Rc<Drawing>),
    None,
}

/// A letter of a Type 3 font.
pub(crate) struct Drawing {
    pub content: Vec<u8>,
    pub resources: Option<Dict>,
    pub to_text: Affine,
}

/// A font to draw with.
pub(crate) struct Face {
    pub name: String,
    program: Program,
    codes: Codes,
    widths: HashMap<u32, f64>,
    /// Of those that are not in `widths`.
    width: f64,
    pub vertical: Option<Down>,
    /// How far down and up from the line its letters go, as the file says; for one em.
    pub reach: [f64; 2],
    known: RefCell<HashMap<u32, Rc<BezPath>>>,
}

/// How a font runs down the page.
pub(crate) struct Down {
    /// Of all: where the origin is above the letter's own, and the step.
    all: [f64; 2],
    /// The step, and the origin.
    of: HashMap<u32, [f64; 3]>,
}

enum Program {
    Sfnt(Vec<u8>),
    Cff(Vec<u8>),
    Type1(Box<Type1Font>),
    /// By code.
    Drawings(HashMap<u32, Rc<Drawing>>),
    /// It is not in the file.
    None,
}

enum Codes {
    /// One byte: which glyph each is.
    Simple(Box<[Option<GlyphId>; 256]>),
    Cid {
        cmap: Option<CMap>,
        /// From the character to the glyph, two bytes each.
        glyphs: Option<Vec<u8>>,
    },
}

/// Codes of a composite font that are not the characters' numbers themselves.
#[derive(Default)]
struct CMap {
    /// By how long a code is: the first and the last one, two bytes where none is said.
    lengths: Vec<(usize, u32, u32)>,
    /// The first and the last code, and the first one's character.
    ranges: Vec<(u32, u32, u32)>,
}

impl Face {
    /// `None`: `obj` is no font.
    pub fn load(pdf: &PdfFile<'_>, obj: &Obj) -> Option<Self> {
        let font = pdf.resolve(obj).as_dict()?.clone();
        let name = match pdf.dict_get(&font, b"BaseFont") {
            Obj::Name(n) => String::from_utf8_lossy(&n).into_owned(),
            _ => String::new(),
        };
        // (Without what says that it is a part of the font.)
        let name = match name.split_once('+') {
            Some((prefix, rest)) if prefix.len() == 6 => rest.to_owned(),
            _ => name,
        };
        let mut face = Face {
            name,
            program: Program::None,
            codes: Codes::Simple(Box::new([None; 256])),
            widths: HashMap::new(),
            width: 0.0,
            vertical: None,
            reach: [-0.25, 0.75],
            known: RefCell::default(),
        };
        match pdf.dict_get(&font, b"Subtype").as_name() {
            Some(b"Type0") => face.composite(pdf, &font),
            Some(b"Type3") => face.drawings(pdf, &font),
            _ => face.simple(pdf, &font),
        }
        Some(face)
    }

    fn set_reach(&mut self, pdf: &PdfFile<'_>, descriptor: &Dict) {
        let number = |key: &[u8]| pdf.dict_get(descriptor, key).as_f64();
        if let (Some(down), Some(up)) = (number(b"Descent"), number(b"Ascent"))
            && up > down
        {
            self.reach = [down / 1000.0, up / 1000.0];
        }
    }

    /// Whether its letters are in the file.
    pub fn is_there(&self) -> bool {
        !matches!(self.program, Program::None)
    }

    fn simple(&mut self, pdf: &PdfFile<'_>, font: &Dict) {
        let descriptor = pdf.dict_get(font, b"FontDescriptor");
        let descriptor = descriptor.as_dict().cloned().unwrap_or_default();
        self.set_reach(pdf, &descriptor);
        self.program = program(pdf, &descriptor);
        self.simple_widths(pdf, font, 0.001);
        self.width = pdf
            .dict_get(&descriptor, b"MissingWidth")
            .as_f64()
            .map_or(0.0, |w| w / 1000.0);
        let flags = pdf.dict_get(&descriptor, b"Flags").as_i64().unwrap_or(0);
        let encoding = Encoding::read(pdf, font, flags & 4 != 0);
        let mut glyphs = [None; 256];
        self.program.each_code(&encoding, &mut glyphs);
        self.codes = Codes::Simple(Box::new(glyphs));
    }

    fn simple_widths(&mut self, pdf: &PdfFile<'_>, font: &Dict, unit: f64) {
        let first = pdf.dict_get(font, b"FirstChar").as_i64().unwrap_or(0);
        if let Obj::Array(widths) = pdf.dict_get(font, b"Widths") {
            for (i, w) in widths.iter().take(256).enumerate() {
                let code = first + i as i64;
                if let (Ok(code), Some(w)) = (u32::try_from(code), pdf.resolve(w).as_f64()) {
                    self.widths.insert(code, w * unit);
                }
            }
        }
    }

    fn drawings(&mut self, pdf: &PdfFile<'_>, font: &Dict) {
        let to_text = matrix(&pdf.dict_get(font, b"FontMatrix"));
        let to_text = to_text.unwrap_or(Affine::scale(0.001));
        self.simple_widths(pdf, font, to_text.as_coeffs()[0]);
        let resources = pdf.dict_get(font, b"Resources").as_dict().cloned();
        let encoding = Encoding::read(pdf, font, true);
        let Obj::Dict(all) = pdf.dict_get(font, b"CharProcs") else {
            return;
        };
        let mut drawings = HashMap::new();
        for (code, name) in encoding.names.iter().enumerate() {
            let content = name.as_ref().and_then(|n| {
                let stream = all.get(n.as_bytes())?;
                pdf.stream_data(stream).ok()
            });
            let Some(content) = content else { continue };
            let resources = resources.clone();
            let drawing = Drawing {
                content,
                resources,
                to_text,
            };
            drawings.insert(code as u32, Rc::new(drawing));
        }
        self.program = Program::Drawings(drawings);
    }

    fn composite(&mut self, pdf: &PdfFile<'_>, font: &Dict) {
        let within = match pdf.dict_get(font, b"DescendantFonts") {
            Obj::Array(a) => a.first().map(|d| pdf.resolve(d)),
            _ => None,
        };
        let Some(within) = within.as_ref().and_then(Obj::as_dict) else {
            return;
        };
        let descriptor = pdf.dict_get(within, b"FontDescriptor");
        let descriptor = descriptor.as_dict().cloned().unwrap_or_default();
        self.set_reach(pdf, &descriptor);
        self.program = program(pdf, &descriptor);
        let glyphs = match pdf.dict_get(within, b"CIDToGIDMap") {
            s @ Obj::Stream(_) => pdf.stream_data(&s).ok(),
            _ => None,
        };
        let (mut cmap, mut down) = (None, false);
        match pdf.dict_get(font, b"Encoding") {
            Obj::Name(n) if n == b"Identity-H" => {}
            Obj::Name(n) if n == b"Identity-V" => down = true,
            s @ Obj::Stream(_) => {
                down = s.as_dict().is_some_and(|d| {
                    let mode = pdf.dict_get(d, b"WMode");
                    mode.as_i64() == Some(1)
                });
                cmap = pdf.stream_data(&s).ok().map(|d| CMap::read(&d));
            }
            // One of Adobe's tables, which are not here.
            _ => self.program = Program::None,
        }
        self.codes = Codes::Cid { cmap, glyphs };
        self.width = pdf
            .dict_get(within, b"DW")
            .as_f64()
            .map_or(1.0, |w| w / 1000.0);
        let mut runs = Runs::new(pdf, within, b"W");
        while let Some((cids, [w])) = runs.next() {
            cids.for_each(|c| _ = self.widths.insert(c, w));
        }
        if down {
            let all = match pdf.dict_get(within, b"DW2") {
                Obj::Array(a) => a.iter().filter_map(Obj::as_f64).collect(),
                _ => Vec::new(),
            };
            let all = match *all.as_slice() {
                [y, step] => [y / 1000.0, step / 1000.0],
                _ => [0.88, -1.0],
            };
            let mut of = HashMap::new();
            let mut runs = Runs::new(pdf, within, b"W2");
            while let Some((cids, m)) = runs.next() {
                cids.for_each(|c| _ = of.insert(c, m));
            }
            self.vertical = Some(Down { all, of });
        }
    }

    /// The letters of a string.
    pub fn show(&self, bytes: &[u8]) -> Vec<Shown> {
        match &self.codes {
            Codes::Simple(glyphs) => {
                let one = |b: &u8| {
                    let code = u32::from(*b);
                    let glyph = match &self.program {
                        Program::Drawings(all) => {
                            let drawing = all.get(&code).cloned();
                            drawing.map_or(Glyph::None, Glyph::Drawing)
                        }
                        _ => self.outline(glyphs[usize::from(*b)]),
                    };
                    Shown {
                        glyph,
                        advance: self.width_of(code),
                        origin: [0.0; 2],
                        space: *b == b' ',
                    }
                };
                bytes.iter().map(one).collect()
            }
            Codes::Cid { cmap, glyphs } => {
                let mut out = Vec::with_capacity(bytes.len() / 2);
                let mut rest = bytes;
                while !rest.is_empty() {
                    let length = cmap.as_ref().map_or(2, |c| c.length(rest)).min(rest.len());
                    let (code, after) = rest.split_at(length);
                    rest = after;
                    let number = code.iter().fold(0, |n, b| n << 8 | u32::from(*b));
                    let cid = cmap.as_ref().map_or(Some(number), |c| c.character(number));
                    let cid = cid.unwrap_or(0);
                    let glyph = match glyphs {
                        Some(map) => {
                            let at = cid as usize * 2;
                            let two = map.get(at..at + 2).map(|b| [b[0], b[1]]);
                            two.map(|b| GlyphId::from(u16::from_be_bytes(b)))
                        }
                        None => self.program.of_character(cid),
                    };
                    let width = self.width_of(cid);
                    let (advance, origin) = match &self.vertical {
                        None => (width, [0.0; 2]),
                        Some(down) => match down.of.get(&cid) {
                            Some([step, x, y]) => (*step, [*x, *y]),
                            None => (down.all[1], [width / 2.0, down.all[0]]),
                        },
                    };
                    out.push(Shown {
                        glyph: self.outline(glyph),
                        advance,
                        origin,
                        space: *code == *b" ",
                    });
                }
                out
            }
        }
    }

    fn width_of(&self, code: u32) -> f64 {
        self.widths.get(&code).copied().unwrap_or(self.width)
    }

    fn outline(&self, glyph: Option<GlyphId>) -> Glyph {
        let Some(glyph) = glyph else {
            return Glyph::None;
        };
        let mut known = self.known.borrow_mut();
        let outline = known.entry(glyph.to_u32()).or_insert_with(|| {
            let mut pen = Pen::default();
            self.program.draw(glyph, &mut pen);
            pen.0.apply_affine(Affine::scale(1.0 / f64::from(EM)));
            Rc::new(pen.0)
        });
        Glyph::Outline(outline.clone())
    }
}

/// The font a descriptor has in the file.
fn program(pdf: &PdfFile<'_>, descriptor: &Dict) -> Program {
    let data = |key: &[u8]| {
        let stream = descriptor.get(key)?;
        pdf.stream_data(stream).ok().filter(|d| !d.is_empty())
    };
    let sfnt = |data: Vec<u8>| match FontRef::new(&data).is_ok() {
        true => Program::Sfnt(data),
        false => Program::None,
    };
    if let Some(data) = data(b"FontFile2") {
        return sfnt(data);
    }
    if let Some(data) = data(b"FontFile3") {
        // (Whatever it says it is.)
        return match data[0] {
            1 if CffFontRef::new_cff(&data, 0, None).is_ok() => Program::Cff(data),
            _ => sfnt(data),
        };
    }
    let font = data(b"FontFile").and_then(|d| Type1Font::new(&d).ok());
    font.map_or(Program::None, |f| Program::Type1(Box::new(f)))
}

impl Program {
    /// The glyph of a character of a composite font.
    fn of_character(&self, cid: u32) -> Option<GlyphId> {
        let cff = match self {
            Program::Cff(data) => CffFontRef::new_cff(data, 0, None).ok()?,
            Program::Sfnt(data) => {
                let font = FontRef::new(data).ok()?;
                match font.cff() {
                    Ok(cff) => {
                        let data = cff.offset_data().as_bytes();
                        CffFontRef::new_cff(data, 0, None).ok()?
                    }
                    Err(_) => return Some(GlyphId::new(cid)),
                }
            }
            _ => return None,
        };
        match cff.is_cid() {
            true => cff.charset()?.glyph_id(Sid::new(u16::try_from(cid).ok()?)),
            false => Some(GlyphId::new(cid)),
        }
    }

    /// Which glyph each code of a simple font is.
    fn each_code(&self, encoding: &Encoding, out: &mut [Option<GlyphId>; 256]) {
        let named = |by_name: &HashMap<String, GlyphId>, own: &dyn Fn(u8) -> Option<GlyphId>| {
            let one = |code: u8| {
                let name = encoding.names[usize::from(code)].as_ref();
                let named = name.and_then(|n| by_name.get(n).copied());
                named.or_else(|| own(code))
            };
            std::array::from_fn(|code| one(code as u8))
        };
        match self {
            Program::Cff(data) => {
                let Ok(font) = CffFontRef::new_cff(data, 0, None) else {
                    return;
                };
                let names = (font.charset().into_iter().flat_map(|c| c.iter()))
                    .filter_map(|(glyph, sid)| {
                        let name = String::from_utf8_lossy(font.string(sid)?);
                        Some((name.into_owned(), glyph))
                    })
                    .collect();
                let own = font.encoding();
                *out = named(&names, &|c| own.as_ref()?.map(c));
            }
            Program::Type1(font) => {
                let names = (font.glyph_names())
                    .map(|(glyph, name)| (name.to_owned(), glyph))
                    .collect();
                let own = font.encoding();
                *out = named(&names, &|c| own.as_ref()?.map(c));
            }
            Program::Sfnt(data) => {
                let Ok(font) = FontRef::new(data) else { return };
                *out = in_truetype(&font, encoding);
            }
            Program::Drawings(_) | Program::None => {}
        }
    }

    fn draw(&self, glyph: GlyphId, pen: &mut Pen) {
        match self {
            Program::Sfnt(data) => {
                let Ok(font) = FontRef::new(data) else { return };
                if let Some(glyph) = font.outline_glyphs().get(glyph) {
                    let size = DrawSettings::unhinted(Size::new(EM), LocationRef::default());
                    let _ = glyph.draw(size, pen);
                }
            }
            Program::Cff(data) => {
                let Ok(font) = CffFontRef::new_cff(data, 0, None) else {
                    return;
                };
                let part = font.subfont_index(glyph).unwrap_or(0);
                if let Ok(part) = font.subfont(part, &[]) {
                    let _ = font.draw(&part, glyph, &[], Some(EM), pen);
                }
            }
            Program::Type1(font) => _ = font.draw(glyph, Some(EM), pen),
            Program::Drawings(_) | Program::None => {}
        }
    }
}

/// §9.6.6.4: by the character where the font's table has these, else by the code.
fn in_truetype(font: &FontRef<'_>, encoding: &Encoding) -> [Option<GlyphId>; 256] {
    let cmap = font.cmap().ok();
    let table = |platform: u16, kinds: &[u16]| {
        let cmap = cmap.as_ref()?;
        let records = cmap.encoding_records().iter();
        let mut of = records
            .filter(|r| r.platform_id() as u16 == platform && kinds.contains(&r.encoding_id()));
        of.next()?.subtable(cmap.offset_data()).ok()
    };
    let (unicode, symbols, mac) = (
        table(3, &[1, 10]).or_else(|| table(0, &[0, 1, 2, 3, 4, 6])),
        table(3, &[0]),
        table(1, &[0]),
    );
    let names = font.glyph_names();
    let by_name = |name: &str| {
        let mut all = names.iter();
        all.find(|(_, n)| n.as_str() == name).map(|(g, _)| g)
    };
    let there = |g: Option<GlyphId>| g.filter(|g| *g != GlyphId::NOTDEF);
    std::array::from_fn(|i| {
        let code = i as u32;
        let name = encoding.names[i].as_deref();
        let character = name.and_then(character);
        let named = || {
            let (name, unicode) = (name?, unicode.as_ref());
            let known = character.and_then(|c| there(unicode?.map_codepoint(c)));
            let on_mac = || {
                let code = mac_code(character?)?;
                there(mac.as_ref()?.map_codepoint(code))
            };
            known.or_else(on_mac).or_else(|| by_name(name))
        };
        let symbol = || {
            let table = symbols.as_ref()?;
            let above = |page: u32| there(table.map_codepoint(page | code));
            [0xF000, 0, 0xF100, 0xF200].into_iter().find_map(above)
        };
        let coded = || there(mac.as_ref()?.map_codepoint(code));
        let plain = || there(unicode.as_ref()?.map_codepoint(code));
        match encoding.symbolic {
            true => symbol().or_else(coded).or_else(named).or_else(plain),
            false => named().or_else(symbol).or_else(coded).or_else(plain),
        }
    })
}

/// The names of a simple font's codes.
struct Encoding {
    names: Vec<Option<String>>,
    /// It has codes of its own.
    symbolic: bool,
}

impl Encoding {
    fn read(pdf: &PdfFile<'_>, font: &Dict, symbolic: bool) -> Self {
        let encoding = pdf.dict_get(font, b"Encoding");
        let base = match &encoding {
            Obj::Name(n) => Some(n.clone()),
            Obj::Dict(d) => {
                let base = pdf.dict_get(d, b"BaseEncoding");
                base.as_name().map(<[u8]>::to_vec)
            }
            _ => None,
        };
        let character = |code: u8| match (base.as_deref(), symbolic) {
            (Some(b"WinAnsiEncoding"), _) => win_character(code),
            (Some(b"MacRomanEncoding"), _) => mac_character(code),
            // The font's own, or nearly that.
            (_, true) => None,
            (_, false) => standard_character(code),
        };
        let name = |code: u8| character(code).and_then(name).map(str::to_owned);
        let mut names: Vec<_> = (0..=255).map(name).collect();
        let mut symbolic = symbolic && base.is_none();
        if let Some(d) = encoding.as_dict()
            && let Obj::Array(differences) = pdf.dict_get(d, b"Differences")
        {
            let mut code = 0;
            for d in &differences {
                match d {
                    Obj::Int(i) => code = usize::try_from(*i).unwrap_or(256),
                    Obj::Name(n) => {
                        if let Some(name) = names.get_mut(code) {
                            *name = Some(String::from_utf8_lossy(n).into_owned());
                        }
                        code += 1;
                    }
                    _ => {}
                }
            }
            symbolic = false;
        }
        Self { names, symbolic }
    }
}

/// The names of the characters there are in the usual encodings, from `!` on; of
/// letters and digits that are their own names only the first is here.
const NAMES: &str = "\
 space !exclam \"quotedbl #numbersign $dollar %percent &ampersand 'quotesingle (parenleft \
)parenright *asterisk +plus ,comma -hyphen .period /slash 0zero 1one 2two 3three 4four 5five \
6six 7seven 8eight 9nine :colon ;semicolon <less =equal >greater ?question @at [bracketleft \
\\backslash ]bracketright ^asciicircum _underscore `grave {braceleft |bar }braceright \
~asciitilde €Euro ‚quotesinglbase ƒflorin „quotedblbase …ellipsis †dagger ‡daggerdbl \
ˆcircumflex ‰perthousand ŠScaron ‹guilsinglleft ŒOE ŽZcaron ‘quoteleft ’quoteright \
“quotedblleft ”quotedblright •bullet –endash —emdash ˜tilde ™trademark šscaron \
›guilsinglright œoe žzcaron ŸYdieresis ¡exclamdown ¢cent £sterling ¤currency ¥yen \
¦brokenbar §section ¨dieresis ©copyright ªordfeminine «guillemotleft ¬logicalnot \
®registered ¯macron °degree ±plusminus ²twosuperior ³threesuperior ´acute µmu ¶paragraph \
·periodcentered ¸cedilla ¹onesuperior ºordmasculine »guillemotright ¼onequarter ½onehalf \
¾threequarters ¿questiondown ÀAgrave ÁAacute ÂAcircumflex ÃAtilde ÄAdieresis ÅAring ÆAE \
ÇCcedilla ÈEgrave ÉEacute ÊEcircumflex ËEdieresis ÌIgrave ÍIacute ÎIcircumflex ÏIdieresis \
ÐEth ÑNtilde ÒOgrave ÓOacute ÔOcircumflex ÕOtilde ÖOdieresis ×multiply ØOslash ÙUgrave \
ÚUacute ÛUcircumflex ÜUdieresis ÝYacute ÞThorn ßgermandbls àagrave áaacute âacircumflex \
ãatilde äadieresis åaring æae çccedilla èegrave éeacute êecircumflex ëedieresis ìigrave \
íiacute îicircumflex ïidieresis ðeth ñntilde òograve óoacute ôocircumflex õotilde \
öodieresis ÷divide øoslash ùugrave úuacute ûucircumflex üudieresis ýyacute þthorn \
ÿydieresis ﬁfi ﬂfl ıdotlessi ˘breve ˙dotaccent ˚ring ˝hungarumlaut ˛ogonek ˇcaron łlslash \
ŁLslash ⁄fraction ∞infinity ≤lessequal ≥greaterequal ∂partialdiff ∑summation ∏product \
πpi ∫integral ΩOmega √radical ≈approxequal ∆Delta ◊lozenge ≠notequal";

fn table() -> impl Iterator<Item = (char, &'static str)> {
    // (The space's own is the first of all.)
    let words = NAMES[1..].split(' ').skip(1);
    let word = |w: &'static str| {
        let c = w.chars().next()?;
        Some((c, &w[c.len_utf8()..]))
    };
    [(' ', "space")].into_iter().chain(words.filter_map(word))
}

fn name(c: char) -> Option<&'static str> {
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    if let Some(at) = LETTERS.find(c) {
        return Some(&LETTERS[at..=at]);
    }
    table().find(|(known, _)| *known == c).map(|(_, n)| n)
}

fn character(name: &str) -> Option<char> {
    // Of a variant, the letter it is one of.
    let plain = match name.split_once('.') {
        Some((plain, _)) if !plain.is_empty() => plain,
        _ => name,
    };
    let mut letters = plain.chars();
    if let (Some(c), None) = (letters.next(), letters.next()) {
        return Some(c);
    }
    let hex = |h: &str| {
        let number = u32::from_str_radix(h, 16).ok()?;
        char::from_u32(number)
    };
    let coded = match plain.strip_prefix("uni") {
        Some(h) if h.len() == 4 => hex(h),
        _ => plain
            .strip_prefix('u')
            .filter(|h| h.len() >= 4)
            .and_then(hex),
    };
    coded.or_else(|| table().find(|(_, n)| *n == plain).map(|(c, _)| c))
}

fn win_character(code: u8) -> Option<char> {
    const FROM_80: [char; 32] = [
        '€', '•', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '•', 'Ž', '•', '•', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '•', 'ž', 'Ÿ',
    ];
    match code {
        0..0x20 => None,
        0x7F => Some('•'),
        0x80..0xA0 => Some(FROM_80[usize::from(code - 0x80)]),
        0xA0 => Some(' '),
        0xAD => Some('-'),
        _ => Some(char::from(code)),
    }
}

/// From 0x80 on.
const MAC: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø\
¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄¤‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{F8FF}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

fn mac_character(code: u8) -> Option<char> {
    match code {
        0..0x20 | 0x7F => None,
        0x20..0x7F => Some(char::from(code)),
        _ => MAC.chars().nth(usize::from(code - 0x80)),
    }
}

fn mac_code(c: char) -> Option<u32> {
    match c {
        ' '..='~' => Some(u32::from(c)),
        _ => MAC.chars().position(|m| m == c).map(|at| at as u32 + 0x80),
    }
}

/// Adobe's StandardEncoding.
fn standard_character(code: u8) -> Option<char> {
    const FROM_A1: &str = "¡¢£⁄¥ƒ§¤'“«‹›ﬁﬂ\0–†‡·\0¶•‚„”»…‰\0¿\0`´ˆ˜¯˘˙¨\0˚¸\0˝˛ˇ—";
    let c = match code {
        b'\'' => '’',
        b'`' => '‘',
        0x20..0x7F => char::from(code),
        0xA1..=0xD0 => FROM_A1.chars().nth(usize::from(code - 0xA1))?,
        0xE1 => 'Æ',
        0xE3 => 'ª',
        0xE8 => 'Ł',
        0xE9 => 'Ø',
        0xEA => 'Œ',
        0xEB => 'º',
        0xF1 => 'æ',
        0xF5 => 'ı',
        0xF8 => 'ł',
        0xF9 => 'ø',
        0xFA => 'œ',
        0xFB => 'ß',
        _ => return None,
    };
    (c != '\0').then_some(c)
}

/// The widths of a composite font: `c [w w …]` and `first last w`, `N` numbers each.
struct Runs {
    all: std::vec::IntoIter<Obj>,
    within: Option<(u32, std::vec::IntoIter<f64>)>,
}

impl Runs {
    fn new(pdf: &PdfFile<'_>, font: &Dict, key: &[u8]) -> Self {
        let all = match pdf.dict_get(font, key) {
            Obj::Array(a) => a.iter().map(|o| pdf.resolve(o)).collect(),
            _ => Vec::new(),
        };
        Self {
            all: all.into_iter(),
            within: None,
        }
    }

    fn next<const N: usize>(&mut self) -> Option<(std::ops::RangeInclusive<u32>, [f64; N])> {
        fn some<const N: usize>(from: &mut impl Iterator<Item = f64>) -> Option<[f64; N]> {
            let mut out = [0.0; N];
            for v in &mut out {
                *v = from.next()? / 1000.0;
            }
            Some(out)
        }
        loop {
            if let Some((cid, widths)) = &mut self.within {
                if let Some(widths) = some(widths) {
                    *cid += 1;
                    return Some((*cid - 1..=*cid - 1, widths));
                }
                self.within = None;
            }
            let number = |o: Obj| o.as_f64().filter(|v| (0.0..=65535.0).contains(v));
            let first = number(self.all.next()?)? as u32;
            match self.all.next()? {
                Obj::Array(a) => {
                    let widths: Vec<f64> = a.iter().filter_map(Obj::as_f64).collect();
                    self.within = Some((first, widths.into_iter()));
                }
                last => {
                    let last = number(last)? as u32;
                    let widths = some(&mut self.all.by_ref().map_while(|o| o.as_f64()))?;
                    return Some((first..=last, widths));
                }
            }
        }
    }
}

impl CMap {
    fn read(data: &[u8]) -> Self {
        let number = |b: &[u8]| b.iter().fold(0, |n, b| n << 8 | u32::from(*b));
        let mut out = Self::default();
        let mut words = Lexer::new(data, 0);
        while let Some(word) = words.token() {
            let Token::Keyword(word) = word else { continue };
            let wanted: [&[u8]; 3] = [b"begincodespacerange", b"begincidrange", b"begincidchar"];
            if !wanted.contains(&word.as_slice()) {
                continue;
            }
            while let Some(Token::Str(first)) = words.token() {
                let last = match word.as_slice() {
                    b"begincidchar" => first.clone(),
                    _ => match words.token() {
                        Some(Token::Str(last)) => last,
                        _ => break,
                    },
                };
                let (length, first, last) = (first.len(), number(&first), number(&last));
                if word == b"begincodespacerange" {
                    out.lengths.push((length, first, last));
                    continue;
                }
                let Some(Token::Int(cid)) = words.token() else {
                    break;
                };
                out.ranges.push((first, last, cid.max(0) as u32));
            }
        }
        out
    }

    /// How many bytes the next code takes.
    fn length(&self, bytes: &[u8]) -> usize {
        let fits = |(length, first, last): &&(usize, u32, u32)| {
            let code = bytes.get(..*length);
            code.is_some_and(|c| {
                let byte = |n: u32, i: usize| (n >> (8 * (length - 1 - i))) & 0xFF;
                (c.iter().enumerate())
                    .all(|(i, b)| (byte(*first, i)..=byte(*last, i)).contains(&u32::from(*b)))
            })
        };
        let known = self.lengths.iter().find(fits).map(|(length, ..)| *length);
        known.unwrap_or(2).max(1)
    }

    fn character(&self, code: u32) -> Option<u32> {
        let mut ranges = self.ranges.iter();
        let range = ranges.find(|(first, last, _)| (*first..=*last).contains(&code));
        range.map(|(first, _, cid)| cid + (code - first))
    }
}

#[derive(Default)]
struct Pen(BezPath);

impl skrifa::outline::OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let [cx, cy, x, y] = [cx, cy, x, y].map(f64::from);
        self.0.quad_to((cx, cy), (x, y));
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let [ax, ay, bx, by, x, y] = [ax, ay, bx, by, x, y].map(f64::from);
        self.0.curve_to((ax, ay), (bx, by), (x, y));
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_names_agree() {
        assert_eq!(MAC.chars().count(), 128);
        for code in 0x20..=0xFF {
            for c in [
                win_character(code),
                mac_character(code),
                standard_character(code),
            ] {
                let Some(c) = c.filter(|c| *c != '\u{F8FF}') else {
                    continue;
                };
                let named = name(c).unwrap_or_else(|| panic!("{c:?} has no name"));
                assert_eq!(character(named), Some(c), "{named}");
            }
        }
        assert_eq!(character("a.sc"), Some('a'));
        assert_eq!(character("uni4F60"), Some('你'));
        assert_eq!(character("u1F600"), Some('😀'));
        assert_eq!(mac_code('Ä'), Some(0x80));
        assert_eq!(standard_character(0xAE), Some('ﬁ'));
    }

    #[test]
    fn codes_of_composite_fonts() {
        let cmap = CMap::read(
            b"2 begincodespacerange <00> <7F> <8140> <FEFE> endcodespacerange
            1 begincidrange <20> <7E> 1 endcidrange 1 begincidchar <8141> 700 endcidchar",
        );
        assert_eq!(cmap.length(b"A"), 1);
        assert_eq!(cmap.length(&[0x81, 0x41]), 2);
        assert_eq!(cmap.character(0x21), Some(2));
        assert_eq!(cmap.character(0x8141), Some(700));
        assert_eq!(cmap.character(0x8142), None);
    }
}
