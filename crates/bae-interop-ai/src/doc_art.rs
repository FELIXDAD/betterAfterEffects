//! What a reader made of a file without Illustrator's own data, as objects of a drawing: a PDF, an
//! SVG, and what other programs copy.

use std::collections::BTreeMap;
use std::sync::Arc;

use bae_draw::effects::{BLENDS, GAUSSIAN_BLUR, OUTER_GLOW, SHADOW};
use bae_draw::{NewArt, NewArtboard, NewEffect, NewKind, NewMask, place};
use bae_model::outline::Outline;
use bae_model::{BezierPath, Value};
use bae_vector::kurbo::{Affine, Point, Rect, Shape as _, Vec2};
use bae_vector::{BlendMode, Brush, FillRule, PaintKind};

use crate::doc::{
    AiDocument, AiEffect, AiGroup, AiImage, AiItem, AiLight, AiMask, AiPath, AiText, AiTile,
};
use crate::flat;
use crate::import::{ae_gradient_colors, blend_token};
use crate::native::drawing::{
    Kept, KeptKind, OpenedDrawing, OpenedPattern, gradient, outline_of, pattern_path, picture_path,
    stroke_style, text_art, transform,
};
use crate::unlike::Difference;

/// Pixels an inch of the effects of a new drawing: the radius of a blur is said in them.
pub(crate) const PIXELS: f64 = 300.0;

/// Points a side of an artboard may have.
const SIDES: [f64; 2] = [1.0, 16383.0];

/// `doc` as a drawing: each page is an artboard, layers of one name on several pages are one.
pub fn drawing_of(doc: &AiDocument) -> OpenedDrawing {
    let mut out = OpenedDrawing::default();
    let mut maker = Maker::default();
    let mut layers: Vec<NewArt> = Vec::new();
    for board in &doc.artboards {
        let name = Some(board.name.trim()).filter(|n| !n.is_empty());
        out.artboards.push(NewArtboard {
            name: name.map(str::to_owned),
            size: Some(board.size.map(|v| v.clamp(SIDES[0], SIDES[1]))),
            origin: Some(board.origin),
        });
        let to = Affine::translate((board.origin[0], board.origin[1]));
        // (Two of one name on one page stay two.)
        let before = layers.len();
        let mut taken = vec![false; before];
        for layer in &board.layers {
            let mut new = maker.items(&layer.items, to);
            let same = (0..before)
                .find(|i| !taken[*i] && layers[*i].name.as_deref() == Some(&*layer.name));
            if let Some(i) = same {
                taken[i] = true;
                if let NewKind::Layer { objects } = &mut layers[i].kind {
                    objects.append(&mut new);
                }
                continue;
            }
            let mut set = BTreeMap::new();
            if !layer.visible {
                set.insert("visible".into(), Value::Bool(false));
            }
            if layer.locked {
                set.insert("locked".into(), Value::Bool(true));
            }
            let kind = NewKind::Layer { objects: new };
            layers.push(NewArt {
                name: Some(layer.name.clone()).filter(|n| !n.is_empty()),
                ..art(kind, set)
            });
        }
    }
    out.layers = layers;
    (out.pictures, out.patterns) = (maker.pictures, maker.patterns);
    out.notes = doc.unlike.iter().filter_map(kept).collect();
    out.notes.sort_unstable();
    out.notes.dedup();
    out
}

fn kept(unlike: &crate::Unlike) -> Option<Kept> {
    use Difference as D;
    let what = match unlike.what {
        // (A drawing has them.)
        D::OpacityMask | D::GroupBlending | D::Knockout | D::Pattern | D::PatternBlending => {
            return None;
        }
        D::LargeCanvas | D::Clip | D::Dashes | D::StretchedStroke | D::Effect => {
            KeptKind::Appearance
        }
        D::Gradient => KeptKind::Gradient,
        D::Mesh => KeptKind::Mesh,
        D::SlantedImage | D::Image => KeptKind::Picture,
        _ => KeptKind::Text,
    };
    Some(Kept {
        what,
        object: unlike.object.clone(),
    })
}

