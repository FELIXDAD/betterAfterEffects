// Particle Playground: a dot, which is a square, or a copy of a layer.
struct Playground {
    // How large the picture is, and that of the layer.
    view: vec2f,
    own: vec2f,
}
@group(0) @binding(0) var<uniform> u: Playground;
@group(0) @binding(1) var own_tex: texture_2d<f32>;
@group(0) @binding(2) var other_tex: texture_2d<f32>;

struct Shown {
    @builtin(position) at: vec4f,
    // From its middle, along its sides, in pixels.
    @location(0) p: vec2f,
    @location(1) @interpolate(flat) half_size: vec2f,
    @location(2) @interpolate(flat) copies: f32,
    // Premultiplied.
    @location(3) @interpolate(flat) color: vec4f,
}

@vertex
fn corner(
    @builtin(vertex_index) i: u32,
    @location(0) place: vec4f,
    @location(1) how: vec2f,
    @location(2) color: vec4f,
) -> Shown {
    let side = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    // (A pixel more for its edges.)
    let p = side * (place.zw + 1.0);
    let c = cos(how.x);
    let s = sin(how.x);
    let at = place.xy + vec2f(p.x * c - p.y * s, p.x * s + p.y * c);
    let clip = at / u.view * 2.0 - 1.0;
    return Shown(vec4f(clip.x, -clip.y, 0.0, 1.0), p, place.zw, how.y, color);
}

// The layer where `uv` goes from 0 to 1 over it: the mean of about `wide` of its pixels.
fn copy(uv: vec2f, wide: vec2f) -> vec4f {
    let taps = vec2i(clamp(ceil(wide), vec2f(1.0), vec2f(4.0)));
    let last = vec2i(u.own) - 1;
    var sum = vec4f(0.0);
    for (var y = 0; y < taps.y; y++) {
        for (var x = 0; x < taps.x; x++) {
            let aside = (vec2f(f32(x), f32(y)) + 0.5) / vec2f(taps) - 0.5;
            let at = uv * u.own + aside * wide - 0.5;
            let first = vec2i(floor(at));
            let part = at - floor(at);
            let a = textureLoad(own_tex, clamp(first, vec2i(0), last), 0);
            let b = textureLoad(own_tex, clamp(first + vec2i(1, 0), vec2i(0), last), 0);
            let c = textureLoad(own_tex, clamp(first + vec2i(0, 1), vec2i(0), last), 0);
            let d = textureLoad(own_tex, clamp(first + vec2i(1, 1), vec2i(0), last), 0);
            sum += mix(mix(a, b, part.x), mix(c, d, part.x), part.y);
        }
    }
    return sum / f32(taps.x * taps.y);
}

@fragment
fn near(v: Shown) -> @location(0) vec4f {
    // How much of the pixel it covers.
    let covers = clamp(min(v.p + 0.5, v.half_size) - max(v.p - 0.5, -v.half_size), vec2f(0.0), vec2f(1.0));
    let there = covers.x * covers.y;
    if v.copies == 0.0 { return v.color * there; }
    let uv = clamp(0.5 + 0.5 * v.p / v.half_size, vec2f(0.0), vec2f(1.0));
    return copy(uv, 0.5 * u.own / v.half_size) * v.color.a * there;
}
