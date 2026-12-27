//! The canvas without a window: what is on it is looked at.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_app::Resources;
use bae_blocks::{Blocks, OpenBlocks, Record};
use bae_model::tiles::Content;
use bae_model::{AuthorId, BlockName, CommandRegistry, Op, PrimPath, Stage, Tiles, Value};
use bae_photo::query::ColorMode;
use bae_photo::tiles::{self, SIDE};
use bae_ui::testing::{Camera, clashes, ctx_with_fonts};
use bae_ui::theme::color;
use bae_ui::{Panel as _, PanelContext, PanelId, PanelRequests, PanelSpawn};
use egui::{Color32, ColorImage, Pos2, Rect, vec2};
use serde_json::{Value as Json, json};

use crate::canvas::Canvas;
use crate::state::SharedPhoto;
use crate::tools::Options;

/// How high the option bar is in a picture.
const BAR: f32 = 34.0;
const RED: [u8; 4] = [200, 10, 20, 255];

struct Desk {
    stage: Stage,
    commands: CommandRegistry,
    blocks: Blocks,
    resources: Resources,
    canvas: Canvas,
    ctx: egui::Context,
    camera: Camera,
    photo: PrimPath,
    layer: PrimPath,
    size: egui::Vec2,
    /// The option bar over the canvas, where a picture is to have it.
    options: Option<Options>,
    /// What the canvas asked for, in this order.
    asked: Vec<String>,
    _dir: tempfile::TempDir,
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

fn run(stage: &mut Stage, commands: &CommandRegistry, id: &str, params: Json) -> PrimPath {
    let done = commands.execute(stage, &me(), id, params).unwrap();
    PrimPath::new(done.output["path"].as_str().unwrap_or("/")).unwrap()
}

impl Desk {
    /// A document of 512 × 256 that is empty but for an empty layer; 100 %.
    fn new() -> Self {
        crate::names_in_chinese();
        let dir = tempfile::tempdir().unwrap();
        let blocks = Blocks::new(dir.path(), None);
        let open = OpenBlocks::default();
        open.set(Some(blocks.clone()));
        let mut commands = CommandRegistry::new();
        bae_photo::register_commands(&mut commands, &open).unwrap();
        let mut stage = Stage::new();
        let size = json!({"name": "a", "size": [512, 256], "background": "transparent"});
        let photo = run(&mut stage, &commands, "photo.create", size);
        let within = json!({"within": photo});
        let layer = run(&mut stage, &commands, "photo.create_layer", within);
        let mut resources = Resources::new();
        resources.insert(open);
        resources.insert(SharedPhoto::default());
        resources.insert(bae_ui::own_steps::OwnSteps::default());
        let id = PanelId::new("ps.canvas");
        let canvas = Canvas::new(&PanelSpawn {
            id: &id,
            state: None,
            resources: &resources,
        });
        Desk {
            stage,
            commands,
            blocks,
            resources,
            canvas,
            ctx: ctx_with_fonts(),
            camera: Camera::default(),
            photo,
            layer,
            size: vec2(700.0, 400.0),
            options: None,
            asked: Vec::new(),
            _dir: dir,
        }
    }

    fn frame(&mut self) -> egui::FullOutput {
        self.frame_with(Vec::new())
    }

