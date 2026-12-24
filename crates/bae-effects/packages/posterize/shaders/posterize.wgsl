// Steps go on above white (and make white itself one more) and, toward black,
// below it where such values survive, as in AE 26.2.1.
fn posterize(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    let steps = f32(params.level);
    let color = bae_unpremultiply(c).rgb;
    // A step can begin at an 8 bpc level, of which half floats have lost some.
    let lost = select(0.13, 0.0, (frame.flags & BAE_FRAME_FLOAT) != 0u);
    var level = abs(color) * 255.0;
    level = select(level, round(level), abs(level - round(level)) < vec3<f32>(lost));
    let bins = sign(color) * floor((level * steps + 0.001) / 255.0);
    return vec4<f32>(bins * (c.a / (steps - 1.0)), c.a);
}
