use super::*;
use crate::{ARTBOARDS, DRAWINGS, LAYERS, SWATCHES};
use serde::Deserialize;

pub struct CreateDrawing;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    #[default]
    Rgb,
    Cmyk,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct CreateDrawingParams {
    /// Shown name (default the next free "Drawing N").
    #[serde(default)]
    pub name: Option<String>,
    /// Folder of the project it goes to (default /drawings).
    #[serde(default)]
    pub parent: Option<PrimPath>,
    /// Its artboards (default one of 1920 × 1080). Those without a place are laid in a row.
    #[serde(default)]
    pub artboards: Vec<NewArtboard>,
    /// The name of its first layer (default "Layer 1").
    #[serde(default)]
    pub layer: Option<String>,
    #[serde(default)]
    pub color_mode: ColorMode,
    /// Document Raster Effects Settings: pixels per inch (default 300).
    #[serde(default)]
    pub resolution: Option<f64>,
    /// Left, top, right, bottom, in points.
    #[serde(default)]
    pub bleed: Option<[f64; 4]>,
    /// Of rulers and panels: pt (default), pc, in, mm, cm, px, q, ft, yd, m.
    #[serde(default)]
    pub units: Option<String>,
    /// The swatches it begins with (default none): those in no group, and color groups.
    #[serde(default)]
    pub swatches: Vec<NewSwatches>,
    /// The brushes it begins with (default none).
    #[serde(default)]
    pub brushes: Vec<NewBrush>,
    /// Its layers come next.
    #[serde(skip)]
    pub without_layer: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DrawingOutput {
    pub path: PrimPath,
    pub artboards: Vec<PrimPath>,
    /// Its first layer, empty.
    pub layer: PrimPath,
}

const BLEED: [&str; 4] = ["bleed_left", "bleed_top", "bleed_right", "bleed_bottom"];

impl Command for CreateDrawing {
    type Params = CreateDrawingParams;
    type Output = DrawingOutput;
    const ID: &'static str = "drawing.create";
    const TITLE: &'static str = "New Document";
    const DESCRIPTION: &'static str = "Create an Illustrator-style document (shown to users as a document) with artboards and one empty layer for artwork. One point is one pixel of a comp. A layer of a comp shows it with the drawing, an artboard or a layer as its source.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<DrawingOutput, CommandError> {
        let folder = match p.parent {
            Some(parent) => {
                tx.stage().require_prim(&parent)?;
                parent
            }
            None => {
                let folder = PrimPath::new(DRAWINGS).map_err(ModelError::from)?;
                ensure_folder(tx, &folder)?;
                folder
            }
        };
        let name = p.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
            let drawings = crate::query::drawings(tx.stage());
            let info = drawings
                .iter()
                .filter_map(|d| crate::query::drawing_info(tx.stage(), d));
            let taken: Vec<String> = info.map(|i| i.name).collect();
            let mut names = (1..).map(|n| format!("Drawing {n}"));
            names.find(|n| !taken.contains(n)).unwrap_or_default()
        });
        let path = child(&folder, &new_name("drawing"))?;
        create(tx, &path, PrimType::DRAWING, None)?;
        set(tx, &path, "name", Value::String(name))?;
        let mode = match p.color_mode {
            ColorMode::Rgb => "rgb",
            ColorMode::Cmyk => "cmyk",
        };
        set(tx, &path, "color:mode", Value::Enum(mode.into()))?;
        settings(tx, &path, p.resolution, p.bleed, p.units)?;
        for folder in [ARTBOARDS, LAYERS, SWATCHES] {
            create(tx, &child(&path, folder)?, PrimType::FOLDER, None)?;
        }
        let mut new = p.artboards;
        if new.is_empty() {
            new.push(NewArtboard::default());
        }
        let mut artboards = Vec::with_capacity(new.len());
        for new in new {
            artboards.push(artboard::add(tx, &path, new, None, None)?);
        }
        for all in p.swatches {
            build::swatches(tx, &path, all.group, all.swatches)?;
        }
        for new in p.brushes {
            brush::add(tx, &path, None, new.name, new.set)?;
        }
        let layers = child(&path, LAYERS)?;
        let layer = match p.without_layer {
            true => layers,
            false => art::add_layer(tx, &layers, p.layer, None)?,
        };
        Ok(DrawingOutput {
            path,
            artboards,
            layer,
        })
    }
}

fn settings(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    resolution: Option<f64>,
    bleed: Option<[f64; 4]>,
    units: Option<String>,
) -> Result<(), CommandError> {
    if let Some(v) = resolution {
        if !(1.0..=2400.0).contains(&v) {
            return Err(fail("the resolution is from 1 to 2400 pixels per inch"));
        }
        set(tx, path, "raster:resolution", Value::Float(v))?;
    }
    for (attr, v) in BLEED.into_iter().zip(bleed.into_iter().flatten()) {
        if !(0.0..=72_000.0).contains(&v) {
            return Err(fail("the bleed is zero or more points"));
        }
        set(tx, path, attr, Value::Float(v))?;
    }
    if let Some(units) = units {
        set(tx, path, "units", Value::Enum(units))?;
    }
    Ok(())
}

pub struct UpdateDrawing;

#[derive(Deserialize, JsonSchema)]
pub struct UpdateDrawingParams {
    pub drawing: PrimPath,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub resolution: Option<f64>,
    #[serde(default)]
    pub bleed: Option<[f64; 4]>,
    #[serde(default)]
    pub units: Option<String>,
}

impl Command for UpdateDrawing {
    type Params = UpdateDrawingParams;
    type Output = ();
    const ID: &'static str = "drawing.update";
    const TITLE: &'static str = "Document Setup";
    const DESCRIPTION: &'static str = "Change a drawing's name, bleed (points: left, top, right, bottom), raster effects resolution or the units of its rulers. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        if crate::query::drawing_info(tx.stage(), &p.drawing).is_none() {
            return Err(fail(format!("{} is not a drawing", p.drawing)));
        }
        if let Some(name) = p.name {
            if name.trim().is_empty() {
                return Err(fail("a drawing has a name"));
            }
            set(tx, &p.drawing, "name", Value::String(name))?;
        }
        settings(tx, &p.drawing, p.resolution, p.bleed, p.units)
    }
}
