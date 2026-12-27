// The wipes and the push Premiere makes since 26: their edges are soft and what is mixed there is
// light, a push is as blurred as it is fast. Both pictures are as large as the frame and
// transparent where they are not; places are pixels of the frame.

struct Newer {
    // x0, y0, width, height.
    dst: vec4<i32>,
    goes: vec4<i32>,
    comes: vec4<i32>,
    // Where the first pixel of each is in its texture.
    origins: vec4<u32>,
    // Their alpha: 0 premultiplied, 1 straight, 2 opaque (xy); how the result is written
    // (`Store`, z); along what it goes (w).
    modes: vec4<u32>,
    // The middle (xy) in the frame; how far the edge is, from 0 to 1 (z), how soft (w).
    edge: vec4<f32>,
    // Which way along a line (xy), or the angle a clock starts at in turns (x); how long the
    // line is, or how far the farthest corner (z); how many there are (w).
    along: vec4<f32>,
    // How much farther the far end of a round one is than it looks (x), how much of a box it is
    // (y); backwards (z), from both ends (w). For a push: whether the one that goes moves (x),
    // the one that comes (y); whether they follow each other without end (z).
    form: vec4<f32>,
    // For a push: where the one that goes has got to (xy), the one that comes (zw).
    moved: vec4<f32>,
    // Its blur: a step (xy), how many there are to either side (z), how much of them matters (w).
    // Of one drawn narrow, or made wide again: along x or y (xy), 0, how many pixels one is (w).
    blur: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Newer;
@group(0) @binding(1) var tex_goes: texture_2d<f32>;
@group(0) @binding(2) var tex_comes: texture_2d<f32>;
@group(0) @binding(3) var out: texture_storage_2d<WORKING_FORMAT, write>;

const LINE: u32 = 0u;
const CLOCK: u32 = 1u;
const ROUND: u32 = 2u;
const PUSH: u32 = 3u;
const NARROW: u32 = 4u;
const WIDE: u32 = 5u;
const VIDEO: f32 = 2.4;
const TURN: f32 = 6.283185307;
// How soft an edge without feather is, in pixels: where one ends, where the next one begins.
const HARD: vec2<f32> = vec2(1.8, 1.8);
const HARD_CLOCK: vec2<f32> = vec2(2.2, 2.8);

fn premultiplied(c: vec4<f32>, mode: u32) -> vec4<f32> {
    if mode == 2u { return vec4(c.rgb, 1.0); }
    if mode == 1u { return vec4(c.rgb * c.a, c.a); }
    return c;
}

fn goes(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.goes.xy;
    if any(q < vec2(0)) || any(q >= u.goes.zw) { return vec4(0.0); }
    return premultiplied(textureLoad(tex_goes, vec2<u32>(q) + u.origins.xy, 0), u.modes.x);
}

fn comes(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.comes.xy;
    if any(q < vec2(0)) || any(q >= u.comes.zw) { return vec4(0.0); }
    return premultiplied(textureLoad(tex_comes, vec2<u32>(q) + u.origins.zw, 0), u.modes.y);
}

fn light(c: vec4<f32>) -> vec4<f32> {
    if c.a <= 0.0 { return vec4(0.0); }
    return vec4(pow(max(c.rgb / c.a, vec3(0.0)), vec3(VIDEO)) * c.a, c.a);
}

fn numbers(c: vec4<f32>) -> vec4<f32> {
    if c.a <= 0.0 { return vec4(0.0); }
    return vec4(pow(c.rgb / c.a, vec3(1.0 / VIDEO)) * c.a, c.a);
}

fn smooth_part(x: f32) -> f32 {
    let t = saturate(x);
    return t * t * (3.0 - 2.0 * t);
}

// How large the box with round corners is that `d` is on: u.form.y of it is corner.
fn size_of(d: vec2<f32>) -> f32 {
    let a = abs(d);
    let far = max(a.x, a.y);
    let near = min(a.x, a.y);
    let c = 1.0 - u.form.y;
    if near <= c * far { return far; }
    // (far - c r)^2 + (near - c r)^2 = ((1 - c) r)^2
    let round = 1.0 - c;
    let k = 2.0 * c * c - round * round;
    let sum = c * (far + near);
    let square = dot(d, d);
    if abs(k) < 1e-5 { return square / (2.0 * sum); }
    return (sum - sqrt(max(sum * sum - k * square, 0.0))) / k;
}

// Where in the way of the edge a place is, from 0 to 1, and how much of it a pixel is.
fn way(q: vec2<f32>) -> vec2<f32> {
    let d = q - u.edge.xy;
    if u.modes.w == LINE {
        return vec2(dot(d, u.along.xy) / u.along.z + 0.5, 1.0 / u.along.z);
    }
    if u.modes.w == CLOCK {
        let turn = atan2(d.x, -d.y) / TURN - u.along.x;
        return vec2(fract(turn), 1.0 / (TURN * max(length(d), 0.5)));
    }
    let c = cos(u.along.x * TURN);
    let s = sin(u.along.x * TURN);
    let r = size_of(vec2(d.x * c + d.y * s, d.y * c - d.x * s)) / u.along.z;
    // As if one looked along a tube.
    let more = u.form.x - 1.0;
    if more < 1e-4 { return vec2(r, 1.0 / u.along.z); }
    let deep = 1.0 + more * r;
    return vec2(log(deep) / log(u.form.x), more / (deep * log(u.form.x) * u.along.z));
}

// How much of the one that comes there is.
fn part(q: vec2<f32>) -> f32 {
    let at = way(q);
    var x = select(at.x, 1.0 - at.x, u.form.z > 0.0);
    var pixel = at.y;
    if u.form.w > 0.0 {
        x = 2.0 * min(x, 1.0 - x);
        pixel *= 2.0;
    }
    let several = u.along.w > 1.0;
    if several {
        x = fract(x * u.along.w);
        pixel *= u.along.w;
    }
    let least = select(HARD, HARD_CLOCK, u.modes.w == CLOCK) * pixel;
    let soft = max(u.edge.w, least.x);
    let m = smooth_part((u.edge.z - x) / soft + 0.5);
    if !several && (u.modes.w != CLOCK || u.form.w > 0.0) { return m; }
    // Where one begins the one before it ends.
    let begun = smooth_part(x / least.y + 0.5);
    let next = smooth_part((x - 1.0) / least.y + 0.5);
    let before = smooth_part((u.edge.z - x - 1.0) / soft + 0.5);
    let after = smooth_part((u.edge.z - x + 1.0) / soft + 0.5);
    return mix(mix(before, m, begun), after, next);
}

fn inside(p: vec2<i32>) -> bool {
    let q = p - vec2<i32>(u.edge.xy);
    return all(q >= vec2(0)) && all(q < vec2<i32>(u.along.xy));
}

// What there is of the pictures that move, premultiplied: the one that is still lies below.
fn moving(p: vec2<i32>) -> vec4<f32> {
    if u.form.z > 0.0 {
        let corner = vec2<i32>(u.edge.xy);
        let size = vec2<i32>(u.along.xy);
        let q = p - corner - vec2<i32>(u.moved.xy);
        let i = vec2<i32>(floor(vec2<f32>(q) / vec2<f32>(size)));
        let at = q - i * size + corner;
        if ((i.x + i.y) & 1) != 0 { return comes(at); }
        return goes(at);
    }
    let b = p - vec2<i32>(u.moved.zw);
    if inside(b) && u.form.y > 0.0 { return comes(b); }
    let a = p - vec2<i32>(u.moved.xy);
    if inside(a) && u.form.x > 0.0 { return goes(a); }
    return vec4(0.0);
}

// How much of a place the pictures that move take.
fn taken(p: vec2<i32>) -> f32 {
    if u.form.z > 0.0 { return 1.0; }
    let b = inside(p - vec2<i32>(u.moved.zw)) && u.form.y > 0.0;
    let a = inside(p - vec2<i32>(u.moved.xy)) && u.form.x > 0.0;
    return f32(a || b);
}

fn pushed(p: vec2<i32>) -> vec4<f32> {
    if u.blur.z <= 0.0 {
        if taken(p) > 0.0 { return moving(p); }
        return select(comes(p), goes(p), u.form.x <= 0.0);
    }
    var c = vec4(0.0);
    var there = 0.0;
    var all_of = 0.0;
    let n = i32(u.blur.z);
    for (var i = -n; i <= n; i++) {
        let w = exp(-0.5 * f32(i * i) * u.blur.w);
        let q = p + vec2<i32>(round(u.blur.xy * f32(i)));
        c += light(moving(q)) * w;
        there += taken(q) * w;
        all_of += w;
    }
    // (Both move: at the edges of the frame there may be nothing beyond them.)
    if u.form.x > 0.0 && u.form.y > 0.0 { return numbers(c / max(there, 1e-6)); }
    let still = select(comes(p), goes(p), u.form.x <= 0.0);
    return numbers(c / all_of + light(still) * (1.0 - there / all_of));
}

// A push along which a pixel is several of the frame's: what they are on average.
fn narrow(p: vec2<i32>) -> vec4<f32> {
    let corner = vec2<i32>(u.edge.xy);
    let way = vec2<i32>(u.blur.xy);
    let k = i32(u.blur.w);
    let first = corner + (p - corner) * (1 + (k - 1) * way);
    var c = vec4(0.0);
    for (var i = 0; i < k; i++) { c += light(pushed(first + i * way)); }
    return numbers(c / f32(k));
}

// That one, smooth by now, in the frame's pixels again.
fn wide(p: vec2<i32>) -> vec4<f32> {
    let k = mix(vec2(1.0), vec2(u.blur.w), u.blur.xy);
    let q = (vec2<f32>(p) - u.edge.xy + 0.5) / k - 0.5 + u.edge.xy;
    let at = vec2<i32>(floor(q));
    let t = dot(q - floor(q), u.blur.xy);
    return mix(goes(at), goes(at + vec2<i32>(u.blur.xy)), t);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let p = vec2<i32>(id.xy) + u.dst.xy;
    var c: vec4<f32>;
    if u.modes.w == PUSH {
        c = pushed(p);
    } else if u.modes.w == NARROW {
        c = narrow(p);
    } else if u.modes.w == WIDE {
        c = wide(p);
    } else {
        let m = part(vec2<f32>(p) + 0.5);
        if m <= 0.0 {
            c = goes(p);
        } else if m >= 1.0 {
            c = comes(p);
        } else {
            c = numbers(mix(light(goes(p)), light(comes(p)), m));
        }
    }
    textureStore(out, id.xy, fx_stored(c, u.modes.z));
}
