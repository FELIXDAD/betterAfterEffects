//! Drawings (Illustrator-style documents), their artboards and artwork:
//! `docs/spec/draw-model.md`.
//!
//! An object is one prim. What it is painted with is on it, too: an item of its appearance is
//! a prefix, `fill:` and `stroke:` for the ones nearly every object has, `fill_<id>:` and
//! `stroke_<id>:` for more ([`item`]). They have the attributes of [`LOOK`].

use super::{
    AttrDef, DefaultValue, PrimSchema, SHAPE_BLEND, boolean, choice, color, float, int, prim_ref,
    string, vec2,
};
use crate::prim::PrimType;
use crate::value::ValueType;

const fn floats(n: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::FloatList, DefaultValue::None, true)
}

const fn bytes(n: &'static str) -> AttrDef {
    AttrDef::new(n, ValueType::Bytes, DefaultValue::None, false)
}

const BLACK: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

/// What every piece of artwork has: objects, groups, layers.
const ART: &[AttrDef] = &[
    string("name").doc("Only if somebody gave it one."),
    vec2("transform:position", [0.0, 0.0])
        .doc("Points. Where its own origin is in what it is in: of a path its middle."),
    vec2("transform:anchor_point", [0.0, 0.0])
        .doc("The point of it that is at the position; a group's middle when it was grouped."),
    vec2("transform:scale", [100.0, 100.0])
        .doc("Percent. Moves the outline only: strokes are drawn after it and stay as wide."),
    float("transform:rotation", 0.0).doc("Degrees, clockwise."),
    float("transform:skew", 0.0),
    float("transform:opacity", 100.0).within(0.0, 100.0),
    choice("blend_mode", "normal", SHAPE_BLEND),
    boolean("isolated", false).doc("What is in it blends only with what is in it."),
    choice("knockout", "off", &["off", "on", "neutral"]),
    boolean("visible", true),
    boolean("locked", false),
    boolean("clips", false).doc("Its outline is the clipping path of the group or layer it is in."),
    prim_ref("style").doc("The graphic style it was given; it has all of it itself."),
    string("ai:of").doc(
        "The object of an .ai file it is: `<fingerprint of the file's data>:<number>`. What is \
         as it was there is written back as it is there.",
    ),
    string("ai:source").doc(
        "What a picture or a symbol showed when it was opened: while `source` is still that, it \
         is written back as it is in the file.",
    ),
    bytes("ai:raw").doc("An object of an .ai file that BAE does not know, as it is there."),
];

