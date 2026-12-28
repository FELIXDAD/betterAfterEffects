//! The timeline as it is used: with a pointer, on the screen, and what the project has then.

use bae_app::Resources;
use bae_edit::Timeline;
use bae_edit::query::{self, TrackKind};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time};
use bae_ui::panel::PanelRequests;
use bae_ui::{Invocation, Panel, PanelContext, PanelId};
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, pos2};
use serde_json::{Value, json};

use bae_ui_panels::table::{DialogSide as _, Listed, Value as Said, Values};

use crate::session::{SharedEdit, Tool};
use crate::timeline::TimelinePanel;
use crate::{actions, dialogs, session, windows};

mod captions;
mod items;
mod lumetri;
mod measured;
mod picture;
mod properties;
mod speeds;
mod steps;
mod took;

const SCREEN: Rect = Rect {
    min: Pos2::ZERO,
    max: pos2(1240.0, 400.0),
};
/// Where time zero is, and how many points a second is in these tests.
const ZERO: f32 = 206.0;
const SECOND: f32 = 100.0;

struct Bench {
    ctx: egui::Context,
    stage: Stage,
    commands: CommandRegistry,
    author: AuthorId,
    resources: Resources,
    panel: TimelinePanel,
    session: SharedEdit,
    id: PanelId,
    said: Vec<String>,
    keys: Modifiers,
    /// Commands are refused, as in a project one may only read.
    refuses: bool,
    /// Files from outside, let go in the next frame.
    dropped: Vec<std::sync::Arc<dyn egui::DroppedFile + Send + Sync>>,
    /// What was written in the last frame.
    words: Vec<String>,
}

fn s(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

impl Bench {
    /// 25 frames a second, two tracks of each kind, a source of twenty seconds.
    fn new() -> Self {
        let mut commands = CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        bae_motion::register_commands(&mut commands);
        let session = SharedEdit::default();
        let mut bench = Bench {
            ctx: bae_ui::testing::ctx_with_fonts(),
            stage: Stage::new(),
            commands,
            author: AuthorId::new("user:test").unwrap(),
            resources: Resources::default(),
            panel: TimelinePanel::new(session.clone()),
            session,
            id: PanelId::from("edit_timeline"),
            said: Vec::new(),
            keys: Modifiers::NONE,
            refuses: false,
            dropped: Vec::new(),
            words: Vec::new(),
        };
        bench.run(
            "prim.create",
            json!({"path": "/film", "prim_type": "Asset"}),
        );
        for (attr, value) in [
            ("duration", json!({"type": "time", "value": s(20.0)})),
            ("has_audio", json!({"type": "bool", "value": true})),
        ] {
            bench.run(
                "attr.set",
                json!({"path": "/film", "attr": attr, "value": value}),
            );
        }
        let rate = json!({"num": 25, "den": 1});
        let made = bench.run(
            "sequence.create",
            json!({
                "name": "Cut", "frame_rate": rate, "video_tracks": 2, "audio_tracks": 2,
            }),
        );
        assert!(made.is_object(), "{made}");
        bench
    }

    /// With the program's effects, and the commands for them.
    fn with_effects() -> Self {
        let mut app = bae_app::AppBuilder::new();
        app.add_module(bae_effects::EffectsModule);
        let mut bench = Bench::new();
        bae_motion::effect::register_effect_commands(&mut bench.commands, app.registry());
        bench
    }

    fn run(&mut self, id: &str, params: Value) -> Value {
        let done = self
            .commands
            .execute(&mut self.stage, &self.author, id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn timeline(&self) -> Timeline {
        let sequence = self.stage.prims_of(&bae_model::PrimType::SEQUENCE)[0].clone();
        Timeline::read(&self.stage, &sequence).unwrap()
    }

    fn track(&self, kind: TrackKind, number: usize) -> PrimPath {
        let t = self.timeline();
        let mut all = t.tracks.iter();
        let own = all.find(|t| t.info.kind == kind && t.info.number == number);
        own.unwrap().info.path.clone()
    }

    /// Picture and sound of the film, from its fourth second on.
    fn film(&mut self, from: f64, to: f64) {
        let (video, audio) = (
            self.track(TrackKind::Video, 1),
            self.track(TrackKind::Audio, 1),
        );
        self.run(
            "clip.place",
            json!({
                "source": "/film", "at": s(from), "source_in": s(4.0),
                "source_out": s(4.0 + to - from), "video": video, "audio": audio,
            }),
        );
    }

    /// `V1 0-2@4 …` of the tracks that have something.
    fn picture(&self) -> Vec<String> {
        let round = |t: Time| (t.as_seconds() * 100.0).round() / 100.0;
        let mut out = Vec::new();
        for track in &self.timeline().tracks {
            let letter = match track.info.kind {
                TrackKind::Audio => 'A',
                TrackKind::Caption => 'C',
                _ => 'V',
            };
            let clips = track.clips().iter().map(|c| {
                let shows = round(c.place.clip_time(c.place.start()));
                format!(
                    " {}-{}@{shows}",
                    round(c.place.start()),
                    round(c.place.end())
                )
            });
            let clips: String = clips.collect();
            if !clips.is_empty() {
                out.push(format!("{letter}{}{clips}", track.info.number));
            }
        }
        out
    }

    fn frame(&mut self, mut events: Vec<Event>) {
        events.insert(0, Event::ModifiersChanged(self.keys));
        let input = egui::RawInput {
            screen_rect: Some(SCREEN),
            events,
            dropped_files: self.dropped.clone(),
            ..Default::default()
        };
        let mut requests = PanelRequests::default();
        let ctx = self.ctx.clone();
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = PanelContext::new(
                &self.id,
                "Timeline",
                &self.stage,
                &self.author,
                &self.resources,
                &mut requests,
            );
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| self.panel.ui(ui, &mut cx));
        });
        output.textures_delta.clear();
        self.words.clear();
        for shape in &output.shapes {
            words(&shape.shape, &mut self.words);
        }
        self.apply(requests);
    }

    fn apply(&mut self, requests: PanelRequests) {
        for Invocation { id, params } in requests.invocations {
            self.said.push(id.clone());
            let own = [
                "attr.",
                "key.",
                "clip.",
                "caption.",
                "graphic.",
                "gap.",
                "track.",
                "sequence.",
                "marker.",
                "effect.",
                "transition.",
                "comp.",
                "folder.",
                "item.",
                "subclip.",
                "layer.",
                "footage.",
                "mask.",
            ];
            if !self.refuses && own.iter().any(|of| id.starts_with(of)) {
                self.run(&id, params);
            }
        }
    }

    fn action(&mut self, id: &str, params: Value) {
        let mut requests = PanelRequests::default();
        let mut cx = PanelContext::new(
            &self.id,
            "Timeline",
            &self.stage,
            &self.author,
            &self.resources,
            &mut requests,
        );
        let action = Invocation::with_params(id, params);
        assert!(actions::run(&self.session, &action, &mut cx), "{id}");
        self.apply(requests);
    }

    /// A second is a hundred points, and nothing sticks.
    fn plain(&mut self) {
        self.frame(Vec::new());
        let mut session = self.session.lock();
        session.snap = false;
        let view = session.view().unwrap();
        (view.from, view.scale) = (Time::ZERO, f64::from(SECOND));
    }

    fn button(&self, at: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: self.keys,
        }
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from)]);
        let press = self.button(from, true);
        self.frame(vec![press]);
        let half = from + (to - from) / 2.0;
        self.frame(vec![Event::PointerMoved(half)]);
        self.frame(vec![Event::PointerMoved(to)]);
        let press = self.button(to, false);
        self.frame(vec![press]);
        self.frame(Vec::new());
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        let press = self.button(at, true);
        self.frame(vec![press]);
        let press = self.button(at, false);
        self.frame(vec![press]);
        self.frame(Vec::new());
    }

    fn selected(&self) -> usize {
        self.session.lock().selected.len()
    }
}

