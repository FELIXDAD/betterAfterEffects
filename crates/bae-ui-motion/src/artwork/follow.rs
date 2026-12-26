//! Layers pasted from Illustrator follow their .ai file: saved there, they are as it is
//! here a moment later, but for what was changed on them in BAE
//! ([`bae_interop_ai::follow`] works that out).
//!
//! The clipboard does not say where the document is. It is looked for by its name in the
//! project's folder and among the files Illustrator opened last, and is it when it has the
//! same artboards; the panel in Illustrator says it. Everything that takes time is done on
//! threads, with a reading copy of the project; the document's thread runs the commands, a
//! few milliseconds of them between two frames, as one undo step.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

#[cfg(test)]
pub(crate) use bae_interop_ai::follow::LINKS;
use bae_interop_ai::follow::{self, Changes, Link, Told};
use bae_interop_ai::{Copied, read_own_data};
use bae_model::{AssetFile, BY_ITSELF, Change, PrimPath, PrimType, Stage, Value, asset};
use bae_ui::presence::Collaborators;
use bae_ui::{Invocation, PanelContext, tr};
use serde_json::json;

use super::{Job, Paster, Placement, STACK, Target, on_axes};
use bae_motion::query;

use crate::session::SharedSession;

/// A link of the project whose file is known.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Linked {
    pub link: PrimPath,
    pub file: AssetFile,
    /// It is known what of the file is in the comp.
    pub begun: bool,
}

/// The links of the project.
pub(crate) fn links(stage: &Stage) -> Arc<[Linked]> {
    let Ok(folder) = PrimPath::new(follow::LINKS) else {
        return Arc::default();
    };
    let one = |link: &PrimPath| {
        let view = stage.prim(link)?;
        Some(Linked {
            link: link.clone(),
            file: AssetFile::from_prim(&view)?,
            begun: view.value(follow::BEGUN) == Some(&Value::Bool(true)),
        })
    };
    stage.children(&folder).iter().filter_map(one).collect()
}

/// A file that was saved, and the link of layers that follow it.
#[derive(Clone, Debug)]
pub(crate) struct SavedFile {
    pub link: PrimPath,
    pub path: PathBuf,
    pub current: AssetFile,
}

/// What a thread found out.
enum Found {
    /// How the layers of a link are to follow, and how many of them were found in the file.
    Begun(PrimPath, Result<(Link, usize, usize), String>),
    /// What a saved file changes, for the project as it was at `revision`.
    Changed {
        of: SavedFile,
        revision: u64,
        tries: u32,
        what: Box<Result<(Arc<Job>, Changes), String>>,
    },
    /// The layers are as the file is, or why they are not.
    Done(SavedFile, Told, Result<(), String>),
}

/// Looks after the links: a part of what is looked at every frame.
pub(crate) struct Followers {
    send: mpsc::Sender<Found>,
    found: Mutex<mpsc::Receiver<Found>>,
    state: Mutex<State>,
    /// Files to look at again because the user says so.
    asked: Mutex<Vec<SavedFile>>,
}

#[derive(Default)]
struct State {
    /// Links that are being looked at for the first time.
    beginning: HashSet<PrimPath>,
    /// Those whose layers are being brought up to date, with what was saved meanwhile.
    busy: HashMap<PrimPath, Option<SavedFile>>,
    /// Saved files somebody else in the project may take care of.
    later: VecDeque<(Instant, SavedFile)>,
    /// Layers whose objects are gone, for the user to say what becomes of them.
    lost: Vec<PrimPath>,
}

impl Default for Followers {
    fn default() -> Self {
        let (send, found) = mpsc::channel();
        Followers {
            send,
            found: Mutex::new(found),
            state: Mutex::default(),
            asked: Mutex::default(),
        }
    }
}

/// So often it is worked out again because the layers were changed meanwhile.
const TRIES: u32 = 5;
/// How long others in the project have to be first.
const OTHERS_FIRST: Duration = Duration::from_millis(1500);

