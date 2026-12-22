// Each workgroup follows one feature. Lost features start a new track in their tile.
@group(0) @binding(0) var previous: texture_2d<f32>;
@group(0) @binding(1) var current: texture_2d<f32>;
@group(0) @binding(2) var<storage,read_write> tracks: array<vec4f>;
struct Params { columns:u32, rows:u32, first:u32, radius:i32 }
@group(0) @binding(3) var<uniform> params:Params;
var<workgroup> peaks:array<vec4f,64>;
fn gray(tex:texture_2d<f32>, p:vec2i)->f32 {
    return dot(textureLoad(tex,p,0).rgb,vec3f(0.2126,0.7152,0.0722));
}
fn corner(p:vec2i)->f32 {
    var g=vec3f(0);
    for(var i=-2;i<=2;i+=2){for(var j=-2;j<=2;j+=2){
        let a=p+vec2i(i,j);
        let x=gray(current,a+vec2i(1,0))-gray(current,a-vec2i(1,0));
        let y=gray(current,a+vec2i(0,1))-gray(current,a-vec2i(0,1));
        g+=vec3f(x*x,x*y,y*y);
    }}
    return 0.5*(g.x+g.z-length(vec2f(g.x-g.z,2*g.y)));
}
// Compare wide patches at a coarse stride, then localize at native resolution.
// The persistent template limits accumulation of subpixel bias on long tracks.
@group(0) @binding(4) var<storage,read_write> patches: array<f32>;
@group(0) @binding(5) var linearSampler: sampler;
fn sampleGray(tex:texture_2d<f32>, p:vec2f)->f32{
    let uv=(p+0.5)/vec2f(textureDimensions(tex));
    return dot(textureSampleLevel(tex,linearSampler,uv,0.).rgb,vec3f(0.2126,0.7152,0.0722));
}
// A workgroup covers all translations of the same patch. Share the coarse
// search window (maximum 2*20+9 texels per side) across overlapping tests.
var<workgroup> search:array<f32,2401>;
var<workgroup> source:array<f32,81>;
fn windowScore(topLeft:u32,side:u32)->f32 {
    var sum=vec2f(0);var squares=vec2f(0);var product=0.;
    for(var y=0u;y<9;y++){for(var x=0u;x<9;x++){
        let pair=vec2f(source[y*9+x],search[topLeft+y*side+x]);
        sum+=pair;squares+=pair*pair;product+=pair.x*pair.y;
    }}
    let energy=max(vec2f(0),squares-sum*sum/81.);
    return (product-sum.x*sum.y/81.)*inverseSqrt(max(1e-10,energy.x*energy.y));
}
fn ncc(a:vec2i,b:vec2i,reference:i32)->f32{
    let bounds=vec2i(textureDimensions(current));
    if any(b<vec2i(6)) || any(b>=bounds-vec2i(6)){return -2;}
    var sum=vec2f(0);var squares=vec2f(0);var product=0.;
    let r=select(4,5,reference>=0);
    for(var j=-r;j<=r;j++){for(var i=-r;i<=r;i++){
        let off=vec2i(i,j);
        var pair:vec2f;
        if reference>=0 {
            pair=vec2f(patches[reference+(j+5)*11+i+5],gray(current,b+off));
        }else{
            pair=vec2f(gray(previous,a+off),gray(current,b+off));
        }
        sum+=pair;squares+=pair*pair;product+=pair.x*pair.y;
    }}
    let count=f32((2*r+1)*(2*r+1));
    let energy=max(vec2f(0),squares-sum*sum/count);
    return (product-sum.x*sum.y/count)*inverseSqrt(max(1e-10,energy.x*energy.y));
}
fn reduce(lane:u32,peak:vec4f){
    peaks[lane]=peak;
    workgroupBarrier();
    for(var step=32u;step>0;step/=2u){
        if lane<step && peaks[lane+step].z>peaks[lane].z{peaks[lane]=peaks[lane+step];}
        workgroupBarrier();
    }
}
fn subpixel(l:f32,c:f32,r:f32)->f32{
    return clamp((l-r)/(2.*min(-1e-5,l-2.*c+r)),-0.5,0.5);
}
@compute @workgroup_size(64)
fn follow(@builtin(workgroup_id) tile:vec3u,@builtin(local_invocation_index) lane:u32){
    let index=tile.y*params.columns+tile.x;
    let size=textureDimensions(current);
    let old=tracks[index];
    var best=vec4f(0,0,-2,0);
    let a=vec2i(round(old.xy));
    let stride=select(1,4,max(size.x,size.y)>512);
    let span=u32(params.radius*2+1);
    let window=span+8u;
    let bias=select(0.,0.5,stride>1);
    let followOld=params.first==0 && old.z>0;
    if followOld {
        for(var n=lane;n<81;n+=64){
            let p=a+stride*(vec2i(i32(n%9),i32(n/9))-vec2i(4));
            source[n]=sampleGray(previous,vec2f(p)+bias);
        }
        for(var n=lane;n<window*window;n+=64){
            let p=a+stride*(vec2i(i32(n%window),i32(n/window))-vec2i(params.radius+4));
            search[n]=sampleGray(current,vec2f(p)+bias);
        }
    }
    workgroupBarrier();
    if followOld {
        for(var n=lane;n<span*span;n+=64){
            let b=a+stride*vec2i(i32(n%span)-params.radius,i32(n/span)-params.radius);
            if any(b<vec2i(6)) || any(b>=vec2i(size)-vec2i(6)){continue;}
            let score=windowScore(n%span+n/span*window,window);
            if score>best.z{best=vec4f(vec2f(b),score,0);}
        }
    }
    reduce(lane,best);
    let coarse=peaks[0];
    workgroupBarrier();
    let baseIndex=i32(index)*121;
    // Reload at native resolution. The dense fallback and the refinement
    // near a coarse peak use the same template and share overlapping pixels.
    let dense=followOld && stride>1 && coarse.z<0.5;
    let radius=min(3,stride);
    let side=2*radius+1;
    let localSide=select(side+8,29,dense);
    let center=select(vec2i(coarse.xy),a,dense);
    if dense || coarse.z>0.2 {
        for(var n=i32(lane);n<81;n+=64){
            source[n]=gray(previous,a+vec2i(n%9,n/9)-vec2i(4));
        }
        for(var n=i32(lane);n<localSide*localSide;n+=64){
            let p=center+vec2i(n%localSide,n/localSide)-vec2i(localSide/2);
            search[n]=gray(current,clamp(p,vec2i(0),vec2i(size)-vec2i(1)));
        }
    }
    workgroupBarrier();
    best=vec4f(0,0,-2,0);
    if coarse.z>0.2 && i32(lane)<side*side {
        let offset=vec2i(i32(lane)%side,i32(lane)/side);
        let b=vec2i(coarse.xy)+offset-vec2i(radius);
        if all(b>=vec2i(6)) && all(b<vec2i(size)-vec2i(6)){
            // A weak coarse match may still be far outside the dense window.
            if dense {
                best=vec4f(vec2f(b),ncc(a,b,-1),0);
            }else{
                let score=windowScore(u32(offset.x+offset.y*localSide),u32(localSide));
                best=vec4f(vec2f(b),score,0);
            }
        }
    }
    if dense {
        for(var n=lane;n<441;n+=64){
            let b=a+vec2i(i32(n%21)-10,i32(n/21)-10);
            if any(b<vec2i(6)) || any(b>=vec2i(size)-vec2i(6)){continue;}
            let score=windowScore(n%21+n/21*29,29);
            if score>best.z{best=vec4f(vec2f(b),score,0);}
        }
    }
    reduce(lane,best);
    let local=peaks[0];
    workgroupBarrier();
    best=vec4f(0,0,-2,0);
    if local.z>0.5 && lane<9 {
        let b=vec2i(local.xy)+vec2i(i32(lane)%3-1,i32(lane)/3-1);
        best=vec4f(vec2f(b),ncc(a,b,baseIndex),0);
    }
    reduce(lane,best);
    let anchored=peaks[0].z>=0.75;
    let matched=select(local,peaks[0],anchored);
    workgroupBarrier();
    let lo=tile.xy*size/vec2u(params.columns,params.rows);
    let hi=(tile.xy+1u)*size/vec2u(params.columns,params.rows);
    best=vec4f(0,0,-2,1);
    if matched.z<0.75{
        let width=max(1u,hi.x-lo.x);
        let jump=max(1u,(max(hi.x-lo.x,hi.y-lo.y)+31u)/32u);
        let samples=(width+jump-1)/jump;
        for(var n=lane;n<samples*((hi.y-lo.y+jump-1)/jump);n+=64){
            let p=vec2i(lo+vec2u(n%samples,n/samples)*jump);
            if all(p>=vec2i(7)) && all(p<vec2i(size)-vec2i(7)){
                let score=corner(p);
                if score>best.z{best=vec4f(vec2f(p),score,1);}
            }
        }
    }
    reduce(lane,best);
    if lane==0 {
        if matched.z>=0.75 {
            let b=vec2i(matched.xy);
            let key=select(-1,baseIndex,anchored);
            let sub=vec2f(
                subpixel(ncc(a,b-vec2i(1,0),key),matched.z,ncc(a,b+vec2i(1,0),key)),
                subpixel(ncc(a,b-vec2i(0,1),key),matched.z,ncc(a,b+vec2i(0,1),key)));
            let offset=select(old.xy-round(old.xy),vec2f(0),anchored);
            tracks[index]=vec4f(matched.xy+sub+offset,matched.z,0);
        }else{
            let p=peaks[0];
            tracks[index]=vec4f(p.xy,select(-1.,p.z,p.z>0.0005),1.);
        }
    }
    storageBarrier();
    if !anchored && tracks[index].z>0 {
        for(var n=i32(lane);n<121;n+=64){
            let off=vec2f(f32(n%11-5),f32(n/11-5));
            patches[baseIndex+n]=sampleGray(current,tracks[index].xy+off);
        }
    }
}
