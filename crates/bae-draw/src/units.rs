//! A drawing in pieces that are drawn one by one, and which of them are where: what the canvas
//! keeps between two frames, so that a change costs what it changes.
//!
//! A piece is an object, or a group that is seen as a whole (it has an opacity, a clipping path,
//! a look of its own); what is in any other group is pieces of its own.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bae_model::{Change, PrimPath, PrimType, Stage, Value};
use bae_vector::kurbo::{Affine, Rect};
use bae_vector::scene::VectorScene;

use crate::place::{self, Placed};
use crate::scene::{Painter, Sources};
use crate::{look, query};

#[derive(Clone, Debug)]
pub struct Unit {
    pub path: PrimPath,
    /// In the coordinates of the drawing.
    pub scene: Arc<VectorScene>,
    /// What it covers, with its strokes.
    pub bounds: Rect,
}

/// The lowest first.
#[derive(Clone, Debug, Default)]
pub struct Units {
    list: Vec<Unit>,
    places: HashMap<PrimPath, u32>,
    grid: Grid,
}

/// What another state of the drawing changes on the canvas.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Changed {
    #[default]
    Nothing,
    Areas(Vec<Rect>),
    Everything,
}

impl Units {
    pub fn list(&self) -> &[Unit] {
        &self.list
    }

    pub fn get(&self, path: &PrimPath) -> Option<&Unit> {
        self.list.get(*self.places.get(path)? as usize)
    }

    /// Those that may touch `area`, the lowest first.
    pub fn within(&self, area: Rect) -> Vec<u32> {
        let mut all = self.grid.touched(area);
        all.retain(|i| self.list[*i as usize].bounds.overlaps(area));
        all
    }

    /// Takes over what `changes` did to `drawing`; `None`: that is not known, all may be another.
    pub fn follow(
        &mut self,
        stage: &Stage,
        drawing: &PrimPath,
        sources: &dyn Sources,
        changes: Option<&[Change]>,
    ) -> Changed {
        let painter = Painter::new(stage, drawing, sources);
        let Some(changes) = changes else {
            *self = Self::read(stage, drawing, &painter, None);
            return Changed::Everything;
        };
        // The pieces that are drawn again; or, for another order, other groups: all are looked for.
        let mut again: HashSet<&PrimPath> = HashSet::new();
        let mut look_for_all = false;
        for change in changes {
            let path = change.path();
            let from = match change {
                Change::PrimMoved { from, .. } => from,
                _ => path,
            };
            let inside = [path, from].into_iter().any(|p| drawing.is_prefix_of(p));
            if !inside {
                if shows(stage, path) {
                    // (A picture, a color swatch of the project: anything may show it.)
                    *self = Self::read(stage, drawing, &painter, None);
                    return Changed::Everything;
                }
                continue;
            }
            if path == drawing || is_shared(drawing, path) {
                *self = Self::read(stage, drawing, &painter, None);
                return Changed::Everything;
            }
            if is_beside(drawing, path) {
                continue;
            }
            let attr = matches!(change, Change::AttrChanged { attr, .. } if attr != "dissolved");
            let unit = path.self_and_ancestors().find_map(|p| {
                let p = PrimPath::new(p).ok()?;
                self.places.get(&p).map(|i| &self.list[*i as usize].path)
            });
            match unit {
                // (What is in a group that is one piece, too.)
                Some(unit) if attr || unit != path => {
                    again.insert(unit);
                }
                _ => look_for_all = true,
            }
        }
        let again: Vec<PrimPath> = again.into_iter().cloned().collect();
        // A group may be seen as a whole from now on, or no more.
        look_for_all |= again.iter().any(|p| !is_unit(stage, p));
        if look_for_all {
            let kept = self.kept(changes);
            let new = Self::read(stage, drawing, &painter, Some(&kept));
            let changed = differences(&self.list, &new.list);
            *self = new;
            return changed;
        }
        let mut areas = Vec::new();
        for path in again {
            let Some(place) = self.places.get(&path).copied() else {
                continue;
            };
            let new = unit(stage, &painter, &path);
            let old = &mut self.list[place as usize];
            if let Some(new) = &new
                && new.scene == old.scene
            {
                continue;
            }
            let new = new.unwrap_or_else(|| Unit {
                path: path.clone(),
                scene: Arc::default(),
                bounds: Rect::ZERO,
            });
            areas.extend([old.bounds, new.bounds]);
            self.grid.take(place, old.bounds);
            self.grid.put(place, new.bounds);
            *old = new;
        }
        areas.retain(|a| a.area() > 0.0);
        match areas.is_empty() {
            true => Changed::Nothing,
            false => Changed::Areas(areas),
        }
    }

