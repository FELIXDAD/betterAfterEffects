//! Text turned into vectors and Per-character 3D (AE-TXT-077/078/061):
//!
//! * `text.create_shapes` — Layer ▸ Create ▸ Create Shapes from Text;
//! * `text.create_masks` — Layer ▸ Create ▸ Create Masks from Text;
//! * `text.per_character_3d` — Animation ▸ Animate Text ▸ Enable Per-character 3D.
//!
//! The outlines are the glyphs as they are drawn at the given time: the Source
//! Text value then, the font, size, tracking and paragraph layout, the animators'
//! state and Path Options (bae-text lays the layer out like the renderer does).
//! What AE 26.2 makes, checked in AE: a new layer named "<name> Outlines"
//! (zh_CN "“<name>”轮廓") directly above the text layer, whose Video switch is
//! turned off.
//!
//! * Shapes: a shape layer with the text layer's in/out/start, parent, 3D switch,
//!   Transform (keyframes and expressions), masks and effects, its label the
//!   default shape-layer label. One group per drawn character, named after it,
//!   in text order; each holds one Path per contour (named after the character
//!   too), Merge Paths 1 when there is more than one, then Fill 1 and Stroke 1
//!   in the character's paint order (the stroke above when it is drawn over the
//!   fill). Paths are in the text layer's space; group transforms stay at zero.
//! * Masks: a white comp-size solid (new solid label) with the text layer's in,
//!   out and start, and nothing else of it; one mask per contour named after
//!   its character, mode Difference (so counters cut holes), placed where the
//!   glyphs are in the comp at that time (parents included).

use std::collections::BTreeMap;

use bae_model::{
    AttrSpec, Command, CommandError, LayerKind, Op, PrimPath, PrimSpec, PrimTree, PrimType,
    Specifier, Stage, Time, Transaction, Value,
};
use bae_text::{CharOutline, FontSystem};
use bae_vector::kurbo::{Affine, BezPath};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::layer::{CreateLayer, CreateLayerParams, NewLayerDefaults};
use crate::query;
use crate::util::{child, composed_tree, ensure_unlocked, fail, retarget_refs, set, write_attr};

/// Attribute: the text layer's Per-character 3D (AE `TextLayer.threeDPerChar`).
pub const PER_CHAR_3D: &str = "text:per_char_3d";

#[derive(Deserialize, JsonSchema)]
pub struct OutlinesParams {
    /// Text layers to convert, each on its own; other layers are skipped.
    pub layers: Vec<PrimPath>,
    /// Comp time of the text to convert (Source Text, animators and path at
    /// that time; AE: the current time). Default 0.
    #[serde(default)]
    pub time: Option<Time>,
    /// Only these characters: `[start, end)` in characters (Unicode scalar
    /// values) of the text (AE: the characters selected with the Type tool).
    /// Default all.
    #[serde(default)]
    pub chars: Option<[usize; 2]>,
    /// Label of the new layers (the UI passes Preferences > Labels; default
    /// AE's for the kind).
    #[serde(default)]
    pub label: Option<i64>,
}

/// The layers made, one per converted text layer.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct OutlinesOutput {
    pub layers: Vec<PrimPath>,
}

/// What one text layer looks like at the time of the conversion.
struct Drawn {
    layer: PrimPath,
    /// The characters' ink, text order.
    chars: Vec<CharOutline>,
    /// The characters' text, per entry of `chars`.
    texts: Vec<String>,
    /// Layer space → comp space.
    world: Affine,
}

