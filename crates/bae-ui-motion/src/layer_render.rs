//! Some layers of a comp rendered to a file of their own, with their
//! transparency: what a timeline for another application needs
//! (`bae_interop_edit::from_comp`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bae_interop_edit::Render;
use bae_model::{AuthorId, Op, Stage, Time, Value};
use bae_motion::query;
use bae_render::export::{AudioOutput, ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::{AnimEvaluator, RenderPurpose, RenderRequest, Renderer};
use bae_ui::{PanelContext, tr};

/// What rendering needs of the application, gathered on the UI thread.
pub(crate) struct LayerRenderer {
    renderer: Arc<Mutex<Renderer>>,
    sources: Option<crate::gpu_preview::PreviewSources>,
    effects: Option<crate::gpu_preview::PreviewEffects>,
    project: Option<PathBuf>,
}

/// The movie format with transparency this system writes.
pub(crate) fn movie_format() -> ExportFormat {
    if crate::render_queue::format_available(ExportFormat::ProRes4444) {
        ExportFormat::ProRes4444
    } else {
        ExportFormat::QuickTimeAnimation
    }
}

/// About how many bytes `r` takes.
pub(crate) fn size_of(r: &Render, stage: &Stage) -> u64 {
    let Some(info) = query::comp_info(stage, &r.comp) else {
        return 0;
    };
    let pixels = u64::from(info.width) * u64::from(info.height);
    if r.still {
        return pixels * 4;
    }
    let frames = info.frame_rate.time_to_frame(r.to - r.from).max(1) as u64;
    // ProRes 4444 with alpha: about 330 Mbit/s for 1080p30. Animation packs
    // flat pictures well and movies hardly at all.
    let tenths = match movie_format() {
        ExportFormat::ProRes4444 => 7,
        _ => 20,
    };
    pixels * frames * tenths / 10
}

/// An error when the disk of `dir` has no room for `bytes`.
pub(crate) fn room_for(dir: &Path, bytes: u64) -> Result<(), String> {
    // Left over for everything else that is running.
    const SPARE: u64 = 1 << 30;
    let free = bae_platform::disk::available_bytes(dir);
    if free.is_none_or(|free| free > bytes.saturating_add(SPARE)) {
        return Ok(());
    }
    let gb = |b: u64| format!("{:.1}", b as f64 / 1e9);
    Err(
        tr("The disk is too full: about {needed} GB are needed, {free} GB are free.")
            .replace("{needed}", &gb(bytes))
            .replace("{free}", &gb(free.unwrap_or(0))),
    )
}

impl LayerRenderer {
    pub(crate) fn new(cx: &PanelContext<'_>) -> Result<Self, String> {
        Ok(LayerRenderer {
            renderer: crate::vision_bake::renderer(cx)?,
            sources: cx.resources.get().cloned(),
            effects: cx.resources.get().cloned(),
            project: crate::common::project_place(cx.resources),
        })
    }

    /// Renders `r` of `stage` (a copy of the project, which is as it was
    /// afterwards) to `path`; `Ok(false)` when it was stopped. The file is
    /// written under another name and gets its own once it is whole.
    pub(crate) fn render(
        &self,
        stage: &mut Stage,
        r: &Render,
        path: &Path,
        stop: &Arc<AtomicBool>,
        frame_done: &mut dyn FnMut(),
    ) -> Result<bool, String> {
        let author = AuthorId::system();
        let hidden = only(stage, r).map_err(|e| e.to_string())?;
        let depth = crate::project::render_depth(stage);
        let result = self.write(stage, r, path, depth, stop, frame_done);
        if hidden {
            let _ = stage.undo(&author);
        }
        result
    }

    fn write(
        &self,
        stage: &Stage,
        r: &Render,
        path: &Path,
        depth: bae_render::BitDepth,
        stop: &Arc<AtomicBool>,
        frame_done: &mut dyn FnMut(),
    ) -> Result<bool, String> {
        let gone = || format!("{}: gone", r.comp);
        let info = query::comp_info(stage, &r.comp).ok_or_else(gone)?;
        let rate = info.frame_rate;
        let first = rate.time_to_frame(r.from);
        let last = if r.still {
            first
        } else {
            (rate.time_to_frame(r.to) - 1).max(first)
        };
        let frames = first..=last;
        let times: Vec<(Option<i64>, Time)> =
            frames.map(|f| (Some(f), rate.frame_to_time(f))).collect();
        let request = RenderRequest {
            purpose: RenderPurpose::Final,
            depth,
            ..RenderRequest::default()
        };
        let format = if r.still {
            ExportFormat::Png
        } else {
            movie_format()
        };
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let part = path.with_file_name(format!(".{stem}.part.{}", format.extension()));
        let mut settings = ExportSettings::new(format, &part);
        settings.audio.output = AudioOutput::Off;
        let mut renderer = self.renderer.lock().map_err(|e| e.to_string())?;
        for s in self.sources.iter() {
            for e in s.0.snapshot().iter() {
                renderer.providers_mut().register(e.item().clone());
            }
        }
        if let Some(effects) = &self.effects {
            renderer.sync_effects(&effects.0);
        }
        renderer.yield_to_ui(true);
        let assets = bae_render::AssetFiles::open(self.project.as_deref());
        let mut evaluator = AnimEvaluator::new(None).with_assets(assets);
        let job = ExportJob {
            stage,
            comp: &r.comp,
            times: &times,
            rate,
            request: &request,
            settings: &settings,
            encoders: None,
            preview: None,
        };
        let written = export_frames(&mut renderer, &mut evaluator, &job, Some(stop), &mut |_| {
            frame_done()
        });
        let whole = matches!(&written, Ok(report) if !report.stopped);
        if !whole || stop.load(Ordering::Acquire) {
            let _ = std::fs::remove_file(&part);
            return match written {
                Err(e) if !stop.load(Ordering::Acquire) => {
                    Err(crate::render_queue::failure_message(&e, tr))
                }
                _ => Ok(false),
            };
        }
        let moved = std::fs::rename(&part, path);
        moved.map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(true)
    }
}

/// Leaves only the layers of `r` on in its comp. (One of them that is off, a
/// matte, stays off.) It is written in the strongest sublayer, over what the
/// others say. Whether anything changed.
fn only(stage: &mut Stage, r: &Render) -> bae_model::Result<bool> {
    let layers = stage.children(&r.comp.child("layers")?);
    let set = |path: bae_model::PrimPath, attr: &str| Op::SetValue {
        path,
        attr: attr.to_owned(),
        value: Some(Value::Bool(false)),
    };
    let mut ops = Vec::new();
    for l in layers {
        let on = |attr: &str, usual: bool| {
            let own = stage.prim(&l).and_then(|v| v.value(attr)?.as_bool());
            own.unwrap_or(usual)
        };
        if on("solo", false) {
            ops.push(set(l.clone(), "solo"));
        }
        if !r.layers.contains(&l) && on("enabled", true) {
            ops.push(set(l, "enabled"));
        }
    }
    let changes = !ops.is_empty();
    let before = stage.edit_target().clone();
    if let Some(strongest) = stage.layer_stack().first().cloned() {
        stage.set_edit_target(&strongest)?;
    }
    let done = stage.transact(&AuthorId::system(), "Render", |tx| {
        ops.into_iter().try_for_each(|op| {
            tx.ensure_spec(op.path())?;
            tx.apply(op)
        })
    });
    stage.set_edit_target(&before)?;
    done?;
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{FrameRate, PrimPath, Project};

    /// Only the layers asked for are in the file, with what is not covered
    /// left transparent; a layer that is off stays off. The project copy is
    /// as it was afterwards, and nothing else is left in the folder.
    #[test]
    fn renders_the_layers_and_no_others() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut b = bae_render::fixture::SceneBuilder::new();
        let project = b.prim("/project", "Project").unwrap();
        b.set(&project, "bit_depth", Value::Enum("8".into()))
            .unwrap();
        let comp = b
            .comp("main", 64, 32, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let mut solid = |id: &str, color: [f64; 4], x: f64| {
            b.solid_layer(&comp, id, color, [16, 32], [x, 0.0]).unwrap()
        };
        let red = solid("red", [1.0, 0.0, 0.0, 1.0], 0.0);
        let green = solid("green", [0.0, 1.0, 0.0, 1.0], 16.0);
        let off = solid("off", [0.0, 0.0, 1.0, 1.0], 32.0);
        b.set(&off, "enabled", Value::Bool(false)).unwrap();
        let mut stage = Project::from_stage(b.into_stage()).stage;
        // Somebody else's sublayer, which counts more, says the green one is on.
        let root = stage.edit_target().clone();
        let theirs = bae_model::SublayerId::new("agent/other").unwrap();
        stage.create_sublayer(theirs.clone(), 0).unwrap();
        stage.set_edit_target(&theirs).unwrap();
        let on = Op::SetValue {
            path: green.clone(),
            attr: "enabled".into(),
            value: Some(Value::Bool(true)),
        };
        let author = AuthorId::system();
        let write = |tx: &mut bae_model::Transaction<'_>| {
            tx.ensure_spec(&green)?;
            tx.apply(on)
        };
        stage.transact(&author, "theirs", write).unwrap();
        stage.set_edit_target(&root).unwrap();
        let enabled = |stage: &Stage, p: &PrimPath| {
            let v = stage.prim(p).and_then(|v| v.value("enabled")?.as_bool());
            v.unwrap_or(true)
        };
        let layers = LayerRenderer {
            renderer: Arc::new(Mutex::new(Renderer::new(gpu))),
            sources: None,
            effects: None,
            project: None,
        };
        let folder = tempfile::tempdir().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let mut r = Render {
            comp: comp.clone(),
            layers: vec![red.clone(), off.clone()],
            from: FrameRate::FPS_30.frame_to_time(3),
            to: FrameRate::FPS_30.frame_to_time(9),
            still: true,
            source: 0,
        };
        let still = folder.path().join("a.png");
        let mut frames = 0;
        let mut count = || frames += 1;
        let done = layers.render(&mut stage, &r, &still, &stop, &mut count);
        assert_eq!((done, frames), (Ok(true), 1));
        let mut png = png::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(&still).unwrap(),
        ))
        .read_info()
        .unwrap();
        let mut pixels = vec![0; png.output_buffer_size().unwrap()];
        let info = png.next_frame(&mut pixels).unwrap();
        assert_eq!((info.width, info.height), (64, 32));
        let at = |x: usize| {
            let i = (16 * 64 + x) * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        assert_eq!(at(8), [255, 0, 0, 255]);
        assert_eq!(
            (at(24)[3], at(40)[3]),
            (0, 0),
            "green, and the one that is off"
        );
        assert!(enabled(&stage, &green) && enabled(&stage, &red) && !enabled(&stage, &off));
        // A movie of the six frames.
        r.still = false;
        let format = movie_format();
        let movie = folder.path().join(format!("a.{}", format.extension()));
        let mut frames = 0;
        let mut count = || frames += 1;
        let done = layers.render(&mut stage, &r, &movie, &stop, &mut count);
        assert_eq!((done, frames), (Ok(true), 6));
        // Stopped: no file, and no half of one.
        stop.store(true, Ordering::Release);
        let other = movie.with_file_name("b.mov");
        let done = layers.render(&mut stage, &r, &other, &stop, &mut || {});
        assert_eq!(done, Ok(false));
        let mut left: Vec<_> = std::fs::read_dir(folder.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        left.sort();
        assert_eq!(left, [movie, still]);
    }

    #[test]
    fn a_full_disk_is_said_before_anything_is_rendered() {
        let folder = std::env::temp_dir();
        assert!(room_for(&folder, 0).is_ok());
        let said = room_for(&folder, u64::MAX / 2).unwrap_err();
        assert!(said.contains("GB"), "{said}");
    }
}