impl Followers {
    /// `saved`: files the system told of since the last frame.
    pub(crate) fn frame(
        &self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        links: &[Linked],
        saved: Vec<SavedFile>,
    ) {
        let found: Vec<Found> = self.found.lock().unwrap().try_iter().collect();
        let mut state = self.state.lock().unwrap();
        for new in links.iter().filter(|l| !l.begun) {
            if state.beginning.insert(new.link.clone()) {
                self.begin(ctx, cx, new.clone());
            }
        }
        // (An undo takes back that it had begun.)
        state
            .beginning
            .retain(|l| links.iter().any(|new| new.link == *l && !new.begun));
        let asked = std::mem::take(&mut *self.asked.lock().unwrap());
        for file in asked {
            self.update(ctx, cx, &mut state, file, 0);
        }
        for file in saved {
            let wait = others_first(cx);
            match wait {
                Some(wait) => {
                    state.later.push_back((Instant::now() + wait, file));
                    ctx.request_repaint_after(wait);
                }
                None => self.update(ctx, cx, &mut state, file, 0),
            }
        }
        let now = Instant::now();
        while let Some((_, file)) = state.later.pop_front_if(|(at, _)| *at <= now) {
            // Another computer was first.
            let known = links.iter().find(|l| l.link == file.link);
            if known.is_some_and(|l| !same(&l.file, &file.current)) {
                self.update(ctx, cx, &mut state, file, 0);
            }
        }
        for found in found {
            match found {
                Found::Begun(link, Ok((how, found, all))) => {
                    tracing::info!("{link}: {found} of {all} layers are in the file");
                    if let Ok(how) = serde_json::to_string(&how) {
                        let params = json!({"link": link, "how": how, BY_ITSELF: true});
                        cx.invoke_with("layer.connect_artwork", params);
                    }
                }
                Found::Begun(link, Err(why)) => tracing::warn!("{link} is not followed: {why}"),
                Found::Changed {
                    of,
                    revision,
                    tries,
                    what,
                } => match *what {
                    Ok(_) if tries < TRIES && !still(cx.stage, revision) => {
                        state.busy.remove(&of.link);
                        self.update(ctx, cx, &mut state, of, tries + 1);
                    }
                    Ok((job, changes)) => self.apply(ctx, cx, &mut state, of, &job, changes),
                    Err(why) => {
                        tracing::warn!("{}: {why}", of.path.display());
                        let text = tr(NOT_READ).replace("{file}", &name(&of.path));
                        cx.notice(text.replace("{why}", tr(&why)));
                        self.next(ctx, cx, &mut state, &of.link);
                    }
                },
                Found::Done(of, told, result) => {
                    match result {
                        Ok(()) => say(cx, &of.path, &told),
                        Err(why) => {
                            let text = tr(NOT_READ).replace("{file}", &name(&of.path));
                            cx.notice(text.replace("{why}", tr(&why)));
                        }
                    }
                    self.next(ctx, cx, &mut state, &of.link);
                }
            }
        }
    }

    fn begin(&self, ctx: &egui::Context, cx: &PanelContext<'_>, new: Linked) {
        let (stage, send, ctx) = (cx.stage.reading_copy(), self.send.clone(), ctx.clone());
        let project = project(cx);
        thread("follow artwork", move || {
            let assets = crate::import::asset_files(project.as_deref());
            let path = crate::import::located(&assets, &new.file);
            let path = path.ok_or_else(|| "the file is not there".to_owned());
            let found = path.and_then(|path| {
                let copied = on_axes(read_own_data(&path)?);
                follow::begin(&stage, &new.link, &copied)
            });
            let _ = send.send(Found::Begun(new.link, found));
            ctx.request_repaint();
        });
    }

