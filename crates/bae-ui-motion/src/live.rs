//! Comps that stand in Premiere's timeline as movies. Each is rendered beside
//! the project (`<project> 素材/Premiere`); when it changes, half a second after
//! the last edit, the frames that are different are rendered again and a new
//! file takes the place of the old one.
//!
//! What was rendered is written down next to the movies (`placed.json`), so a
//! project that is opened again knows which of them are out of date. A file
//! that Premiere may still show stays until its panel says that it does not.

use std::hash::{DefaultHasher, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bae_app::Resources;
use bae_media::mix::AudioMix;
use bae_model::{PrimPath, Stage, Time};
use bae_motion::query;
use bae_render::export::ExportFormat;
use bae_render::{BlendMode, CompEvaluator as _, LayerContent, RenderComp, RenderLayer, Renderer};
use bae_ui::tr;
use serde::{Deserialize, Serialize};

use crate::layer_render::{LayerRenderer, bytes_of, movie_format, room_for};

/// Nobody edits for this long before anything is rendered.
const PAUSE: Duration = Duration::from_millis(500);
/// The panel asks what is new more often than this while it is there.
const GONE: Duration = Duration::from_secs(10);

/// Movies that are remembered after they are gone.
const FORMER: usize = 200;

/// One comp in Premiere, as `placed.json` has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Placed {
    /// The comp, the same through renames.
    id: i64,
    name: String,
    /// Its movie, in the same folder, and how many there were before it.
    file: String,
    number: u32,
    size: [u32; 2],
    rate: [u32; 2],
    format: String,
    /// What each frame shows.
    frames: Vec<u64>,
    /// What is heard; 0: nothing.
    #[serde(default)]
    sound: u64,
    /// The movies before this one, there or not: a project of Premiere that
    /// was closed meanwhile still has one of them.
    #[serde(default)]
    old: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Written {
    /// The BAE that rendered them: another may draw differently.
    bae: String,
    comps: Vec<Placed>,
}

/// A comp in Premiere, for the panel.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LiveComp {
    pub id: i64,
    pub name: String,
    /// The newest movie, once there is one.
    pub file: Option<PathBuf>,
    /// The ones before it.
    pub old: Vec<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub rate: [u32; 2],
    pub frames: usize,
    /// Its movie has a sound track.
    pub sound: bool,
    pub state: LiveState,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveState {
    Ready,
    /// Changed, or never rendered: it is its turn when nobody edits.
    Waiting,
    Rendering {
        done: usize,
        total: usize,
    },
    Failed(String),
}

#[derive(Default)]
struct State {
    /// The project all of this is about.
    project: Option<PathBuf>,
    written: Written,
    /// Comps to send that have no movie yet.
    new: Vec<i64>,
    failed: Vec<(i64, String)>,
    /// The stage's revision that was looked at last, and when it changed.
    seen: Option<(u64, Instant)>,
    /// The revision everything was compared with last.
    done: Option<u64>,
    asked: Option<Instant>,
    running: Option<Running>,
}

struct Running {
    /// The comp it is at.
    id: Arc<Mutex<Option<i64>>>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    /// The revision it renders.
    revision: u64,
}

/// The comps of the open project that are in Premiere.
#[derive(Clone, Default)]
pub struct LiveComps(Arc<Mutex<State>>);

/// Beside the project, where whoever works on it too has them.
fn folder_of(project: &Path) -> PathBuf {
    let name = project.file_stem().unwrap_or_default().to_string_lossy();
    project
        .with_file_name(format!("{name} 素材"))
        .join("Premiere")
}

impl LiveComps {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `comp` is to be in Premiere. Its movie comes with [`Self::work`].
    pub fn send(&self, stage: &Stage, comp: &PrimPath) -> Result<i64, String> {
        let info = query::comp_info(stage, comp);
        if info.is_none_or(|i| i.duration <= Time::ZERO) {
            return Err(tr("Open a composition first.").to_owned());
        }
        let id = stage.persistent_id(comp);
        let mut s = self.state();
        if s.project.is_none() {
            return Err(
                tr("Save the project first: the movies for Premiere go next to it.").into(),
            );
        }
        s.failed.retain(|f| f.0 != id);
        if !s.written.comps.iter().any(|p| p.id == id) && !s.new.contains(&id) {
            s.new.push(id);
        }
        s.done = None;
        // (Whoever sends something does not go on editing it.)
        s.seen = Some((stage.revision(), Instant::now() - PAUSE));
        Ok(id)
    }

    /// What is in Premiere. The panel asks this again and again: while it
    /// does, changes are rendered.
    pub fn list(&self, stage: &Stage) -> Vec<LiveComp> {
        let mut s = self.state();
        s.asked = Some(Instant::now());
        let s = &*s;
        let at = s.running.as_ref().and_then(|r| {
            let id = *r.id.lock().ok()?;
            let of = |n: &AtomicUsize| n.load(Ordering::Relaxed);
            let (done, total) = (of(&r.done), of(&r.total));
            Some((id?, LiveState::Rendering { done, total }))
        });
        let outdated = s.done != Some(stage.revision());
        let state = |id: i64, new: bool| {
            let failed = s.failed.iter().find(|f| f.0 == id);
            match (&at, failed) {
                (Some((now, state)), _) if *now == id => state.clone(),
                (_, Some((_, why))) => LiveState::Failed(why.clone()),
                _ if new || outdated => LiveState::Waiting,
                _ => LiveState::Ready,
            }
        };
        let folder = s.project.as_deref().map(folder_of).unwrap_or_default();
        let mut all: Vec<LiveComp> = Vec::new();
        for p in &s.written.comps {
            all.push(LiveComp {
                id: p.id,
                name: p.name.clone(),
                file: Some(folder.join(&p.file)),
                old: p.old.iter().map(|f| folder.join(f)).collect(),
                width: p.size[0],
                height: p.size[1],
                rate: p.rate,
                frames: p.frames.len(),
                sound: p.sound != 0,
                state: state(p.id, false),
            });
        }
        for (id, comp) in comps(stage).filter(|(id, _)| s.new.contains(id)) {
            let Some(info) = query::comp_info(stage, &comp) else {
                continue;
            };
            all.push(LiveComp {
                id,
                name: query::display_name_of(stage, &comp),
                file: None,
                old: Vec::new(),
                width: info.width,
                height: info.height,
                rate: [info.frame_rate.num, info.frame_rate.den],
                frames: count(&info),
                sound: false,
                state: state(id, true),
            });
        }
        all
    }

    /// Premiere shows these files of [`Self::list`] now and none of the
    /// others: those can go. (One that Windows does not let go of yet stays
    /// for the next time.)
    pub fn shown(&self, files: &[PathBuf]) {
        let s = self.state();
        let Some(folder) = s.project.as_deref().map(folder_of) else {
            return;
        };
        for f in s.written.comps.iter().flat_map(|p| &p.old) {
            let file = folder.join(f);
            if !files.contains(&file) {
                let _ = std::fs::remove_file(&file);
            }
        }
    }

    fn start(&self, s: &mut State, revision: u64) -> Option<(Job, Vec<i64>)> {
        let running = Running {
            id: Arc::default(),
            done: Arc::default(),
            total: Arc::default(),
            stop: Arc::default(),
            revision,
        };
        let job = Job {
            live: self.clone(),
            folder: folder_of(s.project.as_deref()?),
            id: running.id.clone(),
            done: running.done.clone(),
            total: running.total.clone(),
            stop: running.stop.clone(),
            revision,
        };
        let known = s.written.comps.iter().map(|p| p.id);
        let ids = known.chain(s.new.iter().copied()).collect();
        s.running = Some(running);
        Some((job, ids))
    }

    /// Before each frame. Starts rendering what is out of date once nobody
    /// edits, plays or exports. The time after which it wants to be called
    /// again.
    pub fn work(
        &self,
        stage: &Stage,
        resources: &Resources,
        busy: bool,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Duration> {
        let project = crate::common::project_place(resources);
        let mut s = self.state();
        if s.project != project {
            if let Some(r) = s.running.take() {
                r.stop.store(true, Ordering::Release);
            }
            *s = State {
                written: project
                    .as_deref()
                    .map(folder_of)
                    .map(read)
                    .unwrap_or_default(),
                project: project.clone(),
                asked: s.asked,
                ..State::default()
            };
        }
        let revision = stage.revision();
        let now = Instant::now();
        if s.seen.is_none_or(|(r, _)| r != revision) {
            s.seen = Some((revision, now));
        }
        if let Some(r) = &s.running {
            // What it renders is changing: it would be out of date at once.
            if r.revision != revision {
                r.stop.store(true, Ordering::Release);
            }
            return None;
        }
        let nothing = s.written.comps.is_empty() && s.new.is_empty();
        let watched = s.asked.is_some_and(|at| at.elapsed() < GONE);
        if nothing || !watched || s.done == Some(revision) {
            return None;
        }
        if busy || crate::render_queue::rendering(resources) {
            return Some(PAUSE);
        }
        let since = s.seen.map_or(PAUSE, |(_, at)| now.duration_since(at));
        if since < PAUSE {
            return Some(PAUSE - since);
        }
        let layers = match LayerRenderer::new(resources) {
            Ok(layers) => layers,
            // Still warming up.
            Err(_) => return Some(PAUSE),
        };
        let (job, ids) = self.start(&mut s, revision)?;
        drop(s);
        let read = stage.snapshot_reader();
        let work = move || {
            bae_gpu::warm_up::lower_priority();
            match read() {
                Ok(stage) => job.run(&layers, &stage, &ids),
                Err(e) => tracing::warn!("comps for Premiere: {e}"),
            }
            job.end();
            wake();
        };
        let thread = std::thread::Builder::new().name("bae-premiere".into());
        if let Err(e) = thread.spawn(work) {
            tracing::warn!("comps for Premiere: {e}");
            self.state().running = None;
        }
        None
    }
}

/// File ▸ Export ▸ Install Panel in Premiere Pro…, into the user's folder of extensions.
pub(crate) fn install_panel(cx: &bae_ui::PanelContext<'_>) {
    use bae_interop_edit::panel;
    let dirs = cx.resources.get::<bae_platform::AppDirs>();
    // (Theirs is beside BAE's settings: `%APPDATA%`, `~/Library/Application Support`.)
    let Some(data) = dirs.and_then(|d| d.config.parent()) else {
        return;
    };
    let folder = panel::extensions_in(data);
    let said = match panel::install(&folder) {
        Ok(()) => tr(INSTALLED).to_owned(),
        Err(e) => format!("{}\n{}\n{e}", tr(NOT_INSTALLED), folder.display()),
    };
    crate::dialogs::alert(cx, tr("Install Panel in Premiere Pro"), said);
}

const INSTALLED: &str = "The panel is there. Start Premiere Pro again if it is open, then choose Window > Extensions > BAE.";
const NOT_INSTALLED: &str = "The panel could not be installed:";

fn comps(stage: &Stage) -> impl Iterator<Item = (i64, PrimPath)> {
    let all = query::comps(stage).into_iter();
    all.map(|p| (stage.persistent_id(&p), p))
}

fn count(info: &query::CompInfo) -> usize {
    info.frame_rate.time_to_frame(info.duration).max(1) as usize
}

/// What `placed.json` says. It comes with projects of other people: only what
/// can be a movie of its folder is believed, for these files are read and
/// deleted.
fn read(folder: PathBuf) -> Written {
    let file = std::fs::read(folder.join("placed.json"));
    let written = file.ok().and_then(|b| serde_json::from_slice(&b).ok());
    let mut written: Written = written.unwrap_or_default();
    written.comps.retain(|p| is_movie_here(&p.file));
    for p in &mut written.comps {
        p.old.retain(|f| is_movie_here(f));
        p.number = p.number.min(MOST_MOVIES);
    }
    written
}

/// More movies of one comp than anybody makes.
const MOST_MOVIES: u32 = 1_000_000;

/// The name of a movie and nothing but a name: no folder, no drive, no stream
/// of a file on Windows.
fn is_movie_here(name: &str) -> bool {
    let plain = !name.contains(['/', '\\', ':']) && !name.chars().any(char::is_control);
    let mut parts = Path::new(name).components();
    let one = matches!(parts.next(), Some(std::path::Component::Normal(p)) if p == name);
    let movie = Path::new(name).extension().is_some_and(|e| e == "mov");
    plain && one && parts.next().is_none() && movie
}

fn write(folder: &Path, written: &Written) {
    let (file, part) = (folder.join("placed.json"), folder.join(".placed.json"));
    let text = serde_json::to_vec(written).unwrap_or_default();
    let done = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &file));
    if let Err(e) = done {
        tracing::warn!("{}: {e}", file.display());
    }
}

