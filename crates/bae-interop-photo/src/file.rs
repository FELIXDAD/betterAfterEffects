//! A [`Doc`] of a file, and a file of a [`Doc`].

use std::collections::HashMap;

use bae_blocks::{Blocks, Record};
use bae_model::{BlockName, TileFormat};
use bae_photo::query::{ColorMode, LayerKind};
use bae_photo::tiles::{self, SIDE};
use rayon::prelude::*;
use rust_motion_psd::layer::{
    BlendingRanges, CHANNEL_REAL_USER_MASK, CHANNEL_TRANSPARENCY, CHANNEL_USER_MASK, ChannelData,
    LayerMask, MaskData, MaskParameters,
};
use rust_motion_psd::resources::ResolutionInfo;
use rust_motion_psd::tagged::{SectionDivider, SectionType};
use rust_motion_psd::{
    BlendMode, BlockData, Compression, Header, ImageData, ImageResource, LayerInfo,
    LayerInfoPlacement, LayerRecord, PsdError, PsdFile, Rect, TaggedBlock, Version,
};

use crate::{Doc, Layer, Looks, Mask, Note, Pixels, What};

type Result<T> = std::result::Result<T, PsdError>;

const SIDE_: usize = SIDE as usize;
/// Resources of a file.
const RESOLUTION: u16 = 1005;
const LINKS: u16 = 1026;
const THUMBNAILS: [u16; 2] = [1033, 1036];
const GROUPS_ENABLED: u16 = 1072;

/// Keys of the blocks that say what kind of layer it is.
const ADJUSTMENTS: [&[u8; 4]; 18] = [
    b"levl", b"curv", b"hue2", b"hue ", b"brit", b"CgEd", b"blnc", b"blwh", b"phfl", b"mixr",
    b"clrL", b"nvrt", b"post", b"thrs", b"selc", b"grdm", b"expA", b"vibA",
];
const FILLS: [&[u8; 4]; 3] = [b"SoCo", b"GdFl", b"PtFl"];
const SMART: [&[u8; 4]; 3] = [b"SoLd", b"SoLE", b"PlLd"];
const VECTOR_MASKS: [&[u8; 4]; 2] = [b"vmsk", b"vsms"];
const STYLES: [&[u8; 4]; 3] = [b"lfx2", b"lmfx", b"lrFX"];

/// Reads what BAE knows of it; the pixels go into the store. `Notes`: what it does not know, or
/// not all of. It takes as long as there are pixels: not on the interface's thread.
pub fn read(file: &PsdFile, blocks: &Blocks) -> Result<(Doc, Vec<Note>)> {
    let header = &file.header;
    let mode = match header.color_mode {
        rust_motion_psd::ColorMode::Rgb => ColorMode::Rgb,
        rust_motion_psd::ColorMode::Cmyk => ColorMode::Cmyk,
        rust_motion_psd::ColorMode::Lab => ColorMode::Lab,
        rust_motion_psd::ColorMode::Grayscale => ColorMode::Gray,
        _ => {
            return Err(PsdError::Unsupported(
                "this color mode has no layers".into(),
            ));
        }
    };
    if !matches!(header.depth, 8 | 16 | 32) {
        return Err(PsdError::Unsupported("one bit a pixel".into()));
    }
    let mut read = Read {
        file,
        blocks,
        mode,
        notes: Vec::new(),
        links: links(file),
    };
    let mut layers = read.layers(&file.layer_tree())?;
    if layers.is_empty() {
        layers.push(read.merged()?);
    }
    let doc = Doc {
        size: [header.width, header.height],
        mode,
        depth: header.depth as u8,
        resolution: file.resolution().map_or(72.0, |r| r.h_res()),
        layers,
    };
    Ok((doc, read.notes))
}

struct Read<'r> {
    file: &'r PsdFile,
    blocks: &'r Blocks,
    mode: ColorMode,
    notes: Vec<Note>,
    /// Of each record, which it is linked with.
    links: Vec<u16>,
}

fn links(file: &PsdFile) -> Vec<u16> {
    let data = file.resource(LINKS).map_or(&[][..], |r| &r.data);
    let all = data.as_chunks::<2>().0.iter();
    all.map(|v| u16::from_be_bytes(*v)).collect()
}

fn has(rec: &LayerRecord, keys: &[&[u8; 4]]) -> Option<String> {
    let key = keys.iter().find(|key| rec.block(key).is_some())?;
    Some(String::from_utf8_lossy(&key[..]).into_owned())
}

fn kind(rec: &LayerRecord, is_group: bool) -> LayerKind {
    match () {
        () if is_group && has(rec, &[b"artb", b"artd", b"abdd"]).is_some() => LayerKind::Artboard,
        () if is_group => LayerKind::Group,
        () if has(rec, &[b"TySh"]).is_some() => LayerKind::Text,
        () if has(rec, &SMART).is_some() => LayerKind::Smart,
        // (A shape is a fill with an outline.)
        () if has(rec, &FILLS).is_some() && has(rec, &VECTOR_MASKS).is_some() => LayerKind::Shape,
        () if has(rec, &FILLS).is_some() => LayerKind::Fill,
        () if has(rec, &ADJUSTMENTS).is_some() => LayerKind::Adjustment,
        () => LayerKind::Pixels,
    }
}

