// Follows image features from frame to frame.
//
// A feature is found by a wide search in a small copy of the picture, aligned
// to the previous frame from coarse to fine, and then to the patch it started
// with (its anchor), which may have turned, grown or sheared since. The anchor
// keeps a long track from drifting. Cells of the picture no feature lies in
// get a new one at their strongest corner.
//
// Positions are in pixels of the largest copy; its first texel covers 0..1.
struct Params {
    size: vec2f,
    grid: vec2u,
    slots: u32,
    // The copy the wide search runs in. Copy 0 is matched last.
    top: u32,
    // How far it reaches, in texels.
    reach: u32,
    // Pixels of the picture per pixel here.
    scale: f32,
    // The picture's middle, in its pixels.
    middle: vec2f,
}
struct Track {
    at: vec2f,
    moved: vec2f,
    // From offsets in the anchor to offsets in this frame (columns).
    warp: vec4f,
    id: u32,
    // NEW: its anchor is taken from this frame.
    state: u32,
    // Size in pixels of the texels it was matched at; its precision follows.
    texel: f32,
    // Frames since the anchor was last recognized.
    missed: u32,
}
const FREE = 0u;
const ALIVE = 1u;
const NEW = 2u;

@group(0) @binding(0) var before: texture_2d<f32>;
@group(0) @binding(1) var now: texture_2d<f32>;
@group(0) @binding(2) var linear: sampler;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var<storage, read_write> tracks: array<Track>;
@group(0) @binding(5) var<storage, read_write> anchors: array<f32>;
// Features per cell, then the next id.
@group(0) @binding(6) var<storage, read_write> cells: array<atomic<u32>>;
@group(0) @binding(7) var<storage, read_write> corners: array<vec4f>;
@group(0) @binding(8) var<storage, read_write> found: array<vec4u>;

fn texel(level: u32) -> vec2f {
    return p.size / vec2f(textureDimensions(now, level));
}
fn old_at(at: vec2f, level: u32) -> f32 {
    return textureSampleLevel(before, linear, at / p.size, f32(level)).x;
}
fn new_at(at: vec2f, level: u32) -> f32 {
    return textureSampleLevel(now, linear, at / p.size, f32(level)).x;
}
fn inside(at: vec2f, margin: f32) -> bool {
    return all(at >= vec2f(margin)) && all(at <= p.size - margin);
}
fn cell_of(at: vec2f) -> u32 {
    let c = min(vec2u(at / p.size * vec2f(p.grid)), p.grid - 1u);
    return c.y * p.grid.x + c.x;
}

// ---------------------------------------------------------------- wide search

const LANES = 64u;
// 9 x 9 texels, moved by up to 20 each way; the latter two to a word, for room
// for more groups at once.
var<workgroup> wide_old: array<f32, 81>;
var<workgroup> wide_new: array<u32, 1225>;
var<workgroup> peaks: array<vec3f, 64>;

// Leaves the lanes' best in `peaks[0]`.
fn strongest(lane: u32, best: vec3f) {
    peaks[lane] = best;
    workgroupBarrier();
    for (var half = LANES / 2u; half > 0u; half /= 2u) {
        if lane < half && peaks[lane + half].z > peaks[lane].z {
            peaks[lane] = peaks[lane + half];
        }
        workgroupBarrier();
    }
}
fn read_new(n: u32) -> f32 {
    return unpack2x16float(wide_new[n / 2u])[n % 2u];
}
fn wide_score(shift: vec2u, side: u32) -> f32 {
    var sum = vec2f(0.);
    var squares = vec2f(0.);
    var product = 0.;
    for (var y = 0u; y < 9u; y++) {
        for (var x = 0u; x < 9u; x++) {
            let v = vec2f(wide_old[y * 9u + x], read_new((shift.y + y) * side + shift.x + x));
            sum += v;
            squares += v * v;
            product += v.x * v.y;
        }
    }
    let spread = max(vec2f(0.), squares - sum * sum / 81.);
    return (product - sum.x * sum.y / 81.) * inverseSqrt(max(1e-9, spread.x * spread.y));
}

