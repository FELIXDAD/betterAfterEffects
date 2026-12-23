// Colour helpers shared by spatial.wgsl and glow.wgsl.

fn straight(c: vec4<f32>) -> vec3<f32> {
    return c.rgb / select(1.0,c.a,c.a>0.0);
}

fn luma(c: vec3<f32>) -> f32 { return dot(c,vec3<f32>(0.299,0.587,0.114)); }

fn random(p:vec2<i32>, seed:u32) -> f32 {
    var h = u32(p.x)*0x9e3779b9u ^ u32(p.y)*0x85ebca6bu ^ seed;
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    return f32(h >> 8u) / 16777216.0;
}
