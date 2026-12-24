// As AE's plug-in (26.2.1). What one of its zones adds where it is in full: the sliders push
// a colour away from the other two, a third at most, and leave the mean as it is. The colour
// picked does nothing by itself: AE's plug-in moves the sliders to it when it is picked.
// BAE's own does not, so it counts while they are at 0.
fn neutral_offset(pick: vec3f, gray: f32, sliders: vec3f) -> vec3f {
    let untouched = all(sliders == vec3f(0.0)) && any(abs(pick - gray) > vec3f(0.002));
    return select(sliders * 0.005 - dot(sliders, vec3f(0.01 / 6.0)), dot(pick, vec3f(1.0 / 3.0)) - pick, untouched);
}
// Pinning lets little happen near black and near white.
fn pinned(from_: f32) -> f32 {
    let left = 1.0 - saturate(from_ * 100.0 / max(params.pinning, 0.0001));
    return 1.0 - left * left * left;
}
// What is added to a colour whose mean is `x`.
fn neutral_shift(x: f32) -> vec3f {
    let dark = neutral_offset(params.shadows_unbalance.rgb, 0.0, vec3f(params.red_shadows, params.green_shadows, params.blue_shadows));
    let mid = neutral_offset(params.midtones_unbalance.rgb, 0.498039, vec3f(params.red_midtones, params.green_midtones, params.blue_midtones));
    let light = neutral_offset(params.highlights_unbalance.rgb, 1.0, vec3f(params.red_highlights, params.green_highlights, params.blue_highlights));
    let shift = select(
        mix(mid, light, smoothstep(0.5, params.white_point * 0.01, x)),
        mix(dark, mid, smoothstep(params.black_point * 0.01, 0.5, x)),
        x < 0.5
    );
    return shift * pinned(x) * pinned(1.0 - x) * (1.0 - params.blend_w_original * 0.01);
}
fn cc_color_neutralizer(c: vec4f, px: BaePixel) -> vec4f {
    if params.view == 1u {
        let rgb = bae_input_straight(c).rgb;
        return bae_premultiply(vec4f(rgb + neutral_shift(dot(rgb, vec3f(1.0 / 3.0))), c.a));
    }
    // Both other views show it for black to white, from left to right.
    let wide = max(2.0, f32(frame.layer_bounds.max.x - frame.layer_bounds.min.x));
    return vec4f(0.5 + neutral_shift((px.uv.x * wide - 0.5) / (wide - 1.0)), 1.0);
}
