//! Threads for pictures that BAE decodes itself, on the processor. One picture alone
//! gets every core. Where several are decoded at the same time, the one that is shown
//! soonest gets the threads, and those as soon as each other share them; a thread that
//! helps goes over between two rows of blocks, so nobody waits for a whole picture.
//! Never more threads than cores (but every picture has the one that asked for it).

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock};

use parking_lot::Mutex;

/// How soon a frame is shown: its number, and the frame its playhead was last asked
/// for, which may move on meanwhile.
#[derive(Clone)]
pub(crate) struct Due {
    pub asked: Arc<AtomicI64>,
    pub index: i64,
}

impl Due {
    fn frames(&self) -> u64 {
        self.index.abs_diff(self.asked.load(Relaxed))
    }

    /// Runs `decode`, which is for this frame, on this thread.
    pub(crate) fn during<R>(self, decode: impl FnOnce() -> R) -> R {
        let before = DUE.replace(Some(self));
        let done = decode();
        DUE.set(before);
        done
    }
}

thread_local! {
    static DUE: RefCell<Option<Due>> = const { RefCell::new(None) };
}

struct Picture {
    due: Option<Due>,
    /// Helpers it can use.
    most: usize,
    helpers: AtomicUsize,
    /// The most it had at once.
    peak: AtomicUsize,
    /// It got what there was when it began ([`measured`]).
    settled: AtomicBool,
}

/// The pictures being decoded at the moment.
struct Pictures(Mutex<Vec<Arc<Picture>>>);

static PICTURES: Pictures = Pictures(Mutex::new(Vec::new()));

/// `BAE_DECODE_SHARE`, for measurements only: with `first` it is as before 0.2.4, who
/// comes first keeps all the threads; with `whole` only frames at Half are, decoded in
/// full size first.
fn measured(before: &str) -> bool {
    static SET: LazyLock<String> =
        LazyLock::new(|| std::env::var("BAE_DECODE_SHARE").unwrap_or_default());
    *SET == before
}

/// Whether frames are decoded as before 0.2.4, everything in full size.
pub(crate) fn whole_frames() -> bool {
    measured("first") || measured("whole")
}

/// How many helpers each of the pictures gets of `cores`, by how soon it is shown (in
/// frames) and how many it can use.
fn allot(pictures: &[(u64, usize)], cores: usize) -> Vec<usize> {
    let mut free = cores.saturating_sub(pictures.len());
    let mut given = vec![0; pictures.len()];
    let mut order: Vec<usize> = (0..pictures.len()).collect();
    order.sort_by_key(|&i| pictures[i]);
    let mut rest = order.as_slice();
    while let Some(&first) = rest.first() {
        let soon = pictures[first].0;
        let same = rest.partition_point(|&i| pictures[i].0 == soon);
        // Those that can use the fewest come first: the others get what they leave.
        for (nth, &i) in rest[..same].iter().enumerate() {
            given[i] = pictures[i].1.min(free.div_ceil(same - nth));
            free -= given[i];
        }
        rest = &rest[same..];
    }
    given
}

/// A picture being decoded, until it is dropped.
pub(crate) struct Turn {
    picture: Arc<Picture>,
    pictures: &'static Pictures,
    cores: usize,
}

impl Turn {
    /// `most` helpers are of use for it.
    pub(crate) fn new(most: usize, cores: usize) -> Self {
        Self::among(&PICTURES, most, cores)
    }

    fn among(pictures: &'static Pictures, most: usize, cores: usize) -> Self {
        let picture = Arc::new(Picture {
            due: DUE.with_borrow(Clone::clone),
            most,
            helpers: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            settled: AtomicBool::new(false),
        });
        pictures.0.lock().push(picture.clone());
        Turn {
            picture,
            pictures,
            cores,
        }
    }

    /// Helpers it should have now, and whether there is a core for one more.
    fn share(&self, pictures: &[Arc<Picture>]) -> (usize, bool) {
        let busy: usize = pictures.iter().map(|p| p.helpers.load(Relaxed)).sum();
        if measured("first") {
            let settled = self.picture.settled.load(Relaxed);
            return (self.picture.most, busy < self.cores && !settled);
        }
        let due = |p: &Arc<Picture>| (p.due.as_ref().map_or(0, Due::frames), p.most);
        let given = allot(&pictures.iter().map(due).collect::<Vec<_>>(), self.cores);
        let me = pictures.iter().position(|p| Arc::ptr_eq(p, &self.picture));
        (
            me.map_or(0, |i| given[i]),
            busy + pictures.len() < self.cores,
        )
    }