struct Job {
    live: LiveComps,
    folder: PathBuf,
    id: Arc<Mutex<Option<i64>>>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    revision: u64,
}

impl Job {
    fn at(&self, id: Option<i64>) {
        if let Ok(mut now) = self.id.lock() {
            *now = id;
        }
    }

    /// Whether nothing else renders for this project meanwhile.
    fn is_wanted(&self, s: &State) -> bool {
        let mine = |r: &Running| Arc::ptr_eq(&r.stop, &self.stop);
        s.running.as_ref().is_some_and(mine)
    }

    fn run(&self, layers: &LayerRenderer, stage: &Stage, ids: &[i64]) {
        let mut whole = true;
        for id in ids {
            let Some((_, comp)) = comps(stage).find(|(i, _)| i == id) else {
                // (It may come back with an undo: its movie stays as it is.)
                continue;
            };
            let before = {
                let s = self.live.state();
                let same = s.written.bae == env!("CARGO_PKG_VERSION");
                let own = s.written.comps.iter().find(|p| p.id == *id);
                own.cloned().map(|p| (p, same))
            };
            self.done.store(0, Ordering::Relaxed);
            self.total.store(0, Ordering::Relaxed);
            self.at(Some(*id));
            let made = self.comp(layers, stage, &comp, *id, before);
            self.at(None);
            let mut s = self.live.state();
            if !self.is_wanted(&s) {
                return;
            }
            s.failed.retain(|f| f.0 != *id);
            match made {
                Ok(Made::Stopped) => whole = false,
                Ok(Made::Same) => {}
                Ok(Made::New(p)) => {
                    s.new.retain(|n| n != id);
                    s.written.bae = env!("CARGO_PKG_VERSION").into();
                    match s.written.comps.iter_mut().find(|p| p.id == *id) {
                        Some(own) => *own = p,
                        None => s.written.comps.push(p),
                    }
                    write(&self.folder, &s.written);
                }
                Err(why) => {
                    tracing::warn!("{comp} for Premiere: {why}");
                    s.failed.push((*id, why));
                }
            }
            if self.stop.load(Ordering::Acquire) {
                whole = false;
                break;
            }
        }
        let mut s = self.live.state();
        if whole && self.is_wanted(&s) {
            s.done = Some(self.revision);
        }
    }

