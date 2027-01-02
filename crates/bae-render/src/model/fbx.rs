//! FBX (binary and ASCII, any version) through ufbx: the meshes with their
//! nodes, materials and pictures, bones, shape keys and animation stacks,
//! turned into the same [`Model`] as glTF. Units and axes are the file's own:
//! ufbx turns them into metres, y up, as AE does (one metre is
//! [`super::UNIT_PIXELS`] pixels, measured in AE 26.2.1).

use std::path::{Path, PathBuf};

use glam::{Mat4, Quat, Vec3};
use rustc_hash::FxHashMap;

use super::motion::{Body, Clip, Ease, Joint, Motion, Node, Place, Pull, Shape, Target, Track};
use super::{AlphaMode, LeftOut, Material, Model, Part, Texture, TextureMap};

/// The rate animation is sampled at where its curves are not straight.
const BAKE_RATE: f64 = 30.0;

pub(super) fn load(path: &Path, pictures: Option<&Path>) -> Result<Model, String> {
    let scene = open(path)?;
    let pictures_read = pictures_of(&scene, path, pictures);
    let mut reader = Reader {
        scene: &scene,
        pictures: pictures_read,
        textures: Vec::new(),
        read: FxHashMap::default(),
        missing: Vec::new(),
        second_uv: second_uvs(&scene),
    };
    let mut materials: Vec<Material> = (&scene.materials)
        .into_iter()
        .map(|m| reader.material(m))
        .collect();
    // Faces without a material.
    materials.push(Material::default());
    let motion = motion(&scene, materials.len() - 1)?;
    let left_out = LeftOut {
        cameras: scene.cameras.len(),
        lights: scene.lights.len(),
        curves: scene.line_curves.len()
            + scene.nurbs_curves.len()
            + scene.nurbs_surfaces.len()
            + scene.nurbs_trim_surfaces.len(),
        pictures: reader.missing,
    };
    let textures = reader.textures;
    Ok(Model {
        top: top_node(&scene),
        ..Model::moving(motion, materials, textures, left_out)
    })
}

