struct Uniforms {
    rect: vec4i, kind: u32, mode: u32, original: f32, how: u32, ripple: vec4f, material: vec4f, light: vec4f, position: vec4f, metal: vec4f, blobs: vec4f
}

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var input_tex: texture_2d<f32>;
@group(0) @binding(2) var overlay: texture_2d<f32>;
@group(0) @binding(3) var output_tex: texture_storage_2d<WORKING_FORMAT, write>;
fn store(xy: vec2i, c: vec4f) {
    textureStore(output_tex, xy, fx_stored(c, u.how));
}
// CC Mr. Mercury and CC Glue Gun: how much of it is over a pixel of the overlay. There is
// some where that is more than `blobs.x`.
fn mercury_at(xy: vec2i) -> f32 {
    return textureLoad(overlay, clamp(xy, vec2i(0), u.rect.zw - 1), 0).r;
}
// The mean of the layer's straight colours over the pixels within `side` of `p`. The end
// past an edge of the layer is turned back, and the rest lies before it.
fn mean(p: vec2f, side: vec2f) -> vec4f {
    const TAPS = 16.0;
    let size = u.metal.yz;
    var lo = p - side;
    lo = select(lo, 2.0 * size - lo - 4.0 * side, lo + 2.0 * side > size);
    lo = select(lo, -lo, lo < vec2f(0.0));
    let hi = lo + 2.0 * side;
    let first = floor(lo);
    let count = ceil(hi) - first;
    let stride = max(vec2f(1.0), count / TAPS);
    var sum = vec4f(0.0);
    var all = 0.0;
    for (var y = 0.0; y < min(count.y, TAPS); y += 1.0) {
        let top = first.y + y * stride.y;
        let high = min(hi.y, top + stride.y) - max(lo.y, top);
        for (var x = 0.0; x < min(count.x, TAPS); x += 1.0) {
            let left = first.x + x * stride.x;
            let w = high * (min(hi.x, left + stride.x) - max(lo.x, left));
            let q = clamp(floor(vec2f(left, top) + 0.5 * stride), vec2f(0.0), size - 1.0);
            let c = textureLoad(input_tex, vec2i(q), 0);
            sum += w * vec4f(c.rgb / max(c.a, 0.00001), c.a);
            all += w;
        }
    }
    return sum / all;
}
// Its surface leans as its influence falls away, `blobs.y` times, seen from within: more
// towards the rim, where nothing is left above `blobs.x`. The layer shows in it moved that
// way by up to an eighth of its width, times `blobs.z`, and smeared half as far. `blobs.w`:
// its edge lies as that of the other CC effects' surfaces does.
fn mercury(xy: vec2i, src: vec2f) -> vec4f {
    let here = mercury_at(xy);
    let fall = vec2f(mercury_at(xy - vec2i(1, 0)), mercury_at(xy - vec2i(0, 1))) - here;
    var above = here - u.blobs.x;
    var cover = saturate(0.5 + above / max(length(fall), 0.0001)) * f32(here > 0.0);
    if u.blobs.w != 0.0 {
        // Between a pixel, the one before and the one above, as much as is over it.
        let high = here + max(0.0, max(fall.x, fall.y));
        let low = here + min(0.0, min(fall.x, fall.y));
        above = high - u.blobs.x;
        cover = saturate(above / max(high - low, 0.000001));
    }
    if cover <= 0.0 { return vec4f(0.0); }
    let n = normalize(vec3f(u.blobs.y * fall / max(above, 0.0001), 1.0));
    let moved = n.xy * u.metal.y * 0.125 * u.blobs.z;
    let side = 0.25 * abs(moved);
    let c = mean(src + moved + side, side + 0.5);
    let up = clamp(u.ripple.w, -1.0, 1.0);
    var way = vec3f(vec2f(sin(u.position.z), -cos(u.position.z)) * (1.0 - abs(up)), up);
    if u.position.w == 2.0 { way = vec3f(u.position.xy - src, up * u.metal.y); }
    let light = normalize(way);
    let facing = dot(n, light);
    let shine = pow(max(0.0, 2.0 * facing * n.z - light.z), 1.0 / max(0.0001, u.material.w));
    let lit = u.ripple.z * u.light.rgb;
    let color = c.rgb * (u.material.x + max(0.0, facing) * u.material.y * lit)
        + mix(vec3f(1.0), c.rgb, u.metal.x) * shine * u.material.z * lit;
    let alpha = min(1.0, cover * u.metal.w * c.a);
    return vec4f(color * alpha, alpha);
}
// The layer at `p`, in the middle of four pixels, with those of its edge past it.
fn between(p: vec2f) -> vec4f {
    let low = floor(p);
    let share = p - low;
    let last = vec2i(u.metal.yz) - 1;
    let q = vec2i(low);
    let at = array<vec4f, 4>(
        textureLoad(input_tex, clamp(q, vec2i(0), last), 0),
        textureLoad(input_tex, clamp(q + vec2i(1, 0), vec2i(0), last), 0),
        textureLoad(input_tex, clamp(q + vec2i(0, 1), vec2i(0), last), 0),
        textureLoad(input_tex, clamp(q + vec2i(1, 1), vec2i(0), last), 0),
    );
    return mix(mix(at[0], at[1], share.x), mix(at[2], at[3], share.x), share.y);
}
@compute @workgroup_size(8, 8)
fn composite(@builtin(global_invocation_id) tid: vec3u) {
    let xy = vec2i(tid.xy);
    if any(xy >= u.rect.zw) {
        return;
    }
    let src = xy + u.rect.xy;
    let bg = textureLoad(input_tex, src, 0);
    let fg = textureLoad(overlay, xy, 0);
    var result = fg;
    if u.kind == 13u || u.kind == 20u {
        store(xy, mercury(xy, vec2f(src) + 0.5));
        return;
    }
    if u.kind == 5u {
        let slope = fg.rg * u.ripple.y;
        let n = normalize(vec3f(slope, 1.));
        let base = between(vec2f(src) + n.xy * u.ripple.x);
        let up = clamp(u.ripple.w, -1., 1.);
        var way = vec3f(vec2f(sin(u.position.z), -cos(u.position.z)) * (1.-abs(up)), up);
        if u.position.w == 2. { way = vec3f(u.position.xy-vec2f(src), up * u.metal.y); }
        let light = normalize(way + .000001);
        let facing = dot(n, light);
        let shine = pow(max(0., 2. * facing * n.z-light.z), 1./max(.0001, u.material.w));
        let lit = u.ripple.z * u.light.rgb;
        let flat = base.rgb * (u.material.x + max(0., facing) * u.material.y * lit);
        let spec = u.material.z * lit * shine * mix(vec3f(base.a), base.rgb, u.metal.x);
        result = vec4f(flat + spec, base.a);
    } else if u.kind == 6u {
        result = mix(fg, bg, u.original);
    } else {
        let back = bg * u.original;
        result = fg + back * (1.-fg.a);
        switch u.mode {
            case 2u: {
                result = vec4f(fg.rgb + back.rgb-fg.rgb * back.rgb, result.a);
            }
            case 3u: {
                result = vec4f(fg.rgb + back.rgb, result.a);
            }
            case 4u: {
                result.a = 1.;
            }
            case 5u: {
                result = vec4f(fg.rgb * (1.-back.a) + back.rgb * (1.-fg.a) + max(fg.rgb * back.a, back.rgb * fg.a), result.a);
            }
            default: {
            }
        }
    }
    if u.kind == 9u && u.ripple.w > 0. {
        let guides=array<vec4f,2>(u.ripple,u.material);
        for(var i=0u;i<2u;i++){
            let guide=guides[i];
            let distance_from_edge=abs(length(vec2f(xy)+.5-guide.xy)-guide.z);
            let line=select(0.,1.-smoothstep(.4,1.4,distance_from_edge),guide.z>0.);
            result=mix(result,vec4f(1.,.65,.22,1.),line);
        }
    }
    store(xy, result);
}
