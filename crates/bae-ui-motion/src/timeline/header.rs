//! The time header (current time, ruler, work area, CTI) and the footer.

use super::*;

/// AE 26's Frame Render Time value.
const RENDER_TIME: egui::Color32 = egui::Color32::from_rgb(0x5d, 0xd9, 0xae);
/// The same green, darker, for the Light appearance: the mint above is
/// barely 1.3:1 on Light's pale panel gray (only grays follow the
/// appearance, so it has to be chosen here).
const RENDER_TIME_LIGHT: egui::Color32 = egui::Color32::from_rgb(0x0e, 0x66, 0x46);

/// The Frame Render Time value's color in appearance `a`.
fn render_time_color(a: theme::Appearance) -> egui::Color32 {
    match a {
        theme::Appearance::Light => RENDER_TIME_LIGHT,
        theme::Appearance::Darkest | theme::Appearance::Dark => RENDER_TIME,
    }
}
/// The ruler's ticks.
const TICK: egui::Color32 = egui::Color32::from_rgb(0x5f, 0x5f, 0x5f);

/// How wide the blue ends of the work area bar are.
const WORK_AREA_CAP: f32 = 5.0;

/// AE's blue half-pill handles, `w` wide, 1 pt outside both ends of `bar`.
fn handle_caps(p: &egui::Painter, bar: Rect, w: f32) {
    let r = (w as u8).min((bar.height() / 2.0) as u8);
    let left = Rect::from_min_max(
        pos2(bar.left() - 1.0 - w, bar.top()),
        pos2(bar.left() - 1.0, bar.bottom()),
    );
    let right = Rect::from_min_max(
        pos2(bar.right() + 1.0, bar.top()),
        pos2(bar.right() + 1.0 + w, bar.bottom()),
    );
    p.rect_filled(
        left,
        egui::CornerRadius {
            nw: r,
            sw: r,
            ne: 0,
            se: 0,
        },
        color::ACCENT,
    );
    p.rect_filled(
        right,
        egui::CornerRadius {
            nw: 0,
            sw: 0,
            ne: r,
            se: r,
        },
        color::ACCENT,
    );
}

/// The zoom slider's track.
const ZOOM_TRACK: egui::Color32 = egui::Color32::from_rgb(0x4b, 0x4b, 0x4b);

/// Ruler step in frames so labels are at least `min_px` apart.
pub(super) fn ruler_step(axis: &TimeAxis, info: &CompInfo, min_px: f32) -> i64 {
    let fps = info.frame_rate.as_f64().round().max(1.0) as i64;
    let frame_px = (info.frame_duration().0 as f64 / axis.per_point()) as f32;
    let candidates = [
        1,
        2,
        5,
        10,
        fps / 2,
        fps,
        2 * fps,
        5 * fps,
        10 * fps,
        30 * fps,
        60 * fps,
        300 * fps,
        600 * fps,
    ];
    candidates
        .into_iter()
        .filter(|c| *c > 0)
        .find(|c| *c as f32 * frame_px >= min_px)
        .unwrap_or(600 * fps)
}

/// AE 26's ruler labels: seconds and frames ("00:15f", "01:00f") while the
/// step is under a second, whole seconds ("05s") above; minutes in front past
/// one ("1:05s").
pub(super) fn ruler_label(frame: i64, info: &CompInfo, step: i64) -> String {
    let fps = info.frame_rate.as_f64().round().max(1.0) as i64;
    let (secs, f) = (frame.div_euclid(fps), frame.rem_euclid(fps));
    let (m, s) = (secs / 60, secs % 60);
    let sec = if m > 0 {
        format!("{m}:{s:02}")
    } else {
        format!("{s:02}")
    };
    if step < fps {
        format!("{sec}:{f:02}f")
    } else {
        format!("{sec}s")
    }
}

