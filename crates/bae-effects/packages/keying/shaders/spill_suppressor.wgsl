// As AE 26.2.1: of the key colour's strongest channel (red before green before
// blue where two are the same, but blue before red) what is over one other
// channel goes: over blue for red, over red for green, over green for blue.
fn spill_suppressor_legacy(c: vec4f, px: BaePixel) -> vec4f {
    let src = bae_input_straight(c);
    let key = params.color_to_suppress.rgb;
    var over = vec3f(max(src.r - src.b, 0.0), 0.0, 0.0);
    if key.g > key.r && key.g >= key.b { over = vec3f(0.0, max(src.g - src.r, 0.0), 0.0); }
    if key.b > key.g && key.b >= key.r { over = vec3f(0.0, 0.0, max(src.b - src.g, 0.0)); }
    // In whole steps of 1/256.
    let strength = floor(params.suppression * 2.56 + 0.001) / 256.0;
    var rgb = src.rgb - over * strength;
    if (frame.flags & (BAE_FRAME_FLOAT | BAE_FRAME_16_BPC)) == 0u {
        rgb = select(rgb, floor(rgb * 255.0 + 0.13) / 255.0, over > vec3f(0.0));
    }
    return vec4f(rgb * src.a, src.a);
}