fn open(path: &Path) -> Result<ufbx::SceneRoot, String> {
    let name = path.to_str().ok_or("FBX: the file's name is not text")?;
    let size = std::fs::metadata(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .len();
    // What a broken file may ask for at most.
    let limit = usize::try_from(size.saturating_mul(64))
        .unwrap_or(usize::MAX)
        .saturating_add(256 << 20)
        .min(8 << 30);
    let room = || ufbx::AllocatorOpts {
        memory_limit: limit,
        ..Default::default()
    };
    let options = ufbx::LoadOpts {
        temp_allocator: room(),
        result_allocator: room(),
        target_axes: ufbx::CoordinateAxes::right_handed_y_up(),
        target_unit_meters: 1.0,
        space_conversion: ufbx::SpaceConversion::AdjustTransforms,
        // Nodes that do not pass their scale on get a helper node, so that
        // every world matrix is its parent's times its own.
        inherit_mode_handling: ufbx::InheritModeHandling::HelperNodes,
        normalize_normals: true,
        clean_skin_weights: true,
        use_blender_pbr_material: true,
        file_format: ufbx::FileFormat::Fbx,
        ..Default::default()
    };
    ufbx::load_file(name, options).map_err(|e| match e.type_ {
        ufbx::ErrorType::UnrecognizedFileFormat => "FBX: not an FBX file".to_owned(),
        _ => format!("FBX: {}", &*e.description),
    })
}

/// The transform of the only node at the top, in metres and with y up; its
/// scale is without the file's unit, as AE has it.
fn top_node(scene: &ufbx::Scene) -> Option<Mat4> {
    let top = &scene.root_node.children;
    let one = top.first().filter(|_| top.len() == 1)?;
    let unit = scene.settings.original_unit_meters as f32;
    let unit = if unit > 0.0 { unit } else { 1.0 };
    Some(matrix(&one.node_to_world) * Mat4::from_scale(Vec3::splat(1.0 / unit)))
}

fn vec3(v: ufbx::Vec3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

fn quat(q: ufbx::Quat) -> Quat {
    Quat::from_xyzw(q.x as f32, q.y as f32, q.z as f32, q.w as f32)
}

fn matrix(m: &ufbx::Matrix) -> Mat4 {
    Mat4::from_cols_array(
        &[
            m.m00, m.m10, m.m20, 0.0, m.m01, m.m11, m.m21, 0.0, m.m02, m.m12, m.m22, 0.0, m.m03,
            m.m13, m.m23, 1.0,
        ]
        .map(|v| v as f32),
    )
}

fn finite(v: [f32; 3]) -> [f32; 3] {
    v.map(|x| if x.is_finite() { x } else { 0.0 })
}

/// The nodes, meshes, bones, shape keys and clips. `plain`: the material of
/// faces without one.
fn motion(scene: &ufbx::Scene, plain: usize) -> Result<Motion, String> {
    // Parents first.
    let mut order: Vec<&ufbx::Node> = (&scene.nodes).into_iter().collect();
    order.sort_by_key(|n| n.node_depth);
    let mut place = vec![0; order.len()];
    for (k, n) in order.iter().enumerate() {
        place[n.element.typed_id as usize] = k;
    }
    let mut out = Motion::default();
    for n in &order {
        let t = &n.local_transform;
        out.nodes.push(Node {
            parent: n
                .parent
                .as_ref()
                .map(|p| place[p.element.typed_id as usize]),
            rest: Place {
                translation: vec3(t.translation),
                rotation: quat(t.rotation),
                scale: vec3(t.scale),
                matrix: None,
            },
        });
    }
    out.weights = (&scene.blend_channels)
        .into_iter()
        .map(|c| c.weight as f32)
        .collect();
    let mut corners = Corners::default();
    for (k, node) in order.iter().enumerate() {
        if let Some(mesh) = node.mesh.as_deref().filter(|_| node.visible) {
            corners.bodies(mesh, node, k, &place, plain, &mut out.bodies)?;
        }
    }
    if out.bodies.is_empty() {
        return Err("FBX: no meshes in the file".into());
    }
    for stack in &scene.anim_stacks {
        if let Some(clip) = clip(scene, stack, &place) {
            out.add_clip(clip);
        }
    }
    Ok(out)
}

fn clip(scene: &ufbx::Scene, stack: &ufbx::AnimStack, place: &[usize]) -> Option<Clip> {
    let options = ufbx::BakeOpts {
        trim_start_time: true,
        resample_rate: BAKE_RATE,
        maximum_sample_rate: 60.0,
        key_reduction_enabled: true,
        ..Default::default()
    };
    let baked = ufbx::bake_anim(scene, &stack.anim, options).ok()?;
    let mut tracks = Vec::new();
    let mut add = |target, keys: &[ufbx::BakedVec3], still: bool, scale: f32| {
        let keys = &keys[..if still { keys.len().min(1) } else { keys.len() }];
        let width = Target::width(target);
        tracks.push(Track {
            target,
            times: keys.iter().map(|k| k.time as f32).collect(),
            values: keys
                .iter()
                .flat_map(|k| (vec3(k.value) * scale).to_array().into_iter().take(width))
                .collect(),
            ease: Ease::Linear,
        });
    };
    let mut turns = Vec::new();
    for n in &baked.nodes {
        let node = *place.get(n.typed_id as usize)?;
        let still = n.constant_translation;
        add(Target::Translation(node), &n.translation_keys, still, 1.0);
        add(Target::Scale(node), &n.scale_keys, n.constant_scale, 1.0);
        let keys: &[ufbx::BakedQuat] = &n.rotation_keys;
        let keys = &keys[..if n.constant_rotation {
            keys.len().min(1)
        } else {
            keys.len()
        }];
        turns.push(Track {
            target: Target::Rotation(node),
            times: keys.iter().map(|k| k.time as f32).collect(),
            values: keys.iter().flat_map(|k| quat(k.value).to_array()).collect(),
            ease: Ease::Linear,
        });
    }
    for element in &baked.elements {
        let channel = scene
            .elements
            .get(element.element_id as usize)
            .and_then(|e| ufbx::as_blend_channel(e));
        let Some(channel) = channel else { continue };
        let first = channel.element.typed_id as usize;
        for prop in &element.props {
            if &*prop.name == "DeformPercent" {
                let target = Target::Weights { first, count: 1 };
                add(target, &prop.keys, prop.constant_value, 0.01);
            }
        }
    }
    tracks.extend(turns);
    Some(Clip {
        name: stack.element.name.to_string(),
        seconds: baked.playback_duration.max(0.0) as f32,
        tracks,
    })
}

/// Turns the corners of faces into vertices, each once.
#[derive(Default)]
struct Corners {
    /// Per vertex of the mesh: the last vertex made of it.
    last: Vec<u32>,
}

const NONE: u32 = u32::MAX;

impl Corners {
    /// The parts of `mesh` at node `at`, one per material.
    fn bodies(
        &mut self,
        mesh: &ufbx::Mesh,
        node: &ufbx::Node,
        at: usize,
        place: &[usize],
        plain: usize,
        out: &mut Vec<Body>,
    ) -> Result<(), String> {
        let count = mesh.num_vertices;
        self.last.clear();
        self.last.resize(count, NONE);
        let uv1 = mesh.uv_sets.get(1).map(|s| &s.vertex_uv);
        let smooth = match mesh.vertex_normal.exists {
            true => Vec::new(),
            false => smooth(mesh),
        };
        let mut triangles = vec![0u32; mesh.max_face_triangles * 3];
        // The file's own order of materials; a mesh without any has one part.
        for part in &mesh.material_parts {
            if part.num_triangles == 0 {
                continue;
            }
            let own = |list: &ufbx::RefList<ufbx::Material>| {
                let m = list.get(part.index as usize)?;
                Some(m.element.typed_id as usize)
            };
            let mut made = Part {
                material: own(&node.materials)
                    .or_else(|| own(&mesh.materials))
                    .unwrap_or(plain),
                ..Part::default()
            };
            // The mesh's vertex each new vertex comes from, and the one made
            // of the same before it.
            let mut from: Vec<u32> = Vec::new();
            let mut before: Vec<u32> = Vec::new();
            made.indices.reserve(part.num_triangles * 3);
            for &f in &part.face_indices {
                let Some(&face) = mesh.faces.get(f as usize) else {
                    continue;
                };
                if face.num_indices < 3 || mesh.face_hole.get(f as usize) == Some(&true) {
                    continue;
                }
                let n = mesh.triangulate_face(&mut triangles, face) as usize;
                for &corner in &triangles[..n * 3] {
                    let c = corner as usize;
                    let v = mesh.vertex_indices[c];
                    let normal = if mesh.vertex_normal.exists {
                        finite(vec3(mesh.vertex_normal[c]).to_array())
                    } else {
                        smooth[v as usize]
                    };
                    let flip = |uv: &ufbx::VertexVec2| {
                        let p = uv[c];
                        [p.x as f32, 1.0 - p.y as f32]
                    };
                    let uv = if mesh.vertex_uv.exists {
                        flip(&mesh.vertex_uv)
                    } else {
                        [0.0; 2]
                    };
                    let second = uv1.map(flip);
                    let color = mesh.vertex_color.exists.then(|| {
                        let c = mesh.vertex_color[c];
                        [c.x, c.y, c.z, c.w].map(|v| v as f32)
                    });
                    let mut same = self.last[v as usize];
                    while same != NONE {
                        let s = same as usize;
                        if made.normals[s] == normal
                            && made.uvs[s] == uv
                            && second.is_none_or(|u| made.uvs1[s] == u)
                            && color.is_none_or(|c| made.colors[s] == c)
                        {
                            break;
                        }
                        same = before[s];
                    }
                    if same == NONE {
                        same = from.len() as u32;
                        let p = mesh.vertices[v as usize];
                        made.positions.push(finite(vec3(p).to_array()));
                        made.normals.push(normal);
                        made.uvs.push(uv);
                        made.uvs1.extend(second);
                        made.colors.extend(color);
                        from.push(v);
                        before.push(self.last[v as usize]);
                        self.last[v as usize] = same;
                    }
                    made.indices.push(same);
                }
            }
            if !made.indices.is_empty() {
                let here = Joint {
                    node: at,
                    bind: matrix(&node.geometry_to_node),
                };
                let mut body = Body::on(made, here.node, here.bind);
                if let Some(skin) = mesh.skin_deformers.first() {
                    pulls(&mut body, skin, &from, here, place);
                }
                self.shapes(&mut body, mesh, &from, &before);
                out.push(body);
            }
            for &v in &from {
                self.last[v as usize] = NONE;
            }
        }
        Ok(())
    }

    /// The mesh's shape keys, for the vertices of this part.
    fn shapes(&self, body: &mut Body, mesh: &ufbx::Mesh, from: &[u32], before: &[u32]) {
        let deformers = (&mesh.blend_deformers).into_iter();
        for channel in deformers.flat_map(|d| &d.channels) {
            let keys = &channel.keyframes;
            for (k, key) in keys.iter().enumerate() {
                let target = |i: usize| keys[i].target_weight as f32;
                let mut shape = Shape {
                    weight: channel.element.typed_id as usize,
                    ramp: [
                        if k == 0 { 0.0 } else { target(k - 1) },
                        target(k),
                        if k + 1 == keys.len() {
                            f32::INFINITY
                        } else {
                            target(k + 1)
                        },
                    ],
                    ..Shape::default()
                };
                if shape.ramp[0] >= shape.ramp[1] || shape.ramp[1] >= shape.ramp[2] {
                    continue;
                }
                let bend = !key.shape.normal_offsets.is_empty();
                for (i, &v) in key.shape.offset_vertices.iter().enumerate() {
                    let Some(offset) = key.shape.position_offsets.get(i) else {
                        break;
                    };
                    let mut made = self.last.get(v as usize).copied().unwrap_or(NONE);
                    while made != NONE && from.get(made as usize) == Some(&v) {
                        shape.vertices.push(made);
                        shape.positions.push(finite(vec3(*offset).to_array()));
                        if bend {
                            let n = key.shape.normal_offsets.get(i).copied();
                            let n = vec3(n.unwrap_or_default()).to_array();
                            shape.normals.push(finite(n));
                        }
                        made = before[made as usize];
                    }
                }
                if !shape.vertices.is_empty() {
                    body.shapes.push(shape);
                }
            }
        }
    }
}

/// Normals of a mesh without: smooth over all its edges, as AE has it.
fn smooth(mesh: &ufbx::Mesh) -> Vec<[f32; 3]> {
    let mut out = vec![Vec3::ZERO; mesh.num_vertices];
    for face in &mesh.faces {
        let from = face.index_begin as usize;
        let corners = mesh
            .vertex_indices
            .get(from..from + face.num_indices as usize);
        let corners = corners.unwrap_or(&[]);
        let point = |v: u32| vec3(mesh.vertices[v as usize]);
        // The sum over the corners is twice the face's area along its normal.
        let mut normal = Vec3::ZERO;
        for (k, &v) in corners.iter().enumerate() {
            normal += point(v).cross(point(corners[(k + 1) % corners.len()]));
        }
        for &v in corners {
            out[v as usize] += normal;
        }
    }
    let up = |n: Vec3| finite(n.try_normalize().unwrap_or(Vec3::Y).to_array());
    out.into_iter().map(up).collect()
}

/// Which bones pull the vertices of a part (`from`: the mesh's vertex each
/// comes from). Vertices without a bone stay with the mesh's node (`here`).
fn pulls(body: &mut Body, skin: &ufbx::SkinDeformer, from: &[u32], here: Joint, place: &[usize]) {
    body.joints = (&skin.clusters)
        .into_iter()
        .map(|c| match &c.bone_node {
            Some(bone) => Joint {
                node: place[bone.element.typed_id as usize],
                bind: matrix(&c.geometry_to_bone),
            },
            None => here,
        })
        .collect();
    let bones = body.joints.len() as u32;
    body.joints.push(here);
    body.first = Vec::with_capacity(from.len() + 1);
    body.first.push(0);
    for &v in from {
        let begin = body.pulls.len();
        let weights = skin.vertices.get(v as usize).and_then(|s| {
            let at = s.weight_begin as usize;
            skin.weights.get(at..at + s.num_weights as usize)
        });
        let good = |w: &&ufbx::SkinWeight| {
            w.cluster_index < bones && w.weight.is_finite() && w.weight > 0.0
        };
        let weights = weights.unwrap_or(&[]).iter().filter(good);
        body.pulls.extend(weights.map(|w| Pull {
            joint: w.cluster_index,
            weight: w.weight as f32,
        }));
        let all: f32 = body.pulls[begin..].iter().map(|p| p.weight).sum();
        if all > 0.0 {
            for p in &mut body.pulls[begin..] {
                p.weight /= all;
            }
        } else {
            body.pulls.truncate(begin);
            body.pulls.push(Pull {
                joint: bones,
                weight: 1.0,
            });
        }
        body.first.push(body.pulls.len() as u32);
    }
}

/// The names of the second sets of texture coordinates in use.
fn second_uvs(scene: &ufbx::Scene) -> Vec<String> {
    let mut names: Vec<String> = (&scene.meshes)
        .into_iter()
        .filter_map(|m| m.uv_sets.get(1))
        .map(|s| s.name.to_string())
        .collect();
    names.sort();
    names.dedup();
    names
}

struct Reader<'a> {
    scene: &'a ufbx::Scene,
    /// The pictures of the file, by its element; none: not found.
    pictures: FxHashMap<u32, Option<Texture>>,
    textures: Vec<Texture>,
    /// Pictures read so far, by the element of the file.
    read: FxHashMap<u32, Option<usize>>,
    missing: Vec<String>,
    second_uv: Vec<String>,
}

impl Reader<'_> {
    /// As AE 26.2.1 takes them (measured): a colour is as it looks (sRGB,
    /// where glTF's are linear), a picture takes its place, the factor of the
    /// diffuse colour does nothing.
    fn material(&mut self, m: &ufbx::Material) -> Material {
        let pbr = &m.pbr;
        let color = |c: &ufbx::MaterialMap| {
            let v = c.value_vec4;
            [v.x, v.y, v.z].map(|v| super::srgb_to_linear((v as f32).max(0.0)))
        };
        let mut out = Material {
            name: m.element.name.to_string(),
            srgb_colors: true,
            alpha_mode: AlphaMode::Auto,
            ..Material::default()
        };
        out.base_texture = self.map(&pbr.base_color);
        let [r, g, b] = match out.base_texture {
            Some(_) => [1.0; 3],
            None if pbr.base_color.has_value => color(&pbr.base_color),
            None => [0.6; 3],
        };
        out.base_color = [r, g, b, opacity(m)];
        out.metallic = if pbr.metalness.has_value {
            (pbr.metalness.value_vec4.x as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        // The old shadings (Blender writes no other) all shine alike, whatever
        // their exponent says; programs of today name it `ShininessExponent`.
        let new = m.features.pbr.enabled && m.shader_type != ufbx::ShaderType::BlenderPhong;
        out.roughness = if new && pbr.roughness.has_value {
            (pbr.roughness.value_vec4.x as f32).clamp(0.0, 1.0)
        } else if m.element.props.find_prop("ShininessExponent").is_some() {
            0.26
        } else {
            0.5
        };
        out.normal_texture = self.map(&pbr.normal_map);
        out.emissive_texture = self.map(&pbr.emission_color);
        let glow = match pbr.emission_factor.has_value {
            true => pbr.emission_factor.value_vec4.x as f32,
            false => 1.0,
        };
        // AE turns this colour into light twice.
        out.emissive = match out.emissive_texture {
            Some(_) => [glow; 3],
            None => color(&pbr.emission_color).map(|v| super::srgb_to_linear(v) * glow),
        };
        out.occlusion_texture = self.map(&pbr.ambient_occlusion);
        if m.features.pbr.enabled && pbr.specular_ior.has_value {
            out.ior = (pbr.specular_ior.value_vec4.x as f32).clamp(1.0, 4.0);
        }
        self.surface(&mut out, pbr);
        self.cut_out(&mut out, m);
        out
    }

    /// Roughness and metalness come as two grey pictures; glTF's (and the
    /// shader's) one picture has them in green and blue.
    fn surface(&mut self, out: &mut Material, pbr: &ufbx::MaterialPbrMaps) {
        let rough = self.map(&pbr.roughness);
        let shiny = match rough {
            None => self.map(&pbr.glossiness),
            Some(_) => None,
        };
        let metal = self.map(&pbr.metalness);
        let Some(any) = rough.or(shiny).or(metal) else {
            return;
        };
        let made = {
            let of = |t: Option<TextureMap>| t.map(|t| &self.textures[t.index]);
            let (rough, shiny, metal) = (of(rough), of(shiny), of(metal));
            let (rough, metal) = (rough.or(shiny).map(|t| (t, shiny.is_some())), metal);
            let sizes = rough.iter().map(|t| t.0).chain(metal);
            let width = sizes.clone().map(|t| t.width).max().unwrap_or(1);
            let height = sizes.map(|t| t.height).max().unwrap_or(1);
            let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
            for y in 0..height {
                for x in 0..width {
                    let at = |t: &Texture| t.scaled(x, y, width, height)[0];
                    let g = rough.map_or(255, |(t, turned)| {
                        let v = at(t);
                        if turned { 255 - v } else { v }
                    });
                    rgba.extend([0, g, metal.map_or(255, at), 255]);
                }
            }
            Texture {
                width,
                height,
                rgba,
            }
        };
        if rough.or(shiny).is_some() {
            out.roughness = 1.0;
        }
        if metal.is_some() {
            out.metallic = 1.0;
        }
        out.metallic_roughness_texture = Some(TextureMap {
            index: self.textures.len(),
            ..any
        });
        self.textures.push(made);
    }

    /// A picture of the opacity beside the one of the colour goes into the
    /// latter's alpha.
    fn cut_out(&mut self, out: &mut Material, m: &ufbx::Material) {
        let wanted = [&m.pbr.opacity, &m.fbx.transparency_color];
        let slot = wanted.into_iter().find(|s| s.texture.is_some());
        let Some(mask) = slot.and_then(|s| self.map(s)) else {
            return;
        };
        let base = match out.base_texture {
            // The colour's own alpha.
            Some(base) if base.index == mask.index => return,
            base => base,
        };
        let holes = &self.textures[mask.index];
        let holes_in_alpha = holes.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 255);
        let color = base.map(|b| &self.textures[b.index]);
        let (width, height) = color.map_or((holes.width, holes.height), |c| (c.width, c.height));
        let mut rgba = color.map_or_else(
            || vec![255; width as usize * height as usize * 4],
            |c| c.rgba.clone(),
        );
        for (i, p) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (i as u32 % width, i as u32 / width);
            let [r, g, b, a] = holes.scaled(x, y, width, height);
            p[3] = if holes_in_alpha { a } else { r.max(g).max(b) };
        }
        let made = Texture {
            width,
            height,
            rgba,
        };
        let map = base.unwrap_or(mask);
        out.base_color[3] = 1.0;
        out.base_texture = Some(TextureMap {
            index: self.textures.len(),
            ..map
        });
        self.textures.push(made);
    }

    /// The picture of a slot, read once.
    fn map(&mut self, slot: &ufbx::MaterialMap) -> Option<TextureMap> {
        let texture = slot.texture.as_deref().filter(|_| slot.texture_enabled)?;
        let file = file_of(slot)?;
        let id = file.element.element_id;
        let index = match self.read.get(&id) {
            Some(index) => *index,
            None => {
                let index = self.picture(file);
                self.read.insert(id, index);
                index
            }
        }?;
        let mut map = TextureMap::new(index);
        map.uv1 = self.second_uv.iter().any(|n| *n == *texture.uv_set)
            && !(&self.scene.meshes).into_iter().any(|m| {
                m.uv_sets
                    .first()
                    .is_some_and(|s| *s.name == *texture.uv_set)
            });
        if texture.has_uv_transform {
            // The file's v runs up, the picture's (and ours) down.
            let m = &texture.uv_to_texture;
            let [a, b, c] = [m.m00, m.m01, m.m03].map(|v| v as f32);
            let [d, e, f] = [m.m10, m.m11, m.m13].map(|v| v as f32);
            map.transform = [[a, -b, b + c], [-d, e, 1.0 - e - f]];
        }
        Some(map)
    }

    /// Takes a picture among the textures.
    fn picture(&mut self, file: &ufbx::Texture) -> Option<usize> {
        let texture = self.pictures.remove(&file.element.element_id).flatten();
        let Some(texture) = texture else {
            let name = names(file).into_iter().find(|n| !n.is_empty());
            let name = name.map_or_else(|| file.element.name.to_string(), |n| last(&n).to_owned());
            if !self.missing.contains(&name) {
                self.missing.push(name);
            }
            return None;
        };
        self.textures.push(texture);
        Some(self.textures.len() - 1)
    }
}

