//! The same full-resolution frame backs the edit monitor, grading and export.
//! Interactive callers keep rasterizing until it is ready. A single worker
//! gives visible frames priority over the walkthrough's speculative frames.
use super::{Client, Scene, Settings};
use crate::{
    AssetFiles, Camera, CustomContent, EncodeContext, GpuImage, ImageAlpha, LayerContent,
    LayerSource, RenderComp, RenderError, RenderLayer, SourceRequest,
};
use bae_anim::{EvaluatedComp, Evaluator};
use bae_gpu::wgpu;
use bae_model::{PrimPath, Stage, StageSnapshot, Time};
use parking_lot::{Condvar, Mutex};
use rustc_hash::FxHashMap;
use std::collections::VecDeque;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{
    Arc, LazyLock, OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct Key {
    frame: i64,
    scene: u64,
    size: [u32; 2],
    samples: u32,
    linear: bool,
}

impl Key {
    fn new(scene: &Scene, linear: bool) -> Self {
        Self {
            frame: scene.frame,
            scene: scene.key,
            size: scene.size,
            samples: scene.samples,
            linear,
        }
    }

    fn hash64(self) -> u64 {
        let mut h = rustc_hash::FxHasher::default();
        self.hash(&mut h);
        h.finish()
    }

    fn file(self) -> Option<PathBuf> {
        static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
        let base = ROOT.get_or_init(|| {
            Some(
                bae_platform::AppDirs::resolve()
                    .ok()?
                    .cache
                    .join("rimcycles/v2"),
            )
        });
        Some(
            base.as_ref()?
                .join(format!("{}-{:016x}.rgba16f", self.frame, self.hash64())),
        )
    }

    fn len(self) -> usize {
        self.size[0] as usize * self.size[1] as usize * 8
    }

    fn read(self) -> Option<Arc<Frame>> {
        let file = self.file()?;
        if fs::metadata(&file).ok()?.len() != self.len() as u64 {
            return None;
        }
        let data = fs::read(file).ok()?;
        (data.len() == self.len()).then(|| Arc::new(Frame { data, key: self }))
    }
}

struct Frame {
    key: Key,
    data: Vec<u8>,
}

impl Frame {
    fn store(&self) -> std::io::Result<()> {
        let Some(file) = self.key.file() else {
            return Ok(());
        };
        let root = file.parent().unwrap();
        fs::create_dir_all(root)?;
        let tmp = file.with_extension(format!("{}.partial", std::process::id()));
        if let Err(e) = fs::write(&tmp, &self.data) {
            let _ = fs::remove_file(tmp);
            return Err(e);
        }
        if let Err(e) = fs::rename(&tmp, &file) {
            let _ = fs::remove_file(tmp);
            if !file.exists() {
                return Err(e);
            }
        }
        // This path is used by the single background writer only. Keep at
        // least a full 1080p walk-through, plus room for edits and a retry.
        prune(root, 3 << 30);
        Ok(())
    }
}

fn prune(root: &std::path::Path, budget: u64) {
    let Ok(items) = fs::read_dir(root) else {
        return;
    };
    let mut files = Vec::new();
    let mut total = 0;
    for item in items.flatten() {
        let path = item.path();
        if path.extension().is_none_or(|s| s != "rgba16f") {
            continue;
        }
        let Ok(meta) = item.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        total += meta.len();
        files.push((meta.modified().ok(), path, meta.len()));
    }
    if total <= budget {
        return;
    }
    files.sort_unstable_by_key(|(modified, _, _)| *modified);
    for (_, path, size) in files {
        if fs::remove_file(path).is_ok() {
            total -= size;
            if total <= budget {
                break;
            }
        }
    }
}

impl LayerSource for Frame {
    fn size(&self) -> [u32; 2] {
        self.key.size
    }
    fn content_hash(&self, _: Time) -> u64 {
        self.key.hash64()
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        _: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        let [width, height] = self.key.size;
        let texture = bae_gpu::transfer::create_texture_with_data(
            ctx.gpu,
            &wgpu::TextureDescriptor {
                label: Some("Cycles RGBA"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: crate::pool::POOL_USAGE,
                view_formats: &[],
            },
            &self.data,
        )?;
        Ok(GpuImage::from_texture(texture, ImageAlpha::Premultiplied))
    }
}

pub(crate) fn resolve(data: &CustomContent) -> Option<Arc<dyn LayerSource>> {
    if data.provider != "better.cycles" {
        return None;
    }
    Some(data.data.clone().downcast::<Frame>().ok()?)
}

type Answer = Result<Arc<Frame>, String>;

#[derive(Default)]
struct Ticket {
    answer: Mutex<Option<Answer>>,
    changed: Condvar,
}

impl Ticket {
    fn finish(&self, value: Answer) {
        *self.answer.lock() = Some(value);
        self.changed.notify_all();
    }
    fn wait(&self) -> Answer {
        let mut answer = self.answer.lock();
        while answer.is_none() {
            self.changed.wait(&mut answer);
        }
        answer.as_ref().unwrap().clone()
    }
}

#[derive(Clone)]
pub struct Pending(Arc<Ticket>);
impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cycles pending")
    }
}
impl Pending {
    pub fn finished(&self) -> bool {
        self.0.answer.lock().is_some()
    }
}