    /// Works out what `file` changes, unless that is still being done for what was saved before:
    /// then after that.
    fn update(
        &self,
        ctx: &egui::Context,
        cx: &PanelContext<'_>,
        state: &mut State,
        file: SavedFile,
        tries: u32,
    ) {
        if let Some(next) = state.busy.get_mut(&file.link) {
            *next = Some(file);
            return;
        }
        state.busy.insert(file.link.clone(), None);
        let stage = cx.stage.reading_copy();
        let revision = cx.stage.revision();
        // (Notes the changes from now on.)
        let _ = cx.stage.changes_since(revision);
        let (send, ctx, target) = (self.send.clone(), ctx.clone(), target(cx, &file.link));
        let desktop = cx
            .resources
            .get::<crate::script_services::Desktop>()
            .cloned();
        thread("follow artwork", move || {
            let draw = |stage: &Stage, comp: &PrimPath| {
                let desktop = desktop.as_ref().ok_or("nothing to draw with")?;
                desktop.draw(stage, comp)
            };
            let what = (|| {
                let link = follow::read_link(&stage, &file.link).ok_or("the link is gone")?;
                let job = Job::new(link.placing);
                let copied = on_axes(read_own_data(&file.path)?);
                job.step("read");
                let copied: Copied = job.with_patterns(copied, &target, &draw);
                let changes = follow::changes(&stage, &file.link, &copied)?;
                job.step("compare");
                Ok((job, changes))
            })();
            let _ = send.send(Found::Changed {
                of: file,
                revision,
                tries,
                what: Box::new(what),
            });
            ctx.request_repaint();
        });
    }

    fn apply(
        &self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        state: &mut State,
        of: SavedFile,
        job: &Arc<Job>,
        mut changes: Changes,
    ) {
        let told = std::mem::take(&mut changes.told);
        let nothing = changes.is_empty();
        let steps = job.progress().steps;
        let steps: Vec<String> = (steps.iter())
            .map(|(name, ms)| format!("{name} {ms:.0}"))
            .collect();
        tracing::info!(
            "{} of its layers changed, {} new, {} gone; ms: {}",
            told.changed.len(),
            told.added.len(),
            told.gone.len(),
            steps.join(", ")
        );
        state.lost = lost(cx.stage, &of.link, &told);
        let set = |attr: &str, value: Value| (of.link.clone(), attr.to_owned(), Some(value));
        if let Some(link) = changes.link.take()
            && let Ok(how) = serde_json::to_string(&link)
        {
            changes.set.push(set(follow::HOW, Value::String(how)));
        }
        changes
            .set
            .push(set(asset::attrs::SIZE, Value::Int(of.current.size as i64)));
        if let Some(at) = of.current.mtime_ms {
            changes.set.push(set(asset::attrs::MTIME, Value::Int(at)));
        }
        if nothing {
            // Only what is noted for the next time: no step of anybody's.
            let value = |(path, attr, value): (PrimPath, String, Option<Value>)| json!({"path": path, "attr": attr, "value": value});
            let set: Vec<_> = changes.set.into_iter().map(value).collect();
            cx.invoke_with("layer.follow_artwork", json!({"set": set, BY_ITSELF: true}));
            say(cx, &of.path, &told);
            self.next(ctx, cx, state, &of.link);
            return;
        }
        let (send, repaint, saved) = (self.send.clone(), ctx.clone(), of.clone());
        let done = move |result| {
            let _ = send.send(Found::Done(saved, told, result));
            repaint.request_repaint();
        };
        let placement = Placement::follow(job, changes, &target(cx, &of.link), done);
        match (placement, cx.resources.get::<Paster>()) {
            // (What is saved meanwhile waits until this is done.)
            (Ok(placement), Some(paster)) => return paster.paste(placement),
            (Err(why), _) => tracing::warn!("{}: {why}", of.path.display()),
            (_, None) => {}
        }
        self.next(ctx, cx, state, &of.link);
    }

    /// What was saved while a link was busy.
    fn next(&self, ctx: &egui::Context, cx: &PanelContext<'_>, state: &mut State, link: &PrimPath) {
        if let Some(Some(file)) = state.busy.remove(link) {
            self.update(ctx, cx, state, file, 0);
        }
    }

