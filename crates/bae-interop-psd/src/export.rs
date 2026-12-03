//! Layered Photoshop files from rendered layers (AE's Composition ▸ Save Frame
//! As ▸ Photoshop Layers…), laid out like AE 26's: RGB with transparency at the
//! project's depth (8, 16 or 32 bits), 72 ppi; one raster layer per comp
//! layer, cropped to its pixels, straight (unmatted) colour, opacity and blend
//! mode on the record; pre-comps as closed groups; the flattened frame as the
//! merged image, matted on white. 8-bit channels are RLE, deeper layer channels
//! ZIP with prediction and the deeper merged image raw, as AE writes them; a
//! 32-bit file holds linear light (AE raises unlinearized values to 2.4).

use rust_motion_psd::layer::{
    BlendingRanges, ChannelData, LayerFlags, LayerInfo, LayerRecord, Rect,
};
use rust_motion_psd::resources::{ResolutionInfo, ids, version_info_resource};
use rust_motion_psd::{
    BlendMode, ColorMode, Compression, GlobalLayerMask, Header, ImageData, ImageResource,
    LayerInfoPlacement, PsdFile, SectionType, TaggedBlock, Version,
};

/// Bits per channel of the file (AE: the project's colour depth).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Bits8,
    Bits16,
    Bits32,
}

impl Depth {
    /// From a project's `bit_depth` ("8", "16" or "32").
    pub fn from_project(bits: &str) -> Self {
        match bits {
            "8" => Depth::Bits8,
            "32" => Depth::Bits32,
            _ => Depth::Bits16,
        }
    }

    fn bits(self) -> u16 {
        match self {
            Depth::Bits8 => 8,
            Depth::Bits16 => 16,
            Depth::Bits32 => 32,
        }
    }

    fn layer_compression(self) -> Compression {
        match self {
            Depth::Bits8 => Compression::Rle,
            _ => Compression::ZipPrediction,
        }
    }

    fn max(self) -> u32 {
        match self {
            Depth::Bits8 => 255,
            _ => 65535,
        }
    }
}

/// A full-frame render, straight (unpremultiplied) RGBA.
#[derive(Clone, Copy, Debug)]
pub enum Pixels<'a> {
    Rgba8(&'a [u8]),
    RgbaF32(&'a [f32]),
}

impl Pixels<'_> {
    fn get(&self, i: usize, c: usize) -> f32 {
        match self {
            Pixels::Rgba8(v) => f32::from(v[i * 4 + c]) / 255.0,
            Pixels::RgbaF32(v) => v[i * 4 + c],
        }
    }
}

/// How samples are written: depth and whether 32-bit values are already
/// linear (a linearized working space).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub depth: Depth,
    pub linear: bool,
}

impl Format {
    /// The integer sample (8/16 bit) of `v`.
    fn int(self, v: f32) -> u32 {
        let max = self.depth.max();
        (v.clamp(0.0, 1.0) * max as f32).round() as u32
    }

    /// A 32-bit colour sample: linear light.
    fn float(self, v: f32) -> f32 {
        if self.linear {
            v
        } else {
            v.signum() * v.abs().powf(2.4)
        }
    }

    fn push(self, out: &mut Vec<u8>, int: u32, float: f32) {
        match self.depth {
            Depth::Bits8 => out.push(int as u8),
            Depth::Bits16 => out.extend_from_slice(&(int as u16).to_be_bytes()),
            Depth::Bits32 => out.extend_from_slice(&float.to_be_bytes()),
        }
    }

