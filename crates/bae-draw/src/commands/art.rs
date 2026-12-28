//! Layers and objects: made, changed as a whole, moved, deleted.

use std::collections::BTreeMap;

use super::effect::{self, NewEffect};
use super::*;
use crate::place::{self, Placed};
use crate::{LAYERS, MASK, query};
use bae_model::PrimTree;
use bae_model::commands::{DeletePrim, DeletePrimParams};
use bae_model::outline::{ContourJson, Outline};
use bae_vector::kurbo::{Affine, Point, Rect, Shape as _, Vec2};
use serde::Deserialize;

pub(super) fn delete(tx: &mut Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    DeletePrim.run(tx, DeletePrimParams { path: path.clone() })
}

/// Where among the children of `within` something directly above `above` is; `None`: on top.
pub(super) fn index_above(
    stage: &Stage,
    within: &PrimPath,
    above: Option<&PrimPath>,
) -> Result<usize, CommandError> {
    let Some(above) = above else { return Ok(0) };
    let at = stage.children(within).iter().position(|c| c == above);
    at.ok_or_else(|| fail(format!("{above} is not in {within}")))
}

pub(super) fn add_layer(
    tx: &mut Transaction<'_>,
    within: &PrimPath,
    name: Option<String>,
    above: Option<&PrimPath>,
) -> Result<PrimPath, CommandError> {
    let index = index_above(tx.stage(), within, above)?;
    let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
        let taken: Vec<String> = (tx.stage().children(within).iter())
            .filter_map(|l| {
                tx.stage()
                    .prim(l)?
                    .value("name")?
                    .as_str()
                    .map(str::to_owned)
            })
            .collect();
        let mut names = (1..).map(|n| format!("Layer {n}"));
        names.find(|n| !taken.contains(n)).unwrap_or_default()
    });
    let path = child(within, &new_name("layer"))?;
    create(tx, &path, PrimType::ART_LAYER, Some(index))?;
    set(tx, &path, "name", Value::String(name))?;
    Ok(path)
}

pub struct CreateLayer;

#[derive(Deserialize, JsonSchema)]
pub struct CreateLayerParams {
    /// A drawing, or a layer the new one is in.
    pub within: PrimPath,
    /// Shown name (default the next free "Layer N").
    #[serde(default)]
    pub name: Option<String>,
    /// Directly above this one (default on top).
    #[serde(default)]
    pub above: Option<PrimPath>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LayerOutput {
    pub path: PrimPath,
}

impl Command for CreateLayer {
    type Params = CreateLayerParams;
    type Output = LayerOutput;
    const ID: &'static str = "art.create_layer";
    const TITLE: &'static str = "New Artwork Layer";
    const DESCRIPTION: &'static str =
        "Add a layer for artwork to a drawing, or a sublayer to a layer.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayerOutput, CommandError> {
        let view = tx.stage().require_prim(&p.within)?;
        let within = if view.is_a(&PrimType::DRAWING) {
            let folder = child(&p.within, LAYERS)?;
            ensure_folder(tx, &folder)?;
            folder
        } else if view.is_a(&PrimType::ART_LAYER) {
            require_art(tx.stage(), &p.within)?;
            p.within
        } else {
            return Err(fail(format!(
                "{} is neither a drawing nor a layer of one",
                p.within
            )));
        };
        let path = add_layer(tx, &within, p.name, p.above.as_ref())?;
        Ok(LayerOutput { path })
    }
}

// ----------------------------------------------------------------

/// Artwork to be made. Places are in the coordinates of what it goes into: of a layer, the
/// drawing's.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct NewArt {
    #[serde(flatten)]
    pub kind: NewKind,
    #[serde(default)]
    pub name: Option<String>,
    /// Attributes, as in the schema of its prim: fills and strokes (`fill:kind`, `fill:color`,
    /// `stroke:kind`, `stroke:width` …), `transform:opacity`, `blend_mode`, `shape:corner_1` …
    /// Without any it has no fill and no stroke.
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
    /// Its opacity mask, in the coordinates of what is in it: of a group its objects', of a path
    /// about its own middle.
    #[serde(default)]
    pub mask: Option<Box<NewMask>>,
    /// Its effects, the first done first.
    #[serde(default)]
    pub effects: Vec<NewEffect>,
}

