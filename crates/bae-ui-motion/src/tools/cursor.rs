//! Pointer shapes of the tools over the Composition viewer. The system's own cover
//! the selection arrow, crosshair and I-beam; the pen, rotation, anchor and camera
//! tools have BAE's ([`bae_ui::cursor`]: the system moves those too, so they never
//! come after the hand), with the hot spot where AE puts it: the pen nib's tip (where
//! a click lands), the glyph's center for the others. Hot spots are in points inside
//! the 16-point glyph box, so they hold at every display scale.

use bae_ui::cursor::{self, Mark, Shape, Sign};
use bae_ui::icons::Icon;
use egui::{Color32, CursorIcon, Painter, Pos2, Stroke, Ui, Vec2, vec2};

use super::Tool;

/// How the pointer looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cursor {
    System(CursorIcon),
    Own(Shape),
}

/// What happens next with the pointer, for the cursor of tools whose look depends
/// on it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Hover {
    /// Alt/Option is held (Zoom tool zooms out).
    pub alt: bool,
    /// A drag is in progress (closed hand).
    pub dragging: bool,
    /// A click with the Pen closes the path: a small circle by it.
    pub closes: bool,
    /// The drag will make a shape (new shape layer or new group) rather than a mask:
    /// AE adds a small star to the crosshair.
    pub makes_shape: bool,
}

/// Windows has no hand, magnifier or lying I-beam of its own.
const SYSTEM_HAS_THEM: bool = !cfg!(windows);

/// The middle of the magnifier's lens.
const LENS: Vec2 = vec2(6.67, 6.67);

/// The cursor of `tool` over the viewer.
pub(crate) fn for_tool(tool: Tool, hover: Hover) -> Cursor {
    use Tool::*;
    let icon =
        |icon: Icon, hot: Vec2, mark: Option<Mark>| Cursor::Own(Shape::Icon { icon, hot, mark });
    let centre = Vec2::splat(8.0);
    let system = |own: Cursor, icon: CursorIcon| {
        if SYSTEM_HAS_THEM {
            Cursor::System(icon)
        } else {
            own
        }
    };
    match tool {
        Selection => Cursor::System(CursorIcon::Default),
        Hand => system(
            icon(Icon::Hand, centre, None),
            if hover.dragging {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            },
        ),
        Zoom => {
            let (sign, named) = if hover.alt {
                (Sign::Minus, CursorIcon::ZoomOut)
            } else {
                (Sign::Plus, CursorIcon::ZoomIn)
            };
            let mark = Mark::Sign(sign, Vec2::ZERO);
            system(icon(Icon::Zoom, LENS, Some(mark)), named)
        }
        Rotation => icon(Icon::Rotate, centre, None),
        PanBehind => icon(Icon::PanBehind, centre, None),
        Rectangle | RoundedRectangle | Ellipse | Polygon | Star => Cursor::Own(Shape::Cross {
            mark: hover.makes_shape.then_some(Mark::Star(vec2(10.0, 10.0))),
        }),
        // The nib points to the lower left (Spectrum VectorDraw; measured on its
        // outline). The vertex tools' pen is smaller, its tip higher.
        Pen => icon(
            Icon::Pen,
            vec2(2.0, 14.8),
            hover.closes.then_some(Mark::Circle(vec2(9.0, 12.0))),
        ),
        AddVertex | DeleteVertex | ConvertVertex | MaskFeather => {
            icon(tool.icon(), vec2(2.0, 11.6), None)
        }
        OrbitCursor | OrbitScene | OrbitPoi | PanCursor | PanPoi | DollyCursor | DollyTo
        | DollyPoi => icon(tool.icon(), centre, None),
        TypeVertical => system(Cursor::Own(Shape::VerticalText), CursorIcon::VerticalText),
        TypeHorizontal => Cursor::System(CursorIcon::Text),
        // Not available in the Composition viewer in this version.
        _ => Cursor::System(CursorIcon::NotAllowed),
    }
}

/// Show `cursor` (call while the pointer is over the viewer).
pub(crate) fn show(ui: &Ui, cursor: Cursor) {
    match cursor {
        Cursor::System(icon) => ui.ctx().set_cursor_icon(icon),
        Cursor::Own(shape) => {
            cursor::set(ui.ctx(), shape);
        }
    }
}

/// A brush of `radius` points with its middle at the pointer, `pos`. One larger than a
/// pointer may be is drawn there, and the system moves a small cross in it.
pub(crate) fn brush(
    ui: &Ui,
    painter: &Painter,
    pos: Pos2,
    radius: f32,
    color: Color32,
    sign: Option<Sign>,
) {
    // To the pixel: a picture for each size there is, not for each in between.
    let ppp = ui.ctx().pixels_per_point();
    let diameter = (2.0 * radius.max(1.0) * ppp).round() / ppp;
    let ring = |diameter| Shape::Ring {
        diameter,
        color,
        sign,
    };
    if cursor::set(ui.ctx(), ring(diameter)) {
        return;
    }
    let middle = match sign {
        Some(_) => ring(0.0),
        None => Shape::Cross { mark: None },
    };
    cursor::set(ui.ctx(), middle);
    painter.circle_stroke(
        pos,
        radius,
        Stroke::new(2.5, Color32::from_black_alpha(150)),
    );
    painter.circle_stroke(pos, radius, Stroke::new(1.0, color));
}

/// The pointer of a tool that takes a colour from the picture.
pub(crate) fn pick_color(ui: &Ui) {
    let mark = Some(Mark::Circle(Vec2::ZERO));
    cursor::set(ui.ctx(), Shape::Cross { mark });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click lands on the pen nib's tip, at the glyph's lower left.
    #[test]
    fn pen_hot_spots_are_the_nib_tips() {
        for tool in [
            Tool::Pen,
            Tool::AddVertex,
            Tool::DeleteVertex,
            Tool::ConvertVertex,
        ] {
            let Cursor::Own(Shape::Icon { hot, .. }) = for_tool(tool, Hover::default()) else {
                panic!("{tool:?} has a pointer of its own");
            };
            assert!(hot.x < 4.0 && hot.y > 10.0, "{tool:?}: {hot:?}");
        }
        let Cursor::Own(Shape::Icon { hot, .. }) = for_tool(Tool::OrbitScene, Hover::default())
        else {
            panic!("camera tools have a pointer of their own");
        };
        assert_eq!(hot, vec2(8.0, 8.0));
    }

    /// Every pointer a tool can have is small enough to be the system's, also
    /// where it is drawn at its largest.
    #[test]
    fn the_system_shows_every_tools_pointer() {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        let window = input.viewports.get_mut(&egui::ViewportId::ROOT);
        window.unwrap().native_pixels_per_point = Some(3.0);
        ctx.run_ui(input, |_| {}).textures_delta.clear();
        assert_eq!(ctx.pixels_per_point(), 3.0);
        let tools = crate::tools::Group::ALL.iter().flat_map(|g| g.members());
        for tool in tools {
            for on in [false, true] {
                let hover = Hover {
                    alt: on,
                    dragging: on,
                    closes: on,
                    makes_shape: on,
                };
                if let Cursor::Own(shape) = for_tool(*tool, hover) {
                    assert!(cursor::fits(&ctx, shape), "{tool:?}");
                }
            }
        }
    }
}
