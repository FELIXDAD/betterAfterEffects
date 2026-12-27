//! A layer of a comp that shows a photo document of the same project, or a layer of it: at once
//! what somebody paints there.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_blocks::{Blocks, OpenBlocks};
use bae_gpu::GpuContext;
use bae_interop_photo::render::PhotoProvider;
use bae_media::memory::GivesWay as _;
use bae_model::document::TAKE;
use bae_model::{AuthorId, BlockName, CommandRegistry, Op, PrimPath, PrimType, Stage, Time, Value};
use bae_photo::compose::Plan;
use bae_render::eval::CompEvaluator as _;
use bae_render::testing::{read_pixels, render_source};
use bae_render::{
    AnimEvaluator, CustomContent, GpuImage, IRect, LayerContent, RenderComp, RenderError,
    SourceProvider as _, SourceRequest,
};
use serde_json::{Value as Json, json};

const SHOWS: &str = "/comps/main/layers/photo";

struct Desk {
    stage: Stage,
    commands: CommandRegistry,
    evaluator: AnimEvaluator,
    blocks: Blocks,
    provider: PhotoProvider,
    photo: PrimPath,
    /// The revision up to which the evaluator heard of all changes.
    heard: u64,
    _dir: tempfile::TempDir,
}

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

/// From one point to another, 30 pixels wide.
fn line(to: &PrimPath, from: [f64; 2], end: [f64; 2], color: Json) -> Json {
    json!({"to": to, "brush": {"size": 30, "hardness": 80}, "color": color,
        "points": [from, end]})
}

impl Desk {
    /// A transparent document of that size, and a comp whose layer shows it.
    fn new(size: [u32; 2]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let blocks = Blocks::new(dir.path(), None);
        let open = OpenBlocks::default();
        open.set(Some(blocks.clone()));
        let mut commands = CommandRegistry::with_builtins();
        bae_photo::register_commands(&mut commands, &open).unwrap();
        let mut desk = Desk {
            stage: Stage::new(),
            commands,
            evaluator: AnimEvaluator::new(None),
            blocks,
            provider: PhotoProvider::new(open),
            photo: p("/none"),
            heard: 0,
            _dir: dir,
        };
        let new = json!({"size": size, "background": "transparent"});
        desk.photo = p(desk.run("photo.create", new)["path"].as_str().unwrap());
        let create = |path: &str, prim_type| Op::CreatePrim {
            path: p(path),
            specifier: Default::default(),
            prim_type: Some(prim_type),
            index: None,
        };
        desk.apply(vec![
            create("/comps", PrimType::FOLDER),
            create("/comps/main", PrimType::COMP),
            create("/comps/main/layers", PrimType::FOLDER),
            create(SHOWS, PrimType::LAYER),
        ]);
        desk.set("/comps/main", "width", Value::Int(1920));
        desk.set("/comps/main", "height", Value::Int(1080));
        let long = Value::Time(Time::from_seconds(5.0));
        desk.set("/comps/main", "duration", long);
        desk.set(SHOWS, "kind", Value::Enum("footage".into()));
        desk.set(SHOWS, "source", Value::PrimRef(desk.photo.clone()));
        desk
    }