// Pixel `n` of the window of `side` by `side` around `at` in this frame.
fn wide_at(at: vec2f, n: u32, side: u32) -> f32 {
    let o = vec2f(f32(n % side), f32(n / side)) - f32(p.reach + 4u);
    return new_at(at + o * texel(p.top), p.top);
}

@compute @workgroup_size(64)
fn search(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let t = tracks[group.x];
    let on = t.state != FREE;
    let step = texel(p.top);
    let shifts = 2u * p.reach + 1u;
    let side = shifts + 8u;
    if on {
        for (var n = lane; n < 81u; n += LANES) {
            let o = vec2f(f32(n % 9u), f32(n / 9u)) - 4.;
            wide_old[n] = old_at(t.at + o * step, p.top);
        }
        for (var n = lane; 2u * n < side * side; n += LANES) {
            // (Windows' compiler gives up on a vector written by index in here.)
            let pair = vec2f(wide_at(t.at, 2u * n, side), wide_at(t.at, 2u * n + 1u, side));
            wide_new[n] = pack2x16float(pair);
        }
    }
    workgroupBarrier();
    var best = vec3f(0., 0., -2.);
    // Every other shift, then the ones around the best.
    let coarse = p.reach + 1u;
    if on {
        for (var n = lane; n < coarse * coarse; n += LANES) {
            let s = 2u * vec2u(n % coarse, n / coarse);
            let o = vec2f(s) - f32(p.reach);
            if !inside(t.at + o * step, 0.) {
                continue;
            }
            // Between equals, the one that keeps moving the same way.
            let odd = length(o - t.moved / step) / f32(p.reach);
            let score = wide_score(s, side) - 0.05 * min(1., odd);
            if score > best.z {
                best = vec3f(vec2f(s), score);
            }
        }
    }
    strongest(lane, best);
    let around = vec2i(peaks[0].xy) + vec2i(i32(lane % 3u), i32(lane / 3u)) - 1;
    best = vec3f(0., 0., -2.);
    if on && lane < 9u && all(around >= vec2i(0)) && all(around < vec2i(i32(shifts))) {
        best = vec3f(vec2f(around) - f32(p.reach), wide_score(vec2u(around), side));
    }
    workgroupBarrier();
    strongest(lane, best);
    if lane == 0u && on {
        // Passed on in the list this frame ends with.
        found[group.x] = vec4u(bitcast<vec2u>(peaks[0].xy * step), pack2x16unorm(t.at / p.size), 1u);
    }
}

// ------------------------------------------------------------------ alignment
//
// The lanes of a team share one feature's window: each adds up its part, the
// first moves the feature on from the sums. A group has room for few sums, so
// teams are small and several share a group. All pass the same barriers however
// early a feature settles; only the work between them stops.

struct Aim {
    // The move from the previous frame, or the place in this one.
    at: vec2f,
    warp: vec4f,
    score: f32,
    // The lanes have something to add up.
    on: u32,
}
const TEAM = 8u;
const TEAMS = 4u;
const SUMS = 14u;
var<workgroup> aims: array<Aim, TEAMS>;
var<workgroup> parts: array<array<array<f32, 3>, SUMS>, TEAM * TEAMS>;
var<workgroup> totals: array<array<array<f32, 3>, SUMS>, TEAMS>;
var<private> team: u32;

fn put(lane: u32, i: u32, v: vec3f) {
    parts[team * TEAM + lane][i] = array(v.x, v.y, v.z);
}
fn part_of(lane: u32, i: u32) -> vec3f {
    let v = parts[team * TEAM + lane][i];
    return vec3f(v[0], v[1], v[2]);
}
fn total(i: u32) -> vec3f {
    let v = totals[team][i];
    return vec3f(v[0], v[1], v[2]);
}
fn gather(lane: u32, count: u32) {
    workgroupBarrier();
    for (var k = lane; k < count; k += TEAM) {
        var sum = vec3f(0.);
        for (var i = 0u; i < TEAM; i++) {
            sum += part_of(i, k);
        }
        totals[team][k] = array(sum.x, sum.y, sum.z);
    }
    workgroupBarrier();
}
fn weight(o: vec2f, radius: f32) -> f32 {
    let r = o / (radius + 1.);
    return max(0., 1. - r.x * r.x) * max(0., 1. - r.y * r.y);
}
fn offset(n: u32, radius: u32) -> vec2f {
    let side = 2u * radius + 1u;
    return vec2f(f32(n % side), f32(n / side)) - f32(radius);
}

