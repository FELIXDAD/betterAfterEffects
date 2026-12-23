//! A paint stroke's own row (AE): its eye, its blend mode, and when it shows
//! as a bar that moves and trims like a layer's.

use super::*;

/// What a drag of the bar does.
#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Move,
    In,
    Out,
}

/// How near an end takes the end.
const EDGE: f32 = 5.0;

/// Whether AE's Timeline has an eye on the row of `prim`: a shape group or
/// item, a text animator or one of its selectors.
pub(super) fn has_eye(stage: &Stage, prim: &PrimPath) -> bool {
    let animator = stage.prim(prim).is_some_and(|v| {
        v.is_a(&bae_model::PrimType::TEXT_ANIMATOR) || v.is_a(&bae_model::PrimType::TEXT_SELECTOR)
    });
    animator || prim.parent().is_some_and(|p| p.name() == query::CONTENTS)
}

impl TimelinePanel {
    /// The eye of the layer content `prim`, on its row `rect`: off, it is not
    /// drawn. That of a locked layer is refused, and the status bar says why.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn eye(
        &self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        cols: &Cols,
        rect: Rect,
        base: Id,
        label: &str,
        prim: &PrimPath,
    ) {
        if !cols.visible(Column::Av) {
            return;
        }
        let view = cx.stage.prim(prim);
        let on = view
            .and_then(|v| query::static_value(&v, "enabled"))
            .and_then(|v| v.as_bool())
            != Some(false);
        let eye = Rect::from_min_size(
            pos2(rect.left() + cols.x(Column::Av), rect.top()),
            vec2(SW, ROW_H),
        );
        let resp = ui
            .interact(eye, base.with("eye"), Sense::click())
            .labeled_toggle(
                egui::WidgetType::Checkbox,
                &bae_ui::a11y::context(&[label, tr("Video")]),
                on,
            );
        if on {
            icons::paint(
                ui.painter(),
                Rect::from_center_size(eye.center(), vec2(12.0, 12.0)),
                Icon::Eye,
                color::ICON,
            );
        }
        if resp.clicked() {
            cx.invoke_with(
                "attr.set",
                json!({"path": prim, "attr": "enabled", "value": {"type": "bool", "value": !on}}),
            );
        }
    }

    /// The eye and the blend mode of `stroke`, on its row `rect`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stroke_switches(
        &self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        cols: &Cols,
        rect: Rect,
        base: Id,
        label: &str,
        stroke: &PrimPath,
    ) {
        let stage = cx.stage;
        let locked = query::locked_layer_of(stage, stroke).is_some();
        self.eye(ui, cx, cols, rect, base, label, stroke);
        // An Eraser takes away: it has no mode.
        let token = |attr: &str| {
            let view = stage.prim(stroke)?;
            query::static_value(&view, attr)?
                .as_str()
                .map(str::to_owned)
        };
        if token("tool").as_deref() == Some("eraser") {
            return;
        }
        let modes = crate::paint_panels::MODES;
        let current = token("mode").unwrap_or_else(|| "normal".to_owned());
        let names: Vec<&str> = modes.iter().map(|(_, n)| tr(n)).collect();
        let mut sel = modes.iter().position(|(t, _)| *t == current).unwrap_or(0);
        let before = sel;
        let r = Rect::from_min_size(
            pos2(
                rect.left() + cols.x(Column::Switches) + 2.0,
                rect.top() + 1.0,
            ),
            vec2(120.0, rect.height() - 2.0),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(r)
                .id_salt(base.with("stroke_mode")),
        );
        child.add_enabled_ui(!locked, |ui| {
            widgets::dropdown(ui, base.with("mode_dd"), &mut sel, &names, r.width()).labeled_value(
                egui::WidgetType::ComboBox,
                &bae_ui::a11y::context(&[label, tr("Mode")]),
                names.get(sel).copied().unwrap_or(""),
            );
        });
        if sel != before {
            cx.invoke_with(
                "attr.set",
                json!({"path": stroke, "attr": "mode", "value": {"type": "enum", "value": modes[sel].0}}),
            );
        }
    }

    /// `stroke`'s duration bar in the time graph.
    // (Tests read the bars drawn.)
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(not(test), allow(clippy::needless_pass_by_ref_mut))]
    pub(super) fn stroke_bar(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        info: &CompInfo,
        axis: &TimeAxis,
        rect: Rect,
        label: &str,
        stroke: &PrimPath,
        selected: bool,
    ) {
        let stage = cx.stage;
        let Some(layer) = query::owning_layer(stage, stroke) else {
            return;
        };
        let time = |attr: &str| {
            let view = stage.prim(stroke)?;
            query::static_value(&view, attr)?.as_time()
        };
        let (Some(from), Some(to)) = (time("in_point"), time("out_point")) else {
            return;
        };
        // On a reversed layer the end is the earlier one.
        let comp = |t: Time| query::to_comp_time(stage, stroke, t);
        let reversed = comp(to) < comp(from);
        let (mut a, mut b) = (comp(from).min(comp(to)), comp(from).max(comp(to)));
        let graph = Rect::from_min_max(pos2(axis.left, rect.top()), rect.max);
        let bar_of = |a: Time, b: Time| {
            Rect::from_min_max(
                pos2(axis.x(a), rect.top() + 2.0),
                pos2(axis.x(b), rect.bottom() - 3.0),
            )
        };
        let bar = bar_of(a, b);
        let id = ui.id().with(("stroke_bar", stroke.as_str()));
        let touch = bar.expand2(vec2(3.0, 0.0)).intersect(graph);
        if touch.width() <= 0.0 {
            return;
        }
        let resp = ui
            .interact(touch, id, Sense::click_and_drag())
            .labeled_toggle(
                egui::WidgetType::Other,
                &bae_ui::a11y::context(&[label, tr("Duration Bar")]),
                selected,
            );
        let grab_at = |x: f32| {
            if (x - bar.left()).abs() <= EDGE {
                Grab::In
            } else if (x - bar.right()).abs() <= EDGE {
                Grab::Out
            } else {
                Grab::Move
            }
        };
        if resp.hover_pos().is_some_and(|p| grab_at(p.x) != Grab::Move) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let locked = query::is_locked(stage, &layer);
        if resp.drag_started_by(egui::PointerButton::Primary)
            && !locked
            && let Some(p) = ui
                .input(|i| i.pointer.press_origin())
                .or(resp.interact_pointer_pos())
        {
            ui.data_mut(|d| d.insert_temp(id, (grab_at(p.x), p.x)));
        }
        let drag = ui.data(|d| d.get_temp::<(Grab, f32)>(id));
        if let Some((grab, origin)) = drag {
            // Whole frames, at least one long.
            let frame = info.frame_duration();
            let x = ui.input(|i| i.pointer.latest_pos()).map_or(origin, |p| p.x);
            let moved = f64::from(x - origin) * axis.per_point() / frame.0.max(1) as f64;
            let d = Time(moved.round() as i64 * frame.0);
            match grab {
                Grab::Move => {
                    a += d;
                    b += d;
                }
                Grab::In => a = (a + d).min(b - frame),
                Grab::Out => b = (b + d).max(a + frame),
            }
            if resp.drag_stopped() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                ui.data_mut(|data| data.remove::<(Grab, f32)>(id));
                if resp.drag_stopped() && d != Time::ZERO {
                    let layer_time = |t: Time| query::to_key_time(stage, stroke, t);
                    let (first, last) = if reversed { (b, a) } else { (a, b) };
                    cx.invoke_with(
                        "paint.set_span",
                        json!({"stroke": stroke, "in_point": layer_time(first), "out_point": layer_time(last)}),
                    );
                }
            }
        }
        #[cfg(test)]
        self.last_bars.push((stroke.clone(), bar));
        let c = theme::layer_bar_color(label_of(stage, &layer), selected);
        let shown = bar_of(a, b).intersect(graph);
        ui.painter().with_clip_rect(graph).rect_filled(
            shown,
            0.0,
            theme::lerp(c, Color32::BLACK, 0.25),
        );
    }
}
