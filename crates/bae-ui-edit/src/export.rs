//! The export page (`windows/panels-export.txt`): what is in front in the timeline becomes one file,
//! made on a thread of its own while a window says how far it is. One at a time; the queue that all
//! programs share comes in its place once there is one.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bae_app::Resources;
use bae_edit::Timeline;
use bae_edit::query::SequenceInfo;
use bae_gpu::GpuContext;
use bae_media::level::Level;
use bae_model::{AssetFile, FrameRate, PrimPath, PrimType, Stage, Time, TimeRange};
use bae_render::export::{
    AudioOutput, ExportFormat, ExportJob, ExportReport, ExportSettings, ExportedFrame,
    export_frames,
};
use bae_render::{
    AnimEvaluator, AssetFiles, CompEvaluator, RenderError, RenderPurpose, RenderRequest, Renderer,
    RendererConfig,
};
use bae_ui::files::{OpenRequest, ProjectFile, SaveRequest, SharedFilePicker};
use bae_ui::{Actions, PanelContext, tr};
use bae_ui_panels::table::{Is, Part, Side, Step, Value, Values, Window};
use bae_ui_panels::{import, media_library};
use egui::Ui;
use serde_json::json;

mod exchange;
mod extras;
mod jobs;
mod preview;
mod queue;

pub(crate) use exchange::{EDL_WINDOW, EXCHANGE, MARKERS_WINDOW, ZH as OTHERS_ZH, run as exchange};
pub(crate) use jobs::{
    EXTRACT, FRAME, MOVES, PROXIES, PROXY_WINDOW, RENDER, RENDER_WINDOW, SHOTS, SHOTS_WINDOW,
    TRACK, run as other,
};

use extras::{Extras, Picked};
use preview::{Fit, Marked, Preview};
pub(crate) use queue::{PROGRESS, Progress};
use queue::{Queue, Work};

use crate::actions;
use crate::captions;
use crate::monitor::Kit;
use crate::session::{EditSession, SharedEdit};
use crate::timecode::timecode;

/// The panel of the table.
pub(crate) const PAGE: &str = "pr.export";

/// The formats there are: what the table calls them, and what is written.
const FORMATS: [(&str, &str, ExportFormat); 7] = [
    ("h264", "H.264", ExportFormat::H264),
    ("hevc", "HEVC (H.265)", ExportFormat::Hevc),
    ("wave", "Waveform Audio", ExportFormat::Wav),
    // (A folder with a file for every picture.)
    ("png", "PNG", ExportFormat::Png),
    ("jpeg", "JPEG", ExportFormat::Jpeg),
    ("tiff", "TIFF", ExportFormat::Tiff),
    ("exr", "OpenEXR", ExportFormat::Exr),
];
/// And those QuickTime can be: the best that this computer has first.
const QUICKTIME: &str = "quicktime";
const CODECS: [(&str, &str, ExportFormat); 6] = [
    ("prores_422", "Apple ProRes 422", ExportFormat::ProRes422),
    ("prores_422_hq", "Apple ProRes 422 HQ", ExportFormat::ProRes),
    ("prores_4444", "Apple ProRes 4444", ExportFormat::ProRes4444),
    ("animation", "Animation", ExportFormat::QuickTimeAnimation),
    ("h264", "H.264", ExportFormat::QuickTimeH264),
    ("hevc", "HEVC (H.265)", ExportFormat::QuickTimeHevc),
];

/// What the page says to write.
fn format_of(values: &Values) -> ExportFormat {
    let (all, chosen): (&[(&str, &str, ExportFormat)], _) = match text(values, "format") {
        QUICKTIME => (&CODECS, text(values, "video_codec")),
        own => (&FORMATS, own),
    };
    let own = all.iter().find(|f| f.0 == chosen);
    let own = own.or_else(|| all.iter().find(|f| is_there(f.2)));
    own.map_or(ExportFormat::H264, |f| f.2)
}

/// Whether so many bits a second are asked for.
fn is_coded(format: ExportFormat) -> bool {
    use ExportFormat::{H264, Hevc, QuickTimeH264, QuickTimeHevc};
    matches!(format, H264 | Hevc | QuickTimeH264 | QuickTimeHevc)
}

/// Presets with a size of their own: how many pixels the shorter side has. (The shape stays.)
const SIZED: [(&str, &str, u32); 7] = [
    ("hq_2160", "High Quality 2160p 4K", 2160),
    ("hq_1080", "High Quality 1080p HD", 1080),
    ("hq_720", "High Quality 720p HD", 720),
    ("hq_480", "High Quality 480p SD", 480),
    ("youtube_2160", "YouTube 2160p 4K Ultra HD", 2160),
    ("youtube_1080", "YouTube 1080p Full HD", 1080),
    ("youtube_720", "YouTube 720p HD", 720),
];

fn sized(values: &Values, of: [u32; 2]) -> Option<[u32; 2]> {
    let preset = text(values, "preset");
    let own = SIZED.iter().find(|p| p.0 == preset);
    let (.., side) = own.filter(|_| is_coded(format_of(values)))?;
    let by = f64::from(*side) / f64::from(of[0].min(of[1]).max(1));
    let one = |n: u32| ((f64::from(n) * by / 2.0).round() as u32 * 2).max(2);
    Some(of.map(one))
}

/// Whether this computer can write it.
fn is_there(format: ExportFormat) -> bool {
    #[cfg(windows)]
    {
        use bae_media::VideoCodec;
        use bae_media::media_foundation::encoder_available;
        match format {
            ExportFormat::H264 | ExportFormat::QuickTimeH264 => encoder_available(VideoCodec::H264),
            ExportFormat::Hevc | ExportFormat::QuickTimeHevc => encoder_available(VideoCodec::Hevc),
            _ => is_everywhere(format),
        }
    }
    #[cfg(not(windows))]
    {
        is_everywhere(format) || cfg!(target_os = "macos")
    }
}

/// What is written without anything of the system.
fn is_everywhere(format: ExportFormat) -> bool {
    format.is_image() || matches!(format, ExportFormat::Wav | ExportFormat::QuickTimeAnimation)
}

/// The sequence in front, and what of it is exported.
#[derive(Clone)]
struct Of {
    path: PrimPath,
    name: String,
    size: [u32; 2],
    rate: FrameRate,
    range: TimeRange,
    /// It says something: a caption track that is turned on has one.
    says: bool,
}

/// What becomes of the captions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Captions {
    Burn,
    /// A file beside the film.
    Sidecar,
    None,
}

impl Of {
    fn new(session: &EditSession, values: &Values, own: Marked) -> Option<Self> {
        let t = session.timeline()?;
        let s = &t.sequence;
        let whole = TimeRange::new(Time::ZERO, t.duration());
        let some = |from: Option<Time>, to: Option<Time>| {
            let to = to.unwrap_or(whole.end).min(whole.end);
            TimeRange::new(from.unwrap_or(Time::ZERO), to)
        };
        let range = match range_of(values, s) {
            "marks" => some(s.mark_in, s.mark_out),
            "work_area" => some(s.work_in, s.work_out),
            "custom" => own.range(whole.end),
            _ => whole,
        };
        Some(Of {
            path: s.path.clone(),
            name: s.name.clone(),
            size: s.size,
            rate: s.frame_rate,
            range,
            says: captions::tracks(t).any(|t| t.info.enabled && !t.clips().is_empty()),
        })
    }
}

/// What was chosen; while nobody did, from the in to the out point where there is one.
fn range_of<'v>(values: &'v Values, s: &SequenceInfo) -> &'v str {
    match text(values, "range") {
        "" if s.mark_in.is_some() || s.mark_out.is_some() => "marks",
        "" => "source",
        chosen => chosen,
    }
}

fn text<'v>(values: &'v Values, id: &str) -> &'v str {
    values.get(id).and_then(Value::text).unwrap_or_default()
}

fn number(values: &Values, id: &str) -> f64 {
    values.get(id).and_then(Value::number).unwrap_or(0.0)
}

fn on(values: &Values, id: &str) -> bool {
    values.get(id) == Some(&Value::On(true))
}