    fn end(&self) {
        let mut s = self.live.state();
        if self.is_wanted(&s) {
            s.running = None;
        }
    }

    /// The comp's movie, if it is not the one before.
    fn comp(
        &self,
        layers: &LayerRenderer,
        stage: &Stage,
        comp: &PrimPath,
        id: i64,
        before: Option<(Placed, bool)>,
    ) -> Result<Made, String> {
        let gone = || format!("{comp}: gone");
        let info = query::comp_info(stage, comp).ok_or_else(gone)?;
        let mut renderer = layers.ready()?;
        let Some((frames, opaque)) = self.look(layers, &mut renderer, stage, comp, &info)? else {
            return Ok(Made::Stopped);
        };
        let format = format_for(opaque, [info.width, info.height]);
        let (size, rate) = ([info.width, info.height], info.frame_rate);
        let mut next = Placed {
            id,
            name: query::display_name_of(stage, comp),
            file: String::new(),
            number: 1,
            size,
            rate: [rate.num, rate.den],
            format: format.name().into(),
            frames,
            sound: sound_of(stage, comp, &layers.evaluator()),
            old: Vec::new(),
        };
        // The frames of the movie there is that are different now.
        let mut base = None;
        if let Some((p, same_bae)) = before {
            next.number = p.number + 1;
            next.old = p.old.clone();
            next.old.push(p.file.clone());
            let many = next.old.len().saturating_sub(FORMER);
            next.old.drain(..many);
            let file = self.folder.join(&p.file);
            let fits = same_bae
                && file.is_file()
                && (p.size, p.rate, &p.format) == (next.size, next.rate, &next.format)
                && p.sound == next.sound
                && p.frames.len() == next.frames.len();
            if fits {
                let pairs = p.frames.iter().zip(&next.frames).enumerate();
                let changed: Vec<usize> = pairs.filter(|(_, (a, b))| a != b).map(|p| p.0).collect();
                if changed.is_empty() {
                    return Ok(Made::Same);
                }
                base = Some((file, changed));
            }
        }
        std::fs::create_dir_all(&self.folder)
            .map_err(|e| format!("{}: {e}", self.folder.display()))?;
        next.file = self.free_name(&next, format);
        let path = self.folder.join(&next.file);
        let all: Vec<i64> = (0..next.frames.len() as i64).collect();
        room_for(&self.folder, bytes_of(format, size, all.len()))?;
        // (Some frames for a movie there is have none: the movie's own stays in it.)
        let mut render = |frames: &[i64], sound: bool, path: &Path| {
            self.done.store(0, Ordering::Relaxed);
            self.total.store(frames.len(), Ordering::Relaxed);
            let mut one = || {
                self.done.fetch_add(1, Ordering::Relaxed);
            };
            let stop = &self.stop;
            layers.frames(
                &mut renderer,
                stage,
                comp,
                frames,
                format,
                sound,
                path,
                stop,
                &mut one,
            )
        };
        // (Copying the rest takes a while too: not for a few.)
        if let Some((file, changed)) = base.filter(|(_, c)| c.len() * 4 < all.len() * 3) {
            let part = self.folder.join(format!(".{} frames.mov", next.number));
            let frames: Vec<i64> = changed.iter().map(|f| *f as i64).collect();
            let rendered = render(&frames, false, &part)?;
            let whole = self.folder.join(format!(".{} whole.mov", next.number));
            let spliced = rendered
                && bae_media::splice(&file, &part, &changed, &whole)
                    .inspect_err(|e| tracing::warn!("{}: {e}", file.display()))
                    .unwrap_or(false);
            let _ = std::fs::remove_file(&part);
            if !rendered {
                return Ok(Made::Stopped);
            }
            if spliced {
                std::fs::rename(&whole, &path).map_err(|e| format!("{}: {e}", path.display()))?;
                return Ok(Made::New(next));
            }
        }
        Ok(if render(&all, true, &path)? {
            Made::New(next)
        } else {
            Made::Stopped
        })
    }

