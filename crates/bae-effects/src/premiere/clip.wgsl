// The small effects of Premiere's own: one place of the source for every pixel, and a rule for
// its colour. Places are pixels of the layer.

struct Clip {
    // x0, y0, width, height.
    dst: vec4<i32>,
    src: vec4<i32>,
    // Where the first pixel is in its texture (xy).
    origin: vec4<u32>,
    // Its alpha: 0 premultiplied, 1 straight, 2 opaque (x); how the result is written
    // (`Store`, y); the rule (z).
    modes: vec4<u32>,
    // x0, y0, width, height of the layer.
    layer: vec4<f32>,
    // Where a pixel of it comes from: times xy, and zw; from its corner.
    from_: vec4<f32>,
    // What the rule goes by.
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    d: vec4<f32>,
    e: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Clip;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var out: texture_storage_2d<WORKING_FORMAT, write>;

const PLACE: u32 = 0u;
const REPEAT: u32 = 1u;
const CROP: u32 = 2u;
const FEATHER: u32 = 3u;
const MATRIX: u32 = 4u;
const CDL: u32 = 5u;
const ALPHA: u32 = 6u;
const LUMA: u32 = 7u;
const LEVELS: u32 = 8u;
const EXTRACT: u32 = 9u;
const WIPE: u32 = 10u;

fn at(p: vec2<i32>) -> vec4<f32> {
    let q = p - u.src.xy;
    if any(q < vec2(0)) || any(q >= u.src.zw) { return vec4(0.0); }
    let c = textureLoad(tex, vec2<u32>(q) + u.origin.xy, 0);
    if u.modes.x == 2u { return vec4(c.rgb, 1.0); }
    if u.modes.x == 1u { return vec4(c.rgb * c.a, c.a); }
    return c;
}

// Between the middles of pixels; at the edges of the layer the last ones go on.
fn between(p: vec2<f32>) -> vec4<f32> {
    let low = u.layer.xy + 0.5;
    let q = clamp(p, low, max(low, u.layer.xy + u.layer.zw - 0.5)) - 0.5;
    let first = floor(q);
    let part = q - first;
    let i = vec2<i32>(first);
    let above = mix(at(i), at(i + vec2(1, 0)), part.x);
    if part.y == 0.0 { return above; }
    let below = mix(at(i + vec2(0, 1)), at(i + vec2(1, 1)), part.x);
    return mix(above, below, part.y);
}

fn straight(c: vec4<f32>) -> vec3<f32> { return c.rgb / max(c.a, 1e-6); }

// From a (w: of all three) on, times b, to a power (e), times d and c more: what goes in first of
// all three, what comes out of them last.
fn levels(rgb: vec3<f32>) -> vec3<f32> {
    let all = saturate((rgb - u.a.w) * u.b.w);
    let own = pow(saturate((all - u.a.xyz) * u.b.xyz), u.e.xyz * u.e.w) * u.d.xyz + u.c.xyz;
    return own * u.d.w + u.c.w;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let p = vec2<i32>(id.xy) + u.dst.xy;
    // From the corner of the layer.
    let q = vec2<f32>(p) - u.layer.xy + 0.5;
    var c: vec4<f32>;
    switch u.modes.z {
        case PLACE: {
            c = between(u.layer.xy + q * u.from_.xy + u.from_.zw);
        }
        case REPEAT: {
            let whole = q * u.from_.xy;
            c = between(u.layer.xy + whole - floor(whole / u.layer.zw) * u.layer.zw);
        }
        case CROP: {
            // How far into each of the edges (a: left, top, right, bottom), a pixel wide or as
            // wide as its feather (b.x), which begins where b.y says: on the right and below one
            // that goes outwards a pixel farther out (b.z), as Premiere has it.
            c = at(p);
            let i = floor(q);
            let far = vec4(i - u.a.xy + 1.0, u.a.zw - i + u.b.z) + u.b.y;
            let part = clamp(far / u.b.x, vec4(0.0), vec4(1.0));
            c *= part.x * part.y * part.z * part.w;
        }
        case FEATHER: {
            // (A pixel more on the right and below: Premiere's does not begin at the last one.)
            let far = u.layer.zw - q + u.b.z;
            let near = min(min(q.x, q.y), min(far.x, far.y));
            c = at(p) * saturate((near + u.b.y) / u.b.x);
        }
        case MATRIX: {
            c = at(p);
            // Only what is left of the split.
            if q.x < u.d.x {
                let v = vec4(straight(c), 1.0);
                c = vec4(vec3(dot(u.a, v), dot(u.b, v), dot(u.c, v)) * c.a, c.a);
            }
        }
        case CDL: {
            c = at(p);
            // (Black is a little more than nothing to a power.)
            let line = max(straight(c) * u.a.xyz + u.b.xyz, vec3(0.0));
            let v = select(pow(max(line, vec3(1.0 / 2048.0)), u.c.xyz), line, u.c.xyz == vec3(1.0));
            let y = dot(v, vec3(0.2126, 0.7152, 0.0722));
            c = vec4((y + (v - y) * u.a.w) * c.a, c.a);
        }
        case ALPHA: {
            c = at(p);
            let rgb = straight(c);
            var a = select(c.a, 1.0, u.a.y > 0.0);
            a = select(a, 1.0 - a, u.a.z > 0.0) * u.a.x;
            c = vec4(select(rgb, vec3(a), u.a.w > 0.0) * a, a);
        }
        case LEVELS: {
            c = at(p);
            c = vec4(levels(straight(c)) * c.a, c.a);
        }
        case EXTRACT: {
            c = at(p);
            // White between two brightnesses (a.xy), with a slope across each (a.z), or black.
            // (Between two of the 256 it is the upper one's.)
            let y = dot(straight(c), vec3(0.299, 0.587, 0.114)) + 0.5 / 255.0;
            let part = saturate((vec2(y - u.a.x, u.a.y - y)) / u.a.z + 0.5);
            let white = part.x * part.y;
            c = vec4(vec3(select(white, 1.0 - white, u.a.w > 0.0)) * c.a, c.a);
        }
        case WIPE: {
            // How far beyond a line (a: the way it goes, how far it is from the middle) a pixel
            // is; the line is as soft as a.w. One that is not soft (0) takes a sixteenth of the
            // pixel it begins with.
            let far = dot(q - u.layer.zw / 2.0, u.a.xy) - u.a.z;
            let part = saturate(far / max(u.a.w, 1.0) + 0.5);
            let hard = saturate(far + 0.5 - 1.0 / 16.0);
            c = at(p) * select(part * part * (3.0 - 2.0 * part), hard, u.a.w <= 0.0);
        }
        case LUMA, default: {
            c = at(p);
            let y = dot(straight(c), vec3(0.299, 0.587, 0.114));
            c *= select(saturate(u.a.x * y + u.a.y), 0.0, y < u.a.z);
        }
    }
    textureStore(out, id.xy, fx_stored(c, u.modes.y));
}