impl TimelinePanel {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn header(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        info: &CompInfo,
        head: Rect,
        colrow: Rect,
        cols: &Cols,
        axis: &TimeAxis,
        now: Time,
    ) {
        let p = ui.painter().clone();
        let show_both = crate::prefs::current(cx.resources)
            .bool("appearance.show_both_timecode_and_frames_in_timeline");
        let project = PrimPath::new(bae_motion::project_settings::PROJECT).expect("project path");
        let frames_first = cx
            .stage
            .prim(&project)
            .and_then(|v| query::static_value(&v, "time_display"))
            .is_some_and(|v| v.as_str() == Some("frames"));
        let start_frame = info.frame_rate.time_to_frame(info.display_start);
        let frames = widgets::TimeFormat {
            fps: info.frame_rate.as_f64(),
            display: widgets::TimeDisplay::Frames { start: 0 },
            drop_frame: false,
        }
        .format(common::frame_of(info, now + info.display_start));
        let tc_text = common::timecode(info, now);
        let (primary, alternate) = if frames_first {
            (frames, tc_text)
        } else {
            (tc_text, frames)
        };
        // AE 26: the time in blue, 15 pt, the frames under it in dark blue.
        let tc = Rect::from_min_size(head.min + vec2(13.0, 0.0), vec2(84.0, head.height() - 1.0));
        // AE: a click on the time makes it a field; Enter goes to the typed
        // time ("+20" frames on, "300" = 3:00, "013417" = 1:34:17).
        if let Some(buf) = &mut self.time_edit {
            let field = Rect::from_min_size(tc.min + vec2(-2.0, 3.0), vec2(tc.width(), 20.0));
            if let Some(done) = common::rename_field(ui, field, buf, ui.id().with("time_edit")) {
                if let Some(frame) = done.and_then(|text| {
                    let current = info.frame_rate.time_to_frame(now);
                    crate::dialogs::go_to_time::target(info, current, &text)
                }) {
                    let mut s = session.lock();
                    s.stop();
                    s.set_time(info, info.frame_rate.frame_to_time(frame));
                }
                self.time_edit = None;
            }
        } else {
            p.text(
                pos2(tc.left(), head.top() + if show_both { 7.5 } else { 15.0 }),
                Align2::LEFT_CENTER,
                &primary,
                theme::font(15.0),
                color::ACCENT,
            );
        }
        if show_both {
            p.text(
                pos2(tc.left() - 2.0, head.top() + 22.0),
                Align2::LEFT_CENTER,
                format!("{alternate} ({:.2} fps)", info.frame_rate.as_f64()),
                theme::small(),
                color::ACCENT_DARK,
            );
        }
        // The line under the header.
        p.hline(
            head.x_range(),
            head.bottom() - 0.5,
            Stroke::new(1.0, color::SEPARATOR),
        );
        if self.time_edit.is_none() {
            let tresp = ui
                .interact(tc, ui.id().with("cti_scrub"), Sense::click_and_drag())
                .labeled_value(egui::WidgetType::DragValue, tr("Current Time"), &primary);
            // A click or an accessibility focus opens it for typing.
            if tresp.clicked() || bae_ui::a11y::focus_requested(&tresp) {
                self.time_edit = Some(primary.clone());
                ui.data_mut(|d| d.remove::<bool>(ui.id().with("time_edit")));
            }
            if tresp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if tresp.dragged_by(egui::PointerButton::Primary) {
                let frames = (tresp.drag_delta().x / 3.0).round() as i64;
                if frames != 0 {
                    let mut s = session.lock();
                    s.stop();
                    s.set_time(info, now + Time(info.frame_duration().0 * frames));
                }
            }
        }

        // Search field, between the current time and the comp switches
        // (AE 26: from 100 pt to 374 pt, 18 pt high).
        let left = head.left() + 100.0;
        let right = (head.left() + 374.0).min(head.left() + cols.viewport - 6.5 * 24.0);
        if right - left > 60.0 {
            self.search_ui(
                ui,
                Rect::from_min_max(pos2(left, head.top() + 4.0), pos2(right, head.top() + 22.0)),
            );
        }

        // Graph Editor switch (AE's comp button; Shift+F3), 21.5 pt left of
        // the time ruler; the other switches 24 pt apart.
        let ge = Rect::from_center_size(
            pos2(head.left() + cols.viewport - 21.5, head.top() + 13.0),
            vec2(20.0, 20.0),
        );
        let gresp = ui.interact(ge, ui.id().with("graph_editor_switch"), Sense::click());
        if gresp.clicked() {
            self.graph_mode = !self.graph_mode;
            session.lock().graph_editor = self.graph_mode;
        }
        let on = self.graph_mode;
        let gresp = gresp.labeled_toggle(egui::WidgetType::Button, tr("Graph Editor"), on);
        if on {
            ui.painter().rect_filled(ge, 2.0, color::BUTTON_ON);
        }
        icons::paint(
            ui.painter(),
            ge.shrink(2.0),
            Icon::GraphEditor,
            if on {
                color::ACCENT
            } else if gresp.hovered() {
                color::TEXT_STRONG
            } else {
                color::ICON
            },
        );
        gresp.on_hover_text(tr("Graph Editor"));

        // AE's order: Draft 3D, the Mini-Flowchart, Hide Shy Layers, Frame
        // Blending, Motion Blur, Graph Editor.
        let flow = ge.translate(vec2(-4.0 * 24.0, 0.0));
        let title = tr("Composition Mini-Flowchart");
        let button = ui
            .interact(flow, ui.id().with("mini_flow"), Sense::click())
            .labeled(egui::WidgetType::Button, title);
        icons::paint(&p, flow.shrink(2.0), Icon::MiniFlowchart, color::ICON);
        if button.on_hover_text(title).clicked() {
            cx.invoke(ids::MINI_FLOW);
        }

        // The comp switches left of it, AE's order: Draft 3D, Hide Shy Layers,
        // Frame Blending, Motion Blur.
        for (i, (attr, icon, name, tip, enabled)) in [
            (
                "motion_blur",
                Icon::MotionBlur,
                "Enable Motion Blur",
                "Enables Motion Blur for all layers with the Motion Blur switch set",
                true,
            ),
            (
                "frame_blending",
                Icon::FrameBlend,
                "Enable Frame Blending",
                "Enables Frame Blending for all layers with the Frame Blend switch set",
                true,
            ),
            (
                "hide_shy_layers",
                Icon::Shy,
                "Hide Shy Layers",
                "Hides all layers for which the Shy switch is set",
                true,
            ),
            (
                "draft_3d",
                Icon::FastPreview,
                "Draft 3D",
                "Turn fast 3D previews on or off",
                true,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            // Draft 3D sits left of the Mini-Flowchart.
            let slot = if i == 3 { 5.0 } else { i as f32 + 1.0 };
            let r = ge.translate(vec2(-24.0 * slot, 0.0));
            let on = enabled && bool_attr(cx.stage, &info.path, attr);
            let mut cell = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(r)
                    .id_salt(("comp_switch", attr)),
            );
            if !enabled {
                cell.disable();
            }
            let resp = cell
                .interact(r, cell.id().with("button"), Sense::click())
                .labeled_toggle(egui::WidgetType::Button, tr(name), on);
            if on {
                ui.painter().rect_filled(r, 2.0, color::BUTTON_ON);
            }
            let c = if !enabled {
                color::ICON_DIM
            } else if on {
                color::ACCENT
            } else if resp.hovered() {
                color::TEXT_STRONG
            } else {
                color::ICON
            };
            icons::paint(ui.painter(), r.shrink(2.0), icon, c);
            if enabled && resp.clicked() {
                cx.invoke_with(
                    "attr.set",
                    json!({"path": info.path, "attr": attr, "value": {"type": "bool", "value": !on}}),
                );
            }
            resp.on_hover_text(tr(tip));
        }

        // Column headers (right-click: AE's Hide This / Columns ▸ menu).
        let clip = ui.clip_rect();
        let mut outline_clip = clip;
        outline_clip.max.x = outline_clip.max.x.min(axis.left - 2.0);
        ui.set_clip_rect(outline_clip);
        let p = ui.painter();
        p.rect_filled(colrow, 0.0, color::PANEL);
        p.hline(
            colrow.x_range(),
            colrow.bottom() - 0.5,
            Stroke::new(1.0, color::SEPARATOR),
        );
        let l = colrow.left();
        let cy = colrow.center().y;
        for (i, icon) in [Icon::Eye, Icon::Speaker, Icon::Solo, Icon::Lock]
            .into_iter()
            .enumerate()
            .filter(|_| cols.visible(Column::Av))
        {
            icons::paint(
                p,
                Rect::from_center_size(
                    pos2(l + cols.x(Column::Av) + SW * (i as f32 + 0.5), cy),
                    vec2(12.0, 12.0),
                ),
                icon,
                color::ICON,
            );
        }
        if cols.visible(Column::Label) {
            icons::paint(
                p,
                Rect::from_center_size(pos2(l + cols.x(Column::Label) + 5.5, cy), vec2(13.0, 13.0)),
                Icon::Tag,
                color::ICON,
            );
        }
        if cols.visible(Column::Index) {
            p.text(
                pos2(l + cols.x(Column::Index) + 6.0, cy),
                Align2::LEFT_CENTER,
                "#",
                theme::small(),
                color::TEXT,
            );
        }
        p.text(
            pos2(l + cols.x(Column::Name) + 8.0, cy),
            Align2::LEFT_CENTER,
            tr(if self.columns.layer_names {
                "Layer Name"
            } else {
                "Source Name"
            }),
            theme::small(),
            color::TEXT,
        );
        let switch_icons = [
            Icon::Shy,
            Icon::Collapse,
            Icon::Quality,
            Icon::Fx,
            Icon::FrameBlend,
            Icon::MotionBlur,
            Icon::Adjustment,
            Icon::Cube,
        ];
        for (i, icon) in switch_icons
            .into_iter()
            .enumerate()
            .filter(|_| cols.visible(Column::Switches))
        {
            icons::paint(
                p,
                Rect::from_center_size(
                    pos2(l + cols.x(Column::Switches) + SW * (i as f32 + 0.5), cy),
                    vec2(12.0, 12.0),
                ),
                icon,
                color::ICON_DIM,
            );
        }
        if cols.visible(Column::Modes) {
            for (x, title) in [
                (4.0, "Mode"),
                (96.0 + 4.0 + 5.0, "T"),
                (96.0 + SW + 8.0, "Track Matte"),
            ] {
                p.text(
                    pos2(l + cols.x(Column::Modes) + x, cy),
                    Align2::LEFT_CENTER,
                    tr(title),
                    theme::small(),
                    color::TEXT,
                );
            }
        }
        if cols.visible(Column::Parent) {
            p.text(
                pos2(l + cols.x(Column::Parent) + PARENT_PAD, cy),
                Align2::LEFT_CENTER,
                tr("Parent & Link"),
                theme::small(),
                color::TEXT,
            );
        }

        for c in [
            Column::Comment,
            Column::Keys,
            Column::RenderTime,
            Column::In,
            Column::Out,
            Column::Duration,
            Column::Stretch,
        ] {
            if cols.visible(c) {
                widgets::clipped_text(
                    p,
                    pos2(l + cols.x(c) + 3.0, cy),
                    tr(c.title()),
                    theme::small(),
                    color::TEXT,
                    cols.width(c) - 6.0,
                );
            }
        }
        self.columns.header_controls(ui, colrow, cols);

        ui.set_clip_rect(clip);

        // AE's time graph header, top to bottom: the time navigator, the ruler
        // (labels over ticks, CTI handle), and in the column-title row the work
        // area bar with the cache line under it.
        let ruler = Rect::from_min_max(
            pos2(axis.left, head.top()),
            pos2(head.right(), colrow.bottom()),
        );
        let p = ui.painter().with_clip_rect(ruler);
        p.rect_filled(ruler, 0.0, color::PANEL);
        // AE 26's ruler, from the head's top: the time navigator (8 pt in
        // a black outline, 1 pt down), labels centered 18.5 pt down, ticks
        // ending 30 pt down over a black rule, then the work area bar.
        let nav_y = head.top() + 2.0;
        let total = info.duration.0.max(1) as f32;
        let span = Rect::from_min_max(
            pos2(axis.left + PAD, nav_y),
            pos2(axis.left + axis.width - PAD, nav_y + 8.0),
        );
        let nav = Rect::from_min_max(
            pos2(
                span.left() + span.width() * (axis.start.0 as f32 / total).clamp(0.0, 1.0),
                span.top(),
            ),
            pos2(
                span.left()
                    + span.width() * ((axis.start + axis.span).0 as f32 / total).clamp(0.0, 1.0),
                span.bottom(),
            ),
        );
        p.rect_filled(nav, 0.0, color::NAVIGATOR);
        p.rect_stroke(
            nav,
            0.0,
            Stroke::new(1.0, color::APP_BG),
            egui::StrokeKind::Outside,
        );
        // AE: blue half-pills just outside the bar's ends.
        handle_caps(&p, nav, 6.0);
        // Dragging the navigator's middle scrolls, its ends zoom; a
        // double-click zooms to frames and back, Shift-double-click toggles
        // the whole comp (AE).
        let nav_resp = ui
            .interact(
                nav.expand2(vec2(6.0, 1.0)),
                ui.id().with("time_navigator"),
                Sense::click_and_drag(),
            )
            .labeled(egui::WidgetType::Slider, tr("Time Navigator"));
        #[cfg(test)]
        {
            self.last_navigator = Some(nav);
        }
        if bae_ui::clicks::double_clicked(&nav_resp) {
            let shift = ui.input(|i| i.modifiers.shift);
            let id = if shift {
                actions::ids::ZOOM_TOGGLE
            } else {
                actions::ids::ZOOM_FRAMES
            };
            self.run_queued(id, cx.stage, session);
        }
        if nav_resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = ui
                .input(|i| i.pointer.press_origin())
                .or(nav_resp.interact_pointer_pos())
        {
            // The ends are the caps just outside the bar.
            let near_start = pos.x < nav.left() + 1.0;
            let near_end = pos.x > nav.right() - 1.0;
            self.drag = Some(Drag::Navigator {
                origin: pos.x,
                from: (axis.start, axis.start + axis.span),
                start: !near_end,
                end: !near_start,
            });
        }
        if let Some(Drag::Navigator {
            origin,
            from,
            start,
            end,
        }) = self.drag.clone()
            && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
        {
            let d = Time(((pos.x - origin) / span.width().max(1.0) * total) as i64);
            if start && end {
                self.scroll = (from.0 + d).max(Time::ZERO);
            } else {
                let (a, b) = if start {
                    ((from.0 + d).clamp(Time::ZERO, from.1), from.1)
                } else {
                    (from.0, (from.1 + d).clamp(from.0, info.duration))
                };
                self.fit_span(info, a, b, 1.0);
                // Keep the edge that is not dragged where it was.
                let span = self.axis(info, 0.0, 1000.0).span;
                self.scroll = if start { b - span } else { a };
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.drag = None;
            }
        }
        // Work area bar (15 pt between black rules).
        let wa_top = head.top() + 31.0;
        // The marker bin lies over the end of the comp: an end of the work area there shows,
        // and is caught, beside it.
        let beside_bin = |x: f32| match x <= ruler.right() {
            true => x.min(ruler.right() - super::markers::BIN_WIDTH - WORK_AREA_CAP - 1.0),
            false => x,
        };
        let work_area = |start, end| {
            let (left, right) = (axis.x(start), axis.x(end));
            Rect::from_min_max(
                pos2(left, wa_top),
                pos2(beside_bin(right).max(left), wa_top + 15.0),
            )
        };
        let wa = work_area(info.work_area.start, info.work_area.end);
        let (mut ws, mut we) = (info.work_area.start, info.work_area.end);
        if let Some(Drag::WorkArea { origin, start, end }) = &self.drag
            && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
        {
            let d = Time(((pos.x - origin) as f64 * axis.per_point()) as i64);
            let frame = info.frame_duration();
            let snap = |t: Time| info.frame_rate.snap(t + Time(frame.0 / 2));
            // One end stops a frame before the other; the whole area keeps its
            // length and stays in the comp.
            (ws, we) = match (*start, *end) {
                (true, false) => (snap(ws + d).min(we - frame).max(Time::ZERO), we),
                (false, true) => (ws, snap(we + d).max(ws + frame).min(info.duration)),
                _ => {
                    let from = snap(ws + d).min(info.duration - (we - ws));
                    let from = from.max(Time::ZERO);
                    (from, from + (we - ws))
                }
            };
        }
        p.rect_filled(
            Rect::from_min_max(
                pos2(ruler.left(), wa.top()),
                pos2(ruler.right(), wa.bottom()),
            ),
            0.0,
            color::TIMELINE_BG,
        );
        let wa_draw = work_area(ws, we);
        p.rect_filled(wa_draw, 0.0, color::WORK_AREA);
        p.hline(
            wa_draw.x_range(),
            wa_draw.top() + 0.5,
            Stroke::new(1.0, bae_ui::theme::brighten(color::WORK_AREA, 16)),
        );
        handle_caps(&p, wa_draw, WORK_AREA_CAP);
        for y in [wa.top() - 0.5, wa.bottom() + 0.5] {
            p.hline(ruler.x_range(), y, Stroke::new(1.0, color::APP_BG));
        }
        p.hline(
            ruler.x_range(),
            colrow.bottom() - 0.5,
            Stroke::new(1.0, color::SEPARATOR),
        );
        // Ticks: labels centred over them (AE).
        // AE puts labels about 50 pt apart.
        let step = ruler_step(axis, info, 48.0);
        let first = info.frame_rate.time_to_frame(axis.start) / step * step;
        let mut f = first;
        let tick_y = head.top() + 30.0;
        let fps = info.frame_rate.as_f64().round().max(1.0) as i64;
        loop {
            let t = info.frame_rate.frame_to_time(f);
            if t > axis.start + axis.span {
                break;
            }
            let x = axis.x(t);
            // AE: a tick under each label only, longer on whole seconds.
            let len = if (start_frame + f) % fps == 0 {
                7.0
            } else {
                5.0
            };
            p.vline(x, (tick_y - len)..=tick_y, Stroke::new(1.0, TICK));
            p.text(
                pos2(x, head.top() + 18.5),
                Align2::CENTER_CENTER,
                if frames_first {
                    (start_frame + f).to_string()
                } else {
                    ruler_label(start_frame + f, info, step)
                },
                theme::small(),
                color::TEXT,
            );
            f += step;
        }
        if self.display.cache {
            // Green segments under the work area bar, one per cached run (AE-UI-064).
            for span in session
                .lock()
                .cached_frames(&info.path, cx.stage.revision())
            {
                p.hline(
                    axis.x(span.start)..=axis.x(span.end),
                    wa.bottom() + 2.5,
                    Stroke::new(3.0, egui::Color32::from_rgb(0x10, 0xc0, 0x20)),
                );
            }
        }
        // CTI handle on the ruler; its line runs down through the work area.
        let x = axis.x(now);
        let handle_bottom = head.top() + 30.0;
        p.add(Shape::convex_polygon(
            vec![
                pos2(x - 5.0, handle_bottom - 14.0),
                pos2(x + 5.0, handle_bottom - 14.0),
                pos2(x + 5.0, handle_bottom - 6.0),
                pos2(x, handle_bottom),
                pos2(x - 5.0, handle_bottom - 6.0),
            ],
            color::PLAYHEAD,
            Stroke::NONE,
        ));
        p.vline(
            x,
            handle_bottom - 6.0..=ruler.bottom(),
            Stroke::new(1.0, color::PLAYHEAD),
        );

        // Interaction: work area handles, then the ruler (CTI).
        let handle_w = 6.0;
        let wa_resp = ui
            .interact(
                wa.expand2(vec2(handle_w, 2.0)),
                ui.id().with("work_area"),
                Sense::click_and_drag(),
            )
            .labeled(egui::WidgetType::Slider, tr("Work Area"));
        let ruler_resp = ui
            .interact(
                Rect::from_min_max(
                    pos2(ruler.left(), nav.bottom() + 1.0),
                    pos2(ruler.right(), head.bottom()),
                ),
                ui.id().with("ruler"),
                Sense::click_and_drag(),
            )
            .labeled(egui::WidgetType::Slider, tr("Time Ruler"));
        if wa_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        // What was pressed, not where the pointer is once it moved far enough to
        // drag: off the end by then, which moved both.
        if wa_resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = ui
                .input(|i| i.pointer.press_origin())
                .or(wa_resp.interact_pointer_pos())
        {
            let near_start = (pos.x - wa.left()).abs() <= handle_w;
            let near_end = (pos.x - wa.right()).abs() <= handle_w;
            // Both, on a short one: the nearer.
            let to_start = (pos.x - wa.left()).abs() < (pos.x - wa.right()).abs();
            let (near_start, near_end) = match (near_start, near_end) {
                (true, true) => (to_start, !to_start),
                near => near,
            };
            self.drag = Some(Drag::WorkArea {
                origin: pos.x,
                start: near_start || !near_end,
                end: near_end || !near_start,
            });
        }
        #[cfg(test)]
        {
            self.last_work_area = Some(wa);
        }
        // AE: a click on the work area shows it in the Info panel.
        if wa_resp.clicked() {
            let (start, end) = (info.work_area.start, info.work_area.end);
            let note = format!(
                "{}\n{}",
                tr("Start: {start}, End: {end}")
                    .replace("{start}", &common::timecode(info, start))
                    .replace(
                        "{end}",
                        &common::timecode(info, (end - info.frame_duration()).max(start)),
                    ),
                tr("Work Area Duration: {d}")
                    .replace("{d}", &common::duration_code(info, end - start)),
            );
            let mut s = session.lock();
            s.info.note = Some((s.selected_layers.clone(), note));
        }
        // AE: double-click the work area: the whole comp.
        if bae_ui::clicks::double_clicked(&wa_resp)
            && (info.work_area.start, info.work_area.end) != (Time::ZERO, info.duration)
        {
            cx.invoke_with(
                "comp.set_work_area",
                json!({"comp": info.path, "start": Time::ZERO, "end": info.duration}),
            );
        }
        if wa_resp.drag_stopped_by(egui::PointerButton::Primary)
            && matches!(self.drag, Some(Drag::WorkArea { .. }))
        {
            self.drag = None;
            if (ws, we) != (info.work_area.start, info.work_area.end) {
                cx.invoke_with(
                    "comp.set_work_area",
                    json!({"comp": info.path, "start": ws, "end": we}),
                );
            }
        }
        if (ruler_resp.clicked() || ruler_resp.dragged_by(egui::PointerButton::Primary))
            && let Some(pos) = ruler_resp.interact_pointer_pos()
        {
            let sound = ui.input(|i| i.modifiers.command);
            if sound {
                session.retry_audio();
            }
            let mut t = axis.t(pos.x);
            // Shift: snap to keyframes, markers, in / out points and the work
            // area (AE).
            if ui.input(|i| i.modifiers.shift) {
                let now = session.lock().time(&info.path);
                // The targets start with the current time: the CTI itself.
                let targets: Vec<Time> = super::layer_bar::bar_targets(cx.stage, info, now, &[])
                    .into_iter()
                    .skip(1)
                    .collect();
                let tol = Time((f64::from(super::layer_bar::SNAP_PX) * axis.per_point()) as i64);
                if let Some(snap) = crate::graph::snap_to(t, &targets, tol) {
                    t = snap;
                }
            }
            let mut s = session.lock();
            if !self.display.live
                && ruler_resp.dragged_by(egui::PointerButton::Primary)
                && s.held_viewer_time.is_none()
            {
                s.held_viewer_time = Some((info.path.clone(), now));
            }
            s.scrub_to(cx, info, t, sound);
            self.drag = Some(Drag::Cti);
        }
        if ruler_resp.drag_stopped_by(egui::PointerButton::Primary) {
            session.lock().held_viewer_time = None;
            session.lock().stop();
            self.drag = None;
        }
        // Comp markers on the work area row, the marker bin at its right end (AE);
        // drawn last, so they take the clicks.
        let strip = Rect::from_min_max(
            pos2(ruler.left(), wa.top()),
            pos2(ruler.right(), wa.bottom()),
        );
        self.comp_markers_ui(ui, cx, session, info, axis, strip);
    }