impl Read<'_> {
    /// `nodes`: from below, as in the file.
    fn layers(&mut self, nodes: &[rust_motion_psd::LayerNode]) -> Result<Vec<Layer>> {
        let mut out = Vec::with_capacity(nodes.len());
        for node in nodes.iter().rev() {
            out.push(self.layer(node)?);
        }
        Ok(out)
    }

    fn layer(&mut self, node: &rust_motion_psd::LayerNode) -> Result<Layer> {
        let index = node.index();
        let rec = &self.file.layers()[index];
        let kind = kind(rec, node.is_group());
        let name = rec.name();
        self.note(rec, kind, &name);
        let mut looks = looks(rec, node.is_group());
        looks.link = self.links.get(index).copied().unwrap_or(0);
        looks.background =
            kind == LayerKind::Pixels && index == 0 && rec.channel(CHANNEL_TRANSPARENCY).is_none();
        let pixels = match kind {
            LayerKind::Group | LayerKind::Artboard => None,
            _ if kind != LayerKind::Pixels && rec.rect.is_empty() => None,
            _ => Some(self.pixels(rec, looks.background)?),
        };
        Ok(Layer {
            id: rec.layer_id(),
            kind,
            looks,
            pixels,
            mask: self.mask(rec)?,
            board: (kind == LayerKind::Artboard).then(|| board(rec)).flatten(),
            layers: self.layers(node.children())?,
            name,
        })
    }

    fn note(&mut self, rec: &LayerRecord, kind: LayerKind, name: &str) {
        let mut say = |what| {
            self.notes.push(Note {
                layer: Some(name.to_owned()),
                what,
            });
        };
        let key = match kind {
            LayerKind::Text => Some("TySh".to_owned()),
            LayerKind::Smart => has(rec, &SMART),
            LayerKind::Shape | LayerKind::Fill => has(rec, &FILLS),
            LayerKind::Adjustment => has(rec, &ADJUSTMENTS),
            _ => None,
        };
        match key {
            Some(key) if kind == LayerKind::Adjustment => say(What::Hidden(key)),
            Some(key) => say(What::AsItWas(key)),
            None => {}
        }
        for hidden in [&STYLES[..], &VECTOR_MASKS] {
            if let Some(key) = has(rec, hidden).filter(|_| kind != LayerKind::Shape) {
                say(What::Hidden(key));
            }
        }
    }

    /// A file without layers: what is seen, as a Background.
    fn merged(&self) -> Result<Layer> {
        let header = &self.file.header;
        let all = self.file.decode_merged()?;
        let plane = header.width as usize * header.height as usize * usize::from(header.depth / 8);
        let colors = self.mode.channels();
        let planes: Vec<Option<&[u8]>> = (0..colors)
            .map(|c| all.get(c * plane..(c + 1) * plane))
            .chain([None])
            .collect();
        let rect = Rect::from_xywh(0, 0, header.width, header.height);
        let format = tiles::format(self.mode, header.depth as u8);
        Ok(Layer {
            id: None,
            kind: LayerKind::Pixels,
            name: "Background".to_owned(),
            looks: Looks {
                background: true,
                ..Looks::default()
            },
            pixels: Some(self.tiles(rect, &planes, format, false)?),
            mask: None,
            board: None,
            layers: Vec::new(),
        })
    }

    fn pixels(&self, rec: &LayerRecord, background: bool) -> Result<Pixels> {
        let header = &self.file.header;
        let ids: Vec<i16> = (0..self.mode.channels() as i16)
            .chain([CHANNEL_TRANSPARENCY])
            .collect();
        let one = |id: &i16| {
            let there = rec.channel(*id).is_some() && !(background && *id == CHANNEL_TRANSPARENCY);
            there.then(|| rec.decode_channel(*id, header.depth, header.version))
        };
        let planes: Vec<Option<Result<Vec<u8>>>> = ids.par_iter().map(one).collect();
        let planes: Vec<Option<Vec<u8>>> = (planes.into_iter())
            .map(Option::transpose)
            .collect::<Result<_>>()?;
        let planes: Vec<Option<&[u8]>> = planes.iter().map(Option::as_deref).collect();
        self.tiles(
            rec.rect,
            &planes,
            tiles::format(self.mode, header.depth as u8),
            false,
        )
    }

    /// `planes`: of each channel its samples, the high byte first. Nothing: all of it is there.
    /// `around`: so is what is beside `rect` in its tiles. (A mask is in a file only as far as
    /// somebody painted on it.)
    fn tiles(
        &self,
        rect: Rect,
        planes: &[Option<&[u8]>],
        format: TileFormat,
        around: bool,
    ) -> Result<Pixels> {
        let (wide, high) = rect.size()?;
        let bytes = usize::from(format.bytes);
        let alpha = planes.len() > 1;
        let size = planes.len() * bytes;
        let full = |bytes: usize| -> &'static [u8] {
            match bytes {
                1 => &[255],
                2 => &[255, 255],
                // (1.0, the low byte first.)
                _ => &[0, 0, 128, 63],
            }
        };
        let one = |[x, y]: [usize; 2]| {
            let mut pixels = match around {
                true => full(bytes).repeat(SIDE_ * SIDE_ * planes.len()),
                false => vec![0; SIDE_ * SIDE_ * size],
            };
            let (left, top) = (x * SIDE_, y * SIDE_);
            let count = SIDE_.min(wide - left);
            let mut some = !alpha;
            for row in 0..SIDE_.min(high - top) {
                let line = &mut pixels[row * SIDE_ * size..][..count * size];
                for (c, plane) in planes.iter().enumerate() {
                    let from = ((top + row) * wide + left) * bytes;
                    let plane = plane.map(|p| &p[from..from + count * bytes]);
                    for i in 0..count {
                        let to = &mut line[i * size + c * bytes..][..bytes];
                        match plane {
                            Some(plane) => {
                                to.copy_from_slice(&plane[i * bytes..(i + 1) * bytes]);
                                to.reverse();
                            }
                            None => to.copy_from_slice(full(bytes)),
                        }
                        some |= alpha && c + 1 == planes.len() && to.iter().any(|v| *v != 0);
                    }
                }
            }
            let record = Record::new(format, pixels).filter(|_| some)?;
            Some(([x as i32, y as i32], self.blocks.put(record)))
        };
        let across = wide.div_ceil(SIDE_);
        let all: Vec<[usize; 2]> = (0..high.div_ceil(SIDE_))
            .flat_map(|y| (0..across).map(move |x| [x, y]))
            .collect();
        for plane in planes.iter().flatten() {
            if plane.len() < wide * high * bytes {
                return Err(PsdError::Invalid("a channel is too short".into()));
            }
        }
        Ok(Pixels {
            at: [rect.left, rect.top],
            tiles: all
                .into_par_iter()
                .filter_map(one)
                .collect::<Vec<_>>()
                .into_iter()
                .collect(),
        })
    }

    fn mask(&self, rec: &LayerRecord) -> Result<Option<Mask>> {
        let Some(found) = MaskOf::of(rec) else {
            return Ok(None);
        };
        let header = &self.file.header;
        let plane = rec.decode_channel(found.channel, header.depth, header.version)?;
        let format = tiles::mask_format(header.depth as u8);
        Ok(Some(Mask {
            pixels: self.tiles(found.rect, &[Some(&plane)], format, found.outside)?,
            outside: found.outside,
            enabled: found.flags & LayerMask::FLAG_DISABLED == 0,
            linked: found.flags & LayerMask::FLAG_RELATIVE == 0,
            density: found.parameters.user_density.unwrap_or(255),
            feather: found.parameters.user_feather.unwrap_or(0.0),
        }))
    }
}

