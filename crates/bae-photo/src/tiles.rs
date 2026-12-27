//! The pixels of layers as tiles: how a color is written, and tiles of one color.
//! (`docs/spec/photo-model.md` §4.)

use bae_blocks::{Blocks, Record};
use bae_model::tiles::Content;
use bae_model::{BlockName, CommandError, TileFormat, Tiles, making::fail};

use crate::query::ColorMode;

/// Pixels of a tile, across and down.
pub const SIDE: u16 = 256;

/// Of the pixel layers of such a document: its color channels, and how much is there.
pub fn format(mode: ColorMode, depth: u8) -> TileFormat {
    TileFormat {
        side: SIDE,
        channels: mode.channels() as u8 + 1,
        bytes: (depth / 8).max(1),
    }
}

/// Of masks and channels.
pub fn mask_format(depth: u8) -> TileFormat {
    TileFormat {
        side: SIDE,
        channels: 1,
        bytes: (depth / 8).max(1),
    }
}

/// `v`, 0–1, as the bytes of a channel, the low one first. (Colors as in a `.psd` file: of CMYK 1
/// is no ink; a and b of Lab are gray in the middle, which is a whole number.)
pub fn level(format: TileFormat, v: f64, to: &mut Vec<u8>) {
    let v = v.clamp(0.0, 1.0);
    match format.bytes {
        1 => to.push((v * 255.0).round() as u8),
        2 => to.extend(((v * 65535.0).round() as u16).to_le_bytes()),
        _ => to.extend((v as f32).to_le_bytes()),
    }
}

/// `color`, all of it there, wherever a canvas of `size` from the layer's corner is.
pub fn filled(
    blocks: &Blocks,
    format: TileFormat,
    size: [u32; 2],
    color: &[f64],
) -> Result<Tiles, CommandError> {
    let name = of_one(blocks, format, color)?;
    let [across, down] = size.map(|v| v.div_ceil(u32::from(format.side)) as i32);
    let mut tiles = Tiles::new(format);
    let all = (0..down).flat_map(|y| (0..across).map(move |x| [x, y]));
    tiles.put(all.map(|at| (at, Content::Block(name))));
    Ok(tiles)
}

/// A tile of `color`, all of it there. (Of the same color it is the same block.)
pub fn of_one(
    blocks: &Blocks,
    format: TileFormat,
    color: &[f64],
) -> Result<BlockName, CommandError> {
    let mut pixel = Vec::new();
    for v in color.iter().chain([&1.0]) {
        level(format, *v, &mut pixel);
    }
    let count = usize::from(format.side) * usize::from(format.side);
    let record = Record::new(format, pixel.repeat(count));
    let record = record.ok_or_else(|| fail("the color does not fit the document"))?;
    blocks.room().map_err(fail)?;
    Ok(blocks.put(record))
}
