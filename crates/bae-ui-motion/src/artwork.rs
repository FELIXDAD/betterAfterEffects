//! Edit ▸ Paste of vector artwork another program copied (Illustrator's Edit ▸ Copy):
//! its objects as editable layers in the comp.
//!
//! It is read and turned into layers on a thread of its own: Illustrator makes what it copied
//! only when asked for it, and takes half a second for that when it is busy.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bae_interop_ai::{Copied, Placing, artwork_layers, read_clipboard, read_native};
use bae_model::{PrimPath, Stage, UNDO_GROUP, UndoGroup};
use bae_motion::query;
use bae_ui::action::ids::NOTICE;
use bae_ui::{Actions, Invocation, PanelContext};
use parking_lot::{Condvar, Mutex};
use serde_json::json;

use crate::common;
use crate::session::{Pending, Session, SharedSession};

/// The system clipboard, as far as artwork goes. The program that copied makes each kind when
/// it is asked for.
pub trait Source: Send + Sync {
    /// Changes whenever any program copies something.
    fn sequence(&self) -> Option<u64>;
    /// That, and whether there is artwork; never waits for another program.
    fn glance(&self) -> (Option<u64>, bool);
    /// Illustrator's own data.
    fn native(&self) -> Option<Vec<u8>>;
    fn pdf(&self) -> Option<Vec<u8>>;
    /// The text in the artwork.
    fn text(&self) -> Option<String>;
}

/// The one of this computer.
pub struct System;

impl Source for System {
    fn sequence(&self) -> Option<u64> {
        bae_platform::clipboard::sequence()
    }
    fn glance(&self) -> (Option<u64>, bool) {
        bae_platform::clipboard::glance()
    }
    fn native(&self) -> Option<Vec<u8>> {
        bae_platform::clipboard::illustrator()
    }
    fn pdf(&self) -> Option<Vec<u8>> {
        bae_platform::clipboard::pdf()
    }
    fn text(&self) -> Option<String> {
        // (Not through `arboard`: this is another thread than the interface's.)
        let text = bae_platform::clipboard::text()?;
        Some(text.replace("\r\n", "\n").replace('\r', "\n"))
    }
}

/// Which copy is the last one: BAE's own are not on the system clipboard.
#[derive(Default)]
pub struct Clipboard {
    /// Only in the app's window: `None` without one (exports, scripts, tests).
    pub source: Option<Arc<dyn Source>>,
    /// The system clipboard's number at the last Copy in BAE.
    own: Option<u64>,
    /// The paste whose layers the session waits for.
    placing: Option<Arc<Job>>,
    /// The paste whose layers are not on the screen yet.
    unseen: Option<Arc<Job>>,
}

impl fmt::Debug for Clipboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Clipboard({:?})", self.own)
    }
}

impl Clipboard {
    /// Reads the system clipboard.
    pub fn system() -> Self {
        Self {
            source: Some(Arc::new(System)),
            ..Self::default()
        }
    }

    /// Something was copied in BAE: Paste pastes that until another program copies.
    pub(crate) fn copied_here(&mut self) {
        self.own = self.source.as_ref().and_then(|s| s.sequence());
    }

    /// The layers a paste was to add are there: `count` of them, none if they never came.
    pub(crate) fn placed(&mut self, count: usize) {
        self.finished(match count {
            0 => Err("the layers were not made".into()),
            _ => Ok(count),
        });
    }

    /// The paste under way is done, or is not going to be.
    pub fn finished(&mut self, result: Result<usize, String>) {
        let Some(job) = self.placing.take() else {
            return;
        };
        job.step("paste");
        self.unseen = result.is_ok().then(|| job.clone());
        job.finish(result);
    }

    /// A frame of the window was shown.
    pub(crate) fn seen(&mut self) {
        if let Some(job) = self.unseen.take() {
            job.step("frame");
            let ms = job.started.elapsed().as_millis();
            tracing::info!("the pasted artwork is on the screen, {ms} ms after it was asked for");
        }
    }

