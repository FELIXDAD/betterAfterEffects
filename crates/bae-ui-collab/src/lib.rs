//! Collaboration in the app, on workstream 09's `bae-sync`: the project's
//! version history (named versions and automatic snapshots) in Window ▸
//! Version History and File ▸ Save Version…, and the state the app's
//! document keeps it in ([`SharedVersions`]). AE has no such feature, so it
//! is built from AE's own panel and dialog parts and wording.

mod activity;
mod conflicts;
mod hub;
mod merge;
mod panel;
mod versions;

use std::sync::{Arc, Mutex};

use bae_app::{AppBuilder, AppModule, Resources};
use bae_sync::MergeSummary;
use bae_ui::dialog::DialogHost;
use bae_ui::{ActionHandler, ActionInfo, Invocation, PanelContext, PanelKind};

pub use conflicts::notice_text;
pub use hub::HubLogin;
pub use versions::{
    DEFAULT_INTERVAL_MINUTES, MergePreview, SharedVersions, Versions, ids, line_name, local_time,
};

/// A checkpoint's name as the Version History panel lists it: an automatic
/// snapshot's kind and local time (its stored name is only for older BAEs).
pub fn shown_name(c: &bae_sync::Checkpoint) -> String {
    if c.is_auto() {
        format!(
            "{} {}",
            bae_ui::tr("Automatic Snapshot"),
            local_time(c.created_ms)
        )
    } else {
        c.name.clone()
    }
}

/// Registers the panel, the dialogs, File ▸ Save Version… and the Chinese
/// strings. The app inserts the [`SharedVersions`] its document uses.
pub struct CollabUiModule;

impl AppModule for CollabUiModule {
    fn name(&self) -> &str {
        "bae-ui-collab"
    }

    fn build(&self, app: &mut AppBuilder) {
        bae_ui::i18n::register(ZH);
        bae_ui::i18n::register(conflicts::ZH);
        bae_ui::i18n::register(merge::ZH);
        bae_ui::i18n::register(hub::ZH);
        bae_ui::i18n::register(activity::ZH);
        app.insert_resource(Arc::new(Dialogs::default()));
        app.insert_resource(Arc::new(HubLogin::default()));
        // A registry refuses only an id already taken: these are this
        // module's own.
        app.register(
            "version_history",
            PanelKind::new("Version History", |spawn| {
                Box::new(panel::VersionHistory::from_state(spawn.state))
            }),
        )
        .expect("the version_history panel is registered once");
        app.register(
            "activity_log",
            PanelKind::new("Activity Log", |_| Box::new(activity::ActivityLog::new())),
        )
        .expect("the activity_log panel is registered once");
        app.register_arc::<dyn DialogHost>("bae-ui-collab", Arc::new(Host))
            .expect("bae-ui-collab registers one dialog host");
        app.register_arc::<dyn ActionHandler>("bae-ui-collab", Arc::new(Actions))
            .expect("bae-ui-collab registers one action handler");
        for (id, title) in [
            (ids::SAVE_VERSION, "Save Version..."),
            (ids::NEW_BRANCH, "New Branch..."),
            (ids::MERGE_DIALOG, "Merge..."),
            (ids::RENAME_BRANCH_DIALOG, "Rename Branch..."),
            (ids::DELETE_BRANCH_DIALOG, "Delete Branch..."),
            (ids::SHARE_HUB_DIALOG, "Share Project to Hub..."),
            (ids::JOIN_HUB_DIALOG, "Join Hub Project..."),
        ] {
            app.register(id, ActionInfo::new(title))
                .expect("the version and branch dialogs are this module's actions");
        }
    }
}

/// The dialog open over the workbench and what the last reconnect merged (an
/// app resource).
#[derive(Default)]
pub(crate) struct Dialogs(Mutex<Option<panel::OpenDialog>>, Mutex<Option<Merged>>);

struct Merged {
    summary: MergeSummary,
    /// Its window is open.
    shown: bool,
}