// Moves the patch of the previous frame at `at` over this frame, starting from
// the move `aims[team].at`. Brightness and contrast may differ between the two.
fn align(lane: u32, at: vec2f, level: u32, radius: u32) {
    let step = texel(level);
    let side = 2u * radius + 1u;
    let start = aims[team].at;
    // The patch: brightness and its slope.
    var piece: array<vec3f, 22>;
    if aims[team].on != 0u {
        for (var n = lane; n < side * side; n += TEAM) {
            let spot = at + offset(n, radius) * step;
            piece[n / TEAM] = vec3f(
                old_at(spot, level),
                0.5 * (old_at(spot + vec2f(step.x, 0.), level) - old_at(spot - vec2f(step.x, 0.), level)),
                0.5 * (old_at(spot + vec2f(0., step.y), level) - old_at(spot - vec2f(0., step.y), level)),
            );
        }
    }
    for (var round = 0; round < 4; round++) {
        var part: array<vec3f, 6>;
        if aims[team].on != 0u {
            for (var n = lane; n < side * side; n += TEAM) {
                let o = offset(n, radius);
                let w = weight(o, f32(radius));
                let a = piece[n / TEAM].x;
                let d = piece[n / TEAM].yz;
                let b = new_at(at + o * step + aims[team].at, level);
                part[0] += w * vec3f(1., a, b);
                part[1] += w * vec3f(a * a, b * b, a * b);
                part[2] += w * vec3f(d, 0.);
                part[3] += w * vec3f(d.x * d.x, d.x * d.y, d.y * d.y);
                part[4] += w * vec3f(a * d, 0.);
                part[5] += w * vec3f(b * d, 0.);
            }
        }
        for (var i = 0u; i < 6u; i++) {
            put(lane, i, part[i]);
        }
        gather(lane, 6u);
        if lane == 0u && aims[team].on != 0u {
            let n = total(0u).x;
            let s = total(0u).yz;
            let ss = total(1u);
            let g = total(2u).xy;
            let mean = s / n;
            let spread = max(vec2f(1e-9), ss.xy - s * mean);
            let gain = sqrt(spread.x / spread.y);
            aims[team].score = (ss.z - s.x * mean.y) * inverseSqrt(spread.x * spread.y);
            let h = total(3u) - vec3f(g.x * g.x, g.x * g.y, g.y * g.y) / n;
            let e = gain * (total(5u).xy - mean.y * g) - (total(4u).xy - mean.x * g);
            let det = h.x * h.z - h.y * h.y;
            if det < 1e-12 {
                aims[team] = Aim(start, aims[team].warp, -1., 0u);
            } else {
                let d = vec2f(h.z * e.x - h.y * e.y, h.x * e.y - h.y * e.x) / det;
                aims[team].at -= clamp(d, vec2f(-2.), vec2f(2.)) * step;
                aims[team].on = select(1u, 0u, dot(d, d) < 1e-3);
            }
        }
        workgroupBarrier();
    }
}

