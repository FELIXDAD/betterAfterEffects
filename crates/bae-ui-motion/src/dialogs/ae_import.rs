//! File ▸ Import ▸ After Effects Project…: an `.aep`, read directly, or a
//! project After Effects exported with `bridges/ae/bae-export.jsx` (which
//! brings over more). File ▸ Import ▸ File… and dropped files route both here
//! too, as AE imports a project dropped on it. The `ae.import` command does
//! the import (one undo step); the report of what did not come over is
//! worked out from the same file on a background thread and shown when it is
//! ready, so the UI never waits for it.

use std::path::Path;
use std::sync::mpsc;

use bae_interop_ae::{EntryKind, ImportReport};
use bae_model::{PrimPath, Value};
use bae_ui::PanelContext;
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::tr;
use serde_json::json;

use super::Dialog;

/// The report being worked out (kept with the app's dialogs).
pub(crate) type Pending = mpsc::Receiver<Result<ImportReport, String>>;

/// Asks for the project and imports it.
pub(crate) fn import(cx: &mut PanelContext<'_>) {
    let request = OpenRequest {
        title: tr("Import AE Project").to_owned(),
        filters: vec![
            (
                tr("After Effects Project").to_owned(),
                vec![
                    bae_interop_ae::AEP_EXTENSION.to_owned(),
                    bae_interop_ae::EXTENSION.to_owned(),
                ],
            ),
            (
                tr("BAE Interchange File").to_owned(),
                vec![bae_interop_ae::EXTENSION.to_owned()],
            ),
        ],
        multiple: false,
        folders: false,
    };
    if let Some(file) = SharedFilePicker::open(cx.resources, &request)
        .into_iter()
        .next()
    {
        import_path(cx, &file);
    }
}

/// Imports the AE project at `file` (see [`bae_interop_ae::is_project_file`]).
pub(crate) fn import_path(cx: &mut PanelContext<'_>, file: &Path) {
    let file = file.to_owned();
    let project_dir = project_dir(cx);
    let mut params = json!({ "file": file });
    if let Some(dir) = &project_dir {
        params["project_dir"] = json!(dir);
    }
    cx.invoke_with("ae.import", params);

    // The report, off the UI thread.
    let project = PrimPath::new("/project").expect("valid");
    let of_project = |a: &&str| {
        let v = cx.stage.prim(&project)?.value(a)?.clone();
        Some(((*a).to_owned(), v))
    };
    // (An empty one takes the AE project's.)
    let settings: Option<Vec<(String, Value)>> = (!bae_interop_ae::is_empty_project(cx.stage))
        .then(|| {
            let compared = bae_interop_ae::COMPARED_SETTINGS.iter();
            compared.filter_map(of_project).collect()
        });
    let defs = crate::effects::registries(cx.resources).map(|r| r.defs);
    let (tx, rx) = mpsc::channel();
    let dialogs = super::shared(cx.resources);
    dialogs.lock().ae_report = Some(rx);
    let spawned = std::thread::Builder::new()
        .name("bae-ae-import-report".into())
        .spawn(move || {
            let lookup = |m: &str| {
                defs.as_ref()?
                    .snapshot()
                    .iter()
                    .find(|e| e.item().match_name == m)
                    .map(|e| (**e.item()).clone())
            };
            let report = bae_interop_ae::preview_import(&file, &lookup, settings.as_deref())
                .map_err(|e| e.to_string());
            let _ = tx.send(report);
            bae_gpu::warm_up::request_redraw();
        });
    if spawned.is_err() {
        dialogs.lock().ae_report = None;
    }
}

/// The folder the project is saved in: footage paths are also written
/// relative to it.
pub(super) fn project_dir(cx: &PanelContext<'_>) -> Option<std::path::PathBuf> {
    let file = cx.resources.get::<bae_ui::files::ProjectFile>()?.get()?;
    let packaged = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("baez"));
    if packaged {
        file.parent().map(Path::to_owned)
    } else {
        Some(file)
    }
}

/// BAE's effect definitions by AE matchName, for reading an AE project off
/// the UI thread, and for writing one. Resolve a missing name from the
/// installed AE plug-ins before deciding whether to keep a placeholder, or
/// that its parameters cannot be written: they may not have been read yet.
pub fn ae_effect_lookup(
    resources: &bae_app::Resources,
) -> impl Fn(&str) -> Option<bae_model::effect::EffectDef> + Send + 'static {
    let effects = crate::effects::registries(resources);
    let pending = resources.get::<bae_app::PendingRegistrations>().cloned();
    let pending = pending.or_else(bae_app::PendingRegistrations::published);
    move |name| {
        let effects = effects.as_ref()?;
        let def = effects.def(name).or_else(|| {
            let known = bae_model::effect::registered_name(name);
            pending.as_ref()?.resolve(known);
            effects.def(name)
        })?;
        Some((*def).clone())
    }
}

