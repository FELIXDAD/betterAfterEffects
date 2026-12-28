//! The Puppet effect's deformation, as After Effects 26.2.1's Advanced engine
//! does it (`docs/spec/ae/puppet.md`; drawings of it agree to a thousandth of
//! a pixel): the mesh follows its pins by weights that stay the same while
//! they move ([`Rig`]), and what the pins leave open, their own rotation and
//! stretch, is found so that the mesh keeps its shape as well as it can.
//! These are published methods: bounded biharmonic weights (Jacobson et al.
//! 2011) and fast automatic skinning transformations (Jacobson et al. 2012).
//! Its Legacy engine is the one of Igarashi et al. 2005 ([`Rig::legacy`]).

mod ae;
mod envelope;
mod legacy;
mod mesh;
mod rig;
mod shape;
mod weights;

pub use ae::{MADE, legacy_mesh_of_ae, legacy_meshes_of_ae, made_for, outlines_of_ae, rig_of_ae};
pub use rig::Rig;
pub use shape::{Mask, TRACE_CELLS, grid, mesh_of, reach, traced};

use std::collections::HashMap;

use bae_model::{PrimType, Value};
use glam::DVec2;

use crate::EvaluatedPrim;

/// AE's pin kinds (the Pin Type popup, plus Overlap pins).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PinKind {
    /// Holds its point at its Position.
    #[default]
    Position,
    /// The Advanced engine moves it like a Position pin; in the Legacy one it
    /// stiffens the mesh around it (Amount, Extent).
    Starch,
    /// Rotates and scales the mesh around it; the other pins place it.
    Bend,
    /// Position, rotation and scale.
    Advanced,
    /// Draws the mesh around it in front of the rest or behind it (In Front,
    /// Extent).
    Overlap,
}

impl PinKind {
    pub fn token(self) -> &'static str {
        match self {
            PinKind::Position => "position",
            PinKind::Starch => "starch",
            PinKind::Bend => "bend",
            PinKind::Advanced => "advanced",
            PinKind::Overlap => "overlap",
        }
    }

    pub fn parse(token: &str) -> PinKind {
        match token {
            "starch" => PinKind::Starch,
            "bend" => PinKind::Bend,
            "advanced" => PinKind::Advanced,
            "overlap" => PinKind::Overlap,
            _ => PinKind::Position,
        }
    }

    /// Whether the mesh follows the pin.
    pub fn deforms(self) -> bool {
        self != PinKind::Overlap
    }

    /// Whether the pin holds its point where its Position says.
    pub fn holds(self) -> bool {
        matches!(
            self,
            PinKind::Position | PinKind::Starch | PinKind::Advanced
        )
    }

    /// Whether its Rotation and Scale count.
    pub fn turns(self) -> bool {
        matches!(self, PinKind::Bend | PinKind::Advanced)
    }
}

/// One pin at the frame (layer pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub kind: PinKind,
    /// Where it was placed on the undeformed mesh.
    pub rest: DVec2,
    /// Where it pulls that point.
    pub position: DVec2,
    /// Percent.
    pub scale: f64,
    /// Degrees.
    pub rotation: f64,
    pub amount: f64,
    pub extent: f64,
    pub in_front: f64,
}

impl Pin {
    /// Whether it is an Overlap pin that brings some of the mesh before or
    /// behind the rest.
    pub fn lifts(&self) -> bool {
        !self.kind.deforms() && self.in_front != 0.0
    }
}

/// A triangle mesh over a layer (layer pixels).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    /// Vertices where they rest.
    pub rest: Vec<DVec2>,
    /// Triangles as vertex indices.
    pub tris: Vec<[u32; 3]>,
}

