//! The Puppet effect's `arap` group: the traced outlines, the meshes and the
//! pins (`super::super::puppet` reads them, `docs/spec/ae/puppet.md` has the
//! formats). Meshes from AE go back as they came while the pins, Density and
//! Expansion are the ones they were made for. Otherwise AE gets each outline
//! with its pins on a makeshift mesh and makes its own from them.

use super::super::Fields;
use super::super::puppet::{self as read, DENSITY, EXPANSION, MESHES, OUTLINES};
use super::effects::{FLOAT_SLIDER, POINT_3D};
use super::*;
use bae_model::{EffectParamDef, ParamKind};
use std::sync::LazyLock;

type Point = [f64; 2];

/// The effect's own parameters as AE defines them: a project says what the
/// ones it leaves out are.
pub(super) static PARAMS: LazyLock<[EffectParamDef; 3]> = LazyLock::new(|| {
    let param = |id: u32, name: &str, kind: ParamKind, default: f64| EffectParamDef {
        id,
        name: name.into(),
        match_name: None,
        kind,
        default: Some(Value::Float(default)),
        flags: Default::default(),
    };
    let engines = ParamKind::Popup {
        options: vec!["Legacy".into(), "Advanced".into()],
    };
    let refinement = ParamKind::Slider {
        valid_min: 1.0,
        valid_max: 20.0,
        slider_min: 1.0,
        slider_max: 20.0,
        precision: 0,
        integer: false,
        display: "none".into(),
    };
    [
        param(1, "Puppet Engine", engines, 2.0),
        param(2, "Mesh Rotation Refinement", refinement, 20.0),
        param(3, "On Transparent", ParamKind::Checkbox, 0.0),
    ]
});

/// Pin Type 1 to 4.
const KINDS: [&str; 4] = ["position", "starch", "bend", "advanced"];
/// A `PEdt` without a mesh.
const UNSOLVED: [u8; 8] = [0x0a, 0xd0, 0xbe, 0xef, 0, 0, 0, 2];

/// One mesh and the pins on it, each with its vertex.
struct Meshed<'a> {
    mesh: Vec<u8>,
    solved: Vec<u8>,
    pins: Vec<(&'a PrimTree, usize)>,
}

