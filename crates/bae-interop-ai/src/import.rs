//! Planning an import: an [`AiDocument`] → comps, shape layers and text layers,
//! as a list of writes that becomes a [`CommandBatch`] (or is applied inside the
//! `ai.import` command).
//!
//! The layout follows AE's "Import as Composition" followed by "Create Shapes
//! from Vector Layer":
//!
//! - every artboard becomes a comp of the artboard's size (1 pt = 1 px);
//! - every Illustrator layer becomes a shape layer with its anchor point at
//!   (0, 0) and its position at the comp centre, so the artwork sits around the
//!   layer origin (`docs/spec/ae/shapes.md`, bae-vector's convention);
//! - every group becomes a shape group "Group N"; every (compound) path becomes
//!   a group holding "Path 1…n" followed by its paints "Stroke 1", "Fill 1",
//!   "Gradient Fill 1" …;
//! - point text becomes a text layer above the shape layer it was in (until
//!   bae-text can outline it); text nested in groups is lifted out with a
//!   warning;
//! - a top-level clip group becomes its own shape layer whose clipping path is
//!   a layer mask. Nested clip groups are imported unclipped, with a warning.

use bae_model::ColdSort as _;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use bae_model::{
    AttrSpec, BezierPath, PrimPath, PrimSpec, PrimTree, PrimType, Stage, TextDocument, Time,
    Transaction, Value, effect::param_attr, layer_styles, schema,
};
use bae_vector::{
    BlendMode, Brush, FillRule, Gradient, GradientKind, LineCap, LineJoin, Operator, Paint,
    PaintKind,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::batch::CommandBatch;
use crate::doc::{
    AiDocument, AiEffect, AiGroup, AiImage, AiItem, AiLayer, AiLight, AiPath, AiText, Artboard,
};
use crate::error::Error;
use crate::unlike::{Difference, Unlike};

/// Folder new comps go to by default (the motion workspace's comps folder).
pub const COMPS_FOLDER: &str = "/comps";
/// Folder for `Artboard` prims.
pub const ARTBOARDS_FOLDER: &str = "/artboards";
/// Comp attribute pointing at the `Artboard` prim a comp was made from.
pub const ATTR_ARTBOARD: &str = "ai:artboard";

// What blurs as Illustrator's effects do, by the pictures it makes of a rectangle with them
// (30.1, 300 ppi).

/// The Size of a layer style's shadow or glow for a standard deviation of 1: it fades in a
/// straight line both ways, over its size.
const STYLE_SIZE: f64 = 2.449_489_742_783_178;

/// How point text is imported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextMode {
    /// A text layer with the text, font, size and colour (editable; styling
    /// beyond one style per text is not imported yet).
    #[default]
    Placeholder,
    /// Leave text out.
    Skip,
}

/// Import settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ImportOptions {
    /// Folder the new comps are created in (created if missing). Default `/comps`.
    pub comps_folder: PrimPath,
    /// Artboards to import, 0-based in Illustrator's order; empty = all.
    pub artboards: Vec<usize>,
    /// Frame rate of the new comps (default 30).
    pub fps: f64,
    /// Duration of the new comps in flicks (default 10 s).
    pub duration: Time,
    /// Also create an `Artboard` prim per artboard under `/artboards` (name, size,
    /// position in the document), linked from the comp's `ai:artboard`. Default on.
    pub artboard_prims: bool,
    /// How point text is imported (default: placeholder text layers).
    pub text: TextMode,
    /// Leave hidden layers and items out instead of importing them switched off.
    pub skip_hidden: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            comps_folder: PrimPath::new(COMPS_FOLDER).expect("valid path"),
            artboards: Vec::new(),
            fps: 30.0,
            duration: Time::from_seconds(10.0),
            artboard_prims: true,
            text: TextMode::Placeholder,
            skip_hidden: false,
        }
    }
}

/// What an import created (or will create), for the UI and agents.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportReport {
    /// Document name.
    pub name: String,
    /// `ai`, `pdf`, `bridge`, `clipboard` or `code`.
    pub source: String,
    /// One comp per imported artboard.
    pub comps: Vec<PrimPath>,
    /// `Artboard` prims (when `artboard_prims` is on).
    pub artboards: Vec<PrimPath>,
    pub shape_layers: usize,
    pub text_layers: usize,
    /// Simple and compound paths.
    pub paths: usize,
    /// Reader and import warnings: what was approximated or left out.
    pub warnings: Vec<String>,
}

/// A planned import: the commands to run and what they create.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportPlan {
    pub batch: CommandBatch,
    pub report: ImportReport,
}

/// Plans the import of `doc` into `stage` (read only: names are chosen so they
/// do not collide with existing prims). Run the result with
/// [`CommandBatch::execute`].
pub fn plan_import(
    doc: &AiDocument,
    stage: &Stage,
    options: &ImportOptions,
) -> Result<ImportPlan, Error> {
    let (writes, report) = plan_writes(doc, stage, options)?;
    let mut batch = CommandBatch::new(format!("Import {}", display_or(&doc.name, "Illustrator")));
    for w in writes {
        w.push_to(&mut batch);
    }
    Ok(ImportPlan { batch, report })
}

/// One planned write; a `prim.create` or an `attr.set`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Write {
    Create(PrimPath, PrimType),
    Set(PrimPath, Cow<'static, str>, Value),
}

impl Write {
    fn push_to(self, batch: &mut CommandBatch) {
        match self {
            Write::Create(path, prim_type) => batch.push(
                "prim.create",
                serde_json::json!({ "path": path, "prim_type": prim_type }),
            ),
            Write::Set(path, attr, value) => batch.push(
                "attr.set",
                serde_json::json!({ "path": path, "attr": attr, "value": value }),
            ),
        }
    }

    /// Applies the write in a running transaction with the same checks as
    /// `prim.create` / `attr.set`.
    pub(crate) fn apply(self, tx: &mut Transaction<'_>) -> Result<(), Error> {
        match self {
            Write::Create(path, prim_type) => {
                let parent = path
                    .parent()
                    .ok_or(bae_model::ModelError::RootNotEditable)?;
                tx.stage().require_prim(&parent)?;
                if tx.stage().has_prim(&path) {
                    return Err(bae_model::ModelError::PrimExists {
                        sublayer: tx.target().clone(),
                        path,
                    }
                    .into());
                }
                tx.ensure_spec(&parent)?;
                tx.apply(bae_model::Op::CreatePrim {
                    path,
                    specifier: bae_model::Specifier::Def,
                    prim_type: Some(prim_type),
                    index: None,
                })?;
            }
            Write::Set(path, attr, value) => {
                let ty = tx.stage().prim(&path).and_then(|p| p.prim_type().cloned());
                schema::check_value(&path, ty.as_ref(), &attr, &value)?;
                tx.ensure_spec(&path)?;
                tx.apply(bae_model::Op::SetValue {
                    path,
                    attr: attr.into_owned(),
                    value: Some(value),
                })?;
            }
        }
        Ok(())
    }
}

/// The prims `writes` make, each with all that is made in it, by the path of the first; and
/// what is written to others.
#[allow(clippy::type_complexity)]
pub(crate) fn grown(writes: Vec<Write>) -> (Vec<(PrimPath, PrimTree)>, Vec<Write>) {
    let mut at = HashMap::new();
    let mut prims: Vec<(PrimPath, PrimTree, Option<usize>)> = Vec::new();
    let mut others = Vec::new();
    for w in writes {
        match w {
            Write::Create(path, ty) => {
                let parent = path.parent().and_then(|p| at.get(&p).copied());
                at.insert(path.clone(), prims.len());
                let tree = PrimTree {
                    name: path.name().to_owned(),
                    spec: PrimSpec::def(ty),
                    children: Vec::new(),
                };
                prims.push((path, tree, parent));
            }
            Write::Set(path, attr, value) => match at.get(&path) {
                Some(&i) => {
                    let attrs = &mut prims[i].1.spec.attrs;
                    attrs.insert(attr.into_owned().into(), AttrSpec::with_value(value));
                }
                None => others.push(Write::Set(path, attr, value)),
            },
        }
    }
    // Each is made after its parent, and in order.
    let mut roots = Vec::new();
    while let Some((path, mut tree, parent)) = prims.pop() {
        tree.children.reverse();
        match parent {
            Some(p) => prims[p].1.children.push(tree),
            None => roots.push((path, tree)),
        }
    }
    roots.reverse();
    (roots, others)
}

fn check(path: &PrimPath, tree: &PrimTree) -> Result<(), Error> {
    for (attr, spec) in &tree.spec.attrs {
        if let Some(value) = &spec.value {
            schema::check_value(path, tree.spec.prim_type.as_ref(), attr, value)?;
        }
    }
    let mut children = tree.children.iter();
    children.try_for_each(|c| check(&path.child(&c.name)?, c))
}

/// Applies `writes`: whole prims at once, which is many times faster than one value after the
/// other.
pub(crate) fn apply_all(writes: Vec<Write>, tx: &mut Transaction<'_>) -> Result<(), Error> {
    let (prims, others) = grown(writes);
    for (path, tree) in prims {
        let parent = path
            .parent()
            .ok_or(bae_model::ModelError::RootNotEditable)?;
        tx.stage().require_prim(&parent)?;
        check(&path, &tree)?;
        tx.ensure_spec(&parent)?;
        tx.apply(bae_model::Op::RestorePrim {
            path: path.clone(),
            tree,
            index: None,
        })?;
        tx.place_child(&path, bae_model::Place::Last);
    }
    others.into_iter().try_for_each(|w| w.apply(tx))
}