    /// Commands run after the frame, as in the program.
    fn frame_with(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let id = PanelId::new("ps.canvas");
        let author = me();
        let mut requests = PanelRequests::default();
        let mut cx = PanelContext::new(
            &id,
            "Canvas",
            &self.stage,
            &author,
            &self.resources,
            &mut requests,
        );
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let (canvas, options) = (&mut self.canvas, &mut self.options);
        let output = self.ctx.run_ui(input, |ui| {
            let Some(options) = options else {
                return canvas.ui(ui, &mut cx);
            };
            let whole = ui.available_rect_before_wrap();
            let (bar, rest) = whole.split_top_bottom_at_y(whole.top() + BAR);
            ui.painter().rect_filled(bar, 0.0, color::PANEL);
            let part = |at: Rect| egui::UiBuilder::new().max_rect(at);
            ui.scope_builder(part(bar), |ui| options.ui(ui, &mut cx));
            ui.scope_builder(part(rest), |ui| canvas.ui(ui, &mut cx));
        });
        for asked in requests.invocations {
            if self.commands.infos().any(|i| i.id == asked.id) {
                let id = &asked.id;
                let mut params = asked.params;
                if bae_model::take_preview(&mut params) {
                    let command = self.commands.get(id).unwrap().clone();
                    let shown = |tx: &mut bae_model::Transaction<'_>| command.run_json(tx, params);
                    self.stage.preview(&author, &|_| true, shown).unwrap();
                } else {
                    let done = self.commands.execute(&mut self.stage, &author, id, params);
                    done.unwrap();
                }
            }
            self.asked.push(asked.id);
        }
        output
    }

    fn see(&mut self, events: Vec<egui::Event>) -> ColorImage {
        let output = self.frame_with(events);
        self.camera.take(&self.ctx, output)
    }

    /// Presses or lets go at a pixel of the document.
    fn button(at: [f32; 2], pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::PointerButton {
            pos: place(at),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        }
    }

