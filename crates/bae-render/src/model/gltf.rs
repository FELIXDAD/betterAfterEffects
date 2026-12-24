//! glTF 2.0 (`.gltf` with external, embedded or data-URI buffers, and binary
//! `.glb`): the default scene's meshes through the node hierarchy, their
//! metallic-roughness materials and per-slot texture coordinates. Animation, skins and
//! morph targets are not read (the model is drawn at rest).

use std::path::Path;

use glam::{Mat3, Mat4, Quat, Vec3};
use serde_json::Value as Json;

use super::{AlphaMode, Material, Model, ModelCamera, ModelLight, Part, Texture, TextureMap};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

pub(super) fn load(path: &Path) -> Result<Model, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let (json, bin) = if bytes.len() >= 12 && u32_at(&bytes, 0) == GLB_MAGIC {
        glb_chunks(&bytes)?
    } else {
        (bytes.as_slice(), None)
    };
    let doc: Json = bae_model::read_json(json).map_err(|e| format!("glTF: {e}"))?;
    compression(&doc).map_err(|codec| format!("glTF: unsupported compression: {codec}"))?;
    let reader = Reader::new(&doc, dir, bin)?;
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

/// The box of its meshes, and the transform of its only top node.
type Quick = (Option<[[f32; 3]; 2]>, Option<Mat4>);

pub(super) fn probe(path: &Path) -> Result<Quick, &'static str> {
    let Ok(bytes) = std::fs::read(path) else {
        return Ok((None, None));
    };
    let json = if bytes.len() >= 12 && u32_at(&bytes, 0) == GLB_MAGIC {
        let Ok((json, _)) = glb_chunks(&bytes) else {
            return Ok((None, None));
        };
        json
    } else {
        &bytes
    };
    let Ok(doc) = bae_model::read_json(json) else {
        return Ok((None, None));
    };
    compression(&doc)?;
    Ok((quick_bounds(&doc), top_node(&doc)))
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
        [one] => arr(doc, "nodes").get(one).map(local_matrix),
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
        let world = parent * local_matrix(node);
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
        Ok(Self { doc, dir, buffers })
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
        let view = index(a, "bufferView").ok_or("glTF: accessor without data")?;
        let (data, stride) = self.view(view)?;
        let offset = num(a, "byteOffset", 0.0) as usize;
        let stride = stride.unwrap_or(size * n);
        validate_range(data.len(), offset, stride, size * n, count)?;
        let mut out = vec![0.0f32; count * n];
        for e in 0..count {
            for c in 0..n {
                let at = offset + e * stride + c * size;
                let b = data
                    .get(at..at + size)
                    .ok_or("glTF: accessor past its view")?;
                out[e * n + c] = match kind {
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
    fn textures(&self) -> Vec<Texture> {
        arr(self.doc, "textures")
            .iter()
            .map(|t| {
                let image = index(t, "source").and_then(|i| arr(self.doc, "images").get(i));
                let bytes = image.and_then(|img| {
                    if let Some(uri) = img.get("uri").and_then(Json::as_str) {
                        Self::uri(self.dir, uri).ok()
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
        let mut parts: Vec<Part> = Vec::new();
        let roots = top_nodes(self.doc);
        let mut stack: Vec<(usize, Mat4, usize)> = roots
            .into_iter()
            .rev()
            .map(|n| (n, Mat4::IDENTITY, 0))
            .collect();
        let (mut cameras, mut lights) = (Vec::new(), Vec::new());
        while let Some((n, parent, depth)) = stack.pop() {
            let Some(node) = arr(self.doc, "nodes").get(n) else {
                continue;
            };
            if depth > 64 {
                return Err("glTF: node hierarchy too deep".into());
            }
            let world = parent * local_matrix(node);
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
                for prim in arr(mesh, "primitives") {
                    if num(prim, "mode", 4.0) as u32 != 4 {
                        continue;
                    }
                    let material = index(prim, "material")
                        .filter(|&m| m < default_material)
                        .unwrap_or(default_material);
                    parts.push(self.primitive(prim, &world, material)?);
                }
            }
            for c in arr(node, "children").iter().rev().filter_map(Json::as_u64) {
                stack.push((c as usize, world, depth + 1));
            }
        }
        Ok(Model {
            parts,
            materials,
            textures: self.textures(),
            bounds_cache: Default::default(),
            centre: [0.0; 3],
            size: 1.0,
            cameras,
            lights,
            top: top_node(self.doc),
        })
    }

    fn primitive(&self, prim: &Json, world: &Mat4, material: usize) -> Result<Part, String> {
        let attrs = &prim["attributes"];
        let position = index(attrs, "POSITION").ok_or("glTF: a primitive without positions")?;
        let (p, width) = self.floats(position)?;
        if width != 3 {
            return Err("glTF: POSITION must be VEC3".into());
        }
        let linear = Mat3::from_mat4(*world);
        let mirrored = linear.determinant() < 0.;
        let normal_matrix = linear.inverse().transpose();
        let positions: Vec<[f32; 3]> = p
            .as_chunks::<3>()
            .0
            .iter()
            .map(|v| {
                world
                    .transform_point3(Vec3::new(v[0], v[1], v[2]))
                    .to_array()
            })
            .collect();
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
        let normals = attribute("NORMAL", &[3])?
            .0
            .as_chunks::<3>()
            .0
            .iter()
            .map(|n| {
                (normal_matrix * Vec3::from(*n))
                    .normalize_or_zero()
                    .to_array()
            })
            .collect();
        let uvs = attribute("TEXCOORD_0", &[2])?.0.as_chunks::<2>().0.to_vec();
        let uvs1 = attribute("TEXCOORD_1", &[2])?.0.as_chunks::<2>().0.to_vec();
        let tangents = attribute("TANGENT", &[4])?
            .0
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[x, y, z, w]| {
                (linear * Vec3::new(x, y, z))
                    .normalize_or_zero()
                    .extend(if mirrored { -w } else { w })
                    .to_array()
            })
            .collect();
        let (colors, components) = attribute("COLOR_0", &[3, 4])?;
        let colors = colors
            .chunks_exact(components)
            .map(|c| [c[0], c[1], c[2], c.get(3).copied().unwrap_or(1.)])
            .collect();
        let mut indices = match index(prim, "indices") {
            Some(i) => self.indices(i)?,
            None => (0..positions.len() as u32).collect(),
        };
        if mirrored {
            for t in indices.as_chunks_mut::<3>().0 {
                t.swap(1, 2);
            }
        }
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
fn local_matrix(node: &Json) -> Mat4 {
    let m = arr(node, "matrix");
    if m.len() == 16 {
        let v: Vec<f32> = m.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect();
        return Mat4::from_cols_slice(&v);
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
    Mat4::from_scale_rotation_translation(
        Vec3::new(s[0], s[1], s[2]),
        Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize(),
        Vec3::new(t[0], t[1], t[2]),
    )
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
        let model = load(&path).unwrap();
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
