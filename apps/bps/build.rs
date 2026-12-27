//! Windows: the icon and version information of `bps.exe`.

#[path = "../windows_resources.rs"]
mod windows_resources;

fn main() {
    windows_resources::link("bps", "BPS");
}