/// The group's content. `size`: the layer's; `source`: whether it has one
/// (AE keeps a mesh's outline in shares of it, a shape's or text's in
/// pixels).
pub(super) fn group(
    effect: &PrimTree,
    timing: Timing,
    size: [f64; 3],
    source: bool,
) -> Result<Chunks> {
    let density = number(effect, DENSITY, read::UNSET[0]);
    let expansion = number(effect, EXPANSION, read::UNSET[1]);
    let kind = |t: &PrimTree| string(t, "pin_type").unwrap_or(KINDS[0]).to_owned();
    let pins = |of: &dyn Fn(&str) -> bool| -> Vec<&PrimTree> {
        effect
            .children
            .iter()
            .filter(|t| t.spec.prim_type.as_ref() == Some(&PrimType::PUPPET_PIN) && of(&kind(t)))
            .collect()
    };
    let deforming = pins(&|k| KINDS.contains(&k));
    let overlaps = pins(&|k| k == "overlap");
    let kept = match value(effect, MESHES) {
        Some(Value::Bytes(b)) => unchanged(b, &deforming, [density, expansion]),
        _ => None,
    };
    let outlines = outlines(value(effect, OUTLINES), size);
    let fpol = match value(effect, OUTLINES) {
        Some(Value::Bytes(b)) => b.clone(),
        _ => {
            let mut out = (outlines.len() as u32).to_be_bytes().to_vec();
            outlines
                .iter()
                .for_each(|o| out.extend(path(o, false, [1.0; 2])));
            out
        }
    };
    let meshes = kept.unwrap_or_else(|| makeshift(&outlines, &deforming, expansion, size, source));

    let mut arap = Chunks::group("arap");
    arap.match_name("ADBE FreePin3 Outlines");
    arap.number(b"fpov", 3);
    arap.leaf(b"init", &[1]);
    arap.number(b"olsz", fpol.len() as u32);
    arap.leaf(b"fpol", &fpol);
    arap.list(b"tdbs", data_row(timing));
    let mut list = Chunks::group("-_0_/-");
    for (i, m) in meshes.iter().enumerate() {
        let mut atom = Chunks::group(&format!("Mesh {}", i + 1));
        atom.match_name("ADBE FreePin3 Mesh");
        atom.number(b"fpmv", 6);
        atom.number(b"fpsz", m.mesh.len() as u32);
        atom.leaf(b"fpms", &m.mesh);
        atom.list(b"tdbs", data_row(timing));
        for (mn, v, range) in [
            ("ADBE FreePin3 Mesh Tri Density", density, (0.0, 12.0)),
            ("ADBE FreePin3 Mesh Expansion", expansion, (-2000.0, 2000.0)),
        ] {
            let unset = read::UNSET[usize::from(mn.ends_with("Expansion"))];
            if v != unset {
                let v = v.clamp(range.0, range.1);
                atom.slider(mn, &still(v), timing, range, size)?;
            }
        }
        let mut positions = Chunks::group("-_0_/-");
        for (pin, vertex) in &m.pins {
            let mut p = Chunks::group(name(pin));
            let index = still(*vertex as f64);
            p.slider(
                "ADBE FreePin3 PosPin Vtx Index",
                &index,
                timing,
                (0.0, 0.0),
                size,
            )?;
            let kind = KINDS.iter().position(|k| *k == kind(pin)).unwrap_or(0);
            if kind != 0 {
                let kind = still(kind as f64 + 1.0);
                p.slider("ADBE FreePin3 PosPin Type", &kind, timing, (1.0, 4.0), size)?;
            }
            if let Some(a) = set_attr(pin, "position", None) {
                p.point("ADBE FreePin3 PosPin Position", a, timing, size)?;
            }
            if let Some(a) = set_attr(pin, "scale", Some(100.0)) {
                p.slider(
                    "ADBE FreePin3 PosPin Scale",
                    a,
                    timing,
                    (-100.0, 100.0),
                    size,
                )?;
            }
            if let Some(a) = set_attr(pin, "rotation", Some(0.0)) {
                p.property("ADBE FreePin3 PosPin Rotation", a, timing, [1.0; 3])?;
            }
            positions.subgroup("ADBE FreePin3 PosPin Atom", p);
        }
        atom.subgroup("ADBE FreePin3 PosPins", positions);
        // Overlap pins are on no vertex: the first mesh has them.
        if i == 0 && !overlaps.is_empty() {
            let mut heights = Chunks::group("-_0_/-");
            for pin in &overlaps {
                let mut p = Chunks::group(name(pin));
                if let Some(a) = set_attr(pin, "position", None) {
                    p.point("ADBE FreePin3 HghtPin Position", a, timing, size)?;
                }
                for (key, unset, what) in [("in_front", 0.0, "InFront"), ("extent", 15.0, "Extent")]
                {
                    let mn = format!("ADBE FreePin3 HghtPin {what}");
                    let unset = still(unset);
                    let a = pin.spec.attrs.get(key).unwrap_or(&unset);
                    p.slider(&mn, a, timing, (0.0, 0.0), size)?;
                }
                heights.subgroup("ADBE FreePin3 HghtPin Atom", p);
            }
            atom.subgroup("ADBE FreePin3 HghtPins", heights);
        }
        list.subgroup("ADBE FreePin3 Mesh Atom", atom);
        list.number(b"menv", 1);
        list.number(b"PEvr", 2);
        list.number(b"PEsz", m.solved.len() as u32);
        list.leaf(b"PEdt", &m.solved);
    }
    arap.subgroup("ADBE FreePin3 Mesh Group", list);
    Ok(arap)
}

fn still(v: f64) -> AttrSpec {
    AttrSpec::with_value(Value::Float(v))
}

/// An attribute that says something: AE leaves out what is `unset`.
fn set_attr<'a>(pin: &'a PrimTree, key: &str, unset: Option<f64>) -> Option<&'a AttrSpec> {
    pin.spec.attrs.get(key).filter(|a| {
        !a.keyframes.is_empty()
            || a.expression.is_some()
            || a.value
                .as_ref()
                .is_some_and(|v| unset.is_none() || v.as_f64() != unset)
    })
}

