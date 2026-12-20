//! Window ▸ Activity Log: every edit of the project, newest first, who made
//! it, when and what (`bae_sync::activity`). A shared project's
//! collaborators' edits are there as they arrive (also those made while
//! offline, once they are merged); a project that is not shared lists one's
//! own and the local agent's. Show: everyone, one person, or the agents.
//! Clicking an entry shows its prim: its comp in the Timeline, its layer
//! selected, the property revealed. From an entry (the buttons act on the
//! selected one, the context menu on the one clicked), after a question:
//! Go Back to Before This (the whole project as it was before it), Undo
//! Only This (it alone, for properties, prims made and prims deleted).
//! Either is one edit everyone gets, listed here too, and undoable.

use bae_model::loro::ID;
use bae_model::{AuthorId, Stage, SublayerId};
use bae_sync::activity::{
    Activity, Entry, GO_BACK_LABEL, UNDO_ONE_LABEL, What, can_undo_one, is_going_back, node_info,
    overwritten,
};
use bae_ui::Accessible as _;
use bae_ui::dialog;
use bae_ui::theme::{self, color};
use bae_ui::{Panel, PanelContext, tr};
use egui::{Align2, Rect, Sense, Ui, pos2, vec2};

use crate::panel::{Ask, ask, attr_name};

/// The button and menu item going back to before an entry.
pub(crate) const GO_BACK: &str = "Go Back to Before This...";
/// The button and menu item taking one entry back alone.
pub(crate) const UNDO_ONE: &str = "Undo Only This...";

const ROW_H: f32 = 20.0;
const BAR_H: f32 = 28.0;
/// The time column; who and what follow.
const TIME_W: f32 = 112.0;
const WHO_W: f32 = 120.0;
/// Action of `bae-ui-motion`: show a prim (its comp, its layer selected, a
/// property revealed).
const GO_TO: &str = "motion.go_to";

/// Whose entries the list shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Show {
    Everyone,
    Agents,
    Person(AuthorId),
}

/// An entry, by its sublayer and its first edit's op.
type Key = (SublayerId, ID);

fn key(e: &Entry) -> Key {
    (e.sublayer.clone(), e.first.0)
}

/// An entry to take back and the question asked first
/// ([`Ask::GoBack`], [`Ask::UndoOne`]).
#[derive(Clone, Debug)]
pub(crate) struct TakeBack {
    sublayer: SublayerId,
    first: ID,
    /// What the entry did.
    what: String,
    pub(crate) question: String,
}

impl TakeBack {
    /// The params of `ids::GO_BACK` and `ids::UNDO_ONE`.
    pub(crate) fn params(&self) -> serde_json::Value {
        serde_json::json!({
            "sublayer": self.sublayer.as_str(),
            "peer": self.first.peer.to_string(),
            "counter": self.first.counter,
            "what": self.what,
        })
    }
}

/// The Activity Log panel (`"activity_log"`).
pub(crate) struct ActivityLog {
    activity: Activity,
    entries: Vec<Entry>,
    /// The stage revision read last.
    revision: Option<u64>,
    show: Show,
    selected: Option<Key>,
}

impl ActivityLog {
    pub(crate) fn new() -> Self {
        ActivityLog {
            activity: Activity::new(),
            entries: Vec::new(),
            revision: None,
            show: Show::Everyone,
            selected: None,
        }
    }

    /// Read what is new in the project's histories.
    fn refresh(&mut self, stage: &Stage) {
        let revision = stage.revision();
        if self.revision == Some(revision) {
            return;
        }
        self.revision = Some(revision);
        if self.activity.update(stage) {
            self.entries = self.activity.entries();
        }
    }

    /// The selected entry, if it is shown.
    fn selected_entry(&self) -> Option<&Entry> {
        let key = self.selected.as_ref()?;
        self.shown().into_iter().find(|e| self::key(e) == *key)
    }

