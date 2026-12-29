//! What artwork looks like: a display list in the drawing's coordinates, for the canvas, for a
//! layer of a comp or a clip that shows it, and for the preview in an .ai file.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use bae_model::gradient::GradientColors;
use bae_model::{PrimPath, PrimType, PrimView, Stage, TextDocument, Value};
use bae_vector::kurbo::{Affine, BezPath, Point, Rect, Shape as _, Vec2};
use bae_vector::scene::{
    ClipDraw, DrawItem, FillDraw, ImageDraw, LayerDraw, MaskBy, MaskDraw, StrokeDraw, VectorScene,
};
use bae_vector::{
    BlendMode, Brush, FillRule, Gradient, GradientKind, LineCap, LineJoin, Picture, StrokeStyle,
};

use crate::arrow::{self, Arrow};
use crate::blend::{self, Blend};
use crate::effects::{Done, Soft};
use crate::envelope::{self, Envelope};
use crate::made::Made;
use crate::place::{self, Placed};
use crate::query::Shown;
use crate::repeat::Repeat;
use crate::tiling::Tiling;
use crate::widths::Widths;
use crate::{effects, live_paint, look, query, shape, swatches};

/// What this crate cannot make itself: letters need fonts, pictures their files. Where there is
/// `None`, nothing is drawn.
pub trait Sources {
    /// `text` about where its first line begins, a point a pixel. `along`: the path it runs along.
    fn text(
        &self,
        art: &PrimPath,
        text: &TextDocument,
        along: Option<&Along>,
    ) -> Option<Vec<DrawItem>>;
    fn picture(&self, stage: &Stage, asset: &PrimPath) -> Option<Arc<Picture>>;
    /// Red, green and blue of cyan, magenta, yellow and black, by the drawing's profile.
    fn ink(&self, drawing: &PrimPath, inks: [f64; 4]) -> Option<[f64; 3]>;
    /// The picture of an effect, made of `items` with so many pixels an inch.
    fn soft(&self, items: &[DrawItem], soft: &Soft, resolution: f64) -> Option<DrawItem> {
        let _ = (items, soft, resolution);
        None
    }
}

/// What a text runs along, or is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Along {
    /// In the text's own coordinates.
    pub path: BezPath,
    /// The text is in it.
    pub is_area: bool,
    /// How far from the beginning of the path it begins, and how far beyond its end it ends.
    pub margins: [f64; 2],
    /// It runs the other way round.
    pub flipped: bool,
}

impl Along {
    /// Of the text `art`. `None`: it is at a point, or in a box.
    pub fn of(stage: &Stage, art: &PrimPath) -> Option<Self> {
        let view = stage.prim(art)?;
        let line = query::artwork(stage, art).into_iter().next()?;
        let shape = stage.prim(&line)?;
        let path = place::bez_path(&shape::outline(&shape)?);
        let number = |attr: &str| view.value(attr).and_then(Value::as_f64).unwrap_or(0.0);
        Some(Along {
            path: Placed::of(&shape).matrix() * path,
            is_area: view.value("text:kind").and_then(Value::as_str) != Some("path"),
            margins: [number("text:path_from"), number("text:path_to")],
            flipped: view.value("text:path_flipped") == Some(&Value::Bool(true)),
        })
    }
}

/// Neither letters nor pictures; inks as their colors say.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoSources;

impl Sources for NoSources {
    fn text(&self, _: &PrimPath, _: &TextDocument, _: Option<&Along>) -> Option<Vec<DrawItem>> {
        None
    }

    fn picture(&self, _: &Stage, _: &PrimPath) -> Option<Arc<Picture>> {
        None
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }
}

/// Symbols in symbols deeper than this are not drawn.
const MAX_DEPTH: usize = 16;

/// Draws the artwork of one drawing.
pub struct Painter<'s> {
    /// Outlines alone, as wide as this: how Illustrator shows them in its outline mode.
    pub(crate) wire: Option<f64>,
    stage: &'s Stage,
    drawing: PrimPath,
    sources: &'s dyn Sources,
    /// The brushes that something was drawn with. `None`: nothing here draws with it.
    brushes: RefCell<HashMap<PrimPath, Option<Rc<crate::brush::Brush>>>>,
    /// The arrowheads, by their names.
    arrows: RefCell<HashMap<String, Option<Rc<Arrow>>>>,
}

impl<'s> Painter<'s> {
    pub fn new(stage: &'s Stage, drawing: &PrimPath, sources: &'s dyn Sources) -> Self {
        Painter {
            wire: None,
            stage,
            drawing: drawing.clone(),
            sources,
            brushes: RefCell::default(),
            arrows: RefCell::default(),
        }
    }

    fn arrow(&self, name: &str) -> Option<Rc<Arrow>> {
        if let Some(known) = self.arrows.borrow().get(name) {
            return known.clone();
        }
        // (Its strokes could have arrowheads, too: not in here.)
        self.arrows.borrow_mut().insert(name.to_owned(), None);
        let path = arrow::find(self.stage, &self.drawing, name);
        let items = path.map(|path| {
            let all = query::artwork(self.stage, &path);
            self.all(&all, Affine::IDENTITY, MAX_DEPTH)
        });
        let arrow = items.and_then(Arrow::read).map(Rc::new);
        self.arrows
            .borrow_mut()
            .insert(name.to_owned(), arrow.clone());
        arrow
    }

    /// A stroke with arrowheads: what is left of `path`, and what these are drawn with. `None`: it
    /// has none.
    fn arrowed(
        &self,
        view: &PrimView<'_>,
        item: &str,
        path: &BezPath,
        paint: &Brush,
    ) -> Option<(BezPath, Vec<DrawItem>)> {
        let of = |what: &str| view.value(&look::attr(item, what));
        let number = |what: &str, or: f64| of(what).and_then(Value::as_f64).unwrap_or(or);
        let width = number("width", 1.0);
        let end = |which: &str| {
            let name = of(which).and_then(Value::as_str)?;
            let arrow = self.arrow(name)?;
            let size = number(&format!("{which}_scale"), 100.0) / 100.0;
            Some((arrow, width * size))
        };
        let ends = [end("arrow_start"), end("arrow_end")];
        if ends.iter().all(Option::is_none) || width <= 0.0 {
            return None;
        }
        let beyond = of("arrow_beyond") == Some(&Value::Bool(true));
        let ends = ends.each_ref().map(|end| {
            let (arrow, size) = end.as_ref()?;
            Some((&**arrow, *size))
        });
        Some(arrow::with(path, ends, beyond, paint))
    }

    /// What the stroke `item` of `view` draws of `path` if it is more than a line: with a brush, or
    /// with arrowheads. Its opacity is not in it.
    pub fn stroke_items(
        &self,
        view: &PrimView<'_>,
        item: &str,
        path: &BezPath,
    ) -> Option<Vec<DrawItem>> {
        let has = |what: &str| view.value(&look::attr(item, what)).is_some();
        if !["brush", "arrow_start", "arrow_end"].into_iter().any(has) {
            return None;
        }
        let paint = self.brush(view, item, Affine::IDENTITY)?;
        self.more_than_a_line(view, item, path, Affine::IDENTITY, &paint)
    }

