//! A drawing in pieces that are drawn one by one, and which of them are where: what the canvas
//! keeps between two frames, so that a change costs what it changes.
//!
//! A piece is an object, or a group that is seen as a whole (it has an opacity, a clipping path,
//! a look of its own); what is in any other group is pieces of its own.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use bae_model::{Change, PrimPath, PrimType, Stage, Value};
use bae_vector::kurbo::{Affine, Rect};
use bae_vector::scene::{DrawItem, VectorScene};

use crate::place::{self, Placed};
use crate::scene::{Painter, Sources};
use crate::{look, query, scene};

#[derive(Clone, Debug)]
pub struct Unit {
    pub path: PrimPath,
    /// In the coordinates of the drawing, before `by`.
    pub scene: Arc<VectorScene>,
    /// Where it is dragged to ([`Carrying`]).
    pub by: Affine,
    /// What it covers, with its strokes.
    pub bounds: Rect,
}

/// What of a drawing is in its pieces.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Part {
    #[default]
    All,
    /// A group, a layer, an object; or a symbol, about its registration point.
    Only(PrimPath),
    Without(PrimPath),
    /// The pieces of a pattern around its own: so many columns and rows with that.
    Around(PrimPath, [i64; 2]),
}

/// The lowest first.
#[derive(Clone, Debug, Default)]
pub struct Units {
    /// Only outlines, this wide.
    wire: Option<f64>,
    part: Part,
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

impl Changed {
    /// Both.
    #[must_use]
    pub fn and(self, other: Changed) -> Changed {
        match (self, other) {
            (Changed::Nothing, one) | (one, Changed::Nothing) => one,
            (Changed::Areas(mut all), Changed::Areas(more)) => {
                all.extend(more);
                Changed::of(all)
            }
            _ => Changed::Everything,
        }
    }

    fn of(mut areas: Vec<Rect>) -> Changed {
        areas.retain(|a| a.area() > 0.0);
        match areas.len() {
            0 => Changed::Nothing,
            n if n > 2000 => Changed::Everything,
            _ => Changed::Areas(areas),
        }
    }
}

impl Units {
    pub fn list(&self) -> &[Unit] {
        &self.list
    }

    /// Shows only outlines, `width` wide in the drawing; `None`: all as it looks. `true`: all of it
    /// has to be read again ([`Units::follow`] without changes).
    pub fn show_wires(&mut self, width: Option<f64>) -> bool {
        if self.wire == width {
            return false;
        }
        let was = std::mem::replace(&mut self.wire, width);
        let (Some(_), Some(width)) = (was, width) else {
            return true;
        };
        // (Another zoom: the same lines, as thin on the screen.)
        for unit in &mut self.list {
            let mut scene = VectorScene::clone(&unit.scene);
            for item in &mut scene.items {
                if let DrawItem::Stroke(line) = item {
                    line.style.width = width;
                }
            }
            unit.scene = Arc::new(scene);
        }
        false
    }

    /// Has only `part` of the drawing in it. `true`: all of it has to be read again
    /// ([`Units::follow`] without changes).
    pub fn show(&mut self, part: Part) -> bool {
        let is_other = self.part != part;
        self.part = part;
        is_other
    }

    /// What of the drawing is worked on alone.
    pub fn root(&self) -> Option<&PrimPath> {
        match &self.part {
            Part::Only(root) => Some(root),
            _ => None,
        }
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
        let painter = Painter::new(stage, drawing, sources).wires(self.wire);
        let part = self.part.clone();
        let part = &part;
        let Some(changes) = changes else {
            *self = Self::read(stage, drawing, part, &painter, None);
            return Changed::Everything;
        };
        // The pieces that are drawn again; or, for another order, other groups: all are looked for.
        let mut again: HashSet<&PrimPath> = HashSet::new();
        let mut look_for_all = false;
        let mut swatches: HashSet<PrimPath> = HashSet::new();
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
                    *self = Self::read(stage, drawing, part, &painter, None);
                    return Changed::Everything;
                }
                continue;
            }
            if folder(drawing, path) == Some(crate::SWATCHES) {
                swatches.extend([path.clone(), from.clone()]);
                continue;
            }
            // (A symbol that is worked on is what a layer is else.)
            let is_own = matches!(part, Part::Only(root)
                if root.is_ancestor_of(path) && root.is_ancestor_of(from));
            if path == drawing || is_shared(drawing, path) && !is_own {
                *self = Self::read(stage, drawing, part, &painter, None);
                return Changed::Everything;
            }
            if is_beside(drawing, path) && !is_own {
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
        let users = match swatches.is_empty() {
            true => HashMap::new(),
            false => crate::swatches::users(stage, drawing, &swatches),
        };
        for path in users.keys() {
            // (In a symbol or a pattern: whatever shows that.)
            if folder(drawing, path) != Some(crate::LAYERS) {
                *self = Self::read(stage, drawing, part, &painter, None);
                return Changed::Everything;
            }
            let mut above = path.self_and_ancestors();
            let unit = above.find_map(|p| self.places.get(&PrimPath::new(p).ok()?));
            again.extend(unit.map(|i| &self.list[*i as usize].path));
        }
        let again: Vec<PrimPath> = again.into_iter().cloned().collect();
        // A group may be seen as a whole from now on, or no more.
        look_for_all |= again.iter().any(|p| !is_unit(stage, p));
        if look_for_all {
            let kept = self.kept(changes);
            let new = Self::read(stage, drawing, part, &painter, Some(&kept));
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
            let old = &self.list[place as usize];
            if let Some(new) = &new
                && new.scene == old.scene
            {
                continue;
            }
            let new = new.unwrap_or_else(|| Unit {
                path: path.clone(),
                scene: Arc::default(),
                by: Affine::IDENTITY,
                bounds: Rect::ZERO,
            });
            areas.extend([old.bounds, new.bounds]);
            self.put(place, new);
        }
        areas.retain(|a| a.area() > 0.0);
        match areas.is_empty() {
            true => Changed::Nothing,
            false => Changed::Areas(areas),
        }
    }