/// Where a layer has the mask that somebody painted.
struct MaskOf {
    channel: i16,
    rect: Rect,
    outside: bool,
    flags: u8,
    parameters: MaskParameters,
}

impl MaskOf {
    fn of(rec: &LayerRecord) -> Option<Self> {
        let mask = rec.layer_mask()?;
        let parameters = mask.parameters.unwrap_or_default();
        // (Beside a vector mask it is the real one; the other is both together.)
        let (channel, rect, outside, flags) = match &mask.real {
            Some(real) if rec.channel(CHANNEL_REAL_USER_MASK).is_some() => (
                CHANNEL_REAL_USER_MASK,
                real.rect,
                real.background,
                real.flags,
            ),
            // (What it has came of a vector mask alone.)
            _ if mask.flags & 8 != 0 => return None,
            _ => (CHANNEL_USER_MASK, mask.rect, mask.default_color, mask.flags),
        };
        rec.channel(channel)?;
        Some(MaskOf {
            channel,
            rect,
            outside: outside != 0,
            flags,
            parameters,
        })
    }
}

fn board(rec: &LayerRecord) -> Option<[i32; 4]> {
    use rust_motion_psd::descriptor::{Descriptor, Value};
    let block = [b"artb", b"artd", b"abdd"]
        .into_iter()
        .find_map(|k| rec.block(k))?;
    let (all, _) = rust_motion_psd::VersionedDescriptor::parse_prefix(&block.data).ok()?;
    let Some(Value::Descriptor(rect)) = all.descriptor.get("artboardRect") else {
        return None;
    };
    let number = |of: &Descriptor, key: &str| match of.get(key)? {
        Value::Double(v) => Some(v.round() as i32),
        Value::Integer(v) => Some(*v),
        _ => None,
    };
    let ends = ["Left", "Top ", "Rght", "Btom"].map(|key| number(rect, key));
    let [left, top, right, bottom] = ends;
    Some([left?, top?, right?, bottom?])
}

