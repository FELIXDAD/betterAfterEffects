// The alpha of the pixels in between, from the colours alone: the smallest eigenvalue
// problem of "A Closed Form Solution to Natural Image Matting" (Levin et al. 2008) with
// the known pixels held softly, solved by conjugate gradients (in the single-reduction
// form of Chronopoulos and Gear) on the tiles that have something to be found.

struct Matting {
    // The grid, and its tiles.
    size: vec2i,
    tiles: vec2i,
    most: u32,
    epsilon: f32,
    hold: f32,
    // Where the equations are put to rest: this share of what was wrong at first. (Very
    // little: along the colours' lines they hardly say how wrong they are.)
    enough: f32,
    // Of a grid half as large, to start from: its size; 0: from the guess of the region.
    coarse: vec2i,
    // The epsilon of the lines a larger picture takes.
    evening: f32,
    straight: u32,
    input: FxImage,
    // Pixels of the layer along one of the grid's.
    cell: i32,
}

@group(0) @binding(0) var<uniform> u: Matting;
@group(0) @binding(1) var picture: texture_2d<f32>;
// refine.wgsl's `columns`: x inside, y to be found, z the guess.
@group(0) @binding(2) var region: texture_2d<f32>;
@group(0) @binding(3) var lines_in: texture_2d<f32>;
@group(0) @binding(4) var out: texture_storage_2d<rgba32float, write>;
// 0: how many tiles, 4..: for each tile its number from 1 on, or 0.
@group(0) @binding(5) var<storage, read_write> marks: array<atomic<u32>>;
@group(0) @binding(6) var<storage, read> slots: array<u32>;
@group(0) @binding(7) var<storage, read_write> list_out: array<u32>;
@group(0) @binding(8) var<storage, read> list: array<u32>;
@group(0) @binding(9) var<storage, read_write> args: array<u32>;
// The equation of a pixel: how much it goes by each of the 24 pixels around it, two 16-bit
// numbers to a word. (What it goes by itself is the sum of them, so that an even matte
// stays one exactly.)
@group(0) @binding(10) var<storage, read_write> rows_out: array<u32>;
@group(0) @binding(11) var<storage, read> rows: array<u32>;
// x, r, p, s, w, one over the diagonal, r times it, and the hold of what is known.
@group(0) @binding(12) var<storage, read_write> vectors: array<f32>;
@group(0) @binding(13) var<storage, read_write> sums: array<vec2f>;
// 0 alpha, 1 beta, 2 the last gamma, 3 the last alpha, 4 the first gamma, 5 begun
@group(0) @binding(14) var<storage, read_write> steps: array<f32>;
@group(0) @binding(15) var<storage, read> coarse_slots: array<u32>;
// refine.wgsl's `near`: the region is not there where both its numbers are the same.
@group(0) @binding(16) var near: texture_2d<f32>;

const TILE: i32 = 8;
// A tile with two pixels around it.
const WIDE: i32 = 12;
const X: u32 = 0u;
const R: u32 = 64u;
const P: u32 = 128u;
const S: u32 = 192u;
const W: u32 = 256u;
const D: u32 = 320u;
const U: u32 = 384u;
const H: u32 = 448u;
const FIELDS: u32 = 512u;
const ROW: u32 = 768u;

fn color_at(p: vec2i) -> vec3f {
    let q = clamp(p, vec2i(0), u.size - 1);
    if u.straight == 1u { return fx_load(picture, u.input, q, true).rgb; }
    return textureLoad(picture, q, 0).rgb;
}

fn region_at(p: vec2i) -> vec4f {
    let q = clamp(p, vec2i(0), u.size - 1);
    let c = textureLoad(near, q * u.cell / TILE, 0);
    if c.x == c.y { return vec4f(c.x, 0.0, 0.0, 0.0); }
    return textureLoad(region, q, 0);
}

// ---- Which tiles ----

@compute @workgroup_size(1)
fn reset() { atomicStore(&marks[0], 0u); }

var<workgroup> some: atomic<u32>;
var<workgroup> number: u32;

@compute @workgroup_size(8, 8)
fn mark(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) index: u32) {
    if index == 0u { atomicStore(&some, 0u); }
    workgroupBarrier();
    let corner = vec2i(group.xy) * TILE - 2;
    for (var i = i32(index); i < WIDE * WIDE; i += 64) {
        let q = corner + vec2i(i % WIDE, i / WIDE);
        if all(q >= vec2i(0)) && all(q < u.size) && region_at(q).y == 1.0 {
            atomicStore(&some, 1u);
        }
    }
    workgroupBarrier();
    if index != 0u || any(vec2i(group.xy) >= u.tiles) { return; }
    let at = group.y * u32(u.tiles.x) + group.x;
    var slot = 0u;
    if atomicLoad(&some) == 1u {
        slot = atomicAdd(&marks[0], 1u) + 1u;
        if slot > u.most { slot = 0u; } else { list_out[slot - 1u] = group.x | (group.y << 16u); }
    }
    atomicStore(&marks[4u + at], slot);
}

