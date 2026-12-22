//! Layer viewer transport and the propagation track share the time ruler's
//! comp coordinates. Stored strokes and span endpoints remain in layer time.
use super::*;
use bae_motion::roto::Bounds;
use bae_vision::Span;

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    Forward,
    Backward,
    Both,
}

pub(super) struct Run {
    effect: PrimPath,
    revision: u64,
    next: Time,
    limit: Time,
    step: Time,
    reverse: Option<(Time, Time)>,
}

impl Run {
    fn new(
        effect: PrimPath,
        revision: u64,
        direction: Direction,
        [start, base, end]: [Time; 3],
        time: Time,
        dt: Time,
    ) -> Self {
        let both = direction == Direction::Both;
        let back = direction == Direction::Backward;
        Self {
            effect,
            revision,
            next: if both { base } else { time },
            limit: if back { start } else { end },
            step: if back { Time(-dt.0) } else { dt },
            reverse: (both && base > start).then_some((base - dt, start)),
        }
    }

    /// Visit the base once, then the two sides independently.
    fn advance(&mut self) -> bool {
        let next = self.next + self.step;
        if (self.step.0 > 0 && next <= self.limit) || (self.step.0 < 0 && next >= self.limit) {
            self.next = next;
        } else if let Some((first, last)) = self.reverse.take() {
            self.next = first;
            self.limit = last;
            self.step = Time(-self.step.0);
        } else {
            return false;
        }
        true
    }
}

fn seek(session: &SharedSession, info: &CompInfo, t: Time) {
    let mut s = session.lock();
    s.stop();
    s.set_time(info, t);
}

impl Brush {
    pub(crate) fn stop(&mut self) {
        self.run = None;
        self.play = false;
    }

