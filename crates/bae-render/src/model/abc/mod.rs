//! Alembic (`.abc`, written with Ogawa): meshes whose every vertex stands in
//! the file for every sample. Read are transforms, polygon meshes, subdivision
//! surfaces (their cage, as a mesh), face sets and visibility. When a file is
//! opened only its structure and its first sample are read; a frame reads the
//! two samples around its time ([`Film::frame`]).
//!
//! One unit of the file is one of the model, y up, as other programs take it;
//! an Alembic file does not say what its unit is.

mod ogawa;

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};

use glam::{DMat4, DQuat, DVec3, Mat4, Vec3};
use rustc_hash::FxHasher;

use super::{LeftOut, Material, Model, Part};
pub use ogawa::OLD;
use ogawa::{Archive, Kind, Object, Property, Stream, about};

type Result<T> = std::result::Result<T, String>;

/// The most bytes one sample of a mesh may have.
const MOST_SAMPLE: u64 = 4 << 30;

/// What the values of a parameter belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    /// One for the mesh, or one per face.
    Constant,
    Face,
    /// One per point.
    Point,
    /// One per corner of a face.
    Corner,
}

struct Parameter {
    values: Stream,
    indices: Option<Stream>,
    scope: Scope,
    wide: usize,
}

/// A transform of the hierarchy.
struct Place {
    parent: Option<usize>,
    /// Kind of each operation, the first the outermost.
    ops: Vec<u8>,
    values: Option<Stream>,
    inherits: bool,
    visible: Option<Stream>,
}

struct Mesh {
    place: usize,
    visible: Option<Stream>,
    points: Stream,
    indices: Stream,
    counts: Stream,
    normals: Option<Parameter>,
    uvs: Option<Parameter>,
    colors: Option<Parameter>,
    /// Faces by the name of their set.
    sets: Vec<(String, Vec<u32>)>,
}

/// The samples of a file in time.
pub struct Film {
    archive: Archive,
    places: Vec<Place>,
    meshes: Vec<Mesh>,
    /// From the first sample to the last, in seconds.
    begins: f64,
    ends: f64,
    /// A mesh's vertices or faces are not the same in every sample.
    changes: bool,
    /// One per part of the model.
    pub cuts: Vec<Cut>,
    /// One per mesh, where it has no normals.
    pub rounds: Vec<Option<Round>>,
    materials: Vec<Material>,
    /// File space → the model's space ([`Model::normalize`]).
    pub(super) to_model: Mat4,
    kept: Mutex<Kept>,
    made: Condvar,
    /// What was read last, by its place in the file and the part it is for.
    samples: Mutex<Vec<(SampleKey, Arc<Sample>)>>,
}

impl std::fmt::Debug for Film {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Film({} meshes, {} s)",
            self.meshes.len(),
            self.seconds()
        )
    }
}

/// The frames made and being made.
#[derive(Default)]
struct Kept {
    frames: Vec<Made>,
    /// Those wanted next, and how many threads make them.
    ahead: VecDeque<(u64, f64)>,
    threads: usize,
    /// The time asked for last and the way from the one before.
    last: Option<f64>,
    step: f64,
    clock: u64,
}

struct Made {
    key: u64,
    /// `None`: being made.
    done: Option<Result<Showing>>,
    used: u64,
}

/// What stands in the file at a moment.
#[derive(Clone, Debug)]
pub enum Showing {
    /// The model's parts, their vertices elsewhere.
    Frame(Arc<Frame>),
    /// Other faces: a model of its own.
    Model(Arc<Model>),
}

/// What a file's samples are called where a layer chooses its animation.
pub const CLIP: &str = "Alembic";

/// Frames read before they are asked for, the threads that do it, and those
/// kept at most.
const AHEAD: usize = 6;
const THREADS: usize = 2;
const KEEP: usize = 12;
/// Kept whatever the memory limit says: the one on screen and the next.
const LEAST: usize = 2;

/// The vertices of one part, ready for the graphics card, and where they come
/// from.
pub struct Cut {
    pub mesh: usize,
    /// Per vertex: its point, and one of the corners it is at.
    pub points: Vec<u32>,
    corners: Vec<u32>,
}

pub(super) fn load(path: &Path) -> Result<Model> {
    let archive = Archive::open(path)?;
    let mut found = Found::default();
    let top = archive.top();
    found.walk(&archive, &top, None, 0)?;
    if found.meshes.is_empty() {
        return Err("Alembic: no meshes in the file".into());
    }
    let mut film = Film {
        archive,
        places: found.places,
        meshes: found.meshes,
        begins: 0.0,
        ends: 0.0,
        changes: false,
        cuts: Vec::new(),
        rounds: Vec::new(),
        materials: Vec::new(),
        to_model: Mat4::IDENTITY,
        kept: Mutex::default(),
        made: Condvar::new(),
        samples: Mutex::default(),
    };
    film.changes = (film.meshes.iter()).any(|m| !m.indices.still() || !m.counts.still());
    let mut span = (f64::MAX, f64::MIN);
    for stream in film.moving() {
        let times = &film.archive.samplings[stream.property.sampling];
        span.0 = span.0.min(times.time(0));
        span.1 = span.1.max(times.time(stream.property.samples - 1));
    }
    if span.0 < span.1 {
        (film.begins, film.ends) = span;
    }
    let Pieces {
        parts,
        cuts,
        rounds,
    } = film.cut(film.begins, !film.changes)?;
    // Colours are light (Houdini's `Cd`); Blender writes them as they look
    // (4.5, measured).
    let material = Material {
        srgb_colors: film.archive.blenders,
        ..Material::default()
    };
    let materials = vec![material; film.names().len()];
    film.materials = materials.clone();
    (film.cuts, film.rounds) = (cuts, rounds);
    Ok(Model {
        film: (film.seconds() > 0.0).then(|| Arc::new(film)),
        ..Model::still(parts, materials, found.left_out)
    })
}

