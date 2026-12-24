//! FBX models: what is read of them, and that a broken file is only an
//! error. The files are made by `models/make_models.py`.

use bae_model::PrimPath;
use bae_render::model::{self, Model, ModelFile, TopNode};
use bae_render::{
    LayerContent, ModelRef, OutputAlpha, Playing, RenderComp, RenderLayer, RenderRequest, Renderer,
};
use glam::{DMat4, DVec3, Vec3};
use std::path::{Path, PathBuf};

fn file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/models")
        .join(name)
}

/// The model as new layers have it: without its only top node.
fn in_layer(name: &str) -> ModelFile {
    ModelFile {
        top: TopNode::InLayer,
        ..file(name).as_path().into()
    }
}

fn read(name: &str) -> Model {
    model::load_file(&in_layer(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4 * (1.0 + b.abs())
}

/// The model's box in metres of the file: middle and sides (AE's axes).
fn standing(m: &Model) -> ([f32; 3], [f32; 3]) {
    let [lo, hi] = m.bounds();
    (m.centre, [0, 1, 2].map(|k| (hi[k] - lo[k]) * m.size))
}

#[test]
fn units_and_axes_are_the_files_own() {
    let (centre, sides) = standing(&read("box.glb"));
    for (name, unit) in [
        ("box_cm.fbx", 0.01),
        ("box_m.fbx", 1.0),
        ("box_inch.fbx", 0.0254),
        ("box_zup.fbx", 0.01),
    ] {
        let model = read(name);
        let (c, s) = standing(&model);
        println!("{name}: {c:?} {s:?}; glb {centre:?} {sides:?}");
        for k in 0..3 {
            let same = [2.0, 1.0, 3.0][k] * unit;
            assert!(near(s[k], same), "{name}: side {k} is {}, not {same}", s[k]);
        }
        assert!(model.motion.is_none(), "{name}: nothing moves in it");
        assert_eq!(model.parts.len(), 6, "{name}: a part per material");
        for part in &model.parts {
            assert_eq!(part.positions.len(), 4, "{name}: corners are shared");
            assert_eq!(part.indices.len(), 6);
        }
    }
}

#[test]
fn materials_pictures_and_colours() {
    let beside = read("picture_beside.fbx");
    let inside = read("picture_inside.fbx");
    for m in [&beside, &inside] {
        let map = m.materials[0].base_texture.expect("a picture");
        let t = &m.textures[map.index];
        assert_eq!((t.width, t.height), (32, 32));
        assert_eq!(t.rgba[..4], [255, 0, 0, 255], "red at the top left");
        assert!(m.left_out.pictures.is_empty());
        // The card's top left corner shows the picture's top left.
        let part = &m.parts[0];
        let top_left = (0..4)
            .find(|&i| part.positions[i][0] < 0.0 && part.positions[i][1] < 0.0)
            .unwrap();
        assert_eq!(part.uvs[top_left], [0.0, 0.0]);
    }
    let missing = read("picture_missing_red.fbx");
    assert_eq!(missing.left_out.pictures, ["gone.png"]);
    assert!(missing.materials[0].base_texture.is_none());
    // As it looks: AE takes FBX colours as sRGB.
    assert!(near(missing.materials[0].base_color[0], 0.60383));
    assert!(near(
        read("see_through.fbx").materials[0].base_color[3],
        0.75
    ));
    assert!(near(
        read("half_diffuse.fbx").materials[0].base_color[0],
        0.21404
    ));
    let scene = read("colors_camera_light.fbx");
    assert_eq!((scene.left_out.cameras, scene.left_out.lights), (1, 1));
    let colors = &scene.parts[0].colors;
    assert_eq!(colors.len(), 4);
    assert!(colors.contains(&[1.0, 0.0, 0.0, 1.0]));
}

#[test]
fn clips_bones_and_shape_keys_move_it() {
    let clips = read("clips.fbx");
    let motion = clips.motion.as_ref().expect("clips");
    let names: Vec<&str> = motion.clips.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Move", "Turn"]);
    assert!(
        near(motion.clips[0].seconds, 2.0),
        "{}",
        motion.clips[0].seconds
    );
    let middle = |clip, at| {
        let [lo, hi] = motion.pose(clip, at).bounds;
        (Vec3::from(lo) + Vec3::from(hi)) / 2.0 * clips.size
    };
    // Four centimetres to the right after a second, and back.
    let moved = middle(Some(0), 1.0) - middle(None, 0.0);
    assert!(near(moved.x, 0.04) && near(moved.y, 0.0), "{moved}");
    assert!(near(middle(Some(0), 2.0).x, middle(None, 0.0).x));

    let post = read("skin.fbx");
    let motion = post.motion.as_ref().expect("bones");
    let bent = |at: f32| {
        let pose = motion.pose(Some(0), at);
        let mut points = motion.bodies[0]
            .bent(&pose.bodies[0].joints, &pose.bodies[0].shapes)
            .positions;
        points.sort_by(|a, b| a[1].total_cmp(&b[1]));
        points
    };
    // The foot stands, the top goes to the left (80 degrees at a second).
    let (straight, over) = (bent(0.0), bent(1.0));
    let left = |p: &[[f32; 3]]| p.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
    assert!(left(&over) < left(&straight) - 0.3);

    // Shape keys, resting at nothing and at a half: still without a clip.
    for name in ["shape_key.fbx", "shape_key_half.fbx"] {
        let tall = read(name);
        assert!(
            near(standing(&tall).1[1], 0.02),
            "{name}: {:?}",
            standing(&tall)
        );
        let motion = tall.motion.as_ref().expect("a shape key");
        let pose = motion.pose(Some(0), 1.0);
        let height = (pose.bounds[1][1] - pose.bounds[0][1]) * tall.size;
        assert!(height >= 0.04 - 1e-5, "{name}: {height}");
        assert!(
            near(pose.bodies[0].shapes[0], 1.0),
            "{:?}",
            pose.bodies[0].shapes
        );
    }
}

/// What an import reads of a GLB without reading it whole is what is in it.
#[test]
fn a_quick_look_tells_the_same() {
    for name in ["box.glb", "skin.glb", "shape_key.glb", "picture_beside.glb"] {
        let quick = model::probe(&file(name), None).unwrap();
        let whole = read(name);
        let clips: Vec<(String, f32)> = (whole.motion.iter().flat_map(|m| &m.clips))
            .map(|c| (c.name.clone(), c.seconds))
            .collect();
        let told: Vec<_> = (quick.clips.iter())
            .map(|(name, seconds)| (name.clone(), *seconds as f32))
            .collect();
        assert_eq!(told, clips, "{name}");
        assert_eq!(quick.left_out, whole.left_out, "{name}");
        assert_eq!(quick.placement, whole.placement, "{name}");
        let middle = match whole.placement {
            Some(_) => [0.0; 3],
            None => whole.centre.map(|v| f64::from(v) * model::UNIT_PIXELS),
        };
        for (a, b) in quick.anchor.unwrap().iter().zip(middle) {
            assert!((a - b).abs() < 1e-3, "{name}: {a} {b}");
        }
    }
}

/// The same moving models as FBX and as glTF bend alike.
#[test]
fn fbx_and_gltf_move_alike() {
    for (name, seconds) in [("skin", 1.0), ("skin_turned", 0.5), ("shape_key_half", 0.5)] {
        let box_at = |file: &str| {
            let model = read(file);
            let motion = model.motion.as_ref().expect("a clip");
            assert_eq!(motion.clips.len(), 1, "{file}");
            assert!(near(motion.clips[0].seconds, 2.0), "{file}");
            let pose = motion.pose(Some(0), seconds);
            let mut lo = Vec3::MAX;
            let mut hi = Vec3::MIN;
            for (body, at) in motion.bodies.iter().zip(&pose.bodies) {
                for p in body.bent(&at.joints, &at.shapes).positions {
                    let p = Vec3::from(p) * model.size + Vec3::from(model.centre);
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
            }
            (lo, hi)
        };
        let (fbx, glb) = (
            box_at(&format!("{name}.fbx")),
            box_at(&format!("{name}.glb")),
        );
        println!("{name}: {fbx:?} {glb:?}");
        // The curves of the FBX run through the same keys on their own way.
        let most = if seconds == 1.0 { 1e-4 } else { 2e-3 };
        assert!((fbx.0 - glb.0).length() < most, "{name}: {fbx:?} {glb:?}");
        assert!((fbx.1 - glb.1).length() < most, "{name}: {fbx:?} {glb:?}");
    }
}

/// Files cut short, bytes turned over and numbers blown up: an error or a
/// picture, never the end of the program.
#[test]
fn a_broken_file_is_only_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut random = |most: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % most.max(1) as u64) as usize
    };
    let mut names: Vec<PathBuf> = std::fs::read_dir(file(""))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "fbx"))
        .collect();
    names.sort();
    assert!(names.len() > 15);
    let (mut good, mut bad) = (0, 0);
    for (k, name) in names.iter().enumerate() {
        let whole = std::fs::read(name).unwrap();
        for turn in 0..60 {
            let mut bytes = whole.clone();
            match turn % 3 {
                0 => bytes.truncate(random(whole.len())),
                1 => {
                    for _ in 0..=random(6) {
                        let at = random(whole.len());
                        bytes[at] ^= 1 << random(8);
                    }
                }
                _ => {
                    let at = random(whole.len() - 8);
                    let number = [u64::MAX, 1 << 31, 1 << 40, 0][random(4)];
                    let wide = [2, 4, 8][random(3)];
                    bytes[at..at + wide].copy_from_slice(&number.to_le_bytes()[..wide]);
                }
            }
            let path = dir.path().join(format!("{k}-{turn}.fbx"));
            std::fs::write(&path, &bytes).unwrap();
            match model::load(&path) {
                Ok(m) => {
                    good += 1;
                    if let Some(motion) = &m.motion {
                        for clip in 0..motion.clips.len() {
                            motion.pose(Some(clip), 0.7);
                        }
                    }
                }
                Err(_) => bad += 1,
            }
        }
    }
    println!("{good} still read, {bad} refused");
    assert!(good > 0 && bad > 0);
}

