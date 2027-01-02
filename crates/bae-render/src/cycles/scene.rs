//! Translate an evaluated frame, including parent transforms and live edits.
//! The wire uses metres. Local mesh vertices stay in model space so copies
//! share both the upload and the Cycles acceleration structure.
use super::Settings;
use crate::{AssetFiles, Camera, model};
use bae_anim::{EvaluatedComp, EvaluatedLayer, LayerSource, LightType};
use bae_model::{PrimPath, Stage, Value};
use glam::{DMat4, DVec3};
use rustc_hash::{FxHashMap, FxHasher};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

const METRES: f64 = 0.01;

fn hash(value: impl Hash) -> u64 {
    let mut h = FxHasher::default();
    value.hash(&mut h);
    h.finish()
}

#[derive(Default, Hash, PartialEq, Eq)]
struct Fields(Vec<u8>);

impl Fields {
    fn int(&mut self, n: u32) {
        self.0.extend_from_slice(&n.to_le_bytes());
    }
    fn floats(&mut self, data: &[f32]) {
        self.0.extend_from_slice(bytemuck::cast_slice(data));
    }
    fn matrix(&mut self, transform: DMat4) {
        self.floats(&transform.transpose().as_mat4().to_cols_array()[..12]);
    }
    fn count(&mut self, count: u32) {
        self.0[..4].copy_from_slice(&count.to_le_bytes());
    }
}

struct Geometry {
    model: Arc<model::Model>,
    pose: Option<model::motion::Pose>,
    part: usize,
}

impl Geometry {
    fn write(&self, out: &mut Fields, index: u32) {
        let moving;
        let part = if let (Some(motion), Some(pose)) = (&self.model.motion, &self.pose) {
            let at = &pose.bodies[self.part];
            moving = motion.bodies[self.part].bent(&at.joints, &at.shapes);
            &moving
        } else {
            &self.model.parts[self.part]
        };
        out.int(index);
        out.int(part.positions.len() as u32);
        out.int((part.indices.len() / 3) as u32);
        out.0
            .extend_from_slice(bytemuck::cast_slice(&part.positions));
        out.0.extend_from_slice(bytemuck::cast_slice(&part.normals));
        out.0.extend_from_slice(bytemuck::cast_slice(&part.indices));
    }
}

/// A snapshot for a background renderer. No project references cross
/// the thread boundary, even when a model uses a clip or shape keys.
pub struct Scene {
    pub(crate) size: [u32; 2],
    pub(crate) frame: i64,
    pub(crate) samples: u32,
    pub(crate) key: u64,
    layout: u64,
    camera: Fields,
    external: Option<(PathBuf, Fields)>,
    paint: model::Paint,
    world: Fields,
    materials: Fields,
    geometry: Vec<Geometry>,
    objects: Fields,
    lights: Fields,
    pub(crate) layers: Vec<usize>,
}

fn color(v: Option<&Value>, fallback: [f32; 3]) -> [f32; 3] {
    if let Some(Value::Color([r, g, b, _])) = v {
        [*r as f32, *g as f32, *b as f32]
    } else {
        fallback
    }
}

fn asset(stage: &Stage, assets: &AssetFiles, l: &EvaluatedLayer) -> Option<PathBuf> {
    let LayerSource::Asset { asset, .. } = &l.source else {
        return None;
    };
    assets.file(&stage.prim(asset)?).ok().flatten()
}

fn axis_matrix(m: DMat4, camera: bool) -> DMat4 {
    let v = |axis: glam::DVec4| axis.truncate().normalize_or_zero().extend(0.);
    DMat4::from_cols(
        v(m.x_axis),
        v(m.y_axis) * if camera { -1. } else { 1. },
        v(m.z_axis) * if camera { 1. } else { -1. },
        (m.w_axis.truncate() * METRES).extend(1.),
    )
}

struct MeshLayer {
    model: Arc<model::Model>,
    playing: Option<crate::input::Playing>,
    matrix: DMat4,
    key: u64,
}

