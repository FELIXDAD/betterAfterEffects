//! Rulers around a picture and the guides in it, the same in every viewer and monitor. Guides
//! belong to what is shown (`guides` of a comp, of footage, of a sequence): drag one out of a
//! ruler, drag it to move it, drag it back onto a ruler to remove it; each is one undo step. The
//! rulers' zero point is dragged out of the corner where they meet; double-clicking the corner
//! puts it back.

use bae_anim::glam::DVec2;
use bae_model::{PrimPath, Stage, Value};
use bae_ui::PanelContext;
use bae_ui::theme::{self, color};
use egui::{Align2, CursorIcon, Painter, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value as Json, json};

/// Ruler thickness (points).
pub const RULER: f32 = 16.0;
/// How close to a guide a press grabs it (points).
const GRAB: f32 = 4.0;

/// Where a picture is on the screen, and how large a pixel of it is.
pub trait Spot {
    fn to_screen(&self, p: DVec2) -> Pos2;
    fn to_comp(&self, p: Pos2) -> DVec2;
    fn scale(&self) -> f32;
}

/// What a viewer does with its guides.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub shown: bool,
    pub locked: bool,
    /// The pointer may take one now.
    pub grab: bool,
}

/// What came of a frame.
#[derive(Debug, Default)]
pub struct Done {
    /// A guide or the zero point is dragged: the tools leave the pointer alone.
    pub busy: bool,
    /// The guides, if they are others now.
    pub guides: Option<Vec<Guide>>,
}

/// A guide: horizontal (a y) or vertical (an x), comp pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub vertical: bool,
    pub at: f64,
}

