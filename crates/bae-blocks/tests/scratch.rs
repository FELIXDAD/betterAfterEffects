//! What the blocks of an open project take on this computer, and that nothing goes that somebody
//! still needs.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bae_blocks::{Blocks, Record};
use bae_model::{BlockName, Project, TileFormat, WriteJob};

/// 16 KB that do not pack.
fn record(n: u32) -> Record {
    let mut x = n.wrapping_mul(2_654_435_761) | 1;
    let format = TileFormat {
        side: 64,
        channels: 4,
        bytes: 1,
    };
    let next = |_| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    };
    Record::new(format, (0..64 * 64 * 4).map(next).collect()).unwrap()
}

fn put(blocks: &Blocks, range: std::ops::Range<u32>) -> Vec<BlockName> {
    range.map(|n| blocks.put(record(n))).collect()
}

fn size(folder: &Path) -> u64 {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.map(|e| match e.path().is_dir() {
        true => size(&e.path()),
        // (Of the file: what Windows has in the folder's list can be older.)
        false => std::fs::metadata(e.path()).map_or(0, |m| m.len()),
    })
    .sum()
}

fn save(project: &mut Project, blocks: &Blocks, needed: &[BlockName], file: &Path) {
    let save = blocks.for_save(needed.iter().copied(), true).unwrap();
    assert_eq!(save.missing, []);
    let contents = project.contents().also(save.embed, save.forget);
    let saved = contents.write(file, WriteJob::default()).unwrap();
    project.saved(&saved);
    blocks.saved(Some(file));
}

#[test]
fn a_day_of_painting_does_not_fill_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let file = dir.path().join("a.bae");
    let blocks = Blocks::new(&cache, None);
    let mut project = Project::new();
    // A picture of 40 blocks is painted over again and again; the history goes back three times.
    let mut history: Vec<Vec<BlockName>> = Vec::new();
    let mut largest = 0;
    for round in 0..30 {
        let now = put(&blocks, round * 40..round * 40 + 40);
        blocks.said(now.iter().copied());
        history.push(now);
        let recent = &history[history.len().saturating_sub(4)..];
        if round % 3 == 2 {
            save(&mut project, &blocks, recent.last().unwrap(), &file);
            blocks.flush();
            blocks.clear(recent.iter().flatten().copied()).unwrap();
        }
        largest = largest.max(size(&cache));
        // An undo finds all of it, also what is not in memory.
        blocks.set_memory(1);
        for name in recent.iter().flatten() {
            blocks.read(*name).unwrap();
        }
        blocks.set_memory(1 << 30);
    }
    // 30 × 40 blocks would be 19 MB. Of what is kept 4 × 40, and what came since.
    assert!(largest < 9 << 20, "{largest}");
    // What was painted and not said (a stroke that is not over) stays.
    let new = put(&blocks, 90_000..90_040);
    blocks.flush();
    for _ in 0..2 {
        save(&mut project, &blocks, history.last().unwrap(), &file);
        blocks.clear([]).unwrap();
        put(&blocks, 91_000..91_001);
        blocks.flush();
    }
    blocks.set_memory(1);
    for name in new {
        blocks.read(name).unwrap();
    }
    blocks.close(false);
    assert_eq!(size(&cache), 0);
}

/// One of those that are to stay cannot be read just now: nothing goes.
#[test]
fn what_cannot_be_read_does_not_take_the_rest_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let blocks = Blocks::new(&cache, None);
    let names = put(&blocks, 0..60);
    blocks.said(names.iter().copied());
    blocks.flush();
    // (What comes now goes into another file.)
    blocks.clear(names.iter().copied()).unwrap();
    put(&blocks, 60..61);
    blocks.flush();
    blocks.set_memory(1);
    let files = |folder: &Path| {
        let mut all = Vec::new();
        let mut look = vec![folder.to_path_buf()];
        while let Some(folder) = look.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => look.push(path),
                    false => all.push(path),
                }
            }
        }
        all.sort();
        all
    };
    let find = |bytes: &[u8]| {
        let own = record(5).pack();
        bytes.windows(own.len()).position(|w| w == own)
    };
    let before = files(&cache);
    let holds = |path: &&PathBuf| find(&std::fs::read(path).unwrap()).is_some();
    let old = before.iter().find(holds).unwrap();
    let mut bytes = std::fs::read(old).unwrap();
    let at = find(&bytes).unwrap();
    bytes[at + 100..at + 200].fill(0);
    std::fs::write(old, &bytes).unwrap();
    // 40 of the 60 are not needed any more, the damaged one is.
    assert_eq!(blocks.clear(names[..20].iter().copied()).unwrap(), 0);
    assert_eq!(files(&cache), before);
    for (i, name) in names.iter().enumerate() {
        assert_eq!(blocks.read(*name).is_ok(), i != 5, "{i}");
    }
}

