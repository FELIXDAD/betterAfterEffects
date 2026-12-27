//! Documents: made, and what they have as a whole.

use super::*;
use crate::query::{ColorMode, MAX_SIDE};
use crate::{LAYERS, PHOTOS, tiles};

pub struct CreatePhoto(pub OpenBlocks);

/// What is in a new document.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Background {
    #[default]
    White,
    Black,
    /// 0–1, as many as the color mode has channels (CMYK: 1 is no ink, as in the pixels).
    Color(Vec<f64>),
    /// No Background: an empty layer.
    Transparent,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct NewPhoto {
    /// Shown name (default the next free "Untitled-N").
    #[serde(default)]
    pub name: Option<String>,
    /// Folder of the project it goes to (default /photos).
    #[serde(default)]
    pub parent: Option<PrimPath>,
    /// Pixels (default 1920 × 1080).
    #[serde(default)]
    pub size: Option<[u32; 2]>,
    /// Pixels per inch (default 72).
    #[serde(default)]
    pub resolution: Option<f64>,
    /// rgb (default), cmyk, lab or gray.
    #[serde(default)]
    pub color_mode: Option<String>,
    /// Bits a channel: 8 (default), 16 or 32.
    #[serde(default)]
    pub depth: Option<u8>,
    /// Name of its ICC profile.
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub background: Background,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PhotoOutput {
    pub path: PrimPath,
    /// Its only layer.
    pub layer: PrimPath,
}

impl Command for CreatePhoto {
    type Params = NewPhoto;
    type Output = PhotoOutput;
    const ID: &'static str = "photo.create";
    const TITLE: &'static str = "New Document";
    const DESCRIPTION: &'static str = "Create a Photoshop-style document (shown to users as a document) with a Background of one color, or one empty layer. Its pixels are as large as those of a comp.";

    fn run(&self, tx: &mut Transaction<'_>, p: NewPhoto) -> Result<PhotoOutput, CommandError> {
        let size = p.size.unwrap_or([1920, 1080]);
        if size.iter().any(|v| !(1..=MAX_SIDE).contains(v)) {
            return Err(fail(format!("a side is from 1 to {MAX_SIDE} pixels")));
        }
        let mode = p.color_mode.as_deref().unwrap_or("rgb");
        let mode = ColorMode::parse(mode).filter(|m| m.has_layers() && *m != ColorMode::Duotone);
        let mode = mode.ok_or_else(|| fail("the color mode is rgb, cmyk, lab or gray"))?;
        let depth = p.depth.unwrap_or(8);
        let floats = matches!(mode, ColorMode::Rgb | ColorMode::Gray);
        if !matches!(depth, 8 | 16) && !(depth == 32 && floats) {
            return Err(fail(
                "a channel has 8 or 16 bits, or 32 in rgb and gray documents",
            ));
        }
        let format = tiles::format(mode, depth);
        let fill = match p.background {
            Background::Transparent => None,
            Background::White => Some(mode.white()),
            Background::Black => Some(mode.black()),
            Background::Color(color) => {
                if color.len() != mode.channels() || !color.iter().all(|v| v.is_finite()) {
                    let n = mode.channels();
                    return Err(fail(format!("the background is {n} numbers from 0 to 1")));
                }
                Some(color)
            }
        };
        let folder = match p.parent {
            Some(parent) => {
                tx.stage().require_prim(&parent)?;
                parent
            }
            None => {
                let folder = PrimPath::new(PHOTOS).map_err(ModelError::from)?;
                ensure_folder(tx, &folder)?;
                folder
            }
        };
        let name = p.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
            let photos = query::photos(tx.stage());
            let info = (photos.iter()).filter_map(|d| query::photo_info(tx.stage(), d));
            let taken: Vec<String> = info.map(|i| i.name).collect();
            let mut names = (1..).map(|n| format!("Untitled-{n}"));
            names.find(|n| !taken.contains(n)).unwrap_or_default()
        });
        let path = child(&folder, &new_name("photo"))?;
        create(tx, &path, PrimType::PHOTO, None)?;
        set(tx, &path, "name", Value::String(name))?;
        set(tx, &path, "width", Value::Int(size[0].into()))?;
        set(tx, &path, "height", Value::Int(size[1].into()))?;
        set(tx, &path, "color:mode", Value::Enum(mode.token().into()))?;
        set(tx, &path, "color:depth", Value::Int(depth.into()))?;
        if let Some(profile) = p.profile {
            set(tx, &path, "color:profile", Value::String(profile))?;
        }
        settings(tx, &path, p.resolution, None, None, None)?;
        let layers = child(&path, LAYERS)?;
        create(tx, &layers, PrimType::FOLDER, None)?;
        let layer = child(&layers, &new_name("layer"))?;
        create(tx, &layer, PrimType::PHOTO_LAYER, None)?;
        let name = match fill {
            Some(color) => {
                let blocks = self
                    .0
                    .get()
                    .ok_or_else(|| fail("there is no place for pixels"))?;
                let whole = tiles::filled(&blocks, format, size, &color)?;
                set(tx, &layer, "pixels", Value::Tiles(whole.into()))?;
                set(tx, &layer, "background", Value::Bool(true))?;
                "Background"
            }
            None => "Layer 1",
        };
        set(tx, &layer, "name", Value::String(name.to_owned()))?;
        Ok(PhotoOutput { path, layer })
    }
}

