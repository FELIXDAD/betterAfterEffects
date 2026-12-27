//! Blocks of a project as it is painted, saved, opened, and shared.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bae_blocks::{Blocks, FOLDER, ForSave, NotThere, Record};
use bae_model::{BlockName, Project, TileFormat, WriteJob};

fn record(n: u32) -> Record {
    let format = TileFormat {
        side: 64,
        channels: 4,
        bytes: 1,
    };
    let pixels = (0..64 * 64).flat_map(|i: u32| [n as u8, (n >> 8) as u8, (i / 64) as u8, 255]);
    Record::new(format, pixels.collect()).unwrap()
}

/// A folder with a cache for each computer, and a project.
struct Desk(tempfile::TempDir);

impl Desk {
    fn new() -> Self {
        Desk(tempfile::tempdir().unwrap())
    }

    fn cache(&self, computer: &str) -> PathBuf {
        self.0.path().join(computer)
    }

    fn file(&self) -> PathBuf {
        self.0.path().join("a.bae")
    }

    fn team(&self) -> PathBuf {
        self.0.path().join(".a.bae-team")
    }
}

/// Saves a project whose blocks these are, as the app does.
fn save(project: &mut Project, blocks: &Blocks, needed: &[BlockName], file: &Path, tidy: bool) {
    let save = blocks.for_save(needed.iter().copied(), tidy).unwrap();
    assert_eq!(save.missing, []);
    write(project, blocks, save, file);
}

fn write(project: &mut Project, blocks: &Blocks, save: ForSave, file: &Path) {
    let contents = project.contents().also(save.embed, save.forget);
    let saved = contents.write(file, WriteJob::default()).unwrap();
    project.saved(&saved);
    blocks.saved(Some(file));
}

fn packs(file: &Path) -> Vec<String> {
    let file_ = std::fs::File::open(file).unwrap();
    let zip = bae_model::project::project_zip(&file_, file).unwrap();
    let names = zip.file_names().map(|n| n.unwrap().into_owned());
    names.filter(|n| n.starts_with(FOLDER)).collect()
}

fn check(blocks: &Blocks, names: &[BlockName], records: &[Record]) {
    for (name, record) in names.iter().zip(records) {
        assert!(*blocks.read(*name).unwrap() == *record);
    }
}

/// It does not pack: 256 KB.
fn noise(n: u32) -> Record {
    let mut x = n.wrapping_mul(2_654_435_761) | 1;
    let format = TileFormat {
        side: 256,
        channels: 4,
        bytes: 1,
    };
    let next = |_| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    };
    Record::new(format, (0..256 * 256 * 4).map(next).collect()).unwrap()
}

fn some(range: std::ops::Range<u32>) -> Vec<Record> {
    range.map(record).collect()
}

fn put(blocks: &Blocks, records: &[Record]) -> Vec<BlockName> {
    records.iter().map(|r| blocks.put(r.clone())).collect()
}

