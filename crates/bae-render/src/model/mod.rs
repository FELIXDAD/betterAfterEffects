//! 3D model layers (AE's Advanced 3D: imported glTF / GLB / OBJ / FBX models):
//! the models read from disk ([`gltf`], [`obj`], [`fbx`]) into one triangle
//! list per material, in AE's comp axes (x right, y down, z away from the viewer),
//! centred on the origin and scaled to a unit size (the layer places them at
//! AE's size, [`UNIT_PIXELS`] per model unit). glTF cameras and lights are
//! kept for Layer > Camera / Light > Create … from 3D Model. What moves in a
//! file (clips, bones, shape keys) is in [`motion`].
//! Files load on a background thread ([`get`]); a viewer frame waits for
//! nothing (it is incomplete until the model is there).

pub mod extrude;
pub(crate) mod fbx;
mod gltf;
pub mod motion;
mod obj;
pub mod shapes;
pub mod surface;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use rustc_hash::FxHashMap;

/// Comp pixels per model unit at 100 % scale: AE 26 draws a glTF model one
/// unit = 512 pixels whatever the model's or the comp's size (measured: a
/// 1-unit and a 3-unit model in 1920×1080 and 1000×800 comps).
pub const UNIT_PIXELS: f64 = 512.0;

/// A model ready to draw.
#[derive(Debug)]
pub struct Model {
    /// Triangle lists, one per material.
    pub parts: Vec<Part>,
    pub materials: Vec<Material>,
    /// Decoded straight RGBA8. Each material slot selects its transfer function.
    pub textures: Vec<Texture>,
    /// [`Self::bounds`], once computed.
    pub bounds_cache: std::sync::OnceLock<[[f32; 3]; 2]>,
    /// The file's box before [`Self::normalize`]: its centre (AE axes) and
    /// largest side (model units).
    pub centre: [f32; 3],
    pub size: f32,
    /// glTF cameras and lights (file axes, the node's world matrix).
    pub cameras: Vec<ModelCamera>,
    pub lights: Vec<ModelLight>,
    /// What its clips move (none: a still model). [`Self::parts`] show it as
    /// the file left it.
    pub motion: Option<motion::Motion>,
    pub left_out: LeftOut,
    /// Where the file's top node stands, if it has only one (without the
    /// file's unit in its scale).
    pub(crate) top: Option<glam::Mat4>,
    /// The same as layer properties, once it is out of the model
    /// ([`TopNode::InLayer`]).
    pub placement: Option<Placement>,
}

/// What a file has that is not in its picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LeftOut {
    pub cameras: usize,
    pub lights: usize,
    /// Curves and NURBS surfaces.
    pub curves: usize,
    /// The names of pictures that were not found or could not be read.
    pub pictures: Vec<String>,
}

/// Who has the transform of a file's only top node (its position, rotation
/// and scale). AE gives it to the layer of the model and leaves it out of the
/// model (measured in AE 26.2.1); BAE up to 0.2.3 had it in the model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TopNode {
    #[default]
    InModel,
    InLayer,
}

impl TopNode {
    /// As the layers of the item `asset` were made.
    pub fn of(asset: &bae_model::PrimView<'_>) -> Self {
        match asset.value("model:top_in_layer").and_then(|v| v.as_bool()) {
            Some(true) => Self::InLayer,
            _ => Self::InModel,
        }
    }
}

/// Where AE puts a new layer of a model: the file's only top node, as layer
/// properties.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// From the middle of the comp, in pixels.
    pub position: [f64; 3],
    /// Percent.
    pub scale: [f64; 3],
    /// Degrees, 0–360.
    pub orientation: [f64; 3],
}

