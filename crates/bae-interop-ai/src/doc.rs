//! The Illustrator document model every reader produces (.ai/PDF, the
//! Illustrator bridge JSON, clipboard data) and the importer consumes.
//!
//! It is deliberately close to what Illustrator shows: artboards, layers,
//! groups, (compound) paths with an appearance of fills and strokes, and point
//! text. Paints are bae-vector's types ([`Paint`], [`Brush`], [`Gradient`]),
//! so a path's appearance is exactly what the shape layer will draw, and
//! [`AiLayer::to_shape_group`] gives the bae-vector shape tree directly (for
//! previews and tests).
//!
//! **Coordinates** are artboard space: points (1 pt = 1 px, like AE's Ai
//! import), origin at the artboard's top-left corner, x right, y down. Readers
//! bake every transform (PDF `cm`, Ai group transforms) into the geometry.
//!
//! **Order** is the Layers panel order: index 0 is the topmost item, the same
//! convention as AE's timeline and bae-vector's shape tree.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use bae_model::{BezierPath, TextDocument};
use bae_vector::kurbo::Affine;
use bae_vector::{
    BlendMode, Composite, GroupTransform, Operator, Paint, PathItem, PathSource, Repeater,
    ShapeGroup, ShapeItem,
};

use crate::unlike::Unlike;

/// Where a document came from (shown in the import report).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SourceFormat {
    /// An Illustrator file with PDF compatibility (its embedded PDF was read).
    AiPdf,
    /// A plain PDF file.
    Pdf,
    /// JSON written by the Illustrator bridge script (`bridges/ai/`).
    Bridge,
    /// Illustrator clipboard data (PDF or SVG flavor).
    Clipboard,
    Svg,
    /// Built in code.
    #[default]
    Code,
}

/// A whole Illustrator document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AiDocument {
    /// Display name, usually the file name without extension.
    pub name: String,
    pub source: SourceFormat,
    /// In Illustrator's artboard order.
    pub artboards: Vec<Artboard>,
    /// Problems the reader found (unsupported features, approximations).
    pub warnings: Vec<String>,
    /// Those the user is told about.
    pub unlike: Vec<Unlike>,
}

/// One artboard and the artwork on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Artboard {
    /// Illustrator's artboard name ("Artboard 1" / "画板 1" when unnamed).
    pub name: String,
    /// Top-left corner in document space (points, y down). Artboards are laid
    /// out side by side in Illustrator; this keeps that layout for the design
    /// workspace. Artwork coordinates are relative to this corner.
    pub origin: [f64; 2],
    /// Width and height in points.
    pub size: [f64; 2],
    /// Topmost layer first.
    pub layers: Vec<AiLayer>,
}

impl Artboard {
    /// The artboard's visible vector artwork (every visible layer, topmost
    /// first) as one bae-vector shape tree in artboard space: what the
    /// artboard looks like as footage, without text and clipping.
    pub fn to_shape_group(&self) -> ShapeGroup {
        let mut root = ShapeGroup::new();
        for layer in self.layers.iter().filter(|l| l.visible) {
            root.items.push(ShapeItem::Group(layer.to_shape_group()));
        }
        root
    }

    /// An empty artboard at the document origin.
    pub fn new(name: impl Into<String>, size: [f64; 2]) -> Self {
        Self {
            name: name.into(),
            origin: [0.0; 2],
            size,
            layers: Vec::new(),
        }
    }
}

/// A top-level Illustrator layer.
#[derive(Clone, Debug, PartialEq)]
pub struct AiLayer {
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    /// Topmost item first.
    pub items: Vec<AiItem>,
}

impl AiLayer {
    /// A visible, unlocked, empty layer.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            visible: true,
            locked: false,
            items: Vec::new(),
        }
    }

    /// The layer's vector artwork as a bae-vector shape tree, in artboard
    /// space: what the imported shape layer(s) draw, without text and clipping.
    pub fn to_shape_group(&self) -> ShapeGroup {
        let mut root = ShapeGroup::new();
        items_to_shapes(&self.items, &mut root.items);
        root
    }
}

