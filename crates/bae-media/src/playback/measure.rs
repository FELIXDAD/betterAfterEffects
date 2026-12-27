//! What the preview's sound keeps up with. The device is a thread that takes a
//! buffer every 10 ms, as Windows does; a buffer that is not full is heard as a
//! gap. With `BAE_SOUND_FILES`, a folder, each file in it is played too:
//! `cargo test --release -p bae-media --lib playback::measure -- --ignored --nocapture`

use super::*;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const RATE: u32 = 48_000;
/// What a shared WASAPI stream asks for at once.
const BUFFER: usize = 480;
const SECONDS: f64 = 6.0;

struct Scene {
    stage: Stage,
    commands: CommandRegistry,
}

impl Scene {
    fn new() -> Self {
        let mut scene = Scene {
            stage: Stage::new(),
            commands: CommandRegistry::with_builtins(),
        };
        scene.create("/items", "Folder");
        scene.comp("/main");
        scene
    }

    fn run(&mut self, id: &str, params: serde_json::Value) {
        let user = AuthorId::new("user:test").unwrap();
        let done = self.commands.execute(&mut self.stage, &user, id, params);
        done.unwrap();
    }

    fn create(&mut self, path: &str, kind: &str) {
        self.run("prim.create", json!({"path": path, "prim_type": kind}));
    }

    fn set(&mut self, path: &str, attr: &str, value: Value) {
        self.run(
            "attr.set",
            json!({"path": path, "attr": attr, "value": value}),
        );
    }

    fn comp(&mut self, path: &str) {
        self.create(path, "Comp");
        self.create(&format!("{path}/layers"), "Folder");
        self.set(path, "duration", Value::Time(Time::from_seconds(60.0)));
    }

    /// A layer of `comp` that is heard from `from` on, five seconds into its
    /// source.
    fn layer(&mut self, comp: &str, name: &str, source: &str, from: f64, stretch: f64) {
        let path = format!("{comp}/layers/{name}");
        self.create(&path, "Layer");
        let kind = if source.starts_with("/items") {
            "footage"
        } else {
            "pre_comp"
        };
        self.set(&path, "kind", Value::Enum(kind.into()));
        self.set(
            &path,
            "source",
            Value::PrimRef(PrimPath::new(source).unwrap()),
        );
        let at = |s: f64| Value::Time(Time::from_seconds(s));
        self.set(&path, "start_time", at(from - 5.0));
        self.set(&path, "in_point", at(from));
        self.set(&path, "out_point", at(from + 60.0));
        if stretch != 100.0 {
            self.set(&path, "stretch", Value::Float(stretch));
        }
    }

    fn item(&mut self, name: &str, file: &Path) -> String {
        let item = format!("/items/{name}");
        self.create(&item, "Asset");
        self.set(&item, "kind", Value::Enum("footage".into()));
        self.set(&item, "has_audio", Value::Bool(true));
        let file = file.to_string_lossy().into_owned();
        self.set(&item, "file:original", Value::String(file));
        item
    }

    fn mix(&self) -> AudioMix {
        AudioMix::from_stage(&self.stage, &PrimPath::new("/main").unwrap())
    }
}

/// `count` layers that begin one after the other, each with a file of its own.
fn overlapping(files: &[PathBuf], count: usize, stretch: f64) -> Scene {
    let mut scene = Scene::new();
    for i in 0..count {
        let item = scene.item(&format!("i{i}"), &files[i % files.len()]);
        scene.layer("/main", &format!("l{i}"), &item, 0.4 * i as f64, stretch);
    }
    scene
}

/// The same inside a comp each, those in one more.
fn nested(files: &[PathBuf], count: usize) -> Scene {
    let mut scene = Scene::new();
    scene.comp("/middle");
    for i in 0..count {
        let (item, comp) = (format!("i{i}"), format!("/c{i}"));
        let item = scene.item(&item, &files[i % files.len()]);
        scene.comp(&comp);
        scene.layer(&comp, "l", &item, 0.0, 100.0);
        scene.layer("/middle", &format!("l{i}"), &comp, 0.4 * i as f64, 100.0);
    }
    scene.layer("/main", "all", "/middle", 0.0, 100.0);
    scene
}

