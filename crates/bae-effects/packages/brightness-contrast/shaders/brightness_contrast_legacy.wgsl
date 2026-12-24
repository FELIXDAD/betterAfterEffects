// The old Brightness & Contrast (AE 26.2.1): contrast turns the straight line
// about mid grey, then brightness, a share of white, moves it. The effect works
// at 16 bpc, so nothing is past black and white in a 32 bpc project either.
fn brightness_contrast_legacy(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    let rgb = saturate(bae_unpremultiply(c).rgb);
    let k = params.contrast * 0.01;
    let gain = select(1.0 + k, 1.0 / max(1.0 - k, 1e-4), k > 0.0);
    let out = (rgb - 0.5) * gain + 0.5 + params.brightness * 0.01;
    return vec4<f32>(saturate(out) * c.a, c.a);
}
