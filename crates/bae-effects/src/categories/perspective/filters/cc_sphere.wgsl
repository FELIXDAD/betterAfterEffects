// Measured order by order: the axes turn the other way round than in Cylinder, and
// the plug-in turns some of them backward.
fn sphere_rotation(a:vec3f,order:i32)->mat3x3f {
    switch order {
        case 2:{return rotation(radians(vec3f(a.xy,-a.z)),4);}
        case 3:{return rotation(radians(vec3f(-a.x,a.yz)),5);}
        case 4:{return rotation(radians(vec3f(-a.x,a.yz)),2);}
        case 5:{return rotation(radians(vec3f(a.xy,-a.z)),3);}
        case 6:{return rotation(radians(vec3f(-a.x,a.y,-a.z)),1);}
        default:{return rotation(radians(a),6);}
    }
}
fn sphere_face(n:vec3f,rot:mat3x3f,inside:bool)->vec4f{
    let object=transpose(rot)*n;
    let st=vec2f(.5+atan2(object.x,object.z)/TAU,.5+asin(clamp(object.y,-1.,1.))/(.5*TAU))+vec2f(.5,-.5)/layer_size();
    var c=surface_color(st);
    let normal=select(n,-n,inside);c=illumination(c,normal,10u,16u);
    if value(21)>0. && u.images[1].size.x>0u{
        let ray=reflect(vec3f(0,0,-1),normal);
        let r_uv=vec2f(.5+atan2(ray.x,ray.z)/TAU,.5+asin(clamp(ray.y,-1.,1.))/(.5*TAU));
        let refl=sample_layer(map_a,u.images[1],layer_position(r_uv),true);
        c=vec4f(mix(c.rgb,fx_unpremult(refl).rgb*c.a,value(21)*.01*refl.a),c.a);
    }
    if inside && value(23)>.5 {c=vec4f(c.rgb*.5,c.a);}
    if value(24)>.5 {c*=abs(n.z);}
    return c;
}
fn shade(p:vec2f)->vec4f{
    let radius=value(6)*u.scale;if radius<=0.{return vec4f(0);}
    let xy=(p-u.values[7].xy)/radius;let d=length(xy);let edge=clamp((1.-d)*radius+.5,0.,1.);
    if edge<=0.{return vec4f(0);}
    // Seen from a camera 1.93 of the layer's diagonals away; Radius is where the
    // outline is cut.
    let near=min(.99,radius/(1.93*length(layer_size())));
    let ray=vec3f(min(1.,1./max(d,.0001))*xy*near,-1.);let a=dot(ray,ray);
    let root=sqrt(max(0.,1.-a*(1.-near*near)))/near;
    let front=vec3f(0,0,1./near)+ray*((1./near-root)/a);
    let back=vec3f(0,0,1./near)+ray*((1./near+root)/a);
    let rot=sphere_rotation(vec3f(value(2),value(3),value(4)),i32(value(26)));
    let mode=i32(value(8));
    if mode==3{return sphere_face(back,rot,true)*edge;}
    var c=sphere_face(front,rot,false);
    if mode==1 && c.a<1.{c+=(1.-c.a)*sphere_face(back,rot,true);}
    return c*edge;
}