    /// The question before going back to before `entry` (or, `only`,
    /// taking it back alone).
    pub(crate) fn take_back(
        &self,
        stage: &Stage,
        entry: &Entry,
        only: bool,
        me: &AuthorId,
        names: &bae_ui::history::AuthorNames,
    ) -> TakeBack {
        let what = sentence(stage, entry);
        let quoted = format!("“{what}”");
        let mut lines: Vec<String> = Vec::new();
        if only {
            lines.push(tr("Undo only {what}?").replace("{what}", &quoted));
            let later = overwritten(stage, &self.entries, entry);
            if !later.is_empty() {
                let list: Vec<String> = later
                    .iter()
                    .map(|e| format!("{} {}", person(e.author.as_ref(), me, names), when(e)))
                    .collect();
                let text = if matches!(entry.what, What::Created { .. }) {
                    tr("Later edits of what it made go with it: {list}.")
                } else {
                    tr("It overwrites later changes of the same property: {list}.")
                };
                lines.push(text.replace("{list}", &list.join(tr(", "))));
            }
        } else {
            let at = self
                .entries
                .iter()
                .position(|e| key(e) == key(entry))
                .unwrap_or(0);
            lines.push(if at == 0 {
                tr("Go back to before {what}? This edit is taken back.").replace("{what}", &quoted)
            } else {
                tr("Go back to before {what}? This edit and the {n} after it are taken back.")
                    .replace("{what}", &quoted)
                    .replace("{n}", &at.to_string())
            });
            let mut others: Vec<String> = Vec::new();
            for e in &self.entries[..=at] {
                if e.author.as_ref() != Some(me) {
                    let name = person(e.author.as_ref(), me, names);
                    if !others.contains(&name) {
                        others.push(name);
                    }
                }
            }
            if !others.is_empty() {
                lines.push(
                    tr("Among them are edits by {names}.")
                        .replace("{names}", &others.join(tr(", "))),
                );
            }
        }
        lines.push(
            tr("Everyone sharing the project gets this. Edit > Undo takes it back.").to_owned(),
        );
        TakeBack {
            sublayer: entry.sublayer.clone(),
            first: entry.first.0,
            what: quoted,
            question: lines.join("\n"),
        }
    }

    /// Ask before going back from `entry` (or taking it back alone).
    fn ask_take_back(&self, cx: &PanelContext<'_>, entry: &Entry, only: bool) {
        let names = bae_ui::history::AuthorNames::of(cx.resources);
        let t = self.take_back(cx.stage, entry, only, cx.author, &names);
        ask(
            cx,
            if only {
                Ask::UndoOne(t)
            } else {
                Ask::GoBack(t)
            },
        );
    }

    fn shown(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|e| match &self.show {
                Show::Everyone => true,
                Show::Agents => e.author.as_ref().is_some_and(AuthorId::is_agent),
                Show::Person(a) => e.author.as_ref() == Some(a),
            })
            .collect()
    }
}

impl Panel for ActivityLog {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.refresh(cx.stage);
        let whole = ui.available_rect_before_wrap();
        let bar = Rect::from_min_size(whole.min, vec2(whole.width(), BAR_H));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar));
        let preparing = cx
            .resources
            .get::<crate::SharedVersions>()
            .and_then(|v| v.lock().preparing.clone());
        self.bar_ui(&mut child, cx, preparing.as_deref());
        let list = Rect::from_min_max(pos2(whole.left(), bar.bottom() + 1.0), whole.max);
        ui.painter().hline(
            whole.x_range(),
            bar.bottom(),
            egui::Stroke::new(1.0, color::SEPARATOR),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
        self.list_ui(&mut child, cx);
        ui.allocate_rect(whole, Sense::hover());
    }
}

