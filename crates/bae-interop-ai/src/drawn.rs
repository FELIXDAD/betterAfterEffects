//! The letters and pictures of a drawing, for whoever draws one: the canvas, a layer that shows it
//! (feature `render`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::SystemTime;

use bae_draw::effects::Soft;
use bae_draw::scene::{Along, Sources};
use bae_model::{BezierPath, PrimPath, Stage, TextDocument};
use bae_text::{FontSystem, TextLayout, char_outlines, layout_text};
use bae_vector::kurbo::Affine;
use bae_vector::scene::{DrawItem, FillDraw, StrokeDraw};
use bae_vector::{Brush, FillRule, Picture, StrokeStyle};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use crate::soft::Softs;

/// Pictures that nobody shows stay up to this many bytes.
const MOST: usize = 512 << 20;

/// What a file had when it was read.
enum Held {
    Here(Arc<Picture>),
    /// It was let go of, for others: whoever draws it may still have it.
    Gone(Weak<Picture>),
    /// It is no picture, or cannot be read.
    None,
}

struct Entry {
    /// When the file was last written.
    written: Option<SystemTime>,
    held: Held,
    /// The time it was last asked for, as [`Pictures::time`] counts.
    used: u64,
}

/// The pictures of files, those that were asked for last.
struct Pictures {
    all: FxHashMap<PathBuf, Entry>,
    /// Of those that are here.
    bytes: usize,
    most: usize,
    time: u64,
}

fn bytes(picture: &Picture) -> usize {
    let [w, h] = picture.size().map(|v| v as usize);
    // (With its smaller sizes.)
    w * h * 4 / 3 * 4
}

impl Pictures {
    fn new(most: usize) -> Self {
        Pictures {
            all: FxHashMap::default(),
            bytes: 0,
            most,
            time: 0,
        }
    }

    /// The picture in `file`, which `read` reads if it is not known, or was written since.
    fn get(
        &mut self,
        file: &Path,
        written: Option<SystemTime>,
        read: impl FnOnce(&Path) -> Option<Arc<Picture>>,
    ) -> Option<Arc<Picture>> {
        self.time += 1;
        let known = self.all.get_mut(file).filter(|e| e.written == written);
        if let Some(entry) = known {
            entry.used = self.time;
            let again = match &entry.held {
                Held::Here(picture) => return Some(picture.clone()),
                Held::None => return None,
                Held::Gone(picture) => picture.upgrade(),
            };
            if let Some(picture) = again {
                entry.held = Held::Here(picture.clone());
                self.bytes += bytes(&picture);
                self.fit();
                return Some(picture);
            }
        }
        let picture = read(file);
        let held = match &picture {
            Some(picture) => Held::Here(picture.clone()),
            None => Held::None,
        };
        self.bytes += picture.as_deref().map_or(0, bytes);
        let entry = Entry {
            written,
            held,
            used: self.time,
        };
        if let Some(Entry {
            held: Held::Here(old),
            ..
        }) = self.all.insert(file.to_owned(), entry)
        {
            self.bytes -= bytes(&old);
        }
        self.fit();
        picture
    }

    /// Lets those go that were not asked for the longest, but never the last one.
    fn fit(&mut self) {
        while self.bytes > self.most {
            let here = self.all.values_mut();
            let here = here.filter(|e| matches!(e.held, Held::Here(_)) && e.used != self.time);
            let Some(entry) = here.min_by_key(|e| e.used) else {
                break;
            };
            if let Held::Here(picture) = &entry.held {
                self.bytes -= bytes(picture);
                entry.held = Held::Gone(Arc::downgrade(picture));
            }
        }
        // (Of what nobody has any more nothing is to be remembered.)
        self.all
            .retain(|_, e| !matches!(&e.held, Held::Gone(p) if p.strong_count() == 0));
    }
}

/// Fonts and pictures, each read once.
pub struct Drawn {
    pictures: Mutex<Pictures>,
    /// (Looking for the fonts of the computer takes a while: only where there is a text.)
    fonts: Mutex<Option<FontSystem>>,
    softs: Mutex<Softs>,
}

