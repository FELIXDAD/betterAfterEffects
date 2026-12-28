//! Composition ▸ Save Frame As ▸ Photoshop Layers… (Photoshop 图层...): the
//! current frame as a layered PSD, like AE 26. The save panel ("Save Layered
//! File As...") suggests "<comp>.psd"; then a worker renders every layer that
//! is active at the current time on its own (with its masks, effects and
//! track matte, at full opacity, Normal mode) over a transparent background,
//! crops it to its pixels and writes `bae_interop_psd::export`: opacity and
//! blend mode on the layer record, the Video switch as the eye, pre-comps
//! (five levels deep) as closed groups, adjustment and guide layers empty,
//! cameras, lights, audio and inactive layers left out, and the flattened
//! frame as the merged image, at the project's colour depth (8, 16 or 32
//! bits). A progress window with Cancel shows while it runs. Track mattes and
//! AE-only blend modes end with AE's warning.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bae_anim::{EvaluatedComp, EvaluatedLayer, Evaluator, LayerSource};
use bae_interop_psd::export::{self, Depth, Format, Node, Pixels, Raster};
use bae_model::{LayerKind, PrimPath, Stage, Time};
use bae_motion::query::{self, CompInfo};
use bae_render::{
    AnimEvaluator, ExportReadback, OutputAlpha, ReadbackFormat, RenderPurpose, RenderRequest,
    Renderer,
};
use bae_ui::dialog::{self, Outcome};
use bae_ui::files::{SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use egui::Id;

pub(crate) const ACTION: &str = "motion.comp.save_frame_as_photoshop_layers";

/// AE nests pre-comps as groups this many levels deep.
const MAX_DEPTH: usize = 5;

const NO_LAYERS: &str =
    "Cannot save a layered file because there are no active video layers at the current time.";
const NOT_IN_PHOTOSHOP: &str = "This composition contains track mattes or blending modes which are not available in Photoshop. Some blending modes have been converted to the closest equivalent Photoshop blending mode.";

/// AE 26 zh_CN (`$$$/AE/Photoshop_3_0_Export/LStr/…`,
/// `$$$/AE/SaveAsPSDLayers/…`).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Photoshop Layers", "Photoshop 图层"),
    ("Save Layered File As...", "将分层文件另存为..."),
    ("Saving As Photoshop layers...", "另存为 Photoshop 图层..."),
    (
        NO_LAYERS,
        "无法保存分层文件，因为当前时间没有活动的视频图层。",
    ),
    (
        NOT_IN_PHOTOSHOP,
        "该合成包含 Photoshop 中不可用的轨道遮罩或混合模式。部分混合模式已转换为最接近的等效 Photoshop 混合模式。",
    ),
    ("Error Writing Photoshop file", "写入 Photoshop 文件时出错"),
];

/// A PSD layer still to render: the layer indices from the comp down through
/// its pre-comps.
#[derive(Clone, Debug, PartialEq)]
enum Planned {
    Layer {
        name: String,
        path: Vec<usize>,
        opacity: f64,
        blend: String,
        visible: bool,
        /// Written without pixels (adjustment layers).
        empty: bool,
    },
    Group {
        name: String,
        opacity: f64,
        blend: String,
        visible: bool,
        children: Vec<Planned>,
    },
}

/// Layers that become PSD layers: active visual layers (AE leaves out
/// cameras, lights, audio and layers outside their in/out points).
fn takes_part(l: &EvaluatedLayer) -> bool {
    if !l.active
        || matches!(
            l.kind,
            LayerKind::Camera | LayerKind::Light | LayerKind::Audio
        )
    {
        return false;
    }
    match &l.source {
        LayerSource::Asset { info, .. } => info.has_video || info.kind == "solid",
        _ => true,
    }
}

fn plan(stage: &Stage, comp: &EvaluatedComp, prefix: &[usize], depth: usize) -> Vec<Planned> {
    comp.layers
        .iter()
        .enumerate()
        .filter(|(_, l)| takes_part(l))
        .map(|(i, l)| {
            let mut path = prefix.to_vec();
            path.push(i);
            let name = query::display_name_of(stage, &l.path);
            let adjustment = l.switches.adjustment || l.kind == LayerKind::Adjustment;
            match &l.source {
                LayerSource::Comp {
                    nested: Some(inner),
                    ..
                } if depth < MAX_DEPTH && !adjustment => Planned::Group {
                    name,
                    opacity: l.opacity,
                    blend: l.blend_mode.to_string(),
                    visible: l.switches.enabled,
                    children: plan(stage, inner, &path, depth + 1),
                },
                _ => Planned::Layer {
                    name,
                    path,
                    opacity: l.opacity,
                    blend: l.blend_mode.to_string(),
                    visible: l.switches.enabled,
                    empty: adjustment,
                },
            }
        })
        .collect()
}

