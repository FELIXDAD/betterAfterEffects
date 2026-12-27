//! Shaders a crate keeps deflated in the program, a quarter of their size.
//!
//! Its build script packs the texts of `src/` (`build_pack.rs` in this crate), minified as
//! [`wgsl!`](crate::wgsl) does it, so what a device gets is the same text; a [`Pack`] inflates
//! them all at once, when the first is asked for; a [`Wgsl`] names one, where the text itself
//! would be needed much later or never.

use std::borrow::{Borrow, Cow};
use std::io::Read as _;
use std::sync::OnceLock;

/// What a build script packed.
pub struct Pack {
    deflated: &'static [u8],
    /// Each file as the length of its name, the name, its length and what is in it.
    all: OnceLock<Vec<u8>>,
}

impl Pack {
    pub const fn new(deflated: &'static [u8]) -> Self {
        let all = OnceLock::new();
        Self { deflated, all }
    }

    /// Each file with its name.
    pub fn files(&'static self) -> impl Iterator<Item = (&'static str, &'static [u8])> {
        fn part(rest: &mut &'static [u8]) -> &'static [u8] {
            let (length, more) = rest.split_first_chunk().expect("a length");
            let (part, more) = more.split_at(u32::from_le_bytes(*length) as usize);
            *rest = more;
            part
        }
        let mut rest: &'static [u8] = self.all.get_or_init(|| {
            let mut all = Vec::new();
            flate2::read::DeflateDecoder::new(self.deflated)
                .read_to_end(&mut all)
                .expect("a build script deflated them");
            all
        });
        std::iter::from_fn(move || {
            (!rest.is_empty()).then(|| {
                let name = std::str::from_utf8(part(&mut rest)).expect("a name");
                (name, part(&mut rest))
            })
        })
    }

    /// What is in the file `name`.
    pub fn file(&'static self, name: &str) -> &'static [u8] {
        let found = self.files().find(|(path, _)| *path == name);
        found.unwrap_or_else(|| panic!("no {name} is packed")).1
    }

    /// [`Self::file`] of a text.
    pub fn text(&'static self, name: &str) -> &'static str {
        std::str::from_utf8(self.file(name)).expect("a text")
    }
}

/// A shader: of a [`Pack`], by a path from the source file that names it (crates that pack
/// theirs have a `wgsl!` of their own for it), or the text itself.
///
/// The text is looked for each time it is asked for: when a kernel is built, not every frame.
#[derive(Clone, Copy, Debug)]
pub struct Wgsl(Kind);

#[derive(Clone, Copy)]
enum Kind {
    Packed(&'static Pack, &'static str, &'static str),
    Plain(&'static str),
}

impl std::fmt::Debug for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Packed(_, _, file) => f.write_str(file),
            Self::Plain(_) => f.write_str("WGSL"),
        }
    }
}

impl Wgsl {
    /// `from` is `file!()`.
    pub const fn packed(pack: &'static Pack, from: &'static str, file: &'static str) -> Self {
        Self(Kind::Packed(pack, from, file))
    }

    pub const fn plain(text: &'static str) -> Self {
        Self(Kind::Plain(text))
    }

    pub fn text(self) -> &'static str {
        match self.0 {
            Kind::Packed(pack, from, file) => pack.text(&name(from, file)),
            Kind::Plain(text) => text,
        }
    }

    /// `str::replace` of the text.
    pub fn replace(self, from: &str, to: &str) -> String {
        self.text().replace(from, to)
    }
}

/// (For `[Wgsl]::concat`.)
impl Borrow<str> for Wgsl {
    fn borrow(&self) -> &str {
        self.text()
    }
}

impl From<Wgsl> for String {
    fn from(wgsl: Wgsl) -> Self {
        wgsl.text().to_owned()
    }
}

impl From<Wgsl> for Cow<'static, str> {
    fn from(wgsl: Wgsl) -> Self {
        Self::Borrowed(wgsl.text())
    }
}

/// Where `file`, a path from the source file `from`, is in `src/`.
fn name(from: &str, file: &str) -> String {
    let from = from.replace('\\', "/");
    let within = from.rsplit_once("src/").map_or(&*from, |(_, path)| path);
    let mut parts: Vec<&str> = within.split('/').collect();
    parts.pop();
    for part in file.split('/') {
        match part {
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::name;

    #[test]
    fn a_shader_is_named_by_its_place_in_the_crate() {
        for (from, file, want) in [
            ("crates/a/src/x/mod.rs", "y.wgsl", "x/y.wgsl"),
            ("crates/a/src/x/z/mod.rs", "../../s/y.wgsl", "s/y.wgsl"),
            ("crates\\a\\src\\x\\mod.rs", "../y.wgsl", "y.wgsl"),
            ("src/lib.rs", "s/y.wgsl", "s/y.wgsl"),
        ] {
            assert_eq!(name(from, file), want);
        }
    }
}
