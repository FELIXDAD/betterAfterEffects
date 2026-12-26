//! Radiance RGBE environment pictures. Preserve linear values above white.

use super::*;
use image::{ImageDecoder, codecs::hdr::HdrDecoder};
use std::io::BufRead;

#[derive(Debug, Default, Clone, Copy)]
pub struct HdrFormat;

fn decoder(path: &Path) -> Result<HdrDecoder<BufReader<File>>, MediaError> {
    let mut file = open_file(path)?;
    let header = file.fill_buf().map_err(|e| MediaError::io(path, e))?;
    let legacy = header.starts_with(b"#?RGBE");
    let image =
        HdrDecoder::with_strictness(file, !legacy).map_err(|e| MediaError::decode(path, e))?;
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 || image.total_bytes() > 2 << 30 {
        return Err(MediaError::decode(
            path,
            "invalid or oversized Radiance image",
        ));
    }
    Ok(image)
}

impl MediaFormat for HdrFormat {
    fn id(&self) -> &str {
        "hdr"
    }
    fn extensions(&self) -> &[&str] {
        &["hdr"]
    }
    fn sniff(&self, header: &[u8]) -> bool {
        header.starts_with(b"#?RADIANCE") || header.starts_with(b"#?RGBE")
    }
    fn is_image(&self) -> bool {
        true
    }
    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let (width, height) = decoder(path)?.dimensions();
        let mut video = still_video(width, height, 32, SampleType::Float, "hdr/rgbe");
        video.color = ColorInfo::linear_bt709();
        Ok(Box::new(StillSource::new(
            path,
            self.id(),
            StillCodec::Hdr,
            video,
        )))
    }
}

pub(super) fn decode(path: &Path, full: bool) -> Result<Decoded, MediaError> {
    let image = decoder(path)?;
    let (w, h) = image.dimensions();
    let mut bytes = vec![0u8; image.total_bytes() as usize];
    image
        .read_image(&mut bytes)
        .map_err(|e| MediaError::decode(path, e))?;
    if full {
        let pixels = bytes.as_chunks::<12>().0;
        let rgba = pixels.iter().flat_map(|rgb| {
            let mut pixel = [0; 16];
            pixel[..12].copy_from_slice(rgb);
            pixel[12..].copy_from_slice(&1_f32.to_ne_bytes());
            pixel
        });
        return Ok((w, h, PixelFormat::Rgba32Float, rgba.collect()));
    }
    // Compact in place. Each input pixel occupies twelve bytes, each output eight.
    for i in 0..w as usize * h as usize {
        let [r, g, b] = bytemuck::pod_read_unaligned::<[f32; 3]>(&bytes[i * 12..i * 12 + 12]);
        let rgba = [r, g, b, 1.0].map(|c| f16::from_f32(c.min(65504.)).to_bits());
        bytes[i * 8..i * 8 + 8].copy_from_slice(bytemuck::bytes_of(&rgba));
    }
    bytes.truncate(w as usize * h as usize * 8);
    Ok((w, h, PixelFormat::Rgba16Float, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgbe_environment_preserves_highlights() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("studio.hdr");
        for signature in ["#?RADIANCE", "#?RGBE"] {
            let mut file =
                format!("{signature}\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 8\n").into_bytes();
            file.extend([2, 2, 0, 8, 136, 128, 136, 64, 136, 32, 136, 132]);
            assert!(HdrFormat.sniff(&file));
            std::fs::write(&path, file).unwrap();
            let mut source = HdrFormat.open(&path).unwrap();
            let frame = source.decode_cpu(&FrameRequest::new(0)).unwrap();
            assert_eq!(frame.format, PixelFormat::Rgba16Float);
            assert_eq!(frame.color, ColorInfo::linear_bt709());
            assert_eq!(frame.pixel_f32(7, 0), [8., 4., 2., 1.]);
        }
    }
}
