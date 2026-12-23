// As AE 26.2.1: in every depth the colours are whole levels of 255, and so are what
// the color spaces make of them, how much is left of them, and the alpha.
fn color_range_cube_root(t: f32) -> f32 {
    return select(7.787 * t + 16.0 / 116.0, pow(max(t, 0.0), 1.0 / 3.0), t > 0.008856);
}

// Of RGB levels: Lab by the primaries of Apple RGB at a gamma of 1.8, in 12 bits;
// YUV with each share cut to a whole level on its own.
fn color_range_levels(c: vec3<f32>) -> vec3<f32> {
    if params.color_space == 1u {
        let v = floor(pow(c / 255.0, vec3<f32>(1.8)) * 4095.0 + 0.01);
        let xyz = floor(vec3<f32>(
            dot(v, vec3<f32>(0.47316, 0.33273, 0.19411)),
            dot(v, vec3<f32>(0.24465, 0.67203, 0.08332)),
            dot(v, vec3<f32>(0.02313, 0.12966, 0.84721))) + 0.5) / 4095.0;
        let x = color_range_cube_root(xyz.x);
        let y = color_range_cube_root(xyz.y);
        let z = color_range_cube_root(xyz.z);
        let lab = vec3<f32>((116.0 * y - 16.0) * 2.55, 128.0 + 500.0 * (x - y),
            128.0 + 200.0 * (y - z));
        return clamp(floor(lab + 0.5), vec3<f32>(0.0), vec3<f32>(255.0));
    }
    if params.color_space == 2u {
        let i = vec3<i32>(c);
        let y = (3 * i.r) / 10 + (6 * i.g) / 10 + i.b / 10;
        let u = 127 - (30 * i.r) / 256 - (58 * i.g) / 256 + (88 * i.b) / 256;
        let v = 127 + (122 * i.r) / 256 - (102 * i.g) / 256 - (20 * i.b) / 256;
        return vec3<f32>(vec3<i32>(y, u, v));
    }
    return c;
}

// What stays, of 255, `x` levels from a limit: one parabola up to `half_way`, another
// from there to all of the softness.
fn color_range_stays(x: vec3<f32>, soft: f32, half_way: f32) -> vec3<f32> {
    let near = x / max(half_way, 1.0);
    let far = (soft - x) / max(soft - half_way, 1.0);
    var stays = 255.0 - floor(127.0 * far * far + 0.001);
    stays = select(stays, vec3<f32>(255.0), x >= vec3<f32>(soft));
    stays = select(stays, floor(128.0 * near * near + 0.001), x <= vec3<f32>(half_way));
    return select(stays, vec3<f32>(0.0), x <= vec3<f32>(0.0));
}

fn color_range(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    let src = bae_input_straight(c);
    let v = color_range_levels(round(saturate(src.rgb) * 255.0));
    let lo = vec3<f32>(params.min_l_y_r, params.min_a_u_g, params.min_b_v_b);
    let hi = vec3<f32>(params.max_l_y_r, params.max_a_u_g, params.max_b_v_b);
    let soft = floor(params.fuzziness + 0.5);
    let half_way = floor(soft * 0.5);
    let gone = vec3<f32>(255.0)
        - max(color_range_stays(lo - v, soft, soft - half_way),
            color_range_stays(v - hi, soft, half_way));
    let i = vec3<u32>(gone + 0.5);
    let alpha = 255u - i.x * i.y * i.z / 65025u;
    return bae_premultiply(src) * (f32(alpha) / 255.0);
}