    /// The layers whose objects were gone from the file the last time, too many to be deleted
    /// unasked.
    pub(crate) fn take_lost(&self) -> Vec<PrimPath> {
        std::mem::take(&mut self.state.lock().unwrap().lost)
    }
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().name(name.into());
    if let Err(e) = thread.stack_size(STACK).spawn(work) {
        tracing::warn!("{name}: {e}");
    }
}

fn project(cx: &PanelContext<'_>) -> Option<PathBuf> {
    let project = cx.resources.get::<bae_ui::files::ProjectFile>();
    project.and_then(|p| p.get())
}

/// The layers that follow `link`.
fn layers(stage: &Stage, link: &PrimPath) -> Vec<PrimPath> {
    let of = |layer: &&PrimPath| link_of(stage, layer).as_ref() == Some(link);
    stage
        .prims_of(&PrimType::LAYER)
        .iter()
        .filter(of)
        .cloned()
        .collect()
}

/// What `layer` follows.
fn link_of(stage: &Stage, layer: &PrimPath) -> Option<PrimPath> {
    stage
        .prim(layer)?
        .value(follow::LINK)?
        .as_prim_ref()
        .cloned()
}

/// For new layers and what they show, as long as the comp of the others.
fn target(cx: &PanelContext<'_>, link: &PrimPath) -> Target {
    let layer = layers(cx.stage, link).into_iter().next();
    let comp = layer.and_then(|l| query::owning_comp(cx.stage, &l));
    let info = comp.and_then(|c| query::comp_info(cx.stage, &c));
    let (rate, duration) = match info {
        Some(info) => (info.frame_rate, info.duration),
        None => (
            bae_model::FrameRate::FPS_30,
            bae_model::Time::from_seconds(10.0),
        ),
    };
    Target::nowhere(rate, duration).beside(project(cx).as_deref())
}

fn same(a: &AssetFile, b: &AssetFile) -> bool {
    a.size == b.size && a.mtime_ms == b.mtime_ms
}

/// Whether nobody changed a layer since `revision`.
fn still(stage: &Stage, revision: u64) -> bool {
    let of_layer = |path: &PrimPath| stage.layer_of(path).is_some();
    stage.revision() == revision
        || stage.holds_since(revision, |change| match change {
            Change::AttrChanged { path, .. } => of_layer(path),
            _ => true,
        })
}

/// With others in the project each computer would bring the layers up to date: one is first.
fn others_first(cx: &PanelContext<'_>) -> Option<Duration> {
    let others = cx.resources.get::<Collaborators>()?.get();
    let others: Vec<_> = others.iter().filter(|o| o.elsewhere.is_none()).collect();
    if others.is_empty() {
        return None;
    }
    let before = others
        .iter()
        .filter(|o| o.author.as_ref() < Some(cx.author))
        .count();
    // (One person on two computers is one name.)
    let a_little = u32::from(std::process::id() as u8);
    Some(OTHERS_FIRST * before as u32 + Duration::from_millis(3) * a_little)
}

