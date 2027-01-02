//! The pictures of a monitor, drawn on a thread of its own: the one at the playhead, and
//! while it plays the next few ahead of time. One that would come too late is left out.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bae_anim::AttrOverride;
use bae_app::Registry;
use bae_gpu::viewport::{ViewportTextureId, ViewportTextureRegistry};
use bae_gpu::{GpuContext, wgpu};
use bae_model::{PrimPath, Stage, StageSnapshot, Time};
use bae_render::eval::EvaluatorFrames;
use bae_render::footage::{Reading, with_reading};
use bae_render::{
    AnimEvaluator, AssetFiles, CompEvaluator, Effect, OutputAlpha, OutputTarget, RenderError,
    RenderPurpose, RenderRequest, Renderer, RendererConfig, Resolution, SourceProvider,
};

/// How many pictures wait to be shown.
const AHEAD: usize = 4;
/// How long to wait for something that is still warming up, and how often.
const RETRY: Duration = Duration::from_millis(12);
const TRIES: usize = 400;
/// What the pictures of a monitor may take of the memory.
const KEPT: u64 = 256 << 20;

/// What draws layers and effects: the modules put it there.
#[derive(Clone)]
pub(crate) struct Kit {
    pub sources: Arc<Registry<dyn SourceProvider>>,
    pub effects: Arc<Registry<dyn Effect>>,
}

/// A project as it was, and what of it is looked at.
struct Scene {
    snapshot: StageSnapshot,
    revision: u64,
    project: Option<PathBuf>,
    path: PrimPath,
    /// Every how many pixels.
    step: u32,
    /// Values that are dragged and not written yet.
    held: Vec<AttrOverride>,
}

/// What a monitor asks for.
pub(crate) struct Wanted<'a> {
    pub stage: &'a Stage,
    pub project: Option<PathBuf>,
    pub path: &'a PrimPath,
    pub step: u32,
    pub held: Vec<AttrOverride>,
    pub at: Time,
    pub frame: Time,
    /// How fast it plays; 0: not at all.
    pub speed: f64,
    pub end: Time,
}

struct Drawn {
    scene: Arc<Scene>,
    time: Time,
    target: OutputTarget,
}

#[derive(Default)]
struct State {
    scene: Option<Arc<Scene>>,
    at: Time,
    frame: Time,
    speed: f64,
    end: Time,
    /// Counts what was asked for that is not simply the next picture.
    turn: u64,
    finished: Option<u64>,
    ready: VecDeque<Drawn>,
    spare: Vec<OutputTarget>,
    repaint: Option<egui::Context>,
    quit: bool,
    cycles_missing: bool,
    cycles_active: bool,
    idle_after: Option<Instant>,
    visible: Option<Instant>,
    next_idle: Option<Time>,
    /// Pictures that were left out since it plays.
    late: u32,
}

struct Shared {
    cycles: bae_render::cycles::Stream,
    idle: bae_render::cycles::Stream,
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) struct Screen {
    shared: Arc<Shared>,
    registry: Arc<ViewportTextureRegistry>,
    id: ViewportTextureId,
    shown: Option<Drawn>,
}

impl Screen {
    pub fn new(gpu: Arc<GpuContext>, registry: Arc<ViewportTextureRegistry>, kit: Kit) -> Self {
        let shared = Arc::new(Shared {
            cycles: Default::default(),
            idle: Default::default(),
            state: Mutex::default(),
            wake: Condvar::new(),
        });
        let worker = shared.clone();
        let started = std::thread::Builder::new()
            .name("bae-edit-monitor".into())
            .spawn(move || Painter::new(gpu, kit).run(&worker));
        if let Err(error) = started {
            tracing::error!("the monitor stays dark: {error}");
        }
        let id = registry.create("edit.monitor");
        Screen {
            shared,
            registry,
            id,
            shown: None,
        }
    }

