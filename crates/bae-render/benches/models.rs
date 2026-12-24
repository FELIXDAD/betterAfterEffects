//! Models that move, 1080p: how long a file takes to read and what a frame of
//! its clip costs, against the same model standing still.
//!
//! `cargo bench -p bae-render --bench models`. Without `BAE_BENCH_MODEL` (a
//! glTF, GLB or FBX file) it makes one: a cloth of half a million faces pulled
//! by 40 bones, 4 to a vertex. `BAE_BENCH_FRAMES` (default 120).

use std::path::{Path, PathBuf};
use std::time::Instant;

use bae_gpu::{GpuContext, GpuContextDescriptor};
use bae_model::PrimPath;
use bae_render::{
    LayerContent, ModelRef, Playing, RenderComp, RenderLayer, RenderRequest, Renderer,
    RendererConfig, model,
};
use glam::{DMat4, DVec3};
use serde_json::json;

/// 500 × 500 squares, a chain of bones along x that waves.
fn cloth(folder: &Path) -> PathBuf {
    const SIDE: usize = 500;
    const BONES: usize = 40;
    let mut data: Vec<u8> = Vec::new();
    let (mut views, mut accessors) = (Vec::new(), Vec::new());
    let mut put = |bytes: &[u8], kind: &str, component: u32, count: usize| {
        views.push(json!({"buffer": 0, "byteOffset": data.len(), "byteLength": bytes.len()}));
        data.extend_from_slice(bytes);
        accessors.push(
            json!({"bufferView": views.len() - 1, "componentType": component,
            "type": kind, "count": count, "min": [0, 0, 0], "max": [1, 1, 1]}),
        );
        accessors.len() - 1
    };
    let (mut points, mut normals) = (Vec::<f32>::new(), Vec::<f32>::new());
    let (mut joints, mut weights) = (Vec::<u8>::new(), Vec::<f32>::new());
    for j in 0..=SIDE {
        for i in 0..=SIDE {
            let (x, y) = (i as f32 / SIDE as f32, j as f32 / SIDE as f32);
            points.extend([x, y, 0.0]);
            normals.extend([0.0, 0.0, 1.0]);
            let at = x * (BONES - 1) as f32;
            for k in 0..4 {
                let bone = (at as usize + k).saturating_sub(1).min(BONES - 1);
                joints.push(bone as u8);
                weights.push((2.0 - (at - bone as f32).abs()).max(0.01));
            }
        }
    }
    let row = SIDE as u32 + 1;
    let mut faces = Vec::<u32>::new();
    for j in 0..SIDE as u32 {
        for i in 0..SIDE as u32 {
            let a = j * row + i;
            faces.extend([a, a + 1, a + row + 1, a, a + row + 1, a + row]);
        }
    }
    let count = (SIDE + 1) * (SIDE + 1);
    let step = 1.0 / (BONES - 1) as f32;
    let mut binds = Vec::<f32>::new();
    for b in 0..BONES {
        let back = glam::Mat4::from_translation(glam::Vec3::new(-step * b as f32, 0.0, 0.0));
        binds.extend(back.to_cols_array());
    }
    let position = put(bytemuck::cast_slice(&points), "VEC3", 5126, count);
    let normal = put(bytemuck::cast_slice(&normals), "VEC3", 5126, count);
    let joint = put(&joints, "VEC4", 5121, count);
    let weight = put(bytemuck::cast_slice(&weights), "VEC4", 5126, count);
    let index = put(bytemuck::cast_slice(&faces), "SCALAR", 5125, faces.len());
    let bind = put(bytemuck::cast_slice(&binds), "MAT4", 5126, BONES);
    let times: Vec<f32> = (0..=8).map(|k| k as f32 / 2.0).collect();
    let input = put(bytemuck::cast_slice(&times), "SCALAR", 5126, times.len());
    let (mut channels, mut samplers) = (Vec::new(), Vec::new());
    let mut nodes = vec![json!({"mesh": 0, "skin": 0})];
    for b in 0..BONES {
        let turns: Vec<f32> = times
            .iter()
            .flat_map(|t| {
                let angle = 0.12 * (t * 3.0 + b as f32 * 0.4).sin();
                glam::Quat::from_rotation_y(angle).to_array()
            })
            .collect();
        let output = put(bytemuck::cast_slice(&turns), "VEC4", 5126, times.len());
        samplers.push(json!({"input": input, "output": output}));
        channels.push(json!({"sampler": b, "target": {"node": b + 1, "path": "rotation"}}));
        let mut node = json!({"translation": [if b == 0 { 0.0 } else { step }, 0.0, 0.0]});
        if b + 1 < BONES {
            node["children"] = json!([b + 2]);
        }
        nodes.push(node);
    }
    let bones: Vec<usize> = (1..=BONES).collect();
    let doc = json!({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0, 1]}],
        "nodes": nodes,
        "meshes": [{"primitives": [{"attributes": {"POSITION": position, "NORMAL": normal,
            "JOINTS_0": joint, "WEIGHTS_0": weight}, "indices": index, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorFactor": [0.3, 0.5, 0.8, 1]},
            "doubleSided": true}],
        "skins": [{"joints": bones, "inverseBindMatrices": bind}],
        "animations": [{"name": "Wave", "channels": channels, "samplers": samplers}],
        "buffers": [{"uri": "cloth.bin", "byteLength": data.len()}],
        "bufferViews": views, "accessors": accessors});
    std::fs::write(folder.join("cloth.bin"), &data).unwrap();
    let file = folder.join("cloth.gltf");
    std::fs::write(&file, doc.to_string()).unwrap();
    file
}

