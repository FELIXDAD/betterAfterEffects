//! A self-contained material chart shared with the glTF sample viewer.
//! Five boxes isolate normal, metal/roughness, emission, cutout, and transmission.
//! The sphere uses every slot, with vertex colour and two UV sets.

use bae_model::PrimPath;
use bae_render::light::{EnvironmentSource, Falloff, Light, LightKind, ShadowMode};
use bae_render::{
    LayerContent, ModelRef, OutputAlpha, RenderComp, RenderLayer, RenderRequest, Renderer, model,
};
use glam::{DMat4, DVec3, Vec3};
use serde_json::{Value as Json, json};
use std::path::Path;
use std::sync::Arc;

fn path(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

#[derive(Default)]
struct Chart {
    data: Vec<u8>,
    views: Vec<Json>,
    accessors: Vec<Json>,
    primitives: Vec<Json>,
}

impl Chart {
    fn stream(&mut self, bytes: &[u8], kind: &str, ty: u32, count: usize) -> usize {
        let id = self.views.len();
        self.views
            .push(json!({"buffer":0,"byteOffset":self.data.len(),"byteLength":bytes.len()}));
        self.data.extend_from_slice(bytes);
        self.accessors
            .push(json!({"componentType":ty,"type":kind,"count":count,"bufferView":id}));
        id
    }

    fn object(&mut self, id: usize) {
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();
        let mut uv1 = Vec::new();
        let mut colors = Vec::new();
        let mut indices = Vec::<u32>::new();
        let sphere = id == 5;
        let (w, h) = if sphere { (48, 24) } else { (1, 1) };
        let center = Vec3::X * (id as f32 - 2.5);
        let faces = if sphere { 1 } else { 6 };
        for n in [Vec3::Z, -Vec3::Z, Vec3::Y, -Vec3::Y, Vec3::X, -Vec3::X]
            .into_iter()
            .take(faces)
        {
            let x = if n.y.abs() > 0.5 {
                Vec3::X
            } else {
                Vec3::Y.cross(n)
            };
            let y = n.cross(x);
            for j in 0..=h {
                for i in 0..=w {
                    let (u, v) = (i as f32 / w as f32, j as f32 / h as f32);
                    let (offset, normal) = if sphere {
                        let (s, c) = (std::f32::consts::TAU * u).sin_cos();
                        let (sy, cy) = (std::f32::consts::PI * (v - 0.5)).sin_cos();
                        let p = Vec3::new(s * cy, sy, c * cy);
                        (p * 0.46, p)
                    } else {
                        ((n + x * (2. * u - 1.) + y * (2. * v - 1.)) * 0.39, n)
                    };
                    let a = positions.len() as u32;
                    positions.push((center + offset).to_array());
                    normals.push(normal.to_array());
                    uvs.push([u, 1. - v]);
                    uv1.push([v, 1. - u]);
                    colors.push(if sphere {
                        [255u8, (100. + 155. * v) as u8, 200, 255]
                    } else {
                        [255; 4]
                    });
                    if i < w && j < h {
                        let b = a + w + 1;
                        indices.extend([a, a + 1, b, b, a + 1, b + 1]);
                    }
                }
            }
        }
        let pos = self.stream(
            bytemuck::cast_slice(&positions),
            "VEC3",
            5126,
            positions.len(),
        );
        self.accessors[pos]["min"] = json!(
            positions
                .iter()
                .fold(Vec3::splat(f32::MAX), |p, v| p.min((*v).into()))
                .to_array()
        );
        self.accessors[pos]["max"] = json!(
            positions
                .iter()
                .fold(Vec3::splat(f32::MIN), |p, v| p.max((*v).into()))
                .to_array()
        );
        let n = self.stream(bytemuck::cast_slice(&normals), "VEC3", 5126, normals.len());
        let uv = self.stream(bytemuck::cast_slice(&uvs), "VEC2", 5126, uvs.len());
        let second = self.stream(bytemuck::cast_slice(&uv1), "VEC2", 5126, uv1.len());
        let c = self.stream(bytemuck::cast_slice(&colors), "VEC4", 5121, colors.len());
        self.accessors[c]["normalized"] = json!(true);
        let ix = self.stream(
            bytemuck::cast_slice(&indices),
            "SCALAR",
            5125,
            indices.len(),
        );
        self.primitives.push(json!({"attributes":{"POSITION":pos,"NORMAL":n,"TEXCOORD_0":uv,"TEXCOORD_1":second,"COLOR_0":c},"indices":ix,"material":id}));
    }
}

fn chart(dir: &Path) -> std::path::PathBuf {
    let mut chart = Chart::default();
    for i in 0..6 {
        chart.object(i);
    }
    let mut images = vec![];
    let mut textures = vec![];
    for k in 0..6 {
        let name = format!("map{k}.png");
        let image = image::RgbaImage::from_fn(32, 32, |x, y| {
            let odd = (x / 8 + y / 8) % 2 != 0;
            image::Rgba(match k {
                0 => {
                    if odd {
                        [55, 128, 232, 0]
                    } else {
                        [174, 213, 243, 255]
                    }
                }
                1 => {
                    if x < 16 {
                        [255, 210, 0, 255]
                    } else {
                        [255, 46, 255, 255]
                    }
                }
                2 => [if odd { 202 } else { 54 }, 128, 231, 255],
                3 => {
                    if odd {
                        [128, 28, 8, 255]
                    } else {
                        [12, 12, 12, 255]
                    }
                }
                4 => [if odd { 32 } else { 255 }, 0, 0, 255],
                _ => [128, 0, 0, 255],
            })
        });
        image.save(dir.join(&name)).unwrap();
        images.push(json!({"uri":name}));
        textures.push(json!({"source":k}));
    }
    let basic = json!({"baseColorFactor":[0.36,0.51,0.75,1],"metallicFactor":0});
    let strength = json!({"KHR_materials_emissive_strength":{"emissiveStrength":2.0}});
    let glass = json!({"KHR_materials_transmission":{"transmissionFactor":0.8,"transmissionTexture":{"index":5}},"KHR_materials_ior":{"ior":1.4}});
    let mut combined = glass.clone();
    combined["KHR_materials_emissive_strength"] =
        strength["KHR_materials_emissive_strength"].clone();
    let materials = json!([
        {"pbrMetallicRoughness":basic,"normalTexture":{"index":2,"scale":0.9}},
        {"pbrMetallicRoughness":{"baseColorFactor":[0.85,0.42,0.08,1],"metallicRoughnessTexture":{"index":1}}},
        {"pbrMetallicRoughness":{"baseColorFactor":[0,0,0,1],"metallicFactor":0},"emissiveTexture":{"index":3},"emissiveFactor":[1,1,1],"extensions":strength},
        {"pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicFactor":0},"alphaMode":"MASK","alphaCutoff":0.5,"doubleSided":true},
        {"pbrMetallicRoughness":basic,"extensions":glass},
        {"pbrMetallicRoughness":{"baseColorTexture":{"index":0,"extensions":{"KHR_texture_transform":{"texCoord":1,"offset":[0.1,0.2],"scale":[2,1],"rotation":0.4}}},"metallicRoughnessTexture":{"index":1}},
         "normalTexture":{"index":2,"texCoord":1},"occlusionTexture":{"index":4,"strength":0.85},
         "emissiveTexture":{"index":3},"emissiveFactor":[0.3,0.4,0.4],"extensions":combined,
         "alphaMode":"BLEND","doubleSided":true}
    ]);
    let doc = json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "extensionsUsed":["KHR_materials_ior","KHR_materials_transmission","KHR_texture_transform","KHR_materials_emissive_strength"],
        "meshes":[{"primitives":chart.primitives}],"materials":materials,"images":images,"textures":textures,
        "buffers":[{"uri":"scene.bin","byteLength":chart.data.len()}],"bufferViews":chart.views,"accessors":chart.accessors});
    std::fs::write(dir.join("scene.bin"), chart.data).unwrap();
    let file = dir.join("scene.gltf");
    std::fs::write(&file, doc.to_string()).unwrap();
    file
}

