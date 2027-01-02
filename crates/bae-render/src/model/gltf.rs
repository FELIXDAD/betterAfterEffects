//! glTF 2.0 (`.gltf` with external, embedded or data-URI buffers, and binary
//! `.glb`): the default scene's meshes through the node hierarchy, their
//! metallic-roughness materials and per-slot texture coordinates, and what
//! moves them: animations, skins and morph targets.

use std::path::Path;

use glam::{Mat4, Quat, Vec3};
use serde_json::Value as Json;

use super::motion::{Body, Clip, Ease, Joint, Motion, Node, Place, Pull, Shape, Target, Track};
use super::{
    AlphaMode, LeftOut, Material, Model, ModelCamera, ModelLight, Part, Texture, TextureMap,
};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

pub(super) fn load(path: &Path, pictures: Option<&Path>) -> Result<Model, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let (json, bin) = if bytes.len() >= 12 && u32_at(&bytes, 0) == GLB_MAGIC {
        glb_chunks(&bytes)?
    } else {
        (bytes.as_slice(), None)
    };
    let doc: Json = bae_model::read_json(json).map_err(|e| format!("glTF: {e}"))?;
    compression(&doc).map_err(|codec| format!("glTF: unsupported compression: {codec}"))?;
    let mut reader = Reader::new(&doc, dir, bin)?;
    reader.pictures = pictures.map(Path::to_owned);
    reader.name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into();
    reader.model()
}

/// Optional extensions with complete fallback data can still be displayed.
fn compression(doc: &Json) -> Result<(), &'static str> {
    let required = |key| {
        arr(doc, "extensionsRequired")
            .iter()
            .any(|n| n.as_str() == Some(key))
    };
    let draco = "KHR_draco_mesh_compression";
    if required(draco)
        || arr(doc, "meshes")
            .iter()
            .flat_map(|m| arr(m, "primitives"))
            .any(|p| {
                p["extensions"].get(draco).is_some()
                    && p["attributes"]["POSITION"]
                        .as_u64()
                        .and_then(|i| arr(doc, "accessors").get(i as usize))
                        .is_none_or(|a| index(a, "bufferView").is_none())
            })
    {
        return Err("Draco (KHR_draco_mesh_compression)");
    }
    let basis = "KHR_texture_basisu";
    if required(basis)
        || arr(doc, "textures").iter().any(|t| {
            let Some(img) = index(t, "source").and_then(|i| arr(doc, "images").get(i)) else {
                return t["extensions"].get(basis).is_some();
            };
            img["mimeType"] == "image/ktx2"
                || img["uri"].as_str().is_some_and(|u| {
                    u.starts_with("data:image/ktx2") || u.ends_with(".ktx2") || u.ends_with(".KTX2")
                })
        })
    {
        return Err("KTX2 (KHR_texture_basisu)");
    }
    Ok(())
}

/// What an import wants to know, from the file's description alone; `None`
/// when that does not tell.
pub(super) fn probe(path: &Path, pictures: Option<&Path>) -> Result<Option<Quick>, &'static str> {
    let Ok(bytes) = std::fs::read(path) else {
        return Ok(None);
    };
    let json = if bytes.len() >= 12 && u32_at(&bytes, 0) == GLB_MAGIC {
        let Ok((json, _)) = glb_chunks(&bytes) else {
            return Ok(None);
        };
        json
    } else {
        &bytes
    };
    let Ok(doc) = bae_model::read_json(json) else {
        return Ok(None);
    };
    compression(&doc)?;
    let (Some(bounds), Some(clips)) = (quick_bounds(&doc), quick_clips(&doc)) else {
        return Ok(None);
    };
    let dir = path.parent().unwrap_or(Path::new("."));
    let own = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut missing = Vec::new();
    for uri in arr(&doc, "images").iter().filter_map(|i| i["uri"].as_str()) {
        let name = uri.replace("%20", " ");
        if !uri.starts_with("data:")
            && super::find_picture(dir, pictures, &own, &name).is_none()
            && !missing.contains(&name)
        {
            missing.push(name);
        }
    }
    Ok(Some(Quick {
        bounds,
        clips,
        missing,
        top: top_node(&doc),
    }))
}

/// See [`probe`].
pub(super) struct Quick {
    pub bounds: [[f32; 3]; 2],
    pub clips: Vec<(String, f64)>,
    pub missing: Vec<String>,
    /// The transform of the only top node.
    pub top: Option<Mat4>,
}

/// Names and lengths of the animations, the latter from the bounds of their
/// times.
fn quick_clips(doc: &Json) -> Option<Vec<(String, f64)>> {
    let mut out: Vec<(String, f64)> = Vec::new();
    for (i, animation) in arr(doc, "animations").iter().enumerate() {
        if arr(animation, "channels").is_empty() {
            continue;
        }
        let mut seconds = 0.0f64;
        for sampler in arr(animation, "samplers") {
            let times = arr(doc, "accessors").get(index(sampler, "input")?)?;
            seconds = seconds.max(times["max"][0].as_f64()?);
        }
        let name = clip_name(animation, i);
        let name = super::motion::own_name(name, |n| out.iter().any(|(o, _)| o == n));
        out.push((name, seconds));
    }
    Some(out)
}