impl Placement {
    /// Of a top node that stands at `top`; `None` where nothing is left of
    /// the model (a scale of 0).
    fn of(top: glam::Mat4) -> Option<Self> {
        let top = top.as_dmat4();
        if !top.is_finite() || top.determinant().abs() < 1e-18 {
            return None;
        }
        // The layer's axes: y down, z away.
        let turn = glam::DMat4::from_scale(glam::DVec3::new(1.0, -1.0, -1.0));
        let (scale, rotation, at) = (turn * top * turn).to_scale_rotation_translation();
        let (x, y, z) = rotation.to_euler(glam::EulerRot::XYZ);
        Some(Self {
            position: (at * UNIT_PIXELS + 0.0).to_array(),
            scale: (scale * 100.0).to_array(),
            orientation: [x, y, z].map(|a| {
                let a = a.to_degrees().rem_euclid(360.0);
                // Not 359.99999 for nothing.
                if (360.0 - a).abs() < 1e-4 || a < 1e-4 {
                    0.0
                } else {
                    a
                }
            }),
        })
    }
}

/// A glTF camera node.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelCamera {
    /// The node's name.
    pub name: String,
    /// Node → file space (the camera looks along its −z, y up).
    pub world: glam::Mat4,
    /// Perspective: vertical field of view (radians) and aspect ratio, if given.
    pub yfov: Option<f32>,
    pub aspect: Option<f32>,
}

/// A glTF punctual light (`KHR_lights_punctual`).
#[derive(Clone, Debug, PartialEq)]
pub struct ModelLight {
    pub name: String,
    /// `spot`, `point` or `directional`.
    pub kind: String,
    pub color: [f32; 3],
    pub intensity: f32,
    /// Spot cone half-angles (radians).
    pub inner_cone: f32,
    pub outer_cone: f32,
    /// Node → file space (the light shines along its −z).
    pub world: glam::Mat4,
}

impl Model {
    /// A file point (glTF / OBJ axes, model units) in the layer's space
    /// (comp pixels at 100 %, the layer's origin on the model's origin, as
    /// AE has it).
    pub fn layer_point(&self, p: glam::Vec3) -> glam::DVec3 {
        glam::DVec3::new(f64::from(p.x), -f64::from(p.y), -f64::from(p.z)) * UNIT_PIXELS
    }

    /// The normalized model space (centred, a largest side of 1) → the
    /// layer's space ([`Self::layer_point`]).
    pub fn layer_matrix(&self) -> glam::DMat4 {
        let centre = glam::DVec3::from_array(self.centre.map(f64::from)) * UNIT_PIXELS;
        glam::DMat4::from_translation(centre)
            * glam::DMat4::from_scale(glam::DVec3::splat(UNIT_PIXELS * f64::from(self.size)))
    }

    /// A file direction in the layer's axes (unit length).
    pub fn layer_direction(&self, d: glam::Vec3) -> glam::DVec3 {
        glam::DVec3::new(f64::from(d.x), -f64::from(d.y), -f64::from(d.z)).normalize_or_zero()
    }
}

impl Model {
    /// Memory its triangles and textures take.
    pub fn byte_size(&self) -> u64 {
        let parts: usize = self.parts.iter().map(Part::byte_size).sum();
        let textures: usize = self.textures.iter().map(|t| t.rgba.len()).sum();
        let motion = self.motion.as_ref().map_or(0, motion::Motion::byte_size);
        (parts + textures + motion) as u64
    }

    /// The box around its triangles (model space): min and max corners.
    pub fn bounds(&self) -> [[f32; 3]; 2] {
        *self.bounds_cache.get_or_init(|| self.compute_bounds())
    }