/// Lays out every text layer of `p` as it is drawn at `p.time`.
fn drawn_layers(stage: &Stage, p: &OutlinesParams) -> Result<Vec<Drawn>, CommandError> {
    let time = p.time.unwrap_or(Time::ZERO);
    let fonts = bae_text::system_fonts();
    let mut fonts = fonts.lock();
    let fonts = fonts.get_or_insert_with(FontSystem::new);
    let mut evaluated: Vec<(PrimPath, bae_anim::EvaluatedComp)> = Vec::new();
    let mut out = Vec::new();
    for layer in &p.layers {
        if query::layer_kind(stage, layer).as_deref() != Some("text") {
            continue;
        }
        ensure_unlocked(stage, [layer])?;
        let comp = query::owning_comp(stage, layer)
            .ok_or_else(|| fail(format!("{layer} is not in a composition")))?;
        if !evaluated.iter().any(|(c, _)| *c == comp) {
            let e = bae_anim::evaluate_comp(stage, &comp, time)
                .map_err(|e| fail(format!("{comp}: {e}")))?;
            evaluated.push((comp.clone(), e));
        }
        let (_, e) = evaluated.iter().find(|(c, _)| *c == comp).expect("pushed");
        let Some(ev) = e.layer(layer) else {
            continue;
        };
        let layout = bae_text::layout_layer(fonts, ev);
        let text: Vec<char> = ev
            .text
            .as_ref()
            .map_or_else(Vec::new, |d| d.text.chars().collect());
        let range = p.chars.map_or(0..usize::MAX, |[a, b]| a.min(b)..a.max(b));
        let chars: Vec<CharOutline> = bae_text::char_outlines(&layout)
            .into_iter()
            .filter(|c| range.contains(&c.source.start))
            .collect();
        let texts = chars
            .iter()
            .map(|c| {
                text.get(c.source.clone())
                    .map(|s| s.iter().collect::<String>())
                    .unwrap_or_default()
            })
            .collect();
        let m = ev.world_matrix;
        let world = Affine::new([
            m.x_axis.x, m.x_axis.y, m.y_axis.x, m.y_axis.y, m.w_axis.x, m.w_axis.y,
        ]);
        out.push(Drawn {
            layer: layer.clone(),
            chars,
            texts,
            world,
        });
    }
    if out.iter().all(|d| d.chars.is_empty()) {
        // AE 26: "Unable to create outlines from the selected characters."
        return Err(fail(
            "Unable to create outlines from the selected characters.",
        ));
    }
    Ok(out)
}

fn prim(name: &str, ty: PrimType, attrs: Vec<(&str, Value)>, children: Vec<PrimTree>) -> PrimTree {
    PrimTree {
        name: name.to_owned(),
        spec: PrimSpec {
            specifier: Specifier::Def,
            prim_type: Some(ty),
            attrs: attrs
                .into_iter()
                .map(|(k, v)| (k.to_owned(), AttrSpec::with_value(v)))
                .collect::<BTreeMap<_, _>>(),
            references: Vec::new(),
        },
        children,
    }
}

/// `name`, or `name_2`, `name_3` … when an earlier sibling has it.
fn unique(taken: &mut Vec<String>, name: &str) -> String {
    let base = query::sanitize_name(name);
    let name = (1..)
        .map(|i| {
            if i == 1 {
                base.clone()
            } else {
                format!("{base}_{i}")
            }
        })
        .find(|n| !taken.contains(n))
        .expect("unbounded");
    taken.push(name.clone());
    name
}

fn rgba(c: [f32; 4]) -> Value {
    Value::Color(c.map(f64::from))
}

/// The shape group of one character.
fn char_group(c: &CharOutline, text: &str, prim_name: String) -> PrimTree {
    let local = crate::names::localized;
    let mut items = Vec::new();
    let mut names = Vec::new();
    let contours = bae_vector::path::from_bez_path(&c.path);
    for contour in &contours {
        items.push(prim(
            &unique(&mut names, text),
            PrimType::PATH,
            vec![
                ("name", Value::String(text.to_owned())),
                ("path", Value::Bezier(contour.clone())),
            ],
            Vec::new(),
        ));
    }
    if contours.len() > 1 {
        let name = format!("{} 1", local("Merge Paths"));
        items.push(prim(
            &unique(&mut names, &name),
            PrimType::SHAPE_OPERATOR,
            vec![
                ("name", Value::String(name)),
                ("operator", Value::Enum("merge".into())),
            ],
            Vec::new(),
        ));
    }
    let fill = c.paint.fill.map(|color| {
        let name = format!("{} 1", local("Fill"));
        prim(
            &unique(&mut names, &name),
            PrimType::FILL,
            vec![("name", Value::String(name)), ("color", rgba(color))],
            Vec::new(),
        )
    });
    let stroke = c.paint.stroke.map(|s| {
        let name = format!("{} 1", local("Stroke"));
        let join = match s.join {
            bae_vector::paint::LineJoin::Miter => "miter",
            bae_vector::paint::LineJoin::Round => "round",
            bae_vector::paint::LineJoin::Bevel => "bevel",
        };
        prim(
            &unique(&mut names, &name),
            PrimType::STROKE,
            vec![
                ("name", Value::String(name)),
                ("color", rgba(s.color)),
                ("width", Value::Float(s.width)),
                ("line_join", Value::Enum(join.into())),
                // AE gives the shape 4, though it draws the text with 2.5.
                ("miter_limit", Value::Float(4.0)),
            ],
            Vec::new(),
        )
    });
    // Items listed first are drawn on top.
    if c.paint.stroke_over_fill {
        items.extend(stroke.into_iter().chain(fill));
    } else {
        items.extend(fill.into_iter().chain(stroke));
    }
    prim(
        &prim_name,
        PrimType::SHAPE_GROUP,
        vec![("name", Value::String(text.to_owned()))],
        vec![prim(query::CONTENTS, PrimType::FOLDER, Vec::new(), items)],
    )
}

