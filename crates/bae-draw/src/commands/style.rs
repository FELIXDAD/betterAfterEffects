//! Graphic styles: appearances with a name. An object that was given one has all of it itself and
//! says which it was (`style`); when the style is made another one, so are these. Whoever changes
//! the look of such an object by hand takes it off the style, as in Illustrator.

use std::collections::HashSet;

use bae_model::PrimTree;
use bae_model::commands::move_everywhere;
use bae_model::schema::draw::item;
use bae_vector::kurbo::Affine;
use serde::Deserialize;

use super::art::delete;
use super::look::{clear, is_look};
use super::symbol::numbered;
use super::*;
use crate::effects::{self, FOLDER};
use crate::{STYLES, place, query};

/// How large a style is itself: its gradients lie in a square about its middle.
const SIDE: f64 = 100.0;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct StyleOutput {
    pub style: PrimPath,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct StylesOutput {
    pub styles: Vec<PrimPath>,
}

fn is_style(stage: &Stage, path: &PrimPath) -> bool {
    stage
        .prim(path)
        .is_some_and(|v| v.is_a(&PrimType::GRAPHIC_STYLE))
}

fn require(stage: &Stage, style: &PrimPath) -> Result<PrimPath, CommandError> {
    let drawing = query::drawing_of(stage, style).filter(|_| is_style(stage, style));
    drawing.ok_or_else(|| fail(format!("{style} is not a graphic style of a drawing")))
}

fn names(stage: &Stage, drawing: &PrimPath) -> HashSet<String> {
    let all = crate::query::styles(stage, drawing).into_iter();
    all.filter_map(|s| Some(stage.prim(&s)?.value("name")?.as_str()?.to_owned()))
        .collect()
}

/// An appearance without where it is from.
struct Look {
    /// Gradients as in a square of [`SIDE`].
    set: Vec<(String, Value)>,
    /// And whether each is of a fill or stroke alone.
    effects: Vec<(PrimTree, bool)>,
}

/// How large what a gradient lies on is: of a path its outline, of a style the square.
fn size(stage: &Stage, of: &PrimPath) -> [f64; 2] {
    let is_path = stage.prim(of).is_some_and(|v| v.is_a(&PrimType::ART_PATH));
    let own = || place::bounds_with(stage, of, Affine::IDENTITY);
    match is_path.then(own).flatten() {
        Some(own) => [own.width(), own.height()].map(|v| v.max(1e-3)),
        None => [SIDE; 2],
    }
}

/// `value` of a look where all is `by` as large.
fn sized(attr: &str, value: Value, by: [f64; 2]) -> Value {
    let is_place = attr.ends_with(":start_point") || attr.ends_with(":end_point");
    match value {
        Value::Vec2([x, y]) if is_place => Value::Vec2([x * by[0], y * by[1]]),
        value => value,
    }
}

impl Look {
    fn of(stage: &Stage, art: &PrimPath) -> Result<Self, CommandError> {
        let view = stage.require_prim(art)?;
        let own = size(stage, art).map(|v| SIDE / v);
        let names = view.attr_names().into_iter().filter(|n| is_look(n));
        let set = names.filter_map(|name| {
            let value = view.value(name)?.clone();
            Some((name.to_owned(), sized(name, value, own)))
        });
        Ok(Look {
            set: set.collect(),
            effects: effects::of(stage, art)
                .iter()
                .map(|effect| {
                    let on = effects::item(stage, effect).is_some();
                    (PrimTree::of(stage, effect), on)
                })
                .collect(),
        })
    }

    /// Has `art` look so, and no other way.
    fn give(&self, tx: &mut Transaction<'_>, art: &PrimPath) -> Result<(), CommandError> {
        let view = tx.stage().require_prim(art)?;
        let has_paint = view.is_a(&PrimType::ART_PATH) || view.is_a(&PrimType::GRAPHIC_STYLE);
        clear(tx, art)?;
        for old in effects::of(tx.stage(), art) {
            delete(tx, &old)?;
        }
        let by = size(tx.stage(), art).map(|v| v / SIDE);
        for (attr, value) in &self.set {
            // (Letters have colors of their own, pictures and symbols none.)
            let is_paint =
                attr == "look" || attr.split_once(':').is_some_and(|(i, _)| item(i).is_some());
            if has_paint || !is_paint {
                set(tx, art, attr, sized(attr, value.clone(), by))?;
            }
        }
        let own = self.effects.iter().filter(|(_, on)| has_paint || !on);
        let own: Vec<&PrimTree> = own.map(|(tree, _)| tree).collect();
        if own.is_empty() {
            return Ok(());
        }
        let folder = child(art, FOLDER)?;
        ensure_folder(tx, &folder)?;
        for effect in own {
            let mut tree = effect.clone();
            tree.name = new_name("effect");
            let path = child(&folder, &tree.name)?;
            tx.ensure_spec(&folder)?;
            tx.apply(Op::RestorePrim {
                path: path.clone(),
                tree,
                index: None,
            })?;
            tx.place_child(&path, Place::Last);
        }
        Ok(())
    }
}

/// What has a look of its own in `objects`: groups are what is in them.
fn leaves(stage: &Stage, objects: &[PrimPath]) -> Vec<PrimPath> {
    let mut out = Vec::new();
    let mut open: Vec<PrimPath> = objects.to_vec();
    while let Some(art) = open.pop() {
        let is = |t: &PrimType| stage.prim(&art).is_some_and(|v| v.is_a(t));
        match is(&PrimType::ART_GROUP) || is(&PrimType::ART_LAYER) {
            true => open.extend(query::artwork(stage, &art)),
            false => out.push(art),
        }
    }
    out
}

/// All of `drawing` that says it has `style`.
pub(super) fn users(stage: &Stage, drawing: &PrimPath, style: &PrimPath) -> Vec<PrimPath> {
    let mut out = Vec::new();
    let mut open = stage.children(drawing);
    while let Some(path) = open.pop() {
        open.extend(stage.children(&path));
        let view = stage.prim(&path);
        let own = view.as_ref().and_then(|v| v.value("style")?.as_prim_ref());
        if own == Some(style) {
            out.push(path);
        }
    }
    out
}

/// `art` is not as its style says any more.
pub(super) fn leave(tx: &mut Transaction<'_>, art: &PrimPath) -> Result<(), CommandError> {
    if tx.stage().require_prim(art)?.value("style").is_some() {
        tx.clear_attr(art, "style")?;
    }
    Ok(())
}

/// A style that looks as `set` says, after the others.
pub(super) fn add(
    tx: &mut Transaction<'_>,
    drawing: &PrimPath,
    prim: Option<String>,
    name: String,
) -> Result<PrimPath, CommandError> {
    let folder = child(drawing, STYLES)?;
    ensure_folder(tx, &folder)?;
    let path = child(&folder, &prim.unwrap_or_else(|| new_name("style")))?;
    create(tx, &path, PrimType::GRAPHIC_STYLE, None)?;
    set(tx, &path, "name", Value::String(name))?;
    Ok(path)
}

pub struct CreateStyle;

#[derive(Deserialize, JsonSchema)]
pub struct CreateStyleParams {
    pub drawing: PrimPath,
    /// With a number if another style has it.
    #[serde(default)]
    pub name: Option<String>,
    /// The object whose appearance it is; it has the style then (default: nothing is painted).
    #[serde(default)]
    pub from: Option<PrimPath>,
    /// The last segment of its path (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for CreateStyle {
    type Params = CreateStyleParams;
    type Output = StyleOutput;
    const ID: &'static str = "style.create";
    const TITLE: &'static str = "New Graphic Style";
    const DESCRIPTION: &'static str = "Keep the appearance of an object of a drawing with a name: its fills, strokes, effects, opacity and blending, to be given to others (art.apply_style).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<StyleOutput, CommandError> {
        if query::drawing_info(tx.stage(), &p.drawing).is_none() {
            return Err(fail(format!("{} is not a drawing", p.drawing)));
        }
        let name = p.name.filter(|n| !n.trim().is_empty());
        let name = numbered(
            &names(tx.stage(), &p.drawing),
            name.as_deref().unwrap_or("Graphic Style"),
        );
        let look = p.from.as_ref().map(|from| Look::of(tx.stage(), from));
        let look = look.transpose()?;
        let style = add(tx, &p.drawing, p.prim, name)?;
        if let (Some(from), Some(look)) = (&p.from, look) {
            look.give(tx, &style)?;
            if require_art(tx.stage(), from).is_ok() {
                set(tx, from, "style", Value::PrimRef(style.clone()))?;
            }
        }
        Ok(StyleOutput { style })
    }
}

