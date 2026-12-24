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

// The corners of what is at least half covered, as AE sees it. First where that
// begins and ends in each of the PARTS of a row, from both sides inwards: a layer is
// mostly there at once. Then of TILE by TILE of those the lowest and the highest
// corner, in two rows; then the same of TILE by TILE corners, down to one. A GPU
// waits for each texel it reads before it asks for the next, so a step reads few,
// four at a time. (`values[0]`: the region looked at; or how many there are to look
// at in the image before, and where the first row is.)
const PARTS=64;
const TILE=8;
fn cover(x: i32, y: i32) -> f32 {
    let image=u.images[0];
    let p=u.values[0].xy+vec2f(vec2i(x,y))+0.5;
    let q=clamp(vec2i(floor((p-image.origin)*image.scale)),vec2i(0),vec2i(image.size)-1);
    return textureLoad(input_tex,q,0).a;
}
// The first and the last covered of the texels from `a` to `b` of a row.
fn ends(y: i32, a: i32, b: i32) -> vec2f {
    let none=vec2f(65535.,-1.);
    let step=vec4i(0,1,2,3);
    var first=none.x;
    for(var x=a;x<b;x+=4) {
        let at=x+step;
        let there=vec4f(cover(at.x,y),cover(at.y,y),cover(at.z,y),cover(at.w,y));
        let hit=select(vec4f(none.x),vec4f(at),(there>=vec4f(0.5)) & (at<vec4i(b)));
        first=min(min(hit.x,hit.y),min(hit.z,hit.w));
        if first<none.x {break;}
    }
    if first==none.x {return none;}
    var last=none.y;
    for(var x=b-1;x>=a;x-=4) {
        let at=x-step;
        let there=vec4f(cover(at.x,y),cover(at.y,y),cover(at.z,y),cover(at.w,y));
        let hit=select(vec4f(none.y),vec4f(at),(there>=vec4f(0.5)) & (at>=vec4i(a)));
        last=max(max(hit.x,hit.y),max(hit.z,hit.w));
        if last>none.y {break;}
    }
    return vec2f(first,last)+u.values[0].x;
}
struct Corners { low: vec2f, high: vec2f }
fn corners_of(q: vec2i) -> Corners {
    if any(vec2f(q)>=u.values[0].xy) {return Corners(vec2f(65535.),vec2f(-1.));}
    if u.stage==13u {
        let row=corner(textureLoad(map_a,q,0));
        let y=u.values[0].w+f32(q.y);
        if row.y<row.x {return Corners(vec2f(65535.),vec2f(-1.));}
        return Corners(vec2f(row.x,y),vec2f(row.y,y));
    }
    return Corners(corner(textureLoad(map_a,vec2i(q.x,2*q.y),0)),
                   corner(textureLoad(map_a,vec2i(q.x,2*q.y+1),0)));
}
@compute @workgroup_size(8,8)
fn corners(@builtin(global_invocation_id) id:vec3u) {
    if any(vec2i(id.xy)>=u.roi.zw-u.roi.xy) {return;}
    if u.stage==12u {
        let width=i32(u.values[0].z-u.values[0].x);
        let part=(width+PARTS-1)/PARTS;
        let a=i32(id.x)*part;
        textureStore(out_tex,vec2i(id.xy),as_corner(ends(i32(id.y),a,min(a+part,width))));
        return;
    }
    if (id.y&1u)!=0u {return;}
    let tile=vec2i(i32(id.x),i32(id.y/2u))*TILE;
    var low=vec2f(65535.);
    var high=vec2f(-1.);
    for(var y=0;y<TILE;y++) { for(var x=0;x<TILE;x+=4) {
        let q=tile+vec2i(x,y);
        let a=corners_of(q);
        let b=corners_of(q+vec2i(1,0));
        let c=corners_of(q+vec2i(2,0));
        let d=corners_of(q+vec2i(3,0));
        low=min(low,min(min(a.low,b.low),min(c.low,d.low)));
        high=max(high,max(max(a.high,b.high),max(c.high,d.high)));
    }}
    textureStore(out_tex,vec2i(id.xy),as_corner(low));
    textureStore(out_tex,vec2i(id.xy)+vec2i(0,1),as_corner(high));
}
