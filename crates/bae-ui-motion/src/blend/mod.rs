//! The scene view is a camera on the motion session. Objects are ordinary layers.
//! The Blender workspace paints its own chrome; the AE layout keeps the older panels.

mod chrome;
mod cycles;
pub(crate) use cycles::Viewport;
mod keys;
mod outliner;
mod properties;
mod scene;
mod theme;
mod timeline;
mod viewport_ui;
mod widgets;

use crate::{Tool, common, tools, viewer::view3d::View3d};
use bae_app::AppBuilder;
use bae_model::{PrimPath, Time, Value};
use bae_motion::query;
use bae_ui::{PanelContext, tr};
use egui::{Context, Id, Key};
use serde_json::json;
#[path = "../blend_file.rs"]
mod file;
pub use file::open;

pub(crate) use theme::backdrop;
pub(crate) use viewport_ui::{outline, overlay};

pub(crate) const ZH: &[(&str, &str)] = &[
    ("Body paint", "车漆"),
    ("Roof paint", "顶漆"),
    ("New Scene", "新建场景"),
    ("Scene", "场景"),
    ("Sphere", "球"),
    ("Plane", "平面"),
    ("Add object", "添加物体"),
    ("Add Object", "添加"),
    ("Orbit view", "环绕"),
    ("Pan view", "平移"),
    ("Dolly view", "推拉"),
    ("Scene view", "场景视图"),
    ("Object mode", "物体模式"),
    ("Object Mode", "物体模式"),
    ("Mesh parameters", "网格参数"),
    ("Select an object", "请选择一个物体"),
    ("Lock axis", "锁定轴"),
    ("Import model", "导入模型"),
    ("Could not import model.", "模型导入失败。"),
    ("Converting in Blender…", "正在使用 Blender 转换…"),
    (
        "Blender could not export the scene.",
        "Blender 无法导出场景。",
    ),
    ("Light object", "灯光"),
    ("Base color", "材质颜色"),
    ("World color", "世界颜色"),
    ("Light color", "灯光颜色"),
    ("Area light", "面光源"),
    ("Transmission", "透射"),
    ("Metallic", "金属度"),
    ("Roughness", "粗糙度"),
    ("Emission", "自发光"),
    ("Strength", "强度"),
    ("Samples", "采样次数"),
    ("Transparent", "透明背景"),
    ("Transform handles", "变换手柄"),
    ("3D Viewport", "3D 视图"),
    ("Outliner", "大纲视图"),
    ("Properties", "属性"),
    ("User Perspective", "用户透视"),
    ("Scene Collection", "场景集合"),
    ("View Layer", "视图层"),
    ("Transform", "变换"),
    ("Location", "位置"),
    ("Rotation", "旋转"),
    ("Scale", "缩放"),
    ("Overlays", "叠加层"),
    ("Global", "全局"),
    ("Median Point", "中点"),
    ("Snap", "吸附"),
    ("Proportional Editing", "衰减编辑"),
    ("Perspective", "透视"),
    ("Search", "搜索"),
    ("File", "文件"),
    ("Edit", "编辑"),
    ("Render", "渲染"),
    ("Rendered · Cycles", "渲染 · Cycles"),
    ("samples", "次采样"),
    (
        "Install the optional Cycles component to render this view.",
        "请安装可选的 Cycles 组件来渲染当前视图。",
    ),
    ("Download / installed size", "下载大小 / 安装大小"),
    (
        "Preview builds use the component next to the application.",
        "预览版使用程序旁的配套组件，请将组件放到下列目录。",
    ),
    ("Download Cycles", "下载 Cycles"),
    (
        "Cycles unavailable. Showing real-time view.",
        "Cycles 无法启动，正在显示实时画面。",
    ),
    ("Window", "窗口"),
    ("Help", "帮助"),
    ("View", "视图"),
    ("Select", "选择"),
    ("Object", "物体"),
    ("Output", "输出"),
    ("World", "世界"),
    ("Modifiers", "修改器"),
    ("Material", "材质"),
    ("Not implemented yet.", "还没做。"),
    ("Layout", "布局"),
    ("Sculpting", "雕刻"),
    ("Texture Paint", "纹理绘制"),
    ("Shading", "着色"),
    ("Animation", "动画"),
    ("Compositing workspace", "合成"),
    ("Geometry Nodes", "几何节点"),
    ("Scripting", "脚本"),
    ("Open", "打开"),
    ("Switch", "切换"),
    ("Save As", "另存"),
    ("Open Project", "打开工程"),
    ("Left mouse: select", "左键：选择"),
    ("Middle mouse: orbit", "中键：环绕"),
    ("Shift middle mouse: pan", "Shift 中键：平移"),
    ("Wheel: zoom", "滚轮：缩放"),
];

