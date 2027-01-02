use std::path::PathBuf;
use std::sync::Mutex;

use bae_app::{AppBuilder, Resources};
use bae_model::{AuthorId, CommandRegistry, FrameRate, Time};
use bae_ui::{PanelId, PanelRequests};
use egui::{Event, PointerButton, Pos2, RawInput};

use super::*;

const COLUMNS: &[Column] = &[
    Column::new("Name", 140.0, true, true),
    Column::new("Label", 23.0, true, false),
    Column::new("Frame Rate", 60.0, true, false),
    Column::new("Media Duration", 96.0, true, false),
];

/// An editor's answers: a sequence is its own to open, the rest is not.
#[derive(Default)]
struct Side {
    selected: Mutex<Vec<PrimPath>>,
    asked: Mutex<Asked>,
    opened: Mutex<Vec<PrimPath>>,
    footer: Mutex<Footer>,
    /// Where the buttons are.
    buttons: Mutex<Option<Rect>>,
    look: Mutex<Option<Look>>,
    beside: Mutex<Option<(Rect, usize)>>,
}

impl ProjectSide for Side {
    fn selected(&self, _: &PanelContext<'_>) -> Vec<PrimPath> {
        self.selected.lock().unwrap().clone()
    }
    fn select(&self, _: &PanelContext<'_>, items: Vec<PrimPath>) {
        *self.selected.lock().unwrap() = items;
    }
    fn asked(&self, _: &PanelContext<'_>) -> Asked {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
    fn columns(&self) -> &'static [Column] {
        COLUMNS
    }
    fn look(&self) -> Look {
        self.look.lock().unwrap().unwrap_or_default()
    }
    fn title(&self, _: &PanelContext<'_>) -> Option<String> {
        self.look
            .lock()
            .unwrap()
            .map(|_| "Project: Rough cut".into())
    }
    fn beside(&self, ui: &mut Ui, _: &PanelContext<'_>, shown: usize) {
        *self.beside.lock().unwrap() = Some((ui.max_rect(), shown));
    }
    fn sorts(&self) -> bool {
        true
    }
    fn views(&self) -> &'static [View] {
        &[View::List, View::Icons]
    }
    fn footer(&self, _: &mut Ui, _: &mut PanelContext<'_>, at: Rect) -> Footer {
        *self.buttons.lock().unwrap() = Some(at);
        std::mem::take(&mut *self.footer.lock().unwrap())
    }
    fn menu(&self, _: &mut Ui, _: &mut PanelContext<'_>, _: On<'_>) -> Option<Chosen> {
        None
    }
    fn open(&self, _: &mut PanelContext<'_>, item: Item<'_>) -> bool {
        let own = matches!(item.kind, Kind::Of(of) if of.as_str() == "Sequence");
        if own {
            self.opened.lock().unwrap().push(item.path.clone());
        }
        own
    }
    fn files_dropped(
        &self,
        _: &egui::Context,
        cx: &mut PanelContext<'_>,
        files: Vec<PathBuf>,
        into: Option<PrimPath>,
    ) {
        cx.invoke_with("test.import", json!({"files": files, "into": into}));
    }
    fn action(
        &self,
        panel: &mut ProjectPanel,
        action: &Invocation,
        cx: &mut PanelContext<'_>,
    ) -> bool {
        match action.id.as_str() {
            "open" => panel.open_selected(cx),
            "down" => panel.step(cx, true, false),
            _ => return false,
        }
        true
    }
}

struct Timed(&'static str, &'static str, f64);

impl ItemKind for Timed {
    fn type_name(&self) -> &'static str {
        self.0
    }
    fn icon(&self) -> Icon {
        Icon::Composition
    }
    fn facts(&self, stage: &Stage, item: &PrimPath) -> Facts {
        let seconds = stage.prim(item).and_then(|v| v.value("label")?.as_f64());
        Facts {
            rate: Some(FrameRate::from_fps(self.2)),
            duration: seconds.map(Time::from_seconds),
            ..Facts::default()
        }
    }
    fn home(&self) -> Option<&'static str> {
        Some(self.1)
    }
}

struct Fx {
    stage: Stage,
    commands: CommandRegistry,
    author: AuthorId,
    resources: Resources,
    ctx: egui::Context,
    side: Arc<Side>,
    panel: ProjectPanel,
    width: f32,
    time: f64,
    /// What the last frame says, and where.
    written: Vec<(String, Rect)>,
}

