//! Symbols: artwork that a drawing keeps once and shows wherever an instance of it is. As measured
//! in Illustrator 30.4: what becomes one is replaced by an instance where the topmost of it was,
//! about the middle of what is seen of it; a symbol's name is no other one's.

use std::collections::HashSet;

use bae_model::PrimTree;
use bae_model::commands::move_everywhere;
use bae_vector::kurbo::{Affine, Point, Rect};
use serde::Deserialize;

use super::art::{NewArt, NewKind, add_as, copies, delete, renamed};
use super::order::{home, in_order, relocate};
use super::*;
use crate::place::{self, Placed};
use crate::{SYMBOLS, query};

/// The symbol a command made, and what shows it instead of what it was made of.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SymbolOutput {
    pub symbol: PrimPath,
    pub instance: Option<PrimPath>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SymbolsOutput {
    pub symbols: Vec<PrimPath>,
}

fn require(stage: &Stage, symbol: &PrimPath) -> Result<PrimPath, CommandError> {
    let drawing = query::drawing_of(stage, symbol).filter(|_| query::is_symbol(stage, symbol));
    drawing.ok_or_else(|| fail(format!("{symbol} is not a symbol of a drawing")))
}

fn names(stage: &Stage, drawing: &PrimPath) -> HashSet<String> {
    let all = query::symbols(stage, drawing).into_iter();
    all.filter_map(|s| Some(stage.prim(&s)?.value("name")?.as_str()?.to_owned()))
        .collect()
}

/// `name`, or with a number if another one has it.
fn free(stage: &Stage, drawing: &PrimPath, name: &str) -> String {
    let taken = names(stage, drawing);
    let name = name.trim();
    let numbered = (1..).map(|i| format!("{name} {i}"));
    let mut all = std::iter::once(name.to_owned()).chain(numbered);
    all.find(|n| !taken.contains(n)).unwrap_or_default()
}

/// Has `art` be where it is after `by`, in the coordinates of what it is in.
fn shift(tx: &mut Transaction<'_>, art: &PrimPath, by: Affine) -> Result<(), CommandError> {
    let was = Placed::of(&tx.stage().require_prim(art)?);
    for (attr, value) in was.after(by).changes(&was) {
        set(tx, art, attr, value)?;
    }
    Ok(())
}

/// Artwork that goes into a symbol.
struct Taken {
    /// Topmost first.
    objects: Vec<PrimPath>,
    drawing: PrimPath,
    /// Where an instance of it goes.
    within: PrimPath,
    index: usize,
    about: Point,
}

impl Taken {
    fn of(
        stage: &Stage,
        objects: &[PrimPath],
        about: Option<[f64; 2]>,
    ) -> Result<Self, CommandError> {
        let objects = in_order(stage, outermost(objects));
        let first = objects
            .first()
            .ok_or_else(|| fail("there is nothing to make a symbol of"))?;
        let drawing = query::drawing_of(stage, first);
        let mut all: Option<Rect> = None;
        for object in &objects {
            require_art(stage, object)?;
            if stage.require_prim(object)?.is_a(&PrimType::ART_LAYER) {
                return Err(fail(format!("{object} is a layer")));
            }
            if query::drawing_of(stage, object) != drawing {
                return Err(fail(format!("{object} is of another drawing")));
            }
            let is = place::bounds_with(stage, object, place::in_drawing(stage, object));
            all = all.map_or(is, |all| Some(is.map_or(all, |is| all.union(is))));
        }
        if let Some(about) = &about {
            finite("its registration point", about)?;
        }
        let middle = || all.map_or(Point::ZERO, |all| all.center());
        let (within, first) = home(stage, first);
        let siblings = stage.children(&within);
        Ok(Taken {
            drawing: drawing.ok_or_else(|| fail("it is of no drawing"))?,
            index: siblings.iter().position(|c| *c == first).unwrap_or(0),
            about: about.map_or_else(middle, place::point),
            within,
            objects,
        })
    }