    /// Says what is to be seen now; nothing is done where that is on the way already.
    pub fn want(&self, w: &Wanted<'_>, repaint: &egui::Context) {
        let active = repaint.input(|i| !i.raw.events.is_empty() || i.pointer.any_down());
        let now = Instant::now();
        let mut state = self.shared.lock();
        state.visible = Some(now);
        let known = state.scene.as_ref().is_some_and(|s| {
            s.revision == w.stage.revision()
                && s.path == *w.path
                && s.step == w.step
                && s.held == w.held
                && s.project == w.project
        });
        if !known {
            state.scene = Some(Arc::new(Scene {
                snapshot: StageSnapshot::take(w.stage),
                revision: w.stage.revision(),
                project: w.project.clone(),
                path: w.path.clone(),
                step: w.step,
                held: w.held.clone(),
            }));
        }
        let still = w.speed == 0.0;
        let jump = !still && (state.at.0 - w.at.0).abs() > w.frame.0.abs() * 4;
        let changed = !known || state.speed != w.speed || jump || (still && state.at != w.at);
        if active || changed {
            self.shared.idle.invalidate();
            state.idle_after = Some(now + Duration::from_millis(650));
            state.next_idle = None;
        }
        if changed {
            state.cycles_missing = false;
            state.cycles_active = false;
            self.shared.cycles.invalidate();
            while let Some(old) = state.ready.pop_front() {
                state.spare.push(old.target);
            }
            state.turn += 1;
            if state.speed != w.speed {
                state.late = 0;
            }
        }
        (state.at, state.frame, state.speed, state.end) = (w.at, w.frame, w.speed, w.end);
        state.repaint = Some(repaint.clone());
        drop(state);
        self.shared.wake.notify_one();
    }

    /// The picture for now: of those that are ready the last one that is not of later.
    pub fn picture(&mut self) -> Option<egui::TextureId> {
        let mut state = self.shared.lock();
        let (at, speed) = (state.at, state.speed);
        let path = state.scene.as_ref().map(|s| s.path.clone());
        let due = |d: &Drawn| match speed {
            s if s > 0.0 => d.time <= at,
            s if s < 0.0 => d.time >= at,
            _ => true,
        };
        let mut new = None;
        while state.ready.front().is_some_and(due) {
            if let Some(old) = std::mem::replace(&mut new, state.ready.pop_front()) {
                state.spare.push(old.target);
            }
        }
        if let Some(new) = new {
            let (target, size) = (&new.target, new.target.size());
            let format = target.view().texture().format();
            let filter = wgpu::FilterMode::Linear;
            let view = target.view().clone();
            if let Err(error) = self
                .registry
                .publish_view(self.id, view, size, format, filter)
            {
                tracing::error!("a picture of the monitor: {error}");
            }
            if let Some(old) = self.shown.replace(new) {
                state.spare.push(old.target);
            }
        }
        drop(state);
        self.shared.wake.notify_one();
        // (Another sequence's is not this one's.)
        let own = |d: &Drawn| Some(&d.scene.path) == path.as_ref();
        if !self.shown.as_ref().is_some_and(own) {
            return None;
        }
        let handle = self.registry.display_handle(self.id)?;
        Some(egui::TextureId::User(handle))
    }

    pub(super) fn cycles_missing(&self) -> bool {
        let state = self.shared.lock();
        state.cycles_missing || (state.cycles_active && bae_render::cycles::notice().is_some())
    }

    pub(super) fn program_texture(&self) -> Option<wgpu::Texture> {
        Some(self.shown.as_ref()?.target.view().texture().clone())
    }
    /// Pictures left out since it plays.
    pub fn late(&self) -> u32 {
        self.shared.lock().late
    }
}

/// The grade strip samples the actual sequence at each shot's midpoint.
/// One low-resolution worker serves the visible shots, never one per clip.
#[derive(Default)]
pub(crate) struct Posters {
    screen: Option<Screen>,
    current: Option<(PrimPath, u64)>,
    pending: Option<Time>,
    pictures: VecDeque<(Time, Option<Poster>)>,
}

