//! Edit ▸ Paste of vector artwork another program copied (Illustrator's Edit ▸ Copy):
//! its objects as editable layers in the comp.
//!
//! It is read and turned into layers on a thread of its own: Illustrator makes what it copied
//! only when asked for it, and takes half a second for that when it is busy.

mod ahead;
pub(crate) mod follow;
mod out;
mod pictures;
mod placement;

use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bae_interop_ai::{Copied, Placing, Unlike, read_clipboard, read_native};
use bae_model::{PrimPath, Stage};
use bae_text::{FontMatch, FontSystem};
use bae_ui::action::ids::NOTICE;
use bae_ui::{Actions, Invocation, PanelContext};
use parking_lot::{Condvar, Mutex};
use serde_json::json;

pub use follow::connect;
pub(crate) use out::{Format, copied, export, exported};
pub use pictures::{Draw, Drawn};
pub use placement::{COMPS, NOTHING_CHANGED, Paster, Placement, Run, Target};

use crate::session::{Pending, Session, SharedSession};
use ahead::Ahead;
use pictures::Packed;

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
    /// Illustrator emptied it to copy, and another program kept it from more.
    fn interrupted(&self) -> bool {
        false
    }
    /// Whether what is there is Illustrator's, which makes its data when they are asked for, and
    /// may be read before the user pastes it: then BAE fetches it early.
    fn makes_what_is_asked_for(&self) -> bool {
        false
    }
    /// Whether a window of BAE is in front, as the system has it.
    fn is_in_front(&self) -> bool {
        true
    }
    /// Puts artwork there, Illustrator's own data and a PDF, if its number still is `at`: nobody
    /// copied anything since. Its new number.
    fn offer(&self, _data: [Vec<u8>; 2], _at: Option<u64>) -> Option<u64> {
        None
    }
    /// [`Self::native`] and the number of the copy they are of, for a paste that may come. Does not
    /// wait where another program has the clipboard open.
    fn native_ahead(&self) -> Option<(u64, Vec<u8>)> {
        None
    }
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
    fn interrupted(&self) -> bool {
        bae_platform::clipboard::interrupted()
    }
    fn makes_what_is_asked_for(&self) -> bool {
        bae_platform::clipboard::copied_in_illustrator()
    }
    fn is_in_front(&self) -> bool {
        bae_platform::clipboard::is_in_front()
    }
    fn offer(&self, [native, pdf]: [Vec<u8>; 2], at: Option<u64>) -> Option<u64> {
        bae_platform::clipboard::put_artwork(native, pdf, at)
    }
    fn native_ahead(&self) -> Option<(u64, Vec<u8>)> {
        bae_platform::clipboard::illustrator_ahead()
    }
}

/// Which copy is the last one. BAE's own are kept in BAE; what Illustrator can have of them is on
/// the system clipboard, too.
#[derive(Default)]
pub struct Clipboard {
    /// Only in the app's window: `None` without one (exports, scripts, tests).
    pub source: Option<Arc<dyn Source>>,
    /// What is fetched of it before it is pasted, and the last Copy in BAE.
    ahead: Arc<Ahead>,
    /// The paste whose layers are not on the screen yet.
    unseen: Option<Arc<Job>>,
    /// The one whose layers are, but maybe not yet in the picture of the comp: the images of a
    /// frame can take longer than the frame.
    incomplete: Option<Arc<Job>>,
    /// The frame that is being made has the whole picture of the comp.
    whole: bool,
    /// A frame was shown since a paste was last worked on.
    drawn: bool,
    /// While one is under way: when the last frame was shown (or it began), and the longest
    /// time from one to the next.
    frames: Option<(Instant, Duration)>,
}