/// The items of an appearance and their order. (Not animated: which there are.)
const LOOK: &[AttrDef] = &[
    string("look").doc(
        "The items from the top down, with spaces: `stroke fill`. On groups and layers `contents` \
         is where what is in them goes. One that is not in it is on top. Default `stroke fill`, on \
         groups and layers `contents`.",
    ),
    choice("fill:kind", "none", PAINT),
    color("fill:color", BLACK),
    floats("fill:ink").doc("Cyan, magenta, yellow, black, 0–1. The color goes by it if it is there."),
    prim_ref("fill:swatch").doc("With kind `swatch`: its color is this one's, also later."),
    float("fill:tint", 100.0).within(0.0, 100.0).doc("Percent of the swatch's color."),
    choice("fill:gradient_type", "linear", GRADIENT)
        .doc("Gradients: as on GradientFill, in the object's own coordinates, so they go with it."),
    vec2("fill:start_point", [0.0, 0.0]),
    vec2("fill:end_point", [100.0, 0.0]),
    float("fill:highlight_length", 0.0).within(-100.0, 100.0),
    float("fill:highlight_angle", 0.0),
    vec2("fill:gradient_scale", [100.0, 100.0]),
    float("fill:gradient_rotation", 0.0),
    floats("fill:colors").doc("As GradientFill's `colors` (bae_model::gradient)."),
    int("fill:color_stops", 2),
    int("fill:opacity_stops", 0),
    floats("fill:color_inks").doc("Four a color stop, as `fill:ink`."),
    prim_ref("fill:pattern"),
    floats("fill:pattern_at").doc(
        "2 × 3 matrix [a, b, c, d, x, y] from the pattern's tile to the object's own coordinates. \
         Where a pattern is not to go with its object, what moves the object takes it back here.",
    ),
    choice("fill:fill_rule", "non_zero", &["non_zero", "even_odd"]),
    float("fill:opacity", 100.0).within(0.0, 100.0),
    choice("fill:blend_mode", "normal", SHAPE_BLEND),
    boolean("fill:visible", true),
    boolean("fill:overprint", false),
    choice("stroke:kind", "none", PAINT),
    color("stroke:color", BLACK),
    floats("stroke:ink"),
    prim_ref("stroke:swatch"),
    float("stroke:tint", 100.0).within(0.0, 100.0),
    choice("stroke:gradient_type", "linear", GRADIENT),
    vec2("stroke:start_point", [0.0, 0.0]),
    vec2("stroke:end_point", [100.0, 0.0]),
    float("stroke:highlight_length", 0.0).within(-100.0, 100.0),
    float("stroke:highlight_angle", 0.0),
    vec2("stroke:gradient_scale", [100.0, 100.0]),
    float("stroke:gradient_rotation", 0.0),
    floats("stroke:colors"),
    int("stroke:color_stops", 2),
    int("stroke:opacity_stops", 0),
    floats("stroke:color_inks"),
    choice("stroke:gradient_along", "within", &["within", "along", "across"]),
    prim_ref("stroke:pattern"),
    floats("stroke:pattern_at"),
    float("stroke:opacity", 100.0).within(0.0, 100.0),
    choice("stroke:blend_mode", "normal", SHAPE_BLEND),
    boolean("stroke:visible", true),
    boolean("stroke:overprint", false),
    float("stroke:width", 1.0).at_least(0.0).doc("Points."),
    choice("stroke:line_cap", "butt", &["butt", "round", "projecting"]),
    choice("stroke:line_join", "miter", &["miter", "round", "bevel"]),
    float("stroke:miter_limit", 10.0).at_least(1.0),
    floats("stroke:dashes").doc("Dash, gap, dash, gap … in points; none: solid."),
    float("stroke:dash_offset", 0.0),
    boolean("stroke:dash_align", false).doc("Dashes are fitted to corners and ends."),
    choice("stroke:align", "center", &["center", "inside", "outside"]),
    floats("stroke:profile")
        .doc("Of a width that is not even: [place along it 0–1, left, right] a point, 1 = half the width."),
    string("stroke:arrow_start")
        .doc("The name of an arrowhead: of a symbol in the drawing's folder `arrows`."),
    string("stroke:arrow_end"),
    float("stroke:arrow_start_scale", 100.0).at_least(0.0),
    float("stroke:arrow_end_scale", 100.0).at_least(0.0),
    boolean("stroke:arrow_beyond", false).doc("The tips are beyond the ends of the path."),
    prim_ref("stroke:brush"),
];

const PAINT: &[&str] = &["none", "color", "swatch", "gradient", "pattern"];
const GRADIENT: &[&str] = &["linear", "radial", "freeform"];

/// The prefix whose attributes in [`LOOK`] those of the appearance item `item` are: `fill` of
/// `fill` and `fill_k3`.
pub fn item(item: &str) -> Option<&'static str> {
    let is = |base: &str| {
        let more = item.strip_prefix(base);
        more.is_some_and(|m| m.is_empty() || m.strip_prefix('_').is_some_and(|id| !id.is_empty()))
    };
    ["fill", "stroke"].into_iter().find(|base| is(base))
}

/// What prims of a type have beside the attributes in their own schema.
pub(super) fn shared(prim_type: &PrimType) -> [&'static [AttrDef]; 2] {
    const ALL: [&PrimType; 7] = [
        &PrimType::ART_LAYER,
        &PrimType::ART_GROUP,
        &PrimType::ART_PATH,
        &PrimType::ART_TEXT,
        &PrimType::ART_IMAGE,
        &PrimType::ART_INSTANCE,
        &PrimType::ART_MESH,
    ];
    if ALL.contains(&prim_type) {
        [ART, LOOK]
    } else if [PrimType::GRAPHIC_STYLE, PrimType::PHOTO_LAYER].contains(prim_type) {
        [&[], LOOK]
    } else {
        [&[], &[]]
    }
}

/// The definition of `attr` of a second fill or stroke: that of the first one's.
pub(super) fn more(prim_type: &PrimType, attr: &str) -> Option<&'static AttrDef> {
    let (name, what) = attr.split_once(':')?;
    let base = item(name).filter(|base| *base != name)?;
    let mut all = shared(prim_type)[1].iter();
    all.find(|a| a.name.split_once(':') == Some((base, what)))
}