    /// Planar samples of the `w`×`h` area at `x0`/`y0` of a `stride`-wide
    /// image: R, G, B, then alpha. `matte`: colour matted on white (merged
    /// images), as Photoshop stores transparent composites.
    fn planes(
        self,
        pixels: Pixels<'_>,
        stride: usize,
        [x0, y0, w, h]: [usize; 4],
        matte: bool,
    ) -> [Vec<u8>; 4] {
        let bytes = w * h * usize::from(self.depth.bits() / 8);
        let max = self.depth.max();
        let mut planes: [Vec<u8>; 4] = std::array::from_fn(|_| Vec::with_capacity(bytes));
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                let i = y * stride + x;
                let a = pixels.get(i, 3);
                let ai = self.int(a);
                for (c, plane) in planes.iter_mut().enumerate().take(3) {
                    let v = pixels.get(i, c);
                    let (int, float) = if !matte {
                        (self.int(v), self.float(v))
                    } else if a <= 0.0 {
                        (max, 1.0)
                    } else {
                        let a = a.min(1.0);
                        (
                            (self.int(v) * ai + max / 2) / max + max - ai,
                            self.float(v) * a + 1.0 - a,
                        )
                    };
                    self.push(plane, int, float);
                }
                self.push(&mut planes[3], ai, a);
            }
        }
        planes
    }
}

/// A layer's pixels, cropped and compressed.
#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// Alpha (-1), then R, G, B.
    channels: Vec<ChannelData>,
}

impl Raster {
    /// No pixels (AE writes adjustment, guide and off-canvas layers this way).
    pub fn empty() -> Self {
        let channels = [-1, 0, 1, 2]
            .into_iter()
            .map(|id| ChannelData {
                id,
                compression: Some(Compression::Raw),
                data: Vec::new(),
            })
            .collect();
        Raster {
            left: 0,
            top: 0,
            width: 0,
            height: 0,
            channels,
        }
    }

    /// The part of a `width`×`height` render that has any alpha at `format`'s
    /// precision, compressed; empty when nothing shows.
    pub fn crop(
        pixels: Pixels<'_>,
        width: u32,
        height: u32,
        format: Format,
    ) -> Result<Self, String> {
        let (w, h) = (width as usize, height as usize);
        let shows = |i: usize| match format.depth {
            Depth::Bits32 => pixels.get(i, 3) > 0.0,
            _ => format.int(pixels.get(i, 3)) > 0,
        };
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for y in 0..h {
            for x in 0..w {
                if shows(y * w + x) {
                    x0 = x0.min(x);
                    x1 = x1.max(x + 1);
                    y0 = y0.min(y);
                    y1 = y1.max(y + 1);
                }
            }
        }
        if x0 >= x1 {
            return Ok(Self::empty());
        }
        let (cw, ch) = (x1 - x0, y1 - y0);
        let [r, g, b, a] = format.planes(pixels, w, [x0, y0, cw, ch], false);
        let compression = format.depth.layer_compression();
        let encode = |id: i16, plane: &[u8]| {
            ChannelData::encode(
                id,
                compression,
                plane,
                cw,
                ch,
                format.depth.bits(),
                Version::Psd,
            )
            .map_err(|e| e.to_string())
        };
        Ok(Raster {
            left: x0 as i32,
            top: y0 as i32,
            width: cw as u32,
            height: ch as u32,
            channels: vec![
                encode(-1, &a)?,
                encode(0, &r)?,
                encode(1, &g)?,
                encode(2, &b)?,
            ],
        })
    }
}

/// A node of the layer tree, AE stacking order (first = top).
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Layer {
        name: String,
        raster: Raster,
        /// 0..=1.
        opacity: f64,
        /// AE blend mode name (`bae_model::schema::BLEND_MODES`).
        blend: String,
        visible: bool,
    },
    /// A pre-comp layer's own layers.
    Group {
        name: String,
        opacity: f64,
        blend: String,
        visible: bool,
        children: Vec<Node>,
    },
}