fn mesh_layer(
    stage: &Stage,
    assets: &AssetFiles,
    l: &EvaluatedLayer,
    wait: bool,
) -> Option<MeshLayer> {
    if let Some(shape) = &l.mesh {
        let model = model::shapes::cached(shape)?;
        // A material edit must not cause another geometry upload.
        let mut shape = shape.clone();
        shape.base_color = [0.; 4];
        shape.roughness = 0.;
        shape.metallic = 0.;
        shape.emission_color = [0.; 4];
        shape.emission_intensity = 0.;
        let mut h = FxHasher::default();
        model::shapes::hash_shape(&shape, &mut h);
        return Some(MeshLayer {
            model,
            playing: None,
            matrix: l.world_matrix,
            key: h.finish(),
        });
    }
    let LayerSource::Asset {
        asset: path,
        info,
        time,
    } = &l.source
    else {
        return None;
    };
    if info.kind != "model" {
        return None;
    }
    let file = model::ModelFile::of(&stage.prim(path)?, asset(stage, assets, l)?);
    let model::State::Ready(model) = model::get_file(&file, wait) else {
        return None;
    };
    let playing = crate::anim::playing(stage, l, *time);
    let key = hash((&file, model::loaded_stamp(&file), &playing));
    let matrix = l.world_matrix * model.layer_matrix();
    Some(MeshLayer {
        model,
        playing,
        matrix,
        key,
    })
}

pub fn enabled(stage: &Stage, comp: &PrimPath) -> bool {
    stage
        .prim(comp)
        .and_then(|p| p.value("cycles:enabled")?.as_bool())
        .unwrap_or(false)
}

/// Instance switches let an occlusion matte stay rasterized when the source
/// behind it is path traced in a different track.
pub fn selected(stage: &Stage, comp: &PrimPath, instance: Option<&PrimPath>) -> bool {
    instance
        .and_then(|path| stage.prim(path)?.value("cycles:enabled")?.as_bool())
        .unwrap_or_else(|| enabled(stage, comp))
}

