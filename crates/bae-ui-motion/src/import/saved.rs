//! Illustrator and PDF footage follows its file: saved in Illustrator, it is
//! read again at once, while BAE's window is behind. So do layers pasted from
//! there ([`crate::artwork::follow`]), whose files are watched here, too.
//!
//! A thread waits for the system to tell of a file ([`bae_platform::watch`]; it
//! asks for nothing by itself), waits until the file is whole and reads it.
//! The UI thread only runs the command, which is no step of the user's, and what
//! was read is what is drawn next. Preferences ▸ Import ▸ Auto-Reload turns it off.
use super::auto_reload::{Source, asset_files, located};
use super::{ImportDefaults, Probed};
use crate::artwork::follow::{Followers, Linked, SavedFile};
use crate::footage_status::{FootageStatus, footage_changed};
use bae_interop_ai::footage::{Stamp, is_whole, stamp};
use bae_model::{AssetFile, PrimPath, PrimType, Stage};
use bae_platform::watch::{Waker, Watch};
use bae_ui::PanelContext;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

/// A file nothing happened to for so long is saved: of several saves in a row
/// only the last counts.
const QUIET: Duration = Duration::from_millis(60);
/// One that cannot be read yet is tried again after this, then after twice as
/// long, and so on.
const AGAIN: Duration = Duration::from_millis(200);
const TRIES: u32 = 5;

/// The files to follow: all of them, each time they change.
struct Follow {
    project: Option<PathBuf>,
    sources: Vec<Source>,
    links: Vec<Linked>,
    defaults: ImportDefaults,
    ctx: egui::Context,
}

/// Items whose file was saved.
struct Update {
    items: Vec<(PrimPath, AssetFile)>,
    /// The file as it is now.
    current: AssetFile,
    file: bae_motion::ImportFile,
}

/// What was saved.
#[derive(Default)]
struct News {
    updates: Vec<Update>,
    links: Vec<SavedFile>,
    /// Files of links that were saved while the project was not open.
    newer: Vec<PathBuf>,
}

struct Thread {
    send: Option<mpsc::Sender<Follow>>,
    waker: Waker,
    saved: Mutex<mpsc::Receiver<News>>,
}

impl Thread {
    fn start() -> std::io::Result<Self> {
        let (watch, waker) = Watch::new()?;
        let (send, asked) = mpsc::channel();
        let (complete, saved) = mpsc::channel();
        std::thread::Builder::new()
            .name("bae-saved-footage".into())
            .spawn(move || run(watch, &asked, &complete))?;
        let (send, saved) = (Some(send), Mutex::new(saved));
        Ok(Self { send, waker, saved })
    }

    fn follow(&self, follow: Follow) {
        if let Some(send) = &self.send {
            let _ = send.send(follow);
            self.waker.wake();
        }
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        self.send = None;
        self.waker.wake();
    }
}

/// What the thread was asked last.
#[derive(Default)]
struct Asked {
    revision: Option<u64>,
    items: Arc<[PrimPath]>,
    links: Arc<[Linked]>,
    project: Option<PathBuf>,
    on: bool,
}

#[derive(Default)]
pub(super) struct Saved {
    thread: OnceLock<Option<Thread>>,
    asked: Mutex<Asked>,
}

impl Saved {
    /// Every frame: the thread is told when the footage is another, and items
    /// whose files were saved take them.
    pub(super) fn follow(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>, on: bool) {
        let links = self.keep(ctx, cx, on);
        let mut news = News::default();
        if let Some(Some(thread)) = self.thread.get() {
            for more in thread.saved.lock().unwrap().try_iter() {
                news.updates.extend(more.updates);
                news.links.extend(more.links);
                news.newer.extend(more.newer);
            }
        }
        if let Some(followers) = cx.resources.get::<Arc<Followers>>() {
            followers.frame(ctx, cx, &links, news.links);
            crate::artwork::follow::say_newer(cx, &news.newer);
        }
        let updates = news.updates;
        if updates.is_empty() {
            return;
        }
        FootageStatus::shared(ctx).look_soon();
        let mut reloads = Vec::new();
        for update in updates.into_iter().filter(|_| on) {
            for (item, file) in update.items {
                // Not one that got another file meanwhile, nor one that somebody
                // else in the project had read again.
                let now = cx.stage.prim(&item);
                let now = now.and_then(|prim| AssetFile::from_prim(&prim));
                if now.is_some_and(|now| {
                    now.original == file.original && !same(&now, &update.current)
                }) {
                    let file = update.file.clone();
                    reloads.push(bae_motion::ReloadItem { item, file });
                }
            }
        }
        super::apply_reloads(cx, reloads, true);
    }

