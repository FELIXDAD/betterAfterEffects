//! What BPS has to do with the program as a whole ([`ShellPart`]): the Home screen, and files that
//! come from outside.

use std::path::PathBuf;

use bae_ui::Invocation;
use bae_ui::shell_part::{OverHome, ShellPart};
use serde_json::json;

use crate::{WORKSPACE, open, selecting};

/// The dialog, by the action that opens it.
pub const NEW_DOCUMENT: &str = "ps.new_document";

pub struct PhotoPart;

impl ShellPart for PhotoPart {
    fn import(&self, files: &[PathBuf]) -> Option<Invocation> {
        let photos: Vec<&PathBuf> = files.iter().filter(|f| open::is_photo(f)).collect();
        let params = json!({ "paths": photos });
        (!photos.is_empty()).then(|| Invocation::with_params(open::OPEN, params))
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

    /// An arrow key where no tool takes it.
    fn is_quiet(&self, command: &str) -> bool {
        command == selecting::ids::NUDGE
    }
}
