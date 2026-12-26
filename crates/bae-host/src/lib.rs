//! What BAE's programs do with projects, with and without a window: reading and saving them,
//! BAE's own and After Effects', and saying in the user's words what went wrong.

mod ae_prefs;
pub mod aep;
pub mod copies;
pub mod file_error;
pub mod files;
pub mod prefs;
mod zh;

pub use zh::ZH;