#[derive(Default)]
struct Found {
    places: Vec<Place>,
    meshes: Vec<Mesh>,
    left_out: LeftOut,
}

fn named<'a>(properties: &'a [Property], name: &str) -> Option<&'a Property> {
    properties.iter().find(|p| p.name == name)
}

impl Found {
    fn walk(
        &mut self,
        archive: &Archive,
        object: &Object,
        place: Option<usize>,
        depth: usize,
    ) -> Result<()> {
        if depth > ogawa::DEPTH {
            return Err("Alembic: objects too deep in each other".into());
        }
        let (children, properties) = archive.inside(object)?;
        let schema = about(&object.about, "schema").unwrap_or_default();
        let visible = named(&properties, "visible").filter(|p| p.kind != Kind::Compound);
        let visible = visible.map(|p| archive.stream(p)).transpose()?;
        let mut here = place;
        match schema.rsplit_once("_v").map_or(schema, |(name, _)| name) {
            "AbcGeom_Xform" => {
                let mut new = Place {
                    parent: place,
                    ops: Vec::new(),
                    values: None,
                    inherits: true,
                    visible,
                };
                if let Some(own) = named(&properties, ".xform") {
                    let own = archive.members(own)?;
                    let stream = |name: &str| {
                        let property = named(&own, name);
                        property.map(|p| archive.stream(p)).transpose()
                    };
                    if let Some(ops) = stream(".ops")? {
                        archive.read(&ops, 0, 1 << 16, &mut new.ops)?;
                    }
                    if let Some(inherits) = stream(".inherits")? {
                        new.inherits = archive.whole(&inherits, 0, 16)?.first() != Some(&0);
                    }
                    new.values = stream(".vals")?;
                }
                self.places.push(new);
                here = Some(self.places.len() - 1);
            }
            "AbcGeom_PolyMesh" | "AbcGeom_SubD" => {
                if let Some(own) = named(&properties, ".geom") {
                    let sets = self.sets(archive, &children)?;
                    let own = archive.members(own)?;
                    self.mesh(archive, &own, visible, sets, place)?;
                }
                return Ok(());
            }
            "AbcGeom_Camera" => self.left_out.cameras += 1,
            "AbcGeom_Light" => self.left_out.lights += 1,
            "AbcGeom_Curve" | "AbcGeom_NuPatch" => self.left_out.curves += 1,
            "AbcGeom_Points" => self.left_out.points += 1,
            _ => {}
        }
        for child in &children {
            self.walk(archive, child, here, depth + 1)?;
        }
        Ok(())
    }

    /// The face sets of a mesh.
    fn sets(&self, archive: &Archive, children: &[Object]) -> Result<Vec<(String, Vec<u32>)>> {
        let mut out = Vec::new();
        for child in children {
            let schema = about(&child.about, "schema").unwrap_or_default();
            if !schema.starts_with("AbcGeom_FaceSet") {
                continue;
            }
            let (_, properties) = archive.inside(child)?;
            let own = properties.iter().find(|p| p.kind == Kind::Compound);
            let Some(own) = own else { continue };
            let own = archive.members(own)?;
            if let Some(faces) = named(&own, ".faces") {
                let faces = archive.whole(&archive.stream(faces)?, 0, MOST_SAMPLE)?;
                if !faces.is_empty() {
                    out.push((child.name.clone(), faces));
                }
            }
        }
        Ok(out)
    }

    fn mesh(
        &mut self,
        archive: &Archive,
        own: &[Property],
        visible: Option<Stream>,
        sets: Vec<(String, Vec<u32>)>,
        place: Option<usize>,
    ) -> Result<()> {
        let stream = |name: &str| {
            let property = named(own, name).filter(|p| p.kind != Kind::Compound);
            property.map(|p| archive.stream(p)).transpose()
        };
        let (Some(points), Some(indices), Some(counts)) = (
            stream("P")?,
            stream(".faceIndices")?,
            stream(".faceCounts")?,
        ) else {
            return Ok(());
        };
        let parameter = |name: &str, own: &[Property]| -> Result<Option<Parameter>> {
            let Some(property) = named(own, name) else {
                return Ok(None);
            };
            let scope = match about(&property.about, "geoScope") {
                Some("fvr") => Scope::Corner,
                Some("var" | "vtx") => Scope::Point,
                Some("uni") => Scope::Face,
                _ => Scope::Constant,
            };
            let (values, indices) = if property.kind == Kind::Compound {
                let inner = archive.members(property)?;
                let of = |name| named(&inner, name).map(|p| archive.stream(p)).transpose();
                match of(".vals")? {
                    Some(values) => (values, of(".indices")?),
                    None => return Ok(None),
                }
            } else {
                (archive.stream(property)?, None)
            };
            let wide = values.property.wide;
            Ok(Some(Parameter {
                values,
                indices,
                scope,
                wide,
            }))
        };
        // Colours are among the parameters that have no name of their own.
        let mut colors = None;
        if let Some(more) = named(own, ".arbGeomParams") {
            let more = archive.members(more)?;
            let is_color = |p: &&Property| {
                let kind = about(&p.about, "interpretation");
                matches!(kind, Some("rgb" | "rgba"))
            };
            if let Some(color) = more.iter().find(is_color) {
                colors = parameter(&color.name, &more)?;
            }
        }
        // A mesh outside every transform.
        let place = match place {
            Some(place) => place,
            None => {
                self.places.push(Place {
                    parent: None,
                    ops: Vec::new(),
                    values: None,
                    inherits: true,
                    visible: None,
                });
                self.places.len() - 1
            }
        };
        self.meshes.push(Mesh {
            place,
            visible,
            points,
            indices,
            counts,
            normals: parameter("N", own)?.filter(|n| n.wide == 3),
            uvs: parameter("uv", own)?.filter(|n| n.wide == 2),
            colors: colors.filter(|n| n.wide == 3 || n.wide == 4),
            sets,
        });
        Ok(())
    }
}

