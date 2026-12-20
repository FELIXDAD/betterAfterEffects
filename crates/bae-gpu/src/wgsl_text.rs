//! WGSL embedded without comments, indentation and blank lines.
//!
//! Shaders keep their comments in the source tree; the executable holds them
//! minified, made at compile time by const evaluation ([`wgsl!`](crate::wgsl),
//! [`wgsl_str!`](crate::wgsl_str)). Tokens and their order do not change, so the
//! module naga builds is the same; only line numbers in shader errors differ.
//! WGSL has no string literals, so `//` always starts a comment.

/// Line `start..` of `src`: its content without `//` comment and surrounding
/// whitespace (`a..b`) and where the next line starts.
const fn line(src: &[u8], start: usize) -> (usize, usize, usize) {
    let mut end = start;
    while end < src.len() && src[end] != b'\n' {
        end += 1;
    }
    let next = if end < src.len() { end + 1 } else { end };
    let mut cut = start;
    while cut < end && !(src[cut] == b'/' && cut + 1 < end && src[cut + 1] == b'/') {
        cut += 1;
    }
    let mut a = start;
    while a < cut && is_blank(src[a]) {
        a += 1;
    }
    let mut b = cut;
    while b > a && is_blank(src[b - 1]) {
        b -= 1;
    }
    (a, b, next)
}

const fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\r'
}

/// Length of [`minify`]'s output.
pub const fn minified_len(src: &[u8]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i < src.len() {
        let (a, b, next) = line(src, i);
        if b > a {
            n += b - a + 1;
        }
        i = next;
    }
    n
}

/// `src` without comments, indentation and blank lines (one line per line).
/// `N` must be [`minified_len`]`(src)`.
pub const fn minify<const N: usize>(src: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    let (mut i, mut o) = (0, 0);
    while i < src.len() {
        let (a, b, next) = line(src, i);
        if b > a {
            let mut k = a;
            while k < b {
                out[o] = src[k];
                o += 1;
                k += 1;
            }
            out[o] = b'\n';
            o += 1;
        }
        i = next;
    }
    out
}

/// [`minify`] at run time (tests, tools).
pub fn minify_text(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        let code = line.split_once("//").map_or(line, |(code, _)| code);
        let code = code.trim_matches([' ', '\t', '\r']);
        if !code.is_empty() {
            out.push_str(code);
            out.push('\n');
        }
    }
    out
}

/// A WGSL file (path as for `include_str!`, relative to the invoking file)
/// as a `&'static str` without comments, indentation and blank lines.
#[macro_export]
macro_rules! wgsl {
    ($($file:tt)+) => {{
        const SRC: &[u8] = include_bytes!($($file)+);
        const LEN: usize = $crate::wgsl_text::minified_len(SRC);
        const OUT: [u8; LEN] = $crate::wgsl_text::minify::<LEN>(SRC);
        const TEXT: &str = match ::core::str::from_utf8(&OUT) {
            Ok(text) => text,
            Err(_) => panic!("WGSL source is not UTF-8"),
        };
        TEXT
    }};
}

/// [`wgsl!`](crate::wgsl) of a constant `&str` (WGSL another crate exports).
#[macro_export]
macro_rules! wgsl_str {
    ($text:expr) => {{
        const SRC: &[u8] = $text.as_bytes();
        const LEN: usize = $crate::wgsl_text::minified_len(SRC);
        const OUT: [u8; LEN] = $crate::wgsl_text::minify::<LEN>(SRC);
        const TEXT: &str = match ::core::str::from_utf8(&OUT) {
            Ok(text) => text,
            Err(_) => panic!("WGSL source is not UTF-8"),
        };
        TEXT
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_indentation_and_blank_lines_go() {
        const SRC: &[u8] =
            b"// header\n  let a = 1; // note\n\n\tfn f() {}\r\n  // only\nlet b = a//x\n";
        const LEN: usize = minified_len(SRC);
        let out = minify::<LEN>(SRC);
        assert_eq!(&out, b"let a = 1;\nfn f() {}\nlet b = a\n");
        let text = std::str::from_utf8(SRC).unwrap();
        assert_eq!(minify_text(text).as_bytes(), &out);
        assert_eq!(wgsl_str!("  fn g() {} // c\n"), "fn g() {}\n");
    }
}
