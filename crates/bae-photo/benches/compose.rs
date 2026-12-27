//! How long it takes to put a document together: 4K, 20 layers, each a photograph as large as
//! the canvas, and a small one on top whose opacity is dragged.

mod paint;

use std::sync::Arc;
use std::time::Instant;

use bae_blocks::{Blocks, OpenBlocks, Record};
use bae_model::tiles::Content;
use bae_model::{AuthorId, BlockName, CommandRegistry, Op, PrimPath, Stage, Tiles, Value};
use bae_photo::brush::Point;
use bae_photo::commands::{Painter, StrokeParams};
use bae_photo::compose::Plan;
use bae_photo::query::ColorMode;
use bae_photo::tiles::{self, SIDE};
use rayon::prelude::*;
use serde_json::{Value as Json, json};

fn tiled(blocks: &Blocks, picture: &[u8], size: [u32; 2], change: u8) -> Tiles {
    let side = usize::from(SIDE);
    let format = tiles::format(ColorMode::Rgb, 8);
    let [across, down] = size.map(|v| (v as usize).div_ceil(side));
    let all: Vec<[usize; 2]> = (0..down)
        .flat_map(|y| (0..across).map(move |x| [x, y]))
        .collect();
    let make = |[x, y]: &[usize; 2]| {
        let mut pixels = vec![0; side * side * 4];
        for row in 0..side.min(size[1] as usize - y * side) {
            let from = ((y * side + row) * paint::VIEW[0] as usize + x * side) * 4;
            let count = side.min(size[0] as usize - x * side) * 4;
            let to = &mut pixels[row * side * 4..][..count];
            to.copy_from_slice(&picture[from..][..count]);
            (to.iter_mut().enumerate())
                .filter(|(i, _)| i % 4 < 3)
                .for_each(|(_, v)| *v = v.wrapping_add(change));
        }
        let name = blocks.put(Record::new(format, pixels).unwrap());
        ([*x as i32, *y as i32], Content::Block(name))
    };
    let mut out = Tiles::new(format);
    out.put(all.par_iter().map(make).collect::<Vec<_>>());
    out
}

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(dir.path(), None);
    let open = OpenBlocks::default();
    open.set(Some(blocks.clone()));
    let mut commands = CommandRegistry::new();
    bae_photo::register_commands(&mut commands, &open).unwrap();
    let me = AuthorId::new("user:me").unwrap();
    let mut stage = Stage::new();
    let run = |stage: &mut Stage, id: &str, params: Json| {
        commands.execute(stage, &me, id, params).unwrap().output
    };
    let path = |v: &Json| PrimPath::new(v["path"].as_str().unwrap()).unwrap();
    let photo = path(&run(
        &mut stage,
        "photo.create",
        json!({"size": paint::VIEW}),
    ));
    let picture = paint::photograph();
    let mut small = photo.clone();
    for n in 0..21u8 {
        let layer = path(&run(
            &mut stage,
            "photo.create_layer",
            json!({"within": photo}),
        ));
        let size = if n == 20 { [400, 400] } else { paint::VIEW };
        let set = Op::SetValue {
            path: layer.clone(),
            attr: "pixels".into(),
            value: Some(Value::Tiles(tiled(&blocks, &picture, size, n * 9).into())),
        };
        let edit = |tx: &mut bae_model::Transaction<'_>| tx.apply(set).map(|_| ());
        let done = stage.transact::<_, bae_model::ModelError>(&me, "set", edit);
        done.unwrap();
        small = layer;
    }
    let at = [600.0, 600.0];
    let set = Op::SetValue {
        path: small.clone(),
        attr: "position".into(),
        value: Some(Value::Vec2(at)),
    };
    let edit = |tx: &mut bae_model::Transaction<'_>| tx.apply(set).map(|_| ());
    stage
        .transact::<_, bae_model::ModelError>(&me, "set", edit)
        .unwrap();
    let side = u32::from(SIDE);
    let [across, down] = paint::VIEW.map(|v| v.div_ceil(side) as i32);
    let all: Vec<[i32; 2]> = (0..down)
        .flat_map(|y| (0..across).map(move |x| [x, y]))
        .collect();
    let make = |plan: &Plan, tiles: &[[i32; 2]]| {
        let one = |at: &[i32; 2]| {
            let mut read = |name: BlockName| -> Option<Arc<Record>> { blocks.read(name).ok() };
            plan.tile(*at, &mut read).rgba.len()
        };
        assert!(tiles.par_iter().map(one).sum::<usize>() > 0 || tiles.is_empty());
    };
    // (The store writes what it was given in the background: not while the clock runs.)
    blocks.flush();
    // (What stays in memory: the store's own half a gigabyte, less than these layers are, and what
    // the program gives it on a computer with sixteen.)
    for (memory, mode) in [(512, "normal"), (2048, "normal"), (2048, "multiply")] {
        blocks.set_memory(memory << 20);
        for layer in bae_photo::query::layers(&stage, &photo) {
            if !layer.background && layer.path != small {
                let set = json!({"layers": [layer.path], "blend_mode": mode, "opacity": 90});
                run(&mut stage, "photo.update_layers", set);
            }
        }
        let (mut whole, mut drag) = (Vec::new(), Vec::new());
        for _ in 0..20 {
            let start = Instant::now();
            let plan = Plan::of(&stage, &photo).unwrap();
            make(&plan, &all);
            whole.push(start.elapsed().as_secs_f64() * 1e3);
        }
        let mut stamps: Vec<_> = {
            let plan = Plan::of(&stage, &photo).unwrap();
            all.iter().map(|at| plan.stamp(*at)).collect()
        };
        let mut count = 0;
        for n in 0..100 {
            let set = json!({"layers": [small], "opacity": 10 + n % 80});
            run(&mut stage, "photo.update_layers", set);
            let start = Instant::now();
            let plan = Plan::of(&stage, &photo).unwrap();
            let now: Vec<_> = all.iter().map(|at| plan.stamp(*at)).collect();
            let changed = all.iter().zip(now.iter().zip(&stamps));
            let changed: Vec<[i32; 2]> = changed
                .filter(|(_, (now, was))| now != was)
                .map(|(at, _)| *at)
                .collect();
            make(&plan, &changed);
            drag.push(start.elapsed().as_secs_f64() * 1e3);
            (stamps, count) = (now, changed.len());
        }
        println!(
            "{memory} MB, 20 layers {mode}: all {} tiles {:.1} ms (slowest {:.1}); the small layer's opacity, {count} tiles {:.1} ms (slowest {:.1})",
            all.len(),
            paint::at(&mut whole, 0.5),
            paint::at(&mut whole, 1.0),
            paint::at(&mut drag, 0.5),
            paint::at(&mut drag, 1.0),
        );
        strokes(&stage, &blocks, &photo, memory, mode);
    }
}