/// Blender's own glossary, even when a later table reused the English word.
pub(crate) fn text(en: &str) -> String {
    if bae_ui::i18n::lang() == bae_ui::i18n::Lang::Zh
        && let Some((_, zh)) = ZH.iter().find(|(key, _)| *key == en)
    {
        return (*zh).to_owned();
    }
    tr(en).to_owned()
}

pub(crate) fn register(app: &mut AppBuilder) {
    file::register(app);
    bae_ui::i18n::register(ZH);
    bae_ui::i18n::register(bae_ui_panels::cycles::ZH);
    crate::register_panel(app, "blend.objects", outliner::kind());
    crate::register_panel(app, "blend.properties", properties::kind());
}

pub(crate) fn note_region(ctx: &Context, name: &str, rect: egui::Rect) {
    ctx.data_mut(|d| {
        let mut map = d
            .get_temp::<Vec<(String, egui::Rect)>>(Id::new("blend.regions"))
            .unwrap_or_default();
        if let Some(slot) = map.iter_mut().find(|(n, _)| n == name) {
            slot.1 = rect;
        } else {
            map.push((name.to_owned(), rect));
        }
        d.insert_temp(Id::new("blend.regions"), map);
    });
}

/// Draw the floor in the current camera's projection behind the rendered RGBA image.
/// Y is down in the composition, so its horizontal world plane is X/Z.
pub(crate) fn grid(p: &egui::Painter, view: &crate::render::View, blender: bool) {
    use bae_anim::glam::DVec3;
    use egui::{Color32, Stroke};
    let Some((_, size)) = view.camera else { return };
    let origin = DVec3::new(size.x / 2., size.y / 2., 0.);
    let step = 100.;
    let axis = if blender { 1. } else { 0.58 };
    for k in -32i32..=32 {
        let gray = if k % 5 == 0 {
            if blender { 79 } else { 43 }
        } else if blender {
            62
        } else {
            27
        };
        for (dir, across, color) in [
            (DVec3::X, DVec3::Z, theme::AXIS_X),
            (DVec3::Z, DVec3::X, theme::AXIS_Y),
        ] {
            let stroke = if k == 0 {
                Stroke::new(1.3, color.gamma_multiply(axis))
            } else if blender {
                Stroke::new(
                    0.7,
                    if k % 5 == 0 {
                        theme::GRID
                    } else {
                        theme::GRID_SOFT
                    },
                )
            } else {
                Stroke::new(0.7, Color32::from_gray(gray))
            };
            let base = origin + across * (f64::from(k) * step);
            let mut last = None;
            for a in -16..=16 {
                let next = view
                    .project(base + dir * (f64::from(a) * step * 2.), true)
                    .filter(|v| v.is_finite());
                if let (Some(a), Some(b)) = (last, next) {
                    p.line_segment([a, b], stroke);
                }
                last = next;
            }
        }
    }
}

#[derive(Clone)]
struct Drag {
    layer: PrimPath,
    attr: &'static str,
    base: [f64; 3],
    axis: Option<usize>,
    from: egui::Pos2,
    time: Time,
    typed: String,
}
#[derive(Clone, Default)]
struct View {
    saved: Option<(PrimPath, View3d, Tool)>,
    drag: Option<Drag>,
    mesh: bool,
    last: Option<View3d>,
}