impl Default for Drawn {
    fn default() -> Self {
        Drawn {
            pictures: Mutex::new(Pictures::new(MOST)),
            fonts: Mutex::default(),
            softs: Mutex::default(),
        }
    }
}

impl std::fmt::Debug for Drawn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Drawn").finish_non_exhaustive()
    }
}

impl Drawn {
    /// `text` about where its first line begins.
    pub fn text(&self, text: &TextDocument, along: Option<&Along>) -> Vec<DrawItem> {
        let mut fonts = self.fonts.lock();
        letters(fonts.get_or_insert_with(FontSystem::new), text, along)
    }

    /// The picture of an effect ([`Sources::soft`]).
    pub fn soft(&self, items: &[DrawItem], soft: &Soft, resolution: f64) -> Option<DrawItem> {
        crate::soft::picture(&self.softs, items, soft, resolution)
    }

    /// The picture in `file`, read again when that was written.
    pub fn picture(&self, file: &Path) -> Option<Arc<Picture>> {
        let written = std::fs::metadata(file).and_then(|m| m.modified()).ok();
        self.pictures.lock().get(file, written, read)
    }
}

/// A text that runs along a line, still on a straight one.
pub struct OnLine {
    /// Only what there is room for. Its `x` are how far it is from [`OnLine::from`].
    pub layout: TextLayout,
    pub line: BezierPath,
    /// How far from the beginning of the line it begins.
    pub from: f64,
    /// It goes from the end of the line to its beginning, on the other side.
    pub reverse: bool,
}

/// As measured in Illustrator 30.4: a text along a line is set as in a box as wide as that is
/// long, and only the first line of it is seen. `None`: it is at a point or in an area, or there
/// is no line.
pub fn on_line(fonts: &mut FontSystem, text: &TextDocument, along: &Along) -> Option<OnLine> {
    let line = bae_vector::path::from_bez_path(&along.path);
    let line = line.into_iter().next().filter(|_| !along.is_area)?;
    let [from, to] = along.margins;
    let room = bae_text::path::length(&line) + to - from;
    let mut boxed = text.clone();
    (boxed.box_position, boxed.box_size) = (None, Some([room.max(1.0), 1e6]));
    boxed.text_box = Default::default();
    let mut layout = layout_text(fonts, &boxed);
    let is_long = |l: &TextLayout| l.lines.first().is_some_and(|l| l.width > room + 1e-3);
    if is_long(&layout) {
        // (A word that is longer than the line goes as far as there is room, letter by letter.)
        boxed.paragraph.justification = "left".into();
        layout = layout_text(fonts, &boxed);
    }
    let mut end = layout.lines.first().map_or(0, |l| l.chars.end);
    if is_long(&layout) {
        let begins = layout.lines[0].x;
        let beside =
            |c: &bae_text::TextChar| c.origin.x + c.advance - c.tracking - begins > room + 1e-3;
        let first = layout.chars[..end].iter().position(beside);
        end = first.unwrap_or(end);
        layout.lines[0].chars.end = end;
    }
    if layout.chars.len() > end {
        layout = layout.subset(|i| i < end);
        layout.chars.truncate(end);
        layout.lines.truncate(1);
        layout.styles.truncate(end);
        layout.overset = true;
    }
    layout.box_rect = None;
    Some(OnLine {
        layout,
        line,
        from,
        reverse: along.flipped,
    })
}

