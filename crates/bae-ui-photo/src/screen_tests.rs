//! What the graphics card shows against what the processor stores.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_blocks::{Blocks, OpenBlocks, Record};
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_gpu::wgpu;
use bae_model::tiles::Content;
use bae_model::{AuthorId, BlockName, CommandRegistry, Op, PrimPath, Stage, Tiles, Value};
use bae_photo::brush::Point;
use bae_photo::commands::{Painter, StrokeParams};
use bae_photo::compose::Plan;
use bae_photo::query::ColorMode;
use bae_photo::tiles::{self, SIDE};
use serde_json::{Value as Json, json};

use crate::screen::{Card, Drew, Seen};

struct Desk {
    stage: Stage,
    commands: CommandRegistry,
    blocks: Blocks,
    photo: PrimPath,
    depth: u8,
    seed: u32,
    _dir: tempfile::TempDir,
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

impl Desk {
    /// 512 × 512, with nothing in it.
    fn new(depth: u8) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let blocks = Blocks::new(dir.path(), None);
        let open = OpenBlocks::default();
        open.set(Some(blocks.clone()));
        let mut commands = CommandRegistry::new();
        bae_photo::register_commands(&mut commands, &open).unwrap();
        let mut desk = Desk {
            stage: Stage::new(),
            commands,
            blocks,
            photo: PrimPath::root(),
            depth,
            seed: 1,
            _dir: dir,
        };
        let new = json!({"size": [512, 512], "background": "transparent", "depth": depth});
        desk.photo = desk.run("photo.create", new);
        desk
    }

    #[track_caller]
    fn run(&mut self, id: &str, params: Json) -> PrimPath {
        let done = self.commands.execute(&mut self.stage, &me(), id, params);
        let done = done.unwrap().output;
        PrimPath::new(done["path"].as_str().unwrap_or("/")).unwrap()
    }

    fn set(&mut self, path: &PrimPath, attr: &str, value: Value) {
        let set = Op::SetValue {
            path: path.clone(),
            attr: attr.into(),
            value: Some(value),
        };
        let edit = |tx: &mut bae_model::Transaction<'_>| tx.apply(set).map(|_| ());
        let done = self
            .stage
            .transact::<_, bae_model::ModelError>(&me(), "set", edit);
        done.unwrap();
    }

    fn random(&mut self) -> u32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed
    }

    /// Colors that change slowly, some of it transparent; of a mask one channel.
    fn pixels(&mut self, channels: usize) -> Value {
        let format = match channels {
            1 => tiles::mask_format(self.depth),
            _ => tiles::format(ColorMode::Rgb, self.depth),
        };
        let mut out = Tiles::new(format);
        for at in [[0, 0], [1, 0], [0, 1]] {
            let ways: Vec<[f32; 3]> = (0..channels)
                .map(|_| [0; 3].map(|_| self.random() as f32 / u32::MAX as f32))
                .collect();
            let side = usize::from(SIDE);
            let one = |i: usize, c: usize| {
                let [x, y] = [i % side, i / side].map(|v| v as f32 / side as f32);
                let [a, b, d] = ways[c];
                (0.5 + 0.7 * (x * 9.0 * a + y * 9.0 * b + d * 6.3).sin()).clamp(0.0, 1.0)
            };
            let all = (0..side * side).flat_map(|i| (0..channels).map(move |c| (i, c)));
            let pixels: Vec<u8> = match self.depth {
                8 => all
                    .map(|(i, c)| (one(i, c) * 255.0).round() as u8)
                    .collect(),
                _ => all
                    .flat_map(|(i, c)| ((one(i, c) * 65535.0).round() as u16).to_le_bytes())
                    .collect(),
            };
            let name = self.blocks.put(Record::new(format, pixels).unwrap());
            out.put([(at, Content::Block(name))]);
        }
        Value::Tiles(out.into())
    }

    fn layer(&mut self, within: &PrimPath, looks: Json) -> PrimPath {
        self.made(json!({"within": within}), looks)
    }

    fn made(&mut self, new: Json, looks: Json) -> PrimPath {
        let layer = self.run("photo.create_layer", new);
        let pixels = self.pixels(4);
        self.set(&layer, "pixels", pixels);
        self.look(&layer, looks);
        layer
    }

    fn look(&mut self, layer: &PrimPath, mut looks: Json) {
        looks["layers"] = json!([layer]);
        self.run("photo.update_layers", looks);
    }

    fn group(&mut self, looks: Json) -> PrimPath {
        let new = json!({"within": self.photo, "kind": "group"});
        let group = self.run("photo.create_layer", new);
        self.look(&group, looks);
        group
    }

    fn plan(&self) -> Arc<Plan> {
        Arc::new(Plan::of(&self.stage, &self.photo).unwrap())
    }
}