/// Artwork that says how much of another shows: as much as this is light.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct NewMask {
    /// Topmost first.
    pub objects: Vec<NewArt>,
    /// `clip`, `inverted`, `enabled`, `linked`.
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NewKind {
    /// Contours of anchors; more than one: a compound path.
    Path {
        #[schemars(with = "Vec<ContourJson>")]
        outline: Outline,
    },
    /// A live shape: `rectangle`, `ellipse`, `polygon`, `star` or `line`.
    Shape {
        shape: String,
        /// Its middle.
        at: [f64; 2],
        size: [f64; 2],
    },
    /// Topmost first.
    Group { objects: Vec<NewArt> },
    /// Topmost first; only in a layer.
    Layer { objects: Vec<NewArt> },
    /// `at`: where its first line begins. `along`: the path it runs along, from there; of a text
    /// in a box what it is in instead.
    Text {
        at: [f64; 2],
        source: Box<bae_model::TextDocument>,
        #[serde(default)]
        #[schemars(with = "Option<Vec<ContourJson>>")]
        along: Option<Outline>,
    },
    /// `source`: footage of the project; a pixel is a point. `at`: its top left corner.
    Image { source: PrimPath, at: [f64; 2] },
    /// `source`: a symbol of the drawing. `at`: where its registration point is.
    Instance { source: PrimPath, at: [f64; 2] },
}

pub(super) fn add(
    tx: &mut Transaction<'_>,
    within: &PrimPath,
    index: usize,
    new: NewArt,
) -> Result<PrimPath, CommandError> {
    add_as(tx, within, index, new, None)
}

/// `prim`: the last segment of its path.
pub(super) fn add_as(
    tx: &mut Transaction<'_>,
    within: &PrimPath,
    index: usize,
    new: NewArt,
    prim: Option<String>,
) -> Result<PrimPath, CommandError> {
    let (prefix, prim_type) = match &new.kind {
        NewKind::Path { .. } | NewKind::Shape { .. } => ("path", PrimType::ART_PATH),
        NewKind::Group { .. } => ("group", PrimType::ART_GROUP),
        NewKind::Text { .. } => ("text", PrimType::ART_TEXT),
        NewKind::Image { .. } => ("image", PrimType::ART_IMAGE),
        NewKind::Instance { .. } => ("instance", PrimType::ART_INSTANCE),
        NewKind::Layer { .. } => ("layer", PrimType::ART_LAYER),
    };
    let path = match prim {
        Some(prim) => {
            let path = child(within, &prim)?;
            if tx.stage().has_prim(&path) {
                return Err(fail(format!("{path} is there already")));
            }
            path
        }
        None => child(within, &new_name(prefix))?,
    };
    create(tx, &path, prim_type, Some(index))?;
    let position = match new.kind {
        NewKind::Path { mut outline } => {
            let all = outline
                .anchors()
                .flat_map(|a| [a.at, a.into, a.out])
                .flatten();
            finite("the outline", &all.collect::<Vec<_>>())?;
            let first = outline.anchors().next().map(|a| a.at);
            let first = first.ok_or_else(|| fail("a path has an anchor at least"))?;
            // About its own middle. (A pen's first anchor is a path, too.)
            let shown = place::bez_path(&outline);
            let middle = match shown.is_empty() {
                true => place::point(first),
                false => shown.bounding_box().center(),
            };
            for a in outline.contours.iter_mut().flat_map(|c| &mut c.anchors) {
                a.at = [a.at[0] - middle.x, a.at[1] - middle.y];
            }
            set(tx, &path, "path", Value::Outline(Arc::new(outline)))?;
            [middle.x, middle.y]
        }
        NewKind::Shape { shape, at, size } => {
            finite("the shape", &size)?;
            set(tx, &path, "shape:kind", Value::Enum(shape))?;
            set(tx, &path, "shape:size", Value::Vec2(size))?;
            at
        }
        NewKind::Group { objects } => {
            if objects.is_empty() {
                return Err(fail("a group has an object at least"));
            }
            for (i, object) in objects.into_iter().enumerate() {
                add(tx, &path, i, object)?;
            }
            let middle = place::bounds(tx.stage(), &path, Affine::IDENTITY);
            let middle = middle.map_or(Point::ZERO, |b| b.center());
            let middle = [middle.x, middle.y];
            set(tx, &path, "transform:anchor_point", Value::Vec2(middle))?;
            middle
        }
        NewKind::Text { at, source, along } => {
            let kind = if source.box_size.is_some() {
                "area"
            } else {
                "path"
            };
            set(tx, &path, "text:source", Value::TextDocument(source))?;
            if let Some(outline) = along {
                let line = child(&path, "line")?;
                create(tx, &line, PrimType::ART_PATH, None)?;
                set(tx, &line, "path", Value::Outline(Arc::new(outline)))?;
                set(tx, &path, "text:kind", Value::Enum(kind.into()))?;
            }
            at
        }
        NewKind::Image { source, at } => {
            let is = tx.stage().prim(&source);
            if !is.is_some_and(|v| v.is_a(&PrimType::ASSET)) {
                return Err(fail(format!("{source} is not footage of the project")));
            }
            set(tx, &path, "source", Value::PrimRef(source))?;
            at
        }
        NewKind::Instance { source, at } => {
            let is = tx.stage().prim(&source);
            if !is.is_some_and(|v| v.is_a(&PrimType::SYMBOL)) {
                return Err(fail(format!("{source} is not a symbol")));
            }
            set(tx, &path, "source", Value::PrimRef(source))?;
            at
        }
        NewKind::Layer { objects } => {
            if !tx.stage().require_prim(within)?.is_a(&PrimType::ART_LAYER)
                && within.name() != LAYERS
            {
                return Err(fail(format!("a layer cannot be in {within}")));
            }
            for (i, object) in objects.into_iter().enumerate() {
                add(tx, &path, i, object)?;
            }
            [0.0; 2]
        }
    };
    finite("the place of an object", &position)?;
    if position != [0.0; 2] {
        set(tx, &path, place::POSITION, Value::Vec2(position))?;
    }
    if let Some(name) = new.name.filter(|n| !n.trim().is_empty()) {
        set(tx, &path, "name", Value::String(name))?;
    }
    for (attr, value) in new.set {
        set(tx, &path, &attr, value)?;
    }
    if let Some(new) = new.mask {
        let mask = child(&path, MASK)?;
        create(tx, &mask, PrimType::ART_MASK, None)?;
        for (i, object) in new.objects.into_iter().enumerate() {
            add(tx, &mask, i, object)?;
        }
        for (attr, value) in new.set {
            set(tx, &mask, &attr, value)?;
        }
    }
    for effect in new.effects {
        effect::add(tx, &path, &effect)?;
    }
    Ok(path)
}