    /// What the stroke `item` of `view` leaves of `path` for a line, and its arrowheads, if it has
    /// some.
    pub fn arrow_items(
        &self,
        view: &PrimView<'_>,
        item: &str,
        path: &BezPath,
    ) -> Option<(BezPath, Vec<DrawItem>)> {
        let has = |what: &str| view.value(&look::attr(item, what)).is_some();
        if !["arrow_start", "arrow_end"].into_iter().any(has) {
            return None;
        }
        let paint = self.brush(view, item, Affine::IDENTITY)?;
        self.arrowed(view, item, path, &paint)
    }

    fn more_than_a_line(
        &self,
        view: &PrimView<'_>,
        item: &str,
        path: &BezPath,
        transform: Affine,
        paint: &Brush,
    ) -> Option<Vec<DrawItem>> {
        if let Some(all) = self.brushed(view, item, path, paint) {
            let one = |(path, color)| {
                DrawItem::Fill(FillDraw {
                    path,
                    transform,
                    rule: FillRule::NonZero,
                    brush: Brush::Solid(color),
                    opacity: 1.0,
                })
            };
            return Some(all.into_iter().map(one).collect());
        }
        let (line, mut heads) = self.arrowed(view, item, path, paint)?;
        heads.iter_mut().for_each(|i| place_item(i, transform));
        let mut out = stroke(view, item, &line, transform, paint.clone(), 1.0);
        out.append(&mut heads);
        Some(out)
    }

    /// The brush at `path`.
    fn with_brush(&self, path: &PrimPath) -> Option<Rc<crate::brush::Brush>> {
        if let Some(known) = self.brushes.borrow().get(path) {
            return known.clone();
        }
        let view = self.stage.prim(path);
        let view = view.filter(|v| v.is_a(&PrimType::BRUSH));
        // (Its artwork can have strokes with brushes, too: not in here.)
        self.brushes.borrow_mut().insert(path.clone(), None);
        let inside = |all: &[PrimPath]| self.all(all, Affine::IDENTITY, MAX_DEPTH);
        let brush = view.and_then(|v| crate::brush::Brush::read(&v, inside));
        let brush = brush.map(Rc::new);
        self.brushes
            .borrow_mut()
            .insert(path.clone(), brush.clone());
        brush
    }

    /// Only outlines, `width` wide in the drawing. `None`: all as it looks.
    #[must_use]
    pub fn wires(self, width: Option<f64>) -> Self {
        Painter {
            wire: width,
            ..self
        }
    }

    /// The outlines of `art`, also of what clips: no fills, strokes, effects and masks.
    fn wire(
        &self,
        art: &PrimPath,
        view: &PrimView<'_>,
        own: Affine,
        width: f64,
        deep: usize,
    ) -> Vec<DrawItem> {
        let is = |t: &PrimType| view.is_a(t);
        let line = |path: BezPath, transform: Affine| {
            DrawItem::Stroke(StrokeDraw {
                path: linear(transform) * path,
                transform: Affine::translate(transform.translation()),
                style: StrokeStyle {
                    width,
                    ..StrokeStyle::default()
                },
                brush: Brush::Solid([0.0, 0.0, 0.0, 1.0]),
                opacity: 1.0,
                outline: None,
            })
        };
        if is(&PrimType::ART_PATH) {
            let outline = shape::outline(view);
            return outline
                .map(|o| line(place::bez_path(&o), own))
                .into_iter()
                .collect();
        }
        if is(&PrimType::ART_TEXT) {
            let mut letters = BezPath::new();
            for item in self.text(art, view, Affine::IDENTITY) {
                if let DrawItem::Fill(FillDraw {
                    path, transform, ..
                })
                | DrawItem::Stroke(StrokeDraw {
                    path, transform, ..
                }) = item
                {
                    letters.extend(transform * path);
                }
            }
            return vec![line(letters, own)];
        }
        if is(&PrimType::ART_IMAGE) {
            // (Its frame, and a cross in it.)
            let source = view.value("source").and_then(Value::as_prim_ref);
            let asset = source.and_then(|s| self.stage.prim(s));
            let pixels = |attr: &str| asset.as_ref()?.value(attr).and_then(Value::as_f64);
            let Some((w, h)) = pixels("width").zip(pixels("height")) else {
                return Vec::new();
            };
            let mut frame = Rect::new(0.0, 0.0, w, h).to_path(0.1);
            for (from, to) in [((0.0, 0.0), (w, h)), ((w, 0.0), (0.0, h))] {
                frame.move_to(from);
                frame.line_to(to);
            }
            return vec![line(frame, own)];
        }
        let place = |object: &PrimPath| match object.parent() {
            Some(parent) if parent != *art => own * place::up_to(self.stage, &parent, art),
            _ => own,
        };
        let inside = if is(&PrimType::ART_INSTANCE) {
            let symbol = view.value("source").and_then(Value::as_prim_ref);
            let symbol = symbol.filter(|_| deep < MAX_DEPTH);
            let all = symbol.map_or(Vec::new(), |s| query::artwork(self.stage, s));
            return self.all(&all, own, deep + 1);
        } else {
            query::artwork(self.stage, art)
        };
        let all = inside.iter().rev();
        all.flat_map(|object| self.object(object, place(object), deep))
            .collect()
    }

    /// What a layer of a comp or a clip shows, from the top left corner of its artboard on.
    pub fn shown(&self, shown: &Shown) -> VectorScene {
        let [x, y] = shown.artboard.origin;
        let to = Affine::translate((-x, -y));
        let layers = match &shown.layer {
            Some(layer) => {
                let within = layer.parent().unwrap_or_else(PrimPath::root);
                let to = to * place::in_drawing(self.stage, &within);
                return VectorScene {
                    items: self.object(layer, to, 0),
                };
            }
            None => query::layers(self.stage, &self.drawing),
        };
        VectorScene {
            items: self.all(&layers, to, 0),
        }
    }

    /// One object, group or layer; `to`: from the coordinates of what it is in.
    pub fn art(&self, art: &PrimPath, to: Affine) -> Vec<DrawItem> {
        self.object(art, to, 0)
    }

    /// `objects`, the topmost first, as they are drawn: the lowest first.
    fn all(&self, objects: &[PrimPath], to: Affine, deep: usize) -> Vec<DrawItem> {
        let all = objects.iter().rev();
        all.flat_map(|art| self.object(art, to, deep)).collect()
    }

