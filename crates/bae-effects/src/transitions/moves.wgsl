// Where which of two pictures is, and by how far each has moved. Both are as large as the frame
// and transparent where they are not; places are pixels of the frame.

struct Moves {
    // x0, y0, width, height.
    dst: vec4<i32>,
    goes: vec4<i32>,
    comes: vec4<i32>,
    // Where the first pixel of each is in its texture.
    origins: vec4<u32>,
    // Their alpha: 0 premultiplied, 1 straight, 2 opaque (xy); how the result is written
    // (`Store`, z); the shape of what comes (w).
    modes: vec4<u32>,
    frame: vec4<f32>,
    // The shape: a box, two rays, how many bands or cells and how many of them.
    shape: vec4<f32>,
    // Where its middle is (xy); the numbers of the round ones (zw).
    middle: vec4<f32>,
    // How far the one that goes has moved (xy), away from the middle where zw say so.
    gone: vec4<f32>,
    // How far the one that comes has yet to (xy); of bands, every second one the other way.
    coming: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Moves;
@group(0) @binding(1) var tex_goes: texture_2d<f32>;
@group(0) @binding(2) var tex_comes: texture_2d<f32>;
@group(0) @binding(3) var out: texture_storage_2d<WORKING_FORMAT, write>;

const BOX: u32 = 0u;
const CROSS: u32 = 1u;
const DIAMOND: u32 = 2u;
const DISC: u32 = 3u;
const LINE: u32 = 4u;
const SECTOR: u32 = 5u;
const WEDGE: u32 = 6u;
const BANDS: u32 = 7u;
const BLINDS: u32 = 8u;
const AROUND: u32 = 9u;
const CELLS: u32 = 10u;
const STAGGERED: u32 = 11u;
const POINTS: u32 = 12u;
const SHAPES: u32 = 13u;
const STAR: u32 = 14u;
const PINWHEEL: u32 = 15u;
const RAGGED: u32 = 16u;
const INVERTED: u32 = 17u;
const TRAILS: u32 = 18u;
const TURN: f32 = 6.283185307;

fn premultiplied(c: vec4<f32>, mode: u32) -> vec4<f32> {
    if mode == 2u { return vec4(c.rgb, 1.0); }
    if mode == 1u { return vec4(c.rgb * c.a, c.a); }
    return c;
}

fn goes_at(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.goes.xy;
    if any(q < vec2(0)) || any(q >= u.goes.zw) { return vec4(0.0); }
    return premultiplied(textureLoad(tex_goes, vec2<u32>(q) + u.origins.xy, 0), u.modes.x);
}

fn comes_at(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.comes.xy;
    if any(q < vec2(0)) || any(q >= u.comes.zw) { return vec4(0.0); }
    return premultiplied(textureLoad(tex_comes, vec2<u32>(q) + u.origins.zw, 0), u.modes.y);
}

// The one that goes `by` further on; between pixels where that is no whole number.
fn goes(p: vec2<i32>, by: vec2<f32>) -> vec4<f32> {
    let at = vec2<f32>(p) - by;
    let first = floor(at);
    let part = at - first;
    let i = vec2<i32>(first);
    if all(part == vec2(0.0)) { return goes_at(i); }
    let above = mix(goes_at(i), goes_at(i + vec2(1, 0)), part.x);
    let below = mix(goes_at(i + vec2(0, 1)), goes_at(i + vec2(1, 1)), part.x);
    return mix(above, below, part.y);
}

fn turned(a: vec2<f32>, b: vec2<f32>) -> f32 { return a.x * b.y - a.y * b.x; }

// Which of `count` equal parts of `whole` pixel `at` is in: each begins on a whole pixel, the one
// before or at where it would.
fn part_of(at: f32, whole: f32, count: f32) -> f32 {
    return ceil((at + 1.0) * count / whole) - 1.0;
}

// A number from 0 to 1 for each of them, always the same.
fn chance(a: vec2<u32>, seed: u32) -> f32 {
    var h = (a.x * 0x9E3779B1u) ^ (a.y * 0x85EBCA77u) ^ seed;
    h = (h ^ (h >> 15u)) * 0x2C1B3C6Du;
    h = (h ^ (h >> 12u)) * 0x297A2D39u;
    return f32((h ^ (h >> 15u)) >> 8u) / 16777216.0;
}

// Whose turn it is among the cells of a frame `n` wide and high (u.shape.w: 0 the fields of a
// chessboard, first one colour, then the other; 1 around and inwards; 2 there and back).
fn turn_of(i: vec2<f32>, n: vec2<f32>) -> f32 {
    if u.shape.w == 0.0 {
        let other = (i.x + i.y) % 2.0;
        return other * n.x * n.y / 2.0 + floor((i.y * n.x + i.x) / 2.0);
    }
    if u.shape.w == 2.0 { return i.y * n.x + select(i.x, n.x - 1.0 - i.x, i.y % 2.0 == 1.0); }
    let far = n - 1.0 - i;
    let ring = min(min(i.x, i.y), min(far.x, far.y));
    let start = ring * (2.0 * (n.x + n.y) - 4.0) - 4.0 * ring * (ring - 1.0);
    let w = n - 2.0 * ring;
    if i.y == ring { return start + i.x - ring; }
    if far.x == ring { return start + w.x - 1.0 + i.y - ring; }
    if far.y == ring { return start + w.x + w.y - 2.0 + far.x - ring; }
    return start + 2.0 * w.x + w.y - 3.0 + far.y - ring;
}

// How much of the one that comes there is at `d` from the middle, of a star with five points:
// u.shape.x of them is how far its corners are inside, u.shape.y how far outside.
fn in_star(d: vec2<f32>) -> bool {
    let fifth = TURN / 5.0;
    let turn = atan2(d.x, -d.y) / fifth;
    let a = (turn - round(turn)) * fifth;
    let at = length(d) * vec2(cos(a), abs(sin(a)));
    let inner = u.shape.x * vec2(cos(fifth / 2.0), sin(fifth / 2.0));
    return turned(inner - vec2(u.shape.y, 0.0), at - vec2(u.shape.y, 0.0)) >= 0.0;
}

// The one that goes, smaller and smaller inside itself: u.shape.x of them were as many as there
// are frames, from u.shape.y to u.shape.z are there.
fn trailing(p: vec2<i32>, q: vec2<f32>) -> vec4<f32> {
    let size = u.frame.zw;
    let at = (q + 0.5) / size;
    let near = min(min(at.x, at.y), min(1.0 - at.x, 1.0 - at.y));
    var j = min(floor(near * u.shape.x) + 1.0, u.shape.z);
    for (; j >= u.shape.y; j -= 1.0) {
        let low = floor(size * j / u.shape.x);
        let high = floor(size * (1.0 - j / u.shape.x));
        if all(q >= low) && all(q < high) {
            let from_ = clamp((q + 0.5 - low) / (high - low) * size, vec2(0.5), size - 0.5);
            return goes(p, q + 0.5 - from_);
        }
    }
    return comes_at(p);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let p = vec2<i32>(id.xy) + u.dst.xy;
    // From the corner of the frame; its middle from the pixel's.
    let q = vec2<f32>(p) - u.frame.xy;
    let d = q + 0.5 - u.middle.xy;
    var m = 0.0;
    var coming = u.coming.xy;
    switch u.modes.w {
        case BOX, CROSS: {
            let over = clamp(min(q + 1.0, u.shape.zw) - max(q, u.shape.xy), vec2(0.0), vec2(1.0));
            m = select(over.x * over.y, 1.0 - (1.0 - over.x) * (1.0 - over.y), u.modes.w == CROSS);
        }
        case DIAMOND: {
            m = f32(dot(abs(d), u.middle.zw) < 1.0);
        }
        case DISC: {
            m = f32(dot(d, d) < u.middle.z * u.middle.z);
        }
        case LINE: {
            m = saturate(dot(d, u.shape.xy) + u.middle.z + 0.5);
        }
        case SECTOR, WEDGE: {
            let after = turned(u.shape.xy, d);
            let before = turned(d, u.shape.zw);
            let inside = select(min(after, before), max(after, before), u.middle.z > 0.0);
            m = select(saturate(inside + 0.5), f32(inside > 0.0), u.modes.w == WEDGE);
        }
        case AROUND: {
            let over = clamp(min(q + 1.0, u.shape.zw) - max(q, u.shape.xy), vec2(0.0), vec2(1.0));
            m = 1.0 - over.x * over.y;
        }
        case CELLS, INVERTED: {
            let i = vec2(
                part_of(q.x, u.frame.z, u.shape.x),
                part_of(q.y, u.frame.w, u.shape.y),
            );
            if u.modes.w == CELLS && u.shape.w < 3.0 {
                m = f32(turn_of(i, u.shape.xy) < u.shape.z);
            } else {
                m = f32(chance(vec2<u32>(i), 0u) < u.shape.z);
            }
        }
        case STAGGERED: {
            let each = u.frame.z / u.shape.x;
            let x = q.x + (part_of(q.y, u.frame.w, u.shape.y) % 2.0) * each / 2.0;
            m = f32(x - floor(x / each) * each < u.shape.z);
        }
        case POINTS: {
            let far = abs(d) / u.frame.zw;
            let near = min(q + 0.5, u.frame.zw - q - 0.5) / u.frame.zw;
            m = f32(min(far.x + near.y, far.y + near.x) < u.shape.x);
        }
        case SHAPES: {
            let each = u.frame.z / u.shape.y;
            let x = q.x + 0.5 - (floor((q.x + 0.5) / each) + 0.5) * each;
            // (Every edge is a little farther out than it would be.)
            m = f32((abs(x) - 0.72) / each + abs(d.y) / u.frame.w <= u.shape.x);
        }
        case STAR: {
            m = f32(in_star(d));
        }
        case PINWHEEL: {
            m = f32(fract(atan2(d.x, -d.y) / TURN * u.shape.y) < u.shape.x);
        }
        case RAGGED: {
            let column = part_of(q.x, u.frame.z, u.shape.x);
            let less = floor(4.0 * chance(vec2(u32(column), 0u), bitcast<u32>(u.shape.w)));
            m = f32(part_of(q.y, u.frame.w, u.shape.y) < u.shape.z - less);
        }
        case TRAILS: {
            textureStore(out, id.xy, fx_stored(trailing(p, q), u.modes.z));
            return;
        }
        case BANDS, BLINDS, default: {
            // Bands beside each other that grow along themselves; blinds after each other.
            let sideways = u.shape.x > 0.0;
            let on = select(q.y, q.x, sideways);
            let across = select(q.x, q.y, sideways);
            // How long and how wide the frame is, seen that way.
            let whole = select(u.frame.wz, u.frame.zw, sideways);
            if u.modes.w == BLINDS {
                let i = part_of(on, whole.x, u.shape.y);
                m = f32(on - floor(whole.x * i / u.shape.y) < u.shape.z);
            } else if part_of(across, whole.y, u.shape.y) % 2.0 == 1.0 {
                m = f32(on < u.shape.z);
            } else {
                m = f32(on >= whole.x - u.shape.z);
                coming = -coming;
            }
        }
    }
    var c = vec4(0.0);
    if u.modes.w == INVERTED {
        // (u.shape.w: whether all of them are and the other picture comes.)
        c = goes_at(p);
        if (m > 0.0) != (u.shape.w > 0.0) {
            c = vec4(c.a - c.rgb, c.a);
        } else if m > 0.0 {
            c = comes_at(p);
        }
        textureStore(out, id.xy, fx_stored(c, u.modes.z));
        return;
    }
    if m < 1.0 {
        // Halves that part go each its own way.
        let way = select(vec2(1.0), sign(d), u.gone.zw > vec2(0.0));
        c = goes(p, u.gone.xy * way) * (1.0 - m);
    }
    if m > 0.0 { c += comes_at(p + vec2<i32>(coming)) * m; }
    textureStore(out, id.xy, fx_stored(c, u.modes.z));
}