impl ActivityLog {
    /// Show: Everyone, Agents, then each person in the log (you first).
    fn bar_ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, preparing: Option<&str>) {
        let rect = ui.max_rect();
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8.0, 2.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        row.spacing_mut().item_spacing.x = 6.0;
        row.label(egui::RichText::new(tr("Show:")).color(color::TEXT));
        let me = cx.author.clone();
        let names = bae_ui::history::AuthorNames::of(cx.resources);
        let mut people: Vec<AuthorId> = Vec::new();
        for e in &self.entries {
            if let Some(a) = &e.author
                && !a.is_agent()
                && !people.contains(a)
            {
                people.push(a.clone());
            }
        }
        people.sort_by_key(|a| (*a != me, person(Some(a), &me, &names)));
        if let Show::Person(a) = &self.show
            && !people.contains(a)
        {
            people.push(a.clone());
        }
        let mut shows = vec![Show::Everyone, Show::Agents];
        shows.extend(people.into_iter().map(Show::Person));
        let labels: Vec<String> = shows
            .iter()
            .map(|s| match s {
                Show::Everyone => tr("Everyone").to_owned(),
                Show::Agents => tr("Agents Only").to_owned(),
                Show::Person(a) => person(Some(a), &me, &names),
            })
            .collect();
        let choices: Vec<dialog::Choice<'_>> =
            labels.iter().map(|l| dialog::Choice::Item(l)).collect();
        let mut at = shows.iter().position(|s| *s == self.show).unwrap_or(0);
        if dialog::dropdown(&mut row, "activity-log-show", &mut at, &choices, 160.0)
            .labeled(egui::WidgetType::ComboBox, tr("Show:"))
            .changed()
        {
            self.show = shows[at].clone();
        }
        // A rollback being prepared (its version is being made on another
        // thread): what, and Cancel, instead of the buttons.
        if let Some(what) = preparing {
            row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if dialog::button(ui, tr("Cancel"), 0.0).clicked() {
                    cx.invoke(crate::versions::ids::CANCEL_RESTORE);
                }
                ui.label(tr("Preparing “{name}”...").replace("{name}", what));
                ui.add(egui::Spinner::new());
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            });
            return;
        }
        let writable = !bae_ui::ProjectReadOnly::of(cx.resources);
        let entry = self.selected_entry().cloned();
        row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let only = writable && entry.as_ref().is_some_and(can_undo_one);
            if ui
                .add_enabled(only, egui::Button::new(tr(UNDO_ONE)))
                .clicked()
                && let Some(e) = &entry
            {
                self.ask_take_back(cx, e, true);
            }
            if ui
                .add_enabled(writable && entry.is_some(), egui::Button::new(tr(GO_BACK)))
                .clicked()
                && let Some(e) = &entry
            {
                self.ask_take_back(cx, e, false);
            }
        });
    }

    fn list_ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let shown: Vec<Entry> = self.shown().into_iter().cloned().collect();
        if shown.is_empty() {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.weak(tr("No changes yet."));
            });
            return;
        }
        let me = cx.author.clone();
        let names = bae_ui::history::AuthorNames::of(cx.resources);
        let online = cx
            .resources
            .get::<bae_ui::presence::Collaborators>()
            .map(|c| c.get());
        let mut go = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, ROW_H, shown.len(), |ui, rows| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                for i in rows {
                    let e = &shown[i];
                    let (who, mut ink) =
                        bae_ui::history::author_label_named(e.author.as_ref(), &me, Some(&names));
                    if let Some(c) = online.as_ref().and_then(|list| {
                        list.iter()
                            .find(|c| c.author.is_some() && c.author == e.author)
                    }) {
                        ink = c.color;
                    }
                    let what = sentence(cx.stage, e);
                    let when = when(e);
                    let resp = self.row(ui, key(e), &when, &who, ink, &what);
                    if resp.clicked() {
                        go = target_of(cx.stage, e);
                    }
                    let writable = !bae_ui::ProjectReadOnly::of(cx.resources);
                    resp.context_menu(|ui| {
                        self.selected = Some(key(e));
                        if ui
                            .add_enabled(writable, egui::Button::new(tr(GO_BACK)))
                            .clicked()
                        {
                            self.ask_take_back(cx, e, false);
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                writable && can_undo_one(e),
                                egui::Button::new(tr(UNDO_ONE)),
                            )
                            .clicked()
                        {
                            self.ask_take_back(cx, e, true);
                            ui.close();
                        }
                    });
                    let label = e.label.as_deref().filter(|l| !is_going_back(Some(l)));
                    resp.on_hover_text(
                        label.map_or_else(|| what.clone(), |l| format!("{what}\n{}", tr(l))),
                    );
                }
            });
        if let Some((path, attr)) = go {
            let mut params = serde_json::json!({ "path": path.as_str() });
            if let Some(attr) = attr {
                params["attr"] = attr.into();
            }
            cx.invoke_with(GO_TO, params);
        }
    }

    /// One entry: when, a dot in the person's color and their name, what.
    fn row(
        &mut self,
        ui: &mut Ui,
        key: Key,
        when: &str,
        who: &str,
        ink: egui::Color32,
        what: &str,
    ) -> egui::Response {
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
        let selected = self.selected.as_ref() == Some(&key);
        if resp.clicked() || resp.secondary_clicked() {
            self.selected = Some(key);
        }
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, 0.0, color::ROW_SELECTED);
        } else if resp.hovered() {
            p.rect_filled(rect, 0.0, color::HOVER);
        }
        let y = rect.center().y;
        let x0 = rect.left() + 8.0;
        let clip = |a: f32, b: f32| Rect::from_min_max(pos2(a, rect.top()), pos2(b, rect.bottom()));
        p.with_clip_rect(clip(x0, x0 + TIME_W - 6.0)).text(
            pos2(x0, y),
            Align2::LEFT_CENTER,
            when,
            theme::small(),
            color::TEXT_DIM,
        );
        let x1 = x0 + TIME_W;
        p.circle_filled(pos2(x1 + 4.0, y), 4.0, ink);
        p.with_clip_rect(clip(x1 + 12.0, x1 + WHO_W - 6.0)).text(
            pos2(x1 + 12.0, y),
            Align2::LEFT_CENTER,
            who,
            theme::body(),
            color::TEXT_STRONG,
        );
        let x2 = x1 + WHO_W;
        p.with_clip_rect(clip(x2, rect.right() - 4.0)).text(
            pos2(x2, y),
            Align2::LEFT_CENTER,
            what,
            theme::body(),
            color::TEXT,
        );
        let text = format!("{when} {who} {what}");
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &text)
        });
        resp
    }
}

