//! Packs the shaders (`src/packed.rs`).

#[path = "../bae-gpu/build_pack.rs"]
mod build_pack;

fn main() {
    let mut shaders = build_pack::Files::default();
    shaders.add_texts("src", build_pack::is_wgsl);
    shaders.write("shaders.deflate");
}
