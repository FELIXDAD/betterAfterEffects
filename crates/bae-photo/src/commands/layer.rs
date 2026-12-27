//! Layers: made, changed as a whole, deleted.

use super::*;
use bae_model::commands::{DeletePrim, DeletePrimParams};
use bae_model::schema::photo::PHOTO_BLEND;

pub struct CreateLayer;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NewKind {
    /// Empty.
    #[default]
    Pixels,
    Group,
    Artboard,
}

#[derive(Deserialize, JsonSchema)]
pub struct CreateLayerParams {
    /// A photo document, or a group or artboard of one.
    pub within: PrimPath,
    #[serde(default)]
    pub kind: NewKind,
    /// Shown name (default the next free "Layer N", "Group N" or "Artboard N").
    #[serde(default)]
    pub name: Option<String>,
    /// Directly above this one (default on top). Above one that is clipped, or has others clipped
    /// to it, it is above all of those and clipped with them.
    #[serde(default)]
    pub above: Option<PrimPath>,
    /// Clipped to the layer below it.
    #[serde(default)]
    pub clipped: bool,
    #[serde(flatten)]
    pub changes: LayerChanges,
    /// Of an artboard: where its top left corner is, and its size, in pixels.
    #[serde(default)]
    pub at: Option<[i32; 2]>,
    #[serde(default)]
    pub size: Option<[u32; 2]>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LayerOutput {
    pub path: PrimPath,
}

impl Command for CreateLayer {
    type Params = CreateLayerParams;
    type Output = LayerOutput;
    const ID: &'static str = "photo.create_layer";
    const TITLE: &'static str = "New Layer";
    const DESCRIPTION: &'static str = "Add an empty layer, a group or an artboard to a photo document. Blending and locks can be given at once.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LayerOutput, CommandError> {
        let within = inside(tx.stage(), &p.within)?;
        if p.within != query::photo_of(tx.stage(), &p.within).unwrap_or_else(PrimPath::root) {
            require_layer(tx.stage(), &p.within)?;
            if p.kind == NewKind::Artboard {
                return Err(fail("an artboard is in nothing else"));
            }
        }
        let layers = query::layers_in(tx.stage(), &within);
        let (what, prefix, kind) = match p.kind {
            NewKind::Pixels => ("Layer", "layer", LayerKind::Pixels),
            NewKind::Group => ("Group", "group", LayerKind::Group),
            NewKind::Artboard => ("Artboard", "board", LayerKind::Artboard),
        };
        // (Photoshop 27.3.1: PS-CLIP-005 and 006.)
        let mut base = None;
        let mut above = p.above;
        if let Some(to) = &above {
            let at = layers.iter().position(|l| l.path == *to);
            let at = at.ok_or_else(|| fail(format!("{to} is not in {}", p.within)))?;
            let of = layers[at].clipped.as_ref().unwrap_or(to).clone();
            let top = layers.iter().find(|l| l.clipped.as_ref() == Some(&of));
            if let Some(top) = top {
                base = Some(of);
                above = Some(top.path.clone());
            }
        }
        let index = order::index_above(tx.stage(), &within, above.as_ref());
        let photo = query::photo_of(tx.stage(), &within);
        let name = p.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
            let all = photo.iter().flat_map(|p| query::all_layers(tx.stage(), p));
            let taken: Vec<String> = all.map(|l| l.name).collect();
            free_name(what, &taken)
        });
        let path = child(&within, &new_name(prefix))?;
        create(tx, &path, PrimType::PHOTO_LAYER, Some(index))?;
        set(tx, &path, "name", Value::String(name))?;
        if kind != LayerKind::Pixels {
            set(tx, &path, "kind", Value::Enum(kind.token().into()))?;
            set(tx, &path, "blend_mode", Value::Enum("pass_through".into()))?;
        }
        if kind == LayerKind::Artboard {
            let info = photo.and_then(|p| query::photo_info(tx.stage(), &p));
            let (origin, size) = info.map_or(([0; 2], [1920, 1080]), |i| (i.origin, i.size));
            let at = p.at.unwrap_or(origin).map(f64::from);
            let size = p.size.unwrap_or(size).map(f64::from);
            set(tx, &path, "position", Value::Vec2(at))?;
            set(tx, &path, "board:size", Value::Vec2(size))?;
        } else if p.at.is_some() || p.size.is_some() {
            return Err(fail("only an artboard has a place and a size of its own"));
        }
        if let Some(base) = base {
            set(tx, &path, "clip_to", Value::PrimRef(base))?;
        } else if p.clipped {
            order::clip(tx, &path)?;
        }
        change(tx, &path, &p.changes)?;
        Ok(LayerOutput { path })
    }
}

// ----------------------------------------------------------------

