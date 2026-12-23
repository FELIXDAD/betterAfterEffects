// A feature around `ref_center` of the reference, tried at `grid` places of
// the frame from `origin` on.
struct Region {
    ref_center: vec2<i32>, origin: vec2<i32>,
    feature: vec2<i32>, grid: vec2<i32>,
    channel: u32, subpixel: u32, enhance: u32, radius: i32,
    ref_field: u32, cur_field: u32, step: i32, whole: u32,
    // Where its values begin: the reference's, the frame's, the scores; and
    // how many pixels apart those of `near` and `peak` are.
    refs: u32, small: u32, scores: u32, near_stride: i32,
    // Its first workgroup of TAKE, FAR, TAKE_NEAR and NEAR.
    first: vec4<u32>,
    peak_stride: i32, pad0: u32, pad1: u32, pad2: u32,
}
const TAKE=0u;const FAR=1u;const TAKE_NEAR=2u;const NEAR=3u;
struct Chunk { first:u32, count:u32, region:u32, }
// The frame, or the reference in `take_reference`.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<uniform> regions: array<Region,8>;
@group(0) @binding(2) var<uniform> chunk: Chunk;
@group(0) @binding(3) var<storage,read_write> scores: array<f32>;
@group(0) @binding(4) var<storage,read_write> results: array<vec4<f32>>;
// Pixels as they are compared, one value each or three (RGB), in rows: the
// feature by blocks of `step` pixels, some of it for `near` and for `peak`.
@group(0) @binding(5) var<storage,read_write> refs: array<f32>;
// The searched part of the frame by the same blocks, then what `near` compares.
@group(0) @binding(6) var<storage,read_write> small: array<f32>;
var<private> p: Region;

