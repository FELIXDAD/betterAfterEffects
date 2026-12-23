//! AE 26.2's Curves control under the Curves row of Effect Controls: the
//! graph size buttons and the curve / pencil tools above the graph (every
//! channel's curve, the chosen one on top), Open…, Auto, Smooth, Save… and
//! Reset under it. Measured in AE 26.2 at 100 %:
//!
//! - Clicking the graph adds a point there (at most 16 per channel) and drags
//!   it; clicking near a point drags that point. A point dragged past a
//!   neighbour or out at the side is removed when released; up and down it
//!   stops at the edge. Clicking another channel's curve chooses that channel
//!   (and adds the point there).
//! - The pencil draws the map where the mouse moves (a click alone draws
//!   nothing). Choosing it turns every channel into its map; choosing the
//!   curve tool again turns every map into nine points.
//! - Smooth blurs the chosen channel's map (a curve turns into the pencil
//!   first); pressed again it blurs more. Reset makes the chosen channel the
//!   identity.

use bae_effects::CurveSettings;
use bae_effects::curves::{CHANNELS, MAX_POINTS};
use bae_model::Value;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, tr};
use egui::{Color32, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use crate::common::Edit;

/// The graph's frame side for the small, medium and large sizes.
const SIDES: [f32; 3] = [240.0, 431.0, 625.0];
/// From the panel's left edge to the graph and its buttons.
const INSET: f32 = 47.0;
/// Size and tool buttons.
const TOOL: f32 = 30.0;
/// Under-graph buttons.
const BUTTON_H: f32 = 30.0;
/// A point's handle reach, in points.
const GRAB: f32 = 4.0;
/// How near another channel's curve a click chooses it.
const NEAR_CURVE: f32 = 3.0;

/// AE's curve colours: the chosen channel, then the others.
const ACTIVE: [Color32; CHANNELS] = [
    Color32::from_gray(179),
    Color32::from_rgb(255, 0, 0),
    Color32::from_rgb(0, 255, 0),
    Color32::from_rgb(0, 0, 255),
    Color32::WHITE,
];
const OTHER: [Color32; CHANNELS] = [
    Color32::from_gray(119),
    Color32::from_rgb(165, 12, 12),
    Color32::from_rgb(12, 165, 12),
    Color32::from_rgb(12, 12, 165),
    Color32::from_gray(165),
];
const FRAME: Color32 = Color32::from_gray(179);
const BUTTON: Color32 = Color32::from_gray(106);
const TOOL_ON: Color32 = Color32::from_gray(75);
const TOOL_OFF: Color32 = Color32::from_gray(14);

/// What the control asks of the panel besides edits.
pub(super) enum FileAction {
    Open,
    Save,
}

#[derive(Default)]
pub(super) struct Output {
    /// Parameter id (1 Curves, 2 Channel) and its edit.
    pub edits: Vec<(u32, Edit)>,
    pub file: Option<FileAction>,
    /// Auto was pressed: the panel applies it once the effect's input
    /// histogram arrives ([`bae_effects::CurveSettings::auto`]).
    pub auto: bool,
}

/// View state kept per control: graph size, the selected point and how many
/// times Smooth was pressed in a row.
#[derive(Clone, Default)]
struct View {
    size: usize,
    selected: Option<(usize, usize)>,
    smoothed: u32,
}

/// A press in the graph being dragged.
#[derive(Clone)]
struct Drag {
    channel: usize,
    /// The settings when the press began (with the added point).
    start: CurveSettings,
    /// The dragged point (curve tool).
    point: Option<usize>,
    /// The pencil's last position, in levels.
    last: [f64; 2],
    moved: bool,
}

fn view(ui: &Ui, id: Id) -> View {
    ui.data(|d| d.get_temp::<View>(id)).unwrap_or_default()
}

/// Draws the control for the Curves value and the chosen channel (0–4).
pub(super) fn area(ui: &mut Ui, id: Id, value: Option<&Value>, channel: usize) -> Output {
    let mut out = Output::default();
    let mut view = view(ui, id);
    let settings = CurveSettings::from_value(value);
    let side = SIDES[view.size];
    let panel_left = ui.max_rect().left();
    let (area, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), side + 112.0), Sense::hover());
    let painter = ui.painter().clone();
    // AE has no rule between the Curves row and its control.
    painter.rect_filled(
        Rect::from_min_max(
            pos2(area.left(), area.top() - 1.0),
            pos2(area.right(), area.top()),
        ),
        0.0,
        color::PANEL,
    );
    let left = panel_left + INSET;
    let top = area.top();

    // Graph sizes, then the curve tool and the pencil at the graph's right.
    for size in 0..3 {
        let r = Rect::from_min_size(
            pos2(left + size as f32 * (TOOL + 2.0), top + 6.0),
            vec2(TOOL, TOOL),
        );
        let name = ["Small", "Medium", "Large"][size];
        if tool_button(
            ui,
            id.with(("size", size)),
            r,
            view.size == size,
            name,
            |p, r| size_glyph(p, r, size),
        ) {
            view.size = size;
        }
    }
    let pencil = settings.is_pencil();
    for (k, (icon, name, on)) in [
        (Icon::CurveTool, "Curve", !pencil),
        (Icon::CurvePencil, "Pencil", pencil),
    ]
    .into_iter()
    .enumerate()
    {
        let x = left + side - TOOL - (1 - k) as f32 * (TOOL + 2.0);
        let r = Rect::from_min_size(pos2(x, top + 6.0), vec2(TOOL, TOOL));
        if tool_button(ui, id.with(("tool", k)), r, on, name, |p, r| {
            icons::paint(
                p,
                Rect::from_center_size(r.center(), vec2(16.0, 16.0)),
                icon,
                color::TEXT_STRONG,
            )
        }) && !on
        {
            let next = if pencil {
                settings.to_points()
            } else {
                settings.to_pencil()
            };
            out.edits.push((1, Edit::Commit(next.to_value())));
            view.smoothed = 0;
        }
    }

    // The graph: frame, quarter grid, every curve.
    let frame = Rect::from_min_size(pos2(left, top + 40.0), vec2(side, side));
    let plot = Rect::from_min_max(frame.min + vec2(0.5, 0.5), frame.max - vec2(0.5, 0.5));
    let graph = ui
        .interact(frame, id.with("graph"), Sense::click_and_drag())
        .labeled(egui::WidgetType::Other, tr("Curves"));
    let drag_id = id.with("drag");
    let mut drag = ui.data(|d| d.get_temp::<Drag>(drag_id));
    let mut shown = settings.clone();
    let mut shown_channel = channel;
    let level = |p: Pos2| {
        [
            f64::from((p.x - plot.left()) / plot.width() * 255.0).round(),
            f64::from((plot.bottom() - p.y) / plot.height() * 255.0).round(),
        ]
    };
    let screen = |[x, y]: [f64; 2]| {
        pos2(
            plot.left() + x as f32 * plot.width(),
            plot.bottom() - y as f32 * plot.height(),
        )
    };
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    let released = ui.input(|i| i.pointer.primary_released());
    if pressed
        && graph.hovered()
        && let Some(p) = pointer
    {
        view.smoothed = 0;
        let mut start = settings.clone();
        let mut ch = channel;
        let mut point = None;
        if let CurveSettings::Points(points) = &mut start {
            point = points[ch].iter().position(|&q| {
                let s = screen(q);
                (s.x - p.x).abs() <= GRAB && (s.y - p.y).abs() <= GRAB
            });
            // On a curve: the chosen channel's own first, then the others'.
            let near = |c: usize| {
                let x = f64::from((p.x - plot.left()) / plot.width()).clamp(0.0, 1.0);
                let y = settings.samples(c)[(x * 1023.0).round() as usize];
                (screen([x, y]).y - p.y).abs() <= NEAR_CURVE
            };
            if point.is_none()
                && !near(ch)
                && let Some(other) = [1, 2, 3, 4, 0].into_iter().find(|&c| c != ch && near(c))
            {
                ch = other;
                out.edits.push((2, Edit::Commit(Value::Int(ch as i64 + 1))));
            }
            if point.is_none() {
                let [x, y] = level(p);
                let at = [x.clamp(0.0, 255.0) / 255.0, y.clamp(0.0, 255.0) / 255.0];
                let list = &mut points[ch];
                if list.len() < MAX_POINTS && list.iter().all(|q| q[0] != at[0]) {
                    let i = list.partition_point(|q| q[0] < at[0]);
                    list.insert(i, at);
                    point = Some(i);
                }
            }
        }
        view.selected = point.map(|i| (ch, i));
        let added = point.is_some() && start != settings;
        drag = Some(Drag {
            channel: ch,
            start,
            point,
            last: level(p),
            moved: added,
        });
    }
    if let Some(d) = &mut drag
        && let Some(p) = pointer
    {
        let now = level(p);
        let mut next = d.start.clone();
        match &mut next {
            CurveSettings::Points(points) => {
                if let Some(i) = d.point {
                    let list = &mut points[d.channel];
                    let y = now[1].clamp(0.0, 255.0) / 255.0;
                    let x = now[0] / 255.0;
                    let lo = i.checked_sub(1).map(|j| list[j][0]);
                    let hi = list.get(i + 1).map(|q| q[0]);
                    let past = lo.is_some_and(|lo| x <= lo)
                        || hi.is_some_and(|hi| x >= hi)
                        || !(0.0..=1.0).contains(&x);
                    if past && list.len() > 2 {
                        list.remove(i);
                    } else {
                        let lo = lo.map_or(0.0, |lo| lo + 1.0 / 255.0);
                        let hi = hi.map_or(1.0, |hi| hi - 1.0 / 255.0);
                        list[i] = [x.clamp(lo, hi), y];
                    }
                    if now != d.last {
                        d.moved = true;
                    }
                }
            }
            CurveSettings::Map(maps) => {
                if now != d.last {
                    d.moved = true;
                    let map = &mut maps[d.channel];
                    let [x0, y0] = d.last;
                    let [x1, y1] = now;
                    let (a, b) = (x0.min(x1), x0.max(x1));
                    // Only the levels the move crossed inside the graph.
                    if b >= 0.0 && a <= 255.0 {
                        let (lo, hi) = (a.max(0.0) as usize, b.min(255.0) as usize);
                        for (x, v) in map.iter_mut().enumerate().take(hi + 1).skip(lo) {
                            let t = if x1 == x0 {
                                1.0
                            } else {
                                (x as f64 - x0) / (x1 - x0)
                            };
                            *v = (y0 + (y1 - y0) * t).clamp(0.0, 255.0).round() / 255.0;
                        }
                    }
                    d.start = next.clone();
                    d.last = now;
                }
            }
        }
        shown = next;
        shown_channel = d.channel;
        if released {
            if d.moved {
                out.edits.push((1, Edit::Commit(shown.to_value())));
            }
            ui.data_mut(|data| data.remove::<Drag>(drag_id));
        } else {
            if d.moved {
                out.edits.push((1, Edit::Live(shown.to_value())));
            }
            ui.data_mut(|data| data.insert_temp(drag_id, d.clone()));
        }
    }

    paint_graph(
        &painter.with_clip_rect(frame.expand(1.0)),
        frame,
        plot,
        &shown,
        shown_channel,
        view.selected,
    );

    // Open… Auto Smooth / Save… Reset.
    let w = (side - 8.0) / 3.0;
    let cell = |col: usize, row: usize| {
        Rect::from_min_size(
            pos2(
                left + col as f32 * (w + 4.0),
                frame.bottom() + 4.0 + row as f32 * (BUTTON_H + 4.0),
            ),
            vec2(w, BUTTON_H),
        )
    };
    if pill(ui, cell(0, 0), "Open...", true) {
        out.file = Some(FileAction::Open);
    }
    if pill(ui, cell(1, 0), "Auto", true) {
        out.auto = true;
        view.smoothed = 0;
    }
    if pill(ui, cell(2, 0), "Smooth", true) {
        view.smoothed += 1;
        let next = settings.smooth(channel, view.smoothed);
        out.edits.push((1, Edit::Commit(next.to_value())));
    }
    if pill(ui, cell(0, 1), "Save...", true) {
        out.file = Some(FileAction::Save);
    }
    if pill(ui, cell(2, 1), "Reset", true) {
        let mut next = settings.clone();
        next.reset(channel);
        out.edits.push((1, Edit::Commit(next.to_value())));
        view.smoothed = 0;
    }
    // AE's rule under the control.
    painter.rect_filled(
        Rect::from_min_max(
            pos2(area.left(), area.bottom() - 1.0),
            pos2(area.right() - 17.0, area.bottom()),
        ),
        0.0,
        color::SEPARATOR,
    );
    ui.data_mut(|d| d.insert_temp(id, view));
    out
}

