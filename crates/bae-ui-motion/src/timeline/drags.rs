//! Drags that span rows: keyframes, marquee, pick whip, reorder.

use super::*;

/// What this frame drew where, for drags that end over it.
pub(super) struct Hits<'a> {
    /// Keyframes in the time graph.
    pub(super) keys: &'a [(Rect, KeyRef)],
    /// Layer duration bars.
    pub(super) bars: &'a [(Rect, PrimPath)],
    /// Layer rows.
    pub(super) layer_rows: &'a [(Rect, PrimPath)],
    /// The other rows (properties, groups …) and their layers.
    pub(super) content_rows: &'a [(Rect, PrimPath)],
    /// The groups' rows, their layers and row ids.
    pub(super) group_rows: &'a [(Rect, PrimPath, String)],
    /// Property rows (an effect or a mask as a whole: empty attribute).
    pub(super) prop_rows: &'a [(Rect, PrimPath, String)],
}

impl TimelinePanel {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_drags(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        info: &CompInfo,
        graph_body: Rect,
        hits: Hits<'_>,
        comp_layers: &[PrimPath],
    ) {
        let Hits {
            keys: key_rects,
            bars,
            layer_rows,
            content_rows,
            group_rows,
            prop_rows,
        } = hits;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let released = ui.input(|i| i.pointer.any_released());
        // A marquee box may cross from the outline into the time graph and
        // back (AE draws it over both).
        let rows_area =
            Rect::from_min_max(pos2(ui.max_rect().left(), graph_body.top()), graph_body.max);
        match self.drag.clone() {
            Some(Drag::Keys { .. }) => {
                let plan = self.key_plan.clone();
                if let Some(x) = plan.as_ref().and_then(|p| p.snap_x) {
                    ui.painter().with_clip_rect(graph_body).vline(
                        x,
                        graph_body.y_range(),
                        Stroke::new(1.0, keys::SNAP),
                    );
                }
                if released {
                    self.drag = None;
                    if let Some(plan) = plan {
                        self.commit_key_drag(cx, session, &plan);
                    }
                }
            }
            Some(
                drag @ (Drag::Move { .. }
                | Drag::TrimIn { .. }
                | Drag::TrimOut { .. }
                | Drag::Slip { .. }),
            ) => {
                if let Some(x) = self.bar_plan.and_then(|p| p.snap_x) {
                    ui.painter().with_clip_rect(graph_body).vline(
                        x,
                        graph_body.y_range(),
                        Stroke::new(1.0, keys::SNAP),
                    );
                }
                if released {
                    self.drag = None;
                    if let Some(plan) = self.bar_plan {
                        self.commit_bar_drag(cx, session, info, &drag, plan);
                    }
                }
            }
            Some(Drag::Marker { .. }) => {
                if released {
                    self.drag = None;
                    if let Some((m, d)) = self.marker_plan.clone() {
                        self.commit_marker_drag(cx, &m, d);
                    }
                }
            }
            Some(Drag::Marquee { origin, mode, base }) => {
                if let Some(p) = pointer {
                    let r = Rect::from_two_pos(origin, p);
                    if !released {
                        let shown = r.intersect(rows_area);
                        paint_marquee(ui, shown);
                        #[cfg(test)]
                        {
                            self.last_marquee = Some(shown);
                        }
                    }
                    let stage = cx.stage;
                    let hit = r.intersect(graph_body);
                    // Keyframes of a locked layer cannot be selected (AE).
                    let mut keys: Vec<KeyRef> = Vec::new();
                    let mut found: HashSet<&KeyRef> = HashSet::new();
                    for (kr, k) in key_rects {
                        if hit.intersects(*kr)
                            && query::locked_layer_of(stage, &k.path).is_none()
                            && found.insert(k)
                        {
                            keys.push(k.clone());
                        }
                    }
                    // Without keyframes, the layers whose bars it touches, as
                    // clicking a bar would select them (not locked ones).
                    let mut layers: Vec<PrimPath> = Vec::new();
                    if keys.is_empty() {
                        for (bar, l) in bars {
                            if hit.intersects(*bar)
                                && !query::is_locked(stage, l)
                                && !layers.contains(l)
                            {
                                layers.push(l.clone());
                            }
                        }
                    }
                    let mut s = session.lock();
                    let before = MarqueeBase::of(&s);
                    base.apply_graph(&mut s, stage, mode, keys, layers);
                    // The rows were drawn already: show the change next frame.
                    if MarqueeBase::of(&s) != before {
                        ui.ctx().request_repaint();
                    }
                }
                if released {
                    self.drag = None;
                }
            }
            Some(Drag::LayerMarquee { origin, mode, base }) => {
                // (Held for long without moving there is no box: the row under
                // the pointer is not selected.)
                if let Some(p) = pointer.filter(|p| p.distance(origin) > 3.0) {
                    let r = Rect::from_two_pos(origin, p);
                    if !released {
                        let shown = r.intersect(rows_area);
                        paint_marquee(ui, shown);
                        #[cfg(test)]
                        {
                            self.last_marquee = Some(shown);
                        }
                    }
                    // The rows it covers, wherever across the panel it reaches.
                    let rows = r.intersect(rows_area).y_range();
                    let stage = cx.stage;
                    let covered = |row: &Rect| rows.intersects(row.y_range());
                    let unlocked = |l: &PrimPath| !query::is_locked(stage, l);
                    let layers: Vec<PrimPath> = layer_rows
                        .iter()
                        .filter(|(row, l)| covered(row) && unlocked(l))
                        .map(|(_, l)| l.clone())
                        .collect();
                    // Rows of a layer whose own row the box misses select it
                    // too; with its row covered it follows the mode (a
                    // Cmd/Ctrl box toggles it).
                    let row_covered =
                        |l: &PrimPath| layer_rows.iter().any(|(row, x)| x == l && covered(row));
                    let mut owners: Vec<PrimPath> = Vec::new();
                    for (row, l) in content_rows {
                        if covered(row) && unlocked(l) && !row_covered(l) && !owners.contains(l) {
                            owners.push(l.clone());
                        }
                    }
                    let props: Vec<(PrimPath, String)> = prop_rows
                        .iter()
                        .filter(|(row, path, attr)| {
                            covered(row)
                                && !attr.is_empty()
                                && query::locked_layer_of(stage, path).is_none()
                        })
                        .map(|(_, path, attr)| (path.clone(), attr.clone()))
                        .collect();
                    let locked = |id: &str| {
                        crate::session::group_prim(id)
                            .is_some_and(|p| crate::masks::locked(stage, &p))
                    };
                    let groups: Vec<String> = group_rows
                        .iter()
                        .filter(|(row, l, id)| covered(row) && unlocked(l) && !locked(id))
                        .map(|(.., id)| id.clone())
                        .collect();
                    let mut s = session.lock();
                    let before = MarqueeBase::of(&s);
                    base.apply_outline(&mut s, stage, mode, layers, owners, props, groups);
                    if MarqueeBase::of(&s) != before {
                        ui.ctx().request_repaint();
                    }
                }
                if released {
                    self.drag = None;
                }
            }
            Some(Drag::MatteWhip { layer, origin }) => {
                if let Some(p) = pointer {
                    ui.painter()
                        .line_segment([origin, p], Stroke::new(1.5, color::ACCENT));
                }
                if released {
                    self.drag = None;
                    if let Some(p) = pointer
                        && let Some((_, target)) = layer_rows.iter().find(|(r, _)| r.contains(p))
                        && *target != layer
                    {
                        let matte = cx
                            .stage
                            .prim(&layer)
                            .and_then(|v| query::static_value(&v, "track_matte"))
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .filter(|m| m != "none")
                            .unwrap_or_else(|| "alpha".into());
                        cx.invoke_with(
                            "layer.set_track_matte",
                            json!({"layers": [layer], "matte": matte, "source": target}),
                        );
                    }
                }
            }
            Some(Drag::PickWhip { layers, origin }) => {
                if let Some(p) = pointer {
                    ui.painter()
                        .line_segment([origin, p], Stroke::new(1.5, color::ACCENT));
                    // The layer it would parent to is outlined (AE).
                    if let Some((r, target)) = layer_rows.iter().find(|(r, _)| r.contains(p))
                        && !layers.contains(target)
                    {
                        outline(ui, *r);
                    }
                }
                if released {
                    self.drag = None;
                    if let Some(p) = pointer
                        && let Some((_, target)) = layer_rows.iter().find(|(r, _)| r.contains(p))
                        && !layers.contains(target)
                    {
                        let now = session.lock().time(&info.path);
                        let mods = ui.input(|i| i.modifiers);
                        cx.invoke_with(
                            "layer.set_parent",
                            super::rows::parent_params(&layers, Some(target), now, mods),
                        );
                    }
                }
            }
            Some(Drag::ExprWhip { whip, origin }) => {
                if let Some(p) = pointer {
                    ui.painter()
                        .line_segment([origin, p], Stroke::new(1.5, color::ACCENT));
                    if let Some(r) = prop_rows
                        .iter()
                        .map(|(r, ..)| r)
                        .chain(layer_rows.iter().map(|(r, _)| r))
                        .find(|r| r.contains(p))
                    {
                        outline(ui, *r);
                    }
                }
                if released {
                    self.drag = None;
                    let now = session.lock().time(&info.path);
                    let eval = self.eval.get(cx.stage);
                    if let Some(p) = pointer {
                        if let Some((_, path, attr)) =
                            prop_rows.iter().find(|(r, ..)| r.contains(p))
                        {
                            let attr = (!attr.is_empty()).then_some(attr.as_str());
                            crate::expr::link(cx, eval, &whip, path, attr, now);
                        } else if let Some((_, layer)) =
                            layer_rows.iter().find(|(r, _)| r.contains(p))
                        {
                            crate::expr::link(cx, eval, &whip, layer, None, now);
                        }
                    }
                }
            }
            // Over the Essential Graphics list, their media is published there.
            Some(Drag::Reorder { layers })
                if crate::essential_graphics::takes_layers(ui.ctx(), cx.stage, &layers) =>
            {
                if released {
                    self.drag = None;
                    crate::essential_graphics::publish_media(cx, session, &layers);
                }
            }
            Some(Drag::Reorder { layers }) => {
                if let Some(p) = pointer {
                    let target = layer_rows
                        .iter()
                        .position(|(r, _)| p.y < r.center().y)
                        .unwrap_or(layer_rows.len());
                    let y = layer_rows.get(target).map_or_else(
                        || {
                            layer_rows
                                .last()
                                .map_or(graph_body.top(), |(r, _)| r.bottom())
                        },
                        |(r, _)| r.top(),
                    );
                    ui.painter().hline(
                        graph_body.left() - 400.0..=graph_body.right(),
                        y,
                        Stroke::new(2.0, color::ACCENT),
                    );
                    if released {
                        self.drag = None;
                        // Index among the comp's layers excluding the moved ones.
                        let target_layer = layer_rows.get(target).map(|(_, l)| l.clone());
                        let rest: Vec<&PrimPath> =
                            comp_layers.iter().filter(|l| !layers.contains(l)).collect();
                        let index = match target_layer {
                            Some(t) => rest.iter().position(|l| **l == t).unwrap_or(rest.len()),
                            None => rest.len(),
                        };
                        let current: Vec<usize> = layers
                            .iter()
                            .filter_map(|l| comp_layers.iter().position(|x| x == l))
                            .collect();
                        let first = current.iter().min().copied().unwrap_or(0);
                        if index != first {
                            cx.invoke_with(
                                "layer.reorder",
                                json!({"layers": layers, "index": index}),
                            );
                        }
                    }
                } else if released {
                    self.drag = None;
                }
            }
            // Bar and work-area drags finish in their own widgets; if the row
            // scrolled out of view, drop the drag instead of leaving it stuck.
            Some(Drag::Cti | Drag::WorkArea { .. } | Drag::MarkerFromBin) if released => {
                self.drag = None
            }
            _ => {}
        }
    }
}

/// The marquee box. Not on the release frame: nothing would repaint the
/// panel to take it away.
fn paint_marquee(ui: &Ui, r: Rect) {
    ui.painter().rect(
        r,
        0.0,
        Color32::from_rgba_unmultiplied(0x40, 0x96, 0xf3, 30),
        Stroke::new(1.0, color::ACCENT),
        egui::StrokeKind::Inside,
    );
}

/// The row a pick whip is over.
fn outline(ui: &Ui, r: Rect) {
    ui.painter().rect_stroke(
        r.shrink(1.0),
        0.0,
        Stroke::new(1.0, color::ACCENT),
        egui::StrokeKind::Inside,
    );
}
