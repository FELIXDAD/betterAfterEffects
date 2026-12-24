//! Measures the preview in the real window (docs/perf.md, 十路 4K 素材):
//! `BAE_PLAY_REPORT=<seconds>` presses Space, prints what the window got to
//! show and quits. It plays the first comp of the project given on the command
//! line whose name contains `BAE_PLAY_COMP`, or, with
//! `BAE_PLAY_FOOTAGE=<folder>`, a 4K comp of `BAE_PLAY_FPS` (240) with the
//! first `BAE_PLAY_STREAMS` (10) movies of that folder side by side.

use bae_model::ColdSort as _;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bae_media::MediaLibrary;
use bae_media::timing::{self, Totals};
use bae_model::PrimPath;
use bae_motion::query;
use bae_ui::Invocation;
use bae_ui_motion::SharedSession;
use serde_json::{Value, json};

use crate::document::{Document, Outcome};

/// Startup work (plugins, shaders, the first picture) is over by then.
const SETTLE: Duration = Duration::from_secs(5);

pub(super) struct PlayReport {
    seconds: f64,
    comp: Option<PrimPath>,
    opened: Instant,
    playing: Option<Playing>,
}

struct Playing {
    since: Instant,
    before: Totals,
    /// When each new picture reached the window, and its frame counted from
    /// the first one.
    shown: Vec<(f64, u64)>,
    most_decoders: usize,
    most_memory: u64,
}

pub(super) enum Next {
    /// Look again after the next frame.
    Wait,
    Press(Invocation),
    Done(String),
}

fn number(name: &str) -> Option<f64> {
    std::env::var(name).ok()?.parse().ok()
}

impl PlayReport {
    pub(super) fn from_env() -> Option<Self> {
        Some(PlayReport {
            seconds: number("BAE_PLAY_REPORT")?,
            comp: None,
            opened: Instant::now(),
            playing: None,
        })
    }

    /// After every frame of the window.
    pub(super) fn next(
        &mut self,
        document: &mut Document,
        session: &SharedSession,
        media: Option<&MediaLibrary>,
    ) -> Next {
        let Some(comp) = self.comp.clone() else {
            let comp = match std::env::var_os("BAE_PLAY_FOOTAGE") {
                Some(folder) => match build(document, folder.into()) {
                    Ok(comp) => Some(comp),
                    Err(error) => return Next::Done(format!("play report: {error}")),
                },
                None => named(document),
            };
            if let Some(comp) = comp {
                session.lock().open_comp(&comp);
                self.comp = Some(comp);
                self.opened = Instant::now();
            }
            return Next::Wait;
        };
        let Some(playing) = &mut self.playing else {
            if self.opened.elapsed() < SETTLE {
                return Next::Wait;
            }
            self.playing = Some(Playing {
                since: Instant::now(),
                before: timing::totals(),
                shown: Vec::new(),
                most_decoders: 0,
                most_memory: 0,
            });
            return Next::Press(Invocation::new("motion.play"));
        };
        let at = playing.since.elapsed().as_secs_f64();
        let pictures = session.lock().preview_pictures();
        if let Some(count) = pictures
            && playing.shown.last().is_none_or(|(_, last)| *last < count)
            && count > 0
        {
            playing.shown.push((at, count));
        }
        let decoders = media.map_or(0, |media| media.decoders().0);
        playing.most_decoders = playing.most_decoders.max(decoders);
        let memory = bae_media::memory::gpu_memory().map_or(0, |m| m.used);
        playing.most_memory = playing.most_memory.max(memory);
        // The end of the comp stops it, or starts the next pass.
        let ended = at > 1.0 && pictures.is_none();
        if at < self.seconds && !ended {
            return Next::Wait;
        }
        let fps = query::comp_info(document.stage(), &comp).map_or(0.0, |c| c.frame_rate.as_f64());
        Next::Done(playing.report(at, fps, decoders))
    }
}