struct Poster {
    registry: Arc<ViewportTextureRegistry>,
    id: ViewportTextureId,
    // Pin the render target until the display slot is retired.
    _target: OutputTarget,
}

impl Drop for Poster {
    fn drop(&mut self) {
        self.registry.remove(self.id);
    }
}

impl Posters {
    pub fn at(
        &mut self,
        ctx: &egui::Context,
        cx: &bae_ui::PanelContext<'_>,
        timeline: &bae_edit::Timeline,
        at: Time,
    ) -> Option<egui::TextureId> {
        let seq = &timeline.sequence;
        let version = (seq.path.clone(), cx.stage.revision());
        if self.current.as_ref() != Some(&version) {
            self.pictures.clear();
            self.pending = None;
            self.current = Some(version);
        }
        if self.screen.is_none() {
            self.screen = super::open(cx.resources, cx.resources.get::<Kit>()?);
        }
        let screen = self.screen.as_ref()?;
        if let Some(time) = self.pending {
            let mut state = screen.shared.lock();
            if state.finished == Some(state.turn) {
                let ready = state.ready.drain(..).find(|d| {
                    d.time == time
                        && d.scene.revision == cx.stage.revision()
                        && d.scene.path == seq.path
                });
                drop(state);
                let poster = ready.and_then(|frame| {
                    let registry = screen.registry.clone();
                    let id = registry.create("grade.clip");
                    let target = frame.target;
                    let view = target.view().clone();
                    let format = view.texture().format();
                    if registry
                        .publish_view(id, view, target.size(), format, wgpu::FilterMode::Linear)
                        .is_err()
                    {
                        registry.remove(id);
                        return None;
                    }
                    Some(Poster {
                        registry,
                        id,
                        _target: target,
                    })
                });
                self.pictures.push_back((time, poster));
                if self.pictures.len() > 48 {
                    self.pictures.pop_front();
                }
                self.pending = None;
                ctx.request_repaint();
            }
        }
        if let Some((_, cached)) = self.pictures.iter().find(|(t, _)| *t == at) {
            let poster = cached.as_ref()?;
            return poster
                .registry
                .display_handle(poster.id)
                .map(egui::TextureId::User);
        }
        if self.pending.is_none() {
            screen.want(
                &Wanted {
                    stage: cx.stage,
                    project: cx
                        .resources
                        .get::<bae_ui::files::ProjectFile>()
                        .and_then(|p| p.get()),
                    path: &seq.path,
                    step: seq.size[0].div_ceil(180).max(1),
                    held: Vec::new(),
                    at,
                    frame: seq.frame_rate.frame_duration(),
                    speed: 0.,
                    end: timeline.duration(),
                },
                ctx,
            );
            self.pending = Some(at);
        }
        None
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.shared.cycles.invalidate();
        self.shared.idle.invalidate();
        self.shared.lock().quit = true;
        self.shared.wake.notify_all();
        self.registry.remove(self.id);
    }
}

impl std::fmt::Debug for Screen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Screen").finish_non_exhaustive()
    }
}

/// The thread's side.
struct Painter {
    renderer: Renderer,
    anim: AnimEvaluator,
    kit: Kit,
    /// The project the pictures come from, at the version of that scene.
    stage: Option<(Arc<Scene>, Stage)>,
    /// The turn and the time of the last picture.
    last: Option<(u64, Time)>,
}

impl Painter {
    fn new(gpu: Arc<GpuContext>, kit: Kit) -> Self {
        let config = RendererConfig {
            frame_cache_bytes: KEPT,
            pool_idle_bytes: 128 << 20,
            layer_cache: true,
            batch: false,
        };
        let mut renderer = Renderer::with_config(gpu, config);
        renderer.yield_to_ui(true);
        Painter {
            renderer,
            anim: AnimEvaluator::new(None).with_purpose(RenderPurpose::Preview),
            kit,
            stage: None,
            last: None,
        }
    }