    fn object(&self, art: &PrimPath, to: Affine, deep: usize) -> Vec<DrawItem> {
        let Some(view) = self.stage.prim(art) else {
            return Vec::new();
        };
        let on = |attr: &str| view.value(attr) == Some(&Value::Bool(true));
        let clips = on("clips") && self.wire.is_none();
        if view.value("visible") == Some(&Value::Bool(false)) || clips || on("guide") {
            return Vec::new();
        }
        let own = to * Placed::of(&view).matrix();
        if let Some(width) = self.wire {
            return self.wire(art, &view, own, width, deep);
        }
        let mut items = self.whole_of(art, &view, own, deep);
        if let Some(mask) = query::mask(self.stage, art) {
            items = self.masked(&mask, items, own, deep);
        }
        let opacity = percent(&view, "transform:opacity");
        let blend = blend(view.value("blend_mode"));
        whole(items, opacity, blend, on("isolated"))
    }

    /// One object with its effects, but not seen through: what an .ai file has it draw. `to`: from
    /// the coordinates of what it is in.
    pub fn undimmed(&self, art: &PrimPath, to: Affine) -> Vec<DrawItem> {
        let view = self.stage.prim(art);
        view.map_or(Vec::new(), |view| {
            self.whole_of(art, &view, to * Placed::of(&view).matrix(), 0)
        })
    }

    fn whole_of(
        &self,
        art: &PrimPath,
        view: &PrimView<'_>,
        own: Affine,
        deep: usize,
    ) -> Vec<DrawItem> {
        let is = |t: &PrimType| view.is_a(t);
        let Done {
            whole: effects,
            items: on,
        } = Done::of(self.stage, art);
        // How many of them it was drawn with already.
        let mut done = 0;
        let mut items = if is(&PrimType::ART_GROUP) || is(&PrimType::ART_LAYER) {
            let items = self.group(art, view, own, &on, deep);
            match is_live_paint(view) {
                true => side_by_side(items),
                false => items,
            }
        } else if is(&PrimType::ART_PATH) {
            let outline = shape::outline(view);
            let path = outline.map(|o| linear(own) * place::bez_path(&o));
            let around = if effects.is_empty() {
                0.0
            } else {
                around(view)
            };
            let path = path.map(|path| effects::outlined(path, &effects, around));
            path.map_or(Vec::new(), |(path, count)| {
                done = count;
                self.looks(view, &path, own, &on, None)
            })
        } else if is(&PrimType::ART_TEXT) {
            let letters = self.text(art, view, own);
            match look::items(view).len() < 2 {
                true => letters,
                // Fills and strokes of its own are on the outlines of its letters.
                false => {
                    let [.., x, y] = own.as_coeffs();
                    let mut path = BezPath::new();
                    outlines_of(&letters, &mut path);
                    let path = Affine::translate((-x, -y)) * path;
                    self.looks(view, &path, own, &on, Some(letters))
                }
            }
        } else if is(&PrimType::ART_IMAGE) {
            self.image(view, own)
        } else if is(&PrimType::ART_INSTANCE) && deep < MAX_DEPTH {
            let symbol = view.value("source").and_then(Value::as_prim_ref);
            let inside = symbol.map(|s| query::artwork(self.stage, s));
            self.all(&inside.unwrap_or_default(), own, deep + 1)
        } else {
            Vec::new()
        };
        if done < effects.len() {
            items = self.with_effects(items, &effects[done..]);
        }
        items
    }

    fn with_effects(&self, items: Vec<DrawItem>, effects: &[effects::Set]) -> Vec<DrawItem> {
        let ppi = self.stage.prim(&self.drawing);
        let ppi = ppi.and_then(|v| v.value("raster:resolution")?.as_f64());
        let ppi = ppi.unwrap_or(300.0);
        let make = |items: &[DrawItem], soft: &Soft| self.sources.soft(items, soft, ppi);
        effects::done(items, effects, ppi, &make)
    }

    /// A square that looks as the graphic style at `path` says, in the middle of a page of the
    /// size that is returned.
    pub fn style_sample(&self, path: &PrimPath) -> Option<(VectorScene, [f64; 2])> {
        const PAGE: f64 = 140.0;
        let view = self.stage.prim(path)?;
        let Done {
            whole: effects,
            items: on,
        } = Done::of(self.stage, path);
        let square = Rect::new(-50.0, -50.0, 50.0, 50.0).to_path(0.1);
        let around = around(&view);
        let (square, count) = effects::outlined(square, &effects, around);
        let own = Affine::translate((PAGE / 2.0, PAGE / 2.0));
        let mut items = self.looks(&view, &square, own, &on, None);
        if count < effects.len() {
            items = self.with_effects(items, &effects[count..]);
        }
        let opacity = percent(&view, "transform:opacity");
        let blend = blend(view.value("blend_mode"));
        let items = whole(items, opacity, blend, false);
        Some((VectorScene { items }, [PAGE; 2]))
    }

    /// A picture; grey as large as it is where it cannot be read.
    fn image(&self, view: &PrimView<'_>, own: Affine) -> Vec<DrawItem> {
        let Some(source) = view.value("source").and_then(Value::as_prim_ref) else {
            return Vec::new();
        };
        if let Some(picture) = self.sources.picture(self.stage, source) {
            return vec![DrawItem::Image(ImageDraw {
                picture,
                transform: own,
                opacity: 1.0,
            })];
        }
        let asset = self.stage.prim(source);
        let pixels = |attr: &str| asset.as_ref()?.value(attr).and_then(Value::as_f64);
        let size = pixels("width").zip(pixels("height"));
        let grey = size.map(|(w, h)| {
            DrawItem::Fill(FillDraw {
                path: Rect::new(0.0, 0.0, w, h).to_path(0.1),
                transform: own,
                rule: FillRule::NonZero,
                brush: Brush::Solid([0.5, 0.5, 0.5, 1.0]),
                opacity: 1.0,
            })
        });
        grey.into_iter().collect()
    }

    /// `path` filled with a pattern: that again and again, cut to the outline. `None`: there is
    /// none, or it would be there too often to be drawn like this.
    fn pattern(
        &self,
        view: &PrimView<'_>,
        item: &str,
        path: &BezPath,
        own: Affine,
        transform: Affine,
    ) -> Option<DrawItem> {
        /// Pieces of outlines in all of it.
        const MOST: usize = 20_000;
        let of = |what: &str| view.value(&look::attr(item, what));
        if of("kind").and_then(Value::as_str) != Some("pattern") {
            return None;
        }
        let pattern = of("pattern")?.as_prim_ref()?;
        let tiling = Tiling::of(&self.stage.prim(pattern)?)?;
        let at = match of("pattern_at") {
            Some(Value::FloatList(at)) => Affine::new(at.as_slice().try_into().ok()?),
            _ => Affine::IDENTITY,
        };
        let to = own * at;
        if to.determinant().abs() < 1e-12 {
            return None;
        }
        let area = (to.inverse() * transform * path.clone()).bounding_box();
        let piece = self.piece(pattern, tiling.size);
        let most = MOST / weight(&piece).max(1);
        let places = tiling.places(area, most)?;
        let items = side_by(&piece, &places, to);
        let mut all = LayerDraw::new(1.0, BlendMode::Normal, items);
        all.clip = Some(Box::new(ClipDraw {
            path: path.clone(),
            transform,
            rule: fill_rule(view, item),
        }));
        Some(DrawItem::Layer(all))
    }

