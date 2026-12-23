// One wave: its place, radius (px) and turn; its colour; its opacity, stroke
// width (px), and the segments of a curved corner with their first point.
struct Wave {geom:vec4f,color:vec4f,stroke:vec4f}
struct Waves {
    src:FxImage,
    map:FxImage,
    roi:vec4i,
    // Number of waves, wave type, sides, stroke profile.
    shape:vec4f,
    // Star (1) and reflected at the layer's edges (2), convex tips (1), convex
    // corners between them (1), samples a pixel along an axis.
    polygon:vec4f,
    // The image contour's centre, channel and threshold.
    contour:vec4f,
    // Pre-blur, how far the outline reaches in radii, contour, inverted.
    threshold:vec4f,
    // The layer's size; points of a mask; how near the outline comes to the
    // middle, in radii.
    layer:vec4f,
    // Whether all waves have one place and shrink from the first to the last
    // (1) and how the result is written (2, 4: `fx_stored`), and their widest
    // stroke; where this band of the output starts.
    order:vec4f,
    points:array<vec4f,128>,
    waves:array<Wave,512>,
}
@group(0) @binding(0) var<uniform> u:Waves;
@group(0) @binding(2) var map:texture_2d<f32>;
@group(0) @binding(3) var out:texture_storage_2d<WORKING_FORMAT,write>;
const TAU=6.2831853;

fn point(i:u32)->vec2f { let v=u.points[i/2u]; return select(v.xy,v.zw,(i&1u)==1u); }
fn turned(v:vec2f,a:f32)->vec2f { let c=cos(a); let s=sin(a); return vec2f(v.x*c-v.y*s,v.x*s+v.y*c); }

// How far `q` is to the inner side of the line from `a` to `b`.
fn depth(q:vec2f,a:vec2f,b:vec2f)->f32 {
    let e=b-a;
    return (e.x*(q.y-a.y)-e.y*(q.x-a.x))/max(length(e),1e-12);
}

// How deep `rel` is in the polygon, up to the lines of its edges. The outline
// is the same between any two tips, so only the edges there are looked at:
// those of one corner, a straight one, those of the next corner.
fn in_polygon(rel:vec2f,turn:f32,radius:f32,segments:u32,first:u32)->f32 {
    let pitch=TAU/u.shape.z;
    let angle=atan2(rel.y,rel.x)-turn;
    let sector=floor(angle/pitch);
    let q=turned(rel,-turn-sector*pitch)/radius;
    let star=(u32(u.polygon.x)&1u)!=0u;
    let second=star && angle-sector*pitch>=pitch*0.5;
    let convex=vec2<bool>(u.polygon.y!=0.,u.polygon.z!=0.);
    let ends=select(convex,convex.yx,second);
    // `Outline` in waves.rs: up to the corner's middle, then the next corner.
    let half=segments/2u;
    let count=max(2u*half+1u,2u);
    let start=first+select(0u,count,second);
    let last=start+max(half,1u)-1u;
    let a=point(last);
    let b=point(last+1u);
    var d=depth(q,a,b);
    if half>0u {
        let after=dot(q-(a+b)*0.5,b-a)>0.;
        let base=select(start,last+1u,after);
        let outward=select(ends.x,ends.y,after);
        for(var i=0u;i<select(half-1u,half,after);i++) {
            let e=depth(q,point(base+i),point(base+i+1u));
            d=select(max(d,e),min(d,e),outward);
        }
    }
    return d*radius;
}

