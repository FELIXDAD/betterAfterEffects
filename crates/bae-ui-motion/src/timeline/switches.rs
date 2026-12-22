//! Paint the starting switch's value down its column. One release is one edit.
use super::*;
use bae_anim::FrameBlending;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
pub(super) struct SwitchInput {
    press: bool,
    release: bool,
    pos: Option<Pos2>,
    cancel: bool,
    pixel_motion: bool,
    /// Alt/Opt held (Alt-click Solo solos only that layer).
    alt: bool,
}

impl SwitchInput {
    pub(super) fn read(i: &egui::InputState, pixel_motion: bool) -> Self {
        Self {
            pixel_motion,
            press: i.pointer.primary_pressed(),
            release: i.pointer.primary_released(),
            pos: i.pointer.interact_pos(),
            // The keyboard leaving during the stroke cancels it. Not a window
            // without it: on Windows a CEP panel's page keeps the keyboard
            // after a click in it, and every switch was dead from then on.
            cancel: i.key_pressed(egui::Key::Escape)
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::WindowFocused(false))),
            alt: i.modifiers.alt,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum SwitchValue {
    Toggle(bool),
    Frames(FrameBlending),
}

impl From<bool> for SwitchValue {
    fn from(on: bool) -> Self {
        Self::Toggle(on)
    }
}

impl SwitchValue {
    fn next(self, pixel_motion: bool) -> Self {
        match self {
            Self::Toggle(on) => Self::Toggle(!on),
            Self::Frames(mode) => Self::Frames(match mode {
                FrameBlending::Off => FrameBlending::FrameMix,
                FrameBlending::FrameMix if pixel_motion => FrameBlending::PixelMotion,
                _ => FrameBlending::Off,
            }),
        }
    }
}

pub(super) struct SwitchDrag {
    attr: &'static str,
    value: SwitchValue,
    previous: Pos2,
    changed: BTreeSet<PrimPath>,
}

fn set_switch(
    cx: &mut PanelContext<'_>,
    paths: impl serde::Serialize,
    attr: &str,
    value: SwitchValue,
) {
    use bae_model::Value;
    let value = match value {
        SwitchValue::Toggle(on) if attr == "quality" => {
            Value::Enum(if on { "best" } else { "draft" }.into())
        }
        SwitchValue::Toggle(on) => Value::Bool(on),
        SwitchValue::Frames(mode) => Value::Enum(
            match mode {
                FrameBlending::Off => "off",
                FrameBlending::FrameMix => "frame_mix",
                FrameBlending::PixelMotion => "pixel_motion",
            }
            .into(),
        ),
    };
    crate::actions::set_layer_switch(cx, paths, attr, value);
}

/// Whether `layer` has the `attr` switch and can change it.
fn switch_applies(stage: &Stage, layer: &PrimPath, attr: &str) -> bool {
    if !bae_model::editable_on_locked_layer(attr) && query::is_locked(stage, layer) {
        return false;
    }
    has_switch(stage, layer, attr)
        && !fixed_switch(query::layer_kind(stage, layer).as_deref(), attr)
}

/// Whether a layer of `kind` shows `attr` always on (AE:
/// `canSetCollapseTransformation` is false and the switch is on for text and
/// shape layers, which are always continuously rasterized).
pub(super) fn fixed_switch(kind: Option<&str>, attr: &str) -> bool {
    attr == "collapse_transformation" && matches!(kind, Some("text" | "shape"))
}

/// AE's ink for a switch the layer cannot change.
pub(super) const FIXED_INK: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);

/// AE's switch box in a column slot: 13 pt, one point below the row's top.
pub(super) fn cell(slot: Rect) -> Rect {
    Rect::from_min_size(
        pos2(slot.left().round(), slot.top().round() + 1.0),
        vec2(13.0, 13.0),
    )
}

/// Paints AE's switch box: a dark ring around a dark well, or around the row's
/// own color (`well` false) for a switch the layer cannot change.
pub(super) fn paint_cell(p: &egui::Painter, cell: Rect, well: bool) {
    p.rect(
        cell,
        1.5,
        if well {
            color::SWITCH_BG
        } else {
            Color32::TRANSPARENT
        },
        Stroke::new(1.0, color::PANEL),
        egui::StrokeKind::Inside,
    );
}

