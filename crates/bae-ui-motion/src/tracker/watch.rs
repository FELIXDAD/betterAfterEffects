//! What a running analysis reads of the project (`bae_track::watch`).
pub(super) use bae_track::watch::Watch;

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, Value};
    use bae_model::{PrimPath, Stage, Time};
    use bae_motion::tracker;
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
                run: bae_track::worker::Job {
                    updates,
                    stop: Default::default(),
                },
                end: None,
                watch: Watch::new(&p.stage, &comp, &layer),
                tracker: track.clone(),
                button: None,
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