fn block_value<T>(
    rec: &LayerRecord,
    key: &[u8; 4],
    of: fn(BlockData<'_>) -> Option<T>,
) -> Option<T> {
    of(rec.block(key)?.parsed()?.ok()?)
}

fn looks(rec: &LayerRecord, is_group: bool) -> Looks {
    let plain = Looks::default();
    let mode = rec.section_divider().filter(|_| is_group);
    let mode = mode.and_then(|d| d.blend_mode).unwrap_or(rec.blend_mode);
    let all = &rec.blending_ranges.data;
    // (All of it is: from black, to white, of each.)
    let whole = all
        .as_chunks::<8>()
        .0
        .iter()
        .all(|r| *r == [0, 0, 255, 255, 0, 0, 255, 255]);
    let keeps = rec.block(b"brst").map_or(&[][..], |b| &b.data);
    let mut keeps: Vec<u32> = (keeps.as_chunks::<4>().0.iter())
        .map(|v| u32::from_be_bytes(*v))
        .collect();
    keeps.sort_unstable();
    let mut locks = block_value(rec, b"lspf", |b| match b {
        BlockData::Protection(v) => Some(v),
        _ => None,
    });
    if rec.flags.transparency_protected() {
        locks = Some(locks.unwrap_or(0) | 1);
    }
    let flag = |key: &[u8; 4], of: fn(BlockData<'_>) -> Option<bool>, usual: bool| {
        block_value(rec, key, of).unwrap_or(usual)
    };
    Looks {
        visible: rec.is_visible(),
        background: false,
        clipped: rec.clipping != 0,
        opacity: rec.opacity,
        fill: rec.fill_opacity(),
        blend: token(mode).to_owned(),
        label: block_value(rec, b"lclr", |b| match b {
            BlockData::SheetColor(v) => Some(v),
            _ => None,
        })
        .unwrap_or(0),
        locks: locks.unwrap_or(0) & LOCKS,
        knockout: block_value(rec, b"knko", |b| match b {
            BlockData::Knockout(v) => Some(v),
            _ => None,
        })
        .unwrap_or(0),
        interior: flag(
            b"infx",
            |b| matches!(b, BlockData::BlendInteriorElements(true)).then_some(true),
            plain.interior,
        ),
        clipped_as_group: flag(
            b"clbl",
            |b| match b {
                BlockData::BlendClippedAsGroup(v) => Some(v),
                _ => None,
            },
            plain.clipped_as_group,
        ),
        shapes: flag(
            b"tsly",
            |b| match b {
                BlockData::TransparencyShapes(v) => Some(v),
                _ => None,
            },
            plain.shapes,
        ),
        mask_hides: flag(
            b"lmgm",
            |b| matches!(b, BlockData::LayerMaskHidesEffects(true)).then_some(true),
            plain.mask_hides,
        ),
        vector_mask_hides: flag(
            b"vmgm",
            |b| matches!(b, BlockData::VectorMaskHidesEffects(true)).then_some(true),
            plain.vector_mask_hides,
        ),
        keeps,
        blend_if: (!whole).then(|| all.clone()),
        link: 0,
    }
}

const LOCKS: u32 = 0x8000_000f;

const MODES: [(BlendMode, &str); 28] = [
    (BlendMode::PassThrough, "pass_through"),
    (BlendMode::Normal, "normal"),
    (BlendMode::Dissolve, "dissolve"),
    (BlendMode::Darken, "darken"),
    (BlendMode::Multiply, "multiply"),
    (BlendMode::ColorBurn, "color_burn"),
    (BlendMode::LinearBurn, "linear_burn"),
    (BlendMode::DarkerColor, "darker_color"),
    (BlendMode::Lighten, "lighten"),
    (BlendMode::Screen, "screen"),
    (BlendMode::ColorDodge, "color_dodge"),
    (BlendMode::LinearDodge, "linear_dodge"),
    (BlendMode::LighterColor, "lighter_color"),
    (BlendMode::Overlay, "overlay"),
    (BlendMode::SoftLight, "soft_light"),
    (BlendMode::HardLight, "hard_light"),
    (BlendMode::VividLight, "vivid_light"),
    (BlendMode::LinearLight, "linear_light"),
    (BlendMode::PinLight, "pin_light"),
    (BlendMode::HardMix, "hard_mix"),
    (BlendMode::Difference, "difference"),
    (BlendMode::Exclusion, "exclusion"),
    (BlendMode::Subtract, "subtract"),
    (BlendMode::Divide, "divide"),
    (BlendMode::Hue, "hue"),
    (BlendMode::Saturation, "saturation"),
    (BlendMode::Color, "color"),
    (BlendMode::Luminosity, "luminosity"),
];

fn token(mode: BlendMode) -> &'static str {
    let found = MODES.iter().find(|(m, _)| *m == mode);
    found.map_or("normal", |(_, token)| token)
}

fn mode_of(token: &str) -> BlendMode {
    let found = MODES.iter().find(|(_, t)| *t == token);
    found.map_or(BlendMode::Normal, |(mode, _)| *mode)
}

// ---------------------------------------------------------------- writing

/// What is to be done with a document that is stored as a file.
#[derive(Debug)]
pub enum Written {
    /// Nothing is changed: the file it was opened from is it, to the last byte.
    AsItWas,
    File(Box<PsdFile>, Vec<Note>),
}

/// `original`: the file it was opened from. `merged`: the document as it is seen, straight RGBA of
/// 8 bits a tile (`bae_photo::compose::Plan::tile`), for programs that show no layers.
pub fn write(
    doc: &Doc,
    original: Option<&PsdFile>,
    blocks: &Blocks,
    merged: &(dyn Fn([i32; 2]) -> Vec<u8> + Sync),
) -> Result<Written> {
    let was = original.map(|file| read(file, blocks)).transpose()?;
    if let Some((was, _)) = &was
        && was == doc
    {
        return Ok(Written::AsItWas);
    }
    let big = doc.size.iter().any(|v| *v > 30_000);
    let mut file = match original {
        Some(file) => file.clone(),
        None => blank(doc, big),
    };
    if big && !file.header.version.is_psb() {
        file.header.version = Version::Psb;
        if original.is_some() {
            return Err(PsdError::Unsupported(
                "a .psd file has 30000 pixels at most".into(),
            ));
        }
    }
    (file.header.width, file.header.height) = (doc.size[0], doc.size[1]);
    let mut writer = Writer {
        doc,
        blocks,
        header: file.header.clone(),
        before: HashMap::new(),
        notes: Vec::new(),
        next: 1,
        out: Vec::new(),
        links: Vec::new(),
    };
    if let (Some((was, _)), Some(file)) = (&was, original) {
        writer.remember(was, file);
    }
    writer.layers(&doc.layers)?;
    let (records, links, notes) = (writer.out, writer.links, writer.notes);
    let count = records.len();
    let merged_alpha = !doc.layers.iter().any(|l| l.looks.background);
    let mut info = file.layer_info.take().unwrap_or_else(|| LayerInfo {
        merged_alpha,
        layers: Vec::new(),
        padding: None,
    });
    info.layers = records;
    info.merged_alpha = merged_alpha;
    info.padding = None;
    info.pad_to(file.header.version, 4)?;
    file.layer_info = Some(info);
    // What is about records by their number, and small pictures of what it was.
    file.resources.retain(|r| !THUMBNAILS.contains(&r.id));
    set_resource(
        &mut file,
        LINKS,
        links.iter().flat_map(|v| v.to_be_bytes()).collect(),
    );
    if file.resource(GROUPS_ENABLED).is_some() {
        set_resource(&mut file, GROUPS_ENABLED, vec![1; count]);
    }
    if file
        .resolution()
        .is_none_or(|r| r.h_res() != doc.resolution)
    {
        let resolution = ResolutionInfo::from_dpi(doc.resolution);
        set_resource(&mut file, RESOLUTION, resolution.to_bytes());
    }
    see_merged(&mut file, doc, merged_alpha, merged)?;
    Ok(Written::File(Box::new(file), notes))
}

