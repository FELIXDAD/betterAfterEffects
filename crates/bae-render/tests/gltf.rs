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
            file: Some(bae_render::model::ModelFile::from(file)),
            playing: None,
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

/// Shading once per pixel stays close to the average of 8 × 8 pixels each
/// shaded: outlines, minified textures and highlights finer than a pixel.
/// A smooth ball of 0.3 units (153.6 px) of one material.
fn ball(dir: &Path, base: f32, metal: f32, rough: f32) -> std::path::PathBuf {
    let (w, h) = (128u32, 64u32);
    let (mut data, mut normals) = (Vec::<f32>::new(), Vec::new());
    let mut indices = Vec::<u32>::new();
    for j in 0..=h {
        for i in 0..=w {
            let (s, c) = (std::f32::consts::TAU * i as f32 / w as f32).sin_cos();
            let (sy, cy) = (std::f32::consts::PI * (j as f32 / h as f32 - 0.5)).sin_cos();
            let n = [s * cy, sy, c * cy];
            data.extend(n.map(|v| v * 0.3));
            normals.extend(n);
            if i < w && j < h {
                let (a, b) = (j * (w + 1) + i, (j + 1) * (w + 1) + i);
                indices.extend([a, a + 1, b, b, a + 1, b + 1]);
            }
        }
    }
    let count = normals.len() / 3;
    data.extend(normals);
    let mut bytes = bytemuck::cast_slice::<f32, u8>(&data).to_vec();
    bytes.extend_from_slice(bytemuck::cast_slice(&indices));
    let part = count * 12;
    let doc = json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1},"indices":2,"material":0}]}],
        "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[base,base,base,1],"metallicFactor":metal,"roughnessFactor":rough}}],
        "buffers":[{"uri":"ball.bin","byteLength":bytes.len()}],
        "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":part},{"buffer":0,"byteOffset":part,"byteLength":part},
            {"buffer":0,"byteOffset":2*part,"byteLength":4*indices.len()}],
        "accessors":[{"bufferView":0,"componentType":5126,"type":"VEC3","count":count,"min":[-0.3,-0.3,-0.3],"max":[0.3,0.3,0.3]},
            {"bufferView":1,"componentType":5126,"type":"VEC3","count":count},
            {"bufferView":2,"componentType":5125,"type":"SCALAR","count":indices.len()}]});
    std::fs::write(dir.join("ball.bin"), bytes).unwrap();
    let file = dir.join(format!("ball-{base}-{metal}-{rough}.gltf"));
    std::fs::write(&file, doc.to_string()).unwrap();
    file
}

/// A comp without lights: After Effects 26.2.1 lights a model with a hidden
/// environment light. Its levels on a ball seen by the default camera.
#[test]
fn a_model_without_lights_is_lit_as_in_after_effects() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut r = Renderer::new(gpu);
    let at = [
        (300, 300),
        (240, 240),
        (350, 230),
        (250, 380),
        (385, 330),
        (300, 190),
    ];
    for ((base, metal, rough), want, most) in [
        (
            (0.2, 0., 1.),
            [
                [137, 134, 131],
                [136, 133, 131],
                [158, 155, 152],
                [81, 79, 77],
                [137, 134, 131],
                [156, 153, 150],
            ],
            2,
        ),
        (
            (0.5, 1., 1.),
            [
                [203, 199, 195],
                [202, 198, 195],
                [234, 229, 225],
                [122, 120, 118],
                [203, 199, 195],
                [231, 226, 222],
            ],
            2,
        ),
        (
            (0.5, 1., 0.6),
            [
                [183, 180, 176],
                [158, 155, 153],
                [255, 255, 255],
                [81, 79, 78],
                [155, 152, 149],
                [199, 196, 194],
            ],
            9,
        ),
        (
            (0., 0., 0.4),
            [
                [37, 36, 36],
                [29, 29, 29],
                [125, 123, 121],
                [11, 10, 10],
                [27, 26, 26],
                [39, 39, 38],
            ],
            11,
        ),
    ] {
        let file = ball(dir.path(), base, metal, rough);
        let mut comp = scene(&file, 600, 600);
        comp.layers[0].matrix_3d = Some(DMat4::from_translation(DVec3::new(300., 300., 0.)));
        let image = pixels(&mut r, &comp, &RenderRequest::full());
        let got = at.map(|(x, y)| <[u8; 3]>::try_from(&image.get_pixel(x, y).0[..3]).unwrap());
        let off = (got.iter().flatten().zip(want.iter().flatten()))
            .map(|(a, b): (&u8, &u8)| a.abs_diff(*b))
            .max();
        println!("{base} {metal} {rough}: {got:?}, off {off:?}");
        assert!(
            off <= Some(most),
            "{base} {metal} {rough}: {got:?}, not {want:?}"
        );
    }
}