/// Photoshop's mode for an AE blend mode, and whether it is the same mode
/// (false: AE-only, saved as the closest one).
pub fn photoshop_blend(ae: &str) -> (BlendMode, bool) {
    let mode = match ae {
        "normal" => BlendMode::Normal,
        "dissolve" => BlendMode::Dissolve,
        "darken" => BlendMode::Darken,
        "multiply" => BlendMode::Multiply,
        "color_burn" | "classic_color_burn" => BlendMode::ColorBurn,
        "linear_burn" => BlendMode::LinearBurn,
        "darker_color" => BlendMode::DarkerColor,
        "add" | "linear_dodge" => BlendMode::LinearDodge,
        "lighten" => BlendMode::Lighten,
        "screen" => BlendMode::Screen,
        "color_dodge" | "classic_color_dodge" => BlendMode::ColorDodge,
        "lighter_color" => BlendMode::LighterColor,
        "overlay" => BlendMode::Overlay,
        "soft_light" => BlendMode::SoftLight,
        "hard_light" => BlendMode::HardLight,
        "linear_light" => BlendMode::LinearLight,
        "vivid_light" => BlendMode::VividLight,
        "pin_light" => BlendMode::PinLight,
        "hard_mix" => BlendMode::HardMix,
        "difference" | "classic_difference" => BlendMode::Difference,
        "exclusion" => BlendMode::Exclusion,
        "subtract" => BlendMode::Subtract,
        "divide" => BlendMode::Divide,
        "hue" => BlendMode::Hue,
        "saturation" => BlendMode::Saturation,
        "color" => BlendMode::Color,
        "luminosity" => BlendMode::Luminosity,
        "dancing_dissolve" => return (BlendMode::Dissolve, false),
        _ => return (BlendMode::Normal, false),
    };
    (mode, true)
}

