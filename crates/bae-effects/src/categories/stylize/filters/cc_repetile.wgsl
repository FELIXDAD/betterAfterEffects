// As AE's plug-in, from AE 26.2.1 on a picture of its own coordinates. The tilings that
// turn tiles by a quarter cut the layer to a square, from its first corner. A tile
// is the layer's pixels in another order, never between them.
fn turned(tiling:i32)->bool {
    return (tiling>=6 && tiling<=10) || (tiling>=12 && tiling<=15);
}
// Of the tile `tile`, which pixel of the layer lies at `at`.
fn tile_pixel(tiling:i32,tile:vec2i,at:vec2f,size:vec2f)->vec2f {
    let last=size-1.;
    let parity=tile&vec2i(1);
    let odd=(parity.x^parity.y)!=0;
    // Quarter turns: 1 to the right, 3 to the left; 4: over the diagonal.
    var turn=0;
    switch tiling {
        case 2: {return vec2f(select(at.x,last.x-at.x,odd),at.y);}
        case 3: {return vec2f(at.x,select(at.y,last.y-at.y,odd));}
        case 4: {return select(at,last-at,parity!=vec2i(0));}
        case 5: {return select(at,last-at,odd);}
        case 6: {turn=select(0,4,odd);}
        case 7: {turn=select(0,3,odd);}
        case 8: {turn=select(0,1,odd);}
        case 9: {turn=select(select(0,1,parity.x!=0),select(3,2,parity.x!=0),parity.y!=0);}
        // (As random as AE's, not the same.)
        case 10: {turn=i32(floor(fract(sin(dot(vec2f(tile),vec2f(91.7,17.3)))*43567.)*4.));}
        case 13: {turn=(tile.x+tile.y)&3;}
        case 14: {turn=(-tile.x-tile.y)&3;}
        case 15: {
            let i=(tile.x+2*parity.y)&3;
            turn=select(select(0,3,i==1),select(1,2,i==3),i>=2);
        }
        default: {return at;}
    }
    switch turn {
        case 1: {return vec2f(at.y,last.x-at.x);}
        case 2: {return last-at;}
        case 3: {return vec2f(last.y-at.y,at.x);}
        case 4: {return at.yx;}
        default: {return at;}
    }
}
// Every other row stands half a tile further, the first half of each tile in it a pixel
// less; of an uneven width between two pixels.
fn laid(at:vec2f,whole:vec2f)->f32 {
    if (i32(floor(at.y/whole.y))&1)==0 {return at.x;}
    let t=at.x-floor(at.x/whole.x)*whole.x;
    return at.x+0.5*whole.x-select(0.,1.,t<0.5*whole.x+1.);
}
fn brick(at:vec2f,whole:vec2f)->vec4f {
    let x=laid(at,whole);
    let y=at.y-floor(at.y/whole.y)*whole.y;
    let a=vec2i(vec2f(floor(x),ceil(x)));
    let w=i32(whole.x);
    let b=vec2f(((a%w)+w)%w);
    let origin=vec2f(u.layer.xy)+0.5;
    let left=fx_sample(input_tex,u.images[0],origin+vec2f(b.x,y),false);
    if b.x==b.y {return left;}
    return 0.5*(left+fx_sample(input_tex,u.images[0],origin+vec2f(b.y,y),false));
}
fn tiled(x:vec2f)->vec4f {
    let tiling=i32(value(5));
    let whole=vec2f(u.layer.zw-u.layer.xy);
    let size=select(whole,vec2f(min(whole.x,whole.y)),turned(tiling));
    var at=x-vec2f(u.layer.xy);
    if tiling==16 {at=clamp(at,vec2f(0),whole-1.);}
    if tiling==17 {return brick(at,whole);}
    let tile=floor(at/size);
    let pixel=tile_pixel(tiling,vec2i(tile),at-tile*size,size);
    return fx_sample(input_tex,u.images[0],vec2f(u.layer.xy)+pixel+0.5,false);
}
fn shade(p:vec2f)->vec4f {
    let tiling=i32(value(5));
    let whole=vec2f(u.layer.zw-u.layer.xy);
    let x=p-0.5;
    let place=x-vec2f(u.layer.xy);
    if tiling==11 {
        if any(place<vec2f(0)) || any(place>=whole) {return vec4f(0);}
        return fx_sample(input_tex,u.images[0],p,false);
    }
    let blend=saturate(value(6));
    if blend<=0. {return tiled(x);}
    // Over a quarter of a tile a border goes over into what lies as far beyond it: half
    // of each on the border itself.
    let size=select(whole,vec2f(min(whole.x,whole.y)),turned(tiling));
    var shifted=place;
    if tiling==17 {shifted.x=laid(place,whole);}
    let inside=shifted-floor(shifted/size)*size;
    let low=inside<0.5*size;
    let near=select(size-inside,inside,low);
    let beyond=x+select(2.*(size-inside)-1.,-2.*inside-1.,low);
    let other=1.-smoothstep(vec2f(0),0.25*blend*size,near);
    let own=1./(1.+other);
    let there=1.-own;
    var sum=own.x*own.y*tiled(x);
    if other.x>0. {sum+=there.x*own.y*tiled(vec2f(beyond.x,x.y));}
    if other.y>0. {sum+=own.x*there.y*tiled(vec2f(x.x,beyond.y));}
    if other.x>0. && other.y>0. {sum+=there.x*there.y*tiled(beyond);}
    return sum;
}