/// A lamp's strength, falloff, cone and angle multiply as display values, and its
/// highlight is as bright as its strength says. After Effects 26.2.1's levels on a ball.
#[test]
fn a_model_under_lamps_is_lit_as_in_after_effects() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut r = Renderer::new(gpu);
    let at = [
        (300, 300),
        (240, 240),
        (350, 230),
        (250, 380),
        (385, 330),
        (300, 190),
    ];
    let lamp = |kind, place: [f64; 3], intensity| Light {
        world: DMat4::from_translation(place.into()),
        point_of_interest: DVec3::new(300., 300., 0.),
        intensity,
        ..light(kind)
    };
    let (above, below) = ([300., -100., -600.], [-200., 500., -500.]);
    let point = |place, intensity| lamp(LightKind::Point, place, intensity);
    let near = Light {
        falloff: Falloff::Smooth,
        falloff_distance: 400.,
        ..point(above, 100.)
    };
    let cone = Light {
        cone_angle: 24.,
        ..lamp(LightKind::Spot, [300., 300., -600.], 100.)
    };
    let ambient = lamp(LightKind::Ambient, [0.; 3], 50.);
    let (matt, metal, mixed) = ((0.8, 0., 1.), (0.5, 1., 0.4), (0.6, 0.3, 0.3));
    for (what, material, lights, want) in [
        (
            "matt",
            matt,
            vec![point(above, 100.)],
            [171, 202, 211, 63, 109, 231],
        ),
        (
            "matt, two lamps",
            matt,
            vec![point(above, 100.), point(below, 100.)],
            [205, 239, 212, 198, 112, 233],
        ),
        (
            "matt, and a lamp below 0",
            matt,
            vec![point(above, 100.), point(above, -50.)],
            [171, 202, 211, 63, 109, 231],
        ),
        (
            "matt, a cone",
            matt,
            vec![cone],
            [231, 132, 123, 80, 99, 11],
        ),
        (
            "matt, ambient",
            matt,
            vec![ambient],
            [115, 115, 115, 115, 115, 115],
        ),
        (
            "metal",
            metal,
            vec![point(above, 100.)],
            [108, 106, 122, 20, 39, 113],
        ),
        (
            "metal, half as strong",
            metal,
            vec![point(above, 50.)],
            [72, 67, 79, 7, 19, 69],
        ),
        (
            "metal, falling off",
            metal,
            vec![near],
            [98, 98, 114, 11, 28, 107],
        ),
        (
            "metal, ambient",
            metal,
            vec![ambient],
            [92, 92, 92, 92, 92, 92],
        ),
        (
            "mixed",
            mixed,
            vec![point(above, 100.)],
            [124, 144, 152, 41, 74, 164],
        ),
        (
            "mixed, 80 %",
            mixed,
            vec![point(above, 80.)],
            [99, 115, 122, 32, 59, 131],
        ),
    ] {
        let (base, metal, rough) = material;
        let file = ball(dir.path(), base, metal, rough);
        let mut comp = scene(&file, 600, 600);
        comp.layers[0].matrix_3d = Some(DMat4::from_translation(DVec3::new(300., 300., 0.)));
        comp.lights = lights;
        let image = pixels(&mut r, &comp, &RenderRequest::full());
        let got = at.map(|(x, y)| image.get_pixel(x, y).0[1]);
        println!("{what}: {got:?}");
        assert!(
            got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 2),
            "{what}: {got:?}, not {want:?}"
        );
    }
}