    fn run(mut self, shared: &Shared) {
        let mut state = shared.lock();
        let mut warming: Vec<bae_render::cycles::Pending> = Vec::new();
        loop {
            if state.quit {
                return;
            }
            let Some((scene, time)) = self.next(&mut state) else {
                if state.speed == 0.0
                    && !self.anim.cycles_pending().is_empty()
                    && self
                        .anim
                        .cycles_pending()
                        .iter()
                        .any(|t| t.ready() || !t.finished())
                {
                    if self
                        .anim
                        .cycles_pending()
                        .iter()
                        .any(bae_render::cycles::Pending::ready)
                    {
                        self.last = None;
                        continue;
                    }
                    state = shared
                        .wake
                        .wait_timeout(state, std::time::Duration::from_millis(40))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                    continue;
                }
                // The program monitor also serves grading. Posters do not
                // renew the visibility lease, nor should hidden monitors.
                if state.speed == 0.
                    && self.anim.cycles_active()
                    && state.frame.0 > 0
                    && state
                        .visible
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(1500))
                    && let Some(scene) = state.scene.clone()
                    && scene.step <= 4
                    && scene.held.is_empty()
                    && let Some((_, stage)) = &self.stage
                {
                    if state.next_idle.is_none() {
                        warming.clear();
                    }
                    let next = state.next_idle.unwrap_or(state.at + state.frame);
                    if next < state.end {
                        let delay = state
                            .idle_after
                            .map(|t| t.saturating_duration_since(Instant::now()))
                            .unwrap_or_default();
                        if !delay.is_zero() || warming.iter().any(|t| !t.finished()) {
                            state = shared
                                .wake
                                .wait_timeout(state, delay.max(Duration::from_millis(40)))
                                .unwrap_or_else(PoisonError::into_inner)
                                .0;
                            continue;
                        }
                        let view = shared.idle.view(false, true);
                        state.next_idle = Some(next + state.frame);
                        if let Some(ctx) = &state.repaint {
                            ctx.request_repaint_after(Duration::from_millis(500));
                        }
                        drop(state);
                        warming = self.anim.prefetch_cycles(stage, &scene.path, next, view);
                        state = shared.lock();
                        continue;
                    }
                }
                let waited = shared.wake.wait(state);
                state = waited.unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let (turn, plays) = (state.turn, state.speed != 0.0);
            self.anim.follow_cycles(shared.cycles.view(plays, false));
            let ahead = Time(
                time.0
                    + state.frame.0
                        * AHEAD as i64
                        * (state.speed.abs().round().max(1.) * state.speed.signum()) as i64,
            );
            let speculate = (plays && ahead >= Time::ZERO && ahead < state.end)
                .then(|| (ahead, shared.cycles.view(true, false)));
            let spare = state.spare.pop();
            drop(state);
            let drawn = self.follow(&scene).and_then(|()| {
                let mut spare = spare;
                for _ in 0..TRIES {
                    let (done, target) = self
                        .draw(&scene, time, plays, spare.take())
                        .map_err(|e| e.to_string())?;
                    if done {
                        return Ok(Some(target));
                    }
                    spare = Some(target);
                    let state = shared.lock();
                    if state.quit || state.turn != turn {
                        break;
                    }
                    drop(state);
                    std::thread::sleep(RETRY);
                }
                Ok(None)
            });
            if self.anim.cycles_active()
                && let Some((next, view)) = speculate
                && let Some((_, stage)) = &self.stage
            {
                self.anim.prefetch_cycles(stage, &scene.path, next, view);
            }
            self.last = Some((turn, time));
            state = shared.lock();
            state.finished = Some(turn);
            if state.turn == turn {
                state.cycles_missing = self.anim.cycles_missing();
                state.cycles_active = self.anim.cycles_active();
            }
            match drawn {
                Ok(Some(target)) => {
                    let drawn = Drawn {
                        scene,
                        time,
                        target,
                    };
                    // (It plays on from elsewhere: what was drawn for that is of no use.)
                    if state.turn == turn {
                        state.ready.push_back(drawn);
                    } else {
                        state.spare.push(drawn.target);
                    }
                }
                Ok(None) => {}
                Err(error) => tracing::warn!("no picture at {time:?}: {error}"),
            }
            if let Some(ctx) = &state.repaint {
                ctx.request_repaint();
            }
        }
    }