impl Chunks {
    fn slider(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        range: (f64, f64),
        size: [f64; 3],
    ) -> Result<()> {
        self.effect_value(mn, a, timing, FLOAT_SLIDER, Some(range), size)
    }

    /// A pin's place, laid out like a 3D point of an effect.
    fn point(&mut self, mn: &str, a: &AttrSpec, timing: Timing, size: [f64; 3]) -> Result<()> {
        self.effect_value(mn, a, timing, POINT_3D, None, size)
    }
}

/// The stream that goes with outlines or a mesh; it says nothing.
fn data_row(timing: Timing) -> Chunks {
    let mut row = Chunks::group("-_0_/-");
    let mut info = [0; 124];
    put(&mut info, 0, [0xdb, 0x99, 0, 1]);
    info[5] = 1;
    info[9] = 1;
    word(&mut info, 12, timing.base);
    double(&mut info, 16, 0.0001);
    for at in [24, 32, 40, 48] {
        double(&mut info, at, 1.);
    }
    (info[57], info[59]) = (1, 8);
    row.leaf(b"tdb4", &info);
    row.leaf(b"cdat", &[0; 8]);
    row
}

fn rest(pin: &PrimTree) -> Point {
    match value(pin, "rest").or_else(|| value(pin, "position")) {
        Some(Value::Vec2(v)) => *v,
        Some(Value::Vec3(v)) => [v[0], v[1]],
        _ => [0.0; 2],
    }
}

fn near(a: Point, b: Point) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01
}

/// The meshes AE made (`kept`, as `super::super::puppet` keeps them) with
/// `pins`, if they are still the ones for them.
fn unchanged<'a>(kept: &[u8], pins: &[&'a PrimTree], made: [f64; 2]) -> Option<Vec<Meshed<'a>>> {
    let mut left = pins.to_vec();
    let mut out: Vec<Meshed<'a>> = Vec::new();
    for (id, data) in read::kept(kept) {
        match &id {
            b"fpms" => out.push(Meshed {
                mesh: data.to_vec(),
                solved: Vec::new(),
                pins: Vec::new(),
            }),
            b"PEdt" => {
                let mesh = out.last_mut()?;
                mesh.solved = data.to_vec();
                let vertices = read::solved_vertices(data)?;
                for place in read::pin_places(data)? {
                    let i = left.iter().position(|p| near(rest(p), place))?;
                    let vertex = vertices.iter().position(|v| near(*v, place))?;
                    mesh.pins.push((left.remove(i), vertex));
                }
            }
            b"made" => {
                let f = Fields(data);
                if [f.f64(0)?, f.f64(8)?] != made {
                    return None;
                }
            }
            _ => {}
        }
    }
    let whole = !out.is_empty() && out.iter().all(|m| !m.solved.is_empty());
    (left.is_empty() && whole).then_some(out)
}