/// Adds the subtree `tree` at `path` (its parent exists) in one op.
fn restore(tx: &mut Transaction<'_>, path: &PrimPath, tree: PrimTree) -> Result<(), CommandError> {
    if let Some(parent) = path.parent() {
        tx.ensure_spec(&parent)?;
    }
    tx.apply(Op::RestorePrim {
        path: path.clone(),
        tree,
        index: None,
    })?;
    Ok(())
}

/// Copies the opinions on `attrs` of `from` to `to` (keyframes and expressions
/// included); attributes `from` has no opinion on are cleared on `to`.
fn copy_attrs(
    tx: &mut Transaction<'_>,
    from: &PrimPath,
    to: &PrimPath,
    keep: impl Fn(&str) -> bool,
) -> Result<(), CommandError> {
    let names = |path: &PrimPath| -> Vec<String> {
        tx.stage().prim(path).map_or_else(Vec::new, |v| {
            v.attr_names()
                .into_iter()
                .filter(|n| keep(n))
                .map(str::to_owned)
                .collect()
        })
    };
    let mut attrs = names(from);
    for n in names(to) {
        if !attrs.contains(&n) {
            attrs.push(n);
        }
    }
    for attr in attrs {
        let spec = query::attr_spec(tx.stage(), from, &attr)
            .cloned()
            .unwrap_or_default();
        write_attr(tx, to, &attr, spec)?;
    }
    Ok(())
}

/// Copies the child folder `name` (masks, effects, layer styles) of `from` to `to`.
fn copy_folder(
    tx: &mut Transaction<'_>,
    from: &PrimPath,
    to: &PrimPath,
    name: &str,
) -> Result<(), CommandError> {
    let source = child(from, name)?;
    if !tx.stage().has_prim(&source) {
        return Ok(());
    }
    let mut tree = composed_tree(tx.stage(), &source);
    retarget_refs(&mut tree, from, to);
    let target = child(to, name)?;
    if tx.stage().has_prim(&target) {
        crate::layer::delete_prims(tx, std::slice::from_ref(&target), Time::ZERO)?;
    }
    restore(tx, &target, tree)
}

/// A new layer of `kind` named "<name> Outlines" directly above `source`,
/// with its in, out and start time.
fn new_layer(
    tx: &mut Transaction<'_>,
    source: &PrimPath,
    kind: LayerKind,
    label: Option<i64>,
) -> Result<PrimPath, CommandError> {
    let comp = query::owning_comp(tx.stage(), source)
        .ok_or_else(|| fail(format!("{source} is not in a composition")))?;
    let index = query::comp_layers(tx.stage(), &comp)
        .iter()
        .position(|l| l == source)
        .unwrap_or(0);
    let name = query::display_name_of(tx.stage(), source);
    let out = CreateLayer.run(
        tx,
        CreateLayerParams {
            comp,
            kind,
            name: Some(crate::names::outlines_name(&name)),
            source: None,
            index: Some(index),
            color: (kind == LayerKind::Solid).then_some([1.0; 4]),
            size: None,
            solids_folder_name: None,
            solids_folder_label: None,
            pixel_aspect: None,
            text: None,
            font_size: None,
            shape: None,
            position: None,
            defaults: NewLayerDefaults {
                label,
                ..NewLayerDefaults::default()
            },
            camera: None,
            light: None,
            position_3d: None,
            point_of_interest: None,
        },
    )?;
    let layer = out.path;
    copy_attrs(tx, source, &layer, |a| {
        matches!(a, "start_time" | "in_point" | "out_point" | "stretch")
    })?;
    Ok(layer)
}