    /// What each frame of `comp` shows, and whether nothing of it is
    /// transparent. `None`: stopped.
    fn look(
        &self,
        layers: &LayerRenderer,
        renderer: &mut Renderer,
        stage: &Stage,
        comp: &PrimPath,
        info: &query::CompInfo,
    ) -> Result<Option<(Vec<u64>, bool)>, String> {
        let request = LayerRenderer::request(stage);
        let mut evaluator = layers.evaluator();
        let (mut frames, mut opaque) = (Vec::with_capacity(count(info)), true);
        for f in 0..count(info) as i64 {
            if self.stop.load(Ordering::Acquire) {
                return Ok(None);
            }
            let time = info.frame_rate.frame_to_time(f);
            let rc = evaluator
                .evaluate(stage, comp, time)
                .map_err(|e| e.to_string())?;
            let key = renderer.content_key(&rc, &request, None);
            let key = key.map_err(|e| e.to_string())?;
            frames.push(key.unwrap_or_else(|| everything(&rc)));
            opaque = opaque && is_opaque(&rc, stage);
        }
        Ok(Some((frames, opaque)))
    }

    /// `Title 3.mov`; a number no file there has.
    fn free_name(&self, p: &Placed, format: ExportFormat) -> String {
        let clean = |c: char| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        };
        let name: String = p.name.chars().map(clean).take(60).collect();
        let named = |n: u32| format!("{} {n}.{}", name.trim(), format.extension());
        let free = (p.number..)
            .map(named)
            .find(|f| !self.folder.join(f).exists());
        free.expect("numbers do not end")
    }
}