/// The scene the models were drawn in in After Effects: enlarged by the
/// percentage given, turned, no lights.
fn scene(name: &str) -> RenderComp {
    let percent = match name {
        "box.glb" | "box_m.fbx" => 20.0,
        "box_inch.fbx" => 800.0,
        "tree.fbx" | "tree_even.fbx" | "skin.fbx" => 1000.0,
        "clips.fbx" | "shape_key.fbx" => 1200.0,
        n if n.starts_with("skin") || n.starts_with("shape_key") => 1000.0,
        "grey.fbx" | "half_diffuse.fbx" | "see_through.fbx" | "glowing.fbx" => 1000.0,
        "picture_tinted.fbx" | "picture_missing_red.fbx" => 1000.0,
        _ => 2000.0,
    };
    let path = |s: &str| PrimPath::new(s).unwrap();
    let mut comp = RenderComp::new(path("/comps/main"), 640, 480);
    let mut layer = RenderLayer::new(
        path("/comps/main/layers/model"),
        LayerContent::Model(ModelRef {
            asset: path("/assets/model"),
            file: Some(in_layer(name)),
            playing: None,
        }),
    );
    // Its Anchor Point and Position, as AE has them for a new layer; the
    // scale and the turn are set.
    let found = model::probe(&file(name), None).unwrap();
    let anchor = DVec3::from_array(found.anchor.unwrap());
    let place = found.placement.map_or(anchor, |p| p.position.into());
    layer.matrix_3d = Some(
        DMat4::from_translation(DVec3::new(320.0, 240.0, 0.0) + place)
            * DMat4::from_rotation_x(20f64.to_radians())
            * DMat4::from_rotation_y(330f64.to_radians())
            * DMat4::from_scale(DVec3::splat(percent / 100.0))
            * DMat4::from_translation(-anchor),
    );
    comp.layers.push(layer);
    comp
}

