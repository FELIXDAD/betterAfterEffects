struct Rays {
    src: FxImage, map: FxImage, roi: vec4i, light: vec4f, ray: vec4f, tint: vec4f, flags: vec4f,
}
@group(0) @binding(0) var<uniform> u:Rays;
@group(0) @binding(1) var src:texture_2d<f32>;
@group(0) @binding(3) var out:texture_storage_2d<WORKING_FORMAT,write>;

// CC Light Rays, as AE's plug-in: a ray has one color, the layer's where it leaves a
// small ring (or square) around the light, and fades with the distance from there.
fn rays(pos:vec2f,base:vec4f)->vec4f {
    let offset=pos-0.5-u.light.xy;let c=cos(u.ray.y);let s=sin(u.ray.y);
    let local=vec2f(c*offset.x+s*offset.y,c*offset.y-s*offset.x);
    let dist=select(length(local),max(abs(local.x),abs(local.y)),u.ray.z==2);
    let inward=u.light.w/max(dist+u.ray.x,0.0001);
    let seen=fx_bilinear(src,u.src,u.light.xy+offset*inward+0.5,false);
    let alpha=min(1.,seen.a*inward*u.light.z);
    var light=vec4f(seen.rgb*inward*u.light.z,alpha);
    if u.flags.z==0 {light=vec4f(fx_unpremult(seen).rgb*alpha,alpha);}
    if u.flags.x!=0 {light=vec4f(u.tint.rgb*alpha,alpha);}
    let both=alpha+base.a-alpha*base.a;
    switch u32(u.ray.w) {
        case 1u:{return light;}
        case 2u:{return vec4f(light.rgb+base.rgb,both);}
        case 3u:{
            return vec4f(light.rgb*(1.-base.a)+base.rgb*(1.-alpha)+max(light.rgb*base.a,base.rgb*alpha),both);
        }
        default:{return vec4f(light.rgb+base.rgb-light.rgb*base.rgb,both);}
    }
}

@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3u) {
    let p=vec2i(id.xy)+u.roi.xy;
    if any(p>=u.roi.zw){return;}
    let pos=vec2f(p)+0.5;
    let base=fx_sample(src,u.src,pos,false);
    textureStore(out,vec2i(id.xy),fx_stored(rays(pos,base),u32(u.flags.w)));
}
