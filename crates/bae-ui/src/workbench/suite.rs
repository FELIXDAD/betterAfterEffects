//! The preview keeps the document, history and every craft alive for the lifetime of the window.
mod animation;
pub mod caption;
pub mod input;
pub mod leonardo;
mod switcher;
mod toolbar;
pub(super) mod transfer;
pub use transfer::{file_target, select_for_copy, target_details};

pub type Prepare = Box<dyn FnOnce() -> Result<serde_json::Value, String> + Send>;
pub struct SourceMonitor(pub Box<dyn Fn(&PrimPath) + Send + Sync>);
use super::*;
use crate::Node;
pub(crate) use animation::Painted;
pub use animation::{Source, canvas, mark};
use bae_model::{PrimPath, Time};
use serde_json::json;
use std::path::{Path, PathBuf};

pub struct Suite {
    pub import: fn(&Resources, PathBuf),
    pub prepare: fn(&Resources, Vec<PathBuf>, serde_json::Value),
    pub reduce_motion: bool,
    pub viewport: fn(&Context, &mut PanelContext<'_>, &str, bool),
}
pub const FACES: [(&str, &str, &str); 6] = [
    ("motion", "BetterEffects", "bae"),
    ("draw", "BetterArtboard", "bai"),
    ("edit", "BetterProduction", "bpr"),
    ("photo", "BetterPhotoStudio", "bps"),
    ("leonardo", "BetterLeonardo", "brp"),
    ("blend", "BetterBlend", "bblend"),
];

// The native app menu and the document title are outside egui. The process
// has one main project window; its identity changes, its data directory never does.
static ACTIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn active_face() -> (&'static str, &'static str, &'static str) {
    FACES[ACTIVE.load(std::sync::atomic::Ordering::Relaxed)]
}
pub fn face_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "ai" | "bai" => "draw",
        "psd" | "psb" | "bps" => "photo",
        "prproj" | "bpr" => "edit",
        "brp" | "otio" | "xml" => "leonardo",
        "bblend" | "blend" | "glb" | "gltf" | "fbx" | "obj" => "blend",
        _ => "motion",
    }
}