impl fmt::Debug for Clipboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Clipboard({:?})", self.ahead.own())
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

    /// Another project is open: Paste goes on reading what other programs copy. The last
    /// copy is one of BAE's only if there is still one (`copied_here`).
    pub(crate) fn for_another_project(self, copied_here: bool) -> Self {
        if !copied_here {
            self.ahead.forget_own();
        }
        Self {
            source: self.source,
            ahead: self.ahead,
            ..Self::default()
        }
    }

    /// Something was copied in BAE: Paste pastes that until another program copies.
    pub(crate) fn copied_here(&self) {
        if let Some(source) = &self.source {
            self.ahead.copied_here(&**source);
        }
    }

    /// A window of the app came to the front, or left it.
    pub fn window(&self, front: bool) {
        if let Some(source) = &self.source {
            self.ahead.window(front, source);
        }
    }

    /// The number of the last copy in BAE.
    #[cfg(test)]
    pub(crate) fn turn_to_offer(&self) -> u64 {
        self.ahead.turn_to_offer()
    }

    /// Puts something on the system clipboard as made of the copy `turn`.
    #[cfg(test)]
    pub(crate) fn offer(&self, turn: u64) -> bool {
        let source = self.source.clone().expect("a clipboard");
        self.ahead.offer(turn, &*source, [vec![1], vec![2]])
    }

    /// Whether what Illustrator copied was read before it is pasted.
    #[cfg(test)]
    pub(crate) fn is_read(&self) -> bool {
        self.ahead.is_read()
    }

    /// The composition's viewer has the picture as the comp is now, nothing is still to come.
    pub(crate) fn picture_is_whole(&mut self) {
        self.whole = true;
    }

    /// A frame of the window was shown.
    pub(crate) fn seen(&mut self) {
        self.drawn = true;
        if let Some((last, longest)) = &mut self.frames {
            *longest = last.elapsed().max(*longest);
            *last = Instant::now();
        }
        if let Some(job) = self.unseen.take() {
            let longest = self.frames.take().map(|(_, longest)| longest);
            job.progress.lock().longest_frame = longest.map(|d| d.as_secs_f64() * 1e3);
            job.step("frame");
            let ms = job.started.elapsed().as_millis();
            let longest = longest.unwrap_or_default().as_millis();
            tracing::info!(
                "the pasted artwork is on the screen, {ms} ms after it was asked for; \
                 the longest frame took {longest} ms"
            );
            self.incomplete = Some(job);
        }
        if std::mem::take(&mut self.whole)
            && let Some(job) = self.incomplete.take()
        {
            let ms = job.started.elapsed().as_millis();
            tracing::info!("all of it is in the picture, {ms} ms after it was asked for");
        }
    }

    /// Whether a frame was shown since this was last asked: once for each turn of a paste.
    pub fn frame_since_turn(&mut self) -> bool {
        std::mem::take(&mut self.drawn)
    }

    /// Whether Paste pastes another program's artwork.
    pub(crate) fn is_last(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|s| self.ahead.is_last(&**s))
    }

    /// Whether the last copy was one of Illustrator's that did not get through.
    fn is_lost(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|s| s.glance().0 != self.ahead.own() && s.interrupted())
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
    /// The PNGs of its images that were made before it was asked for.
    packed: Mutex<Packed>,
    /// The pictures it wrote; deleted if it comes to nothing.
    written: Mutex<Vec<PathBuf>>,
    /// Files only its own pictures were made of; deleted in any case.
    scraps: Mutex<Vec<PathBuf>>,
    /// What the layers follow their file by, the document's name and artboards.
    link: Mutex<Option<(PrimPath, String, Vec<String>)>>,
    /// Its layers are pictures of what was copied ([`Job::draw`]).
    drawn: AtomicBool,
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
    /// Fonts of its texts that this computer does not have: others are drawn in their place.
    pub missing_fonts: Vec<String>,
    /// What of it is not here as it is in Illustrator.
    pub unlike: BTreeSet<Unlike>,
    /// The longest time from one frame of the window to the next while the layers were made, up
    /// to the frame that shows them, in milliseconds.
    pub longest_frame: Option<f64>,
}

impl Progress {
    pub fn done(&self) -> bool {
        self.layers.is_some() || self.failed.is_some()
    }
}

/// Why nothing was pasted after [`Job::cancel`].
pub const CANCELLED: &str = "cancelled";

/// `copied` with the variable fonts of its texts named by their places on their axes.
fn on_axes(mut copied: Copied) -> Copied {
    copied.place_on_axes(&mut |font, values| {
        bae_text::ask_fonts(|fonts| fonts.name_on_axes(font, values))
    });
    copied
}