/// A person as the filter and the list name them.
fn person(
    author: Option<&AuthorId>,
    me: &AuthorId,
    names: &bae_ui::history::AuthorNames,
) -> String {
    bae_ui::history::author_label_named(author, me, Some(names)).0
}

/// When an entry happened (its last edit), in local time.
fn when(e: &Entry) -> String {
    crate::versions::local_time(e.last_at * 1000)
}

/// Where clicking an entry goes: its prim, and the property it changed.
fn target_of(stage: &Stage, e: &Entry) -> Option<(bae_model::PrimPath, Option<String>)> {
    let path = node_info(stage, &e.sublayer, e.what.node())?.path?;
    stage.prim(&path)?;
    let attr = match &e.what {
        What::Changed { attr, .. } => Some(attr.clone()),
        What::ChangedSeveral { attrs, .. } => attrs.first().cloned(),
        _ => None,
    };
    Some((path, attr))
}

/// Where a prim of `sublayer` is, for people: `Comp ▸ Layer ▸ Effect` by
/// display names while it exists, else the name it was stored with.
fn place(stage: &Stage, sublayer: &SublayerId, node: bae_model::loro::TreeID) -> String {
    let Some(info) = node_info(stage, sublayer, node) else {
        return tr("an item").to_owned();
    };
    let Some(path) = info.path.filter(|p| stage.prim(p).is_some()) else {
        return info.name;
    };
    let name = |p: &bae_model::PrimPath| bae_motion::query::display_name_of(stage, p);
    let comp = bae_motion::query::owning_comp(stage, &path);
    let layer = bae_motion::query::owning_layer(stage, &path);
    let mut parts: Vec<String> = Vec::new();
    let mut last: Option<bae_model::PrimPath> = None;
    for p in [comp, layer, Some(path)].into_iter().flatten() {
        if last.as_ref() != Some(&p) {
            parts.push(name(&p));
            last = Some(p);
        }
    }
    parts.join(" ▸ ")
}