struct Job {
    key: Key,
    scene: Arc<Scene>,
    ticket: Arc<Ticket>,
    playback: bool,
}

#[derive(Default)]
struct Queue {
    ready: VecDeque<Arc<Frame>>,
    bytes: usize,
    busy: FxHashMap<Key, Arc<Ticket>>,
    jobs: VecDeque<Job>,
    running: bool,
}

static CACHE: LazyLock<Mutex<Queue>> = LazyLock::new(Mutex::default);
static WAKE: Condvar = Condvar::new();
const BUDGET: usize = 256 << 20;

impl Queue {
    fn save(&mut self, frame: Arc<Frame>) {
        self.bytes += frame.data.len();
        self.ready.push_front(frame);
        while self.bytes > BUDGET && self.ready.len() > 1 {
            self.bytes -= self.ready.pop_back().unwrap().data.len();
        }
    }

    fn lookup(&self, key: Key) -> Option<Arc<Frame>> {
        self.ready.iter().find(|f| f.key == key).cloned()
    }

    fn pending(&mut self, key: Key, playback: bool) -> Option<Arc<Ticket>> {
        let ticket = self.busy.get(&key)?.clone();
        if !playback && let Some(job) = self.jobs.iter_mut().find(|job| job.key == key) {
            job.playback = false;
        }
        Some(ticket)
    }

    fn trim(&mut self) {
        if self.jobs.len() > 24
            && let Some(index) = self.jobs.iter().rposition(|job| job.playback)
        {
            let old = self.jobs.remove(index).unwrap();
            self.busy.remove(&old.key);
            old.ticket.finish(Err("Cycles frame superseded".into()));
        }
    }
}

fn request(scene: Arc<Scene>, linear: bool, preload: bool, wait: bool) -> Arc<Ticket> {
    let key = Key::new(&scene, linear);
    let playback = !preload && !wait;
    let mut cache = CACHE.lock();
    if let Some(ticket) = cache.pending(key, playback) {
        return ticket;
    }
    let ticket = Arc::new(Ticket::default());
    if let Some(frame) = cache.lookup(key) {
        ticket.finish(Ok(frame));
        return ticket;
    }
    if !preload && !crate::is_interactive_thread() {
        drop(cache);
        let frame = key.read();
        cache = CACHE.lock();
        if let Some(ticket) = cache.pending(key, playback) {
            return ticket;
        }
        if let Some(frame) = cache.lookup(key) {
            ticket.finish(Ok(frame));
            return ticket;
        }
        if let Some(frame) = frame {
            cache.save(frame.clone());
            ticket.finish(Ok(frame));
            return ticket;
        }
    }
    if !cache.running {
        if let Err(error) = std::thread::Builder::new()
            .name("Cycles final frames".into())
            .spawn(worker)
        {
            ticket.finish(Err(error.to_string()));
            return ticket;
        }
        cache.running = true;
    }
    cache.busy.insert(key, ticket.clone());
    let job = Job {
        key,
        scene,
        ticket: ticket.clone(),
        playback,
    };
    if preload {
        cache.jobs.push_back(job);
    } else {
        cache.jobs.push_front(job);
    }
    // Discard unseen playback requests before they retain a whole movie.
    cache.trim();
    WAKE.notify_one();
    ticket
}

fn worker() {
    let mut client = Client::default();
    let mut backend = "";
    loop {
        let job = {
            let mut queue = CACHE.lock();
            while queue.jobs.is_empty() {
                if WAKE
                    .wait_for(&mut queue, Duration::from_secs(30))
                    .timed_out()
                    && queue.jobs.is_empty()
                {
                    queue.running = false;
                    return;
                }
            }
            queue.jobs.pop_front().unwrap()
        };
        let result = if let Some(frame) = job.key.read() {
            Ok(frame)
        } else {
            let device = super::device(&job.scene);
            if device != backend {
                client = Client::default();
                backend = device;
            }
            render(&mut client, device, &job)
        };
        let mut queue = CACHE.lock();
        queue.busy.remove(&job.key);
        if let Ok(frame) = &result {
            queue.save(frame.clone())
        }
        job.ticket.finish(result);
    }
}