/// Whether `layer`'s row shows the switch `attr` (AE leaves the cell empty
/// otherwise). A camera or light has only Video, Solo, Lock and Shy: its 3D
/// column shows a fixed axis icon, and it has no Mode or Track Matte.
pub(crate) fn has_switch(stage: &Stage, layer: &PrimPath, attr: &str) -> bool {
    let kind = query::layer_kind(stage, layer);
    match attr {
        "enabled" | "solo" | "locked" | "shy" => true,
        "audio_enabled" => matches!(kind.as_deref(), Some("footage" | "audio" | "pre_comp")),
        _ if is_camera_or_light(kind.as_deref()) => false,
        "effects_enabled" => !bae_motion::effect::effects_of(stage, layer).is_empty(),
        "environment_layer" => can_be_environment(stage, layer, kind.as_deref()),
        _ => true,
    }
}

/// AE's rule for Layer ▸ Environment Layer: in a comp that does not render
/// with Classic 3D, footage (a picture or video) or a pre-comp that is not a
/// track matte.
fn can_be_environment(stage: &Stage, layer: &PrimPath, kind: Option<&str>) -> bool {
    if !matches!(kind, Some("footage" | "pre_comp")) {
        return false;
    }
    let Some(comp) = query::owning_comp(stage, layer) else {
        return false;
    };
    let classic = stage
        .prim(&comp)
        .and_then(|c| query::static_value(&c, "renderer"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .is_none_or(|r| r == "classic_3d");
    if classic {
        return false;
    }
    let layers = query::comp_layers(stage, &comp);
    let matte = layers.iter().any(|l| {
        let Some(v) = stage.prim(l) else {
            return false;
        };
        let uses_matte = query::static_value(&v, "track_matte")
            .and_then(|m| m.as_str().map(|m| m != "none"))
            .unwrap_or(false);
        let source = match query::static_value(&v, "track_matte_layer") {
            Some(bae_model::Value::PrimRef(p)) => Some(p),
            _ => None,
        };
        uses_matte && source.as_ref() == Some(layer)
    });
    !matte
}

pub(super) fn is_camera_or_light(kind: Option<&str>) -> bool {
    matches!(kind, Some("camera" | "light"))
}

impl TimelinePanel {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn switch_cell(
        &mut self,
        ui: &Ui,
        input: SwitchInput,
        cx: &mut PanelContext<'_>,
        rect: Rect,
        id: Id,
        layer: &PrimPath,
        label: &str,
        attr: &'static str,
        icon: Icon,
        mut value: SwitchValue,
        locked: bool,
    ) -> egui::Response {
        // A project that may only be read: shown, not switched
        // (`bae_ui::read_only`).
        let read_only = bae_ui::read_only::locked(ui);
        let sense = if read_only {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let resp = ui.interact(rect, id, sense);
        if read_only {
            // Nothing changes, and the status bar says why.
            if resp.contains_pointer() && ui.input(|i| i.pointer.primary_clicked()) {
                bae_ui::read_only::refused(ui);
            }
        } else if attr == "solo" && input.alt {
            // AE: Alt/Opt-click Solo solos this layer and unsolos all the
            // others (one step).
            if resp.clicked() {
                cx.invoke_with("layer.solo_only", json!({"layer": layer}));
            }
        } else if !locked || bae_model::editable_on_locked_layer(attr) {
            if input.press
                && resp.is_pointer_button_down_on()
                && let Some(pos) = input.pos
            {
                self.switch_drag = Some(SwitchDrag {
                    attr,
                    value: value.next(input.pixel_motion),
                    previous: pos,
                    changed: BTreeSet::new(),
                });
            }
            if let Some(drag) = &mut self.switch_drag
                && drag.attr == attr
            {
                if let Some(pos) = input.pos {
                    let cell = rect.intersect(ui.clip_rect());
                    // Cover intermediate rows even if two pointer samples are several rows apart.
                    let traversed = cell.contains(pos)
                        || (cell.x_range().contains(pos.x)
                            && cell.x_range().contains(drag.previous.x)
                            && cell.bottom() >= pos.y.min(drag.previous.y)
                            && cell.top() <= pos.y.max(drag.previous.y));
                    if traversed && value != drag.value {
                        drag.changed.insert(layer.clone());
                    }
                }
                if drag.changed.contains(layer) {
                    value = drag.value;
                }
            } else if resp.clicked() && !input.release {
                // Activation through the keyboard or accessibility tree has no pointer stroke.
                set_switch(cx, [layer], attr, value.next(input.pixel_motion));
            }
        } else if resp.clicked() {
            // The model refuses it: “Layer … is locked” in the status bar.
            set_switch(cx, [layer], attr, value.next(input.pixel_motion));
        }
        let name = tr(rows::switch_name(icon));
        let (on, mode) = match value {
            SwitchValue::Toggle(on) => (on, None),
            SwitchValue::Frames(FrameBlending::Off) => (false, Some(tr("Off"))),
            SwitchValue::Frames(FrameBlending::FrameMix) => (true, Some(tr("Frame Mix"))),
            SwitchValue::Frames(FrameBlending::PixelMotion) => (true, Some(tr("Pixel Motion"))),
        };
        let resp = if let Some(mode) = mode {
            resp.labeled_toggle(
                egui::WidgetType::Button,
                &bae_ui::a11y::context(&[label, name, mode]),
                on,
            )
            .on_hover_text(mode)
        } else {
            resp.labeled_toggle(
                egui::WidgetType::Checkbox,
                &bae_ui::a11y::context(&[label, name]),
                on,
            )
        };
        let cell = cell(rect);
        let ink = if read_only {
            color::TEXT_DISABLED
        } else if resp.hovered() {
            color::TEXT_STRONG
        } else {
            color::ICON
        };
        let p = ui.painter();
        paint_cell(p, cell, true);
        if resp.hovered() && !read_only {
            // AE 26: the switch under the pointer sits in a black cell.
            p.rect_filled(cell.shrink(1.0), 1.5, Color32::BLACK);
        }
        if matches!(icon, Icon::Shy) {
            icons::paint(
                p,
                Rect::from_center_size(cell.center(), vec2(13.0, 13.0)),
                if on { Icon::ShyOn } else { Icon::Shy },
                ink,
            );
        } else if value == SwitchValue::Frames(FrameBlending::PixelMotion) {
            let stroke = Stroke::new(1.2, ink);
            for dy in [-2.0, 2.0] {
                p.arrow(
                    cell.center() + vec2(-4.0, dy + 1.0),
                    vec2(8.0, -2.0),
                    stroke,
                );
            }
        } else if on {
            icons::paint(
                p,
                Rect::from_center_size(cell.center(), vec2(12.0, 12.0)),
                icon,
                ink,
            );
        }
        resp
    }

    pub(super) fn finish_switch_drag(&mut self, input: SwitchInput, cx: &mut PanelContext<'_>) {
        let Some(drag) = &mut self.switch_drag else {
            return;
        };
        if input.cancel {
            self.switch_drag = None;
        } else if input.release {
            let mut layers = std::mem::take(&mut drag.changed);
            // AE: clicking the switch of one of several selected layers sets it
            // on all of them (a sweep sets only the rows it crosses).
            if layers.len() == 1 {
                let session = common::session(cx.resources);
                let s = session.lock();
                if s.selected_layers.len() > 1
                    && layers
                        .first()
                        .is_some_and(|l| s.selected_layers.contains(l))
                {
                    layers.extend(
                        s.selected_layers
                            .iter()
                            .filter(|l| switch_applies(cx.stage, l, drag.attr))
                            .cloned(),
                    );
                }
            }
            if !layers.is_empty() {
                set_switch(cx, &layers, drag.attr, drag.value);
            }
            self.switch_drag = None;
        } else if let Some(pos) = input.pos {
            drag.previous = pos;
        }
    }
}
