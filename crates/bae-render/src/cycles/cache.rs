//! The same full-resolution frame backs the edit monitor, grading and export.
//! Interactive callers keep rasterizing until it is ready. A single worker
//! gives visible frames priority over the walkthrough's speculative frames.
use super::{Client, Scene, Settings};
use crate::{
    AssetFiles, CustomContent, EncodeContext, GpuImage, ImageAlpha, LayerContent, LayerSource,
    RenderComp, RenderError, RenderLayer, SourceRequest,
};
use bae_anim::EvaluatedComp;
use bae_gpu::wgpu;
use bae_model::{PrimPath, Stage, Time};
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

    fn preview(scene: &Scene, linear: bool) -> (Self, Self) {
        let full = Self {
            samples: scene.samples.max(32),
            ..Self::new(scene, linear)
        };
        let quick = Settings::preview(scene, true);
        (
            full,
            Self {
                size: [quick.width, quick.height],
                samples: quick.samples,
                ..full
            },
        )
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
        (data.len() == self.len()).then(|| Frame::new(self, data))
    }
}

struct Frame {
    key: Key,
    data: Vec<u8>,
    uploaded: Mutex<Option<(std::sync::Weak<bae_gpu::GpuContext>, wgpu::Texture)>>,
}

impl Frame {
    fn new(key: Key, data: Vec<u8>) -> Arc<Self> {
        Arc::new(Self {
            key,
            data,
            uploaded: Mutex::default(),
        })
    }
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
        prune(root, 8 << 30);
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
        let mut uploaded = self.uploaded.lock();
        if let Some((device, texture)) = &*uploaded
            && std::ptr::eq(device.as_ptr(), Arc::as_ptr(ctx.gpu))
        {
            return Ok(GpuImage::from_texture(
                texture.clone(),
                ImageAlpha::Premultiplied,
            ));
        }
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
        *uploaded = Some((Arc::downgrade(ctx.gpu), texture.clone()));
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

/// One independent playhead. A seek or an edit cancels the exact generation
/// being prepared; another monitor displaying the same frame can still use it.
#[derive(Clone, Debug, Default)]
pub struct Stream(Arc<AtomicU64>);

impl Stream {
    pub fn invalidate(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
    pub fn view(&self, moving: bool, idle: bool) -> View {
        View {
            generation: self.0.load(Ordering::Acquire),
            stream: self.clone(),
            raster_root: false,
            moving,
            idle,
        }
    }
}

#[derive(Clone, Debug)]
pub struct View {
    generation: u64,
    stream: Stream,
    pub(crate) raster_root: bool,
    moving: bool,
    idle: bool,
}
impl View {
    /// BetterBlend draws its free camera on top of the rasterized root.
    pub fn raster_root(mut self, raster: bool) -> Self {
        self.raster_root = raster;
        self
    }
    fn stale(&self) -> bool {
        self.generation != self.stream.0.load(Ordering::Acquire)
    }
}

#[derive(Default)]
struct Ticket {
    answer: Mutex<Option<Answer>>,
    changed: Condvar,
    state: Arc<AtomicU64>,
    users: Mutex<Vec<View>>,
    required: std::sync::atomic::AtomicBool,
}
impl Ticket {
    fn subscribe(&self, view: Option<&View>) {
        if let Some(view) = view {
            let mut users = self.users.lock();
            users.retain(|v| !v.stale() && !Arc::ptr_eq(&v.stream.0, &view.stream.0));
            users.push(view.clone());
        } else {
            self.required.store(true, Ordering::Release);
        }
    }
    fn stale(&self) -> bool {
        !self.required.load(Ordering::Acquire) && self.users.lock().iter().all(View::stale)
    }
    fn finish(&self, value: Answer) {
        let state = if value.is_ok() { 1 } else { 2 };
        *self.answer.lock() = Some(value);
        self.state.store(state, Ordering::Release);
        self.changed.notify_all();
    }
    fn idle_wait(&self, view: &View) -> Option<Answer> {
        let mut answer = self.answer.lock();
        while answer.is_none() && !view.stale() {
            self.changed
                .wait_for(&mut answer, Duration::from_millis(20));
        }
        answer.clone()
    }
    fn wait(&self) -> Answer {
        let mut answer = self.answer.lock();
        while answer.is_none() {
            self.changed.wait(&mut answer);
        }
        answer.as_ref().unwrap().clone()
    }
}

/// A display cache can track an outstanding answer without pinning its pixels.
#[derive(Clone, Debug)]
pub struct Pending(Arc<AtomicU64>);
impl Pending {
    pub fn finished(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }
    pub fn ready(&self) -> bool {
        self.0.load(Ordering::Acquire) == 1
    }
}

struct Job {
    key: Key,
    scene: Arc<Scene>,
    disk: Key,
    ticket: Arc<Ticket>,
    idle: bool,
    moving: bool,
}

#[derive(Default)]
struct Queue {
    ready: VecDeque<Arc<Frame>>,
    bytes: usize,
    busy: FxHashMap<Key, Arc<Ticket>>,
    jobs: VecDeque<Job>,
    views: VecDeque<super::ViewportJob>,
    running: bool,
}
static CACHE: LazyLock<Mutex<Queue>> = LazyLock::new(Mutex::default);
static WAKE: Condvar = Condvar::new();
const BUDGET: usize = 3 << 30;
const MAX_MOVING: usize = 6;

impl Queue {
    fn start(&mut self) -> std::io::Result<()> {
        if !self.running {
            std::thread::Builder::new()
                .name("Cycles".into())
                .spawn(worker)?;
            self.running = true;
        }
        Ok(())
    }
    fn save(&mut self, frame: Arc<Frame>) {
        if let Some(i) = self.ready.iter().position(|f| f.key == frame.key) {
            self.bytes -= self.ready.remove(i).unwrap().data.len();
        }
        self.bytes += frame.data.len();
        self.ready.push_front(frame);
        while self.bytes > BUDGET && self.ready.len() > 1 {
            self.bytes -= self.ready.pop_back().unwrap().data.len();
        }
    }
    fn lookup(&mut self, key: Key) -> Option<Arc<Frame>> {
        let index = self.ready.iter().position(|f| f.key == key)?;
        let frame = self.ready.remove(index)?;
        self.ready.push_front(frame.clone());
        Some(frame)
    }
    fn discard(&mut self, i: usize) {
        let old = self.jobs.remove(i).unwrap();
        self.busy.remove(&old.key);
        old.ticket.finish(Err("Cycles frame superseded".into()));
    }
    fn trim(&mut self) {
        for i in (0..self.jobs.len()).rev() {
            if self.jobs[i].ticket.stale() {
                self.discard(i);
            }
        }
        if self.jobs.iter().filter(|j| j.moving).count() > MAX_MOVING
            && let Some(i) = self.jobs.iter().position(|j| j.moving)
        {
            self.discard(i);
        }
    }
}

pub(super) fn viewport(job: super::ViewportJob) -> std::io::Result<()> {
    let mut queue = CACHE.lock();
    queue.start()?;
    queue.views.retain(|j| !j.stale());
    queue.views.push_back(job);
    WAKE.notify_one();
    Ok(())
}

fn request(scene: Arc<Scene>, key: Key, disk: Key, view: Option<&View>) -> Arc<Ticket> {
    let mut queue = CACHE.lock();
    let idle = view.is_some_and(|v| v.idle);
    let moving = view.is_some_and(|v| v.moving);
    if let Some(ticket) = queue.busy.get(&key).cloned() {
        ticket.subscribe(view);
        if !idle && let Some(i) = queue.jobs.iter().position(|j| j.key == key && j.idle) {
            let mut job = queue.jobs.remove(i).unwrap();
            job.idle = false;
            queue.jobs.push_front(job);
        }
        return ticket;
    }
    let ticket = Arc::new(Ticket::default());
    if let Some(frame) = queue.lookup(key) {
        ticket.finish(Ok(frame));
        return ticket;
    }
    if let Err(e) = queue.start() {
        ticket.finish(Err(e.to_string()));
        return ticket;
    }
    ticket.subscribe(view);
    queue.busy.insert(key, ticket.clone());
    let job = Job {
        key,
        disk,
        scene,
        ticket: ticket.clone(),
        idle,
        moving,
    };
    if idle {
        queue.jobs.push_back(job);
    } else if moving {
        let index = queue
            .jobs
            .iter()
            .position(|j| j.idle)
            .unwrap_or(queue.jobs.len());
        queue.jobs.insert(index, job);
    } else {
        queue.jobs.push_front(job);
    }
    queue.trim();
    WAKE.notify_one();
    ticket
}

fn worker() {
    let mut client = Client::default();
    let mut backend = "";
    loop {
        let mut queue = CACHE.lock();
        while queue.jobs.is_empty() && queue.views.is_empty() {
            if WAKE
                .wait_for(&mut queue, Duration::from_secs(30))
                .timed_out()
                && queue.jobs.is_empty()
                && queue.views.is_empty()
            {
                queue.running = false;
                return;
            }
        }
        let next = if let Some(view) = queue.views.pop_front() {
            Ok(view)
        } else {
            Err(queue.jobs.pop_front().unwrap())
        };
        drop(queue);
        let scene = match &next {
            Ok(v) => &v.scene,
            Err(j) => &j.scene,
        };
        let device = super::device(scene);
        if backend != device {
            client = Client::default();
            backend = device;
        }
        let job = match next {
            Ok(view) => {
                if !view.stale() {
                    view.run(&mut client, device);
                }
                continue;
            }
            Err(job) => job,
        };
        let result = if job.ticket.stale() {
            Err("Cycles frame superseded".into())
        } else if let Some(frame) = job.disk.read() {
            Ok(frame)
        } else {
            render(&mut client, device, &job)
        };
        let mut queue = CACHE.lock();
        queue.busy.remove(&job.key);
        if let Ok(frame) = &result {
            queue.save(frame.clone());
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
        moving: job.moving,
    };
    let mut result = None;
    client
        .render(
            device,
            &job.scene,
            settings,
            || job.ticket.stale(),
            |image| {
                if !image.done || job.ticket.stale() {
                    return;
                }
                let mut data = image.half;
                if !data.is_empty() && !key.linear {
                    static LUT: LazyLock<Vec<u16>> = LazyLock::new(|| {
                        (0..=u16::MAX)
                            .map(|v| {
                                half::f16::from_f32(super::display_channel(
                                    half::f16::from_bits(v).to_f32(),
                                    1.,
                                ))
                                .to_bits()
                            })
                            .collect()
                    });
                    let table = &*LUT;
                    for pixel in data.as_chunks_mut::<8>().0 {
                        let alpha = u16::from_le_bytes([pixel[6], pixel[7]]);
                        for v in pixel[..6].as_chunks_mut::<2>().0 {
                            let half = u16::from_le_bytes(*v);
                            let encoded = if alpha == 0x3c00 {
                                table[half as usize]
                            } else {
                                let a = half::f16::from_bits(alpha).to_f32().clamp(0., 1.);
                                half::f16::from_f32(
                                    super::display_channel(half::f16::from_bits(half).to_f32(), a)
                                        * a,
                                )
                                .to_bits()
                            };
                            v.copy_from_slice(&encoded.to_le_bytes());
                        }
                    }
                }
                if data.is_empty() {
                    data.reserve(key.len());
                }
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
                let frame = Frame::new(key, data);
                if !job.moving
                    && let Err(e) = frame.store()
                {
                    tracing::warn!("Cycles disk cache: {e}");
                }
                result = Some(frame);
            },
        )
        .map_err(|e| e.to_string())?;
    result.ok_or_else(|| "Cycles frame incomplete".into())
}

/// Traverses the evaluated tree, including edited clip time maps and nested
/// precomps. Speculation never blocks a playback lane or draws 2D layers.
pub(crate) fn prefetch(
    stage: &Stage,
    ec: &EvaluatedComp,
    assets: &AssetFiles,
    view: &View,
) -> Vec<Pending> {
    if super::status::blocked() {
        return Vec::new();
    }
    struct Pass<'a> {
        stage: &'a Stage,
        assets: &'a AssetFiles,
        view: &'a View,
        linear: bool,
        pending: Vec<Pending>,
    }
    impl Pass<'_> {
        fn visit(&mut self, ec: &EvaluatedComp, instance: Option<&PrimPath>) {
            if self.view.stale() {
                return;
            }
            if (instance.is_some() || !self.view.raster_root)
                && super::selected(self.stage, &ec.path, instance)
            {
                let camera = crate::anim::active_camera(ec, crate::LayerSwitchUse::CURRENT)
                    .unwrap_or_else(|| {
                        crate::Camera::default_for(ec.width, ec.height, ec.pixel_aspect)
                    });
                if let Some(scene) = Scene::evaluate(self.stage, ec, camera, self.assets, false) {
                    let (full, quick) = Key::preview(&scene, self.linear);
                    let key = if self.view.moving { quick } else { full };
                    let cached = CACHE.lock().lookup(full).is_some();
                    if !cached {
                        let ticket = request(scene, key, full, Some(self.view));
                        self.pending.push(Pending(ticket.state.clone()));
                    }
                }
            }
            for layer in &ec.layers {
                if layer.visible
                    && let bae_anim::LayerSource::Comp {
                        nested: Some(child),
                        ..
                    } = &layer.source
                {
                    self.visit(child, Some(&layer.path));
                }
            }
        }
    }
    let mut pass = Pass {
        stage,
        assets,
        view,
        linear: crate::input::project_working_space(stage).linearize,
        pending: Vec::new(),
    };
    pass.visit(ec, None);
    pass.pending
}

pub(crate) fn composite(
    stage: &Stage,
    ec: &EvaluatedComp,
    assets: &AssetFiles,
    rc: &mut RenderComp,
    view: Option<&View>,
    pending: &mut Vec<Pending>,
    provisional: &mut bool,
) -> Result<(), RenderError> {
    let camera = rc.view_camera();
    let Some(scene) = Scene::evaluate(stage, ec, camera, assets, view.is_none()) else {
        return Ok(());
    };
    let (mut full, quick) = Key::preview(&scene, rc.working_space.linearize);
    if view.is_none() {
        full.samples = scene.samples;
    }
    let moving = view.is_some_and(|v| v.moving);
    let key = if moving { quick } else { full };
    // Nothing from another frame, camera, material or project revision may
    // take the place of the rasterized scene. Its 2D annotations already moved.
    let cached = CACHE.lock().lookup(full);
    let frame = if let Some(frame) = cached {
        frame
    } else {
        let ticket = request(scene.clone(), key, full, view);
        if view.is_none() {
            ticket.wait().map_err(RenderError::Other)?
        } else {
            let answer = if let Some(view) = view.filter(|v| v.idle) {
                ticket.idle_wait(view)
            } else {
                ticket.answer.lock().clone()
            };
            match answer {
                Some(Ok(frame)) => frame,
                Some(Err(_)) => return Ok(()),
                None => {
                    *provisional = true;
                    pending.push(Pending(ticket.state.clone()));
                    let Some(frame) = CACHE.lock().lookup(quick) else {
                        return Ok(());
                    };
                    frame
                }
            }
        }
    };
    *provisional |= frame.key != full;
    let i = scene.layers[0];
    let path = rc.layers[i].path.clone();
    for &j in &scene.layers[1..] {
        rc.layers[j].content = LayerContent::None;
        rc.layers[j].visible = false;
    }
    let [w, h] = frame.key.size;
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
    rc.layers[i].transform = glam::DAffine2::from_scale(glam::DVec2::new(
        f64::from(ec.width) / f64::from(w),
        f64::from(ec.height) / f64::from(h),
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_ready_frame_cannot_follow_a_seek_or_a_repaint() {
        let key = Key {
            frame: 12,
            scene: 7,
            size: [1, 1],
            samples: 32,
            linear: false,
        };
        let mut queue = Queue::default();
        let a = Frame::new(key, vec![0; 8]);
        queue.save(a.clone());
        assert!(Arc::ptr_eq(&queue.lookup(key).unwrap(), &a));
        assert!(queue.lookup(Key { frame: 11, ..key }).is_none());
        assert!(queue.lookup(Key { scene: 8, ..key }).is_none());
        assert!(queue.lookup(Key { samples: 1, ..key }).is_none());
        assert!(
            queue
                .lookup(Key {
                    linear: true,
                    ..key
                })
                .is_none()
        );
        queue.save(a);
        assert_eq!(queue.bytes, 8);
    }

    #[test]
    fn two_surfaces_share_one_request_until_both_move() {
        let (edit, comp) = (Stream::default(), Stream::default());
        let job = Ticket::default();
        job.subscribe(Some(&edit.view(true, false)));
        job.subscribe(Some(&comp.view(false, true)));
        edit.invalidate();
        assert!(!job.stale());
        comp.invalidate();
        assert!(job.stale());
        job.subscribe(None);
        assert!(!job.stale());
    }
}
