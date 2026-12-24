// Foam: a bubble, or a line of what is drawn before the bubbles have pictures.
struct Foam {
    // How large the picture is, and where the layer begins on it.
    view: vec2f,
    corner_at: vec2f,
    layer: vec2f,
    // How large the picture of a bubble and what shows in the bubbles are.
    own: vec2f,
    sky: vec2f,
    // Which picture; 0: a circle.
    look: u32,
    nothing: u32,
    reflects: f32,
    converges: f32,
    spare: vec2f,
}
@group(0) @binding(0) var<uniform> u: Foam;
@group(0) @binding(1) var own_tex: texture_2d<f32>;
@group(0) @binding(2) var sky_tex: texture_2d<f32>;

const RING = 0u;
const UNIVERSE = 2u;

struct Shown {
    @builtin(position) at: vec4f,
    // From its middle, in halves of its width and height.
    @location(0) p: vec2f,
    @location(1) @interpolate(flat) half_size: vec2f,
    @location(2) @interpolate(flat) middle: vec2f,
    @location(3) @interpolate(flat) aside: f32,
    @location(4) @interpolate(flat) what: u32,
    @location(5) @interpolate(flat) turn: f32,
}

fn turned(p: vec2f, angle: f32) -> vec2f {
    let c = cos(angle);
    let s = sin(angle);
    return vec2f(p.x * c - p.y * s, p.x * s + p.y * c);
}

@vertex
fn corner(@builtin(vertex_index) i: u32, @location(0) place: vec4f, @location(1) how: vec3f) -> Shown {
    let what = u32(how.z);
    let side = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    // (A pixel more for its edge; a turned square reaches further than a circle.)
    let square = what > UNIVERSE && u.look == 1u;
    let half_size = max(place.zw, vec2f(1e-3));
    let p = side * (select(1.0, 1.4143, square) + 1.0 / half_size);
    let at = place.xy + turned(p * half_size, how.x);
    let clip = at / u.view * 2.0 - 1.0;
    return Shown(vec4f(clip.x, -clip.y, 0.0, 1.0), p, half_size, place.xy, how.y, what, how.x);
}

// A picture where `uv` goes from 0 to 1 over it: the mean of about `wide` of its pixels.
fn picture(tex: texture_2d<f32>, size: vec2f, uv: vec2f, wide: vec2f) -> vec4f {
    let taps = vec2i(clamp(ceil(wide), vec2f(1.0), vec2f(4.0)));
    let last = vec2i(size) - 1;
    var sum = vec4f(0.0);
    for (var y = 0; y < taps.y; y++) {
        for (var x = 0; x < taps.x; x++) {
            let aside = (vec2f(f32(x), f32(y)) + 0.5) / vec2f(taps) - 0.5;
            let at = uv * size + aside * wide - 0.5;
            let first = vec2i(floor(at));
            let part = at - floor(at);
            let a = textureLoad(tex, clamp(first, vec2i(0), last), 0);
            let b = textureLoad(tex, clamp(first + vec2i(1, 0), vec2i(0), last), 0);
            let c = textureLoad(tex, clamp(first + vec2i(0, 1), vec2i(0), last), 0);
            let d = textureLoad(tex, clamp(first + vec2i(1, 1), vec2i(0), last), 0);
            sum += mix(mix(a, b, part.x), mix(c, d, part.x), part.y);
        }
    }
    return sum / f32(taps.x * taps.y);
}

// What a kind of bubble looks like: its middle, and its rim at the top, right, bottom and
// left. `middle.a` and `rim_a`: how opaque it is there, `power`: how fast that grows.
struct Look {
    middle: vec4f,
    top: vec3f,
    right: vec3f,
    bottom: vec3f,
    left: vec3f,
    glint: vec3f,
    rim_a: f32,
    power: f32,
    // How much it is marbled.
    veins: f32,
}