    /// Which picture is wanted next.
    fn next(&self, state: &mut State) -> Option<(Arc<Scene>, Time)> {
        let scene = state.scene.clone()?;
        let last = self.last.filter(|(turn, _)| *turn == state.turn);
        if state.speed == 0.0 {
            return last.is_none().then_some((scene, state.at));
        }
        if last.is_none() {
            // Begun again: what was ready is of before.
            let old: Vec<_> = state.ready.drain(..).map(|d| d.target).collect();
            state.spare.extend(old);
        }
        if state.ready.len() >= AHEAD {
            return None;
        }
        // Faster than once: every second, every fourth picture.
        let stride = state.speed.abs().max(1.0).round() * state.speed.signum();
        let step = Time(state.frame.0 * stride as i64);
        let Some((_, before)) = last else {
            return Some((scene, state.at));
        };
        let mut time = before + step;
        let behind = |t: Time| match state.speed > 0.0 {
            true => t < state.at,
            false => t > state.at,
        };
        while behind(time) {
            time += step;
            state.late += 1;
        }
        (time >= Time::ZERO && time < state.end).then_some((scene, time))
    }

    /// Brings the project here to the version of `scene`.
    fn follow(&mut self, scene: &Arc<Scene>) -> Result<(), String> {
        let there = self.stage.as_ref();
        if there.is_some_and(|(s, _)| Arc::ptr_eq(s, scene)) {
            return Ok(());
        }
        let moved = there.is_none_or(|(s, _)| s.project != scene.project);
        if moved {
            let files = AssetFiles::open(scene.project.as_deref());
            self.anim.set_assets(files);
        }
        let old = self.stage.take();
        let updated = old.and_then(|(old, mut stage)| {
            let events = scene.snapshot.update(&old.snapshot, &mut stage).ok()??;
            Some((stage, events))
        });
        let stage = match updated {
            Some((stage, events)) if !moved => {
                for event in &events {
                    self.anim.invalidate(event);
                    self.renderer.invalidate(event);
                }
                stage
            }
            _ => {
                self.anim.clear_compiled();
                scene.snapshot.restore()?
            }
        };
        for entry in self.kit.sources.snapshot().iter() {
            self.renderer.providers_mut().register(entry.item().clone());
        }
        self.renderer.sync_effects(&self.kit.effects);
        self.stage = Some((scene.clone(), stage));
        Ok(())
    }