fn clip_name(animation: &Json, number: usize) -> String {
    match animation["name"].as_str() {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => format!("Animation {}", number + 1),
    }
}

/// The nodes at the top of the scene shown.
fn top_nodes(doc: &Json) -> Vec<usize> {
    let scene = index(doc, "scene").unwrap_or(0);
    match arr(doc, "scenes").get(scene) {
        Some(s) => arr(s, "nodes")
            .iter()
            .filter_map(|n| n.as_u64().map(|v| v as usize))
            .collect(),
        None => (0..arr(doc, "nodes").len()).collect(),
    }
}

/// The transform of the only node at the top.
fn top_node(doc: &Json) -> Option<Mat4> {
    match top_nodes(doc)[..] {
        [one] => arr(doc, "nodes").get(one).map(|n| local(n).matrix()),
        _ => None,
    }
}

/// The model's box from the POSITION accessors through the node hierarchy.
fn quick_bounds(doc: &Json) -> Option<[[f32; 3]; 2]> {
    let roots = top_nodes(doc);
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    let mut stack: Vec<(usize, Mat4, usize)> =
        roots.into_iter().map(|n| (n, Mat4::IDENTITY, 0)).collect();
    while let Some((n, parent, depth)) = stack.pop() {
        let node = arr(doc, "nodes").get(n)?;
        if depth > 64 {
            return None;
        }
        let world = parent * local(node).matrix();
        if let Some(mesh) = index(node, "mesh").and_then(|m| arr(doc, "meshes").get(m)) {
            for prim in arr(mesh, "primitives") {
                let Some(acc) = prim
                    .pointer("/attributes/POSITION")
                    .and_then(Json::as_u64)
                    .and_then(|a| arr(doc, "accessors").get(a as usize))
                else {
                    continue;
                };
                let v = |key: &str| -> Option<Vec3> {
                    let a = arr(acc, key);
                    (a.len() == 3).then(|| {
                        Vec3::new(
                            a[0].as_f64().unwrap_or(0.0) as f32,
                            a[1].as_f64().unwrap_or(0.0) as f32,
                            a[2].as_f64().unwrap_or(0.0) as f32,
                        )
                    })
                };
                let (Some(min), Some(max)) = (v("min"), v("max")) else {
                    continue;
                };
                for k in 0..8 {
                    let c = Vec3::new(
                        if k & 1 == 0 { min.x } else { max.x },
                        if k & 2 == 0 { min.y } else { max.y },
                        if k & 4 == 0 { min.z } else { max.z },
                    );
                    let p = world.transform_point3(c);
                    for (i, x) in [p.x, p.y, p.z].into_iter().enumerate() {
                        lo[i] = lo[i].min(x);
                        hi[i] = hi[i].max(x);
                    }
                }
            }
        }
        for c in arr(node, "children").iter().filter_map(Json::as_u64) {
            stack.push((c as usize, world, depth + 1));
        }
    }
    (lo[0] <= hi[0]).then_some([lo, hi])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The JSON and BIN chunks of a `.glb`.
fn glb_chunks(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>), String> {
    let mut at = 12;
    let (mut json, mut bin) = (None, None);
    while at + 8 <= bytes.len() {
        let len = u32_at(bytes, at) as usize;
        let kind = u32_at(bytes, at + 4);
        let data = bytes
            .get(at + 8..at + 8 + len)
            .ok_or("GLB: chunk past the end of the file")?;
        match kind {
            CHUNK_JSON => json = Some(data),
            CHUNK_BIN => bin = Some(data),
            _ => {}
        }
        at += 8 + len;
    }
    Ok((json.ok_or("GLB: no JSON chunk")?, bin))
}

/// Standard base64 (data URIs).
fn base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return Err("glTF: bad base64 data".into()),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

struct Reader<'a> {
    doc: &'a Json,
    dir: &'a Path,
    buffers: Vec<Vec<u8>>,
    /// Where else its pictures may be, and the model's own name.
    pictures: Option<std::path::PathBuf>,
    name: String,
}

fn arr<'a>(j: &'a Json, key: &str) -> &'a [Json] {
    j.get(key)
        .and_then(Json::as_array)
        .map_or(&[], Vec::as_slice)
}

fn num(j: &Json, key: &str, default: f64) -> f64 {
    j.get(key).and_then(Json::as_f64).unwrap_or(default)
}

fn index(j: &Json, key: &str) -> Option<usize> {
    j.get(key).and_then(Json::as_u64).map(|v| v as usize)
}

/// Validate before allocating (including interleaved vertex attributes).
fn validate_range(
    len: usize,
    offset: usize,
    stride: usize,
    width: usize,
    count: usize,
) -> Result<(), String> {
    if stride < width
        || offset > len
        || (count != 0 && (width > len - offset || count - 1 > (len - offset - width) / stride))
    {
        return Err("glTF: accessor past its view".into());
    }
    Ok(())
}

