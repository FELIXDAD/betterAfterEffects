//! Effects and transitions dragged onto the clips: which clip takes an effect, which end a
//! transition and how it will lie over the cut.

use bae_edit::query::TrackKind;
use bae_edit::{Align, Edge, Timeline, Wish, lay};
use bae_model::PrimPath;
use bae_ui::PanelContext;
use bae_ui::theme::color as colors;
use bae_ui_panels::effects::EffectDrag;
use egui::{Rect, Stroke, StrokeKind, Ui};

use super::TimelinePanel;
use super::scale::{Rows, Scale};
use crate::effects::{is_fade, of_sounds, put_effect, put_preset, put_transition};
use crate::session::EditSession;

/// How near to an end of a clip a transition is taken, and how near it lies over the cut instead
/// of beside it, in points (PR-EFFECTS-109, at one zoom).
const NEAR: f32 = 14.7;
const OVER: f32 = 7.3;

impl TimelinePanel {
    /// Something of the Effects panel is over the tracks: where it would go, and there it goes
    /// when it is let go.
    pub(super) fn effects_over(
        &self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &EditSession,
        t: &Timeline,
        (scale, rows): (&Scale, &Rows),
    ) {
        let Some(drag) = egui::DragAndDrop::payload::<EffectDrag>(ui.ctx()) else {
            return;
        };
        let at = ui.input(|i| i.pointer.interact_pos());
        let at = at.filter(|at| scale.area.contains(*at) && ui.rect_contains_pointer(scale.area));
        let Some((at, row)) = at.and_then(|at| Some((at, rows.at(at.y)?))) else {
            return;
        };
        let track = &t.tracks[row.track];
        let time = scale.time(at.x);
        let clip = track.clips().iter().find(|c| c.place.contains(time));
        let up = ui.input(|i| i.pointer.any_released());
        let p = ui.painter_at(rows.around(row));
        let sound = track.info.kind == TrackKind::Audio;
        let line = Stroke::new(2.0, colors::ACCENT);
        let done = match (&*drag, clip) {
            _ if track.info.locked => false,
            (EffectDrag::Effect(_) | EffectDrag::Preset(..), Some(clip))
                if match &*drag {
                    EffectDrag::Effect(name) => of_sounds(name) == sound,
                    _ => true,
                } && track.info.kind != TrackKind::Caption =>
            {
                let x = scale.x(clip.place.start())..=scale.x(clip.place.end());
                let rect =
                    Rect::from_x_y_ranges(x, row.rect.y_range()).shrink2(egui::vec2(0.0, 1.0));
                p.rect_stroke(rect, 2.0, line, StrokeKind::Inside);
                if up && let Some(lists) = &self.lists {
                    // On one that is selected: on all that are.
                    let clips = match session.selected.contains(&clip.path) {
                        true => session.chosen(),
                        false => vec![clip.path.clone()],
                    };
                    match &*drag {
                        EffectDrag::Effect(name) => put_effect(lists, name, session, &clips, cx),
                        EffectDrag::Preset(_, parts) => put_preset(session, parts, &clips, cx),
                        _ => {}
                    }
                }
                true
            }
            (EffectDrag::Transition(name), Some(clip)) if is_fade(name) == sound => {
                let ends = [clip.place.start(), clip.place.end()].map(|t| scale.x(t));
                let off = ends.map(|x| (at.x - x).abs());
                let (edge, cut) = match off[0] <= off[1] {
                    true => (Edge::In, ends[0]),
                    false => (Edge::Out, ends[1]),
                };
                if off[0].min(off[1]) > NEAR {
                    return;
                }
                let long = session.fade_long(is_fade(name));
                let align = match at.x - cut {
                    by if by < -OVER => Align::End,
                    by if by > OVER => Align::Start,
                    _ => Align::Center,
                };
                let wish = Wish {
                    long,
                    align,
                    when_short: Default::default(),
                    own: false,
                    new: true,
                };
                let Ok(laid) = lay(cx.stage, t, &clip.path, edge, &wish) else {
                    return;
                };
                let of = t.clip(&laid.clip).map(|(_, c)| c.place);
                let cut = of.map(|p| if laid.comes { p.start() } else { p.end() });
                let Some(cut) = cut else { return };
                let x = scale.x(cut - laid.before)..=scale.x(cut + laid.after);
                let rect =
                    Rect::from_x_y_ranges(x, row.rect.y_range()).shrink2(egui::vec2(0.0, 1.0));
                p.rect_filled(rect, 1.0, colors::ACCENT.gamma_multiply(0.3));
                p.rect_stroke(rect, 1.0, line, StrokeKind::Inside);
                if up {
                    let ends: [(PrimPath, Edge); 1] = [(clip.path.clone(), edge)];
                    let how = (align, bae_model::UndoGroup::new());
                    put_transition(name, &ends, long, how, cx);
                }
                true
            }
            _ => false,
        };
        if done {
            bae_ui::drag::accept(ui.ctx());
            if up {
                egui::DragAndDrop::clear_payload(ui.ctx());
            }
        }
    }
}