    fn put(&mut self, place: u32, new: Unit) {
        let old = &mut self.list[place as usize];
        self.grid.take(place, old.bounds);
        self.grid.put(place, new.bounds);
        *old = new;
    }

    /// The pieces of each of `objects`, from the lowest of these on. `None`: one of them is a part
    /// of a piece, or nothing of it is seen.
    pub fn of(&self, objects: &HashSet<PrimPath>) -> Option<Vec<Range<u32>>> {
        let mut out: Vec<Range<u32>> = Vec::new();
        let mut last: Option<PrimPath> = None;
        for (i, unit) in self.list.iter().enumerate() {
            let i = i as u32;
            // (The pieces of an object are beside each other.)
            if let (Some(of), Some(range)) = (&last, out.last_mut())
                && of.is_prefix_of(&unit.path)
            {
                range.end = i + 1;
                continue;
            }
            last = match objects.contains(&unit.path) {
                true => Some(unit.path.clone()),
                false => unit.path.ancestors().find(|p| objects.contains(p)),
            };
            if last.is_some() {
                out.push(i..i + 1);
            }
        }
        (out.len() == objects.len()).then_some(out)
    }

    /// The pieces that none of `changes` is about, nor about what they are in.
    fn kept(&self, changes: &[Change]) -> HashMap<PrimPath, Unit> {
        let touched: HashSet<&PrimPath> = changes.iter().map(Change::path).collect();
        let is_touched = |unit: &Unit| {
            let mut above = unit.path.ancestors();
            touched.contains(&unit.path) || above.any(|p| touched.contains(&p))
        };
        // (What has something in it that was touched.)
        let around: HashSet<PrimPath> = touched.iter().flat_map(|t| t.ancestors()).collect();
        let all = self.list.iter();
        let kept = all.filter(|u| !is_touched(u) && !around.contains(&u.path));
        kept.map(|u| (u.path.clone(), u.clone())).collect()
    }

    fn read(
        stage: &Stage,
        drawing: &PrimPath,
        part: &Part,
        painter: &Painter<'_>,
        kept: Option<&HashMap<PrimPath, Unit>>,
    ) -> Self {
        let mut list = Vec::new();
        let none = HashMap::new();
        let (all, without) = match part {
            Part::All => (query::layers(stage, drawing), None),
            Part::Without(art) => (query::layers(stage, drawing), Some(art)),
            Part::Only(root) if query::is_apart(stage, root) || query::is_mask(stage, root) => {
                (query::artwork(stage, root), None)
            }
            Part::Only(root) => (vec![root.clone()], None),
            Part::Around(..) => (Vec::new(), None),
        };
        let kept = kept.unwrap_or(&none);
        for art in all.iter().rev() {
            let within = match (part, art.parent()) {
                (Part::Only(_), Some(parent)) => place::in_drawing(stage, &parent),
                _ => Affine::IDENTITY,
            };
            read(stage, painter, art, within, (kept, without), &mut list);
        }
        if let Part::Around(pattern, copies) = part {
            // (One piece: all of it follows whatever is done to the pattern.)
            let scene = VectorScene {
                items: painter.around_pattern(pattern, *copies),
            };
            list.extend(scene.bounds(true).map(|bounds| Unit {
                path: pattern.clone(),
                scene: Arc::new(scene),
                by: Affine::IDENTITY,
                bounds: bounds.inflate(1.0, 1.0),
            }));
        }
        let places = list.iter().enumerate();
        let places = places.map(|(i, u): (usize, &Unit)| (u.path.clone(), i as u32));
        Units {
            wire: painter.wire,
            part: part.clone(),
            places: places.collect(),
            grid: Grid::new(&list),
            list,
        }
    }
}

/// Objects that are dragged, and so many that the project is told of it only when they are let go
/// of: until then the canvas alone has them where they are.
#[derive(Clone, Debug)]
pub struct Carried {
    /// None is in another one.
    pub objects: Arc<HashSet<PrimPath>>,
    /// In the drawing.
    pub by: Affine,
    /// They stay, and copies of them go.
    pub copies: bool,
}

