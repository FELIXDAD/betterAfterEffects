//! Read the root RGBA and auxiliary channels from the flat parts that contain them.
mod zip;

use super::{finite, *};
use bae_gpu::{
    channels::{Channel, ChannelInfo, ChannelKind, ChannelPlanes, FootageChannels},
    transfer, wgpu,
};
use exr::{
    block::{UncompressedBlock, reader::ChunksReader},
    error::UnitResult,
    meta::{attribute::SampleType as ExrType, header::Header},
    prelude::AttributeValue,
};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

type DecodedExr = (CpuFrame, Option<Arc<FootageChannels>>);

/// AE shows the unqualified R, G, B and A of the first flat part. Named passes
/// such as Blender's `ViewLayer.Combined` are only reachable through EXtractoR,
/// so a file without root channels is black. The header probe and the pixel
/// reader both use this.
pub(super) fn root_rgba(headers: &[Header]) -> Option<(usize, [Option<usize>; 4])> {
    let (part, h) = headers.iter().enumerate().find(|(_, h)| !h.deep)?;
    Some((
        part,
        ["R", "G", "B", "A"].map(|name| h.channels.list.iter().position(|ch| ch.name.eq(name))),
    ))
}

type Source = (usize, usize);

/// Both packed RGBA and auxiliary planes use the same display-window clip.
/// Check byte ranges before slicing: corrupt chunks can be shorter than the
/// rows described by the channel list.
fn visit_lines(
    meta: &exr::meta::MetaData,
    block: UncompressedBlock,
    size: [usize; 2],
    mut copy: impl FnMut(Source, ExrType, std::ops::Range<usize>, &[u8]),
) -> UnitResult {
    let h = &meta.headers[block.index.layer];
    let display = h.shared_attributes.display_window;
    for (range, loc) in exr::block::lines::LineIndex::lines_in_block(block.index, &h.channels) {
        let x = i64::from(h.own_attributes.layer_position.0) - i64::from(display.position.0)
            + loc.position.0 as i64;
        let y = i64::from(h.own_attributes.layer_position.1) - i64::from(display.position.1)
            + loc.position.1 as i64;
        let left = x.max(0);
        let right = (x + loc.sample_count as i64).min(size[0] as i64);
        if y < 0 || y >= size[1] as i64 || left >= right {
            continue;
        }
        let kind = h.channels.list[loc.channel].sample_type;
        let stride = kind.bytes_per_sample();
        let start = (left - x) as usize * stride;
        let dst = y as usize * size[0] + left as usize;
        let len = (right - left) as usize;
        let bytes = block
            .data
            .get(range)
            .and_then(|line| line.get(start..start + len * stride))
            .ok_or_else(|| exr::error::Error::Invalid("short EXR row".into()))?;
        copy((loc.layer, loc.channel), kind, dst..dst + len, bytes);
    }
    Ok(())
}

/// The pixels of a block inside the display window, row by row.
fn rows(
    meta: &exr::meta::MetaData,
    block: exr::block::BlockIndex,
    size: [usize; 2],
) -> impl Iterator<Item = std::ops::Range<usize>> + use<> {
    let h = &meta.headers[block.layer];
    let display = h.shared_attributes.display_window.position;
    let place = h.own_attributes.layer_position;
    let span = |place: i32, display: i32, first: usize, len: usize, most: usize| {
        let start = i64::from(place) - i64::from(display) + first as i64;
        let inside = |v: i64| v.clamp(0, most as i64) as usize;
        inside(start)..inside(start + len as i64)
    };
    let (at, len) = (block.pixel_position, block.pixel_size);
    let x = span(place.0, display.0, at.0, len.0, size[0]);
    let y = span(place.1, display.1, at.1, len.1, size[1]);
    y.map(move |y| y * size[0] + x.start..y * size[0] + x.end)
}

