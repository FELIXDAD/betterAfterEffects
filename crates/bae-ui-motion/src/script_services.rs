//! Desktop services for user-run JSX files. Plugin entries have no access to these.
mod actions;
#[cfg(test)]
mod footage_tests;
mod sockets;
#[cfg(test)]
pub(crate) mod test_app;
pub use actions::{Requests, keep_project};
use bae_model::ColdSort as _;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use bae_model::{PrimPath, Stage};
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, String>;
type Settings = BTreeMap<String, BTreeMap<String, String>>;

/// `app.settings` limits: one value, and all sections, keys and values
/// together. Each save rewrites the whole file on the thread that runs the
/// script, so its size bounds that cost.
const MAX_SETTING_BYTES: usize = 1 << 20;
const MAX_SETTINGS_BYTES: usize = 4 << 20;

fn settings_bytes(settings: &Settings) -> usize {
    settings
        .iter()
        .map(|(section, keys)| {
            section.len()
                + keys
                    .iter()
                    .map(|(key, value)| key.len() + value.len())
                    .sum::<usize>()
        })
        .sum()
}

/// Reads the scripts' settings file. One that cannot be read or parsed is
/// moved aside to `<file>.corrupt` (kept for the user) and scripts start
/// from no settings, instead of every setting call failing until someone
/// deletes the file.
fn load_settings(file: Option<&Path>) -> Settings {
    let Some(file) = file else {
        return Settings::default();
    };
    let error = match std::fs::read(file) {
        Ok(bytes) => match bae_model::read_json(&bytes) {
            Ok(settings) => return settings,
            Err(e) => e.to_string(),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
        Err(e) => e.to_string(),
    };
    let backup = file.with_extension("json.corrupt");
    let moved = std::fs::rename(file, &backup);
    tracing::warn!(
        file = %file.display(),
        backup = %backup.display(),
        moved = moved.is_ok(),
        "script settings unreadable ({error}); starting with none"
    );
    Settings::default()
}

/// AE's Preferences > Scripting & Expressions > "Allow Scripts to Write Files
/// and Access Network". Off by default, as in AE: scripts read any file, and
/// writing, deleting, renaming, `system.callSystem` and the network need it.
pub const WRITE_FILES_PREF: &str = "scripting_expressions.allow_scripts_to_write_files";

/// AE's error (`$$$/AE/BEE/LStr/0740`) for a write while the preference is off.
pub const PERMISSION_DENIED: &str = "Permission denied (is Preferences > Scripting & Expressions > Allow Scripts to Write Files and Access Network enabled?)";

/// Text a script reads in one go; bounds memory before it is copied into QuickJS.
const READ_LIMIT: usize = 16 << 20;

/// `a/./b/../c` as `a/c`, without following links (ExtendScript names files
/// this way; `..` above the root stays at the root).
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// `Folder.current` before a script sets it: in AE, the folder that holds the
/// application (`/Applications/Adobe After Effects 2026`).
fn app_folder() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let bundle = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|x| x == "app"));
    bundle
        .unwrap_or(&exe)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// ExtendScript's `Folder.desktop`, `Folder.userData` … as AE 26 names them.
fn known_folder(name: &str) -> Option<PathBuf> {
    use bae_platform::dirs;
    let env = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let exe = std::env::current_exe().ok();
    Some(match name {
        "home" => dirs::home_dir()?,
        "desktop" => dirs::desktop_dir()?,
        "myDocuments" => dirs::documents_dir()?,
        "userData" => dirs::user_config_dir()?,
        // macOS: `$TMPDIR/TemporaryItems`, as AE reports it.
        "temp" if cfg!(target_os = "macos") => std::env::temp_dir().join("TemporaryItems"),
        "temp" => std::env::temp_dir(),
        "trash" if cfg!(target_os = "macos") => dirs::home_dir()?.join(".Trash"),
        "appData" | "commonFiles" if cfg!(target_os = "macos") => {
            PathBuf::from("/Library/Application Support")
        }
        "appData" => env("ProgramData")?,
        "commonFiles" => env("CommonProgramFiles")?,
        "system" if cfg!(target_os = "macos") => PathBuf::from("/System"),
        // AE 26 on Windows returns an uppercase final component (FMT starts
        // `Folder.system + "/WindowsPowerShell/v1.0/powershell.exe"`).
        "system" => env("SystemRoot")?.join("SYSTEM32"),
        "startup" => exe?.parent()?.to_path_buf(),
        "appPackage" => {
            let exe = exe?;
            exe.ancestors()
                .find(|p| p.extension().is_some_and(|x| x == "app"))
                .map_or_else(
                    || exe.parent().map(Path::to_path_buf),
                    |p| Some(p.to_path_buf()),
                )?
        }
        _ => return None,
    })
}

/// `File.encoding = "BINARY"`: a character is one byte (0–255), as AE reads
/// and writes such files.
fn binary(args: &Value) -> bool {
    args["encoding"]
        .as_str()
        .is_some_and(|e| e.eq_ignore_ascii_case("BINARY"))
}

#[cfg(windows)]
fn code_page(args: &Value) -> u32 {
    let Some(name) = args["encoding"].as_str() else {
        return bae_platform::code_page::ansi();
    };
    match name.to_ascii_uppercase().as_str() {
        "GBK" | "CP936" | "GB2312" | "WINDOWS-936" | "GB-2312-80" | "ISO-IR-58" | "CHINESE" => 936,
        "UTF-8" | "UTF8" => 65001,
        "ASCII" => 20127,
        "ISO-8859-1" | "LATIN1" => 28591,
        _ => bae_platform::code_page::ansi(),
    }
}

fn read_text(bytes: &[u8], args: &Value) -> Result<Value> {
    if binary(args) {
        return Ok(json!(
            bytes.iter().map(|&b| char::from(b)).collect::<String>()
        ));
    }
    #[cfg(windows)]
    {
        let page = code_page(args);
        if page == 65001 {
            return Ok(json!(
                String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}')
            ));
        }
        if let Some(utf8) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
            return Ok(json!({"encoding":"UTF-8","text":String::from_utf8_lossy(utf8)}));
        }
        // ExtendScript probes the first 2 KiB. A multi-byte character
        // can straddle the boundary of that sample.
        let sample = &bytes[..bytes.len().min(2048)];
        if !sample.is_ascii()
            && !std::str::from_utf8(sample)
                .is_err_and(|e| e.error_len().is_some() || bytes.len() == sample.len())
        {
            return Ok(json!({"encoding":"UTF-8","text":String::from_utf8_lossy(bytes)}));
        }
        let text = bae_platform::code_page::decode(page, bytes).map_err(|e| e.to_string())?;
        Ok(json!(text))
    }
    #[cfg(not(windows))]
    Ok(json!(
        String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}')
    ))
}