    /// Whether Paste pastes another program's artwork.
    pub(crate) fn is_last(&self) -> bool {
        self.source.as_ref().is_some_and(|s| {
            let (now, artwork) = s.glance();
            now.is_some() && now != self.own && artwork
        })
    }
}

/// Where a paste goes: the open comp, above the selected layer.
#[derive(Clone, Debug)]
pub struct Target {
    pub comp: PrimPath,
    size: [f64; 2],
    before: Vec<PrimPath>,
    above: Option<PrimPath>,
    /// Pasting is one undo step with what made the comp.
    pub undo_group: Option<UndoGroup>,
}

impl Target {
    pub fn of(stage: &Stage, session: &SharedSession) -> Option<Self> {
        let info = common::active_comp(stage, session)?;
        let before = query::comp_layers(stage, &info.path);
        let above = {
            let s = session.lock();
            (before.iter().find(|l| s.selected_layers.contains(l))).cloned()
        };
        Some(Target {
            size: [f64::from(info.width), f64::from(info.height)],
            comp: info.path,
            before,
            above,
            undo_group: None,
        })
    }

    /// How many layers were added since.
    pub fn added(&self, stage: &Stage) -> usize {
        let layers = query::comp_layers(stage, &self.comp);
        layers.len().saturating_sub(self.before.len())
    }
}

/// One paste, and what has become of it.
#[derive(Debug)]
pub struct Job {
    placing: Placing,
    cancelled: AtomicBool,
    progress: Mutex<Progress>,
    changed: Condvar,
    started: Instant,
}

/// What has become of a [`Job`].
#[derive(Clone, Debug, Default)]
pub struct Progress {
    /// Each step done, with the milliseconds it took.
    pub steps: Vec<(&'static str, f64)>,
    /// The layers, once they are in the comp.
    pub layers: Option<usize>,
    /// Why there are none.
    pub failed: Option<String>,
}

impl Progress {
    pub fn done(&self) -> bool {
        self.layers.is_some() || self.failed.is_some()
    }
}

/// Why nothing was pasted after [`Job::cancel`].
pub const CANCELLED: &str = "cancelled";

impl Job {
    pub fn new(placing: Placing) -> Arc<Self> {
        Arc::new(Job {
            placing,
            cancelled: AtomicBool::new(false),
            progress: Mutex::default(),
            changed: Condvar::new(),
            started: Instant::now(),
        })
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().clone()
    }

    /// Waits until the layers are in the comp, or are not going to be.
    pub fn wait(&self, longest: Duration) -> Progress {
        let end = Instant::now() + longest;
        let mut progress = self.progress.lock();
        while !progress.done() && !self.changed.wait_until(&mut progress, end).timed_out() {}
        progress.clone()
    }

    /// Nothing is pasted, if it is not too late.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// The step `name` has ended.
    pub fn step(&self, name: &'static str) {
        let mut progress = self.progress.lock();
        let before: f64 = progress.steps.iter().map(|(_, ms)| ms).sum();
        let now = self.started.elapsed().as_secs_f64() * 1e3;
        progress.steps.push((name, now - before));
    }

    pub fn finish(&self, result: Result<usize, String>) {
        let mut progress = self.progress.lock();
        match result {
            Ok(count) => progress.layers = Some(count),
            Err(why) => progress.failed = Some(why),
        }
        self.changed.notify_all();
        let steps: Vec<_> = (progress.steps.iter())
            .map(|(name, ms)| format!("{name} {ms:.0}"))
            .collect();
        let steps = steps.join(", ");
        match &progress.failed {
            None => tracing::info!("pasted artwork; ms: {steps}"),
            Some(why) => tracing::warn!("artwork not pasted: {why}; ms: {steps}"),
        }
    }

    /// Reads what was copied, on any thread.
    pub fn read(&self, source: &dyn Source) -> Result<Copied, String> {
        let native = source.native();
        // (Not before: while a program puts one kind after the other there, it still rises.)
        let of = source.sequence();
        self.step("fetch");
        let alone = native.as_deref().map(read_native);
        self.step("read");
        match alone {
            Some(Ok(copied)) => return Ok(copied),
            Some(Err(why)) => tracing::info!("pasting artwork: the PDF is needed for {why}"),
            None => {}
        }
        let pdf = source.pdf().ok_or("there is no artwork to paste")?;
        let text = source.text();
        if source.sequence() != of {
            return Err("something else was copied meanwhile".into());
        }
        self.step("fetch PDF");
        let copied = read_clipboard(&pdf, native.as_deref(), text.as_deref());
        self.step("read PDF");
        copied.map_err(|e| e.to_string())
    }

