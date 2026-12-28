//! Artwork that comes into a drawing from elsewhere: File ▸ Place of a file with objects in it
//! (.ai, PDF, SVG), and Edit ▸ Paste of what another program copied; and Copy for those.

use std::path::{Path, PathBuf};

use bae_draw::scene::Sources;
use bae_draw::{NewArt, NewKind, build, place, query};
use bae_model::{AuthorId, Command, CommandError, PrimPath, Stage, Transaction, Value};
use bae_vector::kurbo::{Affine, Point, Rect, Shape as _, Vec2};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::{asset, read_before};
use crate::doc_art::PIXELS;
use crate::error::Error;
use crate::native::drawing::{OpenedDrawing, outline_of};

pub struct PlaceArtwork;

#[derive(Default, Deserialize, JsonSchema)]
pub struct PlaceArtworkParams {
    /// The layer, group or symbol it goes into, on top.
    pub within: PrimPath,
    /// An .ai, PDF or SVG file: all of its first artboard becomes one group.
    #[serde(default)]
    pub file: Option<String>,
    /// The number of artwork that was read already, by the program itself.
    #[serde(default)]
    pub read: Option<u64>,
    /// Files of the pictures in it, in their order, if they were written somewhere.
    #[serde(default)]
    pub pictures: Vec<Option<String>>,
    /// Where in the drawing the top left corner of its artboard is then (default the origin).
    #[serde(default)]
    pub at: Option<[f64; 2]>,
    /// Width and height of the artboard then, in points (default as in the file).
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    /// Instead: its objects by themselves, the middle of all of them here in the drawing.
    #[serde(default)]
    pub middle: Option<[f64; 2]>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlacedArtworkOutput {
    /// The group; the objects, topmost first, where they are by themselves.
    pub paths: Vec<PrimPath>,
}

impl Command for PlaceArtwork {
    type Params = PlaceArtworkParams;
    type Output = PlacedArtworkOutput;
    const ID: &'static str = "art.place_artwork";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Place Artwork";
    const DESCRIPTION: &'static str = "Put the first artboard of an .ai, PDF or SVG file into a layer or group of a drawing, as a group of objects that can be edited, with the swatches, symbols, patterns, brushes and styles they use. Returns the group.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<PlacedArtworkOutput, CommandError> {
        let fail = |why: &str| CommandError::Failed(why.into());
        let numbers = [p.at, p.size, p.middle].into_iter().flatten().flatten();
        let sizes = p.size.into_iter().flatten();
        if !numbers.into_iter().all(f64::is_finite) || sizes.into_iter().any(|v| v <= 0.0) {
            return Err(fail("artwork has a place and a size"));
        }
        let drawing = query::drawing_of(tx.stage(), &p.within)
            .ok_or_else(|| fail("this is not in a drawing"))?;
        let file = p.file.as_ref().map(Path::new);
        let mut opened = match (p.read.and_then(read_before), file) {
            (Some(opened), _) => opened,
            (None, Some(file)) => crate::open_drawing_file(file)?.0,
            (None, None) => return Err(fail("there is no artwork")),
        };
        let mut pictures = Vec::with_capacity(opened.pictures.len());
        for (i, picture) in opened.pictures.iter().enumerate() {
            let file = p.pictures.get(i).cloned().flatten().map(PathBuf::from);
            pictures.push(asset(tx, picture, file.or_else(|| picture.file.clone()))?);
        }
        let own = tx.stage().prim(&drawing);
        let own = own.and_then(|d| d.value("raster:resolution")?.as_f64());
        let finer = own.unwrap_or(PIXELS) / opened.resolution.unwrap_or(PIXELS);
        opened.come_in(tx, &drawing, &pictures, finer)?;
        let board = opened.artboards.first();
        let board = board.map(|b| (b.origin.unwrap_or_default(), b.size.unwrap_or_default()));
        let (origin, own_size) = board.unwrap_or_default();
        let layers = std::mem::take(&mut opened.layers);
        let seen = |l: &NewArt| l.set.get("visible") != Some(&Value::Bool(false));
        let mut layers: Vec<NewArt> = layers.into_iter().filter(seen).collect();
        if let Some(middle) = p.middle {
            let objects = layers.into_iter().flat_map(inside).collect();
            let paths = build::artwork_in_drawing(tx, &p.within, objects)?;
            to_middle(tx, &paths, middle)?;
            return Ok(PlacedArtworkOutput { paths });
        }
        // What is on another artboard is not in it.
        let page = Rect::new(0.0, 0.0, own_size[0], own_size[1]) + point(origin).to_vec2();
        let mut objects: Vec<NewArt> = match layers.len() {
            1 => inside(layers.remove(0)),
            _ => layers.into_iter().map(as_group).collect(),
        };
        let mut beyond = false;
        keep_on(&mut objects, page, &mut beyond);
        if objects.is_empty() {
            return Err(fail("there is nothing on its first artboard"));
        }
        if beyond {
            objects.insert(0, clip(page));
        }
        let name = file.and_then(|f| f.file_name());
        let group = NewArt {
            name: name.map(|n| n.to_string_lossy().into_owned()),
            ..group(objects)
        };
        let paths = build::artwork_in_drawing(tx, &p.within, vec![group])?;
        let at = point(p.at.unwrap_or_default()).to_vec2();
        let scale = match p.size {
            Some([w, h]) if own_size[0] > 0.0 && own_size[1] > 0.0 => {
                Affine::scale_non_uniform(w / own_size[0], h / own_size[1])
            }
            _ => Affine::IDENTITY,
        };
        let by = Affine::translate(at) * scale * Affine::translate(-point(origin).to_vec2());
        for path in &paths {
            build::transform(tx, path, by)?;
        }
        Ok(PlacedArtworkOutput { paths })
    }
}