/// The layers of `told` whose objects were not found.
fn lost(stage: &Stage, link: &PrimPath, told: &Told) -> Vec<PrimPath> {
    if told.lost.is_empty() {
        return Vec::new();
    }
    let mut all = layers(stage, link);
    all.retain(|layer| {
        let view = stage.prim(layer);
        let name = view.and_then(|v| v.value("name").and_then(Value::as_str));
        name.is_some_and(|n| told.lost.iter().any(|l| l == n))
    });
    all
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

// ---------------------------------------------------------------- what is said

pub(crate) const NOT_READ: &str = "The layers from “{file}” were not updated: {why}";
pub(crate) const UPDATED: &str = "Updated from “{file}”: {parts}.";
const NEWER: &str = "Saved in Illustrator after this project: {names}. To update the layers from there, right-click one and choose Illustrator ▸ Update from the File.";
const PARTS: [&str; 5] = [
    "{n} changed",
    "{n} added",
    "deleted: {names}",
    "as in BAE, changed in both: {names}",
    "gone from the file, but changed in BAE and kept: {names}",
];
pub(crate) const LOST: &str = "More than a third of the layers from “{file}” are not in it any more: {names}. None was deleted. To delete them, right-click a layer and choose Illustrator ▸ Delete Layers Gone from the File.";

/// So many names.
const NAMED: usize = 4;

/// `files` were saved while the project was not open: whether its layers are to be as they are
/// now is the user's to say.
pub(crate) fn say_newer(cx: &mut PanelContext<'_>, files: &[PathBuf]) {
    if !files.is_empty() {
        let names: Vec<String> = files.iter().map(|f| name(f)).collect();
        cx.notice(tr(NEWER).replace("{names}", &listed(&names)));
    }
}

fn say(cx: &mut PanelContext<'_>, path: &Path, told: &Told) {
    if let Some(text) = said(&name(path), told) {
        cx.notice(text);
    }
}

/// `None`: there is nothing to say.
fn listed(names: &[String]) -> String {
    let mut out = names[..names.len().min(NAMED)].join(", ");
    if names.len() > NAMED {
        out += ", …";
    }
    out
}

pub(crate) fn said(file: &str, told: &Told) -> Option<String> {
    if !told.lost.is_empty() {
        let text = tr(LOST).replace("{file}", file);
        return Some(text.replace("{names}", &listed(&told.lost)));
    }
    let lists = [
        &told.changed,
        &told.added,
        &told.gone,
        &told.kept,
        &told.left,
    ];
    let parts: Vec<String> = (PARTS.iter().zip(lists))
        .filter(|(_, list)| !list.is_empty())
        .map(|(part, list)| {
            let text = tr(part).replace("{n}", &list.len().to_string());
            text.replace("{names}", &listed(list))
        })
        .collect();
    // What only changed is seen.
    let seen = told.gone.is_empty() && told.kept.is_empty() && told.left.is_empty();
    let parts = parts.join("; ");
    (!seen).then(|| {
        tr(UPDATED)
            .replace("{file}", file)
            .replace("{parts}", &parts)
    })
}

pub(crate) const ZH: &[(&str, &str)] = &[
    (NOT_READ, "“{file}”的图层没有更新：{why}"),
    (UPDATED, "已按“{file}”更新：{parts}。"),
    (
        NEWER,
        "工程存过以后，这些文件又存过：{names}。要让它们的图层跟上，右键点一个图层，选“Illustrator > 按文件更新”。",
    ),
    (PARTS[0], "改了 {n} 个"),
    (PARTS[1], "新增 {n} 个"),
    (PARTS[2], "删掉了：{names}"),
    (PARTS[3], "两边都改过，保留 BAE 的：{names}"),
    (PARTS[4], "文件里已经没有，但在 BAE 里改过，留着：{names}"),
    (
        LOST,
        "“{file}”里有三分之一以上的图层对不上了：{names}。一个都没有删。要删掉它们，右键点一个图层，选“Illustrator > 删除文件里已经没有的图层”。",
    ),
    ("Update from Illustrator", "按 Illustrator 更新"),
    ("Connect to Illustrator File", "连接到 Illustrator 文件"),
    ("Disconnect from Illustrator", "断开和 Illustrator 的连接"),
    (EDIT, "在 Illustrator 里编辑"),
    (UPDATE, "按文件更新"),
    (CONNECT, "连接到文件..."),
    (DISCONNECT, "断开连接"),
    (DELETE_GONE, "删除文件里已经没有的图层"),
    (
        NO_FILE,
        "不知道这些图层是哪个 Illustrator 文件的，或者文件不在了。",
    ),
    (CONNECT_TITLE, "连接到 Illustrator 文件"),
    (ANOTHER, "“{file}”不是这些图层来自的那个文档。"),
    ("the file is not there", "找不到文件"),
    ("the link is gone", "连接已经没有了"),
    (
        "it has no data of Illustrator's",
        "里面没有 Illustrator 的数据",
    ),
    ("another format", "格式不认识"),
    ("nothing to see", "里面没有看得见的东西"),
];

// ---------------------------------------------------------------- finding the file

/// Where the document called `title` with these artboards may be: `said`, else in the project's
/// folder, else among the files Illustrator opened last.
pub(crate) fn find(
    title: &str,
    boards: &[String],
    said: Option<&Path>,
    project: Option<&Path>,
) -> Option<PathBuf> {
    let is_it = |path: &Path| {
        let ours = read_own_data(path).ok()?.boards;
        let ids: Vec<_> = ours
            .iter()
            .map(|b| &b.id)
            .filter(|id| !id.is_empty())
            .collect();
        // (An old file has none: then the name has to do.)
        let same = boards.is_empty() || boards.iter().any(|b| ids.contains(&b));
        same.then(|| path.to_owned())
    };
    if let Some(said) = said {
        return is_it(said);
    }
    let named = |path: &Path| {
        let is = path.file_name().map(|n| n.to_string_lossy().into_owned());
        is.is_some_and(|n| n.eq_ignore_ascii_case(title)) && path.is_file()
    };
    if title.is_empty() {
        return None;
    }
    let beside = project
        .and_then(Path::parent)
        .map(|dir| within(dir, &named));
    let opened = || recent_files().into_iter().filter(|p| named(p));
    let mut all = beside.into_iter().flatten().chain(opened());
    all.find_map(|p| is_it(&p))
}

/// The files in `dir` that `are`, a few folders deep.
fn within(dir: &Path, are: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    const DEEP: usize = 4;
    const MOST: usize = 20_000;
    let mut out = Vec::new();
    let mut left = VecDeque::from([(dir.to_owned(), 0)]);
    let mut seen = 0;
    while let Some((dir, depth)) = left.pop_front() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > MOST {
                return out;
            }
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() && depth < DEEP => left.push_back((path, depth + 1)),
                Ok(_) if are(&path) => out.push(path),
                _ => {}
            }
        }
    }
    out
}