/// The picture of a slot: that of a file, or the first in layers and shaders.
fn file_of(slot: &ufbx::MaterialMap) -> Option<&ufbx::Texture> {
    let texture = slot.texture.as_deref().filter(|_| slot.texture_enabled)?;
    match texture.type_ {
        ufbx::TextureType::File => Some(texture),
        _ => Some(&**texture.file_textures.first()?),
    }
}

/// Where a picture is.
enum Found<'a> {
    Inside(&'a [u8]),
    Beside(PathBuf),
    Nowhere,
}

/// Reads the pictures the materials use, inside the file or beside it, all at
/// once on the processor's cores.
fn pictures_of(
    scene: &ufbx::Scene,
    path: &Path,
    pictures: Option<&Path>,
) -> FxHashMap<u32, Option<Texture>> {
    let folder = path.parent().unwrap_or(Path::new("."));
    let model = path.file_stem().unwrap_or_default().to_string_lossy();
    // By element.
    let mut found: Vec<(u32, Found<'_>)> = Vec::new();
    for m in &scene.materials {
        let (p, f) = (&m.pbr, &m.fbx);
        let slots = [
            &p.base_color,
            &p.metalness,
            &p.roughness,
            &p.glossiness,
            &p.normal_map,
            &p.emission_color,
            &p.ambient_occlusion,
            &p.opacity,
            &f.transparency_color,
        ];
        for file in slots.into_iter().filter_map(file_of) {
            let id = file.element.element_id;
            if found.iter().any(|(known, ..)| *known == id) {
                continue;
            }
            let own = [Some(&file.content), file.video.as_ref().map(|v| &v.content)];
            let own = own.into_iter().flatten().find(|b| !b.is_empty());
            let beside = || {
                let names = names(file);
                let mut names = names.iter().filter(|n| !n.is_empty());
                names.find_map(|n| super::find_picture(folder, pictures, &model, n))
            };
            let place = match own {
                Some(bytes) => Found::Inside(bytes),
                None => beside().map_or(Found::Nowhere, Found::Beside),
            };
            found.push((id, place));
        }
    }
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let read = || {
        let mut out = Vec::new();
        loop {
            let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some((id, place)) = found.get(k) else {
                return out;
            };
            let picture = match place {
                Found::Inside(bytes) => super::decode_texture(bytes).ok(),
                Found::Beside(path) => {
                    (std::fs::read(path).ok()).and_then(|bytes| super::decode_texture(&bytes).ok())
                }
                Found::Nowhere => None,
            };
            out.push((*id, picture));
        }
    };
    std::thread::scope(|scope| {
        let threads: Vec<_> = (1..cores.min(found.len()))
            .map(|_| scope.spawn(read))
            .collect();
        let mut all: FxHashMap<_, _> = read().into_iter().collect();
        for thread in threads {
            all.extend(thread.join().expect("a picture's thread"));
        }
        all
    })
}

/// How the file names a picture, the most useful first.
fn names(file: &ufbx::Texture) -> [String; 3] {
    [
        file.relative_filename.to_string(),
        file.filename.to_string(),
        file.absolute_filename.to_string(),
    ]
}

/// The last part of a path of any system.
fn last(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// How solid the material is. Programs disagree on what `TransparencyFactor`
/// means at 0 and 1; there the older properties say it (Blender's rule).
fn opacity(m: &ufbx::Material) -> f32 {
    if m.pbr.opacity.has_value && m.features.pbr.enabled {
        return (m.pbr.opacity.value_vec4.x as f32).clamp(0.0, 1.0);
    }
    if m.pbr.opacity.texture.is_some() || m.fbx.transparency_color.texture.is_some() {
        return 1.0;
    }
    let number =
        |name: &str| ufbx::find_prop(&m.element.props, name).map(|p| p.value_vec4.x as f32);
    let alpha = 1.0 - number("TransparencyFactor").unwrap_or(0.0);
    let alpha = if alpha == 0.0 || alpha == 1.0 {
        number("Opacity").unwrap_or_else(|| 1.0 - number("TransparentColor").unwrap_or(0.0))
    } else {
        alpha
    };
    alpha.clamp(0.0, 1.0)
}