pub fn install(app: &mut bae_app::AppBuilder, suite: Suite) {
    app.insert_resource(suite);
    crate::i18n::register(&[
        (
            "Drop on a composition, video track or source monitor",
            "请放到合成、视频轨道或源监视器",
        ),
        ("This track cannot accept video", "该轨道不能放视频"),
        ("This layer is locked", "图层已锁定"),
        (
            "This layer has no source to replace",
            "此图层没有可替换的来源",
        ),
        ("This panel cannot accept files", "这个面板不能接收文件"),
        ("No project", "未打开项目"),
        ("Replace layer source", "替换图层来源"),
    ]);
    leonardo::translations();
    crate::i18n::register(&[
        ("Switch application ⌘⌥1–6", "切换到其他软件 ⌘⌥1–6"),
        (
            "Switch application Ctrl+Alt+1–6",
            "切换到其他软件 Ctrl+Alt+1–6",
        ),
        ("Untitled", "未命名"),
        ("Demo", "演示"),
        ("Maximize", "最大化"),
        ("Restore", "还原"),
        ("Essentials", "基本功能"),
        ("Share", "共享"),
        ("Search panels", "搜索面板"),
        ("No matching panels", "没有匹配的面板"),
        ("Workspace", "工作区"),
        ("Export", "导出"),
        ("Edit workspace", "编辑"),
        ("Preview 2027-01-03", "预览版 2027-01-03"),
        ("BAI Document", "矢量文档"),
        ("BPS Document", "图像文档"),
        ("Not implemented yet.", "还没做。"),
        (
            "Not implemented yet. Export FCP XML or OTIO.",
            "还没做。请从达芬奇导出 FCP XML 或 OTIO。",
        ),
        ("Photo page", "照片"),
        ("Cut page", "快编"),
        ("Edit page", "剪辑"),
        ("Color page", "调色"),
        ("Deliver", "交付"),
        ("Media page", "媒体"),
        ("AE layout", "像 AE"),
        ("Blender layout", "Blender 界面"),
        ("Layout", "布局"),
        ("Modeling", "建模"),
        ("Sculpting", "雕刻"),
        ("UV Editing", "UV 编辑"),
        ("Shading", "着色方式"),
        ("Texture Paint", "纹理绘制"),
        ("Geometry Nodes", "几何节点"),
        ("Scripting", "脚本"),
        ("Compositing workspace", "合成处理"),
        ("Animation", "动画"),
        ("Rendering", "渲染"),
        ("Compositing", "合成"),
        ("Scene objects", "物体"),
        ("Object properties", "属性"),
        ("Color nodes", "节点"),
        ("Color wheels", "色轮"),
        ("Stills", "静帧库"),
        ("Clips", "片段"),
    ]);
    let tabs = Node::tabs;
    let row = Node::row;
    let col = Node::column;
    let mut add = |id: &str, title: &str, craft: &str, keymap: &str, root| {
        app.register(
            id,
            WorkspacePreset::new(title, keymap, root)
                .craft(craft)
                .order(100),
        )
        .expect("unique suite workspace");
    };
    add(
        "leonardo",
        "BetterLeonardo",
        "edit",
        "pr",
        col(vec![
            (
                55.,
                row(vec![
                    (20., tabs(&["grade.pool", "edit_effects"])),
                    (29., tabs(&["edit_source"])),
                    (29., tabs(&["edit_program"])),
                    (22., tabs(&["edit_effect_controls"])),
                ]),
            ),
            (
                45.,
                row(vec![
                    (94., tabs(&["edit_timeline"])),
                    (6., tabs(&["edit_meters"])),
                ]),
            ),
        ]),
    );
    add(
        "leonardo_color",
        "Color page",
        "edit",
        "pr",
        col(vec![
            (
                393.,
                row(vec![
                    (552., tabs(&["grade.stills", "grade.pool"])),
                    (622., tabs(&["edit_program"])),
                    (552., tabs(&["grade.nodes", "edit_effects"])),
                ]),
            ),
            (232., tabs(&["grade.clips"])),
            (
                295.,
                row(vec![
                    (44., tabs(&["grade.wheels"])),
                    (26., tabs(&["grade.curves"])),
                    (30., tabs(&["grade.scopes"])),
                ]),
            ),
        ]),
    );
    add(
        "leonardo_deliver",
        "Deliver",
        "edit",
        "pr",
        row(vec![
            (34., tabs(&["pr.export"])),
            (
                66.,
                col(vec![
                    (65., tabs(&["edit_program"])),
                    (35., tabs(&["edit_timeline"])),
                ]),
            ),
        ]),
    );
    add(
        "blend",
        "BetterBlend",
        "motion",
        "ae",
        col(vec![
            (
                68.,
                row(vec![
                    (19., tabs(&["blend.objects", "project"])),
                    (57., tabs(&["composition"])),
                    (
                        24.,
                        tabs(&["blend.properties", "effect_controls", "effects"]),
                    ),
                ]),
            ),
            (32., tabs(&["timeline"])),
        ]),
    );
    add(
        "blender",
        "Blender layout",
        "motion",
        "ae",
        row(vec![
            (
                84.5,
                col(vec![
                    (92., tabs(&["composition"])),
                    (8., tabs(&["timeline"])),
                ]),
            ),
            (
                15.5,
                col(vec![
                    (34., tabs(&["blend.objects"])),
                    (66., tabs(&["blend.properties"])),
                ]),
            ),
        ]),
    );
}

#[derive(Default)]
pub(super) struct Navigator {
    animation: animation::Transition,
    chooser: Option<switcher::Chooser>,
    hover: Option<(usize, f64)>,
    trail: Vec<Parent>,
    copied: Vec<PrimPath>,
    last: [Option<String>; 6],
    origin: Option<(animation::Anchor, bool)>,
    // Only the supplied walkthrough has first-visit bookmarks.
    tutorial: [Option<PrimPath>; 2],
}
struct Parent {
    workspace: String,
    title: String,
    selected: Option<PrimPath>,
    clip: Option<PrimPath>,
    anchor: animation::Anchor,
}

#[derive(Deserialize)]
struct Entry {
    path: PrimPath,
    face: String,
    layer: Option<PrimPath>,
    clip: Option<PrimPath>,
    time: Option<Time>,
    #[serde(default)]
    source: Source,
    rect: [f32; 4],
}