fn scene(file: &Path, w: u32, h: u32) -> RenderComp {
    let mut comp = RenderComp::new(path("/comps/main"), w, h);
    let mut layer = RenderLayer::new(
        path("/comps/main/layers/chart"),
        LayerContent::Model(ModelRef {
            asset: path("/assets/chart"),
            file: Some(file.to_owned()),
        }),
    );
    layer.matrix_3d = Some(
        DMat4::from_translation(DVec3::new(f64::from(w) / 2., f64::from(h) / 2., 0.))
            * DMat4::from_scale(DVec3::splat(f64::from(w) / 7. / 512.)),
    );
    layer.material.casts_shadows = ShadowMode::On;
    comp.layers.push(layer);
    comp
}

fn light(kind: LightKind) -> Light {
    Light {
        kind,
        world: DMat4::from_translation(DVec3::new(-160., -250., -600.)),
        point_of_interest: DVec3::new(350., 110., 0.),
        color: [1.; 3],
        intensity: 100.,
        cone_angle: 90.,
        cone_feather: 50.,
        falloff: Falloff::None,
        radius: 500.,
        falloff_distance: 500.,
        casts_shadows: false,
        shadow_darkness: 100.,
        shadow_diffusion: 0.,
        scope_below: None,
        environment: None,
    }
}