/// One item of a layer or group.
#[derive(Clone, Debug, PartialEq)]
pub enum AiItem {
    Group(AiGroup),
    Path(AiPath),
    Text(AiText),
    Image(AiImage),
}

impl AiItem {
    pub fn name(&self) -> Option<&str> {
        match self {
            AiItem::Group(g) => g.name.as_deref(),
            AiItem::Path(p) => p.name.as_deref(),
            AiItem::Text(t) => t.name.as_deref(),
            AiItem::Image(i) => i.name.as_deref(),
        }
    }
}

/// A group (or clip group).
#[derive(Clone, Debug, PartialEq)]
pub struct AiGroup {
    pub name: Option<String>,
    /// `[0, 1]`.
    pub opacity: f64,
    pub blend: BlendMode,
    pub hidden: bool,
    /// Clipping path of a clip group (Ai "Make Clipping Mask"); the sub-paths
    /// are combined with the non-zero rule.
    pub clip: Option<Vec<BezierPath>>,
    /// More clipping paths that cut it: of the clip groups it was in.
    pub clips: Vec<Vec<BezierPath>>,
    /// What is in it blends only with what is in it (Transparency ▸ Isolate Blending).
    pub isolated: bool,
    /// What is done to all of it as one picture, the first one first. The opacity and the
    /// blending mode come after them.
    pub effects: Vec<AiEffect>,
    /// An opacity mask on all of that.
    pub mask: Option<Box<AiMask>>,
    /// Topmost item first.
    pub items: Vec<AiItem>,
}

/// An opacity mask: what has it is there as much as this is light. Where this is nothing it is
/// dark.
#[derive(Clone, Debug, PartialEq)]
pub struct AiMask {
    /// As much as it is dark.
    pub inverted: bool,
    /// Topmost first.
    pub items: Vec<AiItem>,
}

/// A live effect of Illustrator's that something of After Effects does as well. Lengths are in
/// points; a blur is said by its standard deviation.
#[derive(Clone, Debug, PartialEq)]
pub enum AiEffect {
    Shadow {
        offset: [f64; 2],
        blur: f64,
        light: AiLight,
    },
    OuterGlow {
        blur: f64,
        light: AiLight,
    },
    Blur {
        blur: f64,
    },
}

/// How a shadow or a glow is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AiLight {
    pub color: [f32; 3],
    /// `[0, 1]`.
    pub opacity: f64,
    pub blend: BlendMode,
}

impl AiEffect {
    /// How far it reaches beyond what it is applied to: left, top, right, bottom.
    pub fn reach(&self) -> [f64; 4] {
        match self {
            AiEffect::Shadow { offset, blur, .. } => {
                let [x, y] = *offset;
                [
                    3.0 * blur - x,
                    3.0 * blur - y,
                    3.0 * blur + x,
                    3.0 * blur + y,
                ]
                .map(|v| v.max(0.0))
            }
            AiEffect::OuterGlow { blur, .. } | AiEffect::Blur { blur } => [3.0 * blur; 4],
        }
    }
}

impl AiGroup {
    /// An empty, fully opaque, normal group.
    pub fn new(name: Option<String>) -> Self {
        Self {
            name,
            opacity: 1.0,
            blend: BlendMode::Normal,
            hidden: false,
            clip: None,
            clips: Vec::new(),
            isolated: false,
            effects: Vec::new(),
            mask: None,
            items: Vec::new(),
        }
    }

    /// Whether what is in it is one picture before it is part of anything else.
    pub(crate) fn is_picture(&self) -> bool {
        !self.effects.is_empty() || self.mask.is_some()
    }
}

