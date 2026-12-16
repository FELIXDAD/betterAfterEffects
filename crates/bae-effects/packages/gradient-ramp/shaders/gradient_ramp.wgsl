fn gradient_ramp(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    let delta = params.end_of_ramp - params.start_of_ramp;
    let offset = vec2<f32>(px.pos) - params.start_of_ramp;
    let length_sq = max(dot(delta, delta), 1e-12);
    let t = select(dot(delta, offset) / length_sq, length(offset) * inverseSqrt(length_sq), params.ramp_shape == 2u);
    // AE 26.2's scatter is bell-shaped, white, the same in every channel: sd
    // 0.229 x Ramp Scatter / 255 (kurtosis ~2.9, a sum of six uniforms).
    var sum = -3.0;
    for (var i = 0u; i < 6u; i++) { sum += bae_hash(i, px.pos); }
    let scatter = sum * 0.3241 * params.ramp_scatter / 255.0;
    let color = mix(params.start_color.rgb, params.end_color.rgb, saturate(t + scatter));
    return mix(vec4<f32>(color * c.a, c.a), c, params.blend_with_original);
}
