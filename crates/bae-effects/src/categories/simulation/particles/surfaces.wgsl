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