    /// Puts it into `symbol`, or with `keep` copies of it, and an instance where it was.
    fn put(
        self,
        tx: &mut Transaction<'_>,
        symbol: &PrimPath,
        keep: bool,
        prim: Option<String>,
    ) -> Result<Option<PrimPath>, CommandError> {
        let objects = match keep {
            true => copies(tx, &self.objects, Vec::new())?,
            false => self.objects,
        };
        for (i, object) in objects.iter().enumerate() {
            let now = relocate(tx, object, symbol, i)?;
            shift(tx, &now, Affine::translate(-self.about.to_vec2()))?;
        }
        if keep {
            return Ok(None);
        }
        let new = NewArt {
            kind: NewKind::Instance {
                source: symbol.clone(),
                at: [0.0; 2],
            },
            name: None,
            set: Default::default(),
            mask: None,
            effects: Vec::new(),
        };
        let instance = add_as(tx, &self.within, self.index, new, prim)?;
        // (Upright in the drawing, whatever it is in.)
        let within = place::in_drawing(tx.stage(), &self.within);
        let at = within.inverse() * Affine::translate(self.about.to_vec2());
        shift(tx, &instance, at)?;
        Ok(Some(instance))
    }
}

// ----------------------------------------------------------------

pub struct CreateSymbol;

#[derive(Deserialize, JsonSchema)]
pub struct CreateSymbolParams {
    /// Objects of a drawing, not layers.
    pub objects: Vec<PrimPath>,
    /// With a number if another symbol has it.
    #[serde(default)]
    pub name: Option<String>,
    /// Its registration point, in the drawing (default the middle of the objects).
    #[serde(default)]
    pub about: Option<[f64; 2]>,
    /// Its instances can be painted each for itself.
    #[serde(default)]
    pub dynamic: bool,
    /// The objects stay as they are: no instance takes their place.
    #[serde(default)]
    pub keep: bool,
    /// The last segments of the paths of the symbol and the instance (default random ones).
    #[serde(default)]
    pub prim: Option<String>,
    #[serde(default)]
    pub instance: Option<String>,
}

impl Command for CreateSymbol {
    type Params = CreateSymbolParams;
    type Output = SymbolOutput;
    const ID: &'static str = "symbol.create";
    const TITLE: &'static str = "New Symbol";
    const DESCRIPTION: &'static str = "Make a symbol of objects of a drawing: it keeps them once and shows them wherever an instance of it is (art.create, kind instance). One takes their place.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<SymbolOutput, CommandError> {
        let taken = Taken::of(tx.stage(), &p.objects, p.about)?;
        let name = p.name.filter(|n| !n.trim().is_empty());
        let name = name.as_deref().unwrap_or("New Symbol");
        let name = free(tx.stage(), &taken.drawing, name);
        let folder = child(&taken.drawing, SYMBOLS)?;
        ensure_folder(tx, &folder)?;
        let symbol = child(&folder, &p.prim.unwrap_or_else(|| new_name("symbol")))?;
        create(tx, &symbol, PrimType::SYMBOL, None)?;
        set(tx, &symbol, "name", Value::String(name))?;
        if p.dynamic {
            set(tx, &symbol, "dynamic", Value::Bool(true))?;
        }
        let instance = taken.put(tx, &symbol, p.keep, p.instance)?;
        Ok(SymbolOutput { symbol, instance })
    }
}

pub struct RedefineSymbol;

#[derive(Deserialize, JsonSchema)]
pub struct RedefineSymbolParams {
    pub symbol: PrimPath,
    /// Objects of the same drawing, not layers.
    pub objects: Vec<PrimPath>,
    /// Its registration point, in the drawing (default the middle of the objects).
    #[serde(default)]
    pub about: Option<[f64; 2]>,
    /// The objects stay as they are: no instance takes their place.
    #[serde(default)]
    pub keep: bool,
    /// The last segment of the instance's path (default a random one).
    #[serde(default)]
    pub instance: Option<String>,
}

impl Command for RedefineSymbol {
    type Params = RedefineSymbolParams;
    type Output = SymbolOutput;
    const ID: &'static str = "symbol.redefine";
    const TITLE: &'static str = "Redefine Symbol";
    const DESCRIPTION: &'static str = "Make a symbol of a drawing show other objects: all its instances do then. One takes the place of the objects.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<SymbolOutput, CommandError> {
        let drawing = require(tx.stage(), &p.symbol)?;
        // (What shows the symbol itself is what that was.)
        let mut objects = Vec::with_capacity(p.objects.len());
        for object in outermost(&p.objects) {
            match shown_by(tx.stage(), &object).as_ref() == Some(&p.symbol) {
                true => objects.push(broken(tx, &object)?),
                false => objects.push(object),
            }
        }
        for inside in objects.iter().flat_map(|o| instances_in(tx.stage(), o)) {
            let shown = shown_by(tx.stage(), &inside);
            if shown.is_some_and(|s| s == p.symbol || shows(tx.stage(), &s, &p.symbol)) {
                return Err(fail(format!("{} cannot show itself", p.symbol)));
            }
        }
        let taken = Taken::of(tx.stage(), &objects, p.about)?;
        if taken.drawing != drawing {
            return Err(fail("the objects are of another drawing"));
        }
        for old in tx.stage().children(&p.symbol) {
            delete(tx, &old)?;
        }
        let instance = taken.put(tx, &p.symbol, p.keep, p.instance)?;
        Ok(SymbolOutput {
            symbol: p.symbol,
            instance,
        })
    }
}