/// What is written in a picture.
fn words(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
        egui::Shape::Vec(all) => all.iter().for_each(|s| words(s, out)),
        _ => {}
    }
}

/// The middle of a row, `seconds` in: the tracks are from 60 to 373, each half of them has 154.
fn at(row: &str, seconds: f64) -> Pos2 {
    let y = match row {
        "V2" => 152.5,
        "V1" => 193.5,
        "A1" => 239.5,
        "A2" => 280.5,
        _ => panic!("{row}"),
    };
    pos2(ZERO + seconds as f32 * SECOND, y)
}

#[test]
fn a_clip_is_moved_with_its_sound() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.film(2.0, 4.0);
    b.plain();
    b.drag(at("V1", 3.0), at("V1", 5.5));
    assert_eq!(
        b.picture(),
        ["V1 0-2@4 4.52-6.52@4", "A1 0-2@4 4.52-6.52@4"]
    );
    assert_eq!(b.selected(), 2);
    assert_eq!(b.said, ["clip.move"]);
    // One step back is where it was.
    assert!(b.stage.undo(&b.author).is_some());
    assert_eq!(b.picture()[0], "V1 0-2@4 2-4@4");
    // Up a track; the sound stays on its own.
    b.drag(at("V1", 3.0), at("V2", 3.0));
    assert_eq!(b.picture(), ["V1 0-2@4", "V2 2-4@4", "A1 0-2@4 2-4@4"]);
    // Beyond the last there is a new one, for a sound below them.
    b.drag(at("V2", 3.0), pos2(at("V2", 3.0).x, 90.0));
    assert_eq!(b.picture(), ["V1 0-2@4", "V3 2-4@4", "A1 0-2@4 2-4@4"]);
    b.drag(at("A1", 1.0), pos2(at("A1", 1.0).x, 365.0));
    let there = ["V1 0-2@4", "V3 2-4@4", "A1 2-4@4", "A3 0-2@4"];
    assert_eq!(b.picture(), there);
}

/// Items of the project: covered is what is there, with Ctrl it makes room.
#[test]
fn items_come_from_the_project() {
    let mut b = Bench::new();
    bae_ui::drag::install(&b.ctx);
    b.run(
        "prim.create",
        json!({"path": "/still", "prim_type": "Asset"}),
    );
    let value = json!({"type": "enum", "value": "solid"});
    b.run(
        "attr.set",
        json!({"path": "/still", "attr": "kind", "value": value}),
    );
    b.film(0.0, 4.0);
    b.plain();
    let items = |names: &[&str]| {
        let paths = names.iter().map(|n| PrimPath::new(n).unwrap());
        bae_ui::drag::ItemDrag(paths.collect())
    };
    let drop = |b: &mut Bench, what: &[&str], to: Pos2| {
        egui::DragAndDrop::set_payload(&b.ctx, items(what));
        b.frame(vec![Event::PointerMoved(to - egui::vec2(20.0, 0.0))]);
        b.frame(vec![Event::PointerMoved(to)]);
        assert!(bae_ui::drag::accepted(&b.ctx));
        let release = b.button(to, false);
        b.frame(vec![release]);
        b.frame(Vec::new());
        assert!(!egui::DragAndDrop::has_any_payload(&b.ctx));
        b.said.clear();
    };
    // A picture and a film behind it, on the second tracks: one step.
    drop(&mut b, &["/still", "/film"], at("V2", 1.0));
    let after = ["V1 0-4@4", "V2 1-6@0 6-26@0", "A1 0-4@4", "A2 6-26@0"];
    assert_eq!(b.picture(), after);
    assert!(b.stage.undo(&b.author).is_some());
    assert_eq!(b.picture(), ["V1 0-4@4", "A1 0-4@4"]);
    // Over the sound: the same tracks of the other kind.
    b.keys = Modifiers::COMMAND;
    drop(&mut b, &["/film"], at("A1", 1.0));
    assert_eq!(b.picture()[0], "V1 0-1@4 1-21@0 21-24@5");
    b.keys = Modifiers::NONE;
    assert!(b.stage.undo(&b.author).is_some());
    // Above all of them it is on a new one, one step too.
    drop(&mut b, &["/still"], pos2(ZERO + 100.0, 90.0));
    assert_eq!(b.picture(), ["V1 0-4@4", "V3 1-6@0", "A1 0-4@4"]);
    assert!(b.stage.undo(&b.author).is_some());
    assert_eq!(b.timeline().tracks.len(), 4);
    // Itself it does not take.
    let own = b.timeline().sequence.path.to_string();
    egui::DragAndDrop::set_payload(&b.ctx, items(&[&own]));
    b.frame(vec![Event::PointerMoved(at("V1", 2.0))]);
    assert!(!bae_ui::drag::accepted(&b.ctx));
}

/// What is open in the source monitor goes into the sequence: with the keys at the playhead, by
/// the in and out points, and dragged, its picture alone.
#[test]
fn from_the_source_monitor() {
    let mut b = Bench::new();
    bae_ui::drag::install(&b.ctx);
    let (program, source) = SharedEdit::both();
    b.session = program.clone();
    b.panel = TimelinePanel::new(program.clone());
    b.film(0.0, 4.0);
    b.plain();
    let film = PrimPath::new("/film").unwrap();
    source.lock().show(&film);
    let in_source = |b: &mut Bench, id: &str, params: Value| {
        let mut requests = PanelRequests::default();
        let mut cx = PanelContext::new(
            &b.id,
            "Source",
            &b.stage,
            &b.author,
            &b.resources,
            &mut requests,
        );
        let action = Invocation::with_params(id, params);
        assert!(actions::run_in_source(&source, &program, &action, &mut cx));
        b.apply(requests);
    };
    // Its own playhead, and marks that are no edits.
    in_source(&mut b, "edit.go", json!({"to": "end"}));
    assert_eq!(source.lock().playhead(), s(20.0));
    source.lock().go_to(s(6.0));
    in_source(&mut b, "edit.mark", json!({"what": "in"}));
    source.lock().go_to(s(6.96));
    let stays = source.lock().playhead();
    in_source(&mut b, "edit.mark", json!({"what": "out"}));
    assert_eq!(source.lock().marks(), (Some(s(6.0)), Some(s(7.0))));
    assert_eq!(b.session.lock().playhead(), Time::ZERO);
    assert!(b.said.is_empty(), "{:?}", b.said);

    in_source(&mut b, "edit.overwrite", Value::Null);
    assert_eq!(b.picture(), ["V1 0-1@6 1-4@5", "A1 0-1@6 1-4@5"]);
    // The playhead went on to its end. The points of the sequence are used up, those of the
    // source are not; its playhead stays, and nothing new is selected (measured).
    b.action("edit.mark", json!({"what": "in"}));
    in_source(&mut b, "edit.insert", Value::Null);
    assert_eq!(b.picture()[0], "V1 0-1@6 1-2@6 2-5@5");
    b.session.lock().sync(&b.stage);
    assert_eq!(b.session.lock().marks(), (None, None));
    assert_eq!(b.session.lock().playhead(), s(2.0));
    assert_eq!(source.lock().marks(), (Some(s(6.0)), Some(s(7.0))));
    assert_eq!(source.lock().playhead(), stays);
    assert_eq!(b.selected(), 0);
    // What was selected before still is, and nothing else (PR-SOURCE-MONITOR-312, 313).
    b.click(at("V1", 0.5));
    let before = b.session.lock().chosen();
    assert_eq!(before.len(), 2);
    b.session.lock().go_to(s(5.0));
    for id in ["edit.insert", "edit.overwrite"] {
        in_source(&mut b, id, Value::Null);
        b.session.lock().sync(&b.stage);
        assert_eq!(b.session.lock().chosen(), before);
        assert!(b.stage.undo(&b.author).is_some());
    }
    // Four points that do not agree: that is not decided here.
    let cut = b.timeline().sequence.path;
    let marks = json!({"sequence": cut, "from": s(0.0), "to": s(3.0)});
    b.run("sequence.mark", marks);
    let before = b.picture();
    in_source(&mut b, "edit.overwrite", Value::Null);
    assert_eq!(b.picture(), before);
    b.run("sequence.mark", json!({"sequence": cut}));

    egui::DragAndDrop::set_payload(
        &b.ctx,
        crate::monitor::PartDrag {
            item: film.clone(),
            video: true,
        },
    );
    let to = at("V2", 3.0);
    b.frame(vec![Event::PointerMoved(to)]);
    let release = b.button(to, false);
    b.frame(vec![release]);
    b.frame(Vec::new());
    assert_eq!(b.picture()[1], "V2 3-4@6");
    assert_eq!(b.picture()[2..], ["A1 0-1@6 1-2@6 2-5@5"]);
}