    fn compute_bounds(&self) -> [[f32; 3]; 2] {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for p in self.parts.iter().flat_map(|p| p.positions.iter()) {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if lo[0] > hi[0] {
            return [[0.0; 3]; 2];
        }
        [lo, hi]
    }

    /// A model read with what moves in it.
    pub(crate) fn moving(
        mut motion: motion::Motion,
        materials: Vec<Material>,
        textures: Vec<Texture>,
        left_out: LeftOut,
    ) -> Self {
        for body in &mut motion.bodies {
            body.mesh.complete(&materials);
        }
        let parts = motion.rest();
        Self {
            parts,
            materials,
            textures,
            bounds_cache: Default::default(),
            centre: [0.0; 3],
            size: 1.0,
            cameras: Vec::new(),
            lights: Vec::new(),
            motion: motion.moves().then_some(motion),
            left_out,
            top: None,
            placement: None,
        }
    }
}

/// A model as a layer shows it at a moment.
#[derive(Clone, Debug)]
pub struct Shown {
    pub model: Arc<Model>,
    /// Where a clip has it; none: as the file left it.
    pub pose: Option<Arc<motion::Pose>>,
}

impl From<Arc<Model>> for Shown {
    fn from(model: Arc<Model>) -> Self {
        Self { model, pose: None }
    }
}

impl std::ops::Deref for Shown {
    type Target = Model;

    fn deref(&self) -> &Model {
        &self.model
    }
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Shown {
    /// The model in memory and the moment.
    pub fn key(&self) -> (usize, Option<u64>) {
        let model = Arc::as_ptr(&self.model) as usize;
        (model, self.pose.as_ref().map(|p| p.key))
    }

    /// The 8 corners of the box around it, in comp space by `matrix`.
    pub fn corners(&self, matrix: &glam::DMat4) -> [glam::DVec3; 8] {
        let bounds = self
            .pose
            .as_ref()
            .map_or_else(|| self.model.bounds(), |p| p.bounds);
        corners(bounds, matrix)
    }
}

/// The corners of a box, in comp space by `matrix`.
fn corners([lo, hi]: [[f32; 3]; 2], matrix: &glam::DMat4) -> [glam::DVec3; 8] {
    std::array::from_fn(|k| {
        matrix.transform_point3(glam::DVec3::new(
            f64::from(if k & 1 == 0 { lo[0] } else { hi[0] }),
            f64::from(if k & 2 == 0 { lo[1] } else { hi[1] }),
            f64::from(if k & 4 == 0 { lo[2] } else { hi[2] }),
        ))
    })
}

/// Triangles sharing a material.
#[derive(Clone, Debug, Default)]
pub struct Part {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub uvs1: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub material: usize,
}

impl Part {
    fn byte_size(&self) -> usize {
        size_of_val(self.positions.as_slice())
            + size_of_val(self.normals.as_slice())
            + size_of_val(self.uvs.as_slice())
            + size_of_val(self.uvs1.as_slice())
            + size_of_val(self.tangents.as_slice())
            + size_of_val(self.colors.as_slice())
            + size_of_val(self.indices.as_slice())
    }

    /// Fills in the normals, texture coordinates and tangents the file has
    /// none of.
    fn complete(&mut self, materials: &[Material]) {
        if self.normals.len() != self.positions.len() {
            self.normals = smooth_normals(&self.positions, &self.indices);
        }
        if self.uvs.len() != self.positions.len() {
            self.uvs = vec![[0.0; 2]; self.positions.len()];
        }
        if self.tangents.is_empty()
            && let Some(map) = materials[self.material].normal_texture
        {
            self.tangents = gltf::tangents(self, map);
        }
    }

    /// Moves it by `matrix`.
    fn placed(&mut self, matrix: &glam::Mat4) {
        let turn = motion::turn(matrix);
        let mirrored = matrix.determinant() < 0.0;
        for p in &mut self.positions {
            *p = matrix.transform_point3((*p).into()).to_array();
        }
        for n in &mut self.normals {
            *n = (turn * glam::Vec3::from(*n)).normalize_or_zero().to_array();
        }
        for t in &mut self.tangents {
            let along = glam::Vec3::new(t[0], t[1], t[2]);
            let along = matrix.transform_vector3(along).normalize_or_zero();
            *t = along.extend(if mirrored { -t[3] } else { t[3] }).to_array();
        }
        if mirrored {
            for t in self.indices.as_chunks_mut::<3>().0 {
                t.swap(1, 2);
            }
        }
    }