#[test]
fn small_models_are_close_to_supersampled_ones() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    const N: u32 = 8;
    let dir = tempfile::tempdir().unwrap();
    let file = chart(dir.path());
    let mut r = Renderer::new(gpu);
    let request = RenderRequest {
        purpose: bae_render::RenderPurpose::Final,
        ..RenderRequest::full()
    };
    let mut worst = 0f64;
    for turn in [0.1, 0.6, 1.1] {
        let mut at = |k: u32| {
            let (w, h) = (210 * k, 66 * k);
            let mut comp = scene(&file, w, h);
            let base = comp.layers[0].matrix_3d.unwrap();
            comp.layers[0].matrix_3d =
                Some(base * DMat4::from_rotation_z(0.05) * DMat4::from_rotation_y(turn));
            let mut lamp = light(LightKind::Point);
            let place = DVec3::new(-50., -80., -190.) * f64::from(k);
            lamp.world = DMat4::from_translation(place);
            comp.lights.push(lamp);
            pixels(&mut r, &comp, &request)
        };
        let (small, large) = (at(1), at(N));
        // By object, from left to right.
        let mut sums = [0f64; 6];
        for (x, y, p) in small.enumerate_pixels() {
            for (c, &got) in p.0.iter().enumerate() {
                let cell = (0..N * N)
                    .map(|i| f64::from(large.get_pixel(x * N + i % N, y * N + i / N)[c]))
                    .sum::<f64>();
                sums[(x * 6 / small.width()) as usize] +=
                    (f64::from(got) - cell / f64::from(N * N)).powi(2);
            }
        }
        let of = f64::from(4 * small.width() * small.height());
        let error = (sums.iter().sum::<f64>() / of).sqrt();
        let each = sums.map(|s| (6. * s / of).sqrt().round());
        println!("turned {turn}: {error:.2} of 255 from supersampling, {each:?}");
        worst = worst.max(error);
    }
    assert!(worst < 8., "{worst}");
}

/// GPU throughput, including graph construction and submission, without readback.
#[test]
#[ignore = "manual GPU benchmark"]
fn moving_material_chart() {
    use bae_render::{RenderPurpose, RendererConfig};
    let dir = tempfile::tempdir().unwrap();
    let file = chart(dir.path());
    let gpu = bae_gpu::testing::shared_context().expect("benchmark needs a GPU");
    let mut r = Renderer::with_config(
        gpu,
        RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            batch: true,
            ..Default::default()
        },
    );
    let request = RenderRequest {
        purpose: RenderPurpose::Final,
        ..RenderRequest::full()
    };
    for (w, h) in [(1920, 1080), (3840, 2160)] {
        let mut comp = scene(&file, w, h);
        comp.lights.push(light(LightKind::Point));
        let base = comp.layers[0].matrix_3d.unwrap();
        let mut draw = |r: &mut Renderer, i: i64| {
            let angle = (i as f64 * 0.12).sin();
            comp.time = bae_model::Time::from_flicks(i * 23_520_000);
            comp.layers[0].matrix_3d = Some(
                base * DMat4::from_rotation_z(0.24 * angle) * DMat4::from_rotation_y(0.35 * angle),
            );
            let frame = r.render_frame(&comp, &request).unwrap();
            assert!(!frame.incomplete && frame.stats.draw_calls >= 6);
        };
        for i in 0..48 {
            draw(&mut r, i);
        }
        r.wait_idle().unwrap();
        let start = std::time::Instant::now();
        for i in 0..480 {
            draw(&mut r, i);
        }
        r.wait_idle().unwrap();
        println!("{w}x{h} {:.2} fps", 480. / start.elapsed().as_secs_f64());
    }
}

fn pixels(r: &mut Renderer, comp: &RenderComp, request: &RenderRequest) -> image::RgbaImage {
    let frame = r.render_frame(comp, request).unwrap();
    assert!(
        !frame.incomplete && frame.warnings.is_empty(),
        "{:?}",
        frame.warnings
    );
    let img = r.read_rgba8(&frame, OutputAlpha::Premultiplied).unwrap();
    image::RgbaImage::from_raw(img.width, img.height, img.data).unwrap()
}