/// A path or compound path with its appearance.
#[derive(Clone, Debug, PartialEq)]
pub struct AiPath {
    pub name: Option<String>,
    /// One entry for a simple path, several for a compound path.
    pub subpaths: Vec<BezierPath>,
    /// What changes the outline before it is painted, the first one first.
    pub operators: Vec<Operator>,
    /// Fills and strokes, topmost first (Appearance panel order). Illustrator's
    /// default appearance is `[stroke, fill]`. Composite is always
    /// [`Composite::Below`], AE's default.
    pub paints: Vec<Paint>,
    /// All of it again, painted, below itself.
    pub repeater: Option<Repeater>,
    /// `[0, 1]`.
    pub opacity: f64,
    pub blend: BlendMode,
    pub hidden: bool,
}

impl AiPath {
    /// A visible, unpainted path.
    pub fn new(subpaths: Vec<BezierPath>) -> Self {
        Self {
            name: None,
            subpaths,
            operators: Vec::new(),
            paints: Vec::new(),
            repeater: None,
            opacity: 1.0,
            blend: BlendMode::Normal,
            hidden: false,
        }
    }

    /// Adds a paint below the existing ones (builder style).
    #[must_use]
    pub fn with_paint(mut self, paint: Paint) -> Self {
        self.paints.push(paint);
        self
    }
}

/// An image: embedded ones with their pixels, linked ones with their file.
#[derive(Clone, PartialEq)]
pub struct AiImage {
    pub name: Option<String>,
    pub size: [u32; 2],
    /// Straight RGBA, 8 bits a channel, from the top left.
    pub pixels: Option<Arc<Vec<u8>>>,
    pub file: Option<PathBuf>,
    /// From the image's pixels to the artboard.
    pub to_board: Affine,
    /// `[0, 1]`.
    pub opacity: f64,
    pub blend: BlendMode,
    pub hidden: bool,
    /// Clipping paths that cut it, on the artboard.
    pub clips: Vec<Vec<BezierPath>>,
    /// Its pixels are still to be drawn: this again and again.
    pub tile: Option<Arc<AiTile>>,
    /// A pattern in which something would blend with what is below it.
    pub blends: bool,
}

/// The piece a pattern repeats.
#[derive(Clone, Debug, PartialEq)]
pub struct AiTile {
    /// Its pixels, 1 pt each.
    pub size: [u32; 2],
    /// Topmost first.
    pub items: Vec<AiItem>,
    /// From its pixels to those of the image.
    pub to_image: Affine,
    /// Only where these are drawn, in the image's pixels; empty: everywhere.
    pub within: Vec<AiItem>,
}

impl fmt::Debug for AiImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiImage")
            .field("name", &self.name)
            .field("size", &self.size)
            .field("embedded", &self.pixels.is_some())
            .field("to_board", &self.to_board)
            .field("opacity", &self.opacity)
            .field("clips", &self.clips.len())
            .finish_non_exhaustive()
    }
}

/// Point text. Until text import lands (bae-text, workstream 05) it becomes a
/// text layer with a single-style text document.
#[derive(Clone, Debug, PartialEq)]
pub struct AiText {
    pub name: Option<String>,
    /// Lines separated by `\r` (AE's convention) or `\n`.
    pub text: String,
    /// PostScript font name, e.g. `MyriadPro-Regular`.
    pub font: String,
    /// Points.
    pub size: f64,
    /// Baseline origin of the first line, artboard space.
    pub position: [f64; 2],
    /// Degrees, clockwise.
    pub rotation: f64,
    /// Percent (horizontal / vertical scale of the text matrix).
    pub scale: [f64; 2],
    /// Straight RGBA; `None` = no fill.
    pub fill: Option<[f64; 4]>,
    /// Straight RGBA and width.
    pub stroke: Option<([f64; 4], f64)>,
    /// `left`, `center` or `right` (bae-model `TextDocument::justification`).
    pub justification: String,
    /// `[0, 1]`.
    pub opacity: f64,
    pub blend: BlendMode,
    pub hidden: bool,
    /// All its settings, where they are known: every run of characters and paragraph, the box.
    pub document: Option<Box<TextDocument>>,
    /// Clipping paths that cut it, on the artboard.
    pub clips: Vec<Vec<BezierPath>>,
    /// Degrees that its letters lean to the right, before it is scaled and turned.
    pub slant: f64,
    pub path: Option<Box<AiTextPath>>,
    /// What it is in, from the text's position, where that is another shape than its box.
    pub shape: Option<Box<BezierPath>>,
}