// One group a tile: for the steps, and for what comes before and after them.
@compute @workgroup_size(1)
fn arrange() {
    let n = min(slots[0], u.most);
    for (var i = 0u; i < 2u; i++) {
        args[4u * i] = n;
        args[4u * i + 1u] = 1u;
        args[4u * i + 2u] = 1u;
    }
    for (var i = 0u; i < 6u; i++) { steps[i] = 0.0; }
}

fn corner_of(slot: u32) -> vec2i {
    let t = list[slot];
    return vec2i(vec2u(t & 0xffffu, t >> 16u)) * TILE;
}

// ---- The equations ----

// A tile's surroundings: which numbers its neighbours have.
var<private> beside: array<u32, 9>;

fn look_around(corner: vec2i) {
    let t = corner / TILE;
    for (var i = 0; i < 9; i++) {
        let q = t + vec2i(i % 3 - 1, i / 3 - 1);
        var slot = 0u;
        if all(q >= vec2i(0)) && all(q < u.tiles) { slot = slots[4u + u32(q.y * u.tiles.x + q.x)]; }
        beside[i] = slot;
    }
}
// `field` of pixel `i` of the frame; nothing outside the tiles.
fn frame_value(i: i32, field: u32) -> f32 {
    let q = vec2i(i % WIDE, i / WIDE) - 2 + TILE;
    let t = q / TILE;
    let slot = beside[t.y * 3 + t.x];
    if slot == 0u { return 0.0; }
    let l = q % TILE;
    return vectors[(slot - 1u) * FIELDS + field + u32(l.y * TILE + l.x)];
}

// xyz colour, w 1 inside, 0 outside, -1 to be found.
var<workgroup> pixel: array<vec4f, 144>;
var<workgroup> value: array<f32, 144>;
// The windows around the tile's pixels: the mean colour (w: whether it has anything to
// say), and the covariance as L D L': 1 / d0, 1 / d1, 1 / d2; l10, l20, l21. (Its inverse
// would lose all it has to say where two flat colours meet.)
var<workgroup> mean_of: array<vec4f, 100>;
var<workgroup> scale_of: array<vec3f, 100>;
var<workgroup> lower_of: array<vec3f, 100>;

fn load_colors(index: u32, corner: vec2i) {
    for (var i = i32(index); i < WIDE * WIDE; i += 64) {
        let q = corner - 2 + vec2i(i % WIDE, i / WIDE);
        let s = region_at(q);
        pixel[i] = vec4f(color_at(q), select(s.x, -1.0, s.y == 1.0));
    }
}

fn set_up_windows(index: u32, corner: vec2i) {
    for (var k = i32(index); k < 100; k += 64) {
        let own = vec2i(k % 10, k / 10) - 1;
        let at = (own.y + 2) * WIDE + own.x + 2;
        var mean = vec3f(0.0);
        var open = false;
        for (var j = 0; j < 9; j++) {
            let c = pixel[at + (j / 3 - 1) * WIDE + j % 3 - 1];
            mean += c.xyz;
            open = open || c.w < 0.0;
        }
        mean /= 9.0;
        let p = corner + own;
        if !open || any(p <= vec2i(0)) || any(p >= u.size - 1) {
            mean_of[k] = vec4f(0.0);
            continue;
        }
        var d = vec3f(u.epsilon);
        var o = vec3f(0.0);
        for (var j = 0; j < 9; j++) {
            let c = pixel[at + (j / 3 - 1) * WIDE + j % 3 - 1].xyz - mean;
            d += c * c / 9.0;
            o += c.xxy * c.yzz / 9.0;
        }
        let l10 = o.x / d.x;
        let l20 = o.y / d.x;
        let d1 = max(d.y - l10 * o.x, u.epsilon);
        let l21 = (o.z - l20 * o.x) / d1;
        let d2 = max(d.z - l20 * o.y - l21 * l21 * d1, u.epsilon);
        mean_of[k] = vec4f(mean, 1.0);
        scale_of[k] = 1.0 / vec3f(d.x, d1, d2);
        lower_of[k] = vec3f(l10, l20, l21);
    }
}