/// Before the AE keymap sees letters used for modal transforms.
pub fn viewport(ctx: &Context, cx: &mut PanelContext<'_>, workspace: &str, modal: bool) {
    let blender = workspace == "blender";
    theme::sync(ctx, blender);
    ctx.data_mut(|d| d.insert_temp(Id::new("blend.nav"), blender));
    if blender {
        scene::seed(ctx, cx);
        chrome::show(ctx, cx);
        timeline::show(ctx, cx);
    }
    let id = Id::new("blend.view");
    let mut view = ctx
        .data_mut(|d| d.remove_temp::<View>(id))
        .unwrap_or_default();
    let active = matches!(workspace, "blend" | "blender");
    if !active && view.saved.is_none() && view.drag.is_none() {
        return;
    }
    let session = common::session(cx.resources);
    let tools = tools::shared(cx.resources);
    let (comp, layer, t) = {
        let mut s = session.lock();
        if active {
            s.sync(cx.stage);
        }
        let comp = s.active_comp.clone();
        if let Some((old, was, tool)) = &view.saved
            && (!active || comp.as_ref() != Some(old))
        {
            let current = s.views3d.entry(old.clone()).or_default();
            view.last = Some(current.current);
            current.switch(*was);
            tools.lock().set(*tool);
            view.saved = None;
        }
        if active
            && view.saved.is_none()
            && let Some(p) = &comp
        {
            let current = s.views3d.entry(p.clone()).or_default();
            view.saved = Some((p.clone(), current.current, tools.current()));
            current.switch(view.last.unwrap_or(View3d::Custom(1)));
            tools.lock().set(Tool::Selection);
        }
        (comp, s.selected_layers.first().cloned(), s.active_time())
    };
    let keys = workspace == "blender" && !modal && !ctx.text_edit_focused();
    if !keys && let Some(drag) = view.drag.take() {
        common::apply_edit(
            cx,
            &session,
            &drag.layer,
            drag.attr,
            drag.time,
            common::Edit::Cancel,
        );
    }
    if keys && let Some(comp) = comp {
        let hit = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        if view.drag.is_none() {
            for (key, name) in [
                (Key::F26, "active_camera"),
                (Key::F27, "front"),
                (Key::F29, "right"),
                (Key::F33, "top"),
                (Key::F35, "back"),
            ] {
                if hit(key)
                    && let Some(v) = View3d::parse(name)
                {
                    session
                        .lock()
                        .views3d
                        .entry(comp.clone())
                        .or_default()
                        .switch(v);
                }
            }
            // Numpad 5 toggles the orthographic front view and the user view.
            if hit(Key::F31) {
                let mut s = session.lock();
                let views = s.views3d.entry(comp.clone()).or_default();
                let next = if matches!(views.current, View3d::Ortho(_)) {
                    View3d::Custom(1)
                } else {
                    View3d::Ortho(bae_render::camera::OrthoView::Front)
                };
                views.switch(next);
            }
        }
        if hit(Key::Tab) {
            if layer
                .as_ref()
                .and_then(|l| query::layer_kind(cx.stage, l))
                .as_deref()
                == Some("mesh")
            {
                view.mesh = !view.mesh;
            } else {
                widgets::notice(cx, "Not implemented yet.");
            }
        }
        let mouse = ctx
            .pointer_hover_pos()
            .unwrap_or_else(|| ctx.content_rect().center());
        if view.drag.is_none() {
            for (key, attr) in [
                (Key::G, "transform:position"),
                (Key::R, "transform:orientation"),
                (Key::S, "transform:scale"),
            ] {
                if !hit(key) {
                    continue;
                }
                if let Some(p) = &layer
                    && let Some(Value::Vec3(base)) = common::current_value(
                        common::EvalCache::default().get(cx.stage),
                        cx.stage,
                        p,
                        attr,
                        t,
                    )
                {
                    view.drag = Some(Drag {
                        layer: p.clone(),
                        attr,
                        base,
                        axis: None,
                        from: mouse,
                        time: t,
                        typed: String::new(),
                    });
                } else {
                    widgets::notice(cx, "Select an object");
                }
            }
        }
        if let Some(d) = &mut view.drag {
            for (axis, key) in [Key::X, Key::Y, Key::Z].into_iter().enumerate() {
                if hit(key) {
                    d.axis = Some(axis);
                }
            }
            for (ch, key) in [
                ('0', Key::Num0),
                ('1', Key::Num1),
                ('2', Key::Num2),
                ('3', Key::Num3),
                ('4', Key::Num4),
                ('5', Key::Num5),
                ('6', Key::Num6),
                ('7', Key::Num7),
                ('8', Key::Num8),
                ('9', Key::Num9),
                ('.', Key::Period),
                ('-', Key::Minus),
            ] {
                if hit(key) {
                    d.typed.push(ch);
                }
            }
            if hit(Key::Backspace) {
                d.typed.pop();
            }
            let delta = mouse - d.from;
            let value = keys::apply_typed(d.attr, d.base, d.axis, &d.typed).unwrap_or_else(|| {
                keys::apply_delta(
                    d.attr,
                    d.base,
                    f64::from(delta.x),
                    f64::from(delta.y),
                    d.axis,
                )
            });
            let cancel = hit(Key::Escape) || ctx.input(|i| i.pointer.secondary_clicked());
            let finish = hit(Key::Enter) || ctx.input(|i| i.pointer.primary_clicked());
            let edit = if cancel {
                common::Edit::Cancel
            } else if finish {
                common::Edit::Commit(Value::Vec3(value))
            } else {
                common::Edit::Live(Value::Vec3(value))
            };
            common::apply_edit(cx, &session, &d.layer, d.attr, d.time, edit);
            if cancel || finish {
                view.drag = None;
            } else {
                let axis = d.axis.map_or("XYZ", |n| ["X", "Y", "Z"][n]);
                egui::Area::new(Id::new("blend.hint"))
                    .fixed_pos(mouse + egui::vec2(12., 16.))
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.label(format!(
                                "{}  {axis}   {:.1}   {:.1}   {:.1}",
                                tr("Lock axis"),
                                value[0],
                                value[1],
                                value[2]
                            ));
                        });
                    });
            }
        } else {
            shortcuts(ctx, cx, &session, &comp, layer.as_ref(), t);
        }
    }
    ctx.data_mut(|data| {
        data.insert_temp(Id::new("blend.transform"), view.drag.is_some());
        data.insert_temp(Id::new("blend.mesh"), keys && view.mesh);
        data.insert_temp(id, view);
    });
}