pub(crate) fn plan_writes(
    doc: &AiDocument,
    stage: &Stage,
    options: &ImportOptions,
) -> Result<(Vec<Write>, ImportReport), Error> {
    if doc.artboards.is_empty() {
        return Err(Error::NoArtboards);
    }
    let selected: Vec<(usize, &Artboard)> = if options.artboards.is_empty() {
        doc.artboards.iter().enumerate().collect()
    } else {
        options
            .artboards
            .iter()
            .map(|&i| {
                doc.artboards
                    .get(i)
                    .map(|a| (i, a))
                    .ok_or(Error::NoSuchArtboard(i))
            })
            .collect::<Result<_, _>>()?
    };
    let mut p = Planner::new(stage, options);
    p.report = ImportReport {
        name: doc.name.clone(),
        source: source_token(doc.source).to_owned(),
        warnings: doc.warnings.clone(),
        ..ImportReport::default()
    };
    let multi = doc.artboards.len() > 1;
    for (index, artboard) in selected {
        let comp_name = if multi {
            format!("{} {}", display_or(&doc.name, "Illustrator"), artboard.name)
        } else {
            display_or(&doc.name, &artboard.name).to_owned()
        };
        p.artboard(index, artboard, &comp_name)?;
    }
    Ok((p.writes, p.report))
}

/// Layer ▸ Create ▸ Create Shapes from Vector Layer: writes the visible
/// artwork of `artboard` (every visible layer, topmost first) into the
/// existing `contents` folder of a shape layer as AE does: a group per path
/// and group ("Group 1" …), its sub-paths ("Path 1" …), fills and strokes.
/// Coordinates stay in artboard space (the footage layer's pixels). Text and
/// clipping are left out with a warning; returns the warnings.
pub fn write_vector_contents(
    tx: &mut Transaction<'_>,
    artboard: &Artboard,
    contents: &PrimPath,
) -> Result<Vec<String>, Error> {
    let options = ImportOptions::default();
    let mut p = Planner::new(tx.stage(), &options);
    let mut counters = Counters::default();
    let mut text = false;
    for layer in artboard.layers.iter().filter(|l| l.visible) {
        for item in &layer.items {
            text |= matches!(item, AiItem::Text(_));
            p.item(contents, item, [0.0, 0.0], &mut counters)?;
        }
    }
    let Planner {
        writes, mut report, ..
    } = p;
    if text {
        report
            .warnings
            .push("text is not converted (create outlines in Illustrator first)".into());
    }
    for w in writes {
        w.apply(tx)?;
    }
    Ok(report.warnings)
}

fn source_token(s: crate::doc::SourceFormat) -> &'static str {
    use crate::doc::SourceFormat as S;
    match s {
        S::AiPdf => "ai",
        S::Pdf => "pdf",
        S::Bridge => "bridge",
        S::Clipboard => "clipboard",
        S::Code => "code",
    }
}

fn display_or<'a>(name: &'a str, fallback: &'a str) -> &'a str {
    if name.trim().is_empty() {
        fallback
    } else {
        name.trim()
    }
}

/// A prim name from a display name: letters, digits, `_` and `-` (any script),
/// at most 64 characters, never starting with `-`.
pub(crate) fn sanitize_name(display: &str) -> String {
    let mut s: String = display
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    while s.starts_with('-') {
        s.remove(0);
    }
    if s.is_empty() { "item".to_owned() } else { s }
}

/// Unique prim names against the stage and everything planned so far.
struct Names<'s> {
    stage: &'s Stage,
    planned: HashSet<PrimPath>,
}

impl Names<'_> {
    fn exists(&self, path: &PrimPath) -> bool {
        self.planned.contains(path)
            || self.stage.has_prim(path)
            || self.stage.sublayers().any(|s| s.has_spec(path))
    }

    fn unique_child(&mut self, parent: &PrimPath, display: &str) -> Result<PrimPath, Error> {
        let mut base = sanitize_name(display);
        if let Some(tag) = self.stage.name_tag() {
            base = format!("{base}_{tag}");
        }
        let mut candidate = parent.child(&base)?;
        let mut n = 2;
        while self.exists(&candidate) {
            candidate = parent.child(&format!("{base}_{n}"))?;
            n += 1;
        }
        self.planned.insert(candidate.clone());
        Ok(candidate)
    }

    /// A fixed child name (`layers`, `contents`, `masks`) under a parent this
    /// import created.
    fn fixed_child(&mut self, parent: &PrimPath, name: &str) -> Result<PrimPath, Error> {
        let path = parent.child(name)?;
        self.planned.insert(path.clone());
        Ok(path)
    }
}

/// Where a layer's name is from.
#[derive(Clone, Copy)]
enum Named {
    /// Somebody gave it in Illustrator.
    There,
    /// It is what the text says.
    Text,
    /// It was made up here.
    Here,
}

impl Named {
    fn of(name: Option<&String>) -> Self {
        match name {
            Some(_) => Named::There,
            None => Named::Here,
        }
    }
}

/// AE-style display-name counters within one parent ("Group 1", "Path 2" …).
#[derive(Default)]
struct Counters {
    group: usize,
    path: usize,
    fill: usize,
    stroke: usize,
    gradient_fill: usize,
    gradient_stroke: usize,
}

impl Counters {
    fn next(counter: &mut usize, base: &str) -> String {
        *counter += 1;
        format!("{base} {counter}")
    }
}

