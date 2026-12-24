//! What a running analysis reads of the project: edits elsewhere leave it be.
use bae_anim::LayerTiming;
use bae_model::{Change, PrimPath, Stage, Time};
use bae_motion::{query, tracker};

pub(super) struct Watch {
    revision: u64,
    comp: PrimPath,
    /// The analyzed layer, and the comps and footage in it.
    sources: Vec<PrimPath>,
    /// The layer is analyzed without these.
    unseen: Vec<PrimPath>,
    /// The layer's place in time when the analysis began.
    timing: LayerTiming,
}
impl Watch {
    pub fn new(stage: &Stage, comp: &PrimPath, layer: &PrimPath) -> Self {
        let mut sources = vec![layer.clone()];
        let mut n = 0;
        while n < sources.len() {
            let path = &sources[n];
            let mut next = query::comp_layers(stage, path);
            if let Some(v) = stage
                .prim(path)
                .and_then(|p| query::static_value(&p, "source"))
                && let Some(source) = v.as_prim_ref()
            {
                next.push(source.clone());
            }
            for path in next {
                if !sources.contains(&path) {
                    sources.push(path);
                }
            }
            n += 1;
        }
        let revision = stage.revision();
        // The first read starts the stage's list of changes.
        let _ = stage.changes_since(revision);
        let unseen = ["effects", "masks", tracker::FOLDER];
        Self {
            revision,
            comp: comp.clone(),
            sources,
            unseen: unseen.iter().flat_map(|name| layer.child(name)).collect(),
            timing: query::key_timing(stage, layer),
        }
    }
    /// Where the layer has what was found at `times` now.
    pub fn follow<'a>(&self, stage: &Stage, times: impl Iterator<Item = &'a mut Time>) {
        let now = query::key_timing(stage, &self.sources[0]);
        for t in times {
            *t = query::moved_time(*t, &self.timing, &now);
        }
    }
    /// Whether an edit since the last call changed the picture, or by what
    /// `own` says about it, what is analyzed for. An edit too large for the
    /// stage to list counts.
    pub fn edited(&mut self, stage: &Stage, own: impl Fn(&Change) -> Option<bool>) -> bool {
        let events = stage.changes_since(self.revision);
        let edited = events.is_none_or(|events| {
            let mut changes = events.flat_map(|e| &e.changes);
            changes.any(|c| !harmless(c) && own(c).unwrap_or_else(|| self.sees(c)))
        });
        self.revision = stage.revision();
        edited
    }
    fn sees(&self, change: &Change) -> bool {
        let path = change.path();
        if self.unseen.iter().any(|at| at.is_prefix_of(path)) {
            return false;
        }
        let touches = |path: &PrimPath| {
            path == &self.comp
                || self
                    .sources
                    .iter()
                    .any(|src| src.is_prefix_of(path) || path.is_prefix_of(src))
        };
        touches(path) || matches!(change, Change::PrimMoved { from, .. } if touches(from))
    }
}
/// Edits no analysis sees: names, labels, switches of the panels, the work
/// area and markers.
fn harmless(change: &Change) -> bool {
    matches!(change, Change::AttrChanged { attr, .. } if matches!(
        attr.as_str(),
        "name" | "label" | "comment" | "shy" | "locked" | "solo" | "guide" | "guides"
            | "markers_locked" | "work_area_start" | "work_area_duration"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, Value};
    use bae_ui::{DialogHost as _, PanelContext, PanelId, PanelRequests};
    use serde_json::json;

    struct Project {
        stage: Stage,
        registry: CommandRegistry,
        author: AuthorId,
    }
    impl Project {
        fn new() -> Self {
            let mut registry = CommandRegistry::with_builtins();
            bae_motion::register_commands(&mut registry);
            Self {
                stage: Stage::new(),
                registry,
                author: AuthorId::new("user:tracker").unwrap(),
            }
        }
        fn run(&mut self, id: &str, params: serde_json::Value) -> serde_json::Value {
            let ran = self
                .registry
                .execute(&mut self.stage, &self.author, id, params);
            ran.unwrap().output
        }
        fn layer(&mut self, comp: &PrimPath, kind: &str) -> PrimPath {
            let made = self.run("layer.create", json!({"comp": comp, "kind": kind}));
            PrimPath::new(made["path"].as_str().unwrap()).unwrap()
        }
        fn comp(&mut self) -> PrimPath {
            let made = self.run("comp.create", json!({"width": 64, "height": 48}));
            PrimPath::new(made["path"].as_str().unwrap()).unwrap()
        }
        fn set(&mut self, path: &PrimPath, attr: &str, value: Value) {
            let edit = json!({"path": path, "attr": attr, "value": value});
            self.run("attr.set", edit);
        }
    }

    #[test]
    fn only_edits_of_the_picture_end_an_analysis() {
        let mut p = Project::new();
        let inner = p.comp();
        let solid = p.layer(&inner, "solid");
        let comp = p.comp();
        let layer = p.run(
            "layer.create",
            json!({"comp": comp, "kind": "pre_comp", "source": inner}),
        );
        let layer = PrimPath::new(layer["path"].as_str().unwrap()).unwrap();
        let other = p.layer(&comp, "solid");
        let mut watch = Watch::new(&p.stage, &comp, &layer);
        let mut edited = |p: &Project| watch.edited(&p.stage, |_| None);
        assert!(!edited(&p));
        p.set(&layer, "name", Value::String("Plate".into()));
        p.set(&other, "transform:rotation", Value::Float(20.));
        p.run(
            "tracker.create",
            json!({"layer": layer, "center": [32, 24]}),
        );
        p.layer(&comp, "solid");
        assert!(!edited(&p));
        p.set(&solid, "transform:rotation", Value::Float(20.));
        assert!(edited(&p));
        assert!(!edited(&p));
    }

    /// The frames an analysis found stay when an edit of its track ends it,
    /// or its layer is locked or moved meanwhile.
    #[test]
    fn frames_found_before_an_edit_are_kept() {
        use super::super::{Host, Shared, shared, stabilizer, worker};
        let mut p = Project::new();
        let comp = p.comp();
        let layer = p.layer(&comp, "solid");
        let track = p.run(
            "tracker.create",
            json!({"layer": layer, "center": [32, 24]}),
        );
        let track = PrimPath::new(track.as_str().unwrap()).unwrap();
        let mut resources = bae_app::Resources::new();
        resources.insert(crate::session::SharedSession::default());
        resources.insert(stabilizer::Shared::default());
        resources.insert(Shared::default());
        let analyze = |p: &Project| {
            let (send, updates) = std::sync::mpsc::channel();
            shared(&resources).lock().unwrap().job = Some(worker::Job {
                updates,
                end: None,
                watch: Watch::new(&p.stage, &comp, &layer),
                tracker: track.clone(),
                button: None,
                stop: Default::default(),
            });
            for time in 0..3 {
                let points = vec![tracker::Sample {
                    center: [32., 24.],
                    confidence: 100.,
                    attach: None,
                }];
                let time = Time(time);
                let frame = tracker::Frame { time, points };
                send.send(worker::Update::Frame(frame)).unwrap();
            }
            send
        };
        let frames = |p: &Project| {
            let mut requests = PanelRequests::default();
            let id = PanelId::new("tracker");
            let (stage, author) = (&p.stage, &p.author);
            let mut cx = PanelContext::new(&id, "", stage, author, &resources, &mut requests);
            Host.ui(&egui::Context::default(), &mut cx);
            let kept = requests.invocations.first();
            kept.map(|kept| {
                assert_eq!(kept.id, "tracker.record");
                let frames = kept.params["frames"].as_array().unwrap().iter();
                let times = frames.map(|f| f["time"].as_i64().unwrap());
                times.collect::<Vec<_>>()
            })
        };
        let running = || shared(&resources).lock().unwrap().job.is_some();

        let _worker = analyze(&p);
        p.set(&layer, "label", Value::Int(3));
        assert_eq!(frames(&p), None);
        assert!(running());
        let point = tracker::points(&p.stage, &track).remove(0);
        p.set(&point, "search_size", Value::Vec2([80.; 2]));
        assert_eq!(frames(&p), Some(vec![0, 1, 2]));
        assert!(!running());

        let worker = analyze(&p);
        worker.send(worker::Update::End(Ok(()))).unwrap();
        p.set(&layer, "locked", Value::Bool(true));
        assert_eq!(frames(&p), None);
        p.set(&layer, "locked", Value::Bool(false));
        assert_eq!(frames(&p), Some(vec![0, 1, 2]));
        assert!(!running());

        // The Layer panel takes them in before it draws; they are kept later.
        let worker = analyze(&p);
        worker.send(worker::Update::End(Ok(()))).unwrap();
        {
            let session = resources.get::<crate::session::SharedSession>().unwrap();
            let info = bae_motion::query::comp_info(&p.stage, &comp).unwrap();
            session
                .lock()
                .set_time(&info, info.frame_rate.frame_to_time(5));
            let mut requests = PanelRequests::default();
            let id = PanelId::new("layer");
            let (stage, author) = (&p.stage, &p.author);
            let cx = PanelContext::new(&id, "", stage, author, &resources, &mut requests);
            super::super::follow(&cx);
            assert_eq!(session.lock().time(&comp), info.playhead_time(Time(2)));
        }
        assert!(running());
        assert_eq!(frames(&p), Some(vec![0, 1, 2]));
        assert!(!running());

        // A layer moved meanwhile takes them along.
        let _worker = analyze(&p);
        p.set(&layer, "start_time", Value::Time(Time(100)));
        assert_eq!(frames(&p), Some(vec![100, 101, 102]));
    }
}
