//! Prim types and per-sublayer prim specs.

use std::borrow::Cow;
use std::fmt;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::attr_map::AttrMap;
use crate::path::PrimPath;

/// The type of a prim. Built-in types are the associated constants; plugins register
/// their own types as `"<plugin-id>:<Type>"` (e.g. `"com.example.particles:Emitter"`).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PrimType(Cow<'static, str>);

macro_rules! prim_types {
    ($($(#[$m:meta])* $konst:ident = $name:literal;)*) => {
        impl PrimType {
            $( $(#[$m])* pub const $konst: PrimType = PrimType(Cow::Borrowed($name)); )*

            /// All built-in prim types.
            pub const BUILTIN: &'static [PrimType] = &[$(PrimType::$konst),*];
        }
    };
}

prim_types! {
    /// Project settings (one per project, at `/project`).
    PROJECT = "Project";
    /// Project panel folder.
    FOLDER = "Folder";
    /// Composition: size, frame rate, duration, background color, work area.
    COMP = "Comp";
    /// A layer inside a comp; its kind is the `kind` attribute ([`LayerKind`]).
    LAYER = "Layer";
    SHAPE_GROUP = "ShapeGroup";
    PATH = "Path";
    RECT = "Rect";
    ELLIPSE = "Ellipse";
    STAR = "Star";
    FILL = "Fill";
    STROKE = "Stroke";
    GRADIENT_FILL = "GradientFill";
    GRADIENT_STROKE = "GradientStroke";
    /// Shape operator (merge paths, trim paths, repeater, offset, round corners …);
    /// the operator is the `operator` attribute.
    SHAPE_OPERATOR = "ShapeOperator";
    MASK = "Mask";
    MOTION_TRACKER = "MotionTracker";
    TRACK_POINT = "TrackPoint";
    /// Comp or layer marker (`time` attribute; layer markers use layer time).
    MARKER = "Marker";
    /// A comp's essential property (Essential Graphics, [`crate::essential`]).
    ESSENTIAL_PROPERTY = "EssentialProperty";
    /// A group in a comp's Essential Graphics list.
    ESSENTIAL_GROUP = "EssentialGroup";
    /// A comment in a comp's Essential Graphics list.
    ESSENTIAL_COMMENT = "EssentialComment";
    /// Text animator group under a text layer.
    TEXT_ANIMATOR = "TextAnimator";
    /// Range / wiggly / expression selector under a text animator.
    TEXT_SELECTOR = "TextSelector";
    /// Effect instance; `match_name` attribute names the effect.
    EFFECT = "Effect";
    /// One brush, clone or eraser stroke under a Paint effect (`ADBE Paint`).
    PAINT_STROKE = "PaintStroke";
    /// One pin under a Puppet effect (`ADBE FreePin3`).
    PUPPET_PIN = "PuppetPin";
    /// Illustrator-style document (`docs/spec/draw-model.md`): artboards, layers of
    /// artwork, swatches.
    DRAWING = "Drawing";
    /// Artboard of a drawing.
    ARTBOARD = "Artboard";
    /// Layer of a drawing.
    ART_LAYER = "ArtLayer";
    ART_GROUP = "ArtGroup";
    /// Path or compound path of a drawing, with its fills and strokes.
    ART_PATH = "ArtPath";
    ART_TEXT = "ArtText";
    /// Placed picture of a drawing.
    ART_IMAGE = "ArtImage";
    /// Instance of a symbol.
    ART_INSTANCE = "ArtInstance";
    ART_MESH = "ArtMesh";
    /// Opacity mask of what it is in.
    ART_MASK = "ArtMask";
    SYMBOL = "Symbol";
    SWATCH = "Swatch";
    /// Swatches of a drawing that belong together: they are in it.
    SWATCH_GROUP = "SwatchGroup";
    PATTERN = "Pattern";
    BRUSH = "Brush";
    GRAPHIC_STYLE = "GraphicStyle";
    TEXT_STYLE = "TextStyle";
    /// Photoshop-style document (`docs/spec/photo-model.md`): layers of pixels and more.
    PHOTO = "Photo";
    /// A layer of a photo document; what it is is its `kind`.
    PHOTO_LAYER = "PhotoLayer";
    /// Mask of pixels, of a layer or its smart filters.
    PHOTO_MASK = "PhotoMask";
    /// Path of the Paths panel, or a vector mask.
    PHOTO_PATH = "PhotoPath";
    /// Saved selection or spot color.
    PHOTO_CHANNEL = "PhotoChannel";
    /// Layer comp.
    PHOTO_COMP = "PhotoComp";
    PHOTO_GUIDE = "PhotoGuide";
    PHOTO_SLICE = "PhotoSlice";
    /// Note, color sampler or count mark.
    PHOTO_NOTE = "PhotoNote";
    BOARD = "Board";
    PANEL = "Panel";
    SHOT = "Shot";
    /// An edit: tracks of clips, over and next to each other.
    SEQUENCE = "Sequence";
    /// A track of a sequence; their order is V1, V2 …, then A1, A2 …
    TRACK = "Track";
    /// A piece of a source on a track.
    CLIP = "Clip";
    /// How a clip comes or goes: its `transition_in` or `transition_out` child.
    TRANSITION = "Transition";
    ASSET = "Asset";
}

impl PrimType {
    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        PrimType(name.into())
    }

    /// Parse a type name, reusing the built-in constant when there is one.
    pub fn parse(name: &str) -> Self {
        PrimType::BUILTIN
            .iter()
            .find(|t| t.as_str() == name)
            .cloned()
            .unwrap_or_else(|| PrimType(Cow::Owned(name.to_owned())))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Built-in types are the constants on [`PrimType`]; everything else is a plugin type.
    pub fn is_builtin(&self) -> bool {
        Self::BUILTIN.contains(self)
    }

    /// Plugin ID for plugin-defined types (`"<plugin-id>:<Type>"`).
    pub fn plugin_id(&self) -> Option<&str> {
        self.0.rsplit_once(':').map(|(id, _)| id)
    }
}

impl fmt::Display for PrimType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for PrimType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PrimType({})", self.0)
    }
}

impl Serialize for PrimType {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for PrimType {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = Cow::<str>::deserialize(d)?;
        Ok(PrimType::parse(&s))
    }
}

impl JsonSchema for PrimType {
    fn schema_name() -> Cow<'static, str> {
        "PrimType".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let builtin: Vec<&str> = PrimType::BUILTIN.iter().map(PrimType::as_str).collect();
        json_schema!({
            "type": "string",
            "description": format!(
                "Prim type. Built-in: {}. Plugin types are \"<plugin-id>:<Type>\".",
                builtin.join(", ")
            ),
        })
    }
}

/// Layer kinds (value of the `kind` attribute on `Layer` prims).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    Shape,
    Text,
    Solid,
    Footage,
    Null,
    Camera,
    Light,
    Adjustment,
    PreComp,
    Audio,
    /// AE 26's parametric mesh layers (Layer > New > 3D Shape: cube, sphere,
    /// plane, torus, cone, cylinder).
    Mesh,
}