/// The files Illustrator opened last, the newest version's first.
fn recent_files() -> Vec<PathBuf> {
    use bae_platform::dirs;
    let base = match cfg!(windows) {
        true => dirs::user_config_dir().map(|d| d.join("Adobe")),
        false => dirs::home_dir().map(|d| d.join("Library/Preferences")),
    };
    let Some(base) = base else { return Vec::new() };
    let folders = |dir: &Path| {
        let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
        all.map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect::<Vec<_>>()
    };
    let ours = |p: &PathBuf| {
        let name = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        name.starts_with("Adobe Illustrator") && name.ends_with("Settings")
    };
    let mut settings: Vec<PathBuf> = folders(&base).into_iter().filter(ours).collect();
    settings.sort();
    let mut out = Vec::new();
    for dir in settings.iter().rev().flat_map(|s| folders(s)) {
        // (Its name is in the language Illustrator is in.)
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let size = file.metadata().map_or(0, |m| m.len());
            if name.starts_with("Adobe Illustrator ") && size < 4 << 20 {
                let data = std::fs::read(file.path()).unwrap_or_default();
                out.extend(paths_in(&String::from_utf8_lossy(&data)));
            }
        }
    }
    out
}

/// The values of `/path [ length` in Illustrator's settings: their bytes in hexadecimal.
fn paths_in(settings: &str) -> Vec<PathBuf> {
    let mut lines = settings.split(['\r', '\n']).map(str::trim);
    let mut out = Vec::new();
    while let Some(line) = lines.next() {
        let Some(length) = line.strip_prefix("/path [ ") else {
            continue;
        };
        let length: usize = length.parse().unwrap_or(0);
        let mut bytes = Vec::with_capacity(length.min(4096));
        for hex in lines.by_ref().take(256).take_while(|l| *l != "]") {
            let two = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
            bytes.extend((0..hex.len()).step_by(2).filter_map(two));
        }
        if bytes.len() == length
            && let Ok(path) = String::from_utf8(bytes)
        {
            out.push(PathBuf::from(path));
        }
    }
    out
}