    /// The piece of a pattern, `size` large. What of it is beyond that is not seen.
    fn piece(&self, pattern: &PrimPath, size: [f64; 2]) -> Vec<DrawItem> {
        let inside = query::artwork(self.stage, pattern);
        let piece = self.all(&inside, Affine::IDENTITY, MAX_DEPTH);
        let tile = Rect::new(0.0, 0.0, size[0], size[1]);
        let covers = bounds(&piece).unwrap_or_default();
        if tile.union(covers) == tile {
            return piece;
        }
        let mut cut = LayerDraw::new(1.0, BlendMode::Normal, piece);
        cut.clip = Some(Box::new(ClipDraw {
            path: tile.to_path(0.1),
            transform: Affine::IDENTITY,
            rule: FillRule::NonZero,
        }));
        vec![DrawItem::Layer(cut)]
    }

    /// The pieces of a pattern around its own, `copies` columns and rows with that, which is not
    /// among them.
    pub fn around_pattern(&self, pattern: &PrimPath, copies: [i64; 2]) -> Vec<DrawItem> {
        let view = self.stage.prim(pattern);
        let Some(tiling) = view.and_then(|view| Tiling::of(&view)) else {
            return Vec::new();
        };
        let mut places = tiling.around(copies);
        places.retain(|at| at.hypot() > 1e-9);
        side_by(&self.piece(pattern, tiling.size), &places, Affine::IDENTITY)
    }

    fn group(
        &self,
        art: &PrimPath,
        view: &PrimView<'_>,
        own: Affine,
        on: &[(String, effects::Set)],
        deep: usize,
    ) -> Vec<DrawItem> {
        let inside = query::artwork(self.stage, art);
        let mut items = Vec::new();
        // (An ungrouped one's objects are in it, and have its place.)
        let place = |object: &PrimPath| match object.parent() {
            Some(parent) if parent != *art => own * place::up_to(self.stage, &parent, art),
            _ => own,
        };
        match Made::of(view) {
            Some(Made::Blend(blend)) => {
                let steps = self.blended(&blend, art, &place, deep);
                items.extend(steps.into_iter().flat_map(|step| step.items));
            }
            Some(Made::Envelope(envelope)) => {
                items = self.enveloped(&envelope, art, deep);
                items.iter_mut().for_each(|item| place_item(item, own));
            }
            made => {
                for object in inside.iter().rev() {
                    items.extend(self.object(object, place(object), deep));
                }
                if let Some(Made::Repeat(repeat)) = &made {
                    items = self.repeated(repeat, art, items, own);
                }
                if let Some(Made::LivePaint(_)) = &made {
                    items.splice(0..0, self.faces(art, own));
                }
            }
        }
        let clips = |object: &&PrimPath| {
            let view = self.stage.prim(object);
            view.is_some_and(|v| v.value("clips") == Some(&Value::Bool(true)))
        };
        let clip = inside.iter().find(clips);
        if let Some(clip) = clip.and_then(|object| self.clip(object, place(object))) {
            // Its own fill is below what it cuts, its stroke above.
            let (below, above) = self.clip_looks(inside.iter().find(clips), &place);
            let mut cut = LayerDraw::new(1.0, BlendMode::Normal, items);
            cut.clip = Some(Box::new(clip));
            items = below;
            items.push(DrawItem::Layer(cut));
            items.extend(above);
        }
        let own_looks = look::items(view);
        if own_looks.len() < 2 {
            return items;
        }
        // Fills and strokes of the group are on the outlines of all that is in it.
        let mut path = BezPath::new();
        for object in &inside {
            self.outlines(object, linear(place(object)), &mut path);
        }
        self.looks(view, &path, own, on, Some(items))
    }

    /// The painted areas of a live paint group.
    fn faces(&self, art: &PrimPath, own: Affine) -> Vec<DrawItem> {
        let one = |(face, paint): (BezPath, PrimPath)| {
            let view = self.stage.prim(&paint)?;
            let opacity = percent(&view, "fill:opacity") as f32;
            let look = (opacity, blend(view.value("fill:blend_mode")));
            Some(self.one_look(&view, "fill", &(linear(own) * face), own, look))
        };
        let all = live_paint::painted(self.stage, art).into_iter();
        all.filter_map(one).flatten().collect()
    }

    /// The objects of a blend and all that is between them.
    fn blended(
        &self,
        blend: &Blend,
        art: &PrimPath,
        place: &dyn Fn(&PrimPath) -> Affine,
        deep: usize,
    ) -> Vec<blend::Step> {
        let (line, objects) = blend::parts(self.stage, art);
        let line = line.map(|line| {
            let mut out = BezPath::new();
            self.outlines(&line, place(&line), &mut out);
            out
        });
        let sources: Vec<blend::Source> = objects
            .iter()
            .map(|object| {
                let items = self.object(object, place(object), deep);
                let middle = blend::middle(&items).or_else(|| {
                    let bounds = place::bounds(self.stage, object, place(object));
                    Some(bounds?.center())
                });
                blend::Source {
                    items,
                    middle: middle.unwrap_or_else(|| place(object) * Point::ZERO),
                }
            })
            .collect();
        blend::steps(blend, &sources, line.filter(|l| !l.is_empty()).as_ref())
    }

    /// `items`, what is in the repeat `art`, wherever it is seen. `own`: from its coordinates to
    /// where they are.
    fn repeated(
        &self,
        repeat: &Repeat,
        art: &PrimPath,
        items: Vec<DrawItem>,
        own: Affine,
    ) -> Vec<DrawItem> {
        let (Some(all), true) = (self.inside(art), own.determinant() != 0.0) else {
            return items;
        };
        let mut out = Vec::new();
        for to in repeat.places(all) {
            let by = own * to * own.inverse();
            for item in &items {
                let mut item = item.clone();
                if to != Affine::IDENTITY {
                    place_item(&mut item, by);
                }
                out.push(item);
            }
        }
        match repeat.clip(all) {
            None => out,
            Some(area) => {
                let mut cut = LayerDraw::new(1.0, BlendMode::Normal, out);
                cut.clip = Some(Box::new(ClipDraw {
                    path: area.to_path(0.1),
                    transform: own,
                    rule: FillRule::NonZero,
                }));
                vec![DrawItem::Layer(cut)]
            }
        }
    }

    /// What is seen of the envelope `art`, in the coordinates of what is in it. Of another thing:
    /// nothing.
    pub fn envelope(&self, art: &PrimPath) -> Vec<DrawItem> {
        match self.stage.prim(art).and_then(|view| Envelope::of(&view)) {
            Some(envelope) => self.enveloped(&envelope, art, 0),
            None => Vec::new(),
        }
    }

