//! Beside the tracks and above them: the time, the switches, the sequences that are open, and
//! what each track says and takes. Where it all is was measured
//! (`docs/reference/pr/interaction/timeline.md`), in points from the left edge.

use bae_edit::Timeline;
use bae_edit::query::{TrackInfo, TrackKind};
use bae_model::{PrimPath, PrimType};
use bae_ui::icons::Icon;
use bae_ui::theme::{self, color as colors};
use bae_ui::{PanelContext, tr};
use egui::{Align, Align2, Id, Key, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::json;

use super::TimelinePanel;
use super::scale::{ROW, Row, Rows};
use crate::face;
use crate::habits::Face;
use crate::session::{EditSession, Shows, View};
use crate::timecode::field;

pub(super) const HEADS: f32 = 206.0;
/// The middle of each column.
const SOURCE: f32 = 26.0;
const LOCK: f32 = 51.0;
const TARGET: f32 = 74.0;
const SYNC: f32 = 98.5;
/// The eye; of a sound M.
const FIRST: f32 = 122.5;
const SOLO: f32 = 147.0;
const RECORD: f32 = 170.5;
/// How wide what is filled is.
const BLOCK: f32 = 24.0;
/// A track of at least this shows its name.
const NAMED: f32 = 58.0;

/// Something that is on or off.
struct Switch<'a> {
    id: Id,
    face: Face,
    title: &'a str,
    on: bool,
    /// Else it is grey and says so.
    made: bool,
}

impl Switch<'_> {
    /// Whether it was pressed. `of`: what it is one of, for those who do not see it.
    fn ui(&self, ui: &Ui, cell: Rect, of: &str, color: Option<egui::Color32>) -> bool {
        let r = ui.interact(cell, self.id, Sense::click());
        r.widget_info(|| {
            let label = format!("{of}{}", tr(self.title));
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, self.made, self.on, label)
        });
        let own = match (self.made, self.on) {
            (false, _) => colors::TEXT_DISABLED,
            (_, true) => color.unwrap_or(colors::ICON),
            (_, false) => colors::ICON_DIM,
        };
        let own = if r.hovered() && self.made {
            colors::TEXT_STRONG
        } else {
            own
        };
        face::draw(ui.painter(), cell, self.face, own);
        let hint = match self.made {
            true => tr(self.title).to_owned(),
            false => format!("{}: {}", tr(self.title), tr("Not made yet")),
        };
        r.on_hover_text(hint).clicked() && self.made
    }
}

impl TimelinePanel {
    /// The time, and six switches below it. Whether a marker is to be added.
    pub(super) fn tools(
        &self,
        ui: &mut Ui,
        session: &mut EditSession,
        t: &Timeline,
        at: Rect,
    ) -> bool {
        let rate = t.sequence.frame_rate;
        let now = (session.playhead(), t.sequence.start_timecode);
        let middle = at.top() + super::TIME;
        let place = Rect::from_x_y_ranges(
            at.left() + 19.0..=at.right() - 60.0,
            middle - 10.0..=middle + 10.0,
        );
        let look = (egui::FontId::proportional(14.0), colors::ACCENT);
        let id = ui.id().with("now");
        if let Some(to) = field(ui, id, (place, Align::Min), look, rate, now) {
            session.go_to(to);
        }
        let p = ui.painter_at(at);
        let cell = |x: f32| {
            let middle = pos2(at.left() + x, at.top() + super::TOOLS);
            Rect::from_center_size(middle, vec2(24.0, 24.0))
        };
        let nest = "Insert and overwrite sequences as nests or individual clips";
        let all = [
            (26.0, Icon::Composition, nest, true, false),
            (
                58.0,
                Icon::SnapEdges,
                "Snap in Timeline",
                session.snap,
                true,
            ),
            (90.0, Icon::Link, "Linked Selection", session.linked, true),
            (122.0, Icon::Marker, "Add Marker", false, true),
        ];
        let mut marks = false;
        for (x, icon, title, on, made) in all {
            if on {
                let back = if made {
                    colors::BUTTON_ON
                } else {
                    colors::HOVER
                };
                p.rect_filled(cell(x), 4.0, back);
            }
            let switch = Switch {
                id: ui.id().with(title),
                face: Face::Icon(icon),
                title,
                on,
                made,
            };
            if switch.ui(ui, cell(x), "", None) {
                match icon {
                    Icon::SnapEdges => session.snap = !session.snap,
                    Icon::Marker => marks = true,
                    _ => session.linked = !session.linked,
                }
            }
        }
        let wrench = ui.interact(cell(154.5), ui.id().with("settings"), Sense::click());
        let color = match wrench.hovered() {
            true => colors::TEXT_STRONG,
            false => colors::ICON,
        };
        face::draw(&p, wrench.rect, Face::Icon(Icon::Settings), color);
        let title = tr("Timeline Display Settings");
        wrench.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
        egui::Popup::menu(&wrench).show(|ui| settings(ui, &mut session.shows));
        wrench.on_hover_text(title);
        let captions = Switch {
            id: ui.id().with("captions"),
            face: Face::Text("CC"),
            title: "Caption Track Options",
            on: false,
            made: false,
        };
        captions.ui(ui, cell(186.0), "", None);
        marks
    }