// The equations' left side at the tile's pixel `index`, from `value`.
fn left_side(slot: u32, index: u32) -> f32 {
    let i = (i32(index) / TILE + 2) * WIDE + i32(index) % TILE + 2;
    let base = slot * ROW + index;
    let own = value[i];
    var sum = vectors[slot * FIELDS + H + index] * own;
    for (var n = 0; n < 12; n++) {
        // The offsets in reading order, without the pixel itself.
        let a = n * 2 + i32(n >= 6);
        let b = a + 1;
        let c = unpack2x16float(rows[base + u32(n) * 64u]);
        sum += c.x * (own - value[i + (a / 5 - 2) * WIDE + a % 5 - 2]);
        sum += c.y * (own - value[i + (b / 5 - 2) * WIDE + b % 5 - 2]);
    }
    return sum;
}

fn line_at(p: vec2i) -> vec4f {
    let q = (vec2f(p) + 0.5) * 0.5 - 0.5;
    let i = vec2i(floor(q));
    let f = q - vec2f(i);
    let across = (u.coarse.x + TILE - 1) / TILE;
    var line = vec4f(0.0);
    for (var j = 0; j < 4; j++) {
        let o = vec2i(j & 1, j >> 1u);
        let c = clamp(i + o, vec2i(0), u.coarse - 1);
        let t = c / TILE;
        if coarse_slots[4u + u32(t.y * across + t.x)] == 0u { return vec4f(0.0, 0.0, 0.0, 1e9); }
        let w = select(1.0 - f, f, o == vec2i(1));
        line += textureLoad(lines_in, c, 0) * w.x * w.y;
    }
    return line;
}

// The equations; what is known, and the first guess of the rest.
@compute @workgroup_size(8, 8)
fn begin(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) index: u32) {
    let slot = group.x;
    let corner = corner_of(slot);
    load_colors(index, corner);
    workgroupBarrier();
    set_up_windows(index, corner);
    workgroupBarrier();
    let own = vec2i(i32(index) % TILE, i32(index) / TILE);
    let i = (own.y + 2) * WIDE + own.x + 2;
    let c = pixel[i];
    var row = array<f32, 25>();
    var diagonal = select(0.0, u.hold, c.w >= 0.0);
    for (var j = 0; j < 9; j++) {
        // The window whose middle is `o` away.
        let o = vec2i(j % 3 - 1, j / 3 - 1);
        let k = (own.y + 1 + o.y) * 10 + own.x + 1 + o.x;
        let mean = mean_of[k];
        if mean.w == 0.0 { continue; }
        let l = lower_of[k];
        let e = c.xyz - mean.xyz;
        let y = e.y - l.x * e.x;
        let f = vec3f(e.x, y, e.z - l.y * e.x - l.z * y) * scale_of[k];
        for (var n = 0; n < 9; n++) {
            let q = o + vec2i(n % 3 - 1, n / 3 - 1);
            let g = pixel[i + q.y * WIDE + q.x].xyz - mean.xyz;
            let z = g.y - l.x * g.x;
            let much = (1.0 + dot(f, vec3f(g.x, z, g.z - l.y * g.x - l.z * z))) / 9.0;
            row[(q.y + 2) * 5 + q.x + 2] += much;
        }
    }
    for (var n = 0; n < 12; n++) {
        let a = n * 2 + i32(n >= 6);
        rows_out[slot * ROW + u32(n) * 64u + index] = pack2x16float(vec2f(row[a], row[a + 1]));
        diagonal += row[a] + row[a + 1];
    }
    var x = c.w;
    if x < 0.0 {
        let p = corner + own;
        x = region_at(p).z;
        if u.coarse.x > 0 {
            let line = line_at(p);
            if line.w < 1e8 { x = saturate(dot(line, vec4f(c.xyz, 1.0))); }
        }
    }
    let base = slot * FIELDS + index;
    vectors[base + X] = x;
    vectors[base + P] = 0.0;
    vectors[base + S] = 0.0;
    vectors[base + H] = select(0.0, u.hold, c.w >= 0.0);
    vectors[base + D] = select(0.0, 1.0 / diagonal, diagonal > 1e-6);
}

fn load_values(index: u32, field: u32) {
    for (var i = i32(index); i < WIDE * WIDE; i += 64) { value[i] = frame_value(i, field); }
}

@compute @workgroup_size(8, 8)
fn residual(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) index: u32) {
    let corner = corner_of(group.x);
    look_around(corner);
    load_values(index, X);
    workgroupBarrier();
    let base = group.x * FIELDS + index;
    let s = region_at(corner + vec2i(i32(index) % TILE, i32(index) / TILE));
    let r = select(0.0, vectors[base + H] * s.x, s.y == 0.0) - left_side(group.x, index);
    vectors[base + R] = r;
    vectors[base + U] = r * vectors[base + D];
}

var<workgroup> parts: array<vec2f, 64>;

