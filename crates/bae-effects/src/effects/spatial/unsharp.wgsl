// Unsharp Mask's ends of its blur (shaders/blur.wgsl), which runs on straight
// colours: `args[0]` = (amount, the least difference that counts).

fn first(c: vec4<f32>) -> vec4<f32> {
    if !FIRST { return c; }
    let color = straight(c);
    return vec4<f32>(select(saturate(color), color, u.args[2].x != 0.0), 1.0);
}

fn last(p: vec2<i32>, blurred: vec4<f32>) -> vec4<f32> {
    if !LAST { return blurred; }
    let c = original_at(p);
    let detail = u.args[0].x*(straight(c)-blurred.rgb);
    let more = sign(detail)*max(abs(detail)-u.args[0].y,vec3<f32>(0));
    return in_range(vec4<f32>(c.rgb+more*c.a,c.a),u.args[2].x != 0.0);
}
