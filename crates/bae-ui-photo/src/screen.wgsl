// The tiles of a photo document on the screen: what `Plan::tile` in bae-photo does, and with the
// same numbers. Each tile has a list of steps (`compose/steps.rs`); a pixel goes through all of
// them with a pile of pictures of its own.

struct World {
    // The values of a channel less one: 255, 65535; 0: as many as one likes.
    levels: f32,
    a: u32, b: u32, c: u32,
}
struct Step {
    kind: u32,
    mode: u32,
    fill: f32,
    opacity: f32,
    slot: u32,
    inks: u32,
    ink_count: u32,
    masked: u32,
    corner: vec2<i32>,
    end: vec2<i32>,
    color: vec4<f32>,
}
struct Job {
    first: u32,
    count: u32,
    // Its corner in `shown`, and at this level.
    to: vec2<u32>,
    at: vec2<i32>,
    pad: vec2<u32>,
}
struct Stroke {
    color: vec4<f32>,
    opacity: f32,
    mode: u32,
    // 1: it takes away; 2: what is transparent stays so.
    how: u32,
    pad: u32,
}

@group(0) @binding(0) var<uniform> world: World;
@group(0) @binding(1) var<storage, read> steps: array<Step>;
@group(0) @binding(2) var<storage, read> jobs: array<Job>;
// Of each: the tile of ink, the stroke, and the tile that says where it may be.
@group(0) @binding(3) var<storage, read> inks: array<vec4<u32>>;
@group(0) @binding(4) var<storage, read> strokes: array<Stroke>;
@group(0) @binding(5) var<storage, read> ink: array<u32>;
@group(0) @binding(6) var pool_0: texture_2d_array<f32>;
@group(0) @binding(7) var pool_1: texture_2d_array<f32>;
@group(0) @binding(8) var pool_2: texture_2d_array<f32>;
@group(0) @binding(9) var pool_3: texture_2d_array<f32>;
@group(0) @binding(10) var shown: texture_storage_2d<rgba8unorm, write>;

const SIDE: i32 = 256;
const PILE: u32 = 8u;
const NOTHING: u32 = 0xffffffffu;

const PUSH: u32 = 0u;
const AGAIN: u32 = 1u;
const PIXELS: u32 = 2u;
const WHOLE: u32 = 3u;
const EDGE: u32 = 4u;
const CROP: u32 = 5u;
const POP: u32 = 6u;
const MIX: u32 = 7u;
const MASK: u32 = 8u;
const MASK_PART: u32 = 9u;
const MASK_ENDS: u32 = 10u;

// ---- blending: blend.rs, the modes in its order

fn luma(c: vec3<f32>) -> f32 {
    return c.r * 0.30 + c.g * 0.59 + c.b * 0.11;
}

fn least(c: vec3<f32>) -> f32 {
    return min(min(c.r, c.g), c.b);
}

fn most(c: vec3<f32>) -> f32 {
    return max(max(c.r, c.g), c.b);
}

fn with_saturation(c: vec3<f32>, to: f32) -> vec3<f32> {
    let lo = least(c);
    let range = most(c) - lo;
    if range > 0.0 {
        return (c - lo) * (to / range);
    }
    return vec3<f32>(0.0);
}

fn with_luma(c: vec3<f32>, light: f32) -> vec3<f32> {
    var v = c + (light - luma(c));
    if world.levels == 0.0 {
        return v;
    }
    let lo = least(v);
    let hi = most(v);
    if lo < 0.0 && light > lo {
        v = light + (v - light) * (light / (light - lo));
    }
    if hi > 1.0 && hi > light {
        v = light + (v - light) * ((1.0 - light) / (hi - light));
    }
    return v;
}

fn over_zero(v: f32) -> f32 {
    return max(v, 1e-12);
}

// As in blend.rs.
const HAIR: f32 = 4e-6;
const HALF: f32 = 0.502;

fn burn(b: f32, s: f32) -> f32 {
    if b >= 1.0 - HAIR { return 1.0; }
    if s <= HAIR { return 0.0; }
    return 1.0 - min((1.0 - b) / over_zero(s), 1.0);
}

fn dodge(b: f32, s: f32) -> f32 {
    return 1.0 - burn(1.0 - b, 1.0 - s);
}

