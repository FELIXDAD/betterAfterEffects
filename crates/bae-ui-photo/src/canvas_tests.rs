//! The canvas without a window: what is on it is looked at.

use std::time::{Duration, Instant};

use bae_app::Resources;
use bae_blocks::{Blocks, OpenBlocks, Record};
use bae_model::tiles::Content;
use bae_model::{AuthorId, BlockName, CommandRegistry, Op, PrimPath, Stage, Tiles, Value};
use bae_photo::query::ColorMode;
use bae_photo::tiles::{self, SIDE};
use bae_ui::testing::{Camera, clashes, ctx_with_fonts};
use bae_ui::{Panel as _, PanelContext, PanelId, PanelRequests, PanelSpawn};
use egui::{Color32, ColorImage, Pos2, Rect, vec2};
use serde_json::{Value as Json, json};

use crate::canvas::Canvas;
use crate::state::SharedPhoto;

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
            _dir: dir,
        }
    }

    fn frame(&mut self) -> egui::FullOutput {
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
            ..Default::default()
        };
        let canvas = &mut self.canvas;
        self.ctx.run_ui(input, |ui| canvas.ui(ui, &mut cx))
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

/// `BAE_PICTURES=<folder>`: a picture of the canvas with five layers, in each language.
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
    state.lock().show(photo);
    state.lock().rulers = true;
    desk.size = vec2(1200.0, 860.0);
    for (lang, name) in [(Lang::Zh, "canvas-zh.png"), (Lang::En, "canvas-en.png")] {
        set_lang(lang);
        // (All tiles have been made when nothing new comes any more.)
        let mut last = desk.until(|_| true);
        let mut same = 0;
        while same < 20 {
            std::thread::sleep(Duration::from_millis(10));
            let now = desk.until(|_| true);
            same = if now == last { same + 1 } else { 0 };
            last = now;
        }
        pictures::write(&folder.join(name), &last).unwrap();
    }
}
