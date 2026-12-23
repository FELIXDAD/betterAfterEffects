// AE 26.2.1's Color Difference Key: the hue of the key colour is turned to blue.
// Partial A is then the red, partial B what the blue leaves, the matte what
// either has (screened). 8 bpc is rounded in every step.
fn difference_steps(v: f32) -> f32 {
    let eight = (frame.flags & (BAE_FRAME_FLOAT | BAE_FRAME_16_BPC)) == 0u;
    return select(v, round(v * 255.0) / 255.0, eight);
}

fn difference_levels(v: f32, black: f32, white: f32, gamma: f32) -> f32 {
    let x = v * 255.0;
    // Crossed points meet in their middle.
    let meet = select(0.0, 1.0, x > 0.5 * (black + white) + 0.01);
    let level = select(meet, saturate((x - black) / max(white - black, 1e-3)), white > black);
    return pow(level, 1.0 / max(gamma, 0.1));
}

// Red 0, green 2, blue 4, up to 6; x is the hue, y the chroma, z the least.
fn hue_of(c: vec3<f32>) -> vec3<f32> {
    let hi = max(c.r, max(c.g, c.b));
    let lo = min(c.r, min(c.g, c.b));
    let chroma = hi - lo;
    if chroma <= 0.0 { return vec3<f32>(0.0, 0.0, lo); }
    if hi == c.r { return vec3<f32>((c.g - c.b) / chroma, chroma, lo); }
    if hi == c.g { return vec3<f32>((c.b - c.r) / chroma + 2.0, chroma, lo); }
    return vec3<f32>((c.r - c.g) / chroma + 4.0, chroma, lo);
}

// The channel at `primary` of a colour from hue_of.
fn channel_at(hue: vec3<f32>, primary: f32) -> f32 {
    let turn = hue.x - primary;
    let off = abs(turn - 6.0 * round(turn / 6.0));
    return hue.z + hue.y * saturate(2.0 - off);
}

// The key colour's hue, or that of its strongest channel.
fn key_hue() -> f32 {
    // (Halves go up.)
    let key = floor(saturate(params.key_color.rgb) * 255.0 + 0.501);
    if params.color_matching_accuracy == 2u { return hue_of(key).x; }
    if key.g > key.r && key.g >= key.b { return 2.0; }
    if key.b > key.g && key.b >= key.r { return 4.0; }
    return 0.0;
}

// Partials A and B before and after their levels.
fn partials(rgb: vec3<f32>) -> vec4<f32> {
    let hue = hue_of(rgb) + vec3<f32>(4.0 - key_hue(), 0.0, 0.0);
    let a = difference_steps(channel_at(hue, 0.0));
    let b = difference_steps(1.0 - channel_at(hue, 4.0));
    let ca = mix(params.black_out_part_a, params.white_out_part_a,
        difference_levels(a, params.black_in_part_a, params.white_in_part_a, params.gamma_part_a));
    let cb = mix(params.black_out_part_b, params.white_out_part_b,
        difference_levels(b, params.black_in_part_b, params.white_in_part_b, params.gamma_part_b));
    return vec4<f32>(a, b, difference_steps(ca / 255.0), difference_steps(cb / 255.0));
}

// The matte before and after its levels.
fn mattes(a: f32, b: f32) -> vec2<f32> {
    var gone = (1.0 - a) * (1.0 - b);
    let eight = (frame.flags & (BAE_FRAME_FLOAT | BAE_FRAME_16_BPC)) == 0u;
    if eight { gone = floor(gone * 255.0 + 0.001) / 255.0; }
    let matte = difference_levels(1.0 - gone, params.black_in_matte, params.white_in_matte,
        params.gamma_matte);
    return vec2<f32>(1.0 - gone, difference_steps(matte));
}

// The colour with straight alpha.
fn difference_view(c: vec4<f32>, view: u32) -> vec4<f32> {
    let src = bae_input_straight(c);
    if view == 1u || view == 9u { return src; }
    var rgb = saturate(src.rgb);
    rgb = vec3<f32>(difference_steps(rgb.r), difference_steps(rgb.g), difference_steps(rgb.b));
    let part = partials(rgb);
    let matte = mattes(part.z, part.w);
    if view == 8u { return vec4<f32>(src.rgb, src.a * matte.y); }
    var preview = matte.y;
    if view == 2u { preview = part.x; }
    if view == 3u { preview = part.z; }
    if view == 4u { preview = part.y; }
    if view == 5u { preview = part.w; }
    if view == 6u { preview = matte.x; }
    return vec4<f32>(vec3<f32>(preview), 1.0);
}

fn result(pos: vec2<i32>) -> vec4<f32> {
    if params.view != 10u { return bae_premultiply(difference_view(bae_load_input(pos), params.view)); }
    let bounds = frame.layer_bounds;
    let size = bounds.max-bounds.min;
    let xy = (pos-bounds.min)*2;
    let right = xy.x >= size.x;
    let bottom = xy.y >= size.y;
    let view = select(select(3u,5u,right),select(7u,8u,right),bottom);
    let p = bounds.min+(xy%size);
    var sum = vec4<f32>(0);
    for (var y=0;y<2;y++) {
        for (var x=0;x<2;x++) {
            sum += difference_view(bae_load_input(min(p+vec2<i32>(x,y),bounds.max-1)),view);
        }
    }
    return bae_premultiply(sum*0.25);
}

@compute @workgroup_size(8,8)
fn color_difference_key(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = bae_target_pixel(id);
    if bae_in_target(p) { bae_store(p,bae_depth_clamp(result(p))); }
}