// From coarse to fine, all but the finest level. A picture blurred by motion
// loses its fine levels: the finest that still agrees counts.
struct Found {
    shift: vec2f,
    level: u32,
    score: f32,
}
const AGREES = 0.8;
const NOWHERE = 99u;
// The arguments and the result are lane 0's.
fn descend(lane: u32, at: vec2f, start: vec2f, on: bool) -> Found {
    var out = Found(start, NOWHERE, -1.);
    var shift = start;
    let last = min(1u, p.top);
    let first = max(p.top, last + 1u) - 1u;
    for (var k = 0u; k < 2u; k++) {
        let level = max(first, k) - k;
        let due = level >= last && first >= k;
        if lane == 0u {
            aims[team] = Aim(shift, vec4f(0.), -1., u32(on && due));
        }
        workgroupBarrier();
        align(lane, at, level, 4u);
        // Leaving the guess by several texels, it slid along something.
        if lane == 0u && due && all(abs(aims[team].at - shift) < 4. * texel(level)) {
            shift = aims[team].at;
            if aims[team].score > AGREES {
                out = Found(shift, level, aims[team].score);
            }
        }
    }
    return out;
}

const REACH = 7;
const SIDE = 17u;
const PATCH = 289u;
const LEVELS = 3u;
fn anchor(slot: u32, level: u32, x: i32, y: i32) -> f32 {
    return anchors[(slot * LEVELS + level) * PATCH + u32(y + 8) * SIDE + u32(x + 8)];
}