/// How many missing effects AE names before "…" ("等").
const NAMED_EFFECTS: usize = 5;

/// AE's warnings when a project opens with footage or effects missing
/// (`$$$/AE/Egg/Dialog/Progress/ProjectLoad/…`, `$$$/AE/BEE/LStr/0273–0290`).
fn open_warnings(report: &ImportReport) -> Option<String> {
    let files: Vec<&str> = report
        .of(EntryKind::Footage)
        .map(|e| e.what.as_str())
        .collect();
    let mut effects: Vec<&str> = Vec::new();
    for e in report.of(EntryKind::Effect) {
        if !effects.contains(&e.what.as_str()) {
            effects.push(&e.what);
        }
    }
    if files.is_empty() && effects.is_empty() {
        return None;
    }
    let mut lines = vec![tr(super::missing_footage::WARNINGS).to_owned()];
    if !files.is_empty() {
        lines.push(super::missing_footage::text(&files));
    }
    if !effects.is_empty() {
        let key = match (effects.len(), effects.len() > NAMED_EFFECTS) {
            (1, _) => {
                "This project contains {n} reference to a missing effect. Please install the following effect to restore this reference. ({names})"
            }
            (_, false) => {
                "This project contains {n} references to missing effects. Please install the following effects to restore these references. ({names})"
            }
            (_, true) => {
                "This project contains {n} references to missing effects. Please install the following effects to restore these references. ({names}, …)"
            }
        };
        let names: Vec<&str> = effects.iter().take(NAMED_EFFECTS).copied().collect();
        lines.push(
            tr(key)
                .replace("{n}", &effects.len().to_string())
                .replace("{names}", &names.join(", ")),
        );
    }
    Some(lines.join("\n\n"))
}

impl super::SharedDialogs {
    /// After File ▸ Open Project read an After Effects project: AE's
    /// warnings about missing footage and effects, then the report of what
    /// did not map, when there is any (missing fonts come from the font check
    /// every opened project gets).
    pub fn ae_project_opened(&self, report: ImportReport) {
        let mut d = self.lock();
        if d.open.is_none()
            && let Some(message) = open_warnings(&report)
        {
            d.open = Some(Dialog::Alert {
                title: tr("Open Project").to_owned(),
                message,
            });
        }
        let more = [EntryKind::Property, EntryKind::Export, EntryKind::Setting]
            .into_iter()
            .any(|k| report.of(k).next().is_some());
        if more {
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(Ok(report));
            d.ae_report = Some(rx);
        }
    }
}

/// The report dialog once the report is ready (the dialogs check every frame).
pub(super) fn ready(pending: &mut Option<Pending>) -> Option<Dialog> {
    let result = pending.as_ref()?.try_recv();
    match result {
        Ok(report) => {
            pending.take();
            Some(match report {
                Ok(report) => Dialog::AeImportReport(Box::new(report)),
                Err(message) => Dialog::Alert {
                    title: tr("Import AE Project").to_owned(),
                    message,
                },
            })
        }
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => {
            pending.take();
            None
        }
    }
}

/// Section titles, in the report's order (`timeline`: of an editing
/// application's project, not of After Effects').
fn section(kind: EntryKind, timeline: bool) -> &'static str {
    match kind {
        EntryKind::Export if timeline => "Not brought over",
        EntryKind::Footage => "Footage not found",
        EntryKind::Effect => "Effects BAE does not have (kept as placeholders)",
        EntryKind::Property => "Properties and values",
        EntryKind::Export => "Not brought over from After Effects",
        EntryKind::Setting => "Project settings not applied",
    }
}

