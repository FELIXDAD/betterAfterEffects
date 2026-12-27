//! SMPTE ST 268 single-element, unsigned RGB and RGBA images.
//! The generic header is 1664 bytes. Numeric fields and pixel words use
//! the byte order indicated by the magic; channels stay in descriptor order.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::{Decoded, StillCodec, StillSource, expand_to_rgba, open_file, still_video};
use crate::{
    ColorInfo, ColorPrimaries, ColorRange, MatrixCoefficients, MediaError, MediaFormat,
    MediaSource, PixelAspect, PixelFormat, SampleType, TransferFunction, VideoInfo,
};

/// Uncompressed RGB and RGBA DPX, 8/16-bit or packed and filled 10/12-bit samples.
#[derive(Debug, Default, Clone, Copy)]
pub struct DpxFormat;

impl MediaFormat for DpxFormat {
    fn id(&self) -> &str {
        "dpx"
    }

    fn extensions(&self) -> &[&str] {
        &["dpx"]
    }

    fn sniff(&self, header: &[u8]) -> bool {
        header.starts_with(b"SDPX") || header.starts_with(b"XPDS")
    }

    fn is_image(&self) -> bool {
        true
    }

    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let mut file = open_file(path)?;
        let mut header = [0u8; 1664];
        file.read_exact(&mut header)
            .map_err(|e| MediaError::io(path, e))?;
        let big = match &header[..4] {
            b"SDPX" => true,
            b"XPDS" => false,
            _ => return Err(MediaError::decode(path, "invalid DPX signature")),
        };
        let short = |i: usize| word16(&header[i..], big);
        let long = |i: usize| word32(&header[i..], big);
        let (width, height) = (long(772), long(776));
        if matches!(width, 0 | u32::MAX) || matches!(height, 0 | u32::MAX) {
            return Err(MediaError::decode(path, "invalid DPX dimensions"));
        }
        let orientation = short(768);
        if orientation > 3 || short(770) != 1 || long(780) != 0 || short(806) != 0 {
            return Err(MediaError::Unsupported(
                "DPX requires one unsigned, uncompressed element in horizontal rows".into(),
            ));
        }
        let channels = match header[800] {
            50 => 3,
            51 => 4,
            other => return Err(MediaError::Unsupported(format!("DPX descriptor {other}"))),
        };
        let bits = header[803];
        let packing = short(804);
        let samples = u64::from(width) * channels;
        let bytes = match (bits, packing) {
            // Filling adds no bits to byte- or word-sized samples.
            (8, 0..=2) => samples,
            (10 | 12, 0) => (samples * u64::from(bits)).div_ceil(32) * 4,
            (10, 1 | 2) => samples.div_ceil(3) * 4,
            (12, 1 | 2) | (16, 0..=2) => samples * 2,
            _ => {
                return Err(MediaError::Unsupported(format!(
                    "DPX {bits}-bit packing {packing}"
                )));
            }
        }
        .next_multiple_of(4);
        let offset = match long(808) {
            0 | u32::MAX => long(4),
            offset => offset,
        };
        let padding = match long(812) {
            u32::MAX => 0,
            n => n,
        };
        let len = file
            .get_ref()
            .metadata()
            .map_err(|e| MediaError::io(path, e))?
            .len();
        let stride = bytes + u64::from(padding);
        if offset < header.len() as u32
            || offset == u32::MAX
            || len.saturating_sub(u64::from(offset)) / stride < u64::from(height)
        {
            return Err(MediaError::decode(
                path,
                "invalid DPX offset or truncated scanlines",
            ));
        }
        let mut video = still_video(width, height, bits, SampleType::UInt, self.id());
        if channels == 4 {
            // Descriptor 51 carries alpha but does not specify its association.
            super::set_still_alpha(&mut video, None);
        }
        let (num, den) = (long(1628), long(1632));
        if num != u32::MAX && den != u32::MAX {
            video.pixel_aspect = PixelAspect::new(num, den);
        }
        // Preserve code values; a film/log code is not a linear tag.
        video.color = ColorInfo {
            coded: false,
            transfer: match header[801] {
                2 => TransferFunction::Linear,
                6 => TransferFunction::Bt709,
                _ => TransferFunction::Unspecified,
            },
            primaries: match header[802] {
                6 => ColorPrimaries::Bt709,
                _ => ColorPrimaries::Unspecified,
            },
            matrix: MatrixCoefficients::Identity,
            range: ColorRange::Full,
            icc_profile: None,
        };
        let image = Image {
            big,
            orientation,
            channels: channels as usize,
            packing,
            offset,
            padding,
            row_bytes: bytes
                .try_into()
                .map_err(|_| MediaError::decode(path, "DPX scanline too large"))?,
        };
        Ok(Box::new(StillSource::new(
            path,
            self.id(),
            StillCodec::Dpx(image),
            video,
        )))
    }
}