pub struct UpdateStyle;

#[derive(Deserialize, JsonSchema)]
pub struct UpdateStyleParams {
    pub style: PrimPath,
    /// No other style of the drawing has it.
    #[serde(default)]
    pub name: Option<String>,
    /// The object whose appearance it is from now on: all that have the style look so, too.
    #[serde(default)]
    pub from: Option<PrimPath>,
}

impl Command for UpdateStyle {
    type Params = UpdateStyleParams;
    type Output = ();
    const ID: &'static str = "style.update";
    const TITLE: &'static str = "Redefine Graphic Style";
    const DESCRIPTION: &'static str = "Give a graphic style of a drawing another name, or the appearance of an object: everything that has the style looks so then.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let drawing = require(tx.stage(), &p.style)?;
        if let Some(name) = p.name {
            let name = name.trim().to_owned();
            let view = tx.stage().require_prim(&p.style)?;
            let same = view.value("name").and_then(Value::as_str) == Some(name.as_str());
            if name.is_empty() {
                return Err(fail("a style has a name"));
            }
            if !same && names(tx.stage(), &drawing).contains(&name) {
                return Err(fail(format!("there is a style called {name}")));
            }
            set(tx, &p.style, "name", Value::String(name))?;
        }
        if let Some(from) = p.from {
            let look = Look::of(tx.stage(), &from)?;
            look.give(tx, &p.style)?;
            for art in users(tx.stage(), &drawing, &p.style) {
                if art != from {
                    look.give(tx, &art)?;
                }
            }
            if require_art(tx.stage(), &from).is_ok() {
                set(tx, &from, "style", Value::PrimRef(p.style))?;
            }
        }
        Ok(())
    }
}