/// Whether AE warns that Photoshop lacks something: a track matte or an
/// AE-only blend mode among the saved layers.
fn needs_warning(comp: &EvaluatedComp, planned: &[Planned]) -> bool {
    planned.iter().any(|p| match p {
        Planned::Layer { path, blend, .. } => {
            !export::photoshop_blend(blend).1
                || layer_at(comp, path).is_some_and(|l| l.track_matte_layer.is_some())
        }
        Planned::Group {
            blend, children, ..
        } => !export::photoshop_blend(blend).1 || needs_warning(comp, children),
    })
}

fn layer_at<'a>(comp: &'a EvaluatedComp, path: &[usize]) -> Option<&'a EvaluatedLayer> {
    let (&i, rest) = path.split_first()?;
    let l = comp.layers.get(i)?;
    if rest.is_empty() {
        return Some(l);
    }
    match &l.source {
        LayerSource::Comp {
            nested: Some(inner),
            ..
        } => layer_at(inner, rest),
        _ => None,
    }
}

/// `comp` drawing only the layer at `path`, at full opacity in Normal mode
/// over a transparent background; the pre-comps on the way contribute just
/// their transforms.
fn isolate(comp: &EvaluatedComp, path: &[usize]) -> EvaluatedComp {
    fn only(comp: &mut EvaluatedComp, path: &[usize]) {
        let Some((&i, rest)) = path.split_first() else {
            return;
        };
        for (j, l) in comp.layers.iter_mut().enumerate() {
            l.switches.solo = false;
            if j != i && !matches!(l.kind, LayerKind::Camera | LayerKind::Light) {
                l.visible = false;
            }
        }
        let Some(l) = comp.layers.get_mut(i) else {
            return;
        };
        l.visible = true;
        l.opacity = 1.0;
        l.blend_mode = "normal".into();
        if !rest.is_empty() {
            l.masks.clear();
            l.effects.clear();
            l.layer_styles = None;
            l.track_matte = Default::default();
            l.track_matte_layer = None;
            if let LayerSource::Comp {
                nested: Some(inner),
                ..
            } = &mut l.source
            {
                only(inner, rest);
            }
        }
    }
    let mut out = comp.clone();
    out.bg_color = [0.0; 4];
    only(&mut out, path);
    out
}

fn leaves(planned: &[Planned]) -> usize {
    planned
        .iter()
        .map(|p| match p {
            Planned::Layer { .. } => 1,
            Planned::Group { children, .. } => leaves(children),
        })
        .sum()
}

/// What the worker reports.
enum Update {
    Layer(usize),
    End(Result<bool, String>),
}

/// A rendered frame, straight colour: 8-bit for 8-bit files, float for
/// deeper ones.
enum Rendered {
    Rgba8(Vec<u8>),
    RgbaF32(Vec<f32>),
}

impl Rendered {
    fn pixels(&self) -> Pixels<'_> {
        match self {
            Rendered::Rgba8(v) => Pixels::Rgba8(v),
            Rendered::RgbaF32(v) => Pixels::RgbaF32(v),
        }
    }
}

/// Renders frames of one comp at full resolution.
struct Frames<'a> {
    stage: &'a Stage,
    renderer: &'a mut Renderer,
    anim: AnimEvaluator,
    format: Format,
    readback: Option<ExportReadback>,
    stop: &'a AtomicBool,
}

