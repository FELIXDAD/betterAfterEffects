// What CC Glass and CC Blobbylize show at `p`, where their surface moves the picture by
// `moved` (AE 26.2.1, read off ramps and single columns): the mean of a pixel, and half
// as far as it is moved, to the right and down of the place. Where that is past an edge
// of the layer, its end folds back and it comes along.
fn smeared(p:vec2f,moved:vec2f)->vec4f {
    let place=p-0.5+moved;let size=1.+0.5*abs(moved);
    let low=vec2f(u.layer.xy);let high=vec2f(u.layer.zw);
    var start=select(place,2.*(high-size)-place,place+size>high);
    start=select(start,2.*low-start,start<low);
    let hi=start+size;
    let begin=floor(start);let end=ceil(hi);
    // Of more than 16 across every other, third ...
    let stride=ceil((end-begin)/16.);
    var sum=vec4f(0);var all=0.;
    for(var y=begin.y;y<end.y;y+=stride.y){
        let tall=min(y+1.,hi.y)-max(y,start.y);
        for(var x=begin.x;x<end.x;x+=stride.x){
            let weight=tall*(min(x+1.,hi.x)-max(x,start.x));
            sum+=weight*fx_bilinear(input_tex,u.images[0],vec2f(x,y)+0.5,false);
            all+=weight;
        }
    }
    return sum/max(all,1e-6);
}
