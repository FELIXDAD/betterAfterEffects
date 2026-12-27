//! How long whoever paints waits for the blocks while a project with many of them is saved:
//! `cargo run --release -p bae-blocks --example while_saving [blocks]`

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bae_blocks::{Blocks, Record};
use bae_model::{BlockName, Project, TileFormat, WriteJob};
use rayon::prelude::*;

/// Painted, and looked at, in a frame.
const PUT: u32 = 40;
const GOT: usize = 150;
const FRAME: Duration = Duration::from_micros(8333);

fn record(n: u32) -> Record {
    let format = TileFormat {
        side: 256,
        channels: 4,
        bytes: 1,
    };
    let mut pixels = vec![200; 256 * 256 * 4];
    for (i, row) in (0..).zip(pixels.chunks_mut(4096)) {
        row[..4].copy_from_slice(&n.wrapping_mul(2_654_435_761 ^ i).to_le_bytes());
    }
    Record::new(format, pixels).expect("as long as it says")
}

/// As the thread of the UI.
fn come_first() {
    #[cfg(target_os = "macos")]
    // SAFETY: it only says how important this thread is.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

/// Paints until `done`: how long each put and each get took; and each get of `idle`, which nobody
/// else uses: what of it is the computer's.
fn paint(
    [blocks, idle]: [&Blocks; 2],
    from: &mut u32,
    seen: &[BlockName],
    done: impl Fn() -> bool,
) -> [Vec<Duration>; 3] {
    let mut out = [Vec::new(), Vec::new(), Vec::new()];
    while !done() {
        let frame = Instant::now();
        let new: Vec<Record> = (*from..*from + PUT).map(record).collect();
        *from += PUT;
        for record in new {
            let start = Instant::now();
            blocks.put(record);
            out[0].push(start.elapsed());
        }
        for name in seen.iter().cycle().skip(*from as usize % 1000).take(GOT) {
            let start = Instant::now();
            std::hint::black_box(blocks.get(*name));
            out[1].push(start.elapsed());
            let start = Instant::now();
            std::hint::black_box(idle.get(*name));
            out[2].push(start.elapsed());
        }
        std::thread::sleep(FRAME.saturating_sub(frame.elapsed()));
    }
    out
}

fn say(what: &str, times: [Vec<Duration>; 3]) {
    for (name, mut times) in ["put", "get", "idle"].into_iter().zip(times) {
        let late = times.iter().filter(|t| t.as_micros() >= 1000).count();
        times.sort_unstable();
        let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize].as_secs_f64() * 1e3;
        println!(
            "{what:<25} {name:<4} {:>7}: half {:.4}, 99.9 % {:.4}, slowest {:.4} ms, {late} over 1",
            times.len(),
            at(0.5),
            at(0.999),
            at(1.0)
        );
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count = std::env::args().nth(1).map_or(Ok(100_000), |n| n.parse())?;
    come_first();
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("a.bae");
    let blocks = Blocks::new(&dir.path().join("cache"), None);
    let mut names: Vec<BlockName> = Vec::new();
    let start = Instant::now();
    for from in (0..count).step_by(1000) {
        let some = (from..(from + 1000).min(count)).into_par_iter();
        names.extend(some.map(|n| blocks.put(record(n))).collect::<Vec<_>>());
        blocks.flush();
    }
    println!(
        "{count} blocks made in {:.1} s",
        start.elapsed().as_secs_f64()
    );
    let mut n = count;
    let seen = names[names.len() - 1000..].to_vec();
    let idle = Blocks::new(&dir.path().join("idle"), None);
    for n in 0..1000 {
        idle.put(record(n));
    }
    idle.flush();
    let both = [&blocks, &idle];
    let start = Instant::now();
    let alone = paint(both, &mut n, &seen, || start.elapsed().as_secs() >= 3);
    say("nothing else", alone);
    let mut project = Project::new();
    for what in [
        "first save, all are new",
        "again, few are",
        "half of them not needed",
    ] {
        if what.starts_with("half") {
            names.truncate(count as usize / 2);
        }
        let done = AtomicBool::new(false);
        let (times, took) = std::thread::scope(|scope| {
            let save = scope.spawn(|| -> Result<_, String> {
                let start = Instant::now();
                let save = blocks.for_save(names.iter().copied(), true);
                let save = save.map_err(|e| e.to_string())?;
                let contents = project.contents().also(save.embed, save.forget);
                let saved = contents.write(&file, WriteJob::default());
                let saved = saved.map_err(|e| e.to_string())?;
                blocks.saved(Some(&file));
                // (Its list is read again with the next one that is not in memory.)
                let absent = blocks.absent(names.iter().copied().chain([BlockName([7; 16])]));
                assert_eq!(absent.len(), 1);
                let took = start.elapsed();
                std::thread::sleep(Duration::from_millis(100));
                done.store(true, Ordering::Release);
                Ok((saved, took))
            });
            let times = paint(both, &mut n, &seen, || {
                done.load(Ordering::Acquire) || save.is_finished()
            });
            (times, save.join())
        });
        let (saved, took) = took.map_err(|_| "the save panicked")??;
        project.saved(&saved);
        say(what, times);
        println!(
            "  ({:.2} s, {} MB)",
            took.as_secs_f64(),
            std::fs::metadata(&file)?.len() >> 20
        );
    }
    blocks.close(false);
    Ok(())
}
