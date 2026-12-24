// `px`: object units per pixel. Cap edges fade over a pixel like the sphere's rim.
fn cylinder_face(hit:vec3f,rot:mat3x3f,r:f32,h:f32,inside:bool,px:f32)->vec4f{
    let cover=clamp((h*.5-abs(hit.y))/px,0.,1.);
    if cover<=0.{return vec4f(0);}
    // The plug-in lays the picture two pixels off on the inside.
    let shift=select(0.,2.,inside)*u.scale/layer_size().x;
    let st=vec2f(.5+atan2(hit.x,hit.z)/TAU+shift,hit.y/h+.5);
    let normal=rot*vec3f(hit.x/r,0,hit.z/r);
    return illumination(surface_color(st),select(normal,-normal,inside),vec3f(0,0,1),15u,21u)*cover;
}
fn shade(p:vec2f)->vec4f{
    // The camera sees the layer's width at 45 degrees; Position is where the
    // cylinder stands before it. The comp's camera when there is one (`comp_view.rs`).
    let away=layer_size().x*1.20710678;let middle=layer_position(vec2f(.5));
    var eye=vec3f(0,0,away);var look=vec3f(p-middle,-away);
    let zoom=u.values[43].x*u.scale;
    if zoom>0.{
        let r=u.values[40];let d=u.values[41];let f=u.values[42];
        eye=vec3f(r.w,d.w,-f.w)*u.scale;
        look=(r.xyz*(p.x-middle.x)+d.xyz*(p.y-middle.y)+f.xyz*zoom)*vec3f(1,1,-1);
    }
    let radius=layer_size().x*value(2)*.01/TAU;let height=layer_size().y;
    if radius<=0.{return vec4f(0);}
    let rot=rotation(radians(vec3f(-value(9),-value(10),value(11))),i32(value(27)));
    let origin=transpose(rot)*(eye-vec3f(value(4),value(5),-value(6))*u.scale);
    let ray=transpose(rot)*look;
    let a=dot(ray.xz,ray.xz);let b=dot(origin.xz,ray.xz);
    let c=dot(origin.xz,origin.xz)-radius*radius;let discr=b*b-a*c;
    if a<.000001{return vec4f(0);}
    let root=sqrt(max(0.,discr));let first=(-b-root)/a;let last=(-b+root)/a;
    // Silhouette coverage: the ray's distance from the axis, in pixels.
    let middle_distance=max(.0001,-b/a);
    let past=abs(origin.x*ray.z-origin.z*ray.x)/sqrt(a)-radius;
    let edge=clamp(.5-past/middle_distance,0.,1.);
    if edge<=0.{return vec4f(0);}
    var inner=vec4f(0);var outer=vec4f(0);
    if last>0. {inner=cylinder_face(origin+ray*last,rot,radius,height,true,last);}
    if first>0. {outer=cylinder_face(origin+ray*first,rot,radius,height,false,first);}
    let mode=i32(value(13));
    if mode==3{return inner*edge;}
    if mode==1{outer+=(1.-outer.a)*inner;}
    return outer*edge;
}
