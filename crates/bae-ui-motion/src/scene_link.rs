//! Context menus for editable links from an overlay to a scene.
use crate::{common, session::SharedSession};
use bae_model::PrimPath;
use bae_motion::{query, scene_link};
use bae_ui::{PanelContext, tr};
use egui::Ui;
use serde_json::json;

pub(crate) const ZH: &[(&str, &str)] = &[
    ("Bring in Scene Camera", "放入它的摄像机"),
    ("Place Tracking Point", "放置跟踪点"),
    ("Follow This Point", "跟随这个点"),
];

pub(crate) fn layer_menu(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    layer: &PrimPath,
) {
    if let Some(comp) = query::precomp_source(cx.stage, layer)
        && query::comp_layers(cx.stage, &comp)
            .iter()
            .any(|p| query::layer_kind(cx.stage, p).as_deref() == Some("camera"))
    {
        if ui.button(tr("Bring in Scene Camera")).clicked() {
            cx.invoke_with(
                "scene.link_camera",
                json!({"scene":layer,"time":session.lock().active_time()}),
            );
            ui.close();
        }
        ui.separator();
    }
    let Some(outer) = query::owning_comp(cx.stage, layer) else {
        return;
    };
    if query::is_locked(cx.stage, layer)
        || cx
            .stage
            .prim(layer)
            .and_then(|v| v.value("three_d")?.as_bool())
            .unwrap_or(false)
        || matches!(
            query::layer_kind(cx.stage, layer).as_deref(),
            Some("camera" | "light" | "audio")
        )
    {
        return;
    }
    let mut pins = Vec::new();
    for scene in query::comp_layers(cx.stage, &outer) {
        if &scene == layer {
            continue;
        }
        let Some(inner) = query::precomp_source(cx.stage, &scene) else {
            continue;
        };
        for point in query::comp_layers(cx.stage, &inner) {
            if scene_link::is_pin(cx.stage, &point) {
                let name = format!(
                    "{} · {}",
                    query::display_name_of(cx.stage, &scene),
                    query::display_name_of(cx.stage, &point)
                );
                pins.push((name, scene.clone(), point));
            }
        }
    }
    if !pins.is_empty() {
        common::submenu(ui, tr("Follow This Point"), &mut |ui| {
            for (name, scene, point) in &pins {
                if ui.button(name.as_str()).clicked() {
                    cx.invoke_with(
                        "scene.follow_point",
                        json!({"layer":layer,"scene":scene,"point":point}),
                    );
                    ui.close();
                }
            }
        });
        ui.separator();
    }
}
