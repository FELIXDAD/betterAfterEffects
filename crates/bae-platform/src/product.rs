//! Which of the programs made of these crates runs: BAE, or one of its packs
//! opened on its own (docs/packs.md).

use std::sync::OnceLock;

/// One of the programs made of these crates. They open the same projects and
/// differ in what they are called and which workspaces they have.
#[derive(Debug, PartialEq, Eq)]
pub struct Product {
    /// Shown to users; also the name of its folders ([`crate::AppDirs`]).
    pub name: &'static str,
    /// Executable / CLI name.
    pub binary: &'static str,
    /// The line under its name in `--help`.
    pub about: &'static str,
    /// The workspace it shows the first time.
    pub workspace: &'static str,
    /// Extension of the projects it makes. It opens the others' as well: they are the
    /// same files.
    pub extension: &'static str,
}

/// Motion graphics and compositing.
pub static BAE: Product = Product {
    name: "BAE",
    binary: "bae",
    about: "BAE — GPU-first motion graphics and compositing",
    workspace: "motion",
    extension: "bae",
};

/// Drawing: the pack BAI on its own.
pub static BAI: Product = Product {
    name: "BAI",
    binary: "bai",
    about: "BAI — GPU-first vector drawing",
    workspace: "draw",
    extension: "bai",
};

/// Editing: the pack BPR on its own.
pub static BPR: Product = Product {
    name: "BPR",
    binary: "bpr",
    about: "BPR — GPU-first video editing",
    workspace: "edit",
    extension: "bpr",
};

/// Photos and painting: the pack BPS on its own.
pub static BPS: Product = Product {
    name: "BPS",
    binary: "bps",
    about: "BPS — GPU-first painting and photo editing",
    workspace: "photo",
    extension: "bps",
};

/// All of them.
pub static PRODUCTS: &[&Product] = &[&BAE, &BAI, &BPR, &BPS];

/// The day this program was packed for people to try, `2026-12-27`: a pack that is not released
/// yet (`cargo xtask dist --trial`, docs/packs.md). It keeps to itself: its folders are its own,
/// and projects of the other programs are opened as copies.
pub fn trial() -> Option<&'static str> {
    option_env!("BAE_TRIAL").filter(|day| !day.is_empty())
}

static CURRENT: OnceLock<&'static Product> = OnceLock::new();

/// The program that runs; BAE when nothing said so (tests, helper programs).
pub fn product() -> &'static Product {
    CURRENT.get().copied().unwrap_or(&BAE)
}

/// Says which program this process is, before anything asks for its folders.
/// The first call counts.
pub fn set_product(product: &'static Product) {
    let _ = CURRENT.set(product);
}
