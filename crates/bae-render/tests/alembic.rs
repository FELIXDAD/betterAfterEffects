//! Alembic models: what is read of them at a time, and that a broken file is
//! only an error. The files are made by `models/make_abc.py`; `changing.abc`
//! by Blender (`models/README.md`).

use bae_model::PrimPath;
use bae_render::model::abc::{Film, Frame, Showing};
use bae_render::model::{self, Model};
use bae_render::{
    LayerContent, ModelRef, OutputAlpha, Playing, RenderComp, RenderLayer, RenderRequest, Renderer,
};
use glam::{DMat4, DVec3, Vec3};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/models")
        .join(name)
}

fn read(name: &str) -> Model {
    model::load(&file(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn film(m: &Model) -> &Arc<Film> {
    m.film.as_ref().expect("something moves")
}

fn frame(m: &Model, seconds: f64) -> Arc<Frame> {
    match film(m).at(seconds, true).unwrap().unwrap() {
        Showing::Frame(f) => f,
        Showing::Model(_) => panic!("the same faces all the time"),
    }
}

/// The box around it at `seconds`: middle and sides, in the file's units (y
/// down and z away).
fn standing(m: &Model, seconds: f64) -> (Vec3, Vec3) {
    let [lo, hi] = frame(m, seconds).bounds.map(Vec3::from);
    let middle = (lo + hi) / 2.0 * m.size + Vec3::from(m.centre);
    (middle, (hi - lo) * m.size)
}

fn near(a: Vec3, b: [f32; 3]) -> bool {
    (a - Vec3::from(b)).abs().max_element() < 1e-3
}

#[test]
fn samples_at_even_listed_and_repeated_times() {
    for (name, times) in [
        (
            "moves.abc",
            &[(0.0, 0.0), (0.5, 2.0), (0.6, 2.4), (1.0, 4.0), (9.0, 4.0)][..],
        ),
        (
            "moves_listed.abc",
            &[(0.05, 0.2), (0.1, 0.4), (0.55, 2.2), (1.0, 4.0)][..],
        ),
        (
            "moves_rounds.abc",
            &[(0.1, 0.4), (0.3, 1.2), (0.5, 2.0), (0.8, 3.2)][..],
        ),
    ] {
        let model = read(name);
        assert!((film(&model).seconds() - 1.0).abs() < 1e-9, "{name}");
        assert_eq!(model.clips().len(), 1);
        for &(at, x) in times {
            let (middle, sides) = standing(&model, at);
            assert!(
                near(middle, [x, 0.0, 0.0]),
                "{name} at {at}: {middle}, not {x}"
            );
            assert!(near(sides, [2.0; 3]), "{name} at {at}: {sides}");
        }
        // A part per face set, for a material each.
        assert_eq!(model.parts.len(), 2);
        assert_eq!(model.materials.len(), 3);
        let faces = |k: usize| model.parts[k].indices.len() / 6;
        assert_eq!([faces(0), faces(1)], [1, 5]);
    }
}

#[test]
fn points_move_and_hide_and_have_normals() {
    let model = read("grows_and_hides.abc");
    for (at, scale) in [(0.0, 1.0), (0.25, 1.5), (0.375, 1.75), (0.5, 2.0)] {
        let (middle, sides) = standing(&model, at);
        assert!(near(middle, [1.0, 0.0, 0.0]), "{middle}");
        let side = 2.0 * scale;
        assert!(near(sides, [2.0 * side, side, side]), "at {at}: {sides}");
    }
    assert_eq!(frame(&model, 0.8).bounds, [[0.0; 3]; 2], "hidden");
    // Smooth over the corners of the cage, outwards.
    let shown = frame(&model, 0.25);
    let (film, now) = (film(&model), &shown.parts[0]);
    assert!(!frame(&model, 0.8).parts[0].shown);
    for v in now
        .vertices(&film.cuts[0], film.rounds[0].as_ref())
        .chunks_exact(10)
    {
        let (p, n) = (Vec3::new(v[0], v[1], v[2]), Vec3::new(v[3], v[4], v[5]));
        assert!((n.length() - 1.0).abs() < 1e-4);
        assert!(p.dot(n) > 0.0, "{p} {n}");
    }
    let triangles = model.parts[0].indices.chunks_exact(3);
    for t in triangles {
        let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(model.parts[0].positions[t[k] as usize]));
        assert!(
            (b - a).cross(c - a).dot(a + b + c) > 0.0,
            "its front outside"
        );
    }
}

#[test]
fn parameters_of_corners_faces_and_points() {
    let model = read("parameters.abc");
    assert!(model.film.is_none(), "nothing moves in it");
    // Colours are light, but Blender's are as they look.
    let looks = |name: &str| read(name).materials[0].srgb_colors;
    assert!(!looks("parameters.abc") && looks("blender.abc"));
    let part = &model.parts[0];
    assert_eq!(
        part.positions.len(),
        24,
        "a colour per face parts its corners"
    );
    for i in 0..part.positions.len() {
        let red = part.positions[i][0] > 0.0 && part.colors[i] == [1.0, 0.0, 0.0, 1.0];
        let right = part.colors[i] == [1.0, 0.0, 0.0, 1.0];
        assert_eq!(red, right, "the red face is the right one");
        let p = Vec3::from(part.positions[i]).normalize();
        assert!((p - Vec3::from(part.normals[i])).length() < 1e-3);
        assert!(part.uvs[i].iter().all(|v| *v == 0.0 || *v == 1.0));
    }
}

/// The nearest sample stands in where the vertices are others every time.
#[test]
fn faces_that_come_and_go() {
    let model = read("changing.abc");
    let film = film(&model);
    let mut counts = Vec::new();
    for k in 0..=24 {
        let at = film.seconds() * f64::from(k) / 24.0;
        match film.at(at, true).unwrap().unwrap() {
            Showing::Model(m) => {
                counts.push(m.parts.iter().map(|p| p.indices.len() / 3).sum::<usize>());
            }
            Showing::Frame(_) => panic!("its faces change"),
        }
    }
    println!("{counts:?}");
    assert!(counts.is_sorted(), "{counts:?}");
    assert!(counts[0] < counts[12] && counts[12] < counts[24]);
}

#[test]
fn a_broken_file_is_only_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old.abc");
    std::fs::write(&old, b"\x89HDF\r\n\x1a\n and more of the old kind").unwrap();
    let said = model::load(&old).unwrap_err();
    assert!(said.contains("Ogawa"), "{said}");
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = |most: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % most.max(1) as u64) as usize
    };
    let (mut good, mut bad) = (0, 0);
    for name in [
        "moves.abc",
        "moves_listed.abc",
        "grows_and_hides.abc",
        "parameters.abc",
        "changing.abc",
    ] {
        let whole = std::fs::read(file(name)).unwrap();
        for turn in 0..300 {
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
                    let at = random(whole.len() - 8) & !7;
                    let number = [u64::MAX, 1 << 31, 1 << 40, 1 << 63, 0][random(5)];
                    bytes[at..at + 8].copy_from_slice(&number.to_le_bytes());
                }
            }
            let path = dir.path().join(format!("{turn}-{name}"));
            std::fs::write(&path, &bytes).unwrap();
            match model::load(&path) {
                Ok(m) => {
                    good += 1;
                    for k in 0..3 {
                        if let Some(film) = &m.film {
                            let _ = film.at(film.seconds() * f64::from(k) / 2.0, true);
                        }
                    }
                }
                Err(_) => bad += 1,
            }
            std::fs::remove_file(&path).unwrap();
        }
    }
    println!("{good} still read, {bad} refused");
    assert!(good > 0 && bad > 0);
}

