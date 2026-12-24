// HDR Highlight Compression (ADBE HDR ToneMap): Reinhard's L / (1 + L) of the brightness of a
// pixel in linear light, its colour kept; nothing of the rest of the frame counts. AE keeps
// that picture in 16 bits a channel (0 to 32768 in linear light): it ends at white and has
// steps near black. `amount` mixes it with the original.
// (AE 26.2.1: 182 rows of 38 colours up to 64 times white, at most 0.8 of 255 off.)
fn hdr_highlight_compression(c: vec4f, px: BaePixel) -> vec4f {
    // Without a linearized working space the light is a power of 2.4 (as for Exposure).
    let g = select(2.4, 1.0, (frame.flags & BAE_FRAME_LINEAR) != 0u);
    let v = clamp(bae_unpremultiply(c).rgb, vec3f(-1e18), vec3f(1e18));
    let light = sign(v) * pow(min(abs(v), vec3f(1e12)), vec3f(g));
    let l = dot(light, vec3f(0.3, 0.59, 0.11));
    var out = vec3f(0.0);
    if l > 0.0 {
        let kept = clamp(light / (1.0 + l), vec3f(0.0), vec3f(1.0));
        out = pow(floor(kept * 32768.0 + 0.5) / 32768.0, vec3f(1.0 / g));
    }
    // (Not `mix`: as v + (out - v) of HLSL it loses `out` next to a very bright v.)
    let t = params.amount / 100.0;
    return vec4f((v * (1.0 - t) + out * t) * c.a, c.a);
}
