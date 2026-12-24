//! The built-in effect packages (`packages/`) and Lumetri's larger tables. `build.rs` packs
//! them: the executable has them deflated in one piece, a sixth of their size, and inflates
//! that once, when the first package is registered.

use std::io::Read as _;
use std::sync::LazyLock;

/// Each file as the length of its name, the name, its length and what is in it.
static ALL: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let packed = include_bytes!(concat!(env!("OUT_DIR"), "/packed.deflate"));
    let mut all = Vec::new();
    flate2::read::DeflateDecoder::new(&packed[..])
        .read_to_end(&mut all)
        .expect("build.rs deflates them");
    all
});

/// What is in the packed file `name`: a path in `packages/`, or a table's file name.
pub(crate) fn file(name: &str) -> &'static [u8] {
    fn part(rest: &mut &'static [u8]) -> &'static [u8] {
        let (length, more) = rest.split_first_chunk().expect("a length");
        let (part, more) = more.split_at(u32::from_le_bytes(*length) as usize);
        *rest = more;
        part
    }
    let mut rest: &'static [u8] = &ALL;
    while !rest.is_empty() {
        let (path, content) = (part(&mut rest), part(&mut rest));
        if path == name.as_bytes() {
            return content;
        }
    }
    panic!("bae-effects: build.rs packed no {name}")
}

/// [`file`] of a text.
pub(crate) fn text(name: &str) -> &'static str {
    std::str::from_utf8(file(name)).expect("a text")
}
