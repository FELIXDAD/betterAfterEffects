//! Blending modes in projects of 16 and 32 bits per channel against After Effects
//! 26.2.1, with colours above 1 and below 0 (`tests/ae/depths.rs`).
#![cfg(feature = "media")]

use bae_model::PrimPath;
use bae_render::{
    BitDepth, BlendMode, LayerContent, RenderComp, RenderLayer, RenderRequest, Renderer,
};

#[path = "ae/depths.rs"]
mod depths;

fn pixel(name: &str, color: [f32; 4], x: usize) -> RenderLayer {
    let path = PrimPath::new(&format!("/comps/main/layers/{name}{x}")).unwrap();
    let content = LayerContent::Solid {
        color,
        width: 1,
        height: 1,
    };
    let mut layer = RenderLayer::new(path, content);
    let at = glam::DVec2::new(x as f64, 0.0);
    layer.transform = glam::DAffine2::from_translation(at);
    layer
}

/// Where AE's own result hangs on the last bits of its floats: the two are 1 together in
/// Hard Mix, or what a mode takes the hue or the light from is a grey.
fn undecided(mode: BlendMode, bits: u32, b: [f32; 4], s: [f32; 4]) -> bool {
    use BlendMode::{Color, HardMix, Hue, Luminosity, Saturation};
    let grey = |c: [f32; 4]| c[0] == c[1] && c[1] == c[2];
    let mixed = |i: usize| b[i] * b[3] + s[i] * s[3] * (1.0 - b[3]);
    let nearly = (mixed(0) - mixed(1)).abs().max((mixed(1) - mixed(2)).abs()) < 1e-4;
    match mode {
        HardMix => (0..3).any(|i| (b[i] + s[i] - 1.0).abs() < 1e-4),
        Hue | Saturation | Color | Luminosity if bits == 32 => grey(s) && grey(b) || nearly,
        // (Greys themselves are whole numbers here.)
        Hue | Saturation if b[3] < 1.0 => nearly,
        _ => false,
    }
}

#[test]
fn blend_modes_are_after_effects_in_16_and_32_bits() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut renderer = Renderer::new(gpu);
    let measured = depths::measured();
    let mut wrong = Vec::new();
    let mut compared = 0;
    for (set, bits, name, ae) in &measured {
        let Some(mode) = BlendMode::from_token(name) else {
            continue;
        };
        let given = |which: &str| {
            let of =
                |m: &&(char, u32, &str, Vec<[f32; 4]>)| (m.0, m.1, m.2) == (*set, *bits, which);
            &measured.iter().find(of).unwrap().3
        };
        let (below, above) = (given("dst"), given("src"));
        let depth = match bits {
            16 => BitDepth::Bpc16,
            _ => BitDepth::Float32,
        };
        let request = RenderRequest {
            depth,
            ..RenderRequest::full()
        };
        // A stencil cuts out all of the composition: one for each pair.
        let pairs: Vec<_> = below.iter().zip(above).collect();
        let together = match mode {
            BlendMode::StencilAlpha | BlendMode::StencilLuma => 1,
            _ => pairs.len(),
        };
        let mut pixels = Vec::new();
        for pairs in pairs.chunks(together) {
            let size = [pairs.len() as u32, 1];
            let main = PrimPath::new("/comps/main").unwrap();
            let mut comp = RenderComp::new(main, size[0], size[1]);
            for (x, (b, s)) in pairs.iter().enumerate() {
                let mut top = pixel("top", **s, x);
                top.blend_mode = mode;
                comp.layers.extend([top, pixel("bottom", **b, x)]);
            }
            let frame = renderer.render_frame(&comp, &request).unwrap();
            let read = bae_render::testing::read_pixels(renderer.gpu(), &frame.image);
            pixels.extend(read.unwrap());
        }
        // Projects of 16 bits are half floats in BAE, whole numbers in AE.
        let tolerance = if *bits == 16 { 0.002 } else { 0.001 };
        let mut off = Vec::new();
        for (x, got) in pixels.iter().enumerate() {
            let (b, s, [r, g, bl, a]) = (below[x], above[x], ae[x]);
            if undecided(mode, *bits, b, s) {
                continue;
            }
            compared += 1;
            let ae = [r * a, g * a, bl * a, a];
            let far = |i: usize| (got[i] - ae[i]).abs() / ae[i].abs().max(1.0);
            let far = (0..4).map(far).fold(0.0, f32::max);
            if far > tolerance || got.iter().any(|v| !v.is_finite()) {
                off.push((far, format!("{s:?} over {b:?}: {got:?}, AE {ae:?}")));
            }
        }
        if let Some((_, worst)) = off.iter().max_by(|a, b| a.0.total_cmp(&b.0)) {
            wrong.push(format!(
                "{set} {bits} {mode}: {} of {}, {worst}",
                off.len(),
                ae.len()
            ));
        }
    }
    eprintln!("{compared} colours compared");
    assert!(compared > 10_000);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