fn soon(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_project_without_blocks_makes_nothing() {
    let desk = Desk::new();
    let blocks = Blocks::new(&desk.cache("one"), None);
    let mut project = Project::new();
    save(&mut project, &blocks, &[], &desk.file(), true);
    assert_eq!(blocks.for_save([], true).unwrap().forget, [""; 0]);
    assert!(packs(&desk.file()).is_empty());
    blocks.close(false);
    assert!(!desk.cache("one").exists());
}

#[test]
fn blocks_are_saved_once_and_opened_elsewhere() {
    let desk = Desk::new();
    let blocks = Blocks::new(&desk.cache("one"), None);
    let mut project = Project::new();
    let records = some(0..40);
    let names = put(&blocks, &records);
    save(&mut project, &blocks, &names, &desk.file(), true);
    assert_eq!(packs(&desk.file()).len(), 1);
    // Only what is new goes in with the next save.
    let more = some(40..43);
    let mut all = names.clone();
    all.extend(put(&blocks, &more));
    let before = std::fs::metadata(desk.file()).unwrap().len();
    save(&mut project, &blocks, &all, &desk.file(), true);
    let grown = std::fs::metadata(desk.file()).unwrap().len() - before;
    assert_eq!(packs(&desk.file()).len(), 2);
    assert!(grown < before / 4, "{grown} of {before}");
    save(&mut project, &blocks, &all, &desk.file(), true);
    assert_eq!(packs(&desk.file()).len(), 2);
    blocks.close(false);
    assert_eq!(std::fs::read_dir(desk.cache("one")).unwrap().count(), 0);

    let other = Blocks::new(&desk.cache("two"), Some(&desk.file()));
    check(&other, &names, &records);
    check(&other, &all[40..], &more);
    // (What is read makes nothing on this computer.)
    assert!(!desk.cache("two").exists());
    assert_eq!(
        other.read(BlockName([7; 16])),
        Err(NotThere(BlockName([7; 16])))
    );
}

#[test]
fn what_nobody_needs_any_more_goes_with_a_save() {
    let desk = Desk::new();
    let blocks = Blocks::new(&desk.cache("one"), None);
    let mut project = Project::new();
    // (Below a few megabytes nobody tidies: so with noise, which does not pack.)
    let records: Vec<Record> = (1..=24).map(noise).collect();
    let names = put(&blocks, &records);
    save(&mut project, &blocks, &names, &desk.file(), true);
    let full = std::fs::metadata(desk.file()).unwrap().len();
    // Half of them are painted over. Not while something else may need them.
    save(&mut project, &blocks, &names[..8], &desk.file(), false);
    assert_eq!(std::fs::metadata(desk.file()).unwrap().len(), full);
    save(&mut project, &blocks, &names[..8], &desk.file(), true);
    let now = std::fs::metadata(desk.file()).unwrap().len();
    assert!(now < full / 2, "{now} of {full}");
    assert_eq!(packs(&desk.file()).len(), 1);
    // And one that was painted over comes back with an undo: it is still on this computer.
    save(&mut project, &blocks, &names[..9], &desk.file(), true);
    blocks.close(false);
    let other = Blocks::new(&desk.cache("two"), Some(&desk.file()));
    check(&other, &names[..9], &records[..9]);
    assert!(other.read(names[9]).is_err());
    // Also there: it came with the file, is painted over, saved, and undone.
    save(&mut project, &other, &names[..2], &desk.file(), true);
    assert!(std::fs::metadata(desk.file()).unwrap().len() < now / 2);
    check(&other, &names[..9], &records[..9]);
    save(&mut project, &other, &names[..4], &desk.file(), true);
    let last = Blocks::new(&desk.cache("three"), Some(&desk.file()));
    check(&last, &names[..4], &records[..4]);
}

/// Blocks of a later version are not waste, though nobody here can tell what they are.
#[test]
fn what_a_later_version_wrote_stays() {
    let desk = Desk::new();
    let blocks = Blocks::new(&desk.cache("one"), None);
    let mut project = Project::new();
    let records: Vec<Record> = (1..=20).map(noise).collect();
    let names = put(&blocks, &records);
    let mut first = blocks.for_save(names.iter().copied(), true).unwrap();
    let later = desk.0.path().join("later");
    let mut bytes = b"BAEBLOCK\x02\0\0\0\0\0\0\0".to_vec();
    bytes.resize(6 << 20, 9);
    std::fs::write(&later, bytes).unwrap();
    first.embed.push(bae_model::BaezAsset {
        name: format!("{FOLDER}later.blocks"),
        source: later,
    });
    write(&mut project, &blocks, first, &desk.file());
    save(&mut project, &blocks, &names[..2], &desk.file(), true);
    let left = packs(&desk.file());
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.contains(&format!("{FOLDER}later.blocks")));
}

#[test]
fn memory_is_given_back_and_read_again() {
    let desk = Desk::new();
    let blocks = Blocks::new(&desk.cache("one"), None);
    let size = record(0).size() as u64;
    blocks.set_memory(size * 10);
    let records = some(0..100);
    let names = put(&blocks, &records);
    blocks.flush();
    assert_eq!(blocks.trouble(), None);
    assert!(blocks.memory() <= size * 10, "{}", blocks.memory());
    check(&blocks, &names, &records);
    assert!(blocks.memory() <= size * 10);
}