// A mask's outline by its two edges nearest to `q`: how deep it is in each
// and which way is deeper, and how the two meet.
struct Edges {depths:vec2f,first:vec2f,second:vec2f,meet:u32}
const ALONE=0u;
const TIP=1u;
const NOTCH=2u;
fn off(q:vec2f,a:vec2f,b:vec2f)->f32 {
    let e=b-a;
    let v=q-a-e*saturate(dot(q-a,e)/max(dot(e,e),1e-12));
    return dot(v,v);
}
fn inwards(a:vec2f,b:vec2f)->vec2f { let e=b-a; return vec2f(-e.y,e.x)/max(length(e),1e-12); }
fn nearest_edges(q:vec2f)->Edges {
    let count=u32(u.layer.z);
    var near=vec2u(0u);
    var best=vec2f(1e12);
    var a=point(count-1u);
    for(var i=0u;i<count;i++) {
        let b=point(i);
        let d=off(q,a,b);
        if d<best.x {
            best=vec2f(d,best.x);
            near=vec2u(i,near.x);
        } else if d<best.y {
            best.y=d;
            near.y=i;
        }
        a=b;
    }
    // Edge i runs to point i.
    let a0=point((near.x+count-1u)%count);
    let a1=point(near.x);
    let b0=point((near.y+count-1u)%count);
    let b1=point(near.y);
    var out:Edges;
    out.first=inwards(a0,a1);
    out.second=inwards(b0,b1);
    out.depths=vec2f(dot(q-a0,out.first),dot(q-b0,out.second));
    out.meet=ALONE;
    if (near.x+1u)%count==near.y || (near.y+1u)%count==near.x {
        let turn=out.first.x*out.second.y-out.first.y*out.second.x;
        let ahead=(near.x+1u)%count==near.y;
        out.meet=select(NOTCH,TIP,(turn>0.)==ahead);
    }
    return out;
}
fn deep(e:Edges,d:vec2f)->f32 {
    switch e.meet {
        case ALONE:{return d.x;}
        case TIP:{return min(d.x,d.y);}
        default:{return max(d.x,d.y);}
    }
}
// How deep a point is, on a grid over the square around the outline: enough to
// pass by the waves that are not on a pixel.
const GRID=512.;
const SPAN=1.02;
fn on_grid(q:vec2f)->f32 {
    let at=(q/SPAN*0.5+0.5)*GRID;
    if any(at<vec2f(0)) || any(at>=vec2f(GRID)) {return -1e6;}
    return textureLoad(map,vec2u(at),0).r;
}

fn contour_value(p:vec2f)->f32 {
    let c=fx_bilinear(map,u.map,p,true);
    let hi=max(c.r,max(c.g,c.b)); let lo=min(c.r,min(c.g,c.b));
    switch u32(u.contour.z) {
        case 2u:{return c.r;} case 3u:{return c.g;} case 4u:{return c.b;} case 5u:{return c.a;}
        case 6u:{return fx_hsl(c.rgb).x;} case 7u:{return (hi+lo)*0.5;}
        case 8u:{return (hi-lo)/max(hi,0.0001);} case 9u:{return hi;}
        default:{return dot(c.rgb,vec3f(0.2126,0.7152,0.0722));}
    }
}
fn in_contour(rel:vec2f,turn:f32,radius:f32)->f32 {
    let scale=max(0.01,radius/max(min(u.layer.x,u.layer.y)*0.5,1.));
    let q=u.contour.xy+turned(rel,-turn)/scale;
    let r=max(1.0,u.threshold.x);
    let dxy=vec2f(r,0);
    let samples=vec4f(contour_value(q+dxy),contour_value(q-dxy),contour_value(q+dxy.yx),contour_value(q-dxy.yx));
    var value=mix(contour_value(q),dot(samples,vec4f(0.25)),saturate(u.threshold.x));
    if u.threshold.w!=0. {value=1.0-value;}
    let levels=max(1.0,u.threshold.z);
    let diff=(fract((value-u.contour.w)*levels+0.5)-0.5)/levels;
    return diff*2.0*r*scale/max(length(samples.xz-samples.yw),0.0001);
}

fn in_wave(w:Wave,p:vec2f)->f32 {
    let rel=p-w.geom.xy;
    switch u32(u.shape.y) {
        case 2u:{return in_contour(rel,w.geom.w,w.geom.z);}
        default:{return in_polygon(rel,w.geom.w,w.geom.z,u32(w.stroke.z),u32(w.stroke.w));}
    }
}

// The stroke, `width` wide inside the outline, at depth `d` in it.
fn stroke(d:f32,width:f32)->f32 {
    if d<0. || d>=width {return 0.;}
    let k=1.-2.*d/width;
    switch u32(u.shape.w) {
        case 2u:{return 1.-abs(k);}
        case 3u:{return 0.5-0.5*k;}
        case 4u:{return 0.5+0.5*k;}
        case 5u:{return exp(-4.*k*k);}
        case 6u:{return exp(-k*k);}
        case 7u:{return cos(1.5707963*k);}
        default:{return 1.;}
    }
}