/// The shape layer Create Shapes from Text / Vector Layer makes from
/// `source`: above it, with its timing, parent, 3D switch, transform
/// (keyframes and expressions), masks and effects; contents empty.
pub(crate) fn outlines_shape_layer(
    tx: &mut Transaction<'_>,
    source: &PrimPath,
    label: Option<i64>,
) -> Result<PrimPath, CommandError> {
    let layer = new_layer(tx, source, LayerKind::Shape, label)?;
    copy_attrs(tx, source, &layer, |a| {
        a.starts_with("transform:") || matches!(a, "parent" | "three_d")
    })?;
    for folder in [
        "masks",
        crate::effect::EFFECTS_FOLDER,
        bae_model::layer_styles::PRIM,
    ] {
        copy_folder(tx, source, &layer, folder)?;
    }
    Ok(layer)
}

/// Turns the text layer's Video switch off (AE does, the outlines replace it).
pub(crate) fn hide(tx: &mut Transaction<'_>, layer: &PrimPath) -> Result<(), CommandError> {
    set(tx, layer, "enabled", Value::Bool(false))
}

// ---------------------------------------------------------------------------

pub struct CreateShapesFromText;

impl Command for CreateShapesFromText {
    type Params = OutlinesParams;
    type Output = OutlinesOutput;
    const ID: &'static str = "text.create_shapes";
    const TITLE: &'static str = "Create Outlines";
    const DESCRIPTION: &'static str = "Layer > Create > Create Shapes from Text: a shape layer \"<name> Outlines\" above each text layer with one group per character (its contours as paths, Merge Paths, the character's fill and stroke) exactly as the text is drawn at `time` (font, layout, animators, path), the text layer's timing, parent, 3D switch, transform, masks and effects; the text layer's Video switch is turned off.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<OutlinesOutput, CommandError> {
        let drawn = drawn_layers(tx.stage(), &p)?;
        let mut layers = Vec::new();
        for d in drawn.iter().filter(|d| !d.chars.is_empty()) {
            let layer = outlines_shape_layer(tx, &d.layer, p.label)?;
            let mut names = Vec::new();
            let groups = d
                .chars
                .iter()
                .zip(&d.texts)
                .map(|(c, text)| {
                    let name = unique(&mut names, text);
                    char_group(c, text, name)
                })
                .collect();
            let contents = child(&layer, query::CONTENTS)?;
            restore(
                tx,
                &contents,
                prim(query::CONTENTS, PrimType::FOLDER, Vec::new(), groups),
            )?;
            hide(tx, &d.layer)?;
            layers.push(layer);
        }
        Ok(OutlinesOutput { layers })
    }
}

// ---------------------------------------------------------------------------

pub struct CreateMasksFromText;

impl Command for CreateMasksFromText {
    type Params = OutlinesParams;
    type Output = OutlinesOutput;
    const ID: &'static str = "text.create_masks";
    const TITLE: &'static str = "Create Outlines";
    const DESCRIPTION: &'static str = "Layer > Create > Create Masks from Text: a white comp-size solid \"<name> Outlines\" above each text layer with one Difference mask per glyph contour (named after its character), where the text is drawn in the comp at `time`; the solid keeps the text layer's in and out points and the text layer's Video switch is turned off.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<OutlinesOutput, CommandError> {
        let drawn = drawn_layers(tx.stage(), &p)?;
        let mut layers = Vec::new();
        for d in drawn.iter().filter(|d| !d.chars.is_empty()) {
            let layer = new_layer(tx, &d.layer, LayerKind::Solid, p.label)?;
            let mut names = Vec::new();
            let mut masks = Vec::new();
            for (c, text) in d.chars.iter().zip(&d.texts) {
                let path: BezPath = d.world * c.path.clone();
                for contour in bae_vector::path::from_bez_path(&path) {
                    let color = crate::shape::mask_color(masks.len(), true);
                    masks.push(prim(
                        &unique(&mut names, text),
                        PrimType::MASK,
                        vec![
                            ("name", Value::String(text.clone())),
                            ("path", Value::Bezier(contour)),
                            ("mode", Value::Enum("difference".into())),
                            ("color", Value::Color(color)),
                        ],
                        Vec::new(),
                    ));
                }
            }
            restore(
                tx,
                &child(&layer, "masks")?,
                prim("masks", PrimType::FOLDER, Vec::new(), masks),
            )?;
            hide(tx, &d.layer)?;
            layers.push(layer);
        }
        Ok(OutlinesOutput { layers })
    }
}

// ---------------------------------------------------------------------------

pub struct PerCharacter3d;