fn look(kind: u32) -> Look {
    // Most are clear in the middle and nearly opaque at the rim, like glass.
    var l = Look(vec4f(0.0, 0.0, 0.0, 0.145), vec3f(0.0), vec3f(0.0), vec3f(0.0), vec3f(0.0),
        vec3f(1.0), 0.99, 2.4, 0.0);
    switch kind {
        case 4u: { // Amber Bock
            l.middle = vec4f(0.16, 0.02, 0.0, 0.32); l.top = vec3f(1.0, 0.25, 0.14);
            l.right = vec3f(0.42, 0.18, 0.02); l.bottom = vec3f(1.0, 0.92, 0.62); l.left = l.right;
            l.rim_a = 0.85; l.power = 2.0; l.glint = vec3f(1.0, 0.55, 0.45);
        }
        case 5u: { // Water Beads
            l.middle = vec4f(0.36, 0.3, 0.62, 0.145); l.top = vec3f(0.14, 0.32, 0.42);
            l.right = vec3f(0.42, 0.3, 0.76); l.bottom = vec3f(0.5, 0.4, 0.72);
            l.left = vec3f(0.24, 0.44, 0.45); l.veins = 0.8;
        }
        case 6u: { // Spit
            l.middle = vec4f(1.0, 1.0, 1.0, 0.0); l.top = vec3f(1.0); l.right = l.top;
            l.bottom = vec3f(0.88, 1.0, 0.97); l.left = l.top; l.rim_a = 0.9; l.power = 8.0;
        }
        case 7u: { // Cartoon Coffee
            l.middle = vec4f(0.75, 0.4, 0.06, 0.145); l.top = vec3f(0.5, 0.36, 0.06);
            l.right = vec3f(0.72, 0.56, 0.08); l.bottom = vec3f(1.0, 0.8, 0.08);
            l.left = vec3f(0.8, 0.54, 0.08); l.glint = vec3f(0.0);
        }
        case 8u: { // Winter Stream
            l.middle = vec4f(vec3f(0.4), 0.145); l.top = vec3f(0.72); l.right = vec3f(0.1);
            l.bottom = vec3f(0.0); l.left = vec3f(0.6);
        }
        case 9u: { // Soda Water
            l.middle = vec4f(0.06, 0.04, 0.16, 0.145); l.top = vec3f(0.17, 0.12, 0.44);
            l.right = vec3f(0.3, 0.22, 0.6); l.bottom = vec3f(0.74, 0.62, 1.0);
            l.left = vec3f(0.2, 0.2, 0.4); l.glint = vec3f(0.95, 0.75, 1.0);
        }
        case 10u: { // Orange Soda
            l.middle = vec4f(0.46, 0.2, 0.08, 0.145); l.top = vec3f(1.0, 0.45, 0.03);
            l.right = vec3f(0.08, 0.3, 0.6); l.bottom = vec3f(0.14, 0.78, 0.95);
            l.left = vec3f(0.95, 0.46, 0.08); l.glint = vec3f(1.0, 0.95, 0.4);
        }
        case 11u: { // Nuclear Waste
            l.middle = vec4f(0.56, 0.68, 0.58, 0.145); l.top = vec3f(0.38, 0.45, 1.0);
            l.right = vec3f(0.36, 0.46, 0.42); l.bottom = vec3f(0.4, 1.0, 0.14);
            l.left = vec3f(0.28, 0.8, 0.45); l.glint = vec3f(0.9, 0.85, 1.0);
        }
        case 12u: { // Red Tide
            l.middle = vec4f(0.56, 0.24, 0.27, 0.2); l.top = vec3f(1.0, 0.64, 0.56);
            l.right = vec3f(0.95, 0.56, 0.5); l.bottom = l.right; l.left = l.top;
            l.glint = vec3f(0.8, 0.5, 0.5); l.power = 3.2;
        }
        case 13u: { // Magma Marbles
            l.middle = vec4f(0.95, 0.25, 0.02, 0.5); l.top = vec3f(0.85, 0.02, 0.08);
            l.right = vec3f(0.16, 0.0, 0.04); l.bottom = vec3f(0.65, 0.08, 0.02);
            l.left = vec3f(1.0, 0.32, 0.0); l.power = 2.0; l.veins = 0.6;
            l.glint = vec3f(1.0, 0.75, 0.4);
        }
        case 14u: { // Sunset Foam
            l.middle = vec4f(0.75, 0.3, 0.03, 0.145); l.top = vec3f(1.0, 0.33, 0.0);
            l.right = vec3f(0.3, 0.14, 0.02); l.bottom = vec3f(0.12, 0.08, 0.02);
            l.left = vec3f(0.8, 0.08, 0.0); l.glint = vec3f(0.0);
        }
        case 15u: { // Pepto
            l.middle = vec4f(0.52, 0.16, 0.18, 0.145); l.top = vec3f(0.94, 0.4, 0.52);
            l.right = vec3f(1.0, 0.92, 0.96); l.bottom = vec3f(0.97, 0.7, 0.84);
            l.left = vec3f(0.76, 0.24, 0.33); l.glint = vec3f(0.0);
        }
        case 16u: { // Algae
            l.middle = vec4f(0.0, 0.3, 0.04, 0.145); l.top = vec3f(0.0, 0.26, 0.03);
            l.right = vec3f(0.0, 0.34, 0.03); l.bottom = vec3f(0.0, 0.78, 0.2);
            l.left = vec3f(0.0, 0.5, 0.16); l.glint = vec3f(0.0); l.veins = 0.2;
        }
        case 17u: { // Blisters
            l.middle = vec4f(1.0, 0.56, 0.32, 0.2); l.top = vec3f(0.9, 0.5, 0.34);
            l.right = vec3f(0.42, 0.28, 0.08); l.bottom = vec3f(0.38, 0.26, 0.1);
            l.left = vec3f(0.88, 0.48, 0.37); l.glint = vec3f(0.0);
        }
        case 18u: { // Bubble Wrap
            l.middle = vec4f(0.0, 0.08, 0.14, 0.145); l.top = vec3f(0.0, 0.34, 0.46);
            l.right = vec3f(0.08, 0.78, 0.84); l.bottom = vec3f(0.0, 0.26, 0.36);
            l.left = vec3f(0.0, 0.06, 0.1); l.glint = vec3f(0.0);
        }
        case 19u: { // Grape Soda
            l.middle = vec4f(0.08, 0.05, 0.06, 0.145); l.top = vec3f(0.16, 0.04, 0.6);
            l.right = vec3f(0.16, 0.08, 0.14); l.bottom = vec3f(0.78, 0.4, 0.02);
            l.left = vec3f(0.14, 0.05, 0.2); l.glint = vec3f(0.5, 0.5, 0.9);
        }
        default: { // Default Bubble
            l.middle = vec4f(0.1, 0.34, 0.6, 0.0); l.top = vec3f(0.24, 0.08, 0.6);
            l.right = vec3f(0.44, 0.06, 0.46); l.bottom = vec3f(0.84, 0.54, 0.05);
            l.left = vec3f(0.12, 0.08, 0.55); l.rim_a = 0.92; l.power = 2.8; l.veins = 0.3;
            l.glint = vec3f(0.95, 0.85, 0.3);
        }
    }
    return l;
}

