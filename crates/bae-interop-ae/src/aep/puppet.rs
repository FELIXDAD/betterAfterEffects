//! The Puppet effect (`ADBE FreePin3`): its `arap` group with the traced
//! outlines (`fpol`), and per mesh the mesh (`fpms`), its pins and, after it,
//! what the Advanced engine worked out for them (`PEdt`). BAE keeps the
//! outlines and meshes as they are (`docs/spec/ae/puppet.md` has the
//! formats), so that the layer deforms exactly as in AE and goes back
//! unchanged. A pin's Position is a share of the layer's size, the mesh's
//! vertices are shares of its longer side.

use super::*;

pub(super) const EFFECT: &str = "ADBE FreePin3";
/// Said of such a pin.
pub(super) const ON_NO_MESH: &str = "a pin on no mesh: AE ignores it";
pub(super) const GROUP: &str = "ADBE FreePin3 ARAP Group";
/// The effect's own parameters, which AE names instead of numbering them.
pub(super) const PARAMS: [(&str, i32); 3] = [
    ("ADBE FreePin3 Puppet Engine", 1),
    ("ADBE FreePin3 Auto Rotate Pins", 2),
    ("ADBE FreePin3 On Transparent", 3),
];
pub(super) const EXPANSION: &str = "param:0004";
pub(super) const DENSITY: &str = "param:0005";
pub(super) const OUTLINES: &str = "param:0006";
pub(super) const MESHES: &str = "param:0007";
/// Density and Expansion as AE has them when a file leaves them out.
pub(super) const UNSET: [f64; 2] = [10.0, 3.0];
/// The Legacy engine counts a mesh's triangles instead.
pub(super) const TRIANGLES: f64 = 350.0;
/// Triangles for each unit of Density, about.
pub(super) const BY_DENSITY: f64 = 35.0;
/// The Legacy engine's Starch pins when a file leaves their properties out.
const STARCH: [(&str, f64); 2] = [("amount", 100.0), ("extent", 25.0)];
/// Pin Type, from 1.
const KINDS: [&str; 4] = ["position", "starch", "bend", "advanced"];
/// The groups of a mesh's pins, and what BAE names them after (as
/// `puppet.add_pin` does).
const PINS: [(&str, &str, &str); 3] = [
    ("ADBE FreePin3 PosPins", "pin", "Puppet Pin"),
    ("ADBE FreePin3 HghtPins", "overlap", "Overlap"),
    ("ADBE FreePin3 StarchPins", "starch", "Starch"),
];

/// A Puppet effect without AE's `engv` 2 is from before there was a choice of
/// engines: unless it says otherwise, the Legacy one's.
pub(super) fn from_before_the_advanced_engine(spec: &mut PrimSpec) {
    spec.attrs
        .entry("param:0001".into())
        .or_insert_with(|| AttrSpec::with_value(Value::Float(1.0)));
}

/// Whether an effect's Puppet Engine is Legacy.
pub(super) fn legacy(spec: &PrimSpec) -> bool {
    let engine = spec.attrs.get("param:0001").and_then(|a| a.value.as_ref());
    engine.and_then(Value::as_f64) == Some(1.0)
}

