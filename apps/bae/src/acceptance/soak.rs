//! Stress runs by hand, with a table to read (`tools/perf/soak.sh`): whether
//! the app grows or slows down over a long time.
//!
//! - `long_playback` loops a 4K comp for `BAE_SOAK_MINUTES` (30), a row for
//!   each of them. `BAE_SOAK_FOOTAGE` is a folder with movies to put in it.
//! - `open_and_close` opens a project of 1000 layers `BAE_SOAK_TIMES` (50),
//!   plays it for `BAE_PLAY_SECONDS` (3) and closes it, a row for each time.
//!   `BAE_SOAK_AS` (`bae`) is the kind of file.
//!
//! `BAE_PLAY_PROJECT` is played or opened instead when it is given.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;

use super::project_playback::{number, picture};
use super::*;

/// Of the process, and of its Metal device, in MiB.
#[derive(Clone, Copy, Default)]
pub(super) struct Memory {
    process: f64,
    metal: f64,
}

impl Memory {
    /// Of the process, on the GPU too, in bytes.
    pub(super) fn footprint() -> u64 {
        (Self::now().process * 1048576.0) as u64
    }

    fn now() -> Self {
        let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
        // SAFETY: the flavor and the buffer agree.
        let result = unsafe {
            libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V2,
                usage.as_mut_ptr().cast(),
            )
        };
        assert_eq!(result, 0, "proc_pid_rusage");
        // SAFETY: all zeros is valid, and the call has filled it.
        let process = unsafe { usage.assume_init() }.ri_phys_footprint;
        let metal = bae_media::memory::gpu_memory().map_or(0, |m| m.used);
        Memory {
            process: process as f64 / 1048576.0,
            metal: metal as f64 / 1048576.0,
        }
    }

    fn most(self, other: Self) -> Self {
        Memory {
            process: self.process.max(other.process),
            metal: self.metal.max(other.metal),
        }
    }
}

/// The app at a display of 60 refreshes a second.
struct Window {
    h: Ui,
    registry: Arc<bae_gpu::viewport::ViewportTextureRegistry>,
    next: Instant,
}

/// What a stretch of time showed.
#[derive(Default)]
struct Seen {
    pictures: u32,
    longest: Duration,
    slowest_frame: Duration,
    most: Memory,
}

impl Window {
    fn new() -> Self {
        let mut app = Gui::new();
        assert!(app.with_gpu());
        let registry = Arc::new(bae_gpu::viewport::ViewportTextureRegistry::new());
        app.app.insert_resource(registry.clone());
        Window {
            h: gui_with(app),
            registry,
            next: Instant::now(),
        }
    }

    fn command(&mut self, id: &str, params: serde_json::Value) {
        let before = self.h.state().outcomes.len();
        self.h
            .state_mut()
            .dispatch(Invocation::with_params(id, params));
        let failed: Vec<_> = self.h.state().outcomes[before..]
            .iter()
            .filter(|(_, o)| o.starts_with("failed"))
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
    }

    fn save(&mut self, path: &Path) {
        let g = self.h.state_mut();
        g.dialogs.save.push_back(Some(path.to_owned()));
        self.command(bae_ui::action::ids::SAVE_AS, json!({}));
        // Written on another thread.
        let start = Instant::now();
        while !path.exists() || self.h.state().doc.is_saving() {
            frame(&mut self.h);
            std::thread::sleep(Duration::from_millis(20));
            let said = &self.h.state().dialogs.errors;
            assert!(
                said.is_empty() && start.elapsed() < Duration::from_secs(120),
                "not saved: {said:?}"
            );
        }
    }

    /// One refresh of the display.
    fn refresh(&mut self) -> Duration {
        self.next = (self.next + Duration::from_micros(16_667)).max(Instant::now());
        std::thread::sleep(self.next.saturating_duration_since(Instant::now()));
        self.h
            .state()
            .session()
            .lock()
            .set_preview_refresh(Some(60_000));
        let start = Instant::now();
        frame(&mut self.h);
        start.elapsed()
    }

    fn picture(&self) -> Option<u64> {
        picture(&self.h, &self.registry)
    }

