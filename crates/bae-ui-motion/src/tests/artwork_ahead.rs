//! What Illustrator copied is fetched while the window is in front, before it is pasted.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::actions::ids;
use crate::artwork::{Paster, Placement, Source};

const SQUARE: &[u8] =
    b"%!PS-Adobe-3.0\r%AI5_BeginLayer\r(L) Ln\r0 0 0 0 1 0 0 Xa\r0 0 m\r0 9 L\r9 9 L\r\
    9 0 L\rf\rLB\r%AI5_EndLayer--\r";

/// Illustrator, which takes until `go` to make its data, and a clipboard whose number rises then.
#[derive(Default)]
struct Slow {
    copied: Mutex<(u64, Option<Vec<u8>>)>,
    elsewhere: AtomicBool,
    behind: AtomicBool,
    fails: AtomicBool,
    go: AtomicBool,
    ahead: AtomicU32,
    read: AtomicU32,
}

impl Slow {
    fn copy(&self) {
        let mut copied = self.copied.lock().unwrap();
        *copied = (copied.0 + 1, Some(SQUARE.to_vec()));
    }

    /// How often it was asked for its data: before a paste, and for one.
    fn asked(&self) -> [u32; 2] {
        [self.ahead.load(Relaxed), self.read.load(Relaxed)]
    }
}

impl Source for Slow {
    fn sequence(&self) -> Option<u64> {
        Some(self.copied.lock().unwrap().0)
    }
    fn glance(&self) -> (Option<u64>, bool) {
        let copied = self.copied.lock().unwrap();
        (Some(copied.0), copied.1.is_some())
    }
    fn native(&self) -> Option<Vec<u8>> {
        self.read.fetch_add(1, Relaxed);
        self.copied.lock().unwrap().1.clone()
    }
    fn pdf(&self) -> Option<Vec<u8>> {
        None
    }
    fn text(&self) -> Option<String> {
        None
    }
    fn makes_what_is_asked_for(&self) -> bool {
        !self.elsewhere.load(Relaxed)
    }
    fn is_in_front(&self) -> bool {
        !self.behind.load(Relaxed)
    }
    fn native_ahead(&self) -> Option<(u64, Vec<u8>)> {
        self.ahead.fetch_add(1, Relaxed);
        until("it is let go", || self.go.load(Relaxed));
        let mut copied = self.copied.lock().unwrap();
        copied.0 += 1;
        let data = copied.1.clone().filter(|_| !self.fails.load(Relaxed))?;
        Some((copied.0, data))
    }
}

