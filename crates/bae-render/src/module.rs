//! [`RenderModule`]: the renderer's app module. Implements `bae render`:
//!
//! ```text
//! bae render <PROJECT> --comp <PATH|NAME> [--frame N | --time S | --frames A-B|all]
//!            [-o FILE|PATTERN] [--format png|tiff|exr|h264|hevc|mov-h264|mov-hevc|mov-animation|prores|prores4444]
//!            [--compression LEVEL] [--bits 8|16|32] [--threads N]
//!            [--resolution full|half|third|quarter|N] [--depth 8|16|32]
//!            [--alpha straight|premultiplied|background] [--roi X,Y,W,H] [--json]
//! ```
//!
//! Without a window, on the shared GPU context; for CI, agents and render farms.
//! Sequences use the first run of `#` in the output file name for the frame
//! number (`out_####.png`, AE's `out_[####].png`).
//!
//! Export is pipelined ([`crate::export`]): the GPU renders frame N+1 while
//! frame N is read back asynchronously, and bae-media's sequence writer
//! compresses and writes files on every core behind a bounded queue. `--json`
//! reports where the time went (evaluation, rendering, readback, encoding,
//! writing) for comparisons (docs/perf.md).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_app::{AppBuilder, AppModule};
use bae_gpu::{GpuContext, GpuContextDescriptor};
use bae_model::{FrameRate, PrimPath, PrimType, Project, Stage, Time, Value};
use bae_platform::cli::{self, CliSubcommand};
use clap::{Arg, ArgAction, ArgMatches};

use crate::anim::AnimEvaluator;
use crate::assets::AssetFiles;
use crate::eval::sample;
use crate::export::{
    Encoders, ExportAlpha, ExportFormat, ExportJob, ExportSettings, ExportedFrame, export_frames,
};
use crate::geom::IRect;
use crate::renderer::{Renderer, RendererConfig};
use crate::request::{BitDepth, RenderPurpose, RenderRequest, Resolution};
use crate::source::SourceProvider;

/// Registers `bae render`. Layer source providers come from the app's
/// `Registry<dyn SourceProvider>` (register with
/// `app.register_arc::<dyn bae_render::SourceProvider>(id, provider)`), effects
/// from `Registry<dyn Effect>` (built-in effects and plugins).
#[derive(Debug, Default)]
pub struct RenderModule;

impl AppModule for RenderModule {
    fn name(&self) -> &str {
        "bae-render"
    }

    fn build(&self, app: &mut AppBuilder) {
        // The GPU module provides the context descriptor (and the placeholder).
        app.add_module(bae_gpu::GpuModule);
        #[cfg(all(target_os = "macos", feature = "media"))]
        if let Err(e) = app.register_arc::<dyn bae_gpu::WarmUp>(
            "bae.media.quicktime",
            std::sync::Arc::new(bae_media::apple::EncoderWarmUp),
        ) {
            tracing::warn!("QuickTime warm-up not registered: {e}");
        }
        #[cfg(feature = "media")]
        if let Err(e) = app.register_arc::<dyn bae_gpu::WarmUp>(
            "bae.media.psd",
            std::sync::Arc::new(bae_media::psd::Photoshop),
        ) {
            tracing::warn!("PSD decoder warm-up not registered: {e}");
        }
        #[cfg(all(windows, feature = "media"))]
        if let Err(e) = app.register_arc::<dyn bae_gpu::WarmUp>(
            "bae.media.windows.decoders",
            std::sync::Arc::new(bae_media::media_foundation::DecoderWarmUp),
        ) {
            tracing::warn!("Windows decoder warm-up not registered: {e}");
        }
        // The compositor's pipelines, compiled in the app's warm-up.
        for (id, task) in [
            (
                "bae.render.compositor.basic",
                crate::CompositorWarmUp::Basic,
            ),
            ("bae.render.compositor", crate::CompositorWarmUp::Full),
            (
                "bae.render.compositor.modes",
                crate::CompositorWarmUp::Modes,
            ),
        ] {
            if let Err(e) = app.register_arc::<dyn bae_gpu::WarmUp>(id, std::sync::Arc::new(task)) {
                tracing::warn!("compositor warm-up not registered: {e}");
            }
        }
        let registry = app.registry::<CliSubcommand>();
        let render = CliSubcommand::new(
            "render",
            "Render a composition without a window (PNG / TIFF / EXR sequences, movies)",
        )
        .with_args(args)
        .uses_plugins()
        .with_run(|ctx| {
            let desc = ctx
                .app
                .resource::<GpuContextDescriptor>()
                .cloned()
                .unwrap_or_default();
            #[cfg(feature = "media")]
            let media = ctx
                .app
                .resource::<std::sync::Arc<bae_media::MediaLibrary>>()
                .cloned();
            #[cfg(not(feature = "media"))]
            let media: Option<MediaHandle> = None;
            // Encoders registered by bae-media's module and plugins; the
            // built-in ones when none are.
            #[cfg(feature = "media")]
            let encoders = {
                let registry = ctx.app.registry::<dyn bae_media::EncoderFormat>();
                Some(bae_media::MediaEncoders::from_registry(&registry))
                    .filter(|e| e.iter().next().is_some())
            };
            #[cfg(not(feature = "media"))]
            let encoders: Option<Encoders> = None;
            // Layer source providers registered by other modules (05's shapes
            // and text, plugin generators).
            let providers: Vec<std::sync::Arc<dyn SourceProvider>> = ctx
                .app
                .registry::<dyn SourceProvider>()
                .snapshot()
                .iter()
                .map(|e| e.item().clone())
                .collect();
            // The app's wording for projects that do not open (same as
            // `bae export-json`) and its translations (#302).
            let wording = Wording {
                open_error: ctx.app.resource::<cli::ProjectOpenError>().cloned(),
                opener: ctx.app.resource::<ProjectOpener>().cloned(),
                fonts: ctx.app.resource::<FontCheck>().cloned(),
                translate: ctx
                    .app
                    .resource::<cli::Translator>()
                    .cloned()
                    .unwrap_or_default(),
            };
            // Effects (07's built-ins, plugin effects).
            let mut effects = crate::EffectLibrary::new();
            effects.sync(&ctx.app.registry::<dyn crate::Effect>());
            run(
                ctx.matches,
                move || GpuContext::new_headless(desc),
                media,
                encoders,
                &providers,
                effects,
                &wording,
            )
        });
        if let Err(error) = cli::implement(&registry, app.current_owner(), render) {
            tracing::warn!("render not registered: {error}");
        }
    }
}