pub struct CreateArt;

#[derive(Deserialize, JsonSchema)]
pub struct CreateArtParams {
    /// The layer, group or symbol they go into.
    pub within: PrimPath,
    /// Where they are is said in the drawing (or the symbol), not in the group they go into.
    #[serde(default)]
    pub in_drawing: bool,
    /// Topmost first.
    pub objects: Vec<NewArt>,
    /// Directly above this one (default on top).
    #[serde(default)]
    pub above: Option<PrimPath>,
    /// Last segments of their paths, in this order (default random ones): whoever asks knows
    /// where they will be.
    #[serde(default)]
    pub prims: Vec<String>,
}

impl Command for CreateArt {
    type Params = CreateArtParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.create";
    const TITLE: &'static str = "Create Artwork";
    const DESCRIPTION: &'static str = "Draw paths, live shapes, groups, texts and placed pictures into a layer, group or symbol of a drawing. An object is one prim; its fills and strokes are attributes of it. Returns the new objects, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        require_home(tx.stage(), &p.within)?;
        let within = place::in_drawing(tx.stage(), &p.within);
        let within = Some(within.inverse()).filter(|_| p.in_drawing && within != Affine::IDENTITY);
        let index = index_above(tx.stage(), &p.within, p.above.as_ref())?;
        let mut paths = Vec::with_capacity(p.objects.len());
        let mut prims = p.prims.into_iter();
        for (i, object) in p.objects.into_iter().enumerate() {
            let path = add_as(tx, &p.within, index + i, object, prims.next())?;
            if let Some(within) = within {
                shift(tx, &path, within)?;
            }
            paths.push(path);
        }
        Ok(ArtOutput { paths })
    }
}

// ----------------------------------------------------------------

/// What of layers and objects is changed as a whole; what is left out stays.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct ArtChanges {
    /// Empty: none any more (an object's; a layer has one).
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub visible: Option<bool>,
    #[serde(default)]
    pub locked: Option<bool>,
    /// It is the clipping path of the group or layer it is in.
    #[serde(default)]
    pub clips: Option<bool>,
    /// Paths: a guide.
    #[serde(default)]
    pub guide: Option<bool>,
    /// Layers: of their selections, Illustrator's colors by number.
    #[serde(default)]
    pub color: Option<i64>,
    #[serde(default)]
    pub template: Option<bool>,
    #[serde(default)]
    pub print: Option<bool>,
    /// Layers: shown as outlines.
    #[serde(default)]
    pub outline: Option<bool>,
    /// Layers: Dim Images To, percent.
    #[serde(default)]
    pub dim: Option<f64>,
}