fn encode_text(text: &str, args: &Value) -> Result<Vec<u8>> {
    if binary(args) {
        return Ok(text.encode_utf16().map(|c| c as u8).collect());
    }
    #[cfg(windows)]
    {
        bae_platform::code_page::encode(code_page(args), text).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    Ok(text.as_bytes().to_vec())
}

fn system_time_ms(t: std::io::Result<std::time::SystemTime>) -> Value {
    t.ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(Value::Null, |d| json!(d.as_millis() as f64))
}

/// Runs `command` with the system shell and returns what it printed, as
/// ExtendScript's `system.callSystem`.
fn call_system(command: &str) -> Result<Value> {
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.arg("/C").arg(command);
        c
    } else {
        let mut c = std::process::Command::new("/bin/sh");
        c.arg("-c").arg(command);
        c
    };
    // A panel that asks something of the system every few seconds would flash a black window
    // over whatever is in front each time.
    let out = bae_platform::process::without_console(&mut cmd)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    Ok(json!(String::from_utf8_lossy(&out.stdout)))
}

/// Length and time of a file, if it is there.
type FileStamp = Option<(u64, Option<std::time::SystemTime>)>;

#[derive(Clone)]
pub struct Desktop(Arc<State>);

/// The renderer scripts draw with, the layer sources' generation it has and
/// the project it compiled comps of: the stage's revision, the script run and
/// how many of its changes ([`Desktop::with_engine`]).
struct Sampler {
    engine: crate::gpu_preview::RenderEngine,
    sources: Option<u64>,
    project: Option<(u64, u64, usize)>,
    /// The project's file the engine finds footage from, as it was then: a
    /// save may put other footage into it.
    footage: Option<(PathBuf, FileStamp)>,
}

/// Runs an app action after the current script run ([`Desktop::use_actions`]).
/// See [`Desktop::use_gpu_source`].
type GpuSource = Arc<dyn Fn() -> Result<Arc<bae_gpu::GpuContext>> + Send + Sync>;

type RunAction = Arc<dyn Fn(bae_ui::Invocation) + Send + Sync>;

struct State {
    /// The app's preferences (none until the app attaches them: writes
    /// refused). Held weakly: the app owns the store, whose subscribers hold
    /// the session, and a strong reference here kept both alive after the app
    /// was dropped.
    prefs: Mutex<Weak<bae_prefs::PrefsStore>>,
    /// `Folder.current`, once a script sets it.
    current: Mutex<Option<PathBuf>>,
    sockets: sockets::Clients,
    events: Mutex<Vec<(String, String)>>,
    settings: Mutex<Settings>,
    settings_file: Option<PathBuf>,
    queue: crate::SharedRenderQueue,
    /// The render queue's templates.
    templates: Mutex<Option<Arc<crate::render_queue::Store>>>,
    project: bae_ui::files::ProjectFile,
    /// The system's file and folder dialogs for scripts in a session (a CEP
    /// page's `evalScript`), once the app has a window (`use_file_picker`).
    picker: Mutex<Option<bae_ui::files::SharedFilePicker>>,
    /// The app's GPU, once it has one (`use_gpu`), and the renderer that
    /// draws what scripts' `sampleImage` reads.
    gpu: Mutex<Option<Arc<bae_gpu::GpuContext>>>,
    /// Makes one when a script first draws, without a window (`bae mcp`).
    gpu_source: Mutex<Option<GpuSource>>,
    /// The renderer scripts draw with.
    sampler: Mutex<Option<Sampler>>,
    /// Layer sources (shape layers …) and effects other modules registered,
    /// as the viewer draws with them.
    sources: Mutex<Option<Arc<bae_app::Registry<dyn bae_render::SourceProvider>>>>,
    effects: Mutex<Option<Arc<bae_app::Registry<dyn bae_render::Effect>>>>,
    /// Runs an action of the app after the current run, once the app has a
    /// window (`use_actions`): `app.quit()`, `project.close()`, a session's
    /// menu commands.
    actions: Mutex<Option<RunAction>>,
    /// The saves scripts without a window asked for: the app does them after
    /// the run ([`Desktop::take_save`]).
    saves: Mutex<std::collections::VecDeque<ScriptSave>>,
    /// There is no window, but somebody who opens and saves projects for scripts
    /// ([`Desktop::serve_projects`]).
    serves_projects: std::sync::atomic::AtomicBool,
}

/// A save a script asked for (`project.save()`): nobody is asked about it.
pub struct ScriptSave {
    /// `None`: where the project is.
    pub path: Option<PathBuf>,
    to: SaveFor,
}

/// Who hears how a [`ScriptSave`] went.
enum SaveFor {
    /// The script waiting in its window.
    Window(u64, Requests),
    /// An agent, whose script is over ([`Desktop::await_saves`]).
    Agent(SaveResult),
    /// Nobody: the script is over (a panel's).
    Nobody,
}

type SaveResult = std::sync::mpsc::Sender<Result<String>>;

impl ScriptSave {
    /// Whether the user is there to say where an untitled project goes.
    pub fn user_waits(&self) -> bool {
        !matches!(self.to, SaveFor::Agent(_))
    }

    /// Tells whoever wanted it what the file lacks (empty: nothing), or why it
    /// was not saved. Gives `result` back when nobody waits for it.
    pub fn tell(self, result: Result<String>) -> Option<Result<String>> {
        match self.to {
            SaveFor::Window(id, requests) => requests.finish(id, result.map(|text| json!(text))),
            SaveFor::Agent(agent) => drop(agent.send(result)),
            SaveFor::Nobody => return Some(result),
        }
        None
    }
}

pub(crate) fn install(app: &mut bae_app::AppBuilder) {
    let project = app
        .resource::<bae_ui::files::ProjectFile>()
        .cloned()
        .unwrap_or_default();
    app.insert_resource(project.clone());
    let desktop = Desktop::new(
        app.resource::<crate::SharedRenderQueue>()
            .expect("render queue")
            .clone(),
        project,
        app.resource::<bae_platform::AppDirs>()
            .map(|d| d.config_file("jsx-settings.json")),
    );
    *desktop.0.sources.lock().unwrap() = Some(app.registry::<dyn bae_render::SourceProvider>());
    *desktop.0.effects.lock().unwrap() = Some(app.registry::<dyn bae_render::Effect>());
    *desktop.0.templates.lock().unwrap() =
        app.resource::<Arc<crate::render_queue::Store>>().cloned();
    app.insert_resource::<Arc<dyn bae_script::ScriptApplication>>(Arc::new(desktop.clone()));
    // The app attaches its preferences (`Desktop::use_preferences`) once loaded.
    app.insert_resource(desktop.clone());
    actions::install(app, desktop);
}

