//! Photo documents (Photoshop-style), their layers, masks, channels and paths:
//! `docs/spec/photo-model.md`.
//!
//! Every layer is one type with a `kind`: a text that becomes pixels, or layers that become a
//! smart object, stay the same prim, and so do their mask, their styles and whoever shows them.

use super::{
    AttrDef, DefaultValue, PrimSchema, boolean, choice, color, float, int, prim_ref, string, vec2,
};
use crate::prim::PrimType;
use crate::value::ValueType;

const fn floats(n: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::FloatList, DefaultValue::None, false)
}

const fn bytes(n: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::Bytes, DefaultValue::None, false)
}

/// Pixels ([`crate::tiles`]).
const fn tiles(n: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::Tiles, DefaultValue::None, false)
}

const fn number(n: &'static str, v: f64) -> AttrDef {
    float(n, v).fixed()
}

/// Photoshop's blend modes, in the order of its menu; the first is of groups only.
pub const PHOTO_BLEND: &[&str] = &[
    "pass_through",
    "normal",
    "dissolve",
    "darken",
    "multiply",
    "color_burn",
    "linear_burn",
    "darker_color",
    "lighten",
    "screen",
    "color_dodge",
    "linear_dodge",
    "lighter_color",
    "overlay",
    "soft_light",
    "hard_light",
    "vivid_light",
    "linear_light",
    "pin_light",
    "hard_mix",
    "difference",
    "exclusion",
    "subtract",
    "divide",
    "hue",
    "saturation",
    "color",
    "luminosity",
];

/// The kinds of a photo layer ([`PHOTO_LAYER`]).
pub const PHOTO_KINDS: &[&str] = &[
    "pixels",
    "group",
    "artboard",
    "adjustment",
    "fill",
    "shape",
    "text",
    "smart",
    "frame",
];

const WARPS: &[&str] = &[
    "none",
    "arc",
    "arc_lower",
    "arc_upper",
    "arch",
    "bulge",
    "shell_lower",
    "shell_upper",
    "flag",
    "wave",
    "fish",
    "rise",
    "fisheye",
    "inflate",
    "squeeze",
    "twist",
    "custom",
];

const GRADIENTS: &[&str] = &["linear", "radial", "angle", "reflected", "diamond"];
const MIXING: &[&str] = &["classic", "perceptual", "linear", "smooth", "stripes"];

const WHITE: [f64; 4] = [1.0, 1.0, 1.0, 1.0];

/// A photo layer also has the fill and stroke of artwork ([`super::draw`]); these are what
/// Photoshop's gradients and patterns have beside them.
const PAINT: &[AttrDef] = &[
    choice("fill:gradient_style", "linear", GRADIENTS)
        .doc("In place of `fill:gradient_type` and its points: it goes by the layer's bounds."),
    vec2("fill:gradient_offset", [0.0, 0.0]).doc("Percent of the bounds."),
    boolean("fill:gradient_reverse", false),
    boolean("fill:gradient_dither", false),
    boolean("fill:gradient_align", true)
        .doc("The bounds are the layer's; else they are the document's."),
    choice("fill:gradient_method", "classic", MIXING),
    vec2("fill:pattern_scale", [100.0, 100.0]),
    float("fill:pattern_rotation", 0.0),
    vec2("fill:pattern_phase", [0.0, 0.0]),
    boolean("fill:pattern_linked", true).doc("The pattern moves with the layer."),
    choice("stroke:gradient_style", "linear", GRADIENTS),
    vec2("stroke:gradient_offset", [0.0, 0.0]),
    boolean("stroke:gradient_reverse", false),
    boolean("stroke:gradient_dither", false),
    boolean("stroke:gradient_align", true),
    choice("stroke:gradient_method", "classic", MIXING),
    vec2("stroke:pattern_scale", [100.0, 100.0]),
    float("stroke:pattern_rotation", 0.0),
    vec2("stroke:pattern_phase", [0.0, 0.0]),
    boolean("stroke:pattern_linked", true),
];

