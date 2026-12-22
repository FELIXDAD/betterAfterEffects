// As AE's plug-in: a strip of the picture, as wide to each side as it can be at a
// Bend of 100 (half a turn) without lying over itself.
fn bending(p:vec2f)->vec4f {
    let a=pt(2);let axis=pt(3)-a;
    let extent=max(length(axis),1.);let forward=axis/extent;let side=vec2f(-forward.y,forward.x);
    let d=p-0.5-a;let up=dot(d,forward);let right=dot(d,side);
    let angle=v(1)*0.0314159265;
    var along=up;var across=right;
    if abs(angle)>0.00001 {
        let radius=extent/angle;let turn=sign(radius);
        along=atan2(up*turn,(radius-right)*turn)*radius;
        across=radius-turn*length(vec2f(radius-right,up));
    }
    // Before the start: nothing, the picture as it is, bent as well, or mirrored.
    if along<0. && v(4)==2. {along=up;across=right;}
    var past=abs(across)-0.31830989*extent;
    if v(4)==1. {past=max(past,-along);}
    if v(4)==4. {along=abs(along);}
    var cover=saturate(1.-0.70710678*past);
    // Legal stops at the end; Extended goes on.
    if v(5)==1. {cover*=saturate(0.70710678*(extent-along));}
    return cover*sample_at(a+forward*along+side*across+0.5);
}
// As AE's plug-in: Tile Size is of half the layer's diagonal. The tiles stand in
// level rows and columns, and each is scaled and turned about its own middle.
// Without Cut Tiles a square shows what is scaled in it. With it a tile ends where
// its own picture does, and lies on one of the next: which two, the point's place
// between the four around it says.
fn tile_at(q:vec2f,tile:vec2f)->vec4f {
    let scale=vec2f(v(1),v(2))*0.01;let size=tile_size();
    let d=rotate(q-tile,-radians(v(4)));let past=(abs(d)-0.5*abs(scale))*size;
    let cover=saturate(1.-0.70710678*max(past.x,past.y));
    if v(5)>0.5 && cover<=0. {return vec4f(0);}
    return select(1.,cover,v(5)>0.5)*sample_at(pos(vec2f(0.5))+(tile+d/scale)*size+0.5);
}
fn tile_size()->f32 {return max(1.,length(u.layer.zw)*0.005*v(3));}
fn griddler(p:vec2f)->vec4f {
    if any(abs(vec2f(v(1),v(2)))<vec2f(0.001)) {return vec4f(0);}
    let q=(p-0.5-pos(vec2f(0.5)))/tile_size();
    if v(5)<0.5 {return tile_at(q,floor(q+0.5));}
    let corner=floor(q);let f=q-corner;
    let near=select(vec2f(0,1),vec2f(1,0),f.x>=f.y);let far=f.x+f.y>=1.;
    let c=tile_at(q,corner+select(vec2f(0),near,far));
    if c.a>=1. {return c;}
    return c+(1.-c.a)*tile_at(q,corner+select(near,vec2f(1),far));
}
fn warp(p:vec2f)->vec4f {
    switch u.kind {
        case 6u:{return bending(p);}
        case 7u:{return griddler(p);}
        default:{
            let scale=v(1);let base=sample_at(p);
            if scale<0.00001 {return base*v(3);}
            let q=fract((p-pt(2))/u.layer.zw/scale+0.5);
            return mix(sample_at(pos(q)),base,v(3));
        }
    }
}