impl Desktop {
    pub(crate) fn new(
        queue: crate::SharedRenderQueue,
        project: bae_ui::files::ProjectFile,
        file: Option<PathBuf>,
    ) -> Self {
        let settings = load_settings(file.as_deref());
        Self(Arc::new(State {
            prefs: Mutex::default(),
            current: Mutex::default(),
            sockets: Default::default(),
            events: Mutex::default(),
            settings: Mutex::new(settings),
            settings_file: file,
            queue,
            templates: Mutex::default(),
            project,
            picker: Mutex::default(),
            gpu: Mutex::default(),
            gpu_source: Mutex::default(),
            sampler: Mutex::default(),
            sources: Mutex::default(),
            effects: Mutex::default(),
            actions: Mutex::default(),
            saves: Mutex::default(),
            serves_projects: Default::default(),
        }))
    }

    /// Runs `f` with the renderer scripts draw with (`sampleImage`,
    /// `saveFrameToPng`) on the app's GPU, drawing `stage` as `run` left it:
    /// the engine drops the comps it compiled that the run changed since it
    /// last drew, all of them for another run (or without one).
    fn with_engine(
        &self,
        stage: &Stage,
        run: Option<bae_script::RunChanges<'_>>,
        f: impl FnOnce(
            &mut crate::gpu_preview::RenderEngine,
        ) -> std::result::Result<(), bae_render::RenderError>,
    ) -> Result<()> {
        let gpu = self.gpu()?;
        let mut slot = self.0.sampler.lock().unwrap();
        let sampler = slot.get_or_insert_with(|| Sampler {
            engine: crate::gpu_preview::RenderEngine::new(gpu, 0),
            sources: None,
            project: None,
            footage: None,
        });
        let engine = &mut sampler.engine;
        let place = self.0.project.get().map(|path| {
            let meta = std::fs::metadata(&path).ok();
            let stamp = meta.map(|m| (m.len(), m.modified().ok()));
            (path, stamp)
        });
        if sampler.footage != place {
            let path = place.as_ref().map(|(path, _)| path.as_path());
            engine.anim.set_assets(bae_render::AssetFiles::open(path));
            sampler.footage = place;
        }
        if let Some(sources) = self.0.sources.lock().unwrap().as_ref()
            && sampler.sources != Some(sources.generation())
        {
            for entry in sources.snapshot().iter() {
                engine
                    .renderer
                    .providers_mut()
                    .register(entry.item().clone());
            }
            sampler.sources = Some(sources.generation());
        }
        // Without the samples of the last draw: invalidating empties them
        // (the script's own, still in use).
        bae_render::CompEvaluator::set_image_samples(&mut engine.anim, None);
        let seen = sampler
            .project
            .zip(run.as_ref())
            .filter(|((revision, id, _), run)| *revision == stage.revision() && *id == run.run)
            .map(|((_, _, seen), _)| seen);
        match (seen, &run) {
            (Some(seen), Some(run)) => {
                if seen < run.changes.len() {
                    bae_render::CompEvaluator::invalidate(
                        &mut engine.anim,
                        &bae_model::StageEvent {
                            origin: bae_model::EventOrigin::Local,
                            author: None,
                            sublayers: Vec::new(),
                            changes: run.changes[seen..].to_vec(),
                            notes: Vec::new(),
                        },
                    );
                }
            }
            _ => engine.anim.clear_compiled(),
        }
        sampler.project = run.map(|r| (stage.revision(), r.run, r.changes.len()));
        if let Some(effects) = self.0.effects.lock().unwrap().as_ref() {
            engine.renderer.sync_effects(effects);
        }
        f(engine).map_err(|e| e.to_string())
    }

    /// Draws the first frame of a comp of `stage`, any stage; on any thread.
    pub fn draw(&self, stage: &Stage, comp: &PrimPath) -> Result<crate::artwork::Drawn> {
        let image = self.frame(stage, comp, bae_model::Time::ZERO)?;
        Ok(crate::artwork::Drawn {
            size: [image.width, image.height],
            pixels: image.data,
        })
    }

    /// Draws one layer of a comp alone, in full opacity and normal mode; on any thread.
    pub fn layer(
        &self,
        stage: &Stage,
        shot: &bae_interop_ai::Shot<'_>,
    ) -> Result<crate::artwork::Drawn> {
        let alone = |rc: &mut bae_render::RenderComp| {
            for layer in &mut rc.layers {
                layer.visible = layer.path == *shot.layer;
                if layer.visible {
                    (layer.opacity, layer.blend_mode) = (1.0, bae_render::BlendMode::Normal);
                }
            }
        };
        let image = self.frame_with(stage, shot.comp, shot.time, &alone)?;
        Ok(crate::artwork::Drawn {
            size: [image.width, image.height],
            pixels: image.data,
        })
    }

    /// `comp.saveFrameToPng(time, file)`: the frame's working values as an
    /// 8-bit PNG, without the output module's colour conversion (AE).
    fn save_frame(&self, stage: &Stage, args: &Value) -> Result<Value> {
        bae_text::read_font_names();
        let comp = PrimPath::new(args["comp"].as_str().ok_or("expected a composition")?)
            .map_err(|e| e.to_string())?;
        let time = bae_model::Time::from_seconds(args["time"].as_f64().ok_or("expected a time")?);
        let path = self.output(Path::new(args["path"].as_str().ok_or("expected a file")?));
        let image = self.frame(stage, &comp, time)?;
        bae_render::png_out::write_rgba8(&path, &image).map_err(|e| e.to_string())?;
        Ok(Value::Null)
    }

    /// A frame's working values, straight RGBA with 8 bits a channel.
    fn frame(
        &self,
        stage: &Stage,
        comp: &PrimPath,
        time: bae_model::Time,
    ) -> Result<bae_gpu::transfer::ImageData> {
        self.frame_with(stage, comp, time, &|_| {})
    }

