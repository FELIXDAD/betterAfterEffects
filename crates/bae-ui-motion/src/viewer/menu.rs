//! Right-click menus of the Composition panel (AE 26): on a layer, the layer menu
//! and Select ▸ (the layers under the pointer); elsewhere the composition menu.

use bae_anim::EvaluatedComp;
use bae_model::PrimPath;
use bae_motion::query;
use bae_ui::{PanelContext, tr};
use egui::Response;

use crate::artwork::follow;
use crate::common;
use crate::context_menu::{self, VIEWER_BLANK, VIEWER_LAYER, VIEWER_TEXT, VIEWER_TEXT_BOX};
use crate::render::View;
use crate::session::SharedSession;
use crate::timeline::{invert_layer_selection, select_children};

/// Opens AE's menu on a right-click. `under` keeps the layers that were under the
/// pointer, topmost first, while the menu is open.
#[allow(clippy::too_many_arguments)]
pub(super) fn frame(
    under: &mut Vec<PrimPath>,
    key: Option<&bae_motion::KeyRef>,
    resp: &Response,
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    comp: &EvaluatedComp,
    view: &View,
    editing: bool,
) {
    let hit_id = resp.id.with("scene_surface");
    if resp.secondary_clicked()
        && key.is_none()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        *under = super::select_tool::layers_at(cx.stage, comp, view, pos).collect();
        resp.ctx
            .data_mut(|d| d.remove::<bae_render::model::surface::Hit>(hit_id));
        if matches!(
            bae_ui::suite::workspace(&resp.ctx).as_deref(),
            Some("blend" | "blender")
        ) && let Some((camera, size)) = view.camera
        {
            let (origin, dir) = super::gizmo3d::ray(&camera, size, view.to_comp(pos));
            if let Some(hit) = bae_render::model::surface::pick(
                cx.stage,
                comp,
                &|p| crate::import::footage_file(cx.stage, p),
                origin,
                dir,
            ) {
                under.retain(|p| *p != hit.layer);
                under.insert(0, hit.layer.clone());
                resp.ctx.data_mut(|d| d.insert_temp(hit_id, hit));
            }
        }
        // AE selects the layer it opens the menu for.
        if let Some(top) = under.first() {
            let mut s = session.lock();
            if !s.selected_layers.contains(top) {
                s.selected_layers = vec![top.clone()];
                s.selected_keys.clear();
            }
        }
    }
    common::context_menu(resp, &mut |ui| {
        // A keyframe square on a motion path: AE's keyframe menu.
        if let Some(k) = key {
            crate::timeline::key_menu(ui, cx, session, k);
            return;
        }
        if let Some(hit) = ui.data(|d| d.get_temp::<bae_render::model::surface::Hit>(hit_id)) {
            if ui.button(tr("Place Tracking Point")).clicked() {
                cx.invoke_with(
                    "scene.place_point",
                    serde_json::json!({"parent":hit.layer,"position":hit.position}),
                );
                ui.close();
                return;
            }
            ui.separator();
        }
        let Some(top) = under.first().cloned() else {
            context_menu::show(ui, cx, VIEWER_BLANK);
            return;
        };
        crate::scene_link::layer_menu(ui, cx, session, &top);
        // A text layer with a Type tool: AE's text menu.
        let typing = crate::tools::shared(cx.resources)
            .lock()
            .current()
            .is_type();
        if typing && let Some(doc) = comp.layer(&top).and_then(|l| l.text.as_deref()) {
            // The orientation and the kind are fixed while editing (AE).
            let off: &[&str] = if editing {
                &[
                    "Horizontal",
                    "Vertical",
                    "Convert to Paragraph Text",
                    "Convert to Point Text",
                ]
            } else {
                &[]
            };
            let (entries, direction) = (
                if doc.box_size.is_some() {
                    VIEWER_TEXT_BOX
                } else {
                    VIEWER_TEXT
                },
                if doc.line_orientation == bae_model::LineOrientation::Vertical {
                    "Vertical"
                } else {
                    "Horizontal"
                },
            );
            match context_menu::show_marked(ui, cx, entries, off, &[direction]) {
                Some("Edit Text...") => {
                    crate::tools::shared(cx.resources).lock().edit_text_request = Some(top.clone());
                }
                Some(kind @ ("Convert to Paragraph Text" | "Convert to Point Text")) => {
                    convert_text(cx, session, comp, &top, kind == "Convert to Paragraph Text");
                }
                Some(direction @ ("Horizontal" | "Vertical")) => cx.invoke_with(
                    crate::actions::ids::TEXT_ORIENTATION,
                    serde_json::json!({ "orientation": direction.to_lowercase() }),
                ),
                Some("Show Text Panels") => {
                    cx.open_panel("character");
                    cx.open_panel("paragraph");
                }
                Some("Reveal Source Text In Timeline") => {
                    let mut s = session.lock();
                    s.selected_layers = vec![top.clone()];
                    s.reveal.insert(
                        top.clone(),
                        crate::session::Reveal::Attrs(vec!["text:source".to_owned()]),
                    );
                }
                _ => {}
            }
            return;
        }
        let mut off = vec!["Rename"];
        if crate::essential_graphics::media_to_add(cx.stage, session).is_empty() {
            off.push(context_menu::ADD_MEDIA);
        }
        let linked = follow::is_selected(cx, session);
        off.extend(follow::off(cx, session));
        let entries = match linked {
            true => context_menu::VIEWER_LAYER_LINKED,
            false => VIEWER_LAYER,
        };
        let chosen = context_menu::show_with(ui, cx, entries, &off);
        common::submenu(ui, tr("Select"), &mut |ui| {
            for l in under.iter() {
                if ui.button(query::display_name_of(cx.stage, l)).clicked() {
                    let mut s = session.lock();
                    s.selected_layers = vec![l.clone()];
                    s.selected_keys.clear();
                    ui.close();
                }
            }
        });
        match chosen {
            Some("Invert Selection") => invert_layer_selection(cx.stage, session, &top),
            Some("Select Children") => select_children(cx.stage, session),
            Some(context_menu::ADD_MEDIA) => crate::essential_graphics::add_media(cx, session),
            Some(title) => _ = follow::chosen(cx, session, title),
            None => {}
        }
    });
}

/// AE's Convert to Paragraph Text / Convert to Point Text on `layer`, laid
/// out as the viewer shows it: one `text.convert_kind`.
fn convert_text(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    comp: &EvaluatedComp,
    layer: &PrimPath,
    to_paragraph: bool,
) {
    let Some(l) = comp.layer(layer) else {
        return;
    };
    let Some(doc) = l.text.as_deref() else {
        return;
    };
    let Some(layout) = crate::ae_panels::character::hit_layout(doc) else {
        return;
    };
    let time = query::to_key_time(cx.stage, layer, session.lock().time(&comp.path));
    let params = if to_paragraph {
        let b = super::text_convert::paragraph_box(doc, &layout);
        serde_json::json!({ "layer": layer, "text_box": b, "time": time })
    } else {
        let (edits, origin) = super::text_convert::point_text(doc, &layout);
        let a = l.transform.anchor_point;
        let anchor = [a.x - origin[0], a.y - origin[1], a.z];
        serde_json::json!({
            "layer": layer, "edits": edits, "anchor_point": anchor, "time": time,
        })
    };
    cx.invoke_with("text.convert_kind", params);
}