#[derive(Deserialize, JsonSchema)]
pub struct PerCharacter3dParams {
    /// Text layers; other layers are skipped.
    pub layers: Vec<PrimPath>,
    /// On or off; default: on unless every layer has it already (the menu item
    /// toggles).
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// Whether a text layer has Per-character 3D on.
pub fn per_character_3d(stage: &Stage, layer: &PrimPath) -> bool {
    stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, PER_CHAR_3D))
        .is_some_and(|v| v == Value::Bool(true))
}

/// Animator attributes whose z AE drops when Per-character 3D goes off.
const ANIMATOR_3D: &[(&str, f64)] = &[
    ("animator:position", 0.0),
    ("animator:anchor_point", 0.0),
    ("animator:scale", 100.0),
];

impl Command for PerCharacter3d {
    type Params = PerCharacter3dParams;
    type Output = OutlinesOutput;
    const ID: &'static str = "text.per_character_3d";
    const TITLE: &'static str = "Toggle Per-character 3D";
    const DESCRIPTION: &'static str = "Animation > Animate Text > Enable Per-character 3D: on turns the layer's 3D switch on and lets each character move and rotate in 3D (animator Position, Anchor Point and Scale get a z); off keeps the layer 3D and drops the animators' z values for good, like AE.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<OutlinesOutput, CommandError> {
        let texts: Vec<PrimPath> = p
            .layers
            .iter()
            .filter(|l| query::layer_kind(tx.stage(), l).as_deref() == Some("text"))
            .cloned()
            .collect();
        ensure_unlocked(tx.stage(), &texts)?;
        let on = p
            .enabled
            .unwrap_or_else(|| !texts.iter().all(|l| per_character_3d(tx.stage(), l)));
        for layer in &texts {
            if on {
                set(tx, layer, "three_d", Value::Bool(true))?;
                set(tx, layer, PER_CHAR_3D, Value::Bool(true))?;
                continue;
            }
            if !per_character_3d(tx.stage(), layer) {
                continue;
            }
            write_attr(tx, layer, PER_CHAR_3D, AttrSpec::default())?;
            for animator in crate::text_animators::animators_of(tx.stage(), layer) {
                // X and Y Rotation go too (AE).
                for attr in ["animator:rotation_x", "animator:rotation_y"] {
                    if query::attr_spec(tx.stage(), &animator, attr).is_some() {
                        write_attr(tx, &animator, attr, AttrSpec::default())?;
                    }
                }
                for &(attr, z) in ANIMATOR_3D {
                    let Some(mut spec) = query::attr_spec(tx.stage(), &animator, attr).cloned()
                    else {
                        continue;
                    };
                    let flat = |v: &mut Value| {
                        if let Value::Vec3(xyz) = v {
                            xyz[2] = z;
                        }
                    };
                    if let Some(v) = &mut spec.value {
                        flat(v);
                    }
                    for k in spec.keyframes.values_mut() {
                        flat(&mut k.value);
                    }
                    write_attr(tx, &animator, attr, spec)?;
                }
            }
        }
        Ok(OutlinesOutput { layers: texts })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::CommandRegistry;
    use serde_json::json;

    struct Fx {
        stage: Stage,
        reg: CommandRegistry,
        author: bae_model::AuthorId,
    }

    impl Fx {
        fn run(&mut self, id: &str, params: serde_json::Value) -> serde_json::Value {
            self.reg
                .execute(&mut self.stage, &self.author, id, params)
                .unwrap_or_else(|e| panic!("{id}: {e}"))
                .output
        }

        fn path(&mut self, id: &str, params: serde_json::Value, key: &str) -> PrimPath {
            let out = self.run(id, params);
            let v = if key == "layers" {
                &out[key][0]
            } else {
                &out[key]
            };
            PrimPath::new(v.as_str().unwrap()).unwrap()
        }
    }

    fn stage_with_text(text: &str) -> (Fx, PrimPath, PrimPath) {
        let mut reg = CommandRegistry::with_builtins();
        crate::register_commands(&mut reg);
        let mut fx = Fx {
            stage: Stage::new(),
            reg,
            author: bae_model::AuthorId::new("user:test").unwrap(),
        };
        let comp = fx.path(
            "comp.create",
            json!({"width": 1920, "height": 1080, "fps": 30}),
            "path",
        );
        let text = fx.path(
            "text.create",
            json!({"comp": comp, "text": text, "position": [400.0, 500.0], "font": "ArialMT", "font_size": 100.0}),
            "path",
        );
        (fx, comp, text)
    }

    fn has_font() -> bool {
        let mut fonts = FontSystem::new();
        let doc = bae_model::TextDocument::new("o", "ArialMT", 10.0);
        !bae_text::layout_text(&mut fonts, &doc).runs.is_empty()
    }