/// (Whether these are the same objects: not more than that is asked for each frame.)
impl PartialEq for Carried {
    fn eq(&self, other: &Self) -> bool {
        self.is_of(other) && self.by == other.by
    }
}

impl Carried {
    fn is_of(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.objects, &other.objects) && self.copies == other.copies
    }

    /// Whether all is as large as it was: then it is drawn as it was, only elsewhere. (Lines stay
    /// as wide as they are when something gets larger.)
    pub fn is_rigid(&self) -> bool {
        let [a, b, c, d, ..] = self.by.as_coeffs();
        let near = |v: f64, w: f64| (v - w).abs() < 1e-9;
        near(a.hypot(b), 1.0) && near(c.hypot(d), 1.0) && near(a * c + b * d, 0.0)
    }
}

/// The pieces of a drawing while some are [`Carried`].
#[derive(Debug)]
pub struct Carrying {
    what: Carried,
    /// Those that go, as they were and where they are in `units`.
    before: Vec<(u32, Unit)>,
    units: Units,
}

impl Carrying {
    /// `None`: they cannot go alone ([`Units::of`]).
    pub fn new(units: &Units, what: &Carried) -> Option<Self> {
        let of = units.of(&what.objects)?;
        let mut before = Vec::new();
        let units = if what.copies {
            let mut list = Vec::with_capacity(units.list.len() + of.len());
            let mut at = 0;
            for range in of {
                let [from, to] = [range.start, range.end].map(|v| v as usize);
                list.extend_from_slice(&units.list[at..to]);
                for unit in &units.list[from..to] {
                    before.push((list.len() as u32, unit.clone()));
                    list.push(unit.clone());
                }
                at = to;
            }
            list.extend_from_slice(&units.list[at..]);
            Units {
                wire: units.wire,
                part: units.part.clone(),
                grid: Grid::new(&list),
                places: HashMap::new(),
                list,
            }
        } else {
            let all = of.into_iter().flatten();
            before.extend(all.map(|i| (i, units.list[i as usize].clone())));
            units.clone()
        };
        let what = Carried {
            by: Affine::IDENTITY,
            ..what.clone()
        };
        Some(Carrying {
            what,
            before,
            units,
        })
    }

    /// Whether `other` are the same objects, maybe elsewhere.
    pub fn is_of(&self, other: &Carried) -> bool {
        self.what.is_of(other)
    }

    pub fn units(&self) -> &Units {
        &self.units
    }

    /// They are elsewhere now. `project`: it, the drawing and its pictures, for what is not
    /// [`Carried::is_rigid`]: without that they stay.
    pub fn go(
        &mut self,
        to: Affine,
        project: Option<(&Stage, &PrimPath, &dyn Sources)>,
    ) -> Changed {
        self.what.by = to;
        let rigid = self.what.is_rigid();
        let painter = match project {
            _ if rigid => None,
            Some((stage, drawing, sources)) => {
                let painter = Painter::new(stage, drawing, sources);
                Some((stage, painter.wires(self.units.wire)))
            }
            None => return Changed::Nothing,
        };
        let mut areas = Vec::with_capacity(2 * self.before.len());
        for (place, was) in &self.before {
            let mut new = was.clone();
            if let Some((stage, painter)) = &painter {
                let within = was.path.parent().map(|p| place::in_drawing(stage, &p));
                let within = within.unwrap_or(Affine::IDENTITY);
                match drawn(painter, &was.path, to * within) {
                    Some(unit) => new = unit,
                    None => (new.scene, new.bounds) = (Arc::default(), Rect::ZERO),
                }
            } else {
                new.by = to;
                new.bounds = to.transform_rect_bbox(was.bounds);
            }
            areas.extend([self.units.list[*place as usize].bounds, new.bounds]);
            self.units.put(*place, new);
        }
        Changed::of(areas)
    }

    /// What is another without it: where they are, and where they were.
    pub fn ends(&self) -> Changed {
        let was = self.before.iter().map(|(_, unit)| unit.bounds);
        let now = self.before.iter();
        let now = now.map(|(place, _)| self.units.list[*place as usize].bounds);
        Changed::of(was.chain(now).collect())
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

/// Symbols, patterns, brushes: many objects may show it.
fn is_shared(drawing: &PrimPath, path: &PrimPath) -> bool {
    let shared = [
        crate::SYMBOLS,
        crate::PATTERNS,
        crate::BRUSHES,
        crate::ARROWS,
    ];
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
        || scene::is_live_paint(&view)
        || crate::made::Made::of(&view).is_some()
        || query::mask(stage, art).is_some()
        || !crate::effects::of(stage, art).is_empty()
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
    (kept, without): (&HashMap<PrimPath, Unit>, Option<&PrimPath>),
    out: &mut Vec<Unit>,
) {
    if without == Some(art) {
        return;
    }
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
        read(stage, painter, inside, to, (kept, without), out);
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
        by: Affine::IDENTITY,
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
    Changed::of(areas)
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