/// What was let go shows only until the command has had its turn.
#[test]
fn a_refused_command_shows_what_is_there() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.plain();
    b.refuses = true;
    b.drag(at("V1", 1.0), at("V1", 3.0));
    assert_eq!(b.said, ["clip.move"]);
    for _ in 0..2 {
        b.frame(Vec::new());
    }
    assert!(!b.panel.drafts());
    assert_eq!(b.picture()[0], "V1 0-2@4");
}

#[test]
fn escape_takes_it_back() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.film(2.0, 4.0);
    b.plain();
    b.click(at("V1", 1.0));
    let escape = || Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    // A clip, then a rectangle over both: what that has taken by then stays (PR-TIMELINE-194).
    for (from, to, selected) in [
        (at("V1", 1.0), at("V1", 3.0), 2),
        (at("V2", 0.5), at("V1", 3.5), 4),
    ] {
        let press = b.button(from, true);
        b.frame(vec![Event::PointerMoved(from)]);
        b.frame(vec![press]);
        b.frame(vec![Event::PointerMoved(to)]);
        b.frame(vec![escape()]);
        assert!(!b.panel.drafts());
        let release = b.button(to, false);
        b.frame(vec![release]);
        b.frame(Vec::new());
        assert_eq!(b.selected(), selected);
    }
    assert!(b.said.is_empty(), "{:?}", b.said);
    assert_eq!(b.picture()[0], "V1 0-2@4 2-4@4");
}

#[test]
fn it_sticks_to_edges() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.film(3.0, 5.0);
    b.plain();
    b.session.lock().snap = true;
    // Six points short of the other one's end.
    b.drag(at("V1", 4.0), at("V1", 3.06));
    assert_eq!(b.picture()[0], "V1 0-2@4 2-4@4");
    b.session.lock().snap = false;
    b.drag(at("V1", 3.0), at("V1", 3.06));
    assert_eq!(b.picture()[0], "V1 0-2@4 2.08-4.08@4");
}

#[test]
fn ends_are_trimmed_as_the_tool_does_it() {
    let two = |tool: Tool, from: f64, to: f64| {
        let mut b = Bench::new();
        b.film(0.0, 2.0);
        b.film(2.0, 4.0);
        b.plain();
        b.session.lock().tool = tool;
        b.drag(at("V1", from), at("V1", to));
        let picture = b.picture();
        assert_eq!(picture[0][1..], picture[1][1..], "{tool:?}");
        picture[0].clone()
    };
    assert_eq!(two(Tool::Selection, 1.98, 1.48), "V1 0-1.52@4 2-4@4");
    assert_eq!(two(Tool::Ripple, 1.98, 1.48), "V1 0-1.52@4 1.52-3.52@4");
    assert_eq!(two(Tool::Roll, 1.98, 1.48), "V1 0-1.52@4 1.52-4@3.52");
    assert_eq!(two(Tool::Slip, 3.0, 2.48), "V1 0-2@4 2-4@4.52");
    assert_eq!(two(Tool::Slide, 3.0, 3.5), "V1 0-2.52@4 2.52-4.52@4");
}

/// Ctrl on a cut moves it for both; only pressed the ends are selected, with those of the sound.
#[test]
fn edit_points() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.film(2.0, 4.0);
    b.plain();
    b.click(at("V1", 3.0));
    b.click(at("V1", 1.97));
    let points = |b: &Bench| {
        let session = b.session.lock();
        session.points.as_ref().map(|p| (p.ends.len(), p.how))
    };
    assert_eq!(
        (points(&b), b.selected()),
        (Some((2, bae_edit::Trim::Regular)), 0)
    );
    b.keys = Modifiers::COMMAND;
    b.click(at("V1", 2.03));
    assert_eq!(points(&b), Some((4, bae_edit::Trim::Roll)));
    b.drag(at("V1", 2.03), at("V1", 1.53));
    assert_eq!(b.picture()[0], "V1 0-1.52@4 1.52-4@3.52");
    assert_eq!(points(&b), None, "they do not stay after a drag");
    b.keys = Modifiers::NONE;
    b.click(at("V1", 1.5));
    b.click(at("V2", 3.0));
    assert_eq!(points(&b), None);
}

#[test]
fn cut_and_selected() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    b.plain();
    b.session.lock().tool = Tool::Razor;
    b.click(at("V1", 1.0));
    assert_eq!(b.picture(), ["V1 0-1@4 1-4@5", "A1 0-1@4 1-4@5"]);
    b.session.lock().tool = Tool::Selection;
    b.click(at("V1", 3.0));
    assert_eq!(b.selected(), 2);
    b.keys = Modifiers::SHIFT;
    b.click(at("A1", 0.5));
    assert_eq!(b.selected(), 4);
    b.keys = Modifiers::NONE;
    b.click(at("V2", 0.5));
    assert_eq!(b.selected(), 0);
    // A rectangle over the first cut.
    b.drag(at("V2", 0.5), at("V1", 1.5));
    assert_eq!(b.selected(), 4);
    b.action("edit.deselect_all", Value::Null);
    b.click(at("A1", 0.5));
    b.action("edit.ripple_delete", Value::Null);
    assert_eq!(b.picture(), ["V1 0-3@5", "A1 0-3@5"]);
}

