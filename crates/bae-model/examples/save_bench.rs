//! Times `Project::save()` of a generated project (1000 layers) as a `.bae`
//! folder and as a `.baez` with one embedded file, plus the desktop's own
//! in-place `.baez` save (extract the embedded file, `write_baez` with it).
//!
//! `cargo run -p bae-model --example save_bench -- <work dir> [embedded MiB] [runs]`

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bae_model::{AuthorId, BaezAsset, CommandRegistry, Project, Stage};
use serde_json::json;

const LAYERS: usize = 1000;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let work = PathBuf::from(
        args.next()
            .ok_or("usage: save_bench <work dir> [MiB] [runs]")?,
    );
    let mib: usize = args.next().map(|s| s.parse()).transpose()?.unwrap_or(50);
    let runs: usize = args.next().map(|s| s.parse()).transpose()?.unwrap_or(7);
    fs::create_dir_all(&work)?;
    let reg = CommandRegistry::with_builtins();
    let who = AuthorId::new("user:bench")?;

    let t = Instant::now();
    let stage = build(&reg, &who)?;
    println!("built {LAYERS} layers in {:?}", t.elapsed());

    // `.bae` folder.
    let dir = work.join("Bench.bae");
    let _ = fs::remove_dir_all(&dir);
    let mut project = Project::from_stage(stage);
    project.save_as(&dir)?;
    let mut bae = Vec::new();
    for i in 0..runs {
        edit(&reg, &who, &mut project.stage, i)?;
        let t = Instant::now();
        project.save()?;
        bae.push(t.elapsed());
    }
    report(".bae save()", &bae, dir_size(&dir));

    // `.baez` with one embedded file.
    let media = work.join("media.bin");
    write_media(&media, mib << 20)?;
    let baez = work.join("Bench.baez");
    let asset = BaezAsset {
        name: "assets/footage/media.bin".into(),
        source: media.clone(),
    };
    let mut saves = Vec::new();
    let mut desktop = Vec::new();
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

        // The desktop's in-place save: extract, then write with the file
        // (from a package that holds it again).
        project.write_baez(&baez, std::slice::from_ref(&asset))?;
        let staging = work.join("staging.bin");
        let t = Instant::now();
        extract(&baez, "assets/footage/media.bin", &staging)?;
        opened.write_baez(
            &baez,
            &[BaezAsset {
                name: "assets/footage/media.bin".into(),
                source: staging.clone(),
            }],
        )?;
        desktop.push(t.elapsed());
        fs::remove_file(&staging)?;
    }
    report(
        &format!(".baez save() ({mib} MiB embedded; kept after save(): {kept})"),
        &saves,
        save_size,
    );
    let size = fs::metadata(&baez)?.len();
    report(
        ".baez desktop in-place (extract + write_baez)",
        &desktop,
        size,
    );
    Ok(())
}

fn build(reg: &CommandRegistry, who: &AuthorId) -> Result<Stage, Box<dyn std::error::Error>> {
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

fn extract(baez: &Path, name: &str, to: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut zip = zip::ZipArchive::new(fs::File::open(baez)?)?;
    let mut entry = zip.by_name(name)?;
    std::io::copy(&mut entry, &mut fs::File::create(to)?)?;
    Ok(())
}

fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            _ => e.metadata().map(|m| m.len()).unwrap_or(0),
        })
        .sum()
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