/// In a 32-bit project the models of a frame are drawn four times, each time with a
/// picture of their depth for the planes around them. On an NVIDIA card (D3D12) a
/// plane behind now and then covered a few pixels of a model in one frame of many.
#[test]
fn a_plane_behind_a_model_stays_behind_it_in_every_frame() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu);
    // Each frame is drawn anew.
    r.set_frame_cache_budget(0);
    let dir = tempfile::tempdir().unwrap();
    let mut comp = scene(&chart(dir.path()), 700, 300);
    let mut backdrop = RenderLayer::new(
        path("/comps/main/layers/backdrop"),
        LayerContent::Solid {
            width: 1000,
            height: 600,
            color: [1., 0., 0., 1.],
        },
    );
    backdrop.matrix_3d = Some(DMat4::from_translation(DVec3::new(-150., -150., 100.)));
    comp.layers.push(backdrop);
    let request = RenderRequest {
        purpose: bae_render::RenderPurpose::Final,
        depth: bae_render::BitDepth::Float32,
        ..RenderRequest::full()
    };
    let first = pixels(&mut r, &comp, &request);
    for frame in 1..12 {
        let now = pixels(&mut r, &comp, &request);
        let off = (now.pixels().zip(first.pixels()))
            .filter(|(a, b)| a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 2))
            .count();
        assert_eq!(off, 0, "pixels of frame {frame}");
    }
}

#[test]
fn silhouette_and_transmission_composite_over_a_plane_once() {
    use bae_render::{BitDepth, RenderPurpose, Resolution};
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu);
    let dir = tempfile::tempdir().unwrap();
    let mut comp = scene(&chart(dir.path()), 700, 300);
    let mut backdrop = RenderLayer::new(
        path("/comps/main/layers/backdrop"),
        LayerContent::Solid {
            width: 1000,
            height: 600,
            color: [1., 0., 0., 1.],
        },
    );
    backdrop.matrix_3d = Some(DMat4::from_translation(DVec3::new(-150., -150., 100.)));
    let base = comp.layers[0].matrix_3d.unwrap();
    comp.layers[0].matrix_3d = Some(base * DMat4::from_rotation_z(0.14));
    let full = RenderRequest {
        purpose: RenderPurpose::Final,
        ..RenderRequest::full()
    };
    for req in [
        full,
        RenderRequest {
            resolution: Resolution::Half,
            ..full
        },
        RenderRequest {
            depth: BitDepth::Float32,
            ..full
        },
    ] {
        let model = pixels(&mut r, &comp, &req);
        // Only opaque boxes in the left half. Slanted silhouettes have
        // quarter, half and three-quarter coverage, with no dark halo.
        let mut bins = [0; 3];
        for (x, _, p) in model.enumerate_pixels() {
            if x < model.width() / 2 && p[3] > 0 && p[3] < 255 {
                let sample = usize::from(p[3]).div_ceil(64) - 1;
                assert!(
                    sample < 3 && (i32::from(p[3]) - (sample as i32 + 1) * 64).abs() <= 2,
                    "{p:?}"
                );
                bins[sample] += 1;
            }
        }
        assert!(bins.iter().all(|&n| n > 20), "{bins:?}");
        comp.layers.push(backdrop.clone());
        let over = pixels(&mut r, &comp, &req);
        comp.layers.pop();
        for (p, b) in model.pixels().zip(over.pixels()) {
            assert_eq!(b[3], 255, "{p:?} over red produced {b:?}");
            assert!(
                b[0].abs_diff(p[0].saturating_add(255 - p[3])) <= 2
                    && b[1].abs_diff(p[1]) <= 2
                    && b[2].abs_diff(p[2]) <= 2,
                "{p:?} over red produced {b:?}"
            );
        }
    }
    let preview = pixels(
        &mut r,
        &comp,
        &RenderRequest {
            resolution: Resolution::Half,
            ..Default::default()
        },
    );
    assert!(
        preview
            .enumerate_pixels()
            .all(|(x, _, p)| x >= preview.width() / 2 || matches!(p[3], 0 | 255))
    );
}