fn args(cmd: clap::Command) -> clap::Command {
    cmd.arg(
        Arg::new("project")
            .value_name("PROJECT")
            .required(true)
            .value_parser(clap::value_parser!(PathBuf))
            .help("The project (.bae, .baez or .aep)"),
    )
    .arg(
        Arg::new("comp")
            .long("comp")
            .short('c')
            .value_name("NAME|PATH")
            .required(true)
            .help("Composition display name, internal prim name, or full prim path"),
    )
    .arg(
        Arg::new("frame")
            .long("frame")
            .value_name("N")
            .value_parser(clap::value_parser!(i64))
            .conflicts_with_all(["time", "frames"])
            .help("Comp frame number (default 0)"),
    )
    .arg(
        Arg::new("time")
            .long("time")
            .value_name("SECONDS")
            .value_parser(clap::value_parser!(f64))
            .conflicts_with("frames")
            .help("Comp time in seconds"),
    )
    .arg(
        Arg::new("frames")
            .long("frames")
            .value_name("A-B|all")
            .help("Frame range (inclusive) or `all` (the comp duration)"),
    )
    .arg(
        Arg::new("out")
            .long("out")
            .short('o')
            .value_name("FILE")
            .value_parser(clap::value_parser!(PathBuf))
            .help(
                "Output file; for sequences a pattern with #### \
                 (default: <comp>[_####].<format extension>)",
            ),
    )
    .arg(
        Arg::new("format")
            .long("format")
            .short('f')
            .value_name("FORMAT")
            .value_parser(ExportFormat::NAMES)
            .help(
                "png | tiff | jpeg | exr image sequences, wav, h264 | hevc | mov-h264 | mov-hevc | mov-animation movies, or prores (422 HQ) | \
                 prores4444 on macOS. Default: from the -o extension, else png",
            ),
    )
    .arg(
        Arg::new("compression")
            .long("compression")
            .value_name("LEVEL")
            .help(
                "png: none | fastest | fast (default) | balanced | high | 0-9; \
                 tiff: none (default) | lzw | deflate; jpeg: quality 1-100 (default 90); exr: none | rle | zips | zip (default) | piz",
            ),
    )
    .arg(
        Arg::new("bits")
            .long("bits")
            .value_name("BPC")
            .value_parser(["8", "10", "16", "32"])
            .help(
                "Output bits per channel: png / tiff 8 (default) or 16; exr 16 (half) or 32; \
                 hevc / mov-hevc 8 (default) or 10 (Main 10)",
            ),
    )
    .arg(
        Arg::new("bitrate")
            .long("bitrate")
            .value_name("MBPS")
            .value_parser(parse_bitrate)
            .help(
                "Movies (h264, hevc, mov-h264, mov-hevc): target bit rate in Mbps, 0.1–800 \
                 (default: the encoder's)",
            ),
    )
    .arg(
        Arg::new("bitrate-mode")
            .long("bitrate-mode")
            .value_name("MODE")
            .value_parser(["vbr", "cbr"])
            .requires("bitrate")
            .help(
                "With --bitrate: vbr (default), the rate on average, or cbr, the rate held all \
                 the time",
            ),
    )
    .arg(
        Arg::new("threads")
            .long("threads")
            .value_name("N")
            .value_parser(clap::value_parser!(u32).range(1..))
            .help("Encoder threads for image sequences (default: one per core)"),
    )
    .arg(
        Arg::new("memory")
            .long("memory")
            .value_name("SIZE")
            .value_parser(parse_memory)
            .help(
                "The most memory to take, such as 3G or 800M (default: what Preferences leave \
                 BAE). A frame that needs more is rendered all the same",
            ),
    )
    .arg(
        Arg::new("resolution")
            .long("resolution")
            .value_name("RES")
            .default_value("full")
            .help("full | half | third | quarter | N (every Nth pixel)"),
    )
    .arg(
        Arg::new("depth")
            .long("depth")
            .value_name("BPC")
            .value_parser(["8", "16", "32"])
            .help(
                "Project colour depth semantics (8/16 clamp like AE, 32 float); default: \
                 the project's, 8 when it sets none",
            ),
    )
    .arg(
        Arg::new("alpha")
            .long("alpha")
            .value_name("MODE")
            .default_value("straight")
            .value_parser(["straight", "premultiplied", "background"])
            .help(
                "RGB + alpha, straight or premultiplied (EXR: always premultiplied); or RGB \
                 over the comp background (always for codecs without alpha)",
            ),
    )
    .arg(
        Arg::new("roi")
            .long("roi")
            .value_name("X,Y,W,H")
            .help("Render only this region (comp pixels)"),
    )
    .arg(
        Arg::new("json")
            .long("json")
            .action(ArgAction::SetTrue)
            .help(
                "Print a machine-readable JSON report (with per-stage timings). The exit \
                 code is 2 when an effect could not render some frames (they show the layer \
                 without it; `failed_effects` lists them) or footage could not be read \
                 (colour bars were drawn; `failed_footage` lists it). `missing_fonts` lists \
                 fonts this computer does not have (text was drawn in others)",
            ),
    )
}

/// The bits per channel the project sets in its settings.
fn project_depth(stage: &Stage) -> Option<String> {
    let project = PrimPath::new("/project")
        .ok()
        .and_then(|p| stage.prim(&p))?;
    let bits = project.value("bit_depth").and_then(Value::as_str);
    bits.map(str::to_owned)
}

/// How the app words `bae render`'s errors: its sentence for a project that
/// does not open and its translations (English without an app); and how it
/// opens the project, when it knows more than `Project::open`.
#[derive(Clone, Debug, Default)]
struct Wording {
    open_error: Option<cli::ProjectOpenError>,
    opener: Option<ProjectOpener>,
    fonts: Option<FontCheck>,
    translate: cli::Translator,
}

/// Which fonts of a comp this computer does not have, installed by the app as a
/// resource: it knows the fonts.
#[derive(Clone)]
pub struct FontCheck(pub FindMissingFonts);

/// The fonts missing in a comp, with their layers: [`FontCheck`]'s function.
pub type FindMissingFonts =
    Arc<dyn Fn(&Stage, &PrimPath) -> Vec<bae_package::FontUse> + Send + Sync>;

impl std::fmt::Debug for FontCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FontCheck")
    }
}

/// How `bae render` opens its project, installed by the app as a resource:
/// a project folder being shared was last saved when sharing started, and
/// everyone's edits since are in its logs, which the app reads too (sync
/// spec 4.9). Without it (no app), `Project::open`.
#[derive(Clone)]
pub struct ProjectOpener(pub OpenProject);

/// Opens the project at a path: [`ProjectOpener`]'s function.
pub type OpenProject = Arc<dyn Fn(&Path) -> anyhow::Result<Project> + Send + Sync>;

impl std::fmt::Debug for ProjectOpener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProjectOpener")
    }
}

/// Chinese for `bae render`'s messages (keys are the English text). The app adds
/// them to its translation table; terms follow AE's Simplified Chinese UI
/// (docs/glossary.md).
pub const ZH: &[(&str, &str)] = &[
    // `--comp` names no composition (#302).
    (
        "composition \"{name}\" not found; available compositions: {list}",
        "找不到合成“{name}”。项目中的合成：{list}",
    ),
    (
        "composition \"{name}\" not found; the project has no compositions",
        "找不到合成“{name}”。项目中没有合成。",
    ),
    // `--comp` is the display name of several compositions.
    (
        "composition name \"{name}\" is ambiguous; use a full prim path: {list}",
        "有多个合成叫“{name}”，请用完整路径：{list}",
    ),
    // One composition of a list, and the list joined one item at a time.
    ("\"{name}\" ({path})", "“{name}”（{path}）"),
    ("{list}, {item}", "{list}、{item}"),
    // `--bitrate-mode cbr` on an encoder without it.
    (
        crate::NO_CONSTANT_BIT_RATE,
        "这台电脑的编码器没有固定码率，已按 VBR 导出",
    ),
];

/// `template` with each `{placeholder}` replaced by its value, left to right in
/// one pass: a value containing another placeholder (a composition named
/// `{list}`) is not replaced again.
fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((at, key, value)) = values
        .iter()
        .filter_map(|&(key, value)| rest.find(key).map(|at| (at, key, value)))
        .min_by_key(|&(at, ..)| at)
    {
        out.push_str(&rest[..at]);
        out.push_str(value);
        rest = &rest[at + key.len()..];
    }
    out.push_str(rest);
    out
}

/// `items` as one list in the UI language ("a, b" / "a、b").
fn join_list(tr: &cli::Translator, items: impl IntoIterator<Item = String>) -> String {
    let join = tr.tr("{list}, {item}");
    items
        .into_iter()
        .reduce(|list, item| fill(&join, &[("{list}", &list), ("{item}", &item)]))
        .unwrap_or_default()
}

fn resolve_comp(stage: &Stage, arg: &str, tr: &cli::Translator) -> anyhow::Result<PrimPath> {
    let absolute = arg.starts_with('/');
    let internal = if absolute {
        arg.to_owned()
    } else {
        format!("/comps/{arg}")
    };
    let internal = PrimPath::new(&internal)
        .ok()
        .filter(|p| stage.prim(p).is_some_and(|v| v.is_a(&PrimType::COMP)));
    // A full path disambiguates even if it is also used as a display name.
    if absolute && let Some(path) = internal {
        return Ok(path);
    }

    let mut comps = Vec::new();
    for path in stage.traverse() {
        if let Some(view) = stage.prim(&path).filter(|v| v.is_a(&PrimType::COMP)) {
            // Match the project panel (bae_motion::query::display_name).
            let name = match view.value("name") {
                Some(Value::String(name)) if !name.is_empty() => name.clone(),
                _ => view.name().to_owned(),
            };
            comps.push((name, path));
        }
    }
    // The name the user typed, in the message.
    let message =
        |key: &str, list: String| fill(&tr.tr(key), &[("{name}", arg), ("{list}", &list)]);
    let matches: Vec<_> = comps.iter().filter(|(name, _)| name == arg).collect();
    match matches.as_slice() {
        [(_, path)] => return Ok(path.clone()),
        [] => {}
        _ => {
            let paths = matches.iter().map(|(_, path)| path.as_str().to_owned());
            anyhow::bail!(message(
                "composition name \"{name}\" is ambiguous; use a full prim path: {list}",
                join_list(tr, paths),
            ));
        }
    }
    if let Some(path) = internal {
        return Ok(path);
    }

    if comps.is_empty() {
        anyhow::bail!(message(
            "composition \"{name}\" not found; the project has no compositions",
            String::new(),
        ));
    }
    let item = tr.tr("\"{name}\" ({path})");
    let available = comps
        .iter()
        .map(|(name, path)| fill(&item, &[("{name}", name), ("{path}", path.as_str())]));
    anyhow::bail!(message(
        "composition \"{name}\" not found; available compositions: {list}",
        join_list(tr, available),
    ));
}