enum Made {
    New(Placed),
    /// Nothing about it is different.
    Same,
    Stopped,
}

/// What is heard in a comp; 0: nothing.
fn sound_of(stage: &Stage, comp: &PrimPath, evaluator: &bae_render::AnimEvaluator) -> u64 {
    let place = |a: &bae_model::PrimView<'_>| evaluator.footage_file(a);
    let mix = AudioMix::with_solo(stage, comp, &place, evaluator.solo_counts());
    match mix.is_empty() {
        true => 0,
        false => mix.content().max(1),
    }
}

/// The smallest format that has all of the picture.
fn format_for(opaque: bool, size: [u32; 2]) -> ExportFormat {
    let with_alpha = movie_format();
    if !opaque {
        return with_alpha;
    }
    // (Windows' encoders take nothing very small, some graphics cards' not even
    // 128 pixels.)
    let even = size.iter().all(|s| s % 2 == 0 && (256..=4096).contains(s));
    [
        (ExportFormat::ProRes422, true),
        (ExportFormat::QuickTimeH264, even),
    ]
    .into_iter()
    .find(|(f, fits)| *fits && crate::render_queue::format_available(*f))
    .map_or(with_alpha, |f| f.0)
}

/// A key of all that is said about a frame, for one with 3D in it, whose
/// pixels the renderer has no key for.
fn everything(rc: &RenderComp) -> u64 {
    struct Hashed(DefaultHasher);
    impl std::fmt::Write for Hashed {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.write(s.as_bytes());
            Ok(())
        }
    }
    let mut out = Hashed(DefaultHasher::new());
    // (It names its frame's time, which two frames alike do not share: then
    // both are rendered.)
    let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{rc:?}"));
    out.0.finish()
}