#[test]
fn keys_go_from_cut_to_cut() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.film(2.0, 5.0);
    b.plain();
    let now = |b: &Bench| (b.session.lock().playhead().as_seconds() * 100.0).round() / 100.0;
    b.action("edit.go", json!({"to": "next"}));
    assert_eq!(now(&b), 2.0);
    b.action("edit.step", json!({"frames": 5}));
    assert_eq!(now(&b), 2.2);
    b.action("edit.add_edit", Value::Null);
    assert_eq!(b.picture()[0], "V1 0-2@4 2-2.2@4 2.2-5@4.2");
    b.action("edit.go", json!({"to": "end"}));
    assert_eq!(now(&b), 5.0);
    b.action("edit.go", json!({"to": "previous"}));
    b.action("edit.go", json!({"to": "previous"}));
    assert_eq!(now(&b), 2.0);
    b.action("edit.select_at_playhead", Value::Null);
    b.action("edit.nudge", json!({"up": 1}));
    assert_eq!(b.picture()[..2], ["V1 0-2@4 2.2-5@4.2", "V2 2-2.2@4"]);
    // The playhead follows the pointer on the ruler.
    b.drag(pos2(ZERO + 100.0, 40.0), pos2(ZERO + 333.0, 40.0));
    assert_eq!(now(&b), 3.32);
}

#[test]
fn zooming_keeps_what_is_looked_at() {
    let mut view = session::View {
        scale: 100.0,
        from: s(10.0),
        ..Default::default()
    };
    let x = |view: &session::View, t: Time| (t - view.from).as_seconds() * view.scale;
    let before = x(&view, s(12.0));
    crate::timeline::zoom(&mut view, 4.0, s(12.0));
    assert_eq!(view.scale, 400.0);
    assert!((x(&view, s(12.0)) - before).abs() < 1e-3);
}

/// Every title there is has its Chinese.
#[test]
fn both_languages() {
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_ui::UiModule)
        .add_module(crate::EditUiModule);
    let habits = &crate::habits::PREMIERE;
    for tool in Tool::ALL {
        let title = habits.tool(tool);
        assert!(
            !title.is_empty() && bae_ui::i18n::has_translation(title),
            "{title}"
        );
    }
    let actions = app.registry::<bae_ui::ActionInfo>().snapshot();
    let own = actions.iter().filter(|a| a.id().starts_with("edit."));
    for action in own {
        let title = &action.item().title;
        assert!(bae_ui::i18n::has_translation(title), "{title}");
    }
    let variants = app.registry::<bae_ui::CommandVariant>().snapshot();
    let own = variants
        .iter()
        .filter(|v| v.item().command.starts_with("edit."));
    for variant in own {
        let title = &variant.item().title;
        assert!(bae_ui::i18n::has_translation(title), "{title}");
    }
}

/// Each half of what is cut has its own sound, with the razor and with the key
/// (PR-TIMELINE-004).
#[test]
fn halves_go_with_their_own_sound() {
    for razor in [true, false] {
        let mut b = Bench::new();
        b.film(0.0, 4.0);
        b.plain();
        if razor {
            b.session.lock().tool = Tool::Razor;
            b.click(at("V1", 2.0));
            b.session.lock().tool = Tool::Selection;
        } else {
            b.session.lock().go_to(s(2.0));
            b.action("edit.add_edit", Value::Null);
        }
        assert_eq!(b.picture(), ["V1 0-2@4 2-4@6", "A1 0-2@4 2-4@6"]);
        for (place, start) in [(at("V1", 1.0), 0.0), (at("A1", 3.0), 2.0)] {
            b.click(place);
            let t = b.timeline();
            let chosen = b.session.lock().chosen();
            assert_eq!(chosen.len(), 2);
            for clip in &chosen {
                assert_eq!(t.clip(clip).unwrap().1.place.start(), s(start));
            }
        }
        assert!(b.stage.undo(&b.author).is_some());
        assert_eq!(b.picture(), ["V1 0-4@4", "A1 0-4@4"]);
    }
}

/// J, K and L: faster with each press, a frame at a time while K is held (PR-TIMELINE-005).
#[test]
fn the_shuttle() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    b.plain();
    let press = |b: &mut Bench, by: i64| b.action("edit.shuttle", json!({"by": by}));
    let speed = |b: &Bench| b.session.lock().plays();
    let mut seen = Vec::new();
    for _ in 0..7 {
        press(&mut b, 1);
        seen.push(speed(&b).unwrap());
    }
    assert_eq!(seen, [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 32.0]);
    press(&mut b, 0);
    assert_eq!(speed(&b), None);
    press(&mut b, -1);
    press(&mut b, -1);
    assert_eq!(speed(&b), Some(-2.0));
    // It is held: no faster.
    b.session.lock().held = [true, false, false];
    press(&mut b, -1);
    assert_eq!(speed(&b), Some(-2.0));
    b.session.lock().held = [false; 3];
    press(&mut b, 0);

    let mut back = Vec::new();
    for _ in 0..7 {
        press(&mut b, -1);
        back.push(speed(&b).unwrap());
    }
    assert_eq!(back, [-1.0, -2.0, -4.0, -8.0, -25.0, -100.0, -100.0]);
    press(&mut b, 0);

    // With K held a frame at once, and slowly on until the other key is up.
    let key = |key: egui::Key, pressed: bool| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    b.session.lock().go_to(s(2.0));
    b.frame(vec![key(egui::Key::K, true)]);
    for (letter, by, to) in [(egui::Key::L, 1, 2.04), (egui::Key::J, -1, 2.0)] {
        press(&mut b, by);
        b.frame(vec![key(letter, true)]);
        assert_eq!(b.session.lock().playhead(), s(to));
        assert_eq!(speed(&b), Some(0.25 * by as f64));
        // (The key comes again while it is held.)
        press(&mut b, by);
        assert_eq!(b.session.lock().playhead(), s(to));
        b.frame(vec![key(letter, false)]);
        assert_eq!(speed(&b), None);
        assert_eq!(b.session.lock().playhead(), s(to));
    }
    // It goes on by itself.
    press(&mut b, 1);
    b.frame(vec![key(egui::Key::L, true)]);
    std::thread::sleep(std::time::Duration::from_millis(400));
    b.frame(Vec::new());
    let now = b.session.lock().playhead();
    assert!(now > s(2.04) && now < s(2.5), "{now:?}");
    b.frame(vec![key(egui::Key::K, false)]);
    assert_eq!(speed(&b), None);
}

/// At the end it stands behind the last frame, where there is no picture, and begins again
/// from there (PR-TIMELINE-005).
#[test]
fn it_stops_behind_the_last_frame() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    b.plain();
    b.session.lock().go_to(s(3.96));
    b.action("edit.shuttle", json!({"by": 1}));
    for _ in 0..5 {
        b.action("edit.shuttle", json!({"by": 1}));
    }
    for _ in 0..200 {
        b.frame(Vec::new());
        if b.session.lock().plays().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(b.session.lock().playhead(), s(4.0));
    assert!(b.timeline().frame_at(s(4.0)).video.is_empty());
    assert!(!b.timeline().frame_at(s(3.96)).video.is_empty());
    b.action("edit.play", Value::Null);
    assert_eq!(b.session.lock().playhead(), Time::ZERO);
    assert_eq!(b.session.lock().plays(), Some(1.0));
}

