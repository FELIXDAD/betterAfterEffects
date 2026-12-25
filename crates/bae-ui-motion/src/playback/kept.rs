//! The RAM preview of what is not on screen: the comp at another resolution,
//! other comps. After Effects keeps it, so that going back shows the green bar
//! again; it is the first to go when the memory is needed.

use super::ram::RamFrame;
use super::{SceneKey, new_layer_span, ram};
use bae_media::memory::SharedBudget;
use bae_model::{Stage, StageEvent};
use bae_render::cache::{Edit, FrameCache};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) type RamFrames = FrameCache<Arc<RamFrame>>;

/// The frames of one comp at one resolution.
struct View {
    key: SceneKey,
    frames: RamFrames,
}

#[derive(Default)]
struct Views {
    /// The one shown last comes last.
    list: VecDeque<View>,
    /// The project version they were told the edits up to.
    revision: u64,
}

/// The views of the app's viewers that none of them shows.
pub(super) struct Kept {
    views: Mutex<Views>,
    /// The bytes of their frames, for who may take their place.
    bytes: AtomicU64,
    /// Some are to be compared with an edit.
    edits: AtomicBool,
    /// They count against it with the frames of the views on screen.
    budget: &'static SharedBudget,
}

/// The edits of `stage` since `revision`; `None`: no longer known, or
/// another project.
pub(super) fn edits_since(stage: &Stage, revision: u64) -> Option<Vec<Arc<Edit<'static>>>> {
    let kept = |event: &StageEvent| Edit::kept(event, |path| new_layer_span(stage, path));
    Some(stage.changes_since(revision)?.map(kept).collect())
}

impl Kept {
    pub(super) fn new(budget: &'static SharedBudget) -> Self {
        Self {
            views: Mutex::default(),
            bytes: AtomicU64::new(0),
            edits: AtomicBool::new(false),
            budget,
        }
    }

    pub(super) fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// Whether there are frames to compare with an edit ([`Kept::check`]).
    pub(super) fn has_edits(&self) -> bool {
        self.edits.load(Ordering::Relaxed)
    }

    /// After every change.
    fn count(&self, views: &Views) {
        let frames = || views.list.iter().map(|v| &v.frames);
        let bytes = frames().map(|f| f.stats().bytes).sum();
        self.bytes.store(bytes, Ordering::Relaxed);
        let edits = frames().any(|f| f.has_edits());
        self.edits.store(edits, Ordering::Relaxed);
    }

    /// Called by every viewer for each frame it asks for: the edits since the
    /// last one are for these frames too. Those of another project, or drawn
    /// from files or by effects that are others now, go.
    pub(super) fn follow(&self, stage: &Stage, now: &SceneKey) {
        let mut views = self.views.lock().unwrap();
        let from = std::mem::replace(&mut views.revision, stage.revision());
        if views.list.is_empty() {
            return;
        }
        if from != stage.revision() {
            match edits_since(stage, from) {
                Some(edits) => {
                    let frames = views.list.iter_mut().map(|v| &mut v.frames);
                    frames.for_each(|f| edits.iter().for_each(|edit| f.edited(edit)));
                }
                None => forget(&mut views, |_| false),
            }
        }
        forget(&mut views, |v| v.key.same_sources(now));
        self.count(&views);
    }

    /// Keeps the frames of a view that leaves the screen, told the edits up
    /// to `key.revision`.
    pub(super) fn put(&self, key: SceneKey, mut frames: RamFrames) {
        let mut views = self.views.lock().unwrap();
        // (A viewer that closes may have been hidden while others went on.)
        if key.revision != views.revision {
            return ram::free(frames.take_all());
        }
        // Two viewers showed the same: the one that has more.
        let same = views.list.iter().position(|v| v.key.same_view(&key));
        let other = same.and_then(|i| views.list.remove(i)).map(|v| v.frames);
        let (more, mut less) = match other {
            Some(other) if other.stats().entries > frames.stats().entries => (other, Some(frames)),
            other => (frames, other),
        };
        if let Some(less) = &mut less {
            ram::free(less.take_all());
        }
        if more.stats().entries > 0 {
            views.list.push_back(View { key, frames: more });
        }
        self.count(&views);
    }

    /// The frames of a view that comes on screen.
    pub(super) fn take(&self, key: &SceneKey) -> Option<RamFrames> {
        let mut views = self.views.lock().unwrap();
        let at = views.list.iter().position(|v| v.key.same_view(key))?;
        let view = views.list.remove(at)?;
        self.count(&views);
        Some(view.frames)
    }

    /// Drops frames until `bytes` more fit the budget, the views shown least
    /// recently first. `false` when that is not done after `time`.
    pub(super) fn make_room(&self, bytes: u64, time: Duration) -> bool {
        if self.budget.fits(bytes) || self.bytes() == 0 {
            return true;
        }
        let mut views = self.views.lock().unwrap();
        let mut done = false;
        let started = Instant::now();
        while started.elapsed() < time {
            let limit = self.budget.limit(self.budget.budget());
            let over = (self.budget.bytes().saturating_add(bytes)).saturating_sub(limit);
            let Some(view) = views.list.front_mut().filter(|_| over > 0) else {
                done = true;
                break;
            };
            // All of it at once, when it takes that.
            if view.frames.stats().bytes <= over || !view.frames.drop_oldest() {
                ram::free(view.frames.take_all());
                views.list.pop_front();
            }
        }
        self.count(&views);
        done
    }

    /// Compares frames with the edits for about `time`.
    pub(super) fn check(&self, time: Duration) {
        let mut views = self.views.lock().unwrap();
        if let Some(view) = views.list.iter_mut().find(|v| v.frames.has_edits()) {
            view.frames.check(time);
            self.count(&views);
        }
    }

    pub(super) fn clear(&self) {
        let mut views = self.views.lock().unwrap();
        forget(&mut views, |_| false);
        self.count(&views);
    }

    /// Tests: the comps and resolutions kept, with how many frames each has.
    #[cfg(test)]
    pub(super) fn list(&self) -> Vec<(bae_model::PrimPath, [u32; 2], usize)> {
        let views = self.views.lock().unwrap();
        let of = |v: &View| {
            let entries = v.frames.stats().entries;
            (v.key.path.clone(), v.key.resolution, entries)
        };
        views.list.iter().map(of).collect()
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.clear();
    }
}

fn forget(views: &mut Views, keep: impl Fn(&View) -> bool) {
    views.list.retain_mut(|view| {
        let keep = keep(view);
        if !keep {
            ram::free(view.frames.take_all());
        }
        keep
    });
}