/// After the paste `job`: the file of its layers is looked for, on this thread, and `run` is
/// given what connects them. `said`: Illustrator said which it is.
pub fn connect(job: &Job, said: Option<&Path>, project: Option<&Path>, run: &dyn Fn(Invocation)) {
    let Some((link, title, boards)) = job.link.lock().clone() else {
        return;
    };
    let started = Instant::now();
    let Some(path) = find(&title, &boards, said, project) else {
        tracing::info!("“{title}” was not found: its layers follow no file");
        return;
    };
    tracing::info!(
        "the layers follow a file, found in {:.0?}",
        started.elapsed()
    );
    let params = json!({"link": link, "file": path, BY_ITSELF: true});
    run(Invocation::with_params("layer.connect_artwork", params));
}

// ---------------------------------------------------------------- the layer menu

pub(crate) const EDIT: &str = "Edit in Illustrator";
pub(crate) const UPDATE: &str = "Update from the File";
pub(crate) const CONNECT: &str = "Connect to a File...";
pub(crate) const DISCONNECT: &str = "Disconnect";
pub(crate) const DELETE_GONE: &str = "Delete Layers Gone from the File";
const NO_FILE: &str = "The Illustrator file of these layers is not known or not there.";
const CONNECT_TITLE: &str = "Connect to an Illustrator File";
const ANOTHER: &str = "“{file}” is not the document these layers are from.";

fn selected(cx: &PanelContext<'_>, session: &SharedSession) -> Vec<PrimPath> {
    let layers = session.lock().selected_layers.clone();
    // (A layer from another project has not brought it.)
    let linked = |l: &PrimPath| link_of(cx.stage, l).is_some_and(|l| cx.stage.has_prim(&l));
    layers.into_iter().filter(linked).collect()
}

/// Whether a selected layer is from Illustrator and may follow its file.
pub(crate) fn is_selected(cx: &PanelContext<'_>, session: &SharedSession) -> bool {
    !selected(cx, session).is_empty()
}

