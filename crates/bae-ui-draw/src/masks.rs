//! The opacity mask in the Transparency panel: made, released, turned over, off, and worked on
//! alone by a click on its picture.

use bae_draw::commands::{in_order, new_name};
use bae_draw::query;
use bae_model::{PrimPath, Stage, Value};
use bae_ui::{Accessible as _, PanelContext};
use bae_ui_panels::table::{Is, Value as Shown};
use egui::{Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;

use crate::i18n::tr;
use crate::previews::Previews;
use crate::state::DrawState;

/// Points a picture is wide and high.
const SIDE: f32 = 56.0;

/// The object the panel is about, its mask, and whether that is worked on now.
#[derive(Clone, Debug, PartialEq)]
struct About {
    object: PrimPath,
    mask: Option<PrimPath>,
    inside: bool,
}

fn about(stage: &Stage, state: &mut DrawState) -> Option<About> {
    let alone = state.isolated(stage).map(|i| i.path);
    if let Some(mask) = alone.filter(|path| query::is_mask(stage, path)) {
        return Some(About {
            object: mask.parent()?,
            mask: Some(mask),
            inside: true,
        });
    }
    let selection = state.selection(stage);
    let [object] = selection.as_slice() else {
        return None;
    };
    Some(About {
        object: object.clone(),
        mask: query::mask(stage, object),
        inside: false,
    })
}

fn flag(stage: &Stage, mask: &PrimPath, attr: &str, usual: bool) -> bool {
    let view = stage.prim(mask);
    let value = view.as_ref().and_then(|v| v.value(attr));
    value.map_or(usual, |v| *v == Value::Bool(true))
}

/// `None`: the control is another's.
pub fn is(cx: &PanelContext<'_>, state: &mut DrawState, id: &str) -> Option<Is> {
    let button = |can: bool| match can {
        true => Is::Now(Shown::On(false)),
        false => Is::Idle(None),
    };
    let known = [
        "mask",
        "make_mask",
        "mask_release",
        "release_mask",
        "disable_mask",
        "clip",
        "invert",
    ];
    if !known.contains(&id) {
        return None;
    }
    let about = about(cx.stage, state);
    let mask = about.as_ref().and_then(|a| a.mask.as_ref());
    let on = |attr: &str, usual: bool| match mask {
        Some(mask) => Is::Now(Shown::On(flag(cx.stage, mask, attr, usual))),
        None => Is::Idle(None),
    };
    Some(match id {
        "mask" | "make_mask" => {
            let many = state.selection(cx.stage).len();
            let inside = about.as_ref().is_some_and(|a| a.inside);
            button(!inside && (many > 1 || many == 1 && mask.is_none()))
        }
        "mask_release" | "release_mask" => button(mask.is_some()),
        "disable_mask" => match on("enabled", true) {
            Is::Now(Shown::On(on)) => Is::Now(Shown::On(!on)),
            other => other,
        },
        "clip" => on("clip", true),
        _ => on("inverted", false),
    })
}

/// `false`: the control is another's.
pub fn set(cx: &mut PanelContext<'_>, state: &mut DrawState, id: &str, on: bool) -> bool {
    let attr = match id {
        "clip" => "clip",
        "invert" => "inverted",
        _ => return false,
    };
    if let Some(about) = about(cx.stage, state).filter(|a| a.mask.is_some()) {
        let params = json!({"objects": [about.object], attr: on});
        cx.invoke_with("art.set_opacity_mask", params);
    }
    true
}

/// `false`: the button is another's.
pub fn press(cx: &mut PanelContext<'_>, state: &mut DrawState, id: &str) -> bool {
    match id {
        "mask" | "make_mask" => {
            let all = in_order(cx.stage, state.selection(cx.stage));
            let prim = new_name("group");
            // (One that is masked stays what it is; several are in a group then.)
            let stays = match all.as_slice() {
                [] => return true,
                [one] | [_, one] if query::mask(cx.stage, one).is_none() => one.name().to_owned(),
                _ => prim.clone(),
            };
            state.select_after(cx.stage, vec![stays]);
            let params = json!({"objects": all, "prim": prim});
            cx.invoke_with("art.make_opacity_mask", params);
        }
        "mask_release" | "release_mask" => {
            if let Some(about) = about(cx.stage, state).filter(|a| a.mask.is_some()) {
                if about.inside {
                    state.leave(cx.stage, false);
                }
                state.select(vec![about.object.clone()]);
                state.select_new_after(cx.stage);
                let params = json!({"objects": [about.object]});
                cx.invoke_with("art.release_opacity_mask", params);
            }
        }
        "disable_mask" => {
            if let Some(about) = about(cx.stage, state)
                && let Some(mask) = &about.mask
            {
                let on = flag(cx.stage, mask, "enabled", true);
                let params = json!({"objects": [about.object], "enabled": !on});
                cx.invoke_with("art.set_opacity_mask", params);
            }
        }
        _ => return false,
    }
    true
}

/// The pictures of the artwork and of its mask: what has a frame is what is worked on.
pub fn thumbnails(ui: &mut Ui, cx: &mut PanelContext<'_>, state: &mut DrawState) {
    let about = about(cx.stage, state);
    let size = vec2(2.0 * SIDE + 12.0, SIDE + 4.0);
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let places = [0.0, SIDE + 8.0].map(|x| {
        let corner = pos2(area.min.x + 2.0 + x, area.min.y + 2.0);
        Rect::from_min_size(corner, vec2(SIDE, SIDE))
    });
    let previews = cx.resources.get::<Previews>().cloned();
    let inside = about.as_ref().is_some_and(|a| a.inside);
    let mut go = None;
    for (i, place) in places.into_iter().enumerate() {
        let of = about.as_ref().and_then(|a| match i {
            0 => Some(a.object.clone()),
            _ => a.mask.clone(),
        });
        let says = tr(["Artwork", "Mask"][i]);
        let response = ui.interact(place, ui.id().with(("mask", i)), Sense::click());
        let response = response.labeled(egui::WidgetType::Button, says);
        let p = ui.painter();
        let ground = if i == 0 { 255 } else { 0 };
        let ground = match of.is_some() {
            true => Color32::from_gray(ground),
            false => Color32::TRANSPARENT,
        };
        p.rect_filled(place, 0.0, ground);
        if let (Some(of), Some(previews)) = (&of, &previews)
            && let Some(picture) = previews.get(cx, of)
        {
            let own = picture.size_vec2();
            let fit = own * (SIDE / own.x.max(own.y).max(1.0));
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let at = Rect::from_center_size(place.center(), fit);
            p.image(picture.id(), at, whole, Color32::WHITE);
        }
        let mask = about.as_ref().and_then(|a| a.mask.as_ref());
        if i == 1 && mask.is_some_and(|mask| !flag(cx.stage, mask, "enabled", true)) {
            let line = Stroke::new(2.0, Color32::from_rgb(230, 60, 60));
            p.line_segment([place.left_top(), place.right_bottom()], line);
            p.line_segment([place.left_bottom(), place.right_top()], line);
        }
        let chosen = of.is_some() && inside == (i == 1);
        let line = match chosen {
            true => Stroke::new(2.0, ui.visuals().selection.stroke.color),
            false => Stroke::new(1.0, ui.visuals().weak_text_color()),
        };
        p.rect_stroke(place, 0.0, line, StrokeKind::Outside);
        if response.on_hover_text(says).clicked() && of.is_some() && !chosen {
            go = Some(i == 1);
        }
    }
    if let (Some(previews), Some(drawing)) = (&previews, state.drawing(cx.stage)) {
        previews.make(ui, cx, &drawing, SIDE);
    }
    let Some(About { object, mask, .. }) = about else {
        return;
    };
    match (go, mask) {
        (Some(true), Some(mask)) => state.isolate(cx.stage, mask, None),
        (Some(false), _) => {
            state.leave(cx.stage, false);
            state.select(vec![object]);
        }
        _ => {}
    }
}

pub const ZH: &[(&str, &str)] = &[("Artwork", "图稿"), ("Mask", "蒙版")];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};

    #[test]
    fn a_mask_is_made_worked_on_and_released() {
        let mut desk = Desk::new(vec![
            rectangle([20.0, 20.0, 30.0, 30.0], &[]),
            rectangle([0.0, 0.0, 100.0, 100.0], &[]),
        ]);
        let [light, below] = [0, 1].map(|i| desk.objects[i].clone());
        desk.state.lock().select(vec![light.clone(), below.clone()]);
        let shared = desk.state.clone();
        desk.go(|cx| assert!(press(cx, &mut shared.lock(), "mask")));
        let mask = query::mask(&desk.stage, &below).unwrap();
        let inside = query::artwork(&desk.stage, &mask);
        assert_eq!((inside.len(), desk.stage.has_prim(&light)), (1, false));
        let within = bae_draw::place::in_drawing(&desk.stage, &mask);
        let area = bae_draw::place::bounds(&desk.stage, &inside[0], within).unwrap();
        assert_eq!(
            [area.x0, area.y0, area.x1, area.y1],
            [20.0, 20.0, 50.0, 50.0]
        );
        assert_eq!(desk.state.lock().selection(&desk.stage), [below.clone()]);
        // Turned over, and off.
        desk.go(|cx| assert!(set(cx, &mut shared.lock(), "invert", true)));
        desk.go(|cx| assert!(press(cx, &mut shared.lock(), "disable_mask")));
        assert!(flag(&desk.stage, &mask, "inverted", false));
        assert!(!flag(&desk.stage, &mask, "enabled", true));
        // What is drawn while it is worked on is in it.
        desk.state.lock().isolate(&desk.stage, mask.clone(), None);
        assert_eq!(desk.state.lock().layer(&desk.stage), Some(mask.clone()));
        let new = json!({"within": mask, "in_drawing": true, "objects": [
            {"kind": "shape", "shape": "ellipse", "at": [50, 50], "size": [10, 10]}]});
        desk.go(|cx| cx.invoke_with("art.create", new));
        assert_eq!(query::artwork(&desk.stage, &mask).len(), 2);
        desk.go(|cx| assert!(press(cx, &mut shared.lock(), "mask_release")));
        assert!(query::mask(&desk.stage, &below).is_none());
        let layer = below.parent().unwrap();
        let all = query::artwork(&desk.stage, &layer);
        assert_eq!((all.len(), &all[2]), (3, &below));
        assert_eq!(desk.state.lock().selection(&desk.stage).len(), 3);
    }
}