impl Frames<'_> {
    fn render(&mut self, comp: &EvaluatedComp) -> Result<Rendered, String> {
        let rc = self
            .anim
            .convert(self.stage, comp, 0)
            .map_err(|e| e.to_string())?;
        let mut samples = bae_render::eval::EvaluatorFrames {
            stage: self.stage,
            evaluator: &mut self.anim,
        };
        let frame = loop {
            if self.stop.load(Ordering::Acquire) {
                return Err(String::new());
            }
            let out = self
                .renderer
                .render_frame_with(&rc, &RenderRequest::full(), Some(&mut samples))
                .map_err(|e| e.to_string())?;
            if !out.incomplete {
                break out;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        if self.format.depth == Depth::Bits8 {
            let pixels = self
                .renderer
                .read_rgba8(&frame, OutputAlpha::Straight)
                .map_err(|e| e.to_string())?;
            return Ok(Rendered::Rgba8(pixels.data));
        }
        let readback = self
            .readback
            .get_or_insert_with(|| ExportReadback::new(self.renderer.gpu().clone(), 1));
        readback
            .submit(
                self.renderer,
                &frame,
                OutputAlpha::Straight,
                ReadbackFormat::Rgba32Float,
                0,
            )
            .map_err(|e| e.to_string())?;
        let read = readback
            .wait_next()
            .ok_or("no frame read back")?
            .map_err(|e| e.to_string())?;
        Ok(Rendered::RgbaF32(
            read.data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_ne_bytes(*b))
                .collect(),
        ))
    }
}

/// How the project's frames are written: its colour depth, and at 32 bits
/// whether its working space is linearized.
fn format_of(stage: &Stage) -> Format {
    let linear = PrimPath::new("/project")
        .ok()
        .and_then(|p| stage.prim(&p))
        .and_then(|v| query::static_value(&v, "linearize"))
        .is_some_and(|v| v == bae_model::Value::Bool(true));
    Format {
        depth: Depth::from_project(&crate::project::project_depth(stage)),
        linear,
    }
}

/// The PSD of `comp` at `time`, and whether AE would warn about it. `Ok(None)`
/// when no layer is active then.
fn export_frame(
    stage: &Stage,
    (renderer, footage): (&mut Renderer, bae_render::AssetFiles),
    comp: &PrimPath,
    time: Time,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(usize),
) -> Result<Option<(Vec<u8>, bool)>, String> {
    let evaluated = Evaluator::new()
        .evaluate_comp(stage, comp, time)
        .map_err(|e| e.to_string())?;
    let planned = plan(stage, &evaluated, &[], 1);
    if planned.is_empty() {
        return Ok(None);
    }
    let warn = needs_warning(&evaluated, &planned);
    let format = format_of(stage);
    let mut frames = Frames {
        stage,
        renderer,
        anim: AnimEvaluator::new(None)
            .with_assets(footage)
            .with_purpose(RenderPurpose::Final),
        format,
        readback: None,
        stop,
    };
    let (w, h) = (evaluated.width, evaluated.height);
    let mut done = 0;
    let layers = render_nodes(&evaluated, &planned, &mut frames, &mut |_| {
        done += 1;
        progress(done);
    })?;
    let mut flat = evaluated.clone();
    flat.bg_color = [0.0; 4];
    let merged = frames.render(&flat)?;
    let bytes = export::write_layered(w, h, format, &layers, merged.pixels())?;
    Ok(Some((bytes, warn)))
}

fn render_nodes(
    comp: &EvaluatedComp,
    planned: &[Planned],
    frames: &mut Frames<'_>,
    progress: &mut dyn FnMut(()),
) -> Result<Vec<Node>, String> {
    let mut out = Vec::with_capacity(planned.len());
    for p in planned {
        out.push(match p {
            Planned::Layer {
                name,
                path,
                opacity,
                blend,
                visible,
                empty,
            } => {
                let raster = if *empty {
                    Raster::empty()
                } else {
                    let rendered = frames.render(&isolate(comp, path))?;
                    Raster::crop(rendered.pixels(), comp.width, comp.height, frames.format)?
                };
                progress(());
                Node::Layer {
                    name: name.clone(),
                    raster,
                    opacity: *opacity,
                    blend: blend.clone(),
                    visible: *visible,
                }
            }
            Planned::Group {
                name,
                opacity,
                blend,
                visible,
                children,
            } => Node::Group {
                name: name.clone(),
                opacity: *opacity,
                blend: blend.clone(),
                visible: *visible,
                children: render_nodes(comp, children, frames, progress)?,
            },
        });
    }
    Ok(out)
}

/// The progress window while the worker runs.
pub struct Progress {
    updates: mpsc::Receiver<Update>,
    stop: Arc<AtomicBool>,
    done: usize,
    total: usize,
}