    /// How much of the way out the front of triangle `t` looks: below zero
    /// when it runs around the wrong side.
    fn outward(&self, t: &[u32; 3]) -> f32 {
        let at = |i: u32| glam::Vec3::from(self.positions[i as usize]);
        let normal = |i: u32| glam::Vec3::from(self.normals[i as usize]);
        let [a, b, c] = t.map(at);
        (b - a).cross(c - a).dot(t.iter().map(|&i| normal(i)).sum())
    }

    /// Turns the triangles that look inwards by the vertices' normals: the
    /// shader takes a face's side from the way its corners run, as in glTF.
    pub(crate) fn face_outwards(&mut self) {
        for k in 0..self.indices.len() / 3 {
            let t = [0, 1, 2].map(|i| self.indices[3 * k + i]);
            if self.outward(&t) < 0.0 {
                self.indices.swap(3 * k + 1, 3 * k + 2);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn inside_out(&self) -> usize {
        let triangles = self.indices.as_chunks::<3>().0;
        triangles.iter().filter(|t| self.outward(t) < 0.0).count()
    }
}

/// A glTF texture *use*. One image can supply several slots with different
/// UV sets, transforms, and transfer functions.
#[derive(Clone, Copy, Debug)]
pub struct TextureMap {
    pub index: usize,
    pub uv1: bool,
    /// Rows of offset + rotation * scale * uv.
    pub transform: [[f32; 3]; 2],
}

impl TextureMap {
    pub fn new(index: usize) -> Self {
        Self {
            index,
            uv1: false,
            transform: [[1., 0., 0.], [0., 1., 0.]],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    Opaque,
    Mask(f32),
    Blend,
    /// OBJ and generated geometry can carry opacity without a glTF mode.
    Auto,
}

/// Named colours on the asset, shared by every instance and renderer.
pub const PAINT_NAMES: [&str; 2] = ["01  车漆", "02  顶漆"];
pub const PAINT_ATTRS: [&str; 2] = ["model:body_color", "model:roof_color"];
#[derive(Clone, Copy, Debug, Hash, Default, PartialEq, Eq)]
pub struct Paint([Option<[u32; 3]>; 2]);

impl Paint {
    pub fn from_asset(asset: &bae_model::PrimView<'_>) -> Self {
        Self::from_srgb(PAINT_ATTRS.map(|attr| {
            let bae_model::Value::Color([r, g, b, _]) = asset.value(attr)? else {
                return None;
            };
            Some([*r, *g, *b])
        }))
    }
    pub(crate) fn from_srgb(values: [Option<[f64; 3]>; 2]) -> Self {
        Self(values.map(|rgb| rgb.map(|rgb| rgb.map(|c| shapes::srgb(c as f32).to_bits()))))
    }
    pub fn color(self, slot: usize) -> Option<[f32; 3]> {
        self.0[slot].map(|rgb| rgb.map(f32::from_bits))
    }
}

/// A metallic-roughness material (glTF's PBR model; OBJ materials map onto it).
#[derive(Clone, Debug)]
pub struct Material {
    pub paint_slot: Option<usize>,
    /// Linear RGBA.
    pub base_color: [f32; 4],
    pub base_texture: Option<TextureMap>,
    pub normal_texture: Option<TextureMap>,
    pub metallic_roughness_texture: Option<TextureMap>,
    pub emissive_texture: Option<TextureMap>,
    pub occlusion_texture: Option<TextureMap>,
    pub transmission_texture: Option<TextureMap>,
    pub normal_scale: f32,
    pub occlusion_strength: f32,
    pub transmission: f32,
    pub ior: f32,
    pub alpha_mode: AlphaMode,
    pub metallic: f32,
    pub roughness: f32,
    /// Linear RGB.
    pub emissive: [f32; 3],
    pub double_sided: bool,
    /// The vertices' colours are as they look, to be made linear in each
    /// pixel (FBX in AE); otherwise linear.
    pub srgb_colors: bool,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            paint_slot: None,
            base_color: [0.8, 0.8, 0.8, 1.0],
            base_texture: None,
            normal_texture: None,
            metallic_roughness_texture: None,
            emissive_texture: None,
            occlusion_texture: None,
            transmission_texture: None,
            normal_scale: 1.,
            occlusion_strength: 1.,
            transmission: 0.,
            ior: 1.5,
            alpha_mode: AlphaMode::Auto,
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0; 3],
            double_sided: true,
            srgb_colors: false,
        }
    }
}

/// A decoded texture.
#[derive(Debug)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Texture {
    /// Its pixel at `x`, `y` of a picture of `width` × `height`.
    fn scaled(&self, x: u32, y: u32, width: u32, height: u32) -> [u8; 4] {
        let to = |v: u32, of: u32, size: u32| {
            (u64::from(v) * u64::from(size) / u64::from(of.max(1))) as usize
        };
        let at = to(y, height, self.height) * self.width as usize + to(x, width, self.width);
        self.rgba
            .as_chunks::<4>()
            .0
            .get(at)
            .copied()
            .unwrap_or([255; 4])
    }
}

/// The Anchor Point AE gives a new layer of the model at `path`.
pub fn anchor_of(path: &Path) -> Option<[f64; 3]> {
    probe(path, None).ok()?.anchor
}

/// What an import wants to know of a model file.
#[derive(Clone, Debug, Default)]
pub struct Probe {
    /// The Anchor Point: the middle of its box in the layer's space
    /// ([`Model::layer_point`]), or the origin of the file's only top node.
    pub anchor: Option<[f64; 3]>,
    /// That node's transform, which goes to the layer.
    pub placement: Option<Placement>,
    /// Its animations: names and lengths in seconds.
    pub clips: Vec<(String, f64)>,
    pub left_out: LeftOut,
}

/// Looks into the model file at `path`, which is about to be used: a changed
/// one will be read again. Of a glTF the JSON is enough, of an OBJ its
/// vertices (files up to 64 MB). `pictures`: see [`ModelFile::pictures`]. The error
/// says why it cannot be read.
pub fn probe(path: &Path, pictures: Option<&Path>) -> Result<Probe, String> {
    refresh(path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let at = |c: [f64; 3]| Some(c.map(|v| v * UNIT_PIXELS + 0.0));
    let quick = match ext.as_deref() {
        Some("glb" | "gltf") => gltf::probe(path, pictures)?,
        Some("obj") => obj::quick_bounds(path).map(|bounds| gltf::Quick {
            bounds,
            clips: Vec::new(),
            missing: Vec::new(),
            top: None,
        }),
        _ => None,
    };
    if let Some(quick) = quick {
        let [lo, hi] = quick.bounds;
        let c = [0, 1, 2].map(|k| f64::from((lo[k] + hi[k]) / 2.0));
        let placement = quick.top.and_then(Placement::of);
        return Ok(Probe {
            anchor: match placement {
                Some(_) => Some([0.0; 3]),
                None => at([c[0], -c[1], -c[2]]),
            },
            placement,
            clips: quick.clips,
            left_out: LeftOut {
                pictures: quick.missing,
                ..LeftOut::default()
            },
        });
    }
    if !matches!(ext.as_deref(), Some("glb" | "gltf" | "fbx")) {
        return Ok(Probe::default());
    }
    // The whole file has to be read for it; it is drawn right after.
    let file = ModelFile {
        pictures: pictures.map(Path::to_owned),
        top: TopNode::InLayer,
        ..path.into()
    };
    match get_file(&file, true) {
        State::Ready(m) => Ok(Probe {
            anchor: match m.placement {
                Some(_) => Some([0.0; 3]),
                None => at(m.centre.map(f64::from)),
            },
            placement: m.placement,
            clips: (m.motion.iter().flat_map(|m| &m.clips))
                .map(|c| (c.name.clone(), f64::from(c.seconds)))
                .collect(),
            left_out: m.left_out.clone(),
        }),
        State::Failed(e) => Err(e),
        State::Loading => Ok(Probe::default()),
    }
}

/// Whether `path` names a model file this module reads.
pub fn is_model_file(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("glb" | "gltf" | "obj" | "fbx")
    )
}

/// Reads a model file (blocking).
pub fn load(path: &Path) -> Result<Model, String> {
    load_file(&path.into())
}

/// [`load`] for a file of a project.
pub fn load_file(file: &ModelFile) -> Result<Model, String> {
    let (path, pictures) = (file.path.as_path(), file.pictures.as_deref());
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mut model = match ext.as_str() {
        "glb" | "gltf" => gltf::load(path, pictures)?,
        "obj" => obj::load(path, pictures)?,
        "fbx" => fbx::load(path, pictures)?,
        _ => return Err(format!("{}: not a 3D model", path.display())),
    };
    let back = match file.top {
        TopNode::InLayer => model.leave_top_out(),
        TopNode::InModel => glam::Mat4::IDENTITY,
    };
    model.normalize(back);
    Ok(model)
}

impl Model {
    /// Takes the transform of the file's only top node out of it. Returns what
    /// that did to all of it.
    fn leave_top_out(&mut self) -> glam::Mat4 {
        self.placement = self.top.and_then(Placement::of);
        let top = self.top.filter(|_| self.placement.is_some());
        let Some(back) = top.map(|t| t.inverse()) else {
            return glam::Mat4::IDENTITY;
        };
        for part in &mut self.parts {
            part.placed(&back);
        }
        for world in (self.cameras.iter_mut().map(|c| &mut c.world))
            .chain(self.lights.iter_mut().map(|l| &mut l.world))
        {
            *world = back * *world;
        }
        back
    }

