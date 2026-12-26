//! How long it is from a pen's sample until the screen shows the paint of it, in a real window
//! (docs/spec/photo-model.md): the sample comes at any time of the screen's frame, the paint is
//! gathered, sent, put together with the layers and handed to the window, and the system says
//! when that picture was on the screen.
//!
//! `cargo bench -p bae-photo --bench window`, with the screen unlocked and the window in sight.
//! It takes about 40 seconds and needs neither pen nor mouse: the samples are made up.
//! macOS only so far.

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("window: only on macOS so far");
}

#[cfg(target_os = "macos")]
mod paint;

#[cfg(target_os = "macos")]
fn main() {
    mac::main();
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ptr::NonNull;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use bae_gpu::{GpuContext, GpuContextDescriptor, wgpu};
    use block2::RcBlock;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2_core_foundation::CGSize;
    use objc2_metal::{MTLDrawable, MTLPixelFormat, MTLTextureType};
    use objc2_quartz_core::{CACurrentMediaTime, CAMetalDrawable, CAMetalLayer};
    use wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    use winit::application::ApplicationHandler;
    use winit::event::{StartCause, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::window::{Window, WindowId, WindowLevel};

    use crate::paint::{Area, Hand, VIEW, at, cover, pointer};

    const SHADER: &str = "
@group(0) @binding(0) var layer: texture_2d<f32>;
@group(0) @binding(1) var paint: texture_2d<f32>;

@vertex
fn whole(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(v & 1u) * 4.0 - 1.0, f32(v >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn window(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    let covered = textureLoad(paint, p, 0).r * 0.9;
    return vec4<f32>(mix(textureLoad(layer, p, 0).rgb, vec3<f32>(0.8, 0.1, 0.1), covered), 1.0);
}
";

    /// One way of painting: a brush, and how the samples come.
    #[derive(Clone, Copy)]
    struct Test {
        diameter: f32,
        /// One touch at a time, else a stroke with a sample every 4 milliseconds.
        touches: bool,
        /// So many pictures may be on their way to the screen when the next is painted.
        ahead: usize,
    }

    const fn test(diameter: f32, touches: bool, ahead: usize) -> Test {
        Test {
            diameter,
            touches,
            ahead,
        }
    }

    const TESTS: [Test; 7] = [
        test(20.0, true, 1),
        test(500.0, true, 1),
        test(2000.0, true, 1),
        test(20.0, false, 1),
        test(2000.0, false, 1),
        test(20.0, false, 0),
        test(2000.0, false, 0),
    ];

    struct Canvas {
        window: Arc<Window>,
        metal: Retained<CAMetalLayer>,
        gpu: Arc<GpuContext>,
        texture: wgpu::Texture,
        pipeline: wgpu::RenderPipeline,
        group: wgpu::BindGroup,
        paint: Vec<u16>,
        size: [u32; 2],
    }

    #[derive(Default)]
    struct App {
        canvas: Option<Canvas>,
        test: usize,
        done: usize,
        hand: Option<Hand>,
        began: Option<Instant>,
        next: Option<Instant>,
        random: u32,
        waiting: Vec<f64>,
        /// Handed over, not on the screen yet.
        under_way: Arc<Mutex<usize>>,
        /// From the sample until the screen, and until it was handed over, in milliseconds.
        seen: Arc<Mutex<Vec<f64>>>,
        handed: Vec<f64>,
        shown_at: Arc<Mutex<Vec<f64>>>,
    }

    impl Canvas {
        fn new(events: &ActiveEventLoop) -> Self {
            let window = Window::default_attributes()
                .with_title("BPS: how fast paint is seen")
                // (Of a window that is behind another one nothing is shown.)
                .with_window_level(WindowLevel::AlwaysOnTop)
                .with_inner_size(winit::dpi::PhysicalSize::new(1600, 900));
            let window = Arc::new(events.create_window(window).unwrap());
            let gpu = GpuContext::new_headless(GpuContextDescriptor {
                validation: false,
                panic_on_uncaptured_error: true,
                ..GpuContextDescriptor::default()
            })
            .unwrap();
            let size = window.inner_size();
            let size = [size.width, size.height];
            let metal = CAMetalLayer::new();
            // SAFETY: the device is wgpu's own, alive as long as `gpu`.
            unsafe {
                let device = gpu.device().as_hal::<wgpu::hal::api::Metal>().unwrap();
                metal.setDevice(Some(device.raw_device()));
            }
            metal.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
            metal.setDrawableSize(CGSize {
                width: f64::from(size[0]),
                height: f64::from(size[1]),
            });
            metal.setMaximumDrawableCount(2);
            let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw())
            else {
                panic!("no view");
            };
            // SAFETY: the window's view, on the main thread.
            unsafe {
                let view: NonNull<AnyObject> = handle.ns_view.cast();
                let view = view.as_ref();
                let layer: &AnyObject = metal.as_ref();
                let _: () = msg_send![view, setLayer: layer];
                let _: () = msg_send![view, setWantsLayer: true];
            }
            let device = gpu.device();
            let texture = |format| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width: VIEW[0],
                        height: VIEW[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            };
            let layer = texture(wgpu::TextureFormat::Rgba8Unorm);
            let paint = texture(wgpu::TextureFormat::R16Unorm);
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(SHADER.into()),
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("whole"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("window"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::TextureFormat::Bgra8Unorm.into())],
                }),
                multiview_mask: None,
                cache: None,
            });
            let views = [&layer, &paint].map(|t| t.create_view(&Default::default()));
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[0, 1].map(|i| wgpu::BindGroupEntry {
                    binding: i,
                    resource: wgpu::BindingResource::TextureView(&views[i as usize]),
                }),
            });
            println!(
                "{} x {} pixels, {:?} Hz, on {}",
                size[0],
                size[1],
                window
                    .current_monitor()
                    .and_then(|m| m.refresh_rate_millihertz())
                    .map(|r| f64::from(r) / 1000.0),
                gpu.summary()
            );
            Self {
                window,
                metal,
                gpu,
                texture: paint,
                pipeline,
                group,
                paint: vec![0; (VIEW[0] * VIEW[1]) as usize],
                size,
            }
        }

        fn send(&self, area: Area) {
            let [width, height] = area.size();
            let start = (area.from[1] * VIEW[0] + area.from[0]) as usize;
            self.gpu.queue().write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: area.from[0],
                        y: area.from[1],
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&self.paint[start..]),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(VIEW[0] * 2),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }

        /// Paints into the window's next picture; `shown` is told when it was on the screen.
        fn draw(&self, shown: impl Fn(f64) + 'static) {
            let Some(drawable) = self.metal.nextDrawable() else {
                return shown(0.0);
            };
            let [width, height] = self.size;
            let format = wgpu::TextureFormat::Bgra8Unorm;
            // SAFETY: a 2D texture of this size and format on the shared device, kept by the
            // drawable until it has been shown.
            let texture = unsafe {
                let hal = wgpu::hal::metal::Device::texture_from_raw(
                    drawable.texture(),
                    format,
                    MTLTextureType::Type2D,
                    1,
                    1,
                    wgpu::hal::CopyExtent {
                        width,
                        height,
                        depth: 1,
                    },
                    None,
                );
                let what = wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                };
                self.gpu
                    .device()
                    .create_texture_from_hal::<wgpu::hal::api::Metal>(
                        hal,
                        &what,
                        wgpu::TextureUses::UNINITIALIZED,
                    )
            };
            let view = texture.create_view(&Default::default());
            let mut encoder = self
                .gpu
                .device()
                .create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.group, &[]);
                pass.draw(0..3, 0..1);
            }
            self.gpu.queue().submit([encoder.finish()]);
            let all = wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            };
            self.gpu.device().poll(all).unwrap();
            let block = RcBlock::new(move |d: NonNull<ProtocolObject<dyn MTLDrawable>>| {
                // SAFETY: Metal hands over a live drawable.
                let said = unsafe { d.as_ref() }.presentedTime();
                // (Some screens have no time to say; it is told when it has been shown.)
                shown(if said > 0.0 {
                    said
                } else {
                    -CACurrentMediaTime()
                });
            });
            // SAFETY: a block of the right kind, which Metal keeps.
            unsafe { drawable.addPresentedHandler(RcBlock::as_ptr(&block)) };
            drawable.present();
        }
    }

    impl App {
        /// A sample has come: `now` is its time on the screen's clock.
        fn sample(&mut self) {
            let now = CACurrentMediaTime();
            let test = TESTS[self.test];
            self.waiting.push(now);
            // (The screen has the one before still to show: the next picture has both.)
            if !test.touches && *self.under_way.lock().unwrap() > test.ahead {
                return;
            }
            let Some(canvas) = &mut self.canvas else {
                return;
            };
            let began = *self.began.get_or_insert_with(Instant::now);
            let speed = 1500.0;
            let to = pointer(began.elapsed().as_secs_f32(), speed);
            let step = (test.diameter * 0.05).max(1.0);
            let hand = self.hand.get_or_insert_with(|| Hand {
                at: to,
                left: 0.0,
                step,
                radius: test.diameter / 2.0,
            });
            if test.touches {
                hand.at = to;
                hand.left = 0.0;
            }
            let dabs = hand.go(to);
            let area = Area::of(&dabs);
            if !area.is_empty() {
                cover(&mut canvas.paint, &dabs, area);
                canvas.send(area);
            }
            let samples = std::mem::take(&mut self.waiting);
            let newest = *samples.last().unwrap();
            let (seen, under_way) = (self.seen.clone(), self.under_way.clone());
            let shown_at = self.shown_at.clone();
            *under_way.lock().unwrap() += 1;
            canvas.draw(move |shown| {
                *under_way.lock().unwrap() -= 1;
                if shown != 0.0 {
                    seen.lock().unwrap().push((shown.abs() - newest) * 1e3);
                    shown_at.lock().unwrap().push(shown);
                }
            });
            self.handed.push((CACurrentMediaTime() - newest) * 1e3);
            self.done += 1;
        }

        fn report(&mut self) {
            let test = TESTS[self.test];
            let mut seen = std::mem::take(&mut *self.seen.lock().unwrap());
            let mut shown = std::mem::take(&mut *self.shown_at.lock().unwrap());
            let told = shown.iter().filter(|t| **t < 0.0).count();
            shown.iter_mut().for_each(|t| *t = t.abs());
            shown.sort_by(f64::total_cmp);
            let mut apart: Vec<f64> = shown.windows(2).map(|w| (w[1] - w[0]) * 1e3).collect();
            println!(
                "{:>5} px, {}: seen after {:5.1} ms (from {:4.1} to {:5.1}), handed over after {:4.1} ({:4.1}); {} of {} pictures shown ({told} by when we were told){}",
                test.diameter,
                match (test.touches, test.ahead) {
                    (true, _) => "one touch",
                    (false, 0) => "a stroke, one picture at a time",
                    (false, _) => "a stroke",
                },
                at(&mut seen, 0.5),
                at(&mut seen, 0.01),
                at(&mut seen, 0.99),
                at(&mut self.handed, 0.5),
                at(&mut self.handed, 0.99),
                seen.len(),
                self.done,
                if test.touches {
                    String::new()
                } else {
                    format!(
                        ", {:.1} ms apart ({:.1})",
                        at(&mut apart, 0.5),
                        at(&mut apart, 0.99)
                    )
                }
            );
            self.handed.clear();
            self.done = 0;
            self.hand = None;
            self.began = None;
            self.test += 1;
            if let Some(canvas) = &mut self.canvas {
                canvas.paint.fill(0);
                canvas.send(Area {
                    from: [0; 2],
                    to: VIEW,
                });
            }
        }
    }

    impl ApplicationHandler for App {
        fn resumed(&mut self, events: &ActiveEventLoop) {
            if self.canvas.is_none() {
                let canvas = Canvas::new(events);
                canvas.window.focus_window();
                canvas.send(Area {
                    from: [0; 2],
                    to: VIEW,
                });
                canvas.draw(|_| ());
                self.canvas = Some(canvas);
                self.next = Some(Instant::now() + Duration::from_secs(1));
            }
        }

        fn new_events(&mut self, events: &ActiveEventLoop, _: StartCause) {
            let Some(next) = self.next.filter(|next| *next <= Instant::now()) else {
                return;
            };
            let test = TESTS[self.test];
            self.sample();
            let all = if test.touches { 80 } else { 240 };
            if self.done >= all {
                // What is under way comes to the screen first.
                std::thread::sleep(Duration::from_millis(100));
                self.report();
                if self.test == TESTS.len() {
                    self.next = None;
                    return events.exit();
                }
                self.next = Some(Instant::now() + Duration::from_millis(500));
                return;
            }
            self.random = self
                .random
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            let wait = match test.touches {
                // At any time of a frame.
                true => Duration::from_micros(50_000 + u64::from(self.random >> 16) % 33_000),
                false => Duration::from_millis(4),
            };
            self.next = Some((next + wait).max(Instant::now()));
        }

        fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            if matches!(event, WindowEvent::CloseRequested) {
                events.exit();
            }
        }

        fn about_to_wait(&mut self, events: &ActiveEventLoop) {
            if let Some(next) = self.next {
                events.set_control_flow(ControlFlow::WaitUntil(next));
            }
        }
    }

    pub fn main() {
        let events = EventLoop::new().unwrap();
        events.run_app(&mut App::default()).unwrap();
    }
}
