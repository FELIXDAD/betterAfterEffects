//! What moves inside a model file: its nodes, the bones that pull its
//! meshes, its shape keys, and the clips that animate them. The readers of
//! glTF and FBX fill the same [`Motion`]; [`Motion::pose`] is what a frame
//! needs of it, and the graphics card bends the meshes (`exec/pose.rs`).

use std::hash::{Hash, Hasher};

use glam::{Mat3, Mat4, Quat, Vec3};

use super::Part;

/// The deepest hierarchy read (a file whose nodes go in circles ends here).
pub(super) const MAX_DEPTH: usize = 256;

/// The moving side of a model.
#[derive(Debug, Default)]
pub struct Motion {
    /// Parents come before their children.
    pub nodes: Vec<Node>,
    /// Shape key weights where no clip sets them.
    pub weights: Vec<f32>,
    pub clips: Vec<Clip>,
    /// One per part of the model, in the same order.
    pub bodies: Vec<Body>,
    /// File space → the model's space ([`super::Model::normalize`]).
    pub to_model: Mat4,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub parent: Option<usize>,
    pub rest: Place,
}

/// Where a node stands in its parent.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    /// A node given as a matrix: it stands in for the three when no clip
    /// moves the node.
    pub matrix: Option<Mat4>,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            matrix: None,
        }
    }
}

impl Place {
    pub fn matrix(&self) -> Mat4 {
        self.matrix.unwrap_or_else(|| {
            Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
        })
    }
}

/// An animation of the file.
#[derive(Debug, Default)]
pub struct Clip {
    pub name: String,
    /// How long it plays.
    pub seconds: f32,
    pub tracks: Vec<Track>,
}

#[derive(Debug)]
pub struct Track {
    pub target: Target,
    /// Rising.
    pub times: Vec<f32>,
    /// [`Target::width`] numbers per key; three times as many for
    /// [`Ease::Cubic`] (the tangent in, the value, the tangent out).
    pub values: Vec<f32>,
    pub ease: Ease,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Translation(usize),
    Rotation(usize),
    Scale(usize),
    /// `count` shape weights from `first` on.
    Weights {
        first: usize,
        count: usize,
    },
}

impl Target {
    pub fn width(self) -> usize {
        match self {
            Target::Translation(_) | Target::Scale(_) => 3,
            Target::Rotation(_) => 4,
            Target::Weights { count, .. } => count,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    Hold,
    Linear,
    Cubic,
}

/// A mesh as the file has it, and what places it.
#[derive(Debug, Default)]
pub struct Body {
    /// In its own space, before any node.
    pub mesh: Part,
    /// Where it stands when no clip plays: its own node, as in AE (bones and
    /// shape keys do nothing then, measured in AE 26.2.1 with FBX and glTF).
    pub own: Joint,
    pub joints: Vec<Joint>,
    /// Where each vertex's `pulls` begin, and their end (one more than there
    /// are vertices). Empty: every vertex goes with the first joint.
    pub first: Vec<u32>,
    pub pulls: Vec<Pull>,
    pub shapes: Vec<Shape>,
    /// Per joint: the box of the vertices it pulls, their shape keys at any
    /// weight up to 1 included.
    pub boxes: Vec<[Vec3; 2]>,
}

/// A node that pulls vertices.
#[derive(Clone, Copy, Debug, Default)]
pub struct Joint {
    pub node: usize,
    /// The mesh's space → the node's space, at rest.
    pub bind: Mat4,
}

#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Pull {
    pub joint: u32,
    pub weight: f32,
}

/// A shape key: how far it moves some of the vertices at full weight.
#[derive(Debug, Default)]
pub struct Shape {
    /// In [`Motion::weights`].
    pub weight: usize,
    /// The weight at which it begins, is full, and is gone again (keys in
    /// between of an FBX channel; `[0, 1, ∞]` otherwise).
    pub ramp: [f32; 3],
    /// Each vertex once.
    pub vertices: Vec<u32>,
    pub positions: Vec<[f32; 3]>,
    /// Empty: the normals stay.
    pub normals: Vec<[f32; 3]>,
}

impl Shape {
    /// How much of it shows when its channel stands at `weight`.
    pub fn amount(&self, weight: f32) -> f32 {
        let [from, full, to] = self.ramp;
        if weight <= full || to.is_infinite() {
            let amount = (weight - from) / (full - from);
            // Only a channel's first key goes below nothing.
            if from == 0.0 { amount } else { amount.max(0.0) }
        } else {
            ((to - weight) / (to - full)).max(0.0)
        }
    }
}

/// A moment of the model: where every joint is and how much of every shape
/// key shows.
#[derive(Debug, PartialEq)]
pub struct Pose {
    pub bodies: Vec<BodyPose>,
    /// A box around it (the model's space; it can be larger than the model).
    pub bounds: [[f32; 3]; 2],
    /// Of its numbers: the same moment has the same.
    pub key: u64,
}

#[derive(Debug, PartialEq)]
pub struct BodyPose {
    /// The mesh's space → the model's space, per joint.
    pub joints: Vec<Mat4>,
    /// Per shape key.
    pub shapes: Vec<f32>,
}

impl Motion {
    /// Adds a clip that moves something, under a name of its own.
    pub(super) fn add_clip(&mut self, mut clip: Clip) {
        let (nodes, weights) = (self.nodes.len(), self.weights.len());
        clip.tracks.retain(|t| t.fits(nodes, weights));
        if clip.tracks.is_empty() {
            return;
        }
        if clip.name.is_empty() {
            clip.name = format!("Animation {}", self.clips.len() + 1);
        }
        clip.name = own_name(clip.name, |n| self.clip(n).is_some());
        self.clips.push(clip);
    }

