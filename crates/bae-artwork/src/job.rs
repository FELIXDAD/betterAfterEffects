//! One paste, and what has become of it.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bae_interop_ai::{Copied, Placing, Unlike};
use bae_model::PrimPath;
use bae_text::{FontMatch, FontSystem};
use parking_lot::{Condvar, Mutex};

use crate::comps::{Placement, Target};
use crate::pictures::Packed;

/// One paste, and what has become of it.
#[derive(Debug)]
pub struct Job {
    pub(crate) placing: Placing,
    cancelled: AtomicBool,
    progress: Mutex<Progress>,
    changed: Condvar,
    started: Instant,
    /// The PNGs of its images that were made before it was asked for.
    pub(crate) packed: Mutex<Packed>,
    /// The pictures it wrote; deleted if it comes to nothing.
    pub(crate) written: Mutex<Vec<PathBuf>>,
    /// Files only its own pictures were made of; deleted in any case.
    pub(crate) scraps: Mutex<Vec<PathBuf>>,
    /// What the layers follow their file by, the document's name and artboards.
    pub(crate) link: Mutex<Option<(PrimPath, String, Vec<String>)>>,
    /// Its layers are pictures of what was copied ([`Job::draw`]).
    pub(crate) drawn: AtomicBool,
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
pub fn on_axes(mut copied: Copied) -> Copied {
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

    pub(crate) fn is_drawn(&self) -> bool {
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
    pub(crate) fn differs(&self, unlike: &[Unlike]) {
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
                self.look_for_fonts(fonts);
                paste(placement);
            }
            Err(why) => self.finish(Err(why)),
        }
    }

    /// Notes which of `fonts` this computer does not have. Not on the window's thread: right
    /// after the program was opened it waits for them.
    pub fn look_for_fonts(&self, fonts: impl IntoIterator<Item = String>) {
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
            if !missing.is_empty() && !bae_text::fonts_are_known() {
                bae_text::wait_for_fonts();
                still(&mut missing, "wait for all fonts");
            }
        }
        self.progress.lock().missing_fonts = missing;
    }

    /// The frame that shows the layers is on the screen. `longest`: from one frame to the next
    /// while they were made.
    pub fn seen(&self, longest: Option<Duration>) {
        self.progress.lock().longest_frame = longest.map(|d| d.as_secs_f64() * 1e3);
        self.step("frame");
        let (ms, longest) = (
            self.age().as_millis(),
            longest.unwrap_or_default().as_millis(),
        );
        tracing::info!(
            "the pasted artwork is on the screen, {ms} ms after it was asked for; \
             the longest frame took {longest} ms"
        );
    }

    /// Since when it was asked for.
    pub fn age(&self) -> Duration {
        self.started.elapsed()
    }

    /// The PNGs of its images were made before it was asked for.
    pub fn has_packed(&self, packed: Packed) {
        *self.packed.lock() = packed;
    }
}

/// Of a thread that reads artwork: groups can be nested deeply.
pub const STACK: usize = 16 << 20;