const UNITS: &[&str] = &["pt", "pc", "in", "mm", "cm", "px", "q", "ft", "yd", "m"];

/// One after the other in [`super::SCHEMAS`].
pub(super) const DRAWING: PrimSchema = PrimSchema {
    prim_type: PrimType::DRAWING,
    doc: "Illustrator-style document: artboards, layers of artwork, swatches. A point is a pixel \
          of a comp. (Shown to users as a document.)",
    attrs: &[
        string("name"),
        int("label", 0),
        choice("color:mode", "rgb", &["rgb", "cmyk"]),
        string("color:profile").doc("Name of its ICC profile; empty: none."),
        prim_ref("color:profile_file").doc("The profile, an asset of the project."),
        float("raster:resolution", 300.0)
            .fixed()
            .at_least(1.0)
            .doc("Document Raster Effects Settings: pixels per inch."),
        float("bleed_left", 0.0).fixed().at_least(0.0),
        float("bleed_top", 0.0).fixed().at_least(0.0),
        float("bleed_right", 0.0).fixed().at_least(0.0),
        float("bleed_bottom", 0.0).fixed().at_least(0.0),
        choice("units", "pt", UNITS).doc("Of rulers and panels; every number here is in points."),
        string("ai:of").doc("The .ai file it was opened from: the fingerprint of its data."),
        bytes("ai:setup")
            .doc("Settings of the .ai file it was opened from that BAE does not know."),
    ],
};

pub(super) const ART_LAYER: PrimSchema = PrimSchema {
    prim_type: PrimType::ART_LAYER,
    doc: "Layer of a drawing, with artwork and layers in it, topmost first.",
    attrs: &[
        int("color", 0).doc("Of its selections: Illustrator's Layer Options, by number."),
        boolean("template", false),
        boolean("print", true),
        boolean("outline", false).doc("Shown as outlines (Preview off)."),
        float("dim", 100.0)
            .fixed()
            .within(0.0, 100.0)
            .doc("Dim Images To, percent; 100: not dimmed."),
    ],
};

pub(super) const ART_GROUP: PrimSchema = PrimSchema {
    prim_type: PrimType::ART_GROUP,
    doc: "Group of artwork, topmost first. With a `live:kind` what is seen is made of what is in it.",
    attrs: &[
        choice(
            "live:kind",
            "none",
            &[
                "none",
                "compound_shape",
                "blend",
                "envelope",
                "live_paint",
                "repeat",
                "trace",
                "graph",
                "unknown",
            ],
        )
        .doc("`unknown`: something of an .ai file, in it what that looks like (`ai:raw`)."),
        boolean("dissolved", false).doc(
            "It was ungrouped: what somebody else put into it at the same time is beside it, not in it.",
        ),
        choice(
            "blend:spacing",
            "none",
            &["none", "smooth", "steps", "distance"],
        )
        .doc(
            "Of a blend: how many steps are between what is in it. `none`: it is of an .ai file, and \
             in it is only what it looks like.",
        ),
        int("blend:steps", 8),
        float("blend:distance", 4.0).at_least(0.1).doc("Points."),
        choice("blend:orientation", "page", &["page", "path"])
            .doc("`path`: each step is turned as the line is that they lie on."),
        choice(
            "repeat:kind",
            "none",
            &["none", "radial", "grid", "mirror"],
        )
        .doc("Of a repeat. `none`: it is of an .ai file, and in it is only what it looks like."),
        vec2("repeat:at", [0.0, 0.0]).doc(
            "The middle it goes around, the left top corner of the grid, a point of the mirror; in \
             the coordinates of what is in it.",
        ),
        int("repeat:instances", 8).doc("Around a middle, with the artwork itself."),
        boolean("repeat:reverse", false).doc("The first of them is on top."),
        vec2("repeat:size", [0.0, 0.0]).doc("Of a grid: as many are there as there is room for."),
        vec2("repeat:spacing", [10.0, 10.0]),
        choice(
            "repeat:grid",
            "grid",
            &["grid", "brick_row", "brick_column"],
        ),
        choice("repeat:flip_row", "none", FLIPS),
        choice("repeat:flip_column", "none", FLIPS),
        float("repeat:axis", 90.0).doc("Degrees, of the mirror; 90: it stands."),
        AttrDef::new("live_paint:gap", ValueType::Float, DefaultValue::None, false).doc(
            "Of a live paint group: lines that end no farther than this from another one, in points, \
             close an area, too. None: it is of an .ai file, and in it is only what it looks like. \
             What the areas are painted with is in its folder `faces`.",
        ),
        choice("envelope:kind", "none", &["none", "warp", "shape"]).doc(
            "Of an envelope: how what is in it is bent, as a warp or into the outline of one of \
             them. `none`: it is of an .ai file, and in it is only what it looks like.",
        ),
        choice("envelope:style", "arc", WARPS),
        float("envelope:bend", 50.0).within(-100.0, 100.0).doc("Percent, as the two below."),
        float("envelope:horizontal", 0.0).within(-100.0, 100.0),
        float("envelope:vertical", 0.0).within(-100.0, 100.0),
        choice("envelope:axis", "horizontal", &["horizontal", "vertical"]),
        choice(
            "brush:tile",
            "none",
            &["none", "side", "right_corner", "left_corner", "end", "start"],
        )
        .doc("In a pattern brush: where along a path it is. It goes to the right in there."),
        AttrDef::new("brush:size", ValueType::Vec2, DefaultValue::None, false)
            .doc("Of a tile of a pattern brush: its box, whose left top corner is at the origin."),
    ],
};