/// The plain-text report (also what Copy puts on the clipboard).
pub fn text(report: &ImportReport) -> String {
    let c = &report.counts;
    // Opened (File ▸ Open Project): the items are at the root, no folder.
    let summary = if report.folder.is_root() {
        "{comps} comps, {layers} layers, {keys} keyframes, {expressions} expressions and {effects} effects opened."
    } else {
        "{comps} comps, {layers} layers, {keys} keyframes, {expressions} expressions and {effects} effects imported into “{folder}”."
    };
    let mut out = tr(summary)
        .replace("{comps}", &c.comps.to_string())
        .replace("{layers}", &c.layers.to_string())
        .replace("{keys}", &c.keyframes.to_string())
        .replace("{expressions}", &c.expressions.to_string())
        .replace("{effects}", &c.effects.to_string())
        .replace("{folder}", report.folder.name());
    if report.is_clean() {
        out.push_str("\n\n");
        out.push_str(tr(if report.timeline {
            "Everything in the project came over."
        } else {
            "Everything in the After Effects project came over."
        }));
        return out;
    }
    for kind in [
        EntryKind::Footage,
        EntryKind::Effect,
        EntryKind::Property,
        EntryKind::Export,
        EntryKind::Setting,
    ] {
        let mut entries = report.of(kind).peekable();
        if entries.peek().is_none() {
            continue;
        }
        out.push_str("\n\n");
        out.push_str(tr(section(kind, report.timeline)));
        for e in entries {
            out.push_str("\n• ");
            if !e.location.is_empty() {
                out.push_str(&e.location);
                out.push_str(" — ");
            }
            out.push_str(&e.what);
            out.push_str(": ");
            out.push_str(tr(&e.detail));
        }
    }
    out
}

/// Draws the report; returns whether it stays open.
pub(super) fn ui(ctx: &egui::Context, report: &ImportReport) -> bool {
    use bae_ui::dialog::{self, Outcome};
    let id = egui::Id::new("bae-ui-motion.ae-import-report");
    let body = text(report);
    let title = if report.folder.is_root() {
        "Open Project"
    } else if report.timeline {
        "Import Project"
    } else {
        "Import AE Project"
    };
    let shown = dialog::window(ctx, id, tr(title), |ui| {
        ui.set_max_width(560.0);
        egui::ScrollArea::vertical()
            .max_height((ctx.content_rect().height() - 140.0).clamp(80.0, 480.0))
            .show(ui, |ui| ui.label(&body));
        ui.add_space(8.0);
        let mut ok = false;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 24.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let b = egui::Button::new(tr("OK")).min_size(egui::vec2(72.0, 22.0));
                ok = ui.add(b).clicked();
                if !report.is_clean() {
                    let copy = egui::Button::new(tr("Copy")).min_size(egui::vec2(72.0, 22.0));
                    if ui.add(copy).clicked() {
                        ui.ctx().copy_text(body.clone());
                    }
                }
            },
        );
        // Enter and Esc both close it.
        ok || dialog::keys(ui.ctx(), true) != Outcome::None
    });
    match shown {
        Some(done) => !done,
        None => !dialog::closed_by_title_bar(ctx, id),
    }
}