pub fn guides_of(stage: &Stage, comp: &PrimPath) -> Vec<Guide> {
    match stage.prim(comp).and_then(|v| v.value("guides").cloned()) {
        Some(Value::FloatList(f)) => f
            .chunks(2)
            .filter(|c| c.len() == 2)
            .map(|c| Guide {
                vertical: c[0] != 0.0,
                at: c[1],
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The guides as AE's guide files write them: `{"guides": [{"orientationType":
/// 0 horizontal / 1 vertical, "positionType": 0 pixels, "position": …}]}`.
pub fn guides_json(guides: &[Guide]) -> serde_json::Value {
    json!({"guides": guides
        .iter()
        .map(|g| json!({"orientationType": u8::from(g.vertical), "positionType": 0, "position": g.at}))
        .collect::<Vec<_>>()})
}

/// Guides read from an AE guide file; `positionType` 1 is a percentage of the
/// item's width (vertical guides) or height (`size`).
pub fn parse_guides(text: &str, size: [u32; 2]) -> Option<Vec<Guide>> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let list = v.get("guides").unwrap_or(&v).as_array()?;
    Some(
        list.iter()
            .filter_map(|g| {
                let vertical = g.get("orientationType")?.as_i64()? == 1;
                let mut at = g.get("position")?.as_f64()?;
                if g.get("positionType").and_then(|t| t.as_i64()) == Some(1) {
                    let side = if vertical { size[0] } else { size[1] };
                    at *= f64::from(side) / 100.0;
                }
                at.is_finite().then_some(Guide { vertical, at })
            })
            .collect(),
    )
}

/// The command that gives `item` these guides.
pub fn written(item: &PrimPath, guides: &[Guide]) -> (&'static str, Json) {
    let list: Vec<f64> = guides
        .iter()
        .flat_map(|g| [f64::from(u8::from(g.vertical)), g.at])
        .collect();
    let value = json!({"type": "float_list", "value": list});
    let params = json!({"path": item, "attr": "guides", "value": value});
    ("attr.set", params)
}

/// A guide being dragged: which (`None`: a new one from a ruler) and where.
pub struct GuideDrag {
    index: Option<usize>,
    vertical: bool,
    at: f64,
}

/// One viewer's rulers and guide drags.
#[derive(Default)]
pub struct Rulers {
    drag: Option<GuideDrag>,
    /// The rulers' zero point (item pixels) and the item it was set in;
    /// none: the item's top-left corner (AE's default).
    pub origin: Option<(Option<PrimPath>, DVec2)>,
    /// The zero point being dragged out of the rulers' corner (comp pixels).
    origin_drag: Option<DVec2>,
}

impl Rulers {
    /// The rulers' zero point in `item` (item pixels).
    pub fn origin(&self, item: Option<&PrimPath>) -> DVec2 {
        match &self.origin {
            Some((c, o)) if c.as_ref() == item => *o,
            _ => DVec2::ZERO,
        }
    }
}

/// The rulers' strips in `full` (top, left) and the viewer area left.
pub fn layout(full: Rect, rulers: bool) -> (Option<(Rect, Rect)>, Rect) {
    if !rulers {
        return (None, full);
    }
    let top = Rect::from_min_max(
        pos2(full.left() + RULER, full.top()),
        pos2(full.right(), full.top() + RULER),
    );
    let left = Rect::from_min_max(
        pos2(full.left(), full.top() + RULER),
        pos2(full.left() + RULER, full.bottom()),
    );
    let area = Rect::from_min_max(full.min + vec2(RULER, RULER), full.max);
    (Some((top, left)), area)
}

/// Ruler steps: AE-like 1 / 2 / 5 × 10ⁿ comp pixels, about 80 points apart.
fn step(scale: f32) -> f64 {
    let want = 80.0 / f64::from(scale.max(1e-6));
    let p = 10f64.powf(want.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * p)
        .find(|s| *s >= want)
        .unwrap_or(10.0 * p)
}

/// One ruler: ticks every tenth of a step (longer at half steps), numbered
/// at each step from the zero point `origin`, and a mark at the pointer.
fn paint_ruler(
    painter: &Painter,
    strip: Rect,
    view: &dyn Spot,
    horizontal: bool,
    origin: f64,
    pointer: Option<Pos2>,
) {
    painter.rect_filled(strip, 0.0, color::PANEL);
    let s = step(view.scale());
    let (lo, hi) = if horizontal {
        (
            view.to_comp(strip.left_top()).x,
            view.to_comp(strip.right_top()).x,
        )
    } else {
        (
            view.to_comp(strip.left_top()).y,
            view.to_comp(strip.left_bottom()).y,
        )
    };
    let tick = Stroke::new(1.0, color::TEXT_DIM);
    let minor = s / 10.0;
    let first = ((lo - origin) / minor).floor() as i64;
    let last = ((hi - origin) / minor).ceil() as i64;
    for k in first..=last {
        let v = origin + k as f64 * minor;
        let major = k % 10 == 0;
        let len = if major {
            RULER
        } else if k % 5 == 0 {
            RULER * 0.5
        } else {
            RULER * 0.3
        };
        // `+ 0.0` turns -0 into 0.
        let label = || format!("{:.0}", k as f64 * minor + 0.0);
        if horizontal {
            let x = view.to_screen(DVec2::new(v, 0.0)).x;
            painter.line_segment(
                [pos2(x, strip.bottom() - len), pos2(x, strip.bottom())],
                tick,
            );
            if major {
                painter.text(
                    pos2(x + 2.0, strip.top()),
                    Align2::LEFT_TOP,
                    label(),
                    theme::small(),
                    color::TEXT_DIM,
                );
            }
        } else {
            let y = view.to_screen(DVec2::new(0.0, v)).y;
            painter.line_segment([pos2(strip.right() - len, y), pos2(strip.right(), y)], tick);
            if major {
                painter.text(
                    pos2(strip.left() + 1.0, y + 2.0),
                    Align2::LEFT_TOP,
                    label(),
                    theme::small(),
                    color::TEXT_DIM,
                );
            }
        }
    }
    // Where the pointer is.
    if let Some(p) = pointer {
        let mark = Stroke::new(1.0, color::TEXT_STRONG);
        if horizontal {
            painter.line_segment([pos2(p.x, strip.top()), pos2(p.x, strip.bottom())], mark);
        } else {
            painter.line_segment([pos2(strip.left(), p.y), pos2(strip.right(), p.y)], mark);
        }
    }
}

/// A guide line in the style of Preferences > Grids & Guides.
fn guide_line(painter: &Painter, ends: [Pos2; 2], stroke: Stroke, dashed: bool) {
    if dashed {
        painter.extend(egui::Shape::dashed_line(&ends, stroke, 5.0, 3.0));
    } else {
        painter.line_segment(ends, stroke);
    }
}

/// Rulers, guides and guide drags. `area`: the picture's room; `rulers`: the strips of
/// [`layout`].
pub fn frame(
    state: &mut Rulers,
    ui: &Ui,
    cx: &PanelContext<'_>,
    item: Option<&PrimPath>,
    (view, area, rulers): (&dyn Spot, Rect, Option<(Rect, Rect)>),
    look: Look,
) -> Done {
    let busy = Done {
        busy: true,
        guides: None,
    };
    let painter = ui.painter();
    let guides = item.map_or_else(Vec::new, |i| guides_of(cx.stage, i));
    let style = bae_ui::settings::GridGuides::current(cx.resources);
    let pointer = ui.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
    let origin = state.origin(item);
    if let Some((top, left)) = rulers {
        let at = pointer.filter(|p| area.contains(*p));
        paint_ruler(painter, top, view, true, origin.x, at);
        paint_ruler(painter, left, view, false, origin.y, at);
        let corner = Rect::from_min_size(left.left_top() - vec2(0.0, RULER), vec2(RULER, RULER));
        painter.rect_filled(corner, 0.0, color::PANEL);
        // The zero point's cross-hair.
        let c = corner.center();
        let mark = Stroke::new(1.0, color::TEXT_DIM);
        painter.line_segment(
            [
                pos2(c.x, corner.top() + 3.0),
                pos2(c.x, corner.bottom() - 3.0),
            ],
            mark,
        );
        painter.line_segment(
            [
                pos2(corner.left() + 3.0, c.y),
                pos2(corner.right() - 3.0, c.y),
            ],
            mark,
        );
        // Drag the zero point out of the corner; double-click resets it.
        let resp = ui.interact(
            corner,
            ui.id().with("ruler_origin"),
            Sense::click_and_drag(),
        );
        if bae_ui::clicks::double_clicked(&resp) {
            state.origin = None;
        } else if resp.drag_started() {
            state.origin_drag = Some(origin);
        }
        // Drag a new guide out of a ruler.
        for (strip, vertical) in [(top, false), (left, true)] {
            let resp = ui.interact(strip, ui.id().with(("ruler", vertical)), Sense::drag());
            if resp.drag_started() && !look.locked && item.is_some() {
                state.drag = Some(GuideDrag {
                    index: None,
                    vertical,
                    at: 0.0,
                });
            }
        }
    }
    if let Some(zero) = state.origin_drag.as_mut()
        && let Some(pos) = pointer
    {
        *zero = view.to_comp(pos).round();
    }
    let drag = &mut state.drag;
    // Grab an existing guide (Selection tool, not locked).
    let hit = |pos: Pos2| {
        guides.iter().position(|g| {
            let s = view.to_screen(DVec2::new(g.at, g.at));
            if g.vertical {
                (s.x - pos.x).abs() <= GRAB
            } else {
                (s.y - pos.y).abs() <= GRAB
            }
        })
    };
    if drag.is_none()
        && state.origin_drag.is_none()
        && look.grab
        && look.shown
        && !look.locked
        && let Some(pos) = pointer.filter(|p| area.contains(*p))
        && let Some(i) = hit(pos)
    {
        ui.ctx().set_cursor_icon(if guides[i].vertical {
            CursorIcon::ResizeHorizontal
        } else {
            CursorIcon::ResizeVertical
        });
        if ui.input(|i| i.pointer.primary_pressed()) {
            *drag = Some(GuideDrag {
                index: Some(i),
                vertical: guides[i].vertical,
                at: guides[i].at,
            });
        }
    }
    if let Some(d) = drag.as_mut()
        && let Some(pos) = pointer
    {
        let c = view.to_comp(pos);
        d.at = if d.vertical { c.x } else { c.y }.round();
    }
    // Guides, and the one being dragged.
    if look.shown || drag.is_some() {
        let stroke = Stroke::new(1.0, style.guide_color);
        let dashed = style.guide_style == "dashed_lines";
        let clip = painter.with_clip_rect(area);
        let shown = guides
            .iter()
            .enumerate()
            .filter(|(i, _)| drag.as_ref().is_none_or(|d| d.index != Some(*i)));
        let line = |g: &Guide| {
            let s = view.to_screen(DVec2::new(g.at, g.at));
            if g.vertical {
                [pos2(s.x, area.top()), pos2(s.x, area.bottom())]
            } else {
                [pos2(area.left(), s.y), pos2(area.right(), s.y)]
            }
        };
        for (_, g) in shown {
            guide_line(&clip, line(g), stroke, dashed);
        }
        if let Some(d) = drag.as_ref() {
            let ends = line(&Guide {
                vertical: d.vertical,
                at: d.at,
            });
            guide_line(&clip, ends, stroke, dashed);
        }
    }
    if let Some(zero) = state.origin_drag {
        // The zero point's cross-hair follows the pointer.
        let s = view.to_screen(zero);
        let clip = painter.with_clip_rect(area);
        let stroke = Stroke::new(1.0, style.guide_color);
        guide_line(
            &clip,
            [pos2(s.x, area.top()), pos2(s.x, area.bottom())],
            stroke,
            true,
        );
        guide_line(
            &clip,
            [pos2(area.left(), s.y), pos2(area.right(), s.y)],
            stroke,
            true,
        );
        if ui.input(|i| i.pointer.primary_down()) {
            return busy;
        }
        // Released in the viewer: the new zero point.
        if pointer.is_some_and(|p| area.contains(p)) {
            state.origin = (zero != DVec2::ZERO).then(|| (item.cloned(), zero));
        }
        state.origin_drag = None;
        return busy;
    }
    let Some(d) = drag.as_ref() else {
        return Done::default();
    };
    if ui.input(|i| i.pointer.primary_down()) {
        return busy;
    }
    // Released: dropped on the viewer keeps it, on a ruler (or outside) removes it.
    let inside = pointer.is_some_and(|p| area.contains(p));
    let mut list = guides.clone();
    match (d.index, inside) {
        (Some(i), true) => list[i].at = d.at,
        (Some(i), false) => {
            list.remove(i);
        }
        (None, true) => list.push(Guide {
            vertical: d.vertical,
            at: d.at,
        }),
        (None, false) => {}
    }
    *drag = None;
    Done {
        guides: (list != guides).then_some(list),
        ..busy
    }
}