/// Whether a layer of `rc` hides all that could be seen through it. (Only
/// where that is certain: else the movie has an alpha channel for nothing.)
fn is_opaque(rc: &RenderComp, stage: &Stage) -> bool {
    let covers = |l: &RenderLayer| {
        let plain = l.visible
            && l.active
            && !l.adjustment
            && l.blend_mode == BlendMode::Normal
            && l.opacity >= 1.0
            && l.track_matte.is_none()
            && !l.preserve_transparency
            && l.masks.is_empty()
            && l.effects.is_empty()
            && l.effect_masks.is_empty()
            && l.layer_styles.is_none()
            && l.matrix_3d.is_none()
            && l.motion_samples.is_empty();
        if !plain {
            return false;
        }
        let size = match &l.content {
            LayerContent::Solid {
                color,
                width,
                height,
            } => (color[3] >= 1.0).then_some([*width, *height]),
            LayerContent::Comp(inner) => {
                is_opaque(inner, stage).then_some([inner.width, inner.height])
            }
            LayerContent::Footage(f) => {
                let alpha = stage.prim(&f.asset);
                let alpha = alpha.and_then(|v| v.value("alpha_mode")?.as_str().map(str::to_owned));
                f.size
                    .filter(|_| f.file.is_some() && alpha.as_deref() == Some("ignore"))
            }
            _ => None,
        };
        let Some([w, h]) = size.map(|s| s.map(f64::from)) else {
            return false;
        };
        // All corners of the comp are on it.
        let back = l.transform.inverse();
        let (x, y, at) = (back.matrix2.x_axis, back.matrix2.y_axis, back.translation);
        let (cw, ch) = (f64::from(rc.width), f64::from(rc.height));
        [[0.0, 0.0], [cw, 0.0], [0.0, ch], [cw, ch]]
            .iter()
            .all(|c| {
                let u = x.x * c[0] + y.x * c[1] + at.x;
                let v = x.y * c[0] + y.y * c[1] + at.y;
                (-1e-6..=w + 1e-6).contains(&u) && (-1e-6..=h + 1e-6).contains(&v)
            })
    };
    rc.layers.iter().any(covers)
}

/// English strings (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Save the project first: the movies for Premiere go next to it.",
    "Install Panel in Premiere Pro",
    INSTALLED,
    NOT_INSTALLED,
];