fn art(kind: NewKind, set: BTreeMap<String, Value>) -> NewArt {
    NewArt {
        kind,
        name: None,
        set,
        mask: None,
        effects: Vec::new(),
    }
}

/// How an object is seen as a whole.
fn seen(opacity: f64, blend: BlendMode, hidden: bool) -> BTreeMap<String, Value> {
    let mut set = BTreeMap::new();
    if opacity < 1.0 {
        set.insert("transform:opacity".into(), percent(opacity));
    }
    if blend != BlendMode::Normal {
        set.insert("blend_mode".into(), Value::Enum(blend_token(blend).into()));
    }
    if hidden {
        set.insert("visible".into(), Value::Bool(false));
    }
    set
}

fn percent(of_one: f64) -> Value {
    Value::Float((of_one.max(0.0) * 1e8).round() / 1e6)
}

fn outline(paths: &[BezierPath], to: Affine) -> Outline {
    let mut all = Outline::default();
    for path in paths {
        let path = to * bae_vector::path::to_bez_path(path);
        all.contours.extend(outline_of(&path).contours);
    }
    all.contours.retain(|c| !c.anchors.is_empty());
    for anchor in all.contours.iter_mut().flat_map(|c| &mut c.anchors) {
        anchor.smooth = is_smooth(anchor.into, anchor.out);
    }
    all
}

/// Whether two handles are in one line, away from each other.
fn is_smooth(into: [f64; 2], out: [f64; 2]) -> bool {
    let (into, out) = (Vec2::new(into[0], into[1]), Vec2::new(out[0], out[1]));
    let long = into.hypot() * out.hypot();
    long > 1e-9 && into.dot(out) < 0.0 && into.cross(out).abs() < 0.01 * long
}

/// A pattern: its number, and where its pieces are on the page.
type Laid = (usize, Affine);

#[derive(Default)]
struct Maker {
    pictures: Vec<AiImage>,
    patterns: Vec<OpenedPattern>,
    /// What those are made of.
    tiles: Vec<Arc<AiTile>>,
}

impl Maker {
    fn items(&mut self, items: &[AiItem], to: Affine) -> Vec<NewArt> {
        items.iter().filter_map(|i| self.item(i, to)).collect()
    }

    fn item(&mut self, item: &AiItem, to: Affine) -> Option<NewArt> {
        match item {
            AiItem::Group(group) => self.group(group, to),
            AiItem::Path(path) => self.path(path, to, None),
            AiItem::Text(text) => Some(clipped(self.text(text, to), &text.clips, to)),
            AiItem::Image(image) => Some(clipped(self.image(image, to)?, &image.clips, to)),
        }
    }

    /// `None`: there is nothing in it.
    fn group(&mut self, group: &AiGroup, to: Affine) -> Option<NewArt> {
        let mut objects = self.items(&group.items, to);
        if objects.is_empty() {
            return None;
        }
        // The clipping path of its own is in it, the others are of groups around it.
        let mut clips = group.clip.iter().chain(&group.clips);
        if let Some(first) = clips.next() {
            objects.insert(0, clip(first, to));
        }
        for outer in clips {
            let inner = art(NewKind::Group { objects }, BTreeMap::new());
            objects = vec![clip(outer, to), inner];
        }
        let mut set = seen(group.opacity, group.blend, group.hidden);
        if group.isolated {
            set.insert("isolated".into(), Value::Bool(true));
        }
        let mask = group.mask.as_deref().map(|mask| self.mask(mask, to));
        Some(NewArt {
            name: group.name.clone(),
            mask,
            effects: group.effects.iter().map(effect).collect(),
            ..art(NewKind::Group { objects }, set)
        })
    }

    fn mask(&mut self, mask: &AiMask, to: Affine) -> Box<NewMask> {
        let mut set = BTreeMap::new();
        if mask.inverted {
            set.insert("inverted".into(), Value::Bool(true));
        }
        let objects = self.items(&mask.items, to);
        Box::new(NewMask { objects, set })
    }

