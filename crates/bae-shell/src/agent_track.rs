//! Motion tracking for agents (`track_start`, `track_status`, `track_cancel`):
//! `bae-track`'s analyses behind `bae-agent`'s [`Analyses`], in the app and in
//! `bae mcp`, which has no window.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bae_agent::Analyses;
use bae_agent::track::{Direction, Found, MaskMotion, TrackStartParams};
use bae_app::Registry;
use bae_gpu::WarmUp as _;
use bae_model::effect::stabilizer;
use bae_model::{BezierPath, PrimPath, PrimType, Stage, Time, Value};
use bae_motion::tracker::Frame;
use bae_motion::{camera_track, query};
use bae_render::{Effect, SourceProvider};
use bae_track::gpu::TrackingGpu;
use bae_track::watch::Watch;
use bae_track::worker::{self, Mode, Update, mask};
use bae_track::{Input, camera};
use serde_json::{Value as Json, json};

use crate::agent_render::GpuFrames;

/// Below this an agent had better look at the frame.
const WEAK: f64 = 80.;
/// Confidences a reply lists at most: longer shots say every second frame, or third.
const LISTED: usize = 400;
/// Jobs that ended and nobody asked for are forgotten once there are this many.
const KEPT: usize = 16;

/// Runs the analyses agents ask for.
pub struct AgentTracks {
    frames: Arc<GpuFrames>,
    cache: Arc<TrackingGpu>,
    sources: Option<Arc<Registry<dyn SourceProvider>>>,
    effects: Option<Arc<Registry<dyn Effect>>>,
    place: Option<bae_ui::files::ProjectFile>,
    /// There is a window: its warm-up compiles the shaders, and nothing may wait.
    window: bool,
    jobs: Mutex<BTreeMap<u64, Job>>,
    last: AtomicU64,
}

/// What is followed, and what of it is found.
enum Work {
    Points {
        runs: Vec<worker::Job>,
        frames: BTreeMap<Time, Frame>,
    },
    Masks {
        runs: Vec<worker::Job>,
        frames: BTreeMap<Time, (Vec<(PrimPath, BezierPath)>, f64)>,
    },
    Picture {
        run: worker::Job,
        quality: i64,
        frames: Vec<Frame>,
    },
    Camera {
        run: camera::Job,
        record: Option<Json>,
    },
}

struct Job {
    work: Work,
    target: PrimPath,
    watch: Watch,
    /// The length of a frame, and how many there are to go through.
    frame: Time,
    total: usize,
    /// Analyses that have not ended.
    running: usize,
    /// Why it ended before its last frame.
    trouble: Option<String>,
    /// Ended by who asked for it: whether to keep what there is.
    cancelled: Option<bool>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

impl AgentTracks {
    pub fn new(app: &bae_app::App, frames: Arc<GpuFrames>, window: bool) -> Self {
        AgentTracks {
            frames,
            cache: app
                .resource::<Arc<TrackingGpu>>()
                .cloned()
                .unwrap_or_default(),
            sources: app.get_registry::<dyn SourceProvider>(),
            effects: app.get_registry::<dyn Effect>(),
            place: app.resource::<bae_ui::files::ProjectFile>().cloned(),
            window,
            jobs: Mutex::default(),
            last: AtomicU64::new(0),
        }
    }

    fn project(&self) -> Option<PathBuf> {
        self.place.as_ref()?.get()
    }

    fn input(&self) -> Result<Input, String> {
        let gpu = self.frames.gpu().map_err(|e| e.to_string())?;
        let ready = match self.cache.ready(&gpu) {
            Some(ready) => ready,
            None if self.window => return Err("BAE still prepares the tracker; try again".into()),
            None => {
                self.cache.run(&gpu)?;
                self.cache.ready(&gpu).ok_or("the tracker did not start")?
            }
        };
        Ok(Input {
            gpu: ready,
            sources: self.sources.clone(),
            effects: self.effects.clone(),
            project: self.project(),
            alone: bae_ui_motion::alone_for_tracking,
            behind: self.window,
        })
    }