    /// AE's axes (glTF and OBJ are y-up with z toward the viewer: a half turn
    /// about x), centred on the bounding box and scaled to a largest side of
    /// 1; normals filled in where the file has none.
    /// `back`: what [`Self::leave_top_out`] did.
    fn normalize(&mut self, back: glam::Mat4) {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for part in &mut self.parts {
            for p in &mut part.positions {
                *p = [p[0], -p[1], -p[2]];
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
            for n in &mut part.normals {
                *n = [n[0], -n[1], -n[2]];
            }
            for t in &mut part.tangents {
                *t = [t[0], -t[1], -t[2], t[3]];
            }
            part.complete(&self.materials);
        }
        if lo[0] > hi[0] {
            return;
        }
        self.bounds_cache = Default::default();
        let centre = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
        let size = (0..3)
            .map(|k| hi[k] - lo[k])
            .fold(0.0f32, f32::max)
            .max(1e-9);
        self.centre = centre;
        self.size = size;
        for part in &mut self.parts {
            for p in &mut part.positions {
                *p = [0, 1, 2].map(|k| (p[k] - centre[k]) / size);
            }
        }
        if let Some(motion) = &mut self.motion {
            use glam::{Mat4, Vec3};
            motion.to_model = Mat4::from_scale(Vec3::splat(1.0 / size))
                * Mat4::from_translation(-Vec3::from(centre))
                * Mat4::from_scale(Vec3::new(1.0, -1.0, -1.0))
                * back;
        }
    }
}

/// Per-vertex normals averaged over the triangles around each vertex.
fn smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0f32; 3]; positions.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions[i as usize]);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for &i in t {
            let m = &mut normals[i as usize];
            for k in 0..3 {
                m[k] += n[k];
            }
        }
    }
    for n in &mut normals {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 0.0 {
            *n = n.map(|v| v / len);
        } else {
            *n = [0.0, 0.0, -1.0];
        }
    }
    normals
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A picture a model names: where `name` says from the model's `folder`, else
/// by its file name alone, in `pictures` (the folder the user gave), beside
/// the model and in the folders programs use.
fn find_picture(
    folder: &Path,
    pictures: Option<&Path>,
    model: &str,
    name: &str,
) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let last = name.rsplit('/').next().filter(|n| !n.is_empty())?;
    let own = format!("{model}.fbm");
    let around = ["", &own, "textures", "Textures", "tex", "maps", "images"];
    let given = pictures.map(|p| p.join(last));
    std::iter::once(folder.join(&name))
        .chain(given)
        .chain(around.iter().map(|d| folder.join(d).join(last)))
        .find(|p| p.is_file())
}

