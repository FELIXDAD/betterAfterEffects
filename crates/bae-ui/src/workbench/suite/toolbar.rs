//! Workspace controls stay on the right, leaving the drawing tools and
//! the document path independent of optional actions on narrower windows.
use super::{Icon, Invocation, PanelId, Workbench, color, icons, ids, tr};
use egui::{
    Align2, Color32 as C, FontId, Popup, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

fn cell(r: &mut Rect, width: f32) -> Rect {
    let slot = Rect::from_center_size(r.right_center() - vec2(width * 0.5, 0.), vec2(width, 26.));
    r.max.x -= width + 6.;
    slot
}
fn action(ui: &Ui, r: Rect, name: &str) -> Response {
    let resp = ui
        .interact(
            r,
            ui.id().with(("application.control", name)),
            Sense::click(),
        )
        .on_hover_text(tr(name));
    if resp.hovered() {
        ui.painter().rect_filled(r, 4., color::HOVER);
    }
    resp
}
fn text(ui: &Ui, r: Rect, name: &str, ink: C) {
    ui.painter().with_clip_rect(r).text(
        r.center(),
        Align2::CENTER_CENTER,
        tr(name),
        FontId::proportional(12.),
        ink,
    );
}

impl Workbench {
    pub(super) fn application_tools(&mut self, ui: &Ui, mut r: Rect, face: usize) -> f32 {
        let full = r.width() > 460. && face != 1;
        let workspace = cell(&mut r, if full && face != 3 { 118. } else { 46. });
        let menu = action(ui, workspace, "Workspace");
        let p = ui.painter();
        let loc = workspace.left_center() + vec2(13., 0.);
        let line = Stroke::new(1.25, color::ICON);
        p.rect_stroke(
            Rect::from_center_size(loc, vec2(16., 13.)),
            1.,
            line,
            StrokeKind::Inside,
        );
        p.vline(loc.x + 2., loc.y - 6.5..=loc.y + 6.5, line);
        p.hline((loc.x + 2.)..=loc.x + 7., loc.y, line);
        if full
            && face != 3
            && let Some(preset) = self.preset(&self.active)
        {
            text(
                ui,
                workspace
                    .with_min_x(loc.x + 10.)
                    .with_max_x(workspace.right() - 17.),
                &preset.title,
                C::WHITE,
            );
        }
        icons::paint(
            p,
            Rect::from_center_size(workspace.right_center() - vec2(10., 0.), vec2(12., 12.)),
            Icon::ChevronDown,
            color::ICON,
        );
        Popup::menu(&menu).show(|ui| {
            ui.set_min_width(170.);
            let mut selected = None;
            for (id, preset) in self
                .workspaces()
                .filter(|(id, p)| p.craft == self.craft_id() && !id.starts_with("leonardo"))
            {
                if ui
                    .selectable_label(id == self.active, tr(&preset.title))
                    .clicked()
                {
                    selected = Some(id.to_owned());
                    ui.close();
                }
            }
            if let Some(id) = selected {
                self.switch_workspace(&id);
            }
            ui.separator();
            for (key, label) in [
                (ids::RESET_WORKSPACE, "Reset to Saved Layout"),
                (ids::SAVE_WORKSPACE, "Save Changes to this Workspace"),
                (ids::NEW_WORKSPACE, "Save as New Workspace..."),
            ] {
                if ui.button(tr(label)).clicked() {
                    self.requests.invocations.push(Invocation::new(key));
                    ui.close();
                }
            }
        });

        if face == 3 && full {
            let help = cell(&mut r, 22.);
            let hit = action(ui, help, "Help");
            let top = help.center() - vec2(0., 2.);
            p.circle_stroke(top, 4.5, line);
            for (dy, w) in [(5., 2.5), (7., 2.), (9., 1.)] {
                p.hline(top.x - w..=top.x + w, top.y + dy, line);
            }
            for i in 0..5 {
                let ray = egui::Vec2::angled(-std::f32::consts::FRAC_PI_4 * i as f32);
                p.line_segment([top + ray * 6.7, top + ray * 8.6], line);
            }
            if hit.clicked() {
                self.unfinished();
            }
        }
        let search = cell(&mut r, if face == 1 && full { 141. } else { 28. });
        let open = action(ui, search, "Search panels");
        if search.width() > 60. {
            p.rect_stroke(
                search.shrink(1.),
                5.,
                Stroke::new(1., C::from_gray(94)),
                StrokeKind::Inside,
            );
            text(
                ui,
                search.with_min_x(search.left() + 12.),
                "Search panels",
                C::from_gray(181),
            );
        }
        icons::paint(
            p,
            Rect::from_center_size(search.left_center() + vec2(14., 0.), vec2(16., 16.)),
            Icon::Search,
            color::ICON,
        );
        Popup::menu(&open).show(|ui| {
            ui.set_min_width(215.);
            let id = ui.id().with(("find.panel", face));
            let mut query = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            if ui
                .add(egui::TextEdit::singleline(&mut query).hint_text(tr("Search panels")))
                .changed()
            {
                ui.data_mut(|d| d.insert_temp(id, query.clone()));
            }
            let filter = query.trim().to_lowercase();
            let kinds = self.kinds.snapshot();
            let mut any = false;
            for panel in self.dock.layout.panel_ids() {
                let Some(kind) = kinds.get(panel.kind()) else {
                    continue;
                };
                let title = tr(&kind.title);
                if !title.to_lowercase().contains(&filter)
                    && !kind.title.to_lowercase().contains(&filter)
                {
                    continue;
                }
                any = true;
                if ui.button(title).clicked() {
                    self.dock.focus_panel(&panel);
                    ui.close();
                }
            }
            if !any {
                ui.weak(tr("No matching panels"));
            }
        });
        if face == 3 && full {
            let bell = cell(&mut r, 22.);
            let hit = action(ui, bell, "Notifications");
            let c = bell.center();
            let dots = [
                (-7., 5.),
                (-5., 2.),
                (-5., -2.),
                (-4., -5.),
                (0., -7.),
                (4., -5.),
                (5., -2.),
                (5., 2.),
                (7., 5.),
                (-7., 5.),
            ];
            p.add(egui::Shape::line(
                dots.map(|(x, y)| c + vec2(x, y)).to_vec(),
                line,
            ));
            p.circle_filled(c + vec2(0., 7.), 1.3, color::ICON);
            if hit.clicked() {
                self.unfinished();
            }
        }
        if r.width() > 116. {
            let share = cell(&mut r, if face != 3 { 29. } else { 48. });
            let hit = action(ui, share, "Share");
            if face != 3 {
                icons::paint(
                    p,
                    Rect::from_center_size(share.center(), vec2(16., 16.)),
                    Icon::Send,
                    color::ICON,
                );
            } else {
                let fill = if hit.hovered() {
                    C::from_rgb(44, 119, 244)
                } else {
                    C::from_rgb(28, 98, 220)
                };
                p.rect_filled(share, if face == 3 { 13. } else { 6. }, fill);
                text(ui, share, "Share", C::WHITE);
            }
            if hit.clicked() {
                self.unfinished();
            }
        }
        if face == 2 && full {
            let keys = ["Import", "Edit workspace", "Export"];
            let widths = keys.map(|key| {
                let galley =
                    p.layout_no_wrap(tr(key).to_owned(), FontId::proportional(12.), C::WHITE);
                (galley.size().x.ceil() + 16.).max(66.)
            });
            let total = widths.iter().sum::<f32>() + 8.;
            if total > r.width() {
                return r.right();
            }
            let mut x = (0.42 * r.width() - total * 0.5).clamp(0., r.width() - total) + r.left();
            for (i, key) in keys.into_iter().enumerate() {
                let slot = Rect::from_min_size(pos2(x, r.center().y - 14.), vec2(widths[i], 28.));
                x += widths[i] + 4.;
                let hit = action(ui, slot, key);
                text(ui, slot, key, if i == 1 { C::WHITE } else { color::ICON });
                if i == 1 {
                    p.hline(
                        slot.x_range(),
                        slot.bottom(),
                        Stroke::new(2., color::ACCENT),
                    );
                }
                if hit.clicked() {
                    match i {
                        0 => self
                            .requests
                            .invocations
                            .push(Invocation::new("edit.import")),
                        1 => self.dock.focus_panel(&PanelId::new("edit_timeline")),
                        _ => self.dock.open(PanelId::new("pr.export")),
                    }
                }
            }
        }
        r.right()
    }
}