/// Read just the chunks containing the requested channels. Copy complete scanline
/// spans, keeping float ID words intact and clipping each part to the display window.
fn read_planes<R: std::io::Read + std::io::Seek + Send>(
    reader: exr::block::reader::Reader<R>,
    path: &Path,
    sources: &[Source],
    size: [usize; 2],
) -> Result<Vec<Vec<u8>>, MediaError> {
    let mut destinations = BTreeMap::new();
    let mut parts = BTreeSet::new();
    let mut planes = Vec::new();
    for (index, &(part, ch)) in sources.iter().enumerate() {
        let header = reader
            .headers()
            .get(part)
            .ok_or_else(|| MediaError::decode(path, "missing EXR part"))?;
        let channel = header
            .channels
            .list
            .get(ch)
            .ok_or_else(|| MediaError::decode(path, "missing EXR channel"))?;
        let stride = channel.sample_type.bytes_per_sample();
        let len = size[0]
            .checked_mul(size[1])
            .and_then(|n| n.checked_mul(stride))
            .ok_or_else(|| MediaError::decode(path, "display window too large"))?;
        planes.push(vec![0u8; len]);
        destinations.insert((part, ch), (index, stride));
        parts.insert(part);
    }
    if parts.is_empty() {
        return Ok(planes);
    }
    reader
        .filter_chunks(false, |_, tile, block| {
            tile.is_largest_resolution_level() && parts.contains(&block.layer)
        })
        .and_then(|r| {
            unpack(r, size, |meta, block| {
                visit_lines(meta, block, size, |src, _, dst, bytes| {
                    if let Some(&(index, stride)) = destinations.get(&src) {
                        planes[index][dst.start * stride..dst.end * stride].copy_from_slice(bytes);
                    }
                })
            })
        })
        .map_err(|e| MediaError::decode(path, e))?;
    Ok(planes)
}

pub(super) fn read_header(
    path: &Path,
) -> Result<exr::block::reader::Reader<BufReader<File>>, MediaError> {
    exr::block::read(open_file(path)?, false).map_err(|e| MediaError::decode(path, e))
}

// Sequence frames already run concurrently. Limit the extra block workers
// across *all* frames, including direct still and auxiliary-channel reads.
static HELPERS: AtomicUsize = AtomicUsize::new(0);

struct BlockWorkers(usize);

impl Drop for BlockWorkers {
    fn drop(&mut self) {
        HELPERS.fetch_sub(self.0, Ordering::Relaxed);
    }
}

fn unpack(
    chunks: impl ChunksReader + Send,
    size: [usize; 2],
    insert: impl FnMut(&exr::meta::MetaData, UncompressedBlock) -> UnitResult + Send,
) -> UnitResult {
    if chunks.len() < 4 || size[0] * size[1] < 512 * 512 {
        return chunks.decompress_sequential(false, insert);
    }
    // Read one chunk at a time. Inflate outside both locks. Never accumulate
    // another full image of compressed chunks or uncompressed channel planes.
    let meta = chunks.meta_data().clone();
    let source = Mutex::new(chunks);
    let output = Mutex::new(insert);
    let work = || -> UnitResult {
        loop {
            let Some(chunk) = source.lock().next() else {
                return Ok(());
            };
            let block = UncompressedBlock::decompress_chunk(chunk?, &meta, false)?;
            output.lock()(&meta, block)?;
        }
    };
    run_workers(work)
}

/// Each worker keeps a single block in flight. The limit applies across
/// all parts and frames, including direct reads outside the play queue.
fn run_workers(work: impl Fn() -> UnitResult + Sync) -> UnitResult {
    let limit = std::thread::available_parallelism().map_or(0, |n| n.get() / 2);
    let mut helpers = BlockWorkers(0);
    while helpers.0 < 3
        && HELPERS
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                (count < limit).then_some(count + 1)
            })
            .is_ok()
    {
        helpers.0 += 1;
    }
    if helpers.0 == 0 {
        return work();
    }
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..helpers.0)
            .filter_map(|_| {
                std::thread::Builder::new()
                    .name("bae-exr-block".into())
                    .spawn_scoped(scope, &work)
                    .ok()
            })
            .collect();
        work()?;
        for thread in threads {
            thread.join().expect("EXR block worker panicked")?;
        }
        Ok(())
    })
}

/// A value of a channel that is no half float.
fn float(kind: ExrType, bytes: [u8; 4]) -> f32 {
    match kind {
        ExrType::F32 => f32::from_ne_bytes(bytes),
        _ => u32::from_ne_bytes(bytes) as f32,
    }
}

