//! What was copied in Illustrator, or is in an .ai file, into a project: where it goes, the
//! pictures in it, and the many small commands that put it there as one undo step
//! ([`bae_actions::work`]). None of it needs a window: `bae-ui-artwork` has the clipboard, and
//! a program without one runs the same work all at once.

mod comps;
mod file;
mod job;
mod pictures;

use std::path::Path;
use std::sync::Arc;

use bae_actions::work::Work;
use bae_interop_ai::Copied;
use bae_model::UndoGroup;

pub use comps::{COMPS, Comps, InComps, NOTHING_CHANGED, Placement, Target, take_back};
pub use file::{connect, find};
pub use job::{CANCELLED, Job, Progress, STACK, on_axes};
pub use pictures::{Draw, Drawn, Packed, folder, trimmed};

/// Where artwork goes: an open comp, a drawing. Worked out on the project's thread; what
/// becomes of the artwork there is made on another.
pub trait Place: Send {
    /// The project's file, where it is saved: pictures go beside it.
    fn project(&self) -> Option<&Path>;

    /// The undo step of what was made already for the artwork to go to (a comp of its size,
    /// where none was open), and of all that follows.
    fn undo_group(&self) -> Option<UndoGroup>;

    /// The commands that put `copied` there. `job` is told how they fare.
    fn place(self: Box<Self>, copied: Copied, job: &Arc<Job>) -> Result<Box<dyn Work>, String>;
}