impl Job {
    pub fn new(placing: Placing) -> Arc<Self> {
        Arc::new(Job {
            placing,
            cancelled: AtomicBool::new(false),
            progress: Mutex::default(),
            changed: Condvar::new(),
            started: Instant::now(),
            packed: Mutex::default(),
            written: Mutex::default(),
            scraps: Mutex::default(),
            link: Mutex::default(),
            drawn: AtomicBool::new(false),
        })
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().clone()
    }

    fn is_drawn(&self) -> bool {
        self.drawn.load(Ordering::Relaxed)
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

    /// Notes what of the artwork is not here as it is in Illustrator.
    fn differs(&self, unlike: &[Unlike]) {
        self.progress.lock().unlike.extend(unlike.iter().cloned());
    }

    /// The step `name` has ended.
    pub fn step(&self, name: &'static str) {
        let mut progress = self.progress.lock();
        let before: f64 = progress.steps.iter().map(|(_, ms)| ms).sum();
        let now = self.started.elapsed().as_secs_f64() * 1e3;
        progress.steps.push((name, now - before));
    }

    pub fn finish(&self, result: Result<usize, String>) {
        for file in self.scraps.lock().drain(..) {
            let _ = std::fs::remove_file(file);
        }
        *self.packed.lock() = Packed::default();
        let mut progress = self.progress.lock();
        match result {
            Ok(count) => progress.layers = Some(count),
            Err(why) => {
                progress.failed = Some(why);
                for file in self.written.lock().drain(..) {
                    let _ = std::fs::remove_file(file);
                }
            }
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
        self.read_after(source, None)
    }

    /// `ahead`: what was fetched for this paste before it was asked for, and is told what was read.
    fn read_after(&self, source: &dyn Source, ahead: Option<&Ahead>) -> Result<Copied, String> {
        let (native, read) = match ahead.and_then(|a| a.take(source)) {
            Some((data, read)) => (Some(data), read),
            None => (source.native(), None),
        };
        let read = read.map(|read| {
            *self.packed.lock() = read.packed;
            read.copied
        });
        // (Not before: while a program puts one kind after the other there, it still rises.)
        let of = source.sequence();
        if let Some(ahead) = ahead {
            ahead.was_read(of);
        }
        self.step("fetch");
        let alone = read.or_else(|| native.as_deref().map(read_native));
        self.step("read");
        match alone {
            Some(Ok(copied)) => return Ok(on_axes(copied)),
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

    /// Has `copied` pasted to `target` by `paste`, which runs it on the document's thread.
    pub fn place(
        self: &Arc<Self>,
        copied: Result<Copied, String>,
        target: Target,
        paste: impl FnOnce(Placement),
    ) {
        let fonts = copied.as_ref().map(Copied::fonts).unwrap_or_default();
        match copied.and_then(|c| Placement::new(self, &c, target)) {
            Ok(placement) => {
                let mut missing: Vec<String> = fonts.into_iter().collect();
                if !missing.is_empty() {
                    let still = |missing: &mut Vec<String>, step| {
                        let system = bae_text::system_fonts();
                        let mut system = system.lock();
                        self.step(step);
                        let system = system.get_or_insert_with(FontSystem::new);
                        missing.retain(|f| system.resolve(f) == FontMatch::Missing);
                        self.step("fonts");
                    };
                    still(&mut missing, "wait for fonts");
                    // (Right after BAE was opened. This is not the window's thread.)
                    if !missing.is_empty() && !bae_text::fonts_are_known() {
                        bae_text::wait_for_fonts();
                        still(&mut missing, "wait for all fonts");
                    }
                }
                self.progress.lock().missing_fonts = missing;
                paste(placement);
            }
            Err(why) => self.finish(Err(why)),
        }
    }

    /// The layers are in `target`: `count` of them, selected from the next frame on.
    fn placed(self: &Arc<Self>, session: &SharedSession, target: &Target, count: usize) {
        {
            let mut s = session.lock();
            s.expect(Pending::NewLayers {
                comp: target.comp.clone(),
                before: target.before.clone(),
            });
            s.artwork.unseen = Some(self.clone());
        }
        self.finish(Ok(count));
    }
}

/// A paste that takes longer is not waited for to say how it went.
const LONGEST: Duration = Duration::from_secs(600);

/// Of a thread that reads artwork: groups can be nested deeply.
pub const STACK: usize = 16 << 20;

pub(crate) const NO_COMP: &str = "Open a composition to paste the copied artwork into.";
pub(crate) const NOTHING: &str = "There is nothing on the clipboard that can be pasted here.";
pub(crate) const NOT_PASTED: &str = "The artwork was not pasted: {why}";

/// Says in the window, and in the log, why Paste did nothing.
fn say(cx: &PanelContext<'_>, why: &'static str) {
    crate::why::say(cx, crate::actions::ids::PASTE, why);
}

/// Edit ▸ Paste, where neither BAE nor another program has something for it.
pub(crate) fn paste_nothing(cx: &PanelContext<'_>) {
    say(cx, NOTHING);
}

/// Edit ▸ Paste. False: another program's artwork is not what was copied last. Whatever else
/// keeps it from the comp is said.
pub(crate) fn paste(cx: &PanelContext<'_>, session: &SharedSession) -> bool {
    if session.lock().artwork.is_lost() {
        let text = "Another program interrupted Illustrator's copy. Copy once more in Illustrator.";
        say(cx, text);
        return true;
    }
    let (source, ahead) = {
        let s = session.lock();
        let source = s.artwork.source.clone();
        let source = source.filter(|_| s.artwork.is_last());
        (source, s.artwork.ahead.clone())
    };
    let Some(source) = source else {
        let s = session.lock();
        let (now, artwork) = s
            .artwork
            .source
            .as_ref()
            .map_or((None, false), |s| s.glance());
        let own = s.artwork.ahead.own();
        tracing::info!(
            "Paste: artwork on the clipboard: {artwork}, its number {now:?}, at BAE's copy {own:?}"
        );
        return false;
    };
    let Some(target) = Target::of(cx.stage, session) else {
        say(cx, NO_COMP);
        return true;
    };
    let job = Job::new(Placing::default());
    let resources = cx.resources;
    let project = resources.get::<bae_ui::files::ProjectFile>();
    let project = project.and_then(|p| p.get());
    let target = target.beside(project.as_deref());
    // (Without a window there is nobody to press it.)
    let window = resources.get::<Paster>().zip(resources.get::<Actions>());
    let Some((paster, actions)) = window.map(|(p, a)| (p.clone(), a.clone())) else {
        return false;
    };
    let desktop = resources.get::<crate::script_services::Desktop>().cloned();
    let work = move || {
        let draw = |stage: &Stage, comp: &PrimPath| {
            let desktop = desktop.as_ref().ok_or("nothing to draw with")?;
            desktop.draw(stage, comp)
        };
        let copied = job.read_after(&*source, Some(&ahead));
        let read = copied.is_ok();
        let copied = copied.map(|c| job.with_patterns(c, &target, &draw));
        job.place(copied, target, |p| paster.paste(p));
        // (The layers are made on the document's thread, and may be refused there.)
        let progress = job.wait(LONGEST);
        if progress.failed.is_none() {
            connect(&job, None, project.as_deref(), &|i| actions.send(i));
        }
        // (With other differences to Illustrator the window says the fonts, too, once the layers
        // are there.)
        if progress.failed.is_none() && !progress.unlike.is_empty() {
            return;
        }
        let text = match (&progress.failed, progress.missing_fonts.as_slice()) {
            (Some(_), _) if !read => {
                bae_ui::tr("What was copied could not be read as artwork").to_owned()
            }
            (Some(why), _) => bae_ui::tr(NOT_PASTED).replace("{why}", bae_ui::tr(why)),
            (None, []) => return,
            (None, missing) => {
                bae_ui::tr("Fonts not installed: {fonts}. Others are shown in their place.")
                    .replace("{fonts}", &missing.join(", "))
            }
        };
        actions.send(Invocation::with_params(NOTICE, json!({ "text": text })));
    };
    let thread = std::thread::Builder::new()
        .name("paste artwork".into())
        .stack_size(STACK);
    thread.spawn(work).is_ok()
}

impl Session {
    /// Paste reads what other programs copy, too.
    pub fn use_system_clipboard(&mut self) {
        self.artwork = Clipboard::system();
    }
}