/// A soft brush on the tenth layer, back and forth: from where the pen is until the tiles it
/// changed are put together, sample by sample.
fn strokes(stage: &Stage, blocks: &Blocks, photo: &PrimPath, memory: u64, mode: &str) {
    let layers = bae_photo::query::layers(stage, photo);
    let to = &layers[10].path;
    for size in [20.0, 100.0, 500.0, 2000.0] {
        let params = json!({"to": to, "points": [], "color": [0.8, 0.1, 0.1], "opacity": 90,
            "brush": {"size": size, "hardness": 0}});
        let params: StrokeParams = serde_json::from_value(params).unwrap();
        let mut painter = Painter::begin(stage, blocks.clone(), &params).unwrap();
        let base = Plan::of(stage, photo).unwrap();
        let (mut times, mut most) = (Vec::new(), 0);
        for n in 0..120 {
            // (2400 pixels a second at 120 samples.)
            let across = f64::from(n * 20);
            let at = [700.0 + across, 1080.0 + (across / 200.0).sin() * 300.0];
            let start = Instant::now();
            let changed = painter.go(&[Point { at, pressure: 1.0 }]).unwrap();
            let records = painter.records();
            let mut plan = base.clone();
            plan.put(to, Arc::new(painter.tiles()));
            let one = |[x, y]: &[i32; 2]| {
                let side = i32::from(SIDE);
                let mut read = |name: BlockName| {
                    let own = records.get(&name).cloned();
                    own.or_else(|| blocks.read(name).ok())
                };
                let at = [x.div_euclid(side), y.div_euclid(side)];
                plan.tile(at, &mut read).rgba.len()
            };
            let made = changed.par_iter().map(one).sum::<usize>();
            // (A large brush leaves a print only now and then.)
            if made > 0 {
                times.push(start.elapsed().as_secs_f64() * 1e3);
                most = most.max(changed.len());
            }
        }
        let count = times.len();
        println!(
            "{memory} MB, 20 layers {mode}, brush {size}, {count} of 120 samples, {most} tiles: {:.1} ms (slowest {:.1})",
            paint::at(&mut times, 0.5),
            paint::at(&mut times, 1.0),
        );
    }
}