/// `BAE_FBX_PICTURES=<folder>`: some of them as BAE draws them.
#[test]
fn a_frame_is_drawn_where_its_points_are() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let folder = std::env::var_os("BAE_FBX_PICTURES").map(PathBuf::from);
    let mut renderer = Renderer::new(gpu);
    let path = |s: &str| PrimPath::new(s).unwrap();
    for (name, seconds) in [
        ("moves.abc", 0.5),
        ("grows_and_hides.abc", 0.25),
        ("changing.abc", 0.5),
    ] {
        let model = read(name);
        let mut comp = RenderComp::new(path("/comps/main"), 640, 480);
        let mut layer = RenderLayer::new(
            path("/comps/main/layers/model"),
            LayerContent::Model(ModelRef {
                asset: path("/assets/model"),
                file: Some(file(name).as_path().into()),
                playing: Some(Playing {
                    clip: model::abc::CLIP.into(),
                    seconds,
                    repeats: false,
                }),
            }),
        );
        layer.matrix_3d = Some(
            DMat4::from_translation(DVec3::new(200.0, 240.0, 0.0))
                * DMat4::from_rotation_x(20f64.to_radians())
                * DMat4::from_rotation_y(330f64.to_radians())
                * DMat4::from_scale(DVec3::splat(0.12)),
        );
        let matrix = layer.matrix_3d.unwrap();
        comp.layers.push(layer);
        let frame = renderer
            .render_frame(&comp, &RenderRequest::full())
            .unwrap();
        assert!(
            !frame.incomplete && frame.warnings.is_empty(),
            "{:?}",
            frame.warnings
        );
        let picture = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        let picture = image::RgbaImage::from_raw(640, 480, picture.data).unwrap();
        if let Some(folder) = &folder {
            picture.save(folder.join(format!("{name}.png"))).unwrap();
        }
        let seen = picture.pixels().filter(|p| p[3] > 127).count();
        assert!(seen > 1000, "{name}: {seen}");
        let film = model.film.as_ref().unwrap();
        let Some(Ok(Showing::Frame(now))) = film.at(seconds, true) else {
            continue;
        };
        // The graphics card's vertices are those computed here.
        let matrix = matrix * model.layer_matrix();
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for (part, cut) in now.parts.iter().zip(&film.cuts) {
            let round = film.rounds[cut.mesh].as_ref();
            for v in part.vertices(cut, round).chunks_exact(10) {
                let p = Vec3::new(v[0], v[1], v[2]).as_dvec3();
                let p = matrix.transform_point3(p);
                let p = comp
                    .view_camera()
                    .project(p, glam::DVec2::new(640.0, 480.0));
                let p = p.unwrap();
                for (k, v) in [p.x, p.y].into_iter().enumerate() {
                    lo[k] = lo[k].min(v);
                    hi[k] = hi[k].max(v);
                }
            }
        }
        let (mut a, mut b) = ([u32::MAX; 2], [0; 2]);
        for (x, y, _) in picture.enumerate_pixels().filter(|(.., p)| p[3] > 127) {
            (a[0], a[1]) = (a[0].min(x), a[1].min(y));
            (b[0], b[1]) = (b[0].max(x + 1), b[1].max(y + 1));
        }
        println!("{name}: drawn {a:?} {b:?}, computed {lo:?} {hi:?}");
        for k in 0..2 {
            assert!((f64::from(a[k]) - lo[k].max(0.0)).abs() < 1.6, "{name}");
            let edge = hi[k].min([640.0, 480.0][k]);
            assert!((f64::from(b[k]) - edge).abs() < 1.6, "{name}");
        }
    }
}

