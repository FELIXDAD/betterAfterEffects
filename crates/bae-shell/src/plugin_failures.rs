//! Plug-ins that could not be loaded: one short line in the corner however
//! many they are, whose link opens a box with which ones and why.

use bae_aex::catalog::NotLoaded;
use bae_plugin::{Notice, NoticeKind};
use bae_ui::dialog::{Alert, AlertKind};
use bae_ui::{Invocation, tr};

use crate::ui::NoticeAction;

/// The link of the notice.
pub const SHOW: &str = "plugins.show_not_loaded";

pub const ONE: &str = "1 plug-in could not be loaded";
pub const MANY: &str = "{n} plug-ins could not be loaded";
pub const DETAILS: &str = "Show Why";
pub const INTRO: &str =
    "BAE runs without these plug-ins. Layers that use their effects are shown without them.";
pub const BLOCKED: &str = "macOS blocks it because it was downloaded. Allow it in System Settings > Privacy & Security, then restart BAE.";
pub const CRASHED: &str =
    "It crashed while BAE read its effects. BAE tries it again the next time it starts.";
pub const GAVE_UP: &str = "It crashed each time BAE read its effects. BAE tries it again when the plug-in or BAE is updated.";
pub const LACKS: &str = "It did not start. It asked for parts of After Effects that BAE does not have yet: {suites}. BAE tries it again when the plug-in or BAE is updated.";
pub const MORE: &str = "And {n} more.";

/// The box names this many plug-ins.
const LISTED: usize = 8;

/// The plug-ins that failed since the user last looked at them.
#[derive(Default)]
pub struct PluginFailures(Vec<Notice>);

impl PluginFailures {
    /// Takes the load failures out of `notices`; whether there were any.
    pub fn collect(&mut self, notices: &mut Vec<Notice>) -> bool {
        let before = notices.len();
        notices.retain(|notice| {
            if notice.kind != NoticeKind::LoadFailed {
                return true;
            }
            // Again, for example another effect of the same file.
            self.0.retain(|n| n.plugin != notice.plugin);
            self.0.push(notice.clone());
            false
        });
        notices.len() < before
    }

    /// The line for all of them, and its link.
    pub fn notice(&self) -> (String, NoticeAction) {
        let text = match self.0.len() {
            1 => tr(ONE).to_owned(),
            n => tr(MANY).replace("{n}", &n.to_string()),
        };
        let action = NoticeAction {
            label: tr(DETAILS).to_owned(),
            invocation: Invocation::new(SHOW),
        };
        (text, action)
    }

    /// The box behind the link; the next failure starts a new line.
    pub fn take_alert(&mut self) -> Option<Alert> {
        let failed = std::mem::take(&mut self.0);
        if failed.is_empty() {
            return None;
        }
        let mut text = tr(INTRO).to_owned();
        for notice in failed.iter().take(LISTED) {
            text += &format!("\n\n{}\n{}", notice.plugin, reason(&notice.detail));
        }
        if failed.len() > LISTED {
            let more = (failed.len() - LISTED).to_string();
            text += &format!("\n\n{}", tr(MORE).replace("{n}", &more));
        }
        Some(Alert::ok(AlertKind::Warning, text))
    }
}

/// Why, in the user's language where BAE knows the cause; otherwise what the
/// plug-in or its host reported.
fn reason(detail: &str) -> String {
    match NotLoaded::of(detail) {
        Some(NotLoaded::Blocked) => tr(BLOCKED).to_owned(),
        Some(NotLoaded::Crashed) => tr(CRASHED).to_owned(),
        Some(NotLoaded::GaveUp) => tr(GAVE_UP).to_owned(),
        Some(NotLoaded::Lacks(suites)) => tr(LACKS).replace("{suites}", suites),
        None => detail.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(plugin: &str, detail: &str) -> Notice {
        Notice {
            kind: NoticeKind::LoadFailed,
            plugin: plugin.into(),
            detail: detail.into(),
        }
    }

    /// Several failures are one line with their number, and one box that
    /// names each once with its reason; other notices are left alone.
    #[test]
    fn load_failures_are_one_line_and_one_box() {
        let mut failures = PluginFailures::default();
        let crash = Notice {
            kind: NoticeKind::Crashed,
            ..failed("Glow.plugin", "exit code 5")
        };
        let mut notices = vec![crash.clone()];
        assert!(!failures.collect(&mut notices));
        assert_eq!(notices, [crash]);
        assert_eq!(failures.take_alert(), None);

        assert!(failures.collect(&mut vec![failed("Fuse.plugin", "no entry point")]));
        assert_eq!(failures.notice().0, "1 plug-in could not be loaded");
        // More a moment later, one of them again.
        let mut later = vec![
            failed("Fuse.plugin", "bad signature"),
            failed("Warp.plugin", "missing library"),
        ];
        assert!(failures.collect(&mut later));
        assert!(later.is_empty());
        let (text, action) = failures.notice();
        assert_eq!(text, "2 plug-ins could not be loaded");
        assert_eq!(action.invocation.id.as_str(), SHOW);

        let shown = failures.take_alert().unwrap().message;
        assert!(shown.contains("\n\nFuse.plugin\nbad signature"), "{shown}");
        assert!(
            shown.contains("\n\nWarp.plugin\nmissing library"),
            "{shown}"
        );
        assert_eq!(shown.matches("Fuse.plugin").count(), 1, "{shown}");
        // Seen: the next failure is counted from one again.
        assert!(failures.collect(&mut vec![failed("Late.plugin", "late")]));
        assert_eq!(failures.notice().0, "1 plug-in could not be loaded");
    }

    /// A plug-in that asked for what BAE does not have: the box names it.
    #[test]
    fn the_box_names_what_a_plugin_lacks() {
        let detail = format!(
            "C:/P/Cineware.aex: GLOBAL_SETUP failed (13); {}SP Suites Suite v2",
            bae_aex::catalog::NOT_PROVIDED
        );
        let mut failures = PluginFailures::default();
        failures.collect(&mut vec![failed("Cineware.aex", &detail)]);
        let shown = failures.take_alert().unwrap().message;
        assert!(
            shown.contains("does not have yet: SP Suites Suite v2."),
            "{shown}"
        );
        assert!(!shown.contains("GLOBAL_SETUP"), "{shown}");
    }

    /// The box stays on the screen with a folder full of broken plug-ins.
    #[test]
    fn the_box_names_a_few_and_counts_the_rest() {
        let mut failures = PluginFailures::default();
        let mut notices = (0..20)
            .map(|i| failed(&format!("P{i}.plugin"), "broken"))
            .collect();
        failures.collect(&mut notices);
        let shown = failures.take_alert().unwrap().message;
        assert_eq!(shown.matches(".plugin").count(), LISTED);
        assert!(shown.ends_with("And 12 more."), "{shown}");
    }
}
