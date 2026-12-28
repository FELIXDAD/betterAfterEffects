//! Window ▸ Lumetri Scopes, of the frame the Composition viewer shows
//! ([`bae_ui_panels::scopes`]).

pub(crate) use bae_ui_panels::scopes::needs_working_frame;
use bae_ui_panels::scopes::{self, ScopesPanel, Seen};

use crate::common;

pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    scopes::install(app);
    let kind = bae_ui::PanelKind::new("Lumetri Scopes", |spawn| {
        Box::new(ScopesPanel::from_state(spawn.state).of(|resources| {
            let session = common::session(resources);
            let s = session.lock();
            Seen {
                frame: s.scope_frame.clone(),
                source: s.scope_source.clone(),
            }
        }))
    });
    crate::register_panel(app, "lumetri_scopes", kind);
}