/// After a shared project's reconnect: keeps what merged for who asks
/// ([`show_merge_summary`]). Nothing opens by itself; the notice to show is
/// returned.
pub fn keep_merge_summary(resources: &Resources, summary: MergeSummary) -> String {
    let text = conflicts::reconnect_text(&summary);
    if let Some(dialogs) = resources.get::<Arc<Dialogs>>() {
        *dialogs.1.lock().unwrap() = Some(Merged {
            summary,
            shown: false,
        });
    }
    text
}

/// Opens the window with what the last reconnect merged.
pub fn show_merge_summary(resources: &Resources) {
    if let Some(dialogs) = resources.get::<Arc<Dialogs>>()
        && let Some(merged) = dialogs.1.lock().unwrap().as_mut()
    {
        merged.shown = true;
    }
}

impl Dialogs {
    fn open(&self, what: panel::Ask, resources: &Resources) {
        let mut open = self.0.lock().unwrap();
        if open.is_none() {
            *open = Some(panel::OpenDialog::new(
                what,
                resources.get::<SharedVersions>(),
            ));
        }
    }
}

struct Host;

impl DialogHost for Host {
    fn is_open(&self, resources: &Resources) -> bool {
        resources.get::<Arc<Dialogs>>().is_some_and(|d| {
            d.0.lock().unwrap().is_some() || d.1.lock().unwrap().as_ref().is_some_and(|m| m.shown)
        })
    }

    fn ui(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) {
        let Some(dialogs) = cx.resources.get::<Arc<Dialogs>>().cloned() else {
            return;
        };
        let mut merged = dialogs.1.lock().unwrap();
        if let Some(m) = merged.as_mut().filter(|m| m.shown) {
            let id = egui::Id::new("bae-ui-collab.merge-summary");
            let names = bae_ui::history::AuthorNames::of(cx.resources);
            let summary = &m.summary;
            m.shown =
                conflicts::summary_ui(ctx, id, summary, cx.stage, cx.author, &names).is_none();
            return;
        }
        drop(merged);
        let mut open = dialogs.0.lock().unwrap();
        let Some(answer) = open.as_mut().and_then(|d| d.ui(ctx, cx)) else {
            return;
        };
        if matches!(open.as_ref().map(|d| &d.what), Some(panel::Ask::Merge(_)))
            && let Some(v) = cx.resources.get::<SharedVersions>()
        {
            // The preview goes with the dialog, unless it is what to merge.
            let mut v = v.lock();
            if answer.is_none() {
                v.merge = None;
            }
        }
        *open = None;
        drop(open);
        if let Some((id, params)) = answer {
            cx.invoke_with(id, params);
        }
    }
}

/// File ▸ Save Version… and the branch dialogs (what they ask for is the
/// shell's to do).
struct Actions;

impl ActionHandler for Actions {
    fn actions(&self) -> Vec<String> {
        [
            ids::SAVE_VERSION,
            ids::NEW_BRANCH,
            ids::MERGE_DIALOG,
            ids::RENAME_BRANCH_DIALOG,
            ids::DELETE_BRANCH_DIALOG,
            ids::SHARE_HUB_DIALOG,
            ids::JOIN_HUB_DIALOG,
        ]
        .map(str::to_owned)
        .to_vec()
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        if inv.id == ids::JOIN_HUB_DIALOG || inv.id == ids::SHARE_HUB_DIALOG {
            let join = inv.id == ids::JOIN_HUB_DIALOG;
            let login = cx.resources.get::<Arc<HubLogin>>().cloned();
            panel::ask(
                cx,
                panel::Ask::Hub(hub::HubForm::new(join, login.as_deref())),
            );
            return true;
        }
        let Some(versions) = cx.resources.get::<SharedVersions>().cloned() else {
            return false;
        };
        let branch = || {
            let v = versions.lock();
            v.line.branch().and_then(|b| v.history.branch(b))
        };
        let what = match inv.id.as_str() {
            ids::SAVE_VERSION => panel::Ask::Save,
            ids::NEW_BRANCH => {
                let from = inv
                    .params
                    .get("from")
                    .and_then(|v| v.as_str())
                    .and_then(|id| {
                        versions
                            .lock()
                            .history
                            .checkpoint(&bae_sync::CheckpointId(id.to_owned()))
                    });
                panel::Ask::NewBranch(from)
            }
            ids::MERGE_DIALOG => panel::Ask::Merge(merge::MergeForm::new(&versions.lock())),
            ids::RENAME_BRANCH_DIALOG => match branch() {
                Some(b) => panel::Ask::RenameBranch(b),
                None => return true,
            },
            ids::DELETE_BRANCH_DIALOG => match branch() {
                Some(b) => panel::Ask::DeleteBranch(b),
                None => return true,
            },
            _ => return false,
        };
        panel::ask(cx, what);
        true
    }
}