    /// The clip called `name`.
    pub fn clip(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|c| c.name == name)
    }

    /// The clip a layer has chosen ([`bae_model::asset::model_clip`]).
    pub fn chosen(&self, clip: &str) -> Option<usize> {
        let clips = self.clips.iter();
        let clips: Vec<_> = clips.map(|c| (c.name.clone(), 0.0)).collect();
        bae_model::asset::model_clip(&clips, clip)
    }

    /// Where every node is (file space) and every channel's weight.
    pub(super) fn stand(&self, clip: Option<&Clip>, seconds: f32) -> (Vec<Mat4>, Vec<f32>) {
        let mut weights = self.weights.clone();
        let mut places: Vec<Place> = self.nodes.iter().map(|n| n.rest).collect();
        for track in clip.iter().flat_map(|c| &c.tracks) {
            track.set(seconds, &mut places, &mut weights);
        }
        let mut world: Vec<Mat4> = Vec::with_capacity(places.len());
        for (node, place) in self.nodes.iter().zip(&places) {
            let here = place.matrix();
            world.push(match node.parent {
                Some(p) if p < world.len() => world[p] * here,
                _ => here,
            });
        }
        (world, weights)
    }

    /// The model at `seconds` of a clip, or as the file left it.
    pub fn pose(&self, clip: Option<usize>, seconds: f32) -> Pose {
        let clip = clip.and_then(|c| self.clips.get(c));
        let (world, weights) = self.stand(clip, seconds);
        let mut lo = Vec3::MAX;
        let mut hi = Vec3::MIN;
        let bodies = self
            .bodies
            .iter()
            .map(|body| {
                let joints: Vec<Mat4> = body
                    .joints
                    .iter()
                    .map(|j| self.to_model * world[j.node] * j.bind)
                    .collect();
                let shapes: Vec<f32> = body
                    .shapes
                    .iter()
                    .map(|s| s.amount(weights[s.weight]))
                    .collect();
                // A weight past 1 pushes further than the boxes know.
                let most = shapes.iter().fold(1.0f32, |m, w| m.max(w.abs()));
                for (matrix, [a, b]) in joints.iter().zip(&body.boxes) {
                    if a.x > b.x {
                        continue;
                    }
                    let more = (*b - *a) * (most - 1.0);
                    let (a, b) = (*a - more, *b + more);
                    for k in 0..8 {
                        let corner = Vec3::new(
                            if k & 1 == 0 { a.x } else { b.x },
                            if k & 2 == 0 { a.y } else { b.y },
                            if k & 4 == 0 { a.z } else { b.z },
                        );
                        let p = matrix.transform_point3(corner);
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                }
                BodyPose { joints, shapes }
            })
            .collect();
        let bounds = if lo.x <= hi.x {
            [lo.to_array(), hi.to_array()]
        } else {
            [[0.0; 3]; 2]
        };
        let bodies: Vec<BodyPose> = bodies;
        let mut key = rustc_hash::FxHasher::default();
        for body in &bodies {
            for joint in &body.joints {
                joint.to_cols_array().map(f32::to_bits).hash(&mut key);
            }
            for shape in &body.shapes {
                shape.to_bits().hash(&mut key);
            }
        }
        Pose {
            bodies,
            bounds,
            key: key.finish(),
        }
    }

    /// Whether anything can move: a file whose meshes only stand somewhere is
    /// drawn from its parts alone.
    pub(super) fn moves(&self) -> bool {
        !self.clips.is_empty()
    }

    /// Memory it takes.
    pub(super) fn byte_size(&self) -> usize {
        let clips: usize = self
            .clips
            .iter()
            .flat_map(|c| &c.tracks)
            .map(|t| size_of_val(&t.times[..]) + size_of_val(&t.values[..]))
            .sum();
        let bodies: usize = self
            .bodies
            .iter()
            .map(|b| {
                let shapes: usize = b
                    .shapes
                    .iter()
                    .map(|s| {
                        size_of_val(&s.vertices[..])
                            + size_of_val(&s.positions[..])
                            + size_of_val(&s.normals[..])
                    })
                    .sum();
                b.mesh.byte_size() + size_of_val(&b.first[..]) + size_of_val(&b.pulls[..]) + shapes
            })
            .sum();
        clips + bodies
    }

    /// The parts when no clip plays. Fills in what the poses need.
    pub(super) fn rest(&mut self) -> Vec<Part> {
        let (world, _) = self.stand(None, 0.0);
        self.bodies
            .iter_mut()
            .map(|body| {
                let node = world.get(body.own.node).copied();
                let own = node.unwrap_or(Mat4::IDENTITY) * body.own.bind;
                // Seen from behind: the corners run the other way round.
                if own.determinant() < 0.0 {
                    for t in body.mesh.indices.as_chunks_mut::<3>().0 {
                        t.swap(1, 2);
                    }
                    for t in &mut body.mesh.tangents {
                        t[3] = -t[3];
                    }
                }
                body.measure();
                body.placed(&own)
            })
            .collect()
    }
}

/// `name`, numbered where it is taken.
pub(super) fn own_name(name: String, taken: impl Fn(&str) -> bool) -> String {
    let mut out = name.clone();
    let mut again = 2;
    while taken(&out) {
        out = format!("{name} ({again})");
        again += 1;
    }
    out
}

/// What turns the normals of a mesh moved by `joint`.
pub(crate) fn turn(joint: &Mat4) -> Mat3 {
    let linear = Mat3::from_mat4(*joint);
    let turn = linear.inverse().transpose();
    // Flattened in a direction: the best there is.
    if turn.is_finite() { turn } else { linear }
}

impl Track {
    /// Puts the track's value at `seconds` where it belongs.
    fn set(&self, seconds: f32, places: &mut [Place], weights: &mut [f32]) {
        let width = self.target.width();
        let (Some(first), Some(last)) = (self.times.first(), self.times.last()) else {
            return;
        };
        let after = self.times.partition_point(|&t| t <= seconds);
        let mut out = [0.0f32; 4];
        // Key `k`'s value `v`, or for eased keys its tangents (0 in, 2 out).
        let at = |k: usize, which: usize, v: usize| match self.ease {
            Ease::Cubic => self.values[(3 * k + which) * width + v],
            _ => self.values[k * width + v],
        };
        let value = |v: usize| -> f32 {
            if seconds <= *first {
                return at(0, 1, v);
            }
            if seconds >= *last {
                return at(self.times.len() - 1, 1, v);
            }
            let (a, b) = (after - 1, after);
            let long = (self.times[b] - self.times[a]).max(f32::MIN_POSITIVE);
            let t = (seconds - self.times[a]) / long;
            match self.ease {
                Ease::Hold => at(a, 1, v),
                Ease::Linear => at(a, 1, v) + (at(b, 1, v) - at(a, 1, v)) * t,
                Ease::Cubic => {
                    let (t2, t3) = (t * t, t * t * t);
                    (2.0 * t3 - 3.0 * t2 + 1.0) * at(a, 1, v)
                        + (t3 - 2.0 * t2 + t) * long * at(a, 2, v)
                        + (3.0 * t2 - 2.0 * t3) * at(b, 1, v)
                        + (t3 - t2) * long * at(b, 0, v)
                }
            }
        };
        match self.target {
            Target::Weights { first, .. } => {
                for v in 0..width {
                    weights[first + v] = value(v);
                }
            }
            Target::Translation(node) | Target::Scale(node) => {
                for (v, o) in out.iter_mut().enumerate().take(3) {
                    *o = value(v);
                }
                let place = &mut places[node];
                place.matrix = None;
                let v = Vec3::new(out[0], out[1], out[2]);
                match self.target {
                    Target::Scale(_) => place.scale = v,
                    _ => place.translation = v,
                }
            }
            Target::Rotation(node) => {
                let quat = |k: usize| Quat::from_array([0, 1, 2, 3].map(|v| at(k, 1, v)));
                let turned = if self.ease == Ease::Linear && seconds > *first && seconds < *last {
                    let (a, b) = (after - 1, after);
                    let long = (self.times[b] - self.times[a]).max(f32::MIN_POSITIVE);
                    // The short way round.
                    let (from, to) = (quat(a).normalize(), quat(b).normalize());
                    from.slerp(to, (seconds - self.times[a]) / long)
                } else {
                    Quat::from_array([0, 1, 2, 3].map(value))
                };
                let place = &mut places[node];
                place.matrix = None;
                place.rotation = if turned.length_squared() > 1e-12 {
                    turned.normalize()
                } else {
                    Quat::IDENTITY
                };
            }
        }
    }