/// What of the menu cannot be chosen now.
pub(crate) fn off(cx: &PanelContext<'_>, session: &SharedSession) -> Vec<&'static str> {
    let known = links(cx.stage);
    let mut of = selected(cx, session).into_iter();
    let known =
        of.any(|l| link_of(cx.stage, &l).is_some_and(|l| known.iter().any(|k| k.link == l)));
    let lost = cx
        .resources
        .get::<Arc<Followers>>()
        .is_some_and(|f| !f.state.lock().unwrap().lost.is_empty());
    let mut off = Vec::new();
    if !known {
        off.extend([EDIT, UPDATE]);
    }
    if !lost {
        off.push(DELETE_GONE);
    }
    off
}

/// The links of `layers`, each once.
fn links_of(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    let mut of: Vec<PrimPath> = layers.iter().filter_map(|l| link_of(stage, l)).collect();
    of.sort();
    of.dedup();
    of
}

/// Those of the links `of` whose file is there, and where.
fn files(cx: &PanelContext<'_>, of: &[PrimPath]) -> Vec<(Linked, PathBuf)> {
    let known = links(cx.stage);
    let known = known.iter().filter(|l| of.contains(&l.link)).cloned();
    let assets = crate::import::asset_files(project(cx).as_deref());
    let place = |l: Linked| crate::import::located(&assets, &l.file).map(|path| (l, path));
    known.filter_map(place).collect()
}

/// The files the selected layers are from.
pub(crate) fn originals(cx: &PanelContext<'_>, session: &SharedSession) -> Vec<PathBuf> {
    let of = links_of(cx.stage, &selected(cx, session));
    let mut paths: Vec<PathBuf> = files(cx, &of).into_iter().map(|(_, p)| p).collect();
    paths.sort();
    paths.dedup();
    paths
}

/// Runs what was chosen; `false`: that was none of these.
pub(crate) fn chosen(cx: &mut PanelContext<'_>, session: &SharedSession, title: &str) -> bool {
    if ![EDIT, UPDATE, CONNECT, DISCONNECT, DELETE_GONE].contains(&title) {
        return false;
    }
    let layers = selected(cx, session);
    let of = links_of(cx.stage, &layers);
    let files = files(cx, &of);
    match title {
        EDIT | UPDATE if files.is_empty() => cx.notice(tr(NO_FILE)),
        EDIT => originals(cx, session)
            .iter()
            .for_each(|p| bae_platform::open(p)),
        UPDATE => {
            if let Some(followers) = cx.resources.get::<Arc<Followers>>() {
                let mut asked = followers.asked.lock().unwrap();
                for (linked, path) in files {
                    if let Ok(current) = AssetFile::from_path(&path, None, false) {
                        let link = linked.link;
                        asked.push(SavedFile {
                            link,
                            path,
                            current,
                        });
                    }
                }
            }
        }
        CONNECT => {
            let request = bae_ui::files::OpenRequest {
                title: tr(CONNECT_TITLE).to_owned(),
                filters: vec![("Adobe Illustrator".to_owned(), vec!["ai".to_owned()])],
                multiple: false,
                folders: false,
            };
            let path = bae_ui::files::SharedFilePicker::open(cx.resources, &request);
            let Some(path) = path.into_iter().next() else {
                return true;
            };
            for link in of {
                let boards = follow::read_link(cx.stage, &link).map(|l| l.boards);
                if find("", &boards.unwrap_or_default(), Some(&path), None).is_none() {
                    cx.notice(tr(ANOTHER).replace("{file}", &name(&path)));
                    return true;
                }
                let params = json!({"link": link, "file": path});
                cx.invoke_with("layer.connect_artwork", params);
            }
        }
        DISCONNECT => cx.invoke_with("layer.unlink_artwork", json!({ "layers": layers })),
        DELETE_GONE => {
            let lost = cx.resources.get::<Arc<Followers>>().map(|f| f.take_lost());
            let lost = lost.unwrap_or_default();
            let there = lost.into_iter().filter(|l| cx.stage.prim(l).is_some());
            let there: Vec<_> = there.collect();
            if !there.is_empty() {
                cx.invoke_with("layer.delete", json!({ "layers": there }));
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_read_from_illustrators_settings() {
        let hex = |s: &str| {
            let hex: String = s.bytes().map(|b| format!("{b:02x}")).collect();
            let lines: Vec<_> = hex.as_bytes().chunks(64).collect();
            let lines = lines.iter().map(|l| std::str::from_utf8(l).unwrap());
            format!(
                "[ {}\r\t\t{}\r\t]",
                s.len(),
                lines.collect::<Vec<_>>().join("\r\t\t")
            )
        };
        let long = format!("/work/{}/海报.ai", "deep/".repeat(12));
        let text = format!(
            "/a {{\r\t/path {}\r\t/name {}\r}}\r/b {{\r\t/path {}\r}}\r/path [ 9\r\t12\r]\r",
            hex("/work/a.ai"),
            hex("a.ai"),
            hex(&long)
        );
        assert_eq!(
            paths_in(&text),
            [PathBuf::from("/work/a.ai"), PathBuf::from(long)]
        );
    }

    #[test]
    fn only_what_is_not_seen_is_said() {
        let names = |n: usize| (0..n).map(|i| format!("L{i}")).collect::<Vec<_>>();
        let mut told = Told {
            changed: names(3),
            added: names(1),
            ..Told::default()
        };
        assert_eq!(said("a.ai", &told), None);
        told.kept = names(6);
        let text = said("a.ai", &told).unwrap();
        assert!(text.contains("a.ai") && text.contains("L3, …"), "{text}");
        told.lost = names(2);
        assert!(said("a.ai", &told).unwrap().contains("L0, L1"));
        assert!(
            ZH.iter()
                .all(|(en, zh)| en.matches('{').count() == zh.matches('{').count())
        );
    }
}
