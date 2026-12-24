// Noise Alpha as AE 26.2.1 draws it, measured by its mean, spread and
// distribution: the points themselves are other ones.
fn noise_alpha(c:vec4f, px:BaePixel)->vec4f {
    let src=bae_input_straight(c);
    if params.amount==0. {return bae_premultiply(src);}
    // The contextual control picks the random noises' picture; it takes the
    // animated ones a step on every quarter turn. Neither follows the time.
    var turn=params.phase;
    if params.cycle!=0u {
        let whole=360.*max(1.,round(params.turns));
        turn-=whole*floor(turn/whole);
    }
    var n:f32;
    if params.noise<4u {
        let r=noise_random(px.pos,bitcast<i32>(turn));
        n=2.*r.x-1.;
        if params.noise==2u {n*=2.*r.y-1.;}
    } else {
        // Each pixel walks along the multiples of a number of its own.
        let r=noise_random(px.pos,0);
        let at=turn/90.+1.+2.*r.z;
        var j=vec2f(floor(at),floor(at)+1.);
        if params.cycle!=0u {
            let steps=4.*max(1.,round(params.turns));
            j=j-steps*floor(j/steps)+1.;
        }
        let a=2.*fract(j*r.x)-1.;
        let b=select(vec2f(1.),2.*fract(j*r.y)-1.,params.noise==5u);
        n=mix(a.x*b.x,a.y*b.y,fract(at));
    }
    var added=params.amount*0.01*n;
    switch params.original_alpha {
        case 2u, 3u: {added*=src.a;}
        case 4u: {added*=min(src.a,1.-src.a);}
        default: {}
    }
    let was=select(src.a,0.,params.original_alpha==3u);
    var a=was+added;
    if params.overflow==3u {
        // AE adds whole 8-bit levels: noise below one leaves clear pixels clear.
        a=round(was*255.)+trunc(added*255.);
        a=(a-256.*floor(a/256.))/255.;
    } else if params.overflow==2u {
        a=1.-abs(2.*fract(0.5*a)-1.);
    }
    return bae_premultiply(vec4f(src.rgb,saturate(a)));
}