    /// Whether one more thread is to help, while `left` rows are not begun: start it,
    /// and [`Self::ended`] when it ends.
    pub(crate) fn joins(&self, left: usize) -> bool {
        let helpers = self.picture.helpers.load(Relaxed);
        if helpers >= self.picture.most.min(left) {
            self.picture.settled.store(true, Relaxed);
            return false;
        }
        let pictures = self.pictures.0.lock();
        let (share, free) = self.share(&pictures);
        let joins = free && helpers < share;
        if joins {
            let now = self.picture.helpers.fetch_add(1, Relaxed) + 1;
            self.picture.peak.fetch_max(now, Relaxed);
        } else {
            self.picture.settled.store(true, Relaxed);
        }
        joins
    }

    /// Whether a helper is to stop, for another picture: it counts as ended then.
    pub(crate) fn leaves(&self) -> bool {
        let pictures = self.pictures.0.lock();
        if pictures.len() == 1 || measured("first") {
            return false;
        }
        let leaves = self.picture.helpers.load(Relaxed) > self.share(&pictures).0;
        if leaves {
            self.ended();
        }
        leaves
    }

    pub(crate) fn ended(&self) {
        self.picture.helpers.fetch_sub(1, Relaxed);
    }

    /// The most threads that decoded it at once.
    pub(crate) fn threads(&self) -> usize {
        1 + self.picture.peak.load(Relaxed)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        (self.pictures.0.lock()).retain(|p| !Arc::ptr_eq(p, &self.picture));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_shown_soonest_gets_the_threads() {
        // Alone: every core (one is the thread that asked).
        assert_eq!(allot(&[(3, 134)], 20), [19]);
        // A small picture cannot use them all.
        assert_eq!(allot(&[(0, 7)], 20), [7]);
        // Two of the same frame.
        assert_eq!(allot(&[(0, 134), (0, 134)], 20), [9, 9]);
        // The frame on the screen before the next one, whoever came first.
        assert_eq!(allot(&[(1, 134), (0, 134)], 20), [0, 18]);
        // What the first cannot use goes to the next.
        assert_eq!(allot(&[(4, 134), (0, 7), (2, 5)], 20), [5, 7, 5]);
        assert_eq!(allot(&[(0, 134), (0, 2), (0, 134)], 20), [8, 2, 7]);
        // More pictures than cores.
        assert_eq!(allot(&[(0, 134); 3], 2), [0, 0, 0]);
    }

    #[test]
    fn a_helper_goes_over_to_a_picture_that_is_shown_sooner() {
        let all: &'static Pictures = Box::leak(Box::new(Pictures(Mutex::new(Vec::new()))));
        let turn = |asked: &Arc<AtomicI64>, index| {
            let asked = asked.clone();
            Due { asked, index }.during(|| Turn::among(all, 100, 8))
        };
        let joined = |turn: &Turn| (0..100).take_while(|_| turn.joins(100)).count();
        let left = |turn: &Turn| (0..100).take_while(|_| turn.leaves()).count();
        let (one, other) = (Arc::new(AtomicI64::new(10)), Arc::new(AtomicI64::new(50)));
        let ahead = turn(&one, 12);
        assert_eq!(joined(&ahead), 7);
        let wanted = turn(&other, 50);
        // Not before one of the first picture's helpers ends: never more than 8 threads.
        assert_eq!(joined(&wanted), 0);
        assert_eq!(left(&ahead), 7);
        assert_eq!((joined(&wanted), joined(&ahead)), (6, 0));
        // The playhead of the first arrives: both are wanted now.
        one.store(12, Relaxed);
        assert_eq!((left(&wanted), joined(&ahead)), (3, 3));
        // Few rows left: as many helpers.
        drop(wanted);
        assert!(!ahead.joins(3));
        assert_eq!((joined(&ahead), ahead.threads()), (4, 8));
        drop(ahead);
        assert!(all.0.lock().is_empty());
    }
}
