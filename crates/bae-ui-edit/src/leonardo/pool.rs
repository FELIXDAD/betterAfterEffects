//! Bins share selection and the timeline's drag payload with the project panel.
use super::{Pictures, SharedEdit, UV, skin};
use bae_model::{PrimPath, PrimType, Stage, Time};
use bae_ui::{Panel, PanelContext, drag, tr};
use egui::{Align2, Color32 as C, Id, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, vec2};

#[derive(Default)]
pub(super) struct Pool {
    bin: Option<PrimPath>,
    pictures: Pictures,
}

fn container(path: &PrimPath, stage: &Stage) -> bool {
    path.depth() == 1
        && (matches!(path.name(), "assets" | "comps")
            || (matches!(path.name(), "drawings" | "photos" | "sequences")
                && stage.prim(path).is_some_and(|p| p.attr("name").is_none())))
}

// A composition, photo or drawing may contain internal folders. They
// belong to that document, never to the media bin tree.
fn user_bin(path: &PrimPath, stage: &Stage) -> bool {
    if container(path, stage) || !stage.prim(path).is_some_and(|p| p.attr("name").is_some()) {
        return false;
    }
    let mut parent = path.parent();
    while let Some(p) = parent.filter(|p| !p.is_root()) {
        if container(&p, stage) {
            return true;
        }
        if !stage.prim(&p).is_some_and(|v| v.is_a(&PrimType::FOLDER)) {
            return false;
        }
        parent = p.parent();
    }
    true
}

fn frame(ui: &Ui, path: &PrimPath, revision: u64) -> Option<egui::TextureId> {
    let (version, tex) = ui
        .ctx()
        .data(|d| d.get_temp::<(u64, egui::TextureId)>(Id::new(("pool.frame", path))))?;
    (version == revision).then_some(tex)
}