    /// Whether its numbers can be used: as many as its keys ask for, and
    /// every target there is.
    pub(super) fn fits(&self, nodes: usize, weights: usize) -> bool {
        let per_key = self.target.width() * if self.ease == Ease::Cubic { 3 } else { 1 };
        let there = match self.target {
            Target::Translation(n) | Target::Rotation(n) | Target::Scale(n) => n < nodes,
            Target::Weights { first, count } => {
                count > 0 && first.checked_add(count).is_some_and(|end| end <= weights)
            }
        };
        there
            && !self.times.is_empty()
            && self.times.is_sorted()
            && self.times.iter().chain(&self.values).all(|v| v.is_finite())
            && self.times.len().checked_mul(per_key) == Some(self.values.len())
    }
}

impl Body {
    /// A mesh that goes with one node.
    pub(super) fn on(mesh: Part, node: usize, bind: Mat4) -> Self {
        let own = Joint { node, bind };
        Self {
            mesh,
            own,
            joints: vec![own],
            ..Self::default()
        }
    }

    /// Gives every triangle corners of its own, and one normal.
    pub(super) fn flatten(&mut self) {
        let from = std::mem::take(&mut self.mesh.indices);
        fn pick<T: Copy>(list: &mut Vec<T>, from: &[u32]) {
            if !list.is_empty() {
                *list = from.iter().map(|&v| list[v as usize]).collect();
            }
        }
        // The new vertices of each old one.
        let mut made = vec![Vec::new(); self.mesh.positions.len()];
        for (new, &old) in from.iter().enumerate() {
            made[old as usize].push(new as u32);
        }
        for shape in &mut self.shapes {
            let old = std::mem::take(&mut shape.vertices);
            let mut places = Vec::new();
            for (k, v) in old.iter().enumerate() {
                for &new in &made[*v as usize] {
                    shape.vertices.push(new);
                    places.push(k as u32);
                }
            }
            pick(&mut shape.positions, &places);
            pick(&mut shape.normals, &places);
        }
        if !self.first.is_empty() {
            let (mut first, mut pulls) = (vec![0], Vec::new());
            for &v in &from {
                pulls.extend_from_slice(self.pulls_of(v as usize));
                first.push(pulls.len() as u32);
            }
            (self.first, self.pulls) = (first, pulls);
        }
        let mesh = &mut self.mesh;
        pick(&mut mesh.positions, &from);
        pick(&mut mesh.uvs, &from);
        pick(&mut mesh.uvs1, &from);
        pick(&mut mesh.colors, &from);
        pick(&mut mesh.tangents, &from);
        for corners in mesh.positions.as_chunks::<3>().0 {
            let [a, b, c] = corners.map(Vec3::from);
            let normal = (b - a).cross(c - a).normalize_or_zero().to_array();
            mesh.normals.extend([normal; 3]);
        }
        mesh.indices = (0..from.len() as u32 / 3 * 3).collect();
    }

