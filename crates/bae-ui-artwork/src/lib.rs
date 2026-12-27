//! What a window needs for artwork from other programs: the clipboard, read before the user
//! pastes ([`Clipboard`]), Edit ▸ Paste ([`Paste`]), and what a craft answers Illustrator's
//! panel ([`TakesArtwork`]). What becomes of the artwork is worked out without a window in
//! `bae-artwork`.

mod ahead;
mod clipboard;
pub mod unlike;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bae_artwork::{Draw, Drawn, Job, Place, STACK, connect};
use bae_interop_ai::{Copied, Placing, Where};
use bae_model::{PrimPath, Stage};
use bae_ui::action::ids::NOTICE;
use bae_ui::work::Project;
use bae_ui::{Actions, Invocation, tr};
use serde_json::json;

pub use clipboard::{Clipboard, Copy, Offer, Source, System, read};

/// How artwork is wanted.
#[derive(Clone, Copy, Debug)]
pub struct How<'a> {
    pub placing: Placing,
    pub at: Where,
    /// Of what is to be made for it where nothing is open.
    pub size: [f64; 2],
    /// The project's file, where it is saved.
    pub project: Option<&'a Path>,
}

/// What is open in front.
#[derive(Clone, Debug, PartialEq)]
pub struct Here {
    pub name: String,
    pub size: [u32; 2],
}

/// What a craft says of artwork; registered in `Registry<dyn TakesArtwork>` under the id of its
/// [`bae_ui::Craft`]. One that is not registered (a sequence) takes none.
pub trait TakesArtwork: Send + Sync {
    /// A window of the program came to the front, or left it: what was copied elsewhere is
    /// fetched before it is pasted ([`Clipboard::window`]). Told to every craft.
    fn window(&self, front: bool) {
        let _ = front;
    }

    /// For Illustrator's panel: where artwork would go now.
    fn here(&self, stage: &Stage) -> Option<Here>;

    /// Where artwork goes. Makes something of its size where nothing is open, in the undo group
    /// that the [`Place`] says. The error is for the user.
    fn goes(&self, project: &mut dyn Project, how: &How<'_>) -> Result<Box<dyn Place>, String>;
}

/// Draws the first frame of a comp, on any thread.
pub type Drawer = Arc<dyn Fn(&Stage, &PrimPath) -> Result<Drawn, String> + Send + Sync>;

/// A paste that takes longer is not waited for to say how it went.
const LONGEST: Duration = Duration::from_secs(600);

pub const NOT_READ: &str = "What was copied could not be read as artwork";
pub const NOT_PASTED: &str = "The artwork was not pasted: {why}";
pub const NO_FONTS: &str = "Fonts not installed: {fonts}. Others are shown in their place.";

/// Edit ▸ Paste of what another program copied.
pub struct Paste {
    pub copy: Copy,
    pub job: Arc<Job>,
    /// For patterns, which are pictures here.
    pub draw: Option<Drawer>,
    /// The project's file, where it is saved.
    pub project: Option<PathBuf>,
    pub actions: Actions,
}

impl Paste {
    /// Reads it on a thread of its own and gives it to `place`, whose work tells the job how it
    /// went. Whether that has begun.
    pub fn start(
        self,
        place: impl FnOnce(&Arc<Job>, Result<Copied, String>) + Send + 'static,
    ) -> bool {
        let thread = std::thread::Builder::new()
            .name("paste artwork".into())
            .stack_size(STACK);
        thread.spawn(move || self.run(place)).is_ok()
    }

    fn run(self, place: impl FnOnce(&Arc<Job>, Result<Copied, String>)) {
        let Paste {
            copy,
            job,
            draw,
            project,
            actions,
        } = self;
        let draw = move |stage: &Stage, comp: &PrimPath| {
            draw.as_ref().ok_or("nothing to draw with")?(stage, comp)
        };
        let draw: Draw<'_> = &draw;
        let copied = copy.read(&job);
        let read = copied.is_ok();
        let pictures = bae_artwork::folder(project.as_deref());
        let copied = copied.map(|c| job.with_patterns(c, &pictures, draw));
        place(&job, copied);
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
            (Some(_), _) if !read => tr(NOT_READ).to_owned(),
            (Some(why), _) => tr(NOT_PASTED).replace("{why}", tr(why)),
            (None, []) => return,
            (None, missing) => tr(NO_FONTS).replace("{fonts}", &missing.join(", ")),
        };
        actions.send(Invocation::with_params(NOTICE, json!({ "text": text })));
    }
}