/// The matrix of the operations of a transform.
fn matrix(ops: &[u8], values: &[f64]) -> DMat4 {
    let mut out = DMat4::IDENTITY;
    let mut rest = values;
    for op in ops {
        let mut take = |n: usize| -> Option<&[f64]> {
            let (now, later) = rest.split_at_checked(n)?;
            rest = later;
            Some(now)
        };
        let vec = |v: &[f64]| DVec3::new(v[0], v[1], v[2]);
        let next = match op >> 4 {
            0 => take(3).map(|v| DMat4::from_scale(vec(v))),
            1 => take(3).map(|v| DMat4::from_translation(vec(v))),
            2 => take(4).map(|v| {
                let axis = vec(v).try_normalize().unwrap_or(DVec3::X);
                DMat4::from_quat(DQuat::from_axis_angle(axis, v[3].to_radians()))
            }),
            3 => take(16).map(|v| DMat4::from_cols_slice(v)),
            4 => take(1).map(|v| DMat4::from_rotation_x(v[0].to_radians())),
            5 => take(1).map(|v| DMat4::from_rotation_y(v[0].to_radians())),
            6 => take(1).map(|v| DMat4::from_rotation_z(v[0].to_radians())),
            _ => None,
        };
        match next {
            Some(next) => out *= next,
            None => return out,
        }
    }
    out
}

/// `from` and `to` of operations, `part` of the way between them.
fn between(ops: &[u8], from: &[f64], to: &[f64], part: f64) -> DMat4 {
    if part <= 0.0 || from.len() != to.len() {
        return matrix(ops, from);
    }
    let mut out = Vec::with_capacity(from.len());
    let mut at = 0;
    for op in ops {
        let wide = match op >> 4 {
            0 | 1 => 3,
            2 => 4,
            3 => 16,
            _ => 1,
        };
        let (Some(a), Some(b)) = (from.get(at..at + wide), to.get(at..at + wide)) else {
            break;
        };
        at += wide;
        if wide == 16 {
            // A matrix turns the short way round rather than through itself.
            let (a, b) = (DMat4::from_cols_slice(a), DMat4::from_cols_slice(b));
            let ((s0, r0, t0), (s1, r1, t1)) = (
                a.to_scale_rotation_translation(),
                b.to_scale_rotation_translation(),
            );
            let mixed = DMat4::from_scale_rotation_translation(
                s0.lerp(s1, part),
                r0.slerp(r1, part),
                t0.lerp(t1, part),
            );
            let mixed = if mixed.is_finite() { mixed } else { a };
            out.extend(mixed.to_cols_array());
        } else {
            out.extend(a.iter().zip(b).map(|(a, b)| a + (b - a) * part));
        }
    }
    matrix(ops, &out)
}

/// The faces of a mesh in one sample.
struct Faces {
    counts: Vec<u32>,
    indices: Vec<u32>,
}

/// The neighbours of each point round its faces: what its normal is made of
/// where the file has none.
pub struct Round {
    /// Where the pairs of each point begin, and the end of the last.
    pub first: Vec<u32>,
    pub pairs: Vec<[u32; 2]>,
}

impl Round {
    fn of(faces: &Faces, points: usize) -> Self {
        let mut first = vec![0u32; points + 1];
        for &p in &faces.indices {
            first[p as usize + 1] += 1;
        }
        for k in 1..first.len() {
            first[k] += first[k - 1];
        }
        let mut next = first.clone();
        let mut pairs = vec![[0; 2]; faces.indices.len()];
        let mut at = 0;
        for &count in &faces.counts {
            let corners = &faces.indices[at..at + count as usize];
            at += count as usize;
            for (k, &p) in corners.iter().enumerate() {
                let after = corners[(k + 1) % corners.len()];
                let before = corners[(k + corners.len() - 1) % corners.len()];
                let place = &mut next[p as usize];
                // Alembic's faces run clockwise.
                pairs[*place as usize] = [before, after];
                *place += 1;
            }
        }
        Self { first, pairs }
    }