impl LayerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LayerKind::Shape => "shape",
            LayerKind::Text => "text",
            LayerKind::Solid => "solid",
            LayerKind::Footage => "footage",
            LayerKind::Null => "null",
            LayerKind::Camera => "camera",
            LayerKind::Light => "light",
            LayerKind::Adjustment => "adjustment",
            LayerKind::PreComp => "pre_comp",
            LayerKind::Audio => "audio",
            LayerKind::Mesh => "mesh",
        }
    }

    /// Whose other layers go when a layer of this kind is soloed.
    pub fn solo_group(self) -> SoloGroup {
        match self {
            LayerKind::Camera => SoloGroup::Camera,
            LayerKind::Light => SoloGroup::Light,
            LayerKind::Audio => SoloGroup::Sound,
            _ => SoloGroup::Picture,
        }
    }
}

/// The layers a solo switch counts among: a soloed layer hides the others of its
/// group and none else (AE 26.2.1: with a picture soloed every light and camera
/// still works, a soloed light puts out the other lights only). Sound counts for
/// itself, that of layers with a picture too: among the layers heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoloGroup {
    Picture,
    Light,
    Camera,
    Sound,
}

/// Whether a spec defines a prim or only overrides one defined in a weaker sublayer
/// (USD `def` / `over`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Specifier {
    #[default]
    Def,
    Over,
}

