struct Params {
    ref_center: vec2<i32>, origin: vec2<i32>,
    feature: vec2<i32>, grid: vec2<u32>,
    channel: u32, subpixel: u32, enhance: u32, radius: i32,
    ref_field:u32, cur_field:u32, _pad:vec2<u32>,
}
@group(0) @binding(0) var reference: texture_2d<f32>;
@group(0) @binding(1) var current: texture_2d<f32>;
@group(0) @binding(2) var<uniform> p: Params;
@group(0) @binding(3) var<storage,read_write> scores: array<f32>;
@group(0) @binding(4) var<storage,read_write> result: vec4<f32>;

// Reconstruct the missing scan lines from adjacent lines of the same field.
fn raw(tex:texture_2d<f32>, at:vec2<i32>, field:u32)->vec3<f32>{
    let lim=vec2<i32>(textureDimensions(tex))-1;
    let q=clamp(at,vec2<i32>(0),lim);
    if field==0u || u32(q.y%2)==field-1u || lim.y==0{return textureLoad(tex,q,0).rgb;}
    let y0=select(q.y-1,q.y+1,q.y==0);
    let y1=select(q.y+1,q.y-1,q.y==lim.y);
    return 0.5*(textureLoad(tex,vec2<i32>(q.x,y0),0).rgb+textureLoad(tex,vec2<i32>(q.x,y1),0).rgb);
}
fn pixel(tex:texture_2d<f32>, at:vec2<i32>,field:u32) -> vec3<f32> {
    var rgb=raw(tex,at,field);
    if p.enhance!=0u {
        let dx=vec2<i32>(p.radius,0);let dy=vec2<i32>(0,p.radius);
        let surround=raw(tex,at+dx,field)+raw(tex,at-dx,field)+raw(tex,at+dy,field)+raw(tex,at-dy,field);
        let blur=(rgb*4.0+surround)*0.125;
        rgb=select(2.0*rgb-blur,blur,p.enhance==1u);
    }
    if p.channel==1u {return vec3<f32>(dot(rgb,vec3<f32>(0.2126,0.7152,0.0722)));}
    if p.channel==2u {
        let hi=max(max(rgb.r,rgb.g),rgb.b);
        return vec3<f32>((hi-min(min(rgb.r,rgb.g),rgb.b))/max(hi,1e-7));
    }
    return rgb;
}
// One invocation per candidate translation. Ignore windows crossing an image edge.
@compute @workgroup_size(8,8)
fn correlate(@builtin(global_invocation_id) id:vec3<u32>) {
    if any(id.xy>=p.grid){return;}
    let idx=id.y*p.grid.x+id.x;
    let a0=p.ref_center-p.feature/2;
    let b0=p.origin+vec2<i32>(id.xy)-p.feature/2;
    if any(min(a0,b0)<vec2<i32>(0)) || any(a0+p.feature>vec2<i32>(textureDimensions(reference))) ||
        any(b0+p.feature>vec2<i32>(textureDimensions(current))) {scores[idx]=-2;return;}
    var a=vec3<f32>(0); var b=vec3<f32>(0);
    var aa=0.0;var bb=0.0;var ab=0.0;
    for(var y=0;y<p.feature.y;y++){for(var x=0;x<p.feature.x;x++){
        let u=pixel(reference,a0+vec2<i32>(x,y),p.ref_field);let v=pixel(current,b0+vec2<i32>(x,y),p.cur_field);
        a+=u;b+=v;aa+=dot(u,u);bb+=dot(v,v);ab+=dot(u,v);
    }}
    let inv=1.0/f32(p.feature.x*p.feature.y);
    let va=aa-dot(a,a)*inv;let vb=bb-dot(b,b)*inv;
    if min(va,vb)<=0.00001 {scores[idx]=-2;return;}
    scores[idx]=clamp((ab-dot(a,b)*inv)*inverseSqrt(va*vb),-1.0,1.0);
}
// The peak of the parabola through three scores: how far it is from the
// middle one, and how much higher.
fn parabola(a:f32,b:f32,c:f32)->vec2<f32> {
    let denom=a-2*b+c;
    if min(a,c)< -1.0 || denom>= -1e-7{return vec2<f32>(0);}
    let off=clamp(0.5*(a-c)/denom,-0.5,0.5);
    return vec2<f32>(off,0.25*(c-a)*off);
}
const LANES=64u;
// The most pixels of a feature that place it between pixels.
const PIXELS=16384.0;
var<workgroup> best:array<f32,LANES>;
var<workgroup> index:array<u32,LANES>;
var<workgroup> whole:vec2<i32>;
// Per lane, over the feature: the reference t, the slopes x and y and the
// frame i (summed in rgb, their squares in a), then their products.
struct Sums { t:vec4<f32>, x:vec4<f32>, y:vec4<f32>, i:vec4<f32>, own:vec4<f32>, both:vec4<f32>, }
var<workgroup> sums:array<Sums,LANES>;
// How far the feature is from the whole pixel it matches best at, and
// whether its picture tells: the frame there is the reference, brighter or
// darker, plus some of its slopes (the mean of both pictures').
fn between(lane:u32)->vec3<f32> {
    let stride=max(1,i32(ceil(sqrt(f32(p.feature.x*p.feature.y)/PIXELS))));
    let cells=(p.feature+stride-1)/stride;
    let a0=p.ref_center-p.feature/2;
    let b0=workgroupUniformLoad(&whole)-p.feature/2;
    let dx=vec2<i32>(1,0);let dy=vec2<i32>(0,1);
    var s=Sums();
    for(var n=i32(lane);n<cells.x*cells.y;n+=i32(LANES)){
        let at=vec2<i32>(n%cells.x,n/cells.x)*stride;let a=a0+at;let b=b0+at;
        let t=pixel(reference,a,p.ref_field);
        let i=pixel(current,b,p.cur_field);
        let x=0.25*(pixel(reference,a+dx,p.ref_field)-pixel(reference,a-dx,p.ref_field)
            +pixel(current,b+dx,p.cur_field)-pixel(current,b-dx,p.cur_field));
        let y=0.25*(pixel(reference,a+dy,p.ref_field)-pixel(reference,a-dy,p.ref_field)
            +pixel(current,b+dy,p.cur_field)-pixel(current,b-dy,p.cur_field));
        s.t+=vec4<f32>(t,dot(t,t));s.x+=vec4<f32>(x,dot(x,x));
        s.y+=vec4<f32>(y,dot(y,y));s.i+=vec4<f32>(i,dot(i,i));
        s.own+=vec4<f32>(dot(t,x),dot(t,y),dot(x,y),0);
        s.both+=vec4<f32>(dot(t,i),dot(x,i),dot(y,i),0);
    }
    sums[lane]=s;
    for(var step=LANES/2u;step>0u;step/=2u){
        workgroupBarrier();
        if lane<step {
            let o=sums[lane+step];
            s.t+=o.t;s.x+=o.x;s.y+=o.y;s.i+=o.i;s.own+=o.own;s.both+=o.both;
            sums[lane]=s;
        }
    }
    let n=1.0/f32(cells.x*cells.y);
    let t=s.t.rgb;let x=s.x.rgb;let y=s.y.rgb;let i=s.i.rgb;
    let tt=s.t.a-dot(t,t)*n;let xx=s.x.a-dot(x,x)*n;let yy=s.y.a-dot(y,y)*n;
    let tx=s.own.x-dot(t,x)*n;let ty=s.own.y-dot(t,y)*n;let xy=s.own.z-dot(x,y)*n;
    let to=vec3<f32>(s.both.x-dot(t,i)*n,s.both.y-dot(x,i)*n,s.both.z-dot(y,i)*n);
    let m=mat3x3<f32>(vec3<f32>(tt,tx,ty),vec3<f32>(tx,xx,xy),vec3<f32>(ty,xy,yy));
    let light=determinant(mat3x3<f32>(to,m[1],m[2]));
    if determinant(m)<=1e-4*tt*xx*yy || light<=0.0 {return vec3<f32>(0);}
    let off=vec2<f32>(determinant(mat3x3<f32>(m[0],to,m[2])),determinant(mat3x3<f32>(m[0],m[1],to)))/light;
    return vec3<f32>(-off,select(0.0,1.0,all(abs(off)<=vec2<f32>(1.0))));
}
@compute @workgroup_size(LANES)
fn peak(@builtin(local_invocation_index) lane:u32){
    let count=p.grid.x*p.grid.y;
    var most= -3.0;var spot=0u;
    for(var i=lane;i<count;i+=LANES){
        if scores[i]>most {most=scores[i];spot=i;}
    }
    best[lane]=most;index[lane]=spot;
    for(var step=LANES/2u;step>0u;step/=2u){
        workgroupBarrier();
        if lane<step && (best[lane+step]>best[lane] || (best[lane+step]==best[lane] && index[lane+step]<index[lane])){
            best[lane]=best[lane+step];index[lane]=index[lane+step];
        }
    }
    var score= -3.0;var off=vec2<f32>(0);
    if lane==0u {
        score=best[0];let at=index[0];let x=at%p.grid.x;let y=at/p.grid.x;
        whole=p.origin+vec2<i32>(vec2<u32>(x,y));
        if p.subpixel!=0u && score>= -1.0 {
            var peak_x=vec2<f32>(0);var peak_y=vec2<f32>(0);
            if x>0u && x+1u<p.grid.x {peak_x=parabola(scores[at-1u],score,scores[at+1u]);}
            if y>0u && y+1u<p.grid.y {peak_y=parabola(scores[at-p.grid.x],score,scores[at+p.grid.x]);}
            off=vec2<f32>(peak_x.x,peak_y.x);
            score=min(score+peak_x.y+peak_y.y,1.0);
        }
    }
    if p.subpixel!=0u {
        let found=between(lane);
        if lane==0u && score>= -1.0 && found.z>0.0 {off=found.xy;}
    }
    if lane==0u {result=vec4<f32>(vec2<f32>(whole)+off,score,0);}
}