    /// The pieces that none of `changes` is about, nor about what they are in.
    fn kept(&self, changes: &[Change]) -> HashMap<PrimPath, Unit> {
        let touched: HashSet<&PrimPath> = changes.iter().map(Change::path).collect();
        let is_touched = |unit: &Unit| {
            let mut above = unit.path.ancestors();
            touched.contains(&unit.path) || above.any(|p| touched.contains(&p))
        };
        let within = |unit: &Unit| touched.iter().any(|t| unit.path.is_ancestor_of(t));
        // (Looking for those inside a piece is only for groups.)
        let all = self.list.iter();
        let kept = all.filter(|u| !is_touched(u) && !(u.scene.items.len() > 1 && within(u)));
        let kept = kept.filter(|u| touched.len() > 1000 || !within(u));
        kept.map(|u| (u.path.clone(), u.clone())).collect()
    }

    fn read(
        stage: &Stage,
        drawing: &PrimPath,
        painter: &Painter<'_>,
        kept: Option<&HashMap<PrimPath, Unit>>,
    ) -> Self {
        let mut list = Vec::new();
        let none = HashMap::new();
        let layers = query::layers(stage, drawing);
        for layer in layers.iter().rev() {
            read(
                stage,
                painter,
                layer,
                Affine::IDENTITY,
                kept.unwrap_or(&none),
                &mut list,
            );
        }
        let places = list.iter().enumerate();
        let places = places.map(|(i, u): (usize, &Unit)| (u.path.clone(), i as u32));
        Units {
            places: places.collect(),
            grid: Grid::new(&list),
            list,
        }
    }
}

/// Whether a prim outside of a drawing can be seen in it.
fn shows(stage: &Stage, path: &PrimPath) -> bool {
    let view = stage.prim(path);
    view.is_none_or(|v| v.is_a(&PrimType::ASSET) || v.is_a(&PrimType::SWATCH))
        && !path.as_str().starts_with(crate::DRAWINGS)
}

/// The folder of `drawing` that `path` is in: `layers`.
fn folder<'p>(drawing: &PrimPath, path: &'p PrimPath) -> Option<&'p str> {
    let inside = path.as_str().strip_prefix(drawing.as_str())?;
    inside.split('/').nth(1)
}

/// Swatches, symbols, patterns: many objects may show it.
fn is_shared(drawing: &PrimPath, path: &PrimPath) -> bool {
    let shared = [crate::SWATCHES, crate::SYMBOLS, crate::PATTERNS];
    folder(drawing, path).is_some_and(|f| shared.contains(&f))
}

/// Not artwork: artboards, styles nobody is drawn with.
fn is_beside(drawing: &PrimPath, path: &PrimPath) -> bool {
    folder(drawing, path).is_some_and(|f| f != crate::LAYERS)
}

/// Whether `art` is drawn as one piece.
fn is_unit(stage: &Stage, art: &PrimPath) -> bool {
    let Some(view) = stage.prim(art) else {
        return false;
    };
    if !view.is_a(&PrimType::ART_GROUP) && !view.is_a(&PrimType::ART_LAYER) {
        return true;
    }
    let is = |attr: &str, value: &Value| view.value(attr) == Some(value);
    let number = view.value("transform:opacity").and_then(Value::as_f64);
    let mode = view.value("blend_mode").and_then(Value::as_str);
    number.is_some_and(|v| v < 100.0)
        || mode.is_some_and(|m| m != "normal")
        || is("isolated", &Value::Bool(true))
        || look::items(&view).len() > 1
        || query::mask(stage, art).is_some()
        || query::artwork(stage, art).iter().any(|inside| {
            let view = stage.prim(inside);
            view.is_some_and(|v| v.value("clips") == Some(&Value::Bool(true)))
        })
}

fn read(
    stage: &Stage,
    painter: &Painter<'_>,
    art: &PrimPath,
    to: Affine,
    kept: &HashMap<PrimPath, Unit>,
    out: &mut Vec<Unit>,
) {
    if let Some(unit) = kept.get(art) {
        out.push(unit.clone());
        return;
    }
    let Some(view) = stage.prim(art) else {
        return;
    };
    if is_unit(stage, art) {
        out.extend(drawn(painter, art, to));
        return;
    }
    if view.value("visible") == Some(&Value::Bool(false)) {
        return;
    }
    let own = to * Placed::of(&view).matrix();
    for inside in query::artwork(stage, art).iter().rev() {
        let to = match inside.parent() {
            Some(parent) if parent != *art => own * place::up_to(stage, &parent, art),
            _ => own,
        };
        read(stage, painter, inside, to, kept, out);
    }
}

/// `None`: nothing of it is seen.
fn drawn(painter: &Painter<'_>, art: &PrimPath, to: Affine) -> Option<Unit> {
    let scene = VectorScene {
        items: painter.art(art, to),
    };
    let bounds = scene.bounds(true)?;
    // (Smooth edges reach a little further.)
    Some(Unit {
        path: art.clone(),
        scene: Arc::new(scene),
        bounds: bounds.inflate(1.0, 1.0),
    })
}

