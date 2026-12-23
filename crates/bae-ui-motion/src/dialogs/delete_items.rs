//! AE's question before Delete removes project items (Project panel,
//! Flowchart): asked for several items, a folder with items in it, or an item
//! layers use; Cmd/Ctrl+Delete (Clear Without Warning) deletes without it.

use bae_model::{PrimPath, Stage};
use bae_motion::query;
use bae_ui::{PanelContext, tr};
use serde_json::json;

use crate::project::{ItemKind, item_kind, type_name};

/// Edit ▸ Clear without the question (AE's ClearWithoutWarning).
pub(crate) const CLEAR_WITHOUT_WARNING: &str = "motion.edit.clear_without_warning";

/// The open question: the items Delete removes.
#[derive(Clone, Debug)]
pub struct DeleteItems {
    items: Vec<PrimPath>,
    message: String,
}

/// Deletes `items` (one undo step); when `warn`, asks first where AE does.
pub(crate) fn delete(cx: &mut PanelContext<'_>, items: Vec<PrimPath>, warn: bool) {
    if items.is_empty() {
        return;
    }
    match warn.then(|| question(cx.stage, &items)).flatten() {
        Some(message) => super::open(
            cx.resources,
            super::Dialog::DeleteItems(Box::new(DeleteItems { items, message })),
        ),
        None => run(cx, &items),
    }
}

fn run(cx: &mut PanelContext<'_>, items: &[PrimPath]) {
    cx.invoke_with("item.delete", json!({ "paths": items }));
    crate::common::session(cx.resources)
        .lock()
        .selected_items
        .retain(|p| !items.contains(p));
}

/// AE's question for deleting `items`, `None` when it deletes at once (one
/// item no layer uses, an empty folder).
pub(crate) fn question(stage: &Stage, items: &[PrimPath]) -> Option<String> {
    let [item] = items else {
        return Some(several(items.len()));
    };
    let kind = item_kind(stage, item)?;
    if kind == ItemKind::Folder {
        let filled = stage
            .children(item)
            .iter()
            .any(|c| item_kind(stage, c).is_some());
        return filled.then(|| several(1));
    }
    let (uses, comps) = usage(stage, item);
    let template = match (uses, comps) {
        (0, _) => return None,
        (1, _) => "Are you sure you want to @0 @1 “@2”, which is used in 1 composition?",
        (_, 1) => "Are you sure you want to @0 @1 “@2”, which is used @3 times in 1 composition?",
        _ => {
            "Are you sure you want to @0 @1 “@2”, which is used a total of @3 times in @4 compositions?"
        }
    };
    // AE removes a solid and deletes other items.
    let verb = if kind == ItemKind::Solid {
        "remove"
    } else {
        "delete"
    };
    Some(
        tr(template)
            .replace("@0", tr(verb))
            .replace("@1", tr(type_name(stage, item, kind)))
            .replace("@3", &uses.to_string())
            .replace("@4", &comps.to_string())
            .replace("@2", &query::display_name_of(stage, item)),
    )
}

fn several(n: usize) -> String {
    tr("Are you sure you want to delete the @0 selected project item(s), including folders and their contents?")
        .replace("@0", &n.to_string())
}

/// How many layers show `item`, in how many comps.
fn usage(stage: &Stage, item: &PrimPath) -> (usize, usize) {
    let mut uses = 0;
    let mut comps = 0;
    for comp in query::comps(stage) {
        let n = query::comp_layers(stage, &comp)
            .iter()
            .filter(|l| {
                stage
                    .prim(l)
                    .and_then(|v| v.value("source"))
                    .and_then(|v| v.as_prim_ref().cloned())
                    .as_ref()
                    == Some(item)
                    || bae_model::essential::replaced_media(stage, l)
                        .iter()
                        .any(|(_, shown)| shown == item)
            })
            .count();
        uses += n;
        comps += usize::from(n > 0);
    }
    (uses, comps)
}

impl DeleteItems {
    /// Draws the question; returns whether it stays open.
    pub(super) fn ui(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        use bae_ui::dialog::{self, Outcome};
        let id = egui::Id::new("bae-ui-motion.delete-items");
        let shown = dialog::window(ctx, id, tr("Delete Items"), |ui| {
            ui.set_max_width(420.0);
            ui.label(&self.message);
            ui.add_space(8.0);
            dialog::buttons_labeled(ui, true, tr("Delete"), tr("Cancel"))
        });
        let outcome = match shown {
            Some(outcome) => outcome,
            None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
            None => Outcome::None,
        };
        match outcome {
            Outcome::None => true,
            Outcome::Cancel => false,
            Outcome::Ok => {
                run(cx, &self.items);
                false
            }
        }
    }
}

/// Chinese strings (AE's own, from its zh_CN dictionary).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Delete Items", "删除项目"),
    ("delete", "删除"),
    ("remove", "移除"),
    (
        "Are you sure you want to @0 @1 “@2”, which is used in 1 composition?",
        "是否确实要@0在 1 个合成中使用的@1“@2”？",
    ),
    (
        "Are you sure you want to @0 @1 “@2”, which is used @3 times in 1 composition?",
        "是否确实要@0在 1 个合成中使用了 @3 次的@1“@2”？",
    ),
    (
        "Are you sure you want to @0 @1 “@2”, which is used a total of @3 times in @4 compositions?",
        "是否确实要@0在 @4 个合成中总共使用了 @3 次的@1“@2”？",
    ),
    (
        "Are you sure you want to delete the @0 selected project item(s), including folders and their contents?",
        "是否确实要删除 @0 个所选项目分项，包括文件夹及其内容？",
    ),
];