    /// The sequences that are open, the one in front and the way to the others.
    pub(super) fn sequences(
        &self,
        ui: &mut Ui,
        cx: &PanelContext<'_>,
        session: &mut EditSession,
        at: Rect,
    ) {
        let name = |p: &PrimPath| {
            let view = cx.stage.prim(p);
            let own = view.as_ref().and_then(|v| v.value("name")?.as_str());
            own.unwrap_or(p.name()).to_owned()
        };
        let inner = egui::UiBuilder::new().max_rect(at);
        ui.scope_builder(inner, |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(at));
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (mut show, mut close) = (None, None);
                for p in &session.open {
                    let front = session.active.as_ref() == Some(p);
                    let color = match front {
                        true => colors::TEXT_STRONG,
                        false => colors::TEXT_DIM,
                    };
                    let text = egui::RichText::new(name(p)).color(color);
                    let r = ui.add(egui::Label::new(text).sense(Sense::click()));
                    if front {
                        let line = Stroke::new(2.0, colors::TEXT_DIM);
                        let below = r.rect.bottom() + 2.0;
                        ui.painter().hline(r.rect.x_range(), below, line);
                    }
                    if r.clicked() {
                        show = Some(p.clone());
                    }
                    let x = bae_ui::icons::button(ui, Icon::Close, 14.0, false);
                    if x.on_hover_text(tr("Close")).clicked() {
                        close = Some(p.clone());
                    }
                    ui.add_space(8.0);
                }
                // (Those that are not open are in the project.)
                let all = cx.stage.prims_of(&PrimType::SEQUENCE);
                if all.len() > session.open.len() {
                    bae_ui::widgets::menu_button(ui, "»", |ui| {
                        for p in all.iter().filter(|p| !session.open.contains(p)) {
                            if ui.button(name(p)).clicked() {
                                show = Some(p.clone());
                                ui.close();
                            }
                        }
                    });
                }
                if let Some(p) = show {
                    session.show(&p);
                }
                if let Some(p) = close {
                    session.close(&p);
                }
            });
        });
    }

    /// The heads of the tracks.
    pub(super) fn heads(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        session: &mut EditSession,
        t: &Timeline,
        (rows, heads): (&Rows, Rect),
    ) {
        // What the source in the other monitor has goes to a track.
        let source = session.source.as_ref().and_then(|source| {
            let source = source.lock();
            bae_edit::query::source(cx.stage, source.active.as_ref()?)
        });
        let has = source.map_or([false; 2], |s| [s.picture, s.sound]);
        let habits = session.habits;
        let Some(view) = session.view() else { return };
        let whole = ui.clip_rect();
        for row in rows.seen() {
            let half = rows.halves[row.half];
            let half = half.with_min_x(heads.left()).with_max_x(heads.right());
            ui.set_clip_rect(whole.intersect(half));
            let rect = row.rect.with_min_x(heads.left()).with_max_x(heads.right());
            self.head(ui, cx, view, t, (row, rect), (has, &habits.colors));
        }
        // (Over the heads on both sides of an edge.)
        for row in rows.seen() {
            let half = rows.halves[row.half];
            let half = half.with_min_x(heads.left()).with_max_x(heads.right());
            ui.set_clip_rect(whole.intersect(half));
            let rect = row.rect.with_min_x(heads.left()).with_max_x(heads.right());
            border(ui, view, (row, rect), &t.tracks[row.track].info.path);
        }
        // The mix is no track: what it does is on every sound.
        let half = rows.halves[1];
        let half = half.with_min_x(heads.left()).with_max_x(heads.right());
        let mix = rows.mix.with_min_x(heads.left()).with_max_x(heads.right());
        ui.set_clip_rect(whole.intersect(half));
        let p = ui.painter();
        let y = mix.center().y;
        let font = theme::body();
        let text = |x: f32, text: &str, color| {
            let at = pos2(heads.left() + x, y);
            p.text(at, Align2::LEFT_CENTER, text, font.clone(), color);
        };
        text(67.0, tr("Mix"), colors::TEXT);
        text(126.0, "0.0", colors::TEXT_DISABLED);
        p.hline(
            mix.x_range(),
            mix.bottom() - 0.5,
            Stroke::new(1.0, colors::ROW),
        );
        let lock = Rect::from_center_size(pos2(heads.left() + LOCK, y), vec2(20.0, 20.0));
        let switch = Switch {
            id: ui.id().with("mix"),
            face: Face::Icon(Icon::Lock),
            title: "Mix track",
            on: false,
            made: false,
        };
        switch.ui(ui, lock, "", None);
        ui.set_clip_rect(whole);
    }

    fn head(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        view: &mut View,
        t: &Timeline,
        (row, rect): (&Row, Rect),
        (has, own): ([bool; 2], &crate::habits::Colors),
    ) {
        let info = &t.tracks[row.track].info;
        let sound = info.kind == TrackKind::Audio;
        let letter = match info.kind {
            TrackKind::Audio => "A",
            TrackKind::Caption => "C",
            TrackKind::Submix => "S",
            _ => "V",
        };
        let number = format!("{letter}{}", info.number);
        let of = format!("{number} ");
        let id = ui.id().with(&info.path);
        let y = rect.center().y;
        let back = ui.interact(rect, id, Sense::click());
        self.menu(&back, cx, t, info);
        let edge = [rect.top() + 0.5, rect.bottom() - 0.5][row.half];
        ui.painter()
            .hline(rect.x_range(), edge, Stroke::new(1.0, colors::ROW));

        // Blocks as high as the track, filled where they are on.
        let inside = match row.half {
            0 => rect.with_min_y(rect.top() + 1.0),
            _ => rect.with_max_y(rect.bottom() - 1.0),
        };
        let block = |ui: &Ui, x: f32, name: &str, title: &str, on: bool, there: bool| {
            let middle = rect.left() + x;
            let cell = inside
                .with_min_x(middle - BLOCK / 2.0)
                .with_max_x(middle + BLOCK / 2.0);
            let r = ui.interact(cell, id.with(title), Sense::click());
            r.widget_info(|| {
                let label = format!("{of}{}", tr(title));
                egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, label)
            });
            let p = ui.painter();
            if on {
                p.rect_filled(cell, 0.0, own.on);
            } else if r.hovered() {
                p.rect_filled(cell, 0.0, colors::HOVER);
            }
            if there {
                let color = if on {
                    colors::TEXT_STRONG
                } else {
                    colors::TEXT
                };
                let font = theme::body();
                p.text(cell.center(), Align2::CENTER_CENTER, name, font, color);
            }
            r.on_hover_text(tr(title)).clicked()
        };
        let part = usize::from(sound);
        if matches!(info.kind, TrackKind::Video | TrackKind::Audio) && has[part] {
            // Pressed elsewhere it goes there, pressed where it is it stays out.
            let here = view.patched(t, sound) == Some(row.track);
            let on = here && !view.patch[part].off;
            let name = if sound { "A1" } else { "V1" };
            if block(ui, SOURCE, name, "Source Patching", on, here) {
                let patch = &mut view.patch[part];
                patch.off = on;
                patch.track = Some(info.path.clone());
            }
        }
        if info.kind != TrackKind::Submix {
            let on = view.targeted(info);
            if block(ui, TARGET, &number, "Track Targeting", on, true) {
                view.turn(&info.path);
            }
        }

        let switches = [
            Some((
                LOCK,
                Face::Icon(Icon::Lock),
                "Toggle Track Lock",
                info.locked,
                "locked",
            )),
            Some((
                SYNC,
                Face::Sync,
                "Toggle Sync Lock",
                info.sync_lock,
                "sync_lock",
            )),
            (!sound).then_some((
                FIRST,
                Face::Icon(Icon::Eye),
                "Toggle Track Output",
                info.enabled,
                "enabled",
            )),
            sound.then_some((FIRST, Face::Text("M"), "Mute Track", info.muted, "muted")),
            sound.then_some((SOLO, Face::Text("S"), "Solo Track", info.solo, "solo")),
        ];
        for (x, face, title, on, attr) in switches.into_iter().flatten() {
            let cell = Rect::from_center_size(pos2(rect.left() + x, y), vec2(20.0, 20.0));
            let color = match attr {
                "muted" => Some(own.mute),
                "solo" => Some(own.solo),
                _ => None,
            };
            let switch = Switch {
                id: id.with(attr),
                face,
                title,
                on,
                made: true,
            };
            if switch.ui(ui, cell, &of, color) {
                cx.invoke_with("track.set", json!({"track": info.path, attr: !on}));
            }
            // (What is turned off is struck out.)
            if !on && matches!(attr, "enabled" | "sync_lock") {
                let line = Stroke::new(1.3, colors::ICON_DIM);
                let c = cell.shrink(4.0);
                ui.painter()
                    .line_segment([c.left_bottom(), c.right_top()], line);
            }
        }
        if sound {
            let cell = Rect::from_center_size(pos2(rect.left() + RECORD, y), vec2(18.0, 20.0));
            let record = Switch {
                id: id.with("record"),
                face: Face::Microphone,
                title: "Voice-over record",
                on: false,
                made: false,
            };
            record.ui(ui, cell, &of, None);
        }
        self.name(ui, cx, info, rect);
    }

    /// A track's own name, where there is room for it or while it is written.
    fn name(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, info: &TrackInfo, rect: Rect) {
        let low = Rect::from_x_y_ranges(
            rect.left() + LOCK - 8.0..=rect.right() - 6.0,
            rect.bottom() - 21.0..=rect.bottom() - 3.0,
        );
        let writes = |n: &&mut (PrimPath, String, bool)| n.0 == info.path;
        let Some((_, text, fresh)) = self.naming.as_mut().filter(writes) else {
            if rect.height() >= NAMED && !info.name.is_empty() {
                let p = ui.painter().with_clip_rect(low.intersect(ui.clip_rect()));
                let font = theme::font(11.0);
                let at = low.left_center();
                p.text(at, Align2::LEFT_CENTER, &info.name, font, colors::TEXT_DIM);
            }
            return;
        };
        let r = ui.put(low, egui::TextEdit::singleline(text));
        if std::mem::take(fresh) {
            r.request_focus();
            return;
        }
        if r.lost_focus() {
            let name = text.trim().to_owned();
            self.naming = None;
            if !ui.input(|i| i.key_pressed(Key::Escape)) && name != info.name {
                cx.invoke_with("track.set", json!({"track": info.path, "name": name}));
            }
        }
    }

    fn menu(
        &mut self,
        back: &egui::Response,
        cx: &mut PanelContext<'_>,
        t: &Timeline,
        info: &TrackInfo,
    ) {
        egui::Popup::context_menu(back).show(|ui| {
            let later = |ui: &mut Ui, title: &str| {
                let r = ui.add_enabled(false, egui::Button::new(tr(title)));
                r.on_disabled_hover_text(tr("Not made yet"));
            };
            if ui.button(tr("Rename")).clicked() {
                self.naming = Some((info.path.clone(), info.name.clone(), true));
                ui.close();
            }
            ui.separator();
            if ui.button(tr("Add Track")).clicked() {
                let params = json!({
                    "sequence": t.sequence.path, "kind": info.kind.as_str(), "after": info.number,
                });
                cx.invoke_with("track.add", params);
                ui.close();
            }
            if ui.button(tr("Delete Track")).clicked() {
                cx.invoke_with("track.remove", json!({"tracks": [info.path]}));
                ui.close();
            }
            later(ui, "Add Audio Submix Track");
            ui.separator();
            later(ui, "Add Tracks...");
            later(ui, "Delete Tracks...");
            ui.separator();
            later(ui, "Customize...");
        });
    }
}

