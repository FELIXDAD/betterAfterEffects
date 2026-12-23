//! How long each step of a paste from Illustrator takes: `… --example ai_time -- native.bin…`.
//! Without a file: drawings it makes itself.

use std::fmt::Write as _;
use std::time::Instant;

use bae_interop_ai::{Placing, artwork_layers, read_native};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage};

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
            let params = serde_json::json!({"comp": comp, "layers": layers});
            step("json");
            run(&mut stage, "layer.paste", params);
            step("command");
            let at = bae_anim::evaluate_comp(&stage, &comp, bae_model::Time::ZERO).unwrap();
            step("evaluate");
            println!("  {line} ({} layers)", at.layers.len());
        }
    }
}
