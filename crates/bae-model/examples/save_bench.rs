//! Times saving a generated project (1000 layers): as a `.bae`, as a `.baez`
//! with one embedded file, and what an edit waits for while a save runs on
//! another thread, as in the app.
//!
//! `cargo run -p bae-model --example save_bench -- <work dir> [embedded MiB] [runs] [keyframes per layer] [MiB of text]`

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bae_model::{AuthorId, BaezAsset, CommandRegistry, Project, Stage, WriteJob};
use serde_json::json;

const LAYERS: usize = 1000;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let work = PathBuf::from(
        args.next()
            .ok_or("usage: save_bench <work dir> [MiB] [runs] [keyframes per layer]")?,
    );
    let mib: usize = args.next().map(|s| s.parse()).transpose()?.unwrap_or(50);
    let runs: usize = args.next().map(|s| s.parse()).transpose()?.unwrap_or(7);
    let keys: usize = args.next().map(|s| s.parse()).transpose()?.unwrap_or(20);
    let text: usize = args.next().map(|s| s.parse()).transpose()?.unwrap_or(0);
    fs::create_dir_all(&work)?;
    let reg = CommandRegistry::with_builtins();
    let who = AuthorId::new("user:bench")?;

    let t = Instant::now();
    let stage = build(&reg, &who, keys, text)?;
    println!(
        "built {LAYERS} layers with {keys} keyframes each in {:?}",
        t.elapsed()
    );

    // `.bae`.
    let path = work.join("Bench.bae");
    let _ = fs::remove_file(&path);
    let mut project = Project::from_stage(stage);
    project.save_as(&path)?;
    let mut bae = Vec::new();
    for i in 0..runs {
        edit(&reg, &who, &mut project.stage, i)?;
        let t = Instant::now();
        project.save()?;
        bae.push(t.elapsed());
    }
    let size = fs::metadata(&path)?.len();
    report(".bae save()", &bae, size);

    // On another thread, an edit every 2 ms meanwhile.
    let (mut begin, mut longest, mut whole) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..runs {
        edit(&reg, &who, &mut project.stage, i)?;
        let t = Instant::now();
        let contents = project.contents();
        begin.push(t.elapsed());
        let to = path.clone();
        let save = std::thread::spawn(move || contents.write(&to, WriteJob::default()));
        let mut worst = Duration::ZERO;
        while !save.is_finished() {
            let e = Instant::now();
            edit(&reg, &who, &mut project.stage, i)?;
            worst = worst.max(e.elapsed());
            std::thread::sleep(Duration::from_millis(2));
        }
        project.saved(&save.join().expect("the save did not panic")?);
        whole.push(t.elapsed());
        longest.push(worst);
    }
    report("on another thread: begin", &begin, size);
    report("on another thread: longest edit meanwhile", &longest, size);
    report("on another thread: the save", &whole, size);

    // `.baez` with one embedded file.
    let media = work.join("media.bin");
    write_media(&media, mib << 20)?;
    let baez = work.join("Bench.baez");
    let asset = BaezAsset {
        name: "assets/footage/media.bin".into(),
        source: media.clone(),
    };
    let mut saves = Vec::new();
    let mut kept = true;
    let mut save_size = 0;
    for i in 0..runs {
        // Every run starts from a package that holds the file.
        project.write_baez(&baez, std::slice::from_ref(&asset))?;
        let mut opened = Project::open(&baez)?;
        edit(&reg, &who, &mut opened.stage, i)?;
        let t = Instant::now();
        opened.save()?;
        saves.push(t.elapsed());
        let size = fs::metadata(&baez)?.len();
        kept &= size > (mib as u64) << 20;
        save_size = size;
    }
    report(
        &format!(".baez save() ({mib} MiB embedded; kept after save(): {kept})"),
        &saves,
        save_size,
    );
    Ok(())
}

fn build(
    reg: &CommandRegistry,
    who: &AuthorId,
    keys: usize,
    text: usize,
) -> Result<Stage, Box<dyn std::error::Error>> {
    let mut stage = Stage::new();
    let run = |stage: &mut Stage, id: &str, params: serde_json::Value| {
        reg.execute(stage, who, id, params).map(|_| ())
    };
    run(
        &mut stage,
        "prim.create",
        json!({"path": "/comps", "prim_type": "Folder"}),
    )?;
    run(
        &mut stage,
        "prim.create",
        json!({"path": "/comps/main", "prim_type": "Comp"}),
    )?;
    for i in 0..LAYERS {
        let path = format!("/comps/main/L{i:04}");
        run(
            &mut stage,
            "prim.create",
            json!({"path": path, "prim_type": "Layer"}),
        )?;
        run(
            &mut stage,
            "attr.set",
            json!({"path": path, "attr": "opacity", "value": {"type": "float", "value": 100.0}}),
        )?;
        run(
            &mut stage,
            "attr.set",
            json!({"path": path, "attr": "position", "value": {"type": "vec2", "value": [i as f64, 540.0]}}),
        )?;
        for k in 0..keys {
            let value = (i * 31 + k * 17) as f64 / 7.0;
            run(
                &mut stage,
                "key.set",
                json!({"path": path, "attr": "rotation", "time": k * 23_520_000, "keyframe": {"value": {"type": "float", "value": value}}}),
            )?;
        }
    }
    // A project of hundreds of megabytes (baked data): 1 MiB per layer, hard
    // to compress.
    for i in 0..text {
        let mut x = i as u32 | 0x9e37_0001;
        let noise: String = (0..1 << 20)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                char::from(b'0' + (x % 75) as u8)
            })
            .collect();
        let path = format!("/comps/main/L{:04}", i % LAYERS);
        run(
            &mut stage,
            "attr.set",
            json!({"path": path, "attr": "baked", "value": {"type": "string", "value": noise}}),
        )?;
    }
    for id in ["alice", "bob"] {
        run(&mut stage, "sublayer.create", json!({ "id": id }))?;
    }
    Ok(stage)
}

fn edit(
    reg: &CommandRegistry,
    who: &AuthorId,
    stage: &mut Stage,
    i: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let path = format!("/comps/main/L{:04}", i % LAYERS);
    reg.execute(
        stage,
        who,
        "attr.set",
        json!({"path": path, "attr": "opacity", "value": {"type": "float", "value": (i % 97) as f64 + 0.25}}),
    )?;
    Ok(())
}

fn write_media(path: &Path, len: usize) -> std::io::Result<()> {
    let mut x: u32 = 0x9e37_79b9;
    let bytes: Vec<u8> = (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect();
    fs::write(path, bytes)
}

fn report(what: &str, times: &[Duration], bytes: u64) {
    let mut ms: Vec<f64> = times.iter().map(|d| d.as_secs_f64() * 1e3).collect();
    ms.sort_by(f64::total_cmp);
    println!(
        "{what}: median {:.1} ms (min {:.1}, max {:.1}, n={}), {:.2} MiB on disk",
        ms[ms.len() / 2],
        ms[0],
        ms[ms.len() - 1],
        ms.len(),
        bytes as f64 / (1 << 20) as f64
    );
}
