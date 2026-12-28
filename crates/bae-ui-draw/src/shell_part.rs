//! What BAI has to do with the program as a whole ([`ShellPart`]): the Home screen, and files that
//! come from outside.

use std::path::PathBuf;

use bae_ui::Invocation;
use bae_ui::shell_part::{OverHome, ShellPart};
use serde_json::json;

use crate::{WORKSPACE, open};

/// The dialog, by the action that opens it.
const NEW_DOCUMENT: &str = "ai.new_document";

pub struct DrawPart;

impl ShellPart for DrawPart {
    fn started(&self, app: &bae_app::App) {
        if let Some(state) = app.resource::<crate::state::SharedDraw>() {
            let store = app.resource::<std::sync::Arc<bae_prefs::PrefsStore>>();
            crate::prefs::begin(store, &mut state.lock());
        }
    }

    fn in_window(&self, app: &mut bae_app::App) {
        if let Some(state) = app.resource::<crate::state::SharedDraw>() {
            state.lock().outside = bae_ui_artwork::Clipboard::system();
        }
    }

    /// (Projects the shell opens itself.)
    fn import(&self, files: &[PathBuf]) -> Option<Invocation> {
        let art: Vec<&PathBuf> = files.iter().filter(|f| open::is_art(f)).collect();
        let params = json!({ "paths": art });
        (!art.is_empty()).then(|| Invocation::with_params(open::OPEN, params))
    }

    fn home(&self, workspace: &str) -> Option<[Invocation; 2]> {
        (workspace == WORKSPACE).then(|| [NEW_DOCUMENT, open::OPEN].map(Invocation::new))
    }

    fn over_home(&self, command: &str) -> OverHome {
        match command {
            NEW_DOCUMENT | open::OPEN => OverHome::OpensProject,
            _ => OverHome::No,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_and_files_from_outside() {
        let home = DrawPart.home(WORKSPACE).unwrap();
        assert_eq!(home.map(|does| does.id), [NEW_DOCUMENT, open::OPEN]);
        assert!(DrawPart.home("motion").is_none());
        assert!(crate::windows::tables().get(NEW_DOCUMENT).is_some());
        let files = ["a.ai", "b.AI", "c.svg", "d.png", "e.bae"].map(PathBuf::from);
        let does = DrawPart.import(&files).unwrap();
        assert_eq!(does.params, json!({"paths": ["a.ai", "b.AI", "c.svg"]}));
        assert!(DrawPart.import(&files[3..]).is_none());
    }
}