    /// What is in the envelope `art`, bent; in its coordinates.
    fn enveloped(&self, envelope: &Envelope, art: &PrimPath, deep: usize) -> Vec<DrawItem> {
        let (shape, objects) = envelope::parts(self.stage, art);
        let to = |object: &PrimPath| {
            let parent = object.parent();
            parent.map_or(Affine::IDENTITY, |p| place::up_to(self.stage, &p, art))
        };
        let objects = objects.iter().rev();
        let items = objects.flat_map(|object| self.object(object, to(object), deep));
        let items: Vec<DrawItem> = items.collect();
        let shape = shape.map(|shape| {
            let mut out = BezPath::new();
            self.outlines(&shape, to(&shape), &mut out);
            out
        });
        envelope::distorted(envelope, items, shape.as_ref())
    }

    /// The box around the outlines of what is in the group `art`, in its coordinates.
    pub fn inside(&self, art: &PrimPath) -> Option<Rect> {
        let one = |object: &PrimPath| {
            let parent = object.parent()?;
            let to = place::up_to(self.stage, &parent, art);
            let items = self.object(object, to, 0);
            blend::outlined(&items).or_else(|| place::bounds(self.stage, object, to))
        };
        let all = query::artwork(self.stage, art);
        all.iter().filter_map(one).reduce(|all, one| all.union(one))
    }

    /// What is between the objects of the blend `art`, those too, the lowest first; in the
    /// coordinates `to` brings what is in it to. Of another thing: nothing.
    pub fn blend_steps(&self, art: &PrimPath, to: Affine) -> Vec<blend::Step> {
        let Some(blend) = self.stage.prim(art).and_then(|view| Blend::of(&view)) else {
            return Vec::new();
        };
        let place = |object: &PrimPath| match object.parent() {
            Some(parent) => to * place::up_to(self.stage, &parent, art),
            None => to,
        };
        self.blended(&blend, art, &place, 0)
    }

    /// The outlines of all paths in `art`; `to`: without where it is.
    fn outlines(&self, art: &PrimPath, to: Affine, out: &mut BezPath) {
        let Some(view) = self.stage.prim(art) else {
            return;
        };
        let own = to * Placed::of(&view).matrix();
        let outline = view.is_a(&PrimType::ART_PATH);
        if let Some(outline) = outline.then(|| shape::outline(&view)).flatten() {
            out.extend(own * place::bez_path(&outline));
        }
        if view.is_a(&PrimType::ART_TEXT) {
            return outlines_of(&self.text(art, &view, own), out);
        }
        for inside in query::artwork(self.stage, art) {
            let parent = inside.parent().unwrap_or_else(PrimPath::root);
            self.outlines(&inside, own * place::up_to(self.stage, &parent, art), out);
        }
    }

    fn clip(&self, object: &PrimPath, to: Affine) -> Option<ClipDraw> {
        let view = self.stage.prim(object)?;
        let own = to * Placed::of(&view).matrix();
        let path = match view.is_a(&PrimType::ART_PATH) {
            true => place::bez_path(&shape::outline(&view)?),
            // (Letters that cut.)
            false => {
                let mut path = BezPath::new();
                for item in self.text(object, &view, own) {
                    if let DrawItem::Fill(f) = item {
                        path.extend(own.inverse() * f.transform * f.path);
                    }
                }
                path
            }
        };
        let rule = fill_rule(&view, "fill");
        Some(ClipDraw {
            path,
            transform: own,
            rule,
        })
    }

    fn clip_looks(
        &self,
        object: Option<&PrimPath>,
        place: &dyn Fn(&PrimPath) -> Affine,
    ) -> (Vec<DrawItem>, Vec<DrawItem>) {
        let drawn = || {
            let object = object?;
            let view = self
                .stage
                .prim(object)
                .filter(|v| v.is_a(&PrimType::ART_PATH))?;
            let own = place(object) * Placed::of(&view).matrix();
            let path = linear(own) * place::bez_path(&shape::outline(&view)?);
            Some(self.looks(&view, &path, own, &[], None))
        };
        let (mut below, mut above) = (Vec::new(), Vec::new());
        for item in drawn().unwrap_or_default() {
            match item {
                DrawItem::Stroke(_) => above.push(item),
                _ => below.push(item),
            }
        }
        (below, above)
    }

    fn text(&self, art: &PrimPath, view: &PrimView<'_>, own: Affine) -> Vec<DrawItem> {
        let Some(Value::TextDocument(text)) = view.value("text:source") else {
            return Vec::new();
        };
        let along = Along::of(self.stage, art);
        let mut items = self
            .sources
            .text(art, text, along.as_ref())
            .unwrap_or_default();
        items.iter_mut().for_each(|i| place_item(i, own));
        items
    }

    fn masked(
        &self,
        mask: &PrimPath,
        items: Vec<DrawItem>,
        own: Affine,
        deep: usize,
    ) -> Vec<DrawItem> {
        let Some(view) = self.stage.prim(mask) else {
            return items;
        };
        let is =
            |attr: &str, usual: bool| view.value(attr).map_or(usual, |v| *v == Value::Bool(true));
        if !is("enabled", true) || items.is_empty() {
            return items;
        }
        let inside = query::artwork(self.stage, mask);
        let mut light = self.all(&inside, own, deep);
        if !is("clip", true) {
            // Light where nothing is.
            let area = bounds(&items).unwrap_or_default().inflate(1.0, 1.0);
            let sheet = FillDraw {
                path: area.to_path(0.1),
                transform: Affine::IDENTITY,
                rule: FillRule::NonZero,
                brush: Brush::Solid([1.0; 4]),
                opacity: 1.0,
            };
            light.insert(0, DrawItem::Fill(sheet));
        }
        let mut out = LayerDraw::new(1.0, BlendMode::Normal, items);
        out.mask = Some(Box::new(MaskDraw::light(light, is("inverted", false))));
        debug_assert!(out.mask.as_ref().is_some_and(|m| m.by == MaskBy::Light));
        vec![DrawItem::Layer(out)]
    }

    /// The fills and strokes of `view` on `path`, which has its size and direction and not its
    /// place; with `contents` where these go among them. `on`: what is done to one of them alone.
    fn looks(
        &self,
        view: &PrimView<'_>,
        path: &BezPath,
        own: Affine,
        on: &[(String, effects::Set)],
        mut contents: Option<Vec<DrawItem>>,
    ) -> Vec<DrawItem> {
        let mut out = Vec::new();
        for item in look::items(view).iter().rev() {
            if item == look::CONTENTS {
                out.extend(contents.take().unwrap_or_default());
                continue;
            }
            let of = |what: &str| view.value(&look::attr(item, what));
            if of("visible") == Some(&Value::Bool(false)) {
                continue;
            }
            let opacity = percent(view, &look::attr(item, "opacity"));
            let blend = blend(of("blend_mode"));
            let effects = on.iter().filter(|(name, _)| name == item);
            let effects: Vec<effects::Set> = effects.map(|(_, set)| set.clone()).collect();
            if effects.is_empty() {
                out.extend(self.one_look(view, item, path, own, (opacity as f32, blend)));
                continue;
            }
            // As of the whole: first the outline, then what is painted on it.
            let around = around_item(view, item);
            let (path, count) = effects::outlined(path.clone(), &effects, around);
            let plain = (1.0, BlendMode::Normal);
            let mut drawn = self.one_look(view, item, &path, own, plain);
            if count < effects.len() {
                drawn = self.with_effects(drawn, &effects[count..]);
            }
            out.extend(whole(drawn, opacity, blend, false));
        }
        out
    }