// What it looks like at `p` of the circle.
fn bubble(p: vec2f) -> vec4f {
    let l = look(u.look);
    let square = p * p;
    let out = min(square.x + square.y, 1.0);
    // Its rim, more of that the nearer: `x² + y²` is how near.
    var rgb = l.middle.rgb * (1.0 - out)
        + select(l.bottom, l.top, p.y < 0.0) * square.y
        + select(l.left, l.right, p.x > 0.0) * square.x;
    let swirl = sin(5.0 * p.x + 2.6 * sin(3.4 * p.y + 1.0)) * cos(4.2 * p.y - 2.1 * sin(3.1 * p.x));
    rgb *= 1.0 + l.veins * swirl;
    rgb += vec3f(0.12, -0.04, 0.1) * l.veins * cos(7.0 * p.x - 5.0 * p.y);
    let a = l.middle.a + (l.rim_a - l.middle.a) * pow(out, 0.5 * l.power);
    // The window that it shines from.
    let q = turned(p - vec2f(0.34, -0.52), 0.6) / vec2f(0.15, 0.09);
    let glint = exp(-dot(q, q)) * step(0.01, l.glint.g);
    return vec4f(mix(saturate(rgb) * a, l.glint * 0.85, 0.7 * glint), mix(a, 0.85, 0.7 * glint));
}