/// What the page says to write.
#[derive(Clone, Debug, PartialEq)]
struct Wish {
    format: ExportFormat,
    size: [u32; 2],
    rate: FrameRate,
    bit_rate: Option<u64>,
    /// How often a second, how many bits and how many channels; `None`: no sound.
    sound: Option<(u32, u16, u16)>,
    captions: Captions,
    fit: Fit,
    extras: Extras,
}

impl Wish {
    fn of(values: &Values, of: &Of) -> Self {
        let format = format_of(values);
        let size = match on(values, "match_size") {
            true => of.size,
            false => ["width", "height"].map(|side| number(values, side).max(2.0) as u32),
        };
        let size = sized(values, of.size).unwrap_or(size);
        // (These two keep a colour for every four pixels: they take no odd size, a sequence's
        // neither.)
        let halves = is_coded(format);
        let size = match halves {
            true => size.map(|n| n.next_multiple_of(2)),
            false => size,
        };
        let rate = match on(values, "match_rate") {
            true => of.rate,
            false => rate_of(number(values, "rate")),
        };
        let bits = match text(values, "sample_size") {
            "24" => 24,
            "32" | "float" => 32,
            _ => 16,
        };
        let hertz = text(values, "sample_rate").parse().unwrap_or(48_000);
        let channels = if text(values, "channels") == "mono" {
            1
        } else {
            2
        };
        let is_sound = format == ExportFormat::Wav;
        let bit_rate = match text(values, "preset") {
            "" | "custom" => number(values, "bitrate").max(0.19),
            preset => usual_rate(preset, size, rate),
        };
        Wish {
            format,
            size,
            rate,
            bit_rate: halves.then_some((bit_rate * 1e6) as u64),
            sound: (is_sound || (on(values, "audio_on") && !format.is_image()))
                .then_some((hertz, bits, channels)),
            captions: match text(values, "captions") {
                _ if !on(values, "captions_on") => Captions::None,
                "none" => Captions::None,
                "sidecar" => Captions::Sidecar,
                _ => Captions::Burn,
            },
            fit: Fit::of(values),
            extras: Extras::default(),
        }
    }

    fn settings(&self, of: &Of, file: &Path) -> ExportSettings {
        let mut settings = ExportSettings::new(self.format, file);
        settings.bit_rate = self.bit_rate;
        (settings.resize, settings.crop) = self.fit.settings(of.size, self.size);
        match self.sound {
            Some((rate, bits, channels)) => {
                settings.audio.output = AudioOutput::On;
                (settings.audio.rate, settings.audio.bits) = (rate, bits);
                settings.audio.channels = channels;
            }
            None => settings.audio.output = AudioOutput::Off,
        }
        settings
    }

    /// When each picture is: from the beginning of what is exported on.
    fn times(&self, of: &Of) -> Vec<(Option<i64>, Time)> {
        let long = (of.range.end - of.range.start).max(Time::ZERO);
        let frames = self
            .rate
            .time_to_frame(long + self.rate.frame_duration() - Time(1));
        let at = |n| of.range.start + self.rate.frame_to_time(n);
        let same = self.rate == of.rate;
        let named = |n| (same.then(|| of.rate.time_to_frame(at(n))), at(n));
        (0..frames).map(named).collect()
    }
}

/// 23.976 and its like are what they mean.
fn rate_of(fps: f64) -> FrameRate {
    let near = (fps * 1.001).round();
    let whole = fps.round();
    if (fps - whole).abs() > 1e-6 && (fps * 1.001 - near).abs() < 0.01 {
        return FrameRate {
            num: near as u32 * 1000,
            den: 1001,
        };
    }
    FrameRate {
        num: (fps.clamp(1.0, 240.0) * 1000.0).round() as u32,
        den: 1000,
    }
}

/// How many millions of bits a second a picture so large gets.
fn usual_rate(preset: &str, size: [u32; 2], rate: FrameRate) -> f64 {
    // (What YouTube asks for, from 48 pictures a second on more.)
    if preset.starts_with("youtube") {
        let fast = rate.as_f64() >= 47.0;
        return match size[0].min(size[1]) {
            0..=720 => [5.0, 7.5],
            721..=1080 => [8.0, 12.0],
            1081..=1440 => [16.0, 24.0],
            _ => [45.0, 68.0],
        }[usize::from(fast)];
    }
    let pixels = f64::from(size[0]) * f64::from(size[1]) * rate.as_f64();
    let each = match preset {
        "match_medium" => 0.1,
        "match_low" => 0.05,
        _ => 0.2,
    };
    ((pixels * each / 1e6) * 100.0)
        .round()
        .clamp(50.0, 30_000.0)
        / 100.0
}

