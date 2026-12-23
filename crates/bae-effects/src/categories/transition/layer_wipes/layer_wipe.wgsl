struct Wipe {
    src:FxImage,back:FxImage,map:FxImage,roi:vec4i,rect:vec4i,frame:vec4f,
    inverse:mat3x3f,light:vec4f,light_color:vec4f,available:vec4u,camera:vec4f,params:array<vec4f,108>,
}
@group(0) @binding(0) var<uniform> u:Wipe;
@group(0) @binding(1) var image:texture_2d<f32>;
@group(0) @binding(2) var back:texture_2d<f32>;
@group(0) @binding(3) var gradient:texture_2d<f32>;
@group(0) @binding(4) var out:texture_storage_2d<WORKING_FORMAT,write>;

fn val(id:u32)->f32{return u.params[id].x;}
fn source_uv(img:FxImage,uv:vec2f)->vec2f{return img.origin+uv*vec2f(img.size)/img.scale;}
fn gradient_sample(uv:vec2f)->vec4f{
    if u.available.y==0u{return vec4f(0);}
    return fx_bilinear(gradient,u.map,source_uv(u.map,uv),true);
}
// CC Image Wipe, as AE 26.2.1. What it goes by arrives in `gradient` (cc_map.wgsl).
// Auto Softness changes nothing in AE.
fn image_wipe(pos: vec2f) -> vec4f {
    let c = fx_sample(image, u.src, pos, false);
    let t = val(1);
    if t <= 0.0 { return c; }
    if t >= 1.0 { return vec4f(0.0); }
    var level = 0.0;
    if u.available.y != 0u { level = fx_sample(gradient, u.map, pos, false).r; }
    if val(7) > 0.5 { level = 1.0 - level; }
    let soft = val(2);
    let gone = t * (1.0 + soft) - soft;
    return c * saturate((level - gone) / (soft + 0.001));
}

