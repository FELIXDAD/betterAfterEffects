// AE's Bevel Edges: a border along the rectangle the layer's pixels fill, lit
// on two sides and shaded on the others (`bevel_edges.rs`).
const TILES=16u;
var<workgroup> box:array<atomic<i32>,4>;

// Each group finds its tile's part of the rectangle, and writes it to two
// texels: half floats hold whole numbers up to 2048 only.
@compute @workgroup_size(8,8)
fn tiles(@builtin(global_invocation_id) id:vec3u,@builtin(workgroup_id) group:vec3u,
         @builtin(local_invocation_id) local:vec3u,@builtin(local_invocation_index) lane:u32) {
    if lane==0u {
        atomicStore(&box[0],FAR); atomicStore(&box[1],FAR);
        atomicStore(&box[2],-FAR); atomicStore(&box[3],-FAR);
    }
    workgroupBarrier();
    let size=vec2u(textureDimensions(input_tex));
    let tile=(size+TILES-1u)/TILES;
    let end=min((group.xy+1u)*tile,size);
    for(var y=group.y*tile.y+local.y;y<end.y;y+=8u) {
        for(var x=group.x*tile.x+local.x;x<end.x;x+=8u) {
            if fx_load(input_tex,u.images[0],vec2i(vec2u(x,y)),false).a>EMPTY {
                atomicMin(&box[0],i32(x)); atomicMin(&box[1],i32(y));
                atomicMax(&box[2],i32(x)+1); atomicMax(&box[3],i32(y)+1);
            }
        }
    }
    workgroupBarrier();
    if lane<2u {
        let v=vec4i(atomicLoad(&box[0]),atomicLoad(&box[1]),atomicLoad(&box[2]),atomicLoad(&box[3]));
        textureStore(out_tex,vec2u(group.x+TILES*lane,group.y),split(v)[lane]);
    }
}
const FAR=1048576;
const EMPTY=0.0019;
fn split(v:vec4i)->array<vec4f,2> {
    let high=vec4i(floor(vec4f(v)/1024.));
    return array<vec4f,2>(vec4f(high),vec4f(v-high*1024));
}
fn whole(high:vec4f,low:vec4f)->vec4f { return high*1024.+low; }

@compute @workgroup_size(8,8)
fn rectangle(@builtin(global_invocation_id) id:vec3u) {
    if any(id.xy>=vec2u(2,1)) {return;}
    var v=vec4f(vec2f(f32(FAR)),vec2f(-f32(FAR)));
    for(var y=0u;y<TILES;y++) { for(var x=0u;x<TILES;x++) {
        let one=whole(textureLoad(map_a,vec2u(x,y),0),textureLoad(map_a,vec2u(x+TILES,y),0));
        v=vec4f(min(v.xy,one.xy),max(v.zw,one.zw));
    }}
    textureStore(out_tex,id.xy,split(vec4i(v))[id.x]);
}

fn evaluate(p:vec2f)->vec4f {
    let c=src(p); // straight
    let box=whole(textureLoad(map_a,vec2u(0,0),0),textureLoad(map_a,vec2u(1,0),0));
    if c.a<=0. || box.z<=box.x {return output(c.rgb,c.a);}
    // Whole pixels at full resolution, from the rectangle's first.
    let coord=u.images[0];
    let first=coord.origin+box.xy/coord.scale;
    let size=(box.zw-box.xy)/coord.scale/u.scale;
    let at=(p-first)/u.scale-0.5;
    let width=value(1u)*(min(size.x,size.y)-1.);
    if width<=0. {return output(c.rgb,c.a);}
    // Left, right, bottom, top, in the order AE prefers them in corners. The
    // right and bottom borders are one pixel wider.
    let depths=array<f32,4>(at.x,size.x-2.-at.x,size.y-2.-at.y,at.y);
    let normals=array<vec2f,4>(vec2f(-1,0),vec2f(1,0),vec2f(0,1),vec2f(0,-1));
    var side=0u;
    for(var i=1u;i<4u;i++) {if depths[i]<depths[side] {side=i;}}
    let border=saturate(width+1.-depths[side]);
    if border<=0. {return output(c.rgb,c.a);}
    let angle=radians(value(2u));
    let light=dot(normals[side],vec2f(sin(angle),-cos(angle)))*value(4u);
    var lit=(c.rgb+light)*u.values[3].rgb;
    if u.float_depth==0u {lit=clamp(lit,vec3f(0),vec3f(1));}
    return output(mix(c.rgb,lit,border),c.a);
}
