//! Renderer for one use of a 3D composition in a timeline.
use bae_model::{PrimPath, Stage, Value};
use bae_motion::query;
use bae_render::cycles;
use bae_ui::{PanelContext, tr};
use egui::Ui;
use serde_json::json;

pub const FALLBACK: &str = "Cycles is not installed. Using the default renderer.";
pub const ZH: &[(&str, &str)] = &[
    ("3D Renderer", "三维渲染器"),
    ("Default renderer", "默认渲染器"),
    (FALLBACK, "未安装 Cycles，已使用默认渲染器。"),
];

fn source(stage: &Stage, path: &PrimPath) -> Option<PrimPath> {
    let comp = stage.prim(path)?.value("source")?.as_prim_ref()?;
    let root = stage.prim(comp)?;
    (root.value("cycles:enabled").is_some()
        || query::comp_layers(stage, comp).iter().any(|p| {
            if query::layer_kind(stage, p).as_deref() == Some("mesh") {
                return true;
            }
            let asset = stage.prim(p).and_then(|v| v.value("source")?.as_prim_ref());
            asset.and_then(|a| stage.prim(a)?.value("kind")?.as_str()) == Some("model")
        }))
    .then(|| comp.clone())
}

/// Returns true for a scene clip, so a linked audio clip gets no extra menu.
pub fn menu(ui: &mut Ui, cx: &mut PanelContext<'_>, path: &PrimPath) -> bool {
    let Some(comp) = source(cx.stage, path) else {
        return false;
    };
    let on = cycles::selected(cx.stage, &comp, Some(path));
    ui.menu_button(tr("3D Renderer"), |ui| {
        for (value, label) in [(false, tr("Default renderer")), (true, "Cycles")] {
            if ui.selectable_label(on == value, label).clicked() {
                cx.invoke_with(
                    "attr.set",
                    json!({"path":path,"attr":"cycles:enabled","value":Value::Bool(value)}),
                );
                ui.close();
            }
        }
        if cycles::program().is_none() {
            ui.weak(tr(FALLBACK));
        }
    });
    ui.separator();
    true
}

pub fn notice(painter: &egui::Painter, rect: egui::Rect) {
    let label = painter.layout_no_wrap(
        tr(FALLBACK).to_owned(),
        egui::FontId::proportional(12.),
        egui::Color32::WHITE,
    );
    let at = rect.left_bottom() + egui::vec2(12., -label.size().y - 12.);
    painter.rect_filled(
        egui::Rect::from_min_size(at, label.size()).expand(4.),
        3.,
        egui::Color32::from_black_alpha(170),
    );
    painter.galley(at, label, egui::Color32::WHITE);
}
