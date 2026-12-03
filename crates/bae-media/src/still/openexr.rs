//! Read beauty and auxiliary channels from the flat parts that contain them.
use super::*;
use bae_gpu::{
    channels::{Channel, ChannelInfo, ChannelKind, ChannelPlanes, FootageChannels},
    transfer, wgpu,
};
use exr::{
    block::reader::ChunksReader,
    meta::{attribute::SampleType as ExrType, header::Header},
    prelude::AttributeValue,
};
use std::collections::BTreeMap;
use std::collections::BTreeSet;

type DecodedExr = (CpuFrame, Option<Arc<FootageChannels>>);

/// Select RGB from an unqualified, dotted-pass or multipart image. Both the
/// header probe and the pixel reader must select exactly the same pass.
pub(super) fn beauty_group<'a>(
    part: Option<&exr::prelude::Text>,
    names: impl Iterator<Item = &'a exr::prelude::Text>,
) -> Option<(u8, [Option<usize>; 4])> {
    let names: Vec<_> = names.map(|n| n.to_string().to_ascii_lowercase()).collect();
    let part = part
        .map(ToString::to_string)
        .unwrap_or_default()
        .to_ascii_lowercase();
    names
        .iter()
        .filter_map(|name| {
            let (prefix, component) = name.rsplit_once('.').unwrap_or(("", name));
            if component != "r" {
                return None;
            }
            let ids = ["r", "g", "b", "a"].map(|c| {
                let key = if prefix.is_empty() {
                    c.to_owned()
                } else {
                    format!("{prefix}.{c}")
                };
                names.iter().position(|n| n == &key)
            });
            if ids[..3].contains(&None) {
                return None;
            }
            let group = format!("{part}.{prefix}");
            let rank = if group.contains("crypto") {
                3
            } else if group.split('.').any(|p| matches!(p, "beauty" | "combined")) {
                0
            } else if prefix.is_empty() {
                1
            } else {
                2
            };
            Some((rank, ids))
        })
        .min_by_key(|g| g.0)
}

type Source = (usize, usize);

/// Read just the chunks containing the requested channels. Copy complete scanline
/// spans, keeping float ID words intact and clipping each part to the display window.
fn read_planes(
    path: &Path,
    sources: &[Source],
    size: [usize; 2],
) -> Result<Vec<Vec<u8>>, MediaError> {
    let reader =
        exr::block::read(open_file(path)?, false).map_err(|e| MediaError::decode(path, e))?;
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
            r.decompress_sequential(false, |meta, block| {
                let h = &meta.headers[block.index.layer];
                let display = h.shared_attributes.display_window;
                for line in block.lines(&h.channels) {
                    let loc = line.location;
                    let Some(&(index, stride)) = destinations.get(&(loc.layer, loc.channel)) else {
                        continue;
                    };
                    let x = i64::from(h.own_attributes.layer_position.0)
                        - i64::from(display.position.0)
                        + loc.position.0 as i64;
                    let y = i64::from(h.own_attributes.layer_position.1)
                        - i64::from(display.position.1)
                        + loc.position.1 as i64;
                    let left = x.max(0);
                    let right = (x + loc.sample_count as i64).min(size[0] as i64);
                    if y < 0 || y >= size[1] as i64 || left >= right {
                        continue;
                    }
                    let dst = (y as usize * size[0] + left as usize) * stride;
                    let start = (left - x) as usize * stride;
                    let len = (right - left) as usize * stride;
                    planes[index][dst..dst + len].copy_from_slice(&line.value[start..start + len]);
                }
                Ok(())
            })
        })
        .map_err(|e| MediaError::decode(path, e))?;
    Ok(planes)
}

pub(super) fn decode(
    path: &Path,
    video: &VideoInfo,
    gpu: Option<&crate::MediaGpu>,
    root_rgba: bool,
) -> Result<DecodedExr, MediaError> {
    let meta = exr::meta::MetaData::read_from_file(path, false)
        .map_err(|e| MediaError::decode(path, e))?;
    let headers = &meta.headers;
    let size = [video.width as usize, video.height as usize];
    let mut rgba = vec![
        f16::ZERO;
        size[0]
            .checked_mul(size[1])
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| MediaError::decode(path, "display window too large"))?
    ];
    let beauty = if root_rgba {
        let h = &headers[0];
        Some((
            0,
            0,
            ["R", "G", "B", "A"].map(|name| h.channels.list.iter().position(|ch| ch.name.eq(name))),
        ))
    } else {
        headers
            .iter()
            .enumerate()
            .filter(|(_, h)| !h.deep)
            .filter_map(|(i, h)| {
                beauty_group(
                    h.own_attributes.layer_name.as_ref(),
                    h.channels.list.iter().map(|c| &c.name),
                )
                .map(|(rank, ids)| (rank, i, ids))
            })
            .min_by_key(|g| g.0)
    };
    if let Some((_, part, ids)) = beauty {
        let sources: Vec<_> = ids.iter().flatten().map(|&idx| (part, idx)).collect();
        let planes = read_planes(path, &sources, size)?;
        if ids[3].is_none() {
            for a in rgba.iter_mut().skip(3).step_by(4) {
                *a = f16::ONE;
            }
        }
        for ((c, idx), plane) in ids
            .iter()
            .enumerate()
            .filter_map(|(c, idx)| Some((c, (*idx)?)))
            .zip(planes)
        {
            let kind = headers[part].channels.list[idx].sample_type;
            let dest = rgba.iter_mut().skip(c).step_by(4);
            match kind {
                ExrType::F16 => {
                    for (out, b) in dest.zip(plane.as_chunks::<2>().0) {
                        *out = f16::from_bits(u16::from_ne_bytes(*b));
                    }
                }
                ExrType::F32 => {
                    for (out, b) in dest.zip(plane.as_chunks::<4>().0) {
                        *out = f16::from_f32(f32::from_ne_bytes(*b));
                    }
                }
                ExrType::U32 => {
                    for (out, b) in dest.zip(plane.as_chunks::<4>().0) {
                        *out = f16::from_f32(u32::from_ne_bytes(*b) as f32);
                    }
                }
            }
        }
    }
    let channels = gpu.and_then(|g| channels(path, headers, [video.width, video.height], g));
    Ok((
        CpuFrame {
            width: video.width,
            height: video.height,
            format: PixelFormat::Rgba16Float,
            data: bytemuck::cast_slice(&rgba).to_vec(),
            alpha: video.alpha,
            color: video.color.clone(),
            pixel_aspect: video.pixel_aspect,
        },
        channels,
    ))
}

fn channels(
    path: &Path,
    headers: &[Header],
    size: [u32; 2],
    gpu: &crate::MediaGpu,
) -> Option<Arc<FootageChannels>> {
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
    Some(Arc::new(FootageChannels::new(
        info.clone(),
        move |request| {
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
            let planes = read_planes(&path, &sources, size.map(|x| x as usize))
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
                    if group.ranks[0][0] == i as i32 && info.channels[i].kind == ChannelKind::Float
                    {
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
        },
    )))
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