/// What prims of a type have beside the attributes in their own schema.
pub(super) fn shared(prim_type: &PrimType) -> &'static [AttrDef] {
    match *prim_type == PrimType::PHOTO_LAYER {
        true => PAINT,
        false => &[],
    }
}

/// One after the other in [`super::SCHEMAS`].
pub(super) const PHOTO: PrimSchema = PrimSchema {
    prim_type: PrimType::PHOTO,
    doc: "Photoshop-style document: layers of pixels and more, topmost first. A pixel is a pixel \
          of a comp. (Shown to users as a document.)",
    attrs: &[
        string("name"),
        int("label", 0),
        int("width", 1920),
        int("height", 1080),
        vec2("origin", [0.0, 0.0])
            .fixed()
            .doc("Where the canvas's top left corner is. Cropping moves it, not the layers."),
        number("resolution", 72.0)
            .at_least(1.0)
            .doc("Pixels per inch."),
        choice(
            "color:mode",
            "rgb",
            &[
                "rgb",
                "cmyk",
                "lab",
                "gray",
                "duotone",
                "indexed",
                "bitmap",
                "multichannel",
            ],
        ),
        int("color:depth", 8).doc("Bits a channel: 1 (bitmap), 8, 16 or 32 (float)."),
        string("color:profile").doc("Name of its ICC profile; empty: none."),
        prim_ref("color:profile_file").doc("The profile, an asset of the project."),
        bytes("color:table").doc("Colors of an indexed document, inks and curves of a duotone."),
        number("light:angle", 120.0).doc("Global Light, degrees."),
        number("light:altitude", 30.0),
        choice(
            "units",
            "px",
            &["px", "in", "cm", "mm", "pt", "pc", "percent"],
        )
        .doc("Of rulers and panels; every number here is in pixels."),
        string("psd:of").doc("Fingerprint of the .psd file it was opened from, kept beside it."),
        bytes("psd:setup").doc("Settings of that file that BAE does not know."),
    ],
};

