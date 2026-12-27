//! A plug-in that waits for the user in a window that is not shown (a question, a licence, an
//! error, while BAE reads it or draws with it): a line in the corner for as long as it waits,
//! whose link shows the window.

use bae_aex::windows::Waiting;
use bae_ui::{Invocation, tr};

use crate::ui::NoticeAction;

/// The link of the notice.
pub const SHOW: &str = "plugins.show_window";

pub const ASKS: &str = "The plug-in {plugin} waits for your answer: {says}";
pub const IS_OPEN: &str = "The plug-in {plugin} has a window open: {says}";
pub const SILENT: &str = "The plug-in {plugin} has a window open";
pub const OPEN: &str = "Open Window";

/// The line has so many characters of what is in the window.
const LONGEST: usize = 80;

/// The line for `waiting`, and its link.
pub fn notice(waiting: &Waiting) -> (String, NoticeAction) {
    let name = waiting.plugin.file_stem().unwrap_or_default();
    let line = match (waiting.says.is_empty(), waiting.asks) {
        (true, _) => tr(SILENT),
        (_, true) => tr(ASKS),
        _ => tr(IS_OPEN),
    };
    let mut says: String = waiting.says.chars().take(LONGEST).collect();
    if says.len() < waiting.says.len() {
        says.push('…');
    }
    let text = line
        .replace("{plugin}", &name.to_string_lossy())
        .replace("{says}", &says);
    let action = NoticeAction {
        label: tr(OPEN).to_owned(),
        invocation: Invocation::with_params(SHOW, serde_json::json!({ "plugin": waiting.plugin })),
    };
    (text, action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_that_waits_is_named_with_what_it_says() {
        let mut waiting = Waiting {
            plugin: "folder/Some Glow.aex".into(),
            says: "Some Glow: Enter your licence".into(),
            asks: true,
        };
        let (text, action) = notice(&waiting);
        assert!(text.contains(" Some Glow "), "{text}");
        assert!(text.ends_with("Some Glow: Enter your licence"), "{text}");
        assert_eq!(action.invocation.id, SHOW);
        assert_eq!(action.invocation.params["plugin"], "folder/Some Glow.aex");
        waiting.says = "é".repeat(200);
        let (text, _) = notice(&waiting);
        assert!(
            text.ends_with(&format!("{}…", "é".repeat(LONGEST))),
            "{text}"
        );
        waiting.says.clear();
        assert!(!notice(&waiting).0.contains('{'));
    }
}