/// What waits to be written is on a disk already, as others wrote it, and there is no room in
/// memory: nobody waits for ever, and it is written.
#[test]
fn what_others_have_too_holds_nobody_up() {
    let desk = Desk::new();
    let one = Blocks::new(&desk.cache("one"), None);
    let two = Blocks::new(&desk.cache("two"), None);
    let records = some(0..100);
    one.share(Some((&desk.team(), "a")));
    let names = put(&one, &records);
    one.flush();
    // (Nothing can be written there for now.)
    std::fs::write(desk.cache("two"), "").unwrap();
    put(&two, &records);
    soon("trouble", || two.trouble().is_some());
    two.share(Some((&desk.team(), "b")));
    two.read(BlockName([7; 16])).unwrap_err();
    two.set_memory(1);
    std::fs::remove_file(desk.cache("two")).unwrap();
    soon("no trouble", || two.trouble().is_none());
    let start = Instant::now();
    two.flush();
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(two.memory() <= records[0].size() as u64);
    std::fs::remove_dir_all(desk.team()).unwrap();
    check(&two, &names, &records);
}

/// A save waits for what was painted before it, not for what goes on.
#[test]
fn whoever_goes_on_painting_does_not_hold_up_a_save() {
    let desk = Desk::new();
    let blocks = Blocks::new(&desk.cache("one"), None);
    let names = put(&blocks, &some(0..100));
    let (done, stopped) = (AtomicBool::new(false), AtomicBool::new(false));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut n = 100;
            while !done.load(Ordering::Relaxed) && n < 100_000 {
                blocks.put(record(n));
                n += 1;
            }
            stopped.store(!done.load(Ordering::Relaxed), Ordering::Relaxed);
        });
        for _ in 0..5 {
            blocks.flush();
            let save = blocks.for_save(names.iter().copied(), true).unwrap();
            assert_eq!(save.missing, []);
        }
        done.store(true, Ordering::Relaxed);
    });
    assert!(!stopped.load(Ordering::Relaxed));
}

/// The project is saved all the same, and it is said what is not in it.
#[test]
fn a_save_says_which_blocks_are_nowhere() {
    let desk = Desk::new();
    let blocks = Blocks::new(&desk.cache("one"), None);
    let mut project = Project::new();
    let records = some(0..6);
    let names = put(&blocks, &records[..4]);
    let all: Vec<BlockName> = records.iter().map(Record::name).collect();
    let first = blocks.for_save(all.iter().copied(), true).unwrap();
    let mut missing = all[4..].to_vec();
    missing.sort_unstable();
    assert_eq!(first.missing, missing);
    write(&mut project, &blocks, first, &desk.file());
    let other = Blocks::new(&desk.cache("two"), Some(&desk.file()));
    check(&other, &names, &records);
    let mut absent = other.absent(all.iter().copied());
    absent.sort_unstable();
    assert_eq!(absent, missing);
    // Nothing but missing ones: no empty file goes in.
    let again = blocks.for_save(all.iter().copied(), true).unwrap();
    assert_eq!((again.embed.len(), again.missing), (0, missing));
    // They came after all: the next save has them.
    put(&blocks, &records[4..]);
    save(&mut project, &blocks, &all, &desk.file(), true);
    let other = Blocks::new(&desk.cache("three"), Some(&desk.file()));
    assert_eq!(other.absent(all.iter().copied()), []);
    check(&other, &all, &records);
}