const WARPS: &[&str] = &[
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
];

const FLIPS: &[&str] = &["none", "horizontal", "vertical"];

pub(super) const ART_PATH: PrimSchema = PrimSchema {
    prim_type: PrimType::ART_PATH,
    doc: "A path or compound path. Its outline is `path`, about its own middle, or a live shape.",
    attrs: &[
        AttrDef::new("path", ValueType::Outline, DefaultValue::None, true),
        AttrDef::new("face:at", ValueType::Vec2, DefaultValue::None, false)
            .doc("In the folder `faces` of a live paint group: a point of the area it paints."),
        choice(
            "shape:kind",
            "none",
            &["none", "rectangle", "ellipse", "polygon", "star", "line"],
        )
        .doc("A live shape: its outline is made of these numbers. `none`: `path` is it."),
        vec2("shape:size", [100.0, 100.0]),
        float("shape:corner_1", 0.0)
            .at_least(0.0)
            .doc("Radius, top left; then clockwise."),
        float("shape:corner_2", 0.0).at_least(0.0),
        float("shape:corner_3", 0.0).at_least(0.0),
        float("shape:corner_4", 0.0).at_least(0.0),
        choice("shape:corner_kind_1", "round", CORNERS),
        choice("shape:corner_kind_2", "round", CORNERS),
        choice("shape:corner_kind_3", "round", CORNERS),
        choice("shape:corner_kind_4", "round", CORNERS),
        int("shape:sides", 6).doc("Of a polygon, or points of a star."),
        float("shape:inner", 50.0).doc("Inner radius of a star, percent."),
        float("shape:pie_start", 0.0).doc("Degrees, of an ellipse that is a pie."),
        float("shape:pie_end", 0.0),
        boolean("guide", false),
        boolean("spine", false).doc("The objects of the blend it is in lie on it."),
        boolean("envelope", false).doc("What else is in the envelope it is in is bent into it."),
        choice(
            "combine",
            "add",
            &["add", "subtract", "intersect", "exclude"],
        )
        .doc("In a path, vector mask or shape layer of a photo: what it does to those before it."),
    ],
};

const CORNERS: &[&str] = &["round", "inverted_round", "chamfer"];

pub(super) const ART_TEXT: PrimSchema = PrimSchema {
    prim_type: PrimType::ART_TEXT,
    doc: "Text. The box or the path it is in or runs along is the ArtPath in it.",
    attrs: &[
        AttrDef::new(
            "text:source",
            ValueType::TextDocument,
            DefaultValue::None,
            true,
        )
        .doc("As a text layer's."),
        choice("text:kind", "point", &["point", "area", "path"]),
        float("text:path_from", 0.0).doc("Along its path: how far from where that begins it does."),
        float("text:path_to", 0.0)
            .doc("How far beyond the end of its path it ends; before it: less than 0."),
        boolean("text:path_flipped", false)
            .doc("It runs along its path the other way round, on the other side."),
        prim_ref("text:next").doc("The text it goes on in."),
    ],
};

