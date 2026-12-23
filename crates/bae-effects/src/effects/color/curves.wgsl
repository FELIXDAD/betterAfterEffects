struct Curves {
    origin: vec2<i32>,
    store: u32,
    active_channels: u32,
    // Of each curve: the value its samples count from, how much their whole
    // range is, and how fast it goes on below 0 and above 1 (32 bpc).
    ranges: array<vec4<f32>,5>,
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
    let t = clamp(pos-f32(i),0.,1.);
    let r = u.ranges[ch];
    let y = r.x+r.y*mix(curve_sample(ch,i),curve_sample(ch,i+1u),t);
    if u.store!=1u { return y; }
    return y+min(x,0.)*r.z+max(x-1.,0.)*r.w;
}

fn curves(c:vec4<f32>)->vec4<f32> {
    let rgb=select(vec3<f32>(0),c.rgb/max(c.a,1e-12),c.a>0.);
    let a=clamp(curve(4u,c.a),0.,1.);
    let result=vec3<f32>(curve(0u,curve(1u,rgb.r)),curve(0u,curve(2u,rgb.g)),curve(0u,curve(3u,rgb.b)));
    return fx_stored(vec4<f32>(result*a,a),u.store);
}
