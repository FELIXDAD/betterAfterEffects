//! Illustrator ends the lines of its data with CR on a Mac and with CR LF on Windows. What a test
//! reads is read with each, and with LF: it is the same.

use bae_interop_ai::Copied;

/// The library's, for `data` with lines that end in any way (a checkout can change them, too).
pub fn read_native(data: &[u8]) -> Result<Copied, String> {
    let [mac, windows, other] = [&b"\r"[..], b"\r\n", b"\n"].map(|end| {
        let read = bae_interop_ai::read_native(&with_ends(data, end));
        let shown = format!("{read:?}");
        (read, shown)
    });
    assert!(
        mac.1 == windows.1,
        "{}\n\nwith CR LF:\n{}",
        mac.1,
        windows.1
    );
    assert!(mac.1 == other.1, "{}\n\nwith LF:\n{}", mac.1, other.1);
    mac.0
}

fn find(data: &[u8], what: &[u8]) -> Option<usize> {
    data.windows(what.len()).position(|w| w == what)
}

/// `data` with `end` after each line. The pixels of images stay as they are, and around them is what
/// Illustrator has on that system: on Windows LF alone after `XI`, which the length counts as two,
/// and nothing after the pixels.
fn with_ends(data: &[u8], end: &[u8]) -> Vec<u8> {
    let windows = end == b"\r\n";
    let mut out = Vec::new();
    let mut rest = data;
    while let Some(at) = find(rest, b"%%BeginData: ") {
        lines(&rest[..at], end, &mut out);
        rest = &rest[at + 13..];
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        let length: usize = std::str::from_utf8(&rest[..digits])
            .unwrap()
            .parse()
            .unwrap();
        let operator = find(rest, b"XI").unwrap();
        out.extend(format!("%%BeginData: {}", length + usize::from(windows)).bytes());
        lines(&rest[digits..operator], end, &mut out);
        out.extend(b"XI");
        out.push(if windows { b'\n' } else { end[0] });
        let close = operator + find(&rest[operator..], b"%%EndData").unwrap();
        let read = &rest[operator + 3..close];
        let comment = read.ends_with(b"%_");
        let read = read.strip_suffix(b"%_").unwrap_or(read);
        let pixels = [&b"\r\n"[..], b"\r", b"\n"]
            .iter()
            .find_map(|end| read.strip_suffix(*end));
        out.extend(pixels.unwrap_or(read));
        if pixels.is_some() && (comment || !windows) {
            out.extend(end);
        }
        if comment {
            out.extend(b"%_");
        }
        rest = &rest[close..];
    }
    lines(rest, end, &mut out);
    out
}

fn lines(text: &[u8], end: &[u8], out: &mut Vec<u8>) {
    let mut rest = text;
    while let Some(at) = rest.iter().position(|b| matches!(b, b'\r' | b'\n')) {
        out.extend(&rest[..at]);
        out.extend(end);
        let two = rest[at..].starts_with(b"\r\n");
        rest = &rest[at + 1 + usize::from(two)..];
    }
    out.extend(rest);
}