/// The pixels as 32-bit floats, for a file that has some
/// ([`FrameRequest::full_floats`]).
fn read_full<R: std::io::Read + std::io::Seek + Send>(
    reader: exr::block::reader::Reader<R>,
    path: &Path,
    (part, ids): (usize, [Option<usize>; 4]),
    size: [usize; 2],
    mut data: Vec<u8>,
) -> Result<Vec<u8>, MediaError> {
    data.clear();
    data.resize(size[0] * size[1] * 16, 0);
    let rgba: &mut [[f32; 4]] = bytemuck::cast_slice_mut(&mut data);
    if ids[3].is_none() {
        rgba.fill([0., 0., 0., 1.]);
    }
    let chunks = reader.filter_chunks(false, |_, tile, block| {
        tile.is_largest_resolution_level() && block.layer == part
    });
    let read = chunks.and_then(|chunks| {
        unpack(chunks, size, |meta, block| {
            let index = block.index;
            if index.layer != part {
                return Err(exr::error::Error::Invalid("unexpected EXR part".into()));
            }
            visit_lines(meta, block, size, |(_, channel), kind, dst, bytes| {
                let Some(c) = ids.iter().position(|&i| i == Some(channel)) else {
                    return;
                };
                let dest = &mut rgba[dst];
                if kind == ExrType::F16 {
                    for (px, b) in dest.iter_mut().zip(bytes.as_chunks::<2>().0) {
                        px[c] = f16::from_ne_bytes(*b).to_f32();
                    }
                } else {
                    for (px, b) in dest.iter_mut().zip(bytes.as_chunks::<4>().0) {
                        px[c] = float(kind, *b);
                    }
                }
            })?;
            for row in rows(meta, index, size) {
                for px in &mut rgba[row] {
                    *px = finite::floats(*px, true);
                }
            }
            Ok(())
        })
    });
    read.map_err(|e| MediaError::decode(path, e))?;
    Ok(data)
}

pub(super) fn decode(
    path: &Path,
    input: impl std::io::Read + std::io::Seek + Send,
    gpu: Option<&crate::MediaGpu>,
    mut data: Vec<u8>,
    full: bool,
) -> Result<DecodedExr, MediaError> {
    let reader = exr::block::read(input, false).map_err(|e| MediaError::decode(path, e))?;
    let headers = reader.headers();
    let (video, _) = super::exr_video(path, headers)?;
    let channels = gpu.map(|g| channels(path, headers, [video.width, video.height], g));
    let size = [video.width as usize, video.height as usize];
    let (part, ids) =
        root_rgba(headers).ok_or_else(|| MediaError::decode(path, "no flat image layer"))?;
    let request = FrameRequest {
        full_floats: full,
        ..FrameRequest::new(0)
    };
    let decoded = |format, data| CpuFrame {
        width: video.width,
        height: video.height,
        format,
        data,
        alpha: video.alpha,
        color: video.color.clone(),
        pixel_aspect: video.pixel_aspect,
    };
    if crate::compact::full_floats(&video, &request) && ids.iter().any(Option::is_some) {
        let data = read_full(reader, path, (part, ids), size, data)?;
        return Ok((decoded(PixelFormat::Rgba32Float, data), channels));
    }
    let zip = zip::supported(&headers[part], ids);
    let bytes = size[0] * size[1] * 8;
    if data.len() != bytes {
        // A sequence can change dimensions. Drop the old allocation first.
        drop(data);
        data = vec![0; bytes];
    }
    let rgba: &mut [[u8; 8]] = bytemuck::cast_slice_mut(&mut data);
    // Only the ZIP path proves that every pixel was overwritten. A
    // cropped part or a missing channel must never show an earlier frame.
    if !zip {
        let mut empty = [0u8; 8];
        if ids[3].is_none() {
            empty[6..].copy_from_slice(&f16::ONE.to_ne_bytes());
        }
        rgba.fill(empty);
    }
    if ids.iter().any(Option::is_some) {
        let chunks = reader
            .filter_chunks(false, |_, tile, block| {
                tile.is_largest_resolution_level() && block.layer == part
            })
            .map_err(|e| MediaError::decode(path, e))?;
        if zip {
            zip::read(chunks, rgba, size[0], part, ids[3].is_some())
        } else {
            unpack(chunks, size, |meta, block| {
                let index = block.index;
                if index.layer != part {
                    return Err(exr::error::Error::Invalid("unexpected EXR part".into()));
                }
                visit_lines(meta, block, size, |(_, channel), kind, dst, bytes| {
                    let Some(c) = ids.iter().position(|&i| i == Some(channel)) else {
                        return;
                    };
                    let dest = &mut rgba[dst];
                    let slot = c * 2..c * 2 + 2;
                    match kind {
                        ExrType::F16 => {
                            for (px, b) in dest.iter_mut().zip(bytes.as_chunks::<2>().0) {
                                px[slot.clone()].copy_from_slice(b);
                            }
                        }
                        kind => {
                            for (px, b) in dest.iter_mut().zip(bytes.as_chunks::<4>().0) {
                                let v = float(kind, *b);
                                px[slot.clone()].copy_from_slice(&finite::half(v).to_ne_bytes());
                            }
                        }
                    }
                })?;
                for row in rows(meta, index, size) {
                    finite::halves(&mut rgba[row]);
                }
                Ok(())
            })
        }
        .map_err(|e| MediaError::decode(path, e))?;
    }
    Ok((decoded(PixelFormat::Rgba16Float, data), channels))
}

