//! The shaders of `src/`, deflated by `build.rs`: inflated in one piece when the first is
//! asked for.

pub(crate) static ALL: bae_gpu::Pack =
    bae_gpu::Pack::new(include_bytes!(concat!(env!("OUT_DIR"), "/shaders.deflate")));

/// The shader in a file (path as for `include_str!`), a [`bae_gpu::Wgsl`].
macro_rules! wgsl {
    ($file:literal) => {{
        // It is there.
        const _: &[u8] = include_bytes!($file);
        bae_gpu::Wgsl::packed(&$crate::packed::ALL, file!(), $file)
    }};
}
pub(crate) use wgsl;
