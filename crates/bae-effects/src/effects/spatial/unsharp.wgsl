// Unsharp Mask inside its blur (the last step of shaders/blur.wgsl).

fn first(c: vec4<f32>) -> vec4<f32> { return c; }

fn last(p: vec2<i32>, blurred: vec4<f32>) -> vec4<f32> {
    if !LAST { return blurred; }
    let c = original_at(p);
    let detail = straight(c)-straight(blurred);
    let luma = dot(detail,vec3<f32>(0.299,0.587,0.114));
    let threshold = u.args[0].y;
    let channel_detail = sign(detail)*max(abs(detail)-threshold,vec3<f32>(0));
    let color_detail = detail*max(0.0,1.0-threshold/max(abs(luma),1e-6));
    let correction = select(channel_detail,color_detail,u.args[0].z!=0.0);
    let color = vec4<f32>(c.rgb+correction*u.args[0].x*c.a,c.a);
    return in_range(color,u.args[2].x != 0.0);
}