#[test]
fn shutter_averages_resolved_model_samples_and_lens_keeps_focus() {
    use bae_render::{CompMotionBlur, LayerSample};
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut r = Renderer::new(gpu);
    let dir = tempfile::tempdir().unwrap();
    let mut comp = scene(&chart(dir.path()), 350, 130);
    let req = RenderRequest::full();
    let base = comp.layers[0].matrix_3d.unwrap();
    // Keep the chart below display white: 8-bit readback would clip bright
    // metal highlights before the reference average.
    comp.layers[0].material.accepts_lights = false;
    let mut stills = vec![];
    let samples = [-11., 11.].map(|x| {
        let matrix_3d = Some(DMat4::from_translation(DVec3::X * x) * base);
        comp.layers[0].matrix_3d = matrix_3d;
        stills.push(pixels(&mut r, &comp, &req));
        LayerSample {
            matrix_3d,
            transform: glam::DAffine2::IDENTITY,
        }
    });
    comp.layers[0].matrix_3d = Some(base);
    comp.layers[0].motion_samples = samples.into();
    comp.motion_blur = Some(Arc::new(CompMotionBlur {
        times: vec![
            bae_model::Time::from_flicks(0),
            bae_model::Time::from_flicks(1),
        ],
        cameras: vec![None; 2],
        lights: vec![],
        adaptive_limit: 128,
    }));
    let exposed = pixels(&mut r, &comp, &req);
    for (i, &v) in exposed.as_raw().iter().enumerate() {
        let expected = (u16::from(stills[0].as_raw()[i]) + u16::from(stills[1].as_raw()[i])) / 2;
        assert!(
            u16::from(v).abs_diff(expected) <= 2,
            "{i} = {v}, expected {expected}"
        );
    }
    comp.motion_blur = None;
    comp.layers[0].motion_samples = Arc::default();
    let mut camera = comp.view_camera();
    camera.depth_of_field = true;
    camera.aperture = 30.;
    camera.focus_distance = camera.zoom - 0.39 * 50.;
    comp.camera = Some(camera);
    let focus = pixels(&mut r, &comp, &req);
    camera.focus_distance *= 0.6;
    comp.camera = Some(camera);
    let blurred = pixels(&mut r, &comp, &req);
    let soft = |img: &image::RgbaImage| {
        img.enumerate_pixels()
            .filter(|(x, _, p)| *x < 150 && (10..245).contains(&p[3]))
            .count()
    };
    assert!(
        soft(&blurred) > soft(&focus) + 500,
        "{} vs {}",
        soft(&blurred),
        soft(&focus)
    );
}

// A one-texel line on the interior of two large triangles. Polygon coverage
// alone cannot antialias this kind of highlight.
#[cfg(feature = "media")]
mod bright_edge {
    use super::*;
    use bae_media::{AlphaMode, CpuFrame, PixelAspect, PixelFormat};
    use bae_render::export::{ExportReadback, ReadbackFormat};

    const ANGLE: f64 = 0.075;

