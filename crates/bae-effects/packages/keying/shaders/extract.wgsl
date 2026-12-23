// As AE 26.2.1 in every depth: levels and points are whole steps, 255 of them at
// 8 bpc, else 32768. Softness goes on outside of the points. (With the points
// crossed only White Softness shows.)
fn extract(c: vec4f, px: BaePixel) -> vec4f {
    let src = bae_input_straight(c);
    let eight = (frame.flags & (BAE_FRAME_FLOAT | BAE_FRAME_16_BPC)) == 0u;
    let steps = select(32768.0, 255.0, eight);
    // Footage of 8 bits comes in half floats, up to 0.12 of 255 off.
    let whole = round(src * 255.0);
    let level = select(src, whole / 255.0, abs(src * 255.0 - whole) < vec4f(0.13));
    let v = vec4u(round(saturate(level) * steps));
    var x = i32((9798u * v.r + 19235u * v.g + 3735u * v.b + 16384u) >> 15u);
    if params.channel > 1u { x = i32(v[params.channel - 2u]); }
    let points = vec4f(params.black_point, params.white_point,
        params.black_softness, params.white_softness);
    let p = vec4i(round(points / 255.0 * steps));
    var stays = 0.0;
    if x >= p.y && p.w > 0 {
        stays = saturate(f32(p.y + p.w - x) / f32(p.w));
    } else if x <= p.y {
        stays = select(0.0, 1.0, x >= p.x);
        if x < p.x && p.z > 0 { stays = saturate(f32(x - p.x + p.z) / f32(p.z)); }
    }
    if eight { stays = floor(stays * 255.0 + 0.001) / 255.0; }
    return bae_premultiply(src) * select(stays, 1.0 - stays, params.invert != 0u);
}
