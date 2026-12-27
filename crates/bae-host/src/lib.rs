//! What BAE's programs do with projects, with and without a window: reading and saving them,
//! BAE's own and After Effects', and saying in the user's words what went wrong.

mod ae_prefs;
pub mod aep;
pub mod copies;
pub mod effect_names;
pub mod file_error;
pub mod files;
pub mod prefs;
pub mod render_queue;
pub mod script_files;
pub mod script_services;
pub mod snapshot;
mod zh;

pub use bae_import as import;

/// Puts the Chinese of what this crate says into the table.
pub fn register_words() {
    bae_i18n::register(zh::ZH);
    bae_i18n::register(render_queue::zh::ZH);
    bae_i18n::register(import::ZH);
}