// w = A u with u = r over the diagonal; the sums r u and w u.
@compute @workgroup_size(8, 8)
fn apply(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) index: u32) {
    look_around(corner_of(group.x));
    load_values(index, U);
    workgroupBarrier();
    let w = left_side(group.x, index);
    let base = group.x * FIELDS + index;
    let own = vectors[base + U];
    vectors[base + W] = w;
    parts[index] = vec2f(vectors[base + R] * own, w * own);
    workgroupBarrier();
    if index == 0u {
        var sum = vec2f(0.0);
        for (var i = 0; i < 64; i++) { sum += parts[i]; }
        sums[group.x] = sum;
    }
}

var<workgroup> shares: array<vec2f, 256>;

@compute @workgroup_size(256)
fn gather(@builtin(local_invocation_index) index: u32) {
    let n = min(slots[0], u.most);
    var sum = vec2f(0.0);
    for (var i = index; i < n; i += 256u) { sum += sums[i]; }
    shares[index] = sum;
    workgroupBarrier();
    if index != 0u { return; }
    var all_ = vec2f(0.0);
    for (var i = 0; i < 256; i++) { all_ += shares[i]; }
    let gamma = all_.x;
    if steps[5] == 0.0 {
        steps[5] = 1.0;
        steps[4] = gamma;
        steps[1] = 0.0;
        steps[0] = select(0.0, gamma / all_.y, all_.y > 0.0);
    } else {
        let beta = gamma / steps[2];
        let under = all_.y - beta * gamma / steps[3];
        steps[1] = beta;
        steps[0] = gamma / under;
        if !(under > 0.0) { steps[0] = 0.0; }
    }
    steps[2] = gamma;
    steps[3] = steps[0];
    if !(gamma > u.enough * steps[4]) || steps[0] == 0.0 {
        args[0] = 0u;
        steps[0] = 0.0;
        steps[1] = 0.0;
    }
}

@compute @workgroup_size(8, 8)
fn step_on(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) index: u32) {
    let base = group.x * FIELDS + index;
    let alpha = steps[0];
    let beta = steps[1];
    let p = vectors[base + U] + beta * vectors[base + P];
    let s = vectors[base + W] + beta * vectors[base + S];
    vectors[base + P] = p;
    vectors[base + S] = s;
    vectors[base + X] += alpha * p;
    let r = vectors[base + R] - alpha * s;
    vectors[base + R] = r;
    vectors[base + U] = r * vectors[base + D];
}

// ---- For a larger picture ----

// The line rgb -> alpha through every window.
@compute @workgroup_size(8, 8)
fn lines(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) index: u32) {
    let corner = corner_of(group.x);
    look_around(corner);
    load_colors(index, corner);
    for (var i = i32(index); i < WIDE * WIDE; i += 64) {
        // (Outside the tiles all is known.)
        let q = corner - 2 + vec2i(i % WIDE, i / WIDE);
        if any(q < vec2i(0)) || any(q >= u.size) {
            // Not there.
            value[i] = -1.0;
            continue;
        }
        let t = q / TILE;
        if slots[4u + u32(t.y * u.tiles.x + t.x)] == 0u {
            value[i] = region_at(q).x;
        } else {
            value[i] = saturate(frame_value(i, X));
        }
    }
    workgroupBarrier();
    let own = vec2i(i32(index) % TILE, i32(index) / TILE);
    let p = corner + own;
    if any(p >= u.size) { return; }
    let i = (own.y + 2) * WIDE + own.x + 2;
    var mean = vec3f(0.0);
    var v = 0.0;
    var n = 0.0;
    for (var j = 0; j < 9; j++) {
        let q = i + (j / 3 - 1) * WIDE + j % 3 - 1;
        if value[q] < 0.0 { continue; }
        mean += pixel[q].xyz;
        v += value[q];
        n += 1.0;
    }
    mean /= n;
    v /= n;
    var d = vec3f(u.evening);
    var o = vec3f(0.0);
    var c = vec3f(0.0);
    for (var j = 0; j < 9; j++) {
        let q = i + (j / 3 - 1) * WIDE + j % 3 - 1;
        if value[q] < 0.0 { continue; }
        let e = pixel[q].xyz - mean;
        d += e * e / n;
        o += e.xxy * e.yzz / n;
        c += e * (value[q] - v) / n;
    }
    let l10 = o.x / d.x;
    let l20 = o.y / d.x;
    let d1 = max(d.y - l10 * o.x, 1e-12);
    let l21 = (o.z - l20 * o.x) / d1;
    let d2 = max(d.z - l20 * o.y - l21 * l21 * d1, 1e-12);
    let y1 = c.y - l10 * c.x;
    let z = (c.z - l20 * c.x - l21 * y1) / d2;
    let y = y1 / d1 - l21 * z;
    let line = vec3f(c.x / d.x - l10 * y - l20 * z, y, z);
    textureStore(out, p, vec4f(line, v - dot(line, mean)));
}