    /// Until `right` says so: the picture then.
    #[track_caller]
    fn until(&mut self, right: impl Fn(&ColorImage) -> bool) -> ColorImage {
        let start = Instant::now();
        loop {
            let output = self.frame();
            assert_eq!(clashes(&output), Vec::<String>::new());
            let picture = self.camera.take(&self.ctx, output);
            if right(&picture) {
                return picture;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{:?}",
                at(&picture, [128, 128])
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// When nothing new comes any more: all tiles have been made.
    fn still(&mut self) -> ColorImage {
        let start = Instant::now();
        let mut quiet = 0;
        while quiet < 5 {
            assert!(start.elapsed() < Duration::from_secs(60));
            let output = self.frame();
            // (It asks for another picture whenever something comes.)
            let mut asks = output.viewport_output.values();
            let rests = asks.all(|v| v.repaint_delay > Duration::from_secs(1));
            quiet = if rests { quiet + 1 } else { 0 };
            self.camera.skip(output);
            std::thread::sleep(Duration::from_millis(15));
        }
        self.see(Vec::new())
    }

    /// The left half of the document is this.
    fn put(&mut self, name: BlockName) {
        let mut tiles = Tiles::new(tiles::format(ColorMode::Rgb, 8));
        tiles.put([([0, 0], Content::Block(name))]);
        self.set("pixels", Value::Tiles(tiles.into()));
    }

    fn set(&mut self, attr: &str, value: Value) {
        let set = Op::SetValue {
            path: self.layer.clone(),
            attr: attr.into(),
            value: Some(value),
        };
        let edit = |tx: &mut bae_model::Transaction<'_>| tx.apply(set).map(|_| ());
        let done = self
            .stage
            .transact::<_, bae_model::ModelError>(&me(), "set", edit);
        done.unwrap();
    }
}

fn record(color: [u8; 4]) -> Record {
    let count = usize::from(SIDE) * usize::from(SIDE);
    let pixels = color.repeat(count);
    Record::new(tiles::format(ColorMode::Rgb, 8), pixels).unwrap()
}

fn place([x, y]: [f32; 2]) -> Pos2 {
    Pos2::new(350.0 - 256.0 + x, (400.0 - 16.0) / 2.0 - 128.0 + y)
}

/// What is at a pixel of the document: its middle is the canvas's, and above the status bar.
fn at(picture: &ColorImage, [x, y]: [usize; 2]) -> Color32 {
    let [left, top] = [350 - 256, (400 - 16) / 2 - 128];
    picture[(left + x, top + y)]
}

#[test]
fn the_canvas_shows_the_document_and_what_is_not_there() {
    let mut desk = Desk::new();
    let name = desk.blocks.put(record(RED));
    desk.put(name);
    let red = Color32::from_rgb(RED[0], RED[1], RED[2]);
    let picture = desk.until(|p| at(p, [128, 128]) == red);
    assert_eq!([at(&picture, [2, 2]), at(&picture, [253, 253])], [red; 2]);
    // Nothing: squares, eight a side.
    let squares = [at(&picture, [260, 8]), at(&picture, [268, 8])];
    let light = |c: Color32| c == Color32::WHITE;
    assert_ne!(light(squares[0]), light(squares[1]), "{squares:?}");
    // Half of it.
    let half = json!({"layers": [desk.layer], "opacity": 0});
    run(&mut desk.stage, &desk.commands, "photo.update_layers", half);
    desk.until(|p| at(p, [128, 128]) == at(p, [160, 160]) && at(p, [128, 128]) != red);
    // Another document has a tab of its own, and its own picture.
    let white = json!({"name": "b", "size": [512, 256], "background": "white"});
    let other = run(&mut desk.stage, &desk.commands, "photo.create", white);
    let state = crate::state::of(&desk.resources);
    state.lock().show(other);
    desk.until(|p| at(p, [268, 8]) == at(p, [260, 8]) && light(at(p, [260, 8])));
    state.lock().show(desk.photo.clone());
    desk.until(|p| at(p, [268, 8]) != at(p, [260, 8]));
}

#[test]
fn what_is_not_here_yet_is_waited_for_and_not_asked_for_all_the_time() {
    let mut desk = Desk::new();
    let record = record(RED);
    desk.put(record.name());
    let start = Instant::now();
    while !desk.canvas.waits() {
        assert!(start.elapsed() < Duration::from_secs(20));
        let output = desk.frame();
        desk.camera.skip(output);
        std::thread::sleep(Duration::from_millis(5));
    }
    let made = desk.canvas.made();
    for _ in 0..20 {
        let output = desk.frame();
        desk.camera.skip(output);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(desk.canvas.made(), made);
    desk.blocks.put(record);
    let red = Color32::from_rgb(RED[0], RED[1], RED[2]);
    desk.until(|p| at(p, [128, 128]) == red);
    assert!(!desk.canvas.waits());
}

#[test]
fn a_stroke_is_seen_while_it_is_painted_and_is_one_step() {
    let mut desk = Desk::new();
    let name = desk.blocks.put(record([0, 0, 200, 255]));
    desk.put(name);
    let blue = Color32::from_rgb(0, 0, 200);
    desk.until(|p| at(p, [128, 128]) == blue);
    let state = crate::state::of(&desk.resources);
    {
        let mut state = state.lock();
        state.tool = "brush";
        state.foreground = [1.0, 0.0, 0.0];
        let mut set = state.set_of("brush");
        set.brush.size = 20.0;
        state.sets.insert("brush", set);
    }
    let red = Color32::RED;
    let none = egui::Modifiers::NONE;
    let moved = |at| egui::Event::PointerMoved(place(at));
    desk.see(vec![moved([60.0, 60.0])]);
    let undo = |desk: &Desk| desk.stage.undo_label(&me()).map(str::to_owned);
    let before = undo(&desk);
    desk.see(vec![Desk::button([60.0, 60.0], true, none)]);
    desk.until(|p| at(p, [60, 60]) == red);
    desk.see(vec![moved([120.0, 60.0]), moved([180.0, 60.0])]);
    let picture = desk.until(|p| at(p, [180, 60]) == red);
    // The way between, and nothing beside it; the project has none of it yet.
    assert_eq!(
        [at(&picture, [120, 60]), at(&picture, [120, 80])],
        [red, blue]
    );
    assert_eq!(undo(&desk), before);
    desk.see(vec![Desk::button([180.0, 60.0], false, none)]);
    desk.until(|p| at(p, [120, 60]) == red);
    let start = Instant::now();
    while undo(&desk) == before {
        assert!(start.elapsed() < Duration::from_secs(20));
        // (It never goes away in between.)
        assert_eq!(at(&desk.see(Vec::new()), [120, 60]), red);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(undo(&desk).as_deref(), Some("Brush Tool"));
    let made = desk.canvas.made();
    for _ in 0..10 {
        assert_eq!(at(&desk.see(Vec::new()), [120, 60]), red);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(desk.canvas.made(), made, "the same picture was made again");
    // With Shift from where it ended, and at once another one: both are there.
    let shift = egui::Modifiers::SHIFT;
    desk.see(vec![
        moved([180.0, 200.0]),
        Desk::button([180.0, 200.0], true, shift),
        Desk::button([180.0, 200.0], false, shift),
        Desk::button([30.0, 200.0], true, none),
        Desk::button([30.0, 200.0], false, none),
    ]);
    let picture = desk.until(|p| at(p, [180, 130]) == red && at(p, [30, 200]) == red);
    assert_eq!(at(&picture, [100, 200]), blue);
    let puts = |desk: &Desk| {
        desk.asked
            .iter()
            .filter(|id| *id == "photo.put_pixels")
            .count()
    };
    let start = Instant::now();
    while puts(&desk) < 3 {
        assert!(start.elapsed() < Duration::from_secs(20));
        desk.see(Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(desk.stage.undo(&me()).is_some());
    desk.until(|p| at(p, [30, 200]) == blue && at(p, [180, 130]) == red);
    assert!(desk.stage.undo(&me()).is_some());
    desk.until(|p| at(p, [180, 130]) == blue && at(p, [120, 60]) == red);
    // Where it is hidden nothing is painted, and that is said.
    let hide = json!({"layers": [desk.layer], "visible": false});
    run(&mut desk.stage, &desk.commands, "photo.update_layers", hide);
    desk.asked.clear();
    desk.see(vec![
        Desk::button([60.0, 60.0], true, none),
        Desk::button([60.0, 60.0], false, none),
    ]);
    assert_eq!(desk.asked, [bae_ui::action::ids::NOTICE]);
}

#[test]
fn a_marquee_holds_the_brush_and_what_is_selected_is_cleared_and_moved() {
    let mut desk = Desk::new();
    let name = desk.blocks.put(record(RED));
    desk.put(name);
    let red = Color32::from_rgb(RED[0], RED[1], RED[2]);
    desk.until(|p| at(p, [128, 128]) == red);
    let state = crate::state::of(&desk.resources);
    let none = egui::Modifiers::NONE;
    let moved = |at| egui::Event::PointerMoved(place(at));
    let drag = |desk: &mut Desk, from: [f32; 2], to: [f32; 2], held: egui::Modifiers| {
        desk.see(vec![moved(from)]);
        desk.see(vec![Desk::button(from, true, held)]);
        desk.see(vec![moved(to)]);
        desk.see(vec![Desk::button(to, false, held)]);
    };
    state.lock().tool = "marquee";
    drag(&mut desk, [40.0, 40.0], [100.0, 90.0], none);
    let photo = desk.photo.clone();
    let chosen = |at: [i32; 2]| state.lock().chosen(&photo).map(|c| c.pixels().at(at));
    assert_eq!(
        [chosen([40, 40]), chosen([99, 89]), chosen([100, 89])],
        [Some(255), Some(255), Some(0)]
    );
    assert_eq!(
        desk.asked.pop().as_deref(),
        Some(bae_ui::action::ids::OWN_STEP)
    );
    // With Alt a hole in it.
    drag(&mut desk, [60.0, 50.0], [70.0, 60.0], egui::Modifiers::ALT);
    assert_eq!([chosen([65, 55]), chosen([75, 55])], [Some(0), Some(255)]);
    // A brush leaves ink there only.
    {
        let mut state = state.lock();
        (state.tool, state.foreground) = ("brush", [0.0, 0.0, 1.0]);
        let mut set = state.set_of("brush");
        set.brush.size = 30.0;
        state.sets.insert("brush", set);
    }
    drag(&mut desk, [20.0, 55.0], [180.0, 55.0], none);
    let picture = desk.until(|p| at(p, [80, 55]) == Color32::BLUE);
    assert_eq!(
        [
            at(&picture, [30, 55]),
            at(&picture, [65, 55]),
            at(&picture, [120, 55])
        ],
        [red; 3]
    );
    let start = Instant::now();
    while !desk.asked.iter().any(|id| id == "photo.put_pixels") {
        assert!(start.elapsed() < Duration::from_secs(20));
        desk.see(Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
    // Clicked beside it: nothing is selected. And the layer goes with the Move tool.
    state.lock().tool = "marquee";
    drag(&mut desk, [200.0, 200.0], [200.0, 200.0], none);
    assert_eq!(chosen([80, 55]), None);
    state.lock().tool = "move";
    drag(&mut desk, [128.0, 128.0], [168.0, 118.0], none);
    let picture = desk.until(|p| at(p, [120, 45]) == Color32::BLUE);
    assert_eq!(at(&picture, [290, 100]), red);
    let undo = desk.stage.undo_label(&me()).map(str::to_owned);
    assert_eq!(undo.as_deref(), Some("Move"));
    // The pointer comes by several places in a frame: the layer is seen at the last.
    desk.see(vec![moved([128.0, 118.0])]);
    desk.see(vec![Desk::button([128.0, 118.0], true, none)]);
    desk.asked.clear();
    desk.see((0..9).map(|n| moved([130.0 + n as f32, 118.0])).collect());
    assert_eq!(desk.asked, ["photo.move"]);
    desk.see(vec![
        moved([128.0, 118.0]),
        Desk::button([128.0, 118.0], false, none),
    ]);
}

#[test]
fn what_is_selected_no_more_is_kept_as_its_parts() {
    use bae_photo::select::How;
    let mut desk = Desk::new();
    desk.see(Vec::new());
    let state = crate::state::of(&desk.resources);
    let photo = desk.photo.clone();
    let act = |desk: &Desk, id: &str| {
        let (panel, author) = (PanelId::new("ps.canvas"), me());
        let mut requests = PanelRequests::default();
        let (stage, resources) = (&desk.stage, &desk.resources);
        let mut cx = PanelContext::new(&panel, "Canvas", stage, &author, resources, &mut requests);
        let action = bae_ui::Invocation::new(id);
        assert!(crate::selecting::act(
            &state,
            &action,
            Some(&desk.blocks),
            &mut cx
        ));
    };
    act(&desk, "photo.select_all");
    let all = state.lock().chosen(&photo).unwrap();
    assert!(all.is_kept());
    // Nothing is left of it: nothing is selected, and there is nothing to undo about that.
    act(&desk, "photo.inverse");
    assert!(state.lock().chosen(&photo).is_none());
    assert!(!all.is_kept());
    act(&desk, "photo.reselect");
    let again = state.lock().chosen(&photo).unwrap();
    assert!(Arc::ptr_eq(&again, &all) && all.is_kept());
    assert_eq!(all.pixels().at([511, 255]), 255);
    assert_eq!(all.parts()[0].how, How::Add);
}

/// `cargo test --release -p bae-ui-photo how_long_a_lasso -- --ignored --nocapture`: what the
/// frame takes in which a ragged lasso on a large canvas is done, when it is known, and the frames
/// that show it.
#[test]
#[ignore = "a measurement"]
fn how_long_a_lasso_takes_on_a_large_canvas() {
    let mut desk = Desk::new();
    let size = json!({"name": "b", "size": [8000, 8000], "background": "transparent"});
    desk.photo = run(&mut desk.stage, &desk.commands, "photo.create", size);
    desk.size = vec2(1600.0, 1000.0);
    let state = crate::state::of(&desk.resources);
    state.lock().show(desk.photo.clone());
    desk.still();
    for feather in [0.0, 100.0] {
        {
            let mut state = state.lock();
            (state.tool, state.marquee.feather) = ("lasso", feather);
            // (Begun on what is selected it would move that.)
            state.choose(&desk.photo, None);
        }
        let mut seed = 1u32;
        let mut jump = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65536.0 * 4.0 - 2.0
        };
        let round = |n: u32| (n as f32 / 4000.0 * std::f32::consts::TAU).sin_cos();
        let mut way = (0..4000).map(round).map(|(sin, cos)| {
            Pos2::new(800.0 + 400.0 * cos + jump(), 480.0 + 400.0 * sin + jump())
        });
        let button = |pos: Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let first = way.next().unwrap();
        desk.see(vec![egui::Event::PointerMoved(first)]);
        desk.see(vec![button(first, true)]);
        desk.see(way.map(egui::Event::PointerMoved).collect());
        let start = Instant::now();
        let mut output = desk.frame_with(vec![button(first, false)]);
        let done = start.elapsed();
        output.textures_delta.clear();
        let chosen = state.lock().chosen(&desk.photo).unwrap();
        let known = start.elapsed();
        assert!(chosen.is_something() == Some(Ok(true)));
        let mut all = Vec::new();
        for _ in 0..9 {
            let start = Instant::now();
            let mut output = desk.frame();
            output.textures_delta.clear();
            let shapes = desk.ctx.tessellate(output.shapes, 1.0).len();
            all.push((start.elapsed().as_micros(), shapes));
        }
        all.sort_unstable();
        println!(
            "TIME feather {feather}: the frame of the release {} us, known after {} ms, a frame with it {} us, the slowest {} us",
            done.as_micros(),
            known.as_millis(),
            all[4].0,
            all[8].0
        );
    }
}

/// `BAE_PICTURES=<folder>`: pictures of the canvas with five layers, and with strokes, in each
/// language.
#[test]
fn pictures() {
    use bae_ui::i18n::{Lang, set_lang};
    use bae_ui_panels::table::pictures;
    let Some(folder) = pictures::wanted() else {
        return;
    };
    let mut desk = Desk::new();
    let size = [1280usize, 900];
    let photo = json!({"name": "Poster", "size": size, "background": "transparent"});
    let photo = run(&mut desk.stage, &desk.commands, "photo.create", photo);
    let far = |x: f32, y: f32, to: [f32; 2]| ((x - to[0]).powi(2) + (y - to[1]).powi(2)).sqrt();
    let round = |x: f32, y: f32, to: [f32; 2], r: f32| (r + 0.5 - far(x, y, to)).clamp(0.0, 1.0);
    let sky = |x: f32, y: f32| {
        let t = y / 900.0;
        let edge = (x.min(1280.0 - x).min(y).min(900.0 - y) / 90.0).clamp(0.0, 1.0);
        [
            40.0 + 200.0 * t,
            60.0 + 90.0 * t,
            130.0 - 40.0 * t,
            255.0 * edge,
        ]
    };
    type Colors<'c> = &'c dyn Fn(f32, f32) -> [f32; 4];
    let layers: [(&str, i32, Colors<'_>); 4] = [
        ("normal", 100, &sky),
        ("screen", 90, &|x, y| {
            let glow = (1.0 - far(x, y, [820.0, 380.0]) / 420.0).max(0.0);
            [255.0, 200.0, 120.0, 255.0 * glow * glow]
        }),
        ("multiply", 80, &|x, y| {
            [
                70.0,
                120.0,
                200.0,
                255.0 * round(x, y, [470.0, 520.0], 210.0),
            ]
        }),
        ("difference", 70, &|x, y| {
            let ring = round(x, y, [640.0, 450.0], 190.0) - round(x, y, [640.0, 450.0], 150.0);
            [250.0, 90.0, 60.0, 255.0 * ring]
        }),
    ];
    let side = usize::from(SIDE);
    for (n, (mode, opacity, color)) in layers.into_iter().enumerate() {
        let new = json!({"within": photo, "name": format!("Layer {}", n + 1)});
        desk.layer = run(&mut desk.stage, &desk.commands, "photo.create_layer", new);
        let mut all = Tiles::new(tiles::format(ColorMode::Rgb, 8));
        for [i, j] in (0..4).flat_map(|j| (0..5).map(move |i| [i, j])) {
            let pixel = |at: usize| {
                let [x, y] = [i * side + at % side, j * side + at / side];
                let inside = x < size[0] && y < size[1];
                let color = color(x as f32 + 0.5, y as f32 + 0.5).map(|v| v.round() as u8);
                if inside { color } else { [0; 4] }
            };
            let pixels = (0..side * side).flat_map(pixel).collect();
            let record = Record::new(tiles::format(ColorMode::Rgb, 8), pixels).unwrap();
            let name = desk.blocks.put(record);
            all.put([([i as i32, j as i32], Content::Block(name))]);
        }
        desk.set("pixels", Value::Tiles(all.into()));
        let looks = json!({"layers": [desk.layer], "blend_mode": mode, "opacity": opacity});
        run(
            &mut desk.stage,
            &desk.commands,
            "photo.update_layers",
            looks,
        );
    }
    desk.set("knockout", Value::Enum("shallow".into()));
    let state = crate::state::of(&desk.resources);
    state.lock().show(photo.clone());
    state.lock().rulers = true;
    desk.size = vec2(1200.0, 860.0);
    let both = |desk: &mut Desk, name: &str| {
        for (lang, of) in [(Lang::Zh, "zh"), (Lang::En, "en")] {
            set_lang(lang);
            let picture = desk.still();
            pictures::write(&folder.join(format!("{name}-{of}.png")), &picture).unwrap();
        }
    };
    both(&mut desk, "canvas");
    let new = json!({"within": photo, "name": "Layer 5"});
    desk.layer = run(&mut desk.stage, &desk.commands, "photo.create_layer", new);
    let id = PanelId::new("ps.options");
    let spawn = PanelSpawn {
        id: &id,
        state: None,
        resources: &desk.resources,
    };
    desk.options = Some(Options::new(&spawn));
    state.lock().select(vec![desk.layer.clone()]);
    let none = egui::Modifiers::NONE;
    let strokes = [
        (90.0, 0.0, 100.0, [1.0, 0.85, 0.2], 300.0),
        (60.0, 50.0, 60.0, [0.2, 0.9, 0.9], 430.0),
        (26.0, 100.0, 100.0, [1.0, 1.0, 1.0], 540.0),
        (70.0, 100.0, 30.0, [0.9, 0.2, 0.5], 640.0),
    ];
    for (size, hardness, opacity, color, y) in strokes {
        {
            let mut state = state.lock();
            (state.tool, state.foreground) = ("brush", color);
            let mut set = state.set_of("brush");
            (set.brush.size, set.brush.hardness, set.opacity) = (size, hardness, opacity);
            state.sets.insert("brush", set);
        }
        let way = |n: usize| {
            let x = 220.0 + n as f32 * 8.0;
            Pos2::new(x, y + BAR + (x / 90.0).sin() * 40.0)
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: none,
        };
        desk.see(vec![egui::Event::PointerMoved(way(0))]);
        let mut go = |event| {
            let output = desk.frame_with(vec![event]);
            desk.camera.skip(output);
        };
        go(button(way(0), true));
        (1..90).for_each(|n| go(egui::Event::PointerMoved(way(n))));
        go(button(way(89), false));
        desk.still();
    }
    both(&mut desk, "brush");
}