    fn stripe(dir: &Path, width: u32, height: u32) -> RenderComp {
        let mut data = Chart::default();
        let p = [
            [-0.5f32, -0.5, 0.],
            [0.5, -0.5, 0.],
            [0.5, 0.5, 0.],
            [-0.5, 0.5, 0.],
        ];
        let uv = [[0f32, 1.], [1., 1.], [1., 0.], [0., 0.]];
        let positions = data.stream(bytemuck::cast_slice(&p), "VEC3", 5126, 4);
        data.accessors[positions]["min"] = json!([-0.5, -0.5, 0]);
        data.accessors[positions]["max"] = json!([0.5, 0.5, 0]);
        let coords = data.stream(bytemuck::cast_slice(&uv), "VEC2", 5126, 4);
        let indices = data.stream(
            bytemuck::cast_slice(&[0u16, 1, 2, 0, 2, 3]),
            "SCALAR",
            5123,
            6,
        );
        image::RgbaImage::from_fn(4, 512, |_, y| {
            image::Rgba(if y == 255 { [255; 4] } else { [0, 0, 0, 255] })
        })
        .save(dir.join("line.png"))
        .unwrap();
        let doc = json!({
            "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":positions,"TEXCOORD_0":coords},"indices":indices,"material":0}]}],
            "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[0,0,0,1]},"emissiveTexture":{"index":0},"emissiveFactor":[1,1,1]}],
            "images":[{"uri":"line.png"}],"textures":[{"source":0}],
            "buffers":[{"uri":"line.bin","byteLength":data.data.len()}],
            "bufferViews":data.views,"accessors":data.accessors
        });
        std::fs::write(dir.join("line.bin"), data.data).unwrap();
        let file = dir.join("line.gltf");
        std::fs::write(&file, doc.to_string()).unwrap();
        let mut comp = scene(&file, width, height);
        // 192 / 512 = 0.375 screen pixels per source texel.
        let (w, h) = (f64::from(width), f64::from(height));
        comp.layers[0].matrix_3d = Some(
            DMat4::from_translation(DVec3::new(w / 2., h / 2., 0.))
                * DMat4::from_rotation_z(ANGLE)
                * DMat4::from_scale(DVec3::new((w - 32.) / 512., 192. / 512., 1.)),
        );
        comp
    }

    fn render(dir: &Path, w: u32, h: u32) -> Option<CpuFrame> {
        let gpu = bae_gpu::testing::shared_context()?;
        let mut r = Renderer::new(gpu.clone());
        let mut output = ExportReadback::new(gpu, 1);
        let comp = stripe(dir, w, h);
        let req = RenderRequest {
            purpose: bae_render::RenderPurpose::Final,
            depth: bae_render::BitDepth::Bpc16,
            ..Default::default()
        };
        let frame = r.render_frame(&comp, &req).unwrap();
        assert!(!frame.incomplete && frame.warnings.is_empty());
        output
            .submit(
                &mut r,
                &frame,
                OutputAlpha::Over([0.; 3]),
                ReadbackFormat::Rgba16Float,
                0,
            )
            .unwrap();
        let picture = output.wait_next().unwrap().unwrap();
        Some(CpuFrame {
            width: w,
            height: h,
            format: PixelFormat::Rgba16Float,
            data: picture.data,
            alpha: AlphaMode::Opaque,
            color: bae_media::ColorInfo::srgb(),
            pixel_aspect: PixelAspect::SQUARE,
        })
    }

    fn gaps(image: &CpuFrame) -> usize {
        (32..image.width - 32)
            .filter(|&x| {
                let center = f64::from(image.height) / 2.
                    + ANGLE.tan() * (f64::from(x) - f64::from(image.width) / 2.);
                let y = center as u32;
                let brightest = (y - 2..=y + 2)
                    .map(|j| (image.pixel_f32(x, j)[0] * 1023.).round() as u32)
                    .max()
                    .unwrap();
                brightest < 64
            })
            .count()
    }

    #[test]
    fn emissive_stripe_survives_main10_input() {
        let dir = tempfile::tempdir().unwrap();
        let Some(image) = render(dir.path(), 512, 256) else {
            return;
        };
        assert_eq!(gaps(&image), 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "manual 4K HEVC Main 10 hardware round trip"]
    fn hevc_main10_round_trip() {
        use bae_media::{
            EncodeSettings, FrameRate, FrameRequest, MediaEncoders, MediaFormats, VideoCodec,
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("line.mp4");
        let mut settings =
            EncodeSettings::new(&file, VideoCodec::Hevc, 3840, 2160, FrameRate::FPS_30);
        settings.bit_depth = 10;
        settings.bit_rate = Some(80_000_000);
        let mut image = render(dir.path(), 3840, 2160).unwrap();
        image.color = settings.color.clone();
        let before = gaps(&image);
        let mut encoder = MediaEncoders::builtin().create(&settings).unwrap();
        encoder.push_frame_owned(image).unwrap();
        encoder.finish().unwrap();
        let mut source = MediaFormats::builtin()
            .open(&file, &Default::default())
            .unwrap();
        assert_eq!(source.info().video.as_ref().unwrap().bit_depth, 10);
        let decoded = source.decode_cpu(&FrameRequest::new(0)).unwrap();
        let after = gaps(&decoded);
        println!(
            "4K Main 10 gaps in {} columns: input {before}, decoded {after}",
            decoded.width - 64
        );
        assert_eq!((before, after), (0, 0));
    }
}
