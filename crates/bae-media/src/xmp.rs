//! A media file's embedded XMP metadata packet (Adobe's metadata: AE writes
//! comp markers into it with Output Module ▸ Include Source XMP Metadata,
//! Premiere and Media Encoder their sequence markers).

use std::io::Read;
use std::path::Path;

/// How far into a file without a movie atom a packet is looked for (PNG,
/// JPEG, TIFF and PSD keep it near the start).
const SCAN_BYTES: u64 = 4 << 20;

/// The file's XMP packet (`<x:xmpmeta …>…</x:xmpmeta>`): a QuickTime or MP4
/// movie's `moov/udta/XMP_`, else the first packet in the file's first 4 MiB.
pub fn packet(path: &Path) -> Option<String> {
    if let Some(moov) = crate::mp4::read_moov(path) {
        let xmp = crate::mp4::find_path(&moov, &[b"udta", b"XMP_"])?;
        return enclosed(xmp);
    }
    let mut head = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(SCAN_BYTES)
        .read_to_end(&mut head)
        .ok()?;
    enclosed(&head)
}

/// The `<x:xmpmeta>` element in `bytes`, as text.
fn enclosed(bytes: &[u8]) -> Option<String> {
    const OPEN: &[u8] = b"<x:xmpmeta";
    const CLOSE: &[u8] = b"</x:xmpmeta>";
    let start = bytes.windows(OPEN.len()).position(|w| w == OPEN)?;
    let end = bytes[start..]
        .windows(CLOSE.len())
        .position(|w| w == CLOSE)?
        + start
        + CLOSE.len();
    String::from_utf8(bytes[start..end].to_vec()).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_packet_in_any_bytes() {
        let bytes = b"\x89PNG....iTXtXML:com.adobe.xmp\0<?xpacket begin?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><a/></x:xmpmeta><?xpacket end?>";
        assert_eq!(
            super::enclosed(bytes).as_deref(),
            Some("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><a/></x:xmpmeta>")
        );
        assert_eq!(super::enclosed(b"no packet"), None);
    }
}