fn word16(bytes: &[u8], big: bool) -> u16 {
    let word = [bytes[0], bytes[1]];
    if big {
        u16::from_be_bytes(word)
    } else {
        u16::from_le_bytes(word)
    }
}

fn word32(bytes: &[u8], big: bool) -> u32 {
    let word = [bytes[0], bytes[1], bytes[2], bytes[3]];
    if big {
        u32::from_be_bytes(word)
    } else {
        u32::from_le_bytes(word)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Image {
    big: bool,
    orientation: u16,
    channels: usize,
    packing: u16,
    offset: u32,
    padding: u32,
    row_bytes: usize,
}

impl Image {
    /// Packed samples begin at bit 0 and can cross a 32-bit boundary.
    /// Filled words hold three 10-bit samples or one 12-bit sample per
    /// halfword. Method A leaves spare bits at the low end, B at the high end.
    fn sample(&self, row: &[u8], index: usize, bits: u8) -> u16 {
        let value = match bits {
            10 | 12 if self.packing == 0 => {
                let bit = index * usize::from(bits);
                let offset = bit / 32 * 4;
                let shift = bit % 32;
                let mut sample = word32(&row[offset..], self.big) >> shift;
                if shift + usize::from(bits) > 32 {
                    sample |= word32(&row[offset + 4..], self.big) << (32 - shift);
                }
                sample & ((1 << bits) - 1)
            }
            10 => {
                let word = word32(&row[index / 3 * 4..], self.big);
                let shift = 20 - index % 3 * 10 + if self.packing == 1 { 2 } else { 0 };
                (word >> shift) & 1023
            }
            12 => {
                let word = word16(&row[index * 2..], self.big);
                u32::from(if self.packing == 1 {
                    word >> 4
                } else {
                    word & 4095
                })
            }
            _ => return word16(&row[index * 2..], self.big),
        };
        let max = (1u32 << bits) - 1;
        ((value * 65535 + max / 2) / max) as u16
    }

    pub(super) fn decode(&self, path: &Path, video: &VideoInfo) -> Result<Decoded, MediaError> {
        let mut file = open_file(path)?;
        file.seek(SeekFrom::Start(u64::from(self.offset)))
            .map_err(|e| MediaError::io(path, e))?;
        let (width, height) = (video.width as usize, video.height as usize);
        let (format, bpp) = if video.bit_depth == 8 {
            (PixelFormat::Rgba8, 4)
        } else {
            (PixelFormat::Rgba16, 8)
        };
        let size = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(bpp))
            .ok_or_else(|| MediaError::decode(path, "DPX frame too large"))?;
        let mut data = Vec::new();
        data.try_reserve_exact(size)
            .map_err(|e| MediaError::decode(path, e))?;
        data.resize(size, 0);
        let mut row = vec![0u8; self.row_bytes];
        for line in 0..height {
            file.read_exact(&mut row)
                .map_err(|e| MediaError::io(path, e))?;
            if self.padding != 0 {
                file.seek_relative(i64::from(self.padding))
                    .map_err(|e| MediaError::io(path, e))?;
            }
            let y = if self.orientation & 2 != 0 {
                height - 1 - line
            } else {
                line
            };
            let dst = &mut data[y * width * bpp..(y + 1) * width * bpp];
            for (x, pixel) in dst.chunks_exact_mut(bpp).enumerate() {
                let start = if self.orientation & 1 != 0 {
                    width - 1 - x
                } else {
                    x
                } * self.channels;
                if video.bit_depth == 8 {
                    pixel.copy_from_slice(&expand_to_rgba(self.channels, |i| row[start + i], 255));
                } else {
                    let rgba = expand_to_rgba(
                        self.channels,
                        |i| self.sample(&row, start + i, video.bit_depth),
                        u16::MAX,
                    );
                    pixel.copy_from_slice(rgba.map(u16::to_ne_bytes).as_flattened());
                }
            }
        }
        Ok((video.width, video.height, format, data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AlphaMode, FrameRate, FrameRequest, MediaFormats, MediaKind, OpenOptions};
    use std::fs;

    fn header(big: bool, depth: u8, packing: u16) -> Vec<u8> {
        let short = |v: u16| {
            if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let long = |v: u32| {
            if big {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let mut data = vec![0; 1664];
        data[..4].copy_from_slice(if big { b"SDPX" } else { b"XPDS" });
        data[4..8].copy_from_slice(&long(1664));
        data[770..772].copy_from_slice(&short(1));
        data[772..776].copy_from_slice(&long(1));
        data[776..780].copy_from_slice(&long(1));
        data[800..804].copy_from_slice(&[50, 2, 6, depth]);
        data[804..806].copy_from_slice(&short(packing));
        data[808..812].copy_from_slice(&long(u32::MAX));
        data[812..816].copy_from_slice(&long(u32::MAX));
        data
    }

    #[test]
    fn rgb10_sequence_preserves_low_bits_and_presentation_order() {
        let dir = tempfile::tempdir().unwrap();
        let formats = MediaFormats::builtin();
        for big in [true, false] {
            for method in [1, 2] {
                for (frame, r) in [(1, 1u32), (2, 2)] {
                    let mut data = header(big, 10, method);
                    let rgb = (r << 20) | (513 << 10) | 1023;
                    let word = if method == 1 {
                        (rgb << 2) | 3
                    } else {
                        rgb | 0xc0000000
                    };
                    let bytes = if big {
                        word.to_be_bytes()
                    } else {
                        word.to_le_bytes()
                    };
                    data.extend_from_slice(&bytes);
                    fs::write(dir.path().join(format!("plate {frame:04}.DPX")), data).unwrap();
                }
                let path = dir.path().join("plate 0002.DPX");
                let format = formats.find(&path).unwrap();
                assert!(format.is_image() && format.extensions().contains(&"dpx"));
                let mut source = formats
                    .open(&path, &OpenOptions::sequence(FrameRate::FPS_24))
                    .unwrap();
                let info = source.info();
                assert_eq!(info.kind, MediaKind::ImageSequence);
                let video = info.video.as_ref().unwrap();
                assert_eq!((video.frame_count, video.bit_depth), (Some(2), 10));
                assert_eq!(video.color.transfer, TransferFunction::Linear);
                for n in [1, 0, 1] {
                    let frame = source.decode_cpu(&FrameRequest::new(n)).unwrap();
                    assert_eq!(frame.format, PixelFormat::Rgba16);
                    let rgb = frame.pixel_f32(0, 0);
                    for (actual, expected) in
                        rgb.into_iter().zip([n as f32 + 1., 513., 1023., 1023.])
                    {
                        assert!((actual - expected / 1023.).abs() < 1. / 65535.);
                    }
                }
            }
        }
    }

    #[test]
    fn filled_bytes_and_words_preserve_samples_and_unlabeled_alpha() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image.dpx");
        for big in [false, true] {
            for depth in [8, 16] {
                for packing in 0..=2 {
                    for rgba in [false, true] {
                        let mut data = header(big, depth, packing);
                        if rgba {
                            data[800] = 51;
                        }
                        let samples = [0x1234u16, 0xabcd, 0xfedc, 0x4567];
                        for sample in &samples[..if rgba { 4 } else { 3 }] {
                            if depth == 8 {
                                data.push((sample >> 8) as u8);
                            } else if big {
                                data.extend(sample.to_be_bytes());
                            } else {
                                data.extend(sample.to_le_bytes());
                            }
                        }
                        data.resize(data.len().next_multiple_of(4), 0);
                        fs::write(&path, data).unwrap();
                        let mut source = DpxFormat.open(&path).unwrap();
                        let video = source.info().video.as_ref().unwrap();
                        assert_eq!(
                            (video.alpha_unlabeled, video.alpha.has_alpha()),
                            (rgba, rgba)
                        );
                        let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
                        let mut expected = samples.map(|v| {
                            if depth == 8 {
                                f32::from(v >> 8) / 255.
                            } else {
                                f32::from(v) / 65535.
                            }
                        });
                        if !rgba {
                            expected[3] = 1.;
                        }
                        assert_eq!(frame.pixel_f32(0, 0), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn rgba8_respects_element_offset_padding_and_bottom_up_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image.dpx");
        let mut data = header(false, 8, 0);
        data[768] = 2;
        data[776] = 2;
        data[800] = 51;
        data[808..812].copy_from_slice(&1668u32.to_le_bytes());
        data[812..816].copy_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(&[10, 20, 30, 0, 0, 0, 0, 0, 40, 50, 60, 128, 0, 0, 0, 0]);
        fs::write(&path, data).unwrap();
        let mut source = DpxFormat.open(&path).unwrap();
        let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
        assert!(source.info().video.as_ref().unwrap().alpha_unlabeled);
        assert_eq!(frame.alpha, AlphaMode::Straight);
        assert_eq!(frame.data, [40, 50, 60, 128, 10, 20, 30, 0]);
    }

    #[test]
    fn rgb12_and_rgb16_keep_precision_across_aligned_scanlines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plate.dpx");
        for (depth, packing, first) in [(12, 1, 0x801fu16), (12, 2, 0xf801), (16, 0, 0x8001)] {
            let mut bytes = header(true, depth, packing);
            bytes[779] = 2;
            for code in [first, 0] {
                bytes.extend_from_slice(&code.to_be_bytes());
                bytes.extend_from_slice(&[0, 0, 255, 255, 1, 2]);
            }
            fs::write(&path, bytes).unwrap();
            let mut source = DpxFormat.open(&path).unwrap();
            let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
            let expected = if depth == 12 {
                2049. / 4095.
            } else {
                32769. / 65535.
            };
            assert!((frame.pixel_f32(0, 0)[0] - expected).abs() < 1. / 65535.);
            assert_eq!(frame.pixel_f32(0, 1), [0., 0., 1., 1.]);
        }
    }

    #[test]
    fn packed_rgba_crosses_words_and_restarts_on_each_scanline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("packed.dpx");
        for depth in [10, 12] {
            let mut data = header(false, depth, 0);
            data[776] = 2;
            data[800] = 51;
            let max = (1u64 << depth) - 1;
            for alpha in [max, 1] {
                let rgba = 2 | (3 << depth) | (max << (2 * depth)) | (alpha << (3 * depth));
                data.extend_from_slice(&rgba.to_le_bytes());
            }
            fs::write(&path, data).unwrap();
            let mut source = DpxFormat.open(&path).unwrap();
            let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
            let unit = 1. / max as f32;
            for (y, alpha) in [(0, 1.), (1, unit)] {
                let rgba = frame.pixel_f32(0, y);
                for (actual, expected) in rgba.into_iter().zip([2. * unit, 3. * unit, 1., alpha]) {
                    assert!((actual - expected).abs() < 1. / 65535.);
                }
            }
        }
    }

    #[test]
    fn reject_truncation_invalid_dimensions_and_unsupported_encodings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image.dpx");
        let mut data = header(false, 10, 1);
        fs::write(&path, &data).unwrap();
        assert!(matches!(
            DpxFormat.open(&path),
            Err(MediaError::Decode { .. })
        ));
        data.extend_from_slice(&[0; 4]);
        for (field, value) in [(770, 2), (780, 1), (800, 100), (804, 3), (806, 1)] {
            let mut invalid = data.clone();
            invalid[field] = value;
            fs::write(&path, invalid).unwrap();
            assert!(matches!(
                DpxFormat.open(&path),
                Err(MediaError::Unsupported(_))
            ));
        }
        data[772..780].fill(0xfe);
        fs::write(&path, data).unwrap();
        assert!(matches!(
            DpxFormat.open(&path),
            Err(MediaError::Decode { .. })
        ));
    }
}
