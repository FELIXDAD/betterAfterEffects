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
    if u.ray.z<=2 {
        var c=rays(pos,base);
        if u.flags.w==0 {c=vec4f(clamp(c.rgb,vec3f(0),vec3f(c.a)),c.a);}
        textureStore(out,vec2i(id.xy),c);
        return;
    }
    let offset=pos-u.light.xy;
    var sum=vec4f(0);
    var weights=0.0;
    for(var i=0;i<32;i++){
        let t=f32(i)/31.0;
        let weight=select(1.0,1.0-t,u.ray.z==4);
        let scale=exp2(-u.ray.x*select(t,t-0.5,u.ray.z==5));
        sum+=weight*fx_bilinear(src,u.src,u.light.xy+offset*scale,false);
        weights+=weight;
    }
    var light=sum/weights*u.light.z;
    if u.flags.x!=0 {light=vec4f(u.tint.rgb*dot(light.rgb,vec3f(0.2126,0.7152,0.0722)),light.a);}
    if u.flags.z==0 {light=saturate(light);}
    var rgb=light.rgb;
    switch u32(u.ray.w) {
        case 2u:{rgb+=base.rgb;}
        case 3u:{rgb=max(rgb,base.rgb);}
        case 4u:{rgb=rgb+base.rgb-rgb*base.rgb;}
        default:{}
    }
    var alpha=select(base.a,max(base.a,saturate(light.a)),u.flags.y!=0);
    if u.ray.w==1 {alpha=saturate(light.a);}
    if u.flags.w==0 {rgb=clamp(rgb,vec3f(0),vec3f(alpha));}
    textureStore(out,vec2i(id.xy),vec4f(rgb,alpha));
}
