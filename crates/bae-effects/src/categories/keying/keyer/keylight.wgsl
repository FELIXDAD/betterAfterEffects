// Screen difference on the dominant axis: the dominant channel minus a mix of
// the other two, Screen Balance weighting the one that is greater in the key
// (AE 26.2.1; blue for a pure green screen, green for a pure blue one).
// Normalized against the sampled backing colour so a lit screen reaches zero
// alpha at the default gain.
fn excess(rgb:vec3f, key:vec3f, balance:f32) -> f32 {
    let v=on_axis(rgb,key);
    return v.x-mix(v.y,v.z,balance);
}
// The key's dominant channel first, then the other two, the key's least before.
fn on_axis(rgb:vec3f, key:vec3f) -> vec3f {
    if key.r>=max(key.g,key.b) {return select(rgb.rgb,rgb.rbg,key.g>key.b);}
    if key.b>key.g {return select(rgb.brg,rgb.bgr,key.r>key.g);}
    return select(rgb.grb,rgb.gbr,key.r>key.b);
}
// x: the screen amount the colour loses (not limited above: a screen brighter
// than the key loses more than the key colour); y: 1 - the screen amount; z: the
// knee. Each bias scales the source and the key by mean / bias per channel
// first: the Alpha Bias for y (the Despill Bias when they are locked), the
// Despill Bias for x and z. The alpha, max(y, z), is at least each of the other
// two channels of the source less the despill amount of screen colour, so where
// they are bright the matte flattens (AE 26.2.1 at 16 bpc: green keys of five
// colours, balances 0-100 and both biases within 2/255 at gain 100).
fn raw_matte(source:vec3f)->vec3f {
    let balance=value(6)*0.01;
    // Screen Gain acts squared (AE 26.2: 50 % keys a quarter as much).
    let gain=value(5)*0.01;
    let key=u.values[4].rgb;
    let alpha_bias=bias_scale(select(u.values[8].rgb,u.values[7].rgb,enabled(9u)));
    let despill_bias=bias_scale(u.values[7].rgb);
    let screen=screen_amount(source*alpha_bias,key*alpha_bias,balance)*gain*gain;
    let despill=max(screen_amount(source*despill_bias,key*despill_bias,balance),0.);
    let rest=on_axis(source-despill*lost(),key);
    return vec3f(despill,saturate(1.-screen),saturate(max(rest.y,rest.z)));
}
// What a full screen amount takes of a colour: the key, its brightness by Screen
// Gain squared, what is of its own colour by Screen Gain (AE 26.2.1, gains 80 to 130).
fn lost()->vec3f {
    let gain=value(5)*0.01;
    let key=u.values[4].rgb;
    let mean=dot(key,vec3f(1./3.));
    return mean*gain*gain+(key-mean)*gain;
}
fn bias_scale(bias:vec3f)->vec3f {
    let weights=max(bias,vec3f(0.001));
    return dot(weights,vec3f(1./3.))/weights;
}
// The screen difference relative to the key's own, or 0 for a key without one.
fn screen_amount(rgb:vec3f, key:vec3f, balance:f32)->f32 {
    let denom=excess(key,key,balance);
    if denom<=0.0001 {return 0.;}
    return excess(rgb,key,balance)/denom;
}
// Clip Black over Clip White turns the matte round, and the same leaves nothing (as
// AE 26.2.1).
fn clipped(a:f32)->f32 {
    let range=(value(13)-value(12))*0.01;
    if range==0. {return 0.;}
    return saturate((a-value(12)*0.01)/range);
}
// Foreground and edge correction have the same controls at different IDs. In this
// order, nothing below black (AE 26.2.1, 32 bpc, every control and pairs of them,
// within half a level).
fn corrected(rgb:vec3f, base:u32)->vec3f {
    let brightness=value(base+2u)*0.01;
    let contrast=value(base+1u)*0.01;
    var c=select(rgb*(1.-brightness)+brightness,rgb*(1.+brightness),brightness<0.);
    c=(c-0.5)*select(1./max(1.-contrast,1e-4),1.+contrast,contrast<0.)+0.5;
    // What is most of the channel to suppress comes down to the other two.
    let suppress=u32(value(base+4u));
    if suppress>=2u {
        let secondary=suppress>=5u;
        let channel=(suppress-2u)%3u;
        var v=select(c,1.-c,secondary);
        let others=vec2f(v[(channel+1u)%3u],v[(channel+2u)%3u]);
        let most=v[channel]>max(others.x,others.y);
        let over=select(0.,v[channel]-mix(others.x,others.y,value(base+5u)*0.01),most);
        // (FXC does not write to a component it is told by a variable.)
        v-=select(vec3f(0.),vec3f(over*value(base+6u)*0.01),vec3u(0,1,2)==vec3u(channel));
        c=select(v,1.-v,secondary);
    }
    let grey=dot(c,vec3f(1./3.));
    c=grey+(c-grey)*value(base)*0.01;
    // The wheel's colour, as bright as nothing: 1 in its greatest channel, 0 in sum.
    let h=fract(value(base+9u)/360.)*6.;
    let q=saturate(vec3f(abs(h-3.)-1.,2.-abs(h-2.),2.-abs(h-4.)));
    let middle=q.r+q.g+q.b-1.;
    let least=q<=vec3f(min(q.r,min(q.g,q.b)));
    let tint=1.5*q-0.5-1.5*middle*select(vec3f(0.),vec3f(1.),least);
    return max(c+tint*value(base+10u)*0.01,vec3f(0.));
}
// `rgb`, premultiplied, whose alpha goes from `was` to `now`: less of it, or more
// with what Replace Method `id` says, in proportion to what the key took from
// `source`. (With None the colour stays as it is.)
fn replaced(rgb:vec3f,source:vec3f,was:f32,now:f32,id:u32)->vec3f {
    let more=now-was;
    if value(id)==1. {return rgb;}
    if more<=0. {return rgb*now/max(was,1e-6);}
    let colour=u.values[id+1u].rgb;
    switch u32(value(id)) {
        case 3u: {return rgb+colour*more;}
        case 4u: {return rgb+colour*2.*dot(source-rgb,vec3f(1./3.))*more;}
        default: {return rgb+(source-rgb)*more/max(1.-was,1e-6);}
    }
}
fn crop_axis(x:f32,a:f32,b:f32,mode:u32)->f32 {
    let width=max(b-a,1.);
    if mode==3u {return a+width*(1.-abs(fract((x-a)/width*0.5)*2.-1.));}
    if mode==4u {return a+fract((x-a)/width)*width;}
    return clamp(x,min(a+0.5,b-0.5),max(a+0.5,b-0.5));
}
// Matte morphology (AE 26.2.1: a lone pixel grows into a round disc whose edge
// pixel at distance d from it has clamp(r + 1 - d, 0, 1), exact up to r = 300;
// a grey pixel scales that disc). Dilation of v is max over q of
// v(q) * clamp(r + 1 - |p - q|, 0, 1); erosion dilates 1 - alpha. Pixels off
// the image (beyond the layer) take no part, so the layer edge does not erode.
// values[200]: radius in texels, 1 to dilate, level pair, 1 in the last pass.
fn morph_value(t:texture_2d<f32>,img:FxImage,p:vec2f)->f32 {
    let q=vec2i(floor((p-img.origin)*img.scale));
    if any(q<vec2i(0)) || any(q>=vec2i(img.size)) {return 0.;}
    let a=textureLoad(t,q,0).a;
    return select(1.-a,a,u.values[200].y!=0.);
}
fn morph_weight(offset:vec2f)->f32 {
    return saturate(u.values[200].x+1.-length(offset));
}
// Large radii: per level t (v > 0, then v >= 1/8 ... 7/8), jump flooding finds
// the nearest texel with v >= t. Two levels share a texture as offsets to
// their sites (xy, zw); NO_SITE marks none (exact in half precision).
const NO_SITE: f32 = 16384.;
fn level(i:u32)->f32 {
    return select(f32(i)/8.,1e-6,i==0u);
}
fn site_pair(t:texture_2d<f32>,img:FxImage,p:vec2f)->vec4f {
    let q=vec2i(floor((p-img.origin)*img.scale));
    if any(q<vec2i(0)) || any(q>=vec2i(img.size)) {return vec4f(NO_SITE);}
    return textureLoad(t,q,0);
}
fn has_site(offset:vec2f)->bool {
    return all(abs(offset)<vec2f(8192.));
}
// The best of the 3 x 3 texels around a level's site, and around the point at
// distance r on the same ray: on a slow gradient the level set's nearest texel
// is not the brightest in reach.
fn around_site(pixel:vec2f,site:vec2f)->f32 {
    if !has_site(site) {return 0.;}
    var best=0.;
    let far=select(site,round(site*u.values[200].x/length(site)),dot(site,site)>0.);
    for (var k=0; k<2; k++) {
        let centre=select(site,far,k==1);
        for (var y=-1; y<=1; y++) {
            for (var x=-1; x<=1; x++) {
                let offset=centre+vec2f(f32(x),f32(y));
                best=max(best,morph_value(input_tex,u.images[0],pixel+offset)*morph_weight(offset));
            }
        }
    }
    return best;
}
fn evaluate(pixel:vec2f)->vec4f {
    if u.stage == 3u {
        // Small radii: every texel in reach.
        let n=i32(ceil(u.values[200].x+1.));
        var best=0.;
        for (var dy=-n; dy<=n; dy++) {
            for (var dx=-n; dx<=n; dx++) {
                let offset=vec2f(f32(dx),f32(dy));
                let w=morph_weight(offset);
                if w<=0. {continue;}
                best=max(best,morph_value(input_tex,u.images[0],pixel+offset)*w);
            }
        }
        return vec4f(0.,0.,0.,select(1.-best,best,u.values[200].y!=0.));
    }
    if u.stage == 5u {
        // u.index: the step; its high bit marks the first step, which reads
        // the matte (input) instead of the sites of the step before.
        let first=(u.index&0x80000000u)!=0u;
        let step=f32(u.index&0x7fffffffu);
        let pair=2u*u32(u.values[200].z);
        var best=vec4f(NO_SITE);
        var near=vec2f(1e30);
        for (var y=-1; y<=1; y++) {
            for (var x=-1; x<=1; x++) {
                let d=vec2f(f32(x),f32(y))*step;
                var s=vec4f(NO_SITE);
                if first {
                    let v=morph_value(input_tex,u.images[0],pixel+d);
                    s=vec4f(select(vec2f(NO_SITE),vec2f(0.),v>=level(pair)),
                            select(vec2f(NO_SITE),vec2f(0.),v>=level(pair+1u)));
                } else {
                    s=site_pair(input_tex,u.images[0],pixel+d);
                }
                let a=d+s.xy;
                let b=d+s.zw;
                if has_site(s.xy) && dot(a,a)<near.x {near.x=dot(a,a);best=vec4f(a,best.zw);}
                if has_site(s.zw) && dot(b,b)<near.y {near.y=dot(b,b);best=vec4f(best.xy,b);}
            }
        }
        return best;
    }
    if u.stage == 6u {
        // map_a: this pair's sites; map_b: the best of the pairs before.
        var best=0.;
        if has(1u) {best=fx_bilinear(map_b,u.images[2],pixel,false).a;}
        let sites=site_pair(map_a,u.images[1],pixel);
        best=max(best,max(around_site(pixel,sites.xy),around_site(pixel,sites.zw)));
        if u.values[200].w==0. {return vec4f(0.,0.,0.,best);}
        return vec4f(0.,0.,0.,select(1.-best,best,u.values[200].y!=0.));
    }
    if u.stage == 2u {
        // Index 1: the source's straight colour as opaque, for Screen Pre-blur.
        if u.index == 1u {return vec4f(src(pixel).rgb, 1.);}
        return fx_bilinear(input_tex, u.images[0], pixel, false);
    }
    if u.stage == 1u {
        // Index 1: a pre-blurred source, the layer itself in map_c. Screen
        // Pre-blur blurs the straight colour with black beyond the layer (so
        // the matte rises near the layer edge) for the screen amount only; the
        // knee stays the pixel's own (AE 26.2.1: a grey box edge keeps alpha =
        // its grey).
        var raw = raw_matte(src(pixel).rgb);
        if u.index == 1u {
            let own = raw_matte(aux_c(pixel).rgb);
            raw = vec3f(own.x, raw_matte(fx_bilinear(input_tex, u.images[0], pixel, false).rgb).y, own.z);
        }
        var inside = 0.;
        var outside = 0.;
        if has(0u) { inside = aux_a(pixel).a; if enabled(25u) { inside = 1.-inside; } }
        if has(1u) { outside = aux_b(pixel).a; if enabled(33u) { outside = 1.-outside; } }
        // Raw values consumed independently by the final pass. Only alpha is filtered.
        let gain = value(5)*0.01;
        return vec4f(1.-raw.x*gain*gain, inside, outside, clipped(max(raw.y, raw.z)));
    }
    let size=vec2f(u.layer.zw-u.layer.xy);
    let lo=vec2f(u.layer.xy)+size*vec2f(value(75),value(77))*0.01;
    let hi=vec2f(u.layer.xy)+size*vec2f(value(76),value(78))*0.01;
    var p=pixel;
    // Outside of the crops the edge colour is the source, keyed and corrected like it.
    var cropped=false;
    if p.x<lo.x || p.x>=hi.x {
        if value(71)==1. {cropped=true;} else {p.x=crop_axis(p.x,lo.x,hi.x,u32(value(71)));}
    }
    if p.y<lo.y || p.y>=hi.y {
        if value(72)==1. {cropped=true;} else {p.y=crop_axis(p.y,lo.y,hi.y,u32(value(72)));}
    }
    let source=select(src(p),vec4f(u.values[73].rgb,1.),cropped);
    let view=u32(value(2));
    if view==1u {return output(source.rgb,source.a);}
    if view==2u {return gray(source.a);}
    let matte = fx_bilinear(map_a, u.images[1], p, false);
    // The colour is keyed with the layer's own screen amount, and divided by
    // its own matte before processing: Screen Pre-blur only blurs the alpha
    // (AE 26.2.1: a grey box keeps its grey up to the softened edge).
    let own = raw_matte(source.rgb);
    let keyed = max(source.rgb-own.x*lost(), vec3f(0.));
    let raw = max(own.y, own.z);
    var inside = matte.g;
    let outside = matte.b;
    var screen = select(aux_b(p).a, clipped(raw), cropped);
    // Once the matte is clipped and rolled back, shrunk, softened or despotted, the edge
    // colour's grey is there as the matte outside of the crops (AE 26.2.1).
    let rolled = value(14)!=0. && (value(12)>0. || value(13)<100.);
    let processed = vec4f(value(15),value(16),value(17),value(18))!=vec4f(0.);
    if cropped && (any(processed) || rolled) {
        screen = dot(source.rgb, vec3f(1./3.));
    }
    if has(2u) && !cropped {
        let blurred = aux_c(p).a;
        screen = mix(screen, raw, saturate(4. * blurred * (1. - blurred)));
    }
    // Not less than the colour that stays.
    if value(19)==1. {screen=max(screen,max(keyed.r,max(keyed.g,keyed.b)));}
    let coverage=max(screen,inside)*(1.-outside);
    // Source Alpha (AE 26.2.1, semi-transparent input at 16 bpc). Normal: the
    // key runs on the premultiplied source, so the alpha is the matte times
    // the source alpha. Add To Inside Mask: the source is held over the key
    // (alpha 1 - (1 - matte)(1 - source alpha)). Ignore: the matte alone.
    let held=select(0.,source.a,value(28)==2.);
    let alpha=(coverage+held*(1.-coverage))*select(1.,source.a,value(28)==3.);
    switch view {
        case 5u: {return gray(screen);}
        case 6u: {return gray(max(inside,held));}
        case 7u: {return gray(outside);}
        case 8u: {return gray(alpha);}
        case 9u: {return gray(select(select(0.5,1.,alpha>=0.999),0.,alpha<=0.001));}
        case 10u: {return output(source.rgb,alpha);}
        default: {}
    }
    let edge_width=max(value(54)+abs(value(55)),0.)*u.scale;
    var edge=4.*coverage*(1.-coverage);
    if edge_width>0. {
        let dx=vec2f(edge_width,0.);
        let span=abs(fx_bilinear(map_a,u.images[1],p+dx,false).r-fx_bilinear(map_a,u.images[1],p-dx,false).r);
        edge=saturate(edge+span*sign(value(55))+0.5*span*sign(value(54)));
    }
    edge=pow(saturate(edge),exp2((value(53)-50.)/50.));
    if view==4u {return gray(edge);}
    // The screen amount of colour is taken out. Where softness, grow, despot or the
    // clips raise the matte above the key, the replacement makes up the added alpha,
    // premultiplied (AE 26.2.1; without the source alpha: a half-transparent input
    // has the same straight colour as an opaque one).
    var rgb=replaced(keyed,source.rgb,raw,screen,19u);
    if inside>screen {rgb=replaced(rgb,source.rgb,screen,inside,26u);}
    rgb/=max(max(screen,inside),0.0001);
    if enabled(36){rgb=corrected(rgb,37u);}
    if enabled(52){rgb=mix(rgb,corrected(rgb,56u),edge);}
    if held>0. {
        let over=replaced(coverage*rgb,source.rgb,coverage,coverage+held*(1.-coverage),26u);
        rgb=over/max(alpha,0.0001);
    }
    // Corrected Source: the result over black, opaque, either way.
    if view==3u {return output(rgb*alpha,1.);}
    // Unpremultiply Result off: the premultiplied colour, read as straight.
    if !enabled(3) {rgb*=alpha;}
    return output(rgb,alpha);
}