fn paint_graph(
    painter: &egui::Painter,
    frame: Rect,
    plot: Rect,
    settings: &CurveSettings,
    channel: usize,
    selected: Option<(usize, usize)>,
) {
    painter.rect_stroke(
        Rect::from_min_max(frame.min + vec2(0.5, 0.5), frame.max - vec2(0.5, 0.5)),
        0.0,
        Stroke::new(1.0, FRAME),
        egui::StrokeKind::Middle,
    );
    for k in 1..4 {
        let t = k as f32 / 4.0;
        let x = (plot.left() + t * plot.width()).round() + 0.5;
        let y = (plot.top() + t * plot.height()).round() + 0.5;
        let stroke = Stroke::new(1.0, FRAME);
        painter.extend(Shape::dashed_line(
            &[pos2(x, plot.top()), pos2(x, plot.bottom())],
            stroke,
            2.0,
            2.0,
        ));
        painter.extend(Shape::dashed_line(
            &[pos2(plot.left(), y), pos2(plot.right(), y)],
            stroke,
            2.0,
            2.0,
        ));
    }
    let screen = |x: f64, y: f64| {
        pos2(
            plot.left() + x as f32 * plot.width(),
            plot.bottom() - y as f32 * plot.height(),
        )
    };
    let order = [4, 3, 2, 1, 0]
        .into_iter()
        .filter(|&c| c != channel)
        .chain([channel]);
    for ch in order {
        let active = ch == channel;
        let color = if active { ACTIVE[ch] } else { OTHER[ch] };
        let stroke = Stroke::new(2.0, color);
        if active && settings.is_pencil() {
            // The pencil's map as AE draws it: a dot per entry.
            for (i, &y) in settings.table(ch).iter().enumerate() {
                let p = screen(i as f64 / 255.0, y.clamp(0.0, 1.0));
                painter.rect_filled(Rect::from_center_size(p, vec2(2.0, 2.0)), 0.0, color);
            }
            continue;
        }
        let samples = settings.samples(ch);
        let line: Vec<Pos2> = (0..plot.width().ceil() as usize + 1)
            .map(|px| {
                let x = (px as f64 / f64::from(plot.width())).min(1.0);
                screen(x, samples[(x * 1023.0).round() as usize].clamp(0.0, 1.0))
            })
            .collect();
        if ch == 4 {
            painter.extend(Shape::dashed_line(&line, stroke, 2.0, 2.0));
        } else {
            painter.add(Shape::line(line, stroke));
        }
        if let CurveSettings::Points(points) = settings {
            for (i, &[x, y]) in points[ch].iter().enumerate() {
                let p = screen(x, y);
                if active && selected == Some((ch, i)) {
                    painter.rect_filled(Rect::from_center_size(p, vec2(5.0, 5.0)), 0.0, color);
                } else {
                    let r = Rect::from_center_size(p.round() + vec2(0.5, 0.5), vec2(6.0, 6.0));
                    painter.rect_filled(r, 0.0, color::PANEL);
                    painter.rect_stroke(r, 0.0, Stroke::new(1.0, color), egui::StrokeKind::Middle);
                }
            }
        }
    }
}

