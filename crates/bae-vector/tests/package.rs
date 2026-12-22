//! By itself: a crash in it is no other test's (Vello's pipelines, drawn with on
//! WARP, take the process down).

/// `cargo xtask dist` runs without a graphics card and ships what it compiles
/// there: Vello's shaders have to compile although nothing draws with them.
#[cfg(windows)]
#[test]
fn vello_compiles_for_the_package() {
    if let Some(gpu) = bae_gpu::testing::shared_context() {
        bae_vector::render::VelloRenderer::prepare_distribution(&gpu).unwrap();
        assert_eq!(gpu.uncaptured_error_count(), 0);
    }
}