impl Specifier {
    pub fn as_str(self) -> &'static str {
        match self {
            Specifier::Def => "def",
            Specifier::Over => "over",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "def" => Some(Specifier::Def),
            "over" => Some(Specifier::Over),
            _ => None,
        }
    }
}

/// A reference from one prim to another prim, possibly in another project
/// (pre-comps of linked projects, linked Ai artboards).
///
/// The referenced prim's subtree is composed under the referencing prim, weaker than
/// the referencing prim's own opinions.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Reference {
    /// Path of another project (`.bae` directory), relative to this project; `None`
    /// means the same project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub prim: PrimPath,
}

/// One sublayer's opinions about one prim (not including children).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrimSpec {
    #[serde(default)]
    pub specifier: Specifier,
    /// Type opinion; usually only on `def` specs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prim_type: Option<PrimType>,
    #[serde(default, skip_serializing_if = "AttrMap::is_empty")]
    pub attrs: AttrMap,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<Reference>,
}

impl PrimSpec {
    /// An `over` without an opinion: only the way to what is below it.
    pub fn says_nothing(&self) -> bool {
        self.specifier == Specifier::Over
            && self.attrs.is_empty()
            && self.references.is_empty()
            && self.prim_type.is_none()
    }

    pub fn def(prim_type: PrimType) -> Self {
        PrimSpec {
            specifier: Specifier::Def,
            prim_type: Some(prim_type),
            ..Default::default()
        }
    }
}

/// A prim spec with its descendants, used to restore deleted subtrees (undo) and to
/// copy/paste or export subtrees.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrimTree {
    pub name: String,
    #[serde(flatten)]
    pub spec: PrimSpec,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<PrimTree>,
}

impl PrimTree {
    /// What is at `path` now with all below it, whatever sublayers it comes from.
    pub fn of(stage: &crate::Stage, path: &PrimPath) -> Self {
        let view = stage.prim(path);
        let mut attrs = AttrMap::new();
        if let Some(view) = &view {
            for name in view.attr_names() {
                if let Some(attr) = view.attr(name) {
                    attrs.insert(name.into(), attr.clone());
                }
            }
        }
        let spec = PrimSpec {
            specifier: Specifier::Def,
            prim_type: view.as_ref().and_then(|v| v.prim_type().cloned()),
            attrs,
            references: view
                .as_ref()
                .map_or(Vec::new(), |v| v.references().to_vec()),
        };
        let children = stage.children(path);
        PrimTree {
            name: path.name().to_owned(),
            spec,
            children: children.iter().map(|c| PrimTree::of(stage, c)).collect(),
        }
    }

    /// Number of prims in this tree.
    pub fn len(&self) -> usize {
        1 + self.children.iter().map(PrimTree::len).sum::<usize>()
    }

    pub fn is_empty(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prim_type_serde() {
        let t: PrimType = serde_json::from_str("\"Comp\"").unwrap();
        assert_eq!(t, PrimType::COMP);
        assert!(t.is_builtin());
        let p: PrimType = serde_json::from_str("\"com.example.fx:Emitter\"").unwrap();
        assert!(!p.is_builtin());
        assert_eq!(p.plugin_id(), Some("com.example.fx"));
    }
}
