//! Optional, out-of-process path tracing. There is no Cycles code or device
//! discovery in the application. Non-rendered views never launch the helper.
mod cache;
mod client;
pub use cache::{Pending, Stream, View};
pub(crate) use cache::{composite, prefetch, resolve};
mod scene;
mod status;
pub use status::{Notice, notice, retry};

use client::Client;
use parking_lot::Mutex;
pub use scene::{Scene, enabled, selected};
use std::path::PathBuf;
use std::sync::Arc;

pub fn program() -> Option<PathBuf> {
    if status::blocked() {
        return None;
    }
    let name = if cfg!(windows) {
        "rimcycles.exe"
    } else {
        "rimcycles"
    };
    let base = std::env::current_exe()
        .ok()?
        .parent()?
        .join("components/rimcycles");
    let exe = base.join(name);
    if exe.is_file() {
        Some(exe)
    } else {
        if base.is_dir() {
            status::record(Notice::Reinstall);
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Settings {
    width: u32,
    height: u32,
    samples: u32,
    final_only: bool,
    moving: bool,
}
impl Settings {
    fn bytes(self) -> usize {
        self.width as usize * self.height as usize * 16
    }
    fn preview(scene: &Scene, fast: bool) -> Self {
        let [w, h] = scene.size;
        let edge = if fast { 1280. } else { f64::from(w.max(h)) };
        let scale = (f64::from(w.max(h)) / edge).max(1.);
        Self {
            width: (f64::from(w) / scale).round().max(1.) as u32,
            height: (f64::from(h) / scale).round().max(1.) as u32,
            samples: if fast { 1 } else { scene.samples.max(32) },
            final_only: fast,
            moving: fast,
        }
    }
}

struct Image {
    size: [u32; 2],
    samples: u32,
    done: bool,
    device: String,
    pixels: Vec<[f32; 4]>,
    half: Vec<u8>,
}

fn display_channel(linear: f32, alpha: f32) -> f32 {
    let x = (linear / alpha.max(1e-6)).max(0.);
    // Soft shoulder above middle grey, then the sRGB transfer.
    let x = if x > 0.7 { 1. - 0.09 / (x - 0.4) } else { x };
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    }
}

impl Image {
    fn display(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.size[0] as usize * self.size[1] as usize * 4);
        if !self.half.is_empty() {
            static LUT: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
                (0..=u16::MAX)
                    .map(|h| {
                        (display_channel(half::f16::from_bits(h).to_f32(), 1.) * 255. + 0.5) as u8
                    })
                    .collect()
            });
            let lut = &*LUT;
            for p in self.half.as_chunks::<8>().0 {
                let c = |i: usize| u16::from_le_bytes([p[i], p[i + 1]]);
                if c(6) == 0x3c00 {
                    bytes.extend_from_slice(&[
                        lut[c(0) as usize],
                        lut[c(2) as usize],
                        lut[c(4) as usize],
                        255,
                    ]);
                } else {
                    let a = half::f16::from_bits(c(6)).to_f32().clamp(0., 1.);
                    let one = |i| {
                        (display_channel(half::f16::from_bits(c(i)).to_f32(), a) * 255. + 0.5) as u8
                    };
                    bytes.extend_from_slice(&[one(0), one(2), one(4), (a * 255. + 0.5) as u8]);
                }
            }
            return bytes;
        }
        for &[r, g, b, a] in &self.pixels {
            let alpha = a.clamp(0., 1.);
            let one = |linear: f32| (display_channel(linear, alpha) * 255. + 0.5) as u8;
            bytes.extend_from_slice(&[one(r), one(g), one(b), (alpha * 255. + 0.5) as u8]);
        }
        bytes
    }
}

#[cfg(target_os = "macos")]
fn device(scene: &Arc<Scene>) -> &'static str {
    use std::sync::{
        Once,
        atomic::{AtomicBool, Ordering},
    };
    static WARM: Once = Once::new();
    static READY: AtomicBool = AtomicBool::new(false);
    WARM.call_once(|| {
        let scene = scene.clone();
        let _ = std::thread::Builder::new()
            .name("Cycles Metal warmup".into())
            .spawn(move || {
                let _ = Client::default().render(
                    "METAL",
                    &scene,
                    Settings::preview(&scene, true),
                    || false,
                    |image| {
                        READY.store(image.device == "METAL", Ordering::Release);
                    },
                );
            });
    });
    if READY.load(Ordering::Acquire) {
        "METAL"
    } else {
        "CPU"
    }
}

#[cfg(not(target_os = "macos"))]
fn device(_scene: &Arc<Scene>) -> &'static str {
    "AUTO"
}

pub struct PreviewFrame {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
    pub samples: u32,
    pub done: bool,
    pub device: String,
}

#[derive(Default)]
struct Mailbox {
    generation: u64,
    reply: Option<Result<PreviewFrame, String>>,
}

struct ViewportJob {
    mailbox: Arc<Mutex<Mailbox>>,
    generation: u64,
    scene: Arc<Scene>,
    settings: Settings,
}
impl ViewportJob {
    fn stale(&self) -> bool {
        self.mailbox.lock().generation != self.generation
    }
    fn run(&self, client: &mut Client, device: &str) {
        let publish = |reply| {
            let mut m = self.mailbox.lock();
            if m.generation == self.generation {
                m.reply = Some(reply);
            }
        };
        let result = client.render(
            device,
            &self.scene,
            self.settings,
            || self.stale(),
            |f| {
                publish(Ok(PreviewFrame {
                    rgba: f.display(),
                    size: f.size.map(|v| v as usize),
                    samples: f.samples,
                    done: f.done,
                    device: f.device,
                }));
            },
        );
        if let Err(e) = result {
            publish(Err(e.to_string()));
        }
    }
}

/// Viewport, edit and composite frames use the same persistent component.
#[derive(Default)]
pub struct Preview {
    mailbox: Arc<Mutex<Mailbox>>,
    last: Option<(u64, Settings, &'static str)>,
}

impl Preview {
    pub fn spawn() -> std::io::Result<Self> {
        Ok(Self::default())
    }
    pub fn request(&mut self, scene: Arc<Scene>, dragging: bool) -> bool {
        let settings = Settings::preview(&scene, dragging);
        let key = (scene.key, settings, device(&scene));
        if self.last == Some(key) {
            return false;
        }
        self.last = Some(key);
        let generation = {
            let mut m = self.mailbox.lock();
            m.generation = m.generation.wrapping_add(1);
            m.reply = None;
            m.generation
        };
        if let Err(e) = cache::viewport(ViewportJob {
            mailbox: self.mailbox.clone(),
            generation,
            scene,
            settings,
        }) {
            self.mailbox.lock().reply = Some(Err(e.to_string()));
        }
        true
    }
    pub fn take(&self) -> Option<Result<PreviewFrame, String>> {
        self.mailbox.lock().reply.take()
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        let mut m = self.mailbox.lock();
        m.generation = m.generation.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests;
