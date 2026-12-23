fn posterize(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    let levels = f32(params.level);
    var bins = floor(bae_unpremultiply(c).rgb * levels);
    // Steps go on above white (and make white itself one more) where such
    // values survive, as in AE 26.2.1.
    if (frame.flags & BAE_FRAME_FLOAT) == 0u {
        bins = clamp(bins, vec3<f32>(0.0), vec3<f32>(levels - 1.0));
    }
    return vec4<f32>(bins * (c.a / (levels - 1.0)), c.a);
}