    fn job<R>(&self, id: u64, f: impl FnOnce(&mut Job) -> R) -> Result<R, String> {
        let mut jobs = lock(&self.jobs);
        let job = jobs.get_mut(&id);
        job.map(f)
            .ok_or_else(|| format!("no tracking job {id}: it is done with, or never was"))
    }
}

/// The paths of `masks` at the comp's time `now`.
fn paths(
    stage: &Stage,
    masks: &[PrimPath],
    now: Time,
) -> Result<Vec<(PrimPath, BezierPath)>, String> {
    let path = |mask: &PrimPath| {
        let key = query::to_key_time(stage, mask, now);
        match query::sample_attr(stage, mask, "path", key) {
            Some(Value::Bezier(path)) => Ok((mask.clone(), Arc::unwrap_or_clone(path))),
            _ => Err(format!("{mask} has no path")),
        }
    };
    masks.iter().map(path).collect()
}

impl Analyses for AgentTracks {
    fn start(&self, stage: &Stage, what: &TrackStartParams) -> Result<Json, String> {
        let [target, others @ ..] = &what.targets[..] else {
            return Err("name what to follow in targets".into());
        };
        let prim = stage
            .prim(target)
            .ok_or_else(|| format!("there is no {target}"))?;
        let layer = query::owning_layer(stage, target)
            .ok_or_else(|| format!("{target} is not on a layer"))?;
        let comp = query::owning_comp(stage, &layer).ok_or("the layer is in no composition")?;
        let info = query::comp_info(stage, &comp).ok_or("the layer is in no composition")?;
        let effect = query::static_value(&prim, "match_name");
        let effect = effect.as_ref().and_then(|v| v.as_str()).unwrap_or_default();
        let masks = prim.is_a(&PrimType::MASK);
        if let Some(other) = others.first()
            && !(masks
                && others.iter().all(|o| {
                    query::owning_layer(stage, o).as_ref() == Some(&layer)
                        && stage.prim(o).is_some_and(|p| p.is_a(&PrimType::MASK))
                }))
        {
            return Err(format!(
                "one tracker or effect at a time, or masks of one layer: {other} does not go with {target}"
            ));
        }
        let input = self.input()?;
        let timing = query::layer_timing(stage, &layer);
        let length = info.frame_duration();
        let frame = |t: Time| t.0.div_euclid(length.0.max(1));
        let first = frame(Time(
            timing.in_point.min(timing.out_point).0.max(0) + length.0 - 1,
        ));
        let end = timing.in_point.max(timing.out_point).min(info.duration);
        let last = frame(Time(end.0 - 1));
        let start = Time(what.frame * length.0);
        let ways: &[i32] = match what.direction {
            Direction::Forward => &[1],
            Direction::Backward => &[-1],
            Direction::Both => &[-1, 1],
        };
        let ways: Vec<i32> = ways
            .iter()
            .copied()
            .filter(|step| match step {
                1 => what.frame < last,
                _ => what.frame > first,
            })
            .collect();
        let from_there = masks || prim.is_a(&PrimType::MOTION_TRACKER);
        if from_there && !(first..=last).contains(&what.frame) {
            return Err(format!(
                "the layer shows in frames {first} to {last}, not in frame {}",
                what.frame
            ));
        }
        if from_there && ways.is_empty() {
            return Err(format!(
                "no frame in this direction: the layer shows in frames {first} to {last}"
            ));
        }
        let count = |ways: &[i32]| {
            let far = ways.iter().map(|step| match step {
                1 => last - what.frame,
                _ => what.frame - first,
            });
            far.sum::<i64>() as usize + 1
        };
        let launch = |mode| worker::launch(stage, input.clone(), target, mode, || ());
        let (work, total, running) = if prim.is_a(&PrimType::MOTION_TRACKER) {
            let runs = ways.iter().map(|&step| {
                launch(Mode::Point {
                    start,
                    step,
                    single: false,
                })
            });
            let runs: Vec<_> = runs.collect::<Result<_, _>>()?;
            let frames = BTreeMap::new();
            let running = runs.len();
            (Work::Points { runs, frames }, count(&ways), running)
        } else if masks {
            let at = paths(stage, &what.targets, start)?;
            let method = match what.method {
                MaskMotion::Position => mask::MaskMethod::Position,
                MaskMotion::PositionRotation => mask::MaskMethod::PositionRotation,
                MaskMotion::PositionScaleRotation => mask::MaskMethod::PositionScaleRotation,
                MaskMotion::PositionScaleRotationSkew => {
                    mask::MaskMethod::PositionScaleRotationSkew
                }
                MaskMotion::Perspective => mask::MaskMethod::Perspective,
            };
            let runs = ways.iter().map(|&step| {
                launch(Mode::Mask {
                    masks: at.clone(),
                    method,
                    start,
                    step,
                    single: false,
                })
            });
            let runs: Vec<_> = runs.collect::<Result<_, _>>()?;
            let frames = BTreeMap::new();
            let running = runs.len();
            (Work::Masks { runs, frames }, count(&ways), running)
        } else if effect == stabilizer::MATCH_NAME {
            let quality = worker::quality(stage, target);
            let run = launch(Mode::Stabilize(quality))?;
            let frames = Vec::new();
            let work = Work::Picture {
                run,
                quality,
                frames,
            };
            (work, (last - first + 1).max(0) as usize, 1)
        } else if effect == camera_track::MATCH_NAME {
            let settings = camera_track::Settings::read(stage, target);
            let run = camera::launch(stage, input.clone(), target, settings, || ())?;
            let record = None;
            (
                Work::Camera { run, record },
                (last - first + 1).max(0) as usize,
                1,
            )
        } else {
            return Err(format!(
                "{target} is no tracker, mask, 3D Camera Tracker or Warp Stabilizer"
            ));
        };
        let job = Job {
            work,
            target: target.clone(),
            watch: Watch::new(stage, &comp, &layer),
            frame: length,
            total,
            running,
            trouble: None,
            cancelled: None,
        };
        let id = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        let mut jobs = lock(&self.jobs);
        jobs.insert(id, job);
        let ended = |jobs: &BTreeMap<u64, Job>| {
            let mut all = jobs.iter().filter(|(_, job)| job.running == 0);
            all.next().map(|(id, _)| *id)
        };
        while jobs.len() > KEPT
            && let Some(old) = ended(&jobs)
        {
            jobs.remove(&old);
        }
        Ok(json!({"job": id, "state": "running", "frames": total}))
    }

