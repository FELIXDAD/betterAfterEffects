//! Every wgpu callback runs, also when a window's surface is configured while
//! other threads submit (startup, a window being resized during playback).
//! wgpu-core 30.0.2 dropped the ones it had collected when that failed
//! (vendor/wgpu-core/BAE-PATCH.md): the preview, or a readback, waited forever.
//! And the window gets a picture each time: wgpu-core refused to configure the
//! surface as long as other threads kept submitting.
//! On Windows a window whose pictures the GPU cannot keep up with leaves some
//! out: wgpu-hal put one more behind the others each second, without an end
//! (vendor/wgpu-hal/BAE-PATCH.md).
#![cfg(any(target_os = "macos", windows))]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bae_gpu::{GpuContext, SurfaceOptions, WindowSurface, wgpu};

/// Until `all` callbacks ran, or a minute passed without the last of them.
/// `GpuContext::wait_idle` is not enough: the tests share a device, and the thread of
/// another may have taken a callback that is due and not have run it yet.
fn wait_for_callbacks(gpu: &GpuContext, ran: &AtomicUsize, all: usize) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    gpu.wait_until(|| ran.load(Ordering::Relaxed) >= all || std::time::Instant::now() > deadline)
        .unwrap();
}

/// A layer without a window: it is only configured, never presented.
#[cfg(target_os = "macos")]
fn surface(gpu: &GpuContext) -> (wgpu::Surface<'static>, impl Sized) {
    let layer = objc2_quartz_core::CAMetalLayer::new();
    let target = wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
        objc2::rc::Retained::as_ptr(&layer).cast_mut().cast(),
    );
    // SAFETY: a live CAMetalLayer, which the caller keeps longer than the surface.
    let surface = unsafe { gpu.instance().create_surface_unsafe(target) }.unwrap();
    (surface, layer)
}

/// A window that is never shown.
#[cfg(windows)]
fn surface(gpu: &GpuContext) -> (wgpu::Surface<'static>, impl Sized) {
    window_surface(gpu)
}

#[cfg(windows)]
fn window_surface(gpu: &GpuContext) -> (wgpu::Surface<'static>, windows::Win32::Foundation::HWND) {
    use wgpu::rwh::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_POPUP};
    use windows::core::w;
    // SAFETY: a system window class; the window lives until the test ends.
    let window = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("BAE test"),
            WS_POPUP,
            0,
            0,
            64,
            64,
            None,
            None,
            None,
            None,
        )
    }
    .unwrap();
    let handle = Win32WindowHandle::new((window.0 as isize).try_into().unwrap());
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
        raw_window_handle: RawWindowHandle::Win32(handle),
    };
    // SAFETY: a live window of this thread.
    let surface = unsafe { gpu.instance().create_surface_unsafe(target) }.unwrap();
    (surface, window)
}

#[test]
fn callbacks_run_while_a_surface_is_configured() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let (surface, _target) = surface(&gpu);
    let mut surface = WindowSurface::new(&gpu, surface, 64, 64, SurfaceOptions::default()).unwrap();

    let (asked, called) = (AtomicUsize::new(0), Arc::new(AtomicUsize::new(0)));
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    gpu.queue().submit([]);
                    let called = called.clone();
                    asked.fetch_add(1, Ordering::Relaxed);
                    gpu.queue().on_submitted_work_done(move || {
                        called.fetch_add(1, Ordering::Relaxed);
                    });
                    std::thread::sleep(std::time::Duration::from_micros(20));
                }
            });
        }
        // However little time the other threads get.
        let mut times = 0;
        while times < 400 || asked.load(Ordering::Relaxed) < 100 {
            surface.resize(64 + times % 2, 64);
            times += 1;
        }
        stop.store(true, Ordering::Relaxed);
    });
    let asked = asked.into_inner();
    wait_for_callbacks(&gpu, &called, asked);
    let called = called.load(Ordering::Relaxed);
    assert_eq!(called, asked, "callbacks that ran");
}

#[test]
fn a_surface_is_configured_and_drawn_while_other_threads_submit() {
    const TIMES: u32 = 60;
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let (surface, _target) = surface(&gpu);
    let mut config = surface
        .get_default_config(gpu.adapter(), 64, 64)
        .expect("a surface this adapter draws");
    let stop = AtomicBool::new(false);
    let (mut refused, mut drawn) = (Vec::new(), 0);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    gpu.queue().submit([]);
                }
            });
        }
        for i in 0..TIMES {
            (config.width, config.height) = (64 + i % 7 * 16, 64 + i % 5 * 16);
            let errors = gpu.device().push_error_scope(wgpu::ErrorFilter::Validation);
            surface.configure(gpu.device(), &config);
            if let Some(error) = pollster::block_on(errors.pop()) {
                refused.push(error.to_string());
                continue;
            }
            let wgpu::CurrentSurfaceTexture::Success(picture) = surface.get_current_texture()
            else {
                continue;
            };
            assert_eq!(
                (picture.texture.width(), picture.texture.height()),
                (config.width, config.height)
            );
            let view = picture.texture.create_view(&Default::default());
            let mut encoder = gpu.device().create_command_encoder(&Default::default());
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Default::default(),
                })],
                ..Default::default()
            });
            gpu.queue().submit([encoder.finish()]);
            gpu.queue().present(picture);
            drawn += 1;
        }
        stop.store(true, Ordering::Relaxed);
    });
    assert!(
        refused.is_empty(),
        "{} of {TIMES}: {refused:?}",
        refused.len()
    );
    assert!(drawn > TIMES / 2, "{drawn} of {TIMES} pictures");
}

