//! What the app's window does for scripts (saving, menu commands, dialogs), beside what
//! [`bae_host::script_services`] does with and without one.

mod actions;
#[cfg(test)]
mod footage_tests;
#[cfg(test)]
pub(crate) mod test_app;

pub(crate) use actions::go_on;
pub use bae_host::script_services::{Desktop, PERMISSION_DENIED, Requests, WRITE_FILES_PREF};

pub(crate) fn install(app: &mut bae_app::AppBuilder) {
    let desktop = bae_host::script_services::install(app);
    actions::install(app, desktop);
}