/// What one Illustrator layer turns into, top first.
enum Unit<'d> {
    /// Consecutive vector items: one shape layer.
    Shapes(Vec<&'d AiItem>),
    /// A top-level clip group: a shape layer with the clip as masks.
    Clipped(&'d AiGroup),
    /// Point text; `true` when it was lifted out of a group.
    Text(&'d AiText, bool),
    Image(&'d AiImage),
    /// A group that is a comp of its own.
    Nested(&'d AiGroup),
    /// What has effects or a mask as a whole.
    Picture(&'d AiGroup),
}

pub(crate) struct Planner<'s, 'o> {
    names: Names<'s>,
    pub(crate) writes: Vec<Write>,
    options: &'o ImportOptions,
    pub(crate) report: ImportReport,
    /// Every object of an Illustrator layer is a layer of its own.
    pub(crate) own_layers: bool,
    /// What is made is the inside of a comp.
    pub(crate) in_comp: bool,
    /// A shape layer's anchor point is the middle of its artwork.
    pub(crate) recentre: bool,
    pub(crate) place: Place,
    /// The layers whose `source` is still to be set, with the image each shows.
    pub(crate) images: Vec<(PrimPath, AiImage)>,
    /// Groups with more than shapes in them become comps.
    pub(crate) nest: bool,
    /// The layers whose `source` is a comp still to be made.
    pub(crate) nested: Vec<(PrimPath, Nested)>,
    /// What of the artwork is not here as it is in Illustrator.
    pub(crate) unlike: Vec<Unlike>,
    /// The layers made so far, each with how many of its effects' pixels a point is, and how many
    /// of its layer styles': those come after the layer is moved, turned and scaled.
    made: Vec<(PrimPath, [f64; 2])>,
    /// The layers note which object each is ([`crate::follow`]).
    pub(crate) follow: bool,
}

/// What goes into a comp of its own.
pub(crate) struct Nested {
    pub name: String,
    pub items: Vec<AiItem>,
    /// The part of the artboard that the comp shows, and its size in pixels.
    pub area: kurbo::Rect,
    pub size: [u32; 2],
}

/// Where in the comp a point of the artboard is.
#[derive(Default)]
pub(crate) struct Place {
    /// The artboard's corner, for what is on none of `boards`.
    pub around: [f64; 2],
    /// The comp's.
    pub size: [f64; 2],
    /// The artboards; what is on one is where it is on that, in the middle of the comp.
    pub boards: Vec<kurbo::Rect>,
    /// Scales each artboard to the size of the comp. Else its corner is the comp's.
    pub fit: bool,
}

impl Place {
    /// The position and the scale of an object with its anchor point at `at`, which covers
    /// `bounds`.
    fn of(&self, at: [f64; 2], bounds: Option<kurbo::Rect>) -> ([f64; 2], f64) {
        let on = |b: &&kurbo::Rect| {
            let object = bounds.unwrap_or(kurbo::Rect::new(at[0], at[1], at[0], at[1]));
            let common = b.intersect(object.inflate(0.5, 0.5));
            common.width().max(0.0) * common.height().max(0.0)
        };
        let area = |b: &&kurbo::Rect| (on(b) * 1e3) as u64;
        match self.boards.iter().max_by_key(area).filter(|b| on(b) > 0.0) {
            Some(b) => {
                if !self.fit {
                    return ([at[0] - b.x0, at[1] - b.y0], 1.0);
                }
                let [w, h] = self.size;
                let scale = (w / b.width()).min(h / b.height());
                let from = b.center();
                let x = (at[0] - from.x) * scale + w / 2.0;
                let y = (at[1] - from.y) * scale + h / 2.0;
                ([x, y], scale)
            }
            None => ([at[0] + self.around[0], at[1] + self.around[1]], 1.0),
        }
    }
}

impl<'s, 'o> Planner<'s, 'o> {
    pub(crate) fn new(stage: &'s Stage, options: &'o ImportOptions) -> Self {
        Planner {
            names: Names {
                stage,
                planned: HashSet::new(),
            },
            writes: Vec::new(),
            options,
            report: ImportReport::default(),
            own_layers: false,
            in_comp: false,
            recentre: false,
            place: Place::default(),
            images: Vec::new(),
            nest: false,
            nested: Vec::new(),
            unlike: Vec::new(),
            made: Vec::new(),
            follow: false,
        }
    }

    /// [`Unlike`] of the prim `at` that was made here, or of the next one around it with a name.
    fn unlike(&mut self, what: Difference, at: &PrimPath) {
        let name = std::iter::once(at.clone())
            .chain(at.ancestors())
            .find_map(|p| {
                self.writes.iter().rev().find_map(|w| match w {
                    Write::Set(path, key, Value::String(name)) if key == "name" && *path == p => {
                        Some(name.clone())
                    }
                    _ => None,
                })
            });
        self.unlike.push(Unlike::new(what, name));
    }

    fn create(&mut self, path: &PrimPath, ty: PrimType) {
        self.writes.push(Write::Create(path.clone(), ty));
    }

    fn set(&mut self, path: &PrimPath, attr: impl Into<Cow<'static, str>>, value: Value) {
        self.writes
            .push(Write::Set(path.clone(), attr.into(), value));
    }

    fn warn(&mut self, msg: impl Into<String>) {
        self.report.warnings.push(msg.into());
    }

    /// Creates the missing folders of `path` (and `path` itself).
    fn ensure_folder(&mut self, path: &PrimPath) {
        if path.is_root() || self.names.exists(path) {
            return;
        }
        if let Some(parent) = path.parent() {
            self.ensure_folder(&parent);
        }
        self.names.planned.insert(path.clone());
        self.create(path, PrimType::FOLDER);
    }

    fn artboard(&mut self, index: usize, ab: &Artboard, comp_name: &str) -> Result<(), Error> {
        let [w, h] = ab.size;
        if !(w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0) {
            self.warn(format!(
                "artboard {} ({}): size {w}×{h} is too small, skipped",
                index + 1,
                ab.name
            ));
            return Ok(());
        }
        let folder = self.options.comps_folder.clone();
        self.ensure_folder(&folder);
        let comp = self.names.unique_child(&folder, comp_name)?;
        self.create(&comp, PrimType::COMP);
        let layers = self.names.fixed_child(&comp, "layers")?;
        self.create(&layers, PrimType::FOLDER);
        self.set(&comp, "name", Value::String(comp_name.to_owned()));
        // AE rounds the artboard up to whole pixels.
        let (cw, ch) = (w.ceil().min(30_000.0), h.ceil().min(30_000.0));
        self.set(&comp, "width", Value::Int(cw as i64));
        self.set(&comp, "height", Value::Int(ch as i64));
        let fps = if self.options.fps.is_finite() && self.options.fps > 0.0 {
            self.options.fps
        } else {
            30.0
        };
        self.set(
            &comp,
            "frame_rate",
            Value::FrameRate(bae_model::FrameRate::from_fps(fps)),
        );
        let duration = if self.options.duration.0 > 0 {
            self.options.duration
        } else {
            Time::from_seconds(10.0)
        };
        self.set(&comp, "duration", Value::Time(duration));
        self.report.comps.push(comp.clone());

        if self.options.artboard_prims {
            let folder = PrimPath::new(ARTBOARDS_FOLDER).expect("valid path");
            self.ensure_folder(&folder);
            let art = self.names.unique_child(&folder, &ab.name)?;
            self.create(&art, PrimType::ARTBOARD);
            self.set(&art, "name", Value::String(ab.name.clone()));
            self.set(&art, "size", Value::Vec2([w, h]));
            self.set(&art, "origin", Value::Vec2(ab.origin));
            self.set(&comp, ATTR_ARTBOARD, Value::PrimRef(art.clone()));
            self.report.artboards.push(art);
        }

        // Layer content is drawn around the layer origin; the layer sits at
        // the comp centre (the centre of the artboard).
        let center = [cw / 2.0, ch / 2.0];
        for layer in &ab.layers {
            if self.options.skip_hidden && !layer.visible {
                continue;
            }
            self.ai_layer(&layers, layer, center)?;
        }
        Ok(())
    }

    fn units<'d>(&self, layer: &'d AiLayer) -> Vec<Unit<'d>> {
        let mut units = Vec::new();
        let mut run: Vec<&'d AiItem> = Vec::new();
        let mut lifted: Vec<&'d AiText> = Vec::new();
        let flush =
            |run: &mut Vec<&'d AiItem>, lifted: &mut Vec<&'d AiText>, units: &mut Vec<Unit<'d>>| {
                // Text lifted out of groups goes above the shapes it was in.
                units.extend(lifted.drain(..).map(|t| Unit::Text(t, true)));
                if !run.is_empty() {
                    units.push(Unit::Shapes(std::mem::take(run)));
                }
            };
        for item in &layer.items {
            if self.skipped(item) {
                continue;
            }
            match item {
                AiItem::Text(t) => {
                    flush(&mut run, &mut lifted, &mut units);
                    units.push(Unit::Text(t, false));
                }
                AiItem::Image(i) => {
                    flush(&mut run, &mut lifted, &mut units);
                    units.push(Unit::Image(i));
                }
                AiItem::Group(g) if g.is_picture() => {
                    flush(&mut run, &mut lifted, &mut units);
                    units.push(Unit::Picture(g));
                }
                AiItem::Group(g) if self.nest && crate::paste::needs_comp(item) => {
                    flush(&mut run, &mut lifted, &mut units);
                    units.push(Unit::Nested(g));
                }
                AiItem::Group(g) if g.clip.is_some() => {
                    flush(&mut run, &mut lifted, &mut units);
                    let mut nested = Vec::new();
                    self.collect_text(&g.items, &mut nested);
                    units.extend(nested.into_iter().map(|t| Unit::Text(t, true)));
                    units.push(Unit::Clipped(g));
                }
                AiItem::Group(g) => {
                    self.collect_text(&g.items, &mut lifted);
                    run.push(item);
                }
                AiItem::Path(_) => run.push(item),
            }
            // What blends does so with all that is below, as a layer of its own.
            if self.nest
                && let AiItem::Path(AiPath { blend, .. }) | AiItem::Group(AiGroup { blend, .. }) =
                    item
                && *blend != BlendMode::Normal
                && let Some(alone) = run.pop()
            {
                flush(&mut run, &mut Vec::new(), &mut units);
                run.push(alone);
                flush(&mut run, &mut lifted, &mut units);
            }
        }
        flush(&mut run, &mut lifted, &mut units);
        units
    }

    fn collect_text<'d>(&self, items: &'d [AiItem], out: &mut Vec<&'d AiText>) {
        for item in items {
            if self.skipped(item) {
                continue;
            }
            match item {
                AiItem::Text(t) => out.push(t),
                AiItem::Group(g) => self.collect_text(&g.items, out),
                AiItem::Path(_) | AiItem::Image(_) => {}
            }
        }
    }

    fn skipped(&self, item: &AiItem) -> bool {
        let hidden = match item {
            AiItem::Group(g) => g.hidden,
            AiItem::Path(p) => p.hidden,
            AiItem::Text(t) => t.hidden,
            AiItem::Image(i) => i.hidden,
        };
        (hidden && self.options.skip_hidden)
            || (matches!(item, AiItem::Text(_)) && self.options.text == TextMode::Skip)
    }

    pub(crate) fn ai_layer(
        &mut self,
        layers: &PrimPath,
        layer: &AiLayer,
        center: [f64; 2],
    ) -> Result<(), Error> {
        self.ai_layer_from(layers, layer, center, &mut 0)
    }

    /// [`Self::ai_layer`] of a part of a layer; `shape_units`: how many shape layers the others
    /// have made.
    pub(crate) fn ai_layer_from(
        &mut self,
        layers: &PrimPath,
        layer: &AiLayer,
        center: [f64; 2],
        shape_units: &mut usize,
    ) -> Result<(), Error> {
        let mut lifted_warned = false;
        let units = self.units(layer);
        let last = units.len().saturating_sub(1);
        for (n, unit) in units.into_iter().enumerate() {
            match unit {
                Unit::Text(t, lifted) => {
                    if lifted && !lifted_warned {
                        self.warn(format!(
                            "layer {}: text inside groups was moved to its own text layer above the group",
                            layer.name
                        ));
                        lifted_warned = true;
                    }
                    self.text_layer(layers, t, layer)?;
                }
                Unit::Image(i) => self.image_layer(layers, i, layer)?,
                Unit::Nested(g) => self.nested_layer(layers, g, layer)?,
                Unit::Picture(g) => self.picture(layers, g, layer, center)?,
                Unit::Shapes(items) => {
                    // What a shape layer has inside blends with the rest of it only: in a comp
                    // with something below it what blends is a layer.
                    let items = match self.in_comp && n < last {
                        true => blending_apart(items),
                        false => items,
                    };
                    let apart = self.in_comp
                        && n < last
                        && items.iter().filter(|i| blends(i).is_some()).count() <= MOST_APART;
                    let own = self.own_layers;
                    let together = |a: &&AiItem, b: &&AiItem| {
                        !own && !(apart && (blends(a).is_some() || blends(b).is_some()))
                    };
                    for items in items.chunk_by(together) {
                        *shape_units += 1;
                        let name = match items {
                            [AiItem::Group(AiGroup { name, .. })]
                            | [AiItem::Path(AiPath { name, .. })]
                                if own || apart && blends(items[0]).is_some() =>
                            {
                                name.clone()
                            }
                            _ => None,
                        };
                        let named = Named::of(name.as_ref());
                        let name = name.unwrap_or_else(|| numbered(&layer.name, *shape_units));
                        let all = items.iter().filter_map(|i| item_bounds(i));
                        let bounds = all.reduce(|a, b| a.union(b));
                        let center = self.middle(bounds, center);
                        let (lpath, contents) =
                            self.shape_layer(layers, &name, layer, center, bounds)?;
                        self.origin(&lpath, layer, named);
                        let mut counters = Counters::default();
                        // What a layer has alone blends with the layers below: the layer does.
                        if let [item] = items
                            && let Some((opacity, blend, item)) = blends(item)
                        {
                            self.layer_look(&lpath, opacity, blend);
                            self.item(&contents, &item, center, &mut counters)?;
                            continue;
                        }
                        for item in items {
                            self.item(&contents, item, center, &mut counters)?;
                        }
                    }
                }
                Unit::Clipped(g) => {
                    *shape_units += 1;
                    let display = g
                        .name
                        .clone()
                        .unwrap_or_else(|| numbered(&layer.name, *shape_units));
                    let bounds = g.clip.as_deref().and_then(bounds_of);
                    let center = self.middle(bounds, center);
                    let (lpath, contents) =
                        self.shape_layer(layers, &display, layer, center, bounds)?;
                    self.origin(&lpath, layer, Named::of(g.name.as_ref()));
                    let clips = g.clip.iter().chain(&g.clips).map(Vec::as_slice);
                    let to_layer = kurbo::Affine::translate((-center[0], -center[1]));
                    self.masks(&lpath, clips, to_layer)?;
                    self.layer_look(&lpath, g.opacity, g.blend);
                    if g.hidden {
                        self.set(&lpath, "enabled", Value::Bool(false));
                    }
                    let mut counters = Counters::default();
                    for item in &g.items {
                        self.item(&contents, item, center, &mut counters)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The layer that shows `group` with its effects, and above it the one that is its mask.
    fn picture(
        &mut self,
        layers: &PrimPath,
        group: &AiGroup,
        layer: &AiLayer,
        center: [f64; 2],
    ) -> Result<(), Error> {
        let mut plain = group.clone();
        plain.effects.clear();
        let mask = plain.mask.take();
        let (name, opacity, blend) = (plain.name.clone(), plain.opacity, plain.blend);
        (plain.opacity, plain.blend) = (1.0, BlendMode::Normal);
        // One layer if it can be: of one object it is that.
        let nest = self.nest;
        let layers_of = |group: AiGroup, name: Option<String>| {
            let mut hidden = false;
            let mut item = AiItem::Group(group);
            let mut all = loop {
                match item {
                    AiItem::Group(mut g)
                        if g.items.len() == 1
                            && g.clip.is_none()
                            && g.clips.is_empty()
                            && (g.opacity, g.blend) == (1.0, BlendMode::Normal)
                            && !g.is_picture() =>
                    {
                        hidden |= g.hidden;
                        item = g.items.remove(0);
                    }
                    item if nest && crate::paste::needs_comp(&item) => break vec![item],
                    item => break crate::paste::apart(item, false),
                }
            };
            if let [one] = all.as_mut_slice() {
                let (n, h) = match one {
                    AiItem::Group(g) => (&mut g.name, &mut g.hidden),
                    AiItem::Path(p) => (&mut p.name, &mut p.hidden),
                    AiItem::Text(t) => (&mut t.name, &mut t.hidden),
                    AiItem::Image(i) => (&mut i.name, &mut i.hidden),
                };
                *n = name.or(n.take());
                *h |= hidden;
            }
            all
        };
        let alone = AiLayer {
            items: layers_of(plain, name),
            ..layer.clone()
        };
        let own = std::mem::replace(&mut self.own_layers, true);
        let matte = mask.map(|mask| {
            let inverted = mask.inverted;
            let named = group.name.as_deref().unwrap_or("Group");
            let named = format!("{named} mask");
            let mut all = AiGroup::new(Some(named.clone()));
            all.items = mask.items;
            let of_mask = AiLayer {
                items: layers_of(all, Some(named.clone())),
                ..alone.clone()
            };
            let first = self.made.len();
            self.ai_layer(layers, &of_mask, center)?;
            // (Nothing in it: nothing is light.)
            let made = &self.made[first..];
            if made.len() > 1 {
                self.warn(format!("{named}: only a part of its opacity mask is used"));
                self.unlike
                    .push(Unlike::new(Difference::OpacityMask, group.name.clone()));
            }
            Ok::<_, Error>((self.made.get(first).map(|(path, _)| path.clone()), inverted))
        });
        let first = self.made.len();
        let done = matte.transpose().and_then(|matte| {
            self.ai_layer(layers, &alone, center)?;
            Ok(matte)
        });
        self.own_layers = own;
        let matte = done?;
        // (Where groups with texts in them are taken apart it is several.)
        let made = self.made[first..].to_vec();
        for (path, scales) in made {
            self.layer_look(&path, opacity, blend);
            self.effects(&path, &group.effects, scales, opacity < 1.0)?;
            if let Some((Some(matte), inverted)) = &matte {
                let kind = if *inverted { "luma_inverted" } else { "luma" };
                self.set(&path, "track_matte", Value::Enum(kind.into()));
                self.set(&path, "track_matte_layer", Value::PrimRef(matte.clone()));
                self.set(matte, "enabled", Value::Bool(false));
            }
        }
        Ok(())
    }

    /// `effects` as effects and layer styles of `layer`, on which a point is `scale` and
    /// `style_scale` pixels. `faint`: the layer is not opaque as a whole.
    fn effects(
        &mut self,
        layer: &PrimPath,
        effects: &[AiEffect],
        [scale, style_scale]: [f64; 2],
        faint: bool,
    ) -> Result<(), Error> {
        let (mut folder, mut styles) = (None, None);
        for effect in effects {
            match effect {
                AiEffect::Blur { blur } => {
                    let folder = self.effects_folder(layer, &mut folder)?;
                    // (Gaussian Blur mixes the colours as light does; Illustrator does not.)
                    self.effect(
                        &folder,
                        "ADBE Box Blur2",
                        "Fast Box Blur",
                        &[
                            (1, Value::Float(round6(box_radius(blur * scale)))),
                            (2, Value::Int(BOXES)),
                            // Nothing goes on beyond the edge.
                            (4, Value::Bool(false)),
                        ],
                    )?;
                }
                AiEffect::Shadow { .. } | AiEffect::OuterGlow { .. } => {
                    let path = match &styles {
                        Some(path) => PrimPath::clone(path),
                        None => {
                            let path = self.names.fixed_child(layer, layer_styles::PRIM)?;
                            self.create(&path, PrimType::EFFECT);
                            let id = Value::String(layer_styles::RENDER_ID.into());
                            self.set(&path, "match_name", id);
                            self.set(&path, "name", Value::String("Layer Styles".into()));
                            self.style_group(&path, "blendingOptions", &[]);
                            styles.insert(path).clone()
                        }
                    };
                    self.style(&path, effect, style_scale, faint);
                }
            }
        }
        Ok(())
    }

    fn effects_folder(
        &mut self,
        layer: &PrimPath,
        known: &mut Option<PrimPath>,
    ) -> Result<PrimPath, Error> {
        if known.is_none() {
            let path = self.names.fixed_child(layer, "effects")?;
            self.create(&path, PrimType::FOLDER);
            *known = Some(path);
        }
        Ok(known.clone().expect("just made"))
    }

    fn effect(
        &mut self,
        folder: &PrimPath,
        match_name: &str,
        name: &str,
        settings: &[(u32, Value)],
    ) -> Result<(), Error> {
        let path = self.names.unique_child(folder, name)?;
        self.create(&path, PrimType::EFFECT);
        self.set(&path, "match_name", Value::String(match_name.into()));
        self.set(&path, "name", Value::String(name.into()));
        for (id, value) in settings {
            self.set(&path, param_attr(*id), value.clone());
        }
        Ok(())
    }

    /// Turns the style `token` of `styles` on: with `settings`, else as a new one is.
    fn style_group(&mut self, styles: &PrimPath, token: &str, settings: &[(u32, Value)]) {
        let Some(group) = layer_styles::group(token) else {
            return;
        };
        self.set(styles, param_attr(group.enabled), Value::Bool(true));
        for field in group.fields {
            let given = settings.iter().find(|(id, _)| *id == field.id);
            let value = given.map_or_else(|| field.initial(), |(_, v)| v.clone());
            self.set(styles, param_attr(field.id), value);
        }
    }

    /// The shadow or glow `effect` as a layer style. A shadow goes on below its object, as in
    /// Illustrator, or a light line shows along curved edges; a `faint` layer would show it.
    fn style(&mut self, styles: &PrimPath, effect: &AiEffect, scale: f64, faint: bool) {
        let size = |v: f64| Value::Float(round6((v * scale).clamp(0.0, 250.0)));
        let percent = |v: f64| Value::Float(pct(v));
        let color = |light: &AiLight| {
            let [r, g, b] = light.color;
            Value::Color(color64([r, g, b, 1.0]))
        };
        let mode = |light: &AiLight| Value::Int(style_mode(light.blend));
        match effect {
            AiEffect::Shadow {
                offset: [x, y],
                blur,
                light,
            } => {
                // Towards where the light comes from, against the clock from the right.
                let angle = y.atan2(-x).to_degrees();
                let settings = [
                    (101, mode(light)),
                    (102, color(light)),
                    (103, percent(light.opacity)),
                    (105, Value::Float(round6(angle))),
                    (106, Value::Float(round6(x.hypot(*y) * scale))),
                    (108, size(blur * STYLE_SIZE)),
                    (110, Value::Bool(faint)),
                ];
                self.style_group(styles, "dropShadow", &settings);
            }
            AiEffect::OuterGlow { blur, light } => {
                let settings = [
                    (301, mode(light)),
                    (302, percent(light.opacity)),
                    (305, color(light)),
                    (310, size(blur * STYLE_SIZE)),
                    // As the blur is; by default it is twice as strong.
                    (311, Value::Float(100.0)),
                ];
                self.style_group(styles, "outerGlow", &settings);
            }
            AiEffect::Blur { .. } => {}
        }
    }

    /// `operator` in the contents of a shape, whose origin is `center` on the artboard.
    fn operator(
        &mut self,
        parent: &PrimPath,
        operator: &Operator,
        center: [f64; 2],
    ) -> Result<(), Error> {
        let float = |v: f64| Value::Float(round6(v));
        let (name, token, settings): (_, _, Vec<(&'static str, Value)>) = match operator {
            Operator::Round(radius) => (
                "Round Corners",
                "round_corners",
                vec![("round_corners:radius", float(*radius))],
            ),
            Operator::Pucker(amount) => (
                "Pucker & Bloat",
                "pucker_bloat",
                vec![("pucker_bloat:amount", float(*amount))],
            ),
            Operator::Zigzag {
                size,
                detail,
                smooth,
            } => (
                "Zig Zag",
                "zig_zag",
                vec![
                    ("zig_zag:size", float(*size)),
                    ("zig_zag:detail", float(*detail)),
                    ("zig_zag:points", float(if *smooth { 2.0 } else { 1.0 })),
                ],
            ),
            Operator::Offset(o) => {
                let join = match o.join {
                    kurbo::Join::Miter => 1.0,
                    kurbo::Join::Round => 2.0,
                    kurbo::Join::Bevel => 3.0,
                };
                (
                    "Offset Paths",
                    "offset",
                    vec![
                        ("offset:amount", float(o.amount)),
                        ("offset:line_join", float(join)),
                        ("offset:miter_limit", float(o.miter_limit)),
                    ],
                )
            }
            Operator::Repeater(r) => {
                let anchor = [r.anchor[0] - center[0], r.anchor[1] - center[1]];
                (
                    "Repeater",
                    "repeater",
                    vec![
                        ("repeater:copies", float(r.copies)),
                        ("repeater:anchor_point", Value::Vec2(anchor)),
                        ("repeater:position", Value::Vec2(r.position)),
                        ("repeater:scale", Value::Vec2(r.scale)),
                        ("repeater:rotation", float(r.rotation)),
                    ],
                )
            }
            // (No reader makes others.)
            _ => return Ok(()),
        };
        let path = self.names.unique_child(parent, name)?;
        self.create(&path, PrimType::SHAPE_OPERATOR);
        self.set(&path, "name", Value::String(name.into()));
        self.set(&path, "operator", Value::Enum(token.into()));
        for (attr, value) in settings {
            self.set(&path, attr, value);
        }
        Ok(())
    }

    /// The point of the artboard a shape layer covering `bounds` has its anchor point at.
    fn middle(&self, bounds: Option<kurbo::Rect>, center: [f64; 2]) -> [f64; 2] {
        bounds.filter(|_| self.recentre).map_or(center, |r| {
            let c = r.center();
            [c.x, c.y]
        })
    }

    /// Notes which object of the file a layer is ([`crate::follow`]). `name`: whose.
    fn origin(&mut self, path: &PrimPath, layer: &AiLayer, name: Named) {
        if !self.follow {
            return;
        }
        let object = crate::follow::Object {
            within: layer.name.clone(),
            named: matches!(name, Named::There),
            numbered: matches!(name, Named::Here),
            ..Default::default()
        };
        if let Ok(object) = serde_json::to_string(&object) {
            self.set(path, crate::follow::OBJECT, Value::String(object));
        }
    }

    fn layer_look(&mut self, layer: &PrimPath, opacity: f64, blend: BlendMode) {
        if opacity < 1.0 {
            self.set(layer, "transform:opacity", Value::Float(pct(opacity)));
        }
        if blend != BlendMode::Normal {
            let mode = Value::Enum(blend_token(blend).to_owned());
            self.set(layer, "blend_mode", mode);
        }
    }

    /// A shape layer with `center` of the artboard at its anchor point; returns the
    /// layer and its `contents`.
    fn shape_layer(
        &mut self,
        layers: &PrimPath,
        name: &str,
        layer: &AiLayer,
        center: [f64; 2],
        bounds: Option<kurbo::Rect>,
    ) -> Result<(PrimPath, PrimPath), Error> {
        let path = self.names.unique_child(layers, name)?;
        self.create(&path, PrimType::LAYER);
        self.set(&path, "kind", Value::Enum("shape".into()));
        self.set(&path, "name", Value::String(name.to_owned()));
        self.set(&path, "label", Value::Int(8));
        if !layer.visible {
            self.set(&path, "enabled", Value::Bool(false));
        }
        if layer.locked {
            self.set(&path, "locked", Value::Bool(true));
        }
        let ([x, y], scale) = self.place.of(center, bounds);
        self.set(&path, "transform:position", Value::Vec3([x, y, 0.0]));
        if (scale - 1.0).abs() > 1e-9 {
            let v = Value::Vec3([scale * 100.0, scale * 100.0, 100.0]);
            self.set(&path, "transform:scale", v);
        }
        let contents = self.names.fixed_child(&path, "contents")?;
        self.create(&contents, PrimType::FOLDER);
        self.made.push((path.clone(), [scale; 2]));
        self.report.shape_layers += 1;
        Ok((path, contents))
    }

    fn masks<'c>(
        &mut self,
        layer: &PrimPath,
        clips: impl IntoIterator<Item = &'c [BezierPath]>,
        to_layer: kurbo::Affine,
    ) -> Result<(), Error> {
        let mut folder = None;
        let mut count = 0;
        // Masks count one after the other: only the first clip can have parts beside each other.
        let clips = clips.into_iter().filter(|c| !c.is_empty());
        let mut clips: Vec<_> = clips.map(crate::clip::steps).collect();
        let parts = |steps: &[(_, bool)]| steps.iter().filter(|step| step.1).count() > 1;
        clips.cold_sort_by_key(|steps| !parts(steps));
        if clips.iter().skip(1).any(|steps| parts(steps)) {
            self.warn(format!(
                "{layer}: clipping paths of several parts inside one another show too much"
            ));
            self.unlike(Difference::Clip, layer);
        }
        for (i, clip) in clips.into_iter().enumerate() {
            let folder = match &folder {
                Some(folder) => folder,
                None => {
                    let path = self.names.fixed_child(layer, "masks")?;
                    self.create(&path, PrimType::FOLDER);
                    folder.insert(path)
                }
            };
            for (k, (sub, adds)) in clip.into_iter().enumerate() {
                count += 1;
                let display = format!("Mask {count}");
                let mask = self.names.unique_child(folder, &display)?;
                self.create(&mask, PrimType::MASK);
                self.set(&mask, "name", Value::String(display));
                let closed = BezierPath {
                    closed: true,
                    ..moved_path(&sub, to_layer)
                };
                self.set(&mask, "path", Value::Bezier(closed.into()));
                let mode = match (adds, i > 0 && k == 0) {
                    (true, false) => "add",
                    (true, true) => "intersect",
                    (false, _) => "subtract",
                };
                self.set(&mask, "mode", Value::Enum(mode.into()));
            }
        }
        Ok(())
    }

    fn item(
        &mut self,
        parent: &PrimPath,
        item: &AiItem,
        center: [f64; 2],
        counters: &mut Counters,
    ) -> Result<(), Error> {
        if self.skipped(item) {
            return Ok(());
        }
        match item {
            // Lifted to a text layer (see `units`).
            AiItem::Text(_) => Ok(()),
            AiItem::Image(_) => {
                self.warn(format!("{parent}: an image in a group is left out"));
                self.unlike(Difference::Image, parent);
                Ok(())
            }
            AiItem::Group(g) => {
                if g.clip.is_some() {
                    self.unlike(Difference::Clip, parent);
                    self.warn(format!(
                        "{parent}: nested clipping mask{} imported without clipping",
                        g.name
                            .as_deref()
                            .map(|n| format!(" ({n})"))
                            .unwrap_or_default()
                    ));
                }
                let display = g
                    .name
                    .clone()
                    .unwrap_or_else(|| Counters::next(&mut counters.group, "Group"));
                let inner = self.group(parent, &display, g.opacity, g.blend, g.hidden)?;
                let mut c = Counters::default();
                for child in &g.items {
                    self.item(&inner, child, center, &mut c)?;
                }
                Ok(())
            }
            AiItem::Path(p) => self.path(parent, p, center, counters),
        }
    }

    /// A shape group with its `contents` folder; returns the folder.
    fn group(
        &mut self,
        parent: &PrimPath,
        display: &str,
        opacity: f64,
        blend: BlendMode,
        hidden: bool,
    ) -> Result<PrimPath, Error> {
        let path = self.names.unique_child(parent, display)?;
        self.create(&path, PrimType::SHAPE_GROUP);
        self.set(&path, "name", Value::String(display.to_owned()));
        if opacity < 1.0 {
            self.set(&path, "transform:opacity", Value::Float(pct(opacity)));
        }
        if blend != BlendMode::Normal {
            self.set(
                &path,
                "blend_mode",
                Value::Enum(blend_token(blend).to_owned()),
            );
        }
        if hidden {
            self.set(&path, "enabled", Value::Bool(false));
        }
        let inner = self.names.fixed_child(&path, "contents")?;
        self.create(&inner, PrimType::FOLDER);
        Ok(inner)
    }

    fn path(
        &mut self,
        parent: &PrimPath,
        p: &AiPath,
        center: [f64; 2],
        counters: &mut Counters,
    ) -> Result<(), Error> {
        let display = p
            .name
            .clone()
            .unwrap_or_else(|| Counters::next(&mut counters.group, "Group"));
        let inner = self.group(parent, &display, p.opacity, p.blend, p.hidden)?;
        let mut c = Counters::default();
        let round = |p: &Paint| matches!(&p.kind, PaintKind::Stroke(s) if s.cap == LineCap::Round);
        let round = p.paints.iter().any(round);
        for sub in &p.subpaths {
            let dot = round.then(|| dot(sub)).flatten();
            let sub = dot.as_ref().unwrap_or(sub);
            let name = Counters::next(&mut c.path, "Path");
            let path = self.names.unique_child(&inner, &name)?;
            self.create(&path, PrimType::PATH);
            self.set(&path, "name", Value::String(name));
            self.set(
                &path,
                "path",
                Value::Bezier(offset_path(sub, center).into()),
            );
        }
        for operator in &p.operators {
            self.operator(&inner, operator, center)?;
        }
        for paint in &p.paints {
            self.paint(&inner, paint, center, &mut c)?;
        }
        if let Some(repeater) = p.repeater {
            self.operator(&inner, &Operator::Repeater(repeater), center)?;
        }
        if p.paints.is_empty() {
            self.warn(format!(
                "{display}: path without fill or stroke (invisible)"
            ));
        }
        self.report.paths += 1;
        Ok(())
    }

    fn paint(
        &mut self,
        parent: &PrimPath,
        paint: &Paint,
        center: [f64; 2],
        c: &mut Counters,
    ) -> Result<(), Error> {
        let (ty, name) = match (&paint.kind, &paint.brush) {
            (PaintKind::Fill(_), Brush::Solid(_)) => {
                (PrimType::FILL, Counters::next(&mut c.fill, "Fill"))
            }
            (PaintKind::Stroke(_), Brush::Solid(_)) => {
                (PrimType::STROKE, Counters::next(&mut c.stroke, "Stroke"))
            }
            (PaintKind::Fill(_), Brush::Gradient(_)) => (
                PrimType::GRADIENT_FILL,
                Counters::next(&mut c.gradient_fill, "Gradient Fill"),
            ),
            (PaintKind::Stroke(_), Brush::Gradient(_)) => (
                PrimType::GRADIENT_STROKE,
                Counters::next(&mut c.gradient_stroke, "Gradient Stroke"),
            ),
        };
        let path = self.names.unique_child(parent, &name)?;
        self.create(&path, ty);
        self.set(&path, "name", Value::String(name));
        match &paint.brush {
            Brush::Solid(color) => self.set(&path, "color", Value::Color(color64(*color))),
            Brush::Gradient(g) => self.gradient(&path, g, center),
        }
        if paint.opacity < 1.0 {
            self.set(&path, "opacity", Value::Float(pct(paint.opacity)));
        }
        if paint.blend != BlendMode::Normal {
            self.set(
                &path,
                "blend_mode",
                Value::Enum(blend_token(paint.blend).to_owned()),
            );
        }
        match &paint.kind {
            PaintKind::Fill(rule) => {
                if *rule == FillRule::EvenOdd {
                    self.set(&path, "fill_rule", Value::Enum("even_odd".into()));
                }
            }
            PaintKind::Stroke(s) => {
                self.set(&path, "width", Value::Float(s.width));
                if s.cap != LineCap::Butt {
                    self.set(&path, "line_cap", Value::Enum(cap_token(s.cap).into()));
                }
                if s.join != LineJoin::Miter {
                    self.set(&path, "line_join", Value::Enum(join_token(s.join).into()));
                }
                if s.miter_limit != 4.0 {
                    self.set(&path, "miter_limit", Value::Float(s.miter_limit));
                }
                // Three dashes and gaps, as AE has them; a longer pattern (a
                // PDF's) as one list.
                let names = ["dash_1", "gap_1", "dash_2", "gap_2", "dash_3", "gap_3"];
                if s.dashes.len() <= names.len() {
                    for (name, v) in names.iter().zip(&s.dashes) {
                        self.set(&path, *name, Value::Float(*v));
                    }
                } else if matches!(paint.brush, Brush::Gradient(_)) {
                    self.warn(format!(
                        "{path}: a gradient stroke has more than three dashes: drawn solid"
                    ));
                    self.unlike(Difference::Dashes, parent);
                } else {
                    self.set(&path, "dashes", Value::FloatList(s.dashes.clone()));
                }
                if s.dash_offset != 0.0 {
                    self.set(&path, "dash_offset", Value::Float(s.dash_offset));
                }
            }
        }
        Ok(())
    }

    fn gradient(&mut self, path: &PrimPath, g: &Gradient, center: [f64; 2]) {
        // The gradient's Scale and Rotation are about the group's origin, `center` here.
        let [a, b, c, d, ..] = g.transform.as_coeffs();
        let wide = a.hypot(b);
        let off = |p: kurbo::Point| {
            let at = g.transform * p - kurbo::Vec2::new(center[0], center[1]);
            let p = kurbo::Affine::new([a, b, c, d, 0.0, 0.0]).inverse() * at;
            [p.x, p.y]
        };
        if g.transform != kurbo::Affine::IDENTITY && wide > 0.0 {
            let high = (a * d - b * c) / wide;
            self.set(
                path,
                "gradient_scale",
                Value::Vec2([wide * 100.0, high * 100.0]),
            );
            let turned = b.atan2(a).to_degrees();
            self.set(path, "gradient_rotation", Value::Float(turned));
        }
        if let GradientKind::Radial {
            highlight_length,
            highlight_angle,
        } = g.kind
        {
            self.set(path, "gradient_type", Value::Enum("radial".into()));
            if highlight_length != 0.0 {
                self.set(path, "highlight_length", Value::Float(highlight_length));
                self.set(path, "highlight_angle", Value::Float(highlight_angle));
            }
        }
        self.set(path, "start_point", Value::Vec2(off(g.start)));
        self.set(path, "end_point", Value::Vec2(off(g.end)));
        let (colors, count) = ae_gradient_colors(g);
        self.set(path, "colors", Value::FloatList(colors));
        self.set(path, "color_stops", Value::Int(count as i64));
    }

    /// A layer that shows a group in a comp of its own, so that its opacity, blending mode and
    /// clip are those of the whole.
    fn nested_layer(
        &mut self,
        layers: &PrimPath,
        group: &AiGroup,
        layer: &AiLayer,
    ) -> Result<(), Error> {
        let Some(area) = crate::native::extent(&AiItem::Group(group.clone()), true) else {
            return Ok(());
        };
        let display = group.name.clone().unwrap_or_else(|| "Group".to_owned());
        let path = self.names.unique_child(layers, &display)?;
        self.create(&path, PrimType::LAYER);
        self.origin(&path, layer, Named::of(group.name.as_ref()));
        self.set(&path, "kind", Value::Enum("pre_comp".into()));
        self.set(&path, "name", Value::String(display.clone()));
        if !layer.visible {
            self.set(&path, "enabled", Value::Bool(false));
        }
        if layer.locked {
            self.set(&path, "locked", Value::Bool(true));
        }
        // As large as it is shown, in whole pixels that are whole pixels of what it is in: nothing
        // in it gets softer.
        let (corner, scale) = self.place.of([area.x0, area.y0], Some(area));
        let [left, top] = corner.map(|v| (v - (v + 1e-6).floor()).max(0.0) / scale);
        let area = kurbo::Rect::new(area.x0 - left, area.y0 - top, area.x1, area.y1);
        let pixels = |v: f64| (v * scale - 1e-6).ceil().clamp(1.0, 30_000.0);
        let size = [pixels(area.width()), pixels(area.height())];
        let area = kurbo::Rect::from_origin_size(area.origin(), (size[0] / scale, size[1] / scale));
        let middle = area.center();
        let ([x, y], _) = self.place.of([middle.x, middle.y], Some(area));
        self.set(&path, "transform:anchor_point", {
            Value::Vec3([size[0] / 2.0, size[1] / 2.0, 0.0])
        });
        self.set(&path, "transform:position", Value::Vec3([x, y, 0.0]));
        if group.opacity < 1.0 {
            self.set(&path, "transform:opacity", Value::Float(pct(group.opacity)));
        }
        if group.blend != BlendMode::Normal {
            let mode = Value::Enum(blend_token(group.blend).to_owned());
            self.set(&path, "blend_mode", mode);
        }
        let to_layer =
            kurbo::Affine::scale(scale) * kurbo::Affine::translate(-area.origin().to_vec2());
        let clips = group.clip.iter().chain(&group.clips).map(Vec::as_slice);
        self.masks(&path, clips, to_layer)?;
        self.made.push((path.clone(), [scale; 2]));
        self.nested.push((
            path,
            Nested {
                name: display,
                items: group.items.clone(),
                area,
                size: size.map(|v| v as u32),
            },
        ));
        Ok(())
    }

    fn image_layer(
        &mut self,
        layers: &PrimPath,
        image: &AiImage,
        layer: &AiLayer,
    ) -> Result<(), Error> {
        let display = image.name.clone().unwrap_or_else(|| "Image".to_owned());
        let path = self.names.unique_child(layers, &display)?;
        self.create(&path, PrimType::LAYER);
        self.origin(&path, layer, Named::of(image.name.as_ref()));
        self.set(&path, "kind", Value::Enum("footage".into()));
        self.set(&path, "name", Value::String(display));
        if !layer.visible || image.hidden {
            self.set(&path, "enabled", Value::Bool(false));
        }
        if layer.locked {
            self.set(&path, "locked", Value::Bool(true));
        }
        let size = image.size.map(f64::from);
        let whole = kurbo::Rect::new(0.0, 0.0, size[0], size[1]);
        let middle = image.to_board * whole.center();
        let bounds = image.to_board.transform_rect_bbox(whole);
        let ([x, y], scale) = self.place.of([middle.x, middle.y], Some(bounds));
        let [a, b, c, d, ..] = image.to_board.as_coeffs();
        let high = c.hypot(d).copysign(a * d - b * c);
        if (a * c + b * d).abs() > 1e-3 * (a.hypot(b) * high).abs() {
            self.warn(format!(
                "{path}: a slanted image is shown without its slant"
            ));
            self.unlike(Difference::SlantedImage, &path);
        }
        let round = |v: f64| (v * 1e4).round() / 1e4;
        // (Effects are done on the image's own pixels.)
        let own = (a * d - b * c).abs().sqrt().max(1e-9);
        self.made.push((path.clone(), [1.0 / own, scale]));
        let scale = [a.hypot(b), high].map(|v| round(v * scale * 100.0));
        self.set(&path, "transform:anchor_point", {
            Value::Vec3([size[0] / 2.0, size[1] / 2.0, 0.0])
        });
        self.set(&path, "transform:position", Value::Vec3([x, y, 0.0]));
        self.set(&path, "transform:scale", {
            Value::Vec3([scale[0], scale[1], 100.0])
        });
        let turned = round(b.atan2(a).to_degrees());
        if turned != 0.0 {
            self.set(&path, "transform:rotation", Value::Float(turned));
        }
        if image.opacity < 1.0 {
            self.set(&path, "transform:opacity", Value::Float(pct(image.opacity)));
        }
        if image.blend != BlendMode::Normal {
            let mode = Value::Enum(blend_token(image.blend).to_owned());
            self.set(&path, "blend_mode", mode);
        }
        let clips = image.clips.iter().map(Vec::as_slice);
        self.masks(&path, clips, image.to_board.inverse())?;
        self.images.push((path, image.clone()));
        Ok(())
    }

    fn text_layer(&mut self, layers: &PrimPath, t: &AiText, layer: &AiLayer) -> Result<(), Error> {
        let first_line: String = t
            .text
            .split(['\r', '\n'])
            .next()
            .unwrap_or_default()
            .chars()
            .take(64)
            .collect();
        let display = t
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                if first_line.trim().is_empty() {
                    "Text".to_owned()
                } else {
                    first_line.clone()
                }
            });
        let path = self.names.unique_child(layers, &display)?;
        self.create(&path, PrimType::LAYER);
        // (A file written here has the words as the name of a text nobody named.)
        let words = [first_line.trim(), t.text.trim()];
        let named = t.name.as_deref().map(str::trim);
        let named = named.is_some_and(|n| !n.is_empty() && !words.contains(&n));
        let named = if named { Named::There } else { Named::Text };
        self.origin(&path, layer, named);
        self.set(&path, "kind", Value::Enum("text".into()));
        self.set(&path, "name", Value::String(display));
        self.set(&path, "label", Value::Int(1));
        if !layer.visible || t.hidden {
            self.set(&path, "enabled", Value::Bool(false));
        }
        if layer.locked {
            self.set(&path, "locked", Value::Bool(true));
        }
        let own = |t: &AiText| {
            let mut doc = TextDocument::new(
                t.text.replace("\r\n", "\r").replace('\n', "\r"),
                t.font.clone(),
                t.size,
            );
            match t.fill {
                Some(c) => doc.style.fill_color = c,
                None => doc.style.fill_color = [0.0, 0.0, 0.0, 0.0],
            }
            if let Some((c, w)) = t.stroke {
                doc.style.stroke_color = Some(c);
                doc.style.stroke_width = w;
            }
            doc.paragraph.justification = match t.justification.as_str() {
                "center" | "right" => t.justification.clone(),
                _ => "left".to_owned(),
            };
            Box::new(doc)
        };
        let doc = t.document.clone().unwrap_or_else(|| own(t));
        self.set(&path, "text:source", Value::TextDocument(doc));
        let ([x, y], scale) = self.place.of(t.position, None);
        self.made.push((path.clone(), [scale; 2]));
        self.set(&path, "transform:position", Value::Vec3([x, y, 0.0]));
        if t.rotation != 0.0 {
            self.set(&path, "transform:rotation", Value::Float(t.rotation));
        }
        let scale = t.scale.map(|v| v * scale);
        if scale != [100.0, 100.0] {
            self.set(
                &path,
                "transform:scale",
                Value::Vec3([scale[0], scale[1], 100.0]),
            );
        }
        if t.opacity < 1.0 {
            self.set(&path, "transform:opacity", Value::Float(pct(t.opacity)));
        }
        if t.blend != BlendMode::Normal {
            let mode = Value::Enum(blend_token(t.blend).to_owned());
            self.set(&path, "blend_mode", mode);
        }
        if !t.clips.is_empty() {
            let to_board = kurbo::Affine::translate((t.position[0], t.position[1]))
                * kurbo::Affine::rotate(t.rotation.to_radians())
                * kurbo::Affine::scale_non_uniform(t.scale[0] / 100.0, t.scale[1] / 100.0);
            let clips = t.clips.iter().map(Vec::as_slice);
            self.masks(&path, clips, to_board.inverse())?;
        }
        if let Some(on) = &t.path {
            let folder = self.names.fixed_child(&path, "masks")?;
            if t.clips.is_empty() {
                self.create(&folder, PrimType::FOLDER);
            }
            let mask = self.names.unique_child(&folder, "Path")?;
            self.create(&mask, PrimType::MASK);
            self.set(&mask, "name", Value::String("Path".into()));
            self.set(&mask, "path", Value::Bezier(on.path.clone().into()));
            self.set(&mask, "mode", Value::Enum("none".into()));
            self.set(&path, "text:path", Value::PrimRef(mask));
            let margins = ["text:first_margin", "text:last_margin"];
            for (margin, v) in margins.into_iter().zip(on.margins) {
                if v != 0.0 {
                    self.set(&path, margin, Value::Float(v));
                }
            }
            if on.reversed {
                self.set(&path, "text:reverse_path", Value::Bool(true));
            }
        }
        if t.slant != 0.0 {
            let folder = self.names.fixed_child(&path, "animators")?;
            self.create(&folder, PrimType::FOLDER);
            let animator = self.names.unique_child(&folder, "Slant")?;
            self.create(&animator, PrimType::TEXT_ANIMATOR);
            self.set(&animator, "name", Value::String("Slant".into()));
            self.set(&animator, "animator:skew", Value::Float(t.slant));
        }
        self.report.text_layers += 1;
        Ok(())
    }
}

fn bounds_of(paths: &[BezierPath]) -> Option<kurbo::Rect> {
    use kurbo::Shape;
    let one = |p: &BezierPath| bae_vector::path::to_bez_path(p).bounding_box();
    paths.iter().map(one).reduce(|a, b| a.union(b))
}

fn item_bounds(item: &AiItem) -> Option<kurbo::Rect> {
    match item {
        AiItem::Path(p) => bounds_of(&p.subpaths),
        AiItem::Group(g) => {
            let inside = g.items.iter().filter_map(item_bounds);
            let inside = inside.reduce(|a, b| a.union(b));
            match (inside, g.clip.as_deref().and_then(bounds_of)) {
                (Some(a), Some(clip)) => Some(a.intersect(clip)),
                (a, _) => a,
            }
        }
        AiItem::Text(_) | AiItem::Image(_) => None,
    }
}

/// How often Fast Box Blur blurs, to come near a Gaussian blur.
const BOXES: i64 = 3;

/// Fast Box Blur's Blur Radius that blurs with the standard deviation `sigma`.
fn box_radius(sigma: f64) -> f64 {
    let want = sigma * sigma / BOXES as f64;
    // The pixels within the radius count in full, the next one on each side with the rest.
    let variance = |radius: f64| {
        let (whole, rest) = (radius.floor(), radius.fract());
        let within = whole * (whole + 1.0) * (2.0 * whole + 1.0) / 3.0;
        (within + 2.0 * rest * (whole + 1.0).powi(2)) / (2.0 * radius + 1.0)
    };
    let (mut low, mut high) = (0.0, 2.0 * sigma + 1.0);
    for _ in 0..40 {
        let middle = (low + high) / 2.0;
        if variance(middle) < want {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

/// The number of a layer style's blending mode, in its menu.
fn style_mode(blend: BlendMode) -> i64 {
    match blend {
        BlendMode::Normal => 1,
        BlendMode::Darken => 4,
        BlendMode::Multiply => 5,
        BlendMode::ColorBurn => 6,
        BlendMode::Lighten => 10,
        BlendMode::Screen => 11,
        BlendMode::ColorDodge => 12,
        BlendMode::Overlay => 16,
        BlendMode::SoftLight => 17,
        BlendMode::HardLight => 18,
        BlendMode::Difference => 24,
        BlendMode::Exclusion => 25,
        BlendMode::Hue => 27,
        BlendMode::Saturation => 28,
        BlendMode::Color => 29,
        BlendMode::Luminosity => 30,
        // (Illustrator has no others.)
        _ => 1,
    }
}

/// "Layer", "Layer 2", "Layer 3" … for the shape layers one Ai layer splits into.
fn numbered(name: &str, n: usize) -> String {
    let base = display_or(name, "Layer");
    if n <= 1 {
        base.to_owned()
    } else {
        format!("{base} {n}")
    }
}

fn pct(v: f64) -> f64 {
    (v.clamp(0.0, 1.0) * 100.0 * 1e6).round() / 1e6
}

/// f32 paint colour → project colour, without f32 noise (0.2f32 → 0.2).
fn color64(c: [f32; 4]) -> [f64; 4] {
    c.map(|v| (f64::from(v) * 1e6).round() / 1e6)
}

pub(crate) fn moved_path(p: &BezierPath, by: kurbo::Affine) -> BezierPath {
    let [a, b, c, d, x, y] = by.as_coeffs();
    let point = |v: &[f64; 2]| [a * v[0] + c * v[1] + x, b * v[0] + d * v[1] + y];
    let vector = |v: &[f64; 2]| [a * v[0] + c * v[1], b * v[0] + d * v[1]];
    BezierPath {
        vertices: p.vertices.iter().map(point).collect(),
        in_tangents: p.in_tangents.iter().map(vector).collect(),
        out_tangents: p.out_tangents.iter().map(vector).collect(),
        ..p.clone()
    }
}

/// A line from a point to the same point is a dot where its ends are round (Illustrator and PDFs
/// have it so); here nothing is drawn of one without a length. `None`: `p` is another path.
fn dot(p: &BezierPath) -> Option<BezierPath> {
    /// Too short to see.
    const LENGTH: f64 = 0.01;
    let [first, rest @ ..] = p.vertices.as_slice() else {
        return None;
    };
    let mut tangents = p.in_tangents.iter().chain(&p.out_tangents);
    let still = rest.iter().all(|v| v == first) && tangents.all(|t| *t == [0.0; 2]);
    (still && !rest.is_empty()).then(|| BezierPath {
        vertices: vec![*first, [first[0] + LENGTH, first[1]]],
        in_tangents: vec![[0.0; 2]; 2],
        out_tangents: vec![[0.0; 2]; 2],
        closed: false,
        ..p.clone()
    })
}

fn offset_path(p: &BezierPath, center: [f64; 2]) -> BezierPath {
    BezierPath {
        vertices: p
            .vertices
            .iter()
            .map(|v| [v[0] - center[0], v[1] - center[1]])
            .collect(),
        ..p.clone()
    }
}

/// AE's flat gradient layout: `[pos, r, g, b]` per stop, then `[pos, alpha]`
/// per stop when any stop is not opaque. Returns the data and the colour-stop
/// count.
pub fn ae_gradient_colors(g: &Gradient) -> (Vec<f64>, usize) {
    let mut out = Vec::with_capacity(g.stops.len() * 6);
    for s in &g.stops {
        let c = color64(s.color);
        out.extend([round6(f64::from(s.offset)), c[0], c[1], c[2]]);
    }
    if g.stops.iter().any(|s| s.color[3] < 1.0) {
        for s in &g.stops {
            out.extend([round6(f64::from(s.offset)), color64(s.color)[3]]);
        }
    }
    (out, g.stops.len())
}

fn round6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// More objects than this that blend stay in one layer: so many layers are slow.
const MOST_APART: usize = 50;

/// `items` with what is in groups that blend with what is below them, but do nothing else to it.
fn blending_apart(items: Vec<&AiItem>) -> Vec<&AiItem> {
    fn has(items: &[AiItem]) -> bool {
        items.iter().any(|i| match i {
            AiItem::Path(p) => p.blend != BlendMode::Normal,
            AiItem::Group(g) => g.blend != BlendMode::Normal || is_open(g) && has(&g.items),
            _ => false,
        })
    }
    fn is_open(g: &AiGroup) -> bool {
        (g.opacity, g.blend) == (1.0, BlendMode::Normal)
            && g.clip.is_none()
            && g.clips.is_empty()
            && !g.isolated
            && !g.hidden
            && !g.is_picture()
    }
    fn open<'i>(item: &'i AiItem, out: &mut Vec<&'i AiItem>) {
        match item {
            AiItem::Group(g) if is_open(g) && has(&g.items) => {
                g.items.iter().for_each(|i| open(i, out));
            }
            _ => out.push(item),
        }
    }
    let mut out = Vec::with_capacity(items.len());
    items.into_iter().for_each(|i| open(i, &mut out));
    out
}

/// The opacity and blending mode of a shape or group that blends, and it without them.
fn blends(item: &AiItem) -> Option<(f64, BlendMode, AiItem)> {
    let mut item = match item {
        AiItem::Path(AiPath { blend, .. }) | AiItem::Group(AiGroup { blend, .. })
            if *blend != BlendMode::Normal =>
        {
            item.clone()
        }
        _ => return None,
    };
    let (opacity, blend) = match &mut item {
        AiItem::Path(p) => (&mut p.opacity, &mut p.blend),
        AiItem::Group(g) => (&mut g.opacity, &mut g.blend),
        _ => return None,
    };
    let opacity = std::mem::replace(opacity, 1.0);
    let blend = std::mem::replace(blend, BlendMode::Normal);
    Some((opacity, blend, item))
}

/// Project token of a shape blend mode (`bae_model::schema::BLEND_MODES`).
pub fn blend_token(b: BlendMode) -> &'static str {
    match b {
        BlendMode::Normal => "normal",
        BlendMode::Multiply => "multiply",
        BlendMode::Screen => "screen",
        BlendMode::Overlay => "overlay",
        BlendMode::Darken => "darken",
        BlendMode::Lighten => "lighten",
        BlendMode::ColorDodge => "color_dodge",
        BlendMode::ColorBurn => "color_burn",
        BlendMode::HardLight => "hard_light",
        BlendMode::SoftLight => "soft_light",
        BlendMode::Difference => "difference",
        BlendMode::Exclusion => "exclusion",
        BlendMode::Hue => "hue",
        BlendMode::Saturation => "saturation",
        BlendMode::Color => "color",
        BlendMode::Luminosity => "luminosity",
        BlendMode::LinearBurn => "linear_burn",
        BlendMode::DarkerColor => "darker_color",
        BlendMode::Add => "add",
        BlendMode::LighterColor => "lighter_color",
        BlendMode::LinearLight => "linear_light",
        BlendMode::VividLight => "vivid_light",
        BlendMode::PinLight => "pin_light",
        BlendMode::HardMix => "hard_mix",
    }
}

fn cap_token(c: LineCap) -> &'static str {
    match c {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Projecting => "projecting",
    }
}

fn join_token(j: LineJoin) -> &'static str {
    match j {
        LineJoin::Miter => "miter",
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sanitized() {
        assert_eq!(sanitize_name("Layer 1"), "Layer_1");
        assert_eq!(sanitize_name("图层 1"), "图层_1");
        assert_eq!(sanitize_name("--a"), "a");
        assert_eq!(sanitize_name("  "), "item");
        assert_eq!(sanitize_name(&"x".repeat(100)).len(), 64);
    }

    #[test]
    fn gradient_layout_round_trips_through_bae_vector() {
        let g = Gradient {
            kind: GradientKind::Linear,
            start: kurbo::Point::ZERO,
            end: kurbo::Point::new(10.0, 0.0),
            transform: kurbo::Affine::IDENTITY,
            stops: vec![
                bae_vector::GradientStop {
                    offset: 0.0,
                    color: [1.0, 0.0, 0.0, 1.0],
                },
                bae_vector::GradientStop {
                    offset: 0.25,
                    color: [0.0, 1.0, 0.0, 0.5],
                },
                bae_vector::GradientStop {
                    offset: 1.0,
                    color: [0.0, 0.0, 1.0, 1.0],
                },
            ],
        };
        let (colors, n) = ae_gradient_colors(&g);
        assert_eq!(n, 3);
        assert_eq!(colors.len(), 3 * 4 + 3 * 2);
        assert_eq!(Gradient::stops_from_ae(&colors, n), g.stops);
        // Opaque gradients carry no opacity stops.
        let opaque = Gradient {
            stops: vec![g.stops[0], g.stops[2]],
            ..g
        };
        assert_eq!(ae_gradient_colors(&opaque).0.len(), 8);
    }
}