/// Each outline with pins as a mesh of the outline's bounds with the pins on
/// it: valid, and AE makes a better one of it.
fn makeshift<'a>(
    outlines: &[Vec<Point>],
    pins: &[&'a PrimTree],
    expansion: f64,
    size: [f64; 3],
    source: bool,
) -> Vec<Meshed<'a>> {
    let mut on: Vec<Vec<&'a PrimTree>> = vec![Vec::new(); outlines.len()];
    for pin in pins {
        let p = rest(pin);
        // The outline it is in; off all of them, the one closest.
        let far = |o: &Vec<Point>| match inside(o, p) {
            true => 0.0,
            false => o
                .iter()
                .map(|v| (v[0] - p[0]).hypot(v[1] - p[1]))
                .fold(f64::INFINITY, f64::min),
        };
        let closest =
            (0..outlines.len()).min_by(|a, b| far(&outlines[*a]).total_cmp(&far(&outlines[*b])));
        if let Some(i) = closest {
            on[i].push(pin);
        }
    }
    let share = if source { [size[0], size[1]] } else { [1.0; 2] };
    let long = size[0].max(size[1]);
    outlines
        .iter()
        .zip(on)
        .filter(|(_, pins)| !pins.is_empty())
        .map(|(outline, pins)| {
            let ([left, top], [right, bottom]) = bounds(outline);
            let grow = 1.5 * expansion.max(0.0);
            let mut vertices = vec![
                [left - grow, top - grow],
                [right + grow, top - grow],
                [right + grow, bottom + grow],
                [left - grow, bottom + grow],
            ];
            let mut tris = vec![[0, 1, 2], [0, 2, 3]];
            let pins: Vec<_> = pins
                .into_iter()
                .map(|pin| (pin, insert(&mut vertices, &mut tris, rest(pin))))
                .collect();
            let mut mesh = path(outline, true, share);
            mesh.extend([0xad, 0x0b, 0xeb, 0x0a, 0, 0, 0, 1, 0x20]);
            mesh.extend((vertices.len() as u32).to_be_bytes());
            for c in vertices.iter().flatten() {
                mesh.extend((c / long).to_be_bytes());
            }
            mesh.extend((tris.len() as u32).to_be_bytes());
            for v in tris.iter().flatten() {
                mesh.extend((*v as u32).to_be_bytes());
            }
            let mut solved = UNSOLVED.to_vec();
            solved.resize(30, 0);
            Meshed { mesh, solved, pins }
        })
        .collect()
}

/// Makes `p` a vertex: the triangle it is in falls into three (or, on an
/// edge, both beside it into two). The number of its vertex.
fn insert(vertices: &mut Vec<Point>, tris: &mut Vec<[usize; 3]>, p: Point) -> usize {
    if let Some(i) = vertices.iter().position(|v| near(*v, p)) {
        return i;
    }
    let new = vertices.len();
    vertices.push(p);
    let area = |a: Point, b: Point, c: Point| {
        (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
    };
    let mut out = Vec::new();
    for t in tris.drain(..) {
        let c = t.map(|v| vertices[v]);
        let whole = area(c[0], c[1], c[2]);
        let parts = [
            area(p, c[1], c[2]) / whole,
            area(c[0], p, c[2]) / whole,
            area(c[0], c[1], p) / whole,
        ];
        if parts.iter().any(|w| *w < -1e-9) {
            out.push(t);
            continue;
        }
        out.extend((0..3).filter(|i| parts[*i] > 1e-9).map(|i| {
            let mut part = t;
            part[i] = new;
            part
        }));
    }
    *tris = out;
    new
}

fn bounds(points: &[Point]) -> (Point, Point) {
    points.iter().fold(
        ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
        |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        },
    )
}

/// Whether `p` is in the polygon `outline`.
fn inside(outline: &[Point], p: Point) -> bool {
    let mut odd = false;
    for (i, a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            odd = !odd;
        }
    }
    odd
}

/// A closed polygon as AE writes an outline: its bounds and, per vertex, the
/// vertex and the handles towards the next one. An effect's outlines are in
/// pixels, a mesh's points in shares of its bounds (`of_bounds`) and those in
/// shares of the layer (`share`: its size).
fn path(outline: &[Point], of_bounds: bool, share: Point) -> Vec<u8> {
    let ([left, top], [right, bottom]) = bounds(outline);
    let mut out = vec![2, u8::from(of_bounds)];
    for v in [
        top / share[1],
        left / share[0],
        bottom / share[1],
        right / share[0],
    ] {
        out.extend((v as f32).to_be_bytes());
    }
    out.extend((3 * outline.len() as u32).to_be_bytes());
    let (width, height) = ((right - left).max(1e-9), (bottom - top).max(1e-9));
    for (i, a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        for third in [0.0, 1.0 / 3.0, 2.0 / 3.0] {
            let p = [0, 1].map(|k| a[k] + (b[k] - a[k]) * third);
            let p = if of_bounds {
                [(p[0] - left) / width, (p[1] - top) / height]
            } else {
                p
            };
            for c in p {
                out.extend((c as f32).to_be_bytes());
            }
        }
    }
    out
}