    pub(crate) fn toggle_play(&mut self) -> bool {
        if self.stops.is_empty() || !self.can_play {
            return false;
        }
        if self.run.is_some() {
            self.stop();
        } else {
            self.play = true;
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn span(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        rect: Rect,
        layer: &EvaluatedLayer,
        fx: &EvaluatedEffect,
        info: &CompInfo,
        time: Time,
        ready: bool,
    ) {
        let Some(bounds) = bae_motion::roto::bounds(cx.stage, &layer.path) else {
            self.stop();
            return;
        };
        let timing = query::layer_timing(cx.stage, &layer.path);
        let mut spans = bae_vision::spans(fx.param(SPAN), fx.param(STROKES));
        for span in &mut spans {
            span.start = span.start.max(bounds.lo);
            span.end = span.end.min(bounds.hi);
        }
        spans.retain(|r| r.start <= r.end);
        let comp_span = |s: &Span| {
            let a = bounds.comp_frame(s.start);
            let b = bounds.comp_frame(s.end);
            [
                a.min(b),
                bounds.comp_frame(s.base).clamp(a.min(b), a.max(b)),
                a.max(b),
            ]
        };
        self.stops = spans.iter().flat_map(comp_span).collect();
        let current = spans.iter().find(|s| s.contains(layer.layer_time));
        let frozen = fx.param(FROZEN).and_then(Value::as_prim_ref).is_some();
        let lock = lock_reason(cx, fx);
        self.can_play = current.is_some() && lock.is_none();
        let busy = lock.is_some() && !frozen;
        if lock.is_some() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.stop();
            self.dragging = None;
            self.pending_base = None;
        }
        let revision = cx.stage.revision();
        if self
            .run
            .as_ref()
            .is_some_and(|r| r.effect != fx.path || r.next != time || r.revision != revision)
        {
            self.stop();
        }
        if self
            .progress
            .as_ref()
            .is_some_and(|(path, rev, ..)| *path != fx.path || *rev != revision)
        {
            self.progress = None;
        }
        let track = Rect::from_min_size(rect.min, vec2(rect.width(), 17.));
        self.track(
            ui,
            cx,
            session,
            track,
            fx,
            info,
            time,
            &spans,
            &bounds,
            timing,
            lock.is_some(),
            frozen,
        );
        let row = Rect::from_min_max(track.left_bottom(), rect.max);
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        bar.spacing_mut().item_spacing.x = 3.;
        if let Some(Status::Failed(e)) = cx
            .resources
            .get::<vision_bake::Jobs>()
            .and_then(|j| j.status(&fx.path))
        {
            self.message = e;
        }
        // Reserve the freeze toggle before the scrollable controls. It must
        // remain reachable in a narrow dock and with a different tool active.
        if bar
            .add_enabled(
                !busy && (frozen || !spans.is_empty()),
                egui::Button::new(tr(if frozen { "Unfreeze" } else { "Freeze" })).selected(frozen),
            )
            .on_hover_text(tr(if frozen {
                "Unfreeze to edit strokes and spans"
            } else {
                "Cache and lock Object Matte propagation"
            }))
            .clicked()
        {
            self.stop();
            self.cancel_stroke();
            self.message.clear();
            session.lock().stop();
            if frozen {
                cx.invoke_with("roto.freeze", json!({"effect":fx.path}));
            } else if let (Some(a), Some(b)) = (spans.first(), spans.last()) {
                let t0 = bounds.comp_frame(a.start);
                let t1 = bounds.comp_frame(b.end);
                if let Err(e) = vision_bake::start(
                    cx,
                    ui.ctx(),
                    layer.path.clone(),
                    vision_bake::Mode::Freeze(fx.path.clone()),
                    [t0.min(t1), t0.max(t1)],
                ) {
                    self.message = e;
                }
                return;
            }
        }
        let controls = bar.available_rect_before_wrap();
        let mut left = bar.new_child(
            egui::UiBuilder::new()
                .max_rect(controls)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        left.set_clip_rect(controls.intersect(ui.clip_rect()));
        let mut direction = self.play.then_some(Direction::Forward);
        self.play = false;
        let dt = info.frame_duration();
        egui::ScrollArea::horizontal()
            .id_salt("roto_controls")
            .show(&mut left, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    let mut step = |ui: &mut Ui, icon: &str, label: &str, offset: Time| {
                        if button(ui, icon, label, !busy) {
                            self.stop();
                            seek(session, info, time + offset);
                        }
                    };
                    step(ui, "|◀", "Previous Frame (1)", Time(-dt.0));
                    step(ui, "▶|", "Next Frame (2)", dt);
                    if self.run.is_some() {
                        if button(ui, "■", "Stop Propagation", true) {
                            self.stop();
                        }
                    } else {
                        for (symbol, label, d) in [
                            ("◀", "Propagate Backward", Direction::Backward),
                            ("▶", "Propagate Forward", Direction::Forward),
                            ("↔", "Propagate Both Directions", Direction::Both),
                        ] {
                            if button(ui, symbol, label, current.is_some() && lock.is_none()) {
                                direction = Some(d);
                            }
                        }
                    }
                    ui.separator();
                    if button(
                        ui,
                        "◆+",
                        "New Base Frame",
                        lock.is_none() && current.is_none_or(|s| s.base != layer.layer_time),
                    ) {
                        self.stop();
                        self.pending_base = if self.pending_base.is_some() {
                            None
                        } else {
                            Some((layer.path.clone(), layer.layer_time))
                        };
                        crate::tools::shared(cx.resources)
                            .lock()
                            .set(Tool::RotoBrush);
                    }
                    self.view_buttons(ui);
                });
            });
        if let Some(reason) = lock
            .or_else(|| {
                self.pending_base
                    .as_ref()
                    .map(|_| "Draw a foreground stroke to start a new span.")
            })
            .or_else(|| (!self.message.is_empty()).then_some(self.message.as_str()))
        {
            let banner = Rect::from_min_size(rect.min - vec2(0., 42.), vec2(rect.width(), 20.));
            let painter = ui.painter_at(banner);
            painter.rect_filled(banner, 0., Color32::from_rgb(62, 65, 109));
            painter.text(
                banner.left_center() + vec2(6., 0.),
                egui::Align2::LEFT_CENTER,
                tr(reason),
                egui::FontId::proportional(12.),
                Color32::WHITE,
            );
        }
        if let Some(d) = direction
            && let Some(s) = current
            && lock.is_none()
        {
            let run = Run::new(fx.path.clone(), revision, d, comp_span(s), time, dt);
            let first = run.next;
            self.run = Some(run);
            self.progress = Some((fx.path.clone(), revision, first, first));
            seek(session, info, first);
            ui.ctx().request_repaint();
        } else if let Some(run) = &mut self.run {
            if ready {
                if let Some((_, _, a, b)) = &mut self.progress {
                    *a = (*a).min(time);
                    *b = (*b).max(time);
                }
                if run.advance() {
                    seek(session, info, run.next);
                } else {
                    self.stop();
                }
            }
            ui.ctx().request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn track(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        rect: Rect,
        fx: &EvaluatedEffect,
        info: &CompInfo,
        time: Time,
        spans: &[Span],
        bounds: &Bounds,
        timing: bae_anim::LayerTiming,
        locked: bool,
        frozen: bool,
    ) {
        let r = rect.shrink2(vec2(10., 2.));
        let paint = ui.painter_at(rect);
        paint.rect_filled(rect, 0., color::PANEL);
        let response = ui
            .interact(
                rect,
                ui.id().with(("span", &fx.path)),
                Sense::click_and_drag(),
            )
            .labeled(egui::WidgetType::Other, tr("Propagation Span"))
            .on_hover_text(tr(
                "Drag either end to resize. Arrows point away from the base frame.",
            ));
        let x =
            |t: Time| r.left() + r.width() * (t.0 as f64 / info.duration.0.max(1) as f64) as f32;
        let to_x = |t| x(bounds.comp_frame(t));
        let at = |px: f32| {
            info.frame_rate.snap(Time(
                (f64::from(((px - r.left()) / r.width().max(1.)).clamp(0., 1.))
                    * info.duration.0 as f64) as i64
                    + info.frame_duration().0 / 2,
            ))
        };
        let handle = |p: egui::Pos2| {
            spans
                .iter()
                .flat_map(|s| {
                    let mut edges = [(s.start, s.base, false), (s.end, s.base, true)];
                    if s.start == s.end && (p.x >= to_x(s.base)) == (timing.stretch_percent() > 0.)
                    {
                        edges.swap(0, 1);
                    }
                    edges
                })
                .map(|(t, base, end)| ((p.x - to_x(t)).abs(), base, end))
                .filter(|v| v.0 <= 7.)
                .min_by(|a, b| a.0.total_cmp(&b.0))
        };
        if !locked {
            if response.hover_pos().and_then(handle).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if response.drag_started()
                && let Some((_, base, end)) =
                    ui.input(|i| i.pointer.press_origin()).and_then(handle)
            {
                self.stop();
                self.dragging = Some((fx.path.clone(), base, end));
            }
            if response.secondary_clicked() {
                self.stop();
                self.menu_span = response.interact_pointer_pos().and_then(|p| {
                    spans
                        .iter()
                        .find(|s| s.contains(timing.layer_time(at(p.x))))
                        .map(|s| (fx.path.clone(), s.base))
                });
            }
            if let Some((path, base)) = &self.menu_span
                && *path == fx.path
            {
                response.context_menu(|ui| {
                    if ui.button(tr("Remove Span")).clicked() {
                        cx.invoke_with("roto.span", json!({"effect":fx.path,"base":base}));
                        ui.close();
                    }
                });
            }
        }
        if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            self.stop();
            seek(session, info, at(p.x));
        }
        for (i, s) in spans.iter().enumerate() {
            let mut span = *s;
            if let Some((path, base, end)) = &self.dragging
                && *path == fx.path
                && *base == s.base
                && let Some(p) = response.interact_pointer_pos()
            {
                let t = timing.layer_time(at(p.x)).clamp(bounds.lo, bounds.hi);
                if *end {
                    span.end = t.max(*base).min(
                        spans
                            .get(i + 1)
                            .map_or(bounds.hi, |v| bounds.before(v.start)),
                    );
                } else {
                    span.start = t.min(*base).max(
                        i.checked_sub(1)
                            .map_or(bounds.lo, |j| bounds.after(spans[j].end)),
                    );
                }
                if response.drag_stopped() && span != *s {
                    cx.invoke_with(
                        "roto.span",
                        json!({"effect":fx.path,"base":base,"range":[span.start,span.end]}),
                    );
                }
            }
            let a = to_x(span.start);
            let b = to_x(span.end);
            let mid = to_x(span.base);
            let y = r.center().y;
            let left = a.min(b);
            let right = a.max(b);
            let band = Rect::from_min_max(pos2(left, r.top()), pos2(right, r.bottom()));
            paint.rect_filled(
                band,
                0.,
                if frozen {
                    Color32::from_rgb(120, 133, 235)
                } else {
                    Color32::from_gray(92)
                },
            );
            if !frozen && let Some((_, _, start, end)) = self.progress {
                let from = x(start).max(left);
                let to = x(end + info.frame_duration()).min(right);
                if to > from {
                    paint.rect_filled(
                        Rect::from_min_max(pos2(from, r.top()), pos2(to, r.bottom())),
                        0.,
                        Color32::DARK_GREEN,
                    );
                }
            }
            for side in [-1., 1.] {
                let mut tip = mid + 10. * side;
                while tip > left + 4. && tip < right - 4. {
                    for dy in [-4., 4.] {
                        paint.line_segment(
                            [pos2(tip - side * 4., y + dy), pos2(tip, y)],
                            Stroke::new(1., Color32::BLACK),
                        );
                    }
                    tip += side * 13.;
                }
            }
            for edge in [left, right] {
                paint.vline(edge, r.y_range(), Stroke::new(2., Color32::LIGHT_GREEN));
            }
            paint.rect_filled(
                Rect::from_center_size(pos2(mid, y), vec2(9., r.height())),
                0.,
                Color32::GREEN,
            );
            paint.circle_filled(pos2(mid, y), 2., Color32::BLACK);
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.dragging = None;
        }
        paint.vline(x(time), rect.y_range(), Stroke::new(1.5, color::ACCENT));
    }
}

fn button(ui: &mut Ui, icon: &str, label: &str, enabled: bool) -> bool {
    ui.add_enabled(enabled, egui::Button::new(icon))
        .labeled(egui::WidgetType::Button, tr(label))
        .on_hover_text(tr(label))
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn propagation_visits_only_the_requested_side_or_both_from_base() {
        let frames = |direction| {
            let mut run = Run::new(
                PrimPath::new("/effect").unwrap(),
                0,
                direction,
                [Time(2), Time(4), Time(6)],
                Time(5),
                Time(1),
            );
            let mut visited = vec![run.next.0];
            while run.advance() {
                visited.push(run.next.0);
            }
            visited
        };
        assert_eq!(frames(Direction::Forward), [5, 6]);
        assert_eq!(frames(Direction::Backward), [5, 4, 3, 2]);
        assert_eq!(frames(Direction::Both), [4, 5, 6, 3, 2]);
    }
}
