//! The dialog that names a template (the templates are [`bae_host::render_queue::templates`]).

use bae_ui::dialog::{self, Outcome};

use super::*;

#[derive(Debug)]
pub(super) struct NameDialog {
    pub value: Template,
    pub name: String,
    pub saved: bool,
    error: Option<String>,
}

impl NameDialog {
    pub fn new(value: Template) -> Self {
        Self {
            value,
            name: String::new(),
            saved: false,
            error: None,
        }
    }

    /// Draws the dialog; whether it is done.
    pub fn show(&mut self, ui: &egui::Ui, store: &Store) -> bool {
        let id = ui.id().with("make_template");
        let title = tr("Make Template...").trim_end_matches("...");
        let value = &self.value;
        let available = |name: &str| {
            !name.is_empty()
                && store.snapshot().is_some_and(|library| {
                    let taken = |s: &str| name.eq_ignore_ascii_case(s);
                    let reserved = |s: &str| taken(s) || taken(tr(s));
                    match value {
                        Template::Filename(_) | Template::DefaultFilename(_) => false,
                        Template::Render(_) => {
                            !RS_TEMPLATES.iter().any(|(s, ..)| reserved(s))
                                && !library.render.keys().any(|s| taken(s))
                        }
                        Template::Output(_) => {
                            !OM_TEMPLATES.iter().any(|(s, _)| reserved(s))
                                && !library.outputs.keys().any(|s| taken(s))
                        }
                    }
                })
        };
        let (name, error) = (&mut self.name, self.error.as_deref());
        match dialog::ask_name(ui.ctx(), id, title, tr("Name:"), name, available, error) {
            Outcome::Ok => match store.save(self.name.trim(), &self.value) {
                Ok(()) => {
                    self.saved = true;
                    true
                }
                Err(e) => {
                    self.error = Some(e);
                    false
                }
            },
            outcome => outcome == Outcome::Cancel,
        }
    }
}