fn parse_resolution(s: &str) -> anyhow::Result<Resolution> {
    Ok(match s {
        "full" | "1" => Resolution::Full,
        "half" | "2" => Resolution::Half,
        "third" | "3" => Resolution::Third,
        "quarter" | "4" => Resolution::Quarter,
        n => Resolution::Custom(
            n.parse()
                .map_err(|_| anyhow::anyhow!("bad --resolution `{n}`"))?,
        ),
    })
}

/// `--bitrate`: Mbps (0.1–800) in bits per second.
fn parse_bitrate(s: &str) -> Result<u64, String> {
    match s.trim().parse::<f64>() {
        Ok(mbps) if (0.1..=800.0).contains(&mbps) => Ok((mbps * 1e6).round() as u64),
        _ => Err(format!("`{s}`: a bit rate in Mbps from 0.1 to 800")),
    }
}

/// `--memory`: `3G`, `2.5GB`, `800M` in bytes.
fn parse_memory(s: &str) -> Result<u64, String> {
    let wrong = || format!("`{s}`: a size such as 3G or 800M, from 512M on");
    let size = s.trim().to_ascii_uppercase();
    let size = size.strip_suffix('B').unwrap_or(&size);
    let (number, unit) = match (size.strip_suffix('G'), size.strip_suffix('M')) {
        (Some(number), _) => (number, 30),
        (_, Some(number)) => (number, 20),
        _ => return Err(wrong()),
    };
    let number: f64 = number.trim().parse().map_err(|_| wrong())?;
    let bytes = (number * f64::from(1 << unit)) as u64;
    (bytes >= 512 << 20).then_some(bytes).ok_or_else(wrong)
}

fn parse_roi(s: &str) -> anyhow::Result<IRect> {
    let v: Vec<i32> = s
        .split(',')
        .map(|p| p.trim().parse())
        .collect::<Result<_, _>>()
        .map_err(|_| anyhow::anyhow!("bad --roi `{s}` (X,Y,W,H)"))?;
    anyhow::ensure!(
        v.len() == 4 && v[2] > 0 && v[3] > 0,
        "bad --roi `{s}` (X,Y,W,H)"
    );
    Ok(IRect::new(v[0], v[1], v[0] + v[2], v[1] + v[3]))
}

/// Frame rate and duration of a comp prim.
fn comp_timing(stage: &Stage, comp: &PrimPath) -> anyhow::Result<(FrameRate, Time)> {
    let view = stage
        .prim(comp)
        .filter(|v| v.is_a(&PrimType::COMP))
        .ok_or_else(|| anyhow::anyhow!("{comp} is not a composition"))?;
    let rate = match sample(&view, "frame_rate", Time::ZERO) {
        Some(Value::FrameRate(r)) => r,
        _ => FrameRate::FPS_30,
    };
    let duration = sample(&view, "duration", Time::ZERO)
        .and_then(|v| v.as_time())
        .unwrap_or(Time::from_flicks(10 * Time::FLICKS_PER_SECOND));
    Ok((rate, duration))
}

/// The app's shared media library, when footage decoding is compiled in.
#[cfg(feature = "media")]
type MediaHandle = std::sync::Arc<bae_media::MediaLibrary>;
#[cfg(not(feature = "media"))]
type MediaHandle = ();