// Aligns the anchor to this frame, its shape free to follow. A plain corner
// looks the same in several sizes, each with its middle elsewhere: the shape
// stays near the anchor's as far as the patch does not tell.
const LOOSE = 1000.;
const PIXELS = 225u;
fn pin(lane: u32, slot: u32, k: u32) {
    let step = texel(k);
    let start = aims[team];
    var piece: array<vec3f, 29>;
    if start.on != 0u {
        for (var n = lane; n < PIXELS; n += TEAM) {
            let o = vec2i(offset(n, u32(REACH)));
            piece[n / TEAM] = vec3f(
                anchor(slot, k, o.x, o.y),
                0.5 * (anchor(slot, k, o.x + 1, o.y) - anchor(slot, k, o.x - 1, o.y)),
                0.5 * (anchor(slot, k, o.x, o.y + 1) - anchor(slot, k, o.x, o.y - 1)),
            );
        }
    }
    for (var round = 0; round < 5; round++) {
        let now = aims[team];
        var part: array<vec3f, SUMS>;
        if now.on != 0u {
            let det = now.warp.x * now.warp.w - now.warp.z * now.warp.y;
            for (var n = lane; n < PIXELS; n += TEAM) {
                let o = offset(n, u32(REACH));
                let w = weight(o, f32(REACH));
                let a = piece[n / TEAM].x;
                let d = piece[n / TEAM].yz;
                let b = new_at(now.at + (now.warp.xy * o.x + now.warp.zw * o.y) * step, k);
                // The slope turned into this frame's axes.
                let q = vec2f(now.warp.w * d.x - now.warp.y * d.y, now.warp.x * d.y - now.warp.z * d.x) / det;
                let u = vec3f(1., o / f32(REACH));
                let v = u.yyz * u.yzz;
                let wu = w * u;
                let g = w * vec3f(q.x * q.x, q.x * q.y, q.y * q.y);
                part[0] += w * vec3f(1., a, b);
                part[1] += w * vec3f(a * a, b * b, a * b);
                // Per axis of the slope, times 1, x and y.
                part[2] += q.x * wu;
                part[3] += q.y * wu;
                part[4] += (q.x * a) * wu;
                part[5] += (q.y * a) * wu;
                part[6] += (q.x * b) * wu;
                part[7] += (q.y * b) * wu;
                // Per product of slopes, times 1, x, y, xx, xy and yy.
                part[8] += g.x * u;
                part[9] += g.y * u;
                part[10] += g.z * u;
                part[11] += g.x * v;
                part[12] += g.y * v;
                part[13] += g.z * v;
            }
        }
        for (var i = 0u; i < SUMS; i++) {
            put(lane, i, part[i]);
        }
        gather(lane, SUMS);
        if lane == 0u && now.on != 0u {
            aims[team] = pinned(now, step);
            if aims[team].score < 0. {
                aims[team] = Aim(start.at, start.warp, -1., 0u);
            }
        }
        workgroupBarrier();
    }
}
// One step of `pin` from the lanes' sums.
fn pinned(now: Aim, step: vec2f) -> Aim {
    let failed = Aim(now.at, now.warp, -1., 0u);
    let n = total(0u).x;
    let s = total(0u).yz;
    let ss = total(1u);
    let gx = total(2u);
    let gy = total(3u);
    let mean = s / n;
    let spread = max(vec2f(1e-9), ss.xy - s * mean);
    let gain = sqrt(spread.x / spread.y);
    let score = (ss.z - s.x * mean.y) * inverseSqrt(spread.x * spread.y);
    // Unknowns: the move, then the shape's columns times REACH.
    let g = array<f32, 6>(gx.x, gy.x, gx.y, gy.y, gx.z, gy.z);
    let ax = (total(4u) - mean.x * gx) - gain * (total(6u) - mean.y * gx);
    let ay = (total(5u) - mean.x * gy) - gain * (total(7u) - mean.y * gy);
    let hold = LOOSE * max(0., 1. - score * score) * spread.x / n + 1e-9;
    let bent = (now.warp - vec4f(1., 0., 0., 1.)) * f32(REACH) * hold;
    var e = array<f32, 6>(ax.x, ay.x, ax.y - bent.x, ay.y - bent.y, ax.z - bent.z, ay.z - bent.w);
    let xx = total(8u);
    let xy = total(9u);
    let yy = total(10u);
    let xx2 = total(11u);
    let xy2 = total(12u);
    let yy2 = total(13u);
    var h = array<f32, 36>(
        xx.x, 0., 0., 0., 0., 0.,
        xy.x, yy.x, 0., 0., 0., 0.,
        xx.y, xy.y, xx2.x + hold, 0., 0., 0.,
        xy.y, yy.y, xy2.x, yy2.x + hold, 0., 0.,
        xx.z, xy.z, xx2.y, xy2.y, xx2.z + hold, 0.,
        xy.z, yy.z, xy2.y, yy2.y, xy2.z, yy2.z + hold,
    );
    // Cholesky, brightness taken out of every column first.
    for (var r = 0u; r < 6u; r++) {
        for (var c = 0u; c <= r; c++) {
            var v = h[r * 6u + c] - g[r] * g[c] / n;
            for (var m = 0u; m < c; m++) {
                v -= h[r * 6u + m] * h[c * 6u + m];
            }
            if r == c {
                if v <= 1e-10 {
                    return failed;
                }
                h[r * 7u] = sqrt(v);
            } else {
                h[r * 6u + c] = v / h[c * 7u];
            }
        }
        for (var m = 0u; m < r; m++) {
            e[r] -= h[r * 6u + m] * e[m];
        }
        e[r] /= h[r * 7u];
    }
    for (var i = 0u; i < 6u; i++) {
        let r = 5u - i;
        for (var m = r + 1u; m < 6u; m++) {
            e[r] -= h[m * 6u + r] * e[m];
        }
        e[r] /= h[r * 7u];
    }
    let d = clamp(vec2f(e[0], e[1]), vec2f(-2.), vec2f(2.));
    let warp = now.warp + clamp(vec4f(e[2], e[3], e[4], e[5]) / f32(REACH), vec4f(-0.2), vec4f(0.2));
    let area = warp.x * warp.w - warp.z * warp.y;
    if area < 0.1 || area > 10. {
        return failed;
    }
    return Aim(now.at + d * step, warp, score, select(1u, 0u, dot(d, d) < 1e-4));
}