#[test]
fn zip_half_rows_overwrite_reused_pixels_including_partial_blocks() {
    use exr::prelude::{
        Compression, Encoding, Image, Layer, LayerAttributes, SpecificChannels, Vec2,
        WritableImage as _,
    };
    use std::io::Cursor;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("half.exr");
    let size = (513, 517);
    let sample = |p: Vec2<usize>| {
        (
            f16::from_f32(p.0 as f32),
            f16::from_f32(-(p.1 as f32)),
            f16::from_f32((p.0 ^ p.1) as f32),
            f16::from_f32((p.1 % 8) as f32 / 8.),
        )
    };
    for (alpha, compression) in [(false, Compression::ZIP16), (true, Compression::ZIP1)] {
        let encoding = Encoding {
            compression,
            ..Encoding::SMALL_LOSSLESS
        };
        if alpha {
            let channels = SpecificChannels::rgba(sample);
            let layer = Layer::new(size, LayerAttributes::default(), encoding, channels);
            Image::from_layer(layer).write().to_file(&path).unwrap();
        } else {
            let channels = SpecificChannels::rgb(|p| {
                let (r, g, b, _) = sample(p);
                (r, g, b)
            });
            let layer = Layer::new(size, LayerAttributes::default(), encoding, channels);
            Image::from_layer(layer).write().to_file(&path).unwrap();
        }
        let bytes = std::fs::read(&path).unwrap();
        let old = vec![0xff; size.0 * size.1 * 8];
        let ptr = old.as_ptr();
        let (frame, _) = decode(&path, Cursor::new(&bytes), None, old, false).unwrap();
        assert_eq!(ptr, frame.data.as_ptr());
        for (i, pixel) in frame.data.as_chunks::<8>().0.iter().enumerate() {
            let (r, g, b, a) = sample(Vec2(i % size.0, i / size.0));
            let values = [r, g, b, if alpha { a } else { f16::ONE }];
            assert_eq!(pixel, bytemuck::bytes_of(&values));
        }
        let mut bad = bytes;
        bad.truncate(bad.len() - 1);
        assert!(decode(&path, Cursor::new(bad), None, frame.data, false).is_err());
    }
}