    /// The fill or stroke `item` of `view` on `path`, as [`Self::looks`] has it.
    fn one_look(
        &self,
        view: &PrimView<'_>,
        item: &str,
        path: &BezPath,
        own: Affine,
        (opacity, blend): (f32, BlendMode),
    ) -> Vec<DrawItem> {
        let [.., x, y] = own.as_coeffs();
        let transform = Affine::translate((x, y));
        let Some(brush) = self.brush(view, item, own) else {
            return Vec::new();
        };
        let stroked = item.starts_with("stroke");
        let outline = match stroked {
            true => stroke_outline(view, item, path),
            false => path.clone(),
        };
        if let Some(mut all) = self.pattern(view, item, &outline, own, transform) {
            if let DrawItem::Layer(l) = &mut all {
                (l.opacity, l.blend) = (opacity, blend);
            }
            return vec![all];
        }
        let drawn = match stroked {
            false => vec![DrawItem::Fill(FillDraw {
                path: path.clone(),
                transform,
                rule: fill_rule(view, item),
                brush,
                opacity,
            })],
            true => match self.more_than_a_line(view, item, path, transform, &brush) {
                Some(all) => whole(all, f64::from(opacity), BlendMode::Normal, false),
                None => stroke(view, item, path, transform, brush, opacity),
            },
        };
        match blend {
            BlendMode::Normal => drawn,
            _ => vec![DrawItem::Layer(LayerDraw::new(1.0, blend, drawn))],
        }
    }

    /// The fill or stroke `item` of the path `art` as it is drawn with what is done to it alone, but
    /// not seen through. `to`: from the coordinates of what it is in.
    pub fn item(&self, art: &PrimPath, item: &str, to: Affine) -> Vec<DrawItem> {
        let drawn = || {
            let view = self.stage.prim(art)?;
            let own = to * Placed::of(&view).matrix();
            let path = linear(own) * place::bez_path(&shape::outline(&view)?);
            let done = Done::of(self.stage, art);
            let effects = done.on(item);
            let (path, _) = effects::outlined(path, &done.whole, around(&view));
            let (path, count) = effects::outlined(path, &effects, around_item(&view, item));
            let plain = (1.0, BlendMode::Normal);
            let drawn = self.one_look(&view, item, &path, own, plain);
            Some(self.with_effects(drawn, &effects[count..]))
        };
        drawn().unwrap_or_default()
    }

    /// A picture of the brush at `path`: an ellipse as large as it is at a stroke width of 1, or
    /// the artwork as long as it is itself. The size is that of a page around it.
    pub fn brush_sample(&self, path: &PrimPath) -> Option<(VectorScene, [f64; 2])> {
        let brush = self.with_brush(path)?;
        let view = self.stage.prim(path)?;
        let (long, page) = match (&*brush, view.value("size")) {
            (crate::brush::Brush::Art(_), Some(Value::Vec2([w, _]))) => {
                let high = 2.0 * brush.reach(1.0);
                (*w, [w * 1.04, (high * 1.1).max(w * 0.1)])
            }
            (crate::brush::Brush::Pattern(tiles), _) => {
                // (Three of its sides.)
                let [w, h] = tiles.page();
                (w * 3.0, [w * 3.1, (h * 1.2).max(w * 0.3)])
            }
            _ => {
                let side = (2.2 * brush.reach(1.0)).max(32.0);
                (1e-3, [side; 2])
            }
        };
        let mut line = BezPath::new();
        line.move_to((-long / 2.0, 0.0));
        line.line_to((long / 2.0, 0.0));
        let transform = Affine::translate((page[0] / 2.0, page[1] / 2.0));
        let one = |(path, color)| {
            DrawItem::Fill(FillDraw {
                path,
                transform,
                rule: FillRule::NonZero,
                brush: Brush::Solid(color),
                opacity: 1.0,
            })
        };
        let all = brush.along(&line, 1.0, [0.0, 0.0, 0.0, 1.0]).into_iter();
        let items = all.map(one).collect();
        Some((VectorScene { items }, page))
    }

    /// What a stroke with a brush covers of `path`, the lowest first, and its colors. `None`: it
    /// has none, or none that is known.
    fn brushed(
        &self,
        view: &PrimView<'_>,
        item: &str,
        path: &BezPath,
        paint: &Brush,
    ) -> Option<Vec<(BezPath, [f32; 4])>> {
        let of = |what: &str| view.value(&look::attr(item, what));
        let brush = self.with_brush(of("brush")?.as_prim_ref()?)?;
        let width = of("width").and_then(Value::as_f64).unwrap_or(1.0);
        let color = match paint {
            Brush::Solid(color) => *color,
            // (Artwork has colors of its own.)
            Brush::Gradient(_) => [0.0, 0.0, 0.0, 1.0],
        };
        Some(brush.along(path, width, color))
    }

    /// What the stroke `item` of `view` covers of `path` if it has a brush: paths and colors.
    pub fn brush_outlines(
        &self,
        view: &PrimView<'_>,
        item: &str,
        path: &BezPath,
    ) -> Option<Vec<(BezPath, [f32; 4])>> {
        view.value(&look::attr(item, "brush"))?;
        let paint = self.brush(view, item, Affine::IDENTITY)?;
        self.brushed(view, item, path, &paint)
    }

