// Drop Shadow inside its blur (the last step of shaders/blur.wgsl), which
// covers the shadow where it falls: `args[0].xy` from there.

fn first(c: vec4<f32>) -> vec4<f32> { return c; }

fn last(p: vec2<i32>, blurred: vec4<f32>) -> vec4<f32> {
    if !LAST { return blurred; }
    let k = blurred.a*u.args[0].z;
    let c = select(original_at(p+vec2<i32>(u.args[0].xy)),vec4<f32>(0),u.args[0].w!=0.0);
    let color = c+vec4<f32>(u.args[1].rgb*k,k)*(1.0-c.a);
    return in_range(color,u.args[2].x != 0.0);
}
