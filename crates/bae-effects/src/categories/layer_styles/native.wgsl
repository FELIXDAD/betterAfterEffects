// What `stack.wgsl` reads ready made: a gradient's colours, the nearest point
// of the outline when it is further than that pass looks, the texels AE's
// distances are measured to, and what those give before a blur.
const HALF=20u;
fn alpha_at(p:vec2f)->f32 { return fx_sample(input_tex,u.images[0],p,false).a; }
fn field_at(p:vec2f)->vec4f { return fx_sample(map_b,u.images[2],p,false); }
fn soft_alpha(slot:u32,p:vec2f)->f32 { return style_soft(map_a,u.images[1],p).a; }
fn offsets_at(p:vec2f,half:bool)->vec4f { return field_at(p); }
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
    let shape=alpha_at(p);
    if u.stage==5u {
        // The contour's nearest point: whole texels to where it was found (`xy`,
        // with FOUND on `x`; nothing is 0, as outside the image) and from there
        // (`zw`). Each is exact in half precision. Their sum is not: rounded at
        // every step it depends on the way there.
        let n=vec4f(alpha_at(p+vec2f(1,0)),alpha_at(p-vec2f(1,0)),
                    alpha_at(p+vec2f(0,1)),alpha_at(p-vec2f(0,1)));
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
            return vec4f(FOUND,0,nearest);
        }
        return vec4f(0);
    }
    if u.stage==6u {
        var nearest=vec4f(0);
        var best=1e20;
        for(var y=-1;y<=1;y++) { for(var x=-1;x<=1;x++) {
            let d=vec2f(f32(x),f32(y))*f32(u.index);
            var seed=field_at(p+d);
            if seed.x<=0. {continue;}
            seed=vec4f(seed.xy+d,seed.zw);
            let distance=steps(found(seed));
            if distance<best {best=distance;nearest=seed;}
        }}
        return nearest;
    }
    let half=enabled(HALF);
    if u.stage==7u {
        let covered=select(shape>0.,shape>=0.5,half);
        let free=select(shape<1.,shape<0.5,half);
        return vec4f(select(vec2f(FAR),vec2f(0),covered),select(vec2f(FAR),vec2f(0),free));
    }
    if u.stage==8u {
        var nearest=vec4f(FAR);
        var best=vec2f(1e20);
        for(var y=-1;y<=1;y++) { for(var x=-1;x<=1;x++) {
            let d=vec2f(f32(x),f32(y))*f32(u.index);
            let q=p+d;
            if any(q<vec2f(u.roi.xy)) || any(q>=vec2f(u.roi.zw)) {continue;}
            let seed=field_at(q);
            if abs(seed.x)<FAR {
                let delta=d+seed.xy;
                let far=chamfer(delta)+select(1.-alpha_at(p+delta),0.,half);
                if far<best.x {best.x=far;nearest=vec4f(delta,nearest.zw);}
            }
            if abs(seed.z)<FAR {
                let delta=d+seed.zw;
                let far=chamfer(delta)+select(alpha_at(p+delta),0.,half);
                if far<best.y {best.y=far;nearest=vec4f(nearest.xy,delta);}
            }
        }}
        return nearest;
    }
    if u.stage==9u {
        // The layer grown (or, its outside grown, shrunk) by `values[0].x`.
        let d=distances(p,false);
        let grown=saturate(u.values[0].x+1.-select(d.x,d.y,u.index!=0u));
        return vec4f(0,0,0,select(grown,1.-grown,u.index!=0u));
    }
    if u.stage==11u {
        let op=Op(4u,0u,0u,NO_RAMP,vec4f(0),vec4f(0),u.values[0],u.values[1],u.values[2],vec4f(0));
        let steep=slope(op,p,u32(op.options.z));
        return vec4f(facing(op,steep,-1.),0,0,facing(op,steep,1.));
    }
    // The coverage alone, on this grid.
    return vec4f(0,0,0,shape);
}

@compute @workgroup_size(8,8)
fn raw_values(@builtin(global_invocation_id) id:vec3u) {
    let p=u.roi.xy+vec2i(id.xy);
    if all(p<u.roi.zw){textureStore(out_tex,vec2i(id.xy),shade(vec2f(p)+0.5));}
}
