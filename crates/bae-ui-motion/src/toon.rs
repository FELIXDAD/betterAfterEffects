//! The same layer material is editable in either viewport layout.
//! Commands carry sparse keys, never GPU data or absolute file names.
use bae_model::{PrimPath, Time};
use bae_motion::query;
use bae_render::toon::{ATTR, Palette, rgb};
use bae_ui::{PanelContext, tr};
use egui::{DragValue, Ui};
use serde_json::{Value as Json, json};
use std::ops::RangeInclusive;

pub(crate) fn register() {
    bae_ui::i18n::register(&[
        ("Cel shading", "卡通 · 平涂"),
        ("All materials", "全部材质"),
        ("Paint color", "车漆颜色"),
        ("Roof color", "车顶颜色"),
        ("Cel bands", "明暗阶数"),
        ("Threshold", "分界"),
        ("Transition width", "过渡宽度"),
        ("Cel highlight", "高光"),
        ("Rim light", "边缘光"),
        ("Outer contour", "外轮廓"),
        ("Sharp edges", "折边"),
        ("Material boundaries", "材质交界"),
        ("Crease angle", "折边角度"),
        ("Scale with distance", "随远近"),
        ("Cast shadow color", "投影颜色"),
        ("Shadow only", "仅接影"),
        ("Material keyframe", "材质关键帧"),
        (
            "Set or remove keyframe at this frame",
            "添加或移除当前帧的关键帧",
        ),
        ("Select a mesh or a model", "请选择三维形状或模型"),
        ("Invalid cel material data", "卡通材质数据无效"),
    ]);
}

fn swatch(ui: &mut Ui, v: &mut Json, default: u8) {
    let mut color = v.as_str().and_then(rgb).unwrap_or([default; 3]);
    if ui.color_edit_button_srgb(&mut color).changed() {
        let [r, g, b] = color;
        *v = Json::String(format!("#{r:02X}{g:02X}{b:02X}"));
    }
}

fn number(ui: &mut Ui, v: &mut Json, default: f64, end: f64, name: &str) {
    let mut value = v.as_f64().unwrap_or(default);
    let response = ui.add(
        DragValue::new(&mut value)
            .range(RangeInclusive::new(0., end))
            .speed(if end > 1. { 0.1 } else { 0.005 })
            .max_decimals(3),
    );
    if response.changed() {
        *v = json!(value);
    }
    response.on_hover_text(tr(name));
}
fn toggle(ui: &mut Ui, v: &mut Json, name: &str) {
    let mut checked = v.as_bool().unwrap_or(false);
    if ui.checkbox(&mut checked, tr(name)).changed() {
        *v = json!(checked);
    }
}