    #[track_caller]
    fn run(&mut self, id: &str, params: Json) -> Json {
        let done = self.commands.execute(&mut self.stage, &me(), id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn apply(&mut self, ops: Vec<Op>) {
        let all = |tx: &mut bae_model::Transaction<'_>| {
            ops.into_iter().try_for_each(|op| tx.apply(op).map(|_| ()))
        };
        self.stage
            .transact::<_, bae_model::ModelError>(&me(), "edit", all)
            .unwrap();
    }

    fn set(&mut self, path: &str, attr: &str, value: Value) {
        self.apply(vec![Op::SetValue {
            path: p(path),
            attr: attr.into(),
            value: Some(value),
        }]);
    }

    /// A layer on top, filled within a rectangle.
    fn layer(&mut self, color: [f64; 3], from: [f64; 2], to: [f64; 2]) -> PrimPath {
        let made = self.run("photo.create_layer", json!({"within": self.photo}));
        let layer = p(made["path"].as_str().unwrap());
        let part = json!([{"rectangle": [from[0], from[1], to[0], to[1]]}]);
        self.run(
            "photo.fill",
            json!({"to": layer, "color": color, "selection": part}),
        );
        layer
    }

    /// The comp as somebody looks at it who hears of each change.
    fn comp(&mut self) -> RenderComp {
        match self.stage.changes_since(self.heard) {
            Some(events) => events.for_each(|e| self.evaluator.invalidate(e)),
            None => self.evaluator = AnimEvaluator::new(None),
        }
        self.heard = self.stage.revision();
        let comp = p("/comps/main");
        self.evaluator
            .evaluate(&self.stage, &comp, Time::ZERO)
            .unwrap()
    }

    fn content(&mut self) -> CustomContent {
        match &self.comp().layers[0].content {
            LayerContent::Custom(content) => content.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn draw(&mut self, gpu: &Arc<GpuContext>, scale: f64) -> Result<GpuImage, RenderError> {
        self.draw_part(gpu, scale, None)
    }

    fn draw_part(
        &mut self,
        gpu: &Arc<GpuContext>,
        scale: f64,
        roi: Option<IRect>,
    ) -> Result<GpuImage, RenderError> {
        let content = self.content();
        let source = self.provider.source(&content).unwrap();
        let request = SourceRequest {
            roi: roi.unwrap_or(source.bounds()),
            scale,
            time: Time::ZERO,
        };
        render_source(gpu, &*source, &request)
    }

    /// What `plan` has at each pixel of `rect`, `every` pixels a side in one.
    fn wanted(&self, plan: &Plan, rect: IRect, every: i32) -> Vec<[f32; 4]> {
        let mut read = |name: BlockName| self.blocks.read(name).ok();
        let mut tiles = std::collections::HashMap::new();
        let mut at = |x: i32, y: i32| {
            let tile = [x.div_euclid(256), y.div_euclid(256)];
            let floats = tiles.entry(tile).or_insert_with(|| {
                let made = plan.floats_from(tile.map(|v| v * 256), &mut read);
                assert!(made.missing.is_empty());
                made.pixels
            });
            floats[(y.rem_euclid(256) * 256 + x.rem_euclid(256)) as usize]
        };
        let rows = (rect.y0..rect.y1).step_by(every as usize);
        let corners = rows.flat_map(|y| {
            let columns = (rect.x0..rect.x1).step_by(every as usize);
            columns.map(move |x| (x, y))
        });
        let one = |(x0, y0): (i32, i32)| {
            let xs = x0..(x0 + every).min(rect.x1);
            let ys = y0..(y0 + every).min(rect.y1);
            let count = (xs.len() * ys.len()) as f32;
            let mut sum = [0.0; 4];
            for y in ys {
                for pixel in xs.clone().map(|x| at(x, y)) {
                    (0..4).for_each(|c| sum[c] += pixel[c]);
                }
            }
            sum.map(|v: f32| v / count)
        };
        corners.map(one).collect()
    }

    fn whole(&self) -> Plan {
        Plan::of(&self.stage, &self.photo).unwrap()
    }
}

#[track_caller]
fn same(ours: &[[f32; 4]], wanted: &[[f32; 4]]) {
    assert_eq!(ours.len(), wanted.len());
    let off = |(a, b): (&[f32; 4], &[f32; 4])| (0..4).any(|c| (a[c] - b[c]).abs() > 0.001);
    let wrong = ours.iter().zip(wanted).position(off);
    assert_eq!(
        wrong.map(|i| (i, ours[i], wanted[i])),
        None,
        "of {}",
        ours.len()
    );
}

#[test]
fn a_layer_shows_a_document_as_it_is_now() {
    let mut desk = Desk::new([600, 400]);
    let red = desk.layer([1.0, 0.0, 0.0], [100.0, 100.0], [300.0, 200.0]);
    let first = desk.content();
    assert_eq!(first.size, Some([600, 400]));
    // What is changed elsewhere is no matter; what is painted is, and so is taking it back.
    desk.set("/comps/main", "comment", Value::String("x".into()));
    assert_eq!(desk.content().hash, first.hash);
    let blue = json!([0, 0, 1]);
    desk.run("photo.stroke", line(&red, [10.0, 10.0], [90.0, 10.0], blue));
    assert_ne!(desk.content().hash, first.hash);
    desk.stage.undo(&me()).unwrap();
    assert_eq!(desk.content().hash, first.hash);
    // A larger canvas; only a layer; that alone.
    let canvas = json!({"photo": desk.photo, "size": [800, 500], "corner": [0, 0]});
    desk.run("photo.set_canvas", canvas);
    assert_eq!(desk.content().size, Some([800, 500]));
    desk.set(SHOWS, "source", Value::PrimRef(red.clone()));
    let look = desk.content();
    assert_eq!(look.size, Some([800, 500]));
    desk.set(SHOWS, TAKE, Value::Enum("content".into()));
    assert_ne!(desk.content().hash, look.hash);
    // The frame depends on the document.
    let on = desk.comp().dependencies();
    assert!(on.iter().any(|d| d.path == desk.photo), "{on:?}");
    // The layer is deleted: it shows nothing.
    desk.apply(vec![Op::DeletePrim { path: red }]);
    let comp = desk.comp();
    assert!(!matches!(comp.layers[0].content, LayerContent::Custom(_)));
}

/// What the layer shows is what the document shows, before and after a stroke; and a frame that
/// is kept keeps its picture.
#[test]
fn its_pixels_are_those_of_the_document() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut desk = Desk::new([600, 400]);
    desk.layer([1.0, 0.5, 0.0], [20.0, 20.0], [580.0, 300.0]);
    let top = desk.layer([0.2, 0.4, 1.0], [300.0, 100.0], [600.0, 400.0]);
    let looks = json!({"layers": [top], "blend_mode": "multiply", "opacity": 70});
    desk.run("photo.update_layers", looks);
    let all = IRect::from_size(600, 400);
    let first = desk.draw(&gpu, 1.0).unwrap();
    assert_eq!((first.rect, first.pixel_scale), (all, 1.0));
    let before = read_pixels(&gpu, &first).unwrap();
    same(&before, &desk.wanted(&desk.whole(), all, 1));
    // The same picture is not made again.
    let again = desk.draw(&gpu, 0.5).unwrap();
    assert_eq!(again.texture, first.texture);
    let white = json!([1, 1, 1]);
    desk.run(
        "photo.stroke",
        line(&top, [30.0, 60.0], [200.0, 90.0], white),
    );
    let now = desk.draw(&gpu, 1.0).unwrap();
    let after = read_pixels(&gpu, &now).unwrap();
    assert_ne!(after, before);
    same(&after, &desk.wanted(&desk.whole(), all, 1));
    assert_eq!(read_pixels(&gpu, &first).unwrap(), before);
}

/// Where the graphics card is needed for something else and nobody has looked for a while.
#[test]
fn what_rests_is_given_back_and_comes_again() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut desk = Desk::new([300, 200]);
    desk.layer([1.0, 0.5, 0.0], [20.0, 20.0], [280.0, 150.0]);
    let first = desk.draw(&gpu, 1.0).unwrap();
    let before = read_pixels(&gpu, &first).unwrap();
    // (It was looked at just now.)
    desk.provider.give_way();
    assert_eq!(desk.provider.held(), 300 * 200 * 8);
    std::thread::sleep(Duration::from_millis(2100));
    desk.provider.give_way();
    assert_eq!(desk.provider.held(), 0);
    assert_eq!(read_pixels(&gpu, &first).unwrap(), before);
    let again = desk.draw(&gpu, 1.0).unwrap();
    assert_ne!(again.texture, first.texture);
    assert_eq!(read_pixels(&gpu, &again).unwrap(), before);
}

/// A layer by itself: as it is seen, or its pixels alone, also those that are off the canvas.
#[test]
fn a_layer_of_it_is_shown_alone() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut desk = Desk::new([600, 400]);
    desk.layer([0.0, 1.0, 0.0], [0.0, 0.0], [600.0, 400.0]);
    let red = desk.layer([1.0, 0.0, 0.0], [100.0, 100.0], [300.0, 200.0]);
    desk.run("photo.create_mask", json!({"layer": red, "hide": true}));
    let looks = json!({"layers": [red], "blend_mode": "screen", "opacity": 50, "visible": false});
    desk.run("photo.update_layers", looks);
    desk.set(SHOWS, "source", Value::PrimRef(red.clone()));
    let pixel = |image: &GpuImage, at: [i32; 2]| {
        let row = image.texel_size()[0] as i32;
        let i = (at[1] - image.rect.y0) * row + at[0] - image.rect.x0;
        read_pixels(&gpu, image).unwrap()[i as usize]
    };
    // The mask hides it.
    let look = desk.draw(&gpu, 1.0).unwrap();
    assert_eq!(look.rect, IRect::from_size(600, 400));
    assert_eq!(pixel(&look, [150, 150]), [0.0; 4]);
    let mask = red.child("mask").unwrap();
    desk.set(mask.as_str(), "enabled", Value::Bool(false));
    let look = desk.draw(&gpu, 1.0).unwrap();
    assert_eq!(pixel(&look, [150, 150]), [0.5, 0.0, 0.0, 0.5]);
    assert_eq!(pixel(&look, [50, 150]), [0.0; 4]);
    desk.set(SHOWS, TAKE, Value::Enum("content".into()));
    desk.run("photo.move", json!({"layers": [red], "by": [-250, 0]}));
    let content = desk.draw(&gpu, 1.0).unwrap();
    assert!(content.rect.x0 < -100, "{:?}", content.rect);
    assert_eq!(pixel(&content, [-100, 150]), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(pixel(&content, [49, 199]), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(pixel(&content, [51, 150]), [0.0; 4]);
    desk.set(mask.as_str(), "enabled", Value::Bool(true));
    let content = desk.draw(&gpu, 1.0).unwrap();
    assert_eq!(pixel(&content, [-100, 150]), [0.0; 4]);
}

/// Of a large document only what is seen is there, and from afar smaller.
#[test]
fn a_large_document_is_there_in_parts() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let size = [6001, 4999];
    let mut desk = Desk::new(size);
    let layer = desk.layer([1.0, 0.5, 0.0], [20.0, 20.0], [5900.0, 4990.0]);
    let blue = json!([0, 0, 1]);
    let across = line(&layer, [3000.0, 2500.0], [3100.0, 2570.0], blue.clone());
    desk.run("photo.stroke", across);
    let all = IRect::from_size(size[0], size[1]);
    let far = desk.draw(&gpu, 0.25).unwrap();
    assert_eq!((far.rect, far.pixel_scale), (all, 4.0));
    let wanted = desk.wanted(&desk.whole(), all, 4);
    same(&read_pixels(&gpu, &far).unwrap(), &wanted);
    let seen = IRect::new(2900, 2400, 3500, 2900);
    let near = desk.draw_part(&gpu, 1.0, Some(seen)).unwrap();
    assert!(near.rect.contains(&seen) && near.rect.area() < 2_000_000);
    assert_eq!(near.pixel_scale, 1.0);
    let wanted = desk.wanted(&desk.whole(), near.rect, 1);
    same(&read_pixels(&gpu, &near).unwrap(), &wanted);
    // Another part, after a stroke that is in both.
    let on = line(&layer, [3200.0, 2600.0], [3700.0, 2700.0], blue);
    desk.run("photo.stroke", on);
    let moved = desk.draw_part(&gpu, 1.0, Some(seen.offset(700, 100)));
    let moved = moved.unwrap();
    let wanted = desk.wanted(&desk.whole(), moved.rect, 1);
    same(&read_pixels(&gpu, &moved).unwrap(), &wanted);
}

/// The thread of the window does not read the disk: the frame before stays until the pixels are
/// there.
#[test]
fn pixels_on_the_disk_are_waited_for() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut desk = Desk::new([600, 400]);
    desk.layer([1.0, 0.5, 0.0], [20.0, 20.0], [580.0, 300.0]);
    desk.blocks.flush();
    desk.blocks.set_memory(0);
    desk.blocks.set_memory(64 << 20);
    bae_render::set_interactive_thread(true);
    let first = desk.draw(&gpu, 1.0);
    assert!(first.is_err_and(|e| e.is_warming_up()));
    let start = Instant::now();
    let drawn = loop {
        match desk.draw(&gpu, 1.0) {
            Ok(image) => break image,
            Err(e) => assert!(e.is_warming_up(), "{e}"),
        }
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    };
    bae_render::set_interactive_thread(false);
    let wanted = desk.wanted(&desk.whole(), IRect::from_size(600, 400), 1);
    same(&read_pixels(&gpu, &drawn).unwrap(), &wanted);
}