struct Heard {
    /// Buffers that were not full, and what was missing in all.
    gaps: usize,
    missing: Duration,
    /// From the seek to the first sound.
    first: Duration,
}

/// Plays `mix` as the device would.
fn play(mix: AudioMix) -> Heard {
    let (writer, ring) = RingBuffer::new(queued(BUFFER as u32, RATE));
    let monitor = Arc::new(Monitor {
        gain: AtomicU32::new(1.0_f32.to_bits()),
        ..Monitor::default()
    });
    let mut sink = Sink {
        ring,
        monitor: monitor.clone(),
        epoch: 0,
        offset: 0,
        consumed: 0,
    };
    let (commands, messages) = mpsc::channel();
    let worker = monitor.clone();
    let producer = std::thread::spawn(move || producer::run(&messages, writer, &worker, RATE));
    monitor.epoch.store(1, Ordering::Release);
    let start = Instant::now();
    commands.send(producer::Command::Prepare(mix)).unwrap();
    let range = TimeRange::new(Time::ZERO, Time::from_seconds(60.0));
    let seek = producer::Command::Seek {
        epoch: 1,
        at: Time::ZERO,
        range,
    };
    commands.send(seek).unwrap();
    while monitor.ready_epoch.load(Ordering::Acquire) != 1 {
        std::thread::sleep(Duration::from_micros(200));
    }
    let first = start.elapsed();
    #[cfg(windows)]
    raise_device();
    let begin = Instant::now();
    let (mut gaps, mut missing) = (0, 0);
    let mut data = [0.0_f32; BUFFER * 2];
    let buffers = (SECONDS * f64::from(RATE)) as usize / BUFFER;
    for i in 0..buffers {
        let due = begin + Duration::from_micros((i * BUFFER * 1000 / 48) as u64);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        let before = sink.consumed;
        sink.pull(&mut data, 2, i as u64);
        let short = BUFFER - (sink.consumed - before) as usize;
        gaps += usize::from(short > 0);
        missing += short;
    }
    drop(commands);
    // (It waits for a free place first.)
    monitor.epoch.store(2, Ordering::Release);
    sink.pull(&mut data, 2, 0);
    producer.join().unwrap();
    Heard {
        gaps,
        missing: Duration::from_secs_f64(missing as f64 / f64::from(RATE)),
        first,
    }
}

/// The device's thread comes before all others.
#[cfg(windows)]
fn raise_device() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadPriority(thread: isize, priority: i32) -> i32;
    }
    // SAFETY: the calling thread's own handle; 15: time critical.
    unsafe { SetThreadPriority(GetCurrentThread(), 15) };
}

/// How long the blocks take, one after the other: the slowest, and all of them for a
/// second of sound.
fn blocks(mut mix: AudioMix) -> (Duration, Duration) {
    let mut out = [[0.0; 2]; BLOCK_FRAMES];
    let (mut worst, mut all) = (Duration::ZERO, Duration::ZERO);
    let count = (SECONDS * f64::from(RATE)) as usize / BLOCK_FRAMES;
    for i in 0..count {
        let start = Instant::now();
        mix.render((i * BLOCK_FRAMES) as i64, RATE, &mut out)
            .unwrap();
        let took = start.elapsed();
        worst = worst.max(took);
        all += took;
    }
    (worst, all.div_f64(SECONDS))
}