// How many of the features around `at` moved like `shift`, 0 to 1, by every
// `by`th of them from `first` on: weighted, and the weights.
fn support(at: vec2f, shift: vec2f, first: u32, by: u32) -> vec2f {
    let near = 0.15 * max(p.size.x, p.size.y);
    let like = 3. * texel(p.top);
    var sum = vec2f(0.);
    for (var i = first; i < p.slots; i += by) {
        let f = found[i];
        if f.w == 0u {
            continue;
        }
        let d = (unpack2x16unorm(f.z) * p.size - at) / near;
        let w = 1. / (1. + dot(d, d) * dot(d, d));
        let same = all(abs(bitcast<vec2f>(f.xy) - shift) < like);
        sum += w * vec2f(select(0., 1., same), 1.);
    }
    return sum;
}
// The same by the team, for the move in `aims[team].at`; a third of the features
// tells as much.
fn backing(lane: u32, at: vec2f) -> f32 {
    put(lane, 0, vec3f(support(at, aims[team].at, 3u * lane, 3u * TEAM), 0.));
    gather(lane, 1u);
    return total(0u).x / max(total(0u).y, 1e-6);
}
// Repeating patterns are found in the wrong place by one feature, hardly by
// all around it: a shift few others share gives way to the most shared one.
const SHARED = 0.15;
const OTHERS = 16u;
fn agreed(lane: u32, slot: u32, at: vec2f) -> vec2f {
    var shift = bitcast<vec2f>(found[slot].xy);
    if lane == 0u {
        aims[team].at = shift;
    }
    workgroupBarrier();
    let most = backing(lane, at);
    if most < SHARED {
        var best = vec3f(shift, most);
        for (var n = lane; n < OTHERS; n += TEAM) {
            let f = found[(slot + (n + 1u) * 37u) % p.slots];
            let other = bitcast<vec2f>(f.xy);
            let sum = select(vec2f(0.), support(at, other, 0u, 3u), f.w != 0u);
            let score = sum.x / max(sum.y, 1e-6);
            if score > best.z {
                best = vec3f(other, score);
            }
        }
        put(lane, 0u, best);
    }
    workgroupBarrier();
    if most < SHARED && lane == 0u {
        var best = most;
        for (var i = 0u; i < TEAM; i++) {
            if part_of(i, 0u).z > best {
                best = part_of(i, 0u).z;
                shift = part_of(i, 0u).xy;
            }
        }
    }
    workgroupBarrier();
    return shift;
}

@compute @workgroup_size(32)
fn follow(@builtin(global_invocation_id) id: vec3u, @builtin(local_invocation_index) index: u32) {
    let slot = id.x / TEAM;
    let lane = index % TEAM;
    team = index / TEAM;
    var t = tracks[slot];
    let on = t.state != FREE;
    // From here on, what is not in workgroup memory is lane 0's.
    let guess = agreed(lane, slot, t.at);
    var m = descend(lane, t.at, guess, on);
    // Something plain around it: the wide search saw nothing to hold on to.
    if lane == 0u {
        aims[team].at = t.moved;
    }
    workgroupBarrier();
    let steady = backing(lane, t.at) > SHARED && m.level > 1u && any(abs(t.moved - guess) > texel(p.top));
    let other = descend(lane, t.at, t.moved, on && steady);
    if steady && (other.level < m.level || (other.level == m.level && other.score > m.score)) {
        m = other;
    }
    if lane == 0u {
        aims[team].at = m.shift;
    }
    workgroupBarrier();
    let alive = backing(lane, t.at) > 0.05 && on && m.level != NOWHERE;
    var at = t.at + m.shift;
    var size = texel(min(m.level, p.top)).x;
    var known = false;
    // Blur widens edges by about half the motion; the window has to be
    // well wider than that for its middle to stay in the middle.
    let smear = length(m.shift) / 8.;
    let first = min(u32(ceil(log2(max(1., smear)))), LEVELS - 1u);
    let near = 1.5 * texel(min(m.level, p.top));
    for (var k = 0u; k < LEVELS; k++) {
        let due = alive && !known && k >= first;
        if lane == 0u {
            aims[team] = Aim(at, t.warp, -1., u32(due));
        }
        workgroupBarrier();
        pin(lane, slot, k);
        if lane == 0u && due && aims[team].score > 0.7 && all(abs(aims[team].at - at) < max(1.5 * texel(k), near)) {
            at = aims[team].at;
            t.warp = aims[team].warp;
            size = texel(k).x;
            known = true;
        }
    }
    if lane == 0u {
        aims[team] = Aim(m.shift, vec4f(0.), -1., u32(alive && !known));
    }
    workgroupBarrier();
    align(lane, t.at, 0u, 6u);
    if lane != 0u || !on {
        return;
    }
    t.state = FREE;
    if alive {
        let fine = !known && aims[team].score > AGREES && all(abs(aims[team].at - m.shift) < near);
        if fine {
            at = t.at + aims[team].at;
            size = 1.;
        }
        t.missed = select(t.missed + 1u, 0u, known);
        t.moved = at - t.at;
        t.at = at;
        t.texel = size;
        if inside(at, 8.)
            && textureSampleLevel(now, linear, at / p.size, 0.).y > 0.99 {
            atomicAdd(&cells[cell_of(at)], 1u);
            // It changed too much for its anchor: go on from what it looks
            // like now.
            t.state = select(ALIVE, NEW, fine && t.missed > 3u);
        }
    }
    tracks[slot] = t;
}