/// Decodes a PNG, JPEG, BMP, TGA, TIFF, WebP or HDR texture.
fn decode_texture(bytes: &[u8]) -> Result<Texture, String> {
    // Each format by its own decoder: `image::load_from_memory` would bring every one of them
    // into the program once more, beside those of bae-media.
    #[cfg(feature = "media")]
    if let Some(decoded) = bae_media::still::rgba8(bytes) {
        let (width, height, rgba) = decoded.map_err(|e| e.to_string())?;
        return Ok(Texture {
            width,
            height,
            rgba,
        });
    }
    use image::{DynamicImage, ImageFormat, codecs};
    let input = std::io::Cursor::new(bytes);
    let image = match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => {
            codecs::png::PngDecoder::new(input).and_then(DynamicImage::from_decoder)
        }
        Ok(ImageFormat::Bmp) => {
            codecs::bmp::BmpDecoder::new(input).and_then(DynamicImage::from_decoder)
        }
        Ok(ImageFormat::Hdr) => {
            codecs::hdr::HdrDecoder::new(input).and_then(DynamicImage::from_decoder)
        }
        #[cfg(not(feature = "media"))]
        Ok(ImageFormat::Jpeg) => {
            codecs::jpeg::JpegDecoder::new(input).and_then(DynamicImage::from_decoder)
        }
        // A TGA does not say what it is: what is nothing else.
        _ => codecs::tga::TgaDecoder::new(input).and_then(DynamicImage::from_decoder),
    }
    .map_err(|e| e.to_string())?
    .to_rgba8();
    Ok(Texture {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

/// A model of the shared cache.
#[derive(Clone, Debug)]
pub enum State {
    Ready(Arc<Model>),
    Loading,
    Failed(String),
}

/// A model file as a project names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ModelFile {
    pub path: PathBuf,
    /// Where to look for its pictures that are not beside it.
    pub pictures: Option<PathBuf>,
    /// How often the project had it replaced or reloaded
    /// ([`bae_model::asset::file_revision`]): each time it is read again.
    pub revision: i64,
    /// Whether the file's only top node is in the model.
    pub top: TopNode,
}

impl ModelFile {
    /// The file `path` of the item `asset`.
    pub fn of(asset: &bae_model::PrimView<'_>, path: PathBuf) -> Self {
        let folder = asset.value("model:pictures").and_then(|v| v.as_str());
        Self {
            path,
            pictures: folder.filter(|f| !f.is_empty()).map(PathBuf::from),
            revision: bae_model::asset::file_revision(asset),
            top: TopNode::of(asset),
        }
    }
}

impl From<&Path> for ModelFile {
    fn from(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            pictures: None,
            revision: 0,
            top: TopNode::default(),
        }
    }
}