/// Keeps the GPU busy for about `time`, in submissions of some 50 ms.
#[cfg(windows)]
fn busy(gpu: &GpuContext, time: std::time::Duration) {
    const SHADER: &str = "
@group(0) @binding(0) var<storage, read_write> at: array<atomic<u32>, 2>;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var x = id.x;
    let times = 5000u + atomicLoad(&at[1]);
    for (var i = 0u; i < times; i++) { x = x * 1664525u + 1013904223u; }
    atomicAdd(&at[0], x);
}";
    let device = gpu.device();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 8,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    });
    let run = |groups: u32| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(groups, 1, 1);
        drop(pass);
        gpu.queue().submit([encoder.finish()]);
    };
    // How many of them take this GPU 50 ms.
    let mut groups = 16;
    let one = loop {
        let began = std::time::Instant::now();
        run(groups);
        gpu.wait_idle().unwrap();
        let took = began.elapsed();
        if took.as_millis() >= 50 || groups == 65_535 {
            break took;
        }
        groups = (groups * 2).min(65_535);
    };
    for _ in 0..(time.as_secs_f64() / one.as_secs_f64()).ceil() as u32 {
        run(groups);
    }
}

/// A window drawn while the GPU has seconds of other work: only a few of its
/// pictures wait for it, no draw keeps the thread for long, and when the GPU is
/// free the window is drawn again, resized meanwhile or not.
#[cfg(windows)]
#[test]
fn a_window_leaves_out_what_a_busy_gpu_cannot_show() {
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNA, ShowWindow};

    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let (raw, window) = window_surface(&gpu);
    // SAFETY: a live window of this thread.
    let _ = unsafe { ShowWindow(window, SW_SHOWNA) };
    let options = SurfaceOptions {
        present_mode: bae_gpu::PresentModePreference::LowLatency,
        ..Default::default()
    };
    let mut surface = WindowSurface::new(&gpu, raw, 64, 64, options).unwrap();
    let done = Arc::new(AtomicUsize::new(0));
    let mut sent = 0;
    // Draws once: whether there was a frame to draw in.
    let mut draw = |surface: &mut WindowSurface| {
        let Some(frame) = surface.acquire().unwrap() else {
            return false;
        };
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: frame.view(),
                depth_slice: None,
                resolve_target: None,
                ops: Default::default(),
            })],
            ..Default::default()
        });
        gpu.queue().submit([encoder.finish()]);
        let done = done.clone();
        gpu.queue().on_submitted_work_done(move || {
            done.fetch_add(1, Ordering::Relaxed);
        });
        frame.present();
        sent += 1;
        true
    };
    for resize in [false, true] {
        busy(&gpu, Duration::from_secs(3));
        let idle = Arc::new(AtomicBool::new(false));
        let over = idle.clone();
        (gpu.queue()).on_submitted_work_done(move || over.store(true, Ordering::Relaxed));
        let (mut left_out, mut drawn, mut longest) = (0, 0, Duration::ZERO);
        while !idle.load(Ordering::Relaxed) {
            let began = Instant::now();
            if draw(&mut surface) {
                assert!(!surface.behind());
                drawn += 1;
            } else {
                assert!(surface.behind());
                left_out += 1;
            }
            longest = longest.max(began.elapsed());
            gpu.poll();
        }
        assert!(drawn <= 4, "{drawn} pictures wait for a busy GPU");
        assert!(left_out > 10, "{left_out} left out");
        assert!(longest < Duration::from_millis(500), "{longest:?}");
        if resize {
            surface.resize(96, 80);
        }
        let began = Instant::now();
        let mut again = 0;
        while again < 10 {
            again += u32::from(draw(&mut surface));
            assert!(began.elapsed() < Duration::from_secs(5), "{again} drawn");
        }
    }
    wait_for_callbacks(&gpu, &done, sent);
    assert_eq!(done.load(Ordering::Relaxed), sent);
}

/// A frame that was not presented after all takes no place from the next ones.
#[cfg(windows)]
#[test]
fn a_frame_given_back_is_there_for_the_next_picture() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let (raw, _window) = window_surface(&gpu);
    let mut surface = WindowSurface::new(&gpu, raw, 64, 64, SurfaceOptions::default()).unwrap();
    for i in 0..8 {
        assert!(surface.acquire().unwrap().is_some(), "picture {i}");
    }
}