#[test]
fn parallel_blocks_preserve_half_and_float_rows_and_reject_bad_data() {
    use exr::prelude::{
        Encoding, Image, Layer, LayerAttributes, SpecificChannels, Vec2, WritableImage as _,
    };
    use std::io::Cursor;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sequence.exr");
    for encoding in [Encoding::SMALL_LOSSLESS, Encoding::FAST_LOSSLESS] {
        let channels = SpecificChannels::rgba(|pos: Vec2<usize>| {
            (
                f16::from_f32(pos.0 as f32),
                pos.1 as f32,
                f16::from_f32(-1.5),
                f16::from_f32(0.5),
            )
        });
        let layer = Layer::new((513, 517), LayerAttributes::default(), encoding, channels);
        Image::from_layer(layer).write().to_file(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let (frame, _) = decode(&path, Cursor::new(&bytes), None, Vec::new(), false).unwrap();
        for y in 0..517 {
            for x in [0, 16, 127, 512] {
                assert_eq!(frame.pixel_f32(x, y), [x as f32, y as f32, -1.5, 0.5]);
            }
        }
        assert!(
            decode(
                &path,
                Cursor::new(&bytes[..bytes.len() / 2]),
                None,
                Vec::new(),
                false
            )
            .is_err()
        );
    }
}

fn channels(
    path: &Path,
    headers: &[Header],
    size: [u32; 2],
    gpu: &crate::MediaGpu,
) -> Arc<FootageChannels> {
    let mut list = Vec::new();
    let mut sources = Vec::new();
    let mut attrs = BTreeMap::new();
    let mut prefixes = BTreeSet::new();
    for (part, h) in headers.iter().enumerate().filter(|(_, h)| !h.deep) {
        for (k, v) in h
            .shared_attributes
            .other
            .iter()
            .chain(&h.own_attributes.other)
        {
            let k = k.to_string();
            if k.starts_with("cryptomatte/")
                && let AttributeValue::Text(v) = v
            {
                attrs.insert(k, v.to_string());
            }
        }
        for (idx, ch) in h.channels.list.iter().enumerate() {
            if ch.sampling != exr::math::Vec2(1, 1) {
                continue;
            }
            // AE exposes the first part's own names. In later parts the part and
            // channel names are both significant, even if a writer repeats them.
            let name = match &h.own_attributes.layer_name {
                Some(part_name) if part > 0 => format!("{part_name}.{}", ch.name),
                _ => ch.name.to_string(),
            };
            if let Some((pass, component)) = name.rsplit_once('.')
                && (component.eq_ignore_ascii_case("r") || component.eq_ignore_ascii_case("red"))
                && let Some(prefix) = pass.strip_suffix("00")
            {
                prefixes.insert(prefix.to_owned());
            }
            let kind = match ch.sample_type {
                ExrType::F16 => ChannelKind::Half,
                ExrType::F32 => ChannelKind::Float,
                ExrType::U32 => ChannelKind::Uint,
            };
            list.push(Channel { name, kind });
            sources.push((part, idx));
        }
    }
    let info = Arc::new(ChannelInfo {
        crypto: crypto_layers(path, &attrs, &list, prefixes),
        channels: list,
        size,
    });
    let ctx = gpu.context().clone();
    let path = path.to_owned();
    Arc::new(FootageChannels::new(info.clone(), move |request| {
        let mut counts = [0u32; 2];
        let mut indices = BTreeMap::new();
        let ids: Vec<_> = request
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let sources: Vec<_> = ids.iter().map(|&i| sources[i]).collect();
        for &i in &ids {
            let kind = info.channels[i].kind;
            let n = &mut counts[usize::from(kind == ChannelKind::Half)];
            let slice = *n as i32;
            *n += 1;
            indices.insert(
                i,
                match kind {
                    ChannelKind::Half => 65536 + slice,
                    ChannelKind::Float => slice,
                    ChannelKind::Uint => -2 - slice,
                },
            );
        }
        if counts
            .iter()
            .any(|&n| n > ctx.device().limits().max_texture_array_layers)
        {
            return None;
        }
        let planes = read_header(&path)
            .and_then(|reader| read_planes(reader, &path, &sources, size.map(|x| x as usize)))
            .map_err(|e| tracing::warn!("EXR channel read failed: {e}"))
            .ok()?;
        let array = |format, layers: u32| {
            let [w, h] = if layers == 0 { [1, 1] } else { size };
            ctx.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("bae.media.exr_channels"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: layers.max(1),
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let words = array(wgpu::TextureFormat::R32Uint, counts[0]);
        let halves = array(wgpu::TextureFormat::R16Uint, counts[1]);
        let mut bytes = 0;
        for (&i, plane) in ids.iter().zip(planes) {
            let index = indices[&i];
            let (tex, slice) = if index >= 65536 {
                (&halves, index - 65536)
            } else if index < 0 {
                (&words, -2 - index)
            } else {
                (&words, index)
            };
            let mut region = transfer::TextureRegion::full(tex);
            region.origin.z = slice as u32;
            transfer::upload_texture(&ctx, tex, region, &plane).ok()?;
            bytes += plane.len() as u64;
            for group in &info.crypto {
                if group.ranks[0][0] == i as i32 && info.channels[i].kind == ChannelKind::Float {
                    group.dominant.get_or_init(|| {
                        plane
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|b| u32::from_ne_bytes(*b))
                            .collect()
                    });
                }
            }
        }
        let view = |tex: &wgpu::Texture| {
            tex.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        };
        Some(ChannelPlanes {
            words: view(&words),
            halves: view(&halves),
            bytes,
            indices,
        })
    }))
}

/// Build each rank table once at decode time, including optional sidecar manifests.
fn crypto_layers(
    path: &Path,
    attributes: &BTreeMap<String, String>,
    channels: &[Channel],
    mut prefixes: BTreeSet<String>,
) -> Vec<bae_gpu::channels::CryptoLayer> {
    let mut result = Vec::new();
    for (key, name) in attributes {
        let Some(root) = key.strip_suffix("/name") else {
            continue;
        };
        let Some(prefix) = prefixes
            .iter()
            .find(|s| *s == name || s.strip_suffix(name).is_some_and(|q| q.ends_with('.')))
            .cloned()
        else {
            continue;
        };
        let mut groups: BTreeMap<u8, [i32; 4]> = BTreeMap::new();
        for (index, channel) in channels.iter().enumerate() {
            let Some((pass, component)) = channel.name.rsplit_once('.') else {
                continue;
            };
            let Some(rank) = pass
                .strip_prefix(&prefix)
                .filter(|s| s.len() == 2)
                .and_then(|s| s.parse::<u8>().ok())
            else {
                continue;
            };
            let lane = match component.to_ascii_lowercase().as_str() {
                "r" | "red" => 0,
                "g" | "green" => 1,
                "b" | "blue" => 2,
                "a" | "alpha" => 3,
                _ => continue,
            };
            groups.entry(rank).or_insert([-1; 4])[lane] = index as i32;
        }
        let ranks = groups
            .into_values()
            .filter(|ids| ids[0] >= 0 && ids[1] >= 0)
            .collect::<Vec<_>>();
        if ranks.is_empty() {
            continue;
        }
        let sidecar = || {
            let filename = attributes.get(&format!("{root}/manif_file"))?;
            let base = path.parent()?.canonicalize().ok()?;
            let manifest = base.join(filename).canonicalize().ok()?;
            if !manifest.starts_with(&base) {
                return None;
            }
            std::fs::read_to_string(manifest).ok()
        };
        let manifest = attributes
            .get(&format!("{root}/manifest"))
            .cloned()
            .or_else(sidecar)
            .and_then(|s| serde_json::from_str::<BTreeMap<String, String>>(&s).ok())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(name, hex)| {
                let id = bae_model::effect::exr::encoded_id(u32::from_str_radix(&hex, 16).ok()?);
                Some((id, name))
            })
            .collect();
        // Two names can point at one pass: its table goes to the first.
        if !prefixes.remove(&prefix) {
            continue;
        };
        result.push(bae_gpu::channels::CryptoLayer {
            name: prefix,
            ranks,
            manifest,
            dominant: Default::default(),
        });
    }
    result.sort_by(|a, b| a.name.cmp(&b.name));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_share_the_published_layer_prefix() {
        let attrs = [("cryptomatte/1234567/name".into(), "Object".into())].into();
        for (repeated, expected) in [(false, 2), (true, 1)] {
            let mut channels = Vec::new();
            for index in 0..2 {
                let part = format!("Object{index:02}");
                for lane in ["R", "G", "B", "A"] {
                    let name = if repeated {
                        format!("{part}.{part}.{lane}")
                    } else {
                        format!("{part}.{lane}")
                    };
                    channels.push(Channel {
                        name,
                        kind: ChannelKind::Float,
                    });
                }
            }
            let prefix = if repeated {
                "Object00.Object"
            } else {
                "Object"
            };
            let groups = crypto_layers(
                Path::new("fixture.exr"),
                &attrs,
                &channels,
                [prefix.to_string()].into(),
            );
            assert_eq!(groups.len(), 1);
            assert_eq!(groups[0].name, prefix);
            assert_eq!(groups[0].ranks.len(), expected);
        }
    }
}