    /// `None`: it is not painted.
    fn brush(&self, view: &PrimView<'_>, item: &str, own: Affine) -> Option<Brush> {
        let of = |what: &str| view.value(&look::attr(item, what));
        let number = |what: &str, or: f64| of(what).and_then(Value::as_f64).unwrap_or(or);
        let two = |what: &str, or: [f64; 2]| match of(what) {
            Some(Value::Vec2(v)) => *v,
            _ => or,
        };
        match of("kind").and_then(Value::as_str) {
            None | Some("none") => None,
            Some("gradient") => {
                let colors = match of("colors") {
                    Some(Value::FloatList(list)) => {
                        let count = |what: &str, or: f64| number(what, or).max(0.0) as usize;
                        let stops = count("color_stops", 2.0);
                        let mut colors =
                            GradientColors::parse(list, stops, count("opacity_stops", 0.0));
                        if let Some(Value::FloatList(inks)) = of("color_inks") {
                            for (color, inks) in
                                colors.colors.iter_mut().zip(inks.as_chunks::<4>().0)
                            {
                                color.1 = self.sources.ink(&self.drawing, *inks).unwrap_or(color.1);
                            }
                        }
                        colors
                    }
                    _ => GradientColors::default(),
                };
                let kind = match of("gradient_type").and_then(Value::as_str) {
                    Some("radial" | "freeform") => GradientKind::Radial {
                        highlight_length: number("highlight_length", 0.0),
                        highlight_angle: number("highlight_angle", 0.0),
                    },
                    _ => GradientKind::Linear,
                };
                let [w, h] = two("gradient_scale", [100.0; 2]).map(|v| v / 100.0);
                let turn = Affine::rotate(number("gradient_rotation", 0.0).to_radians());
                let point = |[x, y]: [f64; 2]| Point::new(x, y);
                Some(Brush::Gradient(Gradient {
                    kind,
                    start: point(two("start_point", [0.0; 2])),
                    end: point(two("end_point", [100.0, 0.0])),
                    stops: Gradient::stops_from_colors(&colors),
                    transform: linear(own) * turn * Affine::scale_non_uniform(w, h),
                }))
            }
            Some(kind) => {
                let is = kind == "swatch";
                let tint = if is { number("tint", 100.0) } else { 100.0 };
                let tint = tint.clamp(0.0, 100.0) / 100.0;
                let (color, ink) = swatches::color(self.stage, view, item);
                // (Of inks there is less; of light more.)
                let ink = match ink {
                    Some(Value::FloatList(all)) => {
                        Some(Value::FloatList(all.iter().map(|v| v * tint).collect()))
                    }
                    ink => ink,
                };
                // (Where nobody says how inks look it is the color that is beside them.)
                let printed = self.printed(ink.as_ref());
                let color = match (kind, printed) {
                    // (A pattern is grey until it is drawn.)
                    ("pattern", _) => Some([0.5; 3]),
                    (_, Some(color)) => Some(color),
                    _ => plain(color.as_ref()),
                };
                let [r, g, b] = color.unwrap_or([0.0; 3]);
                let part = if printed.is_some() { 1.0 } else { tint };
                let [r, g, b] = [r, g, b].map(|v| (1.0 - (1.0 - v) * part) as f32);
                let alpha = match of("color") {
                    Some(Value::Color([.., a])) => *a as f32,
                    _ => 1.0,
                };
                Some(Brush::Solid([r, g, b, alpha]))
            }
        }
    }

    /// How inks look here.
    fn printed(&self, ink: Option<&Value>) -> Option<[f64; 3]> {
        let Some(Value::FloatList(inks)) = ink else {
            return None;
        };
        let inks = <[f64; 4]>::try_from(inks.as_slice()).ok()?;
        self.sources.ink(&self.drawing, inks)
    }
}

fn plain(color: Option<&Value>) -> Option<[f64; 3]> {
    match color {
        Some(Value::Color([r, g, b, _])) => Some([*r, *g, *b]),
        _ => None,
    }
}

/// `to` without where it puts things.
fn linear(to: Affine) -> Affine {
    let [a, b, c, d, ..] = to.as_coeffs();
    Affine::new([a, b, c, d, 0.0, 0.0])
}

fn percent(view: &PrimView<'_>, attr: &str) -> f64 {
    let value = view.value(attr).and_then(Value::as_f64);
    (value.unwrap_or(100.0) / 100.0).clamp(0.0, 1.0)
}

fn blend(value: Option<&Value>) -> BlendMode {
    let token = value.and_then(Value::as_str);
    token
        .and_then(BlendMode::from_token)
        .unwrap_or(BlendMode::Normal)
}

fn fill_rule(view: &PrimView<'_>, item: &str) -> FillRule {
    let rule = view.value(&look::attr(item, "fill_rule"));
    rule.and_then(Value::as_str)
        .map_or(FillRule::NonZero, FillRule::from_token)
}

/// How far the outline of a stroke whose width changes is from it at most, in points.
const NEAR_ENOUGH: f64 = 0.02;

fn stroke(
    view: &PrimView<'_>,
    item: &str,
    path: &BezPath,
    transform: Affine,
    brush: Brush,
    opacity: f32,
) -> Vec<DrawItem> {
    let of = |what: &str| view.value(&look::attr(item, what));
    let number = |what: &str, or: f64| of(what).and_then(Value::as_f64).unwrap_or(or);
    let token = |what: &str| of(what).and_then(Value::as_str);
    let mut style = StrokeStyle {
        width: number("width", 1.0),
        cap: token("line_cap").map_or(LineCap::Butt, LineCap::from_token),
        join: token("line_join").map_or(LineJoin::Miter, LineJoin::from_token),
        miter_limit: number("miter_limit", 10.0),
        dashes: match of("dashes") {
            Some(Value::FloatList(dashes)) => dashes.clone(),
            _ => Vec::new(),
        },
        dash_offset: number("dash_offset", 0.0),
        ..StrokeStyle::default()
    };
    if style.width <= 0.0 {
        return Vec::new();
    }
    let align = token("align").unwrap_or("center").to_owned();
    if align != "center" {
        style.width *= 2.0;
    }
    let draw = match Widths::of(of("profile")) {
        Some(widths) => DrawItem::Fill(FillDraw {
            path: widths.outline(path, &style, NEAR_ENOUGH),
            transform,
            rule: FillRule::NonZero,
            brush,
            opacity,
        }),
        None => DrawItem::Stroke(StrokeDraw {
            path: path.clone(),
            transform,
            style,
            brush,
            opacity,
            outline: None,
        }),
    };
    if align == "center" {
        return vec![draw];
    }
    // Twice as wide, and only what is on one side of the outline.
    let mut side = path.clone();
    let mut rule = FillRule::NonZero;
    if align == "outside" {
        let far = path.bounding_box().inflate(1e4, 1e4);
        side.extend(far.to_path(0.1));
        rule = FillRule::EvenOdd;
    }
    let mut cut = LayerDraw::new(1.0, BlendMode::Normal, vec![draw]);
    cut.clip = Some(Box::new(ClipDraw {
        path: side,
        transform,
        rule,
    }));
    vec![DrawItem::Layer(cut)]
}

/// The outlines of letters. (Of those without a fill that of their stroke.)
fn outlines_of(letters: &[DrawItem], out: &mut BezPath) {
    let is_fill = |item: &DrawItem| matches!(item, DrawItem::Fill(_));
    let filled = letters.iter().any(is_fill);
    for item in letters {
        match item {
            DrawItem::Fill(f) => out.extend((f.transform * f.path.clone()).iter()),
            DrawItem::Stroke(s) if !filled => {
                out.extend((s.transform * s.path.clone()).iter());
            }
            DrawItem::Layer(l) => outlines_of(&l.items, out),
            _ => {}
        }
    }
}

/// How far the widest stroke of a path goes beyond its outline.
pub fn around(view: &PrimView<'_>) -> f64 {
    let all = look::items(view).into_iter();
    all.map(|item| around_item(view, &item)).fold(0.0, f64::max)
}

