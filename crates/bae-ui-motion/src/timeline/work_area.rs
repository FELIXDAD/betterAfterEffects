//! The work area bar under the ruler, as After Effects 26.2.1 has it (measured with a
//! mouse, `docs/reference/ae/interaction/work-area.md`): an end or all of it drags, Shift
//! snaps, a double-click makes it the whole comp, a right-click has its menu.

use std::collections::HashSet;

use super::*;

/// How near Shift pulls (AE: 21 points, not 22).
const SNAP_PX: f32 = 21.5;
/// How far on both sides of an end it is caught.
const HANDLE: f32 = 6.0;

/// The work area in the words of the Info panel; the end is its last frame.
fn note(info: &CompInfo, (start, end): (Time, Time)) -> String {
    let last = (end - info.frame_duration()).max(start);
    let span = tr("Start: {start}, End: {end}")
        .replace("{start}", &common::timecode(info, start))
        .replace("{end}", &common::timecode(info, last));
    let long = tr("Work Area Duration: {d}");
    let long = long.replace("{d}", &common::duration_code(info, end - start));
    format!("{span}\n{long}")
}

impl TimelinePanel {
    /// The times Shift pulls an end of the work area to: the comp's ends, the time
    /// indicator, markers, the shown layers' In and Out points and open keyframes.
    fn work_area_targets(
        &mut self,
        stage: &Stage,
        info: &CompInfo,
        now: Time,
        end: bool,
    ) -> Vec<Time> {
        // AE: the end goes after the frame of the time indicator or a comp marker, so
        // that it is in; to a layer's marker it goes as it is.
        let after = if end {
            info.frame_duration()
        } else {
            Time::ZERO
        };
        let mut out = vec![Time::ZERO, info.duration, now + after];
        let markers = bae_motion::markers::markers_of(stage, &info.path);
        out.extend(markers.iter().map(|(_, t)| *t + after));
        let layers = self.layer_list(stage, &info.path);
        if let Some(shown) = &self.rows {
            let none = HashSet::new();
            out.extend(keys::shown_times(stage, &shown.rows, &layers.paths, &none));
        }
        out
    }

    /// The work area as it is dragged now, else the comp's.
    pub(super) fn plan_work_area(
        &mut self,
        ui: &Ui,
        stage: &Stage,
        info: &CompInfo,
        axis: &TimeAxis,
        now: Time,
    ) -> (Time, Time) {
        let area = (info.work_area.start, info.work_area.end);
        let (pointer, shift) = ui.input(|i| (i.pointer.interact_pos(), i.modifiers.shift));
        let (Some(Drag::WorkArea { origin, start, end }), Some(at)) = (&self.drag, pointer) else {
            return area;
        };
        let by = Time((f64::from(at.x - origin) * axis.per_point()) as i64);
        let (start, end) = (*start, *end);
        let frame = info.frame_duration();
        // All of it goes by its start (AE).
        let raw = if start { area.0 } else { area.1 } + by;
        let near = Time((f64::from(SNAP_PX) * axis.per_point()) as i64);
        let snapped = shift
            .then(|| self.work_area_targets(stage, info, now, !start))
            .and_then(|all| crate::graph::snap_to(raw, &all, near));
        let to = info
            .frame_rate
            .snap(snapped.unwrap_or(raw) + Time(frame.0 / 2));
        // One end stops a frame before the other; the whole area keeps its length and
        // stays in the comp.
        match (start, end) {
            (true, false) => (to.min(area.1 - frame).max(Time::ZERO), area.1),
            (false, true) => (area.0, to.max(area.0 + frame).min(info.duration)),
            _ => {
                let long = area.1 - area.0;
                let from = to.min(info.duration - long).max(Time::ZERO);
                (from, from + long)
            }
        }
    }

    /// The bar's ends, its middle and its menu; `bar` is where it is, `(start, end)` the
    /// area as it is dragged. The middle of one that is the whole comp is the ruler's (AE).
    pub(super) fn work_area_ui(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        info: &CompInfo,
        bar: Rect,
        (start, end): (Time, Time),
    ) {
        let area = (info.work_area.start, info.work_area.end);
        let whole = area == (Time::ZERO, info.duration);
        let (left, right, mid) = (bar.left(), bar.right(), bar.center().x);
        let part = |from: f32, to: f32| {
            Rect::from_min_max(pos2(from, bar.top() - 2.0), pos2(to, bar.bottom() + 2.0))
        };
        let (first, last) = ((left + HANDLE).min(mid), (right - HANDLE).max(mid));
        let id = ui.id().with("work_area");
        let drags = Sense::click_and_drag();
        let middle = ui
            .interact(
                part(first, last),
                id,
                if whole { Sense::hover() } else { drags },
            )
            .labeled(egui::WidgetType::Slider, tr("Work Area"));
        let from = ui
            .interact(part(left - HANDLE, first), id.with("start"), drags)
            .labeled(egui::WidgetType::Slider, tr("Start of the Work Area"));
        let to = ui
            .interact(part(last, right + HANDLE), id.with("end"), drags)
            .labeled(egui::WidgetType::Slider, tr("End of the Work Area"));
        if from.hovered() || to.hovered() || (middle.hovered() && !whole) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let primary = egui::PointerButton::Primary;
        for (part, start, end) in [
            (&middle, true, true),
            (&from, true, false),
            (&to, false, true),
        ] {
            // From where it was pressed, not where the pointer is once it moved far enough
            // to drag.
            let press = ui.input(|i| i.pointer.press_origin());
            if part.drag_started_by(primary)
                && let Some(at) = press.or(part.interact_pointer_pos())
            {
                let origin = at.x;
                self.drag = Some(Drag::WorkArea { origin, start, end });
            }
        }
        // AE: a click on the bar shows the area in the Info panel, a drag shows it as it goes.
        let dragged = matches!(self.drag, Some(Drag::WorkArea { .. }));
        if middle.clicked() || from.clicked() || to.clicked() || dragged {
            let text = note(info, (start, end));
            let mut s = session.lock();
            if s.info.note.as_ref().is_none_or(|(_, old)| *old != text) {
                s.info.note = Some((s.selected_layers.clone(), text));
            }
        }
        let set = |cx: &mut PanelContext<'_>, start: Time, end: Time| {
            let to = json!({"comp": info.path, "start": start, "end": end});
            cx.invoke_with("comp.set_work_area", to);
        };
        // AE: double-click the bar: the whole comp.
        if bae_ui::clicks::double_clicked(&middle) && !whole {
            set(cx, Time::ZERO, info.duration);
        }
        if dragged
            && [&middle, &from, &to]
                .iter()
                .any(|p| p.drag_stopped_by(primary))
        {
            self.drag = None;
            if (start, end) != area {
                set(cx, start, end);
            }
        }
        if !whole {
            common::context_menu(&middle, &mut |ui| {
                crate::context_menu::show(ui, cx, crate::context_menu::WORK_AREA);
            });
        }
    }
}
