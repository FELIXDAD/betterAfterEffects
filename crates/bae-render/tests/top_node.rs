//! The transform of a model file's only top node is its layers' (AE), not the
//! model's. The files are Blender's (`models/README.md`).

use bae_model::PrimPath;
use bae_render::model::{self, ModelFile, TopNode};
use bae_render::{
    LayerContent, ModelRef, OutputAlpha, RenderComp, RenderLayer, RenderRequest, Renderer,
};
use glam::{DMat4, DVec3};
use std::path::{Path, PathBuf};

fn file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/models")
        .join(name)
}

/// File, Position, Scale, Orientation.
type Row = (&'static str, [f64; 3], [f64; 3], [f64; 3]);

/// Where After Effects 26.2.1 puts a new layer of each (read from the layer in
/// a comp of 1920 × 1080): Position from the middle, Scale, Orientation; the
/// Anchor Point is 0, 0, 0.
const AE: [Row; 12] = [
    ("box_cm.fbx", [0.0; 3], [100.0; 3], [0.0; 3]),
    ("box_zup.fbx", [0.0; 3], [100.0; 3], [270.0, 0.0, 0.0]),
    (
        "tree.fbx",
        [5.12, 0.0, 0.0],
        [100.0, 200.0, 100.0],
        [0.0, 0.0, 330.0],
    ),
    (
        "tree_even.fbx",
        [5.12, 0.0, 0.0],
        [200.0; 3],
        [0.0, 0.0, 330.0],
    ),
    ("alone.fbx", [0.0; 3], [10000.0; 3], [270.0, 0.0, 0.0]),
    (
        "parent_even.fbx",
        [512.0, 0.0, 0.0],
        [20000.0; 3],
        [270.0, 330.0, 0.0],
    ),
    (
        "parent_uneven.fbx",
        [512.0, 0.0, 0.0],
        [10000.0, 10000.0, 20000.0],
        [270.0, 330.0, 0.0],
    ),
    (
        "parents_two.fbx",
        [512.0, 0.0, 0.0],
        [20000.0; 3],
        [270.0, 330.0, 0.0],
    ),
    ("alone.glb", [0.0; 3], [100.0; 3], [0.0; 3]),
    (
        "parent_even.glb",
        [512.0, 0.0, 0.0],
        [200.0; 3],
        [0.0, 0.0, 30.0],
    ),
    (
        "parent_uneven.glb",
        [512.0, 0.0, 0.0],
        [100.0, 200.0, 100.0],
        [0.0, 0.0, 30.0],
    ),
    (
        "parents_two.glb",
        [512.0, 0.0, 0.0],
        [200.0; 3],
        [0.0, 0.0, 30.0],
    ),
];

#[test]
fn a_new_layer_has_the_top_nodes_transform_as_in_after_effects() {
    for (name, position, scale, orientation) in AE {
        let found = model::probe(&file(name), None).unwrap();
        let p = found.placement.expect("one top node");
        println!("{name}: {p:?}");
        assert_eq!(found.anchor, Some([0.0; 3]), "{name}");
        for (got, want) in [
            (p.position, position),
            (p.scale, scale),
            (p.orientation, orientation),
        ] {
            for k in 0..3 {
                let near = 1e-3 + want[k].abs() * 1e-5;
                assert!((got[k] - want[k]).abs() < near, "{name}: {got:?} {want:?}");
            }
        }
    }
}

/// The model without its top node, placed by the layer, is the picture it was.
#[test]
fn the_picture_stays() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut renderer = Renderer::new(gpu);
    let path = |s: &str| PrimPath::new(s).unwrap();
    let middle = DMat4::from_translation(DVec3::new(320.0, 240.0, 0.0))
        * DMat4::from_rotation_x(20f64.to_radians())
        * DMat4::from_scale(DVec3::splat(0.12));
    for (name, position, scale, turn) in AE {
        // Small ones nearer.
        let near = if name.starts_with("box") || name.starts_with("tree") {
            40.0
        } else {
            1.0
        };
        let middle = middle * DMat4::from_scale(DVec3::splat(near));
        let layer = DMat4::from_translation(position.into())
            * DMat4::from_rotation_x(turn[0].to_radians())
            * DMat4::from_rotation_y(turn[1].to_radians())
            * DMat4::from_rotation_z(turn[2].to_radians())
            * DMat4::from_scale(DVec3::from(scale) / 100.0);
        let mut draw = |top: TopNode, matrix: DMat4| {
            let mut comp = RenderComp::new(path("/comps/main"), 640, 480);
            let mut l = RenderLayer::new(
                path("/comps/main/layers/model"),
                LayerContent::Model(ModelRef {
                    asset: path("/assets/model"),
                    file: Some(ModelFile {
                        top,
                        ..file(name).as_path().into()
                    }),
                    playing: None,
                }),
            );
            l.matrix_3d = Some(matrix);
            comp.layers.push(l);
            let frame = renderer
                .render_frame(&comp, &RenderRequest::full())
                .unwrap();
            assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
            renderer
                .read_rgba8(&frame, OutputAlpha::Straight)
                .unwrap()
                .data
        };
        let before = draw(TopNode::InModel, middle);
        let after = draw(TopNode::InLayer, middle * layer);
        let seen = before.chunks(4).filter(|p| p[3] > 0).count();
        assert!(seen > 500, "{name}: {seen}");
        let apart = before
            .iter()
            .zip(&after)
            .filter(|(a, b)| a.abs_diff(**b) > 24);
        let apart = apart.count();
        assert!(apart < seen / 20, "{name}: {apart} of {seen}");
    }
}