impl<'a> Reader<'a> {
    fn new(doc: &'a Json, dir: &'a Path, bin: Option<&[u8]>) -> Result<Self, String> {
        let mut buffers = Vec::new();
        for (i, b) in arr(doc, "buffers").iter().enumerate() {
            let data = match b.get("uri").and_then(Json::as_str) {
                Some(uri) => Self::uri(dir, uri)?,
                None if i == 0 => bin.ok_or("glTF: buffer 0 without data")?.to_vec(),
                None => return Err("glTF: a buffer without data".into()),
            };
            buffers.push(data);
        }
        Ok(Self {
            doc,
            dir,
            buffers,
            pictures: None,
            name: String::new(),
        })
    }

    fn uri(dir: &Path, uri: &str) -> Result<Vec<u8>, String> {
        if let Some(rest) = uri.strip_prefix("data:") {
            let (_, data) = rest
                .split_once(";base64,")
                .ok_or("glTF: unsupported data URI")?;
            return base64(data);
        }
        let name = uri.replace("%20", " ");
        std::fs::read(dir.join(&name)).map_err(|e| format!("{name}: {e}"))
    }

    /// The bytes of buffer view `i`, and its stride.
    fn view(&self, i: usize) -> Result<(&[u8], Option<usize>), String> {
        let v = arr(self.doc, "bufferViews")
            .get(i)
            .ok_or("glTF: bad buffer view")?;
        let buffer = self
            .buffers
            .get(index(v, "buffer").unwrap_or(0))
            .ok_or("glTF: bad buffer")?;
        let at = num(v, "byteOffset", 0.0) as usize;
        let len = num(v, "byteLength", 0.0) as usize;
        let data = buffer
            .get(at..at.saturating_add(len))
            .ok_or("glTF: buffer view past its buffer")?;
        Ok((data, index(v, "byteStride")))
    }