/// What a track's head says is written, and the keys and the source go by it.
#[test]
fn the_heads_of_the_tracks() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.film(2.0, 4.0);
    b.plain();
    let info = |b: &Bench, track: &str| {
        let kind = match track.starts_with('A') {
            true => TrackKind::Audio,
            false => TrackKind::Video,
        };
        let number = track[1..].parse().unwrap();
        let path = b.track(kind, number);
        let t = b.timeline();
        let own = t.tracks.iter().find(|t| t.info.path == path);
        own.unwrap().info.clone()
    };
    let head = |row: &str, x: f32| pos2(x, at(row, 0.0).y);
    b.click(head("V2", 122.5));
    assert!(!info(&b, "V2").enabled);
    b.click(head("A1", 122.5));
    b.click(head("A2", 147.0));
    assert!(info(&b, "A1").muted && info(&b, "A2").solo);
    b.click(head("V1", 98.5));
    b.click(head("A2", 51.0));
    assert!(!info(&b, "V1").sync_lock && info(&b, "A2").locked);
    b.click(head("A2", 51.0));

    // At first V1 and the sounds are targets: a cut is made there.
    b.run(
        "clip.place",
        json!({
            "source": "/film", "at": s(0.0), "source_in": s(0.0), "source_out": s(1.6),
            "video": b.track(TrackKind::Video, 2),
        }),
    );
    b.session.lock().go_to(s(1.0));
    b.action("edit.add_edit", Value::Null);
    assert_eq!(b.picture()[..2], ["V1 0-1@4 1-2@5 2-4@4", "V2 0-1.6@0"]);
    assert!(b.stage.undo(&b.author).is_some());
    b.click(head("V1", 74.0));
    b.click(head("V2", 74.0));
    b.action("edit.target", json!({"of": "audio"}));
    b.action("edit.add_edit", Value::Null);
    assert_eq!(b.picture()[..2], ["V1 0-2@4 2-4@4", "V2 0-1@0 1-1.6@1"]);
    // The next cut is looked for on them too, or on any.
    b.action("edit.go", json!({"to": "next"}));
    assert_eq!(b.session.lock().playhead(), s(1.6));
    b.action("edit.go", json!({"to": "next", "all": true}));
    assert_eq!(b.session.lock().playhead(), s(2.0));
}

/// The middle and the bars beside the tracks: how much room each half has, how high they are.
#[test]
fn the_room_of_the_tracks() {
    let mut b = Bench::new();
    b.plain();
    b.drag(pos2(500.0, 216.5), pos2(500.0, 296.5));
    let split = b.session.lock().view().unwrap().split;
    assert!((split - 234.0 / 308.0).abs() < 0.01, "{split}");
    b.drag(pos2(500.0, 296.5), pos2(500.0, 216.5));
    // The upper end of the pictures' bar, down half of it: twice as high.
    b.drag(pos2(1217.0, 64.0), pos2(1217.0, 139.0));
    let zoom = b.session.lock().view().unwrap().zoom;
    assert!((zoom[0] - 2.0).abs() < 0.05 && zoom[1] == 1.0, "{zoom:?}");
    // The edge of one track alone.
    b.action("edit.track_height", json!({"of": "video", "by": -1}));
    let before = b.session.lock().view().unwrap().high.len();
    b.drag(pos2(100.0, 260.0), pos2(100.0, 280.0));
    let high = b.session.lock().view().unwrap().high.clone();
    let own = b.track(TrackKind::Audio, 1);
    assert_eq!((before, high.len()), (0, 1));
    assert!((high[&own] - 61.0).abs() < 1.5, "{high:?}");
}

/// On the sequence, on the source of a clip that is selected, and in the source monitor; and
/// the keys that go from one to the next.
#[test]
fn markers_are_added_and_found() {
    let mut b = Bench::new();
    let source = SharedEdit::both().1;
    b.session.lock().source = Some(source.clone());
    b.film(0.0, 4.0);
    b.plain();
    let add = |b: &mut Bench, at: f64| {
        b.session.lock().go_to(s(at));
        b.action("edit.marker", json!({"what": "add"}));
    };
    let times = |b: &Bench, of: &str| -> Vec<f64> {
        let all = bae_edit::query::markers(&b.stage, &PrimPath::new(of).unwrap());
        all.iter().map(|m| m.time.as_seconds()).collect()
    };
    let cut = b.timeline().sequence.path;
    add(&mut b, 1.0);
    add(&mut b, 3.0);
    // The same place again is not a second one.
    add(&mut b, 3.0);
    assert_eq!(times(&b, cut.as_str()), [1.0, 3.0]);
    b.action("edit.go", json!({"to": "start"}));
    b.action("edit.marker", json!({"what": "next"}));
    b.action("edit.marker", json!({"what": "next"}));
    assert_eq!(b.session.lock().playhead(), s(3.0));
    b.action("edit.marker", json!({"what": "previous"}));
    assert_eq!(b.session.lock().playhead(), s(1.0));

    // The film is seen from its fourth second on; its picture and its sound are one source.
    b.click(at("V1", 2.0));
    add(&mut b, 2.0);
    assert_eq!(times(&b, "/film"), [6.0]);
    let clip = b.timeline().clips().next().unwrap().1.clone();
    let session = b.session.clone();
    let session = session.lock();
    let seen = crate::markers::on_clip(&session, &b.stage, &clip);
    assert_eq!(seen.iter().map(|m| m.at).collect::<Vec<_>>(), [s(2.0)]);
    drop(session);

    // One is dragged on the ruler, from under its point.
    b.session.lock().selected.clear();
    b.drag(pos2(ZERO + 100.0, 44.0), pos2(ZERO + 148.0, 44.0));
    assert_eq!(times(&b, cut.as_str()), [1.48, 3.0]);
    // It is the selected one.
    b.action("edit.marker", json!({"what": "clear"}));
    assert_eq!(times(&b, cut.as_str()), [3.0]);
    b.action("edit.marker", json!({"what": "clear_all"}));
    assert!(times(&b, cut.as_str()).is_empty());
    assert_eq!(times(&b, "/film"), [6.0]);
}

/// Dragged out of the Effects panel: an effect onto the clip under the pointer, or onto all that
/// are selected when that is one of them; a transition over the cut that is near, by where it is
/// let go. And the keys for the default ones.
#[test]
fn effects_and_transitions_are_dropped_on_clips() {
    use bae_ui_panels::effects::EffectDrag;
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut b = Bench::new();
    bae_motion::effect::register_effect_commands(&mut b.commands, app.registry());
    bae_ui::drag::install(&b.ctx);
    b.panel = TimelinePanel::new(b.session.clone()).with(crate::effects::Lists {
        effects: app.registry(),
        transitions: app.registry(),
        defs: app.registry(),
        infos: app.registry(),
    });
    b.film(0.0, 3.0);
    b.film(3.0, 6.0);
    b.plain();
    let drop = |b: &mut Bench, what: EffectDrag, to: Pos2| -> bool {
        egui::DragAndDrop::set_payload(&b.ctx, what);
        b.frame(vec![Event::PointerMoved(to)]);
        let taken = bae_ui::drag::accepted(&b.ctx);
        let release = b.button(to, false);
        b.frame(vec![release]);
        egui::DragAndDrop::clear_payload(&b.ctx);
        b.frame(Vec::new());
        taken
    };
    let effects = |b: &Bench| -> Vec<usize> {
        let t = b.timeline();
        let all = t.clips().map(|(_, c)| c.path.child("effects").unwrap());
        all.map(|p| b.stage.children(&p).len()).collect()
    };
    let blur = || EffectDrag::Effect("ADBE Echo".into());
    assert!(drop(&mut b, blur(), at("V1", 1.0)));
    assert_eq!(effects(&b), [1, 0, 0, 0]);
    // Not on a sound, nor beside the clips.
    assert!(!drop(&mut b, blur(), at("A1", 1.0)));
    assert!(!drop(&mut b, blur(), at("V2", 1.0)));
    b.action("edit.select_all", Value::Null);
    assert!(drop(&mut b, blur(), at("V1", 4.0)));
    assert_eq!(effects(&b), [2, 1, 0, 0]);

    let cut = |b: &Bench, kind: TrackKind| {
        let t = b.timeline();
        let mut all = t.tracks.iter().filter(|t| t.info.kind == kind);
        let own = all.next().unwrap().clips()[1].transition_in.clone();
        own.map(|t| {
            let frames = |t: Time| (t.as_seconds() * 25.0).round() as i64;
            (t.match_name, frames(t.before), frames(t.after))
        })
    };
    let push = || EffectDrag::Transition("AE_Impact_Dissolve".into());
    // (PR-EFFECTS-109 to 112.)
    for beside in [2.8, 3.2] {
        assert!(!drop(&mut b, push(), at("V1", beside)));
    }
    for (place, before, after) in [(3.0, 12, 13), (3.1, 0, 25), (2.9, 25, 0)] {
        assert!(drop(&mut b, push(), at("V1", place)));
        let is = Some(("AE_Impact_Dissolve".to_owned(), before, after));
        assert_eq!(cut(&b, TrackKind::Video), is);
    }
    assert!(!drop(&mut b, push(), at("A1", 3.0)));
    assert!(drop(
        &mut b,
        EffectDrag::Transition("Constant Gain".into()),
        at("A1", 3.0)
    ));
    assert_eq!(cut(&b, TrackKind::Audio).unwrap().0, "Constant Gain");
    while b.stage.undo(&b.author).is_some() && cut(&b, TrackKind::Video).is_some() {}

    // The keys: at the cut under the playhead.
    b.session.lock().selected.clear();
    b.session.lock().go_to(s(3.0));
    b.action("edit.transition", json!({"of": "video"}));
    assert_eq!(cut(&b, TrackKind::Video).unwrap().1, 12);
    assert_eq!(cut(&b, TrackKind::Audio), None);
    b.action("edit.transition", Value::Null);
    assert_eq!(cut(&b, TrackKind::Audio).unwrap().0, "Constant Power");
}