    /// `false`: something in it is not there yet, and the target has nothing new.
    fn draw(
        &mut self,
        scene: &Scene,
        time: Time,
        plays: bool,
        spare: Option<OutputTarget>,
    ) -> Result<(bool, OutputTarget), RenderError> {
        let Some((_, stage)) = &self.stage else {
            return Err(RenderError::Other("no project".into()));
        };
        let request = RenderRequest {
            resolution: match scene.step {
                0 | 1 => Resolution::Full,
                2 => Resolution::Half,
                4 => Resolution::Quarter,
                n => Resolution::Custom(n),
            },
            purpose: RenderPurpose::Preview,
            ..RenderRequest::full()
        };
        let reading = Reading {
            decoded_only: false,
            plays,
        };
        self.renderer.set_continuous_preview(plays);
        self.anim.set_overrides(scene.held.clone());
        with_reading(reading, || {
            let comp = self.anim.evaluate(stage, &scene.path, time)?;
            let mut frames = EvaluatorFrames {
                stage,
                evaluator: &mut self.anim,
            };
            let (frame, target) = self.renderer.render_frame_output(
                &comp,
                &request,
                Some(&mut frames),
                OutputAlpha::Premultiplied,
                spare,
            )?;
            Ok((!frame.incomplete, target))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_app::AppBuilder;
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;

    fn s(seconds: f64) -> Time {
        Time::from_seconds(seconds)
    }

    /// A second of red in a sequence of 25 frames a second.
    fn project() -> (Stage, PrimPath, CommandRegistry, AuthorId) {
        let mut commands = CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        let author = AuthorId::new("user:test").unwrap();
        let mut stage = Stage::new();
        let mut run = |id: &str, params| {
            let done = commands.execute(&mut stage, &author, id, params);
            done.unwrap_or_else(|e| panic!("{id}: {e}")).output
        };
        run("prim.create", json!({"path": "/red", "prim_type": "Asset"}));
        for (attr, kind, value) in [
            ("kind", "enum", json!("solid")),
            ("solid_color", "color", json!([1.0, 0.0, 0.0, 1.0])),
            ("width", "int", json!(64)),
            ("height", "int", json!(36)),
        ] {
            let value = json!({"type": kind, "value": value});
            run(
                "attr.set",
                json!({"path": "/red", "attr": attr, "value": value}),
            );
        }
        let made = run(
            "sequence.create",
            json!({"name": "Cut", "width": 64, "height": 36, "frame_rate": {"num": 25, "den": 1}}),
        );
        let video = &made["video_tracks"][0];
        run(
            "clip.place",
            json!({"source": "/red", "at": 0, "source_in": 0, "source_out": s(1.0), "video": video}),
        );
        let path = PrimPath::new(made["sequence"].as_str().unwrap()).unwrap();
        (stage, path, commands, author)
    }

    /// The picture asked for comes, that of a new version of the project too; while it plays
    /// they come in their order and never too early.
    #[test]
    fn pictures_come() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut app = AppBuilder::new();
        let kit = Kit {
            sources: app.registry::<dyn SourceProvider>(),
            effects: app.registry::<dyn Effect>(),
        };
        let registry = Arc::new(ViewportTextureRegistry::new());
        let mut screen = Screen::new(gpu, registry.clone(), kit);
        registry.set_display_handle(screen.id, Some(7));
        let (mut stage, path, commands, author) = project();
        let ctx = egui::Context::default();
        let ask = |screen: &mut Screen, stage: &Stage, at: f64, speed: f64| {
            let wanted = Wanted {
                stage,
                project: None,
                path: &path,
                step: 1,
                held: Vec::new(),
                at: s(at),
                frame: s(0.04),
                speed,
                end: s(1.0),
            };
            screen.want(&wanted, &ctx);
            screen.picture()?;
            screen.shown.as_ref().map(|d| d.time)
        };
        let wait = |screen: &mut Screen, stage: &Stage, at: f64, from: Option<u64>| {
            for _ in 0..2000 {
                let there = ask(screen, stage, at, 0.0).filter(|t| *t == s(at));
                let of = screen.shown.as_ref().map(|d| d.scene.revision);
                if there.is_some() && from.is_none_or(|from| of > Some(from)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("no picture at {at}");
        };
        wait(&mut screen, &stage, 0.2, None);
        let size = screen.shown.as_ref().unwrap().target.size();
        assert_eq!(size, [64, 36]);
        // An edit: one of the new version, at the same time.
        let old = stage.revision();
        let params =
            json!({"path": "/red", "attr": "width", "value": {"type": "int", "value": 32}});
        commands
            .execute(&mut stage, &author, "attr.set", params)
            .unwrap();
        wait(&mut screen, &stage, 0.2, Some(old));
        // Played: each time the clock goes on, what is shown follows and is not of later.
        let mut seen = Vec::new();
        for frame in 5..15 {
            let at = f64::from(frame) * 0.04;
            for _ in 0..400 {
                let time = ask(&mut screen, &stage, at, 1.0).unwrap();
                assert!(time <= s(at));
                if seen.last() != Some(&time) {
                    seen.push(time);
                }
                if time == s(at) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(seen.is_sorted() && seen.len() > 5, "{seen:?}");
        assert_eq!(seen.last(), Some(&s(0.56)));
    }
}