/// What another program copied, as a drawing: by Illustrator's own data where there are any, else by
/// the PDF, which is asked for then, and the text in it.
pub fn copied_drawing(
    native: Option<&[u8]>,
    pdf: impl FnOnce() -> Option<(Vec<u8>, Option<String>)>,
) -> Result<OpenedDrawing, String> {
    if let Some(native) = native {
        let own = crate::native::unpack(native);
        let own = own.and_then(|data| crate::native::drawing::open(data).ok());
        if let Some(own) = own.filter(|o| !o.layers.is_empty()) {
            return Ok(own);
        }
        if let Ok(copied) = crate::read_native(native) {
            return Ok(crate::drawing_of(&copied.doc));
        }
    }
    let (pdf, text) = pdf().ok_or("there is no artwork to paste")?;
    let copied = crate::read_clipboard(&pdf, native, text.as_deref());
    let copied = copied.map_err(|e| e.to_string())?;
    Ok(crate::drawing_of(&copied.doc))
}

/// `objects` of a drawing for other programs, as Illustrator copies: its own data, and a PDF.
/// `sources`: letters and pictures for that.
pub fn copy_of(
    stage: &Stage,
    drawing: &PrimPath,
    objects: &[PrimPath],
    sources: &dyn Sources,
) -> Result<[Vec<u8>; 2], Error> {
    let mut others = Vec::new();
    let mut open = query::roots(stage, drawing);
    while let Some(within) = open.pop() {
        for path in query::artwork(stage, &within) {
            if objects.contains(&path) {
                continue;
            }
            if objects.iter().any(|o| path.is_ancestor_of(o)) {
                open.push(path);
            } else {
                others.push(path);
            }
        }
    }
    let mut alone = stage.reading_copy();
    let author = AuthorId::new("user:file").map_err(|e| Error::Unsupported(e.to_string()))?;
    let without = |tx: &mut Transaction<'_>| -> Result<(), CommandError> {
        others.iter().try_for_each(|path| build::delete(tx, path))
    };
    alone
        .preview(&author, &|_| true, without)
        .map_err(|e| Error::Unsupported(e.to_string()))?;
    let pages = crate::export::Pages::Objects(objects.to_vec());
    let doc = crate::export::document(&alone, drawing, sources, &pages);
    let own = crate::save_drawing(&alone, drawing, sources, None)?;
    Ok([own.data, crate::write_plain_pdf(&doc)])
}

