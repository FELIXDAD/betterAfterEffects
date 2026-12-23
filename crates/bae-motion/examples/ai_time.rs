//! How long each step of a paste from Illustrator takes: `… --example ai_time -- native.bin…`.
//! Without a file: drawings it makes itself. With `MEMORY=1`: how much a large drawing takes in
//! the project and evaluated, and how long a step of a drag in it takes.

use std::fmt::Write as _;
use std::time::Instant;

use bae_interop_ai::{Placing, artwork_layers, read_native};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage};

/// Counts what is allocated.
struct Counting;
static LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// SAFETY: the system's allocator does it all; only sizes are added up.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size(), std::sync::atomic::Ordering::Relaxed);
        // SAFETY: as the caller promises.
        unsafe { std::alloc::System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: std::alloc::Layout) {
        LIVE.fetch_sub(layout.size(), std::sync::atomic::Ordering::Relaxed);
        // SAFETY: as the caller promises.
        unsafe { std::alloc::System.dealloc(at, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Megabytes.
fn live() -> f64 {
    LIVE.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6
}

/// `count` stars of 16 points in a group, or as many squares side by side.
fn drawing(count: usize, group: bool) -> Vec<u8> {
    let mut out = String::from("%!PS-Adobe-3.0\r%%EndSetup\r%AI5_BeginLayer\r(Layer 1) Ln\r");
    out += if group { "u\r" } else { "" };
    for i in 0..count {
        let (x, y) = ((i % 50 * 37) as f64, -((i / 50 * 34) as f64));
        let c = i as f64 / count as f64;
        write!(out, "0 0 0 0 {c} 0.5 0.2 Xa\r").unwrap();
        let n = if group { 16 } else { 4 };
        let point = |k: usize| {
            let r = if k.is_multiple_of(2) { 16.0 } else { 8.0 };
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            (x + r * a.cos(), y + r * a.sin())
        };
        for k in 0..=n {
            let (px, py) = point(k % n);
            let op = if k == 0 { "m" } else { "L" };
            write!(out, "{px:.6} {py:.6} {op}\r").unwrap();
        }
        out += "f\r";
    }
    out += if group { "U\r9 () XW\r" } else { "" };
    out += "LB\r%AI5_EndLayer--\r%%Trailer\r";
    out.into_bytes()
}

/// The first prim with a path at `at` or below it.
fn first_path(stage: &Stage, at: &PrimPath) -> Option<PrimPath> {
    if stage.prim(at)?.value("path").is_some() {
        return Some(at.clone());
    }
    let mut below = stage.children(at).into_iter();
    below.find_map(|at| first_path(stage, &at))
}

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    let mut all: Vec<(String, Vec<u8>)> = files
        .iter()
        .map(|f| (f.clone(), std::fs::read(f).unwrap()))
        .collect();
    if all.is_empty() {
        all = vec![
            ("20 objects".into(), drawing(20, false)),
            ("1000 objects".into(), drawing(1000, false)),
            (
                "a group of 1500 paths, 24000 points".into(),
                drawing(1500, true),
            ),
        ];
    }
    let rounds = std::env::var("ROUNDS").map_or(3, |n| n.parse().unwrap());
    // Into the same comp, which grows.
    let pile = std::env::var_os("PILE").is_some();
    let mut registry = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut registry);
    let author = AuthorId::system();
    let run = |stage: &mut Stage, id: &str, params: serde_json::Value| {
        let command = registry.get(id).unwrap();
        let done = stage.transact(&author, id, |tx| command.run_json(tx, params.clone()));
        done.unwrap().0
    };
    if std::env::var_os("MEMORY").is_some() {
        for count in [1000, 10_000] {
            let mut stage = Stage::new();
            let size = serde_json::json!({"name": "C", "width": 1920, "height": 1080});
            let made = run(&mut stage, "comp.create", size);
            let comp: PrimPath = serde_json::from_value(made["path"].clone()).unwrap();
            let copied = read_native(&drawing(count, true)).unwrap();
            let art = artwork_layers(&copied, [1920.0, 1080.0], &Placing::default()).unwrap();
            drop(copied);
            let layers: Vec<_> = (art.layers.into_iter())
                .map(|tree| bae_motion::CopiedLayer {
                    path: comp.child(&tree.name).unwrap(),
                    tree,
                    parent: None,
                })
                .collect();
            let params = serde_json::json!({"comp": comp, "layers": layers});
            drop(layers);
            let before = live();
            let made = run(&mut stage, "layer.paste_artwork", params.clone());
            let project = live() - before;
            drop(params);
            let layer: PrimPath = serde_json::from_value(made["paths"][0].clone()).unwrap();
            let before = live();
            let mut evaluator = bae_anim::Evaluator::new();
            let zero = bae_model::Time::ZERO;
            let shown = evaluator.evaluate_comp_shared(&stage, &comp, zero).unwrap();
            let evaluated = live() - before;
            drop(shown);
            // The first path of the layer moves, as when it is dragged.
            let path = first_path(&stage, &layer).unwrap();
            let bae_model::Value::Bezier(shape) =
                stage.prim(&path).unwrap().value("path").unwrap().clone()
            else {
                panic!("{path} is no path")
            };
            // (It keeps what changes from the first time it is asked on.)
            let _ = stage.changes_since(stage.revision());
            let mut steps = Vec::new();
            let rounds = std::env::var("STEPS").map_or(30, |n| n.parse().unwrap());
            for i in 0..rounds {
                let mut moved = bae_model::BezierPath::clone(&shape);
                moved.vertices[0][0] += f64::from(i % 30);
                let params = serde_json::json!({
                    "path": path, "attr": "path", "value": bae_model::Value::Bezier(moved.into()),
                });
                let seen = stage.revision();
                let begin = Instant::now();
                run(&mut stage, "attr.set", params);
                let set = begin.elapsed().as_secs_f64() * 1e3;
                for event in stage.changes_since(seen).unwrap() {
                    evaluator.invalidate(event);
                }
                evaluator.evaluate_comp_shared(&stage, &comp, zero).unwrap();
                steps.push((begin.elapsed().as_secs_f64() * 1e3, set));
            }
            steps.sort_by(|a, b| a.0.total_cmp(&b.0));
            println!(
                "{count} stars: project {project:.1} MB, evaluated {evaluated:.1} MB; \
                 a step of a drag {:.1} ms ({:.1} of it the edit), the slowest {:.1} ms",
                steps[rounds as usize / 2].0,
                steps[rounds as usize / 2].1,
                steps[rounds as usize - 1].0
            );
        }
        return;
    }
    for (name, native) in all {
        println!("{name}");
        let new = || {
            let mut stage = Stage::new();
            let size = serde_json::json!({"name": "C", "width": 1920, "height": 1080});
            let made = run(&mut stage, "comp.create", size);
            let comp: PrimPath = serde_json::from_value(made["path"].clone()).unwrap();
            (stage, comp)
        };
        let (mut stage, mut comp) = new();
        for _ in 0..rounds {
            if !pile {
                (stage, comp) = new();
            }
            let mut line = String::new();
            let mut last = Instant::now();
            let mut step = |what: &str| {
                write!(line, "{what} {:.1}  ", last.elapsed().as_secs_f64() * 1e3).unwrap();
                last = Instant::now();
            };
            let copied = read_native(&native).unwrap();
            step("read");
            let art = artwork_layers(&copied, [1920.0, 1080.0], &Placing::default()).unwrap();
            step("layers");
            let layers: Vec<_> = (art.layers.into_iter())
                .map(|tree| bae_motion::CopiedLayer {
                    path: comp.child(&tree.name).unwrap(),
                    tree,
                    parent: None,
                })
                .collect();
            // As the app does it: a part each frame.
            let (mut layers, mut parts) = (layers, Vec::new());
            for l in &mut layers {
                let rest = bae_motion::split_tree(&mut l.tree, 100);
                parts.push(rest);
            }
            step("split");
            let mut longest = 0.0;
            let mut count = 0;
            let mut timed = |id: &str, params: serde_json::Value| {
                let begin = Instant::now();
                let made = run(&mut stage, id, params);
                longest = f64::max(longest, begin.elapsed().as_secs_f64() * 1e3);
                count += 1;
                made
            };
            // About a hundred prims at a time, each lot above the one before.
            let mut above = serde_json::Value::Null;
            let mut pasted = Vec::new();
            for lot in layers.rchunks(100 / layers[0].tree.len().min(100)) {
                let params = serde_json::json!({"comp": comp, "layers": lot, "above": above});
                let made = timed("layer.paste_artwork", params)["paths"].take();
                above = made[0].clone();
                pasted.splice(0..0, made.as_array().unwrap().clone());
            }
            for (path, rest) in pasted.into_iter().zip(parts) {
                let layer: PrimPath = serde_json::from_value(path).unwrap();
                for (at, prims) in rest {
                    let into = at.iter().fold(layer.clone(), |p, n| p.child(n).unwrap());
                    let part = serde_json::json!({"parts": [{"into": into, "prims": prims}]});
                    timed("layer.add_artwork", part);
                }
            }
            step("commands");
            let at = bae_anim::evaluate_comp(&stage, &comp, bae_model::Time::ZERO).unwrap();
            step("evaluate");
            let parts = format!("{count} parts, the longest {longest:.1}");
            println!("  {line} ({} layers; {parts})", at.layers.len());
        }
    }
}