impl Scene {
    pub fn evaluate(
        stage: &Stage,
        comp: &EvaluatedComp,
        camera: Camera,
        assets: &AssetFiles,
        wait: bool,
    ) -> Option<Arc<Self>> {
        let root = stage.prim(&comp.path)?;
        let mut sky = color(root.value("cycles:world"), [0.19, 0.21, 0.25]);
        let mut transparent = root
            .value("cycles:transparent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut hdr = None;
        let samples = root
            .value("cycles:samples")
            .and_then(Value::as_f64)
            .unwrap_or(32.)
            .clamp(1., 4096.) as u32;
        let mut scene = Scene {
            size: [comp.width, comp.height],
            frame: comp.frame_rate.time_to_frame(comp.time),
            samples,
            key: 0,
            layout: 0,
            camera: Fields::default(),
            external: None,
            paint: Default::default(),
            world: Fields::default(),
            materials: Fields::default(),
            geometry: Vec::new(),
            objects: Fields::default(),
            lights: Fields::default(),
            layers: Vec::new(),
        };
        scene.camera.matrix(axis_matrix(camera.world, true));
        let short = f64::from(comp.width.min(comp.height));
        scene
            .camera
            .floats(&[(2. * (short * 0.5 / camera.zoom.max(0.01)).atan()) as f32]);
        let mut layout = FxHasher::default();
        let mut shared = FxHashMap::default();
        let mut objects = 0;
        let mut lights = 0;
        scene.lights.int(0);
        scene.materials.int(0);
        scene.objects.int(0);
        for (index, l) in comp.layers.iter().enumerate().filter(|(_, l)| l.visible) {
            let prim = stage.prim(&l.path)?;
            let number = |key: &str, fallback: f32| {
                prim.value(key)
                    .and_then(Value::as_f64)
                    .map_or(fallback, |v| v as f32)
            };
            if let Some(light) = l.light {
                let mut rgb = [
                    light.color[0] as f32,
                    light.color[1] as f32,
                    light.color[2] as f32,
                ];
                let strength = (light.intensity as f32 / 100.).max(0.);
                let kind = match light.light_type {
                    LightType::Ambient => {
                        for i in 0..3 {
                            sky[i] += rgb[i] * strength;
                        }
                        continue;
                    }
                    LightType::Environment => {
                        hdr = light
                            .source
                            .and_then(|i| asset(stage, assets, comp.layers.get(i)?));
                        transparent = !light.background_visible;
                        continue;
                    }
                    _ if prim.value("cycles:area").and_then(Value::as_bool) == Some(true) => 3,
                    LightType::Point => 0,
                    LightType::Spot => 1,
                    LightType::Parallel => 2,
                };
                kind.hash(&mut layout);
                lights += 1;
                scene.lights.int(kind);
                let mut world = light.world_matrix;
                if kind == 3 {
                    let pos = world.w_axis.truncate();
                    if pos.distance_squared(light.point_of_interest) > 1e-8 {
                        world = DMat4::from_translation(pos)
                            * crate::camera::look_at(light.point_of_interest - pos);
                    }
                }
                scene.lights.matrix(axis_matrix(world, false));
                let power = number("cycles:power", if kind == 2 { 3. } else { 850. }) * strength;
                rgb.iter_mut().for_each(|c| *c *= power);
                scene.lights.floats(&rgb);
                scene.lights.floats(&[
                    number("cycles:width", if kind == 3 { 4. } else { 0.12 }),
                    number("cycles:height", 3.),
                    if kind == 2 {
                        0.009
                    } else {
                        (light.cone_angle as f32).to_radians()
                    },
                    (light.cone_feather as f32 * 0.01).clamp(0., 1.),
                ]);
                continue;
            }
            if l.opacity <= 0. {
                continue;
            }
            let Some(MeshLayer {
                model,
                playing,
                matrix,
                key: mesh_key,
            }) = mesh_layer(stage, assets, l, wait)
            else {
                continue;
            };
            // The converted package and the real-time GLB are siblings. The
            // latter uses layer coordinates (X, -Z, Y) and UNIT_PIXELS per metre.
            if let LayerSource::Asset { asset: path, .. } = &l.source
                && stage
                    .prim(path)?
                    .value("cycles:package")
                    .and_then(Value::as_bool)
                    == Some(true)
                && let Some(file) = asset(stage, assets, l)
                && let Some(folder) = file.parent()
                && l.world_matrix.determinant().abs() > 1e-12
            {
                let layer_to_blender = DMat4::from_cols(
                    glam::DVec4::X,
                    -glam::DVec4::Z,
                    glam::DVec4::Y,
                    glam::DVec4::W,
                ) * DMat4::from_scale(DVec3::splat(1. / model::UNIT_PIXELS));
                let local = layer_to_blender * l.world_matrix.inverse() * camera.world;
                let mut pose = axis_matrix(local, true);
                pose.w_axis = local.w_axis;
                let mut view = Fields::default();
                view.matrix(pose);
                view.0.extend_from_slice(&scene.camera.0[48..]);
                scene.external = Some((folder.join("scene.rim"), view));
            }
            let paint = if let LayerSource::Asset { asset, .. } = &l.source {
                model::Paint::from_asset(&stage.prim(asset)?)
            } else {
                model::Paint::default()
            };
            if scene.external.is_some() {
                scene.paint = paint;
            }
            let before = objects;
            for (part, p) in model.parts.iter().enumerate() {
                if p.indices.len() < 3
                    || !p.indices.len().is_multiple_of(3)
                    || p.positions.len() != p.normals.len()
                {
                    continue;
                }
                let m = model.materials.get(p.material)?;
                let mut base = m.base_color;
                if let Some(rgb) = m.paint_slot.and_then(|slot| paint.color(slot)) {
                    base[..3].copy_from_slice(&rgb);
                }
                base[3] *= l.opacity as f32;
                let transmission = number("cycles:transmission", m.transmission).clamp(0., 1.);
                let mut mat = Fields::default();
                mat.floats(&base);
                mat.floats(&[m.metallic, m.roughness, transmission, m.ior.max(1.01)]);
                mat.floats(&m.emissive);
                let id = *shared
                    .entry((mesh_key, part, hash(&mat)))
                    .or_insert_with(|| {
                        let id = scene.geometry.len() as u32;
                        let pose = model
                            .motion
                            .as_ref()
                            .zip(playing.as_ref())
                            .and_then(|(m, c)| c.pose(m));
                        scene.geometry.push(Geometry {
                            model: model.clone(),
                            pose,
                            part,
                        });
                        scene.materials.0.extend_from_slice(&mat.0);
                        id
                    });
                (mesh_key, part, id).hash(&mut layout);
                scene.objects.int(id);
                scene
                    .objects
                    .matrix(DMat4::from_scale(DVec3::splat(METRES)) * matrix);
                objects += 1;
            }
            if objects != before {
                scene.layers.push(index);
            }
        }
        if objects == 0 {
            return None;
        }
        // Whole-scene packages own all geometry and lights. A mixed scene
        // instead uses the normal incremental mesh path for every layer.
        if scene.layers.len() != 1 {
            scene.external = None;
        }
        scene.materials.count(scene.geometry.len() as u32);
        scene.lights.count(lights);
        scene.objects.count(objects);
        scene.world.floats(&sky);
        scene.world.int(u32::from(transparent));
        let hdr = hdr.filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("hdr") || e.eq_ignore_ascii_case("exr"))
        });
        let stamp = hdr.as_ref().and_then(|p| assets.stamp(p));
        let name = hdr.as_deref().and_then(|p| p.to_str()).unwrap_or("");
        scene.world.int(name.len() as u32);
        scene.world.0.extend_from_slice(name.as_bytes());
        scene.layout = layout.finish();
        scene.key = hash((
            scene.layout,
            &scene.external,
            scene.paint,
            stamp,
            &scene.camera,
            &scene.world,
            &scene.materials,
            &scene.lights,
            &scene.objects,
        ));
        Some(Arc::new(scene))
    }

    pub(super) fn packet(
        &self,
        prev: Option<&Self>,
        serial: u32,
        settings: Settings,
        capabilities: u32,
    ) -> Vec<u8> {
        let full = prev.is_none_or(|p| p.layout != self.layout);
        let mut flags = if settings.final_only { 64 } else { 0 };
        flags |= capabilities & 256;
        if settings.moving {
            flags |= capabilities & 1024;
        }
        let mut out = Fields::default();
        for n in [
            0,
            0,
            serial,
            settings.width,
            settings.height,
            settings.samples,
        ] {
            out.int(n)
        }
        // An older helper cannot tint an imported shader. Use our translated
        // GLB in that case, and reload the native scene on undo.
        let native = |s: &Self| {
            capabilities & 128 != 0
                && (capabilities & 512 != 0 || s.paint == model::Paint::default())
                && s.external.is_some()
        };
        if native(self)
            && let Some((path, camera)) = &self.external
        {
            let previous = prev.filter(|s| native(s)).and_then(|s| s.external.as_ref());
            if previous.is_none_or(|(p, _)| p != path) {
                flags |= 128;
                let name = path.to_string_lossy();
                out.int(name.len() as u32);
                out.0.extend_from_slice(name.as_bytes());
            }
            if flags & 128 != 0 || previous.is_none_or(|(_, view)| view != camera) {
                flags |= 1;
                out.0.extend_from_slice(&camera.0);
            }
            let previous_color = if flags & 128 != 0 {
                model::Paint::default()
            } else {
                prev.map(|p| p.paint).unwrap_or_default()
            };
            if capabilities & 512 != 0 && self.paint != previous_color {
                flags |= 512;
                out.int(
                    (0..model::PAINT_NAMES.len())
                        .filter(|&i| self.paint.color(i).is_some())
                        .count() as u32,
                );
                for (i, name) in model::PAINT_NAMES.iter().enumerate() {
                    if let Some(rgb) = self.paint.color(i) {
                        out.int(name.len() as u32);
                        out.0.extend_from_slice(name.as_bytes());
                        out.floats(&rgb);
                    }
                }
            }
        } else {
            let full = full || prev.is_some_and(native);
            fn fields(s: &Scene) -> [&Fields; 5] {
                [&s.camera, &s.world, &s.materials, &s.objects, &s.lights]
            }
            let last = fields(prev.unwrap_or(self));
            for (i, f) in fields(self).into_iter().enumerate() {
                if full && i == 3 {
                    flags |= 8;
                    out.int(self.geometry.len() as u32);
                    for (id, m) in self.geometry.iter().enumerate() {
                        m.write(&mut out, id as u32)
                    }
                }
                if full || f != last[i] {
                    flags |= [1u32, 2, 4, 16, 32][i];
                    out.0.extend_from_slice(&f.0);
                }
            }
        }
        out.count((out.0.len() - 4) as u32);
        out.0[4..8].copy_from_slice(&flags.to_le_bytes());
        out.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_paint_is_incremental_and_can_be_reverted() {
        let (stage, ec, camera) = super::super::tests::walkthrough();
        let package = || {
            let mut s =
                Scene::evaluate(&stage, &ec, camera, &AssetFiles::open(None), true).unwrap();
            Arc::get_mut(&mut s).unwrap().external =
                Some(("scene.rim".into(), Fields(vec![0; 52])));
            s
        };
        let original = package();
        let mut painted = package();
        Arc::get_mut(&mut painted).unwrap().paint =
            model::Paint::from_srgb([Some([0.5, 0., 1.]), None]);
        let quick = Settings::preview(&painted, true);
        let bytes = painted.packet(Some(&original), 9, quick, 2047);
        let word =
            |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(word(&bytes, 4), 64 | 256 | 512 | 1024);
        assert_eq!(word(&bytes, 24), 1);
        let n = word(&bytes, 28) as usize;
        assert_eq!(&bytes[32..32 + n], "01  车漆".as_bytes());
        assert_eq!(bytes.len(), 32 + n + 12);
        assert!((f32::from_bits(word(&bytes, 32 + n)) - 0.21404114).abs() < 0.00001);
        assert_eq!(word(&bytes, 32 + n + 8), 1f32.to_bits());
        let next = painted.packet(Some(&painted), 10, quick, 2047);
        assert_eq!(next.len(), 24);
        let undo = original.packet(Some(&painted), 11, quick, 2047);
        assert_eq!(undo.len(), 28);
        assert_eq!(word(&undo, 24), 0);
        let old = original.packet(Some(&original), 12, quick, 511);
        assert_eq!(word(&old, 4), 64 | 256);
    }
}