fn controls(ui: &mut Ui, p: &mut Json, paint: bool) {
    let n = p["bands"].as_array().map_or(3, Vec::len).clamp(2, 4);
    let mut count = n;
    if !paint {
        ui.horizontal(|ui| {
            ui.label(tr("Cel bands"));
            for k in 2..=4 {
                ui.selectable_value(&mut count, k, k.to_string());
            }
        });
    }
    let mut colors = p["bands"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![json!("#404040"), json!("#808080"), json!("#C0C0C0")]);
    let mut cuts = p["cuts"].as_array().cloned().unwrap_or_default();
    let mut softness = p["softness"].as_array().cloned().unwrap_or_default();
    colors.resize(count, json!("#F0F0F0"));
    softness.resize(count - 1, json!(0.0));
    if n != count || cuts.len() != count - 1 {
        cuts = (1..count).map(|k| json!(k as f64 / count as f64)).collect();
    }
    let old = (colors.clone(), cuts.clone(), softness.clone());
    if !paint {
        ui.horizontal(|ui| {
            for c in &mut colors {
                swatch(ui, c, 128);
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label(tr("Threshold"));
        ui.label(tr("Transition width"));
    });
    for i in 0..count - 1 {
        ui.horizontal(|ui| {
            number(ui, &mut cuts[i], 0.5, 1., "Threshold");
            number(ui, &mut softness[i], 0., 1., "Transition width");
        });
    }
    if colors != old.0 || count != n {
        p["bands"] = Json::Array(colors);
    }
    if cuts != old.1 || count != n {
        p["cuts"] = Json::Array(cuts);
    }
    if softness != old.2 || count != n {
        p["softness"] = Json::Array(softness);
    }
    for (key, name, field, default) in [
        ("highlight", "Cel highlight", "threshold", 0.98),
        ("rim", "Rim light", "width", 0.12),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(name));
            swatch(ui, &mut p[key]["color"], 255);
            number(
                ui,
                &mut p[key][field],
                default,
                1.,
                if key == "rim" { "Width" } else { "Threshold" },
            );
            number(ui, &mut p[key]["opacity"], 0., 1., "Opacity");
        });
    }
    for (key, name) in [
        ("outline", "Outer contour"),
        ("crease", "Sharp edges"),
        ("seam", "Material boundaries"),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(name));
            swatch(ui, &mut p[key]["color"], 16);
            number(ui, &mut p[key]["width"], 0., 32., "Width");
            toggle(ui, &mut p[key]["perspective"], "Scale with distance");
        });
    }
    ui.horizontal(|ui| {
        ui.label(tr("Crease angle"));
        number(ui, &mut p["creaseAngle"], 45., 180., "Crease angle");
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("Cast shadow color"));
        swatch(ui, &mut p["shadow"]["color"], 0);
        number(ui, &mut p["shadow"]["opacity"], 0.6, 1., "Opacity");
        toggle(ui, &mut p["shadow"]["only"], "Shadow only");
    });
}

// Mutating a JSON field for an egui widget can insert nulls. Never save
// placeholders or turn inherited attributes into local overrides by accident.
fn difference(before: &Json, changed: &Json) -> Option<Json> {
    if changed.is_null() || before == changed {
        return None;
    }
    if let Some(fields) = changed.as_object() {
        let entries: serde_json::Map<String, Json> = fields
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), difference(&before[k], v)?)))
            .collect();
        return (!entries.is_empty()).then_some(Json::Object(entries));
    }
    Some(changed.clone())
}

fn overlay(into: &mut Json, patch: &Json) {
    if let Some(fields) = patch.as_object() {
        if !into.is_object() {
            *into = json!({});
        }
        for (k, v) in fields {
            overlay(&mut into[k], v);
        }
    } else {
        *into = patch.clone();
    }
}

