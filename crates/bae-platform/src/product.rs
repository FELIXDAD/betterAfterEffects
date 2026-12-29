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
    /// It reads the plug-ins of After Effects when it starts, and draws their effects. One whose
    /// documents have none of these does not: hundreds of them take a while, and some show a
    /// window of their own when they are read. What a project has of them stays as it is, and
    /// [`NO_AE_PLUG_INS`] is said.
    pub ae_plug_ins: bool,
}

/// Said of effects that [`Product::ae_plug_ins`] leaves out: nothing is missing on this computer.
pub const NO_AE_PLUG_INS: &str =
    "This program does not load After Effects plug-ins. Open the project in BAE.";

/// Motion graphics and compositing.
pub static BAE: Product = Product {
    name: "BAE",
    binary: "bae",
    about: "BAE — GPU-first motion graphics and compositing",
    workspace: "motion",
    extension: "bae",
    ae_plug_ins: true,
};

/// Drawing: the pack BAI on its own.
pub static BAI: Product = Product {
    name: "BAI",
    binary: "bai",
    about: "BAI — GPU-first vector drawing",
    workspace: "draw",
    extension: "bai",
    ae_plug_ins: false,
};

/// Editing: the pack BPR on its own.
pub static BPR: Product = Product {
    name: "BPR",
    binary: "bpr",
    about: "BPR — GPU-first video editing",
    workspace: "edit",
    extension: "bpr",
    ae_plug_ins: true,
};

/// Photos and painting: the pack BPS on its own.
pub static BPS: Product = Product {
    name: "BPS",
    binary: "bps",
    about: "BPS — GPU-first painting and photo editing",
    workspace: "photo",
    extension: "bps",
    ae_plug_ins: false,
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