pub struct ApplyStyle;

#[derive(Deserialize, JsonSchema)]
pub struct ApplyStyleParams {
    /// Objects; of groups and layers all in them.
    pub objects: Vec<PrimPath>,
    pub style: PrimPath,
}

impl Command for ApplyStyle {
    type Params = ApplyStyleParams;
    type Output = ();
    const ID: &'static str = "art.apply_style";
    const TITLE: &'static str = "Apply Graphic Style";
    const DESCRIPTION: &'static str = "Have objects of a drawing look as a graphic style says, and change with it. Texts keep their colors.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require(tx.stage(), &p.style)?;
        let look = Look::of(tx.stage(), &p.style)?;
        for art in leaves(tx.stage(), &p.objects) {
            require_art(tx.stage(), &art)?;
            look.give(tx, &art)?;
            set(tx, &art, "style", Value::PrimRef(p.style.clone()))?;
        }
        Ok(())
    }
}

pub struct BreakStyle;

#[derive(Deserialize, JsonSchema)]
pub struct BreakStyleParams {
    /// Objects; of groups and layers all in them.
    pub objects: Vec<PrimPath>,
}

impl Command for BreakStyle {
    type Params = BreakStyleParams;
    type Output = ();
    const ID: &'static str = "art.break_style";
    const TITLE: &'static str = "Break Link to Graphic Style";
    const DESCRIPTION: &'static str =
        "Have objects of a drawing look as they do without following their graphic style.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for art in leaves(tx.stage(), &p.objects) {
            require_art(tx.stage(), &art)?;
            leave(tx, &art)?;
        }
        Ok(())
    }
}

pub struct DuplicateStyles;

#[derive(Deserialize, JsonSchema)]
pub struct StylesParams {
    pub styles: Vec<PrimPath>,
}

impl Command for DuplicateStyles {
    type Params = StylesParams;
    type Output = StylesOutput;
    const ID: &'static str = "style.duplicate";
    const TITLE: &'static str = "Duplicate Graphic Style";
    const DESCRIPTION: &'static str =
        "Make copies of graphic styles of a drawing, after the others. Returns them.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<StylesOutput, CommandError> {
        let mut styles = Vec::with_capacity(p.styles.len());
        for style in &p.styles {
            let drawing = require(tx.stage(), style)?;
            let view = tx.stage().require_prim(style)?;
            let name = view.value("name").and_then(Value::as_str).unwrap_or("");
            let name = numbered(&names(tx.stage(), &drawing), name);
            let look = Look::of(tx.stage(), style)?;
            let copy = add(tx, &drawing, None, name)?;
            look.give(tx, &copy)?;
            styles.push(copy);
        }
        Ok(StylesOutput { styles })
    }
}

pub struct MoveStyles;

#[derive(Deserialize, JsonSchema)]
pub struct MoveStylesParams {
    /// In the order they are to have.
    pub styles: Vec<PrimPath>,
    /// Before this one (default: after all).
    #[serde(default)]
    pub before: Option<PrimPath>,
}

impl Command for MoveStyles {
    type Params = MoveStylesParams;
    type Output = ();
    const ID: &'static str = "style.move";
    const TITLE: &'static str = "Move Graphic Styles";
    const DESCRIPTION: &'static str = "Put graphic styles of a drawing into another order.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for style in &p.styles {
            let drawing = require(tx.stage(), style)?;
            let mut all = tx.stage().children(&child(&drawing, STYLES)?);
            all.retain(|s| s != style);
            let index = match &p.before {
                Some(before) if before == style => continue,
                Some(before) => {
                    let at = all.iter().position(|s| s == before);
                    at.ok_or_else(|| fail(format!("{before} is not there")))?
                }
                None => all.len(),
            };
            move_everywhere(tx, style, style, Some(index))?;
        }
        Ok(())
    }
}

pub struct DeleteStyles;

impl Command for DeleteStyles {
    type Params = StylesParams;
    type Output = ();
    const ID: &'static str = "style.delete";
    const TITLE: &'static str = "Delete Graphic Style";
    const DESCRIPTION: &'static str =
        "Delete graphic styles of a drawing. What has one looks as it did.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for style in &p.styles {
            let drawing = require(tx.stage(), style)?;
            for art in users(tx.stage(), &drawing, style) {
                leave(tx, &art)?;
            }
            delete(tx, style)?;
        }
        Ok(())
    }
}