/// The outlines of its letters, in their colors.
fn letters(fonts: &mut FontSystem, text: &TextDocument, along: Option<&Along>) -> Vec<DrawItem> {
    let layout = match along.and_then(|along| on_line(fonts, text, along)) {
        Some(mut on) => {
            let begins = on.layout.lines.first().map_or(0.0, |l| l.x);
            let options = bae_anim::TextPathOptions {
                mask: PrimPath::root(),
                reverse: on.reverse,
                perpendicular: true,
                force_alignment: false,
                // (Where its line has it, whichever side it is aligned to.)
                first_margin: on.from + begins,
                last_margin: 0.0,
            };
            bae_text::path::place_on_path(&mut on.layout, &on.line, &options, "left", [0.0; 2]);
            on.layout
        }
        None => layout_text(fonts, text),
    };
    let mut out = Vec::new();
    for letter in char_outlines(&layout) {
        let paint = letter.paint;
        let fill = paint.fill.map(|color| {
            DrawItem::Fill(FillDraw {
                path: letter.path.clone(),
                transform: Affine::IDENTITY,
                rule: FillRule::NonZero,
                brush: Brush::Solid(color),
                opacity: 1.0,
            })
        });
        let stroke = paint.stroke.map(|s| {
            DrawItem::Stroke(StrokeDraw {
                path: letter.path.clone(),
                transform: Affine::IDENTITY,
                style: StrokeStyle {
                    width: s.width,
                    join: s.join,
                    miter_limit: s.miter_limit,
                    ..StrokeStyle::default()
                },
                brush: Brush::Solid(s.color),
                opacity: 1.0,
                outline: None,
            })
        });
        let from = out.len();
        out.extend(fill.into_iter().chain(stroke));
        if !paint.stroke_over_fill {
            out[from..].reverse();
        }
    }
    out
}

/// `None`: it cannot be read.
fn read(file: &Path) -> Option<Arc<Picture>> {
    let bytes = std::fs::read(file).ok()?;
    let png = || {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        let plain = png::Transformations::EXPAND | png::Transformations::STRIP_16;
        decoder.set_transformations(plain | png::Transformations::ALPHA);
        let mut reader = decoder.read_info().ok()?;
        let mut data = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut data).ok()?;
        data.truncate(info.buffer_size());
        let pixels = match info.color_type {
            png::ColorType::GrayscaleAlpha => {
                let pairs = data.as_chunks::<2>().0.iter();
                pairs.flat_map(|[v, a]| [*v, *v, *v, *a]).collect()
            }
            _ => data,
        };
        Some((info.width, info.height, pixels))
    };
    let (width, height, pixels) = match bytes.starts_with(b"\x89PNG") {
        true => png()?,
        false => bae_media::still::rgba8(&bytes)?.ok()?,
    };
    Picture::new([width, height], pixels, true).map(Arc::new)
}

/// For a layer of a comp: the files are where the project has them.
pub(crate) struct OfLayer<'s> {
    pub drawn: &'s Drawn,
    pub files: &'s bae_render::AssetFiles,
}