/// A Puppet effect's outlines as polygons: AE's paths, the cells BAE traced,
/// or the whole layer when it has none yet.
fn outlines(stored: Option<&Value>, size: [f64; 3]) -> Vec<Vec<Point>> {
    let found = match stored {
        Some(Value::Bytes(b)) => read::outline_vertices(b),
        Some(Value::FloatList(f)) => traced(f),
        _ => Vec::new(),
    };
    if found.is_empty() {
        let [w, h, _] = size;
        return vec![vec![[0.0, 0.0], [0.0, h], [w, h], [w, 0.0]]];
    }
    found
}

/// The outlines of the cells BAE keeps (columns, rows, the cells' side, the
/// corner of the first, then runs of cells outside and inside in turn).
fn traced(f: &[f64]) -> Vec<Vec<Point>> {
    let [columns, rows, step, x, y, runs @ ..] = f else {
        return Vec::new();
    };
    let (columns, rows) = (*columns as usize, *rows as usize);
    if columns == 0 || rows == 0 || columns * rows > 1 << 20 {
        return Vec::new();
    }
    let mut on = Vec::with_capacity(columns * rows);
    for (i, run) in runs.iter().enumerate() {
        on.extend(std::iter::repeat_n(i % 2 == 1, *run as usize));
    }
    on.resize(columns * rows, false);
    let at = |c: i64, r: i64| {
        c >= 0
            && r >= 0
            && (c as usize) < columns
            && (r as usize) < rows
            && on[r as usize * columns + c as usize]
    };
    // The cells' sides between inside and outside, inside on the right.
    let mut next: BTreeMap<(i64, i64), Vec<(i64, i64)>> = BTreeMap::new();
    for r in 0..rows as i64 {
        for c in 0..columns as i64 {
            if !at(c, r) {
                continue;
            }
            for (outside, from, to) in [
                (at(c, r - 1), (c, r), (c + 1, r)),
                (at(c + 1, r), (c + 1, r), (c + 1, r + 1)),
                (at(c, r + 1), (c + 1, r + 1), (c, r + 1)),
                (at(c - 1, r), (c, r + 1), (c, r)),
            ] {
                if !outside {
                    next.entry(from).or_default().push(to);
                }
            }
        }
    }
    let mut out = Vec::new();
    while let Some((&start, _)) = next.iter().find(|(_, to)| !to.is_empty()) {
        let mut line = vec![start];
        let mut p = start;
        while let Some(q) = next.get_mut(&p).and_then(Vec::pop) {
            if q == start {
                break;
            }
            line.push(q);
            p = q;
        }
        let points: Vec<Point> = line
            .iter()
            .map(|(c, r)| [x + *c as f64 * step, y + *r as f64 * step])
            .collect();
        let turn: f64 = (0..points.len())
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        // Holes turn the other way; AE's meshes have none.
        if turn > 0.0 {
            out.push(smoothed(&points, *step));
        }
    }
    out
}

/// The polygon without the points that lie within `off` of the line between
/// others (a stairway of cells becomes a slope).
fn smoothed(points: &[Point], off: f64) -> Vec<Point> {
    fn keep(points: &[Point], from: usize, to: usize, off: f64, kept: &mut Vec<usize>) {
        let (a, b) = (points[from], points[to % points.len()]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let long = d[0].hypot(d[1]);
        let away = |p: Point| {
            if long < 1e-9 {
                (p[0] - a[0]).hypot(p[1] - a[1])
            } else {
                ((p[0] - a[0]) * d[1] - (p[1] - a[1]) * d[0]).abs() / long
            }
        };
        let farthest = (from + 1..to).max_by(|i, j| away(points[*i]).total_cmp(&away(points[*j])));
        if let Some(i) = farthest.filter(|i| away(points[*i]) > off) {
            keep(points, from, i, off, kept);
            kept.push(i);
            keep(points, i, to, off, kept);
        }
    }
    let half = points.len() / 2;
    let mut kept = vec![0];
    keep(points, 0, half, off, &mut kept);
    kept.push(half);
    keep(points, half, points.len(), off, &mut kept);
    kept.into_iter().map(|i| points[i]).collect()
}