fn shortcuts(
    ctx: &Context,
    cx: &mut PanelContext<'_>,
    session: &crate::session::SharedSession,
    comp: &PrimPath,
    layer: Option<&PrimPath>,
    t: Time,
) {
    let hit = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
    let shift = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, k));
    if shift(Key::D) {
        if let Some(p) = layer {
            let before = query::comp_layers(cx.stage, comp);
            cx.invoke_with("layer.duplicate", json!({"layers": [p]}));
            session.lock().expect(crate::session::Pending::NewLayers {
                comp: comp.clone(),
                before,
            });
        } else {
            widgets::notice(cx, "Select an object");
        }
    }
    if shift(Key::A) {
        ctx.data_mut(|d| d.insert_temp(Id::new("blend.add"), true));
    }
    if hit(Key::X)
        && let Some(p) = layer
    {
        cx.invoke_with("layer.delete", json!({"layers": [p], "time": t}));
        session.lock().selected_layers.clear();
    }
    if hit(Key::Space) {
        let mut s = session.lock();
        if s.is_playing() {
            s.stop();
        } else if let Some(info) = query::comp_info(cx.stage, comp) {
            s.play(&info);
        }
    }
    if hit(Key::I) {
        let Some(p) = layer else {
            widgets::notice(cx, "Select an object");
            return;
        };
        let mut edits = Vec::new();
        for attr in [
            "transform:position",
            "transform:orientation",
            "transform:scale",
        ] {
            if let Some(value) = common::current_value(
                common::EvalCache::default().get(cx.stage),
                cx.stage,
                p,
                attr,
                t,
            ) {
                edits.push(json!({"path": p, "attr": attr, "time": t, "value": value}));
            }
        }
        if edits.is_empty() {
            widgets::notice(cx, "Select an object");
        } else {
            cx.invoke_with("attr.set_many", json!({"auto_key": true, "edits": edits}));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn exported_colors_and_axis_lock() {
        assert_eq!(super::theme::PROPS, egui::Color32::from_rgb(61, 61, 61));
        assert_eq!(super::theme::NUM, egui::Color32::from_rgb(84, 84, 84));
        assert_eq!(super::theme::ORANGE, egui::Color32::from_rgb(237, 87, 0));
        let locked =
            super::keys::apply_delta("transform:position", [0.0, 10.0, 0.0], 4.0, 1.0, Some(0));
        assert_eq!(locked, [3.0, 10.0, 0.0]);
        let free = super::keys::apply_delta("transform:position", [0.0, 0.0, 0.0], 4.0, 1.0, None);
        assert_eq!(free, [4.0, 1.0, 0.0]);
        let scale =
            super::keys::apply_delta("transform:scale", [100.0, 100.0, 100.0], 18.0, 0.0, Some(1));
        assert!((scale[1] - 110.0).abs() < 1e-6);
        assert_eq!(scale[0], 100.0);
        assert_eq!(scale[2], 100.0);
        let typed =
            super::keys::apply_typed("transform:position", [0.0, 10.0, 0.0], Some(0), "4").unwrap();
        assert_eq!(typed, [4.0, 10.0, 0.0]);
        assert!(
            super::keys::apply_typed("transform:position", [0.0, 0.0, 0.0], None, "-").is_none()
        );
        assert!(
            super::ZH
                .iter()
                .any(|(en, zh)| *en == "Outliner" && *zh == "大纲视图")
        );
        assert!(
            super::ZH
                .iter()
                .any(|(en, zh)| *en == "Properties" && *zh == "属性")
        );
        assert!(
            super::ZH
                .iter()
                .any(|(en, zh)| *en == "Overlays" && *zh == "叠加层")
        );
        assert!(!super::ZH.iter().any(|(en, _)| *en == "Cube"));
    }
}