impl std::fmt::Debug for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Progress")
            .field("done", &self.done)
            .field("total", &self.total)
            .finish_non_exhaustive()
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The open progress window (shared so the dialog can be cloned).
#[derive(Clone, Debug)]
pub struct PhotoshopLayersDialog(Arc<Mutex<Progress>>);

impl PhotoshopLayersDialog {
    pub(crate) fn ui(&self, ctx: &egui::Context, cx: &PanelContext<'_>) -> bool {
        let mut job = self.0.lock().unwrap();
        loop {
            match job.updates.try_recv() {
                Ok(Update::Layer(n)) => job.done = n,
                Ok(Update::End(result)) => {
                    match result {
                        Ok(true) => super::alert(
                            cx,
                            tr("Photoshop Layers"),
                            tr(NOT_IN_PHOTOSHOP).to_owned(),
                        ),
                        Ok(false) => {}
                        Err(e) if e.is_empty() => {}
                        Err(e) => super::alert(
                            cx,
                            tr("Photoshop Layers"),
                            format!("{}\n{e}", tr("Error Writing Photoshop file")),
                        ),
                    }
                    return false;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return false,
            }
        }
        let id = Id::new("bae-ui-motion.photoshop-layers-progress");
        let fraction = job.done as f32 / job.total.max(1) as f32;
        let shown = dialog::window(ctx, id, tr("Saving As Photoshop layers..."), |ui| {
            ui.set_min_width(320.0);
            ui.add(egui::ProgressBar::new(fraction));
            ui.horizontal(|ui| {
                if ui.button(tr("Cancel")).clicked() {
                    Outcome::Cancel
                } else {
                    Outcome::None
                }
            })
            .inner
        });
        if matches!(shown, Some(Outcome::Cancel)) {
            job.stop.store(true, Ordering::Release);
            return false;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        true
    }
}

/// Where the last layered file went (the save panel starts there).
static LAST_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The menu command.
pub(crate) fn run(cx: &PanelContext<'_>) {
    let session = crate::common::session(cx.resources);
    let Some(info) = crate::common::active_comp(cx.stage, &session) else {
        return;
    };
    let time = session.lock().time(&info.path);
    if !has_active_layers(cx.stage, &info, time) {
        super::alert(cx, tr("Photoshop Layers"), tr(NO_LAYERS).to_owned());
        return;
    }
    let dir = LAST_DIR
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_else(crate::render_queue::default_output_dir);
    let request = SaveRequest {
        title: tr("Save Layered File As...").to_owned(),
        filters: vec![("Photoshop".to_owned(), vec!["psd".to_owned()])],
        directory: Some(dir),
        file_name: format!("{}.psd", info.name.replace(['/', '\\', ':'], "_")),
    };
    let Some(mut path) = SharedFilePicker::save(cx.resources, &request) else {
        return;
    };
    if path.extension().is_none() {
        path.set_extension("psd");
    }
    if let Some(parent) = path.parent() {
        *LAST_DIR.lock().unwrap() = Some(parent.to_owned());
    }
    match start(cx, &info, time, path) {
        Ok(progress) => super::open(cx.resources, super::Dialog::PhotoshopLayers(progress)),
        Err(e) => super::alert(cx, tr("Photoshop Layers"), e),
    }
}

fn has_active_layers(stage: &Stage, info: &CompInfo, time: Time) -> bool {
    Evaluator::new()
        .evaluate_comp(stage, &info.path, time)
        .is_ok_and(|c| c.layers.iter().any(takes_part))
}

fn start(
    cx: &PanelContext<'_>,
    info: &CompInfo,
    time: Time,
    path: PathBuf,
) -> Result<PhotoshopLayersDialog, String> {
    let renderer = crate::vision_bake::renderer(cx)?;
    let sources = cx
        .resources
        .get::<crate::gpu_preview::PreviewSources>()
        .cloned();
    let effects = cx
        .resources
        .get::<crate::gpu_preview::PreviewEffects>()
        .cloned();
    let project = crate::common::project_place(cx.resources);
    let snapshot = cx.stage.snapshot_reader();
    let total = Evaluator::new()
        .evaluate_comp(cx.stage, &info.path, time)
        .map(|c| leaves(&plan(cx.stage, &c, &[], 1)))
        .unwrap_or(0);
    let comp = info.path.clone();
    let (tx, updates) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let progress = Progress {
        updates,
        stop: stop.clone(),
        done: 0,
        total,
    };
    std::thread::Builder::new()
        .name("photoshop-layers".into())
        .spawn(move || {
            bae_gpu::warm_up::lower_priority();
            let run = || -> Result<bool, String> {
                let stage = snapshot().map_err(|e| e.to_string())?;
                let mut renderer = renderer.lock().map_err(|e| e.to_string())?;
                if let Some(sources) = sources {
                    for e in sources.0.snapshot().iter() {
                        renderer.providers_mut().register(e.item().clone());
                    }
                }
                if let Some(effects) = effects {
                    renderer.sync_effects(&effects.0);
                }
                let footage = bae_render::AssetFiles::open(project.as_deref());
                let drawing = (&mut *renderer, footage);
                let Some((bytes, warn)) =
                    export_frame(&stage, drawing, &comp, time, &stop, &mut |n| {
                        let _ = tx.send(Update::Layer(n));
                    })?
                else {
                    return Err(tr(NO_LAYERS).to_owned());
                };
                write(&path, &bytes)?;
                Ok(warn)
            };
            let _ = tx.send(Update::End(run()));
        })
        .map_err(|e| e.to_string())?;
    Ok(PhotoshopLayersDialog(Arc::new(Mutex::new(progress))))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_interop_psd::format::{BlendMode, PsdFile};
    use bae_model::{FrameRate, Project, Value};

    /// AE 26's layered file for a comp with a half-transparent Multiply solid,
    /// a hidden layer, an adjustment layer, a layer that starts later and a
    /// pre-comp: one layer per active layer, cropped to its pixels, straight
    /// colour, opacity and mode on the record, hidden layers kept with the eye
    /// off, the pre-comp as a closed group, the merged image matted on white.
    #[test]
    fn saves_the_frame_as_aes_layered_file() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut b = bae_render::fixture::SceneBuilder::new();
        // An 8 bpc project (AE's new projects are 16 bpc).
        let project = b.prim("/project", "Project").unwrap();
        b.set(&project, "bit_depth", Value::Enum("8".into()))
            .unwrap();
        let solid = |b: &mut bae_render::fixture::SceneBuilder,
                     comp: &PrimPath,
                     name: &str,
                     color: [f64; 3],
                     size: [u32; 2],
                     at: [f64; 2]| {
            let id = name.replace(' ', "_");
            let l = b
                .solid_layer(comp, &id, [color[0], color[1], color[2], 1.0], size, at)
                .unwrap();
            b.set(&l, "name", Value::String(name.into())).unwrap();
            l
        };
        let inner = b
            .comp("inner", 40, 20, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        solid(
            &mut b,
            &inner,
            "In B",
            [0.0, 1.0, 1.0],
            [4, 4],
            [30.0, 10.0],
        );
        solid(&mut b, &inner, "In A", [1.0, 1.0, 0.0], [4, 4], [2.0, 2.0]);
        let comp = b
            .comp("main", 40, 20, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let late = solid(&mut b, &comp, "Late", [1.0, 0.0, 1.0], [4, 4], [0.0, 0.0]);
        b.set(&late, "in_point", Value::Time(Time::from_seconds(0.5)))
            .unwrap();
        let adj = solid(&mut b, &comp, "Adj", [1.0, 1.0, 1.0], [40, 20], [0.0, 0.0]);
        b.set(&adj, "adjustment_layer", Value::Bool(true)).unwrap();
        let hidden = solid(
            &mut b,
            &comp,
            "Hidden",
            [0.0, 1.0, 0.0],
            [6, 6],
            [20.0, 2.0],
        );
        b.set(&hidden, "enabled", Value::Bool(false)).unwrap();
        let red = solid(
            &mut b,
            &comp,
            "Red Half",
            [1.0, 0.0, 0.0],
            [10, 10],
            [0.0, 0.0],
        );
        b.set(&red, "transform:opacity", Value::Float(50.0))
            .unwrap();
        b.set(&red, "blend_mode", Value::Enum("multiply".into()))
            .unwrap();
        let nested = b.layer(&comp, "Nested", "pre_comp", Some(&inner)).unwrap();
        b.set(
            &nested,
            "transform:anchor_point",
            Value::Vec3([20.0, 10.0, 0.0]),
        )
        .unwrap();
        b.set(
            &nested,
            "transform:position",
            Value::Vec3([20.0, 10.0, 0.0]),
        )
        .unwrap();
        let stage = Project::from_stage(b.into_stage()).stage;

        let mut renderer = Renderer::new(gpu);
        let stop = AtomicBool::new(false);
        let mut steps = Vec::new();
        let (bytes, warn) = export_frame(
            &stage,
            (&mut renderer, bae_render::AssetFiles::new(None)),
            &comp,
            Time::ZERO,
            &stop,
            &mut |n| steps.push(n),
        )
        .unwrap()
        .unwrap();
        assert!(!warn);
        assert_eq!(steps, [1, 2, 3, 4, 5]);
        let file = PsdFile::from_bytes(&bytes).unwrap();
        assert_eq!((file.header.width, file.header.height), (40, 20));
        let layers = file.layers();
        let names: Vec<String> = layers.iter().map(|l| l.name()).collect();
        // Bottom first; "Late" is not active at 0.
        assert_eq!(
            names,
            [
                "</Layer group>",
                "In A",
                "In B",
                "Nested",
                "Red Half",
                "Hidden",
                "Adj"
            ]
        );
        let rect = |i: usize| {
            let r = layers[i].rect;
            (r.left, r.top, r.right, r.bottom)
        };
        assert_eq!(rect(6), (0, 0, 0, 0), "adjustment layers have no pixels");
        assert_eq!(rect(5), (20, 2, 26, 8));
        assert!(layers[5].flags.hidden());
        assert_eq!(rect(4), (0, 0, 10, 10));
        assert_eq!(layers[4].opacity, 128);
        assert_eq!(layers[4].blend_mode, BlendMode::Multiply);
        assert_eq!(rect(1), (2, 2, 6, 6));
        assert_eq!(rect(2), (30, 10, 34, 14));
        let red = file.layer(4).unwrap().rgba8().unwrap();
        assert_eq!(
            &red.data[..4],
            &[255, 0, 0, 255],
            "straight colour, full alpha"
        );
        // The merged image (planar R, G, B, A) is matted on white like
        // Photoshop's: red at 50 % over nothing is (255, 127, 127, 128).
        let merged = file.decode_merged().unwrap();
        let n = 40 * 20;
        let at = |x: usize, y: usize| {
            let i = y * 40 + x;
            [
                merged[i],
                merged[n + i],
                merged[2 * n + i],
                merged[3 * n + i],
            ]
        };
        let px = at(8, 8);
        assert_eq!(px[0], 255);
        assert!(
            (127..=128).contains(&px[1]) && (127..=128).contains(&px[3]),
            "{px:?}"
        );
        assert_eq!(at(20, 15)[3], 0, "the background is transparent");
    }

    /// A 32 bpc project writes a 32-bit file of linear light, as AE 26:
    /// a (0.5, 0.25, 1) solid is stored as (0.5^2.4, 0.25^2.4, 1).
    #[test]
    fn deep_projects_write_deep_files() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut b = bae_render::fixture::SceneBuilder::new();
        let project = b.prim("/project", "Project").unwrap();
        b.set(&project, "bit_depth", Value::Enum("32".into()))
            .unwrap();
        let comp = b
            .comp("main", 8, 4, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        b.solid_layer(&comp, "Half", [0.5, 0.25, 1.0, 1.0], [4, 4], [0.0, 0.0])
            .unwrap();
        let stage = Project::from_stage(b.into_stage()).stage;
        let mut renderer = Renderer::new(gpu);
        let stop = AtomicBool::new(false);
        let (bytes, _) = export_frame(
            &stage,
            (&mut renderer, bae_render::AssetFiles::new(None)),
            &comp,
            Time::ZERO,
            &stop,
            &mut |_| {},
        )
        .unwrap()
        .unwrap();
        let file = PsdFile::from_bytes(&bytes).unwrap();
        assert_eq!(file.header.depth, 32);
        let r = file.layers()[0].rect;
        assert_eq!((r.left, r.top, r.right, r.bottom), (0, 0, 4, 4));
        let m = file.decode_merged().unwrap();
        let n = 8 * 4;
        let sample = |c: usize| f32::from_be_bytes(m[(c * n) * 4..][..4].try_into().unwrap());
        assert!((sample(0) - 0.5f32.powf(2.4)).abs() < 2e-3, "{}", sample(0));
        assert!(
            (sample(1) - 0.25f32.powf(2.4)).abs() < 2e-3,
            "{}",
            sample(1)
        );
        assert!((sample(3) - 1.0).abs() < 1e-6);
    }
}