    /// Accessor `i` as floats, `n` per element (normalised integers scaled
    /// to 0–1 or −1–1).
    fn floats(&self, i: usize) -> Result<(Vec<f32>, usize), String> {
        let a = arr(self.doc, "accessors")
            .get(i)
            .ok_or("glTF: bad accessor")?;
        let count = num(a, "count", 0.0) as usize;
        let n = match a.get("type").and_then(Json::as_str).unwrap_or("SCALAR") {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            other => return Err(format!("glTF: accessor type {other}")),
        };
        let kind = num(a, "componentType", 5126.0) as u32;
        let normalized = a.get("normalized").and_then(Json::as_bool).unwrap_or(false);
        let size = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err(format!("glTF: component type {kind}")),
        };
        let sparse = a.get("sparse");
        let (data, offset, stride, dense) = match index(a, "bufferView") {
            Some(view) => {
                let (data, stride) = self.view(view)?;
                (data, num(a, "byteOffset", 0.0) as usize, stride, count)
            }
            None if sparse.is_some() => (&[][..], 0, None, 0),
            None => return Err("glTF: accessor without data".into()),
        };
        let stride = stride.unwrap_or(size * n);
        validate_range(data.len(), offset, stride, size * n, dense)?;
        // Zeros but for the sparse ones: no more than the file could hold.
        if count > dense && count > self.buffers.iter().map(Vec::len).sum() {
            return Err("glTF: accessor longer than the file".into());
        }
        let mut out = vec![0.0f32; count * n];
        let number = |b: &[u8]| match kind {
            5126 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
            5123 => {
                let v = f32::from(u16::from_le_bytes([b[0], b[1]]));
                if normalized { v / 65535.0 } else { v }
            }
            5122 => {
                let v = f32::from(i16::from_le_bytes([b[0], b[1]]));
                if normalized {
                    (v / 32767.0).max(-1.0)
                } else {
                    v
                }
            }
            5121 => {
                let v = f32::from(b[0]);
                if normalized { v / 255.0 } else { v }
            }
            _ => {
                let v = f32::from(b[0] as i8);
                if normalized { (v / 127.0).max(-1.0) } else { v }
            }
        };
        for e in 0..dense {
            for c in 0..n {
                let at = offset + e * stride + c * size;
                let b = data
                    .get(at..at + size)
                    .ok_or("glTF: accessor past its view")?;
                out[e * n + c] = number(b);
            }
        }
        if let Some(sparse) = sparse {
            let few = num(sparse, "count", 0.0) as usize;
            let part = |name: &str, width: usize| {
                let from = &sparse[name];
                let view = index(from, "bufferView").ok_or("glTF: a sparse accessor's view")?;
                let (data, _) = self.view(view)?;
                let offset = num(from, "byteOffset", 0.0) as usize;
                validate_range(data.len(), offset, width, width, few)?;
                Ok::<_, String>(&data[offset..offset + few * width])
            };
            let wide = match num(&sparse["indices"], "componentType", 5125.0) as u32 {
                5121 => 1,
                5123 => 2,
                _ => 4,
            };
            let places = part("indices", wide)?.chunks_exact(wide);
            let values = part("values", size * n)?.chunks_exact(size * n);
            for (place, value) in places.zip(values) {
                let mut at = [0; 4];
                at[..wide].copy_from_slice(place);
                let to = u32::from_le_bytes(at) as usize;
                let to = out.get_mut(to.saturating_mul(n)..).unwrap_or(&mut []);
                for (to, b) in to.iter_mut().zip(value.chunks_exact(size)) {
                    *to = number(b);
                }
            }
        }
        Ok((out, n))
    }

    /// Accessor `i` as vertex indices (exact for 32-bit indices).
    fn indices(&self, i: usize) -> Result<Vec<u32>, String> {
        let a = arr(self.doc, "accessors")
            .get(i)
            .ok_or("glTF: bad accessor")?;
        if num(a, "componentType", 5125.0) as u32 == 5125 {
            let count = num(a, "count", 0.0) as usize;
            let view = index(a, "bufferView").ok_or("glTF: indices without data")?;
            let (data, stride) = self.view(view)?;
            let offset = num(a, "byteOffset", 0.0) as usize;
            let stride = stride.unwrap_or(4);
            validate_range(data.len(), offset, stride, 4, count)?;
            return (0..count)
                .map(|e| {
                    let at = offset + e * stride;
                    let b = data.get(at..at + 4).ok_or("glTF: accessor past its view")?;
                    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                })
                .collect();
        }
        Ok(self.floats(i)?.0.into_iter().map(|v| v as u32).collect())
    }

    fn materials(&self) -> Vec<Material> {
        let mut materials: Vec<_> = arr(self.doc, "materials").iter().map(material).collect();
        materials.push(material(&Json::Null));
        materials
    }

    /// Textures by glTF texture index (unreadable images become white).
    fn textures(&self, missing: &mut Vec<String>) -> Vec<Texture> {
        let folder = self.pictures.as_deref();
        arr(self.doc, "textures")
            .iter()
            .map(|t| {
                let image = index(t, "source").and_then(|i| arr(self.doc, "images").get(i));
                let bytes = image.and_then(|img| {
                    if let Some(uri) = img.get("uri").and_then(Json::as_str) {
                        if uri.starts_with("data:") {
                            return Self::uri(self.dir, uri).ok();
                        }
                        let name = uri.replace("%20", " ");
                        let file = super::find_picture(self.dir, folder, &self.name, &name);
                        let bytes = file.and_then(|f| std::fs::read(f).ok());
                        if bytes.is_none() && !missing.contains(&name) {
                            missing.push(name);
                        }
                        bytes
                    } else {
                        let view = index(img, "bufferView")?;
                        self.view(view).ok().map(|(d, _)| d.to_vec())
                    }
                });
                bytes
                    .and_then(|b| super::decode_texture(&b).ok())
                    .unwrap_or_else(|| Texture {
                        width: 1,
                        height: 1,
                        rgba: vec![255; 4],
                    })
            })
            .collect()
    }

    fn model(&self) -> Result<Model, String> {
        let materials = self.materials();
        let default_material = materials.len() - 1;
        let roots = top_nodes(self.doc);
        let mut motion = Motion::default();
        // Where each node of the file is in `motion`.
        let mut place: Vec<Option<usize>> = vec![None; arr(self.doc, "nodes").len()];
        let (mut skinned, mut morphed) = (Vec::new(), Vec::new());
        let mut stack: Vec<(usize, Option<usize>, Mat4, usize)> = roots
            .into_iter()
            .rev()
            .map(|n| (n, None, Mat4::IDENTITY, 0))
            .collect();
        let (mut cameras, mut lights) = (Vec::new(), Vec::new());
        while let Some((n, above, parent, depth)) = stack.pop() {
            let Some(node) = arr(self.doc, "nodes").get(n) else {
                continue;
            };
            if depth > super::motion::MAX_DEPTH {
                return Err("glTF: node hierarchy too deep".into());
            }
            // A node has one parent; a file that says otherwise shows it once.
            if place[n].is_some() {
                continue;
            }
            let rest = local(node);
            let world = parent * rest.matrix();
            let at = motion.nodes.len();
            place[n] = Some(at);
            motion.nodes.push(Node {
                parent: above,
                rest,
            });
            let name = node
                .get("name")
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned();
            if let Some(cam) = index(node, "camera").and_then(|c| arr(self.doc, "cameras").get(c)) {
                let p = cam.get("perspective");
                let get = |k: &str| p.and_then(|p| p.get(k)).and_then(Json::as_f64);
                cameras.push(ModelCamera {
                    name: name.clone(),
                    world,
                    yfov: get("yfov").map(|v| v as f32),
                    aspect: get("aspectRatio").map(|v| v as f32),
                });
            }
            if let Some(light) = node
                .pointer("/extensions/KHR_lights_punctual/light")
                .and_then(Json::as_u64)
                .and_then(|l| {
                    self.doc
                        .pointer("/extensions/KHR_lights_punctual/lights")
                        .and_then(Json::as_array)
                        .and_then(|a| a.get(l as usize))
                })
            {
                let color = arr(light, "color");
                let c = |k: usize| color.get(k).and_then(Json::as_f64).unwrap_or(1.0) as f32;
                let spot = light.get("spot").cloned().unwrap_or(Json::Null);
                lights.push(ModelLight {
                    name: name.clone(),
                    kind: light
                        .get("type")
                        .and_then(Json::as_str)
                        .unwrap_or("point")
                        .to_owned(),
                    color: [c(0), c(1), c(2)],
                    intensity: num(light, "intensity", 1.0) as f32,
                    inner_cone: num(&spot, "innerConeAngle", 0.0) as f32,
                    outer_cone: num(&spot, "outerConeAngle", std::f64::consts::FRAC_PI_4) as f32,
                    world,
                });
            }
            if let Some(mesh) = index(node, "mesh").and_then(|m| arr(self.doc, "meshes").get(m)) {
                // The weights of the mesh's morph targets: the node's, or its own.
                let weights = [node, mesh].map(|j| arr(j, "weights"));
                let weights = weights.into_iter().find(|w| !w.is_empty());
                let first = motion.weights.len();
                let primitives = arr(mesh, "primitives");
                let most = primitives.iter().map(|p| arr(p, "targets").len()).max();
                motion.weights.extend((0..most.unwrap_or(0)).map(|k| {
                    let weight = weights.and_then(|w| w.get(k)).and_then(Json::as_f64);
                    weight.unwrap_or(0.0) as f32
                }));
                morphed.push((n, first, most.unwrap_or(0)));
                for prim in primitives {
                    if num(prim, "mode", 4.0) as u32 != 4 {
                        continue;
                    }
                    let material = index(prim, "material")
                        .filter(|&m| m < default_material)
                        .unwrap_or(default_material);
                    let mesh = self.primitive(prim, material)?;
                    let vertices = mesh.positions.len();
                    let mut body = Body::on(mesh, at, Mat4::IDENTITY);
                    // Broken motion leaves the model standing still.
                    for (k, target) in arr(prim, "targets").iter().enumerate() {
                        let shape = self.shape(target, first + k, vertices);
                        body.shapes.extend(shape.ok().flatten());
                    }
                    if let Some(skin) = index(node, "skin")
                        && let Ok(pulls) = self.pulls(prim, vertices)
                    {
                        skinned.push((motion.bodies.len(), skin, pulls));
                    }
                    motion.bodies.push(body);
                }
            }
            for c in arr(node, "children").iter().rev().filter_map(Json::as_u64) {
                stack.push((c as usize, Some(at), world, depth + 1));
            }
        }
        for (body, skin, (first, pulls)) in skinned {
            let Ok(joints) = self.joints(skin, &place) else {
                continue;
            };
            if pulls.iter().all(|p| (p.joint as usize) < joints.len()) {
                // In a clip the mesh goes with its bones, wherever its node is.
                let body = &mut motion.bodies[body];
                (body.joints, body.first, body.pulls) = (joints, first, pulls);
            }
        }
        for (i, animation) in arr(self.doc, "animations").iter().enumerate() {
            if let Ok(clip) = self.clip(animation, i, &place, &morphed) {
                motion.add_clip(clip);
            }
        }
        // Without normals its faces are flat, says glTF.
        for body in &mut motion.bodies {
            if body.mesh.normals.is_empty() {
                body.flatten();
            }
        }
        let mut left_out = LeftOut::default();
        let textures = self.textures(&mut left_out.pictures);
        let mut model = Model::moving(motion, materials, textures, left_out);
        model.cameras = cameras;
        model.lights = lights;
        model.top = top_node(self.doc);
        Ok(model)
    }

    /// Morph target `target` for the weight `weight`.
    fn shape(
        &self,
        target: &Json,
        weight: usize,
        vertices: usize,
    ) -> Result<Option<Shape>, String> {
        let moves = |name: &str| -> Result<Vec<[f32; 3]>, String> {
            let Some(accessor) = index(target, name) else {
                return Ok(Vec::new());
            };
            let (data, n) = self.floats(accessor)?;
            if n != 3 || data.len() / n != vertices {
                return Err(format!("glTF: invalid {name} accessor of a morph target"));
            }
            Ok(data.as_chunks::<3>().0.to_vec())
        };
        let positions = moves("POSITION")?;
        let normals = moves("NORMAL")?;
        // Only the vertices that move.
        let still = [0.0; 3];
        let moved: Vec<u32> = (0..vertices as u32)
            .filter(|&v| {
                let of = |list: &[[f32; 3]]| list.get(v as usize).is_some_and(|d| *d != still);
                of(&positions) || of(&normals)
            })
            .collect();
        if moved.is_empty() {
            return Ok(None);
        }
        let pick = |list: &[[f32; 3]]| -> Vec<[f32; 3]> {
            let at = |v: &u32| list.get(*v as usize).copied().unwrap_or(still);
            moved.iter().map(at).collect()
        };
        Ok(Some(Shape {
            weight,
            ramp: [0.0, 1.0, f32::INFINITY],
            positions: pick(&positions),
            normals: if normals.is_empty() {
                normals
            } else {
                pick(&normals)
            },
            vertices: moved,
        }))
    }

    /// Which joints pull the vertices of `prim` (as [`Body::first`] and
    /// [`Body::pulls`]).
    fn pulls(&self, prim: &Json, vertices: usize) -> Result<(Vec<u32>, Vec<Pull>), String> {
        let mut sets = Vec::new();
        for set in 0..4 {
            let of = |name: &str| index(&prim["attributes"], &format!("{name}_{set}"));
            let (Some(joints), Some(weights)) = (of("JOINTS"), of("WEIGHTS")) else {
                break;
            };
            let (joints, weights) = (self.floats(joints)?, self.floats(weights)?);
            if [&joints, &weights].map(|(data, n)| (*n, data.len())) != [(4, vertices * 4); 2] {
                return Err("glTF: invalid joints or weights".into());
            }
            sets.push((joints.0, weights.0));
        }
        let mut first = Vec::with_capacity(vertices + 1);
        let mut pulls: Vec<Pull> = Vec::with_capacity(vertices * 2);
        first.push(0);
        for v in 0..vertices {
            let begin = pulls.len();
            for (joints, weights) in &sets {
                for k in v * 4..v * 4 + 4 {
                    if weights[k].is_finite() && weights[k] > 0.0 {
                        pulls.push(Pull {
                            joint: joints[k] as u32,
                            weight: weights[k],
                        });
                    }
                }
            }
            let all: f32 = pulls[begin..].iter().map(|p| p.weight).sum();
            for p in &mut pulls[begin..] {
                p.weight /= all;
            }
            if pulls.len() == begin {
                pulls.push(Pull {
                    joint: 0,
                    weight: 1.0,
                });
            }
            first.push(pulls.len() as u32);
        }
        Ok((first, pulls))
    }

    /// The joints of a skin.
    fn joints(&self, skin: usize, place: &[Option<usize>]) -> Result<Vec<Joint>, String> {
        let skin = arr(self.doc, "skins").get(skin).ok_or("glTF: bad skin")?;
        let binds = match index(skin, "inverseBindMatrices") {
            Some(accessor) => match self.floats(accessor)? {
                (data, 16) => data,
                _ => return Err("glTF: invalid inverse bind matrices".into()),
            },
            None => Vec::new(),
        };
        let binds = binds.as_chunks::<16>().0;
        let joints: Vec<Joint> = arr(skin, "joints")
            .iter()
            .enumerate()
            .map(|(k, node)| {
                let node = node.as_u64().and_then(|n| *place.get(n as usize)?);
                Some(Joint {
                    node: node?,
                    bind: binds.get(k).map_or(Mat4::IDENTITY, Mat4::from_cols_array),
                })
            })
            .collect::<Option<_>>()
            .ok_or("glTF: a joint that is not in the scene")?;
        match joints.is_empty() {
            true => Err("glTF: a skin without joints".into()),
            false => Ok(joints),
        }
    }

    /// `morphed`: the nodes with morph targets, their first weight and how
    /// many there are.
    fn clip(
        &self,
        animation: &Json,
        number: usize,
        place: &[Option<usize>],
        morphed: &[(usize, usize, usize)],
    ) -> Result<Clip, String> {
        let samplers = arr(animation, "samplers");
        let mut clip = Clip {
            name: clip_name(animation, number),
            ..Clip::default()
        };
        for channel in arr(animation, "channels") {
            let node = index(&channel["target"], "node");
            let sampler = index(channel, "sampler").and_then(|s| samplers.get(s));
            let (Some(node), Some(sampler)) = (node, sampler) else {
                continue;
            };
            let Some(at) = place.get(node).copied().flatten() else {
                continue;
            };
            let target = match channel["target"]["path"].as_str() {
                Some("translation") => Target::Translation(at),
                Some("rotation") => Target::Rotation(at),
                Some("scale") => Target::Scale(at),
                Some("weights") => match morphed.iter().find(|m| m.0 == node) {
                    Some(&(_, first, count)) if count > 0 => Target::Weights { first, count },
                    _ => continue,
                },
                _ => continue,
            };
            let numbers = |name: &str| -> Result<Vec<f32>, String> {
                let accessor = index(sampler, name).ok_or("glTF: a sampler without data")?;
                Ok(self.floats(accessor)?.0)
            };
            let times = numbers("input")?;
            clip.seconds = times.last().copied().unwrap_or(0.0).max(clip.seconds);
            clip.tracks.push(Track {
                target,
                times,
                values: numbers("output")?,
                ease: match sampler["interpolation"].as_str() {
                    Some("STEP") => Ease::Hold,
                    Some("CUBICSPLINE") => Ease::Cubic,
                    _ => Ease::Linear,
                },
            });
        }
        Ok(clip)
    }

    fn primitive(&self, prim: &Json, material: usize) -> Result<Part, String> {
        let attrs = &prim["attributes"];
        let position = index(attrs, "POSITION").ok_or("glTF: a primitive without positions")?;
        let (p, width) = self.floats(position)?;
        if width != 3 {
            return Err("glTF: POSITION must be VEC3".into());
        }
        let positions = p.as_chunks::<3>().0.to_vec();
        let attribute = |name: &str, sizes: &[usize]| -> Result<(Vec<f32>, usize), String> {
            let Some(accessor) = index(attrs, name) else {
                return Ok((vec![], sizes[0]));
            };
            let (data, n) = self.floats(accessor)?;
            if !sizes.contains(&n) || data.len() / n != positions.len() {
                return Err(format!("glTF: invalid {name} accessor"));
            }
            Ok((data, n))
        };
        let normals = attribute("NORMAL", &[3])?.0.as_chunks::<3>().0.to_vec();
        let uvs = attribute("TEXCOORD_0", &[2])?.0.as_chunks::<2>().0.to_vec();
        let uvs1 = attribute("TEXCOORD_1", &[2])?.0.as_chunks::<2>().0.to_vec();
        let tangents = attribute("TANGENT", &[4])?.0.as_chunks::<4>().0.to_vec();
        let (colors, components) = attribute("COLOR_0", &[3, 4])?;
        let colors = colors
            .chunks_exact(components)
            .map(|c| [c[0], c[1], c[2], c.get(3).copied().unwrap_or(1.)])
            .collect();
        let indices: Vec<u32> = match index(prim, "indices") {
            Some(i) => self.indices(i)?,
            None => (0..positions.len() as u32).collect(),
        };
        if indices.iter().any(|&i| i as usize >= positions.len()) {
            return Err("glTF: an index past the vertices".into());
        }
        Ok(Part {
            positions,
            normals,
            uvs,
            uvs1,
            tangents,
            colors,
            indices,
            material,
        })
    }
}