/// What an entry did, in a sentence.
pub(crate) fn sentence(stage: &Stage, e: &Entry) -> String {
    if let Some(label) = e.label.as_deref() {
        if let Some(what) = label.strip_prefix(GO_BACK_LABEL) {
            return tr("Went back to before {what}").replace("{what}", what);
        }
        if let Some(what) = label.strip_prefix(UNDO_ONE_LABEL) {
            return tr("Undid {what}").replace("{what}", what);
        }
    }
    let at = |node| place(stage, &e.sublayer, node);
    let named = |node| {
        node_info(stage, &e.sublayer, node).map_or_else(|| tr("an item").to_owned(), |i| i.name)
    };
    let kind = |node| node_info(stage, &e.sublayer, node).and_then(|i| i.kind);
    let more = |text: String, n: usize| {
        if n == 0 {
            text
        } else {
            format!(
                "{text}{}",
                tr(" and {n} more").replace("{n}", &n.to_string())
            )
        }
    };
    match &e.what {
        What::Changed {
            node,
            attr,
            keyframes,
        } => {
            let key = if *keyframes {
                "Changed the {attr} keyframes on {target}"
            } else {
                "Changed {attr} on {target}"
            };
            tr(key)
                .replace("{attr}", &attr_name(attr))
                .replace("{target}", &at(*node))
        }
        What::ChangedSeveral { node, attrs } => {
            let mut names: Vec<String> = attrs.iter().take(3).map(|a| attr_name(a)).collect();
            if attrs.len() > 3 {
                names.push("…".to_owned());
            }
            tr("Changed {attr} on {target}")
                .replace("{attr}", &names.join(tr(", ")))
                .replace("{target}", &at(*node))
        }
        What::Created { node, more: n } => {
            let key = match kind(*node).as_deref() {
                Some("Comp") => "Created composition {name}",
                Some("Layer") => "Added layer {name}",
                Some("Effect") => "Added effect {name}",
                Some("Mask") => "Added mask {name}",
                _ => "Added {name}",
            };
            more(tr(key).replace("{name}", &named(*node)), *n)
        }
        What::Deleted { node, more: n } => {
            let key = match kind(*node).as_deref() {
                Some("Comp") => "Deleted composition {name}",
                Some("Layer") => "Deleted layer {name}",
                Some("Effect") => "Removed effect {name}",
                Some("Mask") => "Deleted mask {name}",
                _ => "Deleted {name}",
            };
            more(tr(key).replace("{name}", &named(*node)), *n)
        }
        What::Moved { node } => tr("Moved {target}").replace("{target}", &at(*node)),
        What::Edited { node, more: 0 } => tr("Edited {target}").replace("{target}", &at(*node)),
        What::Edited { node, more: n } => tr("Edited {target} and {n} more")
            .replace("{target}", &at(*node))
            .replace("{n}", &n.to_string()),
    }
}

pub(crate) const ZH: &[(&str, &str)] = &[
    ("Activity Log", "活动记录"),
    ("Show:", "显示："),
    ("Everyone", "全部"),
    ("Agents Only", "只看 Agent"),
    ("No changes yet.", "还没有修改。"),
    ("an item", "一项"),
    (" and {n} more", " 等 {n} 项"),
    (", ", "、"),
    ("Changed {attr} on {target}", "在 {target} 上改了 {attr}"),
    (
        "Changed the {attr} keyframes on {target}",
        "在 {target} 上改了 {attr} 的关键帧",
    ),
    ("Created composition {name}", "新建了合成 {name}"),
    ("Added layer {name}", "添加了图层 {name}"),
    ("Added effect {name}", "添加了效果 {name}"),
    ("Added mask {name}", "添加了蒙版 {name}"),
    ("Added {name}", "添加了 {name}"),
    ("Deleted composition {name}", "删除了合成 {name}"),
    ("Deleted layer {name}", "删除了图层 {name}"),
    ("Removed effect {name}", "删除了效果 {name}"),
    ("Deleted mask {name}", "删除了蒙版 {name}"),
    ("Deleted {name}", "删除了 {name}"),
    ("Moved {target}", "移动了 {target}"),
    ("Edited {target}", "修改了 {target}"),
    ("Edited {target} and {n} more", "修改了 {target} 等 {n} 处"),
    (GO_BACK, "回到这一步之前..."),
    (UNDO_ONE, "只撤回这一条..."),
    ("Go Back to Before", "回到这一步之前"),
    ("Undo This Edit", "撤回这一条"),
    ("Went back to before {what}", "回到了 {what} 之前"),
    ("Undid {what}", "撤回了 {what}"),
    ("Undo only {what}?", "只撤回 {what}？"),
    (
        "It overwrites later changes of the same property: {list}.",
        "这会盖掉之后对同一属性的修改：{list}。",
    ),
    (
        "Later edits of what it made go with it: {list}.",
        "之后对它所建内容的修改会一起去掉：{list}。",
    ),
    (
        "Go back to before {what}? This edit is taken back.",
        "回到 {what} 之前？这条修改会被撤回。",
    ),
    (
        "Go back to before {what}? This edit and the {n} after it are taken back.",
        "回到 {what} 之前？这条和之后的 {n} 条修改都会被撤回。",
    ),
    (
        "Among them are edits by {names}.",
        "其中有 {names} 的修改。",
    ),
    (
        "Everyone sharing the project gets this. Edit > Undo takes it back.",
        "共享这个项目的人都会收到；“编辑 > 撤消”可以恢复。",
    ),
];

#[cfg(test)]
mod tests;