    /// [`Self::frame`] of what `change` makes of the comp.
    fn frame_with(
        &self,
        stage: &Stage,
        comp: &PrimPath,
        time: bae_model::Time,
        change: &dyn Fn(&mut bae_render::RenderComp),
    ) -> Result<bae_gpu::transfer::ImageData> {
        let samples = Arc::new(bae_anim::ImageSamples::new());
        let mut drawn = None;
        self.with_engine(stage, None, |engine| {
            use bae_render::CompEvaluator;
            engine.anim.set_image_samples(Some(samples.clone()));
            let image = bae_gpu::drawn_whole(|| {
                samples.clear();
                let mut rc = engine.anim.evaluate(stage, comp, time)?;
                for _ in 0..bae_anim::SAMPLE_ROUNDS {
                    if !samples.has_requests() {
                        break;
                    }
                    engine.read_samples(stage, &rc, &samples)?;
                    engine.renderer.wait_samples(&samples)?;
                    rc = engine.anim.evaluate(stage, comp, time)?;
                }
                change(&mut rc);
                let request = bae_render::RenderRequest {
                    purpose: bae_render::RenderPurpose::Final,
                    depth: crate::project::render_depth(stage),
                    ..bae_render::RenderRequest::full()
                };
                let mut frames = bae_render::eval::EvaluatorFrames {
                    stage,
                    evaluator: &mut engine.anim,
                };
                let frame = engine
                    .renderer
                    .render_frame_with(&rc, &request, Some(&mut frames))?;
                engine
                    .renderer
                    .read_rgba8(&frame, bae_render::OutputAlpha::Straight)
            })?;
            drawn = Some(image);
            Ok(())
        })?;
        drawn.ok_or_else(|| "nothing was drawn".to_owned())
    }

    /// How scripts run the app's actions after their run (`app.quit()`,
    /// `project.close()`, a session's menu commands).
    pub fn use_actions(&self, run: impl Fn(bae_ui::Invocation) + Send + Sync + 'static) {
        *self.0.actions.lock().unwrap() = Some(Arc::new(run));
    }

    /// Scripts can open and save projects without the app's window: who calls this
    /// does it for them ([`bae_script::ScriptWindows::windows`]).
    pub fn serve_projects(&self) {
        let serves = &self.0.serves_projects;
        serves.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Where the open project is, for scripts (`app.project.file`).
    pub fn project_file(&self) -> &bae_ui::files::ProjectFile {
        &self.0.project
    }

    /// The file `project.save(file)` names, if it does.
    pub fn save_target(&self, args: &Value) -> Result<Option<PathBuf>> {
        let Some(path) = args["path"].as_str().map(|p| self.output(Path::new(p))) else {
            return Ok(None);
        };
        let ours = bae_model::project::is_named_project_or_package(&path);
        let aep = |e: &std::ffi::OsStr| e.eq_ignore_ascii_case(bae_interop_ae::AEP_EXTENSION);
        if ours || path.extension().is_some_and(aep) {
            Ok(Some(path))
        } else {
            Err("save a project with a .bae, .baez or .aep extension".into())
        }
    }

    /// The next save a script without a window asked for.
    pub fn take_save(&self) -> Option<ScriptSave> {
        self.0.saves.lock().unwrap().pop_front()
    }

    /// Hears how the saves go that the last run asked for (`None`: none). The
    /// channel closes after the last one.
    pub fn await_saves(&self) -> Option<std::sync::mpsc::Receiver<Result<String>>> {
        let (send, results) = std::sync::mpsc::channel();
        let mut any = false;
        for save in self.0.saves.lock().unwrap().iter_mut() {
            if matches!(save.to, SaveFor::Nobody) {
                save.to = SaveFor::Agent(send.clone());
                any = true;
            }
        }
        any.then_some(results)
    }

    fn post(&self, invocation: bae_ui::Invocation) -> Result<Value> {
        let run = self.0.actions.lock().unwrap().clone();
        run.ok_or("the app's commands are unavailable without its window")?(invocation);
        Ok(Value::Null)
    }

    /// The GPU made by `make` when a script first draws: for `bae mcp`, whose
    /// scripts have no window's GPU.
    pub fn use_gpu_source(
        &self,
        make: impl Fn() -> Result<Arc<bae_gpu::GpuContext>> + Send + Sync + 'static,
    ) {
        *self.0.gpu_source.lock().unwrap() = Some(Arc::new(make));
    }

    fn gpu(&self) -> Result<Arc<bae_gpu::GpuContext>> {
        let mut gpu = self.0.gpu.lock().unwrap();
        if gpu.is_none()
            && let Some(make) = self.0.gpu_source.lock().unwrap().clone()
        {
            *gpu = Some(make()?);
        }
        gpu.clone()
            .ok_or_else(|| "rendering needs the GPU".to_owned())
    }

    /// The app's GPU: scripts' `sampleImage` draws with it.
    pub fn use_gpu(&self, gpu: &Arc<bae_gpu::GpuContext>) {
        *self.0.gpu.lock().unwrap() = Some(gpu.clone());
        *self.0.sampler.lock().unwrap() = None;
    }

    /// The file and folder dialogs `Folder.selectDialog` and
    /// `File.openDialog` show in a script session.
    pub fn use_file_picker(&self, picker: &bae_ui::files::SharedFilePicker) {
        *self.0.picker.lock().unwrap() = Some(picker.clone());
    }

    /// The preferences [`WRITE_FILES_PREF`] is read from, live: a change in
    /// Preferences applies to the next file a script writes.
    pub fn use_preferences(&self, prefs: &Arc<bae_prefs::PrefsStore>) {
        *self.0.prefs.lock().unwrap() = Arc::downgrade(prefs);
    }

    /// Events dispatched by PlugPlug in this application since the last frame.
    pub fn take_cep_events(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.0.events.lock().unwrap())
    }

    /// Whether scripts may write files, run commands and use the network.
    pub fn may_write(&self) -> bool {
        self.0
            .prefs
            .lock()
            .unwrap()
            .upgrade()
            .is_some_and(|p| p.current().bool(WRITE_FILES_PREF))
    }

    fn check_write(&self) -> Result<()> {
        if self.may_write() {
            Ok(())
        } else {
            Err(bae_ui::tr(PERMISSION_DENIED).to_owned())
        }
    }

    fn current_folder(&self) -> PathBuf {
        self.0
            .current
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(app_folder)
    }

