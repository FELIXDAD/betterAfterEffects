// As AE's plug-in, read off ramps and single columns: Height is how many pixels high
// white is, the slope from the pixel before to this one, Displacement how much of that
// the surface moves what is under it uphill.
fn shade(p:vec2f)->vec4f {
    let here=cc_height(p);
    let slope=value(5)*u.scale*0.99609375*(here-vec2f(cc_height(p-vec2f(1,0)),cc_height(p-vec2f(0,1))));
    let normal=normalize(vec3f(-slope,1.));
    let moved=-normal.xy*value(5)*value(6)*0.01*u.scale;
    let c=smeared(p,moved);
    if value(23)==2. && value(64)>0. {
        return vec4f(surface_lights(p,normal,fx_unpremult(c).rgb,value(17)*0.01,value(18)*0.01,value(19)*0.01,value(20),value(21)*0.01)*c.a,c.a);
    }
    let up=value(12)*0.01;
    var light=vec3f(rotate_2d(vec2f(0,-1),radians(value(14)))*(1.-abs(up)),up);
    if value(11)==2. {
        let size=layer_size();light=vec3f(u.values[13].xy-(p-0.5),0.5*(size.x+size.y)*up);
    }
    let l=normalize(light+vec3f(0,0,0.00001));let facing=dot(normal,l);
    let rgb=u.values[10].rgb*value(9)*0.01;
    let shine=pow(max(0.,2.*facing*normal.z-l.z),1./max(0.001,value(20)))*value(19)*0.01;
    return vec4f(c.rgb*(value(17)*0.01+max(0.,facing)*value(18)*0.01*rgb)+rgb*mix(vec3f(c.a),c.rgb,value(21)*0.01)*shine,c.a);
}