fn hard(b: f32, s: f32) -> f32 {
    if s <= 0.5 { return 2.0 * b * s; }
    return 1.0 - 2.0 * (1.0 - b) * (1.0 - s);
}

fn soft(b: f32, s: f32) -> f32 {
    if s <= 0.5 { return b - (1.0 - 2.0 * s) * b * (1.0 - b); }
    var d = sqrt(max(b, 0.0));
    if b <= 0.25 { d = ((16.0 * b - 12.0) * b + 4.0) * b; }
    return b + (2.0 * s - 1.0) * (d - b);
}

fn vivid(b: f32, s: f32) -> f32 {
    if s <= HAIR { return 0.0; }
    if s >= 1.0 - HAIR { return 1.0; }
    if s <= 0.5 { return burn(b, 2.0 * s); }
    return dodge(b, 2.0 * s - 1.0);
}

fn pin(b: f32, s: f32) -> f32 {
    if s <= 0.5 { return min(b, 2.0 * s); }
    return max(b, 2.0 * s - 1.0);
}

fn counted() -> f32 {
    return select(world.levels, 32768.0, world.levels > 255.0);
}

fn tone(c: vec3<f32>) -> f32 {
    let by = counted();
    if by > 0.0 { return floor(luma(c) * by + HALF); }
    return luma(c);
}

fn hard_mix(b: f32, s: f32) -> f32 {
    let by = counted();
    var p = b;
    var q = s;
    if by > 0.0 {
        p = floor(b * by + HALF) / by;
        q = floor(s * by + HALF) / by;
    }
    let more = p + q - 1.0;
    return select(0.0, 1.0, more > 1e-6 || (more > -1e-6 && q < 0.5));
}

fn divide(b: f32, s: f32) -> f32 {
    if s > HAIR { return b / over_zero(s); }
    return select(0.0, 1.0, b > HAIR);
}

fn fit(c: vec3<f32>) -> vec3<f32> {
    if world.levels > 0.0 { return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)); }
    return c;
}

fn blend(mode: u32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    var c = s;
    switch mode {
        case 3u: { c = min(b, s); }
        case 4u: { c = b * s; }
        case 5u: { c = vec3<f32>(burn(b.r, s.r), burn(b.g, s.g), burn(b.b, s.b)); }
        case 6u: { c = b + s - 1.0; }
        case 7u: { return select(b, s, tone(s) < tone(b)); }
        case 8u: { c = max(b, s); }
        case 9u: { c = b + s - b * s; }
        case 10u: { c = vec3<f32>(dodge(b.r, s.r), dodge(b.g, s.g), dodge(b.b, s.b)); }
        case 11u: { c = b + s; }
        case 12u: { return select(b, s, tone(s) > tone(b)); }
        case 13u: { c = vec3<f32>(hard(s.r, b.r), hard(s.g, b.g), hard(s.b, b.b)); }
        case 14u: { c = vec3<f32>(soft(b.r, s.r), soft(b.g, s.g), soft(b.b, s.b)); }
        case 15u: { c = vec3<f32>(hard(b.r, s.r), hard(b.g, s.g), hard(b.b, s.b)); }
        case 16u: { c = vec3<f32>(vivid(b.r, s.r), vivid(b.g, s.g), vivid(b.b, s.b)); }
        case 17u: { c = b + 2.0 * s - 1.0; }
        case 18u: { c = vec3<f32>(pin(b.r, s.r), pin(b.g, s.g), pin(b.b, s.b)); }
        case 19u: { c = vec3<f32>(hard_mix(b.r, s.r), hard_mix(b.g, s.g), hard_mix(b.b, s.b)); }
        case 20u: { c = abs(b - s); }
        case 21u: { c = b + s - 2.0 * b * s; }
        case 22u: { c = b - s; }
        case 23u: { c = vec3<f32>(divide(b.r, s.r), divide(b.g, s.g), divide(b.b, s.b)); }
        case 24u: { c = with_luma(with_saturation(s, most(b) - least(b)), luma(b)); }
        case 25u: { c = with_luma(with_saturation(b, most(s) - least(s)), luma(b)); }
        case 26u: { c = with_luma(s, luma(b)); }
        case 27u: { c = with_luma(b, luma(s)); }
        default: { return s; }
    }
    return fit(c);
}

