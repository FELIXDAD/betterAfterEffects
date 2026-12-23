struct Curves {
    origin: vec2<i32>,
    hdr: u32,
    active_channels: u32,
    lut: array<vec4<u32>,640>,
}

fn curve_sample(ch:u32, i:u32) -> f32 {
    let pair = u.lut[ch*128u+i/8u][(i/2u)%4u];
    return f32((pair >> (16u*(i%2u))) & 65535u)/65535.;
}

fn curve(ch:u32,x:f32) -> f32 {
    if (u.active_channels & (1u << ch)) == 0u { return x; }
    let pos = x*1023.;
    let i = u32(clamp(floor(pos),0.,1022.));
    let t = select(clamp(pos-f32(i),0.,1.),pos-f32(i),u.hdr!=0u);
    return mix(curve_sample(ch,i),curve_sample(ch,i+1u),t);
}

fn curves(c:vec4<f32>)->vec4<f32> {
    let rgb=select(vec3<f32>(0),c.rgb/max(c.a,1e-12),c.a>0.);
    let a=clamp(curve(4u,c.a),0.,1.);
    let result=vec3<f32>(curve(0u,curve(1u,rgb.r)),curve(0u,curve(2u,rgb.g)),curve(0u,curve(3u,rgb.b)));
    return vec4<f32>(result*a,a);
}