pub struct UpdateArt;

#[derive(Deserialize, JsonSchema)]
pub struct UpdateArtParams {
    /// Layers and objects.
    pub objects: Vec<PrimPath>,
    #[serde(flatten)]
    pub changes: ArtChanges,
}

impl Command for UpdateArt {
    type Params = UpdateArtParams;
    type Output = ();
    const ID: &'static str = "art.update";
    const TITLE: &'static str = "Layer and Object Options";
    const DESCRIPTION: &'static str = "Name, show, hide, lock or unlock layers and objects of a drawing, make a path the clipping path of its group or a guide, and set the options of layers. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let c = p.changes;
        // (What is locked can be unlocked, shown and hidden.)
        let edits = c.name.is_some() || c.clips.is_some() || c.guide.is_some();
        for path in &p.objects {
            let view = tx.stage().require_prim(path)?;
            let Some(prim_type) = view.prim_type().filter(|t| query::is_artwork(t)).cloned() else {
                return Err(fail(format!("{path} is not artwork of a drawing")));
            };
            if c.locked == Some(false) {
                set(tx, path, "locked", Value::Bool(false))?;
            }
            if edits {
                require_art(tx.stage(), path)?;
            }
            let layer = prim_type == PrimType::ART_LAYER;
            let of_layers = c.color.is_some() || c.template.is_some() || c.print.is_some();
            if (of_layers || c.outline.is_some() || c.dim.is_some()) && !layer {
                return Err(fail(format!("{path} is not a layer")));
            }
            if c.guide.is_some() && prim_type != PrimType::ART_PATH {
                return Err(fail(format!("{path} is not a path")));
            }
            match c.name.as_deref().map(str::trim) {
                Some("") if layer => return Err(fail("a layer has a name")),
                Some("") => tx.clear_attr(path, "name")?,
                Some(name) => set(tx, path, "name", Value::String(name.to_owned()))?,
                None => {}
            }
            for (attr, value) in [
                ("visible", c.visible),
                ("locked", c.locked),
                ("clips", c.clips),
                ("guide", c.guide),
                ("template", c.template),
                ("print", c.print),
                ("outline", c.outline),
            ] {
                if let Some(value) = value {
                    set(tx, path, attr, Value::Bool(value))?;
                }
            }
            if let Some(color) = c.color {
                set(tx, path, "color", Value::Int(color))?;
            }
            if let Some(dim) = c.dim {
                set(tx, path, "dim", Value::Float(dim.clamp(0.0, 100.0)))?;
            }
        }
        Ok(())
    }
}

// ----------------------------------------------------------------

pub struct DeleteArt;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteArtParams {
    /// Layers and objects.
    pub objects: Vec<PrimPath>,
}

impl Command for DeleteArt {
    type Params = DeleteArtParams;
    type Output = ();
    const ID: &'static str = "art.delete";
    const TITLE: &'static str = "Delete Artwork";
    const DESCRIPTION: &'static str =
        "Delete layers and objects of a drawing, with what is in them.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let objects = outermost(&p.objects);
        objects
            .iter()
            .try_for_each(|o| require_art(tx.stage(), o))?;
        objects.iter().try_for_each(|o| delete(tx, o))
    }
}

// ----------------------------------------------------------------

pub struct TransformArt;

#[derive(Deserialize, JsonSchema)]
pub struct TransformArtParams {
    pub objects: Vec<PrimPath>,
    /// The point of the drawing they are scaled, sheared and turned about (default the middle of
    /// all of them).
    #[serde(default)]
    pub about: Option<[f64; 2]>,
    /// Transform Each: every object about its own middle, instead.
    #[serde(default)]
    pub each: bool,
    /// Percent, across and down; a negative one mirrors.
    #[serde(default)]
    pub scale: Option<[f64; 2]>,
    /// Degrees by which the directions of `scale` are turned: those of an object that is.
    #[serde(default)]
    pub scale_axis: f64,
    /// Shear angle in degrees, along an axis at `shear_axis` degrees.
    #[serde(default)]
    pub shear: f64,
    #[serde(default)]
    pub shear_axis: f64,
    /// Degrees, clockwise.
    #[serde(default)]
    pub rotate: f64,
    /// Points, right and down; after all that.
    #[serde(default, rename = "move")]
    pub by: [f64; 2],
    /// Scale Strokes & Effects.
    #[serde(default)]
    pub strokes: bool,
    /// Transform Pattern Tiles (default true); else patterns stay where they are.
    #[serde(default = "yes")]
    pub patterns: bool,
    /// Copies are transformed, each right above its own, which stays as it is.
    #[serde(default)]
    pub copy: bool,
    /// Last segments of the copies' paths, in the order of `objects` (default random ones):
    /// whoever asks knows where they will be.
    #[serde(default)]
    pub prims: Vec<String>,
}