pub(super) const ART_IMAGE: PrimSchema = PrimSchema {
    prim_type: PrimType::ART_IMAGE,
    doc: "Placed picture, a pixel a point before it is scaled.",
    attrs: &[prim_ref("source").doc("An asset of the project.")],
};

pub(super) const ART_INSTANCE: PrimSchema = PrimSchema {
    prim_type: PrimType::ART_INSTANCE,
    doc: "Instance of a symbol.",
    attrs: &[prim_ref("source").doc("The Symbol.")],
};

pub(super) const ART_MESH: PrimSchema = PrimSchema {
    prim_type: PrimType::ART_MESH,
    doc: "Gradient mesh.",
    attrs: &[bytes("mesh")],
};

pub(super) const ART_MASK: PrimSchema = PrimSchema {
    prim_type: PrimType::ART_MASK,
    doc: "Opacity mask of the artwork it is in: artwork, as light as that shows.",
    attrs: &[
        boolean("enabled", true),
        boolean("clip", true).doc("Nothing shows where the mask has nothing."),
        boolean("inverted", false),
        boolean("linked", true).doc("It goes with what it masks."),
    ],
};

pub(super) const SYMBOL: PrimSchema = PrimSchema {
    prim_type: PrimType::SYMBOL,
    doc: "Symbol of a drawing: artwork, topmost first, about its registration point.",
    attrs: &[string("name"), boolean("dynamic", false)],
};

pub(super) const SWATCH: PrimSchema = PrimSchema {
    prim_type: PrimType::SWATCH,
    doc: "Swatch of a drawing: a color, a gradient or a pattern of its Swatches panel.",
    attrs: &[
        string("name"),
        choice(
            "swatch_kind",
            "process",
            &["process", "spot", "gradient", "pattern"],
        ),
        boolean("global", false).doc(
            "What uses it has kind `swatch` and changes with it; of a spot color always so. What \
             uses another one has its color, gradient or pattern itself.",
        ),
        color("color", BLACK),
        floats("ink").doc("Cyan, magenta, yellow, black, 0–1."),
        choice("gradient_type", "linear", GRADIENT).doc("Of a gradient: as `fill:colors` …"),
        floats("colors"),
        int("color_stops", 2),
        int("opacity_stops", 0),
        floats("color_inks"),
        prim_ref("pattern"),
        prim_ref("swatch").doc("It is a tint of this global or spot color, and changes with it."),
        float("tint", 100.0).within(0.0, 100.0),
    ],
};

pub(super) const SWATCH_GROUP: PrimSchema = PrimSchema {
    prim_type: PrimType::SWATCH_GROUP,
    doc: "Color group of the Swatches panel: its swatches are in it.",
    attrs: &[string("name")],
};

/// Kept, and not more than that yet (`docs/spec/draw-model.md` §10).
pub(super) const PATTERN: PrimSchema = PrimSchema {
    prim_type: PrimType::PATTERN,
    doc: "Pattern swatch of a drawing: the artwork of its tile, topmost first.",
    attrs: &[
        string("name"),
        vec2("tile_size", [100.0, 100.0]).fixed(),
        choice(
            "tile_type",
            "grid",
            &["grid", "brick_row", "brick_column", "hex_column", "hex_row"],
        )
        .doc("How the pieces lie side by side."),
        float("brick_offset", 0.5)
            .within(0.0, 1.0)
            .doc("Of bricks: how much of a piece each row or column begins later."),
    ],
};

/// What a brush goes by that is not always the same.
const BY: &[&str] = &[
    "fixed", "random", "pressure", "wheel", "tilt", "bearing", "rotation",
];

