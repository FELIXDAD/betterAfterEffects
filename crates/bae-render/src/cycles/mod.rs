//! Optional, out-of-process path tracing. There is no Cycles code or device
//! discovery in the application. Non-rendered views never launch the helper.
mod cache;
mod client;
pub use cache::{Pending, warm_walkthrough};
pub(crate) use cache::{composite, resolve};
mod scene;

use client::Client;
use parking_lot::Mutex;
pub use scene::{Scene, enabled};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;

pub fn program() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "rimcycles.exe"
    } else {
        "rimcycles"
    };
    let base = std::env::current_exe()
        .ok()?
        .parent()?
        .join("components/rimcycles");
    [base.join(name), base.join("5.3.0").join(name)]
        .into_iter()
        .find(|p| p.is_file())
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Settings {
    width: u32,
    height: u32,
    samples: u32,
    final_only: bool,
}
impl Settings {
    fn bytes(self) -> usize {
        self.width as usize * self.height as usize * 16
    }
    fn preview(scene: &Scene, fast: bool) -> Self {
        let [w, h] = scene.size;
        let edge = if fast { 320. } else { 1024. };
        let scale = (f64::from(w.max(h)) / edge).max(1.);
        Self {
            width: (f64::from(w) / scale).round().max(1.) as u32,
            height: (f64::from(h) / scale).round().max(1.) as u32,
            samples: if fast { 1 } else { scene.samples.max(32) },
            final_only: false,
        }
    }
}

struct Image {
    size: [u32; 2],
    samples: u32,
    done: bool,
    device: String,
    pixels: Vec<[f32; 4]>,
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
        let mut bytes = Vec::with_capacity(self.pixels.len() * 4);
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

type PreviewJob = (Arc<Scene>, Settings, &'static str);
#[derive(Default)]
struct Mailbox {
    generation: u64,
    request: Option<PreviewJob>,
    reply: Option<Result<PreviewFrame, String>>,
}

/// One replaceable request, one replaceable reply. Dragging never builds a
/// queue of images, and stale frames cannot be published after a camera edit.
pub struct Preview {
    mailbox: Arc<Mutex<Mailbox>>,
    wake: mpsc::SyncSender<()>,
    last: Option<(u64, Settings, &'static str)>,
}

impl Preview {
    pub fn spawn() -> std::io::Result<Self> {
        let mailbox = Arc::new(Mutex::new(Mailbox::default()));
        let (wake, rx) = mpsc::sync_channel(1);
        let work = mailbox.clone();
        std::thread::Builder::new()
            .name("Cycles viewport".into())
            .spawn(move || {
                let mut client = Client::default();
                let mut backend = "";
                loop {
                    match rx.recv_timeout(Duration::from_secs(30)) {
                        Ok(()) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            client = Client::default();
                            continue;
                        }
                    }
                    let (request, id) = {
                        let mut m = work.lock();
                        (m.request.take(), m.generation)
                    };
                    let Some((scene, settings, device)) = request else {
                        continue;
                    };
                    if backend != device {
                        client = Client::default();
                        backend = device;
                    }
                    let publish = |reply| {
                        let mut m = work.lock();
                        if m.generation == id {
                            m.reply = Some(reply);
                        }
                    };
                    let result = client.render(
                        device,
                        &scene,
                        settings,
                        || work.lock().generation != id,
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
                        publish(Err(e.to_string()))
                    }
                }
            })?;
        Ok(Self {
            mailbox,
            wake,
            last: None,
        })
    }

    pub fn request(&mut self, scene: Arc<Scene>, dragging: bool) -> bool {
        let settings = Settings::preview(&scene, dragging);
        let device = device(&scene);
        let key = (scene.key, settings, device);
        if self.last == Some(key) {
            return false;
        }
        self.last = Some(key);
        let mut m = self.mailbox.lock();
        m.generation = m.generation.wrapping_add(1);
        m.request = Some((scene, settings, device));
        m.reply = None;
        let _ = self.wake.try_send(());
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
        m.request = None;
    }
}

#[cfg(test)]
mod tests;