impl Playing {
    fn report(&self, seconds: f64, fps: f64, decoders: usize) -> String {
        let mut out = String::new();
        let last = self.shown.last().map_or(0, |s| s.1);
        let gap = |from: f64| {
            let shown = self.shown.iter().filter(|s| s.0 >= from);
            let at: Vec<f64> = shown.map(|s| s.0).collect();
            let gaps = at.windows(2).map(|w| w[1] - w[0]);
            gaps.fold(0.0, f64::max) * 1e3
        };
        let _ = writeln!(
            out,
            "play report: {:.1} pictures/s for {seconds:.1} s of a {fps:.2} fps comp, speed {:.2}; first after {:.0} ms, longest gap {:.0} ms, {:.0} ms after the first 2 s",
            self.shown.len() as f64 / seconds,
            last as f64 / fps.max(1.0) / seconds,
            self.shown.first().map_or(f64::NAN, |s| s.0 * 1e3),
            gap(0.0),
            gap(2.0),
        );
        let each: Vec<String> = (0..seconds as usize)
            .map(|second| {
                let within = |s: &&(f64, u64)| s.0 as usize == second;
                self.shown.iter().filter(within).count().to_string()
            })
            .collect();
        let _ = writeln!(out, "pictures in each second: {}", each.join(" "));
        let t = timing::totals().since(&self.before);
        let ms = |s: timing::StageTime| s.mean().as_secs_f64() * 1e3;
        let _ = writeln!(
            out,
            "decoders: {decoders} open at the end, {} at most, {} opened, {} seeks; {:.0} frames/s decoded ({:.1} ms each), {} more passed; {} waits of {:.1} ms; GPU memory {} MiB at most",
            self.most_decoders,
            t.opened,
            t.seeks,
            t.stages[0].count as f64 / seconds,
            ms(t.stages[0]),
            t.passed,
            t.waits.count,
            ms(t.waits),
            self.most_memory >> 20,
        );
        out
    }
}

fn named(document: &Document) -> Option<PrimPath> {
    let name = std::env::var("BAE_PLAY_COMP").unwrap_or_default();
    let stage = document.stage();
    query::comps(stage)
        .into_iter()
        .find(|c| query::comp_info(stage, c).is_some_and(|c| c.name.contains(&name)))
}

/// The movies of `folder` in a new comp, each in a cell of its own.
fn build(document: &mut Document, folder: PathBuf) -> Result<PrimPath, String> {
    let fps = number("BAE_PLAY_FPS").unwrap_or(240.0);
    let count = number("BAE_PLAY_STREAMS").unwrap_or(10.0) as usize;
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            ["mp4", "mov", "mxf"].contains(&extension.to_ascii_lowercase().as_str())
        })
        .collect();
    files.cold_sort();
    files.truncate(count);
    let mut run = |id: &str, params: Value| {
        let (outcome, output) = document.run_with_output(&Invocation::with_params(id, params));
        match outcome {
            Outcome::Changed => Ok(output),
            outcome => Err(format!("{id}: {outcome:?}")),
        }
    };
    let probed = bae_ui_motion::import::probe(&files, &Default::default());
    let items = run("item.import", json!({ "files": probed.files }))?;
    let items = items["items"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        return Err(format!("no movies in {}", folder.display()));
    }
    let duration = bae_model::Time::from_seconds(60.0);
    let comp = run(
        "comp.create",
        json!({"name": "Play", "width": 3840, "height": 2160, "fps": fps, "duration": duration}),
    )?;
    let comp = comp["path"].clone();
    let columns = (items.len() as f64).sqrt().ceil() as usize;
    let rows = items.len().div_ceil(columns);
    for (i, item) in items.iter().enumerate() {
        let layer = run(
            "layer.create",
            json!({"comp": comp, "kind": "footage", "source": item}),
        )?;
        let x = 3840.0 * ((i % columns) as f64 + 0.5) / columns as f64;
        let y = 2160.0 * ((i / columns) as f64 + 0.5) / rows as f64;
        let scale = 100.0 / columns.max(rows) as f64;
        for (attr, value) in [
            ("transform:position", [x, y, 0.0]),
            ("transform:scale", [scale, scale, 100.0]),
        ] {
            run(
                "attr.set",
                json!({"path": layer["path"], "attr": attr,
                    "value": {"type": "vec3", "value": value}}),
            )?;
        }
    }
    let path = comp.as_str().unwrap_or_default();
    PrimPath::new(path).map_err(|e| format!("{path}: {e}"))
}