fn render(client: &mut Client, device: &str, job: &Job) -> Answer {
    let key = job.key;
    let [width, height] = key.size;
    let settings = Settings {
        width,
        height,
        samples: key.samples,
        final_only: true,
    };
    let mut result = None;
    client
        .render(
            device,
            &job.scene,
            settings,
            || false,
            |image| {
                if !image.done {
                    return;
                }
                let mut data = Vec::with_capacity(key.len());
                for pixel in image.pixels {
                    let a = pixel[3].clamp(0., 1.);
                    let mut rgba = pixel;
                    if !key.linear {
                        for v in &mut rgba[..3] {
                            *v = super::display_channel(*v, a) * a;
                        }
                    }
                    let packed = rgba.map(|v| half::f16::from_f32(v).to_bits());
                    data.extend_from_slice(bytemuck::bytes_of(&packed));
                }
                let frame = Arc::new(Frame { data, key });
                if let Err(e) = frame.store() {
                    tracing::warn!("Cycles disk cache: {e}");
                }
                result = Some(frame);
            },
        )
        .map_err(|e| e.to_string())?;
    result.ok_or_else(|| "Cycles frame incomplete".into())
}

pub(crate) fn composite(
    stage: &Stage,
    ec: &EvaluatedComp,
    assets: &AssetFiles,
    rc: &mut RenderComp,
    wait: bool,
    pending: &mut Vec<Pending>,
) -> Result<(), RenderError> {
    let camera = rc
        .camera
        .unwrap_or_else(|| Camera::default_for(ec.width, ec.height, ec.pixel_aspect));
    let Some(scene) = Scene::evaluate(stage, ec, camera, assets, wait) else {
        return Ok(());
    };
    let ticket = request(scene.clone(), rc.working_space.linearize, false, wait);
    let frame = if wait {
        ticket.wait().map_err(RenderError::Other)?
    } else {
        let result = ticket.answer.lock().clone();
        match result {
            Some(Ok(frame)) => frame,
            Some(Err(e)) => {
                tracing::warn!("Cycles: {e}");
                return Ok(());
            }
            None => {
                pending.push(Pending(ticket));
                return Ok(());
            }
        }
    };
    let i = scene.layers[0];
    let path = rc.layers[i].path.clone();
    for &j in &scene.layers[1..] {
        rc.layers[j].content = LayerContent::None;
        rc.layers[j].visible = false;
    }
    rc.layers[i] = RenderLayer::new(
        path.clone(),
        LayerContent::Custom(CustomContent {
            provider: "better.cycles".into(),
            prim: path,
            size: Some(frame.key.size),
            hash: frame.key.hash64(),
            data: frame,
        }),
    );
    Ok(())
}

static WALK: AtomicU64 = AtomicU64::new(0);

/// Warm the four-second walkthrough, starting with the frame used by the
/// walkthrough bookmark. Only one speculative frame is ever outstanding.
pub fn warm_walkthrough(stage: &Stage, comp: PrimPath, place: Option<PathBuf>) {
    let generation = WALK.fetch_add(1, Ordering::Relaxed) + 1;
    if !super::enabled(stage, &comp) || super::program().is_none() {
        return;
    }
    let snapshot = StageSnapshot::take(stage);
    let _ = std::thread::Builder::new()
        .name("Cycles walkthrough".into())
        .spawn(move || {
            let Ok(stage) = snapshot.restore() else {
                tracing::warn!("Could not restore the Cycles walkthrough");
                return;
            };
            let mut eval = Evaluator::new();
            let start = std::time::Instant::now();
            let assets = AssetFiles::open(place.as_deref());
            let linear = crate::input::project_working_space(&stage).linearize;
            for i in std::iter::once(50).chain((0..100).filter(|i| *i != 50)) {
                if WALK.load(Ordering::Relaxed) != generation {
                    return;
                }
                let time = Time::from_seconds(i as f64 / 25.);
                let Ok(ec) = eval.evaluate_comp(&stage, &comp, time) else {
                    return;
                };
                let camera =
                    crate::anim::active_camera(&stage, &ec, crate::LayerSwitchUse::CURRENT)
                        .unwrap_or_else(|| {
                            Camera::default_for(ec.width, ec.height, ec.pixel_aspect)
                        });
                let Some(scene) = Scene::evaluate(&stage, &ec, camera, &assets, true) else {
                    return;
                };
                if let Err(e) = request(scene, linear, true, true).wait() {
                    tracing::warn!("Cycles walkthrough frame {i}: {e}");
                    return;
                }
                if i == 50 || i == 99 {
                    tracing::info!(
                        "Cycles walkthrough frame {i} ready after {:?}",
                        start.elapsed()
                    );
                }
            }
        });
}