pub(super) const PHOTO_LAYER: PrimSchema = PrimSchema {
    prim_type: PrimType::PHOTO_LAYER,
    doc: "Layer of a photo document. Groups and artboards have layers in them, topmost first.",
    attrs: &[
        string("name"),
        choice("kind", "pixels", PHOTO_KINDS),
        tiles("pixels").doc(
            "Of a pixel layer, from `position` on: the color channels of the document and how much \
             is there, not multiplied.",
        ),
        boolean("dissolved", false).doc(
            "It was ungrouped: what somebody else put into it at the same time is beside it, not \
             in it.",
        ),
        boolean("visible", true),
        int("label", 0),
        boolean("background", false)
            .doc("The Background: below all others, locked, no transparency."),
        float("transform:opacity", 100.0).within(0.0, 100.0),
        float("fill_opacity", 100.0)
            .within(0.0, 100.0)
            .doc("Of what is in the layer, not of its styles."),
        choice("blend_mode", "normal", PHOTO_BLEND)
            .doc("`pass_through`: a group's layers blend with what is below the group."),
        prim_ref("clip_to").doc(
            "The layer beside it, below, whose outline it is clipped to. What is between them is \
             clipped, too. Where that layer is gone or elsewhere, it is not clipped.",
        ),
        choice("knockout", "none", &["none", "shallow", "deep"]),
        string("blend:channels").doc("The channels it leaves as they are, with spaces: `g b`."),
        floats("blend:if").doc(
            "Blend If, 0–1: of gray and then of every channel eight numbers, black from and to \
             and white from and to of this layer, then of the one below.",
        ),
        boolean("blend:interior", false).doc("Blend Interior Effects as Group."),
        boolean("blend:clipped", true).doc("Blend Clipped Layers as Group."),
        boolean("blend:shapes", true).doc("Transparency Shapes Layer."),
        boolean("blend:mask_hides", false).doc("Layer Mask Hides Effects."),
        boolean("blend:vector_mask_hides", false),
        boolean("locked", false),
        boolean("lock:pixels", false),
        boolean("lock:transparency", false),
        boolean("lock:position", false),
        boolean("lock:artboard", false),
        string("link").doc("Layers with the same one move together."),
        vec2("position", [0.0, 0.0]).doc(
            "Whole pixels: where the pixels of a pixel layer begin, or the corner of an artboard.",
        ),
        vec2("transform:position", [0.0, 0.0]).doc("Of text, shapes and smart objects."),
        vec2("transform:anchor_point", [0.0, 0.0]),
        vec2("transform:scale", [100.0, 100.0]),
        float("transform:rotation", 0.0),
        float("transform:skew", 0.0),
        choice("warp:style", "none", WARPS).doc("Of text and smart objects."),
        float("warp:bend", 50.0).within(-100.0, 100.0),
        float("warp:horizontal", 0.0).within(-100.0, 100.0),
        float("warp:vertical", 0.0).within(-100.0, 100.0),
        choice("warp:axis", "horizontal", &["horizontal", "vertical"]),
        floats("warp:mesh").doc("Of `custom`: columns, rows, then x and y of every point."),
        prim_ref("source").doc(
            "Of a smart object: another Photo (embedded), an asset (linked), a Drawing or a Comp.",
        ),
        floats("smart:corners").doc("Its corners where they are not a parallelogram: x and y."),
        vec2("board:size", [1920.0, 1080.0]).fixed(),
        choice(
            "board:background",
            "white",
            &["white", "black", "transparent", "color"],
        ),
        color("board:color", WHITE).fixed(),
        AttrDef::new(
            "text:source",
            ValueType::TextDocument,
            DefaultValue::None,
            true,
        )
        .doc("As a text layer's."),
        choice("text:kind", "point", &["point", "area", "path"]),
        vec2("text:size", [0.0, 0.0]).fixed().doc("Of the box."),
        choice(
            "text:edges",
            "sharp",
            &[
                "none",
                "sharp",
                "crisp",
                "strong",
                "smooth",
                "platform",
                "platform_lcd",
            ],
        )
        .doc("Anti-aliasing."),
        string("psd:of").doc(
            "The layer of a .psd file it is: `<fingerprint of the file>:<layer id>`. What is as it \
             was there is written back as it is there.",
        ),
        bytes("psd:raw").doc("What that layer has that BAE does not know, as it is there."),
    ],
};

pub(super) const PHOTO_MASK: PrimSchema = PrimSchema {
    prim_type: PrimType::PHOTO_MASK,
    doc: "Mask of the layer or the smart filters it is in: one channel of pixels.",
    attrs: &[
        tiles("pixels").doc("One channel: what it shows of the layer."),
        vec2("position", [0.0, 0.0]).doc("Whole pixels."),
        boolean("outside", true).doc("It shows what is where it has no pixels."),
        boolean("enabled", true),
        boolean("linked", true).doc("It moves with the layer."),
        float("density", 100.0).within(0.0, 100.0),
        float("feather", 0.0).within(0.0, 1000.0),
    ],
};

pub(super) const PHOTO_PATH: PrimSchema = PrimSchema {
    prim_type: PrimType::PHOTO_PATH,
    doc: "Path of the Paths panel, or a vector mask: outlines (ArtPath), each put together with \
          those before it (`combine`).",
    attrs: &[
        string("name"),
        choice("path_kind", "saved", &["saved", "work", "clipping"]),
        number("flatness", 0.0)
            .at_least(0.0)
            .doc("Of the clipping path."),
        boolean("inverted", false),
        boolean("enabled", true),
        boolean("linked", true),
        float("density", 100.0).within(0.0, 100.0),
        float("feather", 0.0).within(0.0, 1000.0),
    ],
};

