// As AE's plug-in: a cone of light from Height (percent of the layer's height)
// above From, around the line to To. The light itself fades with the angle at
// which it meets the layer; a shadow does not.
fn shade(p:vec2f)->vec4f{
    let c=fx_sample(input_tex,u.images[0],p,false);
    let height=max(.001,layer_size().y*value(3)*.01);
    let along=u.values[2].xy-u.values[1].xy;let axis=normalize(vec3f(along,-height));
    let ray=vec3f(p-0.5-u.values[1].xy,-height);let toward=dot(ray,axis);
    let edge=cos(radians(value(4)));
    let inside=smoothstep(0.,1.,(toward/length(ray)-edge)/max((1.-edge)*value(5),.000001));
    let intensity=value(7)*.01;let mode=i32(value(8));
    var light=vec4f(u.values[6].rgb,1.);
    if mode>=6 {
        // The gel covers the cone from side to side, its top away from From.
        let level=length(along);let ahead=select(vec2f(0.,-1.),along/level,level>0.001);
        let beyond=vec3f(ahead*-axis.z,length(axis.xy));
        let at=vec2f(dot(ray.xy,vec2f(-ahead.y,ahead.x)),-dot(ray,beyond));
        let spot=at/max(toward*tan(radians(value(4))),.001);
        light=sample_layer(map_a,u.images[1],layer_position(vec2f(.5))+spot*.5*layer_size().x,true);
    }
    if mode==4||mode>=9 {
        let passed=select(1.,dot(light.rgb,vec3f(.299,.587,.114)),mode>=9);
        return vec4f(c.rgb*(1.-min(intensity,1.)*(1.-inside*passed)),c.a);
    }
    light*=min(intensity*inside*height/length(ray),1.);
    switch mode{
        case 1,6:{return light;}
        case 2,7:{return c+light*vec4f(1.,1.,1.,1.-c.a);}
        default:{return vec4f(c.rgb+light.rgb*c.a,c.a);}
    }
}