fn byte(opacity: f64) -> u8 {
    (opacity.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The legacy (Pascal) layer name: ASCII, '?' for anything else, as AE.
fn legacy_name(name: &str) -> Vec<u8> {
    name.chars()
        .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
        .take(255)
        .collect()
}

/// AE sets "bit 4 is useful" on every record, and "pixels irrelevant" on
/// group records.
const FLAGS_LAYER: u8 = 0x08;
const FLAGS_GROUP: u8 = 0x18;

struct Records {
    out: Vec<LayerRecord>,
}

impl Records {
    fn record(&mut self, name: &str, raster: Raster, flags: u8, visible: bool) -> &mut LayerRecord {
        let mut f = LayerFlags(flags);
        f.set_hidden(!visible);
        let id = self.out.len() as u32 + 1;
        self.out.push(LayerRecord {
            rect: Rect::from_xywh(raster.left, raster.top, raster.width, raster.height),
            channels: raster.channels,
            flags: f,
            blending_ranges: BlendingRanges::full(3),
            name: legacy_name(name),
            blocks: vec![TaggedBlock::unicode_name(name), TaggedBlock::layer_id(id)],
            ..Default::default()
        });
        self.out.last_mut().expect("just pushed")
    }

    fn push(&mut self, node: &Node) {
        match node {
            Node::Layer {
                name,
                raster,
                opacity,
                blend,
                visible,
            } => {
                let r = self.record(name, raster.clone(), FLAGS_LAYER, *visible);
                r.blend_mode = photoshop_blend(blend).0;
                r.opacity = byte(*opacity);
            }
            Node::Group {
                name,
                opacity,
                blend,
                visible,
                children,
            } => {
                self.record("</Layer group>", Raster::empty(), FLAGS_GROUP, true)
                    .blocks
                    .push(TaggedBlock::section_divider(
                        SectionType::BoundingDivider,
                        None,
                        None,
                    ));
                for child in children.iter().rev() {
                    self.push(child);
                }
                let mode = photoshop_blend(blend).0;
                let r = self.record(name, Raster::empty(), FLAGS_GROUP, *visible);
                r.blend_mode = mode;
                r.opacity = byte(*opacity);
                r.blocks.push(TaggedBlock::section_divider(
                    SectionType::ClosedFolder,
                    Some(mode),
                    None,
                ));
            }
        }
    }
}

/// The PSD file: `layers` in AE order (top first) over the flattened frame
/// `merged` (`width`×`height`).
pub fn write_layered(
    width: u32,
    height: u32,
    format: Format,
    layers: &[Node],
    merged: Pixels<'_>,
) -> Result<Vec<u8>, String> {
    let depth = format.depth;
    let mut records = Records { out: Vec::new() };
    for node in layers.iter().rev() {
        records.push(node);
    }
    let header = Header::new(Version::Psd, width, height, 4, depth.bits(), ColorMode::Rgb);
    header.validate().map_err(|e| e.to_string())?;
    let (w, h) = (width as usize, height as usize);
    let planes = format.planes(merged, w, [0, 0, w, h], true).concat();
    let compression = match depth {
        Depth::Bits8 => Compression::Rle,
        _ => Compression::Raw,
    };
    let image_data = ImageData::encode(compression, &planes, &header).map_err(|e| e.to_string())?;
    let placement = match depth {
        Depth::Bits8 => LayerInfoPlacement::Section,
        d => LayerInfoPlacement::GlobalBlock {
            index: 0,
            signature: *b"8BIM",
            key: if d == Depth::Bits16 {
                *b"Lr16"
            } else {
                *b"Lr32"
            },
            padding: None,
        },
    };
    let has_layers = !records.out.is_empty();
    let file = PsdFile {
        header,
        // 32-bit files need Photoshop's HDR toning record (AE and Photoshop
        // refuse them without it).
        color_mode_data: rust_motion_psd::hdr::color_mode_data_for_depth(depth.bits()),
        resources: vec![
            ImageResource::new(
                ids::RESOLUTION_INFO,
                ResolutionInfo::from_dpi(72.0).to_bytes(),
            ),
            version_info_resource(true),
        ],
        layer_info: has_layers.then_some(LayerInfo {
            merged_alpha: true,
            layers: records.out,
            padding: None,
        }),
        layer_info_placement: placement,
        global_layer_mask: has_layers.then(GlobalLayerMask::default),
        global_blocks: Vec::new(),
        layer_mask_trailing: Vec::new(),
        image_data,
    };
    file.to_bytes().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EIGHT: Format = Format {
        depth: Depth::Bits8,
        linear: false,
    };

    #[test]
    fn crops_to_the_pixels_that_show() {
        let mut rgba = vec![0u8; 4 * 4 * 4];
        rgba[(4 + 2) * 4..(4 + 2) * 4 + 4].copy_from_slice(&[10, 20, 30, 255]);
        rgba[(2 * 4 + 1) * 4 + 3] = 1;
        let r = Raster::crop(Pixels::Rgba8(&rgba), 4, 4, EIGHT).unwrap();
        assert_eq!((r.left, r.top, r.width, r.height), (1, 1, 2, 2));
        let empty = Raster::crop(Pixels::Rgba8(&[0; 16]), 2, 2, EIGHT).unwrap();
        assert_eq!(empty, Raster::empty());
        // Alpha that rounds to 0 at 16 bits does not count; at 32 bits it does.
        let faint = [1.0, 1.0, 1.0, 1e-6];
        let deep = |depth| Format {
            depth,
            linear: false,
        };
        let r16 = Raster::crop(Pixels::RgbaF32(&faint), 1, 1, deep(Depth::Bits16)).unwrap();
        assert_eq!(r16.width, 0);
        let r32 = Raster::crop(Pixels::RgbaF32(&faint), 1, 1, deep(Depth::Bits32)).unwrap();
        assert_eq!(r32.width, 1);
    }

    fn layer(name: &str, raster: Raster, opacity: f64, blend: &str, visible: bool) -> Node {
        Node::Layer {
            name: name.into(),
            raster,
            opacity,
            blend: blend.into(),
            visible,
        }
    }

    /// AE's structure: bottom layer first, a pre-comp as a closed group with
    /// its layers inside, opacity and blend on the record, names in Unicode
    /// (and '?' in the legacy name).
    #[test]
    fn writes_aes_layer_structure() {
        let px = |c: [u8; 4], x: usize| {
            let mut v = vec![0u8; 8];
            v[x * 4..x * 4 + 4].copy_from_slice(&c);
            Raster::crop(Pixels::Rgba8(&v), 2, 1, EIGHT).unwrap()
        };
        let layers = vec![
            layer("中文层", px([255, 0, 0, 255], 0), 0.5, "add", true),
            Node::Group {
                name: "Nested".into(),
                opacity: 1.0,
                blend: "normal".into(),
                visible: true,
                children: vec![
                    layer("In B", px([0, 255, 0, 255], 1), 1.0, "normal", true),
                    layer("In A", Raster::empty(), 1.0, "stencil_alpha", false),
                ],
            },
        ];
        let merged = [255, 0, 0, 128, 0, 0, 0, 0];
        let bytes = write_layered(2, 1, EIGHT, &layers, Pixels::Rgba8(&merged)).unwrap();
        let file = PsdFile::from_bytes(&bytes).unwrap();
        assert_eq!((file.header.width, file.header.height), (2, 1));
        assert_eq!(file.header.depth, 8);
        let names: Vec<String> = file.layers().iter().map(|l| l.name()).collect();
        assert_eq!(
            names,
            ["</Layer group>", "In A", "In B", "Nested", "中文层"]
        );
        let top = &file.layers()[4];
        assert_eq!(top.opacity, 128);
        assert_eq!(top.blend_mode, BlendMode::LinearDodge);
        assert_eq!(top.name, b"???");
        let hidden = &file.layers()[1];
        assert!(hidden.flags.hidden());
        assert_eq!(hidden.blend_mode, BlendMode::Normal);
        let group = file.layers()[3].section_divider().unwrap();
        assert_eq!(group.kind, SectionType::ClosedFolder);
        let in_b = file.layer(2).unwrap().rgba8().unwrap();
        assert_eq!((in_b.left, in_b.width), (1, 1));
        assert_eq!(in_b.data, [0, 255, 0, 255]);
        // Merged: half-transparent red matted on white as AE writes it
        // (255, 127, 127, 128); fully transparent is white.
        let m = file.decode_merged().unwrap();
        assert_eq!([m[0], m[2], m[4], m[6]], [255, 127, 127, 128]);
        assert_eq!([m[1], m[3], m[5], m[7]], [255, 255, 255, 0]);
    }

    /// 16 and 32 bits as AE 26 writes them: the layers in `Lr16`/`Lr32`, 0.5
    /// as 32768, and at 32 bits linear light (0.5 → 0.5^2.4).
    #[test]
    fn deep_files_match_aes_samples() {
        let rgba = [0.5f32, 0.25, 1.0, 1.0];
        for (depth, key) in [(Depth::Bits16, b"Lr16"), (Depth::Bits32, b"Lr32")] {
            let format = Format {
                depth,
                linear: false,
            };
            let raster = Raster::crop(Pixels::RgbaF32(&rgba), 1, 1, format).unwrap();
            let layers = [layer("Half", raster, 1.0, "normal", true)];
            let bytes = write_layered(1, 1, format, &layers, Pixels::RgbaF32(&rgba)).unwrap();
            let file = PsdFile::from_bytes(&bytes).unwrap();
            assert_eq!(file.header.depth, depth.bits());
            assert_eq!(
                rust_motion_psd::hdr::is_toning_data(&file.color_mode_data),
                depth == Depth::Bits32
            );
            assert!(matches!(
                file.layer_info_placement,
                LayerInfoPlacement::GlobalBlock { key: k, .. } if &k == key
            ));
            assert_eq!(file.layers().len(), 1);
            let m = file.decode_merged().unwrap();
            if depth == Depth::Bits16 {
                assert_eq!(&m[..2], &32768u16.to_be_bytes());
            } else {
                let r = f32::from_be_bytes(m[..4].try_into().unwrap());
                assert!((r - 0.189_465_4).abs() < 1e-6, "{r}");
            }
        }
    }
}