#[test]
fn imported_material_chart() {
    let dir = tempfile::tempdir().unwrap();
    let file = chart(dir.path());
    let mesh = model::load(&file).unwrap();
    assert_eq!(mesh.parts.len(), 6);
    assert_eq!(mesh.materials[2].emissive, [2.; 3]);
    assert!(mesh.materials[5].base_texture.unwrap().uv1);
    assert_eq!(mesh.materials[5].ior, 1.4);
    assert_eq!(mesh.materials[5].occlusion_strength, 0.85);
    assert!(mesh.parts[5].colors[0][1] < 0.4);
    for i in [0, 5] {
        let p = &mesh.parts[i];
        assert_eq!(p.tangents.len(), p.positions.len());
        assert!(p.tangents.iter().flatten().all(|v| v.is_finite()));
    }
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu);
    let mut comp = scene(&file, 700, 220);
    let mut sky = RenderComp::new(path("/comps/sky"), 128, 64);
    sky.layers.push(RenderLayer::new(
        path("/comps/sky/layers/sky"),
        LayerContent::Solid {
            width: 128,
            height: 32,
            color: [1., 0.95, 0.9, 1.],
        },
    ));
    let mut src = RenderLayer::new(
        path("/comps/main/layers/environment"),
        LayerContent::Comp(Arc::new(sky)),
    );
    src.visible = false;
    comp.layers.push(src);
    let mut env = light(LightKind::Environment);
    env.environment = Some(EnvironmentSource {
        layer: 1,
        background: None,
    });
    let mut shadow = light(LightKind::Parallel);
    shadow.casts_shadows = true;
    for (name, lamp) in [
        ("env", env),
        ("point", light(LightKind::Point)),
        ("parallel", light(LightKind::Parallel)),
        ("shadow", shadow),
    ] {
        comp.lights = vec![lamp];
        if name == "shadow" {
            let mut wall = RenderLayer::new(
                path("/comps/main/layers/wall"),
                LayerContent::Solid {
                    width: 900,
                    height: 400,
                    color: [0.7, 0.7, 0.7, 1.],
                },
            );
            wall.matrix_3d = Some(DMat4::from_translation(DVec3::new(-100., -90., 90.)));
            comp.layers.push(wall);
        }
        let frame = r.render_frame(&comp, &RenderRequest::full()).unwrap();
        assert!(
            !frame.incomplete && frame.warnings.is_empty(),
            "{:?}",
            frame.warnings
        );
        let picture = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        let rgba = image::RgbaImage::from_raw(700, 220, picture.data).unwrap();
        if name == "shadow" {
            // A thin strip of the shadow falls just past the metal box.
            assert!(rgba.get_pixel(245, 110)[0].saturating_add(45) < rgba.get_pixel(250, 40)[0]);
            continue;
        }
        if name == "point" {
            let normal = |x| rgba.get_pixel(x, 100)[0];
            assert!(normal(60).abs_diff(normal(80)) > 15);
        }
        if name != "env" {
            let metal = |x| rgba.get_pixel(x, 100)[1];
            assert!(metal(165).abs_diff(metal(215)) > 35);
        }
        let alpha = |x| rgba.get_pixel(x, 110)[3];
        assert_eq!(alpha(100), 255);
        assert!(
            (145..=165).contains(&alpha(500)),
            "transmission {name} {}",
            alpha(500)
        );
        let cut: Vec<_> = (375..425).map(alpha).collect();
        assert!(
            cut.contains(&0) && cut.contains(&255),
            "{name} cutout {cut:?}"
        );
        assert!(
            (270..330).any(|x| rgba.get_pixel(x, 100)[0] > 140),
            "emission {name}"
        );
        assert!((570..630).any(|x| alpha(x) > 0), "sphere {name}");
    }

    // Layer options modulate the material without darkening its emission.
    comp.layers.pop();
    comp.lights = vec![light(LightKind::Parallel)];
    comp.layers[0].material.diffuse = 0.;
    comp.layers[0].material.specular_intensity = 0.;
    let frame = r.render_frame(&comp, &RenderRequest::full()).unwrap();
    let image = r.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    let rgba = image::RgbaImage::from_raw(700, 220, image.data).unwrap();
    assert_eq!(rgba.get_pixel(100, 110).0, [0, 0, 0, 255]);
    assert!((270..330).any(|x| rgba.get_pixel(x, 100)[0] > 140));
}