impl Sources for OfLayer<'_> {
    /// In a shape that is no box it is as in the box around that, so far.
    fn text(
        &self,
        _: &PrimPath,
        text: &TextDocument,
        along: Option<&Along>,
    ) -> Option<Vec<DrawItem>> {
        Some(self.drawn.text(text, along))
    }

    fn picture(&self, stage: &Stage, asset: &PrimPath) -> Option<Arc<Picture>> {
        let file = self.files.file(&stage.prim(asset)?).ok()??;
        self.drawn.picture(&file)
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }

    fn soft(&self, items: &[DrawItem], soft: &Soft, resolution: f64) -> Option<DrawItem> {
        self.drawn.soft(items, soft, resolution)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_vector::kurbo::Shape as _;

    /// Those that nobody shows go when there is no room; what somebody still has is not read again.
    #[test]
    fn pictures_go_when_there_are_too_many() {
        // (4 × 4 pixels, and a little more: room for two.)
        let one = bytes(&picture());
        let mut all = Pictures::new(one * 2);
        let mut count = 0;
        let mut get = |all: &mut Pictures, name: &str| {
            let read = |_: &Path| {
                count += 1;
                Some(picture())
            };
            let picture = all.get(Path::new(name), None, read).unwrap();
            (picture, count)
        };
        let (a, _) = get(&mut all, "a");
        get(&mut all, "b");
        assert_eq!(get(&mut all, "a").1, 2);
        // The one that was not asked for the longest goes: nobody has it.
        assert_eq!(get(&mut all, "c").1, 3);
        assert_eq!((all.bytes, all.all.len()), (one * 2, 2));
        assert_eq!(get(&mut all, "b").1, 4);
        // Now `a` went, which is still shown.
        assert!(matches!(all.all[Path::new("a")].held, Held::Gone(_)));
        let (again, read) = get(&mut all, "a");
        assert!(Arc::ptr_eq(&a, &again) && read == 4);
        assert_eq!(all.bytes, one * 2);
        // One that is larger than all the room stays as long as it is the last.
        all.most = 1;
        get(&mut all, "d");
        assert_eq!(all.bytes, one);
        assert_eq!(get(&mut all, "d").1, 5);
        // Written since: read again. What is no picture is not asked for again and again.
        let later = Some(SystemTime::UNIX_EPOCH);
        let mut asked = 0;
        for _ in 0..2 {
            let none = all.get(Path::new("d"), later, |_| {
                asked += 1;
                None
            });
            assert!(none.is_none());
        }
        assert_eq!((asked, all.bytes), (1, 0));
    }

    fn picture() -> Arc<Picture> {
        Arc::new(Picture::new([4, 4], vec![255; 64], true).unwrap())
    }

    /// Along a line that goes down the letters stand one below the other, from where the text begins.
    #[test]
    fn a_text_runs_along_its_path() {
        let drawn = Drawn::default();
        let text = TextDocument::new("mmmm", "Inter", 20.0);
        let mut along = Along {
            path: bae_vector::kurbo::Line::new((0.0, 0.0), (0.0, 400.0)).to_path(0.1),
            is_area: false,
            margins: [100.0, 0.0],
            flipped: false,
        };
        let area = |along: Option<&Along>| {
            let items = drawn.text(&text, along);
            bae_draw::scene::bounds(&items).unwrap()
        };
        let straight = area(None);
        let down = area(Some(&along));
        assert!(
            (down.height() - straight.width()).abs() < 0.5,
            "{down:?} {straight:?}"
        );
        assert!(
            (down.y0 - 100.0 - straight.x0).abs() < 0.5,
            "{down:?} {straight:?}"
        );
        // The other way round it begins at the other end, on the other side.
        along.flipped = true;
        let up = area(Some(&along));
        assert!((up.y1 - 300.0 + straight.x0).abs() < 0.5, "{up:?}");
        assert!(down.x0 > -8.0 && up.x1 < 8.0 && down.x1 > 8.0 && up.x0 < -8.0);
        // What there is no room for is not seen, word by word; the first one letter by letter.
        along = Along {
            path: bae_vector::kurbo::Line::new((0.0, 0.0), (400.0, 0.0)).to_path(0.1),
            margins: [0.0; 2],
            flipped: false,
            ..along
        };
        let words = TextDocument::new("Hello wonderful world", "Inter", 20.0);
        let count = |along: &Along, text: &TextDocument| drawn.text(text, Some(along)).len();
        assert_eq!(count(&along, &words), 19);
        along.margins[1] = -240.0;
        assert_eq!(count(&along, &words), 14);
        let word = TextDocument::new("Incomprehensibilities", "Inter", 20.0);
        along.margins[1] = -300.0;
        let seen = count(&along, &word);
        assert!((5..21).contains(&seen), "{seen}");
        // In the middle of what there is room for.
        let mut middle = TextDocument::new("Hello", "Inter", 20.0);
        middle.paragraph.justification = "center".into();
        along.margins = [50.0, -150.0];
        let is = bae_draw::scene::bounds(&drawn.text(&middle, Some(&along))).unwrap();
        assert!((is.center().x - 150.0).abs() < 1.0, "{is:?}");
        // In a shape it is as in a box, so far.
        along.is_area = true;
        assert_eq!(area(Some(&along)), straight);
    }
}