const ALL: [[i32; 2]; 4] = [[0, 0], [1, 0], [0, 1], [1, 1]];

fn screen() -> Option<Card> {
    let gpu = bae_gpu::testing::shared_context()?;
    let registry = Arc::new(ViewportTextureRegistry::new());
    Some(Card::new(gpu, registry))
}

/// Draws until all is there.
fn show(screen: &mut Card, blocks: &Blocks, plan: &Arc<Plan>, level: u32) {
    let ctx = egui::Context::default();
    let start = Instant::now();
    let tiles = if level == 0 { &ALL[..] } else { &ALL[..1] };
    let seen = Seen { plan, level, tiles };
    while screen.draw(&ctx, blocks, &seen) != Drew::All || !screen.is_whole() {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The largest difference in levels of 8 bits, and how many of a million values are more than
/// two apart.
fn differ(screen: &Card, plan: &Plan, blocks: &Blocks) -> (u8, usize) {
    let (mut most, mut many, mut count) = (0, 0, 0usize);
    for at in ALL {
        let mut read = |name: BlockName| blocks.read(name).ok();
        let theirs = plan.tile(at, &mut read).rgba;
        let ours = screen.read(at);
        let (ours, theirs) = (ours.as_chunks::<4>().0, theirs.as_chunks::<4>().0);
        for (ours, theirs) in ours.iter().zip(theirs) {
            let a = f32::from(theirs[3]) / 255.0;
            for c in 0..4 {
                // (On the screen colors are times how much there is of them.)
                let by = if c < 3 { a } else { 1.0 };
                let theirs = (f32::from(theirs[c]) * by).round() as u8;
                let off = ours[c].abs_diff(theirs);
                most = most.max(off);
                many += usize::from(off > 2);
                count += 1;
            }
        }
    }
    (most, many * 1_000_000 / count)
}

const MODES: [&str; 26] = [
    "normal",
    "darken",
    "multiply",
    "color_burn",
    "linear_burn",
    "darker_color",
    "lighten",
    "screen",
    "color_dodge",
    "linear_dodge",
    "lighter_color",
    "overlay",
    "soft_light",
    "hard_light",
    "vivid_light",
    "linear_light",
    "pin_light",
    "hard_mix",
    "difference",
    "exclusion",
    "subtract",
    "divide",
    "hue",
    "saturation",
    "color",
    "luminosity",
];

#[test]
fn the_card_blends_as_the_processor() {
    blends(8);
}

#[test]
fn the_card_blends_16_bits_as_the_processor() {
    blends(16);
}

fn blends(depth: u8) {
    let Some(mut screen) = screen() else { return };
    let mut wrong = Vec::new();
    for mode in MODES {
        let mut desk = Desk::new(depth);
        let photo = desk.photo.clone();
        desk.layer(&photo, json!({}));
        let looks = json!({"blend_mode": mode, "opacity": 80, "fill_opacity": 60});
        desk.layer(&photo, looks);
        desk.layer(&photo, json!({"blend_mode": mode}));
        let plan = desk.plan();
        show(&mut screen, &desk.blocks, &plan, 0);
        let (most, many) = differ(&screen, &plan, &desk.blocks);
        println!("{depth} {mode}: {most}, {many} of a million more than 2");
        // (Where a color is one or the other a hair decides.)
        let jumps = [
            "hard_mix",
            "darker_color",
            "lighter_color",
            "color_burn",
            "color_dodge",
            "vivid_light",
            "divide",
        ];
        if most > 2 && !(jumps.contains(&mode) && many < 5000) {
            wrong.push((depth, mode, most, many));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn groups_masks_and_what_is_clipped_are_the_same() {
    let Some(mut screen) = screen() else { return };
    let mut desk = Desk::new(8);
    let photo = desk.photo.clone();
    desk.layer(&photo, json!({"opacity": 90}));
    // A group by itself, with a mask that counts half.
    let group = desk.group(json!({"blend_mode": "screen", "opacity": 70}));
    let inner = desk.layer(&group, json!({"blend_mode": "multiply"}));
    desk.layer(&group, json!({"opacity": 60}));
    // One that lets what is in it through, but not all.
    let through = desk.group(json!({"blend_mode": "pass_through", "opacity": 50}));
    desk.layer(&through, json!({"blend_mode": "overlay"}));
    let base = desk.layer(&photo, json!({"opacity": 80}));
    let hue = json!({"blend_mode": "hue", "opacity": 75});
    desk.made(json!({"within": photo, "clipped": true}), hue);
    for layer in [&group, &inner, &base] {
        let mask = desk.run("photo.create_mask", json!({"layer": layer}));
        let pixels = desk.pixels(1);
        desk.set(&mask, "pixels", pixels);
        desk.set(&mask, "density", Value::Float(0.6));
    }
    desk.set(&inner, "position", Value::Vec2([37.0, -90.0]));
    let plan = desk.plan();
    show(&mut screen, &desk.blocks, &plan, 0);
    let (most, many) = differ(&screen, &plan, &desk.blocks);
    assert!(most <= 2, "{most}, {many} of a million");
}

/// The ink on the card, while it is painted, once the layer has it, and after that.
#[test]
fn a_stroke_is_the_same_on_the_way_and_when_it_is_stored() {
    let Some(mut screen) = screen() else { return };
    for (erase, mode, hardness) in [
        (false, "normal", 0),
        (false, "multiply", 100),
        (true, "normal", 50),
    ] {
        let mut desk = Desk::new(8);
        let photo = desk.photo.clone();
        desk.layer(&photo, json!({}));
        let layer = desk.layer(&photo, json!({"blend_mode": "soft_light", "opacity": 85}));
        desk.set(&layer, "position", Value::Vec2([20.0, 30.0]));
        let plan = desk.plan();
        show(&mut screen, &desk.blocks, &plan, 0);
        let params = json!({"to": layer, "points": [], "color": [0.9, 0.3, 0.1], "opacity": 70,
            "blend_mode": mode, "erase": erase,
            "brush": {"size": 90, "hardness": hardness, "roundness": 60, "angle": 30, "flow": 40}});
        let params: StrokeParams = serde_json::from_value(params).unwrap();
        let mut painter = Painter::begin(&desk.stage, desk.blocks.clone(), &params).unwrap();
        let mut way = screen.begin(&painter);
        for n in 0..60 {
            let x = f64::from(n) * 9.0;
            let at = [x - 20.0, 200.0 + (x / 60.0).sin() * 150.0];
            let point = Point { at, pressure: 1.0 };
            painter.go(&[point]).unwrap();
            screen.print(way.go(point));
            if n % 7 == 0 {
                show(&mut screen, &desk.blocks, &plan, 0);
            }
        }
        show(&mut screen, &desk.blocks, &plan, 0);
        let after = Arc::new(painter.tiles());
        painter.end();
        let mut with = (*plan).clone();
        with.put(&layer, after.clone());
        let (most, many) = differ(&screen, &with, &desk.blocks);
        println!("{mode} {hardness}: {most}, {many} of a million");
        assert!(
            most <= 2 || many < 200,
            "{mode} {hardness}: {most}, {many} of a million"
        );
        screen.stored(&layer, after.clone());
        show(&mut screen, &desk.blocks, &plan, 0);
        desk.set(&layer, "pixels", Value::Tiles(after));
        screen.landed(&layer);
        let plan = desk.plan();
        for _ in 0..3 {
            show(&mut screen, &desk.blocks, &plan, 0);
        }
        assert_eq!(screen.open_strokes(), 0);
        let (most, _) = differ(&screen, &plan, &desk.blocks);
        assert!(most <= 2, "{most}");
    }
}

/// `cargo test -p bae-ui-photo --lib how_long -- --ignored --nocapture`: 4K at its own size, 20
/// layers as large as the canvas, each of its own tiles. From the first line of a frame's code
/// until the card is done.
#[test]
#[ignore = "a measurement"]
fn how_long() {
    use rayon::prelude::*;
    let Some(mut screen) = screen() else { return };
    let gpu = bae_gpu::testing::shared_context().unwrap();
    let mut desk = Desk::new(8);
    desk.blocks.set_memory(2 << 30);
    let size = json!({"size": [3840, 2160], "background": "transparent"});
    desk.photo = desk.run("photo.create", size);
    let photo = desk.photo.clone();
    let all: Vec<[i32; 2]> = (0..9).flat_map(|y| (0..15).map(move |x| [x, y])).collect();
    let mut layers = Vec::new();
    for n in 0..20u32 {
        let layer = desk.run("photo.create_layer", json!({"within": photo}));
        let format = tiles::format(ColorMode::Rgb, 8);
        let one = |at: &[i32; 2]| {
            let from = n * 7919 + at[0] as u32 * 131 + at[1] as u32 * 1777;
            let word = |i: u32| (i / 256 * 3 + i % 256 * 5 + from).wrapping_mul(0x0101_0305);
            let pixels: Vec<u32> = (0..65536).map(|i| word(i) | 0x8000_0000).collect();
            let record = Record::new(format, bytemuck::cast_slice(&pixels).to_vec());
            (*at, Content::Block(desk.blocks.put(record.unwrap())))
        };
        let mut pixels = Tiles::new(format);
        pixels.put(all.par_iter().map(one).collect::<Vec<_>>());
        desk.set(&layer, "pixels", Value::Tiles(pixels.into()));
        layers.push(layer);
    }
    let ctx = egui::Context::default();
    let frame = |screen: &mut Card, desk: &Desk, plan: &Arc<Plan>| {
        let start = Instant::now();
        let seen = Seen {
            plan,
            level: 0,
            tiles: &all,
        };
        let drew = screen.draw(&ctx, &desk.blocks, &seen);
        let ours = start.elapsed().as_secs_f64() * 1e3;
        let done = gpu.device().poll(wgpu::PollType::wait_indefinitely());
        done.unwrap();
        assert!(drew != Drew::TooMuch);
        [ours, start.elapsed().as_secs_f64() * 1e3]
    };
    let plan = desk.plan();
    let start = Instant::now();
    loop {
        frame(&mut screen, &desk, &plan);
        if screen.is_whole() {
            break;
        }
    }
    println!(
        "all tiles read and sent: {:.0} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    let told = |what: &str, mut times: Vec<[f64; 2]>| {
        times.sort_by(|a, b| a[1].total_cmp(&b[1]));
        let (half, last) = (times[times.len() / 2], times[times.len() - 1]);
        println!(
            "{what}: {:.1} ms (slowest {:.1}), {:.1} of it ours",
            half[1], last[1], half[0]
        );
    };
    for mode in ["normal", "multiply", "color"] {
        for layer in &layers[1..] {
            desk.look(layer, json!({"blend_mode": mode}));
        }
        frame(&mut screen, &desk, &desk.plan());
        let mut times = Vec::new();
        for n in 0..60 {
            desk.look(&layers[3], json!({"opacity": 20 + n}));
            let plan = desk.plan();
            times.push(frame(&mut screen, &desk, &plan));
        }
        told(&format!("{mode}, a layer's opacity, all 135 tiles"), times);
        for size in [100, 2000] {
            let params = json!({"to": layers[10], "points": [], "color": [0.8, 0.1, 0.1],
                "opacity": 90, "brush": {"size": size, "hardness": 0, "spacing": 5}});
            let params: StrokeParams = serde_json::from_value(params).unwrap();
            let painter = Painter::begin(&desk.stage, desk.blocks.clone(), &params).unwrap();
            let plan = desk.plan();
            frame(&mut screen, &desk, &plan);
            let mut way = screen.begin(&painter);
            let mut times = Vec::new();
            for n in 0..90 {
                let x = f64::from(n) * 30.0;
                let at = [500.0 + x, 1080.0 + (x / 200.0).sin() * 300.0];
                screen.print(way.go(Point { at, pressure: 1.0 }));
                times.push(frame(&mut screen, &desk, &plan));
            }
            told(&format!("{mode}, brush {size}"), times);
            screen.forget();
            frame(&mut screen, &desk, &plan);
        }
    }
}