    fn pulls_of(&self, vertex: usize) -> &[Pull] {
        const ONE: [Pull; 1] = [Pull {
            joint: 0,
            weight: 1.0,
        }];
        match (self.first.get(vertex), self.first.get(vertex + 1)) {
            (Some(&a), Some(&b)) => &self.pulls[a as usize..b as usize],
            _ => &ONE,
        }
    }

    /// Fills [`Self::boxes`].
    fn measure(&mut self) {
        let count = self.mesh.positions.len();
        let mut low: Vec<Vec3> = self.mesh.positions.iter().map(|p| Vec3::from(*p)).collect();
        let mut high = low.clone();
        for shape in &self.shapes {
            for (&v, d) in shape.vertices.iter().zip(&shape.positions) {
                let d = Vec3::from(*d);
                low[v as usize] += d.min(Vec3::ZERO);
                high[v as usize] += d.max(Vec3::ZERO);
            }
        }
        self.boxes = vec![[Vec3::MAX, Vec3::MIN]; self.joints.len()];
        for v in 0..count {
            let own = self.first.get(v).zip(self.first.get(v + 1));
            let range = own.map_or(0..0, |(&a, &b)| a as usize..b as usize);
            let joints = self.pulls[range].iter().filter(|p| p.weight != 0.0);
            let mut grow = |joint: usize| {
                if let Some([a, b]) = self.boxes.get_mut(joint) {
                    *a = a.min(low[v]);
                    *b = b.max(high[v]);
                }
            };
            if own.is_none() {
                grow(0);
            }
            for pull in joints {
                grow(pull.joint as usize);
            }
        }
    }

