//! History: the list of committed steps with their authors (users, collaborators,
//! agents), shown by the History panel (AE: Edit > History).
//!
//! The shell owns an `Arc<HistoryLog>` app resource and feeds it from
//! `Stage::subscribe` ([`HistoryLog::record`]); command labels come from
//! [`HistoryLog::label_next`], called just before a command runs (the stage event
//! itself carries no label yet — see the request to 02 in its task book).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::SystemTime;

use bae_model::{AuthorId, EventOrigin, StageEvent};
use egui::{Color32, RichText, Ui};

use crate::action::ids;
use crate::i18n::tr;
use crate::panel::{Panel, PanelContext};
use crate::theme::color;

/// One committed step.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    /// Sequence number (monotonic, starting at 1).
    pub seq: u64,
    /// Command title (English) or a description of the change.
    pub label: String,
    /// `None` for changes imported from collaborators without author info.
    pub author: Option<AuthorId>,
    pub origin: EventOrigin,
    /// Number of changed prims / attributes.
    pub changes: usize,
    pub time: SystemTime,
}

/// A bounded, thread-safe log of stage events (an app resource, `Arc<HistoryLog>`).
#[derive(Debug)]
pub struct HistoryLog {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    entries: VecDeque<HistoryEntry>,
    next_label: Option<String>,
    /// The undo group of the next event and whether it takes the group back
    /// ([`HistoryLog::group_next`], [`HistoryLog::revert_next`]).
    next_group: Option<(u64, bool)>,
    /// The undo group of the newest entry.
    last_group: Option<u64>,
    seq: u64,
}

impl Default for HistoryLog {
    fn default() -> Self {
        Self::new()
    }
}

impl HistoryLog {
    /// Oldest entries are dropped beyond this many.
    pub const CAPACITY: usize = 1000;

