fn rotate(v:vec2f,a:f32)->vec2f {
    let cs=cos(a); let sn=sin(a);
    return vec2f(cs*v.x-sn*v.y,sn*v.x+cs*v.y);
}
// As AE's plug-in: hexagons with flat sides above and below, Radius from the
// middle to a side.
fn hex_tile(p:vec2f)->vec4f {
    let radius=max(1.0,value(2u)*u.scale);
    let source=u.values[3].xy;
    let origin=select(source,0.5*vec2f(u.layer.xy+u.layer.zw),enabled(4u));
    let angle=radians(value(5u));
    let q=rotate(p-origin,-angle)/radius;
    // A triangular lattice consists of two staggered rectangular lattices.
    let pitch=vec2f(3.4641016,2.0);
    let a=q-pitch*round(q/pitch);
    let b=q-pitch*(round(q/pitch-0.5)+0.5);
    var cell=select(b,a,dot(a,a)<=dot(b,b));
    var cover=1.0;
    if value(1u)<3.0 {
        let to=abs(cell);
        cover=saturate((1.0-max(to.y,0.8660254*to.x+0.5*to.y))*radius*0.8660254);
    }
    if value(1u)>1.0 {
        // The angle from the middle of the nearest side.
        if value(1u)==2.0 { cell=rotate(cell,angle); }
        let twelfth=abs(fract(atan2(cell.y,cell.x)/1.04719755)-0.5)*1.04719755;
        let theta=select(0.52359878-twelfth,twelfth-1.57079633,value(1u)>2.0);
        cell=length(cell)*vec2f(cos(theta),sin(theta));
    }
    // Fold Aligned stays level however the hexagons are turned.
    if value(1u)!=2.0 { cell=rotate(cell,angle); }
    let at=source+radius*cell+(p-origin)*value(6u)*0.01;
    return cover*fx_bilinear(input_tex,u.images[0],at,false);
}
// The CC effects weigh Luminance in their own way, and Lightness is the average.
fn channel(c:vec4f, index:u32)->f32 {
    if index==5u { return dot(c.rgb,vec3f(70.0,135.0,50.0)/255.0); }
    if index==6u { return dot(c.rgb,vec3f(1.0/3.0)); }
    let channels=array<u32,8>(2,3,4,1,5,7,6,8);
    return fx_channel(c,channels[clamp(index,1u,8u)-1u]);
}
// As AE's plug-in: how steep the bump is for how far it is over Cut Min, so its
// logarithm. (The two cuts may come the other way round.)
fn relief(p:vec2f)->f32 {
    let low=min(value(6u),value(7u))*0.01;
    let high=max(value(6u),value(7u))*0.01;
    return log(max(min(cc_height(p),high)-low,0.004));
}
// What is between Cut Min and Cut Max stays.
fn uncut(p:vec2f)->f32 {
    let low=min(value(6u),value(7u))*0.01;
    let high=max(value(6u),value(7u))*0.01;
    if low<=0.0 && high>=1.0 { return 1.0; }
    let h=cc_heights(p);
    let over=select(cc_over(h,low),1.0,low<=0.0);
    let under=select(1.0-cc_over(h,high),1.0,high>=1.0);
    return over*under;
}
fn plastic(p:vec2f)->vec4f {
    var c=fx_sample(input_tex,u.images[0],p,true);
    if !has(0u) { return output(c.rgb,c.a); }
    c.a*=uncut(p);
    if c.a==0.0 { return vec4f(0); }
    // The bump arrives blurred by Softness; Height is how many pixels high white is.
    let slope=relief(p)-vec2f(relief(p-vec2f(1,0)),relief(p-vec2f(0,1)));
    let normal=normalize(vec3f(-slope*value(5u)*u.scale,1.0));
    let up=value(13u)*0.01;
    let angle=radians(value(15u));
    var toward=vec3f(vec2f(sin(angle),-cos(angle))*(1.0-abs(up)),up);
    if value(12u)==2.0 {
        let size=vec2f(u.layer.zw-u.layer.xy);
        toward=vec3f(u.values[14].xy-(p-0.5),0.5*(size.x+size.y)*up);
    }
    let light=normalize(toward+vec3f(0,0,0.00001));
    if lit_by_scene(26u) {
        return output(surface_lights(p,normal,c.rgb,value(19u)*0.01,value(20u)*0.01,value(22u)*0.01,value(23u),value(24u)*0.01),c.a);
    }
    let lambert=max(0.0,dot(normal,light));
    let reflection=max(0.0,reflect(-light,normal).z);
    let spec=pow(reflection,1.0/max(0.001,value(23u)))*value(22u)*0.01;
    let lit=u.values[11].rgb*value(10u)*0.01;
    let ambient=u.values[16].rgb*value(19u)*0.01;
    let dust=0.5*(1.0-dot(normal,light))*value(21u)*0.01;
    return output(c.rgb*(ambient+lit*lambert*value(20u)*0.01)+lit*(dust+spec*mix(vec3f(1),c.rgb,value(24u)*0.01)),c.a);
}
fn block_load(p:vec2f)->vec4f {
    let scans=clamp(round(value(2u)),1.0,16.0);
    let scan=value(1u)*0.01*(scans+f32(enabled(3u)))+f32(!enabled(3u));
    let local=p-vec2f(u.layer.xy);
    let extent=vec2f(u.layer.zw-u.layer.xy);
    let completed_scan=floor(scan)+f32(local.y/extent.y<fract(scan));
    if completed_scan==0.0 { return vec4f(0); }
    let step_size=exp2(min(scans+1.0-completed_scan,ceil(log2(max(extent.x,extent.y)))));
    let grid=(local-0.5)/step_size;
    let pos=floor(grid)*step_size+vec2f(u.layer.xy)+0.5;
    let hi=vec2f(u.layer.zw)-0.5;
    let a=fx_sample(input_tex,u.images[0],pos,false);
    if !enabled(4u) || step_size<=1.0 { return a; }
    let b=fx_sample(input_tex,u.images[0],min(pos+vec2f(step_size,0),hi),false);
    let c=fx_sample(input_tex,u.images[0],min(pos+vec2f(0,step_size),hi),false);
    let d=fx_sample(input_tex,u.images[0],min(pos+step_size,hi),false);
    return mix(mix(a,b,fract(grid.x)),mix(c,d,fract(grid.x)),fract(grid.y));
}
// As AE's plug-in: a lens loses light with the fourth power of the cosine, Angle of
// View being as wide as the layer. Pinned highlights keep theirs.
fn vignette(p:vec2f)->vec4f {
    let c=fx_sample(input_tex,u.images[0],p,true);
    let d=(p-u.values[3].xy)*2.0*tan(radians(0.5*value(2u)))/f32(max(u.layer.z-u.layer.x,1));
    let spread=1.0+dot(d,d);
    let left=1.0/(spread*spread);
    let amount=value(1u)*0.01;
    let light=select(1.0-amount*(1.0/left-1.0),max(1.0-amount*(1.0-left),0.0),amount>=0.0);
    let level=saturate(dot(c.rgb,vec3f(1.0/3.0)));
    let pinned=pow(value(5u)*0.01,0.75)*level*level*level;
    return output(c.rgb*mix(light,1.0,pinned),c.a);
}
// How burnt a spot is, `far` being its distance from the middle, squared, in radii.
fn burnt(far: f32) -> f32 {
    let t = max(0.0, 1.0 - far);
    return t * t * (1.0 + 0.28 * far);
}
// As AE's plug-in (26.2.1): the hole at Center lets half of the light through; each spot, from
// when the hole reaches it, less and less. What is nearly black is not there at all.
fn burn_film(p: vec2f) -> vec4f {
    let c = fx_sample(input_tex, u.images[0], p, true);
    let burn = value(1u);
    if burn >= 100.0 { return vec4f(0.0); }
    let at = p - vec2f(u.layer.xy);
    let whole = length(vec2f(u.layer.zw - u.layer.xy));
    var darker = 0.01 * pow(max(0.0, burn - 70.0), 2.0);
    for (var i = 0u; i < u.index; i++) {
        let spot = u.values[16u + i];
        let off = at - spot.xy;
        darker += spot.w * burnt(dot(off, off) * spot.z);
    }
    let far = (p - u.values[2].xy) / (0.01083 * whole * burn);
    // (A film that lets a fifth through looks black.)
    let light = max(0.0, (1.0 - 0.4 * burnt(dot(far, far))) * exp(-darker) - 0.2) / 0.8;
    let there = 1.0 - pow(1.0 - min(1.0, light / 0.075), 2.2);
    return vec4f(c.rgb * light * there, c.a * there);
}
fn evaluate(p:vec2f)->vec4f {
    switch u.stage {
        case 0u: { return hex_tile(p); }
        case 1u: { return plastic(p); }
        case 2u: { return block_load(p); }
        case 3u: { return burn_film(p); }
        default: { return vignette(p); }
    }
}