// ----------------------------------------------------------------

pub struct UpdateSymbol;

#[derive(Deserialize, JsonSchema)]
pub struct UpdateSymbolParams {
    pub symbol: PrimPath,
    /// No other symbol of the drawing has it.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub dynamic: Option<bool>,
}

impl Command for UpdateSymbol {
    type Params = UpdateSymbolParams;
    type Output = ();
    const ID: &'static str = "symbol.update";
    const TITLE: &'static str = "Symbol Options";
    const DESCRIPTION: &'static str = "Give a symbol of a drawing another name, or let its instances be painted each for itself. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let drawing = require(tx.stage(), &p.symbol)?;
        if let Some(name) = p.name {
            let name = name.trim().to_owned();
            let view = tx.stage().require_prim(&p.symbol)?;
            let same = view.value("name").and_then(Value::as_str) == Some(name.as_str());
            if name.is_empty() {
                return Err(fail("a symbol has a name"));
            }
            if !same && names(tx.stage(), &drawing).contains(&name) {
                return Err(fail(format!("there is a symbol called {name}")));
            }
            set(tx, &p.symbol, "name", Value::String(name))?;
        }
        if let Some(dynamic) = p.dynamic {
            set(tx, &p.symbol, "dynamic", Value::Bool(dynamic))?;
        }
        Ok(())
    }
}

pub struct DuplicateSymbols;

#[derive(Deserialize, JsonSchema)]
pub struct SymbolsParams {
    pub symbols: Vec<PrimPath>,
}

impl Command for DuplicateSymbols {
    type Params = SymbolsParams;
    type Output = SymbolsOutput;
    const ID: &'static str = "symbol.duplicate";
    const TITLE: &'static str = "Duplicate Symbol";
    const DESCRIPTION: &'static str =
        "Make copies of symbols of a drawing, after the others. Returns them.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<SymbolsOutput, CommandError> {
        let mut symbols = Vec::with_capacity(p.symbols.len());
        for symbol in &p.symbols {
            let drawing = require(tx.stage(), symbol)?;
            let folder = child(&drawing, SYMBOLS)?;
            let name = tx.stage().require_prim(symbol)?;
            let name = name.value("name").and_then(Value::as_str).unwrap_or("");
            let name = free(tx.stage(), &drawing, name);
            let tree = PrimTree::of(tx.stage(), symbol);
            let tree = renamed(tree, Some(new_name("symbol")));
            let path = child(&folder, &tree.name)?;
            tx.ensure_spec(&folder)?;
            tx.apply(Op::RestorePrim {
                path: path.clone(),
                tree,
                index: None,
            })?;
            tx.place_child(&path, Place::Last);
            set(tx, &path, "name", Value::String(name))?;
            symbols.push(path);
        }
        Ok(SymbolsOutput { symbols })
    }
}

pub struct MoveSymbols;

#[derive(Deserialize, JsonSchema)]
pub struct MoveSymbolsParams {
    /// In the order they are to have.
    pub symbols: Vec<PrimPath>,
    /// Before this one (default: after all).
    #[serde(default)]
    pub before: Option<PrimPath>,
}

impl Command for MoveSymbols {
    type Params = MoveSymbolsParams;
    type Output = ();
    const ID: &'static str = "symbol.move";
    const TITLE: &'static str = "Move Symbols";
    const DESCRIPTION: &'static str = "Put symbols of a drawing into another order.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for symbol in &p.symbols {
            let drawing = require(tx.stage(), symbol)?;
            let mut all = tx.stage().children(&child(&drawing, SYMBOLS)?);
            all.retain(|s| s != symbol);
            let index = match &p.before {
                Some(before) if before == symbol => continue,
                Some(before) => {
                    let at = all.iter().position(|s| s == before);
                    at.ok_or_else(|| fail(format!("{before} is not there")))?
                }
                None => all.len(),
            };
            move_everywhere(tx, symbol, symbol, Some(index))?;
        }
        Ok(())
    }
}

/// What becomes of the instances of a symbol that is deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LastInstances {
    /// They become what they show.
    #[default]
    Expand,
    Delete,
}

