// Material overrides are instance data. Never modify the uploaded PBR mesh.
struct Cel {
    bands: array<vec4<f32>, 4>,
    cuts: vec4<f32>,
    soft: vec4<f32>,
    shine: vec4<f32>,
    rim: vec4<f32>,
    shadow: vec4<f32>,
    flags: vec4<f32>,
    lines: array<vec4<f32>, 3>,
    crease: vec4<f32>, // angle cosine, fold Z, rotation sine and cosine
    bounds: vec4<f32>,
    plane: vec4<f32>,
    below: vec4<f32>,
    pivots: vec4<f32>,
}
@group(3) @binding(0) var<storage, read> styles: array<Cel>;

// The two pivots are in file units (AE axes). This also works for a single
// primitive containing both axles and keeps the source vertex buffer immutable.
@vertex
fn vs_cel(v: VsIn, @builtin(instance_index) index: u32) -> VsOut {
    let turn = styles[index].crease.zw;
    var vertex = v;
    if any(turn != vec2<f32>(0.0)) {
        let p = styles[index].pivots;
        let b = styles[index].bounds;
        let xy = v.pos.xy * b.w + b.xy;
        let centre = select(p.xy, p.zw, xy.x > (p.x + p.z) * 0.5);
        let r = mat2x2<f32>(turn.y,turn.x,-turn.x,turn.y);
        vertex.pos = vec3<f32>((r*(xy-centre)+centre-b.xy)/b.w,v.pos.z);
        vertex.normal = vec3<f32>(r*v.normal.xy,v.normal.z);
        vertex.tangent = vec4<f32>(r*v.tangent.xy,v.tangent.zw);
    }
    return project_mesh(vertex,index);
}

struct CelOut {
    @location(0) color: vec4<f32>,
    @location(1) depth: vec4<f32>,
    @location(2) feature: vec4<f32>,
    @builtin(sample_mask) samples: u32,
}

// Fold a unit normal into two channels, with a well-defined south pole.
fn pack_face(n: vec3<f32>) -> vec2<f32> {
    let v = n / max(dot(abs(n), vec3<f32>(1.0)), 1e-8);
    let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), v.xy >= vec2<f32>(0.0));
    return select((1.0 - abs(v.yx)) * s, v.xy, v.z >= 0.0);
}

fn cel_shadow(l: Light, point: vec3<f32>) -> f32 {
    let projected = l.shadow * vec4<f32>(point, 1.0);
    if projected.w <= 0.0 { return 0.0; }
    let p = projected.xyz / projected.w;
    let uv = p.xy * vec2<f32>(0.5,-0.5) + 0.5;
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || p.z > 1.0 {return 0.0;}
    return 1.0 - textureSampleCompareLevel(t_shadow,s_shadow,uv,i32(l.s.x),p.z-l.s.z);
}

@fragment
fn fs_cel(i: VsOut, @builtin(front_facing) front: bool) -> CelOut {
    let s = styles[i.style];
    if s.cuts.w < 1.0 {
        let o = shade_mesh(i,front);
        return CelOut(o.color,o.depth,vec4<f32>(0.0),o.samples);
    }
    let facing = front == (f.out.w > 0.0);
    if !facing && m.surface.z < 0.5 {discard;}
    let base = albedo(i.uv, i.color);
    let n = select(-1.0,1.0,facing) * normalize(i.normal);
    let axis = -vec3<f32>(f.view[0].z,f.view[1].z,f.view[2].z);
    let eye = normalize(select(axis, f.eye.xyz - i.world, s.flags.w > 0.0));
    var light = normalize(vec3<f32>(-0.42,-0.76,-0.5));
    var shadow = 0.0;
    var fixed = false;
    for (var k = 0u; k < u32(f.eye.w); k++) {
        let l = f.lights[k];
        if l.p.w == 0.0 || !any(l.c.rgb > vec3<f32>(0.0)) {continue;}
        if !fixed {
            light = normalize(select(l.p.xyz-i.world,-l.d.xyz,l.p.w==1.0));
            fixed = true;
        }
        if l.s.x >= 0.0 {shadow = max(shadow,cel_shadow(l,i.world));}
    }
    let value = clamp(dot(n, light),0.0,1.0);
    let halftone = max(0.5*fwidth(value), 1e-5);
    var c = s.bands[0].rgb;
    for (var k=0u; k+1u<u32(s.cuts.w); k++){
        let w = max(s.soft[k],halftone);
        let x = smoothstep(s.cuts[k]-w,s.cuts[k]+w,value);
        c=mix(c,s.bands[k+1u].rgb,x);
    }
    // Half-space cuts stay attached to the part under camera and model motion.
    if s.below.a > 0.0 {
        let p = i.model_pos * s.bounds.w + s.bounds.xyz;
        let z = select(p.z,abs(p.z),s.crease.y > 0.0);
        let d = dot(vec4<f32>(p.xy,z,1.0),s.plane);
        let w = max(0.5*fwidth(d),1e-7);
        c = mix(s.below.rgb,c,smoothstep(-w,w,d));
    }
    let sum = eye + light;
    let shine = dot(n,sum) / max(length(sum),1e-6);
    let wh = max(0.5*fwidth(shine),1e-5);
    let rim = abs(dot(n,eye));
    let wr = max(0.5*fwidth(rim),1e-5);
    if value>0.0 {
        c = mix(c,s.shine.rgb,s.shine.a*smoothstep(s.flags.x-wh,s.flags.x+wh,shine));
    }
    if s.flags.y>0.0 {c = mix(c,s.rim.rgb,s.rim.a*(1.0-smoothstep(s.flags.y-wr,s.flags.y+wr,rim)));}
    var alpha = base.a;
    if m.surface.x>=0.0 {alpha=step(m.surface.x,base.a);}
    let shade = shadow*s.shadow.a;
    c = mix(c,s.shadow.rgb,shade);
    let only = s.flags.z > 0.5;
    if only { c = s.shadow.rgb; alpha *= shade; }
    alpha *= f.out.y;
    if alpha<=0.0 {discard;}
    let hi = unpack2x16float(pack2x16float(vec2<f32>(i.depth,0.0))).x;
    let feature = vec4<f32>(pack_face(n), f32(i.style+1u), clamp(i.depth,-65000.0,65000.0));
    return CelOut(vec4<f32>(c*alpha,alpha), vec4<f32>(hi,i.depth-hi,alpha,1.0),
        select(feature,vec4<f32>(0.0),only),15u);
}