    fn normal(&self, points: &[[f32; 3]], p: u32) -> Vec3 {
        let own = Vec3::from(points[p as usize]);
        let range = self.first[p as usize] as usize..self.first[p as usize + 1] as usize;
        let mut sum = Vec3::ZERO;
        for &[a, b] in &self.pairs[range] {
            let to = |p: u32| Vec3::from(points[p as usize]) - own;
            sum += to(a).cross(to(b));
        }
        sum.normalize_or(Vec3::Y)
    }
}

const NONE: u32 = u32::MAX;

impl Film {
    fn faces(&self, mesh: &Mesh, sample: usize) -> Result<Faces> {
        let counts = self.archive.whole(&mesh.counts, sample, MOST_SAMPLE)?;
        let indices = self.archive.whole(&mesh.indices, sample, MOST_SAMPLE)?;
        let all: u64 = counts.iter().map(|c| u64::from(*c)).sum();
        if all != indices.len() as u64 {
            return Err("Alembic: faces and their corners do not agree".into());
        }
        Ok(Faces { counts, indices })
    }

    fn triples(&self, stream: &Stream, sample: usize) -> Result<Vec<[f32; 3]>> {
        if let Some(there) = self.archive.triples(stream, sample, MOST_SAMPLE) {
            return there;
        }
        let mut out = Vec::new();
        self.archive.floats(stream, sample, MOST_SAMPLE, &mut out)?;
        Ok(out.as_chunks::<3>().0.to_vec())
    }

    /// The value of a parameter for a corner: a place in its values.
    fn places(&self, p: &Parameter, sample: usize) -> Result<Option<Vec<u32>>> {
        let indices = p.indices.as_ref();
        let list = indices.map(|i| self.archive.whole(i, sample, MOST_SAMPLE));
        list.transpose()
    }

    /// Where every transform is at `time`, and whether it shows.
    fn worlds(&self, time: f64) -> Result<Vec<(DMat4, bool)>> {
        let mut out: Vec<(DMat4, bool)> = Vec::with_capacity(self.places.len());
        for place in &self.places {
            let own = match &place.values {
                Some(stream) if !place.ops.is_empty() => {
                    let times = &self.archive.samplings[stream.property.sampling];
                    let (a, b, part) = times.around(time, stream.property.samples);
                    let read = |index| {
                        let mut raw = Vec::new();
                        self.archive.read(stream, index, 1 << 20, &mut raw)?;
                        let of = |b: &[u8; 8]| f64::from_le_bytes(*b);
                        Ok::<_, String>(raw.as_chunks::<8>().0.iter().map(of).collect::<Vec<_>>())
                    };
                    let from = read(a)?;
                    let to = if part > 0.0 { read(b)? } else { from.clone() };
                    between(&place.ops, &from, &to, f64::from(part))
                }
                _ => DMat4::IDENTITY,
            };
            let shows = self.shows(place.visible.as_ref(), time)?;
            let above = place.parent.and_then(|p| out.get(p).copied());
            let (above, shown) = above.unwrap_or((DMat4::IDENTITY, true));
            let world = if place.inherits { above * own } else { own };
            out.push((
                world,
                shows.unwrap_or(shown) && (shown || shows == Some(true)),
            ));
        }
        Ok(out)
    }

    /// What a visibility says at `time`: nothing, hidden or shown.
    fn shows(&self, visible: Option<&Stream>, time: f64) -> Result<Option<bool>> {
        let Some(stream) = visible else {
            return Ok(None);
        };
        let times = &self.archive.samplings[stream.property.sampling];
        let (a, b, part) = times.around(time, stream.property.samples);
        let sample = if part < 1.0 { a } else { b };
        let value = self.archive.whole(stream, sample, 16)?;
        Ok(match value.first().map(|v| *v as u8 as i8) {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        })
    }