// --------------------------------------------------------------- new features

fn light(at: vec2i, level: u32) -> vec2f {
    return textureLoad(now, at, level).xy;
}
fn corner(at: vec2i, level: u32) -> f32 {
    var g = vec3f(0.);
    for (var y = -2; y <= 2; y += 2) {
        for (var x = -2; x <= 2; x += 2) {
            let o = at + vec2i(x, y);
            let d = vec2f(
                light(o + vec2i(1, 0), level).x - light(o - vec2i(1, 0), level).x,
                light(o + vec2i(0, 1), level).x - light(o - vec2i(0, 1), level).x,
            );
            g += vec3f(d.x * d.x, d.x * d.y, d.y * d.y);
        }
    }
    return 0.5 * (g.x + g.z - length(vec2f(g.x - g.z, 2. * g.y)));
}
// Not at the border of the picture or of a mask, which move with the camera.
fn covered(at: vec2i, level: u32) -> bool {
    let size = vec2i(textureDimensions(now, level));
    for (var y = -6; y <= 6; y += 6) {
        for (var x = -6; x <= 6; x += 6) {
            let o = at + vec2i(x, y);
            if any(o < vec2i(0)) || any(o >= size) || light(o, level).y < 0.99 {
                return false;
            }
        }
    }
    return true;
}

// Where the edges around `aims[0].at` meet. Scaled or sheared, a patch keeps this
// point where it is, unlike any other.
fn meet(lane: u32) {
    let start = aims[0].at;
    for (var round = 0; round < 4; round++) {
        var gg = vec3f(0.);
        var b = vec3f(0.);
        if aims[0].on != 0u && lane < TEAM {
            for (var n = lane; n < PIXELS; n += TEAM) {
                let o = offset(n, u32(REACH));
                let q = aims[0].at + o;
                let d = vec2f(
                    new_at(q + vec2f(1., 0.), 0u) - new_at(q - vec2f(1., 0.), 0u),
                    new_at(q + vec2f(0., 1.), 0u) - new_at(q - vec2f(0., 1.), 0u),
                );
                let g = weight(o, f32(REACH)) * vec3f(d.x * d.x, d.x * d.y, d.y * d.y);
                gg += g;
                b += vec3f(g.x * o.x + g.y * o.y, g.y * o.x + g.z * o.y, 0.);
            }
        }
        if lane < TEAM {
            put(lane, 0u, gg);
            put(lane, 1u, b);
        }
        gather(lane, 2u);
        if lane == 0u && aims[0].on != 0u {
            let h = total(0u);
            let e = total(1u).xy;
            let det = h.x * h.z - h.y * h.y;
            let d = vec2f(h.z * e.x - h.y * e.y, h.x * e.y - h.y * e.x) / max(det, 1e-9);
            aims[0].at += clamp(d, vec2f(-2.), vec2f(2.));
            aims[0].on = select(1u, 0u, dot(d, d) < 1e-3);
            if det < 1e-9 || any(abs(aims[0].at - start) > vec2f(6.)) {
                aims[0].at = start;
                aims[0].on = 0u;
            }
        }
        workgroupBarrier();
    }
}