/// How far the fill or stroke `item` of a path goes beyond its outline.
pub fn around_item(view: &PrimView<'_>, item: &str) -> f64 {
    let of = |what: &str| view.value(&look::attr(item, what));
    let kind = of("kind").and_then(Value::as_str);
    let off = of("visible") == Some(&Value::Bool(false));
    if !item.starts_with("stroke") || off || kind.is_none_or(|kind| kind == "none") {
        return 0.0;
    }
    let wide = of("width").and_then(Value::as_f64).unwrap_or(1.0);
    let wide = wide * Widths::of(of("profile")).map_or(1.0, |w| w.most());
    match of("align").and_then(Value::as_str) {
        Some("inside") => 0.0,
        Some("outside") => wide,
        _ => wide / 2.0,
    }
}

/// Its faces lie side by side.
pub(crate) fn is_live_paint(view: &PrimView<'_>) -> bool {
    view.value("live:kind").and_then(Value::as_str) == Some("live_paint")
}

/// The faces of a live paint group: where two of them meet nothing of what is below is seen, as
/// in Illustrator. Those of one color are one outline.
fn side_by_side(items: Vec<DrawItem>) -> Vec<DrawItem> {
    let mut out = Vec::new();
    let mut faces: Vec<FillDraw> = Vec::new();
    let end = |faces: &mut Vec<FillDraw>, out: &mut Vec<DrawItem>| {
        let all = std::mem::take(faces).into_iter().map(DrawItem::Fill);
        let all: Vec<DrawItem> = all.collect();
        if all.len() < 2 {
            out.extend(all);
            return;
        }
        let mut layer = LayerDraw::new(1.0, BlendMode::Normal, all);
        layer.side_by_side = true;
        out.push(DrawItem::Layer(layer));
    };
    for item in items {
        let DrawItem::Fill(mut face) = item else {
            end(&mut faces, &mut out);
            out.push(item);
            continue;
        };
        // (Another gradient is another face: it lies as its face does.)
        if matches!(face.brush, Brush::Solid(_)) {
            face.path = face.transform * face.path;
            face.transform = Affine::IDENTITY;
        }
        // All in the same direction: on an edge that two have, one goes there and one back.
        if face.path.area() * face.transform.determinant() < 0.0 {
            face.path = face.path.reverse_subpaths();
        }
        let same = |f: &&mut FillDraw| {
            (&f.brush, f.opacity, f.rule) == (&face.brush, face.opacity, face.rule)
                && f.transform == face.transform
        };
        match faces.iter_mut().find(same) {
            Some(same) => same.path.extend(face.path),
            None => faces.push(face),
        }
    }
    end(&mut faces, &mut out);
    out
}

/// `piece` at each of `places`, and then brought elsewhere by `to`.
fn side_by(piece: &[DrawItem], places: &[Vec2], to: Affine) -> Vec<DrawItem> {
    let mut items = Vec::with_capacity(places.len() * piece.len());
    for at in places {
        let to = to * Affine::translate(*at);
        let from = items.len();
        items.extend(piece.iter().cloned());
        items[from..].iter_mut().for_each(|i| place_item(i, to));
    }
    items
}

/// What a stroke covers.
fn stroke_outline(view: &PrimView<'_>, item: &str, path: &BezPath) -> BezPath {
    let kind = view
        .value(&look::attr(item, "kind"))
        .and_then(Value::as_str);
    if kind != Some("pattern") {
        return BezPath::new();
    }
    let drawn = stroke(
        view,
        item,
        path,
        Affine::IDENTITY,
        Brush::Solid([0.0; 4]),
        1.0,
    );
    match drawn.as_slice() {
        [DrawItem::Stroke(s)] => {
            let options = bae_vector::kurbo::StrokeOpts::default();
            bae_vector::kurbo::stroke(
                s.path.elements().iter().copied(),
                &s.style.to_kurbo(),
                &options,
                0.05,
            )
        }
        [DrawItem::Fill(f)] => f.path.clone(),
        _ => path.clone(),
    }
}

/// `items` as one thing that is seen with `opacity` and `blend`.
fn whole(
    mut items: Vec<DrawItem>,
    opacity: f64,
    blend: BlendMode,
    isolated: bool,
) -> Vec<DrawItem> {
    let opacity = opacity as f32;
    if items.is_empty() || opacity == 1.0 && blend == BlendMode::Normal && !isolated {
        return items;
    }
    if let ([one], BlendMode::Normal) = (items.as_mut_slice(), blend) {
        let own = match one {
            DrawItem::Fill(f) => &mut f.opacity,
            DrawItem::Stroke(s) => &mut s.opacity,
            DrawItem::Image(i) => &mut i.opacity,
            DrawItem::Layer(l) => &mut l.opacity,
        };
        *own *= opacity;
        return items;
    }
    vec![DrawItem::Layer(LayerDraw::new(opacity, blend, items))]
}

/// Moves `item`, and what it is painted with.
pub fn place_item(item: &mut DrawItem, by: Affine) {
    match item {
        DrawItem::Fill(f) => f.transform = by * f.transform,
        DrawItem::Stroke(s) => s.transform = by * s.transform,
        DrawItem::Image(i) => i.transform = by * i.transform,
        DrawItem::Layer(l) => {
            l.items.iter_mut().for_each(|i| place_item(i, by));
            if let Some(clip) = &mut l.clip {
                clip.transform = by * clip.transform;
            }
            let mask = l.mask.iter_mut().flat_map(|m| &mut m.items);
            mask.for_each(|i| place_item(i, by));
        }
    }
}

/// `items` with the areas their strokes cover instead of these.
pub(crate) fn filled(items: &[DrawItem]) -> Vec<DrawItem> {
    let one = |item: &DrawItem| match item {
        DrawItem::Stroke(s) => {
            let outline = s.outline.clone().unwrap_or_else(|| {
                let path = s.path.iter();
                bae_vector::kurbo::stroke(path, &s.style.to_kurbo(), &Default::default(), 0.01)
            });
            DrawItem::Fill(FillDraw {
                path: outline,
                transform: s.transform,
                rule: FillRule::NonZero,
                brush: s.brush.clone(),
                opacity: s.opacity,
            })
        }
        DrawItem::Layer(l) => {
            let mut l = l.clone();
            l.items = filled(&l.items);
            DrawItem::Layer(l)
        }
        other => other.clone(),
    };
    items.iter().map(one).collect()
}

/// Where `items` are, with their strokes: to where these are, not how far they could be.
pub fn bounds(items: &[DrawItem]) -> Option<Rect> {
    let scene = VectorScene {
        items: filled(items),
    };
    scene.bounds(false)
}

/// Pieces of outlines in `items`, a stroke counted twice: about how much they are to draw.
fn weight(items: &[DrawItem]) -> usize {
    let of = |item: &DrawItem| match item {
        DrawItem::Fill(f) => f.path.elements().len(),
        DrawItem::Stroke(s) => 2 * s.path.elements().len(),
        DrawItem::Image(_) => 4,
        DrawItem::Layer(l) => {
            let clip = l.clip.as_ref().map_or(0, |c| c.path.elements().len());
            let mask = l.mask.as_ref().map_or(0, |m| weight(&m.items));
            8 + clip + mask + weight(&l.items)
        }
    };
    items.iter().map(of).sum()
}
