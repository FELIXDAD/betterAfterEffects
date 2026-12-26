//! What BAE's programs do with projects, with and without a window: reading and saving them,
//! BAE's own and After Effects', and saying in the user's words what went wrong.

pub mod aep;
pub mod copies;
pub mod file_error;
pub mod files;
mod zh;

pub use zh::ZH;