    /// Returns the links there are.
    fn keep(&self, ctx: &egui::Context, cx: &PanelContext<'_>, on: bool) -> Arc<[Linked]> {
        let project = cx.resources.get::<bae_ui::files::ProjectFile>();
        let project = project.and_then(|p| p.get());
        let mut asked = self.asked.lock().unwrap();
        let revision = cx.stage.revision();
        let changed = |r| r != revision && footage_changed(cx.stage, r, &asked.items);
        let links = match asked.revision == Some(revision) {
            true => asked.links.clone(),
            false => crate::artwork::follow::links(cx.stage),
        };
        // (Not what is noted of the files: that is another after each save.)
        let key = |l: &Linked| (l.link.clone(), l.file.original.clone(), l.begun);
        let linked = asked.links.iter().map(key).eq(links.iter().map(key));
        let news = asked.on != on
            || !linked
            || asked.project != project
            || asked.revision.is_none_or(changed);
        asked.revision = Some(revision);
        asked.links = links.clone();
        if !news {
            return links;
        }
        asked.items = cx.stage.prims_of(&PrimType::ASSET);
        (asked.on, asked.project) = (on, project.clone());
        let items = asked.items.iter().filter(|i| on && is_vector(cx.stage, i));
        let sources: Vec<Source> = items.filter_map(|i| Source::of(cx.stage, i)).collect();
        let wanted = links.iter().filter(|l| on && l.begun);
        let wanted: Vec<Linked> = wanted.cloned().collect();
        if sources.is_empty() && wanted.is_empty() && self.thread.get().is_none() {
            return links;
        }
        let start = || {
            let thread = Thread::start();
            (thread.map_err(|e| tracing::warn!("footage is not followed: {e}"))).ok()
        };
        if let Some(thread) = self.thread.get_or_init(start) {
            thread.follow(Follow {
                project,
                sources,
                links: wanted,
                defaults: ImportDefaults::of(&crate::prefs::current(cx.resources)),
                ctx: ctx.clone(),
            });
        }
        links
    }
}

fn is_vector(stage: &Stage, item: &PrimPath) -> bool {
    let prim = stage.prim(item);
    let kind = prim.as_ref().and_then(|p| p.value("kind"));
    kind.and_then(bae_model::Value::as_str) == Some("vector")
}

/// Whether both are the file as it was at one time.
fn same(a: &AssetFile, b: &AssetFile) -> bool {
    a.size == b.size && a.mtime_ms == b.mtime_ms
}

/// A file something happened to.
struct Waiting {
    /// When to look at it.
    at: Instant,
    stamp: Option<Stamp>,
    tries: u32,
}