impl Fx {
    /// With sequences, and with comps where `comps`.
    fn new(comps: bool) -> Self {
        let mut app = AppBuilder::new();
        let of = |name| Arc::new(name) as Arc<dyn ItemKind>;
        app.register_arc("Sequence", of(Timed("Sequence", "sequences", 25.0)))
            .unwrap();
        if comps {
            app.register_arc("Comp", of(Timed("Composition", "comps", 30.0)))
                .unwrap();
        }
        let side = Arc::new(Side::default());
        let mut commands = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut commands);
        Fx {
            stage: Stage::new(),
            commands,
            author: AuthorId::new("user:test").unwrap(),
            resources: Resources::new(),
            ctx: bae_ui::testing::ctx_with_fonts(),
            panel: ProjectPanel::new(side.clone(), app.registry(), None),
            side,
            width: 500.0,
            time: 0.0,
            written: Vec::new(),
        }
    }

    fn run(&mut self, id: &str, params: Value) {
        let author = &self.author;
        let done = self.commands.execute(&mut self.stage, author, id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}"));
    }

    fn make(&mut self, path: &str, prim_type: &str, name: Option<&str>, label: i64) -> PrimPath {
        self.run("prim.create", json!({"path": path, "prim_type": prim_type}));
        let set = |attr: &str, value: bae_model::Value| json!({"path": path, "attr": attr, "value": value});
        if let Some(name) = name {
            self.run(
                "attr.set",
                set("name", bae_model::Value::String(name.into())),
            );
        }
        if label > 0 {
            self.run("attr.set", set("label", bae_model::Value::Int(label)));
        }
        PrimPath::new(path).unwrap()
    }

    fn frame(&mut self, events: Vec<Event>) -> PanelRequests {
        let mut requests = PanelRequests::default();
        let id = PanelId::new("project");
        self.time += 0.05;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 600.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (stage, author, resources) = (&self.stage, &self.author, &self.resources);
        let panel = &mut self.panel;
        let mut out = self.ctx.run_ui(raw, |ui| {
            let mut cx = PanelContext::new(&id, "Project", stage, author, resources, &mut requests);
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        self.written.clear();
        for s in out.shapes {
            if let egui::Shape::Text(t) = s.shape {
                let place = t.visual_bounding_rect();
                self.written.push((t.galley.text().to_owned(), place));
            }
        }
        requests
    }

    fn click(&mut self, at: Pos2) -> PanelRequests {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![Event::PointerMoved(at), button(true)]);
        self.frame(vec![button(false)])
    }

    fn act(&mut self, id: &str) -> PanelRequests {
        let mut requests = PanelRequests::default();
        let panel = PanelId::new("project");
        let mut cx = PanelContext::new(
            &panel,
            "Project",
            &self.stage,
            &self.author,
            &self.resources,
            &mut requests,
        );
        assert!(self.panel.on_action(&Invocation::new(id), &mut cx));
        requests
    }

    fn names(&self) -> Vec<String> {
        let shown = self.panel.shown(&self.stage, &|_| None);
        let name = |p: &PrimPath| name_of(&self.stage, p);
        shown.iter().map(name).collect()
    }
}

/// Items of the kinds there are, wherever the model keeps them; what is in one is none, and
/// those of a pack that is not installed are not seen.
#[test]
fn it_lists_the_kinds_there_are() {
    for comps in [true, false] {
        let mut fx = Fx::new(comps);
        fx.make("/comps", "Folder", None, 0);
        fx.make("/comps/A", "Comp", Some("Titles"), 0);
        fx.make("/sequences", "Folder", None, 0);
        fx.make("/sequences/S", "Sequence", Some("Cut"), 0);
        fx.make("/sequences/S/tracks", "Scope", None, 0);
        fx.make("/sequences/S/tracks/F", "Folder", Some("inside"), 0);
        fx.make("/drawings", "Folder", Some("drawings"), 0);
        fx.make("/drawings/D", "Drawing", Some("Logo"), 0);
        fx.make("/assets", "Folder", None, 0);
        fx.make("/assets/clip", "Asset", Some("clip.mov"), 0);
        let mut want = vec!["Cut", "drawings", "clip.mov"];
        if comps {
            want.insert(0, "Titles");
        }
        assert_eq!(fx.names(), want, "comps: {comps}");
    }
}