/// Somebody paints what was there before while it goes.
#[test]
fn what_is_painted_again_while_it_goes_stays() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(&dir.path().join("cache"), None);
    blocks.set_memory(1);
    let names = put(&blocks, 0..60);
    blocks.said(names.iter().copied());
    blocks.flush();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..40 {
                blocks.clear([]).unwrap();
                // (So that there is a file that is not written into any more.)
                blocks.said(names.iter().copied());
            }
            done.store(true, Ordering::Relaxed);
        });
        let mut round = 0;
        while !done.load(Ordering::Relaxed) {
            let n = round % 60;
            let name = blocks.put(record(n));
            blocks.flush();
            // Nobody said it since: it is not to go.
            if round % 7 == 0 {
                assert!(blocks.read(name).is_ok(), "{round}");
            }
            round += 1;
        }
    });
}

/// Nothing can be written: painting is told to stop before the memory is full, and goes on when
/// there is room again.
#[test]
fn whoever_paints_is_told_when_there_is_no_room() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    std::fs::write(&cache, "").unwrap();
    let blocks = Blocks::new(&cache, None);
    blocks.set_memory(50 * 16384);
    assert_eq!(blocks.room(), Ok(()));
    let names = put(&blocks, 0..40);
    let start = Instant::now();
    while blocks.trouble().is_none() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(blocks.room(), Ok(()));
    let more = put(&blocks, 40..60);
    assert_eq!(blocks.room(), Err(blocks.trouble().unwrap()));
    std::fs::remove_file(&cache).unwrap();
    while blocks.room().is_err() || blocks.trouble().is_some() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    blocks.flush();
    blocks.set_memory(1);
    for name in names.iter().chain(&more) {
        blocks.read(*name).unwrap();
    }
}

/// An auto-saved copy has what the project's file does not have, and finds the rest there.
#[test]
fn a_copy_is_small_and_finds_the_rest_in_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(&dir.path().join("cache"), None);
    let mut project = Project::new();
    let (file, copy) = (dir.path().join("a.bae"), dir.path().join("copy.bae"));
    let mut names = put(&blocks, 0..60);
    save(&mut project, &blocks, &names, &file);
    names.extend(put(&blocks, 60..65));
    let auto = blocks.for_autosave(names.iter().copied()).unwrap();
    let made: Vec<_> = auto.embed.iter().map(|e| e.source.clone()).collect();
    let contents = project.contents().with_files_of(None);
    let contents = contents.also(auto.embed, auto.forget);
    contents.write(&copy, WriteJob::default()).unwrap();
    // (A save meanwhile does not take it away.)
    blocks.saved(Some(&file));
    assert_eq!(made.len(), 1);
    std::fs::remove_file(&made[0]).unwrap();
    assert!(size(dir.path().join("cache").as_path()) > 0);
    assert!(std::fs::metadata(&copy).unwrap().len() < 200_000);
    // On this computer or another.
    let there = Blocks::new(&dir.path().join("elsewhere"), Some(&copy));
    assert_eq!(there.absent(names.iter().copied()).len(), 60);
    there.also_in(&file);
    assert_eq!(there.absent(names.iter().copied()), []);
    for name in &names {
        there.read(*name).unwrap();
    }
    // The project goes: what was read is on this computer.
    there.flush();
    std::fs::remove_file(&file).unwrap();
    there.set_memory(1);
    for name in &names {
        there.read(*name).unwrap();
    }
}