fn run(mut watch: Watch, asked: &mpsc::Receiver<Follow>, complete: &mpsc::Sender<News>) {
    let mut follow: Option<Follow> = None;
    // By where they are, with the sources that show each, and the links.
    let mut files = HashMap::<PathBuf, [Vec<usize>; 2]>::new();
    // As they were read last, or when they were first asked for.
    let mut known = HashMap::<PathBuf, Option<Stamp>>::new();
    let mut waiting = HashMap::<PathBuf, Waiting>::new();
    // The links whose file was compared with what the project notes of it.
    let mut compared = HashSet::<PrimPath>::new();
    loop {
        let next = waiting.values().map(|w| w.at).min();
        let heard = watch.wait(next.map(|at| at.saturating_duration_since(Instant::now())));
        for file in heard {
            let now = stamp(&file);
            // (Something else in its folder.)
            if known.get(&file) == Some(&now) {
                waiting.remove(&file);
                continue;
            }
            let at = Instant::now() + QUIET;
            let (stamp, tries) = (now, 0);
            waiting.insert(file, Waiting { at, stamp, tries });
        }
        let mut others = false;
        loop {
            match asked.try_recv() {
                Ok(f) => (follow, others) = (Some(f), true),
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        let Some(follow) = &follow else { continue };
        let mut news = News::default();
        if others {
            files.clear();
            let assets = asset_files(follow.project.as_deref());
            let sources = follow.sources.iter().map(|s| (0, &s.file)).enumerate();
            let links = follow.links.iter().map(|l| (1, &l.file)).enumerate();
            for (i, (kind, file)) in sources.chain(links) {
                // One that is missing is waited for where it was.
                let path = located(&assets, file);
                let path = path.unwrap_or_else(|| PathBuf::from(&file.original));
                files.entry(path).or_default()[kind].push(i);
            }
            known.retain(|f, _| files.contains_key(f));
            for file in files
                .keys()
                .filter(|f| !known.contains_key(*f))
                .collect::<Vec<_>>()
            {
                known.insert(file.clone(), stamp(file));
            }
            for (file, [_, of]) in &files {
                let of = of.iter().map(|i| &follow.links[*i]);
                let mut new = of.filter(|l| !compared.contains(&l.link)).peekable();
                let current = new
                    .peek()
                    .and_then(|_| AssetFile::from_path(file, None, false).ok());
                if current.is_some_and(|now| new.any(|l| !same(&l.file, &now))) {
                    news.newer.push(file.clone());
                }
            }
            compared = follow.links.iter().map(|l| l.link.clone()).collect();
            waiting.retain(|f, _| files.contains_key(f));
            watch.set(files.keys().cloned());
        }
        let now = Instant::now();
        let due: Vec<PathBuf> = waiting
            .iter()
            .filter(|(_, w)| w.at <= now)
            .map(|(f, _)| f.clone())
            .collect();
        for file in due {
            let Some(mut waited) = waiting.remove(&file) else {
                continue;
            };
            let now = stamp(&file);
            if now.is_none() {
                // It is heard of again when it is back.
                continue;
            }
            if now != waited.stamp {
                (waited.at, waited.stamp) = (Instant::now() + QUIET, now);
                waiting.insert(file, waited);
                continue;
            }
            let [of, links] = &files[&file];
            let started = Instant::now();
            match read(&file, &follow.defaults, !of.is_empty()) {
                Some((current, probed)) if stamp(&file) == now => {
                    let name = file.file_name().unwrap_or_default();
                    let took = started.elapsed().as_secs_f64() * 1e3;
                    tracing::info!("{}: saved, read in {took:.1} ms", name.display());
                    news.links.extend(links.iter().map(|i| SavedFile {
                        link: follow.links[*i].link.clone(),
                        path: file.clone(),
                        current: current.clone(),
                    }));
                    known.insert(file, now);
                    let items = of.iter().map(|i| &follow.sources[*i]);
                    news.updates.extend(probed.map(|file| Update {
                        items: items.map(|s| (s.item.clone(), s.file.clone())).collect(),
                        current,
                        file,
                    }));
                }
                _ if waited.tries < TRIES => {
                    waited.at = Instant::now() + AGAIN * 2u32.pow(waited.tries);
                    waited.stamp = stamp(&file);
                    waited.tries += 1;
                    waiting.insert(file, waited);
                }
                // It stays as it was until it is saved again.
                _ => tracing::warn!("{}: saved, but it cannot be read", file.display()),
            }
        }
        if !(news.updates.is_empty() && news.links.is_empty() && news.newer.is_empty()) {
            if complete.send(news).is_err() {
                return;
            }
            follow.ctx.request_repaint();
        }
    }
}

/// `footage`: it is that, too, or only layers follow it.
fn read(
    file: &Path,
    defaults: &ImportDefaults,
    footage: bool,
) -> Option<(AssetFile, Option<bae_motion::ImportFile>)> {
    if !is_whole(file) {
        return None;
    }
    let current = AssetFile::from_path(file, None, false).ok()?;
    if !footage {
        return Some((current, None));
    }
    let mut probed = Probed::default();
    let mode = bae_media::SequenceMode::Single;
    super::probe_file(file, None, mode, defaults, &mut HashSet::new(), &mut probed);
    Some((current, Some(probed.files.pop()?)))
}

#[cfg(all(test, any(target_os = "macos", windows)))]
mod tests {
    use super::super::auto_reload::{FocusReload, on_focus};
    use super::*;
    use bae_app::Resources;
    use bae_model::{AuthorId, BY_ITSELF, CommandRegistry, Value};
    use serde_json::{Value as Json, json};

    /// A drawing of this size, as a PDF.
    fn pdf([w, h]: [u32; 2]) -> Vec<u8> {
        format!(
            "%PDF-1.4\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n\
             2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj\n\
             3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 {w} {h}]/Contents 4 0 R>> endobj\n\
             4 0 obj <</Length 14>> stream\n0 0 10 10 re f\nendstream endobj\n\
             trailer <</Root 1 0 R>>\n%%EOF"
        )
        .into_bytes()
    }

    /// A project whose footage is a drawing of 100 × 50, in a window behind another.
    struct Behind {
        file: PathBuf,
        reg: CommandRegistry,
        author: AuthorId,
        stage: Stage,
        resources: Resources,
        item: PrimPath,
        ctx: egui::Context,
        dir: tempfile::TempDir,
    }

    impl Behind {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("art.ai");
            std::fs::write(&file, pdf([100, 50])).unwrap();
            let mut reg = CommandRegistry::with_builtins();
            bae_motion::register_commands(&mut reg);
            let author = AuthorId::new("user:test").unwrap();
            let mut stage = Stage::new();
            let mut probed = Probed::default();
            let mode = bae_media::SequenceMode::Single;
            let (defaults, mut seen) = (ImportDefaults::default(), HashSet::new());
            super::super::probe_file(&file, None, mode, &defaults, &mut seen, &mut probed);
            let files = json!({ "files": probed.files });
            let done = reg.execute(&mut stage, &author, "item.import", files);
            let item = done.unwrap().output["items"][0]
                .as_str()
                .unwrap()
                .to_owned();
            let mut resources = Resources::new();
            resources.insert(Arc::new(FocusReload::default()));
            Self {
                file,
                reg,
                author,
                stage,
                resources,
                item: PrimPath::new(&item).unwrap(),
                ctx: egui::Context::default(),
                dir,
            }
        }

        /// What BAE does in its frames until it did something, or for `limit`.
        fn frames(&mut self, limit: Duration) -> Vec<(String, Json)> {
            let id = bae_ui::PanelId::new("test");
            let (end, mut done) = (Instant::now() + limit, Vec::new());
            while done.is_empty() && Instant::now() < end {
                let mut requests = bae_ui::PanelRequests::default();
                let (stage, author) = (&self.stage, &self.author);
                let mut cx =
                    PanelContext::new(&id, "test", stage, author, &self.resources, &mut requests);
                on_focus(&self.ctx, &mut cx);
                for i in requests.invocations {
                    done.push((i.id.clone(), i.params.clone()));
                    let done = (self.reg).execute(&mut self.stage, &self.author, &i.id, i.params);
                    done.unwrap();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            done
        }

        /// As Illustrator saves: beside the file, then in its place.
        fn save(&self, bytes: &[u8]) {
            let beside = self.dir.path().join("Acr1.tmp");
            std::fs::write(&beside, bytes).unwrap();
            std::fs::rename(&beside, &self.file).unwrap();
        }

        fn size(&self) -> [Option<Value>; 2] {
            let item = self.stage.prim(&self.item).unwrap();
            ["width", "height"].map(|a| item.value(a).cloned())
        }
    }

    const NOTHING: Duration = Duration::from_millis(400);
    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn a_saved_drawing_is_read_again_behind_the_window() {
        let mut p = Behind::new();
        let steps = p.stage.undo_label(&p.author).map(str::to_owned);
        assert_eq!(p.frames(NOTHING), []);
        // Three saves in a row are one, and a file beside it is none.
        for size in [[1, 1], [2, 2], [200, 80]] {
            p.save(&pdf(size));
            std::fs::write(p.dir.path().join("other.ai"), "?").unwrap();
        }
        let done = p.frames(SOON);
        let ids: Vec<_> = done.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["item.reload_files"]);
        assert_eq!(done[0].1[BY_ITSELF], true);
        assert_eq!(p.size(), [200, 80].map(|v| Some(Value::Int(v))));
        assert_eq!(p.frames(NOTHING), []);
        // It is no step of the user's.
        assert_eq!(p.stage.undo_label(&p.author).map(str::to_owned), steps);
        // The artwork that was read is there to be drawn.
        let now = stamp(&p.file);
        let drawn = bae_interop_ai::footage::scene(&p.file, now).unwrap();
        assert_eq!(drawn.items.len(), 1);
        // And again, written into the file this time.
        std::fs::write(&p.file, pdf([30, 40])).unwrap();
        assert_eq!(p.frames(SOON).len(), 1);
        assert_eq!(p.size(), [30, 40].map(|v| Some(Value::Int(v))));
    }

    #[test]
    fn half_a_drawing_changes_nothing() {
        let mut p = Behind::new();
        assert_eq!(p.frames(NOTHING), []);
        let whole = pdf([200, 80]);
        std::fs::write(&p.file, &whole[..whole.len() - 6]).unwrap();
        assert_eq!(p.frames(NOTHING), []);
        std::fs::remove_file(&p.file).unwrap();
        assert_eq!(p.frames(NOTHING), []);
        p.save(&whole);
        assert_eq!(p.frames(SOON).len(), 1);
        assert_eq!(p.size(), [200, 80].map(|v| Some(Value::Int(v))));
    }

    /// A preview draws the file as it was looked at last, also when nobody had
    /// the item read again (another computer on the same project did).
    #[test]
    fn another_file_is_another_picture() {
        use bae_render::{AnimEvaluator, CompEvaluator, LayerContent};
        let mut p = Behind::new();
        let comp = json!({"width": 640, "height": 360, "fps": 25});
        let run = |p: &mut Behind, id, params| {
            let done = p.reg.execute(&mut p.stage, &p.author, id, params);
            PrimPath::new(done.unwrap().output["path"].as_str().unwrap()).unwrap()
        };
        let comp = run(&mut p, "comp.create", comp);
        let layer = json!({"comp": comp, "kind": "footage", "source": p.item});
        run(&mut p, "layer.create", layer);
        let mut preview = AnimEvaluator::new(None);
        let mut hash = || {
            let files = Arc::new(HashMap::from([(p.item.clone(), p.file.clone())]));
            let stamps = HashMap::from([(p.file.clone(), stamp(&p.file).unwrap())]);
            preview.set_preview_files(files, Arc::new(stamps));
            let drawn = preview
                .evaluate(&p.stage, &comp, bae_model::Time::ZERO)
                .unwrap();
            match &drawn.layers[0].content {
                LayerContent::Custom(c) => c.hash,
                other => panic!("{other:?}"),
            }
        };
        let before = hash();
        assert_eq!(hash(), before);
        std::fs::write(&p.file, pdf([1000, 50])).unwrap();
        assert_ne!(hash(), before);
    }

    /// Preferences ▸ Import ▸ Auto-Reload ▸ Off.
    #[test]
    fn no_file_is_followed_where_nobody_wants_it() {
        let mut p = Behind::new();
        let mut prefs = bae_prefs::Preferences::default();
        prefs.set("import.auto_reload_mode", "off");
        p.resources
            .insert(Arc::new(bae_prefs::PrefsStore::new(prefs)));
        assert_eq!(p.frames(NOTHING), []);
        p.save(&pdf([200, 80]));
        assert_eq!(p.frames(NOTHING), []);
    }
}