    pub fn new() -> Self {
        HistoryLog {
            inner: Mutex::new(Inner::default()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    /// Label for the next recorded event (the command about to run).
    pub fn label_next(&self, label: impl Into<String>) {
        self.lock().next_label = Some(label.into());
    }

    /// The next event is a step of undo group `group` (a dialog's live
    /// preview): it replaces the newest entry when that is of the same group,
    /// so the dialog shows as one entry however often it applied.
    pub fn group_next(&self, group: u64) {
        self.lock().next_group = Some((group, false));
    }

    /// The next event takes back undo group `group` (a cancelled preview): it
    /// removes the group's entry instead of adding an Undo.
    pub fn revert_next(&self, group: u64) {
        self.lock().next_group = Some((group, true));
    }

    /// Record a stage event (call from `Stage::subscribe`). Empty events and layer
    /// stack changes without changes are skipped.
    pub fn record(&self, event: &StageEvent) {
        let mut inner = self.lock();
        let label = inner.next_label.take();
        let group = inner.next_group.take();
        if event.is_empty() {
            return;
        }
        if event.author.as_ref() == Some(&AuthorId::system()) {
            // What a save notes about the footage: nobody's step.
            inner.seq += 1;
            return;
        }
        let same = group.is_some_and(|(g, _)| inner.last_group == Some(g));
        if same {
            inner.seq += 1;
            let seq = inner.seq;
            match group {
                Some((_, true)) => {
                    inner.entries.pop_back();
                    inner.last_group = None;
                }
                _ => {
                    if let Some(last) = inner.entries.back_mut() {
                        last.seq = seq;
                        last.changes = event.changes.len();
                        last.time = SystemTime::now();
                        if let Some(label) = label {
                            last.label = label;
                        }
                    }
                }
            }
            return;
        }
        let label = label.unwrap_or_else(|| describe(event));
        inner.seq += 1;
        let entry = HistoryEntry {
            seq: inner.seq,
            label,
            author: event.author.clone(),
            origin: event.origin,
            changes: event.changes.len(),
            time: SystemTime::now(),
        };
        inner.entries.push_back(entry);
        inner.last_group = group.filter(|(_, revert)| !revert).map(|(g, _)| g);
        while inner.entries.len() > Self::CAPACITY {
            inner.entries.pop_front();
        }
    }

    /// All entries, oldest first.
    pub fn entries(&self) -> Vec<HistoryEntry> {
        self.lock().entries.iter().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.lock().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Sequence number of the newest entry (0 when empty); cheap change check.
    pub fn last_seq(&self) -> u64 {
        self.lock().seq
    }

    /// Forget every entry (another project was opened). The sequence number still
    /// advances, so readers that compare [`HistoryLog::last_seq`] see a change.
    pub fn clear(&self) {
        let mut inner = self.lock();
        inner.entries.clear();
        inner.next_label = None;
        inner.next_group = None;
        inner.last_group = None;
        inner.seq += 1;
    }
}

/// A label for events without a command title (remote imports, layer stack).
fn describe(event: &StageEvent) -> String {
    let what = match event.origin {
        EventOrigin::Remote => "Remote change",
        EventOrigin::Stack => "Layer stack change",
        EventOrigin::Undo => "Undo",
        EventOrigin::Redo => "Redo",
        EventOrigin::Local => "Change",
    };
    // Translated here (the language is fixed at startup): the panel shows labels
    // through `tr`, which cannot translate a word followed by a path.
    let what = crate::i18n::tr(what);
    match event.changes.first() {
        Some(c) => format!("{what} {}", c.path()),
        None => what.to_owned(),
    }
}

/// The names people go by, by author (an app resource the shell keeps up
/// to date): what each recorded in the project's history (their
/// preferences' name for collaborators), else what their presence says
/// while they are online. People not in it show by their account name.
#[derive(Clone, Debug, Default)]
pub struct AuthorNames(
    std::sync::Arc<std::sync::RwLock<std::collections::BTreeMap<AuthorId, String>>>,
);

impl AuthorNames {
    /// Replace the names; whether they changed.
    pub fn set(&self, names: std::collections::BTreeMap<AuthorId, String>) -> bool {
        let mut current = self.0.write().unwrap();
        if *current == names {
            return false;
        }
        *current = names;
        true
    }

    pub fn get(&self, author: &AuthorId) -> Option<String> {
        self.0.read().unwrap().get(author).cloned()
    }

    /// The names of `resources` (none without the resource).
    pub fn of(resources: &bae_app::Resources) -> Self {
        resources.get::<AuthorNames>().cloned().unwrap_or_default()
    }
}

/// How an author is shown: "You", "Agent claude-01", or the user name.
pub fn author_label(author: Option<&AuthorId>, me: &AuthorId) -> (String, Color32) {
    author_label_named(author, me, None)
}

/// [`author_label`], people by the name they go by ([`AuthorNames`]) when
/// it is known, else by their account name.
pub fn author_label_named(
    author: Option<&AuthorId>,
    me: &AuthorId,
    names: Option<&AuthorNames>,
) -> (String, Color32) {
    if let Some(a) = author
        && a != me
        && !a.is_agent()
        && let Some(name) = names.and_then(|n| n.get(a))
    {
        return (name, color::TEXT_STRONG);
    }
    match author {
        None => (tr("Collaborator").to_owned(), color::TEXT_DIM),
        Some(a) if a == me => (tr("You").to_owned(), color::TEXT),
        Some(a) if a.is_agent() => (
            format!(
                "{} {}",
                tr("Agent"),
                a.as_str().trim_start_matches("agent:")
            ),
            color::ACCENT,
        ),
        Some(a) => (
            a.as_str().trim_start_matches("user:").to_owned(),
            color::TEXT_STRONG,
        ),
    }
}

/// The History panel (`"history"`).
#[derive(Default)]
pub struct HistoryPanel {
    /// Show only the local user's steps.
    mine_only: bool,
    last_seq: u64,
}

impl Panel for HistoryPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let Some(log) = cx.resources.get::<std::sync::Arc<HistoryLog>>() else {
            ui.weak(tr("No history."));
            return;
        };
        let entries = log.entries();
        let stage = cx.stage;
        let me = cx.author.clone();
        let names = AuthorNames::of(cx.resources);
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let undo = stage.can_undo(&me);
                    let redo = stage.can_redo(&me);
                    if ui
                        .add_enabled(undo, egui::Button::new(tr("Undo")))
                        .clicked()
                    {
                        cx.invoke(ids::UNDO);
                    }
                    if ui
                        .add_enabled(redo, egui::Button::new(tr("Redo")))
                        .clicked()
                    {
                        cx.invoke(ids::REDO);
                    }
                    ui.add_space(8.0);
                    crate::widgets::checkbox(ui, &mut self.mine_only, tr("Only My Changes"));
                });
                ui.add_space(4.0);
                if entries.is_empty() {
                    ui.weak(tr("No history."));
                    return;
                }
                let stick = log.last_seq() != self.last_seq;
                self.last_seq = log.last_seq();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(stick)
                    .show(ui, |ui| {
                        for e in &entries {
                            if self.mine_only && e.author.as_ref() != Some(&me) {
                                continue;
                            }
                            entry_row(ui, e, &me, &names);
                        }
                    });
            });
    }

    fn menu(&mut self, ui: &mut Ui, _cx: &mut PanelContext<'_>) {
        crate::widgets::checkbox(ui, &mut self.mine_only, tr("Only My Changes"));
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(serde_json::json!({ "mine_only": self.mine_only }))
    }
}