/// A size or tool button (AE: a dark square, lighter when chosen).
fn tool_button(
    ui: &Ui,
    id: Id,
    rect: Rect,
    on: bool,
    name: &str,
    glyph: impl FnOnce(&egui::Painter, Rect),
) -> bool {
    let response = ui
        .interact(rect, id, Sense::click())
        .labeled(egui::WidgetType::RadioButton, tr(name));
    let painter = ui.painter();
    let (fill, edge) = if on {
        (TOOL_ON, Color32::from_gray(106))
    } else {
        (TOOL_OFF, Color32::from_gray(21))
    };
    painter.rect_filled(rect, 0.0, fill);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    glyph(painter, rect);
    response.clicked()
}

/// AE's graph size glyphs: a small square with a dot, then two squares with
/// a diagonal.
fn size_glyph(painter: &egui::Painter, rect: Rect, size: usize) {
    let side = [6.0, 10.0, 14.0][size];
    let r = Rect::from_center_size(
        rect.center().round() + vec2(0.5, 0.5),
        vec2(side - 1.0, side - 1.0),
    );
    let stroke = Stroke::new(1.0, Color32::from_gray(189));
    painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
    if size == 0 {
        painter.rect_filled(
            Rect::from_center_size(r.center(), vec2(1.0, 1.0)),
            0.0,
            stroke.color,
        );
    } else {
        painter.line_segment([r.left_bottom(), r.right_top()], stroke);
    }
}

