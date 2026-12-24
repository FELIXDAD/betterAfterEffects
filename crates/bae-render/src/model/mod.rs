//! 3D model layers (AE's Advanced 3D: imported glTF / GLB / OBJ models): the
//! models read from disk ([`gltf`], [`obj`]) into one triangle list per
//! material, in AE's comp axes (x right, y down, z away from the viewer),
//! centred on the origin and scaled to a unit size (the layer places them at
//! AE's size, [`UNIT_PIXELS`] per model unit). glTF cameras and lights are
//! kept for Layer > Camera / Light > Create … from 3D Model.
//! Files load on a background thread ([`get`]); a viewer frame waits for
//! nothing (it is incomplete until the model is there).

pub mod extrude;
mod gltf;
mod obj;
pub mod shapes;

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
    /// Where the file's top node stands, if it has only one.
    pub(crate) top: Option<glam::Mat4>,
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
        let parts: usize = self
            .parts
            .iter()
            .map(|p| {
                size_of_val(p.positions.as_slice())
                    + size_of_val(p.normals.as_slice())
                    + size_of_val(p.uvs.as_slice())
                    + size_of_val(p.uvs1.as_slice())
                    + size_of_val(p.tangents.as_slice())
                    + size_of_val(p.colors.as_slice())
                    + size_of_val(p.indices.as_slice())
            })
            .sum();
        let textures: usize = self.textures.iter().map(|t| t.rgba.len()).sum();
        (parts + textures) as u64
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

    /// The 8 corners of [`Self::bounds`], in comp space by `matrix`.
    pub fn corners(&self, matrix: &glam::DMat4) -> [glam::DVec3; 8] {
        let [lo, hi] = self.bounds();
        std::array::from_fn(|k| {
            matrix.transform_point3(glam::DVec3::new(
                f64::from(if k & 1 == 0 { lo[0] } else { hi[0] }),
                f64::from(if k & 2 == 0 { lo[1] } else { hi[1] }),
                f64::from(if k & 4 == 0 { lo[2] } else { hi[2] }),
            ))
        })
    }
}

/// Triangles sharing a material.
#[derive(Debug, Default)]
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

/// A metallic-roughness material (glTF's PBR model; OBJ materials map onto it).
#[derive(Clone, Debug)]
pub struct Material {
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
}

impl Default for Material {
    fn default() -> Self {
        Self {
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

/// Where AE puts a new layer of a model.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Probe {
    /// The Anchor Point: the middle of its box in the layer's space
    /// ([`Model::layer_point`]), or the origin of the file's only top node.
    pub anchor: Option<[f64; 3]>,
    /// That node's transform, which goes to the layer.
    pub placement: Option<Placement>,
}

/// The Anchor Point AE gives a new layer of the model at `path`.
pub fn anchor_of(path: &Path) -> Option<[f64; 3]> {
    probe(path).ok()?.anchor
}

/// Looks at a model file, cheaply (glTF: the JSON's nodes and accessor
/// bounds; OBJ: its vertices, files up to 64 MB). The error is the name of a
/// codec BAE does not have.
pub fn probe(path: &Path) -> Result<Probe, &'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let (bounds, top) = match ext.as_deref() {
        Some("glb" | "gltf") => gltf::probe(path)?,
        Some("obj") => (obj::quick_bounds(path), None),
        _ => (None, None),
    };
    if let Some(placement) = top.and_then(Placement::of) {
        return Ok(Probe {
            anchor: Some([0.0; 3]),
            placement: Some(placement),
        });
    }
    let anchor = bounds.map(|[lo, hi]| {
        let c = [0, 1, 2].map(|k| f64::from((lo[k] + hi[k]) / 2.0));
        [c[0], -c[1], -c[2]].map(|v| v * UNIT_PIXELS + 0.0)
    });
    Ok(Probe {
        anchor,
        placement: None,
    })
}

/// Whether `path` names a model file this module reads.
pub fn is_model_file(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("glb" | "gltf" | "obj")
    )
}

/// Reads a model file (blocking).
pub fn load(path: &Path, top: TopNode) -> Result<Model, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mut model = match ext.as_str() {
        "glb" | "gltf" => gltf::load(path)?,
        "obj" => obj::load(path)?,
        _ => return Err(format!("{}: not a 3D model", path.display())),
    };
    if top == TopNode::InLayer {
        model.leave_top_out();
    }
    model.normalize();
    Ok(model)
}