/// A clip drawn is the model bent: the graphics card's shape against the
/// outline of the points computed here.
#[test]
fn the_graphics_card_bends_as_computed() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let folder = std::env::var_os("BAE_FBX_PICTURES").map(PathBuf::from);
    let mut renderer = Renderer::new(gpu);
    for (name, clip, seconds) in [
        ("clips.fbx", "Move", 1.0),
        ("clips.fbx", "Turn", 0.5),
        ("skin.fbx", "Bend", 1.0),
        ("skin.glb", "Bend", 1.0),
        ("shape_key.fbx", "Grow", 1.0),
        ("shape_key.glb", "Grow", 1.0),
    ] {
        let mut comp = scene(name);
        let LayerContent::Model(layer) = &mut comp.layers[0].content else {
            unreachable!();
        };
        layer.playing = Some(Playing {
            clip: clip.into(),
            seconds,
            repeats: false,
        });
        let frame = renderer
            .render_frame(&comp, &RenderRequest::full())
            .unwrap();
        assert!(frame.warnings.is_empty(), "{name}: {:?}", frame.warnings);
        let picture = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        let picture = image::RgbaImage::from_raw(640, 480, picture.data).unwrap();
        if let Some(folder) = &folder {
            picture
                .save(folder.join(format!("{name}_{clip}.png")))
                .unwrap();
        }
        let model = read(name);
        let motion = model.motion.as_ref().unwrap();
        let pose = motion.pose(motion.clip(clip), seconds as f32);
        let matrix = comp.layers[0].matrix_3d.unwrap() * model.layer_matrix();
        let camera = comp.view_camera();
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for (body, at) in motion.bodies.iter().zip(&pose.bodies) {
            for p in body.bent(&at.joints, &at.shapes).positions {
                let p = matrix.transform_point3(Vec3::from(p).as_dvec3());
                let p = camera.project(p, glam::DVec2::new(640.0, 480.0)).unwrap();
                for (k, v) in [p.x, p.y].into_iter().enumerate() {
                    lo[k] = lo[k].min(v);
                    hi[k] = hi[k].max(v);
                }
            }
        }
        let shown = picture.enumerate_pixels().filter(|(.., p)| p[3] > 127);
        let (mut a, mut b) = ([u32::MAX; 2], [0; 2]);
        for (x, y, _) in shown {
            (a[0], a[1]) = (a[0].min(x), a[1].min(y));
            (b[0], b[1]) = (b[0].max(x + 1), b[1].max(y + 1));
        }
        println!("{name} {clip}: drawn {a:?} {b:?}, computed {lo:?} {hi:?}");
        for k in 0..2 {
            assert!((f64::from(a[k]) - lo[k]).abs() < 1.6, "{name} {clip}");
            assert!((f64::from(b[k]) - hi[k]).abs() < 1.6, "{name} {clip}");
        }
    }
}