/// AE's gray rounded buttons under the graph.
fn pill(ui: &Ui, rect: Rect, label: &str, enabled: bool) -> bool {
    let response = ui
        .interact(
            rect,
            ui.id().with(("curves-button", label, rect.min.x as i32)),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        )
        .labeled(egui::WidgetType::Button, tr(label));
    let fill = if response.is_pointer_button_down_on() {
        Color32::from_gray(80)
    } else if response.hovered() && enabled {
        Color32::from_gray(120)
    } else {
        BUTTON
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 10.0, fill);
    let font = theme::bold(ui.ctx(), theme::metrics::FONT_SIZE).unwrap_or_else(theme::body);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        tr(label),
        font,
        if enabled {
            color::TEXT_STRONG
        } else {
            color::TEXT_DISABLED
        },
    );
    enabled && response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};

    /// Frames of the control alone with `events` each; the edits it made.
    fn frames(value: Option<&Value>, events: &[Vec<Event>]) -> Vec<(u32, Edit)> {
        let ctx = bae_ui::testing::ctx_with_fonts();
        let mut edits = Vec::new();
        for e in events {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 500.0))),
                events: e.clone(),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                edits.extend(area(ui, Id::new("curves"), value, 1).edits);
            });
            out.textures_delta.clear();
        }
        edits
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    /// A click in the graph adds a point to the chosen channel there; a point
    /// dragged past its neighbour is gone when released.
    #[test]
    fn clicks_add_points_and_drags_past_a_neighbour_remove_them() {
        // The graph's frame starts 47 pt in and 40 pt down; 240 pt square.
        let at = |x: f32, y: f32| pos2(47.5 + x / 255.0 * 239.0, 279.5 - y / 255.0 * 239.0);
        let p = at(128.0, 64.0);
        let edits = frames(
            None,
            &[
                vec![Event::PointerMoved(p)],
                vec![button(p, true)],
                vec![button(p, false)],
                vec![],
            ],
        );
        let Some((1, Edit::Commit(value))) = edits.last() else {
            panic!("{}", edits.len())
        };
        let CurveSettings::Points(points) = CurveSettings::from_value(Some(value)) else {
            panic!()
        };
        assert_eq!(
            points[1],
            [[0.0, 0.0], [128.0 / 255.0, 64.0 / 255.0], [1.0, 1.0]]
        );
        // Dragging it past the top-right end removes it.
        let edits = frames(
            Some(value),
            &[
                vec![Event::PointerMoved(p)],
                vec![button(p, true)],
                vec![Event::PointerMoved(at(200.0, 64.0))],
                vec![Event::PointerMoved(at(262.0, 64.0))],
                vec![button(at(262.0, 64.0), false)],
                vec![],
            ],
        );
        let Some((1, Edit::Commit(value))) = edits.last() else {
            panic!()
        };
        assert!(CurveSettings::from_value(Some(value)).is_identity(1));
    }
}