impl Model {
    /// Takes the transform of the file's only top node out of it.
    fn leave_top_out(&mut self) {
        let top = self.top.filter(|t| Placement::of(*t).is_some());
        let Some(back) = top.map(|t| t.inverse()) else {
            return;
        };
        let turn = glam::Mat3::from_mat4(back).inverse().transpose();
        let mirrored = back.determinant() < 0.0;
        for part in &mut self.parts {
            for p in &mut part.positions {
                *p = back.transform_point3((*p).into()).to_array();
            }
            for n in &mut part.normals {
                *n = (turn * glam::Vec3::from(*n)).normalize_or_zero().to_array();
            }
            for t in &mut part.tangents {
                let along = glam::Vec3::new(t[0], t[1], t[2]);
                let [x, y, z] = back.transform_vector3(along).normalize_or_zero().to_array();
                *t = [x, y, z, if mirrored { -t[3] } else { t[3] }];
            }
            if mirrored {
                for t in part.indices.as_chunks_mut::<3>().0 {
                    t.swap(1, 2);
                }
            }
        }
        for world in (self.cameras.iter_mut().map(|c| &mut c.world))
            .chain(self.lights.iter_mut().map(|l| &mut l.world))
        {
            *world = back * *world;
        }
    }

    /// AE's axes (glTF and OBJ are y-up with z toward the viewer: a half turn
    /// about x), centred on the bounding box and scaled to a largest side of
    /// 1; normals filled in where the file has none.
    fn normalize(&mut self) {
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
            if part.normals.len() != part.positions.len() {
                part.normals = smooth_normals(&part.positions, &part.indices);
            }
            if part.uvs.len() != part.positions.len() {
                part.uvs = vec![[0.0; 2]; part.positions.len()];
            }
            if part.tangents.is_empty()
                && let Some(map) = self.materials[part.material].normal_texture
            {
                part.tangents = gltf::tangents(part, map);
            }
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

/// Decodes a PNG or JPEG texture.
fn decode_texture(bytes: &[u8]) -> Result<Texture, String> {
    let image = image::load_from_memory(bytes)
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

#[derive(Default)]
struct Cache {
    models: Mutex<FxHashMap<(PathBuf, TopNode), State>>,
    loaded: Condvar,
}

fn cache() -> &'static Cache {
    static CACHE: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    CACHE.get_or_init(Cache::default)
}

/// The model at `path`: read once on a background thread and shared by
/// every renderer. `wait`: block until it is read (exports and the render
/// queue); otherwise `Loading` until then (viewers redraw when it is ready).
pub fn get(path: &Path, top: TopNode, wait: bool) -> State {
    let shared = cache();
    let key = (path.to_owned(), top);
    let mut models = shared.models.lock().unwrap();
    if !models.contains_key(&key) {
        models.insert(key.clone(), State::Loading);
        let owned = key.clone();
        let spawned = std::thread::Builder::new()
            .name("bae-model-load".into())
            .spawn(move || {
                let state = read(&owned.0, top);
                cache().models.lock().unwrap().insert(owned, state);
                cache().loaded.notify_all();
                bae_gpu::warm_up::request_redraw();
            });
        if spawned.is_err() {
            drop(models);
            let state = read(path, top);
            shared.models.lock().unwrap().insert(key, state.clone());
            return state;
        }
    }
    loop {
        let state = models.get(&key).cloned().unwrap_or(State::Loading);
        if !wait || !matches!(state, State::Loading) {
            return state;
        }
        models = shared.loaded.wait(models).unwrap();
    }
}

/// Edit > Purge > All 3D Cache: forgets the models read from files and the
/// generated solids (extruded text and shapes, 3D shape layers); they are
/// made again when next drawn. Models still loading are kept. Returns how
/// many were dropped.
pub fn purge() -> usize {
    let mut models = cache().models.lock().unwrap();
    let before = models.len();
    models.retain(|_, state| matches!(state, State::Loading));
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
        .map(|s| match s {
            State::Ready(m) => m.byte_size(),
            _ => 0,
        })
        .sum();
    models + extrude::bytes()
}

fn read(path: &Path, top: TopNode) -> State {
    match load(path, top) {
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
        let State::Ready(first) = get(&path, TopNode::InModel, true) else {
            panic!("the model did not load");
        };
        let size = first.byte_size();
        assert!(size >= 3 * 12 + 3 * 4, "{size}");
        assert!(cache_bytes() >= size);
        // Other tests share the cache: at least this model is dropped.
        assert!(purge() >= 1);
        let State::Ready(again) = get(&path, TopNode::InModel, true) else {
            panic!("the model did not load again");
        };
        assert!(!Arc::ptr_eq(&first, &again), "read again from the file");
    }
}