pub(crate) const ZH: &[(&str, &str)] = &[
    (
        "Save the project first: the movies for Premiere go next to it.",
        "先保存工程：给 Premiere 的视频放在工程旁边。",
    ),
    (
        "Install Panel in Premiere Pro...",
        "把面板装进 Premiere Pro...",
    ),
    ("Install Panel in Premiere Pro", "把面板装进 Premiere Pro"),
    (
        INSTALLED,
        "面板装好了。Premiere Pro 开着的话重新打开它，再点“窗口 > 扩展 > BAE”。",
    ),
    (NOT_INSTALLED, "面板没有装上："),
];

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, FrameRate, Op, Project, Value};

    struct Scene {
        live: LiveComps,
        layers: LayerRenderer,
        stage: Stage,
        comp: PrimPath,
        folder: PathBuf,
        _dir: tempfile::TempDir,
    }

    impl Scene {
        /// Renders what is out of date; how many frames that were.
        fn render(&self) -> usize {
            let (job, ids) = {
                let mut s = self.live.state();
                self.live.start(&mut s, self.stage.revision()).unwrap()
            };
            job.run(&self.layers, &self.stage, &ids);
            job.end();
            job.done.load(Ordering::Relaxed)
        }

        fn one(&self) -> LiveComp {
            let mut all = self.live.list(&self.stage);
            assert_eq!(all.len(), 1);
            all.remove(0)
        }

        /// Changes the solid that `layer` shows.
        fn set(&mut self, layer: &str, attr: &str, value: Value) {
            let layer = self.comp.child("layers").unwrap().child(layer).unwrap();
            let view = self.stage.prim(&layer).unwrap();
            let Some(Value::PrimRef(path)) = view.value("source").cloned() else {
                panic!("no source");
            };
            let op = Op::SetValue {
                path,
                attr: attr.into(),
                value: Some(value),
            };
            let author = AuthorId::system();
            self.stage
                .transact(&author, "edit", |tx| tx.apply(op))
                .unwrap();
        }

        /// The left pixel's color of every frame.
        fn colors(&self) -> Vec<[u8; 3]> {
            let file = self.one().file.unwrap();
            let out = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(file)
                .args(["-vf", "crop=2:2:4:16,scale=1:1", "-pix_fmt", "rgb24"])
                .args(["-f", "rawvideo", "-"])
                .output();
            let out = out.map(|o| o.stdout).unwrap_or_default();
            out.as_chunks::<3>().0.to_vec()
        }
    }

    /// Ten frames: a red solid to the left all the time and a green one in
    /// front of it from frame 6 on; the right half is empty.
    fn scene() -> Option<Scene> {
        let gpu = bae_gpu::testing::shared_context()?;
        let mut b = bae_render::fixture::SceneBuilder::new();
        let project = b.prim("/project", "Project").unwrap();
        b.set(&project, "bit_depth", Value::Enum("8".into()))
            .unwrap();
        let rate = FrameRate::FPS_25;
        let comp = b
            .comp("main", 64, 32, rate, rate.frame_to_time(10))
            .unwrap();
        let mut solid = |id: &str, color: [f64; 4]| {
            b.solid_layer(&comp, id, color, [32, 32], [0.0, 0.0])
                .unwrap()
        };
        let green = solid("green", [0.0, 1.0, 0.0, 1.0]);
        solid("red", [1.0, 0.0, 0.0, 1.0]);
        b.set(&green, "in_point", Value::Time(rate.frame_to_time(6)))
            .unwrap();
        let stage = Project::from_stage(b.into_stage()).stage;
        let dir = tempfile::tempdir().unwrap();
        let live = LiveComps::default();
        let file = dir.path().join("Film.bae");
        live.state().project = Some(file.clone());
        live.send(&stage, &comp).unwrap();
        Some(Scene {
            live,
            layers: LayerRenderer::of(Arc::new(Mutex::new(Renderer::new(gpu)))),
            stage,
            comp,
            folder: folder_of(&file),
            _dir: dir,
        })
    }

    #[test]
    fn only_what_changed_is_rendered_again() {
        let Some(mut s) = scene() else { return };
        assert_eq!(s.one().state, LiveState::Waiting);
        assert_eq!(s.render(), 10);
        let first = s.one();
        assert_eq!((first.state.clone(), first.frames), (LiveState::Ready, 10));
        let first = first.file.unwrap();
        assert_eq!(first, s.folder.join("main 1.mov"));
        // Nothing is different: nothing is rendered.
        s.live.state().done = None;
        assert_eq!(s.render(), 0);
        assert_eq!(s.one().file.as_ref(), Some(&first));
        // The green one becomes blue: the four frames it is there.
        s.set("green", "solid_color", Value::Color([0.0, 0.0, 1.0, 1.0]));
        assert_eq!(s.one().state, LiveState::Waiting);
        assert_eq!(s.render(), 4);
        let now = s.one();
        assert_eq!(now.file.as_deref(), Some(&*s.folder.join("main 2.mov")));
        assert_eq!(now.old, std::slice::from_ref(&first));
        let colors = s.colors();
        if !colors.is_empty() {
            let is = |c: &[u8; 3], i: usize| c[i] > 180 && c[(i + 1) % 3] < 90;
            assert_eq!(colors.len(), 10);
            assert!(colors[..6].iter().all(|c| is(c, 0)), "{colors:?}");
            assert!(colors[6..].iter().all(|c| is(c, 2)), "{colors:?}");
        }
        // The old one goes when Premiere does not show it any more.
        s.live.shown(std::slice::from_ref(&first));
        assert!(first.exists());
        s.live.shown(&[]);
        assert!(!first.exists());
        assert_eq!(s.one().old, [first]);
        let mut left: Vec<_> = std::fs::read_dir(&s.folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["main 2.mov", "placed.json"]);
        // Another BAE that opens the project knows what is there.
        let again = LiveComps::default();
        {
            let mut a = again.state();
            a.project = s.live.state().project.clone();
            a.written = read(s.folder.clone());
        }
        s.live = again;
        assert_eq!(s.render(), 0);
        assert_eq!(s.one().file, now.file);
    }

    /// A comp that is covered has a movie without an alpha channel, which is
    /// much smaller.
    #[test]
    fn a_covered_comp_needs_no_alpha() {
        let Some(mut s) = scene() else { return };
        s.render();
        assert_eq!(
            s.live.state().written.comps[0].format,
            movie_format().name()
        );
        s.set("red", "width", Value::Int(128));
        assert_eq!(s.render(), 10);
        let opaque = format_for(true, [64, 32]);
        assert_eq!(s.live.state().written.comps[0].format, opaque.name());
    }

    /// A project somebody sent, with names in `placed.json` that lead out of
    /// its folder: nothing there is read or deleted.
    #[test]
    fn names_that_lead_elsewhere_are_not_believed() {
        for good in ["Title 3.mov", "片头 1.mov", "a..b.mov", "..mov.mov"] {
            assert!(is_movie_here(good), "{good}");
        }
        let elsewhere = [
            "../film.mov",
            "..",
            ".",
            "",
            "/film.mov",
            "a/film.mov",
            r"..\film.mov",
            r"C:\film.mov",
            "C:film.mov",
            r"\\server\share\film.mov",
            "film.mov:stream.mov",
            "film.mov/",
            "film.mov\n",
            "placed.json",
            ".mov",
        ];
        for bad in elsewhere {
            assert!(!is_movie_here(bad), "{bad}");
        }
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Film.bae");
        let folder = folder_of(&project);
        std::fs::create_dir_all(&folder).unwrap();
        let (outside, own) = (dir.path().join("film.mov"), folder.join("Title 1.mov"));
        for f in [&outside, &own] {
            std::fs::write(f, "movie").unwrap();
        }
        let comp = |id: i64, file: &str, old: Vec<String>| {
            serde_json::json!({"id": id, "name": "Title", "file": file, "number": u32::MAX,
                "size": [64, 32], "rate": [25, 1], "format": "prores4444", "frames": [1], "old": old})
        };
        let up = "../../film.mov".to_owned();
        let old = vec![
            up.clone(),
            outside.display().to_string(),
            "Title 1.mov".into(),
        ];
        let comps = [comp(1, "Title 2.mov", old), comp(2, &up, Vec::new())];
        let text = serde_json::json!({"bae": "0.3.0", "comps": comps}).to_string();
        std::fs::write(folder.join("placed.json"), text).unwrap();
        let live = LiveComps::default();
        {
            let mut s = live.state();
            s.written = read(folder.clone());
            s.project = Some(project);
            assert_eq!(s.written.comps.len(), 1);
            assert_eq!(s.written.comps[0].old, ["Title 1.mov"]);
        }
        live.shown(&[]);
        assert!(outside.exists() && !own.exists());
    }

    #[test]
    fn a_project_that_is_not_saved_says_so() {
        let mut b = bae_render::fixture::SceneBuilder::new();
        let comp = b
            .comp("main", 64, 32, FrameRate::FPS_25, Time::ONE_SECOND)
            .unwrap();
        let stage = Project::from_stage(b.into_stage()).stage;
        let said = LiveComps::default().send(&stage, &comp).unwrap_err();
        assert!(said.contains("Save the project first"), "{said}");
    }
}