/// The size and time of a file, to tell whether it changed.
type Stamp = Option<(u64, Option<std::time::SystemTime>)>;

fn stamp(path: &Path) -> Stamp {
    let data = std::fs::metadata(path).ok()?;
    Some((data.len(), data.modified().ok()))
}

struct Held {
    state: State,
    revision: i64,
    stamp: Stamp,
}

type Key = (PathBuf, Option<PathBuf>, TopNode);

#[derive(Default)]
struct Cache {
    models: Mutex<FxHashMap<Key, Held>>,
    loaded: Condvar,
}

fn cache() -> &'static Cache {
    static CACHE: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    CACHE.get_or_init(Cache::default)
}

/// Version of the model actually loaded, independent of which viewer resolved it.
pub(crate) fn loaded_stamp(file: &ModelFile) -> Stamp {
    let key = (file.path.clone(), file.pictures.clone(), file.top);
    cache()
        .models
        .lock()
        .unwrap()
        .get(&key)
        .and_then(|held| held.stamp)
}

/// The model at `path`: read once on a background thread and shared by
/// every renderer. `wait`: block until it is read (exports and the render
/// queue); otherwise `Loading` until then (viewers redraw when it is ready).
pub fn get(path: &Path, wait: bool) -> State {
    get_file(&path.into(), wait)
}