/// One scene written by Blender in three formats stands and moves alike:
/// a box on a turned stand, a post that bones bend, a ball that a shape key
/// flattens.
#[test]
fn three_formats_of_one_scene_look_alike() {
    let models = ["blender.glb", "blender.fbx", "blender.abc"].map(read);
    let around = |m: &Model, seconds: f64| {
        let [lo, hi] = if m.film.is_some() {
            frame(m, seconds).bounds
        } else {
            let motion = m.motion.as_ref().expect("a clip");
            let pose = motion.pose(Some(0), seconds as f32);
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for (body, at) in motion.bodies.iter().zip(&pose.bodies) {
                for p in body.bent(&at.joints, &at.shapes).positions {
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
            }
            [lo, hi]
        };
        [lo, hi].map(|p| Vec3::from(p) * m.size + Vec3::from(m.centre))
    };
    for seconds in [0.0, 0.25, 0.5, 1.0] {
        let boxes = models.each_ref().map(|m| around(m, seconds));
        println!("{seconds}: {boxes:?}");
        for (k, other) in boxes.iter().enumerate().skip(1) {
            for (a, b) in boxes[0].iter().zip(other) {
                assert!((*a - *b).length() < 0.02, "{k} at {seconds}: {boxes:?}");
            }
        }
    }
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let folder = std::env::var_os("BAE_FBX_PICTURES").map(PathBuf::from);
    let mut renderer = Renderer::new(gpu);
    let path = |s: &str| PrimPath::new(s).unwrap();
    let mut seen = Vec::new();
    for (model, name) in models
        .iter()
        .zip(["blender.glb", "blender.fbx", "blender.abc"])
    {
        let mut comp = RenderComp::new(path("/comps/main"), 640, 480);
        let mut layer = RenderLayer::new(
            path("/comps/main/layers/model"),
            LayerContent::Model(ModelRef {
                asset: path("/assets/model"),
                file: Some(file(name).as_path().into()),
                playing: Some(Playing {
                    clip: model.clips()[0].0.clone(),
                    seconds: 0.5,
                    repeats: false,
                }),
            }),
        );
        layer.matrix_3d = Some(
            DMat4::from_translation(DVec3::new(320.0, 240.0, 0.0))
                * DMat4::from_rotation_x(15f64.to_radians())
                * DMat4::from_scale(DVec3::splat(0.24))
                * DMat4::from_translation(DVec3::new(0.0, 512.0, 0.0)),
        );
        comp.layers.push(layer);
        let frame = renderer
            .render_frame(&comp, &RenderRequest::full())
            .unwrap();
        assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
        let picture = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        let picture = image::RgbaImage::from_raw(640, 480, picture.data).unwrap();
        if let Some(folder) = &folder {
            picture.save(folder.join(format!("{name}.png"))).unwrap();
        }
        seen.push(picture);
    }
    for other in &seen[1..] {
        let apart = seen[0].pixels().zip(other.pixels());
        let apart = apart.filter(|(a, b)| a[3].abs_diff(b[3]) > 127).count();
        assert!(apart < 1500, "{apart} pixels of the outline differ");
    }
}
