// As AE's plug-in: squares of half the Size, folded over each other from the
// middle; a mirroring turns, flips or folds every other square on from there.
// Rotation turns what is read, never the squares.
fn shade(p:vec2f)->vec4f {
    let square=max(0.5,value(2)*layer_size().x/200.);
    let center=u.values[1].xy;
    let origin=select(layer_position(vec2f(0.5)),center,value(5)>0.5);
    let d=(p-0.5-origin)/square;
    // A line between two squares is the next one's.
    let odd=(vec2i(floor(d+0.0001))&vec2i(1))==vec2i(1);
    let a=abs(d-2.*round(0.5*d));
    var q=a;
    switch i32(value(3)) {
        case 1:{}
        case 2:{if odd.x!=odd.y {q=a.yx;}}
        case 3:{if odd.x {q=a.yx;}}
        case 4:{if odd.y {q=a.yx;}}
        case 5:{if odd.y {q.y=1.-a.y;}}
        case 8:{if odd.x!=odd.y {q.x=1.-a.x;}}
        default:{
            q=vec2f(min(a.x,a.y),max(a.x,a.y));
            if i32(value(3))==7 && odd.x!=odd.y {q.x=-q.x;}
            // Once more, at half of the eighth.
            if i32(value(3))==9 && q.x>0.41421356*q.y {q=0.70710678*vec2f(q.y-q.x,q.x+q.y);}
        }
    }
    // Past an edge the layer is read back from it.
    let last=max(layer_size()-1.,vec2f(1.));
    let at=abs(center-rotate_2d(q*square,radians(value(4)))-vec2f(u.layer.xy))%(2.*last);
    return sample_source(vec2f(u.layer.xy)+last-abs(last-at)+0.5);
}