    /// `pattern`: what paints it instead of its colors.
    fn path(&mut self, path: &AiPath, to: Affine, pattern: Option<Laid>) -> Option<NewArt> {
        if !path.operators.is_empty() || path.repeater.is_some() {
            return self.group(&flat::drawn(path), to);
        }
        let outline = outline(&path.subpaths, to);
        if outline.is_empty() {
            return None;
        }
        let middle = place::bez_path(&outline).bounding_box().center();
        let own = Affine::translate(-middle.to_vec2());
        // One fill or stroke alone is as clear as all of the object.
        let alone = path.paints.len() == 1 && path.opacity == 1.0;
        let alone = alone && path.blend == BlendMode::Normal;
        let mut whole = (path.opacity, path.blend);
        let mut set = BTreeMap::new();
        let mut order: Vec<String> = Vec::new();
        for paint in &path.paints {
            let base = match paint.kind {
                PaintKind::Fill(_) => "fill",
                PaintKind::Stroke(_) => "stroke",
            };
            let many = order.iter().filter(|i| i.starts_with(base)).count();
            let item = match many {
                0 => base.to_owned(),
                n => format!("{base}_{}", n + 1),
            };
            let mut put = |what: &str, value: Value| {
                set.insert(format!("{item}:{what}"), value);
            };
            let mut opacity = paint.opacity;
            let kind = match (&paint.brush, pattern) {
                (_, Some((number, at))) => {
                    put("color", Value::Color([0.5, 0.5, 0.5, 1.0]));
                    put("pattern", Value::PrimRef(pattern_path(number)));
                    let at = own * at;
                    put("pattern_at", Value::FloatList(at.as_coeffs().to_vec()));
                    "pattern"
                }
                (Brush::Gradient(g), None) if g.stops.len() > 1 => {
                    gradient(g, own * to, &mut put);
                    let (colors, stops) = ae_gradient_colors(g);
                    if flat::is_clear(g) {
                        put("opacity_stops", Value::Int(stops as i64));
                    }
                    put("colors", Value::FloatList(colors));
                    put("color_stops", Value::Int(stops as i64));
                    "gradient"
                }
                (brush, None) => {
                    let color = match brush {
                        Brush::Solid(color) => *color,
                        Brush::Gradient(g) => g.stops.first().map_or([0.0; 4], |s| s.color),
                    };
                    let [r, g, b, a] = color.map(round);
                    opacity *= a;
                    put("color", Value::Color([r, g, b, 1.0]));
                    "color"
                }
            };
            put("kind", Value::Enum(kind.into()));
            match &paint.kind {
                PaintKind::Fill(FillRule::EvenOdd) => {
                    put("fill_rule", Value::Enum("even_odd".into()));
                }
                PaintKind::Fill(_) => {}
                PaintKind::Stroke(style) => stroke_style(style, &mut put),
            }
            if alone {
                whole = (opacity, paint.blend);
            } else {
                if opacity < 1.0 {
                    put("opacity", percent(opacity));
                }
                if paint.blend != BlendMode::Normal {
                    put("blend_mode", Value::Enum(blend_token(paint.blend).into()));
                }
            }
            order.push(item);
        }
        let usual = order.len() < 2 || order == ["stroke", "fill"];
        if !usual {
            set.insert("look".into(), Value::String(order.join(" ")));
        }
        set.extend(seen(whole.0, whole.1, path.hidden));
        Some(NewArt {
            name: path.name.clone(),
            ..art(NewKind::Path { outline }, set)
        })
    }

    fn text(&mut self, text: &AiText, to: Affine) -> NewArt {
        let mut set = seen(text.opacity, text.blend, text.hidden);
        let kind = text_art(text, to, &mut set);
        NewArt {
            name: text.name.clone(),
            ..art(kind, set)
        }
    }

    fn image(&mut self, image: &AiImage, to: Affine) -> Option<NewArt> {
        let own = to * image.to_board;
        if let Some(tile) = &image.tile {
            return self.pattern(image, tile, own);
        }
        let at = own * Point::ZERO;
        let mut set = seen(image.opacity, image.blend, image.hidden);
        set.extend(transform(own));
        self.pictures.push(image.clone());
        let source = picture_path(self.pictures.len() - 1);
        let at = [at.x, at.y];
        Some(NewArt {
            name: image.name.clone(),
            ..art(NewKind::Image { source, at }, set)
        })
    }

