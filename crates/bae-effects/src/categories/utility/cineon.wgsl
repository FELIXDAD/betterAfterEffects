// AE's Cineon Converter, measured from 26.2.1: a code is 1/300 of a decade of
// light at Gamma 1, black at the black point and white at the white point.
// Highlight Rolloff bends the last codes before white, and three to four times
// as many after it, to white.
// The most light a pixel can hold: a small Gamma takes it past every number,
// and what is infinite is NaN where the layer is clear.
const MOST=65000.;
fn evaluate(p:vec2f)->vec4f {
    let c=src(p); // straight
    let kind=u32(value(1u));
    let black=value(2u);
    let white=value(4u);
    let gamma=max(value(6u),0.01);
    let rolloff=value(7u);
    let lo=value(8u);
    let range=value(9u)-lo;
    if kind==3u {
        let v=max((c.rgb*1023.-black)/max(white-black,1.),vec3f(0));
        return output(lo+range*pow(min(v,vec3f(pow(MOST,gamma))),vec3f(1./gamma)),c.a);
    }
    // The light of a code: 10^((code - white) / slope), black at 0.
    let slope=300.*gamma;
    let decade=log2(10.)/slope;
    let toe=min(exp2((black-white)*decade),0.9999);
    let knee=white-rolloff;
    let bend=max(rolloff*(2.9+0.008*rolloff),1e-3);
    let left=max((1.-exp2(-rolloff*decade))/(1.-toe),1e-6);
    if kind==2u {
        let code=c.rgb*1023.;
        let light=clamp((exp2(min((code-white)*decade,vec3f(100)))-toe)/(1.-toe),vec3f(0),vec3f(MOST));
        let short=max(1.-(code-knee)/bend,vec3f(0));
        let bent=rolloff>0.;
        return output(lo+range*select(light,1.-left*short*short,vec3<bool>(bent)&(code>vec3f(knee))),c.a);
    }
    let v=(c.rgb-lo)/max(range,1e-5);
    // Black is the black point, also where its light is too little for a number.
    var code=max(white+log2(max(v,vec3f(0))*(1.-toe)+toe)/decade,vec3f(min(black,white)));
    // This way AE bends nothing up to the default, 20.
    if rolloff>20. {
        code=select(code,knee+bend*(1.-sqrt(max(1.-v,vec3f(0))/left)),v>vec3f(1.-left));
    }
    // Below the internal black point there is nothing.
    return output(select(code/1023.,vec3f(0),v<vec3f(0)),c.a);
}