    /// A script's path as the file system names it: `~` is the home folder
    /// and a relative path starts at `Folder.current`.
    pub fn resolve(&self, path: &str) -> PathBuf {
        let home = match path.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
                bae_platform::dirs::home_dir().map(|h| h.join(rest.trim_start_matches(['/', '\\'])))
            }
            _ => None,
        };
        let path = home.unwrap_or_else(|| PathBuf::from(path));
        lexical(&if path.is_absolute() {
            path
        } else {
            self.current_folder().join(path)
        })
    }

    /// Where a render or a project save goes: AE does not ask for the
    /// preference for these.
    pub fn output(&self, path: &Path) -> PathBuf {
        self.resolve(&path.to_string_lossy())
    }

    /// The file a footage item (or a proxy) refers to, and where it is found.
    fn asset_file(
        &self,
        stage: &Stage,
        args: &Value,
    ) -> Result<(Option<bae_model::asset::AssetFile>, Option<PathBuf>)> {
        let item = PrimPath::new(args["item"].as_str().ok_or("expected an item")?)
            .map_err(|e| e.to_string())?;
        let view = stage.prim(&item).ok_or("the item is gone")?;
        let file = bae_model::asset::AssetFile::from_prim(&view);
        let project = self.0.project.get();
        let assets = bae_render::AssetFiles::open(project.as_deref());
        let found = file
            .as_ref()
            .and_then(|f| assets.resolve_file(f).ok().flatten());
        Ok((file, found))
    }

    /// `app.project.renderQueue` and what is in it.
    fn queue(&self, stage: &Stage, op: &str, args: &Value) -> Result<Value> {
        use crate::render_queue::scripting;
        let store = self.0.templates.lock().unwrap().clone();
        let library = store.and_then(|store| {
            store.load();
            store.snapshot()
        });
        let library = library.as_deref();
        let mut queue = self.0.queue.lock();
        match op {
            "queueRunning" => return Ok(json!(queue.is_running())),
            "queueStop" => {
                queue.stop();
                return Ok(Value::Null);
            }
            "queueItems" => return Ok(scripting::items(&mut queue, stage, library)),
            "queueTemplates" => return Ok(scripting::template_names(library)),
            _ if queue.is_running() => return Err("render queue is running".into()),
            "queueAdd" => {
                let p = PrimPath::new(args["comp"].as_str().ok_or("expected composition")?)
                    .map_err(|e| e.to_string())?;
                let info = bae_motion::query::comp_info(stage, &p).ok_or("expected composition")?;
                return Ok(json!(
                    queue.add(&info, &crate::render_queue::default_output_dir())
                ));
            }
            _ => {}
        }
        let id = args["id"].as_u64().ok_or("expected queue item")?;
        match op {
            "queueRemove" => queue
                .remove(id)
                .then_some(Value::Null)
                .ok_or_else(|| "invalid queue item".into()),
            "queueSaveTemplate" => {
                let store = self.0.templates.lock().unwrap().clone();
                let store = store.ok_or("render templates are unavailable")?;
                let name = args["name"].as_str().ok_or("expected a name")?;
                let module = args["module"].as_u64().map(|n| n as usize);
                scripting::save_template(&queue, &store, id, module, name)
            }
            "queueDuplicate" => scripting::duplicate(&mut queue, id).map(|id| json!(id)),
            "queueAddOutput" => scripting::add_output(&mut queue, id).map(|n| json!(n)),
            "queueSet" => {
                let module = args["module"].as_u64().map(|n| n as usize);
                let mut values = args["set"]
                    .as_object()
                    .cloned()
                    .ok_or("expected settings")?;
                if let Some(path) = values.get_mut("path") {
                    let name = path.as_str().ok_or("expected a file")?;
                    *path = json!(self.output(Path::new(name)));
                }
                let project = self.0.project.get();
                let item = (id, module);
                scripting::set(
                    &mut queue,
                    stage,
                    library,
                    project.as_deref(),
                    item,
                    &values,
                )?;
                Ok(Value::Null)
            }
            _ => Err(format!("unknown application operation: {op}")),
        }
    }

    fn path(&self, args: &Value) -> Result<PathBuf> {
        Ok(self.resolve(args["path"].as_str().ok_or("expected a path")?))
    }

    fn file(&self, op: &str, args: &Value) -> Result<Value> {
        let io = |e: std::io::Error| e.to_string();
        match op {
            "current" => Ok(json!(self.current_folder())),
            "setCurrent" => {
                let path = self.path(args)?;
                if !path.is_dir() {
                    return Ok(json!(false));
                }
                *self.0.current.lock().unwrap() = Some(path);
                Ok(json!(true))
            }
            "mayWrite" => Ok(json!(self.may_write())),
            #[cfg(windows)]
            "fileEncoding" => Ok(json!(match bae_platform::code_page::ansi() {
                65001 => "UTF-8".to_owned(),
                page => format!("CP{page}"),
            })),
            "knownFolder" => Ok(json!(known_folder(
                args["name"].as_str().ok_or("expected a folder name")?
            ))),
            "absolute" => Ok(json!(self.path(args)?)),
            "parent" => Ok(json!(self.path(args)?.parent())),
            "exists" => {
                let path = self.path(args)?;
                Ok(json!(if args["folder"] == true {
                    path.is_dir()
                } else {
                    path.is_file()
                }))
            }
            "info" => {
                let meta = std::fs::metadata(self.path(args)?);
                Ok(match meta {
                    Ok(m) => json!({
                        "length": m.len(),
                        "modified": system_time_ms(m.modified()),
                        "created": system_time_ms(m.created()),
                        "readonly": m.permissions().readonly(),
                    }),
                    Err(_) => Value::Null,
                })
            }
            "list" => {
                let dir = self.path(args)?;
                let mut list = Vec::new();
                for entry in std::fs::read_dir(&dir).map_err(io)?.flatten() {
                    let name = entry.file_name();
                    // Follows links, as the folder and file objects do.
                    if let Ok(meta) = std::fs::metadata(dir.join(&name)) {
                        list.push((name.to_string_lossy().into_owned(), meta.is_dir()));
                    }
                }
                list.cold_sort();
                Ok(Value::Array(
                    list.into_iter()
                        .map(|(name, folder)| json!({"name":name,"folder":folder}))
                        .collect(),
                ))
            }
            "open" => {
                let path = self.path(args)?;
                match args["mode"].as_str() {
                    Some("r") => {
                        let file = match std::fs::File::open(&path) {
                            Ok(f) => f,
                            Err(_) => return Ok(Value::Null),
                        };
                        let mut bytes = Vec::new();
                        file.take(READ_LIMIT as u64 + 1)
                            .read_to_end(&mut bytes)
                            .map_err(io)?;
                        if bytes.len() > READ_LIMIT {
                            return Err("script text file exceeds 16 MiB".into());
                        }
                        read_text(&bytes, args)
                    }
                    // Like AE, opening succeeds without the preference; the
                    // first write is refused.
                    Some("w" | "a") if !self.may_write() => Ok(json!(true)),
                    Some(mode @ ("w" | "a")) => std::fs::OpenOptions::new()
                        .write(true)
                        .create(true)
                        .truncate(mode == "w")
                        .append(mode == "a")
                        .open(&path)
                        .map(|_| json!(true))
                        .map_err(io),
                    _ => Err("invalid file mode".into()),
                }
            }
            "append" => {
                self.check_write()?;
                let text = args["text"].as_str().ok_or("expected text")?;
                let bytes = encode_text(text, args)?;
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(self.path(args)?)
                    .and_then(|mut f| f.write_all(&bytes))
                    .map(|()| json!(true))
                    .map_err(io)
            }
            "mkdir" => {
                self.check_write()?;
                Ok(json!(std::fs::create_dir_all(self.path(args)?).is_ok()))
            }
            "remove" => {
                self.check_write()?;
                let path = self.path(args)?;
                // Folder.remove deletes empty folders only.
                let done = if path.is_dir() {
                    std::fs::remove_dir(&path)
                } else {
                    std::fs::remove_file(&path)
                };
                Ok(json!(done.is_ok()))
            }
            "rename" | "copy" => {
                self.check_write()?;
                let from = self.path(args)?;
                let to = args["to"].as_str().ok_or("expected a target")?;
                let to = if op == "rename" && !to.contains(['/', '\\']) {
                    from.with_file_name(to)
                } else {
                    self.resolve(to)
                };
                let done = if op == "rename" {
                    std::fs::rename(&from, &to)
                } else {
                    std::fs::copy(&from, &to).map(|_| ())
                };
                Ok(match done {
                    Ok(()) => json!(to),
                    Err(e) => json!({"error": e.to_string()}),
                })
            }
            "callSystem" => {
                self.check_write()?;
                call_system(args["command"].as_str().ok_or("expected a command")?)
            }
            _ => Err(format!("unknown script file operation {op}")),
        }
    }

    fn setting(&self, op: &str, args: &Value) -> Result<Value> {
        let section = args["section"]
            .as_str()
            .ok_or("expected settings section")?;
        let key = args["key"].as_str().ok_or("expected setting name")?;
        let mut settings = self.0.settings.lock().unwrap();
        if op == "setting" {
            return Ok(json!(settings.get(section).and_then(|s| s.get(key))));
        }
        let value = args["value"].as_str().ok_or("expected setting text")?;
        if settings
            .get(section)
            .and_then(|s| s.get(key))
            .map(String::as_str)
            == Some(value)
        {
            return Ok(Value::Null);
        }
        if value.len() > MAX_SETTING_BYTES {
            return Err(format!(
                "setting too large: {} KiB (at most {} KiB)",
                value.len() >> 10,
                MAX_SETTING_BYTES >> 10
            ));
        }
        let mut updated = settings.clone();
        updated
            .entry(section.to_owned())
            .or_default()
            .insert(key.to_owned(), value.to_owned());
        if settings_bytes(&updated) > MAX_SETTINGS_BYTES {
            return Err(format!(
                "script settings full: at most {} MiB in all",
                MAX_SETTINGS_BYTES >> 20
            ));
        }
        if let Some(file) = &self.0.settings_file {
            bae_platform::settings::write_atomic(
                file,
                &serde_json::to_vec(&updated).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
        }
        *settings = updated;
        Ok(Value::Null)
    }
}

