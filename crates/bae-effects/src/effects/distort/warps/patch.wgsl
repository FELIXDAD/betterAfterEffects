// Warp: the layer on a bicubic Bezier patch (style.rs). `grid` holds its 16
// control points by column, then SEEDS x SEEDS points of it by row, two to a
// vector.
//
// Every 16 x 16 pixels find where their middle is in the patch once, by
// Newton's method from the nearest of those points. So few pixels see hardly
// more of the patch than its first two derivatives there, so each is placed by
// those; only where the patch folds or turns sharply does it look for itself.
const SEEDS: u32 = 9u;
struct Place {
    // Where in the patch, what is left to the pixel, and the derivatives.
    q: vec2f,
    off: vec2f,
    slope: mat2x2f,
}
struct Middle {
    q: vec2f,
    off: vec2f,
    // From pixels to the patch, and the second derivatives.
    inverse: mat2x2f,
    bend: mat3x2f,
    // Pixels across the patch, along each side.
    size: vec2f,
    smooth_here: u32,
}
var<workgroup> nearest: atomic<u32>;
var<workgroup> middle: Middle;

fn pair(i:u32)->vec2f {let p=u.grid[i/2u];return select(p.xy,p.zw,i%2u==1u);}
fn weights(t:f32)->vec4f {let s=1.-t;return vec4f(s*s*s,3.*s*s*t,3.*s*t*t,t*t*t);}
fn slopes(t:f32)->vec4f {let s=1.-t;return vec4f(-3.*s*s,3.*s*(s-2.*t),3.*t*(2.*s-t),3.*t*t);}
fn bends(t:f32)->vec4f {let s=1.-t;return 6.*vec4f(s,t-2.*s,s-2.*t,t);}
fn column(c:u32,w:vec4f)->vec2f {
    let a=u.grid[2u*c];let b=u.grid[2u*c+1u];return a.xy*w.x+a.zw*w.y+b.xy*w.z+b.zw*w.w;
}
fn columns(t:vec4f)->mat4x2f {return mat4x2f(column(0u,t),column(1u,t),column(2u,t),column(3u,t));}
fn place(p:vec2f,q:vec2f)->Place {
    let c=columns(weights(q.y));let w=weights(q.x);
    return Place(q,p-c*w,mat2x2f(c*slopes(q.x),columns(slopes(q.y))*w));
}
fn inverse(m:mat2x2f)->mat2x2f {
    let area=cross2(m[0],m[1]);
    if abs(area)<1e-6 {return mat2x2f(0.,0.,0.,0.);}
    return mat2x2f(m[1].y,-m[0].y,-m[1].x,m[0].x)*(1./area);
}
fn newton(p:vec2f,start:vec2f)->Place {
    var at=place(p,start);
    for(var i=0;i<6 && dot(at.off,at.off)>1e-4;i++) {
        at=place(p,at.q+clamp(inverse(at.slope)*at.off,vec2f(-0.2),vec2f(0.2)));
    }
    return at;
}
fn size(m:mat2x2f)->vec2f {return abs(cross2(m[0],m[1]))/max(vec2f(length(m[1]),length(m[0])),vec2f(1e-6));}
fn find_middle(p:vec2f,start:vec2f)->Middle {
    let at=newton(p,start);let q=at.q;let back=inverse(at.slope);
    let w=weights(q.x);let v=columns(slopes(q.y));
    let bend=mat3x2f(0.5*(columns(weights(q.y))*bends(q.x)),v*slopes(q.x),0.5*(columns(bends(q.y))*w));
    // How far in the patch its corners are, and what the bend adds to them.
    let far=12.*(length(back[0])+length(back[1]));
    let curved=far*far*(length(bend[0])+length(bend[1])+length(bend[2]));
    let flat=dot(at.off,at.off)<0.01 && curved<1. && far>0.;
    return Middle(q,at.off,back,bend,size(at.slope),select(0u,1u,flat));
}
fn bent(m:Middle,d:vec2f)->vec2f {return m.bend*vec3f(d.x*d.x,d.x*d.y,d.y*d.y);}

fn warp(p:vec2f,center:vec2f,m:Middle)->vec4f {
    var q:vec2f;var across=m.size;
    if m.smooth_here==1u {
        let off=p-center+m.off;
        q=m.inverse*off;
        q=m.inverse*(off-bent(m,q));
        q=m.q+m.inverse*(off-bent(m,q));
    } else {
        let at=newton(p,m.q);
        if dot(at.off,at.off)>1. {return vec4f(0);}
        q=at.q;across=size(at.slope);
    }
    // How far inside the patch, in pixels: its edges are smooth.
    let inside=clamp(min(q,1.-q)*across+0.5,vec2f(0),vec2f(1));
    if inside.x*inside.y<=0. {return vec4f(0);}
    let rim=0.5/u.layer.zw;
    return sample_at(pos(clamp(q,rim,1.-rim)))*inside.x*inside.y;
}

@compute @workgroup_size(16,16,1)
fn main(@builtin(global_invocation_id) gid:vec3u,@builtin(local_invocation_index) lane:u32,@builtin(workgroup_id) group:vec3u) {
    // The groups are where they are whatever part of the layer is asked for.
    let first=(u.rect.xy>>vec2u(4u))<<vec2u(4u);
    let center=vec2f(vec2i(group.xy*16u+8u)+first);
    if lane==0u {atomicStore(&nearest,0xffffffffu);}
    workgroupBarrier();
    if lane<SEEDS*SEEDS {
        // Its distance in quarters of a pixel over its number.
        atomicMin(&nearest,u32(min(4.*distance(center,pair(16u+lane)),3.3e7))<<7u|lane);
    }
    let best=workgroupUniformLoad(&nearest);
    // Past every point by more than they are apart: outside.
    let outside=f32(best>>7u)>4.*u.grid_size.x;
    if lane==0u && !outside {
        let i=best&127u;
        middle=find_middle(center,vec2f(f32(i%SEEDS),f32(i/SEEDS))/f32(SEEDS-1u));
    }
    // Every invocation gets here: Direct3D takes no barrier after a return.
    let m=workgroupUniformLoad(&middle);
    let q=vec2i(gid.xy)+first-u.rect.xy;
    if any(q<vec2i(0)) || any(q>=u.rect.zw-u.rect.xy) {return;}
    if outside {textureStore(dst,q,vec4f(0));return;}
    var color=warp(vec2f(q+u.rect.xy)+0.5,center,m);
    if u.hdr==0u {let a=clamp(color.a,0.,1.);color=vec4f(clamp(color.rgb,vec3f(0),vec3f(a)),a);}
    textureStore(dst,q,color);
}