    /// "Ab io" → "Ab io Outlines" above the text: groups A, b, i, o (no
    /// space); "i" has two paths and Merge Paths; the text layer is hidden and
    /// the shape layer sits where the text was.
    #[test]
    fn create_shapes_from_text_makes_a_group_per_character() {
        if !has_font() {
            return;
        }
        let (mut fx, comp, text) = stage_with_text("Ab io");
        let shape = fx.path("text.create_shapes", json!({"layers": [text]}), "layers");
        let stage = &fx.stage;
        let layers = query::comp_layers(stage, &comp);
        assert_eq!(layers, vec![shape.clone(), text.clone()]);
        assert_eq!(query::display_name_of(stage, &shape), "Ab io Outlines");
        assert_eq!(query::layer_kind(stage, &shape).as_deref(), Some("shape"));
        let enabled = stage
            .prim(&text)
            .and_then(|v| query::static_value(&v, "enabled"));
        assert_eq!(enabled, Some(Value::Bool(false)));
        let position = stage
            .prim(&shape)
            .and_then(|v| query::static_value(&v, "transform:position"));
        assert_eq!(position, Some(Value::Vec3([400.0, 500.0, 0.0])));
        let groups = stage.children(&shape.child("contents").unwrap());
        let names: Vec<String> = groups
            .iter()
            .map(|g| query::display_name_of(stage, g))
            .collect();
        assert_eq!(names, ["A", "b", "i", "o"]);
        let items: Vec<String> = stage
            .children(&groups[2].child("contents").unwrap())
            .iter()
            .map(|g| query::display_name_of(stage, g))
            .collect();
        assert_eq!(items, ["i", "i", "Merge Paths 1", "Fill 1"]);
        // The paths are the glyphs where the text draws them: "i" right of "A".
        let path_x = |g: &PrimPath| -> f64 {
            let first = stage.children(&g.child("contents").unwrap())[0].clone();
            match stage
                .prim(&first)
                .and_then(|v| query::static_value(&v, "path"))
            {
                Some(Value::Bezier(b)) => b.vertices.iter().map(|v| v[0]).fold(f64::MAX, f64::min),
                _ => f64::NAN,
            }
        };
        assert!(path_x(&groups[2]) > path_x(&groups[0]) + 50.0);
        // One undo step.
        fx.stage.undo(&fx.author).unwrap();
        assert_eq!(query::comp_layers(&fx.stage, &comp), vec![text]);
    }

    /// Masks: a white comp-size solid above the text with Difference masks in
    /// comp space (the text layer's position applied).
    #[test]
    fn create_masks_from_text_puts_difference_masks_in_comp_space() {
        if !has_font() {
            return;
        }
        let (mut fx, comp, text) = stage_with_text("o");
        let solid = fx.path("text.create_masks", json!({"layers": [text]}), "layers");
        let stage = &fx.stage;
        assert_eq!(query::comp_layers(stage, &comp)[0], solid);
        assert_eq!(query::display_name_of(stage, &solid), "o Outlines");
        let masks = stage.children(&solid.child("masks").unwrap());
        assert_eq!(masks.len(), 2, "outside and counter");
        for m in &masks {
            let v = stage.prim(m).unwrap();
            assert_eq!(
                query::static_value(&v, "mode"),
                Some(Value::Enum("difference".into()))
            );
            let Some(Value::Bezier(b)) = query::static_value(&v, "path") else {
                panic!("no path");
            };
            for [x, y] in b.vertices {
                assert!(
                    (400.0..460.0).contains(&x) && (420.0..505.0).contains(&y),
                    "{x},{y}"
                );
            }
        }
    }

    #[test]
    fn per_character_3d_toggles_and_turns_the_layer_3d() {
        let (mut fx, _, text) = stage_with_text("xy");
        fx.run("text.per_character_3d", json!({"layers": [text]}));
        assert!(per_character_3d(&fx.stage, &text));
        let three_d = |s: &Stage| {
            s.prim(&text)
                .and_then(|v| query::static_value(&v, "three_d"))
        };
        assert_eq!(three_d(&fx.stage), Some(Value::Bool(true)));
        fx.run("text.per_character_3d", json!({"layers": [text]}));
        assert!(!per_character_3d(&fx.stage, &text));
        assert_eq!(
            three_d(&fx.stage),
            Some(Value::Bool(true)),
            "AE keeps the layer 3D"
        );
    }
}