/// A transition is selected where it is drawn, below the names of the clips, and goes with the
/// key; above it the cut is taken hold of as ever.
#[test]
fn a_transition_is_picked_and_cleared() {
    let mut b = Bench::new();
    b.film(0.0, 3.0);
    b.film(3.0, 6.0);
    b.plain();
    let clip = b.timeline().tracks[0].clips()[1].path.clone();
    let made = b.run(
        "transition.add",
        json!({
            "ends": [{"clip": clip, "edge": "in"}], "duration": s(2.0),
            "match_name": "AE_Impact_Dissolve",
        }),
    );
    let path = PrimPath::new(made["transitions"][0].as_str().unwrap()).unwrap();
    b.frame(Vec::new());
    let low = at("V1", 2.6) + egui::vec2(0.0, 10.0);
    b.click(low);
    assert_eq!(b.session.lock().fade(), Some(&path));
    assert_eq!(b.selected(), 0);
    // Beside it the clip is.
    b.click(at("V1", 1.0) + egui::vec2(0.0, 10.0));
    assert_eq!(b.session.lock().fade(), None);
    assert_eq!(b.selected(), 2);
    // Above it the cut.
    b.click(at("V1", 3.03) - egui::vec2(0.0, 17.0));
    assert!(b.session.lock().points.is_some());
    b.click(low);
    b.action("edit.clear", Value::Null);
    let t = b.timeline();
    assert!(t.clip(&clip).unwrap().1.transition_in.is_none());
    assert_eq!(t.tracks[0].clips().len(), 2);
    b.frame(Vec::new());
    assert_eq!(b.session.lock().fade(), None);
}

/// Clips are cut and come back at the playhead, on the tracks that are targeted; the playhead is
/// behind them then. What is copied can be pasted again, and makes room where it is inserted.
#[test]
fn clips_are_cut_and_pasted() {
    let mut b = Bench::new();
    b.film(0.0, 3.0);
    b.film(3.0, 6.0);
    b.plain();
    let places = |b: &Bench, track: usize| -> Vec<(f64, f64)> {
        let t = b.timeline();
        let clips = t.tracks[track].clips().iter();
        clips
            .map(|c| (c.place.start().as_seconds(), c.place.end().as_seconds()))
            .collect()
    };
    b.action("edit.paste", Value::Null);
    assert_eq!(places(&b, 0), [(0.0, 3.0), (3.0, 6.0)]);
    b.click(at("V1", 1.0));
    b.action("edit.cut", Value::Null);
    assert_eq!(places(&b, 0), [(3.0, 6.0)]);
    b.session.lock().go_to(s(8.0));
    b.action("edit.paste", Value::Null);
    assert_eq!(places(&b, 0), [(3.0, 6.0), (8.0, 11.0)]);
    assert_eq!(b.session.lock().playhead(), s(11.0));
    b.session.lock().go_to(s(3.0));
    b.action("edit.paste", json!({"insert": true}));
    assert_eq!(places(&b, 0), [(3.0, 6.0), (6.0, 9.0), (11.0, 14.0)]);
    // Picture and sound came together.
    let audio = b
        .timeline()
        .tracks
        .iter()
        .position(|t| t.info.kind == TrackKind::Audio);
    assert_eq!(places(&b, audio.unwrap()), places(&b, 0));
}

/// PR-TIMELINE-036, 107, 110 and 117: only on the tracks that are targeted, and on all of them where
/// none is.
#[test]
fn what_is_targeted() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    b.plain();
    b.action("edit.target", json!({"of": "audio"}));
    b.session.lock().go_to(s(2.0));
    b.action("edit.select_at_playhead", Value::Null);
    assert_eq!(b.selected(), 1);
    b.action("edit.deselect_all", Value::Null);
    b.action("edit.add_edit", Value::Null);
    assert_eq!(b.picture(), ["V1 0-2@4 2-4@6", "A1 0-4@4"]);
    // The sound stays with the first half.
    let linked: Vec<usize> = {
        let t = b.timeline();
        let own = t.tracks.iter().find(|t| t.info.kind == TrackKind::Video);
        let own = own.unwrap().clips().iter();
        own.map(|c| t.linked(&c.path).len()).collect()
    };
    assert_eq!(linked, [2, 1]);
    assert!(b.stage.undo(&b.author).is_some());
    // (Once for all of them, once for none.)
    for _ in 0..2 {
        b.action("edit.target", json!({"of": "video"}));
    }
    assert!(b.session.lock().targets().is_empty());
    b.action("edit.add_edit", Value::Null);
    assert_eq!(b.picture(), ["V1 0-2@4 2-4@6", "A1 0-2@4 2-4@6"]);
    b.action("edit.select_at_playhead", Value::Null);
    assert_eq!(b.selected(), 2);
}

/// PR-TIMELINE-051 and 054: what was pasted is selected, and a transition over a cut came along only
/// with both clips of it.
#[test]
fn what_is_pasted() {
    let mut b = Bench::new();
    b.film(0.0, 3.0);
    b.film(3.0, 6.0);
    b.plain();
    let second = b.timeline().tracks[0].clips()[1].path.clone();
    b.run(
        "transition.add",
        json!({"ends": [{"clip": second, "edge": "in"}], "match_name": "AE_Impact_Dissolve", "duration": s(1.0)}),
    );
    b.session.lock().sync(&b.stage);
    let fades = |b: &Bench| -> usize {
        let t = b.timeline();
        let own = t.tracks[0].clips().iter();
        own.filter(|c| c.transition_in.is_some() || c.transition_out.is_some())
            .count()
    };
    assert_eq!(fades(&b), 1);
    for (clip, at_end, all) in [(4.5, 6.0, 1), (1.0, 9.0, 1)] {
        b.click(at("V1", clip));
        b.action("edit.copy", Value::Null);
        b.session.lock().go_to(s(at_end));
        b.action("edit.paste", Value::Null);
        b.session.lock().sync(&b.stage);
        assert_eq!(fades(&b), all);
        assert_eq!(b.session.lock().playhead(), s(at_end + 3.0));
        let t = b.timeline();
        let chosen = b.session.lock().chosen();
        assert_eq!(chosen.len(), 2);
        let starts = chosen.iter().map(|c| t.clip(c).unwrap().1.place.start());
        assert!(starts.into_iter().all(|start| start == s(at_end)));
    }
    b.action("edit.select_all", Value::Null);
    b.action("edit.copy", Value::Null);
    b.session.lock().go_to(s(12.0));
    b.action("edit.paste", Value::Null);
    assert_eq!(fades(&b), 2);
}