/// Chinese strings (AE's words where AE has them: 版本, 快照, 恢复, 还原).
pub const ZH: &[(&str, &str)] = &[
    ("Version History", "版本历史"),
    ("Preparing “{name}”...", "正在准备“{name}”…"),
    ("Save Version...", "保存版本..."),
    ("Save Version", "保存版本"),
    ("Rename Version", "重命名版本"),
    ("Keep Snapshot", "保留快照"),
    ("Keep Snapshot...", "保留快照..."),
    ("Show Automatic Snapshots", "显示自动快照"),
    ("Automatic Snapshot", "自动快照"),
    ("Current Version", "当前版本"),
    ("Name", "名称"),
    ("Date", "日期"),
    ("Author", "作者"),
    ("Name:", "名称:"),
    ("Note:", "说明:"),
    ("Version {n}", "版本 {n}"),
    ("Snapshot {time}", "快照 {time}"),
    ("View Version", "查看版本"),
    ("Return", "返回"),
    ("Return to Current Version", "返回当前版本"),
    ("Restore...", "恢复..."),
    ("Restore", "恢复"),
    ("Rename...", "重命名..."),
    ("Delete...", "删除..."),
    ("Delete", "删除"),
    (
        "Showing “{name}” (read-only).",
        "正在查看“{name}”（只读）。",
    ),
    (
        "Return to the current version to see what changed since this one.",
        "返回当前版本后可查看此版本之后的更改。",
    ),
    ("No changes since this version.", "此版本之后没有更改。"),
    ("Changes since this version:", "此版本之后的更改:"),
    ("Added", "已添加"),
    ("Deleted", "已删除"),
    ("Moved", "已移动"),
    (
        "Restore the project to “{name}”? Edit > Undo takes this back.",
        "将项目恢复为“{name}”？可以用“编辑 > 撤消”撤回。",
    ),
    (panel::RESTORE_LAYER, "恢复这个图层..."),
    (
        "Restore the layer “{layer}” to how it was in “{name}”? Edit > Undo takes this back.",
        "将图层“{layer}”恢复为“{name}”中的样子？可以用“编辑 > 撤消”撤回。",
    ),
    (
        "Delete “{name}”? The project stays as it is; this cannot be undone.",
        "删除“{name}”？项目本身不变；此操作无法撤消。",
    ),
    ("Branch:", "分支:"),
    ("Main Line", "主线"),
    ("New Branch...", "新建分支..."),
    ("New Branch", "新建分支"),
    ("New Branch from This Version...", "从此版本新建分支..."),
    ("Merge...", "合并..."),
    ("Rename Branch...", "重命名分支..."),
    ("Rename Branch", "重命名分支"),
    ("Delete Branch...", "删除分支..."),
    ("Branch {n}", "分支 {n}"),
    (
        "Delete the branch “{name}” and its versions? This cannot be undone.",
        "删除分支“{name}”及其版本？此操作无法撤消。",
    ),
];