fn texture_map(info: &Json) -> Option<TextureMap> {
    let idx = index(info, "index")?;
    let transform = &info["extensions"]["KHR_texture_transform"];
    let uv1 = index(transform, "texCoord").or_else(|| index(info, "texCoord")) == Some(1);
    let v = |name: &str, i: usize, default| transform[name][i].as_f64().unwrap_or(default) as f32;
    let (sin, cos) = (num(transform, "rotation", 0.) as f32).sin_cos();
    let (x, y) = (v("scale", 0, 1.), v("scale", 1, 1.));
    Some(TextureMap {
        index: idx,
        uv1,
        transform: [
            [cos * x, -sin * y, v("offset", 0, 0.)],
            [sin * x, cos * y, v("offset", 1, 0.)],
        ],
    })
}

fn material(m: &Json) -> Material {
    let pbr = &m["pbrMetallicRoughness"];
    let ext = &m["extensions"];
    let transmission = &ext["KHR_materials_transmission"];
    let strength = num(
        &ext["KHR_materials_emissive_strength"],
        "emissiveStrength",
        1.,
    ) as f32;
    Material {
        name: m["name"].as_str().unwrap_or_default().into(),
        paint_slot: m["name"]
            .as_str()
            .and_then(|name| super::PAINT_NAMES.iter().position(|v| *v == name)
                .or_else(||crate::toon::paint_attr(name).and_then(|a|super::PAINT_ATTRS.iter().position(|v| *v==a)))),
        base_color: [0, 1, 2, 3].map(|i| pbr["baseColorFactor"][i].as_f64().unwrap_or(1.) as f32),
        base_texture: texture_map(&pbr["baseColorTexture"]),
        metallic: num(pbr, "metallicFactor", 1.) as f32,
        roughness: num(pbr, "roughnessFactor", 1.) as f32,
        metallic_roughness_texture: texture_map(&pbr["metallicRoughnessTexture"]),
        normal_texture: texture_map(&m["normalTexture"]),
        normal_scale: num(&m["normalTexture"], "scale", 1.) as f32,
        occlusion_texture: texture_map(&m["occlusionTexture"]),
        occlusion_strength: num(&m["occlusionTexture"], "strength", 1.) as f32,
        emissive: [0, 1, 2]
            .map(|i| m["emissiveFactor"][i].as_f64().unwrap_or(0.) as f32 * strength),
        emissive_texture: texture_map(&m["emissiveTexture"]),
        ior: num(&ext["KHR_materials_ior"], "ior", 1.5) as f32,
        transmission: num(transmission, "transmissionFactor", 0.) as f32,
        transmission_texture: texture_map(&transmission["transmissionTexture"]),
        double_sided: m["doubleSided"].as_bool().unwrap_or(false),
        srgb_colors: false,
        alpha_mode: match m["alphaMode"].as_str() {
            Some("MASK") => AlphaMode::Mask(num(m, "alphaCutoff", 0.5) as f32),
            Some("BLEND") => AlphaMode::Blend,
            _ => AlphaMode::Opaque,
        },
    }
}