impl Mesh {
    /// The vertex closest to `p`, of those in triangles.
    pub fn nearest(&self, p: DVec2) -> Option<usize> {
        let far = |v: &usize| self.rest[*v].distance_squared(p);
        let used = self.tris.iter().flatten().map(|v| *v as usize);
        used.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The triangles with a corner closer than `extent` to `p`, along the
    /// edges: what an Overlap or a Starch pin there reaches.
    pub fn reached(&self, p: DVec2, extent: f64) -> Vec<usize> {
        let away = along_edges(self, p);
        let near = |t: &[u32; 3]| t.iter().any(|v| away[*v as usize] < extent);
        (0..self.tris.len())
            .filter(|t| near(&self.tris[*t]))
            .collect()
    }

    /// The edges only one triangle has.
    pub fn outline(&self) -> Vec<[u32; 2]> {
        let mut uses: HashMap<[u32; 2], usize> = HashMap::new();
        let edges = |t: &[u32; 3]| [0, 1, 2].map(|k| [t[k], t[(k + 1) % 3]]);
        for [a, b] in self.tris.iter().flat_map(edges) {
            *uses.entry([a.min(b), a.max(b)]).or_default() += 1;
        }
        let once = uses.into_iter().filter(|(_, n)| *n == 1);
        once.map(|(e, _)| e).collect()
    }

    /// Its parts that hang together, each with the pins `on` it (whatever
    /// numbers they have, and the vertex each is on), in the order of the
    /// first pins: those without come first.
    pub fn pieces(&self, on: &[(usize, usize)]) -> Vec<(Mesh, Vec<(usize, usize)>)> {
        let mut root: Vec<usize> = (0..self.rest.len()).collect();
        fn find(root: &mut [usize], mut v: usize) -> usize {
            while root[v] != v {
                root[v] = root[root[v]];
                v = root[v];
            }
            v
        }
        for t in &self.tris {
            for v in &t[1..] {
                let (a, b) = (find(&mut root, t[0] as usize), find(&mut root, *v as usize));
                root[a.max(b)] = a.min(b);
            }
        }
        let of: Vec<usize> = (0..root.len()).map(|v| find(&mut root, v)).collect();
        let mut parts = of.clone();
        parts.sort_unstable();
        parts.dedup();
        let mut place = vec![0; of.len()];
        let split = |part: usize| {
            let vertices: Vec<usize> = (0..of.len()).filter(|v| of[*v] == part).collect();
            for (i, v) in vertices.iter().enumerate() {
                place[*v] = i;
            }
            let own = Mesh {
                rest: vertices.iter().map(|v| self.rest[*v]).collect(),
                tris: self
                    .tris
                    .iter()
                    .filter(|t| of[t[0] as usize] == part)
                    .map(|t| t.map(|v| place[v as usize] as u32))
                    .collect(),
            };
            let pins: Vec<(usize, usize)> = on
                .iter()
                .filter(|(_, v)| of[*v] == part)
                .map(|(i, v)| (*i, place[*v]))
                .collect();
            (own, pins)
        };
        let mut parts: Vec<_> = parts.into_iter().map(split).collect();
        parts.sort_by_key(|(_, pins)| pins.iter().map(|(i, _)| i + 1).min());
        parts
    }
}

/// Twice the area of a triangle, by its turn.
fn cross(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    (b - a).perp_dot(c - a)
}

/// How often the solver goes round for Mesh Rotation Refinement `value`
/// (AE's 20, the most and the default, until nothing moves any more).
pub fn rounds(value: f64) -> usize {
    const ROUNDS: [usize; 20] = [
        1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 13, 14, 17, 21, 26, 36, 54, 87, 150, 500,
    ];
    ROUNDS[(value.floor().clamp(1.0, 20.0) as usize) - 1]
}

/// Which point of the layer shows at `p` when the vertices are at `to`: of the
/// triangles there, the topmost one's in the `order` they are drawn in.
/// `None` off the mesh.
pub fn point_at(mesh: &Mesh, to: &[DVec2], order: &[u32], p: DVec2) -> Option<DVec2> {
    order.iter().rev().find_map(|t| {
        let t = mesh.tris[*t as usize];
        let [a, b, c] = t.map(|v| to[v as usize]);
        let area = cross(a, b, c);
        let shares = [cross(p, b, c), cross(a, p, c), cross(a, b, p)].map(|s| s / area);
        // Turned flat it shows nothing.
        shares.iter().all(|s| *s >= 0.0).then(|| {
            let corners = t.iter().zip(shares);
            corners.map(|(v, s)| mesh.rest[*v as usize] * s).sum()
        })
    })
}

/// How far each vertex is from `p` along the mesh's edges, by way of the
/// corners of the triangle `p` is in; infinite where no edges lead.
fn along_edges(mesh: &Mesh, p: DVec2) -> Vec<f64> {
    let mut away = vec![f64::INFINITY; mesh.rest.len()];
    let within = mesh.tris.iter().find(|t| {
        let c = t.map(|v| mesh.rest[v as usize]);
        let turns = [
            cross(c[0], c[1], p),
            cross(c[1], c[2], p),
            cross(c[2], c[0], p),
        ];
        turns.iter().all(|t| *t >= 0.0) || turns.iter().all(|t| *t <= 0.0)
    });
    for v in within.into_iter().flatten() {
        away[*v as usize] = mesh.rest[*v as usize].distance(p);
    }
    // Meshes are small and a few rounds reach everywhere.
    loop {
        let mut closer = false;
        for t in &mesh.tris {
            for k in 0..3 {
                let [a, b] = [t[k], t[(k + 1) % 3]].map(|v| v as usize);
                let edge = mesh.rest[a].distance(mesh.rest[b]);
                for (from, to) in [(a, b), (b, a)] {
                    if away[from] + edge < away[to] {
                        away[to] = away[from] + edge;
                        closer = true;
                    }
                }
            }
        }
        if !closer {
            return away;
        }
    }
}

/// The pins under a Puppet effect, in prim order. One a script made holds nothing until it is
/// placed on the mesh, as in AE: it has no `rest`.
pub fn pins(children: &[EvaluatedPrim]) -> Vec<Pin> {
    let vec2 = |p: &EvaluatedPrim, attr: &str| match p.get(attr) {
        Some(Value::Vec2(v)) => DVec2::from_array(*v),
        Some(Value::Vec3(v)) => DVec2::new(v[0], v[1]),
        _ => DVec2::ZERO,
    };
    children
        .iter()
        .filter(|c| c.prim_type.as_ref() == Some(&PrimType::PUPPET_PIN))
        .filter_map(|c| {
            let kind = match c.get("pin_type") {
                Some(Value::Enum(s) | Value::String(s)) => PinKind::parse(s),
                _ => PinKind::Position,
            };
            (c.get("rest").is_some() || !kind.deforms()).then(|| Pin {
                kind,
                rest: vec2(c, "rest"),
                position: vec2(c, "position"),
                scale: c.f64("scale").unwrap_or(100.0),
                rotation: c.f64("rotation").unwrap_or(0.0),
                amount: c.f64("amount").unwrap_or(0.3),
                extent: c.f64("extent").unwrap_or(15.0),
                in_front: c.f64("in_front").unwrap_or(0.0),
            })
        })
        .collect()
}