    /// The mesh as a whole moved by `own`.
    fn placed(&self, own: &Mat4) -> Part {
        let still = Self {
            mesh: self.mesh.clone(),
            joints: vec![self.own],
            ..Self::default()
        };
        still.bent(&[*own], &[])
    }

    /// The mesh bent by its joints (what the graphics card does in
    /// `gpu/pose.wgsl`).
    pub fn bent(&self, joints: &[Mat4], shapes: &[f32]) -> Part {
        let mesh = &self.mesh;
        let mut positions = mesh.positions.clone();
        let mut normals = mesh.normals.clone();
        for (shape, &amount) in self.shapes.iter().zip(shapes) {
            if amount == 0.0 {
                continue;
            }
            let add = |to: &mut [f32; 3], d: &[f32; 3]| {
                for k in 0..3 {
                    to[k] += d[k] * amount;
                }
            };
            for (&v, d) in shape.vertices.iter().zip(&shape.positions) {
                add(&mut positions[v as usize], d);
            }
            if normals.len() == positions.len() {
                for (&v, d) in shape.vertices.iter().zip(&shape.normals) {
                    add(&mut normals[v as usize], d);
                }
            }
        }
        let turns: Vec<Mat3> = joints.iter().map(turn).collect();
        let mut tangents = mesh.tangents.clone();
        for (v, p) in positions.iter_mut().enumerate() {
            let pulls = self.pulls_of(v);
            let from = Vec3::from(*p);
            let along = |m: &dyn Fn(usize) -> Vec3| {
                pulls
                    .iter()
                    .map(|p| m(p.joint as usize) * p.weight)
                    .sum::<Vec3>()
            };
            *p = match pulls {
                [one] if one.weight == 1.0 => joints[one.joint as usize].transform_point3(from),
                _ => along(&|j| joints[j].transform_point3(from)),
            }
            .to_array();
            if let Some(n) = normals.get_mut(v) {
                let from = Vec3::from(*n);
                *n = along(&|j| turns[j] * from).normalize_or_zero().to_array();
            }
            if let Some(t) = tangents.get_mut(v) {
                let from = Vec3::new(t[0], t[1], t[2]);
                let to = along(&|j| joints[j].transform_vector3(from)).normalize_or_zero();
                *t = [to.x, to.y, to.z, t[3]];
            }
        }
        Part {
            positions,
            normals,
            uvs: mesh.uvs.clone(),
            uvs1: mesh.uvs1.clone(),
            tangents,
            colors: mesh.colors.clone(),
            indices: mesh.indices.clone(),
            material: mesh.material,
        }
    }
}
