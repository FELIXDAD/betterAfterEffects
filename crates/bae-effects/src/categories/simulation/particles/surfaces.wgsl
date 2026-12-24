fn ball_property(mode:u32, color:vec3f, xy:vec2f)->f32{
    switch mode {
        case 1u:{return color.r;} case 2u:{return color.g;} case 3u:{return color.b;}
        case 5u:{return max(color.r,max(color.g,color.b))-min(color.r,min(color.g,color.b));}
        case 6u:{return length(color)/sqrt(3.);}
        case 7u:{return length(xy);} case 8u:{return abs(xy.x)+abs(xy.y);}
        case 9u:{return sqrt(max(0.,1.-dot(xy,xy)));}
        default:{return lum(color);}
    }
}
fn ball(id:u32)->Sprite {
    let pitch=max(1.,f(6)+1.);
    let columns=u32(ceil(cfg.size.x/pitch));
    let cell=vec2f(f32(id%columns),f32(id/columns));
    let root=min((cell+.5)*pitch,cfg.size-.5);
    var c=straight(source_at(root));
    if f(9)>1.{
        let radius=pitch*select(.2,.35,f(9)>2.);
        c=straight((source_at(root)*4.+source_at(root+vec2f(radius,0.))+source_at(root-vec2f(radius,0.))
            +source_at(root+vec2f(0.,radius))+source_at(root-vec2f(0.,radius)))/8.);
    }
    let uv=(root/cfg.size-.5)*2.;
    var p=vec3f(root-cfg.size*.5,f(11)*ball_property(u32(f(12)),c.rgb,uv));
    let twist=u32(f(4));
    var w=uv.x;
    switch twist{
        case 2u:{w=uv.y;} case 3u:{w=abs(uv.x);} case 4u:{w=abs(uv.y);}
        case 5u:{w=length(uv);} case 6u:{w=random(id);}
        case 7u,8u,9u:{w=c[twist-7u];} case 10u:{w=lum(c.rgb);}
        case 11u:{w=abs(uv.x)+abs(uv.y);} case 12u:{w=max(abs(uv.x),abs(uv.y));}
        case 13u:{w=pow(1.-root.y/cfg.size.y,2.);} default:{}
    }
    p=vec3f(rot(p.xy,radians(f(5)*w)),p.z);
    let axes=array<vec3f,9>(vec3f(1,0,0),vec3f(0,1,0),vec3f(0,0,1),vec3f(1,1,0),vec3f(1,0,1),vec3f(0,1,1),vec3f(1),vec3f(1,0,.067),vec3f(1,1,.067));
    let axis=normalize(axes[clamp(u32(f(2)),1u,9u)-1u]);let a=radians(f(3));
    p=p*cos(a)+cross(axis,p)*sin(a)+axis*dot(axis,p)*(1.-cos(a));
    let scatter=(noise3(hash(id))-.5)*2.*f(1);
    p+=vec3f(rot(scatter.xy,radians(f(8))),scatter.z);
    let depth=cfg.size.x/max(cfg.size.x*.15,cfg.size.x-p.z);
    return sprite(cfg.size*.5+p.xy*depth,vec2f(.5*pitch*f(7)*.01*depth),0.,SPHERE,c);
}
fn hair_map(p:vec2f)->f32{
    let c=straight(map_at(map0,0u,p/cfg.size));
    switch u32(f(9)){
        case 1u:{return c.r;}case 2u:{return c.g;}case 3u:{return c.b;}case 4u:{return c.a;}
        case 6u:{return (max(c.r,max(c.g,c.b))+min(c.r,min(c.g,c.b)))*.5;}
        case 7u:{return fract(atan2(sqrt(3.)*(c.g-c.b),2.*c.r-c.g-c.b)/TAU+1.);}
        case 8u:{return 1.-min(c.r,min(c.g,c.b))/max(.00001,max(c.r,max(c.g,c.b)));}
        default:{return lum(c.rgb);}
    }
}
fn hair(id:u32)->Sprite{
    let strand=id/4u;
    let randoms=noise3(hash(strand));
    let root=randoms.xy*cfg.size;
    let c=straight(source_at(root));
    let step=max(.5,f(10)*.25);
    let gradient=vec2f(hair_map(root+vec2f(step,0.))-hair_map(root-vec2f(step,0.)),hair_map(root+vec2f(0.,step))-hair_map(root-vec2f(0.,step)));
    let angle=(randoms.z-.5)*TAU*f(11);
    let tangent=normalize(vec2f(sin(angle),-.7)-gradient*f(7)*.03);
    let length_px=f(1)*(.6+.4*randoms.z);
    let gravity=vec2f(0.,f(3)*select(.6+.6*randoms.z,1.,f(4)>0.));
    let t=f32(id%4u)*.25;
    let end=t+.25;
    let a=root+length_px*(tangent*t+gravity*t*t);
    let b=root+length_px*(tangent*end+gravity*end*end);
    let v=b-a;
    let light=dir(f(20));
    let diffuse=abs(dot(normalize(v+.0001),light))*cos(radians(f(19)));
    let spec=pow(clamp(diffuse,0.,1.),1./max(.001,f(26)));
    let color=mix(rgb(14),c.rgb,f(15))*(f(23)+f(24)*(.45+diffuse))*.01+f(25)*spec*.01;
    return sprite((a+b)*.5,vec2f(length(v)*.5+.25,max(.15,f(2)*(1.-t*.75))),atan2(v.y,v.x),LINE,vec4f(color,c.a*f(16)));
}
// CC Mr. Mercury (AE 26.2.1): how far a blob has come from where it was born, in
// diagonals of the layer. Twirl and Twirly are as Explosive there; Jet stays where the
// producer does.
fn mercury_way(id:u32,age:f32)->vec2f{
    let thrown=noise3(hash(id^0x5bd1e995u));
    let more=noise3(hash(id^0x1b873593u))*2.-1.;
    // Anywhere in a disc.
    let any=dir(360.*thrown.x)*sqrt(thrown.y);
    let axis=dir(f(4));
    let extra=f(10);let velocity=.2*f(5);
    let drag=max(0.,6.1*f(9));
    let travel=select(age,(1.-exp(-drag*age))/max(.0001,drag),drag>.001);
    let fall=.296*f(8)*select(.5*age*age,(age-travel)/max(.0001,drag),drag>.001);
    var v=any;
    switch u32(f(11)){
        case 2u:{v+=more.xy*.2*extra;}
        case 5u:{
            // A cone that turns, seen from the side.
            return vec2f(1.8*fall*sin(TAU*thrown.x),-.75*velocity*travel);
        }
        case 6u:{
            return vec2f(more.x*(.12*extra+.15*velocity),(more.y*.2-.08)*velocity)*travel-vec2f(0.,fall);
        }
        case 8u:{v=(axis+any*extra)/sqrt(1.+extra*extra);}
        case 9u:{v=1.2*normalize(axis+any*extra+.0001);}
        case 10u:{v=(axis+any*extra)/sqrt(1.+extra*extra)*select(-1.,1.,more.z>0.);}
        case 11u:{v=1.2*normalize(axis+any*extra+.0001)*select(-1.,1.,more.z>0.);}
        case 13u,14u:{v=any*.32*extra;}
        default:{}
    }
    return v*velocity*travel+vec2f(0.,fall);
}
// A blob's influence is (1 - (distance / reach)^2)^3, its reach a tenth of the layer's
// diagonal at size 1, half of that for some, and stretched along its way by its speed.
// Where they add up to more than a fifth there is mercury (composite.wgsl).
fn mercury(b:Birth,t:f32)->Sprite{
    let across=length(cfg.size);
    let age=t-b.time;
    let phase=clamp(age/max(.0001,b.life),0.,1.);
    let spread=noise3(hash(b.id));
    let way=mercury_way(b.id,age);
    let speed=(way-mercury_way(b.id,age-.01))*100.*across;
    let root=dir(360.*spread.x)*sqrt(spread.y)*vec2f(f(1),f(2))*.005*across;
    let center=emitter_at(b.time,pt(3))+root+way*across;
    var influence=1.;
    switch u32(f(13)){
        case 1u:{influence=1.-phase;}case 2u:{influence=phase;}
        case 3u:{influence=1.-abs(2.*phase-1.);}case 4u:{influence=min(1.,(1.-phase)*3.);}
        default:{}
    }
    let reach=max(0.,mix(f(14),f(15),phase)*.1*across*(.5+.5*spread.z));
    let alive=age>=0. && age<b.life;
    return sprite(center,vec2f(reach+.026*length(speed),reach),atan2(speed.y,speed.x+.00001),MERCURY_FIELD,vec4f(1.,1.,1.,select(0.,influence*f(12),alive)));
}
