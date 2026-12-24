//! Headless tests: panels run in an egui context without a window; the requests they
//! make are executed through the command registry the way the shell does.

use bae_app::{AppBuilder, Resources};
use bae_model::{AuthorId, CommandRegistry, DynCommand, PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_ui::{Invocation, Panel, PanelContext, PanelId, PanelKind, PanelRequests};
use egui::{Event, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use serde_json::json;

use crate::comp_effects::CompEffects;
use crate::session::SharedSession;
use crate::{CompositionViewer, ProjectPanel, TimelinePanel};

mod artwork;
mod artwork_ahead;
mod effects_in_use;
mod followed_frames;
mod footage_loops;
mod frame_rates;
mod layer_cache;
mod layer_panel;
mod playback_4k;
mod playback_expressions;
mod playback_movies;
mod playback_sequence;
mod playback_survey;
mod playback_worker;
mod says_why;
mod track_survey;
mod viewer_frames;

/// When a test gives up waiting for a picture: it only ends a hang. On a
/// software GPU the tests' work is done in turn, and what one test tracks
/// keeps the others' pictures waiting for over a minute.
pub(crate) fn hang_deadline() -> std::time::Instant {
    std::time::Instant::now() + Patience::<()>::LIMIT
}

/// Waiting on another thread for as long as it gets on, however slow the
/// machine: a software GPU on a busy one takes a minute for what takes a
/// second here. A wait fails when nothing has changed for [`Self::STALL`],
/// or when it goes round in circles for [`Self::LIMIT`].
pub(crate) struct Patience<P> {
    last: P,
    since: std::time::Instant,
    start: std::time::Instant,
}

impl<P: PartialEq + std::fmt::Debug> Patience<P> {
    const STALL: std::time::Duration = std::time::Duration::from_secs(120);
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(300);

    pub(crate) fn new(state: P) -> Self {
        let now = std::time::Instant::now();
        Self {
            last: state,
            since: now,
            start: now,
        }
    }

    /// `state` is how far it has got; `what` is waited for.
    #[track_caller]
    pub(crate) fn check(&mut self, state: P, what: impl std::fmt::Display) {
        if self.last != state {
            self.last = state;
            self.since = std::time::Instant::now();
        }
        let stalled = self.since.elapsed();
        assert!(
            stalled < Self::STALL && self.start.elapsed() < Self::LIMIT,
            "{what} did not come in {:?}, nothing happened for {stalled:?}: {:?}",
            self.start.elapsed(),
            self.last
        );
    }
}

/// The first contact also drives the primary pointer in egui-winit.
pub(crate) fn touch_pinch(center: Pos2) -> [Vec<Event>; 5] {
    use egui::TouchPhase::{End, Move, Start};

    let first = |distance: f32| center - vec2(distance, 0.0);
    let touch = |id: u64, phase, pos| Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(id),
        phase,
        pos,
        force: None,
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    [
        vec![
            touch(1, Start, first(40.0)),
            Event::PointerMoved(first(40.0)),
            button(first(40.0), true),
        ],
        vec![touch(2, Start, center + vec2(40.0, 0.0))],
        vec![
            touch(1, Move, first(60.0)),
            Event::PointerMoved(first(60.0)),
            touch(2, Move, center + vec2(60.0, 0.0)),
        ],
        vec![
            touch(2, End, center + vec2(60.0, 0.0)),
            touch(1, End, first(60.0)),
            button(first(60.0), false),
            Event::PointerGone,
        ],
        vec![],
    ]
}

struct Harness {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
    resources: Resources,
    ctx: egui::Context,
}

impl Harness {
    fn new() -> Self {
        // No test opens the browser, Finder or Explorer.
        bae_platform::record_launches();
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let mut resources = Resources::new();
        resources.insert(SharedSession::default());
        resources.insert(crate::SharedDialogs::default());
        Harness {
            stage: Stage::new(),
            reg,
            author: AuthorId::new("user:test").unwrap(),
            resources,
            ctx: bae_ui::testing::ctx_with_fonts(),
        }
    }

    fn session(&self) -> SharedSession {
        self.resources.get::<SharedSession>().unwrap().clone()
    }

    fn exec(&mut self, inv: &Invocation) {
        if inv.id == bae_ui::action::ids::REVERT_PREVIEW {
            self.stage.end_preview();
            return;
        }
        let params = if inv.params.is_null() {
            json!({})
        } else {
            inv.params.clone()
        };
        self.reg
            .execute(&mut self.stage, &self.author, &inv.id, params)
            .unwrap_or_else(|e| panic!("{}: {e}", inv.id));
    }

    fn run(&mut self, id: &str, params: serde_json::Value) -> serde_json::Value {
        self.reg
            .execute(&mut self.stage, &self.author, id, params)
            .unwrap()
            .output
    }

    /// One frame of `panel`; returns its requests.
    fn frame(&self, kind: &str, panel: &mut dyn Panel, events: Vec<Event>) -> PanelRequests {
        self.frame_mods(kind, panel, events, egui::Modifiers::NONE)
    }

    /// [`Harness::frame`] with `modifiers` held.
    fn frame_mods(
        &self,
        kind: &str,
        panel: &mut dyn Panel,
        events: Vec<Event>,
        modifiers: egui::Modifiers,
    ) -> PanelRequests {
        let mut requests = PanelRequests::default();
        let id = PanelId::new(kind);
        let mut events = events;
        events.insert(0, Event::ModifiersChanged(modifiers));
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        let stage = &self.stage;
        let author = &self.author;
        let resources = &self.resources;
        let mut out = self.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(&id, kind, stage, author, resources, &mut requests);
            cx.focused = true;
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        requests
    }

    /// One frame of `panel` with the accessibility tree on: its nodes'
    /// labels.
    fn labels(&self, kind: &str, panel: &mut dyn Panel) -> Vec<String> {
        self.ctx.enable_accesskit();
        let mut requests = PanelRequests::default();
        let id = PanelId::new(kind);
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(
                &id,
                kind,
                &self.stage,
                &self.author,
                &self.resources,
                &mut requests,
            );
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        out.platform_output
            .accesskit_update
            .map(|u| {
                u.nodes
                    .iter()
                    .filter_map(|(_, n)| n.label().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn dialogs(&self) -> crate::SharedDialogs {
        self.resources
            .get::<crate::SharedDialogs>()
            .unwrap()
            .clone()
    }

    /// One frame of the motion dialogs (as the workbench draws them after the
    /// dock); returns their requests.
    fn dialog_frame(&self, events: Vec<Event>) -> PanelRequests {
        use bae_ui::DialogHost as _;
        let mut requests = PanelRequests::default();
        let id = PanelId::new("dialog");
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(
                &id,
                "",
                &self.stage,
                &self.author,
                &self.resources,
                &mut requests,
            );
            crate::MotionDialogs.ui(ui.ctx(), &mut cx);
        });
        out.textures_delta.clear();
        requests
    }

    /// Composition Settings is open: press `k` (Enter = OK, Escape = Cancel)
    /// and return what OK asked for. Before that it may only preview.
    fn answer_dialog(&self, k: egui::Key) -> PanelRequests {
        assert!(self.dialogs().is_open(), "no dialog open");
        let first = self.dialog_frame(Vec::new());
        let preview = |i: &Invocation| i.params[bae_model::PREVIEW] == true;
        assert!(first.invocations.iter().all(preview), "{first:?}");
        self.dialog_frame(vec![key(k)])
    }

    /// New Composition through its dialog (Cmd+N, Enter): the requests.
    fn new_comp_requests(&self, panel: &mut dyn Panel) -> PanelRequests {
        let r = self.action(panel, Invocation::new(crate::actions::ids::NEW_COMP));
        assert!(r.invocations.is_empty(), "the dialog comes first");
        self.answer_dialog(egui::Key::Enter)
    }

    fn action(&self, panel: &mut dyn Panel, inv: Invocation) -> PanelRequests {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("timeline");
        let mut cx = PanelContext::new(
            &id,
            "Timeline",
            &self.stage,
            &self.author,
            &self.resources,
            &mut requests,
        );
        cx.focused = true;
        assert!(panel.on_action(&inv, &mut cx), "{} not handled", inv.id);
        requests
    }

    fn apply(&mut self, requests: PanelRequests) {
        for inv in &requests.invocations {
            self.exec(inv);
        }
    }

    fn comp_with_layers(&mut self) -> (PrimPath, PrimPath, PrimPath) {
        let comp = PrimPath::new(
            self.run("comp.create", json!({"width": 640, "height": 360}))["path"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        let solid = PrimPath::new(
            self.run(
                "layer.create",
                json!({"comp": comp, "kind": "solid", "color": [1.0, 0.0, 0.0, 1.0]}),
            )["path"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        let shape = PrimPath::new(
            self.run(
                "layer.create",
                json!({"comp": comp, "kind": "shape", "shape": "star", "size": [100, 100]}),
            )["path"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        self.session().lock().open_comp(&comp);
        (comp, solid, shape)
    }
}

fn pointer(events: &mut Vec<Event>, pos: Pos2, pressed: Option<bool>) {
    events.push(Event::PointerMoved(pos));
    if let Some(p) = pressed {
        events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: p,
            modifiers: Default::default(),
        });
    }
}

#[test]
fn preview_observes_edits_without_a_shell_history_log() {
    let mut h = Harness::new();
    let mut changes = crate::common::StageChanges::default();
    assert!(changes.sync(&h.stage, |_| panic!("new evaluator already has no plans")));
    assert!(!changes.sync(&h.stage, |_| panic!("steady frame invalidated")));
    let comp = h.run("comp.create", json!({"name": "Main"}));
    let mut edits = Vec::new();
    changes.sync(&h.stage, |event| edits.push(event.unwrap().origin));
    h.stage.undo(&h.author).unwrap();
    h.stage.redo(&h.author).unwrap();
    changes.sync(&h.stage, |event| edits.push(event.unwrap().origin));
    assert_eq!(
        edits,
        [
            bae_model::EventOrigin::Local,
            bae_model::EventOrigin::Undo,
            bae_model::EventOrigin::Redo
        ]
    );
    // An inactive panel can miss the entire retained history.
    for i in 0..65 {
        h.run(
            "attr.set",
            json!({"path":comp["path"],"attr":"name","value":Value::String(i.to_string())}),
        );
    }
    let mut missed = false;
    changes.sync(&h.stage, |event| missed = event.is_none());
    assert!(missed);
    let mut reset = false;
    changes.sync(&Stage::new(), |event| reset = event.is_none());
    assert!(reset);
}

#[test]
fn preview_follows_a_solid_color_change() {
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    let mut cache = crate::common::EvalCache::default();
    let color = |h: &Harness, cache: &mut crate::common::EvalCache| {
        let ec = cache
            .get(&h.stage)
            .evaluate_comp(&h.stage, &comp, Time::ZERO)
            .unwrap();
        let layer = ec.layers.iter().find(|l| l.path == solid).unwrap();
        match &layer.source {
            bae_anim::LayerSource::Asset { info, .. } => info.solid_color,
            _ => None,
        }
    };
    assert_eq!(color(&h, &mut cache), Some([1.0, 0.0, 0.0, 1.0]));
    // Solid Settings writes only the solid item, not the layer or comp.
    h.run(
        "solid.set_settings",
        json!({"target": solid, "color": [0.0, 0.0, 1.0, 1.0]}),
    );
    assert_eq!(color(&h, &mut cache), Some([0.0, 0.0, 1.0, 1.0]));
}

/// The panels whose values and switches change the project are the ones
/// drawn locked while it may only be read (`bae_ui::read_only`); views,
/// previews and renders are not.
#[test]
fn panels_that_change_the_project_are_marked() {
    let mut b = AppBuilder::new();
    b.add_module(bae_ui::UiModule)
        .add_module(crate::MotionUiModule);
    let mut app = b.build();
    let kinds = app.registry::<PanelKind>().snapshot();
    let edits = |id: &str| {
        kinds
            .entry(id)
            .unwrap_or_else(|| panic!("{id}"))
            .item()
            .edits_project
    };
    for id in [
        "timeline",
        "properties",
        "effect_controls",
        "essential_graphics",
        "character",
        "paragraph",
    ] {
        assert!(edits(id), "{id} changes the project");
    }
    for id in [
        "composition",
        "project",
        "preview",
        "render_queue",
        "info",
        "audio",
        "paint",
        "brushes",
    ] {
        assert!(!edits(id), "{id} is not locked");
    }
}

#[test]
fn module_registers_panels_shortcuts_and_commands() {
    let mut b = AppBuilder::new();
    b.add_module(bae_ui::UiModule)
        .add_module(crate::MotionUiModule);
    let mut app = b.build();
    assert!(
        app.registry::<dyn bae_gpu::WarmUp>()
            .contains("bae.media/audio-output")
    );
    let kinds = app.registry::<PanelKind>();
    for id in [
        "project",
        "composition",
        "timeline",
        "properties",
        "effect_controls",
        "preview",
        "audio",
    ] {
        let entry = kinds.snapshot();
        let e = entry.entry(id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(e.owner(), &bae_app::Owner::module("bae-ui-motion"), "{id}");
    }
    assert!(app.registry::<bae_ui::KeymapBindings>().contains("motion"));
    assert!(app.registry::<dyn DynCommand>().contains("layer.create"));
    assert!(app.resource::<SharedSession>().is_some());
}

/// Issue #114: two New Composition (or New Solid) in one frame, before either
/// command ran, get Comp 1 / Comp 2 and Solid 1 / Solid 2, and both are created.
#[test]
fn default_names_stay_unique_within_a_frame() {
    let mut h = Harness::new();
    let mut viewer = CompositionViewer::new(None);
    // Two actions in one frame (nothing applied in between), then applied.
    fn twice(h: &mut Harness, viewer: &mut CompositionViewer, inv: Invocation) -> Vec<String> {
        let a = h.action(viewer, inv.clone());
        let b = h.action(viewer, inv);
        let out = [&a, &b]
            .iter()
            .map(|r| r.invocations[0].params["name"].as_str().unwrap().to_owned())
            .collect();
        h.apply(a);
        h.apply(b);
        out
    }
    // New Composition asks first (Composition Settings); each OK names the
    // next comp.
    for n in 1..=2 {
        let r = h.new_comp_requests(&mut viewer);
        assert_eq!(r.invocations[0].params["name"], format!("Comp {n}"));
        h.apply(r);
        h.frame("composition", &mut viewer, Vec::new());
    }
    assert_eq!(query::comps(&h.stage).len(), 2);
    // New Solid asks first too (Solid Settings); layers made directly still
    // reserve their names within a frame.
    let null = || Invocation::with_params(crate::actions::ids::NEW_LAYER, json!({"kind": "null"}));
    let nulls = twice(&mut h, &mut viewer, null());
    assert_eq!(nulls, ["Null 1", "Null 2"]);
    h.frame("composition", &mut viewer, Vec::new());
    // Reservations end once the items exist: the next one continues the count.
    let next = h.action(&mut viewer, null());
    assert_eq!(next.invocations[0].params["name"], "Null 3");
}

#[test]
fn new_comp_and_layers_are_selected_once_created() {
    let mut h = Harness::new();
    let mut viewer = CompositionViewer::new(None);
    // Empty viewer offers "New Composition"; the action does the same: the
    // Composition Settings dialog, then OK creates the comp.
    let r = h.new_comp_requests(&mut viewer);
    assert_eq!(r.invocations[0].id, "comp.create");
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let comp = h.session().lock().active_comp.clone().expect("opened");
    assert_eq!(query::comp_info(&h.stage, &comp).unwrap().name, "Comp 1");

    let r = h.action(
        &mut viewer,
        Invocation::with_params(
            crate::actions::ids::NEW_LAYER,
            json!({"kind": "shape", "shape": "rect"}),
        ),
    );
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let sel = h.session().lock().selected_layers.clone();
    assert_eq!(sel.len(), 1);
    assert_eq!(query::display_name_of(&h.stage, &sel[0]), "Shape Layer 1");
}

#[test]
fn viewer_drag_moves_the_layer_in_one_step() {
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    // The solid covers the comp; the comp is centered in the viewer area.
    let center = pos2(640.0, 380.0);
    let mut evs = Vec::new();
    pointer(&mut evs, center + vec2(-120.0, -60.0), None);
    h.frame("composition", &mut viewer, evs);
    let mut evs = Vec::new();
    pointer(&mut evs, center + vec2(-120.0, -60.0), Some(true));
    h.frame("composition", &mut viewer, evs);
    for i in 1..=5 {
        let mut evs = Vec::new();
        pointer(
            &mut evs,
            center + vec2(-120.0 + 10.0 * i as f32, -60.0),
            None,
        );
        let r = h.frame("composition", &mut viewer, evs);
        assert!(r.invocations.is_empty(), "no command while dragging");
    }
    let mut evs = Vec::new();
    pointer(&mut evs, center + vec2(-70.0, -60.0), Some(false));
    let r = h.frame("composition", &mut viewer, evs);
    assert_eq!(h.session().lock().selected_layers.len(), 1);
    let moved = h.session().lock().selected_layers[0].clone();
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    assert_eq!(r.invocations[0].id, "attr.set_many");
    let before = query::static_value(&h.stage.prim(&moved).unwrap(), "transform:position");
    h.apply(r);
    let after = query::static_value(&h.stage.prim(&moved).unwrap(), "transform:position");
    let (Some(Value::Vec3(b)), Some(Value::Vec3(a))) = (before, after) else {
        panic!("positions");
    };
    assert!(
        a[0] > b[0] + 1.0 && (a[1] - b[1]).abs() < 1e-6,
        "{b:?} → {a:?}"
    );
    let _ = (comp, solid);
}

#[test]
fn shortcuts_turn_selection_into_commands() {
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let mut tl = TimelinePanel::default();
    let session = h.session();
    // Stopwatch on position at 0, then a value at 1 s → two keys.
    let info = query::comp_info(&h.stage, &comp).unwrap();
    h.run(
        "attr.set_animated",
        json!({"path": shape, "attr": "transform:position", "animated": true, "time": 0}),
    );
    session.lock().set_time(&info, Time::ONE_SECOND);
    h.run("attr.set_at", json!({"path": shape, "attr": "transform:position", "time": Time::ONE_SECOND, "value": {"type": "vec3", "value": [10.0, 10.0, 0.0]}}));
    // J / K jump between keyframes.
    session.lock().selected_layers = vec![shape.clone()];
    h.action(&mut tl, Invocation::new(crate::actions::ids::PREV_KEY));
    assert_eq!(session.lock().time(&comp), Time::ZERO);
    h.action(&mut tl, Invocation::new(crate::actions::ids::NEXT_KEY));
    assert_eq!(session.lock().time(&comp), Time::ONE_SECOND);
    // F9 on the selected keys.
    session.lock().selected_keys = vec![
        bae_motion::KeyRef::new(shape.clone(), "transform:position", Time::ZERO),
        bae_motion::KeyRef::new(shape.clone(), "transform:position", Time::ONE_SECOND),
    ];
    let r = h.action(
        &mut tl,
        Invocation::with_params(crate::actions::ids::EASE, json!({"mode": "easy_ease"})),
    );
    assert_eq!(r.invocations[0].id, "key.ease");
    h.apply(r);
    let spec = query::attr_spec(&h.stage, &shape, "transform:position").unwrap();
    assert!(
        spec.keyframes
            .values()
            .all(|k| k.interp_out == bae_model::Interpolation::Bezier)
    );
    // Copy / paste keys onto the solid at the current time.
    h.action(&mut tl, Invocation::new("edit.copy"));
    session.lock().selected_layers = vec![solid.clone()];
    session.lock().selected_keys.clear();
    session.lock().set_time(&info, Time::from_seconds(2.0));
    let r = h.action(&mut tl, Invocation::new("edit.paste"));
    h.apply(r);
    let pasted = query::attr_spec(&h.stage, &solid, "transform:position").unwrap();
    assert_eq!(pasted.keyframes.len(), 2);
    // Delete with keys selected deletes keys; with layers selected, layers.
    session.lock().selected_keys = vec![bae_motion::KeyRef::new(
        shape.clone(),
        "transform:position",
        Time::ZERO,
    )];
    let r = h.action(&mut tl, Invocation::new(crate::actions::ids::DELETE));
    assert_eq!(r.invocations[0].id, "key.delete");
    h.apply(r);
    session.lock().selected_layers = vec![solid.clone()];
    let r = h.action(&mut tl, Invocation::new(crate::actions::ids::DELETE));
    assert_eq!(r.invocations[0].id, "layer.delete");
    h.apply(r);
    assert!(!h.stage.has_prim(&solid));
    // Space plays, Space stops.
    h.action(&mut tl, Invocation::new(crate::actions::ids::PLAY));
    assert!(session.lock().is_playing());
    h.action(&mut tl, Invocation::new(crate::actions::ids::PLAY));
    assert!(!session.lock().is_playing());
    // P reveals position; P again hides it.
    session.lock().selected_layers = vec![shape.clone()];
    h.action(
        &mut tl,
        Invocation::with_params(
            crate::actions::ids::REVEAL,
            json!({"what": "transform:position"}),
        ),
    );
    assert!(session.lock().reveal.contains_key(&shape));
    h.action(
        &mut tl,
        Invocation::with_params(
            crate::actions::ids::REVEAL,
            json!({"what": "transform:position"}),
        ),
    );
    assert!(!session.lock().reveal.contains_key(&shape));
    // U, then Shift+T: Opacity joins the animated properties; again leaves.
    h.run(
        "attr.set_animated",
        json!({"path": shape, "attr": "transform:scale", "animated": true, "time": 0}),
    );
    let reveal = |h: &mut Harness, tl: &mut TimelinePanel, what: &str, add: bool| {
        h.action(
            tl,
            Invocation::with_params(
                crate::actions::ids::REVEAL,
                json!({"what": what, "add": add}),
            ),
        );
    };
    let shown = |session: &SharedSession| -> Vec<String> {
        match session.lock().reveal.get(&shape) {
            Some(crate::session::Reveal::Props(list)) => {
                list.iter().map(|(_, a)| a.clone()).collect()
            }
            other => panic!("{other:?}"),
        }
    };
    reveal(&mut h, &mut tl, "animation", false);
    assert_eq!(
        session.lock().reveal.get(&shape),
        Some(&crate::session::Reveal::Animated)
    );
    let animated = ["transform:position", "transform:scale"]
        .map(String::from)
        .to_vec();
    reveal(&mut h, &mut tl, "transform:opacity", true);
    assert_eq!(
        shown(&session),
        [&animated[..], &["transform:opacity".to_owned()]].concat()
    );
    reveal(&mut h, &mut tl, "transform:opacity", true);
    assert_eq!(shown(&session), animated);
    // SS: only the selected properties.
    session.lock().selected_props = vec![(shape.clone(), "transform:rotation".to_owned())];
    reveal(&mut h, &mut tl, "transform:scale", false);
    reveal(&mut h, &mut tl, "transform:scale", false);
    assert_eq!(shown(&session), ["transform:rotation"]);
}

#[test]
fn panels_render_a_project() {
    let mut h = Harness::new();
    let (_comp, _solid, shape) = h.comp_with_layers();
    h.run(
        "attr.set_animated",
        json!({"path": shape, "attr": "transform:scale", "animated": true, "time": 0}),
    );
    h.run(
        "attr.set_expression",
        json!({"path": shape, "attr": "transform:rotation", "source": "time * 10"}),
    );
    h.session()
        .lock()
        .reveal
        .insert(shape.clone(), crate::session::Reveal::Animated);
    let mut tl = TimelinePanel::default();
    let mut project = ProjectPanel::default();
    let mut viewer = CompositionViewer::new(None);
    let mut props = crate::PropertiesPanel::default();
    let mut fx = crate::EffectControlsPanel::default();
    let mut preview = crate::PreviewPanel::default();
    h.session().lock().selected_layers = vec![shape.clone()];
    for _ in 0..2 {
        assert!(
            h.frame("timeline", &mut tl, Vec::new())
                .invocations
                .is_empty()
        );
        assert!(
            h.frame("project", &mut project, Vec::new())
                .invocations
                .is_empty()
        );
        assert!(
            h.frame("composition", &mut viewer, Vec::new())
                .invocations
                .is_empty()
        );
        assert!(
            h.frame("properties", &mut props, Vec::new())
                .invocations
                .is_empty()
        );
        assert!(
            h.frame("effect_controls", &mut fx, Vec::new())
                .invocations
                .is_empty()
        );
        assert!(
            h.frame("preview", &mut preview, Vec::new())
                .invocations
                .is_empty()
        );
    }
    // The star's group picked in Layer Contents: Shape Properties and Shape
    // Transform for it.
    let group = h
        .stage
        .traverse()
        .into_iter()
        .find(|p| {
            p.as_str().starts_with(shape.as_str())
                && h.stage
                    .prim(p)
                    .is_some_and(|v| v.is_a(&bae_model::PrimType::SHAPE_GROUP))
        })
        .unwrap();
    h.session().lock().selected_groups = vec![format!("{shape}#{group}")];
    for _ in 0..2 {
        assert!(
            h.frame("properties", &mut props, Vec::new())
                .invocations
                .is_empty()
        );
    }
}

#[test]
fn every_english_ui_string_has_chinese() {
    // The language is process-global, so check the table instead of switching it.
    let zh = crate::i18n::all();
    for (_, en) in crate::actions::ACTIONS {
        assert!(zh.iter().any(|(e, _)| e == en), "missing zh for {en}");
    }
    assert!(zh.contains(&("Easy Ease", "缓动")));
    let mut seen = std::collections::HashSet::new();
    for (en, _) in zh {
        assert!(seen.insert(en), "duplicate {en}");
    }
}

#[test]
fn demo_project_builds_and_renders() {
    let mut h = Harness::new();
    for inv in crate::demo::steps() {
        h.exec(&inv);
    }
    crate::demo::open(&h.resources, &h.stage);
    let comp = h.session().lock().active_comp.clone().unwrap();
    assert_eq!(query::comp_layers(&h.stage, &comp).len(), 4);
    let e = bae_anim::evaluate_comp(&h.stage, &comp, Time::from_seconds(1.5)).unwrap();
    assert!(e.errors.is_empty(), "{:?}", e.errors);
    let mut tl = TimelinePanel::default();
    let mut viewer = CompositionViewer::new(None);
    h.frame("timeline", &mut tl, Vec::new());
    h.frame("composition", &mut viewer, Vec::new());
}

/// A value drag renders in the background (#593): the viewer shows the
/// newest finished live frame without rendering it on its own thread, and
/// its own target shows again once the drag ends.
#[test]
fn gpu_preview_renders_a_value_drag_in_the_background() {
    use bae_gpu::viewport::ViewportTextureRegistry;
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let registry = std::sync::Arc::new(ViewportTextureRegistry::new());
    let mut preview = crate::gpu_preview::GpuPreview::with(gpu, registry.clone());
    registry.set_display_handle(preview.viewport(), Some(7));
    let evaluated = bae_anim::evaluate_comp(&h.stage, &comp, Time::ZERO).unwrap();
    let shown = |registry: &ViewportTextureRegistry, preview: &crate::gpu_preview::GpuPreview| {
        registry
            .get(preview.viewport())
            .expect("published")
            .view
            .texture()
            .clone()
    };
    preview.frame(&h.resources, &h.stage, &evaluated, [1; 2], None, false);
    let own = shown(&registry, &preview);
    h.session().lock().scrub = Some(crate::session::Scrub {
        auto_key: false,
        path: solid.clone(),
        attr: "transform:opacity".into(),
        value: Value::Float(0.0),
        peers: Vec::new(),
        time: Time::ZERO,
        committed: None,
    });
    let deadline = crate::tests::hang_deadline();
    while shown(&registry, &preview) == own {
        assert!(std::time::Instant::now() < deadline, "no live frame");
        let image = preview.frame(&h.resources, &h.stage, &evaluated, [1; 2], None, false);
        assert!(
            image.is_some(),
            "the last frame stays while the live one renders"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.session().lock().scrub = None;
    preview.frame(&h.resources, &h.stage, &evaluated, [1; 2], None, false);
    assert_eq!(shown(&registry, &preview), own);
}

/// A viewer edit (a drag, a nudge, typing) renders on the live thread too:
/// the UI thread neither converts nor renders the comp while it lasts.
#[test]
fn gpu_preview_renders_viewer_edits_in_the_background() {
    use bae_gpu::viewport::ViewportTextureRegistry;
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let registry = std::sync::Arc::new(ViewportTextureRegistry::new());
    let mut preview = crate::gpu_preview::GpuPreview::with(gpu, registry.clone());
    registry.set_display_handle(preview.viewport(), Some(7));
    let evaluated = bae_anim::evaluate_comp(&h.stage, &comp, Time::ZERO).unwrap();
    let shown = |registry: &ViewportTextureRegistry, preview: &crate::gpu_preview::GpuPreview| {
        registry
            .get(preview.viewport())
            .expect("published")
            .view
            .texture()
            .clone()
    };
    preview.frame(&h.resources, &h.stage, &evaluated, [1; 2], None, false);
    let own = shown(&registry, &preview);
    // The dragged layer, as the viewer applies the drag to the evaluated comp.
    let mut dragged = evaluated.clone();
    dragged
        .layers
        .iter_mut()
        .find(|l| l.path == solid)
        .unwrap()
        .opacity = 0.0;
    let deadline = crate::tests::hang_deadline();
    let mut input = true;
    while shown(&registry, &preview) == own {
        assert!(std::time::Instant::now() < deadline, "no live frame");
        preview.live_edit = Some(std::mem::take(&mut input));
        let image = preview.frame(&h.resources, &h.stage, &dragged, [1; 2], None, false);
        assert!(
            image.is_some(),
            "the last frame stays while the edit renders"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    preview.frame(&h.resources, &h.stage, &evaluated, [1; 2], None, false);
    assert_eq!(shown(&registry, &preview), own);
}

/// During a value drag the sampleImage reads run on the live renderer's thread
/// too: the viewer keeps the last frame, the samples arrive, then the live
/// frame (with the sampled value) shows.
#[test]
fn value_drag_reads_samples_on_the_live_thread() {
    use bae_gpu::viewport::ViewportTextureRegistry;
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let name = query::display_name_of(&h.stage, &solid);
    h.run(
        "attr.set_expression",
        json!({"path": shape, "attr": "transform:rotation",
               "source": format!("thisComp.layer(\"{name}\").sampleImage([2, 2])[3] * 90")}),
    );
    // A history log as in the app: without one every frame counts as an edit
    // (which drops compiled comps and samples).
    h.resources
        .insert(std::sync::Arc::new(bae_ui::history::HistoryLog::new()));
    let registry = std::sync::Arc::new(ViewportTextureRegistry::new());
    let mut preview = crate::gpu_preview::GpuPreview::with(gpu, registry.clone());
    registry.set_display_handle(preview.viewport(), Some(7));
    let mut eval = bae_anim::Evaluator::new();
    eval.set_image_samples(Some(preview.samples().clone()));
    h.session().lock().scrub = Some(crate::session::Scrub {
        auto_key: false,
        path: solid.clone(),
        attr: "transform:opacity".into(),
        value: Value::Float(50.0),
        peers: Vec::new(),
        time: Time::ZERO,
        committed: None,
    });
    let rotation = |eval: &mut bae_anim::Evaluator, h: &Harness| {
        let overrides = h
            .session()
            .lock()
            .scrub
            .as_ref()
            .map(|s| s.overrides(&h.stage))
            .unwrap_or_default();
        eval.set_overrides(overrides);
        let ec = eval.evaluate_comp(&h.stage, &comp, Time::ZERO).unwrap();
        let r = ec.layer(&shape).unwrap().transform.rotation.z;
        (ec, r)
    };
    let deadline = crate::tests::hang_deadline();
    loop {
        let (ec, r) = rotation(&mut eval, &h);
        preview.frame(&h.resources, &h.stage, &ec, [1; 2], None, false);
        // The solid is opaque where it is sampled: 1 × 90 once read back.
        if !preview.samples().is_waiting() && (r - 90.0).abs() < 1e-3 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "samples never arrived ({r})"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!preview.waiting_for_samples() || preview.samples().is_waiting());
    h.session().lock().scrub = None;
}

/// The viewer's GPU path: 04's renderer draws the comp, the 8-bit texture is
/// published, and the viewer gets the egui handle the shell set.
#[test]
fn gpu_preview_publishes_the_rendered_comp() {
    use bae_gpu::viewport::ViewportTextureRegistry;
    use bae_gpu::wgpu;
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    eprintln!(
        "adapter: {} ({:?})",
        gpu.adapter_info().name,
        gpu.adapter_info().device_type
    );
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    // A mask produces a per-layer render pass even when solids batch together.
    h.run(
        "mask.create",
        json!({"layer":solid,"kind":"rect","position":[320.0,180.0],"size":[640.0,360.0]}),
    );
    let registry = std::sync::Arc::new(ViewportTextureRegistry::new());
    let mut preview = crate::gpu_preview::GpuPreview::with(gpu, registry.clone());
    let evaluated = bae_anim::evaluate_comp(&h.stage, &comp, Time::ZERO).unwrap();
    // No display handle until the shell registers the texture.
    assert!(
        preview
            .frame(&h.resources, &h.stage, &evaluated, [1; 2], None, false)
            .is_none()
    );
    let published = registry.get(preview.viewport()).expect("published");
    assert_eq!(published.size, [640, 360]);
    assert_eq!(published.format, wgpu::TextureFormat::Rgba8Unorm);
    registry.set_display_handle(preview.viewport(), Some(7));
    let img = preview
        .frame(&h.resources, &h.stage, &evaluated, [1; 2], None, false)
        .expect("image");
    assert_eq!(img.handle, 7);
    assert_eq!(
        (img.rect.x1 - img.rect.x0, img.rect.y1 - img.rect.y0),
        (640, 360)
    );
    // Half resolution publishes a half-size texture.
    preview.frame(&h.resources, &h.stage, &evaluated, [2; 2], None, true);
    let samples = h.session().lock().layer_times.clone();
    assert!(samples.contains_key(&solid));
    preview.frame(&h.resources, &h.stage, &evaluated, [1; 2], None, true);
    assert_eq!(h.session().lock().layer_times, samples);
    preview.frame(&h.resources, &h.stage, &evaluated, [2; 2], None, true);
    assert_eq!(registry.get(preview.viewport()).unwrap().size, [320, 180]);
    // The pixels: the full-comp red solid shows where the star is not.
    let mut anim = bae_render::AnimEvaluator::new(None);
    let rc = anim.convert(&h.stage, &evaluated, 0).unwrap();
    let frame = preview
        .renderer()
        .render_frame(&rc, &bae_render::RenderRequest::full())
        .unwrap();
    let pixels = preview
        .renderer()
        .read_rgba8(&frame, bae_render::OutputAlpha::Premultiplied)
        .unwrap();
    let px = pixels.pixel(10, 10);
    assert!(
        px[0] >= 250 && px[1] <= 3 && px[2] <= 3 && px[3] >= 250,
        "{px:?}"
    );
    // #727: the Info panel's pixel reads back asynchronously; while a new
    // texel is pending the previous reading stands in (no empty RGBA).
    let ctx = egui::Context::default();
    let device = bae_gpu::testing::shared_context().expect("context");
    let mut read = None;
    for _ in 0..100 {
        read = preview.pixel([20.0, 20.0], &ctx);
        if read.is_some() {
            break;
        }
        // Slow adapters (WARP on CI) finish the readback only when waited on.
        let _ = device
            .device()
            .poll(bae_gpu::wgpu::PollType::wait_indefinitely());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let first = read.expect("the first pixel arrives");
    assert_eq!(
        preview.pixel([30.0, 30.0], &ctx),
        Some(first),
        "pending: last reading"
    );
    // Playback recycles textures: a new frame in the texture of the one shown
    // before is read again, not answered from the old reading.
    let target = bae_render::OutputTarget::new(device.device(), [4, 4]);
    let texture = target.view().texture().clone();
    let rect = bae_render::IRect::new(0, 0, 4, 4);
    let fill = |rgba: [u8; 4]| {
        let region = bae_gpu::transfer::TextureRegion::full(&texture);
        bae_gpu::transfer::upload_texture(&device, &texture, region, &rgba.repeat(16)).unwrap();
    };
    let wait = |preview: &mut crate::gpu_preview::GpuPreview, want: [u8; 4]| {
        let mut got = None;
        for _ in 0..200 {
            got = preview.pixel([1.0, 1.0], &ctx);
            if got == Some(want) {
                break;
            }
            let _ = device
                .device()
                .poll(bae_gpu::wgpu::PollType::wait_indefinitely());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        got
    };
    for (n, colour) in [[0, 255, 0, 255], [0, 0, 255, 255]].into_iter().enumerate() {
        fill(colour);
        preview.show_cached(crate::playback::ShownFrame {
            texture: texture.clone(),
            rect,
            hold: std::sync::Arc::new(n),
        });
        assert_eq!(wait(&mut preview, colour), Some(colour), "frame {n}");
    }
    let id = preview.viewport();
    drop(preview);
    assert!(registry.get(id).is_none(), "removed on drop");
}

/// The menu bar the motion module registers, as the shell builds it.
fn motion_menu_tree() -> bae_ui::MenuTree {
    let mut b = AppBuilder::new();
    b.add_module(bae_ui::UiModule)
        .add_module(crate::MotionUiModule);
    let mut app = b.build();
    let tree = bae_ui::menu::build_menus_localized(
        &app.registry::<bae_ui::MenuItemSpec>().snapshot(),
        "motion",
        &|t| t.to_owned(),
    );
    assert!(tree.conflicts.is_empty(), "{:?}", tree.conflicts);
    tree
}

/// `Top > Sub > Title` lines of a menu tree (`---` separators, `▸` submenus).
fn menu_lines(tree: &bae_ui::MenuTree) -> Vec<String> {
    use bae_ui::menu::MenuEntry;
    fn walk(prefix: &str, entries: &[MenuEntry], out: &mut Vec<String>) {
        for e in entries {
            match e {
                MenuEntry::Item { spec, .. } => out.push(format!("{prefix} > {}", spec.title)),
                MenuEntry::Separator => out.push(format!("{prefix} > ---")),
                MenuEntry::Submenu { title, entries } => {
                    out.push(format!("{prefix} > {title} ▸"));
                    walk(&format!("{prefix} > {title}"), entries, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    for (top, entries) in &tree.menus {
        out.push(format!("{top} ▸"));
        walk(top, entries, &mut out);
    }
    out
}

/// The same lines from the catalog for this platform: run-time list
/// placeholders are not shown, so separators around them fold away; the
/// entries AE sorts by name are in English alphabetical order (the catalog
/// lists them in the order of AE's Chinese menu).
fn catalog_lines() -> Vec<String> {
    use crate::catalog::{EFFECT_CATEGORIES, MAC_APP_MENU, MENUS, Node, Status};
    fn walk(prefix: &str, nodes: &[Node], out: &mut Vec<String>) {
        let mut level: Vec<String> = Vec::new();
        // Start of the current run of sorted items in `level`.
        let mut run: Option<usize> = None;
        let sort_run = |level: &mut Vec<String>, run: &mut Option<usize>| {
            if let Some(start) = run.take() {
                level[start..].sort();
            }
        };
        for n in nodes {
            match n {
                Node::Item(it) if it.platform.current() && it.status != Status::Dynamic => {
                    if it.sorted {
                        run.get_or_insert(level.len());
                    } else {
                        sort_run(&mut level, &mut run);
                    }
                    level.push(format!(
                        "{prefix} > {}",
                        crate::catalog::shown_title(it.title)
                    ));
                }
                Node::Separator => {
                    sort_run(&mut level, &mut run);
                    level.push(format!("{prefix} > ---"));
                }
                Node::Submenu(sub) if sub.platform.current() => {
                    sort_run(&mut level, &mut run);
                    level.push(format!("{prefix} > {} ▸", sub.title));
                    let mut inner = Vec::new();
                    if sub.title == "Layer Styles" {
                        let path = format!("{prefix} > {}", sub.title);
                        // Both captured menu bars have an empty dynamic submenu.
                        // The layer context-menu capture supplies its populated order.
                        for title in [
                            "Convert to Editable Styles",
                            "Show All",
                            "Remove All",
                            "---",
                            "Blending Options",
                            "Drop Shadow",
                            "Inner Shadow",
                            "Outer Glow",
                            "Inner Glow",
                            "Bevel and Emboss",
                            "Satin",
                            "Color Overlay",
                            "Gradient Overlay",
                            "Stroke",
                        ] {
                            inner.push(format!("{path} > {title}"));
                        }
                    } else {
                        walk(
                            &format!("{prefix} > {}", sub.title),
                            sub.children,
                            &mut inner,
                        );
                    }
                    level.extend(inner);
                }
                Node::Effects => {
                    // Each category lists AE's effects by name (crate::effects).
                    for c in EFFECT_CATEGORIES {
                        level.push(format!("{prefix} > {c} ▸"));
                        let mut names: Vec<&str> = crate::effects::directory()
                            .iter()
                            .filter(|e| e.category == *c)
                            .map(|e| e.name)
                            .collect();
                        names.sort_unstable();
                        level.extend(names.iter().map(|n| format!("{prefix} > {c} > {n}")));
                    }
                }
                _ => {}
            }
        }
        sort_run(&mut level, &mut run);
        // Fold separators that no longer separate anything at this level.
        let sep = format!("{prefix} > ---");
        let child = format!("{prefix} > ");
        let own = |l: &String| l.starts_with(&child) && !l[child.len()..].contains(" > ");
        let mut folded: Vec<String> = Vec::new();
        for l in level {
            if l == sep {
                let last_own = folded.iter().rev().find(|l| own(l));
                if last_own.is_none_or(|l| *l == sep) {
                    continue;
                }
            }
            folded.push(l);
        }
        while let Some(i) = folded.iter().rposition(&own) {
            if folded[i] != sep {
                break;
            }
            folded.remove(i);
        }
        out.extend(folded);
    }
    let mut out = Vec::new();
    let app = cfg!(target_os = "macos").then_some(("App", MAC_APP_MENU));
    for (top, nodes) in app.into_iter().chain(MENUS.iter().copied()) {
        out.push(format!("{top} ▸"));
        walk(top, nodes, &mut out);
    }
    out
}

/// The menu bar is AE 26's, entry by entry: top-level menus, submenus, order and
/// separators as in the catalog (which a catalog test checks against AE's
/// `menus.json`). A change that drops, adds or moves an entry fails here.
#[test]
fn menu_bar_follows_the_ae_catalog() {
    let tree = motion_menu_tree();
    let tops: Vec<&str> = tree.menus.iter().map(|(t, _)| t.as_str()).collect();
    let mut expect = vec![
        "File",
        "Edit",
        "Composition",
        "Layer",
        "Effect",
        "Animation",
        "View",
        "Window",
        "Help",
    ];
    if cfg!(target_os = "macos") {
        expect.insert(0, "App");
    }
    assert_eq!(tops, expect);
    let built = menu_lines(&tree);
    let mut wanted = catalog_lines();
    let install = wanted
        .iter()
        .position(|line| line == "File > Scripts > Install ScriptUI Panel...")
        .unwrap();
    wanted.insert(install, "File > Scripts > Open Script Editor...".to_owned());
    let first_diff = built
        .iter()
        .zip(&wanted)
        .position(|(a, b)| a != b)
        .unwrap_or(built.len().min(wanted.len()));
    assert_eq!(
        built.len(),
        wanted.len(),
        "first difference at {first_diff}: {:?} vs {:?}",
        built.get(first_diff),
        wanted.get(first_diff)
    );
    assert_eq!(built, wanted, "first difference at line {first_diff}");
    // Spot checks of the AE layout.
    let has = |line: &str| built.iter().any(|l| l == line);
    assert!(has("Layer > New > Solid..."));
    assert!(has("Edit > History ▸"), "empty AE submenus stay");
    assert!(has("Effect > Blur & Sharpen ▸"));
    assert_eq!(
        cfg!(target_os = "macos"),
        has("App > Settings > Startup & Repair..."),
        "macOS: Settings in the application menu"
    );
    assert_eq!(
        !cfg!(target_os = "macos"),
        has("Edit > Preferences > Startup & Repair..."),
        "Windows: Edit > Preferences"
    );
    assert_eq!(!cfg!(target_os = "macos"), has("File > Exit"));
    assert_eq!(!cfg!(target_os = "macos"), has("Help > About BAE..."));
}

/// Menu items show the shortcut bound to the same invocation; the global
/// handler runs them with no motion panel focused.
#[test]
fn menus_and_global_handler() {
    use bae_ui::ActionHandler;
    use bae_ui::menu::MenuContext;
    let tree = motion_menu_tree();
    let item = |id: &str| {
        tree.items()
            .into_iter()
            .find(|(i, _)| *i == id)
            .unwrap_or_else(|| panic!("no menu item {id}"))
            .1
            .clone()
    };
    let mut keymap = bae_ui::presets::ae_keymap();
    keymap.bindings.extend(crate::actions::bindings().bindings);
    let shortcut = |id: &str| {
        keymap
            .chord_for_invocation(&item(id).invocation())
            .map(|c| c.to_string())
    };
    assert_eq!(shortcut("motion.composition.new").as_deref(), Some("Cmd+N"));
    assert_eq!(shortcut("motion.layer.new.solid").as_deref(), Some("Cmd+Y"));
    assert_eq!(
        shortcut("motion.layer.new.null").as_deref(),
        Some("Cmd+Alt+Shift+Y")
    );
    assert_eq!(shortcut("motion.animation.ease").as_deref(), Some("F9"));
    assert_eq!(shortcut("motion.layer.new.shape"), None);

    // Enabled state follows the session.
    let mut h = Harness::new();
    let solid_item = item("motion.layer.new.solid");
    let new_comp = item("motion.composition.new");
    {
        let cx = MenuContext::new(&h.stage, &h.resources, "motion");
        assert!(!solid_item.is_enabled(&cx), "no comp yet");
        assert!(new_comp.is_enabled(&cx));
    }
    // The handler runs a menu item with a non-motion panel focused.
    let handler = crate::menus::MotionActions;
    assert!(handler.actions().iter().any(|a| a == "motion.new_layer"));
    let run = |h: &mut Harness, inv: Invocation| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("history");
        let mut cx = PanelContext::new(
            &id,
            "History",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        assert!(handler.handle(&inv, &mut cx));
        h.apply(requests);
        h.frame("history", &mut NoopPanel, Vec::new());
    };
    run(&mut h, new_comp.invocation());
    let ok = h.answer_dialog(egui::Key::Enter);
    h.apply(ok);
    h.frame("history", &mut NoopPanel, Vec::new());
    let comp = h.session().lock().active_comp.clone().expect("comp opened");
    {
        let cx = MenuContext::new(&h.stage, &h.resources, "motion");
        assert!(solid_item.is_enabled(&cx));
    }
    // Layer ▸ New ▸ Solid... opens Solid Settings; OK creates the solid.
    run(&mut h, solid_item.invocation());
    let ok = h.answer_dialog(egui::Key::Enter);
    h.apply(ok);
    assert_eq!(query::comp_layers(&h.stage, &comp).len(), 1);
}

/// AE's greying: items need an open comp, selected layers or selected
/// keyframes; items whose command no module handles stay greyed; Window and
/// Workspace items show check marks.
#[test]
fn menu_items_grey_and_check_like_ae() {
    use bae_ui::menu::MenuContext;
    let tree = motion_menu_tree();
    let item = |id: &str| {
        tree.items()
            .into_iter()
            .find(|(i, _)| *i == id)
            .unwrap_or_else(|| panic!("no menu item {id}"))
            .1
            .clone()
    };
    let ids = [
        "motion.composition.new",
        "motion.layer.new.solid",
        "motion.composition.trim",
        "motion.edit.duplicate",
        "motion.layer.arrange.front",
        "motion.animation.ease",
        "menu.edit.copy",
        "menu.layer.markers.lock_markers",
        "menu.layer.markers.update_markers_from_source",
        "menu.view.show_grid",
        "shell.file.save",
    ];
    let mut h = Harness::new();
    let handled: std::collections::HashSet<String> =
        ["motion.layer.update_markers_from_source".to_owned()].into();
    let enabled = |h: &Harness, handled: Option<&std::collections::HashSet<String>>| {
        let mut cx = MenuContext::new(&h.stage, &h.resources, "motion");
        if let Some(a) = handled {
            cx = cx.with_actions(a);
        }
        ids.iter()
            .filter(|id| item(id).is_enabled(&cx))
            .copied()
            .collect::<Vec<_>>()
    };
    // Nothing open: only what needs nothing.
    assert_eq!(
        enabled(&h, None),
        ["motion.composition.new", "shell.file.save"]
    );
    // A comp, nothing selected (View ▸ Show Grid needs a comp).
    let (_comp, solid, _shape) = h.comp_with_layers();
    h.session().lock().selected_layers.clear();
    assert_eq!(
        enabled(&h, None),
        [
            "motion.composition.new",
            "motion.layer.new.solid",
            "motion.composition.trim",
            "menu.view.show_grid",
            "shell.file.save"
        ]
    );
    // A selected layer: layer commands too (Lock Markers among them; Update
    // Markers From Source, the solid has a source).
    h.session().lock().selected_layers = vec![solid.clone()];
    let layer_cmds = [
        "motion.composition.new",
        "motion.layer.new.solid",
        "motion.composition.trim",
        "motion.edit.duplicate",
        "motion.layer.arrange.front",
        "menu.edit.copy",
        "menu.layer.markers.lock_markers",
        "menu.layer.markers.update_markers_from_source",
        "menu.view.show_grid",
        "shell.file.save",
    ];
    assert_eq!(enabled(&h, None), layer_cmds);
    assert_eq!(enabled(&h, Some(&handled)), layer_cmds);
    // Selected keyframes: the keyframe assistants.
    h.session().lock().selected_layers.clear();
    h.session().lock().selected_keys = vec![bae_motion::KeyRef {
        path: solid.clone(),
        attr: "transform:opacity".into(),
        time: Time::ZERO,
    }];
    let keys = enabled(&h, None);
    assert!(keys.contains(&"motion.animation.ease"), "{keys:?}");
    assert!(keys.contains(&"menu.edit.copy"));
    assert!(!keys.contains(&"motion.edit.duplicate"));

    // Check marks: open panels and the active workspace.
    let open = [PanelId::new("project")];
    let cx = MenuContext::new(&h.stage, &h.resources, "motion").with_open_panels(&open);
    let project = item("shell.window.project");
    assert!(project.is_checkable() && project.is_checked(&cx));
    assert!(!item("shell.window.timeline").is_checked(&cx));
    let default = item("menu.window.workspace.default");
    assert!(default.is_checked(&cx));
    assert!(!item("menu.window.workspace.review").is_checked(&cx));
    assert!(!item("motion.layer.new.solid").is_checkable());
}

struct NoopPanel;

impl Panel for NoopPanel {
    fn ui(&mut self, _ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        // Like every motion panel: resolve pending selections once per frame.
        crate::common::session(cx.resources).lock().sync(cx.stage);
    }
}

/// Every menu title (items and submenus) has a Chinese name.
#[test]
fn every_menu_title_has_chinese() {
    bae_ui::i18n::register(&crate::i18n::all());
    bae_ui::i18n::register(crate::catalog::MENU_ZH);
    let mut missing = std::collections::BTreeSet::new();
    let mut check = |t: &str| {
        if bae_ui::i18n::translation(t).is_none() {
            missing.insert(t.to_owned());
        }
    };
    for (path, item) in crate::catalog::menu_items() {
        for t in path.iter().skip(1) {
            check(t);
        }
        if item.status != crate::catalog::Status::Dynamic {
            check(item.title);
        }
    }
    for (top, _) in crate::catalog::MENUS {
        check(top);
    }
    for c in crate::catalog::EFFECT_CATEGORIES {
        check(c);
    }
    assert!(missing.is_empty(), "missing Chinese for {missing:?}");
}

fn key(k: egui::Key) -> Event {
    Event::Key {
        key: k,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }
}

fn renamed_to(r: &PanelRequests) -> Option<String> {
    r.invocations
        .iter()
        .find(|i| i.id == "attr.set" && i.params["attr"] == "name")
        .and_then(|i| i.params["value"]["value"].as_str().map(str::to_owned))
}

/// AE: Enter commits a rename, clicking elsewhere commits, Esc cancels.
#[test]
fn timeline_and_project_rename_commit_on_enter_and_click_away() {
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    let mut tl = TimelinePanel::default();
    // Enter commits; the field opens with the whole name selected (AE), so
    // typing replaces it.
    tl.start_rename(solid.clone(), "Bg");
    h.frame("timeline", &mut tl, Vec::new());
    h.frame("timeline", &mut tl, vec![Event::Text("X".into())]);
    let r = h.frame("timeline", &mut tl, vec![key(egui::Key::Enter)]);
    assert_eq!(renamed_to(&r).as_deref(), Some("X"), "{:?}", r.invocations);
    assert!(
        h.frame("timeline", &mut tl, Vec::new())
            .invocations
            .is_empty(),
        "rename ended"
    );
    // Clicking elsewhere commits.
    tl.start_rename(solid.clone(), "Away");
    h.frame("timeline", &mut tl, Vec::new());
    h.frame("timeline", &mut tl, Vec::new());
    let far = pos2(1200.0, 780.0);
    let mut evs = Vec::new();
    pointer(&mut evs, far, Some(true));
    h.frame("timeline", &mut tl, evs);
    let mut evs = Vec::new();
    pointer(&mut evs, far, Some(false));
    let r = h.frame("timeline", &mut tl, evs);
    let r2 = h.frame("timeline", &mut tl, Vec::new());
    let name = renamed_to(&r).or_else(|| renamed_to(&r2));
    assert_eq!(name.as_deref(), Some("Away"));
    // Escape cancels.
    tl.start_rename(solid.clone(), "Nope");
    h.frame("timeline", &mut tl, Vec::new());
    h.frame("timeline", &mut tl, Vec::new());
    let r = h.frame("timeline", &mut tl, vec![key(egui::Key::Escape)]);
    assert_eq!(renamed_to(&r), None);
    assert!(
        h.frame("timeline", &mut tl, vec![key(egui::Key::Enter)])
            .invocations
            .is_empty()
    );

    // Project panel: Enter commits once and does not reopen the field.
    let mut project = ProjectPanel::default();
    h.session().lock().selected_items = vec![comp.clone()];
    project.start_rename(comp.clone(), "Main Comp");
    h.frame("project", &mut project, Vec::new());
    let r = h.frame("project", &mut project, vec![key(egui::Key::Enter)]);
    assert_eq!(renamed_to(&r).as_deref(), Some("Main Comp"));
    assert!(
        h.frame("project", &mut project, vec![Event::Text("z".into())])
            .invocations
            .is_empty()
    );
    let r = h.frame("project", &mut project, vec![key(egui::Key::Enter)]);
    assert_eq!(
        renamed_to(&r),
        None,
        "Enter after a commit starts a new rename, it does not commit one"
    );
}

/// Composition ▸ Add to Render Queue (Cmd/Ctrl+M) queues the active comp with
/// its work area and opens the Render Queue panel; the panel draws it.
#[test]
fn add_to_render_queue_action() {
    let mut h = Harness::new();
    h.resources
        .insert(crate::render_queue::SharedRenderQueue::default());
    let (comp, _, _) = h.comp_with_layers();
    let mut tl = TimelinePanel::default();
    let r = h.action(
        &mut tl,
        Invocation::new(crate::actions::ids::ADD_TO_RENDER_QUEUE),
    );
    assert_eq!(r.open, vec![PanelId::new("render_queue")]);
    let queue = h
        .resources
        .get::<crate::render_queue::SharedRenderQueue>()
        .unwrap()
        .clone();
    {
        let q = queue.lock();
        assert_eq!(q.items().len(), 1);
        assert_eq!(q.items()[0].comp, comp);
        assert_eq!(q.items()[0].status, crate::render_queue::ItemStatus::Queued);
    }
    let mut panel = crate::RenderQueuePanel::default();
    assert!(h.frame("render_queue", &mut panel, Vec::new()).is_empty());
    // The menu item and its AE shortcut.
    assert!(
        crate::menus::items()
            .iter()
            .any(|(id, item)| id == "motion.composition.render_queue"
                && item.action == crate::actions::ids::ADD_TO_RENDER_QUEUE)
    );
    // On macOS ⌘M is the system's Minimize: AE uses ⌃⌘M.
    let chord = if cfg!(target_os = "macos") {
        "Ctrl+Cmd+M"
    } else {
        "Cmd+M"
    };
    assert!(
        crate::actions::bindings()
            .bindings
            .iter()
            .any(|b| b.chord == bae_ui::Chord::parse(chord).unwrap()
                && b.action == crate::actions::ids::ADD_TO_RENDER_QUEUE)
    );
}

/// AE's numpad Enter shortcuts (its `Enter`; `Return` is the main Enter) are
/// bound: Open Layer Source in the Composition panel and the Timeline, Alt+ the
/// key's Open Layer Source anywhere, Open Item in the Project panel and Start
/// Render in the Render Queue. The main Enter keeps its own commands.
#[test]
fn numpad_enter_shortcuts_are_bound() {
    use crate::actions::ids;
    let keymap = bae_ui::Keymap::new("t", crate::actions::bindings().bindings);
    let pad = Some(bae_ui::keymap::PAD_ENTER);
    let run = |physical, modifiers, panel| {
        keymap
            .match_event(egui::Key::Enter, physical, modifiers, Some(panel))
            .map(|b| b.action.as_str())
    };
    let none = egui::Modifiers::NONE;
    assert_eq!(run(pad, none, "composition"), Some(ids::OPEN_SOURCE));
    assert_eq!(run(pad, none, "timeline"), Some(ids::OPEN_SOURCE));
    assert_eq!(run(pad, none, "project"), Some(ids::OPEN_ITEM));
    assert_eq!(
        run(pad, none, "render_queue"),
        Some("motion.comp.start_rendering")
    );
    assert_eq!(
        run(pad, egui::Modifiers::ALT, "timeline"),
        Some(ids::OPEN_LAYER_SOURCE)
    );
    // Return: Open Layer Source in the Composition panel only (the Timeline and
    // the Project panel rename with it), Start Render in the Render Queue.
    let enter = Some(egui::Key::Enter);
    assert_eq!(run(enter, none, "composition"), Some(ids::OPEN_SOURCE));
    assert_eq!(run(enter, none, "timeline"), None);
    assert_eq!(run(enter, none, "project"), None);
    assert_eq!(
        run(enter, none, "render_queue"),
        Some("motion.comp.start_rendering")
    );
    assert_eq!(run(enter, egui::Modifiers::ALT, "timeline"), None);
}

/// A render item is selected with a click (Cmd/Ctrl adds) and removed with
/// Delete; a queued item's right-click menu has AE 26's four items.
#[test]
fn render_items_select_delete_and_queued_menu() {
    let mut h = Harness::new();
    let queue = crate::render_queue::SharedRenderQueue::default();
    h.resources.insert(queue.clone());
    let (comp, _, _) = h.comp_with_layers();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let ids: Vec<u64> = (0..3)
        .map(|_| queue.lock().add(&info, dir.path()))
        .collect();
    let mut panel = crate::RenderQueuePanel::default();
    h.ctx.enable_accesskit();
    let frame = |panel: &mut crate::RenderQueuePanel, events: Vec<Event>, mods| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("render_queue");
        let mut events = events;
        events.insert(0, Event::ModifiersChanged(mods));
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        let mut out = h.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(
                &id,
                "render_queue",
                &h.stage,
                &h.author,
                &h.resources,
                &mut requests,
            );
            cx.focused = true;
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        out.platform_output.accesskit_update.unwrap()
    };
    // Where to click a row: right of its columns, clear of their controls.
    let labels = |update: &egui::accesskit::TreeUpdate| -> Vec<(String, Pos2)> {
        update
            .nodes
            .iter()
            .filter_map(|(_, n)| {
                let b = n.bounds()?;
                let c = pos2(b.x1 as f32 - 20.0, ((b.y0 + b.y1) / 2.0) as f32);
                Some((n.label()?.to_owned(), c))
            })
            .collect()
    };
    let row = |update: &egui::accesskit::TreeUpdate, n: usize| {
        let prefix = format!("Render Item {n} ");
        labels(update)
            .into_iter()
            // The row itself, not one of its controls ("… · Expand").
            .find(|(l, _)| l.starts_with(&prefix) && !l.contains(" · "))
            .unwrap()
            .1
    };
    let click = |panel: &mut crate::RenderQueuePanel, at: Pos2, button, mods| {
        for pressed in [true, false] {
            frame(
                panel,
                vec![
                    Event::PointerMoved(at),
                    Event::PointerButton {
                        pos: at,
                        button,
                        pressed,
                        modifiers: mods,
                    },
                ],
                mods,
            );
        }
        frame(panel, Vec::new(), mods)
    };
    let none = egui::Modifiers::NONE;
    let update = frame(&mut panel, Vec::new(), none);
    // Item 1, then Cmd/Ctrl-click item 3: both go.
    click(&mut panel, row(&update, 1), PointerButton::Primary, none);
    click(
        &mut panel,
        row(&update, 3),
        PointerButton::Primary,
        egui::Modifiers::COMMAND,
    );
    h.action(&mut panel, Invocation::new(crate::actions::ids::DELETE));
    let left: Vec<u64> = queue.lock().items().iter().map(|i| i.id).collect();
    assert_eq!(left, [ids[1]]);
    // The queued item's menu.
    let update = frame(&mut panel, Vec::new(), none);
    let menu = click(&mut panel, row(&update, 1), PointerButton::Secondary, none);
    let shown: Vec<String> = labels(&menu).into_iter().map(|(l, _)| l).collect();
    for item in [
        "Duplicate",
        "Duplicate With File Name",
        "Add Output Module",
        "Reveal Composition in Project",
    ] {
        assert!(shown.iter().any(|l| l == item), "{item}: {shown:?}");
    }
    assert!(
        !shown.iter().any(|l| l == "Render Again" || l == "Remove"),
        "{shown:?}"
    );
}

/// The Render Queue's Render button works from the keyboard: Tab focuses it,
/// then Space or Enter starts the render (the workbench leaves those keys to a
/// focused widget; see bae-ui's `focused_widgets_get_their_keys_before_shortcuts`).
#[test]
fn render_button_activates_with_space_and_enter() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    for (n, activate) in [egui::Key::Space, egui::Key::Enter].into_iter().enumerate() {
        let mut h = Harness::new();
        h.resources.insert(gpu.clone());
        let queue = crate::render_queue::SharedRenderQueue::default();
        h.resources.insert(queue.clone());
        let (comp, _, _) = h.comp_with_layers();
        let info = query::comp_info(&h.stage, &comp).unwrap();
        {
            let mut q = queue.lock();
            let id = q.add(&info, dir.path());
            let item = q.item_mut(id).unwrap();
            item.outputs[0].set_format(bae_render::ExportFormat::Png);
            item.outputs[0].output = dir
                .path()
                .join(format!("k{n}/f_####.png"))
                .to_string_lossy()
                .into_owned();
            (item.start, item.end) = (0, 1);
        }
        let mut panel = crate::RenderQueuePanel::default();
        let key = |key: egui::Key| Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        h.frame("render_queue", &mut panel, Vec::new());
        h.frame("render_queue", &mut panel, vec![key(egui::Key::Tab)]);
        h.frame("render_queue", &mut panel, Vec::new());
        assert!(
            h.ctx.memory(|m| m.focused().is_some()),
            "Tab focuses Render"
        );
        h.frame("render_queue", &mut panel, vec![key(activate)]);
        let deadline = crate::tests::hang_deadline();
        loop {
            let status = queue.lock().items()[0].status.clone();
            match status {
                crate::render_queue::ItemStatus::Done { files, .. } => {
                    assert_eq!(files, 2, "{activate:?}");
                    break;
                }
                crate::render_queue::ItemStatus::Failed(e) => panic!("{activate:?}: {e}"),
                crate::render_queue::ItemStatus::Queued if !queue.lock().is_running() => {
                    panic!("{activate:?} did not press Render")
                }
                _ => {}
            }
            assert!(std::time::Instant::now() < deadline, "render timed out");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// File ▸ Create Proxy ▸ Movie…: the comp queued at half resolution as a PNG
/// sequence with alpha over the whole comp; once rendered, the Render Queue
/// makes it the comp's proxy (Post-Render Action ▸ Set Proxy).
#[test]
fn create_proxy_queues_a_draft_png_and_sets_it_when_rendered() {
    let mut h = Harness::new();
    let queue = crate::render_queue::SharedRenderQueue::default();
    h.resources.insert(queue.clone());
    let (comp, _, _) = h.comp_with_layers();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let id = queue
        .lock()
        .add_proxy(&info, &dir.path().join("p.png"), None);
    {
        let q = queue.lock();
        let item = q.items().iter().find(|i| i.id == id).unwrap();
        assert_eq!(item.resolution, crate::render_queue::QueueResolution::Half);
        assert_eq!(item.proxy_use, bae_render::ProxyUse::Current);
        assert!(
            item.outputs[0].output.ends_with("p_[####].png"),
            "{}",
            item.outputs[0].output
        );
        assert_eq!(
            item.outputs[0].channels,
            crate::render_queue::Channels::RgbAlpha
        );
        assert_eq!((item.start, item.end), (0, info.frame_count() - 1));
    }
    let file = dir.path().join("p_0000.png");
    // A 1×1 PNG.
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 96, 0, 0, 0, 6, 0,
        2, 48, 129, 208, 47, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    std::fs::write(&file, PNG).unwrap();
    queue.lock().item_mut(id).unwrap().status = crate::render_queue::ItemStatus::Done {
        files: 1,
        first: file,
        seconds: 0.1,
        warnings: Vec::new(),
    };
    let mut panel = crate::RenderQueuePanel::default();
    let r = h.frame("render_queue", &mut panel, Vec::new());
    let set = r
        .invocations
        .iter()
        .find(|i| i.id == "item.set_proxy")
        .expect("Set Proxy after rendering");
    assert_eq!(set.params["items"], json!([comp]));
    // Once only.
    let r = h.frame("render_queue", &mut panel, Vec::new());
    assert!(r.invocations.iter().all(|i| i.id != "item.set_proxy"));
}

/// A 1×1 PNG: what a finished render wrote.
const RENDERED_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0,
    0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 96, 0, 0, 0, 6, 0, 2, 48,
    129, 208, 47, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

/// The Render Queue's Post-Render Action once an item is Done: Import only
/// imports the output; Import & Replace Usage imports it and the layers
/// using the rendered comp show it; each runs once. A failed or stopped
/// render imports nothing.
#[test]
fn render_queue_post_render_import_and_replace_usage() {
    use crate::render_queue::{ItemStatus, PostRender};
    let mut h = Harness::new();
    let queue = crate::render_queue::SharedRenderQueue::default();
    h.resources.insert(queue.clone());
    let (comp, _, _) = h.comp_with_layers();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let outer = PrimPath::new(
        h.run("comp.create", json!({"width": 640, "height": 360}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let user = PrimPath::new(
        h.run(
            "layer.create",
            json!({"comp": outer, "kind": "pre_comp", "source": comp}),
        )["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let source = |h: &Harness| {
        h.stage
            .prim(&user)
            .and_then(|v| v.value("source"))
            .and_then(Value::as_prim_ref)
            .cloned()
    };
    let footage = |h: &Harness| {
        h.stage
            .traverse()
            .into_iter()
            .filter(|p| crate::import::footage_file(&h.stage, p).is_some())
            .collect::<Vec<_>>()
    };
    let dir = tempfile::tempdir().unwrap();
    let finish = |id: u64, name: &str| {
        let file = dir.path().join(name);
        std::fs::write(&file, RENDERED_PNG).unwrap();
        queue.lock().item_mut(id).unwrap().status = ItemStatus::Done {
            files: 1,
            first: file,
            seconds: 0.1,
            warnings: Vec::new(),
        };
    };
    let imports = |r: &PanelRequests| {
        r.invocations
            .iter()
            .filter(|i| i.id.starts_with("item.import"))
            .map(|i| i.id.clone())
            .collect::<Vec<_>>()
    };
    let mut panel = crate::RenderQueuePanel::default();
    // A failed render and a stopped one (its first frame written): nothing
    // happens.
    let partial = dir.path().join("partial.png");
    std::fs::write(&partial, RENDERED_PNG).unwrap();
    for stopped in [false, true] {
        let id = queue.lock().add(&info, dir.path());
        queue.lock().item_mut(id).unwrap().post_render = PostRender::Import;
        queue.lock().item_mut(id).unwrap().status = if stopped {
            ItemStatus::Stopped {
                done: 1,
                total: 2,
                first: Some(partial.clone()),
            }
        } else {
            ItemStatus::Failed("disk full".into())
        };
        let r = h.frame("render_queue", &mut panel, Vec::new());
        assert!(imports(&r).is_empty(), "stopped: {stopped}");
    }
    assert!(footage(&h).is_empty());
    // Import: a footage item, the layer keeps the comp.
    let id = queue.lock().add(&info, dir.path());
    queue.lock().item_mut(id).unwrap().post_render = PostRender::Import;
    finish(id, "import.png");
    let r = h.frame("render_queue", &mut panel, Vec::new());
    assert_eq!(imports(&r), ["item.import"]);
    h.apply(r);
    let imported = footage(&h);
    assert_eq!(imported.len(), 1);
    let file_name = |h: &Harness, item: &PrimPath| {
        crate::import::footage_file(&h.stage, item)
            .and_then(|f| f.file_name().map(|n| n.to_string_lossy().into_owned()))
    };
    assert_eq!(file_name(&h, &imported[0]).as_deref(), Some("import.png"));
    assert_eq!(source(&h), Some(comp.clone()));
    // Once only.
    let r = h.frame("render_queue", &mut panel, Vec::new());
    assert!(imports(&r).is_empty());
    // Import & Replace Usage: imported, and the layer shows it.
    let id = queue.lock().add(&info, dir.path());
    queue.lock().item_mut(id).unwrap().post_render = PostRender::ImportReplace(comp.clone());
    finish(id, "replace.png");
    let r = h.frame("render_queue", &mut panel, Vec::new());
    assert_eq!(imports(&r), ["item.import_replace_usage"]);
    h.apply(r);
    let new: Vec<_> = footage(&h)
        .into_iter()
        .filter(|p| !imported.contains(p))
        .collect();
    assert_eq!(new.len(), 1);
    assert_eq!(file_name(&h, &new[0]).as_deref(), Some("replace.png"));
    assert_eq!(source(&h), Some(new[0].clone()));
    let r = h.frame("render_queue", &mut panel, Vec::new());
    assert!(imports(&r).is_empty());
}

/// Composition ▸ Pre-render… as in AE 26.2.1: greyed without an active comp;
/// with one, it asks where in Output Movie To (the comp's name, a QuickTime
/// movie) and queues the comp into that file with the Pre-Render Default
/// output module (Lossless: QuickTime Animation, RGB) and Post-Render Action
/// ▸ Import & Replace Usage of the comp, and the Render Queue opens. Cancel
/// queues nothing.
#[test]
fn pre_render_menu_queues_import_and_replace_usage() {
    use crate::render_queue::PostRender;
    struct Pick(Option<std::path::PathBuf>, std::sync::Mutex<Vec<String>>);
    impl bae_ui::files::FilePicker for Pick {
        fn open(&self, _: &bae_ui::files::OpenRequest) -> Vec<std::path::PathBuf> {
            Vec::new()
        }
        fn save(&self, request: &bae_ui::files::SaveRequest) -> Option<std::path::PathBuf> {
            self.1.lock().unwrap().push(request.file_name.clone());
            self.0.clone()
        }
    }
    let tree = motion_menu_tree();
    let (_, pre_render) = tree
        .items()
        .into_iter()
        .find(|(_, spec)| spec.action == crate::actions::ids::PRE_RENDER)
        .expect("Composition ▸ Pre-render… in the menu");
    let pre_render = pre_render.clone();
    let mut h = Harness::new();
    let queue = crate::render_queue::SharedRenderQueue::default();
    h.resources.insert(queue.clone());
    {
        let cx = bae_ui::menu::MenuContext::new(&h.stage, &h.resources, "motion");
        assert!(!pre_render.is_enabled(&cx), "no active comp");
    }
    let (comp, _, _) = h.comp_with_layers();
    {
        let cx = bae_ui::menu::MenuContext::new(&h.stage, &h.resources, "motion");
        assert!(pre_render.is_enabled(&cx));
    }
    let name = query::display_name_of(&h.stage, &comp);
    let mut tl = TimelinePanel::default();
    // Cancel: nothing queued, the Render Queue stays closed.
    let cancel = std::sync::Arc::new(Pick(None, Default::default()));
    h.resources
        .insert(bae_ui::files::SharedFilePicker(cancel.clone()));
    let r = h.action(&mut tl, pre_render.invocation());
    assert!(r.open.is_empty());
    assert!(queue.lock().items().is_empty());
    assert_eq!(*cancel.1.lock().unwrap(), [format!("{name}.mov")]);
    // Save: the comp queued into the file picked.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pre.mov");
    h.resources
        .insert(bae_ui::files::SharedFilePicker::new(Pick(
            Some(file.clone()),
            Default::default(),
        )));
    let r = h.action(&mut tl, pre_render.invocation());
    assert_eq!(r.open, vec![PanelId::new("render_queue")]);
    let q = queue.lock();
    assert_eq!(q.items().len(), 1);
    let item = &q.items()[0];
    assert_eq!(item.comp, comp);
    assert_eq!(item.post_render, PostRender::ImportReplace(comp.clone()));
    assert_eq!(std::path::Path::new(&item.outputs[0].output), file);
    assert_eq!(
        item.outputs[0].format,
        bae_render::ExportFormat::QuickTimeAnimation
    );
    assert_eq!(item.outputs[0].channels, crate::render_queue::Channels::Rgb);
    assert_eq!(item.status, crate::render_queue::ItemStatus::Queued);
}

/// Composition ▸ Save Current Preview… (Cmd/Ctrl+Numpad 0): asks where, then
/// queues the active comp over the preview range at the preview resolution
/// (the Preview panel's current settings) and shows the Render Queue; with
/// Shift, the Shift + Numpad 0 settings (the work area, the viewer's
/// resolution).
#[test]
fn save_current_preview_queues_the_preview_range() {
    use crate::actions::ids;
    use crate::render_queue::QueueResolution;
    use crate::session::{PreviewRange, PreviewShortcut};
    struct Save(std::path::PathBuf);
    impl bae_ui::files::FilePicker for Save {
        fn open(&self, _: &bae_ui::files::OpenRequest) -> Vec<std::path::PathBuf> {
            Vec::new()
        }
        fn save(&self, _: &bae_ui::files::SaveRequest) -> Option<std::path::PathBuf> {
            Some(self.0.clone())
        }
    }
    let mut h = Harness::new();
    let queue = crate::render_queue::SharedRenderQueue::default();
    h.resources.insert(queue.clone());
    let (comp, _, _) = h.comp_with_layers();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Preview.mp4");
    h.resources
        .insert(bae_ui::files::SharedFilePicker::new(Save(file.clone())));
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let rate = info.frame_rate;
    h.run(
        "comp.set_work_area",
        json!({"comp": comp, "start": rate.frame_to_time(10), "end": rate.frame_to_time(20)}),
    );
    {
        let s = h.session();
        let mut s = s.lock();
        let options = &mut s.preview.profiles[PreviewShortcut::Space as usize];
        options.range = PreviewRange::EntireDuration;
        options.resolution = Some(2);
    }
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let r = h.action(&mut viewer, Invocation::new(ids::SAVE_PREVIEW));
    assert!(r.open.iter().any(|p| p.as_str() == "render_queue"));
    let mut shift = Invocation::new(ids::SAVE_PREVIEW);
    shift.params = json!({"shift": true});
    h.action(&mut viewer, shift);
    let q = queue.lock();
    let got: Vec<_> = q
        .items()
        .iter()
        .map(|i| (i.start, i.end, i.resolution))
        .collect();
    assert_eq!(
        got,
        [
            (0, info.frame_count() - 1, QueueResolution::Half),
            (10, 19, QueueResolution::Current),
        ]
    );
    let output = &q.items()[0].outputs[0].output;
    if q.items()[0].outputs[0].format.is_image() {
        assert!(output.ends_with("Preview_[####].png"), "{output}");
    } else {
        assert_eq!(std::path::Path::new(output), file);
    }
}

/// The 5090 keyboard run: Enter on a focused button (Render Queue ▸ Stop) is
/// that button's; the Project panel holding the dock focus must not also start
/// renaming its selected item. Without a focused widget, Enter renames (AE).
#[test]
fn enter_on_a_focused_button_does_not_rename_in_the_project_panel() {
    let mut h = Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    h.session().lock().selected_items = vec![comp.clone()];
    let enter = || Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    // One frame: a button (focused on request) next to the Project panel.
    let frame = |h: &Harness, project: &mut ProjectPanel, focus: bool, events: Vec<Event>| {
        let mut presses = 0;
        let mut requests = PanelRequests::default();
        let id = PanelId::new("project");
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        let mut out = h.ctx.run_ui(raw, |ui| {
            let stop = ui.button("Stop");
            if focus {
                stop.request_focus();
            }
            if stop.clicked() {
                presses += 1;
            }
            let mut cx = PanelContext::new(
                &id,
                "Project",
                &h.stage,
                &h.author,
                &h.resources,
                &mut requests,
            );
            cx.focused = true;
            project.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        presses
    };

    let mut project = ProjectPanel::default();
    frame(&h, &mut project, true, Vec::new());
    frame(&h, &mut project, false, Vec::new());
    assert!(h.ctx.memory(|m| m.focused().is_some()));
    assert_eq!(
        frame(&h, &mut project, false, vec![enter()]),
        1,
        "Stop pressed"
    );
    assert!(!project.is_renaming(), "the Enter was the button's");

    // Nothing focused: Enter renames the selected item.
    h.ctx.memory_mut(|m| m.stop_text_input());
    frame(&h, &mut project, false, Vec::new());
    assert!(h.ctx.memory(|m| m.focused().is_none()));
    assert_eq!(frame(&h, &mut project, false, vec![enter()]), 0);
    assert!(project.is_renaming());
}

/// Issue #124: a locked layer cannot be picked in the composition viewer (AE:
/// clicks go through it) nor dragged.
#[test]
fn viewer_does_not_pick_locked_layers() {
    let mut h = Harness::new();
    let (_comp, solid, _shape) = h.comp_with_layers();
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    h.session().lock().selected_layers.clear();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    // The solid covers the comp; away from the star nothing else is there.
    let at = pos2(640.0, 380.0) + vec2(-120.0, -60.0);
    let mut evs = Vec::new();
    pointer(&mut evs, at, None);
    h.frame("composition", &mut viewer, evs);
    let mut evs = Vec::new();
    pointer(&mut evs, at, Some(true));
    h.frame("composition", &mut viewer, evs);
    let mut evs = Vec::new();
    pointer(&mut evs, at, Some(false));
    let r = h.frame("composition", &mut viewer, evs);
    assert!(
        !h.session().lock().selected_layers.contains(&solid),
        "clicking selected the locked layer"
    );
    // Dragging over it moves nothing.
    let mut evs = Vec::new();
    pointer(&mut evs, at, Some(true));
    h.frame("composition", &mut viewer, evs);
    for i in 1..=4 {
        let mut evs = Vec::new();
        pointer(&mut evs, at + vec2(10.0 * i as f32, 0.0), None);
        h.frame("composition", &mut viewer, evs);
    }
    let mut evs = Vec::new();
    pointer(&mut evs, at + vec2(50.0, 0.0), Some(false));
    let drag = h.frame("composition", &mut viewer, evs);
    assert!(
        r.invocations.is_empty() && drag.invocations.is_empty(),
        "{:?} {:?}",
        r.invocations,
        drag.invocations
    );
}

/// Accessibility labels the motion panels add (issues #116, #128) have Chinese.
#[test]
fn accessibility_labels_have_chinese() {
    let labels = [
        "Video",
        "Audio",
        "Solo",
        "Lock",
        "Shy",
        "Collapse Transformations",
        "Quality and Sampling",
        "Frame Blending",
        "Motion Blur",
        "Adjustment Layer",
        "3D Layer",
        "Switch",
        "Time Graph",
        "Current Time",
        "Work Area",
        "Time Ruler",
        "Parent Pick Whip",
        "Parent & Link",
        "Duration Bar",
        "Keyframe",
        "Enable Expression",
        "Revolutions",
        "Degrees",
        "Project Items",
    ];
    let zh = crate::i18n::all();
    let missing: Vec<_> = labels
        .iter()
        .filter(|l| !zh.iter().any(|(en, _)| en == *l) && !bae_ui::i18n::has_translation(l))
        .collect();
    assert!(missing.is_empty(), "no Chinese for {missing:?}");
}

#[test]
fn new_composition_dialog_ok_and_cancel() {
    let mut h = Harness::new();
    let mut viewer = CompositionViewer::new(None);
    // Cancel (Esc): nothing is created.
    let r = h.action(&mut viewer, Invocation::new(crate::actions::ids::NEW_COMP));
    assert!(r.invocations.is_empty());
    let r = h.answer_dialog(egui::Key::Escape);
    assert!(r.invocations.is_empty());
    assert!(!h.dialogs().is_open());
    assert!(query::comps(&h.stage).is_empty());
    // OK with changed settings creates the comp with all of them in one step.
    h.action(&mut viewer, Invocation::new(crate::actions::ids::NEW_COMP));
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(crate::dialogs::Dialog::CompSettings(cs)) = d.open.as_mut() else {
            panic!("Composition Settings is not open");
        };
        assert!(cs.is_new());
        assert_eq!(cs.name, "Comp 1");
        assert_eq!((cs.values.width, cs.values.height), (1920, 1080));
        cs.name = "Title".into();
        cs.values.width = 1280;
        cs.values.height = 720;
        cs.values.fps = 25.0;
        cs.values.bg = [1.0, 1.0, 1.0, 1.0];
        cs.values.duration = Time::from_seconds(4.0);
    }
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "comp.create");
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let comp = h.session().lock().active_comp.clone().expect("opened");
    let info = query::comp_info(&h.stage, &comp).unwrap();
    assert_eq!(info.name, "Title");
    assert_eq!((info.width, info.height), (1280, 720));
    assert_eq!(info.frame_rate, bae_model::FrameRate::FPS_25);
    assert_eq!(info.bg_color, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(info.duration, Time::from_seconds(4.0));
    // The next New Composition starts from the last settings (AE), named on.
    h.action(&mut viewer, Invocation::new(crate::actions::ids::NEW_COMP));
    {
        let d = h.dialogs();
        let d = d.lock();
        let Some(crate::dialogs::Dialog::CompSettings(cs)) = d.open.as_ref() else {
            panic!("Composition Settings is not open");
        };
        assert_eq!(cs.name, "Comp 1");
        assert_eq!((cs.values.width, cs.values.fps), (1280, 25.0));
    }
    let r = h.answer_dialog(egui::Key::Escape);
    assert!(r.invocations.is_empty());
    // With a folder selected in the Project panel the comp goes into it.
    let folder = PrimPath::new(
        h.run("folder.create", json!({"name": "Shots"}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    h.session().lock().selected_items = vec![folder.clone()];
    h.action(&mut viewer, Invocation::new(crate::actions::ids::NEW_COMP));
    let r = h.answer_dialog(egui::Key::Enter);
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let comp = h.session().lock().active_comp.clone().expect("opened");
    assert_eq!(comp.parent().as_ref(), Some(&folder));
}

/// Composition Settings: OK with a frame rate above 240 fps asks once
/// before using it (previews and renders get much slower); Cancel goes back
/// to the dialog. 240 itself does not ask, nor a rate the comp already had.
#[test]
fn a_frame_rate_above_240_fps_asks_before_it_is_used() {
    let mut h = Harness::new();
    let mut viewer = CompositionViewer::new(None);
    let edit = |h: &Harness, f: &dyn Fn(&mut crate::dialogs::CompSettings)| {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(crate::dialogs::Dialog::CompSettings(cs)) = d.open.as_mut() else {
            panic!("Composition Settings is not open");
        };
        f(cs);
    };
    let open = |h: &Harness| {
        matches!(
            h.dialogs().lock().open,
            Some(crate::dialogs::Dialog::CompSettings(_))
        )
    };
    h.action(&mut viewer, Invocation::new(crate::actions::ids::NEW_COMP));
    edit(&h, &|cs| cs.values.fps = 500.0);
    // OK: the question first, nothing made yet.
    assert!(h.answer_dialog(egui::Key::Enter).invocations.is_empty());
    assert!(open(&h));
    // Cancel: back in the dialog.
    assert!(h.answer_dialog(egui::Key::Escape).invocations.is_empty());
    assert!(open(&h));
    // OK again asks again; Use makes the comp at 500 fps.
    assert!(h.answer_dialog(egui::Key::Enter).invocations.is_empty());
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "comp.create");
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let comp = h.session().lock().active_comp.clone().expect("opened");
    let rate = |h: &Harness| query::comp_info(&h.stage, &comp).unwrap().frame_rate;
    assert_eq!(rate(&h), bae_model::FrameRate::new(500, 1));
    // The rate it already has: OK does not ask.
    let settings = || Invocation::new(crate::actions::ids::COMP_SETTINGS);
    h.action(&mut viewer, settings());
    edit(&h, &|cs| cs.name = "Fast".into());
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1, "no question for the rate it has");
    h.apply(r);
    // Another rate above 240 asks; Use applies it.
    h.action(&mut viewer, settings());
    edit(&h, &|cs| cs.values.fps = 300.0);
    assert!(h.answer_dialog(egui::Key::Enter).invocations.is_empty());
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations[0].id, "comp.set_settings");
    h.apply(r);
    assert_eq!(rate(&h), bae_model::FrameRate::new(300, 1));
    // 240 does not ask.
    h.action(&mut viewer, settings());
    edit(&h, &|cs| cs.values.fps = 240.0);
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1, "240 does not ask");
    h.apply(r);
    assert_eq!(rate(&h), bae_model::FrameRate::new(240, 1));
}

#[test]
fn composition_settings_edit_is_one_undo_step() {
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let before = |h: &Harness, l: &PrimPath| {
        query::static_value(&h.stage.prim(l).unwrap(), "transform:position")
    };
    let solid_pos = before(&h, &solid);
    let shape_pos = before(&h, &shape);
    // Cmd+K with nothing changed: OK runs no command.
    h.action(
        &mut viewer,
        Invocation::new(crate::actions::ids::COMP_SETTINGS),
    );
    let r = h.answer_dialog(egui::Key::Enter);
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    // Cmd+K, change size and name, OK: one comp.set_settings.
    h.action(
        &mut viewer,
        Invocation::new(crate::actions::ids::COMP_SETTINGS),
    );
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(crate::dialogs::Dialog::CompSettings(cs)) = d.open.as_mut() else {
            panic!("Composition Settings is not open");
        };
        assert!(!cs.is_new());
        assert_eq!((cs.values.width, cs.values.height), (640, 360));
        cs.values.width = 800;
        cs.values.height = 400;
        cs.name = "Renamed".into();
    }
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "comp.set_settings");
    assert_eq!(r.invocations[0].params["anchor"], "center");
    h.apply(r);
    let info = query::comp_info(&h.stage, &comp).unwrap();
    assert_eq!(
        (info.width, info.height, info.name.as_str()),
        (800, 400, "Renamed")
    );
    // Layers keep their place in the frame (moved by half the change).
    let moved = |p: Option<Value>| match p {
        Some(Value::Vec3([x, y, z])) => Some(Value::Vec3([x + 80.0, y + 20.0, z])),
        other => other,
    };
    assert_eq!(before(&h, &solid), moved(solid_pos.clone()));
    assert_eq!(before(&h, &shape), moved(shape_pos.clone()));
    // One undo restores the comp and the layers.
    h.stage.undo(&h.author).unwrap();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    assert_eq!((info.width, info.height), (640, 360));
    assert_eq!(before(&h, &solid), solid_pos);
    assert_eq!(before(&h, &shape), shape_pos);
}

/// Composition Settings with Preview checked shows what is edited at once;
/// unchecking it or Cancel shows the project as it is, and OK is one step.
#[test]
fn composition_settings_preview_leaves_no_trace_until_ok() {
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    let position =
        |h: &Harness| query::static_value(&h.stage.prim(&solid).unwrap(), "transform:position");
    let size = |h: &Harness| {
        let info = query::comp_info(&h.stage, &comp).unwrap();
        (info.width, info.height)
    };
    let edit = |h: &Harness, f: &dyn Fn(&mut crate::dialogs::CompSettings)| {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(crate::dialogs::Dialog::CompSettings(cs)) = d.open.as_mut() else {
            panic!("Composition Settings is not open");
        };
        f(cs);
    };
    let settle = |h: &mut Harness, events: Vec<Event>| {
        for events in [events, Vec::new()] {
            let r = h.dialog_frame(events);
            h.apply(r);
        }
    };
    let (was, at) = (size(&h), position(&h));
    let undo = h.stage.undo_label(&h.author).map(str::to_owned);
    let open = Invocation::new(crate::actions::ids::COMP_SETTINGS);
    h.action(&mut viewer, open.clone());
    settle(&mut h, Vec::new());
    assert!(!h.stage.has_preview(), "nothing edited yet");
    edit(&h, &|cs| cs.values.width = 800);
    settle(&mut h, Vec::new());
    assert_eq!(size(&h), (800, was.1));
    assert_ne!(position(&h), at, "the layers move with the anchor");
    assert_eq!(h.stage.undo_label(&h.author).map(str::to_owned), undo);
    // A frame with nothing new asks for nothing.
    assert!(h.dialog_frame(Vec::new()).invocations.is_empty());

    // An agent's edit meanwhile stays, and the preview comes back.
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "name", "value": {"type": "string", "value": "Agent"}}),
    );
    assert_eq!(size(&h), was);
    settle(&mut h, Vec::new());
    assert_eq!(size(&h), (800, was.1));

    // Preview off and on.
    edit(&h, &|cs| cs.set_preview(false));
    settle(&mut h, Vec::new());
    assert_eq!((size(&h), position(&h)), (was, at.clone()));
    edit(&h, &|cs| cs.set_preview(true));
    settle(&mut h, Vec::new());
    assert_eq!(size(&h), (800, was.1));
    // Back to the old width: nothing to show.
    edit(&h, &|cs| cs.values.width = was.0);
    settle(&mut h, Vec::new());
    assert!(!h.stage.has_preview());

    // Cancel.
    edit(&h, &|cs| cs.values.width = 700);
    settle(&mut h, Vec::new());
    settle(&mut h, vec![key(egui::Key::Escape)]);
    assert!(!h.dialogs().is_open());
    assert_eq!((size(&h), position(&h)), (was, at.clone()));
    assert_eq!(query::display_name_of(&h.stage, &solid), "Agent");

    // OK: one step, and undoing it brings everything back.
    h.action(&mut viewer, open);
    edit(&h, &|cs| {
        cs.values.width = 900;
        cs.name = "Wide".into();
    });
    settle(&mut h, Vec::new());
    edit(&h, &|cs| cs.values.height = 500);
    settle(&mut h, Vec::new());
    settle(&mut h, vec![key(egui::Key::Enter)]);
    assert!(!h.dialogs().is_open() && !h.stage.has_preview());
    assert_eq!(size(&h), (900, 500));
    h.stage.undo(&h.author).unwrap();
    assert_eq!((size(&h), position(&h)), (was, at));
    assert_eq!(query::display_name_of(&h.stage, &solid), "Agent");
}

/// Solid Settings of a layer's solid previews too: the new size shows at
/// once, Cancel shows the old one and leaves nothing to undo.
#[test]
fn solid_settings_preview_and_cancel() {
    let mut h = Harness::new();
    let (_, solid, _) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    let size = |h: &Harness| {
        let item = bae_motion::solid::layer_solid(&h.stage, &solid).unwrap();
        let info = bae_motion::solid::solid_info(&h.stage, &item).unwrap();
        (info.width, info.height)
    };
    let (was, undo) = (size(&h), h.stage.undo_label(&h.author).map(str::to_owned));
    h.session().lock().selected_layers = vec![solid.clone()];
    h.action(
        &mut viewer,
        Invocation::new(crate::actions::ids::LAYER_SETTINGS),
    );
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(crate::dialogs::Dialog::SolidSettings(s)) = d.open.as_mut() else {
            panic!("Solid Settings is not open");
        };
        s.values.width = was.0 + 40;
    }
    let r = h.dialog_frame(Vec::new());
    h.apply(r);
    assert!(h.stage.has_preview());
    assert_eq!(size(&h), (was.0 + 40, was.1));
    let r = h.answer_dialog(egui::Key::Escape);
    h.apply(r);
    assert_eq!(size(&h), was);
    assert_eq!(h.stage.undo_label(&h.author).map(str::to_owned), undo);
}

#[test]
fn composition_settings_follows_the_project_panel_selection() {
    let mut h = Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    let other = PrimPath::new(
        h.run(
            "comp.create",
            json!({"name": "Other", "width": 320, "height": 240}),
        )["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    h.session().lock().selected_items = vec![other.clone()];
    let target = |h: &Harness, kind: &str| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new(kind);
        let cx = PanelContext::new(&id, kind, &h.stage, &h.author, &h.resources, &mut requests);
        crate::actions::settings_target(&cx, &h.session())
    };
    // The Project panel has focus: its selected comp; elsewhere: the active comp.
    assert_eq!(target(&h, "project"), Some(other));
    assert_eq!(target(&h, "timeline"), Some(comp));
}

/// The Gradient Editor: while it is open the comp shows the edit (Preview);
/// OK sets Colors, the number of color stops and the type in one undo step;
/// Cancel changes nothing.
#[test]
fn gradient_editor_previews_and_commits_in_one_step() {
    use crate::dialogs::Dialog;
    use crate::dialogs::gradient_editor::GradientEditor;
    let mut h = Harness::new();
    let comp = PrimPath::new(
        h.run("comp.create", json!({"width": 640, "height": 360}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let out = h.run(
        "shape.add",
        json!({"comp": comp, "kind": "rect", "position": [0.0, 0.0],
               "size": [200.0, 100.0], "fill": {"color": [1.0, 0.0, 0.0, 1.0]}}),
    );
    let contents = PrimPath::new(out["group"].as_str().unwrap())
        .unwrap()
        .child("contents")
        .unwrap();
    let fill = h.stage.children(&contents)[1].clone();
    let out = h.run(
        "shape.set_paint",
        json!({"items": [fill], "paint": "linear_gradient"}),
    );
    let grad = PrimPath::new(out["items"][0].as_str().unwrap()).unwrap();
    let open = |h: &Harness| {
        let mut ed = GradientEditor::new(&h.stage, std::slice::from_ref(&grad), Time::ZERO)
            .expect("a gradient");
        // White to black; a red stop in the middle, its first gap's
        // midpoint at 25 %; radial.
        ed.add(true, 0.5);
        ed.g.colors[1].1 = [1.0, 0.0, 0.0];
        ed.sel = crate::dialogs::gradient_editor::Sel::ColorMid(0);
        ed.set_location(0.25);
        ed.radial = true;
        h.dialogs().lock().open = Some(Dialog::GradientEditor(Box::new(ed)));
    };
    let value = |h: &Harness, attr: &str| query::static_value(&h.stage.prim(&grad).unwrap(), attr);
    // Cancel: the preview goes, nothing runs.
    open(&h);
    assert!(h.dialog_frame(Vec::new()).invocations.is_empty());
    assert!(
        h.session()
            .lock()
            .key_preview
            .as_ref()
            .is_some_and(|k| k.owner == "gradient"
                && k.specs.iter().any(|o| o.prim == grad && o.attr == "colors"))
    );
    let r = h.dialog_frame(vec![key(egui::Key::Escape)]);
    assert!(r.invocations.is_empty());
    assert!(h.session().lock().key_preview.is_none());
    // OK: one command.
    open(&h);
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "attr.set_many");
    h.apply(r);
    assert_eq!(
        value(&h, "colors"),
        // AE's layout, then the midpoints (two color gaps, one opacity gap).
        Some(Value::FloatList(vec![
            0.0, 1.0, 1.0, 1.0, 0.5, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.25,
            0.5, 0.5
        ]))
    );
    assert_eq!(value(&h, "color_stops"), Some(Value::Int(3)));
    assert_eq!(value(&h, "opacity_stops"), Some(Value::Int(2)));
    assert_eq!(
        value(&h, "gradient_type"),
        Some(Value::Enum("radial".into()))
    );
    h.stage.undo(&h.author).unwrap();
    assert_eq!(value(&h, "color_stops"), Some(Value::Int(2)));
    assert_eq!(value(&h, "opacity_stops"), Some(Value::Int(0)));
    assert_eq!(
        value(&h, "gradient_type"),
        Some(Value::Enum("linear".into()))
    );
}

/// The gradient of the shapes drawn next: edited without any item, and what a new
/// shape gets.
#[test]
fn a_new_shape_gets_the_toolbars_gradient() {
    use crate::dialogs::Dialog;
    use crate::dialogs::gradient_editor::GradientEditor;
    use crate::tools::PaintKind;
    let mut h = Harness::new();
    h.resources.insert(crate::tools::SharedTools::default());
    let tools = crate::tools::shared(&h.resources);
    let mut ed = GradientEditor::of_tool(&tools.lock().options.stroke, true);
    ed.add(true, 0.5);
    ed.g.colors[1].1 = [1.0, 0.0, 0.0];
    ed.radial = true;
    h.dialogs().lock().open = Some(Dialog::GradientEditor(Box::new(ed)));
    assert!(h.answer_dialog(egui::Key::Enter).invocations.is_empty());
    let options = tools.lock().options.clone();
    assert_eq!(options.fill.kind, PaintKind::Solid);
    assert_eq!(options.stroke.kind, PaintKind::RadialGradient);
    assert_eq!(options.stroke.gradient().colors.len(), 3);

    let comp = h.run("comp.create", json!({"width": 640, "height": 360}))["path"].clone();
    let paint = |p| crate::viewer::shape_tool::paint_json(p);
    let out = h.run(
        "shape.add",
        json!({"comp": comp, "kind": "rect", "position": [0.0, 0.0], "size": [200.0, 100.0],
               "fill": paint(&options.fill), "stroke": paint(&options.stroke)}),
    );
    let contents = PrimPath::new(out["group"].as_str().unwrap())
        .unwrap()
        .child("contents")
        .unwrap();
    let items = h.stage.children(&contents);
    let kinds: Vec<_> = items
        .iter()
        .filter_map(|i| bae_motion::shape_paint::paint_of(&h.stage, i))
        .collect();
    use bae_motion::shape_paint::Paint::{RadialGradient, Solid};
    assert_eq!(kinds, [RadialGradient, Solid]);
    let g = crate::dialogs::gradient_editor::colors_of(&h.stage, &items[1], Time::ZERO);
    assert_eq!(g, options.stroke.gradient());
}

/// A layer style's Colors open in the same editor, with the midpoints they were
/// given; OK is one step on every layer selected.
#[test]
fn a_layer_styles_gradient_opens_in_the_gradient_editor() {
    use crate::dialogs::Dialog;
    use crate::dialogs::gradient_editor::{GradientEditor, Sel};
    let mut h = Harness::new();
    let comp = PrimPath::new(
        h.run("comp.create", json!({"width": 640, "height": 360}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let mut layers = Vec::new();
    for name in ["A", "B"] {
        let out = h.run(
            "shape.add",
            json!({"comp": comp, "kind": "rect", "name": name, "position": [0.0, 0.0],
                   "size": [200.0, 100.0], "fill": {"color": [1.0, 0.0, 0.0, 1.0]}}),
        );
        layers.push(PrimPath::new(out["layer"].as_str().unwrap()).unwrap());
    }
    h.run(
        "layer.styles",
        json!({"layers": layers, "operation": "add", "style": "gradientFill"}),
    );
    let styles: Vec<_> = (layers.iter())
        .map(|l| l.child(bae_model::layer_styles::PRIM).unwrap())
        .collect();
    let attr = bae_model::effect::param_attr(803);
    assert!(crate::layer_styles::is_gradient(&styles[0], &attr));
    let open = |h: &Harness| {
        GradientEditor::of_style(&h.stage, &styles, &attr, Time::ZERO).expect("a gradient")
    };
    let before = open(&h).g;
    let mut ed = open(&h);
    ed.add(true, 0.5);
    ed.g.colors[1].1 = [1.0, 0.0, 0.0];
    ed.sel = Sel::ColorMid(0);
    ed.set_location(0.25);
    let wanted = ed.g.clone();
    h.dialogs().lock().open = Some(Dialog::GradientEditor(Box::new(ed)));
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "attr.set_many");
    h.apply(r);
    for style in &styles {
        let ed = GradientEditor::of_style(&h.stage, std::slice::from_ref(style), &attr, Time::ZERO);
        let g = ed.unwrap().g;
        assert_eq!(g.colors.len(), 3, "{g:?}");
        let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(near(&g.color_mids, &wanted.color_mids), "{g:?}");
        assert!(near(&g.colors[1].1, &[1.0, 0.0, 0.0]), "{g:?}");
    }
    h.stage.undo(&h.author).unwrap();
    assert_eq!(open(&h).g, before, "one step");
}

#[test]
fn dialog_strings_have_chinese() {
    let missing: Vec<_> = crate::dialogs::strings()
        .into_iter()
        .filter(|s| {
            !bae_ui::i18n::has_translation(s) && !crate::i18n::all().iter().any(|(en, _)| en == s)
        })
        .collect();
    assert!(missing.is_empty(), "no Chinese for {missing:?}");
}

#[test]
fn new_solid_dialog_and_solid_settings() {
    use crate::dialogs::{Dialog, solid_settings_default_color};
    let mut h = Harness::new();
    let mut viewer = CompositionViewer::new(None);
    let r = h.new_comp_requests(&mut viewer);
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let comp = h.session().lock().active_comp.clone().expect("opened");
    let solid =
        || Invocation::with_params(crate::actions::ids::NEW_LAYER, json!({"kind": "solid"}));
    // Cancel (Esc): nothing is created.
    assert!(h.action(&mut viewer, solid()).invocations.is_empty());
    assert!(h.answer_dialog(egui::Key::Escape).invocations.is_empty());
    assert!(query::comp_layers(&h.stage, &comp).is_empty());
    // AE's defaults: comp size, 17% gray, named after the color.
    h.action(&mut viewer, solid());
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(Dialog::SolidSettings(s)) = d.open.as_mut() else {
            panic!("Solid Settings is not open");
        };
        assert!(s.is_new());
        assert_eq!(s.values.name, "Dark Gray Solid 1");
        assert_eq!((s.values.width, s.values.height), (1920, 1080));
        assert_eq!(s.values.color, solid_settings_default_color());
        s.values.width = 640;
        s.values.color = [1.0, 0.0, 0.0, 1.0];
    }
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "layer.create");
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let layer = query::comp_layers(&h.stage, &comp)[0].clone();
    assert_eq!(
        query::display_name_of(&h.stage, &layer),
        "Dark Gray Solid 1"
    );
    let item = bae_motion::solid::layer_solid(&h.stage, &layer).unwrap();
    let info = bae_motion::solid::solid_info(&h.stage, &item).unwrap();
    assert_eq!((info.width, info.height), (640, 1080));
    assert_eq!(info.color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(h.session().lock().selected_layers, vec![layer.clone()]);
    // The next New Solid starts from the last color, named after it.
    h.action(&mut viewer, solid());
    {
        let d = h.dialogs();
        let d = d.lock();
        let Some(Dialog::SolidSettings(s)) = d.open.as_ref() else {
            panic!("Solid Settings is not open");
        };
        assert_eq!(s.values.color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(s.values.name, "Red Solid 1");
    }
    h.answer_dialog(egui::Key::Escape);
    // Layer Settings (Cmd/Ctrl+Shift+Y) on the selected solid: nothing
    // changed, no command; a change is one solid.set_settings.
    let settings = || Invocation::new(crate::actions::ids::LAYER_SETTINGS);
    h.action(&mut viewer, settings());
    assert!(h.answer_dialog(egui::Key::Enter).invocations.is_empty());
    h.action(&mut viewer, settings());
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(Dialog::SolidSettings(s)) = d.open.as_mut() else {
            panic!("Solid Settings is not open");
        };
        assert!(!s.is_new());
        assert_eq!(s.values.name, "Dark Gray Solid 1");
        s.values.name = "Backdrop".into();
        s.values.height = 200;
    }
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "solid.set_settings");
    assert_eq!(r.invocations[0].params["affect_all"], false);
    h.apply(r);
    let info = bae_motion::solid::solid_info(&h.stage, &item).unwrap();
    assert_eq!((info.name.as_str(), info.height), ("Backdrop", 200));
    assert_eq!(query::display_name_of(&h.stage, &layer), "Backdrop");
    // One undo step.
    h.stage.undo(&h.author).unwrap();
    let info = bae_motion::solid::solid_info(&h.stage, &item).unwrap();
    assert_eq!(
        (info.name.as_str(), info.height),
        ("Dark Gray Solid 1", 1080)
    );
    // A shape layer has no Solid Settings.
    let r = h.action(
        &mut viewer,
        Invocation::with_params(
            crate::actions::ids::NEW_LAYER,
            json!({"kind": "shape", "shape": "rect"}),
        ),
    );
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    h.action(&mut viewer, settings());
    assert!(!h.dialogs().is_open());
}

#[test]
fn layer_settings_target_follows_focus_and_selection() {
    let mut h = Harness::new();
    let (_, solid, shape) = h.comp_with_layers();
    let item = bae_motion::solid::layer_solid(&h.stage, &solid).unwrap();
    let target = |h: &Harness, project: bool| {
        crate::actions::layer_settings_target(&h.stage, &h.session(), project)
    };
    // The Project panel has focus with the solid item selected: the item
    // (Solid Settings then changes every layer that uses it).
    h.session().lock().selected_items = vec![item.clone()];
    h.session().lock().selected_layers = vec![shape.clone()];
    assert_eq!(target(&h, true), Some(item.clone()));
    // Elsewhere: the one selected layer, when it uses a solid.
    assert_eq!(target(&h, false), None);
    h.session().lock().selected_layers = vec![solid.clone()];
    assert_eq!(target(&h, false), Some(solid.clone()));
    // Several layers: none (AE edits one layer's settings).
    h.session().lock().selected_layers = vec![solid.clone(), shape];
    assert_eq!(target(&h, false), None);
}

#[test]
fn camera_and_light_settings_dialogs() {
    use crate::dialogs::Dialog;
    let mut h = Harness::new();
    let mut viewer = CompositionViewer::new(None);
    let r = h.new_comp_requests(&mut viewer);
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let comp = h.session().lock().active_comp.clone().expect("opened");
    let new =
        |kind: &str| Invocation::with_params(crate::actions::ids::NEW_LAYER, json!({"kind": kind}));
    // New Camera: AE's 50mm two-node camera; OK creates it in one step.
    assert!(h.action(&mut viewer, new("camera")).invocations.is_empty());
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(Dialog::CameraSettings(c)) = d.open.as_mut() else {
            panic!("Camera Settings is not open");
        };
        assert!(c.is_new());
        assert_eq!(c.values.name, "Camera 1");
        assert_eq!(c.values.camera_type, "two_node");
        assert!((c.values.zoom - 1920.0 * 50.0 / 36.0).abs() < 1e-3);
        c.values.camera_type = "one_node".into();
        c.values.depth_of_field = true;
    }
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "layer.create");
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let cam = query::comp_layers(&h.stage, &comp)[0].clone();
    let value =
        |h: &Harness, l: &PrimPath, a: &str| query::static_value(&h.stage.prim(l).unwrap(), a);
    assert_eq!(
        value(&h, &cam, "camera:type"),
        Some(Value::Enum("one_node".into()))
    );
    assert_eq!(
        value(&h, &cam, "camera:depth_of_field"),
        Some(Value::Bool(true))
    );
    // New Light: Spot Light 1; switching the type renames it until typed.
    assert!(h.action(&mut viewer, new("light")).invocations.is_empty());
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(Dialog::LightSettings(l)) = d.open.as_mut() else {
            panic!("Light Settings is not open");
        };
        assert_eq!(l.values.name, "Spot Light 1");
        assert_eq!(l.values.intensity, 100.0);
        l.values.light_type = "point".into();
        l.values.name = "Key".into();
        l.values.intensity = 80.0;
    }
    let r = h.answer_dialog(egui::Key::Enter);
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let light = query::comp_layers(&h.stage, &comp)[0].clone();
    assert_eq!(query::display_name_of(&h.stage, &light), "Key");
    assert_eq!(
        value(&h, &light, "light:type"),
        Some(Value::Enum("point".into()))
    );
    assert_eq!(
        value(&h, &light, "light:intensity"),
        Some(Value::Float(80.0))
    );
    // Layer Settings on the light: Light Settings; one light.set_settings.
    h.session().lock().selected_layers = vec![light.clone()];
    let settings = || Invocation::new(crate::actions::ids::LAYER_SETTINGS);
    h.action(&mut viewer, settings());
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(Dialog::LightSettings(l)) = d.open.as_mut() else {
            panic!("Light Settings is not open");
        };
        assert!(!l.is_new());
        assert_eq!(l.values.intensity, 80.0);
        // Without Preview: OK runs the change.
        l.preview = false;
        l.values.intensity = 120.0;
    }
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "light.set_settings");
    assert_eq!(r.invocations[0].params["intensity"], 120.0);
    assert!(
        r.invocations[0].params.get("light_type").is_none(),
        "only changes"
    );
    h.apply(r);
    assert_eq!(
        value(&h, &light, "light:intensity"),
        Some(Value::Float(120.0))
    );
    // Layer Settings on the camera: Camera Settings.
    h.session().lock().selected_layers = vec![cam.clone()];
    h.action(&mut viewer, settings());
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(Dialog::CameraSettings(c)) = d.open.as_mut() else {
            panic!("Camera Settings is not open");
        };
        assert!(!c.is_new());
        // Without Preview: OK runs the change (camera_settings_preview_live).
        c.preview = false;
        c.values.zoom = 1000.0;
    }
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations[0].id, "camera.set_settings");
    h.apply(r);
    assert_eq!(value(&h, &cam, "camera:zoom"), Some(Value::Float(1000.0)));
}

/// Camera Settings with Preview (on when it opens, AE): the project shows a
/// changed value at once; Cancel takes it back with nothing to redo; OK makes
/// it the dialog's one undo step.
#[test]
fn camera_settings_preview_live() {
    use crate::dialogs::Dialog;
    let mut h = Harness::new();
    let mut viewer = CompositionViewer::new(None);
    let r = h.new_comp_requests(&mut viewer);
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let comp = h.session().lock().active_comp.clone().expect("opened");
    let new = Invocation::with_params(crate::actions::ids::NEW_LAYER, json!({"kind": "camera"}));
    h.action(&mut viewer, new);
    let r = h.answer_dialog(egui::Key::Enter);
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let cam = query::comp_layers(&h.stage, &comp)[0].clone();
    let zoom = |h: &Harness| query::static_value(&h.stage.prim(&cam).unwrap(), "camera:zoom");
    let before = zoom(&h);
    let undo_label = h.stage.undo_label(&h.author).map(str::to_owned);
    let settings = || Invocation::new(crate::actions::ids::LAYER_SETTINGS);
    let set_zoom = |h: &Harness, z: f64| {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(Dialog::CameraSettings(c)) = d.open.as_mut() else {
            panic!("Camera Settings is not open");
        };
        assert!(c.preview, "Preview is on");
        c.values.zoom = z;
    };
    h.session().lock().selected_layers = vec![cam.clone()];
    h.action(&mut viewer, settings());
    set_zoom(&h, 1000.0);
    let r = h.dialog_frame(Vec::new());
    h.apply(r);
    assert_eq!(zoom(&h), Some(Value::Float(1000.0)), "previewed");
    set_zoom(&h, 1200.0);
    let r = h.dialog_frame(Vec::new());
    h.apply(r);
    assert_eq!(zoom(&h), Some(Value::Float(1200.0)));
    let r = h.answer_dialog(egui::Key::Escape);
    h.apply(r);
    assert_eq!(zoom(&h), before, "Cancel takes the preview back");
    assert!(!h.stage.can_redo(&h.author));
    assert_eq!(h.stage.undo_label(&h.author).map(str::to_owned), undo_label);
    // OK after a preview: one command, one step to undo.
    h.action(&mut viewer, settings());
    set_zoom(&h, 900.0);
    let r = h.dialog_frame(Vec::new());
    h.apply(r);
    set_zoom(&h, 950.0);
    let r = h.dialog_frame(Vec::new());
    h.apply(r);
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1, "{:?}", r.invocations);
    h.apply(r);
    assert_eq!(zoom(&h), Some(Value::Float(950.0)));
    h.stage.undo(&h.author).unwrap();
    assert_eq!(zoom(&h), before, "one undo step");
}

#[test]
fn precompose_dialog_options() {
    use crate::dialogs::Dialog;
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let pre = || Invocation::new(crate::actions::ids::PRE_COMPOSE);
    // Nothing selected: no dialog.
    h.session().lock().selected_layers.clear();
    h.action(&mut viewer, pre());
    assert!(!h.dialogs().is_open());
    // One solid: Leave all attributes is offered; AE's factory choice is
    // Move, and the last choice is remembered (#199).
    h.session().lock().selected_layers = vec![solid.clone()];
    h.action(&mut viewer, pre());
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(Dialog::Precompose(p)) = d.open.as_mut() else {
            panic!("Pre-compose is not open");
        };
        assert!(!p.leave);
        assert!(p.name.ends_with(" Comp 1"), "{}", p.name);
        p.leave = true;
        d.precompose.leave = true;
    }
    h.answer_dialog(egui::Key::Escape);
    h.action(&mut viewer, pre());
    {
        let d = h.dialogs();
        let d = d.lock();
        let Some(Dialog::Precompose(p)) = d.open.as_ref() else {
            panic!("Pre-compose is not open");
        };
        assert!(p.leave, "the last choice is remembered");
    }
    h.answer_dialog(egui::Key::Escape);
    // Two layers: Move all attributes only; OK is one layer.precompose.
    h.session().lock().selected_layers = vec![solid.clone(), shape.clone()];
    h.action(&mut viewer, pre());
    {
        let d = h.dialogs();
        let mut d = d.lock();
        let Some(Dialog::Precompose(p)) = d.open.as_mut() else {
            panic!("Pre-compose is not open");
        };
        assert!(!p.leave);
        assert_eq!(p.name, "Pre-comp 1");
        p.open_new = true;
    }
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "layer.precompose");
    assert_eq!(r.invocations[0].params["mode"], "move");
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    assert_eq!(query::comp_layers(&h.stage, &comp).len(), 1);
    // Open New Composition: the new comp is the active one.
    let active = h.session().lock().active_comp.clone().unwrap();
    assert_ne!(active, comp);
    assert_eq!(query::display_name_of(&h.stage, &active), "Pre-comp 1");
    assert_eq!(query::comp_layers(&h.stage, &active).len(), 2);
}

/// A valid 1×1 RGBA PNG.
pub(super) const PNG_1X1: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 218, 99, 100, 96, 248, 95, 15, 0, 2,
    135, 1, 128, 235, 71, 186, 146, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

/// A folder with a still, a 3-frame sequence in `plates/` and a text file.
fn import_fixture(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bae-import-ui-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("plates")).unwrap();
    std::fs::write(dir.join("logo.png"), PNG_1X1).unwrap();
    for n in 1..=3 {
        std::fs::write(dir.join("plates").join(format!("shot_{n:04}.png")), PNG_1X1).unwrap();
    }
    std::fs::write(dir.join("readme.txt"), b"notes").unwrap();
    dir
}

/// Opening a project keeps the audio device opened at startup, so Play on a
/// comp with audio runs on the device clock. Skipped without an output device.
#[test]
fn playback_after_opening_a_project_uses_the_audio_clock() {
    let mut h = Harness::new();
    let session = h.session();
    session.retry_audio();
    let start = std::time::Instant::now();
    while session.lock().audio_device().0 && start.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if !session.lock().audio_device().1 {
        return;
    }
    let (comp, _, _) = h.comp_with_layers();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tone.wav");
    std::fs::write(&file, b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\0\x40").unwrap();
    h.run("item.import", json!({"files":[{"path":file,"name":"tone.wav",
        "attrs":{"has_audio":{"type":"bool","value":true},"duration":{"type":"time","value":88200}}}]}));
    let asset = h
        .stage
        .children(&PrimPath::new(query::ASSETS_FOLDER).unwrap())
        .into_iter()
        .find(|p| query::display_name_of(&h.stage, p) == "tone.wav")
        .unwrap();
    h.run(
        "layer.create",
        json!({"kind":"audio","comp":comp,"source":asset}),
    );
    // What File > Open does to the session.
    session.replace_project();
    session.lock().open_comp(&comp);
    let mut tl = TimelinePanel::default();
    h.action(&mut tl, Invocation::new(crate::actions::ids::PLAY));
    let s = session.lock();
    assert!(
        s.is_playing() && s.audio_clock(),
        "playback runs on the audio clock"
    );
}

#[test]
fn mix_reads_enabled_layers_with_stereo_decibel_levels() {
    let mut h = Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sample.wav");
    std::fs::write(&file, b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\0\x40").unwrap();
    h.run("item.import", json!({"files":[{"path":file,"name":"sample.wav",
        "attrs":{"has_audio":{"type":"bool","value":true},"duration":{"type":"time","value":88200}}}]}));
    let asset = h
        .stage
        .children(&PrimPath::new(query::ASSETS_FOLDER).unwrap())
        .into_iter()
        .find(|p| query::display_name_of(&h.stage, p) == "sample.wav")
        .unwrap();
    let mut tracks = Vec::new();
    for (kind, muted) in [("audio", false), ("footage", false), ("footage", true)] {
        let path = h.run(
            "layer.create",
            json!({"kind":kind,"comp":comp,"source":asset}),
        )["path"]
            .clone();
        tracks.push(path.clone());
        h.run(
            "attr.set",
            json!({"path":path,"attr":"audio_enabled","value":{"type":"bool","value":!muted}}),
        );
        h.run(
            "attr.set_animated",
            json!({"path":path,"attr":"audio:levels","animated":true,"time":0}),
        );
        h.run("attr.set_at",json!({"path":path,"attr":"audio:levels","time":0,"value":{"type":"vec2","value":[0.0,-6.0206]}}));
    }
    let mut mix = bae_media::mix::AudioMix::from_stage(&h.stage, &comp);
    let mut block = [[0.0; 2]; 2];
    mix.render(0, 8_000, &mut block).unwrap();
    assert!(
        (block[0][0] - 1.0).abs() < 1e-5 && (block[0][1] - 0.5).abs() < 1e-5,
        "{block:?}"
    );
    assert_eq!(block[1], [0.0; 2]);
    let mut builder = AppBuilder::new();
    builder.add_module(bae_effects::EffectsModule);
    let defs = builder
        .build()
        .get_registry::<bae_model::EffectDef>()
        .unwrap();
    for name in [
        "ADBE Aud Stereo Mixer",
        "ADBE Aud Reverse",
        "ADBE Aud HiLo",
        "ADBE Param EQ",
        "ADBE Aud BT",
        "ADBE Aud Delay",
        "ADBE Aud Reverb",
    ] {
        assert!(
            defs.snapshot()
                .iter()
                .any(|entry| entry.item().match_name == name),
            "{name}"
        );
    }
    bae_motion::effect::register_effect_commands(&mut h.reg, defs);
    let effect = h.run(
        "effect.apply",
        json!({"layers":[tracks[0]],"match_name":"ADBE Aud Stereo Mixer"}),
    )["effects"][0]
        .clone();
    h.run(
        "attr.set",
        json!({"path":effect,"attr":"param:0004","value":{"type":"float","value":-100.0}}),
    );
    let read = |h: &Harness| {
        let mut sample = [[0.0; 2]];
        bae_media::mix::AudioMix::from_stage(&h.stage, &comp)
            .render(0, 8000, &mut sample)
            .unwrap();
        sample[0]
    };
    let pan = read(&h);
    assert!(
        (pan[0] - 1.5).abs() < 1e-5 && (pan[1] - 0.25).abs() < 1e-5,
        "{pan:?}"
    );
    h.run(
        "attr.set",
        json!({"path":effect,"attr":"enabled","value":{"type":"bool","value":false}}),
    );
    assert_eq!(read(&h), block[0]);

    // Distinguish the two enabled sources, then toggle the switches independently.
    h.run(
        "attr.set_at",
        json!({"path":tracks[1],"attr":"audio:levels","time":0,
        "value":Value::Vec2([-6.0206,-12.0412])}),
    );
    let mut switch = |layer: usize, attr: &str, on: bool, expected: f32| {
        h.run(
            "attr.set",
            json!({"path":tracks[layer],"attr":attr,"value":Value::Bool(on)}),
        );
        bae_media::mix::AudioMix::from_stage(&h.stage, &comp)
            .render(0, 8000, &mut block)
            .unwrap();
        assert!(
            (block[0][0] - expected).abs() < 1e-5,
            "{attr}={on}: {block:?}"
        );
    };
    switch(2, "solo", true, 0.75); // a muted solo does not suppress the mix
    switch(0, "solo", true, 0.5);
    switch(0, "enabled", false, 0.5); // eye does not mute sound
    switch(0, "audio_enabled", false, 0.25); // last audible solo muted
    switch(0, "audio_enabled", true, 0.5);
}

#[test]
fn audio_assistant_creates_three_frame_sampled_sliders_in_one_undo() {
    let mut h = Harness::new();
    let mut builder = AppBuilder::new();
    builder.add_module(bae_effects::EffectsModule);
    let defs = builder
        .build()
        .get_registry::<bae_model::EffectDef>()
        .unwrap();
    bae_motion::effect::register_effect_commands(&mut h.reg, defs);
    let comp: PrimPath = serde_json::from_value(
        h.run(
            "comp.create",
            json!({"width":32,"height":32,"duration":Time::ONE_SECOND}),
        )["path"]
            .clone(),
    )
    .unwrap();
    h.session().lock().open_comp(&comp);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("amplitude.wav");
    // Match the analysis rate so that even the first frame has an exact RMS.
    let rate = 48_000_u32;
    let byte_rate = 4 * rate;
    let mut bytes = Vec::from(*b"RIFF");
    bytes.extend((36 + byte_rate).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    bytes.extend(rate.to_le_bytes());
    bytes.extend(byte_rate.to_le_bytes());
    bytes.extend(b"\x04\0\x10\0data");
    bytes.extend(byte_rate.to_le_bytes());
    for _ in 0..rate {
        bytes.extend(8192i16.to_le_bytes());
        bytes.extend((-16384i16).to_le_bytes());
    }
    std::fs::write(&file, bytes).unwrap();
    h.run("item.import",json!({"files":[{"path":file,"name":"amplitude.wav","attrs":{"has_audio":{"type":"bool","value":true}}}]}));
    let asset = h
        .stage
        .children(&PrimPath::new(query::ASSETS_FOLDER).unwrap())[0]
        .clone();
    h.run(
        "layer.create",
        json!({"comp":comp,"source":asset,"kind":"audio"}),
    );
    let mut timeline = TimelinePanel::default();
    h.action(
        &mut timeline,
        Invocation::new("motion.anim.convert_audio_to_keyframes"),
    );
    let deadline = crate::tests::hang_deadline();
    let result = loop {
        let req = h.dialog_frame(vec![]);
        if let Some(inv) = req.invocations.into_iter().next() {
            break inv;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "analysis did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(3));
    };
    let path: PrimPath =
        serde_json::from_value(h.run(&result.id, result.params)["path"].clone()).unwrap();
    let sliders = bae_motion::effect::effects_of(&h.stage, &path);
    assert_eq!(sliders.len(), 3);
    let info = query::comp_info(&h.stage, &comp).unwrap();
    for (effect, expected) in sliders.iter().zip([25.0, 50.0, 37.5]) {
        let attr = query::attr_spec(&h.stage, effect, &bae_model::effect::param_attr(1)).unwrap();
        assert_eq!(attr.keyframes.len(), info.frame_count() as usize);
        assert_eq!(attr.keyframes[&Time::ZERO].value, Value::Float(expected));
    }
    h.stage.undo(&h.author).unwrap();
    assert!(h.stage.prim(&path).is_none());
}

#[test]
fn import_probes_files_sequences_and_folders() {
    let dir = import_fixture("probe");
    let defaults = crate::import::ImportDefaults::default();
    let probed = crate::import::probe(
        &[
            dir.join("logo.png"),
            dir.join("plates").join("shot_0002.png"),
            dir.join("plates").join("shot_0003.png"),
            dir.join("readme.txt"),
        ],
        &defaults,
    );
    let names: Vec<_> = probed
        .files
        .iter()
        .map(|f| f.name.clone().unwrap())
        .collect();
    // One numbered frame imports its whole sequence, once, named like AE.
    assert_eq!(names, ["logo.png", "shot_[0001-0003].png"]);
    assert_eq!(probed.files[0].attrs.get("width"), Some(&Value::Int(1)));
    assert_eq!(probed.failed, ["readme.txt"]);
    // A dropped folder keeps its name as a project folder.
    let probed = crate::import::probe(&[dir.join("plates")], &defaults);
    assert_eq!(probed.files.len(), 1);
    assert_eq!(probed.files[0].folder.as_deref(), Some("plates"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

struct Picker(std::sync::Mutex<Vec<Vec<std::path::PathBuf>>>);

impl bae_ui::files::FilePicker for Picker {
    fn open(&self, _: &bae_ui::files::OpenRequest) -> Vec<std::path::PathBuf> {
        let mut answers = self.0.lock().unwrap();
        if answers.is_empty() {
            Vec::new()
        } else {
            answers.remove(0)
        }
    }
}

#[test]
fn double_l_reveals_the_imported_audio_layer_waveform() {
    let mut h = Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tone.wav");
    // One mono 16-bit PCM sample at 8 kHz.
    std::fs::write(&file,b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\xff\x3f").unwrap();
    let probed = crate::import::probe(std::slice::from_ref(&file), &Default::default());
    h.run("item.import", json!({"files":probed.files}));
    let asset = h
        .stage
        .children(&PrimPath::new(query::ASSETS_FOLDER).unwrap())
        .into_iter()
        .find(|p| query::display_name_of(&h.stage, p) == "tone.wav")
        .unwrap();
    let layer = PrimPath::new(
        h.run(
            "layer.create",
            json!({"comp":comp,"kind":"footage","source":asset}),
        )["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        bae_media::audio::layer_footage(&h.stage, &layer)
            .and_then(|asset| bae_media::audio::imported_from(&asset))
            .unwrap()
            .canonicalize()
            .unwrap(),
        file.canonicalize().unwrap()
    );
    h.session().lock().selected_layers = vec![layer.clone()];
    let mut panel = TimelinePanel::default();
    for expected in ["audio:levels", "audio:waveform"] {
        h.action(
            &mut panel,
            Invocation::with_params(
                crate::actions::ids::REVEAL,
                json!({"what":"audio:levels","add":false}),
            ),
        );
        assert_eq!(
            h.session().lock().reveal.get(&layer),
            Some(&crate::session::Reveal::Attrs(vec![expected.into()]))
        );
    }
}

#[test]
fn import_file_and_files_dropped_on_the_project_panel() {
    let dir = import_fixture("ui");
    let mut h = Harness::new();
    // File > Import > File: the picker's files become one item.import.
    h.resources
        .insert(bae_ui::files::SharedFilePicker::new(Picker(
            std::sync::Mutex::new(vec![vec![dir.join("logo.png")]]),
        )));
    let mut project = ProjectPanel::default();
    let r = h.action(
        &mut project,
        Invocation::new(crate::actions::ids::IMPORT_FILE),
    );
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "item.import");
    h.apply(r);
    let assets = PrimPath::new(query::ASSETS_FOLDER).unwrap();
    let names = |h: &Harness| -> Vec<String> {
        h.stage
            .children(&assets)
            .iter()
            .map(|c| query::display_name_of(&h.stage, c))
            .collect()
    };
    assert_eq!(names(&h), ["logo.png"]);
    // Cancelled: nothing.
    let r = h.action(
        &mut project,
        Invocation::new(crate::actions::ids::IMPORT_FILE),
    );
    assert!(r.invocations.is_empty());
    // A folder dropped from Finder / Explorer onto the panel.
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
        dropped_files: vec![std::sync::Arc::new(Dropped(dir.join("plates")))],
        ..Default::default()
    };
    let mut requests = PanelRequests::default();
    let id = PanelId::new("project");
    let mut out = h.ctx.run_ui(raw, |ui| {
        let mut cx = PanelContext::new(
            &id,
            "project",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        project.ui(ui, &mut cx);
    });
    out.textures_delta.clear();
    assert_eq!(requests.invocations.len(), 1, "{:?}", requests.invocations);
    h.apply(requests);
    assert_eq!(names(&h), ["logo.png", "plates"]);
    // An unreadable file: an alert, no import.
    let r = h.action(
        &mut project,
        Invocation::new(crate::actions::ids::IMPORT_FILE),
    );
    assert!(r.invocations.is_empty());
    h.resources
        .insert(bae_ui::files::SharedFilePicker::new(Picker(
            std::sync::Mutex::new(vec![vec![dir.join("readme.txt")]]),
        )));
    let r = h.action(
        &mut project,
        Invocation::new(crate::actions::ids::IMPORT_FILE),
    );
    assert!(r.invocations.is_empty());
    assert!(matches!(
        h.dialogs().lock().open,
        Some(crate::dialogs::Dialog::Alert { .. })
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

/// AE 26: the rocket after New Composition opens Project Settings (its
/// renderer); its tooltip is AE's.
#[test]
fn project_render_settings_button_opens_project_settings() {
    let h = Harness::new();
    let mut project = ProjectPanel::default();
    h.frame("project", &mut project, Vec::new());
    let rocket = project.new_comp_button.expect("drawn").center() + egui::vec2(23.0, 0.0);
    let mut events = Vec::new();
    pointer(&mut events, rocket, Some(true));
    h.frame("project", &mut project, events);
    let mut events = Vec::new();
    pointer(&mut events, rocket, Some(false));
    let r = h.frame("project", &mut project, events);
    let ids: Vec<_> = r.invocations.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["motion.file.project_settings"]);
}

/// An After Effects project dropped on the Project panel is imported, as in
/// AE; dropped on a comp or the timeline, or anywhere else in the window
/// (no panel takes it), it opens (#866).
#[test]
fn dropped_aep_imports_into_the_project_panel_and_opens_elsewhere() {
    let h = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let aep = dir.path().join("Film.aep");
    std::fs::write(&aep, b"RIFX").unwrap();
    let raw = |pointer: Option<Pos2>| RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
        dropped_files: vec![std::sync::Arc::new(Dropped(aep.clone()))],
        events: pointer
            .map(|p| vec![egui::Event::PointerMoved(p)])
            .unwrap_or_default(),
        ..Default::default()
    };
    let id = PanelId::new("project");
    let mut untaken = None;
    // The Project panel: imported.
    let mut project = ProjectPanel::default();
    let mut requests = PanelRequests::default();
    let mut out = h.ctx.run_ui(raw(None), |ui| {
        let mut cx = PanelContext::new(
            &id,
            "project",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        project.ui(ui, &mut cx);
        untaken = crate::import::untaken_project_drop(ui.ctx());
    });
    out.textures_delta.clear();
    assert_eq!(untaken, None);
    let ids: Vec<&str> = requests.invocations.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["ae.import"]);
    // A comp or the timeline: opened.
    let mut requests = PanelRequests::default();
    let mut out = h.ctx.run_ui(raw(Some(pos2(200.0, 200.0))), |ui| {
        let mut cx = PanelContext::new(
            &id,
            "composition",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        crate::import::drop_on_panel(ui, &mut cx);
        untaken = crate::import::untaken_project_drop(ui.ctx());
    });
    out.textures_delta.clear();
    assert_eq!(untaken, None);
    assert_eq!(requests.invocations.len(), 1, "{:?}", requests.invocations);
    assert_eq!(
        requests.invocations[0].id,
        bae_ui::action::ids::OPEN_PROJECT
    );
    assert_eq!(
        requests.invocations[0].params["path"].as_str(),
        Some(aep.to_string_lossy().as_ref())
    );
    // Elsewhere: no panel takes it, so the window opens it.
    let mut out = h.ctx.run_ui(raw(None), |ui| {
        untaken = crate::import::untaken_project_drop(ui.ctx());
    });
    out.textures_delta.clear();
    assert_eq!(untaken, Some(aep));
}

/// A BAE project dropped anywhere opens, the Project panel included (BAE
/// does not import its own projects).
#[test]
fn dropped_bae_project_opens_wherever_it_lands() {
    let h = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let baez = dir.path().join("片子.baez");
    std::fs::write(&baez, b"PK").unwrap();
    let raw = |pointer: Option<Pos2>| RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
        dropped_files: vec![std::sync::Arc::new(Dropped(baez.clone()))],
        events: pointer
            .map(|p| vec![egui::Event::PointerMoved(p)])
            .unwrap_or_default(),
        ..Default::default()
    };
    let opens = |requests: &PanelRequests| {
        let ids: Vec<_> = requests
            .invocations
            .iter()
            .map(|i| (i.id.as_str(), i.params["path"].as_str()))
            .collect();
        assert_eq!(
            ids,
            [(bae_ui::action::ids::OPEN_PROJECT, baez.to_str())],
            "{:?}",
            requests.invocations
        );
    };
    let id = PanelId::new("project");
    let mut untaken = None;
    let mut project = ProjectPanel::default();
    let mut requests = PanelRequests::default();
    let mut out = h.ctx.run_ui(raw(None), |ui| {
        let mut cx = PanelContext::new(
            &id,
            "project",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        project.ui(ui, &mut cx);
        untaken = crate::import::untaken_project_drop(ui.ctx());
    });
    out.textures_delta.clear();
    assert_eq!(untaken, None);
    opens(&requests);
    let mut requests = PanelRequests::default();
    let mut out = h.ctx.run_ui(raw(Some(pos2(200.0, 200.0))), |ui| {
        let mut cx = PanelContext::new(
            &id,
            "composition",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        crate::import::drop_on_panel(ui, &mut cx);
        untaken = crate::import::untaken_project_drop(ui.ctx());
    });
    out.textures_delta.clear();
    assert_eq!(untaken, None);
    opens(&requests);
    let mut out = h.ctx.run_ui(raw(None), |ui| {
        untaken = crate::import::untaken_project_drop(ui.ctx());
    });
    out.textures_delta.clear();
    assert_eq!(untaken, Some(baez));
}

/// AE: double-clicking the empty part of the Project panel opens Import File
/// (the same command as File > Import > File); a click there deselects.
#[test]
fn double_clicking_the_empty_project_panel_opens_import_file() {
    let mut h = Harness::new();
    h.run("comp.create", json!({"name": "Main"}));
    let mut project = ProjectPanel::default();
    h.frame("project", &mut project, Vec::new());
    let comp = query::comps(&h.stage)[0].clone();
    h.session().lock().selected_items = vec![comp];
    let empty = pos2(400.0, 700.0);
    let click = |h: &Harness, project: &mut ProjectPanel| {
        let mut events = Vec::new();
        pointer(&mut events, empty, Some(true));
        pointer(&mut events, empty, Some(false));
        h.frame("project", project, events)
    };
    let first = click(&h, &mut project);
    assert!(first.invocations.is_empty(), "{:?}", first.invocations);
    assert!(h.session().lock().selected_items.is_empty());
    let second = click(&h, &mut project);
    let ids: Vec<_> = second.invocations.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, [crate::actions::ids::IMPORT_FILE]);
}

/// AE: a comp or footage item dropped on the Project panel's New Composition
/// button makes a comp from it at once (its settings, the item as its layer)
/// and opens it; a folder is not taken; several items open the New Comp from
/// Selection dialog.
#[test]
fn items_dropped_on_new_composition_make_a_comp_from_them() {
    use crate::project::ItemDrag;
    let mut h = Harness::new();
    let source = PrimPath::new(
        h.run(
            "comp.create",
            json!({"name": "Shot", "width": 640, "height": 360, "fps": 25}),
        )["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let folder = PrimPath::new(
        h.run("folder.create", json!({"name": "Folder"}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let mut project = ProjectPanel::default();
    crate::drag_feedback::install(&h.ctx);
    h.frame("project", &mut project, Vec::new());
    let button = project.new_comp_button.expect("drawn").center();
    let drop = |h: &Harness, project: &mut ProjectPanel, items: Vec<PrimPath>| {
        egui::DragAndDrop::set_payload(&h.ctx, ItemDrag(items));
        let mut events = Vec::new();
        pointer(&mut events, button, None);
        h.frame("project", project, events);
        let taken = crate::drag_feedback::accepted(&h.ctx);
        let mut events = Vec::new();
        pointer(&mut events, button, Some(false));
        (taken, h.frame("project", project, events))
    };
    let (taken, r) = drop(&h, &mut project, vec![folder]);
    assert!(!taken, "a folder makes no comp");
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    let (taken, r) = drop(&h, &mut project, vec![source.clone()]);
    assert!(taken);
    let ids: Vec<_> = r.invocations.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["comp.create_from_items"]);
    assert!(!h.dialogs().is_open(), "one item: no dialog");
    let before = query::comps(&h.stage);
    h.apply(r);
    h.frame("project", &mut project, Vec::new());
    let new: Vec<_> = query::comps(&h.stage)
        .into_iter()
        .filter(|c| !before.contains(c))
        .collect();
    assert_eq!(new.len(), 1);
    let info = query::comp_info(&h.stage, &new[0]).unwrap();
    assert_eq!((info.width, info.height), (640, 360));
    assert_eq!(info.frame_rate, bae_model::FrameRate::FPS_25);
    let layers = query::comp_layers(&h.stage, &new[0]);
    assert_eq!(layers.len(), 1);
    assert_eq!(
        query::static_value(&h.stage.prim(&layers[0]).unwrap(), "source"),
        Some(Value::PrimRef(source.clone()))
    );
    assert_eq!(h.session().lock().active_comp.as_ref(), Some(&new[0]));
    // Several items: the dialog asks first.
    let (taken, r) = drop(&h, &mut project, vec![source, new[0].clone()]);
    assert!(taken);
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    assert!(h.dialogs().is_open());
}

#[test]
fn preferences_reach_new_layers_comps_and_imports() {
    let mut prefs = bae_prefs::Preferences::default();
    assert!(prefs.set("labels.label_default_null", 9));
    assert!(prefs.set("labels.label_default_comp", 11));
    assert!(prefs.set("composition.create_layers_at_comp_start", false));
    assert!(prefs.set("import.still_footage_duration_mode", "fixed_duration"));
    assert!(prefs.set("import.still_footage_duration_timecode", "0:00:05:00"));
    assert!(prefs.set("labels.label_default_still", 12));
    let mut h = Harness::new();
    h.resources
        .insert(std::sync::Arc::new(bae_prefs::PrefsStore::new(
            prefs.clone(),
        )));
    let mut viewer = CompositionViewer::new(None);
    // New Composition: the comp gets the Composition label.
    let r = h.new_comp_requests(&mut viewer);
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let comp = h.session().lock().active_comp.clone().unwrap();
    let value =
        |h: &Harness, p: &PrimPath, a: &str| query::static_value(&h.stage.prim(p).unwrap(), a);
    assert_eq!(value(&h, &comp, "label"), Some(Value::Int(11)));
    // A new null at 2 s: Create Layers at Composition Start Time is off.
    let info = query::comp_info(&h.stage, &comp).unwrap();
    h.session().lock().set_time(&info, Time::from_seconds(2.0));
    let r = h.action(
        &mut viewer,
        Invocation::with_params(crate::actions::ids::NEW_LAYER, json!({"kind": "null"})),
    );
    h.apply(r);
    let null = query::comp_layers(&h.stage, &comp)[0].clone();
    assert_eq!(value(&h, &null, "label"), Some(Value::Int(9)));
    assert_eq!(
        query::layer_timing(&h.stage, &null).start_time,
        Time::from_seconds(2.0)
    );
    // Import: a still gets the fixed duration and the Still label.
    let dir = import_fixture("prefs");
    let plain = crate::import::probe(&[dir.join("logo.png")], &Default::default());
    assert!(!plain.files[0].attrs.contains_key("duration"));
    let defaults = crate::import::ImportDefaults::of(&prefs);
    let still = crate::import::probe(&[dir.join("logo.png")], &defaults);
    let attrs = &still.files[0].attrs;
    assert_eq!(
        attrs.get("duration"),
        Some(&Value::Time(Time::from_seconds(5.0)))
    );
    assert_eq!(attrs.get("label"), Some(&Value::Int(12)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every AE default shortcut of a command that runs is in the AE keymap (the
/// shell's own `ae` keymap or the motion workspace's bindings), with AE's chord
/// for this platform and AE's panel scope; no chord is bound twice.
#[test]
fn ae_default_shortcuts_of_working_commands_are_bound() {
    use crate::catalog::{BOUND_ELSEWHERE, NATIVE, SHADOWED, keys};
    let base = bae_ui::presets::ae_keymap();
    let motion = crate::actions::bindings();
    let mut all = base.bindings.clone();
    all.extend(motion.bindings.iter().cloned());
    let keymap = bae_ui::Keymap::new("test", all);
    assert!(keymap.conflicts().is_empty(), "{:?}", keymap.conflicts());
    // The shell binds the third AE workspace slot by position (AE's Learn
    // workspace is not in BAE).
    const SLOT_KEYS: &[&str] = &["Shift+F12"];
    let mac = cfg!(target_os = "macos");
    let mut missing = Vec::new();
    let mut active = 0;
    for k in keys() {
        if !k.status.works()
            || k.flags & (NATIVE | BOUND_ELSEWHERE | SHADOWED) != 0
            || !crate::catalog::in_own_panel(k)
        {
            continue;
        }
        let params: serde_json::Value = if k.params.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_str(k.params).unwrap()
        };
        let mut any = false;
        for chord in k.chords(mac) {
            let Ok(parsed) = bae_ui::Chord::parse(&chord) else {
                continue;
            };
            any = true;
            let bound = keymap
                .bindings
                .iter()
                .find(|b| b.chord == parsed && b.when.as_deref() == k.scope());
            match bound {
                Some(b)
                    if b.action == k.action
                        && (b.params == params || SLOT_KEYS.contains(&chord.as_str())) => {}
                other => missing.push(format!(
                    "{}/{} {chord}: {:?}",
                    k.context,
                    k.command,
                    other.map(|b| (&b.action, &b.params))
                )),
            }
        }
        active += usize::from(any);
    }
    assert!(missing.is_empty(), "{missing:#?}");
    assert!(active > 100, "only {active} AE shortcuts active");
}

/// A command another module implements gets AE's default shortcut when the app
/// starts, without a catalog change; further variants of commands the motion
/// workspace already runs do not.
#[test]
fn ae_shortcuts_follow_other_modules_handlers() {
    struct Center;
    impl bae_ui::ActionHandler for Center {
        fn actions(&self) -> Vec<String> {
            vec!["motion.window.console".into()]
        }
        fn handle(&self, _: &Invocation, _: &mut PanelContext<'_>) -> bool {
            true
        }
    }
    #[derive(Debug)]
    struct CenterModule;
    impl bae_app::AppModule for CenterModule {
        fn name(&self) -> &str {
            "center"
        }
        fn build(&self, app: &mut AppBuilder) {
            let h: std::sync::Arc<dyn bae_ui::ActionHandler> = std::sync::Arc::new(Center);
            let _ = app.register_arc::<dyn bae_ui::ActionHandler>("center", h);
        }
    }
    let bound = |with_module: bool| {
        let mut b = AppBuilder::new();
        b.add_module(bae_ui::UiModule)
            .add_module(crate::MotionUiModule);
        if with_module {
            b.add_module(CenterModule);
        }
        let mut app = b.build();
        app.registry::<bae_ui::KeymapBindings>()
            .snapshot()
            .iter()
            .flat_map(|e| e.item().bindings.clone())
            .map(|b| (b.chord.to_string(), b.action, b.params))
            .collect::<Vec<_>>()
    };
    let center = |v: &[(String, String, serde_json::Value)]| {
        v.iter()
            .filter(|(_, a, _)| a == "motion.window.console")
            .map(|(c, ..)| c.clone())
            .collect::<Vec<_>>()
    };
    assert!(center(&bound(false)).is_empty());
    let with = bound(true);
    // AE's Show Console shortcut.
    assert!(!center(&with).is_empty());
    // motion.reveal runs ("animated"); its unimplemented variants stay unbound.
    assert!(
        !with
            .iter()
            .any(|(_, a, p)| a == "motion.reveal" && p["what"] == "modified"),
        "variants of a working command wait for the catalog"
    );
}

/// Layer ▸ Transform: Fit to Comp fills the comp with the layer's content, Fit to
/// Comp Width keeps the aspect, Flip negates the scale, Center In View puts the
/// anchor point in the middle of the comp; each is one undo step.
#[test]
fn layer_transform_menu_commands() {
    use crate::actions::ids;
    use bae_anim::glam::{DVec2, DVec3};
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let mut tl = TimelinePanel::default();
    let run = |h: &mut Harness, tl: &mut TimelinePanel, layer: &PrimPath, id: &str| {
        h.session().lock().selected_layers = vec![layer.clone()];
        let r = h.action(tl, Invocation::new(id));
        h.apply(r);
    };
    // The layer's content box in the comp (min x, min y, max x, max y), its transform.
    let world = |h: &Harness, layer: &PrimPath| {
        let c = bae_anim::Evaluator::new()
            .evaluate_comp(&h.stage, &comp, Time::ZERO)
            .unwrap();
        let l = c.layers.iter().find(|l| &l.path == layer).unwrap();
        let (a, b) = crate::render::layer_bounds(l).unwrap();
        let p = |v: DVec2| l.world_matrix.transform_point3(DVec3::new(v.x, v.y, 0.0));
        let (a, b) = (p(a), p(b));
        let r = |v: f64| (v * 1000.0).round() / 1000.0;
        (
            [
                r(a.x.min(b.x)),
                r(a.y.min(b.y)),
                r(a.x.max(b.x)),
                r(a.y.max(b.y)),
            ],
            l.transform,
        )
    };
    run(&mut h, &mut tl, &shape, ids::FIT_TO_COMP);
    assert_eq!(world(&h, &shape).0, [0.0, 0.0, 640.0, 360.0]);
    h.stage.undo(&h.author).unwrap();
    run(&mut h, &mut tl, &shape, ids::FIT_TO_COMP_WIDTH);
    let (bounds, t) = world(&h, &shape);
    assert_eq!((bounds[0], bounds[2]), (0.0, 640.0));
    assert!((t.scale.x - t.scale.y).abs() < 1e-9, "keeps the aspect");
    run(&mut h, &mut tl, &solid, ids::FLIP_HORIZONTAL);
    assert_eq!(world(&h, &solid).1.scale.x, -100.0);
    h.run(
        "attr.set_at",
        json!({"path": solid, "attr": "transform:position", "time": 0,
               "value": {"type": "vec3", "value": [10.0, 20.0, 0.0]}}),
    );
    run(&mut h, &mut tl, &solid, ids::CENTER_IN_VIEW);
    let p = world(&h, &solid).1.position;
    assert_eq!((p.x, p.y), (320.0, 180.0));
}

/// Layer ▸ Transform on a 200 × 100 solid of an 800 × 600 comp, by AE 26.2.1's
/// numbers: Fit takes the turn and the flip away, Reset gives what a new layer
/// has, Center Anchor Point goes by the masks, Center In View puts a 3D layer
/// in front of the camera, at its zoom.
#[test]
fn layer_transform_commands_give_aes_values() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let comp = h.run("comp.create", json!({"width": 800, "height": 600}))["path"].clone();
    let comp: PrimPath = serde_json::from_value(comp).unwrap();
    h.session().lock().open_comp(&comp);
    let mut tl = TimelinePanel::default();
    let vec = |v: [f64; 3]| Value::Vec3(v);
    let flat = [
        ("position", vec([500.0, 400.0, 0.0])),
        ("rotation", Value::Float(10.0)),
        ("scale", vec([-80.0, 120.0, 100.0])),
        ("anchor_point", vec([20.0, 90.0, 0.0])),
    ];
    let mut deep = flat.to_vec();
    deep.extend([
        ("position", vec([500.0, 400.0, -30.0])),
        ("orientation", vec([0.0, 20.0, 0.0])),
        ("rotation_x", Value::Float(5.0)),
    ]);
    let zero = |a: &'static str| (a, vec([0.0; 3]));
    type Values = Vec<(&'static str, Value)>;
    // What it is, the command, the layer's values before and after.
    type Case<'a> = (&'a str, &'a str, &'a [(&'static str, Value)], Values);
    let cases: [Case<'_>; 9] = [
        (
            "solid",
            ids::FIT_TO_COMP,
            &flat,
            vec![
                ("position", vec([80.0, 540.0, 0.0])),
                ("scale", vec([400.0, 600.0, 100.0])),
                ("rotation", Value::Float(0.0)),
            ],
        ),
        (
            "solid",
            ids::FIT_TO_COMP_WIDTH,
            &flat,
            vec![("scale", vec([400.0, 400.0, 100.0]))],
        ),
        (
            "3d",
            ids::FIT_TO_COMP_HEIGHT,
            &deep,
            vec![
                ("scale", vec([600.0, 600.0, 100.0])),
                zero("orientation"),
                ("rotation_x", Value::Float(0.0)),
            ],
        ),
        (
            "solid",
            ids::RESET_TRANSFORM,
            &flat,
            vec![
                ("position", vec([400.0, 300.0, 0.0])),
                ("anchor_point", vec([100.0, 50.0, 0.0])),
                ("scale", vec([100.0; 3])),
            ],
        ),
        (
            "null",
            ids::RESET_TRANSFORM,
            &flat,
            vec![
                ("position", vec([400.0, 300.0, 0.0])),
                zero("anchor_point"),
                ("opacity", Value::Float(0.0)),
            ],
        ),
        (
            "shape",
            ids::RESET_TRANSFORM,
            &flat,
            vec![zero("anchor_point")],
        ),
        (
            "masked",
            ids::CENTER_ANCHOR,
            &flat,
            // Two masks, over x 20 to 180 and y 10 to 95.
            vec![("anchor_point", vec([100.0, 52.5, 0.0]))],
        ),
        (
            "3d",
            ids::CENTER_IN_VIEW,
            &deep,
            vec![("position", vec([400.0, 300.0, 0.0]))],
        ),
        (
            "3d camera",
            ids::CENTER_IN_VIEW,
            &deep,
            vec![("position", vec([320.1314, 353.2457, 212.9829]))],
        ),
    ];
    for (what, id, before, after) in cases {
        let kind = match what {
            "null" | "shape" => what,
            _ => "solid",
        };
        let params = json!({"comp": comp, "kind": kind, "size": [200, 100]});
        let layer = h.run("layer.create", params)["path"].clone();
        let layer: PrimPath = serde_json::from_value(layer).unwrap();
        let set = |h: &mut Harness, layer: &PrimPath, attr: &str, v: Value| {
            let attr = format!("transform:{attr}");
            h.run("attr.set", json!({"path": layer, "attr": attr, "value": v}));
        };
        if what.starts_with("3d") {
            let on = json!({"layers": [layer], "attr": "three_d", "value": Value::Bool(true)});
            h.run("layer.set_attr", on);
        }
        if what == "masked" {
            for [x, y, u, v] in [[20.0, 10.0, 90.0, 60.0], [120.0, 30.0, 180.0, 95.0]] {
                let square = bae_model::BezierPath {
                    vertices: vec![[x, y], [u, y], [u, v], [x, v]],
                    in_tangents: vec![[0.0; 2]; 4],
                    out_tangents: vec![[0.0; 2]; 4],
                    closed: true,
                    ..Default::default()
                };
                h.run(
                    "mask.create",
                    json!({"layer": layer, "kind": "path", "path": square}),
                );
            }
        }
        if what == "3d camera" {
            let camera = h.run("layer.create", json!({"comp": comp, "kind": "camera"}));
            let camera: PrimPath = serde_json::from_value(camera["path"].clone()).unwrap();
            set(&mut h, &camera, "position", vec([700.0, 100.0, -800.0]));
            set(
                &mut h,
                &camera,
                "point_of_interest",
                vec([400.0, 300.0, 0.0]),
            );
            let zoom = json!({"path": camera, "attr": "camera:zoom", "value": Value::Float(10000.0 / 9.0)});
            h.run("attr.set", zoom);
        }
        for (attr, v) in before {
            set(&mut h, &layer, attr, v.clone());
        }
        h.session().lock().selected_layers = vec![layer.clone()];
        let r = h.action(&mut tl, Invocation::new(id));
        assert_eq!(r.invocations.len(), 1, "{what} {id}: one undo step");
        h.apply(r);
        for (attr, want) in after {
            let view = h.stage.prim(&layer).unwrap();
            let got = query::static_value(&view, &format!("transform:{attr}"));
            let numbers = |v: &Value| match v {
                Value::Vec3(v) => *v,
                v => [v.as_f64().unwrap(), 0.0, 0.0],
            };
            let (a, b) = (numbers(got.as_ref().unwrap()), numbers(&want));
            let off = a
                .iter()
                .zip(b)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            assert!(off < 1e-3, "{what} {id}: {attr} {a:?}, in AE {b:?}");
        }
        h.run("layer.delete", json!({"layers": [layer]}));
    }
}

/// Layer ▸ Switches, 3D Layer, Quality, Edit ▸ Label: each is one undo step on
/// the selected layers, AE's toggle rule (on for all unless all are on), and
/// the menu shows check marks for the selection's state.
#[test]
fn layer_switch_menu_commands_and_undo() {
    use crate::actions::{ids, label_of, quality_of, switch_on};
    let mut h = Harness::new();
    let (_comp, solid, shape) = h.comp_with_layers();
    let mut tl = TimelinePanel::default();
    let select = |h: &Harness, layers: &[&PrimPath]| {
        let s = h.session();
        let mut s = s.lock();
        s.selected_layers = layers.iter().map(|l| (*l).clone()).collect();
        s.selected_keys.clear();
    };
    let run = |h: &mut Harness, tl: &mut TimelinePanel, id: &str, params: serde_json::Value| {
        let r = h.action(tl, Invocation::with_params(id, params));
        h.apply(r);
    };
    // Shy: on for both, then off (all on), undo back to on.
    select(&h, &[&solid, &shape]);
    run(&mut h, &mut tl, ids::LAYER_SWITCH, json!({"switch": "shy"}));
    assert!(switch_on(&h.stage, &solid, "shy") && switch_on(&h.stage, &shape, "shy"));
    run(&mut h, &mut tl, ids::LAYER_SWITCH, json!({"switch": "shy"}));
    assert!(!switch_on(&h.stage, &solid, "shy") && !switch_on(&h.stage, &shape, "shy"));
    h.stage.undo(&h.author).unwrap();
    assert!(switch_on(&h.stage, &solid, "shy") && switch_on(&h.stage, &shape, "shy"));
    // Check marks follow the selection.
    let tree = motion_menu_tree();
    let item = |id: &str| {
        tree.items()
            .into_iter()
            .find(|(i, _)| *i == id)
            .unwrap_or_else(|| panic!("no menu item {id}"))
            .1
            .clone()
    };
    let cx = bae_ui::menu::MenuContext::new(&h.stage, &h.resources, "motion");
    let shy = item("menu.layer.switches.shy");
    assert!(shy.is_enabled(&cx) && shy.is_checked(&cx));
    assert!(!item("menu.layer.switches.solo").is_checked(&cx));
    assert!(item("menu.layer.quality.best").is_checked(&cx));
    // Lock, then Unlock All Layers.
    select(&h, &[&solid]);
    run(
        &mut h,
        &mut tl,
        ids::LAYER_SWITCH,
        json!({"switch": "locked"}),
    );
    assert!(switch_on(&h.stage, &solid, "locked"));
    run(&mut h, &mut tl, ids::UNLOCK_ALL_LAYERS, json!(null));
    assert!(!switch_on(&h.stage, &solid, "locked"));
    // Hide Other Video, Show All Video.
    select(&h, &[&shape]);
    run(&mut h, &mut tl, ids::HIDE_OTHER_VIDEO, json!(null));
    assert!(!switch_on(&h.stage, &solid, "enabled") && switch_on(&h.stage, &shape, "enabled"));
    run(&mut h, &mut tl, ids::SHOW_ALL_VIDEO, json!(null));
    assert!(switch_on(&h.stage, &solid, "enabled"));
    h.stage.undo(&h.author).unwrap();
    assert!(
        !switch_on(&h.stage, &solid, "enabled"),
        "Show All Video undoes"
    );
    // 3D Layer and Quality.
    select(&h, &[&solid, &shape]);
    run(
        &mut h,
        &mut tl,
        ids::LAYER_SWITCH,
        json!({"switch": "three_d"}),
    );
    assert!(switch_on(&h.stage, &solid, "three_d") && switch_on(&h.stage, &shape, "three_d"));
    run(&mut h, &mut tl, ids::QUALITY, json!({"quality": "draft"}));
    assert_eq!(quality_of(&h.stage, &solid), "draft");
    assert_eq!(quality_of(&h.stage, &shape), "draft");
    let cx = bae_ui::menu::MenuContext::new(&h.stage, &h.resources, "motion");
    assert!(item("menu.layer.quality.draft").is_checked(&cx));
    assert!(!item("menu.layer.quality.best").is_checked(&cx));
    h.stage.undo(&h.author).unwrap();
    assert_eq!(quality_of(&h.stage, &solid), "best", "one undo step");
    assert_eq!(quality_of(&h.stage, &shape), "best");
    // Label, then Select Label Group.
    select(&h, &[&solid]);
    run(&mut h, &mut tl, ids::LABEL, json!({"label": 9}));
    assert_eq!(label_of(&h.stage, &solid), 9);
    select(&h, &[&shape]);
    run(&mut h, &mut tl, ids::LABEL, json!({"label": 9}));
    select(&h, &[&solid]);
    run(&mut h, &mut tl, ids::SELECT_LABEL_GROUP, json!(null));
    assert_eq!(h.session().lock().selected_layers.len(), 2);
    h.stage.undo(&h.author).unwrap();
    assert_ne!(label_of(&h.stage, &shape), 9);
    // Reveal All Modified Properties.
    run(
        &mut h,
        &mut tl,
        "motion.reveal",
        json!({"what": "modified", "add": false}),
    );
    assert!(matches!(
        h.session().lock().reveal.get(&solid),
        Some(crate::session::Reveal::Modified)
    ));
}

/// Edit ▸ Split Layer follows Preferences ▸ Composition ▸ Create Split Layers
/// Above Original Layer: the new layer goes above the original (default) or
/// below it.
#[test]
fn split_layer_follows_the_preference() {
    for above in [true, false] {
        let mut h = Harness::new();
        let mut prefs = bae_prefs::Preferences::default();
        prefs.set(bae_prefs::keys::SPLIT_LAYERS_ABOVE, above);
        h.resources
            .insert(std::sync::Arc::new(bae_prefs::PrefsStore::new(prefs)));
        let (comp, solid, _shape) = h.comp_with_layers();
        {
            let s = h.session();
            let mut s = s.lock();
            s.selected_layers = vec![solid.clone()];
            let info = query::comp_info(&h.stage, &comp).unwrap();
            s.set_time(&info, Time(Time::FLICKS_PER_SECOND));
        }
        let mut tl = TimelinePanel::default();
        let r = h.action(&mut tl, Invocation::new(crate::actions::ids::SPLIT));
        h.apply(r);
        let layers = query::comp_layers(&h.stage, &comp);
        assert_eq!(layers.len(), 3);
        let i_old = layers.iter().position(|l| *l == solid).unwrap();
        let new = if above {
            &layers[i_old - 1]
        } else {
            &layers[i_old + 1]
        };
        assert_eq!(
            query::layer_timing(&h.stage, new).in_point,
            Time(Time::FLICKS_PER_SECOND),
            "above = {above}: {layers:?}"
        );
        h.stage.undo(&h.author).unwrap();
        assert_eq!(
            query::comp_layers(&h.stage, &comp).len(),
            2,
            "one undo step"
        );
    }
}

/// #204: Edit ▸ Copy / Paste / Cut with layers selected. Paste puts copies
/// above the topmost selected layer (named like Duplicate, selected), one undo
/// step; Cut removes the layers and they still paste, also into another comp.
/// Paste is greyed while the clipboard is empty.
#[test]
fn layer_copy_cut_and_paste() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let mut tl = TimelinePanel::default();
    let run = |h: &mut Harness, tl: &mut TimelinePanel, id: &str| {
        let r = h.action(tl, Invocation::new(id));
        h.apply(r);
        h.frame("timeline", tl, Vec::new());
    };
    let tree = motion_menu_tree();
    let paste_item = tree
        .items()
        .into_iter()
        .find(|(_, s)| s.action == ids::PASTE)
        .unwrap()
        .1
        .clone();
    let paste_enabled = |h: &Harness| {
        paste_item.is_enabled(&bae_ui::menu::MenuContext::new(
            &h.stage,
            &h.resources,
            "motion",
        ))
    };
    assert!(!paste_enabled(&h), "nothing to paste yet");
    // Copy the solid, select the shape (on top), paste: the copy goes above it.
    h.session().lock().selected_layers = vec![solid.clone()];
    run(&mut h, &mut tl, ids::COPY);
    assert!(paste_enabled(&h));
    h.session().lock().selected_layers = vec![shape.clone()];
    run(&mut h, &mut tl, ids::PASTE);
    let layers = query::comp_layers(&h.stage, &comp);
    assert_eq!(layers.len(), 3);
    let pasted = layers[0].clone();
    assert_eq!(layers[1], shape);
    // AE 26.2: still named after its solid, the copy keeps "Solid 1".
    assert_eq!(query::display_name_of(&h.stage, &pasted), "Solid 1");
    assert_eq!(h.session().lock().selected_layers, vec![pasted.clone()]);
    h.stage.undo(&h.author).unwrap();
    assert_eq!(
        query::comp_layers(&h.stage, &comp).len(),
        2,
        "one undo step"
    );
    // Cut the solid, paste into a new comp.
    h.session().lock().selected_layers = vec![solid.clone()];
    run(&mut h, &mut tl, ids::CUT);
    assert!(!h.stage.has_prim(&solid), "Cut removes the layer");
    let other = PrimPath::new(
        h.run("comp.create", json!({"width": 320, "height": 240}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    h.session().lock().open_comp(&other);
    run(&mut h, &mut tl, ids::PASTE);
    let in_other = query::comp_layers(&h.stage, &other);
    assert_eq!(in_other.len(), 1);
    assert_eq!(
        query::layer_kind(&h.stage, &in_other[0]).as_deref(),
        Some("solid")
    );
}

/// Edit ▸ Copy / Paste of keyframes as AE: every selected property of the
/// layer (an effect's too) goes onto the same properties of the target layer
/// from the current time, in one undo step; one property pastes onto a
/// selected property that takes its values; a property without keyframes
/// copies its value, which sets the target's value or keys it when animated.
#[test]
fn keyframes_of_several_properties_copy_and_paste_as_ae() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    bae_motion::effect::register_effect_commands(
        &mut h.reg,
        app.registry::<bae_model::EffectDef>(),
    );
    let (comp, solid, shape) = h.comp_with_layers();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let mut tl = TimelinePanel::default();
    let session = h.session();
    let run = |h: &mut Harness, tl: &mut TimelinePanel, id: &str| {
        let r = h.action(tl, Invocation::new(id));
        h.apply(r);
    };
    let fx = |h: &mut Harness, layer: &PrimPath| {
        PrimPath::new(
            h.run(
                "effect.apply",
                json!({"layers": [layer], "match_name": "ADBE Gaussian Blur 2"}),
            )["effects"][0]
                .as_str()
                .unwrap(),
        )
        .unwrap()
    };
    let (shape_fx, solid_fx) = (fx(&mut h, &shape), fx(&mut h, &solid));
    let key = |h: &mut Harness, path: &PrimPath, attr: &str, t: f64, value: serde_json::Value| {
        let time = Time::from_seconds(t);
        h.run(
            "attr.set_animated",
            json!({"path": path, "attr": attr, "animated": true, "time": time}),
        );
        h.run(
            "attr.set_at",
            json!({"path": path, "attr": attr, "time": time, "value": value}),
        );
    };
    let float = |v: f64| json!({"type": "float", "value": v});
    key(&mut h, &shape, "transform:opacity", 1.0, float(20.0));
    key(&mut h, &shape, "transform:opacity", 2.0, float(80.0));
    key(&mut h, &shape_fx, "param:0001", 1.5, float(30.0));
    let times = |h: &Harness, path: &PrimPath, attr: &str| -> Vec<f64> {
        query::attr_spec(&h.stage, path, attr)
            .map(|s| s.keyframes.keys().map(|t| t.as_seconds()).collect())
            .unwrap_or_default()
    };
    {
        let mut s = session.lock();
        s.selected_layers = vec![shape.clone()];
        s.selected_keys = [
            (&shape, "transform:opacity", 1.0),
            (&shape, "transform:opacity", 2.0),
            (&shape_fx, "param:0001", 1.5),
        ]
        .into_iter()
        .map(|(p, a, t)| bae_motion::KeyRef::new(p.clone(), a, Time::from_seconds(t)))
        .collect();
    }
    run(&mut h, &mut tl, ids::COPY);
    {
        let mut s = session.lock();
        s.selected_layers = vec![solid.clone()];
        s.selected_keys.clear();
        s.selected_props.clear();
        s.set_time(&info, Time::from_seconds(3.0));
    }
    run(&mut h, &mut tl, ids::PASTE);
    assert_eq!(times(&h, &solid, "transform:opacity"), [3.0, 4.0]);
    assert_eq!(times(&h, &solid_fx, "param:0001"), [3.5]);
    let mut selected: Vec<(String, f64)> = session
        .lock()
        .selected_keys
        .iter()
        .map(|k| (k.attr.clone(), k.time.as_seconds()))
        .collect();
    selected.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(
        selected,
        [
            ("param:0001".to_owned(), 3.5),
            ("transform:opacity".to_owned(), 3.0),
            ("transform:opacity".to_owned(), 4.0)
        ],
        "the pasted keyframes are selected"
    );
    h.stage.undo(&h.author).unwrap();
    assert!(
        times(&h, &solid, "transform:opacity").is_empty(),
        "one undo step"
    );
    assert!(times(&h, &solid_fx, "param:0001").is_empty());
    // One property onto another selected one (Opacity keys onto the blur).
    {
        let mut s = session.lock();
        s.selected_layers = vec![shape.clone()];
        s.selected_keys = vec![bae_motion::KeyRef::new(
            shape.clone(),
            "transform:opacity",
            Time::from_seconds(2.0),
        )];
    }
    run(&mut h, &mut tl, ids::COPY);
    {
        let mut s = session.lock();
        s.selected_layers = vec![solid.clone()];
        s.selected_keys.clear();
        s.selected_props = vec![(solid_fx.clone(), "param:0001".into())];
        s.set_time(&info, Time::ONE_SECOND);
    }
    run(&mut h, &mut tl, ids::PASTE);
    assert_eq!(times(&h, &solid_fx, "param:0001"), [1.0]);
    assert!(times(&h, &solid, "transform:opacity").is_empty());
    // A property without keyframes copies its value.
    h.run(
        "attr.set",
        json!({"path": shape, "attr": "transform:rotation", "value": float(45.0)}),
    );
    {
        let mut s = session.lock();
        s.selected_layers = vec![shape.clone()];
        s.selected_keys.clear();
        s.selected_props = vec![(shape.clone(), "transform:rotation".into())];
    }
    run(&mut h, &mut tl, ids::COPY);
    assert!(
        h.session().lock().layer_clipboard.is_empty(),
        "not the layer"
    );
    {
        let mut s = session.lock();
        s.selected_layers = vec![solid.clone()];
        s.selected_props.clear();
    }
    run(&mut h, &mut tl, ids::PASTE);
    let rotation = query::attr_spec(&h.stage, &solid, "transform:rotation").unwrap();
    assert!(rotation.keyframes.is_empty());
    assert_eq!(rotation.value.as_ref().and_then(|v| v.as_f64()), Some(45.0));
    // Onto an animated property: a keyframe at the current time.
    h.session().lock().set_time(&info, Time::from_seconds(2.0));
    h.session().lock().selected_props = vec![(solid_fx.clone(), "param:0001".into())];
    run(&mut h, &mut tl, ids::PASTE);
    assert_eq!(times(&h, &solid_fx, "param:0001"), [1.0, 2.0]);
}

/// The viewer's GPU path with an effect (the user's case): a red solid with
/// Gaussian Blur 25 shows the same image at every preview resolution — with
/// Repeat Edge Pixels a sharp rectangle filling its layer box, without it a
/// blur spreading past the box (not a smaller copy in the box's corner).
#[test]
fn gpu_preview_keeps_blurred_solids_in_their_box() {
    use bae_gpu::viewport::ViewportTextureRegistry;
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut h = Harness::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    let defs = app.registry::<bae_model::EffectDef>();
    bae_motion::effect::register_effect_commands(&mut h.reg, defs);
    h.resources.insert(crate::gpu_preview::PreviewEffects(
        app.registry::<dyn bae_render::Effect>(),
    ));
    let comp = h.run("comp.create", json!({"width": 640, "height": 360}))["path"].clone();
    let solid = h.run(
        "layer.create",
        json!({"comp": comp, "kind": "solid", "color": [1.0, 0.0, 0.0, 1.0], "size": [100, 250]}),
    )["path"]
        .clone();
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "transform:position", "value": {"type": "vec3", "value": [400.0, 180.0, 0.0]}}),
    );
    let fx = h.run(
        "effect.apply",
        json!({"layers": [solid], "match_name": "ADBE Gaussian Blur 2"}),
    )["effects"][0]
        .clone();
    let set = |h: &mut Harness, id: u32, value: serde_json::Value| {
        h.run(
            "attr.set",
            json!({"path": fx, "attr": format!("param:{id:04}"), "value": value}),
        );
    };
    set(&mut h, 1, json!({"type": "float", "value": 25.0}));
    let comp = PrimPath::new(comp.as_str().unwrap()).unwrap();
    let registry = std::sync::Arc::new(ViewportTextureRegistry::new());
    let mut preview = crate::gpu_preview::GpuPreview::with(gpu, registry.clone());
    registry.set_display_handle(preview.viewport(), Some(7));
    // What the viewer draws: the published texture stretched over `rect`;
    // returns the comp-pixel box of texels more than half opaque.
    let mut shown = |h: &Harness, resolution: u32| {
        let evaluated = bae_anim::evaluate_comp(&h.stage, &comp, Time::ZERO).unwrap();
        preview.frame(
            &h.resources,
            &h.stage,
            &evaluated,
            [resolution; 2],
            None,
            false,
        );
        let img = preview
            .frame(
                &h.resources,
                &h.stage,
                &evaluated,
                [resolution; 2],
                None,
                false,
            )
            .expect("image");
        let rc = bae_render::AnimEvaluator::new(None)
            .with_purpose(bae_render::RenderPurpose::Preview)
            .convert(&h.stage, &evaluated, 0)
            .unwrap();
        let request = bae_render::RenderRequest {
            resolution: match resolution {
                1 => bae_render::Resolution::Full,
                2 => bae_render::Resolution::Half,
                _ => bae_render::Resolution::Quarter,
            },
            purpose: bae_render::RenderPurpose::Preview,
            depth: crate::project::render_depth(&h.stage),
            ..bae_render::RenderRequest::full()
        };
        let frame = preview.renderer().render_frame(&rc, &request).unwrap();
        assert!(frame.from_cache, "the frame the preview published");
        let data = preview
            .renderer()
            .read_rgba8(&frame, bae_render::OutputAlpha::Straight)
            .unwrap();
        let size = registry.get(preview.viewport()).unwrap().size;
        assert_eq!(size, [data.width, data.height]);
        let r = img.rect;
        let s = r.width() as i32 / data.width as i32;
        let mut bbox = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for j in 0..data.height as i32 {
            for i in 0..data.width as i32 {
                if data.pixel(i as u32, j as u32)[3] > 128 {
                    let (x, y) = (r.x0 + i * s, r.y0 + j * s);
                    bbox = [
                        bbox[0].min(x),
                        bbox[1].min(y),
                        bbox[2].max(x + s),
                        bbox[3].max(y + s),
                    ];
                }
            }
        }
        bbox
    };
    let close = |a: [i32; 4], b: [i32; 4], tol: i32| (0..4).all(|k| (a[k] - b[k]).abs() <= tol);
    for repeat in [true, false] {
        set(&mut h, 3, json!({"type": "bool", "value": repeat}));
        // Half-opaque at the layer's edges either way (the blur used to come
        // out shifted, cut or as stale pixels for larger layers).
        let full = shown(&h, 1);
        assert!(
            close(full, [350, 55, 450, 305], 1),
            "repeat {repeat}: {full:?}"
        );
        for (resolution, tol) in [(2, 4), (4, 8)] {
            let got = shown(&h, resolution);
            assert!(
                close(got, full, tol),
                "repeat {repeat}, 1/{resolution}: {got:?} vs {full:?}"
            );
        }
    }
}

#[test]
fn expression_errors_reach_the_session_banner_and_timeline() {
    let mut h = Harness::new();
    let (comp, _solid, shape) = h.comp_with_layers();
    h.run(
        "attr.set_expression",
        json!({"path": shape, "attr": "transform:rotation", "source": "nope * 2"}),
    );
    let mut viewer = CompositionViewer::new(None);
    let mut tl = TimelinePanel::default();
    h.frame("composition", &mut viewer, Vec::new());
    let errors = h.session().lock().expr_errors.clone();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].attr, "transform:rotation");
    let index = query::comp_layers(&h.stage, &comp)
        .iter()
        .position(|l| *l == shape)
        .unwrap()
        + 1;
    let text = crate::viewer::errors::describe(&h.stage, &errors[0]);
    let layer = query::display_name_of(&h.stage, &shape);
    let comp_name = query::display_name_of(&h.stage, &comp);
    assert!(
        text.starts_with(&format!(
            "Error at line 1 in property \u{2018}Rotation\u{2019} of layer {index} \
             (\u{2018}{layer}\u{2019}) in comp \u{2018}{comp_name}\u{2019}. "
        )),
        "{text}"
    );
    assert!(text.contains("nope"), "{text}");
    assert!(
        text.ends_with(", an expression was disabled as a result of an error."),
        "{text}"
    );
    // The timeline draws the row with its warning (no invocations).
    h.session()
        .lock()
        .reveal
        .insert(shape.clone(), crate::session::Reveal::Animated);
    assert!(
        h.frame("timeline", &mut tl, Vec::new())
            .invocations
            .is_empty()
    );
    // A project on AE's legacy ExtendScript engine: syntax after ES3 is its
    // syntax error, worded as AE 26.2.1 shows it.
    h.run(
        "project.set_settings",
        json!({"expression_engine": "extendscript"}),
    );
    h.run(
        "attr.set_expression",
        json!({"path": shape, "attr": "transform:rotation", "source": "var a = 2;\na ** 3"}),
    );
    h.frame("composition", &mut viewer, Vec::new());
    let errors = h.session().lock().expr_errors.clone();
    assert_eq!(
        crate::viewer::errors::describe(&h.stage, &errors[0]),
        format!(
            "Error at line 2 in property \u{2018}Rotation\u{2019} of layer {index} \
             (\u{2018}{layer}\u{2019}) in comp \u{2018}{comp_name}\u{2019}. Expected: ;, \
             an expression was disabled as a result of an error."
        )
    );
    // Fixed: the errors go away.
    h.run(
        "attr.set_expression",
        json!({"path": shape, "attr": "transform:rotation", "source": "time * 2"}),
    );
    h.frame("composition", &mut viewer, Vec::new());
    assert!(h.session().lock().expr_errors.is_empty());
}

/// A property cannot be destructured (AE's are functions): the banner reads as
/// AE 26.2.1's, word for word.
#[test]
fn a_destructured_property_errors_in_the_banner_as_in_ae() {
    let mut h = Harness::new();
    let (comp, _solid, shape) = h.comp_with_layers();
    h.run(
        "attr.set_expression",
        json!({"path": shape, "attr": "transform:rotation", "source": "var x = 1;\nvar [a] = position; a"}),
    );
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let errors = h.session().lock().expr_errors.clone();
    let index = query::comp_layers(&h.stage, &comp)
        .iter()
        .position(|l| *l == shape)
        .unwrap()
        + 1;
    let layer = query::display_name_of(&h.stage, &shape);
    let comp_name = query::display_name_of(&h.stage, &comp);
    assert_eq!(
        crate::viewer::errors::describe(&h.stage, &errors[0]),
        format!(
            "Error at line 2 in property \u{2018}Rotation\u{2019} of layer {index} \
             (\u{2018}{layer}\u{2019}) in comp \u{2018}{comp_name}\u{2019}. TypeError: position \
             is not iterable, an expression was disabled as a result of an error."
        )
    );
}

/// File ▸ New Comp from Selection…: the dialog opens for the selected items;
/// one comp with them as layers, in sequence with a cross dissolve, or one comp
/// per item.
#[test]
fn new_comp_from_selection() {
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let solid_item = bae_motion::solid::layer_solid(&h.stage, &solid).unwrap();
    // The dialog asks first.
    h.session().lock().selected_items = vec![solid_item.clone(), comp.clone()];
    h.action(
        &mut viewer,
        Invocation::new(crate::actions::ids::NEW_COMP_FROM_SELECTION),
    );
    assert!(h.dialogs().is_open());
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations[0].id, "comp.create_from_items");
    let before = query::comps(&h.stage).len();
    let out = h.run(
        "comp.create_from_items",
        json!({
            "items": [solid_item, comp],
            "sequence": true,
            "overlap": Time::from_seconds(1.0),
            "transition": "cross_dissolve",
            "still_duration": Time::from_seconds(5.0),
        }),
    );
    let new = PrimPath::new(out["comps"][0].as_str().unwrap()).unwrap();
    let layers = query::comp_layers(&h.stage, &new);
    assert_eq!(layers.len(), 2);
    // The second starts where the first (5 s) ends minus the overlap.
    let t = query::layer_timing(&h.stage, &layers[1]);
    assert_eq!(t.in_point, Time::from_seconds(4.0));
    let fades = |l: &PrimPath| {
        query::attr_spec(&h.stage, l, "transform:opacity").map_or(0, |s| s.keyframes.len())
    };
    assert_eq!((fades(&layers[0]), fades(&layers[1])), (2, 2));
    // Multiple Compositions: one per item.
    h.run(
        "comp.create_from_items",
        json!({"items": [solid_item, comp], "multiple": true}),
    );
    assert_eq!(query::comps(&h.stage).len(), before + 3);
}

/// File ▸ Import ▸ Solid… and Placeholder…: items in the Project panel, no
/// layer, one undo step each (AE).
#[test]
fn import_solid_and_placeholder_make_items() {
    let mut h = Harness::new();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let assets = |h: &Harness, kind: &str| -> Vec<PrimPath> {
        h.stage
            .traverse()
            .into_iter()
            .filter(|p| {
                h.stage.prim(p).is_some_and(|v| {
                    matches!(query::static_value(&v, "kind"), Some(Value::Enum(k)) if k == kind)
                })
            })
            .collect()
    };
    // No comp open: Import ▸ Solid… still works.
    h.action(
        &mut viewer,
        Invocation::new(crate::actions::ids::IMPORT_SOLID),
    );
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "item.new");
    h.apply(r);
    assert_eq!(assets(&h, "solid").len(), 1);
    h.action(
        &mut viewer,
        Invocation::new(crate::actions::ids::IMPORT_PLACEHOLDER),
    );
    let r = h.answer_dialog(egui::Key::Enter);
    h.apply(r);
    let p = assets(&h, "placeholder");
    assert_eq!(p.len(), 1);
    let v = h.stage.prim(&p[0]).unwrap();
    assert_eq!(query::static_value(&v, "width"), Some(Value::Int(1920)));
    assert_eq!(
        query::static_value(&v, "duration"),
        Some(Value::Time(Time::from_seconds(60.0)))
    );
    assert_eq!(query::display_name_of(&h.stage, &p[0]), "Missing Name");
}

/// #460: the Window menu names what the viewers show (AE: "Composition: Comp 1").
#[test]
fn window_menu_titles_name_the_active_comp() {
    let mut h = Harness::new();
    let (comp, _solid, _shape) = h.comp_with_layers();
    h.session().lock().open_comp(&comp);
    let items = crate::menus::items();
    let label = |title: &str| {
        let (_, spec) = items
            .iter()
            .find(|(_, s)| s.path.first().map(String::as_str) == Some("Window") && s.title == title)
            .unwrap_or_else(|| panic!("Window ▸ {title}"));
        spec.label(&bae_ui::menu::MenuContext::new(
            &h.stage,
            &h.resources,
            "motion",
        ))
    };
    let name = bae_motion::query::comp_info(&h.stage, &comp).unwrap().name;
    assert_eq!(label("Composition"), Some(format!("Composition: {name}")));
    assert_eq!(label("Footage"), Some("Footage: (none)".to_owned()));
}

/// #465: the Properties tab names the layer selected now, even before the
/// panel draws again (a collapsed tab), and only "Properties" without one.
#[test]
fn properties_tab_follows_the_selection() {
    let mut h = Harness::new();
    let (_comp, solid, _shape) = h.comp_with_layers();
    let panel = crate::panels::PropertiesPanel::default();
    let title = |h: &Harness| {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("properties");
        let cx = PanelContext::new(
            &id,
            "properties",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        panel.tab(&cx).title
    };
    h.session().lock().selected_layers = vec![solid.clone()];
    let name = query::display_name_of(&h.stage, &solid);
    assert_eq!(title(&h), format!("Properties: {name}"));
    h.session().lock().selected_layers.clear();
    // AE 26: "Properties: No Selection".
    assert_eq!(title(&h), "Properties: No Selection");
}

/// File ▸ Replace Footage ▸ File… and Reload Footage: the item takes the new
/// file (and its name, unless it is reloaded); its layers stay.
#[test]
fn replace_footage_keeps_the_item_and_its_layers() {
    let mut h = Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    let dir = import_fixture("replace");
    let logo = dir.join("logo.png");
    let other = dir.join("plates").join("shot_0001.png");
    h.run(
        "item.import",
        json!({"files":[{"path":logo,"name":"logo.png"}]}),
    );
    let item = h
        .stage
        .children(&PrimPath::new(query::ASSETS_FOLDER).unwrap())
        .into_iter()
        .find(|p| query::display_name_of(&h.stage, p) == "logo.png")
        .unwrap();
    let layer = h.run(
        "layer.create",
        json!({"kind":"footage","comp":comp,"source":item}),
    )["path"]
        .clone();
    let original = |h: &Harness| {
        bae_model::asset::AssetFile::from_prim(&h.stage.prim(&item).unwrap())
            .unwrap()
            .original
    };
    h.run(
        "item.replace_file",
        json!({"item":item,"file":{"path":other,"name":"shot_0001.png","attrs":{"width":{"type":"int","value":2}}}}),
    );
    assert_eq!(query::display_name_of(&h.stage, &item), "shot_0001.png");
    assert!(original(&h).ends_with("shot_0001.png"));
    let width = query::static_value(&h.stage.prim(&item).unwrap(), "width");
    assert_eq!(width, Some(Value::Int(2)));
    assert!(
        h.stage
            .has_prim(&PrimPath::new(layer.as_str().unwrap()).unwrap())
    );
    // Reload keeps the (renamed) item's name.
    h.run(
        "attr.set",
        json!({"path":item,"attr":"name","value":{"type":"string","value":"Plate"}}),
    );
    h.run(
        "item.replace_file",
        json!({"item":item,"file":{"path":other,"name":"shot_0001.png"},"keep_name":true}),
    );
    assert_eq!(query::display_name_of(&h.stage, &item), "Plate");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Layer ▸ Transform ▸ Opacity… / Rotation…: the value dialog shows the first
/// selected layer's value and OK sets it on every selected layer in one step.
#[test]
fn transform_value_dialogs_set_every_selected_layer() {
    let mut h = Harness::new();
    let (_comp, solid, shape) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let open = |attr: &str| {
        Invocation::with_params(
            crate::actions::ids::TRANSFORM_DIALOG,
            json!({ "attr": attr }),
        )
    };
    h.session().lock().selected_layers = vec![solid.clone(), shape.clone()];
    h.action(&mut viewer, open("opacity"));
    assert!(h.dialogs().is_open(), "Opacity… opened no dialog");
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations.len(), 1);
    assert_eq!(r.invocations[0].id, "attr.set_many");
    let edits = r.invocations[0].params["edits"].as_array().unwrap().clone();
    assert_eq!(edits.len(), 2);
    assert!(edits.iter().all(|e| e["attr"] == "transform:opacity"));
    // Orientation is for 3D layers only.
    h.action(&mut viewer, open("orientation"));
    assert!(!h.dialogs().is_open());
    // Preview (on): the layers show a typed value at once; Cancel takes it
    // back with nothing to redo.
    h.apply(r);
    let opacity =
        |h: &Harness| query::static_value(&h.stage.prim(&solid).unwrap(), "transform:opacity");
    let before = opacity(&h);
    h.action(&mut viewer, open("opacity"));
    let first = h.dialog_frame(Vec::new());
    assert!(
        first.invocations.is_empty(),
        "the opening values show nothing new"
    );
    h.dialog_frame(vec![egui::Event::Text("40".into())]);
    let r = h.dialog_frame(vec![key(egui::Key::Tab)]);
    h.apply(r);
    assert_eq!(opacity(&h), Some(Value::Float(40.0)), "previewed");
    let r = h.answer_dialog(egui::Key::Escape);
    h.apply(r);
    assert_eq!(opacity(&h), before, "Cancel takes the preview back");
    assert!(!h.stage.can_redo(&h.author));
}

/// Layer ▸ Mask: New Mask fills the layer, Mask Feather… and Inverted change
/// the masks of the selected layer, Remove All Masks deletes them.
#[test]
fn layer_mask_menu() {
    use crate::masks::ids;
    let mut h = Harness::new();
    let (_comp, solid, _shape) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    h.session().lock().selected_layers = vec![solid.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::NEW_MASK));
    assert_eq!(r.invocations[0].id, "mask.create");
    h.apply(r);
    let masks = crate::masks::masks_of(&h.stage, &solid);
    assert_eq!(masks.len(), 1);
    h.action(&mut viewer, Invocation::new(ids::MASK_FEATHER));
    assert!(h.dialogs().is_open(), "Mask Feather… opened no dialog");
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations[0].id, "attr.set_many");
    assert_eq!(r.invocations[0].params["edits"][0]["attr"], "feather");
    let r = h.action(&mut viewer, Invocation::new(ids::MASK_INVERTED));
    h.apply(r);
    assert!(crate::masks::inverted(&h.stage, &masks[0]));
    let r = h.action(&mut viewer, Invocation::new(ids::REMOVE_ALL_MASKS));
    assert_eq!(r.invocations[0].id, "item.delete");
    h.apply(r);
    assert!(crate::masks::masks_of(&h.stage, &solid).is_empty());
}

/// Layer ▸ Time: Time-Reverse Layer, Enable Time Remapping (a toggle with a
/// check mark) and Freeze Frame run on layers that have time (a pre-comp).
#[test]
fn layer_time_menu() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let inner = h.run("comp.create", json!({"name": "Inner"}))["path"].clone();
    let pre = PrimPath::new(
        h.run(
            "layer.create",
            json!({"comp": comp, "kind": "pre_comp", "source": inner}),
        )["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    // A solid has no time to remap: nothing happens.
    h.session().lock().selected_layers = vec![solid.clone()];
    assert!(
        h.action(&mut viewer, Invocation::new(ids::TIME_REVERSE))
            .invocations
            .is_empty()
    );
    h.session().lock().selected_layers = vec![pre.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::TIME_REVERSE));
    assert_eq!(r.invocations[0].id, "layer.time_reverse");
    h.apply(r);
    let r = h.action(&mut viewer, Invocation::new(ids::TIME_REMAP));
    assert_eq!(r.invocations[0].params["enabled"], true);
    h.apply(r);
    assert!(crate::actions::switch_on(
        &h.stage,
        &pre,
        "time_remap_enabled"
    ));
    let r = h.action(&mut viewer, Invocation::new(ids::TIME_REMAP));
    assert_eq!(r.invocations[0].params["enabled"], false, "a toggle");
    let r = h.action(&mut viewer, Invocation::new(ids::FREEZE_FRAME));
    assert_eq!(r.invocations[0].id, "layer.freeze_frame");
}

/// The Paint and Brushes panels edit the next stroke's settings; Clone Options
/// show with the Clone Stamp, Erase with the Eraser.
#[test]
fn paint_and_brushes_panels_show_for_each_paint_tool() {
    let mut h = Harness::new();
    let (comp, _solid, _shape) = h.comp_with_layers();
    h.session().lock().open_comp(&comp);
    h.resources.insert(crate::tools::SharedTools::default());
    let tools = h
        .resources
        .get::<crate::tools::SharedTools>()
        .unwrap()
        .clone();
    for tool in [
        crate::tools::Tool::Brush,
        crate::tools::Tool::CloneStamp,
        crate::tools::Tool::Eraser,
    ] {
        tools.lock().set(tool);
        h.frame(
            "paint",
            &mut crate::paint_panels::PaintPanel::default(),
            Vec::new(),
        );
        h.frame(
            "brushes",
            &mut crate::paint_panels::BrushesPanel::default(),
            Vec::new(),
        );
    }
    let p = tools.lock().options.paint.clone();
    assert_eq!(
        (p.opacity, p.diameter, p.duration.as_str()),
        (100.0, 21.0, "constant")
    );
}

/// A Brush drag in the Layer panel is one `paint.add_stroke` in layer pixels,
/// with the Paint and Brushes panels' settings.
#[test]
fn brush_drag_in_the_layer_panel_paints_one_stroke() {
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    h.resources.insert(crate::tools::SharedTools::default());
    let tools = h
        .resources
        .get::<crate::tools::SharedTools>()
        .unwrap()
        .clone();
    tools.lock().set(crate::tools::Tool::Brush);
    tools.lock().options.paint.diameter = 30.0;
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    let mut panel = crate::layer_panel::LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    // The 640 × 360 solid at 100 %, centred in the 1280 × 730 picture area.
    let at = |x: f32, y: f32| pos2(320.0 + x, 185.0 + y);
    let mut r = PanelRequests::default();
    for (i, (x, y)) in [
        (10.0, 10.0),
        (10.0, 10.0),
        (40.0, 20.0),
        (80.0, 30.0),
        (80.0, 30.0),
    ]
    .into_iter()
    .enumerate()
    {
        let mut evs = Vec::new();
        pointer(
            &mut evs,
            at(x, y),
            match i {
                1 => Some(true),
                4 => Some(false),
                _ => None,
            },
        );
        r = h.frame("layer", &mut panel, evs);
    }
    let inv = r
        .invocations
        .iter()
        .find(|i| i.id == "paint.add_stroke")
        .expect("a stroke");
    assert_eq!(inv.params["points"][0], json!([10.0, 10.0]));
    assert_eq!(inv.params["diameter"], json!(30.0));
    h.apply(r);
    let effects = bae_motion::effect::effects_of(&h.stage, &solid);
    assert_eq!(
        bae_motion::paint::strokes_of(&h.stage, &effects[0]).len(),
        1
    );
    // The Timeline shows Paint ▸ Brush 1 ▸ Path, Stroke Options, Transform.
    let label = |n: &crate::props::Node| match n {
        crate::props::Node::Group {
            label, children, ..
        } => (label.clone(), children.clone()),
        crate::props::Node::Prop { label, .. } => (label.clone(), Vec::new()),
    };
    let fx = crate::props::effect_nodes(&h.stage, &solid);
    let (_, rows) = label(&fx[0]);
    let (brush, parts) = label(rows.last().unwrap());
    assert_eq!(brush, "Brush 1");
    let names: Vec<String> = parts.iter().map(|n| label(n).0).collect();
    assert_eq!(names, ["Path", "Stroke Options", "Transform: Brush 1"]);
    assert_eq!(label(&parts[1]).1.len(), 11, "Start … Flow");
}

/// A Puppet Position Pin click in the Layer panel adds a pin in layer pixels.
#[test]
fn puppet_pins_go_on_in_the_layer_panel() {
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    h.resources.insert(crate::tools::SharedTools::default());
    let tools = h
        .resources
        .get::<crate::tools::SharedTools>()
        .unwrap()
        .clone();
    tools.lock().set(crate::tools::Tool::PuppetPosition);
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    let mut panel = crate::layer_panel::LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    // The 640 × 360 solid at 100 %, centred in the 1280 × 730 picture area.
    let at = pos2(320.0 + 100.0, 185.0 + 50.0);
    let mut r = PanelRequests::default();
    for press in [None, Some(true), Some(false)] {
        let mut evs = Vec::new();
        pointer(&mut evs, at, press);
        let out = h.frame("layer", &mut panel, evs);
        r.invocations.extend(out.invocations);
    }
    let inv = r
        .invocations
        .iter()
        .find(|i| i.id == "puppet.add_pin")
        .expect("a pin");
    assert_eq!(inv.params["at"], json!([100.0, 50.0]));
    h.apply(r);
    let effects = bae_motion::effect::effects_of(&h.stage, &solid);
    assert_eq!(bae_motion::puppet::pins_of(&h.stage, &effects[0]).len(), 1);
}

/// Shift-drag continues the previous Brush stroke; Ctrl/Cmd-drag only sizes
/// the brush (AE).
#[test]
fn shift_continues_the_last_stroke_and_command_sizes_the_brush() {
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    h.resources.insert(crate::tools::SharedTools::default());
    let tools = h
        .resources
        .get::<crate::tools::SharedTools>()
        .unwrap()
        .clone();
    tools.lock().set(crate::tools::Tool::Brush);
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    let mut panel = crate::layer_panel::LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    // The 640 × 360 solid at 100 %, centred in the 1280 × 730 picture area.
    let at = |x: f32, y: f32| pos2(320.0 + x, 185.0 + y);
    let drag = |h: &mut Harness, panel: &mut crate::layer_panel::LayerPanel, from, to, m| {
        let mut r = PanelRequests::default();
        for (i, p) in [from, from, to, to].into_iter().enumerate() {
            let mut evs = Vec::new();
            pointer(
                &mut evs,
                p,
                match i {
                    1 => Some(true),
                    3 => Some(false),
                    _ => None,
                },
            );
            r.invocations
                .extend(h.frame_mods("layer", panel, evs, m).invocations);
        }
        let ids: Vec<String> = r.invocations.iter().map(|i| i.id.clone()).collect();
        h.apply(r);
        ids
    };
    let none = egui::Modifiers::NONE;
    let r = drag(&mut h, &mut panel, at(10.0, 10.0), at(60.0, 10.0), none);
    assert!(r.iter().any(|i| i == "paint.add_stroke"), "{r:?}");
    let effects = bae_motion::effect::effects_of(&h.stage, &solid);
    let strokes = |h: &Harness| bae_motion::paint::strokes_of(&h.stage, &effects[0]);
    let r = drag(
        &mut h,
        &mut panel,
        at(60.0, 20.0),
        at(100.0, 20.0),
        egui::Modifiers::SHIFT,
    );
    assert!(r.iter().any(|i| i == "paint.extend_stroke"), "{r:?}");
    assert_eq!(strokes(&h).len(), 1, "the same stroke, longer");
    // Ctrl/Cmd-drag 30 points out: a 60 px brush, no stroke.
    let r = drag(
        &mut h,
        &mut panel,
        at(200.0, 100.0),
        at(230.0, 100.0),
        egui::Modifiers::COMMAND,
    );
    assert!(r.is_empty(), "{r:?}");
    let d = tools.lock().options.paint.diameter;
    assert!((d - 60.0).abs() < 1.0, "{d}");
}

/// AE: Ctrl/Cmd+Shift-drag paints with the Eraser in Last Stroke Only
/// mode; Alt/Option makes the Brush an eyedropper (no stroke); with the
/// Clone Stamp, Alt/Option+Shift-drag moves the clone source.
#[test]
fn paint_tool_modifiers_erase_sample_and_move_the_clone_source() {
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    h.resources.insert(crate::tools::SharedTools::default());
    let tools = h
        .resources
        .get::<crate::tools::SharedTools>()
        .unwrap()
        .clone();
    tools.lock().set(crate::tools::Tool::Brush);
    {
        let s = h.session();
        let mut s = s.lock();
        s.open_comp(&comp);
        s.layer_panel = Some(solid.clone());
    }
    let mut panel = crate::layer_panel::LayerPanel::new(None);
    h.frame("layer", &mut panel, Vec::new());
    let at = |x: f32, y: f32| pos2(320.0 + x, 185.0 + y);
    let drag = |h: &mut Harness, panel: &mut crate::layer_panel::LayerPanel, from, to, m| {
        let mut r = PanelRequests::default();
        for (i, p) in [from, from, to, to].into_iter().enumerate() {
            let mut evs = Vec::new();
            pointer(
                &mut evs,
                p,
                match i {
                    1 => Some(true),
                    3 => Some(false),
                    _ => None,
                },
            );
            r.invocations
                .extend(h.frame_mods("layer", panel, evs, m).invocations);
        }
        r
    };
    let both = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    let r = drag(&mut h, &mut panel, at(10.0, 10.0), at(60.0, 10.0), both);
    let stroke = r
        .invocations
        .iter()
        .find(|i| i.id == "paint.add_stroke")
        .unwrap_or_else(|| panic!("{:?}", r.invocations));
    assert_eq!(stroke.params["tool"], "eraser");
    assert_eq!(stroke.params["erase"], "last_stroke");
    // Alt/Option-click: the eyedropper, nothing painted.
    let r = drag(
        &mut h,
        &mut panel,
        at(30.0, 30.0),
        at(30.0, 30.0),
        egui::Modifiers::ALT,
    );
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    // Clone Stamp: Alt/Option+Shift-drag 40 points right moves the source.
    tools.lock().set(crate::tools::Tool::CloneStamp);
    tools.lock().options.paint.clone_offset = [5.0, 5.0];
    let alt_shift = egui::Modifiers::ALT | egui::Modifiers::SHIFT;
    let r = drag(
        &mut h,
        &mut panel,
        at(100.0, 50.0),
        at(140.0, 50.0),
        alt_shift,
    );
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    let o = tools.lock().options.paint.clone_offset;
    assert!(
        (o[0] + 35.0).abs() < 1.0 && (o[1] - 5.0).abs() < 1.0,
        "{o:?}"
    );
}

/// AE: Alt/Option-click on a Clone Preset button pastes the selected
/// preset's settings into it; the selection stays.
#[test]
fn alt_click_on_a_clone_preset_pastes_the_selected_one() {
    let mut p = crate::tools::PaintOptions {
        clone_offset: [10.0, 20.0],
        ..Default::default()
    };
    p.copy_clone_preset_to(3);
    assert_eq!(p.clone_preset, 0);
    p.clone_offset = [1.0, 1.0];
    p.choose_clone_preset(3);
    assert_eq!(p.clone_offset, [10.0, 20.0]);
}

/// The Paint panel's Clone presets recall their Clone Options.
#[test]
fn clone_presets_recall_their_options() {
    let mut p = crate::tools::PaintOptions {
        clone_offset: [10.0, 20.0],
        ..Default::default()
    };
    p.choose_clone_preset(2);
    assert_eq!(p.clone_offset, [0.0, 0.0], "preset 3 starts empty");
    p.clone_offset = [5.0, 5.0];
    p.choose_clone_preset(0);
    assert_eq!(p.clone_offset, [10.0, 20.0]);
    p.choose_clone_preset(2);
    assert_eq!(p.clone_offset, [5.0, 5.0]);
}

/// #599: the Project panel starts renaming the item another panel asks for.
#[test]
fn project_panel_renames_the_item_another_panel_asks_for() {
    let mut h = Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    h.session().lock().rename_item = Some(comp.clone());
    let mut project = ProjectPanel::default();
    let mut requests = PanelRequests::default();
    let id = PanelId::new("project");
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
        ..Default::default()
    };
    let mut out = h.ctx.run_ui(raw, |ui| {
        let mut cx = PanelContext::new(
            &id,
            "Project",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        project.ui(ui, &mut cx);
    });
    out.textures_delta.clear();
    assert!(project.is_renaming());
    assert!(h.session().lock().rename_item.is_none());
}

/// File ▸ New ▸ New Folder goes into the selected folder; Layer ▸ Open Layer
/// shows the Layer panel, Open Layer Source a pre-comp's composition.
#[test]
fn new_folder_and_open_layer() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let r = h.action(&mut viewer, Invocation::new(ids::NEW_FOLDER));
    assert_eq!(r.invocations[0].id, "folder.create");
    assert!(r.invocations[0].params.get("parent").is_none());
    let folder = h.run("folder.create", json!({"name": "Shots"}))["path"].clone();
    h.session().lock().selected_items = vec![PrimPath::new(folder.as_str().unwrap()).unwrap()];
    let r = h.action(&mut viewer, Invocation::new(ids::NEW_FOLDER));
    assert_eq!(r.invocations[0].params["parent"], folder);

    let inner = h.run("comp.create", json!({"name": "Inner"}))["path"].clone();
    let pre = PrimPath::new(
        h.run(
            "layer.create",
            json!({"comp": comp, "kind": "pre_comp", "source": inner}),
        )["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    h.session().lock().selected_layers = vec![pre.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::OPEN_LAYER));
    assert!(r.open.iter().any(|p| p.as_str() == "layer"));
    assert_eq!(h.session().lock().layer_panel, Some(pre.clone()));
    let r = h.action(&mut viewer, Invocation::new(ids::OPEN_LAYER_SOURCE));
    assert!(r.open.iter().any(|p| p.as_str() == "composition"));
    assert_eq!(
        h.session()
            .lock()
            .active_comp
            .as_ref()
            .map(|c| c.to_string()),
        inner.as_str().map(str::to_owned)
    );
    // A solid's source is not a comp or footage: its Layer panel.
    h.session().lock().selected_layers = vec![solid.clone()];
    h.action(&mut viewer, Invocation::new(ids::OPEN_LAYER_SOURCE));
    assert_eq!(h.session().lock().layer_panel, Some(solid));
}

/// A stroke's Dashes in the Timeline: the group is there on a solid stroke
/// too (its + adds the first), then lists what was added and the Offset.
#[test]
fn a_stroke_lists_its_dashes() {
    let mut h = Harness::new();
    let (comp, ..) = h.comp_with_layers();
    let made = h.run(
        "shape.add",
        json!({"comp": comp, "kind": "rect", "position": [0.0, 0.0], "size": [200.0, 100.0],
               "stroke": {"color": [1.0, 1.0, 1.0, 1.0], "width": 4.0}}),
    );
    let layer = PrimPath::new(made["layer"].as_str().unwrap()).unwrap();
    fn dashes(nodes: &[crate::props::Node]) -> Option<(String, Vec<String>)> {
        nodes.iter().find_map(|n| match n {
            crate::props::Node::Group { id, children, .. } if id.ends_with("#dashes") => {
                let labels = children.iter().map(|c| match c {
                    crate::props::Node::Prop { label, .. } => label.clone(),
                    crate::props::Node::Group { label, .. } => label.clone(),
                });
                Some((id.clone(), labels.collect()))
            }
            crate::props::Node::Group { children, .. } => dashes(children),
            crate::props::Node::Prop { .. } => None,
        })
    }
    let listed = |h: &Harness| dashes(&crate::props::layer_tree(&h.stage, &layer)).unwrap();
    let (id, none) = listed(&h);
    assert!(none.is_empty(), "{none:?}");
    let stroke = crate::session::group_prim(id.strip_suffix("#dashes").unwrap()).unwrap();
    for _ in 0..3 {
        h.run("shape.add_dash", json!({ "strokes": [stroke] }));
    }
    assert_eq!(listed(&h).1, ["Dash", "Gap", "Dash 2", "Offset"]);
    h.run("shape.remove_dash", json!({ "strokes": [stroke] }));
    assert_eq!(listed(&h).1, ["Dash", "Gap", "Offset"]);
}

/// Camera Options, Light Options (by light type) and a 3D layer's Material
/// Options sit after Transform, as in AE's timeline.
#[test]
fn camera_light_and_material_options_groups() {
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let layer = |h: &mut Harness, kind: &str| {
        PrimPath::new(
            h.run("layer.create", json!({"comp": comp, "kind": kind}))["path"]
                .as_str()
                .unwrap(),
        )
        .unwrap()
    };
    let camera = layer(&mut h, "camera");
    let light = layer(&mut h, "light");
    let groups = |h: &Harness, l: &PrimPath| {
        crate::props::layer_tree(&h.stage, l)
            .into_iter()
            .filter_map(|n| match n {
                crate::props::Node::Group {
                    label, children, ..
                } => Some((label, children.len())),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let cam = groups(&h, &camera);
    assert_eq!(
        cam.last(),
        Some(&("Camera Options".to_owned(), 13)),
        "{cam:?}"
    );
    let lit = groups(&h, &light);
    assert_eq!(lit.last().map(|g| g.0.as_str()), Some("Light Options"));
    assert_eq!(lit.last().map(|g| g.1), Some(10), "a spot light: {lit:?}");
    h.run(
        "attr.set",
        json!({"path": light, "attr": "light:type", "value": Value::Enum("ambient".into())}),
    );
    assert_eq!(groups(&h, &light).last().map(|g| g.1), Some(2), "ambient");
    // An environment light: its picture (Source) and background, then its light.
    h.run(
        "attr.set",
        json!({"path": light, "attr": "light:type", "value": Value::Enum("environment".into())}),
    );
    assert_eq!(
        groups(&h, &light).last().map(|g| g.1),
        Some(6),
        "environment"
    );
    h.run(
        "attr.set",
        json!({"path": light, "attr": "light:source", "value": Value::PrimRef(solid.clone())}),
    );
    assert_eq!(
        h.stage
            .prim(&light)
            .and_then(|v| bae_motion::query::static_value(&v, "light:source")),
        Some(Value::PrimRef(solid.clone()))
    );
    assert!(
        groups(&h, &solid).iter().all(|g| g.0 != "Material Options"),
        "2D layers have none"
    );
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "three_d", "value": Value::Bool(true)}),
    );
    assert_eq!(
        groups(&h, &solid).last(),
        Some(&("Material Options".to_owned(), 9))
    );
    // AE 26: Advanced 3D swaps Light Transmission for Shadow Color (the
    // legacy transparency and reflection options stay hidden); Cinema 4D
    // shows its reflections.
    let options = |h: &Harness| -> Vec<String> {
        crate::props::layer_tree(&h.stage, &solid)
            .into_iter()
            .find_map(|n| match n {
                crate::props::Node::Group {
                    label, children, ..
                } if label == "Material Options" => Some(
                    children
                        .into_iter()
                        .filter_map(|c| match c {
                            crate::props::Node::Prop { attr, .. } => Some(attr),
                            _ => None,
                        })
                        .collect(),
                ),
                _ => None,
            })
            .unwrap_or_default()
    };
    for (renderer, count, has, lacks) in [
        (
            "advanced_3d",
            9,
            "material:shadow_color",
            "material:light_transmission",
        ),
        (
            "cinema_4d",
            12,
            "material:reflection_intensity",
            "material:transparency",
        ),
    ] {
        h.run(
            "attr.set",
            json!({"path": comp, "attr": "renderer", "value": Value::Enum(renderer.into())}),
        );
        let attrs = options(&h);
        assert_eq!(attrs.len(), count, "{renderer}: {attrs:?}");
        assert!(attrs.iter().any(|a| a == has), "{renderer}: {attrs:?}");
        assert!(!attrs.iter().any(|a| a == lacks), "{renderer}: {attrs:?}");
    }
}

/// File ▸ Add Footage to Comp, Animation ▸ Separate Dimensions, Edit ▸ Label
/// ▸ Edit Label Colors… and View ▸ Show Layer Controls.
#[test]
fn add_footage_separate_dimensions_and_layer_controls() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    // The comp item itself can't nest; another comp becomes a pre-comp layer.
    let other = PrimPath::new(
        h.run("comp.create", json!({"name": "Other"}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    h.session().lock().open_comp(&comp);
    h.session().lock().selected_items = vec![other.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::ADD_FOOTAGE_TO_COMP));
    assert_eq!(r.invocations[0].id, "layer.create");
    assert_eq!(r.invocations[0].params["source"], json!(other));

    h.session().lock().selected_layers = vec![solid.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::SEPARATE_DIMENSIONS));
    assert_eq!(r.invocations[0].id, "transform.separate_dimensions");
    assert_eq!(r.invocations[0].params["separated"], true);
    h.apply(r);
    assert!(crate::actions::all_separated(
        &h.stage,
        std::slice::from_ref(&solid)
    ));
    let r = h.action(&mut viewer, Invocation::new(ids::SEPARATE_DIMENSIONS));
    assert_eq!(r.invocations[0].params["separated"], false, "a toggle");

    let r = h.action(&mut viewer, Invocation::new(ids::EDIT_LABEL_COLORS));
    assert_eq!(r.invocations[0].id, bae_ui::settings::ACTION);
    assert_eq!(r.invocations[0].params["page"], "labels");

    let shown =
        |h: &Harness| crate::viewer::view_options::shown_controls(&h.session().lock()).handles;
    assert!(shown(&h));
    // View ▸ Show Layer Controls off (the tools handler flips the option).
    h.session().lock().view_options.layer_controls = false;
    assert!(!shown(&h));
    assert!(!crate::viewer::guides::checked(
        &h.resources,
        "motion.view.show_layer_controls"
    ));
}

/// Layer ▸ Reveal ▸ Reveal Layer Source in Project selects the source in the
/// Project panel; File ▸ Interpret Footage ▸ Remember / Apply Interpretation
/// copy one item's interpretation to others.
#[test]
fn reveal_in_project_and_remember_interpretation() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (_, solid, _) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    h.session().lock().selected_layers = vec![solid.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::REVEAL_SOURCE_IN_PROJECT));
    assert!(r.open.iter().any(|p| p.as_str() == "project"));
    let item = bae_motion::solid::layer_solid(&h.stage, &solid).unwrap();
    assert_eq!(h.session().lock().reveal_in_project, Some(item.clone()));
    let mut project = crate::project::ProjectPanel::default();
    h.frame("project", &mut project, Vec::new());
    assert_eq!(h.session().lock().selected_items, vec![item]);
    assert!(h.session().lock().reveal_in_project.is_none());

    let dir = tempfile::tempdir().unwrap();
    let files: Vec<_> = ["a.mov", "b.mov"]
        .iter()
        .map(|n| {
            let p = dir.path().join(n);
            std::fs::write(&p, b"clip").unwrap();
            json!({"path": p})
        })
        .collect();
    let out = h.run("item.import", json!({ "files": files }));
    let items: Vec<PrimPath> = out["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| PrimPath::new(v.as_str().unwrap()).unwrap())
        .collect();
    h.run(
        "footage.interpret",
        json!({"items": [items[0]], "alpha_mode": "premultiplied", "loop_count": 3}),
    );
    h.session().lock().selected_items = vec![items[0].clone()];
    assert!(
        h.action(&mut viewer, Invocation::new(ids::REMEMBER_INTERPRETATION))
            .invocations
            .is_empty()
    );
    h.session().lock().selected_items = vec![items[1].clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::APPLY_INTERPRETATION));
    assert_eq!(r.invocations[0].id, "footage.interpret");
    let p = &r.invocations[0].params;
    assert_eq!(p["items"], json!([items[1]]));
    assert_eq!(
        (p["alpha_mode"].as_str(), p["loop_count"].as_i64()),
        (Some("premultiplied"), Some(3))
    );
}

/// Composition ▸ Crop Comp to Selected Layer(s) Bounds and Region of Interest;
/// Layer ▸ Camera ▸ Link Focus Distance to Point of Interest / to Layer, Set
/// Focus Distance to Layer.
#[test]
fn crop_comp_and_camera_focus() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    h.session().lock().selected_layers = vec![solid.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::CROP_TO_LAYERS));
    assert_eq!(r.invocations[0].id, "comp.crop");
    // The solid fills the 640×360 comp.
    assert_eq!(
        r.invocations[0].params["rect"],
        json!([0.0, 0.0, 640.0, 360.0])
    );
    // No region of interest: nothing to crop to.
    assert!(
        h.action(&mut viewer, Invocation::new(ids::CROP_TO_ROI))
            .invocations
            .is_empty()
    );
    h.session().lock().roi = Some((comp.clone(), [10.0, 20.0, 110.0, 220.0]));
    let r = h.action(&mut viewer, Invocation::new(ids::CROP_TO_ROI));
    assert_eq!(
        r.invocations[0].params["rect"],
        json!([10.0, 20.0, 110.0, 220.0])
    );
    assert!(h.session().lock().roi_cropped);

    let camera = PrimPath::new(
        h.run("layer.create", json!({"comp": comp, "kind": "camera"}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    h.session().lock().selected_layers = vec![camera.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::FOCUS_TO_POI));
    assert_eq!(r.invocations[0].id, "attr.set_expressions");
    assert_eq!(
        r.invocations[0].params["items"][0]["source"],
        "length(position, pointOfInterest)"
    );
    h.session().lock().selected_layers = vec![camera.clone(), solid.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::LINK_FOCUS_TO_LAYER));
    let source = r.invocations[0].params["items"][0]["source"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(source.starts_with("m = thisComp.layer(\""), "{source}");
    let r = h.action(&mut viewer, Invocation::new(ids::SET_FOCUS_TO_LAYER));
    assert_eq!(r.invocations[0].id, "attr.set_many");
    let d = r.invocations[0].params["edits"][0]["value"]["value"]
        .as_f64()
        .unwrap();
    assert!(d > 0.0, "{d}");
    // Layer ▸ Camera ▸ Create Orbit Null on the selected camera (the solid is
    // left alone); the new null becomes the selection.
    let r = h.action(&mut viewer, Invocation::new(ids::ORBIT_NULL));
    assert_eq!(r.invocations[0].id, "camera.create_orbit_null");
    assert_eq!(r.invocations[0].params["cameras"], json!([camera]));
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let selected = h.session().lock().selected_layers.clone();
    assert_eq!(selected.len(), 1);
    assert_eq!(
        bae_motion::query::display_name_of(&h.stage, &selected[0]),
        "Camera 1 Orbit Null"
    );
    // Control Light with Camera needs a spot or parallel light.
    assert!(crate::actions::rig_targets(&h.stage, &h.session(), ids::CONTROL_LIGHT).is_empty());
}

/// Layer ▸ Camera ▸ Create Stereo 3D Rig on the selected camera: AE 26.2's
/// comps and cameras; the eyes sit 3 % of the comp width apart along the
/// master camera's x axis (AE's Left Preview Cam point of interest for this
/// camera), and follow Configuration and the convergence options; one undo.
#[test]
fn stereo_3d_rig_builds_eye_comps_following_the_camera() {
    use crate::actions::ids;
    use bae_anim::glam::DVec3;
    let mut h = Harness::new();
    let mut builder = AppBuilder::new();
    builder.add_module(bae_effects::EffectsModule);
    let defs = builder.build().registry::<bae_model::EffectDef>();
    bae_motion::effect::register_effect_commands(&mut h.reg, defs);
    let comp = PrimPath::new(
        h.run(
            "comp.create",
            json!({"name": "Main", "width": 1920, "height": 1080}),
        )["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let camera = PrimPath::new(
        h.run(
            "layer.create",
            json!({"comp": comp, "kind": "camera", "position_3d": [0.0, 0.0, -8000.0 / 3.0],
                   "point_of_interest": [960.0, 540.0, 0.0]}),
        )["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    h.session().lock().open_comp(&comp);
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    assert!(crate::actions::stereo_rig_camera(&h.stage, &h.session()).is_none());
    h.session().lock().selected_layers = vec![camera.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::STEREO_RIG));
    assert_eq!(r.invocations[0].id, "camera.create_stereo_rig");
    h.apply(r);
    let names = |h: &Harness, c: &PrimPath| -> Vec<String> {
        query::comp_layers(&h.stage, c)
            .iter()
            .map(|l| query::display_name_of(&h.stage, l))
            .collect()
    };
    let by_name = |h: &Harness, name: &str| {
        query::comps(&h.stage)
            .into_iter()
            .find(|c| query::display_name_of(&h.stage, c) == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert_eq!(
        names(&h, &comp),
        ["Camera 1", "Left Preview Cam", "Right Preview Cam"]
    );
    let left = by_name(&h, "Main Left Eye");
    assert_eq!(names(&h, &left), ["Left Cam", "Main"]);
    let stereo = by_name(&h, "Main Stereo 3D");
    assert_eq!(
        names(&h, &stereo),
        ["Stereo 3D Controls", "Main Left Eye", "Main Right Eye"]
    );
    let layers = query::comp_layers(&h.stage, &comp);
    let v3 = |h: &Harness, l: &PrimPath, attr: &str| match bae_anim::evaluate_attribute(
        &h.stage,
        l,
        attr,
        Time::ZERO,
    )
    .unwrap()
    {
        Value::Vec3(v) => DVec3::from_array(v),
        v => panic!("{attr}: {v:?}"),
    };
    let near = |a: DVec3, b: DVec3| (a - b).length() < 1e-3;
    const POI: &str = "transform:point_of_interest";
    let poi = v3(&h, &layers[1], POI);
    assert!(
        near(poi, DVec3::new(932.902442538258, 540.0, 9.75512068647086)),
        "{poi}"
    );
    let right = v3(&h, &layers[2], POI);
    assert!(
        near(right, DVec3::new(2.0 * 960.0, 1080.0, 0.0) - poi),
        "{right}"
    );
    let left_cam = query::comp_layers(&h.stage, &left)[0].clone();
    let master = DVec3::new(0.0, 0.0, -8000.0 / 3.0);
    let eye = v3(&h, &left_cam, "transform:position");
    assert!(
        near(eye - master, poi - DVec3::new(960.0, 540.0, 0.0)),
        "{eye}"
    );
    // Left Hero keeps the left eye on the master camera; converged cameras
    // look at its point of interest.
    let controls = query::comp_layers(&h.stage, &stereo)[0].clone();
    let fx = bae_motion::effect::effects_of(&h.stage, &controls);
    assert_eq!(fx.len(), 2);
    h.run(
        "attr.set",
        json!({"path": fx[0], "attr": "param:0002", "value": {"type": "int", "value": 2}}),
    );
    h.run(
        "attr.set",
        json!({"path": fx[0], "attr": "param:0006", "value": {"type": "bool", "value": true}}),
    );
    assert!(near(v3(&h, &left_cam, "transform:position"), master));
    assert!(near(v3(&h, &layers[2], POI), DVec3::new(960.0, 540.0, 0.0)));
    // 3D Glasses shows the two eye comps.
    let glasses = h.stage.prim(&fx[1]).unwrap();
    let eyes = query::comp_layers(&h.stage, &stereo);
    assert_eq!(
        glasses.value("param:0001").and_then(|v| v.as_prim_ref()),
        Some(&eyes[1])
    );
    assert_eq!(
        glasses.value("param:0002").and_then(|v| v.as_prim_ref()),
        Some(&eyes[2])
    );
    // One undo step for the rig.
    for _ in 0..3 {
        h.stage.undo(&h.author).unwrap();
    }
    assert_eq!(names(&h, &comp), ["Camera 1"]);
    assert_eq!(query::comps(&h.stage).len(), 1);
}

/// Composition ▸ Preview ▸ Audio (Numpad .): the sound alone, once, from
/// the current time to the end; again stops it; Alt+Numpad . plays the
/// work area from its start. The shortcut's own options are left alone.
#[test]
fn audio_preview_plays_sound_only() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    h.session().lock().open_comp(&comp);
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let rate = info.frame_rate;
    h.run(
        "comp.set_work_area",
        json!({"comp": comp, "start": rate.frame_to_time(10), "end": rate.frame_to_time(20)}),
    );
    let info = query::comp_info(&h.stage, &comp).unwrap();
    h.session().lock().set_time(&info, rate.frame_to_time(30));
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    h.action(&mut viewer, Invocation::new(ids::PREVIEW_AUDIO));
    {
        let s = h.session();
        let s = s.lock();
        assert!(s.is_playing());
        assert!(!s.preview_options().video && !s.preview_options().repeat);
        assert_eq!(s.time(&comp), rate.frame_to_time(30));
        let pb = s.playback.as_ref().unwrap();
        assert_eq!((pb.range.start, pb.range.end), (Time::ZERO, info.duration));
    }
    h.action(&mut viewer, Invocation::new(ids::PREVIEW_AUDIO));
    assert!(!h.session().lock().is_playing());
    assert!(h.session().lock().preview_options().video);
    let mut work_area = Invocation::new(ids::PREVIEW_AUDIO);
    work_area.params = json!({"work_area": true});
    h.action(&mut viewer, work_area);
    let s = h.session();
    let s = s.lock();
    let pb = s.playback.as_ref().unwrap();
    assert_eq!(
        (pb.range.start, pb.range.end),
        (info.work_area.start, info.work_area.end)
    );
    assert_eq!(s.time(&comp), info.work_area.start);
}

/// The recursing quality shortcuts (Cmd+Ctrl+U …) set every layer of the
/// comp and of the comps nested in it, selected or not; Layer ▸ Quality ▸
/// Bicubic / Bilinear (Alt+Shift+B / Alt+B) set the selected layers'
/// sampling and are checked for it.
#[test]
fn quality_recursing_and_sampling() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let out = h.run(
        "layer.precompose",
        json!({"layers": [shape], "mode": "move", "name": "Inner"}),
    );
    let inner = PrimPath::new(out["comp"].as_str().unwrap()).unwrap();
    h.session().lock().open_comp(&comp);
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let mut draft = Invocation::new(ids::QUALITY);
    draft.params = json!({"quality": "draft", "nested": true});
    let r = h.action(&mut viewer, draft);
    h.apply(r);
    let all: Vec<PrimPath> = query::comp_layers(&h.stage, &comp)
        .into_iter()
        .chain(query::comp_layers(&h.stage, &inner))
        .collect();
    assert_eq!(all.len(), 3);
    for l in &all {
        assert_eq!(crate::actions::quality_of(&h.stage, l), "draft");
    }
    h.session().lock().selected_layers = vec![solid.clone()];
    let mut bicubic = Invocation::new(ids::SAMPLING);
    bicubic.params = json!({"sampling": "bicubic"});
    let r = h.action(&mut viewer, bicubic);
    h.apply(r);
    assert_eq!(crate::actions::sampling_of(&h.stage, &solid), "bicubic");
    let inner_layer = query::comp_layers(&h.stage, &inner)[0].clone();
    assert_eq!(
        crate::actions::sampling_of(&h.stage, &inner_layer),
        "bilinear"
    );
}

/// Shift+. / Shift+, switch the viewer to the next / previous open comp
/// (wrapping); Alt+Shift+C toggles Casts Shadows of the selected 3D layers
/// only; Edit ▸ Purge ▸ Snapshot tells the viewers to drop their snapshots.
#[test]
fn viewer_items_casts_shadows_and_purge_snapshot() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let other = PrimPath::new(
        h.run("comp.create", json!({"width": 320, "height": 180}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    h.session().lock().open_comp(&comp);
    h.session().lock().open_comp(&other);
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let active = |h: &Harness| h.session().lock().active_comp.clone();
    h.action(&mut viewer, Invocation::new(ids::NEXT_VIEWER_ITEM));
    assert_eq!(active(&h), Some(comp.clone()), "wraps to the first");
    h.action(&mut viewer, Invocation::new(ids::PREVIOUS_VIEWER_ITEM));
    assert_eq!(active(&h), Some(other.clone()));
    h.session().lock().open_comp(&comp);
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "three_d", "value": {"type": "bool", "value": true}}),
    );
    h.session().lock().selected_layers = vec![solid.clone(), shape.clone()];
    let casts = |h: &Harness, l: &PrimPath| {
        h.stage
            .prim(l)
            .and_then(|v| query::static_value(&v, "material:casts_shadows"))
            .and_then(|v| v.as_f64())
    };
    for want in [1.0, 0.0] {
        let r = h.action(&mut viewer, Invocation::new(ids::TOGGLE_CASTS_SHADOWS));
        h.apply(r);
        assert_eq!(casts(&h, &solid), Some(want));
        assert_eq!(casts(&h, &shape), Some(0.0), "2D layers are left alone");
    }
    let mut purge = Invocation::new(ids::PURGE);
    purge.params = json!({"what": "snapshot"});
    h.action(&mut viewer, purge);
    assert_eq!(h.session().lock().snapshot_purge, 1);
}

/// Layer ▸ Create ▸ Create 3D Layer Instance (AE 26's script): cameras,
/// lights and 2D layers get its alerts; each 3D layer gets a white
/// comp-size solid "Instance: <name>" on top with CC Composite showing it
/// (Copy, RGB Only off) and its own video switched off; one undo step.
#[test]
fn create_3d_layer_instance() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let mut builder = AppBuilder::new();
    builder.add_module(bae_effects::EffectsModule);
    let defs = builder.build().registry::<bae_model::EffectDef>();
    bae_motion::effect::register_effect_commands(&mut h.reg, defs);
    let (comp, solid, shape) = h.comp_with_layers();
    let camera = PrimPath::new(
        h.run("layer.create", json!({"comp": comp, "kind": "camera"}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    for selected in [vec![solid.clone()], vec![camera.clone()]] {
        h.session().lock().selected_layers = selected;
        let r = h.action(&mut viewer, Invocation::new(ids::LAYER_INSTANCE));
        assert!(r.invocations.is_empty());
        h.answer_dialog(egui::Key::Enter);
    }
    for l in [&solid, &shape] {
        h.run(
            "attr.set",
            json!({"path": l, "attr": "three_d", "value": {"type": "bool", "value": true}}),
        );
    }
    let before = query::comp_layers(&h.stage, &comp);
    h.session().lock().selected_layers = vec![solid.clone(), shape.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::LAYER_INSTANCE));
    assert_eq!(r.invocations[0].id, "layer.create_3d_instance");
    h.apply(r);
    let layers = query::comp_layers(&h.stage, &comp);
    assert_eq!(layers.len(), before.len() + 2);
    let names: Vec<String> = layers[..2]
        .iter()
        .map(|l| query::display_name_of(&h.stage, l))
        .collect();
    let source = |l: &PrimPath| format!("Instance: {}", query::display_name_of(&h.stage, l));
    assert_eq!(names, [source(&shape), source(&solid)]);
    let fx = bae_motion::effect::effects_of(&h.stage, &layers[1]);
    let composite = h.stage.prim(&fx[0]).unwrap();
    assert_eq!(
        composite.value("param:0004").and_then(|v| v.as_prim_ref()),
        Some(&solid)
    );
    assert_eq!(composite.value("param:0002"), Some(&Value::Int(1)));
    assert_eq!(composite.value("param:0003"), Some(&Value::Bool(false)));
    assert!(!crate::actions::switch_on(&h.stage, &solid, "enabled"));
    let item = bae_motion::solid::layer_solid(&h.stage, &layers[1]).unwrap();
    let item = h.stage.prim(&item).unwrap();
    assert_eq!(item.value("solid_color"), Some(&Value::Color([1.0; 4])));
    h.stage.undo(&h.author).unwrap();
    assert_eq!(query::comp_layers(&h.stage, &comp), before);
    assert!(crate::actions::switch_on(&h.stage, &solid, "enabled"));
}

/// Layer ▸ Light ▸ Create Environment Light Background Layer (AE 26.2's
/// script): a white comp-size solid at the bottom with CC Environment on the
/// light's Source (pan following the light's Y Rotation) and a 5 px Fast Box
/// Blur; without one environment light with a Source, AE's alert. Then the
/// light revealed in the Flowchart, and the Composition ▸ VR commands.
#[test]
fn environment_light_background_layer() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let mut builder = AppBuilder::new();
    builder.add_module(bae_effects::EffectsModule);
    let defs = builder.build().registry::<bae_model::EffectDef>();
    bae_motion::effect::register_effect_commands(&mut h.reg, defs);
    let (comp, solid, shape) = h.comp_with_layers();
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "name", "value": {"type": "string", "value": "Sky"}}),
    );
    let light = PrimPath::new(
        h.run(
            "layer.create",
            json!({"comp": comp, "kind": "light", "name": "Env Light", "light": {"light_type": "environment"}}),
        )["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    // AE's default map (no Source): an alert, nothing made.
    h.session().lock().selected_layers = vec![light.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::ENV_BACKGROUND));
    assert!(r.invocations.is_empty());
    let r = h.answer_dialog(egui::Key::Enter);
    assert!(r.invocations.is_empty());
    h.run(
        "attr.set",
        json!({"path": light, "attr": "light:source", "value": {"type": "prim_ref", "value": solid}}),
    );
    h.session().lock().selected_layers = vec![light.clone(), shape.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::ENV_BACKGROUND));
    assert!(r.invocations.is_empty(), "one environment light only");
    h.answer_dialog(egui::Key::Enter);
    h.session().lock().selected_layers = vec![light.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::ENV_BACKGROUND));
    assert_eq!(r.invocations[0].id, "light.create_environment_background");
    h.apply(r);
    h.frame("composition", &mut viewer, Vec::new());
    let layers = query::comp_layers(&h.stage, &comp);
    let bg = layers.last().unwrap().clone();
    assert_eq!(
        query::display_name_of(&h.stage, &bg),
        "3D Environment Background: Sky"
    );
    assert_eq!(h.session().lock().selected_layers, vec![bg.clone()]);
    let item = bae_motion::solid::layer_solid(&h.stage, &bg).unwrap();
    let item = h.stage.prim(&item).unwrap();
    assert_eq!(item.value("solid_color"), Some(&Value::Color([1.0; 4])));
    assert_eq!(item.value("width").and_then(|v| v.as_f64()), Some(640.0));
    let fx = bae_motion::effect::effects_of(&h.stage, &bg);
    let env = h.stage.prim(&fx[0]).unwrap();
    assert_eq!(
        env.value("param:0001").and_then(|v| v.as_prim_ref()),
        Some(&solid)
    );
    assert_eq!(
        env.value("param:0005").and_then(|v| v.as_f64()),
        Some(250.0)
    );
    let pan = |h: &Harness| {
        bae_anim::evaluate_attribute(&h.stage, &fx[0], "param:0002", Time::ZERO)
            .unwrap()
            .as_f64()
            .unwrap()
    };
    assert!((pan(&h) - 25.0).abs() < 1e-9);
    h.run(
        "attr.set",
        json!({"path": light, "attr": "transform:rotation_y", "value": {"type": "float", "value": 45.0}}),
    );
    assert!((pan(&h) - 12.5).abs() < 1e-9);
    let blur = h.stage.prim(&fx[1]).unwrap();
    assert_eq!(blur.value("param:0001").and_then(|v| v.as_f64()), Some(5.0));
    // Layer ▸ Reveal ▸ Reveal Layer in Project Flowchart: the Flowchart opens
    // on the layer's comp and takes the layer.
    h.session().lock().selected_layers = vec![light.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::REVEAL_IN_FLOWCHART));
    assert_eq!(r.open, [bae_ui::PanelId::from("flowchart")]);
    assert_eq!(h.session().lock().flowchart_root, Some(comp.clone()));
    let mut flowchart = crate::flowchart::FlowchartPanel::default();
    h.frame("flowchart", &mut flowchart, Vec::new());
    assert_eq!(h.session().lock().flowchart_reveal, None);
    // Composition ▸ VR ▸ Create VR Environment… / Extract Cubemap… open the
    // VR Comp Editor on that form.
    for id in [ids::VR_ENVIRONMENT, ids::EXTRACT_CUBEMAP] {
        let r = h.action(&mut viewer, Invocation::new(id));
        assert_eq!(r.open, [bae_ui::PanelId::from("vr_comp_editor")]);
    }
}

/// Layer ▸ Mask ▸ Hide Locked Masks: a switch of the selected layers (checked
/// in the menu) that leaves their locked masks out of the viewer's outlines;
/// Layer ▸ Markers ▸ Update Markers From Source on layers with a source;
/// Composition ▸ Set Poster Time.
#[test]
fn hide_locked_masks_and_update_markers_from_source() {
    use crate::actions::ids;
    use crate::masks::ids as masks;
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let path = crate::masks::rect_path([0.0, 0.0, 50.0, 50.0]);
    let add_mask = |h: &mut Harness| {
        PrimPath::new(
            h.run(
                "mask.create",
                json!({"layer": solid, "kind": "path", "path": path}),
            )["mask"]
                .as_str()
                .unwrap(),
        )
        .unwrap()
    };
    let (open, locked) = (add_mask(&mut h), add_mask(&mut h));
    h.run(
        "attr.set",
        json!({"path": locked, "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    let mut tl = TimelinePanel::default();
    h.session().lock().selected_layers = vec![solid.clone()];
    assert!(crate::masks::shown(&h.stage, &solid, &locked));
    let r = h.action(&mut tl, Invocation::new(masks::HIDE_LOCKED_MASKS));
    h.apply(r);
    assert!(!crate::masks::shown(&h.stage, &solid, &locked));
    assert!(crate::masks::shown(&h.stage, &solid, &open));
    let tree = motion_menu_tree();
    let item = |suffix: &str| {
        tree.items()
            .into_iter()
            .find(|(i, _)| i.ends_with(suffix))
            .unwrap_or_else(|| panic!("no menu item {suffix}"))
            .1
            .clone()
    };
    let cx = bae_ui::menu::MenuContext::new(&h.stage, &h.resources, "motion");
    assert!(item("hide_locked_masks").is_checked(&cx));
    // Once more shows them again.
    let r = h.action(&mut tl, Invocation::new(masks::HIDE_LOCKED_MASKS));
    h.apply(r);
    assert!(crate::masks::shown(&h.stage, &solid, &locked));
    // Update Markers From Source: only layers with a source (the solid).
    h.session().lock().selected_layers = vec![solid.clone(), shape.clone()];
    let cx = bae_ui::menu::MenuContext::new(&h.stage, &h.resources, "motion");
    assert!(item("update_markers_from_source").is_enabled(&cx));
    let r = h.action(&mut tl, Invocation::new(ids::UPDATE_MARKERS));
    assert_eq!(r.invocations[0].id, "marker.update_from_source");
    assert_eq!(r.invocations[0].params["layers"], json!([solid]));
    h.session().lock().selected_layers = vec![shape.clone()];
    let cx = bae_ui::menu::MenuContext::new(&h.stage, &h.resources, "motion");
    assert!(!item("update_markers_from_source").is_enabled(&cx));
    // Composition ▸ Set Poster Time: the current frame.
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let t = Time::from_seconds(2.0);
    let info = query::comp_info(&h.stage, &comp).unwrap();
    h.session().lock().set_time(&info, t);
    let r = h.action(&mut viewer, Invocation::new(ids::SET_POSTER_TIME));
    h.apply(r);
    let poster = h.stage.prim(&comp).unwrap().value("poster_time").cloned();
    assert_eq!(poster, Some(Value::Time(t)));
}

/// File ▸ Replace Footage ▸ Solid… / Placeholder…: the dialog opens for the
/// selected footage and OK makes the new item replace it in one step.
#[test]
fn replace_footage_with_solid_or_placeholder() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (_, solid, _) = h.comp_with_layers();
    let item = bae_motion::solid::layer_solid(&h.stage, &solid).unwrap();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    h.session().lock().selected_items = vec![item.clone()];
    let r = h.action(&mut viewer, Invocation::new(ids::REPLACE_WITH_PLACEHOLDER));
    assert!(r.invocations.is_empty(), "the dialog comes first");
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations[0].id, "item.new");
    assert_eq!(r.invocations[0].params["kind"], "placeholder");
    assert_eq!(r.invocations[0].params["replace"], json!(item));
    h.apply(r);
    assert!(!h.stage.has_prim(&item));
    let source = h
        .stage
        .prim(&solid)
        .unwrap()
        .value("source")
        .and_then(|v| v.as_prim_ref())
        .cloned();
    assert!(source.is_some_and(|s| h.stage.has_prim(&s)));
}

/// File ▸ Dependencies ▸ Find Missing Footage: the Project panel searches for
/// "Missing Footage" and lists only footage whose file is gone.
#[test]
fn find_missing_footage_lists_footage_without_a_file() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let here = dir.path().join("here.mov");
    let gone = dir.path().join("gone.mov");
    std::fs::write(&here, b"clip").unwrap();
    std::fs::write(&gone, b"clip").unwrap();
    let out = h.run(
        "item.import",
        json!({"files": [{"path": here}, {"path": gone}]}),
    );
    let gone_item = PrimPath::new(out["items"][1].as_str().unwrap()).unwrap();
    std::fs::remove_file(&gone).unwrap();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let r = h.action(&mut viewer, Invocation::new(ids::FIND_MISSING_FOOTAGE));
    assert!(r.open.iter().any(|p| p.as_str() == "project"));
    let mut project = crate::project::ProjectPanel::default();
    let started = std::time::Instant::now();
    let shown = loop {
        h.frame("project", &mut project, Vec::new());
        let rows = project.shown_items(&h.stage, None);
        if rows.contains(&gone_item) {
            break rows;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "{rows:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(
        shown
            .iter()
            .filter(|p| h
                .stage
                .prim(p)
                .is_some_and(|v| v.is_a(&bae_model::PrimType::ASSET)))
            .count(),
        1
    );
}

/// Edit ▸ Purge: the memory caches here (the viewers' frames through
/// `Session::purge`); Undo and the disk cache go on to the shell.
#[test]
fn purge_memory_here_undo_and_disk_in_the_shell() {
    use crate::actions::ids;
    let mut h = Harness::new();
    h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let purge = |what: &str| Invocation::with_params(ids::PURGE, json!({ "what": what }));
    let mut requests = PanelRequests::default();
    let id = PanelId::new("timeline");
    let mut cx = PanelContext::new(
        &id,
        "Timeline",
        &h.stage,
        &h.author,
        &h.resources,
        &mut requests,
    );
    let session = h.session();
    assert!(crate::actions::handle(
        &purge("image_cache_memory"),
        &mut cx,
        &session
    ));
    assert_eq!(session.lock().purge, 1);
    assert!(
        !crate::actions::handle(&purge("all_memory"), &mut cx, &session),
        "undo: the shell"
    );
    assert_eq!(session.lock().purge, 2);
    assert!(!crate::actions::handle(&purge("undo"), &mut cx, &session));
    assert!(!crate::actions::handle(
        &purge("disk_cache"),
        &mut cx,
        &session
    ));
    assert_eq!(session.lock().purge, 2);
}

/// File ▸ Dependencies ▸ Find Missing Effects: the Project panel lists the
/// comps with an effect the app has no definition for.
#[test]
fn find_missing_effects_lists_the_comps_using_them() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    let other = PrimPath::new(
        h.run("comp.create", json!({"name": "Clean"}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let fx = solid.child("missing_fx").unwrap();
    h.run("prim.create", json!({"path": fx, "prim_type": "Effect"}));
    h.run(
        "attr.set",
        json!({"path": fx, "attr": "match_name", "value": {"type": "string", "value": "Vendor Gone"}}),
    );
    let mut viewer = CompositionViewer::new(None);
    h.frame("composition", &mut viewer, Vec::new());
    let r = h.action(&mut viewer, Invocation::new(ids::FIND_MISSING_EFFECTS));
    assert!(r.open.iter().any(|p| p.as_str() == "project"));
    let mut project = crate::project::ProjectPanel::default();
    h.frame("project", &mut project, Vec::new());
    let effects = crate::effects::EffectRegistries {
        defs: std::sync::Arc::new(bae_app::Registry::new()),
        infos: std::sync::Arc::new(bae_app::Registry::new()),
    };
    let shown = project.shown_items(&h.stage, Some(&effects));
    assert!(shown.contains(&comp), "{shown:?}");
    assert!(!shown.contains(&other), "{shown:?}");
}

/// File ▸ Export ▸ Lottie (.json)…: the comp as players draw it, an
/// expression as a keyframe per frame and text as glyph shapes (the text
/// layer hidden), the project itself unchanged.
#[test]
fn lottie_export_bakes_expressions_and_draws_text_as_shapes() {
    let mut h = Harness::new();
    let (comp, _solid, shape) = h.comp_with_layers();
    h.run(
        "attr.set_expression",
        json!({"path": shape, "attr": "transform:rotation", "source": "time * 10"}),
    );
    h.run(
        "layer.create",
        json!({"comp": comp, "kind": "text", "name": "Title", "text": "Hi", "font_size": 48.0}),
    );
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("comp.json");
    let mut viewer = CompositionViewer::new(None);
    h.action(
        &mut viewer,
        Invocation::with_params(
            crate::actions::ids::EXPORT_LOTTIE,
            json!({"path": file, "comp": comp}),
        ),
    );
    let j: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let layers = j["layers"].as_array().unwrap();
    let rotation = layers
        .iter()
        .map(|l| &l["ks"]["r"])
        .find(|r| r["a"] == 1)
        .expect("the rotation expression baked");
    assert!(rotation["k"].as_array().unwrap().len() > 10);
    assert!(rotation.get("x").is_none(), "no expression left");
    let text = layers.iter().find(|l| l["ty"] == 5).unwrap();
    let outlines = layers
        .iter()
        .find(|l| l["nm"].as_str().is_some_and(|n| n.ends_with("Outlines")));
    // Glyphs need a font on the machine.
    if let Some(outlines) = outlines {
        assert_eq!(text["hd"], true);
        assert!(!outlines["shapes"].as_array().unwrap().is_empty());
    }
    let expression =
        query::attr_spec(&h.stage, &shape, "transform:rotation").and_then(|s| s.expression.clone());
    assert!(
        expression.is_some_and(|e| e.enabled),
        "the project keeps it"
    );
    assert_eq!(query::comp_layers(&h.stage, &comp).len(), 3);
}

/// Help ▸ the docs pages and Provide Feedback… open their GitHub URL in the
/// browser. Tests record the launch instead (no browser tabs from tests).
#[test]
fn help_items_open_their_pages_without_launching_in_tests() {
    use bae_platform::Launch;
    let h = Harness::new();
    let mut viewer = CompositionViewer::new(None);
    let mut items: Vec<(&str, String)> = crate::actions::HELP_DOC_PAGES
        .iter()
        .map(|(id, page)| (*id, format!("{}{page}", crate::actions::DOCS_URL)))
        .collect();
    items.push((
        crate::actions::ids::FEEDBACK,
        crate::actions::FEEDBACK_URL.to_owned(),
    ));
    for (id, url) in items {
        h.action(&mut viewer, Invocation::new(id));
        let launched = bae_platform::take_launches();
        assert!(
            launched.contains(&Launch::Open(url.clone().into())),
            "{id} should open {url}: {launched:?}"
        );
    }
}

/// File ▸ Interpret Footage ▸ Proxy…: the dialog for the selected item's
/// proxy; nothing without one.
#[test]
fn interpret_footage_proxy_opens_on_the_proxy() {
    let mut h = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let (clip, small) = (dir.path().join("clip.mov"), dir.path().join("small.mov"));
    std::fs::write(&clip, b"clip").unwrap();
    std::fs::write(&small, b"proxy").unwrap();
    let out = h.run("item.import", json!({"files": [{"path": clip}]}));
    let item = PrimPath::new(out["items"][0].as_str().unwrap()).unwrap();
    h.session().lock().selected_items = vec![item.clone()];
    let mut viewer = CompositionViewer::new(None);
    let proxy_dialog = crate::actions::ids::INTERPRET_FOOTAGE_PROXY;
    h.action(&mut viewer, Invocation::new(proxy_dialog));
    assert!(!h.dialogs().is_open(), "no proxy: nothing to interpret");
    h.run(
        "item.set_proxy",
        json!({"items": [item], "file": {"path": small}}),
    );
    h.action(&mut viewer, Invocation::new(proxy_dialog));
    let d = h.dialogs();
    let d = d.lock();
    let Some(crate::dialogs::Dialog::InterpretFootage(f)) = d.open.as_ref() else {
        panic!("Interpret Footage is not open");
    };
    assert_eq!(
        f.items,
        vec![bae_model::asset::proxy_of(&h.stage, &item).unwrap()]
    );
}

/// Previews draw an item's proxy that is on, at the item's size; renders
/// (no proxies by default), a proxy that is off or whose file is gone use the
/// original.
#[test]
fn previews_draw_proxies_at_the_item_size() {
    use bae_render::{AnimEvaluator, CompEvaluator, LayerContent, ProxyUse, RenderPurpose};
    let mut h = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let (clip, small) = (dir.path().join("clip.mov"), dir.path().join("small.mov"));
    std::fs::write(&clip, b"clip").unwrap();
    std::fs::write(&small, b"proxy").unwrap();
    let out = h.run(
        "item.import",
        json!({"files": [{"path": clip, "attrs": {
            "width": {"type": "int", "value": 1920}, "height": {"type": "int", "value": 1080}}}]}),
    );
    let item = PrimPath::new(out["items"][0].as_str().unwrap()).unwrap();
    let comp = PrimPath::new(
        h.run("comp.create", json!({"width": 1920, "height": 1080}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    h.run(
        "layer.create",
        json!({"comp": comp, "kind": "footage", "source": item}),
    );
    h.run(
        "item.set_proxy",
        json!({"items": [item], "file": {"path": small}}),
    );
    let footage = |eval: &mut AnimEvaluator, stage: &bae_model::Stage| {
        let rc = eval.evaluate(stage, &comp, bae_model::Time::ZERO).unwrap();
        match &rc.layers[0].content {
            LayerContent::Footage(f) => (f.file.clone(), f.proxy_of.is_some(), f.size),
            other => panic!("{other:?}"),
        }
    };
    let mut preview = AnimEvaluator::new(None).with_purpose(RenderPurpose::Preview);
    let (file, scaled, size) = footage(&mut preview, &h.stage);
    assert_eq!(
        file.as_deref().and_then(|f| f.file_name()),
        small.file_name()
    );
    assert!(scaled);
    assert_eq!(size, Some([1920, 1080]), "drawn at the item's size");
    // Cached frames drawn with the proxy depend on the item: turning its proxy
    // off (an attribute of the item) redraws them.
    let rc = preview
        .evaluate(&h.stage, &comp, bae_model::Time::ZERO)
        .unwrap();
    assert!(rc.dependencies().iter().any(|d| d.path == item));
    let mut render = AnimEvaluator::new(None);
    assert!(
        !footage(&mut render, &h.stage).1,
        "renders use no proxies by default"
    );
    render.set_proxy_use(ProxyUse::All);
    assert!(footage(&mut render, &h.stage).1);
    h.run(
        "item.set_proxy_enabled",
        json!({"items": [item], "enabled": false}),
    );
    assert!(!footage(&mut preview, &h.stage).1, "a proxy that is off");
    // Render Settings ▸ Proxy Use: Use All Proxies draws it even when off,
    // Use Comp Proxies Only draws no footage proxies.
    assert!(footage(&mut render, &h.stage).1, "Use All Proxies");
    render.set_proxy_use(ProxyUse::CompsOnly);
    assert!(!footage(&mut render, &h.stage).1, "Use Comp Proxies Only");
    render.set_proxy_use(ProxyUse::Current);
    assert!(!footage(&mut render, &h.stage).1, "Current Settings: off");
    h.run(
        "item.set_proxy_enabled",
        json!({"items": [item], "enabled": true}),
    );
    let proxy = bae_model::asset::proxy_of(&h.stage, &item).unwrap();
    let mut files = std::collections::HashMap::from([
        (proxy.clone(), small.clone()),
        (item.clone(), clip.clone()),
    ]);
    preview.set_preview_files(std::sync::Arc::new(files.clone()));
    std::fs::remove_file(&small).unwrap();
    assert!(
        footage(&mut preview, &h.stage).1,
        "preview only reads its snapshot"
    );
    files.remove(&proxy);
    preview.set_preview_files(std::sync::Arc::new(files));
    assert!(
        !footage(&mut preview, &h.stage).1,
        "the next snapshot takes the proxy offline"
    );
    let mut fresh = AnimEvaluator::new(None).with_purpose(RenderPurpose::Preview);
    assert!(
        !footage(&mut fresh, &h.stage).1,
        "a missing proxy falls back"
    );
    assert!(fresh.take_warnings().iter().any(|w| w.contains("proxy")));
}

/// Layer ▸ Camera ▸ Create Cameras from 3D Model and Layer ▸ Light ▸ Create
/// Lights from 3D Model, with the numbers AE 26.2 gives for this glTF (a
/// 1-unit triangle, a camera at (0, 1, 5) with yfov 0.8 and aspect 1.7777, a
/// spot light turned 45° down and a point light) in a 1920×1080 comp: a model
/// unit is 512 pixels, the model's origin at the comp centre and its layer's
/// Anchor Point on the box centre.
#[test]
fn cameras_and_lights_from_a_gltf_model() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let dir = std::env::temp_dir().join(format!("bae-model-rig-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("rig.gltf");
    let gltf = json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": ["KHR_lights_punctual"],
        "extensions": {"KHR_lights_punctual": {"lights": [
            {"type": "spot", "name": "KeyLight", "color": [1, 0.5, 0.25], "intensity": 3,
             "spot": {"innerConeAngle": 0.2, "outerConeAngle": 0.6}},
            {"type": "point", "name": "Fill", "intensity": 1}
        ]}},
        "scene": 0, "scenes": [{"nodes": [0, 1, 2, 3]}],
        "nodes": [
            {"mesh": 0, "name": "Tri"},
            {"camera": 0, "name": "ShotCam", "translation": [0, 1, 5]},
            {"name": "LightNode", "translation": [2, 3, 4], "rotation": [-0.382_683_4, 0, 0, 0.923_879_5],
             "extensions": {"KHR_lights_punctual": {"light": 0}}},
            {"name": "FillNode", "translation": [-2, 1, 1], "extensions": {"KHR_lights_punctual": {"light": 1}}}
        ],
        "cameras": [{"type": "perspective", "perspective": {"yfov": 0.8, "znear": 0.1, "aspectRatio": 1.7777}}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": 44, "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAABAAIAAAA="}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 6}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ]
    });
    std::fs::write(&file, gltf.to_string()).unwrap();
    let comp = PrimPath::new(
        h.run("comp.create", json!({"width": 1920, "height": 1080}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    // Imported as the Project panel does it (the probe reads the model's box).
    let probed = crate::import::probe(std::slice::from_ref(&file), &Default::default());
    let out = h.run("item.import", json!({"comp": comp, "files": probed.files}));
    let model = PrimPath::new(out["layers"][0].as_str().unwrap()).unwrap();
    h.session().lock().open_comp(&comp);
    h.session().lock().selected_layers = vec![model.clone()];
    let mut viewer = CompositionViewer::new(None);
    // The viewer has the model loaded (from the item's file) by now.
    let source = h
        .stage
        .prim(&model)
        .and_then(|v| v.value("source").and_then(|v| v.as_prim_ref()).cloned())
        .unwrap();
    let path = crate::import::footage_file(&h.stage, &source).unwrap();
    assert!(matches!(
        bae_render::model::get(&path, true),
        bae_render::model::State::Ready(_)
    ));
    for id in [ids::MODEL_CAMERAS, ids::MODEL_LIGHTS] {
        let r = h.action(&mut viewer, Invocation::new(id));
        assert_eq!(r.invocations.len(), 1, "one undo step");
        h.apply(r);
        h.session().lock().selected_layers = vec![model.clone()];
    }
    let layers = bae_motion::query::comp_layers(&h.stage, &comp);
    let names: Vec<String> = layers
        .iter()
        .map(|l| bae_motion::query::display_name_of(&h.stage, l))
        .collect();
    assert_eq!(names, ["FillNode", "LightNode", "ShotCam", "rig.gltf"]);
    let v3 = |l: &PrimPath, attr: &str| match bae_anim::evaluate_attribute(
        &h.stage,
        l,
        attr,
        Time::ZERO,
    ) {
        Ok(Value::Vec3(v)) => v,
        v => panic!("{attr}: {v:?}"),
    };
    let f = |l: &PrimPath, attr: &str| match bae_anim::evaluate_attribute(
        &h.stage,
        l,
        attr,
        Time::ZERO,
    ) {
        Ok(v) => v.as_f64().unwrap(),
        v => panic!("{attr}: {v:?}"),
    };
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
    // AE's model layer: the model's origin at the comp centre, the Anchor
    // Point on the box centre.
    assert!(near(
        v3(&model, "transform:anchor_point"),
        [256.0, -256.0, 0.0]
    ));
    assert!(near(v3(&model, "transform:position"), [1216.0, 284.0, 0.0]));
    let (fill, key, cam) = (&layers[0], &layers[1], &layers[2]);
    assert!(near(v3(cam, "transform:position"), [960.0, 28.0, -2560.0]));
    assert!(near(
        v3(cam, "transform:point_of_interest"),
        [960.0, 28.0, -1560.0]
    ));
    assert!((f(cam, "camera:zoom") - 1_114.454_048_75).abs() < 1e-3);
    assert!(near(
        v3(key, "transform:position"),
        [1984.0, -996.0, -2048.0]
    ));
    assert!(near(
        v3(key, "transform:point_of_interest"),
        [1984.0, -288.893_278_418_101, -1_340.893_159_208_81]
    ));
    assert!((f(key, "light:intensity") - 30.0).abs() < 1e-4);
    assert!((f(key, "light:cone_angle") - 68.754_938_147_774_5).abs() < 1e-3);
    assert!((f(key, "light:cone_feather") - 66.666_668_653_488_2).abs() < 1e-3);
    assert!(near(v3(fill, "transform:position"), [-64.0, 28.0, -512.0]));
    assert!(near(
        v3(fill, "transform:point_of_interest"),
        [-64.0, 28.0, 488.0]
    ));
    assert!((f(fill, "light:intensity") - 10.0).abs() < 1e-4);
    std::fs::remove_dir_all(dir).ok();
}

/// Layer ▸ New ▸ 3D Shape ▸ Cube / Torus (AE 26): a parametric mesh layer
/// above the selection, named "Cube Mesh Layer 1", label 9 (Other 3D), 3D,
/// with the shape's Mesh Options in the Timeline; it draws as a solid.
#[test]
fn new_3d_shapes_are_parametric_mesh_layers() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, _solid, _shape) = h.comp_with_layers();
    let mut viewer = CompositionViewer::new(None);
    h.session().lock().selected_layers.clear();
    for shape in ["cube", "torus"] {
        let r = h.action(
            &mut viewer,
            Invocation::with_params(ids::NEW_3D_SHAPE, json!({ "shape": shape })),
        );
        assert_eq!(r.invocations.len(), 1, "one undo step");
        h.apply(r);
    }
    let layers = query::comp_layers(&h.stage, &comp);
    let (torus, cube) = (&layers[0], &layers[1]);
    assert_eq!(query::display_name_of(&h.stage, cube), "Cube Mesh Layer 1");
    assert_eq!(
        query::display_name_of(&h.stage, torus),
        "Torus Mesh Layer 1"
    );
    let view = h.stage.prim(cube).unwrap();
    assert_eq!(query::static_value(&view, "label"), Some(Value::Int(9)));
    assert_eq!(
        query::static_value(&view, "three_d"),
        Some(Value::Bool(true))
    );
    let groups: Vec<(String, Vec<String>)> = crate::props::layer_tree(&h.stage, torus)
        .into_iter()
        .filter_map(|n| match n {
            crate::props::Node::Group {
                label, children, ..
            } => Some((
                label,
                children
                    .iter()
                    .filter_map(|c| match c {
                        crate::props::Node::Prop { label, .. } => Some(label.clone()),
                        _ => None,
                    })
                    .collect(),
            )),
            _ => None,
        })
        .collect();
    let mesh = groups
        .iter()
        .find(|(g, _)| g == "Mesh Options")
        .expect("Mesh Options");
    assert_eq!(
        mesh.1,
        [
            "Ring Radius",
            "Pipe Radius",
            "Ring Sides",
            "Pipe Sides",
            "Caps",
            "Slice Start",
            "Slice End",
            "Invert Slice",
            "Smoothing Angle"
        ]
    );
    // Material Assignment ▸ Material (AE 26).
    let tree = crate::props::layer_tree(&h.stage, cube);
    let material = tree
        .iter()
        .find_map(|n| match n {
            crate::props::Node::Group {
                label, children, ..
            } if label == "Material Assignment" => children.first(),
            _ => None,
        })
        .expect("Material Assignment");
    let crate::props::Node::Group {
        label, children, ..
    } = material
    else {
        panic!("Material");
    };
    assert_eq!(label, "Material");
    let names: Vec<&str> = children
        .iter()
        .filter_map(|c| match c {
            crate::props::Node::Prop { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        names,
        [
            "Base Color",
            "Roughness",
            "Metallic",
            "Emission Color",
            "Emission Intensity"
        ]
    );
    // The render converter hands the cube's shape to the mesh path.
    let ec = bae_anim::evaluate_comp(&h.stage, &comp, Time::ZERO).unwrap();
    let rc = bae_render::AnimEvaluator::new(None)
        .convert(&h.stage, &ec, 0)
        .unwrap();
    let content = &rc.layers.iter().find(|l| l.path == *cube).unwrap().content;
    let bae_render::LayerContent::Mesh(m) = content else {
        panic!("{content:?}");
    };
    assert_eq!((m.shape.as_str(), m.width, m.depth), ("cube", 200.0, 200.0));
    // AE switches the comp to the Advanced 3D renderer.
    let renderer = query::static_value(&h.stage.prim(&comp).unwrap(), "renderer");
    assert_eq!(renderer, Some(Value::Enum("advanced_3d".into())));
    // The viewer picks and frames it by its front: 200 × 200 around its origin.
    let l = ec.layers.iter().find(|l| l.path == *cube).unwrap();
    assert_eq!(
        crate::render::layer_bounds(l),
        Some((
            bae_anim::glam::DVec2::splat(-100.0),
            bae_anim::glam::DVec2::splat(100.0)
        ))
    );
}

/// AE's panel keys: Down / Up (Shift adds) move the selection, Right / Left
/// twirl it open / closed, in the Project panel, Effect Controls and the
/// Render Queue.
#[test]
fn panel_arrow_keys_move_and_twirl_the_selection() {
    use crate::render_queue::keys;
    let mut h = Harness::new();
    let queue = crate::render_queue::SharedRenderQueue::default();
    h.resources.insert(queue.clone());
    let (comp, solid, _shape) = h.comp_with_layers();
    let next = |add: bool| Invocation::with_params(keys::SELECT_NEXT, json!({ "add": add }));
    let prev = Invocation::with_params(keys::SELECT_PREVIOUS, json!({ "add": false }));

    // Project panel.
    let mut project = ProjectPanel::default();
    let rows = project.shown_items(&h.stage, None);
    assert!(rows.len() >= 3, "{rows:?}");
    let selected = |h: &Harness| h.session().lock().selected_items.clone();
    h.action(&mut project, next(false));
    assert_eq!(selected(&h), [rows[0].clone()]);
    h.action(&mut project, next(false));
    assert_eq!(selected(&h), [rows[1].clone()]);
    h.action(&mut project, next(true));
    assert_eq!(selected(&h), [rows[1].clone(), rows[2].clone()]);
    h.action(&mut project, prev.clone());
    assert_eq!(selected(&h), [rows[1].clone()]);
    // Left on a folder closes it: its items leave the list.
    let folder = rows
        .iter()
        .find(|r| crate::project::item_kind(&h.stage, r) == Some(crate::project::ItemKind::Folder))
        .expect("the solids folder")
        .clone();
    h.session().lock().selected_items = vec![folder.clone()];
    h.action(&mut project, Invocation::new(keys::TWIRL_CLOSED));
    let closed = project.shown_items(&h.stage, None);
    assert!(closed.len() < rows.len() && closed.contains(&folder));
    h.action(&mut project, Invocation::new(keys::TWIRL_OPEN));
    assert_eq!(project.shown_items(&h.stage, None), rows);

    // Effect Controls: the selected layer's effects.
    let mut app = AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    bae_motion::effect::register_effect_commands(
        &mut h.reg,
        app.registry::<bae_model::EffectDef>(),
    );
    for _ in 0..2 {
        h.run(
            "effect.apply",
            json!({"layers": [solid], "match_name": "ADBE Gaussian Blur 2"}),
        );
    }
    let effects = bae_motion::effect::effects_of(&h.stage, &solid);
    h.session().lock().selected_layers = vec![solid.clone()];
    let mut controls = crate::EffectControlsPanel::default();
    let picked = |h: &Harness| h.session().lock().selected_effects.clone();
    h.action(&mut controls, next(false));
    assert_eq!(picked(&h), [effects[0].clone()]);
    h.action(&mut controls, next(false));
    assert_eq!(picked(&h), [effects[1].clone()]);
    h.action(&mut controls, Invocation::new(keys::TWIRL_CLOSED));
    assert!(!controls.controls.is_open(&effects[1]) && controls.controls.is_open(&effects[0]));

    // Render Queue.
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let ids: Vec<u64> = (0..2)
        .map(|_| queue.lock().add(&info, dir.path()))
        .collect();
    let mut rq = crate::RenderQueuePanel::default();
    h.action(&mut rq, next(false));
    h.action(&mut rq, next(true));
    assert!(rq.view_state(ids[0]).0 && rq.view_state(ids[1]).0);
    h.action(&mut rq, Invocation::new(keys::TWIRL_CLOSED));
    assert_eq!(rq.view_state(ids[1]), (true, true));
    // Stop with nothing rendering does nothing.
    h.action(&mut rq, Invocation::new(keys::STOP));
    assert!(
        queue
            .lock()
            .items()
            .iter()
            .all(|i| i.status == crate::render_queue::ItemStatus::Queued)
    );
}

/// \ (AE: Switch Between Composition/Timeline Panels) opens the Timeline
/// from the Composition panel and the Composition panel from anywhere else;
/// Cmd/Ctrl+Alt+W (the viewer's Close All) closes every open comp.
#[test]
fn backslash_switches_viewer_and_timeline_and_close_all_closes_the_comps() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    let run = |h: &Harness, panel: &str, id: &str| {
        let mut requests = PanelRequests::default();
        let pid = PanelId::new(panel);
        let mut cx = PanelContext::new(&pid, "", &h.stage, &h.author, &h.resources, &mut requests);
        assert!(crate::actions::handle(
            &Invocation::new(id),
            &mut cx,
            &h.session()
        ));
        requests.open
    };
    assert_eq!(
        run(&h, "composition", ids::TOGGLE_VIEWER_TIMELINE),
        vec![PanelId::new("timeline")]
    );
    for from in ["timeline", "effect_controls", "layer", "flowchart"] {
        assert_eq!(
            run(&h, from, ids::TOGGLE_VIEWER_TIMELINE),
            vec![PanelId::new("composition")],
            "{from}"
        );
    }
    assert_eq!(h.session().lock().open_comps, vec![comp]);
    run(&h, "composition", ids::CLOSE_ALL);
    let s = h.session();
    let s = s.lock();
    assert!(s.open_comps.is_empty() && s.active_comp.is_none());
}

/// Enter in the Composition panel opens a layer in the Layer panel and a
/// pre-comp's composition (AE's Open Layer Source in Layer Panel); Esc only
/// acts while a preview plays.
#[test]
fn enter_opens_the_layer_source_and_esc_cancels_only_a_preview() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (_comp, solid, _) = h.comp_with_layers();
    let run = |h: &Harness, id: &str| {
        let mut requests = PanelRequests::default();
        let pid = PanelId::new("composition");
        let mut cx = PanelContext::new(&pid, "", &h.stage, &h.author, &h.resources, &mut requests);
        let handled = crate::actions::handle(&Invocation::new(id), &mut cx, &h.session());
        (handled, requests.open)
    };
    h.session().lock().selected_layers = vec![solid.clone()];
    let (handled, open) = run(&h, ids::OPEN_SOURCE);
    assert!(handled);
    assert_eq!(open, vec![PanelId::new("layer")]);
    assert_eq!(h.session().lock().layer_panel, Some(solid));
    let (handled, _) = run(&h, ids::CANCEL_PREVIEW);
    assert!(!handled, "nothing playing: Esc goes on");
}

/// AE's paint shortcuts (D, X, numpad opacity and flow, 1/2 by the stroke
/// duration, Clone presets 3–7) are scoped to the paint tools: the Layer
/// panel and the viewer offer the paint scopes only while one is the tool.
#[test]
fn paint_shortcuts_follow_the_paint_tools() {
    use crate::paint_panels::ids;
    use crate::tools::{SharedTools, Tool};
    let mut h = Harness::new();
    let tools = SharedTools::default();
    h.resources.insert(tools.clone());
    let (comp, _, _) = h.comp_with_layers();
    let scopes = |h: &Harness| crate::paint_panels::tool_scopes(&h.resources);
    assert!(scopes(&h).is_empty(), "Selection tool");
    tools.lock().set(Tool::Brush);
    assert_eq!(scopes(&h), ["paint_tool"]);
    tools.lock().set(Tool::CloneStamp);
    assert_eq!(scopes(&h), ["clone_tool", "paint_tool"]);
    // The keys, in their scopes.
    let keys = crate::actions::bindings().bindings;
    let bound = |chord: &str, scope: &str| {
        let chord = bae_ui::Chord::parse(chord).unwrap();
        keys.iter()
            .find(|b| b.chord == chord && b.when.as_deref() == Some(scope))
            .map(|b| (b.action.clone(), b.params.clone()))
    };
    assert_eq!(bound("D", "paint_tool").unwrap().0, ids::RESET_COLORS);
    assert_eq!(
        bound("Pad3", "paint_tool"),
        Some((ids::OPACITY.into(), json!({"percent": 30})))
    );
    assert_eq!(
        bound("Shift+Pad5", "paint_tool"),
        Some((ids::FLOW.into(), json!({"percent": 50})))
    );
    assert_eq!(
        bound("2", "paint_tool"),
        Some((ids::STEP.into(), json!({"frames": 1})))
    );
    assert_eq!(
        bound("4", "clone_tool"),
        Some((ids::CLONE_PRESET.into(), json!({"preset": 2})))
    );
    // They run whichever panel has focus.
    let run = |h: &Harness, id: &str, params: serde_json::Value| {
        let mut requests = PanelRequests::default();
        let pid = PanelId::new("layer");
        let mut cx = PanelContext::new(&pid, "", &h.stage, &h.author, &h.resources, &mut requests);
        assert!(bae_ui::ActionHandler::handle(
            &crate::tools::ToolActions,
            &Invocation::with_params(id, params),
            &mut cx
        ));
    };
    tools.lock().options.paint.foreground = [1.0, 0.0, 0.0];
    run(&h, ids::SWAP_COLORS, json!(null));
    assert_eq!(tools.lock().options.paint.background, [1.0, 0.0, 0.0]);
    run(&h, ids::RESET_COLORS, json!(null));
    let p = tools.lock().options.paint.clone();
    assert_eq!((p.foreground, p.background), ([0.0; 3], [1.0; 3]));
    run(&h, ids::OPACITY, json!({"percent": 30}));
    run(&h, ids::FLOW, json!({"percent": 50}));
    tools.lock().options.paint.aligned = false;
    run(&h, ids::CLONE_PRESET, json!({"preset": 2}));
    let p = tools.lock().options.paint.clone();
    assert_eq!((p.opacity, p.flow, p.clone_preset), (30.0, 50.0, 1));
    assert!(p.aligned, "preset 2 recalls its own options");
    assert!(!p.clone_presets[0].aligned, "preset 1 kept the changes");
    // 1 and 2 move by the stroke duration: Custom's frames.
    let info = query::comp_info(&h.stage, &comp).unwrap();
    {
        let p = &mut tools.lock().options.paint;
        p.duration = "custom".into();
        p.frames = 3;
    }
    run(&h, ids::STEP, json!({"frames": 1}));
    run(&h, ids::STEP, json!({"frames": 1}));
    run(&h, ids::STEP, json!({"frames": -1}));
    assert_eq!(
        h.session().lock().time(&comp),
        info.frame_rate.frame_to_time(3)
    );
}

/// Cmd/Ctrl+Alt+/ replaces the selected layers' source with the item selected
/// in the Project panel; Cmd/Ctrl+F11 shows the selected comp's flowchart;
/// Shift+Esc switches back to the comp active before.
#[test]
fn replace_source_project_flowchart_and_last_comp() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let other = PrimPath::new(
        h.run("comp.create", json!({"width": 320, "height": 240}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let run = |h: &mut Harness, id: &str| {
        let mut requests = PanelRequests::default();
        let pid = PanelId::new("project");
        let mut cx = PanelContext::new(&pid, "", &h.stage, &h.author, &h.resources, &mut requests);
        assert!(crate::actions::handle(
            &Invocation::new(id),
            &mut cx,
            &h.session()
        ));
        let open = requests.open.clone();
        h.apply(requests);
        open
    };
    {
        let s = h.session();
        let mut s = s.lock();
        s.selected_layers = vec![solid.clone(), shape.clone()];
        s.selected_items = vec![other.clone()];
    }
    run(&mut h, ids::REPLACE_SOURCE);
    let source = |h: &Harness, l: &PrimPath| {
        h.stage
            .prim(l)
            .and_then(|v| v.value("source").and_then(Value::as_prim_ref).cloned())
    };
    assert_eq!(source(&h, &solid), Some(other.clone()));
    assert_eq!(source(&h, &shape), None, "a shape layer has no source");
    // The flowchart of the comp selected in the Project panel.
    assert_eq!(
        run(&mut h, ids::PROJECT_FLOWCHART),
        vec![PanelId::new("flowchart")]
    );
    assert_eq!(h.session().lock().flowchart_root, Some(other.clone()));
    // Shift+Esc: back and forth between the last two comps.
    h.session().lock().open_comp(&other);
    run(&mut h, ids::LAST_COMP);
    assert_eq!(h.session().lock().active_comp, Some(comp.clone()));
    run(&mut h, ids::LAST_COMP);
    assert_eq!(h.session().lock().active_comp, Some(other.clone()));
    // Close Timeline Panels to the Left / Right of the active tab.
    let third = PrimPath::new(h.run("comp.create", json!({}))["path"].as_str().unwrap()).unwrap();
    h.session().lock().open_comp(&third);
    h.session().lock().open_comp(&other);
    assert_eq!(
        h.session().lock().open_comps,
        vec![comp.clone(), other.clone(), third.clone()]
    );
    run(&mut h, ids::CLOSE_TIMELINES_RIGHT);
    assert_eq!(h.session().lock().open_comps, vec![comp, other.clone()]);
    run(&mut h, ids::CLOSE_TIMELINES_LEFT);
    assert_eq!(h.session().lock().open_comps, vec![other]);
}

/// File ▸ Dependencies ▸ Collect Files… opens AE's dialog, which counts the
/// files to collect on a worker; Escape closes it.
#[test]
fn collect_files_dialog_counts_the_files() {
    let mut h = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("still.png");
    std::fs::write(&file, b"1234").unwrap();
    h.run(
        "item.import",
        json!({"files": [{"path": file, "name": "still.png"}]}),
    );
    let mut requests = PanelRequests::default();
    let pid = PanelId::new("project");
    let mut cx = PanelContext::new(&pid, "", &h.stage, &h.author, &h.resources, &mut requests);
    assert!(crate::actions::handle(
        &Invocation::new(crate::actions::ids::COLLECT_FILES),
        &mut cx,
        &h.session()
    ));
    let summary = || match &h.dialogs().lock().open {
        Some(crate::dialogs::Dialog::CollectFiles(d)) => d.summary_text(),
        other => panic!("expected Collect Files, got {other:?}"),
    };
    let mut text = None;
    for _ in 0..200 {
        h.dialog_frame(Vec::new());
        text = summary();
        if text.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        text.as_deref(),
        Some("1 file(s) (4 bytes) will be collected.")
    );
    h.dialog_frame(vec![key(egui::Key::Escape)]);
    h.dialog_frame(Vec::new());
    assert!(!h.dialogs().is_open());
}

/// Delete in the Project panel asks AE's question for an item layers use
/// (Escape keeps it, Enter deletes), Cmd/Ctrl+Delete (Delete Without
/// Confirmation) deletes at once, an unused item goes without the question.
#[test]
fn project_delete_asks_for_items_in_use() {
    use crate::actions::ids;
    use crate::dialogs::delete_items::question;
    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    let source = |h: &Harness, l: &PrimPath| {
        h.stage
            .prim(l)
            .and_then(|v| v.value("source"))
            .and_then(Value::as_prim_ref)
            .cloned()
            .unwrap()
    };
    let red = source(&h, &solid);
    let name = query::display_name_of(&h.stage, &red);
    assert_eq!(
        question(&h.stage, std::slice::from_ref(&red)),
        Some(format!(
            "Are you sure you want to remove Solid “{name}”, which is used in 1 composition?"
        ))
    );
    // A comp nested twice in one comp and once in another.
    let new_comp = |h: &mut Harness| {
        PrimPath::new(
            h.run("comp.create", json!({"width": 64, "height": 64}))["path"]
                .as_str()
                .unwrap(),
        )
        .unwrap()
    };
    let (inner, other) = (new_comp(&mut h), new_comp(&mut h));
    for outer in [&comp, &comp] {
        h.run(
            "layer.create",
            json!({"comp": outer, "kind": "pre_comp", "source": inner}),
        );
    }
    let inner_name = query::display_name_of(&h.stage, &inner);
    assert_eq!(
        question(&h.stage, std::slice::from_ref(&inner)).unwrap(),
        format!(
            "Are you sure you want to delete Composition “{inner_name}”, which is used 2 times in 1 composition?"
        )
    );
    h.run(
        "layer.create",
        json!({"comp": other, "kind": "pre_comp", "source": inner}),
    );
    assert!(
        question(&h.stage, std::slice::from_ref(&inner))
            .unwrap()
            .ends_with("used a total of 3 times in 2 compositions?")
    );
    assert_eq!(
        question(&h.stage, &[red.clone(), inner.clone()]).unwrap(),
        "Are you sure you want to delete the 2 selected project item(s), including folders and their contents?"
    );
    // Delete asks; Escape keeps the solid, Enter deletes it.
    let mut project = ProjectPanel::default();
    h.session().lock().selected_items = vec![red.clone()];
    let r = h.action(&mut project, Invocation::new(ids::DELETE));
    assert!(r.invocations.is_empty(), "the question comes first");
    assert!(h.answer_dialog(egui::Key::Escape).invocations.is_empty());
    h.action(&mut project, Invocation::new(ids::DELETE));
    let r = h.answer_dialog(egui::Key::Enter);
    assert_eq!(r.invocations[0].id, "item.delete");
    h.apply(r);
    assert!(!h.stage.has_prim(&red));
    assert!(h.session().lock().selected_items.is_empty());
    // Cmd/Ctrl+Delete: no question; an unused comp: none either.
    h.session().lock().selected_items = vec![inner.clone()];
    let r = h.action(&mut project, Invocation::new(ids::CLEAR_WITHOUT_WARNING));
    assert_eq!(r.invocations[0].id, "item.delete");
    h.apply(r);
    assert!(!h.stage.has_prim(&inner));
    assert_eq!(question(&h.stage, std::slice::from_ref(&other)), None);
}

/// Cmd/Ctrl+Alt+E puts the file of the selected footage layer's current frame
/// in the Info panel: an image sequence's own file (AE 26: "shot_0012.png" at
/// frame 12). Layer ▸ Environment Layer: not in a Classic 3D comp (AE refuses
/// it there), a toggle in an Advanced 3D one, never for a shape layer.
/// Alt+Numpad 0 previews the 5 frames up to the current one.
#[test]
fn frame_file_name_environment_layer_and_five_frame_preview() {
    let mut h = Harness::new();
    let (comp, _, shape) = h.comp_with_layers();
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("shot_0000.png");
    std::fs::write(&first, b"png").unwrap();
    let out = h.run(
        "item.import",
        json!({"files": [{"path": first, "name": "shot_[0000-0029].png", "attrs": {
            "kind": {"type": "enum", "value": "sequence"},
            "frame_rate": {"type": "frame_rate", "value": [30, 1]},
            "duration": {"type": "time", "value": Time::from_seconds(1.0).0},
            "sequence:first_frame": {"type": "int", "value": 0},
            "sequence:pattern": {"type": "string", "value": "shot_####.png"}}}]}),
    );
    let item = PrimPath::new(out["items"][0].as_str().unwrap()).unwrap();
    let layer = PrimPath::new(
        h.run(
            "layer.create",
            json!({"kind": "footage", "comp": comp, "source": item}),
        )["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let session = h.session();
    {
        let mut s = session.lock();
        s.selected_layers = vec![layer.clone()];
        s.set_time(&info, info.frame_rate.frame_to_time(12));
    }
    let mut tl = TimelinePanel::default();
    h.action(
        &mut tl,
        Invocation::new(crate::actions::ids::SHOW_FRAME_FILE_NAME),
    );
    assert_eq!(
        crate::ae_panels::info::message_lines(&h.stage, &session.lock()),
        ["shot_0012.png"]
    );

    let env =
        |h: &Harness, l: &PrimPath| crate::timeline::has_switch(&h.stage, l, "environment_layer");
    assert!(!env(&h, &layer), "Classic 3D");
    h.run(
        "attr.set",
        json!({"path": comp, "attr": "renderer", "value": Value::Enum("advanced_3d".into())}),
    );
    assert!(env(&h, &layer) && !env(&h, &shape));
    let switch = Invocation::with_params(
        crate::actions::ids::LAYER_SWITCH,
        json!({"switch": "environment_layer"}),
    );
    let r = h.action(&mut tl, switch.clone());
    h.apply(r);
    assert!(crate::actions::switch_on(
        &h.stage,
        &layer,
        "environment_layer"
    ));
    let r = h.action(&mut tl, switch);
    h.apply(r);
    assert!(!crate::actions::switch_on(
        &h.stage,
        &layer,
        "environment_layer"
    ));

    let range =
        crate::session::PreviewRange::Before(5).bounds(&info, info.frame_rate.frame_to_time(12));
    assert_eq!(
        (
            info.frame_rate.time_to_frame(range.start),
            info.frame_rate.time_to_frame(range.end)
        ),
        (8, 13)
    );
    let range = crate::session::PreviewRange::Before(5).bounds(&info, Time::ZERO);
    assert_eq!(
        (range.start, info.frame_rate.time_to_frame(range.end)),
        (Time::ZERO, 1)
    );
}

/// R (AE): Rotation on a 2D layer; Orientation and X / Y / Z Rotation on a 3D
/// layer and a camera. A on a camera: its Point of Interest.
#[test]
fn r_reveals_every_rotation_of_3d_layers_and_cameras() {
    use crate::session::Reveal;
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "three_d", "value": {"type": "bool", "value": true}}),
    );
    let camera = PrimPath::new(
        h.run("layer.create", json!({"comp": comp, "kind": "camera"}))["path"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let shown = |h: &Harness, layer: &PrimPath, attr: &str| -> Vec<String> {
        crate::props::revealed(&h.stage, layer, &Reveal::Attrs(vec![attr.into()]))
            .into_iter()
            .filter_map(|n| match n {
                crate::props::Node::Prop { attr, .. } => Some(attr),
                _ => None,
            })
            .collect()
    };
    let all = [
        "transform:orientation",
        "transform:rotation_x",
        "transform:rotation_y",
        "transform:rotation",
    ];
    assert_eq!(
        shown(&h, &shape, "transform:rotation"),
        ["transform:rotation"]
    );
    assert_eq!(shown(&h, &solid, "transform:rotation"), all);
    assert_eq!(shown(&h, &camera, "transform:rotation"), all);
    assert_eq!(
        shown(&h, &camera, "transform:anchor_point"),
        ["transform:point_of_interest"]
    );
}

/// AE 26.2: keyframes copied from several layers paste onto the selected
/// layers pairwise, both in selection order; the earliest key lands at the
/// current time and the others keep their offsets.
#[test]
fn keyframes_of_several_layers_paste_pairwise() {
    use crate::actions::ids;
    let mut h = Harness::new();
    let (comp, a, b) = h.comp_with_layers();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let solid = |h: &mut Harness| {
        PrimPath::new(
            h.run("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]
                .as_str()
                .unwrap(),
        )
        .unwrap()
    };
    let (t1, t2) = (solid(&mut h), solid(&mut h));
    let pos = |v: f64| json!({"type": "vec3", "value": [v, v, 0.0]});
    let mut keys = Vec::new();
    for (layer, times) in [(&a, [1.0, 2.0]), (&b, [1.5, 2.5])] {
        for t in times {
            let time = Time::from_seconds(t);
            h.run(
                "attr.set_animated",
                json!({"path": layer, "attr": "transform:position", "animated": true, "time": time}),
            );
            h.run(
                "attr.set_at",
                json!({"path": layer, "attr": "transform:position", "time": time, "value": pos(t * 100.0)}),
            );
            keys.push(bae_motion::KeyRef::new(
                layer.clone(),
                "transform:position",
                time,
            ));
        }
    }
    let times = |h: &Harness, l: &PrimPath| -> Vec<f64> {
        query::attr_spec(&h.stage, l, "transform:position")
            .map(|s| s.keyframes.keys().map(|t| t.as_seconds()).collect())
            .unwrap_or_default()
    };
    let mut tl = TimelinePanel::default();
    let session = h.session();
    {
        let mut s = session.lock();
        s.selected_layers = vec![a.clone(), b.clone()];
        s.selected_keys = keys;
    }
    let r = h.action(&mut tl, Invocation::new(ids::COPY));
    h.apply(r);
    {
        let mut s = session.lock();
        s.selected_layers = vec![t2.clone(), t1.clone()];
        s.selected_keys.clear();
        s.set_time(&info, Time::from_seconds(5.0));
    }
    let r = h.action(&mut tl, Invocation::new(ids::PASTE));
    h.apply(r);
    assert_eq!(times(&h, &t2), [5.0, 6.0], "the first copied layer's keys");
    assert_eq!(times(&h, &t1), [5.5, 6.5]);
    // One target: only the first copied layer's keys.
    let t3 = solid(&mut h);
    session.lock().selected_layers = vec![t3.clone()];
    let r = h.action(&mut tl, Invocation::new(ids::PASTE));
    h.apply(r);
    assert_eq!(times(&h, &t3), [5.0, 6.0]);
}

/// AE: Shift-click the Preview panel's Next / Previous Frame steps 10 frames.
#[test]
fn shift_click_on_the_preview_frame_buttons_steps_ten_frames() {
    let mut h = Harness::new();
    let (comp, ..) = h.comp_with_layers();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let mut preview = crate::PreviewPanel::default();
    h.frame("preview", &mut preview, Vec::new());
    let click = |h: &Harness, preview: &mut crate::PreviewPanel, at: Pos2, mods| {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: mods,
        };
        h.frame_mods("preview", preview, vec![Event::PointerMoved(at)], mods);
        h.frame_mods("preview", preview, vec![button(true)], mods);
        h.frame_mods("preview", preview, vec![button(false)], mods);
    };
    let frame = |h: &Harness| {
        info.frame_rate
            .time_to_frame(h.session().lock().time(&comp))
    };
    let (prev, next) = (Pos2::new(52.0 + 24.0, 9.0), Pos2::new(52.0 + 72.0, 9.0));
    click(&h, &mut preview, next, egui::Modifiers::SHIFT);
    assert_eq!(frame(&h), 10);
    click(&h, &mut preview, next, egui::Modifiers::NONE);
    assert_eq!(frame(&h), 11);
    click(&h, &mut preview, prev, egui::Modifiers::SHIFT);
    assert_eq!(frame(&h), 1);
}

/// AE 26.2 animates Levels' Histogram data per number, linearly (measured:
/// Input Black 0 → 100 levels over 30 frames reads 26.7 / 50 / 76.7 at
/// frames 8 / 15 / 23). A new Levels holds its data as numbers, so keys on it
/// interpolate the same way.
#[test]
fn levels_data_keys_interpolate_per_number() {
    let mut h = Harness::new();
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let mut app = app.build();
    let defs = app.registry::<bae_model::EffectDef>();
    bae_motion::effect::register_effect_commands(&mut h.reg, defs);
    let comp = h.run("comp.create", json!({"width": 64, "height": 36}))["path"].clone();
    let solid = h.run(
        "layer.create",
        json!({"comp": comp, "kind": "solid", "color": [0.5, 0.5, 0.5, 1.0]}),
    )["path"]
        .clone();
    let fx = h.run(
        "effect.apply",
        json!({"layers": [solid], "match_name": "ADBE Easy Levels2"}),
    )["effects"][0]
        .clone();
    let path = PrimPath::new(fx.as_str().unwrap()).unwrap();
    let data = |h: &Harness, frames: i64| {
        let t = Time::from_flicks(Time::FLICKS_PER_SECOND * frames / 30);
        match bae_motion::query::sample_attr(&h.stage, &path, "param:0002", t) {
            Some(Value::FloatList(v)) => v,
            other => panic!("data at {frames}: {other:?}"),
        }
    };
    assert_eq!(data(&h, 0).len(), 25);
    let from = [0.0, 1.0, 1.0, 0.0, 1.0].repeat(5);
    let mut to = from.clone();
    to[0] = 100.0 / 255.0;
    h.run(
        "attr.set_animated",
        json!({"path": fx, "attr": "param:0002", "animated": true, "time": 0}),
    );
    for (time, value) in [(0, from), (Time::FLICKS_PER_SECOND, to)] {
        h.run(
            "attr.set_at",
            json!({"path": fx, "attr": "param:0002", "time": time, "value": Value::FloatList(value)}),
        );
    }
    for (frame, levels) in [(8, 26.7), (15, 50.0), (23, 76.7)] {
        assert!(
            (data(&h, frame)[0] * 255.0 - levels).abs() < 0.05,
            "frame {frame}"
        );
    }
    // Effect Controls shows RGB's settings from the data at the current
    // time, and an edit of Input Black becomes an edit of the data.
    let session = SharedSession::default();
    let mut eval = crate::common::EvalCache::default();
    let def = bae_effects::get("ADBE Easy Levels2")
        .unwrap()
        .registered_def();
    let half = Time::from_flicks(Time::FLICKS_PER_SECOND / 2);
    let shown =
        crate::effects::controls::stored_shown(&session, &mut eval, &h.stage, &path, &def, 3, half)
            .expect("shown from the data");
    assert!((shown.3[0] * 255.0 - 50.0).abs() < 0.05);
    let edit = crate::common::Edit::Commit(Value::Float(0.25));
    let (attr, edit) = crate::effects::controls::stored_edit(&def, shown, &edit).unwrap();
    let crate::common::Edit::Commit(Value::FloatList(v)) = edit else {
        panic!("the data is edited");
    };
    assert_eq!((attr.as_str(), v[0], v[1]), ("param:0002", 0.25, 1.0));
}

/// The effects a viewer asks to get ready when it shows a comp: those that
/// render, in it and in the comps nested in it, each once. Switched-off
/// effects, layers with their video or effects off, layers left out by a
/// solo and comps nested in hidden layers are not; a hidden layer used as
/// a track matte is.
#[test]
fn the_effects_that_render_in_a_comp_are_found_once() {
    let mut h = Harness::new();
    let mut modules = bae_app::AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    let mut app = modules.build();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    let path = |v: &serde_json::Value| PrimPath::new(v.as_str().unwrap()).unwrap();
    let comp =
        |h: &mut Harness| path(&h.run("comp.create", json!({"width": 64, "height": 64}))["path"]);
    let solid = |h: &mut Harness, comp: &PrimPath| {
        path(
            &h.run(
                "layer.create",
                json!({"comp": comp, "kind": "solid", "color": [1.0, 1.0, 1.0, 1.0]}),
            )["path"],
        )
    };
    let apply = |h: &mut Harness, layer: &PrimPath, name: &str| {
        path(
            &h.run(
                "effect.apply",
                json!({"layers": [layer], "match_name": name}),
            )["effects"][0],
        )
    };
    let off = |h: &mut Harness, p: &PrimPath, attr: &str| {
        h.run(
            "attr.set",
            json!({"path": p, "attr": attr, "value": {"type": "bool", "value": false}}),
        );
    };
    // What it keeps from look to look is what there is.
    let kept = std::cell::RefCell::new(CompEffects::default());
    let found = |h: &Harness, comp: &PrimPath| {
        let mut f = CompEffects::default().of(&h.stage, comp);
        assert_eq!(kept.borrow_mut().of(&h.stage, comp), f);
        f.sort();
        f
    };
    // Nested: Fill and Echo render; Tint is switched off.
    let inner = comp(&mut h);
    let a = solid(&mut h, &inner);
    apply(&mut h, &a, "ADBE Fill");
    apply(&mut h, &a, "ADBE Echo");
    let tint = apply(&mut h, &a, "ADBE Tint");
    off(&mut h, &tint, "enabled");
    // Top: the nested comp, Gaussian Blur on a solid; Invert on a hidden
    // layer, Brightness on a layer with its effects off.
    let outer = comp(&mut h);
    let nested = path(
        &h.run(
            "layer.create",
            json!({"comp": outer, "kind": "pre_comp", "source": inner}),
        )["path"],
    );
    let top = solid(&mut h, &outer);
    apply(&mut h, &top, "ADBE Gaussian Blur 2");
    let hidden = solid(&mut h, &outer);
    apply(&mut h, &hidden, "ADBE Invert");
    off(&mut h, &hidden, "enabled");
    let no_fx = solid(&mut h, &outer);
    apply(&mut h, &no_fx, "ADBE Brightness & Contrast 2");
    off(&mut h, &no_fx, "effects_enabled");
    assert_eq!(
        found(&h, &outer),
        ["ADBE Echo", "ADBE Fill", "ADBE Gaussian Blur 2"]
    );
    // The hidden layer as the top solid's track matte: it renders.
    h.run("attr.set", json!({"path": top, "attr": "track_matte_layer", "value": {"type": "prim_ref", "value": hidden}}));
    assert_eq!(
        found(&h, &outer),
        [
            "ADBE Echo",
            "ADBE Fill",
            "ADBE Gaussian Blur 2",
            "ADBE Invert"
        ]
    );
    // The nested comp's layer hidden: nothing from inside.
    off(&mut h, &nested, "enabled");
    assert_eq!(found(&h, &outer), ["ADBE Gaussian Blur 2", "ADBE Invert"]);
    // A soloed layer: only it (and its matte).
    h.run(
        "attr.set",
        json!({"path": no_fx, "attr": "effects_enabled", "value": {"type": "bool", "value": true}}),
    );
    h.run(
        "attr.set",
        json!({"path": no_fx, "attr": "solo", "value": {"type": "bool", "value": true}}),
    );
    assert_eq!(found(&h, &outer), ["ADBE Brightness & Contrast 2"]);
}

/// A comp with an effect that may wait on another process (an AE plug-in)
/// is never rendered on the UI thread; one without, or with it switched
/// off, is.
#[test]
fn comps_with_effects_that_may_wait_render_off_the_ui_thread() {
    struct Waiting(std::sync::Arc<dyn bae_render::Effect>);
    impl bae_render::Effect for Waiting {
        fn def(&self) -> &bae_model::EffectDef {
            self.0.def()
        }
        fn may_wait(&self) -> bool {
            true
        }
        fn render(
            &self,
            ctx: &mut bae_render::EncodeContext<'_>,
            params: &bae_render::EffectParams<'_>,
            input: &bae_render::GpuImage,
            output_roi: bae_render::IRect,
        ) -> Result<bae_render::GpuImage, bae_render::RenderError> {
            self.0.render(ctx, params, input, output_roi)
        }
    }
    let mut h = Harness::new();
    let mut modules = bae_app::AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    let mut app = modules.build();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    let effects = app.registry::<dyn bae_render::Effect>();
    let id = bae_render::effect::registry_id("ADBE Fill").into_owned();
    let fill = effects.get(&id).unwrap();
    effects
        .replace(
            bae_app::Owner::plugin("test"),
            id.as_str(),
            std::sync::Arc::new(Waiting(fill)),
        )
        .unwrap();
    let (comp, solid, _) = h.comp_with_layers();
    let apply = |h: &mut Harness, name: &str| {
        h.run(
            "effect.apply",
            json!({"layers": [solid], "match_name": name}),
        )["effects"][0]
            .clone()
    };
    apply(&mut h, "ADBE Gaussian Blur 2");
    let may_wait = |h: &Harness| {
        let names = CompEffects::default().of(&h.stage, &comp);
        crate::comp_effects::may_wait(&names, &effects)
    };
    assert!(!may_wait(&h));
    let fx = apply(&mut h, "ADBE Fill");
    assert!(may_wait(&h));
    h.run(
        "attr.set",
        json!({"path": fx, "attr": "enabled", "value": {"type": "bool", "value": false}}),
    );
    assert!(!may_wait(&h));
}

/// GPU work the system stopped is drawn again, but not for ever: a frame it
/// stops each time would keep the GPU hanging.
#[test]
fn stopped_gpu_work_is_drawn_again_three_times() {
    use std::time::{Duration, Instant};
    let t0 = Instant::now();
    let mut s = crate::gpu_preview::Stopped::default();
    assert!(!s.draw_again(0, t0));
    for n in 1..=3 {
        assert!(s.draw_again(n, t0));
        assert!(!s.draw_again(n, t0));
    }
    let late = t0 + Duration::from_secs(20);
    assert!(!s.draw_again(4, late));
    assert!(!s.draw_again(5, late + Duration::from_secs(20)));
    // Later it is another accident.
    assert!(s.draw_again(6, late + Duration::from_secs(60)));
}

/// The user is back after 5 minutes without input, when the window is
/// focused again, or at the first frame after 5 minutes without any; then
/// the comp is looked at again only if runners were stopped meanwhile.
#[test]
fn a_user_coming_back_warms_up_again_only_after_runners_were_stopped() {
    use crate::gpu_preview::{AWAY, PrepareKey, Presence};
    use std::time::{Duration, Instant};
    let t0 = Instant::now();
    let mut p = Presence::default();
    // The window is focused at the start.
    assert!(p.returned(t0, false, true));
    assert!(!p.returned(t0, true, true));
    assert!(!p.returned(t0 + Duration::from_secs(60), true, true));
    // Away for 5 minutes: the first input is a return, the next not.
    let back = t0 + Duration::from_secs(60) + AWAY;
    assert!(p.returned(back, true, true));
    assert!(!p.returned(back + Duration::from_secs(1), true, true));
    // Another window, then this one again.
    assert!(!p.returned(back + Duration::from_secs(2), false, false));
    assert!(p.returned(back + Duration::from_secs(3), false, true));
    // Idle behind other windows, no frame drawn for 5 minutes (not even
    // when the focus went): the next frame is a return.
    let later = back + Duration::from_secs(3) + AWAY;
    assert!(p.returned(later, false, true));
    assert!(!p.returned(later + Duration::from_secs(1), false, true));

    let mut key = PrepareKey::default();
    let comp = PrimPath::new("/comps/Main").unwrap();
    let at = (comp.clone(), 1, Some(1));
    assert!(key.due(at.clone(), false));
    // Back, but nothing was stopped: not again.
    key.user_returned(bae_render::effect::readiness_generation());
    assert!(!key.due(at.clone(), false));
    // Runners stopped while away: back means again, once.
    bae_render::effect::readiness_lost();
    assert!(!key.due(at.clone(), false));
    key.user_returned(bae_render::effect::readiness_generation());
    assert!(key.due(at.clone(), false));
    assert!(!key.due(at, false));
}

/// Each comp shown is looked at once per comp, project version and effect
/// table (plug-ins registered after it was shown), never while busy (an
/// edit, a drag, playback): once that ends.
#[test]
fn the_comp_shown_is_looked_at_once_per_change_and_not_while_busy() {
    let mut key = crate::gpu_preview::PrepareKey::default();
    let comp = PrimPath::new("/comps/Main").unwrap();
    let at = |revision: u64, table: u64| (comp.clone(), revision, Some(table));
    assert!(key.due(at(1, 1), false));
    assert!(!key.due(at(1, 1), false));
    // Edits while dragging: not looked at.
    assert!(!key.due(at(2, 1), true));
    assert!(!key.due(at(3, 1), true));
    // The drag ended: once.
    assert!(key.due(at(3, 1), false));
    assert!(!key.due(at(3, 1), false));
    // The plug-ins were found: again.
    assert!(key.due(at(3, 2), false));
    // Another comp.
    let other = (PrimPath::new("/comps/Other").unwrap(), 3, Some(2));
    assert!(key.due(other.clone(), false));
    // Back to the first comp, unchanged, and back again: not looked at again.
    assert!(!key.due(at(3, 2), false));
    assert!(!key.due(other, false));
    // The first comp changed since: once more.
    assert!(key.due(at(4, 2), false));
}

/// After an edit the comp's effects are looked at again only when the edit
/// may change which effects render: a layer moved or an effect's value
/// changed is not looked at again (a walk over every layer of a big comp
/// after each nudge); an effect added or switched off is, and what the look
/// finds is the same as a new look's either way.
#[test]
fn edits_that_change_no_effect_do_not_look_at_the_comp_again() {
    use crate::{comp_effects::may_differ, gpu_preview::PrepareKey};
    let comp_effects = |stage: &Stage, comp| CompEffects::default().of(stage, comp);
    let mut h = Harness::new();
    let mut modules = bae_app::AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    let mut app = modules.build();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    let (comp, solid, _) = h.comp_with_layers();
    let fx = h.run(
        "effect.apply",
        json!({"layers": [solid], "match_name": "ADBE Gaussian Blur 2"}),
    )["effects"][0]
        .clone();
    // The stage keeps its change journal once asked (the viewer asks).
    let _ = h.stage.changes_since(h.stage.revision());
    let mut key = PrepareKey::default();
    let at = |h: &Harness| (comp.clone(), h.stage.revision(), Some(1));
    let mut seen = at(&h);
    assert!(key.due(seen.clone(), false));
    let found = comp_effects(&h.stage, &comp);
    assert_eq!(found, vec!["ADBE Gaussian Blur 2".to_owned()]);
    for (what, edit, again) in [
        (
            "moved",
            json!({"path": solid, "attr": "transform:position",
                   "value": {"type": "vec3", "value": [10.0, 20.0, 0.0]}}),
            false,
        ),
        (
            "effect value",
            json!({"path": fx, "attr": "param:0001", "value": Value::Float(12.0)}),
            false,
        ),
        (
            "effect off",
            json!({"path": fx, "attr": "enabled", "value": Value::Bool(false)}),
            true,
        ),
    ] {
        let since = seen.1;
        h.run("attr.set", edit);
        let now = at(&h);
        assert_eq!(may_differ(&h.stage, since), again, "{what}");
        key.carry_over(&now, |since| !may_differ(&h.stage, since));
        assert_eq!(key.due(now.clone(), false), again, "{what}");
        if !again {
            assert_eq!(comp_effects(&h.stage, &comp), found, "{what}: nothing new");
        }
        seen = now;
    }
    assert!(comp_effects(&h.stage, &comp).is_empty());
    let since = seen.1;
    h.run(
        "effect.apply",
        json!({"layers": [solid], "match_name": "ADBE Fill"}),
    );
    assert!(may_differ(&h.stage, since), "an effect added");
}

/// Properties marks the transform properties a sublayer above the edit
/// target decides, as the Timeline does: Position from an agent's proposal,
/// Rotation from a colleague's sublayer; the others have no marker.
#[test]
fn properties_mark_values_decided_above_the_edit_target() {
    let mut h = Harness::new();
    let (_, solid, _) = h.comp_with_layers();
    let agent = bae_model::SublayerId::new("agent/claude").unwrap();
    let anim = bae_model::SublayerId::new("anim/shot").unwrap();
    h.stage.create_sublayer(anim.clone(), 0).unwrap();
    h.stage.create_sublayer(agent.clone(), 0).unwrap();
    h.stage.set_edit_target(&agent).unwrap();
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "transform:position",
               "value": {"type": "vec3", "value": [10.0, 20.0, 0.0]}}),
    );
    h.stage.set_edit_target(&anim).unwrap();
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "transform:rotation",
               "value": {"type": "float", "value": 30.0}}),
    );
    h.stage
        .set_edit_target(&bae_model::SublayerId::root())
        .unwrap();
    h.session().lock().selected_layers = vec![solid.clone()];
    let mut props = crate::PropertiesPanel::default();
    h.labels("properties", &mut props);
    let labels = h.labels("properties", &mut props);
    let count = |tip: &str| labels.iter().filter(|l| *l == tip).count();
    assert_eq!(count(&crate::origin::tip(&agent)), 1, "{labels:?}");
    assert_eq!(count(&crate::origin::tip(&anim)), 1, "{labels:?}");
}

/// Properties: someone else changing Position right now gets an editing
/// mark, beside the source marker of the agent's proposal that decides it.
#[test]
fn properties_mark_a_value_someone_else_is_changing() {
    let mut h = Harness::new();
    let (_, solid, _) = h.comp_with_layers();
    let agent = bae_model::SublayerId::new("agent/claude").unwrap();
    h.stage.create_sublayer(agent.clone(), 0).unwrap();
    h.stage.set_edit_target(&agent).unwrap();
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "transform:position",
               "value": {"type": "vec3", "value": [10.0, 20.0, 0.0]}}),
    );
    h.stage
        .set_edit_target(&bae_model::SublayerId::root())
        .unwrap();
    let others = bae_ui::presence::Collaborators::default();
    others.set(vec![bae_ui::presence::Collaborator {
        id: "p1".into(),
        name: "小林".into(),
        color: egui::Color32::from_rgb(200, 60, 40),
        editing: vec![(solid.clone(), "transform:position".to_owned())],
        ..Default::default()
    }]);
    h.resources.insert(others);
    h.session().lock().selected_layers = vec![solid.clone()];
    let mut props = crate::PropertiesPanel::default();
    h.labels("properties", &mut props);
    let labels = h.labels("properties", &mut props);
    let count = |tip: &str| labels.iter().filter(|l| *l == tip).count();
    assert_eq!(
        count(&crate::presence::editing_tip("小林")),
        1,
        "{labels:?}"
    );
    assert_eq!(count(&crate::origin::tip(&agent)), 1, "{labels:?}");
}

/// Arrow-key nudges evaluate the comp with the shared cache
/// ([`crate::common::ActionEval`]) instead of compiling it each time: nudge
/// after nudge, the edits are the ones a fresh evaluation gives, for a layer
/// with an expression, a parented layer, a 3D layer, a time-remapped pre-comp
/// layer and all of them at once.
#[test]
fn nudges_match_a_fresh_evaluation() {
    use crate::viewer::transform::{Kind, TransformDrag};
    use bae_anim::glam::DVec2;

    let mut h = Harness::new();
    let path = |v: serde_json::Value| PrimPath::new(v["path"].as_str().unwrap()).unwrap();
    let (comp, solid, shape) = h.comp_with_layers();
    let inner = path(h.run("comp.create", json!({"width": 320, "height": 180})));
    h.run(
        "layer.create",
        json!({"comp": inner, "kind": "solid", "color": [0.0, 1.0, 0.0, 1.0]}),
    );
    let pre = path(h.run(
        "layer.create",
        json!({"comp": comp, "kind": "pre_comp", "source": inner}),
    ));
    h.run(
        "layer.time_remap",
        json!({"layers": [pre], "enabled": true}),
    );
    let parent = path(h.run("layer.create", json!({"comp": comp, "kind": "null"})));
    h.run(
        "attr.set",
        json!({"path": parent, "attr": "transform:rotation", "value": Value::Float(30.0)}),
    );
    h.run(
        "layer.set_parent",
        json!({"layers": [shape], "parent": parent}),
    );
    h.run(
        "attr.set_expression",
        json!({"path": solid, "attr": "transform:position",
               "source": "value + [time * 10, 5]"}),
    );
    let three = path(h.run(
        "layer.create",
        json!({"comp": comp, "kind": "solid", "color": [0.0, 0.0, 1.0, 1.0]}),
    ));
    h.run(
        "attr.set",
        json!({"path": three, "attr": "three_d", "value": Value::Bool(true)}),
    );
    h.session().lock().open_comp(&comp);
    let info = query::comp_info(&h.stage, &comp).unwrap();
    h.session().lock().set_time(&info, Time::from_seconds(1.0));
    let time = h.session().lock().time(&comp);
    let all = vec![solid.clone(), shape.clone(), three.clone(), pre.clone()];
    for layers in [vec![solid], vec![shape], vec![three], vec![pre], all] {
        h.session().lock().selected_layers = layers.clone();
        for (dx, dy) in [(1.0, 0.0), (0.0, -10.0), (3.0, 3.0)] {
            // What the nudge committed before the cache: a fresh evaluation.
            let fresh = bae_anim::evaluate_comp(&h.stage, &comp, time).unwrap();
            let mut drag =
                TransformDrag::new(&h.stage, &fresh, &layers, Kind::Move { start: DVec2::ZERO });
            drag.update(DVec2::new(dx, dy), false, None);
            let expected = drag.commit(&h.stage, time);
            let mut requests = PanelRequests::default();
            let id = PanelId::new("timeline");
            let mut cx = PanelContext::new(
                &id,
                "Timeline",
                &h.stage,
                &h.author,
                &h.resources,
                &mut requests,
            );
            assert!(crate::viewer::nudge_layers(
                &mut cx,
                &h.session(),
                dx,
                dy,
                1.0
            ));
            assert_eq!(requests.invocations.len(), 1);
            assert_eq!(requests.invocations[0].id, "attr.set_many");
            assert_eq!(
                requests.invocations[0].params["edits"],
                json!(expected),
                "{layers:?} nudged by {dx}, {dy}"
            );
            h.apply(requests);
        }
    }
    let cached = crate::common::action_eval(&h.resources)
        .evaluate_comp(&h.stage, &comp, time)
        .unwrap();
    assert_eq!(
        *cached,
        bae_anim::evaluate_comp(&h.stage, &comp, time).unwrap()
    );
}

/// The Project panel's footage check runs again after edits that can add,
/// remove or change footage items, not after a layer's value changes (a
/// nudge, a drag, undo of one).
#[test]
fn footage_is_rechecked_after_footage_edits_only() {
    use crate::footage_status::footage_changed;

    let mut h = Harness::new();
    let (comp, solid, _shape) = h.comp_with_layers();
    // The stage keeps its change journal once asked (the check asks every
    // frame).
    let before = h.stage.revision();
    let _ = h.stage.changes_since(before);
    let items = h.stage.prims_of(&bae_model::PrimType::ASSET);
    h.run(
        "attr.set",
        json!({"path": solid, "attr": "transform:position",
               "value": {"type": "vec3", "value": [10.0, 20.0, 0.0]}}),
    );
    assert!(!footage_changed(&h.stage, before, &items));
    // A layer of no item of its own, or of one that is there.
    h.run(
        "layer.create",
        json!({"comp": comp, "kind": "text", "text": "a"}),
    );
    h.run("layer.duplicate", json!({"layers": [solid]}));
    assert!(!footage_changed(&h.stage, before, &items));
    let named = |h: &mut Harness, name: &str| {
        let item = items[0].clone();
        let value = json!({"type": "string", "value": name});
        h.run(
            "attr.set",
            json!({"path": item, "attr": "name", "value": value}),
        );
    };
    named(&mut h, "Another");
    assert!(footage_changed(&h.stage, before, &items));
    let before = h.stage.revision();
    // A new item.
    h.run(
        "layer.create",
        json!({"comp": comp, "kind": "solid", "color": [0.0, 1.0, 0.0, 1.0]}),
    );
    assert!(footage_changed(&h.stage, before, &items));
}

/// The selected layers a viewer loop goes through are the same, in the same
/// order, whether the selection is looked up in a list (a few layers) or a
/// set (many): comp order for `layers_in`, selection order for `layers_at`.
#[test]
fn selected_layer_lookups_give_the_list_lookups_layers() {
    let mut h = Harness::new();
    let (comp, _, _) = h.comp_with_layers();
    for _ in 0..40 {
        h.run("layer.create", json!({"comp": comp, "kind": "null"}));
    }
    let evaluated = bae_anim::evaluate_comp(&h.stage, &comp, Time::ZERO).unwrap();
    let all: Vec<PrimPath> = evaluated.layers.iter().map(|l| l.path.clone()).collect();
    let missing = PrimPath::new("/comps/gone/layers/x").unwrap();
    for n in [0, 3, 16, 17, all.len()] {
        // Every third layer from the back, and one the comp does not have.
        let mut selected: Vec<PrimPath> = all.iter().rev().step_by(3).take(n).cloned().collect();
        selected.insert(selected.len() / 2, missing.clone());
        let listed: Vec<&PrimPath> = evaluated
            .layers
            .iter()
            .filter(|l| selected.contains(&l.path))
            .map(|l| &l.path)
            .collect();
        let found: Vec<&PrimPath> = crate::common::layers_in(&evaluated, &selected)
            .map(|l| &l.path)
            .collect();
        assert_eq!(found, listed, "{n} selected");
        let in_order: Vec<&PrimPath> = selected
            .iter()
            .filter_map(|p| evaluated.layer(p))
            .map(|l| &l.path)
            .collect();
        let at: Vec<&PrimPath> = crate::common::layers_at(&evaluated, &selected)
            .map(|l| &l.path)
            .collect();
        assert_eq!(at, in_order, "{n} selected, in selection order");
        let set = crate::common::PathSet::new(&selected);
        assert!(all.iter().all(|p| set.contains(p) == selected.contains(p)));
    }
}

/// Window ▸ Activity Log shows an entry's prim (`motion.go_to`): its comp
/// active, its layer the only one selected, the property it changed
/// revealed, the Timeline in front. A prim that is gone shows nothing.
#[test]
fn go_to_shows_a_prims_comp_layer_and_property() {
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let mut tl = TimelinePanel::default();
    let session = h.session();
    session.lock().selected_layers = vec![solid.clone()];
    let requests = h.action(
        &mut tl,
        Invocation::with_params(
            crate::actions::ids::GO_TO,
            json!({"path": shape, "attr": "transform:rotation"}),
        ),
    );
    {
        let s = session.lock();
        assert_eq!(s.active_comp.as_ref(), Some(&comp));
        assert_eq!(s.selected_layers, std::slice::from_ref(&shape));
        assert!(matches!(
            s.reveal.get(&shape),
            Some(crate::session::Reveal::Props(props))
                if *props == [(shape.clone(), "transform:rotation".to_owned())]
        ));
    }
    assert_eq!(requests.open, [bae_ui::PanelId::new("timeline")]);

    let gone = h.action(
        &mut tl,
        Invocation::with_params(crate::actions::ids::GO_TO, json!({"path": "/Nowhere"})),
    );
    assert!(gone.open.is_empty());
    assert_eq!(session.lock().selected_layers, [shape]);
}

/// A render whose frames lack something (footage drawn as colour bars, an
/// effect left out) is Done with warnings: the status says so and the
/// reasons show under the item.
#[test]
fn a_render_with_failed_footage_is_done_with_warnings() {
    let mut h = Harness::new();
    let queue = crate::render_queue::SharedRenderQueue::default();
    h.resources.insert(queue.clone());
    let (comp, layer, _) = h.comp_with_layers();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let id = queue
        .lock()
        .add_proxy(&info, &dir.path().join("p.png"), None);
    // By the names the user knows, not the project's paths.
    let name = query::display_name_of(&h.stage, &layer);
    let mut failed = bae_render::FailedFootage {
        file: "/Volumes/shoot/A001.mov".into(),
        layers: vec![layer],
        message: "CopyDecodedFrame failed".into(),
        frames: vec![0, 1, 2],
    };
    let warning = crate::render_queue::failed_footage(&h.stage, &failed);
    assert_eq!(
        warning,
        format!(
            "“A001.mov” could not be read: colour bars were rendered (layer {name}, frames 0–2): \
             CopyDecodedFrame failed"
        )
    );
    failed.message = bae_render::FILE_IS_MISSING.into();
    assert_eq!(
        crate::render_queue::failed_footage(&h.stage, &failed),
        format!(
            "The file of “A001.mov” is missing: colour bars were rendered (layer {name}, frames 0–2)"
        )
    );
    queue.lock().item_mut(id).unwrap().status = crate::render_queue::ItemStatus::Done {
        files: 3,
        first: dir.path().join("p_0000.png"),
        seconds: 0.1,
        warnings: vec![warning.clone()],
    };
    let mut panel = crate::RenderQueuePanel::default();
    h.ctx.enable_accesskit();
    let mut requests = PanelRequests::default();
    let pid = PanelId::new("render_queue");
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
        ..Default::default()
    };
    let mut out = h.ctx.run_ui(raw, |ui| {
        let mut cx = PanelContext::new(
            &pid,
            "render_queue",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        panel.ui(ui, &mut cx);
    });
    out.textures_delta.clear();
    // Labels hold their text as the node's value.
    let texts: Vec<String> = out
        .platform_output
        .accesskit_update
        .map(|u| {
            u.nodes
                .iter()
                .flat_map(|(_, n)| n.label().into_iter().chain(n.value()))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    assert!(
        texts.iter().any(|l| l == "Done (with Warnings)"),
        "{texts:?}"
    );
    assert!(texts.contains(&warning), "{texts:?}");
}

/// An error that comes while a dialog is open is shown once that is closed, each once.
#[test]
fn alerts_wait_for_the_open_dialog() {
    use crate::dialogs::Dialog;
    let h = Harness::new();
    let alert = |message: &str| {
        let (id, mut requests) = (PanelId::new("dialog"), PanelRequests::default());
        let cx = PanelContext::new(&id, "", &h.stage, &h.author, &h.resources, &mut requests);
        crate::dialogs::alert(&cx, "Reload Footage", message.to_owned());
    };
    let shown = || {
        h.dialog_frame(Vec::new());
        match &h.dialogs().lock().open {
            Some(Dialog::Alert { message, .. }) => message.clone(),
            Some(_) => "a dialog".to_owned(),
            None => "nothing".to_owned(),
        }
    };
    h.dialogs().lock().open = Some(Dialog::BackgroundColor([0; 3]));
    for message in ["first", "second", "first"] {
        alert(message);
    }
    assert_eq!(shown(), "a dialog");
    for next in ["first", "second", "nothing"] {
        h.dialog_frame(vec![key(egui::Key::Escape)]);
        // (Shut or not, a dialog has a frame to come up in.)
        assert_eq!(shown(), next);
        assert_eq!(h.dialogs().is_open(), next != "nothing");
    }
}
