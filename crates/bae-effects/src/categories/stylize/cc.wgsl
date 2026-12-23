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
// As AE's plug-in: how steep the bump is for how bright it is, so its logarithm.
fn relief(p:vec2f)->f32 {
    let low=value(6u)*0.01;
    let h=min(channel(aux_a(p),u32(value(3u))),value(7u)*0.01)-low;
    return log(max(h,max(0.004,0.25*low)));
}
fn plastic(p:vec2f)->vec4f {
    let c=fx_sample(input_tex,u.images[0],p,true);
    if !has(0u) { return output(c.rgb,c.a); }
    // The bump arrives blurred by Softness; Height is how many pixels high white is.
    let normal=normalize(vec3f(vec2f(relief(p-vec2f(1,0))-relief(p+vec2f(1,0)),
        relief(p-vec2f(0,1))-relief(p+vec2f(0,1)))*value(5u)*u.scale*0.5,1.0));
    let up=value(13u)*0.01;
    let angle=radians(value(15u));
    var toward=vec3f(vec2f(sin(angle),-cos(angle))*(1.0-abs(up)),up);
    if value(12u)==2.0 {
        let size=vec2f(u.layer.zw-u.layer.xy);
        toward=vec3f(u.values[14].xy-(p-0.5),0.5*(size.x+size.y)*up);
    }
    let light=normalize(toward+vec3f(0,0,0.00001));
    if value(26u)==2.0 {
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
fn smoothie(p:vec2f)->vec4f {
    if !has(0u) { return fx_sample(input_tex,u.images[0],p,false); }
    // The flow arrives blurred by Smoothness, and is stretched to this layer's size.
    let flow=u.images[1];
    let share=(p-vec2f(u.layer.xy))/max(vec2f(u.layer.zw-u.layer.xy),vec2f(1.0));
    let v=saturate(channel(aux_a(flow.origin+share*vec2f(flow.size)/flow.scale),u32(value(2u))));
    // 255 is one step short of Sample B.
    var t=v*255.0/256.0;
    let phase=value(6u)/360.0;
    if phase!=0.0 { t=fract(t+phase); }
    if value(7u)>=3.0 { t=1.0-abs(2.0*t-1.0); }
    if value(7u)==2.0 || value(7u)==4.0 { t=1.0-t; }
    // The colors between the samples go through a table of 128.
    let cell=(u.values[5].xy-u.values[4].xy)/128.0;
    var rgb=vec3f(0);
    for(var i=-6;i<=6;i++) {
        let along=f32(i)*0.25;
        let near=0.5*(1.5-abs(along))*(1.5-abs(along));
        let weight=0.25*select(near,0.75-along*along,abs(along)<=0.5);
        rgb+=weight*src(mix(u.values[4].xy,u.values[5].xy,t)+0.5+cell*along).rgb;
    }
    return output(rgb,fx_sample(input_tex,u.images[0],p,true).a);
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
fn evaluate(p:vec2f)->vec4f {
    switch u.stage {
        case 0u: { return hex_tile(p); }
        case 1u: { return plastic(p); }
        case 2u: { return block_load(p); }
        case 4u: { return vignette(p); }
        default: { return smoothie(p); }
    }
}