/// The share is away: painting and saving go on, and the others get it when it is back.
#[test]
fn a_team_folder_that_is_away_holds_nobody_up() {
    let desk = Desk::new();
    let one = Blocks::new(&desk.cache("one"), None);
    // (Nothing can be made in it.)
    std::fs::write(desk.team(), "").unwrap();
    let records = some(0..80);
    let names = put(&one, &records);
    one.share(Some((&desk.team(), "a")));
    one.send(names.iter().copied());
    let start = Instant::now();
    one.flush();
    let mut project = Project::new();
    save(&mut project, &one, &names, &desk.file(), false);
    assert!(start.elapsed() < Duration::from_secs(5));
    // What is in the project's file they read there. This is not.
    let more = some(80..90);
    let new = put(&one, &more);
    std::fs::remove_file(desk.team()).unwrap();
    let two = Blocks::new(&desk.cache("two"), None);
    two.share(Some((&desk.team(), "b")));
    soon("there", || two.absent(new.iter().copied()).is_empty());
    check(&two, &new, &more);
    assert_eq!(two.absent(names.iter().copied()).len(), names.len());
}

/// A crash: a copy of the project knows of blocks that are in no file of it.
#[test]
fn what_a_crash_left_is_found_again() {
    let desk = Desk::new();
    let blocks = Blocks::new(&desk.cache("one"), None);
    let records = some(0..10);
    let names = put(&blocks, &records);
    blocks.flush();
    // (The program is gone: nothing was closed.)
    drop(blocks);
    let again = Blocks::new(&desk.cache("one"), None);
    check(&again, &names, &records);
    // Cleaning leaves what is new.
    Blocks::clean(&desk.cache("one"));
    let again = Blocks::new(&desk.cache("one"), None);
    check(&again, &names[..1], &records[..1]);
    // On another computer they are not.
    let other = Blocks::new(&desk.cache("two"), None);
    assert!(other.read(names[0]).is_err());
}

#[test]
fn a_damaged_block_is_taken_from_elsewhere_or_said_to_be_missing() {
    let desk = Desk::new();
    let blocks = Blocks::new(&desk.cache("one"), None);
    let mut project = Project::new();
    let records = some(0..6);
    let names = put(&blocks, &records);
    save(&mut project, &blocks, &names, &desk.file(), true);
    // One bit in the project's file.
    let mut bytes = std::fs::read(desk.file()).unwrap();
    let at = bytes.windows(8).position(|w| w == b"BAEBLOCK").unwrap();
    bytes[at + 16 + 20 + 40] ^= 1;
    std::fs::write(desk.file(), &bytes).unwrap();
    let other = Blocks::new(&desk.cache("two"), Some(&desk.file()));
    let good = names.iter().filter(|n| other.read(**n).is_ok()).count();
    assert_eq!(good, 5);
    // On this computer it still is, and once that was noticed the next save has it again.
    let again = Blocks::new(&desk.cache("one"), Some(&desk.file()));
    check(&again, &names, &records);
    save(&mut project, &again, &names, &desk.file(), true);
    let other = Blocks::new(&desk.cache("three"), Some(&desk.file()));
    check(&other, &names, &records);
}