fn set_resource(file: &mut PsdFile, id: u16, data: Vec<u8>) {
    match file.resources.iter_mut().find(|r| r.id == id) {
        Some(there) => there.data = data,
        None => file.resources.push(ImageResource::new(id, data)),
    }
}

fn blank(doc: &Doc, big: bool) -> PsdFile {
    let mode = match doc.mode {
        ColorMode::Cmyk => rust_motion_psd::ColorMode::Cmyk,
        ColorMode::Lab => rust_motion_psd::ColorMode::Lab,
        ColorMode::Gray => rust_motion_psd::ColorMode::Grayscale,
        _ => rust_motion_psd::ColorMode::Rgb,
    };
    let version = if big { Version::Psb } else { Version::Psd };
    PsdFile {
        header: Header {
            version,
            channels: doc.mode.channels() as u16,
            width: doc.size[0],
            height: doc.size[1],
            depth: doc.depth.into(),
            color_mode: mode,
            reserved: [0; 6],
        },
        color_mode_data: rust_motion_psd::hdr::color_mode_data_for_depth(doc.depth.into()),
        resources: vec![rust_motion_psd::resources::version_info_resource(true)],
        layer_info: None,
        // (Files of more than 8 bits have their layers elsewhere.)
        layer_info_placement: match doc.depth {
            8 => LayerInfoPlacement::Section,
            depth => LayerInfoPlacement::GlobalBlock {
                index: 0,
                signature: *b"8BIM",
                key: if depth == 16 { *b"Lr16" } else { *b"Lr32" },
                padding: None,
            },
        },
        global_layer_mask: None,
        global_blocks: Vec::new(),
        layer_mask_trailing: Vec::new(),
        image_data: ImageData {
            compression: Compression::Raw,
            data: Vec::new(),
        },
    }
}

/// A layer as it was in the file.
struct Before {
    layer: Layer,
    rec: LayerRecord,
    /// Of a group, the record it begins with (from below).
    end: Option<LayerRecord>,
}

struct Writer<'w> {
    doc: &'w Doc,
    blocks: &'w Blocks,
    header: Header,
    before: HashMap<u32, Before>,
    notes: Vec<Note>,
    /// The number of the next new layer.
    next: u32,
    /// From below.
    out: Vec<LayerRecord>,
    links: Vec<u16>,
}