/// Accumulate tangent frames in the normal map's UV set, then orthogonalize.
/// A collapsed UV triangle contributes nothing, never NaNs.
pub(super) fn tangents(part: &Part, map: TextureMap) -> Vec<[f32; 4]> {
    let coords = if map.uv1 && !part.uvs1.is_empty() {
        &part.uvs1
    } else {
        &part.uvs
    };
    let mut frames = vec![(Vec3::ZERO, Vec3::ZERO); part.positions.len()];
    for tri in part.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| Vec3::from(part.positions[i as usize]));
        let [u, v, w] = tri.map(|i| {
            let [x, y] = coords[i as usize];
            glam::Vec2::from(map.transform.map(|[s, t, _]| s * x + t * y))
        });
        let (du, dv) = (v - u, w - u);
        let det = du.perp_dot(dv);
        if det.abs() < 1e-12 {
            continue;
        }
        let t = ((b - a) * dv.y - (c - a) * du.y) / det;
        let bt = ((c - a) * du.x - (b - a) * dv.x) / det;
        for &i in tri {
            frames[i as usize].0 += t;
            frames[i as usize].1 += bt;
        }
    }
    frames
        .into_iter()
        .zip(&part.normals)
        .map(|((t, b), n)| {
            let n = Vec3::from(*n);
            let t = (t - n * t.dot(n))
                .try_normalize()
                .unwrap_or_else(|| n.any_orthonormal_vector());
            t.extend(if n.cross(t).dot(b) < 0. { -1. } else { 1. })
                .to_array()
        })
        .collect()
}