fn darker(b: f32, by: f32) -> f32 {
    if b >= 1.0 - HAIR { return 1.0; }
    return 1.0 - (1.0 - b) / max(by, 1e-6);
}

fn lighter(b: f32, by: f32) -> f32 {
    if b <= HAIR { return 0.0; }
    return b / max(by, 1e-6);
}

// The eight special modes with less than all of the fill, `a`.
fn filled(mode: u32, b: f32, s: f32, a: f32) -> f32 {
    switch mode {
        case 5u: { return darker(b, 1.0 - a + a * s); }
        case 6u: { return b + a * s - a; }
        case 10u: { return lighter(b, 1.0 - a * s); }
        case 11u: { return b + a * s; }
        case 16u: {
            if s <= 0.5 { return darker(b, 1.0 - a + 2.0 * a * s); }
            return lighter(b, 1.0 - a * (2.0 * s - 1.0));
        }
        case 17u: { return b + a * (2.0 * s - 1.0); }
        case 19u: { return clamp((b + a * s - a) / max(1.0 - a, 1e-6), 0.0, 1.0); }
        default: { return abs(b - a * s); }
    }
}

fn straight(p: vec4<f32>) -> vec3<f32> {
    if p.a > 0.0 { return p.rgb / over_zero(p.a); }
    return vec3<f32>(0.0);
}

// `own` on `there`, `part` of it; both times how much there is of them.
fn on(there: vec4<f32>, own: vec4<f32>, mode: u32, fill: f32, part: f32) -> vec4<f32> {
    if mode <= 1u {
        return own * part + there * (1.0 - own.a * part);
    }
    if own.a <= 0.0 {
        return there;
    }
    let a = own.a * part;
    let b = straight(there);
    let s = straight(own);
    var mixed: vec3<f32>;
    if fill < 1.0 {
        mixed = fit(vec3<f32>(
            filled(mode, b.r, s.r, fill), filled(mode, b.g, s.g, fill), filled(mode, b.b, s.b, fill)
        ));
    } else {
        mixed = blend(mode, b, s);
    }
    // Where nothing is below there is only its own color.
    let alone = a * fill * (1.0 - there.a);
    return vec4<f32>(alone * s + a * there.a * mixed + (1.0 - a) * there.rgb, there.a + alone);
}

// ---- pixels

fn stored(slot: u32, p: vec2<i32>) -> vec4<f32> {
    let layer = slot & 1023u;
    switch slot >> 10u {
        case 0u: { return textureLoad(pool_0, p, layer, 0); }
        case 1u: { return textureLoad(pool_1, p, layer, 0); }
        case 2u: { return textureLoad(pool_2, p, layer, 0); }
        default: { return textureLoad(pool_3, p, layer, 0); }
    }
}

// How much ink is there: two pixels are one word.
fn covered_at(which: vec4<u32>, p: vec2<i32>) -> f32 {
    let both = unpack2x16unorm(ink[which.x * 32768u + u32(p.y * 128 + (p.x >> 1u))]);
    let covered = select(both.x, both.y, (p.x & 1) != 0);
    if which.z == NOTHING {
        return covered;
    }
    return covered * stored(which.z, p).r;
}

// Straight, with the strokes that are painted on it just now: paint.rs.
fn painted(step: Step, p: vec2<i32>) -> vec4<f32> {
    var c = vec4<f32>(0.0);
    if step.slot != NOTHING {
        c = stored(step.slot, p);
    }
    for (var i = 0u; i < step.ink_count; i++) {
        let which = inks[step.inks + i];
        let covered = covered_at(which, p);
        if covered <= 0.0 { continue; }
        let stroke = strokes[which.y];
        let a = covered * stroke.opacity;
        let keeps = (stroke.how & 2u) != 0u;
        if (stroke.how & 1u) != 0u {
            c.a *= 1.0 - a;
            continue;
        }
        if keeps && c.a <= 0.0 { continue; }
        let all = select(a + c.a * (1.0 - a), c.a, keeps);
        if all <= 0.0 { continue; }
        let part = select(a / over_zero(all), a, keeps);
        var inked = stroke.color.rgb;
        if stroke.mode > 1u && c.a > 0.0 {
            inked += (blend(stroke.mode, c.rgb, inked) - inked) * select(c.a, 1.0, keeps);
        }
        c = vec4<f32>(c.rgb + (inked - c.rgb) * part, all);
    }
    return c;
}

