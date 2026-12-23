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
// Where a point of the unit sphere is on the picture, in pixels from the first one.
fn sphere_place(object:vec3f)->vec2f{
    let size=layer_size();
    return vec2f((.5+atan2(object.x,object.z)/TAU)*(size.x-1.)+1.,(.5+asin(clamp(object.y,-1.,1.))/(.5*TAU))*(size.y-1.));
}
// How many pixels to each side count. It grows with what a pixel of the screen
// covers: the picture is wound round once in x and laid from pole to pole in y,
// gets narrower towards the poles and is seen from the side at the rim.
fn sphere_reach(n:vec3f,object:vec3f,radius:f32)->vec2f{
    let side=(1.-n.z*n.z)*(1.-n.z*n.z);
    let around=1.5/(TAU*max(.001,length(object.xz)));
    return min(sqrt(vec2f(1.)+layer_size()/radius*(vec2f(around,0.)+.5*side)),vec2f(64.));
}
// The mean of the pixels within `reach`, each by 1 - (distance / reach)^2 in x and in y.
fn sphere_sample(tex:texture_2d<f32>,image:FxImage,at:vec2f,reach:vec2f)->vec4f{
    let size=vec2i(vec2f(image.size)/image.scale);
    let round=max(1,size.x-1);
    let lo=vec2i(ceil(at-reach));let hi=vec2i(floor(at+reach));
    var sum=vec4f(0);var weight=0.;
    for(var y=lo.y;y<=hi.y;y++){
        let dy=(f32(y)-at.y)/reach.y;let wy=1.-dy*dy;
        for(var x=lo.x;x<=hi.x;x++){
            let dx=(f32(x)-at.x)/reach.x;let w=wy*(1.-dx*dx);
            // It goes round without the last column: the first one takes its place.
            let q=vec2i(((x%round)+round)%round,clamp(y,0,size.y-1));
            sum+=w*fx_sample(tex,image,image.origin+vec2f(q)+.5,false);weight+=w;
        }
    }
    sum/=max(weight,.000001);
    return vec4f(sum.rgb,min(sum.a,1.));
}
// The straight colour of the map over the pixels within half a pixel and `more` of its
// size, each by how much of it is inside.
fn reflected(st:vec2f,more:f32)->vec3f{
    let image=u.images[1];let size=vec2i(vec2f(image.size)/image.scale);
    let at=st*vec2f(size-1);let side=min(.5+more*vec2f(size),vec2f(128.));
    let lo=vec2i(floor(at-side+.5));let hi=vec2i(ceil(at+side-.5));
    var sum=vec4f(0);
    for(var y=lo.y;y<=hi.y;y++){
        let wy=max(0.,min(f32(y)+.5,at.y+side.y)-max(f32(y)-.5,at.y-side.y));
        for(var x=lo.x;x<=hi.x;x++){
            let wx=max(0.,min(f32(x)+.5,at.x+side.x)-max(f32(x)-.5,at.x-side.x));
            let q=clamp(vec2i(x,y),vec2i(0),size-1);
            sum+=wx*wy*fx_sample(map_a,image,image.origin+vec2f(q)+.5,false);
        }
    }
    return sum.rgb/max(sum.a,.000001);
}
fn corner(p:vec3u)->f32{
    var h=p.x*374761393u+p.y*668265263u+p.z*2147483647u;h=(h^(h>>13u))*1274126177u;
    return f32((h^(h>>16u))&0xffffu)/65535.;
}
// Without a map the plug-in shows clouds of its own; these are like them.
fn built_in_map(ray:vec3f)->f32{
    var p=ray*3.+16.;var sum=0.;var part=.5;
    for(var i=0;i<6;i++){
        let q=vec3u(floor(p));let f=smoothstep(vec3f(0),vec3f(1),fract(p));
        var lines=vec4f(0);
        for(var k=0u;k<4u;k++){
            let at=q+vec3u(0u,k&1u,k>>1u);lines[k]=mix(corner(at),corner(at+vec3u(1u,0u,0u)),f.x);
        }
        let rows=mix(lines.xz,lines.yw,f.y);
        sum+=part*mix(rows.x,rows.y,f.z);
        p*=2.;part*=.5;
    }
    return max(0.,.47+2.*(sum-.492));
}
fn sphere_face(n:vec3f,view:vec3f,rot:mat3x3f,radius:f32,inside:bool)->vec4f{
    let object=transpose(rot)*n;
    let reach=sphere_reach(n,object,radius);
    var c=sphere_sample(input_tex,u.images[0],sphere_place(object),reach);
    let normal=select(n,-n,inside);
    let surface=c;
    c=illumination(c,normal,-view,10u,16u);
    if inside && value(23)>.5 {
        // The sphere's near side keeps the light from its far side: as much as the
        // picture is opaque where the way to the light goes out.
        let up=value(12)*.01;let dir=rotate_2d(vec2f(0,-1),radians(value(13)));
        let l=normalize(vec3f(dir*(1.-abs(up)),up));
        let leaves=transpose(rot)*(n-2.*dot(n,l)*l);
        let shadow=sphere_sample(input_tex,u.images[0],sphere_place(leaves),vec2f(1.)).a;
        let ambient=surface.rgb*value(16)*.01;
        c=vec4f(ambient+(c.rgb-ambient)*(1.-shadow),c.a);
    }
    if value(21)>0.{
        let ray=reflect(view,normal);
        let st=vec2f(.5+atan2(ray.x,ray.z)/TAU,.5+asin(clamp(ray.y,-1.,1.))/(.5*TAU));
        var light=vec3f(built_in_map(ray));
        if u.images[1].size.x>0u {light=reflected(st,.7*(1.-n.z*n.z)/radius);}
        c+=vec4f(light*mix(vec3f(surface.a),surface.rgb,value(20)*.01)*value(21)*.01,0.);
    }
    if value(24)>.5 && c.a>0. {
        // Seen from the side there is more of the glass.
        c*=min(1.,c.a*(2.-n.z*n.z))/c.a;
    }
    return c;
}
fn shade(p:vec2f)->vec4f{
    let radius=value(6)*u.scale;if radius<=0.{return vec4f(0);}
    let xy=(p-.5-u.values[7].xy)/radius;let d=length(xy);let edge=clamp((1.-d)*radius,0.,1.);
    if edge<=0.{return vec4f(0);}
    // Seen from a camera two of the layer's diagonals away; Radius is where the
    // outline is cut.
    let near=radius/(2.*length(layer_size()));
    let ray=vec3f(min(1.,1./max(d,.0001))*xy*near,-1.);let a=dot(ray,ray);
    let root=sqrt(max(0.,1.-a*(1.-near*near)))/near;
    let front=vec3f(0,0,1./near)+ray*((1./near-root)/a);
    let back=vec3f(0,0,1./near)+ray*((1./near+root)/a);
    let view=normalize(ray);
    let rot=sphere_rotation(vec3f(value(2),value(3),value(4)),i32(value(26)));
    let mode=i32(value(8));
    if mode==3{return sphere_face(back,view,rot,radius,true)*edge;}
    var c=sphere_face(front,view,rot,radius,false);
    if mode==1 && c.a<1.{c+=(1.-c.a)*sphere_face(back,view,rot,radius,true);}
    return c*edge;
}