impl HistoryPanel {
    pub fn from_state(state: Option<&serde_json::Value>) -> Self {
        HistoryPanel {
            mine_only: state
                .and_then(|s| s.get("mine_only"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            last_seq: 0,
        }
    }
}

fn entry_row(ui: &mut Ui, e: &HistoryEntry, me: &AuthorId, names: &AuthorNames) {
    let (who, who_color) = author_label_named(e.author.as_ref(), me, Some(names));
    ui.horizontal(|ui| {
        let prefix = match e.origin {
            EventOrigin::Undo => format!("{} ", tr("Undo")),
            EventOrigin::Redo => format!("{} ", tr("Redo")),
            _ => String::new(),
        };
        ui.label(RichText::new(format!("{prefix}{}", tr(&e.label))).color(color::TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(who).size(10.5).color(who_color));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{CommandRegistry, Stage};

    #[test]
    fn records_labels_authors_and_origins() {
        let log = std::sync::Arc::new(HistoryLog::new());
        let mut stage = Stage::new();
        {
            let log = log.clone();
            stage.subscribe(move |e| log.record(e));
        }
        let registry = CommandRegistry::with_builtins();
        let agent = AuthorId::new("agent:claude-01").unwrap();
        let me = AuthorId::new("user:me").unwrap();
        log.label_next("New Composition");
        registry
            .execute(
                &mut stage,
                &me,
                "prim.create",
                serde_json::json!({ "path": "/Comp1", "prim_type": "Comp" }),
            )
            .unwrap();
        registry
            .execute(
                &mut stage,
                &agent,
                "prim.create",
                serde_json::json!({ "path": "/Comp2", "prim_type": "Comp" }),
            )
            .unwrap();
        stage.undo(&me);
        let entries = log.entries();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].label, "New Composition");
        assert_eq!(entries[0].author.as_ref(), Some(&me));
        assert_eq!(entries[1].author.as_ref(), Some(&agent));
        assert!(entries[1].label.contains("/Comp2"), "{}", entries[1].label);
        assert_eq!(entries[2].origin, EventOrigin::Undo);
        assert_eq!(author_label(Some(&agent), &me).0, "Agent claude-01");
        assert_eq!(author_label(Some(&me), &me).0, "You");
        // Opening another project clears the log; the sequence still advances.
        let seq = log.last_seq();
        log.label_next("dangling");
        log.clear();
        assert!(log.is_empty());
        assert!(log.last_seq() > seq);
        stage.undo(&agent);
        assert_ne!(log.entries()[0].label, "dangling");
    }

    /// A dialog's live preview is one entry however often it applied, and
    /// none once cancelled.
    #[test]
    fn a_preview_group_is_one_entry() {
        let log = std::sync::Arc::new(HistoryLog::new());
        let mut stage = Stage::new();
        {
            let log = log.clone();
            stage.subscribe(move |e| log.record(e));
        }
        let registry = CommandRegistry::with_builtins();
        let me = AuthorId::new("user:me").unwrap();
        let group = bae_model::UndoGroup::new();
        let id = serde_json::to_value(group).unwrap().as_u64().unwrap();
        let mut create = |path: &str| {
            log.label_next("Camera Settings");
            log.group_next(id);
            let mut params = serde_json::json!({ "path": path, "prim_type": "Comp" });
            params[bae_model::UNDO_GROUP] = serde_json::json!(group);
            registry
                .execute(&mut stage, &me, "prim.create", params)
                .unwrap();
        };
        create("/A");
        create("/B");
        assert_eq!(log.len(), 1);
        assert_eq!(log.entries()[0].label, "Camera Settings");
        log.revert_next(id);
        stage.revert_group(&me, group).unwrap();
        assert!(log.is_empty(), "{:?}", log.entries());
        assert!(!stage.can_redo(&me));
    }
}