// Reconstruct the missing scan lines from adjacent lines of the same field.
fn raw(at:vec2<i32>, field:u32)->vec3<f32>{
    let lim=vec2<i32>(textureDimensions(picture))-1;
    let q=clamp(at,vec2<i32>(0),lim);
    if field==0u || u32(q.y%2)==field-1u || lim.y==0{return textureLoad(picture,q,0).rgb;}
    let y0=select(q.y-1,q.y+1,q.y==0);
    let y1=select(q.y+1,q.y-1,q.y==lim.y);
    return 0.5*(textureLoad(picture,vec2<i32>(q.x,y0),0).rgb+textureLoad(picture,vec2<i32>(q.x,y1),0).rgb);
}
fn pixel(at:vec2<i32>,field:u32) -> vec3<f32> {
    var rgb=raw(at,field);
    if p.enhance!=0u {
        let dx=vec2<i32>(p.radius,0);let dy=vec2<i32>(0,p.radius);
        let surround=raw(at+dx,field)+raw(at-dx,field)+raw(at+dy,field)+raw(at-dy,field);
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
// How many values a pixel has.
fn values()->u32 {return select(1u,3u,p.channel==0u);}
fn keep_ref(n:u32, v:vec3<f32>) {
    let at=p.refs+n*values();
    refs[at]=v.r;
    if p.channel==0u {refs[at+1u]=v.g;refs[at+2u]=v.b;}
}
fn keep_small(n:u32, v:vec3<f32>) {
    let at=p.small+n*values();
    small[at]=v.r;
    if p.channel==0u {small[at+1u]=v.g;small[at+2u]=v.b;}
}
fn blocks()->vec2<i32> {return p.feature/p.step;}
fn far_grid()->vec2<i32> {return (p.grid+p.step-1)/p.step;}
fn near_cells()->vec2<i32> {return (p.feature+p.near_stride-1)/p.near_stride;}
fn peak_cells()->vec2<i32> {return (p.feature+p.peak_stride-1)/p.peak_stride;}
fn area(v:vec2<i32>)->u32 {return u32(v.x)*u32(v.y);}
fn cell(n:u32, width:i32)->vec2<i32> {return vec2<i32>(vec2<u32>(n%u32(width),n/u32(width)));}
// The mean of the block at `at`.
fn block(at:vec2<i32>, field:u32)->vec3<f32> {
    var sum=vec3<f32>(0);
    for(var n=0;n<p.step*p.step;n++){sum+=pixel(at+vec2<i32>(n%p.step,n/p.step),field);}
    return sum*(1.0/f32(p.step*p.step));
}
// The region a workgroup of a pass is for.
fn region_of(group:u32, pass_index:u32)->u32 {
    var n=0u;
    for(var i=1u;i<min(chunk.count,8u);i++){if regions[i].first[pass_index]<=group {n=i;}}
    return n;
}
// Which place of a grid `width` wide, by tiles of 8 by 8.
fn tiled(group:u32, lane:u32, width:i32)->vec2<i32> {
    let tiles=(u32(width)+7u)/8u;
    return vec2<i32>(8u*vec2<u32>(group%tiles,group/tiles)+vec2<u32>(lane%8u,lane/8u));
}

// All that is compared of the reference; it stays while the reference does.
@compute @workgroup_size(64)
fn take_reference(@builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_index) lane:u32) {
    p=regions[chunk.region];
    let n=(chunk.first+group.x)*64u+lane;
    let a0=p.ref_center-p.feature/2;let field=p.ref_field;
    let cells=blocks();let far=area(cells);
    if n<far {keep_ref(n,block(a0+cell(n,cells.x)*p.step,field));return;}
    let near=select(0u,area(near_cells()),p.step>1);
    if n<far+near {keep_ref(n,pixel(a0+cell(n-far,near_cells().x)*p.near_stride,field));return;}
    let k=n-far-near;let first=far+near+3u*k;
    if p.subpixel==0u || k>=area(peak_cells()) {return;}
    let at=a0+cell(k,peak_cells().x)*p.peak_stride;
    let dx=vec2<i32>(1,0);let dy=vec2<i32>(0,1);
    keep_ref(first,pixel(at,field));
    keep_ref(first+1u,pixel(at+dx,field)-pixel(at-dx,field));
    keep_ref(first+2u,pixel(at+dy,field)-pixel(at-dy,field));
}
@compute @workgroup_size(64)
fn take_frame(@builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_index) lane:u32) {
    let at_group=chunk.first+group.x;
    p=regions[region_of(at_group,TAKE)];
    let size=blocks()+far_grid()-1;let at=tiled(at_group-p.first[TAKE],lane,size.x);
    if any(at>=size){return;}
    keep_small(u32(at.y*size.x+at.x),block(p.origin-p.feature/2+at*p.step,p.cur_field));
}
// Whether the feature with its center at `at` is all inside both pictures.
fn inside(at:vec2<i32>)->bool {
    let b0=at-p.feature/2;
    return p.whole!=0u && all(b0>=vec2<i32>(0)) && all(b0+p.feature<=vec2<i32>(textureDimensions(picture)));
}
// How alike two patches of `n` pixels are, by their sums and products.
fn alike(a:vec3<f32>, b:vec3<f32>, aa:f32, bb:f32, ab:f32, n:i32)->f32 {
    let inv=1.0/f32(n);
    let va=aa-dot(a,a)*inv;let vb=bb-dot(b,b)*inv;
    if min(va,vb)<=0.00001 {return -2.0;}
    return clamp((ab-dot(a,b)*inv)*inverseSqrt(va*vb),-1.0,1.0);
}
// Values per pixel, known when compiled: the comparing is most of the work.
override VALUES:u32=1u;
fn ref_at(at:u32)->vec3<f32> {
    if VALUES==1u {return vec3<f32>(refs[at]);}
    return vec3<f32>(refs[at],refs[at+1u],refs[at+2u]);
}
fn small_at(at:u32)->vec3<f32> {
    if VALUES==1u {return vec3<f32>(small[at]);}
    return vec3<f32>(small[at],small[at+1u],small[at+2u]);
}
// Compares `cells` values of the reference from `r0` with those of the frame
// from `s0`, whose rows are `wide`. Eight are read at a time: a place is one
// long chain of sums, and most of its time was waiting for the next pixel.
fn compare(r0:u32, s0:u32, cells:vec2<i32>, wide:i32)->f32 {
    var a=vec3<f32>(0); var b=vec3<f32>(0);
    var aa=0.0;var bb=0.0;var ab=0.0;
    let w=u32(cells.x);let c=VALUES;
    for(var y=0u;y<u32(cells.y);y++){
        let i=r0+y*w*c;let j=s0+y*u32(wide)*c;
        var x=0u;
        for(;x+8u<=w;x+=8u){
            let i0=i+x*c;let j0=j+x*c;
            let u0=ref_at(i0);let u1=ref_at(i0+c);let u2=ref_at(i0+2u*c);let u3=ref_at(i0+3u*c);
            let u4=ref_at(i0+4u*c);let u5=ref_at(i0+5u*c);let u6=ref_at(i0+6u*c);let u7=ref_at(i0+7u*c);
            let v0=small_at(j0);let v1=small_at(j0+c);let v2=small_at(j0+2u*c);let v3=small_at(j0+3u*c);
            let v4=small_at(j0+4u*c);let v5=small_at(j0+5u*c);let v6=small_at(j0+6u*c);let v7=small_at(j0+7u*c);
            a+=u0;a+=u1;a+=u2;a+=u3;a+=u4;a+=u5;a+=u6;a+=u7;
            b+=v0;b+=v1;b+=v2;b+=v3;b+=v4;b+=v5;b+=v6;b+=v7;
            aa+=dot(u0,u0);aa+=dot(u1,u1);aa+=dot(u2,u2);aa+=dot(u3,u3);
            aa+=dot(u4,u4);aa+=dot(u5,u5);aa+=dot(u6,u6);aa+=dot(u7,u7);
            bb+=dot(v0,v0);bb+=dot(v1,v1);bb+=dot(v2,v2);bb+=dot(v3,v3);
            bb+=dot(v4,v4);bb+=dot(v5,v5);bb+=dot(v6,v6);bb+=dot(v7,v7);
            ab+=dot(u0,v0);ab+=dot(u1,v1);ab+=dot(u2,v2);ab+=dot(u3,v3);
            ab+=dot(u4,v4);ab+=dot(u5,v5);ab+=dot(u6,v6);ab+=dot(u7,v7);
        }
        for(;x<w;x++){
            let u=ref_at(i+x*c);let v=small_at(j+x*c);
            a+=u;b+=v;aa+=dot(u,u);bb+=dot(v,v);ab+=dot(u,v);
        }
    }
    return alike(a,b,aa,bb,ab,cells.x*cells.y);
}
// One invocation per place, or in a large region per `step`th place, by
// blocks. Ignore windows crossing an image edge.
@compute @workgroup_size(64)
fn correlate(@builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_index) lane:u32) {
    let at_group=chunk.first+group.x;
    p=regions[region_of(at_group,FAR)];
    let grid=far_grid();let place=tiled(at_group-p.first[FAR],lane,grid.x);
    if any(place>=grid){return;}
    let idx=p.scores+u32(place.y*grid.x+place.x);
    if !inside(p.origin+place*p.step) {scores[idx]=-2;return;}
    let wide=blocks().x+grid.x-1;
    scores[idx]=compare(p.refs,p.small+u32(place.y*wide+place.x)*VALUES,blocks(),wide);
}
struct Places { origin:vec2<i32>, grid:vec2<i32>, }
// All places, or in a large region those around the best block.
fn places(found:vec2<f32>)->Places {
    if p.step==1 {return Places(p.origin,p.grid);}
    let grid=min(vec2<i32>(2*p.step+1),p.grid);
    let last=p.origin+p.grid-grid;
    return Places(clamp(vec2<i32>(found)-p.step,p.origin,last),grid);
}
// Where the frame's values for `near` begin.
fn near_small()->u32 {return area(blocks()+far_grid()-1);}
// What is compared at each place around the best block, place by place.
@compute @workgroup_size(64)
fn take_near(@builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_index) lane:u32) {
    let at_group=chunk.first+group.x;let r=region_of(at_group,TAKE_NEAR);
    p=regions[r];
    let tried=places(results[r].xy);let cells=near_cells();let each=area(cells);
    let n=(at_group-p.first[TAKE_NEAR])*64u+lane;
    if n>=each*area(tried.grid) {return;}
    let b0=tried.origin+cell(n/each,tried.grid.x)-p.feature/2;
    keep_small(near_small()+n,pixel(b0+cell(n%each,cells.x)*p.near_stride,p.cur_field));
}
@compute @workgroup_size(64)
fn correlate_near(@builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_index) lane:u32) {
    let at_group=chunk.first+group.x;let r=region_of(at_group,NEAR);
    p=regions[r];
    let tried=places(results[r].xy);let place=tiled(at_group-p.first[NEAR],lane,tried.grid.x);
    if any(place>=tried.grid){return;}
    let n=u32(place.y*tried.grid.x+place.x);
    if !inside(tried.origin+place) {scores[p.scores+n]=-2;return;}
    let cells=near_cells();
    let mine=p.small+(near_small()+n*area(cells))*VALUES;
    scores[p.scores+n]=compare(p.refs+area(blocks())*VALUES,mine,cells,cells.x);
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
var<workgroup> best:array<f32,LANES>;
var<workgroup> index:array<u32,LANES>;
var<workgroup> whole:vec2<i32>;
// Per lane, over the feature: the reference t, the slopes x and y and the
// frame i (summed in rgb, their squares in a), then their products.
struct Sums { t:vec4<f32>, x:vec4<f32>, y:vec4<f32>, i:vec4<f32>, own:vec4<f32>, both:vec4<f32>, }
var<workgroup> sums:array<Sums,LANES>;
fn peak_ref(n:u32)->vec3<f32> {
    let at=p.refs+n*values();let v=refs[at];
    if p.channel!=0u {return vec3<f32>(v);}
    return vec3<f32>(v,refs[at+1u],refs[at+2u]);
}
// How far the feature is from the whole pixel it matches best at, and
// whether its picture tells: the frame there is the reference, brighter or
// darker, plus some of its slopes (the mean of both pictures').
fn between(lane:u32)->vec3<f32> {
    let cells=peak_cells();
    let first=area(blocks())+select(0u,area(near_cells()),p.step>1);
    let b0=workgroupUniformLoad(&whole)-p.feature/2;
    let dx=vec2<i32>(1,0);let dy=vec2<i32>(0,1);
    var s=Sums();
    for(var n=i32(lane);n<cells.x*cells.y;n+=i32(LANES)){
        let b=b0+vec2<i32>(n%cells.x,n/cells.x)*p.peak_stride;let k=first+3u*u32(n);
        let t=peak_ref(k);
        let i=pixel(b,p.cur_field);
        let x=0.25*(peak_ref(k+1u)+pixel(b+dx,p.cur_field)-pixel(b-dx,p.cur_field));
        let y=0.25*(peak_ref(k+2u)+pixel(b+dy,p.cur_field)-pixel(b-dy,p.cur_field));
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
// The best of the region's first `count` scores, in best[0] and index[0].
fn find_best(lane:u32, count:u32) {
    var score= -3.0;var at=0u;
    for(var i=lane;i<count;i+=LANES){
        let found=scores[p.scores+i];
        if found>score {score=found;at=i;}
    }
    best[lane]=score;index[lane]=at;
    for(var step=LANES/2u;step>0u;step/=2u){
        workgroupBarrier();
        if lane<step && (best[lane+step]>best[lane] || (best[lane+step]==best[lane] && index[lane+step]<index[lane])){
            best[lane]=best[lane+step];index[lane]=index[lane+step];
        }
    }
}
// One workgroup per region, also in `peak`.
@compute @workgroup_size(LANES)
fn peak_far(@builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_index) lane:u32) {
    p=regions[group.x];
    let grid=vec2<u32>(far_grid());
    find_best(lane,grid.x*grid.y);
    if lane!=0u {return;}
    let at=vec2<i32>(vec2<u32>(index[0]%grid.x,index[0]/grid.x));
    results[group.x]=vec4<f32>(vec2<f32>(p.origin+at*p.step),best[0],0);
}
@compute @workgroup_size(LANES)
fn peak(@builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_index) lane:u32){
    p=regions[group.x];let subpixel=regions[group.x].subpixel!=0u;
    let tried=places(results[group.x].xy);let grid=vec2<u32>(tried.grid);
    find_best(lane,grid.x*grid.y);
    var score= -3.0;var off=vec2<f32>(0);
    if lane==0u {
        score=best[0];let at=index[0];let x=at%grid.x;let y=at/grid.x;let first=p.scores;
        whole=tried.origin+vec2<i32>(vec2<u32>(x,y));
        if subpixel && score>= -1.0 {
            var peak_x=vec2<f32>(0);var peak_y=vec2<f32>(0);
            if x>0u && x+1u<grid.x {peak_x=parabola(scores[first+at-1u],score,scores[first+at+1u]);}
            if y>0u && y+1u<grid.y {peak_y=parabola(scores[first+at-grid.x],score,scores[first+at+grid.x]);}
            off=vec2<f32>(peak_x.x,peak_y.x);
            score=min(score+peak_x.y+peak_y.y,1.0);
        }
    }
    if subpixel {
        let found=between(lane);
        if lane==0u && score>= -1.0 && found.z>0.0 {off=found.xy;}
    }
    if lane==0u {results[group.x]=vec4<f32>(vec2<f32>(whole)+off,score,0);}
}