    /// What is drawn with a pattern. `own`: from the pixels of the picture it would be to the page.
    fn pattern(&mut self, image: &AiImage, tile: &Arc<AiTile>, own: Affine) -> Option<NewArt> {
        let same = |t: &Arc<AiTile>| t.size == tile.size && t.items == tile.items;
        let number = match self.tiles.iter().position(same) {
            Some(number) => number,
            None => {
                let objects = self.items(&tile.items, Affine::IDENTITY);
                // (Those in it are there before it.)
                let number = self.patterns.len();
                self.patterns.push(OpenedPattern {
                    name: image.name.clone().unwrap_or_default(),
                    size: tile.size.map(f64::from),
                    objects,
                });
                self.tiles.push(tile.clone());
                number
            }
        };
        let laid = Some((number, own * tile.to_image));
        let mut paths = Vec::new();
        each_path(&tile.within, &mut |path| paths.push(path.clone()));
        if paths.is_empty() {
            let [w, h] = image.size.map(f64::from);
            let area = Rect::new(0.0, 0.0, w, h).to_path(0.1);
            let area = AiPath::new(bae_vector::path::from_bez_path(&area));
            paths.push(area.with_paint(bae_vector::Paint {
                kind: PaintKind::Fill(FillRule::NonZero),
                brush: Brush::Solid([0.5, 0.5, 0.5, 1.0]),
                opacity: 1.0,
                blend: BlendMode::Normal,
                composite: bae_vector::Composite::Below,
            }));
        }
        let paths = paths.iter().filter_map(|p| self.path(p, own, laid));
        let mut objects: Vec<NewArt> = paths.collect();
        let set = seen(image.opacity, image.blend, image.hidden);
        let mut made = match objects.len() {
            0 => return None,
            1 => objects.remove(0),
            _ => art(NewKind::Group { objects }, BTreeMap::new()),
        };
        made.set.extend(set);
        made.name.clone_from(&image.name);
        Some(made)
    }
}

fn each_path(items: &[AiItem], then: &mut impl FnMut(&AiPath)) {
    for item in items {
        match item {
            AiItem::Path(path) => then(path),
            AiItem::Group(group) => each_path(&group.items, then),
            _ => {}
        }
    }
}

fn clip(paths: &[BezierPath], to: Affine) -> NewArt {
    let kind = NewKind::Path {
        outline: outline(paths, to),
    };
    art(kind, [("clips".to_owned(), Value::Bool(true))].into())
}

/// `inner` in a group for each of `clips`.
fn clipped(mut inner: NewArt, clips: &[Vec<BezierPath>], to: Affine) -> NewArt {
    for paths in clips {
        let objects = vec![clip(paths, to), inner];
        inner = art(NewKind::Group { objects }, BTreeMap::new());
    }
    inner
}

fn effect(effect: &AiEffect) -> NewEffect {
    let mut params = BTreeMap::new();
    let mut put = |name: &str, value: f64| _ = params.insert(name.to_owned(), value);
    let light = |light: &AiLight, put: &mut dyn FnMut(&str, f64)| {
        let mode = BLENDS.iter().position(|b| *b == light.blend).unwrap_or(0);
        put("blnd", mode as f64);
        put("opac", light.opacity);
        for (name, value) in ["red", "green", "blue"].into_iter().zip(light.color) {
            put(name, round(value));
        }
    };
    let name = match effect {
        AiEffect::Shadow {
            offset,
            blur,
            light: of,
        } => {
            light(of, &mut put);
            put("horz", offset[0]);
            put("vert", offset[1]);
            put("blur", *blur);
            SHADOW
        }
        AiEffect::OuterGlow { blur, light: of } => {
            light(of, &mut put);
            put("blur", *blur);
            OUTER_GLOW
        }
        AiEffect::Blur { blur } => {
            put("blur", *blur * PIXELS / 72.0);
            GAUSSIAN_BLUR
        }
    };
    NewEffect {
        effect: name.to_owned(),
        params,
        ..NewEffect::default()
    }
}

/// A color's number without the noise of its few digits.
fn round(v: f32) -> f64 {
    (f64::from(v) * 1e6).round() / 1e6
}