/// `cargo test --release -p bae-interop-photo --test photo_layer -- --ignored --nocapture`
#[test]
#[ignore = "measures"]
fn how_long_a_stroke_takes_to_the_comp() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut desk = Desk::new([3840, 2160]);
    let mut top = desk.photo.clone();
    for i in 0..20 {
        let shade = f64::from(i) / 20.0;
        top = desk.layer([shade, 0.5, 1.0 - shade], [0.0, 0.0], [3840.0, 2160.0]);
        let look = json!({"layers": [top], "opacity": 60});
        desk.run("photo.update_layers", look);
    }
    let begun = Instant::now();
    desk.draw(&gpu, 1.0).unwrap();
    println!("4K, 20 layers, the first time {:.1?}", begun.elapsed());
    let mut all = Vec::new();
    for i in 0..40 {
        let y = 100.0 + 45.0 * f64::from(i);
        let stroke = line(&top, [500.0, y], [900.0, y + 40.0], json!([1, 1, 1]));
        desk.run("photo.stroke", stroke);
        let begun = Instant::now();
        let content = desk.content();
        let said = begun.elapsed();
        desk.provider.source(&content).unwrap();
        desk.draw(&gpu, 1.0).unwrap();
        all.push([said, begun.elapsed()].map(|t| t.as_secs_f64() * 1e3));
    }
    for (k, what) in ["what it shows", "with its pixels"].iter().enumerate() {
        let mut all: Vec<f64> = all.iter().map(|t| t[k]).collect();
        all.sort_by(f64::total_cmp);
        println!("  {what}: {:.1} ms, at most {:.1}", all[20], all[39]);
    }
}