// What is around shows in it: as it lies there, or drawn together from all sides.
fn reflected(v: Shown, here: vec4f) -> vec4f {
    let out = min(length(v.p), 0.94);
    let away = v.at.xy - v.middle;
    let far = max(length(away), 1e-4);
    let steep = 1.0 / sqrt(1.0 - out * out);
    let bent = 0.78 * out * steep * away / far;
    let uv = (v.middle - u.corner_at) / u.layer + mix(away / u.layer, bent, u.converges);
    let wide = mix(1.0 / u.layer, vec2f(0.78 * steep * steep * steep * out / far), u.converges);
    // (Beyond an edge it is turned back.)
    let whole = uv - 2.0 * floor(0.5 * uv);
    let sky = picture(sky_tex, u.sky, 1.0 - abs(1.0 - whole), wide * u.sky);
    return vec4f((1.0 - 0.5 * u.reflects) * here.rgb + u.reflects * here.a * sky.rgb, here.a);
}

// A line of a pixel, as AE has it: where a pixel's corner is nearest to it.
fn line(v: Shown) -> vec4f {
    let p = v.p - turned(vec2f(0.5), -v.turn) / v.half_size;
    let out = length(p);
    let slope = max(length(p / v.half_size), 1e-6) / max(out, 1e-6);
    let edges = (1.0 - abs(p)) * v.half_size;
    let edge = select((1.0 - out) / slope, min(edges.x, edges.y), v.what == UNIVERSE);
    let color = select(vec4f(1.0, 0.0, 0.0, 1.0), vec4f(0.0, 0.0, 1.0, 1.0), v.what == RING || v.what > UNIVERSE);
    return color * f32(edge > -0.499 && edge < 0.501);
}

fn shown(v: Shown) -> vec4f {
    let out = length(v.p);
    // Pixels to the edge, there.
    let slope = max(length(v.p / v.half_size), 1e-6) / max(out, 1e-6);
    let inside = (1.0 - out) / slope;
    if v.what <= UNIVERSE || u.look == 0u { return line(v); }
    let small = min(1.0, 4.0 * v.half_size.x * v.half_size.y);
    var c: vec4f;
    var there = saturate(inside + 0.5);
    let p = turned(v.p, v.aside);
    if u.look == 1u {
        let edge = (1.0 - abs(p)) * v.half_size;
        there = saturate(edge.x + 0.5) * saturate(edge.y + 0.5);
        c = picture(own_tex, u.own, saturate(0.5 + 0.5 * p), 0.5 * u.own / v.half_size);
    } else {
        c = bubble(p);
    }
    if u.reflects > 0.0 { c = reflected(v, c); }
    return c * there * small;
}

@fragment
fn near(v: Shown) -> @location(0) vec4f {
    return shown(v);
}

struct Clear {
    // The sum of all, and how much still shows between them.
    @location(0) sum: vec4f,
    @location(1) covers: vec4f,
}
@fragment
fn clear(v: Shown) -> Clear {
    let c = shown(v);
    return Clear(c, vec4f(saturate(c.a)));
}

@vertex
fn everywhere(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@fragment
fn together(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let sum = textureLoad(own_tex, vec2i(at.xy), 0);
    let a = 1.0 - textureLoad(sky_tex, vec2i(at.xy), 0).r;
    return vec4f(sum.rgb * a / max(sum.a, 1e-6), a);
}