/// Reads `group`, the effect's [`GROUP`], into its `spec`; the pins.
/// `size`: the layer's.
pub(super) fn read(
    group: &Chunk<'_>,
    spec: &mut PrimSpec,
    size: [f64; 3],
    cx: &PropContext<'_>,
    report: &mut Vec<ReportItem>,
) -> Vec<PrimTree> {
    if let Some(outlines) = group.child(b"fpol").filter(|o| o.data.len() > 4) {
        set(spec, OUTLINES, Value::Bytes(outlines.data.to_vec().into()));
    }
    let legacy = legacy(spec);
    let mut pins = Vec::new();
    let mut meshes = Vec::new();
    let mut made = None;
    let mut meshes_read = 0;
    let list = items(group)
        .into_iter()
        .find(|(mn, _)| mn == "ADBE FreePin3 Mesh Group");
    // Each mesh, then what the engine made of it.
    let mut parts = list
        .iter()
        .flat_map(|(_, list)| &list.children)
        .filter(|c| c.is_list(b"tdgp") || c.is(b"PEdt"))
        .peekable();
    while let Some(c) = parts.next() {
        let Some(mesh) = c.child(b"fpms") else {
            continue;
        };
        let solved = parts.next_if(|c| c.is(b"PEdt"));
        let number = |mn: &str, unset: f64| {
            items(c)
                .into_iter()
                .find(|(name, _)| name == mn)
                .and_then(|(_, p)| Fields(p.child(b"cdat")?.data).f64(0))
                .unwrap_or(unset)
        };
        let density = if legacy {
            number("ADBE FreePin3 Mesh Tri Count", TRIANGLES) / BY_DENSITY
        } else {
            number("ADBE FreePin3 Mesh Tri Density", UNSET[0])
        };
        made.get_or_insert([density, number("ADBE FreePin3 Mesh Expansion", UNSET[1])]);
        keep(&mut meshes, b"fpms", mesh.data);
        if let Some(solved) = solved {
            keep(&mut meshes, b"PEdt", solved.data);
        }
        let on = Places {
            legacy,
            solved: solved.and_then(|s| pin_places(s.data)),
            vertices: vertices(mesh.data, size[0].max(size[1])),
        };
        let first = pins.len();
        read_pins(c, &on, size, cx, &mut pins, report);
        // Expressions name it.
        meshes_read += 1;
        let name = trackers::given_name(c, "Mesh", &meshes_read.to_string());
        if name != "Mesh 1" {
            for pin in &mut pins[first..] {
                set(&mut pin.spec, "mesh", Value::String(name.clone()));
            }
        }
    }
    if let Some([density, expansion]) = made {
        set(spec, DENSITY, Value::Float(density));
        set(spec, EXPANSION, Value::Float(expansion));
        let made = [density, expansion].map(f64::to_be_bytes).concat();
        keep(&mut meshes, b"made", &made);
        set(spec, MESHES, Value::Bytes(meshes.into()));
    }
    pins
}

/// A chunk as [`MESHES`] keeps them, one after the other.
fn keep(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend(id);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(data);
}

/// The chunks in what [`keep`] made.
pub(super) fn kept(mut all: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    while let Some((head, rest)) = all.split_at_checked(8) {
        let size = u32::from_be_bytes(head[4..].try_into().expect("4 bytes")) as usize;
        let Some((data, after)) = rest.split_at_checked(size) else {
            break;
        };
        out.push((head[..4].try_into().expect("4 bytes"), data));
        all = after;
    }
    out
}

/// The vertices of an `fpms`, in layer pixels.
fn vertices(data: &[u8], side: f64) -> Vec<[f64; 2]> {
    let at = data
        .windows(4)
        .position(|w| w == [0xad, 0x0b, 0xeb, 0x0a])
        .map_or(data.len(), |i| i + 9);
    let f = Fields(&data[at.min(data.len())..]);
    let count = f.u32(0).unwrap_or(0) as usize;
    (0..count)
        .map_while(|i| Some([f.f64(4 + 16 * i)? * side, f.f64(12 + 16 * i)? * side]))
        .collect()
}

/// Where a mesh's pins are on it.
struct Places {
    legacy: bool,
    /// One after the other, from the solver's data.
    solved: Option<Vec<[f64; 2]>>,
    /// Or by vertex number.
    vertices: Vec<[f64; 2]>,
}

/// The pins' places in a `PEdt`, in layer pixels (after the vertices and
/// their weights).
pub(super) fn pin_places(data: &[u8]) -> Option<Vec<[f64; 2]>> {
    let f = Fields(data);
    if data.len() <= 30 || f.u8(8)? != 1 {
        return None;
    }
    let (vertices, pins) = (f.u32(13)? as usize, f.u32(21)? as usize);
    let at = 29 + 16 * vertices + 8 * vertices * pins;
    (0..pins)
        .map(|i| Some([f.f64(at + 16 * i)?, f.f64(at + 16 * i + 8)?]))
        .collect()
}

/// A `PEdt`'s vertices, in layer pixels.
pub(super) fn solved_vertices(data: &[u8]) -> Option<Vec<[f64; 2]>> {
    let f = Fields(data);
    (0..f.u32(13)? as usize)
        .map(|i| Some([f.f64(29 + 16 * i)?, f.f64(37 + 16 * i)?]))
        .collect()
}

/// The vertices of the outlines in a `fpol`, in layer pixels.
pub(super) fn outline_vertices(data: &[u8]) -> Vec<Vec<[f64; 2]>> {
    let f = Fields(data);
    let mut at = 4;
    let mut out = Vec::new();
    for _ in 0..f.u32(0).unwrap_or(0) {
        let Some(points) = f.u32(at + 18) else { break };
        at += 22;
        // Each with the two handles after it.
        let vertices: Option<Vec<_>> = (0..points as usize / 3)
            .map(|i| {
                let c = |o: usize| f.f32(at + 24 * i + o).map(f64::from);
                Some([c(0)?, c(4)?])
            })
            .collect();
        let Some(vertices) = vertices else { break };
        at += 8 * points as usize;
        if vertices.len() > 2 {
            out.push(vertices);
        }
    }
    out
}