impl Writer<'_> {
    fn remember(&mut self, was: &Doc, file: &PsdFile) {
        let records = file.layers();
        // Which record each group begins with.
        let (mut open, mut ends) = (Vec::new(), HashMap::new());
        for (n, rec) in records.iter().enumerate() {
            match rec.section_type() {
                SectionType::BoundingDivider => open.push(n),
                kind if kind.is_folder() => {
                    ends.extend(open.pop().map(|end| (n, end)));
                }
                _ => {}
            }
        }
        let by_id: HashMap<u32, usize> = (records.iter().enumerate())
            .filter_map(|(n, rec)| Some((rec.layer_id()?, n)))
            .collect();
        self.next = by_id.keys().max().map_or(1, |id| id.saturating_add(1));
        let mut todo: Vec<&Layer> = was.layers.iter().collect();
        while let Some(layer) = todo.pop() {
            todo.extend(&layer.layers);
            let Some((id, n)) = layer.id.and_then(|id| Some((id, *by_id.get(&id)?))) else {
                continue;
            };
            let end = ends.get(&n).map(|end| records[*end].clone());
            let mut layer = layer.clone();
            layer.layers = Vec::new();
            let rec = records[n].clone();
            self.before.insert(id, Before { layer, rec, end });
        }
    }

    /// `layers`: the topmost first.
    fn layers(&mut self, layers: &[Layer]) -> Result<()> {
        for layer in layers.iter().rev() {
            // (Two that came of the same one: the second is a new one.)
            let before = layer.id.and_then(|id| self.before.remove(&id));
            let is_group = layer.kind.is_group();
            if is_group {
                let end = before.as_ref().and_then(|b| b.end.clone());
                let end = match end {
                    Some(end) => end,
                    None => self.end_of_group(),
                };
                self.out.push(end);
                self.links.push(0);
                self.layers(&layer.layers)?;
            }
            let rec = self.layer(layer, before)?;
            self.out.push(rec);
            self.links.push(layer.looks.link);
        }
        Ok(())
    }

    fn new_id(&mut self) -> TaggedBlock {
        self.next += 1;
        TaggedBlock::layer_id(self.next - 1)
    }

    fn end_of_group(&mut self) -> LayerRecord {
        let name = "</Layer group>";
        let mut rec = LayerRecord {
            name: name.as_bytes().to_vec(),
            blending_ranges: BlendingRanges::full(self.doc.mode.channels()),
            channels: self.no_channels(),
            ..LayerRecord::default()
        };
        rec.flags.set_pixel_data_irrelevant(true);
        let divider = SectionDivider {
            kind: SectionType::BoundingDivider,
            blend_mode: None,
            sub_type: None,
        };
        rec.blocks = vec![
            TaggedBlock::unicode_name(name),
            self.new_id(),
            section(divider),
        ];
        rec
    }

    fn no_channels(&self) -> Vec<ChannelData> {
        let ids = [CHANNEL_TRANSPARENCY]
            .into_iter()
            .chain(0..self.doc.mode.channels() as i16);
        ids.map(|id| ChannelData {
            id,
            compression: Some(Compression::Raw),
            data: Vec::new(),
        })
        .collect()
    }

    fn layer(&mut self, layer: &Layer, before: Option<Before>) -> Result<LayerRecord> {
        let is_group = layer.kind.is_group();
        let (was, mut rec) = match before {
            Some(before) if before.layer.kind == layer.kind => (Some(before.layer), before.rec),
            _ => {
                let mut rec = LayerRecord {
                    blending_ranges: BlendingRanges::full(self.doc.mode.channels()),
                    channels: self.no_channels(),
                    ..LayerRecord::default()
                };
                rec.blocks = vec![self.new_id()];
                if is_group {
                    rec.flags.set_pixel_data_irrelevant(true);
                }
                if !matches!(layer.kind, LayerKind::Pixels | LayerKind::Group) {
                    // (It is there as it is seen, or as nothing.)
                    self.not_written(layer, "kind");
                }
                (None, rec)
            }
        };
        let plain = Layer {
            id: layer.id,
            kind: layer.kind,
            name: String::new(),
            looks: Looks::default(),
            pixels: None,
            mask: None,
            board: None,
            layers: Vec::new(),
        };
        let is_new = was.is_none();
        let was = was.unwrap_or(plain);
        if was.name != layer.name {
            put_block(&mut rec, TaggedBlock::unicode_name(&layer.name));
            // (The short one is for programs that do not know the other.)
            let short = layer
                .name
                .chars()
                .map(|c| if c.is_ascii() { c as u8 } else { b'?' });
            rec.name = short.take(255).collect();
        }
        self.looks(&mut rec, &was.looks, &layer.looks, is_new && is_group);
        if was.board != layer.board {
            self.not_written(layer, "artboard");
        }
        if was.pixels != layer.pixels {
            self.pixels(&mut rec, layer, was.pixels.as_ref())?;
        }
        if was.mask != layer.mask {
            self.mask(&mut rec, was.mask.as_ref(), layer)?;
        }
        Ok(rec)
    }

    fn not_written(&mut self, layer: &Layer, what: &'static str) {
        self.notes.push(Note {
            layer: Some(layer.name.clone()),
            what: What::NotWritten(what),
        });
    }

    fn looks(&self, rec: &mut LayerRecord, was: &Looks, now: &Looks, new_group: bool) {
        if was.visible != now.visible {
            rec.flags.set_hidden(!now.visible);
        }
        if was.clipped != now.clipped {
            rec.clipping = u8::from(now.clipped);
        }
        rec.opacity = now.opacity;
        if was.fill != now.fill {
            put_block(rec, TaggedBlock::fill_opacity(now.fill));
        }
        if was.blend != now.blend || new_group {
            let mode = mode_of(&now.blend);
            let divider = rec.section_divider();
            if divider.is_some() || new_group {
                let divider = SectionDivider {
                    kind: divider.as_ref().map_or(SectionType::OpenFolder, |d| d.kind),
                    blend_mode: Some(mode),
                    sub_type: divider.and_then(|d| d.sub_type),
                };
                put_block(rec, section(divider));
            }
            // (Where groups are not known, one that lets through is Normal.)
            rec.blend_mode = match mode {
                BlendMode::PassThrough => BlendMode::Normal,
                mode => mode,
            };
        }
        if was.label != now.label {
            put_block(rec, TaggedBlock::sheet_color(now.label));
        }
        if was.locks != now.locks {
            put_block(rec, TaggedBlock::protection(now.locks));
            rec.flags.set_transparency_protected(now.locks & 1 != 0);
        }
        if was.knockout != now.knockout {
            put_block(rec, TaggedBlock::knockout(now.knockout));
        }
        for (was, now, block) in [
            (
                was.interior,
                now.interior,
                TaggedBlock::blend_interior_elements as fn(bool) -> _,
            ),
            (
                was.clipped_as_group,
                now.clipped_as_group,
                TaggedBlock::blend_clipped_as_group,
            ),
            (was.shapes, now.shapes, TaggedBlock::transparency_shapes),
            (
                was.mask_hides,
                now.mask_hides,
                TaggedBlock::layer_mask_hides_effects,
            ),
            (
                was.vector_mask_hides,
                now.vector_mask_hides,
                TaggedBlock::vector_mask_hides_effects,
            ),
        ] {
            if was != now {
                put_block(rec, block(now));
            }
        }
        if was.keeps != now.keeps {
            let data = now.keeps.iter().flat_map(|v| v.to_be_bytes()).collect();
            put_block(rec, TaggedBlock::new(*b"brst", data));
        }
        if was.blend_if != now.blend_if {
            rec.blending_ranges = match &now.blend_if {
                Some(ranges) => BlendingRanges {
                    data: ranges.clone(),
                },
                None => BlendingRanges::full(self.doc.mode.channels()),
            };
        }
    }

    fn pixels(&mut self, rec: &mut LayerRecord, layer: &Layer, was: Option<&Pixels>) -> Result<()> {
        let nothing = Pixels::default();
        let now = layer.pixels.as_ref().unwrap_or(&nothing);
        if let Some(was) = was
            && was.tiles == now.tiles
        {
            // Only moved: the pixels are written as they were.
            rec.rect = moved(rec.rect, was.at, now.at);
            if layer.kind != LayerKind::Pixels {
                self.not_written(layer, "position");
            }
            return Ok(());
        }
        let format = tiles::format(self.doc.mode, self.doc.depth);
        let whole = Rect::from_xywh(0, 0, self.doc.size[0], self.doc.size[1]);
        // (A Background is the canvas; of others what is there.)
        let rect = match layer.looks.background {
            true => whole,
            false => self.bounds(now, format)?,
        };
        let colors = self.doc.mode.channels();
        let planes = self.planes(now, format, rect)?;
        let (wide, high) = rect.size()?;
        let (depth, version) = (self.header.depth, self.header.version);
        let one = |(c, plane): (usize, &Vec<u8>)| {
            let id = if c == colors {
                CHANNEL_TRANSPARENCY
            } else {
                c as i16
            };
            ChannelData::encode(id, packed(depth), plane, wide, high, depth, version)
        };
        let new: Vec<ChannelData> = (planes.par_iter().enumerate())
            .filter(|(c, _)| !(layer.looks.background && *c == colors))
            .map(one)
            .collect::<Result<_>>()?;
        let masks = rec
            .channels
            .drain(..)
            .filter(|c| c.id < CHANNEL_TRANSPARENCY);
        let masks: Vec<ChannelData> = masks.collect();
        // (Photoshop has what is there before the colors.)
        rec.channels = new;
        rec.channels.sort_by_key(|c| c.id);
        rec.channels.extend(masks);
        rec.rect = rect;
        Ok(())
    }

    /// Where any of it is there.
    fn bounds(&self, pixels: &Pixels, format: TileFormat) -> Result<Rect> {
        let size = usize::from(format.channels) * usize::from(format.bytes);
        let last = size - usize::from(format.bytes);
        let one = |(at, name): (&[i32; 2], &BlockName)| -> Result<Option<[i32; 4]>> {
            let record = self.record(*name, format)?;
            let mut ends: Option<[i32; 4]> = None;
            for (i, pixel) in record.pixels.chunks_exact(size).enumerate() {
                if pixel[last..].iter().any(|v| *v != 0) {
                    let (x, y) = ((i % SIDE_) as i32, (i / SIDE_) as i32);
                    let [l, t, r, b] = ends.unwrap_or([x, y, x + 1, y + 1]);
                    ends = Some([l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)]);
                }
            }
            let corner = [0, 1].map(|i| pixels.at[i] + at[i] * i32::from(SIDE));
            Ok(ends
                .map(|[l, t, r, b]| [l + corner[0], t + corner[1], r + corner[0], b + corner[1]]))
        };
        let all: Vec<Option<[i32; 4]>> =
            (pixels.tiles.par_iter()).map(one).collect::<Result<_>>()?;
        let join = |a: [i32; 4], b: [i32; 4]| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        };
        let [left, top, right, bottom] = all.into_iter().flatten().reduce(join).unwrap_or_default();
        Ok(Rect {
            left,
            top,
            right,
            bottom,
        })
    }

    fn record(&self, name: BlockName, format: TileFormat) -> Result<std::sync::Arc<Record>> {
        let record = self.blocks.read(name).ok().filter(|r| r.format == format);
        record.ok_or_else(|| PsdError::Invalid("pixels are not here".into()))
    }

    /// Of each channel its samples in `rect`, the high byte first.
    fn planes(&self, pixels: &Pixels, format: TileFormat, rect: Rect) -> Result<Vec<Vec<u8>>> {
        let (wide, high) = rect.size()?;
        let (channels, bytes) = (usize::from(format.channels), usize::from(format.bytes));
        let mut planes = vec![vec![0u8; wide * high * bytes]; channels];
        for (at, name) in &pixels.tiles {
            let corner = [0, 1].map(|i| pixels.at[i] + at[i] * i32::from(SIDE));
            let across = [
                corner[0].max(rect.left),
                (corner[0] + i32::from(SIDE)).min(rect.right),
            ];
            let down = [
                corner[1].max(rect.top),
                (corner[1] + i32::from(SIDE)).min(rect.bottom),
            ];
            if across[0] >= across[1] || down[0] >= down[1] {
                continue;
            }
            let record = self.record(*name, format)?;
            let count = (across[1] - across[0]) as usize;
            let size = channels * bytes;
            planes.par_iter_mut().enumerate().for_each(|(c, plane)| {
                for y in down[0]..down[1] {
                    let row = (y - corner[1]) as usize * SIDE_ + (across[0] - corner[0]) as usize;
                    let from = &record.pixels[row * size..][..count * size];
                    let to = (y - rect.top) as usize * wide + (across[0] - rect.left) as usize;
                    let to = &mut plane[to * bytes..][..count * bytes];
                    let both = to.chunks_exact_mut(bytes).zip(from.chunks_exact(size));
                    for (to, from) in both {
                        to.copy_from_slice(&from[c * bytes..][..bytes]);
                        to.reverse();
                    }
                }
            });
        }
        Ok(planes)
    }

    fn mask(&mut self, rec: &mut LayerRecord, was: Option<&Mask>, layer: &Layer) -> Result<()> {
        let found = MaskOf::of(rec);
        if found
            .as_ref()
            .is_some_and(|f| f.channel == CHANNEL_REAL_USER_MASK)
            || found.is_none() && !matches!(rec.mask, MaskData::None)
        {
            // (It would have to be put together with the vector mask again.)
            self.not_written(layer, "mask");
            return Ok(());
        }
        let Some(now) = &layer.mask else {
            rec.mask = MaskData::None;
            rec.channels.retain(|c| c.id != CHANNEL_USER_MASK);
            return Ok(());
        };
        let rect = match (was, found) {
            (Some(was), Some(found)) if was.pixels.tiles == now.pixels.tiles => {
                moved(found.rect, was.pixels.at, now.pixels.at)
            }
            _ => {
                let format = tiles::mask_format(self.doc.depth);
                let side = i32::from(SIDE);
                let ends = |i: usize| {
                    let all = now.pixels.tiles.keys().map(|at| at[i]);
                    let from = all.clone().min().unwrap_or(0) * side + now.pixels.at[i];
                    [
                        from,
                        (all.max().map_or(0, |v| v + 1)) * side + now.pixels.at[i],
                    ]
                };
                let [[left, right], [top, bottom]] = [ends(0), ends(1)];
                let rect = match now.pixels.tiles.is_empty() {
                    true => Rect::default(),
                    // (Nobody sees what is outside the canvas.)
                    false => Rect {
                        left: left.max(0),
                        top: top.max(0),
                        right: right.min(self.doc.size[0] as i32).max(left.max(0)),
                        bottom: bottom.min(self.doc.size[1] as i32).max(top.max(0)),
                    },
                };
                // (Tiles that are not there show what is outside.)
                let mut planes = self.planes(&now.pixels, format, rect)?;
                let mut plane = planes.pop().unwrap_or_default();
                if now.outside {
                    self.fill_gaps(&mut plane, &now.pixels, rect, usize::from(format.bytes))?;
                }
                let (wide, high) = rect.size()?;
                let (depth, version) = (self.header.depth, self.header.version);
                let id = CHANNEL_USER_MASK;
                let new =
                    ChannelData::encode(id, packed(depth), &plane, wide, high, depth, version)?;
                rec.channels.retain(|c| c.id != CHANNEL_USER_MASK);
                rec.channels.push(new);
                rect
            }
        };
        let plain = now.density == 255 && now.feather == 0.0;
        let mut flags = 0;
        for (is, bit) in [
            (!now.linked, LayerMask::FLAG_RELATIVE),
            (!now.enabled, LayerMask::FLAG_DISABLED),
            (!plain, LayerMask::FLAG_PARAMETERS),
        ] {
            flags |= if is { bit } else { 0 };
        }
        let mut mask = LayerMask::new(rect, if now.outside { 255 } else { 0 }, flags);
        if !plain {
            mask.flags = flags;
            mask.parameters = Some(MaskParameters {
                flags: u8::from(now.density < 255) | u8::from(now.feather > 0.0) << 1,
                user_density: (now.density < 255).then_some(now.density),
                user_feather: (now.feather > 0.0).then_some(now.feather),
                vector_density: None,
                vector_feather: None,
            });
        }
        rec.mask = MaskData::Mask(mask);
        Ok(())
    }

    fn fill_gaps(&self, plane: &mut [u8], pixels: &Pixels, rect: Rect, bytes: usize) -> Result<()> {
        let (wide, _) = rect.size()?;
        let full: Vec<u8> = match bytes {
            4 => 1.0f32.to_be_bytes().to_vec(),
            _ => vec![255; bytes],
        };
        for (i, v) in plane.chunks_exact_mut(bytes).enumerate() {
            let at = [rect.left + (i % wide) as i32, rect.top + (i / wide) as i32];
            let tile = [0, 1].map(|i| (at[i] - pixels.at[i]).div_euclid(i32::from(SIDE)));
            if !pixels.tiles.contains_key(&tile) {
                v.copy_from_slice(&full);
            }
        }
        Ok(())
    }
}