fn yes() -> bool {
    true
}

impl TransformArtParams {
    /// What it does to the plane, but for `about` and `by`.
    fn linear(&self) -> Result<Affine, CommandError> {
        let scale = self.scale.unwrap_or([100.0; 2]).map(|v| v / 100.0);
        let numbers = [
            self.scale_axis,
            self.shear,
            self.shear_axis,
            self.rotate,
            scale[0],
            scale[1],
            self.by[0],
            self.by[1],
        ];
        finite("the transform", &numbers)?;
        if scale.contains(&0.0) || (self.shear.rem_euclid(180.0) - 90.0).abs() < 1e-9 {
            return Err(fail("nothing would be left of it"));
        }
        let axis = Affine::rotate(self.shear_axis.to_radians());
        let across = Affine::rotate(self.scale_axis.to_radians());
        let slant = Affine::new([1.0, 0.0, -self.shear.to_radians().tan(), 1.0, 0.0, 0.0]);
        Ok(Affine::rotate(self.rotate.to_radians())
            * (axis * slant * axis.inverse())
            * (across * Affine::scale_non_uniform(scale[0], scale[1]) * across.inverse()))
    }

    /// What it does to its objects in the drawing. `None`: `about` or `each` says that it is not
    /// the same for all, or not what.
    pub fn does(&self) -> Option<Affine> {
        let linear = self.linear().ok().filter(|_| !self.each)?;
        let about = match self.about {
            Some(about) => place::point(about).to_vec2(),
            None if linear == Affine::IDENTITY => Vec2::ZERO,
            None => return None,
        };
        let by = place::point(self.by).to_vec2();
        Some(Affine::translate(about + by) * linear * Affine::translate(-about))
    }
}

impl Command for TransformArt {
    type Params = TransformArtParams;
    type Output = ();
    const ID: &'static str = "art.transform";
    const TITLE: &'static str = "Transform Objects";
    const DESCRIPTION: &'static str = "Scale, shear, turn and move objects of a drawing, in this order, all about one point or each about its own middle. Only the numbers that this changes are written: who moves something does not touch how it is turned.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let linear = p.linear()?;
        let objects = outermost(&p.objects);
        let mut places = Vec::with_capacity(objects.len());
        for object in &objects {
            require_art(tx.stage(), object)?;
            let within = object.parent().map(|p| place::in_drawing(tx.stage(), &p));
            places.push(within.unwrap_or(Affine::IDENTITY));
        }
        let place_of = |stage: &Stage, object: &PrimPath, within: &Affine| -> Option<Rect> {
            let own = || {
                let at = *within * place::point(Placed::of(&stage.prim(object)?).position);
                Some(Rect::from_points(at, at))
            };
            place::bounds(stage, object, *within).or_else(own)
        };
        let about = p.about.map(place::point).or_else(|| {
            let all = objects.iter().zip(&places);
            let all = all.filter_map(|(o, within)| place_of(tx.stage(), o, within));
            Some(all.reduce(|a, b| a.union(b))?.center())
        });
        let larger = linear.determinant().abs().sqrt();
        let objects = match p.copy {
            true => copies(tx, &objects, p.prims)?,
            false => objects,
        };
        for (object, within) in objects.iter().zip(places) {
            let about = match p.each {
                true => place_of(tx.stage(), object, &within).map(|r| r.center()),
                false => about,
            };
            let about = about.unwrap_or(Point::ZERO).to_vec2();
            let by = Affine::translate(about + place::point(p.by).to_vec2())
                * linear
                * Affine::translate(-about);
            let by = within.inverse() * by * within;
            let was = Placed::of(&tx.stage().require_prim(object)?);
            let now = was.after(by);
            if !p.patterns {
                keep_patterns(
                    tx,
                    object,
                    now.matrix().inverse() * was.matrix(),
                    Affine::IDENTITY,
                )?;
            }
            for (attr, value) in now.changes(&was) {
                set(tx, object, attr, value)?;
            }
            if p.strokes && (larger - 1.0).abs() > 1e-9 {
                scale_strokes(tx, object, larger)?;
            }
        }
        Ok(())
    }
}