fn script_id(item: &crate::catalog::Item) -> u32 {
    if item.action == "app.settings" {
        const PAGES: &[(&str, u32)] = include!(concat!(env!("OUT_DIR"), "/settings_ids.rs"));
        return PAGES
            .iter()
            .find(|(name, _)| *name == item.title)
            .map_or(0, |(_, id)| *id);
    }
    let native = item.ae;
    const IDS: &[(u32, u32)] = include!(concat!(env!("OUT_DIR"), "/script_ids.rs"));
    IDS.binary_search_by_key(&native, |&(key, _)| key)
        .map_or(0, |index| IDS[index].1)
}

fn menu_command(id: u64) -> Option<crate::catalog::Item> {
    // AE 26 executes both IDs for Scripting & Expressions. Menu lookup
    // returns 3216, even when a script invokes the page via 3131.
    let command = if id == 3131 { 3216 } else { id };
    menu_item(&|item| u64::from(script_id(item)) == command)
}

pub(crate) fn menu_item(
    check: &impl Fn(&crate::catalog::Item) -> bool,
) -> Option<crate::catalog::Item> {
    fn visit(
        nodes: &[crate::catalog::Node],
        check: &impl Fn(&crate::catalog::Item) -> bool,
    ) -> Option<crate::catalog::Item> {
        for node in nodes {
            match node {
                crate::catalog::Node::Item(i)
                    if script_id(i) != 0 && i.platform.current() && check(i) =>
                {
                    return Some(*i);
                }
                crate::catalog::Node::Submenu(s) if s.platform.current() => {
                    if let Some(i) = visit(s.children, check) {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        None
    }
    crate::catalog::menus()
        .iter()
        .find_map(|(_, nodes)| visit(nodes, check))
        .or_else(|| {
            cfg!(target_os = "macos")
                .then(|| visit(crate::catalog::mac_app_menu(), check))
                .flatten()
        })
}

#[test]
fn script_commands_open_the_named_preference_page() {
    for id in [3131, 3216] {
        let item = menu_command(id).unwrap();
        assert_eq!(item.action, "app.settings");
        assert_eq!(item.params, r#"{"page":"scripting_expressions"}"#);
        assert_eq!(script_id(&item), 3216);
    }
    assert_eq!(
        menu_command(3203).unwrap().params,
        r#"{"page":"composition"}"#
    );
    assert!(menu_command(0).is_none());
}

impl bae_script::ScriptApplication for Desktop {
    fn locale(&self) -> &'static str {
        bae_ui::i18n::lang().locale()
    }

    fn switches_affect_nested_comps(&self) -> bool {
        let prefs = self.0.prefs.lock().unwrap().upgrade();
        prefs.is_none_or(|p| p.current().bool("composition.switches_affect_nested_comps"))
    }

    fn serves_projects(&self) -> bool {
        let serves = &self.0.serves_projects;
        serves.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn render_samples(
        &self,
        stage: &Stage,
        run: bae_script::RunChanges<'_>,
        comp: &PrimPath,
        time: bae_model::Time,
        samples: &Arc<bae_anim::ImageSamples>,
    ) -> Result<()> {
        self.with_engine(stage, Some(run), |engine| {
            bae_render::CompEvaluator::set_image_samples(&mut engine.anim, Some(samples.clone()));
            let rc = bae_render::CompEvaluator::evaluate(&mut engine.anim, stage, comp, time)?;
            engine.read_samples(stage, &rc, samples)?;
            engine.renderer.wait_samples(samples)
        })
    }

    fn call(
        &self,
        scope: &bae_script::RunScope,
        stage: &Stage,
        op: &str,
        args: &Value,
    ) -> Result<Value> {
        match op {
            "socketOpen" | "socketRead" | "socketWrite" | "socketClose" => {
                if op != "socketClose" {
                    self.check_write()?;
                }
                self.0.sockets.call(Some(scope), op, args)
            }
            "dispatchEvent" => {
                let kind = args["type"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("missing event type")?;
                let data = args["data"].as_str().ok_or("missing event data")?;
                self.0
                    .events
                    .lock()
                    .unwrap()
                    .push((kind.to_owned(), data.to_owned()));
                Ok(Value::Null)
            }
            "setting" | "saveSetting" => self.setting(op, args),
            "projectFile" => Ok(json!(self.0.project.get())),
            "projectDirty" => Ok(json!(self.0.project.dirty())),
            "memoryInUse" => Ok(json!(bae_platform::memory::resident_bytes().unwrap_or(0))),
            "saveFrameToPng" => self.save_frame(stage, args),
            "quit" => self.post(bae_ui::Invocation::new(bae_ui::action::ids::QUIT)),
            // `project.close(options)`: AE's CloseOptions as Close Project's
            // `changes` (discard, save or ask).
            "closeProject" => self.post(bae_ui::Invocation::with_params(
                bae_ui::action::ids::CLOSE_PROJECT,
                json!({"changes": args["changes"]}),
            )),
            "menuItem" => {
                let id = args["id"].as_u64().ok_or("expected a menu command id")?;
                Ok(menu_command(id).map_or(
                    Value::Null,
                    |i| json!({"action": i.action, "params": i.params}),
                ))
            }
            // A script session's Save, Render or menu command (no window to
            // run it in now): the app runs it right after the run.
            "post" => match args["op"].as_str() {
                Some("menu") => {
                    let id = args["args"]["id"]
                        .as_u64()
                        .ok_or("expected a menu command id")?;
                    let item = menu_command(id).ok_or("unknown menu command")?;
                    let params = if item.params.is_empty() {
                        Value::Null
                    } else {
                        serde_json::from_str(item.params).map_err(|e| e.to_string())?
                    };
                    self.post(bae_ui::Invocation::with_params(item.action, params))
                }
                Some("save") => {
                    let path = self.save_target(&args["args"])?;
                    let to = SaveFor::Nobody;
                    self.0
                        .saves
                        .lock()
                        .unwrap()
                        .push_back(ScriptSave { path, to });
                    self.post(bae_ui::Invocation::with_params(
                        bae_ui::action::ids::SAVE,
                        json!({"after_script": true}),
                    ))
                    .inspect_err(|_| drop(self.0.saves.lock().unwrap().pop_back()))
                }
                Some("openLayer") => self.post(bae_ui::Invocation::with_params(
                    crate::actions::ids::OPEN_LAYER,
                    json!({"layer": args["args"]["layer"]}),
                )),
                Some("openFootage") => self.post(bae_ui::Invocation::with_params(
                    crate::actions::ids::OPEN_LAYER_SOURCE,
                    json!({"item": args["args"]["item"]}),
                )),
                Some("queueWindow") if args["args"]["show"] == false => Ok(Value::Null),
                Some("queueWindow") => self.post(bae_ui::Invocation::with_params(
                    bae_ui::action::ids::OPEN_PANEL,
                    json!({"id": "render_queue"}),
                )),
                Some("purge") => self.post(bae_ui::Invocation::with_params(
                    "motion.edit.purge",
                    json!({"what": "all_memory"}),
                )),
                Some("render") => {
                    self.post(bae_ui::Invocation::new(crate::render_queue::keys::START))
                }
                _ => Err("unknown command".into()),
            },
            // From a session (`desktopDialog`); interactive runs show them
            // through their windows (`actions::Actions::perform`).
            "folder" | "pickFile" => {
                let picker = self.0.picker.lock().unwrap().clone();
                let picker = picker.ok_or("file dialogs are unavailable")?;
                let title = args["title"].as_str();
                Ok(if op == "folder" {
                    json!(
                        picker
                            .0
                            .pick_folder(title.unwrap_or(bae_ui::tr("Select a folder")))
                    )
                } else {
                    let request = bae_ui::files::OpenRequest {
                        title: title.unwrap_or(bae_ui::tr("Open")).into(),
                        ..Default::default()
                    };
                    json!(picker.0.open(&request).into_iter().next())
                })
            }
            "menuId" => {
                let name = args["name"].as_str().ok_or("expected menu title")?;
                Ok(json!(
                    menu_item(&|i| i.title == name || bae_ui::tr(i.title) == name)
                        .map_or(0, |i| script_id(&i))
                ))
            }
            op if op.starts_with("queue") => self.queue(stage, op, args),
            "assetFile" => {
                let (file, found) = self.asset_file(stage, args)?;
                let kind = asset_attr(stage, args, "kind");
                // A placeholder stands for footage that is missing; a solid
                // has none.
                let missing = match &file {
                    Some(_) => found.is_none(),
                    None => kind == Some(bae_model::Value::Enum("placeholder".into())),
                };
                let shown = found.or(file.map(|f| f.original.into()));
                let sequence = asset_attr(stage, args, "sequence:pattern").is_some();
                Ok(json!({"file": shown, "missing": missing, "sequence": sequence}))
            }
            "guessAlpha" => {
                let (_, found) = self.asset_file(stage, args)?;
                let library = crate::media_library::own();
                let alpha = found.and_then(|path| crate::import::guess_alpha(&library, &path));
                Ok(match alpha {
                    Some(bae_media::AlphaMode::Premultiplied) => json!("premultiplied"),
                    Some(bae_media::AlphaMode::Straight) => json!("straight"),
                    _ => Value::Null,
                })
            }
            "photoshop" => {
                let kind =
                    serde_json::from_value(args["kind"].clone()).map_err(|e| e.to_string())?;
                crate::dialogs::photoshop::script_photoshop(&self.path(args)?, kind)
            }
            "import" => {
                let layer = bae_model::psd::LayerImage::KEY;
                if args["keep"] == true && asset_attr(stage, args, layer).is_some() {
                    return Err("reloading one layer of a Photoshop file is not supported by BAE scripting yet".into());
                }
                let path = self.path(args)?;
                let (sequence, alphabetical) = (&args["sequence"], &args["alphabetical"]);
                let end = |i: usize| args["range"][i].as_i64();
                // Read again, a part of a sequence is that part.
                let item = args["item"].as_str().and_then(|p| PrimPath::new(p).ok());
                let part = item.filter(|_| args["keep"] == true);
                let part =
                    part.and_then(|item| bae_model::asset::sequence_part(&stage.prim(&item)?));
                let file = crate::import::script_footage(
                    &path,
                    *sequence == true,
                    *alphabetical == true,
                    end(0).zip(end(1)).or(part),
                )?;
                Ok(json!(file))
            }
            _ => self.file(op, args),
        }
    }
}

/// An attribute the asset `args["item"]` has.
fn asset_attr(stage: &Stage, args: &Value, attr: &str) -> Option<bae_model::Value> {
    let item = PrimPath::new(args["item"].as_str()?).ok()?;
    stage.prim(&item)?.value(attr).cloned()
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    fn desktop(file: &Path) -> Desktop {
        Desktop::new(
            crate::SharedRenderQueue::default(),
            bae_ui::files::ProjectFile::default(),
            Some(file.to_owned()),
        )
    }

    fn get(d: &Desktop, key: &str) -> Value {
        d.setting("setting", &json!({"section": "s", "key": key}))
            .unwrap()
    }

    fn save(d: &Desktop, key: &str, value: &str) -> Result<Value> {
        d.setting(
            "saveSetting",
            &json!({"section": "s", "key": key, "value": value}),
        )
    }

    #[test]
    fn a_corrupt_settings_file_is_moved_aside() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("jsx-settings.json");
        std::fs::write(&file, b"{not json").unwrap();
        let d = desktop(&file);
        assert_eq!(get(&d, "k"), Value::Null);
        assert!(dir.path().join("jsx-settings.json.corrupt").exists());
        save(&d, "k", "v").unwrap();
        assert_eq!(get(&desktop(&file), "k"), json!("v"));
    }

    #[test]
    fn settings_are_bounded_and_unchanged_values_are_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("jsx-settings.json");
        let d = desktop(&file);
        save(&d, "k", "v").unwrap();
        std::fs::remove_file(&file).unwrap();
        save(&d, "k", "v").unwrap();
        assert!(!file.exists(), "the same value is not written again");
        let over = "x".repeat(MAX_SETTING_BYTES + 1);
        assert!(save(&d, "big", &over).unwrap_err().contains("too large"));
        let chunk = "x".repeat(MAX_SETTING_BYTES);
        for i in 0..3 {
            save(&d, &format!("c{i}"), &chunk).unwrap();
        }
        assert!(save(&d, "c3", &chunk).unwrap_err().contains("full"));
        assert_eq!(get(&d, "k"), json!("v"));
        assert_eq!(get(&d, "c3"), Value::Null);
    }
}

#[cfg(test)]
mod file_tests {
    use super::*;

    /// A desktop and the preferences it reads (kept alive by the caller).
    fn desktop(write_files: bool) -> (Desktop, Arc<bae_prefs::PrefsStore>) {
        let d = Desktop::new(
            crate::SharedRenderQueue::default(),
            bae_ui::files::ProjectFile::default(),
            None,
        );
        let prefs = Arc::new(bae_prefs::PrefsStore::default());
        let mut p = (*prefs.current()).clone();
        p.set(WRITE_FILES_PREF, write_files);
        prefs.set(p).unwrap();
        d.use_preferences(&prefs);
        (d, prefs)
    }

    #[test]
    fn paths_resolve_as_extendscript_names_them() {
        let (d, _prefs) = desktop(false);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(d.resolve("x"), app_folder().join("x"));
        assert_eq!(
            d.file("setCurrent", &json!({"path": dir.path()})).unwrap(),
            json!(true)
        );
        assert_eq!(d.resolve("a/./../b.txt"), dir.path().join("b.txt"));
        let home = bae_platform::dirs::home_dir().unwrap();
        assert_eq!(d.resolve("~/x y.txt"), home.join("x y.txt"));
        assert_eq!(d.resolve("~"), home);
        assert!(known_folder("userData").is_some_and(|p| p.is_absolute()));
        if cfg!(windows) {
            assert!(known_folder("system").unwrap().ends_with("SYSTEM32"));
        }
    }

    /// `encoding = "BINARY"`: each character is one byte, as scripts write
    /// their PNG icons; text stays UTF-8.
    #[test]
    fn binary_files_hold_one_byte_per_character() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("icon.png");
        let (d, _prefs) = desktop(true);
        let png = "\u{89}PNG\r\n\u{1a}\n\u{ff}";
        d.file("open", &json!({"path": file, "mode": "w"})).unwrap();
        d.file(
            "append",
            &json!({"path": file, "text": png, "encoding": "BINARY"}),
        )
        .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"\x89PNG\r\n\x1a\n\xff");
        let read = |encoding: &str| {
            d.file(
                "open",
                &json!({"path": file, "mode": "r", "encoding": encoding}),
            )
            .unwrap()
        };
        assert_eq!(read("binary"), json!(png));
        std::fs::write(&file, "\u{e9}").unwrap();
        assert_eq!(read("UTF-8"), json!("\u{e9}"));
        assert_eq!(read("BINARY"), json!("\u{c3}\u{a9}"));
    }

    #[test]
    fn writing_needs_the_preference() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("out.txt");
        let text = json!({"path": file, "text": "x"});
        let (d, _prefs) = desktop(false);
        // As in AE: open succeeds, the write is refused.
        assert_eq!(
            d.file("open", &json!({"path": file, "mode": "w"})).unwrap(),
            json!(true)
        );
        assert!(!file.exists());
        assert_eq!(d.file("append", &text).unwrap_err(), PERMISSION_DENIED);
        assert!(
            d.file("mkdir", &json!({"path": dir.path().join("sub")}))
                .is_err()
        );
        assert!(
            d.file("callSystem", &json!({"command": "echo hi"}))
                .is_err()
        );
        std::fs::write(&file, "kept").unwrap();
        assert_eq!(
            d.file("open", &json!({"path": file, "mode": "r"})).unwrap(),
            json!("kept")
        );
        assert!(d.file("remove", &json!({"path": file})).is_err());
        assert!(file.exists());

        let (d, _prefs) = desktop(true);
        d.file("open", &json!({"path": file, "mode": "w"})).unwrap();
        d.file("append", &text).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "x");
        assert_eq!(
            d.file("rename", &json!({"path": file, "to": "renamed.txt"}))
                .unwrap(),
            json!(dir.path().join("renamed.txt"))
        );
        assert_eq!(
            d.file("mkdir", &json!({"path": dir.path().join("a/b")}))
                .unwrap(),
            json!(true)
        );
    }
}