/// As a file can be called on every computer.
pub(crate) fn file_name(name: &str) -> String {
    let good = |c: char| !(c.is_control() || r#"<>:"/\|?*"#.contains(c));
    let name: String = name.chars().filter(|c| good(*c)).collect();
    let name = name.trim().trim_end_matches('.');
    match name.is_empty() {
        true => "Untitled".to_owned(),
        false => name.to_owned(),
    }
}

/// `folder/name.ext`, with a number behind it where there is one already.
fn free(folder: &Path, name: &str, ext: &str) -> PathBuf {
    free_of(folder, name, ext, |_| false)
}

/// The same where some are `taken` that are not there yet.
fn free_of(folder: &Path, name: &str, ext: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    // (A folder has none.)
    let dot = if ext.is_empty() { "" } else { "." };
    let more = (2..).map(|n| folder.join(format!("{name}_{n}{dot}{ext}")));
    let mut all = std::iter::once(folder.join(format!("{name}{dot}{ext}"))).chain(more);
    let free = all.find(|p| !p.exists() && !taken(p));
    free.expect("there is no end of them")
}

/// Where films go while nobody says: beside the project, else where the computer keeps them.
pub(crate) fn usual_folder(resources: &Resources) -> PathBuf {
    let project = resources.get::<ProjectFile>().and_then(|p| p.get());
    let beside = project.and_then(|p| Some(p.parent()?.to_owned()));
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    let home = home.map(PathBuf::from);
    let films = ["Videos", "Movies"].into_iter();
    let films = films.filter_map(|f| Some(home.as_ref()?.join(f)));
    let mut all = beside.into_iter().chain(films).chain(home.clone());
    all.find(|p| p.is_dir()).unwrap_or_else(std::env::temp_dir)
}

/// A file of the project that would be written over.
fn is_used(stage: &Stage, file: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let Some(file) = real(file) else {
        return false;
    };
    let all = stage.prims_of(&PrimType::ASSET);
    all.iter().any(|item| {
        let own = stage.prim(item).and_then(|v| AssetFile::from_prim(&v));
        own.is_some_and(|own| {
            let own = bae_model::asset::known(&own.original);
            real(Path::new(&*own)).as_ref() == Some(&file)
        })
    })
}

/// How a file came out.
#[derive(Clone, Debug, PartialEq)]
enum End {
    /// It is there; what is not in it as it should be.
    Made(Vec<String>),
    Stopped,
    Failed(String),
}

/// What the window says while something is made, and when it is.
#[derive(Clone, Copy)]
struct Words {
    going: &'static str,
    over: &'static str,
}

const EXPORTS: Words = Words {
    going: "Exporting",
    over: "Exported",
};

/// A file that is made now, or was.
struct Running {
    words: Words,
    file: PathBuf,
    frames: usize,
    done: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    began: Instant,
    end: Arc<Mutex<Option<End>>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The exporter: of the page, and of the window that says how far it is.
#[derive(Clone)]
pub(crate) struct Exports {
    session: SharedEdit,
    kit: Kit,
    running: Arc<Mutex<Option<Running>>>,
    /// Those that are made while the user goes on working.
    queue: Queue,
}

/// What films are made with, on another thread.
struct Maker {
    read: Box<dyn FnOnce() -> bae_model::Result<Stage> + Send>,
    gpu: Option<Arc<GpuContext>>,
    kit: Kit,
    project: Option<PathBuf>,
}

/// A film of the project.
struct Film {
    gpu: Arc<GpuContext>,
    kit: Kit,
    project: Option<PathBuf>,
    of: Of,
    wish: Wish,
    file: PathBuf,
}

impl Film {
    /// A folder with a file for every picture. (One picture alone is a file that says so.)
    fn is_folder(&self) -> bool {
        let ext = self.file.extension();
        let own = |e: &std::ffi::OsStr| e.eq_ignore_ascii_case(self.wish.format.extension());
        self.wish.format.is_image() && !ext.is_some_and(own)
    }

    /// Under another name first: what has the file's name is whole.
    fn run(self, stage: &mut Stage, stop: &Arc<AtomicBool>, done: &AtomicUsize) -> End {
        let ext = self.wish.format.extension();
        let folder = self.is_folder();
        let name = match folder {
            true => self.file.file_name(),
            false => self.file.file_stem(),
        };
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        let part = match folder {
            true => format!(".{name}.part"),
            false => format!(".{name}.part.{ext}"),
        };
        let part = self.file.with_file_name(part);
        let file = self.file.clone();
        let into = match folder {
            // (A `#` stands for a figure of the number.)
            true => part.join(format!("{}_####.{ext}", name.replace('#', ""))),
            false => part.clone(),
        };
        if folder && let Err(why) = std::fs::create_dir_all(&part) {
            return End::Failed(format!("{}: {why}", part.display()));
        }
        let written = self.write(stage, &into, stop, done);
        let whole = matches!(&written, Ok((report, _)) if !report.stopped);
        if !whole || stop.load(Ordering::Acquire) {
            _ = match folder {
                true => std::fs::remove_dir_all(&part),
                false => std::fs::remove_file(&part),
            };
            return match written {
                Err(why) if !stop.load(Ordering::Acquire) => End::Failed(why),
                _ => End::Stopped,
            };
        }
        if let Err(why) = std::fs::rename(&part, &file) {
            return End::Failed(format!("{}: {why}", part.display()));
        }
        let Ok((report, said)) = written else {
            return End::Stopped;
        };
        let mut missing = left_out(&report);
        let folder = file.parent().unwrap_or(Path::new("."));
        for (track, text) in said {
            let beside = free(folder, &format!("{name}{track}"), "srt");
            if let Err(why) = std::fs::write(&beside, text) {
                missing.push(format!("{}: {why}", beside.display()));
            }
        }
        End::Made(missing)
    }

    fn write(
        self,
        stage: &mut Stage,
        part: &Path,
        stop: &Arc<AtomicBool>,
        done: &AtomicUsize,
    ) -> Result<(ExportReport, Vec<(String, String)>), String> {
        let said = match self.wish.captions {
            Captions::Sidecar => sidecars(stage, &self.of),
            _ => Vec::new(),
        };
        if self.wish.captions != Captions::Burn && self.of.says {
            bae_edit::captions::hide(stage).map_err(|e| e.to_string())?;
        }
        self.wish.extras.put(stage, &self.of, &self.file)?;
        let config = RendererConfig {
            batch: true,
            ..RendererConfig::default()
        };
        let mut renderer = Renderer::with_config(self.gpu, config);
        // (The window gets its share of the graphics card.)
        renderer.yield_to_ui(true);
        for entry in self.kit.sources.snapshot().iter() {
            renderer.providers_mut().register(entry.item().clone());
        }
        renderer.sync_effects(&self.kit.effects);
        let assets = AssetFiles::open(self.project.as_deref());
        let mut evaluator = AnimEvaluator::new(None).with_assets(assets);
        let request = RenderRequest {
            purpose: RenderPurpose::Final,
            ..RenderRequest::full()
        };
        let times = self.wish.times(&self.of);
        let mut settings = self.wish.settings(&self.of, part);
        if let Some(target) = self.wish.extras.level.filter(|_| self.wish.sound.is_some()) {
            // (All of it is listened to first.)
            let (rate, channels) = (settings.audio.rate, settings.audio.channels);
            let range = [self.of.range.start, self.of.range.end];
            let [from, to] = range.map(|t| bae_media::audio::time_to_sample(t, rate));
            let file = |asset: &bae_model::PrimView<'_>| evaluator.footage_file(asset);
            let mut mix = bae_media::mix::AudioMix::with_files(stage, &self.of.path, &file);
            let goes_on = |_| !stop.load(Ordering::Acquire);
            let how = (rate, channels == 1);
            let level = Level::of(&mut mix, (from, to), how, target, goes_on);
            settings.level = level.map_err(|e| e.to_string())?.map(Arc::new);
        }
        let job = ExportJob {
            stage,
            comp: &self.of.path,
            times: &times,
            rate: self.wish.rate,
            request: &request,
            settings: &settings,
            encoders: None,
            preview: None,
        };
        let mut one = |_: &ExportedFrame| {
            done.fetch_add(1, Ordering::Relaxed);
        };
        let report = export_frames(&mut renderer, &mut evaluator, &job, Some(stop), &mut one);
        Ok((report.map_err(|why| wrong(&why))?, said))
    }
}

/// A subtitle file for each caption track that is turned on: what is behind the film's name in
/// its own, and what it says.
fn sidecars(stage: &Stage, of: &Of) -> Vec<(String, String)> {
    let Some(t) = Timeline::read(stage, &of.path) else {
        return Vec::new();
    };
    let own = captions::tracks(&t).filter(|t| t.info.enabled && !t.clips().is_empty());
    let own = own.enumerate().map(|(i, track)| {
        let cues = bae_edit::captions::cues(&t, &track.info.path);
        let cues = bae_edit::captions::within(cues, of.range);
        let behind = match i {
            0 => String::new(),
            _ => format!("_C{}", track.info.number),
        };
        (behind, bae_edit::srt::write(&cues))
    });
    own.collect()
}

/// What of an export is not as the timeline shows it.
fn left_out(report: &ExportReport) -> Vec<String> {
    let films = report.failed_footage.iter();
    let films = films.map(|f| {
        tr("“{file}” could not be read: there are color bars in its place.")
            .replace("{file}", &f.file)
    });
    let effects = report.failed_effects.iter();
    let effects = effects.map(|e| {
        tr("The effect “{effect}” is missing in some pictures.").replace("{effect}", &e.effect)
    });
    films.chain(effects).collect()
}

fn wrong(why: &RenderError) -> String {
    match why {
        RenderError::Write { path, source } => {
            let file = path.display().to_string();
            match source.kind() {
                std::io::ErrorKind::StorageFull => tr("There is no room on the disk for “{file}”."),
                std::io::ErrorKind::PermissionDenied => tr("“{file}” may not be written there."),
                _ => return format!("{file}: {source}"),
            }
            .replace("{file}", &file)
        }
        RenderError::EncodeSize { codec, size } => {
            tr("{codec} cannot be made as large as {size} on this computer.")
                .replace("{codec}", codec)
                .replace("{size}", &format!("{} × {}", size[0], size[1]))
        }
        why => why.to_string(),
    }
}

impl Exports {
    pub fn new(session: SharedEdit, kit: Kit) -> Self {
        Exports {
            session,
            kit,
            running: Arc::default(),
            queue: Queue::default(),
        }
    }

    fn running(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn maker(&self, cx: &PanelContext<'_>) -> Maker {
        Maker {
            read: cx.stage.snapshot_reader(),
            gpu: cx.resources.get::<Arc<GpuContext>>().cloned(),
            kit: self.kit.clone(),
            project: cx.resources.get::<ProjectFile>().and_then(|p| p.get()),
        }
    }

    /// What makes a film of the project as it is now, and how many pictures that has. `import`:
    /// it comes into the project then. `None`: it cannot be made here, the user knows why.
    fn film(
        &self,
        cx: &mut PanelContext<'_>,
        (of, wish, import): (Of, Wish, bool),
        file: PathBuf,
    ) -> Option<(usize, Work)> {
        let maker = self.maker(cx);
        let Some(gpu) = maker.gpu else {
            cx.notice("There is no graphics card to export with.");
            return None;
        };
        let frames = wish.times(&of).len();
        let film = Film {
            gpu,
            kit: maker.kit,
            project: maker.project,
            of,
            wish,
            file: file.clone(),
        };
        let habits = self.session.lock().habits;
        let into = cx.resources.get::<Actions>().cloned().filter(|_| import);
        let into = into.map(|actions| {
            let defaults = crate::project::defaults(cx, habits);
            (actions, defaults, media_library::for_reading(cx.resources))
        });
        let read = maker.read;
        let work = move |stop: &Arc<AtomicBool>, done: &AtomicUsize| {
            let mut stage = match read() {
                Ok(stage) => stage,
                Err(why) => return End::Failed(why.to_string()),
            };
            let end = film.run(&mut stage, stop, done);
            if let (End::Made(_), Some((actions, defaults, library))) = (&end, into) {
                for inv in import::read(&[file], None, &defaults, &library) {
                    actions.send(inv);
                }
            }
            end
        };
        Some((frames, Box::new(work)))
    }

    fn start(&self, cx: &mut PanelContext<'_>, of: Of, wish: Wish, file: PathBuf) {
        if let Some((frames, work)) = self.film(cx, (of, wish, false), file.clone()) {
            self.work(cx, EXPORTS, file, frames, work);
        }
    }

    /// Does `work` on another thread while the window says how far it is.
    fn work(
        &self,
        cx: &mut PanelContext<'_>,
        words: Words,
        file: PathBuf,
        frames: usize,
        work: impl FnOnce(&Arc<AtomicBool>, &AtomicUsize) -> End + Send + 'static,
    ) {
        let running = Running {
            words,
            file,
            frames,
            done: Arc::default(),
            stop: Arc::default(),
            began: Instant::now(),
            end: Arc::default(),
        };
        let (done, stop, end) = (
            running.done.clone(),
            running.stop.clone(),
            running.end.clone(),
        );
        let all = move || {
            // (Whatever goes wrong in there: the window says so, and does not wait for ever.)
            let run = std::panic::AssertUnwindSafe(|| work(&stop, &done));
            let how = std::panic::catch_unwind(run)
                .unwrap_or_else(|_| End::Failed(tr("The exporter stopped working.").to_owned()));
            *end.lock().unwrap_or_else(PoisonError::into_inner) = Some(how);
        };
        let thread = std::thread::Builder::new().name("export".into());
        match thread.spawn(all) {
            Ok(_) => *self.running() = Some(running),
            Err(why) => cx.notice(why.to_string()),
        }
    }
}

impl bae_ui::DialogHost for Exports {
    fn is_open(&self, _: &Resources) -> bool {
        self.running().is_some()
    }

    /// How far it is, with a button that stops it; then where the file is, or why there is none.
    fn ui(&self, ctx: &egui::Context, _: &mut PanelContext<'_>) {
        let mut running = self.running();
        let Some(job) = running.as_ref() else {
            return;
        };
        let ended = || {
            let end = job.end.lock().unwrap_or_else(PoisonError::into_inner);
            end.clone()
        };
        let end = ended();
        if end == Some(End::Stopped) {
            *running = None;
            return;
        }
        // (What is over at once does not flash.)
        if end.is_none() && job.began.elapsed() < Duration::from_millis(250) {
            return ctx.request_repaint_after(Duration::from_millis(50));
        }
        let shown = egui::Modal::new(egui::Id::new("bpr.export")).show(ctx, |ui| {
            ui.set_width(420.0);
            match &end {
                None => going(ui, job),
                Some(end) => over(ui, job, end),
            }
        });
        let away = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if shown.inner || away {
            match end {
                None => job.stop.store(true, Ordering::Release),
                Some(_) => *running = None,
            }
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

/// `true`: it is to stop.
fn going(ui: &mut Ui, job: &Running) -> bool {
    let done = job.done.load(Ordering::Relaxed);
    ui.heading(tr(job.words.going));
    if !job.file.as_os_str().is_empty() {
        ui.label(job.file.display().to_string());
    }
    let part = done as f32 / job.frames.max(1) as f32;
    ui.add(egui::ProgressBar::new(part).show_percentage());
    let said = tr("Picture {done} of {all}")
        .replace("{done}", &done.to_string())
        .replace("{all}", &job.frames.to_string());
    let gone = job.began.elapsed();
    let left = match done >= 25 && gone > Duration::from_secs(3) {
        true => {
            let left =
                gone.as_secs_f64() / done as f64 * (job.frames - done.min(job.frames)) as f64;
            let left = left.ceil() as u64;
            tr("about {left} left").replace("{left}", &format!("{}:{:02}", left / 60, left % 60))
        }
        false => String::new(),
    };
    ui.horizontal(|ui| {
        ui.label(said);
        ui.weak(left);
    });
    let stops = job.stop.load(Ordering::Acquire);
    let word = if stops { "Stopping..." } else { "Cancel" };
    ui.add_enabled(!stops, egui::Button::new(tr(word)))
        .clicked()
}

/// `true`: it has been read.
fn over(ui: &mut Ui, job: &Running, end: &End) -> bool {
    match end {
        End::Made(missing) => {
            ui.heading(tr(job.words.over));
            if !job.file.as_os_str().is_empty() {
                ui.label(job.file.display().to_string());
            }
            for line in missing {
                ui.label(line);
            }
        }
        End::Failed(why) => {
            ui.heading(tr("Not exported"));
            ui.label(why);
        }
        End::Stopped => {}
    }
    ui.button(tr("OK")).clicked()
}

/// The page itself: what its controls say.
pub(crate) struct Page {
    exports: Exports,
    values: Values,
    /// The user's own name and place for the file; `sure`: also over one that is there.
    name: Option<String>,
    folder: Option<PathBuf>,
    sure: Option<PathBuf>,
    /// The part of the sequence that was marked here.
    marked: Marked,
    preview: Preview,
    picked: Picked,
}

impl Page {
    pub fn new(exports: Exports, window: &'static Window) -> Self {
        let mut values = Values::new();
        window.each(&mut |part| {
            values.extend(part.is.clone().map(|v| (part.id, v)));
        });
        // (What a table does not say is its first choice.)
        for (id, first) in [
            ("preset", "match_high"),
            ("channels", "stereo"),
            ("captions", "burn"),
            ("caption_format", "srt"),
            ("scale", "fit"),
        ] {
            values
                .entry(id)
                .or_insert_with(|| Value::Text(first.into()));
        }
        Page {
            exports,
            values,
            name: None,
            folder: None,
            sure: None,
            marked: Marked::default(),
            preview: Preview::default(),
            picked: Picked::default(),
        }
    }

    fn of(&self) -> Option<Of> {
        Of::new(&self.exports.session.lock(), &self.values, self.marked)
    }

    fn wish(&self, of: &Of) -> Wish {
        Wish {
            extras: Extras::of(&self.values, &self.picked),
            ..Wish::of(&self.values, of)
        }
    }

    fn format(&self) -> ExportFormat {
        format_of(&self.values)
    }

    /// What the file is called behind its name. Empty: it is a folder with many.
    fn ext(&self) -> &'static str {
        let format = self.format();
        if format.is_image() {
            ""
        } else {
            format.extension()
        }
    }

    fn name(&self, of: Option<&Of>) -> String {
        let own = self.name.clone().filter(|n| !n.trim().is_empty());
        // (A sequence made of a film has the name of its file.)
        let bare = |name: &str| {
            let path = Path::new(name);
            let ext = path.extension().map(|e| e.to_ascii_lowercase());
            let is = |e: &str| ext.as_ref().is_some_and(|ext| ext == e);
            let film = ["mov", "mp4", "mxf", "avi", "mkv", "wav", "mp3", "m4a"];
            let stem = path.file_stem().filter(|_| film.iter().any(|e| is(e)));
            stem.map_or_else(|| name.to_owned(), |s| s.to_string_lossy().into_owned())
        };
        let usual = || of.map_or_else(String::new, |of| bare(&of.name));
        file_name(&own.unwrap_or_else(usual))
    }

    fn folder(&self, resources: &Resources) -> PathBuf {
        let own = self.folder.clone();
        own.unwrap_or_else(|| usual_folder(resources))
    }

    fn choose_place(&mut self, cx: &PanelContext<'_>) {
        let of = self.of();
        let ext = self.ext();
        if ext.is_empty() {
            // (The folder with the pictures gets the name of the page.)
            let request = OpenRequest {
                title: tr("Export").to_owned(),
                folders: true,
                ..OpenRequest::default()
            };
            let chosen = SharedFilePicker::open(cx.resources, &request);
            self.folder = chosen.into_iter().next().or(self.folder.take());
            return;
        }
        let request = SaveRequest {
            title: tr("Export").to_owned(),
            filters: vec![(ext.to_uppercase(), vec![ext.to_owned()])],
            directory: Some(self.folder(cx.resources)),
            file_name: format!("{}.{ext}", self.name(of.as_ref())),
        };
        let Some(mut file) = SharedFilePicker::save(cx.resources, &request) else {
            return;
        };
        if file
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case(ext))
        {
            file = file.with_file_name(format!(
                "{}.{ext}",
                file.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        self.name = file
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned());
        self.folder = file.parent().map(Path::to_owned);
        // (The system's window has asked, if there is such a file.)
        self.sure = Some(file);
    }

    /// `later`: it waits for its turn while the user goes on.
    fn export(&mut self, cx: &mut PanelContext<'_>, later: bool) {
        let Some(of) = self.of() else {
            return cx.notice("No sequence is open.");
        };
        let wish = self.wish(&of);
        if wish.times(&of).is_empty() {
            return cx.notice("There is nothing in the sequence to export.");
        }
        let (folder, name) = (self.folder(cx.resources), self.name(Some(&of)));
        let ext = self.ext();
        let dot = if ext.is_empty() { "" } else { "." };
        let wanted = folder.join(format!("{name}{dot}{ext}"));
        let file = match self.sure.take() == Some(wanted.clone()) {
            true => wanted,
            false => free_of(&folder, &name, ext, |file| self.exports.queue.has(file)),
        };
        if is_used(cx.stage, &file) {
            return cx.notice("This file is used in the project. Choose another name.");
        }
        let import = on(&self.values, "import") && !ext.is_empty();
        let called = file.file_name().unwrap_or_default().to_string_lossy();
        let called = format!("{} → {called}", of.name);
        let film = self.exports.film(cx, (of, wish, import), file.clone());
        let Some((frames, work)) = film else { return };
        if later {
            self.exports.queue.put(called, file, frames, work);
            return cx.open_panel(PROGRESS);
        }
        self.exports.work(cx, EXPORTS, file, frames, work);
    }

    /// Of a control that is made: what it says. `None`: it is not.
    fn now(&self, cx: &PanelContext<'_>, id: &str) -> Option<Is> {
        let of = self.of();
        let own = || self.values.get(id).cloned().map(Is::Now);
        let of_picture = self.format() != ExportFormat::Wav;
        let coded = is_coded(self.format());
        let images = self.format().is_image();
        let own_size = of.as_ref().and_then(|of| sized(&self.values, of.size));
        let when = |is: bool| match is {
            true => own(),
            false => Some(Is::Idle(self.values.get(id).cloned())),
        };
        let says = |text: String| Some(Is::Now(Value::Text(text)));
        let about = |of: &Of, wish: &Wish| {
            let long = timecode(of.rate, of.range.end - of.range.start);
            let sound = wish
                .sound
                .map_or(String::new(), |(rate, ..)| format!(", {} Hz", rate));
            let picture = match of_picture {
                true => format!(
                    "{} × {}, {} fps, ",
                    wish.size[0],
                    wish.size[1],
                    (wish.rate.as_f64() * 1000.0).round() / 1000.0
                ),
                false => String::new(),
            };
            format!("{picture}{long}{sound}")
        };
        match id {
            "media_file" => Some(Is::Idle(Some(Value::On(true)))),
            "file_name" => says(self.name(of.as_ref())),
            "place" => says(self.folder(cx.resources).display().to_string()),
            "location" => Some(Is::Now(Value::On(false))),
            "preset" => when(coded),
            "format" => own(),
            "range" => {
                let session = self.exports.session.lock();
                let s = session.timeline().map(|t| &t.sequence);
                says(s.map_or("source", |s| range_of(&self.values, s)).to_owned())
            }
            "video_codec" => match CODECS.iter().find(|c| c.2 == self.format()) {
                Some((name, ..)) => says((*name).to_owned()),
                None => own(),
            },
            "match_size" if own_size.is_some() => Some(Is::Now(Value::On(false))),
            "width" if own_size.is_some() => own_size.map(|s| Is::Now(Value::Number(s[0].into()))),
            "height" if own_size.is_some() => own_size.map(|s| Is::Now(Value::Number(s[1].into()))),
            "match_size" | "match_rate" | "width" | "height" | "rate" => when(of_picture),
            "bitrate" => {
                let wish = of.as_ref().map(|of| Wish::of(&self.values, of));
                match wish.and_then(|w| w.bit_rate).filter(|_| coded) {
                    Some(rate) => Some(Is::Now(Value::Number(rate as f64 / 1e6))),
                    None => when(coded),
                }
            }
            "captions_on" | "captions" => when(of_picture && of.as_ref().is_some_and(|of| of.says)),
            "caption_format" => own(),
            "audio_on" => when(of_picture && !images),
            "sample_rate" | "channels" => own(),
            "sample_size" => when(!coded && !images),
            "source_name" => says(of.map_or_else(String::new, |of| of.name)),
            "source_picture" => says(of.map_or_else(
                || tr("No sequence").to_owned(),
                |of| {
                    let long = timecode(of.rate, of.range.end - of.range.start);
                    format!(
                        "{} × {}, {} fps, {long}",
                        of.size[0],
                        of.size[1],
                        of.rate.as_f64()
                    )
                },
            )),
            "output_picture" => {
                says(of.map_or_else(String::new, |of| about(&of, &Wish::of(&self.values, &of))))
            }
            "effects_on" => own(),
            "lut" | "image_overlay" | "name_overlay" | "timecode_overlay" => when(of_picture),
            "loudness" => when(!of_picture || (!images && on(&self.values, "audio_on"))),
            "look_file" | "image_file" => Some(Is::Now(Value::On(false))),
            "look_name" => says(called(self.picked.look.as_ref().map(|(name, _)| name))),
            "image_name" => says(called(self.picked.image.as_ref().map(|(name, _)| name))),
            _ if extras::OWN.contains(&id) => own(),
            "import" if images => when(false),
            "import" => own().or(Some(Is::Now(Value::On(false)))),
            "scale" => when(of_picture),
            "play" => Some(match of {
                Some(_) => {
                    let plays = self.exports.session.lock().plays().is_some();
                    Is::Now(Value::On(plays))
                }
                None => Is::Idle(None),
            }),
            "mark_in" | "mark_out" | "step_back" | "step_forward" => Some(match of {
                Some(_) => Is::Now(Value::On(false)),
                None => Is::Idle(None),
            }),
            "export" | "queue" => {
                let long = of.is_some_and(|of| of.range.end > of.range.start);
                let free = id == "queue" || self.exports.running().is_none();
                Some(match long && free {
                    true => Is::Now(Value::On(false)),
                    false => Is::Idle(None),
                })
            }
            _ => None,
        }
    }
}

/// What a file is called that was chosen.
fn called(name: Option<&String>) -> String {
    name.map_or_else(|| tr("None").to_owned(), Clone::clone)
}

impl Side for Page {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        self.now(cx, control.id).unwrap_or(Is::NotDone)
    }

    fn set(&mut self, _: &mut PanelContext<'_>, control: &Part, value: Value, _: Step) {
        if control.id == "file_name" {
            self.name = value.text().map(str::to_owned);
            return;
        }
        // (Numbers of one's own begin with what they were.)
        if let Some(of) = self.of() {
            let wish = Wish::of(&self.values, &of);
            // (And a size of one's own with that of the preset.)
            let sized = sized(&self.values, of.size).is_some();
            let of_size = ["match_size", "width", "height"].contains(&control.id);
            if sized && of_size {
                self.values.insert("match_size", Value::On(false));
                self.values.insert("preset", Value::Text("custom".into()));
                let rate = wish.bit_rate.unwrap_or(10_000_000) as f64 / 1e6;
                self.values.insert("bitrate", Value::Number(rate));
                for (id, n) in ["width", "height"].into_iter().zip(wish.size) {
                    self.values.insert(id, Value::Number(n.into()));
                }
            }
            let mut own = |id, n| _ = self.values.insert(id, Value::Number(n));
            match (control.id, &value) {
                ("match_size", Value::On(false)) => {
                    own("width", wish.size[0].into());
                    own("height", wish.size[1].into());
                }
                ("match_rate", Value::On(false)) => {
                    own("rate", (wish.rate.as_f64() * 1000.0).round() / 1000.0);
                }
                ("preset", Value::Text(to)) if to == "custom" => {
                    own("bitrate", wish.bit_rate.unwrap_or(10_000_000) as f64 / 1e6);
                }
                _ => {}
            }
        }
        self.values.insert(control.id, value);
        // (Who gives it a number has no preset any more.)
        if control.id == "bitrate" {
            self.values.insert("preset", Value::Text("custom".into()));
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        match control.id {
            "location" => self.choose_place(cx),
            "look_file" => self.picked.choose_look(cx),
            "image_file" => {
                let habits = self.exports.session.lock().habits;
                self.picked.choose_image(cx, habits);
            }
            "export" => self.export(cx, false),
            "queue" => self.export(cx, true),
            "play" => cx.invoke_with(actions::PLAY, serde_json::Value::Null),
            "step_back" => cx.invoke_with(actions::STEP, json!({ "frames": -1 })),
            "step_forward" => cx.invoke_with(actions::STEP, json!({ "frames": 1 })),
            "mark_in" | "mark_out" => {
                let Some(of) = self.of() else { return };
                // (It begins with what was to be exported.)
                if text(&self.values, "range") != "custom" {
                    self.marked = Marked {
                        from: Some(of.range.start),
                        to: Some(of.range.end),
                    };
                    self.values.insert("range", Value::Text("custom".into()));
                }
                let now = self.exports.session.lock().playhead();
                let frame = of.rate.frame_duration();
                self.marked.set(now, frame, control.id == "mark_in");
            }
            _ => {}
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        if part.id != "picture" {
            return false;
        }
        let of = self.of();
        let film = of.map(|of| {
            let file = PathBuf::from(self.name(Some(&of)));
            let wish = self.wish(&of);
            (of, wish, file)
        });
        let film = film.as_ref();
        let film = film.map(|(of, wish, file)| (of, wish, file.as_path()));
        let from = (&self.exports.session, &self.exports.kit);
        self.preview.ui(ui, cx, from, film);
        true
    }

    /// What this computer can write, and what the pages of settings have besides.
    fn choices(&self, _: &PanelContext<'_>, control: &Part) -> Option<Vec<(String, String)>> {
        let pair = |(id, name): (&str, &str)| (id.to_owned(), tr_or(name));
        let some = |all: &[(&str, &str)]| Some(all.iter().copied().map(pair).collect());
        match control.id {
            "format" => {
                let there = FORMATS.iter().filter(|f| is_there(f.2));
                let all = there.map(|f| pair((f.0, f.1)));
                Some(all.chain([pair((QUICKTIME, "QuickTime"))]).collect())
            }
            "video_codec" => {
                let there = CODECS.iter().filter(|f| is_there(f.2));
                Some(there.map(|f| pair((f.0, f.1))).collect())
            }
            "preset" => {
                let own = SIZED.iter().map(|p| (p.0, p.1));
                let all = [
                    ("match_high", "Match Source - Adaptive High Bitrate"),
                    ("match_medium", "Match Source - Adaptive Medium Bitrate"),
                    ("match_low", "Match Source - Adaptive Low Bitrate"),
                ];
                let all = all.into_iter().chain(own);
                Some(all.chain([("custom", "Custom")]).map(pair).collect())
            }
            "sample_rate" => some(&[("44100", "44100 Hz"), ("48000", "48000 Hz")]),
            "channels" => some(&[("stereo", "Stereo"), ("mono", "Mono")]),
            "caption_format" => some(&[("srt", "SubRip Subtitle Format (.srt)")]),
            "range" => some(&[
                ("source", "Entire Source"),
                ("marks", "Source In/Out"),
                ("work_area", "Work Area"),
                ("custom", "Custom"),
            ]),
            _ => None,
        }
    }
}

/// A name of the table in the user's language, where it has another.
fn tr_or(name: &str) -> String {
    let Some(known) = NAMES.iter().find(|(en, _)| *en == name) else {
        return name.to_owned();
    };
    match bae_ui::i18n::lang() {
        bae_ui::i18n::Lang::Zh => known.1.to_owned(),
        _ => known.0.to_owned(),
    }
}

/// As the table has them.
const NAMES: &[(&str, &str)] = &[
    (
        "Match Source - Adaptive High Bitrate",
        "匹配源 - 自适应高比特率",
    ),
    (
        "Match Source - Adaptive Medium Bitrate",
        "匹配源 - 自适应中比特率",
    ),
    (
        "Match Source - Adaptive Low Bitrate",
        "匹配源 - 自适应低比特率",
    ),
    ("High Quality 2160p 4K", "高品质 2160p 4K"),
    ("High Quality 1080p HD", "高品质 1080p HD"),
    ("High Quality 720p HD", "高品质 720p HD"),
    ("High Quality 480p SD", "高品质 480p SD"),
    ("Animation", "动画"),
    ("Custom", "自定义"),
    ("Waveform Audio", "波形音频"),
    ("Stereo", "立体声"),
    ("Mono", "单声道"),
    ("Entire Source", "整个源"),
    ("Source In/Out", "源入点/出点"),
    ("Work Area", "工作区域"),
    ("SubRip Subtitle Format (.srt)", "SubRip 字幕格式（.srt）"),
];

pub(crate) const ZH: &[(&str, &str)] = &[
    ("Exporting", "正在导出"),
    ("Image Overlay", "图像叠加"),
    ("Picture {done} of {all}", "第 {done} 帧，共 {all} 帧"),
    ("about {left} left", "大约还要 {left}"),
    ("Stopping...", "正在停止……"),
    ("Exported", "导出好了"),
    ("Not exported", "没有导出"),
    ("The exporter stopped working.", "导出中途出错停下了。"),
    ("No sequence is open.", "没有打开的序列。"),
    (
        "There is nothing in the sequence to export.",
        "序列里没有可以导出的内容。",
    ),
    (
        "This file is used in the project. Choose another name.",
        "工程正在用这个文件，请换个名字。",
    ),
    (
        "There is no graphics card to export with.",
        "没有可以用来导出的显卡。",
    ),
    (
        "“{file}” could not be read: there are color bars in its place.",
        "“{file}” 读不出来，成片里那一段是彩条。",
    ),
    (
        "The effect “{effect}” is missing in some pictures.",
        "有些画面里没有“{effect}”这个效果。",
    ),
    (
        "There is no room on the disk for “{file}”.",
        "磁盘空间不够，写不下“{file}”。",
    ),
    (
        "“{file}” may not be written there.",
        "没有权限把“{file}”写到那里。",
    ),
    (
        "{codec} cannot be made as large as {size} on this computer.",
        "这台电脑做不了 {size} 这么大的 {codec}。",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn of(seconds: f64) -> Of {
        Of {
            path: PrimPath::new("/cut").unwrap(),
            name: "cut".into(),
            size: [1920, 1080],
            rate: FrameRate::FPS_25,
            range: TimeRange::new(Time::ONE_SECOND, Time::from_seconds(1.0 + seconds)),
            says: false,
        }
    }

    fn page() -> Values {
        let window = crate::windows::table(PAGE);
        let mut values = Values::new();
        window.each(&mut |part| {
            values.extend(part.is.clone().map(|v| (part.id, v)));
        });
        values
    }

    /// The pictures are those of the timeline, or as many as another rate has in the same time.
    #[test]
    fn as_many_pictures_as_there_is_time() {
        let mut values = page();
        let of = of(2.0);
        let wish = Wish::of(&values, &of);
        assert_eq!((wish.format, wish.size), (ExportFormat::H264, [1920, 1080]));
        let times = wish.times(&of);
        assert_eq!(times.len(), 50);
        assert_eq!(times[0], (Some(25), Time::ONE_SECOND));
        assert_eq!(times[49].0, Some(74));
        values.insert("match_rate", Value::On(false));
        values.insert("rate", Value::Number(29.97));
        let wish = Wish::of(&values, &of);
        assert_eq!((wish.rate.num, wish.rate.den), (30_000, 1001));
        let times = wish.times(&of);
        assert_eq!((times.len(), times[0]), (60, (None, Time::ONE_SECOND)));
        assert!(times[59].1 < of.range.end);
        assert_eq!(rate_of(25.0).as_f64(), 25.0);
        assert_eq!(rate_of(12.5).as_f64(), 12.5);
    }

    /// Burnt in, beside it in a file of its own from where the export begins, or not at all.
    #[test]
    fn what_becomes_of_the_captions() {
        let mut values = page();
        let of = Of {
            says: true,
            ..of(2.0)
        };
        let mut how = |id: &'static str, value: Value| {
            values.insert(id, value);
            Wish::of(&values, &of).captions
        };
        assert_eq!(how("captions_on", Value::On(true)), Captions::Burn);
        let to = |what: &str| Value::Text(what.into());
        assert_eq!(how("captions", to("sidecar")), Captions::Sidecar);
        assert_eq!(how("captions", to("none")), Captions::None);
        assert_eq!(how("captions", to("burn")), Captions::Burn);
        assert_eq!(how("captions_on", Value::On(false)), Captions::None);

        let mut commands = bae_model::CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let mut stage = Stage::new();
        let mut run = |id: &str, params: serde_json::Value| {
            let done = commands.execute(&mut stage, &author, id, params);
            done.unwrap_or_else(|e| panic!("{id}: {e}")).output
        };
        let rate = serde_json::json!({"num": 25, "den": 1});
        let made = run(
            "sequence.create",
            serde_json::json!({"name": "cut", "frame_rate": rate}),
        );
        let sequence = made["sequence"].as_str().unwrap().to_owned();
        let file = "1\n00:00:00,000 --> 00:00:01,600\none\n\n2\n00:00:02,000 --> 00:00:09,000\ntwo\n\n3\n00:00:10,000 --> 00:00:11,000\nlater\n";
        for _ in 0..2 {
            run(
                "caption.import",
                serde_json::json!({"sequence": sequence, "file": file}),
            );
        }
        let of = Of {
            path: PrimPath::new(&sequence).unwrap(),
            ..of
        };
        let text =
            "1\n00:00:00,000 --> 00:00:00,600\none\n\n2\n00:00:01,000 --> 00:00:02,000\ntwo\n\n";
        let said = sidecars(&stage, &of);
        let there = |(behind, own): &(String, String)| (behind.clone(), own == text);
        let there: Vec<_> = said.iter().map(there).collect();
        assert_eq!(
            there,
            [(String::new(), true), ("_C2".into(), true)],
            "{said:?}"
        );
        bae_edit::captions::hide(&mut stage).unwrap();
        assert!(sidecars(&stage, &of).is_empty());
    }

    /// What the page says is what is written.
    #[test]
    fn the_settings_are_the_page() {
        let mut values = page();
        let of = of(2.0);
        let file = Path::new("/films/cut.mp4");
        let settings = |values: &Values| Wish::of(values, &of).settings(&of, file);
        let usual = settings(&values);
        assert_eq!((usual.resize, usual.bit_rate), (None, Some(10_370_000)));
        assert_eq!(usual.audio.output, AudioOutput::On);
        for (id, value) in [
            ("match_size", Value::On(false)),
            ("width", Value::Number(1280.0)),
            ("height", Value::Number(720.0)),
            ("preset", Value::Text("custom".into())),
            ("bitrate", Value::Number(4.5)),
            ("audio_on", Value::On(false)),
        ] {
            values.insert(id, value);
        }
        let other = settings(&values);
        assert_eq!(other.resize.map(|r| r.size), Some([1280, 720]));
        assert_eq!(other.bit_rate, Some(4_500_000));
        assert_eq!(other.audio.output, AudioOutput::Off);
        // An odd size becomes an even one where the format wants that, whoever said it.
        for (id, odd) in [("width", 1279.0), ("height", 719.0)] {
            values.insert(id, Value::Number(odd));
        }
        let even = settings(&values);
        assert_eq!(even.resize.map(|r| r.size), Some([1280, 720]));
        let odd = Of {
            size: [641, 480],
            ..of.clone()
        };
        let own = Wish::of(&page(), &odd);
        assert_eq!(own.size, [642, 480]);
        assert!(own.settings(&odd, file).resize.is_some());
        // (A sound file always has sound.)
        values.insert("format", Value::Text("wave".into()));
        values.insert("channels", Value::Text("mono".into()));
        let sound = settings(&values);
        assert_eq!(
            (sound.audio.output, sound.audio.channels),
            (AudioOutput::On, 1)
        );
        assert_eq!(sound.bit_rate, None);
        assert_eq!(
            usual_rate("match_high", [1920, 1080], FrameRate::FPS_25),
            10.37
        );
    }

    /// A preset with a size keeps the shape, upright too, and has a rate of its own.
    #[test]
    fn presets_with_a_size() {
        let mut values = page();
        let wish = |values: &Values, size: [u32; 2], rate: FrameRate| {
            let of = Of {
                size,
                rate,
                ..of(2.0)
            };
            let wish = Wish::of(values, &of);
            (wish.size, wish.bit_rate)
        };
        let wide = [3840, 2160];
        values.insert("preset", Value::Text("hq_1080".into()));
        let own = wish(&values, wide, FrameRate::FPS_25);
        assert_eq!(own, ([1920, 1080], Some(10_370_000)));
        assert_eq!(
            wish(&values, [2160, 3840], FrameRate::FPS_25).0,
            [1080, 1920]
        );
        assert_eq!(
            wish(&values, [1998, 1080], FrameRate::FPS_25).0,
            [1998, 1080]
        );
        values.insert("preset", Value::Text("youtube_2160".into()));
        let own = wish(&values, [1920, 1080], rate_of(25.0));
        assert_eq!(own, (wide, Some(45_000_000)));
        assert_eq!(wish(&values, wide, rate_of(59.94)).1, Some(68_000_000));
        // (Where no bits are counted there are no such presets.)
        values.insert("format", Value::Text("png".into()));
        assert_eq!(wish(&values, wide, rate_of(25.0)), (wide, None));
    }

    #[test]
    fn what_quicktime_is() {
        let mut values = page();
        assert_eq!(format_of(&values), ExportFormat::H264);
        values.insert("format", Value::Text(QUICKTIME.into()));
        // The first this computer has, until one is chosen.
        let first = format_of(&values);
        assert!(is_there(first) && first.is_quicktime(), "{first:?}");
        values.insert("video_codec", Value::Text("animation".into()));
        assert_eq!(format_of(&values), ExportFormat::QuickTimeAnimation);
        assert!(is_there(ExportFormat::QuickTimeAnimation) && is_there(ExportFormat::Png));
    }

    /// Nothing that is there is written over unasked, and no name a computer cannot have.
    #[test]
    fn what_is_there_stays() {
        assert_eq!(file_name(" a/b: “c”?. "), "ab “c”");
        assert_eq!(file_name("..."), "Untitled");
        let folder = std::env::temp_dir().join(format!("bae-export-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(free(&folder, "cut", "mp4"), folder.join("cut.mp4"));
        for name in ["cut.mp4", "cut_2.mp4"] {
            std::fs::write(folder.join(name), "film").unwrap();
        }
        assert_eq!(free(&folder, "cut", "mp4"), folder.join("cut_3.mp4"));
        std::fs::create_dir_all(folder.join("cut")).unwrap();
        assert_eq!(free(&folder, "cut", ""), folder.join("cut_2"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Half a second of a tone, 48000 a second.
    fn tone() -> Vec<u8> {
        let long: u32 = 24_000 * 2;
        let mut out = b"RIFF".to_vec();
        out.extend((36 + long).to_le_bytes());
        out.extend(b"WAVEfmt ");
        for n in [16_u32, 0x0001_0001, 48_000, 96_000, 0x0010_0002] {
            out.extend(n.to_le_bytes());
        }
        out.extend(b"data");
        out.extend(long.to_le_bytes());
        for i in 0..24_000 {
            let wave = (f64::from(i) * 440.0 / 48_000.0 * std::f64::consts::TAU).sin();
            out.extend(((wave * 8000.0) as i16).to_le_bytes());
        }
        out
    }

    /// Pictures in a folder, with the time and a name over them; white and black are there then.
    #[test]
    fn pictures_come_out_one_by_one() {
        use serde_json::json;
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let folder = std::env::temp_dir().join(format!("bae-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut stage = Stage::new();
        let mut commands = bae_model::CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        bae_motion::register_commands(&mut commands);
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let mut run = |id: &str, params: serde_json::Value| {
            let done = commands.execute(&mut stage, &author, id, params);
            done.unwrap_or_else(|e| panic!("{id}: {e}")).output
        };
        let rate = json!({"num": 25, "den": 1});
        let made = run(
            "sequence.create",
            json!({"name": "Cut", "width": 640, "height": 360, "frame_rate": rate}),
        );
        let red = json!({
            "kind": "solid", "name": "red", "width": 640, "height": 360,
            "color": [1.0, 0.0, 0.0, 1.0],
        });
        let red = run("item.new", red);
        run(
            "clip.place",
            json!({
                "source": red["item"], "at": 0, "source_in": 0,
                "source_out": Time::ONE_SECOND, "video": made["video_tracks"][0],
            }),
        );
        let path = PrimPath::new(made["sequence"].as_str().unwrap()).unwrap();
        let mut app = bae_app::AppBuilder::new();
        app.add_module(bae_effects::EffectsModule);
        let kit = Kit {
            sources: app.registry(),
            effects: app.registry(),
        };
        let of = Of {
            path,
            name: "Cut".into(),
            size: [640, 360],
            rate: FrameRate::FPS_25,
            range: TimeRange::new(Time::ZERO, Time::from_seconds(0.12)),
            says: false,
        };
        let mut values = page();
        for (id, value) in [
            ("format", Value::Text("png".into())),
            ("timecode_overlay", Value::On(true)),
            ("time_at", Value::Text("1".into())),
            ("time_size", Value::Number(10.0)),
        ] {
            values.insert(id, value);
        }
        let film = Film {
            gpu,
            kit,
            project: None,
            wish: Wish {
                extras: Extras::of(&values, &Picked::default()),
                ..Wish::of(&values, &of)
            },
            of,
            file: folder.join("cut"),
        };
        let (stop, done) = (Arc::new(AtomicBool::new(false)), AtomicUsize::new(0));
        let made = film.run(&mut stage, &stop, &done);
        assert_eq!(made, End::Made(Vec::new()));
        let all = std::fs::read_dir(folder.join("cut")).unwrap();
        let mut all: Vec<_> = all.map(|f| f.unwrap().path()).collect();
        all.sort();
        assert_eq!(all.len(), 3, "{all:?}");
        assert!(all[0].ends_with("cut_0000.png"), "{all:?}");
        // (For who wants to look at it.)
        if let Some(to) = std::env::var_os("BAE_PICTURE") {
            std::fs::copy(&all[1], to).unwrap();
        }
        let options = bae_media::OpenOptions::default();
        let mut picture = bae_import::formats().open(&all[1], &options).unwrap();
        let picture = picture
            .decode_cpu(&bae_media::FrameRequest::new(0))
            .unwrap();
        assert_eq!((picture.width, picture.height), (640, 360));
        let part = |wanted: fn([f32; 4]) -> bool| {
            let all = (0..60).flat_map(|y| (0..320).map(move |x| (x, y)));
            let all = all.filter(|(x, y)| wanted(picture.pixel_f32(*x, *y)));
            all.count()
        };
        let white = part(|[r, g, b, _]| r > 0.9 && g > 0.9 && b > 0.9);
        let black = part(|[r, g, b, _]| r < 0.1 && g < 0.1 && b < 0.1);
        assert!(white > 200 && black > 2000, "{white} white, {black} black");
        // Beside it all is as it was.
        let [r, g, b, _] = picture.pixel_f32(600, 300);
        assert!(r > 0.9 && g < 0.1 && b < 0.1, "{r} {g} {b}");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Red for a second with a tone under it: an mp4 as long and as large as the sequence, with
    /// sound; stopped, there is nothing, not even a part.
    #[test]
    fn a_film_comes_out() {
        use serde_json::json;
        let gpu = bae_gpu::testing::shared_context();
        let Some(gpu) = gpu.filter(|_| is_there(ExportFormat::H264)) else {
            return;
        };
        let folder = std::env::temp_dir().join(format!("bae-film-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let sound = folder.join("tone.wav");
        std::fs::write(&sound, tone()).unwrap();
        let mut stage = Stage::new();
        let mut commands = bae_model::CommandRegistry::with_builtins();
        bae_edit::register_commands(&mut commands).unwrap();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let mut run = |id: &str, params: serde_json::Value| {
            let done = commands.execute(&mut stage, &author, id, params);
            done.unwrap_or_else(|e| panic!("{id}: {e}")).output
        };
        let red = [
            ("/red", "kind", json!({"type": "enum", "value": "solid"})),
            (
                "/red",
                "solid_color",
                json!({"type": "color", "value": [1.0, 0.0, 0.0, 1.0]}),
            ),
            ("/red", "width", json!({"type": "int", "value": 320})),
            ("/red", "height", json!({"type": "int", "value": 180})),
            ("/tone", "has_audio", json!({"type": "bool", "value": true})),
            (
                "/tone",
                "has_video",
                json!({"type": "bool", "value": false}),
            ),
            (
                "/tone",
                "duration",
                json!({"type": "time", "value": Time::from_seconds(0.5)}),
            ),
            (
                "/tone",
                "file:original",
                json!({"type": "string", "value": sound.to_str()}),
            ),
        ];
        for path in ["/red", "/tone"] {
            run("prim.create", json!({"path": path, "prim_type": "Asset"}));
        }
        for (path, attr, value) in red {
            run(
                "attr.set",
                json!({"path": path, "attr": attr, "value": value}),
            );
        }
        let rate = json!({"num": 25, "den": 1});
        let made = run(
            "sequence.create",
            json!({"name": "Cut", "width": 320, "height": 180, "frame_rate": rate}),
        );
        let (video, audio) = (&made["video_tracks"][0], &made["audio_tracks"][0]);
        run(
            "clip.place",
            json!({"source": "/red", "at": 0, "source_in": 0, "source_out": Time::ONE_SECOND, "video": video}),
        );
        run(
            "clip.place",
            json!({"source": "/tone", "at": 0, "audio": audio}),
        );
        let path = PrimPath::new(made["sequence"].as_str().unwrap()).unwrap();
        let mut app = bae_app::AppBuilder::new();
        let kit = Kit {
            sources: app.registry(),
            effects: app.registry(),
        };
        let order = |file: &Path| {
            let of = Of {
                path: path.clone(),
                name: "Cut".into(),
                size: [320, 180],
                rate: FrameRate::FPS_25,
                range: TimeRange::new(Time::ZERO, Time::ONE_SECOND),
                says: false,
            };
            Film {
                gpu: gpu.clone(),
                kit: kit.clone(),
                project: None,
                wish: Wish::of(&page(), &of),
                of,
                file: file.to_owned(),
            }
        };
        let film = folder.join("cut.mp4");
        let (stop, done) = (Arc::new(AtomicBool::new(false)), AtomicUsize::new(0));
        let copy = || stage.snapshot_reader()().unwrap();
        let made = order(&film).run(&mut copy(), &stop, &done);
        assert_eq!(made, End::Made(Vec::new()));
        assert_eq!(done.load(Ordering::Relaxed), 25);
        let known = bae_import::probe(
            std::slice::from_ref(&film),
            &bae_import::ImportDefaults::default(),
        );
        let is = |attr: &str| known.files[0].attrs.get(attr).cloned();
        assert_eq!(is("width").and_then(|v| v.as_f64()), Some(320.0));
        assert_eq!(is("has_audio").and_then(|v| v.as_bool()), Some(true));
        let long = is("duration").and_then(|v| v.as_time()).unwrap();
        assert!((long.as_seconds() - 1.0).abs() < 0.03, "{long:?}");
        // (For who wants to look at it.)
        if let Some(to) = std::env::var_os("BAE_FILM") {
            std::fs::copy(&film, to).unwrap();
        }
        stop.store(true, Ordering::Release);
        let other = folder.join("other.mp4");
        assert_eq!(order(&other).run(&mut copy(), &stop, &done), End::Stopped);
        let left = std::fs::read_dir(&folder).unwrap().count();
        assert_eq!(left, 2, "the tone and the film");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
