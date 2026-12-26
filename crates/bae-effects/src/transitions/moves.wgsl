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
    // The shape: a box, two rays, how many bands.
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
    if m < 1.0 {
        // Halves that part go each its own way.
        let way = select(vec2(1.0), sign(d), u.gone.zw > vec2(0.0));
        c = goes(p, u.gone.xy * way) * (1.0 - m);
    }
    if m > 0.0 { c += comes_at(p + vec2<i32>(coming)) * m; }
    textureStore(out, id.xy, fx_stored(c, u.modes.z));
}
