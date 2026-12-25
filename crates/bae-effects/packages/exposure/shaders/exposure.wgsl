// Exposure (ADBE Exposure2, AE-FX-043): in linear light (unless bypassed),
// x * 2^exposure + offset, then gamma with negative values mirrored around 0.
// Alpha unchanged.
//
// Without a linearized working space AE linearizes with a pure power of the
// project's working gamma, 2.4 or 2.2, not the piecewise sRGB curve (fitted to
// AE 26 renders at both: max error 0.5 of 255; 8.6 with the other, 5 for sRGB).
fn exposure_pow(c: vec4<f32>, p: f32) -> vec4<f32> {
    if ((frame.flags & BAE_FRAME_LINEAR) != 0u) {
        return c;
    }
    return vec4<f32>(sign(c.rgb) * pow(abs(c.rgb), vec3<f32>(p)), c.a);
}

fn exposure_ch(x0: f32, e: f32, o: f32, g: f32) -> f32 {
    // Not infinite, which transparent pixels and later effects make NaN of. (An
    // 8 or 16 bpc project ends at 1 anyway.)
    let most = 1e18;
    let x = clamp(x0 * exp2(e) + o, -most, most);
    return sign(x) * min(pow(abs(x), 1.0 / max(g, 1e-4)), most);
}

fn exposure(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    let s = bae_unpremultiply(c);
    var v = s;
    if (params.bypass_linear == 0u) {
        v = exposure_pow(s, bae_light_gamma());
    }
    if (params.channels == 1u) {
        let e = params.master_exposure;
        let o = params.master_offset;
        let g = params.master_gamma;
        v = vec4<f32>(exposure_ch(v.r, e, o, g), exposure_ch(v.g, e, o, g),
            exposure_ch(v.b, e, o, g), v.a);
    } else {
        v = vec4<f32>(
            exposure_ch(v.r, params.red_exposure, params.red_offset, params.red_gamma),
            exposure_ch(v.g, params.green_exposure, params.green_offset, params.green_gamma),
            exposure_ch(v.b, params.blue_exposure, params.blue_offset, params.blue_gamma),
            v.a);
    }
    if (params.bypass_linear == 0u) {
        v = exposure_pow(v, 1.0 / bae_light_gamma());
    }
    return vec4<f32>(v.rgb * c.a, c.a);
}