/// What layers have as a whole; what is left out stays.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct LayerChanges {
    #[serde(default)]
    pub visible: Option<bool>,
    /// Its color in the panel, by number; 0: none.
    #[serde(default)]
    pub label: Option<i64>,
    /// Percent.
    #[serde(default)]
    pub opacity: Option<f64>,
    /// Percent: of what is in it, not of its styles.
    #[serde(default)]
    pub fill_opacity: Option<f64>,
    /// `normal`, `multiply`, `screen` …; of groups also `pass_through`.
    #[serde(default)]
    pub blend_mode: Option<String>,
    /// none, shallow or deep.
    #[serde(default)]
    pub knockout: Option<String>,
    /// The channels it leaves as they are: `r`, `g`, `b`, `c`, `m`, `y`, `k`, `l`, `a`.
    #[serde(default)]
    pub without_channels: Option<Vec<String>>,
    /// Blend If, 0–1: of gray and then of every channel eight numbers, black from and to and white
    /// from and to of this layer, then of the one below. Empty: none.
    #[serde(default)]
    pub blend_if: Option<Vec<f64>>,
    /// Blend Interior Effects as Group.
    #[serde(default)]
    pub blend_interior: Option<bool>,
    /// Blend Clipped Layers as Group.
    #[serde(default)]
    pub blend_clipped: Option<bool>,
    /// Transparency Shapes Layer.
    #[serde(default)]
    pub blend_shapes: Option<bool>,
    /// Layer Mask Hides Effects.
    #[serde(default)]
    pub mask_hides: Option<bool>,
    #[serde(default)]
    pub vector_mask_hides: Option<bool>,
    /// Lock All.
    #[serde(default)]
    pub locked: Option<bool>,
    #[serde(default)]
    pub lock_pixels: Option<bool>,
    #[serde(default)]
    pub lock_transparency: Option<bool>,
    #[serde(default)]
    pub lock_position: Option<bool>,
    /// Its layers are not moved into another artboard, nor others into it.
    #[serde(default)]
    pub lock_artboard: Option<bool>,
    /// Layers with the same one move together; empty: with none.
    #[serde(default)]
    pub link: Option<String>,
}

impl LayerChanges {
    /// Whether there is more than what can be said of locked layers and of the Background.
    fn looks(&self) -> bool {
        let numbers = self.opacity.is_some() || self.fill_opacity.is_some();
        let blending = self.blend_mode.is_some()
            || self.knockout.is_some()
            || self.without_channels.is_some()
            || self.blend_if.is_some();
        let ways = [
            self.blend_interior,
            self.blend_clipped,
            self.blend_shapes,
            self.mask_hides,
            self.vector_mask_hides,
        ];
        numbers || blending || ways.iter().any(Option::is_some)
    }

    fn locks(&self) -> bool {
        let locks = [
            self.locked,
            self.lock_pixels,
            self.lock_transparency,
            self.lock_position,
        ];
        locks.iter().any(Option::is_some)
    }
}

const CHANNELS: [&str; 9] = ["r", "g", "b", "c", "m", "y", "k", "l", "a"];