/// The edge away from the middle makes the track higher.
fn border(ui: &Ui, view: &mut View, (row, rect): (&Row, Rect), path: &PrimPath) {
    let edge = [rect.top(), rect.bottom()][row.half];
    let grip = Rect::from_x_y_ranges(rect.x_range(), edge - 3.0..=edge + 3.0);
    let r = ui.interact(grip, ui.id().with((path, "border")), Sense::drag());
    if r.hovered() || r.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    let by = r.drag_delta().y;
    if by != 0.0 {
        let by = if row.half == 0 { -by } else { by };
        let zoom = view.zoom[row.half];
        let high = view.high.entry(path.clone()).or_insert(ROW);
        *high = (*high + by / zoom).clamp(16.0 / zoom, 400.0 / zoom);
    }
}

/// The menu of the wrench.
fn settings(ui: &mut Ui, shows: &mut Shows) {
    let line = |ui: &mut Ui, title: &str, on: Option<&mut bool>| match on {
        Some(on) => {
            if bae_ui::widgets::checkbox(ui, on, tr(title)).clicked() {
                ui.close();
            }
        }
        None => {
            let r = ui.add_enabled(false, egui::Button::new(tr(title)));
            r.on_disabled_hover_text(tr("Not made yet"));
        }
    };
    line(ui, "Show Video Thumbnails", None);
    line(ui, "Show Video Keyframes", None);
    line(ui, "Show Video Names", Some(&mut shows.video_names));
    ui.separator();
    line(ui, "Show Audio Waveform", Some(&mut shows.waves));
    line(ui, "Show Audio Keyframes", None);
    line(ui, "Show Audio Names", Some(&mut shows.audio_names));
    ui.separator();
    line(ui, "Show Clip Markers", Some(&mut shows.clip_markers));
    line(ui, "Show Duplicate Frame Markers", None);
    line(ui, "Show Through Edits", None);
    line(ui, "Show Effect Badges", None);
    ui.separator();
    line(ui, "Customize Video Header...", None);
    line(ui, "Customize Audio Header...", None);
}
