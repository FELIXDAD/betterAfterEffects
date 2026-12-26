//! Windows: the icon and version information of `bai.exe`.

#[path = "../windows_resources.rs"]
mod windows_resources;

fn main() {
    windows_resources::link("bai", "BAI");
}