fn random_value(cell:vec2i,seed:u32)->f32{
    var v=u32(cell.x)*747796405u+u32(cell.y)*2891336453u+seed*277803737u;
    v=((v>>((v>>28u)+4u))^v)*277803737u;
    return f32((v>>22u)^v)/4294967296.0;
}
// When a card turns, by its place among the cards in the Flip Order (AE 26.2.1).
fn card_phase(cell:vec2i,tiles:vec2f,seed:u32)->f32{
    let c=vec2f(cell);let last=tiles-1.0;
    let to=c/max(last,vec2f(1.0));
    let across=max(last.x+last.y,1.0);
    var order=to.x;
    switch u32(val(20)){
        case 2u:{order=1.0-to.x;}case 3u:{order=to.y;}case 4u:{order=1.0-to.y;}
        case 5u:{order=(c.x+c.y)/across;}case 6u:{order=(last.x-c.x+c.y)/across;}
        case 7u:{order=(c.x+last.y-c.y)/across;}case 8u:{order=1.0-(c.x+c.y)/across;}
        case 9u:{order=dot(gradient_sample((c+0.5)/tiles).rgb,vec3f(1.0/3.0));}default:{}
    }
    order=mix(order,random_value(cell,seed),val(24));
    let cycle=max(0.00001,val(4)*0.01);
    return saturate((val(2)*0.01-order*(1.0-cycle))/cycle);
}
// A card's jitter in AE 26.2.1: a sine of its own size (up to 1), pace (up to Jitter Speed
// times a second) and start.
fn oscillation(cell:vec2i,seed:u32,speed:f32)->f32{
    let pace=random_value(cell,seed+200u)*speed;
    return random_value(cell,seed+100u)*sin(6.2831853*(random_value(cell,seed)+u.frame.y*pace));
}
fn card_wipe(pos:vec2f,size:vec2f)->vec4f{
    let homogeneous=u.inverse*vec3f(pos,1);
    // (Below 0 it is behind the camera.)
    if abs(homogeneous.z)<1e-9 || (val(28)==1.0 && homogeneous.z<0.0){return vec4f(0);}
    let uv=homogeneous.xy/homogeneous.z;
    let rows=max(1.0,round(val(10)));
    let cols=select(max(1.0,round(val(12))),rows,val(8)==2.0);
    let tiles=vec2f(cols,rows);let pitch=size/tiles;
    let seed=u32(val(26));
    let home=vec2i(floor(uv*tiles));
    // At most half a card at an amount of 1, and half of the layer's middling side times a
    // card's middling part of it in depth.
    let deep=0.25*(size.x+size.y)*(1.0/cols+1.0/rows);
    let jitter=0.5*vec3f(val(74),val(78),val(82)*deep);
    let rotation=vec3f(val(86),val(90),val(94));
    // (A turning card comes nearer on one side, and is seen a little over the next.)
    let nearer=jitter.z/max(abs(u.camera.z)-jitter.z,0.01*abs(u.camera.z));
    let reach=1+vec2i(ceil(jitter.xy+max(0.0,(val(14)-1.0)*0.5)+nearer*(0.5*tiles+1.0)));
    let lo=max(vec2i(0),home-reach);let hi=min(vec2i(tiles)-1,home+reach);
    // The nearest card here and the one behind it, for the pixels at their edges.
    var depths=vec2f(-1e20);var covers=vec2f(0.0);var front=vec4f(0.0);var behind=vec4f(0.0);
    // (Where larger cards of one plane overlap, the lower and then the left one is on top.)
    for(var y=hi.y;y>=lo.y;y--){for(var x=lo.x;x<=hi.x;x++){
        let cell=vec2i(x,y);
        let phase=card_phase(cell,tiles,seed);
        var angle=phase*3.14159265;
        if val(18)==1.0 || (val(18)==3.0 && random_value(cell,seed+1u)>0.5){angle=-angle;}
        let around_x=val(16)==1.0 || (val(16)==3.0 && random_value(cell,seed+2u)>0.5);
        let shift=jitter*vec3f(oscillation(cell,seed+3u,val(76)),oscillation(cell,seed+4u,val(80)),oscillation(cell,seed+5u,val(84)));
        let r=radians(rotation)*vec3f(oscillation(cell,seed+6u,val(88)),oscillation(cell,seed+7u,val(92)),oscillation(cell,seed+8u,val(96)));
        let a=r.x+select(0.0,angle,around_x);let b=r.y+select(angle,0.0,around_x);
        let z=r.z;let org=(vec2f(cell)+0.5+shift.xy)*pitch;
        let axis_x=vec3f(cos(b)*cos(z),cos(b)*sin(z),-sin(b));
        let axis_y=vec3f(sin(a)*sin(b)*cos(z)-cos(a)*sin(z),sin(a)*sin(b)*sin(z)+cos(a)*cos(z),sin(a)*cos(b));
        let normal=cross(axis_x,axis_y);
        // Where the line from the camera through this pixel meets the card's plane.
        let slope=(uv*size-u.camera.xy)/u.camera.z;
        let near=shift.z;
        let q=uv*size-org-slope*near;
        let projection=mat2x2f(axis_x.xy+slope*axis_x.z,axis_y.xy+slope*axis_y.z);
        let det=determinant(projection);if abs(det)<0.001{continue;}
        let inv=mat2x2f(vec2f(projection[1].y,-projection[0].y),vec2f(-projection[1].x,projection[0].x));
        let local=inv*q/det;
        let actual=pitch*val(14);
        // How much of the pixel is on the card, of its own size there.
        let pixel=vec2f(length(vec2f(inv[0].x,inv[1].x)),length(vec2f(inv[0].y,inv[1].y)))/abs(det);
        let inside=saturate(0.5+(0.5*actual-abs(local))/max(pixel,vec2f(1e-6)));
        let cover=inside.x*inside.y;
        if cover<=0.0{continue;}
        let z_there=dot(vec2f(axis_x.z,axis_y.z),local)+near;
        let depth=z_there*sign(u.camera.z);
        if depth<depths.y-0.001*pitch.y{continue;}
        let there=vec3f(org+axis_x.xy*local.x+axis_y.xy*local.y,z_there);
        let is_back=dot(normal,u.camera.xyz-there)>0.0;
        let margin=max(0.5*actual-0.5*val(14),vec2f(0.0));
        var coord=clamp(local,-margin,margin)/max(actual,vec2f(0.0001));
        if is_back {coord*=select(vec2f(-1,1),vec2f(1,-1),around_x);}
        let tex=(vec2f(cell)+0.5+coord)/tiles;
        var c=fx_bilinear(image,u.src,vec2f(u.rect.xy)+tex*size,false);
        if is_back {c=select(vec4f(0),fx_bilinear(back,u.back,source_uv(u.back,tex),false),u.available.x!=0u);}
        // Lit from Light Depth widths of the layer in front of it, as AE 26.2.1; the
        // highlight is what the card mirrors towards the camera. (z goes away from it.)
        let facing=select(-normal,normal,is_back);
        var light=vec3f(u.params[60].xy,-val(62)*size.x);
        var light_rgb=u.params[58].rgb*val(56);
        if val(64)==3.0 && u.light.w!=0.0{light=u.light.xyz;light_rgb=u.light_color.rgb;}
        let to_light=normalize(light-select(there,vec3f(0.5*size,0.0),val(64)==2.0)-vec3f(0.0,0.0,1e-4));
        let to_camera=normalize(u.camera.xyz-there);
        let toward=dot(to_light,facing);
        let diffuse=max(0.0,toward)*val(68);
        let mirrored=max(dot(2.0*toward*facing-to_light,to_camera),0.0);
        let spec=(1.0+0.02*val(72))*pow(max(mirrored,1e-5),val(72))*val(70);
        let lit=vec4f(c.rgb*(vec3f(val(66))+light_rgb*diffuse)+c.a*light_rgb*spec,c.a);
        // Cards in one plane share the pixels between them.
        let same=abs(vec2f(depth)-depths)<vec2f(0.001*pitch.y);
        if same.x{
            let part=min(cover,1.0-covers.x);
            front=(front*covers.x+lit*part)/max(covers.x+part,1e-6);covers.x+=part;
        }else if same.y{
            let part=min(cover,1.0-covers.y);
            behind=(behind*covers.y+lit*part)/max(covers.y+part,1e-6);covers.y+=part;
        }else if depth>depths.x{
            behind=front;front=lit;depths=vec2f(depth,depths.x);covers=vec2f(cover,covers.x);
        }else{
            behind=lit;depths.y=depth;covers.y=cover;
        }
    }}
    return front*covers.x+behind*min(covers.y,1.0-covers.x);
}
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3u){
    let p=vec2i(id.xy)+u.roi.xy;if any(p>=u.roi.zw){return;}
    let size=max(vec2f(1),vec2f(u.rect.zw-u.rect.xy));let pos=vec2f(p)+0.5;
    var c=vec4f(0);
    if u.frame.w>0.5{c=card_wipe(pos,size);}else{c=image_wipe(pos);}
    if u.frame.z==0.0{c=vec4f(clamp(c.rgb,vec3f(0),vec3f(saturate(c.a))),saturate(c.a));}
    textureStore(out,vec2i(id.xy),c);
}
