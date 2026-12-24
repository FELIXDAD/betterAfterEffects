//! Packs the shaders (`src/packed.rs`).
#[path = "../bae-gpu/build_pack.rs"]
mod build_pack;

fn main() {
    let mut all = build_pack::Files::default();
    all.add_texts("src", build_pack::is_wgsl);
    all.write("shaders.deflate");
}