/// What a text runs along.
#[derive(Clone, Debug, PartialEq)]
pub struct AiTextPath {
    /// From the text's position.
    pub path: BezierPath,
    /// Along it before the text begins, and, less than none, back from where it ends.
    pub margins: [f64; 2],
    pub reversed: bool,
}

impl AiText {
    /// Black, left-aligned point text.
    pub fn new(text: impl Into<String>, font: impl Into<String>, size: f64) -> Self {
        Self {
            name: None,
            text: text.into(),
            font: font.into(),
            size,
            position: [0.0; 2],
            rotation: 0.0,
            scale: [100.0; 2],
            fill: Some([0.0, 0.0, 0.0, 1.0]),
            stroke: None,
            justification: "left".to_owned(),
            document: None,
            slant: 0.0,
            path: None,
            shape: None,
            clips: Vec::new(),
            opacity: 1.0,
            blend: BlendMode::Normal,
            hidden: false,
        }
    }

    /// From the text's own space, y down, to the artboard; it is moved to its position after
    /// that.
    pub fn axes(&self) -> Affine {
        let [wide, high] = self.scale.map(|v| v / 100.0);
        let lean = -self.slant.to_radians().tan() * wide;
        Affine::rotate(self.rotation.to_radians()) * Affine::new([wide, 0.0, lean, high, 0.0, 0.0])
    }

    /// Puts it where `by` puts its own space; `None`: that is not a place letters can have.
    #[must_use]
    pub fn placed(mut self, by: Affine) -> Option<Self> {
        let [a, b, c, d, x, y] = by.as_coeffs();
        let wide = a.hypot(b);
        let high = (a * d - b * c) / wide;
        if !(wide > 0.0 && high.abs() > 0.0 && high.is_finite()) {
            return None;
        }
        self.position = [x, y];
        self.rotation = b.atan2(a).to_degrees();
        self.scale = [wide * 100.0, high * 100.0];
        self.slant = -((a * c + b * d) / wide / wide).atan().to_degrees();
        Some(self)
    }
}

fn items_to_shapes(items: &[AiItem], out: &mut Vec<ShapeItem>) {
    for item in items {
        match item {
            AiItem::Group(g) if !g.hidden => {
                let mut group = ShapeGroup {
                    transform: GroupTransform {
                        opacity: g.opacity * 100.0,
                        ..GroupTransform::default()
                    },
                    blend: g.blend,
                    ..ShapeGroup::default()
                };
                items_to_shapes(&g.items, &mut group.items);
                out.push(ShapeItem::Group(group));
            }
            AiItem::Path(p) if !p.hidden => out.push(ShapeItem::Group(path_group(p))),
            _ => {}
        }
    }
}

/// The group a path becomes: its sub-paths, what changes them, then its paints (AE's layout
/// for "Create Shapes from Vector Layer").
pub(crate) fn path_group(p: &AiPath) -> ShapeGroup {
    let mut group = ShapeGroup {
        transform: GroupTransform {
            opacity: p.opacity * 100.0,
            ..GroupTransform::default()
        },
        blend: p.blend,
        ..ShapeGroup::default()
    };
    for sub in &p.subpaths {
        group.items.push(ShapeItem::Path(PathItem {
            source: PathSource::Bezier(sub.clone().into()),
            direction: bae_vector::Direction::Normal,
        }));
    }
    let operators = p.operators.iter().cloned();
    group.items.extend(operators.map(ShapeItem::Operator));
    for paint in &p.paints {
        group.items.push(ShapeItem::Paint(Paint {
            composite: Composite::Below,
            ..paint.clone()
        }));
    }
    let repeater = p.repeater.map(Operator::Repeater);
    group.items.extend(repeater.map(ShapeItem::Operator));
    group
}
