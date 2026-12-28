//! File ▸ Place: a picture in a file becomes an object of a drawing. The file stays where it is and
//! is footage of the project, once for all that show it.

use std::path::{Path, PathBuf};

use bae_draw::{NewArt, NewKind, build};
use bae_model::{
    AssetFile, Command, CommandError, PrimPath, PrimType, Stage, Transaction, Value, making,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::asset;
use crate::doc::AiImage;

/// What is known of a picture before it is placed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    /// Pixels.
    pub size: [u32; 2],
    /// Pixels an inch, as the file says; 72 where it does not.
    pub ppi: [f64; 2],
}

impl Found {
    /// Its width and height in points, as large as the file says.
    pub fn points(&self) -> [f64; 2] {
        [0, 1].map(|i| f64::from(self.size[i]) * 72.0 / self.ppi[i])
    }
}

/// Reads only as much of it as that needs, for PNG and JPEG. `None`: it is no picture.
pub fn look(file: &Path) -> Option<Found> {
    let bytes = std::fs::read(file).ok()?;
    let ppi = |unit: f64, [x, y]: [f64; 2]| {
        let all = [x * unit, y * unit];
        // (Nobody means less than one: that is a size of a pixel, or nothing.)
        all.iter()
            .all(|v| (1.0..100_000.0).contains(v))
            .then_some(all)
    };
    if bytes.starts_with(b"\x89PNG") {
        let reader = png::Decoder::new(std::io::Cursor::new(&bytes))
            .read_info()
            .ok()?;
        let info = reader.info();
        let dims = info.pixel_dims.filter(|d| d.unit == png::Unit::Meter);
        let of = dims.and_then(|d| ppi(0.0254, [d.xppu, d.yppu].map(f64::from)));
        return Some(Found {
            size: [info.width, info.height],
            // (A meter has no whole number of pixels: 300 an inch are 299.9994.)
            // (A PNG says pixels a meter: 5669 of them are 144 an inch.)
            ppi: of.map_or([72.0; 2], |of| of.map(whole)),
        });
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        let cursor = zune_jpeg::zune_core::bytestream::ZCursor::new(&bytes);
        let mut reader = zune_jpeg::JpegDecoder::new(cursor);
        reader.decode_headers().ok()?;
        let (width, height) = reader.dimensions()?;
        return Some(Found {
            size: [width as u32, height as u32],
            ppi: density(&bytes)
                .and_then(|(unit, of)| ppi(unit, of))
                .unwrap_or([72.0; 2]),
        });
    }
    other(&bytes).map(|(size, _)| Found {
        size,
        ppi: [72.0; 2],
    })
}

/// The size of a picture and its pixels: straight, 8 bits a channel.
pub(crate) type Decoded = ([u32; 2], Vec<u8>);