/// A folder is gone into, and left again; what is searched for and dropped is in it.
#[test]
fn a_folder_is_entered_and_left() {
    let mut fx = Fx::new(true);
    let day = fx.make("/day", "Folder", Some("Day 1"), 0);
    let night = fx.make("/day/night", "Folder", Some("Night"), 0);
    let shot = fx.make("/day/night/shot", "Asset", Some("shot.mov"), 0);
    fx.make("/other", "Asset", Some("other.mov"), 0);
    assert_eq!(fx.names(), ["Day 1", "Night", "shot.mov", "other.mov"]);
    *fx.side.selected.lock().unwrap() = vec![day.clone()];
    fx.act("open");
    assert_eq!(fx.names(), ["Night", "shot.mov"]);
    *fx.side.selected.lock().unwrap() = vec![night.clone()];
    fx.act("open");
    assert_eq!(fx.names(), ["shot.mov"]);
    let stage = &fx.stage;
    fx.panel.leave_folder(stage);
    assert_eq!(fx.panel.inside.as_ref(), Some(&day));
    let stage = &fx.stage;
    fx.panel.leave_folder(stage);
    assert_eq!(fx.panel.inside, None);
    // Shown where another panel asks for it: in its folder.
    fx.side.asked.lock().unwrap().reveal = Some(shot.clone());
    fx.frame(Vec::new());
    assert_eq!(fx.panel.inside, Some(night.clone()));
    assert_eq!(*fx.side.selected.lock().unwrap(), [shot]);
    // The folder is deleted: everything is there again.
    fx.run("prim.delete", json!({"path": night}));
    fx.frame(Vec::new());
    assert_eq!(fx.names(), ["Day 1", "other.mov"]);
}

/// The side is asked what a double-click opens; what it leaves alone opens where it is from.
#[test]
fn the_side_opens_what_it_knows() {
    let mut fx = Fx::new(true);
    let comp = fx.make("/A", "Comp", Some("Titles"), 0);
    let cut = fx.make("/S", "Sequence", Some("Cut"), 0);
    let clip = fx.make("/clip", "Asset", Some("clip.mov"), 0);
    let mut open = |item: &PrimPath| {
        *fx.side.selected.lock().unwrap() = vec![item.clone()];
        fx.act("open").invocations
    };
    let shown = open(&comp);
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (shown[0].id.as_str(), &shown[0].params["path"]),
        ("view.show", &json!(comp))
    );
    assert!(open(&cut).is_empty());
    assert!(
        open(&clip).is_empty(),
        "footage has no workspace of its own"
    );
    assert_eq!(*fx.side.opened.lock().unwrap(), [cut]);
}

/// A click on a column's title sorts by it, within each folder; a second one the other way.
#[test]
fn a_column_sorts() {
    let mut fx = Fx::new(true);
    fx.make("/A", "Comp", Some("b"), 3);
    fx.make("/B", "Sequence", Some("C"), 1);
    fx.make("/C", "Comp", Some("a"), 2);
    fx.make("/F", "Folder", Some("folder"), 0);
    fx.make("/F/x", "Comp", Some("x"), 2);
    fx.make("/F/y", "Comp", Some("y"), 1);
    fx.frame(Vec::new());
    assert_eq!(
        fx.names(),
        ["b", "C", "a", "folder", "x", "y"],
        "as they were made"
    );
    let mut by = |title: &str, down| {
        fx.panel.sorted = Some((title.to_owned(), down));
        fx.names().join(" ")
    };
    assert_eq!(by("Name", false), "a b C folder x y");
    assert_eq!(by("Name", true), "folder y x C b a");
    assert_eq!(by("Media Duration", false), "folder y x C a b");
    assert_eq!(by("Frame Rate", false), "folder x y C a b");
    // By the title: the head is under the search field.
    fx.panel.sorted = None;
    let name = (0..40)
        .map(|i| pos2(60.0, 10.0 + 5.0 * i as f32))
        .find(|at| {
            fx.click(*at);
            fx.panel.sorted.is_some()
        });
    let name = name.expect("a title to click");
    assert_eq!(fx.panel.sorted, Some(("Name".to_owned(), false)));
    fx.click(name);
    assert_eq!(fx.panel.sorted, Some(("Name".to_owned(), true)));
}

