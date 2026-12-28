//! Panels that the workspaces of motion, drawing and editing have in common.
//!
//! A panel here knows the project, not whose workspace it is in. What is the craft's own (what
//! is selected, what a double-click opens, its menus and buttons) it asks a *side*
//! ([`project::ProjectSide`]) for, which the craft gives it when it makes the panel. Each craft
//! registers the panel under an id of its own, so each workspace keeps its own.
//!
//! What a craft adds to the project (compositions, drawings, sequences) it registers for all of
//! them ([`project::ItemKind`]): with several packs installed each lists the others' items.

pub mod arrange;
pub mod catalog;
pub mod columns;
pub mod dates;
pub mod disk_frames;
pub mod effect_controls;
pub mod effects;
pub mod fields;
pub mod fonts;
pub mod footage_status;
pub mod guides;
pub mod import;
pub mod key_lanes;
pub mod key_ways;
pub mod layer_tree;
pub mod media_browser;
pub mod media_library;
mod packed;
pub mod people;
pub mod presets;
pub mod project;
pub mod rail;
pub mod scopes;
pub mod table;
pub mod thumbnails;
pub mod typing;
pub mod values;
pub mod view;

pub use project::{ItemKind, ProjectPanel, ProjectSide};
