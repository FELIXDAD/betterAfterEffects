//! What a plug-in draws itself: controls in Effect Controls (`PF_PUI_CONTROL`),
//! and handles over the picture in the Composition and the Layer panel
//! (`PF_CustomEFlag_COMP`, `PF_CustomEFlag_LAYER`).
//!
//! AE sends such a plug-in `PF_Cmd_EVENT`: to draw them, and what the user does
//! on them with the pointer. The plug-in draws with the Drawbot suites
//! (paths, pens, brushes, images, text). BAE never gives it a window: what it
//! draws is recorded as [`DrawCmd`]s, which the user interface draws, and a
//! click travels to it as a [`UiEvent`].

use serde::{Deserialize, Serialize};

/// What happens on a control, or on the handles over the picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiEvent {
    /// The parameter it belongs to: by its disk id, by its index on the way to
    /// the runner. ([`HANDLES`] if it is about `over`.)
    pub param: u32,
    /// The panel it happens in: two may show the same effect.
    pub panel: u64,
    /// The panel with the picture, for the handles.
    pub over: Option<Over>,
    /// What it is.
    pub kind: UiEventKind,
    /// Where the control or the panel is, in points: left, top, right, bottom.
    /// (A picture in the panel begins at 0, 0.)
    pub frame: [i32; 4],
    /// Pixels per point.
    pub scale: f32,
    /// What BAE's interface looks like.
    pub interface: Interface,
    /// Where the pointer is, in the coordinates of `frame`.
    pub point: [i32; 2],
    /// Which click it is in a row (2: a double-click).
    pub clicks: u32,
    /// Keys held.
    pub modifiers: Modifiers,
}

/// Colours of BAE's interface, which a control is to fit into: red, green,
/// blue. They change with the skin and the Color Theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interface {
    /// Behind the controls.
    pub panel: [u8; 3],
    /// Text.
    pub text: [u8; 3],
    /// Text of what cannot be used.
    pub disabled: [u8; 3],
    /// Values, what is chosen.
    pub accent: [u8; 3],
    /// Frames, light edges.
    pub frame: [u8; 3],
    /// Buttons.
    pub button: [u8; 3],
    /// Fields, dark edges.
    pub field: [u8; 3],
}

impl Interface {
    /// As it is without a skin.
    pub const DARK: Self = Interface {
        panel: [0x1d; 3],
        text: [0xb1; 3],
        disabled: [0x5a; 3],
        accent: [0x40, 0x96, 0xf3],
        frame: [0x3d; 3],
        button: [0x2a; 3],
        field: [0x0e; 3],
    };
}

/// [`UiEvent::param`] of an effect's handles.
pub const HANDLES: u32 = u32::MAX;

/// The panels with a picture a plug-in draws handles over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Window {
    /// The composition, with the layer in it.
    Comp,
    /// The layer on its own.
    Layer,
}

/// How the panel shows the layer.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Over {
    /// Which panel it is.
    pub window: Window,
    /// From the effect's input to the composition, in pixels of each: for
    /// `[x, y, w]`, the row `[x, y, 1]` times this, it is `[x / w, y / w]`. (A
    /// 3D layer is seen through a camera.)
    pub to_comp: [[f64; 3]; 3],
    /// What the handles are around: the middle of the effect's input, if it is in
    /// front of the camera.
    pub middle: [f64; 2],
    /// To the panel, in points, from its picture: the composition, or the effect's
    /// input in the Layer panel:
    /// `[a x + c y + e, b x + d y + f]`.
    pub to_frame: [f64; 6],
}

/// The kinds of [`UiEvent`]; it is drawn again after each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiEventKind {
    /// Only drawn.
    Draw,
    /// The pointer moved over it: the plug-in may mark what it is on. Drawn again
    /// only if the plug-in says so ([`UiAnswer::same`]).
    Hover,
    /// The button went down on it.
    Click,
    /// The pointer moved with the button down, after a click the plug-in wants
    /// to follow ([`UiAnswer::drag`]).
    Drag {
        /// The button is up now.
        last: bool,
    },
}

impl UiEventKind {
    /// The button is down, or was until now.
    pub fn is_press(self) -> bool {
        matches!(self, UiEventKind::Click | UiEventKind::Drag { .. })
    }
}

/// Keys held during a [`UiEvent`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modifiers {
    /// Shift.
    pub shift: bool,
    /// Command on macOS, Ctrl on Windows.
    pub command: bool,
    /// Option, Alt.
    pub option: bool,
    /// Control on macOS.
    pub control: bool,
}