fn change(tx: &mut Transaction<'_>, path: &PrimPath, c: &LayerChanges) -> Result<(), CommandError> {
    let layer = known_layer(tx.stage(), path)?;
    if layer.background && (c.looks() || c.locks()) {
        return Err(fail(format!(
            "{path} is the Background: it has no opacity, blending and locks of its own until it is made a layer"
        )));
    }
    if c.locked == Some(false) {
        set(tx, path, "locked", Value::Bool(false))?;
    }
    if c.looks() {
        require_layer(tx.stage(), path)?;
    }
    for (attr, value) in [
        ("transform:opacity", c.opacity),
        ("fill_opacity", c.fill_opacity),
    ] {
        if let Some(v) = value {
            if !(0.0..=100.0).contains(&v) {
                return Err(fail("an opacity is from 0 to 100 percent"));
            }
            set(tx, path, attr, Value::Float(v))?;
        }
    }
    if let Some(mode) = &c.blend_mode {
        if !PHOTO_BLEND.contains(&mode.as_str()) {
            return Err(fail(format!("{mode} is no blending mode")));
        }
        if mode == "pass_through" && !layer.kind.is_group() {
            return Err(fail("only groups pass through"));
        }
        set(tx, path, "blend_mode", Value::Enum(mode.clone()))?;
    }
    if let Some(knockout) = &c.knockout {
        set(tx, path, "knockout", Value::Enum(knockout.clone()))?;
    }
    if let Some(channels) = &c.without_channels {
        if let Some(what) = (channels.iter()).find(|c| !CHANNELS.contains(&c.as_str())) {
            return Err(fail(format!("{what} is no channel")));
        }
        set(
            tx,
            path,
            "blend:channels",
            Value::String(channels.join(" ")),
        )?;
    }
    if let Some(all) = &c.blend_if {
        let sorted =
            |four: &[f64]| four.is_sorted() && four.iter().all(|v| (0.0..=1.0).contains(v));
        if !all.len().is_multiple_of(8) || !all.chunks(4).all(sorted) {
            return Err(fail(
                "blend if is eight numbers for gray and for each channel, from 0 to 1, each four of them rising",
            ));
        }
        match all.is_empty() {
            true => tx.clear_attr(path, "blend:if")?,
            false => set(tx, path, "blend:if", Value::FloatList(all.clone()))?,
        }
    }
    for (attr, value) in [
        ("visible", c.visible),
        ("blend:interior", c.blend_interior),
        ("blend:clipped", c.blend_clipped),
        ("blend:shapes", c.blend_shapes),
        ("blend:mask_hides", c.mask_hides),
        ("blend:vector_mask_hides", c.vector_mask_hides),
        ("lock:pixels", c.lock_pixels),
        ("lock:transparency", c.lock_transparency),
        ("lock:position", c.lock_position),
        ("lock:artboard", c.lock_artboard),
        ("locked", c.locked),
    ] {
        if let Some(value) = value {
            set(tx, path, attr, Value::Bool(value))?;
        }
    }
    if let Some(label) = c.label {
        set(tx, path, "label", Value::Int(label))?;
    }
    match c.link.as_deref() {
        Some("") => tx.clear_attr(path, "link")?,
        Some(link) => set(tx, path, "link", Value::String(link.to_owned()))?,
        None => {}
    }
    Ok(())
}

pub struct UpdateLayers;

#[derive(Deserialize, JsonSchema)]
pub struct UpdateLayersParams {
    pub layers: Vec<PrimPath>,
    /// Shown name.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(flatten)]
    pub changes: LayerChanges,
}

impl Command for UpdateLayers {
    type Params = UpdateLayersParams;
    type Output = ();
    const ID: &'static str = "photo.update_layers";
    const TITLE: &'static str = "Layer Properties";
    const DESCRIPTION: &'static str = "Name, show, hide, lock or link layers of a photo document, and set how they blend: opacity, fill, blending mode, knockout, Blend If. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let name = p.name.as_deref().map(str::trim);
        if name == Some("") {
            return Err(fail("a layer has a name"));
        }
        for path in &p.layers {
            change(tx, path, &p.changes)?;
            if let Some(name) = name {
                if known_layer(tx.stage(), path)?.background {
                    return Err(fail("the Background has no name of its own"));
                }
                set(tx, path, "name", Value::String(name.to_owned()))?;
            }
        }
        Ok(())
    }
}

// ----------------------------------------------------------------

pub struct DeleteLayers;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteLayersParams {
    pub layers: Vec<PrimPath>,
}

impl Command for DeleteLayers {
    type Params = DeleteLayersParams;
    type Output = ();
    const ID: &'static str = "photo.delete_layers";
    const TITLE: &'static str = "Delete Layers";
    const DESCRIPTION: &'static str = "Delete layers of a photo document, groups with what is in them. One layer stays. What was clipped to a deleted layer is not clipped any more.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let layers = outermost(&p.layers);
        let mut photos = Vec::new();
        for path in &layers {
            require_layer(tx.stage(), path)?;
            photos.extend(query::photo_of(tx.stage(), path));
        }
        for path in &layers {
            DeletePrim.run(tx, DeletePrimParams { path: path.clone() })?;
        }
        for photo in photos {
            if query::layers(tx.stage(), &photo).is_empty() {
                return Err(fail("a document has one layer at least"));
            }
        }
        Ok(())
    }
}

// ----------------------------------------------------------------

pub struct LayerFromBackground;

#[derive(Deserialize, JsonSchema)]
pub struct LayerFromBackgroundParams {
    /// The Background of a photo document.
    pub layer: PrimPath,
    /// Shown name (default "Layer 0").
    #[serde(default)]
    pub name: Option<String>,
}

impl Command for LayerFromBackground {
    type Params = LayerFromBackgroundParams;
    type Output = ();
    const ID: &'static str = "photo.layer_from_background";
    const TITLE: &'static str = "Layer From Background";
    const DESCRIPTION: &'static str =
        "Make the Background a layer like others: it can be moved, be transparent and blend.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let layer = require_layer(tx.stage(), &p.layer)?;
        if !layer.background {
            return Err(fail(format!("{} is not the Background", p.layer)));
        }
        let name = p.name.filter(|n| !n.trim().is_empty());
        free_background(tx, &layer, name)
    }
}
