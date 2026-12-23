// Steps go on above white (and make white itself one more) and, toward black,
// below it where such values survive, as in AE 26.2.1.
fn posterize(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    let levels = f32(params.level);
    // What half floats may have lost of a level that a step begins at.
    let lost = select(1.0 / 2048.0, 0.0, (frame.flags & BAE_FRAME_FLOAT) != 0u);
    let bins = trunc(bae_unpremultiply(c).rgb * levels * (1.0 + lost));
    return vec4<f32>(bins * (c.a / (levels - 1.0)), c.a);
}
