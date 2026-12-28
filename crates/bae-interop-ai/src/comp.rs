//! A frame of a comp as artwork: its layers as objects of Illustrator's, for the clipboard and for
//! files. Shapes, masks, solids and texts stay what they are, and pre-comps are groups; what no
//! outline can say (effects, footage, a layer seen at an angle) is a picture, which whoever has a
//! renderer draws.

use std::collections::HashMap;

use bae_anim::glam::{DMat3, DMat4};
use bae_anim::{EvaluatedComp, EvaluatedLayer, EvaluatedPrim, LayerSource, TrackMatte};
use bae_model::{BezierPath, LayerKind, PrimPath, PrimType, Time, Value};
use bae_vector::kurbo::{self, Affine, BezPath, Rect, Shape as _};
use bae_vector::path::{from_bez_path, to_bez_path};
use bae_vector::{
    BlendMode, Brush, Clock, Composite, DrawItem, FillRule, GradientStop, MergeMode, Offset,
    Operator, Paint, PaintKind, PathItem, PathSource, ShapeGroup, ShapeItem, StrokeStyle,
    VectorScene,
};

use crate::doc::{
    AiDocument, AiGroup, AiImage, AiItem, AiLayer, AiMask, AiPath, AiText, AiTextPath, Artboard,
};
use crate::flat::{self, Stroked};
use crate::native::{blends_in_illustrator, extent};

/// A frame, or something of it, as artwork.
#[derive(Clone, Debug, Default)]
pub struct Exported {
    /// The comp is the artboard.
    pub doc: AiDocument,
    /// What is not what it was, the topmost layer first.
    pub notes: Vec<Note>,
}

/// A layer that is something else now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub layer: String,
    pub what: Became,
}