    fn watch(&mut self, time: Duration) -> Seen {
        let mut seen = Seen::default();
        let start = Instant::now();
        let (mut last, mut since, mut looked) = (self.picture(), start, start);
        while start.elapsed() < time {
            seen.slowest_frame = seen.slowest_frame.max(self.refresh());
            let now = self.picture();
            if now.is_some() && now != last {
                last = now;
                seen.pictures += 1;
                seen.longest = seen.longest.max(since.elapsed());
                since = Instant::now();
            }
            if looked.elapsed() > Duration::from_millis(500) {
                looked = Instant::now();
                seen.most = seen.most.most(Memory::now());
            }
        }
        seen.longest = seen.longest.max(since.elapsed());
        seen
    }

    fn first_picture(&mut self) -> Duration {
        let start = Instant::now();
        while self.picture().is_none() {
            self.refresh();
            assert!(start.elapsed() < Duration::from_secs(120), "no picture");
        }
        start.elapsed()
    }

    /// Space; dialogs about the project come first.
    fn play(&mut self) {
        for _ in 0..5 {
            if self.h.state().is_playing() {
                return;
            }
            key(&mut self.h, Modifiers::NONE, Key::Escape);
            key(&mut self.h, Modifiers::NONE, Key::Space);
        }
        assert!(self.h.state().is_playing(), "Space did not play");
    }

    fn open_comp(&mut self, path: &PrimPath) {
        self.h.state().session().lock().open_comp(path);
        settle(&mut self.h);
    }
}

/// The comp named `BAE_PLAY_COMP`, or the first.
fn comp(h: &Ui) -> PrimPath {
    let name = std::env::var("BAE_PLAY_COMP").unwrap_or_default();
    let stage = h.state().stage();
    bae_motion::query::comps(stage)
        .into_iter()
        .find(|c| bae_motion::query::comp_info(stage, c).is_some_and(|c| c.name.contains(&name)))
        .expect("no such composition")
}

fn given_project() -> Option<PathBuf> {
    std::env::var_os("BAE_PLAY_PROJECT").map(PathBuf::from)
}

/// A minute of 4K at 60 frames a second: too long for the RAM preview, so
/// frames are drawn and dropped all the time.
fn long_comp(w: &mut Window) {
    w.command(
        "comp.create",
        json!({"name": "Soak", "width": 3840, "height": 2160, "fps": 60.0,
               "duration": bae_model::Time::from_seconds(60.0)}),
    );
    settle(&mut w.h);
    let comp = comp(&w.h);
    w.open_comp(&comp);
    let layer = |w: &mut Window, mut params: serde_json::Value| {
        params["comp"] = json!(comp);
        w.command("layer.create", params);
        settle(&mut w.h);
        w.h.state().layers()[0].clone()
    };
    let mut movies: Vec<PathBuf> = std::env::var_os("BAE_SOAK_FOOTAGE")
        .and_then(|folder| std::fs::read_dir(folder).ok())
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "mp4" || e == "mov"))
        .collect();
    movies.sort();
    let probed = bae_ui_motion::import::probe(&movies, &Default::default());
    if !movies.is_empty() {
        w.command("item.import", json!({ "files": probed.files }));
        settle(&mut w.h);
    }
    let assets = PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap();
    let items = w.h.state().stage().children(&assets);
    // Each movie again and again until the comp ends.
    for (n, item) in items.iter().enumerate() {
        let made = layer(w, json!({"kind": "footage", "source": item}));
        w.command(
            "layer.time_remap",
            json!({"layers": [made], "enabled": true}),
        );
        w.command(
            "attr.set_expression",
            json!({"path": made, "attr": "time_remap", "source": "loopOut('cycle')"}),
        );
        w.command(
            "attr.set",
            json!({"path": made, "attr": "out_point", "value":
                {"type": "time", "value": bae_model::Time::from_seconds(60.0)}}),
        );
        if n > 0 {
            w.command(
                "attr.set",
                json!({"path": made, "attr": "transform:scale", "value":
                    {"type": "vec3", "value": [40.0, 40.0, 100.0]}}),
            );
        }
    }
    for i in 0..12 {
        let (x, y) = (
            300.0 + f64::from(i % 4) * 1000.0,
            400.0 + f64::from(i / 4) * 650.0,
        );
        let made = if i % 2 == 0 {
            layer(
                w,
                json!({"kind": "text", "text": format!("Soak line {i}"), "font_size": 160.0,
                       "position": [x, y]}),
            )
        } else {
            layer(
                w,
                json!({"kind": "shape", "shape": (["rect", "ellipse", "star"][i as usize % 3]),
                       "color": [1.0, 0.6, 0.2, 1.0], "position": [x, y]}),
            )
        };
        w.command(
            "attr.set_expression",
            json!({"path": made, "attr": "transform:rotation", "source": "time * 45 + index"}),
        );
        if i % 4 == 0 {
            let effect = if i % 8 == 0 {
                "ADBE Drop Shadow"
            } else {
                "ADBE Glo2"
            };
            w.command(
                "effect.apply",
                json!({"layers": [made], "match_name": effect}),
            );
        }
    }
}