    /// The names of the face sets, each once: a material each, after that of
    /// faces in none.
    fn names(&self) -> Vec<String> {
        let mut out = vec![String::new()];
        for (name, _) in self.meshes.iter().flat_map(|m| &m.sets) {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
        out
    }

    /// The sample of `stream` nearest to `time`.
    fn nearest(&self, stream: &Stream, time: f64) -> usize {
        let times = &self.archive.samplings[stream.property.sampling];
        let (a, b, part) = times.around(time, stream.property.samples);
        if part < 0.5 { a } else { b }
    }

    /// The meshes at `time` cut into parts by their face sets, in the file's
    /// space, and what later frames of the same faces are made with.
    /// `all`: hidden ones too (they may show later).
    fn cut(&self, time: f64, all: bool) -> Result<Pieces> {
        let names = self.names();
        let worlds = self.worlds(time)?;
        let mut out = Pieces::default();
        for (m, mesh) in self.meshes.iter().enumerate() {
            let sample = self.nearest(&mesh.points, time);
            let points = self.triples(&mesh.points, sample)?;
            let faces = self.faces(mesh, self.nearest(&mesh.indices, time))?;
            if faces.indices.iter().any(|&p| p as usize >= points.len()) {
                return Err("Alembic: a face of a point that is not there".into());
            }
            let world = worlds[mesh.place].0.as_mat4();
            let turn = super::motion::turn(&world);
            let normals = match &mesh.normals {
                Some(n) => {
                    let sample = self.nearest(&n.values, time);
                    Some((n, self.triples(&n.values, sample)?, self.places(n, sample)?))
                }
                None => None,
            };
            let round = normals.is_none().then(|| Round::of(&faces, points.len()));
            let table = |p: &Option<Parameter>| -> Result<_> {
                let Some(p) = p else { return Ok(None) };
                let sample = self.nearest(&p.values, time);
                let mut values = Vec::new();
                self.archive
                    .floats(&p.values, sample, MOST_SAMPLE, &mut values)?;
                Ok(Some((p.scope, p.wide, values, self.places(p, sample)?)))
            };
            let (uvs, colors) = (table(&mesh.uvs)?, table(&mesh.colors)?);
            // Which material each face has.
            let mut of = vec![0u32; faces.counts.len()];
            for (name, list) in &mesh.sets {
                let material = names.iter().position(|n| n == name).unwrap_or(0) as u32;
                for &face in list {
                    if let Some(of) = of.get_mut(face as usize) {
                        *of = material;
                    }
                }
            }
            let mut used: Vec<u32> = of.clone();
            used.sort_unstable();
            used.dedup();
            let mut last = vec![NONE; points.len()];
            for material in used {
                let mut part = Part {
                    material: material as usize,
                    ..Part::default()
                };
                let mut cut = Cut {
                    mesh: m,
                    points: Vec::new(),
                    corners: Vec::new(),
                };
                let mut before: Vec<u32> = Vec::new();
                let mut made: Vec<u32> = Vec::new();
                let mut at = 0u32;
                for (face, &count) in faces.counts.iter().enumerate() {
                    let begin = at;
                    at += count;
                    if of[face] != material || count < 3 {
                        continue;
                    }
                    made.clear();
                    for corner in begin..at {
                        let p = faces.indices[corner as usize];
                        let place = |scope: Scope, places: Option<&Vec<u32>>| {
                            let i = match scope {
                                Scope::Constant => 0,
                                Scope::Face => face as u32,
                                Scope::Point => p,
                                Scope::Corner => corner,
                            };
                            match places {
                                Some(list) => list.get(i as usize).copied().unwrap_or(0) as usize,
                                None => i as usize,
                            }
                        };
                        let normal = match (&normals, &round) {
                            (Some((n, values, places)), _) => {
                                let at = place(n.scope, places.as_ref());
                                values.get(at).copied().unwrap_or([0.0, 1.0, 0.0])
                            }
                            (None, Some(round)) => round.normal(&points, p).to_array(),
                            (None, None) => [0.0, 1.0, 0.0],
                        };
                        let number = |t: &(Scope, usize, Vec<f32>, Option<Vec<u32>>), k| {
                            let at = place(t.0, t.3.as_ref()) * t.1 + k;
                            t.2.get(at).copied().unwrap_or(0.0)
                        };
                        let uv = uvs.as_ref().map_or([0.0; 2], |t| {
                            // The file's v runs up.
                            [number(t, 0), 1.0 - number(t, 1)]
                        });
                        let color = colors.as_ref().map(|t| {
                            let alpha = if t.1 == 4 { number(t, 3) } else { 1.0 };
                            [number(t, 0), number(t, 1), number(t, 2), alpha]
                        });
                        let mut same = last[p as usize];
                        while same != NONE {
                            let s = same as usize;
                            if part.normals[s] == normal
                                && part.uvs[s] == uv
                                && color.is_none_or(|c| part.colors[s] == c)
                            {
                                break;
                            }
                            same = before[s];
                        }
                        if same == NONE {
                            same = cut.points.len() as u32;
                            part.positions.push(points[p as usize]);
                            part.normals.push(normal);
                            part.uvs.push(uv);
                            part.colors.extend(color);
                            cut.points.push(p);
                            cut.corners.push(corner);
                            before.push(last[p as usize]);
                            last[p as usize] = same;
                        }
                        made.push(same);
                    }
                    for k in 1..made.len() - 1 {
                        // Alembic's faces run clockwise.
                        part.indices.extend([made[0], made[k + 1], made[k]]);
                    }
                }
                for &p in &cut.points {
                    last[p as usize] = NONE;
                }
                for p in &mut part.positions {
                    *p = world.transform_point3(Vec3::from(*p)).to_array();
                }
                for n in &mut part.normals {
                    *n = (turn * Vec3::from(*n)).normalize_or_zero().to_array();
                }
                let shown =
                    worlds[mesh.place].1 && self.shows(mesh.visible.as_ref(), time)? != Some(false);
                if !shown && !all {
                    part.indices.clear();
                }
                out.parts.push(part);
                out.cuts.push(cut);
            }
            out.rounds.push(round);
        }
        Ok(out)
    }
}

/// The meshes at a moment, cut into parts.
#[derive(Default)]
struct Pieces {
    parts: Vec<Part>,
    cuts: Vec<Cut>,
    /// One per mesh.
    rounds: Vec<Option<Round>>,
}

/// A sample read from the file.
#[derive(Debug)]
pub struct Sample {
    pub values: Vec<[f32; 3]>,
    bounds: [Vec3; 2],
    /// Its share of the memory the preferences give to previews.
    room: Option<Room>,
}

/// Its place in the file, and the part whose vertices it is sorted for
/// (normals; points are a mesh's).
type SampleKey = (u64, Option<usize>);

/// Every part at a moment.
#[derive(Debug)]
pub struct Frame {
    pub parts: Vec<FramePart>,
    /// A box around it (it can be larger than the model).
    pub bounds: [[f32; 3]; 2],
    /// Of the samples and how far it is between them.
    pub key: u64,
}

/// A part at a moment: two samples and how far it is between them.
#[derive(Debug)]
pub struct FramePart {
    /// The mesh's points.
    pub points: [Arc<Sample>; 2],
    /// One per vertex, where the file has them.
    pub normals: Option<[Arc<Sample>; 2]>,
    pub part: f32,
    /// The mesh's space → the model's.
    pub place: Mat4,
    pub shown: bool,
}

/// Bytes counted in the memory limit of the preferences.
#[derive(Debug)]
struct Room(#[cfg_attr(not(feature = "media"), allow(dead_code))] u64);

impl Room {
    fn take(bytes: u64) -> Option<Self> {
        #[cfg(feature = "media")]
        return bae_media::memory::preview_ram()
            .try_add(bytes)
            .then_some(Self(bytes));
        #[cfg(not(feature = "media"))]
        Some(Self(bytes))
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        #[cfg(feature = "media")]
        bae_media::memory::preview_ram().remove(self.0);
    }
}

impl Film {
    /// How long it plays.
    pub fn seconds(&self) -> f64 {
        self.ends - self.begins
    }

    /// The streams that are not the same all the time.
    fn moving(&self) -> impl Iterator<Item = &Stream> {
        let meshes = self.meshes.iter().flat_map(|m| {
            let normals = m.normals.as_ref().map(|n| &n.values);
            [
                Some(&m.points),
                Some(&m.indices),
                normals,
                m.visible.as_ref(),
            ]
        });
        let places = self.places.iter();
        let places = places.flat_map(|p| [p.values.as_ref(), p.visible.as_ref()]);
        let all = meshes.chain(places).flatten();
        all.filter(|s| !s.still() && s.property.samples > 1)
    }

    /// The same for two times that show the same.
    fn key(&self, time: f64) -> u64 {
        let mut h = FxHasher::default();
        let mut seen: Vec<(usize, usize)> = Vec::new();
        for stream in self.moving() {
            let own = (stream.property.sampling, stream.property.samples);
            if seen.contains(&own) {
                continue;
            }
            seen.push(own);
            let (a, b, part) = self.archive.samplings[own.0].around(time, own.1);
            match self.changes {
                true => (if part < 0.5 { a } else { b }).hash(&mut h),
                false => (a, b, part.to_bits()).hash(&mut h),
            }
        }
        h.finish()
    }

    /// What it shows `seconds` after its first sample; `None`: not read yet
    /// (only without `wait`). The frames after it are read ahead.
    pub fn at(self: &Arc<Self>, seconds: f64, wait: bool) -> Option<Result<Showing>> {
        let time = self.begins + seconds.clamp(0.0, self.seconds());
        let key = self.key(time);
        let mut kept = self.kept.lock().unwrap();
        kept.clock += 1;
        let clock = kept.clock;
        if let Some(last) = kept.last.replace(time) {
            let step = time - last;
            if step != 0.0 {
                kept.step = if step.abs() < 0.5 { step } else { 0.0 };
            }
        }
        let known = kept.frames.iter_mut().find(|f| f.key == key);
        let known = known.map(|f| f.used = clock).is_some();
        if !known {
            kept.frames.push(Made {
                key,
                done: None,
                used: clock,
            });
            if wait {
                drop(kept);
                self.make(key, time);
                kept = self.kept.lock().unwrap();
            } else {
                kept.ahead.push_front((key, time));
            }
        }
        self.look_ahead(&mut kept, time);
        loop {
            let made = kept.frames.iter().find(|f| f.key == key);
            match made.map(|f| f.done.clone()) {
                Some(Some(done)) => return Some(done),
                // Thrown out while it waited.
                None => return wait.then(|| self.show(time)),
                Some(None) if !wait => return None,
                Some(None) => kept = self.made.wait(kept).unwrap(),
            }
        }
    }

    /// Queues what comes after `time` and sees that somebody makes it.
    fn look_ahead(self: &Arc<Self>, kept: &mut Kept, time: f64) {
        if kept.step != 0.0 {
            kept.ahead
                .retain(|(key, _)| kept.frames.iter().any(|f| f.key == *key));
            for k in 1..=AHEAD {
                let next = time + kept.step * k as f64;
                if next < self.begins || next > self.ends {
                    break;
                }
                let key = self.key(next);
                if kept.frames.iter().all(|f| f.key != key) {
                    let used = kept.clock;
                    kept.frames.push(Made {
                        key,
                        done: None,
                        used,
                    });
                    kept.ahead.push_back((key, next));
                }
            }
        }
        while kept.threads < THREADS && kept.threads < kept.ahead.len() {
            let film = self.clone();
            let thread = std::thread::Builder::new().name("bae-alembic".into());
            let spawned = thread.spawn(move || {
                loop {
                    let next = {
                        let mut kept = film.kept.lock().unwrap();
                        let next = kept.ahead.pop_front();
                        if next.is_none() {
                            kept.threads -= 1;
                        }
                        next
                    };
                    let Some((key, time)) = next else { return };
                    film.make(key, time);
                    bae_gpu::warm_up::request_redraw();
                }
            });
            if spawned.is_err() {
                return;
            }
            kept.threads += 1;
        }
    }

    /// Makes the frame `key` and puts it in its place.
    fn make(&self, key: u64, time: f64) {
        let done = self.show(time);
        let mut kept = self.kept.lock().unwrap();
        if let Some(frame) = kept.frames.iter_mut().find(|f| f.key == key) {
            frame.done = Some(done);
        }
        // The ones not looked at for the longest go first.
        loop {
            let here = kept.frames.iter().filter(|f| f.done.is_some());
            let crowded = here.clone().count() > KEEP
                || here.clone().count() > LEAST && here.clone().any(|f| f.uncounted());
            let oldest = here.map(|f| (f.used, f.key)).min();
            let Some((_, oldest)) = oldest.filter(|_| crowded) else {
                break;
            };
            kept.frames.retain(|f| f.key != oldest);
        }
        self.made.notify_all();
    }

    fn show(&self, time: f64) -> Result<Showing> {
        if self.changes {
            let parts = self.cut(time, false)?.parts;
            let mut model = Model::still(parts, self.materials.clone(), LeftOut::default());
            model.normalize(glam::Mat4::IDENTITY);
            return Ok(Showing::Model(Arc::new(model)));
        }
        Ok(Showing::Frame(Arc::new(self.frame(time)?)))
    }

    /// The two samples of `stream` around `time`.
    fn around(&self, stream: &Stream, time: f64) -> (usize, usize, f32) {
        let times = &self.archive.samplings[stream.property.sampling];
        times.around(time, stream.property.samples)
    }

    /// Sample `index` of `stream`, as `sort` has it for a part.
    fn sample(
        &self,
        stream: &Stream,
        index: usize,
        part: Option<usize>,
        sort: impl FnOnce(Vec<[f32; 3]>) -> Vec<[f32; 3]>,
    ) -> Result<Arc<Sample>> {
        let key = (stream.place_of(index).unwrap_or(0), part);
        let held = |list: &[(SampleKey, Arc<Sample>)]| {
            let found = list.iter().find(|(k, _)| *k == key);
            found.map(|(_, s)| s.clone())
        };
        if let Some(there) = held(&self.samples.lock().unwrap()) {
            return Ok(there);
        }
        let values = sort(self.triples(stream, index)?);
        let boxes = spread(values.len(), |range| {
            let mut lo = Vec3::MAX;
            let mut hi = Vec3::MIN;
            for p in &values[range] {
                (lo, hi) = (lo.min(Vec3::from(*p)), hi.max(Vec3::from(*p)));
            }
            [lo, hi]
        });
        let around = |[a, b]: [Vec3; 2], [c, d]: [Vec3; 2]| [a.min(c), b.max(d)];
        let read = Arc::new(Sample {
            bounds: boxes.into_iter().reduce(around).unwrap_or([Vec3::ZERO; 2]),
            room: Room::take(size_of_val(&values[..]) as u64),
            values,
        });
        let mut samples = self.samples.lock().unwrap();
        // Those no frame has any more, but for the last few.
        let few = 2 * (self.meshes.len() + self.cuts.len());
        while samples.len() > few {
            let unused = samples.iter().position(|(_, s)| Arc::strong_count(s) == 1);
            let Some(unused) = unused else { break };
            samples.remove(unused);
        }
        samples.push((key, read.clone()));
        Ok(read)
    }

    fn frame(&self, time: f64) -> Result<Frame> {
        let worlds = self.worlds(time)?;
        let mut parts = Vec::with_capacity(self.cuts.len());
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        for (k, cut) in self.cuts.iter().enumerate() {
            let mesh = &self.meshes[cut.mesh];
            let (world, shown) = worlds[mesh.place];
            let shown = shown && self.shows(mesh.visible.as_ref(), time)? != Some(false);
            let (a, b, part) = self.around(&mesh.points, time);
            let b = if part == 0.0 { a } else { b };
            let points = |index| self.sample(&mesh.points, index, None, |v| v);
            let points = [points(a)?, points(b)?];
            let most = cut.points.iter().max().map_or(0, |p| *p as usize + 1);
            if points.iter().any(|s| s.values.len() < most) {
                return Err("Alembic: a frame has fewer points than its faces need".into());
            }
            let normals = match &mesh.normals {
                Some(n) => {
                    let (c, d, own) = self.around(&n.values, time);
                    // Normals of other times than the points: the nearest.
                    let (c, d) = match own == part {
                        true => (c, if part == 0.0 { c } else { d }),
                        false => [(c, c), (d, d)][usize::from(own >= 0.5)],
                    };
                    let one = |index| self.normals(n, index, k, cut);
                    Some([one(c)?, one(d)?])
                }
                None => None,
            };
            let place = self.to_model * world.as_mat4();
            if shown {
                // Points between two samples are in the box between theirs.
                let [a, b] = points.each_ref().map(|s| s.bounds);
                let [low, high] = [0, 1].map(|k| a[k].lerp(b[k], part));
                for k in 0..8 {
                    let corner = Vec3::new(
                        if k & 1 == 0 { low.x } else { high.x },
                        if k & 2 == 0 { low.y } else { high.y },
                        if k & 4 == 0 { low.z } else { high.z },
                    );
                    let p = place.transform_point3(corner);
                    (lo, hi) = (lo.min(p), hi.max(p));
                }
            }
            parts.push(FramePart {
                points,
                normals,
                part,
                place,
                shown,
            });
        }
        let bounds = if lo.x <= hi.x {
            [lo.to_array(), hi.to_array()]
        } else {
            [[0.0; 3]; 2]
        };
        Ok(Frame {
            parts,
            bounds,
            key: self.key(time),
        })
    }

    /// The normals of sample `index` for the vertices of part `k`.
    fn normals(&self, n: &Parameter, index: usize, k: usize, cut: &Cut) -> Result<Arc<Sample>> {
        let places = self.places(n, index)?;
        self.sample(&n.values, index, Some(k), |values| {
            let mut out = vec![[0.0; 3]; cut.points.len()];
            fill(&mut out, 1, |v, out| {
                let at = match n.scope {
                    Scope::Point => cut.points[v],
                    Scope::Corner => cut.corners[v],
                    _ => 0,
                } as usize;
                let at = places
                    .as_ref()
                    .map_or(Some(at), |l| l.get(at).map(|p| *p as usize));
                let value = at.and_then(|at| values.get(at));
                out[0] = value.copied().unwrap_or([0.0, 1.0, 0.0]);
            });
            out
        })
    }

    /// Memory it holds now.
    pub(super) fn byte_size(&self) -> usize {
        let kept = self.kept.lock().unwrap();
        let frames = kept.frames.iter().filter_map(|f| f.done.as_ref());
        let frames: usize = frames
            .map(|f| match f {
                Ok(Showing::Frame(_)) => 0,
                Ok(Showing::Model(m)) => m.byte_size() as usize,
                Err(_) => 0,
            })
            .sum();
        let samples: usize = (self.samples.lock().unwrap().iter())
            .map(|(_, s)| size_of_val(&s.values[..]))
            .sum();
        let cuts: usize = (self.cuts.iter())
            .map(|c| size_of_val(&c.points[..]) + size_of_val(&c.corners[..]))
            .sum();
        frames + samples + cuts
    }
}

impl Made {
    /// It is here without room in the memory limit.
    fn uncounted(&self) -> bool {
        match &self.done {
            Some(Ok(Showing::Frame(f))) => (f.parts.iter())
                .flat_map(|p| p.points.iter().chain(p.normals.iter().flatten()))
                .any(|s| s.room.is_none()),
            // A model of its own is not counted: few are kept.
            Some(Ok(Showing::Model(_))) => true,
            _ => false,
        }
    }
}

impl FramePart {
    /// The vertices of the part `cut`, computed here: position, normal,
    /// tangent and its side of each (the graphics card does it in
    /// `gpu/film.wgsl`).
    pub fn vertices(&self, cut: &Cut, round: Option<&Round>) -> Vec<f32> {
        let mut out = vec![0.0; cut.points.len() * 10];
        if !self.shown {
            return out;
        }
        let mixed = |pair: &[Arc<Sample>; 2], i: usize| {
            let [a, b] = pair.each_ref().map(|s| Vec3::from(s.values[i]));
            a.lerp(b, self.part)
        };
        let turn = super::motion::turn(&self.place);
        fill(&mut out, 10, |v, out| {
            let p = cut.points[v] as usize;
            let point = mixed(&self.points, p);
            let mut normal = Vec3::ZERO;
            if let Some(normals) = &self.normals {
                normal = mixed(normals, v);
            } else if let Some(round) = round {
                for &[a, b] in &round.pairs[round.first[p] as usize..round.first[p + 1] as usize] {
                    let to = |q: u32| mixed(&self.points, q as usize) - point;
                    normal += to(a).cross(to(b));
                }
            }
            let at = self.place.transform_point3(point);
            let normal: Vec3 = turn * normal;
            out[..3].copy_from_slice(&at.to_array());
            out[3..6].copy_from_slice(&normal.normalize_or_zero().to_array());
            (out[6], out[9]) = (1.0, 1.0);
        });
        out
    }
}

/// Splits `count` things over the cores and gathers what comes of them.
fn spread<T: Send>(count: usize, work: impl Fn(std::ops::Range<usize>) -> T + Sync) -> Vec<T> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let share = count.div_ceil(cores).max(1 << 16);
    if share >= count {
        return vec![work(0..count)];
    }
    std::thread::scope(|scope| {
        let work = &work;
        let threads: Vec<_> = (0..count)
            .step_by(share)
            .map(|from| scope.spawn(move || work(from..(from + share).min(count))))
            .collect();
        let results = threads.into_iter().map(|t| t.join());
        results.map(|r| r.expect("a share of a frame")).collect()
    })
}

/// Fills `out`, `wide` places for each of its things, on all cores.
fn fill<T: Send>(out: &mut [T], wide: usize, one: impl Fn(usize, &mut [T]) + Sync) {
    let count = out.len() / wide;
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let share = count.div_ceil(cores).max(1 << 14);
    let run = |from: usize, out: &mut [T]| {
        for (k, out) in out.chunks_exact_mut(wide).enumerate() {
            one(from + k, out);
        }
    };
    if share >= count {
        return run(0, out);
    }
    std::thread::scope(|scope| {
        for (k, out) in out.chunks_mut(share * wide).enumerate() {
            let run = &run;
            scope.spawn(move || run(k * share, out));
        }
    });
}
