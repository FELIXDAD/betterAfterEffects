//! Small pictures of media files, for lists and timelines: made in the background, one after the
//! other, and kept while they are looked at. Every program shares them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, mpsc};

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use parking_lot::Mutex;

/// They fit into this.
pub const SIZE: [f64; 2] = [96.0, 64.0];
/// More are not kept: about ten megabytes.
const KEPT: usize = 512;

/// Where a file is, asked for on the thread that reads: a drive that is away must not hold up the
/// window.
pub type Find = Box<dyn FnOnce() -> Option<PathBuf> + Send>;

/// A file as the project calls it, and the number of a frame.
type Key = (String, i64);

struct Job {
    key: Key,
    find: Find,
    ctx: Context,
}

struct Kept {
    /// `None`: it is being made. Else what came of it.
    picture: Option<Option<TextureHandle>>,
    used: u64,
}

#[derive(Default)]
struct Shared {
    all: Mutex<(HashMap<Key, Kept>, u64)>,
}

#[derive(Default)]
pub struct Thumbnails {
    shared: Arc<Shared>,
    jobs: OnceLock<Option<mpsc::SyncSender<Job>>>,
}

/// The one all panels of a program use; the first to ask for it brings it.
pub fn register(app: &mut bae_app::AppBuilder) {
    if app.resource::<Arc<Thumbnails>>().is_some() {
        return;
    }
    let own = Arc::new(Thumbnails::default());
    let _ = app.register_arc::<dyn bae_gpu::WarmUp>("bae.media/thumbnails", own.clone());
    app.insert_resource(own);
}

impl Thumbnails {
    fn jobs(&self) -> Option<&mpsc::SyncSender<Job>> {
        let start = || {
            // (Few at once: by the time others come up something else is looked at.)
            let (tx, rx) = mpsc::sync_channel::<Job>(2);
            let shared = self.shared.clone();
            let work = move || {
                bae_gpu::warm_up::lower_priority();
                let _ = bae_import::formats();
                let mut last = None;
                for job in rx {
                    let image = (job.find)().and_then(|file| picture(&file, job.key.1, &mut last));
                    let texture = image.map(|image| {
                        let name = "media thumbnail";
                        job.ctx.load_texture(name, image, TextureOptions::LINEAR)
                    });
                    if let Some(kept) = shared.all.lock().0.get_mut(&job.key) {
                        kept.picture = Some(texture);
                    }
                    job.ctx.request_repaint();
                }
            };
            let thread = std::thread::Builder::new().name("bae-media-thumbnails".into());
            thread.spawn(work).ok()?;
            Some(tx)
        };
        self.jobs.get_or_init(start).as_ref()
    }

    /// Frame number `frame` of `file`, once it is there. Asked for every time it is drawn.
    pub fn get(
        &self,
        ctx: &Context,
        file: &str,
        frame: i64,
        find: impl FnOnce() -> Find,
    ) -> Option<TextureHandle> {
        let key = (file.to_owned(), frame);
        let mut all = self.shared.all.lock();
        let (kept, turn) = &mut *all;
        *turn += 1;
        if let Some(known) = kept.get_mut(&key) {
            known.used = *turn;
            return known.picture.clone().flatten();
        }
        if kept.len() >= KEPT {
            let mut used: Vec<u64> = kept.values().map(|k| k.used).collect();
            used.sort_unstable();
            let old = used[used.len() / 2];
            kept.retain(|_, k| k.used > old || k.picture.is_none());
        }
        let job = Job {
            key: key.clone(),
            find: find(),
            ctx: ctx.clone(),
        };
        // (While others are being made it is asked for again at the next drawing.)
        if self.jobs()?.try_send(job).is_ok() {
            let used = *turn;
            let picture = None;
            kept.insert(key, Kept { picture, used });
        }
        None
    }

    /// The first frame of a file on this computer.
    pub fn first(&self, ctx: &Context, file: &Path) -> Option<TextureHandle> {
        let path = file.to_owned();
        let find = || Box::new(move || Some(path)) as Find;
        self.get(ctx, &file.to_string_lossy(), 0, find)
    }

    /// Whether it was tried, whatever came of it.
    pub fn tried(&self, file: &Path) -> bool {
        let key = (file.to_string_lossy().into_owned(), 0);
        let all = self.shared.all.lock();
        all.0.get(&key).is_some_and(|k| k.picture.is_some())
    }
}

impl bae_gpu::WarmUp for Thumbnails {
    fn name(&self) -> &str {
        "media thumbnails"
    }

    fn run(&self, _: &Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        let started = self.jobs().map(|_| ());
        started.ok_or_else(|| "could not start the thread for media thumbnails".into())
    }
}

/// The first frame of a file, here and now.
pub fn read(file: &Path) -> Option<ColorImage> {
    picture(file, 0, &mut None)
}

/// A file that is open: the next picture is often of the same one.
type Open = (PathBuf, Box<dyn bae_media::MediaSource>);

fn picture(file: &Path, frame: i64, last: &mut Option<Open>) -> Option<ColorImage> {
    if last.as_ref().is_none_or(|(of, _)| of != file) {
        *last = None;
        let options = bae_media::OpenOptions::default();
        let source = bae_import::formats().open(file, &options).ok()?;
        *last = Some((file.to_owned(), source));
    }
    let (_, source) = last.as_mut()?;
    let request = bae_media::FrameRequest::new(frame.max(0)).straight();
    let frame = source.decode_cpu(&request).ok()?;
    // EXR and float TIFF hold linear light: shown as a new project draws them.
    let info = source.info();
    let float = (info.video.as_ref()).is_some_and(|v| v.sample_type != bae_media::SampleType::UInt);
    let samples = bae_color::interpret::Samples::of(&info.format, float);
    let color = bae_color::interpret::input_transform(
        &Default::default(),
        &Default::default(),
        &bae_color::WorkingSpace::unmanaged(),
        samples,
        bae_color::ae_working_space,
    )
    .unwrap_or_default();
    let (w, h) = (frame.width, frame.height);
    if w == 0 || h == 0 {
        return None;
    }
    let scale = (SIZE[0] / f64::from(w))
        .min(SIZE[1] / f64::from(h))
        .min(1.0);
    let side = |n: u32| (f64::from(n) * scale).round().max(1.0) as u32;
    let (width, height) = (side(w), side(h));
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let [r, g, b, a] = frame.pixel_f32(x * w / width, y * h / height);
            let [r, g, b] = color.apply([r, g, b]);
            rgba.extend([r, g, b, a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }
    let size = [width as usize, height as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, &rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture comes when it was made; what cannot be read is tried once.
    #[test]
    fn a_picture_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        let mut encoder = png::Encoder::new(std::fs::File::create(&path).unwrap(), 192, 96);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&vec![200; 192 * 96 * 3]).unwrap();
        writer.finish().unwrap();
        let (ctx, all) = (Context::default(), Thumbnails::default());
        let missing = dir.path().join("missing.png");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut found = None;
        while (found.is_none() || !all.tried(&missing)) && std::time::Instant::now() < until {
            found = all.first(&ctx, &path);
            assert!(all.first(&ctx, &missing).is_none());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(found.expect("made").size(), [96, 48]);
    }
}
