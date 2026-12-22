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
    // Pre-blur, tolerance, contour, inverted.
    threshold:vec4f,
    // The layer's size; how far its outline reaches in radii; points of a mask.
    layer:vec4f,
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

// The same for a mask's outline, any shape: the distance to it.
fn in_mask(rel:vec2f,turn:f32,radius:f32)->f32 {
    let q=turned(rel,-turn)/radius;
    let count=u32(u.layer.w);
    var inside=false;
    var best=1e12;
    var a=point(count-1u);
    for(var i=0u;i<count;i++) {
        let b=point(i);
        let e=b-a;
        let v=q-a;
        let off=v-e*saturate(dot(v,e)/max(dot(e,e),1e-12));
        best=min(best,dot(off,off));
        if (a.y>q.y)!=(b.y>q.y) && q.x<e.x*(q.y-a.y)/e.y+a.x {inside=!inside;}
        a=b;
    }
    return select(-1.,1.,inside)*sqrt(best)*radius;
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
        case 3u:{return in_mask(rel,w.geom.w,w.geom.z);}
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
    let edge=select(vec2f(0),u.layer.xy,side>vec2f(0));
    let mirrored=side!=vec2f(0);
    let middle_at=corner+0.5;
    let here=select(middle_at,2.*edge-middle_at,mirrored);
    if kind!=2u && any(abs(here-w.geom.xy)>vec2f(w.geom.z*u.layer.z+1.)) {return 0.;}
    // AE's samples lie at the right and top of their cells.
    let at=corner+vec2f(q+1.,q-1.)/(2.*q);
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

@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3u) {
    let p=u.roi.xy+vec2i(id.xy);
    if any(p>=u.roi.zw){return;}
    let corner=vec2f(p);
    let sides=select(1u,9u,(u32(u.polygon.x)&2u)!=0u);
    var result=vec4f(0);
    for(var i=0u;i<u32(u.shape.x);i++){
        let w=u.waves[i];
        for(var k=0u;k<sides;k++) {
            let side=vec2f(f32((k+1u)%3u),f32((k/3u+1u)%3u))-1.;
            let alpha=on_pixel(w,corner,side)*w.stroke.x*w.color.a;
            result=vec4f(w.color.rgb*alpha,alpha)+result*(1.0-alpha);
        }
    }
    textureStore(out,vec2i(id.xy),result);
}