/// Keeps every core busy, as rendering the pictures ahead does.
fn busy<T>(threads: usize, work: impl FnOnce() -> T) -> T {
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for n in 0..threads {
            let stop = &stop;
            scope.spawn(move || {
                let mut data = vec![n as u64; 1 << 20];
                while !stop.load(Ordering::Relaxed) {
                    for v in &mut data {
                        *v = v.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    }
                }
                std::hint::black_box(data);
            });
        }
        let done = work();
        stop.store(true, Ordering::Relaxed);
        done
    })
}

fn wav(path: PathBuf, rate: u32) -> PathBuf {
    let mut file = crate::wav::WavWriter::create(&path, rate).unwrap();
    let sample = |i: u32| (0.1 * (f64::from(i) * 0.05).sin()) as f32;
    let samples: Vec<[f32; 2]> = (0..30 * rate).map(|i| [sample(i); 2]).collect();
    file.write(&samples).unwrap();
    file.finish().unwrap();
    path
}

#[test]
#[ignore = "a measurement: takes minutes, and all cores"]
fn overlapping_sound_has_no_gaps() {
    let dir = tempfile::tempdir().unwrap();
    let mut kinds: Vec<(String, Vec<PathBuf>)> = Vec::new();
    // A file for every layer: the same one eight times is in memory after the first.
    let mut all = Vec::new();
    for rate in [44_100, 48_000] {
        let files: Vec<_> = (0..8)
            .map(|i| wav(dir.path().join(format!("{rate}-{i}.wav")), rate))
            .collect();
        all.push(files[0].clone());
        kinds.push((format!("wav {rate}"), files));
    }
    if let Some(folder) = std::env::var_os("BAE_SOUND_FILES") {
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
        files.sort();
        for file in files {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let large = std::fs::metadata(&file).unwrap().len() > 100_000_000;
            let copies: Vec<_> = (0..if large { 1 } else { 8 })
                .map(|i| {
                    let copy = dir.path().join(format!("{i}-{name}"));
                    if large {
                        return file.clone();
                    }
                    std::fs::copy(&file, &copy).unwrap();
                    copy
                })
                .collect();
            all.push(file);
            kinds.push((name, copies));
        }
    }
    let cores = std::thread::available_parallelism().map_or(4, usize::from);
    println!(
        "{cores} cores, {} blocks queued",
        queued(BUFFER as u32, RATE)
    );
    println!(
        "{:<26} {:>2}  {:>9} {:>10} | {:>8} {:>5} {:>9} | {:>8} {:>5} {:>9}",
        "",
        "n",
        "worst ms",
        "ms/second",
        "first ms",
        "gaps",
        "missing",
        "busy: 1st",
        "gaps",
        "missing"
    );
    let mut gaps = 0;
    let mut row = |name: &str, count: usize, scene: &Scene| {
        let (worst, second) = blocks(scene.mix());
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        let idle = play(scene.mix());
        let load = busy(cores * 2, || play(scene.mix()));
        gaps += idle.gaps + load.gaps;
        println!(
            "{name:<26} {count:>2}  {:>9.2} {:>10.2} | {:>8.1} {:>5} {:>6.0} ms | {:>8.1} {:>5} {:>6.0} ms",
            ms(worst),
            ms(second),
            ms(idle.first),
            idle.gaps,
            ms(idle.missing),
            ms(load.first),
            load.gaps,
            ms(load.missing),
        );
    };
    let counts: &[usize] = match std::env::var("BAE_SOUND_COUNTS").as_deref() {
        Ok("all") => &[1, 2, 4, 8],
        _ => &[2, 8],
    };
    for (name, files) in &kinds {
        for count in counts {
            row(name, *count, &overlapping(files, *count, 100.0));
        }
    }
    row("all kinds", 8, &overlapping(&all, 8, 100.0));
    row("all kinds, nested twice", 8, &nested(&all, 8));
    row("all kinds, at 90 %", 8, &overlapping(&all, 8, 90.0));
    println!("{gaps} gaps in all");
    if std::env::var_os("BAE_SOUND_STRICT").is_some() {
        assert_eq!(gaps, 0);
    }
}