fn noise(at: vec2<i32>) -> f32 {
    var h = (bitcast<u32>(at.x) * 0x9e3779b9u) ^ (bitcast<u32>(at.y) * 0x85ebca6bu);
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    return f32((h ^ (h >> 16u)) >> 8u) / 16777216.0;
}

fn looks(step: Step, there: vec4<f32>, own: vec4<f32>, mask: f32, at: vec2<i32>) -> vec4<f32> {
    let part = step.opacity * select(1.0, mask, step.masked != 0u);
    if step.mode == 2u {
        if own.a > 0.0 && own.a * part > noise(at) {
            return own / over_zero(own.a);
        }
        return there;
    }
    return on(there, own, step.mode, step.fill, part);
}

@compute @workgroup_size(8, 8)
fn put_together(@builtin(global_invocation_id) id: vec3<u32>) {
    let job = jobs[id.z];
    let at = vec2<i32>(id.xy);
    // The one on top is `top`; those below it are in the pile.
    var pile: array<vec4<f32>, 8>;
    var edges: array<f32, 8>;
    var top = vec4<f32>(0.0);
    var high = 0u;
    var mask = 1.0;
    var outside = 1.0;
    for (var n = 0u; n < job.count; n++) {
        let step = steps[job.first + n];
        switch step.kind {
            case PUSH: {
                pile[high] = top;
                high = min(high + 1u, PILE - 1u);
                top = step.color;
            }
            case AGAIN: {
                pile[high] = top;
                high = min(high + 1u, PILE - 1u);
            }
            case PIXELS: {
                let p = at - step.corner;
                if all(p >= vec2<i32>(0)) && all(p < vec2<i32>(SIDE)) {
                    let c = painted(step, p);
                    top = looks(step, top, vec4<f32>(c.rgb * c.a, c.a), mask, job.at + at);
                }
            }
            case WHOLE: {
                edges[high] = top.a;
                if top.a > 0.0 {
                    top = vec4<f32>(top.rgb / over_zero(top.a), 1.0);
                }
            }
            case EDGE: {
                if top.a > 0.0 {
                    top = top / over_zero(top.a) * edges[high];
                } else {
                    top = vec4<f32>(0.0);
                }
            }
            case CROP: {
                if any(at < step.corner) || any(at >= step.end) {
                    top = vec4<f32>(0.0);
                }
            }
            case POP: {
                high = max(high, 1u) - 1u;
                top = looks(step, pile[high], top, mask, job.at + at);
            }
            case MIX: {
                high = max(high, 1u) - 1u;
                let part = step.opacity * select(1.0, mask, step.masked != 0u);
                top = mix(pile[high], top, part);
            }
            case MASK: {
                outside = step.opacity;
                mask = outside;
            }
            case MASK_PART: {
                let p = at - step.corner;
                if all(p >= vec2<i32>(0)) && all(p < vec2<i32>(SIDE)) {
                    var bare = step;
                    bare.ink_count = 0u;
                    let c = painted(bare, p);
                    mask = mix(outside, c.r, c.a);
                    mask = gray_ink(step, p, mask);
                }
            }
            case MASK_ENDS: {
                mask = 1.0 - step.opacity * (1.0 - mask);
            }
            default: {}
        }
    }
    textureStore(shown, vec2<i32>(job.to) + at, clamp(top, vec4<f32>(0.0), vec4<f32>(1.0)));
}

// Strokes on a mask: there is always all of it.
fn gray_ink(step: Step, p: vec2<i32>, was: f32) -> f32 {
    var v = was;
    for (var i = 0u; i < step.ink_count; i++) {
        let which = inks[step.inks + i];
        let a = covered_at(which, p) * strokes[which.y].opacity;
        let stroke = strokes[which.y];
        var inked = stroke.color.r;
        if stroke.mode > 1u {
            inked = blend(stroke.mode, vec3<f32>(v), vec3<f32>(inked)).r;
        }
        v += (inked - v) * a;
    }
    return v;
}
