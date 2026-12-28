//! What other programs copied, as far as it is artwork, and which copy is the last one.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_artwork::{Job, on_axes};
use bae_interop_ai::{Copied, read_clipboard, read_native};

use crate::ahead::Ahead;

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
    pub fn for_another_project(self, copied_here: bool) -> Self {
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
    pub fn copied_here(&self) {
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
    #[doc(hidden)]
    pub fn turn_to_offer(&self) -> u64 {
        self.ahead.turn_to_offer()
    }

    /// Puts something on the system clipboard as made of the copy `turn`.
    #[doc(hidden)]
    pub fn offer(&self, turn: u64) -> bool {
        let source = self.source.clone().expect("a clipboard");
        self.ahead.offer(turn, &*source, [vec![1], vec![2]])
    }

    /// Whether what Illustrator copied was read before it is pasted.
    #[doc(hidden)]
    pub fn is_read(&self) -> bool {
        self.ahead.is_read()
    }

    /// The composition's viewer has the picture as the comp is now, nothing is still to come.
    pub fn picture_is_whole(&mut self) {
        self.whole = true;
    }

    /// A frame of the window was shown.
    pub fn seen(&mut self) {
        self.drawn = true;
        if let Some((last, longest)) = &mut self.frames {
            *longest = last.elapsed().max(*longest);
            *last = Instant::now();
        }
        if let Some(job) = self.unseen.take() {
            job.seen(self.frames.take().map(|(_, longest)| longest));
            self.incomplete = Some(job);
        }
        if std::mem::take(&mut self.whole)
            && let Some(job) = self.incomplete.take()
        {
            let ms = job.age().as_millis();
            tracing::info!("all of it is in the picture, {ms} ms after it was asked for");
        }
    }

    /// Work on a paste begins.
    pub fn begins(&mut self, at: Instant) {
        self.frames = Some((at, Duration::ZERO));
    }

    /// The layers of `job` are there, and selected from the next frame on.
    pub fn placed(&mut self, job: &Arc<Job>) {
        self.unseen = Some(job.clone());
    }

    /// What a paste reads now, if another program's artwork is what was copied last.
    pub fn last(&self) -> Option<Copy> {
        let source = self.source.clone().filter(|_| self.is_last())?;
        Some(Copy {
            source,
            ahead: self.ahead.clone(),
        })
    }

    /// The text that another program copied last, if it copied no artwork.
    pub fn last_text(&self) -> Option<String> {
        let source = self.source.as_ref()?;
        let (now, artwork) = source.glance();
        (!artwork && now.is_some() && now != self.ahead.own())
            .then(|| source.text())
            .flatten()
    }

    /// To put on the system clipboard what was copied here just now.
    pub fn to_offer(&self) -> Option<Offer> {
        Some(Offer {
            source: self.source.clone()?,
            ahead: self.ahead.clone(),
            turn: self.ahead.turn_to_offer(),
        })
    }

    /// For the log: whether there is artwork, the clipboard's number and that of the last copy
    /// in this program.
    pub fn state(&self) -> (bool, Option<u64>, Option<u64>) {
        let (now, artwork) = self.source.as_ref().map_or((None, false), |s| s.glance());
        (artwork, now, self.ahead.own())
    }

    /// Whether a frame was shown since this was last asked: once for each turn of a paste.
    pub fn frame_since_turn(&mut self) -> bool {
        std::mem::take(&mut self.drawn)
    }

    /// Whether Paste pastes another program's artwork.
    pub fn is_last(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|s| self.ahead.is_last(&**s))
    }

    /// Whether the last copy was one of Illustrator's that did not get through.
    pub fn is_lost(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|s| s.glance().0 != self.ahead.own() && s.interrupted())
    }
}

/// The last copy of another program, for one paste.
pub struct Copy {
    source: Arc<dyn Source>,
    ahead: Arc<Ahead>,
}

impl Copy {
    /// Reads it, on any thread but the window's: the program makes it now.
    pub fn read(&self, job: &Job) -> Result<Copied, String> {
        read_after(job, &*self.source, Some(&self.ahead))
    }

    /// Illustrator's own data as they are there, for who makes something else of them. Not on the
    /// window's thread, as [`Self::pdf`].
    pub fn native(&self) -> Option<Vec<u8>> {
        let ahead = self.ahead.take(&*self.source).map(|(data, _)| data);
        let native = ahead.or_else(|| self.source.native());
        self.ahead.was_read(self.source.sequence());
        native
    }

    /// The PDF, and the text in it.
    pub fn pdf(&self) -> Option<(Vec<u8>, Option<String>)> {
        Some((self.source.pdf()?, self.source.text()))
    }
}

/// What was just copied in this program, on its way to the others.
pub struct Offer {
    source: Arc<dyn Source>,
    ahead: Arc<Ahead>,
    turn: u64,
}

impl Offer {
    /// Something else was copied meanwhile.
    pub fn is_over(&self) -> bool {
        self.ahead.turn_to_offer() != self.turn
    }

    /// Puts Illustrator's own data and a PDF of it on the system clipboard. Not if something
    /// else was copied since, here or elsewhere. Whether they are there.
    pub fn put(&self, data: [Vec<u8>; 2]) -> bool {
        self.ahead.offer(self.turn, &*self.source, data)
    }
}

/// Reads what was copied, on any thread.
pub fn read(job: &Job, source: &dyn Source) -> Result<Copied, String> {
    read_after(job, source, None)
}

/// `ahead`: what was fetched for this paste before it was asked for, and is told what was read.
fn read_after(job: &Job, source: &dyn Source, ahead: Option<&Ahead>) -> Result<Copied, String> {
    let (native, read) = match ahead.and_then(|a| a.take(source)) {
        Some((data, read)) => (Some(data), read),
        None => (source.native(), None),
    };
    let read = read.map(|read| {
        job.has_packed(read.packed);
        read.copied
    });
    // (Not before: while a program puts one kind after the other there, it still rises.)
    let of = source.sequence();
    if let Some(ahead) = ahead {
        ahead.was_read(of);
    }
    job.step("fetch");
    let alone = read.or_else(|| native.as_deref().map(read_native));
    job.step("read");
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
    job.step("fetch PDF");
    let copied = read_clipboard(&pdf, native.as_deref(), text.as_deref());
    job.step("read PDF");
    copied.map_err(|e| e.to_string())
}