pub struct DeleteSymbols;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteSymbolsParams {
    pub symbols: Vec<PrimPath>,
    #[serde(default)]
    pub instances: LastInstances,
}

impl Command for DeleteSymbols {
    type Params = DeleteSymbolsParams;
    type Output = ();
    const ID: &'static str = "symbol.delete";
    const TITLE: &'static str = "Delete Symbol";
    const DESCRIPTION: &'static str =
        "Delete symbols of a drawing. Their instances become what they show, or go, too.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for symbol in &p.symbols {
            let drawing = require(tx.stage(), symbol)?;
            // (One may come out of another one that goes.)
            loop {
                let mut used = instances_in(tx.stage(), &drawing);
                used.retain(|i| shown_by(tx.stage(), i).as_ref() == Some(symbol));
                // (Not those it shows itself with: they go with it.)
                used.retain(|i| !symbol.is_prefix_of(i));
                if used.is_empty() {
                    break;
                }
                for instance in used {
                    match p.instances {
                        LastInstances::Expand => _ = broken(tx, &instance)?,
                        LastInstances::Delete => delete(tx, &instance)?,
                    }
                }
            }
            delete(tx, symbol)?;
        }
        Ok(())
    }
}

// ----------------------------------------------------------------

pub struct BreakSymbol;

#[derive(Deserialize, JsonSchema)]
pub struct BreakSymbolParams {
    pub instances: Vec<PrimPath>,
}

impl Command for BreakSymbol {
    type Params = BreakSymbolParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.break_symbol";
    const TITLE: &'static str = "Break Link to Symbol";
    const DESCRIPTION: &'static str = "Make instances of symbols the artwork that they show; it does not follow the symbol any more. Returns it.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        for instance in &p.instances {
            require_art(tx.stage(), instance)?;
            if shown_by(tx.stage(), instance).is_none() {
                return Err(fail(format!("{instance} is no instance of a symbol")));
            }
        }
        let all = in_order(tx.stage(), outermost(&p.instances)).into_iter();
        let paths = all.map(|instance| broken(tx, &instance));
        Ok(ArtOutput {
            paths: paths.collect::<Result<_, _>>()?,
        })
    }
}

pub struct ReplaceSymbol;

#[derive(Deserialize, JsonSchema)]
pub struct ReplaceSymbolParams {
    pub instances: Vec<PrimPath>,
    /// What they are to show: a symbol of the same drawing.
    pub symbol: PrimPath,
}

impl Command for ReplaceSymbol {
    type Params = ReplaceSymbolParams;
    type Output = ();
    const ID: &'static str = "art.replace_symbol";
    const TITLE: &'static str = "Replace Symbol";
    const DESCRIPTION: &'static str = "Have instances of symbols of a drawing show another symbol, where they are and as large and turned as they are.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let drawing = require(tx.stage(), &p.symbol)?;
        for instance in &p.instances {
            require_art(tx.stage(), instance)?;
            let was = shown_by(tx.stage(), instance);
            if was.is_none() || query::drawing_of(tx.stage(), instance) != Some(drawing.clone()) {
                return Err(fail(format!(
                    "{instance} is no instance of a symbol of this drawing"
                )));
            }
            let mut within = instance.ancestors();
            let within = within.find(|p| query::is_symbol(tx.stage(), p));
            if within.is_some_and(|w| w == p.symbol || shows(tx.stage(), &p.symbol, &w)) {
                return Err(fail(format!("{} cannot show itself", p.symbol)));
            }
            set(tx, instance, "source", Value::PrimRef(p.symbol.clone()))?;
        }
        Ok(())
    }
}

pub struct ResetSymbol;

impl Command for ResetSymbol {
    type Params = BreakSymbolParams;
    type Output = ();
    const ID: &'static str = "art.reset_symbol";
    const TITLE: &'static str = "Reset Transformation";
    const DESCRIPTION: &'static str = "Have instances of symbols of a drawing be as large as the symbols and upright again, where their registration points are.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for instance in &p.instances {
            require_art(tx.stage(), instance)?;
            if shown_by(tx.stage(), instance).is_none() {
                return Err(fail(format!("{instance} is no instance of a symbol")));
            }
            let was = Placed::of(&tx.stage().require_prim(instance)?);
            let within = instance.parent().map(|p| place::in_drawing(tx.stage(), &p));
            let within = within.unwrap_or_default();
            let at = within * was.matrix() * Point::ZERO;
            let to = within.inverse() * Affine::translate(at.to_vec2());
            // (From nothing: what was turned is not turned back, but as if it never was.)
            let upright = Placed {
                position: [0.0; 2],
                anchor: [0.0; 2],
                scale: [100.0; 2],
                rotation: 0.0,
                skew: 0.0,
            };
            let now = upright.after(to);
            for (attr, value) in now.changes(&was) {
                set(tx, instance, attr, value)?;
            }
        }
        Ok(())
    }
}