fn settings(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    resolution: Option<f64>,
    light: Option<[f64; 2]>,
    units: Option<String>,
    label: Option<i64>,
) -> Result<(), CommandError> {
    if let Some(v) = resolution {
        // (Photoshop's.)
        if !(1.0..=29_999.0).contains(&v) {
            return Err(fail("the resolution is from 1 to 29999 pixels per inch"));
        }
        set(tx, path, "resolution", Value::Float(v))?;
    }
    if let Some([angle, altitude]) = light {
        if !(-360.0..=360.0).contains(&angle) || !(0.0..=90.0).contains(&altitude) {
            return Err(fail(
                "the light has an angle and an altitude from 0 to 90 degrees",
            ));
        }
        set(tx, path, "light:angle", Value::Float(angle))?;
        set(tx, path, "light:altitude", Value::Float(altitude))?;
    }
    if let Some(units) = units {
        set(tx, path, "units", Value::Enum(units))?;
    }
    if let Some(label) = label {
        set(tx, path, "label", Value::Int(label))?;
    }
    Ok(())
}

pub struct UpdatePhoto;

#[derive(Deserialize, JsonSchema)]
pub struct UpdatePhotoParams {
    pub photo: PrimPath,
    #[serde(default)]
    pub name: Option<String>,
    /// Pixels per inch. The pixels stay as they are.
    #[serde(default)]
    pub resolution: Option<f64>,
    /// Global Light: angle and altitude, degrees.
    #[serde(default)]
    pub light: Option<[f64; 2]>,
    /// Of rulers and panels: px, in, cm, mm, pt, pc or percent.
    #[serde(default)]
    pub units: Option<String>,
    #[serde(default)]
    pub label: Option<i64>,
}

impl Command for UpdatePhoto {
    type Params = UpdatePhotoParams;
    type Output = ();
    const ID: &'static str = "photo.update";
    const TITLE: &'static str = "Document Settings";
    const DESCRIPTION: &'static str = "Change a photo document's name, resolution (without resampling), global light or the units of its rulers. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        if query::photo_info(tx.stage(), &p.photo).is_none() {
            return Err(fail(format!("{} is not a photo document", p.photo)));
        }
        if let Some(name) = p.name {
            if name.trim().is_empty() {
                return Err(fail("a document has a name"));
            }
            set(tx, &p.photo, "name", Value::String(name))?;
        }
        settings(tx, &p.photo, p.resolution, p.light, p.units, p.label)
    }
}