macro_rules! became {
    ($($(#[$doc:meta])* $name:ident: $text:literal,)*) => {
        /// What became of a layer, and why.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Became {
            $($(#[$doc])* $name,)*
        }

        impl Became {
            pub const ALL: &[Became] = &[$(Became::$name,)*];

            /// What is said about the layer, in English.
            pub fn text(self) -> &'static str {
                match self {
                    $(Became::$name => $text,)*
                }
            }
        }
    };
}

became! {
    PictureOfEffects: "a picture, for its effects",
    PictureOfStyles: "a picture, for its layer styles",
    PictureOfThreeD: "a picture, for the angle it is seen at",
    PictureOfFootage: "a picture, as its footage is",
    PictureOfMasks: "a picture, for its feathered masks",
    PictureOfMatte: "a picture, for its track matte",
    Outlines: "outlines, for the text animators",
    OutlinesInSvg: "outlines: in an SVG text does not run down the page or along a path",
    PlainLetters: "without faux bold and italic: Illustrator has none",
    NormalMode: "in normal mode: Illustrator does not have its blending mode",
    LeftOut: "left out: an adjustment layer",
    NotDrawn: "missing: it could not be drawn",
}

impl Became {
    pub fn is_picture(self) -> bool {
        use Became::*;
        matches!(
            self,
            PictureOfEffects
                | PictureOfStyles
                | PictureOfThreeD
                | PictureOfFootage
                | PictureOfMasks
                | PictureOfMatte
        )
    }
}

/// A layer to be drawn: alone, with its masks, effects and matte, in full opacity.
#[derive(Clone, Copy, Debug)]
pub struct Shot<'a> {
    pub comp: &'a PrimPath,
    /// In that comp.
    pub time: Time,
    pub layer: &'a PrimPath,
}

/// The picture of a [`Shot`], without its empty edges.
#[derive(Clone, Debug)]
pub struct Picture {
    /// Where its first pixel is in the comp.
    pub at: [i32; 2],
    pub size: [u32; 2],
    /// Straight RGBA, 8 bits a channel.
    pub pixels: Vec<u8>,
}

/// Draws a layer; `None` where nothing of it is to be seen, or it cannot be drawn.
pub type Draw<'d> = &'d mut dyn FnMut(&Shot<'_>) -> Option<Picture>;

/// Pre-comps in one another deeper than this are pictures.
const MAX_DEPTH: usize = 16;

/// The line of an outline that has no paint of its own: a mask, a path.
const HAIRLINE: f64 = 1.0;

/// The frame `comp` as a document: a layer of Illustrator's for each that shows. `outlines`: texts
/// are shapes.
pub fn frame_artwork(comp: &EvaluatedComp, name: &str, outlines: bool, draw: Draw<'_>) -> Exported {
    let mut maker = Maker::new(outlines, draw);
    let by = square_pixels(comp);
    let shown = (0..comp.layers.len()).filter(|i| shows(&comp.layers[*i]));
    let layers = shown.filter_map(|i| {
        let item = maker.layer(comp, i, by, 0)?;
        let mut layer = AiLayer::new(&*comp.layers[i].name);
        layer.items = match item {
            // (The layer is the group.)
            AiItem::Group(g) if is_plain(&g) => g.items,
            item => vec![item],
        };
        Some(layer)
    });
    let layers = layers.collect();
    maker.finish(comp, name, layers)
}

/// The `layers` of `comp` as objects, each named after its layer; on its artboard where they are.
/// Those that are turned off (mattes, say) only where all of them are.
pub fn copied_artwork(
    comp: &EvaluatedComp,
    name: &str,
    layers: &[PrimPath],
    draw: Draw<'_>,
) -> Exported {
    let mut maker = Maker::new(false, draw);
    let by = square_pixels(comp);
    let all = comp.layers.iter().enumerate();
    let mut copied: Vec<(usize, &EvaluatedLayer)> = all
        .filter(|(_, l)| l.active && layers.contains(&l.path))
        .collect();
    if copied.iter().any(|(_, l)| l.visible) {
        copied.retain(|(_, l)| l.visible);
    }
    let mut layer = AiLayer::new(name);
    let objects = copied.iter();
    layer.items = objects
        .filter_map(|(i, _)| maker.layer(comp, *i, by, 0))
        .collect();
    maker.finish(comp, name, vec![layer])
}

/// Masks, shape groups and paths of the layers of `comp`, where they are.
pub fn copied_contents(comp: &EvaluatedComp, name: &str, contents: &[PrimPath]) -> Exported {
    let mut nothing = |_: &Shot<'_>| None;
    let mut maker = Maker::new(false, &mut nothing);
    let by = square_pixels(comp);
    let mut layer = AiLayer::new(name);
    for l in &comp.layers {
        let of_it: Vec<&PrimPath> = contents
            .iter()
            .filter(|c| l.path.is_ancestor_of(c))
            .collect();
        let Some(place) = place_of(comp, l).filter(|_| !of_it.is_empty()) else {
            continue;
        };
        let to_page = by * place;
        for mask in l.masks.iter().filter(|m| of_it.contains(&&m.path)) {
            let mut path = BezierPath::clone(&mask.shape);
            path.feather.clear();
            layer.items.push(AiItem::Path(bare(path, to_page)));
        }
        let names = names_in(&l.contents);
        maker.contents(l, &l.contents, &of_it, &names, to_page, &mut layer.items);
    }
    maker.finish(comp, name, vec![layer])
}

/// Whether something of `layer` is in the frame.
fn shows(layer: &EvaluatedLayer) -> bool {
    layer.visible && !layer.switches.guide
}

/// From the pixels of `comp` to its page, whose are square.
fn square_pixels(comp: &EvaluatedComp) -> Affine {
    Affine::scale_non_uniform(comp.pixel_aspect, 1.0)
}

/// Whether a group does nothing to what is in it.
fn is_plain(g: &AiGroup) -> bool {
    g.opacity == 1.0
        && g.blend == BlendMode::Normal
        && !g.isolated
        && g.clip.is_none()
        && g.clips.is_empty()
        && g.mask.is_none()
}

/// An outline without a paint, so that it can be seen.
fn bare(mut path: BezierPath, to_page: Affine) -> AiPath {
    flat::place(&mut path, to_page);
    let style = StrokeStyle {
        width: HAIRLINE,
        miter_limit: 10.0,
        ..StrokeStyle::default()
    };
    let black = Brush::Solid([0.0, 0.0, 0.0, 1.0]);
    AiPath::new(vec![path]).with_paint(plain(PaintKind::Stroke(style), black))
}

fn plain(kind: PaintKind, brush: Brush) -> Paint {
    Paint {
        kind,
        brush,
        opacity: 1.0,
        blend: BlendMode::Normal,
        composite: Composite::Below,
    }
}

/// Where the layer is in the comp, from its own pixels; `None` where it is seen at an angle.
fn place_of(comp: &EvaluatedComp, layer: &EvaluatedLayer) -> Option<Affine> {
    let m = &layer.world_matrix;
    if !layer.switches.three_d {
        return Some(Affine::new([
            m.x_axis.x, m.x_axis.y, m.y_axis.x, m.y_axis.y, m.w_axis.x, m.w_axis.y,
        ]));
    }
    let camera = comp.camera.and_then(|i| comp.layers[i].camera.as_ref());
    let (world, zoom) = match camera {
        Some(c) => (c.world_matrix, c.zoom),
        None => bae_anim::default_camera(comp.width, comp.height, comp.pixel_aspect),
    };
    // (What the camera's lens and lights do to it is not to be had with outlines.)
    if camera.is_some_and(|c| c.depth_of_field && c.aperture > 0.0) {
        return None;
    }
    let seen: DMat4 = world.inverse() * *m;
    let (w, h) = (f64::from(comp.width), f64::from(comp.height));
    let screen = |v: bae_anim::glam::DVec4| {
        let [x, y, z] = [v.x, v.y, v.z];
        bae_anim::glam::DVec3::new(zoom * x + w / 2.0 * z, zoom * y + h / 2.0 * z, z)
    };
    let map = DMat3::from_cols(
        screen(seen.x_axis),
        screen(seen.y_axis),
        screen(seen.w_axis),
    );
    let depth = map.z_axis.z;
    // Over this many pixels the depth may not change by a part in ten thousand.
    let turned = (map.x_axis.z.abs() + map.y_axis.z.abs()) * w.max(h) * 2.0;
    if depth < 1.0 || turned > depth * 1e-4 {
        return None;
    }
    let [x, y, at] = [map.x_axis, map.y_axis, map.z_axis].map(|v| v / depth);
    Some(Affine::new([x.x, x.y, y.x, y.y, at.x, at.y]))
}

/// Whether light falls on the layer, or it throws a shadow: its colours are not its own then.
fn is_lit(comp: &EvaluatedComp, layer: &EvaluatedLayer) -> bool {
    layer.switches.three_d
        && layer.material.as_ref().is_some_and(|m| m.accepts_lights)
        && comp.layers.iter().any(|l| l.light.is_some() && l.visible)
}

/// Whether an effect draws something: those that only hold numbers for expressions do not.
fn draws(effect: &bae_anim::EvaluatedEffect) -> bool {
    const CONTROLS: [&str; 8] = [
        "ADBE Angle Control",
        "ADBE Checkbox Control",
        "ADBE Color Control",
        "ADBE Dropdown Control",
        "ADBE Layer Control",
        "ADBE Point Control",
        "ADBE Point3D Control",
        "ADBE Slider Control",
    ];
    let name = effect.match_name.as_str();
    effect.enabled && !CONTROLS.contains(&name) && !bae_model::effect::is_pseudo(name)
}

/// The names of what is in a shape layer, by path.
fn names_in(contents: &[EvaluatedPrim]) -> HashMap<PrimPath, String> {
    fn add(prims: &[EvaluatedPrim], out: &mut HashMap<PrimPath, String>) {
        for prim in prims {
            let name = match prim.get("name") {
                Some(Value::String(name)) if !name.is_empty() => name.clone(),
                _ => prim.path.name().to_owned(),
            };
            out.insert(prim.path.clone(), name);
            add(&prim.children, out);
        }
    }
    let mut out = HashMap::new();
    add(contents, &mut out);
    out
}

type Names = HashMap<PrimPath, String>;

struct Maker<'d> {
    outlines: bool,
    draw: Draw<'d>,
    notes: Vec<Note>,
}

impl<'d> Maker<'d> {
    fn new(outlines: bool, draw: Draw<'d>) -> Self {
        Self {
            outlines,
            draw,
            notes: Vec::new(),
        }
    }

    fn finish(self, comp: &EvaluatedComp, name: &str, mut layers: Vec<AiLayer>) -> Exported {
        layers.retain(|l| !l.items.is_empty());
        let size = [
            f64::from(comp.width) * comp.pixel_aspect,
            f64::from(comp.height),
        ];
        let mut board = Artboard::new(name, size);
        board.layers = layers;
        Exported {
            doc: AiDocument {
                name: name.to_owned(),
                artboards: vec![board],
                ..AiDocument::default()
            },
            notes: self.notes,
        }
    }

    fn note(&mut self, layer: &EvaluatedLayer, what: Became) {
        self.notes.push(Note {
            layer: layer.name.to_string(),
            what,
        });
    }

    /// The layer with the number `i`, where `by` puts its comp: one object, named after it.
    fn layer(
        &mut self,
        comp: &EvaluatedComp,
        i: usize,
        by: Affine,
        depth: usize,
    ) -> Option<AiItem> {
        let layer = &comp.layers[i];
        match layer.kind {
            LayerKind::Null | LayerKind::Camera | LayerKind::Light | LayerKind::Audio => {
                return None;
            }
            _ => {}
        }
        if layer.switches.adjustment || layer.kind == LayerKind::Adjustment {
            self.note(layer, Became::LeftOut);
            return None;
        }
        let at = self.notes.len();
        let mut group = match self.outlined(comp, i, by, depth) {
            Ok(group) => group?,
            Err(why) => {
                // (What was said of the layers in it does not count now.)
                self.notes.truncate(at);
                self.picture(comp, layer, why, by)?
            }
        };
        let blend = BlendMode::from_token(&layer.blend_mode).filter(|b| blends_in_illustrator(*b));
        if blend.is_none() {
            self.note(layer, Became::NormalMode);
        }
        group.name = Some(layer.name.to_string());
        group.opacity = layer.opacity.clamp(0.0, 1.0);
        group.blend = blend.unwrap_or_default();
        Some(single(group))
    }

    /// What the layer draws and where it lets that be seen. `Err`: there are no outlines of it.
    fn outlined(
        &mut self,
        comp: &EvaluatedComp,
        i: usize,
        by: Affine,
        depth: usize,
    ) -> Result<Option<AiGroup>, Became> {
        let layer = &comp.layers[i];
        if layer.switches.effects && layer.effects.iter().any(draws) {
            return Err(Became::PictureOfEffects);
        }
        if layer.layer_styles.as_ref().is_some_and(|s| s.enabled) {
            return Err(Became::PictureOfStyles);
        }
        let extruded = comp.advanced_3d
            && layer.switches.three_d
            && layer.geometry.is_some_and(|g| g.extrusion_depth > 0.0);
        let place = place_of(comp, layer).filter(|_| {
            let letters = layer.switches.three_d && layer.switches.per_char_3d;
            !extruded && !letters && !is_lit(comp, layer) && layer.kind != LayerKind::Mesh
        });
        let to_page = by * place.ok_or(Became::PictureOfThreeD)?;
        // (Before anything is drawn that a picture of it all would have, too.)
        if has_soft_masks(layer) {
            return Err(Became::PictureOfMasks);
        }
        let matte = self.matte(comp, layer, by, depth)?;
        let hidden = |m: &AiMask| m.items.is_empty() && !m.inverted;
        if matte.as_ref().is_some_and(hidden) {
            return Ok(None);
        }
        let mut group = AiGroup::new(None);
        group.items = self.drawing(layer, to_page, depth)?;
        // (In a layer things blend with each other only.)
        group.isolated = group.items.iter().any(blends);
        if group.items.is_empty() {
            return Ok(None);
        }
        let within = || {
            let page = Rect::new(0.0, 0.0, comp.width.into(), comp.height.into());
            let seen = group.items.iter().filter_map(|i| extent(i, true));
            let all = seen.fold(by.transform_rect_bbox(page), |a, b| a.union(b));
            to_page.inverse().transform_rect_bbox(all).inflate(1.0, 1.0)
        };
        if let Some(clip) = clip_of(layer, &within) {
            group.clip = Some(clip.outlines(to_page));
            group.opacity = clip.opacity;
        }
        if let Some(matte) = matte {
            // (A group has either: what the masks leave is seen through the matte.)
            if group.clip.is_some() || group.opacity < 1.0 {
                let mut outer = AiGroup::new(None);
                outer.items = vec![AiItem::Group(group)];
                group = outer;
            }
            group.mask = Some(Box::new(matte));
        }
        if group.opacity < 1.0 {
            // (The layer's own opacity comes on top of the mask's.)
            let mut outer = AiGroup::new(None);
            outer.items = vec![AiItem::Group(group)];
            group = outer;
        }
        Ok(Some(group))
    }

    /// What the source of `layer` draws, the topmost first.
    fn drawing(
        &mut self,
        layer: &EvaluatedLayer,
        to_page: Affine,
        depth: usize,
    ) -> Result<Vec<AiItem>, Became> {
        if layer.kind == LayerKind::Shape {
            let mut warnings = Vec::new();
            let shapes = ShapeGroup::from_evaluated(&layer.contents, &mut warnings);
            let clock = clock_of(layer);
            return Ok(shape_items(
                &shapes,
                &names_in(&layer.contents),
                clock,
                to_page,
            ));
        }
        if layer.kind == LayerKind::Text {
            return Ok(self.text(layer, to_page));
        }
        match &layer.source {
            LayerSource::Asset { info, .. } => {
                let Some([r, g, b, a]) = info.solid_color.filter(|_| info.kind == "solid") else {
                    return match info.has_video {
                        true => Err(Became::PictureOfFootage),
                        false => Ok(Vec::new()),
                    };
                };
                let area = Rect::new(0.0, 0.0, info.width.into(), info.height.into());
                let brush = Brush::Solid([r, g, b, a].map(|v| v.clamp(0.0, 1.0) as f32));
                let path = AiPath::new(from_bez_path(&(to_page * area.to_path(0.1))))
                    .with_paint(plain(PaintKind::Fill(FillRule::NonZero), brush));
                Ok(vec![AiItem::Path(path)])
            }
            LayerSource::Comp { nested, .. } => {
                let Some(nested) = nested else {
                    return Ok(Vec::new());
                };
                if depth >= MAX_DEPTH {
                    return Err(Became::PictureOfFootage);
                }
                let shown = (0..nested.layers.len()).filter(|i| shows(&nested.layers[*i]));
                let items = shown.filter_map(|i| self.layer(nested, i, to_page, depth + 1));
                let items: Vec<AiItem> = items.collect();
                // Its edges cut what goes beyond them, unless it is collapsed.
                let edges = Rect::new(0.0, 0.0, nested.width.into(), nested.height.into());
                let around = to_page.transform_rect_bbox(edges).inflate(0.01, 0.01);
                let beyond =
                    |item: &AiItem| extent(item, true).is_some_and(|e| e.union(around) != around);
                if layer.switches.collapse_transformation || !items.iter().any(beyond) {
                    return Ok(items);
                }
                let mut cut = AiGroup::new(None);
                cut.clip = Some(from_bez_path(&(to_page * edges.to_path(0.1))));
                cut.items = items;
                Ok(vec![AiItem::Group(cut)])
            }
            LayerSource::None => Ok(Vec::new()),
        }
    }

    /// The matte of `layer` as an opacity mask.
    fn matte(
        &mut self,
        comp: &EvaluatedComp,
        layer: &EvaluatedLayer,
        by: Affine,
        depth: usize,
    ) -> Result<Option<AiMask>, Became> {
        let Some(at) = layer
            .track_matte_layer
            .filter(|_| layer.track_matte != TrackMatte::None)
        else {
            return Ok(None);
        };
        let of = &comp.layers[at];
        let mut items = Vec::new();
        if of.active {
            let notes = self.notes.len();
            let drawn = self.outlined(comp, at, by, depth + 1);
            self.notes.truncate(notes);
            if let Some(mut group) = drawn.map_err(|_| Became::PictureOfMatte)? {
                // (Illustrator has no mask in a mask.)
                if has_mask(&group) {
                    return Err(Became::PictureOfMatte);
                }
                group.opacity *= of.opacity.clamp(0.0, 1.0);
                items.push(AiItem::Group(group));
            }
        }
        let by_light = matches!(
            layer.track_matte,
            TrackMatte::Luma | TrackMatte::LumaInverted
        );
        if !by_light {
            items.iter_mut().for_each(whiten);
        }
        Ok(Some(AiMask {
            inverted: matches!(
                layer.track_matte,
                TrackMatte::AlphaInverted | TrackMatte::LumaInverted
            ),
            items,
        }))
    }

    /// `layer` drawn by a renderer.
    fn picture(
        &mut self,
        comp: &EvaluatedComp,
        layer: &EvaluatedLayer,
        why: Became,
        by: Affine,
    ) -> Option<AiGroup> {
        let shot = Shot {
            comp: &comp.path,
            time: comp.time,
            layer: &layer.path,
        };
        let Some(picture) = (self.draw)(&shot) else {
            self.note(layer, Became::NotDrawn);
            return None;
        };
        self.note(layer, why);
        let [x, y] = picture.at.map(f64::from);
        let mut group = AiGroup::new(None);
        group.items.push(AiItem::Image(AiImage {
            name: Some(layer.name.to_string()),
            size: picture.size,
            pixels: Some(picture.pixels.into()),
            file: None,
            to_board: by * Affine::translate((x, y)),
            opacity: 1.0,
            blend: BlendMode::Normal,
            hidden: false,
            clips: Vec::new(),
            tile: None,
            blends: false,
        }));
        Some(group)
    }

    /// The text of `layer`: letters where Illustrator can have them so, else their outlines.
    fn text(&mut self, layer: &EvaluatedLayer, to_page: Affine) -> Vec<AiItem> {
        let Some(document) = &layer.text else {
            return Vec::new();
        };
        if document.text.trim().is_empty() {
            return Vec::new();
        }
        // (Leaning letters are all Illustrator has of what animators do.)
        let slant = slant_of(&layer.text_animators);
        let animated = slant.is_none() && layer.text_animators.iter().any(animates);
        let on_path = layer.text_path.as_ref().map(|options| {
            let mask = layer.masks.iter().find(|m| m.path == options.mask);
            let along = mask.filter(|_| options.perpendicular && !options.force_alignment);
            along.map(|mask| AiTextPath {
                path: BezierPath::clone(&mask.shape),
                margins: [options.first_margin, options.last_margin],
                reversed: options.reverse,
            })
        });
        let letters = !self.outlines && !animated && !matches!(on_path, Some(None));
        if letters {
            let style = &document.style;
            let runs = document.runs.iter().map(|r| &r.style);
            let faux = |s: &bae_model::TextStyle| s.faux_bold || s.faux_italic;
            if runs.chain([style]).any(faux) {
                self.note(layer, Became::PlainLetters);
            }
            let mut text = AiText::new(&*document.text, &*style.font, style.font_size);
            text.document = Some(document.clone());
            text.path = on_path.flatten().map(Box::new);
            // (Nothing is to be seen of a text without a size.)
            let lean = Affine::new([1.0, 0.0, -slant.unwrap_or(0.0), 1.0, 0.0, 0.0]);
            let placed = text.placed(to_page * lean);
            return placed.map(AiItem::Text).into_iter().collect();
        }
        if !self.outlines {
            self.note(layer, Became::Outlines);
        }
        let layout = crate::letters::with_fonts(|fonts| bae_text::layout_layer(fonts, layer));
        crate::letters::items(&layout, &document.text, to_page)
    }

    /// Those of `prims`, the contents of the shape layer `layer`, that are among `wanted`.
    fn contents(
        &mut self,
        layer: &EvaluatedLayer,
        prims: &[EvaluatedPrim],
        wanted: &[&PrimPath],
        names: &Names,
        to_page: Affine,
        out: &mut Vec<AiItem>,
    ) {
        for prim in prims {
            let group = prim.prim_type.as_ref() == Some(&PrimType::SHAPE_GROUP);
            if wanted.contains(&&prim.path) {
                let mut warnings = Vec::new();
                let shapes = ShapeGroup::from_evaluated(std::slice::from_ref(prim), &mut warnings);
                let mut items = shape_items(&shapes, names, clock_of(layer), to_page);
                if items.is_empty() {
                    // A path alone, or a group without a paint.
                    let paths = outlines_in(&shapes, to_page);
                    let bare = |p| AiItem::Path(bare(p, Affine::IDENTITY));
                    items.extend(paths.into_iter().map(bare));
                }
                out.append(&mut items);
                continue;
            }
            let mut inside = to_page;
            if group {
                let mut warnings = Vec::new();
                let shapes = ShapeGroup::from_evaluated(std::slice::from_ref(prim), &mut warnings);
                if let Some(ShapeItem::Group(g)) = shapes.items.first() {
                    inside *= g.transform.matrix();
                }
            }
            self.contents(layer, &prim.children, wanted, names, inside, out);
        }
    }
}

fn clock_of(layer: &EvaluatedLayer) -> Clock {
    Clock {
        seconds: layer.layer_time.as_seconds(),
        layer: layer.index,
    }
}

/// Every path in `group`, painted or not.
fn outlines_in(group: &ShapeGroup, to_page: Affine) -> Vec<BezierPath> {
    let to_page = to_page * group.transform.matrix();
    let one = |item: &ShapeItem| match item {
        ShapeItem::Group(g) => outlines_in(g, to_page),
        ShapeItem::Path(p) => {
            let mut path = p.to_bezier();
            flat::place(&mut path, to_page);
            vec![path]
        }
        _ => Vec::new(),
    };
    group.items.iter().flat_map(one).collect()
}

/// `group` as the one thing in it, where that can have its name, opacity and mode itself.
fn single(mut group: AiGroup) -> AiItem {
    if group.items.len() != 1 || group.clip.is_some() || group.mask.is_some() {
        return AiItem::Group(group);
    }
    let mut only = group.items.pop().expect("there is one");
    let (name, opacity, blend) = match &mut only {
        AiItem::Group(g) => (&mut g.name, &mut g.opacity, &mut g.blend),
        AiItem::Path(p) => (&mut p.name, &mut p.opacity, &mut p.blend),
        AiItem::Text(t) => (&mut t.name, &mut t.opacity, &mut t.blend),
        AiItem::Image(i) => (&mut i.name, &mut i.opacity, &mut i.blend),
    };
    // (What blends in a layer does not blend with what is below that.)
    if *blend != BlendMode::Normal && group.isolated {
        group.items.push(only);
        return AiItem::Group(group);
    }
    *name = group.name.take().or(name.take());
    *opacity *= group.opacity;
    if *blend == BlendMode::Normal {
        *blend = group.blend;
    }
    if let AiItem::Group(g) = &mut only {
        g.isolated |= group.isolated;
    }
    only
}

/// Whether `item`, or something in it, mixes with what is below it.
fn blends(item: &AiItem) -> bool {
    match item {
        AiItem::Group(g) => {
            g.blend != BlendMode::Normal || !g.isolated && g.items.iter().any(blends)
        }
        AiItem::Path(p) => {
            p.blend != BlendMode::Normal || p.paints.iter().any(|p| p.blend != BlendMode::Normal)
        }
        AiItem::Text(t) => t.blend != BlendMode::Normal,
        AiItem::Image(i) => i.blend != BlendMode::Normal,
    }
}

fn has_mask(group: &AiGroup) -> bool {
    let inside = |i: &AiItem| matches!(i, AiItem::Group(g) if has_mask(g));
    group.mask.is_some() || group.items.iter().any(inside)
}

/// Makes `item` white: as light as it is opaque.
pub(crate) fn whiten(item: &mut AiItem) {
    let white = |c: &mut [f32; 4]| c[..3].fill(1.0);
    match item {
        AiItem::Group(g) => g.items.iter_mut().for_each(whiten),
        AiItem::Path(p) => {
            for paint in &mut p.paints {
                match &mut paint.brush {
                    Brush::Solid(c) => white(c),
                    Brush::Gradient(g) => {
                        let color = |s: &mut GradientStop| white(&mut s.color);
                        g.stops.iter_mut().for_each(color);
                    }
                }
            }
        }
        AiItem::Text(t) => {
            if let Some(document) = &mut t.document {
                let runs = document.runs.iter_mut().map(|r| &mut r.style);
                for style in runs.chain([&mut document.style]) {
                    style.fill_color[..3].fill(1.0);
                    if let Some(color) = &mut style.stroke_color {
                        color[..3].fill(1.0);
                    }
                }
            }
        }
        AiItem::Image(i) => {
            if let Some(pixels) = &mut i.pixels {
                let mut new = pixels.to_vec();
                for pixel in new.as_chunks_mut::<4>().0 {
                    pixel[..3].fill(255);
                }
                *pixels = new.into();
            }
        }
    }
}

/// How far the letters of a text lean to the right for each pixel they go up, where that is all its
/// animators do: a text that came from Illustrator so.
fn slant_of(animators: &[EvaluatedPrim]) -> Option<f64> {
    let [one] = animators else { return None };
    let plain = |name: &str| matches!(name, "name" | "enabled" | "animator:skew");
    if !one.children.is_empty() || !one.attrs.keys().all(plain) || !animates(one) {
        return None;
    }
    one.f64("animator:skew").map(|v| v.to_radians().tan())
}

/// Whether a group of text animators does anything: one without properties does not.
fn animates(animator: &EvaluatedPrim) -> bool {
    let on = animator.get("enabled").and_then(Value::as_bool) != Some(false);
    on && !(animator.children.is_empty() && animator.attrs.is_empty())
}

/// What `group` draws, the topmost first; where its own matrix has put it already, and without
/// its opacity and mode.
fn shape_items(group: &ShapeGroup, names: &Names, clock: Clock, to_page: Affine) -> Vec<AiItem> {
    let operates = |i: &ShapeItem| matches!(i, ShapeItem::Operator(op) if !matches!(op, Operator::Unsupported(_)));
    let first = |what: &dyn Fn(&ShapeItem) -> bool| group.items.iter().position(what);
    let last_paint = (group.items.iter()).rposition(|i| matches!(i, ShapeItem::Paint(_)));
    // A paint that is on the paths of a group above it, too.
    let shares = first(&|i| matches!(i, ShapeItem::Group(g) if has_paths(g)))
        .zip(last_paint)
        .is_some_and(|(group, paint)| group < paint);
    if group.items.iter().any(operates) || shares {
        let mut plain = group.clone();
        plain.transform = Default::default();
        plain.blend = BlendMode::Normal;
        let scene = VectorScene::at(&plain, clock);
        return flat::objects(&scene.items, to_page);
    }
    // One entry for each thing drawn; what goes above the one before it comes before that in it.
    let mut drawn: Vec<Vec<AiItem>> = Vec::new();
    let mut outlines: Vec<BezierPath> = Vec::new();
    let mut whole = BezPath::new();
    // Whether the last thing drawn is on the same outlines.
    let mut same = false;
    for item in &group.items {
        match item {
            ShapeItem::Path(p) => {
                let path = p.to_bezier();
                bae_vector::path::append_bezier(&path, &mut whole);
                let mut path = path;
                path.feather.clear();
                flat::place(&mut path, to_page);
                if !path.vertices.is_empty() {
                    outlines.push(path);
                    same = false;
                }
            }
            ShapeItem::Group(g) => {
                same = false;
                let inside = to_page * g.transform.matrix();
                let mut inner = AiGroup::new(g.path.as_ref().and_then(|p| names.get(p)).cloned());
                inner.items = shape_items(g, names, clock, inside);
                inner.opacity = (g.transform.opacity / 100.0).clamp(0.0, 1.0);
                inner.blend = match blends_in_illustrator(g.blend) {
                    true => g.blend,
                    false => BlendMode::Normal,
                };
                if !inner.items.is_empty() {
                    drawn.push(vec![single(inner)]);
                }
            }
            ShapeItem::Paint(paint) => {
                if outlines.is_empty() || paint.opacity <= 0.0 {
                    continue;
                }
                let new = painted(paint, &whole, &outlines, to_page);
                let above = paint.composite == Composite::Above;
                let Some(last) = drawn.last_mut() else {
                    drawn.push(vec![AiItem::Path(new)]);
                    same = true;
                    continue;
                };
                let on = if above {
                    last.first_mut()
                } else {
                    last.last_mut()
                };
                match on {
                    // Another paint on the same object.
                    Some(AiItem::Path(on)) if same && on.subpaths == new.subpaths => {
                        let at = if above { 0 } else { on.paints.len() };
                        on.paints.splice(at..at, new.paints);
                    }
                    _ if above => last.insert(0, AiItem::Path(new)),
                    _ => {
                        drawn.push(vec![AiItem::Path(new)]);
                        same = true;
                    }
                }
            }
            ShapeItem::Operator(_) => {}
        }
    }
    drawn.into_iter().flatten().collect()
}

fn has_paths(group: &ShapeGroup) -> bool {
    group.items.iter().any(|i| match i {
        ShapeItem::Path(_) => true,
        ShapeItem::Group(g) => has_paths(g),
        _ => false,
    })
}

/// `paint` on `outlines`; `whole`: these before they were put on the page.
fn painted(paint: &Paint, whole: &BezPath, outlines: &[BezierPath], to_page: Affine) -> AiPath {
    let brush = flat::placed(&paint.brush, to_page);
    let on = |outlines: Vec<BezierPath>, kind: PaintKind| {
        let mut new = AiPath::new(outlines);
        new.paints.push(Paint {
            kind,
            brush: brush.clone(),
            opacity: paint.opacity,
            blend: match blends_in_illustrator(paint.blend) {
                true => paint.blend,
                false => BlendMode::Normal,
            },
            composite: Composite::Below,
        });
        new
    };
    match &paint.kind {
        PaintKind::Fill(rule) => on(outlines.to_vec(), PaintKind::Fill(*rule)),
        PaintKind::Stroke(style) => match flat::stroked(whole, style, to_page) {
            Stroked::Line(style) => on(outlines.to_vec(), PaintKind::Stroke(style)),
            Stroked::Outline(outline) => on(outline, PaintKind::Fill(FillRule::NonZero)),
        },
    }
}

/// What the masks of a layer let through.
struct Clip {
    /// In the layer's pixels, of the non-zero rule.
    paths: Vec<BezierPath>,
    /// Of all of it.
    opacity: f64,
}

impl Clip {
    fn outlines(&self, to_page: Affine) -> Vec<BezierPath> {
        let mut paths = self.paths.clone();
        paths.iter_mut().for_each(|p| flat::place(p, to_page));
        paths
    }
}

/// `a` and `b` as one outline.
fn combined(a: &BezPath, b: &BezPath, mode: MergeMode) -> BezPath {
    let item = |path: &BezPath| {
        from_bez_path(path).into_iter().map(|p| {
            ShapeItem::Path(PathItem {
                source: PathSource::Bezier(p.into()),
                direction: bae_vector::Direction::Normal,
            })
        })
    };
    // (Each is one outline of several, as a group's paths are to an operator.)
    let one = |path: &BezPath| {
        let mut group = ShapeGroup::new();
        group.items.extend(item(path));
        let merge = ShapeItem::Operator(Operator::Merge(MergeMode::Merge));
        group.items.push(merge);
        ShapeItem::Group(group)
    };
    painted_outline(vec![
        one(a),
        one(b),
        ShapeItem::Operator(Operator::Merge(mode)),
    ])
}

/// `path` with `by` more around it.
fn grown(path: &BezPath, by: f64) -> BezPath {
    let mut items: Vec<ShapeItem> = from_bez_path(path)
        .into_iter()
        .map(|mut p| {
            p.closed = true;
            ShapeItem::Path(PathItem {
                source: PathSource::Bezier(p.into()),
                direction: bae_vector::Direction::Normal,
            })
        })
        .collect();
    items.push(ShapeItem::Operator(Operator::Offset(Offset {
        amount: by,
        join: kurbo::Join::Round,
        miter_limit: 4.0,
        copies: 1.0,
        copy_offset: 1.0,
    })));
    painted_outline(items)
}

/// What a fill at the end of `items` is on.
fn painted_outline(mut items: Vec<ShapeItem>) -> BezPath {
    let white = Brush::Solid([1.0; 4]);
    items.push(ShapeItem::Paint(plain(
        PaintKind::Fill(FillRule::NonZero),
        white,
    )));
    let mut group = ShapeGroup::new();
    group.items = items;
    let scene = VectorScene::from_group(&group);
    match scene.items.into_iter().next() {
        Some(DrawItem::Fill(f)) => f.transform * f.path,
        _ => BezPath::new(),
    }
}

/// The masks of `layer` that hide something of it: not the line of its text, nor what an effect
/// is limited to.
fn masks_of(layer: &EvaluatedLayer) -> Vec<&bae_anim::EvaluatedMask> {
    let along = layer.text_path.as_ref().map(|t| &t.mask);
    let limits = |mask: &PrimPath| layer.effects.iter().any(|e| e.mask.as_ref() == Some(mask));
    let hides = |m: &&bae_anim::EvaluatedMask| {
        m.mode != "none" && along != Some(&m.path) && !limits(&m.path)
    };
    layer.masks.iter().filter(hides).collect()
}

/// Whether the masks let something half through that is not all the same.
fn has_soft_masks(layer: &EvaluatedLayer) -> bool {
    let masks = masks_of(layer);
    masks.iter().any(|m| {
        let half = m.opacity < 1.0 && (masks.len() > 1 || m.mode == "subtract" || m.inverted);
        m.feather != [0.0; 2] || !m.shape.feather.is_empty() || half
    })
}

/// The masks of `layer` as one clipping path. `within` is a box around all it draws.
fn clip_of(layer: &EvaluatedLayer, within: &dyn Fn() -> Rect) -> Option<Clip> {
    let masks = masks_of(layer);
    if masks.is_empty() {
        return None;
    }
    // One that shows what is in it stays the path it is.
    let outline = |m: &bae_anim::EvaluatedMask| {
        let mut path = BezierPath::clone(&m.shape);
        path.closed = true;
        let mut paths = vec![path];
        crate::clip::nonzero(&mut paths);
        paths
    };
    if let [one] = masks.as_slice()
        && !one.inverted
        && one.expansion == 0.0
        && one.mode != "subtract"
    {
        return Some(Clip {
            paths: outline(one),
            opacity: one.opacity.clamp(0.0, 1.0),
        });
    }
    let all = within().to_path(0.1);
    let mut seen: Option<BezPath> = None;
    for mask in &masks {
        let mut shape = BezPath::new();
        for path in outline(mask) {
            shape.extend(to_bez_path(&path).iter());
        }
        if mask.expansion != 0.0 {
            shape = grown(&shape, mask.expansion);
        }
        if mask.inverted {
            shape = combined(&all, &shape, MergeMode::Subtract);
        }
        let (before, mode) = match (mask.mode.as_str(), seen.take()) {
            ("subtract", None) => (all.clone(), MergeMode::Subtract),
            (_, None) => {
                seen = Some(shape);
                continue;
            }
            ("subtract", Some(before)) => (before, MergeMode::Subtract),
            ("intersect" | "darken", Some(before)) => (before, MergeMode::Intersect),
            ("difference", Some(before)) => (before, MergeMode::Exclude),
            (_, Some(before)) => (before, MergeMode::Add),
        };
        seen = Some(combined(&before, &shape, mode));
    }
    let opacity = match masks.as_slice() {
        [one] => one.opacity.clamp(0.0, 1.0),
        _ => 1.0,
    };
    let paths = from_bez_path(&seen.unwrap_or_default());
    Some(Clip { paths, opacity })
}