/// [`get`] for a file of a project.
pub fn get_file(file: &ModelFile, wait: bool) -> State {
    let shared = cache();
    let key: Key = (file.path.clone(), file.pictures.clone(), file.top);
    let mut models = shared.models.lock().unwrap();
    // Two projects can have it, each with a count of its own.
    let old = |held: &Held| {
        held.revision < file.revision
            || held.revision != file.revision && held.stamp != stamp(&file.path)
    };
    if models.get(&key).is_some_and(old) {
        models.remove(&key);
    }
    if !models.contains_key(&key) {
        let held = Held {
            state: State::Loading,
            revision: file.revision,
            stamp: stamp(&file.path),
        };
        models.insert(key.clone(), held);
        let owned = key.clone();
        let revision = file.revision;
        let done = move |key: &Key, state: State| {
            // Asked for again meanwhile: the later one stays.
            if let Some(held) = cache().models.lock().unwrap().get_mut(key)
                && held.revision == revision
            {
                held.state = state;
            }
            cache().loaded.notify_all();
        };
        let spawned = std::thread::Builder::new()
            .name("bae-model-load".into())
            .spawn(move || {
                done(&owned, read(&owned));
                bae_gpu::warm_up::request_redraw();
            });
        if spawned.is_err() {
            drop(models);
            let state = read(&key);
            done(&key, state.clone());
            return state;
        }
    }
    loop {
        let state = (models.get(&key)).map_or(State::Loading, |held| held.state.clone());
        if !wait || !matches!(state, State::Loading) {
            return state;
        }
        models = shared.loaded.wait(models).unwrap();
    }
}

/// Forgets the model at `path` if the file changed since it was read.
fn refresh(path: &Path) {
    let now = stamp(path);
    let same = |held: &Held| held.stamp == now || matches!(held.state, State::Loading);
    let mut models = cache().models.lock().unwrap();
    models.retain(|(p, ..), held| p != path || same(held));
}

/// Edit > Purge > All 3D Cache: forgets the models read from files and the
/// generated solids (extruded text and shapes, 3D shape layers); they are
/// made again when next drawn. Models still loading are kept. Returns how
/// many were dropped.
pub fn purge() -> usize {
    let mut models = cache().models.lock().unwrap();
    let before = models.len();
    models.retain(|_, held| matches!(held.state, State::Loading));
    let dropped = before - models.len();
    drop(models);
    bae_gpu::warm_up::request_redraw();
    dropped + extrude::purge()
}

/// AE's 3D cache: the size in bytes of the models read so far and of the
/// generated solids ([`purge`] empties it).
pub fn cache_bytes() -> u64 {
    let models: u64 = cache()
        .models
        .lock()
        .unwrap()
        .values()
        .map(|held| match &held.state {
            State::Ready(m) => m.byte_size(),
            _ => 0,
        })
        .sum();
    models + extrude::bytes()
}

fn read((path, pictures, top): &Key) -> State {
    let file = ModelFile {
        path: path.clone(),
        pictures: pictures.clone(),
        revision: 0,
        top: *top,
    };
    match load_file(&file) {
        Ok(model) => State::Ready(Arc::new(model)),
        Err(e) => State::Failed(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purging_the_3d_cache_reads_models_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tri.obj");
        std::fs::write(&path, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let State::Ready(first) = get(&path, true) else {
            panic!("the model did not load");
        };
        let size = first.byte_size();
        assert!(size >= 3 * 12 + 3 * 4, "{size}");
        assert!(cache_bytes() >= size);
        // Other tests share the cache: at least this model is dropped.
        assert!(purge() >= 1);
        let State::Ready(again) = get(&path, true) else {
            panic!("the model did not load again");
        };
        assert!(!Arc::ptr_eq(&first, &again), "read again from the file");
    }
}