// Four features to a cell are enough. The cell keeps those in the first slots: taking them
// as the GPU came to them, the same shot would give other cameras each time.
fn thin(lane: u32, index: u32) {
    var surplus = 0u;
    if atomicLoad(&cells[index]) > 4u {
        for (var n = lane; n < p.slots; n += LANES) {
            if !lies_in(n, index) {
                continue;
            }
            var before = 0u;
            for (var m = 0u; m < n && before < 4u; m++) {
                before += u32(lies_in(m, index));
            }
            if before == 4u {
                surplus |= 1u << (n / LANES);
            }
        }
    }
    // All have counted before one goes.
    storageBarrier();
    for (var n = lane; surplus != 0u && n < p.slots; n += LANES) {
        if (surplus >> (n / LANES) & 1u) != 0u {
            tracks[n].state = FREE;
        }
    }
}
fn lies_in(slot: u32, cell: u32) -> bool {
    return tracks[slot].state != FREE && cell_of(tracks[slot].at) == cell;
}

@compute @workgroup_size(64)
fn detect(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let index = group.y * p.grid.x + group.x;
    thin(lane, index);
    let free = atomicLoad(&cells[index]) == 0u;
    var best = vec3f(0., 0., -2.);
    // Half the matched size: corners of the picture rather than of its grain.
    let level = min(1u, p.top);
    if free {
        let size = vec2f(textureDimensions(now, level));
        let lo = vec2u(vec2f(group.xy) / vec2f(p.grid) * size);
        let hi = vec2u(vec2f(group.xy + 1u) / vec2f(p.grid) * size);
        // Every other one: where the edges meet is worked out below.
        let cells = (hi - lo + 1u) / 2u;
        for (var n = lane; n < cells.x * cells.y; n += LANES) {
            let at = vec2i(lo + 2u * vec2u(n % cells.x, n / cells.x));
            let score = corner(at, level);
            if score > best.z && covered(at, level) {
                best = vec3f(vec2f(at) + 0.5, score);
            }
        }
    }
    strongest(lane, best);
    let score = peaks[0].z;
    if lane == 0u {
        aims[0] = Aim(peaks[0].xy * texel(level), vec4f(0.), score, u32(score >= PLAIN));
    }
    workgroupBarrier();
    meet(lane);
    if lane == 0u {
        corners[index] = vec4f(aims[0].at, score, 0.);
    }
}
// Below this, a cell has no corner worth following.
const PLAIN = 0.0005;

@compute @workgroup_size(1)
fn assign() {
    let count = p.grid.x * p.grid.y;
    var slot = 0u;
    for (var cell = 0u; cell < count; cell++) {
        if corners[cell].z < PLAIN {
            continue;
        }
        while slot < p.slots && tracks[slot].state != FREE {
            slot++;
        }
        if slot == p.slots {
            break;
        }
        let id = atomicAdd(&cells[count], 1u);
        tracks[slot] = Track(corners[cell].xy, vec2f(0.), vec4f(1., 0., 0., 1.), id, NEW, 1., 0u);
    }
}

// Takes the new anchors and lists what this frame has.
@compute @workgroup_size(32)
fn finish(@builtin(global_invocation_id) id: vec3u) {
    let slot = id.x;
    if slot >= p.slots {
        return;
    }
    let t = tracks[slot];
    if t.state == FREE {
        found[slot] = vec4u(0u);
        return;
    }
    if t.state == NEW {
        for (var n = 0u; n < LEVELS * PATCH; n++) {
            let at = n % PATCH;
            let level = n / PATCH;
            let o = vec2f(f32(at % SIDE), f32(at / SIDE)) - 8.;
            anchors[slot * LEVELS * PATCH + n] = new_at(t.at + o * texel(level), level);
        }
        tracks[slot].state = ALIVE;
        tracks[slot].warp = vec4f(1., 0., 0., 1.);
        tracks[slot].missed = 0u;
    }
    found[slot] = vec4u(bitcast<vec2u>(t.at * p.scale - p.middle), t.id, bitcast<u32>(t.texel * p.scale));
}
