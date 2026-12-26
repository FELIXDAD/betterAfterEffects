//! Windows: the icon and version information of `bpr.exe`.

#[path = "../windows_resources.rs"]
mod windows_resources;

fn main() {
    windows_resources::link("bpr", "BPR");
}
