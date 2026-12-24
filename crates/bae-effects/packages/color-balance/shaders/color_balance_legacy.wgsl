// The old Color Balance (AE 26.2.1) adds its shares of white to red, green and
// blue, at 16 bpc: nothing is past black and white in a 32 bpc project either.
fn color_balance_legacy(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    let more = vec3<f32>(params.red, params.green, params.blue) * 0.01;
    return vec4<f32>(saturate(saturate(bae_unpremultiply(c).rgb) + more) * c.a, c.a);
}