#[test]
fn others_get_what_is_painted_also_if_it_comes_late() {
    let desk = Desk::new();
    let one = Blocks::new(&desk.cache("one"), None);
    let two = Blocks::new(&desk.cache("two"), None);
    let records = some(0..8);
    let before = put(&one, &records[..4]);
    one.share(Some((&desk.team(), "a")));
    one.send(before.iter().copied());
    two.share(Some((&desk.team(), "b")));
    one.flush();
    check(&two, &before, &records);
    // They hear of the stroke before its blocks are there.
    let late: Vec<BlockName> = records[4..].iter().map(Record::name).collect();
    let told = Arc::new(AtomicUsize::new(0));
    let count = told.clone();
    two.want(&late, move || {
        count.fetch_add(1, Ordering::Relaxed);
    });
    soon("missing", || two.missing().len() == 4);
    assert_eq!(told.load(Ordering::Relaxed), 0);
    put(&one, &records[4..]);
    soon("there", || late.iter().all(|n| two.get(*n).is_some()));
    soon("told", || {
        two.missing().is_empty() && told.load(Ordering::Relaxed) > 0
    });
    check(&two, &late, &records[4..]);
    // One was painted and undone before anybody was there: the undo of that puts nothing.
    let lone = Blocks::new(&desk.cache("one"), None);
    let undone = lone.put(record(77));
    lone.share(Some((&desk.team(), "c")));
    lone.flush();
    assert!(two.read(undone).is_err());
    lone.send([undone, undone]);
    lone.flush();
    assert!(*two.read(undone).unwrap() == record(77));
    // Nobody is there for a while, and then again: what they have is not written once more.
    let size = || {
        let files = std::fs::read_dir(desk.team().join(FOLDER)).unwrap();
        files
            .map(|f| f.unwrap().metadata().unwrap().len())
            .sum::<u64>()
    };
    lone.share(None);
    soon("finished", || {
        let before = size();
        std::thread::sleep(Duration::from_millis(50));
        size() == before
    });
    let written = size();
    lone.share(Some((&desk.team(), "c")));
    lone.send([undone]);
    lone.flush();
    assert_eq!(size(), written);
    lone.close(false);
    // Whoever is the last takes them into the project.
    one.close(false);
    two.close(false);
    let mut project = Project::new();
    project.save_as(desk.file()).unwrap();
    let all: Vec<BlockName> = before.iter().chain(&late).copied().collect();
    let to = desk.0.path().join("taken");
    let wanted = |name: &BlockName| all[1..].contains(name);
    let taken = bae_blocks::from_team(&desk.team(), &desk.file(), wanted, &to).unwrap();
    let contents = project
        .contents()
        .also(taken.into_iter().collect(), Vec::new());
    let saved = contents.write(&desk.file(), WriteJob::default()).unwrap();
    project.saved(&saved);
    let again = Blocks::new(&desk.cache("three"), Some(&desk.file()));
    check(&again, &all[1..], &records[1..]);
    assert!(again.read(all[0]).is_err());
    // A second look: all that is wanted is there.
    let taken = bae_blocks::from_team(&desk.team(), &desk.file(), wanted, &to).unwrap();
    assert!(taken.is_none());
}

/// Somebody else saved the project, and what is where in it is not as before.
#[test]
fn a_file_that_was_written_anew_is_read_as_it_is_now() {
    let desk = Desk::new();
    let one = Blocks::new(&desk.cache("one"), None);
    let mut project = Project::new();
    let records = some(0..9);
    let names = put(&one, &records);
    save(&mut project, &one, &names[..6], &desk.file(), true);
    let two = Blocks::new(&desk.cache("two"), Some(&desk.file()));
    check(&two, &names[..2], &records);
    // Another place for everything.
    let filler = desk.0.path().join("filler");
    std::fs::write(&filler, vec![5; 100_000]).unwrap();
    let mut embed = (one.for_save(names.iter().copied(), false).unwrap()).embed;
    embed.push(bae_model::BaezAsset {
        name: "assets/filler".into(),
        source: filler,
    });
    let contents = project.contents().also(embed, Vec::new());
    let saved = contents.write(&desk.file(), WriteJob::default()).unwrap();
    project.saved(&saved);
    check(&two, &names, &records);
}

/// So far an earlier BAE unpacks a project with its blocks beside it.
#[test]
fn blocks_beside_an_unpacked_project_are_found() {
    let desk = Desk::new();
    let one = Blocks::new(&desk.cache("one"), None);
    let records = some(0..3);
    let names = put(&one, &records);
    let mut project = Project::new();
    save(&mut project, &one, &names, &desk.file(), true);
    let folder = desk.0.path().join("unpacked");
    std::fs::create_dir_all(folder.join(FOLDER)).unwrap();
    let file = folder.join("a.bae");
    Project::new().save_as(&file).unwrap();
    let one = Blocks::new(&desk.cache("one"), None);
    let pack = &one.for_save(names.iter().copied(), true).unwrap().embed[0];
    std::fs::copy(&pack.source, folder.join(&pack.name)).unwrap();
    let other = Blocks::new(&desk.cache("two"), Some(&file));
    check(&other, &names, &records);
}