/// The same with other names of prims, `name` its own: a name is one object's, wherever it goes.
pub(super) fn renamed(mut tree: PrimTree, name: Option<String>) -> PrimTree {
    fn rename(tree: &mut PrimTree) {
        if tree.spec.prim_type.as_ref().is_some_and(query::is_artwork) {
            let kind = tree.name.rsplit_once('_').map_or("art", |(kind, _)| kind);
            tree.name = new_name(kind);
        }
        tree.children.iter_mut().for_each(rename);
    }
    rename(&mut tree);
    if let Some(name) = name {
        tree.name = name;
    }
    tree
}

/// Copies of `objects`, each right above its own.
pub(super) fn copies(
    tx: &mut Transaction<'_>,
    objects: &[PrimPath],
    names: Vec<String>,
) -> Result<Vec<PrimPath>, CommandError> {
    let mut names = names.into_iter();
    let mut out = Vec::with_capacity(objects.len());
    for object in objects {
        let parent = object.parent().ok_or(ModelError::RootNotEditable)?;
        let tree = renamed(PrimTree::of(tx.stage(), object), names.next());
        let path = child(&parent, &tree.name)?;
        if tx.stage().has_prim(&path) {
            return Err(fail(format!("{path} is there already")));
        }
        let siblings = tx.stage().children(&parent);
        let index = siblings.iter().position(|s| s == object);
        tx.ensure_spec(&parent)?;
        tx.apply(Op::RestorePrim {
            path: path.clone(),
            tree,
            index,
        })?;
        tx.place_child(&path, index.map_or(Place::Last, Place::At));
        out.push(path);
    }
    Ok(out)
}

fn items_of(stage: &Stage, art: &PrimPath) -> Vec<String> {
    let view = stage.prim(art);
    view.map(|v| crate::look::items(&v)).unwrap_or_default()
}

/// Has the patterns in `art` stay in their place, which goes `back` in its coordinates. `inner`: from
/// those of what is worked on.
fn keep_patterns(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    back: Affine,
    inner: Affine,
) -> Result<(), CommandError> {
    for item in items_of(tx.stage(), art) {
        let kind = crate::look::attr(&item, "kind");
        let view = tx.stage().require_prim(art)?;
        if view.value(&kind).and_then(Value::as_str) != Some("pattern") {
            continue;
        }
        let attr = crate::look::attr(&item, "pattern_at");
        let at = match view.value(&attr) {
            Some(Value::FloatList(v)) => <[f64; 6]>::try_from(v.as_slice()).ok(),
            _ => None,
        };
        let at = at.map_or(Affine::IDENTITY, Affine::new);
        let at = inner.inverse() * back * inner * at;
        set(tx, art, &attr, Value::FloatList(at.as_coeffs().to_vec()))?;
    }
    for within in query::artwork(tx.stage(), art) {
        let own = place::up_to(tx.stage(), &within, art);
        keep_patterns(tx, &within, back, inner * own)?;
    }
    Ok(())
}

pub(super) fn scale_strokes(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    by: f64,
) -> Result<(), CommandError> {
    for item in items_of(tx.stage(), art)
        .iter()
        .filter(|i| i.starts_with("stroke"))
    {
        let of = |what: &str| crate::look::attr(item, what);
        let view = tx.stage().require_prim(art)?;
        if matches!(
            view.value(&of("kind")).and_then(Value::as_str),
            None | Some("none")
        ) {
            continue;
        }
        let number = |attr: &str, or: f64| view.value(attr).and_then(Value::as_f64).unwrap_or(or);
        let width = number(&of("width"), 1.0) * by;
        let offset = number(&of("dash_offset"), 0.0) * by;
        let dashes = match view.value(&of("dashes")) {
            Some(Value::FloatList(v)) => v.iter().map(|v| v * by).collect(),
            _ => Vec::new(),
        };
        set(tx, art, &of("width"), Value::Float(width))?;
        if !dashes.is_empty() {
            set(tx, art, &of("dashes"), Value::FloatList(dashes))?;
            set(tx, art, &of("dash_offset"), Value::Float(offset))?;
        }
    }
    let within = query::artwork(tx.stage(), art);
    within.iter().try_for_each(|a| scale_strokes(tx, a, by))
}
