//! Every wgpu callback runs, also when a window's surface is configured while
//! other threads submit (startup, a window being resized during playback).
//! wgpu-core 30.0.2 dropped the ones it had collected when that failed
//! (vendor/wgpu-core/BAE-PATCH.md): the preview, or a readback, waited forever.
//! And the window gets a picture each time: wgpu-core refused to configure the
//! surface as long as other threads kept submitting.
#![cfg(any(target_os = "macos", windows))]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bae_gpu::{GpuContext, SurfaceOptions, WindowSurface, wgpu};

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
    (surface, ())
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
    gpu.wait_idle().unwrap();
    let (asked, called) = (asked.into_inner(), called.load(Ordering::Relaxed));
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
