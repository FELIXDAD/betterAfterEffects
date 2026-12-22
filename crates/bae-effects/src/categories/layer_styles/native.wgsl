// What `stack.wgsl` reads ready made: a gradient's colours, and the nearest
// point of the outline when it is further than that pass looks.
fn original(p:vec2f)->f32 { return fx_sample(input_tex,u.images[0],p,false).a; }
fn field_at(p:vec2f)->vec4f { return fx_sample(map_b,u.images[2],p,false); }
fn shade(p:vec2f)->vec4f {
    if u.stage==10u {
        let x=(p.x-.5)/1023.;
        if x<u.values[1].x && has(0u) {return textureLoad(map_a,vec2i(i32(p.x),0),0);}
        var lo=0u;
        var hi=u.index;
        while lo<hi {
            let mid=(lo+hi)/2u;
            if u.values[2u*mid+1u].x<=x {lo=mid+1u;} else {hi=mid;}
        }
        let a=max(1u,lo)-1u;
        let b=min(lo,u.index-1u);
        let left=u.values[2u*a+1u].x;
        let right=u.values[2u*b+1u].x;
        let t=saturate((x-left)/max(right-left,1e-8));
        return mix(u.values[2u*a],u.values[2u*b],mix(t,t*t*(3.-2.*t),value(200)));
    }
    let shape=original(p);
    if u.stage==5u {
        // Seed the contour in texel coordinates relative to each pixel. Small
        // signed offsets remain exact in half precision even on a large comp.
        let n=vec4f(original(p+vec2f(1,0)),original(p-vec2f(1,0)),
                    original(p+vec2f(0,1)),original(p-vec2f(0,1)));
        let gradient=vec2f(n.x-n.y,n.z-n.w)*0.5;
        let crossing = min(min(n.x,n.y), min(n.z,n.w)) < 0.5 && max(max(n.x,n.y),max(n.z,n.w)) >= 0.5;
        if (shape>0.0 && shape<1.0) || crossing || (shape>=0.5 && any(n<vec4f(0.5))) {
            var nearest=vec2f(0);
            var best=1e6;
            let offsets=array<vec2f,4>(vec2f(1,0),vec2f(-1,0),vec2f(0,1),vec2f(0,-1));
            for(var i=0u;i<4u;i++) {
                if (n[i]>=0.5)!=(shape>=0.5) {
                    let t=(0.5-shape)/(n[i]-shape);
                    if t<best {best=t;nearest=offsets[i]*t;}
                }
            }
            if best==1e6 {nearest=normalize(gradient+vec2f(1e-8))*clamp(0.5-shape,-0.5,0.5);}
            return vec4f(nearest,1,1);
        }
        return vec4f(0);
    }
    if u.stage==6u {
        var nearest=vec2f(0);
        var best=1e20;
        for(var y=-1;y<=1;y++) { for(var x=-1;x<=1;x++) {
            let d=vec2f(f32(x),f32(y))*f32(u.index);
            let seed=field_at(p+d);
            let delta=d+seed.xy;
            let distance2=dot(delta,delta);
            if seed.z>0.5 && distance2<best {best=distance2;nearest=delta;}
        }}
        return vec4f(nearest,select(0.0,1.0,best<1e20),1.0);
    }
    return vec4f(0);
}

@compute @workgroup_size(8,8)
fn raw_values(@builtin(global_invocation_id) id:vec3u) {
    let p=u.roi.xy+vec2i(id.xy);
    if all(p<u.roi.zw){textureStore(out_tex,vec2i(id.xy),shade(vec2f(p)+0.5));}
}