/// The symbol `art` is an instance of.
fn shown_by(stage: &Stage, art: &PrimPath) -> Option<PrimPath> {
    let view = stage
        .prim(art)
        .filter(|v| v.is_a(&PrimType::ART_INSTANCE))?;
    view.value("source")?.as_prim_ref().cloned()
}

/// The instances in `within`, and itself.
fn instances_in(stage: &Stage, within: &PrimPath) -> Vec<PrimPath> {
    let all = stage.prims_of(&PrimType::ART_INSTANCE);
    let mut all: Vec<PrimPath> = all.to_vec();
    all.retain(|i| within.is_prefix_of(i) && shown_by(stage, i).is_some());
    all
}

/// Whether `symbol` shows `other`, however deep.
fn shows(stage: &Stage, symbol: &PrimPath, other: &PrimPath) -> bool {
    let (mut seen, mut open) = (HashSet::new(), vec![symbol.clone()]);
    while let Some(symbol) = open.pop() {
        for instance in instances_in(stage, &symbol) {
            match shown_by(stage, &instance) {
                Some(shown) if shown == *other => return true,
                Some(shown) if seen.insert(shown.clone()) => open.push(shown),
                _ => {}
            }
        }
    }
    false
}

/// What is said of all of a thing, its name and what is done to it: a single object of a symbol is
/// itself afterwards only if the instance had none of it.
const OF_ALL: [&str; 7] = [
    "name",
    "visible",
    "locked",
    "transform:opacity",
    "blend_mode",
    "isolated",
    "knockout",
];

/// Makes `instance` what it shows: a group, or the one object that is in the symbol. (Illustrator
/// 30.4 forgets how much of the instance was seen through; here it stays.)
fn broken(tx: &mut Transaction<'_>, instance: &PrimPath) -> Result<PrimPath, CommandError> {
    let stage = tx.stage();
    let symbol = shown_by(stage, instance);
    let symbol = symbol.ok_or_else(|| fail(format!("{instance} is no instance of a symbol")))?;
    let within = instance.parent().ok_or(ModelError::RootNotEditable)?;
    let index = stage.children(&within).iter().position(|c| c == instance);
    let view = stage.require_prim(instance)?;
    let placed = Placed::of(&view);
    let said = view.attr_names().into_iter().filter(|attr| {
        *attr != "source" && !attr.starts_with("ai:") && !attr.starts_with("transform:anchor")
    });
    let said = said.filter_map(|attr| Some((attr.to_owned(), view.value(attr)?.clone())));
    let said: Vec<(String, Value)> = said.collect();
    let own = stage.children(instance);
    let trees: Vec<PrimTree> = stage
        .children(&symbol)
        .iter()
        .map(|c| renamed(PrimTree::of(stage, c), None))
        .collect();
    let group = child(&within, &new_name("group"))?;
    create(tx, &group, PrimType::ART_GROUP, index)?;
    for (attr, value) in &said {
        set(tx, &group, attr, value.clone())?;
    }
    let mut inside = Vec::with_capacity(trees.len());
    for tree in trees {
        let path = child(&group, &tree.name)?;
        tx.apply(Op::RestorePrim {
            path: path.clone(),
            tree,
            index: None,
        })?;
        tx.place_child(&path, Place::Last);
        inside.push(path);
    }
    for part in &own {
        move_everywhere(tx, part, &child(&group, part.name())?, None)?;
    }
    delete(tx, instance)?;
    let is_plain = own.is_empty() && !said.iter().any(|(attr, _)| OF_ALL.contains(&attr.as_str()));
    if let ([only], true) = (inside.as_slice(), is_plain) {
        let now = relocate(tx, only, &within, index.unwrap_or(0))?;
        delete(tx, &group)?;
        return Ok(now);
    }
    // (A group is about its own middle.)
    if let Some(all) = place::bounds_with(tx.stage(), &group, Affine::IDENTITY) {
        let middle = all.center();
        let at = placed.matrix() * middle;
        let anchor = Value::Vec2([middle.x, middle.y]);
        set(tx, &group, "transform:anchor_point", anchor)?;
        set(tx, &group, place::POSITION, Value::Vec2([at.x, at.y]))?;
    }
    Ok(group)
}