fn point(of: [f64; 2]) -> Point {
    Point::new(of[0], of[1])
}

fn group(objects: Vec<NewArt>) -> NewArt {
    NewArt {
        kind: NewKind::Group { objects },
        name: None,
        set: Default::default(),
        mask: None,
        effects: Vec::new(),
    }
}

/// What is in a layer.
fn inside(layer: NewArt) -> Vec<NewArt> {
    match layer.kind {
        NewKind::Layer { objects } => objects.into_iter().map(as_group).collect(),
        _ => vec![layer],
    }
}

/// A layer as a group: only drawings and layers have layers.
fn as_group(mut art: NewArt) -> NewArt {
    if let NewKind::Layer { objects } = &mut art.kind {
        let objects = std::mem::take(objects).into_iter().map(as_group).collect();
        art.kind = NewKind::Group { objects };
    }
    art
}

fn clip(page: Rect) -> NewArt {
    let mut art = group(Vec::new());
    art.kind = NewKind::Path {
        outline: outline_of(&page.to_path(0.1)),
    };
    art.set.insert("clips".into(), Value::Bool(true));
    art
}

/// What `art` covers without its strokes; `None`: that is not known before it is there.
fn area(art: &NewArt) -> Option<Rect> {
    match &art.kind {
        NewKind::Path { outline } => Some(place::bez_path(outline).bounding_box()),
        NewKind::Shape { at, size, .. } => {
            Some(Rect::from_center_size(point(*at), (size[0], size[1])))
        }
        NewKind::Group { objects } | NewKind::Layer { objects } => {
            let clip = objects.iter().find(|o| o.set.contains_key("clips"));
            if let Some(clip) = clip {
                return area(clip);
            }
            let mut all: Option<Rect> = None;
            for object in objects {
                let own = area(object)?;
                all = Some(all.map_or(own, |a| a.union(own)));
            }
            all
        }
        _ => None,
    }
}

/// Drops what is nowhere on `page`. `beyond`: something that stays may be seen outside of it.
fn keep_on(objects: &mut Vec<NewArt>, page: Rect, beyond: &mut bool) {
    objects.retain_mut(|object| {
        match area(object) {
            Some(area) => {
                let across = area.x1 < page.x0 || area.x0 > page.x1;
                if across || area.y1 < page.y0 || area.y0 > page.y1 {
                    return false;
                }
                let near = page.inflate(0.5, 0.5);
                *beyond |= near.union(area) != near;
            }
            None => match &mut object.kind {
                NewKind::Group { objects } => {
                    keep_on(objects, page, beyond);
                    return !objects.is_empty();
                }
                // (Where they begin is all that is known of texts and pictures here.)
                NewKind::Text { at, .. }
                | NewKind::Image { at, .. }
                | NewKind::Instance { at, .. } => *beyond |= !page.contains(point(*at)),
                _ => {}
            },
        }
        true
    });
}

/// Moves `paths` so that the middle of all of them is at `middle`.
fn to_middle(
    tx: &mut Transaction<'_>,
    paths: &[PrimPath],
    middle: [f64; 2],
) -> Result<(), CommandError> {
    let stage = tx.stage();
    let one = |path: &PrimPath| {
        let within = place::in_drawing(stage, &path.parent()?);
        place::bounds(stage, path, within).or_else(|| {
            // (A text needs its fonts for what it covers.)
            let at = place::Placed::of(&stage.prim(path)?).position;
            let at = within * point(at);
            Some(Rect::from_points(at, at))
        })
    };
    let all = paths.iter().filter_map(one).reduce(|a, b| a.union(b));
    let by: Vec2 = all.map_or(Vec2::ZERO, |all| point(middle) - all.center());
    let by = Affine::translate(by);
    paths
        .iter()
        .try_for_each(|path| build::transform(tx, path, by))
}
