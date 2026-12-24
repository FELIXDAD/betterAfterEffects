// As in After Effects 26.2.1: tilted, then swivelled, and seen from as far away as the
// layer is wide. The viewing ray of a pixel meets the turned plane, on its two axes from
// the middle, where the picture is; the mirrored back face shows the same way.
fn evaluate(p:vec2f)->vec4f {
    let size=vec2f(u.layer.zw-u.layer.xy);
    let center=vec2f(u.layer.xy)+size*0.5;
    let focal=max(1.,size.x);
    let a=radians(value(1));
    let b=radians(value(2));
    let right=vec3f(cos(a),0.,-sin(a));
    let down=vec3f(sin(a)*sin(b),cos(b),cos(a)*sin(b));
    let normal=cross(right,down);
    let ray=vec3f((p-center)/focal,1.);
    let z=focal*(1.+value(3)*0.01);
    let denom=dot(normal,ray);
    if abs(denom)<1e-5 {return vec4f(0.);}
    let t=normal.z*z/denom;
    if t<=0. {return vec4f(0.);}
    let hit=ray*t-vec3f(0.,0.,z);
    let local=vec2f(dot(hit,right),dot(hit,down));
    let edge=size*0.5-abs(local);
    // The layer's edges are lines on the screen: how far beside each of the four the pixel
    // is, and how much of it is between them.
    let across=(normal.z*right-right.z*normal)*z;
    let along=(normal.z*down-down.z*normal)*z;
    let from_middle=vec2f(dot(across,ray),dot(along,ray));
    let half_way=denom*size*0.5;
    let x=normal.xy*size.x*0.5;
    let y=normal.xy*size.y*0.5;
    let steep=vec4f(length(x-across.xy),length(x+across.xy),length(y-along.xy),length(y+along.xy));
    let inward=vec4f(half_way.x-from_middle.x,half_way.x+from_middle.x,
        half_way.y-from_middle.y,half_way.y+from_middle.y)*sign(normal.z);
    let sides=clamp(inward*focal/max(steep,vec4f(1e-9))+0.5,vec4f(0.),vec4f(1.));
    let covered=max(sides.x+sides.y-1.,0.)*max(sides.z+sides.w-1.,0.);
    if covered<=0. {return vec4f(0.);}
    if u.stage==1u {return vec4f(f32(min(edge.x,edge.y)<max(t/focal,1.)));}
    let color=src(center+clamp(local,0.5-size*0.5,size*0.5-0.5));
    let light=normalize(vec3f(-0.45,-0.65,-1.));
    let halfway=normalize(light-normalize(ray));
    let shine=select(0.,pow(max(0.,dot(-normal,halfway)),60.),enabled(4));
    return output(color.rgb+shine,color.a*covered);
}