    /// AE 26's bar under the Timeline: 19 pt, a black rule on its second
    /// row under the outline and the zoom slider; the pane buttons, Frame
    /// Render Time, Toggle Switches / Modes (under the switch columns,
    /// `switches_x`) and the zoom slider at the time graph's left.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn footer(
        &mut self,
        ui: &Ui,
        foot: Rect,
        info: &CompInfo,
        axis: &TimeAxis,
        now: Time,
        graph_left: f32,
        switches_x: Option<f32>,
        render_time: Option<std::time::Duration>,
    ) {
        ui.painter().rect_filled(foot, 0.0, color::PANEL);
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2(foot.left(), foot.top() + 1.0),
                pos2((graph_left + 105.0).min(foot.right()), foot.top() + 2.0),
            ),
            0.0,
            color::APP_BG,
        );
        // Contents center on the bar (AE: 9.5 pt down).
        let mid = foot.top() + 9.5;
        // AE's pane buttons at the bottom left: show or hide the Layer Switches,
        // Transfer Controls (Modes), In/Out/Duration/Stretch and Render Time
        // columns, highlighted while shown.
        const PANES: [(Icon, &str, &[Column]); 4] = [
            (
                Icon::PaneSwitches,
                "Expand or Collapse the Layer Switches pane",
                &[Column::Switches],
            ),
            (
                Icon::PaneModes,
                "Expand or Collapse the Transfer Controls pane",
                &[Column::Modes],
            ),
            (
                Icon::PaneInOut,
                "Expand or Collapse the In/Out/Duration/Stretch panes",
                &[Column::In, Column::Out, Column::Duration, Column::Stretch],
            ),
            (
                Icon::PaneRenderTime,
                "Expand or Collapse the Render Time pane",
                &[Column::RenderTime],
            ),
        ];
        let size = 15.0;
        let mut x = foot.left() + 6.0;
        for (i, (icon, label, cols)) in PANES.into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, mid - size / 2.0), vec2(size, size));
            x += size + 4.0;
            let shown = cols.iter().any(|c| self.columns.visible(*c));
            let resp = ui
                .interact(r, ui.id().with(("pane", i)), Sense::click())
                .labeled_toggle(egui::WidgetType::Button, tr(label), shown)
                .on_hover_text(tr(label));
            if shown {
                ui.painter().rect_filled(r, 2.0, color::BUTTON_ON);
            }
            icons::paint(
                ui.painter(),
                r.shrink(2.0),
                icon,
                if shown || resp.hovered() {
                    color::ICON
                } else {
                    color::ICON_DIM
                },
            );
            if resp.clicked() {
                self.columns.toggle_pane(cols);
            }
            #[cfg(test)]
            {
                self.last_panes[i] = Some(r);
            }
        }
        // Frame Render Time: the viewer's last rendered frame (AE: green ms).
        let p = ui.painter().with_clip_rect(foot);
        let label_x = foot.left() + 106.0;
        let label = tr("Frame Render Time:");
        let r = p.text(
            pos2(label_x, mid),
            Align2::LEFT_CENTER,
            label,
            theme::body(),
            color::TEXT,
        );
        let ms = render_time.map_or(0, |d| d.as_millis());
        let r = p.text(
            pos2(r.right() + 9.0, mid),
            Align2::LEFT_CENTER,
            format!("{ms}{}", tr("ms")),
            theme::body(),
            // A light skin needs the dark green as much as the Light theme.
            render_time_color(if theme::is_light() {
                theme::Appearance::Light
            } else {
                theme::appearance()
            }),
        );
        // Toggle Switches / Modes (AE's button under the switch columns; F4).
        let text = tr("Toggle Switches / Modes");
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), theme::body(), color::TEXT);
        let bx = switches_x
            .map_or(r.right() + 40.0, |x| x + 4.0)
            .max(r.right() + 20.0);
        let b = Rect::from_min_size(pos2(bx, mid - 8.0), vec2(galley.size().x, 16.0));
        let resp = ui
            .interact(b, ui.id().with("toggle_switches_modes"), Sense::click())
            .labeled(egui::WidgetType::Button, text);
        if b.right() < graph_left {
            p.galley_with_override_text_color(
                pos2(b.left(), mid - galley.size().y / 2.0),
                galley,
                if resp.hovered() {
                    color::TEXT_STRONG
                } else {
                    color::TEXT
                },
            );
        }
        if resp.clicked() {
            self.columns.toggle_switches_modes();
        }
        // Zoom slider (AE 26): small mountain, a ring on a thin track, big
        // mountain, at the time graph's left.
        let gl = graph_left;
        icons::paint(
            &p,
            Rect::from_center_size(pos2(gl + 8.0, mid), vec2(12.0, 12.0)),
            Icon::MountainSmall,
            color::ICON,
        );
        icons::paint(
            &p,
            Rect::from_center_size(pos2(gl + 92.0, mid), vec2(14.0, 14.0)),
            Icon::MountainLarge,
            color::ICON,
        );
        let (from, to) = (gl + 25.5, gl + 75.0);
        let track = Rect::from_min_max(pos2(from, mid - 0.5), pos2(to + 4.0, mid + 1.5));
        let zone = Rect::from_min_max(pos2(from - 6.0, mid - 7.0), pos2(to + 6.0, mid + 7.0));
        let resp = ui
            .interact(zone, ui.id().with("zoom_slider"), Sense::click_and_drag())
            .labeled_value(
                egui::WidgetType::Slider,
                tr("Zoom"),
                &format!("{:.0}%", self.zoom * 100.0),
            );
        if (resp.dragged_by(egui::PointerButton::Primary) || resp.clicked())
            && let Some(at) = resp.interact_pointer_pos()
        {
            let z = ((at.x - from) / (to - from)).clamp(0.0, 1.0);
            if z != self.zoom {
                self.zoom = z;
                let a = self.axis(info, 0.0, 1000.0);
                self.scroll = now - Time(a.span.0 / 2);
            }
        }
        let knob = pos2(from + (to - from) * self.zoom, mid);
        p.rect_filled(track.with_min_x(knob.x + 9.5), 0.0, ZOOM_TRACK);
        p.rect_filled(track.with_max_x(knob.x - 9.5), 0.0, ZOOM_TRACK);
        p.circle_stroke(
            knob,
            4.0,
            Stroke::new(
                2.0,
                if resp.hovered() || resp.dragged_by(egui::PointerButton::Primary) {
                    color::TEXT_STRONG
                } else {
                    color::TEXT
                },
            ),
        );
        // Horizontal scroll when zoomed: shift+wheel / trackpad.
        if self.zoom > 0.0
            && ui.rect_contains_pointer(Rect::from_min_max(pos2(graph_left, 0.0), foot.max))
        {
            let dx = ui.input(|i| i.smooth_scroll_delta.x);
            if dx != 0.0 {
                self.scroll = axis.start - Time((f64::from(dx) * axis.per_point()) as i64);
            }
        }
    }
}

#[cfg(test)]
mod render_time_tests {
    use super::*;
    use bae_ui::theme::Appearance;

    /// WCAG relative luminance of an opaque color.
    fn luminance(c: egui::Color32) -> f64 {
        let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(a: egui::Color32, b: egui::Color32) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn the_frame_render_time_reads_on_the_footer_in_every_appearance() {
        for appearance in [Appearance::Darkest, Appearance::Dark, Appearance::Light] {
            let value = render_time_color(appearance);
            // As drawn: grays follow the appearance, the green stays.
            let ground = theme::adjust(color::PANEL, appearance);
            assert_eq!(theme::adjust(value, appearance), value);
            let ratio = contrast(value, ground);
            assert!(
                ratio >= 4.5,
                "{appearance:?}: {value:?} on {ground:?} is only {ratio:.2}:1"
            );
        }
    }
}