#[test]
#[ignore = "by hand: half an hour"]
fn long_playback() {
    let minutes = number("BAE_SOAK_MINUTES").unwrap_or(30.0);
    let mut w = Window::new();
    match given_project() {
        Some(path) => w.command(bae_ui::action::ids::OPEN_PROJECT, json!({ "path": path })),
        None => long_comp(&mut w),
    }
    settle(&mut w.h);
    let comp = comp(&w.h);
    w.open_comp(&comp);
    let info = bae_motion::query::comp_info(w.h.state().stage(), &comp).unwrap();
    println!(
        "\n# {}: {}x{} at {:.2} frames/s, {:.0} s",
        info.name,
        info.width,
        info.height,
        info.frame_rate.as_f64(),
        info.duration.as_seconds()
    );
    w.first_picture();
    w.watch(Duration::from_secs(2));
    w.play();
    println!(
        "minute\tprocess MiB\tMetal MiB\tpreview RAM MiB\tpictures/s\tlongest gap ms\tslowest UI frame ms"
    );
    for minute in 1..=minutes.ceil() as u32 {
        let time = Duration::from_secs_f64(60.0 * minutes.min(1.0));
        let seen = w.watch(time);
        assert!(w.h.state().is_playing(), "minute {minute}: it stopped");
        println!(
            "{minute}\t{:.0}\t{:.0}\t{}\t{:.1}\t{:.0}\t{:.0}",
            seen.most.process,
            seen.most.metal,
            bae_media::memory::preview_ram().bytes() >> 20,
            f64::from(seen.pictures) / time.as_secs_f64(),
            seen.longest.as_secs_f64() * 1e3,
            seen.slowest_frame.as_secs_f64() * 1e3,
        );
    }
}

#[test]
#[ignore = "by hand: some minutes"]
fn open_and_close() {
    let times = number("BAE_SOAK_TIMES").unwrap_or(50.0) as u32;
    let play = Duration::from_secs_f64(number("BAE_PLAY_SECONDS").unwrap_or(3.0));
    let dir = tempfile::tempdir().unwrap();
    let path = given_project().unwrap_or_else(|| {
        let kind = std::env::var("BAE_SOAK_AS").unwrap_or("bae".into());
        let path = dir.path().join(format!("heavy.{kind}"));
        let mut w = Window::new();
        responsiveness::heavy_project(&mut w.h, 1000);
        w.save(&path);
        path
    });
    let mut w = Window::new();
    println!("\n# {}", path.file_name().unwrap().to_string_lossy());
    println!(
        "time\topen s\tfirst picture s\tpictures/s\tclose ms\topen: process MiB\tMetal MiB\tclosed: process MiB\tMetal MiB"
    );
    for time in 1..=times {
        let start = Instant::now();
        w.command(bae_ui::action::ids::OPEN_PROJECT, json!({ "path": path }));
        let opened = start.elapsed();
        let comp = comp(&w.h);
        w.open_comp(&comp);
        w.first_picture();
        let first = start.elapsed();
        w.play();
        let seen = w.watch(play);
        key(&mut w.h, Modifiers::NONE, Key::Space);
        let start = Instant::now();
        w.command(bae_ui::action::ids::CLOSE_PROJECT, json!({}));
        settle(&mut w.h);
        let closed = start.elapsed();
        assert!(bae_motion::query::comps(w.h.state().stage()).is_empty());
        // What the GPU was still using goes when it is done.
        w.watch(Duration::from_secs(1));
        let after = Memory::now();
        println!(
            "{time}\t{:.2}\t{:.2}\t{:.1}\t{:.0}\t{:.0}\t{:.0}\t{:.0}\t{:.0}",
            opened.as_secs_f64(),
            first.as_secs_f64(),
            f64::from(seen.pictures) / play.as_secs_f64(),
            closed.as_secs_f64() * 1e3,
            seen.most.process,
            seen.most.metal,
            after.process,
            after.metal,
        );
    }
}