/// What a menu is about is selected when it opens: a clip with what it is linked with, unless it is
/// selected already, or an edit point.
#[test]
fn a_right_click_selects_what_it_is_on() {
    let mut b = Bench::new();
    b.film(0.0, 3.0);
    b.film(3.0, 6.0);
    b.plain();
    let right = |b: &mut Bench, at: Pos2| {
        b.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let (button, modifiers) = (PointerButton::Secondary, Modifiers::NONE);
            b.frame(vec![Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers,
            }]);
        }
        b.frame(Vec::new());
    };
    right(&mut b, at("V1", 1.0));
    assert_eq!(b.selected(), 2);
    // The menu is there, with its lines: a click beside it closes it, and does nothing else.
    assert!(egui::Popup::is_any_open(&b.ctx));
    let line = bae_ui::tr("Ripple Delete");
    assert!(b.words.iter().any(|w| w == line), "{:?}", b.words);
    b.action("edit.select_all", Value::Null);
    b.click(at("V1", 5.9));
    b.action("edit.select_all", Value::Null);
    right(&mut b, at("V1", 1.0));
    assert_eq!(b.selected(), 4);
    b.click(at("V1", 5.9));
    right(&mut b, at("V1", 3.03));
    assert!(b.session.lock().points.is_some());
    assert_eq!(b.selected(), 0);
}

/// A clip has its source's label until it gets one of its own; those of one label are found.
#[test]
fn labels_of_clips() {
    let mut b = Bench::new();
    b.film(0.0, 3.0);
    b.film(3.0, 6.0);
    b.plain();
    let labels = |b: &Bench| -> Vec<usize> {
        let t = b.timeline();
        let clips = t.tracks.iter().flat_map(|t| t.clips());
        clips.map(|c| query::label(&b.stage, c)).collect()
    };
    let of_source = labels(&b)[0];
    assert_eq!(labels(&b), [of_source; 4]);
    b.click(at("V1", 1.0));
    let violet = json!({"attr": "label", "to": 1});
    b.action("edit.clip_set", violet);
    assert_eq!(labels(&b), [1, of_source, 1, of_source]);
    let teal = bae_model::Value::Int(11);
    let teal = json!({"path": "/film", "attr": "label", "time": Time::ZERO, "value": teal});
    b.run("attr.set", teal);
    // (PR-PROJECT-124: those that are there keep theirs, a new one has the new.)
    assert_eq!(labels(&b), [1, of_source, 1, of_source]);
    b.film(6.0, 9.0);
    assert_eq!(labels(&b), [1, of_source, 11, 1, of_source, 11]);
    b.film(9.0, 12.0);
    b.click(at("V1", 7.0));
    b.action("edit.select_label_group", Value::Null);
    assert_eq!(b.selected(), 4);
    // (PR-PROJECT-174 and 176: whatever its label and part of the source.)
    b.click(at("V1", 1.0));
    b.action("edit.select_matching", Value::Null);
    assert_eq!(b.selected(), 8);
}

