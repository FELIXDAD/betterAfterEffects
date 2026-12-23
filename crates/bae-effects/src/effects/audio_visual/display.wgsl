struct Settings {
  input_rect:vec4<i32>, output_rect:vec4<i32>, inner:vec4<f32>, outer:vec4<f32>,
  radius:f32, softness:f32, composite:u32, blend:u32, count:u32, store:u32, pad1:u32, pad2:u32,
}
struct Node { bounds:vec4<f32>, segment:vec4<f32>, traversal:vec4<f32> }
@group(0) @binding(0) var<uniform> u:Settings;
@group(0) @binding(1) var source:texture_2d<f32>;
@group(0) @binding(2) var<storage,read> nodes:array<Node>;
@group(0) @binding(3) var result:texture_storage_2d<WORKING_FORMAT,write>;

// AE turns the hue in HSV, keeping saturation and value.
fn hue(rgb:vec3<f32>, turns:f32)->vec3<f32>{
  let v=max(rgb.r,max(rgb.g,rgb.b));
  let c=v-min(rgb.r,min(rgb.g,rgb.b));
  if turns==0.0 || c<=0.0 {return rgb;}
  var h:f32;
  if v==rgb.r {h=(rgb.g-rgb.b)/c;}
  else if v==rgb.g {h=2.0+(rgb.b-rgb.r)/c;}
  else {h=4.0+(rgb.r-rgb.g)/c;}
  h=fract(h/6.0+turns)*6.0;
  let k=(vec3<f32>(5.0,3.0,1.0)+h)%6.0;
  return v-c*clamp(min(k,4.0-k),vec3<f32>(0),vec3<f32>(1));
}
// A pixel's share of a stroke of half width `hw`: the overlap of its
// footprint (the soft width) with the stroke across, so thin strokes fade.
fn coverage(d:f32, hw:f32)->f32{
  let w=max(1.0,u.softness*2.0*hw+1.0-u.softness);
  return clamp((min(d+0.5*w,hw)-max(d-0.5*w,-hw))/w,0.0,1.0);
}
// Inside on the stroke's axis to Outside at its edge, over at least 2 px.
fn stroke_color(d:f32, hw:f32, turns:f32)->vec3<f32>{
  let f=0.5+(min(d,hw)-0.5*hw)/max(hw,2.0);
  return mix(hue(u.inner.rgb,turns),hue(u.outer.rgb,turns),f);
}
@compute @workgroup_size(8,8)
fn draw(@builtin(global_invocation_id) gid:vec3<u32>){
  let local=vec2<i32>(gid.xy);
  if any(local>=u.output_rect.zw-u.output_rect.xy){return;}
  let pixel=local+u.output_rect.xy;
  let point=vec2<f32>(pixel)+0.5;
  var base=vec4<f32>(0);
  if u.composite!=0u && all(pixel>=u.input_rect.xy) && all(pixel<u.input_rect.zw){
    base=textureLoad(source,pixel-u.input_rect.xy,0);
  }
  // Without blending the most covering stroke (then the nearest) colours
  // the pixel; with it, earlier strokes lie over later ones.
  var best=0.0; var nearest=0.0; var ink=vec3<f32>(0); var alpha=0.0; var i=0u;
  while i<u.count {
    let n=nodes[i];
    if any(point<n.bounds.xy) || any(point>n.bounds.zw) {i=u32(n.traversal.x);continue;}
    i+=1u;
    if n.traversal.y==0.0 {continue;}
    let ab=n.segment.zw-n.segment.xy;
    let along=clamp(dot(point-n.segment.xy,ab)/max(dot(ab,ab),0.000001),0.0,1.0);
    let d=distance(point,n.segment.xy+ab*along);
    let hw=mix(n.traversal.w,u.radius,along);
    let c=coverage(d,hw);
    if c<=0.0 {continue;}
    if u.blend!=0u {
      let a=c*(1.0-alpha);
      ink+=stroke_color(d,hw,n.traversal.z)*a;
      alpha+=a;
    }else if c>best+0.001 || (c>best-0.001 && d<nearest) {
      best=max(best,c); nearest=d;
      ink=stroke_color(d,hw,n.traversal.z);
    }
  }
  if u.blend==0u {
    ink*=best;
    alpha=best;
  }
  textureStore(result,local,fx_stored(vec4<f32>(ink,alpha)+base*(1.0-alpha),u.store));
}