/// A node's own transform: `matrix`, or translation · rotation · scale.
fn local(node: &Json) -> Place {
    let m = arr(node, "matrix");
    if m.len() == 16 {
        let v: Vec<f32> = m.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect();
        return Place {
            matrix: Some(Mat4::from_cols_slice(&v)),
            ..Place::default()
        };
    }
    let vec = |key: &str, default: [f32; 4], n: usize| {
        let a = arr(node, key);
        let mut out = default;
        if a.len() == n {
            for (k, x) in a.iter().enumerate() {
                out[k] = x.as_f64().unwrap_or(0.0) as f32;
            }
        }
        out
    };
    let t = vec("translation", [0.0; 4], 3);
    let r = vec("rotation", [0.0, 0.0, 0.0, 1.0], 4);
    let s = vec("scale", [1.0; 4], 3);
    Place {
        translation: Vec3::new(t[0], t[1], t[2]),
        rotation: Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize(),
        scale: Vec3::new(s[0], s[1], s[2]),
        matrix: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compression_requires_a_readable_fallback() {
        use serde_json::json;
        let mut doc = json!({
            "accessors":[{}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},
                "extensions":{"KHR_draco_mesh_compression":{}}}]}],
            "images":[{"uri":"base.png"},{"mimeType":"image/ktx2"}],
            "textures":[{"extensions":{"KHR_texture_basisu":{"source":1}}}]
        });
        assert!(compression(&doc).unwrap_err().contains("Draco"));
        doc["accessors"][0]["bufferView"] = json!(0);
        assert!(compression(&doc).unwrap_err().contains("KTX2"));
        doc["textures"][0]["source"] = json!(0);
        assert!(compression(&doc).is_ok());
        doc["extensionsRequired"] = json!(["KHR_texture_basisu"]);
        assert!(compression(&doc).unwrap_err().contains("KTX2"));
    }

    #[test]
    fn strided_attributes_must_fit_before_allocation() {
        assert!(validate_range(36, 8, 16, 12, 2).is_ok());
        assert!(validate_range(35, 8, 16, 12, 2).is_err());
        assert!(validate_range(36, 0, 16, 12, usize::MAX).is_err());
    }

    #[test]
    fn reads_a_triangle_through_its_node() {
        // Three positions (float32) then three u16 indices, in a data URI.
        let mut bin: Vec<u8> = Vec::new();
        for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend(v.to_le_bytes());
        }
        for i in [0u16, 1, 2] {
            bin.extend(i.to_le_bytes());
        }
        const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = String::new();
        for chunk in bin.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for k in 0..4 {
                if k <= chunk.len() {
                    text.push(B64[(n >> (18 - 6 * k) & 63) as usize] as char);
                } else {
                    text.push('=');
                }
            }
        }
        let doc = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
            "nodes":[{{"mesh":0,"translation":[0,0,5]}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
            "buffers":[{{"byteLength":{len},"uri":"data:application/octet-stream;base64,{text}"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":6}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}]}}"#,
            len = bin.len()
        );
        let dir = std::env::temp_dir().join(format!("bae-gltf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.gltf");
        std::fs::write(&path, doc).unwrap();
        let model = load(&path, None).unwrap();
        assert_eq!(model.parts.len(), 1);
        assert_eq!(model.parts[0].indices, [0, 1, 2]);
        assert_eq!(
            model.parts[0].positions[1],
            [1.0, 0.0, 5.0],
            "placed by its node"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn base64_decodes_data_uris() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("AAECAw==").unwrap(), [0, 1, 2, 3]);
    }
}
