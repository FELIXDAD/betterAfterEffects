// CC Pixel Polly (AE 26.2.1): the picture in triangles or squares, each thrown from
// where the force is and turning on its own. An instance is a piece.
struct Pieces {
    // The part drawn, in pixels of the layer; the layer in its texture.
    view: vec4f,
    source: vec4f,
    size: vec2f,
    center: vec2f,
    scale: f32,
    // Half a piece's height and width.
    half: f32,
    // How far it has gone at full speed and down; how far it has turned.
    force: f32,
    fall: f32,
    turn: f32,
    aimless: f32,
    uneven: f32,
    seed: u32,
    columns: u32,
    // Triangles, or squares; a picture in each, or a colour.
    triangles: u32,
    flat_color: u32,
}
// What is opaque: after a few blends of half floats that is a step or two below 1.
const WHOLE = 0.9985;
@group(0) @binding(0) var<uniform> u: Pieces;
@group(0) @binding(1) var src: texture_2d<f32>;
struct Piece {
    @builtin(position) at: vec4f,
    // From its middle, in pixels of the layer, and where that is.
    @location(0) off: vec2f,
    @location(1) @interpolate(flat) middle: vec2f,
    // How light it is, and whether a triangle's tip is up.
    @location(2) @interpolate(flat) shape: vec2f,
}
fn random3(id: u32) -> vec3f {
    var v = vec3u(id, id ^ 0x9e3779b9u, id ^ 0x85ebca6bu) ^ vec3u(u.seed);
    for (var i = 0; i < 2; i++) { v = (v ^ (v >> vec3u(16u))) * 0x7feb352du; }
    return vec3f(v >> vec3u(8u)) / 16777216.0;
}
fn turned(p: vec3f, a: vec3f) -> vec3f {
    let c = cos(a);
    let s = sin(a);
    var q = vec3f(p.x, c.x * p.y - s.x * p.z, s.x * p.y + c.x * p.z);
    q = vec3f(c.y * q.x + s.y * q.z, q.y, c.y * q.z - s.y * q.x);
    return vec3f(c.z * q.x - s.z * q.y, s.z * q.x + c.z * q.y, q.z);
}
@vertex
fn vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) id: u32) -> Piece {
    let place = vec2u(id % u.columns, id / u.columns);
    let across = select(2.0, 1.0, u.triangles == 1u) * u.half;
    let middle = vec2f(f32(place.x) * across, f32(place.y) * 2.0 * u.half);
    let one = random3(id);
    let two = random3(id ^ 0x2545f491u);
    // Away from the force, and as likely towards the camera as from it.
    let from_force = middle - u.center;
    let straight = vec3f(from_force, (one.x - 0.5) * 0.5 * u.size.x);
    // Direction Randomness goes over to any way at all.
    let any_way = (two - 0.5) * 0.5 * u.size.x;
    let aim = normalize(mix(straight, any_way, u.aimless) + 0.000001);
    let speed = mix(min(1.0, 2.0 - 2.0 * u.uneven), 1.0 + 2.1 * u.uneven, one.y);
    let turning = u.turn * (random3(id ^ 0x1b873593u) - random3(id ^ 0x71c9f3a7u));
    let camera = 1.20710678 * u.size.x;
    let at = vec3f(middle - 0.5 * u.size + vec2f(0.0, u.fall), 0.0) + aim * speed * u.force;
    // (A little over the edge, for the rim to end in.)
    let rim = 1.5 * max(1.0, (camera + at.z) / camera) / u.scale;
    let off = (vec2f(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - 1.0) * (u.half + rim);
    let p = at + turned(vec3f(off, 0.0), turning);
    let normal = turned(vec3f(0.0, 0.0, 1.0), turning);
    // None behind the camera; what is nearest hides the rest.
    let far = camera + p.z;
    let seen = p.xy * camera + 0.5 * u.size * far;
    let ndc = (seen - u.view.xy * far) / u.view.zw * 2.0 - far;
    let shade = clamp(0.3 * (normal.x + normal.y), -0.37, 0.37);
    let up = select(-1.0, 1.0, ((place.x + place.y) & 1u) == 0u);
    return Piece(vec4f(ndc.x, -ndc.y, 1.0, far), off, middle, vec2f(shade, up));
}
fn load(q: vec2i) -> vec4f {
    // Clear outside the layer.
    if any(q < vec2i(0)) || any(q >= vec2i(u.source.zw)) { return vec4f(0.0); }
    return textureLoad(src, q, 0);
}
fn picture(at: vec2f) -> vec4f {
    let p = at * u.scale + u.source.xy - 0.5;
    let q = vec2i(floor(p));
    let f = p - floor(p);
    let above = mix(load(q), load(q + vec2i(1, 0)), f.x);
    let below = mix(load(q + vec2i(0, 1)), load(q + vec2i(1, 1)), f.x);
    return mix(above, below, f.y);
}
fn drawn(b: Piece, rim: bool) -> vec4f {
    // How far inside its edges, in pixels of the picture drawn.
    var inside = u.half - abs(b.off);
    if u.triangles == 1u {
        // Half as wide in the middle, from a tip to all of its width.
        inside = vec2f(0.5 * (u.half + b.shape.y * b.off.y) - abs(b.off.x), u.half - b.shape.y * b.off.y);
    }
    let slope = vec2f(length(vec2f(dpdx(inside.x), dpdy(inside.x))), length(vec2f(dpdx(inside.y), dpdy(inside.y))));
    let edges = saturate(0.5 - inside / max(slope, vec2f(0.000001)));
    // (Three quarters there in the middle of an edge, as in AE.)
    let clear = max(edges.x, edges.y);
    let cover = 1.0 - clear * clear;
    var c: vec4f;
    if u.flat_color == 1u {
        c = load(vec2i(floor(b.middle * u.scale + u.source.xy)));
    } else {
        c = picture(b.middle + b.off);
    }
    // Turned to the light it goes to white, else to black.
    let shade = b.shape.x;
    c = vec4f(mix(c.rgb * min(1.0, 1.0 + shade), vec3f(c.a), max(shade, 0.0)), c.a) * cover;
    // The rims, and what is not opaque, go over what is behind them.
    if c.a <= 0.0 || (c.a < WHOLE) != rim { discard; }
    return c;
}
@fragment
fn inside(b: Piece) -> @location(0) vec4f {
    return drawn(b, false);
}
@fragment
fn rim(b: Piece) -> @location(0) vec4f {
    return drawn(b, true);
}