fn main() {
    let frames: usize = std::env::var("BAE_BENCH_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let made = tempfile::tempdir().unwrap();
    let file =
        std::env::var_os("BAE_BENCH_MODEL").map_or_else(|| cloth(made.path()), PathBuf::from);
    let start = Instant::now();
    let loaded = match model::get(&file, true) {
        model::State::Ready(m) => m,
        other => panic!("{}: {other:?}", file.display()),
    };
    let faces: usize = loaded.parts.iter().map(|p| p.indices.len() / 3).sum();
    println!(
        "models — {} faces, read in {:.0} ms, {} MB",
        faces,
        start.elapsed().as_secs_f64() * 1e3,
        loaded.byte_size() >> 20
    );
    let gpu = match GpuContext::new_headless(GpuContextDescriptor {
        validation: false,
        panic_on_uncaptured_error: true,
        ..GpuContextDescriptor::default()
    }) {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("models: no GPU ({e}); skipped");
            return;
        }
    };
    println!("{}", gpu.summary());
    let clip = (loaded.motion.as_ref()).map(|m| (m.clips[0].name.clone(), m.clips[0].seconds));
    let mut renderer = Renderer::with_config(
        gpu,
        RendererConfig {
            frame_cache_bytes: 0,
            ..RendererConfig::default()
        },
    );
    let path = |s: &str| PrimPath::new(s).unwrap();
    let scene = |turn: f64, playing: Option<Playing>| {
        let mut comp = RenderComp::new(path("/comps/main"), 1920, 1080);
        let mut layer = RenderLayer::new(
            path("/comps/main/layers/model"),
            LayerContent::Model(ModelRef {
                asset: path("/assets/model"),
                file: Some(file.as_path().into()),
                playing,
            }),
        );
        layer.matrix_3d = Some(
            DMat4::from_translation(DVec3::new(960.0, 540.0, 0.0))
                * DMat4::from_rotation_y(turn)
                * DMat4::from_scale(DVec3::splat(800.0 / 512.0 / f64::from(loaded.size)))
                * DMat4::from_translation(
                    -DVec3::from_array(loaded.centre.map(f64::from)) * model::UNIT_PIXELS,
                ),
        );
        comp.layers.push(layer);
        comp
    };
    let mut run = |name: &str, make: &dyn Fn(usize) -> RenderComp| {
        for f in 0..5 {
            renderer
                .render_frame(&make(f), &RenderRequest::full())
                .unwrap();
        }
        renderer.wait_idle().unwrap();
        let start = Instant::now();
        let mut cpu = 0.0;
        for f in 0..frames {
            let begin = Instant::now();
            renderer
                .render_frame(&make(f), &RenderRequest::full())
                .unwrap();
            cpu += begin.elapsed().as_secs_f64();
            renderer.wait_idle().unwrap();
        }
        let each = 1e3 / frames as f64;
        println!(
            "  {name:<24} {:6.2} ms a frame, {:.2} of it on the processor",
            start.elapsed().as_secs_f64() * each,
            cpu * each
        );
    };
    let turned = |f: usize| f as f64 * 0.002;
    run("still, turning", &|f| scene(turned(f), None));
    if let Some((clip, seconds)) = clip {
        run("its clip, turning", &|f| {
            let playing = Playing {
                clip: clip.clone(),
                seconds: f64::from(seconds) * f as f64 / frames as f64,
                repeats: true,
            };
            scene(turned(f), Some(playing))
        });
    }
}