/// `BAE_FBX_PICTURES=<folder>`: every model as BAE draws it.
#[test]
fn the_models_are_drawn() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let folder = std::env::var_os("BAE_FBX_PICTURES").map(PathBuf::from);
    let mut renderer = Renderer::new(gpu);
    let mut draw = |name: &str| {
        let frame = renderer
            .render_frame(&scene(name), &RenderRequest::full())
            .unwrap();
        assert!(
            !frame.incomplete && frame.warnings.is_empty(),
            "{name}: {:?}",
            frame.warnings
        );
        let picture = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        image::RgbaImage::from_raw(640, 480, picture.data).unwrap()
    };
    if let Some(folder) = &folder {
        for entry in std::fs::read_dir(file("")).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            if model::is_model_file(Path::new(&name)) {
                draw(&name)
                    .save(folder.join(format!("{name}.png")))
                    .unwrap();
            }
        }
    }
    // The same box as glTF: the same picture.
    let (glb, fbx) = (draw("box.glb"), draw("box_m.fbx"));
    let there = |p: &image::RgbaImage| p.pixels().filter(|p| p[3] > 0).count();
    assert!(there(&glb) > 1000 && there(&fbx) > 1000);
}

/// `BAE_FBX_PLACED=<folder of pictures> BAE_FBX_FILES=<folder of models>`:
/// each model as a new layer in a comp of 1920 × 1080, to lay beside AE's.
#[test]
fn new_layers_are_drawn() {
    let (Some(out), Some(files)) = (
        std::env::var_os("BAE_FBX_PLACED").map(PathBuf::from),
        std::env::var_os("BAE_FBX_FILES").map(PathBuf::from),
    ) else {
        return;
    };
    let mut renderer = Renderer::new(bae_gpu::testing::shared_context().unwrap());
    let path = |s: &str| PrimPath::new(s).unwrap();
    for entry in std::fs::read_dir(files).unwrap() {
        let file = entry.unwrap().path();
        if !model::is_model_file(&file) {
            continue;
        }
        let found = model::probe(&file, None).unwrap();
        let anchor = DVec3::from_array(found.anchor.unwrap());
        let (at, scale, turn) = found
            .placement
            .map_or((anchor, DVec3::splat(100.0), DVec3::ZERO), |p| {
                (p.position.into(), p.scale.into(), p.orientation.into())
            });
        let mut comp = RenderComp::new(path("/comps/main"), 1920, 1080);
        let mut layer = RenderLayer::new(
            path("/comps/main/layers/model"),
            LayerContent::Model(ModelRef {
                asset: path("/assets/model"),
                file: Some(ModelFile {
                    top: TopNode::InLayer,
                    ..file.as_path().into()
                }),
                playing: None,
            }),
        );
        layer.matrix_3d = Some(
            DMat4::from_translation(DVec3::new(960.0, 540.0, 0.0) + at)
                * DMat4::from_rotation_x(turn.x.to_radians())
                * DMat4::from_rotation_y(turn.y.to_radians())
                * DMat4::from_rotation_z(turn.z.to_radians())
                * DMat4::from_scale(scale / 100.0)
                * DMat4::from_translation(-anchor),
        );
        comp.layers.push(layer);
        let frame = renderer
            .render_frame(&comp, &RenderRequest::full())
            .unwrap();
        let picture = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        let picture = image::RgbaImage::from_raw(1920, 1080, picture.data).unwrap();
        let name = file.file_name().unwrap().to_string_lossy();
        picture.save(out.join(format!("d_{name}.png"))).unwrap();
    }
}