fn read_pins(
    mesh: &Chunk<'_>,
    on: &Places,
    size: [f64; 3],
    cx: &PropContext<'_>,
    pins: &mut Vec<PrimTree>,
    report: &mut Vec<ReportItem>,
) {
    let mut placed = 0;
    for (mn, group) in items(mesh) {
        let Some((_, base, title)) = PINS.iter().find(|(name, ..)| *name == mn) else {
            continue;
        };
        for (_, atom) in items(group) {
            if !atom.is_list(b"tdgp") {
                continue;
            }
            let n = 1 + pins
                .iter()
                .filter(|p| p.name.starts_with(&format!("{base}_")))
                .count();
            let name = format!("{base}_{n}");
            let path = format!("{}/{name}", cx.path);
            let mut spec = PrimSpec::def(PrimType::PUPPET_PIN);
            let s = &mut spec;
            let own = trackers::given_name(atom, title, &n.to_string());
            set(s, "name", Value::String(own));
            let mut vertex = None;
            let mut kind = match *base {
                "pin" => KINDS[0],
                other => other,
            };
            // What AE leaves out is at its default.
            let unset: &[(&str, f64)] = match *base {
                "overlap" => &[("in_front", 50.0), ("extent", 25.0)],
                "starch" => &STARCH,
                _ => &[],
            };
            for (key, v) in unset {
                set(s, key, Value::Float(*v));
            }
            // From where it was placed to its vertex, in the Legacy engine.
            let mut offset = [0.0; 2];
            for (mn, c) in items(atom) {
                let Some(what) = mn.rsplit(' ').next().filter(|_| c.is_list(b"tdbs")) else {
                    continue;
                };
                let still = || Fields(c.child(b"cdat")?.data).f64(0);
                let (key, units, ty) = match what {
                    // None: on no mesh.
                    "Index" => {
                        vertex = still().filter(|i| (0.0..1e6).contains(i));
                        continue;
                    }
                    "Offset" => {
                        let c = c.child(b"cdat").map(|c| Fields(c.data));
                        let c = c.and_then(|c| Some([c.f64(0)?, c.f64(8)?]));
                        offset = c.unwrap_or(offset).map(|c| c * size[0].max(size[1]));
                        continue;
                    }
                    "Type" => {
                        let index = (still().unwrap_or(1.0) as usize).wrapping_sub(1);
                        kind = KINDS.get(index).copied().unwrap_or(kind);
                        // To the Legacy engine it is a pin like the others.
                        if on.legacy && kind == "starch" {
                            kind = KINDS[0];
                        }
                        continue;
                    }
                    "Position" => ("position", size, PARAM_POINT),
                    "Scale" => ("scale", [1.0; 3], 0),
                    "Rotation" => ("rotation", [1.0; 3], 0),
                    "Amount" => ("amount", [1.0; 3], 0),
                    "Extent" => ("extent", [1.0; 3], 0),
                    "InFront" => ("in_front", [1.0; 3], 0),
                    _ => continue,
                };
                let a = raw_prop(c).into_attr(&mn, units, cx.clock, cx.layer, report, &path);
                if let Some(a) = a {
                    s.attrs.insert(key.to_owned().into(), reshape(a, ty));
                }
            }
            set(s, "pin_type", Value::Enum(kind.into()));
            let first = s.attrs.get("position").and_then(|a| {
                let key = || a.keyframes.values().next().map(|k| k.value.clone());
                a.value.clone().or_else(key)
            });
            let place = vertex.and_then(|vertex| {
                placed += 1;
                match &on.solved {
                    Some(places) => places.get(placed - 1),
                    None => on.vertices.get(vertex as usize),
                }
            });
            let rest = match (place, first) {
                (Some(v), _) if on.legacy => Value::Vec2([v[0] - offset[0], v[1] - offset[1]]),
                (Some(v), _) => Value::Vec2(*v),
                // AE does not use a pin that is on no mesh (made by a script).
                (None, _) if *base == "pin" => {
                    unsupported(report, &path, Some(&mn), ON_NO_MESH);
                    continue;
                }
                (None, Some(first)) => first,
                (None, None) => continue,
            };
            set(s, "rest", rest);
            pins.push(PrimTree {
                name,
                spec,
                children: Vec::new(),
            });
        }
    }
}