pub(crate) fn panel(ui: &mut Ui, cx: &mut PanelContext<'_>, layer: &PrimPath, now: Time) -> bool {
    let Some(view) = cx.stage.prim(layer) else {
        return false;
    };
    let source = view.value("source").and_then(|v| v.as_prim_ref()).cloned();
    let asset = source.as_ref().and_then(|p| cx.stage.prim(p));
    if query::layer_kind(cx.stage, layer).as_deref() != Some("mesh")
        && !asset.is_some_and(|v| v.value("kind").and_then(|v| v.as_str()) == Some("model"))
    {
        return false;
    }
    let Some(rate) = query::owning_comp(cx.stage, layer)
        .and_then(|c| query::comp_info(cx.stage, &c))
        .map(|c| c.frame_rate)
    else {
        return false;
    };
    let frame = rate.time_to_frame(now);
    let value = view.value(ATTR).and_then(|v| v.as_str()).unwrap_or("{}");
    let Ok(mut root) = serde_json::from_str::<Json>(value) else {
        ui.label(tr("Invalid cel material data"));
        return true;
    };
    if !root.is_object() {
        ui.label(tr("Invalid cel material data"));
        return true;
    }
    let key = ui.id().with(("cel", layer));
    let mut selected = ui
        .ctx()
        .data(|d| d.get_temp::<String>(key))
        .unwrap_or_else(|| {
            view.value("preview:paint")
                .and_then(|v| v.as_str())
                .unwrap_or("*")
                .to_owned()
        });
    let session = crate::common::session(cx.resources);
    let mut slots = vec!["*".to_string()];
    if let Some((_, model)) = crate::actions::model_layers(cx.stage, &session)
        .into_iter()
        .find(|(path, _)| path == layer)
    {
        for (i, m) in model.materials.iter().enumerate() {
            let name = if m.name.is_empty() {
                format!("#{i}")
            } else {
                m.name.clone()
            };
            if !slots.contains(&name) {
                slots.push(name);
            }
        }
    }
    if !slots.contains(&selected) {
        selected = "*".to_owned();
    }
    let mut paint_edit = None;
    let mut changed = false;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
        ui.spacing_mut().interact_size.x = 35.;
        ui.add_space(4.);
        let name = |s: &str| {
            if s == "*" {
                tr("All materials").to_owned()
            } else {
                s.to_owned()
            }
        };
        if slots.len() > 1 {
            egui::ComboBox::from_id_salt(key)
                .width(ui.available_width() - 12.)
                .selected_text(name(&selected))
                .show_ui(ui, |ui| {
                    for s in slots {
                        ui.selectable_value(&mut selected, s.clone(), name(&s));
                    }
                });
        }
        let mut p =
            Palette::parse(value, frame as f64).map_or_else(|| json!({}), |s| s.named(&selected));
        let paint_attr = p["paint"]
            .as_str()
            .or_else(|| bae_render::toon::paint_attr(&selected));
        let mut linked = false;
        if let Some(id @ ("model:body_color" | "model:roof_color")) = paint_attr
            && let Some(bae_model::Value::Color(c)) = source
                .as_ref()
                .and_then(|path| cx.stage.prim(path)?.value(id))
        {
            linked = true;
            let mut srgb = [c[0], c[1], c[2]].map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
            ui.horizontal(|ui| {
                ui.label(tr(if id == "model:roof_color" {
                    "Roof color"
                } else {
                    "Paint color"
                }));
                if ui.color_edit_button_srgb(&mut srgb).changed() {
                    let [r, g, b] = srgb.map(|v| f64::from(v) / 255.);
                    paint_edit = Some((id.to_owned(), [r, g, b, c[3]]));
                }
            });
        }
        let initial = p.clone();
        let mut on = p["enabled"]
            .as_bool()
            .unwrap_or_else(|| p.as_object().is_some_and(|v| !v.is_empty()));
        let mut keys = root[&selected]["keys"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let here = keys
            .iter()
            .position(|k| k["frame"].as_f64() == Some(frame as f64));
        let mut press = false;
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut on, tr("Cel shading")).changed() {
                p["enabled"] = on.into();
            }
            press = ui
                .selectable_label(here.is_some(), if here.is_some() { "◆" } else { "◇" })
                .on_hover_text(tr("Set or remove keyframe at this frame"))
                .clicked();
            ui.label(format!("{frame}"));
        });
        if on {
            // A malformed group must be fixable without indexing into a scalar.
            for id in ["highlight", "rim", "outline", "crease", "seam", "shadow"] {
                if !p[id].is_object() {
                    p[id] = json!({});
                }
            }
            controls(ui, &mut p, linked);
        }
        let patch = difference(&initial, &p);
        if !press && patch.is_none() {
            return;
        }
        if !root[&selected].is_object() {
            root[&selected] = json!({});
        }
        let entry = &mut root[&selected];
        if press || !keys.is_empty() {
            if press && let Some(i) = here {
                keys.remove(i);
            } else {
                let mut next = here.map_or_else(|| json!({"frame":frame}), |i| keys.remove(i));
                let base = if press {
                    difference(&Json::Null, &p)
                } else {
                    patch
                };
                if let Some(delta) = base {
                    overlay(&mut next, &delta);
                }
                keys.push(next);
                keys.sort_by_key(|k| k["frame"].as_i64().unwrap_or_default());
            }
            entry["keys"] = keys.into();
        } else if let Some(delta) = patch {
            overlay(entry, &delta);
        }
        changed = true;
    });
    ui.ctx().data_mut(|d| d.insert_temp(key, selected));
    if let Some((id, color)) = paint_edit {
        cx.invoke_with(
            "attr.set",
            json!({"path":source,"attr":id,"value":{"type":"color","value":color}}),
        );
    }
    if changed {
        cx.invoke_with(
            "attr.set",
            json!({"path":layer,"attr":ATTR,"value":{"type":"string","value":root.to_string()}}),
        );
    }
    true
}