// How much of wave `w` is on the pixel at `corner`, `side` ±1: its other way
// round on that axis, about the layer's edge.
fn on_pixel(w:Wave,corner:vec2f,side:vec2f)->f32 {
    let kind=u32(u.shape.y);
    let samples=u32(u.polygon.w);
    let q=f32(samples);
    let width=w.stroke.y;
    let radius=w.geom.z;
    let edge=select(vec2f(0),u.layer.xy,side>vec2f(0));
    let mirrored=side!=vec2f(0);
    let centre=corner+0.5;
    let rel=select(centre,2.*edge-centre,mirrored)-w.geom.xy;
    if kind!=2u {
        let far=length(rel);
        if far>radius*u.threshold.y+1. || far<radius*u.layer.w-width-1. {return 0.;}
    }
    // AE's samples lie at the right and top of their cells.
    let middle_at=vec2f(q+1.,q-1.)/(2.*q);
    if kind==3u {
        let at=turned(rel,-w.geom.w)/radius;
        let rough=on_grid(at)*radius;
        // As far as the middle of a grid cell can be from its corner.
        let slack=1.+0.004*radius;
        if rough< -slack || rough>width+slack {return 0.;}
        let e=nearest_edges(at);
        // Each edge's depth changes evenly over the pixel.
        let turn=select(vec2f(1),vec2f(-1),mirrored);
        let first=turned(e.first,w.geom.w)*turn;
        let second=turned(e.second,w.geom.w)*turn;
        let depths=e.depths*radius-0.5*vec2f(first.x+first.y,second.x+second.y);
        let middle=deep(e,depths+vec2f(dot(first,middle_at),dot(second,middle_at)));
        if middle< -1. || middle>width+1. {return 0.;}
        if middle>1. && middle<width-1. {return stroke(middle,width);}
        var sum=0.;
        for(var y=0u;y<samples;y++) { for(var x=0u;x<samples;x++) {
            let at=vec2f((f32(x)+0.999)/q,(f32(y)+0.001)/q);
            sum+=stroke(deep(e,depths+vec2f(dot(first,at),dot(second,at))),width);
        }}
        return sum/(q*q);
    }
    let at=corner+middle_at;
    let middle=in_wave(w,select(at,2.*edge-at,mirrored));
    if middle< -1. || middle>width+1. {return 0.;}
    if middle>1. && middle<width-1. {return stroke(middle,width);}
    var sum=0.;
    for(var y=0u;y<samples;y++) { for(var x=0u;x<samples;x++) {
        let at=corner+vec2f((f32(x)+0.999)/q,(f32(y)+0.001)/q);
        sum+=stroke(in_wave(w,select(at,2.*edge-at,mirrored)),width);
    }}
    return sum/(q*q);
}

// The first of `count` waves, large to small, with a radius under `radius`.
fn smaller_than(radius:f32,count:u32)->u32 {
    var low=0u;
    var high=count;
    while low<high {
        let middle=(low+high)/2u;
        if u.waves[middle].geom.z<radius {high=middle;} else {low=middle+1u;}
    }
    return low;
}

@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3u) {
    let p=u.roi.xy+vec2i(id.xy);
    if any(p>=u.roi.zw){return;}
    if u.shape.y==4. {
        let e=nearest_edges(((vec2f(id.xy)+0.5)/GRID-0.5)*2.*SPAN);
        textureStore(out,vec2i(id.xy),vec4f(deep(e,e.depths)));
        return;
    }
    let corner=vec2f(p);
    let sides=select(1u,9u,(u32(u.polygon.x)&2u)!=0u);
    // The waves from the last, on top, to the first: none under a full one.
    var top=u32(u.shape.x);
    var bottom=0u;
    if (u32(u.order.x)&1u)!=0u {
        // Those as large as the pixel is far, and not too large.
        let far=length(corner+0.5-u.waves[0].geom.xy);
        top=smaller_than((far-1.)/u.threshold.y,top);
        bottom=smaller_than((far+u.order.y+1.)/max(u.layer.w,1e-6),top);
    }
    var result=vec4f(0);
    for(var i=top;i>bottom && result.a<0.999;i--) {
        let w=u.waves[i-1u];
        for(var k=sides;k>0u;k--) {
            let side=vec2f(f32(k%3u),f32(((k-1u)/3u+1u)%3u))-1.;
            let alpha=on_pixel(w,corner,side)*w.stroke.x*w.color.a;
            result+=vec4f(w.color.rgb*alpha,alpha)*(1.-result.a);
        }
    }
    textureStore(out,vec2i(id.xy)+vec2i(u.order.zw),fx_stored(result,u32(u.order.x)>>1u));
}