impl Panel for Pool {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let Some(session) = cx.resources.get::<SharedEdit>().cloned() else {
            return;
        };
        let mut s = session.lock();
        s.sync(cx.stage);
        let stage = cx.stage;
        let area = ui.max_rect();
        if area.width() < 100. || area.height() < 40. {
            return;
        }
        let (tree, content) =
            area.split_left_right_at_x(area.left() + (area.width() * 0.32).clamp(72., 155.));
        ui.painter().rect_filled(tree, 0., skin::DARK);
        ui.painter()
            .vline(tree.right(), area.y_range(), Stroke::new(1., skin::EDGE));
        let folders = stage.prims_of(&PrimType::FOLDER);
        if self.bin.as_ref().is_some_and(|p| !folders.contains(p)) {
            self.bin = None;
        }
        let mut bins = skin::child(ui, tree.shrink(3.), "media.bins");
        ScrollArea::both()
            .id_salt("bin-tree")
            .auto_shrink([false, false])
            .show(&mut bins, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for path in std::iter::once(None)
                    .chain(folders.iter().filter(|p| user_bin(p, stage)).map(Some))
                {
                    let name = path
                        .map_or_else(|| tr("Master bin").to_owned(), |p| crate::name_of(stage, p));
                    let depth = path.map_or(0, |p| {
                        p.depth().saturating_sub(usize::from(
                            p.as_str().starts_with("/assets/") || p.as_str().starts_with("/comps/"),
                        ))
                    });
                    let indent = depth as f32 * 10.;
                    let (r, hit) = ui.allocate_exact_size(
                        vec2(
                            (tree.width() - 7.)
                                .max(40. + indent + name.chars().count() as f32 * 10.),
                            24.,
                        ),
                        Sense::click(),
                    );
                    if hit.clicked() {
                        self.bin = path.cloned();
                        s.items = self.bin.iter().cloned().collect();
                    }
                    let on = self.bin.as_ref() == path;
                    if on || hit.hovered() {
                        ui.painter()
                            .rect_filled(r, 2., if on { skin::TOP } else { skin::TOOL });
                    }
                    let c = r.left_center() + vec2(13. + indent, 0.);
                    ui.painter().rect_filled(
                        Rect::from_min_size(c - vec2(7., 4.), vec2(14., 9.)),
                        1.,
                        skin::MUTED,
                    );
                    ui.painter().rect_filled(
                        Rect::from_min_size(c - vec2(7., 6.), vec2(6., 3.)),
                        1.,
                        skin::MUTED,
                    );
                    skin::label(
                        ui,
                        c + vec2(12., 0.),
                        Align2::LEFT_CENTER,
                        name,
                        11.,
                        skin::TEXT,
                    );
                }
            });
        let mut grid = skin::child(ui, content.shrink(6.), "media.thumbnails");
        let active = s.active.clone();
        let monitor_source = s.source.as_ref().and_then(|v| v.lock().active.clone());
        let shown = s.timeline().and_then(|t| {
            let mut here = t.clips().filter(|(track, c)| {
                c.enabled
                    && c.place.contains(s.playhead())
                    && t.tracks[*track].info.kind == bae_edit::query::TrackKind::Video
            });
            let (_, clip) = here.next()?;
            here.next().is_none().then(|| clip.source.clone()).flatten()
        });
        ScrollArea::vertical()
            .id_salt("pool-grid")
            .auto_shrink([false, false])
            .show(&mut grid, |ui| {
                let width = ui.available_width().max(40.);
                let cols = (width / 94.).floor().max(1.) as usize;
                let col = width / cols as f32;
                let row = (col - 8.) * 0.5625 + 32.;
                let start = ui.cursor().min;
                let mut n = 0;
                for (kind, key, label) in [
                    (PrimType::DRAWING, "media", "BAI Document"),
                    (PrimType::PHOTO, "media", "BPS Document"),
                    (PrimType::SEQUENCE, "edit", "Sequence"),
                    (PrimType::COMP, "clips", "Composition"),
                    (PrimType::ASSET, "media", "Footage"),
                ] {
                    for path in stage.prims_of(&kind).iter() {
                        let parent = path
                            .parent()
                            .filter(|p| !p.is_root() && !container(p, stage));
                        if parent != self.bin {
                            continue;
                        }
                        let at = start + vec2((n % cols) as f32 * col, (n / cols) as f32 * row);
                        n += 1;
                        let card = Rect::from_min_size(at, vec2(col, row)).shrink(4.);
                        if !ui.is_rect_visible(card) {
                            continue;
                        }
                        let pic = card.with_max_y(card.bottom() - 22.);
                        let caption = card.with_min_y(pic.bottom());
                        let name = crate::name_of(stage, path);
                        let hit = ui
                            .interact(card, ui.id().with(path), Sense::click_and_drag())
                            .on_hover_text(format!("{} · {}", name, tr(label)));
                        if hit.clicked() || hit.drag_started() {
                            s.items = vec![path.clone()];
                        }
                        let source = bae_ui::suite::Source::Project;
                        let thumbnail = pic.intersect(ui.clip_rect());
                        if s.items.contains(path) {
                            source.locate(ui.ctx(), path, thumbnail);
                        }
                        if bae_ui::clicks::double_clicked(&hit) {
                            if let Some(face) = bae_ui::suite::document_face(stage, path) {
                                cx.invoke_with(
                                    "suite.enter",
                                    serde_json::json!({"face":face,"path":path,"source":source,"rect":bae_ui::suite::bounds(thumbnail)}),
                                );
                            } else if kind == PrimType::SEQUENCE {
                                s.show(path);
                                cx.open_panel("edit_timeline");
                            } else if let Some(deck) = &s.source
                                && bae_edit::query::source(stage, path).is_some()
                            {
                                deck.lock().show(path);
                                cx.open_panel("edit_source");
                            } else {
                                cx.notice(tr("Not implemented yet."));
                            }
                        }
                        drag::source(
                            &hit,
                            || drag::Ghost::row(pic, caption, &hit, 1),
                            || drag::ItemDrag(vec![path.clone()]),
                        );
                        let thumb = self
                            .pictures
                            .of(ui.ctx(), (stage, cx.resources), path, Time::ZERO)
                            .map(|p| p.id())
                            .or_else(|| {
                                if active.as_ref() == Some(path) || monitor_source.as_ref() == Some(path) {
                                    frame(ui, path, stage.revision())
                                } else if shown.as_ref() == Some(path) {
                                    frame(ui, active.as_ref()?, stage.revision())
                                } else {
                                    None
                                }
                            });
                        let p = ui.painter();
                        p.rect_filled(pic, 2., skin::BAR);
                        if let Some(tex) = thumb {
                            p.image(tex, pic, UV, C::WHITE);
                        } else {
                            skin::glyph(ui, pic.center(), key, skin::MUTED, 1.35);
                        }
                        let border = if s.items.contains(path) {
                            skin::RED
                        } else if hit.hovered() {
                            skin::TEXT
                        } else {
                            skin::EDGE
                        };
                        p.rect_stroke(pic, 2., Stroke::new(1.5, border), StrokeKind::Inside);
                        skin::glyph(
                            ui,
                            caption.left_center() + vec2(9., 0.),
                            key,
                            skin::MUTED,
                            0.72,
                        );
                        p.with_clip_rect(caption).text(
                            caption.left_center() + vec2(21., 0.),
                            Align2::LEFT_CENTER,
                            name,
                            egui::FontId::proportional(11.),
                            skin::TEXT,
                        );
                    }
                }
                ui.allocate_space(vec2(width, row * n.div_ceil(cols) as f32));
            });
    }
}