/// Reads a picture. `None`: it is none that can be read.
pub(crate) fn decoded(bytes: &[u8]) -> Option<Decoded> {
    if !bytes.starts_with(b"\x89PNG") {
        return other(bytes);
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let plain = png::Transformations::EXPAND | png::Transformations::STRIP_16;
    decoder.set_transformations(plain | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    data.truncate(info.buffer_size());
    let pixels = match info.color_type {
        png::ColorType::GrayscaleAlpha => {
            let pairs = data.as_chunks::<2>().0.iter();
            pairs.flat_map(|[v, a]| [*v, *v, *v, *a]).collect()
        }
        _ => data,
    };
    Some(([info.width, info.height], pixels))
}

#[cfg(feature = "render")]
fn other(bytes: &[u8]) -> Option<Decoded> {
    let (width, height, pixels) = bae_media::still::rgba8(bytes)?.ok()?;
    Some(([width, height], pixels))
}

#[cfg(not(feature = "render"))]
fn other(_: &[u8]) -> Option<Decoded> {
    None
}

/// What a JPEG says of its pixels in its first segment (JFIF): how many inches the unit is one part
/// of, and how many are in one.
fn density(bytes: &[u8]) -> Option<(f64, [f64; 2])> {
    let part = bytes.get(2..18)?;
    if part[..2] != [0xff, 0xe0] || part[4..9] != *b"JFIF\0" {
        return None;
    }
    let number = |at: usize| f64::from(u16::from_be_bytes([part[at], part[at + 1]]));
    let unit = match part[11] {
        1 => 1.0,
        2 => 2.54,
        _ => return None,
    };
    Some((unit, [number(12), number(14)]))
}

pub struct PlaceArt;

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct PlacedPicture {
    /// A picture: PNG, JPEG, or what else BAE shows as a still.
    pub file: PathBuf,
    /// Its top left corner in the drawing.
    pub at: [f64; 2],
    /// Width and height in points (default as large as the file says).
    #[serde(default)]
    pub size: Option<[f64; 2]>,
    /// Pixels of the picture, if they are known: it is not looked at then.
    #[serde(default)]
    pub pixels: Option<[u32; 2]>,
}

#[derive(Deserialize, JsonSchema)]
pub struct PlaceArtParams {
    /// The layer, group or symbol they go into, on top.
    pub within: PrimPath,
    /// Topmost first.
    pub pictures: Vec<PlacedPicture>,
    /// Instead of these objects in `within`, where the topmost of them is: they are deleted.
    #[serde(default)]
    pub instead_of: Vec<PrimPath>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlacedOutput {
    pub paths: Vec<PrimPath>,
}

/// The footage that is this file, as the file is now: what the project has of it already is
/// brought up to date.
fn footage(
    tx: &mut Transaction<'_>,
    file: PathBuf,
    size: [u32; 2],
) -> Result<PrimPath, CommandError> {
    let now = AssetFile::from_path(&file, None, false).ok();
    let there = now.as_ref().and_then(|now| there(tx.stage(), now));
    let (Some(now), Some((path, had))) = (now, there) else {
        return asset(tx, &pixels(size), Some(file));
    };
    if (now.size, now.mtime_ms) != (had.size, had.mtime_ms) {
        let now = AssetFile {
            relative: had.relative,
            ..now
        };
        tx.ensure_spec(&path)?;
        for op in now.to_ops(&path) {
            tx.apply(op)?;
        }
        for (attr, pixels) in ["width", "height"].into_iter().zip(size) {
            making::set(tx, &path, attr, Value::Int(pixels.into()))?;
        }
    }
    Ok(path)
}

fn there(stage: &Stage, file: &AssetFile) -> Option<(PrimPath, AssetFile)> {
    let folder = PrimPath::new("/assets").ok()?;
    let of = |path: &PrimPath| {
        let view = stage.prim(path).filter(|v| v.is_a(&PrimType::ASSET))?;
        let had = AssetFile::from_prim(&view)?;
        (had.original == file.original).then(|| (path.clone(), had))
    };
    stage.children(&folder).iter().find_map(of)
}

impl Command for PlaceArt {
    type Params = PlaceArtParams;
    type Output = PlacedOutput;
    const ID: &'static str = "art.place";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Place Pictures";
    const DESCRIPTION: &'static str = "Put pictures from files (PNG, JPEG and others) into a layer or group of a drawing. The files stay where they are and are footage of the project. Returns the new objects, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<PlacedOutput, CommandError> {
        let mut new = Vec::with_capacity(p.pictures.len());
        for picture in p.pictures {
            let name = picture.file.file_name().unwrap_or_default();
            let name = name.to_string_lossy().into_owned();
            let bad =
                || CommandError::Failed(format!("{name} is not a picture that can be placed"));
            let found = match (picture.pixels, picture.size) {
                (Some(size), Some(_)) => Found {
                    size,
                    ppi: [72.0; 2],
                },
                _ => look(&picture.file).ok_or_else(bad)?,
            };
            let size = picture.size.unwrap_or(found.points());
            let numbers = [size, picture.at].concat();
            if found.size.contains(&0)
                || size.iter().any(|v| *v <= 0.0)
                || !numbers.iter().all(|v| v.is_finite())
            {
                return Err(CommandError::Failed(
                    "a picture has a place and a size".into(),
                ));
            }
            let source = footage(tx, picture.file, found.size)?;
            let scale = [0, 1].map(|i| size[i] / f64::from(found.size[i]) * 100.0);
            let scaled = scale.iter().any(|v| (v - 100.0).abs() > 1e-9);
            let set = scaled.then(|| ("transform:scale".to_owned(), Value::Vec2(scale)));
            new.push(NewArt {
                kind: NewKind::Image {
                    source,
                    at: picture.at,
                },
                name: None,
                set: set.into_iter().collect(),
                mask: None,
                effects: Vec::new(),
            });
        }
        let gone = bae_draw::commands::in_order(tx.stage(), p.instead_of);
        let paths = build::artwork_above(tx, &p.within, gone.first(), new)?;
        gone.iter().try_for_each(|path| build::delete(tx, path))?;
        Ok(PlacedOutput { paths })
    }
}

pub struct RelinkArt;

#[derive(Deserialize, JsonSchema)]
pub struct RelinkArtParams {
    /// Placed pictures.
    pub objects: Vec<PrimPath>,
    /// The picture they show from now on.
    pub file: PathBuf,
}

impl Command for RelinkArt {
    type Params = RelinkArtParams;
    type Output = ();
    const ID: &'static str = "art.relink";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Relink";
    const DESCRIPTION: &'static str = "Have placed pictures of a drawing show another file. Each stays as it is turned and scaled, with its top left corner where that was. Others that show the same file go on doing so. A file the project knows is read again if it was changed, for all that show it.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let name = p.file.file_name().unwrap_or_default().to_string_lossy();
        let bad = || CommandError::Failed(format!("{name} is not a picture that can be placed"));
        let found = look(&p.file).ok_or_else(bad)?;
        let source = footage(tx, p.file.clone(), found.size)?;
        for object in &p.objects {
            let view = tx.stage().require_prim(object)?;
            if !view.is_a(&PrimType::ART_IMAGE) {
                return Err(CommandError::Failed(format!(
                    "{object} is no placed picture"
                )));
            }
            let value = Value::PrimRef(source.clone());
            making::set(tx, object, "source", value)?;
        }
        Ok(())
    }
}

/// A picture of which only that is known.
fn pixels(size: [u32; 2]) -> AiImage {
    AiImage {
        name: None,
        size,
        pixels: None,
        file: None,
        to_board: Default::default(),
        opacity: 1.0,
        blend: Default::default(),
        hidden: false,
        clips: Vec::new(),
        tile: None,
        blends: false,
    }
}

/// A resolution that is all but a whole number is that.
fn whole(ppi: f64) -> f64 {
    match (ppi - ppi.round()).abs() < 0.02 {
        true => ppi.round(),
        false => (ppi * 100.0).round() / 100.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 300 an inch, as inches and as centimeters; without a unit it is a ratio.
    #[test]
    fn a_jpeg_says_how_large_it_is() {
        let of = |unit: u8, many: u16| {
            let [a, b] = many.to_be_bytes();
            let mut bytes = vec![0xff, 0xd8, 0xff, 0xe0, 0, 16];
            bytes.extend(b"JFIF\0");
            bytes.extend([1, 1, unit, a, b, a, b, 0, 0]);
            density(&bytes)
        };
        assert_eq!(of(1, 300), Some((1.0, [300.0; 2])));
        assert_eq!(of(2, 118), Some((2.54, [118.0; 2])));
        assert_eq!(of(0, 1), None);
        assert_eq!(density(&[0xff, 0xd8, 0xff]), None);
    }
}