fn unit(stage: &Stage, painter: &Painter<'_>, art: &PrimPath) -> Option<Unit> {
    let mut above = art.ancestors();
    let hidden = above.any(|p| {
        let view = stage.prim(&p);
        view.is_some_and(|v| v.value("visible") == Some(&Value::Bool(false)))
    });
    let to = place::in_drawing(stage, &art.parent()?);
    drawn(painter, art, to).filter(|_| !hidden)
}

/// Where the canvas is another with `new` than with `old`.
fn differences(old: &[Unit], new: &[Unit]) -> Changed {
    let mut areas = Vec::new();
    let same = |a: &Unit, b: &Unit| a.path == b.path && Arc::ptr_eq(&a.scene, &b.scene);
    let begin = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let (old, new) = (&old[begin..], &new[begin..]);
    let end = old.iter().rev().zip(new.iter().rev());
    let end = end.take_while(|(a, b)| same(a, b)).count();
    let (old, new) = (&old[..old.len() - end], &new[..new.len() - end]);
    // Those that are in both and in the same order stay; an order is looked at from the front.
    let before: HashMap<&PrimPath, (usize, &Unit)> = old
        .iter()
        .enumerate()
        .map(|(i, u)| (&u.path, (i, u)))
        .collect();
    let mut last = None;
    let mut kept = HashSet::new();
    for unit in new {
        let was = before.get(&unit.path);
        let was = was.filter(|(_, was)| Arc::ptr_eq(&was.scene, &unit.scene));
        match was {
            Some((i, _)) if last.is_none_or(|last| *i > last) => {
                last = Some(*i);
                kept.insert(&unit.path);
            }
            _ => areas.push(unit.bounds),
        }
    }
    areas.extend(
        old.iter()
            .filter(|u| !kept.contains(&u.path))
            .map(|u| u.bounds),
    );
    match areas.len() {
        0 => Changed::Nothing,
        n if n > 2000 => Changed::Everything,
        _ => Changed::Areas(areas),
    }
}

/// Which pieces are in which square of the drawing.
#[derive(Clone, Debug, Default)]
struct Grid {
    side: f64,
    cells: HashMap<[i32; 2], Vec<u32>>,
    /// Those that are in very many.
    large: Vec<u32>,
}

/// A piece in more squares than this is looked at for every area.
const MOST: i64 = 64;

impl Grid {
    fn new(units: &[Unit]) -> Self {
        // Squares in which a few pieces are.
        let all = units.iter().map(|u| u.bounds).reduce(|a, b| a.union(b));
        let each = all.map_or(0.0, |a| a.area() / units.len() as f64);
        let mut out = Grid {
            side: (each * 4.0).sqrt().clamp(16.0, 4096.0),
            ..Grid::default()
        };
        for (i, unit) in units.iter().enumerate() {
            out.put(i as u32, unit.bounds);
        }
        out
    }

    fn cells(&self, area: Rect) -> Option<impl Iterator<Item = [i32; 2]> + use<>> {
        let cell = |v: f64| (v / self.side).floor().clamp(-1e6, 1e6) as i64;
        let (x0, x1) = (cell(area.x0), cell(area.x1));
        let (y0, y1) = (cell(area.y0), cell(area.y1));
        let few = (x1 - x0 + 1) * (y1 - y0 + 1) <= MOST;
        let row = move |y: i64| (x0..=x1).map(move |x| [x as i32, y as i32]);
        few.then(|| (y0..=y1).flat_map(row))
    }

    fn put(&mut self, unit: u32, area: Rect) {
        match self.cells(area) {
            Some(cells) => cells.for_each(|c| self.cells.entry(c).or_default().push(unit)),
            None => self.large.push(unit),
        }
    }

    fn take(&mut self, unit: u32, area: Rect) {
        match self.cells(area) {
            Some(cells) => {
                for cell in cells {
                    if let Some(all) = self.cells.get_mut(&cell) {
                        all.retain(|u| *u != unit);
                    }
                }
            }
            None => self.large.retain(|u| *u != unit),
        }
    }

    fn touched(&self, area: Rect) -> Vec<u32> {
        let mut out = self.large.clone();
        match self.cells(area) {
            Some(cells) => {
                out.extend(cells.filter_map(|c| self.cells.get(&c)).flatten());
            }
            None => {
                let inside = |[x, y]: &[i32; 2]| {
                    let (x, y) = (f64::from(*x) * self.side, f64::from(*y) * self.side);
                    Rect::new(x, y, x + self.side, y + self.side).overlaps(area)
                };
                let cells = self.cells.iter().filter(|(c, _)| inside(c));
                out.extend(cells.flat_map(|(_, all)| all));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}
