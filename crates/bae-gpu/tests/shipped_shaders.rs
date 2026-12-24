//! Windows: shaders compiled for a release package (`--bake-fxc`) are used
//! whatever version of the system's compiler made them, and nothing is
//! compiled again. Where the records go is set once per process, so each part
//! runs in one of its own.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::Command;

use bae_gpu::{GpuContext, GpuContextDescriptor, GpuError, wgpu};

const SHADER: &str = "
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    data[id.x] = data[id.x] * 5u + 7u;
}
";

/// Compiles [`SHADER`] when this process is one started by the test.
#[test]
fn part() {
    let Ok(part) = std::env::var("BAE_SHADER_PART") else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os("BAE_SHADER_DIR").unwrap());
    match part.as_str() {
        "bake" => bae_gpu::bake_fxc_into(dir.join("baked")),
        "alone" => bae_gpu::set_fxc_cache_directory(dir.join("alone"), None),
        _ => bae_gpu::set_fxc_cache_directory(dir.join("shipped"), Some(dir.join("shaders.fxc"))),
    }
    let gpu = GpuContext::new_headless(GpuContextDescriptor::default().with_env()).unwrap();
    let device = gpu.device();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("shipped"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let _pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("shipped"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
}

fn records(dir: &Path) -> Vec<String> {
    let files = std::fs::read_dir(dir.join("v1"))
        .into_iter()
        .flatten()
        .flatten();
    files
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".dxbc"))
        .collect()
}

#[test]
fn shipped_shaders_need_no_compiler() {
    match GpuContext::new_headless(GpuContextDescriptor::default().with_env()) {
        Ok(_) => {}
        Err(GpuError::NoAdapter { .. }) => return,
        Err(error) => panic!("GPU context creation failed: {error}"),
    }
    let dir = tempfile::tempdir().unwrap();
    let run = |part: &str| {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["part", "--exact", "--nocapture"])
            .env("BAE_SHADER_PART", part)
            .env("BAE_SHADER_DIR", dir.path())
            .status()
            .unwrap();
        assert!(status.success(), "{part}");
    };
    run("bake");
    let packed = bae_fxc::pack(&dir.path().join("baked/v1")).unwrap();
    std::fs::write(dir.path().join("shaders.fxc"), packed).unwrap();
    run("alone");
    run("use");
    let baked = records(&dir.path().join("baked"));
    let alone = records(&dir.path().join("alone"));
    // (The context compiles some of its own on some adapters.)
    assert!(!baked.is_empty() && baked.len() == alone.len());
    // The user's own records name the compiler, the shipped ones do not.
    assert_ne!(baked, alone);
    let compiled = records(&dir.path().join("shipped"));
    assert!(compiled.is_empty(), "compiled again: {compiled:?}");
}