pub fn workspace(ctx: &Context) -> Option<String> {
    ctx.data(|d| d.get_temp(egui::Id::new("suite.workspace")))
}
pub fn enabled(ctx: &Context) -> bool {
    workspace(ctx).is_some()
}
/// The editing workspace for a live still, including a subtree of its artwork.
pub fn document_face(stage: &Stage, item: &PrimPath) -> Option<&'static str> {
    let v = stage.prim(item)?;
    if bae_model::document::is_art(&v) {
        Some("draw")
    } else {
        bae_model::document::is_still(&v).then_some("photo")
    }
}

pub fn bounds(r: Rect) -> [f32; 4] {
    [r.left(), r.top(), r.right(), r.bottom()]
}

impl Workbench {
    pub(super) fn suite_index(&self) -> usize {
        match self.active.as_str() {
            "blend" | "blender" => 5,
            "leonardo" | "leonardo_color" | "leonardo_deliver" => 4,
            _ => FACES
                .iter()
                .position(|f| f.0 == self.craft_id())
                .unwrap_or(0),
        }
    }

    pub fn suite_open(&mut self, path: Option<&Path>) {
        if let Some(nav) = &mut self.suite {
            nav.trail.clear();
            nav.tutorial = Default::default();
            nav.copied.clear();
            nav.origin = None;
            if let Some(path) = path {
                self.switch_workspace(face_for(path));
            }
        }
    }

    pub fn walkthrough(&mut self, target: &str, intro: PrimPath, cube: PrimPath) {
        if let Some(nav) = &mut self.suite {
            nav.tutorial = if target == "blend" {
                [Some(intro), None]
            } else {
                [None, Some(cube)]
            };
            nav.last[4] = Some("leonardo_color".into());
            self.switch_workspace(target);
        }
    }

    pub(super) fn publish_face(&self) {
        if self.suite.is_some() {
            ACTIVE.store(self.suite_index(), std::sync::atomic::Ordering::Relaxed);
        }
    }
    pub(super) fn remember_face(&mut self) {
        if self.suite.is_none() {
            return;
        }
        let index = self.suite_index();
        let active = self.active.clone();
        if let Some(nav) = &mut self.suite {
            nav.last[index] = Some(active);
        }
    }
    fn choose(&mut self, index: usize) {
        let Some(nav) = &self.suite else { return };
        let id = nav.last[index]
            .clone()
            .unwrap_or_else(|| FACES[index].0.into());
        self.switch_workspace(&id);
    }