pub(super) const BRUSH: PrimSchema = PrimSchema {
    prim_type: PrimType::BRUSH,
    doc: "Brush of a drawing: what a stroke with `stroke:brush` is drawn with. Of an art brush the \
          artwork, topmost first, its box at the origin; it goes along the path to the right.",
    attrs: &[
        string("name"),
        choice(
            "brush_kind",
            "calligraphic",
            &["calligraphic", "scatter", "art", "bristle", "pattern"],
        ),
        // Calligraphic: an ellipse, at a stroke width of 1.
        float("diameter", 5.0).at_least(0.0).doc("Points."),
        float("roundness", 100.0)
            .within(0.0, 100.0)
            .doc("How high it is, in percent of how wide."),
        float("angle", 0.0).doc("Degrees, against the clock."),
        // How much more or less than that it can be. (Kept: it is drawn without.)
        float("diameter_vary", 0.0).at_least(0.0),
        float("roundness_vary", 0.0).at_least(0.0),
        float("angle_vary", 0.0).at_least(0.0),
        choice("diameter_by", "fixed", BY),
        choice("roundness_by", "fixed", BY),
        choice("angle_by", "fixed", BY),
        // Art: its artwork.
        vec2("size", [100.0, 10.0])
            .fixed()
            .doc("Of its box, points at a stroke width of 1."),
        float("scale", 100.0)
            .at_least(0.0)
            .doc("How thick it is, in percent."),
        boolean("proportional", false)
            .doc("It is thicker the longer the path is, so that it keeps its proportions."),
        boolean("flip_along", false).doc("It begins where the path ends."),
        boolean("flip_across", false),
        choice(
            "tint",
            "none",
            &["none", "tints", "tints_shades", "hue_shift"],
        )
        .doc("What the color of the stroke does with those of the artwork."),
        color("key_color", BLACK).doc("The one that becomes the stroke's with `hue_shift`."),
        string("ai:brush").doc("How the .ai file calls it that the drawing was opened from."),
        string("ai:brush_says")
            .doc("Its settings as that file has them, of kinds BAI cannot make."),
    ],
};

pub(super) const GRAPHIC_STYLE: PrimSchema = PrimSchema {
    prim_type: PrimType::GRAPHIC_STYLE,
    doc: "Graphic style of a drawing: an appearance, as on artwork, with its effects. Its gradients \
          lie in a square of 100 about its middle.",
    attrs: &[
        string("name"),
        float("transform:opacity", 100.0).within(0.0, 100.0),
        choice("blend_mode", "normal", SHAPE_BLEND),
        boolean("isolated", false),
        choice("knockout", "off", &["off", "on", "neutral"]),
        string("ai:style").doc("How the .ai file calls it that the drawing was opened from."),
    ],
};

pub(super) const TEXT_STYLE: PrimSchema = PrimSchema {
    prim_type: PrimType::TEXT_STYLE,
    doc: "Character or paragraph style of a drawing.",
    attrs: &[
        string("name"),
        choice("style_kind", "character", &["character", "paragraph"]),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::PrimPath;
    use crate::schema::{attr_def, attr_defs, check_value};
    use crate::value::Value;

    #[test]
    fn a_second_fill_has_what_the_first_has() {
        assert_eq!(item("fill"), Some("fill"));
        assert_eq!(item("stroke_k3"), Some("stroke"));
        assert_eq!(
            (item("filler"), item("fill_"), item("contents")),
            (None, None, None)
        );
        let path = PrimPath::new("/drawings/logo/layers/a/b").unwrap();
        let check = |attr: &str, v: Value| check_value(&path, Some(&PrimType::ART_PATH), attr, &v);
        for name in ["stroke", "stroke_k3"] {
            check(&format!("{name}:width"), Value::Float(2.0)).unwrap();
            check(&format!("{name}:width"), Value::Bool(true)).unwrap_err();
            check(&format!("{name}:align"), Value::Enum("inside".into())).unwrap();
            check(&format!("{name}:align"), Value::Enum("left".into())).unwrap_err();
        }
        let of = |ty| attr_def(&ty, "fill_k3:color").map(|a| a.name);
        assert_eq!(of(PrimType::ART_GROUP), Some("fill:color"));
        assert_eq!(of(PrimType::GRAPHIC_STYLE), Some("fill:color"));
        assert_eq!(of(PrimType::SYMBOL), None);
    }

    /// Nothing is in the way of drawings that move later: what is a number can have keyframes.
    #[test]
    fn numbers_of_artwork_can_be_animated() {
        let fixed = |a: &&&AttrDef| !a.animatable;
        let number = |a: &&&AttrDef| {
            matches!(
                a.value_type,
                ValueType::Float | ValueType::Vec2 | ValueType::Color
            )
        };
        let all = attr_defs(&PrimType::ART_PATH);
        let not: Vec<_> = all
            .iter()
            .filter(number)
            .filter(fixed)
            .map(|a| a.name)
            .collect();
        assert_eq!(not, [""; 0]);
    }
}