pub(super) const PHOTO_CHANNEL: PrimSchema = PrimSchema {
    prim_type: PrimType::PHOTO_CHANNEL,
    doc: "Channel beside those of the colors: a saved selection, or a spot color.",
    attrs: &[
        string("name"),
        choice("channel_kind", "masked", &["masked", "selected", "spot"])
            .doc("What its color shows: what is masked, what is selected, or the ink itself."),
        tiles("pixels").doc("One channel."),
        vec2("position", [0.0, 0.0]).doc("Whole pixels."),
        color("color", [1.0, 0.0, 0.0, 1.0]).fixed(),
        floats("ink").doc("Of a spot color, as `fill:ink`."),
        number("opacity", 50.0)
            .within(0.0, 100.0)
            .doc("Or the solidity of an ink."),
    ],
};

pub(super) const PHOTO_COMP: PrimSchema = PrimSchema {
    prim_type: PrimType::PHOTO_COMP,
    doc: "Layer comp: how the layers were when it was made or updated.",
    attrs: &[
        string("name"),
        string("comment"),
        boolean("has_visibility", true),
        boolean("has_position", false),
        boolean("has_appearance", false),
        boolean("has_smart", false).doc("Which comp the smart objects show."),
        string("layers").doc("JSON: of each layer what of these it was."),
    ],
};

pub(super) const PHOTO_GUIDE: PrimSchema = PrimSchema {
    prim_type: PrimType::PHOTO_GUIDE,
    doc: "Guide of a photo document.",
    attrs: &[
        choice("axis", "horizontal", &["horizontal", "vertical"]),
        number("at", 0.0).doc("Pixels from the top, or the left."),
        prim_ref("board").doc("The artboard it is of; its corner is then the start."),
    ],
};

pub(super) const PHOTO_SLICE: PrimSchema = PrimSchema {
    prim_type: PrimType::PHOTO_SLICE,
    doc: "Slice of a photo document, for the web.",
    attrs: &[
        string("name"),
        choice("slice_kind", "image", &["image", "no_image", "table"]),
        vec2("origin", [0.0, 0.0]).fixed(),
        vec2("size", [0.0, 0.0]).fixed(),
        prim_ref("layer").doc("The layer whose bounds it has instead."),
        string("url"),
        string("target"),
        string("message"),
        string("alt"),
        string("text").doc("Of one without an image."),
    ],
};

pub(super) const PHOTO_NOTE: PrimSchema = PrimSchema {
    prim_type: PrimType::PHOTO_NOTE,
    doc: "Note, color sampler or count mark on a photo document.",
    attrs: &[
        choice("note_kind", "note", &["note", "sampler", "count"]),
        vec2("at", [0.0, 0.0]).fixed(),
        string("text"),
        string("author"),
        color("color", [1.0, 0.9, 0.3, 1.0]).fixed(),
        int("group", 0).doc("Of count marks."),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::PrimPath;
    use crate::schema::{BLEND_MODES, attr_def, check_value};
    use crate::value::Value;

    #[test]
    fn a_layer_has_the_fill_and_stroke_of_artwork() {
        let path = PrimPath::new("/photos/a/layers/b").unwrap();
        let check =
            |attr: &str, v: Value| check_value(&path, Some(&PrimType::PHOTO_LAYER), attr, &v);
        check("fill:kind", Value::Enum("gradient".into())).unwrap();
        check("fill:gradient_style", Value::Enum("diamond".into())).unwrap();
        check("stroke:width", Value::Float(2.0)).unwrap();
        check("stroke:width", Value::Bool(true)).unwrap_err();
        check("blend_mode", Value::Enum("pass_through".into())).unwrap();
        check("blend_mode", Value::Enum("dancing_dissolve".into())).unwrap_err();
        assert!(attr_def(&PrimType::PHOTO_MASK, "fill:kind").is_none());
    }

    /// What draws them knows them by the names they have in comps.
    #[test]
    fn blend_modes_have_the_names_they_have_elsewhere() {
        let mut others = PHOTO_BLEND.iter().filter(|m| **m != "pass_through");
        assert!(others.all(|m| BLEND_MODES.contains(m)));
    }
}