/// `gpu` creates the context once the options are checked (tests pass the
/// process-wide test context instead, #154).
fn run(
    m: &ArgMatches,
    gpu: impl FnOnce() -> Result<std::sync::Arc<GpuContext>, bae_gpu::GpuError>,
    media: Option<MediaHandle>,
    encoders: Option<Encoders>,
    providers: &[std::sync::Arc<dyn SourceProvider>],
    effects: crate::EffectLibrary,
    wording: &Wording,
) -> anyhow::Result<ExitCode> {
    let entered = Instant::now();
    let project_path = m.get_one::<PathBuf>("project").expect("required");
    let comp_arg = m.get_one::<String>("comp").expect("required");
    let json = m.get_flag("json");
    let opened = match &wording.opener {
        Some(open) => (open.0)(project_path),
        None => Project::open(project_path).map_err(anyhow::Error::from),
    };
    let project = opened.map_err(|error| {
        cli::project_open_error(wording.open_error.as_ref(), project_path, error)
    })?;
    let stage = &project.stage;
    let comp = resolve_comp(stage, comp_arg, &wording.translate)?;
    let (rate, duration) = comp_timing(stage, &comp)?;

    let frames: Vec<i64> = match (
        m.get_one::<String>("frames"),
        m.get_one::<i64>("frame"),
        m.get_one::<f64>("time"),
    ) {
        (Some(range), _, _) if range == "all" => {
            let last = rate.time_to_frame(duration).max(1);
            (0..last).collect()
        }
        (Some(range), _, _) => {
            let (a, b) = range
                .split_once('-')
                .ok_or_else(|| anyhow::anyhow!("bad --frames `{range}` (A-B or all)"))?;
            let (a, b): (i64, i64) = (a.trim().parse()?, b.trim().parse()?);
            anyhow::ensure!(a <= b, "bad --frames `{range}`");
            (a..=b).collect()
        }
        (None, Some(f), _) => vec![*f],
        (None, None, Some(_)) => vec![],
        (None, None, None) => vec![0],
    };
    let times: Vec<(Option<i64>, Time)> = match m.get_one::<f64>("time") {
        Some(t) if frames.is_empty() => vec![(None, Time::from_seconds(*t))],
        _ => frames
            .iter()
            .map(|f| (Some(*f), rate.frame_to_time(*f)))
            .collect(),
    };
    let sequence = times.len() > 1;
    let format = match m.get_one::<String>("format") {
        Some(name) => ExportFormat::parse(name).expect("checked by clap"),
        None => m
            .get_one::<PathBuf>("out")
            .and_then(|p| ExportFormat::from_path(p))
            .unwrap_or_default(),
    };
    // AE offers no alpha for MP4 (H.264 is RGB only): an explicit alpha
    // request for an output that cannot carry it is a mistake to report.
    if m.value_source("alpha") == Some(clap::parser::ValueSource::CommandLine)
        && m.get_one::<String>("alpha")
            .is_some_and(|a| a != "background")
        && !format.carries_alpha()
    {
        anyhow::bail!(
            "{} output has no alpha channel (RGB only, like AE); for alpha use mov-hevc \
             (macOS), prores4444, mov-animation or an image sequence",
            format.name()
        );
    }
    let needs_avfoundation = match format {
        ExportFormat::QuickTimeAnimation => false,
        ExportFormat::QuickTimeH264 | ExportFormat::QuickTimeHevc => !cfg!(windows),
        _ => format.is_quicktime(),
    };
    if needs_avfoundation && !cfg!(target_os = "macos") {
        anyhow::bail!("{} export needs macOS", format.name());
    }
    let out_pattern = m.get_one::<PathBuf>("out").cloned().unwrap_or_else(|| {
        PathBuf::from(if sequence && format.is_image() {
            format!("{}_####.{}", comp.name(), format.extension())
        } else {
            format!("{}.{}", comp.name(), format.extension())
        })
    });

    let request = RenderRequest {
        resolution: parse_resolution(m.get_one::<String>("resolution").expect("default"))?,
        roi: m
            .get_one::<String>("roi")
            .map(|s| parse_roi(s))
            .transpose()?,
        depth: match m
            .get_one::<String>("depth")
            .cloned()
            .or(project_depth(stage))
        {
            Some(bits) => BitDepth::of_bits(bits.parse().unwrap_or(16)),
            None => BitDepth::Bpc8,
        },
        purpose: RenderPurpose::Final,
        ..RenderRequest::default()
    };
    let settings = ExportSettings {
        compression: m.get_one::<String>("compression").cloned(),
        bits: m
            .get_one::<String>("bits")
            .map(|b| b.parse().expect("checked by clap")),
        bit_rate: m.get_one::<u64>("bitrate").copied(),
        constant_bit_rate: m
            .get_one::<String>("bitrate-mode")
            .is_some_and(|m| m == "cbr"),
        threads: m.get_one::<u32>("threads").map(|n| *n as usize),
        alpha: match m.get_one::<String>("alpha").map(String::as_str) {
            Some("premultiplied") => ExportAlpha::Premultiplied,
            Some("background") => ExportAlpha::Background,
            _ => ExportAlpha::Straight,
        },
        ..ExportSettings::new(format, &out_pattern)
    };
    // Reject bad output options before any GPU work.
    anyhow::ensure!(
        settings.bit_rate.is_none()
            || matches!(
                format,
                ExportFormat::H264
                    | ExportFormat::Hevc
                    | ExportFormat::QuickTimeH264
                    | ExportFormat::QuickTimeHevc
            ),
        "--bitrate applies to h264, hevc, mov-h264 and mov-hevc"
    );
    settings.validate(rate, &request)?;

    #[cfg(feature = "media")]
    if let Some(bytes) = m.get_one::<u64>("memory") {
        bae_media::memory::set_most(*bytes);
        bae_media::memory::watch();
    }
    let gpu = gpu()?;
    let mut renderer = Renderer::with_config(
        gpu.clone(),
        RendererConfig {
            // Every frame is new: no point caching for a batch render.
            frame_cache_bytes: 0,
            batch: true,
            ..RendererConfig::default()
        },
    );
    #[cfg(feature = "media")]
    if let Some(library) = media {
        renderer.set_media_library(library);
    }
    #[cfg(not(feature = "media"))]
    let _ = media;
    *renderer.effects_mut() = effects;
    for provider in providers {
        renderer.providers_mut().register(provider.clone());
    }
    // Footage on disk or inside the .baez the project was opened from.
    let assets = AssetFiles::for_project(&project)?;
    let mut evaluator = AnimEvaluator::new(None).with_assets(assets).only_seen();

    let setup = entered.elapsed();
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let mut print_frame = |f: &ExportedFrame| {
        #[cfg(feature = "media")]
        if let Some(crowded) = bae_media::memory::take_crowded() {
            eprintln!("warning: {crowded}");
        }
        if !json {
            println!(
                "{}  t={:.3}s  {}×{}  eval {:.2} ms  render {:.2} ms",
                f.file.display(),
                f.time.as_seconds(),
                f.width,
                f.height,
                ms(f.eval),
                ms(f.render)
            );
        }
    };
    let _awake = bae_platform::KeepAwake::new("BAE renders a composition");
    let missing_fonts = match &wording.fonts {
        Some(check) => (check.0)(stage, &comp),
        None => Vec::new(),
    };
    let mut report = export_frames(
        &mut renderer,
        &mut evaluator,
        &ExportJob {
            stage,
            comp: &comp,
            times: &times,
            rate,
            request: &request,
            settings: &settings,
            encoders: encoders.as_ref(),
            preview: None,
        },
        None,
        &mut print_frame,
    )?;
    // (Not a failed render, as in AE: the text is there, in another font.)
    report.warnings.extend(missing_fonts.iter().map(|font| {
        let layers: Vec<&str> = font.users.iter().map(PrimPath::as_str).collect();
        format!(
            "the font \u{201c}{}\u{201d} (layer {}) is not on this computer: another one was drawn",
            font.name,
            layers.join(", ")
        )
    }));
    let s = report.stats;
    let fps = s.frames as f64 / s.wall.as_secs_f64().max(1e-9);
    let compression = settings
        .compression
        .clone()
        .unwrap_or_else(|| format.default_compression().to_owned());
    if json {
        let frames: Vec<serde_json::Value> = report
            .frames
            .iter()
            .map(|f| {
                serde_json::json!({
                    "frame": f.frame,
                    "time_flicks": f.time.flicks(),
                    "file": f.file.to_string_lossy(),
                    "width": f.width,
                    "height": f.height,
                    "eval_ms": ms(f.eval),
                    "render_ms": ms(f.render),
                    "draws": f.draws,
                    "draw_calls": f.draw_calls,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "comp": comp.as_str(),
                "gpu": gpu.summary(),
                "output": {
                    "format": format.name(),
                    "compression": compression,
                    "bits": settings.bits,
                    "bit_rate": settings.bit_rate,
                    // What was written (the warnings say when it is not what
                    // was asked for).
                    "constant_bit_rate": settings.constant_bit_rate
                        && !report.no_constant_bit_rate,
                    "pattern": out_pattern.to_string_lossy(),
                    "files": s.files,
                    "bytes": s.bytes,
                    "encoder_threads": s.encoder_threads,
                },
                "frames": frames,
                "stages": {
                    "setup_ms": ms(setup),
                    "eval_ms": ms(s.eval),
                    "render_ms": ms(s.render),
                    "readback_wait_ms": ms(s.readback_wait),
                    "readback_copy_ms": ms(s.readback_copy),
                    "encoder_stall_ms": ms(s.encoder_stall),
                    "encode_ms": ms(s.encode),
                    "write_ms": ms(s.write),
                    "drain_ms": ms(s.drain),
                },
                "throughput": {
                    "fps": fps,
                    "mb_per_s": s.bytes as f64 / 1e6 / s.wall.as_secs_f64().max(1e-9),
                },
                "total_ms": ms(s.wall),
                "warnings": report.warnings,
                "missing_fonts": missing_fonts
                    .iter()
                    .map(|f| serde_json::json!({
                        "font": f.name,
                        "layers": f.users.iter().map(PrimPath::as_str).collect::<Vec<_>>(),
                    }))
                    .collect::<Vec<_>>(),
                "failed_effects": report
                    .failed_effects
                    .iter()
                    .map(|f| serde_json::json!({
                        "effect": f.effect,
                        "message": f.message,
                        "frames": f.frames,
                    }))
                    .collect::<Vec<_>>(),
                "short_effects": report
                    .short_effects
                    .iter()
                    .map(|e| serde_json::json!({
                        "effect": e.shortage.name,
                        "used": e.shortage.used,
                        "asked": e.shortage.asked,
                        "frames": e.frames,
                    }))
                    .collect::<Vec<_>>(),
                "failed_footage": report
                    .failed_footage
                    .iter()
                    .map(|f| serde_json::json!({
                        "file": f.file,
                        "layers": f.layers.iter().map(PrimPath::as_str).collect::<Vec<_>>(),
                        "message": f.message,
                        "frames": f.frames,
                    }))
                    .collect::<Vec<_>>(),
            }))?
        );
    } else {
        for w in &report.warnings {
            eprintln!("warning: {}", wording.translate.tr(w));
        }
        if sequence {
            println!(
                "{} frames in {:.1} ms ({:.1} fps) on {} — {} ({}), {} encoder thread(s), {:.1} MB",
                s.frames,
                ms(s.wall),
                fps,
                gpu.summary(),
                format.name(),
                compression,
                s.encoder_threads,
                s.bytes as f64 / 1e6
            );
            println!(
                "  setup {:.1} ms · eval {:.1} · render {:.1} · readback wait {:.1} · copy {:.1} · \
                 encoder stall {:.1} · drain {:.1} ms; encode {:.1} · write {:.1} ms (summed over \
                 threads)",
                ms(setup),
                ms(s.eval),
                ms(s.render),
                ms(s.readback_wait),
                ms(s.readback_copy),
                ms(s.encoder_stall),
                ms(s.drain),
                ms(s.encode),
                ms(s.write),
            );
        }
    }
    // Frames written without an effect that failed, or with colour bars for
    // footage that could not be read, are not a clean render: a batch tells
    // it from the exit code.
    if report.failed_effects.is_empty() && report.failed_footage.is_empty() {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::from(2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::CompEvaluator;
    use crate::export::frame_file;
    use bae_model::Value;
    use std::path::Path;

    /// The app's translator with Chinese as the UI language, over this crate's
    /// table only (the app adds the same pairs to its own).
    fn chinese() -> cli::Translator {
        cli::Translator(std::sync::Arc::new(|en| {
            ZH.iter()
                .find(|(key, _)| *key == en)
                .map_or(en, |(_, zh)| zh)
                .to_owned()
        }))
    }

    /// A stage with comps `/comps/<prim>` showing `name` in the project panel.
    fn stage_with_comps(comps: &[(&str, &str)]) -> (Stage, Vec<PrimPath>) {
        let mut b = crate::fixture::SceneBuilder::new();
        let mut paths = Vec::new();
        for (prim, name) in comps {
            let comp = b
                .comp(prim, 8, 8, FrameRate::FPS_30, Time::ONE_SECOND)
                .unwrap();
            b.set(&comp, "name", Value::String((*name).into())).unwrap();
            paths.push(comp);
        }
        (b.into_stage(), paths)
    }

    fn lookup_error(stage: &Stage, arg: &str, tr: &cli::Translator) -> String {
        resolve_comp(stage, arg, tr)
            .expect_err("no such composition")
            .to_string()
    }

    /// #302: `--comp` naming no composition says so in the UI language and
    /// lists the project's compositions.
    #[test]
    fn missing_composition_is_explained_in_the_ui_language() {
        let (stage, _) = stage_with_comps(&[("v", "v"), ("Opening", "片头 ✨")]);
        let en = cli::Translator::default();
        assert_eq!(
            lookup_error(&stage, "没有 这个", &en),
            "composition \"没有 这个\" not found; available compositions: \
             \"v\" (/comps/v), \"片头 ✨\" (/comps/Opening)"
        );
        assert_eq!(
            lookup_error(&stage, "没有 这个", &chinese()),
            "找不到合成“没有 这个”。项目中的合成：“v”（/comps/v）、“片头 ✨”（/comps/Opening）"
        );
        // A name with placeholders in it is shown as typed.
        assert_eq!(
            lookup_error(&stage, "{list} {name}", &chinese()),
            "找不到合成“{list} {name}”。项目中的合成：“v”（/comps/v）、“片头 ✨”（/comps/Opening）"
        );
    }

    #[test]
    fn memory_is_a_size() {
        assert_eq!(parse_memory("3G"), Ok(3 << 30));
        assert_eq!(parse_memory(" 2.5 gb"), Ok(5 << 29));
        assert_eq!(parse_memory("800M"), Ok(800 << 20));
        for wrong in ["3", "G", "100M", "-3G", "3T", "nanG"] {
            assert!(parse_memory(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_movie_that_is_not_cbr_is_said_in_chinese() {
        assert_eq!(
            chinese().tr(crate::NO_CONSTANT_BIT_RATE),
            "这台电脑的编码器没有固定码率，已按 VBR 导出"
        );
    }

    #[test]
    fn bitrate_mode_goes_with_a_bitrate() {
        let parse = |options: &[&str]| {
            let mut line = vec!["render", "p.bae", "--comp", "main", "-o", "out.mp4"];
            line.extend(options);
            args(clap::Command::new("render")).try_get_matches_from(line)
        };
        let m = parse(&["--bitrate", "8", "--bitrate-mode", "cbr"]).unwrap();
        assert_eq!(
            m.get_one::<String>("bitrate-mode").map(String::as_str),
            Some("cbr")
        );
        assert!(parse(&["--bitrate", "8"]).is_ok());
        assert!(parse(&["--bitrate-mode", "cbr"]).is_err());
        assert!(parse(&["--bitrate", "8", "--bitrate-mode", "2pass"]).is_err());
    }

    #[test]
    fn bitrate_is_mbps() {
        assert_eq!(parse_bitrate("70"), Ok(70_000_000));
        assert_eq!(parse_bitrate(" 12.5 "), Ok(12_500_000));
        assert_eq!(parse_bitrate("0.1"), Ok(100_000));
        for bad in ["0", "801", "-5", "70M", ""] {
            assert!(parse_bitrate(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_project_without_compositions_says_so_in_the_ui_language() {
        let (stage, _) = stage_with_comps(&[]);
        assert_eq!(
            lookup_error(&stage, "没有 这个", &cli::Translator::default()),
            "composition \"没有 这个\" not found; the project has no compositions"
        );
        assert_eq!(
            lookup_error(&stage, "没有 这个", &chinese()),
            "找不到合成“没有 这个”。项目中没有合成。"
        );
    }

    /// #302: a display name shared by several compositions asks for a full
    /// path, listing each, in the UI language.
    #[test]
    fn ambiguous_composition_name_is_explained_in_the_ui_language() {
        let (stage, paths) =
            stage_with_comps(&[("重复", "重复"), ("重复_2", "重复"), ("别的", "别的")]);
        assert_eq!(
            lookup_error(&stage, "重复", &cli::Translator::default()),
            "composition name \"重复\" is ambiguous; use a full prim path: \
             /comps/重复, /comps/重复_2"
        );
        assert_eq!(
            lookup_error(&stage, "重复", &chinese()),
            "有多个合成叫“重复”，请用完整路径：/comps/重复、/comps/重复_2"
        );
        // A full path still picks one.
        for path in &paths[..2] {
            let found = resolve_comp(&stage, path.as_str(), &chinese()).unwrap();
            assert_eq!(&found, path);
        }
    }

    /// A project opened from a `.baez` finds its embedded footage after the
    /// original file is gone (extracted through bae-package's locator).
    #[cfg(feature = "media")]
    #[test]
    fn renders_packaged_footage_from_baez() {
        if bae_gpu::testing::shared_context().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("src/red.png");
        crate::fixture::write_label_png(&png, 16, 8, 0.0).unwrap();
        let mut b = crate::fixture::SceneBuilder::new();
        let comp = b
            .comp("main", 32, 16, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let project_dir = dir.path().join("p/T.bae");
        let asset = b.footage_asset("red", &png, None, Some([16, 8])).unwrap();
        let layer = b.layer(&comp, "img", "footage", Some(&asset)).unwrap();
        b.set(
            &layer,
            "transform:anchor_point",
            Value::Vec3([8.0, 4.0, 0.0]),
        )
        .unwrap();
        b.set(&layer, "transform:position", Value::Vec3([16.0, 8.0, 0.0]))
            .unwrap();
        let mut project = Project::from_stage(b.into_stage());
        std::fs::create_dir_all(project_dir.parent().unwrap()).unwrap();
        project.save_as(&project_dir).unwrap();
        let baez = dir.path().join("handoff/T.baez");
        std::fs::create_dir_all(baez.parent().unwrap()).unwrap();
        bae_package::pack(
            &bae_package::PackSource::project(&project),
            &baez,
            &bae_package::PackOptions::default(),
            bae_package::WriteOptions::default(),
        )
        .unwrap();
        // The original footage and project are gone; only the .baez remains.
        std::fs::remove_dir_all(dir.path().join("src")).unwrap();
        std::fs::remove_dir_all(dir.path().join("p")).unwrap();

        let out = dir.path().join("out.png");
        let m = args(clap::Command::new("render"))
            .try_get_matches_from([
                "render",
                baez.to_str().unwrap(),
                "--comp",
                "main",
                "-o",
                out.to_str().unwrap(),
                "--alpha",
                "premultiplied",
            ])
            .unwrap();
        assert_eq!(
            run(
                &m,
                test_gpu,
                None,
                None,
                &[],
                Default::default(),
                &Wording::default()
            )
            .unwrap(),
            ExitCode::SUCCESS
        );
        let (w, _, data) = crate::png_out::read_rgba8(&out).unwrap();
        // Centre of the label is opaque; outside the layer is transparent.
        let px = |x: u32, y: u32| &data[((y * w + x) * 4) as usize..((y * w + x) * 4 + 4) as usize];
        assert_eq!(px(16, 8)[3], 255, "{:?}", px(16, 8));
        assert_eq!(px(2, 2), &[0, 0, 0, 0]);
    }

    /// A movie that cannot be read (truncated: a copy that stopped half way)
    /// renders as colour bars, and the render says so: `failed_footage`
    /// and the exit code 2. The whole movie renders cleanly.
    #[cfg(all(feature = "media", any(target_vendor = "apple", windows)))]
    #[test]
    fn footage_that_cannot_be_read_exits_with_2() {
        if !has_gpu() {
            return;
        }
        // Microsoft's software H.264 encoder (all there is on CI) takes no
        // picture as small as 64 × 32.
        const W: u32 = 160;
        const H: u32 = 96;
        let dir = tempfile::tempdir().unwrap();
        let movie = dir.path().join("clip.mp4");
        let mut settings = bae_media::EncodeSettings::new(
            &movie,
            bae_media::VideoCodec::H264,
            W,
            H,
            FrameRate::FPS_30,
        );
        settings.keyframe_interval = Some(30);
        let mut writer = bae_media::MediaEncoders::builtin()
            .create(&settings)
            .unwrap();
        for i in 0..30u32 {
            writer
                .push_frame_owned(bae_media::CpuFrame {
                    width: W,
                    height: H,
                    format: bae_media::PixelFormat::Bgra8,
                    data: vec![(i * 8) as u8; (W * H * 4) as usize],
                    alpha: bae_media::AlphaMode::Opaque,
                    color: bae_media::ColorInfo::srgb(),
                    pixel_aspect: bae_media::PixelAspect::SQUARE,
                })
                .unwrap();
        }
        writer.finish().unwrap();
        let render = |file: &std::path::Path, name: &str| {
            let mut b = crate::fixture::SceneBuilder::new();
            let comp = b
                .comp("main", W, H, FrameRate::FPS_30, Time::ONE_SECOND)
                .unwrap();
            let asset = b.footage_asset("clip", file, None, Some([W, H])).unwrap();
            b.layer(&comp, "clip", "footage", Some(&asset)).unwrap();
            let project_dir = dir.path().join(format!("{name}.bae"));
            Project::from_stage(b.into_stage())
                .save_as(&project_dir)
                .unwrap();
            let out = dir.path().join(format!("{name}.png"));
            let m = args(clap::Command::new("render"))
                .try_get_matches_from([
                    "render",
                    project_dir.to_str().unwrap(),
                    "--comp",
                    "main",
                    "-o",
                    out.to_str().unwrap(),
                ])
                .unwrap();
            run(
                &m,
                test_gpu,
                None,
                None,
                &[],
                Default::default(),
                &Wording::default(),
            )
            .unwrap()
        };
        assert_eq!(render(&movie, "whole"), ExitCode::SUCCESS);
        let bytes = std::fs::read(&movie).unwrap();
        let truncated = dir.path().join("truncated.mp4");
        std::fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
        assert_eq!(render(&truncated, "truncated"), ExitCode::from(2));
        // Opens, but its frames do not decode: the movie data zeroed.
        let mut garbled = bytes.clone();
        let mut at = 0;
        while at + 8 <= garbled.len() {
            let mut size = u32::from_be_bytes(garbled[at..at + 4].try_into().unwrap()) as usize;
            let mut header = 8;
            // A 64-bit size follows the type.
            if size == 1 && at + 16 <= garbled.len() {
                size = u64::from_be_bytes(garbled[at + 8..at + 16].try_into().unwrap()) as usize;
                header = 16;
            }
            if size < header || at + size > garbled.len() {
                break;
            }
            if &garbled[at + 4..at + 8] == b"mdat" {
                garbled[at + header..at + size].fill(0);
            }
            at += size;
        }
        assert!(garbled != bytes, "no movie data found");
        let garbled_file = dir.path().join("garbled.mp4");
        std::fs::write(&garbled_file, &garbled).unwrap();
        assert_eq!(render(&garbled_file, "garbled"), ExitCode::from(2));
    }

    #[test]
    fn renders_a_saved_project_to_png() {
        if bae_gpu::testing::shared_context().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut b = crate::fixture::SceneBuilder::new();
        let comp = b
            .comp("main", 64, 32, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        b.solid_layer(&comp, "red", [1.0, 0.0, 0.0, 1.0], [32, 32], [0.0, 0.0])
            .unwrap();
        let project = dir.path().join("t.bae");
        Project::from_stage(b.into_stage())
            .save_as(&project)
            .unwrap();
        let out = dir.path().join("out_##.png");
        let cmd = args(clap::Command::new("render"));
        let m = cmd
            .try_get_matches_from([
                "render",
                project.to_str().unwrap(),
                "--comp",
                "main",
                "--frames",
                "0-1",
                "-o",
                out.to_str().unwrap(),
                "--json",
            ])
            .unwrap();
        assert_eq!(
            run(
                &m,
                test_gpu,
                None,
                None,
                &[],
                Default::default(),
                &Wording::default()
            )
            .unwrap(),
            ExitCode::SUCCESS
        );
        for f in ["out_00.png", "out_01.png"] {
            let (w, h, data) = crate::png_out::read_rgba8(&dir.path().join(f)).unwrap();
            assert_eq!((w, h), (64, 32));
            assert_eq!(&data[..4], &[255, 0, 0, 255]);
            assert_eq!(&data[(40 * 4)..(40 * 4 + 4)], &[0, 0, 0, 0]);
        }
    }

    /// MP4 carries no alpha (AE's H.264 is RGB only; AVFoundation writes
    /// HEVC with alpha only into QuickTime movies): HEVC to .mp4 renders RGB,
    /// and an explicit `--alpha` for it is refused with a reason.
    #[test]
    fn mp4_output_is_rgb() {
        if bae_gpu::testing::shared_context().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut b = crate::fixture::SceneBuilder::new();
        let comp = b
            .comp("main", 320, 180, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        b.solid_layer(&comp, "red", [1.0, 0.0, 0.0, 1.0], [160, 90], [0.0, 0.0])
            .unwrap();
        let project = dir.path().join("t.bae");
        Project::from_stage(b.into_stage())
            .save_as(&project)
            .unwrap();
        let out = dir.path().join("out.mp4");
        let argv = |alpha: &[&'static str]| {
            let mut argv = vec![
                project.to_str().unwrap().to_owned(),
                "--comp".into(),
                "main".into(),
                "--frames".into(),
                "0-1".into(),
                "--format".into(),
                "hevc".into(),
                "-o".into(),
                out.to_str().unwrap().to_owned(),
            ];
            argv.extend(alpha.iter().map(|a| (*a).to_owned()));
            argv
        };
        let refused = argv(&["--alpha", "straight"]);
        let refused: Vec<&str> = refused.iter().map(String::as_str).collect();
        let err = render_cli(&refused).unwrap_err().to_string();
        assert!(err.contains("no alpha"), "{err}");
        if !cfg!(target_os = "macos") {
            return;
        }
        let rgb = argv(&[]);
        let rgb: Vec<&str> = rgb.iter().map(String::as_str).collect();
        assert_eq!(render_cli(&rgb).unwrap(), ExitCode::SUCCESS);
        let movie = bae_media::MediaFormats::builtin()
            .open(&out, &Default::default())
            .unwrap();
        let video = movie.info().video.clone().unwrap();
        assert_eq!(
            (video.codec.as_str(), video.alpha),
            ("hevc", bae_media::AlphaMode::Opaque)
        );
    }

    /// A small animated scene: rows not 256-byte aligned (staging buffer
    /// padding), transparent areas (alpha modes), a backdrop-reading blend mode
    /// and motion (every frame differs). Returns the saved project.
    fn animated_project(dir: &Path) -> PathBuf {
        let mut b = crate::fixture::SceneBuilder::new();
        let comp = b
            .comp("main", 37, 23, FrameRate::FPS_30, Time::ONE_SECOND)
            .unwrap();
        let a = b
            .solid_layer(&comp, "a", [1.0, 0.5, 0.25, 1.0], [12, 9], [0.0, 2.0])
            .unwrap();
        b.key(
            &a,
            "transform:position",
            Time::ZERO,
            Value::Vec3([6.0, 6.5, 0.0]),
        )
        .unwrap();
        b.key(
            &a,
            "transform:position",
            Time::ONE_SECOND,
            Value::Vec3([31.0, 16.5, 0.0]),
        )
        .unwrap();
        b.set(&a, "transform:opacity", Value::Float(60.0)).unwrap();
        let m = b
            .solid_layer(&comp, "m", [0.2, 0.9, 0.6, 1.0], [20, 14], [8.0, 4.0])
            .unwrap();
        b.set(&m, "blend_mode", Value::Enum("multiply".into()))
            .unwrap();
        b.key(&m, "transform:rotation", Time::ZERO, Value::Float(0.0))
            .unwrap();
        b.key(
            &m,
            "transform:rotation",
            Time::ONE_SECOND,
            Value::Float(90.0),
        )
        .unwrap();
        b.solid_layer(&comp, "under", [0.1, 0.2, 0.7, 1.0], [18, 23], [19.0, 0.0])
            .unwrap();
        let project = dir.join("anim.bae");
        Project::from_stage(b.into_stage())
            .save_as(&project)
            .unwrap();
        project
    }

    /// The pre-pipeline export: evaluate, render, blocking 8-bit readback, one
    /// frame at a time.
    fn serial_frames(
        project: &Path,
        frames: std::ops::RangeInclusive<i64>,
        alpha: ExportAlpha,
    ) -> Vec<Vec<u8>> {
        let project = Project::open(project).unwrap();
        let gpu = bae_gpu::testing::shared_context().unwrap();
        let mut renderer = Renderer::with_config(
            gpu,
            RendererConfig {
                frame_cache_bytes: 0,
                ..RendererConfig::default()
            },
        );
        let mut eval =
            AnimEvaluator::new(None).with_assets(AssetFiles::for_project(&project).unwrap());
        let request = RenderRequest {
            purpose: RenderPurpose::Final,
            ..RenderRequest::default()
        };
        let comp = PrimPath::new("/comps/main").unwrap();
        frames
            .map(|f| {
                let rc = eval
                    .evaluate(&project.stage, &comp, FrameRate::FPS_30.frame_to_time(f))
                    .unwrap();
                let frame = renderer.render_frame(&rc, &request).unwrap();
                renderer
                    .read_rgba8(&frame, alpha.output(rc.background))
                    .unwrap()
                    .data
            })
            .collect()
    }

    fn render_cli(argv: &[&str]) -> anyhow::Result<ExitCode> {
        let m = args(clap::Command::new("render"))
            .try_get_matches_from(std::iter::once("render").chain(argv.iter().copied()))
            .unwrap();
        run(
            &m,
            test_gpu,
            None,
            None,
            &[],
            Default::default(),
            &Wording::default(),
        )
    }

    /// The context `bae render` runs get in tests: the process-wide test context,
    /// not a device of their own (#154).
    fn test_gpu() -> Result<std::sync::Arc<GpuContext>, bae_gpu::GpuError> {
        Ok(bae_gpu::testing::shared_context().expect("callers check has_gpu() first"))
    }

    fn has_gpu() -> bool {
        bae_gpu::testing::shared_context().is_some()
    }

    /// The pipelined export (async readback ring, encoder threads) writes
    /// exactly the pixels of the old serial path, for every alpha mode, any
    /// thread count and PNG compression level, each frame in its own file.
    #[test]
    fn pipelined_export_matches_serial_render() {
        if !has_gpu() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let project = animated_project(dir.path());
        let mut cases: Vec<(&str, ExportAlpha, &[&str])> = vec![
            ("straight", ExportAlpha::Straight, &[]),
            ("premultiplied", ExportAlpha::Premultiplied, &[]),
            ("background", ExportAlpha::Background, &[]),
        ];
        // Encoder threads and compression levels (bae-media).
        if cfg!(feature = "media") {
            cases.extend([
                (
                    "premultiplied",
                    ExportAlpha::Premultiplied,
                    &["--threads", "3"][..],
                ),
                (
                    "background",
                    ExportAlpha::Background,
                    &["--compression", "fastest"][..],
                ),
                (
                    "straight",
                    ExportAlpha::Straight,
                    &["--threads", "1", "--compression", "high"][..],
                ),
            ]);
        }
        for (case, (alpha_arg, alpha, extra)) in cases.iter().enumerate() {
            let out = dir.path().join(format!("case{case}/f_####.png"));
            let mut argv = vec![
                project.to_str().unwrap(),
                "--comp",
                "main",
                "--frames",
                "2-13",
                "-o",
                out.to_str().unwrap(),
                "--alpha",
                alpha_arg,
                "--json",
            ];
            argv.extend_from_slice(extra);
            assert_eq!(render_cli(&argv).unwrap(), ExitCode::SUCCESS);
            let expected = serial_frames(&project, 2..=13, *alpha);
            for (i, want) in expected.iter().enumerate() {
                let file = frame_file(&out, 2 + i as i64);
                let (w, h, got) = crate::png_out::read_rgba8(&file).unwrap();
                assert_eq!((w, h), (37, 23));
                assert!(
                    got == *want,
                    "case {case} ({alpha_arg} {extra:?}): {} differs from the serial render",
                    file.display()
                );
            }
        }
        // Frames really differ (so a mix-up of files would be caught).
        let frames = serial_frames(&project, 2..=3, ExportAlpha::Straight);
        assert_ne!(frames[0], frames[1]);
    }

    /// Files are numbered by comp frame, contiguous, with nothing extra; the
    /// naming matches `frame_file` (and bae-media's pattern parser).
    #[test]
    fn sequence_files_are_contiguous_and_named() {
        if !has_gpu() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let project = animated_project(dir.path());
        let out = dir.path().join("seq/f_[###].png");
        assert_eq!(
            render_cli(&[
                project.to_str().unwrap(),
                "--comp",
                "main",
                "--frames",
                "7-18",
                "-o",
                out.to_str().unwrap(),
                "--json",
            ])
            .unwrap(),
            ExitCode::SUCCESS
        );
        let mut names: Vec<String> = std::fs::read_dir(dir.path().join("seq"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        let expected: Vec<String> = (7..=18).map(|f| format!("f_{f:03}.png")).collect();
        assert_eq!(names, expected);
        // A single frame goes to exactly the given path.
        let single = dir.path().join("one/still.png");
        assert_eq!(
            render_cli(&[
                project.to_str().unwrap(),
                "--comp",
                "main",
                "--frame",
                "4",
                "-o",
                single.to_str().unwrap(),
                "--json",
            ])
            .unwrap(),
            ExitCode::SUCCESS
        );
        let (_, _, still) = crate::png_out::read_rgba8(&single).unwrap();
        assert_eq!(
            still,
            serial_frames(&project, 4..=4, ExportAlpha::Straight)[0]
        );
        // #207: a `#` run is numbered for one frame too (AE), so frame-by-frame
        // renders into one pattern do not overwrite each other.
        for pattern in ["one/x_####.png", "one/y_[####].png"] {
            let out = dir.path().join(pattern);
            for range in ["5-5", "6-6"] {
                let args = [
                    project.to_str().unwrap(),
                    "--comp",
                    "main",
                    "--frames",
                    range,
                    "-o",
                    out.to_str().unwrap(),
                    "--json",
                ];
                assert_eq!(render_cli(&args).unwrap(), ExitCode::SUCCESS);
            }
        }
        let mut names: Vec<String> = std::fs::read_dir(dir.path().join("one"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "still.png",
                "x_0005.png",
                "x_0006.png",
                "y_0005.png",
                "y_0006.png"
            ]
        );
        let (_, _, five) = crate::png_out::read_rgba8(&dir.path().join("one/x_0005.png")).unwrap();
        assert_eq!(
            five,
            serial_frames(&project, 5..=5, ExportAlpha::Straight)[0]
        );
    }

    /// A file that cannot be written stops the export with that error (naming
    /// the file), the encoder threads exit, and the frames written before it
    /// are kept.
    #[test]
    fn write_failure_stops_cleanly() {
        if !has_gpu() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let project = animated_project(dir.path());
        let out_dir = dir.path().join("out");
        // A directory where frame 5's file should go.
        std::fs::create_dir_all(out_dir.join("f_0005.png")).unwrap();
        let error = render_cli(&[
            project.to_str().unwrap(),
            "--comp",
            "main",
            "--frames",
            "0-29",
            "-o",
            out_dir.join("f_####.png").to_str().unwrap(),
            "--json",
        ])
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("f_0005.png"),
            "error names the file: {error:#}"
        );
        for f in 0..5 {
            let file = frame_file(&out_dir.join("f_####.png"), f);
            let (w, _, _) = crate::png_out::read_rgba8(&file)
                .unwrap_or_else(|e| panic!("{} kept: {e}", file.display()));
            assert_eq!(w, 37);
        }

        // An output directory that cannot be created fails up front.
        let blocker = dir.path().join("not_a_dir");
        std::fs::write(&blocker, b"x").unwrap();
        assert!(
            render_cli(&[
                project.to_str().unwrap(),
                "--comp",
                "main",
                "--frames",
                "0-3",
                "-o",
                blocker.join("f_####.png").to_str().unwrap(),
            ])
            .is_err()
        );
        // Bad options are rejected before rendering.
        #[cfg(feature = "media")]
        assert!(
            render_cli(&[
                project.to_str().unwrap(),
                "--comp",
                "main",
                "--format",
                "tiff",
                "--compression",
                "fastest",
            ])
            .is_err()
        );
    }

    #[cfg(feature = "media")]
    #[test]
    fn animation_movie_uses_the_builtin_writer() {
        use bae_media::{FrameRequest, MediaFormats, OpenOptions};
        if !has_gpu() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let project = animated_project(dir.path());
        let out = dir.path().join("animation.mov");
        assert_eq!(
            render_cli(&[
                project.to_str().unwrap(),
                "--comp",
                "main",
                "--frames",
                "0-2",
                "--format",
                "mov-animation",
                "-o",
                out.to_str().unwrap(),
            ])
            .unwrap(),
            ExitCode::SUCCESS
        );
        let mut source = MediaFormats::builtin()
            .open(&out, &OpenOptions::default())
            .unwrap();
        let video = source.info().video.as_ref().unwrap();
        assert_eq!(video.frame_count, Some(3));
        assert!(video.alpha.has_alpha());
        let last = source.decode_cpu(&FrameRequest::new(2)).unwrap();
        assert_eq!((last.width, last.height), (37, 23));
    }

    /// TIFF (uncompressed, AE's comparison format) and EXR sequences decode to
    /// the serial render.
    #[cfg(feature = "media")]
    #[test]
    fn tiff_and_exr_sequences() {
        use bae_media::{AlphaMode, FrameRequest, MediaFormats, OpenOptions, PixelFormat};
        if !has_gpu() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let project = animated_project(dir.path());
        let expected = serial_frames(&project, 0..=5, ExportAlpha::Straight);
        let formats = MediaFormats::builtin();
        for (format, ext, extra, tolerance) in [
            ("tiff", "tif", &[][..], 0u8),
            (
                "tiff",
                "tif",
                &["--compression", "lzw", "--bits", "16"][..],
                1,
            ),
            ("exr", "exr", &["--compression", "none"][..], 1),
            ("exr", "exr", &["--bits", "32"][..], 1),
        ] {
            let out = dir
                .path()
                .join(format!("{format}{}/f_####.{ext}", extra.len()));
            let mut argv = vec![
                project.to_str().unwrap(),
                "--comp",
                "main",
                "--frames",
                "0-5",
                "-o",
                out.to_str().unwrap(),
                "--format",
                format,
                "--json",
            ];
            argv.extend_from_slice(extra);
            assert_eq!(render_cli(&argv).unwrap(), ExitCode::SUCCESS);
            for (f, want) in expected.iter().enumerate() {
                let file = frame_file(&out, f as i64);
                let mut source = formats
                    .open(&file, &OpenOptions::default())
                    .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
                let frame = source
                    .decode_cpu(&FrameRequest {
                        alpha_output: bae_media::AlphaOutput::Straight,
                        ..FrameRequest::new(0)
                    })
                    .unwrap();
                // EXR holds linear light: the project's numbers without its
                // gamma (2.4 with no working space).
                let gamma = if format == "exr" { 1.0 / 2.4 } else { 1.0 };
                let frame = bae_media::export::convert_frame(
                    &frame,
                    PixelFormat::Rgba32Float,
                    AlphaMode::Straight,
                );
                let data: Vec<u8> = (0..frame.height)
                    .flat_map(|y| (0..frame.width).map(move |x| (x, y)))
                    .flat_map(|(x, y)| {
                        let [r, g, b, a] = frame.pixel_f32(x, y);
                        let [r, g, b] = [r, g, b].map(|v| v.max(0.0).powf(gamma));
                        [r, g, b, a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
                    })
                    .collect();
                let worst = data
                    .iter()
                    .zip(want)
                    .enumerate()
                    // Colour of fully transparent pixels is undefined.
                    .filter(|(i, _)| want[i / 4 * 4 + 3] != 0)
                    .map(|(_, (a, b))| a.abs_diff(*b))
                    .max()
                    .unwrap_or(0);
                assert!(
                    worst <= tolerance,
                    "{format} {extra:?} {}: off by {worst}",
                    file.display()
                );
            }
        }
    }

    /// The library entry point (what the render queue runs on a worker
    /// thread): progress per frame in order; stopping keeps what was rendered.
    #[test]
    fn export_frames_reports_progress_and_cancels() {
        if !has_gpu() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let project = Project::open(animated_project(dir.path())).unwrap();
        let gpu = bae_gpu::testing::shared_context().unwrap();
        let mut renderer = Renderer::new(gpu);
        let mut evaluator = AnimEvaluator::new(None);
        let comp = PrimPath::new("/comps/main").unwrap();
        let times: Vec<(Option<i64>, Time)> = (0..20)
            .map(|f| (Some(f), FrameRate::FPS_30.frame_to_time(f)))
            .collect();
        let request = RenderRequest {
            purpose: RenderPurpose::Final,
            ..RenderRequest::default()
        };
        // TIFF (uncompressed, so the byte count is known) where bae-media is in.
        let (format, ext) = if cfg!(feature = "media") {
            (ExportFormat::Tiff, "tif")
        } else {
            (ExportFormat::Png, "png")
        };
        let settings = ExportSettings::new(format, dir.path().join(format!("q/f_####.{ext}")));
        let job = ExportJob {
            stage: &project.stage,
            comp: &comp,
            times: &times,
            rate: FrameRate::FPS_30,
            request: &request,
            settings: &settings,
            encoders: None,
            preview: None,
        };
        let mut seen = Vec::new();
        let report = export_frames(&mut renderer, &mut evaluator, &job, None, &mut |f| {
            seen.push(f.frame.unwrap())
        })
        .unwrap();
        assert_eq!(seen, (0..20).collect::<Vec<_>>());
        assert_eq!((report.stats.frames, report.stats.files), (20, 20));
        if format == ExportFormat::Tiff {
            assert!(report.stats.bytes >= 20 * 37 * 23 * 4);
        }
        assert_eq!(
            report.frames[7].file,
            dir.path().join(format!("q/f_0007.{ext}"))
        );

        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let settings = ExportSettings::new(ExportFormat::Png, dir.path().join("c/f_####.png"));
        let job = ExportJob {
            settings: &settings,
            ..job
        };
        let report = export_frames(
            &mut renderer,
            &mut evaluator,
            &job,
            Some(&cancel),
            &mut |f| {
                if f.index == 3 {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            },
        )
        .unwrap();
        // Stopped: the frames rendered before Stop are all written and kept (AE).
        assert!(report.stopped);
        let n = report.frames.len();
        assert!((4..20).contains(&n), "{n}");
        assert_eq!(report.stats.files, n);
        let left = std::fs::read_dir(dir.path().join("c")).unwrap().count();
        assert_eq!(left, n, "stopped output kept");
        for (i, f) in report.frames.iter().enumerate() {
            assert_eq!(f.frame, Some(i as i64), "contiguous from the start");
            assert!(f.file.is_file());
        }
    }

    #[cfg(feature = "media")]
    #[test]
    fn frame_file_matches_media_sequence_naming() {
        for pattern in [
            "out/a_####.png",
            "a#.png",
            "out/a.png",
            "x/s_[###].exr",
            "b.0000.tif",
        ] {
            let pattern = Path::new(pattern);
            let media = bae_media::export::SequencePattern::parse(
                &crate::export::explicit_pattern(pattern),
            );
            for frame in [-3, 0, 7, 12345] {
                assert_eq!(
                    frame_file(pattern, frame),
                    media.path_for(frame),
                    "{pattern:?}"
                );
            }
        }
    }

    #[test]
    fn frame_file_patterns() {
        assert_eq!(
            frame_file(Path::new("out/a_####.png"), 7),
            PathBuf::from("out/a_0007.png")
        );
        assert_eq!(
            frame_file(Path::new("a#.png"), 12),
            PathBuf::from("a12.png")
        );
        assert_eq!(
            frame_file(Path::new("out/a.png"), 3),
            PathBuf::from("out/a_0003.png")
        );
        assert_eq!(
            frame_file(Path::new("out/a_[####].png"), 3),
            PathBuf::from("out/a_0003.png")
        );
        assert_eq!(
            frame_file(Path::new("a_##.png"), -3),
            PathBuf::from("a_-03.png")
        );
        assert_eq!(
            ExportFormat::from_path(Path::new("x/a_####.TIF")),
            Some(ExportFormat::Tiff)
        );
        assert_eq!(
            ExportFormat::from_path(Path::new("a.mov")),
            Some(ExportFormat::ProRes)
        );
        assert_eq!(
            ExportFormat::from_path(Path::new("a.jpg")),
            Some(ExportFormat::Jpeg)
        );
        assert_eq!(ExportFormat::from_path(Path::new("a.gif")), None);
        assert_eq!(
            parse_roi("10,20,30,40").unwrap(),
            IRect::new(10, 20, 40, 60)
        );
        assert!(parse_roi("1,2,3").is_err());
        assert_eq!(parse_resolution("5").unwrap(), Resolution::Custom(5));
    }
}