/// What a plug-in made of a [`UiEvent`], besides the parameters it changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiAnswer {
    /// The control as it looks now.
    pub drawing: Vec<DrawCmd>,
    /// It looks as before: there is no `drawing`.
    pub same: bool,
    /// The pointer is on something the plug-in would take hold of.
    pub on: bool,
    /// The plug-in has no handles, whatever its values are.
    pub never: bool,
    /// It follows the pointer until the button is up.
    pub drag: bool,
    /// It had a window of its own open meanwhile: BAE's comes to the front
    /// again.
    pub window: bool,
    /// The pointer it wants there (AE's number of it, 0: any).
    #[serde(default)]
    pub cursor: i32,
    /// What it writes into the Info panel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<Info>,
}

/// What a plug-in shows in the Info panel while the user works with its controls.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// A colour (red, green, blue, alpha).
    pub color: Option<[u8; 4]>,
    /// Its lines, from the top.
    pub lines: Vec<String>,
}

/// Straight red, green, blue, alpha.
pub type Rgba = [f32; 4];

/// A piece of a path.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PathEl {
    /// A new outline from here.
    Move([f32; 2]),
    /// A line to here.
    Line([f32; 2]),
    /// A Bézier curve: two control points, the end.
    Curve([[f32; 2]; 3]),
    /// A piece of a circle, an outline of its own unless one is begun.
    Arc {
        /// The circle's middle.
        center: [f32; 2],
        /// And radius.
        radius: f32,
        /// Where it starts, in degrees clockwise from the right.
        start: f32,
        /// How far it goes on from there.
        sweep: f32,
    },
    /// Back to where the outline began.
    Close,
}

/// How text is placed at its origin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    /// It begins there.
    #[default]
    Left,
    /// Its middle is there.
    Center,
    /// It ends there.
    Right,
}

/// One thing drawn, in points in the coordinates of [`UiEvent::frame`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DrawCmd {
    /// Keeps the transform and the clip for [`DrawCmd::Restore`].
    Save,
    /// The ones before the last [`DrawCmd::Save`].
    Restore,
    /// Applied before the transform there is: `x' = a x + c y + e`,
    /// `y' = b x + d y + f`.
    Transform([f32; 6]),
    /// Nothing outside of this shows: left, top, right, bottom.
    Clip([f32; 4]),
    /// A path filled.
    Fill {
        /// The path.
        path: Vec<PathEl>,
        /// Its colour.
        color: Rgba,
        /// Holes where it overlaps itself.
        even_odd: bool,
    },
    /// A line along a path.
    Stroke {
        /// The path.
        path: Vec<PathEl>,
        /// Its colour.
        color: Rgba,
        /// Its width.
        width: f32,
        /// Lengths of dashes and gaps (none: a whole line).
        dashes: Vec<f32>,
    },
    /// A line of text in BAE's own font.
    Text {
        /// On its baseline.
        origin: [f32; 2],
        /// The text.
        text: String,
        /// The font's size.
        size: f32,
        /// Its colour.
        color: Rgba,
        /// Where it is at `origin`.
        align: Align,
        /// Cut off where it is wider.
        width: Option<f32>,
        /// With an ellipsis then.
        ellipsis: bool,
    },
    /// An image, a pixel a point.
    Image {
        /// Its left top corner.
        origin: [f32; 2],
        /// Width and height.
        size: [u32; 2],
        /// Its pixels: premultiplied red, green, blue, alpha, rows from the top.
        #[serde(with = "hex")]
        rgba8: Vec<u8>,
        /// How much of it shows.
        opacity: f32,
        /// Points a pixel covers.
        scale: f32,
    },
}

/// Bytes as text: a list of numbers is four times as long.
mod hex {
    use serde::{Deserialize as _, Deserializer, Serializer, de::Error as _};

    pub fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let digits = bytes.iter().flat_map(|b| [b >> 4, b & 15]);
        let text: String = digits.map(|d| DIGITS[usize::from(d)] as char).collect();
        to.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = std::borrow::Cow::<str>::deserialize(from)?;
        let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        let pairs = text.as_bytes().chunks(2);
        pairs
            .map(|pair| Some(digit(pair[0])? << 4 | digit(*pair.get(1)?)?))
            .collect::<Option<_>>()
            .ok_or_else(|| D::Error::custom("bytes in hexadecimal"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_travels() {
        let drawing = vec![
            DrawCmd::Save,
            DrawCmd::Image {
                origin: [1.0, 2.5],
                size: [1, 2],
                rgba8: vec![0, 1, 127, 255, 16, 200, 9, 128],
                opacity: 0.5,
                scale: 1.0,
            },
            DrawCmd::Restore,
        ];
        let text = serde_json::to_string(&drawing).unwrap();
        assert!(text.contains("\"00017fff10c80980\""));
        assert_eq!(
            serde_json::from_str::<Vec<DrawCmd>>(&text).unwrap(),
            drawing
        );
        assert!(serde_json::from_str::<Vec<DrawCmd>>(&text.replace("7f", "7")).is_err());
    }
}