/// Premiere's way: higher rows, the count right of the search field, the tab's own words. The
/// count goes where the panel is too narrow for it.
#[test]
fn a_craft_says_how_the_list_looks() {
    let mut fx = Fx::new(true);
    for path in ["/S1", "/S2", "/S3"] {
        fx.make(path, "Sequence", Some(&path[1..]), 0);
    }
    let pitch = |fx: &mut Fx| {
        fx.frame(Vec::new());
        fx.frame(Vec::new());
        let of = |name: &str| fx.written.iter().find(|(t, _)| t == name).unwrap().1;
        let [a, b, c] = ["S1", "S2", "S3"].map(|n| of(n).top());
        assert!((c - b - (b - a)).abs() < 0.01);
        b - a
    };
    assert_eq!(pitch(&mut fx), 19.0);
    assert!(fx.side.beside.lock().unwrap().is_none());
    *fx.side.look.lock().unwrap() = Some(Look {
        row: 24.0,
        labels_by_name: true,
        beside: 120.0,
    });
    assert_eq!(pitch(&mut fx), 24.0);
    let (at, shown) = fx.side.beside.lock().unwrap().take().unwrap();
    assert_eq!((at.width(), shown), (120.0, 3));
    assert!(at.right() <= 500.0);
    fx.width = 190.0;
    fx.frame(Vec::new());
    assert!(fx.side.beside.lock().unwrap().is_none());
    let mut requests = PanelRequests::default();
    let id = PanelId::new("project");
    let cx = PanelContext::new(
        &id,
        "Project",
        &fx.stage,
        &fx.author,
        &fx.resources,
        &mut requests,
    );
    assert_eq!(fx.panel.tab(&cx).title, "Project: Rough cut");
}

/// What this program has no workspace for is an item, too; it is shown where it can be.
#[test]
fn items_of_other_programs_are_listed_and_opened_there() {
    let mut app = AppBuilder::new();
    let own: Arc<dyn ItemKind> = Arc::new(Timed("Cut", "sequences", 25.0));
    app.register_arc("Sequence", own).unwrap();
    elsewhere::register(&mut app);
    let mut fx = Fx::new(true);
    fx.panel = ProjectPanel::new(fx.side.clone(), app.registry(), None);
    fx.make("/S", "Sequence", Some("Cut 1"), 0);
    fx.make("/C", "Comp", Some("Title"), 0);
    let drawing = fx.make("/D", "Drawing", Some("Logo"), 0);
    assert_eq!(fx.names(), ["Cut 1", "Title", "Logo"]);
    let kinds = app.registry::<dyn ItemKind>();
    assert_eq!(kinds.get("Sequence").unwrap().type_name(), "Cut");
    assert_eq!(kinds.get("Drawing").unwrap().type_name(), "BAI Document");
    *fx.side.selected.lock().unwrap() = vec![drawing.clone()];
    let shown = fx.act("open").invocations;
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (shown[0].id.as_str(), &shown[0].params["path"]),
        (bae_ui::action::ids::SHOW, &json!(drawing))
    );
}

/// Columns wider than the panel scroll; the buttons below them do not, and stay in it.
#[test]
fn the_buttons_are_in_a_narrow_panel() {
    let mut fx = Fx::new(true);
    fx.make("/S", "Sequence", Some("Cut"), 0);
    for width in [500.0, 200.0] {
        fx.width = width;
        for _ in 0..3 {
            fx.frame(Vec::new());
        }
        let buttons = fx.side.buttons.lock().unwrap().take().unwrap();
        assert!(buttons.right() <= width + 0.5, "{width}: {buttons:?}");
        assert!(buttons.width() > width - 40.0, "{width}: {buttons:?}");
    }
}

/// Both views have the same items to click and to drag; the layout keeps which it was.
#[test]
fn icons_are_the_same_items() {
    let mut fx = Fx::new(true);
    let folder = fx.make("/F", "Folder", Some("folder"), 0);
    fx.make("/F/x", "Comp", Some("x"), 0);
    let cut = fx.make("/S", "Sequence", Some("Cut"), 0);
    fx.side.footer.lock().unwrap().view = Some(View::Icons);
    fx.frame(Vec::new());
    assert_eq!(fx.panel.view, View::Icons);
    assert_eq!(
        fx.names(),
        ["folder", "Cut"],
        "no folder is open among icons"
    );
    let mut found = HashSet::new();
    for y in (40..200).step_by(10) {
        for x in [60.0, 60.0 + CELL.x] {
            fx.click(pos2(x, y as f32));
            fx.time += 1.0;
            found.extend(fx.side.selected.lock().unwrap().iter().cloned());
        }
    }
    assert_eq!(found, HashSet::from([folder, cut]));
    let state = fx.panel.save_state().unwrap();
    assert_eq!(state["view"], "icons");
    let again = ProjectPanel::new(fx.side.clone(), fx.panel.kinds.clone(), Some(&state));
    assert_eq!(again.view, View::Icons);
}

