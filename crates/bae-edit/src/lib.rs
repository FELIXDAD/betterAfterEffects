//! Editing: sequences of clips on tracks (`docs/spec/pr/edit-model.md`).
//!
//! - [`place`]: when a clip is there, what of its source it shows, and which
//!   frame that is. The one place that computes with these.
//! - [`query`]: what the stage says of sequences, tracks, clips and sources.
//! - [`Timeline`]: a sequence laid out, for what shows and sounds at a time.
//! - [`Draft`]: an edit worked out without writing it, and [`Plan`], what has to
//!   be written for it.
//! - [`ramp`]: a clip that goes at several speeds.
//! - [`captions`]: what is said on the picture, and [`srt`], the files it comes from and goes to.
//! - [`commands`]: what the interface, scripts and agents run; [`EditModule`]
//!   gives them to a program.
//!
//! No interface, no GPU, no platform.

mod attributes;
mod automate;
pub mod captions;
pub mod commands;
mod draft;
mod duck;
mod edits;
pub mod graphics;
mod groups;
pub mod level;
pub mod matte;
pub mod multicam;
mod nest;
mod parts;
mod paste;
pub mod place;
pub mod query;
pub mod ramp;
mod replace;
pub mod srt;
mod timeline;
mod transitions;
mod write;

pub use commands::{EditModule, register_commands};
pub use draft::{Draft, Edge, Plan, Refused, Step};
pub use edits::{
    Fit, Guest, Move, Points, Put, Retime, Trim, Way, part_of, points_of, three_points, wants_fit,
};
pub use nest::{Nested, Subsequence, SubsequenceParams};
pub use parts::{EditPart, MakeParams, MakePart};
pub use paste::{Copied, copied};
pub use place::{Place, nearest_frame, source_frame};
pub use replace::{ReplaceParams, ReplaceSource};
pub use timeline::{Between, Frame, Item, Mix, Stretch, Timeline, Track};
pub use transitions::{Align, Laid, WhenShort, Wish, grown, lay};