    fn status(&self, id: u64, wait: Duration) -> Result<Json, String> {
        let until = Instant::now() + wait;
        loop {
            let (ended, status) = self.job(id, |job| {
                job.receive();
                (job.running == 0, job.status(id))
            })?;
            if ended {
                // Nothing to keep: this was the last word.
                if status["state"] != "found" {
                    self.kept(id);
                }
                return Ok(status);
            }
            if Instant::now() >= until {
                return Ok(status);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn found(&self, stage: &Stage, id: u64) -> Result<Option<Found>, String> {
        self.job(id, |job| {
            job.receive();
            let own = job.target.clone();
            let points = matches!(job.work, Work::Points { .. } | Work::Masks { .. });
            let edited = job.watch.edited(stage, |change| {
                own.is_prefix_of(change.path()).then_some(points)
            });
            if edited && job.running > 0 {
                job.stop();
                job.running = 0;
                job.trouble =
                    Some("stopped: what it follows was changed in the project meanwhile".into());
            }
            if job.running > 0 {
                return None;
            }
            job.found(stage)
        })
    }

    fn kept(&self, id: u64) {
        lock(&self.jobs).remove(&id);
    }

    fn cancel(&self, id: u64, keep: bool) -> Result<Json, String> {
        let status = self.job(id, |job| {
            job.receive();
            job.stop();
            job.running = 0;
            job.cancelled = Some(keep);
            job.status(id)
        })?;
        if status["state"] != "found" {
            self.kept(id);
        }
        Ok(status)
    }
}

impl Job {
    fn stop(&self) {
        let runs = match &self.work {
            Work::Points { runs, .. } | Work::Masks { runs, .. } => &runs[..],
            Work::Picture { run, .. } => std::slice::from_ref(run),
            Work::Camera { run, .. } => {
                run.stop.store(true, Ordering::Relaxed);
                &[]
            }
        };
        for run in runs {
            run.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Takes what the analyses have found since.
    fn receive(&mut self) {
        let mut ends = Vec::new();
        let mut updates = |run: &worker::Job, keep: &mut dyn FnMut(Update)| {
            for update in run.updates.try_iter() {
                match update {
                    Update::End(end) => ends.push(end),
                    other => keep(other),
                }
            }
        };
        match &mut self.work {
            Work::Points { runs, frames } => {
                for run in runs {
                    updates(run, &mut |u| {
                        if let Update::Frame(f) = u {
                            frames.entry(f.time).or_insert(f);
                        }
                    });
                }
            }
            Work::Masks { runs, frames } => {
                for run in runs {
                    updates(run, &mut |u| {
                        if let Update::Mask(time, paths, sure) = u {
                            // (One it was not seen in comes again when it is found behind it.)
                            frames.insert(time, (paths, sure));
                        }
                    });
                }
            }
            Work::Picture { run, frames, .. } => updates(run, &mut |u| {
                if let Update::Frame(f) = u {
                    frames.push(f);
                }
            }),
            Work::Camera { run, record } => {
                if let Ok(end) = run.result.try_recv() {
                    ends.push(end.map(|found| *record = Some(found)));
                }
            }
        }
        for end in ends {
            self.running = self.running.saturating_sub(1);
            if let Err(error) = end
                && self.cancelled.is_none()
            {
                self.trouble = Some(error);
            }
        }
    }

    /// Frames found.
    fn done(&self) -> usize {
        match &self.work {
            Work::Points { frames, .. } => frames.len(),
            Work::Masks { frames, .. } => frames.len(),
            Work::Picture { frames, .. } => frames.len(),
            Work::Camera { run, .. } => run.progress.read().0 as usize,
        }
    }

    /// Whether there is something the project can take.
    fn keeps(&self) -> bool {
        if self.cancelled == Some(false) {
            return false;
        }
        match &self.work {
            // Every frame stands for itself; the first is where it began.
            Work::Points { frames, .. } => frames.len() > 1,
            Work::Masks { frames, .. } => frames.len() > 1,
            Work::Picture { .. } => self.trouble.is_none() && self.cancelled.is_none(),
            Work::Camera { record, .. } => record.is_some() && self.cancelled.is_none(),
        }
    }

    fn status(&self, id: u64) -> Json {
        let state = match (self.running, self.keeps(), self.cancelled) {
            (1.., ..) => "running",
            (0, true, _) => "found",
            (0, false, Some(_)) => "cancelled",
            (0, false, None) => "failed",
        };
        let mut status =
            json!({"job": id, "state": state, "done": self.done(), "frames": self.total});
        if let Work::Camera { run, .. } = &self.work
            && self.running > 0
        {
            let measures = run.progress.measuring();
            status["step"] = json!(if measures { "measuring" } else { "solving" });
        }
        if let Some(trouble) = &self.trouble {
            // The camera's lists what is wrong with each method, a line each.
            status["message"] = json!(trouble.replace(['\n', '\t'], " "));
        }
        status
    }

    fn found(&self, stage: &Stage) -> Option<Found> {
        if !self.keeps() {
            return None;
        }
        let mut told = json!({"state": "done", "done": self.done(), "frames": self.total});
        if let Some(trouble) = &self.trouble {
            told["message"] = json!(trouble);
        }
        let (command, params) = match &self.work {
            Work::Points { frames, .. } => {
                let sure = frames.iter().map(|(t, f)| {
                    let least = f.points.iter().map(|p| p.confidence).fold(100., f64::min);
                    (*t, least)
                });
                self.tell(&mut told, sure);
                let frames: Vec<_> = frames.values().collect();
                let params = json!({"tracker": self.target, "frames": frames});
                ("tracker.record", params)
            }
            Work::Masks { frames, .. } => {
                self.tell(&mut told, frames.iter().map(|(t, (_, sure))| (*t, *sure)));
                let frames: Vec<_> = frames.iter().map(|(t, (p, _))| (*t, p.clone())).collect();
                let edits = mask::keys(stage, &frames);
                ("attr.set_many", json!({"auto_key": true, "edits": edits}))
            }
            Work::Picture {
                quality, frames, ..
            } => (
                "tracker.record_stabilization",
                json!({"effect": self.target, "quality": quality, "frames": frames}),
            ),
            Work::Camera { record, .. } => ("camera_tracker.record", record.clone()?),
        };
        Some(Found {
            command: command.into(),
            params,
            told,
        })
    }

    /// How sure each frame is, for the agent to see where a point slid.
    fn tell(&self, told: &mut Json, sure: impl Iterator<Item = (Time, f64)>) {
        let frame = |t: Time| (t.0 + self.frame.0 / 2).div_euclid(self.frame.0.max(1));
        let sure: Vec<(i64, f64)> = sure.map(|(t, c)| (frame(t), c)).collect();
        let every = sure.len().div_ceil(LISTED).max(1);
        let list: Vec<i64> = sure
            .iter()
            .step_by(every)
            .map(|(_, c)| c.round() as i64)
            .collect();
        let weak: Vec<i64> = sure
            .iter()
            .filter(|(_, c)| *c < WEAK)
            .map(|(f, _)| *f)
            .take(LISTED)
            .collect();
        told["first_frame"] = json!(sure.first().map(|s| s.0));
        told["last_frame"] = json!(sure.last().map(|s| s.0));
        told["confidence"] = json!(list);
        if every > 1 {
            told["confidence_every"] = json!(every);
        }
        told["weak_frames"] = json!(weak);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_agent::{BaeMcpServer, McpOptions, Permission, Workspace};
    use bae_model::{CommandRegistry, FrameRate, Project};

    const FRAMES: i64 = 10;

    /// A white square that goes 3 pixels to the right in each of ten frames, in a
    /// pre-comp as a filmed layer would be, and a server for it.
    fn scene(permission: Permission) -> Option<(BaeMcpServer, PrimPath)> {
        let gpu = bae_gpu::testing::shared_context()?;
        let mut scene = bae_render::fixture::SceneBuilder::new();
        let fps = FrameRate::FPS_30;
        let length = Time(fps.frame_duration().0 * FRAMES);
        let filmed = scene.comp("filmed", 96, 64, fps, length).unwrap();
        let white = [1.; 4];
        let square = scene
            .solid_layer(&filmed, "square", white, [10, 10], [23., 19.])
            .unwrap();
        for frame in [0, FRAMES - 1] {
            let at = Value::Vec3([28. + 3. * frame as f64, 24., 0.]);
            let time = Time(fps.frame_duration().0 * frame);
            scene.key(&square, "transform:position", time, at).unwrap();
        }
        let comp = scene.comp("main", 96, 64, fps, length).unwrap();
        let plate = scene
            .layer(&comp, "plate", "pre_comp", Some(&filmed))
            .unwrap();
        scene.set(&plate, "out_point", Value::Time(length)).unwrap();
        let mut project = Project::new();
        project.stage = scene.into_stage();
        let mut registry = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut registry);
        bae_motion::effect::register_effect_commands(&mut registry, Default::default());
        let app = bae_app::AppBuilder::new().build();
        let frames = Arc::new(GpuFrames::on(&app, gpu));
        let tracks = AgentTracks::new(&app, frames, false);
        let options = McpOptions {
            permission,
            autosave: false,
            ..McpOptions::default()
        };
        let server = BaeMcpServer::new(
            Workspace::with_registry(project, registry).shared(),
            options,
        )
        .with_analyses(Arc::new(tracks));
        server.bind_agent(Some("tester")).unwrap();
        Some((server, plate))
    }

    fn call(server: &BaeMcpServer, tool: &str, args: Json) -> Json {
        let result = server.call(tool, args);
        assert!(!result.is_error, "{tool}: {:?}", result.content);
        result.structured.unwrap()
    }

    /// Asks until the job is through, as the tool's description says.
    fn finish(server: &BaeMcpServer, job: &Json) -> Json {
        for _ in 0..20 {
            let args = json!({"job": job["job"], "wait_seconds": 30});
            let status = call(server, "track_status", args);
            if !["running", "found"].contains(&status["state"].as_str().unwrap()) {
                return status;
            }
        }
        panic!("the job does not end");
    }

    #[test]
    fn an_agent_follows_a_point_and_a_mask() {
        let Some((server, plate)) = scene(Permission::OwnLayer) else {
            return;
        };
        let names: Vec<_> = server.tool_entries().into_iter().map(|t| t.name).collect();
        for tool in ["track_start", "track_status", "track_cancel"] {
            assert!(names.iter().any(|n| n == tool), "{tool} is not offered");
        }
        // The null just above the footage takes what the tracker finds.
        let args = json!({"comp": "/comps/main", "kind": "null", "name": "hang", "index": 0});
        let hang = call(&server, "layer_create", args)["output"]["path"].clone();
        let args = json!({"layer": plate, "center": [28, 24]});
        let tracker = call(&server, "tracker_create", args)["output"].clone();
        let job = call(&server, "track_start", json!({"targets": [tracker]}));
        assert_eq!(job["frames"], FRAMES);
        let done = finish(&server, &job);
        assert_eq!(done["state"], "done", "{done}");
        assert_eq!(
            (&done["first_frame"], &done["last_frame"]),
            (&json!(0), &json!(9))
        );
        let sure = done["confidence"].as_array().unwrap();
        assert_eq!(sure.len() as i64, FRAMES);
        assert_eq!(done["weak_frames"], json!([]), "{done}");
        // What it found is in the project: where the square is in the last frame.
        let args = json!({"prim": format!("{}/point_1", tracker.as_str().unwrap()),
            "attr": "feature_center", "frame": FRAMES - 1});
        let last = call(&server, "attribute_evaluate", args).to_string();
        let x = 28. + 3. * (FRAMES - 1) as f64;
        assert!(
            last.contains(&format!("{x}")) || last.contains(&format!("{:.1}", x)),
            "{last}"
        );
        // docs/agent-guide/recipes/hang-on-footage.md
        call(&server, "tracker_apply", json!({"tracker": tracker}));
        let args = json!({"prim": hang, "attr": "transform:position", "frame": FRAMES - 1});
        let hung = call(&server, "attribute_evaluate", args);
        let at = &hung["values"][0]["value"]["value"];
        let off = |i: usize, want: f64| (at[i].as_f64().unwrap() - want).abs();
        assert!(off(0, 55.) < 0.1 && off(1, 24.) < 0.1, "{hung}");
        assert_eq!(call(&server, "history_undo", json!({}))["ok"], true);
        // One step, and the job is done with.
        assert_eq!(call(&server, "history_undo", json!({}))["ok"], true);
        assert!(
            server
                .call("track_status", json!({"job": job["job"]}))
                .is_error
        );

        // A mask, from the middle on to both ends.
        let args = json!({"layer": plate, "kind": "rect", "position": [40, 24], "size": [20, 20]});
        let mask = call(&server, "mask_create", args)["output"]["mask"].clone();
        let args =
            json!({"targets": [mask], "frame": 4, "direction": "both", "method": "position"});
        let job = call(&server, "track_start", args);
        assert_eq!(job["frames"], FRAMES);
        let done = finish(&server, &job);
        assert_eq!(done["state"], "done", "{done}");
        assert_eq!(done["done"], FRAMES, "{done}");
        let args = json!({"path": mask});
        let keys = call(&server, "prim_get", args).to_string();
        assert!(keys.contains("key_frames"), "{keys}");

        // Stopped, nothing stays; what is no such thing is refused with a reason.
        let job = call(&server, "track_start", json!({"targets": [tracker]}));
        let ended = call(&server, "track_cancel", json!({"job": job["job"]}));
        assert_eq!(ended["state"], "cancelled", "{ended}");
        for wrong in [
            json!({"targets": [plate]}),
            json!({"targets": []}),
            json!({"targets": [tracker], "frame": 9}),
            json!({"targets": [tracker, mask]}),
        ] {
            assert!(
                server.call("track_start", wrong.clone()).is_error,
                "{wrong}"
            );
        }
    }

    #[test]
    fn a_read_only_agent_tracks_nothing() {
        let Some((server, plate)) = scene(Permission::ReadOnly) else {
            return;
        };
        assert!(
            server
                .call("track_start", json!({"targets": [plate]}))
                .is_error
        );
    }
}
