fn change_to_color(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    let rgb = bae_unpremultiply(c).rgb;
    let hls = cc_hls(rgb);
    // In every project depth AE takes the chosen colours in 8 bits.
    let from_hls = cc_hls(floor(params.from_color.rgb * 255.0 + 0.5) / 255.0);
    let to_hls = cc_hls(floor(params.to_color.rgb * 255.0 + 0.5) / 255.0);
    let hue_delta = fract(hls.x - from_hls.x + 0.5) - 0.5;
    let distance = vec3<f32>(2.0 * abs(hue_delta), abs(hls.yz - from_hls.yz));
    let tolerance = vec3<f32>(params.hue, params.lightness, params.saturation);
    // AE's matte uses a sum of normalized distances. A unit change in
    // lightness or saturation weighs one eighth as much as a half hue turn.
    let ratio = distance / max(tolerance, vec3<f32>(1e-7));
    let w = cc_weight(dot(ratio, vec3<f32>(1, 0.125, 0.125)), 1.0 - params.softness, params.softness);
    // At 8 bpc a result is cut to its level, not rounded.
    let eight = (frame.flags & (BAE_FRAME_FLOAT | BAE_FRAME_16_BPC)) == 0u;
    if params.view_correction_matte != 0u {
        let a = select(c.a, 1.0, c.a > 0.0 && w == 0.0);
        return vec4<f32>(vec3<f32>(select(w, cc_level(w), eight) * c.a), a);
    }

    var result = to_hls;
    if params.change_by == 2u {
        // The transform scales the shortest signed hue shift before the RGB mix.
        let hue_step = fract(to_hls.x - from_hls.x + 0.5) - 0.5;
        result = vec3<f32>(hls.x + hue_step * w,
            clamp(hls.yz + (to_hls.yz - from_hls.yz) * w, vec2<f32>(0), vec2<f32>(1)));
    }
    if params.change == 1u || params.change == 3u { result.y = hls.y; }
    if params.change <= 2u { result.z = hls.z; }
    let changed = mix(rgb, cc_rgb(result), w);
    return vec4<f32>(select(changed, vec3<f32>(cc_level(changed.r), cc_level(changed.g), cc_level(changed.b)),
        eight && w > 0.0) * c.a, c.a);
}

fn cc_level(v: f32) -> f32 {
    return floor(v * 255.0 + 0.002) / 255.0;
}