fn until(what: &str, there: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !there() {
        assert!(Instant::now() < end, "not in time: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Longer than the window must be in front.
fn settle() {
    std::thread::sleep(Duration::from_millis(400));
}

struct Desk {
    h: Harness,
    tl: TimelinePanel,
    clip: Arc<Slow>,
    placements: Receiver<Placement>,
}

impl Desk {
    fn new() -> Self {
        let mut h = Harness::new();
        h.comp_with_layers();
        let clip = Arc::new(Slow::default());
        h.session().lock().artwork.source = Some(clip.clone());
        let (send, placements) = std::sync::mpsc::channel();
        let send = Mutex::new(send);
        let paster = Paster::new(move |p| send.lock().unwrap().send(p).unwrap());
        h.resources.insert(paster);
        h.resources.insert(bae_ui::Actions::new(|_| ()));
        Desk {
            h,
            tl: TimelinePanel::default(),
            clip,
            placements,
        }
    }

    fn front(&self, front: bool) {
        self.h.session().lock().artwork.window(front);
    }

    fn act(&mut self, id: &str) {
        let r = self.h.action(&mut self.tl, Invocation::new(id));
        self.h.apply(r);
    }

    /// Whether artwork is on its way into the comp.
    fn arrives(&self) -> bool {
        (self.placements.recv_timeout(Duration::from_secs(5))).is_ok()
    }
}

#[test]
fn what_was_copied_is_fetched_once_before_it_is_pasted() {
    let mut d = Desk::new();
    d.clip.go.store(true, Relaxed);
    d.clip.copy();
    d.front(true);
    until("fetched", || d.clip.asked() == [1, 0]);
    settle();
    d.act(ids::PASTE);
    assert!(d.arrives());
    assert_eq!(d.clip.asked(), [1, 0], "the paste asked for nothing");
    // The same copy again: Windows has its data now, so the paste reads them.
    d.front(false);
    d.front(true);
    settle();
    assert_eq!(d.clip.asked(), [1, 0], "it is fetched once");
    d.act(ids::PASTE);
    assert!(d.arrives());
    assert_eq!(d.clip.asked(), [1, 1]);
    // Another copy is fetched again; one more makes that useless.
    d.clip.copy();
    d.front(true);
    until("fetched again", || d.clip.asked() == [2, 1]);
    settle();
    d.clip.copy();
    d.act(ids::PASTE);
    assert!(d.arrives());
    assert_eq!(d.clip.asked(), [2, 2], "not the copy before");
}

/// Reading images takes a tenth of a second, too. What was read takes memory: it is not kept while
/// the window is behind others, nor after a paste.
#[test]
fn what_was_fetched_is_read_while_the_window_is_in_front() {
    let mut d = Desk::new();
    let read = |d: &Desk| d.h.session().lock().artwork.is_read();
    d.clip.go.store(true, Relaxed);
    d.clip.copy();
    d.front(true);
    until("read", || read(&d));
    d.front(false);
    assert!(!read(&d), "behind another window");
    d.front(true);
    until("read again", || read(&d));
    assert_eq!(d.clip.asked(), [1, 0], "but not fetched again");
    d.act(ids::PASTE);
    assert!(d.arrives());
    assert_eq!(d.clip.asked(), [1, 0]);
    assert!(!read(&d), "after a paste");
}

#[test]
fn a_paste_waits_for_what_is_being_fetched() {
    let mut d = Desk::new();
    d.clip.copy();
    d.front(true);
    until("asked for", || d.clip.asked() == [1, 0]);
    d.act(ids::PASTE);
    let early = d.placements.recv_timeout(Duration::from_millis(100));
    assert!(early.is_err(), "nothing is there yet");
    d.clip.go.store(true, Relaxed);
    assert!(d.arrives());
    assert_eq!(d.clip.asked(), [1, 0], "asked for once");
}

#[test]
fn nothing_is_fetched_in_passing_or_from_other_programs() {
    let mut d = Desk::new();
    d.clip.go.store(true, Relaxed);
    d.clip.copy();
    d.front(true);
    d.front(false);
    settle();
    assert_eq!(d.clip.asked(), [0, 0], "Alt+Tab");
    // Drawing a slow frame, BAE did not hear yet that it left the front.
    d.clip.behind.store(true, Relaxed);
    d.front(true);
    settle();
    assert_eq!(d.clip.asked(), [0, 0], "behind another window");
    d.clip.behind.store(false, Relaxed);
    d.clip.elsewhere.store(true, Relaxed);
    d.front(true);
    settle();
    assert_eq!(d.clip.asked(), [0, 0], "another program's");
    d.clip.elsewhere.store(false, Relaxed);
    // Pasted at once: what waited to be fetched is not fetched after it.
    d.front(true);
    d.act(ids::PASTE);
    assert!(d.arrives());
    settle();
    assert_eq!(d.clip.asked(), [0, 1]);
    // It could not be had: the paste reads it as ever, and nobody is told.
    d.clip.fails.store(true, Relaxed);
    d.clip.copy();
    d.front(true);
    until("asked for", || d.clip.asked() == [1, 1]);
    settle();
    d.act(ids::PASTE);
    assert!(d.arrives());
    assert_eq!(d.clip.asked(), [1, 2]);
}

/// Fetching raises the clipboard's number. A layer copied in BAE meanwhile is still the last copy.
#[test]
fn a_layer_copied_while_artwork_is_fetched_is_pasted() {
    let mut d = Desk::new();
    let comp = d.h.session().lock().active_comp.clone().unwrap();
    let layers = |d: &Desk| query::comp_layers(&d.h.stage, &comp).len();
    let is_last = |d: &Desk| d.h.session().lock().artwork.is_last();
    let first = query::comp_layers(&d.h.stage, &comp)[0].clone();
    d.h.session().lock().selected_layers = vec![first];
    d.clip.copy();
    d.front(true);
    until("asked for", || d.clip.asked() == [1, 0]);
    assert!(is_last(&d), "the artwork is the last copy so far");
    let before = Instant::now();
    d.act(ids::COPY);
    assert!(before.elapsed() < Duration::from_secs(2), "does not wait");
    assert!(!is_last(&d), "while it is fetched");
    d.clip.go.store(true, Relaxed);
    settle();
    assert!(!is_last(&d), "and after it");
    let n = layers(&d);
    d.act(ids::PASTE);
    assert_eq!(layers(&d), n + 1);
    assert!(d.placements.try_recv().is_err());
    // What Illustrator copies then is the last again.
    d.clip.copy();
    assert!(is_last(&d));
}