impl Bench {
    /// A dialog is opened, `set` typed into it, and OK pressed: what that runs is run.
    fn dialog(&mut self, id: &str, set: &[(&'static str, Said)]) -> Option<String> {
        let window = windows::tables().get(id).unwrap();
        let side = dialogs::Dialogs::new(self.session.clone());
        let mut requests = PanelRequests::default();
        let mut cx = PanelContext::new(
            &self.id,
            "Timeline",
            &self.stage,
            &self.author,
            &self.resources,
            &mut requests,
        );
        let mut values = Values::new();
        window.each(&mut |part| {
            values.extend(part.is.clone().map(|v| (part.id, v)));
        });
        side.opens(&cx, window, &mut values);
        for (control, value) in set {
            let part = window.part(control).unwrap();
            assert!(side.has(window, part), "{id} {control}");
            values.insert(part.id, value.clone());
            side.changed(&cx, window, part, &mut values);
        }
        let all = values.iter().map(|(id, v)| ((*id).to_owned(), v.json()));
        let done = side.runs(&cx, window, window.runs.unwrap(), all.collect())?;
        side.ran(&mut cx, &done);
        self.run(&done.id, done.params);
        self.session.lock().sync(&self.stage);
        Some(done.id)
    }
}

/// What they say is what the project has afterwards.
#[test]
fn dialogs_do_what_they_say() {
    let text = |t: &str| Said::Text(t.into());
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    // Nothing is selected: there is nothing to do it to.
    assert_eq!(b.dialog("pr.speed", &[]), None);
    b.click(at("V1", 1.0));
    // The duration follows from the speed, and the speed from the duration.
    b.dialog("pr.speed", &[("speed", Said::Number(200.0))])
        .unwrap();
    assert_eq!(b.picture(), ["V1 0-2@4", "A1 0-2@4"]);
    b.dialog("pr.speed", &[("duration", text("00:00:08:00"))])
        .unwrap();
    assert_eq!(b.picture(), ["V1 0-8@4", "A1 0-8@4"]);
    b.dialog("pr.speed", &[("speed", Said::Number(100.0))])
        .unwrap();
    b.dialog(
        "pr.gain",
        &[("how", text("set")), ("set", Said::Number(-6.0))],
    )
    .unwrap();
    b.dialog(
        "pr.gain",
        &[("how", text("adjust")), ("adjust", Said::Number(2.0))],
    )
    .unwrap();
    let gain = |b: &Bench, kind| {
        let t = b.timeline();
        let track = t.tracks.iter().find(|t| t.info.kind == kind).unwrap();
        let clip = b.stage.prim(&track.clips()[0].path).unwrap();
        clip.value("audio:gain").and_then(bae_model::Value::as_f64)
    };
    assert_eq!(gain(&b, TrackKind::Audio), Some(-4.0));
    assert_eq!(gain(&b, TrackKind::Video), None);

    let of = |b: &Bench, kind| {
        b.timeline()
            .tracks
            .iter()
            .filter(|t| t.info.kind == kind)
            .count()
    };
    let three = [("video", Said::Number(3.0)), ("video_at", text("0"))];
    b.dialog("pr.add_tracks", &three).unwrap();
    assert_eq!((of(&b, TrackKind::Video), of(&b, TrackKind::Audio)), (5, 3));
    // (They went below the others.)
    assert_eq!(b.picture()[0], "V4 0-4@4");
    b.dialog("pr.delete_tracks", &[("video", Said::On(true))])
        .unwrap();
    assert_eq!((of(&b, TrackKind::Video), of(&b, TrackKind::Audio)), (1, 3));

    b.dialog("pr.start_time", &[("start", text("01:00:00:00"))])
        .unwrap();
    assert_eq!(b.timeline().sequence.start_timecode, s(3600.0));
    let size = [("width", Said::Number(1080.0)), ("rate", text("29.97"))];
    b.dialog("pr.sequence_settings", &size).unwrap();
    let now = b.timeline().sequence;
    assert_eq!(
        (now.size[0], now.frame_rate.num, now.frame_rate.den),
        (1080, 30_000, 1001)
    );
    // A rate the list does not have stays when something else is changed.
    let rate = bae_model::FrameRate {
        num: 120_000,
        den: 1001,
    };
    let sequence = b.timeline().sequence.path.clone();
    let value = bae_model::Value::FrameRate(rate);
    let fast = json!({"path": sequence, "attr": "frame_rate", "value": value});
    b.run("attr.set", fast);
    b.session.lock().sync(&b.stage);
    b.dialog("pr.sequence_settings", &[("width", Said::Number(720.0))])
        .unwrap();
    let now = b.timeline().sequence;
    assert_eq!((now.size, now.frame_rate), ([720, 1080], rate));

    // A new one is the one that is shown.
    let uhd = [
        ("mode", text("uhd")),
        ("name", text("Second")),
        ("audio_tracks", Said::Number(1.0)),
    ];
    b.dialog("pr.new_sequence", &uhd).unwrap();
    let new = b.session.lock().active.clone().unwrap();
    assert_eq!(
        bae_edit::query::sequence(&b.stage, &new).unwrap().size,
        [3840, 2160]
    );
    assert_eq!(b.dialog("pr.new_sequence", &[("name", text("  "))]), None);
    // One of the presets says the size and the rate.
    let side = dialogs::Dialogs::new(b.session.clone());
    let window = windows::tables().get("pr.new_sequence").unwrap();
    let list = window.part("presets").unwrap();
    let mut requests = PanelRequests::default();
    let mut cx = PanelContext::new(
        &b.id,
        "Timeline",
        &b.stage,
        &b.author,
        &b.resources,
        &mut requests,
    );
    let mut values = Values::new();
    side.opens(&cx, window, &mut values);
    assert_eq!(side.rows(&cx, list, &values), 6 + 5);
    let open = Listed::Open {
        row: "UHD (4K)".into(),
        open: true,
    };
    side.listed(&mut cx, list, open, &mut values);
    assert_eq!(side.rows(&cx, list, &values), 6 + 5 + 5);
    let one = Listed::Select(vec!["UHD (4K) 50 fps".into()]);
    side.listed(&mut cx, list, one, &mut values);
    assert_eq!(values["width"], Said::Number(3840.0));
    assert_eq!(values["rate"], text("50"));
}

/// What several clips have several of is empty, and stays what it is for each of them.
#[test]
fn speeds_of_several_clips() {
    let text = |t: &str| Said::Text(t.into());
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    b.film(6.0, 10.0);
    b.plain();
    b.click(at("V1", 7.0));
    b.dialog("pr.speed", &[("speed", Said::Number(200.0))])
        .unwrap();
    let all = |b: &Bench| -> Vec<(f64, f64, bool)> {
        let t = b.timeline();
        let own = t.tracks[0].clips().iter().map(|c| c.place);
        own.map(|p| (p.speed, p.duration().as_seconds(), p.reverse))
            .collect()
    };
    assert_eq!(all(&b), [(100.0, 4.0, false), (200.0, 2.0, false)]);
    b.action("edit.select_all", Value::Null);
    let window = windows::tables().get("pr.speed").unwrap();
    let side = dialogs::Dialogs::new(b.session.clone());
    let mut requests = PanelRequests::default();
    let cx = PanelContext::new(
        &b.id,
        "Timeline",
        &b.stage,
        &b.author,
        &b.resources,
        &mut requests,
    );
    let mut values = Values::new();
    side.opens(&cx, window, &mut values);
    let empty = |id: &str| side.is_mixed(window, window.part(id).unwrap());
    assert!(empty("speed") && empty("duration") && !empty("reverse"));
    assert_eq!(values.get("speed"), None);
    b.dialog("pr.speed", &[("reverse", Said::On(true))])
        .unwrap();
    assert_eq!(all(&b), [(100.0, 4.0, true), (200.0, 2.0, true)]);
    b.dialog("pr.speed", &[("duration", text("00:00:01:00"))])
        .unwrap();
    assert_eq!(all(&b), [(400.0, 1.0, true), (400.0, 1.0, true)]);
}

/// After a jump the playhead is seen again, and who scrolls away from it is left alone.
#[test]
fn the_playhead_stays_in_sight() {
    let mut b = Bench::new();
    b.film(0.0, 16.0);
    b.plain();
    b.frame(Vec::new());
    let from = |b: &Bench| b.session.lock().view().unwrap().from.as_seconds();
    b.session.lock().go_to(s(5.0));
    b.frame(Vec::new());
    assert_eq!(from(&b), 0.0);
    b.action("edit.go", json!({"to": "end"}));
    b.frame(Vec::new());
    let left = from(&b);
    assert!(left > 6.0 && left < 16.0, "{left}");
    b.session.lock().view().unwrap().from = Time::ZERO;
    b.frame(Vec::new());
    assert_eq!(from(&b), 0.0);
    b.action("edit.go", json!({"to": "start"}));
    b.frame(Vec::new());
    assert_eq!(from(&b), 0.0);
}

/// A click on a gap selects it, and Delete closes it as far as the other tracks have room; behind
/// the last clip there is none.
#[test]
fn a_gap_is_picked_and_closed() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.film(4.0, 6.0);
    b.plain();
    b.click(at("V1", 3.0));
    assert_eq!(b.selected(), 0);
    let gap = b.session.lock().gap().map(|(_, g)| (g.start, g.end));
    assert_eq!(gap, Some((s(2.0), s(4.0))));
    b.action("edit.clear", Value::Null);
    assert_eq!(b.picture(), ["V1 0-2@4 2-4@4", "A1 0-2@4 2-4@4"]);
    assert!(b.stage.undo(&b.author).is_some());
    b.frame(Vec::new());
    b.click(at("V1", 7.0));
    assert!(b.session.lock().gap().is_none());
    b.session.lock().go_to(s(1.0));
    b.action("edit.go_to_gap", json!({"to": "next"}));
    assert_eq!(b.session.lock().playhead(), s(2.0));
    b.action("edit.close_gap", Value::Null);
    assert_eq!(b.picture()[0], "V1 0-2@4 2-4@4");
}

/// Where no sequence is open yet, what is dragged onto the timeline makes one and is in it.
#[test]
fn the_first_one_dropped_makes_a_sequence() {
    let mut b = Bench::new();
    bae_ui::drag::install(&b.ctx);
    let old = b.timeline().sequence.path;
    b.run("prim.delete", json!({ "path": old }));
    b.frame(Vec::new());
    assert!(b.session.lock().active.is_none());
    let to = pos2(600.0, 200.0);
    let film = PrimPath::new("/film").unwrap();
    egui::DragAndDrop::set_payload(&b.ctx, bae_ui::drag::ItemDrag(vec![film]));
    b.frame(vec![Event::PointerMoved(to)]);
    b.frame(Vec::new());
    assert!(bae_ui::drag::accepted(&b.ctx));
    let release = b.button(to, false);
    b.frame(vec![release]);
    b.frame(Vec::new());
    assert_eq!(b.picture(), ["V1 0-20@0", "A1 0-20@0"]);
    assert!(b.session.lock().active.is_some());
}