/// As Photoshop packs a channel.
fn packed(depth: u16) -> Compression {
    match depth {
        8 => Compression::Rle,
        _ => Compression::ZipPrediction,
    }
}

fn moved(rect: Rect, was: [i32; 2], now: [i32; 2]) -> Rect {
    let [x, y] = [0, 1].map(|i| now[i] - was[i]);
    Rect {
        left: rect.left + x,
        right: rect.right + x,
        top: rect.top + y,
        bottom: rect.bottom + y,
    }
}

/// In place of the one with the same key, or behind the others.
fn put_block(rec: &mut LayerRecord, block: TaggedBlock) {
    match rec.block_mut(&block.key) {
        Some(there) => *there = block,
        None => rec.blocks.push(block),
    }
}

fn section(divider: SectionDivider) -> TaggedBlock {
    TaggedBlock::section_divider(divider.kind, divider.blend_mode, divider.sub_type)
}

/// The document as it is seen, for programs that show no layers.
fn see_merged(
    file: &mut PsdFile,
    doc: &Doc,
    alpha: bool,
    merged: &(dyn Fn([i32; 2]) -> Vec<u8> + Sync),
) -> Result<()> {
    let [wide, high] = doc.size.map(|v| v as usize);
    let bytes = usize::from(doc.depth / 8);
    let colors = doc.mode.channels();
    let channels = colors + usize::from(alpha);
    file.header.channels = channels as u16;
    let plane = wide * high * bytes;
    let mut all = vec![0u8; plane * channels];
    // A row of tiles at a time: every channel of it at once would be as large as the picture.
    let rows: Vec<usize> = (0..high.div_ceil(SIDE_)).collect();
    for y in rows {
        let row: Vec<Vec<u8>> = (0..wide.div_ceil(SIDE_))
            .into_par_iter()
            .map(|x| merged([x as i32, y as i32]))
            .collect();
        for (x, tile) in row.iter().enumerate() {
            for line in 0..SIDE_.min(high - y * SIDE_) {
                for column in 0..SIDE_.min(wide - x * SIDE_) {
                    let pixel = &tile[(line * SIDE_ + column) * 4..][..4];
                    let to = ((y * SIDE_ + line) * wide + x * SIDE_ + column) * bytes;
                    let [r, g, b, a] = [pixel[0], pixel[1], pixel[2], pixel[3]];
                    let a = f64::from(a) / 255.0;
                    // (On white, as Photoshop has it.)
                    let on = |v: u8| f64::from(v) / 255.0 * a + (1.0 - a);
                    let color = bae_photo::paint::ink(doc.mode, [on(r), on(g), on(b)]);
                    for (c, v) in color.into_iter().chain(alpha.then_some(a)).enumerate() {
                        let to = &mut all[c * plane + to..][..bytes];
                        match bytes {
                            1 => to[0] = (v * 255.0 + 0.5) as u8,
                            2 => to.copy_from_slice(&((v * 65535.0 + 0.5) as u16).to_be_bytes()),
                            _ => to.copy_from_slice(&(v as f32).to_be_bytes()),
                        }
                    }
                }
            }
        }
    }
    let how = if doc.depth == 8 {
        Compression::Rle
    } else {
        Compression::Raw
    };
    file.image_data = ImageData::encode(how, &all, &file.header)?;
    Ok(())
}