/// Five thousand items: a frame after the first costs what is on the screen, and no list is
/// made anew for an edit in a comp.
#[test]
fn many_items_are_listed_once() {
    let mut fx = Fx::new(true);
    fx.make("/A", "Comp", Some("comp"), 0);
    fx.make("/A/layers", "Scope", None, 0);
    let layer = fx.make("/A/layers/L", "Layer", Some("layer"), 0);
    let author = fx.author.clone();
    fx.stage
        .transact(&author, "Many", |tx| {
            for i in 0..5000 {
                tx.apply(bae_model::Op::CreatePrim {
                    path: PrimPath::new(&format!("/item_{i}")).unwrap(),
                    specifier: Default::default(),
                    prim_type: Some(PrimType::ASSET),
                    index: None,
                })?;
            }
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    // (The stage keeps its changes from the first time that it is asked for them.)
    fx.frame(Vec::new());
    fx.frame(Vec::new());
    let rows = |fx: &Fx| {
        fx.panel
            .rows_cache
            .borrow()
            .as_ref()
            .map(|c| c.rows.clone())
    };
    let first = rows(&fx).unwrap();
    assert_eq!(first.len(), 5001);
    let set = json!({"path": layer, "attr": "name", "value": bae_model::Value::String("l".into())});
    fx.run("attr.set", set);
    fx.frame(Vec::new());
    assert!(Arc::ptr_eq(&first, &rows(&fx).unwrap()));
    fx.make("/one_more", "Asset", None, 0);
    fx.frame(Vec::new());
    assert_eq!(rows(&fx).unwrap().len(), 5002);
}

/// What it says has Chinese.
#[test]
fn everything_has_chinese() {
    bae_ui::i18n::register(ZH);
    for text in [
        "Up One Folder",
        "Subclip",
        "Folder",
        "Footage",
        MISSING_FOOTAGE,
    ] {
        assert!(bae_ui::i18n::has_translation(text), "{text}");
    }
}

#[test]
fn scrolling_four_thousand_sources() {
    use std::{sync::atomic::Ordering, time::Instant};
    let mut fx = Fx::new(true);
    let mut last = None;
    for i in 0..4000 {
        let path = format!("/P{i:04}");
        last = Some(fx.make(&path, "Comp", Some(&format!("Shot {i:04}")), 0));
        fx.run("attr.set",json!({"path":path,"attr":"source:format","value":bae_model::Value::String(["psd","ai","aep","prproj","blend","drp"][i%6].into())}));
    }
    let scroll = || {
        vec![
            Event::PointerMoved(pos2(180., 420.)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., -48.),
                phase: egui::TouchPhase::Move,
                modifiers: Default::default(),
            },
        ]
    };
    let mut missed = vec![];
    for view in [View::List, View::Icons] {
        fx.panel.set_view(view);
        for before in [true, false] {
            BASELINE.store(before, Ordering::Relaxed);
            for _ in 0..12 {
                fx.frame(scroll());
            }
            let start = Instant::now();
            let mut rows = std::collections::BTreeSet::new();
            for _ in 0..80 {
                fx.frame(scroll());
                for (s, _) in &fx.written {
                    if s.starts_with("Shot") {
                        rows.insert(s.clone());
                    }
                }
            }
            println!(
                "SCROLL view={view:?} baseline={before} us_per_pass={} visited={}",
                start.elapsed().as_micros() / 80,
                rows.len()
            );
            assert!(rows.len() > 30);
        }
        fx.panel.scroll_to_item(last.clone().unwrap());
        for _ in 0..25 {
            fx.frame(vec![]);
        }
        let last_names = fx
            .written
            .iter()
            .filter(|(s, _)| s.starts_with("Shot"))
            .map(|(s, _)| s.as_str())
            .collect::<Vec<_>>();
        let reached = last_names.iter().any(|s| s.contains("3999"));
        println!(
            "SCROLL view={view:?} reached={reached} first={:?} last={:?} pending={:?}",
            last_names.first(),
            last_names.last(),
            fx.panel.scroll_to
        );
        if !reached {
            missed.push(view);
        }
        fx.panel.scroll_to_item(PrimPath::new("/P0000").unwrap());
        for _ in 0..25 {
            fx.frame(vec![]);
        }
    }
    assert!(missed.is_empty(), "last row not reached: {missed:?}");
}