    /// What pastes `copied` to `target`; on any thread.
    fn command(&self, copied: &Copied, target: &Target) -> Result<Invocation, String> {
        let artwork = artwork_layers(copied, target.size, &self.placing);
        let artwork = artwork.map_err(|e| e.to_string())?;
        for warning in &artwork.warnings {
            tracing::info!(%warning, "pasting artwork");
        }
        if artwork.layers.is_empty() {
            return Err("there is nothing to see in it".into());
        }
        let folder = query::layers_folder(&target.comp);
        let layers: Vec<_> = (artwork.layers.into_iter())
            .filter_map(|tree| {
                Some(bae_motion::CopiedLayer {
                    path: folder.child(&tree.name).ok()?,
                    tree,
                    parent: None,
                })
            })
            .collect();
        let mut params = json!({"comp": target.comp, "layers": layers, "above": target.above});
        if let Some(group) = target.undo_group {
            params[UNDO_GROUP] = json!(group);
        }
        self.step("layers");
        Ok(Invocation::with_params("layer.paste", params))
    }

    /// Has `copied` pasted to `target` by `paste`, which is given the command.
    pub fn place(
        self: &Arc<Self>,
        copied: Result<Copied, String>,
        target: &Target,
        paste: impl FnOnce(Invocation),
    ) {
        let made = copied.and_then(|c| self.command(&c, target));
        let made = made.and_then(|paste| {
            let paste = Some(paste).filter(|_| !self.cancelled());
            paste.ok_or(CANCELLED.into())
        });
        match made {
            Ok(command) => paste(command),
            Err(why) => self.finish(Err(why)),
        }
    }

    /// The new layers are selected when they are there, and the job is done.
    pub fn expect(self: &Arc<Self>, session: &SharedSession, target: &Target) {
        let mut s = session.lock();
        s.expect(Pending::NewLayers {
            comp: target.comp.clone(),
            before: target.before.clone(),
        });
        s.artwork.placing = Some(self.clone());
    }
}

/// Of a thread that reads artwork: groups can be nested deeply.
pub const STACK: usize = 16 << 20;

/// Edit ▸ Paste. False: another program's artwork is not what was copied last, or there is
/// nothing in it.
pub(crate) fn paste(cx: &mut PanelContext<'_>, session: &SharedSession) -> bool {
    let source = {
        let s = session.lock();
        let source = s.artwork.source.clone();
        source.filter(|_| s.artwork.is_last())
    };
    let Some(source) = source else {
        return false;
    };
    let Some(target) = Target::of(cx.stage, session) else {
        return false;
    };
    let job = Job::new(Placing::default());
    if let Some(actions) = cx.resources.get::<Actions>().cloned() {
        let session = session.clone();
        let work = move || {
            job.place(job.read(&*source), &target, |paste| {
                job.expect(&session, &target);
                actions.send(paste);
            });
            if job.progress().failed.is_some() {
                let text = bae_ui::i18n::tr("What was copied could not be read as artwork");
                actions.send(Invocation::with_params(NOTICE, json!({ "text": text })));
            }
        };
        let thread = std::thread::Builder::new()
            .name("paste artwork".into())
            .stack_size(STACK);
        return thread.spawn(work).is_ok();
    }
    // Without a window to come back to.
    match job.read(&*source).and_then(|c| job.command(&c, &target)) {
        Ok(paste) => {
            cx.invoke_with(&paste.id, paste.params);
            job.expect(session, &target);
            true
        }
        Err(error) => {
            tracing::warn!(%error, "the copied artwork could not be read");
            false
        }
    }
}

impl Session {
    /// Paste reads what other programs copy, too.
    pub fn use_system_clipboard(&mut self) {
        self.artwork = Clipboard::system();
    }
}
