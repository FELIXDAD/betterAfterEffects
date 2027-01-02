// Draw only on visible fragments. The blend state retains both the silhouette
// coverage from the camera pass and the transparency of cut-out textures.
struct Record { data: array<vec4<f32>,18>, }
@group(0) @binding(0) var<storage, read> styles: array<Record>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(vec2<f32>(f32((i<<1u)&2u),f32(i&2u))*2.0-1.0,0.0,1.0);
}
fn normal(p: vec2<f32>) -> vec3<f32> {
    let z=1.0-abs(p.x)-abs(p.y);
    let xy=p+select(vec2<f32>(1.0),vec2<f32>(-1.0),p>=vec2<f32>(0.0))*max(-z,0.0);
    return normalize(vec3<f32>(xy,z));
}
fn width(w:f32,zoom:f32)->f32{
    return select(w,-w*zoom,w<0.0);
}
fn fetch(p:vec2<i32>)->vec4<f32>{
    if any(p<vec2<i32>(0)) || any(p>=vec2<i32>(textureDimensions(features))) {return vec4<f32>(0.0);}
    return textureLoad(features,p,0);
}
@fragment
fn fs(@builtin(position) position:vec4<f32>)->@location(0) vec4<f32>{
    let p=vec2<i32>(position.xy);
    var here=fetch(p);
    var fringe=0.0;
    for(var i=1; i<nsamples; i++){
        let sub=textureLoad(features,p,i);
        if here.z==0.0 {here=sub;}
        if sub.z==0.0 || fetch(p).z==0.0 {fringe=1.0;}
    }
    if here.z<1.0 {discard;}
    let s=styles[u32(here.z)-1u];
    let zoom=s.data[9].w/max(abs(here.w),0.001);
    let widths=vec3<f32>(width(s.data[10].w,zoom),width(s.data[11].w,zoom),width(s.data[12].w,zoom));
    let radius=min(ceil(max(widths.x,max(widths.y,widths.z)*0.5)),32.0);
    if radius<1.0 {discard;}
    let cos_angle=s.data[13].x;
    let n=normal(here.xy);
    var result=vec3<f32>(fringe*min(1.0,widths.x),0.0,0.0);
    let r=i32(radius);
    for(var y= -r;y<=r;y++){
        for(var x= -r;x<=r;x++){
            let ds=x*x+y*y;
            if ds==0 || f32(ds)>(radius+0.5)*(radius+0.5) {continue;}
            let delta=vec2<i32>(x,y);
            let d=sqrt(f32(ds));
            let other=fetch(p+delta);
            if other.z<1.0 {
                result.x=max(result.x, widths.x+1.0-d);
            } else if other.z!=here.z {
                result.z=max(result.z, widths.z*0.5+1.0-d);
            } else if widths.y>0.0 && dot(n,normal(other.xy))<cos_angle {
                result.y=max(result.y, widths.y*0.5+1.0-d);
            }
        }
    }
    let coverage=clamp(result,vec3<f32>(0.0),vec3<f32>(1.0));
    var ink=vec4<f32>(0.0);
    for (var k=2; k>=0; k--){
        let alpha=coverage[k];
        ink=vec4<f32>(s.data[10+k].rgb,1.0)*alpha + ink*(1.0-alpha);
    }
    return ink;
}
