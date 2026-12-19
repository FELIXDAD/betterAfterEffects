//! `ae:` attribute names (`docs/interop/bae-interchange.md` §4.8): an AE
//! matchName path, each segment encoded reversibly into the characters
//! bae-model allows in attribute names.
//!
//! ```text
//! ADBE Transform Group / ADBE Position_0  <->  ae:ADBE_Transform_Group:ADBE_Position-5F0
//! ```
//!
//! ASCII letters and digits stay, a space becomes `_`, `-` becomes `--`, other
//! ASCII characters `-` + two upper-case hex digits, other characters `-u` +
//! four hex digits per UTF-16 unit. The k-th (k ≥ 2) repeat of a matchName in
//! the same group gets `-n<k>` at the end of its segment.

/// Prefix of AE attribute names.
pub const PREFIX: &str = "ae:";

/// One segment of a matchName path: the matchName and which repeat of it in
/// its group (1 = the first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub match_name: String,
    pub occurrence: u32,
}

impl Segment {
    pub fn new(match_name: impl Into<String>) -> Self {
        Segment {
            match_name: match_name.into(),
            occurrence: 1,
        }
    }
}

/// Encodes one matchName (occurrence 1).
pub fn encode_segment(match_name: &str) -> String {
    let mut out = String::with_capacity(match_name.len());
    push_segment(&mut out, match_name);
    out
}

/// [`encode_segment`] onto the end of `out`.
fn push_segment(out: &mut String, match_name: &str) {
    use std::fmt::Write;
    for c in match_name.chars() {
        match c {
            c if c.is_ascii_alphanumeric() => out.push(c),
            ' ' => out.push('_'),
            '-' => out.push_str("--"),
            c if c.is_ascii() => {
                let _ = write!(out, "-{:02X}", c as u32);
            }
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "-u{unit:04X}");
                }
            }
        }
    }
}

/// The `ae:` name of a matchName path.
pub fn encode(path: &[Segment]) -> String {
    use std::fmt::Write;
    let mut out = String::from(PREFIX);
    for (i, s) in path.iter().enumerate() {
        if i > 0 {
            out.push(':');
        }
        push_segment(&mut out, &s.match_name);
        if s.occurrence >= 2 {
            let _ = write!(out, "-n{}", s.occurrence);
        }
    }
    out
}

/// [`encode`] for a path of first occurrences.
pub fn encode_names(path: &[&str]) -> String {
    let len = path.iter().map(|m| m.len() + 1).sum::<usize>();
    let mut out = String::with_capacity(PREFIX.len() + len);
    out.push_str(PREFIX);
    for (i, m) in path.iter().enumerate() {
        if i > 0 {
            out.push(':');
        }
        push_segment(&mut out, m);
    }
    out
}

/// Decodes one encoded segment; `None` when it is not a valid encoding.
pub fn decode_segment(text: &str) -> Option<Segment> {
    // Most matchNames: letters, digits and spaces.
    if text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Some(Segment {
            match_name: text.replace('_', " "),
            occurrence: 1,
        });
    }
    let bytes = text.as_bytes();
    let mut units: Vec<u16> = Vec::with_capacity(text.len());
    let mut occurrence = 1;
    let mut i = 0;
    let hex = |s: &[u8]| -> Option<u32> {
        let s = std::str::from_utf8(s).ok()?;
        // Upper-case only: the encoding is canonical.
        if !s
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
        {
            return None;
        }
        u32::from_str_radix(s, 16).ok()
    };
    while i < bytes.len() {
        match bytes[i] {
            b if b.is_ascii_alphanumeric() => {
                units.push(u16::from(b));
                i += 1;
            }
            b'_' => {
                units.push(u16::from(b' '));
                i += 1;
            }
            b'-' => match bytes.get(i + 1)? {
                b'-' => {
                    units.push(u16::from(b'-'));
                    i += 2;
                }
                b'u' => {
                    units.push(hex(bytes.get(i + 2..i + 6)?)? as u16);
                    i += 6;
                }
                b'n' => {
                    let digits = &text[i + 2..];
                    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                        return None;
                    }
                    occurrence = digits.parse().ok().filter(|k| *k >= 2)?;
                    break;
                }
                _ => {
                    let c = hex(bytes.get(i + 1..i + 3)?)?;
                    units.push(c as u16);
                    i += 3;
                }
            },
            _ => return None,
        }
    }
    Some(Segment {
        match_name: String::from_utf16(&units).ok()?,
        occurrence,
    })
}

/// The matchName path of an `ae:` attribute name; `None` for other names
/// and invalid encodings.
pub fn decode(attr: &str) -> Option<Vec<Segment>> {
    let rest = attr.strip_prefix(PREFIX)?;
    rest.split(':').map(decode_segment).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The examples of §4.8, both ways.
    #[test]
    fn spec_examples_round_trip() {
        let cases: &[(&[&str], &str)] = &[
            (
                &["ADBE Transform Group", "ADBE Position"],
                "ae:ADBE_Transform_Group:ADBE_Position",
            ),
            (
                &["ADBE Transform Group", "ADBE Position_0"],
                "ae:ADBE_Transform_Group:ADBE_Position-5F0",
            ),
            (
                &[
                    "ADBE Text Properties",
                    "ADBE Text Path Options",
                    "ADBE Text Path",
                ],
                "ae:ADBE_Text_Properties:ADBE_Text_Path_Options:ADBE_Text_Path",
            ),
            (
                &["ADBE Gaussian Blur 2-0001"],
                "ae:ADBE_Gaussian_Blur_2--0001",
            ),
            (&["Pseudo/abc-0001"], "ae:Pseudo-2Fabc--0001"),
        ];
        for (path, name) in cases {
            assert_eq!(encode_names(path), *name);
            let back: Vec<String> = decode(name)
                .unwrap()
                .into_iter()
                .map(|s| s.match_name)
                .collect();
            assert_eq!(back, *path);
        }
    }

    #[test]
    fn non_ascii_and_repeats() {
        let path = [
            Segment::new("ADBE Layer Styles"),
            Segment {
                match_name: "描边 😀".into(),
                occurrence: 3,
            },
        ];
        let name = encode(&path);
        assert_eq!(name, "ae:ADBE_Layer_Styles:-u63CF-u8FB9_-uD83D-uDE00-n3");
        assert_eq!(decode(&name).unwrap(), path);
    }

    #[test]
    fn invalid_encodings_are_rejected() {
        for bad in [
            "transform:position",
            "ae:a-zz",
            "ae:a-5f",
            "ae:a-n1",
            "ae:a-n",
            "ae:a.b",
            "ae:a-u12",
        ] {
            assert!(decode(bad).is_none(), "{bad}");
        }
    }
}