    fn suite_title(&self, stage: &Stage) -> String {
        let name = self.craft().and_then(|c| c.selection().open).map(|p| {
            stage
                .prim(&p)
                .and_then(|v| v.value("name"))
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| p.name().to_owned())
        });
        name.unwrap_or_else(|| FACES[self.suite_index()].1.into())
    }

    pub(super) fn enter(&mut self, inv: &Invocation, stage: &Stage) {
        let Ok(e) = serde_json::from_value::<Entry>(inv.params.clone()) else {
            self.unfinished();
            return;
        };
        let [l, t, r, b] = e.rect;
        let rect = Rect::from_min_max(pos2(l, t), pos2(r, b));
        let selected = e.layer.or_else(|| e.clip.clone());
        let anchor = animation::Anchor {
            source: e.source,
            path: selected.clone().unwrap_or_else(|| e.path.clone()),
            rect,
        };
        let parent = Parent {
            workspace: self.active.clone(),
            title: self.suite_title(stage),
            selected,
            clip: e.clip,
            anchor: anchor.clone(),
        };
        let Some(preset) = self.preset(&e.face) else {
            self.unfinished();
            return;
        };
        if !self
            .crafts
            .get(&preset.craft)
            .is_some_and(|c| c.show(stage, &e.path, e.time))
        {
            self.unfinished();
            return;
        }
        let nav = self.suite.as_mut().unwrap();
        if e.face == "blend" || e.face == "motion" {
            nav.tutorial = Default::default();
        }
        nav.trail.push(parent);
        nav.origin = Some((anchor, false));
        self.switch_workspace(&e.face);
    }
    fn back(&mut self, stage: &Stage, index: usize) {
        while let Some(nav) = &mut self.suite {
            if nav.trail.len() <= index {
                break;
            }
            let parent = nav.trail.pop().unwrap();
            nav.origin = Some((parent.anchor, true));
            let time = self.crafts.get("motion").and_then(|c| c.selection().time);
            self.switch_workspace(&parent.workspace);
            if let (Some(craft), Some(p)) = (self.craft(), parent.selected) {
                let t = parent
                    .clip
                    .as_ref()
                    .and_then(|clip| craft.sequence_time(stage, clip, time?));
                craft.show(stage, &p, t);
            }
        }
    }

    fn unfinished(&mut self) {
        self.requests.invocations.push(Invocation::with_params(
            ids::NOTICE,
            json!({"text":tr("Not implemented yet.")}),
        ));
    }
    pub(super) fn suite_keys(&mut self, ctx: &Context, stage: &Stage) {
        let Some(nav) = &mut self.suite else {
            return;
        };
        if ctx.text_edit_focused() {
            if ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Copy | egui::Event::Cut))
            }) {
                nav.copied.clear();
            }
            return;
        }
        let face = self.suite_index();
        if matches!(face, 0 | 5)
            && let Some(path) = self.suite.as_mut().unwrap().tutorial[usize::from(face == 5)].take()
            && let Some(craft) = self.craft()
        {
            craft.show(stage, &path, Some(Time::from_seconds(2.16)));
        }
        self.clipboard(ctx, stage);
        if let Some(index) = input::destination(ctx) {
            self.suite.as_mut().unwrap().chooser = None;
            self.choose(index);
            return;
        }
        if self.chooser_key(ctx) {
            return;
        }
        let nav = self.suite.as_ref().unwrap();
        let depth = nav.trail.len();
        if ctx.egui_is_using_pointer()
            || ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("blend.transform")))
                .unwrap_or_default()
        {
            return;
        }
        let escape = |i: &mut egui::InputState| i.consume_key(egui::Modifiers::NONE, Key::Escape);
        if let Some(id) = nav.animation.previous_workspace()
            && ctx.input_mut(escape)
        {
            let previous = id.to_owned();
            self.switch_workspace(&previous);
            return;
        }
        if depth == 0 {
            return;
        }
        let up = if cfg!(target_os = "macos") {
            egui::Modifiers::COMMAND
        } else {
            egui::Modifiers::ALT
        };
        if ctx.input_mut(|i| i.consume_key(up, Key::ArrowUp)) {
            self.back(stage, depth - 1);
        } else if ctx.input_mut(escape) {
            if !nav.animation.opening()
                && nav.trail[depth - 1].clip.is_none()
                && let Some(c) = self.craft()
                // Photo always restores its one active layer after deselection.
                && c.selection().parts.len() > usize::from(self.craft_id() == "photo")
            {
                c.clear_selection();
            } else {
                self.back(stage, depth - 1);
            }
        }
    }

    pub(super) fn suite_bar(
        &mut self,
        ui: &mut Ui,
        stage: &Stage,
        rect: Rect,
        switch_in_caption: bool,
    ) -> Rect {
        ui.painter().rect_filled(rect, 0., color::PANEL);
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8., 0.)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let index = self.suite_index();
        let depth = self.suite.as_ref().unwrap().trail.len();
        let mut back = None;
        if bar.add_enabled(depth > 0, egui::Button::new("←")).clicked() {
            back = Some(depth - 1);
        }
        for (i, p) in self.suite.as_ref().unwrap().trail.iter().enumerate() {
            if bar.link(&p.title).clicked() {
                back = Some(i);
            }
            bar.label("›");
        }
        bar.strong(self.suite_title(stage));
        bar.separator();
        for (name, id) in [
            ("Open Project", ids::OPEN_PROJECT),
            ("Save As", ids::SAVE_AS),
        ] {
            if bar.button(tr(name)).clicked() {
                self.requests.invocations.push(Invocation::new(id));
            }
        }
        if index == 2 && bar.button(tr("Color page")).clicked() {
            self.switch_workspace("leonardo_color");
        }
        let mut center = bar.available_rect_before_wrap();
        if !switch_in_caption {
            bar.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(if index == 5 { 104. } else { 38. });
                if index == 5 {
                    self.layout_controls(ui, rect);
                }
                center.max.x = ui.available_rect_before_wrap().right();
            });
        }
        if matches!(index, 1..=3) && center.width() > 160. {
            center.max.x = self.application_tools(ui, center, index);
        }
        if let Some(i) = back {
            self.back(stage, i);
        }
        center
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn suite_suffixes() {
        for (face, _, ext) in super::FACES {
            assert_eq!(
                super::face_for(std::path::Path::new(&format!(
                    "Shot.{}",
                    ext.to_ascii_uppercase()
                ))),
                face
            );
        }
    }
}