/// Chinese strings (AE's Simplified Chinese terms).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Import AE Project", "导入 AE 工程"),
    ("Open Project", "打开项目"),
    (
        "{comps} comps, {layers} layers, {keys} keyframes, {expressions} expressions and {effects} effects opened.",
        "已打开 {comps} 个合成、{layers} 个图层、{keys} 个关键帧、{expressions} 个表达式和 {effects} 个效果。",
    ),
    (
        "This project contains {n} reference to a missing effect. Please install the following effect to restore this reference. ({names})",
        "此项目包含 {n} 个丢失效果的参考。请安装以下效果以恢复此参考。({names})",
    ),
    (
        "This project contains {n} references to missing effects. Please install the following effects to restore these references. ({names})",
        "此项目包含 {n} 个丢失效果的参考。请安装以下效果以恢复这些参考。({names})",
    ),
    (
        "This project contains {n} references to missing effects. Please install the following effects to restore these references. ({names}, …)",
        "此项目包含 {n} 个丢失效果的参考。请安装以下效果以恢复这些参考。（{names} 等）",
    ),
    ("BAE Interchange File", "BAE 交换文件"),
    ("After Effects Project", "After Effects 项目"),
    (
        "not read from .aep files yet: export the project with the BAE script to bring it over",
        "暂时不能从 .aep 文件读取：用 BAE 导出脚本导出项目即可带过来",
    ),
    ("a blend mode BAE does not know", "BAE 不认识的混合模式"),
    (
        "gradient midpoints other than 50% are not kept: BAE blends the stops evenly",
        "不是 50% 的渐变中点没有保留：BAE 在色标之间均匀过渡",
    ),
    (
        "keyframes stored in a way BAE cannot read yet",
        "关键帧的存储方式 BAE 暂时读不了",
    ),
    ("footage whose source could not be read", "读不出来源的素材"),
    ("Footage not found", "找不到的素材"),
    (
        "Effects BAE does not have (kept as placeholders)",
        "BAE 没有的效果（保留为占位）",
    ),
    ("Properties and values", "属性和值"),
    (
        "Not brought over from After Effects",
        "没有从 After Effects 带过来的内容",
    ),
    ("Project settings not applied", "没有应用的工程设置"),
    (
        "{comps} comps, {layers} layers, {keys} keyframes, {expressions} expressions and {effects} effects imported into “{folder}”.",
        "已导入 {comps} 个合成、{layers} 个图层、{keys} 个关键帧、{expressions} 个表达式和 {effects} 个效果，放在“{folder}”里。",
    ),
    (
        "Everything in the After Effects project came over.",
        "After Effects 工程的内容已全部导入。",
    ),
    (
        "not available in BAE: kept as a placeholder with its settings",
        "BAE 里没有这个效果：保留为占位，设置都在",
    ),
    (
        "animated in AE; kept, but BAE does not use it yet",
        "在 AE 里有动画；已保留，但 BAE 暂时不使用",
    ),
    (
        "keyframes dropped: BAE cannot animate this setting (the first value is used)",
        "关键帧没有导入：BAE 不能给这个设置做动画（用第一个值）",
    ),
    (
        "BAE does not come with this LUT: load its file in the effect to see it (kept for AE)",
        "BAE 不带这个 LUT：在效果里加载它的文件才看得到（已为 AE 保留）",
    ),
    (
        "value BAE does not support; kept as AE data",
        "BAE 不支持这个值；作为 AE 数据保留",
    ),
    (
        "color profile BAE does not have: the project's working space is used",
        "BAE 没有这个颜色配置文件：改用项目工作空间",
    ),
    (
        "text animator property BAE does not apply yet: kept as AE data",
        "BAE 暂时不应用的文字动画器属性：作为 AE 数据保留",
    ),
    (
        "file not found: imported as missing footage (File ▸ Replace Footage relinks it)",
        "找不到文件：作为缺失素材导入（文件 ▸ 替换素材 可以重新链接）",
    ),
    (
        "gradient colors could not be read in AE (BAE uses its default)",
        "AE 里读不到渐变颜色（BAE 用默认值）",
    ),
    (
        "AE does not let scripts read this value (curves, levels…)",
        "AE 不允许脚本读取这个值（曲线、色阶等）",
    ),
    ("property path too long to export", "属性路径太长，没有导出"),
    (
        "the expression had an error in AE",
        "这个表达式在 AE 里有错误",
    ),
    (
        "the footage was missing in AE",
        "这个素材在 AE 里就是缺失的",
    ),
    ("collecting the file failed in AE", "在 AE 里收集文件失败"),
    ("AE could not read this property", "AE 读不出这个属性"),
    (
        "AE reported an invalid number (written as 0)",
        "AE 给出了无效数值（写成了 0）",
    ),
    ("an AE setting BAE does not know", "BAE 不认识的 AE 设置"),
    ("a value type AE does not document", "AE 没有说明的值类型"),
];

#[test]
fn open_project_resolves_an_installed_effect_before_the_scan_finishes() {
    use crate::effects::EffectRegistries;
    use bae_app::{Owner, PendingRegistrations, Resources};
    use bae_render::effect::registry_id;

    let mut resources = Resources::default();
    let effects = EffectRegistries {
        defs: Default::default(),
        infos: Default::default(),
    };
    let (pending, scanner) = PendingRegistrations::start();
    resources.insert(pending);
    resources.insert(effects.clone());
    let lookup = ae_effect_lookup(&resources);
    let name = "Example Plug-in";
    let read: Box<dyn FnOnce() + Send> = Box::new(move || {
        assert!(lookup("Missing").is_none());
        assert_eq!(lookup(name).unwrap().match_name, name);
    });
    let register = move || {
        let def =
            serde_json::from_value(json!({"match_name": name, "name": name, "params":[]})).unwrap();
        effects
            .defs
            .register(Owner::plugin("test"), registry_id(name).into_owned(), def)
            .unwrap();
    };
    // The reader runs while the normal scan is still on its first file.
    scanner.run([
        (vec!["Unrelated".into()], read),
        (vec![name.into()], Box::new(register)),
    ]);
}
