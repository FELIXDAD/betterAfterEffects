//! Saves of a large `.baez` on a real disk or share (`src/project/tail.rs`),
//! from one computer or several at once. In a folder made for it:
//!
//! ```text
//! cargo run --release -p bae-model --example save_at_end -- make  Test.baez 3      3 GB of footage
//! cargo run --release -p bae-model --example save_at_end -- save  Test.baez mac 20 20 saves, on each computer with its own name
//! cargo run --release -p bae-model --example save_at_end -- cut   Test.baez mac    ends in the middle of a save, like a power cut
//! cargo run --release -p bae-model --example save_at_end -- check Test.baez        reads all of it
//! ```
//!
//! `save` prints how long each save took and how large the file is; `check`
//! how many of the saves of each name are in it, and whether the last save was
//! interrupted.
//!
//! All of it on two computers that see the same share, with one command on
//! each (`both.rs`), started in either order:
//!
//! ```text
//! cargo run --release -p bae-model --example save_at_end -- both <folder on the share> mac <bae>
//! cargo run --release -p bae-model --example save_at_end -- both <folder on the share> win <bae.exe>
//! ```

mod both;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use bae_model::project::{SavingLock, project_zip};
use bae_model::{AuthorId, BaezAsset, Op, PrimPath, PrimType, Project, Specifier, WriteJob};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["make", file, gigabytes] => {
            println!("{}", make(Path::new(file), gigabytes.parse()?)?);
            Ok(())
        }
        ["save", file, who, times] => save(Path::new(file), who, times.parse()?),
        ["cut", file, who] => cut(Path::new(file), who),
        ["check", file] => check(Path::new(file)),
        ["both", share, who] => both::run(Path::new(share), who, None),
        ["both", share, who, bae] => both::run(Path::new(share), who, Some(Path::new(bae))),
        _ => Err(
            "make <file> <GB> | save <file> <name> <times> | cut <file> <name> \
                  | check <file> | both <folder> mac|win [<bae>]"
                .into(),
        ),
    }
}

/// A file of bytes that do not compress, on this computer.
fn footage(name: &str, bytes: u64, seed: u64) -> Result<BaezAsset> {
    let source = std::env::temp_dir().join(format!("bae-{}-{name}", std::process::id()));
    let mut file = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&source)?);
    let mut x = 0x9E37_79B9_7F4A_7C15_u64 ^ seed;
    for _ in 0..bytes / 8 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        file.write_all(&x.to_le_bytes())?;
    }
    file.flush()?;
    Ok(BaezAsset {
        name: format!("assets/{name}"),
        source,
    })
}

fn mark(project: &mut Project, name: &str) -> Result {
    let path = PrimPath::new(&format!("/{name}"))?;
    let author = AuthorId::new("user:test")?;
    project.stage.transact(&author, "test", |tx| {
        tx.apply(Op::CreatePrim {
            path,
            specifier: Specifier::Def,
            prim_type: Some(PrimType::COMP),
            index: None,
        })
    })?;
    Ok(())
}

fn megabytes(path: &Path) -> f64 {
    std::fs::metadata(path).map_or(0.0, |m| m.len() as f64 / 1e6)
}

fn make(path: &Path, gigabytes: u64) -> Result<String> {
    let plate = footage("plate.bin", gigabytes * 1_000_000_000, 1)?;
    let source = plate.source.clone();
    let started = Instant::now();
    let mut project = Project::new();
    mark(&mut project, "made")?;
    let done = project.write_baez(path, &[plate]);
    std::fs::remove_file(source)?;
    done?;
    let seconds = started.elapsed().as_secs_f64();
    Ok(format!("{:.0} MB in {seconds:.1} s", megabytes(path)))
}

fn save(path: &Path, who: &str, times: usize) -> Result {
    let mut project = Project::open(path)?;
    if project.had_unfinished_save() {
        println!("the last save was interrupted: this is the one before");
    }
    let before = marks(&project, who);
    let mut slowest = Duration::ZERO;
    for i in before..before + times {
        mark(&mut project, &format!("{who}_{i}"))?;
        let started = Instant::now();
        project.save()?;
        let took = started.elapsed();
        slowest = slowest.max(took);
        let seconds = took.as_secs_f64();
        println!("{who} {i}: {seconds:.2} s, {:.1} MB", megabytes(path));
    }
    println!("slowest: {:.2} s", slowest.as_secs_f64());
    Ok(())
}

/// What [`cut`] ends with.
const CUT: i32 = 9;

/// Ends this process once a part of 500 MB more is in the file.
fn cut(path: &Path, who: &str) -> Result {
    let mut project = Project::open(path)?;
    mark(&mut project, &format!("cut_{who}"))?;
    let more = footage("more.bin", 500_000_000, 2)?;
    let (watched, source) = (path.to_owned(), more.source.clone());
    let start = megabytes(path);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(5));
            if megabytes(&watched) > start + 100.0 {
                println!("ended at {:.1} MB", megabytes(&watched));
                let _ = std::fs::remove_file(source);
                std::process::exit(CUT);
            }
        }
    });
    let contents = project.contents().embed(vec![more]);
    contents.write(path, WriteJob::default())?;
    Err("it was saved before it could be interrupted".into())
}

fn marks(project: &Project, who: &str) -> usize {
    let is_theirs = |path: &PrimPath| {
        let name = path.as_str().trim_start_matches('/');
        name.strip_prefix(who)
            .is_some_and(|rest| rest.starts_with('_'))
    };
    project
        .stage
        .traverse()
        .iter()
        .filter(|p| is_theirs(p))
        .count()
}

/// How many saves of each name are in it.
fn counts(project: &Project) -> BTreeMap<String, usize> {
    let mut count = BTreeMap::new();
    for path in project.stage.traverse() {
        let name = path.as_str().trim_start_matches('/');
        let who = name.rsplit_once('_').map_or(name, |(who, _)| who);
        *count.entry(who.to_owned()).or_default() += 1;
    }
    count
}

/// Reads each entry to its end (its checksum is right then): their sizes.
fn read_all(path: &Path) -> Result<Vec<(String, u64)>> {
    let file = std::fs::File::open(path)?;
    let mut zip = project_zip(&file, path)?;
    let mut buffer = vec![0; 1 << 20];
    let mut entries = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let mut size = 0;
        loop {
            match entry.read(&mut buffer)? {
                0 => break,
                n => size += n as u64,
            }
        }
        entries.push((entry.name()?.into_owned(), size));
    }
    Ok(entries)
}

fn check(path: &Path) -> Result {
    let project = Project::open(path)?;
    println!("saves in it: {:?}", counts(&project));
    println!("last save interrupted: {}", project.had_unfinished_save());
    println!("somebody is saving: {}", SavingLock::is_held(path));
    let started = Instant::now();
    for (name, size) in read_all(path)? {
        println!("  {name} {size}");
    }
    let seconds = started.elapsed().as_secs_f64();
    println!("all of {:.1} MB is right ({seconds:.1} s)", megabytes(path));
    Ok(())
}
